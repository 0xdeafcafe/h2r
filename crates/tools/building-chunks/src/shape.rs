//! The shape of a building from above, how high it reaches where, to find
//! one of another style that is most like it.

use building_kit::geom::{QUARTERS, Vec2};

use crate::grow::{EACH, Made, Styled, by_score, is_alike};
use crate::mass::Mass;
use crate::wing::Plots;

/// Places looked at from side to side.
const LOOKED: usize = 48;
/// What being unlike it counts for, beside being unlike the style.
const UNLIKE: f32 = 12.0;

/// How high a building reaches over each place round its middle.
#[derive(Clone, Debug)]
pub struct Shape {
    plots: Plots,
    middle: Vec2,
    /// Half of its longer side.
    reach: f32,
}

impl Shape {
    pub fn new(mass: &Mass) -> Shape {
        let bounds = mass.standing().map_or([[0.0; 3]; 2], |s| s.0);
        let side = |k: usize| bounds[1][k] - bounds[0][k];
        Shape {
            plots: Plots::new(mass),
            middle: [0, 1].map(|k| 0.5 * (bounds[0][k] + bounds[1][k])),
            reach: 0.5 * side(0).max(side(1)),
        }
    }

    fn top(&self, [x, y]: Vec2) -> f32 {
        self.plots.top([self.middle[0] + x, self.middle[1] + y])
    }

    /// How unlike another is, 0 for the same and 1 for nothing in common, and
    /// the quarter turn that takes this one to it, `[cos, sin]`.
    pub fn off(&self, other: &Shape) -> (f32, Vec2) {
        let step = 2.0 * self.reach.max(other.reach) / LOOKED as f32;
        let at = |i: usize| (i as f32 + 0.5 - 0.5 * LOOKED as f32) * step;
        let own: Vec<(Vec2, f32)> = (0..LOOKED * LOOKED)
            .map(|i| [at(i % LOOKED), at(i / LOOKED)])
            .map(|p| (p, self.top(p)))
            .collect();
        let turned = |[c, s]: Vec2| {
            let (mut apart, mut all) = (0.0, 0.0);
            for ([x, y], high) in &own {
                let theirs = other.top([c * x - s * y, s * x + c * y]);
                apart += (high - theirs).abs();
                all += high.max(theirs);
            }
            apart / f32::max(all, 1e-6)
        };
        let mut best = (f32::INFINITY, QUARTERS[0]);
        for turn in QUARTERS {
            let off = turned(turn);
            if off < best.0 {
                best = (off, turn);
            }
        }
        best
    }
}

impl Styled {
    /// The `count` of what was tried that are most like `shape`, each with
    /// the quarter turn that takes `shape` to it. No more than [`EACH`] begin
    /// as one structure while there are others: all are meant to be alike.
    pub fn nearest(&self, mut made: Vec<Made>, shape: &Shape, count: usize) -> Vec<(Made, Vec2)> {
        for m in &mut made {
            m.score += UNLIKE * shape.off(&Shape::new(&m.mass)).0;
        }
        made.sort_by(by_score);
        let mut best: Vec<Made> = Vec::new();
        for most in [EACH, count] {
            let mut left = Vec::new();
            for m in made {
                if best.len() >= count || best.iter().any(|o| is_alike(&m, o)) {
                    continue;
                }
                if best.iter().filter(|o| o.base == m.base).count() < most {
                    best.push(m);
                } else {
                    left.push(m);
                }
            }
            made = left;
        }
        best.sort_by(by_score);
        let best = best.into_iter();
        best.map(|m| {
            let (_, turn) = shape.off(&Shape::new(&m.mass));
            (m, turn)
        })
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{comb, hall};
    use building_kit::geom::Transform;

    #[test]
    fn a_building_turned_is_the_same_and_a_longer_one_is_not() {
        let own = Shape::new(&comb());
        let turn = QUARTERS[1];
        let turned = comb().moved(&Transform {
            turn,
            offset: [40.0, -7.0, 0.0],
            ..Transform::default()
        });
        let (off, by) = own.off(&Shape::new(&turned));
        assert!(off < 0.15 && by == turn, "{off} {by:?}");
        let far = |bays: usize| Shape::new(&hall(3)).off(&Shape::new(&hall(bays))).0;
        assert!(far(5) > 0.3 && far(5) < far(9), "{} {}", far(5), far(9));
        assert!(own.off(&Shape::new(&hall(3))).0 > 0.2);
    }
}
