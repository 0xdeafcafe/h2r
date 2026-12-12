//! Retail Halo 3 font packages. The directory and glyph records are
//! little-endian, even on the Xbox 360. The pixel stream uses the Halo 2
//! coverage codec. See docs/games/h3/map-format.md, "Font package".

use std::io::{Read, Seek};

use crate::{Error, Result, disc};
pub use ::font::{Glyph, GlyphRecord};

/// Default package on the retail disc.
pub const PATH: &str = "maps/fonts/font_package.bin";
const PAGE: usize = 0x8000;
const HEADER: usize = 0x118;
const FACE: usize = 0x15c;
// chdt.txt's text font enum names the logical slots in this order.
// In particular the first two enum values are slots 6 and 5.
const CHDT_SLOTS: [usize; 11] = [6, 5, 0, 1, 2, 3, 4, 7, 8, 9, 10];

fn invalid(reason: impl std::fmt::Display) -> Error {
    Error::Invalid(format!("font package: {reason}"))
}

// The caller has bounded the containing header, directory or record.
fn short(block: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(block[at..at + 2].try_into().unwrap())
}

fn word(block: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(block[at..at + 4].try_into().unwrap())
}

#[derive(Debug)]
struct Directory {
    name: String,
    offset: usize,
    pages: std::ops::Range<usize>,
}

/// A package with validated, sorted (physical face, UTF-16 unit) keys.
/// The original compressed records stay in memory until a glyph is requested.
#[derive(Debug)]
pub struct Package {
    bytes: Vec<u8>,
    faces: Vec<Directory>,
    glyphs: Vec<(u32, u32)>,
}

/// A HUD font resolved through the package's logical slot table.
#[derive(Debug, Clone, Copy)]
pub struct Face<'a> {
    /// Physical font name in this package.
    pub name: &'a str,
    /// Pixels above the baseline.
    pub ascent: i16,
    /// Pixels below the baseline.
    pub descent: i16,
    /// Extra spacing between lines.
    pub leading: i16,
    id: u16,
    offset: usize,
    package: &'a Package,
}

impl Package {
    /// Read the default package directly from a disc image.
    pub fn read(image: impl Read + Seek) -> Result<Self> {
        Self::parse(disc::read_file(image, PATH)?)
    }

    /// Open a complete package. The first page contains the face directory,
    /// logical slot map and inclusive key ranges of the remaining pages.
    pub fn parse(bytes: Vec<u8>) -> Result<Self> {
        let header = bytes
            .get(..PAGE)
            .ok_or_else(|| invalid("short first page"))?;
        if word(header, 0) != 0xc000_0003 {
            return Err(Error::Unsupported(format!(
                "font package version {:#x}",
                word(header, 0)
            )));
        }
        let count = word(header, 4) as usize;
        let table = word(header, 0x110) as usize;
        let pages = word(header, 0x114) as usize;
        if !(1..=16).contains(&count)
            || !(HEADER..=PAGE).contains(&table)
            || word(header, 0x108) as usize != HEADER
            || word(header, 0x10c) as usize != table - HEADER
            || pages == 0
            || pages > (PAGE - table) / 8
            || bytes.len() != (pages + 1) * PAGE
        {
            return Err(invalid("invalid directory or page count"));
        }

        let mut faces = Vec::with_capacity(count);
        let mut next = HEADER;
        for i in 0..count {
            let row = 8 + 12 * i;
            let at = word(header, row) as usize;
            let size = word(header, row + 4) as usize;
            let first = short(header, row + 8) as usize;
            let end = first + short(header, row + 10) as usize;
            if at != next || size < FACE || size > table - next || first >= end || end > pages {
                return Err(invalid(format!("face {i} directory")));
            }
            next += size;
            let face = &header[at..next];
            let pairs = word(face, 0x30) as usize;
            if word(face, 0) != 0xf000_0005
                || word(face, 0x2c) as usize != FACE
                || pairs > 255
                || FACE + pairs * 2 != size
                || word(face, 0x134) as usize != size
                || !face[0x34..0x134].is_sorted()
                || face[0x133] as usize > pairs
            {
                return Err(invalid(format!("face {i} header or kerning table")));
            }
            let name = face[4..36].split(|&c| c == 0).next().unwrap();
            let name = std::str::from_utf8(name).map_err(|_| invalid(format!("face {i} name")))?;
            faces.push(Directory {
                name: name.to_owned(),
                offset: at,
                pages: first..end,
            });
        }
        if next != table {
            return Err(invalid("face directory length"));
        }

        let mut glyphs = Vec::new();
        for i in 0..pages {
            let base = (i + 1) * PAGE;
            let page = &bytes[base..base + PAGE];
            let n = short(page, 2) as usize;
            let mut at = short(page, 4) as usize;
            let end = at + short(page, 6) as usize;
            if short(page, 0) != 8
                || n == 0
                || at != 8 + 8 * n
                || end > PAGE
                || word(page, 8) != word(header, table + 8 * i)
                || word(page, 8 * n) != word(header, table + 8 * i + 4)
            {
                return Err(invalid(format!("page {i} directory")));
            }
            for row in page[8..at].chunks_exact(8) {
                let key = word(row, 0);
                let face = (key >> 16) as usize;
                if !faces.get(face).is_some_and(|f| f.pages.contains(&i))
                    || glyphs.last().is_some_and(|&(prev, _)| prev >= key)
                    || word(row, 4) as usize != at
                    || at + 12 > end
                {
                    return Err(invalid(format!("page {i} glyph {key:#x}")));
                }
                glyphs.push((key, (base + at) as u32));
                at = (at + 12 + short(page, at + 2) as usize).next_multiple_of(8);
            }
            if at != end {
                return Err(invalid(format!("page {i} glyph data length")));
            }
        }
        Ok(Self {
            bytes,
            faces,
            glyphs,
        })
    }

    /// Resolve a text widget's raw `chdt` font enum. Distinct logical slots
    /// can select the same physical face in one language package.
    pub fn face(&self, chdt_id: u16) -> Result<Face<'_>> {
        let slot = *CHDT_SLOTS
            .get(usize::from(chdt_id))
            .ok_or_else(|| invalid(format!("unknown chdt font {chdt_id}")))?;
        let id = word(&self.bytes, 0xc8 + slot * 4);
        let dir = self
            .faces
            .get(id as usize)
            .ok_or_else(|| invalid(format!("missing face for slot {slot}")))?;
        let at = dir.offset;
        Ok(Face {
            name: &dir.name,
            ascent: short(&self.bytes, at + 0x24) as i16,
            descent: short(&self.bytes, at + 0x26) as i16,
            leading: short(&self.bytes, at + 0x28) as i16,
            id: id as u16,
            offset: at,
            package: self,
        })
    }
}

impl Face<'_> {
    /// Decode exactly one glyph into row-major ARGB4444 pixels. The pen
    /// step is x_offset + advance plus any following pair adjustment.
    pub fn glyph(&self, unit: u16) -> Result<Glyph> {
        let key = (u32::from(self.id) << 16) | u32::from(unit);
        let index = self
            .package
            .glyphs
            .binary_search_by_key(&key, |&(k, _)| k)
            .map_err(|_| invalid(format!("{}: no glyph U+{unit:04X}", self.name)))?;
        let offset = self.package.glyphs[index].1;
        let b = &self.package.bytes[offset as usize..];
        let record = GlyphRecord {
            advance: short(b, 0) as i16,
            data_len: short(b, 2),
            width: short(b, 4),
            height: short(b, 6),
            x_offset: short(b, 8) as i16,
            y_offset: short(b, 10) as i16,
            data_offset: offset + 12,
        };
        let len = usize::from(record.width) * usize::from(record.height);
        let pixels = ::font::decode_pixels(&b[12..12 + usize::from(record.data_len)], len)
            .map_err(|why| invalid(format!("{} U+{unit:04X}: {why}", self.name)))?;
        Ok(Glyph { record, pixels })
    }

    /// Signed horizontal adjustment between two Latin-1 units, in pixels.
    pub fn kerning(&self, left: u16, right: u16) -> i16 {
        let (Ok(a), Ok(b)) = (u8::try_from(left), u8::try_from(right)) else {
            return 0;
        };
        let face = &self.package.bytes[self.offset..];
        let start = usize::from(face[0x34 + usize::from(a)]);
        let end = if a == 255 {
            word(face, 0x30) as usize
        } else {
            usize::from(face[0x35 + usize::from(a)])
        };
        face[FACE + 2 * start..FACE + 2 * end]
            .chunks_exact(2)
            .find(|pair| pair[0] == b)
            .map_or(0, |pair| i16::from(pair[1] as i8))
    }
}

#[cfg(test)]
#[path = "font_tests.rs"]
mod tests;
