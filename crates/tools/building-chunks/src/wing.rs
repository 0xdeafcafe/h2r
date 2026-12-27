//! One wing or tower of a building. Seen from above, what lies beyond a cut
//! falls apart into what hangs together there: where the outline narrows to
//! a wing, that wing alone can be parted from the rest, and everything else
//! is left as it is.

use std::collections::BTreeSet;

use building_kit::geom::{Vec2, Vec3, add, scale, sub};
use serde::{Deserialize, Serialize};

use crate::mass::{Axis, Mass, Side, Skin, half};
use crate::section::{Line, Section, sections};

/// The side of a square of the view from above. Two wings nearer each other
/// than this are one.
const CELL: f32 = 0.25;
/// What lies lower than this is under the ground, and joins nothing.
const GROUND: f32 = -0.05;
/// A wing whose cut has less line in it than this is a post or a rail.
const SMALL: f32 = 3.0;
/// One that reaches less far out of its cut is a pilaster, or a step.
const SHORT: f32 = 1.0;

/// One side of a cut: all of it, or one wing.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub axis: Axis,
    pub at: f32,
    pub side: Side,
    /// A point of the wing in the cut, seen from above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wing: Option<Vec2>,
}

impl Place {
    pub fn whole(axis: Axis, at: f32, side: Side) -> Place {
        Place {
            axis,
            at,
            side,
            wing: None,
        }
    }

    /// Out of the cut to its side: 1 up the axis, -1 down it.
    pub fn way(&self) -> f32 {
        match self.side {
            Side::Low => -1.0,
            Side::High => 1.0,
        }
    }
}

/// A building from above: how high it reaches in each square. The squares of
/// any two buildings lie on each other.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Plots {
    low: [i32; 2],
    size: [usize; 2],
    tops: Vec<f32>,
}

/// The squares of one wing.
struct Region<'a> {
    plots: &'a Plots,
    cells: Vec<bool>,
}

impl Region<'_> {
    fn holds(&self, p: Vec2) -> bool {
        self.plots.index(p).is_some_and(|i| self.cells[i])
    }
}

fn square(x: f32) -> i32 {
    (x / CELL).floor() as i32
}

/// How high a face reaches in the square whose middle is `middle`. `None`
/// when it is not in it at all.
fn reach(s: &Skin, normal: Vec3, middle: Vec2) -> Option<f32> {
    let p = s.points();
    for i in 0..3 {
        let (a, b) = (p[i], p[(i + 1) % 3]);
        let out = [b[1] - a[1], a[0] - b[0]];
        let off = p.map(|p| (p[0] - middle[0]) * out[0] + (p[1] - middle[1]) * out[1]);
        let far = 0.5 * CELL * (out[0].abs() + out[1].abs()) + 1e-4;
        if off.iter().all(|x| *x > far) || off.iter().all(|x| *x < -far) {
            return None;
        }
    }
    let top = p.iter().map(|p| p[2]).fold(f32::NEG_INFINITY, f32::max);
    let level = normal[0].abs() + normal[1].abs();
    if normal[2].abs() < 0.05 * level {
        return Some(top);
    }
    let here = p[0][2]
        - (normal[0] * (middle[0] - p[0][0]) + normal[1] * (middle[1] - p[0][1])) / normal[2];
    Some((here + 0.5 * CELL * level / normal[2].abs()).min(top))
}

impl Plots {
    pub fn new(mass: &Mass) -> Plots {
        if mass.skins.is_empty() {
            return Plots::default();
        }
        let bounds = mass.bounds();
        let low = [0, 1].map(|k| square(bounds[0][k]));
        let size = [0, 1].map(|k| (square(bounds[1][k]) - low[k]) as usize + 1);
        let mut tops = vec![f32::NEG_INFINITY; size[0] * size[1]];
        for s in &mass.skins {
            let (p, normal) = (s.points(), s.normal());
            let span = |k: usize| {
                let from = p.iter().map(|p| p[k]).fold(f32::INFINITY, f32::min);
                let to = p.iter().map(|p| p[k]).fold(f32::NEG_INFINITY, f32::max);
                (square(from) - low[k]) as usize..=(square(to) - low[k]) as usize
            };
            for y in span(1) {
                for x in span(0) {
                    let middle = [(x, low[0]), (y, low[1])]
                        .map(|(i, low)| (i as f32 + low as f32 + 0.5) * CELL);
                    if let Some(top) = reach(s, normal, middle) {
                        let cell = &mut tops[y * size[0] + x];
                        *cell = cell.max(top);
                    }
                }
            }
        }
        Plots { low, size, tops }
    }

    /// How high it reaches over a place, 0 beside it.
    pub fn top(&self, p: Vec2) -> f32 {
        self.index(p).map_or(0.0, |i| self.tops[i].max(0.0))
    }

    fn index(&self, p: Vec2) -> Option<usize> {
        let [x, y] = [0, 1].map(|k| square(p[k]) - self.low[k]);
        let [wide, deep] = self.size.map(|n| n as i32);
        ((0..wide).contains(&x) && (0..deep).contains(&y)).then(|| (y * wide + x) as usize)
    }

    /// Whether anything in a square is on a place's side of its cut.
    fn is_beyond(&self, i: usize, place: &Place) -> bool {
        let k = match place.axis {
            Axis::Z => return self.tops[i] > place.at,
            Axis::X => 0,
            Axis::Y => 1,
        };
        let own = [i % self.size[0], i / self.size[0]][k] as i32 + self.low[k];
        let cut = square(place.at);
        self.tops[i] > GROUND
            && match place.side {
                Side::Low => own <= cut,
                Side::High => own >= cut,
            }
    }

    /// How far out of a cut what is in a square reaches, in units.
    fn out(&self, i: usize, place: &Place) -> f32 {
        let k = match place.axis {
            Axis::Z => return self.tops[i] - place.at,
            Axis::X => 0,
            Axis::Y => 1,
        };
        let own = [i % self.size[0], i / self.size[0]][k] as i32 + self.low[k];
        (own - square(place.at)).abs() as f32 * CELL
    }

    /// Marks the squares beyond a cut that hang together with one of them.
    fn flood(&self, from: usize, place: &Place, marks: &mut [u32], mark: u32) {
        let [wide, deep] = self.size;
        let mut left = vec![from];
        marks[from] = mark;
        while let Some(i) = left.pop() {
            let (x, y) = (i % wide, i / wide);
            for v in y.saturating_sub(1)..=(y + 1).min(deep - 1) {
                for u in x.saturating_sub(1)..=(x + 1).min(wide - 1) {
                    let next = v * wide + u;
                    if marks[next] != mark && self.is_beyond(next, place) {
                        marks[next] = mark;
                        left.push(next);
                    }
                }
            }
        }
    }

    fn region(&self, place: &Place, on: Vec2) -> Region<'_> {
        let mut marks = vec![0; self.tops.len()];
        if let Some(from) = self.index(on).filter(|i| self.is_beyond(*i, place)) {
            self.flood(from, place, &mut marks, 1);
        }
        Region {
            plots: self,
            cells: marks.into_iter().map(|m| m == 1).collect(),
        }
    }

    /// Whether the wing at `far` is all that is left of the one at `near`
    /// further out, so that what lies between the two is one stretch of it.
    pub fn is_one_stretch(&self, near: &Place, far: &Place) -> bool {
        let (Some(on), Some(out)) = (near.wing, far.wing) else {
            return near.wing.is_none() && far.wing.is_none();
        };
        let (all, end) = (self.region(near, on), self.region(far, out));
        all.holds(out)
            && (0..self.tops.len())
                .all(|i| !all.cells[i] || end.cells[i] || !self.is_beyond(i, far))
    }

    /// Whether two buildings have a square in common.
    pub fn meets(&self, other: &Plots) -> bool {
        (0..self.tops.len()).any(|i| {
            let p = [i % self.size[0].max(1), i / self.size[0].max(1)];
            let at = [0, 1].map(|k| (p[k] as i32 + self.low[k]) as f32 * CELL + 0.5 * CELL);
            self.tops[i] > GROUND && other.index(at).is_some_and(|j| other.tops[j] > GROUND)
        })
    }
}

/// A wing's own cut.
#[derive(Clone, Debug, PartialEq)]
pub struct Wing {
    pub place: Place,
    pub section: Section,
}

/// Every cut of a building.
#[derive(Clone, Debug)]
pub struct Cuts {
    /// Right across, by axis.
    pub across: [Vec<Section>; 3],
    /// Through one wing where there are others beside it, by axis and side,
    /// up the axis.
    pub wings: Vec<Wing>,
    pub(crate) plots: Plots,
}

impl Cuts {
    pub fn new(mass: &Mass) -> Cuts {
        let across = Axis::ALL.map(|axis| sections(mass, axis));
        let plots = Plots::new(mass);
        let mut wings = Vec::new();
        for cuts in &across {
            for side in [Side::Low, Side::High] {
                for cut in cuts {
                    // Nothing is built downwards from a level cut.
                    if cut.axis != Axis::Z || side == Side::High {
                        plots.wings(cut, side, &mut wings);
                    }
                }
            }
        }
        Cuts {
            across,
            wings,
            plots,
        }
    }
}

impl Plots {
    /// The wings beyond one side of a cut, when there are two or more.
    fn wings(&self, cut: &Section, side: Side, out: &mut Vec<Wing>) {
        let place = Place::whole(cut.axis, cut.at, side);
        let above = |l: &Line| -> Vec2 {
            let [a, b] = l.ends;
            let p = cut.axis.deep(cut.at, [0, 1].map(|k| 0.5 * (a[k] + b[k])));
            [p[0], p[1]]
        };
        let mut marks = vec![0; self.tops.len()];
        let mut groups: Vec<Vec<Line>> = Vec::new();
        for line in cut.lines.iter().filter(|l| !l.loose) {
            let Some(i) = self.index(above(line)) else {
                return;
            };
            if !self.is_beyond(i, &place) {
                return;
            }
            if marks[i] == 0 {
                groups.push(Vec::new());
                self.flood(i, &place, &mut marks, groups.len() as u32);
            }
            groups[marks[i] as usize - 1].push(*line);
        }
        if groups.len() < 2 {
            return;
        }
        let mut reaches = vec![0.0f32; groups.len()];
        for (i, mark) in marks.iter().enumerate().filter(|(_, m)| **m > 0) {
            let own = &mut reaches[*mark as usize - 1];
            *own = own.max(self.out(i, &place));
        }
        for (lines, reach) in groups.into_iter().zip(reaches) {
            let longest = lines.iter().max_by(|a, b| a.long().total_cmp(&b.long()));
            let on = longest.map(&above);
            let section = Section::new(cut.axis, cut.at, lines);
            if section.long >= SMALL && reach >= SHORT {
                out.push(Wing {
                    place: Place { wing: on, ..place },
                    section,
                });
            }
        }
    }
}

/// Of a polygon, a point of its highest part.
fn topmost(p: &[Vec3]) -> Vec2 {
    let middle = p.iter().fold([0.0; 3], |sum, p| add(sum, *p));
    let middle = scale(middle, 1.0 / p.len() as f32);
    let top = p.iter().max_by(|a, b| a[2].total_cmp(&b[2]));
    let top = top.copied().unwrap_or(middle);
    let p = add(top, scale(sub(middle, top), 0.02));
    [p[0], p[1]]
}

impl Mass {
    /// The rest of it, and what a place means. Only what crosses the cut
    /// there is cut. Objects in `whole` go to the side their middle is on.
    pub fn split(&self, place: &Place, whole: &BTreeSet<u32>) -> [Mass; 2] {
        let k = place.axis.index();
        let plots = place.wing.map(|_| Plots::new(self));
        let region = plots
            .as_ref()
            .zip(place.wing)
            .map(|(plots, on)| plots.region(place, on));
        let holds = |p: Vec2| region.as_ref().is_none_or(|r| r.holds(p));
        // How far out of the cut a point is.
        let out = |p: Vec3| place.way() * (p[k] - place.at);

        let mut gone: BTreeSet<u32> = BTreeSet::new();
        for (object, [low, high]) in self.spans(place.axis) {
            let mut middle = [0.0; 3];
            middle[k] = 0.5 * (low + high);
            if !whole.contains(&object) || out(middle) <= 0.0 {
                continue;
            }
            let own = self.skins.iter().filter(|s| s.object == Some(object));
            let furthest = own
                .flat_map(Skin::points)
                .max_by(|a, b| out(*a).total_cmp(&out(*b)));
            if furthest.is_some_and(|p| holds([p[0], p[1]])) {
                gone.insert(object);
            }
        }

        let empty = || Mass {
            objects: self.objects,
            ..Mass::default()
        };
        let [mut rest, mut beyond] = [empty(), empty()];
        for s in &self.skins {
            if let Some(object) = s.object.filter(|o| whole.contains(o)) {
                let to = if gone.contains(&object) {
                    &mut beyond
                } else {
                    &mut rest
                };
                to.skins.push(*s);
                continue;
            }
            let far = half(&s.corners, k, place.at, place.side);
            let points: Vec<Vec3> = far.iter().map(|c| c.position).collect();
            if far.len() < 3 || !holds(topmost(&points)) {
                rest.skins.push(*s);
                continue;
            }
            beyond.fan(&far, s);
            rest.fan(&half(&s.corners, k, place.at, place.side.other()), s);
        }
        let mut edges = |list: &[[Vec3; 2]], of: fn(&mut Mass) -> &mut Vec<[Vec3; 2]>| {
            for &[a, b] in list {
                let (da, db) = (out(a), out(b));
                let far = if da > db { a } else { b };
                if da.max(db) <= 0.0 || !holds([far[0], far[1]]) {
                    of(&mut rest).push([a, b]);
                } else if da.min(db) >= 0.0 {
                    of(&mut beyond).push([a, b]);
                } else {
                    let mid = add(a, scale(sub(b, a), da / (da - db)));
                    let (first, last) = if da > 0.0 {
                        (&mut beyond, &mut rest)
                    } else {
                        (&mut rest, &mut beyond)
                    };
                    of(first).push([a, mid]);
                    of(last).push([mid, b]);
                }
            }
        };
        edges(&self.open, |m| &mut m.open);
        edges(&self.foot, |m| &mut m.foot);
        [rest, beyond]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::comb;

    fn high(at: f32, wing: Option<Vec2>) -> Place {
        Place {
            wing,
            ..Place::whole(Axis::Y, at, Side::High)
        }
    }

    #[test]
    fn a_cut_through_two_wings_is_two_cuts_and_none_through_the_body() {
        let cuts = Cuts::new(&comb());
        let through = |w: &&Wing| w.place.axis == Axis::Y;
        let wings: Vec<&Wing> = cuts.wings.iter().filter(through).collect();
        assert!(!wings.is_empty());
        for w in &wings {
            // Seen from the wings' ends the body holds them together.
            assert_eq!(w.place.side, Side::High);
            assert!(w.place.at > 4.0 && w.place.at < 9.0, "{:?}", w.place);
            // Two walls 3 high and a top 3 wide.
            assert!((w.section.long - 9.0).abs() < 1e-3, "{}", w.section.long);
        }
        // Cut the other way, the wings are side by side only near their
        // ends, and there is one wing on each side of the gap.
        assert!(cuts.wings.iter().all(|w| w.place.axis != Axis::X));
    }

    #[test]
    fn one_wing_comes_away_and_the_other_is_not_touched() {
        let comb = comb();
        let place = high(6.0, Some([0.0, 6.0]));
        let [rest, wing] = comb.split(&place, &BTreeSet::new());
        let [low, up] = wing.bounds();
        assert_eq!((low, up), ([0.0, 6.0, 0.0], [3.0, 12.0, 3.0]));
        assert!((rest.area() + wing.area() - comb.area()).abs() < 1e-3);
        let other = |m: &Mass| {
            let on = |s: &&Skin| s.points().iter().all(|p| p[0] >= 7.0);
            m.skins.iter().filter(on).count()
        };
        assert_eq!((other(&rest), other(&wing)), (other(&comb), 0));

        let [near, both] = comb.split(&high(6.0, None), &BTreeSet::new());
        assert_eq!(both.bounds()[1], [10.0, 12.0, 3.0]);
        assert_eq!(near.bounds()[1], [10.0, 6.0, 3.0]);
    }

    #[test]
    fn a_stretch_ends_in_the_same_wing() {
        let plots = Plots::new(&comb());
        let (left, right) = (|y: f32| [0.0, y], |y: f32| [10.0, y]);
        let near = high(5.0, Some(left(5.0)));
        assert!(plots.is_one_stretch(&near, &high(7.0, Some(left(7.0)))));
        assert!(!plots.is_one_stretch(&near, &high(7.0, Some(right(7.0)))));
        // From within the body both wings lie beyond.
        let body = high(2.0, Some(left(2.0)));
        assert!(!plots.is_one_stretch(&body, &high(7.0, Some(left(7.0)))));
    }

    #[test]
    fn wings_that_run_into_each_other_meet() {
        let comb = comb();
        let [rest, wing] = comb.split(&high(6.0, Some([0.0, 6.0])), &BTreeSet::new());
        let others = rest.part(Axis::Y, 6.0, Side::High, &BTreeSet::new());
        let others = Plots::new(&others);
        assert!(!others.meets(&Plots::new(&wing)));
        assert!(others.meets(&Plots::new(&wing.along(Axis::X, 5.0))));
        assert!(!others.meets(&Plots::default()) && !Plots::default().meets(&others));
    }
}
