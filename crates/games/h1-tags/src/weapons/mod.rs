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
use std::path::Path;

use font::Font;
use font::patch::Replacement;

mod grenades;
pub use grenades::grenade;

/// U+E700: slot 0's glyph. Slot `s`'s is at `FIRST + s`. Clear of the
/// retail icons (U+E000 to U+E3FF), the lobby's marks (U+E4xx), the weapon
/// silhouettes' rows (U+E5xx) and the Firefight skulls (U+E600..).
pub const FIRST: u16 = 0xe700;

/// Retail's weapon glyphs are 18 to 23 pixels tall (most 22) and at most
/// 100 wide.
pub const MIN_HEIGHT: usize = 18;
pub const MAX_HEIGHT: usize = 23;
pub const MAX_WIDTH: usize = 100;
/// The alpha levels (of 15) retail's weapon glyphs use.
pub const LEVELS: [u8; 8] = [0, 3, 4, 7, 8, 11, 12, 15];
/// Alpha of a glyph's fill; its outline and creases are [`LINE`], its
/// brightest lines [`BRIGHT`].
pub const FILL: u8 = 7;
pub const LINE: u8 = 11;
pub const BRIGHT: u8 = 15;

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

/// One glyph: `alpha` is `width * height` values of 0 to 15, row-major.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Glyph {
    pub width: u16,
    pub height: u16,
    pub alpha: Vec<u8>,
}

impl Glyph {
    pub fn new(width: usize, height: usize, alpha: Vec<u8>) -> Self {
        assert_eq!(alpha.len(), width * height);
        Self {
            width: width as u16,
            height: height as u16,
            alpha,
        }
    }

    /// Alpha at (`x`, `y`).
    pub fn at(&self, x: usize, y: usize) -> u8 {
        self.alpha[y * usize::from(self.width) + x]
    }

    /// Within retail's weapon glyph metrics and levels, and flush to its
    /// bounding box (ink on every edge).
    pub fn is_retail_shaped(&self) -> bool {
        let (w, h) = (usize::from(self.width), usize::from(self.height));
        (MIN_HEIGHT..=MAX_HEIGHT).contains(&h)
            && (1..=MAX_WIDTH).contains(&w)
            && self.alpha.iter().all(|a| LEVELS.contains(a))
            && (0..w).any(|x| self.at(x, 0) > 0)
            && (0..w).any(|x| self.at(x, h - 1) > 0)
            && (0..h).any(|y| self.at(0, y) > 0)
            && (0..h).any(|y| self.at(w - 1, y) > 0)
    }

    /// White ARGB4444, row-major.
    pub fn pixels(&self) -> Vec<u16> {
        self.alpha
            .iter()
            .map(|&a| (u16::from(a.min(15)) << 12) | 0x0fff)
            .collect()
    }
}

/// The glyphs by slot.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Set {
    glyphs: Vec<Option<Glyph>>,
}

const MAGIC: &[u8; 4] = b"H1WG";
/// The file's version: its layout and the drawing that made it. A file of
/// another version is read as no set, so an import draws the glyphs again;
/// raise it when `h1_assets::glyphs` or [`grenade`] draws differently.
pub const VERSION: u8 = 1;

impl Set {
    pub fn new() -> Self {
        Self {
            glyphs: vec![None; SLOTS.len()],
        }
    }

    pub fn put(&mut self, slot: usize, glyph: Glyph) {
        if self.glyphs.len() < SLOTS.len() {
            self.glyphs.resize(SLOTS.len(), None);
        }
        self.glyphs[slot] = Some(glyph);
    }

    pub fn get(&self, slot: usize) -> Option<&Glyph> {
        self.glyphs.get(slot)?.as_ref()
    }

    /// How many slots have a glyph.
    pub fn len(&self) -> usize {
        self.glyphs.iter().flatten().count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The set's file: `H1WG`, a version, the slot count, then per slot a
    /// presence byte and, if present, width, height and one byte of alpha
    /// per pixel.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.push(VERSION);
        out.push(SLOTS.len() as u8);
        for slot in 0..SLOTS.len() {
            match self.get(slot) {
                Some(g) => {
                    out.extend([1, g.width as u8, g.height as u8]);
                    out.extend(&g.alpha);
                }
                None => out.push(0),
            }
        }
        out
    }

    /// A set from its file's bytes; `None` for anything else.
    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        let rest = b.strip_prefix(MAGIC)?;
        let (&version, rest) = rest.split_first()?;
        let (&count, mut rest) = rest.split_first()?;
        if version != VERSION || usize::from(count) != SLOTS.len() {
            return None;
        }
        let mut set = Self::new();
        for slot in 0..SLOTS.len() {
            let (&present, r) = rest.split_first()?;
            rest = r;
            if present == 0 {
                continue;
            }
            let (&w, &h) = (rest.first()?, rest.get(1)?);
            let n = usize::from(w) * usize::from(h);
            let alpha = rest.get(2..2 + n)?;
            if w == 0 || h == 0 || alpha.iter().any(|&a| a > 15) {
                return None;
            }
            set.put(slot, Glyph::new(w.into(), h.into(), alpha.to_vec()));
            rest = &rest[2 + n..];
        }
        rest.is_empty().then_some(set)
    }

    /// The set kept at `path`; `None` when there is no file or it is not
    /// a set.
    pub fn read(path: &Path) -> Option<Self> {
        Self::from_bytes(&std::fs::read(path).ok()?)
    }

    pub fn write(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, self.to_bytes())
    }

    /// The glyphs `font` lacks, as retail's weapon glyphs sit: the width
    /// the advance, no x offset, the top on the font's ascent.
    pub fn replacements(&self, font: &Font<'_>) -> Vec<Replacement> {
        (0..SLOTS.len())
            .filter_map(|slot| Some((slot, self.get(slot)?)))
            .filter(|(slot, _)| !has_glyph(font, unit(*slot)))
            .map(|(slot, g)| Replacement {
                unit: unit(slot),
                width: g.width,
                height: g.height,
                advance: g.width as i16,
                x_offset: 0,
                y_offset: None,
                pixels: g.pixels(),
            })
            .collect()
    }

    /// The font file `data` with the set's glyphs it lacks added; `None`
    /// when it is not a font, has them all, or the patch fails.
    pub fn patch(&self, data: &[u8]) -> Option<Vec<u8>> {
        let add = self.replacements(&Font::parse(data).ok()?);
        if add.is_empty() {
            return None;
        }
        let out = font::patch::apply(data, &add).ok()?;
        Font::parse(&out).ok()?.validate().ok()?;
        Some(out)
    }
}

impl font::patch::Patcher for Set {
    fn patch(&self, data: &[u8]) -> Option<Vec<u8>> {
        Set::patch(self, data)
    }
}

/// Whether `font` draws `unit` as a picture of its own.
pub fn has_glyph(font: &Font<'_>, unit: u16) -> bool {
    let i = font.glyph_index(unit);
    i != 0
        && i != font.glyph_index(0xffff)
        && font.record(i).is_ok_and(|r| r.width > 0 && r.height > 0)
}

#[cfg(test)]
mod tests;
