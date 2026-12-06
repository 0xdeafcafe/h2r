//! A Halo 1 map's own card in the map list: its name and description, as
//! Halo 1's menu shows them, read from the disc's `ui.map`. The picture is
//! rendered from the level (`h2 h1 cards`, docs/games/h1/level-cards.md),
//! not taken from Halo 1's menu art.
//!
//! D (`ui.map` on the Xbox disc): the multiplayer map select's names are
//! `ui\shell\main_menu\mp_map_list` (`ustr`, 15 strings) and its
//! descriptions
//! `ui\shell\main_menu\multiplayer_type_select\mp_map_select\map_data`
//! (13 strings), both in the list order [`MP_ORDER`] (string 9 is Blood
//! Gulch, string 0 Battle Creek). The campaign's are
//! `ui\shell\main_menu\map_list` and
//! `ui\shell\main_menu\solo_level_select\map_data`, in play order
//! [`CAMPAIGN_ORDER`].

use h1_map::{Group, H1Map};

use crate::{Error, Result};

/// The multiplayer list's order: map file names.
pub const MP_ORDER: [&str; 13] = [
    "beavercreek",
    "sidewinder",
    "damnation",
    "ratrace",
    "prisoner",
    "hangemhigh",
    "chillout",
    "carousel",
    "boardingaction",
    "bloodgulch",
    "wizard",
    "putput",
    "longest",
];

/// The campaign's play order, kept in `h1-contract` (the game picker
/// reads it).
pub use h1_contract::campaign::CAMPAIGN_ORDER;

const MP_NAMES: &str = "ui\\shell\\main_menu\\mp_map_list";
const MP_TEXT: &str = "ui\\shell\\main_menu\\multiplayer_type_select\\mp_map_select\\map_data";
const SP_NAMES: &str = "ui\\shell\\main_menu\\map_list";
const SP_TEXT: &str = "ui\\shell\\main_menu\\solo_level_select\\map_data";

/// One map's card.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub name: String,
    pub description: String,
}

/// The multiplayer map `map`'s card, or `None` for a map the list hasn't.
pub fn mp_card(ui: &H1Map, map: &str) -> Result<Option<Card>> {
    match MP_ORDER.iter().position(|m| *m == map) {
        Some(i) => card(ui, i, MP_NAMES, MP_TEXT).map(Some),
        None => Ok(None),
    }
}

/// The campaign level `level`'s card, or `None` for one the list hasn't.
pub fn campaign_card(ui: &H1Map, level: &str) -> Result<Option<Card>> {
    match CAMPAIGN_ORDER.iter().position(|m| *m == level) {
        Some(i) => card(ui, i, SP_NAMES, SP_TEXT).map(Some),
        None => Ok(None),
    }
}

fn card(ui: &H1Map, i: usize, names: &str, text: &str) -> Result<Card> {
    let find = |name: &str, group: &[u8; 4]| {
        ui.tags()
            .iter()
            .find(|t| t.name == name && t.group == Group::new(group))
            .ok_or_else(|| Error::Ui(format!("ui.map has no {name}")))
    };
    let strings = |name: &str| -> Result<Vec<String>> {
        let t = find(name, b"ustr")?;
        Ok(h1_assets::text::h1::Ustr::read(ui, t)
            .map_err(|e| Error::Ui(format!("{name}: {e}")))?
            .strings)
    };
    let name = strings(names)?
        .get(i)
        .map(|s| tidy(s))
        .ok_or_else(|| Error::Ui(format!("{names} has no string {i}")))?;
    let description = strings(text)?.get(i).map(|s| tidy(s)).unwrap_or_default();
    Ok(Card { name, description })
}

/// One line of a menu string: its lines joined (a word broken with a
/// hyphen rejoined), a blank line a sentence break.
pub fn tidy(s: &str) -> String {
    let mut out = String::new();
    for para in s.split("\r\n\r\n").map(str::trim).filter(|p| !p.is_empty()) {
        let mut text = String::new();
        for line in para.split("\r\n").map(str::trim) {
            if line.is_empty() {
                continue;
            }
            if text.ends_with('-') {
                // A broken word ("Cove-nant") or a hyphenated one
                // ("Hydro-Processing").
                if line.starts_with(|c: char| c.is_lowercase()) {
                    text.pop();
                }
            } else if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(line);
        }
        if !out.is_empty() {
            if !out.ends_with(['.', '!', '?']) {
                out.push('.');
            }
            out.push(' ');
        }
        out.push_str(&text);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_strings_read_as_one_line() {
        assert_eq!(
            tidy("The Quick \r\nand the Dead\r\n\r\n4-16 players\r\n\r\nSupports vehicles"),
            "The Quick and the Dead. 4-16 players. Supports vehicles"
        );
        assert_eq!(
            tidy("Reactivate the wea-\r\npon at the heart of \r\nHalo...and learn the \r\ntruth."),
            "Reactivate the weapon at the heart of Halo...and learn the truth."
        );
        assert_eq!(tidy("The Pillar of \r\nAutumn"), "The Pillar of Autumn");
        assert_eq!(
            tidy("Covenant Hydro-\r\nProcessing Center\r\n\r\n4-8 players"),
            "Covenant Hydro-Processing Center. 4-8 players"
        );
        assert_eq!(tidy("Blood Gulch"), "Blood Gulch");
    }

    #[test]
    fn every_listed_map_converts() {
        for m in MP_ORDER {
            assert!(crate::convert::known(m).is_some(), "{m}");
        }
    }
}
