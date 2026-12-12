//! Converting Halo 1 string lists into Halo 2 localized text.
//!
//! Halo 2 keeps localized text in one place per map: nine locale tables in
//! the `matg` globals, each a global index of `(string ID, blob offset)`
//! rows over a NUL-terminated UTF-8-like blob ([`map::build`] places the
//! index and blob as raw resources). A `unic` tag just selects a row range
//! in its language's index, so a converted Halo 1 string list becomes a
//! `unic` whose English range is the run of rows minted for it, and the
//! string IDs it needs are interned into the set so other tags can name
//! them ([`tags::localization`] resolves the text).
//!
//! Halo 1 has only English text and references its lists by tag and index;
//! the converter mints one string ID per entry, named
//! `<Halo 1 tag path>\<index>` (`ustr`) or `<Halo 1 tag path>\<message
//! name>` (`hmt `), so a converted scenario can find the same text. Glyph
//! substitutions in `hmt ` messages are dropped (the Halo 2 side has its
//! own button glyphs).

use crate::models::Converted;
use map::build::TagSet;
use tags::StringId;

use crate::text::h1::{Hmt, Ustr};
use crate::text::{Error, Result};
pub use tag_writers::locales::{Locales, UNIC_SIZE};

/// Adds every string of `ustr`, named `<tag path>\<index>`. Returns the
/// converted `unic` tag and the string IDs, in list order.
pub fn add_ustr(
    locales: &mut Locales,
    set: &mut TagSet,
    tag_path: &str,
    ustr: &Ustr,
) -> Result<(Converted, Vec<StringId>)> {
    Ok(locales.add_rows(set, &ustr_rows(tag_path, ustr))?)
}

/// Adds every message of `hmt`, named `<tag path>\<message name>`, its
/// glyphs dropped. Returns the converted `unic` tag and the string IDs,
/// in message order.
pub fn add_hmt(
    locales: &mut Locales,
    set: &mut TagSet,
    tag_path: &str,
    hmt: &Hmt,
) -> Result<(Converted, Vec<StringId>)> {
    let rows = message_rows(tag_path, hmt, |message| Ok(message.plain_text()))?;
    Ok(locales.add_rows(set, &rows)?)
}

/// Adds a level's HUD messages, including their controller substitutions.
pub fn add_mission_hmt(
    locales: &mut Locales,
    set: &mut TagSet,
    tag_path: &str,
    hmt: &Hmt,
) -> Result<(Converted, Vec<StringId>)> {
    Ok(locales.add_rows(set, &mission_hmt_rows(tag_path, hmt)?)?)
}

/// The rows of `ustr`: each string named `<tag path>\<index>`, in list order.
pub fn ustr_rows(tag_path: &str, ustr: &Ustr) -> Vec<(String, String)> {
    ustr.strings
        .iter()
        .enumerate()
        .map(|(i, text)| (format!("{tag_path}\\{i}"), text.clone()))
        .collect()
}

/// The rows of a level's HUD messages: each named `<tag path>\<message
/// name>` with its controller substitutions kept
/// ([`crate::text::hud::localized_text`]), in message order.
pub fn mission_hmt_rows(tag_path: &str, hmt: &Hmt) -> Result<Vec<(String, String)>> {
    message_rows(tag_path, hmt, crate::text::hud::localized_text)
}

fn message_rows(
    tag_path: &str,
    hmt: &Hmt,
    text: impl Fn(&crate::text::h1::HudMessage) -> Result<String>,
) -> Result<Vec<(String, String)>> {
    for (i, message) in hmt.messages.iter().enumerate() {
        if hmt.messages[..i].iter().any(|m| m.name == message.name) {
            return Err(Error::Invalid(format!(
                "duplicate message name {:?}: one unic range cannot hold two rows with the same ID",
                message.name
            )));
        }
    }
    hmt.messages
        .iter()
        .map(|message| -> Result<(String, String)> {
            Ok((format!("{tag_path}\\{}", message.name), text(message)?))
        })
        .collect()
}
