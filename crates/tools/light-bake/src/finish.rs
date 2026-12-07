//! Step 7 of the bake (docs/engine/native-render/lighting/gpu-lightmaps.md,
//! "The bake"), on the CPU: a page's accumulated texels made into the
//! bundle's page.
//!
//! In order:
//!
//! 1. **Denoise** `ambient` within a chart: a 3 by 3 box whose weights fall
//!    with the angle between the texels' normals and with their distance
//!    in the world. A texel never takes from another chart or from a
//!    buried one.
//! 2. **Fill**: a covered texel with over [`BURIED`] of its rays on back
//!    faces takes the mean of its covered neighbours of the same chart,
//!    spreading inwards until the chart has no hole; the [`GUTTER`] texels
//!    around a chart take theirs from the chart they touch, so bilinear
//!    reads at a chart's edge stay inside it. A filled covered texel keeps
//!    its own sun direction and takes only the visibility.
//! 3. **Mips**: box means over the texels that hold data, each mip with a
//!    gutter of its own from the same fill, down to the level whose
//!    shorter edge is [`MIP_FLOOR`] texels.
//! 4. **Encode**: `rgb9e5` for `ambient`, `snorm8` for the vectors and the
//!    suns.
//!
//! Seams, two charts meeting on a world edge, are not stitched yet: a
//! texel of one chart never reads the other's.
use crate::receivers::Page;
use crate::{dot, length, sub};
use level_packs::lightmap_bundle::{self, Level, rgb9e5_pack, snorm8_pack};

/// A texel with a larger share of its rays on back faces is buried and
/// filled ("Quality targets": over a quarter).
pub const BURIED: f32 = 0.25;
/// Texels the fill spreads out from a chart's edge, on every mip.
pub const GUTTER: usize = 4;
/// The mip chain ends at the level whose shorter edge is this many texels
/// or a little more; a page whose shorter edge is under twice it has mip
/// 0 alone. Below it a chart and its gutter are a texel or two.
pub const MIP_FLOOR: usize = 8;

const NONE: u32 = u32::MAX;
/// Floats of a texel before the suns: `ambient` (3) and three channels'
/// vectors (4 each).
const HEAD: usize = 15;

/// What `finish` does.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub denoise: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { denoise: true }
    }
}

/// One mip as flat records: `stride` floats a texel, with `have` marking
/// the texels that hold data.
struct Grid {
    size: [usize; 2],
    stride: usize,
    data: Vec<f32>,
    have: Vec<bool>,
}

impl Grid {
    fn rec(&self, i: usize) -> &[f32] {
        &self.data[i * self.stride..(i + 1) * self.stride]
    }
}

/// A float slot that is a sun's direction rather than its visibility.
fn is_direction(k: usize) -> bool {
    k >= HEAD && (k - HEAD) % 4 != 3
}

/// The page's `suns` layers (one per manifest sun, [`crate::accumulate::sun_layer`])
/// with its accumulated layers, as a bundle page of every mip.
pub fn finish(
    page: &Page,
    baked: &crate::accumulate::BakedPage,
    suns: &[Vec<[f32; 4]>],
    options: Options,
) -> lightmap_bundle::Page {
    let [w, h] = page.size.map(|s| s as usize);
    let n = w * h;
    let stride = HEAD + 4 * suns.len();
    let mut data = vec![0.0f32; n * stride];
    for i in 0..n {
        let r = &mut data[i * stride..(i + 1) * stride];
        r[..3].copy_from_slice(&baked.ambient[i]);
        for c in 0..3 {
            r[3 + 4 * c..7 + 4 * c].copy_from_slice(&baked.sh[c][i]);
        }
        for (s, layer) in suns.iter().enumerate() {
            r[HEAD + 4 * s..HEAD + 4 * s + 4].copy_from_slice(&layer[i]);
        }
    }
    let covered: Vec<bool> = page.texels.iter().map(|t| t.covered()).collect();
    let buried: Vec<bool> = (0..n)
        .map(|i| covered[i] && baked.buried.get(i).copied().unwrap_or(0.0) > BURIED)
        .collect();
    let chart: Vec<u32> = page
        .texels
        .iter()
        .map(|t| if t.covered() { t.chart } else { NONE })
        .collect();
    let mut grid = Grid {
        size: [w, h],
        stride,
        data,
        have: (0..n).map(|i| covered[i] && !buried[i]).collect(),
    };
    if options.denoise {
        denoise(&mut grid, page, &chart);
    }
    let mut chart = fill(&mut grid, &covered, chart);
    let mut mips = vec![encode(&grid)];
    let mut level = grid;
    while (level.size[0].min(level.size[1]) >> 1) >= MIP_FLOOR {
        let next = halve(&level, &chart);
        level = next.0;
        // Each mip has its own gutter, so a far read at a chart's edge
        // stays inside the chart.
        let have = level.have.clone();
        chart = fill(&mut level, &have, next.1);
        mips.push(encode(&level));
    }
    lightmap_bundle::Page {
        index: page.index,
        width: page.size[0],
        height: page.size[1],
        mips,
        // The bake adds the sun's shade layers (`shade::bake_page`).
        shade: None,
    }
}

/// An edge-aware box over `ambient`: weights by the normals' cosine and
/// the texels' distance relative to the page's typical texel spacing.
fn denoise(g: &mut Grid, page: &Page, chart: &[u32]) {
    let [w, h] = g.size;
    // The world distance between horizontal neighbours of one chart.
    let (mut sum, mut count) = (0.0f64, 0u32);
    for y in 0..h {
        for x in 0..w.saturating_sub(1) {
            let (a, b) = (y * w + x, y * w + x + 1);
            if g.have[a] && g.have[b] && chart[a] == chart[b] {
                sum += f64::from(length(sub(page.texels[a].position, page.texels[b].position)));
                count += 1;
            }
        }
    }
    let spacing = if count > 0 {
        (sum / f64::from(count)) as f32
    } else {
        1.0
    };
    let spacing = spacing.max(1e-6);
    let before: Vec<[f32; 3]> = (0..w * h)
        .map(|i| [g.data[i * g.stride], g.data[i * g.stride + 1], g.data[i * g.stride + 2]])
        .collect();
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if !g.have[i] {
                continue;
            }
            let (pi, ni) = (page.texels[i].position, page.texels[i].normal);
            let (mut acc, mut total) = ([0.0f32; 3], 0.0f32);
            for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let j = yy * w + xx;
                    if !g.have[j] || chart[j] != chart[i] {
                        continue;
                    }
                    let t = &page.texels[j];
                    let cos = dot(ni, t.normal).max(0.0);
                    let d = length(sub(pi, t.position)) / (2.0 * spacing);
                    let weight = cos.powi(8) / (1.0 + d * d);
                    for c in 0..3 {
                        acc[c] += weight * before[j][c];
                    }
                    total += weight;
                }
            }
            if total > 0.0 {
                for c in 0..3 {
                    g.data[i * g.stride + c] = acc[c] / total;
                }
            }
        }
    }
}

/// Spreads data from the texels that have it into buried covered texels
/// (without limit, inside their chart) and into the gutter. Returns each
/// texel's chart after it, [`NONE`] where nothing reached.
fn fill(g: &mut Grid, covered: &[bool], mut chart: Vec<u32>) -> Vec<u32> {
    let [w, h] = g.size;
    let mut pass = 0;
    loop {
        let mut write: Vec<(usize, Vec<f32>, u32)> = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if g.have[i] || (!covered[i] && pass >= GUTTER) {
                    continue;
                }
                // A gutter texel joins the first chart it touches.
                let mut want = if covered[i] { chart[i] } else { NONE };
                let mut sum = vec![0.0f32; g.stride];
                let mut count = 0u32;
                for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                    for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                        let j = yy * w + xx;
                        if !g.have[j] || (want != NONE && chart[j] != want) {
                            continue;
                        }
                        want = chart[j];
                        for (s, v) in sum.iter_mut().zip(g.rec(j)) {
                            *s += v;
                        }
                        count += 1;
                    }
                }
                if count > 0 {
                    let inv = 1.0 / count as f32;
                    for s in &mut sum {
                        *s *= inv;
                    }
                    write.push((i, sum, want));
                }
            }
        }
        if write.is_empty() {
            break;
        }
        for (i, rec, want) in write {
            let stride = g.stride;
            for k in 0..stride {
                // A covered texel keeps the frame its own sun direction
                // is in.
                if covered[i] && is_direction(k) {
                    continue;
                }
                g.data[i * stride + k] = rec[k];
            }
            g.have[i] = true;
            chart[i] = want;
        }
        pass += 1;
    }
    chart
}

/// The next mip: the mean of the texels that hold data under each texel,
/// and each texel's chart, that of the first of them.
fn halve(g: &Grid, chart: &[u32]) -> (Grid, Vec<u32>) {
    let [sw, sh] = g.size;
    let (dw, dh) = ((sw >> 1).max(1), (sh >> 1).max(1));
    let mut data = vec![0.0f32; dw * dh * g.stride];
    let mut have = vec![false; dw * dh];
    let mut charts = vec![NONE; dw * dh];
    for y in 0..dh {
        for x in 0..dw {
            let (x0, x1) = (x * sw / dw, ((x + 1) * sw).div_ceil(dw));
            let (y0, y1) = (y * sh / dh, ((y + 1) * sh).div_ceil(dh));
            let out = &mut data[(y * dw + x) * g.stride..(y * dw + x + 1) * g.stride];
            let mut count = 0u32;
            for yy in y0..y1.min(sh) {
                for xx in x0..x1.min(sw) {
                    let j = yy * sw + xx;
                    if !g.have[j] {
                        continue;
                    }
                    if count == 0 {
                        charts[y * dw + x] = chart[j];
                    }
                    for (o, v) in out.iter_mut().zip(g.rec(j)) {
                        *o += v;
                    }
                    count += 1;
                }
            }
            if count > 0 {
                let inv = 1.0 / count as f32;
                for o in out.iter_mut() {
                    *o *= inv;
                }
                have[y * dw + x] = true;
            }
        }
    }
    (
        Grid {
            size: [dw, dh],
            stride: g.stride,
            data,
            have,
        },
        charts,
    )
}

fn encode(g: &Grid) -> Level {
    let n = g.size[0] * g.size[1];
    let mut level = Level {
        ambient: Vec::with_capacity(n),
        sh: std::array::from_fn(|_| Vec::with_capacity(n)),
        suns: vec![Vec::with_capacity(n); (g.stride - HEAD) / 4],
    };
    let snorm = |r: &[f32]| [0, 1, 2, 3].map(|k| snorm8_pack(r[k]));
    for i in 0..n {
        let r = g.rec(i);
        level.ambient.push(rgb9e5_pack([r[0], r[1], r[2]]));
        for c in 0..3 {
            level.sh[c].push(snorm(&r[3 + 4 * c..]));
        }
        for (s, layer) in level.suns.iter_mut().enumerate() {
            layer.push(snorm(&r[HEAD + 4 * s..]));
        }
    }
    level
}
