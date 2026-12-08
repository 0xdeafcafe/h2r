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

/// A picture as the table keeps it: PNG-packed (lossless), 880x828 RGBA
/// being 2.8 MiB a picture and a map list holding dozens of them. A
/// picture that does not pack is kept as it is. [`Packed::unpack`] gives
/// back the exact bytes.
#[derive(Clone, Debug)]
enum Packed {
    Png { width: u32, height: u32, png: Arc<[u8]> },
    Raw(Picture),
}

impl Packed {
    fn pack(p: Picture) -> Self {
        match encode(&p) {
            Some(png) => Packed::Png { width: p.width, height: p.height, png: png.into() },
            None => Packed::Raw(p),
        }
    }

    fn unpack(&self) -> Option<Picture> {
        match self {
            Packed::Raw(p) => Some(p.clone()),
            Packed::Png { width, height, png } => {
                let mut r = png::Decoder::new(std::io::Cursor::new(&png[..])).read_info().ok()?;
                let mut buf = vec![0; r.output_buffer_size()?];
                let info = r.next_frame(&mut buf).ok()?;
                buf.truncate(info.buffer_size());
                (info.width == *width && info.height == *height)
                    .then(|| Picture { width: *width, height: *height, rgba: buf.into() })
            }
        }
    }
}

fn encode(p: &Picture) -> Option<Vec<u8>> {
    if p.rgba.len() != p.width as usize * p.height as usize * 4 || p.rgba.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, p.width, p.height);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(png::Compression::Fast);
    e.set_filter(png::Filter::Sub);
    let mut w = e.write_header().ok()?;
    w.write_image_data(&p.rgba).ok()?;
    w.finish().ok()?;
    Some(out)
}

/// The substitutes by bitmap datum (image 0), and the multiplayer
/// previews waiting for their slot's datum, by the slot's map file name.
/// Both keep their pictures packed ([`Packed`]); a lookup unpacks.
#[derive(Debug, Default)]
pub struct Table {
    by_datum: BTreeMap<u32, Packed>,
    staged: BTreeMap<String, Packed>,
}

impl Table {
    pub fn register(&mut self, datum: u32, picture: Picture) {
        self.by_datum.insert(datum, Packed::pack(picture));
    }
    pub fn get(&self, datum: u32) -> Option<Picture> {
        self.by_datum.get(&datum)?.unpack()
    }
    pub fn stage(&mut self, file: &str, picture: Picture) {
        self.staged.insert(file.to_ascii_lowercase(), Packed::pack(picture));
    }
    pub fn staged(&self, file: &str) -> Option<Picture> {
        self.staged.get(&file.to_ascii_lowercase())?.unpack()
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
        assert_eq!(t.staged("pogo"), Some(pic(4)));
        t.clear();
        assert!(t.staged("pogo").is_none() && t.is_empty());
    }

    /// A picture shaped like a 4x preview: smooth runs, some noise.
    fn busy(w: u32, h: u32) -> Picture {
        let mut rgba = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let n = (x.wrapping_mul(2654435761) ^ y.wrapping_mul(40503)) >> 13 & 7;
                rgba.extend([(x / 4) as u8, (y / 4) as u8, (n * 9) as u8, 255 - (x % 3) as u8]);
            }
        }
        Picture { width: w, height: h, rgba: rgba.into() }
    }

    #[test]
    fn a_kept_picture_comes_back_byte_identical_and_smaller() {
        let p = busy(88, 83);
        let mut t = Table::default();
        t.stage("Pogo", p.clone());
        assert_eq!(t.staged("pogo"), Some(p.clone()));
        assert!(t.register_staged("POGO", 0xe5));
        assert!(!t.register_staged("absent", 0xe6));
        assert_eq!(t.get(0xe5), Some(p.clone()));
        assert_eq!(substitute(&t, "mainmenu", 0xe5, 0), Some(p.clone()));
        let Some(Packed::Png { png, .. }) = t.staged.get("pogo") else { panic!("not packed") };
        assert!(png.len() < p.rgba.len());
    }

    #[test]
    fn a_picture_that_cannot_pack_is_kept_as_it_is() {
        let p = Picture { width: 3, height: 3, rgba: vec![1; 5].into() };
        let mut t = Table::default();
        t.register(1, p.clone());
        assert_eq!(t.get(1), Some(p));
    }
}
