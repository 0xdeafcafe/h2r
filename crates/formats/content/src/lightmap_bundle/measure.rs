//! What a baked [`Bundle`] holds, counted: which texels of each page carry
//! light, the rectangle that holds them, and how the sun stands to the
//! ambient (docs/rewrites/native-render/lighting/lighting-tiers.md, slice 0;
//! the numbers are in docs/rewrites/native-render/notes/2026-12-06-lightmap-measure.md).
//! `h2 lighting measure` prints it.
//!
//! A bundle does not mark its covered texels. A texel is *populated* when
//! its `ambient` is not black: the bake's covered texels and the gutter
//! the finish spreads around each chart (`light_bake::finish`). So
//! `populated` reads a little above the census's covered texels
//! (`h2 lighting lightmaps --census`), by the gutter.
//!
//! The sun is read on the texel's flat normal, the one `ambient` is
//! irradiance on: `D = k * max(0, sun.z) * V` against `I = ambient`, both
//! as luminance ([`LUMINANCE`]), averaged over the populated texels. That
//! is the arm's `light(n = z)` of Retail (gpu-lightmaps.md, "What layer 3
//! draws"), without the vectors.
use super::{Basis, Bundle, Level, irradiance::LUMINANCE, rgb9e5_unpack, snorm8_unpack};

/// One page at mip 0.
#[derive(Clone, Debug, PartialEq)]
pub struct PageMeasure {
    pub index: u32,
    pub width: u32,
    pub height: u32,
    /// Texels whose `ambient` is not black.
    pub populated: u64,
    /// The smallest texel rectangle `[x0, y0, x1, y1)` that holds every
    /// populated texel; `None` for a black page.
    pub rect: Option<[u32; 4]>,
}

impl PageMeasure {
    pub fn texels(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    /// Texels in [`PageMeasure::rect`].
    pub fn rect_texels(&self) -> u64 {
        self.rect
            .map_or(0, |r| u64::from(r[2] - r[0]) * u64::from(r[3] - r[1]))
    }
}

/// One sun's layer over the populated texels.
#[derive(Clone, Debug, PartialEq)]
pub struct SunMeasure {
    /// The manifest's `k`: the sun's colour in the units of `ambient`.
    pub k: [f32; 3],
    pub k_luminance: f32,
    /// Mean of `max(0, sun.z) * V` over the populated texels.
    pub mean_lit: f64,
    /// Populated texels facing the sun (`sun.z > 0`).
    pub facing: u64,
    /// Of those, the ones with `V` exactly 0, exactly 1 and between: the
    /// penumbra and edge texels of the baked shadow.
    pub v_zero: u64,
    pub v_one: u64,
    pub v_between: u64,
}

/// A bundle's counts, over its pages at mip 0.
#[derive(Clone, Debug, PartialEq)]
pub struct Measure {
    pub map: String,
    pub bsp: u16,
    pub tier: String,
    pub scale: u8,
    pub pages: Vec<PageMeasure>,
    /// Mean luminance of `ambient` over the populated texels.
    pub mean_ambient: f64,
    /// Mean luminance of the sun term, summed over the suns, over the
    /// populated texels: `D`.
    pub mean_sun: f64,
    pub suns: Vec<SunMeasure>,
    /// Bytes of every layer blob the manifest lists, mips included.
    pub layer_bytes: u64,
}

impl Measure {
    pub fn page_texels(&self) -> u64 {
        self.pages.iter().map(PageMeasure::texels).sum()
    }

    pub fn populated(&self) -> u64 {
        self.pages.iter().map(|p| p.populated).sum()
    }

    pub fn rect_texels(&self) -> u64 {
        self.pages.iter().map(PageMeasure::rect_texels).sum()
    }

    /// `D / (D + I)`: the share of the flat-normal light that is the sun.
    pub fn sun_share(&self) -> f64 {
        let d = self.mean_sun;
        let t = d + self.mean_ambient;
        if t > 0.0 { d / t } else { 0.0 }
    }

    /// The text `h2 lighting measure` prints for one bundle.
    pub fn report(&self, per_page: bool) -> String {
        use std::fmt::Write as _;
        let pct = |a: u64, b: u64| 100.0 * a as f64 / (b.max(1)) as f64;
        let mut s = String::new();
        let (t, p, r) = (self.page_texels(), self.populated(), self.rect_texels());
        let _ = writeln!(
            s,
            "{} BSP {} ({}, scale {}): {} pages, {t} page texels, {p} populated ({:.1}%), {r} in the populated rectangles ({:.1}%); {} bytes in layers",
            self.map,
            self.bsp,
            self.tier,
            self.scale,
            self.pages.len(),
            pct(p, t),
            pct(r, t),
            self.layer_bytes
        );
        if per_page {
            for g in &self.pages {
                let rect = g.rect.map_or_else(
                    || "black".to_owned(),
                    |r| {
                        format!(
                            "rect [{}, {}]-[{}, {}) {} texels ({:.1}%)",
                            r[0],
                            r[1],
                            r[2],
                            r[3],
                            g.rect_texels(),
                            pct(g.rect_texels(), g.texels())
                        )
                    },
                );
                let _ = writeln!(
                    s,
                    "  page {}: {}x{}, {} populated ({:.1}%), {rect}",
                    g.index,
                    g.width,
                    g.height,
                    g.populated,
                    pct(g.populated, g.texels())
                );
            }
        }
        let _ = writeln!(
            s,
            "  ambient I {:.4}, sun D {:.4}, D / (D + I) {:.1}%",
            self.mean_ambient,
            self.mean_sun,
            100.0 * self.sun_share()
        );
        for (i, u) in self.suns.iter().enumerate() {
            let _ = writeln!(
                s,
                "  sun {i}: k [{:.3}, {:.3}, {:.3}] luminance {:.3}, k / I {:.2}, mean facing*V {:.4}; {} populated texels face it, V = 0 on {:.1}%, V = 1 on {:.1}%, between on {:.1}%",
                u.k[0],
                u.k[1],
                u.k[2],
                u.k_luminance,
                if self.mean_ambient > 0.0 { u.k_luminance as f64 / self.mean_ambient } else { 0.0 },
                u.mean_lit,
                u.facing,
                pct(u.v_zero, u.facing),
                pct(u.v_one, u.facing),
                pct(u.v_between, u.facing)
            );
        }
        s
    }
}

/// The header of [`Measure::tsv_row`].
pub const TSV_HEADER: &str = "map\tbsp\ttier\tscale\tpages\tpage_texels\tpopulated\trect_texels\tlayer_bytes\tambient\tsun\tsun_share";

impl Measure {
    pub fn tsv_row(&self) -> String {
        format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:.5}\t{:.5}\t{:.4}",
            self.map,
            self.bsp,
            self.tier,
            self.scale,
            self.pages.len(),
            self.page_texels(),
            self.populated(),
            self.rect_texels(),
            self.layer_bytes,
            self.mean_ambient,
            self.mean_sun,
            self.sun_share()
        )
    }
}

fn luminance(c: [f32; 3]) -> f32 {
    c[0] * LUMINANCE[0] + c[1] * LUMINANCE[1] + c[2] * LUMINANCE[2]
}

fn page_measure(index: u32, width: u32, height: u32, l: &Level) -> PageMeasure {
    let mut populated = 0u64;
    let mut rect: Option<[u32; 4]> = None;
    for (i, a) in l.ambient.iter().enumerate() {
        if *a & 0x07ff_ffff == 0 {
            continue;
        }
        populated += 1;
        let (x, y) = (i as u32 % width.max(1), i as u32 / width.max(1));
        rect = Some(match rect {
            None => [x, y, x + 1, y + 1],
            Some(r) => [r[0].min(x), r[1].min(y), r[2].max(x + 1), r[3].max(y + 1)],
        });
    }
    PageMeasure {
        index,
        width,
        height,
        populated,
        rect,
    }
}

/// The counts of `bundle`; `None` for a basis with no `ambient` and suns
/// to count (Halo 3's).
pub fn measure(bundle: &Bundle) -> Option<Measure> {
    let m = &bundle.manifest;
    if m.basis != Basis::Halo2 {
        return None;
    }
    let mut pages = Vec::new();
    let mut ambient = 0.0f64;
    let mut lit = vec![0.0f64; m.suns.len()];
    let mut suns: Vec<SunMeasure> = m
        .suns
        .iter()
        .map(|s| SunMeasure {
            k: s.colour,
            k_luminance: luminance(s.colour),
            mean_lit: 0.0,
            facing: 0,
            v_zero: 0,
            v_one: 0,
            v_between: 0,
        })
        .collect();
    for p in &bundle.pages {
        let Some(l) = p.mips.first() else { continue };
        pages.push(page_measure(p.index, p.width, p.height, l));
        for (i, a) in l.ambient.iter().enumerate() {
            if *a & 0x07ff_ffff == 0 {
                continue;
            }
            ambient += f64::from(luminance(rgb9e5_unpack(*a)));
            for (si, layer) in l.suns.iter().enumerate() {
                let t = layer[i];
                let (z, v) = (snorm8_unpack(t[2]), snorm8_unpack(t[3]).clamp(0.0, 1.0));
                if z > 0.0 {
                    let u = &mut suns[si];
                    u.facing += 1;
                    if v == 0.0 {
                        u.v_zero += 1;
                    } else if v >= 1.0 {
                        u.v_one += 1;
                    } else {
                        u.v_between += 1;
                    }
                    lit[si] += f64::from(z * v);
                }
            }
        }
    }
    let populated: u64 = pages.iter().map(|p| p.populated).sum();
    let n = populated.max(1) as f64;
    let mut sun = 0.0;
    for (u, l) in suns.iter_mut().zip(&lit) {
        u.mean_lit = l / n;
        sun += f64::from(u.k_luminance) * u.mean_lit;
    }
    Some(Measure {
        map: m.map.clone(),
        bsp: m.bsp,
        tier: m.tier.clone(),
        scale: m.scale,
        pages,
        mean_ambient: ambient / n,
        mean_sun: sun,
        suns,
        layer_bytes: m.layers.iter().map(|l| l.bytes).sum(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Sha256,
        lightmap_bundle::{Manifest, Page, PageShape, Sun, rgb9e5_pack, snorm8_pack},
    };

    /// A 4 x 4 page whose populated texels are the 2 x 2 at (1, 1): ambient
    /// 1, and a sun of `k` 3 straight up with `V` 1, 0, 0.5 and 1.
    fn bundle() -> Bundle {
        let mut l = Level {
            ambient: vec![0; 16],
            sh: std::array::from_fn(|_| vec![[0; 4]; 16]),
            suns: vec![vec![[0; 4]; 16]],
        };
        let up = |v: f32| [0, 0, snorm8_pack(1.0), snorm8_pack(v)];
        for (i, v) in [(5, 1.0), (6, 0.0), (9, 0.5), (10, 1.0)] {
            l.ambient[i] = rgb9e5_pack([1.0, 1.0, 1.0]);
            l.suns[0][i] = up(v);
        }
        let mut manifest = Manifest::new(
            "m",
            0,
            0,
            0,
            Sha256::of(b""),
            "standard",
            1,
            vec![Sun {
                sky: 0,
                light: 0,
                direction: [0.0, 0.0, 1.0],
                colour: [3.0, 3.0, 3.0],
            }],
        );
        manifest.pages = vec![PageShape {
            index: 7,
            width: 4,
            height: 4,
            mips: 1,
            shade: None,
        }];
        Bundle {
            manifest,
            pages: vec![Page {
                index: 7,
                width: 4,
                height: 4,
                mips: vec![l],
                shade: None,
            }],
            sh_pages: Vec::new(),
            streams: Vec::new(),
        }
    }

    #[test]
    fn a_pages_populated_texels_and_their_rectangle_are_counted() {
        let m = measure(&bundle()).unwrap();
        let p = &m.pages[0];
        assert_eq!((p.index, p.populated), (7, 4));
        assert_eq!(p.rect, Some([1, 1, 3, 3]));
        assert_eq!((p.texels(), p.rect_texels()), (16, 4));
        assert_eq!((m.page_texels(), m.populated(), m.rect_texels()), (16, 4, 4));
    }

    #[test]
    fn the_sun_is_weighed_against_the_ambient_on_populated_texels_only() {
        let m = measure(&bundle()).unwrap();
        assert!((m.mean_ambient - 1.0).abs() < 1e-3, "{}", m.mean_ambient);
        let u = &m.suns[0];
        assert_eq!((u.facing, u.v_zero, u.v_one, u.v_between), (4, 1, 2, 1));
        // mean of facing * V = (1 + 0 + 0.5 + 1) / 4, k luminance 3
        assert!((u.mean_lit - 0.625).abs() < 0.01, "{}", u.mean_lit);
        assert!((m.mean_sun - 3.0 * 0.625).abs() < 0.05, "{}", m.mean_sun);
        assert!((m.sun_share() - 1.875 / 2.875).abs() < 0.02, "{}", m.sun_share());
    }

    #[test]
    fn a_black_page_has_no_rectangle_and_the_report_names_the_counts() {
        let mut b = bundle();
        b.pages.push(Page {
            index: 8,
            width: 2,
            height: 2,
            mips: vec![Level {
                ambient: vec![0; 4],
                sh: std::array::from_fn(|_| vec![[0; 4]; 4]),
                suns: vec![vec![[0; 4]; 4]],
            }],
            shade: None,
        });
        let m = measure(&b).unwrap();
        assert_eq!(m.pages[1].rect, None);
        let text = m.report(true);
        for want in [
            "2 pages, 20 page texels, 4 populated (20.0%)",
            "page 8: 2x2, 0 populated (0.0%), black",
            "rect [1, 1]-[3, 3) 4 texels (25.0%)",
            "V = 0 on 25.0%, V = 1 on 50.0%, between on 25.0%",
        ] {
            assert!(text.contains(want), "{want:?} not in\n{text}");
        }
    }

    #[test]
    fn a_halo3_bundle_has_nothing_to_measure() {
        let mut b = bundle();
        b.manifest.basis = Basis::Halo3;
        assert!(measure(&b).is_none());
    }
}
