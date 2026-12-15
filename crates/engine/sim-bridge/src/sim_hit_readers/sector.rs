//! `0x1fa3a0` (`PATH_SECTOR_OF_HIT`): the pathfinding sector under a hit,
//! in Rust, with its leaves `0x296230`, `0x1fa5e0`, `0x120850`, `0x120810`,
//! `0x1fa590` and the plane fetch `0x14a300` inline.
//!
//! The structure's pathfinding block is `pf = [[0x4e0348] + 0xc8]`, used
//! when `[[0x4e0348] + 0xc4] > 0` and the pointer is not null; otherwise
//! there is no sector. The hit names its sector one of three ways, the
//! first that applies:
//!
//! | Hit | Sector |
//! |---|---|
//! | on an object (`ecx` not none) | the object's pathfinding index (`0x296230`: body `+0x130` for type byte `+0xaa` 6, `+0x1d4` for 7), its record `[pf+0x34] + 0x1c i`, the entry of that record's list (`+0xc` count, `+0x10` rows of 16 bytes) whose word is the key, then the entry's first sector `+4` plus the surface, bounded by the entry's last `+8` and the sector count `[pf]` |
//! | on an instance (`eax` not none) | the placement's record (`[[pf+0x44] + 4 instance]`, bounded by `[pf+0x40]`), its first sector `+4` plus the surface, bounded as above |
//! | on the structure | the surface's ref `[[pf+0x14] + 4 surface]` (bounded by `[pf+0x10]`): a sector, or a node of the 2D BSP `[pf+0x1c]` (20 bytes each, `[pf+0x18]` of them) walked with the point projected along the surface plane's largest axis |
//!
//! A wide hit has no surface word; the sites ([`super::sites`]) take its
//! sector from [`wide_sector`]: the structure case with the wide plane,
//! and the ref from [`SurfaceRefs`]: on a wide map [`LevelRefs`], the
//! installed level's `wgeo` path refs block (`level_geo::paths`); a level
//! with no block, or a surface it holds no ref for, has no sector, through
//! a named gap.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use hooks::Builder;
use sim_collision::wide_level::{WideHit, WidePlane};
use sim_objects::projectile_hit::fpu::Fpu;
use x87::abi::arith_op;

use super::{NONE, STRUCTURE, STRUCTURE_BSP, above, sub};

/// The label of the entry.
pub const LABEL: &str = "path sector of a hit: typed";

/// In the structure: the pathfinding block's count and pointer.
const PATHFINDING_COUNT: u32 = 0xc4;
const PATHFINDING: u32 = 0xc8;
/// The objects' table (`[0x4e0300]`), its headers at `+0x44`.
const OBJECTS: u32 = 0x004e_0300;
/// The projection rows of `0x120810` (`0x440b94`, three `i16` each, by
/// `axis * 2 + sign`): the two coordinates of the point kept.
const PROJECTION: [[usize; 2]; 6] = [[2, 1], [1, 2], [0, 2], [2, 0], [1, 0], [0, 1]];
/// `[0x45dbd8]`, `0.0f`: the sign test's bound.
const ZERO: f32 = 0.0;
/// `[0x45dbe0]`, `0.0` (a double): the 2D BSP's side test.
const ZERO_F64: u64 = 0;

/// The words `0x1fa3a0` takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Words {
    /// `eax`: the instance placement, or none.
    pub instance: u32,
    /// `ecx`: the object, or none.
    pub object: u32,
    /// Stack 0: the surface (an offset from the record's first sector on
    /// an object or an instance).
    pub surface: u32,
    /// Stack 1: the key an object's list is searched for.
    pub key: u32,
    /// Stack 2: the point, three floats.
    pub point: u32,
}

/// What maps a wide surface to its pathfinding ref: the word retail keeps
/// for a structure surface at `[pf+0x14] + 4 s`, a sector (31 bits) or a
/// node of the 2D BSP (bit 31 set), none for no sector.
pub trait SurfaceRefs {
    /// The ref of surface `surface` of the installed level's BSP `bsp`.
    /// `None`: no block holds it.
    fn surface_ref(&self, bsp: u32, surface: u32) -> Option<u32>;
}

/// No block: refs for none of a level's surfaces.
pub struct NoBlock;

impl SurfaceRefs for NoBlock {
    fn surface_ref(&self, _bsp: u32, _surface: u32) -> Option<u32> {
        None
    }
}

/// The installed level's refs: its `wgeo` path refs block, set at install
/// (`sim_collision::wide_level::path_ref`).
pub struct LevelRefs;

impl SurfaceRefs for LevelRefs {
    fn surface_ref(&self, bsp: u32, surface: u32) -> Option<u32> {
        sim_collision::wide_level::path_ref(bsp, surface)
    }
}

/// The refs a wide map answers with: the installed level's.
pub fn level_refs() -> &'static dyn SurfaceRefs {
    &LevelRefs
}

/// The pathfinding block, if the structure has one.
fn pathfinding(m: &dyn GuestMemory) -> Result<Option<u32>, MemFault> {
    let s = m.u32(STRUCTURE)?;
    if (m.u32(s.wrapping_add(PATHFINDING_COUNT))? as i32) <= 0 {
        return Ok(None);
    }
    let pf = m.u32(s.wrapping_add(PATHFINDING))?;
    Ok((pf != 0).then_some(pf))
}

/// `0x1fa3a0` on the hit `w` names: the sector, or none.
pub fn sector(m: &dyn GuestMemory, w: &Words) -> Result<u32, MemFault> {
    let Some(pf) = pathfinding(m)? else { return Ok(NONE) };
    if w.object != NONE {
        object_sector(m, pf, w)
    } else if w.instance != NONE {
        instance_sector(m, pf, w)
    } else {
        structure_sector(m, pf, w)
    }
}

/// The sector in a record's span: `first + surface`, none past `last` or
/// the sector count.
fn in_span(m: &dyn GuestMemory, pf: u32, first: u32, last: u32, surface: u32) -> Result<u32, MemFault> {
    if first == NONE || (surface as i32) < 0 || surface as i32 > last.wrapping_sub(first) as i32 {
        return Ok(NONE);
    }
    let sector = first.wrapping_add(surface);
    if (sector as i32) < 0 || sector as i32 >= m.u32(pf)? as i32 {
        return Ok(NONE);
    }
    Ok(sector)
}

/// The record `i` of the block's records (`[pf+0x34]`, `0x1c` bytes,
/// `[pf+0x30]` of them), or none.
fn record(m: &dyn GuestMemory, pf: u32, i: i16) -> Result<Option<u32>, MemFault> {
    if i < 0 || i32::from(i) >= m.u32(pf.wrapping_add(0x30))? as i32 {
        return Ok(None);
    }
    Ok(Some(m.u32(pf.wrapping_add(0x34))?.wrapping_add((i32::from(i) as u32).wrapping_mul(0x1c))))
}

/// `0x296230`: the object's pathfinding index, `-1` for none.
fn object_index(m: &dyn GuestMemory, object: u32) -> Result<i16, MemFault> {
    let headers = m.u32(m.u32(OBJECTS)?.wrapping_add(0x44))?;
    let body = m.u32(headers.wrapping_add((object & 0xffff) * 12 + 8))?;
    Ok(match m.u8(body.wrapping_add(0xaa))? {
        6 => m.u16(body.wrapping_add(0x130))? as i16,
        7 => m.u16(body.wrapping_add(0x1d4))? as i16,
        _ => -1,
    })
}

fn object_sector(m: &dyn GuestMemory, pf: u32, w: &Words) -> Result<u32, MemFault> {
    let Some(rec) = record(m, pf, object_index(m, w.object)?)? else { return Ok(NONE) };
    let count = m.u32(rec.wrapping_add(0xc))? as i32;
    if count <= 0 {
        return Ok(NONE);
    }
    let rows = m.u32(rec.wrapping_add(0x10))?;
    // The index is a word (`inc dx; movsx eax, dx`): past 32,767 it wraps
    // negative and stays below the count. A list that long never ends in
    // retail; here it ends after every word was tried once.
    let mut i: i16 = 0;
    for _ in 0..=u16::MAX as u32 {
        let entry = rows.wrapping_add((i32::from(i) as u32) << 4);
        if m.u32(entry)? == w.key {
            let first = m.u32(entry.wrapping_add(4))?;
            let last = m.u32(entry.wrapping_add(8))?;
            return in_span(m, pf, first, last, w.surface);
        }
        i = i.wrapping_add(1);
        if i32::from(i) >= count {
            return Ok(NONE);
        }
    }
    Ok(logging::gap!(NONE, "path sector: an object's list of {count} entries holds no key {:#x}", w.key))
}

fn instance_sector(m: &dyn GuestMemory, pf: u32, w: &Words) -> Result<u32, MemFault> {
    let instance = w.instance as i32;
    if instance < 0 || instance >= m.u32(pf.wrapping_add(0x40))? as i32 {
        return Ok(NONE);
    }
    let i = m.u16(m.u32(pf.wrapping_add(0x44))?.wrapping_add(w.instance.wrapping_mul(4)))? as i16;
    let Some(rec) = record(m, pf, i)? else { return Ok(NONE) };
    let first = m.u32(rec.wrapping_add(4))?;
    let last = m.u32(rec.wrapping_add(8))?;
    in_span(m, pf, first, last, w.surface)
}

fn structure_sector(m: &dyn GuestMemory, pf: u32, w: &Words) -> Result<u32, MemFault> {
    let bsp = m.u32(STRUCTURE_BSP)?;
    if bsp == 0 || w.surface == NONE {
        return Ok(NONE);
    }
    // `0x1fa5e0` (the object, its stack word, is none here).
    let s = w.surface as i32;
    if s < 0 || s >= m.u32(pf.wrapping_add(0x10))? as i32 {
        return Ok(NONE);
    }
    let at = m.u32(pf.wrapping_add(0x14))?.wrapping_add(w.surface.wrapping_mul(4));
    if at == 0 {
        return Ok(NONE);
    }
    let word = m.u16(m.u32(bsp.wrapping_add(0x2c))?.wrapping_add(w.surface.wrapping_mul(8)))?;
    let plane = fetch_plane(m, bsp, word)?;
    let r = m.u32(at)?;
    walk_from(m, pf, r, plane, w.point)
}

/// `0x14a300`: the plane `word` names in `bsp` (`bsp + 0xc`, 16 bytes
/// each, the low 15 bits), each word `0.0 - w` when bit 15 is set.
pub fn fetch_plane(m: &dyn GuestMemory, bsp: u32, word: u16) -> Result<[u32; 4], MemFault> {
    let at = m.u32(bsp.wrapping_add(0xc))?.wrapping_add(u32::from(word & 0x7fff) << 4);
    let mut p = [0; 4];
    for (k, x) in p.iter_mut().enumerate() {
        *x = m.u32(at.wrapping_add(4 * k as u32))?;
    }
    Ok(if word & 0x8000 != 0 { flipped(p) } else { p })
}

/// A plane flipped as `0x14a300` flips it: `subss` from `0.0`.
pub fn flipped(p: [u32; 4]) -> [u32; 4] {
    p.map(|x| sub(0.0, f32::from_bits(x)).to_bits())
}

/// A wide plane's words as the guest's plane fetch leaves them.
pub fn wide_plane_words(p: &WidePlane) -> [u32; 4] {
    if p.flip { flipped(p.plane) } else { p.plane }
}

/// `0x120850`: the plane's largest axis by magnitude, z before y before x
/// on a tie; an unordered compare falls to the smaller axis.
fn axis(p: [u32; 4]) -> usize {
    let a = |i: usize| f32::from_bits(p[i] & 0x7fff_ffff);
    let ge = |x: f32, y: f32| x >= y;
    if ge(a(2), a(1)) && ge(a(2), a(0)) {
        2
    } else if ge(a(1), a(0)) {
        1
    } else {
        0
    }
}

/// `0x120850` and `0x120810` on the plane, then `0x1fa590` from `r`.
fn walk_from(m: &dyn GuestMemory, pf: u32, r: u32, plane: [u32; 4], point: u32) -> Result<u32, MemFault> {
    let axis = axis(plane);
    let sign = usize::from(above(f32::from_bits(plane[axis]), ZERO));
    let row = PROJECTION[axis * 2 + sign];
    let p = [m.u32(point.wrapping_add(4 * row[0] as u32))?, m.u32(point.wrapping_add(4 * row[1] as u32))?];
    walk(m, pf, r, p)
}

/// `0x1fa590`: the 2D BSP from `r` to a sector. A node `n` sends the
/// point `p` to `+0xc` when `n1 p1 + n0 p0 - n2 > 0` (x87, 53 bits) and to
/// `+0x10` otherwise.
pub fn walk(m: &dyn GuestMemory, pf: u32, mut r: u32, p: [u32; 2]) -> Result<u32, MemFault> {
    let count = m.u32(pf.wrapping_add(0x18))? as i32;
    let nodes = m.u32(pf.wrapping_add(0x1c))?;
    // Retail walks a cycle forever; here a walk longer than the tree ends.
    let mut steps: i64 = 0;
    loop {
        if r == NONE {
            return Ok(NONE);
        }
        if (r as i32) >= 0 {
            return Ok(r);
        }
        let i = r & 0x7fff_ffff;
        if i as i32 >= count {
            return Ok(NONE);
        }
        steps += 1;
        if steps > i64::from(count) + 1 {
            return Ok(logging::gap!(NONE, "path sector: the 2D BSP of {count} nodes has a cycle"));
        }
        let node = nodes.wrapping_add(i.wrapping_mul(20));
        let mut f = Fpu::new();
        f.ld(m.u32(node.wrapping_add(4))?);
        f.op_mem(arith_op::MUL, p[1]);
        f.ld(m.u32(node)?);
        f.op_mem(arith_op::MUL, p[0]);
        f.faddp();
        f.op_mem(arith_op::SUB, m.u32(node.wrapping_add(8))?);
        f.ld64(ZERO_F64);
        f.xch(1);
        let front = f.above();
        f.drop_top();
        r = m.u32(node.wrapping_add(if front { 0xc } else { 0x10 }))?;
    }
}

/// The sector of the wide structure hit `hit`, whose plane is `plane`, at
/// `point`: `0x1fa3a0`'s structure case with the wide surface's ref from
/// `refs`. A ref no block holds is no sector, through a named gap; a ref
/// of none is no sector, as on a retail map.
pub fn wide_sector(
    m: &dyn GuestMemory,
    hit: &WideHit,
    plane: &WidePlane,
    refs: &dyn SurfaceRefs,
    point: u32,
) -> Result<u32, MemFault> {
    let Some(pf) = pathfinding(m)? else { return Ok(NONE) };
    if m.u32(STRUCTURE_BSP)? == 0 {
        return Ok(NONE);
    }
    let surface = hit.surface.get();
    let Some(r) = refs.surface_ref(hit.bsp, surface) else {
        return Ok(logging::gap!(
            NONE,
            "path sector: the level's path refs block holds no ref for a wide surface (or the level has none); the hit has no sector"
        ));
    };
    walk_from(m, pf, r, wide_plane_words(plane), point)
}

/// `1fa3a0 (instance: eax, object: ecx, surface: stack 0, key: stack 1,
/// point: stack 2) -> eax`; `ret 12`.
pub async fn sector_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let w = Words { instance: e.eax, object: e.ecx, surface: cx.arg(0)?, key: cx.arg(1)?, point: cx.arg(2)? };
    let sector = cx.read(|m| sector(m, &w))?;
    Ok(Ret::new(sector, 12))
}

pub(crate) fn install(b: &mut Builder) {
    b.raw()
        .implement_async(&points::PATH_SECTOR_OF_HIT, LABEL, |cx| -> EntryFuture { Box::pin(sector_entry(cx)) })
        .replaces_guest();
}
