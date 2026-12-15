//! Whole collision query (entry J). All marks and result bytes are planned in
//! private storage before any is written. The installed entry ([`query`])
//! and the agent's read-only trace use the same walk.
use sim_collision::{hulls::HullHit, live_floor};
#[cfg(test)]
use sim_collision::hulls::Hull;
#[cfg(test)]
use sim_collision::patches::Set as PatchSet;
use sim_collision::{Hit, Outcome, Segment};
use sim_collision::bsp::NONE;
use crate::bsp::{Read, consts};
use crate::preflight::CollisionMemory;
use sim_collision::{Bail, Bsp, CollisionWorld, GuestRead, layout};
use runtime::CpuAbi;
use sim_core::det::{Fp, X87};
use std::cmp::Ordering;
use std::sync::Arc;

mod batch;
pub use batch::{Trace, trace_batch};
mod clusters;
mod guards;
pub(super) use guards::Guard;
mod native;
mod relocate;
pub use native::{Prediction, query};

const SEGMENT_BSP: u32 = 0x004e_0340;
const BREAKABLES: u32 = 0x004e_d280;
const SEGMENT_LIMIT: u32 = 0x0044_aed4;
const DEFAULT_MATERIAL: u32 = 0x0047_d8e0;
const BSP_SIDES: u32 = 3 << 23;
const FIRST_HIT: u32 = 1 << 28;
const RELOCATE: u32 = 1 << 29;
/// The flags' pathfinding bit: the caller wants ground the AI can name a
/// sector for, so the instance filter `0x1689b0` passes every placement the
/// pathfinding data has no row for (`instance::accepts`). The image's one
/// constant with it is `0x84000d`, the flags of the three place lookups
/// (`0xdf880`, `0xf1070`, `0x26d100`) and of five biped probes.
const PATHFINDING: u32 = 1 << 18;
/// What the cast beneath a live hit leaves out: liquids, objects (bit 3 and
/// the type bits J adds for it) and the relocation.
const BENEATH_OFF: u32 = 2 | 8 | 0x1fff0 | RELOCATE;
/// How far above a live hit the cast beneath it starts, so a level surface
/// the live one lies on is in front of the start, not behind it.
const BENEATH_LIFT: f32 = 1.0 / 64.0;
/// How far down the cast beneath a live hit reaches: the span of a patch's
/// samples (`u16::MAX / Z_UNITS`, a hair under 128 wu), the most a patch's
/// surface can stand above the lowest height it can hold.
const BENEATH_REACH: f32 = 128.0;
const RECORD_SIZE: usize = 0x5c;

#[derive(Clone, Copy, Debug)]
pub struct Location {
    pub leaf: u32,
    pub cluster: i16,
    pub bsp: i16,
}

#[derive(Clone, Debug)]
pub struct QueryResult {
    pub hit_type: u32,
    pub fraction: u32,
    pub position: [u32; 3],
    pub locations: [Location; 2],
    pub plane: Option<[u32; 4]>,
    pub material: Option<u16>,
    pub cluster_epoch: Option<u32>,
    pub instance_epoch: Option<u32>,
    pub object_epoch: Option<u32>,
    pub cluster_marks: Vec<u32>,
    pub instance_marks: Vec<u32>,
    pub object_marks: Vec<u32>,
}

#[derive(Clone, Copy)]
struct Ray {
    start: [u32; 3],
    delta: [u32; 3],
    flags: u32,
    ignore: [u32; 2],
}

impl Ray {
    fn filter(self) -> u32 {
        (self.flags >> 23) & 63
    }

    fn position(self, env: &mut Env, fraction: u32) -> Result<[u32; 3], Bail> {
        let pos = std::array::from_fn(|i| {
            let d = env.fp.mul(self.delta[i], fraction);
            env.fp.add(d, self.start[i])
        });
        env.exact()?;
        Ok(pos)
    }
}

/// J's floating-point state: its SSE work on [`Fp::guest`] under the
/// caller's MXCSR, its x87 work on [`X87`] under the caller's control
/// word. Every operand runs as the guest's instructions do; the flags they
/// raise go to the CPU when the plan commits.
pub(super) struct Env {
    pub(super) fp: Fp,
    pub(super) x87: X87,
}

impl Env {
    fn new(cpu: &CpuAbi) -> Self {
        Self {
            fp: Fp::guest(cpu.mxcsr),
            x87: X87::new(cpu.x87.control),
        }
    }

    /// Only an unmasked exception, which [`super::vector_env`] excludes,
    /// leaves the model.
    pub(super) fn exact(&self) -> Result<(), Bail> {
        if self.fp.exact() { Ok(()) } else { Err(Bail::Env) }
    }

    /// The guest's MXCSR so far.
    pub(super) fn mxcsr(&self) -> u32 {
        self.fp.mxcsr().unwrap_or_default()
    }

    /// Fold in the flags a sub-entry raised: `mxcsr` its MXCSR after the
    /// call, `x87` its x87 exception flags.
    pub(super) fn absorb(&mut self, mxcsr: u32, x87: u16) {
        self.fp.raise(mxcsr & 0x3f);
        self.x87.raise_bits(x87);
    }

    /// Entry C's walk (`0x1de630`) under this state.
    pub(super) fn vector_test(
        &mut self,
        b: &Bsp,
        g: &impl GuestRead,
        q: &Segment,
        t1: u32,
    ) -> Result<Outcome, Bail> {
        let mxcsr = self.mxcsr();
        let out = b.vector_test_under(mxcsr, self.x87.control(), g, q, 0, 0, t1)?;
        self.absorb(out.mxcsr.unwrap_or(mxcsr), out.x87_flags);
        Ok(out)
    }
}

struct Record([u8; RECORD_SIZE]);

impl Record {
    fn store(&mut self, offset: u32, bytes: &[u8]) {
        self.0[offset as usize..offset as usize + bytes.len()].copy_from_slice(bytes);
    }

    fn word(&self, offset: usize) -> u32 {
        u32::from_le_bytes(self.0[offset..offset + 4].try_into().unwrap())
    }

    fn half(&self, offset: usize) -> u16 {
        u16::from_le_bytes(self.0[offset..offset + 2].try_into().unwrap())
    }

    fn put(&mut self, offset: u32, value: u32) {
        self.store(offset, &value.to_le_bytes());
    }

    fn put_location(&mut self, offset: u32, loc: Location) {
        self.put(offset, loc.leaf);
        self.store(offset + 4, &loc.cluster.to_le_bytes());
        self.store(offset + 6, &loc.bsp.to_le_bytes());
    }

    fn location(&self, offset: usize) -> Location {
        Location {
            leaf: self.word(offset),
            cluster: self.half(offset + 4) as i16,
            bsp: self.half(offset + 6) as i16,
        }
    }

    fn plane(&self) -> [u32; 4] {
        std::array::from_fn(|i| self.word(0x28 + 4 * i))
    }

    /// `0 - x` per word (`subss`) when flipped.
    fn put_plane(&mut self, env: &mut Env, p: [u32; 4], flip: bool) -> Result<(), Bail> {
        for (i, x) in p.into_iter().enumerate() {
            let x = if flip { env.fp.sub(0, x) } else { x };
            self.put(0x28 + 4 * i as u32, x);
        }
        env.exact()
    }

    /// A hit on the structure BSP `b`. On a wide BSP
    /// (docs/engine/wide-geometry.md) the record holds what a live hull's
    /// hit holds ([`Self::write_extra`]): the fraction, the surface's
    /// material, the crossed plane from the BSP's own planes, and no leaf,
    /// surface or plane word (`+0x4c`, `+0x50` none, `+0x54` 0, `+0x5a`
    /// none), with the surface's flags and breakable index (`+0x58`,
    /// `+0x59`) as on a guest BSP, so a pane breaks
    /// (docs/engine/wide-geometry.md, "Glass"). Its ids go in a [`Pending`].
    fn structure_hit(
        &mut self,
        env: &mut Env,
        g: &impl GuestRead,
        structure: u32,
        b: &Bsp,
        h: Hit,
    ) -> Result<(), Bail> {
        let material = match h.material as i16 {
            -1 => DEFAULT_MATERIAL,
            n if n >= 0 => g
                .u32(structure.wrapping_add(0x10))?
                .wrapping_add(n as u32 * 20 + 8),
            _ => return Err(Bail::Data),
        };
        self.put(0, 1);
        self.put(4, h.fraction);
        self.store(0x24, &g.u16(material)?.to_le_bytes());
        self.put_plane(env, crate::bsp::crossed_plane(g, b, &h)?, h.flip)?;
        if b.is_wide() {
            self.put(0x4c, NONE);
            self.put(0x50, NONE);
            self.put(0x54, 0);
            self.store(0x58, &[h.flags, h.breakable]);
            self.store(0x5a, &0xffffu16.to_le_bytes());
            return Ok(());
        }
        self.put(0x4c, h.leaf);
        self.put(0x50, h.surface);
        self.put(0x54, h.plane);
        self.store(0x58, &[h.flags, h.breakable]);
        self.store(0x5a, &h.material.to_le_bytes());
        Ok(())
    }

    /// An extra hit as a structure hit with no surface: type 1, the
    /// fraction, `material` (the default's), the plane, no leaf or surface,
    /// and none of the words a liquid, an instance or an object farther
    /// along the segment left (`+0x38`, `+0x3c`, `+0x40`).
    fn write_extra(&mut self, hit: &HullHit, material: u16) {
        self.put(0, 1);
        self.put(4, hit.fraction.to_bits());
        self.store(0x24, &material.to_le_bytes());
        for (i, x) in hit.plane.into_iter().enumerate() {
            self.put(0x28 + 4 * i as u32, x.to_bits());
        }
        for offset in [0x38, 0x3c, 0x40] {
            self.put(offset, NONE);
        }
        self.put(0x4c, NONE);
        self.put(0x50, NONE);
        self.put(0x54, 0);
        self.store(0x58, &[0, 0]);
        self.store(0x5a, &0xffffu16.to_le_bytes());
    }

    /// The pathfinding keys of `level`'s hit, taken by a live hit that lies
    /// over it: the instance placement (`+0x3c`) and the surface (`+0x50`),
    /// the two words `0x1fa3a0` names a sector from when the hit is on no
    /// object. Whether `level` hit.
    fn carry_keys(&mut self, level: &Record) -> bool {
        if level.word(0) == 0 {
            return false;
        }
        self.put(0x3c, level.word(0x3c));
        self.put(0x50, level.word(0x50));
        true
    }

    // Only the surface changes. Unmatched hits inside a managed strip
    // must not borrow a key from a different storey.
    fn bind_floor(&mut self, floors: &[live_floor::Floor], hit: live_floor::Hit) -> bool {
        let point = std::array::from_fn(|i| f32::from_bits(self.word(8 + 4 * i)));
        let mut managed = false;
        for floor in floors {
            if floor.matches(hit, point) {
                self.put(0x50, u32::from(floor.surface));
                return true;
            }
            managed |= floor.contains_xy(point);
        }
        managed
    }

    fn set_position(&mut self, pos: [u32; 3]) {
        for (i, x) in pos.into_iter().enumerate() {
            self.put(8 + i as u32 * 4, x);
        }
    }
}

// Keep the winning source until the guest's position arithmetic finishes.
struct Extra {
    hit: live_floor::Hit,
    snapshot: Option<Arc<live_floor::Snapshot>>,
}

fn extra_hit(g: &impl GuestRead, ray: &Ray, record: &mut Record) -> Result<Option<Extra>, Bail> {
    let hulls = sim_collision::hulls::current();
    let patches = sim_collision::patches::current();
    if hulls.is_none() && patches.is_none() {
        return Ok(None);
    }
    let Some(hit) = live_floor::nearest(
        hulls.as_deref().map(Vec::as_slice),
        patches.as_deref(),
        ray.start.map(f32::from_bits),
        ray.delta.map(f32::from_bits),
        f32::from_bits(record.word(4)),
    ) else {
        return Ok(None);
    };
    record.write_extra(&hit.1, g.u16(DEFAULT_MATERIAL)?);
    let snapshot = hulls.as_ref().zip(patches.as_ref()).and_then(|(h,p)| {
        live_floor::current().filter(|s| s.owns(h,p))
    });
    Ok(Some(Extra { hit, snapshot }))
}

fn beneath_ray(ray: &Ray, at: [f32; 3]) -> Ray {
    Ray {
        start: [at[0], at[1], at[2] + BENEATH_LIFT].map(f32::to_bits),
        delta: [0.0, 0.0, -(BENEATH_REACH + BENEATH_LIFT)].map(f32::to_bits),
        flags: ray.flags & !BENEATH_OFF,
        ignore: ray.ignore,
    }
}

/// A live hit of a pathfinding cast ([`PATHFINDING`]) takes the keys of the
/// level beneath it, so the sector lookup `0x1fa3a0` its caller makes next
/// answers the sector under the live ground and not none
/// (docs/engine/sim-collision/collision-queries.md, "Extra hulls"). The
/// level is asked again with the extra arm off, from the hit's position
/// (`record` words `+8`) down ([`beneath_ray`]); its marks, its flags and
/// its floating-point state are dropped with its plan. A cast that hits
/// nothing or declines leaves the keys none, as a live hit over no level
/// has them.
///
/// A level hit on a wide BSP carries keys that are none (its surface is
/// beside its record, not in it): the live hit takes the level's wide hit
/// with them, returned here, so the sector lookup finds its surface.
fn beneath(
    cpu: &CpuAbi,
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
    ray: &Ray,
    record: &mut Record,
) -> Option<Pending> {
    let at = std::array::from_fn(|i| f32::from_bits(record.word(8 + 4 * i)));
    let down = beneath_ray(ray, at);
    let level = plan_with(cpu, g, world, down, Record([0; RECORD_SIZE]), false).ok()?;
    record.carry_keys(&level.record);
    let p = level.wide?;
    Some(Pending::new(p.bsp, p.hit, record))
}

fn plane_at(g: &impl GuestRead, at: u32) -> Result<[u32; 4], Bail> {
    let bytes = g.bytes(at, 16)?;
    Ok(std::array::from_fn(|i| {
        u32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap())
    }))
}

fn bsp(g: &mut impl CollisionMemory, world: &CollisionWorld, addr: u32) -> Result<Arc<Bsp>, Bail> {
    let rev = g.bsp_revision(addr)?;
    let m = Read(&*g, rev);
    world.bsp(&m, addr, || consts(&m))
}

fn location(g: &impl GuestRead, structure: u32, index: i16, leaf: u32) -> Result<Location, Bail> {
    let cluster = if leaf == NONE {
        -1
    } else {
        let table = g.u32(structure.wrapping_add(layout::STRUCTURE_LEAVES))?;
        g.u16(table.wrapping_add(leaf.wrapping_mul(8)))? as i16
    };
    Ok(Location {
        leaf,
        cluster,
        bsp: index,
    })
}

/// A hit on a wide BSP that J wrote to its record, with the ids the record
/// does not hold (docs/engine/wide-geometry.md, "Ids at the guest
/// boundary"): the BSP's id in the installed level, the hit, and the
/// record's hit bytes as written. A nearer hit written after it (an
/// instance, a liquid, an object, a live hull) changes those bytes, and
/// the record then holds no wide hit ([`Self::stands`]).
#[derive(Clone)]
struct Pending {
    bsp: u32,
    hit: Hit,
    written: [u8; RECORD_SIZE],
}

/// The record bytes a hit writes, less the fraction (`+4`), which the
/// relocation moves: the type (`+0`) and `+0x24..+0x5c` (material,
/// plane, liquid, placement, object, leaf, surface, flags, material
/// index).
const HIT_BYTES: [std::ops::Range<usize>; 2] = [0..4, 0x24..RECORD_SIZE];

impl Pending {
    fn new(bsp: u32, hit: Hit, record: &Record) -> Self {
        Self {
            bsp,
            hit,
            written: record.0,
        }
    }

    /// Whether `record` still holds this hit.
    fn stands(&self, record: &Record) -> bool {
        self.bsp != NONE
            && HIT_BYTES
                .iter()
                .all(|r| self.written[r.clone()] == record.0[r.clone()])
    }
}

struct Plan {
    record: Record,
    flags: u32,
    marks: clusters::Marks,
    /// The guest's MXCSR afterwards and the x87 exception flags raised.
    mxcsr: u32,
    x87: u16,
    /// The wide hit the record holds, if any.
    wide: Option<Pending>,
}

fn plan(
    cpu: &CpuAbi,
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
    ray: Ray,
    record: Record,
) -> Result<Plan, Bail> {
    plan_with(cpu, g, world, ray, record, true)
}

/// [`plan`], with the extra arm (live hulls and terrain patches) taken only
/// when `live`.
fn plan_with(
    cpu: &CpuAbi,
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
    mut ray: Ray,
    mut record: Record,
    live: bool,
) -> Result<Plan, Bail> {
    crate::bsp::vector_env(cpu)?;
    // Shape and model transforms can use forward string stores.
    if cpu.eflags & (1 << 10) != 0 {
        return Err(Bail::Env);
    }
    if ray.flags & BSP_SIDES == 0 {
        ray.flags |= BSP_SIDES;
    }

    let m = Read(&*g, (0, 0));
    let structure = m.u32(layout::ACTIVE_STRUCTURE)?;
    let index = m.u16(layout::BSP_INDEX)? as i16;
    let one = m.u32(layout::ONE)?;
    let limit = m.u32(SEGMENT_LIMIT)?;
    // The image's limit is `FLT_MAX`; the walk runs to `min(limit, 1)`.
    let mut env = Env::new(cpu);
    let addr = m.u32(SEGMENT_BSP)?;
    let mask = m
        .u32(BREAKABLES)?
        .wrapping_add((i32::from(index) as u32).wrapping_mul(32))
        .wrapping_add(1);
    // Ordered tests: a NaN limit is neither clamped.
    let fraction = if env.fp.comiss(limit, 0) == Some(Ordering::Less) {
        0
    } else {
        limit
    };
    let t1 = if env.fp.comiss(fraction, one) == Some(Ordering::Greater) {
        one
    } else {
        fraction
    };
    env.exact()?;
    let query = Segment {
        flags: ray.filter(),
        start: ray.start,
        delta: ray.delta,
        fraction,
        mask,
        breakable_count: 256,
        listed: 0,
        prev_leaf: NONE,
        prev_kind: 0,
        plane: NONE,
    };
    let b = bsp(g, world, addr)?;
    let m = Read(&*g, (0, 0));
    let outcome = env.vector_test(&b, &m, &query, t1)?;
    record.put(0, 0);
    record.put(4, one);
    let nowhere = location(&m, structure, index, NONE)?;
    record.put_location(0x14, nowhere);
    record.put_location(0x1c, nowhere);
    for offset in [0x38, 0x3c, 0x40] {
        record.put(offset, NONE);
    }
    let mut wide = None;
    if let Some(hit) = outcome.hit.filter(|_| ray.flags & 1 != 0) {
        record.structure_hit(&mut env, &m, structure, &b, hit)?;
        if b.is_wide() {
            let id = sim_collision::wide_level::named(addr).map_or(NONE, |(id, _)| id);
            wide = Some(Pending::new(id, hit, &record));
        }
    }
    // R's overflow slot is outside the list J consumes. After 256 leaves
    // even the last location is the 256th listed leaf, not the overflow.
    let leaves = &outcome.leaves[..outcome
        .leaves
        .len()
        .min(sim_collision::bsp::segment::LEAF_LIST as usize)];
    let mut marks = clusters::Marks::default();
    let mut hit_bsp = None;
    if let (Some(&first), Some(&last)) = (leaves.first(), leaves.last()) {
        record.put_location(0x14, location(&m, structure, index, first)?);
        record.put_location(0x1c, location(&m, structure, index, last)?);
        if ray.flags & 14 != 0 && !(ray.flags & FIRST_HIT != 0 && record.word(0) != 0) {
            if ray.flags & 8 != 0 && ray.flags & 0x1fff0 == 0 {
                ray.flags |= 0x1fff0;
            }
            marks.walk(
                cpu,
                &mut env,
                g,
                world,
                structure,
                index,
                ray,
                leaves,
                &mut record,
                &mut hit_bsp,
                &mut wide,
            )?;
        }
    }
    let extra = if live && ray.flags & 1 != 0 {
        extra_hit(&Read(&*g, (0, 0)), &ray, &mut record)?
    } else {
        None
    };
    // Whatever wrote over the wide hit (an instance, a liquid, an object,
    // a live hull) leaves none.
    let mut wide = wide.filter(|p| extra.is_none() && p.stands(&record));
    let position = ray.position(&mut env, record.word(4))?;
    record.set_position(position);
    if let Some(extra) = extra {
        let managed = (ray.flags & PATHFINDING != 0 || ray.flags == 0x800001)
            && extra.snapshot.is_some_and(|s| {
                index == 0 && s.structure == structure && s.bsp == addr
                    && record.bind_floor(&s.floors, extra.hit)
            });
        if !managed && ray.flags & PATHFINDING != 0 {
            wide = beneath(cpu, g, world, &ray, &mut record);
        }
    } else if ray.flags & RELOCATE != 0 && record.word(0) != 0 {
        // An instance hit on a wide definition BSP holds its model leaf
        // beside the record, not at `+0x4c`.
        let wide_leaf = wide.as_ref().filter(|_| record.word(0) == 3).map(|p| p.hit.leaf);
        relocate::nudge(
            &mut env, g, world, ray, structure, index, hit_bsp, wide_leaf, &mut record,
        )?;
    }
    Ok(Plan {
        record,
        flags: ray.flags,
        marks,
        mxcsr: env.mxcsr(),
        x87: env.x87.flags(),
        wide,
    })
}

/// Read-only gameplay query using nearest-even guest arithmetic. Hit fields
/// use binary32 bits and locations refer to original guest indices.
pub fn trace(
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
    start: [u32; 3],
    delta: [u32; 3],
    flags: u32,
    ignore: [u32; 2],
) -> Result<QueryResult, Bail> {
    trace_with(g, world, start, delta, flags, ignore, true)
}

/// [`trace`] against the level's own structure only: the live hulls and terrain
/// patches are left out (`world.ground` with `live: false`).
pub fn trace_structure(
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
    start: [u32; 3],
    delta: [u32; 3],
    flags: u32,
    ignore: [u32; 2],
) -> Result<QueryResult, Bail> {
    trace_with(g, world, start, delta, flags, ignore, false)
}

fn trace_with(
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
    start: [u32; 3],
    delta: [u32; 3],
    flags: u32,
    ignore: [u32; 2],
    live: bool,
) -> Result<QueryResult, Bail> {
    let cpu = CpuAbi {
        mxcsr: 0x1fa0,
        ..CpuAbi::xbox_thread()
    };
    let p = plan_with(
        &cpu,
        g,
        world,
        Ray {
            start,
            delta,
            flags,
            ignore,
        },
        Record([0; RECORD_SIZE]),
        live,
    )?;
    Ok(p.into_result())
}

impl Plan {
    fn into_result(self) -> QueryResult {
        let r = self.record;
        let hit_type = r.word(0);
        QueryResult {
            hit_type,
            fraction: r.word(4),
            position: std::array::from_fn(|i| r.word(8 + 4 * i)),
            locations: [r.location(0x14), r.location(0x1c)],
            plane: (hit_type != 0).then(|| r.plane()),
            material: (hit_type != 0).then(|| r.half(0x24)),
            cluster_epoch: self.marks.cluster_epoch,
            instance_epoch: self.marks.instance_epoch,
            object_epoch: self.marks.object_epoch,
            cluster_marks: self.marks.clusters,
            instance_marks: self.marks.instances,
            object_marks: self.marks.objects,
        }
    }
}

#[cfg(test)]
mod extra_tests {
    use super::*;
    use sim_collision::patches::Grid;

    #[test]
    fn only_a_matching_live_hit_gives_the_record_a_surface() {
        let (source, hit) = live_floor::nearest(None, Some(&ground()), START, DOWN, 1.).unwrap();
        let floor = live_floor::Floor {
            surface: 37,
            quad: [[0.,0.,2.],[2.,0.,2.],[2.,2.,2.],[0.,2.,2.]],
            faces: vec![(source,hit.plane)],
        };
        let mut record = Record([0; RECORD_SIZE]);
        record.write_extra(&hit, 4);
        record.set_position([1f32,1.,2.].map(f32::to_bits));
        let floors = [floor];
        assert!(record.bind_floor(&floors, (live_floor::Source::Hull(0),hit)));
        assert_eq!(record.word(0x50), NONE);
        assert!(record.bind_floor(&floors, (source,hit)));
        assert_eq!(record.word(0x50), 37);
        assert_eq!(record.word(0x3c), NONE);
        assert_eq!(record.word(0x40), NONE);
        assert_eq!(record.word(0x10), 2f32.to_bits());
        assert_eq!(record.plane(), hit.plane.map(f32::to_bits));
    }

    /// The box `[0, 4]^2` in x and y, `[bottom, top]` in z.
    fn slab(bottom: f32, top: f32) -> Hull {
        Hull {
            planes: vec![
                [1.0, 0.0, 0.0, 4.0],
                [-1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 4.0],
                [0.0, -1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, top],
                [0.0, 0.0, -1.0, -bottom],
            ],
        }
    }

    /// One flat patch at lattice cell `[0, 0]`, 2 wu high.
    fn ground() -> PatchSet {
        let grid = Grid::new([0, 0], 2 * 512, vec![0; 65 * 65], [0; 64]).expect("a full grid");
        PatchSet::new().with(&[Arc::new(grid)])
    }

    const START: [f32; 3] = [1.0, 1.0, 10.0];
    const DOWN: [f32; 3] = [0.0, 0.0, -20.0];

    #[test]
    fn nearest_takes_the_hull_on_a_tie() {
        let hulls = [slab(1., 2.)];
        let (source, _) = live_floor::nearest(Some(&hulls), Some(&ground()), START, DOWN, 1.).unwrap();
        assert_eq!(source, live_floor::Source::Hull(0));
    }

    fn extra_nearest(hulls: Option<&[Hull]>, patches: Option<&PatchSet>, start: [f32;3], delta: [f32;3], limit: f32) -> Option<HullHit> {
        live_floor::nearest(hulls, patches, start, delta, limit).map(|(_, hit)| hit)
    }

    #[test]
    fn write_extra_fills_the_words_a_hull_hit_has_always_written() {
        let mut r = Record([0; RECORD_SIZE]);
        let h = HullHit {
            fraction: 0.25,
            plane: [0.0, 0.5, 1.0, 2.0],
        };
        // An object farther along the segment had written its words first.
        for offset in [0x38, 0x3c, 0x40] {
            r.put(offset, 7);
        }
        r.write_extra(&h, 0x1234);
        for offset in [0x38, 0x3c, 0x40] {
            assert_eq!(r.word(offset), NONE, "+{offset:#x}");
        }
        assert_eq!(r.word(0), 1);
        assert_eq!(r.word(4), 0.25f32.to_bits());
        assert_eq!(r.half(0x24), 0x1234);
        for (i, x) in h.plane.into_iter().enumerate() {
            assert_eq!(r.word(0x28 + 4 * i), x.to_bits());
        }
        assert_eq!(r.word(0x4c), NONE);
        assert_eq!(r.word(0x50), NONE);
        assert_eq!(r.word(0x54), 0);
        assert_eq!(&r.0[0x58..0x5a], &[0, 0]);
        assert_eq!(r.half(0x5a), 0xffff);
    }

    /// J's structure arm on a wide BSP (docs/engine/wide-geometry.md):
    /// the guest decode's bytes but for the ids, written as a live hull
    /// writes them; the ids stay beside the record in a [`Pending`] while
    /// the record holds that hit.
    #[test]
    fn a_wide_structure_hit_writes_a_live_hull_s_words_and_keeps_its_ids_beside() {
        use sim_collision::synth::{self, CONSTS, Image};
        const AT: u32 = 0x1000;
        const STRUCTURE: u32 = 0x100;
        const MATERIALS: u32 = 0x200;
        /// A name no guest byte backs; nothing is installed under it.
        const NAME: u32 = 0x0078_0000;
        // A pane (flag 8, breakable index 0): the record says so as the
        // guest decode's does.
        let wall = synth::wall(8);
        let mut img = Image::new(0, AT as usize + wall.size() as usize + 0x100);
        wall.write(AT, |a, d| img.put(a, d));
        img.word(STRUCTURE + 0x10, MATERIALS);
        img.word(MATERIALS + 7 * 20 + 8, 0x0abc);
        let header = Bsp::read_header(&img, AT).unwrap();
        let guest = Bsp::decode(&img, AT, header, &CONSTS).unwrap();
        let wide = Bsp::from_wide(&guest.wide(&img).unwrap(), &CONSTS, Some(NAME)).unwrap();
        let cpu = CpuAbi {
            mxcsr: 0x1fa0,
            ..CpuAbi::xbox_thread()
        };
        let q = Segment {
            flags: 3,
            start: [-2.0f32, 0.0, 0.0].map(f32::to_bits),
            delta: [4.0f32, 0.0, 0.0].map(f32::to_bits),
            fraction: 1.0f32.to_bits(),
            mask: 0,
            breakable_count: 256,
            listed: 0,
            prev_leaf: NONE,
            prev_kind: 0,
            plane: NONE,
        };
        let write = |b: &Bsp| {
            let mut env = Env::new(&cpu);
            let out = env.vector_test(b, &img, &q, 1.0f32.to_bits()).unwrap();
            let hit = out.hit.expect("the wall");
            let mut r = Record([0x5a; RECORD_SIZE]);
            for offset in [0x38, 0x3c, 0x40] {
                r.put(offset, NONE);
            }
            r.structure_hit(&mut env, &img, STRUCTURE, b, hit).unwrap();
            (r, hit)
        };
        let (from_guest, _) = write(&guest);
        let (from_wide, hit) = write(&wide);
        let mut want = Record(from_guest.0);
        want.put(0x4c, NONE);
        want.put(0x50, NONE);
        want.put(0x54, 0);
        want.store(0x5a, &0xffffu16.to_le_bytes());
        assert_eq!(from_wide.0, want.0);
        assert_eq!(&from_wide.0[0x58..0x5a], &[8, 0], "the pane's flags and index");
        assert_eq!(from_wide.half(0x24), 0x0abc);
        // The ids the record does not hold.
        assert_eq!((hit.leaf, hit.surface, hit.surface_plane), (0, 0, 0));

        let p = Pending::new(0, hit, &from_wide);
        assert!(p.stands(&from_wide));
        // The relocation moves the fraction and the point, not the hit.
        let mut moved = Record(from_wide.0);
        moved.put(4, 0.25f32.to_bits());
        moved.set_position([1.0f32, 2.0, 3.0].map(f32::to_bits));
        assert!(p.stands(&moved));
        // A nearer instance hit, or a live hull, wrote over it.
        let mut over = Record(from_wide.0);
        over.put(0, 3);
        over.put(0x3c, 4);
        assert!(!p.stands(&over));
        let mut extra = Record(from_wide.0);
        extra.write_extra(&hit_on([0.0, 0.0, 1.0, 0.0]), 0x0abc);
        assert!(!p.stands(&extra));
        // A level that went between the two lookups names no BSP.
        assert!(!Pending::new(NONE, hit, &from_wide).stands(&from_wide));
    }

    fn hit_on(plane: [f32; 4]) -> HullHit {
        HullHit {
            fraction: 0.5,
            plane,
        }
    }

    /// The image's flags for a place lookup (`0xdf880`, `0xf1070`, `0x26d100`).
    const PLACE: u32 = 0x0084_000d;

    #[test]
    fn the_place_lookups_flags_carry_the_pathfinding_bit() {
        assert_ne!(PLACE & PATHFINDING, 0);
        // The biped's other flags (`0x800001`, a ground surface with flag
        // bit 0) and a plain structure cast do not.
        assert_eq!(0x0080_0001 & PATHFINDING, 0);
        assert_eq!(1 & PATHFINDING, 0);
    }

    #[test]
    fn the_cast_beneath_goes_straight_down_from_just_above_the_hit() {
        let ray = Ray {
            start: [3.0f32, 4.0, 9.0].map(f32::to_bits),
            // A biped's cast along its support normal is not vertical.
            delta: [0.5f32, 0.0, -2.0].map(f32::to_bits),
            flags: PLACE | BSP_SIDES | 0x1fff0 | RELOCATE,
            ignore: [5, u32::MAX],
        };
        let down = beneath_ray(&ray, [3.25, 4.0, 8.0]);
        assert_eq!(down.start.map(f32::from_bits), [3.25, 4.0, 8.0 + BENEATH_LIFT]);
        assert_eq!(down.delta.map(f32::from_bits), [0.0, 0.0, -(BENEATH_REACH + BENEATH_LIFT)]);
        // The level and its instances, on the sides and with the
        // pathfinding filter the query had: no liquid, object or nudge.
        assert_eq!(down.flags, 1 | 4 | PATHFINDING | BSP_SIDES);
        assert_eq!(down.ignore, ray.ignore);
        // It ends a patch's whole height span under the hit.
        let end = f32::from_bits(down.start[2]) + f32::from_bits(down.delta[2]);
        assert_eq!(end, 8.0 - BENEATH_REACH);
        assert!(BENEATH_REACH >= f32::from(u16::MAX) / sim_collision::patches::Z_UNITS);
    }

    #[test]
    fn a_live_hit_takes_the_surface_and_the_placement_of_the_level_beneath() {
        let live = HullHit {
            fraction: 0.25,
            plane: [0.0, 0.0, 1.0, 8.0],
        };
        let mut r = Record([0; RECORD_SIZE]);
        r.write_extra(&live, 0x1234);
        r.set_position([3.0f32, 4.0, 8.0].map(f32::to_bits));
        let before = r.0;

        // The level missed: the keys stay none.
        let mut miss = Record([0; RECORD_SIZE]);
        miss.put(0x3c, 9);
        miss.put(0x50, 77);
        assert!(!r.carry_keys(&miss));
        assert_eq!(r.0, before);

        // The level hit surface 77 of placement 9, two units down.
        let mut level = Record([0; RECORD_SIZE]);
        level.put(0, 1);
        level.put(4, 0.5f32.to_bits());
        level.set_position([3.0f32, 4.0, 6.0].map(f32::to_bits));
        level.put(0x3c, 9);
        level.put(0x40, 0x1234_0001);
        level.put(0x4c, 12);
        level.put(0x50, 77);
        assert!(r.carry_keys(&level));
        assert_eq!((r.word(0x3c), r.word(0x50)), (9, 77));
        // The hit is still the live one: its fraction, point, plane and
        // material, no object and no leaf.
        let mut want = Record(before);
        want.put(0x3c, 9);
        want.put(0x50, 77);
        assert_eq!(r.0, want.0);
        assert_eq!(r.word(4), 0.25f32.to_bits());
        assert_eq!(r.word(0x10), 8.0f32.to_bits());
        assert_eq!((r.word(0x40), r.word(0x4c)), (NONE, NONE));
    }

    #[test]
    fn with_no_patch_the_arm_is_the_hulls_answer() {
        let hulls = [slab(5.0, 6.0)];
        let want = sim_collision::hulls::segment(&hulls, START, DOWN, 1.0);
        assert!(want.is_some());
        assert_eq!(extra_nearest(Some(&hulls), None, START, DOWN, 1.0), want);
        let empty = PatchSet::new();
        assert_eq!(extra_nearest(Some(&hulls), Some(&empty), START, DOWN, 1.0), want);
        assert_eq!(extra_nearest(None, None, START, DOWN, 1.0), None);
    }

    #[test]
    fn a_patch_hit_nearer_than_the_structure_hit_replaces_it() {
        let set = ground();
        // The structure hit at 0.9; the ground is at 0.4.
        let got = extra_nearest(None, Some(&set), START, DOWN, 0.9).expect("the ground");
        assert!((got.fraction - 0.4).abs() < 1e-6);
        assert_eq!(got.plane, [0.0, 0.0, 1.0, 2.0]);
    }

    #[test]
    fn a_patch_hit_farther_than_the_structure_hit_does_not() {
        let set = ground();
        assert_eq!(extra_nearest(None, Some(&set), START, DOWN, 0.3), None);
    }

    #[test]
    fn a_hull_nearer_than_the_patch_wins_and_a_farther_one_loses() {
        let set = ground();
        let near = [slab(5.0, 6.0)];
        let got = extra_nearest(Some(&near), Some(&set), START, DOWN, 1.0).expect("the slab");
        assert!((got.fraction - 0.2).abs() < 1e-6);
        let far = [slab(-3.0, -2.0)];
        let got = extra_nearest(Some(&far), Some(&set), START, DOWN, 1.0).expect("the ground");
        assert!((got.fraction - 0.4).abs() < 1e-6);
    }
}
