//! The paths' denoiser (docs/engine/native-render/lighting/gpu-lightmaps.md,
//! "The bake", step 6b): an edge-stopping à-trous filter within a chart,
//! as Frostbite's lightmap preview runs it (O'Donnell, GDC 2018; Schied et
//! al., SVGF, 2017). [`PASSES`] passes of a 5 by 5 B3-spline kernel whose
//! taps sit 1, 2, 4 and 8 texels apart, each tap weighted by:
//!
//! | Stop | Weight |
//! |---|---|
//! | chart | 0 for another chart, an uncovered texel or a buried one |
//! | normal | `max(0, n_i . n_j) ^` [`NORMAL_POWER`], the smooth normals |
//! | plane | `exp(-abs(n_i . (p_j - p_i)) / (`[`PLANE_SIGMA`]` * spacing))`: a tap off the texel's plane (a crease) |
//! | distance | `exp(-max(0, d / e - `[`STRETCH`]`))`, `d` the world distance, `e` the page's texel spacing times the taps' distance in texels: a chart torn in the world but joined in UV |
//! | luminance | `exp(-abs(l_i - l_j) / (`[`LUMINANCE_SIGMA`]` * sqrt(max(var_i, var_j)) + eps))`: a real step in the light outlasts the noise |
//!
//! `var` is the variance of the texel's mean irradiance luminance, from
//! the paths' own sums (`accumulate::Accumulator::variance`), first
//! averaged over the texel's 3 by 3 chart neighbours ([`prefilter`], as
//! SVGF prefilters it), then carried through each pass as
//! `sum(w^2 var_j) / sum(w)^2`. A texel with under two samples has an
//! unknown variance (negative here), and a tap where either side's is
//! unknown has no luminance stop.
//!
//! The luminance stop is symmetric: it takes the larger of the two
//! variances. A path that finds a rare bright bounce (a lit doorway seen
//! down a corridor) lights a few texels of an area whose other texels
//! found none, and those have a variance near 0 that is wrong: their
//! paths simply missed it. With the centre's variance alone, every dark
//! texel refused its lucky neighbours, so the lucky ones kept their light
//! as round blotches the size of the filter's reach instead of spreading
//! it (lab audit 10, Coagulation's base A corridor, `BAKE_VERSION` 19).
//!
//! The filter takes `ambient` and, with the same weights, each channel's
//! vector times its `ambient` (the gradient, which is what averages), so
//! the vectors come out of the weighted gradient over the weighted
//! `ambient`.
//!
//! [`filter`] is the CPU's filter and the oracle; `gpu_sums.wgsl`
//! (`atrous`) is the same arithmetic on the device for the GPU's paths.
use crate::accumulate::BakedPage;
use crate::receivers::Page;
use crate::{V3, dot, length, luminance, sub};

/// Passes of the filter: taps 1, 2, 4 and 8 texels apart.
pub const PASSES: u32 = 4;
/// The B3-spline kernel's weights at offsets -2..=2.
pub const KERNEL: [f32; 5] = [1.0 / 16.0, 1.0 / 4.0, 3.0 / 8.0, 1.0 / 4.0, 1.0 / 16.0];
/// The power of the normals' cosine.
pub const NORMAL_POWER: i32 = 16;
/// The plane stop's width, in the page's texel spacings.
pub const PLANE_SIGMA: f32 = 1.0;
/// How far past its expected distance a tap's world distance may run
/// before it fades, as a multiple of the expected.
pub const STRETCH: f32 = 2.0;
/// The luminance stop's width, in standard errors.
pub const LUMINANCE_SIGMA: f32 = 4.0;
/// Floats of a texel's filtered record: `ambient` (3), the three
/// gradients (3 each), the variance.
pub const RECORD: usize = 13;
/// [`crate::finish::BURIED`]: a texel with a larger share of buried
/// samples gives and takes nothing.
const BURIED: f32 = crate::finish::BURIED;

/// What a page's filter reads besides the light: each texel's position,
/// smooth normal and chart, whether it takes part, and the page's spacing.
pub struct Guide<'a> {
    pub page: &'a Page,
    /// Covered and not buried.
    pub have: Vec<bool>,
    /// [`spacing`].
    pub spacing: f32,
}

/// The mean world distance between horizontal neighbours of one chart, both
/// covered: the page's texel spacing (1 where no two are), at least 1e-6.
/// The GPU's filter takes the same number from the CPU.
pub fn spacing(page: &Page) -> f32 {
    let [w, h] = page.size.map(|s| s as usize);
    let (mut sum, mut count) = (0.0f64, 0u32);
    for y in 0..h {
        for x in 0..w.saturating_sub(1) {
            let (a, b) = (&page.texels[y * w + x], &page.texels[y * w + x + 1]);
            if a.covered() && b.covered() && a.chart == b.chart {
                sum += f64::from(length(sub(a.position, b.position)));
                count += 1;
            }
        }
    }
    let s = if count > 0 { (sum / f64::from(count)) as f32 } else { 1.0 };
    s.max(1e-6)
}

/// The weight texel `j` takes in texel `i`'s pass, before the kernel's:
/// the stops of the table above. `taps` is the distance between them in
/// texels.
#[allow(clippy::too_many_arguments)]
pub fn stop(
    pi: V3,
    ni: V3,
    li: f32,
    var_i: f32,
    pj: V3,
    nj: V3,
    lj: f32,
    var_j: f32,
    spacing: f32,
    taps: f32,
) -> f32 {
    let cos = dot(ni, nj).max(0.0);
    let wn = cos.powi(NORMAL_POWER);
    let d = sub(pj, pi);
    let wp = (-dot(ni, d).abs() / (PLANE_SIGMA * spacing)).exp();
    let expected = spacing * taps;
    let wd = (-(length(d) / expected - STRETCH).max(0.0)).exp();
    let wl = if var_i < 0.0 || var_j < 0.0 {
        1.0
    } else {
        let eps = 1e-4 * (li + lj) + 1e-8;
        (-(li - lj).abs() / (LUMINANCE_SIGMA * var_i.max(var_j).sqrt() + eps)).exp()
    };
    wn * wp * wd * wl
}

/// A page's records: `ambient`, the gradients (`ambient_c * sh_c`) and the
/// variance, from its baked layers.
pub fn records(baked: &BakedPage) -> Vec<[f32; RECORD]> {
    (0..baked.ambient.len())
        .map(|i| {
            let a = baked.ambient[i];
            let mut r = [0.0f32; RECORD];
            r[..3].copy_from_slice(&a);
            for c in 0..3 {
                for k in 0..3 {
                    r[3 + 3 * c + k] = a[c] * baked.sh[c][i][k];
                }
            }
            r[12] = baked.variance.get(i).copied().unwrap_or(-1.0);
            r
        })
        .collect()
}

/// One pass at `step` texels over `src` into a new set of records.
pub fn pass(g: &Guide, src: &[[f32; RECORD]], step: i64) -> Vec<[f32; RECORD]> {
    let page = g.page;
    let [w, h] = page.size.map(i64::from);
    (0..src.len())
        .map(|i| {
            if !g.have[i] {
                return src[i];
            }
            let (x, y) = (i as i64 % w, i as i64 / w);
            let ti = &page.texels[i];
            let li = luminance([src[i][0], src[i][1], src[i][2]]);
            let var_i = src[i][12];
            let mut acc = [0.0f32; 12];
            let (mut total, mut var, mut unknown) = (0.0f32, 0.0f32, false);
            for (ky, hy) in KERNEL.iter().enumerate() {
                for (kx, hx) in KERNEL.iter().enumerate() {
                    let (dx, dy) = ((kx as i64 - 2) * step, (ky as i64 - 2) * step);
                    let (xx, yy) = (x + dx, y + dy);
                    if xx < 0 || yy < 0 || xx >= w || yy >= h {
                        continue;
                    }
                    let j = (yy * w + xx) as usize;
                    let tj = &page.texels[j];
                    if !g.have[j] || tj.chart != ti.chart {
                        continue;
                    }
                    let lj = luminance([src[j][0], src[j][1], src[j][2]]);
                    let taps = ((dx * dx + dy * dy) as f32).sqrt().max(1.0);
                    let weight = hx
                        * hy
                        * stop(
                            ti.position,
                            ti.normal,
                            li,
                            var_i,
                            tj.position,
                            tj.normal,
                            lj,
                            src[j][12],
                            g.spacing,
                            taps,
                        );
                    if !(weight > 0.0) {
                        continue;
                    }
                    for k in 0..12 {
                        acc[k] += weight * src[j][k];
                    }
                    total += weight;
                    if src[j][12] < 0.0 {
                        unknown = true;
                    }
                    var += weight * weight * src[j][12];
                }
            }
            if !(total > 0.0) {
                return src[i];
            }
            let mut out = [0.0f32; RECORD];
            for k in 0..12 {
                out[k] = acc[k] / total;
            }
            out[12] = if unknown { -1.0 } else { var / (total * total) };
            out
        })
        .collect()
}

/// The 3 by 3 binomial kernel's weights at offsets -1..=1.
pub const PREFILTER: [f32; 3] = [0.25, 0.5, 0.25];

/// `src` with each taking texel's variance averaged over its 3 by 3
/// neighbours of its chart that take part ([`PREFILTER`]), unknown where
/// any of them is: the passes' luminance stop reads a variance pooled
/// over a few texels' paths rather than one texel's, which misses a rare
/// bright path as often as not.
pub fn prefilter(g: &Guide, src: &[[f32; RECORD]]) -> Vec<[f32; RECORD]> {
    let page = g.page;
    let [w, h] = page.size.map(i64::from);
    (0..src.len())
        .map(|i| {
            let mut out = src[i];
            if !g.have[i] {
                return out;
            }
            let (x, y) = (i as i64 % w, i as i64 / w);
            let chart = page.texels[i].chart;
            let (mut sum, mut total, mut unknown) = (0.0f32, 0.0f32, false);
            for (ky, hy) in PREFILTER.iter().enumerate() {
                for (kx, hx) in PREFILTER.iter().enumerate() {
                    let (xx, yy) = (x + kx as i64 - 1, y + ky as i64 - 1);
                    if xx < 0 || yy < 0 || xx >= w || yy >= h {
                        continue;
                    }
                    let j = (yy * w + xx) as usize;
                    if !g.have[j] || page.texels[j].chart != chart {
                        continue;
                    }
                    unknown |= src[j][12] < 0.0;
                    sum += hx * hy * src[j][12];
                    total += hx * hy;
                }
            }
            out[12] = if unknown { -1.0 } else { sum / total };
            out
        })
        .collect()
}

/// The records back into `ambient` and the vectors: each vector is its
/// filtered gradient over its filtered `ambient`, clamped as
/// `Accumulator::finish` clamps it.
pub fn store(baked: &mut BakedPage, have: &[bool], records: &[[f32; RECORD]]) {
    for (i, r) in records.iter().enumerate() {
        if !have[i] {
            continue;
        }
        baked.ambient[i] = [r[0], r[1], r[2]];
        for c in 0..3 {
            let a = r[c];
            baked.sh[c][i] = if a > 1e-6 {
                let v = |k: usize| (r[3 + 3 * c + k] / a).clamp(-1.0, 1.0);
                [v(0), v(1), v(2), 0.0]
            } else {
                [0.0; 4]
            };
        }
        if let Some(v) = baked.variance.get_mut(i) {
            *v = r[12];
        }
    }
}

/// Which texels of `page` take part: covered, and with no more than
/// [`BURIED`] of their samples on back faces.
pub fn have(page: &Page, baked: &BakedPage) -> Vec<bool> {
    page.texels
        .iter()
        .enumerate()
        .map(|(i, t)| t.covered() && baked.buried.get(i).copied().unwrap_or(0.0) <= BURIED)
        .collect()
}

/// Filters `baked`'s `ambient` and vectors over `page` in place, unless
/// the GPU already has ([`BakedPage::denoised`]).
pub fn filter(page: &Page, baked: &mut BakedPage) {
    if baked.denoised {
        return;
    }
    let g = Guide {
        page,
        have: have(page, baked),
        spacing: spacing(page),
    };
    let mut r = prefilter(&g, &records(baked));
    for p in 0..PASSES {
        r = pass(&g, &r, 1 << p);
    }
    store(baked, &g.have, &r);
    baked.denoised = true;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::receivers::Texel;

    /// A `w` by `h` page on the plane z = 0, a texel 0.1 apart, every texel
    /// covered, its chart `chart(x, y)`.
    fn plane(w: u32, h: u32, chart: impl Fn(u32, u32) -> u32) -> Page {
        let texels = (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                Texel {
                    tri: 0,
                    chart: chart(x, y),
                    position: [x as f32 * 0.1, y as f32 * 0.1, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    flat: [0.0, 0.0, 1.0],
                    tangent: [1.0, 0.0, 0.0, 1.0],
                }
            })
            .collect();
        Page {
            index: 0,
            size: [w, h],
            texels,
            footprints: None,
        }
    }

    /// Layers of `ambient(x, y)` with a vector `v` everywhere, a variance
    /// `var`.
    fn baked(page: &Page, ambient: impl Fn(u32, u32) -> f32, v: [f32; 3], var: f32) -> BakedPage {
        let n = page.texels.len();
        let w = page.size[0];
        let ambient: Vec<V3> = (0..n as u32).map(|i| [ambient(i % w, i / w); 3]).collect();
        BakedPage {
            ambient,
            sh: std::array::from_fn(|_| vec![[v[0], v[1], v[2], 0.0]; n]),
            sun: vec![[0.0; 4]; n],
            buried: vec![0.0; n],
            variance: vec![var; n],
            samples: 0,
            denoised: false,
        }
    }

    /// A flat field stays flat: `ambient` and the vectors come out as they
    /// went in, at every texel, edges and corners included.
    #[test]
    fn a_flat_field_stays_flat() {
        let page = plane(24, 20, |_, _| 3);
        let mut b = baked(&page, |_, _| 0.7, [0.2, -0.1, 0.4], 0.01);
        filter(&page, &mut b);
        for i in 0..page.texels.len() {
            for c in 0..3 {
                assert!((b.ambient[i][c] - 0.7).abs() < 1e-5, "{i}: {:?}", b.ambient[i]);
                let want = [0.2, -0.1, 0.4];
                for k in 0..3 {
                    assert!((b.sh[c][i][k] - want[k]).abs() < 1e-5, "{i}: {:?}", b.sh[c][i]);
                }
            }
        }
        assert!(b.denoised);
    }

    /// Two charts meeting along a column keep their own light: no texel
    /// takes from the other chart, however noisy, and each side's noise
    /// falls.
    #[test]
    fn the_filter_keeps_a_chart_edge() {
        let page = plane(32, 16, |x, _| u32::from(x >= 16));
        // Noise of +-0.1 about 0.2 on the left and 2.0 on the right.
        let noise = |x: u32, y: u32| if (x * 7 + y * 13) % 2 == 0 { 0.1 } else { -0.1 };
        let light = |x: u32, y: u32| if x < 16 { 0.2 } else { 2.0 } + noise(x, y);
        // A large variance, so the luminance stop lets the noise through.
        let mut b = baked(&page, light, [0.0; 3], 1.0);
        filter(&page, &mut b);
        let w = 32usize;
        let (mut spread_left, mut spread_right) = (0.0f32, 0.0f32);
        for y in 0..16 {
            for x in 0..32 {
                let a = b.ambient[y * w + x][0];
                if x < 16 {
                    assert!((0.1..=0.3).contains(&a), "({x}, {y}) left took {a}");
                    spread_left = spread_left.max((a - 0.2).abs());
                } else {
                    assert!((1.9..=2.1).contains(&a), "({x}, {y}) right took {a}");
                    spread_right = spread_right.max((a - 2.0).abs());
                }
            }
        }
        assert!(spread_left < 0.05 && spread_right < 0.05, "{spread_left} {spread_right}");
    }

    /// A step in the light within one chart (a shadow's edge in the
    /// bounce) outlasts the filter where the variance says it is not noise.
    #[test]
    fn a_real_step_within_a_chart_stays() {
        let page = plane(32, 8, |_, _| 0);
        let mut b = baked(&page, |x, _| if x < 16 { 0.2 } else { 1.0 }, [0.0; 3], 1e-4);
        filter(&page, &mut b);
        for y in 0..8 {
            assert!((b.ambient[y * 32 + 15][0] - 0.2).abs() < 0.02, "{:?}", b.ambient[y * 32 + 15]);
            assert!((b.ambient[y * 32 + 16][0] - 1.0).abs() < 0.02, "{:?}", b.ambient[y * 32 + 16]);
        }
    }

    /// A crease within one chart (a floor meeting a wall, both in one UV
    /// island) stops the filter by the normals and the plane.
    #[test]
    fn a_crease_within_a_chart_stops_it() {
        let mut page = plane(32, 8, |_, _| 0);
        for (i, t) in page.texels.iter_mut().enumerate() {
            let x = i % 32;
            if x >= 16 {
                t.position = [1.5, t.position[1], (x - 15) as f32 * 0.1];
                t.normal = [-1.0, 0.0, 0.0];
                t.flat = t.normal;
            }
        }
        let mut b = baked(&page, |x, _| if x < 16 { 0.2 } else { 1.0 }, [0.0; 3], 1.0);
        filter(&page, &mut b);
        for y in 0..8 {
            assert!((b.ambient[y * 32 + 15][0] - 0.2).abs() < 1e-3);
            assert!((b.ambient[y * 32 + 16][0] - 1.0).abs() < 1e-3);
        }
    }

    /// A rare bright path (lab audit 10: Coagulation's base A corridor,
    /// round blotches on the wall) spreads over the area rather than
    /// staying in the texels that found it. Each of a texel's 64 samples
    /// finds a bright patch with chance 1/64: about a third of the texels
    /// found none and have a variance of 0, the rest found one or more.
    /// Every texel comes out near the true mean, the found-none ones too.
    #[test]
    fn a_rare_bright_path_spreads_instead_of_blotching() {
        let (w, h) = (48u32, 48u32);
        let page = plane(w, h, |_, _| 0);
        let (base, bright, n) = (0.05f32, 6.4f32, 64u32);
        let hash = |x: u32, y: u32, s: u32| {
            let mut v = x.wrapping_mul(0x9e37_79b9) ^ y.wrapping_mul(0x85eb_ca6b) ^ s.wrapping_mul(0xc2b2_ae35);
            v ^= v >> 16;
            v = v.wrapping_mul(0x7feb_352d);
            v ^= v >> 15;
            v = v.wrapping_mul(0x846c_a68b);
            v ^= v >> 16;
            v
        };
        let hits = |x: u32, y: u32| (0..n).filter(|&s| hash(x, y, s) < u32::MAX / n).count() as f32;
        let mut b = baked(&page, |x, y| base + hits(x, y) * bright / n as f32, [0.0; 3], 0.0);
        for (i, v) in b.variance.iter_mut().enumerate() {
            let k = hits(i as u32 % w, i as u32 / w);
            let nf = n as f32;
            // The sample variance of k samples at `bright` and the rest
            // at 0, over n: the variance of the mean.
            let s2 = (k * bright * bright - (k * bright).powi(2) / nf) / (nf - 1.0);
            *v = s2 / nf;
        }
        let truth = base + bright / n as f32;
        filter(&page, &mut b);
        for y in 8..h - 8 {
            for x in 8..w - 8 {
                let a = b.ambient[(y * w + x) as usize][0];
                assert!(
                    (a - truth).abs() < 0.5 * truth,
                    "({x}, {y}) {a} after {} hits; the truth is {truth}",
                    hits(x, y)
                );
            }
        }
    }

    /// The prefilter pools a texel's variance with its chart neighbours'
    /// and not another chart's.
    #[test]
    fn the_prefilter_pools_the_variance_within_a_chart() {
        let page = plane(8, 4, |x, _| u32::from(x >= 4));
        let mut b = baked(&page, |_, _| 1.0, [0.0; 3], 0.0);
        b.variance[8 + 2] = 1.0;
        b.variance[8 + 5] = 100.0;
        let g = Guide {
            page: &page,
            have: have(&page, &b),
            spacing: spacing(&page),
        };
        let r = prefilter(&g, &records(&b));
        // (2, 1) itself, a quarter.
        assert!((r[8 + 2][12] - 0.25).abs() < 1e-6, "{}", r[8 + 2][12]);
        // (3, 1), beside it: an eighth over its 6 chart taps' weight (0.75).
        assert!((r[8 + 3][12] - 0.125 / 0.75).abs() < 1e-6, "{}", r[8 + 3][12]);
        // (4, 1) of the other chart sees (5, 1)'s, never (3, 1)'s.
        assert!((r[8 + 4][12] - 12.5 / 0.75).abs() < 1e-4, "{}", r[8 + 4][12]);
    }

    /// A buried texel neither gives nor takes: finish fills it.
    #[test]
    fn a_buried_texel_is_left_alone() {
        let page = plane(8, 8, |_, _| 0);
        let mut b = baked(&page, |x, y| if (x, y) == (4, 4) { 9.0 } else { 1.0 }, [0.0; 3], 1.0);
        b.buried[4 * 8 + 4] = 0.9;
        filter(&page, &mut b);
        assert_eq!(b.ambient[4 * 8 + 4], [9.0; 3]);
        for (i, a) in b.ambient.iter().enumerate() {
            if i != 4 * 8 + 4 {
                assert!((a[0] - 1.0).abs() < 1e-5, "{i}: {a:?}");
            }
        }
    }
}
