//! What a hand makes of a mist's shape: a corner or a side pulled, one corner
//! more or less, moved and turned.
//!
//! ```text
//!   3 ── side 2 ── 2      A corner that is pulled leaves the one across
//!   │              │      from it where it is, and a side the other side.
//! side 3         side 1   An outline's corners go one by one.
//!   │              │
//!   0 ── side 0 ── 1
//! ```
//!
//! Paint stays on the ground when a shape grows round it, and goes along when
//! the shape is moved or turned.
use super::place::{Place, Shape, carried};

/// The least a shape is across.
const LEAST: f32 = 0.25;
/// The corners a round is drawn with.
const RIM: usize = 48;
/// The corners of a box as shares of it, in order round it.
const CORNERS: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];

fn halfway(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

impl Shape {
    /// The box, or the round, a drag from `from` to `to` draws; `None` while
    /// it is too small to be meant. `even` makes it as wide as it is long.
    pub fn drawn(from: [f32; 2], to: [f32; 2], round: bool, even: bool) -> Option<Self> {
        let mut d = [0, 1].map(|a| to[a] - from[a]);
        if even {
            let long = d[0].abs().max(d[1].abs());
            d = d.map(|v| long.copysign(v));
        }
        let size = d.map(f32::abs);
        if size.iter().any(|s| *s < LEAST) {
            return None;
        }
        let at = [0, 1].map(|a| from[a] + d[a] / 2.0);
        Some(if round {
            Self::Round {
                at,
                size,
                turn: 0.0,
            }
        } else {
            Self::Rectangle {
                at,
                size,
                turn: 0.0,
            }
        })
    }

    /// What it is, in a word.
    pub fn word(&self) -> &'static str {
        match self {
            Self::Rectangle { .. } => "box",
            Self::Round { .. } => "round",
            Self::Outline { .. } => "outline",
            Self::Painted { .. } => "painted",
        }
    }

    /// The places one can take hold of, in order round it. What was painted
    /// is as large as its paint, and has none.
    pub fn corners(&self) -> Vec<[f32; 2]> {
        match self {
            Self::Outline { points } => points.clone(),
            Self::Painted { .. } => Vec::new(),
            Self::Rectangle { .. } | Self::Round { .. } => {
                let frame = self.frame();
                CORNERS.map(|share| frame.place(share)).to_vec()
            }
        }
    }

    /// The middle of each side, side `n` from corner `n` to the next.
    pub fn sides(&self) -> Vec<[f32; 2]> {
        let corners = self.corners();
        let next = |n: usize| corners[(n + 1) % corners.len()];
        let ends = corners.iter().enumerate();
        ends.map(|(n, a)| halfway(*a, next(n))).collect()
    }

    /// The line round it, seen from above.
    pub fn rim(&self) -> Vec<[f32; 2]> {
        let frame = self.frame();
        match self {
            Self::Outline { points } => points.clone(),
            Self::Rectangle { .. } | Self::Painted { .. } => {
                CORNERS.map(|share| frame.place(share)).to_vec()
            }
            Self::Round { .. } => (0..RIM)
                .map(|n| (n as f32 / RIM as f32 * std::f32::consts::TAU).sin_cos())
                .map(|(s, c)| frame.place([0.5 + c / 2.0, 0.5 + s / 2.0]))
                .collect(),
        }
    }

    /// The middle of its box.
    pub fn middle(&self) -> [f32; 2] {
        self.frame().at
    }

    /// The box with the side across from `ways` kept and the one towards it
    /// at `to`: 0 leaves an axis alone.
    fn pulled(&self, ways: [f32; 2], to: [f32; 2], even: bool) -> Self {
        let mut next = self.clone();
        let (Self::Rectangle { at, size, .. } | Self::Round { at, size, .. }) = &mut next else {
            return next;
        };
        let frame = self.frame();
        let share = frame.share(to);
        // How far `to` is past the kept side, along each way. It stops short
        // of it, never past it.
        let mut long = [0, 1].map(|a| {
            if ways[a] == 0.0 {
                return frame.size[a];
            }
            let past = 0.5 + (share[a] - 0.5) * ways[a];
            (past * frame.size[a]).max(LEAST)
        });
        if even {
            let most = match ways {
                [_, 0.0] => long[0],
                [0.0, _] => long[1],
                _ => long[0].max(long[1]),
            };
            long = [most; 2];
        }
        let middle = [0, 1].map(|a| 0.5 + ways[a] * (long[a] / frame.size[a] - 1.0) / 2.0);
        *at = frame.place(middle);
        *size = long;
        next
    }

    /// It with corner `n` at `to`.
    #[must_use]
    pub fn with_corner(&self, n: usize, to: [f32; 2], even: bool) -> Self {
        if let Self::Outline { points } = self {
            let mut points = points.clone();
            if let Some(p) = points.get_mut(n) {
                *p = to;
            }
            return Self::Outline { points };
        }
        let ways = CORNERS[n % 4].map(|share| share * 2.0 - 1.0);
        self.pulled(ways, to, even)
    }

    /// It with side `n` through `to`. Both corners of an outline's side go
    /// with it.
    #[must_use]
    pub fn with_side(&self, n: usize, to: [f32; 2], even: bool) -> Self {
        if let Self::Outline { points } = self {
            let mut points = points.clone();
            let count = points.len();
            if n < count {
                let was = halfway(points[n], points[(n + 1) % count]);
                for i in [n, (n + 1) % count] {
                    points[i] = [0, 1].map(|a| points[i][a] + to[a] - was[a]);
                }
            }
            return Self::Outline { points };
        }
        let ways = [[0.0, -1.0], [1.0, 0.0], [0.0, 1.0], [-1.0, 0.0]][n % 4];
        self.pulled(ways, to, even)
    }

    /// It with one more corner at `at`, after corner `n`: a box is an outline
    /// from then on. `None` for a shape without corners of its own.
    pub fn with_more(&self, n: usize, at: [f32; 2]) -> Option<Self> {
        if !matches!(self, Self::Rectangle { .. } | Self::Outline { .. }) {
            return None;
        }
        let mut points = self.corners();
        points.insert((n + 1).min(points.len()), at);
        Some(Self::Outline { points })
    }

    /// It without corner `n`; `None` when it would be no shape then.
    pub fn without(&self, n: usize) -> Option<Self> {
        if !matches!(self, Self::Rectangle { .. } | Self::Outline { .. }) {
            return None;
        }
        let mut points = self.corners();
        (n < points.len() && points.len() > 3).then(|| {
            points.remove(n);
            Self::Outline { points }
        })
    }

    #[must_use]
    pub fn moved(&self, by: [f32; 2]) -> Self {
        let to = |p: &mut [f32; 2]| *p = [p[0] + by[0], p[1] + by[1]];
        let mut next = self.clone();
        match &mut next {
            Self::Rectangle { at, .. } | Self::Round { at, .. } | Self::Painted { at, .. } => {
                to(at);
            }
            Self::Outline { points } => points.iter_mut().for_each(to),
        }
        next
    }

    /// How it is turned, in degrees; `None` for one that cannot be.
    pub fn turn(&self) -> Option<f32> {
        match self {
            Self::Rectangle { turn, .. } | Self::Round { turn, .. } => Some(*turn),
            Self::Outline { .. } | Self::Painted { .. } => None,
        }
    }

    /// It turned to so many degrees.
    #[must_use]
    pub fn turned(&self, to: f32) -> Self {
        let mut next = self.clone();
        if let Self::Rectangle { turn, .. } | Self::Round { turn, .. } = &mut next {
            *turn = to;
        }
        next
    }
}

impl Place {
    /// It in another shape, with its paint where it was on the ground.
    #[must_use]
    pub fn reshaped(&self, shape: Shape) -> Self {
        let (was, now) = (self.shape.frame(), shape.frame());
        let outside = f32::from(u8::from(!matches!(shape, Shape::Painted { .. })));
        let brushed = self.brushed.as_ref().map(|held| {
            if was == now {
                held.clone()
            } else {
                carried(held, &was, &now, outside)
            }
        });
        Self {
            shape,
            brushed,
            ..self.clone()
        }
    }

    /// It somewhere else, with its paint.
    #[must_use]
    pub fn moved(&self, by: [f32; 2]) -> Self {
        Self {
            shape: self.shape.moved(by),
            ..self.clone()
        }
    }

    /// It turned, with its paint.
    #[must_use]
    pub fn turned(&self, to: f32) -> Self {
        Self {
            shape: self.shape.turned(to),
            ..self.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::place::{Dab, Plan};
    use super::*;

    const TURNED: Shape = Shape::Rectangle {
        at: [10.0, 20.0],
        size: [6.0, 4.0],
        turn: 30.0,
    };

    fn near(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3
    }

    #[test]
    fn a_drag_draws_a_box_or_a_round() {
        let shape = Shape::drawn([4.0, 1.0], [0.0, 3.0], false, false).unwrap();
        let want = Shape::Rectangle {
            at: [2.0, 2.0],
            size: [4.0, 2.0],
            turn: 0.0,
        };
        assert_eq!(shape, want);
        let even = Shape::drawn([4.0, 1.0], [0.0, 3.0], true, true).unwrap();
        let want = Shape::Round {
            at: [2.0, 3.0],
            size: [4.0, 4.0],
            turn: 0.0,
        };
        assert_eq!(even, want);
        assert_eq!(Shape::drawn([0.0; 2], [5.0, 0.1], false, false), None);
    }

    #[test]
    fn a_pulled_corner_or_side_leaves_what_is_across_from_it() {
        let was = TURNED.corners();
        let to = [16.0, 25.0];
        let next = TURNED.with_corner(2, to, false);
        assert!(near(next.corners()[2], to), "{next:?}");
        assert!(near(next.corners()[0], was[0]), "{next:?}");
        let side = TURNED.with_side(1, to, false);
        assert!(near(side.corners()[0], was[0]) && near(side.corners()[3], was[3]));
        assert!((side.frame().size[1] - 4.0).abs() < 1e-3, "{side:?}");
        // Pulled past what is kept, it is as small as it gets.
        let small = TURNED.with_corner(2, [-50.0, -50.0], false);
        assert!(near(small.frame().size, [LEAST; 2]));
        assert!(near(small.corners()[0], was[0]));
        let even = TURNED.with_corner(2, to, true).frame().size;
        assert_eq!(even[0], even[1]);
    }

    #[test]
    fn a_corner_more_makes_an_outline_and_three_is_the_least() {
        let more = TURNED.with_more(0, [10.0, 15.0]).unwrap();
        assert_eq!(more.word(), "outline");
        assert_eq!(more.corners()[1], [10.0, 15.0]);
        assert_eq!(more.corners().len(), 5);
        let three = more.without(1).and_then(|s| s.without(0)).unwrap();
        assert_eq!(three.corners().len(), 3);
        assert_eq!(three.without(0), None);
        let round = Shape::drawn([0.0; 2], [4.0; 2], true, false).unwrap();
        assert_eq!(round.with_more(0, [0.0; 2]), None);
        assert_eq!(round.rim().len(), RIM);
        let side = three.with_side(0, [0.0; 2], false);
        assert!(near(side.sides()[0], [0.0; 2]));
        assert_eq!(side.corners()[2], three.corners()[2]);
    }

    #[test]
    fn paint_stays_on_the_ground_when_the_shape_grows_and_goes_when_it_moves() {
        let shape = Shape::drawn([0.0; 2], [16.0; 2], false, false).unwrap();
        let dab = Dab {
            at: [4.0, 4.0],
            radius: 3.0,
            by: 1.0,
        };
        let painted = Place::new("mist-1", shape.clone(), 0.0, 1.0).dabbed(&[dab]);
        let thick = |p: &Place, at: [f32; 2]| {
            let share = p.shape.frame().share(at);
            p.brushed.as_ref().unwrap().at(share)
        };
        assert!(thick(&painted, [4.0, 4.0]) > 1.8);
        let [thinnest, thickest] = painted.brushed.as_ref().unwrap().ends();
        assert!(thinnest == 1.0 && thickest > 1.8);
        assert_eq!(
            Plan::even(0.5).ends().map(|v| (v * 100.0).round()),
            [50.0; 2]
        );
        let wider = painted.reshaped(shape.with_side(1, [32.0, 8.0], false));
        assert!(thick(&wider, [4.0, 4.0]) > 1.7);
        assert!((thick(&wider, [24.0, 8.0]) - 1.0).abs() < 0.01);
        let gone = painted.moved([10.0, 0.0]);
        assert!(thick(&gone, [14.0, 4.0]) > 1.8);
        assert_eq!(gone.brushed, painted.brushed);
    }
}
