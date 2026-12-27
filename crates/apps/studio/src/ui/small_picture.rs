//! Pictures from files and from memory at the size a list or a card shows
//! them.

use std::path::Path;
use std::sync::Arc;

use crate::app::map_pack::Picture;

/// The most pixels a side.
const MOST: u32 = 512;

/// A PNG file as a picture for the GPU, at most 512 pixels a side.
pub(super) fn picture(path: &Path) -> Option<Arc<Picture>> {
    let (w, h, rgba) = bitmap_edit::decode_png(&std::fs::read(path).ok()?).ok()?;
    Some(Arc::new(sample(w, h, |x, y| {
        let at = ((y * w + x) * 4) as usize;
        rgba[at..at + 4].try_into().unwrap()
    })))
}

/// A `w` by `h` image read pixel by pixel as a picture at most 512 pixels
/// a side.
pub(super) fn sample(w: u32, h: u32, mut read: impl FnMut(u32, u32) -> [u8; 4]) -> Picture {
    let scale = (MOST as f32 / w.max(h) as f32).min(1.0);
    let [width, height] = [w, h].map(|v| (v as f32 * scale).round().max(1.0) as u32);
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            rgba.extend(read(x * w / width, y * h / height));
        }
    }
    Picture { width, height, rgba }
}
