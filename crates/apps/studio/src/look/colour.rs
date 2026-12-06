//! Colour evidence for the look flow (docs/apps/studio/concepts.md, "Flow 3",
//! "Rank"): Oklab, a histogram over fixed bins, and the distance between two
//! histograms.
//!
//! | Piece | Rule |
//! |---|---|
//! | Space | sRGB 8-bit to linear to Oklab (Ottosson's matrices) |
//! | Bins | [`BINS`] a side: L over 0..1, a and b over ±[`AB`], clamped. Each bin keeps its pixel count and the mean Oklab of its pixels |
//! | Distance | share-weighted mean, over one histogram's bins, of the Oklab distance to the other's nearest bin mean; the mean of both directions |
//! | Swatch | a material's base map under the unit white preview light, all texels |
//!
//! Lit colours are evidence for a shortlist, never a recovered base
//! texture.

use std::collections::BTreeMap;

use serde_json::{Value, json};

/// Bins a side of the Oklab cube.
pub const BINS: u32 = 8;
/// The a and b range the bins cover, each way from zero.
pub const AB: f32 = 0.4;
/// How a swatch is made from a base map: part of every look digest.
pub const SWATCH_RECIPE: &str = "look-swatch/1: base map texels, unit white light, no lift";

/// An sRGB byte as a linear level.
pub fn linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// A linear level as an sRGB byte.
pub fn encode(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 { 12.92 * c } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

/// sRGB to Oklab.
pub fn oklab(rgb: [u8; 3]) -> [f32; 3] {
    let (r, g, b) = (linear(rgb[0]), linear(rgb[1]), linear(rgb[2]));
    let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_99 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// Oklab to sRGB, clamped.
pub fn srgb(lab: [f32; 3]) -> [u8; 3] {
    let l = lab[0] + 0.396_337_78 * lab[1] + 0.215_803_76 * lab[2];
    let m = lab[0] - 0.105_561_346 * lab[1] - 0.063_854_17 * lab[2];
    let s = lab[0] - 0.089_484_18 * lab[1] - 1.291_485_5 * lab[2];
    let (l, m, s) = (l * l * l, m * m * m, s * s * s);
    [
        encode(4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s),
        encode(-1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s),
        encode(-0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s),
    ]
}

/// `#rrggbb`.
pub fn hex(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

fn bin_of(lab: [f32; 3]) -> u32 {
    let n = BINS as f32;
    let at = |v: f32, lo: f32, hi: f32| (((v - lo) / (hi - lo) * n).floor() as i32).clamp(0, BINS as i32 - 1) as u32;
    let (l, a, b) = (at(lab[0], 0.0, 1.0), at(lab[1], -AB, AB), at(lab[2], -AB, AB));
    (l * BINS + a) * BINS + b
}

/// One occupied bin.
#[derive(Clone, Debug, PartialEq)]
pub struct Bin {
    pub index: u32,
    pub count: u64,
    /// The mean Oklab of its pixels.
    pub mean: [f32; 3],
}

/// Pixels' colours over the fixed bins, by bin index.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Histogram {
    pub bins: Vec<Bin>,
    pub total: u64,
}

impl Histogram {
    pub fn of(colours: impl IntoIterator<Item = [u8; 3]>) -> Histogram {
        let mut acc: BTreeMap<u32, (u64, [f64; 3])> = BTreeMap::new();
        for rgb in colours {
            let lab = oklab(rgb);
            let e = acc.entry(bin_of(lab)).or_insert((0, [0.0; 3]));
            e.0 += 1;
            for k in 0..3 {
                e.1[k] += f64::from(lab[k]);
            }
        }
        Self::from_acc(acc)
    }

    fn from_acc(acc: BTreeMap<u32, (u64, [f64; 3])>) -> Histogram {
        let bins: Vec<Bin> = acc
            .into_iter()
            .map(|(index, (count, sum))| Bin { index, count, mean: sum.map(|s| (s / count as f64) as f32) })
            .collect();
        let total = bins.iter().map(|b| b.count).sum();
        Histogram { bins, total }
    }

    /// Several histograms pooled, each pixel counting once.
    pub fn pool<'a>(parts: impl IntoIterator<Item = &'a Histogram>) -> Histogram {
        let mut acc: BTreeMap<u32, (u64, [f64; 3])> = BTreeMap::new();
        for h in parts {
            for b in &h.bins {
                let e = acc.entry(b.index).or_insert((0, [0.0; 3]));
                e.0 += b.count;
                for k in 0..3 {
                    e.1[k] += f64::from(b.mean[k]) * b.count as f64;
                }
            }
        }
        Self::from_acc(acc)
    }

    pub fn is_empty(&self) -> bool {
        self.total == 0
    }

    /// The mean Oklab of every pixel.
    pub fn mean(&self) -> [f32; 3] {
        if self.total == 0 {
            return [0.0; 3];
        }
        let mut sum = [0.0f64; 3];
        for b in &self.bins {
            for k in 0..3 {
                sum[k] += f64::from(b.mean[k]) * b.count as f64;
            }
        }
        sum.map(|s| (s / self.total as f64) as f32)
    }

    /// The mean colour, the pixel count and the largest bins' shares.
    pub fn json(&self) -> Value {
        let mut top: Vec<&Bin> = self.bins.iter().collect();
        top.sort_by(|a, b| b.count.cmp(&a.count).then(a.index.cmp(&b.index)));
        json!({
            "pixels": self.total,
            "mean": hex(srgb(self.mean())),
            "bins": top.iter().take(4).map(|b| json!({
                "colour": hex(srgb(b.mean)),
                "share": round3(b.count as f32 / self.total.max(1) as f32),
            })).collect::<Vec<_>>(),
        })
    }
}

/// Three decimals, so a report reads the same each time.
pub fn round3(v: f32) -> f32 {
    (v * 1000.0).round() / 1000.0
}

fn gap(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn one_way(from: &Histogram, to: &Histogram) -> f32 {
    let total = from.total.max(1) as f32;
    from.bins
        .iter()
        .map(|b| {
            let near = to.bins.iter().map(|t| gap(b.mean, t.mean)).fold(f32::INFINITY, f32::min);
            b.count as f32 / total * near
        })
        .sum()
}

/// The histograms' distance (module docs); `None` when either is empty.
pub fn distance(a: &Histogram, b: &Histogram) -> Option<f32> {
    if a.is_empty() || b.is_empty() {
        return None;
    }
    Some((one_way(a, b) + one_way(b, a)) / 2.0)
}

/// A material's colours as the look flow ranks them.
#[derive(Clone, Debug, PartialEq)]
pub struct Swatch {
    pub hist: Histogram,
    /// Where it was read: a disc map and shader path, or a test's name.
    pub source: String,
}

impl Swatch {
    /// The swatch of a base map's RGBA8 texels ([`SWATCH_RECIPE`]).
    pub fn of_rgba(rgba: &[u8], source: impl Into<String>) -> Swatch {
        Swatch { hist: Histogram::of(rgba.chunks_exact(4).map(|p| [p[0], p[1], p[2]])), source: source.into() }
    }
}

/// Swatches by material name (`starter/<name>`).
pub type Swatches = BTreeMap<String, Swatch>;
