//! Halo 2-style pickup glyphs for the Halo 1 weapons
//! (docs/platform/input/button-icons.md, "Halo 1 weapon glyphs"): one white
//! picture per weapon at a private-use code unit of its own, U+E700 on,
//! that a pickup or swap prompt row names the way a retail row names the
//! battle rifle's U+E112.
//!
//! The pictures are not in the repository. `h2 import halo1` draws each
//! from the weapon's own model (`h1_assets::glyphs`) and the two grenades
//! in code ([`grenade`]), and keeps them in a [`Set`] file under the data
//! root; the `glyphs` kit adds that set to every font ([`Set::replacements`]).
//!
//! A glyph is built to retail's weapon glyphs' metrics ([`MIN_HEIGHT`],
//! [`MAX_HEIGHT`], [`MAX_WIDTH`]): flush to its bounding box, its advance its
//! width, its top on the font's ascent line, in the eight alpha levels a
//! run byte carries ([`LEVELS`]).
pub use weapon_glyph::{BRIGHT, FILL, Glyph, LEVELS, LINE, MAX_HEIGHT, MAX_WIDTH, MIN_HEIGHT, grenade, has_glyph};
use weapon_glyph::Layout;

/// U+E700: slot 0's glyph. Slot `s`'s is at `FIRST + s`. Clear of the
/// retail icons (U+E000 to U+E3FF), the lobby's marks (U+E4xx), the weapon
/// silhouettes' rows (U+E5xx) and the Firefight skulls (U+E600..); Halo 3's
/// range starts at U+E780 (`h3_assets::glyphs`), so the two stay disjoint.
pub const FIRST: u16 = 0xe700;

/// Which Halo 1 tag a slot is the glyph of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    /// A name to say.
    pub label: &'static str,
    /// The object's tag group, `weap` or `eqip`.
    pub group: [u8; 4],
    /// Its tag name, lower case.
    pub tag: &'static str,
    /// Drawn in code, not from a model.
    pub grenade: bool,
}

const fn weapon(label: &'static str, tag: &'static str) -> Slot {
    Slot {
        label,
        group: *b"weap",
        tag,
        grenade: false,
    }
}

const fn grenade_slot(label: &'static str, tag: &'static str) -> Slot {
    Slot {
        label,
        group: *b"eqip",
        tag,
        grenade: true,
    }
}

/// The slots, in code unit order. The plasma cannon is Custom Edition's.
pub const SLOTS: [Slot; 14] = [
    weapon("assault rifle", "weapons\\assault rifle\\assault rifle"),
    weapon("pistol", "weapons\\pistol\\pistol"),
    weapon("sniper rifle", "weapons\\sniper rifle\\sniper rifle"),
    weapon("shotgun", "weapons\\shotgun\\shotgun"),
    weapon("rocket launcher", "weapons\\rocket launcher\\rocket launcher"),
    weapon("plasma pistol", "weapons\\plasma pistol\\plasma pistol"),
    weapon("plasma rifle", "weapons\\plasma rifle\\plasma rifle"),
    weapon("needler", "weapons\\needler\\needler"),
    weapon("flamethrower", "weapons\\flamethrower\\flamethrower"),
    weapon("fuel rod gun", "weapons\\fuel rod gun\\fuel rod"),
    weapon("energy sword", "weapons\\energy sword\\energy sword"),
    grenade_slot("frag grenade", "weapons\\frag grenade\\frag grenade"),
    grenade_slot("plasma grenade", "weapons\\plasma grenade\\plasma grenade"),
    weapon("plasma cannon", "weapons\\plasma_cannon\\plasma_cannon"),
];

/// The code unit of slot `slot`'s glyph.
pub const fn unit(slot: usize) -> u16 {
    FIRST + slot as u16
}

/// The slot a code unit is the glyph of.
pub fn slot_of_unit(unit: u16) -> Option<usize> {
    let n = usize::from(unit.checked_sub(FIRST)?);
    (n < SLOTS.len()).then_some(n)
}

/// The slot of the Halo 1 object `name` of group `group` (case ignored).
pub fn slot_of_tag(group: &[u8; 4], name: &str) -> Option<usize> {
    SLOTS
        .iter()
        .position(|s| &s.group == group && s.tag.eq_ignore_ascii_case(name))
}

/// The file's version: its layout and the drawing that made it. A file of
/// another version is read as no set, so an import draws the glyphs again;
/// raise it when `h1_assets::glyphs` or [`grenade`] draws differently.
pub const VERSION: u8 = 1;

/// Halo 1's glyph file and code units ([`FIRST`], [`SLOTS`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct H1;

impl Layout for H1 {
    const MAGIC: [u8; 4] = *b"H1WG";
    const VERSION: u8 = VERSION;
    const FIRST: u16 = FIRST;
    const SLOTS: usize = SLOTS.len();
}

/// The glyphs by slot.
pub type Set = weapon_glyph::Set<H1>;

#[cfg(test)]
use font::Font;

#[cfg(test)]
mod tests;
