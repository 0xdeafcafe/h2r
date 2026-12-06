//! Adherence: how far a painting keeps the clay's composition
//! (docs/apps/studio/concepts.md, "Flow 3", "Score adherence").
//!
//! | Step | Rule |
//! |---|---|
//! | Register | The painting's aspect must equal the clay's (within [`ASPECT_TOLERANCE`]); it is then resized once, uniformly, to the comparison raster. Any other painting is unregistered and has no score |
//! | Source contours | Where the ID pass changes between neighbours (a brush or role boundary), at the comparison raster |
//! | Painting contours | Luminance after a 3×3 box blur, Sobel magnitude at least [`EDGE`], kept where it is the largest along its gradient (non-maximum suppression) |
//! | Match | A contour pixel matches when the other set has one within [`TOLERANCE`] pixels whose orientation is within [`ANGLE_DEG`] (an edge between faces of equal shade has no orientation and matches any) |
//! | Score | matched/source and matched/painting fractions and their harmonic mean. Either set empty: insufficient evidence, no score |
//!
//! Texture and light can still fool the score: it is reported beside the
//! painting, never a gate. [`VERSION`] names these constants; a change to any
//! is a new version.

use serde_json::{Value, json};

pub const VERSION: &str = "adherence/1";
/// The comparison raster's width, pixels (its height keeps the clay's aspect).
pub const SIDE: u32 = 256;
pub const TOLERANCE: i32 = 2;
pub const ANGLE_DEG: f32 = 30.0;
/// The Sobel magnitude a painting contour needs, on 0..255 luminance.
pub const EDGE: f32 = 48.0;
pub const ASPECT_TOLERANCE: f32 = 0.01;

/// What [`score`] found.
#[derive(Clone, Debug, PartialEq)]
pub struct Score {
    pub registered: bool,
    /// Why there is no score, when there is none.
    pub why: Option<String>,
    /// The painting's size and the comparison raster's.
    pub painting: (u32, u32),
    pub compared: (u32, u32),
    pub source_edges: usize,
    pub painting_edges: usize,
    pub source_matched: f32,
    pub painting_matched: f32,
    pub score: Option<f32>,
}

impl Score {
    pub fn json(&self) -> Value {
        json!({
            "version": VERSION,
            "registered": self.registered,
            "why": self.why,
            "painting": [self.painting.0, self.painting.1],
            "compared": [self.compared.0, self.compared.1],
            "source_edges": self.source_edges,
            "painting_edges": self.painting_edges,
            "source_matched": self.source_matched,
            "painting_matched": self.painting_matched,
            "score": self.score,
        })
    }
}

pub(crate) fn luma(p: &[u8]) -> f32 {
    0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2])
}

/// `rgba` (`w` by `h`) box-sampled to `cw` by `ch` luminance.
pub(crate) fn resample_luma(rgba: &[u8], w: u32, h: u32, cw: u32, ch: u32) -> Vec<f32> {
    let mut out = vec![0.0; (cw * ch) as usize];
    for y in 0..ch {
        let (sy0, sy1) = (y * h / ch, ((y + 1) * h / ch).max(y * h / ch + 1).min(h));
        for x in 0..cw {
            let (sx0, sx1) = (x * w / cw, ((x + 1) * w / cw).max(x * w / cw + 1).min(w));
            let (mut sum, mut n) = (0.0, 0.0);
            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    let i = ((sy * w + sx) * 4) as usize;
                    sum += luma(&rgba[i..i + 4]);
                    n += 1.0;
                }
            }
            out[(y * cw + x) as usize] = if n > 0.0 { sum / n } else { 0.0 };
        }
    }
    out
}

/// Nearest samples of `v` (`w` by `h`) at `cw` by `ch`.
pub(crate) fn nearest<T: Copy>(v: &[T], w: u32, h: u32, cw: u32, ch: u32) -> Vec<T> {
    let mut out = Vec::with_capacity((cw * ch) as usize);
    for y in 0..ch {
        let sy = ((y as f32 + 0.5) * h as f32 / ch as f32) as u32;
        for x in 0..cw {
            let sx = ((x as f32 + 0.5) * w as f32 / cw as f32) as u32;
            out.push(v[(sy.min(h - 1) * w + sx.min(w - 1)) as usize]);
        }
    }
    out
}

fn blur(l: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut out = vec![0.0; w * h];
    for y in 0..h {
        for x in 0..w {
            let (mut s, mut n) = (0.0, 0.0);
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let (sx, sy) = (x as i32 + dx, y as i32 + dy);
                    if sx >= 0 && sy >= 0 && (sx as usize) < w && (sy as usize) < h {
                        s += l[sy as usize * w + sx as usize];
                        n += 1.0;
                    }
                }
            }
            out[y * w + x] = s / n;
        }
    }
    out
}

/// Sobel gradient (gx, gy) at each pixel; zero on the border.
pub(crate) fn sobel(l: &[f32], w: usize, h: usize) -> Vec<(f32, f32)> {
    let mut g = vec![(0.0, 0.0); w * h];
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let at = |dx: i32, dy: i32| l[(y as i32 + dy) as usize * w + (x as i32 + dx) as usize];
            let gx = at(1, -1) + 2.0 * at(1, 0) + at(1, 1) - at(-1, -1) - 2.0 * at(-1, 0) - at(-1, 1);
            let gy = at(-1, 1) + 2.0 * at(0, 1) + at(1, 1) - at(-1, -1) - 2.0 * at(0, -1) - at(1, -1);
            g[y * w + x] = (gx, gy);
        }
    }
    g
}

/// An edge pixel: where it is, and its gradient angle in degrees (0..180),
/// `None` when it has none.
pub(crate) type Edge = (i32, i32, Option<f32>);

pub(crate) fn angle(g: (f32, f32)) -> Option<f32> {
    let m = (g.0 * g.0 + g.1 * g.1).sqrt();
    (m > 1.0).then(|| g.1.atan2(g.0).to_degrees().rem_euclid(180.0))
}

pub(crate) fn painting_edges(l: &[f32], w: usize, h: usize) -> Vec<Edge> {
    let b = blur(l, w, h);
    let g = sobel(&b, w, h);
    let mag = |x: i32, y: i32| {
        if x < 0 || y < 0 || x as usize >= w || y as usize >= h {
            return 0.0;
        }
        let (gx, gy) = g[y as usize * w + x as usize];
        (gx * gx + gy * gy).sqrt()
    };
    let mut out = Vec::new();
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let m = mag(x, y);
            if m < EDGE {
                continue;
            }
            let (gx, gy) = g[y as usize * w + x as usize];
            // Step along the gradient's dominant axis.
            let (sx, sy) = if gx.abs() >= gy.abs() { (1, 0) } else { (0, 1) };
            if m < mag(x - sx, y - sy) || m < mag(x + sx, y + sy) {
                continue;
            }
            out.push((x, y, angle((gx, gy))));
        }
    }
    out
}

fn source_edges(ids: &[u32], shade: &[f32], w: usize, h: usize) -> Vec<Edge> {
    let g = sobel(shade, w, h);
    let mut out = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let id = ids[y * w + x];
            let right = x + 1 < w && ids[y * w + x + 1] != id;
            let down = y + 1 < h && ids[(y + 1) * w + x] != id;
            if right || down {
                out.push((x as i32, y as i32, angle(g[y * w + x])));
            }
        }
    }
    out
}

pub(crate) fn compatible(a: Option<f32>, b: Option<f32>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => {
            let d = (a - b).abs() % 180.0;
            d.min(180.0 - d) <= ANGLE_DEG
        }
        _ => true,
    }
}

/// How many of `from` have a compatible pixel of `to` within the tolerance.
pub(crate) fn matched(from: &[Edge], to: &[Edge], w: usize, h: usize) -> usize {
    let mut grid: Vec<Vec<Option<f32>>> = vec![Vec::new(); w * h];
    for &(x, y, a) in to {
        grid[y as usize * w + x as usize].push(a);
    }
    from.iter()
        .filter(|&&(x, y, a)| {
            (-TOLERANCE..=TOLERANCE).any(|dy| {
                (-TOLERANCE..=TOLERANCE).any(|dx| {
                    let (nx, ny) = (x + dx, y + dy);
                    nx >= 0
                        && ny >= 0
                        && (nx as usize) < w
                        && (ny as usize) < h
                        && grid[ny as usize * w + nx as usize].iter().any(|b| compatible(a, *b))
                })
            })
        })
        .count()
}

/// The comparison raster for a clay of `w` by `h`.
pub fn compared_size(w: u32, h: u32) -> (u32, u32) {
    let cw = SIDE.min(w).max(1);
    let ch = ((cw as f32 * h as f32 / w.max(1) as f32).round() as u32).max(1);
    (cw, ch)
}

/// The adherence of `painting` (`pw` by `ph` RGBA8) to the clay pass
/// (`clay`, `cw` by `ch` RGBA8) and its ID pass (`ids`).
pub fn score(clay: &[u8], ids: &[u32], cw: u32, ch: u32, painting: &[u8], pw: u32, ph: u32) -> Score {
    let compared = compared_size(cw, ch);
    let mut s = Score {
        registered: false,
        why: None,
        painting: (pw, ph),
        compared,
        source_edges: 0,
        painting_edges: 0,
        source_matched: 0.0,
        painting_matched: 0.0,
        score: None,
    };
    let (a, b) = (cw as f32 / ch as f32, pw as f32 / ph.max(1) as f32);
    if pw == 0 || ph == 0 || ((a - b) / a).abs() > ASPECT_TOLERANCE {
        s.why = Some(format!(
            "not registered: the painting is {pw}x{ph}, the clay {cw}x{ch}; another aspect (a crop or a letterbox) is not sampled"
        ));
        return s;
    }
    s.registered = true;
    let (w, h) = compared;
    let src_ids = nearest(ids, cw, ch, w, h);
    let shade = resample_luma(clay, cw, ch, w, h);
    let paint = resample_luma(painting, pw, ph, w, h);
    let (w, h) = (w as usize, h as usize);
    let src = source_edges(&src_ids, &shade, w, h);
    let dst = painting_edges(&paint, w, h);
    s.source_edges = src.len();
    s.painting_edges = dst.len();
    if src.is_empty() || dst.is_empty() {
        s.why = Some("insufficient evidence: no contours in the clay or the painting".into());
        return s;
    }
    let fs = matched(&src, &dst, w, h) as f32 / src.len() as f32;
    let fp = matched(&dst, &src, w, h) as f32 / dst.len() as f32;
    s.source_matched = fs;
    s.painting_matched = fp;
    s.score = Some(if fs + fp > 0.0 { 2.0 * fs * fp / (fs + fp) } else { 0.0 });
    s
}
