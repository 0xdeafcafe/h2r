//! Render models on the GPU: each model's vertices, indices and inverse
//! rest frames uploaded once when it is added; per view one write of the
//! drawn objects' node matrices and instance records, and one render pass
//! into the game's own colour target and depth with an indexed draw per
//! (object, part), skinned in the vertex shader (`models.wgsl`).

use std::collections::{HashMap, HashSet};

use bytemuck::{Pod, Zeroable};

use crate::camera::{Mat4, RenderCamera};
use crate::cull::Frustum;
use crate::gpu::{DepthRule, Image, PassViewport};
use crate::instances::{FrameObjects, InstanceRecord, ObjectInput, pack};
use crate::model::{Model, ModelVertex, NodeMatrix};

const SHADER: &str = include_str!("models.wgsl");

// Keep the nearest pools per eye, independent of insertion order or
// the number of earlier rooms still resident. Zero range ends the list.
fn nearby(fixtures: &[[f32; 3]], eye: [f32; 3]) -> [[f32; 4]; 4] {
    let mut rows = [[0.; 4]; 4];
    let mut distances = [64. * 64.; 4];
    for &p in fixtures {
        let d = (0..3).map(|i| (eye[i] - p[i]).powi(2)).sum::<f32>();
        if let Some(i) = distances.iter().position(|&old| d < old) {
            distances[i..].rotate_right(1);
            rows[i..].rotate_right(1);
            distances[i] = d;
            rows[i] = [p[0], p[1], p[2], 7.0];
        }
    }
    rows
}

#[test]
fn downlights_follow_the_view_across_streamed_rooms() {
    let positions = [77., 12., 3., 25., 9., 7.].map(|x| [x, 0., 0.]);
    assert_eq!(nearby(&positions, [0.; 3]).map(|p| p[0]), [3., 7., 9., 12.]);
    assert_eq!(nearby(&positions, [92., 0., 0.]).map(|p| p[3]), [7., 0., 0., 0.]);
}

/// One local beam for generated geometry. Eye lamps follow the rendered
/// camera (including a blended frame), vehicle lamps stay on their marker.
#[derive(Clone, Copy, Debug)]
pub struct Lamp {
    pub origin: [f32; 3],
    pub axis: Option<[f32; 3]>,
    pub colour: [f32; 3],
    pub half_angle: f32,
    pub falloff: f32,
    pub cutoff: f32,
}

impl Lamp {
    fn rows(self, camera: &RenderCamera) -> [[f32; 4]; 3] {
        let (origin, axis, focus) = match self.axis {
            Some(axis) => (self.origin, axis, 1.0),
            None => {
                // A detached camera or a spectator cannot carry the player's light.
                let d2 = (0..3).map(|i| (camera.position[i] - self.origin[i]).powi(2)).sum::<f32>();
                if !d2.is_finite() || d2 > 1.0 {
                    return Default::default();
                }
                (camera.position, camera.forward, crate::glow_lights::spot_focus())
            }
        };
        let [x, y, z] = origin;
        let [a, b, c] = axis;
        let [r, g, b_light] = self.colour;
        [[x, y, z, self.cutoff], [a, b, c, self.half_angle.tan() / focus], [r, g, b_light, self.falloff]]
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct FrameUniform {
    view_proj: Mat4,
    depth: [f32; 4],
    /// RGB ambient, W the terrain texture frequency (zero for ordinary UVs).
    ambient: [f32; 4],
    light: [f32; 4],
    /// The depth offset in world units: x its units, y its slope's scale.
    offset: [f32; 4],
    /// Built ground's light ([`BuiltLight`]): the open sky's upper colour,
    /// `w` 1 where the live sun's block and maps are read.
    sky_up: [f32; 4],
    /// The open sky's lower colour.
    sky_down: [f32; 4],
    /// The warm bounce.
    bounce: [f32; 4],
    /// The sun's colour times power, `w` 1 where there is a built light.
    sun: [f32; 4],
    /// Per-channel jamb positions and remaining lifetimes, then the
    /// paint-in and its shape (`bodies::Formation`), in that order.
    formation: [[f32; 4]; 4],
    lamp: [[f32; 4]; 3],
    fixtures: [[f32; 4]; 4],
    eye: [f32; 4],
}

impl FrameUniform {
    /// The rows of `built`, `receive` saying whether the pass reads the
    /// live sun; all zero for none.
    fn built_rows(built: Option<&BuiltLight>, receive: bool) -> [[f32; 4]; 4] {
        let Some(b) = built else { return [[0.0; 4]; 4] };
        let row = |c: [f32; 3], w: f32| [c[0], c[1], c[2], w];
        [row(b.upper, f32::from(u8::from(receive))), row(b.ground, 0.0), row(b.bounce, 0.0), row(b.sun, 1.0)]
    }
}

/// The light built ground draws with (docs/engine/sim-collision/
/// terrain-patches.md, "Draw"): the open sky's hemisphere, its bounce and
/// the sun, in the lightmap page's units (0.5 draws the base map whole), as
/// Lighting Dynamic's outdoor record holds them
/// (`cluster_light::GpuCluster`). A vertex with a light of its own
/// ([`vertex_light`]) takes them by its baked sky and sun visibility.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BuiltLight {
    pub upper: [f32; 3],
    pub ground: [f32; 3],
    pub bounce: [f32; 3],
    /// The sun's colour times power, before the live sun's tint and
    /// strength (the sun block's, where `receive`).
    pub sun: [f32; 3],
    /// Whether a fragment also takes the live sun's tint, strength,
    /// exposure and shadow maps (Lighting Dynamic).
    pub receive: bool,
}

/// The fixed lighting of the first cut (docs: "Shading"): ambient and one
/// directional light from above and to the side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lighting {
    pub ambient: [f32; 3],
    /// Towards the light, world space.
    pub direction: [f32; 3],
    pub diffuse: f32,
}

impl Lighting {
    pub const DEFAULT: Self = Self {
        ambient: [0.45, 0.45, 0.45],
        direction: [0.36, 0.48, 0.8],
        diffuse: 0.65,
    };
}

struct GpuModel {
    /// The model without its vertices and indices (draws, inverse frames).
    model: Model,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    group: wgpu::BindGroup,
    /// Per model-local material.
    materials: HashMap<u16, wgpu::BindGroup>,
    /// A light a vertex, RGBA8 ([`GpuModels::set_vertex_light`]): all zero
    /// (alpha 0: none, lit by the frame's light) until one is set.
    light: wgpu::Buffer,
    /// How many vertices the vertex buffer holds.
    vertex_count: usize,
}

/// A vertex's own light as the stream holds it: the share of the sky it
/// sees, the share of the sun it sees, the formation channel (off) and alpha 1
/// (`models.wgsl`, `fs_main`).
pub fn vertex_light(sky: f32, sun: f32) -> [u8; 4] {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    [byte(sky), byte(sun), 0, 255]
}

/// The sky and sun shares of a stream entry; `None` for a vertex with no
/// light of its own.
pub fn vertex_shares(light: [u8; 4]) -> Option<[f32; 2]> {
    (light[3] > 127).then(|| [f32::from(light[0]) / 255.0, f32::from(light[1]) / 255.0])
}

/// What `models.wgsl` multiplies a fragment's base map by, on the CPU (for
/// tests and reports), away from the live sun's maps. A vertex with a light
/// of its own (`shares`: its sky and sun shares, [`vertex_shares`]) under a
/// built light takes, in the page's units times two,
/// `(mix(ground, upper, 0.5 + 0.5 n.z) + bounce * max(0.5 - 0.5 n.z, 0)) *
/// sky + sun * max(n . l, 0) * sun share`, as Lighting Dynamic's cluster
/// stage lights the level (`shaders::psh::DYNAMIC_LIGHT_WGSL`). Any other
/// takes the frame's ambient plus its diffuse times the facing term.
pub fn lit(lighting: &Lighting, built: Option<&BuiltLight>, normal: [f32; 3], shares: Option<[f32; 2]>) -> [f32; 3] {
    let len = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
    let d = lighting.direction;
    let facing = if len > 1e-6 { ((normal[0] * d[0] + normal[1] * d[1] + normal[2] * d[2]) / len).max(0.0) } else { 0.0 };
    if let (Some(b), Some([sky, sun])) = (built, shares) {
        let z = if len > 1e-6 { normal[2] / len } else { 1.0 };
        let (up, down) = (0.5 + 0.5 * z, (0.5 - 0.5 * z).max(0.0));
        return std::array::from_fn(|k| {
            let ambient = b.ground[k] + (b.upper[k] - b.ground[k]) * up + b.bounce[k] * down;
            2.0 * (ambient * sky + b.sun[k] * facing * sun)
        });
    }
    lighting.ambient.map(|a| a + lighting.diffuse * facing)
}

/// The terrain edge constants `models.wgsl` declares under the same names.
pub const EDGE_NOISE: f32 = 0.45;
pub const EDGE_RELIEF: f32 = 0.2;
pub const EDGE_SLOPE: f32 = 0.25;
pub const EDGE_WIDTH: f32 = 0.1;

fn edge_hash([x, y, z]: [i32; 3], seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6b343)
        ^ (y as u32).wrapping_mul(0xd8163841)
        ^ (z as u32).wrapping_mul(0xcb1ab31f)
        ^ seed.wrapping_mul(0x9e3779b9);
    h = (h ^ (h >> 16)).wrapping_mul(0x7feb352d);
    h = (h ^ (h >> 15)).wrapping_mul(0x846ca68b);
    h ^= h >> 16;
    (h >> 8) as f32 / 16_777_215.0
}

/// `models.wgsl`'s `reveal_noise`: smooth value noise in -1..1.
pub fn edge_noise(p: [f32; 3], seed: u32) -> f32 {
    let i = p.map(|v| v.floor() as i32);
    let u: [f32; 3] = std::array::from_fn(|k| {
        let f = p[k] - p[k].floor();
        f * f * (3.0 - 2.0 * f)
    });
    let at = |dx, dy, dz| edge_hash([i[0] + dx, i[1] + dy, i[2] + dz], seed);
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let a = mix(at(0, 0, 0), at(1, 0, 0), u[0]);
    let b = mix(at(0, 1, 0), at(1, 1, 0), u[0]);
    let c = mix(at(0, 0, 1), at(1, 0, 1), u[0]);
    let d = mix(at(0, 1, 1), at(1, 1, 1), u[0]);
    mix(mix(a, b, u[1]), mix(c, d, u[1]), u[2]) * 2.0 - 1.0
}

/// `models.wgsl`'s irregular terrain edges (`ground_edges`), on the CPU for
/// tests: how much of each of four normalized paint weights a fragment at
/// `world` (x, y) shows, given each layer's texture brightness (`relief`)
/// and the normal's up component. Fully painted ground is unchanged.
pub fn ground_edges(w: [f32; 4], relief: [f32; 4], world: [f32; 2], up: f32) -> [f32; 4] {
    if w.iter().copied().fold(0.0, f32::max) >= 0.999 {
        return w;
    }
    let steep = 1.0 - up.clamp(0.0, 1.0);
    let bid: [f32; 4] = std::array::from_fn(|k| {
        if w[k] <= 0.0 {
            return -1000.0;
        }
        let layer = k as f32;
        let coarse = edge_noise([world[0] * 0.5, world[1] * 0.5, layer * 17.0], 0x51);
        let close = edge_noise([world[0] * 1.9, world[1] * 1.9, layer * 17.0 + 5.0], 0x52);
        let rock = if k == 1 || k == 2 { steep } else { 0.0 };
        w[k] + EDGE_NOISE * (0.65 * coarse + 0.35 * close) + EDGE_RELIEF * (relief[k] - 0.5)
            + EDGE_SLOPE * rock
    });
    let top = bid.iter().copied().fold(f32::MIN, f32::max);
    let share = bid.map(|b| (b - (top - EDGE_WIDTH)).max(0.0));
    let total: f32 = share.iter().sum();
    share.map(|s| s / total)
}

/// Where the shader's stand-ins for the live sun sit in `models.wgsl`: the
/// receiving pass's source has [`LIVE_WGSL`] there.
const LIVE_BEGIN: &str = "// live-sun-begin";
const LIVE_END: &str = "// live-sun-end";

/// The live sun for built ground, over `shaders::psh::sun_receive_wgsl`'s
/// block and maps (group 3): the tint and strength the cluster stage
/// scales its sun by (`xps_dl_sun_scale`), the maps' lit fraction at a
/// world point blended with the baked share at the moving map's edge, and the
/// stage's exposure (`xps_dl_expose`).
const LIVE_WGSL: &str = r#"
fn live_sun(w: f32, at: vec3<f32>, n: vec3<f32>, baked: f32) -> vec4<f32> {
    if (frame.sky_up.w < 0.5) {
        return vec4f(vec3f(1.0), baked);
    }
    let tint = vec3<f32>(1.0) + vec3<f32>(xps_sun.info[1].z, xps_sun.info[1].w, xps_sun.info[2].z);
    let colour = tint * (1.0 + xps_sun.info[2].w);
    if (xps_sun.off.w == 0.0 || w >= xps_sun.split.y) {
        return vec4f(colour, baked);
    }
    let r = xps_sun_receiver(n);
    let fixed_lit = xps_sun_map_lit(0, i32(xps_sun.split.z), at, r.xyz, r.w, 1.5, 0.0);
    let moving = xps_sun_map_sample(1, 2, at, r.xyz, r.w, 1.5, 0.0);
    // The map's depth anchor moves in steps. Fade within the guaranteed
    // camera-centred range, even when looking straight along the light.
    let eye = xps_sun_world(vec4f(0.0), 0.0);
    let along = abs(dot(at - eye, xps_sun.light.xyz));
    let depth = clamp((1.0 - along * length(xps_sun.cascade[4].xyz)) / XPS_SUN_EDGE_FADE, 0.0, 1.0);
    let fade = smoothstep(xps_sun.split.x, xps_sun.split.y, w);
    let cover = min(moving.y, depth) * (1.0 - fade);
    // Apply coverage once. Two fully shadowed samples stay dark at the seam.
    let seen = min(mix(fixed_lit, 1.0, fade), mix(baked, moving.x, cover));
    return vec4f(colour, seen);
}

fn live_expose(e: vec3<f32>) -> vec3<f32> {
    if (frame.sky_up.w < 0.5) {
        return e;
    }
    let x = e * (1.0 + xps_sun.info[0].z);
    let knee = xps_sun.info[0].w;
    let ceiling = 1.5;
    if (knee <= 0.0 || knee >= ceiling) {
        return x;
    }
    let room = ceiling - knee;
    let over = max(x - vec3<f32>(knee), vec3<f32>(0.0));
    return select(x, vec3<f32>(knee) + room * (vec3<f32>(1.0) - exp(-over / room)), x > vec3<f32>(knee));
}
"#;

/// `models.wgsl` for a pass that reads the live sun: the stand-ins between
/// the markers replaced by [`LIVE_WGSL`], and the sun's block, maps and
/// lookup appended (group 3). `None` when the markers are gone.
pub fn receive_source() -> Option<String> {
    let (head, rest) = SHADER.split_once(LIVE_BEGIN)?;
    let (_, tail) = rest.split_once(LIVE_END)?;
    Some(format!("{head}{LIVE_WGSL}{tail}\n{}", shaders::psh::sun_receive_wgsl()))
}

/// The pass that reads the live sun: its shader, the sun group's layout,
/// the group for the cascades as last made, and its pipelines.
struct Receive {
    shader: wgpu::ShaderModule,
    layout: wgpu::BindGroupLayout,
    group: Option<(u64, wgpu::BindGroup)>,
    pipelines: HashMap<(wgpu::TextureFormat, wgpu::TextureFormat, bool, bool), wgpu::RenderPipeline>,
}

fn render_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layouts: &[&wgpu::BindGroupLayout],
    color: wgpu::TextureFormat,
    depth: wgpu::TextureFormat,
    overdraw: bool,
    glazing: bool,
) -> wgpu::RenderPipeline {
    let groups: Vec<Option<&wgpu::BindGroupLayout>> = layouts.iter().map(|l| Some(*l)).collect();
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("native models"),
        bind_group_layouts: &groups,
        immediate_size: 0,
    });
    let attributes = wgpu::vertex_attr_array![
        0 => Float32x3, 1 => Float32x2, 2 => Float32x3, 3 => Uint8x4, 4 => Float32x4
    ];
    let light = wgpu::vertex_attr_array![5 => Unorm8x4];
    gfx::churn::create_render_pipeline(device, &wgpu::RenderPipelineDescriptor {
        label: Some("native models"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[
                Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<ModelVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attributes,
                }),
                // The vertex's own light (`GpuModels::set_vertex_light`).
                Some(wgpu::VertexBufferLayout {
                    array_stride: 4,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &light,
                }),
            ],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            // S: the models' winding is not checked yet; draw both.
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: depth,
            // Overdraw counts every write: no depth test, no depth write.
            depth_write_enabled: Some(!overdraw && !glazing),
            depth_compare: Some(if overdraw { wgpu::CompareFunction::Always } else { wgpu::CompareFunction::LessEqual }),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: color,
                blend: overdraw.then_some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: wgpu::BlendFactor::One,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent::REPLACE,
                }).or_else(|| glazing.then_some(wgpu::BlendState::ALPHA_BLENDING)),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

// Live groups have world-space part boxes. A closed panel contributes one
// optical layer. Composite separate panels from the farthest one forward.
fn live_layer(
    frame: &mut FrameObjects,
    boxes: &HashMap<u32, Vec<crate::instances::PartBox>>,
    pane: u16,
    glazing: bool,
    eye: [f32; 3],
) {
    frame.draws.retain(|d| (d.material == pane) == glazing);
    if glazing {
        let distance = |d: &crate::instances::FrameDraw| {
            let part = boxes.get(&d.model)?.iter().find(|p| p.first_index == d.first_index)?;
            Some((0..3).map(|k| (0.5 * (part.min[k] + part.max[k]) - eye[k]).powi(2)).sum::<f32>())
        };
        frame.draws.sort_by(|a, b| distance(b).unwrap_or_default().total_cmp(&distance(a).unwrap_or_default()));
    }
}

/// The frame uniform's offset row for `offset`.
fn frame_offset(offset: Option<crate::pass_state::DepthOffset>) -> [f32; 4] {
    offset.map_or([0.0; 4], |o| [o.units, o.slope, 0.0, 0.0])
}

/// Every model uploaded so far and the current view's objects.
pub struct GpuModels {
    models: Vec<GpuModel>,
    frame: wgpu::Buffer,
    nodes: wgpu::Buffer,
    instances: wgpu::Buffer,
    frame_group: wgpu::BindGroup,
    frame_layout: wgpu::BindGroupLayout,
    model_layout: wgpu::BindGroupLayout,
    material_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    // Patches share views by palette ID. The order of the four views in
    // the material binding is local to each patch.
    terrain_materials: HashMap<u16, (Image, wgpu::TextureView)>,
    white: wgpu::TextureView,
    shader: wgpu::ShaderModule,
    /// Per colour and depth format, overdraw mode and glazing pass.
    pipelines: HashMap<(wgpu::TextureFormat, wgpu::TextureFormat, bool, bool), wgpu::RenderPipeline>,
    pub(crate) glazing: bool,
    pub(crate) pane: Option<u16>,
    /// The debug mode this pass draws in, when not the view's
    /// ([`crate::debug_mode::current`]): a test's own.
    pub debug_mode: Option<crate::debug_mode::DebugMode>,
    /// The mode the last [`prepare`](Self::prepare) drew.
    drawing: crate::debug_mode::DebugMode,
    current: FrameObjects,
    pub lighting: Lighting,
    /// Repeats per world unit on live heightfields. Other models use
    /// only the authored UV channel.
    pub terrain_frequency: Option<f32>,
    /// The light a vertex with its own light draws with ([`BuiltLight`]);
    /// `None` lights every vertex by `lighting`.
    pub built: Option<BuiltLight>,
    pub(crate) formation: [[f32; 4]; 4],
    pub(crate) lamp: Option<Lamp>,
    pub(crate) fixtures: std::sync::Arc<[[f32; 3]]>,
    /// The pass that reads the live sun, made the first time a built light
    /// asks for it.
    receive: Option<Receive>,
    /// Whether the last [`prepare`](Self::prepare) set the frame to read
    /// the live sun.
    receiving: bool,
    /// A polygon offset every draw takes, in world units
    /// (`pass_state::DepthOffset`, as the structure's passes take theirs):
    /// units plus slope times the fragment's slope in view distance, added
    /// to the stored W depth. Negative draws nearer. `None` is none.
    pub depth_offset: Option<crate::pass_state::DepthOffset>,
    /// Per model, the boxes its draws are culled by (`set_part_boxes`).
    part_boxes: HashMap<u32, Vec<crate::instances::PartBox>>,
}

fn storage(device: &wgpu::Device, label: &str, size: u64) -> wgpu::Buffer {
    gfx::churn::create_buffer(device, &wgpu::BufferDescriptor {
        label: Some(label),
        size: size.max(64),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn storage_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn material_texture(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

// Keep holes in the palette until all pictures arrive. A missing picture
// borrows the first loaded one without caching that substitute under its ID.
fn terrain_views<T: Clone>(
    layers: &[u16],
    cache: &mut HashMap<u16, (Image, T)>,
    white: &T,
    base_map: &mut dyn FnMut(u16) -> Option<Image>,
    mut upload: impl FnMut(&Image) -> T,
) -> [T; 4] {
    let views: [Option<T>; 4] = std::array::from_fn(|i| {
        let id = *layers.get(i)?;
        let image = base_map(id)?;
        if let Some((cached, view)) = cache.get(&id)
            && std::ptr::eq(&**cached, &*image)
        {
            return Some(view.clone());
        }
        let view = upload(&image);
        cache.insert(id, (image, view.clone()));
        Some(view)
    });
    let fallback = views.iter().flatten().next().unwrap_or(white).clone();
    views.map(|v| v.unwrap_or_else(|| fallback.clone()))
}

impl GpuModels {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("native models frame"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                storage_entry(1),
                storage_entry(2),
            ],
        });
        let model_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("native models model"),
            entries: &[storage_entry(0)],
        });
        let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("native models material"),
            entries: &[
                material_texture(0),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                material_texture(2),
                material_texture(3),
                material_texture(4),
            ],
        });
        let frame = gfx::churn::create_buffer(device, &wgpu::BufferDescriptor {
            label: Some("native models frame"),
            size: std::mem::size_of::<FrameUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let nodes = storage(device, "native models nodes", 64 * 64 * 0x34);
        let instances = storage(device, "native models instances", 256 * 16);
        let frame_group = Self::frame_group(device, &frame_layout, &frame, &nodes, &instances);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("native models"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let white = crate::gpu::texture(device, queue, &Image::solid([255; 4]), "native model white");
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("native models"),
            source: wgpu::ShaderSource::Wgsl(crate::debug_mode::exact_edges(device, SHADER)),
        });
        Self {
            models: Vec::new(),
            frame,
            nodes,
            instances,
            frame_group,
            frame_layout,
            model_layout,
            material_layout,
            sampler,
            terrain_materials: HashMap::new(),
            white,
            shader,
            pipelines: HashMap::new(),
            debug_mode: None,
            drawing: crate::debug_mode::DebugMode::Lit,
            glazing: false,
            pane: None,
            current: FrameObjects::default(),
            lighting: Lighting::DEFAULT,
            terrain_frequency: None,
            built: None,
            formation: [[0.0; 4]; 4],
            lamp: None,
            fixtures: Default::default(),
            receive: None,
            receiving: false,
            depth_offset: None,
            part_boxes: HashMap::new(),
        }
    }

    fn frame_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        frame: &wgpu::Buffer,
        nodes: &wgpu::Buffer,
        instances: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
            label: Some("native models frame"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: nodes.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: instances.as_entire_binding(),
                },
            ],
        })
    }

    /// Uploads `model` once; `base_map` gives a model-local material's base
    /// map (`None` draws white). Returns its index for [`ObjectInput::model`].
    pub fn add_model(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        model: Model,
        base_map: &mut dyn FnMut(u16) -> Option<Image>,
    ) -> u32 {
        self.add_layered_model(device, queue, model, &[], &[], base_map)
    }

    pub(crate) fn add_layered_model(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        model: Model,
        layers: &[u16],
        details: &[(u16, Image)],
        base_map: &mut dyn FnMut(u16) -> Option<Image>,
    ) -> u32 {
        let uploaded = self.upload(device, queue, model, layers, details, base_map);
        self.models.push(uploaded);
        self.models.len() as u32 - 1
    }

    /// The boxes `index`'s draws are culled by, each frame in `prepare`,
    /// beside the object's sphere: for a model whose vertices are in world
    /// space under one identity node (`instances::part_boxes`).
    pub fn set_part_boxes(&mut self, index: u32, boxes: Vec<crate::instances::PartBox>) {
        self.part_boxes.insert(index, boxes);
    }

    /// Uploads `model` in place of model `index`, which keeps its index: a
    /// live edit's model decoded again from the edited map
    /// (docs/apps/studio/realtime-edits.md, "The native refresh"). The next
    /// [`GpuModels::prepare`] draws it; one prepared before draws the old
    /// model's tables against the new buffers, so prepare again. False,
    /// changing nothing, when there is no model `index`.
    pub fn replace_model(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        index: u32,
        model: Model,
        base_map: &mut dyn FnMut(u16) -> Option<Image>,
    ) -> bool {
        if index as usize >= self.models.len() {
            return false;
        }
        let uploaded = self.upload(device, queue, model, &[], &[], base_map);
        self.models[index as usize] = uploaded;
        true
    }

    fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mut model: Model,
        layers: &[u16],
        details: &[(u16, Image)],
        base_map: &mut dyn FnMut(u16) -> Option<Image>,
    ) -> GpuModel {
        let init = |label, contents: &[u8], usage| {
            gfx::churn::create_buffer_init(device, &wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        let mut verts = model.palette_vertices();
        model.vertices = Vec::new();
        if verts.is_empty() {
            verts.push(ModelVertex::default());
        }
        let mut idx = std::mem::take(&mut model.indices);
        if idx.is_empty() {
            idx.push(0);
        }
        let mut inv = model.inverse_binds.clone();
        if inv.is_empty() {
            inv.push(NodeMatrix::IDENTITY);
        }
        let vertices = init("native model vertices", bytemuck::cast_slice(&verts), wgpu::BufferUsages::VERTEX);
        let vertex_count = verts.len();
        let light = init("native model vertex light", &vec![0u8; 4 * vertex_count], wgpu::BufferUsages::VERTEX);
        let indices = init("native model indices", bytemuck::cast_slice(&idx), wgpu::BufferUsages::INDEX);
        let inverses = init("native model inverses", bytemuck::cast_slice(&inv), wgpu::BufferUsages::STORAGE);
        let group = gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
            label: Some("native model"),
            layout: &self.model_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: inverses.as_entire_binding(),
            }],
        });
        let mut materials = HashMap::new();
        if layers.is_empty() {
            for m in model.materials() {
                let view = base_map(m).map(|image| crate::gpu::texture(device, queue, &image, "native model base"));
                let view = view.as_ref().unwrap_or(&self.white);
                let detail = details.iter().find(|(id, _)| *id == m)
                    .map(|(_, image)| crate::gpu::texture(device, queue, image, "native surface detail"));
                materials.insert(m, self.material_group(device, [view, detail.as_ref().unwrap_or(&self.white), view, view]));
            }
        } else {
            let views = terrain_views(layers, &mut self.terrain_materials, &self.white, base_map, |image| {
                crate::gpu::texture(device, queue, image, "native terrain base")
            });
            let binding = self.material_group(device, views.each_ref());
            for m in model.materials() {
                materials.insert(m, binding.clone());
            }
        }
        GpuModel {
            model,
            vertices,
            indices,
            group,
            materials,
            light,
            vertex_count,
        }
    }

    /// Gives model `index` a light a vertex, in the model's vertex order
    /// ([`vertex_light`] makes one): under a built light ([`Self::built`])
    /// a vertex whose alpha is 255 draws its base map by the sky and the
    /// sun at its own shares ([`lit`]), in place of the frame's light.
    /// False, changing nothing, when there is no model `index` or `light`
    /// is not one a vertex.
    pub fn set_vertex_light(&mut self, device: &wgpu::Device, index: u32, light: &[[u8; 4]]) -> bool {
        let Some(m) = self.models.get_mut(index as usize) else { return false };
        if light.len() != m.vertex_count {
            return false;
        }
        m.light = gfx::churn::create_buffer_init(device, &wgpu::util::BufferInitDescriptor {
            label: Some("native model vertex light"),
            contents: bytemuck::cast_slice(light),
            usage: wgpu::BufferUsages::VERTEX,
        });
        true
    }

    fn material_group(&self, device: &wgpu::Device, views: [&wgpu::TextureView; 4]) -> wgpu::BindGroup {
        let texture = |binding, i: usize| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(views[i]),
        };
        gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
            label: Some("native model material"),
            layout: &self.material_layout,
            entries: &[
                texture(0, 0),
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                texture(2, 1),
                texture(3, 2),
                texture(4, 3),
            ],
        })
    }

    /// The model added as `model` (draw tables, inverse frames).
    pub fn model(&self, model: u32) -> Option<&Model> {
        self.models.get(model as usize).map(|m| &m.model)
    }

    pub fn model_count(&self) -> usize {
        self.models.len()
    }

    /// Drop only the tentative tail of an unsuccessful terrain upload.
    /// The previous models still own their bindings. Discard the lookup
    /// cache so a later upload cannot reuse a refused binding.
    pub(crate) fn discard_sections_after(&mut self, previous: usize) {
        self.models.truncate(previous);
        self.part_boxes.retain(|i, _| (*i as usize) < previous);
        self.terrain_materials.clear();
    }

    /// Compact only the generated world stream. A kept section moves its
    /// handles together, including its light buffer and material bindings.
    pub(crate) fn retain_sections(&mut self, remap: &[Option<u32>], layers: impl Iterator<Item = u16>) {
        debug_assert_eq!(remap.len(), self.models.len());
        let mut next = remap.iter();
        self.models.retain(|_| next.next().unwrap().is_some());
        self.part_boxes = self.part_boxes.drain().filter_map(|(i, b)| {
            Some((remap[i as usize]?, b))
        }).collect();
        let live: HashSet<_> = layers.collect();
        self.terrain_materials.retain(|id, _| live.contains(id));
    }

    /// The view: packs and culls `objects`, writes the uniform, the node
    /// matrices and the instance records (growing their buffers when
    /// needed). Returns what was packed (draws, culled, mismatched).
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        uploads: &mut gfx::ring::EncoderUploads<'_>,
        camera: &RenderCamera,
        depth: DepthRule,
        objects: &[ObjectInput<'_>],
    ) -> &FrameObjects {
        let view_proj = camera.view_projection();
        // An eye's objects are kept by the draw's cull cover, not the eye alone.
        let frustum = Frustum::from_view_projection(&crate::immersive::cull_camera_for(*camera).view_projection());
        let models = &self.models;
        self.current = pack(&|i: u32| models.get(i as usize).map(|m| &m.model), objects, Some(&frustum));
        if let Some(pane) = self.pane {
            live_layer(&mut self.current, &self.part_boxes, pane, self.glazing, camera.position);
        }
        if !self.part_boxes.is_empty() {
            let boxes = &self.part_boxes;
            crate::instances::cull_parts(&mut self.current, &|i| boxes.get(&i).map(Vec::as_slice), &frustum);
        }
        if crate::immersive::headset_draw() {
            crate::vr_cull::note_objects(objects.len(), self.current.culled as usize);
        }
        let l = self.lighting;
        self.drawing = self.debug_mode.unwrap_or_else(crate::debug_mode::current);
        self.receiving = self.built.is_some_and(|b| b.receive) && self.sun_group(device);
        let [sky_up, sky_down, bounce, sun] = FrameUniform::built_rows(self.built.as_ref(), self.receiving);
        let u = FrameUniform {
            view_proj,
            depth: [depth.full_scale, 1.0 / camera.far, f32::from(u8::from(depth.floor)), self.drawing.code()],
            ambient: [l.ambient[0], l.ambient[1], l.ambient[2], self.terrain_frequency.unwrap_or(0.0)],
            light: [l.direction[0], l.direction[1], l.direction[2], l.diffuse],
            offset: frame_offset(self.depth_offset),
            sky_up,
            sky_down,
            bounce,
            sun,
            formation: self.formation,
            lamp: self.lamp.map(|l| l.rows(camera)).unwrap_or_default(),
            fixtures: nearby(&self.fixtures, camera.position),
            eye: [camera.position[0], camera.position[1], camera.position[2], f32::from(self.glazing)],
        };
        uploads.write(&self.frame, 0, bytemuck::bytes_of(&u));
        let node_bytes: &[u8] = bytemuck::cast_slice(&self.current.nodes);
        let inst_bytes: &[u8] = bytemuck::cast_slice(&self.current.instances);
        let mut regroup = false;
        if node_bytes.len() as u64 > self.nodes.size() {
            self.nodes = storage(device, "native models nodes", (node_bytes.len() as u64).next_power_of_two());
            regroup = true;
        }
        if inst_bytes.len() as u64 > self.instances.size() {
            self.instances = storage(device, "native models instances", (inst_bytes.len() as u64).next_power_of_two());
            regroup = true;
        }
        if regroup {
            self.frame_group = Self::frame_group(device, &self.frame_layout, &self.frame, &self.nodes, &self.instances);
        }
        if !node_bytes.is_empty() {
            uploads.write(&self.nodes, 0, node_bytes);
        }
        if !inst_bytes.is_empty() {
            uploads.write(&self.instances, 0, inst_bytes);
        }
        &self.current
    }

    fn pipeline(&mut self, device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat) {
        let overdraw = self.drawing == crate::debug_mode::DebugMode::Overdraw;
        let glazing = self.glazing;
        if self.receiving
            && let Some(r) = self.receive.as_mut()
        {
            let layouts = [&self.frame_layout, &self.model_layout, &self.material_layout, &r.layout];
            let shader = &r.shader;
            r.pipelines.entry((color, depth, overdraw, glazing)).or_insert_with(|| render_pipeline(device, shader, &layouts, color, depth, overdraw, glazing));
            return;
        }
        let (shader, layouts) = (&self.shader, [&self.frame_layout, &self.model_layout, &self.material_layout]);
        self.pipelines.entry((color, depth, overdraw, glazing)).or_insert_with(|| {
            render_pipeline(device, shader, &layouts, color, depth, overdraw, glazing)
        });
    }

    /// Makes the receiving pass's shader and sun group where they are not
    /// made, or the cascades were made again since: whether there is a
    /// group to bind. False where the device has no sun resources
    /// (`sun_world::registered`) or the shader has lost its markers.
    fn sun_group(&mut self, device: &wgpu::Device) -> bool {
        if self.receive.is_none() {
            let Some(source) = receive_source() else { return false };
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("native models, live sun"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("native models sun"),
                entries: &crate::sun_world::SunShared::receive_layout_entries(),
            });
            self.receive = Some(Receive { shader, layout, group: None, pipelines: HashMap::new() });
        }
        let Some(r) = self.receive.as_mut() else { return false };
        let generation = crate::sun_world::cascade_generation();
        if r.group.as_ref().is_none_or(|(made, _)| *made != generation) {
            r.group = crate::sun_world::registered(device).map(|shared| {
                let group = gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
                    label: Some("native models sun"),
                    layout: &r.layout,
                    entries: &shared.receive_entries(),
                });
                (generation, group)
            });
        }
        r.group.is_some()
    }

    /// Records the pass for the last [`prepare`](Self::prepare): loads and
    /// keeps the target and depth, one indexed draw per (object, part).
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        color_format: wgpu::TextureFormat,
        depth: &wgpu::TextureView,
        depth_format: wgpu::TextureFormat,
        viewport: PassViewport,
    ) -> usize {
        if self.current.draws.is_empty() {
            return 0;
        }
        let keep = wgpu::Operations {
            load: wgpu::LoadOp::Load,
            store: wgpu::StoreOp::Store,
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("native models"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: keep,
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: depth_format.has_stencil_aspect().then_some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
            }),
            timestamp_writes: gfx::timing::pass_stamps("native models").render(),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        self.encode_in_pass(device, &mut pass, color_format, depth_format, viewport)
    }

    pub(crate) fn encode_in_pass(
        &mut self, device: &wgpu::Device, pass: &mut wgpu::RenderPass<'_>,
        color_format: wgpu::TextureFormat, depth_format: wgpu::TextureFormat, viewport: PassViewport,
    ) -> usize {
        if self.current.draws.is_empty() { return 0; }
        self.pipeline(device, color_format, depth_format);
        let key = (color_format, depth_format, self.drawing == crate::debug_mode::DebugMode::Overdraw, self.glazing);
        // The receiving pass and its sun group, where the frame reads the
        // live sun (`prepare`).
        let receive = self
            .receive
            .as_ref()
            .filter(|_| self.receiving)
            .and_then(|r| Some((r.pipelines.get(&key)?, &r.group.as_ref()?.1)));
        let pipeline = match receive {
            Some((pipeline, _)) => pipeline,
            None => &self.pipelines[&key],
        };
        pass.set_viewport(viewport.x, viewport.y, viewport.width, viewport.height, 0.0, 1.0);
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &self.frame_group, &[]);
        if let Some((_, group)) = receive {
            pass.set_bind_group(3, group, &[]);
        }
        let mut bound: Option<(u32, Option<u16>)> = None;
        let mut recorded = 0;
        for d in &self.current.draws {
            let Some(m) = self.models.get(d.model as usize) else { continue };
            let Some(group) = m.materials.get(&d.material) else { continue };
            if bound.map(|b| b.0) != Some(d.model) {
                pass.set_vertex_buffer(0, m.vertices.slice(..));
                pass.set_vertex_buffer(1, m.light.slice(..));
                pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.set_bind_group(1, &m.group, &[]);
                bound = Some((d.model, None));
            }
            if bound.and_then(|b| b.1) != Some(d.material) {
                pass.set_bind_group(2, group, &[]);
                bound = Some((d.model, Some(d.material)));
            }
            pass.draw_indexed(d.first_index..d.first_index + d.index_count, 0, d.instance..d.instance + 1);
            recorded += 1;
        }
        recorded
    }
}

/// The record layout the shader reads (checked against `models.wgsl`).
pub const INSTANCE_RECORD_SIZE: usize = std::mem::size_of::<InstanceRecord>();

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terrain_edges_match_the_shader_constants_and_keep_painted_ground() {
        for (name, value) in [("EDGE_NOISE", EDGE_NOISE), ("EDGE_RELIEF", EDGE_RELIEF),
            ("EDGE_SLOPE", EDGE_SLOPE), ("EDGE_WIDTH", EDGE_WIDTH)] {
            assert!(SHADER.contains(&format!("const {name}: f32 = {value};")), "{name}");
        }
        assert!(SHADER.contains("let w = ground_edges(painted / total, relief, v.world.xy, n.z);"));
        for full in [[1., 0., 0., 0.], [0., 0., 0., 1.]] {
            assert_eq!(ground_edges(full, [0.5; 4], [3.7, -9.1], 1.0), full);
        }
        // An absent layer never appears, and the shares stay a partition.
        for i in 0..400 {
            let world = [i as f32 * 0.37, i as f32 * -0.23];
            let w = ground_edges([0.6, 0.4, 0., 0.], [0.4, 0.6, 0.5, 0.5], world, 0.8);
            assert!(w[2] == 0. && w[3] == 0. && w.iter().all(|&s| s >= 0.));
            assert!((w.iter().sum::<f32>() - 1.).abs() < 1e-5);
        }
    }

    // A grass-to-rock ramp across one half-unit cell, as `terrain_draw`'s
    // vertex paint draws it. Linear blending puts the midpoint on the same
    // line in every row (stair steps along the grid) and spends the whole
    // cell half-mixed. The shader's edge must wander and stay crisp.
    #[test]
    fn terrain_edges_wander_off_the_grid_and_stay_crisp() {
        let mut crossings = Vec::new();
        let (mut mixed, mut samples) = (0, 0);
        for row in 0..400 {
            let y = row as f32 * 0.25;
            let mut crossing = None;
            for step in 0..=50 {
                let t = step as f32 / 50.;
                let x = 10. + 0.5 * t;
                let share = ground_edges([1. - t, t, 0., 0.], [0.5; 4], [x, y], 1.0)[1];
                samples += 1;
                mixed += usize::from((0.1..0.9).contains(&share));
                if crossing.is_none() && share >= 0.5 {
                    crossing = Some(x);
                }
            }
            crossings.push(crossing.unwrap());
        }
        let mean = crossings.iter().sum::<f32>() / crossings.len() as f32;
        let spread = (crossings.iter().map(|x| (x - mean).powi(2)).sum::<f32>()
            / crossings.len() as f32).sqrt();
        assert!(spread > 0.04, "edge spread {spread} wu");
        assert!(mixed * 3 < samples, "{mixed} of {samples} half-mixed");
        // Rows one cell apart differ, so the edge does not repeat on the grid.
        let repeats = crossings.windows(3).filter(|w| (w[0] - w[2]).abs() < 0.01).count();
        assert!(repeats * 4 < crossings.len(), "{repeats} rows repeat the row a cell before");
    }

    #[test]
    fn terrain_edges_are_continuous_and_favour_rock_on_slopes() {
        // Value noise across its lattice: no seam where a patch or a
        // noise cell begins.
        for k in -4..4 {
            let at = k as f32 * 2.;
            let a = ground_edges([0.5, 0.5, 0., 0.], [0.5; 4], [at - 1e-3, 7.3], 1.0);
            let b = ground_edges([0.5, 0.5, 0., 0.], [0.5; 4], [at + 1e-3, 7.3], 1.0);
            assert!((a[1] - b[1]).abs() < 0.05, "{a:?} {b:?}");
        }
        let rock = |up| (0..500).map(|i| {
            ground_edges([0.5, 0.5, 0., 0.], [0.5; 4], [i as f32 * 0.61, 3.], up)[1]
        }).sum::<f32>() / 500.;
        assert!(rock(0.4) > rock(1.0) + 0.2, "{} vs {}", rock(0.4), rock(1.0));
    }

    #[test]
    fn terrain_views_keep_patch_order_through_missing_and_late_images() {
        let mut cache = HashMap::new();
        let mut pictures = HashMap::from([(9, Image::solid([90; 4])), (2, Image::solid([20; 4]))]);
        let mut uploads = Vec::new();
        let mut resolve = |layers: &[u16], pictures: &HashMap<u16, Image>| {
            terrain_views(layers, &mut cache, &255, &mut |id| pictures.get(&id).cloned(), |image| {
                uploads.push(image.rgba[0]);
                image.rgba[0]
            })
        };
        assert_eq!(resolve(&[7], &pictures), [255; 4]);
        assert_eq!(resolve(&[7, 9, 3, 2], &pictures), [90, 90, 90, 20]);
        assert_eq!(resolve(&[2, 9], &pictures), [20, 90, 20, 20]);
        pictures.insert(7, Image::solid([70; 4]));
        pictures.insert(3, Image::solid([30; 4]));
        assert_eq!(resolve(&[7, 9, 3, 2], &pictures), [70, 90, 30, 20]);
        // A vacated palette ID can be reused for a different bitmap.
        pictures.insert(9, Image::solid([91; 4]));
        assert_eq!(resolve(&[9, 7, 3, 2], &pictures), [91, 70, 30, 20]);
        assert_eq!(uploads, [90, 20, 70, 30, 91]);
    }

    #[test]
    fn terrain_layers_validate_with_baked_and_live_sun() {
        let live = receive_source().unwrap();
        for source in [SHADER, live.as_str()] {
            let (module, _) = shaders::validate(source).expect("layered terrain");
            let mut material: Vec<_> = module.global_variables.iter().filter_map(|(_, var)| {
                let slot = var.binding.as_ref()?;
                (slot.group == 2).then_some((slot.binding, var.name.as_deref()?))
            }).collect();
            material.sort_unstable();
            assert_eq!(material, [
                (0, "base_map"), (1, "linear"), (2, "layer_1"), (3, "layer_2"), (4, "layer_3"),
            ]);
        }
    }

    #[test]
    fn glazing_is_exclusive_and_composites_from_the_far_side() {
        use crate::instances::{FrameDraw, PartBox};
        let mut frame = FrameObjects::default();
        let mut boxes = HashMap::new();
        for (first_index, material) in [(0, 7), (6, 3), (12, 7)] {
            frame.draws.push(FrameDraw { model: 0, material, first_index, index_count: 6, instance: 0 });
            let centre = [first_index as f32, 0., 0.];
            boxes.entry(0).or_insert_with(Vec::new).push(PartBox { first_index, min: centre, max: centre });
        }
        let layer = |glass, x| {
            let mut view = frame.clone();
            live_layer(&mut view, &boxes, 7, glass, [x, 0., 0.]);
            view.draws.iter().map(|d| d.first_index).collect::<Vec<_>>()
        };
        assert_eq!(layer(false, -1.), [6]);
        assert_eq!(layer(true, -1.), [12, 0]);
        assert_eq!(layer(true, 13.), [0, 12]);
        shaders::validate(SHADER).expect("live glazing");
    }
    use crate::pass_state::DepthOffset;

    #[test]
    fn only_a_nearby_eye_carries_the_beam_and_a_vehicle_keeps_its_marker() {
        let mut camera = RenderCamera {
            position: [1.0, 0.0, 0.6], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0],
            fov: 1.0, projection_xy: None, viewport: [0, 0, 480, 640], near: 0.1, far: 100.0,
        };
        let lamp = Lamp {
            origin: [1.0, 0.0, 0.0], axis: None, colour: [0.5; 3],
            half_angle: 0.4, falloff: 2.0, cutoff: 6.0,
        };
        assert_eq!(lamp.rows(&camera)[0], [1.0, 0.0, 0.6, 6.0]);
        camera.position[0] = -4.0;
        assert_eq!(lamp.rows(&camera), [[0.0; 4]; 3]);
        let mounted = Lamp { axis: Some([0.0, 1.0, 0.0]), ..lamp }.rows(&camera);
        assert_eq!(mounted[0], [1.0, 0.0, 0.0, 6.0]);
        assert_eq!(&mounted[1][..3], &[0.0, 1.0, 0.0]);
    }

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5)
    }

    #[test]
    fn a_vertex_with_no_light_of_its_own_is_lit_by_the_frames_light() {
        let l = Lighting { ambient: [0.2, 0.3, 0.4], direction: [0.0, 0.6, 0.8], diffuse: 0.5 };
        let built = BuiltLight { upper: [0.4; 3], ground: [0.1; 3], bounce: [0.0; 3], sun: [0.5; 3], receive: false };
        assert!(near(lit(&l, None, [0.0, 0.0, 1.0], None), [0.6, 0.7, 0.8]));
        assert!(near(lit(&l, None, [0.0, 0.0, -2.0], None), [0.2, 0.3, 0.4]), "facing away: the ambient");
        assert!(near(lit(&l, None, [0.0; 3], None), [0.2, 0.3, 0.4]), "no normal: the ambient");
        assert!(near(lit(&l, Some(&built), [0.0, 0.0, 1.0], None), [0.6, 0.7, 0.8]), "a built light lights only its own vertices");
        assert!(near(lit(&l, None, [0.0, 0.0, 1.0], Some([1.0, 1.0])), [0.6, 0.7, 0.8]), "shares with no built light");
        let flat = Lighting { ambient: [1.0; 3], direction: Lighting::DEFAULT.direction, diffuse: 0.0 };
        assert!(near(lit(&flat, None, [1.0, 0.0, 0.0], None), [1.0; 3]), "draft is flat");
    }

    #[test]
    fn built_ground_takes_the_sky_by_its_normal_and_the_sun_by_its_facing_and_shares() {
        let l = Lighting { ambient: [0.0; 3], direction: [0.6, 0.0, 0.8], diffuse: 0.0 };
        let b = BuiltLight { upper: [0.2, 0.2, 0.3], ground: [0.1; 3], bounce: [0.04, 0.02, 0.0], sun: [0.5, 0.4, 0.3], receive: false };
        // Level ground, open: the upper sky plus the sun at its height, times two.
        let open = lit(&l, Some(&b), [0.0, 0.0, 1.0], Some([1.0, 1.0]));
        assert!(near(open, [2.0 * (0.2 + 0.5 * 0.8), 2.0 * (0.2 + 0.4 * 0.8), 2.0 * (0.3 + 0.3 * 0.8)]), "{open:?}");
        // In shadow the sun goes and the sky stays; under cover the sky goes too.
        assert!(near(lit(&l, Some(&b), [0.0, 0.0, 1.0], Some([1.0, 0.0])), [0.4, 0.4, 0.6]));
        assert!(near(lit(&l, Some(&b), [0.0, 0.0, 1.0], Some([0.5, 0.0])), [0.2, 0.2, 0.3]));
        // A slope facing the sun is brighter than one facing away.
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let towards = lit(&l, Some(&b), [s, 0.0, s], Some([1.0, 1.0]));
        let away = lit(&l, Some(&b), [-s, 0.0, s], Some([1.0, 1.0]));
        assert!(towards[0] > open[0] && away[0] < open[0], "{towards:?} {away:?}");
        // A face turned down takes the lower sky and the bounce.
        assert!(near(lit(&l, Some(&b), [0.0, 0.0, -1.0], Some([1.0, 1.0])), [0.28, 0.24, 0.2]));
    }

    #[test]
    fn a_vertex_light_holds_its_sky_and_sun_shares_with_alpha_one() {
        assert_eq!(vertex_light(0.0, 1.0), [0, 255, 0, 255]);
        assert_eq!(vertex_light(2.0, -1.0), [255, 0, 0, 255], "held to 0 to 1");
        assert_eq!(vertex_shares(vertex_light(1.0, 0.0)), Some([1.0, 0.0]));
        assert_eq!(vertex_shares([0; 4]), None, "a model with no stream of its own");
    }

    #[test]
    fn the_receiving_source_swaps_the_stand_ins_for_the_live_sun() {
        let source = receive_source().expect("models.wgsl keeps its markers");
        assert!(SHADER.contains("fn live_sun(") && SHADER.contains("fn live_expose("));
        assert_eq!(source.matches("fn live_sun(").count(), 1);
        assert_eq!(source.matches("fn live_expose(").count(), 1);
        assert!(source.contains("xps_sun_map_sample(1, 2, at, r.xyz, r.w, 1.5, 0.0)"));
        assert!(source.contains("mix(baked, moving.x, cover)"));
        shaders::validate(&source).expect("built ground with live sun");
        assert!(source.contains(&format!("@group({}) @binding(0)", shaders::psh::SUN_RECEIVE_GROUP)));
    }

    #[test]
    fn a_built_light_fills_the_frame_rows_and_none_leaves_them_zero() {
        assert_eq!(FrameUniform::built_rows(None, true), [[0.0; 4]; 4]);
        let b = BuiltLight { upper: [0.1, 0.2, 0.3], ground: [0.4; 3], bounce: [0.5; 3], sun: [0.6, 0.7, 0.8], receive: true };
        let rows = FrameUniform::built_rows(Some(&b), true);
        assert_eq!(rows[0], [0.1, 0.2, 0.3, 1.0]);
        assert_eq!(rows[3], [0.6, 0.7, 0.8, 1.0]);
        assert_eq!(FrameUniform::built_rows(Some(&b), false)[0][3], 0.0, "no sun group: the pass reads no live sun");
    }

    #[test]
    fn a_depth_offset_is_the_frame_uniforms_offset_row_and_none_is_zero() {
        assert_eq!(frame_offset(None), [0.0; 4]);
        assert_eq!(frame_offset(Some(DepthOffset { units: -0.01, slope: -1.0 })), [-0.01, -1.0, 0.0, 0.0]);
        // The uniform stays a whole number of vec4 rows.
        assert_eq!(std::mem::size_of::<FrameUniform>() % 16, 0);
    }
}
