//! The faces of the live hulls ([`crate::hulls`]), each a convex polygon with
//! a key that goes stale when its hull goes.
//!
//! [`crate::hulls::publish`] hands the set here. Every hull's planes become
//! face polygons ([`crate::hulls::faces`]); each face holds a slot and the
//! slot's generation. The key is `KEY_TYPE << 29 | generation << 18 | slot`
//! (generation 10 bits, slot 18 bits, bit 28 clear). A hull identical to one
//! already held keeps its slots, so its keys do not change; a hull that went frees its slots and bumps their
//! generation, so a key still held for it answers [`Lookup::Stale`], even
//! when a new hull takes the slot.
//!
//! A terrain patch's triangles ([`crate::patches`]) are keys of the same type
//! with [`PATCH_BIT`] set: `KEY_TYPE << 29 | 1 << 28 | slot << 20 |
//! generation << 13 | cell << 1 | triangle` (slot 8 bits, generation 7, cell 12,
//! triangle 1). [`overlapping`], [`along`] and [`face`] use the published
//! set's indexed surface without storing one polygon per terrain face.
//!
//! Not retail: float math, run only when there are hulls or patches.

use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::hulls::Hull;
use crate::patches::{self, Set};

mod index;

/// One face of a hull: a convex polygon on one plane.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    /// Corners, counter-clockwise seen from outside the hull, so
    /// `(r1 - r0) x (r2 - r0)` points along the plane's normal.
    pub ring: Vec<[f32; 3]>,
    /// `[nx, ny, nz, d]`, unit normal, `n . p = d`, facing out of the hull.
    pub plane: [f32; 4],
    /// The ring's box.
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl Face {
    /// No corners: a buffer for [`face_into`] to fill.
    pub const fn empty() -> Self {
        Face { ring: Vec::new(), plane: [0.0; 4], min: [0.0; 3], max: [0.0; 3] }
    }
}

/// The key's type bits (`key >> 29`). Retail emits 1 to 5.
pub const KEY_TYPE: u32 = 6;
/// Faces held at once: the slot is 18 bits.
pub const MAX_FACES: usize = 1 << SLOT_BITS;
const SLOT_BITS: u32 = 18;
const SLOT_MASK: u32 = (1 << SLOT_BITS) - 1;
/// Corners a face holds; a larger ring is cut into fans of this many.
pub const MAX_RING: usize = 8;

const GENERATION_MASK: u16 = 0x03ff;

/// Set in a type 6 key that names a patch triangle, clear in a hull face's.
pub const PATCH_BIT: u32 = 1 << 28;

/// The most keys one query writes: hull faces first, patch keys filling what
/// is left, the rest counted in [`Stats::clipped`]. The level's key merge is a
/// linear scan, so a query that grows without bound costs the guest squared.
pub const MAX_QUERY_KEYS: usize = 2048;

/// The key of the face in `slot` (18 bits kept) at `generation` (10 bits
/// kept).
pub fn key(slot: u32, generation: u16) -> u32 {
    KEY_TYPE << 29 | u32::from(generation & GENERATION_MASK) << SLOT_BITS | slot & SLOT_MASK
}

/// The slot and generation of a hull face's key (type [`KEY_TYPE`], [`PATCH_BIT`]
/// clear), or none.
pub fn decode(key: u32) -> Option<(u32, u16)> {
    (key >> 29 == KEY_TYPE && key & PATCH_BIT == 0)
        .then(|| (key & SLOT_MASK, ((key >> SLOT_BITS) & u32::from(GENERATION_MASK)) as u16))
}

/// The key of a patch triangle: `slot` and `generation` (7 bits kept) of the
/// patch, `cell` `r * 64 + c` (12 bits), `triangle` (0, or a planar cell's
/// whole quad; 1).
pub fn patch_key(slot: u8, generation: u8, cell: u16, triangle: u8) -> u32 {
    KEY_TYPE << 29
        | PATCH_BIT
        | u32::from(slot) << 20
        | u32::from(generation & 0x7f) << 13
        | u32::from(cell & 0xfff) << 1
        | u32::from(triangle & 1)
}

/// The slot, generation, cell and triangle of a patch triangle's key, or none.
pub fn decode_patch(key: u32) -> Option<(u8, u8, u16, u8)> {
    (key >> 29 == KEY_TYPE && key & PATCH_BIT != 0).then_some((
            (key >> 20) as u8,
            ((key >> 13) & 0x7f) as u8,
            ((key >> 1) & 0xfff) as u16,
            (key & 1) as u8,
    ))
}

/// What a key answers.
#[derive(Clone, Debug, PartialEq)]
pub enum Lookup {
    Live(Face),
    /// Its hull is gone, or the key is not one of ours.
    Stale,
}

/// What the faces have done, cumulative but for `faces` and `dropped`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Faces held now.
    pub faces: u32,
    /// [`overlapping`] and [`along`] calls.
    pub queries: u64,
    /// Keys those calls wrote, hull and patch.
    pub keys: u64,
    /// Of those, the patch triangles'.
    pub patch_keys: u64,
    /// Patch keys the calls left out for [`MAX_QUERY_KEYS`].
    pub clipped: u64,
    /// [`face`] calls that found a live face.
    pub children: u64,
    /// [`face`] calls that found none.
    pub stale: u64,
    /// Faces of the last publish that did not fit [`MAX_FACES`].
    pub dropped: u32,
    /// Level filter passes handed back to the guest with a face live
    /// ([`note_declined`]): that tick's live keys are missing.
    pub declined: u64,
}

struct Slot {
    face: Option<Face>,
    generation: u16,
}

struct Held {
    /// The planes' bits: what makes a hull the same hull.
    planes: Vec<[u32; 4]>,
    slots: Vec<u32>,
    /// Faces the hull has, held or not.
    total: usize,
}

struct State {
    slots: Vec<Slot>,
    index: index::Index,
    free: BTreeSet<u32>,
    held: Vec<Held>,
    stats: Stats,
}

impl State {
    const fn new() -> Self {
        State {
            slots: Vec::new(),
            index: index::Index::new(),
            free: BTreeSet::new(),
            held: Vec::new(),
            stats: Stats {
                faces: 0,
                queries: 0,
                keys: 0,
                patch_keys: 0,
                clipped: 0,
                children: 0,
                stale: 0,
                dropped: 0,
                declined: 0,
            },
        }
    }

    fn publish(&mut self, hulls: &[Hull]) {
        let bits =
            |h: &Hull| -> Vec<[u32; 4]> { h.planes.iter().map(|p| p.map(f32::to_bits)).collect() };
        let old = std::mem::take(&mut self.held);
        let mut by_planes: HashMap<Vec<[u32; 4]>, Vec<usize>> = HashMap::new();
        for (i, h) in old.iter().enumerate().rev() {
            by_planes.entry(h.planes.clone()).or_default().push(i);
        }
        let mut old: Vec<Option<Held>> = old.into_iter().map(Some).collect();
        let mut kept = Vec::with_capacity(hulls.len());
        let mut fresh = Vec::new();
        for hull in hulls {
            let planes = bits(hull);
            match by_planes.get_mut(&planes).and_then(Vec::pop) {
                Some(i) => kept.push(old[i].take().expect("claimed once")),
                None => fresh.push((hull, planes)),
            }
        }
        for gone in old.into_iter().flatten() {
            for slot in gone.slots {
                let s = &mut self.slots[slot as usize];
                s.face = None;
                s.generation = (s.generation + 1) & GENERATION_MASK;
                self.free.insert(slot);
            }
        }
        for (hull, planes) in fresh {
            let faces = crate::hulls::faces(hull);
            let total = faces.len();
            let mut slots = Vec::with_capacity(total);
            for face in faces {
                match self.allocate() {
                    Some(slot) => {
                        self.slots[slot as usize].face = Some(face);
                        slots.push(slot);
                    }
                    None => break,
                }
            }
            kept.push(Held {
                planes,
                slots,
                total,
            });
        }
        self.stats.faces = kept.iter().map(|h| h.slots.len() as u32).sum();
        self.stats.dropped = kept.iter().map(|h| (h.total - h.slots.len()) as u32).sum();
        self.held = kept;
        self.index.rebuild(&self.slots);
    }

    fn allocate(&mut self) -> Option<u32> {
        if let Some(slot) = self.free.pop_first() {
            return Some(slot);
        }
        if self.slots.len() >= MAX_FACES {
            return None;
        }
        self.slots.push(Slot {
            face: None,
            generation: 0,
        });
        Some((self.slots.len() - 1) as u32)
    }

    fn overlapping(&mut self, min: [f32; 3], max: [f32; 3], out: &mut Vec<u32>) {
        let before = out.len();
        self.index.query(&self.slots, min, max, out);
        self.stats.queries += 1;
        self.stats.keys += (out.len() - before) as u64;
    }

    /// The patch triangles of `set` that `track` (or, with none, the box
    /// `min..=max`) meets, after the hull faces already written from `before`.
    /// Hull faces keep their place; patch keys fill what [`MAX_QUERY_KEYS`]
    /// leaves.
    fn patches_into(
        &mut self,
        set: Option<&Set>,
        min: [f32; 3],
        max: [f32; 3],
        track: Option<([f32; 3], [f32; 3], f32)>,
        before: usize,
        out: &mut Vec<u32>,
    ) {
        let Some(set) = set else { return };
        let cap = MAX_QUERY_KEYS.saturating_sub(out.len() - before);
        let mut found = Vec::new();
        let clipped = match track {
            Some((from, to, radius)) => patches::along(set, from, to, radius, cap, &mut found),
            None => patches::in_box(set, min, max, cap, &mut found),
        };
        out.extend(found.iter().map(|&(s, g, c, t)| patch_key(s, g, c, t)));
        self.stats.keys += found.len() as u64;
        self.stats.patch_keys += found.len() as u64;
        self.stats.clipped += clipped as u64;
    }

    /// [`State::overlapping`] and then the patch triangles under the box.
    fn query(&mut self, set: Option<&Set>, min: [f32; 3], max: [f32; 3], out: &mut Vec<u32>) {
        let before = out.len();
        self.overlapping(min, max, out);
        self.patches_into(set, min, max, None, before, out);
    }

    /// [`State::overlapping`] over the track's box, then the patch cells along
    /// the track.
    fn query_along(
        &mut self,
        set: Option<&Set>,
        from: [f32; 3],
        to: [f32; 3],
        radius: f32,
        out: &mut Vec<u32>,
    ) {
        let before = out.len();
        let min = std::array::from_fn(|k| from[k].min(to[k]) - radius);
        let max = std::array::from_fn(|k| from[k].max(to[k]) + radius);
        self.overlapping(min, max, out);
        self.patches_into(set, min, max, Some((from, to, radius)), before, out);
    }

    /// What `key` answers: a hull key from the held faces, a patch key from `set`.
    fn face_in(&mut self, set: Option<&Set>, key: u32) -> Lookup {
        let mut out = Face::empty();
        if self.lookup(set, key, Some(&mut out)) { Lookup::Live(out) } else { Lookup::Stale }
    }

    #[cfg(test)]
    fn face(&mut self, key: u32) -> Lookup {
        self.face_in(None, key)
    }

    /// [`State::face_in`] with the face built, or not built (`out` none):
    /// a hull key from the held faces, a patch key from `set`. Whether it
    /// is live, counted as a child or stale either way.
    fn lookup(&mut self, set: Option<&Set>, key: u32, out: Option<&mut Face>) -> bool {
        let live = match decode_patch(key) {
            Some((slot, generation, cell, triangle)) => set.is_some_and(|s| match out {
                Some(out) => patches::face_into(s, slot, generation, cell, triangle, out),
                None => patches::is_face(s, slot, generation, cell, triangle),
            }),
            None => {
                let held = decode(key).and_then(|(slot, generation)| {
                    let s = self.slots.get(slot as usize)?;
                    (s.generation == generation).then_some(s.face.as_ref()).flatten()
                });
                match (held, out) {
                    (Some(face), Some(out)) => {
                        out.clone_from(face);
                        true
                    }
                    (held, _) => held.is_some(),
                }
            }
        };
        if live {
            self.stats.children += 1;
        } else {
            self.stats.stale += 1;
        }
        live
    }
}

static STATE: Mutex<State> = Mutex::new(State::new());
static BODIES: AtomicBool = AtomicBool::new(false);
static ANY: AtomicBool = AtomicBool::new(false);

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Replaces the held faces with those of `hulls`. A hull identical (bitwise
/// planes) to one held keeps its slots and generations; one that went frees
/// its slots and bumps their generation; faces past [`MAX_FACES`] are not
/// held and are counted in [`Stats::dropped`].
pub fn publish(hulls: &[Hull]) {
    let mut s = state();
    s.publish(hulls);
    ANY.store(s.stats.faces > 0, Ordering::Release);
}

/// Whether a face is held, a hull's or a published patch's: two atomic loads,
/// no lock. The level's filter pass asks before it reads anything.
pub fn any() -> bool {
    ANY.load(Ordering::Acquire) || patches::any()
}

/// A level filter pass was handed back to the guest with a face live.
pub fn note_declined() {
    state().stats.declined += 1;
}

/// Appends to `out` the keys of the faces whose box meets `min..=max`:
/// hull faces, then the patch triangles under the box ([`patches::in_box`]),
/// each group ascending. Hull faces are all written; patch keys stop when the
/// query holds [`MAX_QUERY_KEYS`] keys, the rest counted in [`Stats::clipped`].
pub fn overlapping(min: [f32; 3], max: [f32; 3], out: &mut Vec<u32>) {
    let set = patches::current();
    state().query(set.as_deref(), min, max, out);
}

/// [`overlapping`] for a ray from `from` to `to` thickened by `radius`: hull
/// faces by the track's box, patch cells by the grid walk
/// ([`patches::along`]), not the box's whole area.
pub fn along(from: [f32; 3], to: [f32; 3], radius: f32, out: &mut Vec<u32>) {
    let set = patches::current();
    state().query_along(set.as_deref(), from, to, radius, out);
}

/// What `key` answers now: a patch key from the published set, any other from
/// the held hull faces.
pub fn face(key: u32) -> Lookup {
    let set = patches::current();
    state().face_in(set.as_deref(), key)
}

/// [`face`] into `out`, reusing its ring's allocation: whether the key is
/// live (`out` unspecified when not). Counted as [`face`] counts.
pub fn face_into(key: u32, out: &mut Face) -> bool {
    let set = patches::current();
    state().lookup(set.as_deref(), key, Some(out))
}

/// Whether [`face`] answers [`Lookup::Live`] for `key`, with no face built.
/// Counted as [`face`] counts.
pub fn is_live(key: u32) -> bool {
    let set = patches::current();
    state().lookup(set.as_deref(), key, None)
}

/// The collision world's installer says it reads the faces' bodies.
pub fn register_bodies() {
    BODIES.store(true, Ordering::Release);
}

/// Whether anything reads the faces ([`register_bodies`] ran).
pub fn bodies() -> bool {
    BODIES.load(Ordering::Acquire)
}

/// What the faces have done.
pub fn stats() -> Stats {
    state().stats
}

type V3 = [f64; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length(a: V3) -> f64 {
    dot(a, a).sqrt()
}

fn at(o: V3, d: V3, t: f64) -> V3 {
    [o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t]
}

/// The polygon of `hull`'s plane `i`, or none: a large quad on the plane
/// clipped by every other plane, counter-clockwise seen from outside.
fn polygon(planes: &[Option<(V3, f64)>], raw: &[[f32; 4]], i: usize) -> Option<Vec<V3>> {
    const BIG: f64 = 1e6;
    const INSIDE: f64 = 1e-7;
    let (n, d) = planes[i]?;
    let axis = (0..3)
        .min_by(|&a, &b| n[a].abs().total_cmp(&n[b].abs()))
        .unwrap_or(0);
    let mut e = [0.0; 3];
    e[axis] = 1.0;
    let c = cross(n, e);
    let u = c.map(|x| x / length(c));
    let v = cross(n, u);
    let o = [n[0] * d, n[1] * d, n[2] * d];
    // u x v = n, so (-,-) (+,-) (+,+) (-,+) turns counter-clockwise about n.
    let corner = |a: f64, b: f64| at(at(o, u, a * BIG), v, b * BIG);
    let mut ring = vec![
        corner(-1.0, -1.0),
        corner(1.0, -1.0),
        corner(1.0, 1.0),
        corner(-1.0, 1.0),
    ];
    for (j, other) in planes.iter().enumerate() {
        let Some((m, e)) = *other else { continue };
        if j == i {
            continue;
        }
        if raw[j] == raw[i] {
            // The same plane twice: the first keeps the face.
            if j < i {
                return None;
            }
            continue;
        }
        let side = |p: V3| dot(m, p) - e;
        let mut next = Vec::with_capacity(ring.len() + 1);
        for k in 0..ring.len() {
            let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
            let (sa, sb) = (side(a), side(b));
            if sa <= INSIDE {
                next.push(a);
            }
            if (sa <= INSIDE) != (sb <= INSIDE) {
                next.push(at(a, sub(b, a), sa / (sa - sb)));
            }
        }
        ring = next;
        if ring.len() < 3 {
            return None;
        }
    }
    // Drop repeated and collinear corners.
    loop {
        let n = ring.len();
        if n < 3 {
            return None;
        }
        let drop = (0..n).find(|&k| {
            let (p, q, r) = (ring[(k + n - 1) % n], ring[k], ring[(k + 1) % n]);
            length(sub(q, p)) < 1e-6 || length(cross(sub(q, p), sub(r, q))) < 1e-9
        });
        match drop {
            Some(k) => {
                ring.remove(k);
            }
            None => break,
        }
    }
    let mut twice_area = [0.0; 3];
    for k in 0..ring.len() {
        let w = cross(ring[k], ring[(k + 1) % ring.len()]);
        for a in 0..3 {
            twice_area[a] += w[a];
        }
    }
    (dot(twice_area, n) > 1e-8).then_some(ring)
}

/// The faces of one hull ([`crate::hulls::faces`]).
pub(crate) fn faces_of(hull: &Hull) -> Vec<Face> {
    let planes: Vec<Option<(V3, f64)>> = hull
        .planes
        .iter()
        .map(|p| {
            let n = [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])];
            let len = length(n);
            (len.is_finite() && len > 1e-9).then(|| (n.map(|x| x / len), f64::from(p[3]) / len))
        })
        .collect();
    let mut out = Vec::new();
    for i in 0..planes.len() {
        let (Some(ring), Some((n, d))) = (polygon(&planes, &hull.planes, i), planes[i]) else {
            continue;
        };
        let ring: Vec<[f32; 3]> = ring
            .iter()
            .map(|p| [p[0] as f32, p[1] as f32, p[2] as f32])
            .collect();
        let plane = [n[0] as f32, n[1] as f32, n[2] as f32, d as f32];
        let mut start = 1;
        loop {
            let end = (start + MAX_RING - 1).min(ring.len());
            let piece: Vec<[f32; 3]> = std::iter::once(ring[0])
                .chain(ring[start..end].iter().copied())
                .collect();
            out.push(face_of(piece, plane));
            if end == ring.len() {
                break;
            }
            start += MAX_RING - 2;
        }
    }
    out
}

fn face_of(ring: Vec<[f32; 3]>, plane: [f32; 4]) -> Face {
    let mut min = ring[0];
    let mut max = ring[0];
    for p in &ring {
        for a in 0..3 {
            min[a] = min[a].min(p[a]);
            max[a] = max[a].max(p[a]);
        }
    }
    Face {
        ring,
        plane,
        min,
        max,
    }
}

#[cfg(test)]
mod tests;
