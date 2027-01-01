//! Halo 3 level materials as the store's own Halo 3 shaders
//! (docs/games/h3/materials.md, "The stored material").
//!
//! A level `rmsh` or `rmtr` whose option set a native family covers
//! ([`family`]) is stored as a [`h3_tags::shader::Halo3Shader`] under a
//! key of group `rmsh`; every other material stays Halo 2's placeholder
//! `shad` ([`Coverage`] names each and why).
//!
//! | Halo 3 | Stored |
//! |---|---|
//! | `rmdf` categories and the material's `options` | the family ([`family`]), the layers and their bump flags |
//! | `postprocess[0].textures[i]` named by the template's `textures[i]` | `rmsh`: `base_map`, `detail_map`, `bump_map`, `self_illum_map`, `self_illum_detail_map`, `detail_map2` or `color_mask_map`, `detail_map3` or `detail_map_overlay`, `alpha_test_map`; `rmtr`: `blend_map` and `base_map_m_<i>`, `detail_map_m_<i>`, `bump_map_m_<i>`; each a texture pack key ([`h3_tags::shader::map_key`]) |
//! | `postprocess[0].float_constants[j]` named by the template's `float_constants[j]` | `albedo_color` (`rmtr`: `global_albedo_tint`), `diffuse_coefficient` (`rmtr`: `diffuse_coefficient_m_<i>`), `self_illum_color`, `self_illum_intensity`, `albedo_color2`, `albedo_color3`, `neutral_gray`; a texture's transform is the constant its `texture_transform_constant_index` names |
//! | the parts' lightmap chart | the key's chart suffix ([`Chart`]) and the stored page |
//!
//! The postprocess holds the values the game binds (defaults already
//! resolved), so the material's own `parameters` block is not read.

use std::io::{Read, Seek};

use h3_map::{FourCc, H3Map, TagId};
use map::FourCC;
use h3_tags::shader::{BlendMode, ColourFn, DetailBump, Family, Halo3Shader, INPUT_UNSEEN, Layer, Map, PIECES, Parallax};
use tags::repo::TagKey;

use crate::structure::key;
use crate::{Result, invalid};

/// The Halo 3 groups the native families read.
pub const RMSH: &str = "rmsh";
pub const RMTR: &str = "rmtr";
pub const RMHG: &str = "rmhg";
pub const RMFL: &str = "rmfl";
/// The custom shader (`shaders\custom`): `rmsh`'s layout and categories
/// with the options of `shaders\custom_options`
/// (docs/games/h3/materials.md, "Self-illumination options").
pub const RMCS: &str = "rmcs";
/// The decal shader (`shaders\decal`): a scenario decal's, and an object
/// model material's (docs/games/h3/materials.md, "The decal family").
pub const RMD: &str = "rmd ";
/// Source families in the same lookup order for export and level binding.
pub const GROUPS: [&str; 6] = [RMSH, RMTR, RMHG, RMFL, RMCS, RMD];

/// The picks of `shaders\foliage` that [`Family::Standard`] draws: every
/// retail foliage material's (Valhalla's pines and trees). Its albedo
/// entry point is the standard `albedo=default` one, byte for byte, with
/// the alpha test; its lighting entry points all multiply the albedo by
/// the vertex shader's SH diffuse irradiance, with no specular, no
/// self-illumination and no bump (docs/games/h3/materials.md, "Foliage").
pub const FOLIAGE: &[(&str, &[&str])] = &[("albedo", &["default"]), ("alpha_test", &["none", "simple"]), ("material_model", &["default"])];

/// What [`Family::Standard`] draws of a foliage material as a simpler
/// thing.
pub const FOLIAGE_APPROXIMATED: &[&str] = &[
    "foliage SH irradiance per vertex: lit per pixel",
];

/// The picks the [`Family::Terrain`] family draws: each `material_<i>`
/// diffuse, diffuse with highlights, or off. `material_3`'s drawn options are
/// the four-material ones ([`FOUR_MATERIAL_DIFFUSE`] and
/// [`FOUR_MATERIAL_SPECULAR`]). Only four simultaneous layers exclude
/// detail bumps. A fourth channel with a gap can still sample them.
/// `blending` and `environment_map` take any option; what is lost of them
/// is [`TERRAIN_LOSSES`].
pub const TERRAIN: &[(&str, &[&str])] = &[
    ("material_0", &["diffuse_only", "diffuse_plus_specular", "off"]),
    ("material_1", &["diffuse_only", "diffuse_plus_specular", "off"]),
    ("material_2", &["diffuse_only", "diffuse_plus_specular", "off"]),
    ("material_3", &["off", FOUR_MATERIAL_DIFFUSE, FOUR_MATERIAL_SPECULAR]),
];

/// `material_3`'s diffuse option of `shaders\terrain` (Riverworld's).
pub const FOUR_MATERIAL_DIFFUSE: &str = "diffuse_only_(four_material_shaders_disable_detail_bump)";
/// `material_3`'s diffuse and specular option of `shaders\terrain`.
pub const FOUR_MATERIAL_SPECULAR: &str = "diffuse_plus_specular_(four_material_shaders_disable_detail_bump)";

/// Whether a terrain `material_<i>` option draws specular: its
/// static_per_pixel reads `diffuse_coefficient_m_<i>`.
fn terrain_specular(option: &str) -> bool {
    option == "diffuse_plus_specular" || option == FOUR_MATERIAL_SPECULAR
}

/// What [`Family::Terrain`] does not draw of the materials it covers.
pub const TERRAIN_LOSSES: &[&str] = &[
    "specular response to local simple lights",
];

/// The picks the [`Family::Standard`] family draws: category and the
/// options it covers. A category not listed takes any option; what the
/// family leaves out of those is [`STANDARD_LOSSES`], and the options it
/// draws as a simpler one are [`APPROXIMATED`].
pub const STANDARD: &[(&str, &[&str])] = &[
    (
        "albedo",
        &[
            "default",
            "constant_color",
            "two_detail",
            "color_mask",
            "two_change_color",
            "four_change_color",
            "detail_blend",
            "two_detail_overlay",
            "two_detail_black_point",
            "three_detail_blend",
            "waterfall",
        ],
    ),
    ("bump_mapping", &["standard", "off", "detail"]),
    ("alpha_test", &["none", "simple", "multiply_map"]),
    ("self_illumination", &["off", "simple", "illum_detail", "self_illum_times_diffuse", "plasma", "3_channel_self_illum", "simple_with_alpha_mask", "meter", "from_diffuse"]),
    ("blend_mode", &["opaque", "additive", "multiply", "alpha_blend", "double_multiply", "pre_multiplied_alpha"]),
    ("parallax", &["off", "simple", "interpolated"]),
];

/// The `albedo` options whose third map takes the slot a plasma's
/// `alpha_mask_map` uses: the two do not draw together.
pub const THIRD_MAP_ALBEDOS: &[&str] = &["two_detail_overlay", "three_detail_blend", "waterfall"];

/// The picks the [`Family::Halogram`] family draws (docs/games/h3/materials.md,
/// "The halogram family").
pub const HALOGRAM: &[(&str, &[&str])] = &[
    ("albedo", &["default", "constant_color", "two_detail_overlay"]),
    ("self_illumination", &["simple", "illum_detail", "self_illum_times_diffuse", "multilayer_additive", "plasma", "from_diffuse", "scope_blur"]),
    ("blend_mode", &["opaque", "additive", "multiply", "alpha_blend", "double_multiply", "pre_multiplied_alpha"]),
    ("warp", &["none", "from_texture"]),
    ("overlay", &["none", "additive", "additive_detail", "multiply_and_additive_detail", "multiply"]),
    ("edge_fade", &["simple", "none"]),
];

/// The covered options [`Family::Standard`] draws as a simpler one:
/// category, option, and what is lost.
pub const APPROXIMATED: &[(&str, &str, &str)] = &[(
    "albedo",
    "waterfall",
    "albedo=waterfall's normal: its bump_map and bump_detail_map blend as bump_mapping=detail's do, not by the waterfall's own partial-derivative sum",
)];

/// What a material's animated colours lose: a colour function of an object
/// function the renderer has no value for (a `variant`, `health`; the weapon
/// functions, the vitalities, `random_glow`, `talking` and the driver seat's
/// power it has) reads the function at 0, and one of a kind not read is
/// drawn at its first value ([`colour_fn`]).
pub const COLOUR_LOSS_INPUT: &str = "colour functions of an object function the renderer has no value for (variant, health, stowed, engine_power, ...): drawn at the function's value 0";
pub const COLOUR_LOSS_KIND: &str = "colour functions that are not a transition, a periodic wave or a multi-spline (linear keys, splines, exponents), or a transition over time: drawn at their first values";

/// A texture's `external_texture_mode` (`postprocess[0].textures`) when its
/// image is the texture camera's picture, and not the bitmap it names.
pub const TEXTURE_CAMERA: i64 = 1;
/// The same for the picture through a scope: every material of it is a
/// scope's or a sight's, and nearly all have `calculate_z_camera` in their
/// `shader_flags`.
pub const SCOPE_CAMERA: i64 = 2;
/// What a material keeps of a picture the renderer doesn't give it: the
/// bitmap it names for when there is none.
pub const SCOPE_LOSS: &str = "the picture through a scope: the bitmap the material names is drawn";
pub const SCREEN_LOSS: &str = "the texture camera's picture in a map that is neither base_map nor self_illum_map (a visor's reflection): the bitmap the material names is used";
pub const TARGET_LOSS: &str = "a picture from a render target with no name: the bitmap the material names is drawn";
/// The maps that can be the texture camera's picture, in the order of
/// [`Halo3Shader::screens`].
pub const SCREEN_MAPS: [&str; 2] = ["base_map", "self_illum_map"];

/// What a material's own values draw as a simpler thing, on top of its
/// picks' [`approximations`]: the colour functions [`colour_fn`] could not
/// read, and the pictures of render targets it has no map for.
pub fn value_approximations(params: &Params) -> Vec<&'static str> {
    let mut out = Vec::new();
    if params.colour_lost.iter().any(|(_, l)| *l == ColourLost::Input) {
        out.push(COLOUR_LOSS_INPUT);
    }
    if params.colour_lost.iter().any(|(_, l)| *l == ColourLost::Kind) {
        out.push(COLOUR_LOSS_KIND);
    }
    for (name, mode) in &params.targets {
        let lost = match *mode {
            TEXTURE_CAMERA if SCREEN_MAPS.contains(&name.as_str()) => continue,
            TEXTURE_CAMERA => SCREEN_LOSS,
            SCOPE_CAMERA => SCOPE_LOSS,
            _ => TARGET_LOSS,
        };
        if !out.contains(&lost) {
            out.push(lost);
        }
    }
    out
}

/// What a family draws of `picks` as a simpler option.
pub fn approximations(picks: &[(String, String)]) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = APPROXIMATED
        .iter()
        .filter(|(c, o, _)| picks.iter().any(|(pc, po)| pc == c && po == o))
        .map(|(.., why)| *why)
        .collect();
    if picks.iter().any(|(c, o)| c == "environment_map" && o == "dynamic") {
        out.push("a terrain's dynamic environment_map: drawn from its authored cube bitmap, not a cube made at run time");
    }
    out
}

/// [`approximations`] of a render method of `group`: a foliage material
/// also names [`FOLIAGE_APPROXIMATED`].
pub fn approximations_of(group: FourCc, picks: &[(String, String)]) -> Vec<&'static str> {
    let mut out = approximations(picks);
    if FourCc::new(RMFL) == Some(group) {
        out.extend_from_slice(FOLIAGE_APPROXIMATED);
    }
    if FourCc::new(RMD) == Some(group) {
        out.extend(crate::decals::approximations(picks));
    }
    out
}

/// What [`Family::Standard`] does not draw of the materials it covers.
pub const STANDARD_LOSSES: &[&str] = &[
    "specular outside charted dynamic two_lobe_phong and constant object cook_torrance with diffuse alpha masks",
    "constant object cook_torrance area tables (drawn from the residual probe)",
    "environment_mapping outside dynamic charted two_lobe_phong and constant object cook_torrance",
    "simple (dynamic) lights",
];

/// A material's picks: each category with the option it picks.
pub type Picks = Vec<(String, String)>;

/// The family that draws a render method of `group` (`rmsh`, `rmtr`)
/// with `picks`, or why none does (the first category it does not cover).
pub fn family_for(group: &str, picks: &[(String, String)]) -> std::result::Result<Family, String> {
    match group {
        RMSH | RMCS => family(picks),
        RMTR => {
            for (category, allowed) in TERRAIN {
                let picked = picks.iter().find(|(c, _)| c == category).map_or("", |(_, o)| o.as_str());
                if !allowed.contains(&picked) {
                    return Err(format!("{category}={picked}"));
                }
            }
            if TERRAIN.iter().all(|(c, _)| picks.iter().any(|(pc, po)| pc == c && po == "off")) {
                return Err("material_0..3=off".into());
            }
            Ok(Family::Terrain)
        }
        RMHG => {
            for (category, allowed) in HALOGRAM {
                let picked = picks.iter().find(|(c, _)| c == category).map_or("", |(_, o)| o.as_str());
                if !allowed.contains(&picked) {
                    return Err(format!("{category}={picked}"));
                }
            }
            // Detail 2 shares the overlay map slot. Detail 3 shares
            // plasma's mask slot. Neither may replace a live sample.
            if picks.iter().any(|(c, o)| c == "albedo" && o == "two_detail_overlay")
                && picks.iter().any(|(c, o)| (c == "overlay" && o != "none")
                    || (c == "self_illumination" && o == "plasma"))
            {
                return Err("two_detail_overlay shares a texture slot with overlay or plasma".into());
            }
            Ok(Family::Halogram)
        }
        RMFL => {
            for (category, allowed) in FOLIAGE {
                let picked = picks.iter().find(|(c, _)| c == category).map_or("", |(_, o)| o.as_str());
                if !allowed.contains(&picked) {
                    return Err(format!("{category}={picked}"));
                }
            }
            Ok(Family::Standard)
        }
        RMD => crate::decals::family(picks),
        g => Err(format!("'{g}': no native family")),
    }
}

/// The family that draws an `rmsh` with `picks`, or why none does (the
/// first category it does not cover).
pub fn family(picks: &[(String, String)]) -> std::result::Result<Family, String> {
    for (category, allowed) in STANDARD {
        let picked = picks
            .iter()
            .find(|(c, _)| c == category)
            .map_or("", |(_, o)| o.as_str());
        if !allowed.contains(&picked) {
            return Err(format!("{category}={picked}"));
        }
    }
    // A plasma's alpha mask map is the third map's slot.
    let pick_of = |c: &str| picks.iter().find(|(pc, _)| pc == c).map_or("", |(_, o)| o.as_str());
    if pick_of("self_illumination") == "plasma" && THIRD_MAP_ALBEDOS.contains(&pick_of("albedo")) {
        return Err(format!("self_illumination=plasma with albedo={}", pick_of("albedo")));
    }
    Ok(Family::Standard)
}

/// Where a material's parts find their lighting: a bundle page their
/// lightmap coordinates address whole, the bundle's stream atlas their
/// lightmap coordinates address a texel of per vertex, or none (unlit:
/// the bundle's mean light). Part of the material's key, so each part's
/// material names its chart (docs/games/h3/lighting.md, "Draw to chart").
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Chart {
    Page(u32),
    Vertex,
    None,
}

impl Chart {
    /// The key suffix.
    pub fn suffix(self) -> String {
        match self {
            Chart::Page(p) => format!("@page{p}"),
            Chart::Vertex => "@vertex".into(),
            Chart::None => "@none".into(),
        }
    }

    /// A key path's chart and the path without it; `None` for a path with
    /// no chart suffix.
    pub fn split(path: &str) -> Option<(&str, Chart)> {
        let (base, tail) = path.rsplit_once('@')?;
        let chart = match tail {
            "vertex" => Chart::Vertex,
            "none" => Chart::None,
            t => Chart::Page(t.strip_prefix("page")?.parse().ok()?),
        };
        Some((base, chart))
    }
}

/// The store key of render method `path` drawn with `chart`.
pub fn chart_key(prefix: &str, path: &str, chart: Chart) -> TagKey {
    key(prefix, h3_tags::shader::GROUP, &format!("{path}{}", chart.suffix()))
}

/// A render method's postprocess values by the template's names.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Params {
    /// Float constants: name, value (`xyz`, `w`).
    pub floats: Vec<(String, [f32; 4])>,
    /// Textures: name, the bitmap's path (`None`: none), the float
    /// constant holding its transform (`None`: none).
    pub textures: Vec<(String, Option<String>, Option<usize>)>,
    /// The plasma mask's only component is stored in RGB by the texture pack.
    pub plasma_mask_luminance: bool,
    /// `blend_mode` (`+0x68`): the index default.xex's blend setter takes
    /// (docs/games/h3/materials.md, "Blend modes").
    pub blend_mode: BlendMode,
    /// Textures whose image a `frame_index` overlay picks: the texture's
    /// name and the overlay's `input_name` (docs/games/h3/materials.md,
    /// "Map frames").
    pub frames: Vec<(String, String)>,
    /// The `input_name` of each scalar overlay (type 0) of the
    /// postprocess: a meter's `meter_value` follows the first
    /// (docs/games/h3/materials.md, "Meters").
    pub scalar_overlays: Vec<String>,
    /// The animated parameters whose function moves ([`ramp_of`]): the
    /// parameter's name, the animation's type (0 value, 5 translation x,
    /// 6 translation y), its from and to values and its period
    /// (docs/games/h3/materials.md, "Animated parameters").
    pub animated: Vec<(String, i64, h3_tags::shader::Ramp)>,
    /// The colour parameters (animated type 1) that move with time
    /// ([`colour_fn`]): the parameter's name and its function.
    pub colour_fns: Vec<(String, ColourFn)>,
    /// The colour parameters whose function [`colour_fn`] could not read:
    /// the name and why. Each is drawn at its first value.
    pub colour_lost: Vec<(String, ColourLost)>,
    /// The textures whose image is a render target's: the name, and its
    /// `external_texture_mode` ([`TEXTURE_CAMERA`], [`SCOPE_CAMERA`]).
    pub targets: Vec<(String, i64)>,
}

/// Why a colour function is drawn at a first value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColourLost {
    /// It follows an object function (`input_name`) the renderer has no
    /// value for ([`INPUT_UNSEEN`]): it is read at 0.
    Input,
    /// Its type is not read.
    Kind,
}

/// What [`colour_fn`] makes of a colour parameter's function.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColourRead {
    /// It holds one colour: the postprocess constant is its value.
    Still,
    /// It moves with time.
    Moves(ColourFn),
    /// It is not read ([`ColourLost`]).
    Lost(ColourLost),
}

/// A colour parameter's animated function as Halo 3 stores it (big-endian,
/// `0x34` bytes or more; `0x20` for a constant): byte 0 the type (1
/// constant, 2 transition, 3 periodic, 8 multi-spline), byte 2 the colour
/// graph's colour count, the colours as `0x00RRGGBB` words at `+4`, `+8`,
/// `+0xc` and `+0x10` (a two-colour graph's second colour is the last, at
/// `+0x10`), `+0x1c` the bytes that follow. A periodic function holds its
/// wave at `+0x20` and `frequency`, `phase`, `minimum`, `maximum` at `+0x24`;
/// a transition its shape at `+0x20` and `from`, `to` at `+0x24`; a
/// multi-spline its piece count at `+0x20` and each piece's 16 bytes from
/// `+0x24` (a byte 4, 3 bytes of padding, the end of the piece's range of
/// x, its slope, its intercept) (docs/games/h3/materials.md, "Colour
/// functions"). `input` is the parameter's `input_name` (empty: time),
/// `period` its `time_period`.
pub fn colour_fn(function: &[u8], input: &str, period: f32) -> ColourRead {
    let be = |o: usize| function.get(o..o + 4).map(|b| u32::from_be_bytes(b.try_into().expect("4")));
    let f = |o: usize| be(o).map(f32::from_bits);
    let colour = |o: usize| -> Option<[f32; 3]> {
        let w = be(o)?;
        Some([(w >> 16) as u8, (w >> 8) as u8, w as u8].map(|c| f32::from(c) / 255.0))
    };
    let Some(&kind) = function.first() else { return ColourRead::Still };
    let count = function.get(2).copied().unwrap_or(0);
    if kind == 1 || count < 2 {
        return ColourRead::Still;
    }
    // An object function a draw can give ([`FrameInput`]), or one it has
    // no value for.
    let input = if input.is_empty() {
        0
    } else {
        h3_tags::shader::FrameInput::of_colour_name(input).map_or(INPUT_UNSEEN, |i| i as u8)
    };
    let colours = match (count, colour(4), colour(8), colour(0x10)) {
        (2, Some(a), _, Some(c)) => [a, c, [0.0; 3]],
        (3, Some(a), Some(b), Some(c)) => [a, b, c],
        _ => return ColourRead::Lost(ColourLost::Kind),
    };
    let base = ColourFn { count: count.min(3), period, input, to: 1.0, colours, ..Default::default() };
    match kind {
        3 => match (f(0x24), f(0x28), f(0x2c), f(0x30)) {
            (Some(frequency), Some(phase), Some(from), Some(to)) if function.len() >= 0x34 => {
                ColourRead::Moves(ColourFn { periodic: true, wave: function[0x20], frequency, phase, from, to, ..base })
            }
            _ => ColourRead::Lost(ColourLost::Kind),
        },
        // A transition of an object function; over time it has no period to
        // run by.
        2 => match (f(0x24), f(0x28)) {
            (Some(from), Some(to)) if function.len() >= 0x2c && input != 0 => {
                ColourRead::Moves(ColourFn { transition: true, wave: function[0x20], from, to, ..base })
            }
            _ => ColourRead::Lost(ColourLost::Kind),
        },
        8 => {
            let n = be(0x20).map_or(0, |n| n as usize);
            if n == 0 || n > PIECES || function.len() < 0x24 + 16 * n {
                return ColourRead::Lost(ColourLost::Kind);
            }
            let mut pieces = [[0.0f32; 3]; PIECES];
            for (k, p) in pieces.iter_mut().enumerate().take(n) {
                let at = 0x28 + 16 * k;
                *p = [f(at).unwrap_or(0.0), f(at + 4).unwrap_or(0.0), f(at + 8).unwrap_or(0.0)];
            }
            // Over time with no period the function holds its x at 0.
            if input == 0 && period <= 0.0 {
                return ColourRead::Still;
            }
            ColourRead::Moves(ColourFn { pieces, piece_count: n as u8, ..base })
        }
        _ => ColourRead::Lost(ColourLost::Kind),
    }
}

/// Kind 8 maps the input from its first value to its second. A scalar
/// transition (kind 2) with the linear shape and a unit input interval
/// represents the same ramp, as does a unit sawtooth (kind 3, wave 6)
/// on a looping clock. The payload follows the 0x20-byte header. `None`
/// for a constant (kind 1: it holds still), a function that does not move
/// (equal values) or a kind not read (other waves, spline, colour graphs:
/// drawn at their first values, named in [`APPROXIMATED`]).
pub fn ramp_of(function: &[u8]) -> Option<(f32, f32)> {
    let at = |o: usize| function.get(o..o + 4).map(|b| f32::from_be_bytes(b.try_into().expect("4")));
    match function.first()? {
        8 => {}
        // Only the single, uncoloured, linear transition. Other shapes
        // require the curve evaluator instead of a straight ramp.
        2 if function.len() == 0x2c && function[1..4] == [0x34, 0, 0]
            && function[0x1c..0x20] == 12u32.to_be_bytes()
            && function[0x20] == 0 && at(0x24)? == 0.0 && at(0x28)? == 1.0 => {}
        // Wave 6 is fract(x). h3_ramp already wraps t / period. The
        // frequency, phase and output interval must leave it unchanged.
        3 if function.len() == 0x34 && function[1..4] == [0x34, 0, 0]
            && function[0x1c..0x20] == 20u32.to_be_bytes()
            && function[0x20] == 6 && at(0x24)? == 1.0 && at(0x28)? == 0.0
            && at(0x2c)? == 0.0 && at(0x30)? == 1.0 => {}
        _ => return None,
    }
    let (from, to) = (at(4)?, at(8)?);
    (from != to && from.is_finite() && to.is_finite()).then_some((from, to))
}

impl Params {
    pub fn float(&self, name: &str) -> Option<[f32; 4]> {
        self.floats.iter().find(|(n, _)| n == name).map(|(_, v)| *v)
    }

    fn terrain_lobe(&self, i: usize) -> Option<h3_tags::shader::TerrainSpecular> {
        let scalar = |name| self.float(&format!("{name}_m_{i}")).map(|v| v[0])
            .filter(|v| v.is_finite() && *v >= 0.0);
        let tint = self.float(&format!("specular_tint_m_{i}"))?;
        let blend = scalar("albedo_specular_tint_blend")?;
        let power = scalar("specular_power")?;
        scalar("fresnel_curve_steepness")?;
        if power == 0.0 || blend > 1.0 || !tint[..3].iter().all(|v| v.is_finite() && *v >= 0.0) {
            return None;
        }
        Some(h3_tags::shader::TerrainSpecular {
            coefficient: scalar("specular_coefficient")?,
            power,
            area: scalar("area_specular_contribution")?,
            analytical: scalar("analytical_specular_contribution")?,
            albedo_blend: blend,
        })
    }

    // The charted opaque branch masks the specular lobes with base alpha.
    // Keep the authored anti-shadow control even when it is nonzero.
    fn phong(&self, picks: &[(String, String)]) -> Option<h3_tags::shader::TwoLobePhong> {
        let has = |name: &str, option: &str| picks.iter().any(|(k, v)| k == name && v == option);
        if !has("material_model", "two_lobe_phong")
            || !has("specular_mask", "specular_mask_from_diffuse")
            || !has("blend_mode", "opaque")
            || self.blend_mode != BlendMode::OPAQUE
        {
            return None;
        }
        let scalar = |name| self.float(name).map(|v| v[0]);
        let rgb = |name| self.float(name).map(|[r, g, b, _]| [r, g, b]);
        // The area and analytical lobes also exist without a cubemap.
        let (dynamic, environment) = if has("environment_mapping", "dynamic") {
            let [r, g, b] = rgb("env_tint_color")?;
            (Some([r, g, b, scalar("env_roughness_scale")?]), scalar("environment_map_specular_contribution")?)
        } else if has("environment_mapping", "none") {
            (None, 0.0)
        } else {
            return None;
        };
        let p = h3_tags::shader::TwoLobePhong {
            coefficient: scalar("specular_coefficient")?,
            area: scalar("area_specular_contribution")?,
            analytical: scalar("analytical_specular_contribution")?,
            environment,
            normal_tint: rgb("normal_specular_tint")?,
            normal_power: scalar("normal_specular_power")?,
            glancing_tint: rgb("glancing_specular_tint")?,
            glancing_power: scalar("glancing_specular_power")?,
            fresnel_steepness: scalar("fresnel_curve_steepness")?,
            albedo_blend: scalar("albedo_specular_tint_blend")?,
            anti_shadow: scalar("analytical_anti_shadow_control")?,
            dynamic,
        };
        (p.rows()
            .into_iter()
            .flatten()
            .chain(dynamic.into_iter().flatten())
            .all(|x| x.is_finite() && x >= 0.0)
            && p.normal_power > 0.0
            && p.glancing_power > 0.0
            && p.albedo_blend <= 1.0
            && p.anti_shadow <= 1.0)
            .then_some(p)
    }

    // static_sh, the constant material branch. The textured branch takes
    // its strengths and slope from material_texture instead of these slots.
    fn cook(&self, picks: &[(String, String)]) -> Option<h3_tags::shader::CookTorrance> {
        let has = |name: &str, option: &str| picks.iter().any(|(k, v)| k == name && v == option);
        let scalar = |name| self.float(name).map(|v| v[0]);
        let rgb = |name| self.float(name).map(|[r, g, b, _]| [r, g, b]);
        if !has("material_model", "cook_torrance")
            || !has("specular_mask", "specular_mask_from_diffuse")
            || !has("blend_mode", "opaque")
            || scalar("use_material_texture")? != 0.0
            || scalar("analytical_anti_shadow_control").unwrap_or(0.0) != 0.0
        {
            return None;
        }
        let environment = scalar("environment_map_specular_contribution").unwrap_or(0.0);
        let dynamic = if environment > 0.0 && has("environment_mapping", "dynamic") {
            rgb("env_tint_color").zip(scalar("env_roughness_scale"))
                .map(|([r, g, b], scale)| [r, g, b, scale])
                .filter(|row| row.iter().all(|x| x.is_finite() && *x >= 0.0))
        } else {
            None
        };
        let c = h3_tags::shader::CookTorrance {
            coefficient: scalar("specular_coefficient")?,
            roughness: scalar("roughness")?,
            area: scalar("area_specular_contribution")?,
            analytical: scalar("analytical_specular_contribution")?,
            tint: rgb("specular_tint")?,
            albedo_blend: scalar("albedo_blend")?,
            fresnel: rgb("fresnel_color")?,
            environment,
            dynamic,
        };
        (c.rows().into_iter().flatten().all(|x| x.is_finite() && x >= 0.0)
            && c.roughness > 0.0 && c.albedo_blend <= 1.0).then_some(c)
    }
}

/// What a stored material holds and the bitmaps it names: the blend map
/// first, then each layer's base, detail and bump, in the order of
/// [`Halo3Shader::map_keys`].
#[derive(Clone, Debug, PartialEq)]
pub struct Stored {
    pub shader: Halo3Shader,
    pub bitmaps: Vec<String>,
    /// The bitmaps (of `bitmaps`) whose image the draw picks
    /// ([`h3_tags::shader::FrameInput`]): the pack holds every image of
    /// them, each under its [`h3_tags::shader::frame_key`].
    pub framed: Vec<String>,
    /// The bitmaps (of `bitmaps`) that are cube maps the family reads
    /// whole (a terrain's `environment_map`): the pack stacks their faces
    /// ([`crate::water::texture`]).
    pub cubes: Vec<String>,
}

/// The stored material of `family` for `picks` and `params`, lit through
/// `chart`.
pub fn stored(family: Family, picks: &[(String, String)], params: &Params, chart: Chart) -> Stored {
    let mut shader = Halo3Shader {
        family,
        page: match chart {
            Chart::Page(p) => Some(p),
            Chart::Vertex | Chart::None => None,
        },
        per_vertex: chart == Chart::Vertex,
        layers: Vec::new(),
        blend_mode: params.blend_mode,
        ..Default::default()
    };
    let mut bitmaps = Vec::new();
    let mut framed = Vec::new();
    let mut cubes = Vec::new();
    // A texture's path and transform by its parameter name.
    let texture = |name: &str| -> Option<(Option<String>, Option<[f32; 4]>)> {
        let (_, path, transform) = params.textures.iter().find(|(n, ..)| n == name)?;
        let t = transform.and_then(|i| params.floats.get(i).map(|(_, v)| *v)).or_else(|| params.float(name));
        Some((path.clone(), t))
    };
    let layer = |names: [&str; 3], bump: bool, diffuse: Option<[f32; 4]>, bitmaps: &mut Vec<String>| {
        let mut l = Layer { bump, ..Default::default() };
        if let Some(d) = diffuse {
            l.diffuse_coefficient = d[0];
        }
        for (map, name) in [Map::Base, Map::Detail, Map::Bump].into_iter().zip(names) {
            if map == Map::Bump && !bump {
                continue;
            }
            let Some((path, t)) = texture(name) else { continue };
            if let Some(p) = &path {
                bitmaps.push(p.clone());
            }
            l.maps[map as usize] = path.as_deref().map(h3_tags::shader::map_key);
            if let Some(t) = t {
                l.transforms[map as usize] = t;
            }
        }
        l
    };
    match family {
        // The halogram reads the standard family's albedo and
        // self-illumination parameters by the same names.
        Family::Standard | Family::Halogram => {
            if family == Family::Standard && chart == Chart::None {
                shader.cook = params.cook(picks);
            } else if family == Family::Standard {
                shader.phong = params.phong(picks);
            }
            let bump = picks.iter().any(|(c, o)| c == "bump_mapping" && (o == "standard" || o == "detail"));
            if let Some(c) = params.float("albedo_color") {
                shader.albedo_color = c;
            }
            // albedo=waterfall (a custom shader's): its mask, first layer
            // and bump map are the base, detail and bump maps.
            let waterfall = picks.iter().any(|(c, o)| c == "albedo" && o == "waterfall");
            let names = if waterfall { ["waterfall_base_mask", "waterfall_layer0", "bump_map"] } else { ["base_map", "detail_map", "bump_map"] };
            let l = layer(names, bump, params.float("diffuse_coefficient"), &mut bitmaps);
            shader.layers.push(l);
            // static_per_pixel: self_illum_map (times self_illum_detail_map
            // times 4.59479 for illum_detail) times self_illum_color times
            // self_illum_intensity.
            let pick_of = |category: &str| picks.iter().find(|(c, _)| c == category).map_or("", |(_, o)| o.as_str());
            // The albedo entry point of each option
            // (docs/games/h3/materials.md, "Albedo options and alpha test").
            let mut third = None;
            let second = match pick_of("albedo") {
                "constant_color" => {
                    shader.albedo = h3_tags::shader::Albedo::ConstantColor;
                    None
                }
                "two_detail" => {
                    shader.albedo = h3_tags::shader::Albedo::TwoDetail;
                    Some("detail_map2")
                }
                "color_mask" => {
                    shader.albedo = h3_tags::shader::Albedo::ColorMask;
                    for (k, name) in ["albedo_color2", "albedo_color3", "neutral_gray"].iter().enumerate() {
                        if let Some(c) = params.float(name) {
                            shader.mask_colors[k] = c;
                        }
                    }
                    Some("color_mask_map")
                }
                "detail_blend" => {
                    shader.albedo = h3_tags::shader::Albedo::DetailBlend;
                    Some("detail_map2")
                }
                "two_detail_overlay" => {
                    shader.albedo = h3_tags::shader::Albedo::TwoDetailOverlay;
                    third = Some("detail_map_overlay");
                    Some("detail_map2")
                }
                "two_detail_black_point" => {
                    shader.albedo = h3_tags::shader::Albedo::TwoDetailBlackPoint;
                    Some("detail_map2")
                }
                "three_detail_blend" => {
                    shader.albedo = h3_tags::shader::Albedo::ThreeDetailBlend;
                    third = Some("detail_map3");
                    Some("detail_map2")
                }
                "two_change_color" => {
                    shader.albedo = h3_tags::shader::Albedo::TwoChangeColor;
                    Some("change_color_map")
                }
                "four_change_color" => {
                    shader.albedo = h3_tags::shader::Albedo::FourChangeColor;
                    Some("change_color_map")
                }
                // The waterfall's second and third layers take the second
                // and third map slots; its transparency weights ride in the
                // first mask colour; its layers' translations scroll.
                "waterfall" => {
                    shader.albedo = h3_tags::shader::Albedo::Waterfall;
                    let weight = |name: &str| params.float(name).map_or(0.0, |v| v[0]);
                    shader.mask_colors[0] = [
                        weight("transparency_frothy_weight"),
                        weight("transparency_base_weight"),
                        weight("transparency_bias"),
                        0.0,
                    ];
                    third = Some("waterfall_layer2");
                    Some("waterfall_layer1")
                }
                _ => None,
            };
            // These are the three slots read with h3_scroll_xform. Resolve
            // names before a plasma can reuse the third slot for its mask.
            let first = if pick_of("albedo") == "waterfall" { "waterfall_layer0" } else { "detail_map" };
            let slots = [Some(first), second, third];
            let mut ramps = [[0.0; 3]; 6];
            for (parameter, kind, ramp) in &params.animated {
                if matches!(kind, 5 | 6)
                    && let Some(k) = slots.iter().position(|&n| n == Some(parameter.as_str()))
                {
                    ramps[2 * k + (*kind as usize - 5)] = *ramp;
                }
            }
            shader.scroll = ramps.iter().any(|r| r[2] > 0.0).then_some(ramps);
            let pick = pick_of("self_illumination");
            if pick != "off" && !pick.is_empty() {
                let detail = pick == "illum_detail";
                let mut s = h3_tags::shader::SelfIllum { detail, ..Default::default() };
                let names: &[&str] = match pick {
                    "illum_detail" => &["self_illum_map", "self_illum_detail_map"],
                    "plasma" => &["noise_map_a", "noise_map_b"],
                    "meter" => &["meter_map"],
                    "from_diffuse" => &[],
                    _ => &["self_illum_map"],
                };
                for (k, name) in names.iter().enumerate() {
                    let Some((path, t)) = texture(name) else { continue };
                    if let Some(p) = &path {
                        bitmaps.push(p.clone());
                    }
                    s.maps[k] = path.as_deref().map(h3_tags::shader::map_key);
                    if let Some(t) = t {
                        s.transforms[k] = t;
                    }
                }
                // The moving parameters: the maps' translations and the
                // intensity (docs/games/h3/materials.md, "Animated
                // parameters").
                for (parameter, kind, ramp) in &params.animated {
                    let slot = match (parameter.as_str(), kind) {
                        ("self_illum_intensity", 0) => Some(4),
                        (p, 5 | 6) => names.iter().position(|n| n == &p).map(|k| 2 * k + (*kind as usize - 5)),
                        _ => None,
                    };
                    if let Some(slot) = slot {
                        s.animation[slot] = *ramp;
                    }
                }
                if let Some(c) = params.float("self_illum_color") {
                    s.color = c;
                }
                if let Some(i) = params.float("self_illum_intensity") {
                    s.intensity = i[0];
                }
                // static_sh and static_per_pixel of self_illum_times_diffuse:
                // the colour mixed toward the primary change colour by
                // primary_change_color_blend (docs/games/h3/materials.md,
                // "Self-illumination").
                if pick == "self_illum_times_diffuse" {
                    s.times_diffuse = Some(params.float("primary_change_color_blend").map_or(0.0, |v| v[0]));
                }
                // The options that draw their own maths
                // (docs/games/h3/materials.md, "Self-illumination
                // options"): their colours and scalars by parameter name.
                let color = |name: &str| params.float(name);
                let scalar = |name: &str| params.float(name).map_or(0.0, |v| v[0]);
                match pick {
                    "plasma" => {
                        s.glow = h3_tags::shader::Glow::Plasma;
                        s.color = color("color_medium").unwrap_or([0.0; 4]);
                        s.colors = [color("color_wide").unwrap_or([0.0; 4]), color("color_sharp").unwrap_or([0.0; 4])];
                        s.scalars[0..3].copy_from_slice(&[scalar("thinness_medium"), scalar("thinness_wide"), scalar("thinness_sharp")]);
                        s.scalars[3] = f32::from(params.plasma_mask_luminance);
                        // The alpha mask map takes the third map's slot.
                        third = Some("alpha_mask_map");
                    }
                    "3_channel_self_illum" => {
                        s.glow = h3_tags::shader::Glow::ThreeChannel;
                        s.color = color("channel_a").unwrap_or([0.0; 4]);
                        s.colors = [color("channel_b").unwrap_or([0.0; 4]), color("channel_c").unwrap_or([0.0; 4])];
                    }
                    "simple_with_alpha_mask" => s.glow = h3_tags::shader::Glow::MapAlpha,
                    "from_diffuse" => s.glow = h3_tags::shader::Glow::FromDiffuse,
                    "scope_blur" => {
                        s.glow = h3_tags::shader::Glow::ScopeBlur;
                        s.colors[0] = color("self_illum_heat_color").unwrap_or([0.0; 4]);
                    }
                    "meter" => {
                        s.glow = h3_tags::shader::Glow::Meter;
                        s.color = color("meter_color_on").unwrap_or([0.0; 4]);
                        s.colors[0] = color("meter_color_off").unwrap_or([0.0; 4]);
                        s.scalars[0] = scalar("meter_value");
                    }
                    "multilayer_additive" => {
                        s.glow = h3_tags::shader::Glow::Multilayer;
                        s.scalars[0..5].copy_from_slice(&[
                            scalar("layer_depth"),
                            scalar("layer_contrast"),
                            scalar("layers_of_4"),
                            scalar("texcoord_aspect_ratio"),
                            scalar("depth_darken"),
                        ]);
                    }
                    _ => {}
                }
                // A frame_index overlay on the map: the draw picks its
                // image by the object's value (the assault rifle's
                // ammunition digits; docs/games/h3/materials.md, "Map
                // frames").
                s.frame = params.frames.iter().find(|(t, _)| t == "self_illum_map").and_then(|(_, input)| h3_tags::shader::FrameInput::of_name(input));
                // A meter's value follows its scalar overlay's input
                // (heat, ammo), not an image.
                let metered = pick == "meter";
                if metered {
                    s.frame = params.scalar_overlays.iter().find_map(|input| h3_tags::shader::FrameInput::of_name(input));
                }
                if s.frame.is_some()
                    && !metered
                    && let Some((Some(path), _)) = texture("self_illum_map")
                {
                    framed.push(path);
                }
                shader.self_illum = Some(s);
                // The animated colours: the glow's colour slots in order
                // (`color`, `colors[0]`, `colors[1]`).
                let names: [&str; 3] = match pick {
                    "plasma" => ["color_medium", "color_wide", "color_sharp"],
                    "3_channel_self_illum" => ["channel_a", "channel_b", "channel_c"],
                    "meter" => ["meter_color_on", "meter_color_off", ""],
                    "scope_blur" => ["self_illum_color", "self_illum_heat_color", ""],
                    _ => ["self_illum_color", "", ""],
                };
                for (k, name) in names.iter().enumerate() {
                    shader.colour_fns[k] = params.colour_fns.iter().find(|(n, _)| n == *name).map(|(_, f)| *f);
                }
            }
            // bump_mapping=detail: the second bump map; parallax: the
            // height map and its scale (docs/games/h3/materials.md,
            // "Detail bump and parallax").
            if pick_of("bump_mapping") == "detail" {
                let found = texture("bump_detail_map");
                let path = found.as_ref().and_then(|(p, _)| p.clone());
                if let Some(p) = &path {
                    bitmaps.push(p.clone());
                }
                let transform = found.and_then(|(_, t)| t).unwrap_or([1.0, 1.0, 0.0, 0.0]);
                shader.detail_bump = Some(DetailBump { map: path.as_deref().map(h3_tags::shader::map_key), transform });
            }
            if matches!(pick_of("parallax"), "simple" | "interpolated") {
                let found = texture("height_map");
                let path = found.as_ref().and_then(|(p, _)| p.clone());
                if let Some(p) = &path {
                    bitmaps.push(p.clone());
                }
                let transform = found.and_then(|(_, t)| t).unwrap_or([1.0, 1.0, 0.0, 0.0]);
                let scale = params.float("height_scale").map_or(0.0, |v| v[0]);
                shader.parallax = Some(Parallax { map: path.as_deref().map(h3_tags::shader::map_key), transform, scale, interpolated: pick_of("parallax") == "interpolated" });
            }
            // A foliage material's wind: its amplitude moves the vertices
            // (docs/games/h3/materials.md, "Foliage").
            shader.sway = params.float("animation_amplitude_horizontal").map(|v| v[0]);
            if let Some((path, t)) = second.and_then(texture) {
                if let Some(p) = &path {
                    bitmaps.push(p.clone());
                }
                shader.second = path.as_deref().map(h3_tags::shader::map_key);
                if let Some(t) = t {
                    shader.second_transform = t;
                }
            }
            if let Some((path, t)) = third.and_then(texture) {
                if let Some(p) = &path {
                    bitmaps.push(p.clone());
                }
                shader.third = path.as_deref().map(h3_tags::shader::map_key);
                if let Some(t) = t {
                    shader.third_transform = t;
                }
            }
            if matches!(pick_of("alpha_test"), "simple" | "multiply_map") {
                let found = texture("alpha_test_map");
                let path = found.as_ref().and_then(|(p, _)| p.clone());
                if let Some(p) = &path {
                    bitmaps.push(p.clone());
                }
                if let Some(t) = found.and_then(|(_, t)| t) {
                    shader.alpha_test_transform = t;
                }
                shader.alpha_test = Some(path.as_deref().map(h3_tags::shader::map_key));
            }
            // alpha_test=multiply_map (a custom shader): the alpha tested
            // is the alpha test map's times the multiply map's
            // (docs/games/h3/materials.md, "The custom shader").
            if pick_of("alpha_test") == "multiply_map" {
                let found = texture("multiply_map");
                let path = found.as_ref().and_then(|(p, _)| p.clone());
                if let Some(p) = &path {
                    bitmaps.push(p.clone());
                }
                if let Some(t) = found.and_then(|(_, t)| t) {
                    shader.alpha_multiply_transform = t;
                }
                shader.alpha_multiply = path.as_deref().map(h3_tags::shader::map_key);
            }
            // material_model=glass: static_per_pixel's alpha is the
            // albedo's alpha plus the Fresnel curve and its bias
            // (docs/games/h3/materials.md, "Glass").
            if pick_of("material_model") == "glass" {
                let at = |name: &str, default: f32| params.float(name).map_or(default, |v| v[0]);
                shader.fresnel = Some([at("fresnel_coefficient", 0.0), at("fresnel_curve_steepness", 1.0), at("fresnel_curve_bias", 0.0)]);
            }
            if family == Family::Halogram && pick_of("edge_fade") == "simple" {
                let mut e = h3_tags::shader::EdgeFade::default();
                if let Some(v) = params.float("edge_fade_edge_tint") {
                    e.edge_tint = [v[0], v[1], v[2]];
                }
                if let Some(v) = params.float("edge_fade_center_tint") {
                    e.center_tint = [v[0], v[1], v[2]];
                }
                if let Some(v) = params.float("edge_fade_power") {
                    e.power = v[0];
                }
                shader.edge_fade = Some(e);
            }
            // warp=from_texture: the warp map and its two amounts.
            if family == Family::Halogram && pick_of("warp") == "from_texture" {
                let found = texture("warp_map");
                let path = found.as_ref().and_then(|(p, _)| p.clone());
                if let Some(p) = &path {
                    bitmaps.push(p.clone());
                }
                let mut w = h3_tags::shader::Warp { map: path.as_deref().map(h3_tags::shader::map_key), ..Default::default() };
                if let Some(t) = found.and_then(|(_, t)| t) {
                    w.transform = t;
                }
                w.amount = [params.float("warp_amount_x").map_or(0.0, |v| v[0]), params.float("warp_amount_y").map_or(0.0, |v| v[0])];
                shader.warp = Some(w);
            }
            // The halogram's overlay (docs/games/h3/materials.md, "The
            // halogram's options"): the maps in the order multiply,
            // overlay, detail.
            if family == Family::Halogram {
                let kind = match pick_of("overlay") {
                    "additive" => Some(h3_tags::shader::OverlayKind::Additive),
                    "additive_detail" => Some(h3_tags::shader::OverlayKind::AdditiveDetail),
                    "multiply_and_additive_detail" => Some(h3_tags::shader::OverlayKind::MultiplyAndAdditiveDetail),
                    "multiply" => Some(h3_tags::shader::OverlayKind::Multiply),
                    _ => None,
                };
                if let Some(kind) = kind {
                    let mut o = h3_tags::shader::Overlay { kind, ..Default::default() };
                    for (k, name) in ["overlay_multiply_map", "overlay_map", "overlay_detail_map"].iter().enumerate() {
                        // The multiply map is the multiply-and-additive
                        // option's alone. Single-map overlays use slot 1.
                        let wanted = match kind {
                            h3_tags::shader::OverlayKind::AdditiveDetail => k > 0,
                            h3_tags::shader::OverlayKind::MultiplyAndAdditiveDetail => true,
                            h3_tags::shader::OverlayKind::Multiply | h3_tags::shader::OverlayKind::Additive => k == 1,
                        };
                        if !wanted {
                            continue;
                        }
                        let Some((path, t)) = texture(name) else { continue };
                        if let Some(p) = &path {
                            bitmaps.push(p.clone());
                        }
                        o.maps[k] = path.as_deref().map(h3_tags::shader::map_key);
                        if let Some(t) = t {
                            o.transforms[k] = t;
                        }
                    }
                    if let Some(t) = params.float("overlay_tint") {
                        o.tint = t;
                    }
                    if let Some(i) = params.float("overlay_intensity") {
                        o.intensity = i[0];
                    }
                    shader.overlay = Some(o);
                }
            }
            shader.screens = SCREEN_MAPS.map(|map| params.targets.iter().any(|(name, mode)| name == map && *mode == TEXTURE_CAMERA));
        }
        Family::Terrain => {
            // The albedo entry point scales by the tint's red alone
            // (`mul r0.x, c99.x, c255.z`) and keeps the albedo's alpha.
            if let Some(c) = params.float("global_albedo_tint") {
                shader.albedo_color = [c[0], c[0], c[0], 1.0];
            }
            if let Some((path, t)) = texture("blend_map") {
                if let Some(p) = &path {
                    bitmaps.insert(0, p.clone());
                }
                shader.blend = path.as_deref().map(h3_tags::shader::map_key);
                if let Some(t) = t {
                    shader.blend_transform = t;
                }
            }
            // One layer a terrain material, in order; an `off` material
            // keeps its place undrawn, so the blend map's channel `i`
            // stays layer `i`'s. `diffuse_coefficient_m_<i>` is read by a
            // `diffuse_plus_specular` material's static_per_pixel alone; a
            // `diffuse_only` one lights at 1.
            for i in 0..h3_tags::shader::LAYERS {
                let pick = picks.iter().find(|(c, _)| *c == format!("material_{i}")).map_or("off", |(_, o)| o.as_str());
                if pick == "off" {
                    shader.layers.push(Layer { drawn: false, ..Default::default() });
                    continue;
                }
                let (b, d, n) = (format!("base_map_m_{i}"), format!("detail_map_m_{i}"), format!("bump_map_m_{i}"));
                let diffuse = if terrain_specular(pick) {
                    shader.terrain_specular[i] = params.terrain_lobe(i);
                    params.float(&format!("diffuse_coefficient_m_{i}"))
                } else {
                    None
                };
                let l = layer([&b, &d, &n], texture(&n).is_some_and(|(p, _)| p.is_some()), diffuse, &mut bitmaps);
                shader.layers.push(l);
            }
            while shader.layers.len() > 1 && shader.layers.last().is_some_and(|l| !l.drawn) {
                shader.layers.pop();
            }
            // The template, not the name of the material_3 option, says
            // which detail normals to sample. The albedo shader adds the
            // two signed XY samples before reconstructing each layer's Z.
            if shader.layers.iter().filter(|l| l.drawn).count() < h3_tags::shader::LAYERS {
                for (i, l) in shader.layers.iter().enumerate() {
                    if !l.drawn || !l.bump {
                        continue;
                    }
                    let Some((Some(path), transform)) = texture(&format!("detail_bump_m_{i}")) else { continue };
                    shader.terrain_bumps[i] = Some(DetailBump {
                        map: Some(h3_tags::shader::map_key(&path)),
                        transform: transform.unwrap_or([1.0, 1.0, 0.0, 0.0]),
                    });
                    bitmaps.push(path);
                }
            }
            // `environment_map` per_pixel or dynamic: the cube, its tint
            // and each layer's contribution, Fresnel steepness and
            // specular tint (docs/games/h3/materials.md, "The terrain
            // family"). A dynamic one whose bitmap is missing draws none.
            // Even a material without a cube shares the tint and Fresnel
            // constants with the highlights (e.g. riverworld_ground).
            let cube = picks.iter().any(|(c, o)| c == "environment_map" && o != "none");
            if cube || shader.terrain_specular.iter().any(Option::is_some) {
                let path = if cube { texture("environment_map").and_then(|(p, _)| p) } else { None };
                if let Some(p) = &path {
                    bitmaps.push(p.clone());
                    cubes.push(p.clone());
                }
                let at = |name: &str, default: f32| params.float(name).map_or(default, |v| v[0]);
                let tint = params.float("env_tint_color").map_or([1.0; 3], |v| [v[0], v[1], v[2]]);
                let layers = std::array::from_fn(|i| {
                    let t = params.float(&format!("specular_tint_m_{i}")).unwrap_or([1.0; 4]);
                    [
                        at(&format!("environment_specular_contribution_m_{i}"), 0.0),
                        at(&format!("fresnel_curve_steepness_m_{i}"), 5.0),
                        t[0],
                        t[1],
                        t[2],
                    ]
                });
                shader.env = Some(h3_tags::shader::TerrainEnv { map: path.as_deref().map(h3_tags::shader::map_key), tint, layers });
            }
        }
        // A decal (`rmd `, `shaders\decal`): `diffuse_only`'s base map,
        // `bump_mapping=standard`'s bump map, no detail map
        // (docs/games/h3/materials.md, "The decal family"). The fade is
        // the `decs`'s, set by [`crate::decals`].
        Family::Decal => {
            let bump = picks.iter().any(|(c, o)| c == "bump_mapping" && o != "leave");
            let l = layer(["base_map", "", "bump_map"], bump, None, &mut bitmaps);
            shader.layers.push(l);
            let pick_of = |category: &str| picks.iter().find(|(c, _)| c == category).map_or("", |(_, o)| o.as_str());
            // albedo=change_color (`mp_personal_decals`): the change colour
            // map in the second slot, its channels the object's primary,
            // secondary and tertiary colours' blends.
            if pick_of("albedo") == "change_color" {
                shader.albedo = h3_tags::shader::Albedo::DecalChangeColor;
                if let Some((path, t)) = texture("change_color_map") {
                    if let Some(p) = &path {
                        bitmaps.push(p.clone());
                    }
                    shader.second = path.as_deref().map(h3_tags::shader::map_key);
                    if let Some(t) = t {
                        shader.second_transform = t;
                    }
                }
            }
            // tinting=fully_modulated (`elite_inscriptions`, the Scorpion's
            // `no_step`): `tint_color` is the albedo colour, `intensity`
            // rides in the first mask colour.
            if pick_of("tinting") == "fully_modulated" {
                shader.albedo = h3_tags::shader::Albedo::DecalFullyModulated;
                if let Some(c) = params.float("tint_color") {
                    shader.albedo_color = c;
                }
                shader.mask_colors[0] = [params.float("intensity").map_or(1.0, |v| v[0]); 4];
            }
        }
    }
    Stored { shader, bitmaps, framed, cubes }
}

/// A render method of the map: its group, picks and postprocess values.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderMethod {
    pub group: FourCc,
    pub picks: Picks,
    pub params: Params,
}

fn sid<R: Read + Seek>(m: &H3Map<R>, id: i64) -> String {
    m.string_id(id as u32).unwrap_or("").to_owned()
}

/// Reads render method `id`: its definition's category and option names
/// for its option indices, and its first postprocess's textures and float
/// constants by its template's parameter names.
pub fn read<R: Read + Seek>(m: &mut H3Map<R>, id: TagId) -> Result<RenderMethod> {
    let group = m.tag_group(id)?;
    let tag = m.read_typed(id)?;
    read_method(m, group, &tag.root)
}

/// Reads the render method whose fields (`definition`, `options`,
/// `postprocess`) are `root`'s: a render method tag's root, or a `decs`
/// `decal_system` element, which holds one inline ([`crate::decals`]).
pub fn read_method<R: Read + Seek>(m: &mut H3Map<R>, group: FourCc, root: &h3_map::tag::Struct) -> Result<RenderMethod> {
    let def = root
        .tag_ref("definition")
        .filter(|r| !r.datum.is_none())
        .ok_or_else(|| invalid("render method with no definition"))?
        .datum;
    let def = m.read_typed(def)?;
    let options: Vec<i64> = root
        .block("options")
        .unwrap_or(&[])
        .iter()
        .map(|o| o.int("short").unwrap_or(0))
        .collect();
    let mut picks = Vec::new();
    for (i, c) in def.root.block("categories").unwrap_or(&[]).iter().enumerate() {
        let names: Vec<String> = c
            .block("options")
            .unwrap_or(&[])
            .iter()
            .map(|o| sid(m, o.int("option_name").unwrap_or(0)))
            .collect();
        // A material with fewer indices than categories takes option 0.
        let o = options.get(i).copied().unwrap_or(0);
        let option = usize::try_from(o)
            .ok()
            .and_then(|o| names.get(o).cloned())
            .ok_or_else(|| invalid(format!("category {i}: option {o} of {}", names.len())))?;
        picks.push((sid(m, c.int("category_name").unwrap_or(0)), option));
    }
    let pp = root
        .block("postprocess")
        .and_then(|p| p.first())
        .ok_or_else(|| invalid("render method with no postprocess"))?
        .clone();
    let template = pp
        .tag_ref("shader_template")
        .filter(|r| !r.datum.is_none())
        .ok_or_else(|| invalid("postprocess with no template"))?
        .datum;
    let t = m.read_typed(template)?;
    let names = |m: &H3Map<R>, block: &str| -> Vec<String> {
        t.root
            .block(block)
            .unwrap_or(&[])
            .iter()
            .map(|e| sid(m, e.int("parameter_name").unwrap_or(0)))
            .collect()
    };
    let float_names = names(m, "float_constants");
    let texture_names = names(m, "textures");
    let float_values = pp.block("float_constants").unwrap_or(&[]);
    let texture_values = pp.block("textures").unwrap_or(&[]);
    if float_values.len() != float_names.len() || texture_values.len() != texture_names.len() {
        return Err(invalid(format!(
            "postprocess has {} floats and {} textures, its template names {} and {}",
            float_values.len(),
            texture_values.len(),
            float_names.len(),
            texture_names.len()
        )));
    }
    let blend = pp.int("blend_mode").unwrap_or(0);
    let mut params = Params {
        blend_mode: BlendMode(u8::try_from(blend).map_err(|_| invalid(format!("postprocess blend_mode {blend}")))?),
        ..Params::default()
    };
    for (name, v) in float_names.into_iter().zip(float_values) {
        let xyz = v.floats("constant").unwrap_or(&[]);
        let w = v.float("constant_w").unwrap_or(0.0);
        let at = |k: usize| xyz.get(k).copied().unwrap_or(0.0);
        params.floats.push((name, [at(0), at(1), at(2), w]));
    }
    let overlays = pp.block("overlays").unwrap_or(&[]);
    for o in overlays {
        if o.int("type") == Some(0) {
            params.scalar_overlays.push(sid(m, o.int("input_name").unwrap_or(0)));
        }
    }
    // The animated parameters that move: a translation of a map's
    // transform, a value (`self_illum_intensity`). The input is taken as
    // the time over `time_period`, looping (**S**, as the water's).
    for p in root.block("parameters").unwrap_or(&[]) {
        let name = sid(m, p.int("parameter_name").unwrap_or(0));
        for a in p.block("animated_parameters").unwrap_or(&[]) {
            let function = a.data("animation_function").map(|d| d.data.clone()).unwrap_or_default();
            let period = a.float("time_period").unwrap_or(0.0);
            if a.int("type") == Some(1) {
                let input = sid(m, a.int("input_name").unwrap_or(0));
                match colour_fn(&function, &input, period) {
                    ColourRead::Moves(f) => {
                        if f.input == INPUT_UNSEEN {
                            params.colour_lost.push((name.clone(), ColourLost::Input));
                        }
                        params.colour_fns.push((name.clone(), f));
                    }
                    ColourRead::Lost(why) => params.colour_lost.push((name.clone(), why)),
                    ColourRead::Still => {}
                }
                continue;
            }
            let kind = a.int("type").unwrap_or(-1);
            // The renderer loops translations on its clock. An object
            // function or a ranged input would need a different driver.
            if matches!(function.first(), Some(2 | 3))
                && (!matches!(kind, 5 | 6) || a.int("input_name") != Some(0) || a.int("range_name") != Some(0))
            {
                continue;
            }
            if let (Some((from, to)), true) = (ramp_of(&function), period > 0.0 && period.is_finite()) {
                params.animated.push((name.clone(), kind, [from, to, period]));
            }
        }
    }
    for (name, v) in texture_names.into_iter().zip(texture_values) {
        // `block_index_data`: the texture's overlays, a count (bits 10
        // up) from a first index (bits 0 to 9); the assault rifle's
        // digits are `1 << 10`, overlay 0, a frame_index (type 7)
        // (docs/games/h3/materials.md, "Map frames").
        let data = v.int("block_index_data").unwrap_or(0) as u32;
        let (count, first) = ((data >> 10) as usize, (data & 0x3ff) as usize);
        for o in overlays.iter().skip(first).take(count) {
            if o.int("type") == Some(7) {
                params.frames.push((name.clone(), sid(m, o.int("input_name").unwrap_or(0))));
            }
        }
        if let Some(mode) = v.int("external_texture_mode").filter(|mode| *mode != 0) {
            params.targets.push((name.clone(), mode));
        }
        let bitmap = v
            .tag_ref("bitmap_reference")
            .filter(|r| !r.datum.is_none());
        if name == "alpha_mask_map" && let Some(reference) = bitmap {
            use h3_map::bitmap::{Bitmap, Format};
            let mask = Bitmap::read(&m.read_typed(reference.datum)?)?;
            params.plasma_mask_luminance = mask.images.first()
                .is_some_and(|im| matches!(im.format, Format::Y8 | Format::R8));
        }
        let path = bitmap.and_then(|r| m.tag_name(r.datum)).map(str::to_owned);
        let transform = v
            .int("texture_transform_constant_index")
            .and_then(|i| usize::try_from(i).ok());
        params.textures.push((name, path, transform));
    }
    Ok(RenderMethod { group, picks, params })
}

/// The native family of render method `id`, or why it has none.
pub fn family_of<R: Read + Seek>(m: &mut H3Map<R>, id: TagId) -> std::result::Result<Family, String> {
    native_of(m, id).map(|(f, _)| f)
}

/// The native family of render method `id` and its blend mode, or why it
/// has no family. A blended material's parts draw in the sorted
/// transparent pass ([`crate::structure::part_kind`]).
pub fn native_of<R: Read + Seek>(m: &mut H3Map<R>, id: TagId) -> std::result::Result<(Family, BlendMode), String> {
    let group = m.tag_group(id).map_err(|e| e.to_string())?;
    let name = GROUPS.into_iter().find(|g| FourCc::new(g) == Some(group));
    let Some(name) = name else {
        return Err(format!("{group:?}: no native family"));
    };
    let rm = read(m, id).map_err(|e| e.to_string())?;
    Ok((family_for(name, &rm.picks)?, rm.params.blend_mode))
}

/// What an option no family draws is waiting on, to follow its refusal in
/// the import report ("" for one with no named reason): a decal's
/// `emblem_change_color` takes the player's emblem (the sheet's foreground
/// and background frames and three colours), which an object's draw does
/// not carry (it has the four change colours only).
pub fn refusal_note(why: &str) -> &'static str {
    if why.contains("albedo=emblem_change_color") {
        "; waits on the player's emblem (frames and colours), which an object's draw does not carry"
    } else {
        ""
    }
}

/// The tag of render method `path` in `m`: an `rmsh`, `rmtr`, `rmhg` or
/// `rmfl` of that name, case folded.
pub fn find<R: Read + Seek>(m: &H3Map<R>, path: &str) -> Option<TagId> {
    GROUPS.into_iter().find_map(|g| {
        let g = FourCc::new(g)?;
        m.tags_of_group(g).into_iter().find(|&id| m.tag_name(id).is_some_and(|n| n.eq_ignore_ascii_case(path)))
    })
}

/// The bitmap key of a Halo 3 bitmap path.
pub fn bitmap_key(prefix: &str, path: &str) -> TagKey {
    key(prefix, FourCC(*b"bitm"), path)
}

/// Which level materials a native family draws, and why each other one
/// stays the placeholder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Coverage {
    /// Render method path and family.
    pub native: Vec<(String, Family)>,
    /// Render method path and why it is the placeholder.
    pub placeholder: Vec<(String, String)>,
}

#[cfg(test)]
#[path = "shader_tests.rs"]
mod tests;
