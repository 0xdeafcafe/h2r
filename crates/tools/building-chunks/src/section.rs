//! What a cut across a building shows: the line each face makes in it. Two
//! cuts are the same when every line of one lies on a line of the other
//! that shows the same way. What lies under the ground does not count.

use std::collections::BTreeSet;

use building_kit::geom::{Transform, Vec2, Vec3, length};

use crate::mass::{Axis, Mass, far};

/// The narrowest stretch between two corners a cut is made in.
const NARROW: f32 = 0.04;
/// Corners this near each other along the axis are at one place.
const SAME: f32 = 0.01;
/// A stretch longer than this is cut near its ends as well.
const LONG: f32 = 1.0;
/// How far from its ends.
const IN: f32 = 0.25;
/// The most cuts along one axis, the widest stretches first.
const MOST: usize = 200;
/// How far apart two lines may lie and still be one.
const NEAR: f32 = 0.01;
/// How alike they must face, as a cosine.
const ALIKE: f32 = 0.94;
/// Lines are compared at places this far apart.
const STEP: f32 = 0.25;
/// A shorter line is a sliver no hole comes of.
const SLIVER: f32 = 0.03;
/// Two cuts that differ by more than this in a side of their box, or in all
/// their lines together, are not compared further.
const BOX: f32 = 0.02;
const ALL: f32 = 0.2;
/// A texture this far off the one beside it shows, in repeats.
const JUMP: f32 = 0.04;
/// How much may stay open where two cuts that are the same meet.
pub const CLOSED: f32 = 0.05;

/// The line one face makes in a cut.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Line {
    pub ends: [Vec2; 2],
    /// Towards the side that shows, in the cut and one long.
    pub normal: Vec2,
    /// How far the face leans along the axis, from 0 for square to the cut.
    pub slant: f32,
    pub material: u16,
    pub uv: [Vec2; 2],
    /// Of an object that is not cut.
    pub loose: bool,
}

impl Line {
    pub fn long(&self) -> f32 {
        let [a, b] = self.ends;
        let d = [b[0] - a[0], b[1] - a[1]];
        (d[0] * d[0] + d[1] * d[1]).sqrt()
    }

    pub(crate) fn at(&self, t: f32) -> (Vec2, Vec2) {
        let mix = |[a, b]: [Vec2; 2]| [0, 1].map(|k| a[k] + t * (b[k] - a[k]));
        (mix(self.ends), mix(self.uv))
    }

    /// The part above the ground, for an upright cut.
    fn above(self) -> Option<Line> {
        let [a, b] = self.ends;
        match (a[1] >= 0.0, b[1] >= 0.0) {
            (true, true) => Some(self),
            (false, false) => None,
            (from, _) => {
                let (p, uv) = self.at(a[1] / (a[1] - b[1]));
                let p = [p[0], 0.0];
                Some(if from {
                    Line {
                        ends: [a, p],
                        uv: [self.uv[0], uv],
                        ..self
                    }
                } else {
                    Line {
                        ends: [p, b],
                        uv: [uv, self.uv[1]],
                        ..self
                    }
                })
            }
        }
    }
}

/// A cut across a building.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub axis: Axis,
    pub at: f32,
    pub lines: Vec<Line>,
    /// Of the lines that are cut, together.
    pub long: f32,
    /// The box round them.
    pub low: Vec2,
    pub high: Vec2,
}

/// How two cuts that were laid on each other compare.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Meeting {
    /// The length nothing of the other lies along.
    pub open: f32,
    /// The share of the length where the material changes, and where only
    /// its texture jumps.
    pub material: f32,
    pub texture: f32,
}

impl Section {
    pub(crate) fn new(axis: Axis, at: f32, lines: Vec<Line>) -> Section {
        let mut out = Section {
            axis,
            at,
            lines,
            long: 0.0,
            low: [f32::INFINITY; 2],
            high: [f32::NEG_INFINITY; 2],
        };
        for l in out.lines.iter().filter(|l| !l.loose) {
            out.long += l.long();
            for p in l.ends {
                for k in 0..2 {
                    out.low[k] = out.low[k].min(p[k]);
                    out.high[k] = out.high[k].max(p[k]);
                }
            }
        }
        out
    }

    /// The share of what is cut that leans along the axis: a mirror image
    /// would meet it in a crease.
    pub fn creased(&self) -> f32 {
        let leans = self.lines.iter().filter(|l| l.slant > 0.05);
        leans.map(Line::long).sum::<f32>()
            / self.lines.iter().map(Line::long).sum::<f32>().max(1e-6)
    }

    /// The same cut of the building moved. The move keeps what is upright
    /// so, and must turn by quarters.
    pub fn moved(&self, at: &Transform) -> Section {
        let along = at.vector(self.axis.unit());
        let axis = match self.axis {
            Axis::Z => Axis::Z,
            _ if along[0].abs() > 0.5 => Axis::X,
            _ => Axis::Y,
        };
        let point = |p: Vec2| -> Vec3 { at.point(self.axis.deep(self.at, p)) };
        let lines = self.lines.iter().map(|l| Line {
            ends: l.ends.map(|p| axis.flat(point(p))),
            normal: axis.flat(at.vector(self.axis.deep(0.0, l.normal))),
            ..*l
        });
        let place = point([0.0; 2])[axis.index()];
        Section::new(axis, place, lines.collect())
    }

    /// Whether the two may be the same: their boxes and lengths are.
    pub fn alike(&self, other: &Section) -> bool {
        let side = |s: &Section, k: usize| s.high[k] - s.low[k];
        self.long > 0.0
            && (self.long - other.long).abs() <= ALL
            && (0..2).all(|k| (side(self, k) - side(other, k)).abs() <= BOX)
    }

    /// Lays `other` on this one, moved by `by`. `None` when more than
    /// [`CLOSED`] of either would stay open.
    pub fn meets(&self, other: &Section, by: Vec2) -> Option<Meeting> {
        let there = other.over(self, by.map(|x| -x))?;
        let here = self.over(other, by)?;
        (here.open + there.open <= CLOSED).then_some(Meeting {
            open: here.open + there.open,
            ..here
        })
    }

    /// How much of this one's lines lies along `other`'s moved by `by`.
    fn over(&self, other: &Section, by: Vec2) -> Option<Meeting> {
        let mut out = Meeting::default();
        let theirs: Vec<Line> = other
            .lines
            .iter()
            .filter(|l| !l.loose)
            .map(|l| Line {
                ends: l.ends.map(|p| [p[0] + by[0], p[1] + by[1]]),
                ..*l
            })
            .collect();
        let beside = Beside::new(theirs);
        for line in self.lines.iter().filter(|l| !l.loose) {
            let long = line.long();
            if long < SLIVER {
                continue;
            }
            let count = (long / STEP).ceil() as usize;
            for i in 0..count {
                let t = (i as f32 + 0.5) / count as f32;
                let share = long / count as f32;
                let (p, uv) = line.at(t);
                let found: Vec<&Line> = beside
                    .near(p[0])
                    .filter(|l| {
                        let same = l.normal[0] * line.normal[0] + l.normal[1] * line.normal[1];
                        same > ALIKE && far(p, l.ends) <= NEAR
                    })
                    .collect();
                if found.is_empty() {
                    out.open += share;
                    if out.open > CLOSED {
                        return None;
                    }
                    continue;
                }
                match found.iter().find(|l| l.material == line.material) {
                    None => out.material += share,
                    Some(l) => {
                        let (a, b) = (l.at(0.0).0, l.at(1.0).0);
                        let along = [b[0] - a[0], b[1] - a[1]];
                        let of = (p[0] - a[0]) * along[0] + (p[1] - a[1]) * along[1];
                        let of = of / (along[0] * along[0] + along[1] * along[1]).max(1e-9);
                        let there = l.at(of).1;
                        let off = |k: usize| {
                            let d = uv[k] - there[k];
                            (d - d.round()).abs()
                        };
                        if off(0) > JUMP || off(1) > JUMP {
                            out.texture += share;
                        }
                    }
                }
            }
        }
        out.material /= self.long.max(1e-6);
        out.texture /= self.long.max(1e-6);
        Some(out)
    }
}

/// Lines by where they are along the cut, a unit at a time.
struct Beside {
    lines: Vec<Line>,
    from: f32,
    slots: Vec<Vec<u32>>,
}

impl Beside {
    fn new(lines: Vec<Line>) -> Beside {
        let ends = || lines.iter().flat_map(|l| l.ends).map(|p| p[0]);
        let from = ends().fold(f32::INFINITY, f32::min) - NEAR;
        let to = ends().fold(f32::NEG_INFINITY, f32::max) + NEAR;
        let count = if lines.is_empty() {
            0
        } else {
            (to - from) as usize + 1
        };
        let mut slots = vec![Vec::new(); count];
        for (i, l) in lines.iter().enumerate() {
            let [a, b] = l.ends.map(|p| p[0] - from);
            let low = (a.min(b) - NEAR).max(0.0) as usize;
            let high = ((a.max(b) + NEAR) as usize).min(count - 1);
            for slot in &mut slots[low..=high] {
                slot.push(i as u32);
            }
        }
        Beside { lines, from, slots }
    }

    /// The lines that may pass a place along the cut.
    fn near(&self, along: f32) -> impl Iterator<Item = &Line> {
        let slot = along - self.from;
        let slot = (slot >= 0.0)
            .then(|| self.slots.get(slot as usize))
            .flatten();
        slot.into_iter().flatten().map(|i| &self.lines[*i as usize])
    }
}

/// Where a building is cut across `axis`: between its own corners, so no
/// face ever lies in a cut.
pub fn places(mass: &Mass, axis: Axis) -> Vec<f32> {
    let k = axis.index();
    let loose = mass.loose(axis);
    let cut = mass
        .skins
        .iter()
        .filter(|s| s.object.is_none_or(|o| !loose.contains(&o)));
    let mut corners: Vec<f32> = cut.flat_map(|s| s.points().map(|p| p[k])).collect();
    corners.sort_by(f32::total_cmp);
    corners.dedup_by(|b, a| *b - *a < SAME);
    let mut gaps: Vec<[f32; 2]> = corners
        .windows(2)
        .map(|w| [w[0], w[1]])
        .filter(|[a, b]| b - a >= NARROW && (axis != Axis::Z || *a >= 0.0))
        .collect();
    gaps.sort_by(|a, b| (b[1] - b[0]).total_cmp(&(a[1] - a[0])));
    gaps.truncate(MOST);
    let mut out: Vec<f32> = Vec::with_capacity(gaps.len());
    for [a, b] in gaps {
        out.push(0.5 * (a + b));
        if b - a > LONG {
            out.extend([a + IN, b - IN]);
        }
    }
    out.sort_by(f32::total_cmp);
    out
}

/// Every cut across `axis`, in order.
pub fn sections(mass: &Mass, axis: Axis) -> Vec<Section> {
    let k = axis.index();
    let loose: BTreeSet<u32> = mass.loose(axis);
    let places = places(mass, axis);
    let mut lines: Vec<Vec<Line>> = vec![Vec::new(); places.len()];
    for s in &mass.skins {
        let p = s.points();
        let low = p.iter().map(|p| p[k]).fold(f32::INFINITY, f32::min);
        let high = p.iter().map(|p| p[k]).fold(f32::NEG_INFINITY, f32::max);
        let first = places.partition_point(|x| *x <= low);
        let last = places.partition_point(|x| *x < high);
        if first >= last {
            continue;
        }
        let normal = s.normal();
        let long = length(normal).max(1e-9);
        let slant = normal[k].abs() / long;
        let flat = axis.flat(normal);
        let size = (flat[0] * flat[0] + flat[1] * flat[1]).sqrt().max(1e-9);
        for (at, lines) in places[first..last].iter().zip(&mut lines[first..last]) {
            let mut ends = Vec::with_capacity(2);
            for i in 0..3 {
                let (a, b) = (&s.corners[i], &s.corners[(i + 1) % 3]);
                let (da, db) = (a.position[k] - at, b.position[k] - at);
                if (da < 0.0) != (db < 0.0) {
                    let t = da / (da - db);
                    let mix = |p: f32, q: f32| p + t * (q - p);
                    let p: Vec3 = std::array::from_fn(|i| mix(a.position[i], b.position[i]));
                    ends.push((axis.flat(p), [0, 1].map(|i| mix(a.uv[i], b.uv[i]))));
                }
            }
            let [a, b] = ends[..] else { continue };
            let line = Line {
                ends: [a.0, b.0],
                normal: flat.map(|x| x / size),
                slant,
                material: s.material,
                uv: [a.1, b.1],
                loose: s.object.is_some_and(|o| loose.contains(&o)),
            };
            lines.extend(match axis {
                Axis::Z => Some(line),
                _ => line.above(),
            });
        }
    }
    places
        .into_iter()
        .zip(lines)
        .map(|(at, lines)| Section::new(axis, at, lines))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{BAY, hall, quad};

    fn at(list: &[Section], x: f32) -> &Section {
        list.iter()
            .min_by(|a, b| (a.at - x).abs().total_cmp(&(b.at - x).abs()))
            .unwrap()
    }

    #[test]
    fn a_cut_comes_back_a_bay_on_and_not_half_a_bay_on() {
        let cuts = sections(&hall(4), Axis::X);
        let (a, b, pier) = (at(&cuts, 1.0), at(&cuts, 1.0 + BAY), at(&cuts, 2.25));
        assert!(a.alike(b));
        let meeting = a.meets(b, [0.0; 2]).unwrap();
        assert_eq!((meeting.open, meeting.material), (0.0, 0.0));
        // The texture lies flat on the world, so only the faces that run
        // along x would show a jump, and those run on by half a repeat.
        assert!(meeting.texture > 0.5);
        assert!(!a.alike(pier) && a.meets(pier, [0.0; 2]).is_none());
        // Front, back and top; the ground closes it below.
        assert!((a.long - 12.0).abs() < 1e-3, "{}", a.long);
        assert_eq!(a.creased(), 0.0);
    }

    #[test]
    fn what_is_under_the_ground_does_not_count() {
        let mut deep = hall(2);
        let plain = at(&sections(&deep, Axis::X), 1.0).long;
        quad(
            &mut deep,
            [
                [0.0, 0.0, -4.0],
                [5.0, 0.0, -4.0],
                [5.0, 0.0, 0.0],
                [0.0, 0.0, 0.0],
            ],
        );
        let cuts = sections(&deep, Axis::X);
        assert!((at(&cuts, 1.0).long - plain).abs() < 1e-3);
    }

    #[test]
    fn a_turned_buildings_cut_is_the_same_cut() {
        let hall = hall(2);
        let turn = Transform {
            mirror: true,
            turn: [0.0, 1.0],
            offset: [3.0, 4.0, 0.0],
        };
        let cuts = sections(&hall, Axis::X);
        let (moved, there) = (at(&cuts, 1.0).moved(&turn), hall.moved(&turn));
        assert_eq!(moved.axis, Axis::Y);
        let straight = sections(&there, Axis::Y);
        let same = at(&straight, moved.at);
        assert!((same.at - moved.at).abs() < 1e-4);
        assert!(moved.alike(same) && moved.meets(same, [0.0; 2]).is_some());
        assert!(
            moved
                .low
                .iter()
                .zip(same.low)
                .all(|(a, b)| (a - b).abs() < 1e-4)
        );
    }
}
