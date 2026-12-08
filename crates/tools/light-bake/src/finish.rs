//! Step 7 of the bake (docs/engine/native-render/lighting/gpu-lightmaps.md,
//! "The bake"), on the CPU: a page's accumulated texels made into the
//! bundle's page.
//!
//! In order:
//!
//! 1. **Denoise** `ambient` and the vectors within a chart, unless the
//!    layers come filtered ([`BakedPage::denoised`]: the GPU's paths and
//!    `bsp` filter before the placed lights are added): the edge-stopping
//!    à-trous filter of [`crate::denoise`]. A texel never takes from
//!    another chart or from a buried one.
//! 2. **Fill**: a covered texel with over [`BURIED`] of its rays on back
//!    faces is invalid and takes the mean of its valid neighbours of the
//!    same chart (the 3 by 3 around it), spreading inwards until the chart
//!    has no hole; the [`GUTTER`] texels around a chart take theirs from
//!    the chart they touch, so bilinear reads at a chart's edge stay
//!    inside it. A filled covered texel keeps its own sun direction and
//!    takes only the visibility.
//! 3. **Stitch**: at each seam's stitch points (`receivers::seams`, two
//!    UVs of one world point) the two sides' bilinear reads of `ambient`
//!    and of each sun's visibility move to their mean, by the least change
//!    to the four texels under each read, over [`STITCH_PASSES`] passes
//!    (Iwanicki's least squares, solved by relaxation). The vectors and
//!    the sun's direction are in each side's own tangent frame and are not
//!    stitched. A seam between two pages is stitched once the pages are
//!    finished ([`stitch_pages`]).
//! 4. **Mips**: box means over the texels that hold data, each mip with a
//!    gutter of its own from the same fill, down to the level whose
//!    shorter edge is [`MIP_FLOOR`] texels.
//! 5. **Encode**: `rgb9e5` for `ambient`, `snorm8` for the vectors and the
//!    suns.
use crate::accumulate::BakedPage;
use crate::receivers::{Page, PageStitch, Stitch};
use level_packs::lightmap_bundle::{self, Level, rgb9e5_pack, rgb9e5_unpack, snorm8_pack, snorm8_unpack};
use std::time::{Duration, Instant};

/// A texel with a larger share of its rays on back faces is invalid
/// (buried) and filled: Frostbite's texel validity (GDC 2018), over half.
/// A texel under it keeps the mean of its valid rays alone
/// ([`crate::accumulate`]).
pub const BURIED: f32 = 0.5;
/// Texels the fill spreads out from a chart's edge, on every mip.
pub const GUTTER: usize = 4;
/// The mip chain ends at the level whose shorter edge is this many texels
/// or a little more; a page whose shorter edge is under twice it has mip
/// 0 alone. Below it a chart and its gutter are a texel or two.
pub const MIP_FLOOR: usize = 8;

/// Relaxation passes of the seam stitch.
pub const STITCH_PASSES: usize = 32;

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
    baked: &BakedPage,
    suns: &[Vec<[f32; 4]>],
    options: Options,
) -> lightmap_bundle::Page {
    finish_stitched(page, baked, suns, options, &[])
}

/// [`finish`] with the page's seams stitched at `stitches`
/// (`receivers::seams`).
pub fn finish_stitched(
    page: &Page,
    baked: &BakedPage,
    suns: &[Vec<[f32; 4]>],
    options: Options,
    stitches: &[Stitch],
) -> lightmap_bundle::Page {
    finish_timed(page, baked, suns, options, stitches).0
}

/// Where a page's finish went; the bake's `phases` line sums them over its
/// pages (`bsp::Phases`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Times {
    /// The records laid out (and the CPU's denoise, where the layers come
    /// unfiltered).
    pub setup: Duration,
    /// Step 2 on mip 0.
    pub fill: Duration,
    /// Step 3.
    pub stitch: Duration,
    /// Step 4 with each mip's fill, and step 5 on every mip.
    pub mips: Duration,
}

/// [`finish_stitched`] with where its time went.
pub fn finish_timed(
    page: &Page,
    baked: &BakedPage,
    suns: &[Vec<[f32; 4]>],
    options: Options,
    stitches: &[Stitch],
) -> (lightmap_bundle::Page, Times) {
    let mut times = Times::default();
    let at = Instant::now();
    let filtered;
    let baked = if options.denoise && !baked.denoised {
        let mut b = baked.clone();
        crate::denoise::filter(page, &mut b);
        filtered = b;
        &filtered
    } else {
        baked
    };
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
    times.setup = at.elapsed();
    let at = Instant::now();
    let mut chart = fill(&mut grid, &covered, chart);
    times.fill = at.elapsed();
    let at = Instant::now();
    stitch(&mut grid, stitches, suns.len());
    times.stitch = at.elapsed();
    let at = Instant::now();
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
    times.mips = at.elapsed();
    let page = lightmap_bundle::Page {
        index: page.index,
        width: page.size[0],
        height: page.size[1],
        mips,
        // The bake adds the sun's shade layers (`shade::bake_page`).
        shade: None,
    };
    (page, times)
}

/// The texels a bilinear read at `p` (texel units, centres at `+0.5`)
/// takes, those that hold data, with their weights made to sum to 1.
fn taps(g: &Grid, p: [f32; 2]) -> Vec<(usize, f32)> {
    taps_of(g.size, &|i| g.have[i], p)
}

/// [`taps`] over a page of `size` whose texels `have` says hold data.
fn taps_of(size: [usize; 2], have: &dyn Fn(usize) -> bool, p: [f32; 2]) -> Vec<(usize, f32)> {
    let [w, h] = size;
    let (fx, fy) = (p[0] - 0.5, p[1] - 0.5);
    let (x0, y0) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - x0, fy - y0);
    let mut out = Vec::with_capacity(4);
    for (dx, dy, wt) in [
        (0, 0, (1.0 - tx) * (1.0 - ty)),
        (1, 0, tx * (1.0 - ty)),
        (0, 1, (1.0 - tx) * ty),
        (1, 1, tx * ty),
    ] {
        let (x, y) = (x0 as i64 + dx, y0 as i64 + dy);
        if x < 0 || y < 0 || x >= w as i64 || y >= h as i64 || !(wt > 0.0) {
            continue;
        }
        let i = y as usize * w + x as usize;
        if have(i) {
            out.push((i, wt));
        }
    }
    let total: f32 = out.iter().map(|t| t.1).sum();
    if total > 0.0 {
        for t in &mut out {
            t.1 /= total;
        }
    }
    out
}

/// Moves both sides of each stitch towards their mean: each pass finds
/// every stitch's two bilinear reads, and gives each of a read's texels
/// the least change that brings the read to the mean (its weight times
/// the gap over the sum of the squared weights), a texel under several
/// reads taking the weighted mean of theirs. Stitches `ambient` and each
/// of `suns` suns' visibility.
fn stitch(g: &mut Grid, stitches: &[Stitch], suns: usize) {
    if stitches.is_empty() {
        return;
    }
    let slots: Vec<usize> = (0..3).chain((0..suns).map(|s| HEAD + 4 * s + 3)).collect();
    // The reads with both sides holding data.
    let reads: Vec<[Vec<(usize, f32)>; 2]> = stitches
        .iter()
        .map(|s| [taps(g, s.a), taps(g, s.b)])
        .filter(|[a, b]| !a.is_empty() && !b.is_empty())
        .collect();
    let n = g.size[0] * g.size[1];
    relax(&mut g.data, g.stride, &slots, &reads, n);
}

/// The relaxation of [`stitch`] over `n` records of `stride` floats in
/// `data`, whose `reads` (two sides' texels and weights, each with data)
/// move towards their means in `slots`. A slot under 3 is an irradiance
/// (not under 0), the rest a visibility (in 0 to 1).
fn relax(data: &mut [f32], stride: usize, slots: &[usize], reads: &[[Vec<(usize, f32)>; 2]], n: usize) {
    // Each side's squared weights and each texel's weight under the reads
    // are the same every pass: made once. A pass changes only the texels
    // some read takes (`touched`, in texel order; `row` is a texel's row
    // of `change`), so a pass clears and walks those alone, not the page
    // (a page's passes allocating and walking `n` floats each were most
    // of the finish).
    let squares: Vec<[f32; 2]> = reads
        .iter()
        .map(|sides| sides.each_ref().map(|side| side.iter().map(|t| t.1 * t.1).sum::<f32>()))
        .collect();
    let mut weight = vec![0.0f32; n];
    for [a, b] in reads {
        for &(i, w) in a.iter().chain(b.iter()) {
            weight[i] += w;
        }
    }
    let touched: Vec<usize> = (0..n).filter(|&i| weight[i] > 0.0).collect();
    let mut row = vec![NONE; n];
    for (r, &i) in touched.iter().enumerate() {
        row[i] = r as u32;
    }
    let mut change = vec![0.0f32; touched.len() * slots.len()];
    for _ in 0..STITCH_PASSES {
        change.fill(0.0);
        for ([a, b], sq) in reads.iter().zip(&squares) {
            for (k, &slot) in slots.iter().enumerate() {
                let read = |t: &[(usize, f32)]| t.iter().map(|&(i, w)| w * data[i * stride + slot]).sum::<f32>();
                let (va, vb) = (read(a.as_slice()), read(b.as_slice()));
                let mean = 0.5 * (va + vb);
                for ((side, v), &squares) in [(a, va), (b, vb)].into_iter().zip(sq) {
                    for &(i, w) in side.iter() {
                        change[row[i] as usize * slots.len() + k] += w * (w * (mean - v) / squares);
                    }
                }
            }
        }
        for (r, &i) in touched.iter().enumerate() {
            for (k, &slot) in slots.iter().enumerate() {
                let v = &mut data[i * stride + slot];
                *v += change[r * slots.len() + k] / weight[i];
                *v = if slot < 3 { v.max(0.0) } else { v.clamp(0.0, 1.0) };
            }
        }
    }
}

/// Step 3 across pages: the stitch points of seams whose two sides are on
/// different pages (`receivers::cross_seams`), over the finished `pages`
/// (a stitch naming a page that is not in `pages` is left out). The two
/// sides' reads of `ambient` and each sun's visibility at mip 0 move to
/// their mean as [`stitch`] moves them within a page, over the texels the
/// reads take, and each page it changed has its mips made again from its
/// mip 0. A texel with no ambient holds no data. The vectors and the suns'
/// directions are left as they are.
pub fn stitch_pages(pages: &mut [lightmap_bundle::Page], stitches: &[PageStitch], suns: usize) {
    use std::collections::HashMap;
    if stitches.is_empty() {
        return;
    }
    let index: HashMap<u32, usize> = pages.iter().enumerate().map(|(k, p)| (p.index, k)).collect();
    let has = |k: usize, i: usize| {
        let a = pages[k].mips.first().map_or(0, |l| l.ambient.get(i).copied().unwrap_or(0));
        let [r, g, b] = rgb9e5_unpack(a);
        r + g + b > 0.0
    };
    // Each texel a read takes, by (page, texel), and its row of `data`.
    let mut rows: HashMap<(usize, usize), usize> = HashMap::new();
    let mut who: Vec<(usize, usize)> = Vec::new();
    let mut reads: Vec<[Vec<(usize, f32)>; 2]> = Vec::new();
    for s in stitches {
        let (Some(&ka), Some(&kb)) = (index.get(&s.pages[0]), index.get(&s.pages[1])) else {
            continue;
        };
        let mut sides = [Vec::new(), Vec::new()];
        for (side, (k, p)) in sides.iter_mut().zip([(ka, s.stitch.a), (kb, s.stitch.b)]) {
            let size = [pages[k].width as usize, pages[k].height as usize];
            for (i, w) in taps_of(size, &|i| has(k, i), p) {
                let next = who.len();
                let row = *rows.entry((k, i)).or_insert(next);
                if row == next {
                    who.push((k, i));
                }
                side.push((row, w));
            }
        }
        if !sides[0].is_empty() && !sides[1].is_empty() {
            reads.push(sides);
        }
    }
    if reads.is_empty() {
        return;
    }
    let stride = 3 + suns;
    let mut data = vec![0.0f32; who.len() * stride];
    for (r, &(k, i)) in who.iter().enumerate() {
        let level = &pages[k].mips[0];
        data[r * stride..r * stride + 3].copy_from_slice(&rgb9e5_unpack(level.ambient[i]));
        for s in 0..suns {
            data[r * stride + 3 + s] = level.suns.get(s).map_or(0.0, |l| snorm8_unpack(l[i][3]));
        }
    }
    let slots: Vec<usize> = (0..stride).collect();
    relax(&mut data, stride, &slots, &reads, who.len());
    let mut changed: Vec<usize> = Vec::new();
    for (r, &(k, i)) in who.iter().enumerate() {
        let level = &mut pages[k].mips[0];
        level.ambient[i] = rgb9e5_pack([data[r * stride], data[r * stride + 1], data[r * stride + 2]]);
        for s in 0..suns {
            if let Some(l) = level.suns.get_mut(s) {
                l[i][3] = snorm8_pack(data[r * stride + 3 + s]);
            }
        }
        changed.push(k);
    }
    changed.sort_unstable();
    changed.dedup();
    for k in changed {
        rebuild_mips(&mut pages[k], suns);
    }
}

/// `page`'s mips below mip 0 made again from mip 0, as [`finish_timed`]
/// makes them: box means of the texels that hold data (those with
/// ambient), each mip with a gutter of its own. The page's charts are not
/// known, so a gutter takes from any neighbour.
fn rebuild_mips(page: &mut lightmap_bundle::Page, suns: usize) {
    let [w, h] = [page.width as usize, page.height as usize];
    let stride = HEAD + 4 * suns;
    let Some(base) = page.mips.first() else { return };
    let n = w * h;
    let mut data = vec![0.0f32; n * stride];
    let mut have = vec![false; n];
    for i in 0..n {
        let r = &mut data[i * stride..(i + 1) * stride];
        let a = rgb9e5_unpack(base.ambient[i]);
        r[..3].copy_from_slice(&a);
        have[i] = a[0] + a[1] + a[2] > 0.0;
        for c in 0..3 {
            for k in 0..4 {
                r[3 + 4 * c + k] = snorm8_unpack(base.sh[c][i][k]);
            }
        }
        for s in 0..suns {
            for k in 0..4 {
                r[HEAD + 4 * s + k] = base.suns.get(s).map_or(0.0, |l| snorm8_unpack(l[i][k]));
            }
        }
    }
    let mut chart: Vec<u32> = have.iter().map(|&h| if h { 0 } else { NONE }).collect();
    let mut level = Grid {
        size: [w, h],
        stride,
        data,
        have,
    };
    page.mips.truncate(1);
    while (level.size[0].min(level.size[1]) >> 1) >= MIP_FLOOR {
        let next = halve(&level, &chart);
        level = next.0;
        let have = level.have.clone();
        chart = fill(&mut level, &have, next.1);
        page.mips.push(encode(&level));
    }
}

/// Spreads data from the texels that have it into buried covered texels
/// (without limit, inside their chart) and into the gutter. Returns each
/// texel's chart after it, [`NONE`] where nothing reached.
fn fill(g: &mut Grid, covered: &[bool], mut chart: Vec<u32>) -> Vec<u32> {
    let [w, h] = g.size;
    let stride = g.stride;
    let mut pass = 0;
    // A pass's writes (the texel and its chart) and their records, row
    // after row in `sums`: two buffers kept from pass to pass, not one
    // allocation a texel.
    let mut write: Vec<(usize, u32)> = Vec::new();
    let mut sums: Vec<f32> = Vec::new();
    loop {
        write.clear();
        sums.clear();
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if g.have[i] || (!covered[i] && pass >= GUTTER) {
                    continue;
                }
                // A gutter texel joins the first chart it touches.
                let mut want = if covered[i] { chart[i] } else { NONE };
                let start = sums.len();
                sums.resize(start + stride, 0.0);
                let mut count = 0u32;
                for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                    for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                        let j = yy * w + xx;
                        if !g.have[j] || (want != NONE && chart[j] != want) {
                            continue;
                        }
                        want = chart[j];
                        for (s, v) in sums[start..].iter_mut().zip(g.rec(j)) {
                            *s += v;
                        }
                        count += 1;
                    }
                }
                if count > 0 {
                    let inv = 1.0 / count as f32;
                    for s in &mut sums[start..] {
                        *s *= inv;
                    }
                    write.push((i, want));
                } else {
                    sums.truncate(start);
                }
            }
        }
        if write.is_empty() {
            break;
        }
        for (r, &(i, want)) in write.iter().enumerate() {
            let rec = &sums[r * stride..(r + 1) * stride];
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The stitch as it was before its reads and weights were made once:
    /// every pass allocates and walks the whole page. The oracle for
    /// [`stitch`].
    fn stitch_page_wide(g: &mut Grid, stitches: &[Stitch], suns: usize) {
        if stitches.is_empty() {
            return;
        }
        let slots: Vec<usize> = (0..3).chain((0..suns).map(|s| HEAD + 4 * s + 3)).collect();
        let reads: Vec<[Vec<(usize, f32)>; 2]> = stitches.iter().map(|s| [taps(g, s.a), taps(g, s.b)]).collect();
        let n = g.size[0] * g.size[1];
        for _ in 0..STITCH_PASSES {
            let mut change = vec![0.0f32; n * slots.len()];
            let mut weight = vec![0.0f32; n];
            for [a, b] in &reads {
                if a.is_empty() || b.is_empty() {
                    continue;
                }
                for (k, &slot) in slots.iter().enumerate() {
                    let read =
                        |t: &[(usize, f32)]| t.iter().map(|&(i, w)| w * g.data[i * g.stride + slot]).sum::<f32>();
                    let (va, vb) = (read(a.as_slice()), read(b.as_slice()));
                    let mean = 0.5 * (va + vb);
                    for (side, v) in [(a, va), (b, vb)] {
                        let squares: f32 = side.iter().map(|t| t.1 * t.1).sum();
                        for &(i, w) in side.iter() {
                            change[i * slots.len() + k] += w * (w * (mean - v) / squares);
                        }
                    }
                }
                for &(i, w) in a.iter().chain(b.iter()) {
                    weight[i] += w;
                }
            }
            for i in 0..n {
                if !(weight[i] > 0.0) {
                    continue;
                }
                for (k, &slot) in slots.iter().enumerate() {
                    let v = &mut g.data[i * g.stride + slot];
                    *v += change[i * slots.len() + k] / weight[i];
                    *v = if slot < 3 { v.max(0.0) } else { v.clamp(0.0, 1.0) };
                }
            }
        }
    }

    /// The fill as it was before its writes shared two buffers: a vector a
    /// texel a pass. The oracle for [`fill`].
    fn fill_by_texel(g: &mut Grid, covered: &[bool], mut chart: Vec<u32>) -> Vec<u32> {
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

    /// A `w` by `h` grid with two suns: two charts (the left and right
    /// halves) with uncovered rows and columns and texels without data,
    /// every value a cheap hash of its place.
    fn grid(w: usize, h: usize) -> (Grid, Vec<bool>, Vec<u32>) {
        let stride = HEAD + 8;
        let hash = |i: usize, k: usize| {
            let x = (i as u32).wrapping_mul(0x9e37_79b9) ^ (k as u32).wrapping_mul(0x85eb_ca6b);
            let x = (x ^ (x >> 15)).wrapping_mul(0x2c1b_3c6d);
            (x >> 8) as f32 / (1u32 << 24) as f32
        };
        let n = w * h;
        let covered: Vec<bool> = (0..n).map(|i| (i % w) % 7 != 6 && (i / w) % 5 != 4).collect();
        let chart: Vec<u32> = (0..n)
            .map(|i| {
                if !covered[i] {
                    NONE
                } else if i % w < w / 2 {
                    0
                } else {
                    1
                }
            })
            .collect();
        let have: Vec<bool> = (0..n).map(|i| covered[i] && hash(i, 99) > 0.2).collect();
        let data = (0..n * stride)
            .map(|j| if have[j / stride] { hash(j / stride, j % stride) } else { 0.0 })
            .collect();
        let g = Grid {
            size: [w, h],
            stride,
            data,
            have,
        };
        (g, covered, chart)
    }

    fn copy(g: &Grid) -> Grid {
        Grid {
            size: g.size,
            stride: g.stride,
            data: g.data.clone(),
            have: g.have.clone(),
        }
    }

    fn same_bits(a: &[f32], b: &[f32]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
    }

    /// The fill with shared buffers writes the same bits and charts as the
    /// fill with a vector a texel.
    #[test]
    fn the_fill_matches_its_oracle_bit_for_bit() {
        let (g, covered, chart) = grid(37, 23);
        let (mut a, mut b) = (copy(&g), copy(&g));
        let ca = fill(&mut a, &covered, chart.clone());
        let cb = fill_by_texel(&mut b, &covered, chart);
        assert_eq!(ca, cb);
        assert_eq!(a.have, b.have);
        assert!(same_bits(&a.data, &b.data));
        assert!(!same_bits(&a.data, &g.data), "the fill wrote something");
    }

    /// The stitch over the texels its reads take writes the same bits as
    /// the stitch over the whole page, with reads off the page's edge and
    /// reads with an empty side among them.
    #[test]
    fn the_stitch_matches_its_oracle_bit_for_bit() {
        let (mut g, covered, chart) = grid(41, 29);
        fill(&mut g, &covered, chart);
        let stitches: Vec<Stitch> = (0..300)
            .map(|k| {
                let t = k as f32 * 0.37;
                Stitch {
                    a: [(t * 1.3) % 43.0 - 1.0, (t * 0.7) % 31.0 - 1.0],
                    b: [(t * 2.1 + 5.0) % 41.0, (t * 1.9 + 3.0) % 29.0],
                }
            })
            .collect();
        let (mut a, mut b) = (copy(&g), copy(&g));
        stitch(&mut a, &stitches, 2);
        stitch_page_wide(&mut b, &stitches, 2);
        assert!(same_bits(&a.data, &b.data));
        assert!(!same_bits(&a.data, &g.data), "the stitches moved something");
    }

    /// A 16 by 16 page of one irradiance and one visibility, mip 0 alone.
    fn flat_page(index: u32, ambient: f32, visibility: f32) -> lightmap_bundle::Page {
        let n = 16 * 16;
        lightmap_bundle::Page {
            index,
            width: 16,
            height: 16,
            mips: vec![Level {
                ambient: vec![rgb9e5_pack([ambient; 3]); n],
                sh: std::array::from_fn(|_| vec![[0; 4]; n]),
                suns: vec![vec![[0, 0, 0, snorm8_pack(visibility)]; n]],
            }],
            shade: None,
        }
    }

    /// Seams across pages: two pages meet along page 0's right edge and
    /// page 1's left, one a dark texel column and one a bright. After the
    /// stitch the texels either side hold the mean, ambient and the sun's
    /// visibility alike, a texel away from the seam is left, and each
    /// page's mips are made again.
    #[test]
    fn texels_either_side_of_a_page_seam_match_after_the_cross_page_stitch() {
        let mut pages = vec![flat_page(3, 1.0, 0.2), flat_page(7, 3.0, 0.8)];
        let stitches: Vec<PageStitch> = (0..16)
            .map(|y| PageStitch {
                pages: [3, 7],
                stitch: Stitch {
                    a: [15.5, y as f32 + 0.5],
                    b: [0.5, y as f32 + 0.5],
                },
            })
            .collect();
        stitch_pages(&mut pages, &stitches, 1);
        let at = |p: &lightmap_bundle::Page, x: usize, y: usize| {
            let l = &p.mips[0];
            (rgb9e5_unpack(l.ambient[y * 16 + x])[0], snorm8_unpack(l.suns[0][y * 16 + x][3]))
        };
        for y in 0..16 {
            let (a, b) = (at(&pages[0], 15, y), at(&pages[1], 0, y));
            assert!((a.0 - 2.0).abs() < 0.02 && (b.0 - 2.0).abs() < 0.02, "ambient {a:?} {b:?}");
            assert!((a.1 - 0.5).abs() < 0.02 && (b.1 - 0.5).abs() < 0.02, "visibility {a:?} {b:?}");
            assert!((at(&pages[0], 14, y).0 - 1.0).abs() < 0.02, "a texel off the seam moved");
            assert!((at(&pages[1], 1, y).0 - 3.0).abs() < 0.02, "a texel off the seam moved");
        }
        for p in &pages {
            assert_eq!(p.mips.len(), 2, "mip 1 is made from mip 0");
            assert_eq!(p.mips[1].ambient.len(), 64);
        }
        // A stitch naming a page that is not there changes nothing.
        let mut alone = vec![flat_page(3, 1.0, 0.2)];
        stitch_pages(&mut alone, &stitches, 1);
        assert_eq!(alone, vec![flat_page(3, 1.0, 0.2)]);
    }
}
