//! What keeps the weather out: the highest thing over each cell of a level,
//! seen straight down (docs/engine/native-render/post/weather.md, "Roofs").
//! Nothing falls at a place that is under it.
use std::sync::Arc;

/// The most cells a side.
pub const SIDE: u32 = 1024;
/// The smallest a cell is, in world units.
pub const CELL: f32 = 0.25;
/// The height of a cell with nothing in it.
pub const NOTHING: f32 = -1.0e6;

/// A place of a level's that is kept dry by hand: nothing falls under its
/// ceiling, inside its outline.
#[derive(Clone, Debug, PartialEq)]
pub struct Cover {
    /// Its corners seen from above, in order.
    pub outline: Vec<[f32; 2]>,
    pub ceiling: f32,
}

/// The heights, x first.
#[derive(Clone, Debug, PartialEq)]
pub struct Roofs {
    pub low: [f32; 2],
    pub cell: f32,
    pub size: [u32; 2],
    pub heights: Arc<[f32]>,
}

type Triangle = [[f32; 3]; 3];

/// The box round places seen from above.
fn bounds(places: impl Iterator<Item = [f32; 2]>) -> Option<([f32; 2], [f32; 2])> {
    places.filter(|p| p.iter().all(|v| v.is_finite())).fold(None, |held, p| {
        let (lo, hi) = held.unwrap_or((p, p));
        Some(([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]))
    })
}

impl Roofs {
    fn empty(lo: [f32; 2], hi: [f32; 2]) -> Self {
        let across = (hi[0] - lo[0]).max(hi[1] - lo[1]);
        let cell = (across / (SIDE - 1) as f32).max(CELL);
        let size = [0, 1].map(|a| (((hi[a] - lo[a]) / cell).floor() as u32 + 1).min(SIDE));
        Self { low: lo, cell, size, heights: vec![NOTHING; (size[0] * size[1]) as usize].into() }
    }

    /// Of a level's triangles as they stand; `None` with none.
    pub fn new(triangles: impl Iterator<Item = Triangle> + Clone) -> Option<Self> {
        let (lo, hi) = bounds(triangles.clone().flatten().map(|p| [p[0], p[1]]))?;
        let mut out = Self::empty(lo, hi);
        let mut heights = out.heights.to_vec();
        for t in triangles {
            out.stand(&mut heights, &t);
        }
        out.heights = heights.into();
        Some(out)
    }

    /// The cells from one place to another along `axis`, held inside.
    fn cells(&self, axis: usize, from: f32, to: f32) -> std::ops::Range<u32> {
        let at = |v: f32| ((v - self.low[axis]) / self.cell).max(0.0);
        let first = (at(from) - 0.5).ceil().max(0.0) as u32;
        let last = ((at(to) - 0.5).floor() + 1.0).max(0.0) as u32;
        first..last.min(self.size[axis])
    }

    /// Raises the cells whose middle is under `t`.
    fn stand(&self, heights: &mut [f32], t: &Triangle) {
        if !t.iter().flatten().all(|v| v.is_finite()) {
            return;
        }
        let [a, b, c] = *t;
        let (ab, ac) = ([b[0] - a[0], b[1] - a[1]], [c[0] - a[0], c[1] - a[1]]);
        let area = ab[0] * ac[1] - ab[1] * ac[0];
        // A wall has no top of its own.
        if area.abs() < 1e-9 {
            return;
        }
        let least = |axis: usize| a[axis].min(b[axis]).min(c[axis]);
        let most = |axis: usize| a[axis].max(b[axis]).max(c[axis]);
        for y in self.cells(1, least(1), most(1)) {
            let py = self.low[1] + (y as f32 + 0.5) * self.cell - a[1];
            for x in self.cells(0, least(0), most(0)) {
                let px = self.low[0] + (x as f32 + 0.5) * self.cell - a[0];
                let u = (px * ac[1] - py * ac[0]) / area;
                let v = (ab[0] * py - ab[1] * px) / area;
                if u < 0.0 || v < 0.0 || u + v > 1.0 {
                    continue;
                }
                let z = a[2] + u * (b[2] - a[2]) + v * (c[2] - a[2]);
                let held = &mut heights[(y * self.size[0] + x) as usize];
                *held = held.max(z);
            }
        }
    }

    /// Those of a level with the places it keeps dry by hand as well; `None`
    /// with neither.
    pub fn with(level: Option<&Self>, covers: &[Cover]) -> Option<Self> {
        if covers.is_empty() {
            return level.cloned();
        }
        let mut out = match level {
            Some(level) => level.clone(),
            None => {
                let (lo, hi) = bounds(covers.iter().flat_map(|c| c.outline.iter().copied()))?;
                Self::empty(lo, hi)
            }
        };
        let mut heights = out.heights.to_vec();
        for cover in covers {
            out.keep_out(&mut heights, cover);
        }
        out.heights = heights.into();
        Some(out)
    }

    fn keep_out(&self, heights: &mut [f32], cover: &Cover) {
        let Some((lo, hi)) = bounds(cover.outline.iter().copied()) else { return };
        if !cover.ceiling.is_finite() {
            return;
        }
        for y in self.cells(1, lo[1], hi[1]) {
            let py = self.low[1] + (y as f32 + 0.5) * self.cell;
            for x in self.cells(0, lo[0], hi[0]) {
                let px = self.low[0] + (x as f32 + 0.5) * self.cell;
                if inside(&cover.outline, [px, py]) {
                    let held = &mut heights[(y * self.size[0] + x) as usize];
                    *held = held.max(cover.ceiling);
                }
            }
        }
    }

    /// The height over a place, [`NOTHING`] past the level's edge.
    pub fn over(&self, at: [f32; 2]) -> f32 {
        let cell = [0, 1].map(|a| ((at[a] - self.low[a]) / self.cell).floor());
        if (0..2).any(|a| cell[a] < 0.0 || cell[a] >= self.size[a] as f32) {
            return NOTHING;
        }
        self.heights[(cell[1] as u32 * self.size[0] + cell[0] as u32) as usize]
    }

    /// Whether the weather comes to a place, as the shader's `open_at` says.
    pub fn open(&self, at: [f32; 3]) -> bool {
        at[2] >= self.over([at[0], at[1]]) - 0.1
    }
}

/// Whether a place is inside an outline: a line from it crosses the outline's
/// sides an odd number of times.
fn inside(outline: &[[f32; 2]], at: [f32; 2]) -> bool {
    let sides = outline.iter().zip(outline.iter().cycle().skip(1));
    sides.filter(|(a, b)| (a[1] > at[1]) != (b[1] > at[1]) && at[0] < (b[0] - a[0]) * (at[1] - a[1]) / (b[1] - a[1]) + a[0]).count() % 2 == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(lo: [f32; 2], hi: [f32; 2], z: f32) -> [Triangle; 2] {
        let [a, b, c, d] = [[lo[0], lo[1], z], [hi[0], lo[1], z], [hi[0], hi[1], z], [lo[0], hi[1], z]];
        [[a, b, c], [a, c, d]]
    }

    fn house() -> Roofs {
        let level = [flat([0.0; 2], [40.0; 2], 0.0), flat([10.0; 2], [20.0; 2], 4.0)].concat();
        Roofs::new(level.into_iter()).unwrap()
    }

    #[test]
    fn it_is_dry_under_a_roof_and_wet_on_it_and_beside_it() {
        let roofs = house();
        assert!(!roofs.open([15.0, 15.0, 1.0]));
        assert!(roofs.open([15.0, 15.0, 4.0]) && roofs.open([15.0, 15.0, 9.0]), "on it and over it");
        assert!(roofs.open([5.0, 15.0, 0.0]) && roofs.open([30.0, 30.0, 1.0]));
        assert!(roofs.open([-5.0, 15.0, -50.0]), "past the level nothing keeps it out");
    }

    #[test]
    fn a_large_level_has_larger_cells_and_no_more_of_them() {
        let roofs = Roofs::new(flat([0.0; 2], [2000.0, 500.0], 1.0).into_iter()).unwrap();
        assert!(roofs.size[0] <= SIDE && roofs.size[1] <= SIDE && roofs.cell > CELL);
        assert_eq!(roofs.heights.len(), (roofs.size[0] * roofs.size[1]) as usize);
        assert_eq!(roofs.over([1000.0, 250.0]), 1.0);
        assert_eq!(roofs.over([1999.0, 499.0]), 1.0);
    }

    #[test]
    fn a_dry_place_keeps_it_out_with_a_level_and_without_one() {
        let cover = Cover { outline: vec![[25.0, 25.0], [35.0, 25.0], [35.0, 35.0], [25.0, 35.0]], ceiling: 6.0 };
        for roofs in [Roofs::with(Some(&house()), &[cover.clone()]), Roofs::with(None, &[cover.clone()])] {
            let roofs = roofs.unwrap();
            assert!(!roofs.open([30.0, 30.0, 5.0]) && roofs.open([30.0, 30.0, 6.5]) && roofs.open([22.0, 30.0, 1.0]));
        }
        assert_eq!(Roofs::with(None, &[]), None);
        assert!(!Roofs::with(Some(&house()), &[cover]).unwrap().open([15.0, 15.0, 1.0]), "the roof is still there");
    }

    #[test]
    fn a_wall_and_a_broken_triangle_are_no_roof() {
        let wall = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 0.0, 9.0]];
        let broken = [[0.0, 0.0, f32::NAN], [10.0, 0.0, 0.0], [10.0, 10.0, 9.0]];
        let roofs = Roofs::new([wall, broken].into_iter().chain(flat([0.0; 2], [10.0; 2], 0.0))).unwrap();
        assert!(roofs.heights.iter().all(|z| *z == 0.0 || *z == NOTHING));
    }
}
