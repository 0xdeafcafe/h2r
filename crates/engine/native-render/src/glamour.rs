//! Glamour (docs/engine/native-render/post/glamour.md): a post layer on the
//! scene's colour, after the last game view's last op and before the HUD
//! and the UI, in the frame graph's own stage slot beside Edge
//! anti-aliasing ([`crate::smaa`]). It blooms bright highlights (sky,
//! glass glints, the sun's disc), adds a glare around the sun when the sun
//! is in view, rolls the highlights off with a shoulder so the added light
//! never clips flat, and grades with a mild contrast and saturation lift.
//!
//! It reads the Edge result or a copy of scene colour and writes the
//! scene. The walk's hashes do not move with it, and it
//! runs per eye on the eye's own targets and camera ([`Glamour::apply`]).
//!
//! It also gives the frame shape where retail's reads flat
//! (glamour.md, "Depth and contact"): a cavity term from the scene's
//! depth (creases darkened, ridges lifted, worked out at 1/4 size in the
//! bright pass and carried in the bloom level's alpha) and deeper object
//! shadows ([`shadow_strength`], `frame_graph::shadows`).
//!
//! Cost (estimates, about 0.5 ms a frame at 4x, per eye in stereo): bloom
//! works at 1/4 and 1/16 of the scene's size, so its six passes touch a
//! small share of the pixels. The full-size composite needs a scene copy
//! only when there is no Edge result. The cavity adds nine depth loads per 1/4 texel (about
//! half a load per pixel) and one alpha read in the composite. When
//! smoke blends over opaque depth, the cavity runs separately before
//! the smoke, reusing the same surfaces and leaving the grade late.

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use crate::frame_graph::targets::{COLOUR_FORMAT, Target};

/// Passes one application records: bright, two blurs, down, two blurs,
/// composite.
pub const PASSES: u64 = 7;

const CONTACT_PASSES: u64 = 4;

/// A grade samples the preceding Edge result or takes its own scene copy.
/// Early contact only needs depth and blends onto the scene in place.
pub(crate) enum Input<'a> {
    Scene,
    Smoothed(&'a wgpu::TextureView),
    Contact,
}

const BLOOM_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// What the layer is tuned to (docs/engine/native-render/post/glamour.md, "Tuning").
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
    /// The cavity term ([`cavity`]): how much a full crease darkens and a
    /// full ridge lifts the scene's colour.
    pub crease: f32,
    pub ridge: f32,
    /// The cavity's tap radius in world units, and how far (in radii) a
    /// tap's depth may step before the pair is a silhouette and dropped.
    pub cavity_radius: f32,
    pub cavity_reach: f32,
    /// Object shadows ([`shadow_strength`]): the caster's strength `s`
    /// becomes `1 - (1 - s)^(1 + shadow)`, never past `shadow_cap` and
    /// never under `s`.
    pub shadow: f32,
    pub shadow_cap: f32,
    /// The luma-only sharpen's strength (`glamour.wgsl`, `fs_composite`):
    /// the pixel's luma less its four neighbours' mean, times this, added
    /// to every channel. 0 draws none ([`Look::with`] turns it on).
    pub sharpen: f32,
}

impl Look {
    /// The look the Glamour row's On draws.
    pub const GLAMOUR: Look = Look {
        threshold: 0.72,
        knee: 0.2,
        near_gain: 0.35,
        far_gain: 0.45,
        shoulder: 0.78,
        contrast: 0.0,
        saturation: 1.0,
        glare: 0.55,
        glare_tint: [1.0, 0.82, 0.55],
        glare_radius: 0.22,
        sun: 0.35,
        glass: 1.2,
        crease: 0.45,
        ridge: 0.12,
        cavity_radius: 0.12,
        cavity_reach: 1.5,
        shadow: 0.8,
        shadow_cap: 0.85,
        sharpen: 0.0,
    };

    /// The sharpen's strength under the Sharpen row's On: mild, so a
    /// texture edge gains about a tenth of its contrast.
    pub const SHARPEN: f32 = 0.35;

    /// This look under the Sun Glare and Sharpen rows: no glare when
    /// `glare` is off, [`Self::SHARPEN`] when `sharpen` is on.
    pub fn with(self, glare: bool, sharpen: bool) -> Self {
        Self {
            glare: if glare { self.glare } else { 0.0 },
            sharpen: if sharpen { Self::SHARPEN } else { 0.0 },
            ..self
        }
    }
}

/// The shoulder, contrast and saturation of `glamour.wgsl`'s composite on
/// one colour already clamped to 0..1 (bloom and glare added): the WGSL
/// reads the same.
pub fn grade(look: &Look, c: [f32; 3]) -> [f32; 3] {
    let start = look.shoulder;
    let luma = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let c = c.map(|v| {
        let above = (v - start).max(0.0);
        (v.min(start) + (1.0 - start) * (1.0 - (-above / (1.0 - start)).exp())).clamp(0.0, 1.0)
    });
    let c = c.map(|v| {
        let s = v * v * (3.0 - 2.0 * v);
        v + (s - v) * look.contrast
    });
    let l = luma(c);
    c.map(|v| (l + (v - l) * look.saturation).clamp(0.0, 1.0))
}

/// What the cavity needs of the view drawn last: its far plane and how many
/// target pixels one world unit spans at view depth 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lens {
    pub far: f32,
    pub pixels_per_unit: f32,
}

impl Lens {
    /// `camera`'s lens on a view of `rect` (`x, y, width, height` in
    /// target texels); `None` for an unusable camera or an empty view.
    pub fn of(camera: &frame_scene::RenderCamera, rect: [f32; 4]) -> Option<Self> {
        let ys = camera.projection()[1][1];
        let lens = Self { far: camera.far, pixels_per_unit: ys * rect[3] * 0.5 };
        (camera.is_usable() && lens.pixels_per_unit.is_finite() && lens.pixels_per_unit > 0.0).then_some(lens)
    }
}

/// Below this many target pixels a cavity tap is noise: the term fades in
/// between it and twice it.
pub const CAVITY_MIN_PIXELS: f32 = 1.5;
/// The longest tap, in target pixels (the near first-person parts).
pub const CAVITY_MAX_PIXELS: f32 = 64.0;
/// A pair's gap, in tap radii, that counts as flat.
pub const CAVITY_DEAD: f32 = 0.05;
/// How far apart, in tap radii, a pair's own two taps may be in depth: a
/// plane at 45 degrees steps two, and more is a break between them
/// (`glamour.wgsl` `PAIR_STEP`).
pub const CAVITY_PAIR_STEP: f32 = 2.0;
/// How far, relative to the centre's stored depth, a neighbour's may differ
/// and still be blurred or upsampled with it (`glamour.wgsl`
/// `EDGE_TOLERANCE`).
pub const EDGE_TOLERANCE: f32 = 0.03;

/// The weight of a neighbour at stored depth `other` for a centre at
/// `centre` in the cavity's blur and upsample: 1 at the same depth, falling
/// to 0 at [`EDGE_TOLERANCE`] of the centre's, so the cavity does not run
/// across a depth break. `glamour.wgsl` `depth_weight` is the same.
pub fn depth_weight(centre: f32, other: f32) -> f32 {
    (1.0 - (other - centre).abs() / (centre.max(1e-4) * EDGE_TOLERANCE)).max(0.0)
}

/// The sharpened luma: `luma` plus its detail (less its neighbours' mean,
/// clamped to 0.12) times `strength`, held within the neighbourhood's own
/// `[lo, hi]` so an edge pixel is never pushed past its neighbours.
/// `glamour.wgsl`'s composite is the same.
pub fn sharpen_luma(luma: f32, around: f32, strength: f32, lo: f32, hi: f32) -> f32 {
    (luma + (luma - around).clamp(-0.12, 0.12) * strength).clamp(lo, hi)
}

/// The tap's length in target pixels for a surface at view depth `w`, and
/// how much of the term shows there (0 where the tap is under
/// [`CAVITY_MIN_PIXELS`]). The WGSL `cavity` reads the same.
pub fn cavity_tap(look: &Look, lens: &Lens, w: f32) -> (f32, f32) {
    let px = look.cavity_radius * lens.pixels_per_unit / w.max(1e-4);
    let t = ((px - CAVITY_MIN_PIXELS) / CAVITY_MIN_PIXELS).clamp(0.0, 1.0);
    (px.min(CAVITY_MAX_PIXELS), t * t * (3.0 - 2.0 * t))
}

/// The cavity at a surface of view depth `w` whose taps at `world` units
/// across the screen read the depths `pairs` (each tap and its opposite):
/// `(concave, convex)`, each the mean over the pairs kept, in `[0, 1]`.
///
/// A plane's `1/w` is linear across the screen, so the plane through a
/// pair is at the harmonic mean of its depths, and the surface's gap from
/// it (in tap radii) is the bend: nearer than the plane is convex (a
/// ridge), farther is concave (a crease, a foot on the floor, a body
/// against a wall). A pair that steps more than `reach` world units in
/// depth crosses a silhouette and is dropped, so nothing darkens around
/// an object standing far in front of what is behind it; so is a pair
/// whose own taps differ by more than [`CAVITY_PAIR_STEP`] radii.
pub fn cavity(w: f32, pairs: &[(f32, f32)], world: f32, reach: f32) -> (f32, f32) {
    let (mut concave, mut convex, mut kept) = (0.0, 0.0, 0.0);
    for &(a, b) in pairs {
        if !((a - w).abs() <= reach && (b - w).abs() <= reach && (a - b).abs() <= CAVITY_PAIR_STEP * world && a > 0.0 && b > 0.0) {
            continue;
        }
        let plane = 2.0 / (1.0 / a + 1.0 / b);
        let gap = (w - plane) / world;
        concave += (gap - CAVITY_DEAD).clamp(0.0, 1.0);
        convex += (-gap - CAVITY_DEAD).clamp(0.0, 1.0);
        kept += 1.0;
    }
    if kept == 0.0 { (0.0, 0.0) } else { (concave / kept, convex / kept) }
}

/// What the cavity multiplies the colour by.
pub fn cavity_shade(look: &Look, (concave, convex): (f32, f32), shown: f32) -> f32 {
    1.0 - look.crease * shown * concave + look.ridge * shown * convex
}

/// A caster's object-shadow strength under the Glamour row `on`: retail's
/// `strength` off; on, deepened towards 1 by [`Look::shadow`], capped at
/// [`Look::shadow_cap`] and never lighter than retail's.
pub fn shadow_strength(strength: f32, on: bool) -> f32 {
    let l = Look::GLAMOUR;
    if !on || !strength.is_finite() {
        return strength;
    }
    let s = strength.clamp(0.0, 1.0);
    let deep = 1.0 - (1.0 - s).powf(1.0 + l.shadow);
    deep.min(l.shadow_cap).max(s)
}

/// The block the shader reads (`glamour.wgsl`, `Params`): six vectors.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Params {
    /// Threshold, knee, the 1/4 level's gain, the 1/16 level's gain.
    pub bloom: [f32; 4],
    /// Shoulder start, contrast, saturation, glare gain.
    pub grade: [f32; 4],
    /// The sun's uv, minimum sky depth (zero disables glare), width over height.
    pub sun: [f32; 4],
    /// The glare's tint and radius.
    pub glare: [f32; 4],
    /// Crease, ridge, tap radius (world units), reach (radii).
    pub cavity: [f32; 4],
    /// Far plane, pixels per world unit at depth 1, 1 when the cavity
    /// draws, the sharpen's strength.
    pub lens: [f32; 4],
}

impl Params {
    /// The block for `look` on a target of `size`, the sun at `sun` (its uv
    /// on the target) when it is in front of the eye, and the cavity drawn
    /// through `lens` when there is one.
    pub fn new(look: &Look, size: (u32, u32), sun: Option<[f32; 2]>, lens: Option<Lens>) -> Self {
        let [r, g, b] = look.glare_tint;
        let (u, v, sky) = sun
            .filter(|uv| uv.iter().all(|&v| (0.0..1.0).contains(&v)))
            .map_or((0.5, 0.5, 0.0), |[u, v]| (u, v, crate::sky_draw::SKY_DEPTH));
        let shows = look.crease > 0.0 || look.ridge > 0.0;
        let lens = lens.filter(|_| shows).map_or([0.0; 4], |l| [l.far, l.pixels_per_unit, 1.0, 0.0]);
        let lens = [lens[0], lens[1], lens[2], look.sharpen];
        Self {
            bloom: [look.threshold, look.knee, look.near_gain, look.far_gain],
            grade: [look.shoulder, look.contrast, look.saturation, look.glare],
            sun: [u, v, sky, size.0.max(1) as f32 / size.1.max(1) as f32],
            glare: [r, g, b, look.glare_radius],
            cavity: [look.crease, look.ridge, look.cavity_radius, look.cavity_reach],
            lens,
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
/// With it, whether the sun is one the level's sky names (a Halo 3
/// level's, [`sky_sun`]).
static SUN: std::sync::Mutex<Option<([f32; 3], bool)>> = std::sync::Mutex::new(None);

/// Records the sun the frame drawing now has, not a sky's.
pub fn note_sun(to_sun: Option<[f32; 3]>) {
    *SUN.lock().unwrap_or_else(|e| e.into_inner()) = to_sun.map(|d| (d, false));
}

/// Notes the sun of the world being drawn, whatever the Lighting row
/// holds: the sky tag's direction `tag_to_sun` (`None` for a world with no
/// sun bake) through the live override `live` (`sun_live::direction`);
/// `sky` when it is the sun the level's sky names (Halo 3's). Returns what
/// it noted.
pub fn note_world_sun(tag_to_sun: Option<[f32; 3]>, sky: bool, live: impl FnOnce([f32; 3]) -> [f32; 3]) -> Option<[f32; 3]> {
    let to_sun = tag_to_sun.map(live);
    *SUN.lock().unwrap_or_else(|e| e.into_inner()) = to_sun.map(|d| (d, sky));
    to_sun
}

/// The sun noted for the frame drawing now.
pub fn sun() -> Option<[f32; 3]> {
    SUN.lock().unwrap_or_else(|e| e.into_inner()).map(|(d, _)| d)
}

/// The sun noted for the frame drawing now when it is the one the level's
/// sky names (a Halo 3 level's, docs/games/h3/dynamic-lighting.md, "The
/// sun"), which the clouds take under every Lighting value.
pub fn sky_sun() -> Option<[f32; 3]> {
    SUN.lock().unwrap_or_else(|e| e.into_inner()).and_then(|(d, sky)| sky.then_some(d))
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
    contact: wgpu::RenderPipeline,
    apply_contact: wgpu::RenderPipeline,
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
    /// What the depth slot binds when the scene has no depth: one texel.
    no_depth: wgpu::TextureView,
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
    gfx::texture_memory::GLAMOUR.create(device, &wgpu::TextureDescriptor {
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

/// Multiply the opaque RGB in place. The shader splits the factor between
/// source colour and alpha to preserve highlights on the unorm target.
fn contact_target() -> wgpu::ColorTargetState {
    wgpu::ColorTargetState {
        format: COLOUR_FORMAT,
        blend: Some(wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Dst,
                dst_factor: wgpu::BlendFactor::SrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::REPLACE,
        }),
        write_mask: wgpu::ColorWrites::COLOR,
    }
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
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Glamour"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |label: &str, entry: &str, target: wgpu::ColorTargetState| {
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
        let pipe = |label, entry, format: wgpu::TextureFormat| pipeline(label, entry, format.into());
        Self {
            contact: pipe("Glamour contact", "fs_contact", BLOOM_FORMAT),
            apply_contact: pipeline("Glamour apply contact", "fs_apply_contact", contact_target()),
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
            let no_depth = view(&texture(
                device,
                "Glamour no depth",
                (1, 1),
                wgpu::TextureFormat::Depth32Float,
                wgpu::TextureUsages::TEXTURE_BINDING,
            ));
            self.sized = Some(Sized { size, copy_view: view(&copy), copy, levels: [level(0), level(1)], no_depth });
        }
        self.sized.as_ref().expect("sized above")
    }

    /// Records the passes on `encoder`: `scene`'s colour grown, glared and
    /// graded in place from a copy of it, and shaped by the cavity of
    /// `depth` (the scene's W-buffer) seen through `lens`. With no depth of
    /// the scene's size or no lens the cavity is not drawn. Returns the
    /// passes recorded.
    #[allow(clippy::too_many_arguments)]
    pub fn apply(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        scene: &Target,
        depth: Option<&Target>,
        look: &Look,
        sun: Option<[f32; 2]>,
        lens: Option<Lens>,
    ) -> u64 {
        self.record(device, encoder, scene, depth, look, sun, lens, Input::Scene)
    }

    /// Shape the opaque background before a non-depth-writing particle pass.
    /// A zero return leaves the ordinary composite responsible for contact.
    pub(crate) fn contact(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        scene: &Target,
        depth: &Target,
        lens: Lens,
    ) -> u64 {
        self.record(device, encoder, scene, Some(depth), &Look::GLAMOUR, None, Some(lens), Input::Contact)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        scene: &Target,
        depth: Option<&Target>,
        look: &Look,
        sun: Option<[f32; 2]>,
        lens: Option<Lens>,
        input: Input<'_>,
    ) -> u64 {
        assert_eq!(scene.format, COLOUR_FORMAT, "glamour: the scene's colour is {:?}", scene.format);
        assert_eq!(scene.level, 0, "glamour: the scene's colour is mip level {}", scene.level);
        self.sized(device, scene.size);
        let sized = self.sized.as_ref().expect("sized above");
        let (contact, filler) = match input {
            Input::Contact => (true, &sized.copy_view),
            Input::Smoothed(view) => (false, view),
            Input::Scene => {
                encoder.copy_texture_to_texture(
                    scene.image_copy(),
                    sized.copy.as_image_copy(),
                    wgpu::Extent3d { width: scene.size.0, height: scene.size.1, depth_or_array_layers: 1 },
                );
                (false, &sized.copy_view)
            }
        };
        let depth_view = depth.filter(|d| d.format.has_depth_aspect() && d.size == scene.size && d.level == 0).map(|d| {
            d.texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some("Glamour depth"),
                aspect: wgpu::TextureAspect::DepthOnly,
                mip_level_count: Some(1),
                ..Default::default()
            })
        });
        let lens = lens.filter(|_| depth_view.is_some());
        let sun = sun.filter(|_| depth_view.is_some());
        if contact && lens.is_none() {
            return 0;
        }
        let depth_view = depth_view.as_ref().unwrap_or(&sized.no_depth);
        let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Glamour params"),
            contents: bytemuck::bytes_of(&Params::new(look, scene.size, sun, lens)),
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
                    wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(depth_view) },
                ],
            })
        };
        let mut pass = |label: &'static str, pipeline: &wgpu::RenderPipeline, group: &wgpu::BindGroup, to: &wgpu::TextureView, load| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: to,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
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
        let clear = wgpu::LoadOp::Clear(wgpu::Color::BLACK);
        let input = group(filler, near_tmp, far_tmp);
        if contact {
            pass("Glamour contact", &self.contact, &input, near, clear);
        } else {
            pass("Glamour bright", &self.bright, &input, near, clear);
        }
        pass("Glamour blur h", &self.blur_h, &group(near, filler, far_tmp), near_tmp, clear);
        pass("Glamour blur v", &self.blur_v, &group(near_tmp, filler, far_tmp), near, clear);
        if contact {
            pass("Glamour apply contact", &self.apply_contact, &group(filler, near, far_tmp), &scene.view, wgpu::LoadOp::Load);
            return CONTACT_PASSES;
        }
        pass("Glamour down", &self.down, &group(near, near_tmp, far_tmp), far, clear);
        pass("Glamour blur h", &self.blur_h, &group(far, filler, near_tmp), far_tmp, clear);
        pass("Glamour blur v", &self.blur_v, &group(far_tmp, filler, near_tmp), far, clear);
        pass("Glamour composite", &self.composite, &group(filler, near, far), &scene.view, clear);
        PASSES
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_background_contact_preserves_alpha_and_only_modulates_transmitted_light() {
        let target = contact_target();
        assert_eq!(target.write_mask, wgpu::ColorWrites::COLOR);
        let colour = target.blend.unwrap().color;
        assert_eq!(colour.src_factor, wgpu::BlendFactor::Dst);
        assert_eq!(colour.dst_factor, wgpu::BlendFactor::SrcAlpha);
        assert_eq!(colour.operation, wgpu::BlendOperation::Add);
        for shape in [0.55_f32, 1.0, 1.12] {
            let (background, smoke) = (0.4, 0.8);
            let shaded = background * (shape - 1.).max(0.) + background * shape.min(1.);
            assert!((shaded - background * shape).abs() < 1e-6);
            for opacity in [0., 0.5, 1.] {
                let shown = opacity * smoke + (1. - opacity) * shaded;
                assert!((shown - (opacity * smoke + (1. - opacity) * background * shape)).abs() < 1e-6);
                if opacity == 1. {
                    assert_eq!(shown, smoke);
                }
            }
        }
    }

    #[test]
    fn glamour_shader_validates() {
        let module = wgpu::naga::front::wgsl::parse_str(include_str!("glamour.wgsl")).unwrap();
        wgpu::naga::valid::Validator::new(wgpu::naga::valid::ValidationFlags::all(), wgpu::naga::valid::Capabilities::empty())
            .validate(&module)
            .unwrap();
    }

    #[test]
    fn the_block_is_six_vectors_the_shader_reads() {
        assert_eq!(std::mem::size_of::<Params>(), 96);
        let p = Params::new(&Look::GLAMOUR, (1920, 1080), Some([0.25, 0.1]), None);
        assert_eq!(p.bloom, [0.72, 0.2, 0.35, 0.45]);
        assert_eq!(p.sun[..3], [0.25, 0.1, crate::sky_draw::SKY_DEPTH]);
        for uv in [[-0.01, 0.5], [0.5, 1.0], [f32::NAN, 0.0]] {
            assert_eq!(Params::new(&Look::GLAMOUR, (8, 8), Some(uv), None).sun[2], 0.);
        }
        assert!((p.sun[3] - 16.0 / 9.0).abs() < 1e-6);
        assert_eq!(Params::new(&Look::GLAMOUR, (1, 1), None, None).sun[2], 0.0, "no sun, no glare");
        assert_eq!(Params::new(&Look::GLAMOUR, (0, 0), None, None).sun[3], 1.0, "an empty target does not divide by zero");
        assert_eq!(p.lens[2], 0.0, "no lens, no cavity");
        let lens = Lens { far: 1024.0, pixels_per_unit: 800.0 };
        let p = Params::new(&Look::GLAMOUR, (1920, 1080), None, Some(lens));
        assert_eq!(p.lens, [1024.0, 800.0, 1.0, 0.0]);
        let l = Look::GLAMOUR;
        assert_eq!(p.cavity, [l.crease, l.ridge, l.cavity_radius, l.cavity_reach]);
        let flat = Look { crease: 0.0, ridge: 0.0, ..l };
        assert_eq!(Params::new(&flat, (8, 8), None, Some(lens)).lens[2], 0.0, "a look with no cavity draws none");
    }

    #[test]
    fn a_lens_is_the_projections_vertical_scale_over_half_the_view() {
        let c = frame_scene::RenderCamera {
            position: [-4.0, 0.0, 2.0],
            forward: [1.0, 0.0, -0.3],
            up: [0.0, 0.0, 1.0],
            fov: 1.0,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.1,
            far: 100.0,
        };
        let ys = c.projection()[1][1];
        let lens = Lens::of(&c, [0.0, 60.0, 1280.0, 720.0]).unwrap();
        assert!((lens.pixels_per_unit - ys * 360.0).abs() < 1e-3);
        assert_eq!(lens.far, c.far);
        assert_eq!(Lens::of(&c, [0.0, 0.0, 0.0, 0.0]), None, "an empty view");
        assert_eq!(Lens::of(&frame_scene::RenderCamera { far: 0.0, ..c }, [0.0, 0.0, 8.0, 8.0]), None, "an unusable camera");
    }

    /// Depths along a screen line of a plane: `1/w` linear in the pixel.
    fn plane(a: f32, b: f32, x: f32) -> f32 {
        1.0 / (a + b * x)
    }

    #[test]
    fn a_plane_has_no_cavity_however_steep() {
        for (a, b) in [(0.1, 0.0), (0.1, 0.002), (0.1, -0.004), (0.02, 0.0009)] {
            let w = plane(a, b, 0.0);
            let pairs: Vec<(f32, f32)> = [4.0, 9.0, 16.0, 30.0].iter().map(|&r| (plane(a, b, r), plane(a, b, -r))).collect();
            assert_eq!(cavity(w, &pairs, 0.1, 1e6), (0.0, 0.0), "plane {a} {b}");
        }
    }

    #[test]
    fn a_crease_darkens_a_ridge_lifts_and_a_silhouette_is_dropped() {
        let l = Look::GLAMOUR;
        // A floor meeting a wall: one tap nearer on the floor, the other on the wall.
        let crease = cavity(10.0, &[(9.8, 10.0)], 0.2, 0.6);
        assert!(crease.0 > 0.3 && crease.1 == 0.0, "{crease:?}");
        let shade = cavity_shade(&l, crease, 1.0);
        assert!(shade < 1.0 && shade > 1.0 - l.crease, "{shade}");
        // A box's edge: the tap over its top is farther.
        let ridge = cavity(10.0, &[(10.2, 10.0)], 0.2, 0.6);
        assert!(ridge.1 > 0.3 && ridge.0 == 0.0, "{ridge:?}");
        assert!(cavity_shade(&l, ridge, 1.0) > 1.0 && cavity_shade(&l, ridge, 1.0) <= 1.0 + l.ridge);
        // A body far in front of a wall: the pair crosses its silhouette.
        assert_eq!(cavity(10.0, &[(30.0, 10.0)], 0.2, 0.6), (0.0, 0.0));
        // The kept pairs are averaged; the dropped ones do not dilute them.
        assert_eq!(cavity(10.0, &[(9.8, 10.0), (30.0, 10.0)], 0.2, 0.6), crease);
        // Taps either side of a break, each within reach: no plane.
        assert_eq!(cavity(10.0, &[(10.6, 9.4)], 0.2, 6.0), (0.0, 0.0));
        assert_ne!(cavity(10.0, &[(10.0, 9.7)], 0.2, 6.0), (0.0, 0.0), "a slope's pair under the step stays");
        // A bend under the dead band is flat.
        assert_eq!(cavity(10.0, &[(9.999, 10.0)], 0.2, 0.6), (0.0, 0.0));
        assert_eq!(cavity_shade(&l, (0.0, 0.0), 1.0), 1.0);
        assert_eq!(cavity_shade(&l, crease, 0.0), 1.0, "nothing where the tap is too short to see");
    }

    #[test]
    fn an_isolated_quarter_texel_keeps_its_own_contact_when_all_neighbours_fail() {
        // 1080p, quarter row 99. Two evaluation orders on the same UV
        // can pick different depth rows even for a nominal zero offset.
        let centre = 99.5_f32;
        let reciprocal = 1.0_f32 / 270.;
        let a = ((centre * reciprocal) * 1080.) as u32;
        let b = (centre * (reciprocal * 1080.)) as u32;
        assert_eq!((a, b), (397, 398));
        let pixel = |row: u32, height: u32| (row * 4 + 2).min(height - 1);
        assert_eq!(pixel(99, 1080), b);
        assert_eq!(pixel(415, 1662), 1661);
        let centre_weight = 0.22702703;
        for (own, other) in [(0.1, 0.25), (0.25, 0.1)] {
            assert_eq!(depth_weight(own, other), 0.);
            for contact in [0.55, 1., 1.12] {
                let mut sum = centre_weight * contact;
                let mut weight = centre_weight;
                for k in [0.31621623, 0.31621623, 0.07027027, 0.07027027] {
                    let tap = k * depth_weight(own, 0.4);
                    sum += tap;
                    weight += tap;
                }
                assert!((sum / weight - contact).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn the_cavity_smooths_only_across_one_surface() {
        assert_eq!(depth_weight(0.5, 0.5), 1.0);
        assert!(depth_weight(0.5, 0.505) > 0.6, "a slope's neighbour counts");
        assert_eq!(depth_weight(0.5, 0.6), 0.0, "a rock against what is behind it does not");
        assert_eq!(depth_weight(0.5, 1.0), 0.0, "nor the sky");
        assert_eq!(depth_weight(0.0, 0.0), 1.0, "a zero depth does not divide by zero");
    }

    #[test]
    fn sharpen_never_pushes_an_edge_pixel_past_its_neighbours() {
        // The darkest pixel of a rim: its neighbours are brighter, so the
        // unbounded sharpen would go darker still.
        let dark = sharpen_luma(0.1, 0.4, 2.0, 0.1, 0.8);
        assert_eq!(dark, 0.1, "held at the neighbourhood's minimum");
        assert_eq!(sharpen_luma(0.8, 0.4, 2.0, 0.1, 0.8), 0.8, "and its maximum");
        // Mid-ramp detail still sharpens.
        assert!(sharpen_luma(0.5, 0.45, 1.0, 0.1, 0.8) > 0.5);
        assert_eq!(sharpen_luma(0.5, 0.5, 1.0, 0.1, 0.8), 0.5, "flat is flat");
    }

    #[test]
    fn the_tap_fades_out_with_distance_and_is_capped_near() {
        let l = Look::GLAMOUR;
        let lens = Lens { far: 1024.0, pixels_per_unit: 1000.0 };
        let (px, shown) = cavity_tap(&l, &lens, 10.0);
        assert!((px - 12.0).abs() < 1e-4 && shown == 1.0, "{px} {shown}");
        assert_eq!(cavity_tap(&l, &lens, 0.01).0, CAVITY_MAX_PIXELS, "the first person's parts");
        assert_eq!(cavity_tap(&l, &lens, 200.0).1, 0.0, "under 1.5 pixels: nothing");
        let mid = cavity_tap(&l, &lens, l.cavity_radius * 1000.0 / 2.25).1;
        assert!((mid - 0.5).abs() < 1e-4, "half way through the fade: {mid}");
    }

    #[test]
    fn glamour_deepens_object_shadows_within_the_cap_and_off_is_retail() {
        let cap = Look::GLAMOUR.shadow_cap;
        for s in [0.0, 0.1, 0.3, 0.5, 0.84, 0.9, 1.0] {
            assert_eq!(shadow_strength(s, false), s, "off is retail's");
            let on = shadow_strength(s, true);
            assert!(on >= s && on <= cap.max(s), "{s} -> {on}");
        }
        assert_eq!(shadow_strength(0.0, true), 0.0, "no shadow stays none");
        assert!(shadow_strength(0.3, true) > 0.45, "a retail shadow reads darker: {}", shadow_strength(0.3, true));
        let mut last = 0.0;
        for i in 0..=100 {
            let on = shadow_strength(i as f32 / 100.0, true);
            assert!(on >= last, "monotone at {i}");
            last = on;
        }
        assert!(shadow_strength(f32::NAN, true).is_nan(), "a NaN is retail's to refuse");
    }

    #[test]
    fn the_grade_is_retails_below_the_shoulder() {
        let l = Look::GLAMOUR;
        assert_eq!((l.contrast, l.saturation), (0.0, 1.0), "toned to retail: no S curve, no saturation lift");
        // A mid-grey ramp (below the shoulder) and a grey one past it,
        // with no bloom, glare or cavity, is returned unchanged.
        for i in 0..=70 {
            let v = i as f32 / 100.0;
            let out = grade(&l, [v, v, v]);
            assert!(out.iter().all(|o| (o - v).abs() < 1e-6), "{v}: {out:?}");
            let tint = grade(&l, [v, v * 0.5, v * 0.25]);
            assert!(tint.iter().zip([v, v * 0.5, v * 0.25]).all(|(o, e)| (o - e).abs() < 1e-5), "{v}: {tint:?}");
        }
        // Past the shoulder it only rolls the highlight off.
        let hot = grade(&l, [1.0, 1.0, 1.0]);
        assert!(hot[0] < 1.0 && hot[0] > l.shoulder);
    }

    #[test]
    fn the_glare_and_sharpen_rows_set_the_look() {
        let l = Look::GLAMOUR;
        assert_eq!(l.sharpen, 0.0);
        assert!(l.glare > 0.0, "the glare is the look's own, on");
        assert_eq!(l.with(true, true).sharpen, Look::SHARPEN);
        assert_eq!((l.with(false, false).glare, l.with(false, false).sharpen), (0.0, 0.0));
        assert_eq!(l.with(true, false).glare, l.glare);
        let p = Params::new(&l.with(false, true), (1920, 1080), Some([0.5, 0.5]), None);
        assert_eq!(p.grade[3], 0.0, "no glare gain with Sun Glare off");
        assert_eq!(p.lens[3], Look::SHARPEN);
        assert_eq!(Params::new(&l, (8, 8), None, None).lens[3], 0.0);
    }

    #[test]
    fn the_look_is_a_mild_grade() {
        let l = Look::GLAMOUR;
        assert!(0.0 < l.threshold && l.threshold < 1.0 && l.shoulder < 1.0 && l.shoulder > l.threshold - l.knee);
        assert!((0.0..=0.5).contains(&l.contrast) && (1.0..=1.3).contains(&l.saturation));
        assert!(l.near_gain + l.far_gain < 1.0 && l.glare <= 1.0);
        assert!((0.0..=0.6).contains(&l.crease) && (0.0..=0.25).contains(&l.ridge), "shape, not ink");
        assert!(l.shadow_cap < 1.0);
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
        let up = sun_uv(&c, [std::f32::consts::FRAC_1_SQRT_2, 0.0, std::f32::consts::FRAC_1_SQRT_2]).unwrap();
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

    /// A world's sun is its sky tag's through the live override; a world
    /// with none notes none (it is not the clouds' fallback).
    #[test]
    fn a_worlds_sun_is_the_tags_through_the_live_override() {
        let tag = [1.0, 0.0, 0.0];
        assert_eq!(note_world_sun(Some(tag), false, |t| t), Some(tag));
        assert_eq!(note_world_sun(Some(tag), false, |_| [0.0, 0.0, 1.0]), Some([0.0, 0.0, 1.0]));
        assert_eq!(note_world_sun(None, true, |_| unreachable!("no tag, no override")), None);
    }

    /// One test, as the noted sun is the process's: the last noted wins, a
    /// sky's sun reads as the sky's until a sun that is not one is noted.
    #[test]
    fn the_noted_sun_is_the_last_one_and_can_be_cleared() {
        note_sun(Some([0.0, 0.0, 1.0]));
        assert_eq!(sun(), Some([0.0, 0.0, 1.0]));
        assert_eq!(sky_sun(), None, "a bake's sun is not the sky's");
        let sky = [0.641, 0.299, 0.707];
        note_world_sun(Some(sky), true, |t| t);
        assert_eq!((sun(), sky_sun()), (Some(sky), Some(sky)));
        note_sun(None);
        assert_eq!((sun(), sky_sun()), (None, None));
    }
}
