//! Halo 2-style pickup glyphs for the Halo 1 weapons, drawn from the
//! weapons' own render models (docs/platform/input/button-icons.md, "Halo 1
//! weapon glyphs"). Retail's weapon glyphs (conduit fonts, U+E112..U+E12B)
//! are white bitmaps in eight alpha levels: a fill, a one-pixel outline and
//! interior line work, flush to their bounding box, 18 to 23 pixels tall
//! and at most 100 wide, barrel to the right.
//!
//! The drawing itself (orientation from the muzzle and hand markers, one
//! world scale clamped to retail's range, the line work) is the shared
//! `weapon_glyph::draw`, which names no game. This module is Halo 1's side:
//! it reads a weapon's tag, its model and its markers into a
//! [`Weapon`], and draws each weapon of a map that has a slot
//! (`h1_tags::weapons::SLOTS`). The grenades are not drawn from a model:
//! `h1_tags::weapons::grenade`.
pub use h1_tags::weapons::{Glyph, Set};
use h1_tags::weapons;
use h1_map::{Group, H1Map, TagRef};
pub use weapon_glyph::draw::{
    Shot, Tri, View, Weapon, glyph, orient, scale, MUZZLE, PX_PER_UNIT,
};

use crate::models::h1::Model;
use crate::models::mode::world_transforms;

#[cfg(test)]
mod tests;

/// Why a weapon has no glyph.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}: no such tag in the map")]
    NoTag(String),
    #[error("{0}: no render model")]
    NoModel(String),
    #[error("{name}: {why}")]
    Model { name: String, why: String },
    /// The drawing refused: no triangles, or no marker for the barrel.
    #[error("{0}")]
    Draw(#[from] weapon_glyph::draw::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

/// The weapon `name` (a tag of group `group`) of `map`: its model's
/// triangles of the first visible permutation of each region, and its
/// markers.
pub fn load(map: &H1Map, group: &[u8; 4], name: &str) -> Result<Weapon> {
    let tag = map
        .find(Group::new(group), name)
        .ok_or_else(|| Error::NoTag(name.into()))?;
    let fail = |why: String| Error::Model { name: name.into(), why };
    let bytes = map.tag_data(tag).map_err(|e| fail(e.to_string()))?;
    let model = TagRef::read(bytes, 0x28)
        .filter(|r| !r.id.is_none())
        .ok_or_else(|| Error::NoModel(name.into()))?;
    let model = map.tag(model.id).map_err(|e| fail(e.to_string()))?;
    let m = Model::read(map, model.data_address).map_err(|e| fail(format!("{}: {e}", model.name)))?;
    let label = weapons::slot_of_tag(group, name).map_or(name, |s| weapons::SLOTS[s].label);
    from_model(label, &m)
}

/// The drawable weapon of render model `m`: its triangles of the first
/// visible permutation of each region, and its markers in model space. The
/// model is the converted shape both Halo 1's and Halo 3's models are read
/// into (`crate::models::h1`), so Halo 3's import draws through this too.
pub fn from_model(label: &str, m: &Model) -> Result<Weapon> {
    let world = world_transforms(
        &m.nodes
            .iter()
            .map(|n| (n.parent, n.rotation, n.translation))
            .collect::<Vec<_>>(),
    );
    let mut markers = vec![];
    for mk in &m.markers {
        let Some(i) = mk.instances.first() else { continue };
        let (rot, pos) = world
            .get(i.node.max(0) as usize)
            .copied()
            .unwrap_or(([[0.0; 3]; 3], [0.0; 3]));
        let t = i.translation;
        markers.push((
            mk.name.clone(),
            std::array::from_fn(|r| pos[r] + (0..3).map(|k| rot[r][k] * t[k]).sum::<f32>()),
        ));
    }
    let tris = triangles(m);
    if tris.is_empty() {
        return Err(weapon_glyph::draw::Error::Empty(label.into()).into());
    }
    Ok(Weapon { label: label.into(), tris, markers })
}

fn triangles(m: &Model) -> Vec<Tri> {
    let mut geos = vec![];
    for r in &m.regions {
        let Some(p) = r
            .permutations
            .iter()
            .find(|p| !p.name.contains("hidden"))
            .or(r.permutations.first())
        else {
            continue;
        };
        if let Some(&g) = p.lods.iter().rev().find(|&&g| g >= 0)
            && !geos.contains(&g)
        {
            geos.push(g);
        }
    }
    let mut tris = vec![];
    let mut id = 0;
    for g in geos {
        let Some(geometry) = m.geometries.get(g as usize) else { continue };
        for part in &geometry.parts {
            id += 1;
            let s = &part.strip;
            for i in 0..s.len().saturating_sub(2) {
                let t = if i % 2 == 0 { [s[i], s[i + 1], s[i + 2]] } else { [s[i + 1], s[i], s[i + 2]] };
                if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] || t.iter().any(|&k| k as usize >= part.vertices.len()) {
                    continue;
                }
                let v = |k: u16| &part.vertices[k as usize];
                tris.push(Tri {
                    p: [v(t[0]).position, v(t[1]).position, v(t[2]).position],
                    n: [v(t[0]).normal, v(t[1]).normal, v(t[2]).normal],
                    id,
                });
            }
        }
    }
    tris
}

/// The slot of the weapon `name` of `map` when it has a glyph to draw: its
/// model reads and says which way its barrel points. Cheap: nothing is drawn.
pub fn drawable(map: &H1Map, group: &[u8; 4], name: &str) -> Option<usize> {
    let slot = weapons::slot_of_tag(group, name)?;
    if weapons::SLOTS[slot].grenade {
        return Some(slot);
    }
    let wp = load(map, group, name).ok()?;
    orient(&wp).ok().map(|_| slot)
}

/// What [`add_to`] did for each of a map's weapons that has a slot.
pub struct Drawn {
    pub slot: usize,
    pub result: Result<String>,
}

/// Draw each weapon of `map` that has a slot and is not in `set` yet into it.
/// A weapon that cannot be drawn is named in the result, not skipped.
pub fn add_to(set: &mut Set, map: &H1Map) -> Vec<Drawn> {
    let mut out = vec![];
    for (slot, s) in weapons::SLOTS.iter().enumerate() {
        if s.grenade || set.get(slot).is_some() || map.find(Group::new(&s.group), s.tag).is_none() {
            continue;
        }
        let result = load(map, &s.group, s.tag).and_then(|wp| Ok(glyph(&wp)?)).map(|(g, log)| {
            set.put(slot, g);
            log
        });
        out.push(Drawn { slot, result });
    }
    out
}

/// The set with the two grenades in it.
pub fn with_grenades(mut set: Set) -> Set {
    for (slot, s) in weapons::SLOTS.iter().enumerate() {
        if s.grenade {
            set.put(slot, weapons::grenade(s.tag.contains("plasma")));
        }
    }
    set
}
