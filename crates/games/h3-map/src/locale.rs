//! Localised strings: the globals' twelve language tables over the locale
//! section, and the string lists (`unic`) that pick a run of rows from each
//! (docs/games/h3/map-format.md, "Locale"; the bytes behind it are in
//! docs/games/h3/notes/2026-12-14-locale-layout.md).
//!
//! ```text
//! matg +0x1bc  12 x 0x44: +8 count, +0xc data size, +0x10 index, +0x14 data
//!                         (locale-section addresses, LANGUAGES order)
//! index        count x 8: string id, offset into the data (both u32)
//! data         NUL-terminated UTF-8
//! unic +0x20   12 x (first row, row count), u16 each, into that language
//! ```

use std::io::{Read, Seek};

use crate::map::{FourCc, H3Map, TagId};
use crate::{Error, Result};

pub use crate::level_info::LANGUAGES;

/// The first language table in the globals (`matg`).
pub const MATG_TABLES: usize = 0x1bc;
/// One language table's bytes.
pub const TABLE_LEN: usize = 0x44;
/// The first `(first row, row count)` pair in a `unic`.
pub const UNIC_RANGES: usize = 0x20;
/// A `unic`'s bytes.
pub const UNIC_LEN: usize = UNIC_RANGES + 4 * LANGUAGES.len();

/// One language's table, as the globals record it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LanguageTable {
    /// Rows in the index.
    pub count: u32,
    /// Bytes of string data.
    pub data_size: u32,
    /// Locale-section address of the index.
    pub index: u32,
    /// Locale-section address of the string data.
    pub data: u32,
}

/// One row of a language's index: the string id and its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The string id the row is found by.
    pub id: u32,
    /// The text, UTF-8 (lossy).
    pub text: String,
}

fn be32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(b[at..at + 4].try_into().expect("4 bytes"))
}

/// The twelve language tables of a `matg` root, in [`LANGUAGES`] order.
pub fn tables(matg: &[u8]) -> Result<[LanguageTable; 12]> {
    let end = MATG_TABLES + TABLE_LEN * LANGUAGES.len();
    if matg.len() < end {
        return Err(Error::Invalid(format!("globals are {:#x} bytes, the language tables end at {end:#x}", matg.len())));
    }
    let mut out = [LanguageTable::default(); 12];
    for (i, t) in out.iter_mut().enumerate() {
        let at = MATG_TABLES + TABLE_LEN * i;
        *t = LanguageTable { count: be32(matg, at + 8), data_size: be32(matg, at + 0xc), index: be32(matg, at + 0x10), data: be32(matg, at + 0x14) };
    }
    Ok(out)
}

/// The rows of one language: `index` (8 bytes a row) over `data`.
pub fn rows(index: &[u8], data: &[u8]) -> Result<Vec<Row>> {
    if !index.len().is_multiple_of(8) {
        return Err(Error::Invalid(format!("a language index of {:#x} bytes is not whole rows", index.len())));
    }
    index
        .chunks_exact(8)
        .map(|r| {
            let (id, at) = (be32(r, 0), be32(r, 4) as usize);
            let rest = data
                .get(at..)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| Error::Invalid(format!("string {id:#x} at {at:#x} is past the {:#x} bytes of text", data.len())))?;
            let end = rest.iter().position(|&c| c == 0).unwrap_or(rest.len());
            Ok(Row { id, text: String::from_utf8_lossy(&rest[..end]).into_owned() })
        })
        .collect()
}

/// A `unic`'s `(first row, row count)` in each of [`LANGUAGES`].
pub fn ranges(unic: &[u8]) -> Result<[(u16, u16); 12]> {
    if unic.len() < UNIC_LEN {
        return Err(Error::Invalid(format!("a string list of {:#x} bytes is shorter than {UNIC_LEN:#x}", unic.len())));
    }
    let mut out = [(0, 0); 12];
    for (i, r) in out.iter_mut().enumerate() {
        let at = UNIC_RANGES + 4 * i;
        *r = (u16::from_be_bytes([unic[at], unic[at + 1]]), u16::from_be_bytes([unic[at + 2], unic[at + 3]]));
    }
    Ok(out)
}

/// The rows a range selects of a language's rows. An empty range selects
/// nothing wherever it starts (retail leaves a language with no rows of a
/// list at `(3, 0)` or at another list's start).
pub fn select(rows: &[Row], (first, count): (u16, u16)) -> Result<&[Row]> {
    if count == 0 {
        return Ok(&[]);
    }
    let (first, count) = (first as usize, count as usize);
    rows.get(first..first + count)
        .ok_or_else(|| Error::Invalid(format!("rows {first}..{} are past the language's {} rows", first + count, rows.len())))
}

/// A map's strings: every language's rows, in [`LANGUAGES`] order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Locale {
    /// One entry a language; empty where the map has no rows for it.
    pub languages: Vec<Vec<Row>>,
}

impl Locale {
    /// Reads the globals' tables and each language's rows from the locale
    /// section.
    pub fn read<R: Read + Seek>(map: &mut H3Map<R>) -> Result<Self> {
        let matg = map.singleton(FourCc::new("matg").expect("four bytes"))?;
        let bytes = map.read_tag(matg)?;
        let mut languages = Vec::with_capacity(LANGUAGES.len());
        for t in tables(&bytes)? {
            let index = map.read_locale(t.index, t.count as usize * 8)?;
            let data = map.read_locale(t.data, t.data_size as usize)?;
            languages.push(rows(&index, &data)?);
        }
        Ok(Self { languages })
    }

    /// The `(string id name, text)` rows the `unic` `list` selects in
    /// language `language` (an index of [`LANGUAGES`]). A row whose id has no
    /// name is an error.
    pub fn list<R: Read + Seek>(&self, map: &mut H3Map<R>, list: TagId, language: usize) -> Result<Vec<(String, String)>> {
        let range = ranges(&map.read_tag(list)?)?[language];
        let rows = self.languages.get(language).map(Vec::as_slice).unwrap_or_default();
        select(rows, range)?
            .iter()
            .map(|r| {
                let name = map.string_id(r.id).ok_or_else(|| Error::Invalid(format!("string id {:#x} has no name", r.id)))?;
                Ok((name.to_owned(), r.text.clone()))
            })
            .collect()
    }
}
