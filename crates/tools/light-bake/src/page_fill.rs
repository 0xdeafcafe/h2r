//! The fit's fill on the bake's pages (gpu-lightmaps.md, "The bake",
//! step 6; live-gi.md, "Calibration and the fill"). The fit scales the
//! disc's sources under retail where retail holds light they do not
//! explain, and its fill is that light. The fill is known per receiver,
//! at a retail page texel of level 0 or 1 (`At::Texel`); the bake's page
//! has the same coordinates at its own size. A baked texel takes the fill
//! of the receiver under its centre on the same chart, or the nearest one
//! of its chart within [`REACH`] receiver texels, and adds it to its
//! `ambient`. The fill has no direction: the texel's vectors keep their
//! gradient, so they shrink by the share of `ambient` the fill is.
use crate::accumulate::BakedPage;
use crate::receivers::Page;
use crate::transport::{At, Receiver};
use crate::{PageSpec, V3};
use std::collections::HashMap;

/// How far, in receiver texels, a baked texel looks for a receiver of its
/// chart: a chart edge's texels have none under them at level 1.
pub const REACH: i64 = 2;

/// One page's receivers' fill, on the receivers' grid.
struct Grid {
    size: [u32; 2],
    /// Per receiver texel, row-major: its chart and fill.
    cells: Vec<Option<(u32, V3)>>,
}

/// The fill of every page, by the page's number in the mesh.
#[derive(Default)]
pub struct PageFill {
    pages: HashMap<u32, Grid>,
}

impl PageFill {
    /// `fill` is each of `receivers`' fill in page units
    /// (`cache::Baseline::page_fill`); the receivers read the pages'
    /// level `level` (0, or 1 for a BSP over the receiver cap), each level
    /// the one above halved and rounded up. A receiver lit per vertex, or on
    /// a page `pages` lacks, has no place on a page and is left out.
    pub fn new(receivers: &[Receiver], fill: &[V3], level: u32, pages: &[PageSpec]) -> Self {
        let mut grids: HashMap<u32, Grid> = pages
            .iter()
            .map(|p| {
                let size = p.size.map(|s| (0..level).fold(s, |s, _| s.div_ceil(2)).max(1));
                let cells = vec![None; (size[0] * size[1]) as usize];
                (p.index, Grid { size, cells })
            })
            .collect();
        for (r, f) in receivers.iter().zip(fill) {
            let At::Texel { page, x, y } = r.at else {
                continue;
            };
            let Some(g) = grids.get_mut(&page) else {
                continue;
            };
            let (x, y) = (u32::from(x), u32::from(y));
            if x < g.size[0] && y < g.size[1] {
                g.cells[(y * g.size[0] + x) as usize] = Some((r.chart, *f));
            }
        }
        Self { pages: grids }
    }

    /// The fill of texel `(x, y)` of chart `chart` on a page of `size`
    /// texels, page `page`: zero where no receiver of the chart is near.
    pub fn at(&self, page: u32, size: [u32; 2], x: u32, y: u32, chart: u32) -> V3 {
        let Some(g) = self.pages.get(&page) else {
            return [0.0; 3];
        };
        let to = |t: u32, from: u32, onto: u32| {
            (((f64::from(t) + 0.5) * f64::from(onto) / f64::from(from)) as i64).min(i64::from(onto) - 1)
        };
        let (cx, cy) = (to(x, size[0], g.size[0]), to(y, size[1], g.size[1]));
        let mut best: Option<(i64, V3)> = None;
        for dy in -REACH..=REACH {
            for dx in -REACH..=REACH {
                let (gx, gy) = (cx + dx, cy + dy);
                if gx < 0 || gy < 0 || gx >= i64::from(g.size[0]) || gy >= i64::from(g.size[1]) {
                    continue;
                }
                let d = dx * dx + dy * dy;
                if let Some((c, f)) = g.cells[(gy * i64::from(g.size[0]) + gx) as usize]
                    && c == chart
                    && best.is_none_or(|(b, _)| d < b)
                {
                    best = Some((d, f));
                }
            }
        }
        best.map_or([0.0; 3], |(_, f)| f)
    }

    /// Adds the fill to `baked`'s covered texels: `ambient` gains it and the
    /// vectors, stored as the gradient over `ambient`, keep their gradient.
    pub fn apply(&self, page: &Page, baked: &mut BakedPage) {
        for (i, t) in page.texels.iter().enumerate() {
            if !t.covered() {
                continue;
            }
            let (x, y) = (i as u32 % page.size[0], i as u32 / page.size[0]);
            let f = self.at(page.index, page.size, x, y, t.chart);
            for c in 0..3 {
                let (a, fc) = (baked.ambient[i][c], f[c].max(0.0));
                let lit = a + fc;
                if fc > 0.0 && lit > 0.0 {
                    let keep = a / lit;
                    let v = &mut baked.sh[c][i];
                    v[0] *= keep;
                    v[1] *= keep;
                    v[2] *= keep;
                }
                baked.ambient[i][c] = lit;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::receivers::Texel;

    fn receiver(page: u32, x: u16, y: u16, chart: u32) -> Receiver {
        Receiver {
            position: [0.0; 3],
            normal: [0.0, 0.0, 1.0],
            geometric: [0.0, 0.0, 1.0],
            cluster: 0,
            chart,
            at: At::Texel { page, x, y },
        }
    }

    #[test]
    fn a_texel_takes_the_fill_under_it_on_its_chart() {
        // A 4 by 2 page whose receivers read level 1: a 2 by 1 grid, one
        // chart a cell.
        let receivers = [receiver(3, 0, 0, 7), receiver(3, 1, 0, 8)];
        let fill = [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]];
        let p = PageFill::new(&receivers, &fill, 1, &[PageSpec { index: 3, size: [4, 2] }]);
        assert_eq!(p.at(3, [4, 2], 0, 1, 7), [1.0, 2.0, 3.0]);
        assert_eq!(p.at(3, [4, 2], 3, 0, 8), [4.0, 5.0, 6.0]);
        // A Final page at twice the size reads the same receivers.
        assert_eq!(p.at(3, [8, 4], 7, 3, 8), [4.0, 5.0, 6.0]);
        // Another chart over the cell takes its own chart's nearest.
        assert_eq!(p.at(3, [4, 2], 3, 0, 7), [1.0, 2.0, 3.0]);
        // No receiver of the chart, or no such page: no fill.
        assert_eq!(p.at(3, [4, 2], 0, 0, 9), [0.0; 3]);
        assert_eq!(p.at(4, [4, 2], 0, 0, 7), [0.0; 3]);
    }

    #[test]
    fn the_fill_adds_to_ambient_and_keeps_the_gradient() {
        let receivers = [receiver(0, 0, 0, 0)];
        let p = PageFill::new(&receivers, &[[0.3, 0.0, 0.1]], 0, &[PageSpec { index: 0, size: [2, 1] }]);
        let covered = Texel { tri: 0, chart: 0, ..Texel::EMPTY };
        let page = Page {
            index: 0,
            size: [2, 1],
            texels: vec![covered, Texel::EMPTY],
            footprints: None,
        };
        let mut baked = BakedPage {
            ambient: vec![[0.1, 0.2, 0.0], [0.0; 3]],
            sh: std::array::from_fn(|_| vec![[0.4, -0.2, 0.0, 0.0], [0.0; 4]]),
            sun: vec![[0.0; 4]; 2],
            buried: vec![0.0; 2],
            variance: vec![-1.0; 2],
            samples: 0,
            denoised: false,
        };
        p.apply(&page, &mut baked);
        let near = |a: f32, b: f32| (a - b).abs() < 1e-6;
        assert!(near(baked.ambient[0][0], 0.4) && near(baked.ambient[0][1], 0.2) && near(baked.ambient[0][2], 0.1));
        // Red's gradient, 0.4 * 0.1 = 0.04 of irradiance, over 0.4 now.
        assert!(near(baked.sh[0][0][0] * baked.ambient[0][0], 0.4 * 0.1));
        assert_eq!(baked.sh[1][0], [0.4, -0.2, 0.0, 0.0], "green has no fill");
        assert_eq!(baked.ambient[1], [0.0; 3], "an uncovered texel is left");
    }
}
