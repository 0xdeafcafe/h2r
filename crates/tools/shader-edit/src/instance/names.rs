//! What a shader's slots are for, in words.
//!
//! A template's own names for its slots are not on the disc. What is there
//! says as much: a pass's combiners show what each picture and colour
//! does, and its vertex program which numbers place which picture. The
//! tables here are those two readings (docs/tools/shader-edit/
//! shader-documents.md, "What a slot is called"). A slot no table knows
//! keeps its kind and number, and says it is not known.

use std::collections::{BTreeMap, HashMap};

use super::read::leaf;
use super::template::{Slot, SlotKind, Template, Use};
use super::{LANES, PIXELS, VERTICES, lanes_written};

/// One number of a slot, by what it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lane {
    /// Which of the four it is.
    pub at: usize,
    pub name: &'static str,
}

/// How much there is of a colour: its alpha.
const HOW_MUCH: Lane = Lane {
    at: 3,
    name: "How much",
};

/// A slot in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub name: String,
    /// Whether what it is for is known: else the name is a number.
    pub known: bool,
    /// More of what it does, where the name does not say. Or empty.
    pub does: &'static str,
    /// Its first three numbers are red, green and blue.
    pub colour: bool,
    /// The numbers the template reads beside a colour, each by name. None
    /// when what they do is not known.
    pub lanes: Vec<Lane>,
}

/// Every slot of a shader in words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names(BTreeMap<Slot, Named>);

impl Names {
    pub fn of(&self, slot: Slot) -> Option<&Named> {
        self.0.get(&slot)
    }

    /// The names of the slots `slots`, read through `template`. `own` are
    /// the names the shader gives its pictures itself.
    pub(super) fn read(
        template: Option<&Template>,
        slots: impl IntoIterator<Item = Slot>,
        own: impl Fn(Slot) -> Option<&'static str>,
    ) -> Self {
        let mut said: HashMap<(bool, bool, String), usize> = HashMap::new();
        let mut out = BTreeMap::new();
        for slot in slots {
            let role = own(slot)
                .map(|name| Role::strong(name.to_owned()))
                .or_else(|| {
                    let uses = template?.uses(slot).iter();
                    let roles = uses.filter_map(|u| role(template?, slot.kind, u));
                    // The first of the surest.
                    roles.min_by_key(|r| r.weak)
                });
            let mut named = match role {
                Some(role) => Named {
                    name: role.name,
                    known: true,
                    does: role.does,
                    colour: role.colour,
                    lanes: Vec::new(),
                },
                None => Named {
                    name: unnamed(slot),
                    known: false,
                    does: "",
                    colour: slot.kind == SlotKind::Colour,
                    lanes: match slot.kind {
                        SlotKind::Colour => vec![HOW_MUCH],
                        _ => Vec::new(),
                    },
                },
            };
            if let (true, Some(template)) = (named.known, template) {
                if slot.kind == SlotKind::Colour {
                    // One lane of a colour is a number.
                    named.colour = reads(template, slot) & 7 == 7;
                }
                named.lanes = lanes(template, slot, named.colour);
            }
            // Two of one name are told apart by their order.
            let key = (
                slot.kind == SlotKind::Bitmap,
                named.colour,
                named.name.clone(),
            );
            let n = said.entry(key).or_default();
            *n += 1;
            if *n > 1 {
                named.name = format!("{} {n}", named.name);
            }
            out.insert(slot, named);
        }
        Self(out)
    }
}

/// A slot by its kind and number.
pub(super) fn unnamed(slot: Slot) -> String {
    format!("{} {}", slot.kind.label(), slot.index)
}

/// What one reader makes of a slot.
struct Role {
    name: String,
    does: &'static str,
    colour: bool,
    /// Another reader's word is better.
    weak: bool,
}

impl Role {
    fn strong(name: String) -> Self {
        Self {
            name,
            does: "",
            colour: false,
            weak: false,
        }
    }
}

/// The lanes the template reads of a slot, one bit each.
fn reads(template: &Template, slot: Slot) -> u8 {
    let of = |u: &Use| match slot.kind {
        SlotKind::Bitmap => 0,
        SlotKind::Colour => LANES[usize::from(u.lanes & 7)],
        SlotKind::Vector => lanes_written(VERTICES, u.word, 0),
    };
    template.uses(slot).iter().map(of).fold(0, |a, b| a | b)
}

fn lanes(template: &Template, slot: Slot, colour: bool) -> Vec<Lane> {
    let reads = reads(template, slot);
    if slot.kind == SlotKind::Bitmap || reads == 0 {
        return Vec::new();
    }
    let of = |u: &Use, at: usize| {
        let place = place(template.program(u.at, u.implementation), u.word, at)?;
        if let Place::Tile { stage, half: true } = place {
            // Half a register is nothing where its stage has no picture.
            picture(leaf(template.pass(u.at)?), stage)?;
        }
        number(place, at)
    };
    let name = |at: usize| match slot.kind {
        _ if colour => (at == HOW_MUCH.at).then_some(HOW_MUCH.name),
        SlotKind::Colour => Some(HOW_MUCH.name),
        _ => template
            .uses(slot)
            .iter()
            .filter(|u| lanes_written(VERTICES, u.word, 0) >> at & 1 != 0)
            .find_map(|u| of(u, at)),
    };
    (0..4)
        .filter(|at| reads >> at & 1 != 0)
        .filter_map(|at| {
            Some(Lane {
                at,
                name: name(at)?,
            })
        })
        .collect()
}

/// What a number at lane `at` of a place does.
fn number(place: Place, at: usize) -> Option<&'static str> {
    Some(match place {
        Place::Whole | Place::Tile { half: false, .. } => {
            ["Across", "Down", "Shift across", "Shift down"][at]
        }
        Place::Tile { half: true, .. } => ["Across", "Down", "Across", "Down"][at],
        Place::Row { axis, .. } if at < 3 => match (axis == at, at) {
            (true, _) => "Scale",
            (false, 0) => "Slant across",
            (false, 1) => "Slant down",
            // The pictures lie flat: only a program that wraps an object
            // in one reads the third.
            (false, _) => "Slant up",
        },
        Place::Row { .. } => "Shift",
        Place::Light { .. } => ["Across", "Up", "Out"].get(at).copied()?,
        Place::HeadOn | Place::Edge | Place::Swell => "How much",
    })
}

fn role(template: &Template, kind: SlotKind, u: &Use) -> Option<Role> {
    let pass = leaf(template.pass(u.at)?);
    match kind {
        SlotKind::Bitmap => {
            let named = |&stage: &u8| Some((picture(pass, stage)?, stage));
            let ((name, weak), stage) = u
                .stages
                .iter()
                .filter_map(named)
                .min_by_key(|((_, weak), _)| *weak)?;
            Some(Role {
                does: blend(pass, stage),
                weak,
                ..Role::strong(name.to_owned())
            })
        }
        SlotKind::Colour => colour(pass, u.word, lanes_written(PIXELS, u.word, u.lanes)),
        SlotKind::Vector => {
            let lanes = lanes_written(VERTICES, u.word, 0);
            let first = lanes.trailing_zeros() as usize;
            let place = place(template.program(u.at, u.implementation), u.word, first)?;
            vector(pass, place, lanes)
        }
    }
}

fn vector(pass: &str, place: Place, lanes: u8) -> Option<Role> {
    let tiling = |stage: u8| picture(pass, stage).map(|(name, weak)| (short(name), weak));
    let is = Role::strong;
    Some(match place {
        Place::Tile { stage, .. } => {
            let (of, weak) = tiling(stage)?;
            Role {
                weak,
                ..is(format!("{of} tiling"))
            }
        }
        Place::Whole => Role {
            weak: true,
            ..is("Base tiling".to_owned())
        },
        Place::Row { stage, axis } => {
            let way = ["across", "down", "up"][axis];
            is(format!("{} tiling, {way}", tiling(stage)?.0))
        }
        Place::Light { first } => {
            let light = if first { "main" } else { "second" };
            let way = match lanes {
                1 => ", across",
                2 => ", up",
                4 => ", out",
                _ => "",
            };
            is(format!("Way of the {light} light{way}"))
        }
        Place::Swell => is("Stands off by".to_owned()),
        Place::HeadOn | Place::Edge => {
            let (tint, amount) = faces(pass);
            let way = match place {
                Place::HeadOn => "head on",
                _ => "at the edges",
            };
            let colour = lanes & 7 != 0;
            Role {
                colour,
                ..is(format!("{}, {way}", if colour { tint } else { amount }))
            }
        }
    })
}

/// Where a blended detail map shows.
fn blend(pass: &str, stage: u8) -> &'static str {
    match (pass, stage) {
        ("three_detail_blend_texture_zwrite", 2) => "Shows where the base map's alpha is half",
        ("three_detail_blend_texture_zwrite", 3) => "Shows where the base map's alpha is high",
        (p, 1) if p.contains("detail_blend") => "Shows where the base map's alpha is low",
        (p, 2) if p.contains("detail_blend") => "Shows where the base map's alpha is high",
        _ => "",
    }
}

/// The name of a picture without its last word.
fn short(name: &str) -> &str {
    name.strip_suffix(" map").unwrap_or(name)
}

/// What a vertex program does with a register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// How often the picture at a stage repeats across and down, and where
    /// it starts. `half`: the register places two stages.
    Tile {
        stage: u8,
        half: bool,
    },
    /// The same of every picture of the pass.
    Whole,
    /// One row of the matrix that places the picture at a stage.
    Row {
        stage: u8,
        axis: usize,
    },
    /// The colour where the surface faces the eye, and where it turns
    /// away.
    HeadOn,
    Edge,
    /// Where light comes from when the game gives none.
    Light {
        first: bool,
    },
    /// How far the surface is pushed out.
    Swell,
}

/// What `program` (a `vrtx` tag's leaf) does with lane `lane` of the
/// register `word` names.
fn place(program: &str, word: u16, lane: usize) -> Option<Place> {
    let register = (word & 0xf) as u8;
    if word >> 4 & 1 == 0 {
        // The defaults of v0 to v15.
        let faces = program.starts_with("lightaccum")
            || program.starts_with("stencil_light")
            || program.starts_with("stencil_env")
            || program.starts_with("transparent_generic");
        return match register {
            10 if faces => Some(Place::HeadOn),
            11 if faces => Some(Place::Edge),
            _ => None,
        };
    }
    let register = register + 18;
    let tile = |stage| Some(Place::Tile { stage, half: false });
    let half = |stage| Some(Place::Tile { stage, half: true });
    if program.starts_with("lightmap_") {
        return match register {
            // Its pass draws no base map: this one is of the bump's.
            18 if !program.contains("_tex") => Some(Place::Whole),
            18..=20 => tile(register - 18),
            26 => Some(Place::Light { first: true }),
            27 => Some(Place::Light { first: false }),
            _ => None,
        };
    }
    match (program, register) {
        ("lightaccum_frustum_tex_first_person_change_color", 19) => tile(3),
        ("prt" | "prt_lightmap", 18) => tile(0),
        ("prt" | "prt_lightmap", 20) => tile(1),
        ("stencil_texture", 18 | 19) => tile(register - 18),
        ("stencil_texture", 20) => half(if lane < 2 { 2 } else { 3 }),
        ("stencil_texture_secondary_detail_full_xform", 18..=20) => tile(register - 18),
        (
            "stencil_emissive"
            | "stencil_env"
            | "stencil_env_bumped_tangentspace"
            | "shadow_buffer_generation"
            | "transparent_active_camo_viewer_normal",
            18,
        ) => Some(Place::Whole),
        ("stencil_emissive", 19..=22) => tile(register - 19),
        (
            "stencil_env"
            | "stencil_env_bumped_tangentspace"
            | "shadow_buffer_generation"
            | "transparent_active_camo_viewer_normal",
            20,
        ) => tile(0),
        ("stencil_env", 19) => tile(1),
        ("transparent_generic_reflection", 20..=25)
        | ("transparent_generic_default" | "screen_xform_4", 18..=25) => Some(Place::Row {
            stage: (register - 18) / 2,
            axis: usize::from((register - 18) % 2),
        }),
        ("transparent_generic_offset", 18..=23) => Some(Place::Row {
            stage: (register - 18) / 3,
            axis: usize::from((register - 18) % 3),
        }),
        ("transparent_generic_offset", 26) => Some(Place::Swell),
        ("particle" | "particle_distortion", 18) => tile(0),
        ("particle_plasma" | "particle_model", 18..=21) => tile(register - 18),
        ("hologram", 18..=20) => tile(register - 17),
        ("water" | "water_static" | "water_pool" | "water_pool_static", 20) => tile(0),
        ("water_edge_blend" | "decorator" | "decorator_decal", 18) => tile(0),
        (p, 18 | 20) if p.starts_with("lightaccum") || p.starts_with("stencil_light") => {
            tile(register - 18)
        }
        _ => None,
    }
}

/// What a pass's two facing colours are, and their amounts.
fn faces(pass: &str) -> (&'static str, &'static str) {
    if pass.starts_with("default_light") {
        // The lightmap pass has its own copy of the same two.
        ("Highlight from lights", "Highlight from lights")
    } else if pass.contains("environment") {
        ("Reflection tint", "Reflection brightness")
    } else if pass.contains("shield") {
        ("Shield colour", "Shield brightness")
    } else {
        ("Colour", "Opacity")
    }
}

/// The picture at a stage of a pass (a `spas` tag's leaf), and whether
/// another pass's word for it is better.
fn picture(pass: &str, stage: u8) -> Option<(&'static str, bool)> {
    const NONE: &str = "";
    let of: [&'static str; 4] = match pass {
        "lightmap_tex_illum_alpha_test" => [BASE, ILLUM, BUMP, NONE],
        "lightmap_tex_one_change_color" => [BASE, NONE, BUMP, NONE],
        p if p.starts_with("lightmap_tex_detail") => [BASE, DETAIL, BUMP, NONE],
        p if p.starts_with("lightmap_") => [BASE, REFLECTION, BUMP, NONE],
        "old_lightmap_tangentspace" => [NONE, NONE, BUMP, NONE],
        "decorator" | "decorator_decal" | "decorator_decal_multiply" => [BASE, NONE, NONE, NONE],
        "decal_simple_double_multiply" => [BASE, NONE, NONE, NONE],
        p if p.starts_with("default_light") => [BASE, NONE, BUMP, NONE],
        "prt_simple" => [BASE, BUMP, NONE, NONE],
        "default_environment_map_tangent_space_super_fast" => [REFLECTION, NONE, NONE, NONE],
        "default_environment_map_tangent_space_fast_masked" => {
            [BUMP, "Reflection mask map", NONE, REFLECTION]
        }
        "default_environment_map_tangent_space"
        | "bumped_environment_additive"
        | "bumped_environment_masked" => [BUMP, NONE, NONE, REFLECTION],
        "default_texture_two_change_color_multiply_map_zwrite" => {
            [BASE, DETAIL, "Multiply map", CHANGE]
        }
        p if p.starts_with("default_texture") && p.contains("change_color") => {
            [BASE, DETAIL, NONE, CHANGE]
        }
        "default_texture_two_detail_zwrite" => [BASE, DETAIL, DETAIL_2, NONE],
        "default_texture_zwrite_honor_guard" => [BASE, DETAIL, ILLUM, ILLUM_DETAIL],
        p if p.starts_with("default_texture_zwrite_alphatest") => {
            [BASE, DETAIL, ALPHA, "Second alpha test map"]
        }
        p if p.starts_with("default_texture") => [BASE, DETAIL, NONE, NONE],
        "one_change_color" => [BASE, CHANGE, NONE, NONE],
        "detail_blend_detail_texture_zwrite" => [BASE, DETAIL_1, DETAIL_2, "Fine detail map"],
        "detail_blend_texture_specular_zwrite" => [BASE, DETAIL_1, DETAIL_2, SPECULAR],
        "detail_blend_texture_zwrite" => [BASE, DETAIL_1, DETAIL_2, NONE],
        "three_detail_blend_texture_zwrite" => [BASE, DETAIL_1, DETAIL_2, "Third detail map"],
        "detail_overlay_texture_zwrite" => [BASE, DETAIL, DETAIL_2, NONE],
        "tiling_specular_zwrite" => [BASE, DETAIL, SPECULAR, NONE],
        "overlay" => [BASE, DETAIL, CHANGE, NONE],
        "emblem_flag" | "waypoint_emblem" => ["Background map", "Foreground map", NONE, NONE],
        "emblem_overlay_simple" => ["Foreground map", NONE, NONE, NONE],
        "default_self_illumination_detail" => [BASE, ILLUM, ILLUM_DETAIL, NONE],
        "multichannel_self_illumination_occlusion" => [ILLUM, "Occlusion map", NONE, NONE],
        "meter_self_illumination" => ["Meter map", NONE, NONE, NONE],
        p if p.contains("self_illumination") && p.contains("detail") => {
            [ILLUM, ILLUM_DETAIL, NONE, NONE]
        }
        p if p.contains("self_illumination") => [ILLUM, NONE, NONE, NONE],
        "bloom" | "multichannel_bloom" | "transparent_bloom" => [NONE, "Bloom map", NONE, NONE],
        "plasma_alpha" | "plasma_alpha_active_camo" => [NONE, NOISE, NOISE_2, "Mask map"],
        "plasma_mask_offset" => [NOISE, NOISE_2, "Offset map", "Mask map"],
        "particle_plasma"
        | "plasma_light_gel"
        | "overshield"
        | "overshield_tartarus"
        | "plasma_shield"
        | "plasma_shield_change_color" => [NOISE, NOISE_2, NONE, NONE],
        p if p.contains("clouds_simple_transparent") => [NONE, "Cloud mask map", "Cloud map", NONE],
        "add_detail_masked" | "alpha_detail_masked" => {
            [BASE, DETAIL, "Added detail map", "Multiplied detail map"]
        }
        "default_transparent_detail" => [REFLECTION, MASK, DETAIL, BASE],
        "default_transparent_multichannel" => [REFLECTION, "Channels map", DETAIL, ILLUM],
        "transparent_specular_mask_one_sided" => [REFLECTION, ILLUM, BASE, NONE],
        "transparent_add_illum_3_channel" => [REFLECTION, MASK, ILLUM, BASE],
        p if p.contains("default_transparent") => [REFLECTION, MASK, ILLUM, BASE],
        "meter" | "meter_active_camo" => [NONE, "Meter map", "Meter opacity map", NONE],
        "one_add_illum" => [NONE, ILLUM, NONE, NONE],
        "one_add_illum_detail" => [NONE, ILLUM, ILLUM_DETAIL, NONE],
        "transparent_lit_alpha_blend_two_change_color" => [BASE, CHANGE, NONE, NONE],
        p if p.starts_with("effect_shader") || p.starts_with("particle_alphatest") => {
            [BASE, NONE, NONE, NONE]
        }
        "waves" => ["Mask map", "Waves map", "Second waves map", "Multiply map"],
        "sky_one_add_two_plus_two" => [BASE, "Second map", "Third map", NONE],
        "hologram_simple" => [NONE, "Scan lines map", NOISE, "Second scan lines map"],
        "water_pool" | "water_pool_static" => ["Ripples map", REFLECTION, NONE, FRESNEL],
        "ocean_static" => ["Ripples map", NONE, "Surface map", FRESNEL],
        "water_static" => ["Ripples map", NONE, NONE, FRESNEL],
        "water_edge_blend" => ["Edge map", NONE, NONE, NONE],
        "active_camo_opaque" => ["Ripples map", NONE, NONE, NONE],
        "scope" => [NONE, "Scope map", NONE, NONE],
        "shadow_generate" => [ALPHA, NONE, NONE, NONE],
        "shadow_apply_combined" => [NONE, "Shadow fade map", NONE, NONE],
        _ => return None,
    };
    let name = *of.get(usize::from(stage))?;
    // What is tested for holes, or casts the shadow, is a picture another
    // pass draws.
    (!name.is_empty()).then_some((name, name == ALPHA))
}

const BASE: &str = "Base map";
const DETAIL: &str = "Detail map";
const DETAIL_1: &str = "First detail map";
const DETAIL_2: &str = "Second detail map";
const BUMP: &str = "Bump map";
const REFLECTION: &str = "Reflection map";
const MASK: &str = "Specular mask map";
const SPECULAR: &str = "Specular map";
const ILLUM: &str = "Self-illumination map";
const ILLUM_DETAIL: &str = "Self-illumination detail map";
const CHANGE: &str = "Change colour map";
const ALPHA: &str = "Alpha test map";
const NOISE: &str = "Noise map";
const NOISE_2: &str = "Second noise map";
const FRESNEL: &str = "Edge reflection map";

/// The stage of the final combiner in a colour's word.
const FINAL: u16 = 8;

/// What a colour's word is in a pass. `lanes` are those it writes.
fn colour(pass: &str, word: u16, lanes: u8) -> Option<Role> {
    // A program put together from fragments repeats a colour in each: the
    // first names it.
    if word & 7 != 0 {
        return None;
    }
    let (stage, c1, rgb) = (word >> 6 & 0xf, word & 0x400 != 0, lanes & 7 != 0);
    let transparent = pass.contains("default_transparent")
        || pass == "transparent_specular_mask_one_sided"
        || pass == "transparent_add_illum_3_channel";
    let plasma =
        pass.starts_with("plasma_") || pass.starts_with("overshield") || pass == "particle_plasma";
    let lightmap = pass.starts_with("lightmap_") || pass == "old_lightmap_tangentspace";
    let environment = pass.contains("environment");
    let texture = pass.contains("texture") || pass == "tiling_specular_zwrite" || pass == "overlay";
    let name = match (stage, c1, rgb) {
        (5, false, true) | (3, false, true) if lightmap => "Highlight, head on",
        (3, true, true) if lightmap => "Highlight, at the edges",
        (2, false, true) if lightmap => "Reflection tint, head on",
        (2, true, true) if lightmap => "Reflection tint, at the edges",
        (3, false, false) if lightmap => "Reflection brightness, head on",
        (3, true, false) if lightmap => "Reflection brightness, at the edges",

        (3, false, true) if environment => "Second reflection tint",
        (2, false, false) if environment => "Second reflection tint, how much",

        (1, false, false) if pass == "default_texture_zwrite_honor_guard" => {
            "Self-illumination detail brightness"
        }
        (FINAL, false, true) if texture => "Base tint",
        (FINAL, true, true) if texture => "Added colour",

        (0, false, false) if pass.contains("channel_plasma") || pass.contains("one_channel") => {
            "Plasma level"
        }
        (2, false, true) if pass.contains("channel_plasma") || pass.contains("one_channel") => {
            "Colour of the green channel"
        }
        (4, true, true) if pass.contains("channel_plasma") || pass.contains("one_channel") => {
            "Colour of the red channel"
        }
        (5, false, true) if pass.contains("channel_plasma") || pass.contains("one_channel") => {
            "Plasma colour"
        }
        (0, false, true) if pass.starts_with("multichannel") => "Brightness of the red channel",
        (0, true, true) if pass.starts_with("multichannel") => "Brightness of the green channel",
        (1, false, true) if pass.starts_with("multichannel") => "Colour of the red channel",
        (1, true, true) if pass.starts_with("multichannel") => "Colour of the green channel",
        (FINAL, false, true) if pass.starts_with("multichannel") => "Colour of the blue channel",
        (FINAL, false, false) if pass.starts_with("multichannel") => {
            "Brightness of the blue channel"
        }
        (2, false, false) if pass == "multichannel_bloom" => "Bloom",
        (0, false, false) if pass.contains("bloom") => "Bloom",

        (0, false, false) if pass.starts_with("meter") => "Meter level",
        (1, false, true) if pass.starts_with("meter") => "Colour of the full part",
        (1, true, true) if pass.starts_with("meter") => "Colour of the empty part",
        (1, false, false) if pass.starts_with("meter") => "Opacity of the full part",
        (1, true, false) if pass.starts_with("meter") => "Opacity of the empty part",

        (0, false, true) if pass.contains("self_illumination") || pass.starts_with("one_add") => {
            "Self-illumination colour"
        }
        (1, false, false) if pass == "default_self_illumination_detail" => {
            "Self-illumination detail brightness"
        }
        (1 | 2, false, true) if pass.contains("self_illumination") => "Self-illumination colour",

        (1, false, true) if pass == "default_transparent_multichannel" => "Reflection tint",
        (1, true, false) if pass == "default_transparent_multichannel" => "Opacity",
        (2, false, true) if pass == "default_transparent_multichannel" => "Base tint",
        (0, false, true) if transparent => "Reflection tint",
        (0, true, true) if transparent => "Base tint",
        (0, true, false) if transparent => "Opacity",
        (1, false, true) if transparent && !pass.contains("3_channel") => {
            "Self-illumination colour"
        }

        (3, false, true) if plasma => "Plasma colour",
        (3, true, true) if plasma => "Second plasma colour",
        (5, false, true) if plasma && pass != "plasma_mask_offset" => "Plasma core colour",
        (6, false, true) if plasma => "Plasma core colour",
        (5, false, true) if plasma => "Mask colour",
        (5, true, true) if plasma => "Colour beside the mask",

        (0, false, false) if pass.contains("clouds_simple") || pass.contains("detail_masked") => {
            "Brightness"
        }
        (2, false, true) if pass == "add_detail_masked" => "Added detail tint",
        (FINAL, false, false) if pass == "effect_shader_additive_tint" => "Tint, how much",
        _ => return None,
    };
    Some(Role {
        colour: rgb,
        ..Role::strong(name.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A vector's word: `register` as `c[n]`, with a component mode.
    fn c(register: u16, mode: u16) -> u16 {
        mode << 5 | 0x10 | (register - 18)
    }

    #[test]
    fn a_program_says_which_picture_a_register_places() {
        let tile = |stage| Some(Place::Tile { stage, half: false });
        let half = |stage| Some(Place::Tile { stage, half: true });
        assert_eq!(place("lightmap_perpixel_tex_detail", c(19, 13), 0), tile(1));
        assert_eq!(place("stencil_env", c(19, 13), 0), tile(1));
        assert_eq!(place("stencil_emissive", c(19, 13), 0), tile(0));
        assert_eq!(place("stencil_texture", c(20, 9), 0), half(2));
        assert_eq!(place("stencil_texture", c(20, 10), 2), half(3));
        assert_eq!(
            place("transparent_generic_reflection", c(23, 14), 0),
            Some(Place::Row { stage: 2, axis: 1 })
        );
        assert_eq!(place("a_program_of_nobody", c(18, 13), 0), None);
    }

    #[test]
    fn a_facing_colour_is_named_by_its_pass() {
        let tint = |pass, place, lanes| vector(pass, place, lanes).map(|r| (r.name, r.colour));
        assert_eq!(
            tint("default_transparent", Place::HeadOn, 7),
            Some(("Colour, head on".into(), true))
        );
        assert_eq!(
            tint("default_transparent", Place::Edge, 8),
            Some(("Opacity, at the edges".into(), false))
        );
        assert_eq!(
            tint("default_environment_map_tangent_space", Place::HeadOn, 8),
            Some(("Reflection brightness, head on".into(), false))
        );
    }

    #[test]
    fn a_picture_is_named_by_its_stage() {
        assert_eq!(picture("lightmap_tex_detail_shiny", 2), Some((BUMP, false)));
        assert_eq!(picture("lightmap_tex_env", 1), Some((REFLECTION, false)));
        assert_eq!(picture("shadow_generate", 0), Some((ALPHA, true)));
        assert_eq!(picture("lightmap_tex_detail", 3), None);
        assert_eq!(picture("a_pass_of_nobody", 0), None);
    }

    #[test]
    fn a_colour_is_named_by_the_stage_that_reads_it() {
        let word = |stage: u16, c1: bool| stage << 6 | u16::from(c1) << 10;
        let name = |pass, word, lanes| colour(pass, word, lanes).map(|r| r.name);
        assert_eq!(
            name("lightmap_tex_detail_shiny", word(5, false), 7).as_deref(),
            Some("Highlight, head on")
        );
        assert_eq!(
            name("lightmap_tex_env", word(3, true), 8).as_deref(),
            Some("Reflection brightness, at the edges")
        );
        assert_eq!(
            name("default_texture_zwrite", word(FINAL, false), 7).as_deref(),
            Some("Base tint")
        );
        // A fragment's copy does not name it.
        assert_eq!(name("lightmap_tex_env", word(0, false) | 1, 7), None);
    }
}
