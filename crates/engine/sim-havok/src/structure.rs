//! The polygon that a structure child builds from a BSP surface's edge ring
//! (docs/engine/sim-havok/havok-structure.md). Keep vertex order and all four SSE
//! lanes, including the feature ID in w.
//!
//! [`build`] is the builder `0x001edd00` on a [`Mem`] (a [`Journal`], or the
//! guest itself): every byte it stores in the shape, in its order, from the
//! collision BSP's surface, edge and vertex blocks. Every child-shape getter of the structure's
//! containers reaches the polygon through it (`0x001ee4d0`, the
//! collection's `vt[+0x34]`; `0x001ee500`; `0x001ef99b`).
use crate::mem::Journal;
use simd::{Xm, addss, comiss, mulss, ucomiss};

pub type Vertex = [u32; 4];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transform {
    pub scale: u32,
    pub basis: [[u32; 3]; 3],
    pub translation: [u32; 3],
}

fn mul(mxcsr: &mut u32, left: u32, right: u32) -> Result<u32, Xm> {
    mulss(mxcsr, left.into(), right).map(|v| v as u32)
}

fn add(mxcsr: &mut u32, left: u32, right: u32) -> Result<u32, Xm> {
    addss(mxcsr, left.into(), right).map(|v| v as u32)
}

impl Transform {
    fn point(&self, mut point: [u32; 3], one: u32, mxcsr: &mut u32) -> Result<[u32; 3], Xm> {
        // Skip scaling only on an ordered equal comparison.
        if ucomiss(mxcsr, self.scale, one)? != 0x40 {
            for p in &mut point {
                *p = mul(mxcsr, self.scale, *p)?;
            }
        }
        let mut out = [0; 3];
        for (i, coord) in out.iter_mut().enumerate() {
            let z = mul(mxcsr, self.basis[2][i], point[2])?;
            let y = mul(mxcsr, self.basis[1][i], point[1])?;
            let zy = add(mxcsr, z, y)?;
            let x = mul(mxcsr, self.basis[0][i], point[0])?;
            let zyx = add(mxcsr, zy, x)?;
            *coord = add(mxcsr, zyx, self.translation[i])?;
        }
        Ok(out)
    }
}

/// The convex polygon shape's vtable (type `0x18`).
pub const POLYGON_VTABLE: u32 = 0x0045_60b8;
/// The empty shape's vtable: what the level's child getters give a key
/// they reject (`0x001ef950`; `+0x06` one reference, `+0x08` 0), and what
/// the builder's entry answers when the call has no defined answer
/// ([`Refusal`]).
pub const EMPTY_VTABLE: u32 = 0x0045_6134;
/// The word the builder copies into the shape's radius.
pub const POLYGON_RADIUS: u32 = 0x0047_f068;
/// The `1.0` the scale is compared with.
pub const ONE: u32 = 0x0045_dbc0;
/// The high bits of every vertex's feature ID (`w`).
pub const FEATURE_BITS: u32 = 0x3f00_0000;
/// The collision BSP's surface, edge and vertex blocks (`count`, `address`
/// pairs) and their strides.
pub const BSP_SURFACES: u32 = 0x2c;
pub const BSP_EDGES: u32 = 0x34;
pub const BSP_VERTICES: u32 = 0x3c;
/// The longest ring that closes. The next edge is a function of the edge
/// (its right surface fixes the side), and an edge index is a half-word, so
/// a walk that has taken this many edges without returning to the first
/// has repeated one: retail's loop never ends and the build refuses
/// ([`Refusal::Ring`]). A ring of any shorter length builds, the shape's
/// vertices and feature words growing past the header as retail's stores do.
pub const MAX_RING: u32 = 1 << 16;

/// The shape's fields, by byte offset.
pub mod field {
    pub const VTABLE: u32 = 0x00;
    /// A half-word, set to 1.
    pub const REFERENCES: u32 = 0x06;
    pub const TAIL: u32 = 0x08;
    pub const RADIUS: u32 = 0x0c;
    pub const SURFACE: u32 = 0x10;
    pub const COUNT: u32 = 0x14;
    /// The surface's half-word `+6`, its byte `+4`, then the flag argument.
    pub const MATERIAL: u32 = 0x18;
    pub const SURFACE_FLAGS: u32 = 0x1a;
    pub const FLAG: u32 = 0x1b;
    pub const OWNER: u32 = 0x1c;
    pub const VERTICES: u32 = 0x20;
}

/// The builder's arguments: the shape in ecx, the transform in edi (zero
/// for none), then five stack words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Args {
    pub shape: u32,
    pub transform: u32,
    pub bsp: u32,
    pub flag: u8,
    pub owner: u32,
    pub surface: u32,
    pub tail: u32,
}

/// Why a build has no shape to give: each is a case where retail's
/// `0x001edd00` faults, traps or never returns, so the call has no defined
/// answer. The entry (`engine::sim_physics::structure_polygon`) logs the
/// reason once as a gap and answers the empty shape; the builder never
/// hands a call back to lifted code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A word the builder reads is unmapped: retail's load page-faults.
    Fault,
    /// The ring does not close within [`MAX_RING`] edges: retail's loop
    /// never ends, storing up through memory until a store faults.
    Ring,
    /// A transform raised an unmasked SSE exception: retail's instruction
    /// traps (`#XM`).
    Float,
    /// A store lands in memory that is not plain writable: retail's store
    /// page-faults. Found by the entry, which knows the guest's mappings.
    Unwritable,
    /// A store lands in the builder's own frame (its saved registers, the
    /// return address, or the arguments it reads back each edge): retail
    /// returns through, or walks on, words the shape overwrote. Found by
    /// the entry, which knows esp.
    Frame,
}

impl Refusal {
    pub const ALL: [Refusal; 5] = [Self::Fault, Self::Ring, Self::Float, Self::Unwritable, Self::Frame];

    pub fn name(self) -> &'static str {
        match self {
            Self::Fault => "fault",
            Self::Ring => "ring",
            Self::Float => "float",
            Self::Unwritable => "unwritable",
            Self::Frame => "frame",
        }
    }
}

/// The memory the builder reads and stores through, at any alignment and
/// in retail's order: a [`Journal`] (the stores held until the caller
/// applies them) or, through an adapter, the guest itself.
pub trait Mem {
    /// `bytes` (1, 2 or 4) little-endian bytes at `at`; `None` when any is
    /// unmapped.
    fn read(&self, at: u32, bytes: u32) -> Option<u32>;
    /// The low `bytes` bytes of `v` stored at `at`; `None` when the store
    /// cannot be made.
    fn write(&mut self, at: u32, bytes: u32, v: u32) -> Option<()>;
}

impl Mem for Journal<'_> {
    fn read(&self, at: u32, bytes: u32) -> Option<u32> {
        if bytes == 4 && at & 3 == 0 {
            return self.get(at);
        }
        self.load(at, bytes)
    }

    fn write(&mut self, at: u32, bytes: u32, v: u32) -> Option<()> {
        if bytes == 4 && at & 3 == 0 {
            return self.put(at, v);
        }
        self.store(at, bytes, v)
    }
}

fn word(m: &impl Mem, at: u32) -> Result<u32, Refusal> {
    m.read(at, 4).ok_or(Refusal::Fault)
}

fn half(m: &impl Mem, at: u32) -> Result<u32, Refusal> {
    m.read(at, 2).ok_or(Refusal::Fault)
}

fn byte(m: &impl Mem, at: u32) -> Result<u32, Refusal> {
    m.read(at, 1).ok_or(Refusal::Fault)
}

/// A store the memory refuses: a journal holds any store, so this is the
/// guest refusing one directly.
fn put(m: &mut impl Mem, at: u32, v: u32) -> Result<(), Refusal> {
    m.write(at, 4, v).ok_or(Refusal::Unwritable)
}

fn put_part(m: &mut impl Mem, at: u32, v: u32, bytes: u32) -> Result<(), Refusal> {
    m.write(at, bytes, v).ok_or(Refusal::Unwritable)
}

impl Transform {
    /// The 13 words at `at`: the scale, the basis by input axis, the
    /// translation.
    pub fn read(m: &impl Mem, at: u32) -> Option<Self> {
        let w = |off: u32| m.read(at.wrapping_add(off), 4);
        let mut basis = [[0; 3]; 3];
        for (r, row) in basis.iter_mut().enumerate() {
            for (i, v) in row.iter_mut().enumerate() {
                *v = w(4 + 0xc * r as u32 + 4 * i as u32)?;
            }
        }
        Some(Self { scale: w(0)?, basis, translation: [w(0x28)?, w(0x2c)?, w(0x30)?] })
    }
}

/// [`build_in`] under `mxcsr`, its exception flags dropped.
pub fn build(m: &mut impl Mem, a: &Args, mxcsr: u32) -> Result<u32, Refusal> {
    let mut env = mxcsr;
    build_in(m, a, &mut env)
}

/// The whole builder: the shape's header, then each ring vertex from the
/// surface's first edge, taking each edge's start or end and next edge by
/// which side names the surface, until the ring is back at its first edge;
/// then the surface's material and flag bytes and the tail word. Every
/// access is made at the alignment retail makes it, an unaligned shape or
/// record included, and every store in retail's order, so a ring longer
/// than the caller's buffer overwrites what follows it as retail's does.
/// A transform runs under `mxcsr`, which collects the exception flags its
/// arithmetic raises; only an unmasked exception that is raised refuses.
/// Returns the vertex count.
pub fn build_in(m: &mut impl Mem, a: &Args, mxcsr: &mut u32) -> Result<u32, Refusal> {
    use field::*;
    let shape = |off: u32| a.shape.wrapping_add(off);
    // 0x001edd03: the radius and the 1.0, both read before any store.
    let radius = word(m, POLYGON_RADIUS)?;
    let one = word(m, ONE)?;
    put(m, shape(TAIL), 0)?;
    put(m, shape(COUNT), 0)?;
    put_part(m, shape(FLAG), u32::from(a.flag), 1)?;
    put(m, shape(OWNER), a.owner)?;
    put_part(m, shape(REFERENCES), 1, 2)?;
    put(m, shape(RADIUS), radius)?;
    put(m, shape(VTABLE), POLYGON_VTABLE)?;
    put(m, shape(SURFACE), a.surface)?;
    let record = word(m, a.bsp.wrapping_add(BSP_SURFACES))?.wrapping_add(a.surface.wrapping_mul(8));
    let first = half(m, record.wrapping_add(2))?;
    let mut edge = first;
    let mut vertices = 0;
    loop {
        if vertices == MAX_RING {
            return Err(Refusal::Ring);
        }
        let e = word(m, a.bsp.wrapping_add(BSP_EDGES))?.wrapping_add(edge.wrapping_mul(12));
        // 0x001edd6c: the edge's right surface, sign-extended, against the
        // surface argument.
        let right = half(m, e.wrapping_add(0xa))? as u16 as i16 as i32 as u32;
        let side = u32::from(right == a.surface);
        let vertex = half(m, e.wrapping_add(2 * side))?;
        let at = word(m, a.bsp.wrapping_add(BSP_VERTICES))?.wrapping_add(vertex << 4);
        let p = [word(m, at)?, word(m, at.wrapping_add(4))?, word(m, at.wrapping_add(8))?];
        let p = if a.transform == 0 {
            p
        } else {
            let t = Transform::read(m, a.transform).ok_or(Refusal::Fault)?;
            t.point(p, one, mxcsr).map_err(|Xm| Refusal::Float)?
        };
        let count = word(m, shape(COUNT))?;
        let slot = shape(VERTICES).wrapping_add(count.wrapping_mul(16));
        for (i, v) in p.into_iter().chain([0]).enumerate() {
            put(m, slot.wrapping_add(4 * i as u32), v)?;
        }
        let count = word(m, shape(COUNT))?;
        put(m, shape(0x2c).wrapping_add(count << 4), count | FEATURE_BITS)?;
        let count = word(m, shape(COUNT))?;
        put(m, shape(COUNT), count.wrapping_add(1))?;
        vertices += 1;
        let next = half(m, e.wrapping_add(2 * side + 4))?;
        if next == first {
            break;
        }
        edge = next;
    }
    // 0x001edea5: the record's half-word `+6` and byte `+4`, then the tail.
    let material = half(m, record.wrapping_add(6))?;
    put_part(m, shape(MATERIAL), material, 2)?;
    let flags = byte(m, record.wrapping_add(4))?;
    put_part(m, shape(SURFACE_FLAGS), flags, 1)?;
    put(m, shape(TAIL), a.tail)?;
    Ok(vertices)
}

/// The tail word (`+0x08`) of a live face's polygon: none.
///
/// Retail's level getter `0x001ef950` passes the key as the tail, and Halo's
/// cast collector `0x001822f0` (a vehicle's wheels) decodes a polygon's
/// nonzero tail itself (`0x001824d3`): type 1 as a surface of the structure
/// BSP, every other type as type 5, a surface (`tail >> 16 & 0x1fff`) of the
/// instanced geometry `tail & 0xffff`, whose plane it fetches through tables
/// it does not bound. A live key is type 6 and names neither. With no tail
/// (`0x001824dc`) the collector reads no table: it keeps the contact's own
/// normal and takes the material from the polygon's `+0x18` and `+0x1c`
/// (`0x001ee410`), as it does for a polygon a collision model's own
/// collection builds (`0x001ee4d0`, tail 0). See
/// `docs/engine/sim-havok/havok-structure.md`, "Live hull faces".
pub const LIVE_TAIL: u32 = 0;

/// A live hull face's polygon, in the fields and order [`build`] writes them
/// (`field::*`), with no BSP to walk: vtable [`POLYGON_VTABLE`], one
/// reference, the radius word at [`POLYGON_RADIUS`], the surface word `key`,
/// the tail [`LIVE_TAIL`], the count, `material`, surface flags 0, flag 1,
/// owner `-1` (the level's type 1 child but for the tail), then vertex `i` as
/// `x, y, z` and `w = FEATURE_BITS | i`. `ring` is wound as the level's
/// surfaces are: counter-clockwise seen from the side the surface faces.
/// Writes `0x20 + 16 * ring.len()` bytes at any alignment and bounds
/// nothing, as [`build`]. Refuses an empty or over-long ring ([`Refusal::Ring`]).
/// Returns the vertex count.
pub fn build_live(j: &mut Journal, shape: u32, key: u32, ring: &[[f32; 3]], material: u16) -> Result<u32, Refusal> {
    build_live_bits(j, shape, key, ring.iter().map(|p| p.map(f32::to_bits)), material)
}

/// [`build_live`] over a ring held as `x, y, z` bit patterns, written as
/// they are: a wide structure's collidable (`level_geo::StructureGeo`),
/// whose ring is the builder's, keeps every bit of it.
pub fn build_live_bits(
    j: &mut Journal,
    shape: u32,
    key: u32,
    ring: impl ExactSizeIterator<Item = [u32; 3]>,
    material: u16,
) -> Result<u32, Refusal> {
    use field::*;
    let len = ring.len();
    if len == 0 || len as u64 > u64::from(MAX_RING) {
        return Err(Refusal::Ring);
    }
    let at = |off: u32| shape.wrapping_add(off);
    let radius = word(j, POLYGON_RADIUS)?;
    put(j, at(TAIL), LIVE_TAIL)?;
    put(j, at(COUNT), 0)?;
    // Flag 1 (byte 3), surface flags 0 (byte 2), material (half 0).
    put(j, at(MATERIAL), 1 << 24 | u32::from(material))?;
    put(j, at(OWNER), u32::MAX)?;
    put_part(j, at(REFERENCES), 1, 2)?;
    put(j, at(RADIUS), radius)?;
    put(j, at(VTABLE), POLYGON_VTABLE)?;
    put(j, at(SURFACE), key)?;
    for (i, p) in ring.enumerate() {
        let slot = at(VERTICES).wrapping_add(16 * i as u32);
        for (k, x) in p.into_iter().enumerate() {
            put(j, slot.wrapping_add(4 * k as u32), x)?;
        }
        put(j, slot.wrapping_add(12), FEATURE_BITS | i as u32)?;
        put(j, at(COUNT), i as u32 + 1)?;
    }
    Ok(len as u32)
}

/// Source ring in the surface's winding, with the selected endpoint first.
pub fn polygon(
    ring: impl Iterator<Item = [u32; 3]>,
    transform: Option<&Transform>,
    one: u32,
    feature_bits: u32,
    mxcsr: &mut u32,
) -> Result<Vec<Vertex>, Xm> {
    ring.enumerate().map(|(index, p)| {
        let [x, y, z] = match transform {
            Some(t) => t.point(p, one, mxcsr)?,
            None => p,
        };
        Ok([x, y, z, feature_bits | index as u32])
    }).collect()
}

/// The fourth product is discarded by the reduction, but it still raises
/// exceptions. Strictly greater keeps the earliest vertex on ties.
pub fn support(
    vertices: &[Vertex],
    direction: Vertex,
    mut best: u32,
    mxcsr: &mut u32,
) -> Result<usize, Xm> {
    let mut selected = 0;
    for (i, vertex) in vertices.iter().enumerate() {
        let mut product = [0; 4];
        for axis in 0..4 {
            product[axis] = mul(mxcsr, vertex[axis], direction[axis])?;
        }
        let yx = add(mxcsr, product[1], product[0])?;
        let dot = add(mxcsr, product[2], yx)?;
        if comiss(mxcsr, dot, best)? == 0 {
            best = dot;
            selected = i;
        }
    }
    Ok(selected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::Words;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Heap(HashMap<u32, u32>);

    impl Words for Heap {
        fn get(&self, addr: u32) -> Option<u32> {
            self.0.get(&addr).copied().or(Some(0))
        }
    }

    const BSP: u32 = 0x1000;
    const SHAPE: u32 = 0x8000;

    /// A triangle: surface 1 on the left of edges 0 and 2 and on the right
    /// of edge 1, whose start and end the builder swaps.
    fn triangle() -> Heap {
        let mut h = Heap::default();
        let (surfaces, edges, vertices) = (0x2000, 0x3000, 0x4000);
        h.0.insert(BSP + BSP_SURFACES, surfaces);
        h.0.insert(BSP + BSP_EDGES, edges);
        h.0.insert(BSP + BSP_VERTICES, vertices);
        // Surface 1: first edge 0, flags byte 0x55, material 0x1234.
        h.0.insert(surfaces + 8, 0);
        h.0.insert(surfaces + 12, 0x1234_0055);
        // Edge: start, end, forward, reverse, left, right.
        let edge = |h: &mut Heap, i: u32, w: [u32; 6]| {
            let at = edges + 12 * i;
            h.0.insert(at, w[0] | w[1] << 16);
            h.0.insert(at + 4, w[2] | w[3] << 16);
            h.0.insert(at + 8, w[4] | w[5] << 16);
        };
        edge(&mut h, 0, [0, 1, 1, 9, 1, 7]);
        edge(&mut h, 1, [0, 2, 9, 2, 7, 1]);
        edge(&mut h, 2, [1, 2, 0, 9, 1, 7]);
        for (v, p) in [[1.0f32, 0., 0.], [0., 1., 0.], [0., 0., 1.]].into_iter().enumerate() {
            for (k, x) in p.into_iter().enumerate() {
                h.0.insert(vertices + 16 * v as u32 + 4 * k as u32, x.to_bits());
            }
        }
        h.0.insert(POLYGON_RADIUS, 0x3c23_d70a);
        h
    }

    #[test]
    fn a_ring_is_laid_out_as_the_builder_lays_it() {
        let h = triangle();
        let mut j = Journal::new(&h);
        let a = Args { shape: SHAPE, transform: 0, bsp: BSP, flag: 0xab, owner: 0xffff_ffff, surface: 1, tail: 0x77 };
        assert_eq!(build(&mut j, &a, simd::MXCSR_DEFAULT), Ok(3));
        let w = |off: u32| j.get(SHAPE + off).unwrap();
        assert_eq!((w(0), w(4) >> 16, w(8), w(0xc), w(0x10), w(0x14)), (POLYGON_VTABLE, 1, 0x77, 0x3c23_d70a, 1, 3));
        assert_eq!((w(0x18), w(0x1c)), (0xab55_1234, 0xffff_ffff));
        // Edge 0 from its start, edge 1 from its end (vertex 2), edge 2.
        let xs: Vec<u32> = (0..3).map(|i| [w(0x20 + 16 * i), w(0x24 + 16 * i), w(0x28 + 16 * i)].iter().position(|&b| b == 1f32.to_bits()).unwrap() as u32).collect();
        assert_eq!(xs, [0, 2, 1]);
        assert_eq!((0..3).map(|i| w(0x2c + 16 * i)).collect::<Vec<_>>(), [FEATURE_BITS, FEATURE_BITS | 1, FEATURE_BITS | 2]);
    }

    #[test]
    fn a_live_square_is_laid_out_word_for_word() {
        let h = triangle();
        let mut j = Journal::new(&h);
        let key = 0xc001_0005;
        let ring = [[0.0f32, 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]];
        assert_eq!(build_live(&mut j, SHAPE, key, &ring, 0x1234), Ok(4));
        let mut want: Vec<(u32, u32)> = vec![
            (0x00, POLYGON_VTABLE),
            (0x04, 1 << 16),
            // No tail: `0x001822f0` would decode the key as an instance's surface.
            (0x08, LIVE_TAIL),
            (0x0c, 0x3c23_d70a),
            (0x10, key),
            (0x14, 4),
            (0x18, 1 << 24 | 0x1234),
            (0x1c, u32::MAX),
        ];
        for (i, p) in ring.iter().enumerate() {
            let at = 0x20 + 16 * i as u32;
            want.extend([(at, p[0].to_bits()), (at + 4, p[1].to_bits()), (at + 8, p[2].to_bits()), (at + 12, FEATURE_BITS | i as u32)]);
        }
        let got: Vec<(u32, u32)> = j.finish().into_iter().map(|(a, v)| (a - SHAPE, v)).collect();
        assert_eq!(got, want);
        let mut j = Journal::new(&h);
        assert_eq!(build_live(&mut j, SHAPE, key, &[], 0), Err(Refusal::Ring));
        let mut moved = Journal::new(&h);
        assert_eq!(build_live(&mut moved, SHAPE + 2, key, &ring, 0), Ok(4));
        assert_eq!(moved.load(SHAPE + 2 + 0x10, 4), Some(key));
    }

    #[test]
    fn a_ring_of_bits_is_written_as_the_float_ring_and_as_the_builder_walks_it() {
        let h = triangle();
        let ring = [[0.0f32, 0., 0.], [1., 0., 0.], [1., 1., 0.]];
        let key = 0xe001_0002;
        let mut floats = Journal::new(&h);
        build_live(&mut floats, SHAPE, key, &ring, 9).unwrap();
        let mut bits = Journal::new(&h);
        build_live_bits(&mut bits, SHAPE, key, ring.iter().map(|p| p.map(f32::to_bits)), 9).unwrap();
        assert_eq!(bits.finish(), floats.finish());
        // A bit pattern no float operation makes is kept as it is.
        let odd = [[0x7fa0_0001, 0x8000_0000, 1], [2, 3, 4], [5, 6, 7]];
        let mut j = Journal::new(&h);
        assert_eq!(build_live_bits(&mut j, SHAPE, key, odd.into_iter(), 0), Ok(3));
        assert_eq!((j.get(SHAPE + 0x20), j.get(SHAPE + 0x24), j.get(SHAPE + 0x28)), (Some(0x7fa0_0001), Some(0x8000_0000), Some(1)));
        assert_eq!(build_live_bits(&mut j, SHAPE, key, std::iter::empty(), 0), Err(Refusal::Ring));
        // The builder's walk of the triangle, its vertices taken as bits:
        // the same vertex words.
        let mut walked = Journal::new(&h);
        let a = Args { shape: SHAPE, transform: 0, bsp: BSP, flag: 1, owner: u32::MAX, surface: 1, tail: 0 };
        assert_eq!(build(&mut walked, &a, simd::MXCSR_DEFAULT), Ok(3));
        let vertex = |j: &Journal, i: u32| [0, 4, 8, 12].map(|k| j.get(SHAPE + 0x20 + 16 * i + k).unwrap());
        let points: Vec<[u32; 3]> = (0..3).map(|i| { let v = vertex(&walked, i); [v[0], v[1], v[2]] }).collect();
        let mut live = Journal::new(&h);
        build_live_bits(&mut live, SHAPE, key, points.iter().copied(), 0).unwrap();
        for i in 0..3 {
            assert_eq!(vertex(&live, i), vertex(&walked, i), "vertex {i}");
        }
    }

    #[test]
    fn a_ring_that_never_closes_and_a_raised_unmasked_exception_refuse() {
        let mut h = triangle();
        // Edge 2's forward edge goes back to edge 1, never to 0.
        h.0.insert(0x3000 + 24 + 4, 1 | 9 << 16);
        let a = Args { shape: SHAPE, transform: 0, bsp: BSP, flag: 0, owner: 0, surface: 1, tail: 0 };
        assert_eq!(build(&mut Journal::new(&h), &a, simd::MXCSR_DEFAULT), Err(Refusal::Ring));
        // An unmasked invalid with nothing invalid to raise builds, and the
        // flags the arithmetic raised are collected.
        let mut h = triangle();
        let a = Args { transform: 0x9000, ..a };
        h.0.insert(0x9000, 2f32.to_bits());
        let mut env = 0x1f00;
        assert_eq!(build_in(&mut Journal::new(&h), &a, &mut env), Ok(3));
        assert_eq!(env & !0x3f, 0x1f00);
        // A signalling NaN scale raises it at the scale's compare: `#XM`.
        h.0.insert(0x9000, 0x7fa0_0000);
        assert_eq!(build(&mut Journal::new(&h), &a, 0x1f00), Err(Refusal::Float));
        let mut env = simd::MXCSR_DEFAULT;
        assert_eq!(build_in(&mut Journal::new(&h), &a, &mut env), Ok(3));
        assert_ne!(env & simd::IE, 0, "masked, it is a flag");
    }

    /// An unaligned shape is written as retail's unaligned stores write
    /// it: the aligned build's bytes, two bytes on.
    #[test]
    fn an_unaligned_shape_is_the_aligned_one_moved() {
        let h = triangle();
        let a = Args { shape: SHAPE, transform: 0, bsp: BSP, flag: 0xab, owner: 0x1234_5678, surface: 1, tail: 0x77 };
        let mut aligned = Journal::new(&h);
        assert_eq!(build(&mut aligned, &a, simd::MXCSR_DEFAULT), Ok(3));
        let mut moved = Journal::new(&h);
        assert_eq!(build(&mut moved, &Args { shape: SHAPE + 2, ..a }, simd::MXCSR_DEFAULT), Ok(3));
        for off in 0..0x50 {
            assert_eq!(moved.byte(SHAPE + 2 + off), aligned.byte(SHAPE + off), "byte {off:#x}");
        }
    }

    /// A word the builder reads that no memory holds refuses as a fault.
    #[test]
    fn an_unmapped_read_is_a_fault() {
        struct Hole(Heap);
        impl Words for Hole {
            fn get(&self, addr: u32) -> Option<u32> {
                (!(0x4000..0x5000).contains(&addr)).then(|| self.0.get(addr)).flatten()
            }
        }
        let h = Hole(triangle());
        let a = Args { shape: SHAPE, transform: 0, bsp: BSP, flag: 0, owner: 0, surface: 1, tail: 0 };
        assert_eq!(build(&mut Journal::new(&h), &a, simd::MXCSR_DEFAULT), Err(Refusal::Fault));
        assert_eq!(Refusal::ALL.map(Refusal::name), ["fault", "ring", "float", "unwritable", "frame"]);
    }

    #[test]
    fn transform_uses_guest_axis_order() {
        let large = 1e20f32;
        let transform = Transform {
            scale: 1f32.to_bits(),
            basis: [[1., 1., 1.], [-large, -large, -large], [large; 3]].map(|v| v.map(f32::to_bits)),
            translation: [(-0.5f32).to_bits(); 3],
        };
        let mut env = simd::MXCSR_DEFAULT;
        let result = polygon([[1f32.to_bits(); 3]; 2].into_iter(), Some(&transform),
            1f32.to_bits(), 0x100, &mut env).unwrap();
        assert_eq!(result[0], [0.5f32.to_bits(), 0.5f32.to_bits(), 0.5f32.to_bits(), 0x100]);
        assert_eq!(result[1][3], 0x101);
    }

    #[test]
    fn support_preserves_first_tie_and_unused_lane_exceptions() {
        let vertices = [[1., 0., 0., 0.], [2., 2., 0., 3.], [2., -2., 0., 5.]]
            .map(|v| v.map(f32::to_bits));
        let mut env = simd::MXCSR_DEFAULT;
        let direction = [1., 0., 0., f32::INFINITY].map(f32::to_bits);
        assert_eq!(support(&vertices, direction, (-10f32).to_bits(), &mut env).unwrap(), 1);
        assert_ne!(env & simd::IE, 0);
    }
}
