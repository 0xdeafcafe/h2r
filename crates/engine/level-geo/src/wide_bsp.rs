//! A collision BSP with `u32` ids and no guest behind it: the game-neutral
//! form a level's collision is authored in (docs/engine/wide-geometry.md,
//! "The neutral entry"). A converter builds one from its own data; the
//! twin reads one from a retail `sbsp` ([`read_sbsp`]). Either way the
//! collision writer (`sim_collision::bsp::WideBsp::from_source`) turns it
//! into the `wgeo` collision block's records.
//!
//! The fields carry the meaning the collision block carries
//! (`sim_collision::bsp::wide`), before anything is derived from them:
//!
//! | Record | Fields |
//! |---|---|
//! | [`WideNode`] | plane index (sign-extended, as the guest's `movsx` reads it); back and front child, each a sign-extended 24-bit word: an internal node, [`leaf_child`] of a leaf, or [`NONE`] |
//! | plane | `nx, ny, nz, d` bits |
//! | [`WideLeaf`] | flag bit 0, reference count, first reference (below [`LEAF_FIRST_LIMIT`]) |
//! | [`WideRef`] | plane and flip; the root, a 2D child |
//! | [`WideNode2d`] | `a, b, d` bits; back and front 2D child |
//! | [`WideSurface`] | plane and flip, first edge, flags, breakable index, material |
//! | [`WideEdge`] | start and end vertex, forward and reverse edge, left and right surface ([`NONE`]: none) |
//! | [`WideVertex`] | `x, y, z` bits and the edge word as stored |
//!
//! A 2D child is a 2D node, [`SURFACE`] with a surface index, or [`NONE`].
//!
//! The retail `u16` fields widen as the guest reads them: a flagged plane
//! word's bit 15 is the flip, an edge's or vertex's `0xffff` is [`NONE`],
//! a surface's first edge is the plain `u16`. A retail BSP read this way
//! and written by the collision writer gives the bytes the guest decode
//! (`Bsp::decode` and `Bsp::wide`) gives.

use crate::ids::{widen_flagged15, widen_u16};
use crate::limits::GeoLimits;
use crate::ids::{Narrow, check};

/// No index.
pub const NONE: u32 = u32::MAX;
/// A node child with this bit set is a leaf (bits 0 to 22 its index).
pub const LEAF: u32 = 0x0080_0000;
/// A 2D child with this bit set is a surface (bits 0 to 30 its index).
pub const SURFACE: u32 = 1 << 31;
/// One past the largest first reference a leaf holds: the guest's leaf
/// keeps 16 bits at `+2` and 7 in its flags byte.
pub const LEAF_FIRST_LIMIT: u32 = 1 << 23;

/// The node child word of leaf `leaf`: bit 23 set, sign-extended.
pub const fn leaf_child(leaf: u32) -> u32 {
    0xff80_0000 | (leaf & 0x007f_ffff)
}

/// A 24-bit child word sign-extended, as the guest's `sar` reads it.
pub const fn child24(word: u32) -> u32 {
    ((word << 8) as i32 >> 8) as u32
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WideNode {
    pub plane: u32,
    pub child: [u32; 2],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WideLeaf {
    /// Bit 0 only.
    pub flag: u8,
    pub ref_count: u8,
    pub first_ref: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WideRef {
    pub plane: u32,
    pub flip: bool,
    /// The root: a 2D child.
    pub node: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WideNode2d {
    /// `a, b, d` bits.
    pub plane: [u32; 3],
    pub child: [u32; 2],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WideSurface {
    pub plane: u32,
    pub flip: bool,
    pub first_edge: u32,
    pub flags: u8,
    pub breakable: u8,
    pub material: u16,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WideEdge {
    pub vertex: [u32; 2],
    pub edge: [u32; 2],
    pub surface: [u32; 2],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WideVertex {
    pub point: [u32; 3],
    pub edge: u32,
}

/// One collision BSP in the neutral form (module docs).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WideBsp {
    pub nodes: Vec<WideNode>,
    pub planes: Vec<[u32; 4]>,
    pub leaves: Vec<WideLeaf>,
    pub refs: Vec<WideRef>,
    pub nodes_2d: Vec<WideNode2d>,
    pub surfaces: Vec<WideSurface>,
    pub edges: Vec<WideEdge>,
    pub vertices: Vec<WideVertex>,
}

impl WideBsp {
    /// Whether the BSP's counts are within `limits`: surfaces, planes,
    /// edges and vertices, as [`GeoLimits`] names them.
    pub fn fits(&self, limits: &GeoLimits) -> Result<(), Narrow> {
        check("bsp", "surfaces", self.surfaces.len() as u64, limits.surfaces.into())?;
        check("bsp", "planes", self.planes.len() as u64, limits.planes.into())?;
        check("bsp", "edges", self.edges.len() as u64, limits.edges.into())?;
        check("bsp", "vertices", self.vertices.len() as u64, limits.vertices.into())
    }
}

/// An instanced geometry placement: the definition it places and the
/// transform the polygon builder reads (the placement's first 13 words).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WidePlacement {
    /// The definition's index; [`NONE`] for none (a negative `i16`).
    pub definition: u32,
    pub scale: u32,
    /// The basis by input axis, as `Transform::read` reads it.
    pub basis: [[u32; 3]; 3],
    pub translation: [u32; 3],
}

/// A structure's collision in the neutral form: the structure BSP first,
/// then each instanced definition's in index order, and the placements.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WideCollision {
    pub bsps: Vec<WideBsp>,
    pub placements: Vec<WidePlacement>,
}

/// In the `sbsp`: the collision BSP block (count, pointer), one header of
/// [`HEADER_BYTES`] each.
pub const COLLISION_BSPS: u32 = 0x14;
/// A collision BSP header: eight `{count, pointer}` pairs.
pub const HEADER_BYTES: u32 = 0x40;
/// The eight blocks' record sizes (`tags::collision::BSP_STRIDES`).
pub const STRIDES: [u32; 8] = [8, 16, 4, 4, 16, 8, 12, 16];
/// The instanced definitions (count, pointer), `0xc8` bytes each, the
/// definition's collision BSP header at `+0x70`.
pub const DEFINITIONS: u32 = 0x138;
pub const DEFINITION_STRIDE: u32 = 0xc8;
pub const DEFINITION_BSP: u32 = 0x70;
/// The placements (count, pointer), `0x58` bytes each, the definition an
/// `i16` at `+0x34`.
pub const PLACEMENTS: u32 = 0x140;
pub const PLACEMENT_STRIDE: u32 = 0x58;
pub const PLACEMENT_DEFINITION: u32 = 0x34;
/// Definitions and placements a structure may hold: a count past it is
/// not a structure.
const MAX_ELEMENTS: u32 = 1 << 16;

/// A tag payload at its guest address.
struct Guest<'a> {
    bytes: &'a [u8],
    address: u32,
}

impl Guest<'_> {
    fn slice(&self, addr: u32, len: usize, what: &dyn std::fmt::Display) -> Result<&[u8], String> {
        addr.checked_sub(self.address)
            .map(|o| o as usize)
            .and_then(|o| self.bytes.get(o..o.checked_add(len)?))
            .ok_or_else(|| format!("{what}: {len} bytes at {addr:#x} are outside the sbsp"))
    }

    fn u32(&self, addr: u32, what: &str) -> Result<u32, String> {
        let b = self.slice(addr, 4, &what)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}

fn half(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// A guest 2D child word: bit 15 a surface, `0xffff` none.
pub fn widen_child2d(word: u16) -> u32 {
    if word == u16::MAX {
        return NONE;
    }
    match widen_flagged15(word) {
        (surface, true) => SURFACE | surface,
        (node, false) => node,
    }
}

/// The retail BSP whose header is at guest address `header` of the payload
/// `bytes` (at `address`). A block outside the payload is refused, naming
/// `what` and the block.
pub fn from_guest(bytes: &[u8], address: u32, header: u32, what: &str) -> Result<WideBsp, String> {
    let g = Guest { bytes, address };
    let h = g.slice(header, HEADER_BYTES as usize, &format_args!("{what}'s header"))?;
    let h: [u32; 16] = std::array::from_fn(|i| word(h, 4 * i));
    let mut raw: [&[u8]; 8] = [&[]; 8];
    for (k, r) in raw.iter_mut().enumerate() {
        let count = h[2 * k];
        if count == 0 {
            continue;
        }
        let len = (count as usize)
            .checked_mul(STRIDES[k] as usize)
            .ok_or_else(|| format!("{what}: block {k} claims {count} records"))?;
        *r = g.slice(h[2 * k + 1], len, &format_args!("{what} at {header:#x}: block {k}"))?;
    }
    Ok(WideBsp {
        nodes: raw[0]
            .chunks_exact(8)
            .map(|b| WideNode {
                plane: half(b, 0) as i16 as i32 as u32,
                child: [2usize, 5].map(|at| child24(u32::from(b[at]) | u32::from(b[at + 1]) << 8 | u32::from(b[at + 2]) << 16)),
            })
            .collect(),
        planes: raw[1].chunks_exact(16).map(|p| std::array::from_fn(|k| word(p, 4 * k))).collect(),
        leaves: raw[2]
            .chunks_exact(4)
            .map(|b| WideLeaf {
                flag: b[0] & 1,
                ref_count: b[1],
                first_ref: u32::from(half(b, 2)) | u32::from(b[0] >> 1) << 16,
            })
            .collect(),
        refs: raw[3]
            .chunks_exact(4)
            .map(|b| {
                let (plane, flip) = widen_flagged15(half(b, 0));
                WideRef { plane, flip, node: widen_child2d(half(b, 2)) }
            })
            .collect(),
        nodes_2d: raw[4]
            .chunks_exact(16)
            .map(|b| WideNode2d {
                plane: [word(b, 0), word(b, 4), word(b, 8)],
                child: [half(b, 12), half(b, 14)].map(widen_child2d),
            })
            .collect(),
        surfaces: raw[5]
            .chunks_exact(8)
            .map(|b| {
                let (plane, flip) = widen_flagged15(half(b, 0));
                WideSurface {
                    plane,
                    flip,
                    first_edge: u32::from(half(b, 2)),
                    flags: b[4],
                    breakable: b[5],
                    material: half(b, 6),
                }
            })
            .collect(),
        edges: raw[6]
            .chunks_exact(12)
            .map(|r| {
                let h = |k: usize| widen_u16(half(r, 2 * k));
                WideEdge { vertex: [h(0), h(1)], edge: [h(2), h(3)], surface: [h(4), h(5)] }
            })
            .collect(),
        vertices: raw[7]
            .chunks_exact(16)
            .map(|r| WideVertex { point: std::array::from_fn(|k| word(r, 4 * k)), edge: word(r, 12) })
            .collect(),
    })
}

/// A retail structure's collision from its `sbsp` payload `sbsp` at guest
/// address `address`: the one structure collision BSP (`+0x14`), each
/// instanced definition's (`+0x138`, header at `+0x70`) and the
/// placements (`+0x140`). Refused by name: other than one structure BSP,
/// a count past `0x10000`, or an array outside the payload.
pub fn read_sbsp(sbsp: &[u8], address: u32) -> Result<WideCollision, String> {
    let g = Guest { bytes: sbsp, address };
    let at = |o: u32| address.wrapping_add(o);
    let count = g.u32(at(COLLISION_BSPS), "the collision BSP count")?;
    if count != 1 {
        return Err(format!("the sbsp has {count} structure collision BSPs; a twin's collision block holds one"));
    }
    let mut bsps = vec![from_guest(sbsp, address, g.u32(at(COLLISION_BSPS + 4), "the collision BSP pointer")?, "the structure collision BSP")?];
    let definitions = g.u32(at(DEFINITIONS), "the instance definition count")?;
    if definitions > MAX_ELEMENTS {
        return Err(format!("the sbsp claims {definitions} instance definitions"));
    }
    if definitions > 0 {
        let base = g.u32(at(DEFINITIONS + 4), "the instance definitions' pointer")?;
        for d in 0..definitions {
            let header = base.wrapping_add(DEFINITION_STRIDE * d).wrapping_add(DEFINITION_BSP);
            bsps.push(from_guest(sbsp, address, header, &format!("instanced definition {d}'s collision BSP"))?);
        }
    }
    let count = g.u32(at(PLACEMENTS), "the placement count")?;
    if count > MAX_ELEMENTS {
        return Err(format!("the structure claims {count} placements"));
    }
    let records = if count == 0 { 0 } else { g.u32(at(PLACEMENTS + 4), "the placements' pointer")? };
    let mut placements = Vec::with_capacity(count as usize);
    for p in 0..count {
        let r = records.wrapping_add(PLACEMENT_STRIDE.wrapping_mul(p));
        let b = g.slice(r, PLACEMENT_STRIDE as usize, &format_args!("placement {p}"))?;
        let w = |k: usize| word(b, 4 * k);
        let definition = half(b, PLACEMENT_DEFINITION as usize) as i16;
        placements.push(WidePlacement {
            definition: u32::try_from(definition).unwrap_or(NONE),
            scale: w(0),
            basis: std::array::from_fn(|r| std::array::from_fn(|i| w(1 + 3 * r + i))),
            translation: [w(10), w(11), w(12)],
        });
    }
    Ok(WideCollision { bsps, placements })
}

/// A tag-layout BSP (`tags::collision::Bsp`, what the converters write
/// into the guest's blocks) in the neutral form, read as [`from_guest`]
/// reads the same blocks.
#[cfg(feature = "sections")]
pub fn from_tags(b: &tags::collision::Bsp) -> WideBsp {
    let child = |c: tags::collision::Child| child24(c.raw24());
    WideBsp {
        nodes: b
            .nodes
            .iter()
            .map(|n| WideNode { plane: n.plane as i16 as i32 as u32, child: [child(n.back), child(n.front)] })
            .collect(),
        planes: b.planes.iter().map(|p| p.0.map(f32::to_bits)).collect(),
        leaves: b
            .leaves
            .iter()
            .map(|l| WideLeaf { flag: l.flags & 1, ref_count: l.ref_count, first_ref: l.first_ref })
            .collect(),
        refs: b
            .refs
            .iter()
            .map(|r| {
                let (plane, flip) = widen_flagged15(r.plane);
                WideRef { plane, flip, node: widen_child2d(r.node) }
            })
            .collect(),
        nodes_2d: b
            .nodes_2d
            .iter()
            .map(|n| WideNode2d { plane: n.plane.map(f32::to_bits), child: [n.back.raw(), n.front.raw()].map(widen_child2d) })
            .collect(),
        surfaces: b
            .surfaces
            .iter()
            .map(|s| {
                let (plane, flip) = widen_flagged15(s.plane);
                WideSurface {
                    plane,
                    flip,
                    first_edge: u32::from(s.first_edge),
                    flags: s.flags,
                    breakable: s.breakable_surface,
                    material: s.material,
                }
            })
            .collect(),
        edges: b
            .edges
            .iter()
            .map(|e| WideEdge {
                vertex: [e.start_vertex, e.end_vertex].map(widen_u16),
                edge: [e.forward_edge, e.reverse_edge].map(widen_u16),
                surface: [e.left_surface, e.right_surface].map(widen_u16),
            })
            .collect(),
        vertices: b
            .vertices
            .iter()
            .map(|v| WideVertex { point: v.point.map(f32::to_bits), edge: v.edge })
            .collect(),
    }
}


/// The tag layout of a neutral BSP: the inverse of [`from_tags`], each
/// field narrowed as the guest packs it. A value past its field is a
/// [`Narrow`] refusal naming it, never a truncation. `unknown_00` is the
/// tag BSP's first word, which the neutral form does not carry.
#[cfg(feature = "sections")]
pub fn to_tags(w: &WideBsp, unknown_00: u32) -> Result<tags::collision::Bsp, Narrow> {
    use crate::ids::{narrow_flagged15, narrow_u16};
    use tags::collision::{Bsp, Bsp2dRef, Child, Child2d, Edge, Leaf, Node2d, Node3d, Plane, Surface, Vertex};
    let child = |c: u32| -> Result<Child, Narrow> {
        if c == NONE {
            Ok(Child::None)
        } else if c & LEAF != 0 && c == leaf_child(c) {
            Ok(Child::Leaf(c & 0x007f_ffff))
        } else {
            check("node", "child", c.into(), u64::from(LEAF - 1))?;
            Ok(Child::Node(c))
        }
    };
    let child2d = |record: &'static str, c: u32| -> Result<u16, Narrow> {
        if c == NONE {
            Ok(u16::MAX)
        } else if c & SURFACE != 0 {
            // `0x7fff` with the flag is `0xffff`, none.
            check(record, "surface", u64::from(c & !SURFACE), 0x7ffe)?;
            Ok(Child2d::Surface((c & !SURFACE) as u16).raw())
        } else {
            check(record, "2D node", c.into(), 0x7fff)?;
            Ok(Child2d::Node(c as u16).raw())
        }
    };
    let raw2d = |v: u16| if v & 0x8000 != 0 { Child2d::Surface(v & 0x7fff) } else { Child2d::Node(v) };
    let mut b = Bsp { unknown_00, ..Bsp::default() };
    for n in &w.nodes {
        let plane = n.plane as u16;
        if plane as i16 as i32 as u32 != n.plane {
            return Err(Narrow { record: "node", field: "plane", value: n.plane.into() });
        }
        b.nodes.push(Node3d { plane, back: child(n.child[0])?, front: child(n.child[1])? });
    }
    b.planes = w.planes.iter().map(|p| Plane(p.map(f32::from_bits))).collect();
    for l in &w.leaves {
        check("leaf", "first reference", l.first_ref.into(), u64::from(LEAF_FIRST_LIMIT - 1))?;
        b.leaves.push(Leaf { flags: l.flag & 1, ref_count: l.ref_count, first_ref: l.first_ref });
    }
    for r in &w.refs {
        b.refs.push(Bsp2dRef { plane: narrow_flagged15("2D reference", "plane", r.plane, r.flip)?, node: child2d("2D reference", r.node)? });
    }
    for n in &w.nodes_2d {
        let [back, front] = [child2d("2D node", n.child[0])?, child2d("2D node", n.child[1])?].map(raw2d);
        b.nodes_2d.push(Node2d { plane: n.plane.map(f32::from_bits), back, front });
    }
    for s in &w.surfaces {
        check("surface", "first edge", s.first_edge.into(), u16::MAX.into())?;
        b.surfaces.push(Surface {
            plane: narrow_flagged15("surface", "plane", s.plane, s.flip)?,
            first_edge: s.first_edge as u16,
            flags: s.flags,
            breakable_surface: s.breakable,
            material: s.material,
        });
    }
    for e in &w.edges {
        let n = |field, v| narrow_u16("edge", field, v);
        b.edges.push(Edge {
            start_vertex: n("start vertex", e.vertex[0])?,
            end_vertex: n("end vertex", e.vertex[1])?,
            forward_edge: n("forward edge", e.edge[0])?,
            reverse_edge: n("reverse edge", e.edge[1])?,
            left_surface: n("left surface", e.surface[0])?,
            right_surface: n("right surface", e.surface[1])?,
        });
    }
    b.vertices = w.vertices.iter().map(|v| Vertex { point: v.point.map(f32::from_bits), edge: v.edge }).collect();
    Ok(b)
}
#[cfg(test)]
mod tests {
    use super::*;

    /// A payload at `BASE`: one structure BSP header at `+0x180` naming two
    /// nodes, a leaf, a reference, a 2D node, a surface, an edge and a
    /// vertex; no definition, one placement.
    const BASE: u32 = 0x0040_0000;

    fn payload() -> Vec<u8> {
        let mut b = vec![0u8; 0x400];
        fn put(b: &mut [u8], at: u32, v: &[u8]) {
            b[at as usize..at as usize + v.len()].copy_from_slice(v);
        }
        put(&mut b, COLLISION_BSPS, &1u32.to_le_bytes());
        put(&mut b, COLLISION_BSPS + 4, &(BASE + 0x180).to_le_bytes());
        let blocks: [(u32, u32); 8] = [(2, 0x200), (1, 0x210), (1, 0x220), (1, 0x224), (1, 0x228), (1, 0x238), (1, 0x240), (1, 0x250)];
        for (k, (n, at)) in blocks.into_iter().enumerate() {
            put(&mut b, 0x180 + 8 * k as u32, &n.to_le_bytes());
            put(&mut b, 0x184 + 8 * k as u32, &(BASE + at).to_le_bytes());
        }
        // Node 0: plane 0x8001 (negative), back node 1, front leaf 3; node 1: plane 0, none, leaf 0.
        put(&mut b, 0x200, &[0x01, 0x80, 0x01, 0x00, 0x00, 0x03, 0x00, 0x80]);
        put(&mut b, 0x208, &[0, 0, 0xff, 0xff, 0xff, 0x00, 0x00, 0x80]);
        let plane: Vec<u8> = [1.0f32, 0.0, 0.0, 2.0].iter().flat_map(|f| f.to_le_bytes()).collect();
        put(&mut b, 0x210, &plane);
        // Leaf: flag 1 and first-ref bits 16.. = 2, count 5, low 0x1234.
        put(&mut b, 0x220, &[0b101, 5, 0x34, 0x12]);
        // Ref: plane 3 flipped, root surface 7.
        put(&mut b, 0x224, &[3, 0x80, 7, 0x80]);
        put(&mut b, 0x228, &[0; 12]);
        put(&mut b, 0x234, &[0xff, 0xff, 1, 0]);
        // Surface: plane 0, first edge 0, flags 8, breakable 2, material 9.
        put(&mut b, 0x238, &[0, 0, 0, 0, 8, 2, 9, 0]);
        put(&mut b, 0x240, &[0, 0, 0xff, 0xff, 0, 0, 0, 0, 0, 0, 0xff, 0xff]);
        put(&mut b, 0x250, &[0; 16]);
        put(&mut b, PLACEMENTS, &1u32.to_le_bytes());
        put(&mut b, PLACEMENTS + 4, &(BASE + 0x300).to_le_bytes());
        put(&mut b, 0x300, &0x3f80_0000u32.to_le_bytes());
        put(&mut b, 0x300 + PLACEMENT_DEFINITION, &(-1i16).to_le_bytes());
        b
    }

    #[test]
    fn a_retail_structure_reads_with_the_guest_s_widening() {
        let c = read_sbsp(&payload(), BASE).unwrap();
        assert_eq!(c.bsps.len(), 1);
        let b = &c.bsps[0];
        assert_eq!(b.nodes[0], WideNode { plane: 0xffff_8001, child: [1, leaf_child(3)] });
        assert_eq!(b.nodes[1], WideNode { plane: 0, child: [NONE, leaf_child(0)] });
        assert_eq!(b.leaves[0], WideLeaf { flag: 1, ref_count: 5, first_ref: 0x2_1234 });
        assert_eq!(b.refs[0], WideRef { plane: 3, flip: true, node: SURFACE | 7 });
        assert_eq!(b.nodes_2d[0].child, [NONE, 1]);
        assert_eq!(b.surfaces[0], WideSurface { plane: 0, flip: false, first_edge: 0, flags: 8, breakable: 2, material: 9 });
        assert_eq!(b.edges[0], WideEdge { vertex: [0, NONE], edge: [0, 0], surface: [0, NONE] });
        assert_eq!(b.planes[0], [0x3f80_0000, 0, 0, 0x4000_0000]);
        assert_eq!(c.placements, [WidePlacement { definition: NONE, scale: 0x3f80_0000, ..Default::default() }]);
        assert_eq!(b.fits(&GeoLimits::RETAIL), Ok(()));
    }

    #[test]
    fn a_structure_the_reader_cannot_place_is_refused_by_name() {
        let mut p = payload();
        p[COLLISION_BSPS as usize] = 2;
        assert_eq!(read_sbsp(&p, BASE).unwrap_err(), "the sbsp has 2 structure collision BSPs; a twin's collision block holds one");
        let mut p = payload();
        // The vertex block one record longer than the payload holds.
        p[0x180 + 8 * 7] = 0x40;
        let e = read_sbsp(&p, BASE).unwrap_err();
        assert!(e.starts_with("the structure collision BSP at 0x400180: block 7: 1024 bytes at 0x400250 are outside the sbsp"), "{e}");
    }

    #[test]
    fn counts_past_a_limit_are_named() {
        let mut b = WideBsp::default();
        b.surfaces.resize(0x8001, WideSurface::default());
        assert_eq!(b.fits(&GeoLimits::RETAIL).unwrap_err().to_string(), "geo: bsp: surfaces 32769");
    }

    #[cfg(feature = "sections")]
    #[test]
    fn the_tag_layout_reads_as_the_guest_blocks_do() {
        let guest = read_sbsp(&payload(), BASE).unwrap().bsps.remove(0);
        let p = payload();
        let tag = tags::collision::Bsp::decode_structure(&p, BASE, 0x180).unwrap();
        assert_eq!(from_tags(&tag), guest);
    }

    #[cfg(feature = "sections")]
    #[test]
    fn the_tag_layout_narrows_back_to_itself_and_refuses_what_does_not_fit() {
        let p = payload();
        let tag = tags::collision::Bsp::decode_structure(&p, BASE, 0x180).unwrap();
        assert_eq!(to_tags(&from_tags(&tag), tag.unknown_00), Ok(tag.clone()));
        let mut w = from_tags(&tag);
        w.edges[0].vertex[0] = 0x1_0000;
        assert_eq!(to_tags(&w, 0).unwrap_err().to_string(), "geo: edge: start vertex 65536");
        let mut w = from_tags(&tag);
        w.surfaces[0].plane = 0x8000;
        assert_eq!(to_tags(&w, 0).unwrap_err().to_string(), "geo: surface: plane 32768");
        let mut w = from_tags(&tag);
        w.refs[0].node = SURFACE | 0x7fff;
        assert_eq!(to_tags(&w, 0).unwrap_err().to_string(), "geo: 2D reference: surface 32767", "0x7fff flagged is none");
        let mut w = from_tags(&tag);
        w.nodes[0].plane = 0x8000;
        assert_eq!(to_tags(&w, 0).unwrap_err().to_string(), "geo: node: plane 32768");
    }
}
