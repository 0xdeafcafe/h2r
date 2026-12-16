//! Shared map locale tables and the English ranges in localized string lists.
//!
//! Halo 2 keeps localized text in one place per map: nine locale tables in
//! the `matg` globals, each a global index of `(string ID, blob offset)`
//! rows over a NUL-terminated UTF-8-like blob ([`map::build`] places the
//! index and blob as raw resources). A `unic` tag just selects a row range
//! in its language's index, so a converted Halo 1 string list becomes a
//! `unic` whose English range is the run of rows minted for it, and the
//! string IDs it needs are interned into the set so other tags can name
//! them ([`tags::localization`] resolves the text).

use map::build::{Block, TagPayload, TagSet};
use map::converted::Converted;
use map::{FourCC, Map};
use std::io::{Read, Seek};
use tags::StringId;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("map builder: {0}")]
    Build(#[from] map::Error),
    #[error(transparent)]
    Definition(#[from] tags::defs::DefError),
    #[error("invalid {0}")]
    Invalid(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// The `unic` tag's size: 16 observed-zero build bytes, then nine
/// `(start, count)` language ranges.
pub const UNIC_SIZE: usize = 0x34;
/// The `matg` locale descriptors: nine, from `+0x188`, `0x1c` each.
const MATG_DESCRIPTORS: usize = 0x188;
const SECTOR: usize = 0x200;

/// A map's English locale table under construction: the global row index
/// and blob every converted string list feeds into.
#[derive(Debug, Default)]
pub struct Locales {
    rows: Vec<(u32, u32)>,
    blob: Vec<u8>,
}

impl Locales {
    /// An empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// A table that extends an existing English table (the base map's
    /// `(string ID, blob offset)` index and its blob), so a converted
    /// level keeps every base string and its rows: new rows go after them.
    pub fn extending(index: &[u8], blob: Vec<u8>) -> Result<Self> {
        if !index.len().is_multiple_of(8) {
            return Err(Error::Invalid("locale index is not whole rows".into()));
        }
        let rows: Vec<(u32, u32)> = index
            .as_chunks::<8>()
            .0
            .iter()
            .map(|r| {
                (
                    u32::from_le_bytes(r[0..4].try_into().expect("4")),
                    u32::from_le_bytes(r[4..8].try_into().expect("4")),
                )
            })
            .collect();
        if rows.iter().any(|r| r.1 as usize >= blob.len()) {
            return Err(Error::Invalid("locale row past its blob".into()));
        }
        Ok(Self { rows, blob })
    }

    /// Reads the existing English rows and blob so that all of the base's
    /// `unic` ranges, including those with repeated keys, keep their rows.
    pub fn from_map<R: Read + Seek>(map: &mut Map<R>) -> Result<Self> {
        let globals = map
            .globals()
            .ok_or_else(|| Error::Invalid("no globals".into()))?;
        let location = globals
            .location
            .ok_or_else(|| Error::Invalid("no globals data".into()))?;
        if (location.size as usize) < MATG_DESCRIPTORS + 0x1c {
            return Err(Error::Invalid(
                "globals shorter than their English locale".into(),
            ));
        }
        let desc = map.read_file_range(location.file_offset()? + MATG_DESCRIPTORS as u64, 0x1c)?;
        let field = |at: usize| u32::from_le_bytes(desc[at..at + 4].try_into().expect("word"));
        let index_size = u64::from(field(8)) * 8;
        let blob_size = u64::from(field(0xc));
        let index = if index_size > 0 {
            map.read_file_range(u64::from(field(0x10)), index_size)?
        } else {
            Vec::new()
        };
        let blob = if blob_size > 0 {
            map.read_file_range(u64::from(field(0x14)), blob_size)?
        } else {
            Vec::new()
        };
        Self::extending(&index, blob)
    }

    /// Places the rebuilt English resources in the pinned file prefix. The
    /// globals are still pinned while the scenario is written. Scratch and
    /// prune builds relocate the resulting map's globals and resources.
    pub fn install_pinned(&self, set: &mut TagSet) -> Result<()> {
        let globals = set.globals;
        let Some(TagPayload::Pinned { bytes, .. }) = set.tag(globals).map(|tag| &tag.payload)
        else {
            return Err(Error::Invalid("expected pinned globals".into()));
        };
        if bytes.len() < MATG_DESCRIPTORS + 0x1c {
            return Err(Error::Invalid(
                "globals shorter than their English locale".into(),
            ));
        }
        let pin = set
            .pinned
            .as_mut()
            .ok_or_else(|| Error::Invalid("expected pinned map".into()))?;
        // The prefix starts immediately after the sector-aligned header.
        let header_len = pin.header.len();
        let index_at = append_locale(&mut pin.file, header_len, &self.index())?;
        let blob_at = append_locale(&mut pin.file, header_len, self.blob())?;
        let Some(TagPayload::Pinned { bytes, .. }) =
            set.tag_mut(globals).map(|tag| &mut tag.payload)
        else {
            unreachable!("checked globals before appending the resources");
        };
        let descriptor = &mut bytes[MATG_DESCRIPTORS..MATG_DESCRIPTORS + 0x1c];
        descriptor[..8].fill(0);
        descriptor[0x18] = 0;
        for (at, word) in [
            (8, self.rows.len() as u32),
            (0xc, self.blob.len() as u32),
            (0x10, index_at),
            (0x14, blob_at),
        ] {
            descriptor[at..at + 4].copy_from_slice(&word.to_le_bytes());
        }
        Ok(())
    }

    /// Mints one row: `name` interned into `set` as the string ID, `text`
    /// appended NUL-terminated to the blob. Returns the packed ID.
    pub fn add(&mut self, set: &mut TagSet, name: &str, text: &str) -> Result<StringId> {
        if text.chars().any(|c| c as u32 > 0xffff) {
            // The engine's blob converter narrows four-byte sequences to
            // their low 16 bits, so such text would not read back.
            return Err(Error::Unsupported(
                "text has a character outside the Basic Multilingual Plane".into(),
            ));
        }
        let key = set.intern(name)?;
        self.rows.push((key, self.blob.len() as u32));
        self.blob.extend_from_slice(text.as_bytes());
        self.blob.push(0);
        Ok(StringId(key))
    }

    /// Adds `(name, text)` rows in their order. Returns the `unic` over them
    /// and their string IDs.
    pub fn add_rows(
        &mut self,
        set: &mut TagSet,
        rows: &[(String, String)],
    ) -> Result<(Converted, Vec<StringId>)> {
        let start = self.rows.len();
        let mut ids = Vec::with_capacity(rows.len());
        for (name, text) in rows {
            ids.push(self.add(set, name, text)?);
        }
        Ok((self.unic(start, &ids)?, ids))
    }

    /// The `unic` for a run of rows: 16 zero build bytes, then the English
    /// range `[start, start + ids.len())` and eight empty ranges.
    fn unic(&self, start: usize, ids: &[StringId]) -> Result<Converted> {
        unic_range(start, ids.len())
    }

    /// Appends rows `start..start + count` again (their IDs and blob
    /// offsets: no text is copied). Returns the first new row.
    pub fn repeat(&mut self, start: usize, count: usize) -> Result<usize> {
        let end = start
            .checked_add(count)
            .filter(|end| *end <= self.rows.len())
            .ok_or_else(|| {
                Error::Invalid(format!(
                    "rows {start}..{} are past the table's {} rows",
                    start.saturating_add(count),
                    self.rows.len()
                ))
            })?;
        let first = self.rows.len();
        self.rows.extend_from_within(start..end);
        Ok(first)
    }

    /// The global row index: `(string ID, blob offset)` pairs, 8 bytes each.
    pub fn index(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.rows.len() * 8);
        for (key, offset) in &self.rows {
            out.extend_from_slice(&key.to_le_bytes());
            out.extend_from_slice(&offset.to_le_bytes());
        }
        out
    }

    /// The blob: every string NUL-terminated.
    pub fn blob(&self) -> &[u8] {
        &self.blob
    }

    /// The number of rows.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether no row was added.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Writes the English locale descriptor into a `matg` block: row count
    /// and blob size, then the file offsets of the index and blob raw
    /// resources from a first [`TagSet::build`] (the other eight languages
    /// stay zero: no rows, no blob). Building again with these values in
    /// place yields the same layout, since only field values changed.
    pub fn patch_matg(&self, matg: &mut Block, index_offset: u32, blob_offset: u32) {
        let at = MATG_DESCRIPTORS;
        matg.put_u32(at + 0x08, self.rows.len() as u32);
        matg.put_u32(at + 0x0c, self.blob.len() as u32);
        matg.put_u32(at + 0x10, index_offset);
        matg.put_u32(at + 0x14, blob_offset);
    }
}

// Append one resource with the padding required by the retail locale loader.
fn append_locale(prefix: &mut Vec<u8>, header_len: usize, bytes: &[u8]) -> Result<u32> {
    let start = prefix.len().next_multiple_of(SECTOR);
    let offset = start + header_len;
    let end = (start + bytes.len()).next_multiple_of(SECTOR);
    if end + header_len >= 1 << 30 {
        return Err(Error::Invalid(
            "locale exceeds the map's raw address space".into(),
        ));
    }
    prefix.resize(start, 0);
    prefix.extend_from_slice(bytes);
    prefix.resize(end, 0);
    Ok(offset as u32)
}

/// The `unic` for `count` rows from row `start` of the English table.
pub fn unic_range(start: usize, count: usize) -> Result<Converted> {
    let start = i16::try_from(start)
        .map_err(|_| Error::Invalid("too many locale rows for a unic range".into()))?;
    let count = i16::try_from(count)
        .map_err(|_| Error::Invalid("too many strings for a unic range".into()))?;
    let group = FourCC(*b"unic");
    let def = tags::defs::Defs::builtin()
        .group(group)
        .expect("unic definition");
    let root = &mut tags::defs::default_record(def);
    root.set("english_start", tags::defs::Val::Int(i64::from(start)))?;
    root.set("english_count", tags::defs::Val::Int(i64::from(count)))?;
    let root = tags::defs::to_built(def, root, &mut |_| None)?;
    Ok(Converted {
        group,
        root,
        raw: Vec::new(),
    })
}

/// A rows payload's version: the rows are the list ([`rows_payload`]).
const ROWS_LIST: u32 = 1;
/// A rows payload's version: the rows follow the list's own English range
/// ([`appended_payload`]).
const ROWS_APPENDED: u32 = 2;
/// A `unic`'s English range: `english_start`, `english_count` (`i16` each).
const ENGLISH_RANGE: usize = 0x10;

/// The rows of a string list as the payload of its stored `unic`: `H1TX`,
/// a version `u32`, the row count `u32`, then per row its name and text,
/// each a `u32` length and UTF-8 bytes. Little-endian.
pub fn rows_payload(rows: &[(String, String)]) -> Vec<u8> {
    payload(ROWS_LIST, rows)
}

/// The rows a served `unic` gains after the rows of its own English range,
/// in the form of [`rows_payload`] with version 2 ([`place_appended`]).
pub fn appended_payload(rows: &[(String, String)]) -> Vec<u8> {
    payload(ROWS_APPENDED, rows)
}

fn payload(version: u32, rows: &[(String, String)]) -> Vec<u8> {
    let mut out = b"H1TX".to_vec();
    out.extend_from_slice(&version.to_le_bytes());
    out.extend_from_slice(&(rows.len() as u32).to_le_bytes());
    for (name, text) in rows {
        for s in [name, text] {
            out.extend_from_slice(&(s.len() as u32).to_le_bytes());
            out.extend_from_slice(s.as_bytes());
        }
    }
    out
}

/// The rows of a [`rows_payload`], `None` if it is not one.
pub fn rows_of(payload: &[u8]) -> Option<Vec<(String, String)>> {
    parse(payload, ROWS_LIST)
}

/// The rows of an [`appended_payload`], `None` if it is not one.
pub fn appended_rows_of(payload: &[u8]) -> Option<Vec<(String, String)>> {
    parse(payload, ROWS_APPENDED)
}

fn parse(payload: &[u8], version: u32) -> Option<Vec<(String, String)>> {
    let word = |at: usize| -> Option<usize> {
        Some(u32::from_le_bytes(payload.get(at..at + 4)?.try_into().ok()?) as usize)
    };
    if payload.get(..4)? != b"H1TX" || word(4)? != version as usize {
        return None;
    }
    let mut at = 12;
    let mut rows = Vec::new();
    for _ in 0..word(8)? {
        let mut pair = [String::new(), String::new()];
        for s in &mut pair {
            let n = word(at)?;
            *s = String::from_utf8(payload.get(at + 4..at + 4 + n)?.to_vec()).ok()?;
            at += 4 + n;
        }
        let [name, text] = pair;
        rows.push((name, text));
    }
    (at == payload.len()).then_some(rows)
}

/// Places a stored string list in a map being built: each row of `rows`
/// ([`rows_of`] of the stored tag's payload) is minted into `locales`
/// (its name interned into `set` as a string ID, its text appended), and the
/// English range of `unic`, the built `unic` block of the stored tag, moves to
/// the rows' place in the table.
pub fn place(
    rows: &[(String, String)],
    locales: &mut Locales,
    set: &mut map::build::TagSet,
    unic: &mut map::build::Block,
) -> Result<()> {
    let start = locales.len();
    for (name, text) in rows {
        locales.add(set, name, text)?;
    }
    let c = unic_range(start, rows.len())?;
    let n = UNIC_SIZE;
    if unic.bytes.len() < n || c.root.bytes.len() < n {
        return Err(Error::Invalid(
            "a stored unic is shorter than its tag".into(),
        ));
    }
    unic.bytes[..n].copy_from_slice(&c.root.bytes[..n]);
    Ok(())
}

/// Places the rows a served `unic` gains ([`appended_rows_of`]): the rows
/// of its own English range are repeated at the end of `locales` (the same
/// IDs and text), each of `rows` is minted after them, and the English range
/// moves to the run, so the list holds its own rows and the new ones in one
/// range (a range past the table keeps no rows of its own). The other
/// languages' ranges stay. Returns the rows placed.
pub fn place_appended(
    rows: &[(String, String)],
    locales: &mut Locales,
    set: &mut map::build::TagSet,
    unic: &mut map::build::Block,
) -> Result<usize> {
    if unic.bytes.len() < UNIC_SIZE {
        return Err(Error::Invalid(
            "a stored unic is shorter than its tag".into(),
        ));
    }
    let half = |at: usize| i16::from_le_bytes([unic.bytes[at], unic.bytes[at + 1]]);
    let (start, count) = (half(ENGLISH_RANGE), half(ENGLISH_RANGE + 2));
    // A range the table does not hold (a level whose globals carry no
    // English table) has no rows to keep.
    let start = usize::try_from(start).ok();
    let count = usize::try_from(count)
        .ok()
        .filter(|n| start.is_some_and(|s| s + n <= locales.len()))
        .unwrap_or(0);
    let first = match start {
        Some(start) if count > 0 => locales.repeat(start, count)?,
        _ => locales.len(),
    };
    for (name, text) in rows {
        locales.add(set, name, text)?;
    }
    let total = count + rows.len();
    let first = i16::try_from(first)
        .map_err(|_| Error::Invalid("too many locale rows for a unic range".into()))?;
    let total16 = i16::try_from(total)
        .map_err(|_| Error::Invalid("too many strings for a unic range".into()))?;
    unic.bytes[ENGLISH_RANGE..ENGLISH_RANGE + 2].copy_from_slice(&first.to_le_bytes());
    unic.bytes[ENGLISH_RANGE + 2..ENGLISH_RANGE + 4].copy_from_slice(&total16.to_le_bytes());
    Ok(total)
}
