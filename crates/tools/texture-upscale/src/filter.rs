//! One bitmap image at a time. An animation's images come separately. A sheet's
//! rectangles are isolated both for the large image and for every mip.
use anyhow::{Result, ensure};

use crate::{Kind, Source};

mod cube;
#[cfg(test)]
mod tests;

/// Padded, straight RGBA8 in, straight RGBA8 out. The model handles its own tiles.
pub type Network<'a> = dyn FnMut(&[u8], u32, u32, u32) -> Result<Vec<u8>> + 'a;

type Rect = [u32; 4]; // x, y, width, height
type Pixel = [f32; 4];

fn validate(src: &Source, scale: u32) -> Result<()> {
    ensure!(matches!(scale, 2 | 4), "Choose 2x or 4x");
    ensure!(
        src.kind != Kind::Skip,
        "This picture must stay at its own size"
    );
    ensure!(
        !src.cube || (src.sprites.is_empty() && src.width == src.height),
        "Invalid cube map"
    );
    // Bound a single image, including all six faces, before arithmetic on sizes.
    ensure!(
        (1..=8192 / scale).contains(&src.width) && (1..=8192 / scale).contains(&src.height),
        "The enlarged picture must fit in 8192 by 8192 pixels"
    );
    ensure!(
        src.width * src.height * scale * scale * if src.cube { 6 } else { 1 } <= 64 * 1024 * 1024,
        "Too many pixels in one picture"
    );
    Ok(())
}

fn offset(w: u32, x: u32, y: u32) -> usize {
    ((y * w + x) * 4) as usize
}

/// Project the outer limits outwards. When two sprites need the same texel,
/// no smaller mip can show them separately.
fn regions(src: &Source, w: u32, h: u32) -> Result<Option<Vec<Rect>>> {
    if src.sprites.is_empty() {
        return Ok(Some(vec![[0, 0, w, h]]));
    }
    let mut out: Vec<Rect> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for &[x, y, sx, sy] in &src.sprites {
        ensure!(
            x < src.width
                && y < src.height
                && (1..=src.width - x).contains(&sx)
                && (1..=src.height - y).contains(&sy),
            "Sprite outside the picture"
        );
        if !seen.insert([x, y, sx, sy]) {
            continue; // An animation can hold one frame for several steps.
        }
        let left = x * w / src.width;
        let top = y * h / src.height;
        let right = ((x + sx) * w).div_ceil(src.width);
        let bottom = ((y + sy) * h).div_ceil(src.height);
        if out
            .iter()
            .any(|&[a, b, c, d]| a < right && b < bottom && left < a + c && top < b + d)
        {
            return Ok(None);
        }
        out.push([left, top, right - left, bottom - top]);
    }
    Ok(Some(out))
}

/// Include the model in a cache key only where some face or sprite uses it.
pub fn uses_model(src: &Source, faces: &[Vec<u8>]) -> bool {
    if src.kind != Kind::Cutout {
        return src.kind == Kind::Colour;
    }
    if validate(src, 2).is_err()
        || faces
            .iter()
            .any(|f| f.len() != (src.width * src.height * 4) as usize)
    {
        return false;
    }
    let Ok(Some(rects)) = regions(src, src.width, src.height) else {
        return false;
    };
    (0..faces.len()).any(|face| {
        rects.iter().any(|&rect| {
            Input {
                src,
                faces,
                face,
                rect,
            }
            .opaque()
        })
    })
}

pub fn process(
    src: &Source,
    faces: &[Vec<u8>],
    scale: u32,
    mut network: Option<&mut Network<'_>>,
) -> Result<Vec<Vec<Vec<u8>>>> {
    validate(src, scale)?;
    ensure!(
        faces.len() == if src.cube { 6 } else { 1 },
        "Missing picture faces"
    );
    ensure!(
        faces
            .iter()
            .all(|face| face.len() == (src.width * src.height * 4) as usize),
        "Invalid picture size"
    );
    let mut rects =
        regions(src, src.width, src.height)?.ok_or_else(|| anyhow::anyhow!("Sprites overlap"))?;
    let (mut w, mut h) = (src.width * scale, src.height * scale);
    let mut binary = Vec::with_capacity(faces.len());
    let mut chains = vec![Vec::new(); faces.len()];
    let mut level = Vec::with_capacity(faces.len());
    for face in 0..faces.len() {
        let mut cutouts = Vec::with_capacity(rects.len());
        let mut pixels = vec![0; (w * h * 4) as usize];
        for &rect in &rects {
            let input = Input {
                src,
                faces,
                face,
                rect,
            };
            cutouts.push(src.kind == Kind::Cutout && input.every_alpha(|a| a == 0 || a == 255));
            let target = rect.map(|v| v * scale);
            let opaque = network.is_some()
                && matches!(src.kind, Kind::Colour | Kind::Cutout)
                && input.opaque();
            if let Some(run) = network
                .as_deref_mut()
                .filter(|_| opaque || src.kind == Kind::Colour)
            {
                if !opaque {
                    // Shine or team colour must stay separate from the model.
                    input.cubic(scale, &mut pixels);
                }
                input.infer(scale, run, &mut pixels, opaque)?;
            } else {
                input.cubic(scale, &mut pixels);
            }
            if has_coverage(src.kind) {
                bleed(&mut pixels, w, target, src.wrap && src.sprites.is_empty());
            }
        }
        level.push(pixels);
        binary.push(cutouts);
    }
    rects = rects.into_iter().map(|r| r.map(|v| v * scale)).collect();
    loop {
        if src.cube {
            cube::join(src.kind, &mut level, w);
        }
        for (chain, pixels) in chains.iter_mut().zip(level) {
            chain.push(pixels);
        }
        if w == 1 && h == 1 {
            break;
        }
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let Some(next) = regions(src, nw, nh)? else {
            break;
        };
        level = Vec::with_capacity(faces.len());
        for (chain, cutouts) in chains.iter().zip(&binary) {
            let mut mip = vec![0; (nw * nh * 4) as usize];
            for ((&before, &after), &cutout) in rects.iter().zip(&next).zip(cutouts) {
                reduce(
                    src.kind,
                    cutout,
                    (chain.last().unwrap(), w, before),
                    (&mut mip, nw, after),
                );
                if has_coverage(src.kind) {
                    bleed(&mut mip, nw, after, src.wrap && src.sprites.is_empty());
                }
            }
            level.push(mip);
        }
        rects = next;
        (w, h) = (nw, nh);
    }
    Ok(chains)
}

fn has_coverage(kind: Kind) -> bool {
    matches!(kind, Kind::Cutout | Kind::Hud | Kind::Font | Kind::Menu)
}

/// The working colour space is linear light, weighted by alpha only where
/// it represents coverage (see Studio's Alpha::guess). Normals
/// are XYZ in the biased RGB the renderer sees after palette expansion. The
/// fourth channel on data textures is independent, even when it is zero.
fn unpack(kind: Kind, p: &[u8]) -> Pixel {
    let a = p[3] as f32 / 255.0;
    let [r, g, b] = [p[0], p[1], p[2]].map(|v| match kind {
        Kind::Mask => v as f32 / 255.0,
        Kind::Normal => v as f32 / 127.5 - 1.0,
        Kind::Colour => linear(v),
        _ => linear(v) * a,
    });
    [r, g, b, a]
}

fn linear(v: u8) -> f32 {
    static TABLE: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        std::array::from_fn(|i| {
            let n = i as f32 / 255.0;
            if n <= 0.04045 {
                n / 12.92
            } else {
                ((n + 0.055) / 1.055).powf(2.4)
            }
        })
    })[v as usize]
}

fn pack(kind: Kind, [x, y, z, a]: Pixel) -> [u8; 4] {
    let rgb = [x, y, z];
    let cover = if has_coverage(kind) { a } else { 1.0 };
    let [r, g, b] = match kind {
        Kind::Mask => rgb,
        Kind::Normal => {
            let length = (x * x + y * y + z * z).sqrt();
            if length < 0.01 {
                [0.5, 0.5, 1.0]
            } else {
                rgb.map(|v| 0.5 + 0.5 * v / length)
            }
        }
        _ if cover < 0.5 / 255.0 => [0.0; 3],
        _ => rgb.map(|v| {
            let l = (v / cover).clamp(0.0, 1.0);
            if l <= 0.0031308 {
                12.92 * l
            } else {
                1.055 * l.powf(1.0 / 2.4) - 0.055
            }
        }),
    };
    [r, g, b, a].map(|v| (v * 255.0).round() as u8)
}

fn add(sum: &mut Pixel, p: Pixel, weight: f32) {
    for k in 0..4 {
        sum[k] += p[k] * weight;
    }
}

struct Input<'a> {
    src: &'a Source,
    faces: &'a [Vec<u8>],
    face: usize,
    rect: Rect,
}

impl Input<'_> {
    fn opaque(&self) -> bool {
        self.every_alpha(|a| a == 255)
    }

    fn every_alpha(&self, test: impl Fn(u8) -> bool) -> bool {
        let [x, y, w, h] = self.rect;
        (y..y + h).all(|row| {
            let begin = offset(self.src.width, x, row);
            self.faces[self.face][begin..begin + w as usize * 4]
                .chunks_exact(4)
                .all(|p| test(p[3]))
        })
    }

    fn sample(&self, x: i32, y: i32) -> &[u8] {
        let [left, top, w, h] = self.rect;
        let (face, x, y) = if self.src.cube {
            cube::neighbour(self.face, x, y, w)
        } else if self.src.wrap && self.src.sprites.is_empty() {
            (
                self.face,
                x.rem_euclid(w as i32) as u32,
                y.rem_euclid(h as i32) as u32,
            )
        } else {
            (
                self.face,
                x.clamp(0, w as i32 - 1) as u32,
                y.clamp(0, h as i32 - 1) as u32,
            )
        };
        let i = offset(self.src.width, x + left, y + top);
        &self.faces[face][i..i + 4]
    }

    fn infer(&self, scale: u32, run: &mut Network<'_>, out: &mut [u8], opaque: bool) -> Result<()> {
        // Keep the entire receptive field on the image, including when a
        // small repeating tile fits several times in the border.
        use texture_upscale_wire::BORDER as PAD;
        let [left, top, w, h] = self.rect;
        let (pw, ph) = (w + 2 * PAD, h + 2 * PAD);
        let mut padded = Vec::with_capacity((pw * ph * 4) as usize);
        for y in 0..ph {
            for x in 0..pw {
                padded.extend_from_slice(self.sample(x as i32 - PAD as i32, y as i32 - PAD as i32));
            }
        }
        let result = run(&padded, pw, ph, scale)?;
        ensure!(
            result.len() == (pw * ph * scale * scale * 4) as usize,
            "Wrong model output size"
        );
        let pitch = (w * scale * 4) as usize;
        for row in 0..h * scale {
            let first = offset(pw * scale, PAD * scale, PAD * scale + row);
            let dst = offset(self.src.width * scale, left * scale, top * scale + row);
            for (p, rgb) in out[dst..dst + pitch]
                .chunks_exact_mut(4)
                .zip(result[first..first + pitch].chunks_exact(4))
            {
                p[..3].copy_from_slice(&rgb[..3]);
                if opaque {
                    p[3] = 255;
                }
            }
        }
        Ok(())
    }

    fn cubic(&self, scale: u32, out: &mut [u8]) {
        let [left, top, w, h] = self.rect;
        let width = w * scale;
        let xs: Vec<_> = (0..width).map(|x| taps(x, scale)).collect();
        // Keep just the four rows needed by this vertical filter.
        let mut rows = vec![[0.0; 4]; width as usize * 4];
        let index = |y: i32, x: usize| y.rem_euclid(4) as usize * width as usize + x;
        let mut filled = -3;
        for y in 0..h * scale {
            let (start, wy) = taps(y, scale);
            while filled < start + 3 {
                filled += 1;
                for (i, &(x, wx)) in xs.iter().enumerate() {
                    let mut sum = [0.0; 4];
                    for (n, weight) in wx.into_iter().enumerate() {
                        add(
                            &mut sum,
                            unpack(self.src.kind, self.sample(x + n as i32, filled)),
                            weight,
                        );
                    }
                    rows[index(filled, i)] = sum;
                }
            }
            for x in 0..width {
                let mut sum = [0.0; 4];
                for (n, weight) in wy.into_iter().enumerate() {
                    add(&mut sum, rows[index(start + n as i32, x as usize)], weight);
                }
                let dst = offset(self.src.width * scale, left * scale + x, top * scale + y);
                out[dst..dst + 4].copy_from_slice(&pack(self.src.kind, sum));
            }
        }
    }
}

/// Keys cubic at pixel centres. The negative lobes sharpen the reconstruction.
fn taps(i: u32, scale: u32) -> (i32, [f32; 4]) {
    let s = (i as f32 + 0.5) / scale as f32 - 0.5;
    let t = s - s.floor();
    let q = 1.0 - t;
    let a = -0.65 * t * q * q;
    let d = -0.65 * q * t * t;
    (
        s.floor() as i32 - 1,
        [
            a,
            q * q * (1.0 + 2.0 * t) - d,
            t * t * (1.0 + 2.0 * q) - a,
            d,
        ],
    )
}

/// Supply the hidden RGB a bilinear sampler reads just outside a silhouette.
/// Only pixels of positive coverage donate, so the order does not matter.
fn bleed(pixels: &mut [u8], width: u32, [x, y, w, h]: Rect, wrap: bool) {
    for v in 0..h {
        for u in 0..w {
            let at = offset(width, x + u, y + v);
            if pixels[at + 3] != 0 {
                continue;
            }
            let mut best = at;
            for dy in [-1, 0, 1] {
                for dx in [-1, 0, 1] {
                    let ix = u as i32 + dx;
                    let iy = v as i32 + dy;
                    if !wrap && !(ix >= 0 && ix < w as i32 && iy >= 0 && iy < h as i32) {
                        continue;
                    }
                    let n = offset(
                        width,
                        x + ix.rem_euclid(w as i32) as u32,
                        y + iy.rem_euclid(h as i32) as u32,
                    );
                    if pixels[n + 3] > pixels[best + 3] {
                        best = n;
                    }
                }
            }
            pixels.copy_within(best..best + 3, at);
        }
    }
}

/// Area resampling, including odd widths and heights. The integer intervals
/// span the exact source footprint of each destination pixel.
fn reduce(
    kind: Kind,
    cutout: bool,
    (old, width, [x, y, w, h]): (&[u8], u32, Rect),
    (out, pitch, [dx, dy, dw, dh]): (&mut [u8], u32, Rect),
) {
    let mut coverage = 0u64;
    let mut histogram = [0u32; 256];
    for v in 0..dh {
        let (top, bottom) = (v * h, (v + 1) * h);
        for u in 0..dw {
            let (left, right) = (u * w, (u + 1) * w);
            let mut sum = [0.0; 4];
            for j in top / dh..bottom.div_ceil(dh) {
                let b = bottom.min((j + 1) * dh) - top.max(j * dh);
                for i in left / dw..right.div_ceil(dw) {
                    let a = right.min((i + 1) * dw) - left.max(i * dw);
                    let at = offset(width, x + i, y + j);
                    let weight = a * b;
                    add(
                        &mut sum,
                        unpack(kind, &old[at..at + 4]),
                        weight as f32 / (w * h) as f32,
                    );
                    if cutout && old[at + 3] >= 128 {
                        coverage += weight as u64;
                    }
                }
            }
            let dst = offset(pitch, dx + u, dy + v);
            let p = pack(kind, sum);
            out[dst..dst + 4].copy_from_slice(&p);
            if cutout {
                histogram[p[3] as usize] += 1;
            }
        }
    }
    if cutout {
        // Apply only to binary cut-outs. Smoke and other translucent
        // pictures keep their area averages.
        // Keep the area passing a half-alpha test as close as possible.
        // Ties prefer the smallest change. Keep clear and solid pixels exact.
        let target = (coverage + (w * h / 2) as u64) / (w * h) as u64;
        let mut above = 0u64;
        let mut best = (u64::MAX, 0, 128);
        for t in (1..=255usize).rev() {
            above += histogram[t] as u64;
            best = best.min((above.abs_diff(target), t.abs_diff(128), t));
        }
        let cut = best.2;
        if cut != 128 {
            for j in dy..dy + dh {
                for i in dx..dx + dw {
                    let p = &mut out[offset(pitch, i, j) + 3];
                    let a = *p as usize;
                    *p = if a < cut {
                        (128 * a / cut) as u8
                    } else if a == 255 {
                        255
                    } else {
                        (128 + 127 * (a - cut) / (255 - cut)) as u8
                    };
                }
            }
        }
    }
}

/// Compare a box reduction to the source, independently per channel, face
/// and sprite. Invisible colour has no say, but alpha always does. Reject
/// concentrated damage too, even on a generally faithful large picture.
pub fn check(src: &Source, original: &[u8], scaled: &[u8], scale: u32) -> Result<()> {
    validate(src, scale)?;
    ensure!(
        original.len() == (src.width * src.height * 4) as usize
            && scaled.len() == original.len() * (scale * scale) as usize,
        "Wrong size for picture check"
    );
    let rects =
        regions(src, src.width, src.height)?.ok_or_else(|| anyhow::anyhow!("Sprites overlap"))?;
    let coverage = has_coverage(src.kind);
    let sample = |p: &[u8], k: usize| {
        let n = p[k] as u32;
        if coverage && k < 3 {
            (n * p[3] as u32 + 127) / 255
        } else {
            n
        }
    };
    let area = scale * scale;
    for [left, top, w, h] in rects {
        let mut total = [0u64; 4];
        for y in (top..top + h).step_by(16) {
            for x in (left..left + w).step_by(16) {
                let (tw, th) = (16.min(left + w - x), 16.min(top + h - y));
                let mut tile = [0u32; 4];
                for v in y..y + th {
                    for u in x..x + tw {
                        let mut sum = [0u32; 4];
                        for j in v * scale..(v + 1) * scale {
                            let at = offset(src.width * scale, u * scale, j);
                            for p in scaled[at..at + 4 * scale as usize].chunks_exact(4) {
                                for k in 0..4 {
                                    sum[k] += sample(p, k);
                                }
                            }
                        }
                        let at = offset(src.width, u, v);
                        for k in 0..4 {
                            let n = sample(&original[at..at + 4], k);
                            tile[k] += n.abs_diff((sum[k] + area / 2) / area);
                        }
                    }
                }
                for k in 0..4 {
                    ensure!(
                        tile[k] <= 56 * tw * th,
                        "Too much change near ({x}, {y}) in channel {k}"
                    );
                    total[k] += tile[k] as u64;
                }
            }
        }
        for (k, change) in total.iter().enumerate() {
            ensure!(
                *change <= 24 * (w * h) as u64,
                "Too much change in channel {k} at ({left}, {top})"
            );
        }
    }
    Ok(())
}
