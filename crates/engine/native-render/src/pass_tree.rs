//! The executed frame graph as a tree, and the private overrides on it
//! (docs/extensions/agent/agent-api-render-passes.md, `render.passes`).
//!
//! The frame graph's walk ([`crate::frame_graph`]) tells a [`Recorder`] each
//! stage it reached, with its view, eye, slot, attachments and what became
//! of it; at the walk's end the record is [`publish`]ed. The agent's
//! `render.passes` reads the newest one ([`latest`]) as a tree, and
//! `render.pass.set` / `render.pass.reset` change the [`Overrides`] the walk
//! asks ([`Overrides::decide`]) before each stage.
//!
//! An override only skips a stage the frame would have drawn: it never
//! writes a package, the sim or the scene. A skipped stage records nothing,
//! so the attachments it would have drawn on keep their contents (an
//! identity pass: the stages draw in place on the bound colour and depth).
//! A stage that belongs to no [`Pass`] is mandatory: later stages read what
//! it leaves, no safe bypass is known, and it always draws.
//!
//! Ids: a pass group is its toggle's name (`pass.post`); a stage is
//! `v<view>/<slot>/<name>#<n>` for its n-th run in that view and slot;
//! graph-level commands are `frame/clear#<n>` and `frame/copy#<n>`.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::time::{Duration};
use timeline::host_clock::Instant;

use crate::passes::{self, Pass};

/// What an override asks of an op or a pass group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Off,
    Solo,
    On,
}

impl Mode {
    pub fn parse(s: &str) -> Option<Mode> {
        match s {
            "off" => Some(Mode::Off),
            "solo" => Some(Mode::Solo),
            "on" => Some(Mode::On),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Solo => "solo",
            Mode::On => "on",
        }
    }
}

/// What an op is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Stage,
    Clear,
    Copy,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Stage => "stage",
            Kind::Clear => "clear",
            Kind::Copy => "copy",
        }
    }
}

/// Why an op did not draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Bypass {
    /// Its id is off.
    Off(String),
    /// Its pass group's id is off.
    GroupOff(String),
    /// Another id is solo and this is not it nor in its group.
    SoloElsewhere,
    /// The pass's `render.toggle` (`pass.*`) is off.
    Toggle(&'static str),
}

impl Bypass {
    pub fn reason(&self) -> String {
        match self {
            Bypass::Off(id) => format!("{id} is off (render.pass.set)"),
            Bypass::GroupOff(id) => format!("its pass group {id} is off (render.pass.set)"),
            Bypass::SoloElsewhere => "another op or pass is solo (render.pass.set)".into(),
            Bypass::Toggle(t) => format!("render.toggle {t} is off"),
        }
    }
}

/// One op the walk reached.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Walked {
    pub id: String,
    pub kind: Kind,
    pub order: u32,
    pub view: Option<u8>,
    pub eye: Option<u8>,
    pub slot: Option<&'static str>,
    pub name: &'static str,
    pub pass: Option<Pass>,
    pub reads: Vec<String>,
    pub writes: Vec<String>,
    /// `None`: it drew.
    pub bypassed: Option<Bypass>,
}

impl Walked {
    /// No safe bypass: it belongs to no pass.
    pub fn mandatory(&self) -> bool {
        self.pass.is_none()
    }
}

/// The id of a stage's `ordinal`-th run in `view`'s `slot`.
pub fn stage_id(view: u8, slot: &str, name: &str, ordinal: u32) -> String {
    format!("v{view}/{slot}/{name}#{ordinal}")
}

/// The id of a graph command's `ordinal`-th run: `clear` or `copy`.
pub fn command_id(what: &str, ordinal: u32) -> String {
    format!("frame/{what}#{ordinal}")
}

/// The overrides: id to mode, `On` never stored.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overrides(pub BTreeMap<String, Mode>);

impl Overrides {
    pub fn mode(&self, id: &str) -> Mode {
        self.0.get(id).copied().unwrap_or(Mode::On)
    }

    fn any_solo(&self) -> bool {
        self.0.values().any(|m| *m == Mode::Solo)
    }

    /// Whether an op of `id` in `pass` draws under these overrides and the
    /// live pass toggle: `None` draws. A mandatory op (no pass) always does.
    pub fn decide(&self, id: &str, pass: Option<Pass>, toggle_drawn: bool) -> Option<Bypass> {
        let pass = pass?;
        if !toggle_drawn {
            return Some(Bypass::Toggle(pass.toggle()));
        }
        let group = pass.toggle();
        if self.mode(id) == Mode::Off {
            return Some(Bypass::Off(id.into()));
        }
        if self.mode(group) == Mode::Off {
            return Some(Bypass::GroupOff(group.into()));
        }
        if self.any_solo() && self.mode(id) != Mode::Solo && self.mode(group) != Mode::Solo {
            return Some(Bypass::SoloElsewhere);
        }
        None
    }
}

/// Why `render.pass.set` refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The op is mandatory: no pass covers it.
    Mandatory(String),
    Unknown(String),
}

impl Refused {
    pub fn message(&self) -> String {
        match self {
            Refused::Mandatory(id) => format!(
                "{id}: mandatory (it belongs to no pass: stages after it read what it leaves, so it always draws)"
            ),
            Refused::Unknown(id) => format!("{id}: no such op or pass in the last frame (render.passes lists them)"),
        }
    }
}

/// Whether `id` may be set, against the ops of the last frame.
pub fn check_settable(ops: &[Walked], id: &str) -> Result<(), Refused> {
    if Pass::ALL.iter().any(|p| p.toggle() == id) {
        return Ok(());
    }
    match ops.iter().find(|o| o.id == id) {
        None => Err(Refused::Unknown(id.into())),
        Some(o) if o.mandatory() => Err(Refused::Mandatory(id.into())),
        Some(_) => Ok(()),
    }
}

/// The frame as nested nodes: views, their slots, their ops, in walk order,
/// with the graph's own commands apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Nested<'a> {
    pub frame: Vec<&'a Walked>,
    pub views: Vec<(u8, Vec<(&'static str, Vec<&'a Walked>)>)>,
}

pub fn nest(ops: &[Walked]) -> Nested<'_> {
    let mut out = Nested { frame: Vec::new(), views: Vec::new() };
    for op in ops {
        let (Some(view), Some(slot)) = (op.view, op.slot) else {
            out.frame.push(op);
            continue;
        };
        let at = match out.views.iter().position(|(v, _)| *v == view) {
            Some(i) => i,
            None => {
                out.views.push((view, Vec::new()));
                out.views.len() - 1
            }
        };
        let slots = &mut out.views[at].1;
        match slots.iter_mut().find(|(s, _)| *s == slot) {
            Some((_, list)) => list.push(op),
            None => slots.push((slot, vec![op])),
        }
    }
    out
}

/// The passes none of the last frame's ops belong to: scheduled nowhere.
pub fn unscheduled(ops: &[Walked]) -> Vec<Pass> {
    Pass::ALL.into_iter().filter(|p| !ops.iter().any(|o| o.pass == Some(*p))).collect()
}

/// One walk's record, built stage by stage.
#[derive(Debug, Default)]
pub struct Recorder {
    ops: Vec<Walked>,
    counts: Vec<(String, u32)>,
    /// The walk's eye, for a two-eye draw.
    pub eye: Option<u8>,
}

impl Recorder {
    /// A record for the walk that starts now: on the eye being walked.
    pub fn new() -> Self {
        let eye = EYE.load(Ordering::Relaxed);
        Self { eye: (eye != NO_EYE).then_some(eye), ..Self::default() }
    }

    fn next(&mut self, key: String) -> u32 {
        match self.counts.iter_mut().find(|(k, _)| *k == key) {
            Some((_, n)) => {
                *n += 1;
                *n - 1
            }
            None => {
                self.counts.push((key, 1));
                0
            }
        }
    }

    /// The id the next stage of `name` in `view`'s `slot` has.
    pub fn next_stage_id(&mut self, view: u8, slot: &str, name: &str) -> String {
        let n = self.next(format!("v{view}/{slot}/{name}"));
        stage_id(view, slot, name, n)
    }

    /// The id the next graph command of `what` has.
    pub fn next_command_id(&mut self, what: &str) -> String {
        let n = self.next(format!("frame/{what}"));
        command_id(what, n)
    }

    pub fn push(&mut self, mut op: Walked) {
        op.order = self.ops.len() as u32;
        op.eye = self.eye;
        self.ops.push(op);
    }

    pub fn ops(&self) -> &[Walked] {
        &self.ops
    }
}

/// The newest frame's ops, and the frame they belong to.
#[derive(Clone, Debug, Default)]
pub struct Executed {
    pub frame: u64,
    pub tick: u64,
    pub ops: Vec<Walked>,
}

struct State {
    overrides: Overrides,
    latest: Option<Executed>,
}

static STATE: Mutex<State> = Mutex::new(State { overrides: Overrides(BTreeMap::new()), latest: None });
static ACTIVE: AtomicBool = AtomicBool::new(false);
static EYE: AtomicU8 = AtomicU8::new(NO_EYE);
const NO_EYE: u8 = u8::MAX;
static WANTED_UNTIL_MS: AtomicU64 = AtomicU64::new(0);

fn lock() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn now_ms() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

/// How long a `render.passes` call keeps the walk recording.
const WANT_FOR: Duration = Duration::from_secs(5);

/// The eye the walks that follow draw, or `None` outside a two-eye draw.
pub fn set_eye(eye: Option<usize>) {
    EYE.store(eye.map_or(NO_EYE, |e| e as u8), Ordering::Relaxed);
}

/// Asks the walk to record for the next few seconds.
pub fn want() {
    WANTED_UNTIL_MS.store(now_ms() + WANT_FOR.as_millis() as u64, Ordering::Relaxed);
}

/// Whether a walk starting now records: a recent [`want`] or any override.
pub fn tracking() -> bool {
    ACTIVE.load(Ordering::Relaxed) || now_ms() < WANTED_UNTIL_MS.load(Ordering::Relaxed)
}

/// The overrides now.
pub fn overrides() -> Overrides {
    lock().overrides.clone()
}

/// Sets `id` to `mode` (`On` releases it). Off and solo are checked against
/// the last frame first.
pub fn set(id: &str, mode: Mode) -> Result<(), Refused> {
    let mut s = lock();
    if mode != Mode::On {
        let ops = s.latest.as_ref().map(|e| e.ops.as_slice()).unwrap_or(&[]);
        check_settable(ops, id)?;
    }
    if mode == Mode::On {
        s.overrides.0.remove(id);
    } else {
        s.overrides.0.insert(id.into(), mode);
    }
    ACTIVE.store(!s.overrides.0.is_empty(), Ordering::Relaxed);
    Ok(())
}

/// Releases every override.
pub fn reset() {
    let mut s = lock();
    s.overrides.0.clear();
    ACTIVE.store(false, Ordering::Relaxed);
}

/// Whether `pass`'s live toggle lets it draw.
pub fn toggle_drawn(pass: Option<Pass>) -> bool {
    passes::stage_drawn(pass)
}

/// A walk of frame `frame`/`tick` ended with `rec`. A second walk of the
/// same frame (the other eye) adds to the first.
pub fn publish(frame: u64, tick: u64, rec: Recorder) {
    let mut s = lock();
    match &mut s.latest {
        Some(e) if e.frame == frame && e.tick == tick => {
            let base = e.ops.len() as u32;
            e.ops.extend(rec.ops.into_iter().map(|mut o| {
                o.order += base;
                o
            }));
        }
        latest => *latest = Some(Executed { frame, tick, ops: rec.ops }),
    }
}

/// The newest frame's record.
pub fn latest() -> Option<Executed> {
    lock().latest.clone()
}

/// `render.passes`' answer: the newest frame's tree (`null` until a walk has
/// been recorded: the call asks for one), the pass groups, what is
/// unscheduled and the overrides now.
pub fn passes_json(latest: Option<&Executed>, overrides: &Overrides) -> serde_json::Value {
    use serde_json::{Value, json};
    let op_json = |o: &Walked| -> Value {
        let requested = {
            let own = overrides.mode(&o.id);
            let group = o.pass.map(|p| overrides.mode(p.toggle())).unwrap_or(Mode::On);
            if own != Mode::On { own } else { group }
        };
        json!({
            "id": o.id,
            "kind": o.kind.name(),
            "order": o.order,
            "name": o.name,
            "view": o.view,
            "eye": o.eye,
            "slot": o.slot,
            "pass": o.pass.map(|p| p.toggle()),
            "reads": o.reads,
            "writes": o.writes,
            "mandatory": o.mandatory(),
            "requested": requested.name(),
            "effective": if o.bypassed.is_some() { "skipped" } else { "drawn" },
            "bypass_reason": o.bypassed.as_ref().map(Bypass::reason),
            "bypass": if o.mandatory() { Value::Null } else {
                json!("identity: the stage records nothing; its colour and depth attachments keep their contents")
            },
        })
    };
    let overrides_json = overrides_list_of(overrides);
    let Some(e) = latest else {
        return json!({
            "frame": null,
            "tree": null,
            "overrides": overrides_json,
            "note": "no frame recorded yet: this call asked the renderer to record; call again",
        });
    };
    let nested = nest(&e.ops);
    let views: Vec<Value> = nested
        .views
        .iter()
        .map(|(view, slots)| {
            let slots: Vec<Value> = slots
                .iter()
                .map(|(slot, ops)| {
                    json!({"id": format!("v{view}/{slot}"), "kind": "slot", "slot": slot,
                           "ops": ops.iter().map(|o| op_json(o)).collect::<Vec<_>>()})
                })
                .collect();
            json!({"id": format!("v{view}"), "kind": "view", "view": view, "slots": slots})
        })
        .collect();
    let groups: Vec<Value> = Pass::ALL
        .iter()
        .map(|p| {
            let members: Vec<&str> =
                e.ops.iter().filter(|o| o.pass == Some(*p)).map(|o| o.id.as_str()).collect();
            let m = overrides.mode(p.toggle());
            json!({
                "id": p.toggle(),
                "kind": "pass",
                "about": p.about(),
                "requested": m.name(),
                "toggle_on": passes::drawn(*p),
                "ops": members,
                "scheduled": !members.is_empty(),
            })
        })
        .collect();
    let unscheduled: Vec<Value> = unscheduled(&e.ops)
        .into_iter()
        .map(|p| json!({"id": p.toggle(), "reason": "no stage of this pass was scheduled in the last frame"}))
        .collect();
    json!({
        "frame": {"frame": e.frame, "tick": e.tick},
        "tree": {"frame_ops": nested.frame.iter().map(|o| op_json(o)).collect::<Vec<_>>(), "views": views},
        "passes": groups,
        "unscheduled": unscheduled,
        "overrides": overrides_json,
        "ops": e.ops.len(),
    })
}

/// `render.pass.set {id, mode}`: sets the override, and answers the
/// overrides now. The error is the refusal's message.
pub fn pass_set(params: &serde_json::Value) -> Result<serde_json::Value, String> {
    use serde_json::json;
    let id = params.get("id").and_then(|v| v.as_str()).ok_or("id: the op or pass id (render.passes lists them)")?;
    let mode = params
        .get("mode")
        .and_then(|v| v.as_str())
        .and_then(Mode::parse)
        .ok_or("mode: off, solo or on")?;
    set(id, mode).map_err(|r| r.message())?;
    Ok(json!({"id": id, "mode": mode.name(), "overrides": overrides_list_of(&overrides())}))
}

/// `render.pass.reset`: releases every override.
pub fn pass_reset() -> serde_json::Value {
    reset();
    serde_json::json!({"overrides": overrides_list_of(&overrides())})
}

fn overrides_list_of(o: &Overrides) -> Vec<serde_json::Value> {
    o.0.iter().map(|(id, m)| serde_json::json!({"id": id, "mode": m.name()})).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(id: &str, pass: Option<Pass>) -> Walked {
        Walked {
            id: id.into(),
            kind: Kind::Stage,
            order: 0,
            view: Some(0),
            eye: None,
            slot: Some("opaque"),
            name: "n",
            pass,
            reads: vec![],
            writes: vec![],
            bypassed: None,
        }
    }

    fn ov(list: &[(&str, Mode)]) -> Overrides {
        Overrides(list.iter().map(|(k, m)| (k.to_string(), *m)).collect())
    }

    #[test]
    fn ids_count_each_runs_ordinal_within_its_view_and_slot() {
        let mut r = Recorder::default();
        assert_eq!(r.next_stage_id(0, "opaque", "post: glow"), "v0/opaque/post: glow#0");
        assert_eq!(r.next_stage_id(0, "opaque", "post: glow"), "v0/opaque/post: glow#1");
        assert_eq!(r.next_stage_id(1, "opaque", "post: glow"), "v1/opaque/post: glow#0");
        assert_eq!(r.next_command_id("clear"), "frame/clear#0");
        assert_eq!(r.next_command_id("clear"), "frame/clear#1");
    }

    #[test]
    fn no_override_draws_everything() {
        let o = Overrides::default();
        assert_eq!(o.decide("a", Some(Pass::Post), true), None);
        assert_eq!(o.decide("a", None, true), None);
    }

    #[test]
    fn off_skips_the_op_or_its_group_and_names_why() {
        let o = ov(&[("a", Mode::Off), ("pass.fog", Mode::Off)]);
        assert_eq!(o.decide("a", Some(Pass::Post), true), Some(Bypass::Off("a".into())));
        assert_eq!(o.decide("b", Some(Pass::Post), true), None, "another op of the group");
        assert_eq!(o.decide("b", Some(Pass::Fog), true), Some(Bypass::GroupOff("pass.fog".into())));
    }

    #[test]
    fn solo_bypasses_every_other_optional_op_and_never_a_mandatory_one() {
        let o = ov(&[("a", Mode::Solo)]);
        assert_eq!(o.decide("a", Some(Pass::Post), true), None);
        assert_eq!(o.decide("b", Some(Pass::Post), true), Some(Bypass::SoloElsewhere));
        assert_eq!(o.decide("m", None, true), None, "mandatory");
        let g = ov(&[("pass.post", Mode::Solo)]);
        assert_eq!(g.decide("x", Some(Pass::Post), true), None, "a solo group draws its ops");
        assert_eq!(g.decide("x", Some(Pass::Fog), true), Some(Bypass::SoloElsewhere));
    }

    #[test]
    fn off_beats_solo_and_a_live_toggle_is_named() {
        let o = ov(&[("a", Mode::Solo), ("pass.post", Mode::Off)]);
        assert_eq!(o.decide("a", Some(Pass::Post), true), Some(Bypass::GroupOff("pass.post".into())));
        assert_eq!(Overrides::default().decide("a", Some(Pass::Sky), false), Some(Bypass::Toggle("pass.sky")));
    }

    #[test]
    fn a_mandatory_op_refuses_by_name_and_an_unknown_id_too() {
        let ops = [op("v0/opaque/world#0", None), op("v0/opaque/glow#0", Some(Pass::Post))];
        assert_eq!(check_settable(&ops, "v0/opaque/glow#0"), Ok(()));
        assert_eq!(check_settable(&ops, "pass.fog"), Ok(()));
        let e = check_settable(&ops, "v0/opaque/world#0").unwrap_err();
        assert_eq!(e, Refused::Mandatory("v0/opaque/world#0".into()));
        assert!(e.message().contains("mandatory"));
        assert!(matches!(check_settable(&ops, "nope"), Err(Refused::Unknown(_))));
    }

    #[test]
    fn the_tree_nests_views_then_slots_and_keeps_commands_apart() {
        let mut clear = op("frame/clear#0", None);
        clear.view = None;
        clear.slot = None;
        clear.kind = Kind::Clear;
        let mut other = op("v0/transparents/x#0", Some(Pass::Fog));
        other.slot = Some("transparents");
        let mut second = op("v1/opaque/y#0", Some(Pass::Sky));
        second.view = Some(1);
        let ops = vec![clear, op("v0/opaque/a#0", None), other, second, op("v0/opaque/b#0", None)];
        let n = nest(&ops);
        assert_eq!(n.frame.len(), 1);
        assert_eq!(n.views.len(), 2);
        assert_eq!(n.views[0].0, 0);
        assert_eq!(n.views[0].1[0].0, "opaque");
        assert_eq!(n.views[0].1[0].1.len(), 2, "both opaque ops under one slot");
        assert_eq!(n.views[0].1[1].0, "transparents");
        assert_eq!(n.views[1].0, 1);
    }

    #[test]
    fn a_pass_with_no_stage_is_listed_unscheduled() {
        let ops = [op("a", Some(Pass::Post))];
        let u = unscheduled(&ops);
        assert!(!u.contains(&Pass::Post));
        assert!(u.contains(&Pass::Fog));
    }

    /// The global state is one process-wide table: one test drives it.
    #[test]
    fn set_and_reset_change_only_the_override_table_and_a_second_eye_adds_to_its_frame() {
        let mut a = Recorder::default();
        a.push(op("v0/opaque/glow#0", Some(Pass::Post)));
        a.push(op("v0/opaque/world#0", None));
        publish(7, 3, a);
        let mut b = Recorder { eye: Some(1), ..Default::default() };
        b.push(op("v0/opaque/glow#0", Some(Pass::Post)));
        publish(7, 3, b);
        let l = latest().unwrap();
        assert_eq!(l.ops.len(), 3);
        assert_eq!(l.ops[2].order, 2);
        assert_eq!(l.ops[2].eye, Some(1));

        reset();
        assert!(!tracking() || overrides().0.is_empty());
        set("v0/opaque/glow#0", Mode::Off).unwrap();
        assert!(tracking());
        assert_eq!(overrides().mode("v0/opaque/glow#0"), Mode::Off);
        assert!(matches!(set("v0/opaque/world#0", Mode::Solo), Err(Refused::Mandatory(_))));
        assert_eq!(overrides().0.len(), 1, "a refusal changes nothing");
        set("v0/opaque/glow#0", Mode::On).unwrap();
        assert!(overrides().0.is_empty());
        set("pass.fog", Mode::Solo).unwrap();
        reset();
        assert!(overrides().0.is_empty());

        let mut c = Recorder::default();
        c.push(op("y", None));
        publish(8, 4, c);
        assert_eq!(latest().unwrap().ops.len(), 1, "a new frame replaces the record");
    }

    #[test]
    fn the_tree_json_carries_the_fields_the_design_names() {
        let mut glow = op("v0/opaque/post: glow#0", Some(Pass::Post));
        glow.reads = vec!["Target(5)".into()];
        glow.writes = vec!["SceneColour".into()];
        glow.eye = Some(1);
        glow.bypassed = Some(Bypass::Off("v0/opaque/post: glow#0".into()));
        let mut world = op("v0/opaque/world#0", None);
        world.order = 1;
        let e = Executed { frame: 9, tick: 4, ops: vec![glow, world] };
        let o = ov(&[("v0/opaque/post: glow#0", Mode::Off)]);
        let v = passes_json(Some(&e), &o);
        let ops = &v["tree"]["views"][0]["slots"][0]["ops"];
        assert_eq!(ops[0]["id"], "v0/opaque/post: glow#0");
        assert_eq!(ops[0]["requested"], "off");
        assert_eq!(ops[0]["effective"], "skipped");
        assert_eq!(ops[0]["eye"], 1);
        assert_eq!(ops[0]["reads"][0], "Target(5)");
        assert_eq!(ops[0]["writes"][0], "SceneColour");
        assert!(ops[0]["bypass_reason"].as_str().unwrap().contains("is off"));
        assert_eq!(ops[0]["mandatory"], false);
        assert_eq!(ops[1]["mandatory"], true);
        assert_eq!(ops[1]["effective"], "drawn");
        assert!(ops[1]["bypass"].is_null());
        let fog = v["passes"].as_array().unwrap().iter().find(|p| p["id"] == "pass.fog").unwrap();
        assert_eq!(fog["scheduled"], false);
        assert!(v["unscheduled"].as_array().unwrap().iter().any(|u| u["id"] == "pass.fog"));
        assert_eq!(v["overrides"][0]["mode"], "off");
        assert!(passes_json(None, &Overrides::default())["tree"].is_null());
    }

    #[test]
    fn a_group_override_reads_back_as_the_ops_requested_state() {
        let e = Executed { frame: 1, tick: 1, ops: vec![op("a", Some(Pass::Fog))] };
        let v = passes_json(Some(&e), &ov(&[("pass.fog", Mode::Solo)]));
        assert_eq!(v["tree"]["views"][0]["slots"][0]["ops"][0]["requested"], "solo");
    }

    #[test]
    fn set_params_are_checked_by_name() {
        use serde_json::json;
        assert!(pass_set(&json!({})).unwrap_err().starts_with("id:"));
        assert!(pass_set(&json!({"id": "pass.fog", "mode": "dim"})).unwrap_err().starts_with("mode:"));
    }
}
