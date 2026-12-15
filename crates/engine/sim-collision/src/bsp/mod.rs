//! A collision BSP decoded from guest memory (docs/formats/tags/collision.md,
//! "BSP element"; the queries are docs/engine/sim-collision/collision-queries.md).
//!
//! The engine names a BSP by a pointer to its eight tag blocks, each a
//! `{count, pointer}` pair: nodes, planes, leaves, references, 2D nodes,
//! surfaces, edges, vertices. [`Bsp::decode`] reads them once into flat
//! arrays in guest numbering (leaf, surface, plane and material indices
//! are guest visible and never renumbered), each id widened to 32 bits as
//! it is read ([`boundary`]):
//!
//! - a node carries its plane inline, so a visit reads one record;
//! - a reference carries its projection row, fixed by its plane's
//!   dominant axis and its flip bit;
//! - a surface carries its edge ring as `(A, B)` vertex pairs in ring order.
//!   Short rings can also hold packed origins and deltas for the inside test.
//!
//! The guest reads none of the counts; the decoder uses them to bound
//! every index. A record the guest would read out of range, a plane
//! that is not ordinary, or a ring that does not close is marked, and a
//! query that reaches it bails to the lifted code, which then reads what
//! retail reads.
//!
//! [`wide`] writes and reads these arrays as a `wgeo` collision block
//! (docs/engine/wide-geometry.md, "The `wgeo` tag"), and
//! [`Bsp::from_wide`] builds a queryable BSP from one with no guest bytes
//! behind it ([`Origin::Wide`]).
//!
//! [`volume`] runs the volume search on a wide BSP, which has no guest
//! bytes for the bridge's register-level port to walk.
use crate::Bail;
use crate::mem::GuestRead;
use sim_core::det::Fp;
use sim_core::lanes::compared1;
use std::cmp::Ordering;
use std::sync::RwLock;

pub mod boundary;
pub mod point;
mod ring;
pub mod segment;
mod store;
pub mod volume;
pub mod wide;
#[cfg(test)]
mod wide_leaf_tests;
pub use crate::store::Column;
pub use wide::{WideBsp, WideEdge, WideVertex, decode_collision, encode_collision};

/// A child word with this bit set is a leaf (`0xffff_ffff`: none, solid).
pub const LEAF: u32 = 0x0080_0000;
pub const NONE: u32 = u32::MAX;
/// Segment recursion the kernel follows before it bails; the point walk
/// takes at most this many steps.
pub const MAX_DEPTH: u32 = 256;
/// Edges a ring may have before the decoder leaves it to the guest
/// (retail rings have at most 8).
pub const MAX_RING: usize = 64;
/// Records per block, and source bytes in all, the decoder accepts.
pub const MAX_COUNT: u32 = 1 << 22;
pub const MAX_BYTES: u64 = 128 << 20;

/// The block header: eight `{count, pointer}` pairs.
pub const HEADER_WORDS: usize = 16;
pub const HEADER_BYTES: u32 = 4 * HEADER_WORDS as u32;

/// The blocks, in header order, with their record sizes.
pub mod block {
    pub const NODES: usize = 0;
    pub const PLANES: usize = 1;
    pub const LEAVES: usize = 2;
    pub const REFS: usize = 3;
    pub const NODES_2D: usize = 4;
    pub const SURFACES: usize = 5;
    pub const EDGES: usize = 6;
    pub const VERTICES: usize = 7;
    pub const STRIDE: [u32; 8] = [8, 16, 4, 4, 16, 8, 12, 16];
}

/// [`Node::bad`] bits: the plane index, or a child that is an internal
/// node index, is out of range.
pub const BAD_PLANE: u8 = 1;
pub const BAD_CHILD: [u8; 2] = [2, 4];
/// A projection row or axis the decoder could not fix.
pub const BAD: u8 = 0xff;
/// [`Surface::flags`] bit 3: a breakable surface, whose state is bit
/// [`Surface::breakable`] of the guest's per-structure breakable mask (the
/// vector test's `0x10` query bit skips it; the ring test reads the mask).
pub const SURFACE_BREAKABLE: u8 = 8;

/// An internal node: the guest's `u16 plane`, then the back and front
/// children as 24-bit signed words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Zeroable, bytemuck::Pod)]
#[repr(C, align(32))]
pub struct Node {
    /// The plane's `nx, ny, nz, d` bits.
    pub plane: [u32; 4],
    /// Back and front, sign-extended from 24 bits as the guest's `sar`.
    pub child: [u32; 2],
    /// The plane index, sign-extended from the guest's `u16` as its
    /// `movsx` reads it ([`boundary::widen_node_plane`]).
    pub plane_index: u32,
    pub bad: u8,
    reserved: [u8; 3],
}

const _: () = assert!(std::mem::size_of::<Node>() == 32);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Zeroable, bytemuck::Pod)]
#[repr(C)]
pub struct Leaf {
    /// The stored byte: bit 0 is the flag ([`Leaf::flag`]), bits 1 to 7
    /// the first reference's bits 16 to 22 ([`Leaf::first`]).
    pub flags: u8,
    pub ref_count: u8,
    /// The first reference's low 16 bits.
    pub first_low: u16,
}

impl Leaf {
    /// Flag bit 0, the one the engine tests (a leaf whose references reach
    /// a two-sided surface).
    pub fn flag(self) -> u8 {
        self.flags & 1
    }

    /// The first 2D reference: 16 bits at `+2` and 7 in the flags byte
    /// (zero on retail; a converted BSP past 65,535 references uses them,
    /// docs/formats/tags/collision.md). `tags::collision::leaf_first` is
    /// the same rule.
    pub fn first(self) -> u32 {
        u32::from(self.first_low) | u32::from(self.flags >> 1) << 16
    }
}

/// A 2D reference: the plane it lies on and whether it is flipped (the
/// guest's bit 15), the root of its 2D tree, and the projection row the
/// matcher uses for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Zeroable, bytemuck::Pod)]
#[repr(C)]
pub struct Ref {
    /// The plane index.
    pub plane: u32,
    /// The root: a 2D node, or a surface ([`boundary::SURFACE`]) or
    /// [`NONE`] as a 2D child is.
    pub node: u32,
    /// `2 * axis + sign`, an index into [`Bsp::projection`]; [`BAD`] when
    /// the plane is out of range or the image's zero is not ordinary.
    pub row: u8,
    /// What the matcher's pick of the row raises each time it runs: IE and
    /// DE of the MXCSR in bits 0 and 1, of the x87 in bits 4 and 5. Zero
    /// unless a normal component is a NaN or subnormal.
    pub flags: u8,
    /// 1 when the plane is flipped ([`Ref::flipped`]).
    pub flip: u8,
    reserved: u8,
}

const _: () = assert!(std::mem::size_of::<Ref>() == 12);

impl Ref {
    pub fn flipped(self) -> bool {
        self.flip != 0
    }
}

/// A 2D node: `a * u + b * v - d`, then the back and front children
/// ([`boundary::SURFACE`] set: a surface, [`NONE`] none, else a 2D node).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Zeroable, bytemuck::Pod)]
#[repr(C)]
pub struct Node2d {
    pub a: u32,
    pub b: u32,
    pub d: u32,
    pub child: [u32; 2],
}

const _: () = assert!(std::mem::size_of::<Node2d>() == 20);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Zeroable, bytemuck::Pod)]
#[repr(C)]
pub struct Surface {
    /// The plane index; [`Surface::flipped`] is the guest's bit 15.
    pub plane: u32,
    pub first_edge: u32,
    pub flags: u8,
    pub breakable: u8,
    pub material: u16,
    /// 1 when the plane is flipped.
    pub flip: u8,
    reserved: [u8; 3],
    /// The ring's first cached edge. [`NONE`] means no predecoded ring.
    /// The scalar path uses `first_edge` and validates closure at query time.
    pub ring: u32,
    pub ring_len: u32,
    /// First packed edge group, or `NONE` if this ring uses scalar tests.
    packed_ring: u32,
}

const _: () = assert!(std::mem::size_of::<Surface>() == 28);

impl Surface {
    pub fn flipped(&self) -> bool {
        self.flip != 0
    }
}

/// One edge of a surface ring as the inside test reads it: vertex A (the
/// end vertex when the edge's right surface is this one, else the start)
/// and vertex B (the other), each `x, y, z` bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Zeroable, bytemuck::Pod)]
#[repr(C)]
pub struct RingEdge {
    pub a: [u32; 3],
    pub b: [u32; 3],
}

/// Image constants the matcher reads besides the BSP: the zero it compares
/// a normal against, and the projection table (three `i16` per row, the
/// `u` and `v` axes first).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Consts {
    pub zero: u32,
    pub projection: [[i16; 3]; 6],
}

impl Consts {
    pub(crate) fn fingerprint(&self, data_hash: u64) -> u64 {
        let mut h = hash(data_hash, &self.zero.to_le_bytes());
        for word in self.projection.iter().flatten() {
            h = hash(h, &word.to_le_bytes());
        }
        h
    }
}

/// Where a [`Bsp`]'s arrays came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Decoded from the guest's eight blocks ([`Bsp::decode`]), or mapped
    /// from the cache file of such a decode.
    Guest,
    /// Built from a `wgeo` collision block ([`Bsp::from_wide`]): no guest
    /// bytes back it. Its header is all zero (the counts of the empty
    /// header the guest keeps, no block pointers), so [`Bsp::block_addr`]
    /// and [`Bsp::plane_addr`] name no guest memory, and a hit carries no
    /// guest plane word ([`Hit::plane`](segment::Hit::plane)).
    Wide,
}

pub struct Bsp {
    /// The guest pointer the engine names the BSP by; on a wide BSP the
    /// name it was built with ([`Bsp::from_wide`]), 0 for none.
    addr: u32,
    header: [u32; HEADER_WORDS],
    origin: Origin,
    mapped_overhead: usize,
    pub nodes: Column<Node>,
    pub planes: Column<[u32; 4]>,
    /// The dominant axis of each plane as the matcher picks it.
    pub axis: Column<u8>,
    pub leaves: Column<Leaf>,
    pub refs: Column<Ref>,
    pub nodes_2d: Column<Node2d>,
    pub surfaces: Column<Surface>,
    /// Optional expanded edges. The world can release them even while a
    /// query holds an Arc to the essential arrays. Only edge arithmetic
    /// runs under the read lock.
    ring: RwLock<Option<ring::Rings>>,
    /// Per projection row, the `u` and `v` axes; [`BAD`] when the image's
    /// table names something else.
    pub projection: [[u8; 2]; 6],
    hash: u64,
    pub(crate) fingerprint: u64,
}

impl std::fmt::Debug for Bsp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bsp")
            .field("addr", &format_args!("{:#010x}", self.addr))
            .field("origin", &self.origin)
            .field("nodes", &self.nodes.len())
            .field("planes", &self.planes.len())
            .field("leaves", &self.leaves.len())
            .field("surfaces", &self.surfaces.len())
            .field("hash", &format_args!("{:#018x}", self.hash))
            .finish()
    }
}

fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn half(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(b[at..at + 2].try_into().unwrap())
}

/// FNV-1a, 64-bit: the source hash the cache checks compare.
pub(crate) fn hash(seed: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(seed, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

pub(crate) const HASH_SEED: u64 = 0xcbf2_9ce4_8422_2325;

/// The projection's axis and sign as the guest picks them for any normal.
pub(crate) struct Pick {
    pub axis: usize,
    pub positive: bool,
    /// The MXCSR flags and the x87 exception flags the pick raises.
    pub flags: (u32, u16),
}

/// The pick in the matcher (`0x1dea57`..`0x1deac9`) and in `0x00120850`:
/// `fld; fabs; fstp m32` per component (a subnormal raises DE, an SNaN IE
/// and is quieted), then `fcomip` of `|z|` with `|y|` and `comiss |z|,
/// |x|` (each `jb`: unordered is below) choose z, and `comiss |y|, |x|`
/// (`jae`) y over x. Then `comiss normal[axis], zero; jbe`: positive only
/// when ordered greater. Every step is exact, so the flags do not depend
/// on the precision or rounding control; only IE and DE can be raised.
pub(crate) fn pick(normal: [u32; 3], zero: u32) -> Pick {
    use sim_core::det::{Fp, X87};
    use std::cmp::Ordering;
    let x = X87::new(0x027f);
    let mut fp = Fp::guest(0x1f80);
    let abs: [u32; 3] = std::array::from_fn(|i| x.store32(x.abs(x.load32(normal[i]))));
    let [ax, ay, az] = abs;
    let at_least = |o: Option<Ordering>| matches!(o, Some(Ordering::Greater | Ordering::Equal));
    let z_over_y = at_least(x.compare(x.load32(az), x.load32(ay), false));
    let axis = if z_over_y && at_least(fp.comiss(az, ax)) {
        2
    } else if at_least(fp.comiss(ay, ax)) {
        1
    } else {
        0
    };
    let positive = fp.comiss(normal[axis], zero) == Some(Ordering::Greater);
    Pick {
        axis,
        positive,
        flags: (fp.mxcsr().unwrap_or_default() & 0x3f, x.flags()),
    }
}

/// [`Ref::flags`] for a pick's flags: IE and DE of the MXCSR in bits 0
/// and 1, of the x87 in bits 4 and 5.
fn ref_flags((sse, x87): (u32, u16)) -> u8 {
    debug_assert_eq!((sse & !3, x87 & !3), (0, 0), "a pick raises only IE and DE");
    (sse & 3) as u8 | ((x87 & 3) as u8) << 4
}

/// A reference's [`Ref::row`] and [`Ref::flags`] for plane `plane`, flipped
/// or not, as the matcher picks them under the image's zero: `2 * axis +
/// (positive != flip)` and the pick's flags, or [`BAD`] and 0 when the
/// plane is out of range or the zero is not ordinary (`zero_ok`).
fn ref_row(planes: &[[u32; 4]], plane: u32, flip: bool, zero: u32, zero_ok: bool) -> (u8, u8) {
    match planes.get(plane as usize) {
        Some(p) if zero_ok => {
            let k = pick([p[0], p[1], p[2]], zero);
            (2 * k.axis as u8 + u8::from(k.positive != flip), ref_flags(k.flags))
        }
        _ => (BAD, 0),
    }
}

impl Bsp {
    /// The eight `{count, pointer}` pairs at `addr`.
    pub fn read_header(g: &impl GuestRead, addr: u32) -> Result<[u32; HEADER_WORDS], Bail> {
        addr.checked_add(HEADER_BYTES - 1).ok_or(Bail::Fault)?;
        let mut b = [0; HEADER_BYTES as usize];
        g.read(addr, &mut b)?;
        Ok(std::array::from_fn(|i| word(&b, 4 * i)))
    }

    pub fn addr(&self) -> u32 {
        self.addr
    }

    pub fn header(&self) -> &[u32; HEADER_WORDS] {
        &self.header
    }

    pub fn origin(&self) -> Origin {
        self.origin
    }

    /// Built from a `wgeo` collision block ([`Origin::Wide`]).
    pub fn is_wide(&self) -> bool {
        self.origin == Origin::Wide
    }

    /// The guest address of block `i`'s records.
    pub fn block_addr(&self, i: usize) -> u32 {
        self.header[2 * i + 1]
    }

    /// The guest address of plane `index`, as the result record stores it
    /// (`planes + (index << 4)`, wrapping like the guest's `shl`/`add`).
    pub fn plane_addr(&self, index: u32) -> u32 {
        self.block_addr(block::PLANES)
            .wrapping_add(index.wrapping_shl(4))
    }

    /// Every guest byte range the decode read: the header and the eight
    /// blocks. None for a wide BSP, which read no guest bytes.
    pub fn sources(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        let ranges = if self.is_wide() { 0 } else { 1 + 8 };
        std::iter::once((self.addr, HEADER_BYTES))
            .chain((0..8).map(|i| {
                (
                    self.header[2 * i + 1],
                    self.header[2 * i].wrapping_mul(block::STRIDE[i]),
                )
            }))
            .take(ranges)
    }

    /// Whether `[addr, addr + len)` overlaps anything the decode read.
    pub fn overlaps(&self, addr: u32, len: u32) -> bool {
        self.sources()
            .any(|(a, n)| crate::mem::overlaps(addr, len, a, n))
    }

    /// The hash of every source byte at decode time; of a wide BSP, of its
    /// columns as the collision block held them.
    pub fn source_hash(&self) -> u64 {
        self.hash
    }

    /// Re-read every source range and compare its hash with the one taken
    /// at decode: false when guest memory under the BSP changed. A wide
    /// BSP has no guest source, so nothing under it can change.
    pub fn verify(&self, g: &impl GuestRead) -> bool {
        if self.is_wide() {
            return true;
        }
        let mut h = HASH_SEED;
        for (a, n) in self.sources() {
            match g.bytes(a, n as usize) {
                Ok(b) => h = hash(h, &b),
                Err(_) => return false,
            }
        }
        h == self.hash
    }

    /// Required decoded array bytes before allocating or reading block bodies.
    pub fn essential_bytes(header: &[u32; HEADER_WORDS]) -> Result<u64, Bail> {
        use std::mem::size_of;
        let sizes = [
            size_of::<Node>(),
            size_of::<[u32; 4]>() + 1,
            size_of::<Leaf>(),
            size_of::<Ref>(),
            size_of::<Node2d>(),
            size_of::<Surface>(),
            0,
            0,
        ];
        let mut raw = 0u64;
        let mut required = 0u64;
        for (i, size) in sizes.into_iter().enumerate() {
            let count = header[2 * i];
            raw += u64::from(count) * u64::from(block::STRIDE[i]);
            if count > MAX_COUNT || raw > MAX_BYTES {
                return Err(Bail::Data);
            }
            required += u64::from(count) * size as u64;
        }
        Ok(required)
    }

    pub(crate) fn scalar_rings(&self) -> bool {
        self.ring
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .is_none()
    }

    /// Release optional edges without cloning essential arrays or waiting
    /// for another query to drop its BSP.
    pub(crate) fn discard_rings(&self) -> usize {
        let old = self.ring.write().unwrap_or_else(|e| e.into_inner()).take();
        old.map_or(0, |ring| ring.footprint())
    }

    /// Bytes reserved by the decoded arrays, including spare vector capacity.
    pub fn footprint(&self) -> usize {
        use std::mem::size_of;
        self.mapped_overhead
            + self.nodes.capacity() * size_of::<Node>()
            + self.planes.capacity() * size_of::<[u32; 4]>()
            + self.axis.capacity()
            + self.leaves.capacity() * size_of::<Leaf>()
            + self.refs.capacity() * size_of::<Ref>()
            + self.nodes_2d.capacity() * size_of::<Node2d>()
            + self.surfaces.capacity() * size_of::<Surface>()
            + self
                .ring
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .map_or(0, ring::Rings::footprint)
    }

    /// Decode the BSP whose header (read at `addr`) is `header`.
    pub fn decode(
        g: &impl GuestRead,
        addr: u32,
        header: [u32; HEADER_WORDS],
        consts: &Consts,
    ) -> Result<Bsp, Bail> {
        Self::decode_with_ring_limit(g, addr, header, consts, crate::world::MAP_BUDGET)
    }

    pub(crate) fn decode_with_ring_limit(
        g: &impl GuestRead,
        addr: u32,
        header: [u32; HEADER_WORDS],
        consts: &Consts,
        ring_bytes: u64,
    ) -> Result<Bsp, Bail> {
        Self::decode_cached(g, addr, header, consts, ring_bytes, None)
    }

    pub(crate) fn decode_cached(
        g: &impl GuestRead,
        addr: u32,
        header: [u32; HEADER_WORDS],
        consts: &Consts,
        ring_bytes: u64,
        directory: Option<&std::path::Path>,
    ) -> Result<Bsp, Bail> {
        let essential = Self::essential_bytes(&header)?;
        let mut h = hash(
            HASH_SEED,
            &header
                .iter()
                .flat_map(|w| w.to_le_bytes())
                .collect::<Vec<_>>(),
        );
        let mut raw: [Vec<u8>; 8] = Default::default();
        for (i, r) in raw.iter_mut().enumerate() {
            let count = header[2 * i];
            *r = g.bytes(header[2 * i + 1], (count * block::STRIDE[i]) as usize)?;
            h = hash(h, r);
        }
        let key = directory
            .filter(|_| cfg!(target_endian = "little") && essential >= store::MIN_BYTES)
            .map(|dir| store::Key::new(dir, &raw, consts));
        if let Some(bsp) = key
            .as_ref()
            .and_then(|k| k.open(addr, header, consts, h, ring_bytes))
        {
            return Ok(bsp);
        }
        let n = |i: usize| raw[i].len() / block::STRIDE[i] as usize;
        let (n_nodes, n_planes) = (n(block::NODES), n(block::PLANES));
        let n_edges = n(block::EDGES);

        let planes: Vec<[u32; 4]> = raw[block::PLANES]
            .as_chunks::<16>()
            .0
            .iter()
            .map(|p| std::array::from_fn(|k| word(p, 4 * k)))
            .collect();
        let axis = planes
            .iter()
            .map(|p| pick([p[0], p[1], p[2]], 0).axis as u8)
            .collect::<Vec<_>>();

        let nodes = raw[block::NODES]
            .as_chunks::<8>()
            .0
            .iter()
            .map(|b| {
                let plane_index = boundary::widen_node_plane(half(b, 0));
                let p = plane_index as i32;
                let mut bad = 0;
                let plane = if p >= 0 && (p as usize) < n_planes {
                    planes[p as usize]
                } else {
                    bad |= BAD_PLANE;
                    [0; 4]
                };
                // The guest reads `i32 at +1 + 3 * side` and shifts it
                // right by 8: bytes 2..5 (back) and 5..8 (front).
                let child = [2usize, 5].map(|at| {
                    let w =
                        u32::from(b[at]) | u32::from(b[at + 1]) << 8 | u32::from(b[at + 2]) << 16;
                    ((w << 8) as i32 >> 8) as u32
                });
                for side in 0..2 {
                    let c = child[side];
                    if c & LEAF == 0 && c as usize >= n_nodes {
                        bad |= BAD_CHILD[side];
                    }
                }
                Node {
                    plane,
                    child,
                    plane_index,
                    bad,
                    reserved: [0; 3],
                }
            })
            .collect();

        let leaves = raw[block::LEAVES]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| Leaf {
                flags: b[0],
                ref_count: b[1],
                first_low: half(b, 2),
            })
            .collect();

        let zero_ok = compared1(consts.zero);
        let refs = raw[block::REFS]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| {
                let (plane, flip) = boundary::widen_plane(half(b, 0));
                let (row, flags) = ref_row(&planes, plane, flip, consts.zero, zero_ok);
                Ref {
                    plane,
                    node: boundary::widen_child(half(b, 2)),
                    row,
                    flags,
                    flip: u8::from(flip),
                    reserved: 0,
                }
            })
            .collect();

        let nodes_2d = raw[block::NODES_2D]
            .as_chunks::<16>()
            .0
            .iter()
            .map(|b| Node2d {
                a: word(b, 0),
                b: word(b, 4),
                d: word(b, 8),
                child: [half(b, 12), half(b, 14)].map(boundary::widen_child),
            })
            .collect();

        let edges = &raw[block::EDGES];
        let vertices = &raw[block::VERTICES];
        let vertex = |i: u16| {
            let at = usize::from(i) * 16;
            let v = vertices.get(at..at + 12).ok_or(Bail::Data)?;
            Ok(std::array::from_fn(|k| word(v, 4 * k)))
        };
        let edge = |i: u32| {
            let at = i as usize * 12;
            edges
                .get(at..at + 12)
                .and_then(|b| b.try_into().ok())
                .ok_or(Bail::Data)
        };
        let max_edges = (ring_bytes / std::mem::size_of::<RingEdge>() as u64) as usize;
        let mut ring = (max_edges != 0 || n(block::SURFACES) == 0).then(Vec::<RingEdge>::new);
        let mut scratch = [RingEdge::default(); MAX_RING];
        let mut surfaces: Vec<_> = raw[block::SURFACES]
            .as_chunks::<8>()
            .0
            .iter()
            .enumerate()
            .map(|(s, b)| {
                let first = u32::from(half(b, 2));
                let (plane, flip) = boundary::widen_plane(half(b, 0));
                let mut start = NONE;
                let mut len = 0;
                if let Some(buffer) = ring.as_mut()
                    && let Ok(n) = read_ring(s as u32, first, n_edges, edge, vertex, &mut scratch)
                {
                    let needed = buffer.len() + n;
                    if needed <= max_edges {
                        if needed > buffer.capacity() {
                            let target = needed
                                .max(buffer.capacity().saturating_mul(2))
                                .min(max_edges);
                            buffer.reserve_exact(target - buffer.len());
                        }
                        start = buffer.len() as u32;
                        len = n as u32;
                        buffer.extend_from_slice(&scratch[..n]);
                    } else {
                        // One transition for the whole BSP, including the
                        // rings already built. Later surfaces skip expansion.
                        ring = None;
                    }
                }
                Surface {
                    plane,
                    first_edge: first,
                    flags: b[4],
                    breakable: b[5],
                    material: half(b, 6),
                    flip: u8::from(flip),
                    reserved: [0; 3],
                    ring: start,
                    ring_len: len,
                    packed_ring: NONE,
                }
            })
            .collect();
        let ring = ring.map(|edges| ring::Rings::new(edges, &mut surfaces, ring_bytes));

        let projection = consts.projection.map(projection_axes);

        let bsp = Bsp {
            mapped_overhead: 0,
            addr,
            header,
            origin: Origin::Guest,
            nodes,
            planes: planes.into(),
            axis: axis.into(),
            leaves,
            refs,
            nodes_2d,
            surfaces: surfaces.into(),
            ring: RwLock::new(ring),
            projection,
            hash: h,
            fingerprint: consts.fingerprint(h),
        };
        if let Some(key) = key {
            let _ = key.publish(&bsp, ring_bytes);
            if let Some(mapped) = key.open(addr, header, consts, h, ring_bytes) {
                return Ok(mapped);
            }
        }
        Ok(bsp)
    }

    /// A copy of the cached surface edges. A budget-limited BSP reads its
    /// ring from guest memory through `with_surface_ring` during the matcher.
    pub fn surface_ring(&self, surface: &Surface) -> Result<Vec<RingEdge>, Bail> {
        let ring = self.ring.read().unwrap_or_else(|e| e.into_inner());
        let ring = ring.as_ref().ok_or(Bail::Budget)?;
        Ok(cached_ring(&ring.edges, surface)?.to_vec())
    }

    /// The edges of a numbered surface in either storage mode.
    pub fn read_surface_ring(&self, g: &impl GuestRead, index: u32) -> Result<Vec<RingEdge>, Bail> {
        let surface = self.surfaces.get(index as usize).ok_or(Bail::Data)?;
        self.with_surface_ring(g, index, surface, |edges, _| Ok(edges.to_vec()))
    }

    fn with_surface_ring<T>(
        &self,
        g: &impl GuestRead,
        index: u32,
        surface: &Surface,
        test: impl FnOnce(&[RingEdge], &[ring::EdgeGroup]) -> Result<T, Bail>,
    ) -> Result<T, Bail> {
        {
            let ring = self.ring.read().unwrap_or_else(|e| e.into_inner());
            if let Some(ring) = ring.as_ref() {
                return test(cached_ring(&ring.edges, surface)?, ring.groups(surface));
            }
        }
        let edge = |i: u32| {
            let mut row = [0; 12];
            g.read(
                self.block_addr(block::EDGES)
                    .wrapping_add(i.wrapping_mul(12)),
                &mut row,
            )?;
            Ok(row)
        };
        let vertex = |i: u16| {
            if u32::from(i) >= self.header[2 * block::VERTICES] {
                return Err(Bail::Data);
            }
            Ok(g.vec3(
                self.block_addr(block::VERTICES)
                    .wrapping_add(16 * u32::from(i)),
            )?)
        };
        let mut scratch = [RingEdge::default(); MAX_RING];
        let len = read_ring(
            index,
            surface.first_edge,
            self.header[2 * block::EDGES] as usize,
            edge,
            vertex,
            &mut scratch,
        )?;
        test(&scratch[..len], &[])
    }

    /// The `u` and `v` axes of projection row `row`.
    pub fn row_axes(&self, row: u8) -> Result<[usize; 2], Bail> {
        match self.projection.get(usize::from(row)) {
            Some(&[u, v]) if u != BAD => Ok([usize::from(u), usize::from(v)]),
            _ => Err(Bail::Data),
        }
    }
}

fn projection_axes(row: [i16; 3]) -> [u8; 2] {
    if (0..3).contains(&row[0]) && (0..3).contains(&row[1]) {
        [row[0] as u8, row[1] as u8]
    } else {
        [BAD; 2]
    }
}

fn cached_ring<'a>(edges: &'a [RingEdge], surface: &Surface) -> Result<&'a [RingEdge], Bail> {
    let start = surface.ring as usize;
    edges
        .get(start..)
        .and_then(|tail| tail.get(..surface.ring_len as usize))
        .ok_or(Bail::Data)
}

/// Both paths validate and gather the same bounded ring before testing its
/// edges. A malformed suffix therefore declines even after an outside edge.
fn read_ring(
    surface: u32,
    first: u32,
    n_edges: usize,
    edge: impl Fn(u32) -> Result<[u8; 12], Bail>,
    vertex: impl Fn(u16) -> Result<[u32; 3], Bail>,
    scratch: &mut [RingEdge; MAX_RING],
) -> Result<usize, Bail> {
    let mut e = first;
    for (i, out) in scratch.iter_mut().take(n_edges).enumerate() {
        if e as usize >= n_edges {
            return Err(Bail::Data);
        }
        let r = edge(e)?;
        let right = half(&r, 10) as i16 as i32 == surface as i32;
        let [start, end] = [half(&r, 0), half(&r, 2)];
        let [a, b] = if right { [end, start] } else { [start, end] };
        *out = RingEdge {
            a: vertex(a)?,
            b: vertex(b)?,
        };
        e = u32::from(half(&r, if right { 6 } else { 4 }));
        if e == first {
            return Ok(i + 1);
        }
    }
    Err(Bail::Data)
}

/// `comiss a, 0` then `jb` not taken: `a >= 0`, ordered. A NaN sets CF,
/// so `jb` is taken. `fp` gains the compare's flags.
#[inline]
pub(crate) fn non_negative(fp: &mut Fp, a: u32) -> bool {
    matches!(fp.comiss(a, 0), Some(Ordering::Greater | Ordering::Equal))
}

/// `comiss a, b` then `ja` (or `jbe` not taken): `a > b`, ordered.
#[inline]
pub(crate) fn above(fp: &mut Fp, a: u32, b: u32) -> bool {
    fp.comiss(a, b) == Some(Ordering::Greater)
}
