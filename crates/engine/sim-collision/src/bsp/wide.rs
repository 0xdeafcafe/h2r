//! The `wgeo` collision block (docs/engine/wide-geometry.md, "The `wgeo`
//! tag"): one structure's collision BSPs, the structure BSP first, then
//! each instanced geometry definition's in index order, in [`Bsp`]'s
//! decoded layout with its `u32` ids, and the BSP's edges and vertices
//! widened to `u32`.
//!
//! Each BSP's columns lie as the mapped cache file lays them out
//! (`store::Layout`: the same records, order and alignment), named by the
//! same magic, so a change to the decoded layout refuses old blocks. The
//! block holds nothing that depends on the host or the budget: no packed
//! ring groups (`Surface::packed_ring` is none) and every surface's ring
//! in full.
//!
//! Every offset from the block's start, every count a `u32`, little-endian:
//!
//! ```text
//! 0x00  magic `H2BSP002`
//! 0x08  BSP count
//! 0x0c  0
//! 0x10  per BSP, 40 bytes: offset (a multiple of 32), then the counts of
//!       nodes, planes, leaves, references, 2D nodes, surfaces, ring edges,
//!       edges and vertices
//! per BSP, at its offset, each column on a multiple of 32 from there:
//!       nodes (32), planes (16), axis (1), leaves (4), references (12),
//!       2D nodes (20), surfaces (28), ring edges (24), edges (24),
//!       vertices (16)
//! ```
//!
//! [`decode_collision`] checks every offset and count against the block's
//! length and the level's [`GeoLimits`], every index the decoded layout
//! holds in a narrower field, and every value [`Bsp::decode`] derives
//! (a node's plane and bad bits, a plane's axis, a ring's range), and
//! refuses by name ([`Narrow`], `geo: <record>: <field> <value>`).
//!
//! [`Bsp::from_wide`] builds a queryable BSP from one BSP of a block, with
//! no guest bytes behind it ([`Origin::Wide`]);
//! [`crate::wide_level`] installs a level's and keeps the ids of its hits.
use super::store::{ALIGN, Layout, MAGIC, Primary, span};
use super::{
    BAD, BAD_CHILD, BAD_PLANE, Bsp, Consts, HASH_SEED, HEADER_WORDS, LEAF, Leaf, MAX_RING, NONE,
    Node, Node2d, Origin, Ref, RingEdge, SURFACE_BREAKABLE, Surface, block, half, hash, pick,
    projection_axes, ref_row, ring, word,
};
use crate::{Bail, GuestRead};
use level_geo::ids::{check, widen_u16};
use sim_core::lanes::compared1;
use std::ops::Range;
use std::sync::RwLock;

pub use level_geo::{GeoLimits, Narrow};
/// The neutral form a level's collision is authored in
/// ([`WideBsp::from_source`]).
pub use level_geo::wide_bsp as source;

const _: () = assert!(
    cfg!(target_endian = "little"),
    "the wgeo collision block holds its records in the host's layout"
);

/// An edge with `u32` ids ([`NONE`]: none).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Zeroable, bytemuck::Pod)]
#[repr(C)]
pub struct WideEdge {
    /// Start and end vertex.
    pub vertex: [u32; 2],
    /// Forward and reverse edge.
    pub edge: [u32; 2],
    /// Left and right surface.
    pub surface: [u32; 2],
}

/// A vertex: `x, y, z` bits and the guest's `u32` edge word as stored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Zeroable, bytemuck::Pod)]
#[repr(C)]
pub struct WideVertex {
    pub point: [u32; 3],
    pub edge: u32,
}

/// One BSP as the collision block holds it: [`Bsp`]'s columns, every
/// surface's ring, and the edges and vertices.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WideBsp {
    pub nodes: Vec<Node>,
    pub planes: Vec<[u32; 4]>,
    pub axis: Vec<u8>,
    pub leaves: Vec<Leaf>,
    pub refs: Vec<Ref>,
    pub nodes_2d: Vec<Node2d>,
    /// [`Surface::ring`] and `ring_len` index `rings`; no packed groups.
    pub surfaces: Vec<Surface>,
    /// Each surface's ring edges, in surface order.
    pub rings: Vec<RingEdge>,
    pub edges: Vec<WideEdge>,
    pub vertices: Vec<WideVertex>,
}

/// A count or length as a `u32` field; nothing in a level is meant to go
/// past `u32::MAX`, so it saturates and the reader refuses it.
fn n32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl WideBsp {
    /// The counts of a table entry: nodes, planes, leaves, references, 2D
    /// nodes, surfaces, ring edges, edges, vertices.
    fn counts(&self) -> [u32; 9] {
        [
            n32(self.nodes.len()),
            n32(self.planes.len()),
            n32(self.leaves.len()),
            n32(self.refs.len()),
            n32(self.nodes_2d.len()),
            n32(self.surfaces.len()),
            n32(self.rings.len()),
            n32(self.edges.len()),
            n32(self.vertices.len()),
        ]
    }

    fn primary(&self) -> Primary<'_> {
        Primary {
            nodes: &self.nodes,
            planes: &self.planes,
            axis: &self.axis,
            leaves: &self.leaves,
            refs: &self.refs,
            nodes_2d: &self.nodes_2d,
            surfaces: &self.surfaces,
        }
    }
}

impl Bsp {
    /// This BSP as a collision block holds it: its columns, each surface's
    /// ring read in either storage mode ([`Bsp::read_surface_ring`]; a
    /// ring the decoder could not read is none, as in [`Bsp::decode`]),
    /// and its guest edge and vertex blocks widened. A guest read that
    /// faults is the error.
    pub fn wide(&self, g: &impl GuestRead) -> Result<WideBsp, Bail> {
        if self.is_wide() {
            // Its edges and vertices stayed in the block it was built from.
            return Err(crate::data_bail(
                "Bsp::wide",
                format_args!("{:#010x} was built from a collision block", self.addr),
            ));
        }
        let mut rings = Vec::new();
        let mut surfaces = Vec::with_capacity(self.surfaces.len());
        for (index, s) in self.surfaces.iter().enumerate() {
            let mut s = *s;
            s.packed_ring = NONE;
            (s.ring, s.ring_len) = match self.read_surface_ring(g, n32(index)) {
                Ok(ring) => {
                    let at = n32(rings.len());
                    rings.extend_from_slice(&ring);
                    (at, n32(ring.len()))
                }
                Err(Bail::Data) => (NONE, 0),
                Err(e) => return Err(e),
            };
            surfaces.push(s);
        }
        let count = |i: usize| self.header[2 * i] as usize;
        let raw = g.bytes(
            self.block_addr(block::EDGES),
            count(block::EDGES) * block::STRIDE[block::EDGES] as usize,
        )?;
        let edges = raw
            .chunks_exact(12)
            .map(|r| {
                let h = |k: usize| widen_u16(half(r, 2 * k));
                WideEdge {
                    vertex: [h(0), h(1)],
                    edge: [h(2), h(3)],
                    surface: [h(4), h(5)],
                }
            })
            .collect();
        let raw = g.bytes(
            self.block_addr(block::VERTICES),
            count(block::VERTICES) * block::STRIDE[block::VERTICES] as usize,
        )?;
        let vertices = raw
            .chunks_exact(16)
            .map(|r| WideVertex {
                point: std::array::from_fn(|k| word(r, 4 * k)),
                edge: word(r, 12),
            })
            .collect();
        Ok(WideBsp {
            nodes: self.nodes.to_vec(),
            planes: self.planes.to_vec(),
            axis: self.axis.to_vec(),
            leaves: self.leaves.to_vec(),
            refs: self.refs.to_vec(),
            nodes_2d: self.nodes_2d.to_vec(),
            surfaces,
            rings,
            edges,
            vertices,
        })
    }
}

/// Bytes before the table: the magic, the BSP count and a zero word.
const HEAD: usize = 16;
/// Bytes of one BSP's table entry: its offset and nine counts.
const ENTRY: usize = 40;

/// Where one BSP's columns lie, from its offset.
struct Spans {
    layout: Layout,
    edges: Range<usize>,
    vertices: Range<usize>,
    end: usize,
}

impl Spans {
    fn new(counts: [u32; 9]) -> Option<Self> {
        let [nodes, planes, leaves, refs, nodes_2d, surfaces, rings, edges, vertices] = counts;
        let layout = Layout::at(0, [nodes, planes, leaves, refs, nodes_2d, surfaces], rings, 0)?;
        let mut next = layout.primary_len.checked_add(layout.optional_len)?;
        let edges = span(&mut next, edges, size_of::<WideEdge>())?;
        let vertices = span(&mut next, vertices, size_of::<WideVertex>())?;
        Some(Self {
            layout,
            edges,
            vertices,
            end: next,
        })
    }

    /// Each column's range from the BSP's offset, in block order, with the
    /// name its end goes by in a refusal.
    fn columns(&self) -> [(&'static str, Range<usize>); 10] {
        let [nodes, planes, axis, leaves, refs, nodes_2d, surfaces] = self.layout.primary.clone();
        let rings = self.layout.primary_len + self.layout.edges.start
            ..self.layout.primary_len + self.layout.edges.end;
        [
            ("nodes end", nodes),
            ("planes end", planes),
            ("axis end", axis),
            ("leaves end", leaves),
            ("references end", refs),
            ("2d nodes end", nodes_2d),
            ("surfaces end", surfaces),
            ("rings end", rings),
            ("edges end", self.edges.clone()),
            ("vertices end", self.vertices.clone()),
        ]
    }
}

/// The collision block for these BSPs, the structure's first
/// ([`decode_collision`] reads it back).
pub fn encode_collision(bsps: &[WideBsp]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&n32(bsps.len()).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    let table = out.len();
    out.resize(table + ENTRY * bsps.len(), 0);
    for (i, bsp) in bsps.iter().enumerate() {
        let start = out.len().next_multiple_of(ALIGN);
        let counts = bsp.counts();
        let entry = table + ENTRY * i;
        out[entry..entry + 4].copy_from_slice(&n32(start).to_le_bytes());
        for (k, c) in counts.into_iter().enumerate() {
            let at = entry + 4 + 4 * k;
            out[at..at + 4].copy_from_slice(&c.to_le_bytes());
        }
        // Counts past `u32::MAX` saturate and the spans no longer match
        // the data; the reader refuses such a block.
        let Some(spans) = Spans::new(counts) else {
            continue;
        };
        let [primary @ .., _, _, _] = spans.columns();
        let data = bsp.primary().bytes();
        let mut put = |range: Range<usize>, bytes: &[u8]| {
            out.resize(start + range.start, 0);
            out.extend_from_slice(bytes);
        };
        for ((_, range), bytes) in primary.into_iter().zip(data) {
            put(range, bytes);
        }
        let [.., (_, rings), (_, edges), (_, vertices)] = spans.columns();
        put(rings, bytemuck::cast_slice(&bsp.rings));
        put(edges, bytemuck::cast_slice(&bsp.edges));
        put(vertices, bytemuck::cast_slice(&bsp.vertices));
        out.resize(start + spans.end, 0);
    }
    out
}

fn refuse(record: &'static str, field: &'static str, value: impl Into<u64>) -> Narrow {
    Narrow {
        record,
        field,
        value: value.into(),
    }
}

/// `bytes` as records of `T`, copied (the block need not be aligned).
fn records<T: bytemuck::AnyBitPattern>(bytes: &[u8]) -> Vec<T> {
    bytes
        .chunks_exact(size_of::<T>())
        .map(bytemuck::pod_read_unaligned)
        .collect()
}

/// The BSPs of a collision block, the structure's first. Every offset
/// and count is checked against the block's length and `limits` before
/// anything is read, and every record against the rules of the decoded
/// layout (`check_bsp`).
pub fn decode_collision(bytes: &[u8], limits: &GeoLimits) -> Result<Vec<WideBsp>, Narrow> {
    let len = bytes.len() as u64;
    if bytes.len() < HEAD {
        return Err(refuse("collision", "length", len));
    }
    if bytes[..8] != MAGIC[..] {
        let magic = u64::from_le_bytes(bytes[..8].try_into().unwrap_or_default());
        return Err(refuse("collision", "magic", magic));
    }
    let count = word(bytes, 8);
    let table_end = HEAD as u64 + u64::from(count) * ENTRY as u64;
    if table_end > len {
        return Err(refuse("collision", "bsp count", count));
    }
    let mut bsps = Vec::with_capacity(count as usize);
    for entry in bytes[HEAD..table_end as usize].chunks_exact(ENTRY) {
        let offset = word(entry, 0);
        let counts: [u32; 9] = std::array::from_fn(|k| word(entry, 4 + 4 * k));
        bsps.push(decode_bsp(bytes, table_end, offset, counts, limits)?);
    }
    Ok(bsps)
}

/// One BSP at `offset` with its table entry's counts.
fn decode_bsp(
    bytes: &[u8],
    table_end: u64,
    offset: u32,
    counts: [u32; 9],
    limits: &GeoLimits,
) -> Result<WideBsp, Narrow> {
    let [nodes, planes, leaves, refs, _, surfaces, _, edges, vertices] = counts;
    check("bsp", "surfaces", surfaces.into(), limits.surfaces.into())?;
    check("bsp", "planes", planes.into(), limits.planes.into())?;
    check("bsp", "edges", edges.into(), limits.edges.into())?;
    check("bsp", "vertices", vertices.into(), limits.vertices.into())?;
    check_widths(nodes, leaves, refs)?;

    let len = bytes.len() as u64;
    let base = u64::from(offset);
    if base < table_end || base > len || offset as usize % ALIGN != 0 {
        return Err(refuse("bsp", "offset", offset));
    }
    let spans = Spans::new(counts).ok_or_else(|| refuse("bsp", "offset", offset))?;
    let columns = spans.columns();
    for (name, range) in &columns {
        let end = base + range.end as u64;
        if end > len {
            return Err(refuse("bsp", *name, end));
        }
    }
    let at = |i: usize| {
        let range = &columns[i].1;
        &bytes[offset as usize + range.start..offset as usize + range.end]
    };
    let bsp = WideBsp {
        nodes: records(at(0)),
        planes: records(at(1)),
        axis: at(2).to_vec(),
        leaves: records(at(3)),
        refs: records(at(4)),
        nodes_2d: records(at(5)),
        surfaces: records(at(6)),
        rings: records(at(7)),
        edges: records(at(8)),
        vertices: records(at(9)),
    };
    check_bsp(&bsp)?;
    Ok(bsp)
}

/// The decoded layout's own widths: a node child with bit 23 set is a
/// leaf, below it a node; a leaf's index is the child's low 23 bits, all
/// ones none; a leaf names its first reference in 23 bits.
fn check_widths(nodes: u32, leaves: u32, refs: u32) -> Result<(), Narrow> {
    check("bsp", "nodes", nodes.into(), LEAF.into())?;
    check("bsp", "leaves", leaves.into(), (LEAF - 1).into())?;
    check("bsp", "references", refs.into(), LEAF.into())
}

/// Is `index` one of `count` records, or none?
fn valid(index: u32, count: usize) -> bool {
    index == NONE || (index as usize) < count
}

/// The rules [`Bsp::decode`] makes its records keep, which the kernels
/// read without checking: a node's inline plane and bad bits, each
/// plane's axis, a reference's row, flip and pick flags, a surface's flip
/// and ring range, and each edge's vertices, links and surfaces. Indices
/// the kernels look up with a bounds check (a leaf's references, a 2D
/// child, a leaf child) are left to them, as for a guest BSP.
fn check_bsp(bsp: &WideBsp) -> Result<(), Narrow> {
    for n in &bsp.nodes {
        let index = usize::try_from(n.plane_index as i32).ok();
        let (plane, mut bad) = match index.and_then(|i| bsp.planes.get(i)) {
            Some(&plane) => (plane, 0),
            None => ([0; 4], BAD_PLANE),
        };
        for side in 0..2 {
            let child = n.child[side];
            if child & LEAF == 0 && child as usize >= bsp.nodes.len() {
                bad |= BAD_CHILD[side];
            }
        }
        if n.plane != plane {
            return Err(refuse("node", "plane", n.plane_index));
        }
        if n.bad != bad {
            return Err(refuse("node", "bad", n.bad));
        }
    }
    for (i, (p, &axis)) in bsp.planes.iter().zip(&bsp.axis).enumerate() {
        if pick([p[0], p[1], p[2]], 0).axis != usize::from(axis) {
            return Err(refuse("plane", "axis", n32(i)));
        }
    }
    for r in &bsp.refs {
        if r.row >= 6 && r.row != BAD {
            return Err(refuse("reference", "row", r.row));
        }
        if r.flip > 1 {
            return Err(refuse("reference", "flip", r.flip));
        }
        if r.flags & !0x33 != 0 {
            return Err(refuse("reference", "pick flags", r.flags));
        }
    }
    for s in &bsp.surfaces {
        if s.flip > 1 {
            return Err(refuse("surface", "flip", s.flip));
        }
        if s.packed_ring != NONE {
            return Err(refuse("surface", "packed ring", s.packed_ring));
        }
        if s.ring == NONE {
            if s.ring_len != 0 {
                return Err(refuse("surface", "ring length", s.ring_len));
            }
        } else if s.ring_len as usize > MAX_RING {
            return Err(refuse("surface", "ring length", s.ring_len));
        } else if u64::from(s.ring) + u64::from(s.ring_len) > bsp.rings.len() as u64 {
            return Err(refuse("surface", "ring", s.ring));
        }
    }
    for e in &bsp.edges {
        if let Some(&v) = e.vertex.iter().find(|&&v| !valid(v, bsp.vertices.len())) {
            return Err(refuse("edge", "vertex", v));
        }
        if let Some(&x) = e.edge.iter().find(|&&x| !valid(x, bsp.edges.len())) {
            return Err(refuse("edge", "edge", x));
        }
        if let Some(&s) = e.surface.iter().find(|&&s| !valid(s, bsp.surfaces.len())) {
            return Err(refuse("edge", "surface", s));
        }
    }
    Ok(())
}

/// Surface `surface`'s ring from edge `first`, walked as the guest's
/// `read_ring` walks its blocks: an edge whose right surface is this one
/// gives its end vertex then its start and leads to its reverse edge, any
/// other its start then its end and its forward edge, until the walk is
/// back at `first`. None when it names an edge or vertex past the arrays
/// or does not close within [`MAX_RING`] edges (or the edge count).
///
/// The guest compares the right surface as an `i16`; a surface index
/// below `0x8000`, which is every surface of a BSP within retail's limit,
/// compares the same as a `u32`, and a wider BSP's is the `u32`.
fn source_ring(edges: &[WideEdge], vertices: &[WideVertex], surface: u32, first: u32) -> Option<Vec<RingEdge>> {
    let vertex = |i: u32| vertices.get(i as usize).map(|v| v.point);
    let mut out = Vec::new();
    let mut e = first;
    for _ in 0..edges.len().min(MAX_RING) {
        let r = edges.get(e as usize)?;
        let right = r.surface[1] == surface;
        let [start, end] = r.vertex;
        let [a, b] = if right { [end, start] } else { [start, end] };
        out.push(RingEdge {
            a: vertex(a)?,
            b: vertex(b)?,
        });
        e = r.edge[usize::from(right)];
        if e == first {
            return Some(out);
        }
    }
    None
}

/// Ring bytes, raw edges first, within which a wide BSP packs its short
/// rings into groups ([`ring::Rings::new`]): the map budget a guest
/// decode packs within, so both make the same groups.
const WIDE_RING_BUDGET: u64 = crate::world::MAP_BUDGET;

impl Bsp {
    /// A queryable BSP from a collision block's record, with no guest
    /// bytes behind it ([`Origin::Wide`]). The kernels read it as they read
    /// a guest decode: the same columns, every ring cached.
    ///
    /// What a guest decode takes from the guest is made here:
    ///
    /// - the address: `name`, the guest pointer of the empty header the
    ///   guest keeps for it, or none (0);
    /// - the header: all zero, the empty header's counts with no block
    ///   pointers, so nothing reads guest edges or vertices;
    /// - the source hash: FNV-1a over the record's columns
    ///   ([`WideBsp::source_hash`]), and the fingerprint from it and
    ///   `consts`;
    /// - each reference's projection row and pick flags: recomputed from
    ///   its plane and flip under `consts.zero`, as [`Bsp::decode`] makes
    ///   them, whatever the record holds;
    /// - the projection table: `consts.projection`.
    ///
    /// `consts` is the image's ([`Consts`]), so a wide BSP answers as the
    /// guest decode of the same records would. The record is checked as
    /// [`decode_collision`] checks one (the layout's widths and the rules
    /// of `check_bsp`), and refused by name.
    ///
    /// A surface with the breakable flag ([`SURFACE_BREAKABLE`]) is refused
    /// (`geo: surface: breakable <index>`): a breakable surface's state is
    /// a bit in the guest's per-structure mask, indexed by its `u8`, and a
    /// wide BSP has none, so the queries pass no mask for one.
    pub fn from_wide(wide: &WideBsp, consts: &Consts, name: Option<u32>) -> Result<Bsp, Narrow> {
        check_widths(n32(wide.nodes.len()), n32(wide.leaves.len()), n32(wide.refs.len()))?;
        if wide.axis.len() != wide.planes.len() {
            return Err(refuse("bsp", "axis", n32(wide.axis.len())));
        }
        check_bsp(wide)?;
        if let Some(i) = wide.surfaces.iter().position(|s| s.flags & SURFACE_BREAKABLE != 0) {
            return Err(refuse("surface", "breakable", n32(i)));
        }
        let zero_ok = compared1(consts.zero);
        let refs: Vec<Ref> = wide
            .refs
            .iter()
            .map(|r| {
                let (row, flags) =
                    ref_row(&wide.planes, r.plane, r.flipped(), consts.zero, zero_ok);
                Ref { row, flags, ..*r }
            })
            .collect();
        let mut surfaces = wide.surfaces.clone();
        let rings = ring::Rings::new(wide.rings.clone(), &mut surfaces, WIDE_RING_BUDGET);
        let hash = wide.source_hash();
        Ok(Bsp {
            addr: name.unwrap_or(0),
            header: [0; HEADER_WORDS],
            origin: Origin::Wide,
            mapped_overhead: 0,
            nodes: wide.nodes.clone().into(),
            planes: wide.planes.clone().into(),
            axis: wide.axis.clone().into(),
            leaves: wide.leaves.clone().into(),
            refs: refs.into(),
            nodes_2d: wide.nodes_2d.clone().into(),
            surfaces: surfaces.into(),
            ring: RwLock::new(Some(rings)),
            projection: consts.projection.map(projection_axes),
            hash,
            fingerprint: consts.fingerprint(hash),
        })
    }
}

impl WideBsp {
    /// The record of a neutral BSP ([`source::WideBsp`]), derived as
    /// [`Bsp::decode`] and [`Bsp::wide`] derive it from the guest's blocks:
    ///
    /// - each plane's axis, the matcher's pick under a zero of 0;
    /// - each node's plane (none past the planes, [`BAD_PLANE`]) and a
    ///   child that names no node ([`BAD_CHILD`]);
    /// - each leaf's stored flags byte, the first reference's bits 16 to
    ///   22 above the flag;
    /// - each reference's projection row and pick flags under
    ///   `consts.zero`;
    /// - each surface's ring, walked from its first edge as the guest
    ///   walks it (at most [`MAX_RING`] edges; a ring that does not close
    ///   or names an edge or vertex past the arrays is none, length 0).
    ///
    /// A retail BSP read into the neutral form
    /// (`level_geo::wide_bsp::read_sbsp`) gives the record the guest
    /// decode gives. A first reference past the leaf's 23 bits is refused
    /// (`geo: leaf: first reference <value>`).
    pub fn from_source(src: &source::WideBsp, consts: &Consts) -> Result<WideBsp, Narrow> {
        let planes = src.planes.clone();
        let axis = planes.iter().map(|p| pick([p[0], p[1], p[2]], 0).axis as u8).collect();
        let (n_nodes, n_planes) = (src.nodes.len(), planes.len());
        let nodes = src
            .nodes
            .iter()
            .map(|n| {
                let p = n.plane as i32;
                let mut bad = 0;
                let plane = if p >= 0 && (p as usize) < n_planes {
                    planes[p as usize]
                } else {
                    bad |= BAD_PLANE;
                    [0; 4]
                };
                for side in 0..2 {
                    let c = n.child[side];
                    if c & LEAF == 0 && c as usize >= n_nodes {
                        bad |= BAD_CHILD[side];
                    }
                }
                Node {
                    plane,
                    child: n.child,
                    plane_index: n.plane,
                    bad,
                    reserved: [0; 3],
                }
            })
            .collect();
        let leaves = src
            .leaves
            .iter()
            .map(|l| {
                if l.first_ref >= source::LEAF_FIRST_LIMIT {
                    return Err(refuse("leaf", "first reference", l.first_ref));
                }
                Ok(Leaf {
                    flags: (l.flag & 1) | ((l.first_ref >> 16) as u8) << 1,
                    ref_count: l.ref_count,
                    first_low: l.first_ref as u16,
                })
            })
            .collect::<Result<_, _>>()?;
        let zero_ok = compared1(consts.zero);
        let refs = src
            .refs
            .iter()
            .map(|r| {
                let (row, flags) = ref_row(&planes, r.plane, r.flip, consts.zero, zero_ok);
                Ref {
                    plane: r.plane,
                    node: r.node,
                    row,
                    flags,
                    flip: u8::from(r.flip),
                    reserved: 0,
                }
            })
            .collect();
        let nodes_2d = src
            .nodes_2d
            .iter()
            .map(|n| Node2d {
                a: n.plane[0],
                b: n.plane[1],
                d: n.plane[2],
                child: n.child,
            })
            .collect();
        let edges: Vec<WideEdge> = src
            .edges
            .iter()
            .map(|e| WideEdge {
                vertex: e.vertex,
                edge: e.edge,
                surface: e.surface,
            })
            .collect();
        let vertices: Vec<WideVertex> = src
            .vertices
            .iter()
            .map(|v| WideVertex {
                point: v.point,
                edge: v.edge,
            })
            .collect();
        let mut rings = Vec::new();
        let surfaces = src
            .surfaces
            .iter()
            .enumerate()
            .map(|(index, s)| {
                let (ring, ring_len) = match source_ring(&edges, &vertices, n32(index), s.first_edge) {
                    Some(r) => {
                        let at = n32(rings.len());
                        rings.extend_from_slice(&r);
                        (at, n32(r.len()))
                    }
                    None => (NONE, 0),
                };
                Surface {
                    plane: s.plane,
                    first_edge: s.first_edge,
                    flags: s.flags,
                    breakable: s.breakable,
                    material: s.material,
                    flip: u8::from(s.flip),
                    reserved: [0; 3],
                    ring,
                    ring_len,
                    packed_ring: NONE,
                }
            })
            .collect();
        Ok(WideBsp {
            nodes,
            planes,
            axis,
            leaves,
            refs,
            nodes_2d,
            surfaces,
            rings,
            edges,
            vertices,
        })
    }

    /// FNV-1a over every column's length and bytes, in block order: the
    /// [`Bsp::source_hash`] of a BSP built from this record.
    pub fn source_hash(&self) -> u64 {
        let [nodes, planes, axis, leaves, refs, nodes_2d, surfaces] = self.primary().bytes();
        let columns: [&[u8]; 10] = [
            nodes,
            planes,
            axis,
            leaves,
            refs,
            nodes_2d,
            surfaces,
            bytemuck::cast_slice(&self.rings),
            bytemuck::cast_slice(&self.edges),
            bytemuck::cast_slice(&self.vertices),
        ];
        columns.iter().fold(HASH_SEED, |h, bytes| {
            hash(hash(h, &(bytes.len() as u64).to_le_bytes()), bytes)
        })
    }
}

#[cfg(any(test, feature = "synth"))]
pub mod past_caps;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod query_tests;
