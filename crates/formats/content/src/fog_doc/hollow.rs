//! Mist that fills a low place to its brim, as water would.
//!
//! ```text
//!        brim ─ ─ ─ ─ ─ ─ ─┐ the lowest way out of the window
//!   ▔▔▔╲░░░░░░░░░░░░░╱▔▔▔▔▔│▔▔╲
//!       ╲░░░░░░░░░░░╱          ╲ runs off
//!        ▔▔▔▔▔▔▔▔▔▔▔  ◄ the floor: its lowest ground
//! ```
use std::collections::BinaryHeap;

use super::place::{Place, Plan, SIDE, Shape, middle};

/// How far to each side of a place the brim is looked for, in world units.
/// The first that a wider one agrees with is taken, so a pit in a valley is
/// filled and not the valley.
const WINDOWS: [f32; 5] = [8.0, 16.0, 32.0, 64.0, 128.0];
/// A hollow less deep than this is flat ground.
const SHALLOW: f32 = 0.25;

/// A cell water gets to, the lowest first.
struct Reached {
    z: f32,
    cell: usize,
}

impl PartialEq for Reached {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Reached {}

impl PartialOrd for Reached {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Reached {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        other.z.total_cmp(&self.z).then(other.cell.cmp(&self.cell))
    }
}

/// The cells beside one, corners too; none for one on the window's side,
/// where water runs off.
fn beside(cell: usize) -> Option<[usize; 8]> {
    let (x, y) = (cell % SIDE, cell / SIDE);
    let inner = 1..SIDE - 1;
    (inner.contains(&x) && inner.contains(&y)).then(|| {
        let (up, down) = (cell - SIDE, cell + SIDE);
        [
            up - 1,
            up,
            up + 1,
            cell - 1,
            cell + 1,
            down - 1,
            down,
            down + 1,
        ]
    })
}

/// The cells of the window's middle beside one on its side.
fn inward(cell: usize) -> impl Iterator<Item = usize> {
    let (x, y) = (cell % SIDE, cell / SIDE);
    let near = move |at: usize| at.saturating_sub(1)..=(at + 1).min(SIDE - 1);
    let on_side = beside(cell).is_none();
    near(y)
        .flat_map(move |j| near(x).map(move |i| j * SIDE + i))
        .filter(move |c| on_side && *c != cell)
}

/// A pool: its lowest ground, its brim and the cells under it.
struct Pool {
    floor: f32,
    brim: f32,
    cells: Vec<bool>,
}

/// The height water stands at in each cell when it is poured over all of a
/// window and runs off at its sides. Where there is no ground is a wall, and
/// a cell with walls all round it holds none.
fn stands(ground: &[Option<f32>]) -> Vec<Option<f32>> {
    let mut water: Vec<Option<f32>> = vec![None; ground.len()];
    let mut heap = BinaryHeap::new();
    for cell in (0..ground.len()).filter(|c| beside(*c).is_none()) {
        if let Some(z) = ground[cell] {
            water[cell] = Some(z);
            heap.push(Reached { z, cell });
        }
    }
    while let Some(from) = heap.pop() {
        for cell in beside(from.cell)
            .into_iter()
            .flatten()
            .chain(inward(from.cell))
        {
            if let (None, Some(z)) = (water[cell], ground[cell]) {
                let z = z.max(from.z);
                water[cell] = Some(z);
                heap.push(Reached { z, cell });
            }
        }
    }
    water
}

/// The pool at the foot of the ground a cell is on.
fn pool(ground: &[Option<f32>], from: usize) -> Option<Pool> {
    let mut foot = from;
    loop {
        let z = ground[foot]?;
        let around = beside(foot).into_iter().flatten();
        let lower = around
            .filter_map(|cell| Some((ground[cell]?, cell)))
            .min_by(|a, b| a.0.total_cmp(&b.0))?;
        if lower.0 >= z {
            break;
        }
        foot = lower.1;
    }
    let water = stands(ground);
    let brim = water[foot]?;
    let wet = |cell: usize| water[cell] == Some(brim) && ground[cell].is_some_and(|z| z < brim);
    if !wet(foot) {
        return None;
    }
    let mut cells = vec![false; ground.len()];
    let mut floor = brim;
    cells[foot] = true;
    let mut next = vec![foot];
    while let Some(cell) = next.pop() {
        floor = floor.min(ground[cell]?);
        for near in beside(cell).into_iter().flatten() {
            if !cells[near] && wet(near) {
                cells[near] = true;
                next.push(near);
            }
        }
    }
    (brim - floor >= SHALLOW).then_some(Pool { floor, brim, cells })
}

impl Place {
    /// Mist that fills the hollow a place is in up to its brim, by the
    /// ground's height at a place of the map. `None` where water would run
    /// off.
    pub fn filling(
        id: impl Into<String>,
        at: [f32; 2],
        ground: impl Fn([f32; 2]) -> Option<f32>,
    ) -> Option<Self> {
        let window = |half: f32| Shape::Painted {
            at,
            size: [2.0 * half; 2],
        };
        let found = WINDOWS.into_iter().filter_map(|half| {
            let shape = window(half);
            let frame = shape.frame();
            let heights: Vec<Option<f32>> = (0..SIDE * SIDE)
                .map(|i| ground(frame.place(middle(i))).filter(|z| z.is_finite()))
                .collect();
            let found = pool(&heights, SIDE / 2 * SIDE + SIDE / 2)?;
            Some((shape, found))
        });
        let mut last: Option<(Shape, Pool)> = None;
        for next in found {
            if let Some((_, was)) = &last {
                let near = 0.1 + 0.05 * (was.brim - was.floor);
                if (next.1.brim - was.brim).abs() <= near {
                    break;
                }
            }
            last = Some(next);
        }
        let (shape, pool) = last?;
        // A cell more on every side, so its edge is in the ground.
        let wet = |i: usize| {
            pool.cells[i] || beside(i).is_some_and(|around| around.iter().any(|c| pool.cells[*c]))
        };
        let mut out = Self::new(id, shape, pool.floor, pool.brim);
        out.brushed = Some(Plan::cells(|i| f32::from(u8::from(wet(i)))));
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bowl three deep and ten wide in a slope that falls to the east, with
    /// a rim that is lowest there.
    fn ground([x, y]: [f32; 2]) -> Option<f32> {
        let out = x.hypot(y);
        Some(
            10.0 - 0.05 * x
                - if out < 10.0 {
                    3.0 * (1.0 - out / 10.0)
                } else {
                    0.0
                },
        )
    }

    #[test]
    fn a_hollow_is_filled_to_its_brim_and_no_further() {
        let mist = Place::filling("mist-1", [3.0, 0.0], ground).unwrap();
        let [floor, brim] = mist.heights(12.0);
        assert!((floor - 7.0).abs() < 0.15, "{floor}");
        assert!((brim - 9.5).abs() < 0.15, "{brim}");
        let v = mist.volume(&mist.plan(), 12.0).unwrap();
        assert!(v.thick_at([0.0, 0.0, 7.3]) > 0.1);
        assert_eq!(v.thick_at([15.0, 0.0, 9.3]), 0.0, "it has not run out");
    }

    #[test]
    fn ground_that_is_no_hollow_fills_with_nothing() {
        assert!(Place::filling("mist-1", [0.0; 2], |[x, _]| Some(x)).is_none());
        assert!(Place::filling("mist-1", [0.0; 2], |_| Some(1.0)).is_none());
        assert!(Place::filling("mist-1", [0.0; 2], |_| None).is_none());
    }
}
