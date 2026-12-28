//! The passes between the renderer's frame and the picture (`finish.wgsl`).

use bytemuck::{Pod, Zeroable};
use film_stage::light::DRAWN;
use film_stage::math::Vec3;
use native_render::HostedFrame;
use wgpu::util::DeviceExt;

use crate::ground::{Mat, corners_pipeline, see_group, target, texture};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct Block {
    pub size: [f32; 4],
    pub lens: [f32; 4],
    pub fade: [f32; 4],
    pub bars: [f32; 4],
    pub marks: [[f32; 4]; DRAWN],
    pub tints: [[f32; 4]; DRAWN],
}

const LIGHT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const OUT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const MASK: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

pub struct Finish {
    layout: wgpu::BindGroupLayout,
    near: wgpu::RenderPipeline,
    gather: wgpu::RenderPipeline,
    smooth: wgpu::RenderPipeline,
    finish: wgpu::RenderPipeline,
    mask: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    nothing: wgpu::TextureView,
}

impl Finish {
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("film finish"),
            source: wgpu::ShaderSource::Wgsl(include_str!("finish.wgsl").into()),
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
        let picture = |sample_type| wgpu::BindingType::Texture { sample_type, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false };
        let colours = || picture(wgpu::TextureSampleType::Float { filterable: true });
        let block = wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("film finish"),
            entries: &[
                entry(0, block),
                entry(1, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
                entry(2, colours()),
                entry(3, picture(wgpu::TextureSampleType::Depth)),
                entry(4, colours()),
                entry(5, colours()),
            ],
        });
        let bound = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("film finish"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |fragment: &str, format: wgpu::TextureFormat| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fragment),
                layout: Some(&bound),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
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
        };
        Self {
            near: pipeline("fs_near", LIGHT),
            gather: pipeline("fs_gather", LIGHT),
            smooth: pipeline("fs_smooth", LIGHT),
            finish: pipeline("fs_finish", OUT),
            mask: corners_pipeline(device, "fs_mask", MASK, false),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("film finish"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            nothing: texture(device, (1, 1, 1), MASK).create_view(&Default::default()),
            layout,
        }
    }

    /// The picture of `frame` at `size`. `picked` is the corners of what has
    /// the outline, and what the camera sees.
    pub fn draw(&self, ctx: &gfx::GfxContext, frame: &HostedFrame, size: [u32; 2], block: &Block, picked: Option<(&[Vec3], Mat)>) -> wgpu::Texture {
        let device = &ctx.device;
        let held = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("film finish"),
            contents: bytemuck::bytes_of(block),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let colour = frame.colour.create_view(&Default::default());
        let depth = frame.depth.create_view(&wgpu::TextureViewDescriptor { aspect: wgpu::TextureAspect::DepthOnly, ..Default::default() });
        let mut encoder = device.create_command_encoder(&Default::default());
        let mask = picked.filter(|(corners, _)| !corners.is_empty()).map(|(corners, see)| {
            let view = texture(device, (size[0], size[1], 1), MASK).create_view(&Default::default());
            let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("film picked"),
                contents: bytemuck::cast_slice(corners),
                usage: wgpu::BufferUsages::VERTEX,
            });
            let group = see_group(device, &self.mask, see, [0.0; 4]);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("film picked"),
                color_attachments: &[target(&view, wgpu::Color::BLACK)],
                ..Default::default()
            });
            pass.set_pipeline(&self.mask);
            pass.set_bind_group(0, &group, &[]);
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.draw(0..corners.len() as u32, 0..1);
            drop(pass);
            view
        });
        let mask = mask.as_ref().unwrap_or(&self.nothing);
        let mut run = |pipeline: &wgpu::RenderPipeline, soft: &wgpu::TextureView, size: (u32, u32), format| {
            let out = texture(device, (size.0, size.1, 1), format);
            let view = out.create_view(&Default::default());
            let texture = |binding, view| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(view) };
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("film finish"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: held.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    texture(2, &colour),
                    texture(3, &depth),
                    texture(4, soft),
                    texture(5, mask),
                ],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("film finish"),
                color_attachments: &[target(&view, wgpu::Color::BLACK)],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
            drop(pass);
            (out, view)
        };
        let half = (size[0].div_ceil(2), size[1].div_ceil(2));
        let soft = (block.lens[0] > 0.0 && block.lens[1] > 0.0).then(|| {
            let (_, near) = run(&self.near, &self.nothing, half, LIGHT);
            let (_, gathered) = run(&self.gather, &near, half, LIGHT);
            run(&self.smooth, &gathered, half, LIGHT).1
        });
        let (out, _) = run(&self.finish, soft.as_ref().unwrap_or(&self.nothing), (size[0], size[1]), OUT);
        ctx.queue.submit([encoder.finish()]);
        out
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_shaders_are_right() {
        use wgpu::naga;
        for text in [include_str!("finish.wgsl"), include_str!("ground.wgsl"), include_str!("shadow.wgsl")] {
            let module = naga::front::wgsl::parse_str(text).unwrap_or_else(|e| panic!("{}", e.emit_to_string(text)));
            let mut check = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all());
            check.validate(&module).unwrap();
        }
    }
}
