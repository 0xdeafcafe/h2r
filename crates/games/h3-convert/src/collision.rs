//! A Halo 3 collision BSP in Halo 2's layout (docs/games/h3/geometry.md,
//! "Collision").
//!
//! Halo 3 stores a collision BSP in a resource as eight 12-byte blocks
//! (count, address, a word not read), elements big-endian. The trees are
//! Halo 2's; four element layouts differ:
//!
//! | Block | Halo 3 element | Halo 2 element |
//! |---|---|---|
//! | 3D nodes | 8 bytes, one big-endian `u64`: plane in bits 0-15, back child 16-39, front child 40-63 | the same `u64`, little-endian |
//! | leaves | 8 bytes: flags `u8`, a zero byte, reference count `u16`, first reference `u32` | 4 bytes: flags `u8` (bit 0; bits 1-7 the first reference's bits 16-22), count `u8`, first `u16` |
//! | vertices | position, first edge `u16` at +12, auxiliary word `u16` at +14 | position, first edge `u32` at +12 |
//! | surfaces | 12 bytes: plane, first edge, material `i16`, breakable set `i16`, breakable surface `i16`, flags `u8`, best plane vertex `u8` | 8 bytes: plane, first edge, flags `u8`, breakable surface `u8`, material `u16` |
//!
//! Planes, 2D references, 2D nodes and edges are the same fields
//! in the other byte order. A value Halo 2's narrower field cannot hold is
//! an error, never a truncation.

use h3_map::resource::ResourceData;
use tags::collision::{
    Bsp, Bsp2dRef, Child, Edge, LEAF_FIRST_LIMIT, Leaf, Node2d, Node3d, Plane, Surface, Vertex,
};

use crate::{Result, invalid};

/// Element sizes of the eight Halo 3 blocks: 3D nodes, planes, leaves, 2D
/// references, 2D nodes, surfaces, edges, vertices.
pub const STRIDES: [usize; 8] = [8, 16, 8, 4, 16, 12, 12, 16];
/// Bytes of the eight block fields.
pub const BLOCKS: u32 = 8 * 12;

/// Surface flag bits Halo 2 has (two-sided, invisible, climbable,
/// breakable, invalid, conveyor).
pub const SURFACE_FLAGS: u8 = 0x3f;
/// Halo 3's surface flag bit 6, `slip` (Assembly's `sbsp` plugin; the
/// surface cannot be stood on). Halo 2's surface has no such flag, so the
/// bit is a named loss ([`Dropped::slip`]).
pub const SURFACE_SLIP: u8 = 0x40;
/// Halo 3's surface flag bit 7, `plane negated`. Halo 2 keeps the sign in
/// the surface's plane word, so the bit is a named loss
/// ([`Dropped::plane_negated`]).
pub const SURFACE_PLANE_NEGATED: u8 = 0x80;

/// The surface flag bits [`decode_counted`] could not carry, counted: each
/// is a Halo 3 behaviour Halo 2's surface has no field for.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Dropped {
    /// Surfaces with [`SURFACE_SLIP`].
    pub slip: usize,
    /// Surfaces with [`SURFACE_PLANE_NEGATED`].
    pub plane_negated: usize,
    /// Breakable panes that share their set's bit, for a structure with more
    /// panes than Halo 2's mask has bits ([`decode_structure`]).
    pub joined_panes: usize,
}

impl Dropped {
    /// Adds `other`'s counts.
    pub fn add(&mut self, other: Dropped) {
        self.slip += other.slip;
        self.plane_negated += other.plane_negated;
        self.joined_panes += other.joined_panes;
    }
}

fn be16(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}
fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes(b[o..o + 4].try_into().expect("4 bytes"))
}
fn bef32(b: &[u8], o: usize) -> f32 {
    f32::from_bits(be32(b, o))
}

/// The eight blocks' element bytes of the BSP whose block fields are at
/// definition offset `at`.
pub fn read_blocks(r: &ResourceData, at: u32) -> Result<[Vec<u8>; 8]> {
    let mut out: [Vec<u8>; 8] = Default::default();
    for (i, stride) in STRIDES.iter().enumerate() {
        let (n, t) = r.block(at + 12 * i as u32)?;
        if let Some(t) = t {
            out[i] = r.bytes(t, n as usize * stride)?.to_vec();
        }
    }
    Ok(out)
}

fn child(v: u64) -> Child {
    let v = (v & 0xff_ffff) as u32;
    if v == 0xff_ffff {
        Child::None
    } else if v & 0x80_0000 != 0 {
        Child::Leaf(v & 0x7f_ffff)
    } else {
        Child::Node(v)
    }
}

fn narrow<T: TryFrom<u32>>(what: &str, v: u32) -> Result<T> {
    T::try_from(v).map_err(|_| invalid(format!("collision {what} {v} does not fit Halo 2's field")))
}

/// The bits of a structure's breakable mask: `0xff` marks a surface with no
/// pane.
const PANE_BITS: usize = u8::MAX as usize;

/// A structure can contain several sets with the same local bit numbers.
/// Flatten the pair before partitioning. Object and instance collision
/// have their own masks.
///
/// Each pane has its own bit while they all fit. A structure with more
/// (020_bsp_070 tiles its walls with 4,032 panes in 168 sets) gives each set
/// one bit, so the tiles of one set break together.
pub(crate) fn decode_structure(
    blocks: &[Vec<u8>; 8],
    material: impl FnMut(i16) -> Result<u16>,
    dropped: &mut Dropped,
) -> Result<Bsp> {
    let mut bsp = decode_counted(blocks, material, dropped)?;
    let mut panes = Vec::new();
    for (index, (surface, bytes)) in bsp.surfaces.iter().zip(blocks[5].chunks_exact(STRIDES[5])).enumerate() {
        if surface.flags & 8 == 0 {
            continue;
        }
        let set = be16(bytes, 6) as i16;
        let local = be16(bytes, 8);
        if set < 0 || local > u8::MAX as u16 {
            return Err(invalid("breakable structure surface without a set or bit"));
        }
        panes.push((index, (set, local)));
    }
    let bits = numbered(panes.iter().map(|&(_, pane)| pane));
    if bits.len() <= PANE_BITS {
        for (index, pane) in panes {
            bsp.surfaces[index].breakable_surface = bits[&pane] as u8;
        }
        return Ok(bsp);
    }
    let sets = numbered(panes.iter().map(|&(_, (set, _))| set));
    if sets.len() > PANE_BITS {
        return Err(invalid(format!(
            "{} sets of breakable panes exceed the {PANE_BITS} of Halo 2's structure mask",
            sets.len()
        )));
    }
    dropped.joined_panes += bits.len();
    for (index, (set, _)) in panes {
        bsp.surfaces[index].breakable_surface = sets[&set] as u8;
    }
    Ok(bsp)
}

/// A number for each different value, in the order they come.
fn numbered<T: Ord>(values: impl Iterator<Item = T>) -> std::collections::BTreeMap<T, usize> {
    let mut out = std::collections::BTreeMap::new();
    for v in values {
        let next = out.len();
        out.entry(v).or_insert(next);
    }
    out
}

/// The BSP of `blocks` ([`read_blocks`]) in Halo 2's layout. `material`
/// maps a surface's Halo 3 material (-1 for none) to the Halo 2 one.
pub fn decode(blocks: &[Vec<u8>; 8], material: impl FnMut(i16) -> Result<u16>) -> Result<Bsp> {
    decode_counted(blocks, material, &mut Dropped::default())
}

/// [`decode`], counting into `dropped` the flag bits Halo 2 has no field
/// for.
pub fn decode_counted(
    blocks: &[Vec<u8>; 8],
    mut material: impl FnMut(i16) -> Result<u16>,
    dropped: &mut Dropped,
) -> Result<Bsp> {
    let el = |i: usize| blocks[i].chunks_exact(STRIDES[i]);
    let nodes = el(0)
        .map(|c| {
            let v = u64::from_be_bytes(c.try_into().expect("8 bytes"));
            Node3d {
                plane: v as u16,
                back: child(v >> 16),
                front: child(v >> 40),
            }
        })
        .collect();
    let planes = el(1)
        .map(|c| Plane([bef32(c, 0), bef32(c, 4), bef32(c, 8), bef32(c, 12)]))
        .collect();
    let leaves = el(2)
        .map(|c| {
            if c[1] != 0 {
                return Err(invalid(format!("collision leaf byte 1 is {:#x}, not 0", c[1])));
            }
            // Halo 2's leaf has flag bit 0 only: the byte's bits 1 to 7 hold
            // the first reference's bits 16 to 22.
            if c[0] & !1 != 0 {
                return Err(invalid(format!("collision leaf flags {:#x} past bit 0", c[0])));
            }
            Ok(Leaf {
                flags: c[0],
                ref_count: narrow("leaf reference count", u32::from(be16(c, 2)))?,
                // An empty leaf's first reference is -1 in both games:
                // Halo 2's is 0xffff.
                first_ref: if be16(c, 2) == 0 && be32(c, 4) == u32::MAX {
                    0xffff
                } else {
                    let first = be32(c, 4);
                    if first >= LEAF_FIRST_LIMIT {
                        return Err(invalid(format!(
                            "collision leaf first reference {first} does not fit Halo 2's 23 bits"
                        )));
                    }
                    first
                },
            })
        })
        .collect::<Result<_>>()?;
    let refs = el(3)
        .map(|c| Bsp2dRef {
            plane: be16(c, 0),
            node: be16(c, 2),
        })
        .collect();
    let nodes_2d = el(4)
        .map(|c| {
            let raw = |o: usize| be16(c, o);
            let side = |v: u16| {
                if v & 0x8000 != 0 {
                    tags::collision::Child2d::Surface(v & 0x7fff)
                } else {
                    tags::collision::Child2d::Node(v)
                }
            };
            Node2d {
                plane: [bef32(c, 0), bef32(c, 4), bef32(c, 8)],
                back: side(raw(12)),
                front: side(raw(14)),
            }
        })
        .collect();
    let surfaces = el(5)
        .map(|c| {
            let breakable = be16(c, 8) as i16;
            dropped.slip += usize::from(c[10] & SURFACE_SLIP != 0);
            dropped.plane_negated += usize::from(c[10] & SURFACE_PLANE_NEGATED != 0);
            Ok(Surface {
                plane: be16(c, 0),
                first_edge: be16(c, 2),
                flags: c[10] & SURFACE_FLAGS,
                breakable_surface: if breakable < 0 {
                    0xff
                } else {
                    narrow("breakable surface", breakable as u32)?
                },
                material: material(be16(c, 4) as i16)?,
            })
        })
        .collect::<Result<_>>()?;
    let edges = el(6)
        .map(|c| Edge {
            start_vertex: be16(c, 0),
            end_vertex: be16(c, 2),
            forward_edge: be16(c, 4),
            reverse_edge: be16(c, 6),
            left_surface: be16(c, 8),
            right_surface: be16(c, 10),
        })
        .collect();
    let vertices = el(7)
        .map(|c| Vertex {
            point: [bef32(c, 0), bef32(c, 4), bef32(c, 8)],
            edge: u32::from(be16(c, 12)),
        })
        .collect();
    let bsp = Bsp {
        unknown_00: 0,
        nodes,
        planes,
        leaves,
        refs,
        nodes_2d,
        surfaces,
        edges,
        vertices,
    };
    h1_convert::collision::check_bounds(&bsp)?;
    Ok(bsp)
}

/// The largest distance of any surface's ring vertex from its plane (the
/// plane's flip bit honoured), over every surface with a ring; `None` when
/// a surface names a plane or vertex the BSP lacks.
pub fn worst_plane_fit(bsp: &Bsp) -> Option<f32> {
    let mut worst = 0.0f32;
    for (i, s) in bsp.surfaces.iter().enumerate() {
        let Plane([x, y, z, d]) = *bsp.planes.get(usize::from(s.plane & 0x7fff))?;
        for v in bsp.surface_ring(i) {
            let p = bsp.vertices.get(v)?.point;
            worst = worst.max((x * p[0] + y * p[1] + z * p[2] - d).abs());
        }
    }
    Some(worst)
}
