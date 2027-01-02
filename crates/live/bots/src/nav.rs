//! The nav mesh (docs/live/bots/bots.md, section 3.2 and stage 2).
//!
//! Built offline per map from the structure BSP's collision: the
//! `pathfind` generator makes one sector per walkable collision surface and
//! links the ones that share an edge ([`NavMesh::from_pathfinding`]). On top
//! of that this adds the links collision edges do not give:
//!
//! - **step**: a boundary edge whose far side is another walkable polygon
//!   at nearly the same height (a seam between surfaces that do not share
//!   an edge). It goes both ways, so a floor that runs on under a ramp or
//!   a stair reaches its foot;
//! - **drop**: the far side is lower, within [`Build::max_drop`];
//! - **jump**: the far side is higher, within [`Build::max_jump_up`], or
//!   across a gap of up to [`Build::max_gap`]; a ledge too high for the
//!   standing capsule's arc but within `CROUCH_GAIN` more is a
//!   **crouch jump**.
//!
//! A polygon takes links when a standing body fits somewhere on it
//! (`stands_on`): at its centre, or at a corner pulled [`CLEARANCE`]
//! in. A floor that runs in under a low lip (a crouch spot's) keeps its
//! links by the standing room beside the lip; a recess wholly under one
//! takes none.
//!
//! A link is never made through a wall standing on the polygon side it
//! crosses (`crossing_clear`): a body-height ray across the side's middle
//! must be clear, as a vertical ray in the wall's own plane does not see
//! it.
//!
//! Each polygon is **in the map** or **out of the map**
//! ([`NavMesh::mark_out_of_map`]): in when the scenario's player starts
//! (or a weapon pad) reach it over the mesh's own links, which are the
//! walks, drops, jumps and scenario rides a player takes without a glitch.
//! The rest (the terrain past a map's boundary walls and cliffs, reached
//! only by a superbounce) is kept, flagged: a search that starts in the
//! map never enters or ends there ([`NavMesh::in_map`]), and goal picking
//! leaves it out, but a bot already out there (launched by a bounce) plans
//! back in over it, and a bounce route walks it from its landing.
//!
//! [`NavMesh::path`] is A\* over the polygons, then a funnel pass over the
//! portals, giving waypoints. A portal's end at a wall corner (a vertex on
//! the mesh's boundary) is pulled in by [`CLEARANCE`], so paths turn a
//! body's width off a corner instead of grazing it. A start or goal off the
//! mesh (on scenery, in the air mid-jump) snaps to the nearest polygon
//! ([`NavMesh::nearest`]). [`Follower`] walks the waypoints: the move
//! direction (bending toward the next corner as it nears one), when to
//! jump, and when it is stuck or has fallen below its path. The mesh is
//! saved in a small format of ours ([`NavMesh::to_bytes`]); it is derived
//! from the disc, so it is cached under the data root, never committed.

use rustc_hash::{FxHashMap, FxHashSet};
use std::cell::Cell;
use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};

use tags::pathfinding::PathfindingData;

use crate::los::Walls;
use crate::vis::Threads;

mod cut;
mod route;
mod search;
mod traversal;
mod vehicle;
pub use route::{
    ARRIVE_Z, RouteJump, RouteWalk, TAIL_REACH, floor_goal, plan_route_jump, walk_length,
};
use search::Search;
pub(crate) use vehicle::VehiclePaths;

pub type V3 = [f32; 3];

/// How a link is crossed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Walk = 0,
    Drop = 1,
    Jump = 2,
    CrouchJump = 3,
    Teleporter = 4,
    Lift = 5,
    Elevator = 6,
}

impl Kind {
    /// Links whose endpoints are a takeoff/trigger and a separate landing.
    pub fn traversal(self) -> bool {
        matches!(
            self,
            Self::CrouchJump | Self::Teleporter | Self::Lift | Self::Elevator
        )
    }
}

/// One polygon: a walkable surface.
#[derive(Clone, Debug, PartialEq)]
pub struct Poly {
    /// The outline, counter-clockwise seen from above.
    pub verts: Vec<V3>,
    pub center: V3,
    /// Plane: `normal . p = d`, normal up-facing.
    pub normal: V3,
    pub d: f32,
}

/// A directed link from one polygon to another, crossed at the segment
/// `a`-`b` on the `from` side. For traversal links these are the entry
/// and landing, respectively.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub from: u32,
    pub to: u32,
    pub a: V3,
    pub b: V3,
    pub kind: Kind,
}

/// Build settings, in world units (one is about 3 m).
#[derive(Clone, Copy, Debug)]
pub struct Build {
    /// Height differences up to this are walked.
    pub step: f32,
    /// The deepest drop taken.
    pub max_drop: f32,
    /// The highest ledge jumped onto standing ([`JUMP_APEX`] is the
    /// measured jump's top; this leaves room for the lip and the takeoff).
    pub max_jump_up: f32,
    /// The widest gap jumped across.
    pub max_gap: f32,
    /// How far past an edge the far side is probed for a step or a drop.
    pub probe: f32,
}

impl Default for Build {
    fn default() -> Self {
        Build {
            step: 0.12,
            max_drop: 1.6,
            max_jump_up: 0.6,
            max_gap: 0.8,
            probe: 0.25,
        }
    }
}

impl Build {
    /// The limits for a body with `profile`'s jump: Halo 2's
    /// ([`Build::default`]) scaled by how much higher the jump rises
    /// (`max_jump_up`) and how much further a running jump carries
    /// (`max_gap`). Steps and drops are the body's, not the jump's.
    pub fn for_profile(profile: &crate::movement::MovementProfile) -> Self {
        let h2 = crate::movement::MovementProfile::default();
        let base = Build::default();
        Build {
            max_jump_up: base.max_jump_up * profile.apex() / h2.apex(),
            max_gap: base.max_gap * profile.reach() / h2.reach(),
            ..base
        }
    }
}

/// Extra cost of a link of each kind, in world units.
fn penalty(k: Kind) -> f32 {
    match k {
        Kind::Walk => 0.0,
        Kind::Drop => 0.5,
        Kind::Jump => 2.0,
        Kind::CrouchJump => 2.5,
        Kind::Teleporter | Kind::Lift | Kind::Elevator => 0.0,
    }
}

// masterchief_mp capsule heights: docs/live/superbounce/superbounce.md.
pub(crate) const STANDING: f32 = 0.725;
const CROUCHED: f32 = 0.5;
const CROUCH_GAIN: f32 = STANDING - CROUCHED;

pub(crate) fn standing_clear(walls: &Walls, floor: V3) -> bool {
    walls.clear(
        add(floor, [0.0, 0.0, 0.025]),
        add(floor, [0.0, 0.0, STANDING]),
    )
}

/// The heights over the floor a crossing is probed at (world units).
const CROSSING_HEIGHTS: [f32; 2] = [0.25, 0.5];
/// How far to each side of the polygon side the crossing probe reaches.
const CROSSING_REACH: f32 = 0.15;

/// Whether a body walks across the polygon side `a`-`b` at its middle: no
/// wall stands on it. Rays across the side at [`CROSSING_HEIGHTS`] over
/// the higher floor `z`, [`CROSSING_REACH`] to each side. A wall planted
/// on the side (an invisible boundary wall over continuous terrain, a
/// building's face at a floor's edge) lies in the plane a vertical
/// [`standing_clear`] ray runs along, so only a ray across it sees it.
pub(crate) fn crossing_clear(walls: &Walls, a: V3, b: V3, z: f32) -> bool {
    let along = sub(b, a);
    let across = [along[1], -along[0], 0.0];
    let l = len(across);
    if l < 1e-6 {
        return true;
    }
    let off = scale(across, CROSSING_REACH / l);
    let m = mid(a, b);
    CROSSING_HEIGHTS.iter().all(|&h| {
        let c = [m[0], m[1], z + h];
        walls.clear(sub(c, off), add(c, off))
    })
}

/// The longest part of the floor side `a`-`b` a body walks across, when it
/// is at least [`DOORWAY`] long.
fn open_part(walls: &Walls, a: V3, b: V3) -> Option<(V3, V3)> {
    let side = sub(b, a);
    let length = len(side);
    if length < DOORWAY {
        return None;
    }
    let pieces = (length / 0.1).ceil().min(400.0) as usize;
    let at = |i: usize| add(a, scale(side, i as f32 / pieces as f32));
    let open = |i: usize| {
        let (p, q) = (at(i), at(i + 1));
        standing_clear(walls, mid(p, q)) && crossing_clear(walls, p, q, p[2].max(q[2]))
    };
    let (mut best, mut start) = (0..0, 0);
    for i in 0..=pieces {
        if i < pieces && open(i) {
            continue;
        }
        if i - start > best.len() {
            best = start..i;
        }
        start = i + 1;
    }
    (length * best.len() as f32 / pieces as f32 >= DOORWAY).then(|| (at(best.start), at(best.end)))
}

/// The least of a floor's side that is a way through (world units): half a
/// body's width, as a doorway is often shared by two floors.
const DOORWAY: f32 = 0.2;

/// Whether a standing body fits anywhere on `poly`: at its centre, or at
/// a corner pulled [`CLEARANCE`] toward the centre. Judged at the centre
/// alone, a floor whose middle runs in under a low lip (the floor a crouch
/// spot is on) loses every link, though most of it is standing room.
pub(crate) fn stands_on(walls: &Walls, poly: &Poly) -> bool {
    standing_clear(walls, poly.center)
        || poly.verts.iter().any(|&v| {
            let d = dist_xy(v, poly.center);
            if d < 1e-4 {
                return false;
            }
            let mut p = add(v, scale(sub(poly.center, v), CLEARANCE.min(d) / d));
            p[2] = poly.z_at(p);
            standing_clear(walls, p)
        })
}

/// The deepest fall of a campaign's mesh, and how far out it lands, in
/// world units ([`NavMesh::add_falls`]).
const FALL: f32 = 8.0;
const SLIDE: f32 = 6.0;
/// The most polygons of a patch of ground that leads nowhere
/// ([`NavMesh::add_exits`]).
const PATCH: usize = 32;
/// How far out a hop lands, in fifths of a unit, and the lift of its arc: a
/// little under the whole of a standing jump ([`JUMP_APEX`]).
const HOP_STEPS: usize = 12;
/// The highest ledge a hop reaches.
const HOP_UP: f32 = 0.9;
const HOP_LIFT: f32 = 3.6;
const JUMP_STEPS: usize = 12;
const FLAT_JUMP_RISE: f32 = 0.36;
/// The top of a standing jump over its takeoff (world units): a jump
/// leaves at 3.08 units/s and falls under 4.15 units/s²
/// (`bounce_route::JUMP_VZ`, `FALL_GRAVITY`, measured), so it rises
/// 3.08² / (2 × 4.15) = 1.14.
pub const JUMP_APEX: f32 = 1.14;
/// A jump onto a ledge is swept along an arc whose top clears the ledge
/// by this much (world units). Up to about 0.35 the flat arc
/// ([`FLAT_JUMP_RISE`]) already does.
const LEDGE_CLEAR: f32 = 0.2;

#[derive(Clone, Copy, PartialEq, Eq)]
enum JumpSweep {
    Clear,
    PostureBlocked,
    BothBlocked,
}

struct JumpArc {
    centers: [V3; JUMP_STEPS + 1],
    shoulder: V3,
}

impl JumpArc {
    fn new(a: V3, b: V3) -> Self {
        Self::sample(a, b, ledge_lift(b[2] - a[2]))
    }

    fn sample(a: V3, b: V3, lift: f32) -> Self {
        let side = sub(b, a);
        let line = [side[1], -side[0], 0.0];
        let shoulder = scale(line, 0.16 / len(line).max(1e-6));
        let centers = std::array::from_fn(|i| {
            let t = i as f32 / JUMP_STEPS as f32;
            let p = add(a, scale(side, t));
            add(p, [0.0, 0.0, lift * t * (1.0 - t)])
        });
        Self { centers, shoulder }
    }

    fn sweep(&self, walls: &Walls, crouch: bool, common_clear: &mut usize) -> JumpSweep {
        // Sweep the same samples for the centre and both shoulders.
        // Crouching changes only the headroom and crown rays after step 1.
        let height = |step| {
            if crouch && step >= 2 { CROUCHED } else { STANDING }
        };
        let shoulders = [scale(self.shoulder, -1.0), [0.0; 3], self.shoulder];
        for (lateral, side) in shoulders.into_iter().enumerate() {
            let mut lo = add(side, self.centers[0]);
            for i in 1..=JUMP_STEPS {
                let hi = add(side, self.centers[i]);
                let low = [0.0, 0.0, 0.025];
                let crown = [0.0, 0.0, height(i)];
                let blocked = if i == 1 {
                    JumpSweep::BothBlocked
                } else {
                    JumpSweep::PostureBlocked
                };
                if !walls.clear(add(hi, low), add(hi, crown)) {
                    return blocked;
                }
                let sample = lateral * JUMP_STEPS + i;
                if sample > *common_clear {
                    // Adjacent samples share their endpoints, so use closed
                    // rays there too, just as for the crown sweep below.
                    for offset in [low, [0.0, 0.0, 0.28]] {
                        if walls.any_hit(add(lo, offset), add(hi, offset)) {
                            return JumpSweep::BothBlocked;
                        }
                    }
                    *common_clear = sample;
                }
                if walls.any_hit(add(lo, [0.0, 0.0, height(i - 1)]), add(hi, crown)) {
                    return blocked;
                }
                lo = hi;
            }
        }
        JumpSweep::Clear
    }

    fn kind(&self, walls: &Walls, try_standing: bool) -> Option<Kind> {
        let mut common_clear = 0;
        if try_standing {
            match self.sweep(walls, false, &mut common_clear) {
                JumpSweep::Clear => return Some(Kind::Jump),
                JumpSweep::BothBlocked => return None,
                JumpSweep::PostureBlocked => {}
            }
        }
        (self.sweep(walls, true, &mut common_clear) == JumpSweep::Clear).then_some(Kind::CrouchJump)
    }
}

/// The lift [`JumpArc::sample`] takes for a jump `dz` up: the flat arc's
/// ([`FLAT_JUMP_RISE`]), or more, so the arc's top is [`LEDGE_CLEAR`] over
/// the ledge. The arc `dz t + lift t (1 - t)` tops out at
/// `(lift + dz)² / (4 lift)`; that equal to `h` gives
/// `lift = 2h - dz + 2 sqrt(h² - h dz)`.
fn ledge_lift(dz: f32) -> f32 {
    let flat = 4.0 * FLAT_JUMP_RISE;
    let top = dz + LEDGE_CLEAR;
    if dz <= 0.0 || (flat + dz).powi(2) / (4.0 * flat) >= top {
        return flat;
    }
    2.0 * top - dz + 2.0 * (top * top - top * dz).max(0.0).sqrt()
}

#[cfg(test)]
fn jump_clear(walls: &Walls, a: V3, b: V3, crouch: bool) -> bool {
    let mut common_clear = 0;
    JumpArc::new(a, b).sweep(walls, crouch, &mut common_clear) == JumpSweep::Clear
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn len(a: V3) -> f32 {
    dot(a, a).sqrt()
}
fn dist(a: V3, b: V3) -> f32 {
    len(sub(a, b))
}
fn dist_xy(a: V3, b: V3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}
fn mid(a: V3, b: V3) -> V3 {
    scale(add(a, b), 0.5)
}
/// Twice the signed XY area of the triangle `a b c` (positive: c is left of a->b).
fn cross_xy(a: V3, b: V3, c: V3) -> f32 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

impl Poly {
    pub fn new(mut verts: Vec<V3>) -> Self {
        let mut n = [0.0f32; 3];
        for i in 0..verts.len() {
            let (u, v) = (verts[i], verts[(i + 1) % verts.len()]);
            n[0] += (u[1] - v[1]) * (u[2] + v[2]);
            n[1] += (u[2] - v[2]) * (u[0] + v[0]);
            n[2] += (u[0] - v[0]) * (u[1] + v[1]);
        }
        if n[2] < 0.0 {
            verts.reverse();
            n = scale(n, -1.0);
        }
        let l = len(n).max(1e-12);
        let normal = scale(n, 1.0 / l);
        let center = scale(
            verts.iter().fold([0.0; 3], |s, v| add(s, *v)),
            1.0 / verts.len().max(1) as f32,
        );
        Poly {
            d: dot(normal, center),
            verts,
            center,
            normal,
        }
    }

    /// Whether `p` is inside the outline seen from above.
    pub fn contains_xy(&self, p: V3) -> bool {
        let n = self.verts.len();
        let mut inside = false;
        let mut j = n - 1;
        for i in 0..n {
            let (a, b) = (self.verts[i], self.verts[j]);
            if (a[1] > p[1]) != (b[1] > p[1]) {
                let x = (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0];
                if p[0] < x {
                    inside = !inside;
                }
            }
            j = i;
        }
        inside
    }

    /// The surface's height under `p`.
    pub fn z_at(&self, p: V3) -> f32 {
        let n = self.normal;
        if n[2].abs() < 1e-6 {
            return self.center[2];
        }
        (self.d - n[0] * p[0] - n[1] * p[1]) / n[2]
    }

    /// Nearest point on the surface, nudged away from a boundary edge.
    pub(crate) fn interior_near(&self, target: V3, inset: f32) -> V3 {
        let mut p = target;
        if !self.contains_xy(target) {
            p = self
                .verts
                .iter()
                .zip(self.verts.iter().cycle().skip(1))
                .map(|(&a, &b)| closest_xy(a, b, target))
                .min_by(|a, b| dist_xy(*a, target).total_cmp(&dist_xy(*b, target)))
                .unwrap_or(self.center);
        }
        let d = dist_xy(self.center, p);
        p = add(
            p,
            scale(sub(self.center, p), (inset / d.max(1e-6)).min(1.0)),
        );
        p[2] = self.z_at(p);
        p
    }
}

const CELL: f32 = 4.0;

/// Paths keep this far off a wall corner (world units; a biped is about
/// 0.2 across its waist, so this leaves a margin).
pub const CLEARANCE: f32 = 0.3;
/// A point off the mesh snaps to a polygon within this (XY)...
pub const SNAP: f32 = 3.0;
/// ...whose floor is at most this far over the point...
pub const SNAP_UP: f32 = 0.6;
/// ...or this far under it (someone seen mid-jump, a bot on a crate).
pub const SNAP_DOWN: f32 = 3.0;

/// A vertex to the millimetre, for matching shared corners.
type Key = (i32, i32, i32);
fn key(v: V3) -> Key {
    let q = |f: f32| (f * 1000.0).round() as i32;
    (q(v[0]), q(v[1]), q(v[2]))
}
fn pair(a: Key, b: Key) -> (Key, Key) {
    if a <= b { (a, b) } else { (b, a) }
}

/// The nav mesh of one structure BSP.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NavMesh {
    pub polys: Vec<Poly>,
    pub edges: Vec<Edge>,
    /// Each polygon's outgoing edges (indices into `edges`).
    out: Vec<Vec<u32>>,
    grid: FxHashMap<(i32, i32), Vec<u32>>,
    /// The vertices on the mesh's boundary: an end of a polygon side that
    /// is not walked across (a wall, a ledge). Portal ends here keep
    /// [`CLEARANCE`].
    corners: FxHashSet<Key>,
    shortcuts: bool,
    /// Per polygon, whether it is out of the map ([`NavMesh::mark_out_of_map`]);
    /// empty when nothing is (no classification, or no seed on this mesh).
    out_of_map: Vec<bool>,
    /// The in-map polygons, in order, when `out_of_map` is set
    /// (goal picking samples from it, [`NavMesh::nth_in_map`]).
    in_map_list: Vec<u32>,
}

fn cell(v: f32) -> i32 {
    (v / CELL).floor() as i32
}

/// Computes short ranges on the build's workers and merges results in
/// input order. Chunk scheduling keeps a dense patch of expensive collision
/// probes from holding up the rest of the build on one thread.
pub(crate) fn ordered_build_chunks<T: Send>(
    len: usize,
    chunk_len: usize,
    threads: Threads,
    build: impl Fn(Range<usize>) -> T + Sync,
) -> Vec<T> {
    let count = len.div_ceil(chunk_len);
    let workers = count.min(threads.workers());
    let range = |i: usize| i * chunk_len..((i + 1) * chunk_len).min(len);
    if workers <= 1 {
        return (0..count).map(|i| build(range(i))).collect();
    }
    let next = AtomicUsize::new(0);
    let work = || {
        if threads.background {
            background::lower_current();
        }
        let mut results = Vec::new();
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            if i >= count {
                break;
            }
            results.push((i, build(range(i))));
        }
        results
    };
    let mut results: Vec<_> = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..workers).map(|_| scope.spawn(work)).collect();
        jobs.into_iter()
            .flat_map(|job| job.join().expect("nav build worker panicked"))
            .collect()
    });
    results.sort_unstable_by_key(|&(i, _)| i);
    results.into_iter().map(|(_, result)| result).collect()
}

fn is_shortcut(kind: Kind) -> bool {
    matches!(kind, Kind::Teleporter | Kind::Lift | Kind::Elevator)
}

impl NavMesh {
    /// The mesh over `polys` with `edges`; builds the lookups.
    pub fn new(polys: Vec<Poly>, edges: Vec<Edge>) -> Self {
        let mut mesh = Self::with_polys(polys);
        mesh.set_edges(edges);
        mesh
    }

    fn with_polys(polys: Vec<Poly>) -> Self {
        let mut grid: FxHashMap<(i32, i32), Vec<u32>> = FxHashMap::default();
        for (i, p) in polys.iter().enumerate() {
            let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
            for v in &p.verts {
                for k in 0..2 {
                    lo[k] = lo[k].min(v[k]);
                    hi[k] = hi[k].max(v[k]);
                }
            }
            for x in cell(lo[0])..=cell(hi[0]) {
                for y in cell(lo[1])..=cell(hi[1]) {
                    grid.entry((x, y)).or_default().push(i as u32);
                }
            }
        }
        Self {
            polys,
            grid,
            ..Self::default()
        }
    }

    fn set_edges(&mut self, edges: Vec<Edge>) {
        let mut out = vec![Vec::new(); self.polys.len()];
        for (i, e) in edges.iter().enumerate() {
            if let Some(o) = out.get_mut(e.from as usize) {
                o.push(i as u32);
            }
        }
        let linked: FxHashSet<(Key, Key)> = edges
            .iter()
            .filter(|e| e.kind == Kind::Walk)
            .map(|e| pair(key(e.a), key(e.b)))
            .collect();
        let mut corners = FxHashSet::default();
        for p in &self.polys {
            let n = p.verts.len();
            for i in 0..n {
                let (u, v) = (key(p.verts[i]), key(p.verts[(i + 1) % n]));
                if !linked.contains(&pair(u, v)) {
                    corners.insert(u);
                    corners.insert(v);
                }
            }
        }
        self.shortcuts = edges.iter().any(|e| is_shortcut(e.kind));
        self.edges = edges;
        self.out = out;
        self.corners = corners;
    }

    /// Adds scenario shortcuts without rebuilding the polygon lookup or
    /// boundary corners, which depend on the walk links.
    pub(crate) fn append_shortcuts(&mut self, edges: Vec<Edge>) {
        for edge in edges {
            debug_assert!(is_shortcut(edge.kind));
            if let Some(out) = self.out.get_mut(edge.from as usize) {
                out.push(self.edges.len() as u32);
            }
            self.edges.push(edge);
            self.shortcuts = true;
        }
    }

    /// Whether `v` is a vertex on the mesh's boundary (a wall corner).
    pub fn is_corner(&self, v: V3) -> bool {
        self.corners.contains(&key(v))
    }

    /// Where a path may cross edge `e`: its segment, cut to the part the
    /// polygon beyond lies along (a step or seam link spans the whole side
    /// of the near polygon, which can be much wider than the far one: a
    /// doorway off a long wall), with each end at a wall corner, or cut,
    /// pulled in by [`CLEARANCE`]. A portal narrower than that shrinks to
    /// a point between its ends (the middle when both are corners).
    pub fn portal(&self, e: &Edge) -> (V3, V3) {
        if e.kind.traversal() {
            return (e.a, e.a);
        }
        let (a, b, cut_a, cut_b) = self.clip(e);
        let ab = sub(b, a);
        let l = (ab[0] * ab[0] + ab[1] * ab[1]).sqrt();
        if l < 1e-6 {
            return (a, b);
        }
        let ia = if cut_a || self.is_corner(a) {
            CLEARANCE
        } else {
            0.0
        };
        let ib = if cut_b || self.is_corner(b) {
            CLEARANCE
        } else {
            0.0
        };
        if ia + ib >= l {
            let m = add(a, scale(ab, ia / (ia + ib)));
            return (m, m);
        }
        (add(a, scale(ab, ia / l)), sub(b, scale(ab, ib / l)))
    }

    /// `e`'s segment cut to the span of the far polygon's vertices that lie
    /// on its line (within 0.3, XY), and whether each end was cut. Uncut
    /// when the far polygon has no side along the edge (a drop or a jump
    /// to a floor that is not beside it).
    fn clip(&self, e: &Edge) -> (V3, V3, bool, bool) {
        let (a, b) = (e.a, e.b);
        let ab = sub(b, a);
        let l2 = ab[0] * ab[0] + ab[1] * ab[1];
        let Some(far) = self.polys.get(e.to as usize) else {
            return (a, b, false, false);
        };
        if l2 < 1e-12 {
            return (a, b, false, false);
        }
        let l = l2.sqrt();
        let n = [-ab[1] / l, ab[0] / l];
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for v in &far.verts {
            let av = sub(*v, a);
            if (av[0] * n[0] + av[1] * n[1]).abs() > 0.3 {
                continue;
            }
            let t = (av[0] * ab[0] + av[1] * ab[1]) / l2;
            lo = lo.min(t);
            hi = hi.max(t);
        }
        let (t0, t1) = (lo.max(0.0), hi.min(1.0));
        if t0 >= t1 {
            return (a, b, false, false);
        }
        let eps = 1e-4;
        (
            add(a, scale(ab, t0)),
            add(a, scale(ab, t1)),
            t0 > eps,
            t1 < 1.0 - eps,
        )
    }

    /// The polygon nearest `p` (XY) within `reach` whose floor there is at
    /// most `up` over `p` and `down` under it, and the point on it to walk
    /// to: `p` itself over the polygon, else its nearest point pulled
    /// [`CLEARANCE`] inside.
    pub fn nearest(&self, p: V3, reach: f32, up: f32, down: f32) -> Option<(u32, V3)> {
        let mut best: Option<(f32, u32, V3)> = None;
        self.each_near(p, reach, up, down, |score, i, q| {
            if best.is_none_or(|(s, _, _)| score < s) {
                best = Some((score, i, q));
            }
        });
        best.map(|(_, i, q)| (i, q))
    }

    /// Every polygon [`Self::nearest`] weighs, each with its point to walk
    /// to, the nearest first: the ground on both sides of a wall or a door.
    pub fn around(&self, p: V3, reach: f32, up: f32, down: f32) -> Vec<(u32, V3)> {
        let mut all = Vec::new();
        self.each_near(p, reach, up, down, |score, i, q| all.push((score, i, q)));
        all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        all.into_iter().map(|(_, i, q)| (i, q)).collect()
    }

    /// Calls `take` with the score, the polygon and its point for each
    /// polygon within `reach` of `p` (XY) whose floor is in `up` and `down`.
    fn each_near(&self, p: V3, reach: f32, up: f32, down: f32, mut take: impl FnMut(f32, u32, V3)) {
        crate::visits::Visits::query(self.polys.len(), |seen| {
            for x in cell(p[0] - reach)..=cell(p[0] + reach) {
                for y in cell(p[1] - reach)..=cell(p[1] + reach) {
                    for &i in self.grid.get(&(x, y)).into_iter().flatten() {
                        if !seen.insert(i) {
                            continue;
                        }
                        let poly = &self.polys[i as usize];
                        let q = if poly.contains_xy(p) {
                            p
                        } else {
                            let n = poly.verts.len();
                            let edge = (0..n)
                                .map(|k| closest_xy(poly.verts[k], poly.verts[(k + 1) % n], p))
                                .min_by(|a, b| dist_xy(*a, p).total_cmp(&dist_xy(*b, p)));
                            let Some(e) = edge else { continue };
                            let inward = sub(poly.center, e);
                            let il = (inward[0] * inward[0] + inward[1] * inward[1]).sqrt();
                            if il < 1e-6 {
                                e
                            } else {
                                add(e, scale(inward, CLEARANCE.min(il) / il))
                            }
                        };
                        let dxy = dist_xy(q, p);
                        if dxy > reach {
                            continue;
                        }
                        let z = poly.z_at(q);
                        let dz = z - p[2];
                        if dz > up || -dz > down {
                            continue;
                        }
                        take(dxy + 0.5 * dz.abs(), i, [q[0], q[1], z]);
                    }
                }
            }
        })
    }

    /// The polygon a biped at `p` is on, or (off the mesh) the nearest one
    /// within [`SNAP`].
    pub fn poly_near(&self, p: V3) -> Option<u32> {
        self.locate(p, 1.0)
            .or_else(|| self.nearest(p, SNAP, SNAP_UP, SNAP_DOWN).map(|(i, _)| i))
    }

    /// Whether polygon `i` is in the map: reached from the player starts
    /// without a glitch ([`NavMesh::mark_out_of_map`]). Every polygon is
    /// until a classification marks some out.
    pub fn in_map(&self, i: u32) -> bool {
        !self.out_of_map.get(i as usize).copied().unwrap_or(false)
    }

    /// How many polygons are out of the map. Asked per roam pick: the
    /// in-map list (kept beside the flags, [`NavMesh::set_out_of_map`])
    /// counts them without a walk of the flags.
    pub fn out_of_map_count(&self) -> usize {
        self.out_of_map.len() - self.in_map_list.len()
    }

    /// How many polygons are in the map.
    pub fn in_map_count(&self) -> usize {
        self.polys.len() - self.out_of_map_count()
    }

    /// The `k`-th in-map polygon (`k` taken modulo [`Self::in_map_count`]),
    /// for picking a goal that is in the map. With nothing out of the map
    /// this is polygon `k % polys.len()`. `None` on an empty mesh.
    pub fn nth_in_map(&self, k: usize) -> Option<u32> {
        if self.out_of_map.is_empty() {
            let n = self.polys.len();
            return (n > 0).then(|| (k % n) as u32);
        }
        let n = self.in_map_list.len();
        (n > 0).then(|| self.in_map_list[k % n])
    }

    /// Mark the polygons out of the map: every polygon the `seeds` (the
    /// scenario's player starts and weapon pads) do not reach over the
    /// mesh's links. Those links are what a player crosses without a
    /// glitch: walks, steps, drops, jumps, crouch jumps and the scenario's
    /// teleporters, lifts and elevators (add them first). A superbounce is
    /// never a link, so a floor only a bounce reaches (the terrain past a
    /// map's boundary walls) is out. Reachability is directed: a pit one
    /// drops into and cannot leave is in; the plateau one drops off back
    /// into the map is out.
    ///
    /// A seed is on the polygon under it, or the nearest within 0.8 (as
    /// the places' starts snap). With no seed on this mesh (a structure
    /// BSP no start is in) nothing is marked. Returns how many are out.
    pub fn mark_out_of_map(&mut self, seeds: &[V3]) -> usize {
        let n = self.polys.len();
        let mut reached = vec![false; n];
        let mut stack: Vec<u32> = seeds
            .iter()
            .filter_map(|&p| {
                self.locate(p, 1.0)
                    .or_else(|| self.nearest(p, 0.8, 0.5, 2.0).map(|(i, _)| i))
            })
            .collect();
        if stack.is_empty() {
            self.set_out_of_map(Vec::new());
            return 0;
        }
        for &s in &stack {
            reached[s as usize] = true;
        }
        while let Some(i) = stack.pop() {
            for &ei in self.out.get(i as usize).into_iter().flatten() {
                let to = self.edges[ei as usize].to;
                if !reached[to as usize] {
                    reached[to as usize] = true;
                    stack.push(to);
                }
            }
        }
        self.set_out_of_map(reached.into_iter().map(|r| !r).collect());
        self.out_of_map_count()
    }

    /// Set the out-of-map flags (one per polygon, or empty for none).
    pub(crate) fn set_out_of_map(&mut self, flags: Vec<bool>) {
        if !flags.iter().any(|&o| o) {
            self.out_of_map = Vec::new();
            self.in_map_list = Vec::new();
            return;
        }
        self.in_map_list = (0..flags.len() as u32)
            .filter(|&i| !flags[i as usize])
            .collect();
        self.out_of_map = flags;
    }

    /// The walkable polygons from `pathfind`'s data (one per walkable
    /// collision surface), with walk links where two share an edge, and
    /// the step, drop and jump links of `b`.
    pub fn from_pathfinding(pf: &PathfindingData, b: &Build) -> Self {
        Self::from_collision(
            pf,
            b,
            &Walls::default(),
            Threads { count: 1, background: false },
        )
    }

    pub(crate) fn from_collision(
        pf: &PathfindingData,
        b: &Build,
        walls: &Walls,
        threads: Threads,
    ) -> Self {
        const CHUNK: usize = 128;
        let (polys, standing): (Vec<_>, Vec<_>) =
            ordered_build_chunks(pf.sectors.len(), CHUNK, threads, |range| {
                range
                    .map(|k| {
                        let s = &pf.sectors[k];
                        let mut verts = Vec::new();
                        let mut l = s.first_link as usize;
                        for _ in 0..pf.links.len() {
                            let Some(link) = pf.links.get(l) else { break };
                            let left = usize::from(link.left_sector) == k;
                            let v = if left { link.vertex1 } else { link.vertex2 };
                            verts.push(pf.vertices.get(usize::from(v)).copied().unwrap_or_default());
                            l = usize::from(if left { link.forward_link } else { link.reverse_link });
                            if l == s.first_link as usize {
                                break;
                            }
                        }
                        let poly = Poly::new(verts);
                        let clear = stands_on(walls, &poly);
                        (poly, clear)
                    })
                    .collect::<Vec<_>>()
            })
            .into_iter()
            .flatten()
            .unzip();
        let mut mesh = Self::with_polys(polys);
        let none = u16::MAX;
        let chunks = ordered_build_chunks(pf.links.len(), CHUNK, threads, |range| {
            let mut shared = Vec::new();
            let mut boundary = Vec::new();
            for link in &pf.links[range] {
                let (a, end) = (
                    pf.vertices[usize::from(link.vertex1)],
                    pf.vertices[usize::from(link.vertex2)],
                );
                let from = match (link.left_sector, link.right_sector) {
                    (l, r) if l != none && r != none => {
                        if standing[usize::from(l)]
                            && standing[usize::from(r)]
                            && standing_clear(walls, mid(a, end))
                            && crossing_clear(walls, a, end, a[2].max(end[2]))
                        {
                            for (from, to) in [(l, r), (r, l)] {
                                shared.push(Edge {
                                    from: from.into(),
                                    to: to.into(),
                                    a,
                                    b: end,
                                    kind: Kind::Walk,
                                });
                            }
                        }
                        continue;
                    }
                    (l, _) if l != none => u32::from(l),
                    (_, r) if r != none => u32::from(r),
                    _ => continue,
                };
                if standing[from as usize]
                    && let Some(edge) = mesh.cross_link(from, a, end, b, walls)
                    && standing[edge.to as usize]
                {
                    boundary.push(edge);
                }
            }
            (shared, boundary)
        });
        // Shared links precede boundary links in the file. The order within
        // each group is the order of the original collision links.
        let mut edges: Vec<_> = chunks.iter().flat_map(|(walk, _)| walk).copied().collect();
        edges.extend(chunks.into_iter().flat_map(|(_, boundary)| boundary));
        // A floor that runs on under what stands on it has no edge of its
        // own at the foot of a ramp or a step: that seam is walked back too.
        let known: FxHashSet<_> = edges.iter().map(|e| (e.from, e.to)).collect();
        let back: Vec<_> = edges
            .iter()
            .filter(|e| e.kind == Kind::Walk && !known.contains(&(e.to, e.from)))
            .map(|e| Edge { from: e.to, to: e.from, ..*e })
            .collect();
        edges.extend(back);
        mesh.set_edges(edges);
        mesh
    }

    /// Links two floors that share a side a wall stands on the middle of,
    /// through its widest open part: a doorway in a long wall is a short
    /// piece of the floor's side, and [`Self::from_collision`] judges a side
    /// at its middle. Returns how many sides it opened.
    pub(crate) fn add_doorways(&mut self, walls: &Walls) -> usize {
        let linked: FxHashSet<_> = self.edges.iter().map(|e| (e.from, e.to)).collect();
        let mut sides: FxHashMap<_, (u32, V3, V3)> = FxHashMap::default();
        let mut found = Vec::new();
        for (i, poly) in self.polys.iter().enumerate() {
            let i = i as u32;
            let n = poly.verts.len();
            for k in 0..n {
                let (a, b) = (poly.verts[k], poly.verts[(k + 1) % n]);
                let Some((other, a, b)) = sides.insert(pair(key(a), key(b)), (i, a, b)) else { continue };
                if other == i
                    || linked.contains(&(i, other))
                    || ![i, other].iter().all(|&p| stands_on(walls, &self.polys[p as usize]))
                {
                    continue;
                }
                if let Some((a, b)) = open_part(walls, a, b) {
                    found.extend([(i, other), (other, i)].map(|(from, to)| Edge { from, to, a, b, kind: Kind::Walk }));
                }
            }
        }
        let opened = found.len() / 2;
        let mut edges = std::mem::take(&mut self.edges);
        edges.extend(found);
        self.set_edges(edges);
        opened
    }

    /// Links each ledge and the top of each slope too steep to stand on
    /// with the ground a body lands on when it walks off there, up to
    /// [`FALL`] down and [`SLIDE`] out. A campaign goes this way (Halo's
    /// valley is entered down a bank), where a match's mesh keeps to
    /// [`Build::max_drop`]. Returns how many it added.
    pub(crate) fn add_falls(&mut self, walls: &Walls, threads: Threads) -> usize {
        const CHUNK: usize = 64;
        let known: FxHashSet<_> = self.edges.iter().map(|e| (e.from, e.to)).collect();
        let walked: FxHashSet<_> =
            self.edges.iter().filter(|e| e.kind == Kind::Walk).map(|e| pair(key(e.a), key(e.b))).collect();
        let found = ordered_build_chunks(self.polys.len(), CHUNK, threads, |range| {
            let mut found = Vec::new();
            for from in range {
                let poly = &self.polys[from];
                let n = poly.verts.len();
                for i in 0..n {
                    let (a, b) = (poly.verts[i], poly.verts[(i + 1) % n]);
                    if walked.contains(&pair(key(a), key(b))) {
                        continue;
                    }
                    if let Some(edge) = self.fall(from as u32, a, b, walls)
                        && !known.contains(&(edge.from, edge.to))
                    {
                        found.push(edge);
                    }
                }
            }
            found
        });
        let mut edges = std::mem::take(&mut self.edges);
        let had = edges.len();
        edges.extend(found.into_iter().flatten());
        let added = edges.len() - had;
        self.set_edges(edges);
        added
    }

    /// Where a body lands that walks off the side `a`-`b` of `from`.
    fn fall(&self, from: u32, a: V3, b: V3, walls: &Walls) -> Option<Edge> {
        let m = mid(a, b);
        let out = self.outward(from, a, b)?;
        if !standing_clear(walls, m) {
            return None;
        }
        let mut reach = 0.0;
        while reach < SLIDE {
            reach += 0.4;
            let p = add(m, scale(out, reach));
            let open = CROSSING_HEIGHTS
                .iter()
                .all(|&h| walls.clear(add(m, [0.0, 0.0, h]), add(p, [0.0, 0.0, h])));
            if !open {
                return None;
            }
            let Some((to, z)) = self.below(p, m[2] - 0.12, from) else { continue };
            let landing = [p[0], p[1], z];
            if m[2] - z <= FALL
                && standing_clear(walls, landing)
                && walls.clear(add(p, [0.0, 0.0, CROSSING_HEIGHTS[0]]), add(landing, [0.0, 0.0, 0.025]))
            {
                return Some(Edge { from, to, a, b, kind: Kind::Drop });
            }
        }
        None
    }

    /// Links grounds with no other way between them where a full jump
    /// carries a body over the gap: a level's walking data leaves out the
    /// ground under a fallen log, and the log is there to be jumped.
    /// Returns how many it added.
    pub(crate) fn add_hops(&mut self, walls: &Walls) -> usize {
        let part = self.parts();
        let walked: FxHashSet<_> =
            self.edges.iter().filter(|e| e.kind == Kind::Walk).map(|e| pair(key(e.a), key(e.b))).collect();
        let mut found = Vec::new();
        for (from, poly) in self.polys.iter().enumerate() {
            let n = poly.verts.len();
            for i in 0..n {
                let (a, b) = (poly.verts[i], poly.verts[(i + 1) % n]);
                if !walked.contains(&pair(key(a), key(b)))
                    && let Some(edge) = self.hop(from as u32, a, b, &part, walls)
                {
                    found.push(edge);
                }
            }
        }
        let added = found.len();
        let mut edges = std::mem::take(&mut self.edges);
        edges.extend(found);
        self.set_edges(edges);
        added
    }

    /// Links each patch of ground that leads nowhere with the ground it has a
    /// side in common with, one way: a body that got onto it, over a stone or
    /// by a fall, walks off it again. Returns how many it added.
    pub(crate) fn add_exits(&mut self) -> usize {
        let part = self.parts();
        let mut leads: FxHashSet<u32> = FxHashSet::default();
        for e in &self.edges {
            if part[e.from as usize] != part[e.to as usize] {
                leads.insert(part[e.from as usize]);
            }
        }
        let mut size: FxHashMap<u32, usize> = FxHashMap::default();
        for &p in &part {
            *size.entry(p).or_default() += 1;
        }
        let patch = |i: u32| {
            let p = part[i as usize];
            size[&p] <= PATCH && !leads.contains(&p)
        };
        let mut sides: FxHashMap<_, u32> = FxHashMap::default();
        let mut found = Vec::new();
        for (i, poly) in self.polys.iter().enumerate() {
            let i = i as u32;
            let n = poly.verts.len();
            for k in 0..n {
                let (a, b) = (poly.verts[k], poly.verts[(k + 1) % n]);
                let Some(other) = sides.insert(pair(key(a), key(b)), i) else { continue };
                if part[other as usize] == part[i as usize] {
                    continue;
                }
                for (from, to) in [(i, other), (other, i)] {
                    if patch(from) {
                        found.push(Edge { from, to, a, b, kind: Kind::Walk });
                    }
                }
            }
        }
        let added = found.len();
        let mut edges = std::mem::take(&mut self.edges);
        edges.extend(found);
        self.set_edges(edges);
        added
    }

    /// The jump out over the side `a`-`b` of `from` to the nearest ground of
    /// another part.
    fn hop(&self, from: u32, a: V3, b: V3, part: &[u32], walls: &Walls) -> Option<Edge> {
        let m = mid(a, b);
        let out = self.outward(from, a, b)?;
        let takeoff = add(m, scale(out, -0.28));
        if !standing_clear(walls, takeoff) {
            return None;
        }
        for step in 2..=HOP_STEPS {
            let p = add(m, scale(out, 0.2 * step as f32));
            let Some((to, z)) = self.below(p, m[2] + HOP_UP, from) else { continue };
            if part[to as usize] == part[from as usize] || m[2] - z > FALL {
                return None;
            }
            let landing = [p[0], p[1], z];
            if standing_clear(walls, landing)
                && JumpArc::sample(takeoff, landing, HOP_LIFT).kind(walls, true) == Some(Kind::Jump)
            {
                return Some(Edge { from, to, a, b, kind: Kind::Jump });
            }
        }
        None
    }

    /// The level direction out of polygon `from` over its side `a`-`b`.
    fn outward(&self, from: u32, a: V3, b: V3) -> Option<V3> {
        let along = sub(b, a);
        let l = len([along[0], along[1], 0.0]);
        if l < 1e-6 {
            return None;
        }
        let out = [along[1] / l, -along[0] / l, 0.0];
        let inward = dot(out, sub(mid(a, b), self.polys[from as usize].center)) < 0.0;
        Some(if inward { scale(out, -1.0) } else { out })
    }

    /// Which part each polygon is of: two are of one when there is a way
    /// from each to the other.
    fn parts(&self) -> Vec<u32> {
        let n = self.polys.len();
        let mut back = vec![Vec::new(); n];
        for e in &self.edges {
            back[e.to as usize].push(e.from);
        }
        // Each polygon after everything it leads to, then the ways back.
        let mut seen = vec![false; n];
        let mut order = Vec::with_capacity(n);
        for start in 0..n {
            let mut stack = vec![(start, 0)];
            while let Some((at, next)) = stack.pop() {
                if next == 0 && std::mem::replace(&mut seen[at], true) {
                    continue;
                }
                match self.out(at as u32).nth(next) {
                    Some(e) => stack.extend([(at, next + 1), (e.to as usize, 0)]),
                    None => order.push(at),
                }
            }
        }
        let mut part = vec![u32::MAX; n];
        for (id, &start) in order.iter().rev().enumerate() {
            let mut stack = vec![start];
            while let Some(at) = stack.pop() {
                if part[at] == u32::MAX {
                    part[at] = id as u32;
                    stack.extend(back[at].iter().map(|&i| i as usize));
                }
            }
        }
        part
    }

    /// What lies past the boundary edge `a`-`e` of polygon `from`.
    fn cross_link(&self, from: u32, a: V3, e: V3, b: &Build, walls: &Walls) -> Option<Edge> {
        let poly = &self.polys[from as usize];
        let m = mid(a, e);
        // Outward: perpendicular to the edge, away from the polygon.
        let along = sub(e, a);
        let mut out = [along[1], -along[0], 0.0];
        let l = len(out);
        if l < 1e-6 {
            return None;
        }
        out = scale(out, 1.0 / l);
        if dot(out, sub(m, poly.center)) < 0.0 {
            out = scale(out, -1.0);
        }
        let edge = |to: u32, kind| Edge {
            from,
            to,
            a,
            b: e,
            kind,
        };
        let takeoff = add(m, scale(out, -0.28));
        for reach in [b.probe, b.max_gap] {
            let p = add(m, scale(out, reach));
            let Some((to, z)) = self.below(p, m[2] + b.max_jump_up + CROUCH_GAIN, from) else {
                continue;
            };
            let dz = z - m[2];
            let landing = [p[0], p[1], z];
            if reach == b.probe && dz.abs() <= b.step {
                // At a step seam the higher tread is part of the floor.
                let seam = [m[0], m[1], m[2].max(z)];
                if standing_clear(walls, seam)
                    && standing_clear(walls, landing)
                    && crossing_clear(walls, a, e, seam[2])
                {
                    return Some(edge(to, Kind::Walk));
                }
                continue;
            }
            if reach == b.probe && dz < -b.step && -dz <= b.max_drop {
                if standing_clear(walls, m)
                    && standing_clear(walls, landing)
                    && crossing_clear(walls, a, e, m[2])
                {
                    return Some(edge(to, Kind::Drop));
                }
                continue;
            }
            if -dz > b.max_drop {
                continue;
            }
            match JumpArc::new(takeoff, landing).kind(walls, dz <= b.max_jump_up) {
                Some(Kind::CrouchJump) => {
                    return Some(Edge {
                        a: takeoff,
                        b: landing,
                        ..edge(to, Kind::CrouchJump)
                    });
                }
                Some(kind) => return Some(edge(to, kind)),
                None => {}
            }
        }
        None
    }

    /// The highest polygon under `p` whose surface there is at most `top`
    /// high, other than `skip`, with that height.
    fn below(&self, p: V3, top: f32, skip: u32) -> Option<(u32, f32)> {
        self.grid
            .get(&(cell(p[0]), cell(p[1])))?
            .iter()
            .filter(|&&i| i != skip && self.polys[i as usize].contains_xy(p))
            .map(|&i| (i, self.polys[i as usize].z_at(p)))
            .filter(|&(_, z)| z <= top + 1e-4)
            .max_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// The polygon a biped standing at `p` (its origin, up to `above` over
    /// the floor) is on.
    pub fn locate(&self, p: V3, above: f32) -> Option<u32> {
        self.below(p, p[2] + 0.1, u32::MAX)
            .filter(|&(_, z)| p[2] - z <= above)
            .map(|(i, _)| i)
    }

    /// The outgoing edges of polygon `i`.
    pub fn out(&self, i: u32) -> impl Iterator<Item = &Edge> {
        self.out
            .get(i as usize)
            .into_iter()
            .flatten()
            .map(|&e| &self.edges[e as usize])
    }

    /// A\*: the polygons and edges from `start`'s polygon to `goal`'s.
    pub fn corridor(&self, start: u32, goal: u32) -> Option<Vec<u32>> {
        self.corridor_avoiding(start, goal, &|_| false)
    }

    /// [`NavMesh::corridor`] never taking an edge `skip` rules out (one a
    /// bot got stuck on, docs/live/bots/bots.md section 3.2).
    pub fn corridor_avoiding(
        &self,
        start: u32,
        goal: u32,
        skip: &dyn Fn(&Edge) -> bool,
    ) -> Option<Vec<u32>> {
        with_scratch(|search| search.corridor(self, start, goal, |_, e| skip(e)))
    }

    /// Whether [`NavMesh::corridor`] from `start` to `goal` finds one,
    /// answered from `reach` when it holds `start`'s reachable set, and
    /// noting that set in it when a search runs out.
    pub fn reaches(&self, start: u32, goal: u32, reach: &mut Reach) -> bool {
        if reach.from == Some(Reach::key(self, start)) {
            return reach.holds(goal);
        }
        with_scratch(|search| {
            let found = search.corridor(self, start, goal, |_, _| false).is_some();
            if !found {
                reach.note(self, search);
            }
            found
        })
    }

    /// Whether `reach` shows that no path from `from` to `to` exists, with
    /// or without edges skipped: their polygons as [`NavMesh::path_avoiding`]
    /// finds them, and the goal's outside the start's reachable set.
    pub fn ruled_out(&self, reach: &Reach, from: V3, to: V3) -> bool {
        reach.from.is_some()
            && self
                .ends(from, to)
                .is_some_and(|((start, _), (goal, _))| {
                    reach.from == Some(Reach::key(self, start)) && !reach.holds(goal)
                })
    }

    /// [`NavMesh::path`], noting in `reach` the start's reachable set when
    /// the search runs out without a corridor.
    pub fn path_noting(&self, from: V3, to: V3, reach: &mut Reach) -> Option<Vec<Waypoint>> {
        let ((start, lead), (goal, to)) = self.ends(from, to)?;
        let corridor = with_scratch(|search| {
            let corridor = search.corridor(self, start, goal, |_, _| false);
            if corridor.is_none() {
                reach.note(self, search);
            }
            corridor
        })?;
        Some(self.walk(from, to, lead, &corridor))
    }

    fn vehicle_portal(&self, e: &Edge, half_width: f32, height: f32, walls: &Walls) -> Option<V3> {
        let (a, b, cut_a, cut_b) = self.clip(e);
        let width = dist_xy(a, b);
        let clearance_a = if cut_a || self.is_corner(a) {
            half_width
        } else {
            0.0
        };
        let clearance_b = if cut_b || self.is_corner(b) {
            half_width
        } else {
            0.0
        };
        if width <= clearance_a + clearance_b {
            return None;
        }
        let span = sub(b, a);
        let at = add(
            a,
            scale(span, (clearance_a + width - clearance_b) / (2.0 * width)),
        );
        let cross = scale(span, half_width / width);
        for q in [sub(at, cross), at, add(at, cross)] {
            if !walls.clear(add(q, [0.0, 0.0, 0.15]), add(q, [0.0, 0.0, height])) {
                return None;
            }
        }
        Some(at)
    }

    /// Waypoints from `from` to `to`: the funnel over the corridor's
    /// portals. Each waypoint says how it is reached.
    pub fn path(&self, from: V3, to: V3) -> Option<Vec<Waypoint>> {
        self.path_avoiding(from, to, &|_| false)
    }

    /// [`NavMesh::path`] over a corridor that never takes an edge `skip`
    /// rules out. A start off the mesh walks to the nearest polygon first
    /// (jumping when its floor is higher); a goal off it ends at the
    /// nearest point on the mesh ([`NavMesh::nearest`], within [`SNAP`]).
    pub fn path_avoiding(
        &self,
        from: V3,
        to: V3,
        skip: &dyn Fn(&Edge) -> bool,
    ) -> Option<Vec<Waypoint>> {
        let ((start, lead), (goal, to)) = self.ends(from, to)?;
        let corridor = self.corridor_avoiding(start, goal, skip)?;
        Some(self.walk(from, to, lead, &corridor))
    }

    /// The polygons a path from `from` to `to` runs between: the start's
    /// with the point on the mesh to walk to first when `from` is off it,
    /// and the goal's with the point the path ends at.
    #[allow(clippy::type_complexity)]
    fn ends(&self, from: V3, to: V3) -> Option<((u32, Option<V3>), (u32, V3))> {
        let start = match self.locate(from, 1.0) {
            Some(i) => (i, None),
            None => {
                let (i, q) = self.nearest(from, SNAP, SNAP_UP, SNAP_DOWN)?;
                (i, Some(q))
            }
        };
        let goal = match self.locate(to, 1.0) {
            Some(i) => (i, to),
            None => self.nearest(to, SNAP, SNAP_UP, SNAP_DOWN)?,
        };
        Some((start, goal))
    }

    /// The waypoints over `corridor`, led by the walk onto the mesh.
    fn walk(&self, from: V3, to: V3, lead: Option<V3>, corridor: &[u32]) -> Vec<Waypoint> {
        let Some(q) = lead else {
            return funnel(self, from, to, corridor);
        };
        let kind = if q[2] - from[2] > Build::default().step {
            Kind::Jump
        } else {
            Kind::Walk
        };
        let mut path = vec![Waypoint { at: q, kind }];
        path.extend(funnel(self, q, to, corridor));
        path.dedup_by(|b, a| {
            dist_xy(a.at, b.at) < 1e-4 && b.kind == Kind::Walk && !a.kind.traversal()
        });
        path
    }
}

thread_local! {
    /// The A* workspace of the thread's searches.
    static SCRATCH: Cell<Search> = Cell::default();
}

/// Runs `f` on the thread's A* workspace. A skip predicate can itself ask
/// for a corridor: taking the workspace leaves an empty one to such a
/// nested search. Each query is a `nav.query` (crate::timing).
fn with_scratch<T>(f: impl FnOnce(&mut Search) -> T) -> T {
    let _query = crate::timing::span(crate::timing::Stage::NavQuery);
    SCRATCH.with(|slot| {
        let mut search = slot.take();
        let out = f(&mut search);
        slot.set(search);
        out
    })
}

/// What a plain search (no edge skipped) found within reach, kept by a bot
/// between plans: from one start polygon of one mesh, every polygon a
/// search that ran out of polygons reached (`Search::exhausted_from`).
/// A corridor from that polygon, plain or skipping edges, never leaves the
/// set, so a goal outside it fails with no search. A `MapData`'s mesh
/// never changes; the bot clears this with its routes on a new map
/// (`Mind::invalidate_routes`), and the key holds the mesh's address.
#[derive(Clone, Debug, Default)]
pub struct Reach {
    /// The mesh (address, polygon count) and the start polygon.
    from: Option<(usize, usize, u32)>,
    /// One bit per polygon.
    reached: Vec<u64>,
}

impl Reach {
    pub fn clear(&mut self) {
        self.from = None;
    }

    fn key(mesh: &NavMesh, start: u32) -> (usize, usize, u32) {
        (std::ptr::from_ref(mesh).addr(), mesh.polys.len(), start)
    }

    fn holds(&self, i: u32) -> bool {
        self.reached
            .get(i as usize / 64)
            .is_some_and(|w| w & (1 << (i % 64)) != 0)
    }

    fn note(&mut self, mesh: &NavMesh, search: &Search) {
        let Some(start) = search.exhausted_from() else {
            return;
        };
        self.from = Some(Self::key(mesh, start));
        self.reached.clear();
        self.reached.resize(mesh.polys.len().div_ceil(64), 0);
        for &i in search.reached_list() {
            self.reached[i as usize / 64] |= 1 << (i % 64);
        }
    }
}

/// A point to walk to, and how the step that reaches it is taken.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Waypoint {
    pub at: V3,
    pub kind: Kind,
}

/// The simple stupid funnel (Mononen's) over the portals, in XY. A drop or
/// a jump is a corner of its own: the path goes to its edge's nearest
/// point, then on.
fn funnel(mesh: &NavMesh, from: V3, to: V3, corridor: &[u32]) -> Vec<Waypoint> {
    let mut out = Vec::new();
    let mut start = from;
    let mut pending = Kind::Walk;
    let mut run: Vec<(V3, V3)> = Vec::new();
    for &ei in corridor {
        let e = &mesh.edges[ei as usize];
        // Off the wall corners by a body's width.
        let (ea, eb) = mesh.portal(e);
        if e.kind == Kind::Walk {
            let c = mesh.polys[e.from as usize].center;
            // Left and right as seen from inside the polygon, looking out.
            let (l, r) = if cross_xy(c, e.a, e.b) > 0.0 {
                (eb, ea)
            } else {
                (ea, eb)
            };
            run.push((l, r));
            continue;
        }
        // Funnel up to the special edge, aimed at its nearest point.
        let at = closest_on(ea, eb, start);
        let mut approach = pull(start, at, &run);
        if e.kind.traversal() && (pending == Kind::Walk || approach.len() > 1) {
            approach.pop();
        }
        for (k, c) in approach.into_iter().enumerate() {
            out.push(Waypoint {
                at: c,
                kind: if k == 0 { pending } else { Kind::Walk },
            });
        }
        if e.kind.traversal() {
            // The entry is followed by its exact landing. The follower
            // consumes both before looking at another walking waypoint.
            out.push(Waypoint { at, kind: e.kind });
            out.push(Waypoint {
                at: e.b,
                kind: Kind::Walk,
            });
            pending = Kind::Walk;
            start = e.b;
        } else {
            pending = e.kind;
            start = at;
        }
        run.clear();
    }
    let corners = pull(start, to, &run);
    for (k, c) in corners.into_iter().enumerate() {
        out.push(Waypoint {
            at: c,
            kind: if k == 0 { pending } else { Kind::Walk },
        });
    }
    out.dedup_by(|b, a| dist_xy(a.at, b.at) < 1e-4 && b.kind == Kind::Walk && !a.kind.traversal());
    out
}

/// The corners of the shortest XY path from `from` to `to` through the
/// portals `(left, right)`, ending with `to`.
fn pull(from: V3, to: V3, portals: &[(V3, V3)]) -> Vec<V3> {
    // Mononen's triarea2 is the negative of `cross_xy`.
    let tri = |a, b, c| -cross_xy(a, b, c);
    let mut ps: Vec<(V3, V3)> = Vec::with_capacity(portals.len() + 2);
    ps.push((from, from));
    ps.extend_from_slice(portals);
    ps.push((to, to));
    let mut out = Vec::new();
    let (mut apex, mut left, mut right) = (from, from, from);
    let (mut left_i, mut right_i) = (0usize, 0usize);
    let mut i = 1;
    while i < ps.len() {
        let (pl, pr) = ps[i];
        if tri(apex, right, pr) <= 0.0 {
            if dist_xy(apex, right) < 1e-6 || tri(apex, left, pr) > 0.0 {
                right = pr;
                right_i = i;
            } else {
                out.push(left);
                apex = left;
                let apex_i = left_i;
                (left, right) = (apex, apex);
                (left_i, right_i) = (apex_i, apex_i);
                i = apex_i + 1;
                continue;
            }
        }
        if tri(apex, left, pl) >= 0.0 {
            if dist_xy(apex, left) < 1e-6 || tri(apex, right, pl) < 0.0 {
                left = pl;
                left_i = i;
            } else {
                out.push(right);
                apex = right;
                let apex_i = right_i;
                (left, right) = (apex, apex);
                (left_i, right_i) = (apex_i, apex_i);
                i = apex_i + 1;
                continue;
            }
        }
        i += 1;
    }
    out.push(to);
    out
}

/// The point of segment `a`-`b` nearest `p`, in XY (Z interpolated), ends
/// included.
fn closest_xy(a: V3, b: V3, p: V3) -> V3 {
    let ab = sub(b, a);
    let l2 = ab[0] * ab[0] + ab[1] * ab[1];
    if l2 < 1e-12 {
        return a;
    }
    let t = (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / l2).clamp(0.0, 1.0);
    add(a, scale(ab, t))
}

/// The point of segment `a`-`b` nearest `p`, in XY (Z interpolated).
fn closest_on(a: V3, b: V3, p: V3) -> V3 {
    let ab = sub(b, a);
    let l2 = ab[0] * ab[0] + ab[1] * ab[1];
    if l2 < 1e-12 {
        return a;
    }
    let t = (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / l2).clamp(0.05, 0.95);
    add(a, scale(ab, t))
}

// ---- following a path ----

/// What the follower wants this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Steer {
    /// The direction to move, in world XY, unit length or zero.
    pub dir: [f32; 2],
    pub jump: bool,
    pub crouch: bool,
    /// The entry and landing are under control of the traversal.
    pub traversing: bool,
    /// The path is done or lost; plan again.
    pub replan: bool,
}

/// Walks a list of waypoints.
#[derive(Clone, Debug, Default)]
pub struct Follower {
    pub path: Vec<Waypoint>,
    next: usize,
    /// The best distance to the next waypoint so far, and the frame it was
    /// reached: no progress for [`STUCK_FRAMES`] is stuck.
    best: f32,
    best_frame: u64,
    jumped: bool,
    transit: Option<traversal::Transit>,
    /// The goal it was asked for, when the path ends elsewhere (a goal off
    /// the mesh ends at the nearest point on it).
    target: Option<V3>,
}

/// Within this (XY) a waypoint counts as reached...
pub const REACHED: f32 = 0.3;
/// ...unless its floor is this much over the bot: then it has fallen
/// below its path (off a ledge, knocked off a bridge) and plans again.
/// The allowance grows with the XY distance (a ramp climbs).
pub const FELL: f32 = 1.2;
/// Within this of a corner it starts bending toward the next waypoint.
pub const LOOKAHEAD: f32 = 0.8;
/// Frames without getting closer before the follower jumps, then gives up.
pub const STUCK_FRAMES: u64 = 30;

/// A route's pace on a straight walk, a little short of full stick. A
/// named bot travelling with nothing in view lifts it back to full stick
/// (`mind::stride`).
pub(crate) const CRUISE_PACE: f32 = 0.94;

pub(crate) fn approach_pace(distance: f32) -> f32 {
    0.44 + 0.50 * (distance / 1.25).min(1.0)
}

impl Follower {
    pub fn new(path: Vec<Waypoint>, frame: u64) -> Self {
        Follower {
            path,
            next: 0,
            best: f32::INFINITY,
            best_frame: frame,
            jumped: false,
            transit: None,
            target: None,
        }
    }

    /// The same, remembering `goal` as the goal asked for.
    pub fn toward(mut self, goal: V3) -> Self {
        self.target = Some(goal);
        self
    }

    pub fn done(&self) -> bool {
        self.next >= self.path.len()
    }

    /// The goal asked for, else the path's end, if any.
    pub fn goal(&self) -> Option<V3> {
        self.target.or_else(|| self.path.last().map(|w| w.at))
    }

    /// The waypoint it is walking to, if any.
    pub fn waypoint(&self) -> Option<V3> {
        self.path.get(self.next).map(|w| w.at)
    }

    /// The waypoints still ahead, the one it walks to first.
    pub fn ahead(&self) -> &[Waypoint] {
        &self.path[self.next.min(self.path.len())..]
    }

    /// The waypoint it last passed, if any.
    pub fn behind(&self) -> Option<Waypoint> {
        self.next.checked_sub(1).and_then(|i| self.path.get(i)).copied()
    }

    /// A turn to look into before the feet commit to it.
    pub(crate) fn corner(&self, at: V3) -> Option<V3> {
        let (w, next) = (self.path.get(self.next)?, self.path.get(self.next + 1)?);
        if w.kind != Kind::Walk || next.kind != Kind::Walk || dist_xy(w.at, at) > 1.8 {
            return None;
        }
        let a = [w.at[0] - at[0], w.at[1] - at[1]];
        let b = [next.at[0] - w.at[0], next.at[1] - w.at[1]];
        let dot = a[0] * b[0] + a[1] * b[1];
        (dot < 0.91 * a[0].hypot(a[1]) * b[0].hypot(b[1])).then_some(next.at)
    }

    pub(crate) fn committed(&self) -> bool {
        self.transit.is_some_and(|t| t.armed())
    }

    pub(crate) fn crouch_jumping(&self) -> bool {
        self.transit.is_some()
            && self
                .path
                .get(self.next)
                .is_some_and(|w| w.kind == Kind::CrouchJump)
    }

    /// The current waypoint is across an intentional drop or jump. Links
    /// with separate entry and landing points steer their own traversal.
    pub(crate) fn stepping_off(&self) -> bool {
        self.path
            .get(self.next)
            .is_some_and(|w| matches!(w.kind, Kind::Drop | Kind::Jump))
    }

    pub(crate) fn pace(&self, at: V3) -> f32 {
        let Some(w) = self.path.get(self.next) else {
            return 0.0;
        };
        let d = dist_xy(w.at, at);
        if w.kind != Kind::Walk
            || self
                .path
                .get(self.next + 1)
                .is_some_and(|n| n.kind != Kind::Walk)
        {
            1.0
        } else if self.next + 1 == self.path.len() {
            approach_pace(d)
        } else if d < 1.2 && self.corner(at).is_some() {
            0.70 + (CRUISE_PACE - 0.70) * (d / 1.2)
        } else {
            CRUISE_PACE
        }
    }

    pub fn steer(&mut self, at: V3, frame: u64) -> Steer {
        self.steer_with_clearance(at, frame, |_, _| true)
    }

    pub(crate) fn steer_with_clearance(
        &mut self,
        at: V3,
        frame: u64,
        clear: impl FnOnce([f32; 2], f32) -> bool,
    ) -> Steer {
        self.steer_until(at, frame, clear, false)
    }

    pub(crate) fn steer_until(
        &mut self,
        at: V3,
        frame: u64,
        clear: impl FnOnce([f32; 2], f32) -> bool,
        precise_end: bool,
    ) -> Steer {
        while let Some(w) = self.path.get(self.next).copied() {
            if w.kind.traversal() {
                let Some(exit) = self.path.get(self.next + 1).map(|w| w.at) else {
                    return Steer {
                        replan: true,
                        ..Steer::default()
                    };
                };
                if let Some(steer) = traversal::follow(w, exit, at, frame, &mut self.transit) {
                    return steer;
                }
                self.transit = None;
                self.next += 2;
            } else {
                let d = dist_xy(w.at, at);
                if w.at[2] - at[2] > FELL + d {
                    // Below it with no way up from here.
                    return Steer {
                        replan: true,
                        ..Steer::default()
                    };
                }
                if d > REACHED || (precise_end && self.next + 1 == self.path.len()) {
                    break;
                }
                self.next += 1;
            }
            self.best = f32::INFINITY;
            self.best_frame = frame;
            self.jumped = false;
        }
        let Some(w) = self.path.get(self.next).copied() else {
            return Steer {
                replan: true,
                ..Steer::default()
            };
        };
        let d = dist_xy(w.at, at);
        if d < self.best - 0.02 {
            self.best = d;
            self.best_frame = frame;
        }
        let mut s = Steer::default();
        let stalled = frame.saturating_sub(self.best_frame);
        if stalled >= STUCK_FRAMES {
            if self.jumped {
                return Steer {
                    replan: true,
                    ..Steer::default()
                };
            }
            self.jumped = true;
            self.best_frame = frame;
            s.jump = true;
        }
        if w.kind == Kind::Jump && d < 1.0 {
            s.jump = true;
        }
        let mut dir = [
            (w.at[0] - at[0]) / d.max(1e-6),
            (w.at[1] - at[1]) / d.max(1e-6),
        ];
        // Nearing a corner of a walk with more walk after it: bend toward
        // the next leg, so the turn is a curve, not a stop and a pivot.
        // Never into a jump or a drop: those start at their edge.
        if let Some(n) = self.path.get(self.next + 1)
            && w.kind == Kind::Walk
            && n.kind == Kind::Walk
            && d < LOOKAHEAD
        {
            let dn = dist_xy(n.at, at).max(1e-6);
            let to_n = [(n.at[0] - at[0]) / dn, (n.at[1] - at[1]) / dn];
            let t = 0.5 * (1.0 - d / LOOKAHEAD);
            let b = [
                dir[0] * (1.0 - t) + to_n[0] * t,
                dir[1] * (1.0 - t) + to_n[1] * t,
            ];
            let bl = (b[0] * b[0] + b[1] * b[1]).sqrt();
            if bl > 1e-3 {
                let bend = [b[0] / bl, b[1] / bl];
                if clear(bend, d) {
                    dir = bend;
                }
            }
        }
        s.dir = dir;
        s
    }
}

// ---- the file ----

/// The cache file's first bytes and version.
pub const MAGIC: &[u8; 4] = b"H2NV";
pub const VERSION: u32 = 3;

/// A polygon's flag byte in the file: out of the map.
const FLAG_OUT_OF_MAP: u8 = 1;

impl NavMesh {
    /// Our format: magic, version, then the polygons (vertex count, the
    /// vertices and a flag byte, bit 0 out of the map) and the edges, all
    /// little-endian.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut o = Vec::new();
        o.extend_from_slice(MAGIC);
        o.extend_from_slice(&VERSION.to_le_bytes());
        o.extend_from_slice(&(self.polys.len() as u32).to_le_bytes());
        let v3 =
            |o: &mut Vec<u8>, v: V3| v.iter().for_each(|f| o.extend_from_slice(&f.to_le_bytes()));
        for (i, p) in self.polys.iter().enumerate() {
            o.extend_from_slice(&(p.verts.len() as u32).to_le_bytes());
            p.verts.iter().for_each(|v| v3(&mut o, *v));
            o.push(if self.in_map(i as u32) { 0 } else { FLAG_OUT_OF_MAP });
        }
        o.extend_from_slice(&(self.edges.len() as u32).to_le_bytes());
        for e in &self.edges {
            o.extend_from_slice(&e.from.to_le_bytes());
            o.extend_from_slice(&e.to.to_le_bytes());
            v3(&mut o, e.a);
            v3(&mut o, e.b);
            o.push(e.kind as u8);
        }
        o
    }

    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        let mut r = Reader { b, at: 0 };
        if r.take(4)? != MAGIC || r.u32()? != VERSION {
            return None;
        }
        let n = r.u32()? as usize;
        let mut polys = Vec::with_capacity(n.min(1 << 20));
        let mut out_of_map = Vec::with_capacity(n.min(1 << 20));
        for _ in 0..n {
            let k = r.u32()? as usize;
            let mut verts = Vec::with_capacity(k.min(1 << 10));
            for _ in 0..k {
                verts.push(r.v3()?);
            }
            if verts.len() < 3 {
                return None;
            }
            polys.push(Poly::new(verts));
            let flags = r.take(1)?[0];
            if flags & !FLAG_OUT_OF_MAP != 0 {
                return None;
            }
            out_of_map.push(flags & FLAG_OUT_OF_MAP != 0);
        }
        let m = r.u32()? as usize;
        let mut edges = Vec::with_capacity(m.min(1 << 20));
        for _ in 0..m {
            let (from, to) = (r.u32()?, r.u32()?);
            let (a, b) = (r.v3()?, r.v3()?);
            let kind = match r.take(1)?[0] {
                0 => Kind::Walk,
                1 => Kind::Drop,
                2 => Kind::Jump,
                3 => Kind::CrouchJump,
                4 => Kind::Teleporter,
                5 => Kind::Lift,
                6 => Kind::Elevator,
                _ => return None,
            };
            if from as usize >= n || to as usize >= n {
                return None;
            }
            edges.push(Edge {
                from,
                to,
                a,
                b,
                kind,
            });
        }
        (r.at == b.len()).then(|| {
            let mut mesh = NavMesh::new(polys, edges);
            mesh.set_out_of_map(out_of_map);
            mesh
        })
    }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}
impl Reader<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let s = self.b.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(s)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn v3(&mut self) -> Option<V3> {
        let mut v = [0.0; 3];
        for f in &mut v {
            *f = f32::from_bits(self.u32()?);
        }
        Some(v)
    }
}

#[cfg(test)]
mod tests;
