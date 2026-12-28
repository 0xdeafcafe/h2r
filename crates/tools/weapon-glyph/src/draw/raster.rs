//! A weapon drawn side-on into layers, and the layers into a glyph
//! ([`super`]).
use crate::{BRIGHT, FILL, Glyph, LEVELS, LINE};

use super::{Error, Result, View, Weapon, dot, scale};

/// Samples per glyph pixel, each way.
const SS: usize = 8;

/// Box area, when even the largest supersampled layer could fit in a Vec.
pub(super) fn checked_icon_area(width: usize, height: usize) -> Option<usize> {
    let max = isize::MAX as usize / (SS * SS * size_of::<[f32; 3]>());
    width.checked_mul(height).filter(|len| (1..=max).contains(len))
}

/// A depth step bigger than this share of the weapon's longest side is a
/// silhouette edge of a part in front of another (bright). Retail's glyphs
/// draw such steps and part seams densely.
const DEPTH_STEP: f32 = 0.0025;
/// Normals further apart than this cosine are a crease.
const CREASE_COS: f32 = 0.92;

/// The layers at `SS` times the glyph's size.
pub struct Shot {
    /// Glyph width in pixels.
    pub w: usize,
    /// Glyph height in pixels.
    pub h: usize,
    /// The model's size across, in model units.
    pub eu: f32,
    /// The model's size up, in model units.
    pub ev: f32,
    gw: usize,
    mask: Vec<bool>,
    outline: Vec<bool>,
    crease: Vec<bool>,
    depth_edge: Vec<bool>,
}

/// Dilate by Chebyshev radius `r`, two box passes over prefix sums.
fn dilate(src: &[bool], w: usize, h: usize, r: usize) -> Vec<bool> {
    let pass = |src: &[u32], len: usize, lines: usize, stride_i: usize, stride_l: usize| {
        let mut out = vec![0u32; src.len()];
        for l in 0..lines {
            let mut pre = vec![0u32; len + 1];
            for i in 0..len {
                pre[i + 1] = pre[i] + src[l * stride_l + i * stride_i];
            }
            for i in 0..len {
                let (a, b) = (i.saturating_sub(r), (i + r + 1).min(len));
                out[l * stride_l + i * stride_i] = pre[b] - pre[a];
            }
        }
        out
    };
    let a: Vec<u32> = src.iter().map(|&b| u32::from(b)).collect();
    let a = pass(&a, w, h, 1, w);
    let a = pass(&a, h, w, w, 1);
    a.into_iter().map(|v| v > 0).collect()
}

/// `wp` looked at along `view`'s `w`, drawn at [`scale`]'s size.
pub fn shoot(wp: &Weapon, view: &View) -> Result<Shot> {
    shoot_sized(wp, view, scale)
}

/// [`shoot`] at the size `size` gives for the model's width and height in
/// model units (a glyph's [`scale`], or [`super::fit`] for a box).
pub fn shoot_sized(wp: &Weapon, view: &View, size: impl Fn(f32, f32) -> (usize, usize)) -> Result<Shot> {
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for t in &wp.tris {
        for p in &t.p {
            for (k, axis) in [view.u, view.v].into_iter().enumerate() {
                let c = dot(*p, axis);
                lo[k] = lo[k].min(c);
                hi[k] = hi[k].max(c);
            }
        }
    }
    let (eu, ev) = (hi[0] - lo[0], hi[1] - lo[1]);
    if !(eu > 1e-6 && ev > 1e-6) {
        return Err(Error::Empty(wp.label.clone()));
    }
    let (w, h) = size(eu, ev);
    let (gw, gh) = (w * SS, h * SS);
    let (kx, ky) = (gw as f32 / eu, gh as f32 / ev);
    let proj = |p: [f32; 3]| ((dot(p, view.u) - lo[0]) * kx, (hi[1] - dot(p, view.v)) * ky, dot(p, view.w));

    let mut depth = vec![f32::MIN; gw * gh];
    let mut id = vec![0u32; gw * gh];
    let mut nrm = vec![[0.0f32; 3]; gw * gh];
    for t in &wp.tris {
        let (a, b, c) = (proj(t.p[0]), proj(t.p[1]), proj(t.p[2]));
        let area = (b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1);
        if area.abs() < 1e-6 {
            continue;
        }
        let x0 = a.0.min(b.0).min(c.0).floor().max(0.0) as usize;
        let x1 = (a.0.max(b.0).max(c.0).ceil() as usize).min(gw - 1);
        let y0 = a.1.min(b.1).min(c.1).floor().max(0.0) as usize;
        let y1 = (a.1.max(b.1).max(c.1).ceil() as usize).min(gh - 1);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let w0 = ((b.0 - px) * (c.1 - py) - (c.0 - px) * (b.1 - py)) / area;
                let w1 = ((c.0 - px) * (a.1 - py) - (a.0 - px) * (c.1 - py)) / area;
                let w2 = 1.0 - w0 - w1;
                let e = -1e-4;
                if w0 < e || w1 < e || w2 < e {
                    continue;
                }
                let z = w0 * a.2 + w1 * b.2 + w2 * c.2;
                let i = y * gw + x;
                if z > depth[i] {
                    depth[i] = z;
                    id[i] = t.id;
                    let n: [f32; 3] = std::array::from_fn(|k| w0 * t.n[0][k] + w1 * t.n[1][k] + w2 * t.n[2][k]);
                    let mut n = [dot(n, view.u), dot(n, view.v), dot(n, view.w)];
                    if n[2] < 0.0 {
                        n = n.map(|c| -c);
                    }
                    let l = dot(n, n).sqrt().max(1e-6);
                    nrm[i] = n.map(|c| c / l);
                }
            }
        }
    }
    let mask: Vec<bool> = depth.iter().map(|&d| d > f32::MIN).collect();
    let tz = DEPTH_STEP * eu.max(ev);
    let mut crease = vec![false; gw * gh];
    let mut depth_edge = vec![false; gw * gh];
    for y in 0..gh - 1 {
        for x in 0..gw - 1 {
            let i = y * gw + x;
            if !mask[i] {
                continue;
            }
            for j in [i + 1, i + gw] {
                if !mask[j] {
                    continue;
                }
                let dz = (depth[i] - depth[j]).abs();
                let near = if depth[i] > depth[j] { i } else { j };
                if dz > tz {
                    depth_edge[near] = true;
                } else if id[i] != id[j] {
                    crease[near] = true;
                } else if dot(nrm[i], nrm[j]) < CREASE_COS {
                    crease[i] = true;
                }
            }
        }
    }
    let outside = dilate(&mask.iter().map(|m| !m).collect::<Vec<_>>(), gw, gh, SS - 1);
    let outline: Vec<bool> = mask.iter().zip(&outside).map(|(&m, &n)| m && n).collect();
    let crease = dilate(&crease, gw, gh, SS / 2 - 1);
    let depth_edge = dilate(&depth_edge, gw, gh, SS / 2 - 1);
    Ok(Shot { w, h, eu, ev, gw, mask, outline, crease, depth_edge })
}

/// Area-average the layers to the glyph's size and snap to the retail alpha
/// levels: 7 for the fill, 11 for the outline and creases, 15 for the
/// brightest lines.
pub fn glyph_of(s: &Shot) -> Glyph {
    let mut a = vec![0u8; s.w * s.h];
    let mut cover = vec![0.0f32; s.w * s.h];
    let n = (SS * SS) as f32;
    for gy in 0..s.h {
        for gx in 0..s.w {
            let (mut fill, mut out, mut cr, mut de) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for y in 0..SS {
                for x in 0..SS {
                    let i = (gy * SS + y) * s.gw + gx * SS + x;
                    fill += f32::from(u8::from(s.mask[i]));
                    out += f32::from(u8::from(s.outline[i]));
                    cr += f32::from(u8::from(s.crease[i] && s.mask[i]));
                    de += f32::from(u8::from(s.depth_edge[i] && s.mask[i]));
                }
            }
            cover[gy * s.w + gx] = fill;
            let boost = |c: f32| (c / n * 1.6).min(1.0);
            let alpha = (f32::from(FILL) * fill / n)
                .max(f32::from(LINE) * boost(out))
                .max(f32::from(LINE) * boost(cr))
                .max(f32::from(BRIGHT) * boost(de));
            a[gy * s.w + gx] = *LEVELS
                .iter()
                .min_by_key(|&&l| ((f32::from(l) - alpha).abs() * 100.0) as i32)
                .unwrap_or(&0);
        }
    }
    // Flush to the bounding box: the tip of a tapering model can fall under
    // the faintest level, so each edge's best-covered pixel is at least it.
    let edges: [Vec<usize>; 4] = [
        (0..s.w).collect(),
        (0..s.w).map(|x| (s.h - 1) * s.w + x).collect(),
        (0..s.h).map(|y| y * s.w).collect(),
        (0..s.h).map(|y| y * s.w + s.w - 1).collect(),
    ];
    for edge in edges {
        if edge.iter().all(|&i| a[i] == 0)
            && let Some(&i) = edge.iter().max_by(|&&p, &&q| cover[p].total_cmp(&cover[q]))
        {
            a[i] = LEVELS[1];
        }
    }
    Glyph::new(s.w, s.h, a)
}

/// A weapon's silhouette at a size of its own, as coverage rather than
/// glyph levels (docs/dev/cross-game-data.md, "Weapon icons").
#[derive(Debug, Clone, PartialEq)]
pub struct Icon {
    /// Width in pixels.
    pub width: usize,
    /// Height in pixels.
    pub height: usize,
    /// Share of each pixel the model covers, 0 to 1, row-major.
    pub cover: Vec<f32>,
    /// Cut at each pixel on a seam, crease or step inside the model.
    /// This is 0 to 1 from [`super::icon`], and 0 to 2 with line depth
    /// applied by [`super::adjusted_icon`].
    pub cut: Vec<f32>,
}

/// The layers of `s` averaged to its size.
pub fn icon_of(s: &Shot) -> Icon {
    let n = (SS * SS) as f32;
    let mut cover = vec![0.0f32; s.w * s.h];
    let mut cut = vec![0.0f32; s.w * s.h];
    for gy in 0..s.h {
        for gx in 0..s.w {
            let (mut fill, mut lines) = (0.0f32, 0.0f32);
            for y in 0..SS {
                for x in 0..SS {
                    let i = (gy * SS + y) * s.gw + gx * SS + x;
                    fill += f32::from(u8::from(s.mask[i]));
                    lines += f32::from(u8::from((s.crease[i] || s.depth_edge[i]) && s.mask[i]));
                }
            }
            cover[gy * s.w + gx] = fill / n;
            cut[gy * s.w + gx] = (lines / n * 1.6).min(1.0);
        }
    }
    Icon { width: s.w, height: s.h, cover, cut }
}
