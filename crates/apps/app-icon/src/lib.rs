//! The app icons where there is no bundle to carry one.
//!
//! `h2 play` and `h2studio` run as bare executables, so macOS has no
//! `.icns` to show. [`set_dock_icon`] gives the running app the game's
//! plated Mac icon (content/app-icon); [`set_dock_icon_png`] another, as
//! the editor does with its own mark ([`ick`]).

pub mod ick;

/// The Mac icon, plate drawn in: content/app-icon's macos/AppIcon-512.png.
pub const DOCK_PNG: &[u8] = include_bytes!("../assets/AppIcon-512.png");

/// Straight RGBA8, row by row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Decodes a PNG to 8-bit RGBA: colour, grey or palette, with or without
/// alpha.
pub fn decode(bytes: &[u8]) -> Result<Rgba, String> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut r = dec.read_info().map_err(|e| e.to_string())?;
    let mut pixels = vec![0; r.output_buffer_size().ok_or("image too large")?];
    let info = r.next_frame(&mut pixels).map_err(|e| e.to_string())?;
    pixels.truncate(info.buffer_size());
    let pixels = match (info.color_type, info.bit_depth) {
        (png::ColorType::Rgba, png::BitDepth::Eight) => pixels,
        (png::ColorType::GrayscaleAlpha, png::BitDepth::Eight) => {
            pixels.chunks(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect()
        }
        (colour, depth) => {
            return Err(format!(
                "{colour:?} {depth:?}, expected 8-bit RGBA or grey with alpha"
            ));
        }
    };
    Ok(Rgba {
        width: info.width,
        height: info.height,
        pixels,
    })
}

/// Encodes straight RGBA8 as a PNG.
pub fn encode(image: &Rgba) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, image.width, image.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    w.write_image_data(&image.pixels).map_err(|e| e.to_string())?;
    w.finish().map_err(|e| e.to_string())?;
    Ok(out)
}

/// Sets the Dock (and app switcher) icon of this process to [`DOCK_PNG`].
/// Call it on the main thread once the event loop exists; elsewhere it
/// does nothing, as it does on other platforms.
pub fn set_dock_icon() {
    set_dock_icon_png(DOCK_PNG);
}

/// [`set_dock_icon`] with another icon, a PNG.
pub fn set_dock_icon_png(png: &[u8]) {
    #[cfg(target_os = "macos")]
    mac::set_dock_icon(png);
    #[cfg(not(target_os = "macos"))]
    let _ = png;
}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::{AllocAnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    pub fn set_dock_icon(png: &[u8]) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let data = NSData::with_bytes(png);
        let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else {
            return;
        };
        // SAFETY: a valid image, on the main thread.
        unsafe { NSApplication::sharedApplication(mtm).setApplicationIconImage(Some(&image)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dock_icon_is_a_512_rgba_square_with_a_clear_margin() {
        let i = decode(DOCK_PNG).unwrap();
        assert_eq!((i.width, i.height), (512, 512));
        // The plate is 824/1024 of the canvas: the corners are clear.
        assert_eq!(i.pixels[3], 0, "top-left corner");
        assert_eq!(i.pixels[i.pixels.len() - 1], 0, "bottom-right corner");
        let centre = ((256 * 512 + 256) * 4 + 3) as usize;
        assert_eq!(i.pixels[centre], 255, "an opaque plate");
    }
}
