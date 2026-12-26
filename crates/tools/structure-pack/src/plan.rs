//! A level seen from above, as square cells: how far each is from the edge
//! of a region, which cells hang together, and the outline round some.

use game_markers::area::hull;
use mesh_edit::math::Vec3;

/// The most cells a grid has; a wider level gets coarser ones.
const MOST: f32 = 6_000_000.0;
/// Far more cells than any grid is wide.
const FAR: f32 = 1e12;

#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Grid {
    pub low: [f32; 2],
    pub cell: f32,
    pub size: [usize; 2],
}

impl Grid {
    /// Cells of `cell` units over a box, with `rim` units clear all round.
    pub fn over(bounds: &[Vec3; 2], cell: f32, rim: f32) -> Grid {
        let low = [bounds[0][0] - rim, bounds[0][1] - rim];
        let wide = [bounds[1][0] + rim - low[0], bounds[1][1] + rim - low[1]];
        let cell = cell.max((wide[0] * wide[1] / MOST).sqrt());
        Grid {
            low,
            cell,
            size: wide.map(|w| (w / cell).ceil().max(1.0) as usize + 1),
        }
    }

    pub fn len(&self) -> usize {
        self.size[0] * self.size[1]
    }

    /// The cell a point is over.
    pub fn at(&self, p: Vec3) -> Option<usize> {
        let k = [0, 1].map(|k| ((p[k] - self.low[k]) / self.cell).floor());
        (k[0] >= 0.0 && k[1] >= 0.0 && k[0] < self.size[0] as f32 && k[1] < self.size[1] as f32)
            .then(|| k[1] as usize * self.size[0] + k[0] as usize)
    }

    pub fn middle(&self, cell: usize) -> [f32; 2] {
        let along = |k: usize, i: usize| self.low[k] + (i as f32 + 0.5) * self.cell;
        [along(0, cell % self.size[0]), along(1, cell / self.size[0])]
    }

    /// Every cell a triangle is over, and between which heights it is there.
    pub fn cover(&self, p: [Vec3; 3], mut each: impl FnMut(usize, f32, f32)) {
        let span = |k: usize| {
            let low = p.iter().map(|p| p[k]).fold(f32::INFINITY, f32::min);
            let high = p.iter().map(|p| p[k]).fold(f32::NEG_INFINITY, f32::max);
            let index = |x: f32| ((x - self.low[k]) / self.cell).floor();
            let (first, last) = (
                index(low).max(0.0),
                index(high).min(self.size[k] as f32 - 1.0),
            );
            (first <= last).then(|| first as usize..=last as usize)
        };
        let (Some(columns), Some(rows)) = (span(0), span(1)) else {
            return;
        };
        let (mut row, mut cell, mut half) = (Vec::new(), Vec::new(), Vec::new());
        for y in rows {
            let low = self.low[1] + y as f32 * self.cell;
            clip(&p, 1, low, low + self.cell, &mut half, &mut row);
            for x in columns.clone() {
                let low = self.low[0] + x as f32 * self.cell;
                clip(&row, 0, low, low + self.cell, &mut half, &mut cell);
                if cell.is_empty() {
                    continue;
                }
                let bottom = cell
                    .iter()
                    .map(|p: &Vec3| p[2])
                    .fold(f32::INFINITY, f32::min);
                let top = cell
                    .iter()
                    .map(|p: &Vec3| p[2])
                    .fold(f32::NEG_INFINITY, f32::max);
                each(y * self.size[0] + x, bottom, top);
            }
        }
    }

    /// The cells touching a cell, those at its sides first.
    pub fn round(&self, cell: usize) -> impl Iterator<Item = usize> + use<> {
        const WAYS: [[isize; 2]; 8] = [
            [1, 0],
            [-1, 0],
            [0, 1],
            [0, -1],
            [1, 1],
            [-1, 1],
            [1, -1],
            [-1, -1],
        ];
        let [w, h] = self.size;
        let (x, y) = (cell % w, cell / w);
        WAYS.into_iter().filter_map(move |[dx, dy]| {
            let (x, y) = (x.checked_add_signed(dx)?, y.checked_add_signed(dy)?);
            (x < w && y < h).then_some(y * w + x)
        })
    }

    /// How far each marked cell is from the nearest one that is not, in
    /// units, middle to middle. Outside the grid nothing is marked, and a
    /// grid has a clear rim.
    pub fn depth(&self, marked: &[bool]) -> Vec<f32> {
        let [w, h] = self.size;
        let mut out: Vec<f32> = marked.iter().map(|m| if *m { FAR } else { 0.0 }).collect();
        let mut line = Vec::new();
        for x in 0..w {
            line.clear();
            line.extend((0..h).map(|y| out[y * w + x]));
            for (y, d) in lowest(&line).into_iter().enumerate() {
                out[y * w + x] = d;
            }
        }
        for row in out.chunks_exact_mut(w) {
            let d = lowest(row);
            row.copy_from_slice(&d);
        }
        out.iter_mut().for_each(|d| *d = d.sqrt() * self.cell);
        out
    }

    /// The cells within `far` units of a marked one.
    pub fn grown(&self, marked: &[bool], far: f32) -> Vec<bool> {
        let clear: Vec<bool> = marked.iter().map(|m| !m).collect();
        self.depth(&clear).iter().map(|d| *d <= far).collect()
    }

    /// Numbers the regions of marked cells from 1, in the order of their
    /// first cells; 0 is no region. Returns how many there are.
    pub fn regions(&self, marked: &[bool], corners: bool) -> (Vec<u32>, usize) {
        let mut out = vec![0; marked.len()];
        let (mut count, mut next) = (0, Vec::new());
        for first in 0..marked.len() {
            if !marked[first] || out[first] != 0 {
                continue;
            }
            count += 1;
            out[first] = count as u32;
            next.push(first);
            while let Some(cell) = next.pop() {
                for n in self.round(cell).take(if corners { 8 } else { 4 }) {
                    if marked[n] && out[n] == 0 {
                        out[n] = count as u32;
                        next.push(n);
                    }
                }
            }
        }
        (out, count)
    }

    /// Marks the holes of at most `area` square units.
    pub fn fill(&self, marked: &mut [bool], area: f32) {
        let clear: Vec<bool> = marked.iter().map(|m| !m).collect();
        let (regions, count) = self.regions(&clear, false);
        let mut sizes = vec![0usize; count + 1];
        regions.iter().for_each(|r| sizes[*r as usize] += 1);
        // The rim's region is the outside.
        let outside = regions[0];
        for (m, r) in marked.iter_mut().zip(&regions) {
            let small = sizes[*r as usize] as f32 * self.cell * self.cell <= area;
            *m |= *r != 0 && *r != outside && small;
        }
    }

    /// Spreads each region's number over the open cells it reaches first.
    pub fn spread(&self, regions: &mut [u32], open: &[bool]) {
        let mut edge: Vec<usize> = (0..regions.len()).filter(|c| regions[*c] != 0).collect();
        while !edge.is_empty() {
            let mut next = Vec::new();
            for cell in edge {
                // Sides only, so that a number does not slip past a corner.
                for n in self.round(cell).take(4) {
                    if open[n] && regions[n] == 0 {
                        regions[n] = regions[cell];
                        next.push(n);
                    }
                }
            }
            edge = next;
        }
    }

    /// A convex outline of at most `most` corners round some cells,
    /// counter-clockwise.
    pub fn outline(&self, cells: &[u32], most: usize) -> Vec<[f32; 2]> {
        // The first and last cell of each row are enough.
        let w = self.size[0];
        let mut rows = std::collections::BTreeMap::<usize, [usize; 2]>::new();
        for &c in cells {
            let (x, y) = (c as usize % w, c as usize / w);
            let row = rows.entry(y).or_insert([x, x]);
            *row = [row[0].min(x), row[1].max(x)];
        }
        let mut corners = Vec::with_capacity(4 * rows.len());
        for (y, [first, last]) in rows {
            for (x, y) in [(first, y), (last + 1, y), (first, y + 1), (last + 1, y + 1)] {
                corners.push([
                    self.low[0] + x as f32 * self.cell,
                    self.low[1] + y as f32 * self.cell,
                ]);
            }
        }
        let mut outline = hull(&corners);
        while outline.len() > most.max(3) {
            let Some((edge, corner)) = cheapest(&outline) else {
                break;
            };
            let after = (edge + 1) % outline.len();
            outline[edge] = corner;
            outline.remove(after);
        }
        outline
    }
}

/// The part of a polygon between two values of an axis. One with no width
/// that way counts, so a wall is over the cells it stands on.
fn clip(
    polygon: &[Vec3],
    axis: usize,
    low: f32,
    high: f32,
    half: &mut Vec<Vec3>,
    out: &mut Vec<Vec3>,
) {
    half.clear();
    cut(polygon, half, |p| p[axis] - low);
    out.clear();
    cut(half, out, |p| high - p[axis]);
}

/// The part of a polygon where `inside` is not below zero.
fn cut(polygon: &[Vec3], out: &mut Vec<Vec3>, inside: impl Fn(&Vec3) -> f32) {
    for (i, a) in polygon.iter().enumerate() {
        let b = &polygon[(i + 1) % polygon.len()];
        let (da, db) = (inside(a), inside(b));
        if da >= 0.0 {
            out.push(*a);
        }
        if (da < 0.0 && db > 0.0) || (da > 0.0 && db < 0.0) {
            out.push(mesh_edit::math::lerp(*a, *b, da / (da - db)));
        }
    }
}

/// For each place on a line, the least of `values[k] + (place - k)^2`
/// (Felzenszwalb and Huttenlocher's distance transform).
fn lowest(values: &[f32]) -> Vec<f32> {
    let n = values.len();
    let f = |k: usize| f64::from(values[k]) + (k * k) as f64;
    // The curves that are lowest somewhere, and where each starts to be.
    let (mut curves, mut starts) = (vec![0usize], vec![f64::NEG_INFINITY]);
    for k in 1..n {
        loop {
            let last = curves[curves.len() - 1];
            let meet = (f(k) - f(last)) / (2 * (k - last)) as f64;
            if meet <= starts[starts.len() - 1] {
                curves.pop();
                starts.pop();
                continue;
            }
            curves.push(k);
            starts.push(meet);
            break;
        }
    }
    let mut at = 0;
    (0..n)
        .map(|k| {
            while at + 1 < curves.len() && starts[at + 1] < k as f64 {
                at += 1;
            }
            let off = k as f32 - curves[at] as f32;
            values[curves[at]] + off * off
        })
        .collect()
}

/// The edge of a convex outline that can go for the least area more: its
/// neighbours run on until they meet at the corner returned.
fn cheapest(outline: &[[f32; 2]]) -> Option<(usize, [f32; 2])> {
    let n = outline.len();
    let mut best: Option<(f32, usize, [f32; 2])> = None;
    for edge in 0..n {
        let [a, b, c, d] = [edge + n - 1, edge, edge + 1, edge + 2].map(|i| outline[i % n]);
        let (u, v) = ([b[0] - a[0], b[1] - a[1]], [c[0] - d[0], c[1] - d[1]]);
        let turn = u[0] * v[1] - u[1] * v[0];
        // The neighbours part, or run side by side: they never meet beyond.
        if turn > -1e-6 {
            continue;
        }
        let t = ((c[0] - b[0]) * v[1] - (c[1] - b[1]) * v[0]) / turn;
        let corner = [b[0] + t * u[0], b[1] + t * u[1]];
        let more =
            0.5 * ((corner[0] - b[0]) * (c[1] - b[1]) - (corner[1] - b[1]) * (c[0] - b[0])).abs();
        if t >= 0.0 && best.is_none_or(|(least, ..)| more < least) {
            best = Some((more, edge, corner));
        }
    }
    best.map(|(_, edge, corner)| (edge, corner))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grid drawn in text, `#` marked, with row 0 first.
    fn drawn(rows: &[&str]) -> (Grid, Vec<bool>) {
        let grid = Grid {
            low: [0.0; 2],
            cell: 1.0,
            size: [rows[0].len(), rows.len()],
        };
        (
            grid,
            rows.iter()
                .flat_map(|r| r.bytes().map(|b| b == b'#'))
                .collect(),
        )
    }

    #[test]
    fn a_wall_and_a_slope_cover_the_cells_under_them() {
        let grid = Grid::over(&[[0.0; 3], [4.0, 4.0, 4.0]], 1.0, 1.0);
        assert_eq!((grid.low, grid.size), ([-1.0; 2], [7, 7]));
        // Upright, along x at y 1.5.
        let mut seen = Vec::new();
        grid.cover(
            [[0.5, 1.5, 0.0], [2.5, 1.5, 0.0], [2.5, 1.5, 3.0]],
            |c, low, high| seen.push((c, low, high)),
        );
        let cells: Vec<usize> = seen.iter().map(|s| s.0).collect();
        assert_eq!(cells, [2 * 7 + 1, 2 * 7 + 2, 2 * 7 + 3]);
        assert!(seen[0].1 == 0.0 && (seen[0].2 - 0.75).abs() < 1e-5 && seen[2].2 == 3.0);
        // Nothing off the grid, and nothing beside the triangle.
        let mut count = 0;
        grid.cover(
            [[0.0, 0.0, 0.0], [30.0, 0.0, 0.0], [0.0, 0.4, 0.0]],
            |_, _, _| count += 1,
        );
        assert!(count >= 5 && count <= 12, "{count}");
    }

    #[test]
    fn depth_is_the_way_to_the_nearest_clear_cell() {
        let (grid, marked) = drawn(&[".......", ".#####.", ".#####.", ".#####.", "......."]);
        let d = grid.depth(&marked);
        assert_eq!((d[0], d[8], d[2 * 7 + 3]), (0.0, 1.0, 2.0));
        let grown = grid.grown(&marked, 1.0);
        assert!(grown[1] && !grown[0]);
    }

    #[test]
    fn regions_holes_and_spreading() {
        let (grid, mut marked) =
            drawn(&["......", ".###..", ".#.#..", ".###..", ".....#", "......"]);
        assert_eq!(grid.regions(&marked, true).1, 2);
        grid.fill(&mut marked, 1.0);
        assert!(marked[2 * 6 + 2] && !marked[0]);
        let mut regions = vec![0; 36];
        regions[6 + 1] = 1;
        regions[3 * 6 + 3] = 2;
        grid.spread(&mut regions, &marked);
        assert_eq!(
            (regions[6 + 2], regions[2 * 6 + 3], regions[4 * 6 + 5]),
            (1, 2, 0)
        );
    }

    #[test]
    fn an_outline_holds_every_cell_with_few_corners() {
        let grid = Grid {
            low: [0.0; 2],
            cell: 1.0,
            size: [40, 40],
        };
        let round = |c: &usize| {
            let [x, y] = grid.middle(*c);
            (x - 20.0).hypot(y - 20.0) < 12.0
        };
        let cells: Vec<u32> = (0..grid.len()).filter(round).map(|c| c as u32).collect();
        let outline = grid.outline(&cells, 8);
        assert!(outline.len() <= 8 && outline.len() >= 3);
        for &c in &cells {
            let [x, y] = grid.middle(c as usize);
            for i in 0..outline.len() {
                let (a, b) = (outline[i], outline[(i + 1) % outline.len()]);
                let side = (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
                assert!(side >= 0.0, "cell {x} {y} is outside");
            }
        }
        // A square needs no more than its corners.
        let square: Vec<u32> = [0, 1, 40, 41].to_vec();
        assert_eq!(
            grid.outline(&square, 8),
            [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]]
        );
    }
}
