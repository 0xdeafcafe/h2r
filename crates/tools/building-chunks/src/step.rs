//! What is done to a building. Every step cuts it right across and puts
//! what is left together at cuts that are the same, so a closed building
//! stays closed. [`apply`] measures that on the faces themselves, whatever
//! the step was chosen by.

use std::collections::BTreeSet;

use building_kit::geom::{Transform, Vec2, Vec3, dot, scale};
use serde::{Deserialize, Serialize};

use crate::mass::{Axis, Mass, Side, far};
use crate::source::Source;
use crate::{Error, Result};

/// How far apart two edges at a seam may lie.
const NEAR: f32 = 0.012;
/// Edges are compared at places this far apart.
const STEP: f32 = 0.25;

/// One change. A place is along its axis, in units, as the building stands
/// after the steps before.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// What lies between two cuts comes `times` more after itself, and what
    /// was beyond moves on.
    Repeat {
        axis: Axis,
        from: f32,
        to: f32,
        times: u32,
    },
    /// What lies between two cuts is left out, and what was beyond moves up.
    Drop { axis: Axis, from: f32, to: f32 },
    /// What is not on the side kept is its mirror image. Never upright.
    Mirror { axis: Axis, at: f32, keep: Side },
    /// What is not on the side kept is another structure's, moved.
    Join {
        axis: Axis,
        at: f32,
        keep: Side,
        with: String,
        moved: Transform,
    },
}

/// Where a step put two cuts together.
#[derive(Copy, Clone, Debug, PartialEq, Serialize)]
pub struct Seam {
    pub axis: Axis,
    pub at: f32,
    /// The length of the edges there that meet no other.
    pub open: f32,
}

impl Step {
    /// The step in words, for a person.
    pub fn says(&self) -> String {
        let way = |axis: &Axis| match axis {
            Axis::X => "along its length",
            Axis::Y => "across it",
            Axis::Z => "up",
        };
        let more = |times: &u32| match times {
            1 => "once more".to_string(),
            2 => "twice more".to_string(),
            n => format!("{n} times more"),
        };
        match self {
            Step::Repeat {
                axis: Axis::Z,
                from,
                to,
                times,
            } => format!("A storey of {:.1}, {}", to - from, more(times)),
            Step::Repeat {
                axis,
                from,
                to,
                times,
            } => format!("{:.1} of it {}, {}", to - from, way(axis), more(times)),
            Step::Drop {
                axis: Axis::Z,
                from,
                to,
            } => format!("A storey of {:.1} left out", to - from),
            Step::Drop { axis, from, to } => {
                format!("{:.1} of it {} left out", to - from, way(axis))
            }
            Step::Mirror { axis, .. } => format!("One end mirrored {}", way(axis)),
            Step::Join {
                axis: Axis::Z,
                with,
                keep: Side::Low,
                ..
            } => format!("The top of {with} on it"),
            Step::Join {
                axis: Axis::Z,
                with,
                ..
            } => format!("The foot of {with} under it"),
            Step::Join { axis, with, .. } => format!("An end of {with} {}", way(axis)),
        }
    }
}

/// The length of the edges on either side of a cut that lie along none of
/// the other side's. Under the ground does not count.
pub fn unmet(mass: &Mass, axis: Axis, at: f32) -> f32 {
    let sides = mass.at_cut(axis, at);
    let flat = |list: &[([Vec3; 2], Vec3)]| -> Vec<([Vec2; 2], Vec3)> {
        list.iter()
            .map(|(ends, n)| (ends.map(|p| axis.flat(p)), *n))
            .collect()
    };
    let [low, high] = [flat(&sides[0]), flat(&sides[1])];
    let left = |these: &[([Vec2; 2], Vec3)], those: &[([Vec2; 2], Vec3)]| -> f32 {
        let mut open = 0.0;
        for ([a, b], normal) in these {
            let d = [b[0] - a[0], b[1] - a[1]];
            let long = (d[0] * d[0] + d[1] * d[1]).sqrt();
            let count = (long / STEP).ceil().max(1.0) as usize;
            for i in 0..count {
                let t = (i as f32 + 0.5) / count as f32;
                let p = [a[0] + t * d[0], a[1] + t * d[1]];
                let buried = axis != Axis::Z && p[1] <= 0.0;
                let meets = |(ends, n): &([Vec2; 2], Vec3)| {
                    // A crease is closed: only a face seen from the other
                    // side is not this one going on.
                    dot(*n, *normal) > -0.5 && far(p, *ends) <= NEAR
                };
                if !buried && !those.iter().any(meets) {
                    open += long / count as f32;
                }
            }
        }
        open
    };
    left(&low, &high) + left(&high, &low)
}

/// Does `step` to a building. Gives it back with the seams it made.
pub fn apply(mass: &Mass, step: &Step, sources: &[Source]) -> Result<(Mass, Vec<Seam>)> {
    let (out, axis, places) = match step {
        Step::Repeat {
            axis,
            from,
            to,
            times,
        } => {
            let whole = mass.loose(*axis);
            let mut out = mass.part(*axis, *to, Side::Low, &whole);
            let bay = out.part(*axis, *from, Side::High, &whole);
            let long = to - from;
            for i in 1..=*times {
                out.add(bay.along(*axis, i as f32 * long));
            }
            let beyond = mass.part(*axis, *to, Side::High, &whole);
            out.add(beyond.along(*axis, *times as f32 * long));
            let places = (0..=*times).map(|i| to + i as f32 * long).collect();
            (out, *axis, places)
        }
        Step::Drop { axis, from, to } => {
            let whole = mass.loose(*axis);
            let mut out = mass.part(*axis, *from, Side::Low, &whole);
            let beyond = mass.part(*axis, *to, Side::High, &whole);
            out.add(beyond.along(*axis, from - to));
            (out, *axis, vec![*from])
        }
        Step::Mirror { axis, at, keep } => {
            // Everything is cut: an object's image meets it as a wall's does.
            let mut out = mass.part(*axis, *at, *keep, &BTreeSet::new());
            let image = out.mirrored(*axis, *at);
            out.add(image);
            (out, *axis, vec![*at])
        }
        Step::Join {
            axis,
            at,
            keep,
            with,
            moved,
        } => {
            let with = sources
                .iter()
                .find(|s| s.key == *with)
                .ok_or_else(|| Error::Missing(with.clone()))?;
            let mut out = mass.part(*axis, *at, *keep, &mass.loose(*axis));
            let there = with.mass.moved(moved);
            let whole = there.loose(*axis);
            out.add(there.part(*axis, *at, keep.other(), &whole));
            (out, *axis, vec![*at])
        }
    };
    let seams = places
        .into_iter()
        .map(|at| Seam {
            axis,
            at,
            open: unmet(&out, axis, at),
        })
        .collect();
    Ok((out, seams))
}

/// A move along `axis` and in the cut, after `turn`.
pub(crate) fn placed(turn: &Transform, axis: Axis, along: f32, by: Vec2) -> Transform {
    let mut offset = axis.deep(0.0, by);
    let along = scale(axis.unit(), along);
    offset = std::array::from_fn(|k| offset[k] + along[k]);
    Transform { offset, ..*turn }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{BAY, hall};
    use crate::section::CLOSED;

    fn done(mass: &Mass, step: &Step) -> (Mass, f32) {
        let (out, seams) = apply(mass, step, &[]).unwrap();
        (out, seams.iter().map(|s| s.open).sum())
    }

    #[test]
    fn a_bay_comes_again_and_the_hall_stays_closed() {
        let step = Step::Repeat {
            axis: Axis::X,
            from: 1.0,
            to: 1.0 + BAY,
            times: 2,
        };
        let (out, open) = done(&hall(3), &step);
        assert!(open <= CLOSED, "{open}");
        assert!((out.bounds()[1][0] - 5.0 * BAY).abs() < 1e-3);
        assert!((out.area() - hall(5).area()).abs() < 1e-2);
        assert_eq!(step.says(), "2.5 of it along its length, twice more");
    }

    #[test]
    fn a_bay_is_left_out_and_the_hall_stays_closed() {
        let step = Step::Drop {
            axis: Axis::X,
            from: 1.0,
            to: 1.0 + BAY,
        };
        let (out, open) = done(&hall(3), &step);
        assert!(open <= CLOSED, "{open}");
        assert!((out.area() - hall(2).area()).abs() < 1e-2);
    }

    #[test]
    fn a_mirror_image_always_closes() {
        for (axis, at) in [(Axis::X, 1.0), (Axis::X, 2.25), (Axis::Y, 3.0)] {
            for keep in [Side::Low, Side::High] {
                let (out, open) = done(&hall(3), &Step::Mirror { axis, at, keep });
                assert!(open <= CLOSED, "{axis:?} {at}: {open}");
                let [low, high] = out.bounds();
                let k = axis.index();
                assert!((0.5 * (low[k] + high[k]) - at).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn a_cut_that_does_not_match_is_measured_open() {
        // From a wall into a pilaster.
        let step = Step::Drop {
            axis: Axis::X,
            from: 1.0,
            to: 2.25,
        };
        assert!(done(&hall(3), &step).1 > 5.0);
    }

    #[test]
    fn another_structure_has_to_be_there() {
        let step = Step::Join {
            axis: Axis::X,
            at: 1.0,
            keep: Side::Low,
            with: "tower".into(),
            moved: Transform::default(),
        };
        let why = apply(&hall(1), &step, &[]).unwrap_err().to_string();
        assert_eq!(
            why,
            "The building uses tower, which is not one of its style's structures."
        );
    }
}
