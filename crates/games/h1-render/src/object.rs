//! An object part drawn through its Halo 1 look
//! (docs/engine/native-render/h1-shaders.md, "Where the family plugs in"
//! and "Sorting and transparency"): the section's streams as the family's
//! vertex layout, the part's buffers, and the transparent list's key for a
//! part.
//!
//! A family's vertex stage reads [`ObjectVertex`]: the position the section
//! stores decompressed, the normal, the texture coordinate, and the two-node
//! skin (palette indices and the first's weight). Where the translated
//! path gives a vertex program the guest's registers, the family declares
//! the five semantics it reads ([`SEMANTICS`]) over the same stream formats
//! ([`native_render::object_streams`]).

use bytemuck::{Pod, Zeroable};
use frame_scene::transparent::SortItem;

use super::look::{SortClass, TransparentEntry};
use native_render::object_streams::{self, Attribute, StreamData, StreamElement};

/// One vertex of an object part as a family reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct ObjectVertex {
    /// Model space, decompressed.
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    /// Palette indices of the two nodes that move it.
    pub nodes: [u32; 2],
    /// The first node's weight; the second's is its complement.
    pub weight: f32,
}

/// The semantics the family declares, one per [`ObjectVertex`] attribute
/// in order: position, normal, texture coordinate, node indices, node
/// weights ([`object_streams::semantic_name`]).
pub const SEMANTICS: [u16; 5] = [0, 4, 3, 1, 2];

/// The vertex attributes of [`ObjectVertex`], at shader locations 0 to 4
/// (position, normal, uv, nodes, weight).
pub fn vertex_attributes() -> [wgpu::VertexAttribute; 5] {
    use std::mem::offset_of as at;
    let attribute = |format, offset, shader_location| wgpu::VertexAttribute { format, offset: offset as u64, shader_location };
    [
        attribute(wgpu::VertexFormat::Float32x3, at!(ObjectVertex, position), 0),
        attribute(wgpu::VertexFormat::Float32x3, at!(ObjectVertex, normal), 1),
        attribute(wgpu::VertexFormat::Float32x2, at!(ObjectVertex, uv), 2),
        attribute(wgpu::VertexFormat::Uint32x2, at!(ObjectVertex, nodes), 3),
        attribute(wgpu::VertexFormat::Float32, at!(ObjectVertex, weight), 4),
    ]
}

/// The palette index an attribute value names: a byte attribute is stored
/// over 255, the others as they are.
fn index(format: Attribute, v: f32) -> u32 {
    let raw = if matches!(format, Attribute::PByte(_)) { v * 255.0 } else { v };
    raw.round().max(0.0) as u32
}

/// The `count` vertices of a section, read through `formats` (each
/// stream's elements, in the streams' order, as
/// [`object_streams::StreamFormats::elements`] gives them) and
/// `decompression` (the section's rows `c[170..172]`,
/// `scene_extract::layout::object_nodes::decompression_rows`): position
/// `v * rows[0] + rows[1]`, texture coordinate `uv * rows[2].xy + rows[2].zw`.
/// A section with no node indices moves with palette index 0, weight 1.
/// An error names the stream that is missing or short.
pub fn vertices(
    streams: &[Option<StreamData<'_>>],
    formats: &[Vec<StreamElement>],
    count: usize,
    decompression: &[[f32; 4]; 3],
) -> Result<Vec<ObjectVertex>, String> {
    let declaration = object_streams::declaration(&SEMANTICS, formats);
    let per = declaration.len();
    let expanded = object_streams::expand(&declaration, streams, count)?;
    // The register each declared element fills, and its format.
    let slot = |register: u8| declaration.iter().position(|e| e.register == register);
    let format = |register: u8| declaration.iter().find(|e| e.register == register).map(|e| e.format);
    let [scale, shift, tex] = *decompression;
    let mut out = Vec::with_capacity(count);
    for v in 0..count {
        let row = &expanded[v * per..(v + 1) * per];
        let get = |register: u8| slot(register).map(|k| row[k]);
        let mut vertex = ObjectVertex { weight: 1.0, ..Default::default() };
        if let Some(p) = get(0) {
            vertex.position = [0, 1, 2].map(|i| p[i] * scale[i] + shift[i]);
        }
        if let Some(n) = get(1) {
            vertex.normal = [n[0], n[1], n[2]];
        }
        if let Some(t) = get(2) {
            vertex.uv = [t[0] * tex[0] + tex[2], t[1] * tex[1] + tex[3]];
        }
        if let (Some(n), Some(f)) = (get(3), format(3)) {
            vertex.nodes = [index(f, n[0]), index(f, n[1])];
        }
        if let Some(w) = get(4) {
            vertex.weight = w[0];
        }
        out.push(vertex);
    }
    Ok(out)
}

/// A part's vertices and its triangle-list indices on the GPU.
#[derive(Clone)]
pub struct Part {
    pub vertices: wgpu::Buffer,
    pub indices: wgpu::Buffer,
    pub index_count: u32,
}

impl Part {
    /// Uploads a part: `indices` index `vertices` as a triangle list.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, vertices: &[ObjectVertex], indices: &[u32]) -> Self {
        let make = |label: &str, usage, bytes: &[u8]| {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: bytes.len().max(4) as u64,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buffer, 0, bytes);
            buffer
        };
        Self {
            vertices: make("h1 object vertices", wgpu::BufferUsages::VERTEX, bytemuck::cast_slice(vertices)),
            indices: make("h1 object indices", wgpu::BufferUsages::INDEX, bytemuck::cast_slice(indices)),
            index_count: indices.len() as u32,
        }
    }
}

impl SortClass {
    /// The guest's class word for a Halo 1 transparent. The guest takes it
    /// from the shader's sort layer (`native_scene_lists::transparents`,
    /// `geometry_class`: layer 0 to 3 give 3, 1, 2, 0); Halo 1's shaders have
    /// no layer, so every one takes the normal layer's, 2. **S** that Halo 1's
    /// own order within a frame is the same layer for world and object parts.
    pub const fn guest_class(self) -> i32 {
        match self {
            SortClass::World | SortClass::Object => 2,
        }
    }
}

/// A transparent part's depth as the guest's list takes it
/// (`native_scene_lists::transparents::entry_depth`): minus the distance
/// along the view's forward from the camera to `position`, less the
/// bounding `radius`. Farther parts are smaller, so the list sorts back to
/// front.
pub fn entry_depth(camera: [f32; 3], forward: [f32; 3], position: [f32; 3], radius: f32) -> f32 {
    let [x, y, z] = [0, 1, 2].map(|i| position[i] - camera[i]);
    let d = 0.0 - ((z * forward[2] + y * forward[1]) + x * forward[0]);
    d - radius
}

/// The key of a Halo 1 transparent in the transparent list: the class its
/// origin takes, its depth ([`entry_depth`]) and its tie (the part's order,
/// so equal depths keep it). The list sorts these with the Halo 2 entries'
/// keys as one, back to front.
pub fn sort_item(entry: TransparentEntry, depth: f32, tie: i32) -> SortItem {
    SortItem { class: entry.class.guest_class(), depth, tie, plane: false }
}
