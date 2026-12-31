//! The game's own glyph of an item: the picture its pick-up line ends in
//! (docs/platform/input/button-icons.md, "Halo 1 weapon glyphs").
//!
//! Halo 2's are in its fonts, and which one an item has is read from the
//! words of its pick-up line. Halo 1 and Halo 3 have none, so their imports
//! draw them from the weapons' models and keep them in a file each.

use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
#[cfg(feature = "native")]
use std::sync::{Arc, Mutex, PoisonError};

use map::{Map, TagId};
use tags::localization::{Language, Localization};

use super::App;
use super::glyph_set::GameGlyphs;
use super::map_pack::Picture;

/// Halo 2's weapon glyphs in its fonts.
const UNITS: std::ops::RangeInclusive<u32> = 0xe112..=0xe12b;
/// An item's pick-up and swap lines: string IDs, one after another
/// (`item.pickup_message`).
const LINES: u32 = 0xcc;
const LINE_COUNT: u32 = 4;

/// Where an item's glyph is looked for, which a worker can do.
pub(crate) struct Wanted {
    group: [u8; 4],
    path: String,
    /// The string IDs of its lines.
    lines: Vec<u32>,
    data: PathBuf,
    #[cfg(feature = "native")]
    fonts: Option<super::font_edit::Origin>,
    #[cfg(not(feature = "native"))]
    font: Option<GameGlyphs>,
}

impl App {
    pub(crate) fn wanted_glyph(&self, id: TagId) -> Option<Wanted> {
        let tags = self.shown_tags();
        let tag = tags.tag(id)?;
        let lines = tag.address.checked_add(LINES).and_then(|at| tags.read(id, at, 4 * LINE_COUNT));
        let bytes = lines.unwrap_or_default();
        let lines = bytes.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b));
        Some(Wanted {
            group: tag.group.0,
            path: tag.name.clone(),
            lines: lines.filter(|id| ![0, u32::MAX].contains(id)).collect(),
            data: self.data_root(),
            #[cfg(feature = "native")]
            fonts: self.font_origin(),
            #[cfg(not(feature = "native"))]
            font: self.controls_glyphs().ok(),
        })
    }
}

impl Wanted {
    /// The glyph, white. None when the item has none.
    pub(crate) fn read<R: Read + Seek>(&self, map: &mut Map<R>) -> Option<Picture> {
        if let Some(own) = imported(&self.data, &self.group, &self.path) {
            return Some(own);
        }
        let unit = unit_of(map, &self.lines)?;
        #[cfg(feature = "native")]
        return glyphs(self.fonts.as_ref()?)?.cell_picture(unit);
        #[cfg(not(feature = "native"))]
        return self.font.as_ref()?.cell_picture(unit);
    }
}

/// Whether `key` (`weap:halo3\objects\..`) is of a Halo 1 or Halo 3 import.
pub(crate) fn is_import(key: &str) -> bool {
    key.split_once(':').is_some_and(|(_, path)| path.starts_with("halo1\\") || path.starts_with("halo3\\"))
}

/// [`imported`] for a tag's key, which needs no open level.
pub(crate) fn imported_by_key(data: &Path, key: &str) -> Option<Picture> {
    let (class, path) = key.split_once(':')?;
    imported(data, class.as_bytes().try_into().ok()?, path)
}

/// The glyph a Halo 1 or Halo 3 import drew for the item at `path`.
fn imported(data: &Path, group: &[u8; 4], path: &str) -> Option<Picture> {
    let glyph = if let Some(path) = path.strip_prefix("halo1\\") {
        h1_tags::weapons::Set::read(&content::store::h1_weapon_glyphs(data))?.get(h1_tags::weapons::slot_of_tag(group, path)?).cloned()
    } else if path.starts_with("halo3\\") {
        h3_tags::weapons::Set::read(&content::store::h3_weapon_glyphs(data))?.get(h3_tags::weapons::slot_of_tag(group, path)?).cloned()
    } else {
        None
    }?;
    let rgba = glyph.alpha.iter().flat_map(|a| [255, 255, 255, a * 17]).collect();
    Some(Picture { width: u32::from(glyph.width), height: u32::from(glyph.height), rgba })
}

/// The weapon glyph in the words of `lines`, the first that has one.
fn unit_of<R: Read + Seek>(map: &mut Map<R>, lines: &[u32]) -> Option<u16> {
    let locale = Localization::read(map).ok()?;
    let table = locale.table(Language::English);
    lines.iter().find_map(|line| {
        let mut said = table.entries().iter().enumerate().filter(|(_, e)| e.id.0 == *line);
        said.find_map(|(i, _)| glyph_in(&table.text_at(i)?))
    })
}

fn glyph_in(words: &str) -> Option<u16> {
    words.chars().map(u32::from).find(|c| UNITS.contains(c)).and_then(|c| u16::try_from(c).ok())
}

/// The glyphs of the fonts at `origin`, read once.
#[cfg(feature = "native")]
fn glyphs(origin: &super::font_edit::Origin) -> Option<Arc<GameGlyphs>> {
    type Read = (super::font_edit::Origin, Option<Arc<GameGlyphs>>);
    static READ: Mutex<Option<Read>> = Mutex::new(None);
    let mut read = READ.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, known)) = read.as_ref().filter(|(of, _)| of == origin) {
        return known.clone();
    }
    let found = GameGlyphs::load(origin).ok().map(Arc::new);
    *read = Some((origin.clone(), found.clone()));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_weapon_glyph_of_a_line_is_the_item_s() {
        assert_eq!(glyph_in("Hold \u{e102} to pick up \u{e112}"), Some(0xe112));
        assert_eq!(glyph_in("Hold \u{e102} to pick it up"), None, "a button is no weapon");
    }

    #[test]
    fn an_imported_item_has_the_glyph_its_import_drew() {
        let data = crate::play::testing::Temp::new("item-glyph");
        let mut set = h1_tags::weapons::Set::new();
        let path = h1_tags::weapons::SLOTS[1].tag;
        set.put(1, weapon_glyph::Glyph::new(2, 1, vec![15, 0]));
        set.write(&content::store::h1_weapon_glyphs(&data.0)).unwrap();
        let mine = imported(&data.0, b"weap", &format!("halo1\\{path}")).unwrap();
        assert_eq!((mine.width, mine.height, mine.rgba[3], mine.rgba[7]), (2, 1, 255, 0));
        let key = format!("weap:halo1\\{path}");
        assert!(is_import(&key) && imported_by_key(&data.0, &key).is_some());
        assert!(!is_import(&format!("weap:{path}")));
        assert!(imported(&data.0, b"weap", path).is_none(), "a Halo 2 tag of that name is another thing");
    }
}
