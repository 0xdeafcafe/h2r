//! A Halo 3 level's menu data for the level entry: its names, its
//! descriptions and its picture, from the files Halo 3 keeps beside its maps
//! (`maps/info/<map>.mapinfo`, `maps/images/m_<map>.blf`; `h3_map::level_info`,
//! docs/games/h3/level-info.md).
//!
//! The entry keeps the text by the language codes of the map list
//! (`content::manifest::LANGUAGES`); a language Halo 3 has no text for is
//! left out, and the list shows English there. The picture is the disc's JPEG
//! as it is (`h1_store::Store::put_level_preview`).
use std::io::{Read, Seek};

use h1_store::LevelInfo;
use h3_map::level_info::{self, LANGUAGES};

/// The map list's language codes and the `levl` chunk's for each.
const CODES: [(&str, &str); 9] = [
    ("en", "en"),
    ("ja", "ja"),
    ("de", "de"),
    ("fr", "fr"),
    ("es", "es"),
    ("it", "it"),
    ("ko", "ko"),
    ("zh", "zh-tw"),
    ("pt", "pt"),
];

/// What the disc has of one level's menu data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Menu {
    /// The names and descriptions (no teams: the scenario gives those).
    pub info: LevelInfo,
    /// The picture's JPEG, when the disc has it.
    pub preview: Option<Vec<u8>>,
    /// What the disc lacked or did not read, named; the level stands.
    pub notes: Vec<String>,
}

fn localize(strings: &[String]) -> std::collections::BTreeMap<String, String> {
    CODES.into_iter().filter_map(|(code, slot)| {
        debug_assert!(LANGUAGES.contains(&slot));
        level_info::LevelInfo::text(strings, slot).map(|text| (code.to_owned(), text.to_owned()))
    }).collect()
}

/// The entry's text from a `levl` chunk.
pub fn info_of(chunk: &level_info::LevelInfo) -> LevelInfo {
    LevelInfo {
        names: localize(&chunk.names),
        descriptions: localize(&chunk.descriptions),
        ..Default::default()
    }
}

fn rally_point(point: level_info::RallyPoint) -> h1_store::RallyPoint {
    h1_store::RallyPoint {
        ordinal: point.ordinal,
        initial_zone: point.initial_zone,
        names: localize(&point.names),
        descriptions: localize(&point.descriptions),
    }
}

/// The campaign inventory already validated the manifest, map ID and picture.
pub fn campaign(entry: h3_map::campaign::Entry, points: Vec<level_info::RallyPoint>) -> Menu {
    let mut info = info_of(&entry.info);
    info.rally_points = points.into_iter().map(rally_point).collect();
    Menu { info, preview: Some(entry.picture), notes: Vec::new() }
}

/// Level `stem`'s menu data from the disc. A file the disc lacks or that
/// does not read is a note, not a refusal: the level is listed by its stem.
pub fn read<R: Read + Seek>(open_image: impl Fn() -> std::io::Result<R>, stem: &str) -> Menu {
    let mut menu = Menu::default();
    let image = match open_image() {
        Ok(i) => i,
        Err(e) => {
            menu.notes.push(format!("menu data: the disc: {e}"));
            return menu;
        }
    };
    let chunk = match level_info::read_info(image, stem) {
        Ok(c) => c,
        Err(e) => {
            menu.notes.push(format!("menu data: {stem}.mapinfo: {e}"));
            return menu;
        }
    };
    menu.info = info_of(&chunk);
    if menu.info.names.is_empty() {
        menu.notes.push(format!("menu data: {stem}.mapinfo names no English or other level name"));
    }
    match open_image().map_err(h3_map::Error::from).and_then(|i| level_info::read_picture(i, &chunk)) {
        Ok(jpeg) => menu.preview = Some(jpeg),
        Err(e) => menu.notes.push(format!("menu data: the picture {}: {e}", chunk.picture)),
    }
    menu
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk() -> level_info::LevelInfo {
        let mut names = vec![String::new(); LANGUAGES.len()];
        let mut descriptions = names.clone();
        for (i, l) in LANGUAGES.iter().enumerate() {
            match *l {
                "en" => (names[i], descriptions[i]) = ("Last Resort".into(), "Industrial. 4-12 players.".into()),
                "de" => names[i] = "Letzte Zuflucht".into(),
                // Mexican Spanish and Simplified Chinese have no code in the list.
                "es-mx" | "zh-cn" => names[i] = "unused".into(),
                _ => {}
            }
        }
        level_info::LevelInfo {
            map_id: 30,
            names,
            descriptions,
            picture: "m_zanzibar".into(),
            scenario: "zanzibar".into(),
        }
    }

    #[test]
    fn the_entry_keeps_the_languages_the_list_has_and_the_disc_has_text_for() {
        let info = info_of(&chunk());
        assert_eq!(info.names.get("en").map(String::as_str), Some("Last Resort"));
        assert_eq!(info.names.get("de").map(String::as_str), Some("Letzte Zuflucht"));
        assert_eq!(info.names.len(), 2, "{:?}", info.names);
        assert_eq!(info.descriptions.len(), 1);
        assert!(info.teams.is_empty(), "the scenario gives the teams");
    }

    #[test]
    fn rally_points_keep_source_slots_and_menu_languages() {
        let source = chunk();
        let point = rally_point(level_info::RallyPoint {
            ordinal: 2,
            initial_zone: 7,
            names: source.names.clone(),
            descriptions: source.descriptions.clone(),
        });
        assert_eq!((point.ordinal, point.initial_zone), (2, 7));
        let menu = info_of(&source);
        assert_eq!(point.names, menu.names);
        assert_eq!(point.descriptions, menu.descriptions);
    }

    #[test]
    fn a_disc_without_the_files_gives_notes_and_no_data() {
        let none = || std::fs::File::open("/nonexistent/halo3.iso").map(std::io::BufReader::new);
        let menu = read(&none, "zanzibar");
        assert!(menu.info.is_empty() && menu.preview.is_none());
        assert_eq!(menu.notes.len(), 1, "{:?}", menu.notes);
        assert!(menu.notes[0].starts_with("menu data: the disc"), "{:?}", menu.notes);
    }
}
