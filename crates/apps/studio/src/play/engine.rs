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
    /// `light.set`, `clouds.set` or a Environment tool dial: `render.param` on
    /// one of the game's parameters, `value` a number or null (its default;
    /// a `clouds.*` one's is the map's item's). [`Engine::set_param`] leaves
    /// one per parameter until the pump sends it.
    Param { name: String, value: Value },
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

/// Whether a parameter's value reaches the game's `render.clouds` answer: a
/// cloud field, or one of the sky light's dials (`look::ATMOSPHERE`).
fn in_layer(name: &str) -> bool {
    name.starts_with(CLOUDS_PREFIX) || super::look::atmosphere_key(name).is_some()
}

/// Whether a `render.param` row is one of the cloud layer's.
pub fn is_cloud(row: &Value) -> bool {
    row["name"].as_str().is_some_and(|n| n.starts_with(CLOUDS_PREFIX))
}

/// How soon after a cloud parameter is set the layer in force is read
/// again (its YAML, and the values a reset puts back).
const LAYER_AFTER_SET: Duration = Duration::from_millis(250);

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
    /// The Sun strip's state (docs/apps/studio/game-view.md, "Sun").
    pub sun: super::sun::Sun,
    /// Set by a read of the bench (the window drawing it, `bench.engine`)
    /// and taken by the next pump: the game is asked only for a bench
    /// someone looks at.
    pub wanted: bool,
    last: Option<Instant>,
    in_flight: bool,
    /// Every parameter the game's last `render.param` list answered
    /// ([`params_of`]), each set here written over it at once
    /// ([`Engine::set_param`]) until the game answers the set.
    pub params: Option<Vec<Value>>,
    /// The game's last `render.clouds` answer: the layer in force, its
    /// overrides and its YAML.
    pub cloud_layer: Option<Value>,
    /// Set by a read of the Environment tool, `light.params` or `clouds.params`
    /// (and a set), taken by the next pump: the game is asked again for its
    /// parameters and its cloud layer.
    pub params_wanted: bool,
    /// The game's last `lighting.state` `dynamic` answer: whether Dynamic
    /// draws its live bounce, the bake that makes it and why not
    /// ([`Self::dynamic_line`]).
    pub dynamic: Option<Value>,
    /// Set by a draw of the Lighting menu or the Environment tool under
    /// Dynamic, taken by the next pump, which reads `lighting.state`.
    pub dynamic_wanted: bool,
    dynamic_last: Option<Instant>,
    params_last: Option<Instant>,
    /// The sets sent and not yet answered, by parameter: a list answer
    /// keeps the row Studio wrote for each.
    outstanding: std::collections::HashMap<String, u32>,
    /// Counts the cloud sets sent; the held [`Self::cloud_layer`] is fresh
    /// when the read it answers was sent after the last one
    /// ([`Self::layer_fresh`]).
    cloud_sets: u64,
    /// The count each `render.clouds` read in flight was sent at, oldest
    /// first (the game answers in order).
    layer_reads: std::collections::VecDeque<u64>,
    /// The count the held [`Self::cloud_layer`] was read at.
    layer_at: u64,
    layer_read_last: Option<Instant>,
    /// The `content/sky` package Save to map writes when the game's own
    /// (`render.clouds`'s `package`) is not there; `None`: the checkout's
    /// above the working directory ([`Self::sky_dir`]).
    pub sky_package: Option<std::path::PathBuf>,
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

    /// The game's `clouds.*` parameters of the last list, and no others.
    pub fn clouds(&self) -> Option<Vec<Value>> {
        self.params.as_ref().map(|l| l.iter().filter(|p| is_cloud(p)).cloned().collect())
    }

    /// The row of the parameter `name`, when the game lists it.
    pub fn param(&self, name: &str) -> Option<&Value> {
        self.params.iter().flatten().find(|p| p["name"].as_str() == Some(name))
    }

    /// Sets the parameter `name` (`None`: back to its default), live: the
    /// row says the new value at once, and one `render.param` is left for
    /// the pump. A second set before the pump sends the first replaces it,
    /// so a dial dragged sends one set a frame.
    pub fn set_param(&mut self, name: &str, value: Option<f64>) {
        let v = value.map_or(Value::Null, |n| json!(n));
        if let Some(row) = self.params.iter_mut().flatten().find(|p| p["name"].as_str() == Some(name)) {
            row["set"] = json!(value.is_some());
            row["value"] = match value {
                Some(n) => json!(n),
                None => row["default"].clone(),
            };
        }
        self.params_wanted = true;
        for ask in &mut self.asks {
            if let Ask::Param { name: n, value } = ask
                && n == name
            {
                *value = v;
                return;
            }
        }
        self.asks.push(Ask::Param { name: name.to_owned(), value: v });
    }

    /// The `content/sky` package Save to map falls back to.
    pub fn sky_dir(&self) -> Option<std::path::PathBuf> {
        self.sky_package.clone().or_else(super::look::sky_dir_here)
    }

    /// Marks a `render.param` set as sent ([`Play::engine_pump`]): its row
    /// holds what Studio wrote until the game answers it, and a cloud set
    /// makes the held layer stale.
    pub fn param_sent(&mut self, name: &str) {
        *self.outstanding.entry(name.to_owned()).or_default() += 1;
        if in_layer(name) {
            self.cloud_sets += 1;
        }
    }

    /// Whether the layer should be read again now: a cloud set was sent
    /// after the last read, and that read is a moment old.
    fn layer_due(&self, now: Instant) -> bool {
        let read_at = self.layer_reads.back().copied().unwrap_or(self.layer_at);
        read_at != self.cloud_sets && self.layer_read_last.is_none_or(|t| now.duration_since(t) >= LAYER_AFTER_SET)
    }

    /// Marks a `render.clouds` read as sent.
    fn layer_sent(&mut self, now: Instant) {
        self.layer_read_last = Some(now);
        self.layer_reads.push_back(self.cloud_sets);
    }

    /// The game's answer to a `render.param` call: a list (every row; a
    /// row with a set still on its way keeps what Studio wrote), or one
    /// parameter's new state (over the list's row, once the last set of it
    /// is answered).
    pub fn param_answered(&mut self, v: Value) {
        if v["params"].is_array() {
            let mut list = params_of(&v);
            for row in &mut list {
                let name = row["name"].as_str().unwrap_or_default();
                if self.outstanding.contains_key(name)
                    && let Some(held) = self.param(name)
                {
                    *row = held.clone();
                }
            }
            self.params = Some(list);
            return;
        }
        let name = v["name"].as_str().unwrap_or_default().to_owned();
        let last = match self.outstanding.get_mut(&name) {
            Some(n) if *n > 1 => {
                *n -= 1;
                false
            }
            _ => {
                self.outstanding.remove(&name);
                true
            }
        };
        if last
            && let Some(list) = self.params.as_mut()
            && let Some(p) = list.iter_mut().find(|p| p["name"] == v["name"])
        {
            *p = v;
        }
    }

    /// The game's answer to the oldest `render.clouds` read in flight.
    pub fn layer_answered(&mut self, result: Result<Value, String>) {
        let at = self.layer_reads.pop_front().unwrap_or(self.cloud_sets);
        match result {
            Ok(v) => {
                self.cloud_layer = Some(v);
                self.layer_at = at;
            }
            Err(why) => self.note = Some(why),
        }
    }

    /// Drops the sets and layer reads still waiting for an answer, and the
    /// rows and layer of a game that is gone.
    pub fn forget_calls(&mut self) {
        self.outstanding.clear();
        self.layer_reads.clear();
        self.layer_at = self.cloud_sets;
        self.params_last = None;
        self.params = None;
        self.cloud_layer = None;
        self.dynamic = None;
        self.dynamic_last = None;
    }

    /// The one line Dynamic's state gets in the Lighting menu and the
    /// Environment tool, and whether it is a warning: the game's bake of the
    /// live bounce with its progress, or why Dynamic is not live. `None`
    /// when Dynamic is not chosen or draws live.
    pub fn dynamic_line(&self) -> Option<(String, bool)> {
        if self.lighting != Some(Lighting::Dynamic) {
            return None;
        }
        let d = self.dynamic.as_ref()?;
        let why = d["why"].as_str().unwrap_or("");
        match d["state"].as_str()? {
            "preparing" => {
                let map = d["map"].as_str().unwrap_or("the map");
                let pct = d["percent"].as_u64().map(|n| format!(" {n}%")).unwrap_or_default();
                Some((format!("Preparing Dynamic lighting for {map}\u{2026}{pct}"), false))
            }
            "unavailable" => Some((format!("Dynamic lighting is not live: {why}"), true)),
            "waiting" | "loading" => Some((format!("Dynamic lighting is not live yet: {why}"), false)),
            _ => None,
        }
    }

    /// Whether the held cloud layer was read after every cloud set: its
    /// overrides and YAML are what the dials say.
    pub fn layer_fresh(&self) -> bool {
        self.cloud_layer.is_some()
            && self.layer_at == self.cloud_sets
            && !self.asks.iter().any(|a| matches!(a, Ask::Param { name, .. } if in_layer(name)))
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

    /// Once a frame: the asks the agent API left go to the game, and the
    /// passes and timing are read again when the bench was read (`wanted`)
    /// and the last read is old.
    pub fn engine_pump(&mut self, app: &mut App, now: Instant) {
        if !self.engine_offered() {
            // A lighting choice is Studio's, kept for the next game.
            app.pairing.engine.asks.clear();
            app.pairing.engine.sun.discard();
            // No answer comes from a game that is gone.
            app.pairing.engine.forget_calls();
            return;
        }
        for ask in std::mem::take(&mut app.pairing.engine.asks) {
            match ask {
                Ask::Set { id, mode } => self.render_pass_set(&id, &mode),
                Ask::Reset => self.render_pass_reset(),
                Ask::Mode(name) => self.call(method::RENDER_MODE, json!({"name": name}), Purpose::Engine),
                Ask::Lighting(choice) => self.send_lighting(app, choice),
                Ask::Param { name, value } => {
                    // The layer in force changes with a cloud set: it is
                    // read again a moment after (`params_pump`).
                    app.pairing.engine.param_sent(&name);
                    self.call(method::RENDER_PARAM, json!({"name": name, "value": value}), Purpose::Engine);
                }
            }
        }
        self.params_pump(app, now);
        // Each game Studio starts takes the chosen live lighting once.
        if let Some(choice) = app.pairing.engine.lighting
            && self.child.is_some()
            && app.pairing.engine.lighting_sent != self.launches
        {
            self.send_lighting(app, choice);
        }
        self.sun_pump(app, now);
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

    /// The Environment tool's reads, when it was read (`params_wanted`) and the
    /// last read is old: the game's parameters and its cloud layer. A cloud
    /// set the held layer does not have yet has the layer read again a
    /// moment after.
    fn params_pump(&mut self, app: &mut App, now: Instant) {
        let e = &mut app.pairing.engine;
        if std::mem::take(&mut e.dynamic_wanted) && e.dynamic_last.is_none_or(|t| now.duration_since(t) >= EVERY) {
            e.dynamic_last = Some(now);
            self.call(agent_proto::method::LIGHTING_STATE, Value::Null, Purpose::Engine);
        }
        let e = &mut app.pairing.engine;
        let wanted = std::mem::take(&mut e.params_wanted);
        if wanted && e.params_last.is_none_or(|t| now.duration_since(t) >= EVERY) {
            e.params_last = Some(now);
            self.call(method::RENDER_PARAM, Value::Null, Purpose::Engine);
            self.read_layer(app, now);
            return;
        }
        if app.pairing.engine.layer_due(now) {
            self.read_layer(app, now);
        }
    }

    fn read_layer(&mut self, app: &mut App, now: Instant) {
        app.pairing.engine.layer_sent(now);
        self.call(agent_proto_render::method::RENDER_CLOUDS, Value::Null, Purpose::Engine);
    }

    /// Once a frame under Dynamic lighting: read the tag's sun from each
    /// new game (and give it back what was set here), step a sweep, and send
    /// what changed as one `render.sun`.
    fn sun_pump(&mut self, app: &mut App, now: Instant) {
        // Sent whatever Studio last chose: the game may be on Dynamic by its
        // own settings or menu, and it ignores the sun outside Dynamic.
        let e = &mut app.pairing.engine;
        if e.sun.read_for != Some(self.launches) {
            e.sun.read_for = Some(self.launches);
            e.sun.resend();
            self.call(method::RENDER_SUN, json!({}), Purpose::Engine);
        }
        e.sun.advance(now);
        if let Some(params) = e.sun.take() {
            self.call(method::RENDER_SUN, params, Purpose::Engine);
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
            (method::RENDER_SUN, Ok(v)) => {
                e.note = None;
                e.sun.answered(&v);
            }
            (method::RENDER_SUN, Err(why)) => e.note = Some(why.message),
            (agent_proto::method::LIGHTING_STATE, Ok(v)) => e.dynamic = Some(v["dynamic"].clone()),
            (agent_proto::method::LIGHTING_STATE, Err(_)) => e.dynamic = None,
            (method::RENDER_PARAM, Ok(v)) => e.param_answered(v),
            (agent_proto_render::method::RENDER_CLOUDS, result) => e.layer_answered(result.map_err(|why| why.message)),
            (method::RENDER_PARAM, Err(why)) => {
                // Which set failed is not said: the next list says.
                e.outstanding.clear();
                e.params_last = None;
                e.params_wanted = true;
                e.note = Some(why.message);
            }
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
    use super::*;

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

    /// A dial dragged over several frames before the pump runs is one set:
    /// the last value. The row says it at once; a reset says the default.
    #[test]
    fn a_dial_move_leaves_one_set_and_shows_at_once() {
        let mut e = Engine { params: Some(params_of(&tests_stub::params())), ..Default::default() };
        e.set_param("clouds.coverage", Some(0.3));
        e.set_param("clouds.coverage", Some(0.4));
        assert_eq!(e.asks, [Ask::Param { name: "clouds.coverage".into(), value: json!(0.4) }]);
        assert_eq!((e.param("clouds.coverage").unwrap()["value"].as_f64(), e.param("clouds.coverage").unwrap()["set"].as_bool()), (Some(0.4), Some(true)));
        assert!(e.params_wanted);
        e.set_param("tint", None);
        assert_eq!(e.asks.len(), 2);
        assert_eq!((e.param("tint").unwrap()["value"].as_f64(), e.param("tint").unwrap()["set"].as_bool()), (Some(0.5), Some(false)));
    }

    /// A list read sent before a set keeps the set's row; the set's own
    /// answer replaces it; a cloud set leaves the held layer stale until a
    /// read sent after it answers.
    #[test]
    fn a_set_on_its_way_survives_an_older_list_and_stales_the_layer() {
        let now = Instant::now();
        let mut e = Engine { params: Some(params_of(&tests_stub::params())), ..Default::default() };
        e.layer_sent(now);
        e.layer_answered(Ok(tests_stub::clouds()));
        assert!(e.layer_fresh());

        e.set_param("clouds.coverage", Some(0.3));
        assert!(!e.layer_fresh(), "a set not yet sent");
        e.asks.clear();
        e.param_sent("clouds.coverage");
        assert!(!e.layer_fresh() && e.layer_due(now + LAYER_AFTER_SET));
        e.param_answered(tests_stub::params());
        assert_eq!(e.param("clouds.coverage").unwrap()["value"].as_f64(), Some(0.3), "the older list keeps the set's row");
        e.param_answered(json!({"name": "clouds.coverage", "value": 0.3, "default": null, "about": "", "set": true}));
        e.param_answered(tests_stub::params());
        assert_eq!(e.param("clouds.coverage").unwrap()["value"].as_f64(), Some(0.8), "answered: the list is the truth");

        e.layer_sent(now);
        assert!(!e.layer_due(now + LAYER_AFTER_SET), "a read is on its way");
        e.layer_answered(Ok(tests_stub::clouds()));
        assert!(e.layer_fresh());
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
