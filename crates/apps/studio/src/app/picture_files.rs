//! Pictures in and out: files of other tools, a picture dropped on the
//! window, and the system's clipboard
//! (docs/apps/studio/design/picture.md).

use std::path::Path;

use bitmap_edit::{decode_picture, encode_png};
use host_shell::clipboard;

use super::App;
use super::texture_editor::Clip;

/// The files a picture is read from, by the end of their names.
pub const KINDS: [&str; 6] = ["png", "jpg", "jpeg", "tga", "psd", "dds"];

/// Whether the file at `path` is a picture's, by its name.
pub(crate) fn is_picture(path: &Path) -> bool {
    let end = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    KINDS.iter().any(|k| end.eq_ignore_ascii_case(k))
}

/// The picture of a PNG, JPG, TGA, PSD or DDS.
pub fn read(bytes: &[u8]) -> Result<Clip, String> {
    let (width, height, rgba) = if bytes.starts_with(&[0xff, 0xd8]) {
        let picture = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg).map_err(|e| e.to_string())?;
        let picture = picture.to_rgba8();
        bitmap_edit::check_size(picture.width(), picture.height()).map_err(|e| e.to_string())?;
        (picture.width(), picture.height(), picture.into_raw())
    } else {
        decode_picture(bytes).map_err(|e| e.to_string())?
    };
    Ok(Clip { width, height, rgba })
}

/// What kind of picture `bytes` are, by the marks [`read`] goes by.
pub(crate) fn format(bytes: &[u8]) -> &'static str {
    match bytes {
        [0xff, 0xd8, ..] => "JPG",
        [0x89, b'P', b'N', b'G', ..] => "PNG",
        [b'8', b'B', b'P', b'S', ..] => "PSD",
        [b'D', b'D', b'S', b' ', ..] => "DDS",
        _ => "TGA",
    }
}

/// The picture in the file at `path`, and its name.
pub fn open(path: &Path) -> Result<(String, Clip), String> {
    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let bytes = hostfs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let clip = read(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((name, clip))
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// A drop replaces the file preview or adds a reference to the visible draft.
    #[cfg(feature = "native")]
    pub(crate) fn make_picture_drop(&mut self, path: &Path) -> bool {
        use crate::app::shell::{LinkPage, Page};
        use crate::asset_maker::{Route, references::Role};

        if self.front_page() != Page::Link(LinkPage::Make) || !is_picture(path) {
            return false;
        }
        if self.maker.ui.route == Route::File {
            self.maker.ui.said = self.stage_picture(path).err().map(Err);
            return true;
        }
        if self.maker.ui.route != Route::References || self.maker.ui.picture.is_none() {
            return false;
        }
        self.maker.ui.said = self.make_picture_add_file(path, Role::Style).err().map(Err);
        true
    }

    /// Paste the bytes supplied by the system, so a marked PNG stays marked.
    /// The editor's pixel clipboard has no checked origin.
    #[cfg(feature = "native")]
    pub(crate) fn make_picture_paste(&mut self) -> Result<(), String> {
        use crate::asset_maker::references::Role;

        host_shell::can(host_shell::Offer::CopyPicture)
            .map_err(|_| "This system does not offer a picture clipboard".to_owned())?;
        if clipboard::count() == self.pixels.pasteboard {
            return Err("Use the open picture or choose it from the Library".to_owned());
        }
        let png = clipboard::take().ok_or("Copy a picture first")?;
        self.make_picture_add_bytes("Clipboard picture", &png, Role::Style)
    }

    /// A file dropped on the window goes to the picture in front, when it is
    /// one and there is one. Answers whether it did.
    pub fn picture_drop(&mut self, path: &Path) -> bool {
        if !is_picture(path) {
            return false;
        }
        if self.controls_drop_file(path) {
            return true;
        }
        let takes = self.pixels.takes_files();
        if takes {
            self.pixels.dropped.push(path.to_path_buf());
        }
        takes
    }

    /// Copies `clip` for the other pictures and, with `system`, for other
    /// apps.
    pub fn picture_copy(&mut self, clip: Clip, system: bool) {
        if system && let Ok(png) = encode_png(clip.width, clip.height, &clip.rgba) {
            self.pixels.pasteboard = clipboard::put(&png);
        }
        self.textures.clipboard = Some(clip);
    }

    /// What ⌘V puts on a picture: what another app copied since the last
    /// copy here, else that copy. `system` as for [`Self::picture_copy`].
    pub fn picture_copied(&self, system: bool) -> Option<Clip> {
        if system && clipboard::count() != self.pixels.pasteboard {
            let other = clipboard::take().and_then(|b| read(&b).ok());
            if other.is_some() {
                return other;
            }
        }
        self.textures.clipboard.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_jpg_and_a_png_are_read_by_what_is_in_them() {
        let grey = [90u8; 3 * 4 * 4];
        let mut jpg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpg).encode(&grey, 4, 4, image::ExtendedColorType::Rgb8).unwrap();
        let clip = read(&jpg).unwrap();
        assert_eq!((clip.width, clip.height, clip.rgba.len()), (4, 4, 64));
        assert!(clip.rgba.chunks_exact(4).all(|p| p[0].abs_diff(90) < 4 && p[3] == 255));
        let png = encode_png(1, 1, &[1, 2, 3, 4]).unwrap();
        assert_eq!(read(&png).unwrap().rgba, [1, 2, 3, 4]);
        assert!(read(b"not one").is_err());
    }

    #[test]
    fn a_drop_goes_to_a_picture_only_while_one_is_in_front() {
        let mut app = App::new();
        let png = Path::new("/tmp/moss.TGA");
        assert!(!app.picture_drop(png));
        app.pixels.take_files();
        app.pixels.begin_frame();
        assert!(app.picture_drop(png) && !app.picture_drop(Path::new("/tmp/moss.wav")));
        assert_eq!(app.pixels.dropped.len(), 1);
        app.pixels.begin_frame();
        assert!(!app.picture_drop(png), "it is behind something");
    }

    #[test]
    fn what_was_copied_here_is_put_down_here() {
        let mut app = App::new();
        assert_eq!(app.picture_copied(false), None);
        let clip = Clip { width: 1, height: 1, rgba: vec![9; 4] };
        app.picture_copy(clip.clone(), false);
        assert_eq!(app.picture_copied(false), Some(clip));
    }
}
