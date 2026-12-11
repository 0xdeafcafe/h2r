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

/// The prefix of the game's cloud parameters in `render.param`
/// (docs/engine/native-render/post/clouds.md, "Tuning live").
pub const CLOUDS_PREFIX: &str = "clouds.";

/// Every parameter of a `render.param` list answer (`params`), in the
/// game's order.
pub fn params_of(answer: &Value) -> Vec<Value> {
    answer["params"].as_array().cloned().unwrap_or_default()
}

/// The game's cloud parameters of a `render.param` list answer (`params`),
/// and no others.
pub fn clouds_of(answer: &Value) -> Vec<Value> {
    params_of(answer).into_iter().filter(is_cloud).collect()
}

/// Whether a `render.param` row is one of the cloud layer's.
pub fn is_cloud(row: &Value) -> bool {
    row["name"].as_str().is_some_and(|n| n.starts_with(CLOUDS_PREFIX))
}

/// How often the Environment tool's values are read again while it is drawn.
const EVERY_LOCAL: Duration = Duration::from_millis(100);

/// A cloud field's value in the layer in force (`render.clouds`'s
/// `in_force`): `wind.x` is `wind[0]`, `sun_tint.g` is `sun_tint[1]`,
/// `full_res` is 0 or 1.
pub fn cloud_field(layer: &Value, field: &str) -> Option<f64> {
    let v = match field.split_once('.') {
        Some((key, part)) => {
            let i = match part {
                "x" | "r" => 0,
                "y" | "g" => 1,
                "b" => 2,
                _ => return None,
            };
            &layer[key][i]
        }
        None => &layer[field],
    };
    v.as_f64().or_else(|| v.as_bool().map(|b| if b { 1.0 } else { 0.0 }))
}

/// The game's `settings.set`.
const SETTINGS_SET: &str = "settings.set";

/// The lighting the game runs under (`graphics.lighting`, `H2_LIGHTING`;
/// docs/engine/native-render/post/graphics-options.md, row "Lighting").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lighting {
    Retail,
    Evolved,
    Dynamic,
}

impl Lighting {
    pub const ALL: [Lighting; 3] = [Lighting::Retail, Lighting::Evolved, Lighting::Dynamic];

    /// The name `graphics.lighting` and `H2_LIGHTING` take.
    pub fn name(self) -> &'static str {
        match self {
            Self::Retail => "retail",
            Self::Evolved => "evolved",
            Self::Dynamic => "dynamic",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Retail => "Retail",
            Self::Evolved => "Evolved",
            Self::Dynamic => "Dynamic",
        }
    }

    /// The menu's one line for the choice.
    pub fn blurb(self) -> &'static str {
        match self {
            Self::Retail => "the game's own lights; changes live",
            Self::Evolved => "our lightmaps, 16 lights a pixel, High shadows, contact shade; changes live",
            Self::Dynamic => "the live sun over split lightmaps; changes live",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.name().eq_ignore_ascii_case(text.trim()))
    }
}

impl Lighting {
    /// The lighting a game starts under with nothing chosen: what the game
    /// itself reads (`native_render::lighting::lighting`, the Lighting row's
    /// default, Retail). Read from the game's own code, not typed here.
    pub fn game_default() -> Self {
        match native_render::lighting::lighting() {
            Ok(native_render::Lighting::Vibey) => Self::Evolved,
            Ok(native_render::Lighting::Dynamic) => Self::Dynamic,
            _ => Self::Retail,
        }
    }
}

/// The `settings.set` params that put `choice` on the running game: every
/// lighting, Dynamic too, is the Lighting row's value.
pub fn lighting_params(choice: Lighting) -> Value {
    json!({"key": "graphics.lighting", "value": choice.name()})
}

/// The `render.sun` params of the Sun strip
/// (docs/extensions/agent/agent-api-render-passes.md, "The live sun"): each
/// given value, in degrees for yaw and pitch, and `reset` (the tag's sun
/// first). A missing one is left out, so the game keeps its own.
pub fn sun_params(yaw: Option<f32>, pitch: Option<f32>, scale: Option<f32>, reset: bool) -> Value {
    let mut p = serde_json::Map::new();
    if reset {
        p.insert("reset".into(), json!(true));
    }
    for (key, v) in [("yaw", yaw), ("pitch", pitch), ("scale", scale)] {
        if let Some(v) = v {
            p.insert(key.into(), json!(v));
        }
    }
    Value::Object(p)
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
/// What Dynamic's bounce-light bake says ([`Engine::dynamic_line`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DynamicLine {
    pub text: String,
    /// The bake failed: the line is a warning with Retry and the log.
    pub failed: bool,
}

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
    /// The lighting chosen in this Studio session (`None`: the game's own,
    /// [`Lighting::game_default`], sent to no game); applied to each game
    /// Studio starts.
    pub lighting: Option<Lighting>,
    /// The launch the chosen live lighting was last sent for.
    pub lighting_sent: u32,
    /// The Sun strip's state (docs/apps/studio/game-view.md, "Sun").
    pub sun: super::sun::Sun,
    /// Set by a read of the bench (the window drawing it, `bench.engine`)
    /// and taken by the next pump: the game is asked only for a bench
    /// someone looks at.
    pub wanted: bool,
    last: Option<Instant>,
    in_flight: bool,
    /// Every renderer parameter Studio holds, as a `render.param` list
    /// ([`local::rows`](super::local::rows)): read from the process-global
    /// state each time the Environment tool is read ([`Engine::refresh`]),
    /// and over by each set ([`Engine::set_param`]).
    pub params: Option<Vec<Value>>,
    /// The map's sky light in force, its overrides and its item
    /// ([`local::layer`](super::local::layer)).
    pub cloud_layer: Option<Value>,
    /// Set by a read of the Environment tool, `light.params` or `clouds.params`,
    /// taken by the next pump: the values are read again.
    pub params_wanted: bool,
    /// The game's last `lighting.state` `dynamic` answer: whether Dynamic
    /// draws its live bounce, the bake that makes it and why not
    /// ([`Self::dynamic_line`]).
    pub dynamic: Option<Value>,
    /// Set by a draw of the Lighting menu or the Environment tool under
    /// Dynamic, taken by the next pump, which reads `lighting.state`.
    pub dynamic_wanted: bool,
    /// The bake's `log_tail` from the same answer ([`Self::bake_log`]).
    bake_log: Vec<String>,
    /// Set by Retry, taken by the next pump, which sends `lighting.rebake`.
    rebake_wanted: bool,
    dynamic_last: Option<Instant>,
    params_last: Option<Instant>,
    /// The `content/sky` package Save to map writes when the sky light's own
    /// (`local::layer`'s `package`) is not there; `None`: the checkout's
    /// above the working directory ([`Self::sky_dir`]).
    pub sky_package: Option<std::path::PathBuf>,
    /// What goes to the game Studio started at the next pump, in order: each
    /// renderer parameter set here (`render.param`) and each live-sun
    /// change (`render.sun`), so the game's picture shows what the Edit
    /// view shows at its next frame ([`Play::engine_pump`],
    /// docs/apps/studio/game-view.md, "The game at rest").
    pub game_out: Vec<(&'static str, Value)>,
    /// The launch the parameters set here were last all sent to.
    pub live_sent_for: u32,
    /// The launch whose placed objects were last asked for
    /// (`world.placement.fill`, [`Play::fill_pump`]).
    pub filled_for: u32,
}

/// Whether the game at rest is asked to fill its level now: Studio's own
/// game, held with its simulation unmounted, loaded, offering the method,
/// its session read and open to writes, and not asked since it launched.
/// A game asked before its session was read refused with "the session kind
/// is unknown", and the refusal sat in the status bar.
fn fill_wanted(own: bool, held: bool, loaded: bool, offered: bool, writable: bool, not_yet: bool) -> bool {
    own && held && loaded && offered && writable && not_yet
}

/// What a new game takes of the renderer's state held here: each
/// parameter set in this Studio (`render.param`), in the hub's order.
pub fn live_params(rows: &[Value]) -> Vec<Value> {
    rows.iter()
        .filter(|r| r["set"].as_bool() == Some(true))
        .filter_map(|r| Some(json!({"name": r["name"].as_str()?, "value": r["value"]})))
        .collect()
}

impl Engine {
    /// Choose the lighting: kept for the session and left for the game.
    pub fn choose_lighting(&mut self, mode: Lighting) {
        self.lighting = Some(mode);
        self.asks.push(Ask::Lighting(mode));
    }

    /// The lighting in force: the choice, else the game's own.
    pub fn lighting_shown(&self) -> Lighting {
        self.lighting.unwrap_or_else(Lighting::game_default)
    }

    /// Reset to game: every renderer dial back at its default, the sun at
    /// the tag's, the lighting at the game's own, in this process and on the
    /// game Studio started (each reset is sent as the change it is).
    pub fn reset_to_game(&mut self) {
        let set: Vec<String> =
            super::local::hub().params().iter().filter(|p| p.set).map(|p| p.name.clone()).collect();
        for name in set {
            self.set_param(&name, None);
        }
        self.sun.reset_game();
        if self.lighting.take().is_some() {
            self.asks.push(Ask::Lighting(Lighting::game_default()));
        }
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

    /// The game's `clouds.*` parameters of the last list, and no others.
    pub fn clouds(&self) -> Option<Vec<Value>> {
        self.params.as_ref().map(|l| l.iter().filter(|p| is_cloud(p)).cloned().collect())
    }

    /// The row of the parameter `name`, when the game lists it.
    pub fn param(&self, name: &str) -> Option<&Value> {
        self.params.iter().flatten().find(|p| p["name"].as_str() == Some(name))
    }

    /// Sets the parameter `name` (`None`: back to its default) in this
    /// process's renderer state, which the next frame draws. The row says
    /// the new value at once. A name nothing declares leaves a note.
    pub fn set_param(&mut self, name: &str, value: Option<f64>) {
        let was_set = super::local::hub().params().iter().any(|p| p.name == name && p.set);
        match super::local::set(name, value) {
            Ok(row) => {
                self.note = None;
                // The game's picture takes it at its next frame. A dial put
                // back at its default is no change unless it was set: the
                // game is sent only what was set, and the reset of what was.
                if value.is_some() || was_set {
                    self.game_out.push((method::RENDER_PARAM, json!({"name": name, "value": value})));
                }
                let list = self.params.get_or_insert_with(super::local::rows);
                match list.iter_mut().find(|p| p["name"].as_str() == Some(name)) {
                    Some(p) => *p = row,
                    None => list.push(row),
                }
            }
            Err(why) => self.note = Some(why),
        }
        // The sky light in force moves with its dials.
        self.cloud_layer = Some(super::local::layer());
    }

    /// Reads the values again from the renderer's state when the tool was
    /// read ([`Self::params_wanted`]) and the last read is [`EVERY_LOCAL`]
    /// old: the sun's cycle and a map load move them too. The first read
    /// is at once.
    pub fn refresh(&mut self, now: Instant) {
        let wanted = std::mem::take(&mut self.params_wanted) || self.params.is_none();
        if !wanted || self.params_last.is_some_and(|t| now.duration_since(t) < EVERY_LOCAL) {
            return;
        }
        self.params_last = Some(now);
        self.params = Some(crate::play::local::rows());
        self.cloud_layer = Some(super::local::layer());
    }

    /// [`Self::refresh`] with no wait: a read by the agent API.
    pub fn refresh_now(&mut self) {
        self.params_last = None;
        self.params_wanted = true;
        self.refresh(Instant::now());
    }

    /// Once a frame: the live sun's changes go to `sun_live`, the
    /// renderer's state, and its answer comes back. The first frame reads
    /// the sky's own sun and gives back what was set here.
    pub fn pump_sun(&mut self, now: Instant) {
        if self.sun.read_for != Some(0) {
            self.sun.read_for = Some(0);
            self.sun.resend();
            if let Ok(v) = native_render::sun_live::call(&json!({})) {
                self.sun.answered(&v);
            }
        }
        self.sun.advance(now);
        if let Some(params) = self.sun.take() {
            self.game_out.push((method::RENDER_SUN, params.clone()));
            match native_render::sun_live::call(&params) {
                Ok(v) => {
                    self.note = None;
                    self.sun.answered(&v);
                }
                Err(why) => self.note = Some(why),
            }
        }
    }

    /// The `content/sky` package Save to map falls back to.
    pub fn sky_dir(&self) -> Option<std::path::PathBuf> {
        self.sky_package.clone().or_else(super::look::sky_dir_here)
    }

    /// The one line Dynamic's bounce light gets in the Lighting menu and the
    /// Environment tool, from `lighting.state`'s `dynamic.path`
    /// (dynamic-live-gi.md, "No bake"). Dynamic draws its no-bake live sun
    /// at once, so the bake only adds bounce light: `nobake` says nothing
    /// unless a bake runs ("Bounce light baking · 40%", quietly), `failed`
    /// says why and offers Retry and the job's log, `blending` and `ready`
    /// say nothing. `None` when Dynamic is not chosen or there is nothing
    /// to say.
    pub fn dynamic_line(&self) -> Option<DynamicLine> {
        if self.lighting_shown() != Lighting::Dynamic {
            return None;
        }
        let d = self.dynamic.as_ref()?;
        // Live light only: the game never bakes, so no line, whatever the
        // last answer said before the option went on.
        if d["live_only"] == true {
            return None;
        }
        match d["path"].as_str()? {
            "nobake" if d["state"] == "preparing" => {
                let pct = d["percent"].as_u64().map(|n| format!(" \u{b7} {n}%")).unwrap_or_default();
                Some(DynamicLine { text: format!("Bounce light baking{pct}"), failed: false })
            }
            "failed" => {
                let why = d["why"].as_str().filter(|w| !w.is_empty()).unwrap_or("see the log");
                Some(DynamicLine { text: format!("Bounce light bake failed: {why}"), failed: true })
            }
            _ => None,
        }
    }

    /// The last lines of the game's bounce-light bake (its `log_tail`), for
    /// the log a failed bake opens.
    pub fn bake_log(&self) -> &[String] {
        &self.bake_log
    }

    /// Asks the game to bake the bounce light again; the next pump sends it.
    pub fn retry_bake(&mut self) {
        self.rebake_wanted = true;
        self.dynamic_wanted = true;
    }

    /// Whether the sky light is read: its overrides and YAML are what the
    /// dials say.
    pub fn layer_fresh(&self) -> bool {
        self.cloud_layer.is_some()
    }

    /// The clouds panel as `clouds.params` answers it: the game's
    /// `clouds.*` parameters and no others, each with its value in the
    /// layer in force (the set one, or the map's item's), whether it is
    /// set here, and what it does; the layer's source and its YAML.
    pub fn clouds_json(&self, paired: bool, offered: bool) -> Value {
        let layer = self.cloud_layer.as_ref();
        let in_force = layer.map(|l| &l["in_force"]);
        let params: Vec<Value> = self
            .clouds()
            .iter()
            .flatten()
            .map(|p| {
                let name = p["name"].as_str().unwrap_or_default();
                let field = name.strip_prefix(CLOUDS_PREFIX).unwrap_or(name);
                let set = p["set"].as_bool().unwrap_or(false);
                let value = if set { p["value"].as_f64() } else { in_force.and_then(|l| cloud_field(l, field)) };
                json!({"name": name, "field": field, "value": value, "set": set, "about": p["about"]})
            })
            .collect();
        json!({
            "paired": paired,
            "offered": offered,
            "params": params,
            "map": layer.map(|l| l["map"].clone()),
            "source": layer.map(|l| l["source"].clone()),
            "yaml": layer.map(|l| l["yaml"].clone()),
            "note": self.note,
        })
    }
}

impl Play {
    /// Whether the paired game answers the bench's reads.
    pub fn engine_offered(&self) -> bool {
        self.is_paired() && self.has_method(method::RENDER_PASSES)
    }

    /// Once a frame: the Environment tool's values and the live sun are
    /// Studio's own (the renderer's state in this process), read and
    /// written with no game. The asks the agent API left for the game's
    /// passes go to it, and the passes and timing are read again when the
    /// bench was read (`wanted`) and the last read is old.
    pub fn engine_pump(&mut self, app: &mut App, now: Instant) {
        app.pairing.engine.refresh(now);
        app.pairing.engine.pump_sun(now);
        crate::app::environment::sync_world(app);
        self.live_pump(app);
        self.fill_pump(app);
        if !self.engine_offered() {
            // A lighting choice is Studio's, kept for the next game.
            app.pairing.engine.asks.clear();
            app.pairing.engine.dynamic = None;
            app.pairing.engine.dynamic_last = None;
            return;
        }
        for ask in std::mem::take(&mut app.pairing.engine.asks) {
            match ask {
                Ask::Set { id, mode } => self.render_pass_set(&id, &mode),
                Ask::Reset => self.render_pass_reset(),
                Ask::Mode(name) => self.call(method::RENDER_MODE, json!({"name": name}), Purpose::Engine),
                Ask::Lighting(choice) => self.send_lighting(app, choice),
            }
        }
        self.dynamic_pump(app, now);
        // Each game Studio starts takes the chosen live lighting once.
        if let Some(choice) = app.pairing.engine.lighting
            && self.child.is_some()
            && app.pairing.engine.lighting_sent != self.launches
        {
            self.send_lighting(app, choice);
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

    /// The game's Dynamic state, read for the Lighting menu and the
    /// Environment tool's status line while one is drawn.
    fn dynamic_pump(&mut self, app: &mut App, now: Instant) {
        let e = &mut app.pairing.engine;
        if std::mem::take(&mut e.dynamic_wanted) && e.dynamic_last.is_none_or(|t| now.duration_since(t) >= EVERY) {
            e.dynamic_last = Some(now);
            self.call(agent_proto::method::LIGHTING_STATE, Value::Null, Purpose::Engine);
        }
        if std::mem::take(&mut app.pairing.engine.rebake_wanted) {
            self.call(agent_proto::rebake::REBAKE, json!({}), Purpose::Engine);
        }
    }

    /// The renderer's state Studio holds, on the game Studio started: each
    /// change as it is made, and everything set here once to each new
    /// game (its parameters and the live sun), so light, sun, time of day,
    /// sky light and cloud dials show in the game's picture at its next
    /// frame as they do in the Draft. A game Studio did not start
    /// (connected, read-only) is sent nothing; with no game the changes
    /// stay in this process and the next game takes them.
    fn live_pump(&mut self, app: &mut App) {
        let own = self.child.is_some() && self.is_paired() && self.endpoint() == self.child_endpoint.as_ref();
        if !own || !self.has_method(method::RENDER_PARAM) || self.game_load().is_some() {
            app.pairing.engine.game_out.clear();
            return;
        }
        let e = &mut app.pairing.engine;
        if e.live_sent_for != self.launches {
            e.live_sent_for = self.launches;
            e.game_out.clear();
            for p in live_params(&crate::play::local::rows()) {
                e.game_out.push((method::RENDER_PARAM, p));
            }
            e.sun.resend();
            if let Some(params) = e.sun.take() {
                e.game_out.push((method::RENDER_SUN, params));
            }
        }
        let sun = self.has_method(method::RENDER_SUN);
        for (name, params) in std::mem::take(&mut app.pairing.engine.game_out) {
            if name == method::RENDER_SUN && !sun {
                continue;
            }
            self.call(name, params, Purpose::Control("live"));
        }
    }

    /// Once per game Studio started and holds at rest, once its level has
    /// loaded: every object the scenario places stands in the game
    /// (`world.placement.fill`; the game made those its activation accepts,
    /// and a multiplayer map's vehicles and weapons wait for a first tick it
    /// never runs), so the World's picture shows them and the object edits
    /// reach them. Play mounts the same game and finds them there.
    fn fill_pump(&mut self, app: &mut App) {
        let own = self.child.is_some() && self.is_paired() && self.endpoint() == self.child_endpoint.as_ref();
        let wanted = fill_wanted(
            own,
            app.pairing.held,
            self.game_load().is_none(),
            self.has_method(agent_proto::sim::method::PLACEMENT_FILL),
            self.session.is_some_and(|k| k.writes().is_ok()),
            app.pairing.engine.filled_for != self.launches,
        );
        if wanted {
            app.pairing.engine.filled_for = self.launches;
            self.call(agent_proto::sim::method::PLACEMENT_FILL, json!({}), Purpose::Control("fill"));
        }
    }

    fn send_lighting(&mut self, app: &mut App, choice: Lighting) {
        app.pairing.engine.lighting_sent = self.launches;
        self.call(SETTINGS_SET, lighting_params(choice), Purpose::Engine);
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
            (agent_proto::method::LIGHTING_STATE, Ok(v)) => {
                e.dynamic = Some(v["dynamic"].clone());
                e.bake_log = v["rebake"]["log_tail"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|l| l.as_str().map(str::to_owned)).collect())
                    .unwrap_or_default();
            }
            (agent_proto::method::LIGHTING_STATE, Err(_)) => e.dynamic = None,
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

    /// A game's `render.param` list: two of its own and three cloud
    /// parameters, the coverage set.
    pub fn params() -> Value {
        json!({"params": [
            {"name": "sun.yaw", "value": f64::NAN, "default": f64::NAN, "about": "the sun's yaw", "set": false},
            {"name": "clouds.coverage", "value": 0.8, "default": null, "about": "the share of the sky that is cloud", "set": true},
            {"name": "tint", "value": 0.5, "default": 0.5, "about": "an override's", "set": false},
            {"name": "clouds.wind.x", "value": null, "default": null, "about": "the drift along x", "set": false},
            {"name": "clouds.sun_tint.g", "value": null, "default": null, "about": "the sun's tint, green", "set": false},
        ]})
    }

    /// A game's `render.clouds` answer on Delta Halo.
    pub fn clouds() -> Value {
        json!({
            "map": "05a_deltaapproach",
            "source": "tag",
            "tag": "0xe1a00012",
            "in_force": {"coverage": 0.8, "wind": [4.0, -2.0], "sun_tint": [0.85, 0.75, 0.9], "full_res": false},
            "overrides": {"coverage": 0.8},
            "yaml": "coverage: 0.8\n",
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
    use super::tests_stub::{self, capture, passes};

    #[test]
    fn a_game_at_rest_is_asked_to_fill_once_its_level_is_loaded() {
        assert!(super::fill_wanted(true, true, true, true, true, true));
        // Not Studio's own, still playing, still loading, an old game, its
        // session not read yet (or closed to writes), or asked already.
        for off in 0..6 {
            let mut f = [true; 6];
            f[off] = false;
            assert!(!super::fill_wanted(f[0], f[1], f[2], f[3], f[4], f[5]), "{off}");
        }
    }

    use super::*;

    /// A new game takes every parameter set in Studio, and none left at
    /// its default.
    #[test]
    fn a_new_game_takes_the_parameters_set_here() {
        let rows = [
            json!({"name": "sun.time", "value": 18.5, "set": true}),
            json!({"name": "atmo.mie", "value": 0.2, "set": false}),
            json!({"name": "clouds.cover", "value": null, "set": true}),
        ];
        assert_eq!(
            live_params(&rows),
            [json!({"name": "sun.time", "value": 18.5}), json!({"name": "clouds.cover", "value": null})]
        );
    }

    /// A dial and a sun change are queued for the game in the order made,
    /// beside the renderer's own state in this process.
    #[test]
    fn a_change_here_is_queued_for_the_game() {
        let mut e = Engine::default();
        e.set_param("sun.time", Some(9.0));
        e.sun.set_scale(1.5);
        e.pump_sun(Instant::now());
        let names: Vec<&str> = e.game_out.iter().map(|(n, _)| *n).collect();
        assert_eq!(names.first(), Some(&method::RENDER_PARAM));
        assert_eq!(e.game_out[0].1, json!({"name": "sun.time", "value": 9.0}));
        assert!(names.contains(&method::RENDER_SUN), "{names:?}");
        e.set_param("sun.time", None);
        e.sun.reset();
        e.pump_sun(Instant::now());
    }

    /// A fresh Studio sends the game nothing: no dial, no sun, no lighting.
    /// One change sends only that one, and its reset only its reset.
    #[test]
    fn a_fresh_pairing_sends_nothing_and_a_change_sends_only_itself() {
        let mut e = Engine::default();
        assert_eq!(e.lighting, None, "the game's own lighting until one is chosen");
        // What a map's open puts in force with nothing saved.
        e.set_param("gi.floor", None);
        e.sun.reset();
        e.pump_sun(Instant::now());
        assert!(e.game_out.is_empty(), "{:?}", e.game_out);
        assert!(live_params(&crate::play::local::rows()).iter().all(|p| p["name"] != "gi.floor"));

        e.set_param("gi.floor", Some(0.2));
        assert_eq!(e.game_out, [(method::RENDER_PARAM, json!({"name": "gi.floor", "value": 0.2}))]);
        e.game_out.clear();
        e.set_param("gi.floor", None);
        assert_eq!(e.game_out, [(method::RENDER_PARAM, json!({"name": "gi.floor", "value": null}))]);
    }

    /// What Studio shows by default is the game's answer: the lighting is
    /// the game's own and each dial not set reads its default.
    #[test]
    fn the_defaults_shown_are_the_games_own() {
        let e = Engine::default();
        assert_eq!(e.lighting_shown(), Lighting::game_default());
        for r in crate::play::local::rows().iter().filter(|r| r["set"] == false) {
            if !r["default"].is_null() {
                assert_eq!(r["value"], r["default"], "{}", r["name"]);
            }
        }
    }

    #[test]
    fn toggles_are_the_games_pass_groups() {
        let t = toggles(&passes());
        assert_eq!(t.len(), 2);
        assert_eq!((t[0].label.as_str(), t[0].on, t[0].scheduled), ("post", true, true));
        assert_eq!((t[1].id.as_str(), t[1].on, t[1].scheduled), ("pass.fog", false, false));
    }

    #[test]
    fn the_lighting_menu_offers_retail_evolved_and_dynamic_each_with_a_line() {
        let names: Vec<_> = Lighting::ALL.iter().map(|l| (l.label(), l.name())).collect();
        assert_eq!(names, [("Retail", "retail"), ("Evolved", "evolved"), ("Dynamic", "dynamic")]);
        for l in Lighting::ALL {
            assert!(!l.blurb().is_empty() && !l.blurb().contains('\n'));
            assert_eq!(Lighting::parse(l.name()), Some(l));
        }
                assert_eq!(Lighting::parse("e3"), None);
    }

    fn dynamic(path: &str, state: &str, percent: Option<u64>, why: Option<&str>) -> Engine {
        Engine {
            lighting: Some(Lighting::Dynamic),
            dynamic: Some(json!({"path": path, "state": state, "percent": percent, "why": why, "map": "coagulation"})),
            ..Default::default()
        }
    }

    #[test]
    fn dynamic_says_nothing_while_its_live_sun_draws_and_no_bake_runs() {
        for (path, state) in [("nobake", "waiting"), ("nobake", "live_only"), ("nobake", "loading"), ("blending", "live"), ("ready", "live"), ("off", "off")] {
            assert_eq!(dynamic(path, state, None, None).dynamic_line(), None, "{path}");
        }
        let other = Engine { lighting: Some(Lighting::Retail), ..dynamic("failed", "unavailable", None, Some("x")) };
        assert_eq!(other.dynamic_line(), None, "only Dynamic has a line");
    }

    #[test]
    fn a_running_bake_is_bounce_light_baking_with_its_percent() {
        let line = dynamic("nobake", "preparing", Some(40), None).dynamic_line().unwrap();
        assert_eq!(line, DynamicLine { text: "Bounce light baking \u{b7} 40%".into(), failed: false });
        let line = dynamic("nobake", "preparing", None, None).dynamic_line().unwrap();
        assert_eq!(line.text, "Bounce light baking");
    }

    #[test]
    fn a_failed_bake_says_why_and_offers_retry() {
        let line = dynamic("failed", "unavailable", None, Some("range 0x80186424 + 0xb0 is outside this tag's payload"))
            .dynamic_line()
            .unwrap();
        assert!(line.failed);
        assert_eq!(line.text, "Bounce light bake failed: range 0x80186424 + 0xb0 is outside this tag's payload");
        let mut e = dynamic("failed", "unavailable", None, Some("x"));
        assert!(!e.rebake_wanted);
        e.retry_bake();
        assert!(e.rebake_wanted && e.dynamic_wanted, "the next pump sends lighting.rebake and reads the state");
    }

    #[test]
    fn every_lighting_is_one_settings_set_dynamic_too() {
        for l in Lighting::ALL {
            assert_eq!(lighting_params(l), json!({"key": "graphics.lighting", "value": l.name()}));
        }
        assert_eq!(lighting_params(Lighting::Dynamic), json!({"key": "graphics.lighting", "value": "dynamic"}));
    }

    #[test]
    fn sun_params_carry_only_what_is_given() {
        assert_eq!(sun_params(None, None, None, false), json!({}));
        assert_eq!(
            sun_params(Some(45.0), Some(30.0), Some(1.5), false),
            json!({"yaw": 45.0, "pitch": 30.0, "scale": 1.5})
        );
        assert_eq!(sun_params(None, None, None, true), json!({"reset": true}));
        assert_eq!(sun_params(None, Some(-10.0), None, true), json!({"reset": true, "pitch": -10.0}));
    }

    /// The clouds panel lists the game's `clouds.*` parameters and no
    /// others, each valued from the layer in force unless set here.
    #[test]
    fn the_clouds_panel_is_the_games_cloud_parameters_only() {
        let list = tests_stub::params();
        let clouds = clouds_of(&list);
        let names: Vec<&str> = clouds.iter().map(|p| p["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["clouds.coverage", "clouds.wind.x", "clouds.sun_tint.g"]);
        let layer = tests_stub::clouds();
        assert_eq!(cloud_field(&layer["in_force"], "wind.x"), Some(4.0));
        assert_eq!(cloud_field(&layer["in_force"], "wind.y"), Some(-2.0));
        assert_eq!(cloud_field(&layer["in_force"], "sun_tint.g"), Some(0.75));
        assert_eq!(cloud_field(&layer["in_force"], "full_res"), Some(0.0));
        let e = Engine { params: Some(params_of(&list)), cloud_layer: Some(layer), ..Default::default() };
        let v = e.clouds_json(true, true);
        let rows: Vec<(&str, f64, bool)> = v["params"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| (p["field"].as_str().unwrap(), p["value"].as_f64().unwrap(), p["set"].as_bool().unwrap()))
            .collect();
        assert_eq!(rows, [("coverage", 0.8, true), ("wind.x", 4.0, false), ("sun_tint.g", 0.75, false)]);
        assert_eq!(v["map"], "05a_deltaapproach");
        assert!(v["yaml"].as_str().is_some_and(|y| y.contains("coverage")));
    }

    /// A dial moved is written to the renderer's own state at once: the row
    /// says it, the hub holds it, and a reset puts the default back (a value
    /// the renderer leaves to the map shows the one in force).
    #[test]
    fn a_dial_move_is_written_to_the_renderers_state_at_once() {
        let mut e = Engine::default();
        e.set_param("sky.authored", Some(0.4));
        let row = e.param("sky.authored").unwrap();
        assert_eq!((row["value"].as_f64().map(|v| (v * 10.0).round()), row["set"].as_bool()), (Some(4.0), Some(true)));
        assert!(e.asks.is_empty(), "nothing waits for a game");
        assert!((native_render::atmosphere::in_force().authored - 0.4).abs() < 1e-6, "the sky reads it");
        e.set_param("sky.authored", None);
        let row = e.param("sky.authored").unwrap();
        assert_eq!(row["set"].as_bool(), Some(false));
        assert!(row["value"].as_f64().is_some_and(f64::is_finite), "the item's value in force: {row}");
        assert_eq!(native_render::atmosphere::overrides().len(), 0);
        e.set_param("no.such.param", Some(1.0));
        assert!(e.note.as_deref().is_some_and(|n| n.contains("no.such.param")));
    }

    /// Every renderer parameter is listed from Studio's own state, with a
    /// value to draw: the lists the game's `render.param` gives, no game.
    #[test]
    fn the_values_are_listed_from_studio_with_no_game() {
        let mut e = Engine::default();
        e.refresh(Instant::now());
        let names: Vec<&str> = e.params.iter().flatten().filter_map(|p| p["name"].as_str()).collect();
        for want in ["sun.time", "sun.time.speed", "atmo.mie", "vol.density", "gi.sky", "moon.strength", "lightmap.scale"] {
            assert!(names.contains(&want), "{want} in {names:?}");
        }
        for d in super::super::look::dials(&e) {
            if d.group == super::super::look::Group::Atmosphere || d.name == "moon.strength" {
                assert!(d.value.is_some_and(f64::is_finite), "{} has a value in force", d.name);
            }
        }
        assert!(e.cloud_layer.is_some());
    }

    #[test]
    fn a_choice_is_kept_and_left_for_the_game() {
        let mut e = Engine::default();
        e.choose_lighting(Lighting::Evolved);
        assert_eq!(e.lighting, Some(Lighting::Evolved));
        assert_eq!(e.asks, [Ask::Lighting(Lighting::Evolved)]);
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
