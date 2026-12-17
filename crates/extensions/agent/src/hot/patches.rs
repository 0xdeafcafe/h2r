//! Live terrain patches (`world.patch.set`, `.stroke`, `.state`, `.remove`,
//! `.clear`, `world.patches`, `world.patch.at`; docs/extensions/agent/agent-api-edit.md,
//! "Live terrain patches"): a patch of ground set, changed and removed in a
//! running match without a map build. A patch is a [`Grid`] (65 x 65 height
//! samples over one 32 wu lattice cell, with holes), the names of up to four
//! materials and, optionally, a weight a material a cell.
//!
//! Shaped as [`super::instances`]: this module is the set and its methods.
//! It checks what comes in, keeps it for the map it was made for (a map change
//! drops it) and says, in every answer, whether anything draws it, collides
//! with it or has it as a body. The renderer reads [`latest`] and says so with
//! [`Consumers::set_drawn`]; the collision world reads the grids of the solid
//! patches this module publishes after every change (`sim_collision::patches`)
//! and says so by registering, which [`flags`] reads. Every change queues
//! `Call::WakeNear` for the boxes it changed, before and after, so a body
//! resting on ground that moved falls or rises with it.
//!
//! What a consumer calls: [`latest`] for the patches, [`Patch::weight`] and
//! [`Patch::cell_material`] for the materials, `patch.grid` for heights and
//! holes.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use agent_proto::hot::{decode_base64, encode_base64, method};
use agent_proto::sim::SessionView;
use runtime::Guest;
use serde_json::{Value, json};
use sim_collision::patches::{self as terrain, CELLS, Grid, SAMPLES, SIZE, Z_UNITS};

use super::instances::{MAX_ID, MAX_MATERIAL, Waker};
use super::{WithGuest, invalid, object, permit, with};
use crate::{Access, Agent};

/// Patches at once: the collision key's slot is 8 bits.
pub const MAX_PATCHES: usize = terrain::MAX_PATCHES;
/// Patches in one `world.patch.set`: a request line is at most 1 MiB.
pub const MAX_PER_CALL: usize = 16;
/// Materials of a patch.
pub const MAX_MATERIALS: usize = 4;
/// The lattice cell index's magnitude: 1e5 world units.
pub const MAX_CELL: i64 = 3125;
/// The largest stroke radius, world units.
pub const MAX_RADIUS: f64 = 64.0;
/// A coordinate's magnitude, world units.
const LIMIT: f64 = 1.0e5;
/// Bytes of a patch's `holes`: 64 x 64 bits.
const HOLE_BYTES: usize = CELLS * CELLS / 8;
/// Bytes of a patch's `weights`: four a cell.
const WEIGHT_BYTES: usize = CELLS * CELLS * 4;
/// The tallest a sample is above `z0`.
const MAX_SAMPLE: i64 = u16::MAX as i64;

/// One patch of ground.
#[derive(Clone, Debug, PartialEq)]
pub struct Patch {
    pub id: String,
    /// Heights, holes and where it sits: what collision and Havok read.
    pub grid: Arc<Grid>,
    /// 1 to 4 names: `starter/<name>`, `dev` or a shader's tag path.
    pub materials: Vec<String>,
    /// `(r * 64 + c) * 4 + k` for grid cell `(c, r)`; none puts every cell
    /// on material 0.
    pub weights: Option<Arc<Vec<u8>>>,
    /// Published to collision and Havok.
    pub solid: bool,
    /// 0 to 1; below 1 only while not solid.
    pub reveal: f32,
}

impl Patch {
    /// The weight of material `k` in grid cell `(c, r)`.
    pub fn weight(&self, c: usize, r: usize, k: usize) -> u8 {
        match &self.weights {
            Some(w) if k < 4 && c < CELLS && r < CELLS => w[(r * CELLS + c) * 4 + k],
            Some(_) => 0,
            None => u8::from(k == 0) * 255,
        }
    }

    /// The material a cell draws: the one with the most weight (the lowest
    /// index on a tie, and 0 where every weight is 0).
    pub fn cell_material(&self, c: usize, r: usize) -> usize {
        let mut best = (0usize, 0u8);
        for k in 0..self.materials.len().min(4) {
            let w = self.weight(c, r, k);
            if w > best.1 {
                best = (k, w);
            }
        }
        best.0
    }
}

/// One pair of neighbours whose shared samples differ.
#[derive(Clone, Debug, PartialEq)]
pub struct Seam {
    /// The patch at the lower lattice cell, and its neighbour to +x or +y.
    pub a: String,
    pub b: String,
    /// Shared samples that differ.
    pub samples: usize,
    /// The largest difference, world units.
    pub max: f64,
}

/// The set of one map.
#[derive(Clone, Debug, Default)]
pub struct Set {
    /// The map epoch the patches were made for.
    epoch: u64,
    map: BTreeMap<String, Patch>,
    /// Counts the changes that need a mesh built again.
    mesh_rev: u64,
    /// Counts every change.
    state_rev: u64,
}

impl Set {
    /// Drops the patches of another map.
    pub fn at_epoch(&mut self, epoch: u64) {
        if self.epoch != epoch {
            self.epoch = epoch;
            self.clear();
        }
    }

    /// Adds or replaces `patches`, or says which one is wrong and changes
    /// nothing: the same id twice, a lattice cell two of them or another id
    /// hold, or more than [`MAX_PATCHES`] live afterwards.
    pub fn put_all(&mut self, patches: Vec<Patch>) -> Result<(), String> {
        let mut ids: HashMap<&str, usize> = HashMap::new();
        let mut cells: HashMap<[i32; 2], usize> = HashMap::new();
        for (i, p) in patches.iter().enumerate() {
            if let Some(j) = ids.insert(&p.id, i) {
                return Err(format!("patches[{i}].id: {:?} is also patches[{j}]'s", p.id));
            }
            if let Some(j) = cells.insert(p.grid.at, i) {
                return Err(format!("patches[{i}].at: {:?} is patches[{j}]'s cell", p.grid.at));
            }
        }
        for q in self.map.values().filter(|q| !ids.contains_key(q.id.as_str())) {
            if let Some(&i) = cells.get(&q.grid.at) {
                return Err(format!("patches[{i}].at: {:?} is held by {:?}", q.grid.at, q.id));
            }
        }
        let kept = self.map.len() - patches.iter().filter(|p| self.map.contains_key(&p.id)).count();
        if kept + patches.len() > MAX_PATCHES {
            return Err(format!("patches: {} would be live, at most {MAX_PATCHES}: remove some first", kept + patches.len()));
        }
        for p in patches {
            self.map.insert(p.id.clone(), p);
        }
        self.mesh_rev += 1;
        self.state_rev += 1;
        Ok(())
    }

    /// Puts new grids in patches that are there (a stroke).
    pub fn rewrite(&mut self, grids: Vec<(String, Arc<Grid>)>) {
        let mut any = false;
        for (id, g) in grids {
            if let Some(p) = self.map.get_mut(&id) {
                p.grid = g;
                any = true;
            }
        }
        if any {
            self.mesh_rev += 1;
            self.state_rev += 1;
        }
    }

    /// Sets `solid` and `reveal` on the patches of `ids` that are there, or
    /// says which one would be solid and not fully revealed and changes
    /// nothing. How many changed.
    pub fn set_state(&mut self, ids: &[String], solid: Option<bool>, reveal: Option<f32>) -> Result<usize, String> {
        for id in ids {
            let Some(p) = self.map.get(id) else { continue };
            let (s, r) = (solid.unwrap_or(p.solid), reveal.unwrap_or(p.reveal));
            if s && r < 1.0 {
                return Err(format!("{id}: reveal {r} under 1 with solid true: turn solid off first"));
            }
        }
        let mut changed = 0;
        let mut seen = HashSet::new();
        for id in ids.iter().filter(|id| seen.insert(id.as_str())) {
            let Some(p) = self.map.get_mut(id) else { continue };
            let (s, r) = (solid.unwrap_or(p.solid), reveal.unwrap_or(p.reveal));
            if (s, r) != (p.solid, p.reveal) {
                p.solid = s;
                p.reveal = r;
                changed += 1;
            }
        }
        if changed > 0 {
            self.state_rev += 1;
        }
        Ok(changed)
    }

    /// Whether `id` was there.
    pub fn remove(&mut self, id: &str) -> bool {
        let had = self.map.remove(id).is_some();
        if had {
            self.mesh_rev += 1;
            self.state_rev += 1;
        }
        had
    }

    /// How many were there.
    pub fn clear(&mut self) -> usize {
        let n = self.map.len();
        if n > 0 {
            self.map.clear();
            self.mesh_rev += 1;
            self.state_rev += 1;
        }
        n
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Changes that need a mesh built again: a patch added, replaced,
    /// stroked or removed.
    pub fn mesh_rev(&self) -> u64 {
        self.mesh_rev
    }

    /// Every change, `solid` and `reveal` ones too.
    pub fn state_rev(&self) -> u64 {
        self.state_rev
    }

    pub fn get(&self, id: &str) -> Option<&Patch> {
        self.map.get(id)
    }

    /// The patch on lattice cell `at`.
    pub fn at_cell(&self, at: [i32; 2]) -> Option<&Patch> {
        self.map.values().find(|p| p.grid.at == at)
    }

    fn at_point(&self, at: [f64; 2]) -> Option<&Patch> {
        terrain::lattice_candidates(at).find_map(|cell| self.at_cell(cell))
    }

    pub fn iter(&self) -> impl Iterator<Item = &Patch> {
        self.map.values()
    }

    /// The neighbours of the patches of `ids` whose shared edge samples
    /// differ, ordered by id.
    pub fn seams(&self, ids: &[String]) -> Vec<Seam> {
        let mut out: BTreeMap<(String, String), Seam> = BTreeMap::new();
        for id in ids {
            let Some(p) = self.map.get(id) else { continue };
            let [i, j] = p.grid.at;
            for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let Some(q) = self.at_cell([i + di, j + dj]) else { continue };
                let (lo, hi) = if di + dj > 0 { (p, q) } else { (q, p) };
                if out.contains_key(&(lo.id.clone(), hi.id.clone())) {
                    continue;
                }
                let (samples, max) = edge_diff(&lo.grid, &hi.grid, hi.grid.at[0] != lo.grid.at[0]);
                if samples > 0 {
                    out.insert((lo.id.clone(), hi.id.clone()), Seam { a: lo.id.clone(), b: hi.id.clone(), samples, max });
                }
            }
        }
        out.into_values().collect()
    }
}

/// The shared samples of `lo` and its neighbour `hi` (to +x when `east`,
/// else +y) that differ in absolute height, and the largest difference.
fn edge_diff(lo: &Grid, hi: &Grid, east: bool) -> (usize, f64) {
    let abs = |g: &Grid, c: usize, r: usize| i64::from(g.z0) + i64::from(g.heights[r * SAMPLES + c]);
    let (mut n, mut max) = (0, 0i64);
    for k in 0..SAMPLES {
        let d = if east { abs(lo, CELLS, k) - abs(hi, 0, k) } else { abs(lo, k, CELLS) - abs(hi, k, 0) };
        if d != 0 {
            n += 1;
            max = max.max(d.abs());
        }
    }
    (n, max as f64 / f64::from(Z_UNITS))
}

/// The light built ground draws with, as the renderer says it
/// ([`Consumers::set_lights`]; docs/engine/sim-collision/terrain-patches.md,
/// "Draw"): `world.patches` gives a patch's as `light` and
/// `world.instances` an instance's as `lit`. Colours are in the lightmap
/// page's units, as an object's lighting record is (0.5 draws the base map
/// whole).
#[derive(Clone, Debug, PartialEq)]
pub struct Light {
    /// `rebake`: the sky and sun shares of its vertices are baked against
    /// the ground as it stands. `pending`: its first bake has not come
    /// back, and it draws open to the whole sky and sun.
    pub source: &'static str,
    /// Towards the sun (the light that casts) the shares were baked for;
    /// for `pending`, towards the sun it draws with.
    pub sun: [f32; 3],
    /// The sun's colour times power, before the live sun's tint and
    /// strength.
    pub sun_colour: [f32; 3],
    /// The open sky's upper colour.
    pub sky: [f32; 3],
    /// The vertices lit.
    pub vertices: usize,
    /// The mean share of the sky its vertices see, 0 to 1.
    pub sky_seen: f32,
    /// The mean share of the sun its vertices see, 0 to 1.
    pub sun_seen: f32,
    /// How long its last bake took, in milliseconds.
    pub ms: f32,
    /// How many patches and instance groups the change that last relit it
    /// relit.
    pub relit: usize,
    /// Whether it also takes the live sun's maps (Lighting Dynamic): moving
    /// things shadow it.
    pub live: bool,
}

impl Light {
    pub fn json(&self) -> Value {
        json!({
            "source": self.source,
            "sun": self.sun,
            "sun_colour": self.sun_colour,
            "sky": self.sky,
            "vertices": self.vertices,
            "sky_seen": self.sky_seen,
            "sun_seen": self.sun_seen,
            "ms": self.ms,
            "relit": self.relit,
            "live": self.live,
        })
    }
}

/// What reads the set: set by the renderer and the collision world once
/// they do.
#[derive(Debug, Default)]
pub struct Consumers {
    drawn: AtomicBool,
    collides: AtomicBool,
    bodies: AtomicBool,
    lights: Mutex<HashMap<String, Light>>,
}

impl Consumers {
    /// The renderer's: the light each patch it draws is drawn with, by id.
    /// A patch not named has none.
    pub fn set_lights(&self, lights: impl IntoIterator<Item = (String, Light)>) {
        *self.lights.lock().unwrap_or_else(|e| e.into_inner()) = lights.into_iter().collect();
    }

    /// The light patch `id` draws with, when the renderer has said.
    pub fn light(&self, id: &str) -> Option<Light> {
        self.lights.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned()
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

/// The mesh change count, the change count and the patches now, for a
/// reader that does not know the map epoch (the renderer, once a frame):
/// the agent's executor drops the set when the map changes ([`at_epoch`]).
/// Draw again from scratch when the first count moves; the second moves for
/// every change, `solid` and `reveal` ones included.
pub fn latest() -> (u64, u64, Vec<Patch>) {
    let set = lock();
    (set.mesh_rev(), set.state_rev(), set.iter().cloned().collect())
}

/// The map is now epoch `epoch`: the patches of another map go, from the
/// renderer's and the collision world's reads as well.
pub fn at_epoch(epoch: u64) {
    super::region::at_epoch(epoch);
}

pub(super) fn at_epoch_locked(set: &mut Set, epoch: u64) {
    let before = set.state_rev();
    set.at_epoch(epoch);
    if set.state_rev() != before {
        publish_collision(set);
    }
}

/// The grids of the solid patches: what the collision world holds.
pub fn collision_grids(set: &Set) -> Vec<Arc<Grid>> {
    set.iter().filter(|p| p.solid).map(|p| Arc::clone(&p.grid)).collect()
}

/// Hands the solid grids to the collision world: every change of the set
/// ends here, so the query reads what the answers say. The set keeps one
/// patch a lattice cell and at most [`MAX_PATCHES`], which `publish` needs.
pub(super) fn publish_collision(set: &Set) {
    terrain::publish(collision_grids(set));
}

type Aabb = ([f32; 3], [f32; 3]);

/// The boxes of the solid patches, clipped in xy to `within` when given.
pub(super) fn boxes<'a>(patches: impl IntoIterator<Item = &'a Patch>, within: Option<([f64; 2], [f64; 2])>) -> Vec<Aabb> {
    let mut out = Vec::new();
    for p in patches.into_iter().filter(|p| p.solid) {
        let (mut lo, mut hi) = p.grid.bounds();
        if let Some((a, b)) = within {
            for k in 0..2 {
                lo[k] = lo[k].max(a[k] as f32);
                hi[k] = hi[k].min(b[k] as f32);
            }
            if lo[0] > hi[0] || lo[1] > hi[1] {
                continue;
            }
        }
        out.push((lo, hi));
    }
    out
}

fn number(v: &Value, at: &str) -> Result<f64, String> {
    let n = v.as_f64().ok_or_else(|| format!("{at}: not a number"))?;
    if !n.is_finite() || n.abs() > LIMIT {
        return Err(format!("{at}: {n} is not within {LIMIT} world units"));
    }
    Ok(n)
}

fn list<'a>(v: &'a Value, at: &str, max: usize) -> Result<&'a Vec<Value>, String> {
    let a = v.as_array().ok_or_else(|| format!("{at}: a list"))?;
    if a.is_empty() || a.len() > max {
        return Err(format!("{at}: 1 to {max} entries, not {}", a.len()));
    }
    Ok(a)
}

fn pair(v: &Value, at: &str) -> Result<[f64; 2], String> {
    let a = v.as_array().filter(|a| a.len() == 2).ok_or_else(|| format!("{at}: [x, y]"))?;
    Ok([number(&a[0], at)?, number(&a[1], at)?])
}

fn bytes(v: &Value, at: &str, len: usize) -> Result<Vec<u8>, String> {
    let s = v.as_str().ok_or_else(|| format!("{at}: a base64 string"))?;
    let b = decode_base64(s).map_err(|e| format!("{at}: {e}"))?;
    if b.len() != len {
        return Err(format!("{at}: {} bytes, a patch holds {len}", b.len()));
    }
    Ok(b)
}

fn given<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.get(key).filter(|x| !x.is_null())
}

/// One patch of a request, checked.
pub fn parse(v: &Value, at: &str) -> Result<Patch, String> {
    let id = v["id"].as_str().ok_or_else(|| format!("{at}.id: a string"))?;
    if id.is_empty() || id.len() > MAX_ID || !id.chars().all(|c| c.is_ascii_graphic()) {
        return Err(format!("{at}.id: 1 to {MAX_ID} printable ASCII characters"));
    }
    let cell = v["at"].as_array().filter(|a| a.len() == 2).ok_or_else(|| format!("{at}.at: [i, j] lattice cell"))?;
    let mut lattice = [0i32; 2];
    for (k, c) in cell.iter().enumerate() {
        let n = c.as_i64().filter(|n| (-MAX_CELL..=MAX_CELL).contains(n)).ok_or_else(|| format!("{at}.at[{k}]: an integer within {MAX_CELL}"))?;
        lattice[k] = n as i32;
    }
    let z0 = match given(v, "z0") {
        Some(z) => (number(z, &format!("{at}.z0"))? * f64::from(Z_UNITS)).round() as i32,
        None => 0,
    };
    let heights = match (given(v, "heights"), given(v, "flat")) {
        (Some(_), Some(_)) => return Err(format!("{at}: give heights or flat, not both")),
        (None, None) => return Err(format!("{at}.heights: base64 of 4,225 u16, or give flat")),
        (Some(h), None) => {
            let b = bytes(h, &format!("{at}.heights"), SAMPLES * SAMPLES * 2)?;
            b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()
        }
        (None, Some(f)) => {
            let n = (number(f, &format!("{at}.flat"))? * f64::from(Z_UNITS)).round();
            if !(0.0..=MAX_SAMPLE as f64).contains(&n) {
                return Err(format!("{at}.flat: {} is outside 0 to {:.3} world units above z0", f.as_f64().unwrap_or(0.0), MAX_SAMPLE as f64 / f64::from(Z_UNITS)));
            }
            vec![n as u16; SAMPLES * SAMPLES]
        }
    };
    let mut holes = [0u64; CELLS];
    if let Some(h) = given(v, "holes") {
        for (row, c) in holes.iter_mut().zip(bytes(h, &format!("{at}.holes"), HOLE_BYTES)?.chunks_exact(8)) {
            *row = u64::from_le_bytes(c.try_into().unwrap_or([0; 8]));
        }
    }
    let materials = match given(v, "materials") {
        None => vec!["dev".to_owned()],
        Some(m) => {
            let a = list(m, &format!("{at}.materials"), MAX_MATERIALS)?;
            let mut names = Vec::new();
            for (k, n) in a.iter().enumerate() {
                let s = n.as_str().filter(|s| !s.is_empty() && s.len() <= MAX_MATERIAL);
                names.push(s.ok_or_else(|| format!("{at}.materials[{k}]: 1 to {MAX_MATERIAL} characters"))?.to_owned());
            }
            names
        }
    };
    let weights = match given(v, "weights") {
        None => None,
        Some(w) => {
            let b = bytes(w, &format!("{at}.weights"), WEIGHT_BYTES)?;
            if let Some(i) = (0..b.len()).find(|&i| i % 4 >= materials.len() && b[i] != 0) {
                let cell = i / 4;
                return Err(format!(
                    "{at}.weights: cell ({}, {}) weighs material {}, {} named",
                    cell % CELLS,
                    cell / CELLS,
                    i % 4,
                    materials.len()
                ));
            }
            Some(Arc::new(b))
        }
    };
    let solid = match given(v, "solid") {
        None => true,
        Some(s) => s.as_bool().ok_or_else(|| format!("{at}.solid: a bool"))?,
    };
    let reveal = match given(v, "reveal") {
        None => 1.0,
        Some(r) => {
            let n = r.as_f64().filter(|n| (0.0..=1.0).contains(n)).ok_or_else(|| format!("{at}.reveal: a number from 0 to 1"))?;
            n as f32
        }
    };
    if solid && reveal < 1.0 {
        return Err(format!("{at}.reveal: {reveal} under 1 with solid true: set solid false while it is partly revealed"));
    }
    let grid = Grid::new(lattice, z0, heights, holes).map_err(|e| format!("{at}.heights: {e}"))?;
    Ok(Patch { id: id.to_owned(), grid: Arc::new(grid), materials, weights, solid, reveal })
}

/// The `patches` list of a `world.patch.set`, checked.
pub fn parse_batch(o: &serde_json::Map<String, Value>) -> Result<Vec<Patch>, String> {
    let listed = o.get("patches").ok_or("patches: a list of patches")?;
    list(listed, "patches", MAX_PER_CALL)?.iter().enumerate().map(|(i, v)| parse(v, &format!("patches[{i}]"))).collect()
}

/// A list of ids.
fn parse_ids(o: &serde_json::Map<String, Value>) -> Result<Vec<String>, String> {
    let a = o.get("ids").and_then(Value::as_array).ok_or("ids: a list of patch ids")?;
    a.iter().enumerate().map(|(i, v)| v.as_str().map(str::to_owned).ok_or_else(|| format!("ids[{i}]: a string"))).collect()
}

/// `world.patch.state`'s params.
pub fn parse_state(o: &serde_json::Map<String, Value>) -> Result<(Vec<String>, Option<bool>, Option<f32>), String> {
    let ids = parse_ids(o)?;
    let solid = match o.get("solid").filter(|v| !v.is_null()) {
        None => None,
        Some(s) => Some(s.as_bool().ok_or("solid: a bool")?),
    };
    let reveal = match o.get("reveal").filter(|v| !v.is_null()) {
        None => None,
        Some(r) => Some(r.as_f64().filter(|n| (0.0..=1.0).contains(n)).ok_or("reveal: a number from 0 to 1")? as f32),
    };
    if solid.is_none() && reveal.is_none() {
        return Err("solid or reveal: give at least one".into());
    }
    Ok((ids, solid, reveal))
}

/// What a stroke does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tool {
    /// Adds `amount` world units, weighted by distance.
    Raise(f64),
    /// Moves toward world z, weighted by distance.
    Flatten(f64),
    /// Sets (`false`) or clears (`true`) the holes of cells whose centre is inside.
    Hole(bool),
}

/// One stroke.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    pub tool: Tool,
    pub at: [f64; 2],
    pub radius: f64,
}

/// `world.patch.stroke`'s params, checked.
pub fn parse_stroke(o: &serde_json::Map<String, Value>) -> Result<Stroke, String> {
    let at = pair(o.get("at").ok_or("at: [x, y]")?, "at")?;
    let radius = o.get("radius").and_then(Value::as_f64).filter(|r| *r > 0.0 && *r <= MAX_RADIUS);
    let radius = radius.ok_or_else(|| format!("radius: a number above 0 and up to {MAX_RADIUS} world units"))?;
    let tool = match o.get("tool").and_then(Value::as_str) {
        Some("raise") => Tool::Raise(number(o.get("amount").ok_or("amount: world units, signed, for raise")?, "amount")?),
        Some("flatten") => Tool::Flatten(number(o.get("z").ok_or("z: world units, for flatten")?, "z")?),
        Some("hole") => Tool::Hole(match o.get("open").filter(|v| !v.is_null()) {
            None => false,
            Some(b) => b.as_bool().ok_or("open: a bool")?,
        }),
        _ => return Err("tool: raise, flatten or hole".into()),
    };
    Ok(Stroke { tool, at, radius })
}

/// What a stroke changes, not yet applied.
#[derive(Debug)]
pub struct Outcome {
    /// The patches that change, with their new grids.
    pub grids: Vec<(String, Arc<Grid>)>,
    /// Samples written (cells, for a hole).
    pub samples: usize,
    /// The lowest and highest sample written, world units (none for a hole).
    pub range: Option<(f64, f64)>,
}

impl Set {
    /// The stroke's effect on every patch it touches, or why it is refused
    /// (a sample out of `0..=65,535` above its `z0`, naming the patch). Reads
    /// only: [`Set::rewrite`] applies it. The weight of a sample comes from
    /// its world position, so a shared edge is the same on both sides.
    pub fn stroke(&self, s: &Stroke) -> Result<Outcome, String> {
        let side = f64::from(SIZE);
        let cell = f64::from(terrain::CELL);
        let (i0, i1) = (((s.at[0] - s.radius) / side).floor() as i64, ((s.at[0] + s.radius) / side).floor() as i64);
        let (j0, j1) = (((s.at[1] - s.radius) / side).floor() as i64, ((s.at[1] + s.radius) / side).floor() as i64);
        let weight = |x: f64, y: f64| {
            let d = (x - s.at[0]).hypot(y - s.at[1]);
            (d < s.radius).then(|| (1.0 + (std::f64::consts::PI * d / s.radius).cos()) / 2.0)
        };
        let mut out = Outcome { grids: Vec::new(), samples: 0, range: None };
        for j in j0..=j1 {
            for i in i0..=i1 {
                let Some(p) = i32::try_from(i).ok().zip(i32::try_from(j).ok()).and_then(|(i, j)| self.at_cell([i, j])) else { continue };
                let g = &*p.grid;
                let (ox, oy) = (side * i as f64, side * j as f64);
                let mut heights = g.heights.clone();
                let mut holes = g.holes;
                let mut written = 0;
                match s.tool {
                    Tool::Raise(_) | Tool::Flatten(_) => {
                        for r in 0..SAMPLES {
                            for c in 0..SAMPLES {
                                let Some(w) = weight(ox + cell * c as f64, oy + cell * r as f64) else { continue };
                                let now = i64::from(g.z0) + i64::from(heights[r * SAMPLES + c]);
                                let delta = match s.tool {
                                    Tool::Raise(amount) => (amount * w * f64::from(Z_UNITS)).round(),
                                    Tool::Flatten(z) => ((z * f64::from(Z_UNITS) - now as f64) * w).round(),
                                    Tool::Hole(_) => 0.0,
                                } as i64;
                                if delta == 0 {
                                    continue;
                                }
                                let h = now + delta - i64::from(g.z0);
                                if !(0..=MAX_SAMPLE).contains(&h) {
                                    return Err(format!(
                                        "patch {:?}: sample ({c}, {r}) would be {h}, outside 0 to {MAX_SAMPLE} above z0: raise or lower z0 with a set",
                                        p.id
                                    ));
                                }
                                heights[r * SAMPLES + c] = h as u16;
                                written += 1;
                                let z = (now + delta) as f64 / f64::from(Z_UNITS);
                                out.range = Some(out.range.map_or((z, z), |(lo, hi)| (lo.min(z), hi.max(z))));
                            }
                        }
                    }
                    Tool::Hole(open) => {
                        for r in 0..CELLS {
                            for c in 0..CELLS {
                                if weight(ox + cell * (c as f64 + 0.5), oy + cell * (r as f64 + 0.5)).is_none() {
                                    continue;
                                }
                                let bit = 1u64 << c;
                                let was = holes[r] & bit != 0;
                                if was == !open {
                                    continue;
                                }
                                holes[r] = if open { holes[r] & !bit } else { holes[r] | bit };
                                written += 1;
                            }
                        }
                    }
                }
                if written > 0 {
                    let grid = Grid::new(g.at, g.z0, heights, holes).map_err(|e| format!("patch {:?}: {e}", p.id))?;
                    out.grids.push((p.id.clone(), Arc::new(grid)));
                    out.samples += written;
                }
            }
        }
        Ok(out)
    }
}

fn json_of(p: &Patch) -> Value {
    let (lo, hi) = p.grid.bounds();
    let slot = terrain::current().and_then(|s| s.slot_at(p.grid.at));
    json!({
        "id": p.id,
        "at": p.grid.at,
        "z0": f64::from(p.grid.z0) / f64::from(Z_UNITS),
        "min": lo[2],
        "max": hi[2],
        "holes": p.grid.holes.iter().map(|r| r.count_ones() as usize).sum::<usize>(),
        "solid": p.solid,
        "reveal": p.reveal,
        "materials": p.materials,
        "slot": slot,
        "light": light_json(consumers().light(&p.id).as_ref()),
    })
}

/// A patch's `light`: null until the renderer has drawn the patch.
fn light_json(light: Option<&Light>) -> Value {
    light.map_or(Value::Null, Light::json)
}

fn flags() -> Value {
    // The collision world says it reads the set when its query is installed.
    consumers().set_collides(terrain::registered());
    // The level's collection says it answers live keys when it registers.
    consumers().set_bodies(sim_collision::live_faces::bodies());
    json!({"drawn": consumers().drawn(), "collides": consumers().collides(), "bodies": consumers().bodies()})
}

fn reply(fields: Value) -> Value {
    let mut r = flags();
    if let (Some(o), Some(f)) = (r.as_object_mut(), fields.as_object()) {
        o.extend(f.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    r
}

pub(super) fn add_methods<S>(agent: &Agent, guest: &WithGuest, session: &Arc<S>)
where
    S: Fn(&Guest, &crate::GameCtx<'_>) -> SessionView + Send + Sync + 'static,
{
    let waker: Waker = agent.instance_waker();
    let wake = |w: &Waker, b: Vec<Aabb>| super::instances::wake_near(w, b);

    let (g, probe, w) = (Arc::clone(guest), Arc::clone(session), Arc::clone(&waker));
    agent.add_game_method(method::WORLD_PATCH_SET, Access::Act, move |p, ctx| {
        let o = object(&p)?;
        let parsed = parse_batch(o).map_err(invalid)?;
        with(&g, |g| permit(probe(g, ctx), &p, ctx.epoch))?;
        let mut set = lock();
        at_epoch_locked(&mut set, ctx.map_epoch);
        let ids: Vec<String> = parsed.iter().map(|p| p.id.clone()).collect();
        let mut moved = boxes(ids.iter().filter_map(|id| set.get(id)), None);
        set.put_all(parsed).map_err(invalid)?;
        publish_collision(&set);
        moved.extend(boxes(ids.iter().filter_map(|id| set.get(id)), None));
        wake(&w, moved);
        let seams: Vec<Value> = set.seams(&ids).into_iter().map(|s| json!({"a": s.a, "b": s.b, "samples": s.samples, "max": s.max})).collect();
        Ok(reply(json!({"set": ids.len(), "live": set.len(), "seams": seams})))
    });

    let (g, probe, w) = (Arc::clone(guest), Arc::clone(session), Arc::clone(&waker));
    agent.add_game_method(method::WORLD_PATCH_STROKE, Access::Act, move |p, ctx| {
        let stroke = parse_stroke(object(&p)?).map_err(invalid)?;
        with(&g, |g| permit(probe(g, ctx), &p, ctx.epoch))?;
        let mut set = lock();
        at_epoch_locked(&mut set, ctx.map_epoch);
        let outcome = set.stroke(&stroke).map_err(invalid)?;
        let square = ([stroke.at[0] - stroke.radius, stroke.at[1] - stroke.radius], [stroke.at[0] + stroke.radius, stroke.at[1] + stroke.radius]);
        let ids: Vec<String> = outcome.grids.iter().map(|(id, _)| id.clone()).collect();
        let mut moved = boxes(ids.iter().filter_map(|id| set.get(id)), Some(square));
        set.rewrite(outcome.grids);
        publish_collision(&set);
        moved.extend(boxes(ids.iter().filter_map(|id| set.get(id)), Some(square)));
        wake(&w, moved);
        let (min, max) = outcome.range.map_or((Value::Null, Value::Null), |(a, b)| (json!(a), json!(b)));
        Ok(reply(json!({"patches": ids, "samples": outcome.samples, "min": min, "max": max})))
    });

    let (g, probe, w) = (Arc::clone(guest), Arc::clone(session), Arc::clone(&waker));
    agent.add_game_method(method::WORLD_PATCH_STATE, Access::Act, move |p, ctx| {
        let (ids, solid, reveal) = parse_state(object(&p)?).map_err(invalid)?;
        with(&g, |g| permit(probe(g, ctx), &p, ctx.epoch))?;
        let mut set = lock();
        at_epoch_locked(&mut set, ctx.map_epoch);
        let mut moved = boxes(ids.iter().filter_map(|id| set.get(id)), None);
        let changed = set.set_state(&ids, solid, reveal).map_err(invalid)?;
        publish_collision(&set);
        if changed > 0 {
            moved.extend(boxes(ids.iter().filter_map(|id| set.get(id)), None));
            wake(&w, moved);
        }
        Ok(reply(json!({"changed": changed, "live": set.len()})))
    });

    let (g, probe, w) = (Arc::clone(guest), Arc::clone(session), Arc::clone(&waker));
    agent.add_game_method(method::WORLD_PATCH_REMOVE, Access::Act, move |p, ctx| {
        let ids = parse_ids(object(&p)?).map_err(invalid)?;
        with(&g, |g| permit(probe(g, ctx), &p, ctx.epoch))?;
        let mut set = lock();
        at_epoch_locked(&mut set, ctx.map_epoch);
        let moved = boxes(ids.iter().filter_map(|id| set.get(id)), None);
        let removed = ids.iter().filter(|id| set.remove(id)).count();
        publish_collision(&set);
        wake(&w, moved);
        Ok(reply(json!({"removed": removed, "live": set.len()})))
    });

    let (g, probe) = (Arc::clone(guest), Arc::clone(session));
    let w = waker;
    agent.add_game_method(method::WORLD_PATCH_CLEAR, Access::Act, move |p, ctx| {
        with(&g, |g| permit(probe(g, ctx), &p, ctx.epoch))?;
        let mut set = lock();
        at_epoch_locked(&mut set, ctx.map_epoch);
        let moved = boxes(set.iter(), None);
        let cleared = set.clear();
        publish_collision(&set);
        wake(&w, moved);
        Ok(reply(json!({"cleared": cleared, "live": 0})))
    });

    agent.add_game_method(method::WORLD_PATCHES, Access::Read, move |p, ctx| {
        let o = object(&p)?;
        let id = match o.get("id").filter(|v| !v.is_null()) {
            None => None,
            Some(v) => Some(v.as_str().ok_or_else(|| invalid("id: a string"))?),
        };
        let data = o.get("data").and_then(Value::as_bool).unwrap_or(false);
        if data && id.is_none() {
            return Err(invalid("data: needs an id"));
        }
        let mut set = lock();
        at_epoch_locked(&mut set, ctx.map_epoch);
        let mut out = reply(json!({"rev": set.state_rev()}));
        let b = sim_collision::live_faces::stats();
        out["body"] = json!({
            "faces": b.faces,
            "queries": b.queries,
            "keys": b.keys,
            "children": b.children,
            "stale": b.stale,
            "dropped": b.dropped,
            "declined": b.declined,
            "patch_keys": b.patch_keys,
            "clipped": b.clipped,
        });
        match id {
            None => out["patches"] = json!(set.iter().map(json_of).collect::<Vec<_>>()),
            Some(id) => {
                let p = set.get(id).ok_or_else(|| invalid(format!("id: no patch {id:?}")))?;
                let mut one = json_of(p);
                if data {
                    let h: Vec<u8> = p.grid.heights.iter().flat_map(|h| h.to_le_bytes()).collect();
                    let holes: Vec<u8> = p.grid.holes.iter().flat_map(|r| r.to_le_bytes()).collect();
                    one["heights"] = json!(encode_base64(&h));
                    one["holes"] = json!(encode_base64(&holes));
                    one["weights"] = p.weights.as_ref().map_or(Value::Null, |w| json!(encode_base64(w)));
                }
                out["patches"] = json!([one]);
            }
        }
        Ok(out)
    });

    agent.add_game_method(method::WORLD_PATCH_AT, Access::Read, move |p, ctx| {
        let at = pair(object(&p)?.get("at").ok_or_else(|| invalid("at: [x, y]"))?, "at").map_err(invalid)?;
        let mut set = lock();
        at_epoch_locked(&mut set, ctx.map_epoch);
        let Some(p) = set.at_point(at) else {
            return Ok(json!({"id": null}));
        };
        let one = terrain::Set::new().with(&[Arc::clone(&p.grid)]);
        let Some(hit) = terrain::height(&one, at[0] as f32, at[1] as f32) else { return Ok(json!({"id": null})) };
        Ok(json!({"id": p.id, "cell": hit.cell, "z": hit.z, "normal": hit.normal, "hole": hit.hole, "solid": p.solid}))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(id: &str, at: [i32; 2], z: f64) -> Value {
        json!({"id": id, "at": at, "flat": z})
    }

    fn put(set: &mut Set, id: &str, at: [i32; 2], z: f64) {
        set.put_all(vec![parse(&flat(id, at, z), "p").unwrap()]).unwrap();
    }

    fn b64(n: usize) -> String {
        encode_base64(&vec![0u8; n])
    }

    fn call(tool: &str, at: [f64; 2], radius: f64, extra: Value) -> Value {
        let mut v = json!({"tool": tool, "at": at, "radius": radius});
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        v
    }

    fn stroke(v: Value) -> Result<Stroke, String> {
        parse_stroke(v.as_object().unwrap())
    }

    fn apply(set: &mut Set, s: Stroke) -> Outcome {
        let out = set.stroke(&s).unwrap();
        set.rewrite(out.grids.clone());
        out
    }

    #[test]
    fn a_request_is_checked_and_named_by_where_it_fails() {
        let p = parse(&flat("hill", [2, -4], 1.0), "patches[0]").unwrap();
        assert_eq!((p.id.as_str(), p.grid.at, p.grid.z0), ("hill", [2, -4], 0));
        assert_eq!((p.materials.clone(), p.solid, p.reveal), (vec!["dev".to_owned()], true, 1.0));
        assert_eq!((p.grid.min, p.grid.max, p.weight(3, 3, 0), p.weight(3, 3, 1)), (512, 512, 255, 0));

        let mut bad = flat("a", [0, 0], 0.0);
        bad["heights"] = json!(b64(10));
        assert!(parse(&bad, "patches[1]").unwrap_err().contains("patches[1]: give heights or flat, not both"));
        bad.as_object_mut().unwrap().remove("flat");
        let e = parse(&bad, "patches[2]").unwrap_err();
        assert!(e.starts_with("patches[2].heights") && e.contains("10 bytes") && e.contains("8450"), "{e}");
        assert!(parse(&json!({"id": "a", "at": [0, 0]}), "p").unwrap_err().starts_with("p.heights"));
        bad["heights"] = json!("not base64!");
        assert!(parse(&bad, "p").unwrap_err().contains("p.heights"));

        let mut bad = flat("a", [0, 0], 0.0);
        bad["reveal"] = json!(0.5);
        assert!(parse(&bad, "p").unwrap_err().starts_with("p.reveal"), "reveal under 1 with solid");
        bad["solid"] = json!(false);
        assert_eq!(parse(&bad, "p").unwrap().reveal, 0.5);
        bad["reveal"] = json!(1.5);
        assert!(parse(&bad, "p").unwrap_err().starts_with("p.reveal"));

        for (key, value, field) in [
            ("holes", json!(b64(511)), "p.holes"),
            ("holes", json!(7), "p.holes"),
            ("weights", json!(b64(16383)), "p.weights"),
            ("materials", json!([]), "p.materials"),
            ("materials", json!(["a", "b", "c", "d", "e"]), "p.materials"),
            ("materials", json!(["a", ""]), "p.materials[1]"),
            ("materials", json!(["x".repeat(129)]), "p.materials[0]"),
            ("solid", json!("yes"), "p.solid"),
            ("z0", json!("high"), "p.z0"),
            ("z0", json!(1.0e9), "p.z0"),
            ("at", json!([3126, 0]), "p.at[0]"),
            ("at", json!([0, -3126]), "p.at[1]"),
            ("at", json!([0.5, 0]), "p.at[0]"),
            ("at", json!([0]), "p.at"),
            ("id", json!(""), "p.id"),
            ("id", json!("a".repeat(65)), "p.id"),
            ("id", json!("a b"), "p.id"),
            ("flat", json!(128.0), "p.flat"),
            ("flat", json!(-0.5), "p.flat"),
        ] {
            let mut bad = flat("a", [0, 0], 0.0);
            bad[key] = value;
            let e = parse(&bad, "p").unwrap_err();
            assert!(e.starts_with(field), "{key}: {e}");
        }
        assert!(parse(&json!({"id": "a", "at": [3125, -3125], "flat": 127.998}), "p").is_ok(), "the limits themselves are fine");
    }

    #[test]
    fn holes_weights_and_z0_decode_as_the_wire_says() {
        let mut holes = vec![0u8; 512];
        holes[8 * 2 + 1] = 0b0000_0100; // row 2, column 8 + 2
        let mut weights = vec![0u8; 16384];
        weights[(3 * 64 + 5) * 4 + 1] = 200;
        weights[(3 * 64 + 5) * 4] = 100;
        weights[(3 * 64 + 6) * 4 + 2] = 50;
        weights[(3 * 64 + 7) * 4] = 9;
        weights[(3 * 64 + 7) * 4 + 3] = 9;
        let v = json!({
            "id": "a", "at": [0, 0], "flat": 0, "z0": 1.5,
            "holes": encode_base64(&holes), "materials": ["a", "b", "c", "d"], "weights": encode_base64(&weights),
        });
        let p = parse(&v, "p").unwrap();
        assert_eq!(p.grid.z0, 768);
        assert!(p.grid.hole(10, 2) && !p.grid.hole(10, 3) && !p.grid.hole(9, 2));
        assert_eq!(p.grid.holes.iter().map(|r| r.count_ones()).sum::<u32>(), 1);
        assert_eq!((p.cell_material(5, 3), p.cell_material(6, 3)), (1, 2), "the top weight");
        assert_eq!(p.cell_material(7, 3), 0, "a tie takes the lowest");
        assert_eq!(p.cell_material(0, 0), 0, "no weight is material 0");

        let mut onto_unnamed = v.clone();
        onto_unnamed["materials"] = json!(["a", "b"]);
        let e = parse(&onto_unnamed, "p").unwrap_err();
        assert!(e.starts_with("p.weights") && e.contains("(6, 3)") && e.contains("2 named"), "{e}");

        let heights: Vec<u8> = (0..4225u32).flat_map(|i| (i as u16).to_le_bytes()).collect();
        let p = parse(&json!({"id": "a", "at": [0, 0], "heights": encode_base64(&heights)}), "p").unwrap();
        assert_eq!((p.grid.heights[0], p.grid.heights[65], p.grid.heights[4224]), (0, 65, 4224));
    }

    #[test]
    fn a_batch_is_a_list_of_one_to_sixteen() {
        let batch = |n: usize| {
            let v = json!({"patches": (0..n).map(|i| flat(&format!("p{i}"), [i as i32, 0], 0.0)).collect::<Vec<_>>()});
            parse_batch(v.as_object().unwrap())
        };
        assert_eq!(batch(1).unwrap().len(), 1);
        assert_eq!(batch(16).unwrap().len(), 16);
        assert!(batch(17).unwrap_err().starts_with("patches: 1 to 16 entries, not 17"));
        assert!(batch(0).unwrap_err().starts_with("patches: 1 to 16"));
        assert!(parse_batch(json!({}).as_object().unwrap()).unwrap_err().starts_with("patches"));
        assert!(parse_batch(json!({"patches": "x"}).as_object().unwrap()).unwrap_err().starts_with("patches: a list"));
        let v = json!({"patches": [flat("a", [0, 0], 0.0), {"id": "b", "at": [1, 0]}]});
        assert!(parse_batch(v.as_object().unwrap()).unwrap_err().starts_with("patches[1].heights"));
    }

    #[test]
    fn the_set_puts_replaces_removes_and_clears_and_has_a_ceiling() {
        let mut set = Set::default();
        put(&mut set, "a", [0, 0], 1.0);
        let (mesh, state) = (set.mesh_rev(), set.state_rev());
        put(&mut set, "a", [0, 0], 2.0);
        assert_eq!(set.len(), 1, "the same id replaces");
        assert!(set.mesh_rev() > mesh && set.state_rev() > state);
        assert_eq!(set.get("a").unwrap().grid.max, 1024);

        // Another id on a held cell, or two ids on one cell, is refused and nothing changes.
        let (mesh, grid) = (set.mesh_rev(), Arc::clone(&set.get("a").unwrap().grid));
        let e = set.put_all(vec![parse(&flat("b", [0, 0], 0.0), "p").unwrap()]).unwrap_err();
        assert!(e.starts_with("patches[0].at") && e.contains("\"a\""), "{e}");
        let two = vec![parse(&flat("b", [5, 5], 0.0), "p").unwrap(), parse(&flat("c", [5, 5], 0.0), "p").unwrap()];
        assert!(set.put_all(two).unwrap_err().starts_with("patches[1].at"));
        let twice = vec![parse(&flat("b", [5, 5], 0.0), "p").unwrap(), parse(&flat("b", [6, 5], 0.0), "p").unwrap()];
        assert!(set.put_all(twice).unwrap_err().starts_with("patches[1].id"));
        assert_eq!((set.len(), set.mesh_rev()), (1, mesh));
        assert!(Arc::ptr_eq(&grid, &set.get("a").unwrap().grid));

        // A call may move an id off a cell and another onto it.
        let swap = vec![parse(&flat("a", [1, 0], 0.0), "p").unwrap(), parse(&flat("b", [0, 0], 0.0), "p").unwrap()];
        set.put_all(swap).unwrap();
        assert_eq!((set.get("a").unwrap().grid.at, set.get("b").unwrap().grid.at), ([1, 0], [0, 0]));
        assert_eq!(set.at_cell([0, 0]).map(|p| p.id.as_str()), Some("b"));

        let rev = set.state_rev();
        assert!(!set.remove("zzz"));
        assert_eq!(set.state_rev(), rev, "removing what is not there changes nothing");
        assert!(set.remove("a") && set.remove("b") && set.is_empty());
        for n in 0..MAX_PATCHES {
            put(&mut set, &format!("p{n}"), [(n % 16) as i32, (n / 16) as i32], 0.0);
        }
        assert_eq!(set.len(), MAX_PATCHES);
        let e = set.put_all(vec![parse(&flat("one-too-many", [40, 40], 0.0), "p").unwrap()]).unwrap_err();
        assert!(e.starts_with("patches:") && e.contains("257"), "{e}");
        put(&mut set, "p0", [0, 0], 3.0); // a replace at the ceiling is fine
        assert_eq!(set.len(), MAX_PATCHES);
        assert_eq!(set.clear(), MAX_PATCHES);
        assert!(set.is_empty());
        assert_eq!(set.clear(), 0);
    }

    #[test]
    fn a_new_map_drops_the_patches_of_the_old() {
        let mut set = Set::default();
        set.at_epoch(1);
        put(&mut set, "a", [0, 0], 0.0);
        set.at_epoch(1);
        assert_eq!(set.len(), 1);
        let mesh = set.mesh_rev();
        set.at_epoch(2);
        assert!(set.is_empty() && set.mesh_rev() > mesh);
    }

    #[test]
    fn the_two_counters_say_what_changed() {
        let mut set = Set::default();
        put(&mut set, "a", [0, 0], 0.0);
        let (mesh, state) = (set.mesh_rev(), set.state_rev());
        assert_eq!(set.set_state(&["a".into()], Some(false), Some(0.5)), Ok(1));
        assert_eq!(set.mesh_rev(), mesh, "solid and reveal build no mesh");
        assert!(set.state_rev() > state);
        let state = set.state_rev();
        assert_eq!(set.set_state(&["a".into()], Some(false), Some(0.5)), Ok(0));
        assert_eq!(set.state_rev(), state, "no change, no count");
        apply(&mut set, stroke(call("raise", [16.0, 16.0], 2.0, json!({"amount": 1}))).unwrap());
        assert!(set.mesh_rev() > mesh);
    }

    #[test]
    fn raise_across_a_seam_leaves_both_edges_equal() {
        let mut set = Set::default();
        put(&mut set, "west", [0, 0], 1.0);
        put(&mut set, "east", [1, 0], 1.0);
        let out = apply(&mut set, stroke(call("raise", [32.0, 16.0], 10.0, json!({"amount": 3}))).unwrap());
        assert_eq!(out.grids.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["west", "east"]);
        let (west, east) = (&set.get("west").unwrap().grid, &set.get("east").unwrap().grid);
        for r in 0..SAMPLES {
            assert_eq!(west.heights[r * SAMPLES + 64], east.heights[r * SAMPLES], "row {r}");
        }
        assert_eq!(west.heights[32 * SAMPLES + 64], 512 + 3 * 512, "the centre takes the full amount");
        assert!(west.heights[32 * SAMPLES + 50] > 512 && west.heights[32 * SAMPLES + 50] < 2048);
        assert_eq!(west.heights[32 * SAMPLES + 40], 512, "outside the radius nothing moves");
        assert!(set.seams(&["west".into(), "east".into()]).is_empty());
        let (lo, hi) = out.range.unwrap();
        assert!((hi - 4.0).abs() < 1e-9 && lo > 1.0, "{lo} {hi}");
        assert!(out.samples > 2 * 20);
    }

    #[test]
    fn a_stroke_on_patches_with_other_z0_keeps_the_shared_edge_equal() {
        let mut set = Set::default();
        for (id, at) in [("a", 0), ("b", 1)] {
            let v = json!({"id": id, "at": [at, 0], "z0": 2.0, "flat": 0});
            set.put_all(vec![parse(&v, "p").unwrap()]).unwrap();
        }
        apply(&mut set, stroke(call("flatten", [32.0, 16.0], 6.0, json!({"z": 3.0}))).unwrap());
        assert!(set.seams(&["a".into(), "b".into()]).is_empty());
        assert_eq!(set.get("a").unwrap().grid.heights[32 * SAMPLES + 64], 512, "z0 2 + 512 units is 3 wu");
    }

    #[test]
    fn a_mismatched_pair_is_listed() {
        let mut set = Set::default();
        put(&mut set, "a", [0, 0], 1.0);
        put(&mut set, "b", [1, 0], 1.5);
        put(&mut set, "c", [0, 1], 1.0);
        put(&mut set, "d", [1, 1], 1.0);
        assert_eq!(set.seams(&["a".into()]), vec![Seam { a: "a".into(), b: "b".into(), samples: 65, max: 0.5 }]);
        let from_b = set.seams(&["b".into()]);
        assert_eq!(from_b.len(), 2, "b has two bad neighbours");
        assert_eq!((from_b[0].a.as_str(), from_b[0].b.as_str()), ("a", "b"), "a pair has one order, whichever is asked");
        let all: Vec<String> = ["a", "b", "c", "d"].map(String::from).to_vec();
        let pairs: Vec<(String, String)> = set.seams(&all).into_iter().map(|s| (s.a, s.b)).collect();
        assert_eq!(pairs, [("a".into(), "b".into()), ("b".into(), "d".into())], "c and d match a, not b; a and d share a corner only");
        assert!(set.seams(&["c".into()]).is_empty());
    }

    #[test]
    fn hole_sets_the_cells_whose_centre_is_inside() {
        let mut set = Set::default();
        put(&mut set, "a", [0, 0], 0.0);
        let out = apply(&mut set, stroke(call("hole", [0.25, 0.25], 0.3, json!({}))).unwrap());
        assert_eq!((out.samples, out.range), (1, None));
        let g = set.get("a").unwrap().grid.clone();
        assert!(g.hole(0, 0) && !g.hole(1, 0) && !g.hole(0, 1));
        let out = set.stroke(&stroke(call("hole", [0.5, 0.5], 0.3, json!({}))).unwrap()).unwrap();
        assert!(out.grids.is_empty() && out.samples == 0, "a corner within reach and no centre does nothing");
        apply(&mut set, stroke(call("hole", [0.25, 0.25], 0.3, json!({"open": true}))).unwrap());
        assert!(!set.get("a").unwrap().grid.hole(0, 0));
        let out = set.stroke(&stroke(call("hole", [0.25, 0.25], 0.3, json!({"open": true}))).unwrap()).unwrap();
        assert_eq!(out.samples, 0, "opening what is open changes nothing");
    }

    #[test]
    fn a_stroke_past_the_u16_range_is_refused_and_changes_nothing() {
        let mut set = Set::default();
        put(&mut set, "a", [0, 0], 0.0);
        put(&mut set, "b", [1, 0], 100.0);
        let before: Vec<_> = ["a", "b"].iter().map(|id| Arc::clone(&set.get(id).unwrap().grid)).collect();
        let (mesh, state) = (set.mesh_rev(), set.state_rev());
        // The first patch sits at 0: a drop goes under; the second takes a rise past 127.998.
        let e = set.stroke(&stroke(call("raise", [16.0, 16.0], 5.0, json!({"amount": -1}))).unwrap()).unwrap_err();
        assert!(e.starts_with("patch \"a\"") && e.contains("raise or lower z0"), "{e}");
        let e = set.stroke(&stroke(call("raise", [48.0, 16.0], 5.0, json!({"amount": 100}))).unwrap()).unwrap_err();
        assert!(e.starts_with("patch \"b\""), "{e}");
        let e = set.stroke(&stroke(call("raise", [32.0, 16.0], 8.0, json!({"amount": -1}))).unwrap()).unwrap_err();
        assert!(e.contains("\"a\""), "a stroke over two patches is refused whole: {e}");
        assert_eq!((set.mesh_rev(), set.state_rev()), (mesh, state));
        for (id, g) in ["a", "b"].iter().zip(&before) {
            assert!(Arc::ptr_eq(g, &set.get(id).unwrap().grid), "{id}");
        }
    }

    #[test]
    fn a_stroke_over_no_patch_does_nothing() {
        let mut set = Set::default();
        put(&mut set, "a", [0, 0], 1.0);
        let out = set.stroke(&stroke(call("raise", [500.0, 500.0], 10.0, json!({"amount": 1}))).unwrap()).unwrap();
        assert!(out.grids.is_empty() && out.samples == 0 && out.range.is_none());
        let out = set.stroke(&stroke(call("flatten", [16.0, 16.0], 3.0, json!({"z": 1.0}))).unwrap()).unwrap();
        assert!(out.grids.is_empty(), "flattening what is already at z changes nothing");
    }

    #[test]
    fn patch_at_keeps_the_shared_edge_when_the_positive_side_retires() {
        let mut set = Set::default();
        put(&mut set, "west", [-1, 0], 1.);
        put(&mut set, "east", [0, 0], 1.);
        assert_eq!(set.at_point([0., 8.]).unwrap().id, "east");
        assert!(set.remove("east"));
        let patch = set.at_point([0., 8.]).unwrap();
        assert_eq!(patch.id, "west");
        let one = terrain::Set::new().with(std::slice::from_ref(&patch.grid));
        assert_eq!(terrain::height(&one, 0., 8.).unwrap().cell, [63, 16]);
        assert!(set.at_point([0.01, 8.]).is_none());
    }

    #[test]
    fn only_solid_patches_are_published_and_state_unpublishes() {
        let mut set = Set::default();
        put(&mut set, "solid", [0, 0], 1.0);
        let mut ghost = parse(&flat("ghost", [1, 0], 1.0), "p").unwrap();
        ghost.solid = false;
        ghost.reveal = 0.0;
        set.put_all(vec![ghost]).unwrap();
        let grids = collision_grids(&set);
        assert_eq!(grids.len(), 1);
        let published = terrain::Set::new().with(&grids);
        assert_eq!(published.len(), 1);
        assert!(terrain::height(&published, 16.0, 16.0).is_some());
        assert!(terrain::height(&published, 48.0, 16.0).is_none(), "a patch that is not solid draws only");

        assert_eq!(set.set_state(&["solid".into()], Some(false), None), Ok(1));
        assert!(collision_grids(&set).is_empty(), "state {{solid: false}} unpublishes");
        assert_eq!(set.set_state(&["ghost".into(), "nobody".into()], Some(true), Some(1.0)), Ok(1), "an unknown id is skipped");
        assert_eq!(collision_grids(&set).len(), 1);
    }

    #[test]
    fn state_refuses_solid_under_full_reveal_and_changes_nothing() {
        let mut set = Set::default();
        put(&mut set, "a", [0, 0], 0.0);
        put(&mut set, "b", [1, 0], 0.0);
        let state = set.state_rev();
        let e = set.set_state(&["a".into(), "b".into()], None, Some(0.25)).unwrap_err();
        assert!(e.starts_with("a:") && e.contains("solid"), "{e}");
        assert!(set.get("a").unwrap().reveal == 1.0 && set.get("b").unwrap().reveal == 1.0);
        assert_eq!(set.state_rev(), state);
        assert_eq!(set.set_state(&["a".into(), "b".into()], Some(false), Some(0.25)), Ok(2));
        let e = set.set_state(&["b".into()], Some(true), None).unwrap_err();
        assert!(e.starts_with("b:"), "turning solid on while partly revealed: {e}");
    }

    #[test]
    fn the_global_collision_world_follows_the_set() {
        // The one test that owns the global patch set.
        let mut set = Set::default();
        put(&mut set, "a", [0, 0], 1.0);
        publish_collision(&set);
        let now = terrain::current().expect("a solid patch is published");
        assert_eq!(now.len(), 1);
        let hit = terrain::segment(&now, [5.0, 5.0, 5.0], [0.0, 0.0, -10.0], 1.0).expect("a ray down hits it");
        assert!((hit.fraction - 0.4).abs() < 1e-5);
        assert_eq!(flags()["collides"], json!(terrain::registered()));
        terrain::register();
        assert_eq!(flags()["collides"], json!(true));
        assert_eq!(json_of(set.get("a").unwrap())["slot"], json!(0));
        set.set_state(&["a".into()], Some(false), None).unwrap();
        publish_collision(&set);
        assert!(terrain::current().is_none());
        assert_eq!(json_of(set.get("a").unwrap())["slot"], Value::Null, "not solid, no slot");
        consumers().set_drawn(true);
        assert_eq!(flags()["drawn"], json!(true));
        consumers().set_drawn(false);
    }

    #[test]
    fn a_patch_reports_the_light_the_renderer_says_it_draws_with() {
        // Its own ids: the consumers are the process's.
        let mut set = Set::default();
        put(&mut set, "light:a", [40, 40], 0.0);
        put(&mut set, "light:b", [41, 40], 0.0);
        let light = Light {
            source: "rebake",
            sun: [0.0, 0.5, 0.75],
            sun_colour: [0.5, 0.25, 0.125],
            sky: [0.25, 0.125, 0.0625],
            vertices: 4225,
            sky_seen: 0.75,
            sun_seen: 0.5,
            ms: 12.5,
            relit: 3,
            live: true,
        };
        consumers().set_lights([("light:a".to_owned(), light.clone())]);
        let a = json_of(set.get("light:a").unwrap());
        assert_eq!(a["light"], json!({
            "source": "rebake", "sun": [0.0, 0.5, 0.75],
            "sun_colour": [0.5, 0.25, 0.125], "sky": [0.25, 0.125, 0.0625],
            "vertices": 4225, "sky_seen": 0.75, "sun_seen": 0.5,
            "ms": 12.5, "relit": 3, "live": true,
        }));
        assert_eq!(json_of(set.get("light:b").unwrap())["light"], Value::Null, "not drawn yet: no light");
        assert_eq!(consumers().light("light:a"), Some(light));
        consumers().set_lights([]);
        assert_eq!(json_of(set.get("light:a").unwrap())["light"], Value::Null);
    }

    #[test]
    fn wake_boxes_are_the_solid_patches_clipped_to_the_stroke() {
        let mut set = Set::default();
        put(&mut set, "a", [0, 0], 1.0);
        let mut b = parse(&flat("b", [1, 0], 1.0), "p").unwrap();
        b.solid = false;
        b.reveal = 0.0;
        set.put_all(vec![b]).unwrap();
        let all = boxes(set.iter(), None);
        assert_eq!(all, vec![([0.0, 0.0, 1.0], [32.0, 32.0, 1.0])], "only the solid patch");
        let clipped = boxes(set.iter(), Some(([20.0, -5.0], [40.0, 10.0])));
        assert_eq!(clipped, vec![([20.0, 0.0, 1.0], [32.0, 10.0, 1.0])]);
        assert!(boxes(set.iter(), Some(([40.0, 0.0], [50.0, 10.0]))).is_empty());
    }

    #[test]
    fn a_stroke_is_checked_and_named_by_where_it_fails() {
        let ok = stroke(call("raise", [1.0, 2.0], 64.0, json!({"amount": -1.5}))).unwrap();
        assert_eq!((ok.tool, ok.at, ok.radius), (Tool::Raise(-1.5), [1.0, 2.0], 64.0));
        assert_eq!(stroke(call("flatten", [0.0, 0.0], 1.0, json!({"z": 7}))).unwrap().tool, Tool::Flatten(7.0));
        assert_eq!(stroke(call("hole", [0.0, 0.0], 1.0, json!({}))).unwrap().tool, Tool::Hole(false));
        assert_eq!(stroke(call("hole", [0.0, 0.0], 1.0, json!({"open": true}))).unwrap().tool, Tool::Hole(true));
        for (v, field) in [
            (call("raise", [0.0, 0.0], 0.0, json!({"amount": 1})), "radius"),
            (call("raise", [0.0, 0.0], 64.5, json!({"amount": 1})), "radius"),
            (call("raise", [0.0, 0.0], -1.0, json!({"amount": 1})), "radius"),
            (call("raise", [0.0, 0.0], 5.0, json!({})), "amount"),
            (call("raise", [0.0, 0.0], 5.0, json!({"amount": "up"})), "amount"),
            (call("flatten", [0.0, 0.0], 5.0, json!({"amount": 1})), "z"),
            (call("hole", [0.0, 0.0], 5.0, json!({"open": 1})), "open"),
            (call("paint", [0.0, 0.0], 5.0, json!({})), "tool"),
            (json!({"at": [0, 0], "radius": 1, "amount": 1}), "tool"),
            (json!({"tool": "raise", "radius": 1, "amount": 1}), "at"),
            (json!({"tool": "raise", "at": [0], "radius": 1, "amount": 1}), "at"),
            (json!({"tool": "raise", "at": [1.0e9, 0], "radius": 1, "amount": 1}), "at"),
            (json!({"tool": "raise", "at": [0, 0], "amount": 1}), "radius"),
        ] {
            let e = stroke(v.clone()).unwrap_err();
            assert!(e.starts_with(field), "{v}: {e}");
        }
    }

    #[test]
    fn state_remove_and_at_params_are_checked() {
        let state = |v: Value| parse_state(v.as_object().unwrap());
        assert_eq!(state(json!({"ids": ["a"], "solid": false})).unwrap(), (vec!["a".to_owned()], Some(false), None));
        assert_eq!(state(json!({"ids": ["a"], "reveal": 0.5})).unwrap().2, Some(0.5));
        assert!(state(json!({"ids": ["a"]})).unwrap_err().starts_with("solid or reveal"));
        assert!(state(json!({"solid": true})).unwrap_err().starts_with("ids"));
        assert!(state(json!({"ids": "a", "solid": true})).unwrap_err().starts_with("ids"));
        assert!(state(json!({"ids": ["a", 3], "solid": true})).unwrap_err().starts_with("ids[1]"));
        assert!(state(json!({"ids": ["a"], "solid": 1})).unwrap_err().starts_with("solid"));
        assert!(state(json!({"ids": ["a"], "reveal": 2})).unwrap_err().starts_with("reveal"));
        assert!(state(json!({"ids": ["a"], "reveal": -0.1})).unwrap_err().starts_with("reveal"));

        assert_eq!(parse_ids(json!({"ids": []}).as_object().unwrap()).unwrap().len(), 0);
        assert!(parse_ids(json!({}).as_object().unwrap()).unwrap_err().starts_with("ids"));
        assert_eq!(pair(&json!([1.5, -2]), "at").unwrap(), [1.5, -2.0]);
        for bad in [json!([1]), json!([1, 2, 3]), json!("x"), json!([1, "y"]), json!([0, 2.0e5])] {
            assert!(pair(&bad, "at").unwrap_err().starts_with("at"), "{bad}");
        }
    }

    #[test]
    fn the_cell_material_follows_the_weights() {
        let mut p = parse(&flat("a", [0, 0], 0.0), "p").unwrap();
        p.materials = vec!["a".into(), "b".into()];
        assert_eq!((0..2).map(|k| p.weight(63, 63, k)).collect::<Vec<_>>(), vec![255, 0]);
        assert_eq!(p.cell_material(63, 63), 0);
        let mut w = vec![0u8; WEIGHT_BYTES];
        w[(63 * 64 + 63) * 4 + 1] = 1;
        p.weights = Some(Arc::new(w));
        assert_eq!((p.cell_material(63, 63), p.cell_material(0, 0)), (1, 0));
        assert_eq!(p.weight(64, 0, 0), 0, "past the grid is 0");
    }
}
