//! Halo 3 level materials as the store's own Halo 3 shaders
//! (docs/tools/h3/materials.md, "The stored material").
//!
//! A level `rmsh` whose option set a native family covers ([`family`]) is
//! stored as a [`tags::h3_shader::Halo3Shader`] under a key of group
//! `rmsh`; every other material stays Halo 2's placeholder `shad`
//! ([`Coverage`] names each and why).
//!
//! | Halo 3 | Stored |
//! |---|---|
//! | `rmdf` categories and the material's `options` | the family ([`family`]), the bump flag |
//! | `postprocess[0].textures[i]` named by the template's `textures[i]` | the `base_map`, `detail_map`, `bump_map` bitmaps, as `halo3\` `bitm` keys |
//! | `postprocess[0].float_constants[j]` named by the template's `float_constants[j]` | `albedo_color`, `diffuse_coefficient`; a texture's transform is the constant its `texture_transform_constant_index` names |
//! | the parts' lightmap chart | the key's chart suffix ([`Chart`]) and the stored page |
//!
//! The postprocess holds the values the game binds (defaults already
//! resolved), so the material's own `parameters` block is not read.

use std::io::{Read, Seek};

use h3map::{FourCc, H3Map, TagId};
use map::FourCC;
use tags::h3_shader::{Family, Halo3Shader, Map};
use tags::repo::TagKey;

use crate::structure::key;
use crate::{Result, invalid};

/// The Halo 3 group a native family reads.
pub const RMSH: &str = "rmsh";

/// The picks the [`Family::Standard`] family draws: category and the
/// options it covers. A category not listed takes any option; what the
/// family leaves out of those is [`STANDARD_LOSSES`], and the options it
/// draws as a simpler one are [`APPROXIMATED`].
pub const STANDARD: &[(&str, &[&str])] = &[
    ("albedo", &["default"]),
    ("bump_mapping", &["standard", "off", "detail"]),
    ("alpha_test", &["none"]),
    ("self_illumination", &["off"]),
    ("blend_mode", &["opaque"]),
    ("parallax", &["off", "simple", "interpolated"]),
];

/// The covered options [`Family::Standard`] draws as a simpler one:
/// category, option, and what is lost.
pub const APPROXIMATED: &[(&str, &str, &str)] = &[
    ("bump_mapping", "detail", "the detail bump map (bump_detail_map): drawn with bump_map alone"),
    ("parallax", "simple", "parallax (height_map offset): drawn flat"),
    ("parallax", "interpolated", "parallax (height_map offset): drawn flat"),
];

/// What [`Family::Standard`] draws of `picks` as a simpler option.
pub fn approximations(picks: &[(String, String)]) -> Vec<&'static str> {
    APPROXIMATED
        .iter()
        .filter(|(c, o, _)| picks.iter().any(|(pc, po)| pc == c && po == o))
        .map(|(.., why)| *why)
        .collect()
}

/// What [`Family::Standard`] does not draw of the materials it covers.
pub const STANDARD_LOSSES: &[&str] = &[
    "specular (two_lobe_phong analytical and area specular, specular_mask)",
    "environment_mapping (dynamic and per_pixel cube maps)",
    "simple (dynamic) lights",
];

/// A material's picks: each category with the option it picks.
pub type Picks = Vec<(String, String)>;

/// The family that draws `picks`, or why none does (the first category it
/// does not cover).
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
    Ok(Family::Standard)
}

/// Where a material's parts find their lighting: a bundle page their
/// lightmap coordinates address whole, or none (lit per vertex, a loss for
/// now, or unlit). Part of the material's key, so each part's material
/// names its chart (docs/tools/h3/lighting.md, "Draw to chart").
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Chart {
    Page(u32),
    None,
}

impl Chart {
    /// The key suffix.
    pub fn suffix(self) -> String {
        match self {
            Chart::Page(p) => format!("@page{p}"),
            Chart::None => "@vertex".into(),
        }
    }

    /// A key path's chart and the path without it; `None` for a path with
    /// no chart suffix.
    pub fn split(path: &str) -> Option<(&str, Chart)> {
        let (base, tail) = path.rsplit_once('@')?;
        let chart = match tail {
            "vertex" => Chart::None,
            t => Chart::Page(t.strip_prefix("page")?.parse().ok()?),
        };
        Some((base, chart))
    }
}

/// The store key of render method `path` drawn with `chart`.
pub fn chart_key(prefix: &str, path: &str, chart: Chart) -> TagKey {
    key(prefix, tags::h3_shader::GROUP, &format!("{path}{}", chart.suffix()))
}

/// A render method's postprocess values by the template's names.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Params {
    /// Float constants: name, value (`xyz`, `w`).
    pub floats: Vec<(String, [f32; 4])>,
    /// Textures: name, the bitmap's path (`None`: none), the float
    /// constant holding its transform (`None`: none).
    pub textures: Vec<(String, Option<String>, Option<usize>)>,
}

impl Params {
    fn float(&self, name: &str) -> Option<[f32; 4]> {
        self.floats.iter().find(|(n, _)| n == name).map(|(_, v)| *v)
    }
}

/// What a stored material holds and the bitmaps it names, by [`Map`].
#[derive(Clone, Debug, PartialEq)]
pub struct Stored {
    pub shader: Halo3Shader,
    pub bitmaps: [Option<String>; 3],
}

/// The stored material of `family` for `picks` and `params`, lit through
/// `chart`.
pub fn stored(family: Family, picks: &[(String, String)], params: &Params, chart: Chart) -> Stored {
    let bump = picks.iter().any(|(c, o)| c == "bump_mapping" && (o == "standard" || o == "detail"));
    let mut shader = Halo3Shader {
        family,
        bump,
        page: match chart {
            Chart::Page(p) => Some(p),
            Chart::None => None,
        },
        ..Default::default()
    };
    if let Some(c) = params.float("albedo_color") {
        shader.albedo_color = c;
    }
    if let Some(d) = params.float("diffuse_coefficient") {
        shader.diffuse_coefficient = d[0];
    }
    let mut bitmaps: [Option<String>; 3] = Default::default();
    for (map, name) in [(Map::Base, "base_map"), (Map::Detail, "detail_map"), (Map::Bump, "bump_map")] {
        let Some((_, path, transform)) = params.textures.iter().find(|(n, ..)| n == name) else {
            continue;
        };
        if map == Map::Bump && !bump {
            continue;
        }
        bitmaps[map as usize] = path.clone();
        shader.maps[map as usize] = path.as_deref().map(tags::h3_shader::map_key);
        let t = transform
            .and_then(|i| params.floats.get(i).map(|(_, v)| *v))
            .or_else(|| params.float(name));
        if let Some(t) = t {
            shader.transforms[map as usize] = t;
        }
    }
    Stored { shader, bitmaps }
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
    let root = &tag.root;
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
    let mut params = Params::default();
    for (name, v) in float_names.into_iter().zip(float_values) {
        let xyz = v.floats("constant").unwrap_or(&[]);
        let w = v.float("constant_w").unwrap_or(0.0);
        let at = |k: usize| xyz.get(k).copied().unwrap_or(0.0);
        params.floats.push((name, [at(0), at(1), at(2), w]));
    }
    for (name, v) in texture_names.into_iter().zip(texture_values) {
        let path = v
            .tag_ref("bitmap_reference")
            .filter(|r| !r.datum.is_none())
            .and_then(|r| m.tag_name(r.datum))
            .map(str::to_owned);
        let transform = v
            .int("texture_transform_constant_index")
            .and_then(|i| usize::try_from(i).ok());
        params.textures.push((name, path, transform));
    }
    Ok(RenderMethod { group, picks, params })
}

/// The native family of render method `id`, or why it has none.
pub fn family_of<R: Read + Seek>(m: &mut H3Map<R>, id: TagId) -> std::result::Result<Family, String> {
    let group = m.tag_group(id).map_err(|e| e.to_string())?;
    if group != FourCc::new(RMSH).expect("fourcc") {
        return Err(format!("{group:?}: no native family"));
    }
    family(&read(m, id).map_err(|e| e.to_string())?.picks)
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
