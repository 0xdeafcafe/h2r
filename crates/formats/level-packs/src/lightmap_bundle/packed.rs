//! Repacked charts (docs/engine/native-render/lighting/gpu-lightmaps.md,
//! "The layout", "Repacked charts"): where each of retail's charts lies on
//! a bundle page, and the remap from a retail page's lightmap coordinates
//! (stream `1f`) to the bundle page's.
//!
//! A chart is a rectangle of retail texels on its retail page
//! ([`ChartRemap::rect`]); no two of a page's rectangles share a texel. The
//! bake (`light_bake::repack`) draws each chart at its own scale and places
//! it on the bundle page of the same number; a coordinate inside the
//! rectangle moves by the chart's affine map ([`ChartRemap::remap_uv`]). A
//! page with no charts listed keeps retail's coordinates, scaled whole.
//!
//! The arm finds a fragment's chart by its retail texel in a per-page
//! `R32Uint` texture ([`remap_texels`], `shaders::psh`'s `xps_lm_packed`);
//! the CPU's readers take [`page_uv`].
use serde::{Deserialize, Serialize};

/// One chart's place on its bundle page.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChartRemap {
    /// The retail page the chart is on, which is also the bundle page it
    /// is drawn on: a chart keeps its page.
    pub page: u32,
    /// The chart's retail texels, `[x0, y0, x1, y1)`, on the retail page at
    /// 1x.
    pub rect: [u32; 4],
    /// Where the rectangle's `[x0, y0]` corner lies on the bundle page, in
    /// bundle texels.
    pub at: [u32; 2],
    /// Bundle texels a retail texel, on each axis.
    pub scale: f32,
}

impl ChartRemap {
    /// The chart's size on the bundle page, in bundle texels: its
    /// rectangle times its scale, rounded up, at least one.
    pub fn size(&self) -> [u32; 2] {
        let [x0, y0, x1, y1] = self.rect;
        let n = |v: u32| ((v as f32 * self.scale).ceil() as u32).max(1);
        [n(x1 - x0), n(y1 - y0)]
    }

    /// The bundle texels the chart covers, `[x0, y0, x1, y1)`.
    pub fn placed(&self) -> [u32; 4] {
        let [w, h] = self.size();
        [self.at[0], self.at[1], self.at[0].saturating_add(w), self.at[1].saturating_add(h)]
    }

    /// Whether retail texel `(x, y)` is in the chart.
    pub fn holds(&self, x: u32, y: u32) -> bool {
        let [x0, y0, x1, y1] = self.rect;
        x >= x0 && x < x1 && y >= y0 && y < y1
    }

    /// The map `uv * k + o` from a retail page's coordinates to the bundle
    /// page's, for a retail page of `retail` texels drawn on a bundle page
    /// of `bundle`: `[kx, ky, ox, oy]`.
    pub fn affine(&self, retail: [u32; 2], bundle: [u32; 2]) -> [f32; 4] {
        let (r, b) = (retail.map(|v| v.max(1) as f64), bundle.map(|v| v.max(1) as f64));
        let s = f64::from(self.scale);
        let k = [s * r[0] / b[0], s * r[1] / b[1]];
        let o = [
            (f64::from(self.at[0]) - f64::from(self.rect[0]) * s) / b[0],
            (f64::from(self.at[1]) - f64::from(self.rect[1]) * s) / b[1],
        ];
        [k[0] as f32, k[1] as f32, o[0] as f32, o[1] as f32]
    }

    /// `uv` on the retail page, on the bundle page.
    pub fn remap_uv(&self, uv: [f32; 2], retail: [u32; 2], bundle: [u32; 2]) -> [f32; 2] {
        let [kx, ky, ox, oy] = self.affine(retail, bundle);
        [uv[0] * kx + ox, uv[1] * ky + oy]
    }

    /// The inverse of [`Self::remap_uv`]: `uv` on the bundle page, on the
    /// retail page.
    pub fn unmap_uv(&self, uv: [f32; 2], retail: [u32; 2], bundle: [u32; 2]) -> [f32; 2] {
        let [kx, ky, ox, oy] = self.affine(retail, bundle);
        [(uv[0] - ox) / kx, (uv[1] - oy) / ky]
    }
}

/// The retail texel coordinates `uv` fall in on a page of `size`, clamped
/// to the page.
pub fn retail_texel(uv: [f32; 2], size: [u32; 2]) -> [u32; 2] {
    std::array::from_fn(|k| {
        let n = size[k].max(1);
        let v = (uv[k] * n as f32).floor();
        if v.is_finite() { v.clamp(0.0, (n - 1) as f32) as u32 } else { 0 }
    })
}

/// How far, in retail texels, a coordinate outside every chart looks for
/// the nearest one ([`page_uv`] and [`remap_texels`]'s rings): a fragment's
/// interpolated coordinate may stray just past its triangle's.
pub const REACH: u32 = 2;

/// The chart of `charts` (one page's) that retail texel `t` lies in, else
/// the nearest within [`REACH`] texels (the first of a tie).
pub fn chart_at(charts: &[ChartRemap], t: [u32; 2]) -> Option<&ChartRemap> {
    if let Some(c) = charts.iter().find(|c| c.holds(t[0], t[1])) {
        return Some(c);
    }
    let gap = |c: &ChartRemap| {
        let [x0, y0, x1, y1] = c.rect;
        let d = |v: u32, lo: u32, hi: u32| if v < lo { lo - v } else { v.saturating_sub(hi - 1) };
        d(t[0], x0, x1).max(d(t[1], y0, y1))
    };
    charts
        .iter()
        .map(|c| (gap(c), c))
        .filter(|(g, _)| *g <= REACH)
        .min_by_key(|(g, _)| *g)
        .map(|(_, c)| c)
}

/// `uv` on retail page `page` (`retail` texels), on its bundle page of
/// `bundle` texels, under `packed` (every page's charts): the chart's
/// remap, or `uv` itself where the page lists none or no chart is near.
pub fn page_uv(packed: &[ChartRemap], page: u32, uv: [f32; 2], retail: [u32; 2], bundle: [u32; 2]) -> [f32; 2] {
    let charts: Vec<ChartRemap> = packed.iter().filter(|c| c.page == page).copied().collect();
    match chart_at(&charts, retail_texel(uv, retail)) {
        Some(c) => c.remap_uv(uv, retail, bundle),
        None => uv,
    }
}

/// A page's remap as the arm reads it: an `R32Uint` texture `width` by
/// `height`, row-major `words`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemapTexels {
    pub width: u32,
    pub height: u32,
    pub words: Vec<u32>,
}

/// Words of [`RemapTexels`]' header.
pub const REMAP_HEADER: u32 = 4;

/// The remap texture of one page's `charts` (a retail page of `retail`
/// texels on a bundle page of `bundle`). Word `l` of the texture is texel
/// `(l % width, l / width)`:
///
/// | Words | Hold |
/// |---|---|
/// | 0 to 3 | the table's rows `T`, the retail page's width and height, the entries |
/// | `4 + 4e` to `4 + 4e + 3` | entry `e`'s `[kx, ky, ox, oy]` as `f32` bits ([`ChartRemap::affine`]); entry 0 is the identity, entry `i + 1` chart `i` |
/// | row `T + y`, column `x` | retail texel `(x, y)`'s entry: its chart's, else the nearest chart's within [`REACH`] rings, else 0 |
///
/// With no charts the page keeps retail's coordinates: a one-texel index
/// of entry 0.
pub fn remap_texels(charts: &[ChartRemap], retail: [u32; 2], bundle: [u32; 2]) -> RemapTexels {
    let size = if charts.is_empty() { [1, 1] } else { retail.map(|v| v.max(1)) };
    let width = size[0].max(REMAP_HEADER);
    let entries = charts.len() as u32 + 1;
    let rows = (REMAP_HEADER + 4 * entries).div_ceil(width);
    let height = rows + size[1];
    let mut words = vec![0u32; (width * height) as usize];
    words[..4].copy_from_slice(&[rows, size[0], size[1], entries]);
    let mut put = |e: u32, a: [f32; 4]| {
        for (j, v) in a.into_iter().enumerate() {
            words[(REMAP_HEADER + 4 * e) as usize + j] = v.to_bits();
        }
    };
    put(0, [1.0, 1.0, 0.0, 0.0]);
    for (i, c) in charts.iter().enumerate() {
        put(i as u32 + 1, c.affine(retail, bundle));
    }
    if !charts.is_empty() {
        let (w, h) = (size[0] as usize, size[1] as usize);
        let mut index = vec![0u32; w * h];
        for (i, c) in charts.iter().enumerate() {
            let [x0, y0, x1, y1] = c.rect;
            for y in y0.min(size[1])..y1.min(size[1]) {
                for x in x0.min(size[0])..x1.min(size[0]) {
                    index[y as usize * w + x as usize] = i as u32 + 1;
                }
            }
        }
        // Rings: an empty texel takes a neighbour's entry, left, right,
        // up, then down, from the ring before.
        for _ in 0..REACH {
            let before = index.clone();
            for y in 0..h {
                for x in 0..w {
                    if before[y * w + x] != 0 {
                        continue;
                    }
                    let near = [
                        (x > 0).then(|| before[y * w + x - 1]),
                        (x + 1 < w).then(|| before[y * w + x + 1]),
                        (y > 0).then(|| before[(y - 1) * w + x]),
                        (y + 1 < h).then(|| before[(y + 1) * w + x]),
                    ];
                    if let Some(e) = near.into_iter().flatten().find(|&e| e != 0) {
                        index[y * w + x] = e;
                    }
                }
            }
        }
        for y in 0..h {
            let row = ((rows as usize + y) * width as usize)..((rows as usize + y) * width as usize + w);
            words[row].copy_from_slice(&index[y * w..(y + 1) * w]);
        }
    }
    RemapTexels { width, height, words }
}

impl RemapTexels {
    /// What the arm computes from it (`xps_lm_packed`): `uv` on the bundle
    /// page. The CPU's reference of the shader.
    pub fn remap(&self, uv: [f32; 2]) -> [f32; 2] {
        let word = |l: u32| self.words[l as usize];
        let rows = word(0);
        let size = [word(1), word(2)];
        let t = retail_texel(uv, size);
        let e = self.words[((rows + t[1]) * self.width + t[0]) as usize];
        let l = REMAP_HEADER + 4 * e;
        let f = |j: u32| f32::from_bits(word(l + j));
        [uv[0] * f(0) + f(2), uv[1] * f(1) + f(3)]
    }
}

#[cfg(test)]
mod tests;
