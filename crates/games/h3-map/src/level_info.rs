//! A level's menu data: the `.mapinfo` and picture `.blf` files
//! Halo 3 keeps beside its maps on the disc (`docs/games/h3/level-info.md`).
//!
//! Both are chunked files: a `_blf` header chunk (`0x30` bytes), then chunks
//! of `signature (4)`, `size (u32, with these 12 bytes)`, `version (u16, u16)`,
//! their body, and `_eof`. All integers are big-endian.
//!
//! | file | chunk | body, from the chunk's start |
//! |---|---|---|
//! | `maps/info/<map>.mapinfo` | `levl` 3.1 | `+0xc` map id (u32); `+0x14` twelve names of 32 UTF-16BE units; `+0x314` twelve descriptions of 128 units; `+0xf14` the picture's file stem (256 ASCII bytes); `+0x1014` the scenario's name (256) |
//! | `maps/images/m_<map>.blf` | `mapi` 1.1 | `+0x10` the picture's byte count (u32); `+0x14` a JPEG |
//!
//! The twelve languages are [`LANGUAGES`]; a language the disc has no text
//! for is an empty string.
use std::io::{Read, Seek};

use crate::{Error, Result, disc};

/// The languages of a `levl` chunk's text, in slot order.
pub const LANGUAGES: [&str; 12] = [
    "en", "ja", "de", "fr", "es", "es-mx", "it", "ko", "zh-tw", "zh-cn", "pt", "pl",
];

/// Where the level info files are on the disc.
pub const INFO_DIR: &str = "maps/info/";
/// Where the pictures are.
pub const IMAGES_DIR: &str = "maps/images/";

const HEADER: &str = "_blf";
const LEVEL: &[u8; 4] = b"levl";
const PICTURE: &[u8; 4] = b"mapi";
const NAME_UNITS: usize = 32;
const DESCRIPTION_UNITS: usize = 128;
const L_ID: usize = 0xc;
const L_NAMES: usize = 0x14;
const L_DESCRIPTIONS: usize = L_NAMES + LANGUAGES.len() * NAME_UNITS * 2;
const L_PICTURE: usize = L_DESCRIPTIONS + LANGUAGES.len() * DESCRIPTION_UNITS * 2;
const L_SCENARIO: usize = L_PICTURE + 0x100;
const L_END: usize = L_SCENARIO + 0x100;
const INSERTIONS: usize = 0x1130;
const INSERTION_COUNT: usize = 4;
const I_NAMES: usize = 8;
const I_DESCRIPTIONS: usize = I_NAMES + LANGUAGES.len() * NAME_UNITS * 2;
const INSERTION_SIZE: usize = I_DESCRIPTIONS + LANGUAGES.len() * DESCRIPTION_UNITS * 2;
const P_LEN: usize = 0x10;
const P_JPEG: usize = 0x14;

/// What a level's `.mapinfo` says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LevelInfo {
    /// The level's id in the game's map list.
    pub map_id: u32,
    /// The name in each of [`LANGUAGES`].
    pub names: Vec<String>,
    /// The description in each of [`LANGUAGES`].
    pub descriptions: Vec<String>,
    /// The stem of the picture's file (`m_zanzibar`).
    pub picture: String,
    /// The scenario's name (`zanzibar`).
    pub scenario: String,
}

/// An enabled campaign insertion after the mission start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RallyPoint {
    /// The original slot selected by `game_insertion_point_get`.
    pub ordinal: u8,
    /// Zone set to preload. The insertion script can switch to another.
    pub initial_zone: u16,
    /// The menu label in each of [`LANGUAGES`].
    pub names: Vec<String>,
    /// The mission-specific description in each of [`LANGUAGES`].
    pub descriptions: Vec<String>,
}

fn be32(b: &[u8], at: usize) -> Result<u32> {
    b.get(at..at + 4)
        .map(|w| u32::from_be_bytes(w.try_into().unwrap()))
        .ok_or_else(|| Error::Invalid(format!("a level info chunk ends before {at:#x}")))
}

/// The body of the first chunk named `sig` in a chunked file, from its
/// signature on, and its version.
fn chunk<'a>(file: &'a [u8], sig: &[u8; 4]) -> Result<(&'a [u8], (u16, u16))> {
    if file.get(..4) != Some(HEADER.as_bytes()) {
        return Err(Error::Invalid("not a chunked level info file (no _blf)".into()));
    }
    let mut at = 0usize;
    loop {
        let head = file
            .get(at..at + 12)
            .ok_or_else(|| Error::Invalid(format!("no {} chunk", String::from_utf8_lossy(sig))))?;
        let size = be32(head, 4)? as usize;
        if size < 12 {
            return Err(Error::Invalid(format!("a chunk of {size} bytes at {at:#x}")));
        }
        if &head[..4] == sig {
            let body = file
                .get(at..at + size)
                .ok_or_else(|| Error::Invalid(format!("the chunk at {at:#x} runs past the file")))?;
            let version = (
                u16::from_be_bytes([head[8], head[9]]),
                u16::from_be_bytes([head[10], head[11]]),
            );
            return Ok((body, version));
        }
        if &head[..4] == b"_eof" {
            return Err(Error::Invalid(format!("no {} chunk", String::from_utf8_lossy(sig))));
        }
        at += size;
    }
}

fn utf16(b: &[u8]) -> Result<String> {
    let units: Vec<u16> = b
        .chunks_exact(2)
        .map(|c| u16::from_be_bytes([c[0], c[1]]))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16(&units).map_err(|e| Error::Invalid(format!("level text: {e}")))
}

fn ascii(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

/// Twelve fixed-size text slots within a size-checked level or insertion.
fn localized(b: &[u8], at: usize, units: usize) -> Result<Vec<String>> {
    b[at..at + LANGUAGES.len() * units * 2].chunks_exact(units * 2).map(utf16).collect()
}

impl LevelInfo {
    /// Reads a `.mapinfo` file's bytes.
    pub fn parse(file: &[u8]) -> Result<Self> {
        let (body, version) = chunk(file, LEVEL)?;
        if version.0 != 3 {
            return Err(Error::Unsupported(format!("level info version {}.{}", version.0, version.1)));
        }
        if body.len() < L_END {
            return Err(Error::Invalid(format!("a levl chunk of {} bytes, under {L_END:#x}", body.len())));
        }
        Ok(Self {
            map_id: be32(body, L_ID)?,
            names: localized(body, L_NAMES, NAME_UNITS)?,
            descriptions: localized(body, L_DESCRIPTIONS, DESCRIPTION_UNITS)?,
            picture: ascii(&body[L_PICTURE..L_PICTURE + 0x100]),
            scenario: ascii(&body[L_SCENARIO..L_SCENARIO + 0x100]),
        })
    }

    /// Reads campaign rally points from a `.mapinfo` file. Slot zero is
    /// the ordinary mission start. Disabled slots leave holes in the indices.
    pub fn rally_points(file: &[u8]) -> Result<Vec<RallyPoint>> {
        let (body, version) = chunk(file, LEVEL)?;
        if version != (3, 1) {
            return Err(Error::Unsupported(format!("level insertion version {}.{}", version.0, version.1)));
        }
        if body.len() == L_END {
            return Ok(Vec::new());
        }
        let rows = body
            .get(INSERTIONS..INSERTIONS + INSERTION_COUNT * INSERTION_SIZE)
            .ok_or_else(|| Error::Invalid(format!("truncated level insertions in a chunk of {:#x} bytes", body.len())))?;
        let mut points = Vec::new();
        for (slot, row) in rows.chunks_exact(INSERTION_SIZE).enumerate().skip(1) {
            if row[0] == 0 {
                continue;
            }
            points.push(RallyPoint {
                ordinal: slot as u8,
                initial_zone: u16::from_be_bytes([row[2], row[3]]),
                names: localized(row, I_NAMES, NAME_UNITS)?,
                descriptions: localized(row, I_DESCRIPTIONS, DESCRIPTION_UNITS)?,
            });
        }
        Ok(points)
    }

    /// The text of language `code` of [`LANGUAGES`] in `list` (names or
    /// descriptions), `None` when the disc has none for it.
    pub fn text<'a>(list: &'a [String], code: &str) -> Option<&'a str> {
        let i = LANGUAGES.iter().position(|l| *l == code)?;
        list.get(i).map(String::as_str).filter(|s| !s.is_empty())
    }
}

/// The JPEG in a `m_<map>.blf` picture file's bytes.
pub fn picture_jpeg(file: &[u8]) -> Result<Vec<u8>> {
    let (body, version) = chunk(file, PICTURE)?;
    if version.0 != 1 {
        return Err(Error::Unsupported(format!("level picture version {}.{}", version.0, version.1)));
    }
    let len = be32(body, P_LEN)? as usize;
    let jpeg = body
        .get(P_JPEG..P_JPEG + len)
        .ok_or_else(|| Error::Invalid(format!("a picture of {len} bytes in a chunk of {}", body.len())))?;
    if !jpeg.starts_with(&[0xff, 0xd8]) {
        return Err(Error::Invalid("the level picture is not a JPEG".into()));
    }
    Ok(jpeg.to_vec())
}

/// Level `stem`'s info from the disc.
pub fn read_info<R: Read + Seek>(image: R, stem: &str) -> Result<LevelInfo> {
    LevelInfo::parse(&disc::read_file(image, &format!("{INFO_DIR}{stem}.mapinfo"))?)
}

/// Campaign rally points for level `stem` on the disc.
pub fn read_rally_points<R: Read + Seek>(image: R, stem: &str) -> Result<Vec<RallyPoint>> {
    LevelInfo::rally_points(&disc::read_file(image, &format!("{INFO_DIR}{stem}.mapinfo"))?)
}

/// Level `stem`'s picture (a JPEG) from the disc, named by its `info`.
pub fn read_picture<R: Read + Seek>(image: R, info: &LevelInfo) -> Result<Vec<u8>> {
    if info.picture.is_empty() || info.picture.contains(['/', '\\']) {
        return Err(Error::Invalid(format!("the level's picture is named {:?}", info.picture)));
    }
    picture_jpeg(&disc::read_file(image, &format!("{IMAGES_DIR}{}.blf", info.picture))?)
}

/// The checkout's folder of official map pictures for the levels whose
/// files carry none (the DLC maps, loose in `h3x/` with no `.blf` beside
/// them): `content/map-images/halo3/<stem>.jpg`, with `SOURCES.tsv` naming
/// each one's URL (docs/apps/studio/editor-scenario.md, "The Maps list's cards").
pub const FALLBACK_PICTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content/map-images/halo3");

/// Level `stem`'s picture from a folder of fallback pictures (`dir`, as
/// [`FALLBACK_PICTURES`]): `<stem>.jpg`, lower case, when it is a JPEG (a
/// checkout without its Git LFS files holds pointer text there: none).
pub fn fallback_picture(dir: &std::path::Path, stem: &str) -> Option<Vec<u8>> {
    if stem.is_empty() || stem.contains(['/', '\\', '.']) {
        return None;
    }
    let bytes = std::fs::read(dir.join(format!("{}.jpg", stem.to_ascii_lowercase()))).ok()?;
    bytes.starts_with(&[0xff, 0xd8]).then_some(bytes)
}
