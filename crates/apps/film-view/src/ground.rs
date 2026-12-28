//! The stage's own floor, drawn into the frame's colour and depth before
//! what stands on it, and the shadow maps it is lit with.

use bytemuck::{Pod, Zeroable};
use film_stage::light::{CASTING, DRAWN, drawn};
use film_stage::math::{self, Vec3};
use film_stage::{Backdrop, LightKind, Moment, View};
use frame_types::RenderCamera;
use level_frame::{Attached, LevelLayer};
use native_render::program::ViewInputs;
use wgpu::util::DeviceExt;

pub type Mat = [[f32; 4]; 4];

const MAP: u32 = 1024;
/// The last layer looks up from under the floor.
const LAYERS: u32 = CASTING as u32 + 1;
const NEAR: f32 = 0.05;
const FAR: f32 = 200.0;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct Lamp {
    at: [f32; 4],
    way: [f32; 4],
    colour: [f32; 4],
    see: Mat,
    map: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct Stage {
    eye: [f32; 4],
    ahead: [f32; 4],
    left: [f32; 4],
    up: [f32; 4],
    colour: [f32; 4],
    ambient: [f32; 4],
    under: Mat,
    size: [f32; 4],
    lamps: [Lamp; DRAWN],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct See {
    see: Mat,
    from: [f32; 4],
}

fn wide(v: Vec3, w: f32) -> [f32; 4] {
    [v[0], v[1], v[2], w]
}

/// A picture from `eye` along `ahead`, `half` as wide and as high at one
/// away. Its `w` is how far before the eye a place is. Columns.
pub fn see(eye: Vec3, ahead: Vec3, half: [f32; 2], near: f32, far: f32) -> Mat {
    let right = math::unit(math::cross(ahead, math::square_to(ahead))).unwrap_or([0.0, 1.0, 0.0]);
    let up = math::cross(right, ahead);
    let row = |axis: Vec3, by: f32| wide(math::scale(axis, by), -math::dot(axis, eye) * by);
    let [x, y, w] = [row(right, 1.0 / half[0]), row(up, 1.0 / half[1]), row(ahead, 1.0)];
    let part = far / (far - near);
    let z = [w[0] * part, w[1] * part, w[2] * part, (w[3] - near) * part];
    std::array::from_fn(|c| [x[c], y[c], z[c], w[c]])
}

/// What a camera of the stage sees, for the outline.
pub fn seen_by(view: &View) -> Mat {
    let high = (view.fov_y * 0.5).tan();
    let [ahead, left, up] = view.axes;
    let row = |axis: Vec3, by: f32| wide(math::scale(axis, by), -math::dot(axis, view.eye) * by);
    let [x, y, w] = [row(left, -1.0 / (high * view.aspect)), row(up, 1.0 / high), row(ahead, 1.0)];
    let part = FAR / (FAR - NEAR);
    let z = [w[0] * part, w[1] * part, w[2] * part, (w[3] - NEAR) * part];
    std::array::from_fn(|c| [x[c], y[c], z[c], w[c]])
}

/// Up at the floor from under it, `reach` each way from `middle`, with no
/// vanishing point.
fn from_under(middle: Vec3, reach: f32) -> Mat {
    let by = 1.0 / reach;
    // Nearest to the floor wins.
    let up = 1.0 / 8.0;
    [[by, 0.0, 0.0, 0.0], [0.0, by, 0.0, 0.0], [0.0, 0.0, up, 0.0], [-middle[0] * by, -middle[1] * by, 0.02, 1.0]]
}

/// The pipeline that draws corners from somewhere into one map.
pub fn corners_pipeline(device: &wgpu::Device, fragment: &str, format: wgpu::TextureFormat, depth: bool) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("film shadow"),
        source: wgpu::ShaderSource::Wgsl(include_str!("shadow.wgsl").into()),
    });
    let place = wgpu::vertex_attr_array![0 => Float32x3];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("film shadow"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout { array_stride: 12, step_mode: wgpu::VertexStepMode::Vertex, attributes: &place })],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: depth.then(|| wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some(fragment),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        multiview_mask: None,
        cache: None,
    })
}

pub fn see_group(device: &wgpu::Device, pipeline: &wgpu::RenderPipeline, see: Mat, from: [f32; 4]) -> wgpu::BindGroup {
    let block = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("film see"),
        contents: bytemuck::bytes_of(&See { see, from }),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("film see"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: block.as_entire_binding() }],
    })
}

pub fn texture(device: &wgpu::Device, size: (u32, u32, u32), format: wgpu::TextureFormat) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("film view"),
        size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: size.2 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

pub fn target(view: &wgpu::TextureView, clear: wgpu::Color) -> Option<wgpu::RenderPassColorAttachment<'_>> {
    Some(wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: wgpu::StoreOp::Store },
    })
}

struct Maps {
    pipeline: wgpu::RenderPipeline,
    all: wgpu::TextureView,
    layers: Vec<wgpu::TextureView>,
    depth: wgpu::TextureView,
}

impl Maps {
    fn new(device: &wgpu::Device) -> Self {
        let held = texture(device, (MAP, MAP, LAYERS), wgpu::TextureFormat::R32Float);
        let layer = |i| wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2),
            base_array_layer: i,
            array_layer_count: Some(1),
            ..Default::default()
        };
        let depth = texture(device, (MAP, MAP, 1), wgpu::TextureFormat::Depth32Float);
        Self {
            pipeline: corners_pipeline(device, "fs", wgpu::TextureFormat::R32Float, true),
            all: held.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() }),
            layers: (0..LAYERS).map(|i| held.create_view(&layer(i))).collect(),
            depth: depth.create_view(&Default::default()),
        }
    }
}

/// The floor as a layer of the frame.
#[derive(Default)]
pub struct Ground {
    stage: Option<Stage>,
    maps: Option<Maps>,
    pipeline: Option<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
}

impl Ground {
    /// Sets the floor for `moment` and draws the shadow maps of `corners`,
    /// the faces of all that stands on it.
    pub fn set(&mut self, ctx: &gfx::GfxContext, moment: &Moment, view: &View, corners: &[Vec3], taps: u32) {
        let device = &ctx.device;
        let maps = self.maps.get_or_insert_with(|| Maps::new(device));
        let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in corners {
            low = std::array::from_fn(|i| low[i].min(p[i]));
            high = std::array::from_fn(|i| high[i].max(p[i]));
        }
        let any = !corners.is_empty();
        let middle = if any { math::mix(low, high, 0.5) } else { [0.0; 3] };
        let reach = (math::far(low, high) * 0.5 + 0.5).clamp(1.0, 20.0);
        let tan = (view.fov_y * 0.5).tan();
        let [ahead, left, up] = view.axes;
        let (colour, grid) = match &moment.backdrop {
            Backdrop::Plain { colour } => (*colour, 0.0),
            _ => ([0.0; 3], 1.0),
        };
        let lights = drawn(&moment.lights);
        let mut stage = Stage {
            eye: wide(view.eye, 0.0),
            ahead: wide(ahead, crate::STAGE_FAR),
            left: wide(math::scale(left, tan * view.aspect), 0.0),
            up: wide(math::scale(up, tan), 0.0),
            colour: wide(colour, grid),
            ambient: wide(math::scale(moment.ambient.colour, moment.ambient.strength.max(0.0)), lights.len() as f32),
            under: from_under(middle, reach),
            size: [0.0, 0.0, taps as f32, if any { CASTING as f32 } else { -1.0 }],
            lamps: Default::default(),
        };
        let mut draws = Vec::new();
        for (i, light) in lights.iter().enumerate() {
            let (toward, edge, reach) = match light.kind {
                LightKind::Spot { toward, wide } => (toward, (wide.clamp(1.0, 170.0) * 0.5).to_radians(), 0.0),
                LightKind::Round { reach } => (middle, 60f32.to_radians(), reach.max(1e-3)),
            };
            let way = math::unit(math::sub(toward, light.at)).unwrap_or([0.0, 0.0, -1.0]);
            let half = edge.tan();
            let from = see(light.at, way, [half; 2], NEAR, FAR);
            let casts = any && i < CASTING;
            stage.lamps[i] = Lamp {
                at: wide(light.at, edge),
                way: wide(way, reach),
                colour: wide(math::scale(light.colour, light.strength), light.soft.max(0.0)),
                see: from,
                map: [if casts { i as f32 } else { -1.0 }, 0.5 / half, 0.0, 0.0],
            };
            if casts {
                draws.push((i, from, wide(light.at, 0.0)));
            }
        }
        if any {
            draws.push((CASTING, stage.under, [0.0, 0.0, 0.0, 1.0]));
            let held = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("film corners"),
                contents: bytemuck::cast_slice(corners),
                usage: wgpu::BufferUsages::VERTEX,
            });
            let mut encoder = device.create_command_encoder(&Default::default());
            for (layer, from, at) in draws {
                let group = see_group(device, &maps.pipeline, from, at);
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("film shadow"),
                    color_attachments: &[target(&maps.layers[layer], wgpu::Color { r: 1e9, g: 0.0, b: 0.0, a: 1.0 })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &maps.depth,
                        depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&maps.pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.set_vertex_buffer(0, held.slice(..));
                pass.draw(0..corners.len() as u32, 0..1);
            }
            ctx.queue.submit([encoder.finish()]);
        }
        self.stage = Some(stage);
    }
}

fn floor_pipeline(on: &Attached) -> wgpu::RenderPipeline {
    let module = on.device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("film ground"),
        source: wgpu::ShaderSource::Wgsl(include_str!("ground.wgsl").into()),
    });
    on.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("film ground"),
        layout: None,
        vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: on.depth_format,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(on.color_format.into())],
        }),
        multiview_mask: None,
        cache: None,
    })
}

impl LevelLayer for Ground {
    fn name(&self) -> &'static str {
        "film stage"
    }

    fn draw(&mut self, on: &Attached, encoder: &mut wgpu::CommandEncoder, camera: &RenderCamera, _: &ViewInputs) -> usize {
        let (Some(mut stage), Some(maps)) = (self.stage, &self.maps) else { return 0 };
        stage.size[0] = on.size.0 as f32;
        stage.size[1] = on.size.1 as f32;
        stage.ahead[3] = camera.far;
        if self.pipeline.as_ref().is_none_or(|(format, _)| *format != on.color_format) {
            self.pipeline = Some((on.color_format, floor_pipeline(on)));
        }
        let Some((_, pipeline)) = &self.pipeline else { return 0 };
        let block = on.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("film ground"),
            contents: bytemuck::bytes_of(&stage),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let group = on.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("film ground"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: block.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&maps.all) },
            ],
        });
        let load = wgpu::LoadOp::Load;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("film ground"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &on.color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &on.depth,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
                stencil_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(m: &Mat, p: Vec3) -> [f32; 4] {
        std::array::from_fn(|r| m[0][r] * p[0] + m[1][r] * p[1] + m[2][r] * p[2] + m[3][r])
    }

    #[test]
    fn a_lamp_sees_what_it_shines_at_in_the_middle() {
        let way = math::unit([-1.0, 0.0, -1.0]).unwrap();
        let m = see([2.0, 0.0, 2.0], way, [0.5; 2], NEAR, FAR);
        let c = put(&m, [0.0; 3]);
        assert!(c[0].abs() < 1e-4 && c[1].abs() < 1e-4 && (c[3] - 8f32.sqrt()).abs() < 1e-4);
        assert!((0.0..1.0).contains(&(c[2] / c[3])));
    }

    #[test]
    fn the_outline_is_where_the_view_has_it() {
        let camera = film_stage::Camera { at: [3.0, -2.0, 1.0], tilt: 8.0, ..Default::default() };
        let view = View::of(&camera, 0.0, [1080, 1920]);
        let p = [0.2, 0.3, 0.7];
        let (at, far) = view.project(p).unwrap();
        let c = put(&seen_by(&view), p);
        assert!((c[0] / c[3] * 0.5 + 0.5 - at[0]).abs() < 1e-4 && (0.5 - c[1] / c[3] * 0.5 - at[1]).abs() < 1e-4);
        assert!((c[3] - far).abs() < 1e-4);
    }

    #[test]
    fn the_lowest_thing_is_the_nearest_from_under() {
        let m = from_under([0.0; 3], 2.0);
        assert!(put(&m, [0.0, 0.0, 0.1])[2] < put(&m, [0.0, 0.0, 1.0])[2]);
    }
}
