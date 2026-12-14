//! Vibey lighting's sun shadows from objects, drawn
//! (docs/engine/native-render/lighting/vibey-lighting.md, "Sun shadows from objects").
//!
//! [`SunShadows`] owns the persistent depth atlas and the planner of its
//! tiles ([`crate::sun_tiles`]). Each frame it:
//!
//! 1. plans the casters' tiles ([`SunShadows::plan`]);
//! 2. clears and draws only the tiles that changed ([`SunShadows::draw_tiles`]):
//!    each caster's world-space triangles, depth only, through its tile's
//!    orthographic rows, under a viewport and scissor on its rectangle;
//! 3. draws every receiver of every tile it meets ([`SunShadows::draw_receivers`]),
//!    the caster included, which is self-shadowing.
//!
//! The receiver is Vibey's own program (the design's fallback where a
//! material has no layer-11 receiver), built to retail's implementation 3
//! rules: the vertex gate is the world normal dotted with the direction
//! towards the light, clamped to `[0, 1]`, and the pixel term interpolates
//! between unity and the depth comparison by that gate, times the
//! caster's strength. A triangle whose three gates are zero multiplies by
//! exactly one and keeps the destination's RGB. The comparison is the
//! Sharp edge (`shaders::psh::shadow`, "The edge"): four bilinear taps
//! over a 3x3 texel tent, kept inside the tile's rectangle, then a ramp one
//! screen pixel wide. The term multiplies the frame's RGB; alpha is kept.
//! Receivers draw at the frame's depth (`LessEqual`, no depth write) with
//! the same vertex transform that laid it ([`SunShadows::draw_depth`]).
//!
//! Positions and normals are world space: the caller's skinning supplies
//! the blended rows. The materials' layer-10 depth writers and layer-11
//! receivers are not used here. In the game the frame graph prepares the
//! passes ([`SunShadows::prepare_tiles`], [`SunShadows::prepare_receivers`])
//! and records them in a scene stage, where receivers meet the guest's
//! W-buffer ([`SunFrame::depth`]; `crate::frame_graph`, `sun`).

use std::collections::HashMap;
use std::num::NonZeroU64;

use wgpu::util::DeviceExt;

use std::sync::Arc;

use crate::sun_casters::{Cutout, CutoutAddress, CutoutMap, CutoutRange};
use crate::sun_tiles::{SunCaster, SunPlan, SunTilePlanner};

/// The atlas's texel format.
pub const ATLAS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// The per-draw uniform block: clip rows, tile rows, rectangle, light,
/// bias and depth rule, as `vec4f`s.
const DRAW_BYTES: usize = 4 * 16 + 4 * 16 + 4 * 16;

/// Normal offset of a receiver's tile lookup, in tile texels.
const NORMAL_OFFSET_TEXELS: f32 = 1.5;
/// Constant depth bias of the lookup, in tile texels of depth.
const DEPTH_BIAS_TEXELS: f32 = 1.0;

pub(crate) const WGSL: &str = r#"
struct Draw {
    clip: array<vec4f, 4>,
    tile: array<vec4f, 4>,
    // x, y, width, height in atlas texels.
    rect: vec4f,
    // xyz: unit vector towards the light; w: strength.
    light: vec4f,
    // x: normal offset in world units; y: depth bias; z: the tile depth
    // where retail's distance fade starts, w: 1 / its depth. w = 0: none
    // (`sun_tiles::depth_fade_range`).
    bias: vec4f,
    // The guest's W-buffer: x its full scale, y 1 / far, z a floor flag,
    // w the bias towards the eye in view depth. x = 0: the rasterized
    // depth, as laid by vs_depth.
    depth: vec4f,
};
@group(0) @binding(0) var<uniform> d: Draw;
@group(1) @binding(0) var atlas: texture_depth_2d;

fn apply(m: array<vec4f, 4>, p: vec3f) -> vec4f {
    let q = vec4f(p, 1.0);
    return vec4f(dot(m[0], q), dot(m[1], q), dot(m[2], q), dot(m[3], q));
}

// Invariant, so a receiver meets the depth this laid at equal depth.
@vertex
fn vs_depth(@location(0) p: vec3f) -> @builtin(position) @invariant vec4f {
    return apply(d.clip, p);
}

// The tile's depth pass: the same transform, with a vertex past the tile's
// depth range (0 at the sphere's light-facing side, 1 at its far side)
// held at the range's end, not clipped. A part of the mesh outside the
// range is then at the nearest or farthest depth, not cut away into
// stripes of the tile.
@vertex
fn vs_tile(@location(0) p: vec3f) -> @builtin(position) vec4f {
    var q = apply(d.clip, p);
    q.z = clamp(q.z, 0.0, 1.0);
    return q;
}

// A triangle over the whole viewport at the far plane: clears one tile.
@vertex
fn vs_clear(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let x = f32((i << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(i & 2u) * 2.0 - 1.0;
    return vec4f(x, y, 1.0, 1.0);
}

struct Recv {
    @builtin(position) @invariant pos: vec4f,
    @location(0) tile: vec3f,
    @location(1) gate: f32,
};

@vertex
fn vs_receive(@location(0) p: vec3f, @location(1) n: vec3f) -> Recv {
    var o: Recv;
    o.pos = apply(d.clip, p);
    let len = length(n);
    let nn = select(vec3f(0.0), n / len, len > 1e-6);
    o.gate = clamp(dot(nn, d.light.xyz), 0.0, 1.0);
    o.tile = apply(d.tile, p + nn * d.bias.x).xyz;
    return o;
}

struct Term {
    @location(0) colour: vec4f,
    @builtin(frag_depth) depth: f32,
};

// The depth a receiver meets: the guest's W-buffer value for its view
// depth (as `xps_w_depth`), less the bias, or the rasterized depth.
fn receiver_depth(pos: vec4f) -> f32 {
    if d.depth.x <= 0.0 {
        return pos.z;
    }
    let w = max(1.0 / pos.w - d.depth.w, 0.0);
    let z = w * d.depth.x * d.depth.y;
    let q = select(z, floor(z), d.depth.z != 0.0);
    return clamp(q / d.depth.x, 0.0, 1.0);
}

@fragment
fn fs_receive(i: Recv) -> Term {
    let uv = vec2f(i.tile.x * 0.5 + 0.5, 0.5 - i.tile.y * 0.5);
    let inside = all(uv >= vec2f(0.0)) && all(uv <= vec2f(1.0));
    let r = clamp(i.tile.z, 0.0, 1.0) - d.bias.y;
    let lo = vec2i(d.rect.xy);
    let hi = lo + vec2i(d.rect.zw) - vec2i(1);
    let p = d.rect.xy + clamp(uv, vec2f(0.0), vec2f(1.0)) * d.rect.zw;
    let base = vec2i(floor(p));
    let f = fract(p);
    let wx = vec3f(1.0 - f.x, 1.0, f.x) * 0.5;
    let wy = vec3f(1.0 - f.y, 1.0, f.y) * 0.5;
    var coverage = 0.0;
    for (var row = 0; row < 3; row++) {
        let y = clamp(base.y + row - 1, lo.y, hi.y);
        for (var col = 0; col < 3; col++) {
            let x = clamp(base.x + col - 1, lo.x, hi.x);
            coverage += wx[col] * wy[row] * select(0.0, 1.0, textureLoad(atlas, vec2i(x, y), 0) >= r);
        }
    }
    let width = max(length(vec2f(dpdxFine(coverage), dpdyFine(coverage))), 1e-6);
    let lit = select(1.0, clamp(0.5 + (coverage - 0.5) / width, 0.0, 1.0), inside);
    // Retail fades an object shadow with distance behind its caster
    // (`sun_tiles::depth_fade`): the raw tile depth, not the clamped one
    // the lookup uses, so a receiver beyond the ramp's end is lit whatever
    // the atlas holds there.
    let fade = select(1.0, 1.0 - clamp((i.tile.z - d.bias.z) * d.bias.w, 0.0, 1.0), d.bias.w > 0.0);
    let term = 1.0 - i.gate * d.light.w * fade * (1.0 - lit);
    return Term(vec4f(term, term, term, 1.0), receiver_depth(i.pos));
}
"#;

/// The caster tiles' alpha-tested vertex stage ([`SunShadows`]'s
/// `vs_cut`): the tile's transform as `vs_tile`'s, and the model's texture
/// coordinate before either mask transform. With [`CUT_FRAGMENT_WGSL`]
/// ([`cut_wgsl`]).
pub(crate) const CUT_TILE_WGSL: &str = r#"
struct Draw {
    clip: array<vec4f, 4>,
    tile: array<vec4f, 4>,
    rect: vec4f,
    light: vec4f,
    bias: vec4f,
    depth: vec4f,
};
@group(0) @binding(0) var<uniform> d: Draw;

fn apply(m: array<vec4f, 4>, p: vec3f) -> vec4f {
    let q = vec4f(p, 1.0);
    return vec4f(dot(m[0], q), dot(m[1], q), dot(m[2], q), dot(m[3], q));
}

@vertex
fn vs_cut(@location(0) p: vec3f, @location(2) uv: vec2f) -> CutIn {
    var o: CutIn;
    var q = apply(d.clip, p);
    q.z = clamp(q.z, 0.0, 1.0);
    o.pos = q;
    o.uv = uv;
    return o;
}
"#;

/// The alpha-tested caster draws' fragment stage (`fs_cut`), shared by the
/// object-shadow tiles and the sun's cascades (`sun_world::SunDepth`): the
/// material's alpha test on the image's alpha, read from a storage buffer
/// (four texels a word) at group 1 ([`cut_layout`]) with the stage's
/// addressing and filter. A fragment that fails it writes no depth, so
/// light passes the hole. A vertex stage `vs_cut` writes [`CutIn`]'s
/// raw texture coordinate.
pub(crate) const CUT_FRAGMENT_WGSL: &str = r#"
@group(1) @binding(0) var<uniform> cut: Cut;
@group(1) @binding(1) var<storage, read> texels: array<u32>;

struct CutIn {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
};

@fragment
fn fs_cut(i: CutIn) {
    if !passes(alpha(i.uv)) {
        discard;
    }
}
"#;

/// The alpha test itself, with no bindings: the `Cut` block, `alpha(uv)`
/// (the filtered mask or product of masks at the mesh coordinate)
/// and `passes(a)`. The shader that appends it declares `cut: Cut` and
/// `texels: array<u32>` (the casters' [`CUT_FRAGMENT_WGSL`], the world's
/// fixed pass in `world.wgsl`).
pub(crate) const CUT_TEST_WGSL: &str = r#"
struct CutMap {
    // xy scale, zw offset of the texture coordinate.
    transform: vec4f,
    // width, height, then the u and v addressing: 0 repeat, 1 mirror,
    // 2 clamp, 3 border, 4 mirror once.
    shape: vec4u,
};

struct Cut {
    base: CutMap,
    // Comparison (sun_casters::AlphaCompare::code), reference, then one
    // sampler per map: bit 0 bilinear, bits 8..15 the border alpha.
    test: vec4u,
    // A zero width marks a single-mask material.
    multiply: CutMap,
};

// Index `i` of `n` under addressing `mode`; -1 outside a bordered image.
fn address(i: i32, n: i32, mode: u32) -> i32 {
    if mode == 0u {
        return ((i % n) + n) % n;
    }
    if mode == 1u {
        let t = ((i % (2 * n)) + 2 * n) % (2 * n);
        return select(2 * n - 1 - t, t, t < n);
    }
    if mode == 3u && (i < 0 || i >= n) {
        return -1;
    }
    return clamp(i, 0, n - 1);
}

fn texel(p: vec2i, shape: vec4u, start: u32, filter_bits: u32) -> f32 {
    let u = address(p.x, i32(shape.x), shape.z);
    let v = address(p.y, i32(shape.y), shape.w);
    if u < 0 || v < 0 {
        return f32(filter_bits >> 8u) / 255.0;
    }
    let i = start + u32(v) * shape.x + u32(u);
    return f32((texels[i >> 2u] >> ((i & 3u) * 8u)) & 0xffu) / 255.0;
}

fn mask_alpha(raw_uv: vec2f, mask: CutMap, start: u32, filter_bits: u32) -> f32 {
    var uv = raw_uv * mask.transform.xy + mask.transform.zw;
    let shape = mask.shape;
    if shape.z == 4u {
        uv.x = abs(uv.x);
    }
    if shape.w == 4u {
        uv.y = abs(uv.y);
    }
    let size = vec2f(shape.xy);
    if (filter_bits & 1u) == 0u {
        return texel(vec2i(floor(uv * size)), shape, start, filter_bits);
    }
    let p = uv * size - vec2f(0.5);
    let b = vec2i(floor(p));
    let f = p - floor(p);
    let top = mix(texel(b, shape, start, filter_bits), texel(b + vec2i(1, 0), shape, start, filter_bits), f.x);
    let bottom = mix(texel(b + vec2i(0, 1), shape, start, filter_bits), texel(b + vec2i(1, 1), shape, start, filter_bits), f.x);
    return mix(top, bottom, f.y);
}

fn alpha(uv: vec2f) -> f32 {
    let a = mask_alpha(uv, cut.base, 0u, cut.test.z);
    if cut.multiply.shape.x == 0u {
        return a;
    }
    let start = cut.base.shape.x * cut.base.shape.y;
    return a * mask_alpha(uv, cut.multiply, start, cut.test.w);
}

fn passes(a: f32) -> bool {
    let v = u32(round(clamp(a, 0.0, 1.0) * 255.0));
    let r = cut.test.y;
    let f = cut.test.x;
    if f == 0u {
        return false;
    }
    if f == 1u {
        return v < r;
    }
    if f == 2u {
        return v == r;
    }
    if f == 3u {
        return v <= r;
    }
    if f == 4u {
        return v > r;
    }
    if f == 5u {
        return v != r;
    }
    if f == 6u {
        return v >= r;
    }
    return true;
}
"#;

/// `vertex` (a `vs_cut`) with the shared fragment stage
/// [`CUT_FRAGMENT_WGSL`].
pub(crate) fn cut_wgsl(vertex: &str) -> String {
    format!("{vertex}{CUT_TEST_WGSL}{CUT_FRAGMENT_WGSL}")
}

/// Each device's cutout group layout and the cutouts' groups, by the
/// address of the cutout, which the entry holds so the address is not
/// reused.
struct CutGroups {
    device: wgpu::Device,
    layout: wgpu::BindGroupLayout,
    groups: HashMap<usize, (Arc<Cutout>, wgpu::BindGroup)>,
}

static CUT_GROUPS: std::sync::Mutex<Vec<CutGroups>> = std::sync::Mutex::new(Vec::new());

fn with_cut_groups<T>(device: &wgpu::Device, f: impl FnOnce(&mut CutGroups) -> T) -> T {
    let mut all = CUT_GROUPS.lock().unwrap_or_else(|e| e.into_inner());
    let at = match all.iter().position(|c| c.device == *device) {
        Some(at) => at,
        None => {
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("sun caster cutout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: NonZeroU64::new(CUT_BYTES as u64),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: NonZeroU64::new(4),
                        },
                        count: None,
                    },
                ],
            });
            all.push(CutGroups { device: device.clone(), layout, groups: HashMap::new() });
            all.len() - 1
        }
    };
    f(&mut all[at])
}

/// `device`'s layout of a cutout's group (group 1 of a `vs_cut`/`fs_cut`
/// pipeline): the `Cut` block, then the alpha texels.
pub(crate) fn cut_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    with_cut_groups(device, |c| c.layout.clone())
}

/// `cutout`'s group on `device`, made at its first draw and shared by
/// every mesh that draws it; the groups of cutouts nothing else holds any
/// more are dropped.
pub fn cut_group(device: &wgpu::Device, cutout: &Arc<Cutout>) -> wgpu::BindGroup {
    with_cut_groups(device, |c| {
        c.groups.retain(|_, (held, _)| Arc::strong_count(held) > 1);
        let key = Arc::as_ptr(cutout) as usize;
        if let Some((_, group)) = c.groups.get(&key) {
            return group.clone();
        }
        let block = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("sun caster cutout"),
            contents: &cut_block(cutout),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let texels = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("sun caster cutout alpha"),
            contents: &cut_texels(cutout),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sun caster cutout"),
            layout: &c.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: block.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: texels.as_entire_binding() },
            ],
        });
        c.groups.insert(key, (Arc::clone(cutout), group.clone()));
        group
    })
}

/// One `Cut` uniform block of [`CUT_TEST_WGSL`]: base, test, multiply.
const CUT_BYTES: usize = 80;

/// A mesh in world space: positions and per-vertex normals; a caster's
/// alpha-tested runs at the end of its indices, with its texture
/// coordinates ([`SunMesh::with_cutouts`]).
#[derive(Clone)]
pub struct SunMesh {
    pub(crate) vertices: wgpu::Buffer,
    pub(crate) indices: wgpu::Buffer,
    pub(crate) count: u32,
    /// The indices drawn solid: those before the first cutout run.
    pub(crate) solid: u32,
    vertex_count: u32,
    /// The texture coordinate at each vertex, with a cutout run.
    pub(crate) uvs: Option<wgpu::Buffer>,
    pub(crate) cutouts: Vec<CutoutRange>,
    /// Each cutout run's group ([`cut_group`]).
    pub(crate) cut_groups: Vec<wgpu::BindGroup>,
    /// A sphere holding every triangle, where the maker knows one: a local
    /// light's face this misses is not redrawn for the mesh
    /// (`sun_world::SunDepth::record_faces`). `None` meets every face.
    pub(crate) sphere: Option<([f32; 3], f32)>,
    /// Differs for each set of triangles uploaded: a mesh rewritten in
    /// place ([`SunMesh::refill`]) gets a new one.
    pub(crate) revision: u64,
}

/// A buffer write that runs ahead of the pass reading it, in the same
/// submission and in record order (`gpu::SunFrame::writes`): the buffer,
/// the offset and the bytes.
pub type BufferWrite = (wgpu::Buffer, u64, Vec<u8>);

static REVISIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn next_revision() -> u64 {
    REVISIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Bytes a kept buffer is made with for `len`: a power of two, at least
/// 256, so a mesh whose pose drops or adds a few triangles keeps its
/// buffer.
pub(crate) fn room(len: u64) -> u64 {
    len.max(256).next_power_of_two()
}

/// `bytes` in `held` when it has the room and takes copies (the write
/// pushed to `writes`), else in a new buffer of [`room`] made with them.
pub(crate) fn held_or_new(
    device: &wgpu::Device,
    held: Option<&wgpu::Buffer>,
    label: &str,
    bytes: Vec<u8>,
    usage: wgpu::BufferUsages,
    writes: &mut Vec<BufferWrite>,
) -> wgpu::Buffer {
    let usage = usage | wgpu::BufferUsages::COPY_DST;
    let len = bytes.len() as u64;
    if let Some(b) = held.filter(|b| b.size() >= len && b.usage().contains(usage)) {
        if len > 0 {
            writes.push((b.clone(), 0, bytes));
        }
        return b.clone();
    }
    let buffer = gfx::churn::create_buffer(
        device,
        &wgpu::BufferDescriptor { label: Some(label), size: room(len), usage, mapped_at_creation: true },
    );
    if len > 0 {
        buffer.get_mapped_range_mut(..len).expect("mapped at creation").copy_from_slice(&bytes);
    }
    buffer.unmap();
    buffer
}

fn check_mesh(positions: &[[f32; 3]], normals: &[[f32; 3]], indices: &[u32]) -> Result<(), SunRefused> {
    if positions.len() != normals.len() {
        return Err(SunRefused::Mesh("positions and normals differ in length"));
    }
    if indices.is_empty() || indices.len() % 3 != 0 {
        return Err(SunRefused::Mesh("indices are not whole triangles"));
    }
    if indices.iter().any(|&i| i as usize >= positions.len()) {
        return Err(SunRefused::Mesh("an index is past the last vertex"));
    }
    Ok(())
}

/// The indices drawn solid (those before the first of `cutouts`), once
/// the runs are checked against `count` indices over `vertices` vertices.
fn check_cutouts(vertices: usize, count: u32, uvs: &[[f32; 2]], cutouts: &[CutoutRange]) -> Result<u32, SunRefused> {
    let Some(first) = cutouts.first() else {
        return Ok(count);
    };
    if uvs.len() != vertices {
        return Err(SunRefused::Mesh("a cutout mesh needs a texture coordinate at each vertex"));
    }
    let mut at = first.first;
    for run in cutouts {
        if run.first != at || run.count == 0 || run.count % 3 != 0 {
            return Err(SunRefused::Mesh("cutout runs are not whole triangles one after another"));
        }
        at = at.saturating_add(run.count);
    }
    if at != count {
        return Err(SunRefused::Mesh("cutout runs do not end with the indices"));
    }
    Ok(first.first)
}

fn vertex_bytes(positions: &[[f32; 3]], normals: &[[f32; 3]]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(positions.len() * 24);
    for (p, n) in positions.iter().zip(normals) {
        for v in p.iter().chain(n) {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
    }
    bytes
}

impl SunMesh {
    pub fn new(
        device: &wgpu::Device,
        positions: &[[f32; 3]],
        normals: &[[f32; 3]],
        indices: &[u32],
    ) -> Result<Self, SunRefused> {
        check_mesh(positions, normals, indices)?;
        let vertices = gfx::churn::create_buffer_init(device, &wgpu::util::BufferInitDescriptor {
            label: Some("sun shadow mesh vertices"),
            contents: &vertex_bytes(positions, normals),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let indices_buffer = gfx::churn::create_buffer_init(device, &wgpu::util::BufferInitDescriptor {
            label: Some("sun shadow mesh indices"),
            contents: bytemuck::cast_slice(indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        Ok(Self {
            vertices,
            indices: indices_buffer,
            count: indices.len() as u32,
            solid: indices.len() as u32,
            vertex_count: positions.len() as u32,
            uvs: None,
            cutouts: Vec::new(),
            cut_groups: Vec::new(),
            sphere: None,
            revision: next_revision(),
        })
    }

    /// The mesh with `sphere` holding every triangle, so a map or a face it
    /// misses does not draw it.
    pub fn with_sphere(mut self, sphere: ([f32; 3], f32)) -> Self {
        self.sphere = Some(sphere);
        self
    }

    /// [`Self::new`] and [`Self::with_cutouts`] in one, into `held`'s
    /// buffers where they have the room (the bytes pushed to `writes`, to
    /// be copied ahead of the draw in its submission), else into new ones
    /// with room to grow (`room`). A caster kept from frame to frame
    /// (`sun_world::caster_meshes`) makes no buffer once its buffers fit
    /// its poses. `sphere` holds every triangle (`SunMesh::sphere`).
    #[allow(clippy::too_many_arguments)]
    pub fn refill(
        held: Option<&SunMesh>,
        device: &wgpu::Device,
        positions: &[[f32; 3]],
        normals: &[[f32; 3]],
        indices: &[u32],
        uvs: &[[f32; 2]],
        cutouts: &[CutoutRange],
        sphere: Option<([f32; 3], f32)>,
        writes: &mut Vec<BufferWrite>,
    ) -> Result<Self, SunRefused> {
        check_mesh(positions, normals, indices)?;
        let count = indices.len() as u32;
        let solid = check_cutouts(positions.len(), count, uvs, cutouts)?;
        let vertices = held_or_new(
            device,
            held.map(|h| &h.vertices),
            "sun shadow mesh vertices",
            vertex_bytes(positions, normals),
            wgpu::BufferUsages::VERTEX,
            writes,
        );
        let indices_buffer = held_or_new(
            device,
            held.map(|h| &h.indices),
            "sun shadow mesh indices",
            bytemuck::cast_slice(indices).to_vec(),
            wgpu::BufferUsages::INDEX,
            writes,
        );
        let uvs = (!cutouts.is_empty()).then(|| {
            held_or_new(
                device,
                held.and_then(|h| h.uvs.as_ref()),
                "sun shadow mesh texture coordinates",
                bytemuck::cast_slice(uvs).to_vec(),
                wgpu::BufferUsages::VERTEX,
                writes,
            )
        });
        Ok(Self {
            vertices,
            indices: indices_buffer,
            count,
            solid,
            vertex_count: positions.len() as u32,
            uvs,
            cutouts: cutouts.to_vec(),
            cut_groups: cutouts.iter().map(|run| cut_group(device, &run.cutout)).collect(),
            sphere,
            revision: next_revision(),
        })
    }

    /// This mesh with `cutouts`, runs of its indices drawn under their
    /// material's alpha test, which follow one another to the end of the
    /// indices; `uvs` the model's texture coordinate at each vertex. No
    /// cutout: the mesh as it is.
    pub fn with_cutouts(
        mut self,
        device: &wgpu::Device,
        uvs: &[[f32; 2]],
        cutouts: &[CutoutRange],
    ) -> Result<Self, SunRefused> {
        if cutouts.is_empty() {
            return Ok(self);
        }
        self.solid = check_cutouts(self.vertex_count as usize, self.count, uvs, cutouts)?;
        self.uvs = Some(gfx::churn::create_buffer_init(device, &wgpu::util::BufferInitDescriptor {
            label: Some("sun shadow mesh texture coordinates"),
            contents: bytemuck::cast_slice(uvs),
            usage: wgpu::BufferUsages::VERTEX,
        }));
        self.cutouts = cutouts.to_vec();
        self.cut_groups = cutouts.iter().map(|run| cut_group(device, &run.cutout)).collect();
        Ok(self)
    }
}

/// A cutout's `Cut` block ([`CUT_TEST_WGSL`]).
pub(crate) fn cut_block(c: &Cutout) -> [u8; CUT_BYTES] {
    let mode = |a: CutoutAddress| match a {
        CutoutAddress::Repeat => 0u32,
        CutoutAddress::Mirror => 1,
        CutoutAddress::Clamp => 2,
        CutoutAddress::Border(_) => 3,
        CutoutAddress::MirrorOnce => 4,
    };
    let filter_bits = |map: &CutoutMap| {
        let border = map.address.iter().find_map(|a| match a {
            CutoutAddress::Border(alpha) => Some(u32::from(*alpha)),
            _ => None,
        });
        u32::from(map.linear) | (border.unwrap_or(0) << 8)
    };
    let mut words = [0u32; CUT_BYTES / 4];
    let write_map = |dst: &mut [u32], map: &CutoutMap| {
        dst[..4].copy_from_slice(&map.transform.map(f32::to_bits));
        dst[4..].copy_from_slice(&[map.width, map.height, mode(map.address[0]), mode(map.address[1])]);
    };
    write_map(&mut words[..8], &c.map);
    words[8] = c.compare.code();
    words[9] = u32::from(c.reference);
    words[10] = filter_bits(&c.map);
    if let Some(other) = &c.multiply {
        words[11] = filter_bits(other);
        write_map(&mut words[12..], other);
    }
    let mut out = [0u8; CUT_BYTES];
    for (i, w) in words.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
    }
    out
}

/// The two images share a storage buffer. The second starts immediately
/// after the first, even mid-word. Only the end of the buffer is padded.
pub(crate) fn cut_texels(c: &Cutout) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(c.map.alpha.len() + c.multiply.as_ref().map_or(0, |m| m.alpha.len()) + 3);
    for map in std::iter::once(&c.map).chain(&c.multiply) {
        let texels = (map.width as usize).saturating_mul(map.height as usize).min(map.alpha.len());
        bytes.extend_from_slice(&map.alpha[..texels]);
    }
    bytes.resize(bytes.len().div_ceil(4).max(1) * 4, 0);
    bytes
}

/// Why a sun shadow draw was not made. Nothing is encoded for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SunRefused {
    Mesh(&'static str),
    /// A tile to draw has no caster mesh.
    NoCaster(u64),
}

/// The frame a receiver pass multiplies.
pub struct SunTarget<'a> {
    pub colour: &'a wgpu::TextureView,
    pub colour_format: wgpu::TextureFormat,
    /// The depth the receivers were laid in.
    pub depth: &'a wgpu::TextureView,
    pub depth_format: wgpu::TextureFormat,
}

/// One instance or cluster part that may receive sun tiles.
pub struct SunReceiver<'a> {
    pub mesh: &'a SunMesh,
    pub centre: [f32; 3],
    pub radius: f32,
}

#[derive(Clone, Copy)]
struct DrawBlock {
    clip: [[f32; 4]; 4],
    tile: [[f32; 4]; 4],
    rect: [f32; 4],
    light: [f32; 4],
    bias: [f32; 4],
    depth: [f32; 4],
}

impl DrawBlock {
    fn plain(clip: [[f32; 4]; 4]) -> Self {
        Self {
            clip,
            tile: clip,
            rect: [0.0; 4],
            light: [0.0; 4],
            bias: [0.0; 4],
            depth: [0.0; 4],
        }
    }

    fn write(&self, out: &mut [u8]) {
        let floats = self.clip.iter().chain(&self.tile).chain([
            &self.rect,
            &self.light,
            &self.bias,
            &self.depth,
        ]);
        for (i, v) in floats.flatten().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
}

/// The persistent atlas, its planner and the three programs.
pub struct SunShadows {
    planner: SunTilePlanner,
    atlas: wgpu::Texture,
    atlas_view: wgpu::TextureView,
    /// The atlas has never been written.
    fresh: bool,
    module: wgpu::ShaderModule,
    uniforms_layout: wgpu::BindGroupLayout,
    plain_layout: wgpu::PipelineLayout,
    receive_layout: wgpu::PipelineLayout,
    atlas_group: wgpu::BindGroup,
    clear: wgpu::RenderPipeline,
    /// The tiles' own depth pipeline (`vs_tile`), made at the first tile.
    tile: Option<wgpu::RenderPipeline>,
    depth: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    receive: HashMap<(wgpu::TextureFormat, wgpu::TextureFormat), wgpu::RenderPipeline>,
    cut_pipeline_layout: wgpu::PipelineLayout,
    /// The alpha-tested tiles' pipeline (`vs_cut`, `fs_cut`), made at the
    /// first cutout.
    cut: Option<wgpu::RenderPipeline>,
}

const UV_ATTRIBUTES: [wgpu::VertexAttribute; 1] = [wgpu::VertexAttribute {
    format: wgpu::VertexFormat::Float32x2,
    offset: 0,
    shader_location: 2,
}];

const UV_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: 8,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &UV_ATTRIBUTES,
};

const VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 2] = [
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x3,
        offset: 0,
        shader_location: 0,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x3,
        offset: 12,
        shader_location: 1,
    },
];

pub(crate) const VERTEX_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: 24,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &VERTEX_ATTRIBUTES,
};

pub(crate) fn depth_state(
    format: wgpu::TextureFormat,
    write: bool,
    compare: wgpu::CompareFunction,
) -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format,
        depth_write_enabled: Some(write),
        depth_compare: Some(compare),
        stencil: wgpu::StencilState::default(),
        bias: wgpu::DepthBiasState::default(),
    }
}

impl SunShadows {
    /// `atlas_edge` is a power of two, [`crate::sun_tiles::ATLAS_EDGE`] in
    /// the game.
    pub fn new(device: &wgpu::Device, atlas_edge: u32) -> Self {
        let atlas = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sun shadow atlas"),
            size: wgpu::Extent3d {
                width: atlas_edge,
                height: atlas_edge,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: ATLAS_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let atlas_view = atlas.create_view(&Default::default());
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sun shadows"),
            source: wgpu::ShaderSource::Wgsl(WGSL.into()),
        });
        let uniforms_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sun shadow draw"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: NonZeroU64::new(DRAW_BYTES as u64),
                },
                count: None,
            }],
        });
        let atlas_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sun shadow atlas"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let plain_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sun shadow depth"),
            bind_group_layouts: &[Some(&uniforms_layout)],
            immediate_size: 0,
        });
        let receive_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sun shadow receiver"),
            bind_group_layouts: &[Some(&uniforms_layout), Some(&atlas_layout)],
            immediate_size: 0,
        });
        let cut_layout = cut_layout(device);
        let cut_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sun tile cutout"),
            bind_group_layouts: &[Some(&uniforms_layout), Some(&cut_layout)],
            immediate_size: 0,
        });
        let atlas_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sun shadow atlas"),
            layout: &atlas_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&atlas_view),
            }],
        });
        let clear = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sun tile clear"),
            layout: Some(&plain_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_clear"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(depth_state(
                ATLAS_FORMAT,
                true,
                wgpu::CompareFunction::Always,
            )),
            multisample: wgpu::MultisampleState::default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        });
        Self {
            planner: SunTilePlanner::new(atlas_edge),
            atlas,
            atlas_view,
            fresh: true,
            module,
            uniforms_layout,
            plain_layout,
            receive_layout,
            atlas_group,
            clear,
            tile: None,
            depth: HashMap::new(),
            receive: HashMap::new(),
            cut_pipeline_layout,
            cut: None,
        }
    }

    pub fn atlas_edge(&self) -> u32 {
        self.planner.atlas_edge()
    }

    /// The atlas, readable (`render.sun_tiles` with `png`).
    pub fn atlas(&self) -> &wgpu::Texture {
        &self.atlas
    }

    /// Plans this frame's tiles against the atlas's contents.
    pub fn plan(&mut self, casters: &[SunCaster]) -> SunPlan {
        self.planner.plan(casters)
    }

    fn depth_pipeline(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
    ) -> wgpu::RenderPipeline {
        let (module, layout) = (&self.module, &self.plain_layout);
        self.depth
            .entry(format)
            .or_insert_with(|| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("sun shadow depth"),
                    layout: Some(layout),
                    vertex: wgpu::VertexState {
                        module,
                        entry_point: Some("vs_depth"),
                        compilation_options: Default::default(),
                        buffers: &[Some(VERTEX_LAYOUT)],
                    },
                    primitive: wgpu::PrimitiveState {
                        cull_mode: None,
                        ..Default::default()
                    },
                    depth_stencil: Some(depth_state(format, true, wgpu::CompareFunction::Less)),
                    multisample: wgpu::MultisampleState::default(),
                    fragment: None,
                    multiview_mask: None,
                    cache: None,
                })
            })
            .clone()
    }

    /// The pipeline that draws a caster into its tile: depth only into the
    /// atlas, a vertex outside the tile's depth range clamped.
    fn tile_pipeline(&mut self, device: &wgpu::Device) -> wgpu::RenderPipeline {
        let (module, layout) = (&self.module, &self.plain_layout);
        self.tile
            .get_or_insert_with(|| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("sun tile depth"),
                    layout: Some(layout),
                    vertex: wgpu::VertexState {
                        module,
                        entry_point: Some("vs_tile"),
                        compilation_options: Default::default(),
                        buffers: &[Some(VERTEX_LAYOUT)],
                    },
                    primitive: wgpu::PrimitiveState {
                        cull_mode: None,
                        ..Default::default()
                    },
                    depth_stencil: Some(depth_state(ATLAS_FORMAT, true, wgpu::CompareFunction::Less)),
                    multisample: wgpu::MultisampleState::default(),
                    fragment: None,
                    multiview_mask: None,
                    cache: None,
                })
            })
            .clone()
    }

    /// The pipeline that draws a caster's alpha-tested runs into its tile:
    /// [`Self::tile_pipeline`]'s depth, less the fragments whose alpha
    /// fails the material's test.
    fn cut_pipeline(&mut self, device: &wgpu::Device) -> wgpu::RenderPipeline {
        let layout = &self.cut_pipeline_layout;
        self.cut
            .get_or_insert_with(|| {
                let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("sun tile cutout"),
                    source: wgpu::ShaderSource::Wgsl(cut_wgsl(CUT_TILE_WGSL).into()),
                });
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("sun tile cutout"),
                    layout: Some(layout),
                    vertex: wgpu::VertexState {
                        module: &module,
                        entry_point: Some("vs_cut"),
                        compilation_options: Default::default(),
                        buffers: &[Some(VERTEX_LAYOUT), Some(UV_LAYOUT)],
                    },
                    primitive: wgpu::PrimitiveState {
                        cull_mode: None,
                        ..Default::default()
                    },
                    depth_stencil: Some(depth_state(ATLAS_FORMAT, true, wgpu::CompareFunction::Less)),
                    multisample: wgpu::MultisampleState::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &module,
                        entry_point: Some("fs_cut"),
                        compilation_options: Default::default(),
                        targets: &[],
                    }),
                    multiview_mask: None,
                    cache: None,
                })
            })
            .clone()
    }

    fn receive_pipeline(
        &mut self,
        device: &wgpu::Device,
        colour: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
    ) -> wgpu::RenderPipeline {
        let (module, layout) = (&self.module, &self.receive_layout);
        self.receive
            .entry((colour, depth))
            .or_insert_with(|| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("sun shadow receiver"),
                    layout: Some(layout),
                    vertex: wgpu::VertexState {
                        module,
                        entry_point: Some("vs_receive"),
                        compilation_options: Default::default(),
                        buffers: &[Some(VERTEX_LAYOUT)],
                    },
                    primitive: wgpu::PrimitiveState {
                        cull_mode: None,
                        ..Default::default()
                    },
                    depth_stencil: Some(depth_state(
                        depth,
                        false,
                        wgpu::CompareFunction::LessEqual,
                    )),
                    multisample: wgpu::MultisampleState::default(),
                    fragment: Some(wgpu::FragmentState {
                        module,
                        entry_point: Some("fs_receive"),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: colour,
                            // The frame times the term; alpha is kept.
                            blend: Some(wgpu::BlendState {
                                color: wgpu::BlendComponent {
                                    src_factor: wgpu::BlendFactor::Dst,
                                    dst_factor: wgpu::BlendFactor::Zero,
                                    operation: wgpu::BlendOperation::Add,
                                },
                                alpha: wgpu::BlendComponent {
                                    src_factor: wgpu::BlendFactor::Zero,
                                    dst_factor: wgpu::BlendFactor::One,
                                    operation: wgpu::BlendOperation::Add,
                                },
                            }),
                            write_mask: wgpu::ColorWrites::COLOR,
                        })],
                    }),
                    multiview_mask: None,
                    cache: None,
                })
            })
            .clone()
    }

    /// One uniform buffer holding `blocks` at the device's dynamic-offset
    /// alignment, its bind group and the stride.
    fn uniforms(&self, device: &wgpu::Device, blocks: &[DrawBlock]) -> (wgpu::BindGroup, u32) {
        let align = device.limits().min_uniform_buffer_offset_alignment.max(1) as usize;
        let stride = DRAW_BYTES.div_ceil(align) * align;
        let mut bytes = vec![0u8; stride * blocks.len().max(1)];
        for (i, b) in blocks.iter().enumerate() {
            b.write(&mut bytes[i * stride..i * stride + DRAW_BYTES]);
        }
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("sun shadow draws"),
            contents: &bytes,
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sun shadow draws"),
            layout: &self.uniforms_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &buffer,
                    offset: 0,
                    size: NonZeroU64::new(DRAW_BYTES as u64),
                }),
            }],
        });
        (group, stride as u32)
    }

    /// Clears and draws the tiles `plan` marks for redrawing, each from
    /// its caster's mesh in `casters`. A tile kept from an earlier frame is
    /// not touched. Counts the caster draws in `plan.work.tile_draws`.
    pub fn draw_tiles(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        plan: &mut SunPlan,
        casters: &[(u64, &SunMesh)],
    ) -> Result<(), SunRefused> {
        if let Some(pass) = self.prepare_tiles(device, plan, casters)? {
            pass.record(encoder);
        }
        Ok(())
    }

    /// [`Self::draw_tiles`], prepared: everything the tiles' pass uses is
    /// made now, and [`TilePass::record`] only records. `None` when no
    /// tile is drawn. The atlas counts as written from here on; a caller
    /// that does not record the pass calls [`Self::invalidate`].
    pub fn prepare_tiles(
        &mut self,
        device: &wgpu::Device,
        plan: &mut SunPlan,
        casters: &[(u64, &SunMesh)],
    ) -> Result<Option<TilePass>, SunRefused> {
        let mesh_of = |id: u64| casters.iter().find(|(c, _)| *c == id).map(|(_, m)| *m);
        let mut work = Vec::new();
        let mut cut = None;
        for tile in plan.tiles.iter().filter(|t| t.redraw) {
            let Some(mesh) = mesh_of(tile.id) else {
                // The planner thinks the tile is drawn; it is not.
                self.planner.invalidate();
                return Err(SunRefused::NoCaster(tile.id));
            };
            if !mesh.cut_groups.is_empty() && cut.is_none() {
                cut = Some(self.cut_pipeline(device));
            }
            work.push(TileWork { rect: tile.rect, mesh: mesh.clone() });
        }
        if work.is_empty() && !self.fresh {
            return Ok(None);
        }
        let blocks: Vec<DrawBlock> = plan
            .tiles
            .iter()
            .filter(|t| t.redraw)
            .map(|t| DrawBlock::plain(t.rows))
            .collect();
        let (group, stride) = self.uniforms(device, &blocks);
        let depth = self.tile_pipeline(device);
        let pass = TilePass {
            atlas: self.atlas_view.clone(),
            clear_atlas: self.fresh,
            clear: self.clear.clone(),
            depth,
            cut,
            group,
            stride,
            work,
        };
        self.fresh = false;
        plan.work.tile_draws += pass.work.len() as u32;
        Ok(Some(pass))
    }

    /// The atlas no longer holds what the planner thinks: every tile is
    /// drawn again at the next plan, and the atlas cleared.
    pub fn invalidate(&mut self) {
        self.planner.invalidate();
        self.fresh = true;
    }

    /// Lays `meshes`' depth under `clip` rows into `depth`, with the vertex
    /// transform the receivers use, so they meet it at equal depth.
    pub fn draw_depth(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        depth: (&wgpu::TextureView, wgpu::TextureFormat),
        clip: [[f32; 4]; 4],
        meshes: &[&SunMesh],
        clear: bool,
    ) {
        let (view, format) = depth;
        let (group, _) = self.uniforms(device, &[DrawBlock::plain(clip)]);
        let pipeline = self.depth_pipeline(device, format);
        let load = |v: f32| {
            if clear {
                wgpu::LoadOp::Clear(v)
            } else {
                wgpu::LoadOp::Load
            }
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("sun shadow receiver depth"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view,
                depth_ops: Some(wgpu::Operations {
                    load: load(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: format.has_stencil_aspect().then_some(wgpu::Operations {
                    load: if clear {
                        wgpu::LoadOp::Clear(0)
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store: wgpu::StoreOp::Store,
                }),
            }),
            timestamp_writes: gfx::timing::pass_stamps("sun shadow receiver depth").render(),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[0]);
        for mesh in meshes {
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.count, 0, 0..1);
        }
    }

    /// Multiplies `target` by the sun shadow of every tile each receiver
    /// meets. Counts the draws in `plan.work.receiver_draws`.
    pub fn draw_receivers(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        target: &SunTarget<'_>,
        clip: [[f32; 4]; 4],
        plan: &mut SunPlan,
        receivers: &[SunReceiver<'_>],
    ) {
        let frame = SunFrame {
            clip,
            depth: [0.0; 4],
            viewport: None,
        };
        let formats = (target.colour_format, target.depth_format);
        if let Some(pass) = self.prepare_receivers(device, formats, &frame, plan, None, receivers) {
            pass.record(encoder, target.colour, target.depth);
        }
    }

    /// [`Self::draw_receivers`], prepared for a frame whose attachments
    /// have `formats` (colour, depth), against `only`'s tile when given,
    /// else every tile. `None` when no receiver meets a tile.
    pub fn prepare_receivers(
        &mut self,
        device: &wgpu::Device,
        formats: (wgpu::TextureFormat, wgpu::TextureFormat),
        frame: &SunFrame,
        plan: &mut SunPlan,
        only: Option<u64>,
        receivers: &[SunReceiver<'_>],
    ) -> Option<ReceiverPass> {
        let mut blocks = Vec::new();
        let mut draws = Vec::new();
        let tiles = || {
            plan.tiles
                .iter()
                .filter(|t| only.is_none_or(|id| t.id == id))
        };
        for r in receivers {
            for tile in tiles().filter(|t| t.meets(r.centre, r.radius)) {
                let [x, y, w, h] = tile.rect;
                let l = tile.towards_light;
                let fade = crate::sun_tiles::depth_fade_range(l, tile.radius);
                draws.push(r.mesh.clone());
                blocks.push(DrawBlock {
                    clip: frame.clip,
                    tile: tile.rows,
                    rect: [x as f32, y as f32, w as f32, h as f32],
                    light: [l[0], l[1], l[2], tile.strength],
                    bias: [
                        NORMAL_OFFSET_TEXELS * tile.texel(),
                        DEPTH_BIAS_TEXELS / tile.edge as f32,
                        fade[0],
                        fade[1],
                    ],
                    depth: frame.depth,
                });
            }
        }
        if draws.is_empty() {
            return None;
        }
        let (group, stride) = self.uniforms(device, &blocks);
        let pipeline = self.receive_pipeline(device, formats.0, formats.1);
        plan.work.receiver_draws += draws.len() as u32;
        Some(ReceiverPass {
            pipeline,
            atlas_group: self.atlas_group.clone(),
            group,
            stride,
            draws,
            viewport: frame.viewport,
            stencil: formats.1.has_stencil_aspect(),
        })
    }
}

/// The view a receiver pass draws in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunFrame {
    /// World to clip, as rows.
    pub clip: [[f32; 4]; 4],
    /// The guest's W-buffer rule: full scale, 1 / far, a floor flag (1 or
    /// 0) and the bias towards the eye in view depth. All zero: the
    /// receivers meet the rasterized depth ([`SunShadows::draw_depth`]).
    pub depth: [f32; 4],
    /// `x, y, width, height` in the attachments' texels; `None`, all of
    /// them.
    pub viewport: Option<[f32; 4]>,
}

/// One tile the pass draws: its rectangle and its caster's mesh.
struct TileWork {
    rect: [u32; 4],
    mesh: SunMesh,
}

/// The tiles' pass, prepared ([`SunShadows::prepare_tiles`]).
pub struct TilePass {
    atlas: wgpu::TextureView,
    clear_atlas: bool,
    clear: wgpu::RenderPipeline,
    depth: wgpu::RenderPipeline,
    /// The alpha-tested runs' pipeline, when a tile has one.
    cut: Option<wgpu::RenderPipeline>,
    group: wgpu::BindGroup,
    stride: u32,
    work: Vec<TileWork>,
}

impl TilePass {
    /// Caster draws the pass makes.
    pub fn draws(&self) -> usize {
        self.work.len()
    }

    pub fn record(&self, encoder: &mut wgpu::CommandEncoder) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("sun tiles"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.atlas,
                depth_ops: Some(wgpu::Operations {
                    load: if self.clear_atlas {
                        wgpu::LoadOp::Clear(1.0)
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: gfx::timing::pass_stamps("sun tiles").render(),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        for (i, work) in self.work.iter().enumerate() {
            let [x, y, w, h] = work.rect;
            let mesh = &work.mesh;
            pass.set_viewport(x as f32, y as f32, w as f32, h as f32, 0.0, 1.0);
            pass.set_scissor_rect(x, y, w, h);
            pass.set_bind_group(0, &self.group, &[i as u32 * self.stride]);
            pass.set_pipeline(&self.clear);
            pass.draw(0..3, 0..1);
            pass.set_pipeline(&self.depth);
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            if mesh.solid > 0 {
                pass.draw_indexed(0..mesh.solid, 0, 0..1);
            }
            if let (Some(cut), Some(uvs)) = (&self.cut, &mesh.uvs)
                && !mesh.cut_groups.is_empty()
            {
                pass.set_pipeline(cut);
                pass.set_vertex_buffer(1, uvs.slice(..));
                for (run, group) in mesh.cutouts.iter().zip(&mesh.cut_groups) {
                    pass.set_bind_group(1, group, &[]);
                    pass.draw_indexed(run.first..run.first + run.count, 0, 0..1);
                }
            }
        }
    }
}

/// A receiver pass, prepared ([`SunShadows::prepare_receivers`]).
pub struct ReceiverPass {
    pipeline: wgpu::RenderPipeline,
    atlas_group: wgpu::BindGroup,
    group: wgpu::BindGroup,
    stride: u32,
    draws: Vec<SunMesh>,
    viewport: Option<[f32; 4]>,
    stencil: bool,
}

impl ReceiverPass {
    /// Receiver draws the pass makes.
    pub fn draws(&self) -> usize {
        self.draws.len()
    }

    /// Multiplies `colour` where `depth` holds the receivers.
    pub fn record(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        colour: &wgpu::TextureView,
        depth: &wgpu::TextureView,
    ) {
        fn kept<V>() -> wgpu::Operations<V> {
            wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            }
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("sun shadow receivers"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: colour,
                depth_slice: None,
                resolve_target: None,
                ops: kept(),
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(kept()),
                stencil_ops: self.stencil.then(kept),
            }),
            timestamp_writes: gfx::timing::pass_stamps("sun shadow receivers").render(),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if let Some([x, y, w, h]) = self.viewport {
            pass.set_viewport(x, y, w, h, 0.0, 1.0);
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(1, &self.atlas_group, &[]);
        for (i, mesh) in self.draws.iter().enumerate() {
            pass.set_bind_group(0, &self.group, &[i as u32 * self.stride]);
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.count, 0, 0..1);
        }
    }
}

#[cfg(test)]
mod tests {
    /// A kept buffer's room: a power of two, never under 256 bytes, so a
    /// pose a few triangles larger fits the buffer it had.
    #[test]
    fn a_kept_buffer_has_room_to_grow() {
        assert_eq!(super::room(0), 256);
        assert_eq!(super::room(24), 256);
        assert_eq!(super::room(256), 256);
        assert_eq!(super::room(257), 512);
        assert_eq!(super::room(576), 1024);
    }

    #[test]
    fn the_sun_program_validates() {
        shaders::validate(super::WGSL).expect("sun shadow WGSL");
        shaders::validate(&super::cut_wgsl(super::CUT_TILE_WGSL)).expect("sun tile cutout WGSL");
    }

    /// A cutout's block: the transform, the image's shape and addressing,
    /// then the test, as `fs_cut` reads them.
    #[test]
    fn a_cutouts_block_and_texels_are_laid_out_for_the_program() {
        use crate::sun_casters::{AlphaCompare, Cutout, CutoutAddress, CutoutMap};
        let c = Cutout {
            map: CutoutMap {
                width: 3,
                height: 1,
                alpha: vec![0, 128, 255],
                transform: [2.0, 1.0, 0.5, 0.0],
                address: [CutoutAddress::Mirror, CutoutAddress::Border(9)],
                linear: true,
            },
            multiply: None,
            compare: AlphaCompare::Greater,
            reference: 0x7f,
        };
        let b = super::cut_block(&c);
        let word = |i: usize| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!(f32::from_bits(word(0)), 2.0);
        assert_eq!(f32::from_bits(word(2)), 0.5);
        assert_eq!([word(4), word(5), word(6), word(7)], [3, 1, 1, 3]);
        assert_eq!([word(8), word(9), word(10), word(11)], [4, 0x7f, (9 << 8) | 1, 0]);
        assert_eq!(word(16), 0, "no second image");
        assert_eq!(super::cut_texels(&c), [0, 128, 255, 0]);

        let other = CutoutMap {
            width: 1,
            height: 2,
            alpha: vec![75, 96],
            transform: [1.0, 3.0, 0.0, -0.25],
            address: [CutoutAddress::Clamp, CutoutAddress::Border(127)],
            linear: false,
        };
        let product = Cutout { multiply: Some(other), ..c };
        let b = super::cut_block(&product);
        let word = |i: usize| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!(word(11), 127 << 8);
        assert_eq!(f32::from_bits(word(13)), 3.0);
        assert_eq!(f32::from_bits(word(15)), -0.25);
        assert_eq!([word(16), word(17), word(18), word(19)], [1, 2, 2, 3]);
        assert_eq!(super::cut_texels(&product), [0, 128, 255, 75, 96, 0, 0, 0]);
    }
}
