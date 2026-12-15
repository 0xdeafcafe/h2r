//! A material's picture: decoded from PNG or JPEG, encoded to PNG, resized
//! and fitted to the power-of-two sides a bitmap tag takes
//! (docs/apps/studio/structure-import.md, "What goes in").

use crate::scene::Picture;
use crate::{Error, Result};

/// Decodes a PNG or JPEG file's `bytes`; `name` names the picture, and the
/// error when the bytes do not decode.
pub fn decode(bytes: &[u8], name: &str) -> Result<Picture> {
    let (width, height, rgba) = content::map_list::decode_image(bytes).map_err(|e| Error::Read(format!("picture {name}: {e}")))?;
    if width == 0 || height == 0 || rgba.len() != width * height * 4 {
        return Err(Error::Read(format!("picture {name}: a {width} by {height} picture of {} bytes", rgba.len())));
    }
    Ok(Picture {
        name: name.to_owned(),
        width: width as u32,
        height: height as u32,
        rgba,
    })
}

/// Encodes `p` as an RGBA8 PNG at the `png` crate's fastest deflate with
/// every row filtered `Up`: the files are intermediates (a kept source, an
/// export), so speed counts over size.
pub fn encode_png(p: &Picture) -> Result<Vec<u8>> {
    let fail = |e: png::EncodingError| Error::Write(format!("picture {}: {e}", p.name));
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, p.width, p.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fastest);
        encoder.set_filter(png::Filter::Up);
        let mut writer = encoder.write_header().map_err(fail)?;
        writer.write_image_data(&p.rgba).map_err(fail)?;
    }
    Ok(out)
}

/// `p` at `width` by `height`: each side averaged over the source pixels
/// it covers when it shrinks, interpolated linearly when it grows.
pub fn resize(p: &Picture, width: u32, height: u32) -> Picture {
    let (width, height) = (width.max(1), height.max(1));
    if p.width == width && p.height == height {
        return p.clone();
    }
    let (sw, sh) = (p.width as usize, p.height as usize);
    let (dw, dh) = (width as usize, height as usize);
    if sw == 0 || sh == 0 || p.rgba.len() != sw * sh * 4 {
        return Picture {
            name: p.name.clone(),
            width,
            height,
            rgba: vec![0; dw * dh * 4],
        };
    }
    let wx = weights(sw, dw);
    let mut mid = vec![0f32; dw * sh * 4];
    for y in 0..sh {
        for (x, taps) in wx.iter().enumerate() {
            for &(i, weight) in taps {
                for c in 0..4 {
                    mid[(y * dw + x) * 4 + c] += f32::from(p.rgba[(y * sw + i) * 4 + c]) * weight;
                }
            }
        }
    }
    let wy = weights(sh, dh);
    let mut rgba = vec![0u8; dw * dh * 4];
    for (y, taps) in wy.iter().enumerate() {
        for x in 0..dw {
            for c in 0..4 {
                let sum: f32 = taps.iter().map(|&(j, weight)| mid[(j * dw + x) * 4 + c] * weight).sum();
                rgba[(y * dw + x) * 4 + c] = sum.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Picture {
        name: p.name.clone(),
        width,
        height,
        rgba,
    }
}

/// For each of `dst` pixels, the `(source index, weight)` taps that make
/// it from `src` pixels along one axis; a tap list sums to one.
fn weights(src: usize, dst: usize) -> Vec<Vec<(usize, f32)>> {
    let scale = src as f64 / dst as f64;
    (0..dst)
        .map(|x| {
            if dst < src {
                let (lo, hi) = (x as f64 * scale, (x + 1) as f64 * scale);
                let first = lo.floor() as usize;
                let last = (hi.ceil() as usize).min(src);
                (first..last)
                    .filter_map(|i| {
                        let overlap = hi.min((i + 1) as f64) - lo.max(i as f64);
                        (overlap > 0.0).then(|| (i, (overlap / (hi - lo)) as f32))
                    })
                    .collect()
            } else {
                let at = ((x as f64 + 0.5) * scale - 0.5).clamp(0.0, (src - 1) as f64);
                let i0 = at.floor() as usize;
                let i1 = (i0 + 1).min(src - 1);
                let t = (at - i0 as f64) as f32;
                if i0 == i1 || t == 0.0 {
                    vec![(i0, 1.0)]
                } else {
                    vec![(i0, 1.0 - t), (i1, t)]
                }
            }
        })
        .collect()
}

/// `p` with each side at the power of two nearest it (the larger on a tie),
/// held to `4..=max`; `max` is a power of two. A picture already so is
/// returned as it is.
pub fn fit(p: &Picture, max: u32) -> Picture {
    let side = |n: u32| -> u32 {
        let n = n.max(1);
        let lower = 1u32 << (31 - n.leading_zeros());
        let nearest = if lower == n || n - lower < lower * 2 - n { lower } else { lower * 2 };
        nearest.clamp(4, max.max(4))
    };
    let (width, height) = (side(p.width), side(p.height));
    if (width, height) == (p.width, p.height) {
        return p.clone();
    }
    resize(p, width, height)
}

#[cfg(test)]
#[path = "picture_tests.rs"]
mod tests;
