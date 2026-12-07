//! Halo 2-style pickup glyphs for another game's weapons, with no game named
//! (docs/platform/input/button-icons.md, "Weapon glyphs"). Retail's weapon
//! glyphs (conduit fonts, U+E112..U+E12B) are white bitmaps in eight alpha
//! levels, flush to their bounding box, 18 to 23 pixels tall and at most 100
//! wide. A game's crates give this crate a mesh with markers and a [`Layout`]
//! (the file's magic and version, the first code unit, the slot count) and
//! get back:
//!
//! - [`draw`]: a mesh, drawn side-on from its muzzle and hand markers at one
//!   world scale held to retail's range, into a [`Glyph`];
//! - [`grenade`] / [`Grenade`]: grenades drawn in code, no model needed;
//! - [`Set`]: the glyphs by slot, their file, and their patch into a font
//!   ([`font::patch::Patcher`]).
//!
//! The game crate owns what is the game's: which tag is which slot, where the
//! code units sit (kept disjoint from the other games', see
//! [`Layout::FIRST`]), and how its model and markers are read.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::marker::PhantomData;
use std::path::Path;

use font::Font;
use font::patch::Replacement;

pub mod draw;
mod grenades;

pub use grenades::{Grenade, grenade};

/// Retail's weapon glyphs are 18 to 23 pixels tall (most 22) and at most
/// 100 wide.
pub const MIN_HEIGHT: usize = 18;
/// See [`MIN_HEIGHT`].
pub const MAX_HEIGHT: usize = 23;
/// See [`MIN_HEIGHT`].
pub const MAX_WIDTH: usize = 100;
/// The alpha levels (of 15) retail's weapon glyphs use.
pub const LEVELS: [u8; 8] = [0, 3, 4, 7, 8, 11, 12, 15];
/// Alpha of a glyph's fill; its outline and creases are [`LINE`], its
/// brightest lines [`BRIGHT`].
pub const FILL: u8 = 7;
/// See [`FILL`].
pub const LINE: u8 = 11;
/// See [`FILL`].
pub const BRIGHT: u8 = 15;

/// One glyph: `alpha` is `width * height` values of 0 to 15, row-major.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Glyph {
    /// Width in pixels.
    pub width: u16,
    /// Height in pixels.
    pub height: u16,
    /// Alpha, 0 to 15.
    pub alpha: Vec<u8>,
}

impl Glyph {
    /// A glyph of `alpha`, `width * height` values.
    pub fn new(width: usize, height: usize, alpha: Vec<u8>) -> Self {
        assert_eq!(alpha.len(), width * height);
        Self { width: width as u16, height: height as u16, alpha }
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
        self.alpha.iter().map(|&a| (u16::from(a.min(15)) << 12) | 0x0fff).collect()
    }
}

/// What one game's glyph set is: its file's magic and version, the first
/// code unit and how many slots it has. A game's crate has one marker type
/// that implements this.
pub trait Layout {
    /// The file's first four bytes.
    const MAGIC: [u8; 4];
    /// The file's version: its layout and the drawing that made it. A file of
    /// another version is read as no set, so an import draws the glyphs
    /// again; raise it when the game's drawing changes.
    const VERSION: u8;
    /// Slot 0's code unit; slot `s`'s is `FIRST + s`. A private-use unit
    /// clear of the retail icons (U+E000..U+E3FF), the lobby's marks
    /// (U+E4xx), the weapon silhouettes' rows (U+E5xx), the Firefight skulls
    /// (U+E6xx) and every other game's range ([`ranges_are_disjoint`]).
    const FIRST: u16;
    /// How many slots.
    const SLOTS: usize;

    /// The code unit of slot `slot`'s glyph.
    fn unit(slot: usize) -> u16 {
        Self::FIRST + slot as u16
    }

    /// The slot a code unit is the glyph of.
    fn slot_of_unit(unit: u16) -> Option<usize> {
        let n = usize::from(unit.checked_sub(Self::FIRST)?);
        (n < Self::SLOTS).then_some(n)
    }
}

/// Whether the code unit ranges of two layouts share no unit.
pub const fn ranges_are_disjoint(a: (u16, usize), b: (u16, usize)) -> bool {
    let (a_end, b_end) = (a.0 as usize + a.1, b.0 as usize + b.1);
    a_end <= b.0 as usize || b_end <= a.0 as usize
}

/// The glyphs of one game by slot.
pub struct Set<L: Layout> {
    glyphs: Vec<Option<Glyph>>,
    layout: PhantomData<fn() -> L>,
}

impl<L: Layout> Clone for Set<L> {
    fn clone(&self) -> Self {
        Self { glyphs: self.glyphs.clone(), layout: PhantomData }
    }
}

impl<L: Layout> std::fmt::Debug for Set<L> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Set").field("glyphs", &self.glyphs).finish()
    }
}

impl<L: Layout> PartialEq for Set<L> {
    fn eq(&self, other: &Self) -> bool {
        self.glyphs == other.glyphs
    }
}

impl<L: Layout> Eq for Set<L> {}

impl<L: Layout> Default for Set<L> {
    fn default() -> Self {
        Self::new()
    }
}

impl<L: Layout> Set<L> {
    /// A set with no glyphs.
    pub fn new() -> Self {
        Self { glyphs: vec![None; L::SLOTS], layout: PhantomData }
    }

    /// Put `glyph` in `slot`.
    pub fn put(&mut self, slot: usize, glyph: Glyph) {
        if self.glyphs.len() < L::SLOTS {
            self.glyphs.resize(L::SLOTS, None);
        }
        self.glyphs[slot] = Some(glyph);
    }

    /// The glyph of `slot`.
    pub fn get(&self, slot: usize) -> Option<&Glyph> {
        self.glyphs.get(slot)?.as_ref()
    }

    /// How many slots have a glyph.
    pub fn len(&self) -> usize {
        self.glyphs.iter().flatten().count()
    }

    /// Whether no slot has a glyph.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The set's file: the layout's magic, a version, the slot count, then per
    /// slot a presence byte and, if present, width, height and one byte of
    /// alpha per pixel.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = L::MAGIC.to_vec();
        out.push(L::VERSION);
        out.push(L::SLOTS as u8);
        for slot in 0..L::SLOTS {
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

    /// A set from its file's bytes; `None` for anything else (another game's
    /// file, another version, damage).
    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        let rest = b.strip_prefix(&L::MAGIC)?;
        let (&version, rest) = rest.split_first()?;
        let (&count, mut rest) = rest.split_first()?;
        if version != L::VERSION || usize::from(count) != L::SLOTS {
            return None;
        }
        let mut set = Self::new();
        for slot in 0..L::SLOTS {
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

    /// Write the set to `path`, making its directory.
    pub fn write(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, self.to_bytes())
    }

    /// The glyphs `font` lacks, as retail's weapon glyphs sit: the width the
    /// advance, no x offset, the top on the font's ascent.
    pub fn replacements(&self, font: &Font<'_>) -> Vec<Replacement> {
        (0..L::SLOTS)
            .filter_map(|slot| Some((slot, self.get(slot)?)))
            .filter(|(slot, _)| !has_glyph(font, L::unit(*slot)))
            .map(|(slot, g)| Replacement {
                unit: L::unit(slot),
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

impl<L: Layout> font::patch::Patcher for Set<L> {
    fn patch(&self, data: &[u8]) -> Option<Vec<u8>> {
        Set::patch(self, data)
    }
}

/// Whether `font` draws `unit` as a picture of its own.
pub fn has_glyph(font: &Font<'_>, unit: u16) -> bool {
    let i = font.glyph_index(unit);
    i != 0 && i != font.glyph_index(0xffff) && font.record(i).is_ok_and(|r| r.width > 0 && r.height > 0)
}

#[cfg(test)]
mod tests;
