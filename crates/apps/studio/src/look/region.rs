//! Qualifying one `(brush ID, role)` region of a registered painting
//! (docs/apps/studio/concepts.md, "Flow 3", "Qualify each region"), and the
//! owner's manual swatch for a shifted one ("Manual swatch").
//!
//! Everything is measured at the adherence comparison raster
//! (`adherence::compared_size`): the ID pass by nearest samples, the clay's
//! and the painting's luminance and the painting's colour by box samples.
//!
//! | Step | Rule |
//! |---|---|
//! | Mask | the pixels whose ID is the region's |
//! | Outline | mask pixels with a 4-neighbour of another ID (the frame's edge is not outline). **Supported** where that neighbour is the background or another ID whose clay luminance differs by at least [`SHADE_STEP`]: a seam between faces of one shade (two coplanar floors side by side) is not a contour a painting must show |
//! | Match | a supported pixel matches when a painting contour (`adherence`'s, the same blur, Sobel and suppression) of compatible orientation lies within `adherence::TOLERANCE` |
//! | Samples | the mask eroded by `adherence::TOLERANCE` against other IDs (not the frame's edge) |
//! | Clutter | painting contour pixels among the samples, as a share |
//!
//! A region abstains, with its reason, at the first of: not registered,
//! occluded (visible pixels under [`OCCLUDED_MIN`] of what its faces cover
//! drawn alone), tiny (under [`MIN_SAMPLES`] pixels), too little supported
//! outline ([`MIN_OUTLINE`]), no painting contour near it at all
//! (insufficient evidence), clutter over [`CLUTTER_MAX`] (texture-heavy:
//! contours everywhere are no evidence of this outline), matched under
//! [`LOCAL_MIN`] (shifted), supported under [`MIN_BOUNDARY`] of its outline (mostly unseen seams),
//! samples under [`MIN_SAMPLES`]. A high frame score never promotes a failed
//! region. These constants are [`VERSION`]: a change to any is a new
//! version. Until held-out fixtures set the local false-match rate, the owner
//! confirms each qualified region's outline before Accept.

use serde_json::{Value, json};

use super::colour::{Histogram, hex, round3};
use crate::concepts::adherence::{self, Edge};
use crate::concepts::passes::BACKGROUND;

pub const VERSION: &str = "look-local/1";
/// The clay luminance step (0..255) that makes an ID boundary a contour.
pub const SHADE_STEP: f32 = 4.0;
/// The supported outline pixels a region needs to be judged.
pub const MIN_OUTLINE: usize = 16;
/// The share of supported outline that must match.
pub const LOCAL_MIN: f32 = 0.7;
/// The share of the outline that must be supported.
pub const MIN_BOUNDARY: f32 = 0.3;
/// The pixels a region needs, before and after erosion.
pub const MIN_SAMPLES: usize = 24;
/// The share of samples that may be painting contours.
pub const CLUTTER_MAX: f32 = 0.25;
/// The share of its unoccluded cover a region must show.
pub const OCCLUDED_MIN: f32 = 0.5;

/// One painting at the comparison raster, against its passes.
pub struct Compared {
    pub w: usize,
    pub h: usize,
    pub ids: Vec<u32>,
    shade: Vec<f32>,
    grad: Vec<(f32, f32)>,
    /// The painting's colour, box-sampled.
    pub rgb: Vec<[u8; 3]>,
    edges: Vec<Edge>,
    edge_at: Vec<bool>,
    /// The painting contours' orientations at each pixel.
    grid: Vec<Vec<Option<f32>>>,
}

/// `rgba` (`w` by `h`) box-sampled to `cw` by `ch` colour.
pub fn resample_rgb(rgba: &[u8], w: u32, h: u32, cw: u32, ch: u32) -> Vec<[u8; 3]> {
    let mut out = Vec::with_capacity((cw * ch) as usize);
    for y in 0..ch {
        let (sy0, sy1) = (y * h / ch, ((y + 1) * h / ch).max(y * h / ch + 1).min(h));
        for x in 0..cw {
            let (sx0, sx1) = (x * w / cw, ((x + 1) * w / cw).max(x * w / cw + 1).min(w));
            let (mut sum, mut n) = ([0u32; 3], 0u32);
            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    let i = ((sy * w + sx) * 4) as usize;
                    for k in 0..3 {
                        sum[k] += u32::from(rgba[i + k]);
                    }
                    n += 1;
                }
            }
            out.push(sum.map(|s| (s / n.max(1)) as u8));
        }
    }
    out
}

impl Compared {
    /// The passes (`cw` by `ch`) and a registered painting (`pw` by `ph`,
    /// the same aspect) at the comparison raster.
    pub fn new(clay: &[u8], ids: &[u32], cw: u32, ch: u32, painting: &[u8], pw: u32, ph: u32) -> Compared {
        let (w, h) = adherence::compared_size(cw, ch);
        let src_ids = adherence::nearest(ids, cw, ch, w, h);
        let shade = adherence::resample_luma(clay, cw, ch, w, h);
        let paint = adherence::resample_luma(painting, pw, ph, w, h);
        let rgb = resample_rgb(painting, pw, ph, w, h);
        let (w, h) = (w as usize, h as usize);
        let grad = adherence::sobel(&shade, w, h);
        let edges = adherence::painting_edges(&paint, w, h);
        let mut edge_at = vec![false; w * h];
        let mut grid: Vec<Vec<Option<f32>>> = vec![Vec::new(); w * h];
        for &(x, y, a) in &edges {
            edge_at[y as usize * w + x as usize] = true;
            grid[y as usize * w + x as usize].push(a);
        }
        Compared { w, h, ids: src_ids, shade, grad, rgb, edges, edge_at, grid }
    }

    /// Whether a painting contour compatible with `e` lies within the
    /// tolerance (`adherence::matched`'s rule for one pixel).
    fn matches(&self, e: &Edge) -> bool {
        let t = adherence::TOLERANCE;
        let (x, y, a) = *e;
        (-t..=t).any(|dy| {
            (-t..=t).any(|dx| {
                let (nx, ny) = (x + dx, y + dy);
                nx >= 0
                    && ny >= 0
                    && (nx as usize) < self.w
                    && (ny as usize) < self.h
                    && self.grid[ny as usize * self.w + nx as usize].iter().any(|b| adherence::compatible(a, *b))
            })
        })
    }

    /// The painting's contour pixels, as a mask.
    pub fn edge_mask(&self) -> &[bool] {
        &self.edge_at
    }
}

/// What qualifying one region found.
#[derive(Clone, Debug, PartialEq)]
pub struct Local {
    /// Pixels at the comparison raster.
    pub area: usize,
    pub outline: usize,
    pub supported: usize,
    pub matched: usize,
    /// matched / supported, when there is enough outline.
    pub score: Option<f32>,
    /// supported / outline.
    pub boundary: f32,
    pub samples: usize,
    pub clutter: f32,
    /// Painting contour pixels within the tolerance of the mask.
    pub near: usize,
    /// The supported outline, each pixel matched or not: what the owner
    /// confirms.
    pub outline_px: Vec<(usize, usize, bool)>,
    pub hist: Histogram,
}

impl Local {
    pub fn json(&self) -> Value {
        json!({
            "version": VERSION,
            "area": self.area,
            "outline": self.outline,
            "supported": self.supported,
            "matched": self.matched,
            "score": self.score.map(round3),
            "boundary": round3(self.boundary),
            "samples": self.samples,
            "clutter": round3(self.clutter),
        })
    }
}

/// Measures region `id` of `c`.
pub fn measure(c: &Compared, id: u32) -> Local {
    let (w, h) = (c.w, c.h);
    let t = adherence::TOLERANCE;
    let inside = |x: i32, y: i32| x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h;
    let at = |x: i32, y: i32| c.ids[y as usize * w + x as usize];
    let (mut area, mut outline) = (0usize, 0usize);
    let mut supported: Vec<Edge> = Vec::new();
    let mut samples: Vec<usize> = Vec::new();
    let mut near = 0usize;
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let i = y as usize * w + x as usize;
            if c.ids[i] != id {
                continue;
            }
            area += 1;
            let mut edge = false;
            let mut support = false;
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (x + dx, y + dy);
                if !inside(nx, ny) {
                    continue;
                }
                let n = at(nx, ny);
                if n == id {
                    continue;
                }
                edge = true;
                let j = ny as usize * w + nx as usize;
                if n == BACKGROUND || (c.shade[i] - c.shade[j]).abs() >= SHADE_STEP {
                    support = true;
                }
            }
            if edge {
                outline += 1;
            }
            if support {
                supported.push((x, y, adherence::angle(c.grad[i])));
            }
            // Eroded against other IDs only; the frame's edge keeps samples.
            let mut interior = true;
            'n: for dy in -t..=t {
                for dx in -t..=t {
                    let (nx, ny) = (x + dx, y + dy);
                    if inside(nx, ny) && at(nx, ny) != id {
                        interior = false;
                        break 'n;
                    }
                }
            }
            if interior {
                samples.push(i);
            }
        }
    }
    // Painting contours on or within the tolerance of the mask.
    for &(x, y, _) in &c.edges {
        let hit = (-t..=t).any(|dy| (-t..=t).any(|dx| inside(x + dx, y + dy) && at(x + dx, y + dy) == id));
        if hit {
            near += 1;
        }
    }
    let matched_px: Vec<(usize, usize, bool)> = supported
        .iter()
        .map(|e| (e.0 as usize, e.1 as usize, c.matches(e)))
        .collect();
    let matched = matched_px.iter().filter(|p| p.2).count();
    let clutter_hits = samples.iter().filter(|&&i| c.edge_at[i]).count();
    let hist = Histogram::of(samples.iter().map(|&i| c.rgb[i]));
    Local {
        area,
        outline,
        supported: supported.len(),
        matched,
        score: (supported.len() >= MIN_OUTLINE).then(|| matched as f32 / supported.len() as f32),
        boundary: if outline == 0 { 0.0 } else { supported.len() as f32 / outline as f32 },
        samples: samples.len(),
        clutter: if samples.is_empty() { 0.0 } else { clutter_hits as f32 / samples.len() as f32 },
        near,
        outline_px: matched_px,
        hist,
    }
}

/// Why a measured region abstains, or `None` when it qualifies. `visible`
/// and `unoccluded` are full-resolution pixel counts.
pub fn verdict(l: &Local, visible: u64, unoccluded: u64) -> Option<String> {
    let shown = if unoccluded == 0 { 1.0 } else { visible as f32 / unoccluded as f32 };
    if shown < OCCLUDED_MIN {
        return Some(format!(
            "occluded: {:.0}% of what its faces would cover is in view (at least {:.0}%)",
            shown * 100.0,
            OCCLUDED_MIN * 100.0
        ));
    }
    if l.area < MIN_SAMPLES {
        return Some(format!("tiny: {} pixels at the comparison raster (at least {MIN_SAMPLES})", l.area));
    }
    if l.supported < MIN_OUTLINE {
        return Some(format!(
            "insufficient outline: {} supported outline pixels (at least {MIN_OUTLINE})",
            l.supported
        ));
    }
    if l.near == 0 {
        return Some("insufficient evidence: the painting shows no contour along this region".into());
    }
    if l.clutter > CLUTTER_MAX {
        return Some(format!(
            "texture-heavy: {:.0}% of its samples are painting contours (at most {:.0}%), so its outline is no evidence",
            l.clutter * 100.0,
            CLUTTER_MAX * 100.0
        ));
    }
    let score = l.score.unwrap_or(0.0);
    if score < LOCAL_MIN {
        return Some(format!(
            "shifted: {} of {} outline pixels match the painting ({:.0}%, at least {:.0}%)",
            l.matched,
            l.supported,
            score * 100.0,
            LOCAL_MIN * 100.0
        ));
    }
    if l.boundary < MIN_BOUNDARY {
        return Some(format!(
            "outline mostly unsupported: {:.0}% of it is a visible contour (at least {:.0}%)",
            l.boundary * 100.0,
            MIN_BOUNDARY * 100.0
        ));
    }
    if l.samples < MIN_SAMPLES {
        return Some(format!("too few samples after erosion: {} (at least {MIN_SAMPLES})", l.samples));
    }
    None
}

/// The comparison-raster painting with a region's supported outline drawn
/// over it (green matched, red not): the overlay the owner confirms, at the
/// actual comparison scale. RGBA8, `c.w` by `c.h`.
pub fn overlay(c: &Compared, l: &Local) -> Vec<u8> {
    let mut out: Vec<u8> = c.rgb.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect();
    for &(x, y, hit) in &l.outline_px {
        let i = (y * c.w + x) * 4;
        let rgb = if hit { [40, 220, 90] } else { [235, 50, 50] };
        out[i..i + 3].copy_from_slice(&rgb);
    }
    out
}

/// Whether the pixel centre `(x + 0.5, y + 0.5)` is inside `poly` (even-odd).
fn inside_polygon(poly: &[[f32; 2]], x: f32, y: f32) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a[1] > y) != (b[1] > y) && x < (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0] {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// The most corners a manual swatch polygon may have.
pub const MAX_CORNERS: usize = 64;

/// The colours inside a swatch polygon drawn on the painting (painting
/// pixels, `pw` by `ph` RGBA8), or why it cannot be used.
pub fn swatch_of(painting: &[u8], pw: u32, ph: u32, poly: &[[f32; 2]]) -> Result<Histogram, String> {
    if poly.len() < 3 || poly.len() > MAX_CORNERS {
        return Err(format!("a swatch polygon has 3 to {MAX_CORNERS} corners, not {}", poly.len()));
    }
    if poly.iter().any(|p| !p[0].is_finite() || !p[1].is_finite()) {
        return Err("a swatch polygon's corners are finite painting pixels".into());
    }
    let lo = |k: usize| poly.iter().map(|p| p[k]).fold(f32::INFINITY, f32::min).floor().max(0.0) as u32;
    let hi = |k: usize, n: u32| (poly.iter().map(|p| p[k]).fold(f32::NEG_INFINITY, f32::max).ceil().max(0.0) as u32).min(n);
    let mut colours = Vec::new();
    for y in lo(1)..hi(1, ph) {
        for x in lo(0)..hi(0, pw) {
            if inside_polygon(poly, x as f32 + 0.5, y as f32 + 0.5) {
                let i = ((y * pw + x) * 4) as usize;
                colours.push([painting[i], painting[i + 1], painting[i + 2]]);
            }
        }
    }
    if colours.len() < MIN_SAMPLES {
        return Err(format!(
            "the swatch polygon covers {} painting pixels (at least {MIN_SAMPLES})",
            colours.len()
        ));
    }
    Ok(Histogram::of(colours))
}

/// A region's colour summary for a report.
pub fn colour_json(h: &Histogram) -> Value {
    if h.is_empty() {
        return Value::Null;
    }
    let mut v = h.json();
    v["mean"] = json!(hex(super::colour::srgb(h.mean())));
    v
}
