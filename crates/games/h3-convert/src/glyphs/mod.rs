//! Pickup glyphs for the Halo 3 weapons, drawn from the weapons' own render
//! models and markers (docs/platform/input/button-icons.md, "Halo 3 weapon
//! glyphs"). The drawing is the game-neutral `weapon_glyph::draw`; this
//! module is Halo 3's side of it:
//!
//! 1. [`weapon`]: a weapon's `hlmt` names its render model, which is read and
//!    wound as the conversion reads it ([`crate::objects::render_model`]) and
//!    laid into the converted model shape ([`crate::model::to_halo1`]); from
//!    there the model's first visible permutation of each region and its
//!    markers are the drawing's [`Weapon`] (`h1_assets::glyphs::from_model`).
//!    The markers' names are matched with `_` and ` ` alike, so Halo 3's
//!    `primary_trigger` is the muzzle and its `left_hand` and `right_hand`
//!    the grip.
//! 2. [`add_to`]: each weapon slot of `h3_tags::weapons::SLOTS` the map holds
//!    and the set lacks is drawn into the set. A weapon that cannot be drawn
//!    is named in the result, not skipped.
//! 3. [`with_grenades`]: the four grenades are drawn in code, no model.
//!
//! The set is `h3_tags::weapons::Set`, kept at `<data>/h3/weapon-glyphs.h3wg`
//! by the import; the `glyphs` kit adds it to every font.
use std::io::{Read, Seek};

use h1_assets::glyphs::{Weapon, from_model};
use h3_map::resource::MapSet;
use h3_map::{FourCc, TagId as H3Id};
pub use h3_tags::weapons::{Glyph, Set};
use h3_tags::weapons::SLOTS;

use crate::arsenal::reference;
use crate::model::{self, RenderModel};
use crate::objects::{self, ModelRefs};
use crate::{Result, invalid};

/// The drawable weapon of a Halo 3 render model: see the module's step 1.
pub fn weapon_of(label: &str, m: &RenderModel) -> Result<Weapon> {
    let h1 = model::to_halo1(m, false)?;
    from_model(label, &h1).map_err(|e| invalid(format!("{label}: {e}")))
}

/// The weapon `id` (a `weap`) of `set`, read from its world model.
pub fn weapon<R: Read + Seek>(set: &mut MapSet<R>, id: H3Id, label: &str, prefix: &str) -> Result<Weapon> {
    let tag = set.main.read_typed(id)?;
    let hlmt = reference(&tag.root, "model", "hlmt")?.ok_or_else(|| invalid(format!("{label}: no model")))?;
    let refs = ModelRefs::read(&set.main.read_tag(hlmt)?, label)?;
    let render = refs.render.ok_or_else(|| invalid(format!("{label}: its model has no render model")))?;
    let (_, m) = objects::render_model(set, render, prefix, &mut Vec::new())?;
    weapon_of(label, &m)
}

/// What [`add_to`] did for each of a map's weapons that has a slot.
pub struct Drawn {
    /// The slot.
    pub slot: usize,
    /// How it was drawn (a line for the log), or why it was not.
    pub result: Result<String>,
}

/// Whether `set` has every slot a model draws.
pub fn is_complete(set: &Set) -> bool {
    SLOTS.iter().enumerate().all(|(slot, s)| s.grenade.is_some() || set.get(slot).is_some())
}

/// Draw each weapon of `set` that has a slot and is not in `glyphs` yet into
/// it. A weapon that cannot be drawn is named in the result.
pub fn add_to<R: Read + Seek>(glyphs: &mut Set, set: &mut MapSet<R>, prefix: &str) -> Vec<Drawn> {
    let mut out = vec![];
    for (slot, s) in SLOTS.iter().enumerate() {
        if s.grenade.is_some() || glyphs.get(slot).is_some() {
            continue;
        }
        let Some(id) = FourCc::new("weap").and_then(|g| set.main.find_tag(s.tag, g)) else { continue };
        let result = weapon(set, id, s.label, prefix).and_then(|wp| {
            let (g, log) = weapon_glyph::draw::glyph(&wp).map_err(|e| invalid(format!("{}: {e}", s.label)))?;
            glyphs.put(slot, g);
            Ok(log)
        });
        out.push(Drawn { slot, result });
    }
    out
}

/// The set with the four grenades in it.
pub fn with_grenades(mut set: Set) -> Set {
    for (slot, s) in SLOTS.iter().enumerate() {
        if let Some(kind) = s.grenade {
            set.put(slot, kind.glyph());
        }
    }
    set
}

#[cfg(test)]
mod tests;
