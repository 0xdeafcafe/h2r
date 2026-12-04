//! The Engine bench's session (docs/apps/studio/frame.md, "The game"): the
//! paired game's render pass groups and frame timing, held on the
//! [`Bridge`](super::pair::Bridge) so the window and the agent API read the
//! same rows.
//!
//! Nothing here is Studio's own measure. The pass groups are the game's
//! `render.passes` answer (the same one the Render Passes panel reads) and
//! the perf rows are its `profile.capture` answer over a short window, so
//! the bench's numbers are the ones `h2 agent render.passes` and
//! `h2 agent profile.capture` print. A toggle is `render.pass.set` and
//! `render.pass.reset`, the game's private view overrides: no package, tag
//! or sim state changes.
use std::time::{Duration, Instant};

use agent_proto::hot::method;
use serde_json::{Value, json};

use super::Play;
use super::link::Purpose;
use crate::app::App;

/// `profile.capture`'s window, in game ticks (a second at 30 Hz).
pub const WINDOW_TICKS: u64 = 30;

/// How often the bench asks again while it is drawn.
const EVERY: Duration = Duration::from_secs(2);

/// One switch of the bench: a pass group of the game's frame graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toggle {
    /// The group's id as the game names it (`pass.post`).
    pub id: String,
    /// The group's name without its `pass.` prefix, for the box's label.
    pub label: String,
    /// Whether the group is on: not turned off or soloed away.
    pub on: bool,
    /// Whether the last frame scheduled the group at all.
    pub scheduled: bool,
}

/// One timing row: the game's `PhaseStats`, in milliseconds.
#[derive(Clone, Debug, PartialEq)]
pub struct PerfRow {
    pub label: String,
    pub mean: f64,
    pub p95: f64,
    pub max: f64,
}

/// The frame timing the bench shows: whole frames, then one row per phase
/// the game measured (`cpu`, `submit`, `gpu-wait`, `render`, ...), then the
/// window's frame rate.
#[derive(Clone, Debug, PartialEq)]
pub struct Perf {
    pub frames: u64,
    pub fps: f64,
    pub rows: Vec<PerfRow>,
}

/// The pass groups of a `render.passes` answer, in the game's order.
pub fn toggles(passes: &Value) -> Vec<Toggle> {
    passes["passes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|g| {
            let id = g["id"].as_str().unwrap_or_default().to_owned();
            Toggle {
                label: id.strip_prefix("pass.").unwrap_or(&id).to_owned(),
                on: g["requested"].as_str().unwrap_or("on") != "off",
                scheduled: g["scheduled"].as_bool().unwrap_or(false),
                id,
            }
        })
        .collect()
}

fn stats_row(label: &str, s: &Value) -> Option<PerfRow> {
    Some(PerfRow {
        label: label.to_owned(),
        mean: s["mean"].as_f64()?,
        p95: s["p95"].as_f64()?,
        max: s["max"].as_f64()?,
    })
}

/// The timing rows of a `profile.capture` answer: `frame`, `busy`, then each
/// phase by name. A phase the game did not measure has no row.
pub fn perf(capture: &Value) -> Option<Perf> {
    let mut rows: Vec<PerfRow> = ["frame_ms", "busy_ms"]
        .iter()
        .filter_map(|k| stats_row(k.trim_end_matches("_ms"), &capture[*k]))
        .collect();
    if rows.is_empty() {
        return None;
    }
    for (name, s) in capture["phases"].as_object().into_iter().flatten() {
        rows.extend(stats_row(name, s));
    }
    Some(Perf {
        frames: capture["frames"].as_u64().unwrap_or(0),
        fps: capture["fps"].as_f64().unwrap_or(0.0),
        rows,
    })
}

/// A change the agent API asks of the game's passes, taken once a frame
/// (the API has no link of its own).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// `render.pass.set`: `mode` is `off`, `solo` or `on`.
    Set { id: String, mode: String },
    /// `render.pass.reset`.
    Reset,
    /// `render.mode`: the mode's name (`lit` resets).
    Mode(String),
    /// The World's Lighting menu or `world.lighting`: the choice, already
    /// held in [`Engine::lighting`]; [`Play::engine_pump`] applies it.
    Lighting(Lighting),
}

/// The game's `settings.set`.
const SETTINGS_SET: &str = "settings.set";

/// The lighting the game runs under (`graphics.lighting`, `H2_LIGHTING`;
/// docs/rewrites/native-render/post/graphics-options.md, row "Lighting").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lighting {
    Retail,
    Vibey,
    Dynamic,
}

impl Lighting {
    pub const ALL: [Lighting; 3] = [Lighting::Retail, Lighting::Vibey, Lighting::Dynamic];

    /// The name `graphics.lighting` and `H2_LIGHTING` take.
    pub fn name(self) -> &'static str {
        match self {
            Self::Retail => "retail",
            Self::Vibey => "vibey",
            Self::Dynamic => "dynamic",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Retail => "Retail",
            Self::Vibey => "Vibey",
            Self::Dynamic => "Dynamic",
        }
    }

    /// The menu's one line for the choice.
    pub fn blurb(self) -> &'static str {
        match self {
            Self::Retail => "the game's own lights; changes live",
            Self::Vibey => "a live sun with shadows and the 16 best lights per pixel; changes live",
            Self::Dynamic => "the live sun over split lightmaps; relaunches Studio's game",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.name().eq_ignore_ascii_case(text.trim()))
    }

    /// Whether the running game takes it as a setting; Dynamic is launch only.
    pub fn live(self) -> bool {
        self != Self::Dynamic
    }

    /// The `H2_LIGHTING` value a launch carries: Dynamic only. A live
    /// mode is sent as a setting once the game pairs.
    pub fn launch_env(self) -> Option<&'static str> {
        (!self.live()).then(|| self.name())
    }
}

/// What the game gets for a chosen lighting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightingStep {
    /// `settings.set graphics.lighting`.
    Set(&'static str),
    /// Start Studio's own game again with the launch env.
    Relaunch,
    /// Nothing to send: the game already runs it.
    Hold,
}

/// How a choice reaches a game. `dynamic` is whether the running game was
/// launched under `H2_LIGHTING=dynamic`, which locks the row, so leaving
/// Dynamic is a relaunch too.
pub fn lighting_step(choice: Lighting, dynamic: bool) -> LightingStep {
    match (choice, dynamic) {
        (Lighting::Dynamic, true) => LightingStep::Hold,
        (Lighting::Dynamic, false) => LightingStep::Relaunch,
        (_, true) => LightingStep::Relaunch,
        (live, false) => LightingStep::Set(live.name()),
    }
}

/// The World's projections of the game's picture and each one's fold of
/// modes, base mode first (docs/apps/studio/inspect.md, "Views"). `Full`
/// has one mode and so no fold.
pub const PROJECTIONS: [(&str, &[&str]); 3] = [
    ("Preview", &["wireframe", "normals", "depth", "overdraw"]),
    ("Lighting & art", &["lightmap", "lightmap_density", "lightmap_seams", "lights"]),
    ("Full", &["lit"]),
];

/// The index in [`PROJECTIONS`] of the projection `mode` belongs to
/// (`Full` for `lit` and for a name no projection lists).
pub fn projection_of(mode: &str) -> usize {
    PROJECTIONS.iter().position(|(_, modes)| modes.contains(&mode)).unwrap_or(2)
}

/// What the bench holds of the game, as the last answers left it.
#[derive(Debug, Default)]
pub struct Engine {
    /// The last `render.passes` answer with a tree.
    pub passes: Option<Value>,
    /// The last `profile.capture` answer.
    pub capture: Option<Value>,
    /// The game's note or refusal, when a call did not answer.
    pub note: Option<String>,
    /// Left by `bench.engine` and `inspect.mode`, taken by [`Play::engine_pump`].
    pub asks: Vec<Ask>,
    /// The view's mode as the game last answered it (`render.mode`); `None`
    /// is `lit`.
    pub mode: Option<String>,
    /// The lighting chosen in this Studio session (`None`: the game's own
    /// setting); applied to each game Studio starts.
    pub lighting: Option<Lighting>,
    /// The launch the chosen live lighting was last sent for.
    pub lighting_sent: u32,
    /// Set by a read of the bench (the window drawing it, `bench.engine`)
    /// and taken by the next pump: the game is asked only for a bench
    /// someone looks at.
    pub wanted: bool,
    last: Option<Instant>,
    in_flight: bool,
}

impl Engine {
    /// Choose the lighting: kept for the session and left for the game.
    pub fn choose_lighting(&mut self, mode: Lighting) {
        self.lighting = Some(mode);
        self.asks.push(Ask::Lighting(mode));
    }

    pub fn toggles(&self) -> Vec<Toggle> {
        self.passes.as_ref().map(toggles).unwrap_or_default()
    }

    pub fn perf(&self) -> Option<Perf> {
        self.capture.as_ref().and_then(perf)
    }

    /// The bench's rows as `bench.engine` answers them.
    pub fn json(&self, paired: bool, offered: bool) -> Value {
        let toggles: Vec<Value> = self
            .toggles()
            .into_iter()
            .map(|t| json!({"id": t.id, "label": t.label, "on": t.on, "scheduled": t.scheduled}))
            .collect();
        let perf = self.perf().map(|p| {
            json!({
                "frames": p.frames,
                "fps": p.fps,
                "rows": p.rows.iter().map(|r| json!({
                    "label": r.label, "mean_ms": r.mean, "p95_ms": r.p95, "max_ms": r.max,
                })).collect::<Vec<_>>(),
            })
        });
        let overrides: Vec<Value> = self
            .passes
            .iter()
            .flat_map(|a| a["overrides"].as_array().into_iter().flatten().cloned())
            .collect();
        json!({
            "paired": paired,
            "offered": offered,
            "passes": toggles,
            "overrides": overrides,
            "perf": perf,
            "note": self.note,
        })
    }
}

impl Play {
    /// Whether the paired game answers the bench's reads.
    pub fn engine_offered(&self) -> bool {
        self.is_paired() && self.has_method(method::RENDER_PASSES)
    }

    /// Once a frame: the asks the agent API left go to the game, and the
    /// passes and timing are read again when the bench was read (`wanted`)
    /// and the last read is old.
    pub fn engine_pump(&mut self, app: &mut App, now: Instant) {
        if !self.engine_offered() {
            // A lighting choice is Studio's, kept for the next game; one
            // that needs the game relaunched still reaches Studio's own.
            let relaunch = app
                .pairing
                .engine
                .asks
                .iter()
                .any(|a| matches!(a, Ask::Lighting(l) if lighting_step(*l, self.launched_dynamic) == LightingStep::Relaunch));
            app.pairing.engine.asks.clear();
            if relaunch && self.child.is_some() {
                self.relaunch_for_lighting(app);
            }
            return;
        }
        for ask in std::mem::take(&mut app.pairing.engine.asks) {
            match ask {
                Ask::Set { id, mode } => self.render_pass_set(&id, &mode),
                Ask::Reset => self.render_pass_reset(),
                Ask::Mode(name) => self.call(method::RENDER_MODE, json!({"name": name}), Purpose::Engine),
                Ask::Lighting(choice) => match lighting_step(choice, self.launched_dynamic) {
                    LightingStep::Set(name) => self.send_lighting(app, name),
                    LightingStep::Relaunch if self.child.is_some() => {
                        self.relaunch_for_lighting(app);
                        break;
                    }
                    LightingStep::Relaunch => app.info(format!(
                        "Lighting: {} applies to the game Studio starts; this one was not started here",
                        choice.label()
                    )),
                    LightingStep::Hold => {}
                },
            }
        }
        // Each game Studio starts takes the chosen live lighting once.
        if let Some(choice) = app.pairing.engine.lighting
            && self.child.is_some()
            && app.pairing.engine.lighting_sent != self.launches
            && let LightingStep::Set(name) = lighting_step(choice, self.launched_dynamic)
        {
            self.send_lighting(app, name);
        }
        let e = &mut app.pairing.engine;
        let wanted = std::mem::take(&mut e.wanted);
        if !wanted || e.in_flight || e.last.is_some_and(|t| now.duration_since(t) < EVERY) {
            return;
        }
        e.last = Some(now);
        e.in_flight = true;
        self.call(method::RENDER_PASSES, Value::Null, Purpose::Engine);
        self.call("profile.capture", json!({"ticks": WINDOW_TICKS}), Purpose::Engine);
    }

    fn send_lighting(&mut self, app: &mut App, name: &str) {
        app.pairing.engine.lighting_sent = self.launches;
        self.call(SETTINGS_SET, json!({"key": "graphics.lighting", "value": name}), Purpose::Engine);
    }

    /// Start Studio's own game again; the launch carries the choice
    /// (`Launch::lighting`).
    fn relaunch_for_lighting(&mut self, app: &mut App) {
        let started = if self.own_forge { self.start_own_forge(app) } else { self.start_own(app) };
        if let Err(why) = started {
            app.error(format!("Lighting: {why}"));
        }
    }

    /// The game's answer to one of the bench's two reads.
    pub(super) fn engine_answer(&mut self, app: &mut App, name: &str, result: Result<Value, agent_proto::RpcError>) {
        let e = &mut app.pairing.engine;
        match (name, result) {
            (method::RENDER_PASSES, Ok(v)) if v["tree"].is_null() => {
                e.note = v["note"].as_str().map(str::to_owned);
            }
            (method::RENDER_PASSES, Ok(v)) => {
                e.note = None;
                e.passes = Some(v);
            }
            ("profile.capture", Ok(v)) => {
                e.in_flight = false;
                e.capture = Some(v);
            }
            (method::RENDER_MODE, Ok(v)) => {
                e.note = None;
                e.mode = v["mode"].as_str().filter(|m| *m != "lit").map(str::to_owned);
            }
            (method::RENDER_MODE, Err(why)) => e.note = Some(why.message),
            (_, Err(why)) => {
                e.in_flight = false;
                e.note = Some(why.message);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
pub mod tests_stub {
    use serde_json::{Value, json};

    /// A game's `render.passes` answer: post on, fog off.
    pub fn passes() -> Value {
        json!({
            "tree": {"views": [], "frame_ops": []},
            "passes": [
                {"id": "pass.post", "requested": "on", "scheduled": true},
                {"id": "pass.fog", "requested": "off", "scheduled": false}],
            "overrides": [{"id": "pass.fog", "mode": "off"}],
        })
    }

    /// A game's `profile.capture` answer over 30 frames.
    pub fn capture() -> Value {
        let s = |m: f64| json!({"mean": m, "p50": m, "p95": m + 1.0, "p99": m + 2.0, "max": m + 3.0, "total": m * 30.0});
        json!({"frames": 30, "fps": 30.0, "frame_ms": s(6.1), "busy_ms": s(5.0), "phases": {"cpu": s(1.2), "render": s(3.9)}})
    }

}

#[cfg(test)]
mod tests {
    use super::tests_stub::{capture, passes};
    use super::*;

    #[test]
    fn toggles_are_the_games_pass_groups() {
        let t = toggles(&passes());
        assert_eq!(t.len(), 2);
        assert_eq!((t[0].label.as_str(), t[0].on, t[0].scheduled), ("post", true, true));
        assert_eq!((t[1].id.as_str(), t[1].on, t[1].scheduled), ("pass.fog", false, false));
    }

    #[test]
    fn the_lighting_menu_offers_retail_vibey_and_dynamic_each_with_a_line() {
        let names: Vec<_> = Lighting::ALL.iter().map(|l| (l.label(), l.name())).collect();
        assert_eq!(names, [("Retail", "retail"), ("Vibey", "vibey"), ("Dynamic", "dynamic")]);
        for l in Lighting::ALL {
            assert!(!l.blurb().is_empty() && !l.blurb().contains('\n'));
            assert_eq!(Lighting::parse(l.name()), Some(l));
        }
        assert!(Lighting::Dynamic.blurb().contains("relaunches"));
        assert_eq!(Lighting::parse("e3"), None);
    }

    #[test]
    fn a_live_lighting_is_one_settings_set_and_dynamic_is_a_relaunch() {
        assert_eq!(lighting_step(Lighting::Vibey, false), LightingStep::Set("vibey"));
        assert_eq!(lighting_step(Lighting::Retail, false), LightingStep::Set("retail"));
        assert_eq!(lighting_step(Lighting::Dynamic, false), LightingStep::Relaunch);
        // Under H2_LIGHTING=dynamic the row is locked: leaving it relaunches.
        assert_eq!(lighting_step(Lighting::Vibey, true), LightingStep::Relaunch);
        assert_eq!(lighting_step(Lighting::Dynamic, true), LightingStep::Hold);
    }

    #[test]
    fn only_dynamic_sets_the_launch_env() {
        assert_eq!(Lighting::Dynamic.launch_env(), Some("dynamic"));
        assert_eq!(Lighting::Vibey.launch_env(), None);
        assert_eq!(Lighting::Retail.launch_env(), None);
    }

    #[test]
    fn a_choice_is_kept_and_left_for_the_game() {
        let mut e = Engine::default();
        e.choose_lighting(Lighting::Vibey);
        assert_eq!(e.lighting, Some(Lighting::Vibey));
        assert_eq!(e.asks, [Ask::Lighting(Lighting::Vibey)]);
    }

    #[test]
    fn perf_rows_are_the_captures_frame_busy_and_phases() {
        let p = perf(&capture()).unwrap();
        let labels: Vec<&str> = p.rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["frame", "busy", "cpu", "render"]);
        assert_eq!((p.rows[0].mean, p.rows[0].p95, p.rows[0].max), (6.1, 6.1 + 1.0, 6.1 + 3.0));
        assert_eq!(p.frames, 30);
        assert!(perf(&json!({})).is_none());
    }
}
