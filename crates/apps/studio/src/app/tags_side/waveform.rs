//! A waveform as a picture, for the lists on the desktop and in the browser.

use crate::app::map_pack::Picture;

/// The peaks as bars over the centre line, in the inks its view resolved.
pub(crate) fn picture_in(peaks: &[[i16; 2]], width: u32, height: u32, back: [u8; 4], ink: [u8; 4]) -> Picture {
    let (w, h) = (width.max(1) as usize, height.max(2) as usize);
    let mut rgba = Vec::with_capacity(w * h * 4);
    for _ in 0..w * h {
        rgba.extend_from_slice(&back);
    }
    let mid = h as f32 * 0.5;
    for x in 0..w {
        let [lo, hi] = if peaks.is_empty() { [0, 0] } else { peaks[x * peaks.len() / w] };
        let top = (mid - f32::from(hi) / 32768.0 * mid).clamp(0.0, h as f32 - 1.0) as usize;
        let bottom = (mid - f32::from(lo) / 32768.0 * mid).clamp(0.0, h as f32 - 1.0) as usize;
        let centre = mid as usize;
        for y in top.min(centre)..=bottom.max(centre).min(h - 1) {
            let at = (y * w + x) * 4;
            rgba[at..at + 4].copy_from_slice(&ink);
        }
    }
    Picture { width: w as u32, height: h as u32, rgba }
}
