//! The transparent surfaces' depth (docs/engine/native-render/objects/native-particles.md,
//! "Surfaces in front"): the nearest depth of the structure's transparent
//! parts that draw before the effects (glass, of every game), on a depth
//! target of its own, which the soft particle draw reads beside the
//! scene's. Glass writes no depth, so the scene's depth under a glass floor
//! is what lies beneath it; a particle on the camera's side of the glass is
//! hidden by the glass through this target as by a wall.
//!
//! The view's list maker names the parts (`Stage::surfaces` on the view's
//! `frame_graph::EffectsPlace`); the particle stage draws them here, one
//! depth-only pass, before its own passes.

use std::ops::Range;
use std::sync::{Arc, Mutex};

use crate::particle_system::View;
use crate::world::WorldVertex;

/// The target's format: the W-buffer value the scene stores, as a float.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// The surfaces' geometry: the world's vertex buffer (world-space
/// [`WorldVertex`]es, the position first), its index buffer, and each
/// surface part's range of indices.
#[derive(Clone, Debug)]
pub struct Surfaces {
    pub vertices: wgpu::Buffer,
    pub indices: wgpu::Buffer,
    pub ranges: Vec<Range<u32>>,
}

/// Where a view's surfaces come from, resolved when the particle stage
/// records (the world is locked then, not at the plan).
pub trait SurfaceSource: Send + Sync {
    /// The surfaces to draw, `None` when there are none.
    fn surfaces(&self) -> Option<Surfaces>;

    /// Each surface triangle in world space, for the CPU's answer of which
    /// particles are behind a surface ([`behind_surface`],
    /// `render.particles`).
    fn triangles(&self, each: &mut dyn FnMut([[f32; 3]; 3]));

    /// How many surface parts the view names.
    fn parts(&self) -> usize;
}

/// Whether a pass with `blend` only adds light: a destination factor of
/// one under an add (an additive glow card, a light shaft). Such a part is
/// no surface: it hides nothing behind it.
pub fn adds_light(blend: Option<wgpu::BlendState>) -> bool {
    blend.is_some_and(|b| b.color.operation == wgpu::BlendOperation::Add && b.color.dst_factor == wgpu::BlendFactor::One)
}

/// Whether the segment from `eye` to `centre` crosses `triangle` strictly
/// between them: the centre is behind that surface as seen from the eye
/// (Möller and Trumbore's test, either winding).
pub fn crosses(eye: [f32; 3], centre: [f32; 3], triangle: [[f32; 3]; 3]) -> bool {
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let [a, b, c] = triangle;
    let dir = sub(centre, eye);
    let (e1, e2) = (sub(b, a), sub(c, a));
    let p = cross(dir, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-12 {
        return false;
    }
    let inv = 1.0 / det;
    let s = sub(eye, a);
    let u = dot(s, p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return false;
    }
    let q = cross(s, e1);
    let v = dot(dir, q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return false;
    }
    let t = dot(e2, q) * inv;
    t > 1e-4 && t < 1.0 - 1e-4
}

/// Whether a surface of `source` lies between `eye` and the point `at`
/// (a system's origin, or a particle's centre) moved
/// [`depth::SURFACE_BIAS`](crate::particle_system::depth::SURFACE_BIAS)
/// towards the eye: the CPU's form of the draw's side test
/// (`particle_draw.wgsl` `surface_side`), which reads the surfaces' depth
/// at that point's pixel. A point on the glass is in front.
pub fn behind_surface(source: &dyn SurfaceSource, eye: [f32; 3], at: [f32; 3]) -> bool {
    let to_eye = [eye[0] - at[0], eye[1] - at[1], eye[2] - at[2]];
    let reach = (to_eye[0] * to_eye[0] + to_eye[1] * to_eye[1] + to_eye[2] * to_eye[2]).sqrt();
    let k = crate::particle_system::depth::SURFACE_BIAS.min(reach) / reach.max(1e-6);
    let tested = [at[0] + to_eye[0] * k, at[1] + to_eye[1] * k, at[2] + to_eye[2] * k];
    let mut behind = false;
    source.triangles(&mut |t| behind |= !behind && crosses(eye, tested, t));
    behind
}

/// The last surfaces each view's particle stage drew with, for
/// `render.particles`.
static PUBLISHED: Mutex<Vec<(u8, Arc<dyn SurfaceSource>)>> = Mutex::new(Vec::new());

/// Records `source` as `view`'s surfaces (none: the view drew none).
pub fn publish(view: u8, source: Option<&Arc<dyn SurfaceSource>>) {
    let mut all = PUBLISHED.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(v, _)| *v != view);
    if let Some(s) = source {
        all.push((view, Arc::clone(s)));
    }
}

/// `view`'s surfaces as its particle stage last drew them.
pub fn published(view: u8) -> Option<Arc<dyn SurfaceSource>> {
    let all = PUBLISHED.lock().unwrap_or_else(|e| e.into_inner());
    all.iter().find(|(v, _)| *v == view).map(|(_, s)| Arc::clone(s))
}

/// A device's pipeline, view uniforms and targets.
struct Held {
    device: wgpu::Device,
    pipeline: wgpu::RenderPipeline,
    /// One view uniform and its bind group per game view, so two views'
    /// passes in one submission never share the bytes they read.
    uniforms: Vec<(u8, wgpu::Buffer, wgpu::BindGroup)>,
    /// By size, with the last call that used each.
    targets: Vec<((u32, u32), wgpu::TextureView, u64)>,
    calls: u64,
}

static HELD: Mutex<Vec<Arc<Mutex<Held>>>> = Mutex::new(Vec::new());

/// Calls a target may go unused before it is freed.
const IDLE: u64 = 240;

const SHADER: &str = r#"
struct View {
    clip_from_world: mat4x4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
    w_row: vec4<f32>,
    depth: vec4<f32>,
    eye: vec4<f32>,
    viewport: vec4<f32>,
    origin: vec4<f32>,
}

@group(0) @binding(0) var<uniform> view: View;

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) w: f32,
}

@vertex
fn vs(@location(0) position: vec3<f32>) -> Out {
    var out: Out;
    out.clip = view.clip_from_world * vec4<f32>(position, 1.0);
    out.w = dot(view.w_row, vec4<f32>(position, 1.0));
    return out;
}

// particle_draw.wgsl `w_depth`: the W-buffer value the scene stores.
@fragment
fn fs(in: Out) -> @builtin(frag_depth) f32 {
    let flags = u32(view.depth.w);
    var w = in.w;
    if (w < view.depth.y || w > view.depth.z) {
        if ((flags & 2u) == 0u) {
            discard;
        }
        w = clamp(w, view.depth.y, view.depth.z);
    }
    if ((flags & 1u) != 0u) {
        w = floor(w);
    }
    return clamp(w / view.depth.x, 0.0, 1.0);
}
"#;

fn held_for(device: &wgpu::Device) -> Arc<Mutex<Held>> {
    let mut all = HELD.lock().unwrap_or_else(|e| e.into_inner());
    for slot in all.iter() {
        if slot.lock().unwrap_or_else(|e| e.into_inner()).device == *device {
            return Arc::clone(slot);
        }
    }
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("surface depth"),
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let attributes = [wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 }];
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("surface depth"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<WorldVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &attributes,
            })],
        },
        // Glass is seen from both sides.
        primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[],
        }),
        multiview_mask: None,
        cache: None,
    });
    let made = Arc::new(Mutex::new(Held { device: device.clone(), pipeline, uniforms: Vec::new(), targets: Vec::new(), calls: 0 }));
    all.push(Arc::clone(&made));
    made
}

/// One view's surfaces' pass, made when the particle stage records and
/// run in its commands ahead of the particles.
pub struct SurfacePass {
    /// The target the pass writes, which the soft draws bind at 18.
    pub target: wgpu::TextureView,
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    surfaces: Surfaces,
}

impl SurfacePass {
    /// The pass for `surfaces` of game view `view` on a target of `size`,
    /// kept per size on `device` (one target serves every view and eye:
    /// each view's pass clears it, and its particles read it, in encoder
    /// order) with a view uniform per game view.
    pub fn new(device: &wgpu::Device, view: u8, size: (u32, u32), surfaces: Surfaces) -> Self {
        let slot = held_for(device);
        let mut held = slot.lock().unwrap_or_else(|e| e.into_inner());
        held.calls += 1;
        let now = held.calls;
        held.targets.retain(|(s, _, used)| *s == size || now - *used < IDLE);
        let found = held.targets.iter().position(|(s, _, _)| *s == size);
        let target = match found {
            Some(i) => {
                held.targets[i].2 = now;
                held.targets[i].1.clone()
            }
            None => {
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("surface depth"),
                    size: wgpu::Extent3d { width: size.0.max(1), height: size.1.max(1), depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
                held.targets.push((size, view.clone(), now));
                view
            }
        };
        let (uniform, group) = match held.uniforms.iter().position(|(v, _, _)| *v == view) {
            Some(i) => (held.uniforms[i].1.clone(), held.uniforms[i].2.clone()),
            None => {
                let uniform = gfx::churn::create_buffer(device, &wgpu::BufferDescriptor {
                    label: Some("surface depth view"),
                    size: std::mem::size_of::<View>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("surface depth"),
                    layout: &held.pipeline.get_bind_group_layout(0),
                    entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
                });
                held.uniforms.push((view, uniform.clone(), group.clone()));
                (uniform, group)
            }
        };
        Self { target, pipeline: held.pipeline.clone(), uniform, group, surfaces }
    }

    /// The uniform the pass reads its view from, which the caller fills
    /// in encoder order before [`SurfacePass::record`].
    pub fn uniform(&self) -> &wgpu::Buffer {
        &self.uniform
    }

    /// The pass: the target cleared to the far plane, then every surface
    /// part's triangles, nearest kept, inside `viewport` (x, y, width,
    /// height in texels).
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, viewport: [f32; 4]) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("surface depth"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.target,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: gfx::timing::pass_stamps("surface depth").render(),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let [x, y, w, h] = viewport;
        pass.set_viewport(x, y, w, h, 0.0, 1.0);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.set_vertex_buffer(0, self.surfaces.vertices.slice(..));
        pass.set_index_buffer(self.surfaces.indices.slice(..), wgpu::IndexFormat::Uint32);
        for r in &self.surfaces.ranges {
            pass.draw_indexed(r.clone(), 0, 0..1);
        }
    }

    /// The parts' draws in the pass.
    pub fn draws(&self) -> usize {
        self.surfaces.ranges.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit square in the plane z = 0, as two triangles.
    fn floor() -> [[[f32; 3]; 3]; 2] {
        [[[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 1.0, 0.0]], [[-1.0, -1.0, 0.0], [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0]]]
    }

    struct Floor;
    impl SurfaceSource for Floor {
        fn surfaces(&self) -> Option<Surfaces> {
            None
        }
        fn triangles(&self, each: &mut dyn FnMut([[f32; 3]; 3])) {
            floor().into_iter().for_each(each);
        }
        fn parts(&self) -> usize {
            1
        }
    }

    /// From above a glass floor, a particle above it is on the camera's
    /// side and one below it is behind; from below, the other way round.
    /// A segment that ends on the glass, or misses it, crosses nothing.
    #[test]
    fn the_side_of_a_glass_floor_is_the_eyes_segment_crossing_it() {
        let above = [0.0, 0.0, 2.0];
        assert!(!behind_surface(&Floor, above, [0.2, 0.1, 0.5]), "above the glass, with the eye");
        assert!(behind_surface(&Floor, above, [0.2, 0.1, -0.5]), "under the glass");
        let below = [0.0, 0.0, -2.0];
        assert!(behind_surface(&Floor, below, [0.2, 0.1, 0.5]));
        assert!(!behind_surface(&Floor, below, [0.2, 0.1, -0.5]));
        assert!(!behind_surface(&Floor, above, [0.0, 0.0, 0.0]), "on the glass itself");
        assert!(!behind_surface(&Floor, above, [0.0, 0.0, -0.04]), "within the bias under it: in front");
        assert!(behind_surface(&Floor, above, [0.0, 0.0, -0.06]), "past the bias");
        assert!(!behind_surface(&Floor, above, [5.0, 0.0, -0.5]), "past the panel's edge");
        let [a, _] = floor();
        let flipped = [a[0], a[2], a[1]];
        assert!(crosses(above, [0.5, -0.5, -1.0], flipped), "either winding");
    }

    /// Additive passes hide nothing; a blend over the destination, a
    /// multiply and no blend at all are surfaces.
    #[test]
    fn a_part_that_only_adds_light_is_no_surface() {
        use wgpu::{BlendComponent as C, BlendFactor as F, BlendOperation as O, BlendState as B};
        let state = |src, dst| Some(B { color: C { src_factor: src, dst_factor: dst, operation: O::Add }, alpha: C::REPLACE });
        assert!(adds_light(state(F::One, F::One)));
        assert!(adds_light(state(F::SrcAlpha, F::One)));
        assert!(!adds_light(state(F::SrcAlpha, F::OneMinusSrcAlpha)));
        assert!(!adds_light(state(F::Dst, F::Zero)), "a multiply darkens what is behind");
        assert!(!adds_light(None));
    }
}
