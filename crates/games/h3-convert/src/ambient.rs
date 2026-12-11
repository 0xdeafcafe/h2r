//! Halo 3's leaf systems (`lswd`) and muffins (`mffn`): read, and named as
//! losses of the import (docs/games/h3/objects.md, "Leaf systems and
//! muffins").
//!
//! Both are read through their definitions (`h3_map` `defs/lswd.txt`,
//! `defs/mffn.txt`) so a loss says what the tag held. Neither is written as
//! a Halo 2 tag; each has a nearest Halo 2 form that does not carry it:
//!
//! | Halo 3 | Nearest Halo 2 | Why it is not written |
//! |---|---|---|
//! | `lswd` leaf system: sprites blown by wind in a sphere round a marker | `weat` weather system | a `weat` is a view-sized sheet of plates set per cluster by the BSP's weather palette (`sbsp+0x84`, which the structure step leaves empty); it has no per-leaf wind, flutter, mass, collision or fade, so the leaves would be a different effect the level never asked for |
//! | `mffn` muffins: render model meshes grown, sprung and killed on its markers | none | Halo 2 has no model attachment that grows from a marker, springs or dies on a timer; an `effe` or `ssce` attachment is a point, not a mesh |
//!
//! So each tag is a named loss under its own key, once per tag, with its
//! counts and ranges.

use std::io::{Read, Seek};

use h3_map::tag::{Struct, TagRef};
use h3_map::{FourCc, H3Map};
use map::FourCC;
use tags::repo::TagKey;

/// A leaf system's fields the loss names.
#[derive(Clone, Debug, PartialEq)]
pub struct LeafSystem {
    /// The marker the leaves emit round (empty when none).
    pub marker: String,
    /// The sprite plate bitmap's path (empty when none).
    pub bitmap: String,
    pub leaf_types: usize,
    /// Leaves per second, min and max.
    pub emission_rate: [f32; 2],
    pub lifetime: f32,
    /// Wind, min and max, and its scale.
    pub wind: [f32; 2],
    pub wind_scale: f32,
    /// The sphere leaves appear in and the cylinder they may move in.
    pub emission_radius: f32,
    pub movement_radius: f32,
    /// Flag names set (`collides_structure`, ...).
    pub flags: Vec<String>,
}

/// A muffin tag's fields the loss names.
#[derive(Clone, Debug, PartialEq)]
pub struct Muffin {
    /// The render model whose meshes the muffins are (empty when none).
    pub render_model: String,
    pub markers: usize,
    pub types: usize,
    /// Muffin types with a death effect.
    pub with_death_effect: usize,
    /// Muffin types that jiggle (jiggle above 0).
    pub jiggling: usize,
}

fn pair(s: &Struct, name: &str) -> [f32; 2] {
    match s.floats(name) {
        Some([a, b, ..]) => [*a, *b],
        _ => [0.0; 2],
    }
}

fn some_ref(r: Option<&TagRef>) -> bool {
    r.is_some_and(|r| !r.datum.is_none())
}

impl LeafSystem {
    /// Reads a `lswd` root. `string` names a string ID; `path` names a tag.
    pub fn read(s: &Struct, string: &dyn Fn(u32) -> Option<String>, path: &dyn Fn(&TagRef) -> Option<String>) -> Self {
        let flags = s.flag_names("flags").unwrap_or_default().into_iter().map(str::to_owned).collect();
        LeafSystem {
            marker: s.int("marker_attach_name").and_then(|v| string(v as u32)).unwrap_or_default(),
            bitmap: s.tag_ref("bitmap_sprite_plate").filter(|r| !r.datum.is_none()).and_then(path).unwrap_or_default(),
            leaf_types: s.block("leaf_types").map_or(0, <[Struct]>::len),
            emission_rate: pair(s, "emission_rate"),
            lifetime: s.float("lifetime").unwrap_or(0.0),
            wind: pair(s, "wind"),
            wind_scale: s.float("wind_scale").unwrap_or(0.0),
            emission_radius: s.float("emissions_sphere_radius").unwrap_or(0.0),
            movement_radius: s.float("movement_cylinder_radius").unwrap_or(0.0),
            flags,
        }
    }

    /// The loss: why the system is not written, and what it held.
    pub fn loss(&self) -> String {
        format!(
            "leaf system not converted: Halo 2's nearest, a weat weather system, is a view-sized plate sheet set per cluster by a weather palette the import leaves empty, with no per-leaf wind, flutter or collision; the leaves are not drawn (by design: Halo 2 has no leaf system) [{} leaf types, sprites {}, marker {}, {:.2} to {:.2} leaves/s, lifetime {:.1}s, wind {:.2} to {:.2} x {:.2}, emission radius {:.1}, movement radius {:.1}, flags {}]",
            self.leaf_types,
            shown(&self.bitmap),
            shown(&self.marker),
            self.emission_rate[0],
            self.emission_rate[1],
            self.lifetime,
            self.wind[0],
            self.wind[1],
            self.wind_scale,
            self.emission_radius,
            self.movement_radius,
            if self.flags.is_empty() { "none".to_owned() } else { self.flags.join("+") },
        )
    }
}

impl Muffin {
    /// Reads a `mffn` root. `path` names a tag.
    pub fn read(s: &Struct, path: &dyn Fn(&TagRef) -> Option<String>) -> Self {
        let types = s.block("muffin_types").unwrap_or_default();
        Muffin {
            render_model: s.tag_ref("render_model").filter(|r| !r.datum.is_none()).and_then(path).unwrap_or_default(),
            markers: s.block("muffin_markers").map_or(0, <[Struct]>::len),
            types: types.len(),
            with_death_effect: types.iter().filter(|t| some_ref(t.tag_ref("death_effect"))).count(),
            jiggling: types.iter().filter(|t| t.float("jiggle").is_some_and(|j| j > 0.0)).count(),
        }
    }

    /// The loss: why the muffins are not written, and what the tag held.
    pub fn loss(&self) -> String {
        format!(
            "muffins not converted: Halo 2 has no model attachment that grows from a marker, springs or dies on a timer, so the model draws without them (by design: Halo 2 has no muffin) [{} muffin types on {} markers, {} jiggle, {} with a death effect, model {}]",
            self.types,
            self.markers,
            self.jiggling,
            self.with_death_effect,
            shown(&self.render_model),
        )
    }
}

/// Every leaf system and muffin tag of `m`, each as a loss under its own
/// Halo 3 key (`prefix` then the lower-cased path): the import's step for
/// the two groups. A tag that cannot be read is a loss saying so.
pub fn losses<R: Read + Seek>(m: &mut H3Map<R>, prefix: &str) -> Vec<(TagKey, String)> {
    let mut out = Vec::new();
    for (code, bytes) in [("lswd", *b"lswd"), ("mffn", *b"mffn")] {
        let group = FourCc::new(code).expect("fourcc");
        for id in m.tags_of_group(group) {
            let name = m.tag_name(id).unwrap_or("?").to_owned();
            let key = TagKey::new(FourCC(bytes), format!("{prefix}{}", name.to_ascii_lowercase()));
            let tag = match m.read_typed(id) {
                Ok(t) => t,
                Err(e) => {
                    out.push((key, format!("not read: {e}")));
                    continue;
                }
            };
            let names = |r: &TagRef| m.tag_name(r.datum).map(str::to_owned);
            let why = if code == "lswd" {
                let string = |id: u32| m.string_id(id).map(str::to_owned);
                LeafSystem::read(&tag.root, &string, &names).loss()
            } else {
                Muffin::read(&tag.root, &names).loss()
            };
            out.push((key, why));
        }
    }
    out
}

fn shown(s: &str) -> &str {
    if s.is_empty() { "none" } else { s }
}

#[cfg(test)]
#[path = "ambient_tests.rs"]
mod tests;
