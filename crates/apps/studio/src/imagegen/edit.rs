//! Prepare the provider's editable region, and enforce it on the fitted result.
use std::path::{Path, PathBuf};

use super::{EditFiles, fit::Fitted};

#[derive(Clone, Debug, PartialEq)]
pub enum EditMask {
    Png(PathBuf),
    Rects(Vec<[u32; 4]>),
    /// One byte per pixel, with 255 fully editable.
    Coverage(Vec<u8>),
    Full,
    Tile,
    Extend,
}

fn read(path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    bitmap_edit::decode_png(&bytes).map_err(|e| e.to_string())
}

fn write(path: &Path, w: u32, h: u32, pixels: &[u8]) -> Result<(), String> {
    let png = bitmap_edit::encode_png(w, h, pixels).map_err(|e| e.to_string())?;
    std::fs::write(path, png).map_err(|e| e.to_string())
}

/// Move the wrap boundaries into the middle where the provider sees both sides.
fn shift(pixels: &mut [u8], w: u32, h: u32, inverse: bool) {
    let stride = w as usize * 4;
    let (dx, dy) = if inverse {
        (w - w / 2, h - h / 2)
    } else {
        (w / 2, h / 2)
    };
    pixels.rotate_right(dy as usize * stride % pixels.len());
    for row in pixels.chunks_exact_mut(stride) {
        row.rotate_right(dx as usize * 4 % stride);
    }
}

pub fn prepare(dir: &Path, input: &Path, mask: EditMask) -> Result<EditFiles, String> {
    let (w, h, mut src) = read(input)?;
    let mut image = input.to_owned();
    let mut coverage = vec![0; src.len() / 4];
    match mask {
        EditMask::Png(path) => {
            let (mw, mh, mask) = read(&path)?;
            if (mw, mh) != (w, h) {
                return Err(format!("mask must be {w} by {h}"));
            }
            for (c, p) in coverage.iter_mut().zip(mask.chunks_exact(4)) {
                *c = 255 - p[3];
            }
        }
        EditMask::Rects(rects) => {
            for [x, y, width, height] in rects {
                if width == 0 || height == 0 || x >= w || y >= h || width > w - x || height > h - y
                {
                    return Err(format!(
                        "mask rectangle exceeds the {w} by {h} image or has no area"
                    ));
                }
                for row in coverage
                    .chunks_exact_mut(w as usize)
                    .skip(y as usize)
                    .take(height as usize)
                {
                    row[x as usize..(x + width) as usize].fill(255);
                }
            }
        }
        EditMask::Coverage(bytes) => {
            if bytes.len() != coverage.len() {
                return Err("painted mask size differs from bitmap".into());
            }
            coverage = bytes;
        }
        EditMask::Full => coverage.fill(255),
        EditMask::Tile => {
            shift(&mut src, w, h, false);
            let (cx, cy) = (w / 2, h / 2);
            for y in 0..h {
                for x in 0..w {
                    let in_band = |p: u32, c: u32, span: u32| {
                        let radius = (span / 8).max(1);
                        (c.saturating_sub(radius)..c.saturating_add(radius)).contains(&p)
                    };
                    if in_band(x, cx, w) || in_band(y, cy, h) {
                        coverage[(y * w + x) as usize] = 255;
                    }
                }
            }
            image = dir.join("offset.png");
            write(&image, w, h, &src)?;
        }
        EditMask::Extend => {
            let (iw, ih) = ((w - w.div_ceil(4)).max(1), (h - h.div_ceil(4)).max(1));
            let inner = bitmap_edit::resample(&src, w, h, iw, ih).map_err(|e| e.to_string())?;
            let (ox, oy) = ((w - iw) / 2, (h - ih) / 2);
            src.fill(0);
            coverage.fill(255);
            for y in 0..ih {
                let i = ((oy + y) * w + ox) as usize;
                let j = (y * iw) as usize;
                let len = iw as usize;
                src[4 * i..4 * (i + len)].copy_from_slice(&inner[4 * j..4 * (j + len)]);
                coverage[i..i + len].fill(0);
            }
            image = dir.join("extended.png");
            write(&image, w, h, &src)?;
        }
    }
    if coverage.iter().all(|c| *c == 0) {
        return Err("mask has no editable pixels".into());
    }
    let mut rgba = vec![255; src.len()];
    for (p, c) in rgba.chunks_exact_mut(4).zip(coverage) {
        p[3] = 255 - c;
    }
    let mask = dir.join("edit-mask.png");
    write(&mask, w, h, &rgba)?;
    Ok(EditFiles { image, mask })
}

pub(super) fn composite(fit: &mut Fitted, files: &EditFiles, tile: bool) -> Result<(), String> {
    let (w, h, base) = read(&files.image)?;
    let (mw, mh, mask) = read(&files.mask)?;
    if (w, h) != (fit.width, fit.height) || (mw, mh) != (w, h) {
        return Err("fitted picture and edit inputs differ in size".into());
    }
    for ((pixel, original), mask) in fit
        .rgba
        .chunks_exact_mut(4)
        .zip(base.chunks_exact(4))
        .zip(mask.chunks_exact(4))
    {
        let keep = u32::from(mask[3]);
        for i in 0..4 {
            pixel[i] = ((u32::from(original[i]) * keep + u32::from(pixel[i]) * (255 - keep) + 127)
                / 255) as u8;
        }
    }
    if tile {
        shift(&mut fit.rgba, w, h, true);
    }
    Ok(())
}
