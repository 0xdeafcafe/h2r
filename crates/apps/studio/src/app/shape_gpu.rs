//! The picture of a tag's numbers as shapes over its model
//! (docs/apps/studio/field-shapes.md, "The picture"): lit triangles that the
//! model's own depth hides, on nothing, to lay over the model's picture.
//!
//! ```text
//!  the posed model, the floor ─> how far the nearest is ─┐
//!  the shapes, solids then films, four samples ──────────┴─> over nothing
//!                                                             ─> laid flat
//! ```
//!
//! The model's distance is drawn here from the same posed triangles and the
//! same camera as its picture, so it is the same under the game's renderer
//! and the plain one. A picture is drawn again only when the model, the
//! shapes, the camera or the size is another; the buffers stay.

use dear_imgui_rs::TextureId;
use dear_imgui_wgpu::ExternalTextureId;
use field_shapes::{Drawing, Vertex};
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::preview::{Matrix, Piece};

use super::model_view::Posed;
use crate::viewport::Gpu;

const SAMPLES: u32 = 4;
const COLOUR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const FAR_AWAY: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// How far the floor goes, in units of the shapes.
const FLOOR: f32 = 400.0;

const WGSL: &str = r"
struct U {
    // xyz and the near plane; the ways of the picture, each as long as it
    // takes to cover half of it; ahead, and the far plane
    eye: vec4<f32>, right: vec4<f32>, up: vec4<f32>, ahead: vec4<f32>,
    // the shapes' unit, what counts as the same place, pixels to a stripe
    size: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: U;
@group(1) @binding(0) var held: texture_2d<f32>;

fn seen(p: vec3<f32>) -> vec4<f32> {
    let d = p - u.eye.xyz;
    let w = dot(d, u.ahead.xyz);
    let near = u.eye.w;
    let far = u.ahead.w;
    return vec4<f32>(dot(d, u.right.xyz), dot(d, u.up.xyz), (w - near) * far / (far - near), w);
}

struct Far { @builtin(position) at: vec4<f32>, @location(0) p: vec3<f32> };

@vertex fn vs_model(@location(0) p: vec3<f32>) -> Far {
    return Far(seen(p), p);
}

@fragment fn fs_model(v: Far) -> @location(0) vec4<f32> {
    return vec4<f32>(dot(v.p - u.eye.xyz, u.ahead.xyz), 0.0, 0.0, 1.0);
}

struct Lit {
    @builtin(position) at: vec4<f32>,
    @location(0) p: vec3<f32>, @location(1) n: vec3<f32>,
    @location(2) ink: vec4<f32>, @location(3) soft: vec4<f32>,
};

@vertex fn vs_shape(@location(0) p: vec3<f32>, @location(1) n: vec3<f32>, @location(2) ink: vec4<f32>, @location(3) soft: vec4<f32>) -> Lit {
    return Lit(seen(p), p, n, ink, soft);
}

// How far behind it the model is: less than nothing where the model hides it.
fn behind(v: Lit) -> f32 {
    return textureLoad(held, vec2<i32>(v.at.xy), 0).x - dot(v.p - u.eye.xyz, u.ahead.xyz);
}

// The colours are display values, as the picture under them is.
@fragment fn fs_solid(v: Lit) -> @location(0) vec4<f32> {
    var cover = 1.0;
    if (behind(v) < -u.size.y) {
        cover = v.soft.x;
    }
    if (cover <= 0.0) {
        discard;
    }
    let to_eye = normalize(u.eye.xyz - v.p);
    var n = normalize(v.n);
    if (dot(n, to_eye) < 0.0) {
        n = -n;
    }
    // From over the eye's shoulder, so a round thing is round from anywhere.
    let key = normalize(to_eye * 0.55 + normalize(u.up.xyz) * 0.75 - normalize(u.right.xyz) * 0.45);
    let sky = 0.5 + 0.5 * n.z;
    let light = 0.30 + 0.25 * sky + 0.60 * max(dot(n, key), 0.0);
    let shine = pow(max(dot(n, normalize(key + to_eye)), 0.0), 40.0) * 0.45;
    let c = mix(v.ink.rgb * light, v.ink.rgb, v.soft.y) + vec3<f32>(shine);
    return vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)) * cover, cover);
}

@fragment fn fs_film(v: Lit) -> @location(0) vec4<f32> {
    let gap = behind(v);
    let n = normalize(v.n);
    let edge = pow(1.0 - min(abs(dot(n, normalize(u.eye.xyz - v.p))), 1.0), 2.2);
    let here = v.soft.y;
    if (gap < -u.size.y) {
        // Striped, so what is behind is not taken for what is in front.
        let stripe = step(0.62, fract((v.at.x + v.at.y) / u.size.z));
        let cover = clamp((v.ink.a * 0.30 + edge * 0.12) * (0.25 + 0.75 * stripe) * here, 0.0, 1.0);
        return vec4<f32>(v.ink.rgb * cover, cover);
    }
    // Bright where it goes into something.
    let cut = (1.0 - smoothstep(0.0, 0.055 * u.size.x, max(gap, 0.0))) * (1.0 - v.soft.w);
    let body = v.ink.a * (0.75 + 0.5 * v.soft.x) + edge * v.soft.z;
    let lit = v.ink.rgb * (0.55 + 0.45 * (n.z * 0.5 + 0.5));
    let c = mix(lit, vec3<f32>(0.86, 0.95, 1.0), clamp(edge * 0.35 + cut * 0.9, 0.0, 1.0));
    let cover = clamp(max(body * here, cut * 0.95 * max(here, 0.35)), 0.0, 1.0);
    return vec4<f32>(c * cover, cover);
}

@vertex fn vs_flat(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

// The picture it goes over multiplies by how much covers.
@fragment fn fs_flat(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let c = textureLoad(held, vec2<i32>(at.xy), 0);
    return vec4<f32>(c.rgb / max(c.a, 0.0001), c.a);
}
";

struct Programs {
    model: wgpu::RenderPipeline,
    solid: wgpu::RenderPipeline,
    film: wgpu::RenderPipeline,
    flat: wgpu::RenderPipeline,
    eye: wgpu::BindGroupLayout,
    held: wgpu::BindGroupLayout,
}

/// A buffer of vertices that grows and is written over.
#[derive(Default)]
struct Corners {
    buffer: Option<wgpu::Buffer>,
    count: u32,
}

impl Corners {
    fn write(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, bytes: &[u8], stride: usize) {
        self.count = (bytes.len() / stride) as u32;
        if bytes.is_empty() {
            return;
        }
        let long = bytes.len() as u64;
        if self.buffer.as_ref().is_none_or(|b| b.size() < long) {
            self.buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("field shapes"),
                // Room to grow, so a drag does not make one after another.
                size: long.next_power_of_two(),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        if let Some(buffer) = &self.buffer {
            queue.write_buffer(buffer, 0, bytes);
        }
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'_>, program: &wgpu::RenderPipeline, count: u32) {
        if let Some(buffer) = self.buffer.as_ref().filter(|_| count > 0) {
            pass.set_pipeline(program);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..count, 0..1);
        }
    }
}

struct Targets {
    size: [u32; 2],
    far: wgpu::TextureView,
    far_depth: wgpu::TextureView,
    many: wgpu::TextureView,
    many_depth: wgpu::TextureView,
    one: wgpu::TextureView,
    out: wgpu::TextureView,
    far_held: wgpu::BindGroup,
    one_held: wgpu::BindGroup,
}

/// What a picture is of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Of {
    /// Another when the posed model or its floor is ([`stamp`]).
    pub model: u64,
    /// Another when the shapes are.
    pub shapes: u64,
    pub camera: Camera,
    pub size: [u32; 2],
}

struct Made {
    device: wgpu::Device,
    programs: Programs,
    eye: wgpu::Buffer,
    eye_group: wgpu::BindGroup,
}

/// The picture and what it is drawn with, kept while its pane shows.
#[derive(Default)]
pub(crate) struct ShapeGpu {
    made: Option<Made>,
    model: Corners,
    solid: Corners,
    film: Corners,
    /// The model's corners as they are written: kept for its room.
    corners: Vec<[f32; 3]>,
    targets: Option<Targets>,
    id: Option<ExternalTextureId>,
    shown: Option<Of>,
    /// How many pictures were drawn.
    pub drawn: u64,
}

/// A number that is another when the model stands, or is, another way.
pub(crate) fn stamp(posed: &Posed, floor: f32) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    let mut one = |piece: &std::sync::Arc<Piece>, nodes: &[Matrix]| {
        (std::sync::Arc::as_ptr(piece) as usize).hash(&mut hash);
        // Another can be made where one that is gone was.
        (piece.model.model.vertices.len(), piece.model.model.indices.len()).hash(&mut hash);
        for m in nodes {
            m.scale.to_bits().hash(&mut hash);
            for v in [m.forward, m.left, m.up, m.position] {
                v.map(f32::to_bits).hash(&mut hash);
            }
        }
    };
    one(&posed.piece, &posed.nodes);
    for thing in &posed.things {
        one(&thing.piece, &thing.nodes);
    }
    floor.to_bits().hash(&mut hash);
    hash.finish()
}

/// Every triangle of the posed model, then two of the floor.
fn cover(to: &mut Vec<[f32; 3]>, posed: &Posed, floor: f32, unit: f32) {
    to.clear();
    let mut one = |piece: &Piece, nodes: &[Matrix]| {
        let model = &piece.model.model;
        for draw in &model.draws {
            let start = draw.first_index as usize;
            let Some(indices) = model.indices.get(start..start + draw.index_count as usize) else { continue };
            for face in indices.as_chunks::<3>().0 {
                if let [Some(a), Some(b), Some(c)] = face.map(|i| model.vertices.get(i as usize)) {
                    to.extend([a, b, c].map(|v| model.skin(v, nodes)));
                }
            }
        }
    };
    one(&posed.piece, &posed.nodes);
    for thing in &posed.things {
        one(&thing.piece, &thing.nodes);
    }
    let r = FLOOR * unit;
    to.extend([[-r, -r, floor], [r, -r, floor], [r, r, floor], [-r, -r, floor], [r, r, floor], [-r, r, floor]]);
}

fn programs(device: &wgpu::Device) -> Programs {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("field shapes"), source: wgpu::ShaderSource::Wgsl(WGSL.into()) });
    let layout = |label, visibility, ty| {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(label),
            entries: &[wgpu::BindGroupLayoutEntry { binding: 0, visibility, ty, count: None }],
        })
    };
    let eye = layout(
        "field shapes eye",
        wgpu::ShaderStages::VERTEX_FRAGMENT,
        wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
    );
    let held = layout(
        "field shapes picture",
        wgpu::ShaderStages::FRAGMENT,
        wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
    );
    let set = |groups: &[Option<&wgpu::BindGroupLayout>]| {
        device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("field shapes"), bind_group_layouts: groups, immediate_size: 0 })
    };
    let [model_set, shape_set] = [set(&[Some(&eye)]), set(&[Some(&eye), Some(&held)])];
    let place = wgpu::vertex_attr_array![0 => Float32x3];
    let corner = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4, 3 => Float32x4];
    let buffer = |stride: usize, attributes| wgpu::VertexBufferLayout { array_stride: stride as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes };
    let make = |label, set: &wgpu::PipelineLayout, [vs, fs]: [&'static str; 2], buffers: &[Option<wgpu::VertexBufferLayout<'_>>], format, blend, depth: Option<bool>, count| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(set),
            vertex: wgpu::VertexState { module: &module, entry_point: Some(vs), buffers, compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(fs),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: Default::default(),
            depth_stencil: depth.map(|writes| wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(writes),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState { count, ..Default::default() },
            multiview_mask: None,
            cache: None,
        })
    };
    let over = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
    let shapes = [Some(buffer(size_of::<Vertex>(), &corner))];
    // The flat pass has no eye, but the picture is in the same group for all.
    Programs {
        model: make("field shapes model", &model_set, ["vs_model", "fs_model"], &[Some(buffer(12, &place))], FAR_AWAY, None, Some(true), 1),
        solid: make("field shapes solid", &shape_set, ["vs_shape", "fs_solid"], &shapes, COLOUR, over, Some(true), SAMPLES),
        film: make("field shapes film", &shape_set, ["vs_shape", "fs_film"], &shapes, COLOUR, over, Some(false), SAMPLES),
        flat: make("field shapes flat", &shape_set, ["vs_flat", "fs_flat"], &[], COLOUR, None, None, 1),
        eye,
        held,
    }
}

impl Targets {
    fn new(device: &wgpu::Device, held: &wgpu::BindGroupLayout, size: [u32; 2]) -> Self {
        use wgpu::TextureUsages as U;
        let make = |label, format, sample_count, usage| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: U::RENDER_ATTACHMENT | usage,
                view_formats: &[],
            });
            texture.create_view(&Default::default())
        };
        let hold = |view: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("field shapes picture"),
                layout: held,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) }],
            })
        };
        let far = make("field shapes far", FAR_AWAY, 1, U::TEXTURE_BINDING);
        let one = make("field shapes one", COLOUR, 1, U::TEXTURE_BINDING);
        Self {
            size,
            far_held: hold(&far),
            one_held: hold(&one),
            far,
            one,
            far_depth: make("field shapes far depth", DEPTH, 1, U::empty()),
            many: make("field shapes samples", COLOUR, SAMPLES, U::empty()),
            many_depth: make("field shapes depth", DEPTH, SAMPLES, U::empty()),
            out: make("field shapes picture", COLOUR, 1, U::TEXTURE_BINDING),
        }
    }
}

/// The camera, as the shader takes it. Its near and far planes are the
/// shapes' own: the picture's go no further than the model.
fn eye(camera: &Camera, [w, h]: [u32; 2], unit: f32) -> [[f32; 4]; 5] {
    let [ahead, right, up] = camera.basis();
    let tall = 1.0 / (camera.fov_y * 0.5).tan();
    let aspect = w as f32 / h.max(1) as f32;
    let at = camera.eye();
    let four = |v: [f32; 3], k: f32, w: f32| [v[0] * k, v[1] * k, v[2] * k, w];
    [
        four(at, 1.0, 0.02 * unit),
        four(right, tall / aspect.max(1e-3), 0.0),
        four(up, tall, 0.0),
        four(ahead, 1.0, 2000.0 * unit),
        [unit, 0.02 * unit, (h as f32 / 90.0).max(6.0), 0.0],
    ]
}

impl ShapeGpu {
    /// The picture of `drawing` in front of `posed` on its `stage`, `of` the
    /// size and from the camera it says.
    pub(crate) fn picture(&mut self, gpu: &mut Gpu<'_>, of: Of, posed: &Posed, stage: &field_shapes::Stage, drawing: &Drawing) -> Option<TextureId> {
        if self.made.as_ref().is_some_and(|m| m.device != *gpu.device) {
            self.free(gpu);
        }
        if self.shown.as_ref() == Some(&of) {
            return self.id.map(|id| id.texture_id());
        }
        let (device, queue) = (gpu.device, gpu.queue);
        let made = self.made.get_or_insert_with(|| {
            let programs = programs(device);
            let eye = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("field shapes eye"),
                size: 80,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let eye_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("field shapes eye"),
                layout: &programs.eye,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: eye.as_entire_binding() }],
            });
            Made { device: device.clone(), programs, eye, eye_group }
        });
        if self.shown.is_none_or(|was| was.model != of.model) {
            cover(&mut self.corners, posed, stage.floor, stage.unit);
            self.model.write(device, queue, field_shapes::bytes(&self.corners), 12);
        }
        if self.shown.is_none_or(|was| was.shapes != of.shapes) {
            self.solid.write(device, queue, field_shapes::bytes(&drawing.solid), size_of::<Vertex>());
            self.film.write(device, queue, field_shapes::bytes(&drawing.film), size_of::<Vertex>());
        }
        let size = of.size.map(|v| v.max(1));
        if self.targets.as_ref().is_none_or(|t| t.size != size) {
            let targets = Targets::new(device, &made.programs.held, size);
            let kept = self.id.filter(|id| gpu.renderer.update_external_texture(*id, &targets.out).is_ok());
            self.id = kept.or_else(|| gpu.renderer.register_external_texture(&targets.out).ok());
            self.targets = Some(targets);
        }
        let targets = self.targets.as_ref()?;
        queue.write_buffer(&made.eye, 0, field_shapes::bytes(&eye(&of.camera, size, stage.unit)));

        let mut encoder = device.create_command_encoder(&Default::default());
        let colour = |view, resolve_target, clear| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target,
                depth_slice: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: wgpu::StoreOp::Store },
            })
        };
        let depth = |view| wgpu::RenderPassDepthStencilAttachment {
            view,
            depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
            stencil_ops: None,
        };
        {
            let nothing = wgpu::Color { r: 1e9, g: 0.0, b: 0.0, a: 1.0 };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("field shapes model"),
                color_attachments: &[colour(&targets.far, None, nothing)],
                depth_stencil_attachment: Some(depth(&targets.far_depth)),
                ..Default::default()
            });
            pass.set_bind_group(0, &made.eye_group, &[]);
            // From under it the floor hides nothing.
            let floor = if of.camera.eye()[2] > stage.floor { 0 } else { 6 };
            self.model.draw(&mut pass, &made.programs.model, self.model.count.saturating_sub(floor));
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("field shapes"),
                color_attachments: &[colour(&targets.many, Some(&targets.one), wgpu::Color::TRANSPARENT)],
                depth_stencil_attachment: Some(depth(&targets.many_depth)),
                ..Default::default()
            });
            pass.set_bind_group(0, &made.eye_group, &[]);
            pass.set_bind_group(1, &targets.far_held, &[]);
            self.solid.draw(&mut pass, &made.programs.solid, self.solid.count);
            self.film.draw(&mut pass, &made.programs.film, self.film.count);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("field shapes flat"),
                color_attachments: &[colour(&targets.out, None, wgpu::Color::TRANSPARENT)],
                ..Default::default()
            });
            pass.set_bind_group(0, &made.eye_group, &[]);
            pass.set_bind_group(1, &targets.one_held, &[]);
            pass.set_pipeline(&made.programs.flat);
            pass.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
        self.shown = Some(of);
        self.drawn += 1;
        self.id.map(|id| id.texture_id())
    }

    /// Lets go of everything on the device.
    pub(crate) fn free(&mut self, gpu: &mut Gpu<'_>) {
        if let Some(id) = self.id.take() {
            let _ = gpu.renderer.unregister_external_texture(id);
        }
        *self = Self { drawn: self.drawn, ..Self::default() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shader sees a place where the picture under it has it.
    #[test]
    fn the_shapes_are_seen_where_the_picture_has_them() {
        let camera = Camera { target: [0.2, -0.1, 0.4], yaw: 0.7, pitch: 0.3, distance: 4.0, fov_y: 0.8, ..Camera::default() };
        let size = [800, 500];
        let [at, right, up, ahead, _] = eye(&camera, size, 0.4);
        for p in [[0.0, 0.0, 0.0], [1.0, 0.5, 0.2], [-0.7, 0.3, 1.0]] {
            let d: [f32; 3] = std::array::from_fn(|i| p[i] - at[i]);
            let dot = |v: [f32; 4]| (0..3).map(|i| d[i] * v[i]).sum::<f32>();
            let w = dot(ahead);
            let here = [(dot(right) / w + 1.0) * 0.5, (1.0 - dot(up) / w) * 0.5];
            let there = camera.project(p, 1.6).unwrap();
            assert!((0..2).all(|i| (here[i] - there[i]).abs() < 1e-4), "{here:?} {there:?}");
        }
    }
}
