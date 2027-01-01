//! A Halo 3 material as the store and a built map hold it: group `rmsh`,
//! a fixed root of our own that names its maps by key
//! (docs/games/h3/materials.md, "The stored material").
//!
//! The maps are not tags of the map: the native family reads their pixels
//! from the level's texture pack (`level_packs::texture_pack`), so a built map
//! carries no Halo 3 bitmap.
//!
//! `h3_convert::shader` writes it from a Halo 3 `rmsh`, `rmtr` or `rmhg` whose
//! option set a native family covers; `h3_render` draws it. A
//! material key of this group is Halo 3's by its group alone
//! (`game_render::native_objects_glue::is_h3_shader`; the tag's root comes
//! from `tags_material::ShaderLibrary::stored_bytes`).
//!
//! A material is up to [`LAYERS`] layers of base, detail and bump map: the
//! standard family (`rmsh`) has one, the terrain family (`rmtr`) one a
//! terrain material, mixed by the blend map.
//!
//! | Offset | Field |
//! |---|---|
//! | `0x00` | `u16` family ([`Family`]) |
//! | `0x02` | `u16` flags: bit `i` layer `i` draws its bump map, bit `4 + i` layer `i` is drawn (its `material_<i>` is not `off`), `i` 0 to 3; the layers run to the last drawn one; bit 8 self-illuminated, bit 9 `illum_detail`, bit 10 `self_illum_times_diffuse`; bit 12 alpha tested; bit 13 the parts are lit per vertex; bit 14 the glass alpha arm; bit 15 the edge fade |
//! | `0x04` | `i32` lightmap page of the bundle, -1 for none (lit per vertex or unlit) |
//! | `0x08` | `albedo_color` (`rmtr`: `global_albedo_tint.x` in red, green and blue, 1 in alpha), four `f32` |
//! | `0x18` | the blend map's transform: scale x, y, offset x, y |
//! | `0x28` | `u64` key of the blend map, 0 for none |
//! | `0x30 + 0x50 i`, `i` 0 to 2; `0x200` for 3 | layer `i`: the base, detail and bump transforms (3 x 16 bytes), the base, detail and bump keys (3 x `u64`, [`map_key`], 0 for none), `diffuse_coefficient` (`f32`), 4 zero bytes |
//! | `0x120` | self-illumination (flag bit 8; bit 9 `illum_detail`): `self_illum_color` (4 `f32`), the map's and the detail map's transforms, their keys (2 x `u64`), `self_illum_intensity` (`f32`) |
//! | `0x164` | `u32` the blend mode, `postprocess[0].blend_mode` ([`BlendMode`]); `u32` the standard family's [`Albedo`]; `u32` second flags: bit 0 the atmosphere at `0x260`, bit 1 the decal fade at `0x250` |
//! | `0x170` | the standard family's albedo (flag bit 12 alpha tested): `albedo_color2`, `albedo_color3`, `neutral_gray` (3 x 4 `f32`), the second map's (`detail_map2`, `color_mask_map` or `change_color_map`) and the alpha test map's transforms, their keys (2 x `u64`) |
//! | `0x1d0` | `material_model=glass`'s alpha arm (flag bit 14): `fresnel_coefficient`, `fresnel_curve_steepness`, `fresnel_curve_bias` (3 `f32`) |
//! | `0x1dc` | the halogram's `edge_fade=simple` (flag bit 15): `edge_fade_edge_tint`, `edge_fade_center_tint` (2 x 3 `f32`), `edge_fade_power` (`f32`) |
//! | `0x1f8` | `self_illum_times_diffuse`'s `primary_change_color_blend` (`f32`, flag bit 10) |
//! | `0x1fc` | the self-illumination map's frame (self-illuminated): `u16` its input ([`FrameInput`], 0 for none), 2 zero bytes |
//! | `0x200` | layer 3 (a terrain's `material_3`), as the others |
//! | `0x250` | a decal's distance fade (second flags bit 1): the `decs` `distance_fade_range`, start and end (2 `f32`), then 8 zero bytes |
//! | `0x260` | the atmosphere (second flags bit 0, [`Atmosphere`]): Halo 3's vertex constants `c233`..`c238` and `c15`, 7 x 4 `f32` |
//! | `0x690` | the camera atmosphere table (second flags bit 2, [`Halo3Shader::camera_atmospheres`]): `u32` slot count (1 to [`CAMERA_SLOTS`]), then [`CAMERA_SLOTS`] x an [`Atmosphere`], the slots past the count zero |
//! | `0x2d0` | the albedo's third map (`detail_map3` or `detail_map_overlay`; a plasma's `alpha_mask_map`): its transform (4 `f32`), its key (`u64`), 8 zero bytes |
//! | `0x2f0` | the self-illumination's [`Glow`] (`u32`), its eight scalars ([`SelfIllum::scalars`], 8 `f32`), its two extra colours ([`SelfIllum::colors`], 2 x 4 `f32`) |
//! | `0x334` | `alpha_test=multiply_map`: the multiply map's transform (4 `f32`), its key (`u64`) |
//! | `0x350` | the self-illumination's animated parameters ([`SelfIllum::animation`]): 5 [`Ramp`]s of 3 `f32` (from, to, period), a zero period holds still |
//! | `0x38c` | `u32` extras flags: bit 0 the detail bump map (`bump_mapping=detail`), bit 1 parallax, bits 16 and 17 the base map and the self-illumination's first map are the texture camera's picture ([`Halo3Shader::screens`]) |
//! | `0x390` | the detail bump map ([`DetailBump`], flag bit 0): its transform (4 `f32`), its key (`u64`), 8 zero bytes |
//! | `0x3b0` | parallax ([`Parallax`], flag bit 1): the height map's transform (4 `f32`), its key (`u64`), `height_scale` (`f32`), `u32` mode (1 `simple`, 2 `interpolated`) |
//! | `0x550` | a terrain's environment map ([`TerrainEnv`], extras bit 2): the cube's key (`u64`), `env_tint_color` (3 `f32`), then each layer's `environment_specular_contribution`, `fresnel_curve_steepness` and `specular_tint` (5 `f32` each, 4 layers) |
//! | `0x550` | a standard material's [`CookTorrance`] (extras bit 7, mutually exclusive with bit 2): three four-float rows and optional dynamic cube tint and roughness scale at `0x580` (bit 8) |
//! | `0x550` | a standard material's [`TwoLobePhong`] (extras bit 9, mutually exclusive with bits 2 and 7): four four-float rows and optional dynamic cube tint and roughness scale at `0x590` (bit 10) |
//! | `0x5b8` | foliage sway (extras bit 3): `animation_amplitude_horizontal` (`f32`), the wind's amplitude in world units |
//! | `0x5c0` | terrain detail normals (extras bit 11, exclusive with bit 4), four rows of transform (4 `f32`) and key (`u64`, zero for absent) |
//! | `0x5c0` | the halogram's overlay (extras bit 4, [`Overlay`]): `u32` kind, `overlay_tint` (4 `f32`), `overlay_intensity` (`f32`), then the multiply, overlay and detail maps' keys (3 x `u64`) and transforms (3 x 4 `f32`) |
//! | `0x620` | the halogram's warp (extras bit 5, [`Warp`]): the map's transform (4 `f32`), its key (`u64`), `warp_amount_x`, `warp_amount_y` (2 `f32`), 8 zero bytes |
//! | `0x640` | a waterfall's scrolling layers (extras bit 6, [`Halo3Shader::scroll`]): 6 [`Ramp`]s of 3 `f32` (from, to, period), the translation x and y of `waterfall_layer0`, `waterfall_layer1` and `waterfall_layer2`, a zero period holds still |
//! | `0x640` | terrain highlights (extras bits 12..15, one per drawn specular layer, exclusive with bit 6): four [`TerrainSpecular`] rows of 5 `f32` each. Tint and Fresnel share [`TerrainEnv`]. |
//! | `0x3d0` | the self-illumination colours' functions ([`Halo3Shader::colour_fns`]): 3 x `0x80` bytes, each [`ColourFn`]: `u32` flags (bit 0 present, bit 1 periodic, bit 2 transition, bits 8 to 15 the wave, bits 16 to 23 the colour count, bits 24 to 31 the input), `period`, `frequency`, `phase`, `from`, `to` (5 `f32`), 3 colours of 3 `f32`, `u32` piece count, 3 pieces of 3 `f32` (end, slope, intercept) |
//!
//! Everything little-endian.

use map::FourCC;

/// The group of a stored Halo 3 shader.
pub const GROUP: FourCC = FourCC(*b"rmsh");
/// The root's size.
pub const ROOT: usize = CAMERA + 16 + CAMERA_SLOTS * 112;
/// The camera atmosphere table (second flags bit 2): its count, 12 bytes of
/// padding, then the slots.
const CAMERA: usize = 0x690;
/// The most settings a camera selection chooses between: setting 0 and the
/// settings the level's structure BSPs' atmosphere palettes name
/// (docs/games/h3/objects.md, "The sky's atmosphere").
pub const CAMERA_SLOTS: usize = 4;
/// The fade distance (`+0x10`) of a scenario atmosphere element that stands
/// for a camera atmosphere slot, not for Halo 2 fog: Halo 2 reads a fade
/// distance of 0 or less as its default, so the element draws no fog, and
/// the game reads the mark as "this level draws under Halo 3's atmosphere"
/// (docs/games/h3/scenario.md, "Fog and the structure").
pub const CAMERA_ELEMENT_FADE: f32 = -1.0;
/// The most layers a material has: a terrain's four materials.
pub const LAYERS: usize = 4;
const LAYER: usize = 0x30;
const LAYER_SIZE: usize = 0x50;
/// Layer 3, after the fields the three-layer root held.
const LAYER_3: usize = 0x200;

/// Where layer `i` starts in the root.
const fn layer_at(i: usize) -> usize {
    if i < 3 { LAYER + LAYER_SIZE * i } else { LAYER_3 }
}
const SELF_ILLUM: usize = 0x120;
const ALBEDO: usize = 0x170;
const BLEND: usize = 0x164;
const ALBEDO_OPTION: usize = 0x168;
const FRESNEL: usize = 0x1d0;
const EDGE_FADE: usize = 0x1dc;
/// `self_illum_times_diffuse`'s `primary_change_color_blend`.
const TIMES_DIFFUSE: usize = 0x1f8;
/// The self-illumination map's frame input.
const FRAME: usize = 0x1fc;
/// A decal's distance fade.
const DECAL_FADE: usize = 0x250;
const FLAGS2: usize = 0x16c;
const ATMOSPHERE: usize = 0x260;
const THIRD: usize = 0x2d0;
/// The self-illumination's [`Glow`], scalars and extra colours.
const GLOW: usize = 0x2f0;
/// The self-illumination's animated parameters.
const ANIMATION: usize = 0x350;
/// `alpha_test=multiply_map`'s multiply map: transform, then key.
const MULTIPLY: usize = 0x334;
/// The extras flags, the detail bump map, parallax and the colour
/// functions.
const EXTRAS: usize = 0x38c;
const DETAIL_BUMP: usize = 0x390;
const PARALLAX: usize = 0x3b0;
const COLOUR_FNS: usize = 0x3d0;
const COLOUR_FN_SIZE: usize = 0x80;
/// A terrain's environment map.
const TERRAIN_ENV: usize = 0x550;
// Standard and terrain are different material families. Their parameters
// share the same slot so the root length and camera table stay fixed.
const COOK: usize = TERRAIN_ENV;
const PHONG: usize = TERRAIN_ENV;
const PHONG_FLAG: u32 = 1 << 9;
const PHONG_DYNAMIC: u32 = 1 << 10;
/// A foliage material's `animation_amplitude_horizontal` (extras bit 3).
const SWAY: usize = 0x5b8;
/// A halogram's overlay (extras bit 4).
const OVERLAY: usize = 0x5c0;
// Terrain has no halogram overlay. The four 24-byte records end at WARP.
const TERRAIN_BUMPS: usize = OVERLAY;
const TERRAIN_BUMPS_FLAG: u32 = 1 << 11;
/// A halogram's warp (extras bit 5).
const WARP: usize = 0x620;
/// A waterfall's scrolling layers (extras bit 6).
const SCROLL: usize = 0x640;
const TERRAIN_SPECULAR: usize = SCROLL;
const TERRAIN_SPECULAR_BIT: u32 = 1 << 12;
/// The maps that are the texture camera's picture ([`Halo3Shader::screens`]).
const SCREEN_BIT: u32 = 1 << 16;

/// The atmosphere a material draws under, as Halo 3's vertex stage takes
/// it: `v_atmosphere_constant_0..5` (`c233`..`c238`) then
/// `v_atmosphere_constant_extra` (`c15`), each four `f32`
/// (docs/games/h3/objects.md, "The sky's atmosphere"). `c234.w < 0` draws
/// none ([`ATMOSPHERE_OFF`]).
pub type Atmosphere = [[f32; 4]; 7];

/// No atmosphere: extinction 1, inscatter 0 (`c234.w` -1, the vertex
/// shader's `setp_ge` skip).
pub const ATMOSPHERE_OFF: Atmosphere = {
    let mut a = [[0.0; 4]; 7];
    a[1][3] = -1.0;
    a
};

/// The slot `slot` of a camera atmosphere table, slot 0 for one past it;
/// `None` for an empty table.
pub fn pick_atmosphere(table: &[Atmosphere], slot: u8) -> Option<Atmosphere> {
    table.get(usize::from(slot)).or_else(|| table.first()).copied()
}

/// The key of the Halo 3 bitmap at `path` (its Halo 3 tag path, no
/// `halo3\` prefix): FNV-1a, 64 bits, over the lower-cased path; never 0.
pub fn map_key(path: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in path.bytes().map(|b| b.to_ascii_lowercase()) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h.max(1)
}

/// The key of image `frame` of the bitmap whose image 0 has key `key`
/// ([`map_key`]): `key` itself for image 0. A texture pack holds a
/// bitmap's other images under these keys when a material picks its
/// frame at the draw ([`FrameInput`]).
pub fn frame_key(key: u64, frame: u32) -> u64 {
    if frame == 0 {
        return key;
    }
    (key ^ u64::from(frame).wrapping_mul(0x9e37_79b9_7f4a_7c15)).rotate_left(17).max(1)
}

/// The object value a map's frame follows: the input of a Halo 3
/// `frame_index` overlay, read from Halo 2's object function of the same
/// name (`h3_render::objects::map_frame`; docs/games/h3/materials.md,
/// "Map frames"), or the viewer's heading for the compass.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum FrameInput {
    /// `primary_ammunition_ones`: the ones digit of magazine 0's rounds.
    AmmunitionOnes = 1,
    /// `primary_ammunition_tens`: the tens digit.
    AmmunitionTens = 2,
    /// `compass`: the viewer's heading, a turn from the world's +x axis
    /// (the assault rifle's compass strip).
    Compass = 3,
    /// `heat`: the weapon's heat, 0 to 1 (a meter's value).
    Heat = 4,
    /// `ammo`: magazine 0's rounds over its loaded maximum (a meter's
    /// value).
    Ammo = 5,
    /// `body_vitality`: the object's body vitality, 0 to 1. A colour
    /// function's input only ([`FrameInput::of_colour_name`]).
    BodyVitality = 6,
    /// `shield_vitality`: the object's shield vitality, 0 to 1. A colour
    /// function's input only.
    ShieldVitality = 7,
    /// `random_glow`: a value 0 to 1 the object keeps (random per object).
    /// A colour function's input only.
    RandomGlow = 8,
    /// `talking`: 1 while the unit speaks a line, else 0. A colour
    /// function's input only.
    Talking = 9,
    /// `driver_seat_power`: how far the driver's seat's power has risen, 0
    /// to 1. A colour function's input only.
    DriverSeatPower = 10,
    /// `occupied_boost`: the driver's seat's power again, which rises with
    /// the seat occupied. A colour function's input only.
    OccupiedBoost = 11,
}

impl FrameInput {
    /// The input of a Halo 3 overlay's `input_name`, if a draw can give it.
    pub fn of_name(name: &str) -> Option<Self> {
        match name {
            "primary_ammunition_ones" => Some(Self::AmmunitionOnes),
            "primary_ammunition_tens" => Some(Self::AmmunitionTens),
            "compass" => Some(Self::Compass),
            "heat" => Some(Self::Heat),
            "ammo" => Some(Self::Ammo),
            _ => None,
        }
    }

    /// The input of a colour function's `input_name`: a frame input, or
    /// one of the object's vitalities (which no map frame follows).
    pub fn of_colour_name(name: &str) -> Option<Self> {
        match name {
            "body_vitality" => Some(Self::BodyVitality),
            "shield_vitality" => Some(Self::ShieldVitality),
            "random_glow" => Some(Self::RandomGlow),
            "talking" => Some(Self::Talking),
            "driver_seat_power" => Some(Self::DriverSeatPower),
            "occupied_boost" => Some(Self::OccupiedBoost),
            _ => Self::of_name(name),
        }
    }

    /// The input a stored colour function's input code names
    /// ([`ColourFn::input`]).
    pub fn from_code(code: u8) -> Option<Self> {
        Self::from_raw(u16::from(code))
    }

    fn from_raw(v: u16) -> Option<Self> {
        match v {
            1 => Some(Self::AmmunitionOnes),
            2 => Some(Self::AmmunitionTens),
            3 => Some(Self::Compass),
            4 => Some(Self::Heat),
            5 => Some(Self::Ammo),
            6 => Some(Self::BodyVitality),
            7 => Some(Self::ShieldVitality),
            8 => Some(Self::RandomGlow),
            9 => Some(Self::Talking),
            10 => Some(Self::DriverSeatPower),
            11 => Some(Self::OccupiedBoost),
            _ => None,
        }
    }
}

/// The native family a stored material draws with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum Family {
    /// `rmsh`: base times detail times `albedo_color` (or an albedo
    /// option), lit by the SH lightmap's diffuse light, with its
    /// self-illumination, alpha test and blend mode. One layer.
    Standard = 1,
    /// `rmtr`: up to four layers of base times detail, mixed by the blend
    /// map, times `global_albedo_tint`, lit the same way.
    Terrain = 2,
    /// `rmhg`: the halogram, drawn in the sorted transparent pass by its
    /// blend mode. One layer.
    Halogram = 3,
    /// A scenario decal's render method (`decs`, the `rmd ` family's
    /// `shaders\decal`): its base map's colour and alpha, bump map and
    /// blend mode over the surface it was projected onto, faded with
    /// distance. One layer.
    Decal = 4,
}

impl Family {
    pub fn from_raw(v: u16) -> Option<Self> {
        match v {
            1 => Some(Family::Standard),
            2 => Some(Family::Terrain),
            3 => Some(Family::Halogram),
            4 => Some(Family::Decal),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Family::Standard => "standard",
            Family::Terrain => "terrain",
            Family::Halogram => "halogram",
            Family::Decal => "decal",
        }
    }
}

/// A map of a layer, by its role.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Map {
    Base = 0,
    Detail = 1,
    Bump = 2,
}

/// One layer: a base, detail and bump map with their transforms.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    /// The layer draws: false for a terrain's `off` material, which keeps
    /// its place (its blend channel) and weighs nothing.
    pub drawn: bool,
    /// The bump map is drawn.
    pub bump: bool,
    /// Per [`Map`]: the map's key in the texture pack ([`map_key`]).
    pub maps: [Option<u64>; 3],
    /// Per [`Map`]: scale x, y, offset x, y (`uv * scale + offset`).
    pub transforms: [[f32; 4]; 3],
    pub diffuse_coefficient: f32,
}

impl Default for Layer {
    fn default() -> Self {
        Self { drawn: true, bump: false, maps: [None; 3], transforms: [[1.0, 1.0, 0.0, 0.0]; 3], diffuse_coefficient: 1.0 }
    }
}

/// A standard material's self-illumination: the map times the colour
/// times the intensity, `illum_detail` also times the detail map (times
/// the detail multiplier), added to the lit colour.
/// `self_illum_times_diffuse` also times the albedo where the map's green
/// is low, and mixes the colour toward the object's primary change colour
/// (docs/games/h3/materials.md, "Self-illumination").
#[derive(Clone, Debug, PartialEq)]
pub struct SelfIllum {
    /// `self_illumination=illum_detail`: the detail map is read.
    pub detail: bool,
    /// The self-illumination map's and detail map's keys ([`map_key`]).
    pub maps: [Option<u64>; 2],
    /// Their transforms: scale x, y, offset x, y.
    pub transforms: [[f32; 4]; 2],
    pub color: [f32; 4],
    pub intensity: f32,
    /// `self_illumination=self_illum_times_diffuse`: its
    /// `primary_change_color_blend`. `None` for the other options.
    pub times_diffuse: Option<f32>,
    /// The map's frame, when an overlay picks it by an object value (the
    /// assault rifle's ammunition counter).
    pub frame: Option<FrameInput>,
    /// What the glow draws ([`Glow`]).
    pub glow: Glow,
    /// The glow's two colours past `color`: a plasma's `color_wide` then
    /// `color_sharp` (`color` is its `color_medium`), a 3-channel's
    /// `channel_b` then `channel_c` (`color` is `channel_a`).
    pub colors: [[f32; 4]; 2],
    /// The glow's scalars: a plasma's `thinness_medium`, `thinness_wide`,
    /// `thinness_sharp`, luminance mask flag (1 reads red, 0 alpha).
    /// A multilayer's `layer_depth`, `layer_contrast`,
    /// `layers_of_4`, `texcoord_aspect_ratio`, `depth_darken`.
    pub scalars: [f32; 8],
    /// The animated parameters that move ([`Ramp`]s): the map's translation
    /// x and y, the second map's translation x and y, then
    /// `self_illum_intensity`. A zero period holds the value still: the
    /// translation adds nothing, the intensity is [`SelfIllum::intensity`].
    pub animation: [Ramp; 5],
}

/// An animated value: from, to and the period in seconds. The value is
/// `from + (to - from) * fract(t / period)`; a period of 0 is still.
pub type Ramp = [f32; 3];

impl Default for SelfIllum {
    fn default() -> Self {
        Self {
            detail: false,
            maps: [None; 2],
            transforms: [[1.0, 1.0, 0.0, 0.0]; 2],
            color: [1.0; 4],
            intensity: 1.0,
            times_diffuse: None,
            frame: None,
            glow: Glow::Map,
            colors: [[1.0; 4]; 2],
            scalars: [0.0; 8],
            animation: [[0.0; 3]; 5],
        }
    }
}

/// What a self-illumination draws (docs/games/h3/materials.md,
/// "Self-illumination options").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Glow {
    /// The map (times the detail map), `self_illumination=simple`,
    /// `illum_detail` or `self_illum_times_diffuse`.
    #[default]
    Map = 0,
    /// `self_illumination=plasma`: two noise maps (`maps`) whose
    /// difference makes three bands of colour, masked by the alpha of
    /// `alpha_mask_map` (the shader's third map).
    Plasma = 1,
    /// `self_illumination=3_channel_self_illum`: the map's red, green and
    /// blue each weigh a colour.
    ThreeChannel = 2,
    /// `self_illumination=multilayer_additive`: the map sampled through
    /// layers of parallax depth, summed.
    Multilayer = 3,
    /// `self_illumination=simple_with_alpha_mask`: the map's colour times
    /// its alpha (and `self_illum_color`'s), the assault rifle's compass.
    MapAlpha = 4,
    /// `self_illumination=meter`: `maps[0]` is the meter map, its red the
    /// shape (drawn where 0.5 or more) and its alpha the position along
    /// the meter; `color` is `meter_color_on` where `scalars[0]`
    /// (`meter_value`) reaches the alpha, `colors[0]` `meter_color_off`
    /// elsewhere. The Covenant weapons' holographic panels.
    Meter = 5,
    /// `self_illumination=from_diffuse`: the albedo entry point's colour
    /// (base times detail times `albedo_color`) times `self_illum_color`
    /// and `self_illum_intensity`; it reads no map of its own.
    FromDiffuse = 6,
    /// `self_illumination=scope_blur`: `maps[0]` is read by four taps half
    /// a texel off its centre, their mean red weighs `color` and their
    /// mean green times one minus that red weighs `colors[0]`
    /// (`self_illum_heat_color`): a scope's heat-haze readout.
    ScopeBlur = 7,
}

impl Glow {
    pub fn from_raw(v: u32) -> Option<Self> {
        match v {
            0 => Some(Glow::Map),
            1 => Some(Glow::Plasma),
            2 => Some(Glow::ThreeChannel),
            3 => Some(Glow::Multilayer),
            4 => Some(Glow::MapAlpha),
            5 => Some(Glow::Meter),
            6 => Some(Glow::FromDiffuse),
            7 => Some(Glow::ScopeBlur),
            _ => None,
        }
    }
}

/// The standard family's `albedo` option.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Albedo {
    /// Base times detail times the detail multiplier times `albedo_color`.
    #[default]
    Default = 0,
    /// `albedo_color` alone.
    ConstantColor = 1,
    /// Base times detail times `detail_map2` times the multiplier squared.
    TwoDetail = 2,
    /// Base times detail times the multiplier, tinted per channel of
    /// `color_mask_map` by `albedo_color`, `albedo_color2`, `albedo_color3`
    /// over `neutral_gray`.
    ColorMask = 3,
    /// Base times detail times the multiplier, tinted by the object's
    /// primary and secondary change colours where `change_color_map`'s red
    /// and green say; no `albedo_color`.
    TwoChangeColor = 4,
    /// Base times the multiplier times detail and `detail_map2` mixed by
    /// the base's alpha; alpha the details' alphas mixed the same.
    DetailBlend = 5,
    /// [`Albedo::DetailBlend`] times the multiplier again and the overlay
    /// map (`detail_map_overlay`, the third map); alpha times its alpha.
    TwoDetailOverlay = 6,
    /// Base times detail times `detail_map2` times the multiplier squared;
    /// alpha the details' alphas' product past the base's alpha as a black
    /// point.
    TwoDetailBlackPoint = 7,
    /// Base times the multiplier times detail, `detail_map2` and
    /// `detail_map3` (the third map) mixed by the base's alpha in two
    /// halves; alpha 1.
    ThreeDetailBlend = 8,
    /// Base times detail times the multiplier, tinted by the object's
    /// primary, secondary, tertiary and quaternary change colours where
    /// `change_color_map`'s red, green, blue and alpha say; no
    /// `albedo_color`.
    FourChangeColor = 9,
    /// A custom shader's `albedo=waterfall` (`rmcs`): `base_map` is
    /// `waterfall_base_mask`, `detail_map` `waterfall_layer0`,
    /// [`Halo3Shader::second`] `waterfall_layer1` and
    /// [`Halo3Shader::third`] `waterfall_layer2`; the colour is the four
    /// maps' product, no `albedo_color`, the alpha `saturate((a0 + a1 +
    /// a2) * w_frothy + a_mask * w_base + bias)` with the weights in
    /// `mask_colors[0]` (`transparency_frothy_weight`,
    /// `transparency_base_weight`, `transparency_bias`); the three layers'
    /// coordinates scroll by [`Halo3Shader::scroll`].
    Waterfall = 12,
    /// A decal's `albedo=change_color` (`rmd `): no base map; the object's
    /// primary, secondary and tertiary change colours mixed in by
    /// `change_color_map`'s red, green and blue (each `c * mask + 1 -
    /// mask`, the three multiplied); alpha the map's alpha.
    DecalChangeColor = 10,
    /// A decal's `tinting=fully_modulated` (`rmd `): the base map times
    /// `lerp(tint_color, 1, |rgb| / sqrt(3))` times `intensity`
    /// (`mask_colors[0]`'s first value); alpha the map's.
    DecalFullyModulated = 11,
}

impl Albedo {
    pub fn from_raw(v: u32) -> Option<Self> {
        match v {
            0 => Some(Albedo::Default),
            1 => Some(Albedo::ConstantColor),
            2 => Some(Albedo::TwoDetail),
            3 => Some(Albedo::ColorMask),
            4 => Some(Albedo::TwoChangeColor),
            5 => Some(Albedo::DetailBlend),
            6 => Some(Albedo::TwoDetailOverlay),
            7 => Some(Albedo::TwoDetailBlackPoint),
            8 => Some(Albedo::ThreeDetailBlend),
            9 => Some(Albedo::FourChangeColor),
            10 => Some(Albedo::DecalChangeColor),
            11 => Some(Albedo::DecalFullyModulated),
            12 => Some(Albedo::Waterfall),
            _ => None,
        }
    }
}

/// The halogram's `edge_fade=simple`: its glow times
/// `lerp(edge_tint, center_tint, |N.V|^power)`.
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeFade {
    pub edge_tint: [f32; 3],
    pub center_tint: [f32; 3],
    pub power: f32,
}

impl Default for EdgeFade {
    fn default() -> Self {
        Self { edge_tint: [0.0; 3], center_tint: [1.0; 3], power: 1.0 }
    }
}

/// A halogram's `overlay` option: a colour added to the glow
/// (docs/games/h3/materials.md, "The halogram's options").
#[derive(Clone, Debug, PartialEq)]
pub struct Overlay {
    /// `additive_detail` adds `overlay_map` times `overlay_detail_map`
    /// times the detail multiplier, tinted; `multiply_and_additive_detail`
    /// also multiplies the glow by `overlay_multiply_map`.
    pub kind: OverlayKind,
    /// `overlay_tint` and `overlay_intensity`.
    pub tint: [f32; 4],
    pub intensity: f32,
    /// The keys of `overlay_multiply_map`, `overlay_map` and
    /// `overlay_detail_map` ([`map_key`]).
    pub maps: [Option<u64>; 3],
    /// Their transforms: scale x, y, offset x, y.
    pub transforms: [[f32; 4]; 3],
}

impl Default for Overlay {
    fn default() -> Self {
        Self { kind: OverlayKind::AdditiveDetail, tint: [1.0; 4], intensity: 1.0, maps: [None; 3], transforms: [[1.0, 1.0, 0.0, 0.0]; 3] }
    }
}

/// A halogram's `warp=from_texture`: the self-illumination's texture
/// coordinates move by the warp map's red and green times the two amounts
/// before the map's transform (docs/games/h3/materials.md, "The halogram's
/// options").
#[derive(Clone, Debug, PartialEq)]
pub struct Warp {
    /// The `warp_map`'s key ([`map_key`]) and transform.
    pub map: Option<u64>,
    pub transform: [f32; 4],
    /// `warp_amount_x` and `warp_amount_y`.
    pub amount: [f32; 2],
}

impl Default for Warp {
    fn default() -> Self {
        Self { map: None, transform: [1.0, 1.0, 0.0, 0.0], amount: [0.0; 2] }
    }
}

/// A halogram's `overlay` option.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum OverlayKind {
    #[default]
    AdditiveDetail = 1,
    MultiplyAndAdditiveDetail = 2,
    /// `overlay=multiply`: the glow times `overlay_map` (the second of
    /// [`Overlay::maps`]) times the tint and intensity.
    Multiply = 3,
    /// Add the tinted overlay map to the exposed glow before edge fade.
    Additive = 4,
}

impl OverlayKind {
    pub fn from_raw(v: u32) -> Option<Self> {
        match v {
            1 => Some(Self::AdditiveDetail),
            2 => Some(Self::MultiplyAndAdditiveDetail),
            3 => Some(Self::Multiply),
            4 => Some(Self::Additive),
            _ => None,
        }
    }
}

/// A render method's blend mode: the index `postprocess.blend_mode`
/// holds and default.xex's blend setter 0x82196118 switches on
/// (docs/games/h3/materials.md, "Blend modes"). The names are the
/// `blend_mode` category's options, in their order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlendMode(pub u8);

impl BlendMode {
    pub const OPAQUE: Self = Self(0);
    pub const ADDITIVE: Self = Self(1);
    pub const MULTIPLY: Self = Self(2);
    pub const ALPHA_BLEND: Self = Self(3);
    pub const DOUBLE_MULTIPLY: Self = Self(4);
    pub const PRE_MULTIPLIED_ALPHA: Self = Self(5);

    /// Whether the mode blends: its parts draw in the sorted transparent
    /// pass, after the opaques.
    pub const fn blended(self) -> bool {
        self.0 != 0
    }

    /// The mode of a `blend_mode` option name, `None` for a name outside
    /// the six.
    pub fn of_option(name: &str) -> Option<Self> {
        ["opaque", "additive", "multiply", "alpha_blend", "double_multiply", "pre_multiplied_alpha"]
            .iter()
            .position(|&n| n == name)
            .map(|i| Self(i as u8))
    }
}

/// `bump_mapping=detail`: a second bump map (`bump_detail_map`) whose
/// tangent-space xy adds to the first's (docs/games/h3/materials.md,
/// "Detail bump and parallax").
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DetailBump {
    /// The map's key ([`map_key`]); `None` for a material that names none.
    pub map: Option<u64>,
    /// Scale x, y, offset x, y.
    pub transform: [f32; 4],
}

/// `parallax=simple` or `interpolated`: the height map offsets the texture
/// coordinates along the view (docs/games/h3/materials.md, "Detail bump
/// and parallax").
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Parallax {
    /// The height map's key ([`map_key`]); `None` for a material that
    /// names none.
    pub map: Option<u64>,
    /// Scale x, y, offset x, y.
    pub transform: [f32; 4],
    /// `height_scale`.
    pub scale: f32,
    /// `interpolated` (two samples and their crossing) rather than
    /// `simple` (one).
    pub interpolated: bool,
}

/// A standard material's constant Cook–Torrance parameters. The specular
/// mask is the diffuse alpha. Texture-driven parameters need another path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CookTorrance {
    /// Strength of the masked reflection.
    pub coefficient: f32,
    /// RMS microfacet slope.
    pub roughness: f32,
    /// Area light contribution.
    pub area: f32,
    /// Dominant light contribution.
    pub analytical: f32,
    /// RGB specular tint.
    pub tint: [f32; 3],
    /// Fraction of albedo in the normal-incidence reflectance.
    pub albedo_blend: f32,
    /// Normal-incidence reflectance before the albedo blend.
    pub fresnel: [f32; 3],
    /// Authored environment contribution, zero for no cube.
    pub environment: f32,
    /// Dynamic environment tint (RGB) and roughness scale. Absent for a
    /// material using no environment or its own static map.
    pub dynamic: Option<[f32; 4]>,
}

impl CookTorrance {
    /// Rows common to the tag and the shader uniform.
    pub fn rows(self) -> [[f32; 4]; 3] {
        let [r, g, b] = self.tint;
        let [x, y, z] = self.fresnel;
        [
            [self.coefficient, self.roughness, self.area, self.analytical],
            [r, g, b, self.albedo_blend],
            [x, y, z, self.environment],
        ]
    }
}

/// A standard material's two-lobe Phong response masked by diffuse alpha.
/// The two specular colours and exponents describe normal and grazing incidence.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TwoLobePhong {
    pub coefficient: f32,
    pub area: f32,
    pub analytical: f32,
    pub environment: f32,
    pub normal_tint: [f32; 3],
    pub normal_power: f32,
    pub glancing_tint: [f32; 3],
    pub glancing_power: f32,
    pub fresnel_steepness: f32,
    pub albedo_blend: f32,
    pub anti_shadow: f32,
    /// Dynamic environment tint (RGB) and roughness scale.
    pub dynamic: Option<[f32; 4]>,
}

impl TwoLobePhong {
    /// Rows common to the tag and the shader uniform.
    pub fn rows(self) -> [[f32; 4]; 4] {
        let [r, g, b] = self.normal_tint;
        let [x, y, z] = self.glancing_tint;
        [
            [
                self.coefficient,
                self.area,
                self.analytical,
                self.environment,
            ],
            [r, g, b, self.normal_power],
            [x, y, z, self.glancing_power],
            [
                self.fresnel_steepness,
                self.albedo_blend,
                self.anti_shadow,
                0.0,
            ],
        ]
    }
}

/// A terrain's `diffuse_plus_specular` layer. Its tint and Fresnel
/// exponent are shared with the environment response, even without a cube.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainSpecular {
    /// Scale of both direct and area highlights.
    pub coefficient: f32,
    /// Reflection lobe exponent.
    pub power: f32,
    /// Contribution of reflected SH irradiance.
    pub area: f32,
    /// Contribution of the dominant light.
    pub analytical: f32,
    /// Fraction of albedo in the normal-incidence tint.
    pub albedo_blend: f32,
}

/// A terrain's optional `environment_map` (`per_pixel` or `dynamic`): the cube, and
/// what the family reflects it by (docs/games/h3/materials.md, "The terrain
/// family").
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainEnv {
    /// The cube's key ([`map_key`]). A terrain can use the Fresnel rows
    /// without a cube, or request a `dynamic` cube made at run time.
    pub map: Option<u64>,
    /// `env_tint_color`.
    pub tint: [f32; 3],
    /// Per layer: `environment_specular_contribution_m_<i>`,
    /// `fresnel_curve_steepness_m_<i>`, then `specular_tint_m_<i>`.
    pub layers: [[f32; 5]; LAYERS],
}

/// An animated colour of the self-illumination: the function its
/// `parameters[].animated_parameters` (type colour) holds, read as time
/// goes (docs/games/h3/materials.md, "Colour functions"). The function's
/// scalar `y` in 0 to 1 picks a point on its colour graph.
///
/// A ramp (function type 8) is `from + (to - from) * fract(t / period)`; a
/// periodic function (type 3) is the engine's periodic curve of
/// `frequency * t + phase` between `from` and `to` (`wave` the engine's
/// wave: 0 one, 1 zero, 2 cosine, 4 triangle, 6 sawtooth and the baked
/// noise waves); `t` is the camera block's clock. `y` is clamped to 0 to 1.
///
/// A function with an [`input`](Self::input) reads an object function's
/// value for `t` (a periodic function's argument, a transition's, a
/// multi-spline's); with none it reads the clock (a multi-spline's argument
/// is then `fract(t / period)`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ColourFn {
    pub periodic: bool,
    /// A transition (function type 2): `from` to `to` shaped by the engine's
    /// transition shape `wave`.
    pub transition: bool,
    /// The object function it follows: 0 the clock, a [`FrameInput`]'s
    /// number for one the renderer has a value for, [`INPUT_UNSEEN`] for
    /// one it has none for (read at 0).
    pub input: u8,
    pub wave: u8,
    /// How many of `colours` the graph has, 2 or 3: `y` 0 to 1 runs the
    /// first to the last, through the middle one at 0.5.
    pub count: u8,
    /// A ramp's `time_period`.
    pub period: f32,
    pub frequency: f32,
    pub phase: f32,
    pub from: f32,
    pub to: f32,
    /// The graph's colours, red, green, blue (the stored bytes / 255).
    pub colours: [[f32; 3]; 3],
    /// A multi-spline (function type 8): its `piece_count` pieces, each
    /// (the end of the piece's range of x, slope, intercept): `y = slope *
    /// x + intercept` on the first piece whose end is above x, the last
    /// piece past them all.
    pub pieces: [[f32; 3]; PIECES],
    pub piece_count: u8,
}

/// Most pieces of a multi-spline a [`ColourFn`] holds (retail's colour
/// functions have one to three).
pub const PIECES: usize = 3;

/// [`ColourFn::input`] of an object function the renderer has no value for.
pub const INPUT_UNSEEN: u8 = 255;

impl ColourFn {
    /// The colour at graph position `y` (0 to 1): a two-colour graph
    /// mixes its colours; a three-colour graph mixes the first two over
    /// `y` 0 to 0.5 and the last two over 0.5 to 1.
    pub fn graph(&self, y: f32) -> [f32; 3] {
        let y = y.clamp(0.0, 1.0);
        let mix = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] { std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t) };
        match self.count {
            0 | 1 => self.colours[0],
            2 => mix(self.colours[0], self.colours[1], y),
            _ if y < 0.5 => mix(self.colours[0], self.colours[1], 2.0 * y),
            _ => mix(self.colours[1], self.colours[2], 2.0 * y - 1.0),
        }
    }

    /// The multi-spline's value at `x`, clamped to 0 to 1 (0 for no
    /// pieces).
    pub fn piece_at(&self, x: f32) -> f32 {
        let n = usize::from(self.piece_count).min(PIECES);
        let pieces = &self.pieces[..n];
        let Some(p) = pieces.iter().find(|p| x < p[0]).or(pieces.last()) else { return 0.0 };
        (p[1] * x + p[2]).clamp(0.0, 1.0)
    }

    /// A multi-spline's graph position at time `t`: its value at
    /// `fract(t / period)`, at 0 for no period.
    pub fn ramp_at(&self, t: f32) -> f32 {
        let u = if self.period <= 0.0 { 0.0 } else { (t / self.period).rem_euclid(1.0) };
        self.piece_at(u)
    }

    fn put(&self, b: &mut [u8]) {
        let flags = 1u32 | u32::from(self.periodic) << 1 | u32::from(self.transition) << 2 | u32::from(self.wave) << 8 | u32::from(self.count) << 16 | u32::from(self.input) << 24;
        b[0..4].copy_from_slice(&flags.to_le_bytes());
        for (k, x) in [self.period, self.frequency, self.phase, self.from, self.to].into_iter().enumerate() {
            b[4 + 4 * k..8 + 4 * k].copy_from_slice(&x.to_le_bytes());
        }
        for (k, x) in self.colours.iter().flatten().enumerate() {
            b[0x18 + 4 * k..0x1c + 4 * k].copy_from_slice(&x.to_le_bytes());
        }
        b[0x3c..0x40].copy_from_slice(&u32::from(self.piece_count).to_le_bytes());
        for (k, x) in self.pieces.iter().flatten().enumerate() {
            b[0x40 + 4 * k..0x44 + 4 * k].copy_from_slice(&x.to_le_bytes());
        }
    }

    fn get(b: &[u8]) -> Option<Self> {
        let flags = u32::from_le_bytes(b[0..4].try_into().ok()?);
        let piece_count = u32::from_le_bytes(b.get(0x3c..0x40)?.try_into().ok()?).min(PIECES as u32) as u8;
        (flags & 1 != 0).then(|| Self {
            periodic: flags & 2 != 0,
            transition: flags & 4 != 0,
            input: (flags >> 24) as u8,
            wave: (flags >> 8) as u8,
            count: (flags >> 16) as u8,
            period: f32_at(b, 4),
            frequency: f32_at(b, 8),
            phase: f32_at(b, 12),
            from: f32_at(b, 16),
            to: f32_at(b, 20),
            colours: std::array::from_fn(|c| std::array::from_fn(|k| f32_at(b, 0x18 + 12 * c + 4 * k))),
            piece_count,
            pieces: std::array::from_fn(|c| std::array::from_fn(|k| f32_at(b, 0x40 + 12 * c + 4 * k))),
        })
    }
}

/// A stored Halo 3 shader's fields.
#[derive(Clone, Debug, PartialEq)]
pub struct Halo3Shader {
    pub family: Family,
    /// The lightmap bundle page the parts' lightmap coordinates address;
    /// `None` for parts lit per vertex or unlit.
    pub page: Option<u32>,
    /// The parts are lit per vertex: their lightmap coordinates address
    /// each vertex's texel of the bundle's stream atlas
    /// (`level_packs::lightmap_bundle::stream_atlas`), and `page` is `None`.
    pub per_vertex: bool,
    /// `albedo_color`, or the terrain's `global_albedo_tint`.
    pub albedo_color: [f32; 4],
    /// The layers, 1 to [`LAYERS`].
    pub layers: Vec<Layer>,
    /// The terrain's blend map key and transform.
    pub blend: Option<u64>,
    pub blend_transform: [f32; 4],
    /// The standard family's self-illumination.
    pub self_illum: Option<SelfIllum>,
    /// The standard family's albedo option.
    pub albedo: Albedo,
    /// [`Albedo::TwoDetail`]'s `detail_map2`, [`Albedo::ColorMask`]'s
    /// `color_mask_map` or [`Albedo::TwoChangeColor`]'s and
    /// [`Albedo::FourChangeColor`]'s `change_color_map`, and its
    /// transform.
    pub second: Option<u64>,
    pub second_transform: [f32; 4],
    /// [`Albedo::ColorMask`]'s `albedo_color2`, `albedo_color3` and
    /// `neutral_gray`.
    pub mask_colors: [[f32; 4]; 3],
    /// [`Albedo::ThreeDetailBlend`]'s `detail_map3` or
    /// [`Albedo::TwoDetailOverlay`]'s `detail_map_overlay`, and its
    /// transform.
    pub third: Option<u64>,
    pub third_transform: [f32; 4],
    /// `alpha_test=simple`: the alpha test map's key (`None` for a test
    /// with no map) and transform.
    pub alpha_test: Option<Option<u64>>,
    pub alpha_test_transform: [f32; 4],
    /// `alpha_test=multiply_map` (a `rmcs` custom shader): the multiply
    /// map's key, whose alpha times the alpha test map's is tested; and its
    /// transform.
    pub alpha_multiply: Option<u64>,
    pub alpha_multiply_transform: [f32; 4],
    /// `postprocess[0].blend_mode`: opaque, or a blend drawn in the sorted
    /// transparent pass.
    pub blend_mode: BlendMode,
    /// `material_model=glass`: `fresnel_coefficient`,
    /// `fresnel_curve_steepness`, `fresnel_curve_bias`, which its alpha
    /// reads.
    pub fresnel: Option<[f32; 3]>,
    /// The halogram's edge fade.
    pub edge_fade: Option<EdgeFade>,
    /// The atmosphere its render method draws under (a sky material's,
    /// `shader_flags` bit 1 and `custom_fog_setting_index`); `None` for
    /// none.
    pub atmosphere: Option<Atmosphere>,
    /// The camera settings, including a single default setting when
    /// the level has no palette. Slot `k` is the setting a
    /// cluster whose slot is `k` draws under ([`Halo3Shader::atmosphere_at`]);
    /// slot 0 is the setting a cluster naming none takes, and
    /// [`Self::atmosphere`] holds it too. Empty when the selection does not
    /// follow the camera's cluster.
    pub camera_atmospheres: Vec<Atmosphere>,
    /// A decal's distance fade, the `decs` `distance_fade_range`: fully
    /// drawn nearer than the start, gone past the end (world units).
    pub fade: Option<[f32; 2]>,
    /// `bump_mapping=detail`'s second bump map.
    pub detail_bump: Option<DetailBump>,
    /// Terrain's `detail_bump_m_<i>` in original blend channel order.
    pub terrain_bumps: [Option<DetailBump>; LAYERS],
    /// `parallax=simple` or `interpolated`.
    pub parallax: Option<Parallax>,
    /// Terrain highlights in blend channel order, including gaps.
    pub terrain_specular: [Option<TerrainSpecular>; LAYERS],
    /// Terrain Fresnel and tint parameters and an optional environment map.
    pub env: Option<TerrainEnv>,
    /// Constant-parameter Cook–Torrance reflection on standard materials.
    pub cook: Option<CookTorrance>,
    /// Charted standard material with two-lobe Phong reflection.
    pub phong: Option<TwoLobePhong>,
    /// A foliage material's wind sway: its `animation_amplitude_horizontal`
    /// (world units); the vertex stage moves each vertex by it
    /// (docs/games/h3/materials.md, "Foliage").
    pub sway: Option<f32>,
    /// The self-illumination's colours that move with time: `color`,
    /// `colors[0]` and `colors[1]` of [`SelfIllum`], in that order; `None`
    /// holds the colour still.
    pub colour_fns: [Option<ColourFn>; 3],
    /// The halogram's `overlay`.
    pub overlay: Option<Overlay>,
    /// The halogram's `warp=from_texture`.
    pub warp: Option<Warp>,
    /// Translation x and y ramps for the detail, second and third maps,
    /// including the three layers of a waterfall.
    pub scroll: Option<[Ramp; 6]>,
    /// Whether the first layer's base map, and the self-illumination's
    /// first map, are the texture camera's picture while a camera is on. The
    /// map the key names is what is there without one.
    pub screens: [bool; 2],
}

impl Default for Halo3Shader {
    fn default() -> Self {
        Self {
            family: Family::Standard,
            page: None,
            per_vertex: false,
            albedo_color: [1.0; 4],
            layers: vec![Layer::default()],
            blend: None,
            blend_transform: [1.0, 1.0, 0.0, 0.0],
            self_illum: None,
            albedo: Albedo::Default,
            second: None,
            second_transform: [1.0, 1.0, 0.0, 0.0],
            mask_colors: [[1.0; 4]; 3],
            third: None,
            third_transform: [1.0, 1.0, 0.0, 0.0],
            alpha_test: None,
            alpha_test_transform: [1.0, 1.0, 0.0, 0.0],
            alpha_multiply: None,
            alpha_multiply_transform: [1.0, 1.0, 0.0, 0.0],
            blend_mode: BlendMode::OPAQUE,
            fresnel: None,
            edge_fade: None,
            atmosphere: None,
            camera_atmospheres: Vec::new(),
            fade: None,
            detail_bump: None,
            terrain_bumps: [None; LAYERS],
            parallax: None,
            terrain_specular: [None; LAYERS],
            env: None,
            cook: None,
            phong: None,
            sway: None,
            colour_fns: [None; 3],
            overlay: None,
            warp: None,
            scroll: None,
            screens: [false; 2],
        }
    }
}

fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(b[at..at + 4].try_into().expect("4 bytes"))
}

fn vec4_at(b: &[u8], at: usize) -> [f32; 4] {
    std::array::from_fn(|k| f32_at(b, at + 4 * k))
}

fn key_at(b: &[u8], at: usize) -> Option<u64> {
    let k = u64::from_le_bytes(b[at..at + 8].try_into().expect("8 bytes"));
    (k != 0).then_some(k)
}

impl Halo3Shader {
    /// The atmosphere a draw takes when the camera's cluster is in `slot`:
    /// that slot's of [`Self::camera_atmospheres`] (slot 0 for a slot past
    /// the table, as a cluster naming none), else [`Self::atmosphere`].
    pub fn atmosphere_at(&self, slot: u8) -> Option<Atmosphere> {
        match self.camera_atmospheres.as_slice() {
            [] => self.atmosphere,
            t => pick_atmosphere(t, slot),
        }
    }

    /// Reads a root of [`ROOT`] bytes; `None` for a short root, an unknown
    /// family, conflicting family parameters or no drawn layer.
    pub fn parse(b: &[u8]) -> Option<Self> {
        if b.len() < ROOT {
            return None;
        }
        let family = Family::from_raw(u16::from_le_bytes([b[0], b[1]]))?;
        let flags = u16::from_le_bytes([b[2], b[3]]);
        let page = i32::from_le_bytes(b[4..8].try_into().ok()?);
        let count = (0..LAYERS).rev().find(|i| flags & (1 << (4 + i)) != 0).map_or(0, |i| i + 1);
        let layers: Vec<Layer> = (0..count)
            .map(|i| {
                let at = layer_at(i);
                Layer {
                    drawn: flags & (1 << (4 + i)) != 0,
                    bump: flags & (1 << i) != 0,
                    transforms: std::array::from_fn(|k| vec4_at(b, at + 16 * k)),
                    maps: std::array::from_fn(|k| key_at(b, at + 0x30 + 8 * k)),
                    diffuse_coefficient: f32_at(b, at + 0x48),
                }
            })
            .collect();
        if layers.is_empty() {
            return None;
        }
        let glow = Glow::from_raw(u32::from_le_bytes(b[GLOW..GLOW + 4].try_into().ok()?))?;
        let extras = u32::from_le_bytes(b[EXTRAS..EXTRAS + 4].try_into().ok()?);
        let mut terrain_bumps = [None; LAYERS];
        if extras & TERRAIN_BUMPS_FLAG != 0 {
            if family != Family::Terrain || extras & 16 != 0 || layers.iter().filter(|l| l.drawn).count() == LAYERS {
                return None;
            }
            for (i, detail) in terrain_bumps.iter_mut().enumerate() {
                let at = TERRAIN_BUMPS + 24 * i;
                if let Some(key) = key_at(b, at + 16) {
                    if !layers.get(i).is_some_and(|l| l.drawn && l.bump) {
                        return None;
                    }
                    *detail = Some(DetailBump { transform: vec4_at(b, at), map: Some(key) });
                }
            }
        }
        let mut terrain_specular = [None; LAYERS];
        for (i, slot) in terrain_specular.iter_mut().enumerate() {
            if extras & (TERRAIN_SPECULAR_BIT << i) == 0 {
                continue;
            }
            if family != Family::Terrain || extras & (4 | 64) != 4 || !layers.get(i).is_some_and(|l| l.drawn) {
                return None;
            }
            let at = TERRAIN_SPECULAR + 20 * i;
            let [coefficient, power, area, analytical] = vec4_at(b, at);
            *slot = Some(TerrainSpecular { coefficient, power, area, analytical, albedo_blend: f32_at(b, at + 16) });
        }
        // The terrain cube and both standard BRDFs share the same bytes.
        if (extras & (4 | 128 | PHONG_FLAG)).count_ones() > 1
            || (extras & (128 | PHONG_FLAG) != 0 && family != Family::Standard)
            || (extras & PHONG_DYNAMIC != 0 && extras & PHONG_FLAG == 0)
            || (extras & 256 != 0 && extras & 128 == 0)
        {
            return None;
        }
        Some(Self {
            family,
            page: u32::try_from(page).ok(),
            per_vertex: flags & 1 << 13 != 0,
            albedo_color: vec4_at(b, 0x08),
            layers,
            blend: key_at(b, 0x28),
            blend_transform: vec4_at(b, 0x18),
            self_illum: (flags & 1 << 8 != 0).then(|| SelfIllum {
                detail: flags & 1 << 9 != 0,
                color: vec4_at(b, SELF_ILLUM),
                transforms: [vec4_at(b, SELF_ILLUM + 0x10), vec4_at(b, SELF_ILLUM + 0x20)],
                maps: [key_at(b, SELF_ILLUM + 0x30), key_at(b, SELF_ILLUM + 0x38)],
                intensity: f32_at(b, SELF_ILLUM + 0x40),
                times_diffuse: (flags & 1 << 10 != 0).then(|| f32_at(b, TIMES_DIFFUSE)),
                frame: FrameInput::from_raw(u16::from_le_bytes([b[FRAME], b[FRAME + 1]])),
                glow,
                colors: [vec4_at(b, GLOW + 0x24), vec4_at(b, GLOW + 0x34)],
                scalars: std::array::from_fn(|k| f32_at(b, GLOW + 4 + 4 * k)),
                animation: std::array::from_fn(|k| std::array::from_fn(|j| f32_at(b, ANIMATION + 12 * k + 4 * j))),
            }),
            albedo: Albedo::from_raw(u32::from_le_bytes(b[ALBEDO_OPTION..ALBEDO_OPTION + 4].try_into().ok()?))?,
            mask_colors: [vec4_at(b, ALBEDO), vec4_at(b, ALBEDO + 0x10), vec4_at(b, ALBEDO + 0x20)],
            second_transform: vec4_at(b, ALBEDO + 0x30),
            alpha_test_transform: vec4_at(b, ALBEDO + 0x40),
            second: key_at(b, ALBEDO + 0x50),
            alpha_test: (flags & 1 << 12 != 0).then(|| key_at(b, ALBEDO + 0x58)),
            alpha_multiply: key_at(b, MULTIPLY + 0x10),
            alpha_multiply_transform: vec4_at(b, MULTIPLY),
            blend_mode: BlendMode(u8::try_from(u32::from_le_bytes(b[BLEND..BLEND + 4].try_into().ok()?)).ok()?),
            fresnel: (flags & 1 << 14 != 0).then(|| std::array::from_fn(|k| f32_at(b, FRESNEL + 4 * k))),
            edge_fade: (flags & 1 << 15 != 0).then(|| EdgeFade {
                edge_tint: std::array::from_fn(|k| f32_at(b, EDGE_FADE + 4 * k)),
                center_tint: std::array::from_fn(|k| f32_at(b, EDGE_FADE + 12 + 4 * k)),
                power: f32_at(b, EDGE_FADE + 24),
            }),
            third: key_at(b, THIRD + 0x10),
            third_transform: vec4_at(b, THIRD),
            atmosphere: (u32::from_le_bytes(b[FLAGS2..FLAGS2 + 4].try_into().ok()?) & 1 != 0)
                .then(|| std::array::from_fn(|k| vec4_at(b, ATMOSPHERE + 16 * k))),
            camera_atmospheres: if u32::from_le_bytes(b[FLAGS2..FLAGS2 + 4].try_into().ok()?) & 4 != 0 {
                let n = u32::from_le_bytes(b[CAMERA..CAMERA + 4].try_into().ok()?) as usize;
                if n == 0 || n > CAMERA_SLOTS {
                    return None;
                }
                (0..n).map(|s| std::array::from_fn(|k| vec4_at(b, CAMERA + 16 + 112 * s + 16 * k))).collect()
            } else {
                Vec::new()
            },
            fade: (u32::from_le_bytes(b[FLAGS2..FLAGS2 + 4].try_into().ok()?) & 2 != 0)
                .then(|| [f32_at(b, DECAL_FADE), f32_at(b, DECAL_FADE + 4)]),
            terrain_bumps,
            detail_bump: (extras & 1 != 0).then(|| DetailBump { transform: vec4_at(b, DETAIL_BUMP), map: key_at(b, DETAIL_BUMP + 0x10) }),
            parallax: (extras & 2 != 0).then(|| Parallax {
                transform: vec4_at(b, PARALLAX),
                map: key_at(b, PARALLAX + 0x10),
                scale: f32_at(b, PARALLAX + 0x18),
                interpolated: b[PARALLAX + 0x1c] == 2,
            }),
            terrain_specular,
            env: (extras & 4 != 0).then(|| TerrainEnv {
                map: key_at(b, TERRAIN_ENV),
                tint: std::array::from_fn(|k| f32_at(b, TERRAIN_ENV + 8 + 4 * k)),
                layers: std::array::from_fn(|l| std::array::from_fn(|k| f32_at(b, TERRAIN_ENV + 0x14 + 0x14 * l + 4 * k))),
            }),
            cook: (extras & 128 != 0).then(|| {
                let [coefficient, roughness, area, analytical] = vec4_at(b, COOK);
                let [r, g, b0, albedo_blend] = vec4_at(b, COOK + 16);
                let [x, y, z, environment] = vec4_at(b, COOK + 32);
                CookTorrance {
                    coefficient,
                    roughness,
                    area,
                    analytical,
                    tint: [r, g, b0],
                    albedo_blend,
                    fresnel: [x, y, z],
                    environment,
                    dynamic: (extras & 256 != 0).then(|| vec4_at(b, COOK + 48)),
                }
            }),
            phong: (extras & PHONG_FLAG != 0).then(|| {
                let [coefficient, area, analytical, environment] = vec4_at(b, PHONG);
                let [r, g, blue, normal_power] = vec4_at(b, PHONG + 16);
                let [x, y, z, glancing_power] = vec4_at(b, PHONG + 32);
                let [fresnel_steepness, albedo_blend, anti_shadow, _] = vec4_at(b, PHONG + 48);
                TwoLobePhong {
                    coefficient,
                    area,
                    analytical,
                    environment,
                    normal_tint: [r, g, blue],
                    normal_power,
                    glancing_tint: [x, y, z],
                    glancing_power,
                    fresnel_steepness,
                    albedo_blend,
                    anti_shadow,
                    dynamic: (extras & PHONG_DYNAMIC != 0).then(|| vec4_at(b, PHONG + 64)),
                }
            }),
            sway: (extras & 8 != 0).then(|| f32_at(b, SWAY)),
            colour_fns: std::array::from_fn(|k| ColourFn::get(&b[COLOUR_FNS + COLOUR_FN_SIZE * k..COLOUR_FNS + COLOUR_FN_SIZE * (k + 1)])),
            overlay: if extras & 16 != 0 {
                Some(Overlay {
                    kind: OverlayKind::from_raw(u32::from_le_bytes(b[OVERLAY..OVERLAY + 4].try_into().ok()?))?,
                    tint: vec4_at(b, OVERLAY + 4),
                    intensity: f32_at(b, OVERLAY + 0x14),
                    maps: std::array::from_fn(|k| key_at(b, OVERLAY + 0x18 + 8 * k)),
                    transforms: std::array::from_fn(|k| vec4_at(b, OVERLAY + 0x30 + 16 * k)),
                })
            } else {
                None
            },
            warp: (extras & 32 != 0).then(|| Warp {
                transform: vec4_at(b, WARP),
                map: key_at(b, WARP + 0x10),
                amount: [f32_at(b, WARP + 0x18), f32_at(b, WARP + 0x1c)],
            }),
            scroll: (extras & 64 != 0)
                .then(|| std::array::from_fn(|k| std::array::from_fn(|j| f32_at(b, SCROLL + 12 * k + 4 * j)))),
            screens: [0, 1].map(|i| extras & (SCREEN_BIT << i) != 0),
        })
    }

    /// The root's bytes; layers past [`LAYERS`] are left out.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = vec![0u8; ROOT];
        b[0..2].copy_from_slice(&(self.family as u16).to_le_bytes());
        let mut flags = 0u16;
        for (i, l) in self.layers.iter().take(LAYERS).enumerate() {
            if l.drawn {
                flags |= 1 << (4 + i);
            }
            if l.bump {
                flags |= 1 << i;
            }
        }
        if let Some(s) = &self.self_illum {
            flags |= 1 << 8;
            if s.detail {
                flags |= 1 << 9;
            }
            if s.times_diffuse.is_some() {
                flags |= 1 << 10;
            }
        }
        if self.alpha_test.is_some() {
            flags |= 1 << 12;
        }
        if self.per_vertex {
            flags |= 1 << 13;
        }
        if self.fresnel.is_some() {
            flags |= 1 << 14;
        }
        if self.edge_fade.is_some() {
            flags |= 1 << 15;
        }
        b[2..4].copy_from_slice(&flags.to_le_bytes());
        let page = self.page.map_or(-1, |p| p as i32);
        b[4..8].copy_from_slice(&page.to_le_bytes());
        let put = |b: &mut [u8], at: usize, v: [f32; 4]| {
            for (k, x) in v.iter().enumerate() {
                b[at + 4 * k..at + 4 * k + 4].copy_from_slice(&x.to_le_bytes());
            }
        };
        put(&mut b, 0x08, self.albedo_color);
        put(&mut b, 0x18, self.blend_transform);
        b[0x28..0x30].copy_from_slice(&self.blend.unwrap_or(0).to_le_bytes());
        for (i, l) in self.layers.iter().take(LAYERS).enumerate() {
            let at = layer_at(i);
            for (k, t) in l.transforms.iter().enumerate() {
                put(&mut b, at + 16 * k, *t);
            }
            for (k, m) in l.maps.iter().enumerate() {
                b[at + 0x30 + 8 * k..at + 0x38 + 8 * k].copy_from_slice(&m.unwrap_or(0).to_le_bytes());
            }
            b[at + 0x48..at + 0x4c].copy_from_slice(&l.diffuse_coefficient.to_le_bytes());
        }
        if let Some(s) = &self.self_illum {
            put(&mut b, SELF_ILLUM, s.color);
            put(&mut b, SELF_ILLUM + 0x10, s.transforms[0]);
            put(&mut b, SELF_ILLUM + 0x20, s.transforms[1]);
            for (k, m) in s.maps.iter().enumerate() {
                b[SELF_ILLUM + 0x30 + 8 * k..SELF_ILLUM + 0x38 + 8 * k].copy_from_slice(&m.unwrap_or(0).to_le_bytes());
            }
            b[SELF_ILLUM + 0x40..SELF_ILLUM + 0x44].copy_from_slice(&s.intensity.to_le_bytes());
            if let Some(blend) = s.times_diffuse {
                b[TIMES_DIFFUSE..TIMES_DIFFUSE + 4].copy_from_slice(&blend.to_le_bytes());
            }
            if let Some(input) = s.frame {
                b[FRAME..FRAME + 2].copy_from_slice(&(input as u16).to_le_bytes());
            }
            b[GLOW..GLOW + 4].copy_from_slice(&(s.glow as u32).to_le_bytes());
            for (k, x) in s.scalars.iter().enumerate() {
                b[GLOW + 4 + 4 * k..GLOW + 8 + 4 * k].copy_from_slice(&x.to_le_bytes());
            }
            put(&mut b, GLOW + 0x24, s.colors[0]);
            put(&mut b, GLOW + 0x34, s.colors[1]);
            for (k, r) in s.animation.iter().enumerate() {
                for (j, x) in r.iter().enumerate() {
                    b[ANIMATION + 12 * k + 4 * j..ANIMATION + 12 * k + 4 + 4 * j].copy_from_slice(&x.to_le_bytes());
                }
            }
        }
        b[BLEND..BLEND + 4].copy_from_slice(&u32::from(self.blend_mode.0).to_le_bytes());
        b[ALBEDO_OPTION..ALBEDO_OPTION + 4].copy_from_slice(&(self.albedo as u32).to_le_bytes());
        let floats = |b: &mut [u8], at: usize, v: &[f32]| {
            for (k, x) in v.iter().enumerate() {
                b[at + 4 * k..at + 4 * k + 4].copy_from_slice(&x.to_le_bytes());
            }
        };
        if let Some(f) = &self.fresnel {
            floats(&mut b, FRESNEL, f);
        }
        if let Some(e) = &self.edge_fade {
            floats(&mut b, EDGE_FADE, &e.edge_tint);
            floats(&mut b, EDGE_FADE + 12, &e.center_tint);
            floats(&mut b, EDGE_FADE + 24, &[e.power]);
        }
        for (k, c) in self.mask_colors.iter().enumerate() {
            put(&mut b, ALBEDO + 0x10 * k, *c);
        }
        put(&mut b, ALBEDO + 0x30, self.second_transform);
        put(&mut b, ALBEDO + 0x40, self.alpha_test_transform);
        b[ALBEDO + 0x50..ALBEDO + 0x58].copy_from_slice(&self.second.unwrap_or(0).to_le_bytes());
        b[ALBEDO + 0x58..ALBEDO + 0x60].copy_from_slice(&self.alpha_test.flatten().unwrap_or(0).to_le_bytes());
        put(&mut b, MULTIPLY, self.alpha_multiply_transform);
        b[MULTIPLY + 0x10..MULTIPLY + 0x18].copy_from_slice(&self.alpha_multiply.unwrap_or(0).to_le_bytes());
        put(&mut b, THIRD, self.third_transform);
        b[THIRD + 0x10..THIRD + 0x18].copy_from_slice(&self.third.unwrap_or(0).to_le_bytes());
        let mut flags2 = 0u32;
        if let Some(a) = &self.atmosphere {
            flags2 |= 1;
            for (k, c) in a.iter().enumerate() {
                put(&mut b, ATMOSPHERE + 16 * k, *c);
            }
        }
        if !self.camera_atmospheres.is_empty() {
            flags2 |= 4;
            let n = self.camera_atmospheres.len().min(CAMERA_SLOTS);
            b[CAMERA..CAMERA + 4].copy_from_slice(&(n as u32).to_le_bytes());
            for (s, a) in self.camera_atmospheres.iter().take(n).enumerate() {
                for (k, c) in a.iter().enumerate() {
                    put(&mut b, CAMERA + 16 + 112 * s + 16 * k, *c);
                }
            }
        }
        if let Some(f) = &self.fade {
            flags2 |= 2;
            floats(&mut b, DECAL_FADE, f);
        }
        b[FLAGS2..FLAGS2 + 4].copy_from_slice(&flags2.to_le_bytes());
        let mut extras = 0u32;
        if let Some(d) = &self.detail_bump {
            extras |= 1;
            put(&mut b, DETAIL_BUMP, d.transform);
            b[DETAIL_BUMP + 0x10..DETAIL_BUMP + 0x18].copy_from_slice(&d.map.unwrap_or(0).to_le_bytes());
        }
        if let Some(p) = &self.parallax {
            extras |= 2;
            put(&mut b, PARALLAX, p.transform);
            b[PARALLAX + 0x10..PARALLAX + 0x18].copy_from_slice(&p.map.unwrap_or(0).to_le_bytes());
            b[PARALLAX + 0x18..PARALLAX + 0x1c].copy_from_slice(&p.scale.to_le_bytes());
            b[PARALLAX + 0x1c..PARALLAX + 0x20].copy_from_slice(&(if p.interpolated { 2u32 } else { 1 }).to_le_bytes());
        }
        if let Some(e) = &self.env {
            extras |= 4;
            b[TERRAIN_ENV..TERRAIN_ENV + 8].copy_from_slice(&e.map.unwrap_or(0).to_le_bytes());
            floats(&mut b, TERRAIN_ENV + 8, &e.tint);
            for (l, row) in e.layers.iter().enumerate() {
                floats(&mut b, TERRAIN_ENV + 0x14 + 0x14 * l, row);
            }
        }
        if let Some(cook) = self.cook.filter(|_| self.family == Family::Standard && self.env.is_none()) {
            extras |= 128;
            for (i, row) in cook.rows().iter().enumerate() {
                floats(&mut b, COOK + 16 * i, row);
            }
            if let Some(row) = cook.dynamic {
                extras |= 256;
                floats(&mut b, COOK + 48, &row);
            }
        }
        if let Some(phong) = self.phong.filter(|_| {
            self.family == Family::Standard && self.env.is_none() && self.cook.is_none()
        }) {
            extras |= PHONG_FLAG;
            for (i, row) in phong.rows().iter().enumerate() {
                floats(&mut b, PHONG + 16 * i, row);
            }
            if let Some(row) = phong.dynamic {
                extras |= PHONG_DYNAMIC;
                floats(&mut b, PHONG + 64, &row);
            }
        }
        if let Some(a) = self.sway {
            extras |= 8;
            b[SWAY..SWAY + 4].copy_from_slice(&a.to_le_bytes());
        }
        if self.family == Family::Terrain && self.overlay.is_none() {
            for (i, detail) in self.terrain_bumps.iter().enumerate() {
                let Some(DetailBump { map: Some(key), transform }) = detail else { continue };
                extras |= TERRAIN_BUMPS_FLAG;
                let at = TERRAIN_BUMPS + 24 * i;
                put(&mut b, at, *transform);
                b[at + 16..at + 24].copy_from_slice(&key.to_le_bytes());
            }
        }
        if let Some(o) = &self.overlay {
            extras |= 16;
            b[OVERLAY..OVERLAY + 4].copy_from_slice(&(o.kind as u32).to_le_bytes());
            put(&mut b, OVERLAY + 4, o.tint);
            b[OVERLAY + 0x14..OVERLAY + 0x18].copy_from_slice(&o.intensity.to_le_bytes());
            for (k, m) in o.maps.iter().enumerate() {
                b[OVERLAY + 0x18 + 8 * k..OVERLAY + 0x20 + 8 * k].copy_from_slice(&m.unwrap_or(0).to_le_bytes());
            }
            for (k, t) in o.transforms.iter().enumerate() {
                put(&mut b, OVERLAY + 0x30 + 16 * k, *t);
            }
        }
        if let Some(w) = &self.warp {
            extras |= 32;
            put(&mut b, WARP, w.transform);
            b[WARP + 0x10..WARP + 0x18].copy_from_slice(&w.map.unwrap_or(0).to_le_bytes());
            b[WARP + 0x18..WARP + 0x1c].copy_from_slice(&w.amount[0].to_le_bytes());
            b[WARP + 0x1c..WARP + 0x20].copy_from_slice(&w.amount[1].to_le_bytes());
        }
        if self.family == Family::Terrain {
            for (i, slot) in self.terrain_specular.iter().enumerate() {
                let Some(s) = slot else { continue };
                extras |= TERRAIN_SPECULAR_BIT << i;
                floats(&mut b, TERRAIN_SPECULAR + 20 * i, &[s.coefficient, s.power, s.area, s.analytical, s.albedo_blend]);
            }
        }
        if let Some(r) = &self.scroll {
            extras |= 64;
            for (k, ramp) in r.iter().enumerate() {
                floats(&mut b, SCROLL + 12 * k, ramp);
            }
        }
        for (i, _) in self.screens.iter().enumerate().filter(|(_, on)| **on) {
            extras |= SCREEN_BIT << i;
        }
        b[EXTRAS..EXTRAS + 4].copy_from_slice(&extras.to_le_bytes());
        for (k, f) in self.colour_fns.iter().enumerate() {
            if let Some(f) = f {
                f.put(&mut b[COLOUR_FNS + COLOUR_FN_SIZE * k..COLOUR_FNS + COLOUR_FN_SIZE * (k + 1)]);
            }
        }
        b
    }

    /// Every map key the material names: the blend map, each layer's, the
    /// self-illumination's, the second and third albedo maps, the alpha
    /// test map.
    pub fn map_keys(&self) -> impl Iterator<Item = u64> + '_ {
        self.blend
            .into_iter()
            .chain(self.layers.iter().flat_map(|l| l.maps.into_iter().flatten()))
            .chain(self.self_illum.iter().flat_map(|s| s.maps.into_iter().flatten()))
            .chain(self.second)
            .chain(self.third)
            .chain(self.alpha_test.flatten())
            .chain(self.alpha_multiply)
            .chain(self.detail_bump.and_then(|d| d.map))
            .chain(self.terrain_bumps.iter().flatten().filter_map(|d| d.map))
            .chain(self.parallax.and_then(|p| p.map))
            .chain(self.env.and_then(|e| e.map))
            .chain(self.overlay.iter().flat_map(|o| o.maps.into_iter().flatten()))
            .chain(self.warp.as_ref().and_then(|w| w.map))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terrain_lobes_do_not_alias_scrolls_or_the_camera_table() {
        let lobe = TerrainSpecular { coefficient: 1.0, power: 22.0, area: 0.8, analytical: 0.5, albedo_blend: 0.25 };
        let t = Halo3Shader {
            family: Family::Terrain,
            layers: vec![Layer::default(); 4],
            terrain_specular: [Some(lobe), None, None, Some(lobe)],
            env: Some(TerrainEnv { map: Some(23), tint: [1.0; 3], layers: [[1.0; 5]; 4] }),
            camera_atmospheres: vec![ATMOSPHERE_OFF],
            ..Default::default()
        };
        let mut bytes = t.to_bytes();
        assert_eq!(Halo3Shader::parse(&bytes), Some(t));
        bytes[EXTRAS] |= 64;
        assert!(Halo3Shader::parse(&bytes).is_none());
        bytes[EXTRAS] &= !(64 | 4);
        assert!(Halo3Shader::parse(&bytes).is_none());
    }

    #[test]
    fn terrain_details_cannot_alias_an_overlay_or_occupy_all_four_layers() {
        let mut terrain = Halo3Shader {
            family: Family::Terrain,
            layers: vec![Layer { bump: true, ..Default::default() }],
            ..Default::default()
        };
        terrain.terrain_bumps[0] = Some(DetailBump { map: Some(61), transform: [200.0, 700.0, 0.0, 0.0] });
        let mut bytes = terrain.to_bytes();
        assert_eq!(Halo3Shader::parse(&bytes), Some(terrain.clone()));
        bytes[EXTRAS] |= 16;
        assert!(Halo3Shader::parse(&bytes).is_none());
        terrain.layers[0].bump = false;
        assert!(Halo3Shader::parse(&terrain.to_bytes()).is_none());
        terrain.layers = vec![Layer { bump: true, ..Default::default() }; 4];
        assert!(Halo3Shader::parse(&terrain.to_bytes()).is_none());
    }

    #[test]
    fn a_stored_halo3_shader_reads_back() {
        let s = Halo3Shader {
            page: Some(0),
            albedo_color: [0.5, 0.25, 1.0, 1.0],
            layers: vec![Layer {
                drawn: true,
                bump: true,
                maps: [Some(map_key("levels\\a\\base")), None, Some(7)],
                transforms: [[2.0, 3.0, 0.5, 0.25], [8.0, 8.0, 0.0, 0.0], [1.0, 1.0, 0.0, 0.0]],
                diffuse_coefficient: 0.75,
            }],
            ..Default::default()
        };
        let b = s.to_bytes();
        assert_eq!(b.len(), ROOT);
        assert_eq!(Halo3Shader::parse(&b), Some(s.clone()));
        let none = Halo3Shader { page: None, ..s.clone() };
        assert_eq!(Halo3Shader::parse(&none.to_bytes()).unwrap().page, None);
        let vertex = Halo3Shader { page: None, per_vertex: true, ..s.clone() };
        assert_eq!(Halo3Shader::parse(&vertex.to_bytes()), Some(vertex));
        let mut bad = b.clone();
        bad[0..2].copy_from_slice(&7u16.to_le_bytes());
        assert_eq!(Halo3Shader::parse(&bad), None, "an unknown family");
        assert_eq!(Halo3Shader::parse(&b[..ROOT - 1]), None);
        let mut empty = b;
        empty[2..4].copy_from_slice(&0u16.to_le_bytes());
        assert_eq!(Halo3Shader::parse(&empty), None, "no layer");
    }

    #[test]
    fn a_terrain_keeps_its_layers_and_blend_map() {
        let layer = |k: u64, bump| Layer { drawn: true, bump, maps: [Some(k), Some(k + 1), bump.then_some(k + 2)], transforms: [[k as f32, 1.0, 0.0, 0.0]; 3], diffuse_coefficient: 1.0 };
        let t = Halo3Shader {
            family: Family::Terrain,
            page: Some(0),
            layers: vec![layer(10, true), layer(20, false), layer(30, true)],
            blend: Some(5),
            blend_transform: [1.0, 1.0, 0.0, 0.0],
            ..Default::default()
        };
        let back = Halo3Shader::parse(&t.to_bytes()).unwrap();
        assert_eq!(back, t);
        assert_eq!(back.map_keys().collect::<Vec<_>>(), [5, 10, 11, 12, 20, 21, 30, 31, 32]);
        // An off layer between drawn ones keeps its place.
        let mut gap = t.clone();
        gap.layers[1] = Layer { drawn: false, ..Default::default() };
        assert_eq!(Halo3Shader::parse(&gap.to_bytes()), Some(gap.clone()));
        // Off layers at the end are not kept.
        let mut tail = t.clone();
        tail.layers[2] = Layer { drawn: false, ..Default::default() };
        assert_eq!(Halo3Shader::parse(&tail.to_bytes()).unwrap().layers.len(), 2);
        // A four-material terrain keeps its fourth layer (at 0x200, flag
        // bits 3 and 7), beside the fields after the first three.
        let mut four = t;
        four.layers[1] = Layer { drawn: false, ..Default::default() };
        four.layers.push(layer(40, true));
        four.fresnel = Some([0.1, 2.0, 0.3]);
        four.edge_fade = Some(EdgeFade::default());
        let b = four.to_bytes();
        assert_eq!(u16::from_le_bytes([b[2], b[3]]) & 0x88, 0x88);
        let back = Halo3Shader::parse(&b).unwrap();
        assert_eq!(back, four);
        assert_eq!(back.map_keys().collect::<Vec<_>>(), [5, 10, 11, 12, 30, 31, 32, 40, 41, 42]);
    }

    #[test]
    fn animated_parameters_read_back() {
        let ramps = [[0.0, 1.0, 4.0], [0.0; 3], [0.25, -0.25, 2.0], [0.0; 3], [0.5, 3.0, 1.5]];
        let s = Halo3Shader { self_illum: Some(SelfIllum { animation: ramps, ..Default::default() }), ..Default::default() };
        let b = s.to_bytes();
        assert_eq!(b.len(), ROOT);
        let back = Halo3Shader::parse(&b).unwrap();
        assert_eq!(back.self_illum.unwrap().animation, ramps);
        // A still material stores zero periods.
        let still = Halo3Shader { self_illum: Some(SelfIllum::default()), ..Default::default() };
        assert_eq!(Halo3Shader::parse(&still.to_bytes()).unwrap().self_illum.unwrap().animation, [[0.0; 3]; 5]);
    }

    #[test]
    fn a_self_illumination_reads_back() {
        for detail in [false, true] {
            let s = Halo3Shader {
                self_illum: Some(SelfIllum {
                    detail,
                    maps: [Some(40), detail.then_some(41)],
                    transforms: [[2.0, 2.0, 0.0, 0.5], [8.0, 8.0, 0.25, 0.0]],
                    color: [1.0, 0.5, 0.25, 1.0],
                    intensity: 3.0,
                    times_diffuse: None,
                    frame: None,
                    glow: Glow::Map,
                    colors: [[1.0; 4]; 2],
                    scalars: [0.0; 8],
                    animation: [[0.0; 3]; 5],
                }),
                ..Default::default()
            };
            let back = Halo3Shader::parse(&s.to_bytes()).unwrap();
            assert_eq!(back, s);
            assert_eq!(back.map_keys().collect::<Vec<_>>(), if detail { vec![40, 41] } else { vec![40] });
        }
        assert_eq!(Halo3Shader::parse(&Halo3Shader::default().to_bytes()).unwrap().self_illum, None);
    }

    /// The glow kinds, their colours and scalars, and the multiply map read
    /// back, in regions that overlap none of the others.
    #[test]
    fn a_glow_and_a_multiply_map_read_back() {
        let plasma = Halo3Shader {
            self_illum: Some(SelfIllum {
                glow: Glow::Plasma,
                maps: [Some(40), Some(41)],
                color: [0.0, 0.1, 0.3, 1.0],
                colors: [[0.5, 0.25, 0.0, 1.0], [0.75, 0.5, 0.25, 0.5]],
                scalars: [16.0, 4.0, 32.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                intensity: 4.0,
                ..Default::default()
            }),
            third: Some(42),
            third_transform: [2.0, 2.0, 0.5, 0.0],
            alpha_test: Some(Some(51)),
            alpha_multiply: Some(52),
            alpha_multiply_transform: [3.0, 3.0, 0.25, 0.0],
            atmosphere: Some(ATMOSPHERE_OFF),
            ..Default::default()
        };
        let back = Halo3Shader::parse(&plasma.to_bytes()).unwrap();
        assert_eq!(back, plasma);
        assert_eq!(back.map_keys().collect::<Vec<_>>(), [40, 41, 42, 51, 52]);
        for (glow, raw) in [(Glow::Map, 0), (Glow::Plasma, 1), (Glow::ThreeChannel, 2), (Glow::Multilayer, 3), (Glow::MapAlpha, 4), (Glow::Meter, 5), (Glow::FromDiffuse, 6), (Glow::ScopeBlur, 7)] {
            assert_eq!(Glow::from_raw(raw), Some(glow));
            let s = Halo3Shader { self_illum: Some(SelfIllum { glow, ..Default::default() }), ..Default::default() };
            assert_eq!(Halo3Shader::parse(&s.to_bytes()).unwrap().self_illum.unwrap().glow, glow);
        }
        assert_eq!(Glow::from_raw(8), None);
        // A glow outside the eight is refused.
        let mut bad = plasma.to_bytes();
        bad[GLOW] = 9;
        assert_eq!(Halo3Shader::parse(&bad), None);
        let plain = Halo3Shader::parse(&Halo3Shader::default().to_bytes()).unwrap();
        assert_eq!((plain.alpha_multiply, plain.alpha_multiply_transform), (None, [1.0, 1.0, 0.0, 0.0]));
    }

    /// A foliage material's sway amplitude (`0x5b8`) reads back; none stays none.
    #[test]
    fn a_foliage_sway_reads_back() {
        let s = Halo3Shader { sway: Some(0.04), ..Default::default() };
        let b = s.to_bytes();
        assert_eq!(f32::from_le_bytes(b[0x5b8..0x5bc].try_into().unwrap()), 0.04);
        assert_eq!(Halo3Shader::parse(&b), Some(s));
        assert_eq!(Halo3Shader::parse(&Halo3Shader::default().to_bytes()).unwrap().sway, None);
    }

    /// The assault rifle's counter digit: the self-illumination map's
    /// frame follows `primary_ammunition_ones` (`0x1fc`), and reads back.
    #[test]
    fn a_self_illumination_frame_reads_back_and_picks_the_digit() {
        for input in [FrameInput::AmmunitionOnes, FrameInput::AmmunitionTens] {
            let s = Halo3Shader {
                self_illum: Some(SelfIllum { maps: [Some(40), None], frame: Some(input), ..Default::default() }),
                ..Default::default()
            };
            let b = s.to_bytes();
            assert_eq!(u16::from_le_bytes([b[0x1fc], b[0x1fd]]), input as u16);
            assert_eq!(Halo3Shader::parse(&b), Some(s));
        }
        assert_eq!(FrameInput::of_name("primary_ammunition_ones"), Some(FrameInput::AmmunitionOnes));
        assert_eq!(FrameInput::of_name("primary_ammunition_tens"), Some(FrameInput::AmmunitionTens));
        assert_eq!(FrameInput::of_name("heat"), Some(FrameInput::Heat));
        assert_eq!(FrameInput::of_name("ammo"), Some(FrameInput::Ammo));
        assert_eq!(FrameInput::of_name("compass"), Some(FrameInput::Compass));
        assert_eq!(FrameInput::of_name("shield"), None);
        // The vitalities are colour function inputs, not frame inputs.
        assert_eq!(FrameInput::of_name("shield_vitality"), None);
        assert_eq!(FrameInput::of_colour_name("shield_vitality"), Some(FrameInput::ShieldVitality));
        assert_eq!(FrameInput::of_colour_name("body_vitality"), Some(FrameInput::BodyVitality));
        assert_eq!(FrameInput::of_colour_name("heat"), Some(FrameInput::Heat));
        assert_eq!(FrameInput::of_name("random_glow"), None);
        assert_eq!(FrameInput::of_colour_name("random_glow"), Some(FrameInput::RandomGlow));
        assert_eq!(FrameInput::of_colour_name("talking"), Some(FrameInput::Talking));
        assert_eq!(FrameInput::of_colour_name("driver_seat_power"), Some(FrameInput::DriverSeatPower));
        assert_eq!(FrameInput::of_colour_name("occupied_boost"), Some(FrameInput::OccupiedBoost));
        assert_eq!(FrameInput::of_colour_name("variant"), None);
        for raw in 1..=11u16 {
            assert_eq!(FrameInput::from_raw(raw).map(|i| i as u16), Some(raw));
        }
        // Image 0 keeps the map's key; the others are their own.
        let k = map_key("objects\\weapons\\rifle\\battle_rifle\\bitmaps\\numbers_plate");
        assert_eq!(frame_key(k, 0), k);
        let keys: std::collections::HashSet<u64> = (0..10).map(|f| frame_key(k, f)).collect();
        assert_eq!(keys.len(), 10);
        assert!(!keys.contains(&0));
    }

    /// `self_illum_times_diffuse` keeps its blend (flag bit 10, `0x1f8`)
    /// beside the edge fade, and a plain self-illumination has none.
    #[test]
    fn a_self_illumination_times_diffuse_reads_back() {
        let s = Halo3Shader {
            albedo: Albedo::TwoChangeColor,
            self_illum: Some(SelfIllum { maps: [Some(40), None], intensity: 2.5, times_diffuse: Some(0.25), ..Default::default() }),
            edge_fade: Some(EdgeFade { edge_tint: [0.5; 3], center_tint: [1.0; 3], power: 3.0 }),
            ..Default::default()
        };
        let b = s.to_bytes();
        assert_eq!(u16::from_le_bytes([b[2], b[3]]) & 0x700, 0x500, "self-illuminated, times diffuse, not illum_detail");
        assert_eq!(f32::from_le_bytes(b[0x1f8..0x1fc].try_into().unwrap()), 0.25);
        assert_eq!(Halo3Shader::parse(&b), Some(s));
        let zero = Halo3Shader { self_illum: Some(SelfIllum { times_diffuse: Some(0.0), ..Default::default() }), ..Default::default() };
        assert_eq!(Halo3Shader::parse(&zero.to_bytes()).unwrap().self_illum.unwrap().times_diffuse, Some(0.0), "a blend of 0 is still times diffuse");
    }

    #[test]
    fn the_albedo_options_and_the_alpha_test_read_back() {
        for albedo in (0..13).map(|v| Albedo::from_raw(v).unwrap()) {
            let s = Halo3Shader {
                albedo,
                second: Some(50),
                second_transform: [4.0, 4.0, 0.5, 0.0],
                mask_colors: [[0.5; 4], [0.25; 4], [0.75, 0.5, 0.5, 1.0]],
                alpha_test: Some(Some(51)),
                alpha_test_transform: [2.0, 1.0, 0.0, 0.0],
                ..Default::default()
            };
            let back = Halo3Shader::parse(&s.to_bytes()).unwrap();
            assert_eq!(back, s);
            assert_eq!(back.map_keys().collect::<Vec<_>>(), [50, 51]);
        }
        // The option is the u32 at 0x168; one outside the thirteen is refused.
        let mut bad = Halo3Shader { albedo: Albedo::TwoChangeColor, ..Default::default() }.to_bytes();
        assert_eq!(u32::from_le_bytes(bad[0x168..0x16c].try_into().unwrap()), 4);
        bad[0x168] = 13;
        assert_eq!(Halo3Shader::parse(&bad), None);
        let no_map = Halo3Shader { alpha_test: Some(None), ..Default::default() };
        assert_eq!(Halo3Shader::parse(&no_map.to_bytes()).unwrap().alpha_test, Some(None));
        assert_eq!(Halo3Shader::parse(&Halo3Shader::default().to_bytes()).unwrap().alpha_test, None);
    }

    #[test]
    fn the_blend_mode_and_the_halogram_family_read_back() {
        for mode in 0..=10u8 {
            let s = Halo3Shader {
                family: Family::Halogram,
                blend_mode: BlendMode(mode),
                fresnel: (mode == 5).then_some([0.1, 10.0, 0.15]),
                edge_fade: (mode == 1).then_some(EdgeFade { edge_tint: [0.0, 0.0, 0.0], center_tint: [1.0, 0.5, 1.0], power: 2.0 }),
                ..Default::default()
            };
            let back = Halo3Shader::parse(&s.to_bytes()).unwrap();
            assert_eq!(back, s);
            assert_eq!(back.blend_mode.blended(), mode != 0);
        }
        assert_eq!(BlendMode::of_option("alpha_blend"), Some(BlendMode::ALPHA_BLEND));
        assert_eq!(BlendMode::of_option("pre_multiplied_alpha"), Some(BlendMode::PRE_MULTIPLIED_ALPHA));
        assert_eq!(BlendMode::of_option("additive"), Some(BlendMode::ADDITIVE));
        assert_eq!(BlendMode::of_option("maximum"), None);
        // A root written before the field reads as opaque.
        assert_eq!(Halo3Shader::parse(&Halo3Shader::default().to_bytes()).unwrap().blend_mode, BlendMode::OPAQUE);
    }

    /// A decal's family and fade read back beside the halogram's edge fade
    /// and the atmosphere: the regions do not overlap.
    #[test]
    fn a_decal_and_its_fade_read_back() {
        let s = Halo3Shader {
            family: Family::Decal,
            blend_mode: BlendMode::ALPHA_BLEND,
            layers: vec![Layer { bump: true, maps: [Some(5), None, Some(6)], ..Default::default() }],
            fade: Some([50.0, 60.0]),
            edge_fade: Some(EdgeFade { edge_tint: [0.5; 3], center_tint: [0.25; 3], power: 3.0 }),
            atmosphere: Some(ATMOSPHERE_OFF),
            ..Default::default()
        };
        let back = Halo3Shader::parse(&s.to_bytes()).unwrap();
        assert_eq!(back, s);
        assert_eq!(Family::from_raw(4), Some(Family::Decal));
        assert_eq!(Family::Decal.name(), "decal");
        assert_eq!(Halo3Shader::parse(&Halo3Shader::default().to_bytes()).unwrap().fade, None);
    }

    #[test]
    fn a_map_key_folds_case_and_is_never_zero() {
        assert_eq!(map_key("Levels\\Multi\\Base"), map_key("levels\\multi\\base"));
        assert_ne!(map_key("a"), map_key("b"));
        // FNV-1a's published value for "a".
        assert_eq!(map_key("a"), 0xaf63_dc4c_8601_ec8c);
        assert_ne!(map_key(""), 0);
    }

    /// A camera table reads back beside the atmosphere; a slot past the
    /// table takes slot 0, and a slot that draws none is `None`.
    #[test]
    fn a_camera_atmosphere_table_reads_back() {
        let slot = |v: f32| -> Atmosphere { std::array::from_fn(|k| [v, k as f32, 0.5, 100.0 + k as f32]) };
        let table = vec![slot(1.0), ATMOSPHERE_OFF, slot(3.0)];
        let s = Halo3Shader { atmosphere: Some(slot(1.0)), camera_atmospheres: table.clone(), ..Default::default() };
        let back = Halo3Shader::parse(&s.to_bytes()).unwrap();
        assert_eq!(back, s);
        assert_eq!(back.camera_atmospheres, table);
        assert_eq!(back.atmosphere_at(0), Some(slot(1.0)));
        assert_eq!(back.atmosphere_at(1), Some(ATMOSPHERE_OFF), "a slot whose setting draws none");
        assert_eq!(back.atmosphere_at(2), Some(slot(3.0)));
        assert_eq!(back.atmosphere_at(3), Some(slot(1.0)), "past the table: slot 0");
        assert_eq!(back.atmosphere_at(0xff), Some(slot(1.0)), "a cluster naming none: slot 0");
        let plain = Halo3Shader { atmosphere: Some(slot(5.0)), ..Default::default() };
        assert_eq!(plain.atmosphere_at(2), Some(slot(5.0)), "no table: the one atmosphere");
        let mut b = s.to_bytes();
        b[CAMERA..CAMERA + 4].copy_from_slice(&(CAMERA_SLOTS as u32 + 1).to_le_bytes());
        assert_eq!(Halo3Shader::parse(&b), None, "a count past the table");
    }

    #[test]
    fn a_stored_atmosphere_reads_back() {
        let a: Atmosphere = std::array::from_fn(|k| [k as f32, 0.5, -0.25, 100.0 + k as f32]);
        let s = Halo3Shader { atmosphere: Some(a), ..Default::default() };
        assert_eq!(Halo3Shader::parse(&s.to_bytes()), Some(s));
        assert_eq!(Halo3Shader::parse(&Halo3Shader::default().to_bytes()).unwrap().atmosphere, None);
        assert!(ATMOSPHERE_OFF[1][3] < 0.0, "c234.w below 0 skips the atmosphere");
    }

    /// The third map and the atmosphere read back beside a fourth layer:
    /// none of the regions overlap.
    #[test]
    fn the_third_map_atmosphere_and_layer_3_keep_apart() {
        let layer = |k: u64| Layer { drawn: true, bump: true, maps: [Some(k), Some(k + 1), Some(k + 2)], transforms: [[k as f32, 2.0, 3.0, 4.0]; 3], diffuse_coefficient: 0.5 };
        let s = Halo3Shader {
            family: Family::Terrain,
            layers: vec![layer(10), layer(20), layer(30), layer(40)],
            albedo: Albedo::ThreeDetailBlend,
            third: Some(77),
            third_transform: [2.0, 3.0, 0.5, 0.25],
            atmosphere: Some(std::array::from_fn(|k| [k as f32 + 1.0; 4])),
            ..Default::default()
        };
        let back = Halo3Shader::parse(&s.to_bytes()).unwrap();
        assert_eq!(back, s);
        assert!(back.map_keys().any(|k| k == 77));
        assert_eq!(Albedo::from_raw(9), Some(Albedo::FourChangeColor));
        assert_eq!(Albedo::from_raw(10), Some(Albedo::DecalChangeColor));
        assert_eq!(Albedo::from_raw(11), Some(Albedo::DecalFullyModulated));
        assert_eq!(Albedo::from_raw(12), Some(Albedo::Waterfall));
        assert_eq!(Albedo::from_raw(13), None);
    }

    #[test]
    fn detail_bump_parallax_and_colour_functions_read_back() {
        let f = ColourFn {
            periodic: true,
            wave: 2,
            count: 3,
            period: 0.0,
            frequency: 0.5,
            phase: 0.25,
            from: 0.0,
            to: 1.0,
            colours: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            input: 4,
            ..Default::default()
        };
        let ramp = ColourFn {
            periodic: false,
            wave: 0,
            count: 2,
            period: 4.0,
            input: 0,
            pieces: [[0.5, 0.0, 0.25], [f32::MAX, 2.0, -0.75], [0.0; 3]],
            piece_count: 2,
            ..f
        };
        let s = Halo3Shader {
            detail_bump: Some(DetailBump { map: Some(11), transform: [2.0, 3.0, 0.5, 0.25] }),
            parallax: Some(Parallax { map: Some(12), transform: [1.5, 1.5, 0.0, 0.0], scale: 0.02, interpolated: true }),
            colour_fns: [Some(f), None, Some(ramp)],
            self_illum: Some(SelfIllum::default()),
            ..Default::default()
        };
        let b = s.to_bytes();
        assert_eq!(b.len(), ROOT);
        let back = Halo3Shader::parse(&b).unwrap();
        assert_eq!(back, s);
        assert_eq!(back.map_keys().collect::<Vec<_>>(), [11, 12]);
        let simple = Halo3Shader { parallax: Some(Parallax { interpolated: false, ..s.parallax.unwrap() }), ..s.clone() };
        assert!(!Halo3Shader::parse(&simple.to_bytes()).unwrap().parallax.unwrap().interpolated);
        // A material with none of them stores none.
        let plain = Halo3Shader::parse(&Halo3Shader::default().to_bytes()).unwrap();
        assert_eq!((plain.detail_bump, plain.parallax, plain.colour_fns), (None, None, [None; 3]));
    }

    #[test]
    fn phong_keeps_both_lobes_separate_from_other_materials_and_sway() {
        for dynamic in [None, Some([0.4, 0.3, 0.2, 2.0])] {
            let phong = TwoLobePhong {
                coefficient: 0.25,
                area: 0.4,
                analytical: 1.0,
                environment: 0.5,
                normal_tint: [0.25, 0.75, 0.5],
                normal_power: 100.0,
                glancing_tint: [0.1, 0.2, 0.4],
                glancing_power: 10.0,
                fresnel_steepness: 5.0,
                albedo_blend: 0.75,
                anti_shadow: 0.15,
                dynamic,
            };
            let s = Halo3Shader {
                phong: Some(phong),
                sway: Some(0.2),
                ..Default::default()
            };
            let bytes = s.to_bytes();
            let back = Halo3Shader::parse(&bytes).unwrap();
            assert_eq!(back.phong, Some(phong));
            assert_eq!(back.sway, s.sway);
            assert_eq!((back.env, back.cook), (None, None));
            assert_eq!(back.map_keys().count(), 0);
            for collision in [4, 128] {
                let mut corrupt = bytes.clone();
                corrupt[EXTRAS] |= collision;
                assert!(Halo3Shader::parse(&corrupt).is_none());
            }
        }
        let mut orphan = Halo3Shader::default().to_bytes();
        orphan[EXTRAS..EXTRAS + 4].copy_from_slice(&PHONG_DYNAMIC.to_le_bytes());
        assert!(Halo3Shader::parse(&orphan).is_none());
    }

    #[test]
    fn cook_torrance_roundtrips_without_aliasing_the_terrain_cube() {
        let cook = CookTorrance {
            coefficient: 0.25, roughness: 0.3, area: 0.4, analytical: 1.0,
            tint: [0.25, 0.75, 0.5], albedo_blend: 0.75, fresnel: [0.1, 0.2, 0.4], environment: 0.5,
            dynamic: Some([0.4, 0.3, 0.2, 2.0]),
        };
        let s = Halo3Shader { cook: Some(cook), ..Default::default() };
        let mut bytes = s.to_bytes();
        let back = Halo3Shader::parse(&bytes).unwrap();
        assert_eq!(back.cook, Some(cook));
        assert_eq!(back.env, None);
        assert_eq!(back.map_keys().count(), 0);
        bytes[EXTRAS] |= 4;
        assert!(Halo3Shader::parse(&bytes).is_none());
        assert_eq!(Halo3Shader::parse(&Halo3Shader::default().to_bytes()).unwrap().cook, None);
    }

    #[test]
    fn a_terrains_environment_map_reads_back() {
        let env = TerrainEnv {
            map: Some(map_key("levels\\solo\\120_halo\\bitmaps\\cubemap")),
            tint: [1.0, 0.5, 0.25],
            layers: [[0.5, 5.0, 0.9, 0.8, 0.6], [1.0, 4.0, 0.1, 0.2, 0.3], [0.0; 5], [0.25, 6.0, 1.0, 1.0, 1.0]],
        };
        let s = Halo3Shader { family: Family::Terrain, env: Some(env), ..Default::default() };
        let back = Halo3Shader::parse(&s.to_bytes()).unwrap();
        assert_eq!(back.env, Some(env));
        assert_eq!(back.cook, None);
        assert_eq!(back.map_keys().collect::<Vec<_>>(), [env.map.unwrap()]);
        assert_eq!(Halo3Shader::parse(&Halo3Shader::default().to_bytes()).unwrap().env, None);
    }

    #[test]
    fn a_colour_graph_mixes_its_colours() {
        let f = ColourFn {
            periodic: false,
            wave: 0,
            count: 3,
            period: 4.0,
            frequency: 0.0,
            phase: 0.0,
            from: 0.0,
            to: 1.0,
            colours: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            pieces: [[f32::MAX, 1.0, 0.0], [0.0; 3], [0.0; 3]],
            piece_count: 1,
            ..Default::default()
        };
        assert_eq!(f.graph(0.0), [1.0, 0.0, 0.0]);
        assert_eq!(f.graph(0.5), [0.0, 1.0, 0.0]);
        assert_eq!(f.graph(1.0), [0.0, 0.0, 1.0]);
        assert_eq!(f.graph(0.25), [0.5, 0.5, 0.0]);
        let two = ColourFn { count: 2, ..f };
        assert_eq!(two.graph(0.5), [0.5, 0.5, 0.0]);
        // An identity spline runs 0 to 1 over its period and loops.
        assert_eq!(f.ramp_at(0.0), 0.0);
        assert_eq!(f.ramp_at(2.0), 0.5);
        assert_eq!(f.ramp_at(5.0), 0.25);
        let offset = ColourFn { period: 0.0, pieces: [[f32::MAX, 1.0, 0.75], [0.0; 3], [0.0; 3]], ..f };
        assert_eq!(offset.ramp_at(9.0), 0.75, "no period holds x at 0");
        // Two pieces: flat to 0.5, then rising (ghost_metal's occupied_boost).
        let two = ColourFn { pieces: [[0.5, 0.0, 0.0], [f32::MAX, 2.0, -1.0], [0.0; 3]], piece_count: 2, ..f };
        assert_eq!((two.piece_at(0.25), two.piece_at(0.75), two.piece_at(1.0)), (0.0, 0.5, 1.0));
    }

    #[test]
    fn the_maps_that_are_the_texture_camera_s_picture_read_back() {
        for screens in [[false, false], [true, false], [false, true], [true, true]] {
            let s = Halo3Shader { screens, ..Default::default() };
            assert_eq!(Halo3Shader::parse(&s.to_bytes()), Some(s));
        }
    }

    #[test]
    fn a_halograms_overlay_reads_back() {
        let s = Halo3Shader {
            family: Family::Halogram,
            self_illum: Some(SelfIllum { glow: Glow::ScopeBlur, maps: [Some(5), None], colors: [[0.1, 1.0, 0.1, 1.0]; 2], ..Default::default() }),
            overlay: Some(Overlay {
                kind: OverlayKind::MultiplyAndAdditiveDetail,
                tint: [0.5, 0.25, 1.0, 1.0],
                intensity: 2.0,
                maps: [Some(61), Some(62), None],
                transforms: [[1.0, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, 8.0], [1.0, 1.0, 0.0, 0.0]],
            }),
            ..Default::default()
        };
        let b = s.to_bytes();
        assert_eq!(b.len(), ROOT);
        let back = Halo3Shader::parse(&b).unwrap();
        assert_eq!(back, s);
        assert_eq!(back.map_keys().collect::<Vec<_>>(), [5, 61, 62]);
        assert_eq!(Halo3Shader::parse(&Halo3Shader::default().to_bytes()).unwrap().overlay, None);
        let warped = Halo3Shader { warp: Some(Warp { map: Some(70), transform: [5.0, 8.0, 0.0, 0.0], amount: [0.25, -0.5] }), ..s.clone() };
        let back = Halo3Shader::parse(&warped.to_bytes()).unwrap();
        assert_eq!(back, warped);
        assert_eq!(back.map_keys().collect::<Vec<_>>(), [5, 61, 62, 70]);
        let falling = Halo3Shader {
            albedo: Albedo::Waterfall,
            scroll: Some([[0.0, 1.0, 4.0], [0.0; 3], [0.0, -1.0, 8.0], [0.5, 0.5, 0.0], [0.0, 2.0, 2.0], [0.0; 3]]),
            ..s.clone()
        };
        assert_eq!(Halo3Shader::parse(&falling.to_bytes()), Some(falling));
        assert_eq!(Halo3Shader::parse(&Halo3Shader::default().to_bytes()).unwrap().scroll, None);
        let mut bad = b;
        bad[OVERLAY..OVERLAY + 4].copy_from_slice(&9u32.to_le_bytes());
        assert_eq!(Halo3Shader::parse(&bad), None, "an unknown overlay kind");
        assert_eq!(OverlayKind::from_raw(3), Some(OverlayKind::Multiply));
        let additive = Halo3Shader {
            overlay: Some(Overlay { kind: OverlayKind::Additive, maps: [None, Some(42), None], ..Default::default() }),
            ..s
        };
        assert_eq!(Halo3Shader::parse(&additive.to_bytes()), Some(additive));
    }
}
