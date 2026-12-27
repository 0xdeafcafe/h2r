//! A Halo 1 map's own card in the map list: its name, description and
//! picture, as Halo 1's menu shows them, read from the disc's `ui.map`.
//! The picture is the menu's own ([`menu_preview`]); a rendered card stands
//! in only for a map the menu has none for (docs/games/h1/level-cards.md).
//!
//! D (`ui.map` on the Xbox disc): the multiplayer map select's names are
//! `ui\shell\main_menu\mp_map_list` (`ustr`, 15 strings) and its
//! descriptions
//! `ui\shell\main_menu\multiplayer_type_select\mp_map_select\map_data`
//! (13 strings), both in the list order [`MP_ORDER`] (string 9 is Blood
//! Gulch, string 0 Battle Creek). The campaign's are
//! `ui\shell\main_menu\map_list` and
//! `ui\shell\main_menu\solo_level_select\map_data`, in play order
//! [`CAMPAIGN_ORDER`]. The pictures are [`MP_PICTURES`] and [`CAMPAIGN_PICTURES`], an
//! image per entry in the same orders.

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

/// The maps Halo for Windows added, in the order its list has them after
/// [`MP_ORDER`]; its pictures ([`MP_PICTURES`]) go on in the same order.
pub const WINDOWS_ORDER: [&str; 6] = ["icefields", "deathisland", "dangercanyon", "infinity", "timberland", "gephyrophobia"];

/// The campaign's play order, kept in `h1-contract` (the game picker
/// reads it).
pub use h1_contract::campaign::CAMPAIGN_ORDER;

const MP_NAMES: &str = "ui\\shell\\main_menu\\mp_map_list";
const MP_TEXT: &str = "ui\\shell\\main_menu\\multiplayer_type_select\\mp_map_select\\map_data";
const SP_NAMES: &str = "ui\\shell\\main_menu\\map_list";
const SP_TEXT: &str = "ui\\shell\\main_menu\\solo_level_select\\map_data";

/// The visible rectangle in the top left of an Xbox menu map picture
/// (`sp_levels`, `mp_map_grafix`): each image is 256x128, the picture in
/// its corner.
pub const PREVIEW_SIZE: [u32; 2] = [139, 113];

/// The campaign level select's pictures, one image per level in
/// [`CAMPAIGN_ORDER`]; the extra image at the end is a padlock.
pub const CAMPAIGN_PICTURES: &str = r"ui\shell\bitmaps\sp_levels";
/// The multiplayer map select's pictures, one image per map in
/// [`MP_ORDER`]; the extra image at the end is a question mark (a map the
/// list does not know).
pub const MP_PICTURES: &str = r"ui\shell\bitmaps\mp_map_grafix";

/// The disc's campaign menu picture of `stem` ([`PREVIEW_SIZE`] RGBA), or
/// `None` for a stem the level list does not name.
pub fn campaign_preview(ui: &H1Map, stem: &str) -> Result<Option<Vec<u8>>> {
    match CAMPAIGN_ORDER.iter().position(|m| *m == stem) {
        Some(index) => menu_picture(ui, CAMPAIGN_PICTURES, index).map(Some),
        None => Ok(None),
    }
}

/// The disc's multiplayer map select picture of `stem`, as
/// [`campaign_preview`].
pub fn mp_preview(ui: &H1Map, stem: &str) -> Result<Option<Vec<u8>>> {
    match MP_ORDER.iter().position(|m| *m == stem) {
        Some(index) => menu_picture(ui, MP_PICTURES, index).map(Some),
        None => Ok(None),
    }
}

/// The picture the menu of Halo for Windows shows for one of the maps it
/// added ([`WINDOWS_ORDER`]); `None` for another map, and for the Xbox
/// game's `ui.map`, which has a question mark in the place of the first.
/// Its pixels are in `bitmaps.map` (`H1Map::open` reads it from beside).
pub fn windows_preview(ui: &H1Map, stem: &str) -> Result<Option<Vec<u8>>> {
    match WINDOWS_ORDER.iter().position(|m| *m == stem) {
        Some(index) if ui.version() == h1_map::Version::CustomEdition => menu_picture(ui, MP_PICTURES, MP_ORDER.len() + index).map(Some),
        _ => Ok(None),
    }
}

/// The picture Halo 1's own menu shows for map `stem` (lower case): the
/// multiplayer map select's, else the campaign level select's. `None` for
/// a map neither list names (Halo PC's own, Custom Edition maps).
pub fn menu_preview(ui: &H1Map, stem: &str) -> Result<Option<Vec<u8>>> {
    match mp_preview(ui, stem)? {
        Some(rgba) => Ok(Some(rgba)),
        None => campaign_preview(ui, stem),
    }
}

/// [`menu_preview`] as a PNG ([`PREVIEW_SIZE`]), the file the import keeps
/// as the level's menu picture (`level_store::MENU_PICTURE`).
pub fn menu_preview_png(ui: &H1Map, stem: &str) -> Result<Option<Vec<u8>>> {
    let Some(rgba) = menu_preview(ui, stem)? else {
        return Ok(None);
    };
    let [w, h] = PREVIEW_SIZE;
    let mut png = Vec::new();
    assets::png::write_rgba(&mut png, w, h, &rgba).map_err(|e| Error::Ui(e.to_string()))?;
    Ok(Some(png))
}

/// Image `index` of the menu bitmap `path` in `ui.map`: its visible
/// [`PREVIEW_SIZE`] corner as RGBA rows.
fn menu_picture(ui: &H1Map, path: &str, index: usize) -> Result<Vec<u8>> {
    use h1_assets::bitmaps::BitmapExt;
    use h1_map::bitmap::{BITM, Bitmap};

    let tag = ui
        .find(BITM, path)
        .ok_or_else(|| Error::Ui(format!("ui.map has no {path}")))?;
    let bitmap = Bitmap::read(ui, tag).map_err(|e| Error::Ui(e.to_string()))?;
    let levels = bitmap
        .decode_levels(ui, index)
        .map_err(|e| Error::Ui(e.to_string()))?;
    let image = levels
        .first()
        .filter(|l| l.width == 256 && l.height == 128 && l.rgba.len() == 256 * 128 * 4)
        .ok_or_else(|| Error::Ui(format!("{path} image {index} is not a 256x128 menu picture")))?;
    Ok(corner(&image.rgba))
}

/// The [`PREVIEW_SIZE`] top-left corner of a 256x128 RGBA image.
fn corner(rgba: &[u8]) -> Vec<u8> {
    let [w, h] = PREVIEW_SIZE;
    rgba.chunks_exact(256 * 4)
        .take(h as usize)
        .flat_map(|row| row[..w as usize * 4].iter().copied())
        .collect()
}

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
    #[ignore = "reads H1_ISO"]
    fn disc_menu_pictures_match_each_listed_map_and_skip_the_extra_image() {
        let path = std::env::var_os("H1_ISO").expect("set H1_ISO");
        let mut iso =
            xiso::Xiso::open(std::io::BufReader::new(std::fs::File::open(path).unwrap())).unwrap();
        let disc = h1_map::disc::Disc::open(&mut iso).unwrap();
        let ui = disc.read_map(&mut iso, "ui").unwrap();
        let mut images = std::collections::HashSet::new();
        for stem in CAMPAIGN_ORDER {
            let rgba = campaign_preview(&ui, stem).unwrap().unwrap();
            assert_eq!(rgba.len(), 139 * 113 * 4);
            assert!(
                images.insert(rgba),
                "{stem} reuses another level's thumbnail"
            );
        }
        assert_eq!(campaign_preview(&ui, "bloodgulch").unwrap(), None);
        // D: mp_map_grafix holds 14 images, the 13 maps in MP_ORDER and a
        // question mark (image 0 Battle Creek, 9 Blood Gulch, 12 Longest).
        for stem in MP_ORDER {
            let rgba = mp_preview(&ui, stem).unwrap().unwrap();
            assert_eq!(rgba.len(), 139 * 113 * 4);
            assert!(images.insert(rgba), "{stem} reuses another map's picture");
            assert!(menu_preview_png(&ui, stem).unwrap().is_some_and(|p| p.starts_with(b"\x89PNG")));
        }
        assert_eq!(mp_preview(&ui, "a10").unwrap(), None);
        assert_eq!(menu_preview(&ui, "a10").unwrap(), campaign_preview(&ui, "a10").unwrap());
        assert_eq!(menu_preview(&ui, "dangercanyon").unwrap(), None, "Halo PC's own map");
    }

    /// D: the 21 images of Halo for Windows are the 13 of the Xbox game, its
    /// own six, a question mark and one more.
    #[test]
    #[ignore = "needs H1_CE_DIR, a folder with the ui.map and bitmaps.map of Halo for Windows"]
    fn halo_for_windows_pictures_the_maps_it_added() {
        let dir = std::env::var_os("H1_CE_DIR").expect("set H1_CE_DIR");
        let ui = H1Map::open(std::path::Path::new(&dir).join("ui.map")).unwrap();
        let mut images = std::collections::HashSet::new();
        for stem in WINDOWS_ORDER {
            assert!(images.insert(windows_preview(&ui, stem).unwrap().unwrap()), "{stem} reuses another map's picture");
        }
        assert!(images.insert(mp_preview(&ui, "bloodgulch").unwrap().unwrap()));
        assert_eq!(windows_preview(&ui, "bloodgulch").unwrap(), None);
    }

    #[test]
    fn the_xbox_menu_pictures_no_map_of_halo_for_windows() {
        let ui = H1Map::from_reader(std::io::Cursor::new(h1_map::testing::tiny_map())).unwrap();
        assert_eq!(windows_preview(&ui, "icefields").unwrap(), None);
    }

    #[test]
    fn the_menu_picture_is_the_images_top_left_corner() {
        // An invented 256x128 image whose pixel (x, y) is [x, y, 0, 255].
        let rgba: Vec<u8> = (0..128u32).flat_map(|y| (0..256u32).flat_map(move |x| [x as u8, y as u8, 0, 255])).collect();
        let c = corner(&rgba);
        let [w, h] = PREVIEW_SIZE;
        assert_eq!(c.len(), (w * h * 4) as usize);
        assert_eq!(&c[..4], [0, 0, 0, 255]);
        let last = ((h - 1) * w + (w - 1)) as usize * 4;
        assert_eq!(&c[last..last + 4], [138, 112, 0, 255]);
    }

    #[test]
    fn every_listed_map_converts() {
        for m in MP_ORDER {
            assert!(crate::convert::known(m).is_some(), "{m}");
        }
    }
}
