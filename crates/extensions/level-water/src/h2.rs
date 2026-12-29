//! Halo 2's water on the game-neutral water renderer
//! (docs/engine/native-render/water.md, "Halo 2"): the BSP's transparent
//! parts whose shader's template is a water one (`water\water_pool`,
//! `water_pool_static`, ...: [`native_render::world::is_water_template`])
//! are lifted at the load into a [`level_packs::water_pack::Pack`] and an
//! in-memory texture pack, and drawn by [`native_render::water::gpu::Water`]
//! as Halo 3's water is. Those parts leave the level's own passes: the
//! sorted layer 15 skips them (`native_layers_glue::frame`) and the layer 6
//! edge blend never sees their materials (`native_water_glue::load`).
//!
//! What a Halo 2 water shader holds, and where the look takes it
//! ([`look_of`]):
//!
//! | Shader | Look |
//! |---|---|
//! | bitmap 0, the bump (ripple) map | the slope array, biased as the pack stores it ([`slope_texels`]) |
//! | bitmap 1, a cube | the environment cube ([`Reflection::Cube`]), alpha forced opaque |
//! | bitmap 1, a flat image | an environment cube of its mean colour ([`Reflection::Flat`]) |
//! | vector 0, the bump's tile | the slope array's transform |
//!
//! Everything else the water renderer reads has no Halo 2 source and takes
//! the constants below (**S**): Halo 2's water pass has no waves, no foam,
//! no colour and no lightmap (`r0 = t3.a * t1`, the Fresnel weighing the
//! reflection, then the refraction `t2`), so the look has a flat surface
//! whose ripples are the bump, a clear body that shows the scene behind
//! it, and the reflection by Fresnel.
//!
//! Halo 1's water (`swat`, converted to `water\water_pool` under a `halo1\`
//! tag name) takes the same path with a Halo 1 look
//! ([`Shader::h1`], [`h1_slopes`]): its reflection is the cube, or the live
//! probe where the frame has one, never a planar mirror
//! (`Options::cube_reflection`), and its ripple map, the root ripple's
//! animation and the ripples block's layers (up to four) are the look's slope
//! layers. The mapping and its guesses are in
//! docs/engine/native-render/water.md, "Halo 1".
//!
//! The light ([`light`]): the lightmap page of the part's lightmap key at
//! its lightmap coordinates for `water_light`, or for water somebody laid the
//! light measured round it ([`crate::light`]); no dynamic lights
//! (`water_dynamic` is zero: **G**, the engine's Halo 2 light list is not
//! bound to the water); no atmosphere (`water_fog` leaves the colour as it
//! is: Halo 2's authored fog is the frame's fog pass, which draws over the
//! water's depth).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use gfx::external::ExternalAttachments;
use h1_render::water_ripples::{self as water, Ripple};
use level_packs::texture_pack::{self, Curve, Format, Texture, stacked};
use level_packs::water_pack::{self, Layout, Look, MapRef, Options, Pack, Surface, Vertex};
use map::{Map, TagId};
use native_render::gpu::{GpuWorld, Image};
use native_render::light_gpu::{LayeredImage, TextureDim};
use native_render::program::{ProgramSet, ViewInputs};
use native_render::stage_images::{LayeredImages, MapStageSource, StageDecoder, StageImages, StageSource};
use native_render::water::gpu::{LIGHT_BINDING, LightResource, Water};
use native_render::water::{Light, Mode};
use native_render::world::{Aabb, LightmapKey, Owner, World};

use crate::light::{LightMap, named};
use crate::sea::Open;

/// Where the compiled water templates keep the bump map and the
/// reflection among their bitmaps (`water_pool`: bump, reflection, the
/// scene's stand-in, the Fresnel ramp, white; `h1_convert::shad::WATER_POOL`
/// writes the same order).
pub const BUMP_BITMAP: usize = 0;
pub const REFLECTION_BITMAP: usize = 1;

/// The largest side a bump map or a cube face keeps; a bigger map, or one
/// that is not a power of two square, is resampled (box-filtered down,
/// bilinear up: [`resample`]) to the side that holds it.
pub const BUMP_SIDE: u32 = 512;
pub const CUBE_SIDE: u32 = 256;

/// The tag name prefix of a converted Halo 1 tag (`h1_store::key::PREFIX`).
pub const HALO1_PREFIX: &str = "halo1\\";
/// The slope array's range: a full texel is a slope of half of it (**S**:
/// the bump's strength has no field in the compiled shader).
pub const SLOPE_RANGE: f32 = 1.0;
/// How far the slope array's offset moves a second, x and y (**S**: the
/// shader's ripple animation is not read).
pub const SLOPE_SCROLL: [f32; 2] = [0.012, 0.008];
/// The distance over which the slope fades (**S**).
pub const DAMPING_DISTANCE: f32 = 80.0;
/// The reflection's weight head on: retail's Fresnel ramp is alpha 0
/// looking straight down (docs/engine/native-render/post/graphics-options.md,
/// pool stages). The water shader's Halo 2 path (`Options::refraction` 2)
/// weighs by `WATER_H2_FRESNEL_MAX * (1 - n.v)` and does not read this.
pub const FRESNEL_F0: f32 = 0.0;
/// The refraction option the look takes: Halo 2's fixed bump-environment
/// offset (`texbem`: no thickness or distance term).
pub const REFRACTION_FIXED: u8 = 2;
/// The bump's offset on the scene behind, as a fraction of the screen per
/// unit of slope (**S**: retail's is the structure parameter block's
/// `+0x68` word times the view-turned matrix, `structure_parameters`, not
/// read here).
pub const REFRACTION_SHIFT: f32 = 0.25;
/// The distance over which the scene behind the water is lost (**S**: far
/// past any pool, so the water is clear).
pub const EXTINCT_DISTANCE: f32 = 2000.0;
/// The exposure the look block is made for: Halo 2's frame is display
/// referred.
pub const EXPOSURE: f32 = 1.0;

/// A bump map: a square RGBA8 image whose red and green are the signed
/// slopes biased by 128 ([`Bump::read`]; **S**: a `P8` bump's palette is
/// assumed to read the same).
#[derive(Clone, Debug, PartialEq)]
pub struct Bump {
    pub side: u32,
    pub rgba: Vec<u8>,
}

/// What the shader reflects.
#[derive(Clone, Debug, PartialEq)]
pub enum Reflection {
    /// Six square faces of `side`, one after another, +x -x +y -y +z -z.
    Cube { side: u32, faces: Vec<u8> },
    /// A flat image's mean colour: the sky the cube stands in for.
    Flat([u8; 3]),
}

/// What a Halo 2 water shader gives the look.
#[derive(Clone, Debug, PartialEq)]
pub struct Shader {
    /// The shader's tag name.
    pub name: String,
    /// `Some` for a converted Halo 1 `swat`: the look reflects the cube (or
    /// the live probe), never a planar mirror, and reads the ripples.
    pub h1: Option<H1Water>,
    /// The bump map's tile (vector 0's u and v scale).
    pub tile: [f32; 2],
    pub bump: Option<Bump>,
    pub reflection: Option<Reflection>,
}

/// What a converted Halo 1 `swat` holds beyond a Halo 2 pool's
/// (`h1_contract::shaders::water`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct H1Water {
    /// The root ripple's angle (radians), velocity and scale; `None` for a
    /// shader converted before the ripples were carried.
    pub root: Option<[f32; 3]>,
    /// The ripples block, at most four.
    pub ripples: Vec<Ripple>,
    /// Facing/grazing reflection colour and opacity, with coverage
    /// sampled at the mesh's original UVs.
    pub ramp: Option<[[f32; 4]; 2]>,
    pub mask: Option<Bump>,
    /// Ripple mip count, fade and sampler bias.
    pub mips: [f32; 3],
    /// The mask's colour multiplies the scene behind before the reflection
    /// is added (`swat` flag bit 1, `h1_contract::shaders::water::modulates_background`).
    pub background: bool,
}

/// The resample of a `w` x `h` RGBA8 image to `side` square: each output
/// texel the mean of the source texels it covers when the image shrinks
/// (a box filter, exact for a power of two), the bilinear blend of the four
/// nearest when it grows. The image's texels are slopes biased 128, so the
/// mean of the bytes is the mean of the slopes.
pub fn resample(rgba: &[u8], w: u32, h: u32, side: u32) -> Vec<u8> {
    let (w, h, side) = (w.max(1) as usize, h.max(1) as usize, side.max(1) as usize);
    let mut out = vec![0u8; side * side * 4];
    let at = |x: usize, y: usize, c: usize| rgba.get((y.min(h - 1) * w + x.min(w - 1)) * 4 + c).copied().map_or(0.0, f32::from);
    for y in 0..side {
        for x in 0..side {
            for c in 0..4 {
                let v = if side < w || side < h {
                    // The source box this texel covers, at least one texel.
                    let (x0, x1) = (x * w / side, ((x + 1) * w).div_ceil(side).max(x * w / side + 1));
                    let (y0, y1) = (y * h / side, ((y + 1) * h).div_ceil(side).max(y * h / side + 1));
                    let mut sum = 0.0;
                    for sy in y0..y1.min(h) {
                        for sx in x0..x1.min(w) {
                            sum += at(sx, sy, c);
                        }
                    }
                    sum / ((x1.min(w) - x0).max(1) * (y1.min(h) - y0).max(1)) as f32
                } else {
                    // The source point of the texel's centre.
                    let fx = ((x as f32 + 0.5) * w as f32 / side as f32 - 0.5).max(0.0);
                    let fy = ((y as f32 + 0.5) * h as f32 / side as f32 - 0.5).max(0.0);
                    let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
                    let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
                    let top = at(x0, y0, c) * (1.0 - tx) + at(x0 + 1, y0, c) * tx;
                    let bottom = at(x0, y0 + 1, c) * (1.0 - tx) + at(x0 + 1, y0 + 1, c) * tx;
                    top * (1.0 - ty) + bottom * ty
                };
                out[(y * side + x) * 4 + c] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

/// The side a `w` x `h` image is kept at: the power of two that holds it,
/// at most `cap`.
pub fn fit_side(w: u32, h: u32, cap: u32) -> u32 {
    w.max(h).max(1).next_power_of_two().min(cap)
}

impl Bump {
    /// `image` as a bitmap stored as `format` decodes. A `V8U8` one keeps its
    /// signed bytes, whose 0 is flat: they are biased before any texel is
    /// blended with the next.
    pub fn read(mut image: Image, format: tags::PixelFormat) -> Self {
        if format == tags::PixelFormat::V8U8 {
            native_render::program::bias_signed(&mut image, [true, true, false, false]);
        }
        Self::of(&image)
    }

    /// `image`'s base level kept square, its slopes biased already.
    pub fn of(image: &Image) -> Self {
        let side = fit_side(image.width, image.height, BUMP_SIDE);
        Self { side, rgba: resample(&image.rgba, image.width, image.height, side) }
    }
}

impl Reflection {
    /// A cube's faces, kept square and opaque; `None` for a cube whose
    /// faces are not square.
    pub fn cube(cube: &LayeredImage) -> Option<Self> {
        if cube.width != cube.height || cube.layers != 6 {
            return None;
        }
        let face = (cube.width * cube.height) as usize * 4;
        let side = fit_side(cube.width, cube.height, CUBE_SIDE);
        let mut faces = Vec::with_capacity(6 * (side * side) as usize * 4);
        for k in 0..6 {
            let part = cube.rgba.get(k * face..(k + 1) * face)?;
            let mut f = resample(part, cube.width, cube.height, side);
            f.chunks_exact_mut(4).for_each(|t| t[3] = 255);
            faces.extend(f);
        }
        Some(Self::Cube { side, faces })
    }

    /// A flat image's mean colour.
    pub fn flat(image: &Image) -> Self {
        let mut sum = [0u64; 3];
        let texels = image.rgba.chunks_exact(4);
        let n = texels.len().max(1) as u64;
        for t in texels {
            for (s, c) in sum.iter_mut().zip(t) {
                *s += u64::from(*c);
            }
        }
        Self::Flat(sum.map(|s| (s / n) as u8))
    }
}

/// The slope array's texels of `bump`: each signed slope `d` (the texel's
/// red or green less 128, over 127) as the byte the shader decodes back to
/// `d * SLOPE_RANGE / 2` (`water.wgsl`'s `water_slope`: `(b - 128) / 127`
/// times the range, less half the range), blue 128, alpha opaque.
pub fn slope_texels(bump: &Bump) -> Vec<u8> {
    let byte = |c: u8| -> u8 {
        let d = ((f32::from(c) - 128.0) / 127.0).clamp(-1.0, 1.0);
        (128.0 + 127.0 * (0.5 + d / 2.0)).round().clamp(0.0, 255.0) as u8
    };
    bump.rgba.chunks_exact(4).flat_map(|t| [byte(t[0]), byte(t[1]), 128, 255]).collect()
}

/// A pack texture of `slices` square slices of `side`, stacked.
fn texture_of(key: u64, side: u32, slices: &[Vec<u8>]) -> Texture {
    Texture { key, width: side, height: side * slices.len() as u32, format: Format::Rgba8, curve: Curve::Linear, levels: stacked(side, slices) }
}

/// The texture pack key of material `material`'s map `slot` (1 the slope
/// array, 2 the environment cube).
pub fn key(material: u16, slot: u8) -> u64 {
    u64::from(material) << 8 | u64::from(slot)
}

/// A Halo 1 water's slope layers: the root ripple's scroll and weight, and
/// each ripple's `[scale x, scale y, offset x, offset y, scroll x, scroll y,
/// weight]` (`water_pack::param::LAYER`).
#[derive(Clone, Debug, PartialEq)]
pub struct H1Slopes {
    /// How far the root ripple's offset moves a second, x and y.
    pub root_scroll: [f32; 2],
    /// The root ripple's weight in the sum of slopes.
    pub root_weight: f32,
    pub layers: Vec<[f32; water_pack::param::LAYER_FLOATS]>,
}

/// A ripple's scroll: `velocity` tiles a second along `angle` (u by its
/// cosine, v by its sine), as the converter's tree scrolls the root ripple
/// (`h1_convert::shad::swat_water`).
fn scroll_of(angle: f32, velocity: f32) -> [f32; 2] {
    if !(angle.is_finite() && velocity.is_finite()) {
        return [0.0; 2];
    }
    [velocity * angle.cos(), velocity * angle.sin()]
}

/// Halo 1 mixes four slopes in pairs by contribution and combines the
/// pairs by their summed contributions (0x64c65..0x64d99). Before the
/// combiner's byte rounding this is a single weighted average. The root
/// scrolls that result (0x655bc), so fold it into each layer's transform
/// before applying the signed repeat count (0x64c07) and local phase.
/// A shader without usable layers keeps the single aux slope.
pub fn h1_slopes(h1: &H1Water, tile: [f32; 2]) -> H1Slopes {
    let root_scroll = h1.root.map_or(SLOPE_SCROLL, |r| scroll_of(r[0], r[1]));
    let weigh = |c: f32| if c.is_finite() { c.max(0.0) } else { 0.0 };
    let ripples = h1.ripples.iter().take(water_pack::param::LAYERS);
    let total = ripples.clone().map(|r| weigh(r.contribution)).sum::<f32>();
    let active = total > 0.0 && total.is_finite();
    let layers = ripples.map(|r| {
        let own = scroll_of(r.angle, r.velocity);
        let repeats = f32::from(r.repeats);
        let [u, v] = r.offset.map(|x| if x.is_finite() { x } else { 0.0 });
        [
            tile[0] * repeats, tile[1] * repeats, u, v,
            root_scroll[0] * repeats + own[0], root_scroll[1] * repeats + own[1],
            if active { weigh(r.contribution) / total } else { 0.0 },
        ]
    }).collect();
    H1Slopes { root_scroll, root_weight: if active { 0.0 } else { 1.0 }, layers }
}

/// The look of `shader`, for material `material`.
pub fn look_of(shader: &Shader, material: u16) -> Look {
    use water_pack::param as q;
    let mut p = [0.0f32; q::COUNT];
    let mut put = |at: usize, v: &[f32]| p[at..at + v.len()].copy_from_slice(v);
    put(q::SLOPE_RANGE, &[SLOPE_RANGE, SLOPE_RANGE]);
    put(q::DISPLACEMENT_XFORM, &[1.0, 1.0, 0.0, 0.0]);
    put(q::SLOPE_XFORM, &[shader.tile[0], shader.tile[1], 0.0, 0.0]);
    // No displacement: the range is zero and no vertex carries an
    // amplitude. The slope array is the aux wave, at full weight.
    put(q::WAVE_VISUAL_DAMPING_DISTANCE, &[DAMPING_DISTANCE]);
    // The aux wave's weight in the shader is the root of this (the wave
    // amplitude's root in the vertex stage), so a Halo 1 root ripple
    // of weight `w` asks for `w * w`.
    let slopes = shader.h1.as_ref().map(|h| h1_slopes(h, shader.tile));
    put(q::WAVE_HEIGHT_AUX, &[slopes.as_ref().map_or(1.0, |s| s.root_weight * s.root_weight)]);
    put(q::REFLECTION_COEFFICIENT, &[1.0]);
    // The cube's alpha is opaque, so the whole of it is sky and none sun.
    put(q::SUNSPOT_CUT, &[1.0]);
    put(q::REFRACTION_TEXCOORD_SHIFT, &[REFRACTION_SHIFT]);
    put(q::REFRACTION_EXTINCT_DISTANCE, &[EXTINCT_DISTANCE]);
    put(q::FRESNEL_COEFFICIENT, &[FRESNEL_F0]);
    put(q::FOAM_XFORM, &[1.0, 1.0, 0.0, 0.0]);
    put(q::FOAM_DETAIL_XFORM, &[1.0, 1.0, 0.0, 0.0]);
    put(q::SLOPE_SCROLL, &slopes.as_ref().map_or(SLOPE_SCROLL, |s| s.root_scroll));
    if let Some(s) = &slopes {
        for (k, layer) in s.layers.iter().enumerate() {
            put(q::LAYER + k * q::LAYER_FLOATS, layer);
        }
    }
    let mut maps = [MapRef::default(); water_pack::MAPS];
    let painted = shader.h1.as_ref().filter(|h| h.mask.is_some()).and_then(|h| h.ramp);
    if let Some(h) = &shader.h1 {
        put(q::SLOPE_LOD_BIAS, &[h.mips[2]]);
    }
    if let Some([facing, grazing]) = painted {
        put(q::FACING, &facing);
        put(q::GRAZING, &grazing);
        put(q::REFRACTION_TEXCOORD_SHIFT, &[0.0]);
        maps[water_pack::map::WATERCOLOR] = MapRef { key: key(material, 3), layout: Layout::Flat, layers: 1, clamp: true };
    }
    if shader.bump.is_some() {
        maps[water_pack::map::SLOPE] = MapRef { key: key(material, 1), layout: Layout::Array, layers: 0, clamp: false };
    }
    if shader.reflection.is_some() {
        maps[water_pack::map::ENVIRONMENT] = MapRef { key: key(material, 2), layout: Layout::Cube, layers: 6, clamp: true };
    }
    // On a painted reflection the colour map is the mask: `watercolor` 1
    // multiplies the scene behind by its colour, as `swat` flag bit 1 does.
    let background = painted.is_some() && shader.h1.as_ref().is_some_and(|h| h.background);
    let options = Options { global_shape: 0, foam: 0, reflection: u8::from(shader.reflection.is_some()), refraction: REFRACTION_FIXED, bank_alpha: if painted.is_some() { 2 } else { 0 }, watercolor: u8::from(background), no_dynamic_lights: false, cube_reflection: shader.h1.is_some() };
    Look { name: shader.name.clone(), options, params: p, maps }
}

/// The look every level offers placed water
/// (`level_packs::water_authored::PLAIN`): a flat, clear water with no
/// bump and no reflection map, so no pack texture names it.
pub fn plain_look() -> Look {
    let shader = Shader { name: level_packs::water_authored::PLAIN.to_owned(), h1: None, tile: [1.0, 1.0], bump: None, reflection: None };
    look_of(&shader, u16::MAX)
}

/// The pack textures of `shader`'s maps, for material `material`.
pub fn textures_of(shader: &Shader, material: u16) -> Vec<Texture> {
    let mut out = Vec::new();
    if let Some(b) = &shader.bump {
        let mut slope = texture_of(key(material, 1), b.side, &[slope_texels(b)]);
        if let Some(h) = &shader.h1 {
            // The generated mip chain fades toward a flat normal
            // (0x64dfd). The signed slope texture encodes zero as 192.
            let [count, fade, _] = h.mips;
            if count > 1.0 && fade > 0.0 {
                for (level, bytes) in slope.levels.iter_mut().enumerate().skip(1) {
                    let k = fade * (level as f32 / (count - 1.0)).min(1.0);
                    for pixel in bytes.chunks_exact_mut(4) {
                        for c in &mut pixel[..2] {
                            let v = f32::from(*c);
                            *c = (v + k * (192.0 - v)).round() as u8;
                        }
                    }
                }
            }
        }
        out.push(slope);
    }
    if let Some(mask) = shader.h1.as_ref().and_then(|h| h.mask.as_ref()) {
        out.push(texture_of(key(material, 3), mask.side, std::slice::from_ref(&mask.rgba)));
    }
    match &shader.reflection {
        Some(Reflection::Cube { side, faces }) => {
            let face = (side * side) as usize * 4;
            let slices: Vec<Vec<u8>> = (0..6).map(|k| faces[k * face..(k + 1) * face].to_vec()).collect();
            out.push(texture_of(key(material, 2), *side, &slices));
        }
        Some(Reflection::Flat(c)) => {
            let slices: Vec<Vec<u8>> = (0..6).map(|_| vec![c[0], c[1], c[2], 255]).collect();
            out.push(texture_of(key(material, 2), 1, &slices));
        }
        None => {}
    }
    out
}

/// A lightmap key as the pack's page number (-1 none): the page in the low
/// 16 bits, the palette plus one above.
pub fn page_code(key: Option<LightmapKey>) -> i32 {
    match key {
        None => -1,
        Some(k) => i32::from(k.page) | (k.palette.map_or(0, |p| i32::from(p) + 1) << 16),
    }
}

/// The lightmap key of a pack page number ([`page_code`]).
pub fn page_key(code: i32) -> Option<LightmapKey> {
    if code < 0 {
        return None;
    }
    let palette = code >> 16;
    Some(LightmapKey { page: (code & 0xffff) as u16, palette: (palette != 0).then(|| (palette - 1) as u8) })
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit(a: [f32; 3]) -> Option<[f32; 3]> {
    let l = dot(a, a).sqrt();
    (l.is_finite() && l > 1e-6).then(|| [a[0] / l, a[1] / l, a[2] / l])
}

/// The orthonormal frame `(tangent, binormal, normal)` the water shader
/// reads for a vertex: its normal (`face` when it has none), its tangent
/// made square to the normal (any perpendicular when it has none), and the
/// binormal that makes `cross(binormal, tangent)` the normal, which is how
/// the shader rebuilds the normal.
pub fn frame_of(normal: [f32; 3], tangent: [f32; 3], face: [f32; 3]) -> ([f32; 3], [f32; 3], [f32; 3]) {
    let n = unit(normal).or_else(|| unit(face)).unwrap_or([0.0, 0.0, 1.0]);
    let along = |v: [f32; 3]| unit(sub(v, [n[0] * dot(n, v), n[1] * dot(n, v), n[2] * dot(n, v)]));
    let t = along(tangent).or_else(|| along([1.0, 0.0, 0.0])).or_else(|| along([0.0, 1.0, 0.0])).unwrap_or([1.0, 0.0, 0.0]);
    (t, cross(t, n), n)
}

/// What the load makes of a BSP's Halo 2 water.
pub struct Built {
    pub pack: Pack,
    /// The maps the pack's looks name.
    pub textures: texture_pack::Pack,
    /// The parts the water draws: the level's own passes skip them.
    pub parts: HashSet<(Owner, u32)>,
    /// Triangles that name a vertex the world lacks, left out.
    pub dropped: usize,
    /// The light measured for water somebody laid ([`crate::light::lay`]),
    /// which its surfaces name in place of a lightmap page.
    pub lights: Vec<LightMap>,
    /// Of the level's open sea, where it is drawn here ([`crate::sea`]).
    pub sea: Option<Open>,
}

/// `world`'s transparent parts of the materials in `shaders`, as water
/// surfaces under looks made from the shaders; `checksum` the BSP's
/// structure checksum.
pub fn build(world: &World, shaders: &BTreeMap<u16, Shader>, checksum: u32) -> Built {
    let mut looks = Vec::new();
    let mut at: HashMap<u16, u16> = HashMap::new();
    let mut textures = Vec::new();
    for (&material, shader) in shaders {
        at.insert(material, looks.len() as u16);
        looks.push(look_of(shader, material));
        textures.extend(textures_of(shader, material));
    }
    let mut surfaces = Vec::new();
    let mut parts = HashSet::new();
    let mut dropped = 0;
    for t in &world.transparents {
        let Some(&look) = at.get(&t.material) else { continue };
        let first = t.first_index as usize;
        let Some(list) = world.indices.get(first..first + t.index_count as usize) else {
            dropped += t.index_count as usize / 3;
            continue;
        };
        let mut local: HashMap<u32, u32> = HashMap::new();
        let mut vertices: Vec<Vertex> = Vec::new();
        let mut triangles: Vec<[u32; 3]> = Vec::new();
        for tri in list.chunks_exact(3) {
            let corners: Option<Vec<&native_render::world::WorldVertex>> = tri.iter().map(|&i| world.vertices.get(i as usize)).collect();
            let Some(c) = corners else {
                dropped += 1;
                continue;
            };
            let face = cross(sub(c[1].position, c[0].position), sub(c[2].position, c[0].position));
            let mut corner = [0u32; 3];
            for k in 0..3 {
                corner[k] = *local.entry(tri[k]).or_insert_with(|| {
                    let v = c[k];
                    let (tangent, binormal, normal) = frame_of(v.normal, v.tangent, face);
                    vertices.push(Vertex { position: v.position, uv: v.uv, normal, tangent, binormal, lightmap: v.lightmap_uv, water: [0.0; 9] });
                    vertices.len() as u32 - 1
                });
            }
            triangles.push(corner);
        }
        if triangles.is_empty() {
            continue;
        }
        let (Owner::Cluster(owner) | Owner::Instance(owner)) = t.owner;
        surfaces.push(Surface { look, page: page_code(t.lightmap), cluster: owner, vertices, triangles });
        parts.insert((t.owner, t.part));
    }
    Built {
        pack: Pack { structure_checksum: checksum, looks, surfaces, underwater: Vec::new(), ripples: None },
        textures: texture_pack::Pack { structure_checksum: checksum, textures },
        parts,
        dropped,
        lights: Vec::new(),
        sea: None,
    }
}

/// The Halo 1 water a converted shader's `vectors` hold: the root ripple at
/// vector [`water::RIPPLE_VECTOR`] and the ripples after it
/// (`h1_contract::shaders::water`); a shader with only the tile has neither.
pub fn h1_water(vectors: &[[f32; 4]]) -> H1Water {
    let at = |k: usize| vectors.get(k).copied();
    let root = at(water::RIPPLE_VECTOR).map(|v| [v[0], v[1], v[2]]);
    let count = at(water::RIPPLE_VECTOR).map_or(0, |v| (v[3].max(0.0) as usize).min(water::MAX_RIPPLES));
    let ripples = Ripple::layers(count, vectors.get(water::RIPPLE_VECTOR + 1..).unwrap_or_default());
    let start = water::RIPPLE_VECTOR + 1 + count + count.div_ceil(2);
    let ramp = at(start).zip(at(start + 1)).map(|(a, b)| [a, b]);
    let mips = at(start + 2).map(|[n, fade, bias, _]| [n, fade, bias])
        .filter(|v| v.iter().all(|x| x.is_finite())).unwrap_or_default();
    // The mips vector's last value is the background flag; a shader
    // converted before it was carried holds 0 there.
    let background = at(start + 2).is_some_and(|v| v[3] > 0.5);
    H1Water { root, ripples, ramp, mask: None, mips, background }
}

/// The water of `world`: each transparent part's material whose shader's
/// template is a water one and which `foreign` (another game's looks)
/// does not hold, with the bump and reflection maps decoded as the world's
/// stages decode them. A map that does not decode is left out, named.
pub fn discover<R: std::io::Read + std::io::Seek>(
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    decoder: &mut StageDecoder,
    shaders: &[TagId],
    world: &World,
    foreign: &HashSet<u16>,
) -> BTreeMap<u16, Shader> {
    let materials: BTreeSet<u16> = world.transparents.iter().map(|t| t.material).filter(|m| *m != u16::MAX && !foreign.contains(m)).collect();
    let mut out = BTreeMap::new();
    if materials.is_empty() {
        return out;
    }
    let Ok(lib) = tags_material::ShaderLibrary::read(map) else {
        logging::warn!(target: "native_world", "halo 2 water: the shader library does not read; the water keeps its own passes");
        return out;
    };
    let mut images = StageImages::new();
    let mut layered = LayeredImages::new();
    for m in materials {
        let Some(&shader) = shaders.get(usize::from(m)) else { continue };
        let Ok(instance) = lib.shader(shader) else { continue };
        let Ok(pp) = instance.compiled() else { continue };
        let template = map.tag(pp.template).ok().and_then(|t| t.name.clone()).unwrap_or_default();
        if !native_render::world::is_water_template(&template) {
            continue;
        }
        let name = map.tag(shader).ok().and_then(|t| t.name.clone()).unwrap_or_else(|| template.clone());
        let tile = pp.vectors.first().map(|v| [v[0], v[1]]).filter(|t| t.iter().all(|x| x.is_finite() && *x != 0.0)).unwrap_or([1.0, 1.0]);
        let mut source = MapStageSource { map: &mut *map, files: &mut *files, decoder: &mut *decoder, images: &mut images, layered: &mut layered };
        let bump = pp.bitmaps.get(BUMP_BITMAP).filter(|b| b.bitmap != TagId::NULL).and_then(|b| {
            let image = b.image.max(0) as u32;
            let format = tags::Image::read(&mut *source.map, b.bitmap, image as usize).ok().map(|i| i.format);
            let got = source.image(0, b.bitmap, image).zip(format).map(|(i, format)| Bump::read(i, format));
            if got.is_none() {
                let why = source.refusal(b.bitmap, image).unwrap_or_default();
                logging::warn_once!(target: "native_world", "halo 2 water {name}: its bump map does not decode ({why}); the water draws flat");
            }
            got
        });
        let reflection = pp.bitmaps.get(REFLECTION_BITMAP).filter(|b| b.bitmap != TagId::NULL).and_then(|b| {
            let image = b.image.max(0) as u32;
            let got = match source.dimension(b.bitmap, image) {
                Ok(TextureDim::Cube) => source.layered(b.bitmap, image).and_then(|l| Reflection::cube(&l)),
                Ok(TextureDim::D2) => source.image(1, b.bitmap, image).map(|i| Reflection::flat(&i)),
                Ok(_) | Err(_) => None,
            };
            if got.is_none() {
                let why = source.refusal(b.bitmap, image).unwrap_or_else(|| "not a cube or a flat image".into());
                logging::warn_once!(target: "native_world", "halo 2 water {name}: its reflection does not decode ({why}); the water reflects nothing in Retail");
            }
            got
        });
        let mut h1 = name.to_ascii_lowercase().starts_with(HALO1_PREFIX).then(|| h1_water(&pp.vectors));
        if let Some(water) = h1.as_mut().filter(|w| w.ramp.is_some()) {
            water.mask = pp.bitmaps.get(water::MASK_BITMAP).and_then(|b| {
                source.image(water::MASK_BITMAP, b.bitmap, b.image.max(0) as u32).map(|image| Bump::of(&image))
            });
            if water.mask.is_none() {
                logging::warn_once!(target: "native_world", "water {name}: missing coverage map, cannot apply the painted reflection");
            }
        }
        out.insert(m, Shader { name, h1, tile, bump, reflection });
    }
    out
}

/// The water's light WGSL: the adapter functions over a lightmap
/// page (group 1, [`LIGHT_BINDING`] the page, the next its sampler).
const LIGHT_WGSL: &str = r#"
@group(1) @binding(LIGHT_PAGE) var water_page: texture_2d<f32>;
@group(1) @binding(LIGHT_SAMPLER) var water_page_sampler: sampler;

fn water_vertex_shadow(w: f32, world: vec3f, geo: vec3f) -> f32 { return 1.0; }

fn water_light(v: V, n: vec3f, r: vec3f) -> WaterLight {
    return water_baked(textureSample(water_page, water_page_sampler, v.lightmap).rgb, r);
}

fn water_dynamic(world: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(0.0);
}

fn water_fog(world: vec3<f32>, eye: vec3<f32>) -> WaterFog {
    let far = clamp((distance(world, eye) - SEA_NEAR) / (SEA_FAR - SEA_NEAR), 0.0, 1.0);
    let amount = select(0.0, far, abs(world.z - SEA_HEIGHT) < SEA_WAVES);
    return WaterFog(vec3<f32>(1.0 - amount), water_from_screen(SEA_COLOUR) * amount);
}
"#;

/// Nothing further than this from the open sea's height is its water, world
/// units: more than its waves rise.
const SEA_WAVES: f32 = 1.0;

/// [`LIGHT_WGSL`] with its bindings, and the fog the level's open `sea` goes to
/// in the distance. No other water has one of its own.
pub fn light_wgsl(sea: Option<&Open>) -> String {
    let fog = sea.and_then(|sea| Some((sea.height, sea.fog?)));
    // With none, nothing is as near the height as it has to be.
    let (height, waves) = fog.map_or((0.0, -1.0), |(height, _)| (height, SEA_WAVES));
    let (near, far, colour) = fog.map_or((0.0, 1.0, [0.0; 3]), |(_, fog)| (fog.near, fog.far, fog.colour));
    let [r, g, b] = colour;
    LIGHT_WGSL
        .replace("LIGHT_PAGE", &LIGHT_BINDING.to_string())
        .replace("LIGHT_SAMPLER", &(LIGHT_BINDING + 1).to_string())
        .replace("SEA_NEAR", &format!("({near:?})"))
        .replace("SEA_FAR", &format!("({far:?})"))
        .replace("SEA_HEIGHT", &format!("({height:?})"))
        .replace("SEA_WAVES", &format!("({waves:?})"))
        .replace("SEA_COLOUR", &format!("vec3<f32>({r:?}, {g:?}, {b:?})"))
}

/// The light Halo 2's water reads: a lightmap page and its sampler, and no
/// view block. `sea` as for [`light_wgsl`].
pub fn light(sea: Option<&Open>) -> Light {
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
    Light {
        wgsl: light_wgsl(sea),
        entries: vec![
            entry(
                LIGHT_BINDING,
                wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            ),
            entry(LIGHT_BINDING + 1, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
        ],
        view_bytes: 0,
        sun: None,
    }
}

/// `built` bound, each surface lit by its lightmap page from `lightmaps`, or
/// by the light measured for it (white where it has neither, or its page did
/// not decode: logged once). `None` for a level whose surfaces are all empty.
pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, built: &Built, lightmaps: &dyn Fn(LightmapKey) -> Option<Image>) -> Option<Water> {
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("halo 2 water light"),
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    let white = native_render::gpu::texture(device, queue, &Image::solid([255; 4]), "halo 2 water white");
    let mut pages: HashMap<i32, wgpu::TextureView> = HashMap::new();
    let mut light_for = |code: i32| -> Vec<LightResource> {
        let view = pages
            .entry(code)
            .or_insert_with(|| {
                if let Some(measured) = named(built, code) {
                    return measured.texture(device, queue);
                }
                if let Some(image) = page_key(code).and_then(lightmaps) {
                    return native_render::gpu::texture(device, queue, &image, "halo 2 water lightmap");
                }
                if code >= 0 {
                    logging::warn_once!(target: "native_render", "halo 2 water: lightmap page {code:#x} is not decoded; lit in white");
                }
                white.clone()
            })
            .clone();
        vec![LightResource::Texture(view), LightResource::Sampler(sampler.clone())]
    };
    let water = Water::new(device, queue, &built.pack, Some(&built.textures), &light(built.sea.as_ref()), &mut light_for)?;
    logging::info!(
        target: "native_render",
        "halo 2 water: {} surfaces, {} triangles tessellated, {} mirror planes; dynamic lights are not read",
        built.pack.surfaces.len(),
        water.triangles(),
        water.planes().len()
    );
    Some(water)
}

/// Binds the BSP's Halo 2 water into `set` ([`new`]).
pub fn install(set: &mut ProgramSet, device: &wgpu::Device, queue: &wgpu::Queue, built: &Built, lightmaps: &dyn Fn(LightmapKey) -> Option<Image>) {
    set.install_level_water(new(device, queue, built, lightmaps));
}

/// The commands that draw the level's Halo 2 water of `gpu` ([`encode`]).
/// `None` too when none was installed.
pub fn draw(
    gpu: &GpuWorld,
    t: &ExternalAttachments,
    view: &ViewInputs,
    time: f32,
    mode: Mode,
    underwater: bool,
    visible: &dyn Fn(&Aabb) -> bool,
) -> Option<(usize, Box<dyn Fn(&mut wgpu::CommandEncoder) + Send>)> {
    encode(gpu.level_water()?, t, view, time, mode, underwater, visible)
}

/// The commands that draw `water` for `view` on `t` at
/// `time` seconds under the Reflections row's `mode`, the surfaces whose
/// bounds `visible` passes, then, with the eye `underwater`, the fog of the
/// volume it is in over the frame, as a Halo 3 level's
/// ([`native_render::water::under`]). `None` when the level has no water or
/// the view sees none of it from above.
pub fn encode(
    water: &Water,
    t: &ExternalAttachments,
    view: &ViewInputs,
    time: f32,
    mode: Mode,
    underwater: bool,
    visible: &dyn Fn(&Aabb) -> bool,
) -> Option<(usize, Box<dyn Fn(&mut wgpu::CommandEncoder) + Send>)> {
    use native_render::water::{ripple, under};

    let c = view.constants[7];
    let eye = [c[0], c[1], c[2]];
    let daylight = native_render::water::Daylight::now();
    let mut active = if underwater { under::select(water.underwater(), eye) } else { None };
    if let (Some(_), Some(a)) = (daylight, &mut active) {
        a.fog = native_render::atmosphere::fog_colour(a.fog);
    }
    let blocks = water
        .looks()
        .map(|(l, curves)| {
            let mut block = native_render::water::look_block(l, time, EXPOSURE, mode, eye, curves);
            if let Some(day) = daylight {
                day.set_look(&mut block);
            }
            under::set_look(&mut block, active.as_ref());
            block
        })
        .collect();
    water.retessellate(&t.device, eye);
    let frame: Vec<u8> = native_render::family::frame_bytes(view).iter().flat_map(|f| f.to_ne_bytes()).collect();
    let fog = active.map(|a| water.under_pass().encode(t, frame.clone(), &a, eye, EXPOSURE));
    let surfaces = water.encode(t, frame, Vec::new(), blocks, ripple::Eye::of(&view.constants), visible);
    under::after(surfaces, fog)
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_render::world::{TransparentDraw, WorldVertex};

    fn vertex(p: [f32; 3], uv: [f32; 2]) -> WorldVertex {
        WorldVertex {
            position: p,
            uv,
            lightmap_uv: [uv[0] * 0.5, uv[1] * 0.5],
            normal: [0.0, 0.0, 1.0],
            binormal: [0.0, 1.0, 0.0],
            tangent: [1.0, 0.0, 0.0],
            lighting: [0.0; 3],
            packed: [0; 4],
            baked_color: [0; 4],
        }
    }

    fn pool(bump: bool, reflection: Option<Reflection>) -> Shader {
        Shader {
            name: "levels\\test\\shaders\\pool".into(),
            h1: None,
            tile: [4.0, 2.0],
            bump: bump.then(|| Bump { side: 2, rgba: vec![128, 128, 0, 255, 255, 1, 0, 255, 128, 128, 0, 255, 0, 255, 0, 255] }),
            reflection,
        }
    }

    /// A unit quad of two triangles, as a part of material 5, beside a part
    /// of another material the water leaves alone.
    fn world() -> World {
        let part = |material, first_index, part, lightmap| TransparentDraw {
            owner: Owner::Cluster(3),
            part,
            material,
            lightmap,
            first_index,
            index_count: 6,
            bounds: Aabb { min: [0.0; 3], max: [1.0, 1.0, 0.0] },
            inputs: 0xff,
        };
        World {
            vertices: vec![
                vertex([0.0, 0.0, 2.0], [0.0, 0.0]),
                vertex([1.0, 0.0, 2.0], [1.0, 0.0]),
                vertex([0.0, 1.0, 2.0], [0.0, 1.0]),
                vertex([1.0, 1.0, 2.0], [1.0, 1.0]),
            ],
            indices: vec![0, 1, 2, 3, 2, 1, 0, 1, 2, 3, 2, 1],
            transparents: vec![part(5, 0, 1, Some(LightmapKey { page: 7, palette: Some(2) })), part(6, 6, 2, None)],
            ..Default::default()
        }
    }

    /// The part of a water material becomes one surface under the shader's
    /// look: its vertices shared by the two triangles, its frame the
    /// shader's, its page the lightmap key's; the other material's part is
    /// not water and the level's own passes keep it.
    #[test]
    fn a_pool_part_becomes_one_surface() {
        let shaders = BTreeMap::from([(5u16, pool(true, Some(Reflection::Flat([10, 20, 30]))))]);
        let b = build(&world(), &shaders, 0xfeed);
        assert_eq!(b.pack.structure_checksum, 0xfeed);
        assert_eq!(b.pack.surfaces.len(), 1);
        assert_eq!(b.parts, HashSet::from([(Owner::Cluster(3), 1)]));
        let s = &b.pack.surfaces[0];
        assert_eq!((s.look, s.cluster, s.vertices.len(), s.triangles.len()), (0, 3, 4, 2));
        assert_eq!(s.page, page_code(Some(LightmapKey { page: 7, palette: Some(2) })));
        assert_eq!(s.triangles, vec![[0, 1, 2], [3, 2, 1]]);
        let v = s.vertices[3];
        assert_eq!((v.position, v.uv, v.lightmap), ([1.0, 1.0, 2.0], [1.0, 1.0], [0.5, 0.5]));
        assert_eq!(v.water, [0.0; 9], "a flat surface: no wave amplitude");
        assert_eq!((v.normal, v.tangent, v.binormal), ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0]));
        assert_eq!(b.pack.looks.len(), 1);
        assert_eq!(b.dropped, 0);
        // The surface reads as a pack's does: every triangle names a vertex.
        assert!(b.pack.to_bytes().is_ok());
    }

    /// A part whose indices run past the world, or past a vertex it names,
    /// is left out and counted.
    #[test]
    fn a_part_the_world_lacks_is_dropped_and_counted() {
        let mut w = world();
        w.indices[5] = 99;
        let shaders = BTreeMap::from([(5u16, pool(false, None))]);
        let b = build(&w, &shaders, 1);
        assert_eq!((b.pack.surfaces[0].triangles.len(), b.dropped), (1, 1));
        w.transparents[0].index_count = 600;
        let b = build(&w, &shaders, 1);
        assert!(b.pack.surfaces.is_empty() && b.parts.is_empty());
        assert_eq!(b.dropped, 200);
    }

    /// The shader's values land on the look's: the bump's tile on the slope
    /// array's transform, the maps by key and layout, a still flat body that
    /// reflects and refracts and has no wave, foam or colour.
    #[test]
    fn the_look_maps_the_shader_onto_the_water_values() {
        use water_pack::param as q;
        let l = look_of(&pool(true, Some(Reflection::Flat([1, 2, 3]))), 5);
        assert_eq!(l.name, "levels\\test\\shaders\\pool");
        assert_eq!(l.options, Options { global_shape: 0, foam: 0, reflection: 1, refraction: REFRACTION_FIXED, bank_alpha: 0, watercolor: 0, no_dynamic_lights: false, cube_reflection: false });
        assert_eq!(l.options.refraction, 2, "no depth term in the shift");
        assert_eq!(&l.params[q::SLOPE_XFORM..q::SLOPE_XFORM + 4], &[4.0, 2.0, 0.0, 0.0]);
        assert_eq!(&l.params[q::SLOPE_RANGE..q::SLOPE_RANGE + 2], &[SLOPE_RANGE, SLOPE_RANGE]);
        assert_eq!((l.params[q::WAVE_HEIGHT], l.params[q::WAVE_HEIGHT_AUX]), (0.0, 1.0));
        assert_eq!(&l.params[q::DISPLACEMENT_RANGE..q::DISPLACEMENT_RANGE + 3], &[0.0; 3]);
        assert_eq!(&l.params[q::CHOPPINESS..q::CHOPPINESS + 3], &[0.0; 3]);
        assert_eq!((l.params[q::WATERCOLOR_COEFFICIENT], l.params[q::WATER_MURKINESS]), (0.0, 0.0));
        assert_eq!(&l.params[q::WATER_DIFFUSE..q::WATER_DIFFUSE + 3], &[0.0; 3]);
        assert_eq!((l.params[q::REFLECTION_COEFFICIENT], l.params[q::SUNSPOT_CUT], l.params[q::FRESNEL_COEFFICIENT]), (1.0, 1.0, FRESNEL_F0));
        assert_eq!((l.params[q::TIME_WARP_PERIOD], l.params[q::TIME_WARP_AUX_PERIOD]), (0.0, 0.0));
        let slope = l.maps[water_pack::map::SLOPE];
        assert_eq!((slope.key, slope.layout, slope.layers), (key(5, 1), Layout::Array, 0));
        let cube = l.maps[water_pack::map::ENVIRONMENT];
        assert_eq!((cube.key, cube.layout, cube.layers, cube.clamp), (key(5, 2), Layout::Cube, 6, true));
        assert_ne!(slope.key, cube.key);
        assert_eq!(l.maps[water_pack::map::DISPLACEMENT], MapRef::default());
        // A shader with no maps reflects nothing and keeps the stand-ins.
        let bare = look_of(&pool(false, None), 5);
        assert_eq!(bare.options.reflection, 0);
        assert!(bare.maps.iter().all(|m| *m == MapRef::default()));
        // The look reaches the shader's block: the slope's tile and the scroll.
        let block = native_render::water::look_block(&l, 10.0, EXPOSURE, Mode::Retail, [0.0; 3], [0.0; 2]);
        assert_eq!(&block[8..12], &[4.0, 2.0, (SLOPE_SCROLL[0] * 10.0).rem_euclid(1.0), (SLOPE_SCROLL[1] * 10.0).rem_euclid(1.0)]);
        // The block's refraction mode (row 14, z) is the fixed offset's 2,
        // which the shader reads as no thickness or distance scaling.
        assert_eq!(block[14 * 4 + 2], 2.0);
    }

    /// A shrunk map is the mean of the texels each output covers (a box
    /// filter, not the nearest texel); a grown one blends its neighbours; a
    /// map kept at its size is itself.
    #[test]
    fn a_bump_is_box_filtered_down_and_blended_up() {
        // 4 x 4, red alternating 0 and 200 by column: nearest would keep
        // 0 or 200, the box mean is 100.
        let rgba: Vec<u8> = (0..16).flat_map(|i| [if i % 2 == 0 { 0 } else { 200 }, 128, 0, 255]).collect();
        let half = resample(&rgba, 4, 4, 2);
        assert!(half.chunks_exact(4).all(|t| t == [100, 128, 0, 255]), "{half:?}");
        assert_eq!(resample(&rgba, 4, 4, 4), rgba);
        // 2 x 2 grown to 4 x 4: the corners keep their values, between them
        // a blend.
        let two = [0u8, 0, 0, 255, 200, 0, 0, 255, 0, 0, 0, 255, 200, 0, 0, 255];
        let up = resample(&two, 2, 2, 4);
        assert_eq!((up[0], up[4 * 3]), (0, 200));
        assert!(up[4] > 0 && up[4] < 200 && up[8] > up[4], "{:?}", &up[..16]);
        // A big map keeps up to the cap.
        let image = Image::from_rgba(1024, 1024, vec![9; 1024 * 1024 * 4], Vec::new());
        let b = Bump::of(&image);
        assert_eq!((b.side, b.rgba.len(), b.rgba[0]), (512, 512 * 512 * 4, 9));
    }

    /// A flat place of a `V8U8` bump is stored as 0 and has no slope, and the
    /// values either side of it are small slopes and not the steepest.
    #[test]
    fn a_signed_bump_is_flat_at_nought() {
        let texels = [0u8, 0, 0, 255, 255, 1, 0, 255, 127, 129, 0, 255, 0, 0, 0, 255];
        let image = || Image::from_rgba(2, 2, texels.to_vec(), Vec::new());
        let bump = Bump::read(image(), tags::PixelFormat::V8U8);
        let slopes: Vec<[u8; 2]> = bump.rgba.chunks_exact(4).map(|t| [t[0], t[1]]).collect();
        assert_eq!(slopes, [[128, 128], [127, 129], [255, 1], [128, 128]]);
        let shader = |b: u8| (f32::from(b) - 128.0) / 127.0 * SLOPE_RANGE - 0.5 * SLOPE_RANGE;
        assert!(slope_texels(&bump)[..8].chunks_exact(4).all(|t| shader(t[0]).abs() < 0.01 && shader(t[1]).abs() < 0.01));
        // Any other format is biased as it is stored.
        assert_eq!(Bump::read(image(), tags::PixelFormat::P8Bump).rgba, texels);
    }

    fn h1_pool(h1: H1Water) -> Shader {
        Shader { h1: Some(h1), ..pool(true, Some(Reflection::Flat([1, 2, 3]))) }
    }

    /// A Halo 1 water's ripples become the look's slope layers: the root
    /// ripple's angle and velocity the aux scroll, each ripple's
    /// contribution its weight over the sum, its repeats
    /// its tile, its angle and velocity its scroll over the root's.
    #[test]
    fn a_halo1_waters_ripples_become_slope_layers() {
        use water_pack::param as q;
        let ripples = vec![
            Ripple { offset: [0.5, 0.25], contribution: 1.0, angle: 0.0, velocity: 0.02, repeats: 3 },
            Ripple { offset: [0.0; 2], contribution: 2.0, angle: std::f32::consts::FRAC_PI_2, velocity: 0.01, repeats: -1 },
        ];
        let h1 = H1Water { root: Some([std::f32::consts::FRAC_PI_2, 0.05, 4.0]), ripples, ..Default::default() };
        let shader = h1_pool(h1.clone());
        let s = h1_slopes(&h1, shader.tile);
        assert!(s.root_scroll[0].abs() < 1e-6 && (s.root_scroll[1] - 0.05).abs() < 1e-6, "{:?}", s.root_scroll);
        assert_eq!(s.root_weight, 0.0);
        assert_eq!(s.layers[0][6], 1.0 / 3.0);
        assert_eq!(s.layers.len(), 2);
        assert_eq!(&s.layers[0][..4], &[12.0, 6.0, 0.5, 0.25], "repeats 3 with phase");
        assert!((s.layers[0][4] - 0.02).abs() < 1e-6 && (s.layers[0][5] - 0.15).abs() < 1e-6);
        assert_eq!(&s.layers[1][..4], &[-4.0, -2.0, 0.0, 0.0], "signed repeats");
        assert!((s.layers[1][4]).abs() < 1e-5 && (s.layers[1][5] + 0.04).abs() < 1e-6);
        let total = s.root_weight + s.layers.iter().map(|l| l[6]).sum::<f32>();
        assert!((total - 1.0).abs() < 1e-6, "the layers average: {total}");
        // On the look: the aux's weight is the root of the amplitude, the
        // layers sit after the aux values, a fifth is none.
        let l = look_of(&shader, 5);
        assert_eq!(l.params[q::WAVE_HEIGHT_AUX], 0.0);
        assert_eq!(l.params[q::SLOPE_SCROLL..q::SLOPE_SCROLL + 2], s.root_scroll);
        assert_eq!(&l.params[q::LAYER..q::LAYER + 7], &s.layers[0]);
        assert_eq!(&l.params[q::LAYER + 7..q::LAYER + 14], &s.layers[1]);
        assert!(l.params[q::LAYER + 14..].iter().all(|v| *v == 0.0));
        // A bad contribution is no weight; more than four ripples read four.
        let bad = H1Water { root: None, ripples: vec![Ripple { offset: [0.0; 2], contribution: f32::NAN, angle: f32::INFINITY, velocity: 1.0, repeats: 1 }; 6], ..Default::default() };
        let s = h1_slopes(&bad, [1.0, 1.0]);
        assert_eq!((s.layers.len(), s.root_weight, s.root_scroll), (4, 1.0, SLOPE_SCROLL), "no root keeps the pool's scroll");
        assert!(s.layers.iter().all(|l| l[6] == 0.0 && l[4..6] == SLOPE_SCROLL));
    }

    #[test]
    fn a_painted_reflection_reads_the_mask_and_both_endpoints_after_the_layers() {
        use water_pack::param as q;
        let facing = [0.3, 0.5, 0.48, 0.1];
        let grazing = [1.0; 4];
        let mut water = h1_water(&[[1.0; 4], [0.0, 0.0, 1.0, 1.0], [1.0; 4], [0.0; 4], facing, grazing, [4.0, 0.9, 0.6, 0.0]]);
        water.mask = Some(Bump { side: 1, rgba: vec![255, 255, 255, 37] });
        let mut shader = h1_pool(water);
        shader.bump = Some(Bump { side: 8, rgba: vec![255; 8 * 8 * 4] });
        let look = look_of(&shader, 5);
        assert_eq!(&look.params[q::FACING..q::GRAZING], &facing);
        assert_eq!(&look.params[q::GRAZING..q::SLOPE_LOD_BIAS], &grazing);
        assert_eq!(look.params[q::SLOPE_LOD_BIAS], 0.6);
        let textures = textures_of(&shader, 5);
        let levels = &textures[0].levels;
        assert_eq!(levels.iter().map(|level| level[0]).collect::<Vec<_>>(), [255, 236, 217, 198]);
        assert_eq!(look.params[q::REFRACTION_TEXCOORD_SHIFT], 0.0);
        assert_eq!(look.options.bank_alpha, 2);
        let key = look.maps[water_pack::map::WATERCOLOR].key;
        let mask = textures_of(&shader, 5).into_iter().find(|t| t.key == key).unwrap();
        assert_eq!(mask.levels[0][3], 37);
        // b30's `water` (flags 1): the mask's colour leaves the scene alone.
        assert_eq!(look.options.watercolor, 0);
    }

    /// Battle Creek's `beaver water` as converted (flags 3: the mips
    /// vector's last value 1): its mask's colour multiplies the scene
    /// behind (`watercolor` 1). A shader converted before the flag was
    /// carried holds 0 there and leaves the scene alone; with no mask
    /// there is no painted reflection, so no colour map either.
    #[test]
    fn a_painted_reflection_with_flag_bit_1_multiplies_the_scene_by_its_mask() {
        let facing = [0.1686, 0.2235, 0.957, 1.0];
        let grazing = [0.251, 0.306, 0.957, 1.0];
        let vectors = |flag: f32| [[4.0, 4.0, 0.0, 0.0], [1.658, 0.05, 4.0, 0.0], facing, grazing, [1.0, 0.95, 0.2, flag]];
        let mut beaver = h1_water(&vectors(1.0));
        assert!(beaver.background);
        assert_eq!((beaver.ramp, beaver.mips), (Some([facing, grazing]), [1.0, 0.95, 0.2]));
        assert!(!h1_water(&vectors(0.0)).background);
        assert_eq!(look_of(&h1_pool(beaver.clone()), 5).options.watercolor, 0, "no mask, no painted reflection");
        beaver.mask = Some(Bump { side: 1, rgba: vec![74, 109, 222, 255] });
        let look = look_of(&h1_pool(beaver.clone()), 5);
        assert_eq!((look.options.watercolor, look.options.bank_alpha), (1, 2));
        beaver.background = false;
        assert_eq!(look_of(&h1_pool(beaver), 5).options.watercolor, 0);
    }

    /// A Halo 1 water reflects its cube or the probe, never a mirror: the
    /// look's option says so; a Halo 2 pool's does not, and its look takes
    /// the shader's one tile with no layers.
    #[test]
    fn a_halo1_water_chooses_the_cube_and_a_halo2_pool_the_mirror() {
        use water_pack::param as q;
        let h1 = look_of(&h1_pool(H1Water::default()), 5);
        assert!(h1.options.cube_reflection);
        assert_eq!(h1.options.reflection, 1);
        let h2 = look_of(&pool(true, Some(Reflection::Flat([1, 2, 3]))), 5);
        assert!(!h2.options.cube_reflection);
        assert!(h2.params[q::LAYER..].iter().all(|v| *v == 0.0));
        assert_eq!((h2.params[q::WAVE_HEIGHT_AUX], &h2.params[q::SLOPE_SCROLL..q::SLOPE_SCROLL + 2]), (1.0, &SLOPE_SCROLL[..]));
        // The frame plans a mirror for the Halo 2 pool's plane only.
        let plan = |look: Look| {
            let mut s = Pack { looks: vec![look], ..Default::default() };
            let v = |x: f32, y: f32| Vertex { position: [x, y, 1.0], ..Default::default() };
            s.surfaces = vec![Surface { look: 0, page: -1, cluster: 0, vertices: vec![v(0.0, 0.0), v(4.0, 0.0), v(0.0, 4.0)], triangles: vec![[0, 1, 2]] }];
            native_render::water::planes(&s).len()
        };
        assert_eq!((plan(h1), plan(h2)), (0, 1));
    }

    /// The ripple vectors of a converted shader give the Halo 1 water: the
    /// root, then the layers its count names; a shader with only the tile
    /// gives neither.
    #[test]
    fn the_converted_shaders_vectors_give_the_halo1_water() {
        let r = |c: f32| Ripple { offset: [0.0; 2], contribution: c, angle: 1.0, velocity: 0.5, repeats: 2 };
        let v = [[4.0, 4.0, 0.0, 0.0], [1.5, 0.05, 4.0, 2.0], r(0.5).vector(), r(0.25).vector(), [0.0, 0.5, 0.5, 0.0]];
        let w = h1_water(&v);
        assert_eq!(w, H1Water { root: Some([1.5, 0.05, 4.0]), ripples: vec![Ripple { offset: [0.0, 0.5], ..r(0.5) }, Ripple { offset: [0.5, 0.0], ..r(0.25) }], ..Default::default() });
        assert_eq!(h1_water(&v[..1]), H1Water::default());
        // A count past the vectors present reads those present.
        let short = [v[0], [1.5, 0.05, 4.0, 4.0], r(0.5).vector()];
        assert_eq!(h1_water(&short).ripples, vec![r(0.5)]);
    }

    /// The bump's signed slopes come out of the shader's decode as the slope
    /// `d * SLOPE_RANGE / 2`: the middle none, the ends the extremes.
    #[test]
    fn a_bump_becomes_a_biased_slope_array() {
        let texels = slope_texels(&pool(true, None).bump.unwrap());
        let shader = |b: u8| (f32::from(b) - 128.0) / 127.0 * SLOPE_RANGE - 0.5 * SLOPE_RANGE;
        // Texel 0: no slope. Texel 1: red full, green the least.
        assert!(shader(texels[0]).abs() < 0.01 && shader(texels[1]).abs() < 0.01, "{texels:?}");
        assert!((shader(texels[4]) - 0.5 * SLOPE_RANGE).abs() < 0.01);
        assert!((shader(texels[5]) + 0.5 * SLOPE_RANGE).abs() < 0.01);
        assert_eq!((texels[2], texels[3]), (128, 255));
        assert_eq!(texels.len(), 16);
    }

    /// A shader's maps become pack textures under the look's keys: the
    /// bump one square slice, a cube six stacked slices with a mip chain to
    /// a texel a slice, a flat reflection a one-texel cube.
    #[test]
    fn the_maps_become_stacked_pack_textures() {
        let faces: Vec<u8> = (0..6u8).flat_map(|f| vec![f * 40; 2 * 2 * 4]).collect();
        let t = textures_of(&pool(true, Some(Reflection::Cube { side: 2, faces })), 5);
        assert_eq!(t.len(), 2);
        let (slope, cube) = (&t[0], &t[1]);
        assert_eq!((slope.key, slope.width, slope.height, slope.levels.len()), (key(5, 1), 2, 2, 2));
        assert_eq!((cube.key, cube.width, cube.height, cube.levels.len()), (key(5, 2), 2, 12, 2));
        assert_eq!(cube.levels[0].len(), 12 * 2 * 4);
        // The 2x2 face is a texel at level 1: its own value.
        assert_eq!(cube.levels[1], (0..6u8).flat_map(|f| [f * 40; 4]).collect::<Vec<u8>>());
        assert!(cube.rgba_levels().len() == 2);
        let flat = textures_of(&pool(false, Some(Reflection::Flat([9, 8, 7]))), 5);
        assert_eq!((flat[0].width, flat[0].height, flat[0].levels.len()), (1, 6, 1));
        assert_eq!(&flat[0].levels[0][..4], &[9, 8, 7, 255]);
    }

    /// A cube from the decoder keeps its faces opaque and square; a cube of
    /// non-square faces is refused; a flat image is its mean colour.
    #[test]
    fn a_decoded_cube_and_a_flat_image_make_reflections() {
        let cube = |w, h| LayeredImage { dim: TextureDim::Cube, width: w, height: h, layers: 6, rgba: vec![7; (w * h * 6 * 4) as usize], mips: Vec::new() };
        let Some(Reflection::Cube { side, faces }) = Reflection::cube(&cube(4, 4)) else { panic!("a cube") };
        assert_eq!((side, faces.len()), (4, 6 * 4 * 4 * 4));
        assert!(faces.chunks_exact(4).all(|t| t == [7, 7, 7, 255]));
        assert!(Reflection::cube(&cube(4, 2)).is_none());
        let image = Image::from_rgba(2, 1, vec![0, 100, 200, 255, 100, 200, 0, 255], Vec::new());
        assert_eq!(Reflection::flat(&image), Reflection::Flat([50, 150, 100]));
        // A bump map that is not square is kept square.
        let image = Image::from_rgba(4, 2, vec![1; 4 * 2 * 4], Vec::new());
        let b = Bump::of(&image);
        assert_eq!((b.side, b.rgba.len()), (4, 4 * 4 * 4));
        assert_eq!(fit_side(300, 200, BUMP_SIDE), 512);
        assert_eq!(fit_side(100, 100, BUMP_SIDE), 128);
        assert_eq!(fit_side(1024, 1024, BUMP_SIDE), 512, "capped");
    }

    /// The pack's page number holds a key and gives it back.
    #[test]
    fn a_lightmap_page_round_trips_its_code() {
        for k in [LightmapKey { page: 0, palette: None }, LightmapKey { page: 513, palette: Some(0) }, LightmapKey { page: u16::MAX, palette: Some(255) }] {
            assert_eq!(page_key(page_code(Some(k))), Some(k));
        }
        assert_eq!((page_code(None), page_key(-1)), (-1, None));
    }

    /// A vertex's frame is orthonormal and its binormal makes
    /// `cross(binormal, tangent)` the normal, as the shader rebuilds it; a
    /// vertex with no normal or tangent takes the face's and a
    /// perpendicular.
    #[test]
    fn a_frame_is_square_and_follows_the_normal() {
        let (t, b, n) = frame_of([0.0, 0.0, 2.0], [1.0, 0.0, 0.5], [0.0; 3]);
        assert!(dot(t, b).abs() < 1e-6 && dot(t, n).abs() < 1e-6 && dot(b, n).abs() < 1e-6);
        let rebuilt = cross(b, t);
        assert!((0..3).all(|i| (rebuilt[i] - n[i]).abs() < 1e-6), "{rebuilt:?} vs {n:?}");
        let (t, b, n) = frame_of([0.0; 3], [0.0; 3], [0.0, 3.0, 0.0]);
        assert_eq!(n, [0.0, 1.0, 0.0]);
        assert!((dot(t, t) - 1.0).abs() < 1e-6 && dot(t, n).abs() < 1e-6);
        let rebuilt = cross(b, t);
        assert!((0..3).all(|i| (rebuilt[i] - n[i]).abs() < 1e-6));
    }

    /// Halo 2's water module (the page light, no dynamic lights, no
    /// atmosphere, the reflections, the body) parses and validates as one.
    #[test]
    fn the_water_source_validates() {
        let fog = crate::sea::Fog { near: 5.0, far: 110.0, colour: [0.25, 0.5, 1.0] };
        let misty = Open { look: "ocean".into(), height: -6.81, far: 512.0, fog: Some(fog) };
        let clear = Open { fog: None, ..misty.clone() };
        for sea in [None, Some(&clear), Some(&misty)] {
            let module = wgpu::naga::front::wgsl::parse_str(&native_render::water::source(&light(sea))).unwrap();
            wgpu::naga::valid::Validator::new(wgpu::naga::valid::ValidationFlags::all(), wgpu::naga::valid::Capabilities::all())
                .validate(&module)
                .unwrap();
            assert!(!light_wgsl(sea).contains("SEA_"));
        }
        assert_eq!(light_wgsl(Some(&clear)), light_wgsl(None), "no fog of its own");
        assert!(light_wgsl(Some(&misty)).contains("(-6.81)"));
        let w = light_wgsl(None);
        for f in ["fn water_light(", "fn water_dynamic(", "fn water_fog("] {
            assert!(w.contains(f), "{f}");
        }
        assert!(w.contains(&format!("@group(1) @binding({LIGHT_BINDING}) var water_page")));
        assert!(!w.contains("LIGHT_"));
        assert_eq!(light(None).entries.len(), 2);
    }
}
