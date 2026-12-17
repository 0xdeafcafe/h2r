//! Live instances (`world.instance.set`, `.remove`, `.clear`, `world.instances`;
//! docs/extensions/agent/agent-api-edit.md, "Live instances"; docs/apps/studio/blockout.md,
//! "Into the running game"): convex solids an editor puts in the running
//! level without building the map again. An instance is a name, a light
//! model and convex hulls; each hull has faces (a ring and a material) to
//! draw and planes to collide with.
//!
//! This module is the set and its methods: it validates what comes in,
//! keeps it for the map it was made for (a map change drops it) and says,
//! in every answer, whether anything draws it and whether anything
//! collides with it or has it as a body (`bodies`: the level's collection
//! answers live keys). The renderer reads [`latest`] and says so with
//! [`Consumers::set_drawn`] (`game::instance_draw`); the collision world
//! reads the hulls this module publishes after every change
//! (`sim_collision::hulls`) and says so by registering with its query, which
//! [`flags`] reads. Where neither runs, the answers say `drawn: false` and
//! `collides: false` and the editor treats the edit as one it has to build
//! and reload for.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use agent_proto::hot::method;
use agent_proto::sim::SessionView;
use agent_proto::{RpcError, code};
use runtime::Guest;
use serde_json::{Value, json};

use super::{WithGuest, invalid, object, permit, with};
use crate::{Access, Agent};

pub mod formation;

/// Instances at once.
pub const MAX_INSTANCES: usize = 1024;
/// Characters of an id.
pub const MAX_ID: usize = 64;
/// Hulls of an instance.
pub const MAX_HULLS: usize = 16;
/// Faces of a hull.
pub const MAX_FACES: usize = 64;
/// Corners of a face.
pub const MAX_RING: usize = 32;
/// Planes of a hull.
pub const MAX_PLANES: usize = 64;
/// Characters of a material name.
pub const MAX_MATERIAL: usize = 128;
/// A coordinate's magnitude, world units.
const LIMIT: f64 = 1.0e5;
/// The light models: Quick (the sun and sky fill) and Draft (flat).
pub const LIGHTS: [&str; 2] = ["quick", "draft"];

/// One face to draw.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    /// Counter-clockwise seen from outside.
    pub ring: Vec<[f32; 3]>,
    /// A starter material (`starter/<name>`), `dev`, or a shader's tag path.
    pub material: String,
}

/// One convex piece.
#[derive(Clone, Debug, PartialEq)]
pub struct Hull {
    pub faces: Vec<Face>,
    /// `[nx, ny, nz, d]`, outward, `n . p = d` on the plane.
    pub planes: Vec<[f32; 4]>,
}

/// One live instance.
#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    pub id: String,
    pub light: String,
    pub hulls: Vec<Hull>,
}

/// The set of one map.
#[derive(Clone, Debug, Default)]
pub struct Set {
    preview: Option<Arc<formation::Preview>>,
    /// The map epoch the instances were made for.
    epoch: u64,
    map: BTreeMap<String, Instance>,
    /// Counts every change, for a consumer to see that it has one to read.
    rev: u64,
}

impl Set {
    /// Drops the instances of another map.
    pub fn at_epoch(&mut self, epoch: u64) {
        if self.epoch != epoch {
            self.epoch = epoch;
            if self.preview.take().is_some() || !self.map.is_empty() {
                self.map.clear();
                self.rev += 1;
            }
        }
    }

    /// Adds or replaces `i`.
    pub fn put(&mut self, i: Instance) -> Result<(), String> {
        if self.preview.as_ref().is_some_and(|p| p.contains(&i.id)) {
            return Err(format!("{} is forming", i.id));
        }
        if !self.map.contains_key(&i.id) && self.map.len() >= MAX_INSTANCES {
            return Err(format!("{} instances are live: remove some before adding {}", self.map.len(), i.id));
        }
        self.map.insert(i.id.clone(), i);
        self.rev += 1;
        Ok(())
    }

    /// Whether `id` was there.
    pub fn remove(&mut self, id: &str) -> bool {
        let had = self.map.remove(id).is_some();
        if had {
            self.rev += 1;
        }
        had
    }

    /// How many were there.
    pub fn clear(&mut self) -> usize {
        let n = self.map.len();
        if self.preview.take().is_some() || n > 0 {
            self.map.clear();
            self.rev += 1;
        }
        n
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn rev(&self) -> u64 {
        self.rev
    }

    pub fn get(&self, id: &str) -> Option<&Instance> {
        self.map.get(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Instance> {
        self.map.values()
    }
}

/// What reads the set: set by the renderer and the collision world once
/// they do.
#[derive(Debug, Default)]
pub struct Consumers {
    drawn: AtomicBool,
    collides: AtomicBool,
    bodies: AtomicBool,
    lights: Mutex<BTreeMap<String, super::patches::Light>>,
}

impl Consumers {
    /// The renderer's: the light the instances of each light model it
    /// draws are drawn with, by light model. One not named has none.
    pub fn set_lights(&self, lights: impl IntoIterator<Item = (String, super::patches::Light)>) {
        *self.lights.lock().unwrap_or_else(|e| e.into_inner()) = lights.into_iter().collect();
    }

    /// The light the instances of light model `light` draw with, when the
    /// renderer has said.
    pub fn light(&self, light: &str) -> Option<super::patches::Light> {
        self.lights.lock().unwrap_or_else(|e| e.into_inner()).get(light).cloned()
    }

    pub fn set_drawn(&self, on: bool) {
        self.drawn.store(on, Ordering::Relaxed);
    }

    pub fn set_collides(&self, on: bool) {
        self.collides.store(on, Ordering::Relaxed);
    }

    pub fn set_bodies(&self, on: bool) {
        self.bodies.store(on, Ordering::Relaxed);
    }

    pub fn drawn(&self) -> bool {
        self.drawn.load(Ordering::Relaxed)
    }

    pub fn collides(&self) -> bool {
        self.collides.load(Ordering::Relaxed)
    }

    pub fn bodies(&self) -> bool {
        self.bodies.load(Ordering::Relaxed)
    }
}

static SET: OnceLock<Mutex<Set>> = OnceLock::new();
static CONSUMERS: OnceLock<Consumers> = OnceLock::new();

pub(super) fn lock() -> MutexGuard<'static, Set> {
    SET.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// The consumers' switches.
pub fn consumers() -> &'static Consumers {
    CONSUMERS.get_or_init(Consumers::default)
}

/// The change count and the instances of map epoch `epoch`.
pub fn snapshot(epoch: u64) -> (u64, Vec<Instance>) {
    let mut set = lock();
    at_epoch_locked(&mut set, epoch);
    (set.rev(), set.iter().cloned().collect())
}

/// The change count and the instances now, for a reader that does not know
/// the map epoch (the renderer, once a frame): the agent's executor drops
/// the set when the map changes ([`at_epoch`]).
pub fn latest() -> (u64, Vec<Instance>) {
    let set = lock();
    (set.rev(), set.iter().cloned().collect())
}

/// The map is now epoch `epoch`: the instances of another map go, from the
/// renderer's and the collision world's reads as well.
pub fn at_epoch(epoch: u64) {
    super::region::at_epoch(epoch);
}

pub(super) fn at_epoch_locked(set: &mut Set, epoch: u64) {
    let before = set.rev();
    set.at_epoch(epoch);
    if set.rev() != before {
        publish_collision(set);
    }
}

/// The set's collision planes, as the collision world's hulls.
pub fn collision_hulls(set: &Set) -> Vec<sim_collision::hulls::Hull> {
    set.iter()
        .flat_map(|i| i.hulls.iter())
        .filter(|h| !h.planes.is_empty())
        .map(|h| sim_collision::hulls::Hull { planes: h.planes.clone() })
        .collect()
}

/// Hands the set's hulls to the collision world: every change of the set
/// ends here, so the query reads what the answers say.
pub(super) fn publish_collision(set: &Set) {
    sim_collision::hulls::publish(collision_hulls(set));
}

/// Where the game's guest calls are ([`Agent::set_instance_wake`]).
pub type Waker = Arc<Mutex<Option<crate::sim::calls::Shared>>>;

/// Wakes queued and not yet run: a ticket dropped before its call runs
/// withdraws it, so they are held here until they have an outcome.
static WAKES: Mutex<Vec<crate::sim::calls::PendingCall>> = Mutex::new(Vec::new());

/// The boxes of the hulls that collide, from their faces' corners.
pub(super) fn hull_boxes<'a>(instances: impl IntoIterator<Item = &'a Instance>) -> Vec<([f32; 3], [f32; 3])> {
    let mut out = Vec::new();
    for hull in instances.into_iter().flat_map(|i| i.hulls.iter()).filter(|h| !h.planes.is_empty()) {
        let mut corners = hull.faces.iter().flat_map(|f| f.ring.iter());
        let Some(first) = corners.next() else { continue };
        let (mut lo, mut hi) = (*first, *first);
        for c in corners {
            for k in 0..3 {
                lo[k] = lo[k].min(c[k]);
                hi[k] = hi[k].max(c[k]);
            }
        }
        out.push((lo, hi));
    }
    out
}

/// Wakes the objects near `boxes` on the game's next tick: the hulls a
/// call changed, as they were and as they are. No boxes, no call; without
/// guest calls installed, nothing is queued.
pub(super) fn wake_near(waker: &Waker, boxes: Vec<([f32; 3], [f32; 3])>) {
    if boxes.is_empty() {
        return;
    }
    let Some(calls) = waker.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
    let mut held = WAKES.lock().unwrap_or_else(|e| e.into_inner());
    held.retain(|t| t.outcome().is_none());
    if let Ok(ticket) = crate::sim::calls::submit(&calls, crate::sim::calls::Call::WakeNear { boxes }) {
        held.push(ticket);
    }
}

fn number(v: &Value, at: &str) -> Result<f32, String> {
    let n = v.as_f64().ok_or_else(|| format!("{at}: not a number"))?;
    if !n.is_finite() || n.abs() > LIMIT {
        return Err(format!("{at}: {n} is not within {LIMIT} world units"));
    }
    Ok(n as f32)
}

fn point(v: &Value, at: &str) -> Result<[f32; 3], String> {
    let a = v.as_array().filter(|a| a.len() == 3).ok_or_else(|| format!("{at}: [x, y, z]"))?;
    Ok([number(&a[0], at)?, number(&a[1], at)?, number(&a[2], at)?])
}

fn list<'a>(v: &'a Value, at: &str, max: usize) -> Result<&'a Vec<Value>, String> {
    let a = v.as_array().ok_or_else(|| format!("{at}: a list"))?;
    if a.is_empty() || a.len() > max {
        return Err(format!("{at}: 1 to {max} entries, not {}", a.len()));
    }
    Ok(a)
}

/// One instance of a request, checked.
pub fn parse(v: &Value, at: &str) -> Result<Instance, String> {
    let id = v["id"].as_str().ok_or_else(|| format!("{at}.id: a string"))?;
    if id.is_empty() || id.len() > MAX_ID || !id.chars().all(|c| c.is_ascii_graphic()) {
        return Err(format!("{at}.id: 1 to {MAX_ID} printable ASCII characters"));
    }
    let light = v["light"].as_str().unwrap_or("quick");
    if !LIGHTS.contains(&light) {
        return Err(format!("{at}.light: one of {}", LIGHTS.join(", ")));
    }
    let mut hulls = Vec::new();
    for (h, hull) in list(&v["hulls"], &format!("{at}.hulls"), MAX_HULLS)?.iter().enumerate() {
        let at_h = format!("{at}.hulls[{h}]");
        let mut faces = Vec::new();
        for (f, face) in list(&hull["faces"], &format!("{at_h}.faces"), MAX_FACES)?.iter().enumerate() {
            let at_f = format!("{at_h}.faces[{f}]");
            let ring = list(&face["ring"], &format!("{at_f}.ring"), MAX_RING)?;
            if ring.len() < 3 {
                return Err(format!("{at_f}.ring: a face has 3 corners at least"));
            }
            let ring = ring
                .iter()
                .enumerate()
                .map(|(p, c)| point(c, &format!("{at_f}.ring[{p}]")))
                .collect::<Result<Vec<_>, _>>()?;
            let material = face["material"].as_str().unwrap_or_default();
            if material.is_empty() || material.len() > MAX_MATERIAL {
                return Err(format!("{at_f}.material: 1 to {MAX_MATERIAL} characters"));
            }
            faces.push(Face { ring, material: material.to_owned() });
        }
        let mut planes = Vec::new();
        if !hull["planes"].is_null() {
            for (p, plane) in list(&hull["planes"], &format!("{at_h}.planes"), MAX_PLANES)?.iter().enumerate() {
                let at_p = format!("{at_h}.planes[{p}]");
                let a = plane.as_array().filter(|a| a.len() == 4).ok_or_else(|| format!("{at_p}: [nx, ny, nz, d]"))?;
                let plane = [
                    number(&a[0], &at_p)?,
                    number(&a[1], &at_p)?,
                    number(&a[2], &at_p)?,
                    number(&a[3], &at_p)?,
                ];
                let len = (plane[0] * plane[0] + plane[1] * plane[1] + plane[2] * plane[2]).sqrt();
                if !(0.99..=1.01).contains(&len) {
                    return Err(format!("{at_p}: the normal has length {len}, not 1"));
                }
                planes.push(plane);
            }
        }
        hulls.push(Hull { faces, planes });
    }
    Ok(Instance { id: id.to_owned(), light: light.to_owned(), hulls })
}

fn json_of(i: &Instance) -> Value {
    json!({
        "id": i.id,
        "light": i.light,
        "hulls": i.hulls.len(),
        "faces": i.hulls.iter().map(|h| h.faces.len()).sum::<usize>(),
        "planes": i.hulls.iter().map(|h| h.planes.len()).sum::<usize>(),
        // The light its light model's instances draw with, baked as one:
        // null for `draft` and until the renderer has drawn them.
        "lit": consumers().light(&i.light).map_or(Value::Null, |l| l.json()),
    })
}

fn flags() -> Value {
    // The collision world says it reads the set when its query is installed.
    consumers().set_collides(sim_collision::hulls::registered());
    // The level's collection says it answers live keys when it registers.
    consumers().set_bodies(sim_collision::live_faces::bodies());
    json!({"drawn": consumers().drawn(), "collides": consumers().collides(), "bodies": consumers().bodies()})
}

pub(super) fn add_methods<S>(agent: &Agent, guest: &WithGuest, session: &Arc<S>)
where
    S: Fn(&Guest, &crate::GameCtx<'_>) -> SessionView + Send + Sync + 'static,
{
    let waker = agent.instance_waker();
    let (g, probe, w) = (Arc::clone(guest), Arc::clone(session), Arc::clone(&waker));
    agent.add_game_method(method::WORLD_INSTANCE_SET, Access::Act, move |p, ctx| {
        let o = object(&p)?;
        let listed = o.get("instances").ok_or_else(|| invalid("instances: a list of instances"))?;
        let parsed = list(listed, "instances", MAX_INSTANCES)
            .and_then(|a| a.iter().enumerate().map(|(i, v)| parse(v, &format!("instances[{i}]"))).collect::<Result<Vec<_>, _>>())
            .map_err(invalid)?;
        with(&g, |g| permit(probe(g, ctx), &p, ctx.epoch))?;
        let mut set = lock();
        at_epoch_locked(&mut set, ctx.map_epoch);
        let n = parsed.len();
        let ids: Vec<String> = parsed.iter().map(|i| i.id.clone()).collect();
        let mut boxes = hull_boxes(ids.iter().filter_map(|id| set.get(id)));
        let put = parsed.into_iter().try_for_each(|i| set.put(i));
        publish_collision(&set);
        boxes.extend(hull_boxes(ids.iter().filter_map(|id| set.get(id))));
        wake_near(&w, boxes);
        put.map_err(|e| RpcError::new(code::UNAVAILABLE, e))?;
        let mut reply = flags();
        reply["set"] = json!(n);
        reply["live"] = json!(set.len());
        Ok(reply)
    });

    let (g, probe, w) = (Arc::clone(guest), Arc::clone(session), Arc::clone(&waker));
    agent.add_game_method(method::WORLD_INSTANCE_REMOVE, Access::Act, move |p, ctx| {
        let o = object(&p)?;
        let ids = o
            .get("ids")
            .and_then(Value::as_array)
            .ok_or_else(|| invalid("ids: a list of instance ids"))?;
        with(&g, |g| permit(probe(g, ctx), &p, ctx.epoch))?;
        let mut set = lock();
        at_epoch_locked(&mut set, ctx.map_epoch);
        let boxes = hull_boxes(ids.iter().filter_map(Value::as_str).filter_map(|id| set.get(id)));
        let removed = ids.iter().filter_map(Value::as_str).filter(|id| set.remove(id)).count();
        publish_collision(&set);
        wake_near(&w, boxes);
        let mut reply = flags();
        reply["removed"] = json!(removed);
        reply["live"] = json!(set.len());
        Ok(reply)
    });

    let (g, probe) = (Arc::clone(guest), Arc::clone(session));
    let w = waker;
    agent.add_game_method(method::WORLD_INSTANCE_CLEAR, Access::Act, move |p, ctx| {
        with(&g, |g| permit(probe(g, ctx), &p, ctx.epoch))?;
        let mut set = lock();
        at_epoch_locked(&mut set, ctx.map_epoch);
        let boxes = hull_boxes(set.iter());
        let cleared = set.clear();
        publish_collision(&set);
        wake_near(&w, boxes);
        let mut reply = flags();
        reply["cleared"] = json!(cleared);
        reply["live"] = json!(0);
        Ok(reply)
    });

    agent.add_game_method(method::WORLD_INSTANCES, Access::Read, move |_, ctx| {
        let mut set = lock();
        at_epoch_locked(&mut set, ctx.map_epoch);
        let mut reply = flags();
        reply["rev"] = json!(set.rev());
        let b = sim_collision::live_faces::stats();
        reply["body"] = json!({
            "faces": b.faces,
            "queries": b.queries,
            "keys": b.keys,
            "children": b.children,
            "stale": b.stale,
            "dropped": b.dropped,
            "declined": b.declined,
        });
        reply["instances"] = json!(set.iter().map(json_of).collect::<Vec<_>>());
        Ok(reply)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(id: &str) -> Value {
        json!({
            "id": id,
            "hulls": [{
                "faces": [{"ring": [[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0]], "material": "dev"}],
                "planes": [[0, 0, -1, 0]],
            }],
        })
    }

    #[test]
    fn a_request_is_checked_and_named_by_where_it_fails() {
        let i = parse(&square("blockout:ramp"), "instances[0]").unwrap();
        assert_eq!((i.id.as_str(), i.light.as_str(), i.hulls.len()), ("blockout:ramp", "quick", 1));
        assert_eq!(i.hulls[0].faces[0].ring.len(), 4);

        let mut bad = square("b");
        bad["hulls"][0]["faces"][0]["ring"] = json!([[0, 0, 0], [1, 0, 0]]);
        assert!(parse(&bad, "instances[3]").unwrap_err().starts_with("instances[3].hulls[0].faces[0].ring"));
        let mut bad = square("b");
        bad["hulls"][0]["faces"][0]["ring"][1] = json!([1.0e9, 0, 0]);
        assert!(parse(&bad, "i").unwrap_err().contains("ring[1]"));
        let mut bad = square("b");
        bad["hulls"][0]["planes"] = json!([[0, 0, -2, 0]]);
        assert!(parse(&bad, "i").unwrap_err().contains("not 1"));
        let mut bad = square("b");
        bad["hulls"][0]["faces"][0]["material"] = json!("");
        assert!(parse(&bad, "i").unwrap_err().contains("material"));
        let mut bad = square("b");
        bad["light"] = json!("bake");
        assert!(parse(&bad, "i").unwrap_err().contains("light"));
        assert!(parse(&square(""), "i").unwrap_err().contains("id"));
        assert!(parse(&json!({"id": "x", "hulls": []}), "i").unwrap_err().contains("hulls"));
    }

    #[test]
    fn the_set_puts_replaces_removes_and_clears_and_has_a_ceiling() {
        let mut set = Set::default();
        let a = parse(&square("a"), "i").unwrap();
        set.put(a.clone()).unwrap();
        set.put(a).unwrap();
        assert_eq!(set.len(), 1, "the same id replaces");
        let rev = set.rev();
        assert!(!set.remove("zzz"));
        assert_eq!(set.rev(), rev, "removing what is not there changes nothing");
        assert!(set.remove("a"));
        for n in 0..MAX_INSTANCES {
            set.put(parse(&square(&format!("b{n}")), "i").unwrap()).unwrap();
        }
        assert!(set.put(parse(&square("one-too-many"), "i").unwrap()).is_err());
        assert_eq!(set.clear(), MAX_INSTANCES);
        assert!(set.is_empty());
    }

    #[test]
    fn a_new_map_drops_the_instances_of_the_old() {
        let mut set = Set::default();
        set.at_epoch(1);
        set.put(parse(&square("a"), "i").unwrap()).unwrap();
        set.at_epoch(1);
        assert_eq!(set.len(), 1);
        set.at_epoch(2);
        assert!(set.is_empty());
    }

    fn box_json(id: &str, z: f64) -> Value {
        json!({
            "id": id,
            "hulls": [{
                "faces": [{"ring": [[0, 0, z + 2.0], [2, 0, z + 2.0], [2, 2, z + 2.0], [0, 2, z + 2.0]], "material": "dev"}],
                "planes": [[1, 0, 0, 2], [-1, 0, 0, 0], [0, 1, 0, 2], [0, -1, 0, 0], [0, 0, 1, z + 2.0], [0, 0, -1, -z]],
            }],
        })
    }

    #[test]
    fn a_box_collides_until_it_is_removed_and_the_switch_follows_the_registration() {
        // The one test that owns the global hull set and the registration.
        let mut set = Set::default();
        set.put(parse(&box_json("box", 0.0), "i").unwrap()).unwrap();
        publish_collision(&set);
        let hulls = sim_collision::hulls::current().expect("the box is published");
        let hit = sim_collision::hulls::segment(&hulls, [1.0, 1.0, 5.0], [0.0, 0.0, -10.0], 1.0).expect("a ray hits it");
        assert_eq!(hit.plane, [0.0, 0.0, 1.0, 2.0], "its top face");
        assert!((hit.fraction - 0.3).abs() < 1e-6);
        assert!(sim_collision::hulls::contains(&hulls, [1.0, 1.0, 1.0]));
        assert_eq!(sim_collision::live_faces::stats().faces, 6, "a cube has six faces");
        assert_eq!(flags()["bodies"], json!(false), "false until register_bodies");
        sim_collision::live_faces::register_bodies();
        assert_eq!(flags()["bodies"], json!(true), "true once the level's collection registers");

        assert!(set.remove("box"));
        publish_collision(&set);
        assert!(sim_collision::hulls::current().is_none(), "a removed instance no longer collides");

        assert_eq!(flags()["collides"], json!(sim_collision::hulls::registered()));
        sim_collision::hulls::register();
        assert_eq!(flags()["collides"], json!(true), "on once the collision world registers");
        consumers().set_drawn(true);
        assert_eq!(flags()["drawn"], json!(true));
        consumers().set_drawn(false);
    }

    #[test]
    fn the_consumers_say_what_reads_the_set() {
        let c = Consumers::default();
        assert!(!c.drawn() && !c.collides());
        c.set_drawn(true);
        assert!(c.drawn() && !c.collides() && !c.bodies());
        c.set_bodies(true);
        assert!(c.bodies());
    }
}
