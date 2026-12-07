//! Halo 2-style pickup glyphs for the Halo 3 weapons and grenades
//! (docs/platform/input/button-icons.md, "Halo 3 weapon glyphs"): one white
//! picture per converted item at a private-use code unit of its own, U+E780
//! on, that a pickup or swap prompt row names the way a retail row names the
//! battle rifle's U+E112.
//!
//! The pictures are not in the repository. `h2 import halo3` draws each
//! weapon from its own render model and markers (`h3_convert::glyphs`,
//! through the game-neutral `weapon_glyph`) and each grenade in code, and
//! keeps them in a [`Set`] file under the data root; the `glyphs` kit adds
//! that set to every font ([`Set::replacements`]).
//!
//! The slots are the weapons and grenades of `content/halo3/sandboxes/
//! halo3.sandbox.yaml`, by the path of the Halo 3 tag (the sandbox row's
//! path less its `halo3\` prefix).
use weapon_glyph::Layout;
pub use weapon_glyph::{Glyph, Grenade, grenade, has_glyph};

/// U+E780: slot 0's glyph. Slot `s`'s is at `FIRST + s`, through
/// [`LAST`]. Clear of Halo 1's range (U+E700..U+E70D, `h1_tags::weapons`),
/// the retail icons (U+E000 to U+E3FF), the lobby's marks (U+E4xx), the
/// weapon silhouettes' rows (U+E5xx) and the Firefight skulls (U+E600..).
pub const FIRST: u16 = 0xe780;

/// The last slot's code unit.
pub const LAST: u16 = FIRST + SLOTS.len() as u16 - 1;

/// What a slot is the glyph of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    /// The item's name, as a pickup row says it.
    pub label: &'static str,
    /// The tag group, `weap` or `eqip`.
    pub group: [u8; 4],
    /// The Halo 3 tag's path, lower case, as the map holds it.
    pub tag: &'static str,
    /// Drawn in code, not from a model.
    pub grenade: Option<Grenade>,
}

const fn weapon(label: &'static str, tag: &'static str) -> Slot {
    Slot { label, group: *b"weap", tag, grenade: None }
}

const fn thrown(label: &'static str, tag: &'static str, kind: Grenade) -> Slot {
    Slot { label, group: *b"eqip", tag, grenade: Some(kind) }
}

/// The slots, in code unit order: the weapons, then the four grenades.
pub const SLOTS: [Slot; 26] = [
    weapon("assault rifle", "objects\\weapons\\rifle\\assault_rifle\\assault_rifle"),
    weapon("smg", "objects\\weapons\\rifle\\smg\\smg"),
    weapon("battle rifle", "objects\\weapons\\rifle\\battle_rifle\\battle_rifle"),
    weapon("carbine", "objects\\weapons\\rifle\\covenant_carbine\\covenant_carbine"),
    weapon("magnum", "objects\\weapons\\pistol\\magnum\\magnum"),
    weapon("plasma pistol", "objects\\weapons\\pistol\\plasma_pistol\\plasma_pistol"),
    weapon("plasma rifle", "objects\\weapons\\rifle\\plasma_rifle\\plasma_rifle"),
    weapon("needler", "objects\\weapons\\pistol\\needler\\needler"),
    weapon("sniper rifle", "objects\\weapons\\rifle\\sniper_rifle\\sniper_rifle"),
    weapon("rocket launcher", "objects\\weapons\\support_high\\rocket_launcher\\rocket_launcher"),
    weapon("shotgun", "objects\\weapons\\rifle\\shotgun\\shotgun"),
    weapon("flamethrower", "objects\\weapons\\turret\\flamethrower\\flamethrower"),
    weapon("energy sword", "objects\\weapons\\melee\\energy_blade\\energy_blade"),
    weapon("brute shot", "objects\\weapons\\support_low\\brute_shot\\brute_shot"),
    weapon("beam rifle", "objects\\weapons\\rifle\\beam_rifle\\beam_rifle"),
    weapon("fuel rod cannon", "objects\\weapons\\support_high\\flak_cannon\\flak_cannon"),
    weapon("sentinel beam", "objects\\weapons\\support_low\\sentinel_gun\\sentinel_gun"),
    weapon("mauler", "objects\\weapons\\pistol\\excavator\\excavator"),
    weapon("spiker", "objects\\weapons\\rifle\\spike_rifle\\spike_rifle"),
    weapon("gravity hammer", "objects\\weapons\\melee\\gravity_hammer\\gravity_hammer"),
    weapon("spartan laser", "objects\\weapons\\support_high\\spartan_laser\\spartan_laser"),
    weapon("missile pod", "objects\\weapons\\turret\\missile_pod\\missile_pod"),
    thrown("frag grenade", "objects\\weapons\\grenade\\frag_grenade\\frag_grenade", Grenade::Frag),
    thrown("plasma grenade", "objects\\weapons\\grenade\\plasma_grenade\\plasma_grenade", Grenade::Plasma),
    thrown("spike grenade", "objects\\weapons\\grenade\\claymore_grenade\\claymore_grenade", Grenade::Spike),
    thrown("firebomb grenade", "objects\\weapons\\grenade\\firebomb_grenade\\firebomb_grenade", Grenade::Fire),
];

/// The file's version: its layout and the drawing that made it. A file of
/// another version is read as no set, so an import draws the glyphs again;
/// raise it when `h3_convert::glyphs` or the grenades draw differently.
pub const VERSION: u8 = 1;

/// Halo 3's glyph file and code units ([`FIRST`], [`SLOTS`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct H3;

impl Layout for H3 {
    const MAGIC: [u8; 4] = *b"H3WG";
    const VERSION: u8 = VERSION;
    const FIRST: u16 = FIRST;
    const SLOTS: usize = SLOTS.len();
}

/// The glyphs by slot.
pub type Set = weapon_glyph::Set<H3>;

/// The code unit of slot `slot`'s glyph.
pub const fn unit(slot: usize) -> u16 {
    FIRST + slot as u16
}

/// The slot a code unit is the glyph of.
pub fn slot_of_unit(unit: u16) -> Option<usize> {
    H3::slot_of_unit(unit)
}

/// The slot of the Halo 3 item `path` of group `group` (case ignored; a
/// leading `halo3\` is the store's prefix and is ignored too).
pub fn slot_of_tag(group: &[u8; 4], path: &str) -> Option<usize> {
    let path = path.strip_prefix("halo3\\").unwrap_or(path);
    SLOTS.iter().position(|s| &s.group == group && s.tag.eq_ignore_ascii_case(path))
}

/// The argument of a weapon's pickup and swap prompt rows: its name and its
/// glyph inline, as the Halo 1 sandbox's weapon argument shows them
/// (`h1_assets::text::events`), so a row that says "pick up %1" reads
/// "pick up battle rifle <glyph>".
pub fn prompt_argument(slot: usize) -> Option<String> {
    let s = SLOTS.get(slot)?;
    Some(format!("{} {}", s.label, char::from_u32(u32::from(unit(slot)))?))
}

#[cfg(test)]
mod tests;
