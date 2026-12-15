//! The per-view PRT build (`0x00023690`) and its callees, ported
//! instruction for instruction (docs/engine/native-render/objects/native-objects-prt.md).
//!
//! | Guest | Port | Does |
//! |---|---|---|
//! | `0x00023690` | [`build`] | one object's PRT entry and coefficients |
//! | `0x00023540` | `offsets` | the entry's per-region offsets and counts |
//! | `0x000235a0` | `frame` | a palette matrix as a node frame |
//! | `0x00023600` | [`Nodes`] | the world position of a region's node (a seam) |
//! | `0x00146020`, `0x00143360` | `sh::directional_light`, `sh::basis` | SH of a directional light |
//! | `0x00022cf0` | `probe::sample` | SH from the lightmap's probes |
//! | `0x00142bf0` | `rotate::rotation` | the frame's rotation for the SH |
//! | `0x00143600` | `rotate::rotate` | SH rotated, orders up to 3 |
//! | `0x00023ca0` | `project::project` | the coefficients over the level's cluster basis |
//!
//! The arithmetic is the original's: SSE scalar operations through
//! [`Sse`] under the caller's MXCSR, the x87 blocks through [`X87`] under
//! its control word. Constants are read from the image at their addresses.

mod probe;
mod project;
mod rotate;
mod sh;

use crate::light_constants::{Error, Fpu, Sse};
#[allow(unused_imports)]
use crate::light_constants::X87;
use guest_layout::memory::GuestMemory;

/// One colour channel's SH coefficients, f32 bits: up to order 4.
pub type Channel = [u32; 16];

/// The objects' PRT entries: their count, the array and an entry's size,
/// and the most a view holds (`0x000236e6`).
pub const ENTRY_COUNT: u32 = 0x0050_93e8;
pub const ENTRIES: u32 = 0x004b_89b0;
pub const ENTRY_SIZE: u32 = 0x68;
pub const MAX_ENTRIES: u32 = 0x18;
/// An entry's object key, detail step (word), coefficient datum, sixteen
/// offsets (dwords, in coefficient words), sixteen counts (bytes) and the
/// probe vector (three words).
pub const ENTRY_STEP: u32 = 4;
pub const ENTRY_POOL: u32 = 8;
pub const ENTRY_OFFSETS: u32 = 0xc;
pub const ENTRY_COUNTS: u32 = 0x4c;
pub const ENTRY_VECTOR: u32 = 0x5c;
/// The render pool the palettes share (`0x00487b1c`), its cursor and its
/// size.
pub const POOL_CURSOR: u32 = 0x0048_7b18;
pub const POOL: u32 = 0x0048_7b1c;
pub const POOL_LIMIT: i32 = 0x27000;
/// The regions an entry holds.
pub const REGIONS: u32 = 16;

/// The active lightmap (`+0x80` its group count, `+0x84` its groups) and
/// the active structure.
const LIGHTMAP: u32 = 0x004e_0344;
const ACTIVE_BSP: u32 = 0x004e_0348;
/// The tag instance table and the object array's header.
const TAGS: u32 = 0x004e_3b44;
const OBJECTS: u32 = 0x004e_0300;
/// `0x0002374c`: the unlit entry's light points along `(0, 0, [this])`.
const LIGHT_Z: u32 = 0x0045_dbcc;
/// `0x0002376b`..`0x00023789`: the unlit light's colour, three immediate
/// 1.0s.
const WHITE: u32 = 0x3f80_0000;
/// The PRT block's words (`mode +0x78`'s element): the SH order, cluster
/// and PCA counts (i16), its levels (count, array of 0xc) and the cluster
/// basis.
const PRT_ORDER: u32 = 0;
const PRT_CLUSTERS: u32 = 2;
const PRT_PCA: u32 = 4;
const PRT_LEVEL_COUNT: u32 = 0x14;
const PRT_LEVELS: u32 = 0x18;
const PRT_BASIS: u32 = 0x20;
/// A node block (`scene_extract::layout::object_nodes`): per region
/// `(first i16, count u16)` from `+4`, matrices of `0x30` from `+0x44`.
const BLOCK_PAIRS: u32 = 4;
const BLOCK_MATRICES: u32 = 0x44;
const MATRIX_STRIDE: u32 = 0x30;
/// The SH order the rotations are asked for (`0x00023a39`: `push 3`).
const ROTATE_ORDER: u32 = 3;
const NONE: u32 = u32::MAX;

/// `0x00023690`'s registers and stack arguments, as `0x0004b5d0` passes
/// them at `0x0004b9f6`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Call {
    /// The render model's PRT block (`[mode +0x78]`).
    pub prt: u32,
    /// The detail step the setup chose (the setup's `+0x164`, a word
    /// sign-extended).
    pub step: u32,
    /// The object, the entry's key.
    pub object: u32,
    /// The object's node block (`0x00487b1c` + its palette datum).
    pub palette: u32,
    /// The regions the node block holds.
    pub regions: u32,
    /// The render model's datum.
    pub model: u32,
}

/// `0x00023600`'s geometry-cache answer: where a region's section keeps
/// its node map. The guest asks `0x0012de70` (flags 3) for the section's
/// block (`+0x38`) and reads the map at `[[section +0x34] +0x68]`; a host
/// with its own copy of the models answers from that.
pub trait NodeMaps {
    /// The model node that entry `which` of the node map of model section
    /// `index` (its record at `section`) names; `None` when the section's
    /// geometry is not resident.
    fn node(&self, m: &dyn GuestMemory, section: u32, index: u8, which: u32) -> Result<Option<u8>, Error>;
}

/// The guest's own answer: `resident` says whether the geometry cache
/// holds a section's block (its block info's address), and the map is
/// read from the section's runtime block.
pub struct GuestMaps<'a>(pub &'a dyn Fn(u32) -> bool);

impl NodeMaps for GuestMaps<'_> {
    fn node(&self, m: &dyn GuestMemory, section: u32, _index: u8, which: u32) -> Result<Option<u8>, Error> {
        if !(self.0)(section.wrapping_add(0x38)) {
            return Ok(None);
        }
        let map = m.u32(m.u32(section.wrapping_add(0x34))?.wrapping_add(0x68))?;
        Ok(Some(m.u8(map.wrapping_add(which))?))
    }
}

/// What [`build`] did, as `0x00023690` returns it in AL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Built {
    /// AL 1: the entry is made (or the object had one, the table was
    /// full, or the regions hold no matrix).
    Made,
    /// AL 0: the pool had no room for the coefficients (`0x00023c88`).
    PoolFull,
}

fn i16_at(m: &dyn GuestMemory, at: u32) -> Result<i32, Error> {
    Ok(i32::from(m.u16(at)? as i16))
}

/// `0x00023540`: EBX the regions (a word), ECX the node block, stack the
/// entry and the shape. Region `i`'s offset is `shape` times the counts
/// before it, its count its matrices up to 2. Returns the counts' sum.
fn offsets(m: &mut dyn GuestMemory, regions: u32, palette: u32, entry: u32, shape: u32) -> Result<u32, Error> {
    let regions = i32::from(regions as u16 as i16);
    let mut sum = 0u32;
    for i in 0..regions.max(0) as u32 {
        m.set_u32(entry + ENTRY_OFFSETS + 4 * i, sum.wrapping_mul(shape))?;
        let count = u32::from(m.u16(palette.wrapping_add(6 + 4 * i))?).min(2);
        sum = sum.wrapping_add(count);
        m.set_u8(entry + ENTRY_COUNTS + i, count as u8)?;
    }
    Ok(sum)
}

/// `0x000235a0` (and its inline copy at `0x000238a4`): a node block's
/// matrix (rows in register order) as the twelve words after a node
/// frame's scale: its forward, left, up and position columns.
fn frame(m: &dyn GuestMemory, matrix: u32) -> Result<[u32; 12], Error> {
    let mut rows = [0u32; 12];
    for (n, w) in rows.iter_mut().enumerate() {
        *w = m.u32(matrix.wrapping_add(4 * n as u32))?;
    }
    Ok(std::array::from_fn(|i| rows[(i % 3) * 4 + i / 3]))
}

/// The frame's determinant, as `0x000239a8`..`0x00023a27` (and
/// `0x00023ad1`..`0x00023b50`) make it.
fn determinant(sse: &mut Sse, f: &[u32; 12]) -> Result<u32, Error> {
    let a = sse.mul(f[5], f[1])?;
    let a = sse.mul(a, f[6])?;
    let b = sse.mul(f[2], f[7])?;
    let b = sse.mul(b, f[3])?;
    let c = sse.mul(f[8], f[4])?;
    let c = sse.mul(c, f[0])?;
    let d = sse.mul(f[5], f[7])?;
    let d = sse.mul(d, f[0])?;
    let e = sse.mul(f[8], f[1])?;
    let e = sse.mul(e, f[3])?;
    let g = sse.mul(f[2], f[4])?;
    let g = sse.mul(g, f[6])?;
    let s = sse.add(a, b)?;
    let s = sse.add(s, c)?;
    let s = sse.sub(s, d)?;
    let s = sse.sub(s, e)?;
    sse.sub(s, g)
}

/// `0x00023600`: ECX the object, EAX the model datum, stack the regions'
/// section indices, the region and which of its nodes (0 or 1). The
/// address of that node's position in the object's node matrices, or
/// none (a model of -1, or the section's geometry not resident).
fn node_position(
    m: &dyn GuestMemory, maps: &dyn NodeMaps, object: u32, model: u32, sections: &[u8], region: u32, which: u32,
) -> Result<Option<u32>, Error> {
    if model == NONE {
        return Ok(None);
    }
    let tag = m.u32(m.u32(TAGS)?.wrapping_add((model & 0xffff) << 4).wrapping_add(8))?;
    let index = *sections.get(region as usize).ok_or(Error::Data)?;
    let section = m.u32(tag.wrapping_add(0x28))?.wrapping_add(u32::from(index) * 0x5c);
    let Some(node) = maps.node(m, section, index, which)? else {
        return Ok(None);
    };
    let headers = m.u32(m.u32(OBJECTS)?.wrapping_add(0x44))?;
    let body = m.u32(headers.wrapping_add((object & 0xffff) * 12).wrapping_add(8))?;
    let nodes = i16_at(m, body.wrapping_add(0x116))? as u32;
    Ok(Some(nodes.wrapping_add(u32::from(node) * 0x34).wrapping_add(body).wrapping_add(0x28)))
}

/// Whether the entry samples the lightmap's probes (`0x0002371b`..
/// `0x0002374a`): a lightmap with groups whose first group's structure
/// (`+0x1c` not -1, `+4`) is the active one's (`+8`).
fn lit(m: &dyn GuestMemory) -> Result<bool, Error> {
    let lightmap = m.u32(LIGHTMAP)?;
    if lightmap == 0 || (m.u32(lightmap.wrapping_add(0x80))? as i32) <= 0 {
        return Ok(false);
    }
    let bsp = m.u32(ACTIVE_BSP)?;
    if bsp == 0 {
        return Ok(false);
    }
    let group = m.u32(lightmap.wrapping_add(0x84))?;
    Ok(m.u32(group.wrapping_add(0x1c))? != NONE && m.u32(group.wrapping_add(4))? == m.u32(bsp.wrapping_add(8))?)
}

/// The three channels a region's coefficients are projected from.
struct Light {
    r: Channel,
    g: Channel,
    b: Channel,
    /// Whether they hold a sample: the lit entry's start from the stack's
    /// leftovers until the first probe sample.
    held: bool,
}

/// `0x00023690`: the object's PRT entry for the view, as the object setup
/// makes it once it has built the object's palette (`0x0004b9f6`, for a
/// record whose effect bit 6 says the PRT block is resident). `sections`
/// are the regions' section indices.
///
/// An object with an entry already, a full table (24) or regions holding
/// no matrix give [`Built::Made`] and change nothing more (the last does
/// write the entry's key, step, offsets and counts, and adds no entry); a
/// pool without room for the coefficients gives [`Built::PoolFull`] with
/// the cursor moved as the guest moves it. Otherwise the entry is added:
/// per region, per matrix up to two, the light (the probes' sample at the
/// matrix's node on a lit structure, else a white light down `z`) in the
/// frame of the matrix, over the level's cluster basis, at the pool's
/// cursor.
///
/// Refused ([`Error::Data`]): an SH order other than 3 or 4 (the rotations
/// are of order 3, and read words the light leaves unset below it), more
/// regions than an entry holds, a region past `sections`, and a lit entry
/// whose first sample is not resident (the guest goes on with the stack's
/// leftovers).
pub fn build(m: &mut dyn GuestMemory, fpu: Fpu, call: &Call, sections: &[u8], maps: &dyn NodeMaps) -> Result<Built, Error> {
    let mut sse = Sse { mxcsr: fpu.mxcsr };
    let control = fpu.x87_control;
    let count = m.u32(ENTRY_COUNT)?;
    // 0x000236ad..0x000236e0: the object's entry already.
    for i in 0..(count as i32).clamp(0, MAX_ENTRIES as i32) as u32 {
        if m.u32(ENTRIES + i * ENTRY_SIZE)? == call.object {
            return Ok(Built::Made);
        }
    }
    if count as i32 >= MAX_ENTRIES as i32 {
        return Ok(Built::Made);
    }
    let order = i16_at(m, call.prt.wrapping_add(PRT_ORDER))?;
    if !(3..=4).contains(&order) || call.regions as i32 > REGIONS as i32 {
        return Err(Error::Data);
    }
    let entry = ENTRIES.wrapping_add(count.wrapping_mul(ENTRY_SIZE));
    m.set_u32(entry, call.object)?;
    m.set_u16(entry + ENTRY_STEP, call.step as u16)?;
    let lit = lit(m)?;
    let mut light = Light { r: [0; 16], g: [0; 16], b: [0; 16], held: !lit };
    if !lit {
        // 0x0002374c..0x0002379b.
        let dir = [0, 0, m.u32(LIGHT_Z)?];
        sh::directional_light(
            m, &mut sse, control, order as u32, dir, [WHITE; 3], &mut light.r, Some(&mut light.g), Some(&mut light.b),
        )?;
    }
    // 0x000237a0..0x000237d2: the level, its basis and the shape.
    let levels = m.u32(call.prt.wrapping_add(PRT_LEVEL_COUNT))?.wrapping_sub(1) as i32;
    let level = (5i32.wrapping_sub(call.step as i32)).min(levels);
    let info = m.u32(call.prt.wrapping_add(PRT_LEVELS))?.wrapping_add((level as u32).wrapping_mul(12));
    let basis = m.u32(call.prt.wrapping_add(PRT_BASIS))?.wrapping_add(m.u32(info)?.wrapping_mul(4));
    let pca = i16_at(m, call.prt.wrapping_add(PRT_PCA))?;
    let clusters = i16_at(m, call.prt.wrapping_add(PRT_CLUSTERS))?;
    let shape = pca.wrapping_mul(3).wrapping_add(4).wrapping_mul(clusters) as u32;
    let sum = offsets(m, call.regions, call.palette, entry, shape)?;
    // 0x000237ef..0x00023853: room in the pool.
    let mut bytes = sum.wrapping_mul(shape).wrapping_shl(2) as i32;
    if bytes == 0 {
        return Ok(Built::Made);
    }
    let rem = bytes.wrapping_rem(4);
    if rem != 0 {
        bytes = bytes.wrapping_sub(rem).wrapping_add(4);
    }
    let cursor = m.u32(POOL_CURSOR)?;
    let end = bytes.wrapping_add(cursor as i32);
    if end > POOL_LIMIT {
        return Ok(Built::PoolFull);
    }
    let datum = cursor & 0x0fff_ffff;
    m.set_u32(POOL_CURSOR, end as u32)?;
    m.set_u32(entry + ENTRY_POOL, datum)?;
    let mut out = datum.wrapping_add(POOL);
    let probes = |m: &dyn GuestMemory| -> Result<u32, Error> { Ok(m.u32(m.u32(LIGHTMAP)?.wrapping_add(0x84))?.wrapping_add(0x38)) };
    let shape_bytes = shape.wrapping_mul(4);
    for i in 0..(call.regions as i32).max(0) as u32 {
        let pair = call.palette.wrapping_add(BLOCK_PAIRS + 4 * i);
        let matrices = m.u16(pair.wrapping_add(2))?;
        if matrices == 0 {
            continue;
        }
        let first = i16_at(m, pair)?;
        let matrix = call.palette.wrapping_add(BLOCK_MATRICES).wrapping_add((first.wrapping_mul(MATRIX_STRIDE as i32)) as u32);
        let f = frame(m, matrix)?;
        if lit {
            let probes = probes(m)?;
            sample(m, &mut sse, control, maps, call, sections, i, 0, probes, entry, &mut light)?;
        }
        let det = determinant(&mut sse, &f)?;
        let rotation = rotate::rotation(m, &mut sse, control, &f, det)?;
        region(m, &mut sse, control, call.prt, basis, &rotation, &light, out)?;
        out = out.wrapping_add(shape_bytes);
        if matrices <= 1 {
            continue;
        }
        // 0x00023ac5..: the region's second matrix.
        let f = frame(m, matrix.wrapping_add(MATRIX_STRIDE))?;
        let det = determinant(&mut sse, &f)?;
        let rotation = rotate::rotation(m, &mut sse, control, &f, det)?;
        if lit {
            let probes = probes(m)?;
            sample(m, &mut sse, control, maps, call, sections, i, 1, probes, entry, &mut light)?;
        }
        region(m, &mut sse, control, call.prt, basis, &rotation, &light, out)?;
        out = out.wrapping_add(shape_bytes);
    }
    m.set_u32(ENTRY_COUNT, count.wrapping_add(1))?;
    Ok(Built::Made)
}

/// `0x0002394d`..`0x000239a3` (and `0x00023b6a`..`0x00023bd0`): the
/// probes' sample at node `which` of region `i`, into the channels and
/// the entry's vector; nothing when the node's section is not resident.
#[allow(clippy::too_many_arguments)]
fn sample(
    m: &mut dyn GuestMemory, sse: &mut Sse, control: u16, maps: &dyn NodeMaps, call: &Call, sections: &[u8], i: u32,
    which: u32, probes: u32, entry: u32, light: &mut Light,
) -> Result<(), Error> {
    let Some(at) = node_position(m, maps, call.object, call.model, sections, i, which)? else {
        return Ok(());
    };
    let position = [m.u32(at)?, m.u32(at.wrapping_add(4))?, m.u32(at.wrapping_add(8))?];
    let order = m.u8(call.prt.wrapping_add(PRT_ORDER))?;
    let vector_at = entry + ENTRY_VECTOR;
    let mut vector = [m.u32(vector_at)?, m.u32(vector_at + 4)?, m.u32(vector_at + 8)?];
    probe::sample(m, sse, control, position, probes, order, &mut light.r, &mut light.g, &mut light.b, &mut vector)?;
    for (n, w) in vector.iter().enumerate() {
        m.set_u32(vector_at + 4 * n as u32, *w)?;
    }
    light.held = true;
    Ok(())
}

/// `0x00023a39`..`0x00023aa2` (and `0x00023bd5`..`0x00023c43`): the light
/// rotated by `rotation`, channel by channel, then projected at `out`.
#[allow(clippy::too_many_arguments)]
fn region(
    m: &mut dyn GuestMemory, sse: &mut Sse, control: u16, prt: u32, basis: u32, rotation: &rotate::Rotation, light: &Light,
    out: u32,
) -> Result<(), Error> {
    if !light.held {
        return Err(Error::Data);
    }
    let mut r = [0; 16];
    let mut g = [0; 16];
    let mut b = [0; 16];
    rotate::rotate(m, sse, control, rotation, ROTATE_ORDER, &light.r, &mut r)?;
    rotate::rotate(m, sse, control, rotation, ROTATE_ORDER, &light.g, &mut g)?;
    rotate::rotate(m, sse, control, rotation, ROTATE_ORDER, &light.b, &mut b)?;
    project::project(m, sse, control, prt, basis, &r, &g, &b, out)
}
