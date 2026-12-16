//! The menu pictures' high-resolution substitutes
//! (docs/games/h1-runtime/campaign-picker.md, "Pictures").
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

#[cfg(feature = "gpu")]
pub mod lobby;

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

/// Makes a picture on demand from what is small to keep (an image file's
/// bytes, a 220x207 picture, the frame).
pub type Make = Arc<dyn Fn() -> Option<Picture> + Send + Sync>;

/// A picture as the table keeps it. The 880x828 previews are 2.8 MiB each
/// and a map list holds dozens, and they are not a 4x4 repeat of the
/// 220x207 one (the cover is resampled from the source at 880x828; only the
/// cut and frame repeat), so they are kept as the inputs of
/// `content::map_list::preview_large_from_image` and made on lookup.
#[derive(Clone)]
enum Stored {
    Raw(Picture),
    Lazy(Make),
}

impl std::fmt::Debug for Stored {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Stored::Raw(p) => write!(f, "Raw({}x{})", p.width, p.height),
            Stored::Lazy(_) => f.write_str("Lazy"),
        }
    }
}

impl Stored {
    fn make(&self) -> Option<Picture> {
        match self {
            Stored::Raw(p) => Some(p.clone()),
            Stored::Lazy(f) => f(),
        }
    }
}

/// The substitutes by bitmap datum (image 0), and the multiplayer
/// previews waiting for their slot's datum, by the slot's map file name.
/// Both keep [`Stored`] pictures; a lookup makes them.
#[derive(Debug, Default)]
pub struct Table {
    by_datum: BTreeMap<u32, Stored>,
    staged: BTreeMap<String, Stored>,
}

impl Table {
    pub fn register(&mut self, datum: u32, picture: Picture) {
        self.by_datum.insert(datum, Stored::Raw(picture));
    }
    /// Stages a picture [`Make`] builds when it is looked up.
    pub fn stage_lazy(&mut self, file: &str, make: Make) {
        self.staged.insert(file.to_ascii_lowercase(), Stored::Lazy(make));
    }
    pub fn get(&self, datum: u32) -> Option<Picture> {
        self.by_datum.get(&datum)?.make()
    }
    pub fn stage(&mut self, file: &str, picture: Picture) {
        self.staged.insert(file.to_ascii_lowercase(), Stored::Raw(picture));
    }
    pub fn staged(&self, file: &str) -> Option<Picture> {
        self.staged.get(&file.to_ascii_lowercase())?.make()
    }
    /// Registers the picture staged for `file` under `datum`, without
    /// unpacking it. Whether there was one.
    pub fn register_staged(&mut self, file: &str, datum: u32) -> bool {
        let Some(p) = self.staged.get(&file.to_ascii_lowercase()).cloned() else {
            return false;
        };
        self.by_datum.insert(datum, p);
        true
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
    table.get(datum)
}

static TABLE: LazyLock<Mutex<Table>> = LazyLock::new(Mutex::default);

/// Runs `f` on the process's table.
pub fn with<T>(f: impl FnOnce(&mut Table) -> T) -> T {
    f(&mut TABLE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// [`substitute`] on the process's table.
pub fn lookup(map: &str, datum: u32, image: u16) -> Option<Picture> {
    #[cfg(feature = "gpu")]
    if (datum, image) == lobby::KEY && is_mainmenu(map) {
        return lobby::picture().cloned();
    }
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

/// [`stage`] for a picture made on lookup ([`Make`]).
pub fn stage_lazy(file: &str, make: Make) {
    with(|t| t.stage_lazy(file, make));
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
        assert_eq!(t.staged("pogo"), Some(pic(4)));
        t.clear();
        assert!(t.staged("pogo").is_none() && t.is_empty());
    }

    #[test]
    fn a_lazy_picture_is_made_on_lookup_and_moves_by_datum() {
        let p = pic(4);
        let mut t = Table::default();
        let q = p.clone();
        t.stage_lazy("Pogo", Arc::new(move || Some(q.clone())));
        assert_eq!(t.staged("pogo"), Some(p.clone()));
        assert!(t.register_staged("POGO", 0xe5));
        assert!(!t.register_staged("absent", 0xe6));
        assert_eq!(t.get(0xe5), Some(p.clone()));
        assert_eq!(substitute(&t, "mainmenu", 0xe5, 0), Some(p));
    }

    #[test]
    fn a_lazy_picture_that_does_not_make_is_none() {
        let mut t = Table::default();
        t.stage_lazy("pogo", Arc::new(|| None));
        t.register_staged("pogo", 1);
        assert_eq!(t.get(1), None);
    }
}
