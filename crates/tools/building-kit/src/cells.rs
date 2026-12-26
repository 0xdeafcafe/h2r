//! A flat need as a sheet of cells, on or off: what must be closed, less
//! what is (docs/apps/studio/building-tool.md, "Filling").

use crate::geom::Vec2;

/// A cell's side, in world units.
pub(crate) const CELL: f32 = 0.25;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Cells {
    pub size: [usize; 2],
    on: Vec<bool>,
}

/// Cells from the first corner up to, and without, the second.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Block {
    pub low: [usize; 2],
    pub high: [usize; 2],
}

impl Block {
    pub fn count(&self) -> usize {
        (self.high[0] - self.low[0]) * (self.high[1] - self.low[1])
    }
}

/// The middle of a cell.
pub(crate) fn middle(i: usize, j: usize) -> Vec2 {
    [i, j].map(|k| (k as f32 + 0.5) * CELL)
}

impl Cells {
    /// All off, enough of them to hold `size` units.
    pub fn new(size: Vec2) -> Cells {
        // A size that is a whole number of cells is not one more.
        let size = size.map(|s| ((s / CELL - 1e-3).ceil().max(0.0)) as usize);
        Cells {
            size,
            on: vec![false; size[0] * size[1]],
        }
    }

    pub fn get(&self, i: usize, j: usize) -> bool {
        i < self.size[0] && j < self.size[1] && self.on[j * self.size[0] + i]
    }

    pub fn set(&mut self, i: usize, j: usize, on: bool) {
        if i < self.size[0] && j < self.size[1] {
            self.on[j * self.size[0] + i] = on;
        }
    }

    /// Sets every cell whose middle `is` holds for.
    pub fn set_where(&mut self, on: bool, is: impl Fn(Vec2) -> bool) {
        for j in 0..self.size[1] {
            for i in 0..self.size[0] {
                if is(middle(i, j)) {
                    self.set(i, j, on);
                }
            }
        }
    }

    pub fn count(&self) -> usize {
        self.on.iter().filter(|&&on| on).count()
    }

    /// How many are on in both, which are the same size.
    pub fn common(&self, other: &Cells) -> usize {
        let pairs = self.on.iter().zip(&other.on);
        pairs.filter(|&(&a, &b)| a && b).count()
    }

    /// Turns off what is on in `other`, which is the same size.
    pub fn take_out(&mut self, other: &Cells) {
        for (mine, its) in self.on.iter_mut().zip(&other.on) {
            *mine &= !its;
        }
    }

    /// Turns on what is on in `other`, which is the same size.
    pub fn put_in(&mut self, other: &Cells) {
        for (mine, its) in self.on.iter_mut().zip(&other.on) {
            *mine |= its;
        }
    }

    /// Turns on every cell whose middle lies in a triangle.
    pub fn draw(&mut self, p: [Vec2; 3]) {
        let turn = |a: Vec2, b: Vec2, c: Vec2| {
            (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
        };
        let whole = turn(p[0], p[1], p[2]);
        if whole.abs() < 1e-6 {
            return;
        }
        let cells = |k: usize| {
            let low = p.iter().map(|q| q[k]).fold(f32::INFINITY, f32::min);
            let high = p.iter().map(|q| q[k]).fold(f32::NEG_INFINITY, f32::max);
            let from = (low / CELL - 0.5).ceil().max(0.0) as usize;
            let to = (high / CELL + 0.5).floor().max(0.0) as usize;
            from..to.min(self.size[k])
        };
        let (across, up) = (cells(0), cells(1));
        for j in up {
            for i in across.clone() {
                let c = middle(i, j);
                // A middle on an edge is in both triangles.
                let inside = (0..3).all(|k| turn(p[k], p[(k + 1) % 3], c) / whole >= -1e-4);
                if inside {
                    self.set(i, j, true);
                }
            }
        }
    }

    /// The largest block of cells that are on, the lowest and leftmost of
    /// equals.
    pub fn largest(&self) -> Option<Block> {
        let wide = self.size[0];
        let mut best: Option<Block> = None;
        let mut deep = vec![0usize; wide];
        for j in 0..self.size[1] {
            for (i, d) in deep.iter_mut().enumerate() {
                *d = if self.get(i, j) { *d + 1 } else { 0 };
            }
            // Columns still open, each at least as deep as the last.
            let mut open: Vec<(usize, usize)> = Vec::new();
            for i in 0..=wide {
                let d = deep.get(i).copied().unwrap_or(0);
                let mut from = i;
                while let Some(&(start, high)) = open.last().filter(|o| o.1 >= d) {
                    open.pop();
                    from = start;
                    if high == 0 {
                        continue;
                    }
                    let block = Block {
                        low: [start, j + 1 - high],
                        high: [i, j + 1],
                    };
                    if best.is_none_or(|b| block.count() > b.count()) {
                        best = Some(block);
                    }
                }
                open.push((from, d));
            }
        }
        best
    }

    /// The cells that are on, in groups that touch side to side.
    pub fn parts(&self) -> Vec<Vec<[usize; 2]>> {
        let mut left = self.clone();
        let mut out = Vec::new();
        for j in 0..self.size[1] {
            for i in 0..self.size[0] {
                if !left.get(i, j) {
                    continue;
                }
                left.set(i, j, false);
                let mut part = vec![[i, j]];
                let mut next = 0;
                while let Some(&[x, y]) = part.get(next) {
                    next += 1;
                    let round = [
                        [x + 1, y],
                        [x.wrapping_sub(1), y],
                        [x, y + 1],
                        [x, y.wrapping_sub(1)],
                    ];
                    for [x, y] in round {
                        if left.get(x, y) {
                            left.set(x, y, false);
                            part.push([x, y]);
                        }
                    }
                }
                out.push(part);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(rows: &[&str]) -> Cells {
        let size = [rows[0].len(), rows.len()].map(|n| n as f32 * CELL);
        let mut out = Cells::new(size);
        for (j, row) in rows.iter().enumerate() {
            for (i, c) in row.chars().enumerate() {
                out.set(i, j, c == '#');
            }
        }
        out
    }

    #[test]
    fn a_size_is_rounded_up_to_whole_cells() {
        assert_eq!(Cells::new([2.0, 0.3]).size, [8, 2]);
        assert_eq!(Cells::new([0.0, 1.0]).size, [0, 4]);
    }

    #[test]
    fn two_triangles_fill_their_square_and_nothing_else() {
        let mut cells = Cells::new([2.0, 2.0]);
        let [a, b, c, d] = [[0.5, 0.5], [1.5, 0.5], [1.5, 1.5], [0.5, 1.5]];
        cells.draw([a, b, c]);
        // Wound the other way.
        cells.draw([a, d, c]);
        assert_eq!(cells.count(), 16);
        assert!(cells.get(2, 2) && cells.get(5, 5) && !cells.get(6, 5));
        // Partly off the sheet.
        cells.draw([[-9.0, -9.0], [9.0, -9.0], [0.0, 9.0]]);
        assert!(cells.count() > 16);
    }

    #[test]
    fn the_largest_block_is_found_round_a_hole() {
        let cells = drawn(&["########", "###..###", "###..###", "########"]);
        let block = cells.largest().unwrap();
        assert_eq!((block.low, block.high), ([0, 0], [3, 4]));
        assert_eq!(drawn(&["..", ".."]).largest(), None);
        let one = drawn(&["..", ".#"]).largest().unwrap();
        assert_eq!((one.low, one.high), ([1, 1], [2, 2]));
        let step = drawn(&["#...", "##..", "####"]).largest().unwrap();
        assert_eq!(step.count(), 4);
    }

    #[test]
    fn parts_touch_side_to_side() {
        let cells = drawn(&["##.#", "...#", "#..."]);
        let sizes: Vec<usize> = cells.parts().iter().map(Vec::len).collect();
        assert_eq!(sizes, [2, 2, 1]);
    }

    #[test]
    fn one_sheet_less_another() {
        let (mut a, b) = (drawn(&["###."]), drawn(&[".##."]));
        assert_eq!(a.common(&b), 2);
        a.take_out(&b);
        assert_eq!(a, drawn(&["#..."]));
        a.put_in(&b);
        assert_eq!(a, drawn(&["###."]));
    }
}
