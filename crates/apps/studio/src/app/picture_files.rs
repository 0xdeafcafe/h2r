//! Pictures in and out: files of other tools, a picture dropped on the
//! window, and the system's clipboard
//! (docs/apps/studio/design/picture.md).

use std::path::Path;

use bitmap_edit::{decode_picture, encode_png};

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

/// The picture in the file at `path`, and its name.
pub fn open(path: &Path) -> Result<(String, Clip), String> {
    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let bytes = hostfs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let clip = read(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((name, clip))
}

impl App {
    /// A file dropped on the window goes to the picture in front, when it is
    /// one and there is one. Answers whether it did.
    pub fn picture_drop(&mut self, path: &Path) -> bool {
        let takes = self.pixels.takes_files() && is_picture(path);
        if takes {
            self.pixels.dropped.push(path.to_path_buf());
        }
        takes
    }

    /// Copies `clip` for the other pictures and, with `system`, for other
    /// apps.
    pub fn picture_copy(&mut self, clip: Clip, system: bool) {
        if system && let Ok(png) = encode_png(clip.width, clip.height, &clip.rgba) {
            self.pixels.pasteboard = pasteboard::put(&png);
        }
        self.textures.clipboard = Some(clip);
    }

    /// What ⌘V puts on a picture: what another app copied since the last
    /// copy here, else that copy. `system` as for [`Self::picture_copy`].
    pub fn picture_copied(&self, system: bool) -> Option<Clip> {
        if system && pasteboard::count() != self.pixels.pasteboard {
            let other = pasteboard::take().and_then(|b| read(&b).ok());
            if other.is_some() {
                return other;
            }
        }
        self.textures.clipboard.clone()
    }
}

/// The macOS pasteboard's picture. AppKit is reached by name with
/// `msg_send!`, as the system menu bar is.
#[cfg(target_os = "macos")]
mod pasteboard {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Bool};
    use objc2_foundation::NSString;

    const PNG: &str = "public.png";
    const TIFF: &str = "public.tiff";
    /// `NSBitmapImageFileTypePNG`.
    const AS_PNG: usize = 4;

    fn general() -> Option<Retained<AnyObject>> {
        let class = AnyClass::get(c"NSPasteboard")?;
        // SAFETY: a class method with no arguments that answers the shared
        // pasteboard.
        unsafe { msg_send![class, generalPasteboard] }
    }

    /// How often something was copied, in any app.
    pub fn count() -> Option<isize> {
        let board = general()?;
        // SAFETY: a plain getter of an NSInteger.
        Some(unsafe { msg_send![&*board, changeCount] })
    }

    /// Copies a PNG. Answers the count after it.
    pub fn put(png: &[u8]) -> Option<isize> {
        let board = general()?;
        let class = AnyClass::get(c"NSData")?;
        // SAFETY: NSData copies the `png.len()` bytes at the pointer, which
        // `png` keeps alive for the call.
        unsafe {
            let data: Retained<AnyObject> = msg_send![class, dataWithBytes: png.as_ptr().cast::<std::ffi::c_void>(), length: png.len()];
            let _: isize = msg_send![&*board, clearContents];
            let _: Bool = msg_send![&*board, setData: &*data, forType: &*NSString::from_str(PNG)];
        }
        count()
    }

    /// The bytes of an NSData.
    fn bytes(data: &AnyObject) -> Vec<u8> {
        // SAFETY: `data` is an NSData: `bytes` points at `length` bytes for as
        // long as it lives, and they are copied here.
        unsafe {
            let len: usize = msg_send![data, length];
            let at: *const std::ffi::c_void = msg_send![data, bytes];
            if at.is_null() || len == 0 { Vec::new() } else { std::slice::from_raw_parts(at.cast::<u8>(), len).to_vec() }
        }
    }

    /// The picture that was copied last, as a PNG.
    pub fn take() -> Option<Vec<u8>> {
        let board = general()?;
        // SAFETY: each call answers an object or nil, as its header says.
        unsafe {
            let png: Option<Retained<AnyObject>> = msg_send![&*board, dataForType: &*NSString::from_str(PNG)];
            if let Some(png) = png {
                return Some(bytes(&png));
            }
            let tiff: Option<Retained<AnyObject>> = msg_send![&*board, dataForType: &*NSString::from_str(TIFF)];
            let tiff = tiff?;
            let rep: Option<Retained<AnyObject>> = msg_send![AnyClass::get(c"NSBitmapImageRep")?, imageRepWithData: &*tiff];
            let none: Retained<AnyObject> = msg_send![AnyClass::get(c"NSDictionary")?, dictionary];
            let png: Option<Retained<AnyObject>> = msg_send![&*rep?, representationUsingType: AS_PNG, properties: &*none];
            Some(bytes(&*png?))
        }
    }
}

#[cfg(windows)]
use crate::os::pasteboard;

#[cfg(not(any(target_os = "macos", windows)))]
mod pasteboard {
    pub fn count() -> Option<isize> {
        None
    }

    pub fn put(_: &[u8]) -> Option<isize> {
        None
    }

    pub fn take() -> Option<Vec<u8>> {
        None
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
