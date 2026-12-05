//! The menu pictures' high-resolution substitutes
//! (docs/extensions/h1-runtime/campaign-picker.md, "Pictures").
//!
//! The guest's level pictures are 220x207 (the tag, `patch.lvl`, the
//! widget's draw coordinates). A Halo 1 level's picture is kept at
//! [`SCALE`] times that (880x828) here, by the picture's bitmap datum in
//! mainmenu, and the native menu overlay decodes it in place of the guest
//! image (`game_render::hud_overlay`). The draw coordinates come from the
//! guest header's size and are normalised, so a bigger texture is sampled
//! over the same rectangle: the same picture, sharper.

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock, Mutex};

/// The substitute's size over the guest's 220x207.
pub const SCALE: u32 = 4;

/// The map the datums are in.
pub const MAP: &str = "mainmenu";

/// One substitute image: straight-alpha RGBA, row-major.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}

/// The substitutes by bitmap datum (image 0), and the multiplayer
/// previews waiting for their slot's datum, by the slot's map file name.
#[derive(Debug, Default)]
pub struct Table {
    by_datum: BTreeMap<u32, Picture>,
    staged: BTreeMap<String, Picture>,
}

impl Table {
    pub fn register(&mut self, datum: u32, picture: Picture) {
        self.by_datum.insert(datum, picture);
    }
    pub fn get(&self, datum: u32) -> Option<&Picture> {
        self.by_datum.get(&datum)
    }
    pub fn stage(&mut self, file: &str, picture: Picture) {
        self.staged.insert(file.to_ascii_lowercase(), picture);
    }
    pub fn staged(&self, file: &str) -> Option<&Picture> {
        self.staged.get(&file.to_ascii_lowercase())
    }
    pub fn clear(&mut self) {
        self.by_datum.clear();
        self.staged.clear();
    }
    pub fn len(&self) -> usize {
        self.by_datum.len()
    }
    pub fn is_empty(&self) -> bool {
        self.by_datum.is_empty()
    }
}

/// Whether `map` (the loaded map's name) is the one the datums are in.
pub fn is_mainmenu(map: &str) -> bool {
    map.to_ascii_lowercase().contains(MAP)
}

/// What the overlay draws for a bitmap `datum`'s image `image` of `map`
/// in place of the decode: the registered substitute, for mainmenu's
/// image 0. `None` leaves the decode.
pub fn substitute(table: &Table, map: &str, datum: u32, image: u16) -> Option<Picture> {
    if image != 0 || !is_mainmenu(map) {
        return None;
    }
    table.get(datum).cloned()
}

static TABLE: LazyLock<Mutex<Table>> = LazyLock::new(Mutex::default);

/// Runs `f` on the process's table.
pub fn with<T>(f: impl FnOnce(&mut Table) -> T) -> T {
    f(&mut TABLE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// [`substitute`] on the process's table.
pub fn lookup(map: &str, datum: u32, image: u16) -> Option<Picture> {
    with(|t| substitute(t, map, datum, image))
}

/// Registers `picture` under mainmenu's bitmap `datum`.
pub fn register(datum: u32, picture: Picture) {
    with(|t| t.register(datum, picture));
}

/// Keeps a multiplayer package's picture for the slot whose map file is
/// `file` (lower case), until a scan gives that slot a datum
/// (`mod_slots::register_staged`).
pub fn stage(file: &str, picture: Picture) {
    with(|t| t.stage(file, picture));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pic(w: u32) -> Picture {
        Picture { width: w, height: w, rgba: vec![7; (w * w * 4) as usize].into() }
    }

    #[test]
    fn a_registered_datum_is_substituted_in_mainmenu_image_zero() {
        let mut t = Table::default();
        t.register(0xe123, pic(4));
        assert_eq!(substitute(&t, "mainmenu", 0xe123, 0), Some(pic(4)));
        assert_eq!(substitute(&t, "maps\\MainMenu.map", 0xe123, 0), Some(pic(4)));
    }

    #[test]
    fn an_unregistered_datum_decodes_as_before() {
        let mut t = Table::default();
        t.register(0xe123, pic(4));
        assert_eq!(substitute(&t, "mainmenu", 0xe124, 0), None);
        assert_eq!(substitute(&t, "mainmenu", 0xe123, 1), None);
        assert_eq!(substitute(&t, "a10", 0xe123, 0), None);
    }

    #[test]
    fn staged_pictures_are_found_by_file_name() {
        let mut t = Table::default();
        t.stage("Pogo", pic(4));
        assert_eq!(t.staged("pogo"), Some(&pic(4)));
        t.clear();
        assert!(t.staged("pogo").is_none() && t.is_empty());
    }
}
