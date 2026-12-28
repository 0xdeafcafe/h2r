//! The Font editor's document (docs/apps/studio/fonts.md): Halo 2's packed
//! fonts, read from the open source's `fonts` folder (a disc image's
//! `/maps/fonts`, a maps folder's `fonts` beside the maps) or one font
//! file, and one of them open as edited bytes.
//!
//! Halo 2 (Xbox) fonts are not tags: they are files the engine loads by
//! `font_table.txt` line (`crates/formats/font`, docs/formats/font/fonts.md).
//! Every edit is a new copy of the file's bytes ([`font::patch::apply`],
//! [`font::edit`]) and one undo step; nothing is written until Save, which
//! writes the edited file where it is asked to (never over a disc image,
//! never inside a Git checkout). The browser build reads the open disc's a
//! font at a time and saves one as a download (`app/browser/fonts.rs`).
//!
//! - Pixels: a glyph is edited on an [`EditBox`] (the line's height, the
//!   pen's width) as RGBA, painted with `bitmap_edit`'s brush, then cut to
//!   its own box and any ink outside it, and quantised to the ARGB4444 alphas a glyph stream holds.
//! - Metrics and kerning: [`font::edit::set_metrics`], [`font::edit::set_kerning`].
//! - Import: a TTF or OTF rasterised by `ab_glyph` at a pixel size, white
//!   with coverage as alpha, optionally sheared ([`font::edit::shear`]).
//! - Italic: the shear of a run of units the font has. Halo 1's HUD text
//!   draws in Halo 2's `conduit-13` (docs/games/h1-runtime/hud.md), and
//!   Halo 1's own HUD numbers are slanted art, so the owner's italic HUD
//!   font is this shear of that font.

use std::path::{Path, PathBuf};

use bitmap_edit::{Brush, Canvas, Stroke};
use font::edit::{self, Metrics};
use font::encode::quantize_alpha;
use font::patch::{self, Replacement};
use font::KernPair;

use crate::app::map_pack::Picture;

/// The italic slant the editor offers first: pixels right per pixel up.
/// About Halo 1's HUD digits' lean (12 by 128 cells, slanted by a fifth).
pub const SLANT: f32 = 0.2;
/// Undo steps kept.
const UNDO: usize = 64;
/// Why the open font cannot be saved with no output file, and where to
/// name one: the unsaved-edits list's row says it.
pub const NO_OUTPUT: &str =
    "it has no output file yet: Review opens the font, where Save font as\u{2026} names one, or Saves to under Properties";
/// The same on the Fonts page itself, where Save is off without an output
/// file: the toolbar's Save, File > Save and Cmd+S all give it
/// (`App::font_save_off`), and **Save font as…** stays on.
pub const NO_OUTPUT_HERE: &str = "No output file yet: Save font as\u{2026} names one, or Saves to under Properties";

/// Where the fonts are read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// A disc image: its `/maps/fonts`.
    Disc(PathBuf),
    /// A folder of font files (with or without `font_table.txt`).
    Folder(PathBuf),
    /// One font file.
    File(PathBuf),
}

impl Origin {
    pub fn path(&self) -> &Path {
        match self {
            Origin::Disc(p) | Origin::Folder(p) | Origin::File(p) => p,
        }
    }

    /// `disc`, `folder` or `file`, as the API says.
    pub fn kind(&self) -> &'static str {
        match self {
            Origin::Disc(_) => "disc",
            Origin::Folder(_) => "folder",
            Origin::File(_) => "file",
        }
    }

    /// A path as an origin: a directory is a folder, a file that parses as
    /// a font is one font, anything else a disc image.
    #[cfg(feature = "native")]
    pub fn of(path: &Path) -> Origin {
        if path.is_dir() {
            return Origin::Folder(path.to_path_buf());
        }
        use std::io::{Read, Seek, SeekFrom};

        let is_font = (|| -> std::io::Result<bool> {
            let mut file = std::fs::File::open(path)?;
            file.seek(SeekFrom::Start(font::HEADER_OFFSET as u64))?;
            let mut magic = [0; 4];
            file.read_exact(&mut magic)?;
            if u32::from_le_bytes(magic) != font::MAGIC {
                return Ok(false);
            }
            file.rewind()?;
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            Ok(font::Font::parse(&bytes).is_ok())
        })().unwrap_or(false);
        if is_font { Origin::File(path.to_path_buf()) } else { Origin::Disc(path.to_path_buf()) }
    }
}

/// One font file of the origin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub bytes: u64,
    /// The `font_table.txt` lines (engine font ids, from 0) that name it.
    pub slots: Vec<usize>,
}

pub(super) fn table_lines(b: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(b)
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(super) fn with_slots(table: &[String], files: Vec<(String, u64)>) -> Vec<Listed> {
    let mut out: Vec<Listed> = files
        .into_iter()
        .map(|(name, bytes)| Listed {
            slots: table
                .iter()
                .enumerate()
                .filter(|(_, t)| t.eq_ignore_ascii_case(&name))
                .map(|(i, _)| i)
                .collect(),
            name,
            bytes,
        })
        .collect();
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

/// The font the game calls first, else the first there is.
pub fn front(list: &[Listed]) -> Option<&str> {
    let named = list.iter().filter_map(|f| f.slots.first().map(|slot| (slot, f))).min_by_key(|(slot, _)| **slot);
    named.map(|(_, f)| f).or(list.first()).map(|f| f.name.as_str())
}

#[cfg(feature = "native")]
fn open_disc(path: &Path) -> Result<xiso::Xiso<std::io::BufReader<std::fs::File>>, String> {
    let f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    xiso::Xiso::open(std::io::BufReader::new(f)).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(feature = "native")]
const DISC_FONTS: &str = "/maps/fonts/";

/// The fonts `origin` holds: every file but the `.txt` tables, with the
/// `font_table.txt` lines that name each.
#[cfg(feature = "native")]
pub fn list(origin: &Origin) -> Result<Vec<Listed>, String> {
    match origin {
        Origin::File(p) => {
            let bytes = std::fs::metadata(p).map_err(|e| format!("{}: {e}", p.display()))?.len();
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            Ok(vec![Listed { name, bytes, slots: Vec::new() }])
        }
        Origin::Folder(dir) => {
            let rd = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            let mut files = Vec::new();
            for e in rd.flatten() {
                let p = e.path();
                let name = e.file_name().to_string_lossy().into_owned();
                if p.is_file() && !name.to_ascii_lowercase().ends_with(".txt") {
                    files.push((name, e.metadata().map(|m| m.len()).unwrap_or(0)));
                }
            }
            let table = std::fs::read(dir.join("font_table.txt")).map(|b| table_lines(&b)).unwrap_or_default();
            Ok(with_slots(&table, files))
        }
        Origin::Disc(path) => {
            let mut x = open_disc(path)?;
            let entries = x.entries().map_err(|e| e.to_string())?;
            let under = |e: &xiso::Entry| !e.is_dir && e.path.to_ascii_lowercase().starts_with(DISC_FONTS);
            let mut table = Vec::new();
            let mut files = Vec::new();
            for e in entries.iter().filter(|e| under(e)) {
                let name = e.path[DISC_FONTS.len()..].to_owned();
                if name.eq_ignore_ascii_case("font_table.txt") {
                    table = x.read(e).map(|b| table_lines(&b)).unwrap_or_default();
                } else if !name.to_ascii_lowercase().ends_with(".txt") {
                    files.push((name, u64::from(e.size)));
                }
            }
            if files.is_empty() {
                return Err(format!("no fonts under {DISC_FONTS} on {}", path.display()));
            }
            Ok(with_slots(&table, files))
        }
    }
}

/// The bytes of font `name` of `origin`.
#[cfg(feature = "native")]
pub fn read(origin: &Origin, name: &str) -> Result<Vec<u8>, String> {
    let bytes = match origin {
        Origin::File(p) => std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?,
        Origin::Folder(dir) => {
            if name.contains(['/', '\\']) || name == ".." {
                return Err(format!("{name:?} is not a font of the folder"));
            }
            let p = dir.join(name);
            std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?
        }
        Origin::Disc(path) => {
            let mut x = open_disc(path)?;
            let entries = x.entries().map_err(|e| e.to_string())?;
            let want = format!("{DISC_FONTS}{name}");
            let e = entries
                .iter()
                .find(|e| !e.is_dir && e.path.eq_ignore_ascii_case(&want))
                .ok_or_else(|| format!("no font {name:?} on the disc"))?;
            x.read(e).map_err(|e| e.to_string())?
        }
    };
    font::Font::parse(&bytes).map_err(|e| format!("{name}: {e}"))?;
    Ok(bytes)
}

/// One unit of the open font, as the glyph grid shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlyphRow {
    pub unit: u16,
    pub index: u32,
    pub width: u16,
    pub height: u16,
    pub advance: i16,
    pub x_offset: i16,
    pub y_offset: i16,
}

/// The units the font draws a glyph of its own for: every unit whose
/// record is neither record 0 nor the stand-in U+FFFF reads, and the space.
pub fn rows(f: &font::Font<'_>) -> Vec<GlyphRow> {
    let stand = f.glyph_index(0xffff);
    (0..=u16::MAX)
        .filter_map(|u| {
            let index = f.glyph_index(u);
            let own = (index != 0 && index != stand) || u == 0x20;
            if !own || (0xd800..=0xdfff).contains(&u) {
                return None;
            }
            let r = f.record(index).ok()?;
            Some(GlyphRow {
                unit: u,
                index,
                width: r.width,
                height: r.height,
                advance: r.advance,
                x_offset: r.x_offset,
                y_offset: r.y_offset,
            })
        })
        .collect()
}

/// Read a unit range: `all`, or items split by commas, each one unit or
/// `first-last`. A unit is one character, `U+XXXX` or `0xXXXX` (write the
/// hyphen and the comma as `U+002D` and `U+002C`).
pub fn parse_units(text: &str, all: &[GlyphRow]) -> Result<Vec<u16>, String> {
    let t = text.trim();
    if t.eq_ignore_ascii_case("all") {
        return Ok(all.iter().map(|r| r.unit).collect());
    }
    let one = |s: &str| -> Result<u16, String> {
        let s = s.trim();
        let hex = s.strip_prefix("U+").or_else(|| s.strip_prefix("u+")).or_else(|| s.strip_prefix("0x"));
        if let Some(h) = hex {
            return u16::from_str_radix(h, 16).map_err(|_| format!("{s:?} is not a unit"));
        }
        let mut cs = s.chars();
        match (cs.next(), cs.next()) {
            (Some(c), None) => u16::try_from(u32::from(c)).map_err(|_| format!("{c:?} is past U+FFFF")),
            _ => Err(format!("{s:?} is not one character, U+XXXX or 0xXXXX")),
        }
    };
    let mut out = Vec::new();
    for item in t.split(',').filter(|i| !i.trim().is_empty()) {
        let item = item.trim();
        // A range's hyphen is the one past the first character.
        let split = item.char_indices().skip(1).find(|(_, c)| *c == '-').map(|(i, _)| i);
        match split {
            Some(i) => {
                let (a, b) = (one(&item[..i])?, one(&item[i + 1..])?);
                if a > b {
                    return Err(format!("{item:?} runs backwards"));
                }
                out.extend(a..=b);
            }
            None => out.push(one(item)?),
        }
    }
    if out.is_empty() {
        return Err("no units named".into());
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// The units of `all` a glyph search names, in the grid's order: every
/// unit for an empty query; the units a range names ([`parse_units`]:
/// `A-Z`, `U+0041`, `0x41`, one character); else the units whose label
/// ([`label`]) holds the query, case aside (`0041`, `u+00`).
pub fn search_units(all: &[GlyphRow], query: &str) -> Vec<u16> {
    let q = query.trim();
    if q.is_empty() {
        return all.iter().map(|r| r.unit).collect();
    }
    if let Ok(named) = parse_units(q, all) {
        let hits: Vec<u16> = all.iter().map(|r| r.unit).filter(|u| named.binary_search(u).is_ok()).collect();
        if !hits.is_empty() {
            return hits;
        }
    }
    let q = q.to_lowercase();
    all.iter().map(|r| r.unit).filter(|u| label(*u).to_lowercase().contains(&q)).collect()
}

/// How many changes `now` holds over `was`, from comparing the two files:
/// one for each unit whose glyph (pixels, size or metrics) differs, one for
/// the kerning table, one for the line metrics. Bytes that differ in none
/// of those (a stream no record reads) count one.
pub fn count_changes(now: &[u8], was: &[u8]) -> usize {
    if now == was {
        return 0;
    }
    let Some(c) = changes_between(now, was) else { return 1 };
    (c.characters + usize::from(c.kerning) + usize::from(c.line)).max(1)
}

/// What differs between two font files, by kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// The characters whose pixels, size or numbers differ.
    pub characters: usize,
    /// The kerning pairs added, taken away or moved.
    pub pairs: usize,
    /// The kerning table differs, if only in its order.
    pub kerning: bool,
    /// The ascent, the descent or the leading differs.
    pub line: bool,
}

impl Changes {
    /// As a row says it: `1 character, 2 pairs`.
    pub fn words(&self) -> String {
        let many = |n: usize, one: &str| match n {
            0 => None,
            1 => Some(format!("1 {one}")),
            n => Some(format!("{n} {one}s")),
        };
        let order = (self.kerning && self.pairs == 0).then(|| "the order of the pairs".to_owned());
        let line = self.line.then(|| "the line height".to_owned());
        let said: Vec<String> = [many(self.characters, "character"), many(self.pairs, "pair"), order, line].into_iter().flatten().collect();
        if said.is_empty() { "Bytes no character uses".to_owned() } else { said.join(", ") }
    }
}

/// What `now` holds over `was`, or none where either is no font.
pub fn changes_between(now: &[u8], was: &[u8]) -> Option<Changes> {
    let (a, b) = (font::Font::parse(now).ok()?, font::Font::parse(was).ok()?);
    let shape = |r: &GlyphRow| (r.width, r.height, r.advance, r.x_offset, r.y_offset);
    let (ra, rb) = (rows(&a), rows(&b));
    let ma: std::collections::BTreeMap<u16, &GlyphRow> = ra.iter().map(|r| (r.unit, r)).collect();
    let mb: std::collections::BTreeMap<u16, &GlyphRow> = rb.iter().map(|r| (r.unit, r)).collect();
    let units: std::collections::BTreeSet<u16> = ma.keys().chain(mb.keys()).copied().collect();
    let characters = units
        .into_iter()
        .filter(|u| match (ma.get(u), mb.get(u)) {
            (Some(x), Some(y)) => {
                shape(x) != shape(y) || a.glyph(*u).ok().map(|g| g.pixels) != b.glyph(*u).ok().map(|g| g.pixels)
            }
            _ => true,
        })
        .count();
    let pairs = |h: &font::Header| -> std::collections::BTreeMap<_, _> { h.kerning.iter().map(|p| ((p.first, p.second), p.amount)).collect() };
    let (pa, pb) = (pairs(&a.header), pairs(&b.header));
    let keys: std::collections::BTreeSet<_> = pa.keys().chain(pb.keys()).collect();
    let line = |h: &font::Header| (h.ascent, h.descent, h.leading);
    Some(Changes {
        characters,
        pairs: keys.into_iter().filter(|k| pa.get(k) != pb.get(k)).count(),
        kerning: a.header.kerning != b.header.kerning,
        line: line(&a.header) != line(&b.header),
    })
}

/// ARGB4444 from straight RGBA8: alpha snapped to a run level.
pub fn argb4444(p: [u8; 4]) -> u16 {
    let a4 = quantize_alpha(((u16::from(p[3]) * 15 + 127) / 255).min(15));
    a4 << 12 | u16::from(p[0] >> 4) << 8 | u16::from(p[1] >> 4) << 4 | u16::from(p[2] >> 4)
}

pub use super::glyph_set::rgba8;

/// `text` as the game lays it out in `font` (`font::render`), each glyph in
/// its own colours.
pub fn line_in(font: &font::Font<'_>, text: &str) -> Result<Picture, String> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let options = font::RenderOptions { glyph_colors: true, ..Default::default() };
    let b = font::render(font, &units, options).map_err(|e| e.to_string())?;
    Ok(Picture { width: b.width, height: b.height, rgba: b.rgba })
}

/// A glyph laid out for painting: a box the line's height (ascent above
/// the baseline, descent below) and the pen step's width, the glyph's
/// pixels in it where the game draws them. `left` and `top` are the box's
/// corner from the pen and the baseline (Y down).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditBox {
    pub unit: u16,
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    /// `x_offset + advance`: where the pen goes, kept by the edit.
    pub pen: i32,
    pub rgba: Vec<u8>,
    /// The glyph's own bitmap in this box: its first and last column and
    /// row (`[x0, y0, x1, y1]`). None for one with no pixels here.
    own: Option<[i32; 4]>,
}

impl EditBox {
    /// Unit `unit` of `f` in its box. A unit the font lacks is an empty
    /// box half the ascent wide.
    pub fn of(f: &font::Font<'_>, unit: u16) -> Result<EditBox, String> {
        let (asc, desc) = (i32::from(f.header.ascent), i32::from(f.header.descent));
        let has = f.has_glyph(unit);
        let (r, pixels) = if has {
            let g = f.glyph(unit).map_err(|e| e.to_string())?;
            (Some(g.record), g.pixels)
        } else {
            (None, Vec::new())
        };
        let (w, h, adv, x, y) = match r {
            Some(r) => (
                i32::from(r.width),
                i32::from(r.height),
                i32::from(r.advance),
                i32::from(r.x_offset),
                i32::from(r.y_offset),
            ),
            None => (0, 0, (asc / 2).max(1), 0, asc),
        };
        let pen = x + adv;
        let left = x.min(0);
        let right = (x + w).max(pen).max(left + 1);
        let width = (right - left + 2).clamp(1, 128);
        let top = -asc.max(y);
        let bottom = desc.max(h - y).max(top + 1);
        let height = (bottom - top).clamp(1, 128);
        let mut rgba = vec![0u8; (width * height * 4) as usize];
        for gy in 0..h {
            for gx in 0..w {
                let (bx, by) = (x - left + gx, -y - top + gy);
                if bx < 0 || by < 0 || bx >= width || by >= height {
                    continue;
                }
                let p = rgba8(pixels[(gy * w + gx) as usize]);
                let o = ((by * width + bx) * 4) as usize;
                rgba[o..o + 4].copy_from_slice(&p);
            }
        }
        let (ox, oy) = (x - left, -y - top);
        let own = [ox.max(0), oy.max(0), (ox + w).min(width) - 1, (oy + h).min(height) - 1];
        let own = (own[0] <= own[2] && own[1] <= own[3]).then_some(own);
        Ok(EditBox { unit, left, top, width: width as u32, height: height as u32, pen, rgba, own })
    }

    /// The glyph `rgba` (this box's size) draws: its own bitmap, grown to
    /// hold ink painted outside it, with the offsets that keep it where it
    /// was painted and an advance that keeps the pen step. Paint inside the
    /// bitmap leaves its size and offsets alone, clear edges included. No
    /// ink is a 1 by 1 clear glyph.
    pub fn replacement(&self, rgba: &[u8]) -> Replacement {
        let (w, h) = (self.width as i32, self.height as i32);
        let px: Vec<u16> = rgba.chunks_exact(4).map(|c| argb4444([c[0], c[1], c[2], c[3]])).collect();
        let ink = |x: i32, y: i32| px[(y * w + x) as usize] >> 12 != 0;
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, -1, -1);
        for y in 0..h {
            for x in 0..w {
                if ink(x, y) {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x);
                    y1 = y1.max(y);
                }
            }
        }
        if x1 < 0 {
            return Replacement {
                unit: self.unit,
                width: 1,
                height: 1,
                advance: self.pen as i16,
                x_offset: 0,
                y_offset: Some(0),
                pixels: vec![0x0fff],
            };
        }
        if let Some([ox0, oy0, ox1, oy1]) = self.own {
            (x0, y0, x1, y1) = (x0.min(ox0), y0.min(oy0), x1.max(ox1), y1.max(oy1));
        }
        let (gw, gh) = (x1 - x0 + 1, y1 - y0 + 1);
        let mut pixels = Vec::with_capacity((gw * gh) as usize);
        for y in y0..=y1 {
            for x in x0..=x1 {
                pixels.push(px[(y * w + x) as usize]);
            }
        }
        let x_offset = x0 + self.left;
        Replacement {
            unit: self.unit,
            width: gw as u16,
            height: gh as u16,
            advance: (self.pen - x_offset) as i16,
            x_offset: x_offset as i16,
            y_offset: Some((-(y0 + self.top)) as i16),
            pixels,
        }
    }
}

/// Glyphs for `units` from a TTF or OTF at `size` pixels: white, coverage
/// as alpha, the font's baseline on the pen's, sheared by `slant` when it
/// is not 0. Returns the glyphs and the units left out with why (not in
/// the file, past 128 pixels).
pub fn rasterise(ttf: &[u8], size: f32, units: &[u16], slant: f32) -> Result<(Vec<Replacement>, Vec<(u16, String)>), String> {
    use ab_glyph::{Font as _, FontRef, PxScale, ScaleFont as _, point};
    if !(size.is_finite() && (4.0..=128.0).contains(&size)) {
        return Err("size must be 4 to 128 pixels".into());
    }
    let face = FontRef::try_from_slice(ttf).map_err(|e| format!("not a TTF or OTF: {e}"))?;
    let scale = PxScale::from(size);
    let scaled = face.as_scaled(scale);
    let mut out = Vec::new();
    let mut left = Vec::new();
    for &u in units {
        let Some(ch) = char::from_u32(u32::from(u)) else {
            left.push((u, "a surrogate is not a character".to_owned()));
            continue;
        };
        let id = face.glyph_id(ch);
        if id.0 == 0 && ch != ' ' {
            left.push((u, "not in the file".to_owned()));
            continue;
        }
        let pen = scaled.h_advance(id).round() as i32;
        let glyph = id.with_scale_and_position(scale, point(0.0, 0.0));
        let Some(outline) = face.outline_glyph(glyph) else {
            out.push(Replacement {
                unit: u,
                width: 1,
                height: 1,
                advance: pen as i16,
                x_offset: 0,
                y_offset: Some(0),
                pixels: vec![0x0fff],
            });
            continue;
        };
        let b = outline.px_bounds();
        let (w, h) = ((b.max.x - b.min.x) as i32, (b.max.y - b.min.y) as i32);
        if w < 1 || h < 1 || w > 128 || h > 128 {
            left.push((u, format!("{w} by {h} pixels")));
            continue;
        }
        let mut pixels = vec![0x0fffu16; (w * h) as usize];
        outline.draw(|x, y, c| {
            let i = y as usize * w as usize + x as usize;
            if let Some(p) = pixels.get_mut(i) {
                let a = quantize_alpha((c.clamp(0.0, 1.0) * 15.0).round() as u16);
                *p = a << 12 | 0xfff;
            }
        });
        let x_offset = b.min.x as i32;
        let y_offset = -(b.min.y as i32);
        let mut r = Replacement {
            unit: u,
            width: w as u16,
            height: h as u16,
            advance: (pen - x_offset) as i16,
            x_offset: x_offset as i16,
            y_offset: Some(y_offset as i16),
            pixels,
        };
        if slant != 0.0 {
            match edit::shear(r.width, r.height, &r.pixels, y_offset, slant) {
                Ok(s) => {
                    r.width = s.width;
                    r.advance -= s.x_shift;
                    r.x_offset += s.x_shift;
                    r.pixels = s.pixels;
                }
                Err(e) => {
                    left.push((u, e.to_string()));
                    continue;
                }
            }
        }
        out.push(r);
    }
    Ok((out, left))
}

/// A font open in the editor.
#[derive(Clone, Debug)]
pub struct OpenFont {
    pub name: String,
    pub origin: Origin,
    /// As read.
    source: Vec<u8>,
    /// As edited.
    pub bytes: Vec<u8>,
    undo: Vec<(String, Vec<u8>)>,
    redo: Vec<(String, Vec<u8>)>,
    /// The number of the drag the next edit is of, and that and the name of
    /// the step before it ([`Self::joined`]).
    run: Option<u64>,
    last: Option<(u64, String)>,
    /// Bumped by every edit, undo and redo.
    pub rev: u64,
    pub rows: Vec<GlyphRow>,
    /// Where it was last saved.
    pub saved: Option<PathBuf>,
    /// A save need not replace the source. Keep the API’s edited flag relative to the original.
    saved_bytes: Option<Vec<u8>>,
    /// The changes not yet written ([`count_changes`] of the bytes against
    /// the last save, or the source before one): the write chip's count.
    pub changes: usize,
    /// The same by kind, or none where they cannot be told apart.
    pub changed: Option<Changes>,
}

impl OpenFont {
    pub fn new(name: String, origin: Origin, bytes: Vec<u8>) -> Result<OpenFont, String> {
        let rows = rows(&font::Font::parse(&bytes).map_err(|e| e.to_string())?);
        Ok(OpenFont {
            name,
            origin,
            source: bytes.clone(),
            bytes,
            undo: Vec::new(),
            redo: Vec::new(),
            run: None,
            last: None,
            rev: 1,
            rows,
            saved: None,
            saved_bytes: None,
            changes: 0,
            changed: Some(Changes::default()),
        })
    }

    /// The edited font, parsed (it always parses: every edit is checked).
    pub fn font(&self) -> font::Font<'_> {
        font::Font::parse(&self.bytes).expect("an edited font parses")
    }

    /// The font as it was read, before any edit.
    pub fn was(&self) -> font::Font<'_> {
        font::Font::parse(&self.source).expect("it was parsed when it was read")
    }

    /// What `edit` does joins the step before it, when that has the same
    /// name and the same number: a drag of one value is one step.
    pub fn joined<T>(&mut self, run: Option<u64>, edit: impl FnOnce(&mut Self) -> T) -> T {
        self.run = run;
        let out = edit(self);
        self.run = None;
        out
    }

    pub fn edited(&self) -> bool {
        self.bytes != self.source
    }
    pub fn unsaved(&self) -> bool {
        self.bytes.as_slice() != self.saved_bytes.as_deref().unwrap_or(&self.source)
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    /// The label of each step [`Self::step`] takes that way, the next one
    /// first.
    pub fn steps(&self, undo: bool) -> impl Iterator<Item = &str> {
        let stack = if undo { &self.undo } else { &self.redo };
        stack.iter().rev().map(|(label, _)| label.as_str())
    }

    fn refresh(&mut self) {
        self.rev += 1;
        self.rows = rows(&self.font());
        self.recount();
    }

    fn recount(&mut self) {
        let was = self.saved_bytes.as_deref().unwrap_or(&self.source);
        self.changed = changes_between(&self.bytes, was);
        self.changes = count_changes(&self.bytes, was);
    }

    /// Take `bytes` as the font, one undo step named `label`, or more of the
    /// step before ([`Self::joined`]).
    fn commit(&mut self, label: &str, bytes: Vec<u8>) -> Result<(), String> {
        font::Font::parse(&bytes).map_err(|e| e.to_string())?;
        let was = std::mem::replace(&mut self.bytes, bytes);
        let run = self.run.map(|run| (run, label.to_owned()));
        if run.is_none() || run != self.last || self.undo.is_empty() {
            self.undo.push((label.to_owned(), was));
            if self.undo.len() > UNDO {
                self.undo.remove(0);
            }
        }
        self.last = run;
        self.redo.clear();
        self.refresh();
        Ok(())
    }

    /// Undo (or redo) one step; its label, or `None` with nothing to do.
    pub fn step(&mut self, redo: bool) -> Option<String> {
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        let (label, bytes) = from.pop()?;
        let was = std::mem::replace(&mut self.bytes, bytes);
        to.push((label.clone(), was));
        self.last = None;
        self.refresh();
        Some(label)
    }

    /// Give `unit` new pixels (ARGB4444, `width` by `height`), keeping its
    /// placement unless `metrics` names one.
    pub fn set_pixels(
        &mut self,
        unit: u16,
        width: u16,
        height: u16,
        pixels: Vec<u16>,
        metrics: Option<Metrics>,
    ) -> Result<(), String> {
        let f = self.font();
        let m = metrics.unwrap_or_else(|| match f.has_glyph(unit).then(|| f.glyph(unit).ok()).flatten() {
            Some(g) => Metrics { advance: g.record.advance, x_offset: g.record.x_offset, y_offset: g.record.y_offset },
            None => Metrics { advance: width as i16 + 1, x_offset: 0, y_offset: f.header.ascent },
        });
        let r = Replacement {
            unit,
            width,
            height,
            advance: m.advance,
            x_offset: m.x_offset,
            y_offset: Some(m.y_offset),
            pixels,
        };
        self.replace(&format!("{} pixels", label(unit)), vec![r])
    }

    /// Apply glyph replacements as one step.
    pub fn replace(&mut self, step: &str, reps: Vec<Replacement>) -> Result<(), String> {
        let bytes = patch::apply(&self.bytes, &reps).map_err(|e| e.to_string())?;
        self.commit(step, bytes)
    }

    /// The painted box `rgba` as `bx`'s unit ([`EditBox::replacement`]).
    pub fn set_painted(&mut self, bx: &EditBox, rgba: &[u8]) -> Result<(), String> {
        let r = bx.replacement(rgba);
        self.replace(&format!("{} painted", label(bx.unit)), vec![r])
    }

    /// `unit`'s metrics, each one given replacing its present value.
    pub fn set_metrics(
        &mut self,
        unit: u16,
        advance: Option<i16>,
        x_offset: Option<i16>,
        y_offset: Option<i16>,
    ) -> Result<(), String> {
        if advance.is_none() && x_offset.is_none() && y_offset.is_none() {
            return Ok(());
        }
        let f = self.font();
        let r = f.record(f.glyph_index(unit)).map_err(|e| e.to_string())?;
        let m = Metrics {
            advance: advance.unwrap_or(r.advance),
            x_offset: x_offset.unwrap_or(r.x_offset),
            y_offset: y_offset.unwrap_or(r.y_offset),
        };
        let bytes = edit::set_metrics(&self.bytes, unit, m).map_err(|e| e.to_string())?;
        self.commit(&format!("{} metrics", label(unit)), bytes)
    }

    /// The whole kerning table.
    pub fn set_kerning(&mut self, pairs: &[KernPair]) -> Result<(), String> {
        let bytes = edit::set_kerning(&self.bytes, pairs).map_err(|e| e.to_string())?;
        self.commit("kerning", bytes)
    }

    /// Shear `units` by `slant`; how many were sheared.
    pub fn italic(&mut self, units: &[u16], slant: f32) -> Result<usize, String> {
        let (bytes, n) = edit::italic(&self.bytes, units, slant).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("none of those units has pixels to slant".into());
        }
        self.commit(&format!("italic of {n}"), bytes)?;
        Ok(n)
    }

    /// Import `units` from `ttf` at `size`; the units imported and those
    /// left out with why.
    pub fn import(&mut self, ttf: &[u8], size: f32, units: &[u16], slant: f32) -> Result<(Vec<u16>, Vec<(u16, String)>), String> {
        let (reps, left) = rasterise(ttf, size, units, slant)?;
        if reps.is_empty() {
            return Err(format!("no glyph imported: {} units left out", left.len()));
        }
        let done: Vec<u16> = reps.iter().map(|r| r.unit).collect();
        self.replace(&format!("import of {}", done.len()), reps)?;
        Ok((done, left))
    }

    /// `text` as the game lays it out in this font ([`line_in`]).
    pub fn sample(&self, text: &str) -> Result<Picture, String> {
        line_in(&self.font(), text)
    }

    /// Unit `unit`'s bitmap as RGBA8 (`None` for a glyph without pixels).
    pub fn glyph_rgba(&self, unit: u16) -> Option<(u32, u32, Vec<u8>)> {
        let g = self.font().glyph(unit).ok()?;
        if g.pixels.is_empty() {
            return None;
        }
        let rgba = g.pixels.iter().flat_map(|p| rgba8(*p)).collect();
        Some((u32::from(g.record.width), u32::from(g.record.height), rgba))
    }

    /// How large a cell of the glyph sheet is: a line of the font tall and
    /// as wide as its widest glyph, with a pixel round it. One far wider
    /// than the rest is cut off at twice a line.
    pub fn cell(&self) -> [u32; 2] {
        let h = self.font().header;
        let line = (i32::from(h.ascent) + i32::from(h.descent)).clamp(8, 128) as u32;
        let wide = self.rows.iter().map(|r| u32::from(r.width)).max().unwrap_or(line);
        [wide.clamp(line / 2, line * 2) + 2, line + 2]
    }

    /// Part of the glyph sheet: `units` in cells of `cell` pixels, `cols` a
    /// row, each in the middle of its cell and on the line its row of cells
    /// shares, cut off at the cell.
    pub fn cells(&self, units: &[u16], cell: [u32; 2], cols: u32) -> Picture {
        let cols = cols.max(1);
        let [cw, ch] = cell.map(|side| side.max(1) as i32);
        let rows = (units.len() as u32).div_ceil(cols).max(1);
        let (w, h) = (cols * cw as u32, rows * ch as u32);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        let f = self.font();
        let line = 1 + i32::from(f.header.ascent);
        for (i, u) in units.iter().enumerate() {
            let Ok(g) = f.glyph(*u) else { continue };
            let gw = i32::from(g.record.width);
            let corner = [(i as u32 % cols) as i32 * cw, (i as u32 / cols) as i32 * ch];
            let (left, top) = ((cw - gw).div_euclid(2), line - i32::from(g.record.y_offset));
            for (n, p) in g.pixels.iter().enumerate() {
                let (x, y) = (left + n as i32 % gw, top + n as i32 / gw);
                if (0..cw).contains(&x) && (0..ch).contains(&y) {
                    let at = (((corner[1] + y) * w as i32 + corner[0] + x) * 4) as usize;
                    rgba[at..at + 4].copy_from_slice(&rgba8(*p));
                }
            }
        }
        Picture { width: w, height: h, rgba }
    }

    /// `units` in square cells of `cell` pixels, `cols` a row, each glyph's
    /// bitmap at its cell's top left, clipped to the cell.
    pub fn sheet(&self, units: &[u16], cell: u32, cols: u32) -> Picture {
        let cols = cols.max(1);
        let rows = (units.len() as u32).div_ceil(cols).max(1);
        let (w, h) = (cols * cell, rows * cell);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for (i, u) in units.iter().enumerate() {
            let Some((gw, gh, px)) = self.glyph_rgba(*u) else { continue };
            let (cx, cy) = ((i as u32 % cols) * cell, (i as u32 / cols) * cell);
            // Centred across, from the top.
            let ox = cx + cell.saturating_sub(gw) / 2;
            for y in 0..gh.min(cell) {
                for x in 0..gw.min(cell) {
                    let s = ((y * gw + x) * 4) as usize;
                    let d = (((cy + y) * w + ox + x) * 4) as usize;
                    if ox + x < cx + cell {
                        rgba[d..d + 4].copy_from_slice(&px[s..s + 4]);
                    }
                }
            }
        }
        Picture { width: w, height: h, rgba }
    }

    /// The font as it is was written to `out`.
    pub(super) fn wrote(&mut self, out: &Path) {
        self.saved = Some(out.to_path_buf());
        self.saved_bytes = Some(self.bytes.clone());
        self.changes = 0;
        self.changed = Some(Changes::default());
    }

    /// Write the edited font to `out`. Refused over a disc image, inside a
    /// Git checkout, and at a path that is a folder.
    #[cfg(feature = "native")]
    pub fn save(&mut self, out: &Path) -> Result<(), String> {
        if let Origin::Disc(disc) = &self.origin
            && same_file(disc, out)
        {
            return Err("that is the disc image: save the font beside it".into());
        }
        if out.is_dir() {
            return Err(format!("{} is a folder", out.display()));
        }
        let dir = out.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
        if let Some(repo) = crate::app::ui_screens::git_checkout(dir) {
            return Err(format!("{} is inside the Git checkout {}: save it outside", out.display(), repo.display()));
        }
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        std::fs::write(out, &self.bytes).map_err(|e| format!("{}: {e}", out.display()))?;
        self.wrote(out);
        Ok(())
    }
}

#[cfg(feature = "native")]
fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// A unit as the editor names it: `U+0041 'A'`.
pub fn label(unit: u16) -> String {
    match char::from_u32(u32::from(unit)).filter(|c| !c.is_control()) {
        Some(c) => format!("U+{unit:04X} '{c}'"),
        None => format!("U+{unit:04X}"),
    }
}

/// A painting in progress on the selected glyph.
#[derive(Clone)]
pub struct Painting {
    pub rev: u64,
    pub bx: EditBox,
    pub canvas: Canvas,
    pub stroke: Option<Stroke>,
}

/// The Font editor: the fonts of the origin, the open one, and what of it
/// is worked on. What the page alone shows is the page's (`ui::screens::fonts`).
pub struct FontEdit {
    pub origin: Option<Origin>,
    /// Set by an explicit choice (the API's `disc` or `path`): the open
    /// source no longer moves the origin.
    pub pinned: bool,
    pub list: Result<Vec<Listed>, String>,
    pub open: Option<OpenFont>,
    pub unit: Option<u16>,
    /// Open the painting desk on this unit, sample line and magnification.
    pub(crate) show_glyph: Option<(u16, Option<String>, usize)>,
    pub brush: Brush,
    pub painting: Option<Painting>,
    /// Where Save writes it.
    pub save_path: String,
    /// What the last command did, or why it did not.
    pub status: Option<Result<String, String>>,
    /// What is read of them, which on a computer is read as it is asked for.
    #[cfg(not(feature = "native"))]
    pub(super) here: super::fonts::Here,
}

/// What the list says with no source.
pub(super) const NO_SOURCE: &str = "open a disc image, a maps folder or a font file";

impl Default for FontEdit {
    fn default() -> Self {
        FontEdit {
            origin: None,
            pinned: false,
            list: Err(NO_SOURCE.into()),
            open: None,
            unit: None,
            show_glyph: None,
            brush: Brush { size: 1.0, hardness: 1.0, ..Brush::default() },
            painting: None,
            save_path: String::new(),
            status: None,
            #[cfg(not(feature = "native"))]
            here: Default::default(),
        }
    }
}

#[cfg(feature = "native")]
impl FontEdit {
    /// Read the fonts of `origin` (none: no list).
    pub fn set_origin(&mut self, origin: Option<Origin>) {
        self.list = match &origin {
            Some(o) => list(o),
            None => Err(NO_SOURCE.into()),
        };
        self.origin = origin;
    }

    /// The bytes of font `name` of the origin.
    pub fn bytes(&self, name: &str) -> Result<Vec<u8>, String> {
        read(self.origin.as_ref().ok_or("no fonts are open")?, name)
    }

    /// Whether [`Self::bytes`] has them, which it always does here.
    pub fn has(&self, _name: &str) -> bool {
        true
    }

    /// Font `name` is the next to be read, where that takes a while.
    pub fn want(&mut self, _name: &str) {}
}

impl FontEdit {
    /// Open font `name` of the origin, unless it is the one open. Edits of
    /// another open font are dropped only with `discard`.
    pub fn open_font(&mut self, name: &str, discard: bool) -> Result<(), String> {
        let origin = self.origin.clone().ok_or("no fonts are open")?;
        if self.open.as_ref().is_some_and(|o| o.name.eq_ignore_ascii_case(name) && o.origin == origin) {
            return Ok(());
        }
        if !discard && self.open.as_ref().is_some_and(OpenFont::unsaved) {
            let open = &self.open.as_ref().expect("checked").name;
            return Err(format!("{open} has unsaved edits: save it, or pass discard"));
        }
        let listed = match &self.list {
            Ok(l) => l.iter().find(|f| f.name.eq_ignore_ascii_case(name)).map(|f| f.name.clone()),
            Err(e) => return Err(e.clone()),
        };
        let name = listed.ok_or_else(|| format!("no font {name:?} here (font.list names them)"))?;
        let bytes = self.bytes(&name)?;
        self.open = Some(OpenFont::new(name, origin, bytes)?);
        self.save_path.clear();
        self.unit = None;
        self.show_glyph = None;
        self.painting = None;
        Ok(())
    }

    /// Start painting the selected unit, or keep the painting going.
    pub fn painting(&mut self) -> Option<&mut Painting> {
        let open = self.open.as_ref()?;
        let unit = self.unit?;
        let fresh = self.painting.as_ref().is_none_or(|p| p.rev != open.rev || p.bx.unit != unit);
        if fresh {
            let bx = EditBox::of(&open.font(), unit).ok()?;
            let canvas = Canvas::from_rgba(bx.width, bx.height, &bx.rgba).ok()?;
            self.painting = Some(Painting { rev: open.rev, bx, canvas, stroke: None });
        }
        self.painting.as_mut()
    }

    /// Close the stroke in progress and write it to the glyph.
    pub fn end_stroke(&mut self) -> Result<(), String> {
        let Some(p) = self.painting.take() else { return Ok(()) };
        if p.stroke.is_none() {
            self.painting = Some(p);
            return Ok(());
        }
        let open = self.open.as_mut().ok_or("no font is open")?;
        open.set_painted(&p.bx, &p.canvas.to_rgba())
    }
}

#[cfg(feature = "native")]
#[cfg_attr(test, heard_macro::heard)]
impl crate::App {
    /// The fonts folder of the open source: a disc image's, a maps
    /// folder's `fonts`, a loose map's neighbouring `fonts`.
    pub fn font_origin(&self) -> Option<Origin> {
        use editor_core::MapSource;
        let s = self.source()?;
        let path = s.path().to_path_buf();
        Some(match s {
            MapSource::Disc(_) => Origin::Disc(path),
            MapSource::Folder(_) => Origin::Folder(path.join("fonts")),
            MapSource::Loose(_) => Origin::Folder(path.parent()?.join("fonts")),
        })
    }

    /// Follow the open source, unless the origin was chosen.
    pub fn sync_fonts(&mut self) {
        if self.font_edit.pinned {
            return;
        }
        let want = self.font_origin();
        if want != self.font_edit.origin {
            self.font_edit.set_origin(want);
        }
    }

    /// Save the open font to its output file: the editor's output field,
    /// else where it was last saved. The list's Save all runs this; with
    /// neither, the refusal says where to name one ([`NO_OUTPUT`]).
    pub fn save_font_draft(&mut self) -> Result<(), String> {
        let fe = &mut self.font_edit;
        let font = fe.open.as_mut().ok_or("no font is open")?;
        let out = match fe.save_path.trim() {
            "" => font.saved.clone().ok_or(NO_OUTPUT)?,
            path => PathBuf::from(path),
        };
        font.save(&out)
    }

    /// Why Save on the Fonts page is off, if it is: the toolbar's Save, File
    /// > Save and Cmd+S all ask this (`Action::SaveFont`). **Save font as…**
    /// stays on: it names the output.
    pub fn font_save_off(&self) -> Option<&'static str> {
        let fe = &self.font_edit;
        let Some(open) = fe.open.as_ref() else {
            return Some("No font is open");
        };
        (fe.save_path.trim().is_empty() && open.saved.is_none()).then_some(NO_OUTPUT_HERE)
    }

    /// The Font editor's **Save font as…**: `out` becomes the output file and
    /// the open font is written there, as [`Self::save_font_draft`] writes
    /// it. A refused save leaves the output field as it was.
    pub fn save_font_draft_as(&mut self, out: &Path) -> Result<(), String> {
        let fe = &mut self.font_edit;
        let font = fe.open.as_mut().ok_or("no font is open")?;
        font.save(out)?;
        fe.save_path = out.display().to_string();
        Ok(())
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl crate::App {
    /// The open font's row in the one unsaved-edits list (`Font · name`),
    /// while its bytes differ from its last save (or its source).
    pub fn font_draft(&self) -> Option<String> {
        self.font_edit.open.as_ref().filter(|f| f.unsaved()).map(|f| format!("Font · {}", f.name))
    }

    /// Whether opening font `name` would drop the open font's unsaved
    /// edits: [`crate::app::Action::OpenFont`] then waits on the list.
    pub fn font_switch_drops(&self, name: &str) -> bool {
        let fe = &self.font_edit;
        fe.open.as_ref().is_some_and(|o| {
            o.unsaved() && (!o.name.eq_ignore_ascii_case(name) || fe.origin.as_ref() != Some(&o.origin))
        })
    }

    /// [`crate::app::Action::SaveFont`]: the toolbar's Save, File > Save and
    /// Cmd+S on the Fonts page. A failure shows over the page.
    pub(super) fn font_save(&mut self) {
        self.font_edit.status = self.save_font_draft().err().map(Err);
    }

    /// One Undo step of the open font, or one Redo (`redo`): Undo and Redo
    /// while Fonts is in front (`EditOwner::Font`). The page's line of the
    /// status bar says what it did.
    pub fn font_step(&mut self, redo: bool) {
        let Some(o) = self.font_edit.open.as_mut() else { return };
        let (did, verb) = if redo { ("redid", "redo") } else { ("undid", "undo") };
        let r = o.step(redo).map(|l| format!("{did} {l}")).ok_or_else(|| format!("nothing to {verb}"));
        self.font_edit.status = Some(r);
    }

    /// [`crate::app::Action::OpenFont`], run once the list is answered (or
    /// nothing was unsaved): the open font's edits go with it.
    #[cfg(feature = "native")]
    pub(super) fn font_open(&mut self, name: &str) {
        let r = self.font_edit.open_font(name, true).map(|()| format!("{name} open"));
        if let Err(e) = &r {
            self.error(format!("Fonts: {e}"));
        }
        self.font_edit.status = Some(r);
    }
}

#[cfg(all(test, feature = "native"))]
#[path = "font_edit_tests.rs"]
pub(crate) mod tests;
