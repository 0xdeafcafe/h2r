//! Clouds (docs/engine/native-render/post/clouds.md): a raymarched layer
//! of volumetric cloud over the open sky, in the post slot after the last
//! game view's last op, before Edge anti-aliasing and Glamour, so both
//! smooth and bloom it. The Graphics row Clouds turns it on; a map draws
//! clouds only when it has a `clds` tag (or, for a converted store level,
//! its own `clouds.yaml`), which the game puts in force through
//! [`sky_clouds`].
//!
//! The technique is the one Horizon Zero Dawn and Frostbite describe: a
//! weather map (coverage and cloud type), a shape volume (Perlin-Worley and
//! Worley octaves) and a detail volume, made once on the GPU by compute
//! passes with their mip levels ([`Clouds::make_noise`]); a march of the
//! view ray through the layer's slab (towers, decks or a blend of both), the
//! sun's light marched through the cloud in four multiple-scattering octaves
//! of Beer's law and a two-lobe phase, a powder term, the sky's light from
//! above shaded by the cloud above and lifted by the ground's bounce,
//! energy-conserving steps, an exposure curve capped by the painted sky's
//! brightness and aerial haze that takes a far cloud's colour to the painted
//! sky's ([`light`]); a quarter of the pixels marched, blended with last frame's
//! result reprojected, the sun's shafts blurred from the clear sky round
//! it, then upsampled over the scene with the W-buffer's depth hiding what
//! a surface stands in front of.
//!
//! The shipped layers are each game's own painted clouds with depth
//! (clouds.md, "The styles by game"): Halo 1's thin sheet of small puffs,
//! Halo 2's painted cloud made full, Halo 3's heaped cumulus. A
//! layer's opacity is set by its fullest column (`opacity`,
//! [`light::density_of`]) and its colour is the sun's and the sky's light
//! alone. An item can still squeeze the contrast and grade to three painted
//! tones (`contrast`, `paint`, [`light::ramp`]); no shipped one does. Over
//! a sky with painted cloud layers the cover fades in over the item's blend
//! band as the painted layer fades out (`sky_clouds::painted_share`).
//!
//! With the item's `paint_shape` the painted layer is the sheet's mask:
//! the sky's painted cloud layers alone, drawn over black into a cube
//! ([`PaintCube`], `Walk::paint_cube`, the sky stages replayed under
//! [`paint_scope`]), are read along the direction from the map's origin,
//! each texel's value (with its fine texture) ranked in the painting's own
//! histogram and mapped to a cover ([`light::paint_rank`],
//! [`light::paint_opacity`]) that stands in for the weather's broad field
//! ([`light::masked_weather`]): the painting places the cloud and the
//! shape noise is its pattern, as a painted layer's mask and tile. The
//! sheet is deepest where the painting is full ([`light::paint_top`]) and
//! its density follows the elevation's sine by the item's slant
//! ([`light::paint_slant`]).
//!
//! The clouds sit in the map's painted sky rather than replace it: the
//! sky's model is drawn once per level into a small cube ([`SkyCube`],
//! drawn by the frame graph's `Walk::sky_cube`), whose numbers
//! (`clouds_sky.wgsl`, [`light::sky_stats`]) give the sky's light, the
//! ground's bounce and the brightness cap's floor, and whose blurred
//! texels give the haze's colour, the cap behind each cloud, and the sky's
//! own light about each cloud from above and from the horizon under it
//! ([`light::local_light`]). The sun is
//! the Dynamic lighting's or the item's, never the cube's: the cube's
//! brightest lobe is reported ([`sky_report`], `render.clouds`) to tune
//! the item's sun by.
//!
//! It reads the scene's depth and colour and writes the scene's colour only, so the
//! walk's hashes and the simulation do not move with it. Each eye of a
//! stereo draw has its own targets and so its own history; the volume is in
//! world space, both eyes share the clock and the frame's dither
//! ([`clock`], keyed by the eye draw), and the dither is keyed by the ray's
//! world direction ([`light::dither`]), so a cloud reads the same in both.

use bytemuck::{Pod, Zeroable};
use sky_clouds::SkyClouds;
use frame_types::{Mat4, RenderCamera};

use crate::frame_graph::targets::COLOUR_FORMAT;

/// Texels a side of the shape volume, the detail volume and the weather map.
pub const SHAPE_SIZE: u32 = 128;
pub const DETAIL_SIZE: u32 = 64;
pub const WEATHER_SIZE: u32 = 256;

/// Mip levels of the shape and the detail volumes, down to one texel.
pub const SHAPE_MIPS: u32 = SHAPE_SIZE.ilog2() + 1;
pub const DETAIL_MIPS: u32 = DETAIL_SIZE.ilog2() + 1;

/// The fine steps at least across the layer's thickness ([`fine_step`]).
pub const FINE_STEPS_ACROSS: f32 = 28.0;
/// The most optical depth a fine step through a full cloud takes
/// ([`fine_step`]): over that a step skips through a cloud's rim, and the
/// cloud reads as a flat card rather than a volume.
pub const STEP_OD: f32 = 0.5;

/// The shadow on the level.
pub mod now;
pub mod shade;

/// Passes a frame records: the shadow's two ([`shade::LABELS`]), march,
/// resolve, shaft source, shafts, composite.
pub const PASSES: u64 = 7;

/// The passes [`Clouds::apply`] records each frame after the noise, in
/// order, as `render.frame` lists them under the `clouds` stage
/// (docs/engine/native-render/post/clouds.md, "The passes"): each one's
/// label and the size and format of the colour it draws, for a scene of
/// `scene` texels marched at `scale` ([`march_scale`]). The march, the
/// shaft source and the shafts draw at a quarter of the history, the
/// resolve the history; the shade and the composite (`None`) draw the
/// scene's colour.
pub fn frame_passes(scene: (u32, u32), scale: u32) -> [(&'static str, Option<((u32, u32), wgpu::TextureFormat)>); PASSES as usize] {
    let history = march_size(scene, scale);
    let quarter = sparse_size(history);
    [
        (shade::LABELS[0], Some(((shade::SIDE, shade::SIDE), SHAFT_FORMAT))),
        (shade::LABELS[1], None),
        ("Clouds march", Some((quarter, CLOUD_FORMAT))),
        ("Clouds resolve", Some((history, CLOUD_FORMAT))),
        ("Clouds shaft source", Some((quarter, CLOUD_FORMAT))),
        ("Clouds shafts", Some((quarter, SHAFT_FORMAT))),
        ("Clouds composite", None),
    ]
}

/// Whether a frame drawn with `options` has the volumetric layer: the Clouds
/// row On or Fast, and never under Retail, whose sky is the map's painted one alone.
/// All that goes with the layer (the painted clouds' fade, the sky and paint
/// cubes) follows this one answer.
pub fn drawn_with(options: &crate::RenderOptions) -> bool {
    options.clouds != crate::options::Clouds::Off && options.lighting != crate::lighting::Lighting::Retail
}

/// Whether a frame drawn with `options` draws the clouds and the mist the
/// cheaper way ([`Clouds::fast`], [`crate::mist::Mists::fast`]).
pub fn fast(options: &crate::RenderOptions) -> bool {
    options.clouds == crate::options::Clouds::Fast
}

/// The label of the noise's passes ([`Clouds::make_noise`]), recorded
/// once, ahead of the first frame's.
pub const NOISE_LABEL: &str = "Clouds noise";

/// The march target's size for a history of `march` texels: one texel of
/// each 2x2 a frame (`clouds.wgsl`'s `march_phase`).
pub fn sparse_size(march: (u32, u32)) -> (u32, u32) {
    (march.0.max(1).div_ceil(2), march.1.max(1).div_ceil(2))
}
/// Passes the noise is made with, once: shape, detail, weather, and the
/// shape's and the detail's mip levels.
pub const NOISE_PASSES: u64 = 5;

/// The current march's share of a resolved texel marched this frame (one
/// of each 2x2 a frame, `clouds.wgsl`'s `march_phase`); the others take
/// the march upsampled at a quarter of it. The rest is history. Over the
/// four frames a texel waits for its march, about 0.92 a frame:
/// low, for the march's grain is then lost in some thirty frames of it.
pub const HISTORY_WEIGHT: f32 = 0.18;

const NOISE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const CLOUD_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const FRONT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
const SHAFT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;

const IDENTITY: Mat4 = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

/// The render module: the shared noise, the passes, then the shadow's with
/// what they look the level's sun up by.
pub fn render_source() -> String {
    render_module(None)
}

/// The files that take the place of the render and the noise-making passes'
/// own shaders in the running game ([`crate::native_reload`]).
pub const RENDER_FILE: &str = "clouds.wgsl";
pub const MAKE_FILE: &str = "clouds_make.wgsl";

/// [`render_source`] with `text` for `clouds.wgsl`, the build's with none.
fn render_module(text: Option<&str>) -> String {
    let passes = text.unwrap_or(include_str!("clouds.wgsl"));
    let shade = [shaders::psh::SUN_WGSL, include_str!("clouds_over.wgsl"), include_str!("clouds_shade.wgsl")].join("\n");
    format!("{}\n{passes}\n{shade}", include_str!("clouds_noise.wgsl"))
}

/// [`make_source`] with `text` for `clouds_make.wgsl`, the build's with none.
fn make_module(text: Option<&str>) -> String {
    format!("{}\n{}", include_str!("clouds_noise.wgsl"), text.unwrap_or(include_str!("clouds_make.wgsl")))
}

/// The noise-making module: the shared noise, then the compute passes.
pub fn make_source() -> String {
    make_module(None)
}

/// The sky cube's numbers' module ([`SkyCube::finish`]).
pub fn sky_source() -> &'static str {
    include_str!("clouds_sky.wgsl")
}

/// Texels a side of the sky cube's faces, and its levels down to one texel.
pub const SKY_SIZE: u32 = 32;
pub const SKY_LEVELS: u32 = SKY_SIZE.ilog2() + 1;
/// Frames after which a drawn sky cube is drawn again with no cut: a sky
/// whose model loaded after the cut's frame, or one the level changed
/// without a cut.
pub const SKY_REFRESH: u32 = 600;
/// Passes [`SkyCube::finish`] records: the levels and the numbers.
pub const SKY_PASSES: u64 = 2;
/// Bytes of the sky cube's numbers (`SkyStats`: four vectors).
pub const SKY_STATS_BYTES: u64 = 64;

/// The paint cube's numbers' module ([`PaintCube::finish`]).
pub fn paint_source() -> &'static str {
    include_str!("clouds_paint.wgsl")
}

/// Texels a side of the paint cube's faces ([`PaintCube`]): a 256² mask
/// over the dome tiled eight times by its cloud texture holds about this
/// much detail a quarter turn; and its levels down to one texel.
pub const PAINT_SIZE: u32 = 512;
pub const PAINT_LEVELS: u32 = PAINT_SIZE.ilog2() + 1;
/// The paint cube's faces, all of which a first draw or a cut draws
/// ([`PaintCube::due`]); after that one a frame in turn, so the painted
/// tile's scroll is followed a face at a time with no step.
pub static PAINT_FACES: [u8; 6] = [0, 1, 2, 3, 4, 5];
/// Compute passes a paint cube's draw records after its faces: the levels
/// and the numbers.
pub const PAINT_PASSES: u64 = 2;
/// The paint cube's numbers' bytes (`PaintStats`: one vector, and the
/// histogram's 32 cumulative shares in eight).
pub const PAINT_STATS_BYTES: u64 = 16 + 4 * light::PAINT_BINS as u64;
/// The band a painted cloud layer's draw takes in the paint cube
/// ([`paint_scope`]): sines past the zenith, so its painted share is 1 at
/// every elevation (`sky_clouds::painted_share`) and it draws whole.
pub const PAINT_BAND: [f32; 2] = [2.0, 3.0];

thread_local! {
    static PAINTING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the sky stages are being replayed into the paint cube
/// ([`paint_scope`]): a sky stage then draws only its painted cloud
/// layers' draws (those with a sky fade band, `PlannedDraw::sky_fade`),
/// each whole ([`PAINT_BAND`]), and nothing else.
pub fn painting() -> bool {
    PAINTING.with(std::cell::Cell::get)
}

/// Holds [`painting`] on until dropped.
pub struct PaintScope(bool);

impl Drop for PaintScope {
    fn drop(&mut self) {
        let was = self.0;
        PAINTING.with(|p| p.set(was));
    }
}

/// [`painting`] on for the scope's life (`Walk::paint_cube`).
pub fn paint_scope() -> PaintScope {
    PaintScope(PAINTING.with(|p| p.replace(true)))
}

/// The CPU twin of `clouds_noise.wgsl`, function for function: the GPU test
/// compares the volumes the compute passes make with these.
pub mod noise {
    pub fn hash_u32(v: u32) -> u32 {
        let mut x = v;
        x ^= x >> 16;
        x = x.wrapping_mul(0x7feb_352d);
        x ^= x >> 15;
        x = x.wrapping_mul(0x846c_a68b);
        x ^= x >> 16;
        x
    }

    pub fn hash3(c: [u32; 3], seed: u32) -> u32 {
        hash_u32(c[0] ^ hash_u32(c[1] ^ hash_u32(c[2] ^ seed)))
    }

    /// The top 24 bits as a number in 0..1.
    pub fn unit(h: u32) -> f32 {
        (h >> 8) as f32 / 16_777_216.0
    }

    fn wrap_cell(c: [i32; 3], cells: i32) -> [u32; 3] {
        c.map(|v| v.rem_euclid(cells) as u32)
    }

    fn mix(a: f32, b: f32, t: f32) -> f32 {
        a * (1.0 - t) + b * t
    }

    fn split(p: [f32; 3], cells: u32) -> ([i32; 3], [f32; 3]) {
        let q = p.map(|v| v * cells as f32);
        (q.map(|v| v.floor() as i32), q.map(|v| v - v.floor()))
    }

    /// Worley noise, inverted: 1 at a feature point, 0 a cell away.
    pub fn worley(p: [f32; 3], cells: u32, seed: u32) -> f32 {
        let n = cells as i32;
        let (id, f) = split(p, cells);
        let mut best = 1e9_f32;
        for z in -1..=1 {
            for y in -1..=1 {
                for x in -1..=1 {
                    let d = [x, y, z];
                    let h = hash3(wrap_cell([id[0] + x, id[1] + y, id[2] + z], n), seed);
                    let h2 = hash_u32(h);
                    let h3 = hash_u32(h2);
                    let r = [unit(h), unit(h2), unit(h3)];
                    let v: [f32; 3] = std::array::from_fn(|k| d[k] as f32 + r[k] - f[k]);
                    best = best.min(v[0] * v[0] + v[1] * v[1] + v[2] * v[2]);
                }
            }
        }
        1.0 - best.sqrt().clamp(0.0, 1.0)
    }

    fn fade(t: f32) -> f32 {
        t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
    }

    fn grad(h: u32, v: [f32; 3]) -> f32 {
        let [x, y, z] = v;
        match h % 12 {
            0 => x + y,
            1 => -x + y,
            2 => x - y,
            3 => -x - y,
            4 => x + z,
            5 => -x + z,
            6 => x - z,
            7 => -x - z,
            8 => y + z,
            9 => -y + z,
            10 => y - z,
            _ => -y - z,
        }
    }

    /// Gradient (Perlin) noise, about -1..1, tileable over `cells` a side.
    pub fn perlin(p: [f32; 3], cells: u32, seed: u32) -> f32 {
        let n = cells as i32;
        let (i, f) = split(p, cells);
        let u = f.map(fade);
        let corner = |c: [i32; 3]| {
            let h = hash3(wrap_cell([i[0] + c[0], i[1] + c[1], i[2] + c[2]], n), seed);
            grad(h, [f[0] - c[0] as f32, f[1] - c[1] as f32, f[2] - c[2] as f32])
        };
        let x00 = mix(corner([0, 0, 0]), corner([1, 0, 0]), u[0]);
        let x10 = mix(corner([0, 1, 0]), corner([1, 1, 0]), u[0]);
        let x01 = mix(corner([0, 0, 1]), corner([1, 0, 1]), u[0]);
        let x11 = mix(corner([0, 1, 1]), corner([1, 1, 1]), u[0]);
        mix(mix(x00, x10, u[1]), mix(x01, x11, u[1]), u[2])
    }

    pub fn perlin_fbm(p: [f32; 3], cells: u32, octaves: u32, seed: u32) -> f32 {
        let (mut sum, mut total, mut amp, mut c) = (0.0f32, 0.0f32, 1.0f32, cells);
        for o in 0..octaves {
            sum += amp * perlin(p, c, seed + o);
            total += amp;
            amp *= 0.5;
            c *= 2;
        }
        (sum / total * 0.5 + 0.5).clamp(0.0, 1.0)
    }

    pub fn worley_fbm(p: [f32; 3], cells: u32, seed: u32) -> f32 {
        worley(p, cells, seed) * 0.625 + worley(p, cells * 2, seed + 1) * 0.25 + worley(p, cells * 4, seed + 2) * 0.125
    }

    pub fn remap(x: f32, a: f32, b: f32, c: f32, d: f32) -> f32 {
        c + (x - a) / (b - a).max(1e-6) * (d - c)
    }

    pub fn shape_texel(p: [f32; 3]) -> [f32; 4] {
        let pf = perlin_fbm(p, 4, 4, 1);
        let wf = worley_fbm(p, 4, 10);
        let r = remap(pf, 0.0, 1.0, wf, 1.0).clamp(0.0, 1.0);
        [r, worley_fbm(p, 4, 20), worley_fbm(p, 8, 30), worley_fbm(p, 16, 40)]
    }

    pub fn detail_texel(p: [f32; 3]) -> [f32; 4] {
        [worley_fbm(p, 2, 50), worley_fbm(p, 4, 60), worley_fbm(p, 8, 70), fibres(p)]
    }

    pub fn fibres(p: [f32; 3]) -> f32 {
        worley(p, 16, 80) * 0.7 + worley(p, 32, 81) * 0.3
    }

    pub fn weather_texel(uv: [f32; 2]) -> [f32; 4] {
        let p = [uv[0], uv[1], 0.0];
        let raw = perlin_fbm(p, 4, 3, 80) * 0.35 + worley_fbm(p, 12, 90) * 0.65;
        let cover = remap(raw, 0.3, 0.62, 0.0, 1.0).clamp(0.0, 1.0);
        let kind = remap(perlin_fbm(p, 2, 2, 100), 0.35, 0.65, 0.0, 1.0).clamp(0.0, 1.0);
        let height = remap(perlin_fbm(p, 8, 2, 110), 0.35, 0.65, 0.0, 1.0).clamp(0.0, 1.0);
        let sheet = remap(perlin_fbm(p, 3, 5, 120), 0.3, 0.7, 0.0, 1.0).clamp(0.0, 1.0);
        [cover, kind, height, sheet]
    }

    /// The centre of texel `i` of `n` a side, in 0..1.
    pub fn centre(i: u32, n: u32) -> f32 {
        (i as f32 + 0.5) / n as f32
    }
}

/// The CPU twin of the lighting and density in `clouds.wgsl`.
pub mod light {
    use std::f32::consts::PI;

    use sky_clouds::SkyClouds;

    use super::noise::{hash3, remap, unit};

    pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
        let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    fn mix(a: f32, b: f32, t: f32) -> f32 {
        a * (1.0 - t) + b * t
    }

    /// Beer's law: what survives optical depth `d`.
    pub fn beer(d: f32) -> f32 {
        (-d).exp()
    }

    /// The powder term: a thin edge scatters little back towards the eye.
    pub fn powder(d: f32) -> f32 {
        1.0 - (-2.0 * d).exp()
    }

    /// Octaves of the multiple-scattering approximation, and each octave's
    /// extinction and phase eccentricity over the last's (`MS_OCTAVES`,
    /// `MS_ATTEN`, `MS_ECC` in `clouds.wgsl`); its contribution over the
    /// last's is the item's `multi`.
    pub const MS_OCTAVES: u32 = 4;
    pub const MS_ATTEN: f32 = 0.4;
    pub const MS_ECC: f32 = 0.5;
    /// The last octave, the light spread out through a body: what it is at
    /// the lit face and how fast it falls, `1 / (1 + DEEP_LOSS d)`
    /// (`DEEP_SHARE`, `DEEP_LOSS`).
    pub const DEEP_SHARE: f32 = 2.6;
    pub const DEEP_LOSS: f32 = 0.16;
    /// [`DEEP_LOSS`] in a layer of towers ([`towering`]).
    pub const TOWER_LOSS: f32 = 0.09;
    /// The phase's lobes' eccentricities (`G_FORWARD`, `G_BACK`); the
    /// forward one's weight is the item's `silver`.
    pub const G_FORWARD: f32 = 0.85;
    pub const G_BACK: f32 = -0.25;
    /// The light through a cloud seen against its lamp ([`sun_through`]): its
    /// lobe's eccentricity at a thin edge and deep in, the depth it is half way
    /// at, its share of the lamp and how fast it falls (`G_THROUGH`,
    /// `G_SPREAD`, `SPREAD_DEPTH`, `THROUGH`, `THROUGH_LOSS`).
    pub const G_THROUGH: f32 = 0.7;
    pub const G_SPREAD: f32 = 0.4;
    pub const SPREAD_DEPTH: f32 = 15.0;
    pub const THROUGH: f32 = 0.2;
    pub const THROUGH_LOSS: f32 = 0.11;
    /// The cap by the lamp ([`lit_cap`]): the share of its light it goes by, the
    /// most it is, and how close about the lamp (`THROUGH_CAP`, `THROUGH_MOST`,
    /// `THROUGH_FOCUS`).
    pub const THROUGH_CAP: f32 = 3.0;
    pub const THROUGH_MOST: f32 = 0.75;
    pub const THROUGH_FOCUS: f32 = 24.0;
    /// A soft layer's rim ([`soften`]): how far in it is thinner, and the
    /// `softness` it starts at and is whole at (`RIM_DEEP`, `RIM_CRISP`,
    /// `RIM_SOFT`).
    pub const RIM_DEEP: f32 = 1.2;
    pub const RIM_CRISP: f32 = 0.4;
    pub const RIM_SOFT: f32 = 0.9;
    /// The exposure of the cloud's light (`EXPOSURE`).
    pub const EXPOSURE: f32 = 1.6;
    /// The stored colour's luma cap over the painted sky's luma behind the
    /// cloud, its least over the sky cube's peak luma, and the share of the
    /// cap it rolls off from (`TONE_CAP`, `TONE_FLOOR`, `TONE_KNEE`).
    pub const TONE_CAP: f32 = 3.0;
    pub const TONE_FLOOR: f32 = 1.0;
    pub const TONE_KNEE: f32 = 0.85;
    /// The haze's most and its reach's share of the march's (`HAZE`,
    /// `HAZE_REACH`).
    pub const HAZE: f32 = 0.99;
    pub const HAZE_REACH: f32 = 0.4;
    /// The shares of the march's reach, across the ground, from which the
    /// coverage fades and at which it is gone (`COVER_FADE_START`,
    /// `COVER_FADE_END`).
    pub const COVER_FADE_START: f32 = 0.35;
    pub const COVER_FADE_END: f32 = 0.8;
    /// The sky cube's level the haze, the cap and the numbers read
    /// (`SKY_LEVEL`, in `clouds.wgsl` and `clouds_sky.wgsl`).
    pub const SKY_LEVEL: f32 = 2.0;
    /// The square root of the sine of the low sky's top (`HOUR_LOW`, in
    /// `clouds.wgsl`): `atmosphere::TINT_ELEVATIONS`' last.
    pub const HOUR_LOW: f32 = 0.5250118;
    /// How far in the detail can cut at the item's `detail` 1
    /// (`DETAIL_GAIN`); the eroded cloud at which the density is full is
    /// the item's `softness`.
    pub const DETAIL_GAIN: f32 = 1.5;
    /// The lit share (a point's light over the light it would get with no
    /// cloud round it) at which the painted ramp starts up from its shadow
    /// tone (`RAMP_LOW`); a share of 1 is the lit tone.
    pub const RAMP_LOW: f32 = 0.35;
    /// The profile's integral up a full deck column the whole layer deep
    /// (`height_gradient(h, 1, _, 1)` over `h` 0 to 1): a full column's
    /// optical depth is `density * thickness * FULL_COLUMN`
    /// ([`density_of`]).
    pub const FULL_COLUMN: f32 = 0.567;
    /// How far into a thin cloud the edge noise reaches, `(1 - c)^EDGE_REACH`
    /// (`EDGE_REACH`), and its offset in tiles from the detail's
    /// (`EDGE_OFFSET`).
    pub const EDGE_REACH: f32 = 0.5;
    pub const EDGE_OFFSET: [f32; 3] = [0.29, 0.53, 0.81];
    /// The cirrus: the weather map's frequency for its sheets over its own;
    /// how far its streaks bend and hook, in tiles; the bands that hold them;
    /// the depth of its veil and its strands; the most of the sky it hides;
    /// the sun it gives back whichever way it is seen (`clouds.wgsl`).
    pub const CIRRUS_BROAD: f32 = 0.25;
    pub const CIRRUS_BEND: f32 = 0.2;
    pub const CIRRUS_HOOK: f32 = 0.1;
    pub const CIRRUS_LOW: f32 = 0.24;
    pub const CIRRUS_HIGH: f32 = 0.7;
    pub const CIRRUS_VEIL: f32 = 0.2;
    pub const CIRRUS_STRANDS: f32 = 7.0;
    pub const CIRRUS_ALPHA: f32 = 0.85;
    pub const CIRRUS_SUN: f32 = 1.3;
    /// A sample's footprint's least share of its step (`FOOT_STEP`).
    pub const FOOT_STEP: f32 = 0.1;
    /// The light march's samples, each one's length over the last's, the
    /// least elevation sine its reach is measured at, the samples that take
    /// the detail itself and the first to read its own weather
    /// (`LIGHT_STEPS`, `LIGHT_GROWTH`, `LIGHT_LOW`, `FINE_LIGHT`,
    /// `OWN_WEATHER`).
    pub const LIGHT_STEPS: i32 = 4;
    pub const LIGHT_GROWTH: f32 = 2.4;
    pub const LIGHT_LOW: f32 = 0.35;
    pub const FINE_LIGHT: i32 = 1;
    pub const OWN_WEATHER: i32 = 3;
    /// The larger shape sample: its frequency over the shape's, its offset
    /// in tiles, the coverage scale's range, and how far its Worley
    /// octaves curl the shape's lookup, in tiles at `curl` 1 (`LARGE`,
    /// `LARGE_OFFSET`, `LARGE_LOW`, `LARGE_HIGH`, `SHAPE_CURL`).
    pub const LARGE: f32 = 0.23;
    pub const LARGE_OFFSET: [f32; 3] = [0.37, 0.71, 0.13];
    pub const LARGE_LOW: f32 = 0.75;
    pub const LARGE_HIGH: f32 = 1.2;
    pub const SHAPE_CURL: f32 = 0.1;
    /// The share of the march's reach past which the detail is its mean
    /// (`DETAIL_REACH`).
    pub const DETAIL_REACH: f32 = 0.8;
    /// The cloud above that shades the sky's light: how far up the way to
    /// the cloud's top it is read (`AMBIENT_PROBE`), how fast the light
    /// falls with the optical depth of that way and the share that is
    /// always left (`SKY_ATTEN`, `SKY_FLOOR`); the sky's share at a cloud's
    /// own base (`OWN_BASE`). The ground's bounce at the
    /// layer's base is the item's `bounce`.
    pub const AMBIENT_PROBE: f32 = 0.4;
    pub const SKY_ATTEN: f32 = 0.22;
    pub const SKY_FLOOR: f32 = 0.18;
    pub const OWN_BASE: f32 = 0.6;
    /// `SKY_ATTEN`, `SKY_FLOOR` and `OWN_BASE` in a layer of towers
    /// ([`towering`]), which have open sky beside them.
    pub const TOWER_ATTEN: f32 = 0.12;
    pub const TOWER_FLOOR: f32 = 0.35;
    pub const TOWER_BASE: f32 = 0.75;
    /// A closed deck's least cover, and how far the broad field gathers the
    /// towers (`DECK_THIN`, `GATHER`).
    pub const DECK_THIN: f32 = 0.64;
    pub const GATHER: f32 = 0.6;
    /// The most a cloud's own base stands over the layer's (`BASES`); the
    /// share of its height below which a tower is its slice there drawn
    /// down (`BASE_SHARE`); the most a base's broad lumps and its small ones
    /// lift it and the detail eats of it (`HANG`, `RAG`, `FRAY`); how far
    /// the shape leans a tower's thin rim (`LEAN`) and pushes the place the
    /// weather is looked up at, in its tiles, read at so much of its scale
    /// (`CELL_PUSH`, `CELL_FINE` in a layer of towers, `BANK_PUSH`,
    /// `BANK_FINE` in one of banks: [`towering`]); how much faster a layer
    /// of towers' shape goes by upwards than across (`UPRIGHT`); a closed
    /// deck's body
    /// under its noise (`DECK_BODY`).
    pub const BASES: f32 = 0.22;
    pub const BASE_SHARE: f32 = 0.14;
    pub const HANG: f32 = 0.11;
    pub const RAG: f32 = 0.05;
    pub const FRAY: f32 = 0.55;
    pub const LEAN: f32 = 0.5;
    pub const BANK_PUSH: f32 = 0.18;
    pub const BANK_FINE: f32 = 1.1;
    pub const CELL_PUSH: f32 = 0.28;
    pub const CELL_FINE: f32 = 2.0;
    pub const UPRIGHT: f32 = 2.4;
    pub const DECK_BODY: f32 = 0.65;
    /// The sky's own light about a cloud (`sky_light_at`, `ground_light_at`
    /// in `clouds.wgsl`): `LOCAL_SKY` of the light from above is the sky
    /// cube's at `LOCAL_LEVEL` (2 texels a face) along the ray lifted
    /// `LOCAL_UP` towards the zenith, the rest the upper hemisphere's mean;
    /// the light from below is the cube's at `GROUND_LEVEL` (4 texels a
    /// face) `GROUND_UP` above the horizon at the ray's heading, by the same
    /// share times how far the ray is from the zenith.
    pub const LOCAL_LEVEL: f32 = 4.0;
    pub const LOCAL_SKY: f32 = 0.5;
    pub const LOCAL_UP: f32 = 0.5;
    pub const GROUND_LEVEL: f32 = 3.0;
    pub const GROUND_UP: f32 = 0.2;
    /// The painted mask (`clouds.wgsl`'s constants of the same names): a
    /// painted value at or under `PAINT_CLEAR` of the typical cloud is
    /// clear sky; where the painting is thin the sheet's top at
    /// `paint_height` 1 is `PAINT_LOW_TOP` of its own; the fullest painted
    /// cover is `PAINT_MAX`; the painting's blurred twin is `PAINT_BLUR`
    /// levels down; the cover ramps over `PAINT_EDGE` of the painting's
    /// ranks at its clear and full ends and its plateau runs
    /// `PAINT_PLATEAU_LOW` to `PAINT_PLATEAU_HIGH` times the mean at
    /// `paint_spread` 1; the histogram's `PAINT_BINS` bins span 0 to
    /// `PAINT_BIN_TOP` times the typical cloud; the elevation's sine the
    /// density follows is at least `PAINT_MIN_SINE`.
    pub const PAINT_CLEAR: f32 = 0.01;
    pub const PAINT_LOW_TOP: f32 = 0.3;
    pub const PAINT_MAX: f32 = 0.985;
    pub const PAINT_BLUR: f32 = 2.0;
    pub const PAINT_EDGE: f32 = 0.1;
    pub const PAINT_PLATEAU_LOW: f32 = 0.6;
    pub const PAINT_PLATEAU_HIGH: f32 = 1.5;
    pub const PAINT_BINS: usize = 32;
    pub const PAINT_BIN_TOP: f32 = 3.0;
    pub const PAINT_MIN_SINE: f32 = 0.05;
    /// The painting's grain at the composite (`grained`): the value over
    /// its blurred twin, each offset by `PAINT_GRAIN_FLOOR`, held within
    /// `1 / PAINT_GRAIN_SPAN` to `PAINT_GRAIN_SPAN`.
    pub const PAINT_GRAIN_FLOOR: f32 = 0.02;
    pub const PAINT_GRAIN_SPAN: f32 = 4.0;
    /// The paint cube's numbers (`clouds_paint.wgsl`): the directions read
    /// over the sky above `PAINT_LOW` of elevation sine, the level the
    /// typical cloud is read at and the level the histogram is, and the
    /// value over which a direction holds painted cloud.
    pub const PAINT_DIRS: u32 = 4096;
    pub const PAINT_STATS_LEVEL: f32 = 2.0;
    pub const PAINT_HIST_LEVEL: f32 = 0.0;
    pub const PAINT_LOW: f32 = 0.2;
    pub const PAINT_CLOUDY: f32 = 0.02;

    /// The painted value at a point over the painting's `typical` cloud (1
    /// at a typical cloud, `paint_value`): the painting's light `m`
    /// (premultiplied luma) plus `detail` of its fine texture (`m` over its
    /// `blurred` value), times `gain`.
    pub fn paint_value(m: f32, blurred: f32, typical: f32, gain: f32, detail: f32) -> f32 {
        let v = m + detail * (m - blurred);
        (gain * v / typical.max(1e-3)).max(0.0)
    }

    /// The bin of a value `r` over the typical cloud (`bin_of` in
    /// `clouds_paint.wgsl`).
    pub fn paint_bin(r: f32) -> usize {
        ((r.max(0.0) * PAINT_BINS as f32 / PAINT_BIN_TOP) as usize).min(PAINT_BINS - 1)
    }

    /// The rank of a painted value `r` (over the typical cloud) in the
    /// painting whose cumulative histogram is `cdf` (`paint_rank`): the
    /// cumulative share, linear within a bin.
    pub fn paint_rank(r: f32, cdf: &[f32; PAINT_BINS]) -> f32 {
        let x = r.clamp(0.0, PAINT_BIN_TOP) * PAINT_BINS as f32 / PAINT_BIN_TOP;
        let b = (x as usize).min(PAINT_BINS - 1);
        let below = if b > 0 { cdf[b - 1] } else { 0.0 };
        mix(below, cdf[b], (x - b as f32).clamp(0.0, 1.0))
    }

    /// The painted cover at rank `rank` in its painting
    /// (`paint_opacity`): clear below the `clear` share (times `spread`),
    /// ramping over `PAINT_EDGE` of the ranks to the plateau, `mean` at the
    /// median, `PAINT_MAX` over the top `opaque` share (times `spread`). The
    /// plateau runs `PAINT_PLATEAU_LOW` to `PAINT_PLATEAU_HIGH` times the
    /// mean at `spread` 1 and is the mean alone at 0.
    pub fn paint_opacity(rank: f32, mean: f32, spread: f32, clear: f32, opaque: f32) -> f32 {
        let s = spread.clamp(0.0, 1.0);
        let m = mean.clamp(0.02, 0.95);
        let c = clear.clamp(0.0, 0.3) * s;
        let o = opaque.clamp(0.0, 0.3) * s;
        let lo = m * mix(1.0, PAINT_PLATEAU_LOW, s);
        let hi = (m * mix(1.0, PAINT_PLATEAU_HIGH, s)).min(PAINT_MAX);
        let top = mix(hi, PAINT_MAX, s);
        let f = rank.clamp(0.0, 1.0);
        if f <= c {
            return 0.0;
        }
        if f >= 1.0 - o {
            return top;
        }
        if f < c + PAINT_EDGE {
            return lo * smoothstep(c, c + PAINT_EDGE, f);
        }
        if f < 0.5 {
            return mix(lo, m, (f - c - PAINT_EDGE) / (0.5 - c - PAINT_EDGE).max(1e-4));
        }
        let knee = 1.0 - o - PAINT_EDGE;
        if f < knee {
            return mix(m, hi, (f - 0.5) / (knee - 0.5).max(1e-4));
        }
        mix(hi, top, smoothstep(knee, 1.0 - o, f))
    }

    /// A painted value's cover in the painting `cdf` for the item's dials
    /// (`paint_alpha`): none at or under `PAINT_CLEAR`.
    pub fn paint_alpha(r: f32, cdf: &[f32; PAINT_BINS], look: &SkyClouds) -> f32 {
        if r <= PAINT_CLEAR {
            return 0.0;
        }
        paint_opacity(paint_rank(r, cdf), look.paint_mean, look.paint_spread, look.paint_clear_share, look.paint_opaque_share)
    }

    /// The density's scale at elevation sine `up` from the map's origin
    /// for the item's `slant` (`paint_slant`).
    pub fn paint_slant(up: f32, slant: f32) -> f32 {
        mix(1.0, up.max(PAINT_MIN_SINE), slant.clamp(0.0, 1.0))
    }

    /// The share of its own top the sheet keeps under the painted mask, by
    /// the blurred painting's cover `alpha` (`paint_top`): at `height` 1,
    /// `PAINT_LOW_TOP` where the painting is thin and all of it where it is
    /// full (0.6 and over); at 0 all of it everywhere.
    pub fn paint_top(alpha: f32, height: f32) -> f32 {
        mix(1.0, mix(PAINT_LOW_TOP, 1.0, smoothstep(0.0, 0.6, alpha)), height)
    }

    /// A light that is `share` the sky cube's own about a cloud (`local`,
    /// a display colour, squared to light) and the rest the cube's `mean`
    /// light (`local_light`): the sky's light on a cloud from above
    /// (`sky_light_at`: the upper hemisphere's mean and the cube about the
    /// cloud, by `LOCAL_SKY`) and from below (`ground_light_at`: the
    /// horizon ring's mean and the horizon under the cloud).
    pub fn local_light(mean: [f32; 3], local: [f32; 3], share: f32) -> [f32; 3] {
        let k = share.clamp(0.0, 1.0);
        std::array::from_fn(|i| mix(mean[i], local[i] * local[i], k))
    }

    /// Direction `i` of `PAINT_DIRS` (`paint_dir`): even steps of z from 1
    /// down to `PAINT_LOW`, each turned the golden angle on.
    pub fn paint_dir(i: u32) -> [f32; 3] {
        let z = 1.0 - (1.0 - PAINT_LOW) * (i as f32 + 0.5) / PAINT_DIRS as f32;
        let r = (1.0 - z * z).max(0.0).sqrt();
        let a = i as f32 * 2.399_963_2;
        [r * a.cos(), r * a.sin(), z]
    }

    /// The paint cube's numbers from `paint`, the painted light along a
    /// world direction (`cs_paint_stats`): the mean painted value over the
    /// cloudy directions, their share, the peak, and 1 when any is cloudy.
    pub fn paint_stats(paint: impl Fn([f32; 3]) -> [f32; 3]) -> [f32; 4] {
        let (mut sum, mut n, mut peak) = (0.0, 0.0, 0.0f32);
        for i in 0..PAINT_DIRS {
            let m = luma(paint(paint_dir(i)));
            if m > PAINT_CLOUDY {
                sum += m;
                n += 1.0;
            }
            peak = peak.max(m);
        }
        [sum / f32::max(n, 1.0), n / PAINT_DIRS as f32, peak, if n > 0.0 { 1.0 } else { 0.0 }]
    }

    /// The painting's cumulative histogram (`cs_paint_stats`'s `cdf`): the
    /// share of the cloudy directions whose value in `full` (the painting
    /// at `PAINT_HIST_LEVEL`) over the typical cloud of `stats` (the
    /// painting at `PAINT_STATS_LEVEL`, [`paint_stats`]) is under each
    /// bin's top; with no cloud an even ramp.
    pub fn paint_cdf(stats: impl Fn([f32; 3]) -> [f32; 3], full: impl Fn([f32; 3]) -> [f32; 3]) -> [f32; PAINT_BINS] {
        let typical = paint_stats(stats)[0].max(1e-3);
        let mut bins = [0u32; PAINT_BINS];
        for i in 0..PAINT_DIRS {
            let m = luma(full(paint_dir(i)));
            if m > PAINT_CLOUDY {
                bins[paint_bin(m / typical)] += 1;
            }
        }
        let total: u32 = bins.iter().sum();
        let mut run = 0;
        std::array::from_fn(|b| {
            run += bins[b];
            if total > 0 { run as f32 / total as f32 } else { (b + 1) as f32 / PAINT_BINS as f32 }
        })
    }

    pub fn henyey_greenstein(c: f32, g: f32) -> f32 {
        let g2 = g * g;
        (1.0 - g2) / (4.0 * PI * (1.0 + g2 - 2.0 * g * c).max(1e-6).powf(1.5))
    }

    /// The two-lobe phase over the isotropic one (1 for isotropic light),
    /// its eccentricity scaled by `k` (1: single scattering): a narrow
    /// forward lobe (the silver lining and the glow round the sun) of
    /// weight `forward` (the item's `silver`) and a broad back one.
    pub fn phase_k(c: f32, k: f32, forward: f32) -> f32 {
        4.0 * PI * mix(henyey_greenstein(c, G_BACK * k), henyey_greenstein(c, G_FORWARD * k), forward)
    }

    /// The sun's light a point scatters to the eye, over the sun's, under
    /// optical depth `d` towards the sun, at cosine `cos_sun` between the
    /// view and the sun: `MS_OCTAVES` octaves of Beer's law and the phase,
    /// each going further, dimmer (by `multi`, the item's) and more evenly
    /// spread, the last falling as spread light does (`DEEP_SHARE`,
    /// `DEEP_LOSS`); `forward` is the forward lobe's weight and `single` scales
    /// the first octave alone (the powder, [`powder_dim`]); `tower` is how
    /// much of a tower the layer is ([`towering`]).
    pub fn sun_scatter(d: f32, cos_sun: f32, multi: f32, forward: f32, single: f32, tower: f32) -> f32 {
        let loss = mix(DEEP_LOSS, TOWER_LOSS, tower);
        let (mut sum, mut a, mut b, mut k) = (0.0, 1.0, 1.0, 1.0);
        for i in 0..MS_OCTAVES {
            let through = if i == MS_OCTAVES - 1 { DEEP_SHARE / (1.0 + loss * d) } else { beer(a * d) };
            sum += b * through * phase_k(cos_sun, k, forward) * if i == 0 { single } else { 1.0 };
            a *= MS_ATTEN;
            b *= multi;
            k *= MS_ECC;
        }
        sum
    }

    /// The sun's light through a cloud from behind, over the sun's, under
    /// optical depth `d` towards it: a drop throws most of its light on near the
    /// way it came, and the deeper the cloud the wider. `forward` is the item's
    /// `silver`.
    pub fn sun_through(d: f32, cos_sun: f32, forward: f32) -> f32 {
        let g = mix(G_THROUGH, G_SPREAD, d / (d + SPREAD_DEPTH));
        forward * THROUGH / (1.0 + THROUGH_LOSS * d) * 4.0 * PI * henyey_greenstein(cos_sun, g)
    }

    /// How far the light march goes through a layer `thickness` deep under
    /// a sun of elevation sine `up`.
    pub fn light_reach(thickness: f32, up: f32) -> f32 {
        thickness / up.abs().clamp(LIGHT_LOW, 1.0)
    }

    /// The light march's samples over `reach`: each one's middle and
    /// length, world units.
    pub fn light_samples(reach: f32) -> [(f32, f32); LIGHT_STEPS as usize] {
        let mut len = reach * (LIGHT_GROWTH - 1.0) / (LIGHT_GROWTH.powi(LIGHT_STEPS) - 1.0);
        let mut at = 0.0;
        std::array::from_fn(|_| {
            let sample = (at + 0.5 * len, len);
            at += len;
            len *= LIGHT_GROWTH;
            sample
        })
    }

    /// The powder term on the single scattering at a point of cloud `c`
    /// under optical depth `d` towards the sun: the cracks between billows
    /// darker, by `amount` (the item's `powder`) wherever the view is more
    /// than about 45 degrees from the sun (cosine 0.7), fading out towards
    /// it. The multiply scattered light is left, so a sunward edge glows.
    pub fn powder_dim(c: f32, d: f32, cos_sun: f32, amount: f32) -> f32 {
        mix(1.0, powder(c + d), amount * (1.0 - smoothstep(0.7, 1.0, cos_sun)))
    }

    /// The share of the item's `ambient` at a point: `bottom` at the layer's
    /// base rising to 1 at its top (`hl`), times `OWN_BASE` at a cloud's
    /// own base rising to 1 at its top (`hn`); `TOWER_BASE` in towers.
    pub fn ambient_share(hl: f32, hn: f32, bottom: f32, tower: f32) -> f32 {
        mix(bottom, 1.0, hl.clamp(0.0, 1.0)) * mix(mix(OWN_BASE, TOWER_BASE, tower), 1.0, hn.clamp(0.0, 1.0))
    }

    /// The ground's and the lower sky's bounce at layer height `hl` over
    /// the sky cube's horizon ring: `amount` (the item's `bounce`) at the
    /// base, none at the top.
    pub fn bounce(hl: f32, amount: f32) -> f32 {
        amount * (1.0 - hl.clamp(0.0, 1.0))
    }

    /// The share of the sky's light left under optical depth `d` of cloud:
    /// `e^(-SKY_ATTEN d)`, falling to `SKY_FLOOR`, or the towers' two.
    pub fn sky_occlusion(d: f32, tower: f32) -> f32 {
        mix(mix(SKY_FLOOR, TOWER_FLOOR, tower), 1.0, (-mix(SKY_ATTEN, TOWER_ATTEN, tower) * d).exp())
    }

    /// How much of a sunset the hour is, 0 to 1, from what it makes of the
    /// low sky towards the sun (`Now::toward`): how far it warms it.
    pub fn sunset(toward: [f32; 3]) -> f32 {
        smoothstep(0.15, 0.5, (toward[0] - toward[2]) / toward[0].max(1e-4))
    }

    /// Light to the stored colour: `1 - e^(-EXPOSURE x)`.
    pub fn tone(x: f32) -> f32 {
        1.0 - (-EXPOSURE * x.max(0.0)).exp()
    }

    /// The haze's share of a cloud `dist` away for a march reaching `reach`:
    /// the share of its colour taken to the painted sky along the ray. By the
    /// square of the distance: a cloud overhead stays white.
    pub fn haze(dist: f32, reach: f32) -> f32 {
        let x = dist / (HAZE_REACH * reach).max(1.0);
        HAZE * (1.0 - (-2.0 * x * x).exp())
    }

    /// The share of the coverage kept `dist` world units across the ground
    /// from the eye for a march reaching `reach`: all of it to
    /// `COVER_FADE_START` of the reach, none from `COVER_FADE_END`.
    pub fn distance_cover(dist: f32, reach: f32) -> f32 {
        1.0 - smoothstep(COVER_FADE_START * reach, COVER_FADE_END * reach, dist)
    }

    /// A luma `l` held under `cap` (`capped_luma`): itself to `TONE_KNEE`
    /// of the cap, then rolling off towards the cap.
    pub fn capped_luma(l: f32, cap: f32) -> f32 {
        let k = TONE_KNEE * cap;
        if l <= k {
            return l;
        }
        let room = (cap - k).max(1e-5);
        k + room * (1.0 - (-(l - k) / room).exp())
    }

    /// The cap on a cloud's luma (`tone_cap`) seen against painted sky of
    /// luma `behind`, under a sky cube whose peak luma is `peak`:
    /// `TONE_CAP` times the sky behind, at least `TONE_FLOOR` of the peak.
    pub fn tone_cap(behind: f32, peak: f32) -> f32 {
        (TONE_CAP * behind).max(TONE_FLOOR * peak)
    }

    /// The cap `behind` ([`tone_cap`]) at cosine `cos_sun` to a lamp of luma
    /// `sun`: by the lamp a cloud may be as bright as the light that comes
    /// through it, however dark the sky.
    pub fn lit_cap(behind: f32, sun: f32, cos_sun: f32) -> f32 {
        let lit = tone(THROUGH_CAP * sun).min(THROUGH_MOST);
        mix(behind, behind.max(lit), cos_sun.max(0.0).powf(THROUGH_FOCUS))
    }

    /// The gain on a sky's light of linear luma `l` (`seen_as_sky`): `gain`, and
    /// at least what stores as bright as that sky.
    pub fn seen_as_sky(l: f32, gain: f32) -> f32 {
        gain.max(-(1.0 - l.sqrt().min(0.9)).ln() / EXPOSURE / l.max(1e-5))
    }

    /// The stored luma of a cloud in the open (`white_of`): the sun's light
    /// `sun` through no cloud, spread evenly over its octaves, and the
    /// sky's `open_sky`.
    pub fn white_of(sun: f32, open_sky: f32, multi: f32) -> f32 {
        let last = MS_OCTAVES as i32 - 1;
        let octaves: f32 = (0..=last).map(|i| multi.powi(i) * if i == last { DEEP_SHARE } else { 1.0 }).sum();
        tone(sun * octaves + open_sky)
    }

    /// The stored luma `l` under `cap` where a cloud in the open stores
    /// `white` (`tone_capped`): the whole cloud scaled down where `white`
    /// passes the cap, then the brighter rims rolled off ([`capped_luma`]).
    pub fn toned_luma(l: f32, cap: f32, white: f32) -> f32 {
        capped_luma(l * (cap / white.max(1e-5)).min(1.0), cap)
    }

    /// The sky cube's numbers (`SkyStats` in `clouds.wgsl`, written by
    /// `clouds_sky.wgsl`): light is linear (the display value squared),
    /// lumas are display values.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct SkyStats {
        /// The upper hemisphere's light, cosine-weighted.
        pub ambient: [f32; 3],
        /// The peak luma of the sky above `LOBE_FLOOR`.
        pub peak: f32,
        /// The horizon ring's mean light (`|z|` under `RING`).
        pub bounce: [f32; 3],
        /// Whether the peak reaches `MIN_PEAK`: the cube holds a sky.
        pub valid: bool,
        /// Towards the brightest lobe, at least `SUN_LOW` high.
        pub sun: [f32; 3],
        /// The lobe's mean light at luma 1.
        pub sun_hue: [f32; 3],
        /// The mean luma over the sphere.
        pub mean: f32,
    }

    impl SkyStats {
        /// The numbers from the buffer's sixteen floats (`SkyStats` in
        /// `clouds.wgsl`: ambient and peak, bounce and the held flag, the
        /// lobe and its luma, the hue and the mean luma).
        pub fn from_floats(f: [f32; 16]) -> Self {
            Self {
                ambient: [f[0], f[1], f[2]],
                peak: f[3],
                bounce: [f[4], f[5], f[6]],
                valid: f[7] > 0.5,
                sun: [f[8], f[9], f[10]],
                sun_hue: [f[12], f[13], f[14]],
                mean: f[15],
            }
        }

        /// The lobe's heading, degrees from world +x towards +y (0 to 360,
        /// the items' `sun_azimuth_deg`), and its elevation, degrees.
        pub fn lobe_degrees(&self) -> (f32, f32) {
            super::degrees_of(self.sun)
        }
    }

    /// `clouds_sky.wgsl`'s constants: the directions read, the horizon
    /// ring's half-height, the lobe's share of the peak, the lowest
    /// direction that counts for the peak and the lobe, the sun's lowest
    /// height, and the peak a drawn sky reaches.
    pub const SKY_DIRS: u32 = 512;
    pub const RING: f32 = 0.15;
    pub const LOBE: f32 = 0.9;
    pub const LOBE_FLOOR: f32 = -0.05;
    pub const SUN_LOW: f32 = 0.02;
    pub const MIN_PEAK: f32 = 0.02;

    /// Direction `i` of `SKY_DIRS` (`sky_dir`): a Fibonacci sphere.
    pub fn sky_dir(i: u32) -> [f32; 3] {
        let z = 1.0 - (2.0 * i as f32 + 1.0) / SKY_DIRS as f32;
        let r = (1.0 - z * z).max(0.0).sqrt();
        let a = i as f32 * 2.399_963_2;
        [r * a.cos(), r * a.sin(), z]
    }

    fn luma(c: [f32; 3]) -> f32 {
        0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
    }

    /// The twin of `cs_sky_stats`: the numbers of a sky whose display
    /// colour along world direction `d` is `sky(d)` (the GPU reads the
    /// cube's blurred level there).
    pub fn sky_stats(sky: impl Fn([f32; 3]) -> [f32; 3]) -> SkyStats {
        let (mut up, mut up_w, mut ring, mut ring_n, mut peak, mut mean) = ([0.0f32; 3], 0.0f32, [0.0f32; 3], 0.0f32, 0.0f32, 0.0f32);
        let samples: Vec<([f32; 3], [f32; 3], f32)> = (0..SKY_DIRS)
            .map(|i| {
                let d = sky_dir(i);
                let c = sky(d);
                (d, c, luma(c))
            })
            .collect();
        for &(d, c, l) in &samples {
            mean += l;
            if d[2] > 0.0 {
                (0..3).for_each(|k| up[k] += c[k] * c[k] * d[2]);
                up_w += d[2];
            }
            if d[2].abs() < RING {
                (0..3).for_each(|k| ring[k] += c[k] * c[k]);
                ring_n += 1.0;
            }
            if d[2] > LOBE_FLOOR {
                peak = peak.max(l);
            }
        }
        let (mut lobe, mut hue, mut lobe_w) = ([0.0f32; 3], [0.0f32; 3], 0.0f32);
        for &(d, c, l) in &samples {
            if d[2] > LOBE_FLOOR && l >= LOBE * peak {
                (0..3).for_each(|k| {
                    lobe[k] += d[k] * l;
                    hue[k] += c[k] * c[k] * l;
                });
                lobe_w += l;
            }
        }
        let length = |v: [f32; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let mut sun = if length(lobe) > 1e-5 { lobe.map(|v| v / length(lobe)) } else { [0.0, 0.0, 1.0] };
        if sun[2] < SUN_LOW {
            let flat = (sun[0] * sun[0] + sun[1] * sun[1]).sqrt().max(1e-5);
            let k = (1.0 - SUN_LOW * SUN_LOW).sqrt() / flat;
            sun = [sun[0] * k, sun[1] * k, SUN_LOW];
        }
        let hue = hue.map(|v| v / lobe_w.max(1e-5));
        let hl = luma(hue).max(1e-5);
        SkyStats {
            ambient: up.map(|v| v / up_w.max(1e-5)),
            peak,
            bounce: ring.map(|v| v / ring_n.max(1.0)),
            valid: peak >= MIN_PEAK,
            sun,
            sun_hue: hue.map(|v| v / hl),
            mean: mean / SKY_DIRS as f32,
        }
    }

    /// A cloud's top as a share of the layer, from its type `kind` (0
    /// stratus, 0.5 cumulus, 1 cumulonimbus) and the weather's `height`.
    pub fn cloud_top(kind: f32, height: f32) -> f32 {
        (mix(0.5, 1.0, kind) * mix(0.4, 0.95, height)).clamp(0.1, 1.0)
    }

    /// A deck's top as a share of the layer, by the square of the
    /// weather's `height`: mostly low, a few parts the whole layer deep.
    pub fn deck_top(height: f32) -> f32 {
        mix(0.2, 1.0, height * height)
    }

    /// The type at a point: the layer's `cloud_type` varied by the weather's.
    pub fn cloud_kind(layer: f32, weather: f32) -> f32 {
        (layer + (weather - 0.5) * 0.5).clamp(0.0, 1.0)
    }

    /// The profile at layer height `h` under a cloud topping out at `top`,
    /// by `style` and `flat` (1 in a deck): a flat base for cumulus (0), a
    /// base fading in over the lower 40% of the cloud for wispy (1) and 30%
    /// for a deck, then a dome narrowing to nothing at the top (`1 - hn²`),
    /// or for a deck a sheet full further up (`1 - hn^2.5`).
    pub fn height_gradient(h: f32, top: f32, style: f32, flat: f32) -> f32 {
        let hn = h / top.max(1e-3);
        let base = mix(mix(0.03, 0.4 * top, style * style), 0.3 * top, flat);
        smoothstep(0.0, base, h) * (1.0 - hn.powf(mix(2.0, 2.5, flat))).clamp(0.0, 1.0)
    }

    /// The shape's Perlin-Worley remapped by its Worley octaves (weighted
    /// 0.45, 0.35, 0.2), stretched to 0..1 from 0.4..1 for towers and
    /// from 0.5..0.95 for a deck (`flat` 1).
    pub fn base_shape(s: [f32; 4], flat: f32) -> f32 {
        let low = s[1] * 0.45 + s[2] * 0.35 + s[3] * 0.2;
        let raw = remap(s[0], low - 1.0, 1.0, 0.0, 1.0).clamp(0.0, 1.0);
        remap(raw, mix(0.4, 0.5, flat), mix(1.0, 0.95, flat), 0.0, 1.0).clamp(0.0, 1.0)
    }

    /// The coverage's scale from the larger shape sample `big`:
    /// `LARGE_LOW` to `LARGE_HIGH` by its Perlin-Worley.
    pub fn large_scale(big: [f32; 4]) -> f32 {
        mix(LARGE_LOW, LARGE_HIGH, smoothstep(0.5, 0.9, big[0]))
    }

    /// The cloud from a shape texel `s` under coverage `cover`, in a cloud
    /// topping out at `top`, at layer height `h`: up to 1 at its cores
    /// whatever the coverage (a solid mass), 0 with no coverage.
    pub fn shape_cloud(s: [f32; 4], cover: f32, top: f32, h: f32, style: f32, flat: f32) -> f32 {
        let kept = cover * height_gradient(h, top, style, flat);
        remap(base_shape(s, flat), 1.0 - kept, 1.0, 0.0, 1.0).clamp(0.0, 1.0) * smoothstep(0.0, 0.3, kept)
    }

    /// The mean of a noise's octaves over its whole range (`stretched`).
    pub fn stretched(x: f32) -> f32 {
        smoothstep(0.3, 0.7, x)
    }

    /// A cloud `c` eroded by a detail texel `d` at height `hn` in its own
    /// cloud, most at its edges (by `(1 - c)^0.5`, never under 0.45; a core
    /// of 1 keeps its shape): by the billows for cumulus (`style` 0), by
    /// the fibres for wispy (1).
    pub fn erode(c: f32, d: [f32; 4], hn: f32, strength: f32, style: f32) -> f32 {
        let billow = stretched(d[0] * 0.42 + d[1] * 0.34 + d[2] * 0.24);
        let fibre = stretched(d[3] * 0.5 + d[1] * 0.3 + d[2] * 0.2);
        let m = mix(mix(billow, 1.0 - billow, (hn * 4.0).clamp(0.0, 1.0)), fibre, style);
        let reach = mix(0.45, 1.0, (1.0 - c).max(0.0).powf(0.5));
        remap(c, DETAIL_GAIN * m * strength * reach, 1.0, 0.0, 1.0).clamp(0.0, 1.0)
    }

    /// The edge erosion (`edge_erode`): the edge noise's texel `e` (its
    /// billows turned inside out into wisps, and its fibres) eats
    /// `strength` of a cloud `c` by how thin it is (`(1 - c)^EDGE_REACH`),
    /// more at the base of its own cloud (`hn` 0) than at its top.
    pub fn edge_erode(c: f32, e: [f32; 4], hn: f32, strength: f32) -> f32 {
        let wisps = 1.0 - stretched(e[0] * 0.42 + e[1] * 0.34 + e[2] * 0.24);
        let fibres = stretched(e[3] * 0.5 + e[1] * 0.3 + e[2] * 0.2);
        let strands = mix(wisps, fibres, 0.4);
        let thin = (1.0 - c).max(0.0).powf(EDGE_REACH);
        let amount = strength * strands * thin * mix(1.0, 0.6, hn.clamp(0.0, 1.0));
        remap(c, amount, 1.0, 0.0, 1.0).clamp(0.0, 1.0)
    }

    /// The density's share by the coverage `kept` (the weather's coverage
    /// times the profile) for the item's `thin` (`thinned`): thinner where
    /// little is kept, so thin cloud is see-through.
    pub fn thinned(kept: f32, thin: f32) -> f32 {
        mix(1.0, smoothstep(0.0, 0.9, kept), thin)
    }

    /// The density over an eroded cloud `c`: full from the item's
    /// `softness` in (`smoothstep(0, softness, c)`). Low (0.3) is a body
    /// solid to its eroded edge whose strands stand out crisp; high (0.8 to 1)
    /// a soft shell whose optical depth rises over the whole cloud, the
    /// blurred rim of a painted veil. A soft layer's rim is thinner again
    /// (`RIM_DEEP`), so it ends in a haze with no line; a crisp one's is not.
    pub fn soften(c: f32, softness: f32) -> f32 {
        let s = softness.max(1e-3);
        smoothstep(0.0, s, c) * mix(1.0, smoothstep(0.0, RIM_DEEP, c), smoothstep(RIM_CRISP, RIM_SOFT, s))
    }

    /// The extinction per world unit the march runs `look` at: the item's
    /// `density`, or, with an `opacity` set, the density at which a full
    /// deck column the layer deep hides that share of the sky
    /// (`τ = -ln(1 - opacity)` over `thickness * FULL_COLUMN`).
    pub fn density_of(look: &SkyClouds) -> f32 {
        if look.opacity > 0.0 {
            -(1.0 - look.opacity.min(0.95)).ln() / (look.thickness * FULL_COLUMN).max(1e-3)
        } else {
            look.density
        }
    }

    /// A display colour's luma.
    pub fn luma3(c: [f32; 3]) -> f32 {
        luma(c)
    }

    /// Where along the painted ramp (0 shadow, 0.5 middle, 1 lit) a cloud
    /// whose light is `lit` of what it would get with no cloud round it
    /// sits (`ramp_at`).
    pub fn ramp_at(lit: f32) -> f32 {
        smoothstep(RAMP_LOW, 1.0, lit)
    }

    /// The painted ramp at `u` (`ramp`): the shadow tone at 0, the middle
    /// at 0.5, the lit at 1, linear between, as a gradient map.
    pub fn ramp(u: f32, shadow: [f32; 3], mid: [f32; 3], lit: [f32; 3]) -> [f32; 3] {
        let u = u.clamp(0.0, 1.0);
        if u < 0.5 {
            std::array::from_fn(|k| mix(shadow[k], mid[k], 2.0 * u))
        } else {
            std::array::from_fn(|k| mix(mid[k], lit[k], 2.0 * u - 1.0))
        }
    }

    /// `c` with its luma pulled towards `mid` by `contrast` (`squeeze`):
    /// `L' = mid + contrast (L - mid)`, the hue kept; 1 leaves it.
    pub fn squeeze(c: [f32; 3], mid: f32, contrast: f32) -> [f32; 3] {
        let l = luma(c);
        if l <= 1e-5 {
            return c;
        }
        let to = (mid + contrast * (l - mid)).max(0.0);
        c.map(|v| v * to / l)
    }

    /// A hue at luma 1 (`hue_of`), white for black.
    pub fn hue_of(c: [f32; 3]) -> [f32; 3] {
        let l = luma(c);
        if l <= 1e-4 { [1.0; 3] } else { c.map(|v| v / l) }
    }

    /// A tone tinted by the sky's `hue` (luma 1) by `amount` (`tinted`),
    /// held to display colours.
    pub fn tinted(tone: [f32; 3], hue: [f32; 3], amount: f32) -> [f32; 3] {
        std::array::from_fn(|k| (tone[k] * mix(1.0, hue[k], amount)).clamp(0.0, 1.0))
    }

    /// How far a view at cosine `cos_sun` to the sun faces it, 0 (away) to
    /// 1 (into it): the weight of the warm sun side on the lit tone, and
    /// its rest of the cool far side on the shadow tone (`sun_side`).
    pub fn sun_side(cos_sun: f32) -> f32 {
        0.5 + 0.5 * cos_sun.clamp(-1.0, 1.0)
    }

    /// The wind's unit direction; +x with no wind.
    pub fn wind_dir(wind: [f32; 2]) -> [f32; 2] {
        let l = (wind[0] * wind[0] + wind[1] * wind[1]).sqrt();
        if l > 1e-6 { [wind[0] / l, wind[1] / l] } else { [1.0, 0.0] }
    }

    /// World `xy` in the frame of the wind's unit direction `a` (along,
    /// across), squeezed along it by `by`.
    pub fn along_wind(xy: [f32; 2], a: [f32; 2], by: f32) -> [f32; 2] {
        [(xy[0] * a[0] + xy[1] * a[1]) / by, a[0] * xy[1] - a[1] * xy[0]]
    }

    /// The coverage of one weather field from the layer's: 0 (clear sky)
    /// below a threshold the layer's sets, rising over `ramp`; the low end,
    /// which leaves only specks of the shape, is clear.
    pub fn coverage(layer: f32, weather: f32, ramp: f32) -> f32 {
        let lo = 1.0 - layer * 1.15;
        (smoothstep(lo, lo + ramp, weather) - 0.2).max(0.0) / 0.8
    }

    /// The decks' coverage from the layer's and the weather's broad field
    /// (spread about 0.5): full over about the layer's share, ramping in
    /// over 0.2 of the field at a sheet's rim.
    pub fn sheet_coverage(layer: f32, weather: f32) -> f32 {
        let mid = 0.5 + (0.5 - layer) * 0.5;
        smoothstep(mid - 0.1, mid + 0.1, weather)
    }

    /// The towers' field of a weather texel: its cells, gathered by the
    /// broad field (`gathered`).
    pub fn gathered(w: [f32; 4]) -> f32 {
        w[0] + GATHER * (w[3] - 0.5) + 0.06
    }

    /// How much of a closed, unpainted deck a layer is (`closed_deck`), `k`
    /// the painted mask's weight: an overcast, with a body under its noise
    /// and no towers. 0 for a veil with gaps and for a painted sky.
    pub fn closed_deck(layer: f32, deck: f32, k: f32) -> f32 {
        deck * smoothstep(0.75, 1.0, layer) * (1.0 - k)
    }

    /// The weather at a point for a layer of `coverage`, `deck` and cloud
    /// type `kind`, from the weather texel `w`: the coverage, the cloud's
    /// top and how much of a deck it is (`flat`). Towers come from the
    /// weather's cells (r), decks from its broad field (a), at full
    /// strength from `deck` 0.5; where a deck covers the point it is a
    /// deck, and towers stand in its gaps. `mask` is the sky's painted
    /// cloud layer there, its cover and its weight (`paint_shape` where the
    /// paint cube holds a painting): by that weight the painted cover
    /// stands in for the broad field and the towers go, so the painting
    /// places the cloud and the shape noise is its pattern
    /// (`masked_weather`).
    pub fn masked_weather(layer: f32, deck: f32, kind: f32, w: [f32; 4], mask: [f32; 2]) -> [f32; 3] {
        let k = mask[1].clamp(0.0, 1.0);
        let shut = closed_deck(layer, deck, k);
        let towers = coverage(layer * (1.0 - 0.5 * deck), gathered(w), 0.34) * (1.0 - k) * (1.0 - shut);
        let field = sheet_coverage(layer, w[3]).max(DECK_THIN * shut);
        let sheet = mix(field, mask[0], k);
        let cover = towers.max(mix(field * (2.0 * deck).min(1.0), mask[0], k));
        let flat = deck * (1.0 - smoothstep(-0.2, 0.2, towers - sheet));
        let top = mix(cloud_top(cloud_kind(kind, w[1]), w[2]), mix(deck_top(w[2]), 0.55 + 0.45 * w[2], shut), flat);
        [cover, top, flat]
    }

    /// The procedural weather alone: [`masked_weather`] with no painted
    /// mask.
    pub fn weather_cloud(layer: f32, deck: f32, kind: f32, w: [f32; 4]) -> [f32; 3] {
        masked_weather(layer, deck, kind, w, [0.0, 0.0])
    }

    /// The layer's numbers `cloud` reads: `coverage`, `cloud_type`,
    /// `detail`, `style`, `deck`, `thin` and `softness`.
    pub fn layer_of(look: &SkyClouds) -> [f32; 7] {
        [look.coverage, look.cloud_type, look.detail, look.style, look.deck, look.thin, look.softness]
    }

    /// The share of its top a cloud keeps under coverage `cover`
    /// (`rim_top`): little cover is a low cloud, not a thin tall one.
    pub fn rim_top(cover: f32, flat: f32) -> f32 {
        mix(mix(0.3, 1.0, smoothstep(0.3, 1.0, cover)), 1.0, flat)
    }

    /// How far a cloud's own base stands over the layer's, by the weather's
    /// type (`base_of`).
    pub fn base_of(kind: f32, flat: f32) -> f32 {
        BASES * smoothstep(0.35, 0.65, kind) * (1.0 - flat)
    }

    /// How much the layer is one of towers, 0 to 1 (`towering`): deep for
    /// its shape's size, of a heaped type and not drawn out along the wind.
    /// Such a cloud is less than one lump of the shape high, and its lumps
    /// are upright columns unless the shape goes by faster upwards
    /// ([`upright`]). 0 is a layer of low, long or flat banks, broad and soft.
    pub fn towering(look: &SkyClouds) -> f32 {
        let deep = smoothstep(0.35, 0.45, look.thickness / look.shape_size);
        let heaped = smoothstep(0.5, 0.55, look.cloud_type);
        deep * heaped * (1.0 - smoothstep(1.25, 1.75, look.stretch))
    }

    /// How much faster the layer's shape goes by upwards than across.
    pub fn upright(look: &SkyClouds) -> f32 {
        mix(1.0, UPRIGHT, towering(look))
    }

    /// The height in its own cloud a tower's shape is read at (`footed`):
    /// about [`BASE_SHARE`] below it, so the base is cut wide.
    pub fn footed(hn: f32) -> f32 {
        let d = hn - BASE_SHARE;
        0.5 * (hn + BASE_SHARE + (d * d + 0.003).sqrt())
    }

    /// How far up its lumps a base is at a larger sample (`hang`).
    pub fn hang(big: [f32; 4]) -> f32 {
        smoothstep(0.35, 0.65, big[1] * 0.3 + big[2] * 0.4 + big[3] * 0.3)
    }

    /// A height of the layer in its own cloud.
    #[derive(Clone, Copy, Debug)]
    pub struct Point {
        pub cover: f32,
        pub flat: f32,
        /// The cloud's top over its own base, and the point's height over
        /// it, shares of the layer; `h / top`.
        pub top: f32,
        pub h: f32,
        pub hn: f32,
        /// How far the lumps of the base count, 0 in a veil with gaps.
        pub hangs: f32,
        /// How much of a closed deck the layer is.
        pub closed: f32,
    }

    impl Point {
        /// The layer height the shape is read at, its towers' shape going by
        /// `upright` times as fast ([`upright`]): past the layer's own top in
        /// a tall one, since the shape tiles.
        pub fn read_at(&self, upright: f32) -> f32 {
            self.top * mix(footed(self.hn) * upright, self.hn, self.flat)
        }
    }

    /// Where layer height `h` (0 base, 1 top) is in the cloud of the weather
    /// texel `w` under the larger sample `big`; none outside it.
    pub fn point_of(w: [f32; 4], big: [f32; 4], layer: [f32; 7], h: f32) -> Option<Point> {
        let [layer_coverage, cloud_type, _, _, deck, ..] = layer;
        if h <= 0.0 || h >= 1.0 {
            return None;
        }
        let [cover, top, flat] = weather_cloud(layer_coverage, deck, cloud_type, w);
        let closed = closed_deck(layer_coverage, deck, 0.0);
        let base = base_of(w[1], flat);
        let top = (top * rim_top(cover, flat)).min(1.0 - base);
        let hangs = 1.0 - flat * (1.0 - closed);
        let lift = HANG * hangs * hang(big) * top;
        let (h, top) = (h - base - lift, top - lift);
        (cover > 0.0 && h > 0.0 && h < top).then(|| Point { cover, flat, top, h, hn: h / top, hangs, closed })
    }

    /// The twin of `cloud_in`: the cloud at layer height `h` (0 base, 1 top;
    /// outside that, none) from the weather texel `w`, the shape texel `s`
    /// (looked up where the larger sample's curl and [`Point::read_at`] put
    /// it), the larger sample `big` and, for a fine sample, the detail texel
    /// `d`, under the layer's numbers ([`layer_of`]); with the height in its
    /// own cloud. The edge noise (`edge_erode`, the view's samples only) is
    /// left out: it only eats cloud.
    pub fn cloud(w: [f32; 4], s: [f32; 4], big: [f32; 4], d: Option<[f32; 4]>, layer: [f32; 7], h: f32) -> (f32, f32) {
        let [_, _, detail, style, _, thin, softness] = layer;
        let Some(p) = point_of(w, big, layer, h) else { return (0.0, 0.0) };
        let Point { cover, flat, top, hn, hangs, closed, .. } = p;
        let rag = stretched(s[2] * 0.55 + s[3] * 0.45);
        let hb = (p.h - RAG * hangs * rag * top * (1.0 - hn)).max(0.0);
        let holes = 0.45 * stretched(s[1] * 0.6 + s[2] * 0.4) * (1.0 - cover);
        let shut = closed * flat * smoothstep(0.1, 0.7, cover - holes);
        let lean = 1.0 - LEAN * stretched(s[1] * 0.5 + s[2] * 0.5) * (1.0 - cover) * (1.0 - flat);
        let scaled = cover * lean * mix(large_scale(big), 1.0, shut);
        let profile = height_gradient(hb, top, style, flat);
        let veil = mix(1.0, smoothstep(0.0, 0.9, cover) * mix(0.35, 1.0, shut), flat * closed);
        let share = veil * thinned(scaled * profile, thin);
        let mut c = shape_cloud(s, scaled, top, hb, style, flat).max(shut * DECK_BODY * (0.8 + 0.4 * s[1]) * profile);
        if let Some(d) = d
            && c > 0.0
        {
            let fray = stretched(d[0] * 0.4 + d[1] * 0.35 + d[2] * 0.25);
            let low = 1.0 - smoothstep(0.05, 0.3, hn);
            c = remap(c, FRAY * hangs * fray * low * (1.0 - 0.7 * flat), 1.0, 0.0, 1.0).clamp(0.0, 1.0);
            c = erode(c, d, hn, detail * (1.0 - 0.6 * shut), style);
        }
        (soften(c, softness) * share, hn)
    }

    /// The column at world `xy` (wind at rest), from `heights` samples
    /// between the layer's base and top, with `look`'s sizes and the
    /// textures' texels at a tile position (0..1 a side): `weather`, `shape`
    /// (also the larger sample's) and `detail`, the detail at full
    /// strength. The densest cloud in it (0: clear sky over that point) and
    /// its optical depth at the march's density ([`density_of`]).
    pub fn column(
        look: &SkyClouds,
        xy: [f32; 2],
        heights: u32,
        weather: impl Fn([f32; 2]) -> [f32; 4],
        shape: impl Fn([f32; 3]) -> [f32; 4],
        detail: impl Fn([f32; 3]) -> [f32; 4],
    ) -> (f32, f32) {
        let a = wind_dir(look.wind);
        let (along, fine) = (along_wind(xy, a, look.stretch), along_wind(xy, a, look.streak));
        let tile = |v: f32, size: f32| (v / size).rem_euclid(1.0);
        let layer = layer_of(look);
        let towers = towering(look);
        let (aside_by, aside_fine) = (mix(BANK_PUSH, CELL_PUSH, towers), mix(BANK_FINE, CELL_FINE, towers));
        let (mut peak, mut depth) = (0.0f32, 0.0f32);
        let density = density_of(look);
        for i in 0..heights {
            let h = (i as f32 + 0.5) / heights as f32;
            let tiled = |h: f32| [along[0], along[1], look.altitude + h * look.thickness].map(|v| v / look.shape_size);
            let p = tiled(h);
            // The shader reads the shape a level down here.
            let push = if look.deck < 1.0 { shape(p.map(|v| (v * aside_fine).rem_euclid(1.0))) } else { [0.5; 4] };
            let aside = |k: usize| tile(along[k] + (push[k + 1] - 0.5) * aside_by * look.shape_size, look.weather_size);
            let w = weather([aside(0), aside(1)]);
            if weather_cloud(look.coverage, look.deck, look.cloud_type, w)[0] <= 0.0 {
                continue;
            }
            let big = shape(std::array::from_fn(|k| (p[k] * LARGE + LARGE_OFFSET[k]).rem_euclid(1.0)));
            let Some(point) = point_of(w, big, layer, h) else { continue };
            let p = tiled(point.read_at(upright(look)));
            let warp = [(big[1] - 0.5) * look.curl * SHAPE_CURL, (big[2] - 0.5) * look.curl * SHAPE_CURL, 0.0];
            let s = shape(std::array::from_fn(|k| (p[k] + warp[k]).rem_euclid(1.0)));
            if cloud(w, s, big, None, layer, h).0 > 0.0 {
                let curl = [(s[1] - 0.5) * look.curl, (s[2] - 0.5) * look.curl, 0.0];
                let p = [fine[0], fine[1], look.altitude + (h - base_of(w[1], point.flat)) * look.thickness];
                let d = detail(std::array::from_fn(|k| (p[k] / look.detail_size + curl[k]).rem_euclid(1.0)));
                let c = cloud(w, s, big, Some(d), layer, h).0;
                peak = peak.max(c);
                depth += c * density * look.thickness / heights as f32;
            }
        }
        (peak, depth)
    }

    /// The `t` range of a ray from height `z` with slope `dz` inside the slab
    /// between `bottom` and `top`; `None` when it misses.
    pub fn slab(z: f32, dz: f32, bottom: f32, top: f32) -> Option<(f32, f32)> {
        if dz.abs() < 1e-6 {
            return (bottom..=top).contains(&z).then_some((0.0, f32::INFINITY));
        }
        let (a, b) = ((bottom - z) / dz, (top - z) / dz);
        let range = (a.min(b).max(0.0), a.max(b));
        (range.0 < range.1).then_some(range)
    }

    /// One step's light: what a step of transmittance `tr` scatters of
    /// source `s` (albedo 1), so a thick step never gives more than `s`.
    pub fn step_scatter(s: f32, tr: f32) -> f32 {
        s * (1.0 - tr)
    }

    /// The steps of the dither's lattice (`DITHER`).
    pub const DITHER: [f32; 3] = [0.8191725, 0.6710436, 0.5497005];

    /// The march's dither for a ray along world direction `dir` in frame
    /// `frame`, for march texels spanning `cone` radians: a lattice over
    /// the direction in cells of a texel's angle, so texels side by side
    /// start evenly apart and both eyes, which see a distant cloud point
    /// along almost one direction, step it alike. It moves on each time
    /// the texel is marched, every fourth frame.
    pub fn dither(dir: [f32; 3], frame: f32, cone: f32) -> f32 {
        let at = |i: usize| {
            let v = (dir[i] / cone.max(1e-5)).floor() * DITHER[i];
            v - v.floor()
        };
        (at(0) + at(1) + at(2) + (frame * 0.25).floor() * 0.618_034).fract()
    }
}

/// A frame's time for the wind and its index for the dither, shared by both
/// eyes of one stereo draw.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Clock {
    pub seconds: f32,
    pub frame: u32,
}

struct ClockState {
    start: Option<timeline::host_clock::Instant>,
    draw: Option<u64>,
    now: Clock,
}

static CLOCK: std::sync::Mutex<ClockState> =
    std::sync::Mutex::new(ClockState { start: None, draw: None, now: Clock { seconds: 0.0, frame: 0 } });

/// The clock of the walk drawing now: `draw` is the stereo eye draw's
/// number (`immersive::walk_eyes`), and a second walk of the same draw gets
/// the first's clock, so both eyes drift and dither alike; `None` (a flat
/// draw) reads the clock afresh.
pub fn clock(draw: Option<u64>) -> Clock {
    let mut s = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    if draw.is_some() && draw == s.draw {
        return s.now;
    }
    let start = *s.start.get_or_insert_with(timeline::host_clock::Instant::now);
    let seconds = timeline::host_clock::Instant::now().saturating_duration_since(start).as_secs_f32();
    s.now = Clock { seconds, frame: s.now.frame.wrapping_add(1) };
    s.draw = draw;
    s.now
}

/// The march target's size for a scene of `size` when a march texel spans
/// `scale` scene texels a side (2: half each way; 3: a third; 1: full size).
pub fn march_size(size: (u32, u32), scale: u32) -> (u32, u32) {
    (size.0.max(1).div_ceil(scale), size.1.max(1).div_ceil(scale))
}

/// The scene texels a march texel spans a side: 3 where the clouds are drawn
/// `fast`, else 1 for a `full_res` layer and 2 for any other.
pub fn march_scale(look: &SkyClouds, fast: bool) -> u32 {
    match (fast, look.full_res) {
        (true, _) => 3,
        (false, true) => 1,
        (false, false) => 2,
    }
}

/// The march's shortest fine step, world units: `FINE_STEPS_ACROSS` across
/// the layer's thickness, and no longer than `STEP_OD` of optical depth
/// through a full cloud at the march's density ([`light::density_of`]).
/// Far off the march lengthens it with distance.
pub fn fine_step(look: &SkyClouds) -> f32 {
    (look.thickness / FINE_STEPS_ACROSS).min(STEP_OD / light::density_of(look).max(1e-6))
}

/// The march's transmittance floor, where a ray stops: 0.01 for cumulus up
/// to 0.05 for wisps, which are solid masses frayed at the rim.
pub fn transmittance_floor(style: f32) -> f32 {
    0.01 + 0.04 * style.clamp(0.0, 1.0)
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn normalised(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt();
    if l > 1e-6 { a.map(|v| v / l) } else { [0.0, 0.0, 1.0] }
}

/// The camera's rays as the shader rebuilds them: through ndc (0, 0), and
/// the change per ndc x and y, each scaled to a unit component along
/// `forward`, so a ray's `t` is view depth.
pub fn rays(camera: &RenderCamera) -> [[f32; 3]; 3] {
    let f = normalised(camera.forward);
    let along = |ndc: [f32; 2]| {
        let (_, d) = camera.ray(ndc);
        let k = dot(d, f);
        d.map(|v| v / k)
    };
    let r0 = along([0.0, 0.0]);
    let (rx, ry) = (along([1.0, 0.0]), along([0.0, 1.0]));
    [r0, std::array::from_fn(|i| rx[i] - r0[i]), std::array::from_fn(|i| ry[i] - r0[i])]
}

/// The block the shader reads (`clouds.wgsl`, `Params`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Params {
    pub eye: [f32; 4],
    pub ray0: [f32; 4],
    pub ray_x: [f32; 4],
    pub ray_y: [f32; 4],
    pub rect: [f32; 4],
    pub sizes: [f32; 4],
    pub depth: [f32; 4],
    pub layer: [f32; 4],
    pub scale: [f32; 4],
    pub wind: [f32; 4],
    pub sun: [f32; 4],
    pub sun_light: [f32; 4],
    pub ambient: [f32; 4],
    pub march: [f32; 4],
    pub extra: [f32; 4],
    pub shape2: [f32; 4],
    pub light2: [f32; 4],
    pub light3: [f32; 4],
    pub cirrus: [f32; 4],
    pub blend: [f32; 4],
    pub shadow_tone: [f32; 4],
    pub mid_tone: [f32; 4],
    pub lit_tone: [f32; 4],
    pub paint_map: [f32; 4],
    pub paint_form: [f32; 4],
    pub paint_look: [f32; 4],
    pub prev: [[f32; 4]; 4],
    pub shade: shade::Shade,
    pub now: now::Now,
}

fn v4(v: [f32; 3], w: f32) -> [f32; 4] {
    [v[0], v[1], v[2], w]
}

impl Params {
    /// The block for `look` seen by `camera` over the scene texels `rect` of
    /// a `scene`-sized target, marched at `march`, the sun towards `to_sun`
    /// (`Sun::Fixed`: the Dynamic lighting's; `Sun::Fallback`: the
    /// item's); `history` is this eye's last world-to-clip when its history
    /// holds; `crossfade`: the cover fades in over the item's blend band, as
    /// the sky's painted cloud layers fade out (`sky_clouds::fading`). It has
    /// no shadow and the sky as painted: [`Clouds::apply`] puts the frame's in.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        look: &SkyClouds,
        camera: &RenderCamera,
        rect: [f32; 4],
        march: (u32, u32),
        scene: (u32, u32),
        sun: Sun,
        clock: Clock,
        history: Option<Mat4>,
        crossfade: bool,
    ) -> Self {
        let (to_sun, fixed) = match sun {
            Sun::Fixed(d) => (d, 1.0),
            Sun::Fallback(d) => (d, 0.0),
        };
        let [r0, rx, ry] = rays(camera);
        let t = f64::from(clock.seconds);
        let tint = look.sun_tint.map(|c| c * look.sun_strength);
        let wind = light::wind_dir(look.wind);
        let band = sky_clouds::band_sines(look);
        Self {
            eye: v4(camera.position, look.curl),
            ray0: v4(r0, look.stretch),
            ray_x: v4(rx, wind[1].atan2(wind[0])),
            ray_y: v4(ry, look.style),
            rect,
            sizes: [march.0 as f32, march.1 as f32, scene.0 as f32, scene.1 as f32],
            depth: [camera.far, look.sky_depth, look.max_distance, (clock.frame % 4096) as f32],
            layer: [look.altitude, look.altitude + look.thickness, look.coverage, light::density_of(look)],
            scale: [1.0 / look.shape_size, 1.0 / look.detail_size, 1.0 / look.weather_size, look.detail],
            // The weather's place: the tag's `offset`, then the wind's drift.
            wind: [
                (f64::from(look.offset[0]) + f64::from(look.wind[0]) * t) as f32,
                (f64::from(look.offset[1]) + f64::from(look.wind[1]) * t) as f32,
                HISTORY_WEIGHT,
                if history.is_some() { 1.0 } else { 0.0 },
            ],
            sun: v4(normalised(to_sun), look.horizon_fade_deg.to_radians().sin()),
            sun_light: v4(tint, look.cloud_type),
            ambient: v4(look.ambient, look.ambient_bottom),
            march: [
                march_scale(look, false) as f32,
                transmittance_floor(look.style),
                fine_step(look),
                look.deck,
            ],
            extra: [look.shafts, look.side, fixed, look.sun_strength],
            shape2: [look.edge, look.streak, look.thin, look.edge_size],
            light2: [look.powder, look.multi, look.bounce, look.silver],
            light3: [look.sky_strength, look.softness, look.contrast, look.paint],
            cirrus: [look.cirrus, look.cirrus_altitude, 1.0 / look.cirrus_size, look.cirrus_stretch],
            blend: [band[0], band[1], if crossfade { 1.0 } else { 0.0 }, 0.0],
            shadow_tone: v4(look.shadow_tone, 0.0),
            mid_tone: v4(look.mid_tone, 0.0),
            lit_tone: v4(look.lit_tone, 0.0),
            paint_map: [look.paint_shape, look.paint_gain, look.paint_detail, look.paint_height],
            paint_form: [look.paint_mean, look.paint_spread, std::f32::consts::FRAC_PI_2 / PAINT_SIZE as f32, look.paint_slant],
            paint_look: [look.paint_clear_share, look.paint_opaque_share, look.paint_grain, 0.0],
            prev: history.unwrap_or(IDENTITY),
            shade: shade::Shade::default(),
            now: now::Now::default(),
        }
    }
}

/// The sun the clouds are lit by: the Dynamic lighting's (`Fixed`), or a
/// fallback (the item's). The march takes either
/// as it is; the sky cube's brightest lobe never replaces it (a painted sky
/// with no warm patch has none to find), and is only reported
/// ([`sky_report`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sun {
    Fixed([f32; 3]),
    Fallback([f32; 3]),
}

/// Where the clouds' sun came from, for `render.clouds`: the one a Halo 3
/// level's sky names (under every Lighting value), the Dynamic lighting's,
/// or the item's `sun_azimuth_deg` and `sun_elevation_deg`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SunSource {
    Sky,
    Dynamic,
    /// The world's noted sun under a Lighting value that is not Dynamic.
    World,
    Item,
}

impl SunSource {
    pub fn name(self) -> &'static str {
        match self {
            Self::Sky => "sky",
            Self::Dynamic => "dynamic",
            Self::World => "world",
            Self::Item => "item",
        }
    }
}

/// What `render.clouds` reports of the renderer: the sky cube's numbers as
/// last read back (`None` until a cube is drawn and its numbers mapped),
/// the sun the last cloud frame was lit by and towards it, and the frame's
/// noted sun (the sky tag's through the live override, `None` when the
/// world has no sun bake), which lights the clouds under Dynamic only.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SkyReport {
    pub stats: Option<light::SkyStats>,
    pub sun: Option<(SunSource, [f32; 3])>,
    pub noted: Option<[f32; 3]>,
}

static REPORT: std::sync::Mutex<SkyReport> = std::sync::Mutex::new(SkyReport { stats: None, sun: None, noted: None });

/// The renderer's side of `render.clouds` ([`SkyReport`]).
pub fn sky_report() -> SkyReport {
    *REPORT.lock().unwrap_or_else(|e| e.into_inner())
}

/// Notes the sun a cloud frame is lit by, from `source`, towards `to_sun`,
/// and the frame's noted sun `noted`.
pub fn note_sun(source: SunSource, to_sun: [f32; 3], noted: Option<[f32; 3]>) {
    let mut r = REPORT.lock().unwrap_or_else(|e| e.into_inner());
    r.sun = Some((source, to_sun));
    r.noted = noted;
}

/// Heading (degrees from world +x towards +y, 0 to 360, as the items'
/// `sun_azimuth_deg`) and elevation (degrees) of unit vector `d`.
pub fn degrees_of(d: [f32; 3]) -> (f32, f32) {
    (d[1].atan2(d[0]).to_degrees().rem_euclid(360.0), d[2].clamp(-1.0, 1.0).asin().to_degrees())
}

fn note_stats(stats: light::SkyStats) {
    REPORT.lock().unwrap_or_else(|e| e.into_inner()).stats = Some(stats);
}

/// Calls of [`SkyCube::poll_report`] after a copy before its buffer is
/// mapped: the frame that recorded the copy is submitted by then, also
/// with two eyes a frame.
const MAP_AFTER_POLLS: u32 = 4;

/// The sky cube's numbers on their way back to the CPU for the report: a
/// copy recorded (and the polls since), or a map asked for.
enum Readback {
    Idle,
    Copied(wgpu::Buffer, u32),
    Mapping(wgpu::Buffer, std::sync::Arc<std::sync::Mutex<Option<bool>>>),
}

/// The map's painted sky for the clouds: its sky model drawn into a small
/// cube ([`SKY_SIZE`] a face, mipped) once per level (`Walk::sky_cube`
/// draws the faces through `frame_graph::probe`'s face cameras, the sky
/// stages alone; a host with no such stage gives them,
/// [`SkyCube::give`]), and the numbers the march reads, made from it on the GPU
/// (`clouds_sky.wgsl`). A cube not drawn yet, or drawn black, leaves the
/// clouds on the item's own `ambient` and sun.
pub struct SkyCube {
    cube: wgpu::Texture,
    view: wgpu::TextureView,
    stats: wgpu::Buffer,
    stats_pipe: wgpu::ComputePipeline,
    sampler: wgpu::Sampler,
    mips: crate::frame_graph::probe::Mips,
    /// A face's colour and depth, drawn and then copied into the cube.
    pub(crate) colour: crate::frame_graph::Target,
    pub(crate) depth: crate::frame_graph::Target,
    drawn: bool,
    /// Frames since the faces were drawn.
    age: u32,
    /// The numbers' way back to the report ([`sky_report`]).
    readback: Readback,
}

impl SkyCube {
    pub fn new(device: &wgpu::Device) -> Self {
        use crate::frame_graph::targets::DEPTH_FORMAT;
        let cube = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("clouds sky cube"),
            size: wgpu::Extent3d { width: SKY_SIZE, height: SKY_SIZE, depth_or_array_layers: 6 },
            mip_level_count: SKY_LEVELS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            // The scene's format: the sky's pipelines draw the faces.
            format: COLOUR_FORMAT,
            // COPY_SRC: a test reads the faces back.
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = cube.create_view(&wgpu::TextureViewDescriptor {
            label: Some("clouds sky cube"),
            dimension: Some(wgpu::TextureViewDimension::Cube),
            ..Default::default()
        });
        let stats = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("clouds sky stats"),
            size: SKY_STATS_BYTES,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Clouds sky stats"),
            source: wgpu::ShaderSource::Wgsl(sky_source().into()),
        });
        let stats_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cs_sky_stats"),
            layout: None,
            module: &module,
            entry_point: Some("cs_sky_stats"),
            compilation_options: Default::default(),
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("clouds sky cube"),
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        Self {
            cube,
            view,
            stats,
            stats_pipe,
            sampler,
            mips: crate::frame_graph::probe::Mips::new(device),
            colour: crate::frame_graph::Target::new(device, "clouds sky face", (SKY_SIZE, SKY_SIZE), COLOUR_FORMAT, 1),
            depth: crate::frame_graph::Target::new(device, "clouds sky depth", (SKY_SIZE, SKY_SIZE), DEPTH_FORMAT, 1),
            drawn: false,
            age: 0,
            readback: Readback::Idle,
        }
    }

    /// The cube (six layers, [`SKY_LEVELS`] levels).
    pub fn cube(&self) -> &wgpu::Texture {
        &self.cube
    }

    /// The numbers (`SkyStats`, [`SKY_STATS_BYTES`]).
    pub fn stats(&self) -> &wgpu::Buffer {
        &self.stats
    }

    /// Whether the faces are drawn (and the numbers made).
    pub fn drawn(&self) -> bool {
        self.drawn
    }

    /// Whether this frame draws the faces again: never drawn, a cut (a
    /// load, a revert, a BSP switch: a new sky), or [`SKY_REFRESH`] frames
    /// since the last. Counts the frame.
    pub fn due(&mut self, cut: bool) -> bool {
        self.age = self.age.saturating_add(1);
        !self.drawn || cut || self.age >= SKY_REFRESH
    }

    /// Has the next frame that draws a sky draw the faces again: its sky is
    /// another one.
    pub fn refresh(&mut self) {
        self.age = SKY_REFRESH;
    }

    /// Takes the sky from `faces` ([`Self::write_face`]), for a host whose
    /// frames draw it with no stage that the faces could be drawn by: they
    /// hold until a frame draws a sky of its own. Black ones are no sky.
    pub fn give(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, faces: &[Vec<u8>; 6]) {
        for (face, rgba) in (0..).zip(faces) {
            self.write_face(queue, face, rgba);
        }
        self.finish(device, encoder);
        self.refresh();
    }

    /// Writes level 0 of face `face` (0 to 5: +x, -x, +y, -y, +z, -z of
    /// the cube, whose world z is turned) from `rgba` ([`SKY_SIZE`] rows
    /// of RGBA8 display values): a test's or a preview's sky in place of
    /// the drawn one. [`Self::finish`] follows.
    pub fn write_face(&self, queue: &wgpu::Queue, face: u32, rgba: &[u8]) {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.cube,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y: 0, z: face },
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SKY_SIZE * 4), rows_per_image: Some(SKY_SIZE) },
            wgpu::Extent3d { width: SKY_SIZE, height: SKY_SIZE, depth_or_array_layers: 1 },
        );
    }

    /// After the faces' first levels are written: the levels below them
    /// and the numbers. Returns the passes recorded ([`SKY_PASSES`]).
    pub fn finish(&mut self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder) -> u64 {
        self.mips.encode(device, encoder, &self.cube, &[0, 1, 2, 3, 4, 5]);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Clouds sky stats"),
            layout: &self.stats_pipe.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&self.view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: self.stats.as_entire_binding() },
            ],
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Clouds sky stats"),
                timestamp_writes: gfx::timing::pass_stamps("Clouds sky stats").compute(),
            });
            pass.set_pipeline(&self.stats_pipe);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(1, 1, 1);
        }
        // A copy of the numbers for the report, in a buffer of its own: a
        // map still under way on the last one is dropped with it.
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("clouds sky stats readback"),
            size: SKY_STATS_BYTES,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_buffer_to_buffer(&self.stats, 0, &read, 0, SKY_STATS_BYTES);
        self.readback = Readback::Copied(read, 0);
        self.drawn = true;
        self.age = 0;
        SKY_PASSES
    }

    /// Moves the numbers' readback on, once a frame: maps the last copy
    /// once its frame is submitted, and when mapped notes the numbers for
    /// [`sky_report`]. A map that fails is logged once and the report keeps
    /// the numbers it had.
    pub fn poll_report(&mut self, device: &wgpu::Device) {
        match std::mem::replace(&mut self.readback, Readback::Idle) {
            Readback::Idle => {}
            Readback::Copied(buffer, polls) if polls + 1 < MAP_AFTER_POLLS => {
                self.readback = Readback::Copied(buffer, polls + 1);
            }
            Readback::Copied(buffer, _) => {
                let flag = std::sync::Arc::new(std::sync::Mutex::new(None));
                let set = std::sync::Arc::clone(&flag);
                buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                    *set.lock().unwrap_or_else(|e| e.into_inner()) = Some(r.is_ok());
                });
                self.readback = Readback::Mapping(buffer, flag);
            }
            Readback::Mapping(buffer, flag) => {
                let _ = device.poll(wgpu::PollType::Poll);
                let state = *flag.lock().unwrap_or_else(|e| e.into_inner());
                match state {
                    None => self.readback = Readback::Mapping(buffer, flag),
                    Some(true) => {
                        match buffer.slice(..).get_mapped_range() {
                            Ok(bytes) if bytes.len() >= 64 => {
                                let f: [f32; 16] = std::array::from_fn(|i| f32::from_le_bytes([bytes[i * 4], bytes[i * 4 + 1], bytes[i * 4 + 2], bytes[i * 4 + 3]]));
                                note_stats(light::SkyStats::from_floats(f));
                            }
                            _ => logging::error_once!(target: "native_render", "clouds: the sky cube's numbers did not read back; render.clouds keeps the last"),
                        }
                        buffer.unmap();
                    }
                    Some(false) => {
                        logging::error_once!(target: "native_render", "clouds: the sky cube's numbers failed to map; render.clouds keeps the last");
                    }
                }
            }
        }
    }

    pub(crate) fn bytes(&self) -> u64 {
        use crate::target_stats::texture_bytes;
        use crate::frame_graph::targets::DEPTH_FORMAT;
        texture_bytes(COLOUR_FORMAT, (SKY_SIZE, SKY_SIZE), SKY_LEVELS, 6)
            + texture_bytes(COLOUR_FORMAT, (SKY_SIZE, SKY_SIZE), 1, 1)
            + texture_bytes(DEPTH_FORMAT, (SKY_SIZE, SKY_SIZE), 1, 1)
            + SKY_STATS_BYTES
    }
}

/// The sky's painted cloud layers for the painted shape: the sky stages
/// replayed into a cube under [`paint_scope`] (`Walk::paint_cube`, through
/// `frame_graph::probe`'s face cameras), so only the draws of the layers
/// the map's item lists draw, whole, over black: each texel holds what the
/// painting adds to the sky there (its colour times its alpha, the mask
/// times the scrolled tile at full resolution), mipped, and the numbers
/// the march takes its typical cloud and its histogram from
/// (`clouds_paint.wgsl`). All six faces are drawn on the first frame and on
/// a cut, then one face a frame in turn ([`PAINT_FACES`]), its levels and
/// the numbers after it, so the tile's scroll is followed with no step.
/// The groups the levels and the numbers bind are made with the cube, so a
/// frame's draw makes nothing. A cube whose faces hold no painted cloud (no
/// listed layer drew: the crossfade off, or a sky with none) leaves the
/// procedural weather in force.
pub struct PaintCube {
    cube: wgpu::Texture,
    view: wgpu::TextureView,
    stats: wgpu::Buffer,
    stats_pipe: wgpu::ComputePipeline,
    /// The numbers' group (the cube, its sampler, the numbers).
    stats_group: wgpu::BindGroup,
    mips: crate::frame_graph::probe::Mips,
    /// Each face's levels' groups ([`crate::frame_graph::probe::Mips::kept_groups`]).
    levels: Vec<Vec<wgpu::BindGroup>>,
    /// A face's colour and depth, drawn and then copied into the cube.
    pub(crate) colour: crate::frame_graph::Target,
    pub(crate) depth: crate::frame_graph::Target,
    drawn: bool,
    /// The face the next frame draws.
    next: u8,
}

impl PaintCube {
    pub fn new(device: &wgpu::Device) -> Self {
        use crate::frame_graph::targets::DEPTH_FORMAT;
        let cube = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("clouds paint cube"),
            size: wgpu::Extent3d { width: PAINT_SIZE, height: PAINT_SIZE, depth_or_array_layers: 6 },
            mip_level_count: PAINT_LEVELS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            // The scene's format: the sky's pipelines draw the faces.
            format: COLOUR_FORMAT,
            // COPY_SRC: a test reads the faces back.
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = cube.create_view(&wgpu::TextureViewDescriptor {
            label: Some("clouds paint cube"),
            dimension: Some(wgpu::TextureViewDimension::Cube),
            ..Default::default()
        });
        let stats = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("clouds paint stats"),
            size: PAINT_STATS_BYTES,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Clouds paint stats"),
            source: wgpu::ShaderSource::Wgsl(paint_source().into()),
        });
        let stats_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cs_paint_stats"),
            layout: None,
            module: &module,
            entry_point: Some("cs_paint_stats"),
            compilation_options: Default::default(),
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("clouds paint cube"),
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let stats_group = gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
            label: Some("Clouds paint stats"),
            layout: &stats_pipe.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: stats.as_entire_binding() },
            ],
        });
        let mips = crate::frame_graph::probe::Mips::new(device);
        let levels = mips.kept_groups(device, &cube);
        Self {
            cube,
            view,
            stats,
            stats_pipe,
            stats_group,
            mips,
            levels,
            colour: crate::frame_graph::Target::new(device, "clouds paint face", (PAINT_SIZE, PAINT_SIZE), COLOUR_FORMAT, 1),
            depth: crate::frame_graph::Target::new(device, "clouds paint depth", (PAINT_SIZE, PAINT_SIZE), DEPTH_FORMAT, 1),
            drawn: false,
            next: 0,
        }
    }

    /// The cube (six layers, [`PAINT_LEVELS`] levels).
    pub fn cube(&self) -> &wgpu::Texture {
        &self.cube
    }

    /// The numbers (`PaintStats`, [`PAINT_STATS_BYTES`]).
    pub fn stats(&self) -> &wgpu::Buffer {
        &self.stats
    }

    /// Whether the faces are drawn (and the numbers made).
    pub fn drawn(&self) -> bool {
        self.drawn
    }

    /// The faces this frame draws: all six when never drawn or on a cut,
    /// else the next one in turn. Moves the turn on.
    pub fn due(&mut self, cut: bool) -> &'static [u8] {
        if !self.drawn || cut {
            self.next = 0;
            return &PAINT_FACES;
        }
        let face = usize::from(self.next);
        self.next = (self.next + 1) % 6;
        &PAINT_FACES[face..face + 1]
    }

    /// Writes level 0 of face `face` (0 to 5, world z turned) from `rgba`
    /// ([`PAINT_SIZE`] rows of RGBA8): a test's painting in place of the
    /// drawn one. [`Self::finish`] follows.
    pub fn write_face(&self, queue: &wgpu::Queue, face: u32, rgba: &[u8]) {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.cube,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y: 0, z: face },
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(PAINT_SIZE * 4), rows_per_image: Some(PAINT_SIZE) },
            wgpu::Extent3d { width: PAINT_SIZE, height: PAINT_SIZE, depth_or_array_layers: 1 },
        );
    }

    /// After `faces`' first levels are written: the levels below them and
    /// the numbers (over the whole cube), through the kept groups. Returns
    /// the passes recorded ([`PAINT_PASSES`]).
    pub fn finish(&mut self, encoder: &mut wgpu::CommandEncoder, faces: &[u8]) -> u64 {
        self.mips.encode_kept(encoder, PAINT_SIZE, &self.levels, faces);
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Clouds paint stats"),
                timestamp_writes: gfx::timing::pass_stamps("Clouds paint stats").compute(),
            });
            pass.set_pipeline(&self.stats_pipe);
            pass.set_bind_group(0, &self.stats_group, &[]);
            pass.dispatch_workgroups(1, 1, 1);
        }
        self.drawn = true;
        PAINT_PASSES
    }

    pub(crate) fn bytes(&self) -> u64 {
        use crate::target_stats::texture_bytes;
        use crate::frame_graph::targets::DEPTH_FORMAT;
        texture_bytes(COLOUR_FORMAT, (PAINT_SIZE, PAINT_SIZE), PAINT_LEVELS, 6)
            + texture_bytes(COLOUR_FORMAT, (PAINT_SIZE, PAINT_SIZE), 1, 1)
            + texture_bytes(DEPTH_FORMAT, (PAINT_SIZE, PAINT_SIZE), 1, 1)
            + PAINT_STATS_BYTES
    }
}

/// The pipelines and the noise, made once, and the textures of the size
/// last drawn with this eye's history.
pub struct Clouds {
    noise: [wgpu::Texture; 3],
    /// Every level of each noise texture, as the march samples them.
    noise_views: [wgpu::TextureView; 3],
    /// Each level of the shape and the detail volumes alone, as the
    /// compute passes write them.
    levels: [Vec<wgpu::TextureView>; 2],
    make: Makers,
    made: bool,
    inputs: wgpu::BindGroupLayout,
    pair: wgpu::BindGroupLayout,
    pipes: Pipes,
    /// The shaders' files in the running game.
    watched: [crate::native_reload::Watched; 2],
    tile: wgpu::Sampler,
    edge: wgpu::Sampler,
    sized: Option<Sized>,
    /// The map's painted sky ([`SkyCube`]), made at its first use.
    sky: Option<SkyCube>,
    /// The sky's painted cloud layers ([`PaintCube`]), made at their first
    /// use.
    paint: Option<PaintCube>,
    /// What the march binds before the sky cube (or the paint cube) is
    /// drawn: a black cube and zero numbers (no sky: the item's own
    /// `ambient` and sun; no painting: the procedural weather).
    no_sky: (wgpu::TextureView, wgpu::Buffer),
    /// The passes' [`Params`], written in place ahead of each view's
    /// passes ([`Self::apply`]).
    params: wgpu::Buffer,
    /// The shadow on the level, and whether the level has a sun that casts
    /// one ([`Self::casting`]).
    cast: shade::Cast,
    casting: fn() -> bool,
    /// Drawn the cheaper way ([`Self::fast`]).
    fast: bool,
    /// The painted sky at this hour ([`Self::under`]).
    now: now::Now,
    /// The inputs groups made, by the depth texture and sky cube view
    /// they bind with the depth view made for them; the last few kept.
    inputs_groups: Vec<((wgpu::Texture, wgpu::TextureView, wgpu::TextureView), (wgpu::TextureView, wgpu::BindGroup))>,
}

/// The passes' pipelines, of one module ([`render_source`]).
struct Pipes {
    march: wgpu::RenderPipeline,
    resolve: wgpu::RenderPipeline,
    /// The shafts' source into the march's colour (`fs_shaft_source`).
    shaft_source: wgpu::RenderPipeline,
    shafts: wgpu::RenderPipeline,
    composite: wgpu::RenderPipeline,
    shade: shade::Pipes,
}

/// The noise's pipelines, of one module ([`make_source`]): the shape, the
/// detail and the weather, and a volume's next level.
struct Makers {
    first: [wgpu::ComputePipeline; 3],
    down: wgpu::ComputePipeline,
}

impl Makers {
    fn new(device: &wgpu::Device, source: &str) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Clouds noise"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let compute = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Self { first: ["cs_shape", "cs_detail", "cs_weather"].map(compute), down: compute("cs_down") }
    }
}

impl Pipes {
    fn new(device: &wgpu::Device, inputs: &wgpu::BindGroupLayout, pair: &wgpu::BindGroupLayout, casts: &shade::Layouts, source: &str) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Clouds"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let layout = |label: &str, groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(label), bind_group_layouts: groups, immediate_size: 0 })
        };
        // The march reads the scene's colour (the sky behind the cloud) as
        // the pair's first texture.
        let march_layout = layout("Clouds march", &[Some(inputs), Some(pair)]);
        let pair_layout = layout("Clouds resolve", &[Some(inputs), Some(pair)]);
        let pipe = |label: &str, layout: &wgpu::PipelineLayout, entry: &str, targets: &[Option<wgpu::ColorTargetState>]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
                fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some(entry), compilation_options: Default::default(), targets }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let plain = |format| Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL });
        // Over the scene: scene * transmittance + scattered light; the
        // scene's alpha is kept.
        let over = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::SrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        Self {
            march: pipe("Clouds march", &march_layout, "fs_march", &[plain(CLOUD_FORMAT), plain(FRONT_FORMAT)]),
            resolve: pipe("Clouds resolve", &pair_layout, "fs_resolve", &[plain(CLOUD_FORMAT)]),
            shaft_source: pipe("Clouds shaft source", &pair_layout, "fs_shaft_source", &[plain(CLOUD_FORMAT)]),
            shafts: pipe("Clouds shafts", &pair_layout, "fs_shafts", &[plain(SHAFT_FORMAT)]),
            composite: pipe(
                "Clouds composite",
                &pair_layout,
                "fs_composite",
                &[Some(wgpu::ColorTargetState { format: COLOUR_FORMAT, blend: Some(over), write_mask: wgpu::ColorWrites::ALL })],
            ),
            shade: shade::Pipes::new(device, inputs, casts, &module),
        }
    }
}

/// Inputs groups [`Clouds`] keeps: a view's depth, with and without the
/// sky cube, for a few targets.
const INPUTS_GROUPS: usize = 4;

/// What depends on the scene's size, and the history.
struct Sized {
    scene: (u32, u32),
    /// Scene texels a march texel spans a side.
    scale: u32,
    march: (u32, u32),
    colour: wgpu::TextureView,
    front: wgpu::TextureView,
    shafts: wgpu::TextureView,
    history: [wgpu::TextureView; 2],
    /// The history texture the next resolve writes.
    next: usize,
    /// This eye's world-to-clip at the last resolve.
    prev: Option<Mat4>,
    /// The game view last drawn: another view's history is not this one's.
    view: Option<u8>,
    /// The pair groups of the four passes for each history slot `next`,
    /// with the scene colour the march's binds; made at a slot's first
    /// frame (or a new scene colour) and kept with the textures.
    pairs: PairCache<(usize, wgpu::TextureView), [wgpu::BindGroup; 4]>,
}

/// Most pair sets a [`Sized`] keeps: two history slots times the two scene
/// colours the display buffers alternate between.
const PAIR_SETS: usize = 4;

/// A few kept values by key, oldest dropped first. The pair groups are
/// kept by (history slot, scene colour): the slot flips every apply and
/// the scene colour every game present, so under display interpolation
/// (several draws of one scene) a slot sees both colours in turn, and a
/// cache of one colour a slot rebuilt all four groups on most applies.
struct PairCache<K, V> {
    entries: Vec<(K, V)>,
    made: u64,
}

impl<K: PartialEq, V> PairCache<K, V> {
    fn new() -> Self {
        Self { entries: Vec::new(), made: 0 }
    }

    fn kept(&self, key: &K) -> bool {
        self.entries.iter().any(|(k, _)| k == key)
    }

    /// The value for `key`, from `make` when none is kept.
    fn get_or_make(&mut self, key: K, make: impl FnOnce() -> V) -> &V {
        let at = match self.entries.iter().position(|(k, _)| *k == key) {
            Some(at) => at,
            None => {
                if self.entries.len() == PAIR_SETS {
                    self.entries.remove(0);
                }
                self.made += 1;
                self.entries.push((key, make()));
                self.entries.len() - 1
            }
        };
        &self.entries[at].1
    }
}

fn attach(view: &wgpu::TextureView, load: wgpu::LoadOp<wgpu::Color>) -> Option<wgpu::RenderPassColorAttachment<'_>> {
    Some(wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
    })
}

fn entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None }
}

fn sampled(dimension: wgpu::TextureViewDimension, filterable: bool) -> wgpu::BindingType {
    wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable },
        view_dimension: dimension,
        multisampled: false,
    }
}

fn texture(
    device: &wgpu::Device,
    label: &str,
    size: (u32, u32, u32),
    dimension: wgpu::TextureDimension,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    texture_levels(device, label, size, dimension, format, usage, 1)
}

fn texture_levels(
    device: &wgpu::Device,
    label: &str,
    size: (u32, u32, u32),
    dimension: wgpu::TextureDimension,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
    levels: u32,
) -> wgpu::Texture {
    gfx::churn::create_texture(device, &wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size.0.max(1), height: size.1.max(1), depth_or_array_layers: size.2.max(1) },
        mip_level_count: levels.max(1),
        sample_count: 1,
        dimension,
        format,
        usage,
        view_formats: &[],
    })
}

impl Clouds {
    pub fn new(device: &wgpu::Device) -> Self {
        let made_with = wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC;
        let d3 = wgpu::TextureDimension::D3;
        let noise = [
            texture_levels(device, "clouds shape", (SHAPE_SIZE, SHAPE_SIZE, SHAPE_SIZE), d3, NOISE_FORMAT, made_with, SHAPE_MIPS),
            texture_levels(device, "clouds detail", (DETAIL_SIZE, DETAIL_SIZE, DETAIL_SIZE), d3, NOISE_FORMAT, made_with, DETAIL_MIPS),
            texture(device, "clouds weather", (WEATHER_SIZE, WEATHER_SIZE, 1), wgpu::TextureDimension::D2, NOISE_FORMAT, made_with),
        ];
        let noise_views = std::array::from_fn(|i| noise[i].create_view(&Default::default()));
        let level_views = |t: &wgpu::Texture, n: u32| {
            (0..n)
                .map(|level| {
                    t.create_view(&wgpu::TextureViewDescriptor {
                        label: Some("clouds noise level"),
                        base_mip_level: level,
                        mip_level_count: Some(1),
                        ..Default::default()
                    })
                })
                .collect::<Vec<_>>()
        };
        let levels = [level_views(&noise[0], SHAPE_MIPS), level_views(&noise[1], DETAIL_MIPS)];
        let filtering = || wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let inputs = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Clouds inputs"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                ),
                entry(1, filtering()),
                entry(2, filtering()),
                entry(3, sampled(wgpu::TextureViewDimension::D3, true)),
                entry(4, sampled(wgpu::TextureViewDimension::D3, true)),
                entry(5, sampled(wgpu::TextureViewDimension::D2, true)),
                entry(
                    6,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(
                    7,
                    wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                ),
                entry(8, sampled(wgpu::TextureViewDimension::Cube, true)),
                entry(9, sampled(wgpu::TextureViewDimension::Cube, true)),
                entry(
                    10,
                    wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                ),
            ],
        });
        let no_sky_cube = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("clouds no sky"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 6 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: COLOUR_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let no_sky = (
            no_sky_cube.create_view(&wgpu::TextureViewDescriptor {
                label: Some("clouds no sky"),
                dimension: Some(wgpu::TextureViewDimension::Cube),
                ..Default::default()
            }),
            // Zero: `bounce.w` 0, no sky; `v.w` 0, no painting. Sized for
            // both blocks.
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("clouds no sky stats"),
                size: SKY_STATS_BYTES.max(PAINT_STATS_BYTES),
                usage: wgpu::BufferUsages::UNIFORM,
                mapped_at_creation: false,
            }),
        );
        let pair = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Clouds pair"),
            entries: &[
                entry(0, sampled(wgpu::TextureViewDimension::D2, true)),
                entry(1, sampled(wgpu::TextureViewDimension::D2, true)),
                entry(2, sampled(wgpu::TextureViewDimension::D2, false)),
                entry(3, sampled(wgpu::TextureViewDimension::D2, true)),
            ],
        });
        let sampler = |label: &str, mode: wgpu::AddressMode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(label),
                address_mode_u: mode,
                address_mode_v: mode,
                address_mode_w: mode,
                min_filter: wgpu::FilterMode::Linear,
                mag_filter: wgpu::FilterMode::Linear,
                // The volumes' mip levels, chosen by the march's footprint.
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            })
        };
        let cast = shade::Cast::new(device);
        Self {
            tile: sampler("Clouds tile", wgpu::AddressMode::Repeat),
            edge: sampler("Clouds edge", wgpu::AddressMode::ClampToEdge),
            noise,
            noise_views,
            levels,
            make: Makers::new(device, &make_source()),
            made: false,
            pipes: Pipes::new(device, &inputs, &pair, &cast.layouts, &render_source()),
            cast,
            casting: || false,
            fast: false,
            now: now::Now::default(),
            watched: [RENDER_FILE, MAKE_FILE].map(crate::native_reload::Watched::new),
            inputs,
            pair,
            sized: None,
            sky: None,
            paint: None,
            no_sky,
            params: gfx::churn::create_buffer(device, &wgpu::BufferDescriptor {
                label: Some("Clouds params"),
                size: std::mem::size_of::<Params>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            inputs_groups: Vec::new(),
        }
    }

    /// The shape volume, the detail volume and the weather map.
    pub fn noise(&self) -> &[wgpu::Texture; 3] {
        &self.noise
    }

    /// The shape volume, every level of it: what tears the mist into patches
    /// ([`crate::mist`]) too.
    pub(crate) fn shape_view(&self) -> &wgpu::TextureView {
        &self.noise_views[0]
    }

    /// Records the compute passes that make the noise and the volumes' mip
    /// levels, the first time only. Returns the passes recorded.
    pub fn make_noise(&mut self, encoder: &mut wgpu::CommandEncoder, device: &wgpu::Device) -> u64 {
        if self.made {
            return 0;
        }
        for (i, pipeline) in self.make.first.iter().enumerate() {
            // The first level alone: a storage binding is one level.
            let first = if i < 2 { &self.levels[i][0] } else { &self.noise_views[i] };
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Clouds noise"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry { binding: i as u32, resource: wgpu::BindingResource::TextureView(first) }],
            });
            let size = self.noise[i].size();
            let (gx, gy, gz) = if i == 2 {
                (size.width.div_ceil(8), size.height.div_ceil(8), 1)
            } else {
                (size.width.div_ceil(4), size.height.div_ceil(4), size.depth_or_array_layers.div_ceil(4))
            };
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Clouds noise"),
                timestamp_writes: gfx::timing::pass_stamps("Clouds noise").compute(),
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(gx, gy, gz);
        }
        // Each volume's levels, each the mean of the one above.
        let layout = self.make.down.get_bind_group_layout(0);
        for (volume, levels) in self.levels.iter().enumerate() {
            let size = self.noise[volume].size().width;
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Clouds noise levels"),
                timestamp_writes: gfx::timing::pass_stamps("Clouds noise levels").compute(),
            });
            pass.set_pipeline(&self.make.down);
            for (level, pair) in levels.windows(2).enumerate() {
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("Clouds noise level"),
                    layout: &layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&pair[0]) },
                        wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&pair[1]) },
                    ],
                });
                let n = (size >> (level + 1)).max(1).div_ceil(4);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(n, n, n);
            }
        }
        self.made = true;
        NOISE_PASSES
    }

    /// The bytes of the size-bound targets (the march, the front, the
    /// shafts and the two history textures) and the sky cube.
    pub(crate) fn bytes(&self) -> u64 {
        use crate::target_stats::texture_bytes;
        let sized = self.sized.as_ref().map_or(0, |s| {
            let sparse = sparse_size(s.march);
            2 * texture_bytes(CLOUD_FORMAT, s.march, 1, 1)
                + texture_bytes(CLOUD_FORMAT, sparse, 1, 1)
                + texture_bytes(FRONT_FORMAT, sparse, 1, 1)
                + texture_bytes(SHAFT_FORMAT, sparse, 1, 1)
        });
        sized + self.cast.bytes() + self.sky.as_ref().map_or(0, SkyCube::bytes) + self.paint.as_ref().map_or(0, PaintCube::bytes)
    }

    /// Casts a shadow on the level while `on` says the level has a sun that
    /// casts one. A picture of the clouds alone has none.
    pub fn casting(mut self, on: fn() -> bool) -> Self {
        self.casting = on;
        self
    }

    /// Marches a third of the scene each way from the next draw while `on`,
    /// and not a half.
    pub fn fast(&mut self, on: bool) -> &mut Self {
        self.fast = on;
        self
    }

    /// Draws the clouds under the painted sky as `tint` leaves it, from the
    /// next draw; as painted with none.
    pub fn under(&mut self, tint: Option<&crate::atmosphere::SkyTint>) -> &mut Self {
        self.now = now::Now::of(tint);
        self
    }

    /// The shadow the clouds cast in this frame, and its map; none in a frame
    /// that draws no clouds.
    pub fn shade(&self) -> (shade::Shade, &wgpu::TextureView) {
        let now = if sky_clouds::drawn() { self.cast.now() } else { shade::Shade::default() };
        (now, self.cast.view())
    }

    /// The map's painted sky ([`SkyCube`]), made at its first use.
    pub fn sky_cube(&mut self, device: &wgpu::Device) -> &mut SkyCube {
        self.sky.get_or_insert_with(|| SkyCube::new(device))
    }

    /// The sky's painted cloud layers ([`PaintCube`]), made at their first
    /// use.
    pub fn paint_cube(&mut self, device: &wgpu::Device) -> &mut PaintCube {
        self.paint.get_or_insert_with(|| PaintCube::new(device))
    }

    fn sized(&mut self, device: &wgpu::Device, scene: (u32, u32), scale: u32) -> &mut Sized {
        if self.sized.as_ref().is_none_or(|s| s.scene != scene || s.scale != scale) {
            let march = march_size(scene, scale);
            let at = (march.0, march.1, 1);
            // The march, its front and the shafts: a quarter of the history.
            let sparse = sparse_size(march);
            let quarter = (sparse.0, sparse.1, 1);
            let d2 = wgpu::TextureDimension::D2;
            let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
            let view = |t: wgpu::Texture| t.create_view(&Default::default());
            self.sized = Some(Sized {
                scene,
                scale,
                march,
                colour: view(texture(device, "clouds march", quarter, d2, CLOUD_FORMAT, usage)),
                front: view(texture(device, "clouds front", quarter, d2, FRONT_FORMAT, usage)),
                shafts: view(texture(device, "clouds shafts", quarter, d2, SHAFT_FORMAT, usage)),
                history: [
                    view(texture(device, "clouds history", at, d2, CLOUD_FORMAT, usage)),
                    view(texture(device, "clouds history", at, d2, CLOUD_FORMAT, usage)),
                ],
                next: 0,
                prev: None,
                view: None,
                pairs: PairCache::new(),
            });
        }
        self.sized.as_mut().expect("sized above")
    }

    /// Takes the shaders saved in the overrides folder since the last frame
    /// ([`crate::native_reload`]): the passes' and the noise's, which is then
    /// made again. The history goes, as it holds the last shader's clouds.
    fn reload(&mut self, device: &wgpu::Device) {
        let hub = hot_render::global();
        let [render, make] = &mut self.watched;
        let (inputs, pair, casts) = (&self.inputs, &self.pair, &self.cast.layouts);
        let pipes = render.take(hub, render_module, |source| {
            gfx::program::validated_resource(device, || Pipes::new(device, inputs, pair, casts, source))
        });
        let makers = make.take(hub, make_module, |source| {
            gfx::program::validated_resource(device, || Makers::new(device, source))
        });
        if pipes.is_none() && makers.is_none() {
            return;
        }
        if let Some(pipes) = pipes {
            self.pipes = pipes;
        }
        if let Some(makers) = makers {
            self.make = makers;
            self.made = false;
        }
        self.forget();
    }

    /// Forgets the history: the next frame resolves from its own march alone
    /// (a cut, a map load).
    pub fn forget(&mut self) {
        if let Some(s) = self.sized.as_mut() {
            s.prev = None;
        }
    }

    /// Records the cloud passes over `scene` (the scene's colour, of
    /// `scene_size` texels), reading `depth` (the scene's W-buffer depth),
    /// for game view `view`'s `camera` drawing the texels `rect` (x, y,
    /// width, height), lit by `sun` ([`Sun`]) and the sky cube when it is
    /// drawn ([`Self::sky_cube`]). Makes the noise first if it is not made
    /// yet. The history holds while the same view is drawn at the same
    /// size. Returns the passes recorded.
    ///
    /// The frame's [`Params`] are copied into the one kept buffer ahead of
    /// the passes, in record order (`uploads`), so views drawn one after
    /// another each read their own; the groups are kept, the inputs by
    /// depth texture and sky cube and the pairs by history slot and scene colour, so a
    /// settled frame makes no buffer and no group
    /// (docs/engine/native-render/lighting/dynamic-gpu-memory.md).
    #[allow(clippy::too_many_arguments)]
    pub fn apply(
        &mut self,
        uploads: &mut gfx::ring::EncoderUploads<'_>,
        scene: &wgpu::TextureView,
        scene_size: (u32, u32),
        depth: &wgpu::Texture,
        view: u8,
        rect: [f32; 4],
        camera: &RenderCamera,
        look: &SkyClouds,
        sun: Sun,
        clock: Clock,
    ) -> u64 {
        if !depth.format().has_depth_aspect() || scene_size.0 == 0 || scene_size.1 == 0 {
            return 0;
        }
        // The composite's scissor, in whole texels.
        let x0 = (rect[0].floor().max(0.0) as u32).min(scene_size.0);
        let y0 = (rect[1].floor().max(0.0) as u32).min(scene_size.1);
        let x1 = ((rect[0] + rect[2]).ceil().max(0.0) as u32).min(scene_size.0);
        let y1 = ((rect[1] + rect[3]).ceil().max(0.0) as u32).min(scene_size.1);
        if x1 <= x0 || y1 <= y0 {
            return 0;
        }
        let device = uploads.device;
        self.reload(device);
        let mut passes = self.make_noise(&mut *uploads.encoder, device);
        self.sized(device, scene_size, march_scale(look, self.fast));
        let sized = self.sized.as_mut().expect("sized above");
        if sized.view != Some(view) {
            sized.prev = None;
            sized.view = Some(view);
        }
        // Where the sky faded a painted cloud layer this frame, the cover
        // fades in over the blend band as it fades out.
        let crossfade = sky_clouds::fading();
        let mut params = Params::new(look, camera, rect, sized.march, scene_size, sun, clock, sized.prev, crossfade);
        params.march[0] = sized.scale as f32;
        if (self.casting)() {
            params.shade = shade::Shade::of(look, camera.position, sun);
        }
        params.now = self.now;
        uploads.write(&self.params, 0, bytemuck::bytes_of(&params));
        let queue = uploads.queue;
        let encoder = &mut *uploads.encoder;
        let [shape, detail, weather] = &self.noise_views;
        // The sky cube once drawn, else no sky.
        let (sky_view, sky_stats) = match self.sky.as_ref().filter(|s| s.drawn) {
            Some(s) => (&s.view, &s.stats),
            None => (&self.no_sky.0, &self.no_sky.1),
        };
        // The painted layers once drawn, else none (zero numbers: the
        // procedural weather).
        let (paint_view, paint_stats) = match self.paint.as_ref().filter(|p| p.drawn) {
            Some(p) => (&p.view, &p.stats),
            None => (&self.no_sky.0, &self.no_sky.1),
        };
        let key = (depth.clone(), sky_view.clone(), paint_view.clone());
        let inputs = match self.inputs_groups.iter().find(|(k, _)| *k == key) {
            Some((_, (_, group))) => group.clone(),
            None => {
                let depth_only = depth.create_view(&wgpu::TextureViewDescriptor {
                    label: Some("clouds depth"),
                    aspect: wgpu::TextureAspect::DepthOnly,
                    ..Default::default()
                });
                let group = gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
                    label: Some("Clouds inputs"),
                    layout: &self.inputs,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: self.params.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.tile) },
                        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.edge) },
                        wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(shape) },
                        wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(detail) },
                        wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(weather) },
                        wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(&depth_only) },
                        wgpu::BindGroupEntry { binding: 7, resource: sky_stats.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 8, resource: wgpu::BindingResource::TextureView(sky_view) },
                        wgpu::BindGroupEntry { binding: 9, resource: wgpu::BindingResource::TextureView(paint_view) },
                        wgpu::BindGroupEntry { binding: 10, resource: paint_stats.as_entire_binding() },
                    ],
                });
                if self.inputs_groups.len() == INPUTS_GROUPS {
                    self.inputs_groups.remove(0);
                }
                self.inputs_groups.push((key, (depth_only, group.clone())));
                group
            }
        };
        // On the level alone: the clouds go over it.
        let within = [x0, y0, x1 - x0, y1 - y0];
        self.cast.draw(device, queue, encoder, &self.pipes.shade, &inputs, scene, within, params.shade);
        let pair = |a: &wgpu::TextureView, b: &wgpu::TextureView, front: &wgpu::TextureView, shafts: &wgpu::TextureView| {
            gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
                label: Some("Clouds pair"),
                layout: &self.pair,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(a) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(b) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(front) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(shafts) },
                ],
            })
        };
        let clear = wgpu::LoadOp::Clear(wgpu::Color::BLACK);
        let (next, last) = (sized.next, 1 - sized.next);
        // The four passes' pairs for this history slot: the march's holds
        // the scene's colour and the histories and the shafts, which it does
        // not write; the shafts' bindings 1 and 3 are not read and hold
        // textures that pass does not write; the composite's binding 1 is
        // not read and holds the other history, which no pass here writes.
        let key = (next, scene.clone());
        if !sized.pairs.kept(&key) {
            let groups = [
                pair(scene, &sized.history[last], &sized.history[next], &sized.shafts),
                pair(&sized.colour, &sized.history[last], &sized.front, &sized.shafts),
                pair(&sized.history[next], &sized.history[last], &sized.front, &sized.colour),
                pair(&sized.history[next], &sized.history[last], &sized.front, &sized.shafts),
            ];
            sized.pairs.get_or_make(key.clone(), || groups);
        }
        let [march_group, resolve_group, shafts_group, composite_group] = sized.pairs.get_or_make(key, || unreachable!("made above"));

        {
            let group = march_group;
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Clouds march"),
                color_attachments: &[attach(&sized.colour, clear), attach(&sized.front, clear)],
                depth_stencil_attachment: None,
                timestamp_writes: gfx::timing::pass_stamps("Clouds march").render(),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipes.march);
            pass.set_bind_group(0, &inputs, &[]);
            pass.set_bind_group(1, group, &[]);
            pass.draw(0..3, 0..1);
        }
        {
            let group = resolve_group;
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Clouds resolve"),
                color_attachments: &[attach(&sized.history[next], clear)],
                depth_stencil_attachment: None,
                timestamp_writes: gfx::timing::pass_stamps("Clouds resolve").render(),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipes.resolve);
            pass.set_bind_group(0, &inputs, &[]);
            pass.set_bind_group(1, group, &[]);
            pass.draw(0..3, 0..1);
        }
        {
            // The shafts' source into the march's colour, which the resolve
            // has read: under the composite's pair, which binds the new
            // history as `tex_a` and not the colour.
            let group = composite_group;
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Clouds shaft source"),
                color_attachments: &[attach(&sized.colour, clear)],
                depth_stencil_attachment: None,
                timestamp_writes: gfx::timing::pass_stamps("Clouds shaft source").render(),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipes.shaft_source);
            pass.set_bind_group(0, &inputs, &[]);
            pass.set_bind_group(1, group, &[]);
            pass.draw(0..3, 0..1);
        }
        {
            // The shafts' pair binds the source (the march's colour) as
            // `shaft_tex`.
            let group = shafts_group;
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Clouds shafts"),
                color_attachments: &[attach(&sized.shafts, clear)],
                depth_stencil_attachment: None,
                timestamp_writes: gfx::timing::pass_stamps("Clouds shafts").render(),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipes.shafts);
            pass.set_bind_group(0, &inputs, &[]);
            pass.set_bind_group(1, group, &[]);
            pass.draw(0..3, 0..1);
        }
        {
            let group = composite_group;
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Clouds composite"),
                color_attachments: &[attach(scene, wgpu::LoadOp::Load)],
                depth_stencil_attachment: None,
                timestamp_writes: gfx::timing::pass_stamps("Clouds composite").render(),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipes.composite);
            pass.set_bind_group(0, &inputs, &[]);
            pass.set_bind_group(1, group, &[]);
            pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
            pass.draw(0..3, 0..1);
        }
        sized.prev = Some(camera.view_projection());
        sized.next = last;
        passes += PASSES;
        passes
    }
}

#[cfg(test)]
mod tests {
    use super::light::*;
    use super::noise::*;
    use super::*;

    fn validate(source: &str) {
        let module = wgpu::naga::front::wgsl::parse_str(source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
        wgpu::naga::valid::Validator::new(wgpu::naga::valid::ValidationFlags::all(), wgpu::naga::valid::Capabilities::empty())
            .validate(&module)
            .unwrap();
    }

    /// Display interpolation draws each scene several times: the history
    /// slot flips every draw and the scene colour every scene. N draws
    /// build at most one set per (slot, colour), not one per draw.
    #[test]
    fn pair_groups_are_kept_per_slot_and_scene_colour() {
        for draws_per_scene in 1..=4usize {
            let mut cache = PairCache::<(usize, u32), u32>::new();
            let (mut next, mut scene) = (0usize, 0u32);
            for frame in 0..240usize {
                if frame % draws_per_scene == 0 {
                    scene ^= 1;
                }
                cache.get_or_make((next, scene), || 0);
                next = 1 - next;
            }
            assert!(cache.made <= PAIR_SETS as u64, "{draws_per_scene} draws a scene made {} sets in 240 draws", cache.made);
        }
    }

    #[test]
    fn pair_cache_drops_the_oldest_past_its_cap() {
        let mut cache = PairCache::<u32, u32>::new();
        for k in 0..PAIR_SETS as u32 + 1 {
            cache.get_or_make(k, || k);
        }
        assert_eq!(cache.entries.len(), PAIR_SETS);
        assert!(cache.entries.iter().all(|(k, _)| *k != 0));
    }

    #[test]
    fn both_modules_validate() {
        validate(&render_source());
        validate(&make_source());
        validate(sky_source());
        validate(paint_source());
    }

    #[test]
    fn retail_never_has_the_layer() {
        use crate::{RenderOptions, lighting::Lighting, options::Clouds as Row};
        let with = |lighting, clouds| drawn_with(&RenderOptions { lighting, clouds, ..Default::default() });
        assert!(!with(Lighting::Retail, Row::On));
        assert!(!with(Lighting::Retail, Row::Off));
        assert!(with(Lighting::Dynamic, Row::On));
        assert!(!with(Lighting::Dynamic, Row::Off));
        assert!(with(Lighting::Dynamic, Row::Fast) && !with(Lighting::Retail, Row::Fast));
    }

    /// The shader's lighting constants are the twin's.
    #[test]
    fn the_shader_constants_are_the_twins() {
        let source = render_source();
        let has = |line: String| assert!(source.contains(&line), "clouds.wgsl lacks `{line}`");
        has(format!("const MS_OCTAVES: i32 = {MS_OCTAVES};"));
        for (name, v) in [
            ("MS_ATTEN", MS_ATTEN),
            ("MS_ECC", MS_ECC),
            ("DEEP_SHARE", DEEP_SHARE),
            ("DEEP_LOSS", DEEP_LOSS),
            ("TOWER_LOSS", TOWER_LOSS),
            ("DECK_THIN", DECK_THIN),
            ("GATHER", GATHER),
            ("BASES", BASES),
            ("BASE_SHARE", BASE_SHARE),
            ("HANG", HANG),
            ("RAG", RAG),
            ("FRAY", FRAY),
            ("LEAN", LEAN),
            ("BANK_PUSH", BANK_PUSH),
            ("BANK_FINE", BANK_FINE),
            ("CELL_PUSH", CELL_PUSH),
            ("CELL_FINE", CELL_FINE),
            ("UPRIGHT", UPRIGHT),
            ("DECK_BODY", DECK_BODY),
            ("EXPOSURE", EXPOSURE),
            ("G_FORWARD", G_FORWARD),
            ("G_BACK", G_BACK),
            ("G_THROUGH", G_THROUGH),
            ("G_SPREAD", G_SPREAD),
            ("SPREAD_DEPTH", SPREAD_DEPTH),
            ("THROUGH", THROUGH),
            ("THROUGH_LOSS", THROUGH_LOSS),
            ("THROUGH_CAP", THROUGH_CAP),
            ("THROUGH_MOST", THROUGH_MOST),
            ("THROUGH_FOCUS", THROUGH_FOCUS),
            ("RIM_DEEP", RIM_DEEP),
            ("RIM_CRISP", RIM_CRISP),
            ("RIM_SOFT", RIM_SOFT),
            ("DETAIL_GAIN", DETAIL_GAIN),
            ("EDGE_REACH", EDGE_REACH),
            ("CIRRUS_BROAD", CIRRUS_BROAD),
            ("CIRRUS_BEND", CIRRUS_BEND),
            ("CIRRUS_HOOK", CIRRUS_HOOK),
            ("CIRRUS_LOW", CIRRUS_LOW),
            ("CIRRUS_HIGH", CIRRUS_HIGH),
            ("CIRRUS_VEIL", CIRRUS_VEIL),
            ("CIRRUS_STRANDS", CIRRUS_STRANDS),
            ("CIRRUS_ALPHA", CIRRUS_ALPHA),
            ("CIRRUS_SUN", CIRRUS_SUN),
            ("FOOT_STEP", FOOT_STEP),
            ("HAZE", HAZE),
            ("HAZE_REACH", HAZE_REACH),
            ("TONE_CAP", TONE_CAP),
            ("TONE_FLOOR", TONE_FLOOR),
            ("TONE_KNEE", TONE_KNEE),
            ("COVER_FADE_START", COVER_FADE_START),
            ("COVER_FADE_END", COVER_FADE_END),
            ("SKY_LEVEL", SKY_LEVEL),
            ("HOUR_LOW", HOUR_LOW),
            ("RAMP_LOW", RAMP_LOW),
            ("LIGHT_GROWTH", LIGHT_GROWTH),
            ("LIGHT_LOW", LIGHT_LOW),
            ("LARGE", LARGE),
            ("LARGE_LOW", LARGE_LOW),
            ("LARGE_HIGH", LARGE_HIGH),
            ("SHAPE_CURL", SHAPE_CURL),
            ("DETAIL_REACH", DETAIL_REACH),
            ("AMBIENT_PROBE", AMBIENT_PROBE),
            ("SKY_ATTEN", SKY_ATTEN),
            ("SKY_FLOOR", SKY_FLOOR),
            ("OWN_BASE", OWN_BASE),
            ("TOWER_ATTEN", TOWER_ATTEN),
            ("TOWER_FLOOR", TOWER_FLOOR),
            ("TOWER_BASE", TOWER_BASE),
            ("LOCAL_LEVEL", LOCAL_LEVEL),
            ("LOCAL_SKY", LOCAL_SKY),
            ("LOCAL_UP", LOCAL_UP),
            ("GROUND_LEVEL", GROUND_LEVEL),
            ("GROUND_UP", GROUND_UP),
            ("PAINT_CLEAR", PAINT_CLEAR),
            ("PAINT_LOW_TOP", PAINT_LOW_TOP),
            ("PAINT_MAX", PAINT_MAX),
            ("PAINT_BLUR", PAINT_BLUR),
            ("PAINT_EDGE", PAINT_EDGE),
            ("PAINT_PLATEAU_LOW", PAINT_PLATEAU_LOW),
            ("PAINT_PLATEAU_HIGH", PAINT_PLATEAU_HIGH),
            ("PAINT_BIN_TOP", PAINT_BIN_TOP),
            ("PAINT_MIN_SINE", PAINT_MIN_SINE),
            ("PAINT_GRAIN_FLOOR", PAINT_GRAIN_FLOOR),
            ("PAINT_GRAIN_SPAN", PAINT_GRAIN_SPAN),
        ] {
            has(format!("const {name}: f32 = {v:?};"));
        }
        has(format!("const LIGHT_STEPS: i32 = {LIGHT_STEPS};"));
        has(format!("const FINE_LIGHT: i32 = {FINE_LIGHT};"));
        has(format!("const OWN_WEATHER: i32 = {OWN_WEATHER};"));
        has(format!("const PAINT_BINS: u32 = {PAINT_BINS}u;"));
        let [x, y, z] = DITHER;
        has(format!("const DITHER: vec3f = vec3f({x:?}, {y:?}, {z:?});"));
        let [x, y, z] = LARGE_OFFSET;
        has(format!("const LARGE_OFFSET: vec3f = vec3f({x:?}, {y:?}, {z:?});"));
        let [x, y, z] = EDGE_OFFSET;
        has(format!("const EDGE_OFFSET: vec3f = vec3f({x:?}, {y:?}, {z:?});"));
        // The sky cube's numbers.
        let sky = sky_source();
        let has = |line: String| assert!(sky.contains(&line), "clouds_sky.wgsl lacks `{line}`");
        has(format!("const SKY_DIRS: u32 = {SKY_DIRS}u;"));
        for (name, v) in [("SKY_LEVEL", SKY_LEVEL), ("RING", RING), ("LOBE", LOBE), ("LOBE_FLOOR", LOBE_FLOOR), ("SUN_LOW", SUN_LOW), ("MIN_PEAK", MIN_PEAK)] {
            has(format!("const {name}: f32 = {v:?};"));
        }
        assert_eq!(super::SKY_STATS_BYTES, 4 * 16, "four vectors");
        // The paint cube's numbers.
        let paint = paint_source();
        let has = |line: String| assert!(paint.contains(&line), "clouds_paint.wgsl lacks `{line}`");
        has(format!("const PAINT_DIRS: u32 = {PAINT_DIRS}u;"));
        for (name, v) in [
            ("PAINT_STATS_LEVEL", PAINT_STATS_LEVEL),
            ("PAINT_HIST_LEVEL", PAINT_HIST_LEVEL),
            ("PAINT_BIN_TOP", PAINT_BIN_TOP),
            ("PAINT_LOW", PAINT_LOW),
            ("PAINT_CLOUDY", PAINT_CLOUDY),
        ] {
            has(format!("const {name}: f32 = {v:?};"));
        }
        has(format!("const PAINT_BINS: u32 = {PAINT_BINS}u;"));
        assert!(paint.contains("cdf: array<vec4f, 8>,") && render_source().contains("cdf: array<vec4f, 8>,"), "the histogram's eight vectors");
        assert_eq!(super::PAINT_STATS_BYTES, 9 * 16, "nine vectors");
        assert!(paint.contains("const GOLDEN_ANGLE: f32 = 2.39996323;"), "paint_dir's turn");
    }

    #[test]
    fn the_block_is_the_shaders_vectors() {
        assert_eq!(std::mem::size_of::<Params>(), 35 * 16);
    }

    /// A fine step through a full cloud takes at most `STEP_OD` of optical
    /// depth, so a cloud is a volume and not a card; a thin layer still
    /// gets `FINE_STEPS_ACROSS` steps across it.
    #[test]
    fn a_fine_step_keeps_a_full_clouds_depth_under_half() {
        // Every shipped tag source in content/sky.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/sky/tags");
        let mut n = 0;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if !path.to_string_lossy().ends_with(".clds.yaml") {
                continue;
            }
            n += 1;
            let text = std::fs::read_to_string(&path).unwrap();
            let look = sky_clouds::tag::read_source(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display())).0;
            let dt = fine_step(&look);
            let density = density_of(&look);
            assert!(dt * density <= STEP_OD + 1e-6, "{}: {dt} at density {density}", path.display());
            assert!(dt <= look.thickness / FINE_STEPS_ACROSS + 1e-6, "{}", path.display());
        }
        assert!(n >= 8, "{n} sources");
        let thin = SkyClouds { thickness: 28.0, density: 0.01, ..Default::default() };
        assert!((fine_step(&thin) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn the_hash_is_the_lowbias32_hash() {
        // Zero is lowbias32's fixed point; any other input spreads its bits.
        assert_eq!(hash_u32(0), 0);
        assert_ne!(hash_u32(1), hash_u32(2));
        let ones: u32 = (0..1024u32).map(|i| hash_u32(i).count_ones()).sum();
        let mean = ones as f32 / 1024.0;
        assert!((mean - 16.0).abs() < 0.5, "an even spread of bits: {mean}");
        assert!((0..1000).all(|i| (0.0..1.0).contains(&unit(hash_u32(i)))));
    }

    /// Every volume tiles: the value at a face is the value at the opposite
    /// one, so the repeat sampler shows no seam.
    #[test]
    fn the_noise_tiles_across_every_face() {
        for (x, y, z) in [(0.1, 0.37, 0.8), (0.55, 0.02, 0.31), (0.9, 0.6, 0.0)] {
            for cells in [2, 4, 8] {
                let a = worley([x, y, z], cells, 3);
                assert!((a - worley([x + 1.0, y, z], cells, 3)).abs() < 1e-4);
                assert!((a - worley([x, y + 1.0, z], cells, 3)).abs() < 1e-4);
                assert!((a - worley([x, y, z + 1.0], cells, 3)).abs() < 1e-4);
                let b = perlin([x, y, z], cells, 3);
                assert!((b - perlin([x - 1.0, y, z], cells, 3)).abs() < 1e-4);
                assert!((b - perlin([x, y, z + 1.0], cells, 3)).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn worley_is_one_at_a_feature_point_and_falls_away_from_it() {
        // The feature point of cell (1, 2, 3) of a 4-cell tile.
        let h = hash3([1, 2, 3], 9);
        let (h2, h3) = (hash_u32(h), hash_u32(hash_u32(h)));
        let at = [(1.0 + unit(h)) / 4.0, (2.0 + unit(h2)) / 4.0, (3.0 + unit(h3)) / 4.0];
        assert!((worley(at, 4, 9) - 1.0).abs() < 1e-5);
        let off = [at[0] + 0.02, at[1], at[2]];
        assert!(worley(off, 4, 9) < 1.0);
    }

    #[test]
    fn noise_stays_in_range_and_varies() {
        let mut seen = (f32::MAX, f32::MIN);
        for i in 0..200u32 {
            let p = [centre(i % 13, 13), centre(i % 7, 7), centre(i % 29, 29)];
            for v in [worley(p, 4, 1), perlin_fbm(p, 4, 4, 1), worley_fbm(p, 4, 2)] {
                assert!((0.0..=1.0).contains(&v), "{v}");
                seen = (seen.0.min(v), seen.1.max(v));
            }
            assert!(perlin(p, 4, 1).abs() <= 1.2);
            let s = shape_texel(p);
            assert!(s.iter().all(|v| (0.0..=1.0).contains(v)), "{s:?}");
        }
        assert!(seen.1 - seen.0 > 0.5, "the noise varies: {seen:?}");
    }

    #[test]
    fn gradient_noise_is_zero_on_the_lattice() {
        for (i, j, k) in [(0, 0, 0), (1, 2, 3), (3, 3, 1)] {
            assert!(perlin([i as f32 / 4.0, j as f32 / 4.0, k as f32 / 4.0], 4, 5).abs() < 1e-6);
        }
    }

    /// The sun's light through a cloud: the first octave is Beer's law
    /// under the full extinction, so a cloud shades itself (its base, the
    /// far side of its billows); the later octaves keep a deep cloud from
    /// going black; towards the sun it glows (the silver lining).
    #[test]
    fn the_sun_scatters_in_octaves_and_a_deep_cloud_is_dark_not_black() {
        let d0 = SkyClouds::default();
        let scatter = |d: f32, cos: f32| sun_scatter(d, cos, d0.multi, d0.silver, 1.0, 0.0);
        for cos in [-1.0, -0.3, 0.0, 0.6, 1.0] {
            let mut last = f32::MAX;
            for d in [0.0, 0.1, 0.5, 1.0, 3.0, 10.0, 40.0] {
                let e = scatter(d, cos);
                assert!(e > 0.0 && e <= last, "{d} {cos}: {e}");
                last = e;
            }
        }
        // A lit edge against a base under optical depth 6: well over three
        // times the light, so a thick cloud has a shadowed underside.
        assert!(scatter(0.2, -0.3) > 3.0 * scatter(6.0, -0.3));
        // Deep inside, the octaves carry far more than single scattering.
        assert!(scatter(8.0, 0.0) > 20.0 * beer(8.0) * phase_k(0.0, 1.0, d0.silver));
        assert!(scatter(0.0, 1.0) > 10.0 * scatter(0.0, 0.0), "the silver lining");
        // More multiple scattering lifts a thick cloud's body.
        assert!(sun_scatter(6.0, -0.3, 0.8, 0.5, 1.0, 0.0) > sun_scatter(6.0, -0.3, 0.5, 0.5, 1.0, 0.0));
        // The powder scales the single scattering alone: a sunlit edge keeps
        // the multiply scattered light.
        let bare = sun_scatter(0.0, -1.0, d0.multi, d0.silver, 0.0, 0.0);
        assert!(bare > 0.5 * scatter(0.0, -1.0), "{bare}");
        assert!(bare < scatter(0.0, -1.0));
    }

    /// A cloud before its lamp glows through: most by the lamp and at a thin
    /// edge, and over more of the sky the deeper it is.
    #[test]
    fn light_comes_through_a_cloud_from_behind() {
        let through = |d: f32, cos: f32| sun_through(d, cos, 0.5);
        for cos in [0.6, 0.9, 1.0] {
            assert!([0.0, 1.0, 5.0, 20.0, 60.0].windows(2).all(|w| through(w[1], cos) < through(w[0], cos)), "{cos}");
        }
        assert!(through(0.0, 1.0) > 30.0 * through(0.0, 0.0), "little of it to the side");
        assert!(through(10.0, 1.0) > 0.15 * through(0.0, 1.0), "a deep cloud still glows");
        let spread = |d: f32| through(d, 0.5) / through(d, 1.0);
        assert!(spread(40.0) > 3.0 * spread(0.0), "{} {}", spread(40.0), spread(0.0));
        assert_eq!(sun_through(1.0, 1.0, 0.0), 0.0, "none with no silver");
    }

    /// Under a dark sky a cloud may be as bright as the light through it by the
    /// lamp, and elsewhere as the sky allows.
    #[test]
    fn a_cloud_by_its_lamp_is_not_held_to_a_dark_sky() {
        assert!((lit_cap(0.1, 0.2, 1.0) - tone(0.6)).abs() < 1e-5);
        assert_eq!(lit_cap(0.1, 0.2, 0.0), 0.1);
        assert_eq!(lit_cap(0.1, 0.2, -1.0), 0.1);
        assert!((lit_cap(0.1, 10.0, 1.0) - THROUGH_MOST).abs() < 1e-5, "never white");
        assert!((lit_cap(0.9, 10.0, 1.0) - 0.9).abs() < 1e-5, "a bright sky's own cap stays");
        let beside = lit_cap(0.1, 0.2, 0.9);
        assert!(beside > 0.1 && beside < 0.2, "{beside}");
        // A cloud under a dim sky stores as bright as that sky, not black, and a
        // bright one keeps the tag's own gain.
        assert!((tone(0.01 * seen_as_sky(0.01, 1.0)) - 0.1).abs() < 1e-4);
        assert_eq!(seen_as_sky(0.25, 2.0), 2.0);
    }

    /// The light march spans the layer whatever its depth, its first
    /// samples short enough for a billow to shade itself.
    #[test]
    fn the_light_march_spans_the_layer_from_short_steps_to_long() {
        for thickness in [200.0, 650.0, 3600.0] {
            for up in [1.0, 0.7, 0.1, 0.0, -0.2] {
                let reach = light_reach(thickness, up);
                assert!(reach >= thickness && reach <= thickness / LIGHT_LOW + 1.0, "{thickness} {up}: {reach}");
                let samples = light_samples(reach);
                let total: f32 = samples.iter().map(|s| s.1).sum();
                assert!((total / reach - 1.0).abs() < 1e-3, "{total} of {reach}");
                assert!(samples[0].1 < 0.05 * reach, "a short first step: {}", samples[0].1);
                assert!(samples.windows(2).all(|w| w[1].0 > w[0].0 && w[1].1 > w[0].1));
            }
        }
    }

    #[test]
    fn the_powder_darkens_thin_edges_only_away_from_the_sun() {
        let amount = 0.3;
        assert_eq!(powder_dim(0.0, 0.0, 1.0, amount), 1.0, "towards the sun a thin edge is lit");
        for cos in [-1.0, 0.0, 0.5] {
            let edge = powder_dim(0.0, 0.0, cos, amount);
            assert!((edge - (1.0 - amount)).abs() < 1e-6, "45 degrees and more from it a bare edge loses the powder: {cos} {edge}");
        }
        assert!(powder_dim(0.0, 0.0, 0.85, amount) > 1.0 - amount && powder_dim(0.0, 0.0, 0.85, amount) < 1.0);
        assert!(powder_dim(0.05, 0.0, -1.0, amount) < powder_dim(0.8, 0.0, -1.0, amount), "a core is not darkened");
        assert!(powder_dim(0.8, 2.0, -1.0, amount) > 0.99);
        assert_eq!(powder_dim(0.0, 0.0, -1.0, 0.0), 1.0, "no powder");
        for (c, d, cos) in [(0.0, 0.0, 0.0), (1.0, 5.0, -1.0), (0.3, 0.1, 0.5)] {
            assert!((0.0..=1.0).contains(&powder_dim(c, d, cos, 1.0)));
        }
    }

    #[test]
    fn the_phase_integrates_to_isotropic_and_peaks_forward() {
        // The integral of a phase over the sphere is 1: of `phase_k` (over
        // isotropic) it is 4 pi, at every octave's eccentricity.
        let n = 20_000;
        for k in [1.0f32, 0.5, 0.25] {
            let (mut hg, mut ph) = (0.0f64, 0.0f64);
            for i in 0..n {
                let theta = (i as f64 + 0.5) / n as f64 * std::f64::consts::PI;
                let w = 2.0 * std::f64::consts::PI * theta.sin() * std::f64::consts::PI / n as f64;
                hg += f64::from(henyey_greenstein(theta.cos() as f32, 0.6)) * w;
                ph += f64::from(phase_k(theta.cos() as f32, k, 0.5)) * w;
            }
            assert!((hg - 1.0).abs() < 1e-3, "{hg}");
            assert!((ph / (4.0 * std::f64::consts::PI) - 1.0).abs() < 2e-3, "{k}: {ph}");
            assert!(phase_k(1.0, k, 0.5) > phase_k(0.0, k, 0.5) && phase_k(1.0, k, 0.5) > phase_k(-1.0, k, 0.5), "a forward lobe");
        }
        assert!(phase_k(-1.0, 1.0, 0.5) > 2.0 * phase_k(0.0, 1.0, 0.5), "and a back lobe");
        assert!(phase_k(1.0, 0.5, 0.5) < phase_k(1.0, 1.0, 0.5), "a later octave spreads wider");
        // The glow round the sun: single scattering straight towards it is
        // tens of times the light across it; more silver, more glow.
        assert!(phase_k(1.0, 1.0, 0.5) > 40.0 * phase_k(0.0, 1.0, 0.5), "{}", phase_k(1.0, 1.0, 0.5));
        assert!(phase_k(1.0, 1.0, 0.8) > phase_k(1.0, 1.0, 0.5));
    }

    /// The stored colour: a sunlit top near white, a shadowed base a dark
    /// grey, never past 1; far clouds take the haze.
    #[test]
    fn the_exposure_keeps_whites_and_dark_bases_and_the_haze_grows_with_distance() {
        assert_eq!(tone(0.0), 0.0);
        assert!(tone(2.5) > 0.85 && tone(2.5) < 1.0, "a lit top: {}", tone(2.5));
        assert!(tone(0.25) < 0.35, "a shadowed base: {}", tone(0.25));
        assert!(tone(50.0) <= 1.0 && tone(-1.0) == 0.0);
        assert_eq!(haze(0.0, 9000.0), 0.0);
        let top = crate::atmosphere::TINT_ELEVATIONS[2].to_radians().sin().sqrt();
        assert!((HOUR_LOW - top).abs() < 1e-6, "the low sky ends where the tint's does: {top}");
        assert!(haze(1000.0, 9000.0) < haze(5000.0, 9000.0) && haze(1e9, 9000.0) <= HAZE);
        assert!(haze(2500.0, 40_000.0) < 0.05, "a cloud overhead stays white: {}", haze(2500.0, 40_000.0));
    }

    /// The sun models a cloud under a bright sky and a dim one alike: from
    /// its lit face to optical depths of four, twelve and forty, each is
    /// plainly darker than the last, and none is black.
    #[test]
    fn a_clouds_shading_survives_the_exposure_and_the_cap() {
        let (multi, silver, cos, sky) = (0.7, 0.4, -0.3, 0.5);
        let white = white_of(1.0, sky, multi);
        for cap in [1.0, 0.55, 0.4] {
            let stored = |d: f32| {
                let l = tone(sun_scatter(d, cos, multi, silver, 1.0, 0.0) + sky * sky_occlusion(d, 0.0));
                toned_luma(l, cap, white)
            };
            let [face, four, twelve, forty] = [0.0, 4.0, 12.0, 40.0].map(stored);
            assert!(face <= cap, "{cap}: {face}");
            assert!(four < 0.95 * face && twelve < 0.8 * four && forty < 0.8 * twelve, "{cap}: {face} {four} {twelve} {forty}");
            assert!(forty < 0.6 * face && forty > 0.15 * face, "{cap}: {forty} of {face}");
        }
    }

    /// A heap at noon is one lit body: its middle keeps over three quarters
    /// of its lit face's stored luma and its base is a mid grey, brighter
    /// than the same depth of a bank, but still darker than its face.
    #[test]
    fn a_tower_is_lit_through_with_a_mid_grey_base() {
        let stored = |d: f32, tower: f32| tone(sun_scatter(d, -0.3, 0.7, 0.4, 1.0, tower) + 0.5 * sky_occlusion(d, tower));
        assert_eq!(stored(0.0, 1.0), stored(0.0, 0.0), "the lit face is the same");
        for d in [4.0, 12.0, 40.0] {
            assert!(stored(d, 1.0) > stored(d, 0.0), "{d}");
        }
        let (face, middle, base) = (stored(0.0, 1.0), stored(6.0, 1.0), stored(20.0, 1.0));
        assert!(middle > 0.75 * face && base > 0.5 * face && base < 0.8 * middle, "{face} {middle} {base}");
        assert!(ambient_share(0.0, 0.0, 0.6, 1.0) > ambient_share(0.0, 0.0, 0.6, 0.0));
    }

    /// Only a low sky warmed by the hour is a sunset: a sky as painted, an
    /// even dimming and a blue night have none of its light.
    #[test]
    fn a_sunset_is_a_low_sky_the_hour_warms() {
        for hour in [[1.0; 3], [0.4; 3], [0.05, 0.07, 0.12], [0.0; 3], [1.0, 0.97, 0.9]] {
            assert_eq!(sunset(hour), 0.0, "{hour:?}");
        }
        assert_eq!(sunset([0.75, 0.42, 0.26]), 1.0);
        let source = render_source();
        assert!(source.contains("return smoothstep(0.15, 0.5, (c.r - c.b) / max(c.r, 1e-4));"));
        assert!(source.contains("let c = cp.now_toward.rgb;"));
        // The glow on the clouds is the sunset's alone: no other hour has it.
        assert!(source.contains("hue_of(cp.now_toward.rgb), SUNSET_GLOW * side * sunset());"));
    }

    #[test]
    fn the_profile_has_a_flat_base_and_a_rounded_top() {
        for top in [0.4, 0.7, 1.0] {
            assert_eq!(height_gradient(0.0, top, 0.0, 0.0), 0.0);
            assert!(height_gradient(top, top, 0.0, 0.0).abs() < 1e-6);
            assert!(height_gradient(0.05, top, 0.0, 0.0) > 0.95, "full just above the base");
            let at = |h: f32| height_gradient(h * top, top, 0.0, 0.0);
            let (low, mid, high) = (at(0.1), at(0.6), at(0.9));
            assert!(low > mid && mid > high && high > 0.0, "narrowing to the top: {low} {mid} {high}");
        }
        assert!(cloud_top(1.0, 1.0) > cloud_top(0.5, 1.0) && cloud_top(0.5, 1.0) > cloud_top(0.0, 1.0));
        assert!(cloud_top(0.5, 1.0) > cloud_top(0.5, 0.0), "the weather's height lifts a top");
        let s = [0.8, 0.6, 0.5, 0.4];
        assert!(shape_cloud(s, 0.9, 0.6, 0.55, 0.0, 0.0) < shape_cloud(s, 0.9, 0.6, 0.2, 0.0, 0.0), "a cloud thins to its top");
    }

    /// A deck is a sheet with a billowing top: a soft base, full further up
    /// than a dome, mostly low (its top 20% of the layer at the weather's
    /// least height) and heaving up the layer's whole depth at its most,
    /// its lumps graded rather than balled.
    #[test]
    fn a_deck_is_a_sheet_with_a_soft_base() {
        assert!((deck_top(0.0) - 0.2).abs() < 1e-6 && (deck_top(1.0) - 1.0).abs() < 1e-6);
        assert!(deck_top(0.5) < 0.5, "most of a deck is low: {}", deck_top(0.5));
        let top = deck_top(1.0);
        let (deck, dome) = (|h: f32| height_gradient(h * top, top, 0.0, 1.0), |h: f32| height_gradient(h * top, top, 0.0, 0.0));
        assert!(deck(0.05) < 0.1 && dome(0.1) > 0.95, "a deck fades in from its base: {}", deck(0.05));
        assert!(deck(0.7) > dome(0.7) && deck(0.7) > 0.55, "full further up: {}", deck(0.7));
        assert!(height_gradient(top, top, 0.0, 1.0).abs() < 1e-6);
        // A faint shape texel is neither's; a middling one is some of both.
        assert_eq!((base_shape([0.0, 0.5, 0.5, 0.5], 0.0), base_shape([0.0, 0.5, 0.5, 0.5], 1.0)), (0.0, 0.0));
        let s = [0.4, 0.5, 0.5, 0.5];
        assert!(base_shape(s, 0.0) > 0.2 && base_shape(s, 1.0) > 0.2, "{} {}", base_shape(s, 0.0), base_shape(s, 1.0));
    }

    /// The larger shape sample scales the coverage between `LARGE_LOW` and
    /// `LARGE_HIGH`; the sky's light is shaded by the cloud above and the
    /// ground's bounce lifts a base, not a top.
    #[test]
    fn the_large_sample_varies_the_coverage_and_the_base_takes_the_bounce() {
        assert_eq!(large_scale([0.0; 4]), LARGE_LOW);
        assert_eq!(large_scale([1.0; 4]), LARGE_HIGH);
        assert!(large_scale([0.6; 4]) < large_scale([0.8; 4]));
        assert_eq!(sky_occlusion(0.0, 0.0), 1.0);
        assert!(sky_occlusion(8.0, 0.0) < 0.5 && sky_occlusion(4.0, 0.0) > sky_occlusion(8.0, 0.0));
        assert_eq!((bounce(0.0, 0.35), bounce(1.0, 0.35)), (0.35, 0.0));
        assert!(bounce(0.2, 0.35) > bounce(0.8, 0.35));
    }

    #[test]
    fn a_wisp_fades_in_from_its_base() {
        let top = 0.8;
        // Cumulus is near full a few percent up; a wisp is still faint there
        // and grows through the lower part of its cloud, with no cut edge.
        assert!(height_gradient(0.05, top, 0.0, 0.0) > 0.95);
        let at = |h: f32| height_gradient(h, top, 1.0, 0.0);
        assert!(at(0.05) < 0.2, "{}", at(0.05));
        assert!(at(0.02) < at(0.1) && at(0.1) < at(0.2) && at(0.2) < at(0.3), "rising through the base");
        assert!(at(0.3) > 0.7, "full by 40% of its cloud, less the dome: {}", at(0.3));
    }

    #[test]
    fn coverage_leaves_clear_sky_and_the_detail_eats_edges_only() {
        let s = [0.8, 0.6, 0.5, 0.4];
        assert_eq!(shape_cloud(s, 0.0, 0.6, 0.3, 0.0, 0.0), 0.0, "no coverage, no cloud");
        let (thin, thick) = (shape_cloud(s, 0.4, 0.6, 0.3, 0.0, 0.0), shape_cloud(s, 0.9, 0.6, 0.3, 0.0, 0.0));
        assert!(thick > thin && thin >= 0.0, "{thin} {thick}");
        assert_eq!(coverage(0.0, 1.0, 0.3), 0.0);
        assert_eq!(coverage(1.0, 1.0, 0.3), 1.0);
        assert_eq!(coverage(0.3, 0.5, 0.3), 0.0, "a third of the sky: the weather's middle is clear");
        assert!(coverage(0.3, 0.95, 0.3) > 0.9, "and its peaks are cloud");
        let (full, half) = ([1.0, 1.0, 1.0, 1.0], [0.5, 0.5, 0.5, 0.5]);
        for style in [0.0, 1.0] {
            assert!(erode(thick, full, 0.0, 1.0, style) < thick, "the detail eats the cloud");
            assert_eq!(erode(thick, [0.0, 0.0, 0.0, 0.0], 0.0, 1.0, style), thick);
            let lost = |c: f32| (c - erode(c, half, 0.0, 0.6, style)) / c;
            assert!(lost(0.2) > lost(0.8), "thin parts go first");
        }
        for style in [0.0, 0.5, 1.0] {
            assert_eq!(erode(1.0, full, 0.0, 1.0, style), 1.0, "a core keeps its shape");
        }
        // Cumulus erodes by the detail's billows, a wisp by its fibres.
        let billows = [1.0, 1.0, 1.0, 0.0];
        assert!(erode(0.8, billows, 0.0, 0.6, 0.0) < erode(0.8, billows, 0.0, 0.6, 1.0));
        // The density: solid from the softness in, so at 0.3 the eroded
        // edge is crisp and at 0.9 a soft shell; nothing where there is no
        // cloud.
        assert_eq!((soften(0.0, 0.3), soften(0.3, 0.3), soften(1.0, 0.3)), (0.0, 1.0, 1.0));
        assert!(soften(0.05, 0.3) < 0.25 && soften(0.05, 0.3) < soften(0.1, 0.3), "{}", soften(0.05, 0.3));
        assert!(soften(0.3, 0.9) < 0.5 && soften(0.9, 0.9) > 0.8, "a veil's shell thins over the whole cloud");
        assert_eq!(soften(1.2, 0.9), 1.0, "and a core is whole");
        assert!(soften(0.1, 0.9) < 0.002, "its rim ends in nothing: {}", soften(0.1, 0.9));
        for c in [0.1, 0.3, 0.6] {
            assert!(soften(c, 0.9) < soften(c, 0.3), "{c}: softer is thinner at the rim");
        }
        // The edge noise eats thin parts first, a base more than a top, and
        // leaves a core.
        let strands = [0.0, 0.0, 0.0, 1.0];
        assert!(edge_erode(0.3, strands, 0.0, 1.0) < 0.3);
        assert_eq!(edge_erode(1.0, strands, 0.0, 1.0), 1.0, "a core keeps its shape");
        assert!(edge_erode(0.6, strands, 0.0, 1.0) < edge_erode(0.6, strands, 1.0, 1.0), "a base frays more than a top");
        assert_eq!(edge_erode(0.3, strands, 0.0, 0.0), 0.3, "no edge erosion");
        let shed = |c: f32| (c - edge_erode(c, half, 0.5, 1.0)) / c;
        assert!(shed(0.2) > shed(0.8), "thin parts go first");
        // The thinning: a little coverage is a thin cloud, a full one solid.
        assert!(thinned(0.1, 1.0) < 0.1 && thinned(0.9, 1.0) > 0.99);
        assert_eq!(thinned(0.1, 0.0), 1.0, "no thinning");
        assert!((transmittance_floor(0.0) - 0.01).abs() < 1e-6 && transmittance_floor(1.0) <= 0.05, "a wispy mass is solid");
        // The cloud is a solid mass at its cores whatever the coverage.
        let core = [1.0, 0.0, 0.0, 0.0];
        assert!(shape_cloud(core, 0.4, 0.6, 0.2, 0.0, 0.0) > 0.95, "{}", shape_cloud(core, 0.4, 0.6, 0.2, 0.0, 0.0));
    }

    #[test]
    fn the_cloud_is_zero_outside_the_layer_and_dark_at_its_base() {
        let (w, s, d) = ([1.0, 0.5, 1.0, 1.0], [0.8, 0.6, 0.5, 0.4], [0.5, 0.5, 0.5, 1.0]);
        let layer = [0.6, 0.5, 0.4, 0.0, 0.0, 0.5, 0.3];
        // Larger samples of the most and the least cloud.
        let (big, small) = ([1.0, 0.5, 0.5, 0.5], [0.0, 0.5, 0.5, 0.5]);
        for h in [-0.5, -1e-3, 0.0, 1.0, 1.5] {
            assert_eq!(cloud(w, s, big, Some(d), layer, h), (0.0, 0.0), "{h}");
        }
        let (c, hn) = cloud(w, s, big, Some(d), layer, 0.3);
        assert!(c > 0.0 && hn > 0.0 && hn < 1.0, "{c} {hn}");
        assert!(cloud(w, s, small, Some(d), layer, 0.3).0 < c, "the larger sample thins it");
        assert_eq!(cloud([0.0, 0.5, 1.0, 1.0], s, big, Some(d), layer, 0.3).0, 0.0, "clear weather");
        // A deck's weather: its broad field (a) is cloud though the cells
        // (r) are clear; with no deck the same weather is clear sky.
        let sheet_only = [0.0, 0.5, 1.0, 1.0];
        let decked = [0.6, 0.5, 0.4, 0.0, 1.0, 0.5, 0.3];
        assert!(cloud(sheet_only, s, big, Some(d), decked, 0.15).0 > 0.0);
        // The sky's light: dimmer low in the layer and at a cloud's base.
        assert!(ambient_share(0.05, 0.05, 0.4, 0.0) < 0.5 * ambient_share(0.9, 0.9, 0.4, 0.0), "a base is dark");
        assert!((ambient_share(1.0, 1.0, 0.4, 0.0) - 1.0).abs() < 1e-6);
        for (hl, hn) in [(0.0, 0.0), (1.0, 1.0), (0.5, 0.3), (-1.0, 2.0)] {
            assert!((0.0..=1.0).contains(&ambient_share(hl, hn, 0.4, 0.0)));
        }
    }

    /// Delta Halo's bellies are a soft grey-blue a little darker than its
    /// lit tops, never heavy: at the layer's base and its own a cloud keeps
    /// between a quarter and a half of the sky's light, the bounce lifts it
    /// further, a full cloud above leaves over 40% of it, and the top takes
    /// between two and four times the belly's share (fair-weather
    /// cumulus's contrast).
    #[test]
    fn a_belly_is_a_soft_grey_not_heavy() {
        let delta = sky_clouds::tag::read_source(include_str!("../../../../content/sky/tags/delta.clds.yaml")).unwrap().0;
        let belly = ambient_share(0.0, 0.0, delta.ambient_bottom, 0.0);
        assert!((0.25..=0.5).contains(&belly), "{belly}");
        assert!(bounce(0.0, delta.bounce) > 0.2 && bounce(1.0, delta.bounce) == 0.0);
        // Under a thin cloud most of the sky's light is left; under a full
        // one most of it is gone, never all.
        assert!(sky_occlusion(1.2, 0.0) > 0.75, "{}", sky_occlusion(1.2, 0.0));
        let full = density_of(&delta) * delta.thickness * FULL_COLUMN;
        assert!(sky_occlusion(full, 0.0) < 0.3, "{full}: {}", sky_occlusion(full, 0.0));
        assert!(sky_occlusion(20.0, 0.0) < 0.25 && sky_occlusion(1e3, 0.0) >= SKY_FLOOR);
        assert_eq!(sky_occlusion(0.0, 0.0), 1.0);
        let top = ambient_share(1.0, 1.0, delta.ambient_bottom, 0.0);
        assert!(top > 2.0 * belly && top < 4.0 * belly, "{top} {belly}");
    }

    /// `look`'s columns over a weather tile, `n` a side: the share with no
    /// cloud and the mean optical depth.
    fn sky(look: &SkyClouds, n: u32) -> (f32, f32) {
        let (mut clear, mut depth) = (0, 0.0);
        for j in 0..n {
            for i in 0..n {
                let xy = [centre(i, n) * look.weather_size, centre(j, n) * look.weather_size];
                let (peak, d) = column(look, xy, 8, weather_texel, shape_texel, detail_texel);
                clear += u32::from(peak < 0.01);
                depth += d;
            }
        }
        let all = (n * n) as f32;
        (clear as f32 / all, depth / all)
    }

    /// The items over skies with painted cloud layers: Coagulation's,
    /// Zanzibar's, Headlong's, Burial Mounds' and Containment's.
    fn masked() -> [(&'static str, SkyClouds); 5] {
        let parse = |text: &str| sky_clouds::tag::read_source(text).unwrap().0;
        [
            ("multiplayer", parse(include_str!("../../../../content/sky/tags/multiplayer.clds.yaml"))),
            ("zanzibar", parse(include_str!("../../../../content/sky/tags/zanzibar.clds.yaml"))),
            ("headlong", parse(include_str!("../../../../content/sky/tags/headlong.clds.yaml"))),
            ("burial_mounds", parse(include_str!("../../../../content/sky/tags/burial_mounds.clds.yaml"))),
            ("containment", parse(include_str!("../../../../content/sky/tags/containment.clds.yaml"))),
        ]
    }

    /// Halo 3's item: Valhalla's.
    fn valhalla() -> SkyClouds {
        sky_clouds::tag::read_source(include_str!("../../../../content/sky/tags/valhalla.clds.yaml")).unwrap().0
    }

    /// Every Halo 2 item over a play space: the five over painted layers, Delta Halo's
    /// and Outskirts'.
    fn sheets() -> Vec<(&'static str, SkyClouds)> {
        let parse = |text: &str| sky_clouds::tag::read_source(text).unwrap().0;
        let mut all = masked().to_vec();
        all.push(("delta", parse(include_str!("../../../../content/sky/tags/delta.clds.yaml"))));
        all.push(("earth", parse(include_str!("../../../../content/sky/tags/earth.clds.yaml"))));
        all
    }

    /// Every Halo 2 item's weather, and Valhalla's cumulus, leave gaps: over
    /// 30% of the columns have no cloud (the GPU test holds the same on the
    /// GPU's textures), and a cloudy column's mean optical depth is under
    /// the fullest column's. They are read at 48 columns a side, as there: at
    /// 24 a share is good to 0.02 only, and Outskirts' is 0.31. A deep slab of
    /// heaped bodies covers about half the sky whatever its share of deck.
    #[test]
    fn decks_and_towers_leave_gaps() {
        let mut all = sheets();
        all.push(("valhalla", valhalla()));
        for (name, look) in all {
            let (clear, depth) = sky(&look, 48);
            assert!(clear > 0.3 && clear < 0.97, "{name}: clear share {clear}");
            assert!(depth > 0.0, "{name}");
            let cloudy = depth / (1.0 - clear);
            let full = density_of(&look) * look.thickness * FULL_COLUMN;
            assert!(cloudy < full, "{name}: a cloudy column's mean {cloudy} under the full column's {full}");
        }
        // Heaped bodies in a deep slab, from towers to a deck.
        let deck = SkyClouds {
            coverage: 0.65,
            deck: 0.5,
            altitude: 700.0,
            thickness: 1430.0,
            density: 0.0392,
            wind: [4.0, -2.4],
            detail: 1.0,
            cloud_type: 0.65,
            style: 0.55,
            stretch: 2.0,
            curl: 1.0,
            shape_size: 3000.0,
            detail_size: 450.0,
            weather_size: 32000.0,
            streak: 4.2,
            thin: 0.6,
            ..Default::default()
        };
        for share in [0.0, 0.5, 1.0] {
            let (clear, depth) = sky(&SkyClouds { deck: share, ..deck }, 24);
            assert!(clear > 0.4 && clear < 0.7, "deck {share}: clear share {clear}");
            assert!(depth > 3.0 && depth < 6.0, "deck {share}: mean depth {depth}");
        }
    }

    /// A full deck column's profile integrates to `FULL_COLUMN`, so an item's
    /// `opacity` is the opacity of its fullest column; with none, the
    /// `density` is the march's.
    #[test]
    fn the_opacity_sets_a_full_columns_depth() {
        let n = 4000;
        let integral: f32 = (0..n).map(|i| height_gradient((i as f32 + 0.5) / n as f32, 1.0, 0.5, 1.0)).sum::<f32>() / n as f32;
        assert!((integral - FULL_COLUMN).abs() < 0.005, "{integral}");
        let look = SkyClouds { opacity: 0.6, thickness: 400.0, ..Default::default() };
        let tau = density_of(&look) * look.thickness * FULL_COLUMN;
        assert!((1.0 - (-tau).exp() - 0.6).abs() < 1e-4, "{tau}");
        assert_eq!(density_of(&SkyClouds::default()), SkyClouds::default().density, "no opacity: the density");
        let p = Params::new(&look, &camera(), [0.0; 4], (1, 1), (2, 2), Sun::Fallback([0.0, 0.0, 1.0]), Clock::default(), None, false);
        assert_eq!(p.layer[3], density_of(&look), "the march runs at it");
    }

    /// The paint grade: the ramp runs shadow, middle, lit; the squeeze
    /// pulls a luma towards the middle and keeps the hue; the sun side
    /// warms the lit tone and the far side cools the shadow tone.
    #[test]
    fn the_grade_ramps_the_painted_tones_and_squeezes_the_light() {
        let coag = sky_clouds::tag::read_source(include_str!("../../../../content/sky/tags/multiplayer.clds.yaml")).unwrap().0;
        let (shadow, mid, lit) = (coag.shadow_tone, coag.mid_tone, coag.lit_tone);
        assert_eq!(ramp(0.0, shadow, mid, lit), shadow);
        assert_eq!(ramp(0.5, shadow, mid, lit), mid);
        assert_eq!(ramp(1.0, shadow, mid, lit), lit);
        assert!(luma3(ramp(0.25, shadow, mid, lit)) < luma3(ramp(0.75, shadow, mid, lit)));
        assert_eq!((ramp_at(0.0), ramp_at(RAMP_LOW), ramp_at(1.0)), (0.0, 0.0, 1.0));
        assert!(ramp_at(0.6) > ramp_at(0.5));
        // The squeeze: 1 leaves the colour, 0 is the middle's luma, the
        // hue kept.
        let c = [0.9, 0.6, 0.3];
        assert_eq!(squeeze(c, 0.5, 1.0).map(|v| (v * 1e4).round()), c.map(|v| (v * 1e4).round()));
        assert!((luma3(squeeze(c, 0.5, 0.0)) - 0.5).abs() < 1e-5);
        let half = squeeze(c, 0.5, 0.4);
        assert!((half[0] / half[2] - 3.0).abs() < 1e-4, "the hue kept: {half:?}");
        assert!((luma3(half) - 0.5).abs() < (luma3(c) - 0.5).abs());
        // The sides: a warm glow on the lit tone towards the sun, a cool
        // sky on the shadow tone away from it.
        assert_eq!((sun_side(1.0), sun_side(-1.0), sun_side(0.0)), (1.0, 0.0, 0.5));
        let warm = hue_of([1.0, 0.7, 0.4]);
        assert!((luma3(warm) - 1.0).abs() < 1e-5);
        let warmed = tinted(lit, warm, 0.6);
        assert!(warmed[0] > lit[0] && warmed[2] < lit[2], "{warmed:?}");
        assert_eq!(tinted(lit, warm, 0.0), lit);
        assert_eq!(hue_of([0.0; 3]), [1.0; 3]);
        for v in tinted([0.95; 3], [3.0, 0.2, 0.2], 1.0) {
            assert!((0.0..=1.0).contains(&v));
        }
    }

    /// Halo 2's items are full clouds in its painted layers' place
    /// (clouds.md, "The Halo 2 clouds"): a base above the play space; a
    /// shape of their own and no painted mask; solid through a full column;
    /// a shape tile 1 to 5 times the slab's depth and a detail under a
    /// quarter of it; lit by the sun and the sky alone (no grade, no
    /// squeeze), and from below by the horizon; reaching down to the haze
    /// (the coverage's end under 12 degrees of elevation); a sheet of cirrus
    /// above; marched at half size. The ones over painted layers keep the
    /// measured tones, darkest to brightest; Headlong alone keeps its
    /// painted mist, low in the sky.
    #[test]
    fn the_halo_2_items_are_full_clouds_of_their_own_shape() {
        for (name, look) in sheets() {
            assert!(look.altitude >= 800.0 && look.thickness >= 0.2 * look.altitude, "{name}");
            assert_eq!((look.paint_shape, look.opacity), (0.0, 0.0), "{name}: its own shape and density");
            let full = density_of(&look) * look.thickness * FULL_COLUMN;
            assert!(full > 4.0, "{name}: solid at the core, {full}");
            let body = look.shape_size / look.thickness;
            assert!((1.0..=5.0).contains(&body), "{name}: {body}");
            assert!(look.detail_size <= 0.25 * look.shape_size, "{name}");
            assert!((0.3..=0.7).contains(&look.softness), "{name}");
            assert_eq!((look.paint, look.contrast, look.side), (0.0, 1.0, 0.0), "{name}: the light's colour, no grade");
            assert!((0.5..=0.8).contains(&look.multi) && look.silver >= 0.3 && look.powder == 0.0, "{name}");
            assert!(look.bounce >= 0.6 && look.sky_strength <= 2.5 && look.sun_strength >= 0.6, "{name}");
            assert!(!look.full_res, "{name}");
            // The coverage ends `COVER_FADE_END` of the reach across the
            // ground: its elevation from under the base.
            let end = (look.altitude / (COVER_FADE_END * look.max_distance)).atan().to_degrees();
            assert!(end < 12.0 && look.horizon_fade_deg <= 6.0, "{name}: down to the haze, {end}");
            assert!(look.cirrus > 0.0 && look.cirrus_altitude > look.altitude + look.thickness, "{name}: a second layer");
            assert_eq!(look.keep_painted, name == "headlong", "{name}");
        }
        for (name, look) in masked() {
            assert!(!look.keep_painted || look.blend_high_deg <= 12.0, "{name}: low in the sky");
            assert!(luma3(look.shadow_tone) < luma3(look.mid_tone) && luma3(look.mid_tone) < luma3(look.lit_tone), "{name}");
        }
    }

    /// A towering layer has the whole upward factor and a low, long or flat
    /// one none, and the shader works it out alike. Coagulation's layer
    /// (`multiplayer`) is the one shipped layer of towers; the rest, and a
    /// shallow bank, are read as they lie.
    #[test]
    fn towers_go_by_faster_upwards_and_banks_do_not() {
        for (name, look) in sheets() {
            let want = if name == "multiplayer" { UPRIGHT } else { 1.0 };
            assert_eq!(upright(&look), want, "{name}");
        }
        let tower = SkyClouds { thickness: 1400.0, shape_size: 3000.0, cloud_type: 0.55, stretch: 1.2, ..Default::default() };
        assert_eq!((towering(&tower), upright(&tower)), (1.0, UPRIGHT));
        let shallow = SkyClouds { thickness: 500.0, shape_size: 2500.0, cloud_type: 0.25, stretch: 3.0, ..Default::default() };
        for bank in [
            shallow,
            SkyClouds { thickness: 1000.0, ..tower },
            SkyClouds { cloud_type: 0.5, ..tower },
            SkyClouds { stretch: 1.8, ..tower },
        ] {
            assert_eq!((towering(&bank), upright(&bank)), (0.0, 1.0), "{bank:?}");
        }
        let between = towering(&SkyClouds { stretch: 1.5, ..tower });
        assert!(between > 0.4 && between < 0.6, "{between}");
        let point = Point { cover: 1.0, flat: 0.0, top: 0.5, h: 0.4, hn: 0.8, hangs: 1.0, closed: 0.0 };
        assert!((point.read_at(UPRIGHT) - UPRIGHT * point.read_at(1.0)).abs() < 1e-6);
        assert!((Point { flat: 1.0, ..point }.read_at(UPRIGHT) - 0.4).abs() < 1e-6, "a deck is read as it lies");
        // The shader's are the same steps of the block's same numbers.
        let source = render_source();
        for line in [
            "let deep = smoothstep(0.35, 0.45, (cp.layer.y - cp.layer.x) * cp.scale.x);",
            "let heaped = smoothstep(0.5, 0.55, cp.sun_light.w);",
            "return deep * heaped * (1.0 - smoothstep(1.25, 1.75, cp.ray0.w));",
            "mix(footed(hn) * mix(1.0, UPRIGHT, towering()), hn, wc.z)",
            "mix(BANK_FINE, CELL_FINE, towering())",
            "mix(BANK_PUSH, CELL_PUSH, towering())",
        ] {
            assert!(source.contains(line), "clouds.wgsl lacks `{line}`");
        }
    }

    /// Halo 3's item is its sky's cumulus with depth (clouds.md, "The Halo
    /// 3 cumulus"): mostly towers of heaped cloud types, not a deck; a slab
    /// over half its base's height deep; bodies about the slab's depth
    /// across; a core that is solid; modelled
    /// by the sun (a shaded core and crevices, a lit rim) with the sky's
    /// light for the rest and no grade; a reach short enough for the haze
    /// to take the far bodies; hazy wisps above; no painted mask.
    #[test]
    fn the_halo_3_item_is_heaped_cumulus_in_the_haze() {
        let look = valhalla();
        assert!(look.deck <= 0.3 && look.cloud_type >= 0.5 && look.style <= 0.3, "towers of billows");
        assert!(look.thickness >= 0.5 * look.altitude && look.thickness <= 1.5 * look.altitude);
        let body = look.shape_size / look.thickness;
        assert!((1.0..=3.0).contains(&body), "{body}");
        assert!(look.opacity >= 0.9 && (0.3..=0.6).contains(&look.softness));
        assert!(look.multi <= 0.6 && look.powder > 0.0 && look.silver >= 0.4 && look.sun_strength >= 0.8);
        assert_eq!((look.paint, look.contrast, look.paint_shape), (0.0, 1.0, 0.0));
        assert!(look.max_distance <= 20.0 * look.altitude && look.horizon_fade_deg <= 6.0, "in the haze");
        assert!(look.cirrus > 0.0 && look.cirrus_altitude > look.altitude + look.thickness);
        assert!(!look.full_res);
    }

    /// The painted mask: with no weight the weather is the procedural
    /// one's; at full weight the painted cover is the coverage whatever the
    /// weather's fields, the towers are gone and the cloud is a deck by the
    /// item's `deck`; where the painting has none there is no cloud; and
    /// the sheet's cover follows the painting's between.
    #[test]
    fn the_painted_mask_places_the_sheet() {
        let fields = [[0.9, 0.3, 0.6, 0.1], [0.1, 0.7, 0.2, 0.9], [0.5, 0.5, 0.5, 0.5], [1.0, 1.0, 1.0, 1.0], [0.0; 4]];
        for w in fields {
            for (layer, deck) in [(0.35, 1.0), (0.6, 0.3), (0.2, 0.0)] {
                assert_eq!(masked_weather(layer, deck, 0.4, w, [0.7, 0.0]), weather_cloud(layer, deck, 0.4, w), "no weight");
                let [cover, top, flat] = masked_weather(layer, deck, 0.4, w, [0.7, 1.0]);
                assert!((cover - 0.7).abs() < 1e-6, "{w:?}: the painted cover, {cover}");
                assert!(top > 0.0 && top <= 1.0);
                // No towers: how much of a deck it is follows the cover alone.
                assert!((flat - deck * (1.0 - smoothstep(-0.2, 0.2, -0.7))).abs() < 1e-6, "{flat}");
                assert_eq!(masked_weather(layer, deck, 0.4, w, [0.0, 1.0])[0], 0.0, "{w:?}: no painting, no cloud");
                let half = masked_weather(layer, deck, 0.4, w, [0.7, 0.5])[0];
                let free = weather_cloud(layer, deck, 0.4, w)[0];
                assert!(half >= 0.35 - 1e-6 && half <= free.max(0.7) + 1e-6, "{half} between");
            }
        }
        // The sheet's top under the mask: all of its own where the
        // painting is full, lower where it is thin, by the item's height.
        assert!(paint_top(0.05, 1.0) < 0.5 && paint_top(0.8, 1.0) == 1.0);
        assert_eq!(paint_top(0.05, 0.0), 1.0, "no follow");
        assert!(paint_top(0.1, 0.6) < paint_top(0.3, 0.6));
    }

    /// The sky's own light about a cloud: no share is the mean, a full
    /// share the cube's texel there as light (the display value squared),
    /// half is half way; so a cloud by a warm glow takes warmer light than
    /// the hemisphere's mean and one in the dark sky opposite cooler.
    #[test]
    fn a_cloud_takes_the_light_of_the_sky_about_it() {
        let mean = [0.10, 0.12, 0.20];
        let glow = [0.8, 0.6, 0.4];
        assert_eq!(local_light(mean, glow, 0.0), mean);
        let all = local_light(mean, glow, 1.0);
        for k in 0..3 {
            assert!((all[k] - glow[k] * glow[k]).abs() < 1e-6);
        }
        let half = local_light(mean, glow, LOCAL_SKY);
        for k in 0..3 {
            assert!((half[k] - 0.5 * (mean[k] + glow[k] * glow[k])).abs() < 1e-6);
        }
        assert!(half[0] / half[2] > mean[0] / mean[2], "warmer by the glow");
        let dark = local_light(mean, [0.2, 0.22, 0.4], LOCAL_SKY);
        assert!(dark[0] / dark[2] < half[0] / half[2], "cooler across the sky");
        assert_eq!(local_light(mean, glow, 2.0), all, "the share is held to 1");
    }

    /// The painted cover by rank in its painting: the median is the item's
    /// mean; most of the ranks sit on the plateau near it; the faintest
    /// clear share is clear and the brightest share full; it rises with
    /// the rank; with no spread every cloud is the mean but its faint rim.
    /// The painting's fine texture carves the value; a typical cloud's
    /// value is 1.
    #[test]
    fn the_painted_value_maps_to_mostly_translucent_patches() {
        let (mean, spread, clear, opaque) = (0.3, 1.0, 0.1, 0.05);
        let opacity = |f: f32| paint_opacity(f, mean, spread, clear, opaque);
        assert!((opacity(0.5) - mean).abs() < 1e-5, "the median is the mean: {}", opacity(0.5));
        assert_eq!(opacity(0.05), 0.0, "the clear share");
        assert_eq!(opacity(0.99), PAINT_MAX, "the opaque share");
        let mut last = 0.0;
        let mut near = 0;
        for i in 0..=1000 {
            let a = opacity(i as f32 / 1000.0);
            assert!(a >= last - 1e-6, "rises with the rank at {i}");
            last = a;
            if (0.15..=0.45).contains(&a) {
                near += 1;
            }
        }
        assert!(near > 600, "mostly about 70% see-through: {near} of 1001");
        for f in [0.3, 0.5, 0.95] {
            assert!((paint_opacity(f, mean, 0.0, clear, opaque) - mean).abs() < 1e-5, "no spread: the mean at {f}");
        }
        // A painting whose values sit evenly over 0 to PAINT_BIN_TOP of
        // the typical cloud ranks a value by its share of the range.
        let even: [f32; PAINT_BINS] = std::array::from_fn(|b| (b + 1) as f32 / PAINT_BINS as f32);
        assert!((paint_rank(0.5 * PAINT_BIN_TOP, &even) - 0.5).abs() < 1e-5);
        assert_eq!(paint_rank(0.0, &even), 0.0);
        assert_eq!(paint_rank(9.0, &even), 1.0);
        // A painting whose every cloud is one value: the rank leaps there.
        let one: [f32; PAINT_BINS] = std::array::from_fn(|b| if b >= paint_bin(1.0) { 1.0 } else { 0.0 });
        assert!(paint_rank(0.5, &one) == 0.0 && paint_rank(2.0, &one) == 1.0);
        let look = SkyClouds { paint_mean: mean, paint_spread: spread, ..Default::default() };
        assert_eq!(paint_alpha(PAINT_CLEAR, &even, &look), 0.0, "clear sky stays clear");
        assert!((paint_alpha(0.5 * PAINT_BIN_TOP, &even, &look) - mean).abs() < 1e-4);
        assert!((paint_value(0.2, 0.2, 0.2, 1.0, 0.5) - 1.0).abs() < 1e-6, "a typical cloud is 1");
        assert!(paint_value(0.2, 0.3, 0.2, 1.0, 0.5) < 1.0, "a texel darker than round it is carved");
        assert!(paint_value(0.2, 0.1, 0.2, 1.0, 0.5) > 1.0);
        assert_eq!(paint_value(0.0, 0.1, 0.2, 1.0, 0.5), 0.0);
        assert!((paint_value(0.2, 0.2, 0.2, 2.0, 0.5) - 2.0).abs() < 1e-6, "the gain");
    }

    /// The mask's density scale: a ray from the map's origin at elevation
    /// sine `up` crosses `1 / up` of the slab, so at slant 1 its optical
    /// depth is the column's at every elevation; at slant 0 the slab's
    /// own; floored near the horizon.
    #[test]
    fn the_slant_holds_the_sheets_opacity_at_every_elevation() {
        for up in [1.0f32, 0.7, 0.4, 0.2, 0.1] {
            assert!((paint_slant(up, 1.0) / up - 1.0).abs() < 1e-6, "{up}");
            assert_eq!(paint_slant(up, 0.0), 1.0);
        }
        assert_eq!(paint_slant(0.0, 1.0), PAINT_MIN_SINE);
    }

    /// The paint cube's numbers: a painting over half the sky at 0.2 and
    /// clear sky elsewhere has its typical cloud at 0.2 over about half the
    /// sky; a sky with no painting holds none (the procedural weather
    /// stays).
    #[test]
    fn the_paint_cubes_numbers_find_the_typical_cloud() {
        let half = paint_stats(|d| if d[0] > 0.0 { [0.2; 3] } else { [0.0; 3] });
        assert!((half[0] - 0.2).abs() < 1e-4 && (half[1] - 0.5).abs() < 0.02 && half[3] == 1.0, "{half:?}");
        assert!((half[2] - 0.2).abs() < 1e-4);
        assert_eq!(paint_stats(|_| [0.0; 3]), [0.0, 0.0, 0.0, 0.0]);
        for i in [0, PAINT_DIRS / 2, PAINT_DIRS - 1] {
            let d = paint_dir(i);
            assert!(d[2] >= PAINT_LOW && ((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]) - 1.0).abs() < 1e-5, "{d:?}");
        }
    }

    /// The painting's histogram: a painting whose cloud is 0.1 over a
    /// quarter of the sky and 0.3 over another quarter ranks its faint
    /// half under the typical cloud and its bright half over it; the
    /// cumulative shares rise to 1; no painting is an even ramp.
    #[test]
    fn the_paint_cubes_histogram_ranks_the_painting() {
        let paint = |d: [f32; 3]| match (d[0] > 0.0, d[1] > 0.0) {
            (true, true) => [0.1; 3],
            (true, false) => [0.3; 3],
            _ => [0.0; 3],
        };
        let cdf = paint_cdf(paint, paint);
        let typical = paint_stats(paint)[0];
        assert!((typical - 0.2).abs() < 0.01, "{typical}");
        assert!((cdf[PAINT_BINS - 1] - 1.0).abs() < 1e-6);
        assert!(cdf.windows(2).all(|w| w[1] >= w[0]), "{cdf:?}");
        // Between the two values' bins: half the cloud is under.
        let faint = paint_rank(0.1 / typical + 0.12, &cdf);
        let bright = paint_rank(0.3 / typical - 0.15, &cdf);
        assert!((faint - 0.5).abs() < 0.05 && (bright - 0.5).abs() < 0.05, "{faint} {bright}");
        assert!(paint_rank(0.1 / typical - 0.12, &cdf) < 0.01, "under the faint half: none");
        assert!(paint_rank(0.3 / typical + 0.1, &cdf) > 0.99);
        let none = paint_cdf(|_| [0.0; 3], |_| [0.0; 3]);
        assert!((none[PAINT_BINS / 2 - 1] - 0.5).abs() < 1e-6, "an even ramp");
    }

    /// The paint scope nests and ends; a painted draw in the paint cube
    /// takes a band whose painted share is whole at every elevation; the
    /// block carries the painted mask's dials and the cube's texel angle.
    #[test]
    fn the_paint_scope_draws_the_painted_layers_whole() {
        assert!(!painting());
        {
            let _a = paint_scope();
            assert!(painting());
            {
                let _b = paint_scope();
                assert!(painting());
            }
            assert!(painting(), "the inner scope leaves the outer's");
        }
        assert!(!painting());
        for up in [-1.0, 0.0, 0.5, 1.0] {
            assert_eq!(sky_clouds::painted_share(PAINT_BAND, up), 1.0, "{up}");
        }
        let look = SkyClouds { paint_shape: 1.0, paint_gain: 1.5, paint_detail: 0.7, paint_height: 0.4, paint_mean: 0.3, paint_spread: 0.9, ..Default::default() };
        let p = Params::new(&look, &camera(), [0.0; 4], (1, 1), (2, 2), Sun::Fallback([0.0, 0.0, 1.0]), Clock::default(), None, false);
        assert_eq!(p.paint_map, [1.0, 1.5, 0.7, 0.4]);
        assert_eq!(p.paint_form[..2], [0.3, 0.9]);
        assert!((p.paint_form[2] - std::f32::consts::FRAC_PI_2 / PAINT_SIZE as f32).abs() < 1e-9);
        assert_eq!(p.paint_form[3], look.paint_slant);
        assert_eq!(p.paint_look, [look.paint_clear_share, look.paint_opaque_share, look.paint_grain, 0.0]);
    }

    /// A dusk sky: a dark indigo dome, a warm glow round azimuth `glow`
    /// low over the horizon, and a dark ground.
    fn dusk(glow: f32) -> impl Fn([f32; 3]) -> [f32; 3] {
        move |d: [f32; 3]| {
            if d[2] < -0.05 {
                return [0.07, 0.07, 0.1];
            }
            let toward = [glow.cos() * 0.96, glow.sin() * 0.96, 0.28];
            let c = (d[0] * toward[0] + d[1] * toward[1] + d[2] * toward[2]).max(0.0);
            let warm = c.powf(8.0);
            let dome = [0.2, 0.19, 0.32];
            [dome[0] + 0.55 * warm, dome[1] + 0.35 * warm, dome[2] + 0.15 * warm]
        }
    }

    /// The sky cube's numbers of a dusk sky: the sun at its glow, warm,
    /// above the horizon; the upper hemisphere's light about the dome's; the
    /// peak the glow's; a black cube holds no sky.
    #[test]
    fn the_sky_cubes_sun_is_its_glow_and_its_light_the_domes() {
        let glow = 2.0f32;
        let stats = sky_stats(dusk(glow));
        assert!(stats.valid);
        let az = stats.sun[1].atan2(stats.sun[0]);
        assert!((az - glow).abs() < 0.15, "the sun's azimuth {az} against the glow's {glow}");
        assert!(stats.sun[2] >= SUN_LOW - 1e-6 && stats.sun[2] < 0.6, "{:?}", stats.sun);
        assert!(stats.sun_hue[0] > stats.sun_hue[2], "a warm sun: {:?}", stats.sun_hue);
        let dome = [0.2f32 * 0.2, 0.19 * 0.19, 0.32 * 0.32];
        for k in 0..3 {
            assert!(stats.ambient[k] >= dome[k] && stats.ambient[k] < dome[k] * 3.0, "{:?} against {dome:?}", stats.ambient);
        }
        assert!(stats.peak > 0.5 && stats.mean < stats.peak);
        assert!(stats.bounce[0] > 0.0 && stats.bounce[2] > stats.bounce[1]);
        let black = sky_stats(|_| [0.0; 3]);
        assert!(!black.valid);
        assert_eq!(black.sun, [0.0, 0.0, 1.0], "no lobe: overhead");
        // A glow below the horizon still lights from above it.
        let low = sky_stats(|d| if d[2] < -0.04 && d[0] > 0.9 { [1.0; 3] } else { [0.2; 3] });
        assert!(low.sun[2] >= SUN_LOW - 1e-6, "{:?}", low.sun);
    }

    /// The tone cap holds a cloud under 3 times the painted sky behind it
    /// (at least the cube's peak) and leaves a dim one alone, rolling
    /// off only from 0.85 of the cap; the coverage ends before the reach.
    #[test]
    fn the_painted_sky_caps_and_ends_the_clouds() {
        let cap = 0.5;
        assert_eq!(capped_luma(0.1, cap), 0.1);
        assert_eq!(capped_luma(0.37, cap), 0.37, "untouched under the knee");
        assert!(capped_luma(10.0, cap) <= cap && capped_luma(10.0, cap) > 0.95 * cap);
        assert!(capped_luma(0.45, cap) > capped_luma(0.4, cap), "rising past the knee");
        // Delta's sky: 0.19 to 0.31 behind, a peak about 0.4. A lit top
        // against the dome may reach three times the sky; against the
        // darkest the peak's floor holds.
        assert!((tone_cap(0.24, 0.4) - 0.72).abs() < 1e-5);
        assert!((tone_cap(0.05, 0.4) - 0.4).abs() < 1e-5);
        assert!(capped_luma(0.33, tone_cap(0.24, 0.4)) == 0.33, "a lit belly is not dimmed by the cap");
        assert_eq!(distance_cover(0.0, 24000.0), 1.0);
        assert_eq!(distance_cover(COVER_FADE_START * 24000.0, 24000.0), 1.0);
        assert_eq!(distance_cover(COVER_FADE_END * 24000.0, 24000.0), 0.0);
        assert_eq!(distance_cover(24000.0, 24000.0), 0.0, "nothing at the reach: no lid");
    }

    /// The report's numbers are the buffer's floats in `SkyStats`'s order,
    /// and a heading reads as the items' `sun_azimuth_deg`.
    #[test]
    fn the_reported_numbers_are_the_buffers() {
        let f: [f32; 16] = std::array::from_fn(|i| i as f32);
        let s = SkyStats::from_floats(f);
        assert_eq!((s.ambient, s.peak, s.bounce, s.valid), ([0.0, 1.0, 2.0], 3.0, [4.0, 5.0, 6.0], true));
        assert_eq!((s.sun, s.sun_hue, s.mean), ([8.0, 9.0, 10.0], [12.0, 13.0, 14.0], 15.0));
        assert!(!SkyStats::from_floats([0.0; 16]).valid);
        let look = SkyClouds { sun_azimuth_deg: 285.0, sun_elevation_deg: 12.0, ..SkyClouds::default() };
        let (az, el) = degrees_of(look.fallback_sun());
        assert!((az - 285.0).abs() < 1e-3 && (el - 12.0).abs() < 1e-3, "{az} {el}");
        let stats = sky_stats(dusk(2.0));
        let (az, el) = stats.lobe_degrees();
        assert!((az - 2.0f32.to_degrees()).abs() < 9.0 && el >= 0.0, "{az} {el}");
    }

    #[test]
    fn a_ray_meets_the_slab_from_below_inside_and_above() {
        assert_eq!(slab(0.0, 1.0, 100.0, 160.0), Some((100.0, 160.0)));
        assert_eq!(slab(130.0, 1.0, 100.0, 160.0), Some((0.0, 30.0)), "from inside");
        assert_eq!(slab(200.0, -2.0, 100.0, 160.0), Some((20.0, 50.0)), "from above, looking down");
        assert_eq!(slab(0.0, -1.0, 100.0, 160.0), None, "looking away");
        assert_eq!(slab(0.0, 0.0, 100.0, 160.0), None, "level, below");
        assert_eq!(slab(120.0, 0.0, 100.0, 160.0), Some((0.0, f32::INFINITY)), "level, inside");
    }

    #[test]
    fn a_step_never_scatters_more_than_its_source() {
        for tr in [0.0, 0.3, 0.99, 1.0] {
            let s = step_scatter(2.0, tr);
            assert!((0.0..=2.0).contains(&s));
        }
        // Two half steps scatter what one whole one does, transmittance
        // carried between them.
        let (sigma, len, src) = (0.2f32, 3.0f32, 1.0f32);
        let whole = step_scatter(src, (-sigma * len).exp());
        let t1 = (-sigma * len / 2.0).exp();
        let halves = step_scatter(src, t1) + t1 * step_scatter(src, t1);
        assert!((whole - halves).abs() < 1e-5, "{whole} {halves}");
    }

    /// Both eyes look at a cloud 200 units away from 6.4 cm apart (0.021
    /// units): their rays differ by about 1e-4 radians, and the dither,
    /// keyed by the direction in cells of a march texel (about 1/900
    /// radians at 2560 by 1662 and 70 degrees), is the same for nearly
    /// every texel; neighbouring texels differ.
    #[test]
    fn the_eyes_share_the_dither() {
        const CONE: f32 = 1.0 / 900.0;
        let ahead = normalised([1.0, 0.2, 0.3]);
        let next = normalised([1.0, 0.2 + 1.5 * CONE, 0.3]);
        assert_ne!(dither(ahead, 0.0, CONE), dither(next, 0.0, CONE), "a texel over, another dither");
        let ipd = 0.064 / 3.048;
        let mut same = 0;
        let n = 2000;
        for i in 0..n {
            let a = i as f32 * 0.01;
            let target = [200.0 * a.cos(), 200.0 * a.sin(), 60.0 + (i % 17) as f32];
            let dir = |eye: [f32; 3]| normalised([target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]]);
            let (l, r) = (dir([0.0, -ipd / 2.0, 0.0]), dir([0.0, ipd / 2.0, 0.0]));
            if dither(l, 3.0, CONE) == dither(r, 3.0, CONE) {
                same += 1;
            }
        }
        assert!(same * 10 > n * 8, "{same} of {n}");
    }

    #[test]
    fn the_second_eye_of_a_draw_reads_the_first_eyes_clock() {
        let first = clock(Some(u64::MAX - 1));
        assert_eq!(clock(Some(u64::MAX - 1)), first, "the second eye");
        let next = clock(Some(u64::MAX));
        assert_ne!(next.frame, first.frame, "the next draw");
        assert!(next.seconds >= first.seconds);
        let flat = clock(None);
        assert_ne!(clock(None).frame, flat.frame, "a flat draw reads afresh");
    }

    fn camera() -> RenderCamera {
        RenderCamera {
            position: [1.0, 2.0, 3.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 70f32.to_radians(),
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.06,
            far: 1000.0,
        }
    }

    /// The rays the shader rebuilds are the camera's own, scaled to a unit
    /// component along forward, and project back to their ndc.
    #[test]
    fn the_rays_are_the_cameras_and_t_is_view_depth() {
        let c = camera();
        let [r0, rx, ry] = rays(&c);
        assert!((r0[0] - 1.0).abs() < 1e-6 && r0[1].abs() < 1e-6 && r0[2].abs() < 1e-6);
        let vp = c.view_projection();
        for ndc in [[0.5f32, -0.25f32], [-0.9, 0.8]] {
            let d: [f32; 3] = std::array::from_fn(|i| r0[i] + ndc[0] * rx[i] + ndc[1] * ry[i]);
            assert!((dot(d, normalised(c.forward)) - 1.0).abs() < 1e-5);
            let w = 37.0;
            let p = [c.position[0] + d[0] * w, c.position[1] + d[1] * w, c.position[2] + d[2] * w, 1.0];
            let clip = frame_types::transform(&vp, p);
            assert!((clip[3] - w).abs() < 1e-3, "t is the view depth: {}", clip[3]);
            assert!((clip[0] / clip[3] - ndc[0]).abs() < 1e-4 && (clip[1] / clip[3] - ndc[1]).abs() < 1e-4);
        }
    }

    #[test]
    fn the_block_carries_the_layer_and_the_history() {
        let look = SkyClouds::default();
        let clock = Clock { seconds: 10.0, frame: 5 };
        let p = Params::new(&look, &camera(), [0.0, 0.0, 640.0, 480.0], (320, 240), (640, 480), Sun::Fallback([0.0, 0.0, 2.0]), clock, None, true);
        assert_eq!(p.layer, [look.altitude, look.altitude + look.thickness, look.coverage, look.density]);
        assert_eq!(p.wind, [look.wind[0] * 10.0, look.wind[1] * 10.0, HISTORY_WEIGHT, 0.0]);
        assert_eq!(p.sun, [0.0, 0.0, 1.0, look.horizon_fade_deg.to_radians().sin()], "the sun is a unit vector");
        assert_eq!((p.sun_light[3], p.ambient[3]), (look.cloud_type, look.ambient_bottom));
        assert_eq!((p.eye[3], p.ray0[3]), (look.curl, look.stretch));
        let a = wind_dir(look.wind);
        assert_eq!((p.ray_x[3], p.ray_y[3]), (a[1].atan2(a[0]), look.style));
        assert_eq!(wind_dir([0.0, 0.0]), [1.0, 0.0]);
        let s = along_wind([3.0, 4.0], [0.6, 0.8], 5.0);
        assert!((s[0] - 1.0).abs() < 1e-6 && s[1].abs() < 1e-6, "squeezed along the wind: {s:?}");
        assert_eq!(p.depth, [1000.0, look.sky_depth, look.max_distance, 5.0]);
        assert_eq!(p.prev, IDENTITY);
        assert_eq!(p.march, [2.0, transmittance_floor(look.style), fine_step(&look), look.deck]);
        assert_eq!(p.extra, [look.shafts, look.side, 0.0, look.sun_strength], "the item's sun, marked not the Dynamic lighting's");
        assert_eq!(p.shape2, [look.edge, look.streak, look.thin, look.edge_size]);
        assert_eq!(p.light2, [look.powder, look.multi, look.bounce, look.silver]);
        assert_eq!(p.light3, [look.sky_strength, look.softness, look.contrast, look.paint]);
        assert_eq!(p.cirrus, [look.cirrus, look.cirrus_altitude, 1.0 / look.cirrus_size, look.cirrus_stretch]);
        let band = sky_clouds::band_sines(&look);
        assert_eq!(p.blend, [band[0], band[1], 1.0, 0.0], "the crossfade's band, on");
        assert_eq!((p.shadow_tone, p.mid_tone, p.lit_tone), (v4(look.shadow_tone, 0.0), v4(look.mid_tone, 0.0), v4(look.lit_tone, 0.0)));
        let vp = camera().view_projection();
        let held = Params::new(&look, &camera(), [0.0; 4], (1, 1), (2, 2), Sun::Fixed([1.0, 0.0, 0.0]), clock, Some(vp), false);
        assert_eq!(held.blend[2], 0.0, "no crossfade: the cover at every elevation");
        assert_eq!((held.wind[3], held.prev), (1.0, vp));
        assert_eq!((held.sun, held.extra[2]), ([1.0, 0.0, 0.0, look.horizon_fade_deg.to_radians().sin()], 1.0), "the Dynamic sun is kept");
    }

    #[test]
    fn the_march_is_a_quarter_of_the_pixels() {
        assert_eq!(march_size((3840, 2160), 2), (1920, 1080));
        assert_eq!(march_size((3, 1), 2), (2, 1));
        assert_eq!(march_size((0, 0), 2), (1, 1));
        assert_eq!(march_size((3840, 2160), 1), (3840, 2160), "full size");
        let full = SkyClouds { full_res: true, ..Default::default() };
        assert_eq!((march_scale(&SkyClouds::default(), false), march_scale(&full, false)), (2, 1));
        assert_eq!((march_scale(&SkyClouds::default(), true), march_scale(&full, true)), (3, 3), "the player's row is over the tag's flag");
        assert_eq!(march_size((2560, 1440), 3), (854, 480));
    }
}
