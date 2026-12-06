//! `profile.view`: the local player put overhead, looking down on a whole
//! fight or the whole map, for profiling runs
//! (docs/extensions/agent/agent-api-sim.md, "profile.view").
//!
//! It sets the cheats a watcher needs (`cheat.set`, the game crate's host
//! method): `noclip` holds the unit where it is put, through geometry and
//! without falling, `fly` keeps it flying if noclip goes, `god` keeps it
//! alive, `hidden` keeps the AI off it (they fight each other) and
//! `hide_hud` clears the view. The first-person arms and weapon go too:
//! the renderer's `pass.first_person` toggle (`render.toggle`) off, where
//! a renderer declares it. Then it places the player with
//! `sim.state.set`'s teleport (the game's own, at the next tick) at the
//! camera point, `exact` (the object move: the placement refuses a point
//! outside the level's rooms), facing down.
//!
//! Where: `over: "fight"` looks down on the densest group of actors (the
//! actor with the most others within `radius`, and the centroid of that
//! group); `over: "map"` on the middle of the active structure BSP's world
//! bounds (the sbsp's `+0x34`, six floats: x, y and z as min and max pairs;
//! `docs/games/h1/multiplayer/notes/2026-12-05-multiplayer-reference.md`, "Everything else", E `0xa5ed3`), from just under
//! its top. `pos` names the point looked down on instead.
//!
//! The answer says the pose and every setting, and `repeat` is the call
//! that puts a later run in the same pose. `{"off": true}` puts the cheats
//! back as they were and the player back where it stood.

use agent_proto::sim::SetParams;
use agent_proto::{Kind, Object, RpcError, code};
use guest_layout::GuestMemory;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{R, Sim, invalid, params};
use crate::exec::GameCtx;

/// The cheats `profile.view` sets, all to true.
pub const CHEATS: [&str; 5] = ["noclip", "fly", "god", "hidden", "hide_hud"];
/// The host methods it asks (the game crate's cheats).
const CHEAT_LIST: &str = "cheat.list";
const CHEAT_SET: &str = "cheat.set";
/// The renderer's toggles, and the one it switches off: the first-person
/// arms and weapon (docs/extensions/agent/agent-api-edit.md, "Pass toggles").
const RENDER_TOGGLE: &str = "render.toggle";
pub const FIRST_PERSON: &str = "pass.first_person";

/// The structure BSP the game has active (a pointer to its tag data).
pub const ACTIVE_STRUCTURE: u32 = sim_collision::layout::ACTIVE_STRUCTURE;
/// In it, the world bounds: x, y, z as (min, max) pairs.
pub const SBSP_WORLD_BOUNDS: u32 = 0x34;

/// Default pitch: straight down, as near as `sim.state.set` takes.
pub const PITCH: f64 = -89.0;
/// Default yaw (degrees about +z from +x).
pub const YAW: f64 = 0.0;
/// The fight's group: actors within this many world units of one another.
pub const RADIUS: f64 = 30.0;
/// Above a fight: at least this high, else twice the group's spread.
pub const FIGHT_HEIGHT: f64 = 30.0;
/// Over the map: this far under the top of the BSP's bounds.
pub const MAP_CEILING: f64 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Over {
    Fight,
    Map,
}

impl Over {
    fn name(self) -> &'static str {
        match self {
            Over::Fight => "fight",
            Over::Map => "map",
        }
    }
}

/// `profile.view`'s params.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Params {
    /// Undo: the cheats as they were, the player where it stood.
    #[serde(default)]
    pub off: bool,
    /// What to look down on (default `fight`).
    #[serde(default)]
    pub over: Option<Over>,
    /// The point looked down on, in place of `over`'s.
    #[serde(default)]
    pub pos: Option<[f64; 3]>,
    /// World units above that point.
    #[serde(default)]
    pub height: Option<f64>,
    #[serde(default)]
    pub yaw: Option<f64>,
    /// Degrees up from level, -89 to 89 (default -89).
    #[serde(default)]
    pub pitch: Option<f64>,
    /// The fight's grouping distance (default [`RADIUS`]).
    #[serde(default)]
    pub radius: Option<f64>,
    /// `player.<n>` (default the player on local user 0).
    #[serde(default)]
    pub player: Option<String>,
}

/// The densest group of actors: its centroid, its size and how far its
/// farthest actor stands from the centroid, level.
#[derive(Debug, Clone, PartialEq)]
pub struct Fight {
    pub centroid: [f64; 3],
    pub actors: usize,
    pub spread: f64,
    /// Every live actor in the world.
    pub of: usize,
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}

/// The fight among `actors` (positions): the actor with the most others
/// within `radius` (ties to the one nearest `near`), and the centroid of
/// it and those others. `None` with no actors.
pub fn fight(actors: &[[f64; 3]], radius: f64, near: Option<[f64; 3]>) -> Option<Fight> {
    let group = |a: [f64; 3]| -> Vec<[f64; 3]> {
        actors.iter().copied().filter(|b| dist(a, *b) <= radius).collect()
    };
    let best = actors
        .iter()
        .copied()
        .map(|a| (group(a).len(), near.map_or(0.0, |n| dist(a, n)), a))
        .max_by(|x, y| x.0.cmp(&y.0).then(y.1.total_cmp(&x.1)))?;
    let members = group(best.2);
    let n = members.len() as f64;
    let mut c = [0.0; 3];
    for m in &members {
        for i in 0..3 {
            c[i] += m[i];
        }
    }
    let c = c.map(|s| s / n);
    let spread = members
        .iter()
        .map(|m| ((m[0] - c[0]).powi(2) + (m[1] - c[1]).powi(2)).sqrt())
        .fold(0.0, f64::max);
    Some(Fight {
        centroid: c,
        actors: members.len(),
        spread,
        of: actors.len(),
    })
}

/// The active structure BSP's world bounds (min, max), when a BSP is
/// active and its bounds are sane.
pub fn bsp_bounds(m: &dyn GuestMemory) -> Option<([f64; 3], [f64; 3])> {
    let sbsp = m.u32(ACTIVE_STRUCTURE).ok()?;
    if sbsp == 0 || sbsp == u32::MAX {
        return None;
    }
    let mut v = [0f32; 6];
    for (i, x) in v.iter_mut().enumerate() {
        *x = m.f32(sbsp.wrapping_add(SBSP_WORLD_BOUNDS + 4 * i as u32)).ok()?;
    }
    let min = [v[0], v[2], v[4]].map(f64::from);
    let max = [v[1], v[3], v[5]].map(f64::from);
    ((0..3).all(|i| min[i].is_finite() && max[i].is_finite() && min[i] < max[i])).then_some((min, max))
}

/// What `profile.view` changed, to undo.
#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    /// Each cheat it set and its value before.
    pub cheats: Vec<(String, Value)>,
    /// Each render toggle it switched off and whether it was on before.
    pub toggles: Vec<(String, bool)>,
    /// The player, and where it stood and faced before.
    pub player: String,
    pub pos: Option<[f64; 3]>,
    pub yaw: Option<f64>,
    pub pitch: Option<f64>,
}

fn unavailable(m: impl Into<String>) -> RpcError {
    RpcError::new(code::UNAVAILABLE, m)
}

/// A host method's answer, or why there is none.
fn host(ctx: &mut GameCtx<'_>, name: &str, p: Value) -> R {
    ctx.host(name, p).unwrap_or_else(|| {
        Err(unavailable(format!(
            "no {name} here (the game's cheats feature isn't installed)"
        )))
    })
}

/// Each cheat's value in a `cheat.list` answer.
fn cheat_values(list: &Value) -> Map<String, Value> {
    list["cheats"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| Some((c["name"].as_str()?.to_owned(), c["value"].clone())))
        .collect()
}

impl Sim {
    /// `profile.view` ([`Params`]).
    pub(super) fn profile_view(&mut self, v: Value, ctx: &mut GameCtx<'_>) -> R {
        let p: Params = params(v)?;
        if p.off {
            return self.overhead_off(ctx);
        }
        if let Some(h) = p.height
            && !(h.is_finite() && h >= 0.0)
        {
            return Err(invalid("height: a number of world units, 0 or more"));
        }
        let radius = p.radius.unwrap_or(RADIUS);
        if !(radius.is_finite() && radius > 0.0) {
            return Err(invalid("radius: a positive number of world units"));
        }
        if p.pos.is_some() && p.over.is_some() {
            return Err(invalid("pos or over, not both"));
        }
        // Checked by sim.state.set's own rule before anything changes.
        self.host_write(ctx)?;
        let objects = ctx
            .reader
            .objects()
            .map_err(|e| RpcError::new(code::UNAVAILABLE, e))?;
        let who = match &p.player {
            Some(w) => w.clone(),
            None => Self::mark_player(None, &objects)?,
        };
        let id = format!("player.{}", self.target(&who)?);
        let me: Option<&Object> = objects.iter().find(|o| o.kind == Kind::Player && o.id == id);
        let over = p.over.unwrap_or(Over::Fight);
        let mut about = Map::new();
        let (target, height) = match (p.pos, over) {
            (Some(pos), _) => (pos, p.height.unwrap_or(FIGHT_HEIGHT)),
            (None, Over::Fight) => {
                let actors: Vec<[f64; 3]> = objects
                    .iter()
                    .filter(|o| o.kind == Kind::Actor)
                    .filter_map(|o| o.pos)
                    .collect();
                let f = fight(&actors, radius, me.and_then(|o| o.pos)).ok_or_else(|| {
                    RpcError::new(
                        code::GONE,
                        "no actors in the world to look down on: give over: \"map\" or pos",
                    )
                })?;
                about.insert(
                    "fight".into(),
                    json!({"centroid": f.centroid, "actors": f.actors, "of": f.of,
                           "spread": f.spread, "radius": radius}),
                );
                (f.centroid, p.height.unwrap_or(FIGHT_HEIGHT.max(2.0 * f.spread)))
            }
            (None, Over::Map) => {
                let (min, max) = ctx.with_guest(|m| Ok(bsp_bounds(m)))?.ok_or_else(|| {
                    unavailable("no active structure BSP with world bounds to look down on")
                })?;
                about.insert("bounds".into(), json!({"min": min, "max": max}));
                let target = [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0, min[2]];
                let h = p.height.unwrap_or((max[2] - MAP_CEILING - min[2]).max(0.0));
                (target, h)
            }
        };
        if !target.iter().all(|c| c.is_finite()) {
            return Err(invalid("pos: three finite numbers"));
        }
        let yaw = p.yaw.unwrap_or(YAW);
        let pitch = p.pitch.unwrap_or(PITCH);
        let camera = [target[0], target[1], target[2] + height];
        // The cheats first: noclip holds the body where the teleport puts
        // it from the tick after.
        let before = cheat_values(&host(ctx, CHEAT_LIST, Value::Null)?);
        let mut set = Vec::new();
        let mut cheats = Map::new();
        for name in CHEATS {
            let was = before.get(name).cloned().unwrap_or(Value::Bool(false));
            host(ctx, CHEAT_SET, json!({"name": name, "value": true}))?;
            set.push((name.to_owned(), was));
            cheats.insert(name.into(), Value::Bool(true));
        }
        // The first-person model: where a renderer declares the toggle
        // (none headless, or without the gpu feature).
        let mut toggles = Vec::new();
        if let Some(Ok(t)) = ctx.host(RENDER_TOGGLE, json!({"name": FIRST_PERSON})) {
            let was = t["on"].as_bool().unwrap_or(true);
            host(ctx, RENDER_TOGGLE, json!({"name": FIRST_PERSON, "on": false}))?;
            toggles.push((FIRST_PERSON.to_owned(), was));
            cheats.insert(FIRST_PERSON.into(), Value::Bool(false));
        }
        // A second profile.view keeps the first's record of before.
        let held = match self.overhead.take() {
            Some(h) if h.player == id => h,
            _ => Held {
                cheats: set,
                toggles,
                player: id.clone(),
                pos: me.and_then(|o| o.pos),
                yaw: me.and_then(|o| o.yaw),
                pitch: me.and_then(|o| o.pitch),
            },
        };
        let was: Map<String, Value> = held
            .cheats
            .iter()
            .cloned()
            .chain(held.toggles.iter().map(|(n, on)| (n.clone(), Value::Bool(*on))))
            .collect();
        self.overhead = Some(held);
        let repeat = json!({"pos": target, "height": height, "yaw": yaw, "pitch": pitch});
        let mut extra = about;
        extra.insert("over".into(), json!(if p.pos.is_some() { "pos" } else { over.name() }));
        extra.insert("target".into(), json!(target));
        extra.insert("height".into(), json!(height));
        extra.insert("camera".into(), json!(camera));
        extra.insert("yaw".into(), json!(yaw));
        extra.insert("pitch".into(), json!(pitch));
        extra.insert("cheats".into(), Value::Object(cheats));
        extra.insert("was".into(), Value::Object(was));
        extra.insert("repeat".into(), repeat);
        let set = SetParams {
            player: id,
            pos: Some(camera),
            // Above the map is outside every room: the placement refuses it.
            exact: true,
            yaw: Some(yaw),
            pitch: Some(pitch),
            ..SetParams::default()
        };
        self.set_state(set, ctx, extra)
    }

    /// `profile.view {off: true}`: each cheat back to its value before, and
    /// the player back where it stood (the game's teleport).
    fn overhead_off(&mut self, ctx: &mut GameCtx<'_>) -> R {
        let Some(h) = self.overhead.take() else {
            return Err(RpcError::new(
                code::GONE,
                "no profile.view to undo (none set, or undone already)",
            ));
        };
        let mut restored = Map::new();
        for (name, was) in &h.cheats {
            host(ctx, CHEAT_SET, json!({"name": name, "value": was}))?;
            restored.insert(name.clone(), was.clone());
        }
        for (name, was) in &h.toggles {
            host(ctx, RENDER_TOGGLE, json!({"name": name, "on": was}))?;
            restored.insert(name.clone(), Value::Bool(*was));
        }
        let mut extra = Map::new();
        extra.insert("off".into(), json!(true));
        extra.insert("cheats".into(), Value::Object(restored));
        let Some(pos) = h.pos else {
            extra.insert("player".into(), json!(h.player));
            extra.insert("left".into(), json!("no position before: the player stays where it is"));
            return Ok(Value::Object(extra));
        };
        let set = SetParams {
            player: h.player,
            pos: Some(pos),
            yaw: h.yaw,
            pitch: h.yaw.and(h.pitch.map(|p| p.clamp(PITCH, -PITCH))),
            ..SetParams::default()
        };
        self.set_state(set, ctx, extra)
    }
}
