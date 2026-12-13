//! The 3D sky's far models on a layer of their own
//! (docs/engine/native-render/notes/2026-12-07-3d-sky.md, "Far models and
//! geometry"): a far model draws on a colour and a depth made for it, so it
//! hides only itself and the level's depth, cascades and gameplay light are
//! never touched, and the sky stage lays that colour over the pixels the
//! level's depth leaves to the sky (the same stored depth the bodies and
//! the air test, [`crate::sky_draw::SKY_DEPTH`]), before the sky's one air
//! resolve.
//!
//! ```text
//!  far object stage (Stage::far_layer)
//!     |  Walk::far_stage: the layer cleared once a view, the stage drawn on it
//!     v
//!  publish(colour, depth)  --- this walk only (Walk::new clears it) --->  take(device)
//!                                                                          |  SkyStage::record
//!                                                                          v
//!                                      Volumes::encode_sky: Composite::prepare, drawn before the air
//! ```
//!
//! A pixel is the model's where its own depth was written (under 1) and the
//! level's depth is the sky's; elsewhere the layer leaves the scene as it is.

use std::sync::Mutex;

use crate::frame_graph::targets::Target;

/// What a walk's far stages drew, for the sky stage after them.
#[derive(Clone)]
pub struct Layer {
    device: wgpu::Device,
    colour: wgpu::TextureView,
    depth: wgpu::Texture,
    size: (u32, u32),
}

static PUBLISHED: Mutex<Option<Layer>> = Mutex::new(None);

fn published() -> std::sync::MutexGuard<'static, Option<Layer>> {
    PUBLISHED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Says the walk's far stages drew on `colour` and `depth`.
pub fn publish(device: &wgpu::Device, colour: &Target, depth: &Target) {
    *published() = Some(Layer { device: device.clone(), colour: colour.view.clone(), depth: depth.texture.clone(), size: colour.size });
}

/// Forgets the published layer (a walk begins).
pub fn clear() {
    *published() = None;
}

/// The layer this walk's far stages drew on `device`, if any.
pub fn take(device: &wgpu::Device) -> Option<Layer> {
    published().as_ref().filter(|l| &l.device == device).cloned()
}

/// Whether a layer is published (the sky stage's plan asks of the frame's
/// ops instead; this is for tests and the report).
pub fn is_published() -> bool {
    published().is_some()
}

impl Layer {
    /// The layer's size in texels.
    pub fn size(&self) -> (u32, u32) {
        self.size
    }
}

const WGSL: &str = r#"
@group(0) @binding(0) var far_colour: texture_2d<f32>;
@group(0) @binding(1) var far_depth: texture_depth_2d;
@group(0) @binding(2) var scene_depth: texture_depth_2d;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    return vec4f(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    let at = vec2i(frag.xy);
    if textureLoad(scene_depth, at, 0) < SKY_DEPTH { discard; }
    if textureLoad(far_depth, at, 0) >= 1.0 { discard; }
    return vec4f(textureLoad(far_colour, at, 0).rgb, 1.0);
}
"#;

/// The source of the composite's shader: the stored depth from which a
/// pixel is sky, then the passes.
fn source() -> String {
    format!("const SKY_DEPTH: f32 = {:?};\n{WGSL}", crate::sky_draw::SKY_DEPTH)
}

/// The pipeline that lays a [`Layer`] over the scene's sky pixels, by
/// colour format, with its layout.
pub struct Composite {
    module: wgpu::ShaderModule,
    layout: wgpu::BindGroupLayout,
    pipelines: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
}

impl Composite {
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("sky far layer"), source: wgpu::ShaderSource::Wgsl(source().into()) });
        let texture = |binding, sample_type| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sky far layer"),
            entries: &[
                texture(0, wgpu::TextureSampleType::Float { filterable: false }),
                texture(1, wgpu::TextureSampleType::Depth),
                texture(2, wgpu::TextureSampleType::Depth),
            ],
        });
        Self { module, layout, pipelines: Vec::new() }
    }

    fn pipeline(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        if let Some((_, p)) = self.pipelines.iter().find(|(f, _)| *f == format) {
            return p.clone();
        }
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("sky far layer"), bind_group_layouts: &[Some(&self.layout)], immediate_size: 0 });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sky far layer"),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: &self.module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &self.module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                // The model's colour replaces the sky's; the alpha (the
                // night's visibility of the bodies) stays.
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::RED | wgpu::ColorWrites::GREEN | wgpu::ColorWrites::BLUE,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        self.pipelines.push((format, pipeline.clone()));
        pipeline
    }

    /// The pipeline for a colour of `format` and the group that reads
    /// `layer` against the scene's depth `scene_depth`. `None` when the
    /// layer is not the scene's size (a stale one).
    pub fn prepare(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat, layer: &Layer, scene_depth: &wgpu::Texture) -> Option<(wgpu::RenderPipeline, wgpu::BindGroup)> {
        let scene = (scene_depth.width(), scene_depth.height());
        if layer.size != scene || !scene_depth.format().has_depth_aspect() {
            return None;
        }
        let depth_only = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor { label: Some("sky far depth"), aspect: wgpu::TextureAspect::DepthOnly, ..Default::default() });
        let (far, level) = (depth_only(&layer.depth), depth_only(scene_depth));
        let group = gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
            label: Some("sky far layer"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&layer.colour) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&far) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&level) },
            ],
        });
        Some((self.pipeline(device, format), group))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shader tests the stored depth the sky's other passes test, and
    /// the model's own depth.
    #[test]
    fn the_layer_is_laid_on_the_sky_depth_the_other_sky_passes_test() {
        let text = source();
        assert!(text.contains("< SKY_DEPTH") && text.contains("far_depth"));
        assert!(text.starts_with(&format!("const SKY_DEPTH: f32 = {:?};", crate::sky_draw::SKY_DEPTH)));
    }

    /// A walk's layer does not outlive it: a new walk clears it.
    #[test]
    fn a_walks_layer_does_not_outlive_it() {
        clear();
        assert!(!is_published());
    }
}
