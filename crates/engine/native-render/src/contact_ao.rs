//! Ambient Occlusion: Contact (docs/engine/native-render/post/graphics-options.md, "Ambient
//! Occlusion"): screen-space occlusion of the scene's W-buffer depth,
//! masked to the neighbourhood of each object's bounding sphere and
//! multiplied into the colour after the base layers (1 to 5), before the
//! additive layers 7 and 8 and the dynamic lights. The world's own corners
//! are left alone: a pixel whose surface lies more than two sphere radii
//! from every sphere is not touched.
//!
//! Two passes (`contact_ao.wgsl`): a half-resolution occlusion with eight
//! taps and the mask, and a full-resolution multiply that upsamples it
//! with depth-aware weights. The frame graph's stage is
//! `frame_graph::contact`; this module owns the pipelines and the half
//! target. It reads depth and writes colour only: nothing of the guest,
//! the scene or the simulation changes.

use std::sync::{Arc, OnceLock};

/// Spheres a view's mask holds: the nearest to the eye.
pub const MAX_SPHERES: usize = 64;
/// Spheres larger than this (world units) are not masked: a hill-sized
/// sphere would reach the level's own corners.
pub const BIGGEST_SPHERE: f32 = 12.0;
/// How strongly the taps' shade darkens the colour (1 = a quarter of the
/// taps fully occluded gives a quarter off).
pub const STRENGTH: f32 = 1.5;
/// A tap disc's world radius as a share of the nearest sphere's radius.
pub const REACH: f32 = 0.5;
/// Render passes one application records.
pub const PASSES: usize = 2;

const HALF_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;
const FLOATS: usize = 16 + MAX_SPHERES * 4;
pub const OVERRIDE_FILE: &str = "contact_ao.wgsl";
const STOCK: &str = include_str!("contact_ao.wgsl");

type Source = fn(u64) -> Option<(u64, Option<Arc<str>>)>;
type Report = fn(u64, Result<(), String>) -> bool;

/// The host's override hub supplies requests and admits their publication.
struct Reload {
    source: Source,
    report: Report,
}

static RELOAD: OnceLock<Reload> = OnceLock::new();

pub fn install_reload(source: Source, report: Report) {
    let _ = RELOAD.set(Reload { source, report });
}

/// What a view gives the passes: its projection, far plane and the
/// spheres, in view space.
#[derive(Clone, Debug, PartialEq)]
pub struct ContactView {
    /// `xs, ys, dx, dy` of `RenderCamera::projection`.
    pub proj: [f32; 4],
    pub far: f32,
    /// View-space centre and radius of each masked sphere, nearest first.
    pub spheres: Vec<[f32; 4]>,
    /// How strongly the taps' shade darkens: [`STRENGTH`], or Glamour's
    /// (`glamour::contact_strength`).
    pub strength: f32,
}

/// Texels of slack around the spheres' bounds: the occlusion pass reads a
/// scene pixel per half texel, and the apply's four half-texel taps reach
/// three pixels from the pixel.
const BOUNDS_MARGIN: i64 = 4;

/// The passes' scissors in whole texels, `([x0, y0, x1, y1] for the apply,
/// the same over the half target)`: the view's `whole` texel rectangle
/// cut to the spheres' `bounds` plus [`BOUNDS_MARGIN`]. `None` when the
/// cut is empty: nothing is shaded.
pub(crate) fn scissors(
    whole: [u32; 4],
    bounds: Option<[f32; 4]>,
    half_size: (u32, u32),
) -> Option<([u32; 4], [u32; 4])> {
    let mut apply = whole.map(i64::from);
    if let Some(b) = bounds {
        apply[0] = apply[0].max(b[0].floor() as i64 - BOUNDS_MARGIN);
        apply[1] = apply[1].max(b[1].floor() as i64 - BOUNDS_MARGIN);
        apply[2] = apply[2].min(b[2].ceil() as i64 + BOUNDS_MARGIN);
        apply[3] = apply[3].min(b[3].ceil() as i64 + BOUNDS_MARGIN);
    }
    if apply[2] <= apply[0] || apply[3] <= apply[1] {
        return None;
    }
    let half = [
        apply[0] / 2,
        apply[1] / 2,
        (apply[2] + 1) / 2,
        (apply[3] + 1) / 2,
    ];
    let half = [half[0], half[1], half[2].min(i64::from(half_size.0)), half[3].min(i64::from(half_size.1))];
    if half[2] <= half[0] || half[3] <= half[1] {
        return None;
    }
    Some((apply.map(|v| v as u32), half.map(|v| v as u32)))
}

impl ContactView {
    /// `camera`'s view with the world spheres `(centre, radius)` that can
    /// reach its frustum: those past [`BIGGEST_SPHERE`] or not finite are
    /// dropped and the nearest [`MAX_SPHERES`] kept.
    pub fn new(camera: &frame_scene::RenderCamera, spheres: impl IntoIterator<Item = ([f32; 3], f32)>) -> Self {
        let projection = camera.projection();
        let view = camera.view();
        let mut kept: Vec<[f32; 4]> = spheres
            .into_iter()
            .filter(|(c, r)| r.is_finite() && *r > 0.0 && *r <= BIGGEST_SPHERE && c.iter().all(|v| v.is_finite()))
            .filter_map(|(c, r)| {
                let v = frame_scene::transform(&view, [c[0], c[1], c[2], 1.0]);
                let depth = -v[2];
                (depth + r >= camera.near && depth - r <= camera.far).then_some([v[0], v[1], v[2], r])
            })
            .collect();
        kept.sort_by(|a, b| a[2].partial_cmp(&b[2]).unwrap_or(std::cmp::Ordering::Equal).reverse());
        kept.truncate(MAX_SPHERES);
        Self {
            proj: [projection[0][0], projection[1][1], projection[2][0], projection[2][1]],
            far: camera.far,
            spheres: kept,
            strength: STRENGTH,
        }
    }

    /// The scene texels `(x0, y0, x1, y1)` the masked spheres can reach, in
    /// the view `rect` (`x, y, width, height`): every surface within two
    /// radii of a sphere (the mask's reach) projects inside it, so the
    /// occlusion is 1 outside. `None` when it cannot be bounded (no sphere,
    /// a sphere that reaches the eye's plane, a value not finite): the
    /// whole view.
    pub fn screen_bounds(&self, rect: [f32; 4]) -> Option<[f32; 4]> {
        let [xs, ys, dx, dy] = self.proj;
        if self.spheres.is_empty() {
            return None;
        }
        // The extremes of `v / depth` over a box of `v` in [lo, hi] and
        // depth in [near, far].
        let ratio = |lo: f32, hi: f32, near: f32, far: f32| {
            let lo = if lo < 0.0 { lo / near } else { lo / far };
            let hi = if hi > 0.0 { hi / near } else { hi / far };
            (lo, hi)
        };
        let mut out = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
        for s in &self.spheres {
            let reach = 2.0 * s[3];
            let (near, far) = (-s[2] - reach, -s[2] + reach);
            if near <= 1e-3 {
                return None;
            }
            let (xl, xh) = ratio(s[0] - reach, s[0] + reach, near, far);
            let (yl, yh) = ratio(s[1] - reach, s[1] + reach, near, far);
            let (nx0, nx1) = (xs * xl - dx, xs * xh - dx);
            let (ny0, ny1) = (ys * yl - dy, ys * yh - dy);
            let sx = |n: f32| rect[0] + (n + 1.0) * 0.5 * rect[2];
            let sy = |n: f32| rect[1] + (1.0 - n) * 0.5 * rect[3];
            out[0] = out[0].min(sx(nx0)).min(sx(nx1));
            out[2] = out[2].max(sx(nx0)).max(sx(nx1));
            out[1] = out[1].min(sy(ny0)).min(sy(ny1));
            out[3] = out[3].max(sy(ny0)).max(sy(ny1));
        }
        out.iter().all(|v| v.is_finite()).then_some(out)
    }

    /// The uniform block, as `Params` in the shader.
    fn words(&self, rect: [f32; 4], half: (u32, u32)) -> Vec<f32> {
        let mut w = Vec::with_capacity(FLOATS);
        w.extend_from_slice(&self.proj);
        w.extend_from_slice(&[self.far, self.strength, REACH, 0.0]);
        w.extend_from_slice(&rect);
        w.extend_from_slice(&[self.spheres.len() as f32, half.0 as f32, half.1 as f32, 0.0]);
        for s in &self.spheres {
            w.extend_from_slice(s);
        }
        w.resize(FLOATS, 0.0);
        w
    }
}

/// The commands of one application, recorded on the frame's encoder.
pub type Commands = Box<dyn Fn(&mut wgpu::CommandEncoder) + Send>;

pub(crate) struct Pipes {
    format: wgpu::TextureFormat,
    occlusion_layout: wgpu::BindGroupLayout,
    apply_layout: wgpu::BindGroupLayout,
    occlusion: wgpu::RenderPipeline,
    apply: wgpu::RenderPipeline,
}

struct Half {
    size: (u32, u32),
    view: wgpu::TextureView,
}

/// A depth target's kept inputs: the params block (written in draw order
/// from the submission's arena), the depth-only view and both groups.
/// Made again only when the depth, the half target or the pipelines'
/// layouts change (docs/engine/native-render/lighting/dynamic-gpu-memory.md).
struct Inputs {
    depth: wgpu::Texture,
    half: wgpu::TextureView,
    layouts: (wgpu::BindGroupLayout, wgpu::BindGroupLayout),
    params: wgpu::Buffer,
    occlusion: wgpu::BindGroup,
    apply: wgpu::BindGroup,
}

/// Depth targets whose [`Inputs`] stay: a split screen's views or a
/// stereo pair's eyes, each with its own depth.
const KEPT_INPUTS: usize = 4;

/// `depth`'s [`Inputs`] over the `half` target, for `pipes`' layouts.
fn inputs(device: &wgpu::Device, depth: &wgpu::Texture, half: &wgpu::TextureView, pipes: &Pipes) -> Inputs {
    let depth_only = depth.create_view(&wgpu::TextureViewDescriptor {
        label: Some("contact occlusion depth"),
        aspect: wgpu::TextureAspect::DepthOnly,
        ..Default::default()
    });
    let params = gfx::churn::create_buffer(device, &wgpu::BufferDescriptor {
        label: Some("contact occlusion params"),
        size: (FLOATS * 4) as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let occlusion = gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
        label: Some("contact occlusion inputs"),
        layout: &pipes.occlusion_layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: params.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&depth_only) },
        ],
    });
    let apply = gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
        label: Some("contact apply inputs"),
        layout: &pipes.apply_layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: params.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&depth_only) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(half) },
        ],
    });
    Inputs {
        depth: depth.clone(),
        half: half.clone(),
        layouts: (pipes.occlusion_layout.clone(), pipes.apply_layout.clone()),
        params,
        occlusion,
        apply,
    }
}

/// The pipelines (per colour format) and the half-resolution target (per
/// size), made at first use.
#[derive(Default)]
pub struct ContactAo {
    pipes: Option<Pipes>,
    half: Option<Half>,
    /// The newest last.
    inputs: Vec<Inputs>,
    seen: u64,
    candidate: Option<(u64, background::Job<Result<Pipes, String>>)>,
    active: Option<Arc<Pipes>>,
}

fn uniform_entry() -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: wgpu::BufferSize::new((FLOATS * size_of::<f32>()) as u64),
        },
        count: None,
    }
}

fn depth_entry() -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: 1,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Depth,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn half_entry() -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: 2,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

impl Pipes {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat, source: &str) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("contact occlusion"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let layout = |label: &str, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries })
        };
        let occlusion_layout = layout("contact occlusion inputs", &[uniform_entry(), depth_entry()]);
        let apply_layout = layout("contact apply inputs", &[uniform_entry(), depth_entry(), half_entry()]);
        let pipe = |label: &str, entry: &str, group: &wgpu::BindGroupLayout, target: wgpu::ColorTargetState| {
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(group)],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(target)],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        // The colour is multiplied by the pass's value; its alpha is kept.
        let multiply = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::Src,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        Self {
            format,
            occlusion: pipe("contact occlusion", "fs_occlusion", &occlusion_layout, HALF_FORMAT.into()),
            apply: pipe(
                "contact apply",
                "fs_apply",
                &apply_layout,
                wgpu::ColorTargetState { format, blend: Some(multiply), write_mask: wgpu::ColorWrites::ALL },
            ),
            occlusion_layout,
            apply_layout,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn validate(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        source: &str,
    ) -> Result<Self, String> {
        let oom = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let pipes = Self::new(device, format, source);
        let errors = [
            pollster::block_on(validation.pop()),
            pollster::block_on(internal.pop()),
            pollster::block_on(oom.pop()),
        ];
        match errors.into_iter().flatten().next() {
            Some(error) => Err(error.to_string()),
            None => Ok(pipes),
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn validate(_: &wgpu::Device, _: wgpu::TextureFormat, _: &str) -> Result<Self, String> {
        Err("native Contact AO reload requires a native GPU backend".into())
    }
}

impl ContactAo {
    /// Latches the complete override pair once for a frame. The stock
    /// pair remains available while validation runs or a request fails.
    pub(crate) fn frame_override(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
    ) -> Option<Arc<Pipes>> {
        if let Some(reload) = RELOAD.get() {
            self.apply_reload(device, format, reload);
        }
        self.active.clone()
    }

    fn apply_reload(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat, reload: &Reload) {
        if self.candidate.as_ref().is_some_and(|(_, job)| job.is_finished()) {
            let (request, job) = self.candidate.take().expect("finished contact pipelines");
            match job.join().unwrap_or_else(|_| Err("Contact AO pipeline validation panicked".into())) {
                Ok(pipes) if (reload.report)(request, Ok(())) => self.active = Some(Arc::new(pipes)),
                Ok(_) => {}
                Err(error) => {
                    (reload.report)(request, Err(error));
                }
            }
        }
        let Some((request, source)) = (reload.source)(self.seen) else {
            return;
        };
        let Some(source) = source else {
            self.seen = request;
            if (reload.report)(request, Ok(())) {
                self.active = None;
            }
            return;
        };
        if self.candidate.is_some() {
            return;
        }
        self.seen = request;
        let device = device.clone();
        match background::spawn("contact AO shader", move || Pipes::validate(&device, format, &source)) {
            Ok(job) => self.candidate = Some((request, job)),
            Err(error) => {
                (reload.report)(request, Err(error.to_string()));
            }
        }
    }

    /// The commands that darken `colour` (of `size` texels and `format`)
    /// under `view`'s mask, over the texels `rect` (`x, y, width,
    /// height`), reading the scene's `depth`. `None` when the rectangle
    /// holds no texel or the depth has no depth aspect.
    /// The params go through `uploads`, copied in ahead of the passes.
    #[allow(clippy::too_many_arguments)]
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        uploads: &gfx::ring::SubmissionUploads,
        colour: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        depth: &wgpu::TextureView,
        size: (u32, u32),
        rect: [f32; 4],
        view: &ContactView,
    ) -> Option<Commands> {
        self.encode_with(device, queue, uploads, colour, format, depth, size, rect, view, None)
    }

    pub(crate) fn encode_with(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        uploads: &gfx::ring::SubmissionUploads,
        colour: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        depth: &wgpu::TextureView,
        size: (u32, u32),
        rect: [f32; 4],
        view: &ContactView,
        frame_pipes: Option<&Pipes>,
    ) -> Option<Commands> {
        let depth_texture = depth.texture();
        if !depth_texture.format().has_depth_aspect() || size.0 == 0 || size.1 == 0 {
            return None;
        }
        // The scissor in whole texels, and the same over the half target.
        let x0 = rect[0].floor().max(0.0) as u32;
        let y0 = rect[1].floor().max(0.0) as u32;
        let x1 = ((rect[0] + rect[2]).ceil().max(0.0) as u32).min(size.0);
        let y1 = ((rect[1] + rect[3]).ceil().max(0.0) as u32).min(size.1);
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let half_size = (size.0.div_ceil(2), size.1.div_ceil(2));
        // Cut to what the spheres' masks can reach: the rest is 1.
        let ([x0, y0, x1, y1], [hx0, hy0, hx1, hy1]) =
            scissors([x0, y0, x1, y1], view.screen_bounds(rect), half_size)?;

        let frame_pipes = frame_pipes.filter(|pipes| pipes.format == format);
        if frame_pipes.is_none() && self.pipes.as_ref().is_none_or(|p| p.format != format) {
            self.pipes = Some(Pipes::new(device, format, STOCK));
        }
        if self.half.as_ref().is_none_or(|h| h.size != half_size) {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("contact occlusion"),
                size: wgpu::Extent3d { width: half_size.0, height: half_size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: HALF_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            self.half = Some(Half { size: half_size, view: texture.create_view(&Default::default()) });
            // Every kept set binds the old half target.
            self.inputs.clear();
        }
        let pipes = frame_pipes.or(self.pipes.as_ref())?;
        let half = self.half.as_ref()?;
        let layouts = (pipes.occlusion_layout.clone(), pipes.apply_layout.clone());
        let at = self.inputs.iter().position(|k| k.depth == *depth_texture && k.half == half.view && k.layouts == layouts);
        let kept = match at {
            Some(at) => self.inputs.remove(at),
            None => {
                if self.inputs.len() >= KEPT_INPUTS {
                    self.inputs.remove(0);
                }
                inputs(device, depth_texture, &half.view, pipes)
            }
        };
        let (params, occlusion_group, apply_group) = (kept.params.clone(), kept.occlusion.clone(), kept.apply.clone());
        self.inputs.push(kept);
        let words = view.words(rect, half_size);
        let bytes: &[u8] = bytemuck::cast_slice(&words);
        let (src, src_at) = uploads.stage(device, queue, bytes);
        let len = bytes.len() as u64;
        let (occlusion, apply) = (pipes.occlusion.clone(), pipes.apply.clone());
        let (half_view, colour) = (half.view.clone(), colour.clone());
        Some(Box::new(move |encoder: &mut wgpu::CommandEncoder| {
            // The kept block is this view's for its two passes: written
            // in draw order, so another view of the submission reads its own.
            encoder.copy_buffer_to_buffer(&src, src_at, &params, 0, len);
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("contact occlusion"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &half_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: gfx::timing::pass_stamps("contact occlusion").render(),
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_scissor_rect(hx0, hy0, hx1 - hx0, hy1 - hy0);
                pass.set_pipeline(&occlusion);
                pass.set_bind_group(0, &occlusion_group, &[]);
                pass.draw(0..3, 0..1);
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("contact apply"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &colour,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: gfx::timing::pass_stamps("contact apply").render(),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
            pass.set_pipeline(&apply);
            pass.set_bind_group(0, &apply_group, &[]);
            pass.draw(0..3, 0..1);
        }))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use wgpu::util::DeviceExt;

    use super::*;
    use frame_scene::{RenderCamera, transform};

    pub(crate) const SIZE: (u32, u32) = (640, 480);
    pub(crate) const GREY: u8 = 200;

    pub(crate) fn camera() -> RenderCamera {
        RenderCamera {
            position: [-4.0, 0.0, 2.0],
            forward: [1.0, 0.0, -0.3],
            up: [0.0, 0.0, 1.0],
            fov: 1.0,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.1,
            far: 100.0,
        }
    }

    /// The invented box: one world unit on a side, standing on the plane
    /// z = 0, with its bounding sphere.
    const BOX_MIN: [f32; 3] = [-0.5, -0.5, 0.0];
    const BOX_MAX: [f32; 3] = [0.5, 0.5, 1.0];
    pub(crate) const SPHERE: ([f32; 3], f32) = ([0.0, 0.0, 0.5], 0.87);

    #[test]
    fn the_spheres_bounds_hold_every_surface_the_mask_reaches() {
        let c = camera();
        let rect = [10.0, 20.0, 640.0, 480.0];
        let view = ContactView::new(&c, [SPHERE, ([1.0, 2.0, 0.3], 0.4)]);
        let b = view.screen_bounds(rect).expect("bounded");
        assert!(b[0] < b[2] && b[1] < b[3]);
        let [xs, ys, dx, dy] = view.proj;
        for s in &view.spheres {
            let reach = 1.999 * s[3];
            for i in 0..24 {
                for j in 0..12 {
                    let (a, e) = (i as f32 / 24.0 * std::f32::consts::TAU, (j as f32 / 11.0 - 0.5) * std::f32::consts::PI);
                    let p = [s[0] + reach * e.cos() * a.cos(), s[1] + reach * e.cos() * a.sin(), s[2] + reach * e.sin()];
                    if -p[2] <= 0.0 {
                        continue;
                    }
                    let nx = xs * p[0] / -p[2] - dx;
                    let ny = ys * p[1] / -p[2] - dy;
                    let (sx, sy) = (rect[0] + (nx + 1.0) * 0.5 * rect[2], rect[1] + (1.0 - ny) * 0.5 * rect[3]);
                    assert!(sx >= b[0] && sx <= b[2] && sy >= b[1] && sy <= b[3], "{sx},{sy} outside {b:?}");
                }
            }
        }
        // A sphere that reaches the eye's plane, or none: the whole view.
        let eye = ContactView { spheres: vec![[0.0, 0.0, -1.0, 0.8]], ..view.clone() };
        assert_eq!(eye.screen_bounds(rect), None);
        assert_eq!(ContactView { spheres: vec![], ..view }.screen_bounds(rect), None);
    }

    #[test]
    fn the_scissors_cut_to_the_bounds_with_a_margin_and_stay_in_the_view() {
        let whole = [0, 0, 640, 480];
        let half = (320, 240);
        assert_eq!(scissors(whole, None, half), Some((whole, [0, 0, 320, 240])));
        let (apply, h) = scissors(whole, Some([100.5, 50.0, 200.2, 90.0]), half).unwrap();
        assert_eq!(apply, [96, 46, 205, 94]);
        assert_eq!(h, [48, 23, 103, 47]);
        let (apply, h) = scissors([8, 8, 630, 470], Some([-50.0, -50.0, 900.0, 900.0]), half).unwrap();
        assert_eq!(apply, [8, 8, 630, 470]);
        assert_eq!(h, [4, 4, 315, 235]);
        assert_eq!(scissors(whole, Some([700.0, 10.0, 800.0, 20.0]), half), None);
        assert_eq!(scissors(whole, Some([-80.0, 10.0, -20.0, 20.0]), half), None);
    }

    #[test]
    fn the_shader_validates() {
        let module = wgpu::naga::front::wgsl::parse_str(include_str!("contact_ao.wgsl")).unwrap();
        wgpu::naga::valid::Validator::new(wgpu::naga::valid::ValidationFlags::all(), wgpu::naga::valid::Capabilities::empty())
            .validate(&module)
            .unwrap();
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn contact_override_validates_both_passes_before_publication() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            eprintln!("no GPU here; skipping");
            return;
        };
        let format = crate::frame_graph::targets::COLOUR_FORMAT;
        let valid = STOCK.replace("vec4f(a, a, a, 1.0)", "vec4f(a * 0.9, a, a, 1.0)");
        assert!(Pipes::validate(&ctx.device, format, &valid).is_ok());
        assert!(Pipes::validate(&ctx.device, format, "invalid wgsl").is_err());

        // Only the apply pass binds the half-resolution texture. Its
        // incompatibility must reject the complete pair.
        let mismatched = STOCK.replace("@binding(2)", "@binding(7)");
        assert!(Pipes::validate(&ctx.device, format, &mismatched).is_err());

        // The pipeline also refuses a uniform larger than the host writes.
        let oversized = STOCK.replace("array<vec4f, 64>", "array<vec4f, 65>");
        assert!(Pipes::validate(&ctx.device, format, &oversized).is_err());
        assert!(Pipes::validate(&ctx.device, format, STOCK).is_ok());
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn contact_override_reverts_to_stock_while_validation_runs() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            eprintln!("no GPU here; skipping");
            return;
        };
        let format = crate::frame_graph::targets::COLOUR_FORMAT;
        let active = Arc::new(Pipes::validate(&ctx.device, format, STOCK).unwrap());
        let (release, waiting) = std::sync::mpsc::channel::<()>();
        let candidate = background::spawn("pending contact test", move || {
            let _ = waiting.recv();
            Err("superseded validation".into())
        }).unwrap();
        let mut ao = ContactAo {
            seen: 1,
            candidate: Some((1, candidate)),
            active: Some(active),
            ..ContactAo::default()
        };
        let reload = Reload {
            source: |seen| (seen < 2).then_some((2, None)),
            report: |request, result| request == 2 && result.is_ok(),
        };
        ao.apply_reload(&ctx.device, format, &reload);
        assert!(ao.active.is_none());
        assert_eq!(ao.seen, 2);
        let (_, job) = ao.candidate.take().expect("validation still running");
        assert!(!job.is_finished());
        release.send(()).unwrap();
        assert!(job.join().unwrap().is_err());
    }

    #[test]
    fn a_view_keeps_the_nearest_reachable_spheres_in_view_space() {
        let c = camera();
        let behind = ([-40.0, 0.0, 2.0], 1.0);
        let huge = ([0.0, 0.0, 0.0], BIGGEST_SPHERE + 1.0);
        let far_beyond = ([500.0, 0.0, 0.0], 1.0);
        let near = ([-2.0, 0.0, 2.0], 0.5);
        let farther = ([4.0, 0.0, 2.0], 0.5);
        let view = ContactView::new(&c, [farther, behind, huge, far_beyond, near]);
        assert_eq!(view.spheres.len(), 2, "behind, too large and past the far plane are dropped");
        assert!(-view.spheres[0][2] < -view.spheres[1][2], "nearest first");
        assert_eq!(view.spheres[0][3], 0.5);
        assert_eq!(view.far, 100.0);
        let p = c.projection();
        assert_eq!(view.proj, [p[0][0], p[1][1], p[2][0], p[2][1]]);

        let many = (0..100).map(|i| ([i as f32 * 0.01, 0.0, 2.0], 0.5)).collect::<Vec<_>>();
        assert_eq!(ContactView::new(&c, many).spheres.len(), MAX_SPHERES);
        assert_eq!(view.words([0.0; 4], (1, 1)).len(), FLOATS);
    }

    /// The camera's right, up and forward axes in the world.
    fn axes(c: &RenderCamera) -> ([f32; 3], [f32; 3], [f32; 3]) {
        let v = c.view();
        ([v[0][0], v[1][0], v[2][0]], [v[0][1], v[1][1], v[2][1]], [-v[0][2], -v[1][2], -v[2][2]])
    }

    /// Where the pixel's ray first meets the plane or the box: the view
    /// depth and the world point.
    pub(crate) fn cast(c: &RenderCamera, x: u32, y: u32) -> Option<(f32, [f32; 3])> {
        let p = c.projection();
        let (r, u, f) = axes(c);
        let ndc = (2.0 * (x as f32 + 0.5) / SIZE.0 as f32 - 1.0, 1.0 - 2.0 * (y as f32 + 0.5) / SIZE.1 as f32);
        let (ax, ay) = (ndc.0 / p[0][0], ndc.1 / p[1][1]);
        let dir: [f32; 3] = std::array::from_fn(|i| ax * r[i] + ay * u[i] + f[i]);
        let mut best: Option<f32> = None;
        if dir[2] < 0.0 {
            best = Some(-c.position[2] / dir[2]);
        }
        let (mut near, mut far) = (f32::MIN, f32::MAX);
        for i in 0..3 {
            if dir[i].abs() < 1e-9 {
                if c.position[i] < BOX_MIN[i] || c.position[i] > BOX_MAX[i] {
                    near = f32::MAX;
                }
                continue;
            }
            let (a, b) = ((BOX_MIN[i] - c.position[i]) / dir[i], (BOX_MAX[i] - c.position[i]) / dir[i]);
            near = near.max(a.min(b));
            far = far.min(a.max(b));
        }
        if near <= far && near > 0.0 && best.is_none_or(|t| near < t) {
            best = Some(near);
        }
        best.filter(|t| *t > 0.0 && *t < c.far).map(|t| (t, std::array::from_fn(|i| c.position[i] + t * dir[i])))
    }

    /// The scene's stored depth for each pixel, row by row: the view depth
    /// over the far plane, 1 where nothing is hit.
    pub(crate) fn depth_values(c: &RenderCamera) -> Vec<f32> {
        let mut values = Vec::with_capacity((SIZE.0 * SIZE.1) as usize);
        for y in 0..SIZE.1 {
            for x in 0..SIZE.0 {
                values.push(cast(c, x, y).map_or(1.0, |(t, _)| t / c.far));
            }
        }
        values
    }

    /// The scene's depth (a Depth24PlusStencil8 target, written as a
    /// fragment depth from the analytic cast) and a flat grey colour.
    fn scene(ctx: &gfx::GfxContext, c: &RenderCamera) -> (wgpu::Texture, wgpu::Texture) {
        let device = &ctx.device;
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("test depth"),
            size: wgpu::Extent3d { width: SIZE.0, height: SIZE.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth24PlusStencil8,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let colour = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("test colour"),
            size: wgpu::Extent3d { width: SIZE.0, height: SIZE.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let pixels = [GREY, GREY, GREY, 255].repeat((SIZE.0 * SIZE.1) as usize);
        ctx.queue.write_texture(
            colour.as_image_copy(),
            &pixels,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIZE.0 * 4), rows_per_image: Some(SIZE.1) },
            wgpu::Extent3d { width: SIZE.0, height: SIZE.1, depth_or_array_layers: 1 },
        );
        let values = depth_values(c);
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("test depth values"),
            contents: bytemuck::cast_slice(&values),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("test depth"),
            source: wgpu::ShaderSource::Wgsl(
                format!(
                    "struct Out {{ @builtin(frag_depth) d: f32 }}\n\
                     @group(0) @binding(0) var<storage, read> values: array<f32>;\n\
                     @vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {{\n\
                       let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));\n\
                       return vec4f(p * 2.0 - 1.0, 0.0, 1.0);\n\
                     }}\n\
                     @fragment fn fs(@builtin(position) p: vec4f) -> Out {{\n\
                       return Out(values[u32(p.y) * {}u + u32(p.x)]);\n\
                     }}",
                    SIZE.0
                )
                .into(),
            ),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("test depth"),
            layout: None,
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[],
            }),
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth24PlusStencil8,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("test depth"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let view = depth.create_view(&Default::default());
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test depth"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0), store: wgpu::StoreOp::Store }),
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        ctx.queue.submit([encoder.finish()]);
        (depth, colour)
    }

    /// An invented box on a plane: the plane darkens at the box's foot,
    /// and every plane pixel far from the box's sphere (a bare corner of
    /// the level) is untouched.
    #[test]
    fn a_box_darkens_the_plane_at_its_foot_and_leaves_a_bare_corner_alone() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            eprintln!("no wgpu adapter; skipping");
            return;
        };
        let c = camera();
        let (depth, colour) = scene(&ctx, &c);
        let before = gfx::readback::read_texture(&ctx, &colour, wgpu::TextureAspect::All, 4, SIZE);
        let view = ContactView::new(&c, [SPHERE]);
        assert_eq!(view.spheres.len(), 1);
        let mut ao = ContactAo::default();
        let arena = gfx::ring::UploadPool::default().begin();
        let commands = ao
            .encode(
                &ctx.device,
                &ctx.queue,
                &arena,
                &colour.create_view(&Default::default()),
                wgpu::TextureFormat::Rgba8Unorm,
                &depth.create_view(&Default::default()),
                SIZE,
                [0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32],
                &view,
            )
            .expect("commands");
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        commands(&mut encoder);
        let front = arena.upload_commands(&ctx.queue);
        ctx.queue.submit(front.into_iter().chain([encoder.finish()]));
        let after = gfx::readback::read_texture(&ctx, &colour, wgpu::TextureAspect::All, 4, SIZE);

        let at = |v: &[u8], x: u32, y: u32| v[((y * SIZE.0 + x) * 4) as usize];
        // The box's foot: a point of the plane a little in front of its
        // front face.
        let clip = transform(&c.view_projection(), [-0.6, 0.0, 0.0, 1.0]);
        let (fx, fy) = (
            ((clip[0] / clip[3] + 1.0) * 0.5 * SIZE.0 as f32) as u32,
            ((1.0 - clip[1] / clip[3]) * 0.5 * SIZE.1 as f32) as u32,
        );
        assert_eq!(at(&before, fx, fy), GREY);
        assert!(at(&after, fx, fy) < GREY - 12, "the foot is darkened: {} of {GREY}", at(&after, fx, fy));

        let (mut darkened, mut bare) = (0, 0);
        for y in 0..SIZE.1 {
            for x in 0..SIZE.0 {
                let (b, a) = (at(&before, x, y), at(&after, x, y));
                assert!(a <= b, "({x}, {y}) is lighter after: {a} over {b}");
                darkened += usize::from(a < b);
                let Some((_, p)) = cast(&c, x, y) else { continue };
                let d = (0..3).map(|i| (p[i] - SPHERE.0[i]).powi(2)).sum::<f32>().sqrt();
                if d > 2.0 * SPHERE.1 + 0.3 {
                    bare += 1;
                    assert_eq!(a, b, "({x}, {y}) is {d} from the box and is not touched");
                }
            }
        }
        assert!(darkened > 200, "only {darkened} pixels darken");
        assert!(bare > 10_000, "only {bare} pixels are far from the box");

        // The same depth again keeps its inputs: no buffer or group.
        let kept = ao.inputs[0].occlusion.clone();
        let again = ao.encode(
            &ctx.device, &ctx.queue, &gfx::ring::UploadPool::default().begin(), &colour.create_view(&Default::default()),
            wgpu::TextureFormat::Rgba8Unorm, &depth.create_view(&Default::default()), SIZE,
            [0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32], &view,
        );
        assert!(again.is_some());
        assert_eq!(ao.inputs.len(), 1, "one depth, one kept set");
        assert_eq!(ao.inputs[0].occlusion, kept, "no group for a kept depth");

        // With nothing masked, nothing changes.
        let (depth, colour) = scene(&ctx, &c);
        let empty = ContactView::new(&c, []);
        let arena = gfx::ring::UploadPool::default().begin();
        let commands = ao
            .encode(
                &ctx.device,
                &ctx.queue,
                &arena,
                &colour.create_view(&Default::default()),
                wgpu::TextureFormat::Rgba8Unorm,
                &depth.create_view(&Default::default()),
                SIZE,
                [0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32],
                &empty,
            )
            .expect("commands");
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        commands(&mut encoder);
        let front = arena.upload_commands(&ctx.queue);
        ctx.queue.submit(front.into_iter().chain([encoder.finish()]));
        assert_eq!(gfx::readback::read_texture(&ctx, &colour, wgpu::TextureAspect::All, 4, SIZE), before);
    }
}
