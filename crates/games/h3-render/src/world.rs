//! The Halo 3 family's binding to the world pass: a level's stored Halo 3
//! shaders as [`H3World`], held by `program::ProgramSet` beside the
//! translated programs and the Halo 1 looks (docs/games/h3/materials.md,
//! "In the world pass"). A batch of a Halo 3 material takes the family's
//! pipeline, the view block at group 0 (Halo 1's, `h1/view.wgsl`) and its
//! own group at 1: the uniform, the base, detail and bump maps, the four
//! SH layers of its bundle page and two samplers. A blended material's
//! transparent parts draw in the sorted transparent pass
//! ([`H3World::transparent_draws`]) by its blend mode ([`blend_state`]).
//!
//! A material names its chart ([`h3_tags::shader::Halo3Shader::page`]): a
//! page of the BSP's Halo 3 lightmap bundle, the bundle's stream atlas
//! ([`Halo3Shader::per_vertex`]), or none. A part lit per vertex reads its
//! vertices' texels of the atlas in the vertex stage and interpolates them,
//! as `static_per_vertex` interpolates its decoded SH (docs/games/h3/lighting.md,
//! "Per-vertex SH"). A part with none (unlit) reads one texel, the mean of
//! the bundle's lit texels. With no bundle every part reads that texel as
//! white light, logged once.
//!
//! A level whose content authors no Halo 2 fog ([`LevelFog::Halo3`]) draws
//! each surface under its material's stored atmosphere, in the vertex
//! stage (`h3_scatter`); one that authors it leaves the fog to Halo 2's
//! screen pass (docs/games/h3/materials.md, "The atmosphere").

mod reflections;
pub use reflections::{Reflections, split_reflections};
use reflections::Group;
use std::collections::HashMap;
use std::sync::Arc;

use level_packs::lightmap_bundle::{AltExposure, Bundle, Exposure, ShLevel, StreamData, StreamShape, f16_pack, f16_unpack, stream_atlas};
use level_packs::texture_pack::Curve;
use h3_tags::shader::{BlendMode, Family, Glow, Halo3Shader, LAYERS, Map};

use native_render::family::{ShaderFamily, Write};
use native_render::gpu::{GpuWorld, Image, texture};
use native_render::program::ProgramSet;
use native_render::program::ViewInputs;
use native_render::world::World;

/// The exposure of a level with no camera exposure ([`exposure`]);
/// `g_exposure.x` of `static_per_pixel` multiplies the lit colour.
pub const EXPOSURE: f32 = 1.0;

/// The scale of retail's `g_exposure.x` over `2^stops`: the `f32` at
/// default.xex 0x82000c3c (0x3f2b5ff5), applied by 0x8216bce0.
pub const EXPOSURE_SCALE: f32 = f32::from_bits(0x3f2b_5ff5);

/// The two exposures the family draws with: `g_exposure.x` for the lit
/// colour and `g_alt_exposure.x` for the self-illumination on top of it.
/// The view group's camera block ([`H3World::frame_write`]), each frame
/// the luminance feedback's ([`crate::exposure::Driver`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub exposure: f32,
    pub alt_exposure: f32,
    /// Seconds the animated parameters run on ([`clock_seconds`]): the
    /// self-illumination's scrolls and intensity ramps.
    pub time: f32,
}

/// Seconds since the first call: the clock the animated parameters
/// (`SelfIllum::animation`) run on, wall time, as the water's.
pub fn clock_seconds() -> f32 {
    static START: std::sync::OnceLock<timeline::host_clock::Instant> = std::sync::OnceLock::new();
    START.get_or_init(timeline::host_clock::Instant::now).elapsed().as_secs_f32()
}

impl Camera {
    /// The exposures a level starts at ([`exposure`], [`alt_exposure`]).
    pub fn of(bundle: Option<&Bundle>) -> Self {
        Self { exposure: exposure(bundle), alt_exposure: alt_exposure(bundle), time: 0.0 }
    }

    /// The camera block's bytes: `(g_exposure.x, g_alt_exposure.x, time, 0)`.
    pub fn bytes(self) -> [f32; 4] {
        [self.exposure, self.alt_exposure, self.time, 0.0]
    }

    /// `exposure`, with self-illumination at the same exposure.
    pub const fn at(exposure: f32) -> Self {
        Self { exposure, alt_exposure: crate::reference::ALT_EXPOSURE, time: 0.0 }
    }
}

/// `g_exposure.x` (pixel constant c0) for `stops`, as default.xex
/// computes it (0x8216bce0 into 0x8216edb0): `0.66943 * 2^stops`, with
/// no scripted exposure.
pub fn exposure_of_stops(stops: f32) -> f32 {
    EXPOSURE_SCALE * stops.exp2()
}

/// The stops retail settles on for `target`: clamped to the settings'
/// bounds as default.xex 0x8216b4b8 does it (a target at or past the
/// maximum, or a minimum past it, takes the maximum).
pub fn clamp_stops(target: f32, e: &Exposure) -> f32 {
    native_render::exposure::clamp_stops(target, e.minimum, e.maximum)
}

/// The exposure a level starts at, `g_exposure.x`, from the camera
/// exposure its bundle carries ([`Exposure`]): `0.66943 * 2^stops` at the
/// luminance feedback's first stops, the settings' `exposure` clamped to
/// their bounds ([`crate::exposure::Law::new`]); the feedback moves
/// them each frame from there. [`EXPOSURE`] with no bundle or no camera
/// exposure.
pub fn exposure(bundle: Option<&Bundle>) -> f32 {
    stops(bundle).map_or(EXPOSURE, |(s, _)| exposure_of_stops(s))
}

/// The stops a level starts at, and its camera exposure ([`exposure`]).
fn stops(bundle: Option<&Bundle>) -> Option<(f32, Exposure)> {
    let e = bundle?.manifest.exposure?;
    Some((clamp_stops(e.exposure, &e), e))
}

/// `g_alt_exposure.x` for `stops` (pixel constant c12, the
/// self-illumination's own factor before `g_exposure.x`): default.xex
/// keeps `alt = a.stops + (stops - a.stops) * a.blend` (0x8216ae48,
/// `state + 0x15c`) and sets `2^(alt - stops)` (0x8244ccb8). Guardian's
/// (0 and 0.3) draws self-illumination at `2^(0.3 stops)` where the lit
/// colour takes `2^stops`.
pub fn alt_exposure_of_stops(stops: f32, a: &AltExposure) -> f32 {
    let alt = a.stops + (stops - a.stops) * a.blend;
    (alt - stops).exp2()
}

/// The `g_alt_exposure.x` a level starts at, at the stops of
/// [`exposure`]; [`crate::reference::ALT_EXPOSURE`] with no camera
/// exposure or a bundle that does not carry the alt settings.
pub fn alt_exposure(bundle: Option<&Bundle>) -> f32 {
    match stops(bundle) {
        Some((s, Exposure { alt: Some(a), .. })) => alt_exposure_of_stops(s, &a),
        _ => crate::reference::ALT_EXPOSURE,
    }
}

/// One stored Halo 3 material of the level.
#[derive(Clone, Debug, PartialEq)]
pub struct H3Look {
    pub tag: map::TagId,
    pub shader: Halo3Shader,
}

impl H3Look {
    /// Recognise the family even when the tag's root is unreadable.
    pub fn is_group(group: map::FourCC) -> bool {
        group == h3_tags::shader::GROUP
    }

    /// `None` lets other shader families try the tag. A damaged root of
    /// our own group belongs to this family and must report an error.
    pub fn read(lib: &tags_material::ShaderLibrary, tag: map::TagId) -> Option<Result<Self, String>> {
        if !Self::is_group(lib.group_of(tag)?) {
            return None;
        }
        let shader = lib
            .stored_bytes(tag, h3_tags::shader::GROUP, h3_tags::shader::ROOT)
            .and_then(Halo3Shader::parse);
        Some(shader.map(|shader| Self { tag, shader })
            .ok_or_else(|| format!("halo 3 shader {:#x}: its root does not read", tag.0)))
    }
}

/// Imported structure parts use the same mask as object shadow casters.
/// Separate charts can bind the same texture and transform. Share the
/// decoded alpha and its GPU buffer across those material slots.
pub fn sun_cutouts(
    looks: &HashMap<u16, H3Look>,
    pack: &level_packs::texture_pack::Pack,
) -> HashMap<u16, Arc<native_render::sun_casters::Cutout>> {
    let mut masks = HashMap::new();
    let mut slots = HashMap::new();
    for (&material, look) in looks {
        let shader = &look.shader;
        let Some(map) = shader.alpha_test else { continue };
        let key = (
            map.map(|k| (k, shader.alpha_test_transform.map(f32::to_bits))),
            shader.alpha_multiply.map(|k| (k, shader.alpha_multiply_transform.map(f32::to_bits))),
        );
        let mask = masks.entry(key).or_insert_with(|| match crate::objects::alpha_cutout(shader, pack) {
            Ok(mask) => mask.map(Arc::new),
            Err(why) => {
                logging::warn!(target: "native_world", "structure material {material} casts solid: {why}");
                None
            }
        });
        if let Some(mask) = mask {
            slots.insert(material, Arc::clone(mask));
        }
    }
    slots
}

/// The four SH layers of one page, made one texture of four array layers
/// ([`sh_texture`]).
#[derive(Clone)]
struct Page {
    layers: wgpu::TextureView,
}

/// One texel a layer: the mean of `level`'s texels whose coefficients are
/// not all zero (the lit ones).
pub fn mean_texel(levels: &[&ShLevel]) -> [[f32; 4]; 4] {
    let mut sum = [[0.0f64; 4]; 4];
    let mut n = 0usize;
    for l in levels {
        for i in 0..l.sh[0].len() {
            if (0..4).all(|k| l.sh[k][i][..3].iter().all(|&h| h == 0)) {
                continue;
            }
            n += 1;
            for k in 0..4 {
                for c in 0..4 {
                    sum[k][c] += f64::from(f16_unpack(l.sh[k][i][c]));
                }
            }
        }
    }
    if n == 0 {
        // No lit texel: white light from every side (L00 alone).
        return [[1.0 / 0.886_227, 1.0 / 0.886_227, 1.0 / 0.886_227, 0.0], [0.0; 4], [0.0; 4], [0.0; 4]];
    }
    sum.map(|k| k.map(|v| (v / n as f64) as f32))
}

/// The four SH layers `texels` (`L00`, `L1-1`, `L10`, `L11`, each `width`
/// by `height` half floats) as one array texture, layer `k` the `k`th:
/// one binding for the four (`standard.wgsl`'s `sh`), which leaves room
/// for the terrain's fourth layer of maps under the 16 sampled textures a
/// stage the device grants.
pub(crate) fn sh_texture(device: &wgpu::Device, queue: &wgpu::Queue, width: u32, height: u32, texels: [&[[u16; 4]]; 4], label: &str) -> wgpu::TextureView {
    let t = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 4 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (k, layer) in texels.iter().enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &t, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: 0, z: k as u32 }, aspect: wgpu::TextureAspect::All },
            bytemuck::cast_slice(layer),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(8 * width), rows_per_image: Some(height) },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
    }
    t.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() })
}

/// The four SH layers of a bundle's vertex streams laid out as their atlas
/// ([`stream_atlas`]): stream `s`'s vertex `v` at atlas texel `first[s] + v`.
/// `None` for a bundle with no Halo 3 stream.
pub fn atlas_texels(bundle: &Bundle) -> Option<(u32, u32, ShLevel)> {
    let streams: Vec<&ShLevel> = bundle
        .streams
        .iter()
        .filter_map(|s| match &s.data {
            StreamData::Halo3(l) => Some(l),
            StreamData::Halo2(_) => None,
        })
        .collect();
    if streams.is_empty() || streams.len() != bundle.streams.len() {
        return None;
    }
    let shapes: Vec<StreamShape> = bundle.streams.iter().zip(&streams).map(|(s, l)| StreamShape { index: s.index, vertices: l.sh[0].len() as u32 }).collect();
    let (width, height, firsts) = stream_atlas(&shapes);
    let mut level = ShLevel { sh: std::array::from_fn(|_| vec![[0u16; 4]; (width * height) as usize]) };
    for (l, first) in streams.iter().zip(firsts) {
        for k in 0..4 {
            let at = first as usize;
            level.sh[k][at..at + l.sh[k].len()].copy_from_slice(&l.sh[k]);
        }
    }
    Some((width, height, level))
}

/// The per-batch uniform block (`standard.wgsl`'s `Batch`) holds [`BATCH_FLOATS`]
/// floats with animated parameters at ANIM. [`put_atmosphere`] fills the
/// level's atmosphere and [`crate::objects::object_uniform`] fills the
/// reflection parameters for object materials.
/// `curves[l]` are layer `l`'s base and detail maps' ([`Curve`] as 0, 1,
/// 2); `bumps[l]` whether its bump map is bound. A standard material's
/// self-illumination maps take layer 1's base and detail slots (the
/// family draws one layer): their transforms at 3 and 4, their curves in
/// `curves[1]`. Its second albedo map and alpha test map take layer 2's
/// base and detail slots: transforms at 6 and 7, curves in `curves[2]`.
/// `lit`: the batch's page, or for a material lit per vertex the stream
/// atlas, is bound; `params.y` is then 1, or 2 per vertex, else 0 (the
/// mean texel).
pub fn batch_uniform(shader: &Halo3Shader, lit: bool, curves: [[Curve; 2]; LAYERS], bumps: [bool; LAYERS]) -> [f32; BATCH_FLOATS] {
    let mut u = [0.0f32; BATCH_FLOATS];
    u[0..4].copy_from_slice(&shader.albedo_color);
    u[5] = match (lit, shader.per_vertex) {
        (false, _) => 0.0,
        (true, false) => 1.0,
        (true, true) => 2.0,
    };
    u[6] = f32::from(u8::from(shader.family == Family::Terrain));
    u[7] = shader.layers.iter().take(LAYERS).enumerate().filter(|(_, l)| l.drawn).map(|(l, _)| (1u8 << l) as f32).sum();
    u[8..12].copy_from_slice(&shader.blend_transform);
    for l in 0..LAYERS {
        let Some(layer) = shader.layers.get(l) else { continue };
        for (k, t) in layer.transforms.iter().enumerate() {
            // Layer 3's transforms follow the block's other fields
            // (`standard.wgsl`'s `xforms_3`).
            let at = if l < 3 { 12 + 4 * (3 * l + k) } else { 100 + 4 * k };
            u[at..at + 4].copy_from_slice(t);
        }
        u[48 + l] = layer.diffuse_coefficient;
        u[52 + l] = f32::from(u8::from(layer.bump && bumps[l]));
        u[56 + l] = f32::from(curves[l][0] as u8);
        u[60 + l] = f32::from(curves[l][1] as u8);
    }
    let one_layer = shader.family != Family::Terrain;
    if let Some(s) = shader.self_illum.as_ref().filter(|_| one_layer) {
        u[24..28].copy_from_slice(&s.transforms[0]);
        u[28..32].copy_from_slice(&s.transforms[1]);
        u[57] = f32::from(curves[1][0] as u8);
        u[61] = f32::from(curves[1][1] as u8);
        u[64..68].copy_from_slice(&s.color);
        u[68] = s.intensity;
        u[69] = if s.detail { crate::reference::DETAIL_MULTIPLIER } else { 1.0 };
        // 2: self_illum_times_diffuse, its primary_change_color_blend in w;
        // 3 plasma, 4 3_channel_self_illum, 5 multilayer_additive, 6
        // simple_with_alpha_mask, 7 meter, 8 from_diffuse, 9 scope_blur.
        u[70] = match s.glow {
            Glow::Map if s.times_diffuse.is_some() => 2.0,
            Glow::Map => 1.0,
            Glow::Plasma => 3.0,
            Glow::ThreeChannel => 4.0,
            Glow::Multilayer => 5.0,
            Glow::MapAlpha => 6.0,
            Glow::Meter => 7.0,
            Glow::FromDiffuse => 8.0,
            Glow::ScopeBlur => 9.0,
        };
        u[71] = s.times_diffuse.unwrap_or(0.0);
        // The glow's extra colours and scalars (`glow_b`, `glow_c`,
        // `glow_p`, `glow_q`).
        u[GLOW..GLOW + 4].copy_from_slice(&s.colors[0]);
        u[GLOW + 4..GLOW + 8].copy_from_slice(&s.colors[1]);
        u[GLOW + 8..GLOW + 16].copy_from_slice(&s.scalars);
        for (k, r) in s.animation.iter().enumerate() {
            u[ANIM + 4 * k..ANIM + 4 * k + 3].copy_from_slice(r);
        }
    }
    // bump_mapping=detail and parallax (standard.wgsl's `ext` and
    // `xforms_ext`): their maps take layer 3's bump and base slots.
    if one_layer {
        if let Some(d) = &shader.detail_bump {
            u[EXT] = 1.0;
            u[EXT_XFORMS..EXT_XFORMS + 4].copy_from_slice(&d.transform);
        }
        if let Some(p) = &shader.parallax {
            u[EXT + 1] = if p.interpolated { 2.0 } else { 1.0 };
            u[EXT + 2] = p.scale;
            u[EXT_XFORMS + 4..EXT_XFORMS + 8].copy_from_slice(&p.transform);
        }
    }
    if one_layer {
        u[32..36].copy_from_slice(&shader.third_transform);
        u[36..40].copy_from_slice(&shader.second_transform);
        u[40..44].copy_from_slice(&shader.alpha_test_transform);
        // alpha_test=multiply_map's multiply map takes layer 2's bump slot.
        u[44..48].copy_from_slice(&shader.alpha_multiply_transform);
        u[58] = f32::from(curves[2][0] as u8);
        u[62] = f32::from(curves[2][1] as u8);
        for (k, c) in shader.mask_colors.iter().enumerate() {
            u[72 + 4 * k..76 + 4 * k].copy_from_slice(c);
        }
        u[84] = f32::from(shader.albedo as u8);
        u[85] = f32::from(u8::from(shader.alpha_test.is_some()));
    }
    // Scrolling detail or waterfall layers (standard.wgsl's `scroll`).
    if let Some(r) = &shader.scroll {
        for (k, ramp) in r.iter().enumerate() {
            u[SCROLL + 4 * k..SCROLL + 4 * k + 3].copy_from_slice(ramp);
        }
    }
    // A halogram's warp: layer 3's base slot and transform, and the amounts.
    if let Some(w) = shader.warp.as_ref().filter(|_| one_layer) {
        u[100..104].copy_from_slice(&w.transform);
        u[WARP..WARP + 4].copy_from_slice(&[1.0, w.amount[0], w.amount[1], 0.0]);
    }
    // A halogram's overlay: its maps take the second map's, the alpha test
    // map's and the multiply map's slots, so their transforms are those
    // slots' (`batch_group` binds them).
    if let Some(o) = shader.overlay.as_ref().filter(|_| one_layer) {
        u[36..40].copy_from_slice(&o.transforms[1]);
        u[40..44].copy_from_slice(&o.transforms[2]);
        u[44..48].copy_from_slice(&o.transforms[0]);
        u[OVERLAY] = f32::from(o.kind as u8);
        u[OVERLAY + 1] = o.intensity;
        u[OVERLAY + 4..OVERLAY + 8].copy_from_slice(&o.tint);
    }
    // The blend mode (`standard.wgsl`: a blended material writes its
    // alpha, pre-multiplied alpha scales its colour by it) and the
    // halogram's arm.
    u[86] = f32::from(shader.blend_mode.0);
    u[87] = f32::from(u8::from(shader.family == Family::Halogram));
    if let Some(f) = shader.fresnel {
        u[88..91].copy_from_slice(&f);
        u[91] = 1.0;
    }
    if let Some(e) = &shader.edge_fade {
        u[92..95].copy_from_slice(&e.edge_tint);
        u[95] = e.power;
        u[96..99].copy_from_slice(&e.center_tint);
        u[99] = 1.0;
    }
    // A terrain's environment map (`standard.wgsl`'s `env`, `env_k`,
    // `env_s`): the tint with w 1 when the cube is drawn, then each
    // layer's contribution and Fresnel steepness, and its specular tint.
    if let Some(e) = shader.env.as_ref() {
        if e.map.is_some() {
            u[ENV..ENV + 3].copy_from_slice(&e.tint);
            u[ENV + 3] = 1.0;
        }
        for (l, row) in e.layers.iter().enumerate() {
            u[ENV + 4 + 4 * l] = row[0];
            u[ENV + 5 + 4 * l] = row[1];
            u[ENV + 20 + 4 * l..ENV + 23 + 4 * l].copy_from_slice(&row[2..5]);
        }
        // Terrain has no self-illumination. Reuse its four extra vectors
        // as channel masks, powers and the two pre-scaled light gains.
        // Zero-strength specular layers still share the blended exponent.
        if lit && shader.family == Family::Terrain {
            for (i, slot) in shader.terrain_specular.iter().enumerate() {
                let Some(s) = slot else { continue };
                u[GLOW + i] = 1.0;
                u[GLOW + 4 + i] = s.power;
                u[GLOW + 8 + i] = s.coefficient * s.area;
                u[GLOW + 12 + i] = s.coefficient * s.analytical;
                u[ENV + 23 + 4 * i] = s.albedo_blend;
                if s.coefficient > 0.0 && (s.area > 0.0 || s.analytical > 0.0) {
                    u[4] = 1.0;
                }
            }
        }
    }
    // The change colours: white, a part with no object's
    // ([`put_change_colours`] gives an object's).
    put_change_colours(&mut u, &crate::reference::WHITE_CHANGE_COLOURS);
    // A scenario decal (`standard.wgsl`'s `decal`): x 1, y and z the fade
    // range (docs/games/h3/decals.md, "Drawing").
    if shader.family == Family::Decal {
        let [start, end] = shader.fade.unwrap_or([f32::MAX, f32::MAX]);
        u[DECAL..DECAL + 4].copy_from_slice(&[1.0, start, end, 0.0]);
    }
    if let Some(amplitude) = shader.sway {
        u[SWAY..SWAY + 2].copy_from_slice(&[amplitude, 1.0]);
    }
    put_atmosphere(&mut u, &h3_tags::shader::ATMOSPHERE_OFF);
    u
}

/// Puts the atmosphere the batch's surfaces draw under in the block's
/// `atmosphere` (floats 132 to 159): `c233`..`c238` then `c15`
/// (`standard.wgsl`'s `H3Atmosphere`).
pub fn put_atmosphere(u: &mut [f32; BATCH_FLOATS], a: &h3_tags::shader::Atmosphere) {
    for (k, c) in a.iter().enumerate() {
        u[ATMOSPHERE + 4 * k..ATMOSPHERE + 4 * k + 4].copy_from_slice(c);
    }
}

/// The fog a Halo 3 level's surfaces draw under (docs/games/h3/scenario.md,
/// "Fog and the structure"): Halo 2's where the level's content authors
/// one, else Halo 3's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LevelFog {
    /// Halo 2's authored fog: the scenario's atmosphere block holds it,
    /// every cluster names it and Halo 2's fog screen pass draws it over
    /// the frame. The materials' own atmosphere is not drawn.
    #[default]
    Halo2,
    /// Halo 3's atmosphere: each surface under its material's stored one
    /// (`Halo3Shader::atmosphere`), in the vertex stage as retail draws it.
    Halo3,
}

impl LevelFog {
    /// The fog of a level whose scenario atmosphere block (`scnr +0x340`,
    /// `native_render::load::scenario_atmosphere_fades`) has elements with
    /// these fade distances: the import writes one unmarked element when
    /// the level's content authors `[fog]`, none otherwise, and one element
    /// a camera atmosphere slot, marked by
    /// [`h3_tags::shader::CAMERA_ELEMENT_FADE`], when the level's palettes
    /// name several settings and it authors no fog.
    pub fn of_scenario(fades: &[f32]) -> Self {
        if Self::camera_slots(fades) { Self::Halo3 } else { Self::Halo2 }
    }

    /// Whether the block is empty or only camera atmosphere slots: the
    /// level draws under Halo 3's atmosphere, and its clusters' `+0x6f` are
    /// slots when the block is not empty.
    pub fn camera_slots(fades: &[f32]) -> bool {
        fades.iter().all(|&f| f == h3_tags::shader::CAMERA_ELEMENT_FADE)
    }
}

/// The atmosphere a level surface of `shader` draws under on a level
/// whose fog is `fog`: its material's own under Halo 3's, none under
/// Halo 2's authored fog or for a material that draws none
/// (`don_t_fog_me`, a setting that is off).
pub fn surface_atmosphere(shader: &Halo3Shader, fog: LevelFog) -> h3_tags::shader::Atmosphere {
    surface_atmosphere_at(shader, fog, 0)
}

/// [`surface_atmosphere`] when the camera's cluster takes camera
/// atmosphere slot `slot` ([`crate::camera_atmosphere::slot`]): a material
/// that follows the camera's cluster draws under that slot's setting
/// ([`Halo3Shader::atmosphere_at`]).
pub fn surface_atmosphere_at(shader: &Halo3Shader, fog: LevelFog, slot: u8) -> h3_tags::shader::Atmosphere {
    match (fog, shader.atmosphere_at(slot)) {
        (LevelFog::Halo3, Some(a)) => a,
        _ => h3_tags::shader::ATMOSPHERE_OFF,
    }
}

/// Puts an object's change colours in the batch block's `change_colors`
/// (floats 112 to 127), which two_change_color, four_change_color and
/// self_illum_times_diffuse read (docs/games/h3/materials.md, "Change
/// colours").
///
/// `colours` are Halo 2's, the gamma-2 values its own shaders multiply into a
/// gamma-2 frame as they are; this family's maths is linear (its maps
/// go through `Curve::Gamma2`, [`crate::reference::degamma`]), so each
/// channel is squared here: an unsquared red `0.8, 0.1, 0.1` would show as
/// `0.89, 0.32, 0.32` after the frame's `sqrt`, a washed-out team colour.
/// White stays white.
pub fn put_change_colours(u: &mut [f32; BATCH_FLOATS], colours: &crate::reference::ChangeColours) {
    for (k, c) in colours.iter().enumerate() {
        let linear = c.map(|x| x * x);
        u[CHANGE_COLOURS + 4 * k..CHANGE_COLOURS + 4 * k + 3].copy_from_slice(&linear);
        u[CHANGE_COLOURS + 4 * k + 3] = 1.0;
    }
}

/// Whether `shader` reads its object's change colours: its albedo option
/// tints by them or its self-illumination mixes toward the primary.
pub fn reads_change_colours(shader: &Halo3Shader) -> bool {
    use h3_tags::shader::Albedo;
    matches!(shader.albedo, Albedo::TwoChangeColor | Albedo::FourChangeColor | Albedo::DecalChangeColor)
        || shader.self_illum.as_ref().is_some_and(|s| s.times_diffuse.is_some())
}

/// The maps every family batch falls back on, and the SH layers' sampler.
pub(crate) struct Defaults {
    /// A base map or alpha test map the material does not name.
    pub white: wgpu::TextureView,
    /// A detail map (the neutral grey).
    pub grey: wgpu::TextureView,
    /// A bump map: flat.
    pub flat: wgpu::TextureView,
    /// A cube map the material does not name: black (no reflection).
    pub cube: wgpu::TextureView,
    /// The SH layers' sampler.
    pub clamped: wgpu::Sampler,
}

impl Defaults {
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        Self {
            white: texture(device, queue, &Image::solid([255; 4]), "h3 white"),
            grey: texture(device, queue, &Image::solid([128, 128, 128, 255]), "h3 detail grey"),
            flat: texture(device, queue, &Image::solid([128, 128, 255, 255]), "h3 flat bump"),
            cube: cube_texture(device, queue, &Image::from_rgba(1, 6, [0, 0, 0, 0].repeat(6), Vec::new()), "h3 black cube"),
            clamped: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("h3 lightmap"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
        }
    }
}

/// Bytes of map uploads queued before the queue is flushed with an empty
/// submit. wgpu keeps every `write_texture` staging buffer of the queue
/// until the next submit; a level's several hundred maps made in one
/// install (no frame submits during a load) would otherwise hold all of
/// them at once, a Metal allocation each.
pub(crate) const FLUSH_BYTES: u64 = 64 << 20;

/// What a texture made of `image` on `device` writes to the queue: its BC
/// blocks where the device takes them, else its RGBA levels.
pub(crate) fn upload_bytes(image: &Image, bc: bool) -> u64 {
    match &image.blocks {
        Some(b) if bc => b.levels.iter().map(|l| l.len() as u64).sum(),
        _ => (image.rgba.len() + image.mips.iter().map(Vec::len).sum::<usize>()) as u64,
    }
}

/// Whether `pending` queued bytes call for a flush.
pub(crate) fn flush_due(pending: u64) -> bool {
    pending >= FLUSH_BYTES
}

/// Whether textures of `device` may be BC blocks ([`pack_image`]).
pub fn takes_bc(device: &wgpu::Device) -> bool {
    device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC)
}

/// The maps made textures, by key (`None` for one the pack lacks), for one
/// level on one device. The world's install and the object parts share
/// one ([`crate::objects::Level::maps`]), so a map is uploaded once, and
/// it is never wiped while the level stands.
#[derive(Default)]
pub(crate) struct MapCache {
    entries: HashMap<u64, Option<(wgpu::TextureView, Curve)>>,
    /// The cube maps ([`cube_texture`]), by key.
    cubes: HashMap<u64, Option<wgpu::TextureView>>,
    device: Option<wgpu::Device>,
    /// Bytes written since the last flush.
    pending: u64,
    textures: u64,
    bytes: u64,
    textures_gauge: Option<mem_watch::Gauge>,
    bytes_gauge: Option<mem_watch::Gauge>,
}

static UPLOADED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static TEXTURES: mem_watch::Counter = mem_watch::Counter::new("h3.map_textures");
static TEXTURE_BYTES: mem_watch::Counter = mem_watch::Counter::new("h3.map_texture_bytes");

/// `h3.upload_bytes`: map bytes written to the queue, ever.
fn count_upload(n: u64) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| mem_watch::register_probe("h3.upload_bytes", || UPLOADED.load(std::sync::atomic::Ordering::Relaxed)));
    UPLOADED.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
}

impl MapCache {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Drops the maps of another device: its textures are of no use here.
    pub(crate) fn for_device(&mut self, device: &wgpu::Device) {
        if self.device.as_ref() != Some(device) {
            *self = Self { device: Some(device.clone()), ..Self::default() };
        }
    }

    /// A picture that is no map of the level's, to be found under `key` until
    /// it is taken back.
    pub(crate) fn lend(&mut self, key: u64, picture: &wgpu::TextureView) {
        self.entries.insert(key, Some((picture.clone(), Curve::Gamma2)));
    }

    pub(crate) fn take_back(&mut self, key: u64) {
        self.entries.remove(&key);
    }

    /// Map `key` as a cube texture (the pack stacks a cube's six faces down
    /// one texture), made through `map_image` the first time.
    fn cube(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, key: u64, map_image: &mut dyn FnMut(u64) -> Option<(Image, Curve)>) -> Option<wgpu::TextureView> {
        if let Some(e) = self.cubes.get(&key) {
            return e.clone();
        }
        let entry = map_image(key).filter(|(i, _)| i.blocks.is_none() && i.height == 6 * i.width).map(|(image, _)| {
            let bytes = upload_bytes(&image, false);
            let view = cube_texture(device, queue, &image, "h3 cube map");
            count_upload(bytes);
            self.pending += bytes;
            self.textures += 1;
            self.bytes += bytes;
            view
        });
        self.cubes.insert(key, entry.clone());
        entry
    }

    /// Map `key` as a texture, made through `map_image` the first time.
    /// The queue is flushed every [`FLUSH_BYTES`] of uploads.
    fn get(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, key: u64, map_image: &mut dyn FnMut(u64) -> Option<(Image, Curve)>) -> Option<(wgpu::TextureView, Curve)> {
        if let Some(e) = self.entries.get(&key) {
            return e.clone();
        }
        let entry = map_image(key).map(|(image, curve)| {
            let bytes = upload_bytes(&image, takes_bc(device));
            let view = texture(device, queue, &image, "h3 map");
            count_upload(bytes);
            self.pending += bytes;
            self.textures += 1;
            self.bytes += bytes;
            self.textures_gauge.get_or_insert_with(|| TEXTURES.track(0)).set(self.textures);
            self.bytes_gauge.get_or_insert_with(|| TEXTURE_BYTES.track(0)).set(self.bytes);
            (view, curve)
        });
        if flush_due(self.pending) {
            queue.submit(std::iter::empty());
            self.pending = 0;
        }
        self.entries.insert(key, entry.clone());
        entry
    }
}

/// A material's batch group (`standard.wgsl`'s group 1): the uniform
/// `uniform` makes from the maps' curves and which bump maps are bound
/// ([`batch_uniform`]), the nine layer maps and the blend map (each from
/// `map_image` through `maps`, else its default in `d`), the four SH
/// layers `sh` and the SH sampler; with the material's moving colours
/// ([`crate::colour_fns::Live`]) when it has any, for the caller to write
/// each frame. Charted panels also retain the handles needed to bind a
/// live cube in place of the local pair.
#[allow(clippy::too_many_arguments)]
pub(crate) fn batch_group(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layouts: &Layouts,
    d: &Defaults,
    s: &Halo3Shader,
    sh: &wgpu::TextureView,
    maps: &mut MapCache,
    map_image: &mut dyn FnMut(u64) -> Option<(Image, Curve)>,
    reflection_keys: Option<[u64; 2]>,
    uniform: impl FnOnce([[Curve; 2]; LAYERS], [bool; LAYERS]) -> [f32; BATCH_FLOATS],
) -> (wgpu::BindGroup, Option<crate::colour_fns::Live>, wgpu::Buffer, Option<reflections::Panel>) {
    let (white, grey, flat) = (&d.white, &d.grey, &d.flat);
    // A map the pack lacks reads the default, which is stored
    // linear-to-gamma-2 like the maps it stands for.
    let mut view = |key: Option<u64>, default: &wgpu::TextureView| {
        key.and_then(|key| {
            maps.get(device, queue, key, map_image)
        })
        .ok_or_else(|| (default.clone(), Curve::Gamma2))
    };
    let mut views: Vec<wgpu::TextureView> = Vec::with_capacity(3 * LAYERS + 2);
    let mut curves = [[Curve::Gamma2; 2]; LAYERS];
    let mut bumps = [false; LAYERS];
    let mut third_curve = Curve::Gamma2;
    let mut multiply_curve = Curve::Gamma2;
    // A one-layer material's (standard or halogram) self-illumination
    // reads layer 1's base and detail slots (`batch_uniform`): white where
    // it names no map, and no detail for `simple`.
    let one_layer = s.family != Family::Terrain;
    let illum = s.self_illum.as_ref().filter(|_| one_layer);
    for l in 0..LAYERS {
        let layer = s.layers.get(l);
        let key = |m: Map| layer.and_then(|x| x.maps[m as usize]);
        let (base, detail) = match illum.filter(|_| l == 1) {
            Some(i) => (
                view(i.maps[0], white).unwrap_or_else(|d| d),
                // A plasma's second noise map takes the detail slot.
                if i.detail || i.glow == Glow::Plasma { view(i.maps[1], grey).unwrap_or_else(|d| d) } else { (white.clone(), Curve::Linear) },
            ),
            // The second albedo map (grey where missing, as a
            // detail map reads) and the alpha test map (white:
            // drawn where missing).
            // A halogram's overlay map and overlay detail map take these
            // slots, grey where missing.
            None if l == 2 && one_layer && s.overlay.is_some() => {
                let maps = s.overlay.as_ref().map_or([None; 3], |o| o.maps);
                (view(maps[1], grey).unwrap_or_else(|d| d), view(maps[2], grey).unwrap_or_else(|d| d))
            }
            None if l == 2 && one_layer => (
                view(s.second, grey).unwrap_or_else(|d| d),
                view(s.alpha_test.flatten(), white).unwrap_or_else(|d| d),
            ),
            None => (view(key(Map::Base), white).unwrap_or_else(|d| d), view(key(Map::Detail), grey).unwrap_or_else(|d| d)),
        };
        // A one-layer material's albedo third map takes layer 1's bump
        // slot (grey where missing, as a detail map reads; its curve in
        // `base_curve.w`, `batch_uniform`).
        let third = (one_layer && l == 1).then(|| view(s.third, grey).unwrap_or_else(|d| d));
        if let Some((_, curve)) = &third {
            third_curve = *curve;
        }
        // The multiply map of alpha_test=multiply_map takes layer 2's bump
        // slot (white where missing: its alpha 1).
        // A halogram's overlay_multiply_map takes it too.
        let multiply_key = s.overlay.as_ref().map_or(s.alpha_multiply, |o| o.maps[0]);
        let multiply = (one_layer && l == 2).then(|| view(multiply_key, white).unwrap_or_else(|d| d));
        if let Some((_, curve)) = &multiply {
            multiply_curve = *curve;
        }
        // A one-layer material's parallax height map and detail bump map
        // take layer 3's base and bump slots (grey, the neutral height,
        // and flat where the material has none).
        let height = (one_layer && l == 3).then(|| s.parallax.and_then(|p| p.map)).flatten();
        let detail_bump = (one_layer && l == 3).then(|| s.detail_bump.and_then(|d| d.map)).flatten();
        let warp = (one_layer && l == 3).then(|| s.warp.as_ref().and_then(|w| w.map)).flatten();
        let base = if height.is_some() {
            view(height, grey).unwrap_or_else(|d| d)
        } else if warp.is_some() {
            view(warp, grey).unwrap_or_else(|d| d)
        } else {
            base
        };
        let bump = match (third, multiply) {
            (Some(t), _) => Err(t),
            (None, Some(m)) => Err(m),
            (None, None) if detail_bump.is_some() => view(detail_bump, flat),
            (None, None) => view(key(Map::Bump), flat),
        };
        bumps[l] = bump.is_ok();
        let bump = bump.unwrap_or_else(|d| d);
        curves[l] = [base.1, detail.1];
        views.extend([base.0, detail.0, bump.0]);
    }
    views.push(view(s.blend, white).unwrap_or_else(|d| d).0);
    views.push(sh.clone());
    let mut u = uniform(curves, bumps);
    // A terrain with up to three drawn layers has a free triplet of
    // texture views. Use it for detail normals in ascending channel order,
    // skipping the triplet's own blend channel. Nothing moves in the blend
    // or environment weights. Keep a missing map's base normal unchanged.
    if s.family == Family::Terrain
        && s.terrain_bumps.iter().any(Option::is_some)
        && let Some(spare) = (0..LAYERS).rev().find(|&i| !s.layers.get(i).is_some_and(|l| l.drawn))
    {
        let start = if spare < 3 { 12 + 12 * spare } else { 100 };
        for k in 0..3 {
            let i = k + usize::from(k >= spare);
            let Some(detail) = s.terrain_bumps[i] else { continue };
            if u[52 + i] == 0.0 {
                continue;
            }
            let Ok((normal, _)) = view(detail.map, flat) else { continue };
            views[3 * spare + k] = normal;
            let at = start + 4 * k;
            u[at..at + 4].copy_from_slice(&detail.transform);
            u[52 + i] = 2.0;
            u[EXT + 3] = (spare + 1) as f32;
        }
    }
    // Terrain and objects share the cube upload cache and the first slot.
    let first = reflection_keys.map(|k| k[0]).or_else(|| s.env.and_then(|e| e.map));
    let mut cube_view = |key: Option<u64>| key.and_then(|key| maps.cube(device, queue, key, map_image)).unwrap_or_else(|| d.cube.clone());
    let cube = cube_view(first);
    let second_cube = cube_view(reflection_keys.map(|k| k[1]));
    if u[PHONG + 15] > 0.0 {
        // Preserve the authored limit on blur even though the live cube
        // has a complete mip chain. Without local probes, use all levels.
        let levels = if reflection_keys.is_some() {
            cube.texture().mip_level_count().max(second_cube.texture().mip_level_count())
        } else {
            native_render::frame_graph::probe::LEVELS
        };
        u[ENV + 11] = (levels - 1) as f32;
    }
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("h3 batch"),
        size: (BATCH_FLOATS * 4) as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    if one_layer {
        u[59] = f32::from(third_curve as u8);
        if s.overlay.is_some() {
            u[OVERLAY + 3] = f32::from(multiply_curve as u8);
        }
    }
    queue.write_buffer(&buffer, 0, bytemuck::cast_slice(&u));
    let group = material_group(device, layouts, &buffer, &views, &d.clamped, &cube, &second_cube);
    let live = crate::colour_fns::Live::of(s, &buffer);
    let panel = (u[PHONG + 15] > 0.0).then(|| reflections::Panel {
        buffer: buffer.clone(), views, clamped: d.clamped.clone(),
    });
    (group, live, buffer, panel)
}

fn material_group(
    device: &wgpu::Device,
    layouts: &Layouts,
    buffer: &wgpu::Buffer,
    views: &[wgpu::TextureView],
    clamped: &wgpu::Sampler,
    cube: &wgpu::TextureView,
    second_cube: &wgpu::TextureView,
) -> wgpu::BindGroup {
    let tv = wgpu::BindingResource::TextureView;
    let mut entries = vec![wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }];
    entries.extend(views.iter().enumerate().map(|(i, v)| wgpu::BindGroupEntry { binding: 1 + i as u32, resource: tv(v) }));
    entries.push(wgpu::BindGroupEntry { binding: ENV_BINDING, resource: tv(cube) });
    entries.push(wgpu::BindGroupEntry { binding: ENV_SECOND, resource: tv(second_cube) });
    entries.push(wgpu::BindGroupEntry { binding: 16, resource: wgpu::BindingResource::Sampler(clamped) });
    device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("h3 batch"), layout: &layouts.batch, entries: &entries })
}

/// The floats of the per-batch uniform block.
pub const BATCH_FLOATS: usize = COOK + 12;

/// Three rows of static_sh reflection parameters, set by object draws only.
pub(crate) const COOK: usize = PHONG + 16;

/// Four rows of masked two-lobe Phong parameters, populated for structure parts.
const PHONG: usize = SCROLL + 24;

/// Where the block's `scroll` starts (`standard.wgsl`'s `scroll`): six
/// vectors (from, to, period, 0), the translation x and y of a waterfall's
/// three layers ([`h3_tags::shader::Halo3Shader::scroll`]).
pub const SCROLL: usize = 260;

/// Where the block's `warp` starts (`standard.wgsl`): x 1 when a halogram's
/// warp is drawn, y and z `warp_amount_x` and `warp_amount_y`. The warp map
/// is layer 3's base map, its transform layer 3's.
pub const WARP: usize = 256;

/// Where the block's `overlay` and `overlay_tint` start (`standard.wgsl`):
/// a halogram's overlay kind (x), intensity (y) and multiply map curve (w),
/// then its tint.
pub const OVERLAY: usize = 248;

/// Where the block's `sway` starts (`standard.wgsl`'s `sway`): x the foliage
/// wind's amplitude (`animation_amplitude_horizontal`), y 1 when drawn.
pub const SWAY: usize = 244;

/// Where the block's terrain environment map starts (`standard.wgsl`'s
/// `env`, `env_k`, `env_s`): the tint (w 1 when drawn); four vectors of
/// (contribution, steepness, 0, 0), one a layer; four of the specular
/// tints with the albedo blend in w.
pub const ENV: usize = 208;

/// Where the block's `ext` starts (`standard.wgsl`'s `ext`): x 1 when the
/// detail bump map is drawn, y the parallax mode (0 off, 1 simple, 2
/// interpolated), z `height_scale`.
pub const EXT: usize = 196;

/// Where the block's `xforms_ext` start: the detail bump map's transform,
/// then the height map's.
pub const EXT_XFORMS: usize = 200;

/// Where the block's glow fields start (`standard.wgsl`'s `glow_b`,
/// `glow_c`, `glow_p`, `glow_q`): the self-illumination's two extra
/// colours, then its eight scalars.
pub const GLOW: usize = 160;

/// Where the block's `anim` starts (`standard.wgsl`'s `anim`): five
/// vectors (from, to, period, 0): the self-illumination's translation x
/// and y, the second map's, and the intensity.
pub const ANIM: usize = 176;

/// Where the block's `change_colors` start: four colours, alpha 1.
pub const CHANGE_COLOURS: usize = 112;

/// Where the block's `decal` starts: 1, the fade's start and end, 0.
pub const DECAL: usize = 128;

/// Where the block's `atmosphere` starts: seven vectors ([`put_atmosphere`]).
pub const ATMOSPHERE: usize = 132;

/// The batch group's binding of the SH layers' array texture
/// ([`sh_texture`]), after the four layers' maps and the blend map.
pub const SH_BINDING: u32 = 3 * LAYERS as u32 + 2;

/// The batch group's binding of a terrain's environment cube, after the
/// SH layers.
pub const ENV_BINDING: u32 = SH_BINDING + 1;
const ENV_SECOND: u32 = 17;

/// The view block's bytes in the family's frame buffer (Halo 1's,
/// [`native_render::family::FRAME_FLOATS`]), and where the eye's block sits
/// after it, at a uniform offset every device allows.
const FRAME_BYTES: u64 = (native_render::family::FRAME_FLOATS * 4) as u64;
const EYE_OFFSET: u64 = 256;
const EYE_BYTES: u64 = 16;

/// The eye's block (`standard.wgsl`'s `H3Eye`): a game view's camera
/// position, `c[7].xyz` of its view constants
/// (`program::game_view_block`), which glass's Fresnel and the
/// halogram's edge fade read. An editor view gives none (0).
pub fn eye_of(view: &ViewInputs) -> [f32; 4] {
    let c = view.constants[7];
    [c[0], c[1], c[2], 1.0]
}

/// Only reflected world draws use distance LOD. An active panel in
/// the main pass must never make the cube sample itself on replay.
fn eye_mode(replay: bool, live: bool) -> f32 {
    match (replay, live) {
        (true, _) => 0.0,
        (false, true) => -1.0,
        (false, false) => 1.0,
    }
}

#[test]
fn reflected_terrain_detail_is_separate_from_the_main_camera_and_live_panels() {
    assert_eq!(eye_mode(false, false), 1.0);
    assert_eq!(eye_mode(false, true), -1.0);
    for active in [false, true] {
        assert_eq!(eye_mode(true, active), 0.0);
    }
}

/// The two bind group layouts: group 0 the view block, the maps' sampler
/// ([`wrap_sampler`]) and the camera block, group 1 the batch.
pub struct Layouts {
    pub frame: wgpu::BindGroupLayout,
    pub batch: wgpu::BindGroupLayout,
}

impl Layouts {
    pub fn new(device: &wgpu::Device) -> Self {
        let uniform = |binding, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        // Bindings 1 to 12 the layers' maps (three a layer), 13 the blend
        // map, 14 the SH layers ([`SH_BINDING`]), which the vertex stage
        // reads too, for a part lit per vertex.
        let texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: if binding == SH_BINDING { wgpu::ShaderStages::VERTEX_FRAGMENT } else { wgpu::ShaderStages::FRAGMENT },
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: if binding == SH_BINDING { wgpu::TextureViewDimension::D2Array } else { wgpu::TextureViewDimension::D2 },
                multisampled: false,
            },
            count: None,
        };
        let sampler = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        // Binding 2: the camera block ([`Camera::bytes`]); binding 3: the
        // eye ([`eye_of`]), which the vertex stage reads for the atmosphere
        // (`h3_scatter`).
        let frame = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("h3 frame"),
            entries: &[
                [uniform(0, wgpu::ShaderStages::VERTEX_FRAGMENT), sampler(1), uniform(2, wgpu::ShaderStages::VERTEX_FRAGMENT), uniform(3, wgpu::ShaderStages::VERTEX_FRAGMENT)].as_slice(),
                // Bindings 4 to 11: the lights and the live sun
                // (`crate::lights::BINDINGS`).
                crate::lights::layout_entries().as_slice(),
            ]
            .concat(),
        });
        let mut entries = vec![uniform(0, wgpu::ShaderStages::VERTEX_FRAGMENT)];
        entries.extend((1..=SH_BINDING).map(texture));
        entries.extend([ENV_BINDING, ENV_SECOND].map(|binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::Cube, multisampled: false },
            count: None,
        }));
        entries.push(sampler(16));
        let batch = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("h3 batch"), entries: &entries });
        Self { frame, batch }
    }
}

/// The family's WGSL: Halo 1's common pieces and view block, the lightmap
/// evaluator, the lights ([`crate::lights::wgsl`]), then the family's
/// body.
pub fn source(family: Family) -> String {
    let body = match family {
        Family::Standard | Family::Terrain | Family::Halogram | Family::Decal => super::STANDARD,
    };
    format!("{}\n{}\n{}\n{}\n{body}", native_render::family::VIEW, shaders::psh::LIGHTMAP_WGSL, crate::lights::wgsl(), native_render::surface_fog::WGSL)
}

/// The vertex attributes of [`native_render::world::WorldVertex`] the family reads:
/// position, base UV, lightmap UV, normal, binormal, tangent.
pub fn vertex_attributes() -> [wgpu::VertexAttribute; 6] {
    use native_render::world::WorldVertex as W;
    let at = |format, offset: usize, shader_location| wgpu::VertexAttribute { format, offset: offset as u64, shader_location };
    [
        at(wgpu::VertexFormat::Float32x3, std::mem::offset_of!(W, position), 0),
        at(wgpu::VertexFormat::Float32x2, std::mem::offset_of!(W, uv), 1),
        at(wgpu::VertexFormat::Float32x2, std::mem::offset_of!(W, lightmap_uv), 2),
        at(wgpu::VertexFormat::Float32x3, std::mem::offset_of!(W, normal), 3),
        at(wgpu::VertexFormat::Float32x3, std::mem::offset_of!(W, binormal), 4),
        at(wgpu::VertexFormat::Float32x3, std::mem::offset_of!(W, tangent), 5),
    ]
}

/// The colour blend of `mode` as default.xex's blend setter 0x82196118
/// sets it (docs/games/h3/materials.md, "Blend modes"): `Ok(None)` for
/// opaque (blending off, 0x82168b98 with 0), `Err` for a mode it does not
/// set a blend for (11 and 12) or past its switch. The Xenos factors map
/// one to one (`1` One, `0` Zero, `4` Src, `6` SrcAlpha, `7`
/// OneMinusSrcAlpha, `8` Dst, `10` DstAlpha); with separate alpha off
/// (0x82168b98 copies the colour fields into the alpha's) alpha blends by
/// the same factors.
pub fn blend_state(mode: BlendMode) -> Result<Option<wgpu::BlendState>, BlendMode> {
    use wgpu::BlendFactor as F;
    use wgpu::BlendOperation as Op;
    let (operation, src_factor, dst_factor) = match mode.0 {
        0 => return Ok(None),
        1 => (Op::Add, F::One, F::One),
        2 => (Op::Add, F::Dst, F::Zero),
        3 => (Op::Add, F::SrcAlpha, F::OneMinusSrcAlpha),
        4 => (Op::Add, F::Dst, F::Src),
        5 | 7 => (Op::Add, F::One, F::OneMinusSrcAlpha),
        6 => (Op::Max, F::One, F::One),
        8 => (Op::Add, F::DstAlpha, F::One),
        9 => (Op::Add, F::SrcAlpha, F::One),
        10 => (Op::Add, F::OneMinusSrcAlpha, F::SrcAlpha),
        _ => return Err(mode),
    };
    let c = wgpu::BlendComponent { src_factor, dst_factor, operation };
    Ok(Some(wgpu::BlendState { color: c, alpha: c }))
}

/// The primitive, depth and colour state of a family's pipeline for
/// `mode` ([`pipeline`]), and what its world packets report
/// ([`H3World::described`]). The sorted queue calls 0x825a4e88 with 2
/// at 0x8217f868, culling back faces. Converted BSP triangles wind CCW
/// about the front normal (`fix_winding`). Projected decals use their own
/// pass. An opaque mode writes depth, a blended one tests it and writes none,
/// as the sorted transparents do. A mode with no traced blend draws
/// opaque ([`blend_state`]; the load names it).
fn states(
    color: wgpu::TextureFormat,
    depth: Option<wgpu::TextureFormat>,
    stencil: &wgpu::StencilState,
    family: Family,
    mode: BlendMode,
) -> (wgpu::PrimitiveState, Option<wgpu::DepthStencilState>, wgpu::ColorTargetState) {
    let blend = blend_state(mode).unwrap_or(None);
    let cull_mode = (family != Family::Decal && blend.is_some()).then_some(wgpu::Face::Back);
    (
        wgpu::PrimitiveState { front_face: wgpu::FrontFace::Ccw, cull_mode, ..Default::default() },
        depth.map(|format| wgpu::DepthStencilState {
            format,
            depth_write_enabled: Some(!mode.blended()),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: stencil.clone(),
            bias: Default::default(),
        }),
        wgpu::ColorTargetState { format: color, blend, write_mask: wgpu::ColorWrites::ALL },
    )
}

#[test]
fn sorted_world_culls_backs_and_keeps_the_blend_and_depth_test() {
    use wgpu::TextureFormat::{Depth32Float, Rgba8Unorm};
    let state = |family, mode| states(Rgba8Unorm, Some(Depth32Float), &Default::default(), family, mode);
    for (family, mode) in [
        (Family::Standard, BlendMode::ADDITIVE),
        (Family::Standard, BlendMode::PRE_MULTIPLIED_ALPHA),
        (Family::Halogram, BlendMode::ADDITIVE),
    ] {
        let (primitive, depth, target) = state(family, mode);
        assert_eq!(primitive.front_face, wgpu::FrontFace::Ccw);
        assert_eq!(primitive.cull_mode, Some(wgpu::Face::Back));
        let depth = depth.unwrap();
        assert_eq!(depth.depth_compare, Some(wgpu::CompareFunction::LessEqual));
        assert_eq!(depth.depth_write_enabled, Some(false));
        assert_eq!(target.blend, blend_state(mode).unwrap());
    }
    for (family, mode) in [
        (Family::Standard, BlendMode::OPAQUE),
        (Family::Terrain, BlendMode::OPAQUE),
        (Family::Decal, BlendMode::ADDITIVE),
        (Family::Standard, BlendMode(11)),
    ] {
        assert_eq!(state(family, mode).0.cull_mode, None);
    }
}

/// The stored shader determines the opaque fragment entry point. The
/// pipeline key includes it so plain walls, panels and animated materials
/// in the same family can never inherit one another's programs.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
enum Fragment {
    General,
    Solid,
    Cutout,
    Panel,
    Ground,
}

impl Fragment {
    fn of(s: &Halo3Shader) -> Self {
        if s.blend_mode.blended() || s.self_illum.is_some()
            || s.fresnel.is_some() || s.overlay.is_some() || s.warp.is_some() || s.scroll.is_some()
            || s.cook.is_some() || s.albedo != h3_tags::shader::Albedo::Default
        {
            return Self::General;
        }
        if s.alpha_test.is_some() {
            // A single alpha map and a flat diffuse layer (including
            // swaying foliage). Other looks can need a second mask,
            // perturbed coordinates or a specular lobe.
            return if s.family == Family::Standard && s.alpha_multiply.is_none()
                && s.layers.first().is_some_and(|l| !l.bump)
                && s.parallax.is_none() && s.phong.is_none() && s.env.is_none()
            {
                Self::Cutout
            } else {
                Self::General
            };
        }
        match s.family {
            Family::Standard if s.env.is_none() => {
                if s.phong.is_some() { Self::Panel } else { Self::Solid }
            }
            Family::Terrain if s.phong.is_none() => Self::Ground,
            _ => Self::General,
        }
    }

    fn entry(self) -> &'static str {
        match self {
            Self::General => "fs_main",
            Self::Solid => "fs_solid",
            Self::Cutout => "fs_cutout",
            Self::Panel => "fs_panel",
            Self::Ground => "fs_ground",
        }
    }
}

#[test]
fn opaque_entries_only_route_simple_diffuse_cutouts_to_the_coverage_test() {
    use h3_tags::shader::{Albedo, SelfIllum};
    let solid = Halo3Shader::default();
    assert_eq!(Fragment::of(&solid), Fragment::Solid);
    let ground = Halo3Shader { family: Family::Terrain, ..solid.clone() };
    assert_eq!(Fragment::of(&ground), Fragment::Ground);
    let foliage = Halo3Shader { alpha_test: Some(Some(1)), sway: Some(0.3), ..solid.clone() };
    assert_eq!(Fragment::of(&foliage), Fragment::Cutout);
    let mut bumped = foliage.clone();
    bumped.layers[0].bump = true;
    for other in [
        bumped,
        Halo3Shader { alpha_multiply: Some(2), ..foliage.clone() },
        Halo3Shader { family: Family::Terrain, ..foliage.clone() },
        Halo3Shader { self_illum: Some(SelfIllum::default()), ..foliage },
        Halo3Shader { self_illum: Some(SelfIllum::default()), ..solid.clone() },
        Halo3Shader { albedo: Albedo::DetailBlend, ..solid.clone() },
        Halo3Shader { family: Family::Decal, ..solid.clone() },
        Halo3Shader { family: Family::Halogram, ..solid },
        Halo3Shader { blend_mode: BlendMode::ALPHA_BLEND, ..ground },
    ] {
        assert_eq!(Fragment::of(&other), Fragment::General);
    }
}

#[test]
fn opaque_entries_validate_with_the_shared_lighting_functions() {
    let code = opaque_source(Family::Standard);
    let module = naga::front::wgsl::parse_str(&code).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&code)));
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&code)));
    for choice in [Fragment::General, Fragment::Solid, Fragment::Cutout, Fragment::Panel, Fragment::Ground] {
        assert!(module.entry_points.iter().any(|e| e.name == choice.entry() && e.stage == naga::ShaderStage::Fragment));
    }
}

fn opaque_source(family: Family) -> String {
    format!("{}\n{}", source(family), include_str!("opaque.wgsl"))
}

/// The pipeline of `family` drawn with blend `mode` over the structure's
/// vertices ([`states`]).
pub fn pipeline(
    device: &wgpu::Device,
    layouts: &Layouts,
    family: Family,
    mode: BlendMode,
    color: wgpu::TextureFormat,
    depth: Option<wgpu::TextureFormat>,
    stencil: &wgpu::StencilState,
) -> wgpu::RenderPipeline {
    pipeline_for(device, layouts, family, mode, color, depth, stencil, Fragment::General)
}

fn pipeline_for(
    device: &wgpu::Device,
    layouts: &Layouts,
    family: Family,
    mode: BlendMode,
    color: wgpu::TextureFormat,
    depth: Option<wgpu::TextureFormat>,
    stencil: &wgpu::StencilState,
    fragment: Fragment,
) -> wgpu::RenderPipeline {
    let code = if fragment == Fragment::General { source(family) } else { opaque_source(family) };
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(fragment.entry()),
        source: wgpu::ShaderSource::Wgsl(code.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("h3 layout"),
        bind_group_layouts: &[Some(&layouts.frame), Some(&layouts.batch)],
        immediate_size: 0,
    });
    let attributes = vertex_attributes();
    let (primitive, depth_stencil, target) = states(color, depth, stencil, family, mode);
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("h3 pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<native_render::world::WorldVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &attributes,
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some(fragment.entry()),
            compilation_options: Default::default(),
            targets: &[Some(target)],
        }),
        primitive,
        depth_stencil,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

type Built = (Family, BlendMode, Fragment, wgpu::TextureFormat, wgpu::TextureFormat, wgpu::StencilState);

/// The Texture Filtering row's anisotropy clamps, in the order of
/// [`H3World`]'s view groups: Retail's own (none), then 4x, 8x and 16x.
pub const WRAP_CLAMPS: [Option<u16>; 4] = [None, Some(4), Some(8), Some(16)];

/// The sampler the family's maps (base, detail, bump, blend) read through:
/// trilinear and repeating, its anisotropy the Texture Filtering row's
/// clamp (`options::TextureFiltering::clamp`) as Halo 2's plain world
/// fetches are raised (`program::raised_sampler_descriptor`); 1 at Retail.
pub fn wrap_sampler(clamp: Option<u16>) -> wgpu::SamplerDescriptor<'static> {
    wgpu::SamplerDescriptor {
        label: Some("h3 wrap"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        anisotropy_clamp: clamp.unwrap_or(1).max(1),
        ..Default::default()
    }
}

/// The index into [`WRAP_CLAMPS`] of the row now drawing.
pub fn wrap_index() -> usize {
    let now = native_render::options::texture_filtering_clamp();
    WRAP_CLAMPS.iter().position(|&c| c == now).unwrap_or(0)
}

/// A level's Halo 3 materials, bound.
pub struct H3World {
    looks: HashMap<u16, H3Look>,
    layouts: Layouts,
    frame: wgpu::Buffer,
    /// The view group with each of [`WRAP_CLAMPS`]' samplers: the row's
    /// change reaches the next batch bound, and makes no pipeline.
    frame_groups: Vec<wgpu::BindGroup>,
    /// Each drawn material's own group (uniform, maps, SH layers): its
    /// batches' and its transparent parts'. Index 0 reads the level's own
    /// bundle, index 1 ours (empty when ours is not baked).
    material_groups: [HashMap<Group, wgpu::BindGroup>; 2],
    panels: reflections::Panels,
    /// The materials whose self-illumination colours move with time: their
    /// batch blocks, written each frame ([`H3World::frame_write`]).
    lives: Vec<crate::colour_fns::Live>,
    /// The materials that follow the camera's cluster: their batch blocks
    /// and camera atmosphere tables, whose slot's setting is written each
    /// frame ([`H3World::frame_write`], [`crate::camera_atmosphere`]).
    cameras: Vec<(wgpu::Buffer, Vec<h3_tags::shader::Atmosphere>)>,
    /// Per world batch, its material when the material is a look here.
    batch_materials: Vec<Option<Group>>,
    pipelines: HashMap<Built, wgpu::RenderPipeline>,
    /// The camera block ([`Camera::bytes`]): `start` until [`H3World::drive`]
    /// gives the level its luminance feedback, then the feedback's.
    camera: wgpu::Buffer,
    start: Camera,
    driver: Option<std::sync::Arc<std::sync::Mutex<crate::exposure::Driver>>>,
    /// Each of [`WRAP_CLAMPS`]' samplers, which the view groups bind.
    wraps: Vec<wgpu::Sampler>,
    lights: WorldLights,
}

/// What the view group binds at [`crate::lights::BINDINGS`], and the
/// level's sun.
struct WorldLights {
    /// The light list ([`crate::lights::bytes`]).
    list: wgpu::Buffer,
    fallback: crate::lights::Fallback,
    bound: crate::lights::Bound,
    to_sun: Option<[f32; 3]>,
    direct: Option<[f32; 3]>,
}

impl WorldLights {
    fn new(device: &wgpu::Device, bundle: Option<&Bundle>) -> Self {
        let fallback = crate::lights::Fallback::new(device);
        let bound = crate::lights::Bound::now(device, &fallback);
        let to_sun = bundle.and_then(crate::lights::sky_sun);
        if bundle.is_some() && to_sun.is_none() {
            logging::warn_once!(target: "native_render", "halo 3 level: its lightmap bundle names no sky sun (import it again), so it has no live sun: no Dynamic sun, Sun Glare or sun on the clouds");
        }
        let direct = bundle.and_then(|b| b.manifest.sky_sun).map(|sun| sun.colour);
        Self { list: crate::lights::list_buffer(device, "h3 world lights"), fallback, bound, to_sun, direct }
    }

    /// The view group with each of `wraps`.
    fn frame_groups(
        &self, device: &wgpu::Device, layouts: &Layouts, frame: &wgpu::Buffer, camera: &wgpu::Buffer, wraps: &[wgpu::Sampler],
    ) -> Vec<wgpu::BindGroup> {
        wraps
            .iter()
            .map(|wrap| {
                let mut entries = vec![
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: frame, offset: 0, size: wgpu::BufferSize::new(FRAME_BYTES) }),
                    },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(wrap) },
                    wgpu::BindGroupEntry { binding: 2, resource: camera.as_entire_binding() },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: frame, offset: EYE_OFFSET, size: wgpu::BufferSize::new(EYE_BYTES) }),
                    },
                ];
                entries.extend(self.bound.entries(&self.list));
                device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("h3 frame"), layout: &layouts.frame, entries: &entries })
            })
            .collect()
    }
}

impl H3World {
    /// Binds `looks` (by material) over `world`'s batches and transparent
    /// parts. `map_image` gives a map by its key ([`Halo3Shader::maps`])
    /// with the curve its fetch reads it through, from the BSP's texture
    /// pack; `bundle` is the BSP's Halo 3 lightmap bundle, `ours` our bake
    /// of the level when there is one (docs/games/h3/lighting.md, "Our
    /// bake"); `fog` the
    /// level's ([`surface_atmosphere`]). `None` when no batch or
    /// transparent part names one of the looks.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: &World,
        looks: HashMap<u16, H3Look>,
        map_image: &mut dyn FnMut(u64) -> Option<(Image, Curve)>,
        bundle: Option<&Bundle>,
        ours: Option<&Bundle>,
        camera: Camera,
        fog: LevelFog,
    ) -> Option<Self> {
        Self::with_reflections(device, queue, world, looks, map_image, bundle, ours, camera, fog, &Reflections::default())
    }

    /// Install draws after [`split_reflections`] has grouped the same world's
    /// opaque batches by their two local probes.
    #[allow(clippy::too_many_arguments)]
    pub fn with_reflections(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: &World,
        looks: HashMap<u16, H3Look>,
        map_image: &mut dyn FnMut(u64) -> Option<(Image, Curve)>,
        bundle: Option<&Bundle>,
        ours: Option<&Bundle>,
        camera: Camera,
        fog: LevelFog,
        reflections: &Reflections,
    ) -> Option<Self> {
        let level = crate::objects::level();
        Self::in_level(device, queue, world, looks, map_image, bundle, ours, camera, fog, reflections, level.as_deref())
    }

    /// [`Self::with_reflections`] with the maps of `level`, which need not be
    /// the one on show.
    #[allow(clippy::too_many_arguments)]
    pub fn in_level(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: &World,
        looks: HashMap<u16, H3Look>,
        map_image: &mut dyn FnMut(u64) -> Option<(Image, Curve)>,
        bundle: Option<&Bundle>,
        ours: Option<&Bundle>,
        camera: Camera,
        fog: LevelFog,
        reflections: &Reflections,
        level: Option<&crate::objects::Level>,
    ) -> Option<Self> {
        let mut drawn = std::collections::BTreeMap::new();
        let batch_materials = world.batches.iter().enumerate().map(|(i, b)| {
            let material = b.material;
            looks.get(&material)?;
            let pair = reflections.pair(i);
            let group = (material, pair.map(|p| p.keys));
            drawn.insert(group, pair);
            Some(group)
        }).collect();
        for t in &world.transparents {
            if looks.contains_key(&t.material) {
                drawn.insert((t.material, None), None);
            }
        }
        if drawn.is_empty() {
            return None;
        }
        if bundle.is_none() {
            logging::warn_once!(target: "native_render", "halo 3 materials have no lightmap bundle: they draw in white light");
        }
        for (m, _) in drawn.keys() {
            let mode = looks[m].shader.blend_mode;
            if blend_state(mode).is_err() {
                logging::warn_once!(target: "native_render", "halo 3 blend mode {} is not one default.xex's blend setter blends: drawn opaque", mode.0);
            }
        }
        let layouts = Layouts::new(device);
        let frame = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("h3 frame"),
            size: EYE_OFFSET + EYE_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let camera_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("h3 camera"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&camera_buffer, 0, bytemuck::cast_slice(&camera.bytes()));
        let wraps: Vec<wgpu::Sampler> = WRAP_CLAMPS.iter().map(|&clamp| device.create_sampler(&wrap_sampler(clamp))).collect();
        let lights = WorldLights::new(device, bundle);
        let frame_groups = lights.frame_groups(device, &layouts, &frame, &camera_buffer, &wraps);
        let defaults = Defaults::new(device, queue);
        // The level's maps, which the object parts read too: one upload a
        // map. A world with no level keeps its own.
        let mut local = MapCache::new();
        let mut shared = level.map(|l| l.maps.lock().unwrap_or_else(|e| e.into_inner()));
        let maps: &mut MapCache = match shared.as_deref_mut() {
            Some(m) => {
                m.for_device(device);
                m
            }
            None => &mut local,
        };
        // Each bundle's groups: the level's own (Halo 3's converted
        // bundle) and ours, which the Lighting row picks between
        // ([`H3World::bound`]).
        let mut panels = reflections::Panels::default();
        let mut groups_of = |bundle: Option<&Bundle>, index: usize| {
            let mut material_groups = HashMap::with_capacity(drawn.len());
            let mut lives: Vec<crate::colour_fns::Live> = Vec::new();
            let mut cameras: Vec<(wgpu::Buffer, Vec<h3_tags::shader::Atmosphere>)> = Vec::new();
            let mean = {
                let levels: Vec<&ShLevel> = bundle.iter().flat_map(|b| b.sh_pages.iter().filter_map(|p| p.mips.first())).collect();
                let m = mean_texel(&levels).map(|k| [k.map(f16_pack)]);
                Page { layers: sh_texture(device, queue, 1, 1, [&m[0], &m[1], &m[2], &m[3]], "h3 mean light") }
            };
            let atlas = if looks.values().any(|l| l.shader.per_vertex) {
                let a = bundle.and_then(atlas_texels).map(|(w, h, l)| {
                    Page { layers: sh_texture(device, queue, w, h, [&l.sh[0], &l.sh[1], &l.sh[2], &l.sh[3]], "h3 stream atlas") }
                });
                if a.is_none() && bundle.is_some() {
                    logging::warn_once!(target: "native_render", "halo 3 parts lit per vertex have no vertex streams in the bundle: they draw with its mean light");
                }
                a
            } else {
                None
            };
            let mut pages: HashMap<u32, Page> = HashMap::new();
            for (&(m, keys), &pair) in &drawn {
                let s = &looks[&m].shader;
                let page = if s.per_vertex { atlas.clone() } else { s.page.and_then(|p| {
                    if let std::collections::hash_map::Entry::Vacant(e) = pages.entry(p) {
                        let sp = bundle?.sh_pages.iter().find(|q| q.index == p)?;
                        let l = sp.mips.first()?;
                        let layers = sh_texture(device, queue, sp.width, sp.height, [&l.sh[0], &l.sh[1], &l.sh[2], &l.sh[3]], "h3 sh page");
                        e.insert(Page { layers });
                    }
                    pages.get(&p).cloned()
                }) };
                let lit = page.is_some();
                let page = page.unwrap_or_else(|| mean.clone());
                if reads_change_colours(s) {
                    logging::warn_once!(target: "native_render", "halo 3 structure materials that read change colours draw them white: a structure part has no object");
                }
                let (group, live, buffer, panel) = batch_group(device, queue, &layouts, &defaults, s, &page.layers, &mut *maps, map_image, keys, |curves, bumps| {
                    let mut u = batch_uniform(s, lit, curves, bumps);
                    if let Some(phong) = s.phong {
                        u[PHONG..COOK].copy_from_slice(phong.rows().as_flattened());
                        if let Some(tint) = phong.dynamic && reflections::panel(s, lit) {
                            u[PHONG + 15] = 1.0;
                            u[ENV + 4..ENV + 8].copy_from_slice(&tint);
                        }
                        if let (Some(tint), Some(pair)) = (phong.dynamic, pair) {
                            reflections::put(&mut u, tint, pair);
                        }
                    }
                    put_atmosphere(&mut u, &surface_atmosphere(s, fog));
                    u
                });
                lives.extend(live);
                if let Some(panel) = panel {
                    panels.insert(index, (m, keys), panel);
                }
                // A material that follows the camera's cluster takes its
                // slot's setting each frame ([`H3World::frame_write`]).
                if fog == LevelFog::Halo3 && s.camera_atmospheres.len() > 1 {
                    cameras.push((buffer, s.camera_atmospheres.clone()));
                }
                material_groups.insert((m, keys), group);
            }
            (material_groups, lives, cameras)
        };
        let (own, mut lives, mut cameras) = groups_of(bundle, 0);
        let ours = match ours {
            Some(o) => {
                let (groups, more, more_cameras) = groups_of(Some(o), 1);
                lives.extend(more);
                cameras.extend(more_cameras);
                groups
            }
            None => HashMap::new(),
        };
        let material_groups = [own, ours];
        Some(Self { looks, layouts, frame, frame_groups, material_groups, panels, lives, cameras, batch_materials, pipelines: HashMap::new(), camera: camera_buffer, start: camera, driver: None, wraps, lights })
    }

    /// Binds the view group again when the device's sun or the latest
    /// published local lights are other objects than the group's
    /// ([`crate::lights::Bound`]).
    fn rebind(&mut self, device: &wgpu::Device) {
        self.panels.rebind(device, &self.layouts);
        let now = crate::lights::Bound::now(device, &self.lights.fallback);
        if now != self.lights.bound {
            self.lights.bound = now;
            self.frame_groups = self.lights.frame_groups(device, &self.layouts, &self.frame, &self.camera, &self.wraps);
        }
    }

    /// Drives the camera block from the level's luminance feedback, the
    /// law of `bundle`'s camera exposure ([`crate::exposure::Driver`]),
    /// from its first stops; the frame graph measures the frames drawn
    /// for it. Nothing without a camera exposure: the start camera holds.
    pub fn drive(&mut self, bundle: Option<&Bundle>) {
        self.driver = crate::exposure::Driver::shared(bundle);
        if let Some(d) = &self.driver {
            self.start = d.lock().unwrap_or_else(|e| e.into_inner()).camera();
        }
    }

    /// The camera the next frame draws with: the driver's, stepped for
    /// the time since the last, else the start camera.
    pub fn camera(&self) -> Camera {
        let camera = match &self.driver {
            Some(d) => d.lock().unwrap_or_else(|e| e.into_inner()).frame(),
            None => self.start,
        };
        Camera { time: clock_seconds(), ..camera }
    }

    /// The look of `material`.
    pub fn look(&self, material: u16) -> Option<&H3Look> {
        self.looks.get(&material)
    }

    /// `material`'s pipeline for these formats, the view group (with the
    /// Texture Filtering row's sampler, [`wrap_index`]) and its own group,
    /// when the pipelines are made.
    fn bound(
        &self,
        key: Group,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState,
    ) -> Option<(&wgpu::RenderPipeline, &wgpu::BindGroup, &wgpu::BindGroup)> {
        let s = &self.looks.get(&key.0)?.shader;
        let pipeline = self.pipelines.get(&(s.family, s.blend_mode, Fragment::of(s), color, depth, stencil.clone()))?;
        let index = self.bundle_index();
        let group = self.panels.bound(index, &key).or_else(|| self.material_groups[index].get(&key))
            .or_else(|| self.material_groups[0].get(&key))?;
        Some((pipeline, &self.frame_groups[wrap_index()], group))
    }

    fn bundle_index(&self) -> usize {
        usize::from(crate::bundles::now(!self.material_groups[1].is_empty()) == crate::bundles::Pick::Ours)
    }

    /// The view block's buffer, offset and bytes for `view` (Halo 1's
    /// layout, [`native_render::family::frame_bytes`]), with the eye's block
    /// ([`eye_of`]) after it: what the sorted pass writes, the camera
    /// block being the world pass's for the frame.
    pub fn view_write(&self, view: &ViewInputs) -> (wgpu::Buffer, u64, Vec<u8>) {
        self.view_write_for(view, false)
    }

    fn view_write_for(&self, view: &ViewInputs, replay: bool) -> (wgpu::Buffer, u64, Vec<u8>) {
        let mut bytes = bytemuck::cast_slice(&native_render::family::frame_bytes(view)).to_vec();
        bytes.resize(EYE_OFFSET as usize, 0);
        let mut eye = eye_of(view);
        eye[3] = eye_mode(replay, self.panels.active);
        bytes.extend_from_slice(bytemuck::cast_slice(&eye));
        (self.frame.clone(), 0, bytes)
    }

    /// The draws of `parts` (in the sorted list's order) that are
    /// transparent parts of a look here, each with its pipeline and groups
    /// for these formats (no stencil: the sorted pass tests none), in that
    /// order. A part of `world` that is not a transparent cluster part of a
    /// look draws nothing; `None` when the pipelines cannot be made (a
    /// multiview pass).
    pub fn transparent_draws(
        &mut self,
        device: &wgpu::Device,
        world: &World,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        parts: &[(native_render::world::Owner, u32)],
    ) -> Option<Vec<TransparentDraw>> {
        let stencil = wgpu::StencilState::default();
        if !self.pipelines(device, color, depth, &stencil) {
            return None;
        }
        let frame = self.frame_groups[wrap_index()].clone();
        Some(
            parts
                .iter()
                .filter_map(|&(owner, part)| {
                    let t = world.transparent(owner, part).filter(|t| matches!(t.owner, native_render::world::Owner::Cluster(_)))?;
                    let (pipeline, _, group) = self.bound((t.material, None), color, depth, &stencil)?;
                    Some(TransparentDraw {
                        pipeline: pipeline.clone(),
                        frame: frame.clone(),
                        group: group.clone(),
                        indices: t.first_index..t.first_index + t.index_count,
                    })
                })
                .collect(),
        )
    }
}

impl ShaderFamily for H3World {
    fn live_probe(&self, material: u16) -> bool {
        self.panels.requested(self.bundle_index(), material)
    }

    fn name(&self) -> &'static str {
        NAME
    }

    /// The unit vector towards the sun the level's sky names
    /// ([`crate::lights::sky_sun`]): the sun the Dynamic lighting row
    /// casts on the level, and the Sun Glare's and the clouds'. `None` for
    /// a bundle that names no sky sun.
    fn to_sun(&self) -> Option<[f32; 3]> {
        self.lights.to_sun
    }

    /// The light list as the view's world stage leaves it under Dynamic:
    /// the view's lights ([`crate::lights::current`]) nearest `eye`,
    /// live, each with its record in `published` (the frame's local
    /// shadows, [`native_render::local_shadows::published`]). Written after
    /// [`H3World::frame_write`]'s, which is not live.
    fn lights_write(&self, eye: [f32; 3], published: Option<&native_render::local_shadows::Published>) -> Option<Write> {
        let slots = published.map(|p| &*p.slots);
        Some((self.lights.list.clone(), 0, crate::lights::bytes(&crate::lights::current(), eye, slots, true, crate::day::Day::now(false), self.lights.direct)))
    }

    /// Whether `material` draws as a Halo 3 look.
    fn has(&self, material: u16) -> bool {
        self.looks.contains_key(&material)
    }

    /// Whether batch `index` has its group.
    fn has_batch(&self, index: usize) -> bool {
        self.batch_materials.get(index).is_some_and(Option::is_some)
    }

    /// Makes the pipelines of every look (its family and blend mode) for
    /// these formats and stencil state, once each. A multiview pass makes
    /// none.
    fn pipelines(
        &mut self,
        device: &wgpu::Device,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState,
    ) -> bool {
        if native_render::program::drawing_multiview() {
            logging::warn_once!(target: "native_render", "halo 3 parts are not drawn in a multiview pass yet");
            return false;
        }
        self.rebind(device);
        for look in self.looks.values() {
            let (family, mode) = (look.shader.family, look.shader.blend_mode);
            let fragment = Fragment::of(&look.shader);
            self.pipelines
                .entry((family, mode, fragment, color, depth, stencil.clone()))
                .or_insert_with(|| pipeline_for(device, &self.layouts, family, mode, color, Some(depth), stencil, fragment));
        }
        true
    }

    /// Batch `index`'s pipeline, view group and own group, when the
    /// pipelines for these formats are made.
    fn batch(
        &self,
        index: usize,
        material: u16,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState,
    ) -> Option<(&wgpu::RenderPipeline, &wgpu::BindGroup, &wgpu::BindGroup)> {
        let key = self.batch_materials.get(index).copied().flatten()?;
        (key.0 == material).then_some(())?;
        self.bound(key, color, depth, stencil)
    }

    /// What a world packet drawing `material`'s batches reports to the
    /// pass it joins ([`states`]).
    fn described(
        &self,
        material: u16,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState,
    ) -> Option<gfx::pipeline::PipelineKey> {
        let look = self.looks.get(&material)?;
        let (primitive, depth_stencil, color_target) = states(color, Some(depth), stencil, look.shader.family, look.shader.blend_mode);
        Some(gfx::pipeline::PipelineKey {
            shader: native_render::program::WORLD_FAMILY_PROGRAM,
            vertex_buffers: Vec::new(),
            primitive,
            depth_stencil,
            color_target,
            samples: 1,
            multiview: false,
        })
    }

    /// The view group's writes for `view`: the view block with the eye's
    /// ([`H3World::view_write`]), the camera block ([`H3World::camera`])
    /// and the light list, not live (the view's lights with no shadow:
    /// [`H3World::lights_write`] makes it live under Dynamic).
    fn frame_write(&self, view: &ViewInputs) -> Vec<Write> {
        let camera = self.camera();
        *CURRENT.lock().unwrap_or_else(|e| e.into_inner()) = Some(camera);
        let eye = eye_of(view);
        let lights = crate::lights::bytes(&crate::lights::current(), [eye[0], eye[1], eye[2]], None, false, None, None);
        let mut writes = vec![
            self.view_write(view),
            (self.camera.clone(), 0, bytemuck::cast_slice(&camera.bytes()).to_vec()),
            (self.lights.list.clone(), 0, lights),
        ];
        writes.extend(self.lives.iter().flat_map(|l| l.writes(camera.time)));
        writes.extend(camera_writes(&self.cameras, crate::camera_atmosphere::slot()));
        writes
    }

    /// The opaque pass has already set the exposure, animation time and
    /// light list. Running frame_write again would clear the live sun and
    /// shadow slots for both the reflection and the later transparent pass.
    fn replay_write(&self, view: &ViewInputs) -> Vec<Write> {
        vec![self.view_write_for(view, true)]
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// The family's name in the program set.
pub const NAME: &str = "halo 3";

/// Binds the level's stored Halo 3 shaders (`looks`, by material) to
/// `set`'s world batches, lit by the BSP's Halo 3 lightmap `bundle` or,
/// under Dynamic, by `ours` ([`crate::bundles::pick`],
/// [`H3World`]), under the level's `fog`, and drives its camera block
/// from the luminance feedback ([`H3World::drive`]). Without a batch of
/// theirs it holds nothing.
#[allow(clippy::too_many_arguments)]
pub fn install(
    set: &mut ProgramSet,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    world: &World,
    looks: HashMap<u16, H3Look>,
    map_image: &mut dyn FnMut(u64) -> Option<(Image, Curve)>,
    bundle: Option<&Bundle>,
    ours: Option<&Bundle>,
    fog: LevelFog,
    reflections: &Reflections,
) {
    let level = crate::objects::level();
    install_in(set, device, queue, world, looks, map_image, bundle, ours, fog, reflections, level.as_deref());
}

/// [`install`] with the maps of `level`, which need not be the one on show:
/// a host makes one level ready while it draws another.
#[allow(clippy::too_many_arguments)]
pub fn install_in(
    set: &mut ProgramSet,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    world: &World,
    looks: HashMap<u16, H3Look>,
    map_image: &mut dyn FnMut(u64) -> Option<(Image, Curve)>,
    bundle: Option<&Bundle>,
    ours: Option<&Bundle>,
    fog: LevelFog,
    reflections: &Reflections,
    level: Option<&crate::objects::Level>,
) {
    let mut family = H3World::in_level(device, queue, world, looks, map_image, bundle, ours, Camera::of(bundle), fog, reflections, level);
    if let Some(h) = &mut family {
        h.drive(bundle);
    }
    set.install_family(NAME, family.map(|f| Box::new(f) as Box<dyn ShaderFamily>));
}

/// The Halo 3 transparent parts of `parts` (in the sorted list's order) as
/// draws with the buffers they read: what the sorted pass's Halo 3 stage
/// records (docs/games/h3/materials.md, "Blend modes"). `None` when the
/// world has no Halo 3 looks or their pipelines cannot be made (a
/// multiview pass).
pub fn transparents(
    gpu: &mut GpuWorld,
    device: &wgpu::Device,
    color: wgpu::TextureFormat,
    depth: wgpu::TextureFormat,
    view: &ViewInputs,
    parts: &[(native_render::world::Owner, u32)],
) -> Option<Transparents> {
    gpu.with_family(|h3: &mut H3World, world, vertices, indices| {
        let draws = h3.transparent_draws(device, world, color, depth, parts)?;
        Some(Transparents { frame: h3.view_write(view), vertices: vertices.clone(), indices: indices.clone(), draws })
    })
    .flatten()
}

/// One transparent part's draw ([`H3World::transparent_draws`]), owned so
/// the commands can run after the stage's record.
#[derive(Clone)]
pub struct TransparentDraw {
    pub pipeline: wgpu::RenderPipeline,
    pub frame: wgpu::BindGroup,
    pub group: wgpu::BindGroup,
    /// The part's range of the world's index buffer.
    pub indices: std::ops::Range<u32>,
}

/// The class word of a Halo 3 transparent part's sort key: the guest's
/// normal sort layer's, 2, which a Halo 1 world transparent takes too
/// (`h1_render::look::SortClass::guest_class`: the guest takes the class
/// from a shader's sort layer, layers 0 to 3 giving 3, 1, 2, 0). It sorts
/// before the effects' class (`layer_sort::EFFECT_CLASS`), so every Halo 3
/// transparent part draws before the view's particles, whatever its depth.
pub const SORT_CLASS: i32 = 2;

/// The sort key of a Halo 3 transparent part in the sorted list, as the
/// structure's own transparent parts are keyed (`native_layers_glue`):
/// the class a Halo 1 world transparent takes
/// ([`SORT_CLASS`], **S**: Halo 3's own sort classes are not read), the
/// depth of its bounds' centre along the view, no radius, tie 0.
pub fn sort_key(bounds: &native_render::world::Aabb, camera: [f32; 3], forward: [f32; 3]) -> native_render::layer_sort::SortKey {
    let position = std::array::from_fn(|i| (bounds.min[i] + bounds.max[i]) * 0.5);
    native_render::layer_sort::SortKey {
        class: SORT_CLASS,
        depth: native_render::layer_sort::view_depth(position, camera, forward, 0.0),
        tie: 0,
        plane: None,
        position,
    }
}

/// A view's Halo 3 transparent draws with what they read
/// ([`transparents`]): the view block's write, the structure's
/// vertex and index buffers, the draws in the sorted list's order.
pub struct Transparents {
    pub frame: (wgpu::Buffer, u64, Vec<u8>),
    pub vertices: wgpu::Buffer,
    pub indices: wgpu::Buffer,
    pub draws: Vec<TransparentDraw>,
}

impl Transparents {
    /// The commands that draw them on `color` and `depth`, loaded and
    /// stored: the view block copied in first from a buffer of its own, so
    /// the draws read this view's whatever another view's pass writes,
    /// then the draws in order, each its pipeline, groups and index range.
    /// `stencil`: the depth target has a stencil aspect, kept.
    /// `window`: the split view's window the pass is clipped to
    /// (`ExternalAttachments::window`).
    pub fn encode(
        self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        uploads: &gfx::ring::SubmissionUploads,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        stencil: bool,
        window: Option<gfx::ScissorRect>,
    ) -> (usize, Box<dyn Fn(&mut wgpu::CommandEncoder) + Send>) {
        let count = self.draws.len();
        if count == 0 {
            return (0, Box::new(|_| {}));
        }
        let (frame, offset, bytes) = self.frame;
        // The view block's bytes ride the submission's upload ring: no
        // buffer a view.
        let (staged, staged_at) = uploads.stage(device, queue, &bytes);
        let (color, depth) = (color.clone(), depth.clone());
        let Self { vertices, indices, draws, .. } = self;
        let size = bytes.len() as u64;
        (
            count,
            Box::new(move |encoder: &mut wgpu::CommandEncoder| {
                encoder.copy_buffer_to_buffer(&staged, staged_at, &frame, offset, size);
                fn keep<V>() -> wgpu::Operations<V> {
                    wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }
                }
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("h3 transparents"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &color,
                        depth_slice: None,
                        resolve_target: None,
                        ops: keep(),
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &depth,
                        depth_ops: Some(keep()),
                        stencil_ops: stencil.then(keep),
                    }),
                    timestamp_writes: gfx::timing::pass_stamps("h3 transparents").render(),
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                gfx::external::clip_to_window(&mut pass, window);
                pass.set_vertex_buffer(0, vertices.slice(..));
                pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                for d in &draws {
                    pass.set_pipeline(&d.pipeline);
                    pass.set_bind_group(0, &d.frame, &[]);
                    pass.set_bind_group(1, &d.group, &[]);
                    pass.draw_indexed(d.indices.clone(), 0, 0..1);
                }
            }),
        )
    }
}

/// The writes that put the atmosphere of camera slot `slot` in each
/// camera-following material's batch block (floats [`ATMOSPHERE`] on,
/// 28 of them): what `put_atmosphere` writes.
fn camera_writes(cameras: &[(wgpu::Buffer, Vec<h3_tags::shader::Atmosphere>)], slot: u8) -> Vec<Write> {
    cameras
        .iter()
        .filter_map(|(buffer, table)| {
            let a = h3_tags::shader::pick_atmosphere(table, slot)?;
            let bytes: Vec<u8> = a.iter().flatten().flat_map(|x| x.to_le_bytes()).collect();
            Some((buffer.clone(), (ATMOSPHERE * 4) as u64, bytes))
        })
        .collect()
}

/// The camera the world last drew with ([`H3World::frame_write`]).
static CURRENT: std::sync::Mutex<Option<Camera>> = std::sync::Mutex::new(None);

/// The camera the world's Halo 3 materials last drew with: what the
/// object parts draw with, so both take the one exposure. `None` before
/// the first.
pub fn current_camera() -> Option<Camera> {
    *CURRENT.lock().unwrap_or_else(|e| e.into_inner())
}

/// A cube texture from `image`, a cube's six faces stacked down one RGBA
/// texture (`h3_convert::water::texture`, each level stacked the same way):
/// face `k` of level `m` is the `k`th sixth of its rows.
pub(crate) fn cube_texture(device: &wgpu::Device, queue: &wgpu::Queue, image: &Image, label: &str) -> wgpu::TextureView {
    let side = image.width.max(1);
    let levels: Vec<&Vec<u8>> = std::iter::once(&image.rgba).chain(image.mips.iter()).collect();
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 6 },
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (m, data) in levels.iter().enumerate() {
        let w = (side >> m).max(1);
        let face = (w * w * 4) as usize;
        for k in 0..6u32 {
            let Some(bytes) = data.get(k as usize * face..(k as usize + 1) * face) else { break };
            queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: m as u32, origin: wgpu::Origin3d { x: 0, y: 0, z: k }, aspect: wgpu::TextureAspect::All },
                bytes,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(w) },
                wgpu::Extent3d { width: w, height: w, depth_or_array_layers: 1 },
            );
        }
    }
    tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::Cube), ..Default::default() })
}

/// Map `key` of `pack` as an image and its curve; `None` when the pack
/// lacks it. With `bc` (the device takes BC textures, [`takes_bc`]) a DXT
/// map whose size fits blocks is kept as its blocks alone: its RGBA levels
/// are not decoded (they would be about four times the blocks, held on the
/// CPU and, were they uploaded, on the GPU).
pub fn pack_image(pack: &level_packs::texture_pack::Pack, key: u64, bc: bool) -> Option<(Image, Curve)> {
    texture_image(pack.get(key)?, bc)
}

pub(crate) fn texture_image(t: &level_packs::texture_pack::Texture, bc: bool) -> Option<(Image, Curve)> {
    use level_packs::texture_pack::Format;
    let format = match t.format {
        Format::Bc1 => Some(wgpu::TextureFormat::Bc1RgbaUnorm),
        Format::Bc2 => Some(wgpu::TextureFormat::Bc2RgbaUnorm),
        Format::Bc3 => Some(wgpu::TextureFormat::Bc3RgbaUnorm),
        Format::Bc5 | Format::Rgba8 => None,
    };
    if let Some(f) = format.filter(|_| bc && t.width.is_multiple_of(4) && t.height.is_multiple_of(4)) {
        let image = Image::from_rgba(t.width, t.height, Vec::new(), vec![Vec::new(); t.levels.len().saturating_sub(1)]).with_blocks(f, t.levels.clone());
        if image.blocks.is_some() {
            return Some((image, t.curve));
        }
    }
    let mut levels = t.rgba_levels();
    let rgba = levels.remove(0);
    let image = Image::from_rgba(t.width, t.height, rgba, levels);
    let image = match format {
        Some(f) => image.with_blocks(f, t.levels.clone()),
        None => image,
    };
    Some((image, t.curve))
}

#[cfg(test)]
mod map_tests {
    use super::*;
    use level_packs::texture_pack::{Format, Pack, Texture};

    fn pack(width: u32, height: u32, format: Format, levels: Vec<Vec<u8>>) -> Pack {
        Pack { structure_checksum: 0, textures: vec![Texture { key: 7, width, height, format, curve: Curve::Gamma2, levels }] }
    }

    #[test]
    fn stored_look_distinguishes_foreign_tags_from_unreadable_roots() {
        use h3_tags::shader::{GROUP, ROOT};
        use map::{FourCC, TagId};
        use tags::shader::Metadata;

        let base = 0x8000_0000;
        let shader = Halo3Shader { page: Some(3), ..Default::default() };
        let mut bytes = shader.to_bytes();
        let bad = base + ROOT as u32;
        bytes.resize(ROOT * 2, 0); // Full root with no drawn layer.
        let lib = tags_material::ShaderLibrary::new(
            Metadata::new(base, bytes),
            [
                (TagId(1), GROUP, base),
                (TagId(2), FourCC(*b"shad"), base),
                (TagId(3), GROUP, bad),
                (TagId(4), GROUP, bad + 1), // One byte short.
            ],
        );
        assert_eq!(H3Look::read(&lib, TagId(1)), Some(Ok(H3Look { tag: TagId(1), shader })));
        assert_eq!(H3Look::read(&lib, TagId(2)), None);
        assert_eq!(H3Look::read(&lib, TagId(5)), None);
        for id in [3, 4] {
            let error = H3Look::read(&lib, TagId(id)).unwrap().unwrap_err();
            assert_eq!(error, format!("halo 3 shader {id:#x}: its root does not read"));
        }
    }

    #[test]
    fn structure_shadow_masks_follow_material_slots_and_share_only_matching_transforms() {
        let p = pack(2, 1, Format::Rgba8, vec![vec![0, 0, 0, 127, 0, 0, 0, 128]]);
        let leaf = |key, scale| H3Look {
            tag: map::TagId(42),
            shader: Halo3Shader {
                alpha_test: Some(Some(key)),
                alpha_test_transform: [scale, 1.0, 0.0, 0.0],
                ..Default::default()
            },
        };
        let mut product = leaf(7, 1.0);
        product.shader.alpha_multiply = Some(7);
        let mut shifted = product.clone();
        shifted.shader.alpha_multiply_transform[2] = 0.5;
        let mut second_only = shifted.clone();
        second_only.shader.alpha_test = Some(None);
        let looks = HashMap::from([
            (102, leaf(7, 1.0)), (9, leaf(7, 1.0)), (19, leaf(7, 2.0)),
            (3, leaf(8, 1.0)), (5, H3Look { tag: map::TagId(12), shader: Halo3Shader::default() }),
            (140, product.clone()), (141, shifted), (142, product), (143, second_only),
        ]);
        let slots = sun_cutouts(&looks, &p);
        assert_eq!(slots.len(), 7);
        assert!(Arc::ptr_eq(&slots[&102], &slots[&9]));
        assert_eq!(slots[&19].map.transform[0], 2.0);
        assert!(Arc::ptr_eq(&slots[&140], &slots[&142]));
        assert!(!Arc::ptr_eq(&slots[&140], &slots[&141]));
        assert_eq!(slots[&141].multiply.as_ref().unwrap().transform[2], 0.5);
        assert_eq!(slots[&143].map.transform[2], 0.5);
        let mask = &slots[&102];
        assert!(!mask.compare.passes(mask.map.alpha[0], mask.reference));
        assert!(mask.compare.passes(mask.map.alpha[1], mask.reference));
    }

    /// 8 x 8 BC1: 4 + 1 + 1 + 1 blocks of 8 bytes.
    fn bc1() -> Pack {
        pack(8, 8, Format::Bc1, vec![vec![0; 32], vec![0; 8], vec![0; 8], vec![0; 8]])
    }

    /// A BC device keeps a DXT map as its blocks and decodes no RGBA: the
    /// decoded copy is about four times the blocks and, on a load of
    /// hundreds of maps, gigabytes.
    #[test]
    fn a_bc_device_keeps_blocks_and_decodes_nothing() {
        let (image, _) = pack_image(&bc1(), 7, true).unwrap();
        assert!(image.rgba.is_empty() && image.mips.iter().all(Vec::is_empty));
        assert_eq!(image.blocks.as_ref().unwrap().levels.len(), 4);
        assert_eq!(upload_bytes(&image, true), 56);
    }

    /// A device without BC reads the decoded levels, as before.
    #[test]
    fn a_device_without_bc_decodes_the_levels() {
        let (image, _) = pack_image(&bc1(), 7, false).unwrap();
        assert_eq!(image.rgba.len(), 8 * 8 * 4);
        assert_eq!(image.mips.len(), 3);
        assert_eq!(upload_bytes(&image, false), 256 + 64 + 16 + 4);
    }

    /// A size that is no whole block is decoded even on a BC device.
    #[test]
    fn a_map_that_is_no_whole_block_is_decoded() {
        let p = pack(2, 2, Format::Bc1, vec![vec![0; 8], vec![0; 8]]);
        let (image, _) = pack_image(&p, 7, true).unwrap();
        assert_eq!(image.rgba.len(), 2 * 2 * 4);
    }

    /// A format taken as RGBA8 is decoded; a key the pack lacks is none.
    #[test]
    fn a_non_dxt_map_is_decoded() {
        let p = pack(4, 4, Format::Rgba8, vec![vec![9; 64]]);
        let (image, _) = pack_image(&p, 7, true).unwrap();
        assert!(image.blocks.is_none());
        assert_eq!(image.rgba.len(), 64);
        assert!(pack_image(&p, 8, true).is_none());
    }

    /// The queue is flushed once the maps queued reach the mark, never
    /// before.
    #[test]
    fn uploads_flush_at_the_mark() {
        assert!(!flush_due(0));
        assert!(!flush_due(FLUSH_BYTES - 1));
        assert!(flush_due(FLUSH_BYTES));
    }
}
