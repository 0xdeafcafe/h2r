//! Instanced-geometry traces for one structure cluster (entry E).
mod populated;
pub use populated::{ReturnPrediction, populated};

use sim_collision::bsp::NONE;
use sim_collision::{Hit, Segment};
use crate::bsp::{Read, consts, finish};
use crate::glue::sub_flags;
use sim_collision::layout::{self, mopp_ray as ray_layout};
use sim_collision::mopp::{self,
    ray::{Constants, Event, Precision, Ray, RayWalk},
};
use crate::preflight::{CollisionMemory, Outputs};
use sim_collision::queries::instance::PlacementMatrix;
use sim_collision::queries::sphere::Sphere;
use sim_collision::{Bail, CollisionWorld, Entry, GuestRead};
use runtime::{CpuAbi, GuestFault, TransferAbi};
use sim_core::det::{self, Fp};
use std::{cmp::Ordering, collections::BTreeSet};

const CLUSTERS: u32 = 0xa0;
const CLUSTER_SIZE: u32 = 0xb0;
const CODE_COUNT: u32 = 0xa8;

fn cluster_at(m: &impl GuestRead, structure: u32, index: u32) -> Result<u32, Bail> {
    let base = m.u32(structure.wrapping_add(CLUSTERS))?;
    Ok(base.wrapping_add(index.wrapping_mul(CLUSTER_SIZE)))
}

/// The count test's frame and inputs.
struct Count {
    saved_bp: u32,
    frame: u32,
    target: u32,
    structure: u32,
    cluster: u32,
    count: u32,
}

fn count(c: &CpuAbi, g: &mut impl CollisionMemory) -> Result<Count, Bail> {
    let saved_bp = c.esp.checked_sub(4).ok_or(Bail::Fault)?;
    let frame = (saved_bp & !15).checked_sub(0x110).ok_or(Bail::Fault)?;
    let output = Outputs::new(g, c.esp, c.esp - frame, [])?;
    let m = Read(&*g, (0, 0));
    output.separate(g, layout::ACTIVE_STRUCTURE, 4)?;
    let structure = m.u32(layout::ACTIVE_STRUCTURE)?;
    output.separate(g, structure.wrapping_add(CLUSTERS), 4)?;
    let cluster = cluster_at(&m, structure, c.eax)?;
    output.separate(g, cluster.wrapping_add(CODE_COUNT), 4)?;
    let count = m.u32(cluster.wrapping_add(CODE_COUNT))?;
    Ok(Count {
        saved_bp,
        frame,
        target: output.target,
        structure,
        cluster,
        count,
    })
}

/// Entry E as installed: an empty cluster replays its exit
/// ([`empty_cluster`]), a populated one is answered by [`populated`].
pub fn trace(
    c: &mut CpuAbi,
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
) -> Result<Option<TransferAbi>, GuestFault> {
    match count(c, g) {
        Ok(k) if (k.count as i32) > 0 => populated(c, g, world),
        plan => answer_empty(c, g, world, plan),
    }
}

/// The count test precedes all floating point work and all reads of the
/// three arguments. Replay its complete frame and volatile registers.
/// A populated cluster returns `None` without a bail.
pub fn empty_cluster(
    c: &mut CpuAbi,
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
) -> Result<Option<TransferAbi>, GuestFault> {
    match count(c, g) {
        Ok(k) if (k.count as i32) > 0 => Ok(None),
        plan => answer_empty(c, g, world, plan),
    }
}

fn answer_empty(
    c: &mut CpuAbi,
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
    plan: Result<Count, Bail>,
) -> Result<Option<TransferAbi>, GuestFault> {
    world.record(Entry::InstanceTrace, &plan);
    let Ok(k) = plan else {
        return Ok(None);
    };
    g.set_u32(k.saved_bp, c.ebp)?;
    g.set_u32(k.frame, c.ebx)?;
    g.write_bytes(k.frame + 0x13, &[0], 1)?;
    c.ecx = k.structure;
    c.edx &= !0xff;
    c.eax = k.cluster & !0xff;
    sub_flags(c, k.count, 0, 32);
    Ok(Some(finish(c, k.target, 12)))
}

pub const MARK_BASE: u32 = 0x004e_7c20;
/// The next global bounds the instance mark array, independently of the placement block.
pub const MARK_SLOTS: u32 = (guest_layout::points::PLAYER_GLOBALS.base - MARK_BASE) / 4;
const BREAKABLE_BASE: u32 = 0x004e_d280;
const DEFAULT_MATERIAL: u32 = 0x0047_d8e0;

pub struct Query {
    pub cluster: u32,
    pub start: [u32; 3],
    pub delta: [u32; 3],
    pub flags: u32,
    pub filter: u32,
    pub limit: u32,
}

#[derive(Default)]
pub struct Prediction {
    /// First encounter of each unmarked key, even when its placement misses.
    pub marks: Vec<(u32, u32)>,
    pub hit: Option<InstanceHit>,
    /// The guest's MXCSR after the trace and the x87 exception flags it
    /// raised, for the commit.
    pub mxcsr: u32,
    pub x87: u16,
}

pub struct InstanceHit {
    key: u32,
    surface: Hit,
    material: u16,
    plane: [u32; 4],
    /// The definition BSP is wide (docs/engine/wide-geometry.md): its id
    /// in the installed level.
    wide: Option<u32>,
}

impl InstanceHit {
    pub fn fraction(&self) -> u32 {
        self.surface.fraction
    }

    /// On a wide definition BSP, its id and the surface hit: the ids the
    /// result record does not hold ([`Self::writes`]).
    pub fn wide(&self) -> Option<(u32, &Hit)> {
        self.wide.map(|id| (id, &self.surface))
    }

    /// Writes relative to the caller's result. Padding and hit position
    /// keep the caller's bytes. A hit on a wide definition BSP writes no
    /// leaf, surface or plane word, as `Record::write_extra` in
    /// [`super::query`] leaves them: `+0x4c`, `+0x50` none, `+0x54` 0,
    /// `+0x5a` none; the surface's flags (`+0x58`) and breakable index
    /// (`+0x59`) as on a guest BSP, so a pane breaks
    /// (docs/engine/wide-geometry.md, "Glass").
    pub fn writes(&self, mut store: impl FnMut(u32, &[u8])) {
        store(0, &3u32.to_le_bytes());
        store(0x24, &self.material.to_le_bytes());
        store(0x38, &u32::MAX.to_le_bytes());
        store(0x40, &u32::MAX.to_le_bytes());
        store(0x3c, &self.key.to_le_bytes());
        store(4, &self.surface.fraction.to_le_bytes());
        for (i, value) in self.plane.iter().enumerate() {
            store(0x28 + 4 * i as u32, &value.to_le_bytes());
        }
        if self.wide.is_some() {
            store(0x4c, &NONE.to_le_bytes());
            store(0x50, &NONE.to_le_bytes());
            store(0x54, &0u32.to_le_bytes());
            store(0x58, &[self.surface.flags]);
            store(0x59, &[self.surface.breakable]);
            store(0x5a, &u16::MAX.to_le_bytes());
            return;
        }
        store(0x4c, &self.surface.leaf.to_le_bytes());
        store(0x50, &self.surface.surface.to_le_bytes());
        store(0x54, &self.surface.plane.to_le_bytes());
        store(0x58, &[self.surface.flags]);
        store(0x59, &[self.surface.breakable]);
        store(0x5a, &self.surface.material.to_le_bytes());
    }
}

fn record(m: &impl GuestRead, block: u32, index: u32, stride: u32) -> Result<u32, Bail> {
    let count = m.u32(block)? as i32;
    if count <= 0 || index >= count as u32 {
        return Err(Bail::Data);
    }
    let offset = index.checked_mul(stride).ok_or(Bail::Data)?;
    m.u32(block.wrapping_add(4))?
        .checked_add(offset)
        .ok_or(Bail::Data)
}

/// Definition surface filter at 1689b0. The optional structure
/// exclusion table is indexed by placement, independently of the surface.
fn accepts(
    m: &impl GuestRead,
    structure: u32,
    def: u32,
    key: u32,
    flags: u32,
) -> Result<bool, Bail> {
    let count = m.u32(def.wrapping_add(0x98))? as i32;
    if count <= 0 {
        return Ok(false);
    }
    let last = record(m, def.wrapping_add(0x98), count as u32 - 1, 8)?;
    if m.u8(last.wrapping_add(4))? & 0x10 != 0 {
        return Ok(false);
    }
    if flags & 0x40000 == 0 || (m.u32(structure.wrapping_add(0xc4))? as i32) <= 0 {
        return Ok(true);
    }
    let table = m.u32(structure.wrapping_add(0xc8))?;
    if table == 0 {
        return Ok(true);
    }
    let count = m.u32(table.wrapping_add(0x40))? as i32;
    if (key as i32) < 0 || key as i32 >= count {
        return Ok(false);
    }
    let rows = m.u32(table.wrapping_add(0x44))?;
    Ok(m.u16(rows.wrapping_add(key.wrapping_mul(4)))? != u16::MAX)
}

fn four(m: &impl GuestRead, addr: u32) -> Result<[u32; 4], Bail> {
    let [x, y, z] = m.vec3(addr)?;
    Ok([x, y, z, m.u32(addr.wrapping_add(12))?])
}

/// `0x001691a0` (eax the key, ebx the result) for one placement: the
/// definition filter, the sphere pretest, the inverse transform and the
/// definition BSP's vector test at `limit`. Entry E's prediction and the
/// collector `0x00244c10` (`mopp_ray::callbacks`) share it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn placement(
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
    q: &Query,
    structure: u32,
    key: u32,
    limit: u32,
    one: u32,
    control: u16,
    fp: &mut Fp,
    x87: &mut u16,
) -> Result<Option<InstanceHit>, Bail> {
    let m = Read(&*g, (0, 0));
    let at = record(&m, structure.wrapping_add(0x140), key, 0x58)?;
    let def_index = m.u16(at.wrapping_add(0x34))? as i16;
    if def_index < 0 {
        return Err(Bail::Data);
    }
    let def = record(&m, structure.wrapping_add(0x138), def_index as u32, 0xc8)?;
    if !accepts(&m, structure, def, key, q.flags)? {
        return Ok(None);
    }
    let s = Sphere {
        center: m.vec3(at.wrapping_add(0x3c))?,
        radius: m.u32(at.wrapping_add(0x48))?,
    };
    let offset = s.offset_with(fp, q.start)?;
    if !offset.contains_start() && !offset.sweep_with(fp, q.delta)?.hit() {
        return Ok(None);
    }
    let matrix = PlacementMatrix::read(&m, at)?;
    let (start, delta) = matrix.local_ray_with(fp, one, q.start, q.delta);
    // The breakable-state array also has a fixed 1024-byte stride.
    // Extended placements have no guest state. Keep their surfaces intact.
    let mask = if key < MARK_SLOTS {
        let index = m.u16(layout::BSP_INDEX)? as i16;
        m.u32(BREAKABLE_BASE)?
            .wrapping_add((index as u32) << 10)
            .wrapping_add(key)
            .wrapping_add(0x201)
    } else {
        0
    };
    let addr = def.wrapping_add(0x70);
    let rev = g.bsp_revision(addr)?;
    let m = Read(&*g, rev);
    let bsp = world.bsp(&m, addr, || consts(&m))?;
    // `comiss 0, limit; ja` and `comiss fraction, one; ja`: an unordered
    // limit passes through both.
    let fraction = if fp.comiss(0, limit) == Some(Ordering::Greater) {
        0
    } else {
        limit
    };
    let end = if fp.comiss(fraction, one) == Some(Ordering::Greater) {
        one
    } else {
        fraction
    };
    let query = Segment {
        start,
        delta,
        flags: q.filter,
        breakable_count: 8,
        mask,
        fraction,
        listed: 0,
        prev_leaf: NONE,
        prev_kind: 0,
        plane: NONE,
    };
    let mxcsr = fp.mxcsr().unwrap_or_default();
    let walk = bsp.vector_test_under(mxcsr, control, &m, &query, 0, 0, end)?;
    fp.raise(walk.mxcsr.unwrap_or(mxcsr) & 0x3f);
    *x87 |= walk.x87_flags;
    let Some(surface) = walk.hit else {
        return Ok(None);
    };
    let material = if surface.material == u16::MAX {
        m.u16(DEFAULT_MATERIAL)?
    } else {
        let row = record(&m, structure.wrapping_add(0xc), surface.material.into(), 20)?;
        m.u16(row.wrapping_add(8))?
    };
    // A wide BSP's crossed plane is its own (its hit holds no plane
    // address); a guest BSP's is the 16 bytes at the hit's plane address.
    let local = if bsp.is_wide() {
        crate::bsp::crossed_plane(&m, &bsp, &surface)?
    } else {
        four(&m, surface.plane_addr)?
    };
    let plane = matrix.plane_with(fp, local, surface.flip);
    // `world.bsp` answers a wide BSP only by its name; none should the
    // level go between the two lookups (the hit is still hidden).
    let wide = bsp
        .is_wide()
        .then(|| sim_collision::wide_level::named(addr).map_or(NONE, |(id, _)| id));
    Ok(Some(InstanceHit {
        key,
        surface,
        material,
        plane,
        wide,
    }))
}

/// Predict the cluster's externally visible result and mark writes. The
/// owning whole query supplies its incremented epoch and the mark indices
/// of earlier clusters. This is a read-only arm: no callback runs against
/// guest memory and no field changes if a terminal declines.
pub fn predict_with_marks(
    c: &CpuAbi,
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
    q: Query,
    epoch: u32,
    already_marked: &[u32],
) -> Result<Prediction, Bail> {
    predict(c, g, world, q, epoch, already_marked, None, |g, key| {
        Ok(Read(g, (0, 0)).u32(MARK_BASE + 4 * key)? == epoch)
    })
}

#[derive(Debug, PartialEq, Eq)]
enum Mark {
    Guest,
    Local,
    Duplicate,
}

/// Only the whole query owns the lifetime of a set shared by every
/// cluster it visits. A standalone E must still fit the guest mark table.
fn mark_for(key: u32, extra: Option<&mut BTreeSet<u32>>) -> Result<Mark, Bail> {
    if key < MARK_SLOTS {
        return Ok(Mark::Guest);
    }
    if key > u16::MAX as u32 {
        return Err(Bail::Data);
    }
    let extra = extra.ok_or(Bail::Data)?;
    Ok(if extra.insert(key) { Mark::Local } else { Mark::Duplicate })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn predict<G: CollisionMemory>(
    c: &CpuAbi,
    g: &mut G,
    world: &CollisionWorld,
    q: Query,
    epoch: u32,
    already_marked: &[u32],
    mut extra: Option<&mut BTreeSet<u32>>,
    marked: impl Fn(&G, u32) -> Result<bool, Bail>,
) -> Result<Prediction, Bail> {
    let m = Read(&*g, (0, 0));
    let structure = m.u32(layout::ACTIVE_STRUCTURE)?;
    let cluster = record(
        &m,
        structure.wrapping_add(CLUSTERS - 4),
        q.cluster,
        CLUSTER_SIZE,
    )?;
    let mut prediction = Prediction::default();
    if (m.u32(cluster.wrapping_add(CODE_COUNT))? as i32) <= 0 {
        return Ok(prediction);
    }
    if c.eflags & (1 << 10) != 0
        || !det::guest_env(c.mxcsr)
        || !det::host_fast_env()
        || !det::x87_env(c.x87.control, c.x87.status, c.x87.tag, 3)
    {
        return Err(Bail::Env);
    }
    let precision = Precision::from_control(c.x87.control)?;
    let code = m.u32(cluster.wrapping_add(0xac))?;
    if m.u32(code.wrapping_add(mopp::REFCOUNT))? == 0 || code & 15 != 0 {
        return Err(Bail::Data);
    }
    let rev = g.mopp_revision(code)?;
    let m = Read(&*g, (0, 0));
    let tree = world.mopp(&m, code, rev)?;
    let source = tree.source();
    let constants = Constants {
        zero: m.u32(layout::ZERO)?,
        one: m.u32(layout::ONE)?,
        unit: four(&m, ray_layout::UNIT)?,
        root_scale: m.u32(ray_layout::ROOT_SCALE)?,
    };
    // Every SSE operation of the trace under the guest's MXCSR, for any
    // operand; only an unmasked exception (ruled out above) refuses.
    let mut fp = Fp::guest(c.mxcsr);
    let end: [u32; 3] = std::array::from_fn(|i| fp.add(q.start[i], q.delta[i]));
    let ray = Ray {
        origin: [
            source.origin[0],
            source.origin[1],
            source.origin[2],
            source.scale,
        ],
        from: [q.start[0], q.start[1], q.start[2], 0],
        to: [end[0], end[1], end[2], 0],
        constants,
        precision,
        mxcsr: fp.mxcsr().unwrap_or(c.mxcsr),
    };
    let mut walk = RayWalk::new(source.bytecode.as_slice(), ray, &ray.root()?);
    let mut x87 = 0u16;
    let mut seen: BTreeSet<u32> = already_marked.iter().copied().collect();
    let mut fraction = q.limit;
    let mut limit = q.limit;
    while let Some(event) = walk.next(fraction)? {
        let Event::Key(key) = event else {
            continue;
        };
        match mark_for(key, extra.as_deref_mut())? {
            Mark::Duplicate => continue,
            Mark::Local => {}
            Mark::Guest => {
                if !seen.insert(key) || marked(g, key)? {
                    continue;
                }
                prediction.marks.push((MARK_BASE + key * 4, epoch));
            }
        }
        // placement checks the full key against the actual block count.
        let hit = placement(g, world, &q, structure, key, limit, constants.one, c.x87.control, &mut fp, &mut x87)?;
        if let Some(hit) = hit {
            limit = hit.fraction();
            prediction.hit = Some(hit);
            if q.flags & 0x1000_0000 != 0 {
                fraction = 0;
            } else if fp.comiss(limit, fraction) == Some(Ordering::Less) {
                fraction = limit;
            }
        }
    }
    if !fp.exact() {
        return Err(Bail::Env);
    }
    // Flags are sticky: the walk's and the placements' fold in any order.
    let raised = walk.raised();
    prediction.mxcsr = fp.mxcsr().unwrap_or(c.mxcsr) | (raised.mxcsr & 0x3f);
    prediction.x87 = (x87 | raised.x87) & 0x3f;
    Ok(prediction)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extended_instance_marks_live_for_one_whole_query_only() {
        let mut extra = BTreeSet::new();
        assert_eq!(MARK_SLOTS, 1024);
        assert_eq!(mark_for(1023, Some(&mut extra)).unwrap(), Mark::Guest);
        assert!(extra.is_empty());
        assert_eq!(mark_for(1024, Some(&mut extra)).unwrap(), Mark::Local);
        assert_eq!(mark_for(1630, Some(&mut extra)).unwrap(), Mark::Local);
        assert_eq!(mark_for(1024, Some(&mut extra)).unwrap(), Mark::Duplicate);
        assert_eq!(mark_for(1024, Some(&mut BTreeSet::new())).unwrap(), Mark::Local);
        assert!(matches!(mark_for(1024, None), Err(Bail::Data)));
        assert!(matches!(mark_for(65536, Some(&mut extra)), Err(Bail::Data)));
    }
}
