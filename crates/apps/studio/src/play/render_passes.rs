//! Running game's link to the renderer (docs/apps/studio/game-view.md,
//! "Render passes"): `render.passes` read about once a second while the panel
//! is drawn, and `render.pass.set` / `render.pass.reset` for its Off, Solo
//! and Reset buttons.
//!
//! The switches are the game's private view overrides: they skip passes of
//! the drawn frame and edit no package, no tag and no sim state. A mandatory
//! op has no buttons; the game names why when asked anyway, and the panel
//! shows its words.
use std::time::{Duration, Instant};

use agent_proto::RpcError;
use agent_proto::hot::method;
use serde_json::{Value, json};

use super::Play;
use super::link::Purpose;
use crate::app::App;

/// How often the panel reads the tree while it is drawn.
const EVERY: Duration = Duration::from_secs(1);

/// What a row of the panel is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    /// A pass group (`pass.post`): its Off and Solo apply to its ops.
    Group,
    /// A view, a slot or the graph's own commands: a heading.
    Heading,
    /// One op of the frame.
    Op,
}

/// One line of the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub kind: RowKind,
    pub depth: u8,
    pub id: String,
    pub label: String,
    /// `on`, `off` or `solo`: what was asked.
    pub requested: String,
    /// `drawn` or `skipped`. A group can also be partly drawn or just
    /// scheduled when the game does not report its members' results.
    pub effective: String,
    pub mandatory: bool,
    /// Why the op did not draw, or why a group is not scheduled.
    pub reason: Option<String>,
    /// Which eye the op ran for.
    pub eye: Option<u64>,
}

impl Row {
    /// Whether Off and Solo apply: a mandatory op has none.
    pub fn settable(&self) -> bool {
        match self.kind {
            RowKind::Heading => false,
            RowKind::Group => true,
            RowKind::Op => !self.mandatory,
        }
    }
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

fn op_row(depth: u8, o: &Value) -> Row {
    let name = text(&o["name"]);
    let kind = text(&o["kind"]);
    Row {
        kind: RowKind::Op,
        depth,
        id: text(&o["id"]),
        label: if kind == "stage" { name } else { format!("{kind}: {}", o["writes"][0].as_str().unwrap_or("")) },
        requested: text(&o["requested"]),
        effective: text(&o["effective"]),
        mandatory: o["mandatory"].as_bool().unwrap_or(false),
        reason: o["bypass_reason"].as_str().map(str::to_owned),
        eye: o["eye"].as_u64(),
    }
}

fn heading(depth: u8, id: String, label: String) -> Row {
    Row {
        kind: RowKind::Heading,
        depth,
        id,
        label,
        requested: String::new(),
        effective: String::new(),
        mandatory: false,
        reason: None,
        eye: None,
    }
}

fn group_name(id: &str) -> String {
    match id {
        "pass.post" => "Screen effects".into(),
        "pass.particles.distortion" => "Particle distortion".into(),
        "pass.speaking_overlay" => "Speaking characters".into(),
        other => {
            let mut name = other.strip_prefix("pass.").unwrap_or(other).replace(['_', '.'], " ");
            if let Some(first) = name.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            name
        }
    }
}

/// Scheduling only puts a group in the frame graph. Its operations may
/// still be skipped, including in just one eye or view.
fn group_result(tree: &Value, id: &str) -> (&'static str, Option<String>) {
    let views = tree["views"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|v| v["slots"].as_array().into_iter().flatten())
        .flat_map(|s| s["ops"].as_array().into_iter().flatten());
    let mut drawn = false;
    let mut skipped = false;
    let mut why = None;
    for op in views.chain(tree["frame_ops"].as_array().into_iter().flatten()).filter(|o| o["pass"] == id) {
        match op["effective"].as_str() {
            Some("drawn") => drawn = true,
            Some("skipped") => {
                skipped = true;
                why = why.or_else(|| op["bypass_reason"].as_str().map(str::to_owned));
            }
            _ => {}
        }
    }
    match (drawn, skipped) {
        (true, true) => ("partial", Some("Some stages were skipped".into())),
        (false, true) => ("skipped", why),
        (true, false) => ("drawn", None),
        _ => ("scheduled", None),
    }
}

/// The panel's rows for an answer of `render.passes`: the pass groups, then
/// each view with its slots and ops in the frame's order, then the graph's
/// own commands. Empty without a tree.
pub fn rows(answer: &Value) -> Vec<Row> {
    let tree = &answer["tree"];
    if tree.is_null() {
        return Vec::new();
    }
    let mut out = vec![heading(0, "passes".into(), "Passes".into())];
    for g in answer["passes"].as_array().into_iter().flatten() {
        let id = text(&g["id"]);
        let (effective, reason) = if g["scheduled"].as_bool().unwrap_or(false) {
            group_result(tree, &id)
        } else {
            ("", Some("Not scheduled in the last frame".to_owned()))
        };
        out.push(Row {
            kind: RowKind::Group,
            depth: 1,
            label: group_name(&id),
            id,
            requested: text(&g["requested"]),
            effective: effective.into(),
            mandatory: false,
            reason,
            eye: None,
        });
    }
    for v in tree["views"].as_array().into_iter().flatten() {
        out.push(heading(0, text(&v["id"]), format!("View {}", v["view"])));
        for s in v["slots"].as_array().into_iter().flatten() {
            out.push(heading(1, text(&s["id"]), text(&s["slot"])));
            out.extend(s["ops"].as_array().into_iter().flatten().map(|o| op_row(2, o)));
        }
    }
    let frame_ops = tree["frame_ops"].as_array().cloned().unwrap_or_default();
    if !frame_ops.is_empty() {
        out.push(heading(0, "frame".into(), "Frame".into()));
        out.extend(frame_ops.iter().map(|o| op_row(1, o)));
    }
    out
}

/// What the panel holds of the game's passes.
#[derive(Default)]
pub struct State {
    session: Option<u64>,
    /// The last answer with a tree.
    pub answer: Option<Value>,
    /// Only a new frame tree renews the age, never a failed read or edit.
    pub received: Option<Instant>,
    /// The game's note when it has no tree yet, or the call's failure.
    pub note: Option<String>,
    /// The words of the last refusal of a switch.
    pub refusal: Option<String>,
    last: Option<Instant>,
    in_flight: bool,
}

impl State {
    /// An accepted edit invalidates the frame even while readings are held.
    pub(crate) fn needs_read(&self) -> bool {
        self.last.is_none()
    }

    /// One process's frame and in-flight read do not belong to another.
    pub(crate) fn for_session(&mut self, session: Option<u64>) {
        if self.session != session {
            *self = Self { session, ..Self::default() };
        }
    }

    /// The overrides the game holds, as `id: mode`.
    pub fn overrides(&self) -> Vec<String> {
        self.answer
            .iter()
            .flat_map(|a| a["overrides"].as_array().into_iter().flatten())
            .map(|o| format!("{}: {}", text(&o["id"]), text(&o["mode"])))
            .collect()
    }
}

impl Play {
    /// Whether the paired game offers the passes.
    pub fn render_passes_offered(&self) -> bool {
        self.is_paired() && self.has_method(method::RENDER_PASSES)
    }

    /// Reads the tree when the panel is drawn and the last read is a second old.
    pub fn render_passes_poll(&mut self, now: Instant) {
        if !self.render_passes_offered() || self.render_passes.in_flight {
            return;
        }
        if self.render_passes.last.is_some_and(|t| now.duration_since(t) < EVERY) {
            return;
        }
        self.render_passes.last = Some(now);
        self.render_passes.in_flight = true;
        self.call(method::RENDER_PASSES, Value::Null, Purpose::RenderPasses);
    }

    /// Asks the game to set `id` to `mode` (`off`, `solo` or `on`).
    pub fn render_pass_set(&mut self, id: &str, mode: &str) {
        if !self.render_passes_offered() {
            return;
        }
        self.render_passes.refusal = None;
        self.call(method::RENDER_PASS_SET, json!({"id": id, "mode": mode}), Purpose::RenderPasses);
    }

    /// Releases every override.
    pub fn render_pass_reset(&mut self) {
        if !self.render_passes_offered() {
            return;
        }
        self.render_passes.refusal = None;
        self.call(method::RENDER_PASS_RESET, Value::Null, Purpose::RenderPasses);
    }

    /// The game's answer to one of the three calls.
    pub(super) fn render_passes_answer(&mut self, _app: &mut App, name: &str, result: Result<Value, RpcError>) {
        let s = &mut self.render_passes;
        match (name, result) {
            (method::RENDER_PASSES, Ok(v)) => {
                s.in_flight = false;
                if v["tree"].is_null() {
                    s.received = None;
                    s.note = v["note"].as_str().map(str::to_owned);
                    s.answer = None;
                } else {
                    s.received = Some(Instant::now());
                    s.note = None;
                    s.answer = Some(v);
                }
            }
            (method::RENDER_PASSES, Err(e)) => {
                s.in_flight = false;
                s.note = Some(e.message);
            }
            // A switch changed the tree: read it again at the next frame.
            (_, Ok(_)) => s.last = None,
            (_, Err(e)) => {
                s.last = None;
                s.refusal = Some(e.message);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer() -> Value {
        json!({
            "frame": {"frame": 5, "tick": 3},
            "tree": {
                "frame_ops": [{"id": "frame/clear#0", "kind": "clear", "name": "clear", "mandatory": true,
                               "requested": "on", "effective": "drawn", "writes": ["SceneColour"]}],
                "views": [{"id": "v0", "kind": "view", "view": 0, "slots": [{
                    "id": "v0/opaque", "slot": "opaque", "ops": [
                        {"id": "v0/opaque/world#0", "kind": "stage", "name": "world", "mandatory": true,
                         "requested": "on", "effective": "drawn"},
                        {"id": "v0/opaque/post: glow#0", "kind": "stage", "name": "post: glow", "mandatory": false,
                         "requested": "off", "effective": "skipped", "eye": 1,
                         "bypass_reason": "v0/opaque/post: glow#0 is off (render.pass.set)"}]}]}]
            },
            "passes": [
                {"id": "pass.post", "requested": "on", "scheduled": true},
                {"id": "pass.fog", "requested": "on", "scheduled": false}],
            "overrides": [{"id": "v0/opaque/post: glow#0", "mode": "off"}],
        })
    }

    #[test]
    fn render_pass_rows_list_groups_then_views_slots_ops_then_frame_commands() {
        let r = rows(&answer());
        let ids: Vec<&str> = r.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(
            ids,
            ["passes", "pass.post", "pass.fog", "v0", "v0/opaque", "v0/opaque/world#0", "v0/opaque/post: glow#0", "frame", "frame/clear#0"]
        );
        let glow = &r[6];
        assert_eq!((glow.requested.as_str(), glow.effective.as_str(), glow.eye), ("off", "skipped", Some(1)));
        assert!(glow.settable());
        assert!(glow.reason.as_deref().unwrap().contains("is off"));
        assert!(!r[5].settable(), "a mandatory op has no Off or Solo");
        assert!(!r[3].settable(), "a heading has none");
        assert!(r[1].settable() && r[2].reason.is_some(), "an unscheduled group says so");
        assert_eq!(r[8].label, "clear: SceneColour");
    }

    #[test]
    fn a_scheduled_pass_can_be_skipped_or_only_partly_drawn() {
        let mut v = answer();
        let ops = &mut v["tree"]["views"][0]["slots"][0]["ops"];
        ops[1]["pass"] = json!("pass.post");
        let group = &rows(&v)[1];
        assert_eq!((&*group.requested, &*group.effective), ("on", "skipped"));
        assert!(group.reason.as_deref().unwrap().contains("is off"));
        v["tree"]["views"][0]["slots"][0]["ops"][0]["pass"] = json!("pass.post");
        assert_eq!(rows(&v)[1].effective, "partial");
    }

    #[test]
    fn render_pass_rows_are_empty_without_a_tree() {
        assert!(rows(&json!({"tree": null, "note": "ask again"})).is_empty());
    }

    #[test]
    fn render_pass_answers_keep_the_tree_the_note_and_the_refusal() {
        let mut app = App::new();
        let mut play = Play::new();
        play.render_passes_answer(&mut app, method::RENDER_PASSES, Ok(json!({"tree": null, "note": "ask again"})));
        assert!(play.render_passes.answer.is_none());
        assert_eq!(play.render_passes.note.as_deref(), Some("ask again"));
        play.render_passes_answer(&mut app, method::RENDER_PASSES, Ok(answer()));
        assert!(play.render_passes.note.is_none());
        assert_eq!(play.render_passes.overrides(), ["v0/opaque/post: glow#0: off"]);
        let why = "v0/opaque/world#0: mandatory (it belongs to no pass)";
        play.render_passes_answer(&mut app, method::RENDER_PASS_SET, Err(RpcError::new(agent_proto::code::INVALID_PARAMS, why)));
        assert_eq!(play.render_passes.refusal.as_deref(), Some(why));
        play.render_passes_answer(&mut app, method::RENDER_PASS_RESET, Ok(json!({"overrides": []})));
        assert!(play.render_passes.last.is_none(), "a switch makes the next frame read again");
    }

    #[test]
    fn a_failed_read_preserves_the_last_age_and_repairing_discards_it() {
        let mut app = App::new();
        let mut play = Play::new();
        play.render_passes.for_session(Some(1));
        play.render_passes_answer(&mut app, method::RENDER_PASSES, Ok(answer()));
        let received = play.render_passes.received.unwrap();
        let error = RpcError::new(agent_proto::code::INVALID_PARAMS, "No frame");
        play.render_passes_answer(&mut app, method::RENDER_PASSES, Err(error));
        assert_eq!(play.render_passes.received, Some(received));
        assert!(play.render_passes.answer.is_some());
        assert_eq!(play.render_passes.note.as_deref(), Some("No frame"));
        play.render_passes.for_session(Some(2));
        assert!(play.render_passes.answer.is_none());
        assert!(play.render_passes.received.is_none());
        assert!(play.render_passes.note.is_none());
        assert!(play.render_passes.needs_read());
    }

    #[test]
    fn render_pass_polls_and_switches_wait_for_a_game_that_offers_them() {
        let mut play = Play::new();
        play.render_passes_poll(Instant::now());
        play.render_pass_set("pass.fog", "off");
        play.render_pass_reset();
        assert!(!play.render_passes.in_flight, "no game, no call");
        assert!(play.render_passes.last.is_none());
    }
}
