//! A Halo 3 `render_geometry` resource and its meshes
//! (docs/games/h3/geometry.md, "Render geometry").
//!
//! The resource's root struct holds four 12-byte blocks: PC vertex and
//! index buffers (empty on the Xbox 360), then the Xenon vertex and index
//! buffers. Each Xenon element is a 12-byte wrapper whose first word points
//! (a definition fixup) at the buffer's own struct; the buffer's struct
//! points (a page fixup) at its bytes. Everything is big-endian.
//!
//! | Struct | Field |
//! |---|---|
//! | vertex buffer (`0x1c`) | `+0` count, `+4` declaration `u16`, `+6` stride `u16`, `+8` byte size, `+0x14` data |
//! | index buffer (`0x18`) | `+0` primitive type, `+4` byte size, `+0x10` data (`u16` indices) |
//!
//! A mesh (`render_geometry_meshes` of the tag) names up to eight vertex
//! buffers and one index buffer; its parts are index ranges, each drawn
//! with one material.

use std::collections::BTreeMap;

use h3_map::resource::{ResourceData, Target};
use h3_map::tag::Struct;

use crate::{Error, Result, invalid};

/// Declaration of a world vertex: `f32` position ×3, `f32` texture
/// coordinate ×2, then normal, tangent and binormal packed ([`dhen3n`]);
/// 32 bytes.
pub const DECL_WORLD: u16 = 1;
/// Declaration of a compressed rigid vertex: `u16` position ×4 (the fourth
/// unused) and `u16` texture coordinate ×2, both unsigned normalised
/// ([`unorm16`]: 0 is the bound's minimum, `0xffff` its maximum) and
/// expanded over the mesh's [`Compression`] bounds, then the three packed
/// vectors; 24 bytes (docs/games/h3/geometry.md, "Render geometry").
pub const DECL_RIGID: u16 = 2;
/// Declaration of a compressed skinned vertex: a rigid vertex's 24 bytes,
/// then four `u8` node indices and four `u8` weights (unsigned normalised,
/// largest first, summing to 255 give or take rounding); 32 bytes. A node
/// index names the model's node, or an entry of the mesh's own node map
/// where the model has those (`model::name_nodes`; docs/games/h3/animation.md,
/// "Skinned vertices").
pub const DECL_SKINNED: u16 = 3;
/// Declaration of a lightmap texture coordinate stream: `u16` ×2,
/// normalised to `[0, 1]`; 4 bytes.
pub const DECL_LIGHTMAP: u16 = 4;
/// Declaration of a per-vertex SH stream: the lighting geometry's buffer
/// an instance lit per vertex names (`light_probe_vertex_buffer_index`),
/// one element a vertex of the instance's mesh, in its vertex order. Five
/// `BYTE4N` words, `TEXCOORD3` to `TEXCOORD7` (default.xex 0x827361f8):
/// the dominant light, then SH coefficients 0 to 3; 20 bytes
/// (`crate::lighting::decode_vertex`, docs/games/h3/lighting.md).
pub const DECL_PER_VERTEX_SH: u16 = 6;
/// Declaration of an ambient PRT stream: one byte per vertex, four vertices
/// to a 4-byte element (`ceil(n / 4)` elements); a mesh's slot 3.
pub const DECL_PRT_AMBIENT: u16 = 9;
/// Declaration of a linear PRT stream: 4 bytes per vertex; slot 3.
pub const DECL_PRT_LINEAR: u16 = 10;
/// Declaration of a quadratic PRT stream: 12 bytes per vertex; slot 3.
pub const DECL_PRT_QUADRATIC: u16 = 11;
/// Declaration of a per-vertex colour stream: `f32` red, green, blue, each
/// in `[0, 1]`; 12 bytes; a mesh's slot 2 (`mesh_has_vertex_color`).
pub const DECL_VERTEX_COLOR: u16 = 14;
/// Declaration of a decorator vertex: `u16` position x4 (the fourth unused)
/// and `u16` texture coordinate x2, both unsigned normalised over the mesh's
/// [`Compression`] bounds, then the packed normal; 16 bytes
/// (docs/games/h3/plants.md, "What Halo 3 stores").
pub const DECL_DECORATOR: u16 = 24;
/// Declaration of a water triangle stream: one 12-byte element per
/// triangle of the mesh's water parts (`part_flags` `is_water_surface`), in
/// their index order; three `USHORT2` corners (`COLOR0..2` on stream 2,
/// type `0x2c2259`), each a big-endian `u16` vertex index into the mesh's
/// vertices then a `u16` index into the [`DECL_WATER_VERTEX`] stream. The
/// water family's tessellation pass reads it (docs/games/h3/geometry.md,
/// "Water streams"); a mesh's slot 6.
pub const DECL_WATER_TRIANGLE: u16 = 26;
/// Declaration of a water vertex stream: three `FLOAT3` (`POSITION1..3` on
/// stream 3), 36 bytes, one element per water vertex the
/// [`DECL_WATER_TRIANGLE`] stream names; a mesh's slot 7.
pub const DECL_WATER_VERTEX: u16 = 27;

/// A stream a mesh may name beside its vertices that Halo 2 has no place
/// for: its declaration, stride, elements for `n` vertices, and what it is.
/// [`decode_mesh`] checks its shape and leaves it out, named
/// ([`Mesh::left_out`]).
pub fn side_stream(declaration: u16, n: u32) -> Option<(u16, u32, &'static str)> {
    match declaration {
        DECL_PRT_AMBIENT => Some((4, n.div_ceil(4), "ambient PRT occlusion")),
        DECL_PRT_LINEAR => Some((4, n, "linear PRT coefficients")),
        DECL_PRT_QUADRATIC => Some((12, n, "quadratic PRT coefficients")),
        DECL_VERTEX_COLOR => Some((12, n, "per-vertex colour")),
        _ => None,
    }
}

/// The stride each declaration this module reads has.
pub fn stride(declaration: u16) -> Option<u16> {
    match declaration {
        DECL_WORLD => Some(32),
        DECL_RIGID => Some(24),
        DECL_SKINNED => Some(32),
        DECL_LIGHTMAP => Some(4),
        _ => None,
    }
}

/// Primitive type: a triangle list.
pub const TRIANGLE_LIST: u8 = 3;
/// Primitive type: a triangle strip (`0xffff` restarts it).
pub const TRIANGLE_STRIP: u8 = 5;

const ROOT_PC_VERTEX: u32 = 0x00;
const ROOT_PC_INDEX: u32 = 0x0c;
const ROOT_VERTEX: u32 = 0x18;
const ROOT_INDEX: u32 = 0x24;
const WRAPPER: u32 = 12;

/// One vertex buffer: its declaration and its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VertexBuffer {
    /// Vertices.
    pub count: u32,
    /// What each vertex holds ([`DECL_WORLD`], [`DECL_RIGID`], [`DECL_LIGHTMAP`], or another).
    pub declaration: u16,
    /// Bytes per vertex.
    pub stride: u16,
    /// `count * stride` bytes.
    pub data: Vec<u8>,
}

/// One index buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexBuffer {
    /// Primitive type ([`TRIANGLE_LIST`], [`TRIANGLE_STRIP`]).
    pub primitive: u32,
    /// The indices.
    pub indices: Vec<u16>,
}

/// A `render_geometry` resource's buffers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Buffers {
    /// Vertex buffers, as meshes index them.
    pub vertex: Vec<VertexBuffer>,
    /// Index buffers, as meshes index them.
    pub index: Vec<IndexBuffer>,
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

/// The definition offset of each element of the wrapper block at `at`.
fn wrapped(r: &ResourceData, at: u32) -> Result<Vec<u32>> {
    let (n, t) = r.block(at)?;
    let Some(t) = t else { return Ok(Vec::new()) };
    let base = ResourceData::definition_offset(t)?;
    (0..n)
        .map(|i| {
            let w = base + i * WRAPPER;
            let t = r
                .target(w)
                .ok_or_else(|| invalid(format!("buffer wrapper at {w:#x} has no fixup")))?;
            Ok(ResourceData::definition_offset(t)?)
        })
        .collect()
}

fn data<'a>(r: &'a ResourceData, at: u32, len: usize, what: &str) -> Result<&'a [u8]> {
    if len == 0 {
        return Ok(&[]);
    }
    let t: Target = r
        .target(at)
        .ok_or_else(|| invalid(format!("{what} at {at:#x} has bytes and no data fixup")))?;
    Ok(r.bytes(t, len)?)
}

enum Stream<'a> {
    Vertex { count: u32, declaration: u16, stride: u16, bytes: &'a [u8] },
    Index { primitive: u32, bytes: &'a [u8] },
}

fn streams(r: &ResourceData, mut visit: impl FnMut(Stream<'_>)) -> Result<()> {
    for at in [ROOT_PC_VERTEX, ROOT_PC_INDEX] {
        if r.word(r.root + at)? != 0 {
            return Err(Error::Unsupported(format!(
                "render geometry with PC buffers (root +{at:#x})"
            )));
        }
    }
    for o in wrapped(r, r.root + ROOT_VERTEX)? {
        let count = r.word(o)?;
        let declaration = r.half(o + 4)?;
        let stride = r.half(o + 6)?;
        let size = r.word(o + 8)?;
        if u64::from(count) * u64::from(stride) != u64::from(size) {
            return Err(invalid(format!(
                "vertex buffer at {o:#x}: {count} x {stride} is not its size {size}"
            )));
        }
        visit(Stream::Vertex {
            count,
            declaration,
            stride,
            bytes: data(r, o + 0x14, size as usize, "vertex buffer")?,
        });
    }
    for o in wrapped(r, r.root + ROOT_INDEX)? {
        let primitive = r.word(o)?;
        let size = r.word(o + 4)? as usize;
        if size % 2 != 0 {
            return Err(invalid(format!("index buffer at {o:#x}: odd size {size}")));
        }
        let bytes = data(r, o + 0x10, size, "index buffer")?;
        visit(Stream::Index { primitive, bytes });
    }
    Ok(())
}

/// The ordered streams referenced by the definition. Exclude page padding
/// and neighbouring resources, which can differ between copies of a model.
pub(crate) fn buffer_hash(r: &ResourceData) -> Result<content_hash::Sha256> {
    let mut hash = content_hash::Hasher::default();
    streams(r, |stream| {
        let bytes = match stream {
            Stream::Vertex { count, declaration, stride, bytes } => {
                hash.update(b"v");
                hash.update(&count.to_be_bytes());
                hash.update(&declaration.to_be_bytes());
                hash.update(&stride.to_be_bytes());
                bytes
            }
            Stream::Index { primitive, bytes } => {
                hash.update(b"i");
                hash.update(&primitive.to_be_bytes());
                bytes
            }
        };
        hash.update(&(bytes.len() as u64).to_be_bytes());
        hash.update(bytes);
    })?;
    Ok(hash.finish())
}

/// Reads the buffers of a `render_geometry` resource.
pub fn read_buffers(r: &ResourceData) -> Result<Buffers> {
    let mut out = Buffers::default();
    streams(r, |stream| match stream {
        Stream::Vertex { count, declaration, stride, bytes } => {
            out.vertex.push(VertexBuffer { count, declaration, stride, data: bytes.to_vec() });
        }
        Stream::Index { primitive, bytes } => out.index.push(IndexBuffer {
            primitive,
            indices: bytes
                .chunks_exact(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect(),
        }),
    })?;
    Ok(out)
}

/// The bounds a compressed vertex expands over (`compression_info`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Compression {
    /// `[min, max]` per axis.
    pub position: [[f32; 2]; 3],
    /// `[min, max]` of u and v.
    pub texcoord: [[f32; 2]; 2],
}

impl Compression {
    /// Reads a `compression_info` element.
    pub fn from_tag(s: &Struct) -> Result<Self> {
        let r = |n: &str| -> Result<[f32; 2]> {
            match s.floats(n) {
                Some(&[a, b]) => Ok([a, b]),
                _ => Err(invalid(format!("compression info has no {n}"))),
            }
        };
        Ok(Self {
            position: [
                r("position_bounds_x")?,
                r("position_bounds_y")?,
                r("position_bounds_z")?,
            ],
            texcoord: [r("texcoord_bounds_x")?, r("texcoord_bounds_y")?],
        })
    }
}

/// A unit vector packed as Xenos `DHEN3N`: x in bits 0-9 (signed, over
/// 511), y in bits 10-20 and z in bits 21-31 (signed, over 1023).
pub fn dhen3n(v: u32) -> [f32; 3] {
    let field = |shift: u32, bits: u32| {
        let raw = (v >> shift) & ((1 << bits) - 1);
        let s = ((raw << (32 - bits)) as i32) >> (32 - bits);
        (s as f32 / ((1 << (bits - 1)) - 1) as f32).max(-1.0)
    };
    [field(0, 10), field(10, 11), field(21, 11)]
}

/// An unsigned normalised 16-bit value, in `[0, 1]`. A rigid vertex's
/// position and texture coordinate are read so: Guardian's rigid buffers
/// hold 0 and `0xffff` (each bound) thousands of times and `0x8001` (a
/// signed reading's minimum) five times in 171,078 position values, and
/// read signed, a value past `0x7fff` lands on the far side of the bounds
/// (docs/games/h3/geometry.md, "Checking the render geometry").
pub fn unorm16(u: u16) -> f32 {
    f32::from(u) / 65535.0
}

/// `t` in `[0, 1]` expanded over `[min, max]`.
pub fn expand(t: f32, [min, max]: [f32; 2]) -> f32 {
    min + t * (max - min)
}

/// A decoded vertex, in the mesh's own space.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vertex {
    /// Position.
    pub position: [f32; 3],
    /// Texture coordinate.
    pub texcoord: [f32; 2],
    /// Normal.
    pub normal: [f32; 3],
    /// Tangent (the direction of increasing u).
    pub tangent: [f32; 3],
    /// Binormal (the direction of increasing v).
    pub binormal: [f32; 3],
    /// Lightmap texture coordinate, when the mesh has one.
    pub lightmap: Option<[f32; 2]>,
    /// A skinned vertex's nodes and weights.
    pub skin: Option<Skin>,
}

/// The nodes a skinned vertex follows and how much: up to four, largest
/// weight first; an unused slot has weight 0.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Skin {
    /// Model node indices.
    pub nodes: [u8; 4],
    /// Weights in `[0, 1]`, summing to 1 ([`Skin::from_bytes`]).
    pub weights: [f32; 4],
}

impl Skin {
    /// The skin of a vertex's node and weight bytes. The weights are
    /// normalised by their sum: retail sums are 255 with rounding to 254
    /// to 257 (Guardian's masterchief: 290 of 17,857 vertices at 256), so
    /// a fixed `/255` would leave them off 1. No weight is an error.
    pub fn from_bytes(nodes: [u8; 4], weights: [u8; 4]) -> Result<Self> {
        let sum: u32 = weights.iter().map(|&w| u32::from(w)).sum();
        if sum == 0 {
            return Err(invalid(format!("a skinned vertex with no weight (nodes {nodes:?})")));
        }
        Ok(Self { nodes, weights: weights.map(|w| f32::from(w) / sum as f32) })
    }
}

/// Decodes a world, rigid or skinned vertex buffer. A rigid or skinned
/// buffer needs the mesh's compression bounds; any other declaration is
/// unsupported.
pub fn decode_vertices(b: &VertexBuffer, compression: Option<&Compression>) -> Result<Vec<Vertex>> {
    let want = stride(b.declaration)
        .filter(|_| b.declaration != DECL_LIGHTMAP)
        .ok_or_else(|| {
            Error::Unsupported(format!(
                "vertex declaration {} as a vertex stream",
                b.declaration
            ))
        })?;
    if b.stride != want {
        return Err(invalid(format!(
            "declaration {} has stride {}, not {want}",
            b.declaration, b.stride
        )));
    }
    let s = usize::from(b.stride);
    let frame = |c: &[u8], at: usize| {
        [
            dhen3n(be32(c, at)),
            dhen3n(be32(c, at + 4)),
            dhen3n(be32(c, at + 8)),
        ]
    };
    b.data
        .chunks_exact(s)
        .map(|c| match b.declaration {
            DECL_WORLD => {
                let [normal, tangent, binormal] = frame(c, 20);
                Ok(Vertex {
                    position: [bef32(c, 0), bef32(c, 4), bef32(c, 8)],
                    texcoord: [bef32(c, 12), bef32(c, 16)],
                    normal,
                    tangent,
                    binormal,
                    lightmap: None,
                    skin: None,
                })
            }
            _ => {
                let k = compression.ok_or_else(|| {
                    invalid("a compressed (rigid or skinned) vertex buffer with no compression bounds")
                })?;
                let q = |at: usize| unorm16(be16(c, at));
                let [normal, tangent, binormal] = frame(c, 12);
                let skin = if b.declaration == DECL_SKINNED {
                    Some(Skin::from_bytes([c[24], c[25], c[26], c[27]], [c[28], c[29], c[30], c[31]])?)
                } else {
                    None
                };
                Ok(Vertex {
                    position: std::array::from_fn(|a| expand(q(2 * a), k.position[a])),
                    texcoord: [expand(q(8), k.texcoord[0]), expand(q(10), k.texcoord[1])],
                    normal,
                    tangent,
                    binormal,
                    lightmap: None,
                    skin,
                })
            }
        })
        .collect()
}

/// Decodes a lightmap texture coordinate buffer.
pub fn decode_lightmap(b: &VertexBuffer) -> Result<Vec<[f32; 2]>> {
    if b.declaration != DECL_LIGHTMAP || b.stride != 4 {
        return Err(invalid(format!(
            "declaration {} stride {} is not a lightmap coordinate stream",
            b.declaration, b.stride
        )));
    }
    Ok(b.data
        .chunks_exact(4)
        .map(|c| {
            [
                f32::from(be16(c, 0)) / 65535.0,
                f32::from(be16(c, 2)) / 65535.0,
            ]
        })
        .collect())
}

/// The triangles of `count` indices from `start`, as a list or a strip.
/// A strip restarts at `0xffff`; its degenerate triangles are dropped and
/// every other one is turned to keep the strip's winding. A list keeps
/// every triangle, degenerate or not.
pub fn triangles(
    indices: &[u16],
    primitive: u8,
    start: usize,
    count: usize,
) -> Result<Vec<[u32; 3]>> {
    let run = indices
        .get(start..start.saturating_add(count))
        .ok_or_else(|| {
            invalid(format!(
                "indices {start}+{count} past the buffer's {}",
                indices.len()
            ))
        })?;
    match primitive {
        TRIANGLE_LIST => {
            if count % 3 != 0 {
                return Err(invalid(format!("a triangle list of {count} indices")));
            }
            Ok(run
                .chunks_exact(3)
                .map(|t| [t[0], t[1], t[2]].map(u32::from))
                .collect())
        }
        TRIANGLE_STRIP => {
            let mut out = Vec::new();
            for strip in run.split(|&i| i == 0xffff) {
                for (k, w) in strip.windows(3).enumerate() {
                    let [a, b, c] = [w[0], w[1], w[2]].map(u32::from);
                    if a == b || b == c || a == c {
                        continue;
                    }
                    out.push(if k % 2 == 0 { [a, b, c] } else { [b, a, c] });
                }
            }
            Ok(out)
        }
        p => Err(Error::Unsupported(format!(
            "index buffer primitive type {p}"
        ))),
    }
}

/// One part of a mesh as the tag gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartDef {
    /// Index into the structure's materials.
    pub material: i16,
    /// Halo 3's part type (`+0xc`).
    pub kind: i8,
    /// First index.
    pub index_start: u32,
    /// Index count.
    pub index_count: u32,
    /// A water surface (`part_flags` `is_water_surface`): its triangles are
    /// the ones a [`DECL_WATER_TRIANGLE`] stream names.
    pub water: bool,
}

/// A mesh as the tag gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeshDef {
    /// The eight vertex buffer slots (-1 empty).
    pub vertex_buffers: [i16; 8],
    /// The index buffer, -1 for none.
    pub index_buffer: i16,
    /// Primitive type of the index buffer (`index_buffer_type`).
    pub primitive: u8,
    /// Parts.
    pub parts: Vec<PartDef>,
}

fn int(s: &Struct, name: &str) -> Result<i64> {
    s.int(name)
        .ok_or_else(|| invalid(format!("{} has no {name}", s.def.name)))
}

/// Halo 3's part type of geometry that only gives light while a level's
/// lightmaps are made: lamp glows, quads named `z_invis_lightquad`, and the
/// logo in front of Crow's Nest's big screen. Nobody sees it in the game.
pub const LIGHTMAP_ONLY: i64 = 5;

impl MeshDef {
    /// Reads a `render_geometry_meshes` element, without the parts that are
    /// never drawn ([`LIGHTMAP_ONLY`]).
    pub fn from_tag(s: &Struct) -> Result<Self> {
        let mut vertex_buffers = [-1i16; 8];
        for (k, v) in vertex_buffers.iter_mut().enumerate() {
            *v = int(s, &format!("vertex_buffer_index_{k}"))? as i16;
        }
        let parts = s
            .block("parts")
            .ok_or_else(|| invalid("mesh has no parts block"))?
            .iter()
            .filter(|p| p.int("part_type") != Some(LIGHTMAP_ONLY))
            .map(|p| {
                Ok(PartDef {
                    material: int(p, "render_method_index")? as i16,
                    kind: p.int("part_type").unwrap_or(0) as i8,
                    index_start: int(p, "index_start")? as u32,
                    index_count: int(p, "index_count")? as u32,
                    water: p
                        .flag_names("part_flags")
                        .is_some_and(|f| f.contains(&"is_water_surface")),
                })
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            vertex_buffers,
            index_buffer: int(s, "index_buffer_index")? as i16,
            primitive: int(s, "index_buffer_type")? as u8,
            parts,
        })
    }
}

/// One part decoded: its material and triangles.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    /// Index into the structure's materials.
    pub material: i16,
    /// Halo 3's part type.
    pub kind: i8,
    /// Triangles, as indices into the mesh's vertices.
    pub triangles: Vec<[u32; 3]>,
}

/// A mesh decoded.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mesh {
    /// Vertices, in the mesh's own space.
    pub vertices: Vec<Vertex>,
    /// Parts in order.
    pub parts: Vec<Part>,
    /// The side streams the mesh names and the conversion does not carry,
    /// each named ([`side_stream`]).
    pub left_out: Vec<String>,
    /// Each vertex's colour ([`DECL_VERTEX_COLOR`], `mesh_has_vertex_color`)
    /// in `[0, 1]`, one per vertex in vertex order; empty for a mesh with
    /// none ([`decode_colours`]).
    pub colours: Vec<[f32; 3]>,
    /// Each vertex's water values ([`DECL_WATER_VERTEX`], the nine floats
    /// of the water vertex its water triangles name), one per vertex in
    /// vertex order, `None` for a vertex of no water triangle; empty for a
    /// mesh with no water streams ([`check_water_streams`]).
    pub water: Vec<Option<[f32; 9]>>,
}

impl Mesh {
    /// Triangles over every part.
    pub fn triangle_count(&self) -> usize {
        self.parts.iter().map(|p| p.triangles.len()).sum()
    }
}

/// Decodes `mesh` from `buffers`. Its one vertex stream is the world or
/// rigid buffer among its slots; a lightmap coordinate stream comes from
/// its slots or from `lightmap` (an instance's own buffer). A mesh with no
/// vertex buffer is empty. A vertex colour stream is checked and read
/// into [`Mesh::colours`]; the water streams are checked and read into
/// [`Mesh::water`] ([`check_water_streams`]); the other side streams
/// ([`side_stream`]) are checked and named in [`Mesh::left_out`]. A slot
/// of another declaration is unsupported.
pub fn decode_mesh(
    buffers: &Buffers,
    mesh: &MeshDef,
    compression: Option<&Compression>,
    lightmap: Option<usize>,
) -> Result<Mesh> {
    let buffer = |i: usize| {
        buffers.vertex.get(i).ok_or_else(|| {
            invalid(format!(
                "mesh names vertex buffer {i} of {}",
                buffers.vertex.len()
            ))
        })
    };
    let (mut stream, mut uv, mut side) = (None, None, Vec::new());
    let (mut water, mut water_vertices) = (None, None);
    for &slot in mesh.vertex_buffers.iter().filter(|&&s| s >= 0) {
        let b = buffer(slot as usize)?;
        match b.declaration {
            DECL_WORLD | DECL_RIGID | DECL_SKINNED if stream.is_none() => stream = Some(b),
            DECL_LIGHTMAP if uv.is_none() => uv = Some(b),
            DECL_WATER_TRIANGLE if water.is_none() => water = Some(b),
            DECL_WATER_VERTEX if water_vertices.is_none() => water_vertices = Some(b),
            d if side_stream(d, 0).is_some() => side.push(b),
            d => {
                return Err(Error::Unsupported(format!(
                    "vertex declaration {d} in mesh slot {slot}"
                )));
            }
        }
    }
    if let Some(i) = lightmap {
        if uv.is_some() {
            return Err(invalid(
                "a mesh with its own lightmap coordinates and an instance's",
            ));
        }
        uv = Some(buffer(i)?);
    }
    let Some(stream) = stream else {
        if !side.is_empty() || water.is_some() || water_vertices.is_some() {
            return Err(invalid("a mesh with side streams and no vertex buffer"));
        }
        if mesh.parts.iter().any(|p| p.index_count > 0) {
            return Err(invalid("a mesh draws indices with no vertex buffer"));
        }
        return Ok(Mesh::default());
    };
    let mut vertices = decode_vertices(stream, compression)?;
    let n = vertices.len() as u32;
    let mut colours = Vec::new();
    let mut left_out = Vec::new();
    for b in &side {
        let named = check_side_stream(b, n)?;
        if b.declaration == DECL_VERTEX_COLOR && colours.is_empty() {
            colours = decode_colours(b);
        } else {
            left_out.push(named);
        }
    }
    if let Some(uv) = uv {
        let coords = decode_lightmap(uv)?;
        if coords.len() != vertices.len() {
            return Err(invalid(format!(
                "{} lightmap coordinates for {} vertices",
                coords.len(),
                vertices.len()
            )));
        }
        for (v, c) in vertices.iter_mut().zip(coords) {
            v.lightmap = Some(c);
        }
    }
    let indices: &[u16] = if mesh.index_buffer < 0 {
        &[]
    } else {
        let ib = buffers
            .index
            .get(mesh.index_buffer as usize)
            .ok_or_else(|| {
                invalid(format!(
                    "mesh names index buffer {} of {}",
                    mesh.index_buffer,
                    buffers.index.len()
                ))
            })?;
        if ib.primitive != u32::from(mesh.primitive) {
            return Err(invalid(format!(
                "index buffer primitive {} where the mesh says {}",
                ib.primitive, mesh.primitive
            )));
        }
        &ib.indices
    };
    let parts = mesh
        .parts
        .iter()
        .map(|p| {
            let triangles = triangles(
                indices,
                mesh.primitive,
                p.index_start as usize,
                p.index_count as usize,
            )?;
            if let Some(&i) = triangles.iter().flatten().find(|&&i| i >= n) {
                return Err(invalid(format!("index {i} past the mesh's {n} vertices")));
            }
            Ok(Part {
                material: p.material,
                kind: p.kind,
                triangles,
            })
        })
        .collect::<Result<Vec<Part>>>()?;
    let mut water_of_vertex = Vec::new();
    match (water, water_vertices) {
        (None, None) => {}
        (Some(t), Some(v)) => {
            let surface: Vec<[u32; 3]> = mesh
                .parts
                .iter()
                .zip(&parts)
                .filter(|(d, _)| d.water)
                .flat_map(|(_, p)| p.triangles.iter().copied())
                .collect();
            water_of_vertex = vec![None; vertices.len()];
            for (vertex, w) in check_water_streams(t, v, &surface)? {
                water_of_vertex[vertex as usize] = Some(w);
            }
        }
        _ => {
            return Err(invalid(
                "a water triangle stream (declaration 26) without its water vertex stream (27), or the other way",
            ));
        }
    }
    Ok(Mesh { vertices, parts, left_out, colours, water: water_of_vertex })
}

/// The colours of a checked vertex colour stream ([`DECL_VERTEX_COLOR`]):
/// three big-endian `f32` a vertex, each clamped to `[0, 1]` (a channel
/// may stand a thousandth past it, [`check_side_stream`]).
pub fn decode_colours(b: &VertexBuffer) -> Vec<[f32; 3]> {
    b.data
        .chunks_exact(12)
        .map(|c| std::array::from_fn(|k| bef32(c, 4 * k).clamp(0.0, 1.0)))
        .collect()
}

/// Checks a mesh's water streams against `surface`, its water parts'
/// triangles in order, and reads them: each named vertex's water values,
/// by vertex (the nine big-endian `f32` of its water vertex,
/// `POSITION1..3`). The triangle stream has
/// one element per surface triangle whose corners' vertex indices are that
/// triangle's (the same corners, in either order); each vertex maps to one
/// water vertex; the water vertex stream has exactly the water vertices
/// the triangles name, each a finite `f32` x9 (docs/games/h3/geometry.md,
/// "Water streams").
pub fn check_water_streams(t: &VertexBuffer, v: &VertexBuffer, surface: &[[u32; 3]]) -> Result<BTreeMap<u32, [f32; 9]>> {
    if t.stride != 12 || v.stride != 36 {
        return Err(invalid(format!(
            "water streams with strides {} and {}, not 12 and 36",
            t.stride, v.stride
        )));
    }
    if t.data.len() != 12 * t.count as usize || v.data.len() != 36 * v.count as usize {
        return Err(invalid(format!(
            "water streams of {} and {} bytes for {} triangles and {} water vertices",
            t.data.len(),
            v.data.len(),
            t.count,
            v.count
        )));
    }
    if t.count as usize != surface.len() {
        return Err(invalid(format!(
            "{} water triangles for {} water surface triangles",
            t.count,
            surface.len()
        )));
    }
    let mut water_of: BTreeMap<u32, u32> = BTreeMap::new();
    let mut named = vec![false; v.count as usize];
    for (k, (e, want)) in t.data.chunks_exact(12).zip(surface).enumerate() {
        let corners: [(u32, u32); 3] = std::array::from_fn(|j| {
            (u32::from(be16(e, 4 * j)), u32::from(be16(e, 4 * j + 2)))
        });
        let mut got = corners.map(|c| c.0);
        let mut want = *want;
        if got != want {
            got.sort_unstable();
            want.sort_unstable();
            if got != want {
                return Err(invalid(format!(
                    "water triangle {k} names vertices {:?}, its surface triangle {want:?}",
                    corners.map(|c| c.0)
                )));
            }
        }
        for (vertex, w) in corners {
            let slot = named.get_mut(w as usize).ok_or_else(|| {
                invalid(format!("water triangle {k} names water vertex {w} of {}", v.count))
            })?;
            *slot = true;
            if *water_of.entry(vertex).or_insert(w) != w {
                return Err(invalid(format!("vertex {vertex} names two water vertices")));
            }
        }
    }
    if let Some(w) = named.iter().position(|&n| !n) {
        return Err(invalid(format!("water vertex {w} of {} is named by no water triangle", v.count)));
    }
    if let Some(f) = v.data.chunks_exact(4).map(|c| bef32(c, 0)).find(|f| !f.is_finite()) {
        return Err(invalid(format!("a water vertex value {f} is not finite")));
    }
    Ok(water_of
        .into_iter()
        .map(|(vertex, w)| {
            let at = 36 * w as usize;
            (vertex, std::array::from_fn(|k| bef32(&v.data, at + 4 * k)))
        })
        .collect())
}

/// Checks a side stream's stride and element count against `n` vertices
/// and names it as left out. A vertex colour's channels are not checked
/// against `[0, 1]`: the stream is not carried, and Cyberdyne's and Shrine's
/// skies hold over-bright colours (1.106, 1.016) that refused the whole sky.
pub fn check_side_stream(b: &VertexBuffer, n: u32) -> Result<String> {
    let (stride, count, what) = side_stream(b.declaration, n)
        .ok_or_else(|| Error::Unsupported(format!("vertex declaration {} as a side stream", b.declaration)))?;
    if b.stride != stride || b.count != count {
        return Err(invalid(format!(
            "{what} (declaration {}): {} x {} bytes where {n} vertices take {count} x {stride}",
            b.declaration, b.count, b.stride
        )));
    }
    let why = if b.declaration == DECL_VERTEX_COLOR {
        "Halo 2's render model has no colour stream"
    } else {
        "Halo 2 has no PRT lighting"
    };
    Ok(format!("{what} (declaration {}): {why}; not carried", b.declaration))
}
