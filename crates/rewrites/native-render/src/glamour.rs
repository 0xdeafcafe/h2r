//! Glamour (docs/rewrites/native-render/post/glamour.md): a post layer on the
//! scene's colour, after the last game view's last op and before the HUD
//! and the UI, in the frame graph's own stage slot beside Edge
//! anti-aliasing ([`crate::smaa`]). It blooms bright highlights (sky,
//! glass glints, the sun's disc), adds a glare around the sun when the sun
//! is in view, rolls the highlights off with a shoulder so the added light
//! never clips flat, and grades with a mild contrast and saturation lift.
//!
//! It reads and writes pixels only (a copy of the scene's colour is read,
//! the scene is written), so the walk's hashes do not move with it, and it
//! runs per eye on the eye's own targets and camera ([`Glamour::apply`]).
//!
//! Cost (estimates, about 0.5 ms a frame at 4x, per eye in stereo): bloom
//! works at 1/4 and 1/16 of the scene's size, so its six passes touch a
//! small share of the pixels; the full-size work is the scene copy and one
//! composite pass.

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use crate::frame_graph::targets::{COLOUR_FORMAT, Target};

/// Passes one application records: bright, two blurs, down, two blurs,
/// composite.
pub const PASSES: u64 = 7;

const BLOOM_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// What the layer is tuned to (docs/rewrites/native-render/post/glamour.md, "Tuning").
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// The luma above which a pixel blooms, and the width of the knee below it.
    pub threshold: f32,
    pub knee: f32,
    /// What the 1/4 and the 1/16 levels add back.
    pub near_gain: f32,
    pub far_gain: f32,
    /// Where the highlight shoulder starts (below it the colour is unchanged).
    pub shoulder: f32,
    /// How far the S curve is blended in, and the saturation about luma.
    pub contrast: f32,
    pub saturation: f32,
    /// The sun glare's strength, its warm tint and its radius (of the height).
    pub glare: f32,
    pub glare_tint: [f32; 3],
    pub glare_radius: f32,
    /// The Dynamic sun's boost (`SunBlock::light.w`): its direct light is
    /// scaled by `1 + sun` and warmed ([`crate::sun_world::SunBlock::boosted`]).
    pub sun: f32,
    /// The glass boost (`shaders::psh::ssr::March::glass`): a cube
    /// reflection in the env-map layer is scaled by `1 + glass * F`.
    pub glass: f32,
}

impl Look {
    /// The look the Glamour row's On draws.
    pub const GLAMOUR: Look = Look {
        threshold: 0.72,
        knee: 0.2,
        near_gain: 0.35,
        far_gain: 0.45,
        shoulder: 0.78,
        contrast: 0.18,
        saturation: 1.12,
        glare: 0.55,
        glare_tint: [1.0, 0.82, 0.55],
        glare_radius: 0.22,
        sun: 0.35,
        glass: 1.2,
    };
}

/// The block the shader reads (`glamour.wgsl`, `Params`): four vectors.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Params {
    /// Threshold, knee, the 1/4 level's gain, the 1/16 level's gain.
    pub bloom: [f32; 4],
    /// Shoulder start, contrast, saturation, glare gain.
    pub grade: [f32; 4],
    /// The sun's uv, 1 when the sun is ahead of the eye, width over height.
    pub sun: [f32; 4],
    /// The glare's tint and radius.
    pub glare: [f32; 4],
}

impl Params {
    /// The block for `look` on a target of `size`, the sun at `sun` (its uv
    /// on the target) when it is in front of the eye.
    pub fn new(look: &Look, size: (u32, u32), sun: Option<[f32; 2]>) -> Self {
        let [r, g, b] = look.glare_tint;
        let (u, v, ahead) = sun.map_or((0.5, 0.5, 0.0), |[u, v]| (u, v, 1.0));
        Self {
            bloom: [look.threshold, look.knee, look.near_gain, look.far_gain],
            grade: [look.shoulder, look.contrast, look.saturation, look.glare],
            sun: [u, v, ahead, size.0.max(1) as f32 / size.1.max(1) as f32],
            glare: [r, g, b, look.glare_radius],
        }
    }
}

/// Whether the walk drawing now is Glamour's, noted at its start
/// ([`note_enabled`]) for the stages that boost the sun and the glass
/// (the row off is retail's block and view, bit for bit).
static ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Records whether the walk drawing now has the Glamour row on.
pub fn note_enabled(on: bool) {
    ENABLED.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// The sun boost of the walk drawing now: [`Look::GLAMOUR`]'s, or 0.
pub fn sun_boost() -> f32 {
    boost_of(ENABLED.load(std::sync::atomic::Ordering::Relaxed), Look::GLAMOUR.sun)
}

/// The glass boost for the Glamour row `on`: [`Look::GLAMOUR`]'s, or 0.
pub fn glass_boost(on: bool) -> f32 {
    boost_of(on, Look::GLAMOUR.glass)
}

fn boost_of(on: bool, gain: f32) -> f32 {
    if on { gain } else { 0.0 }
}

/// The unit vector towards the sun of the world being drawn, noted by the
/// sun's frame (`gpu::sun_frame`) and `None` for a world with no sun. The
/// direction is the world's, not the eye's: each eye projects it.
static SUN: std::sync::Mutex<Option<[f32; 3]>> = std::sync::Mutex::new(None);

/// Records the sun the frame drawing now has.
pub fn note_sun(to_sun: Option<[f32; 3]>) {
    *SUN.lock().unwrap_or_else(|e| e.into_inner()) = to_sun;
}

/// The sun noted for the frame drawing now.
pub fn sun() -> Option<[f32; 3]> {
    *SUN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Where the sun, a point at infinity towards `to_sun`, lies on a view whose
/// clip rows are `constants` (`c[0]`, `c[1]` and `c[3]`: clip x, y and w, as
/// `sun_world::SunBlock::new` reads them): its uv on the target, y down.
/// `None` when the sun is behind the eye or far off the screen (its glare
/// reaches a quarter of a screen past the edge).
pub fn sun_uv(constants: &[[f32; 4]], to_sun: [f32; 3]) -> Option<[f32; 2]> {
    let dot = |row: [f32; 4]| row[0] * to_sun[0] + row[1] * to_sun[1] + row[2] * to_sun[2];
    let (x, y, w) = (dot(*constants.first()?), dot(*constants.get(1)?), dot(*constants.get(3)?));
    if !(w.is_finite() && w > 1e-6 && x.is_finite() && y.is_finite()) {
        return None;
    }
    let uv = [0.5 + 0.5 * x / w, 0.5 - 0.5 * y / w];
    uv.iter().all(|c| (-0.25..=1.25).contains(c)).then_some(uv)
}

/// The size of bloom level `level` (0: 1/4, 1: 1/16) of a `size` target.
pub fn level_size(size: (u32, u32), level: u32) -> (u32, u32) {
    let quarter = |n: u32| n.max(1).div_ceil(4);
    let first = (quarter(size.0), quarter(size.1));
    if level == 0 { first } else { (quarter(first.0), quarter(first.1)) }
}

/// The pipelines, made once, and the textures of the size last drawn.
pub struct Glamour {
    layout: wgpu::BindGroupLayout,
    bright: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    blur_h: wgpu::RenderPipeline,
    blur_v: wgpu::RenderPipeline,
    composite: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    sized: Option<Sized>,
}

/// What depends on the scene's size.
struct Sized {
    size: (u32, u32),
    copy: wgpu::Texture,
    copy_view: wgpu::TextureView,
    /// Per level: the level's texture and the scratch of its blur.
    levels: [[wgpu::TextureView; 2]; 2],
}

fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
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

fn texture(device: &wgpu::Device, label: &str, size: (u32, u32), format: wgpu::TextureFormat, usage: wgpu::TextureUsages) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size.0.max(1), height: size.1.max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

impl Glamour {
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Glamour"),
            source: wgpu::ShaderSource::Wgsl(include_str!("glamour.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Glamour inputs"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                texture_entry(2),
                texture_entry(3),
                texture_entry(4),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Glamour"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipe = |label: &str, entry: &str, format: wgpu::TextureFormat| {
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
                    targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            bright: pipe("Glamour bright", "fs_bright", BLOOM_FORMAT),
            down: pipe("Glamour down", "fs_down", BLOOM_FORMAT),
            blur_h: pipe("Glamour blur h", "fs_blur_h", BLOOM_FORMAT),
            blur_v: pipe("Glamour blur v", "fs_blur_v", BLOOM_FORMAT),
            composite: pipe("Glamour composite", "fs_composite", COLOUR_FORMAT),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Glamour"),
                min_filter: wgpu::FilterMode::Linear,
                mag_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            layout,
            sized: None,
        }
    }

    fn sized(&mut self, device: &wgpu::Device, size: (u32, u32)) -> &Sized {
        if self.sized.as_ref().is_none_or(|s| s.size != size) {
            let attachment = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
            let view = |t: &wgpu::Texture| t.create_view(&Default::default());
            let copy = texture(
                device,
                "Glamour scene copy",
                size,
                COLOUR_FORMAT,
                wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            );
            let level = |n: u32| {
                let at = level_size(size, n);
                [
                    view(&texture(device, "Glamour bloom", at, BLOOM_FORMAT, attachment)),
                    view(&texture(device, "Glamour bloom scratch", at, BLOOM_FORMAT, attachment)),
                ]
            };
            self.sized = Some(Sized { size, copy_view: view(&copy), copy, levels: [level(0), level(1)] });
        }
        self.sized.as_ref().expect("sized above")
    }

    /// Records the passes on `encoder`: `scene`'s colour grown, glared and
    /// graded in place from a copy of it. Returns the passes recorded.
    pub fn apply(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        scene: &Target,
        look: &Look,
        sun: Option<[f32; 2]>,
    ) -> u64 {
        assert_eq!(scene.format, COLOUR_FORMAT, "glamour: the scene's colour is {:?}", scene.format);
        assert_eq!(scene.level, 0, "glamour: the scene's colour is mip level {}", scene.level);
        self.sized(device, scene.size);
        let sized = self.sized.as_ref().expect("sized above");
        encoder.copy_texture_to_texture(
            scene.image_copy(),
            sized.copy.as_image_copy(),
            wgpu::Extent3d { width: scene.size.0, height: scene.size.1, depth_or_array_layers: 1 },
        );
        let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Glamour params"),
            contents: bytemuck::bytes_of(&Params::new(look, scene.size, sun)),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let group = |a: &wgpu::TextureView, b: &wgpu::TextureView, c: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Glamour inputs"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: params.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(a) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(b) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(c) },
                ],
            })
        };
        let mut pass = |label: &'static str, pipeline: &wgpu::RenderPipeline, group: &wgpu::BindGroup, to: &wgpu::TextureView| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: to,
                    depth_slice: None,
                    resolve_target: None,
                    // Every pass covers its target.
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: gfx::timing::pass_stamps(label).render(),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        };
        // A pass binds three textures and writes a fourth; the slots it
        // does not read hold one that is not its target.
        let [[near, near_tmp], [far, far_tmp]] = &sized.levels;
        let filler = &sized.copy_view;
        pass("Glamour bright", &self.bright, &group(filler, near_tmp, far_tmp), near);
        pass("Glamour blur h", &self.blur_h, &group(near, filler, far_tmp), near_tmp);
        pass("Glamour blur v", &self.blur_v, &group(near_tmp, filler, far_tmp), near);
        pass("Glamour down", &self.down, &group(near, near_tmp, far_tmp), far);
        pass("Glamour blur h", &self.blur_h, &group(far, filler, near_tmp), far_tmp);
        pass("Glamour blur v", &self.blur_v, &group(far_tmp, filler, near_tmp), far);
        pass("Glamour composite", &self.composite, &group(filler, near, far), &scene.view);
        PASSES
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glamour_shader_validates() {
        let module = wgpu::naga::front::wgsl::parse_str(include_str!("glamour.wgsl")).unwrap();
        wgpu::naga::valid::Validator::new(wgpu::naga::valid::ValidationFlags::all(), wgpu::naga::valid::Capabilities::empty())
            .validate(&module)
            .unwrap();
    }

    #[test]
    fn the_block_is_four_vectors_the_shader_reads() {
        assert_eq!(std::mem::size_of::<Params>(), 64);
        let p = Params::new(&Look::GLAMOUR, (1920, 1080), Some([0.25, 0.1]));
        assert_eq!(p.bloom, [0.72, 0.2, 0.35, 0.45]);
        assert_eq!(p.sun[..3], [0.25, 0.1, 1.0]);
        assert!((p.sun[3] - 16.0 / 9.0).abs() < 1e-6);
        assert_eq!(Params::new(&Look::GLAMOUR, (1, 1), None).sun[2], 0.0, "no sun, no glare");
        assert_eq!(Params::new(&Look::GLAMOUR, (0, 0), None).sun[3], 1.0, "an empty target does not divide by zero");
    }

    #[test]
    fn the_look_is_a_mild_grade() {
        let l = Look::GLAMOUR;
        assert!(0.0 < l.threshold && l.threshold < 1.0 && l.shoulder < 1.0 && l.shoulder > l.threshold - l.knee);
        assert!((0.0..=0.5).contains(&l.contrast) && (1.0..=1.3).contains(&l.saturation));
        assert!(l.near_gain + l.far_gain < 1.0 && l.glare <= 1.0);
    }

    #[test]
    fn the_sun_and_glass_boosts_are_zero_unless_the_row_is_on() {
        assert_eq!(glass_boost(false), 0.0, "off is retail's view");
        assert_eq!(glass_boost(true), Look::GLAMOUR.glass);
        note_enabled(false);
        assert_eq!(sun_boost(), 0.0, "off is retail's block");
        note_enabled(true);
        assert_eq!(sun_boost(), Look::GLAMOUR.sun);
        note_enabled(false);
        let l = Look::GLAMOUR;
        assert!((0.0..=1.0).contains(&l.sun) && (0.0..=3.0).contains(&l.glass), "a boost, not a rewrite");
    }

    /// A camera looking down +x with a 90 degree lens: clip x from -y, clip y
    /// from z, clip w from x.
    fn forward() -> [[f32; 4]; 4] {
        [[0.0, -1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0; 4], [1.0, 0.0, 0.0, 0.0]]
    }

    #[test]
    fn the_sun_ahead_lands_on_the_screen_and_one_behind_is_none() {
        let c = forward();
        assert_eq!(sun_uv(&c, [1.0, 0.0, 0.0]), Some([0.5, 0.5]), "dead ahead is the centre");
        let up = sun_uv(&c, [0.7071, 0.0, 0.7071]).unwrap();
        assert!((up[0] - 0.5).abs() < 1e-5 && up[1].abs() < 1e-3, "45 degrees up is the top edge: {up:?}");
        assert_eq!(sun_uv(&c, [-1.0, 0.0, 0.0]), None, "behind the eye");
        assert_eq!(sun_uv(&c, [0.1, 0.0, 1.0]), None, "far off the top");
        assert_eq!(sun_uv(&c[..2], [1.0, 0.0, 0.0]), None, "no w row");
    }

    #[test]
    fn levels_round_up_to_a_quarter() {
        assert_eq!(level_size((1920, 1080), 0), (480, 270));
        assert_eq!(level_size((1920, 1080), 1), (120, 68));
        assert_eq!(level_size((3, 1), 0), (1, 1));
        assert_eq!(level_size((0, 0), 1), (1, 1));
    }

    #[test]
    fn the_noted_sun_is_the_last_one_and_can_be_cleared() {
        note_sun(Some([0.0, 0.0, 1.0]));
        assert_eq!(sun(), Some([0.0, 0.0, 1.0]));
        note_sun(None);
        assert_eq!(sun(), None);
    }
}
