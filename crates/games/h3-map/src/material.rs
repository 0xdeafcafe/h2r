//! A census of a material family: what a map's materials of one group
//! (`rmsh`, `rmtr`, `rmd `, `rmhg`) pick and what the picks resolve to.
//!
//! ```text
//! material (rm*) --definition--> rmdf: categories, each a list of options
//!      |  options: one index per category
//!      +--postprocess[0].shader_template--> rmt2: entry points, parameters,
//!                                            samplers, pixl, vtsh
//! ```
//!
//! [`census`] groups a family's materials by their option indices ("option
//! sets"), counts each category's picks and reads each set's template. See
//! `docs/games/h3/materials.md`.

use std::collections::HashMap;
use std::fmt;
use std::io::{Read, Seek};

use crate::shader::pixel_entry_point;
use crate::{FourCc, H3Map, Result, TagId};

/// The four families Guardian's materials use.
pub const FAMILIES: [&str; 4] = ["rmsh", "rmtr", "rmd ", "rmhg"];

/// Entry point names, by the `entry_point` enum's value.
pub const ENTRY_POINTS: [&str; 18] = [
    "default",
    "albedo",
    "static_default",
    "static_per_pixel",
    "static_per_vertex",
    "static_sh",
    "static_prt_ambient",
    "static_prt_linear",
    "static_prt_quadratic",
    "dynamic_light",
    "shadow_generate",
    "shadow_apply",
    "active_camo",
    "lightmap_debug_mode",
    "vertex_color_lighting",
    "water_tessellation",
    "water_shading",
    "dynamic_light_cinematic",
];

/// One `rmdf` category and how often each option is picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Category {
    /// The category's name.
    pub name: String,
    /// Its options' names, by index.
    pub options: Vec<String>,
    /// Materials picking each option, by index.
    pub picks: Vec<usize>,
}

/// A template: what one option set resolves to.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Template {
    /// The `rmt2` tag.
    pub id: Option<TagId>,
    /// Entry points the template offers, with how many compiled pixel
    /// shaders each has.
    pub entry_points: Vec<(&'static str, usize)>,
    /// Float parameters (colours, scalars and a sampler's transform).
    pub floats: Vec<String>,
    /// Integer parameters.
    pub ints: Vec<String>,
    /// Boolean parameters.
    pub bools: Vec<String>,
    /// Sampled textures.
    pub textures: Vec<String>,
    /// The `pixl` tag.
    pub pixel_shader: Option<TagId>,
    /// The `vtsh` tag.
    pub vertex_shader: Option<TagId>,
}

/// Materials sharing one option index per category.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionSet {
    /// One option index per category.
    pub options: Vec<i16>,
    /// Materials with this set.
    pub materials: usize,
    /// Of those, materials the level's structure BSPs name.
    pub level: usize,
    /// The template the set resolves to (the first material's).
    pub template: Template,
    /// Materials in the set whose template differs from the first's.
    pub other_templates: usize,
}

/// A family's census.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Census {
    /// The group.
    pub family: FourCc,
    /// Materials of the group in the map (the level's and every object's).
    pub materials: usize,
    /// Of those, materials the level's structure BSPs name
    /// (`sbsp.materials`).
    pub level: usize,
    /// The `rmdf` the materials name (the most common).
    pub definition: Option<TagId>,
    /// Materials naming another definition.
    pub other_definitions: usize,
    /// The definition's categories.
    pub categories: Vec<Category>,
    /// The definition's entry points.
    pub entry_points: Vec<String>,
    /// Option sets, most materials first.
    pub sets: Vec<OptionSet>,
}

impl Census {
    /// A set's picks as `category=option`, leaving out option 0 of each
    /// category.
    pub fn describe(&self, set: &OptionSet) -> String {
        let parts: Vec<String> = set
            .options
            .iter()
            .enumerate()
            .filter(|&(_, &o)| o != 0)
            .map(|(c, &o)| {
                let cat = self.categories.get(c);
                let cname = cat
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| format!("category{c}"));
                let oname = cat
                    .and_then(|c| c.options.get(o as usize))
                    .cloned()
                    .unwrap_or_else(|| format!("option{o}"));
                format!("{cname}={oname}")
            })
            .collect();
        if parts.is_empty() {
            "(all first options)".into()
        } else {
            parts.join(" ")
        }
    }
}

fn sid<R: Read + Seek>(map: &H3Map<R>, id: i64) -> String {
    map.string_id(id as u32)
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{:#010x}", id as u32))
}

fn names<R: Read + Seek>(
    map: &H3Map<R>,
    block: Option<&[crate::tag::Struct]>,
    field: &str,
) -> Vec<String> {
    block
        .unwrap_or(&[])
        .iter()
        .map(|e| sid(map, e.int(field).unwrap_or(0)))
        .collect()
}

fn live(id: TagId) -> Option<TagId> {
    (!id.is_none()).then_some(id)
}

/// Reads an `rmt2` and its `pixl`'s entry points.
pub fn template<R: Read + Seek>(map: &mut H3Map<R>, id: TagId) -> Result<Template> {
    let t = map.read_typed(id)?;
    let r = &t.root;
    let pixel_shader = r.tag_ref("pixel_shader").and_then(|x| live(x.datum));
    let vertex_shader = r.tag_ref("vertex_shader").and_then(|x| live(x.datum));
    let available = r.int("available_entry_points").unwrap_or(0) as u32;
    let pixl = match pixel_shader {
        Some(p) => Some(map.read_typed(p)?),
        None => None,
    };
    let entry_points = (0..ENTRY_POINTS.len())
        .filter(|&e| available & (1 << e) != 0)
        .map(|e| {
            (
                ENTRY_POINTS[e],
                pixl.as_ref().map_or(0, |p| pixel_entry_point(p, e).len()),
            )
        })
        .collect();
    Ok(Template {
        id: Some(id),
        entry_points,
        floats: names(map, r.block("float_constants"), "parameter_name"),
        ints: names(map, r.block("integer_constants"), "parameter_name"),
        bools: names(map, r.block("boolean_constants"), "parameter_name"),
        textures: names(map, r.block("textures"), "parameter_name"),
        pixel_shader,
        vertex_shader,
    })
}

/// The census of one family in a map.
pub fn census<R: Read + Seek>(map: &mut H3Map<R>, family: FourCc) -> Result<Census> {
    let ids = map.tags_of_group(family);
    let mut on_level = std::collections::HashSet::new();
    for b in map.tags_of_group(FourCc::new("sbsp").expect("four bytes")) {
        for m in map.read_typed(b)?.root.block("materials").unwrap_or(&[]) {
            if let Some(d) = m.tag_ref("render_method").and_then(|x| live(x.datum)) {
                on_level.insert(d.0);
            }
        }
    }
    let mut defs: HashMap<u32, usize> = HashMap::new();
    // (options, first template, materials, materials with another template,
    // materials on the level)
    let mut sets: Vec<(Vec<i16>, Option<TagId>, usize, usize, usize)> = Vec::new();
    let mut rows = Vec::new();
    for &id in &ids {
        let t = map.read_typed(id)?;
        let r = &t.root;
        if let Some(d) = r.tag_ref("definition").and_then(|x| live(x.datum)) {
            *defs.entry(d.0).or_default() += 1;
        }
        let options: Vec<i16> = r
            .block("options")
            .unwrap_or(&[])
            .iter()
            .map(|o| o.int("short").unwrap_or(0) as i16)
            .collect();
        let template = r
            .block("postprocess")
            .and_then(|p| p.first())
            .and_then(|p| p.tag_ref("shader_template"))
            .and_then(|x| live(x.datum));
        let level = on_level.contains(&id.0) as usize;
        match sets.iter_mut().find(|s| s.0 == options) {
            Some(s) => {
                s.2 += 1;
                s.4 += level;
                if s.1 != template {
                    s.3 += 1;
                }
            }
            None => sets.push((options.clone(), template, 1, 0, level)),
        }
        rows.push(options);
    }
    let definition = defs
        .iter()
        .max_by_key(|&(k, n)| (*n, std::cmp::Reverse(*k)))
        .map(|(&k, _)| TagId(k));
    let other_definitions = ids.len() - definition.map_or(0, |d| defs[&d.0]);
    let (mut categories, mut entry_points) = (Vec::new(), Vec::new());
    if let Some(d) = definition {
        let t = map.read_typed(d)?;
        for c in t.root.block("categories").unwrap_or(&[]) {
            let options = names(map, c.block("options"), "option_name");
            categories.push(Category {
                name: sid(map, c.int("category_name").unwrap_or(0)),
                picks: vec![0; options.len()],
                options,
            });
        }
        for e in t.root.block("entry_points").unwrap_or(&[]) {
            entry_points.push(
                e.enum_name("entry_point")
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("{}", e.int("entry_point").unwrap_or(-1))),
            );
        }
    }
    for row in &rows {
        for (c, cat) in categories.iter_mut().enumerate() {
            // A material with fewer indices than categories takes option 0.
            let o = row.get(c).copied().unwrap_or(0);
            if let Some(p) = usize::try_from(o).ok().and_then(|o| cat.picks.get_mut(o)) {
                *p += 1;
            }
        }
    }
    sets.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    let mut out = Vec::with_capacity(sets.len());
    let level = sets.iter().map(|s| s.4).sum();
    for (options, t, materials, other_templates, level) in sets {
        let template = match t {
            Some(t) => template(map, t)?,
            None => Template::default(),
        };
        out.push(OptionSet {
            options,
            materials,
            level,
            template,
            other_templates,
        });
    }
    Ok(Census {
        family,
        materials: ids.len(),
        level,
        definition,
        other_definitions,
        categories,
        entry_points,
        sets: out,
    })
}

/// The census as text: categories with pick counts, then each option set
/// with its template's entry points, parameters and samplers.
impl fmt::Display for Census {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "{:?}: {} materials ({} on the level), {} option sets, {} categories{}",
            self.family,
            self.materials,
            self.level,
            self.sets.len(),
            self.categories.len(),
            if self.other_definitions > 0 {
                format!(", {} on another definition", self.other_definitions)
            } else {
                String::new()
            }
        )?;
        writeln!(
            f,
            "  definition entry points: {}",
            self.entry_points.join(" ")
        )?;
        for c in &self.categories {
            let picks: Vec<String> = c
                .options
                .iter()
                .zip(&c.picks)
                .map(|(o, n)| format!("{o} {n}"))
                .collect();
            writeln!(f, "  {:<20} {}", c.name, picks.join(", "))?;
        }
        for s in &self.sets {
            let idx: Vec<String> = s.options.iter().map(i16::to_string).collect();
            writeln!(
                f,
                "  set [{}] x{} ({} on the level): {}",
                idx.join(" "),
                s.materials,
                s.level,
                self.describe(s)
            )?;
            if s.other_templates > 0 {
                writeln!(
                    f,
                    "    {} materials of the set name another template",
                    s.other_templates
                )?;
            }
            let t = &s.template;
            let eps: Vec<String> = t
                .entry_points
                .iter()
                .map(|(e, n)| {
                    if *n == 1 {
                        (*e).to_owned()
                    } else {
                        format!("{e}({n})")
                    }
                })
                .collect();
            writeln!(f, "    entry points: {}", eps.join(" "))?;
            writeln!(f, "    floats ({}): {}", t.floats.len(), t.floats.join(" "))?;
            if !t.ints.is_empty() || !t.bools.is_empty() {
                writeln!(
                    f,
                    "    ints ({}): {}  bools ({}): {}",
                    t.ints.len(),
                    t.ints.join(" "),
                    t.bools.len(),
                    t.bools.join(" ")
                )?;
            }
            writeln!(
                f,
                "    samplers ({}): {}",
                t.textures.len(),
                t.textures.join(" ")
            )?;
        }
        Ok(())
    }
}
