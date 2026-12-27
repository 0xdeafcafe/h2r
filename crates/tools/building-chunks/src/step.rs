//! What is done to a building. Every step cuts it, right across or through
//! one wing, and puts what is left together at cuts that are the same, so a
//! closed building stays closed. [`apply`] measures that on the faces
//! themselves, whatever the step was chosen by.

use std::collections::BTreeSet;

use building_kit::geom::{Transform, Vec2, Vec3, add, dot, length, scale, sub};
use serde::{Deserialize, Serialize};

use crate::mass::{Axis, Mass, Side, far};
use crate::patch::{Block, swap};
use crate::source::Source;
use crate::wing::{Place, Plots};
use crate::{Error, Result};

/// How far apart two edges at a seam may lie.
const NEAR: f32 = 0.012;
/// Edges are compared at places this far apart.
const STEP: f32 = 0.25;
/// How far off the plane of a joint its edges may lie.
const FLAT: f32 = 0.11;
/// How near a cut or a joint two parts may be over the same ground.
const BESIDE: f32 = 0.5;
/// A stretch upwards shorter than this is no storey.
const LOW: f32 = 1.0;

/// One change. A place is along its axis, in units, as the building stands
/// after the steps before.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// What lies between two cuts comes `times` more after itself, and what
    /// was beyond moves on.
    Repeat { cut: Place, to: f32, times: u32 },
    /// What lies between two cuts is left out, and what was beyond moves up.
    Drop { cut: Place, to: f32 },
    /// What is not on the side kept is its mirror image. Never upright.
    Mirror { axis: Axis, at: f32, keep: Side },
    /// What is at `cut` is what is at `theirs` in another structure, moved.
    Join {
        cut: Place,
        with: String,
        theirs: Place,
        moved: Transform,
    },
    /// Another structure, moved, stands against this one where both are open
    /// at a joint. `at` is the plane they meet in.
    Attach {
        axis: Axis,
        at: f32,
        with: String,
        moved: Transform,
    },
    /// What is in a block of the building is what another structure has
    /// there once it is moved, or this one where `with` is none.
    Swap {
        puts: Puts,
        block: Block,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        with: Option<String>,
        moved: Transform,
    },
}

/// What a [`Step::Swap`] is for.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Puts {
    /// A doorway, a window or an arch.
    Opening,
    /// A flight or a ramp.
    Stairs,
    /// Wall, in the place of one of those.
    Wall,
}

/// Where a step put two cuts together.
#[derive(Copy, Clone, Debug, PartialEq, Serialize)]
pub struct Seam {
    pub axis: Axis,
    pub at: f32,
    /// The length of the edges there that meet no other.
    pub open: f32,
    /// It goes round this, and not right across.
    pub block: Option<Block>,
}

impl Step {
    /// The step in words, for a person.
    pub fn says(&self) -> String {
        let way = |axis: Axis| match axis {
            Axis::X => "along its length",
            Axis::Y => "across it",
            Axis::Z => "up",
        };
        let of = |cut: &Place| match (cut.wing, cut.axis) {
            (None, _) => "it",
            (Some(_), Axis::Z) => "one tower",
            (Some(_), _) => "one wing",
        };
        let what = |cut: &Place, to: f32| {
            let long = (to - cut.at).abs();
            match cut.axis {
                Axis::Z if long < LOW => format!("{long:.1} of the height of {}", of(cut)),
                Axis::Z => format!("A storey of {long:.1} of {}", of(cut)),
                axis => format!("{long:.1} of {} {}", of(cut), way(axis)),
            }
        };
        match self {
            Step::Repeat { cut, to, times } => {
                let more = match times {
                    1 => "once more".to_string(),
                    2 => "twice more".to_string(),
                    n => format!("{n} times more"),
                };
                format!("{}, {more}", what(cut, *to))
            }
            Step::Drop { cut, to } => format!("{} left out", what(cut, *to)),
            Step::Mirror { axis, .. } => format!("One end mirrored {}", way(*axis)),
            Step::Join {
                cut, with, theirs, ..
            } => {
                let part = match (cut.axis, cut.side, theirs.wing) {
                    (Axis::Z, Side::High, None) => "The top",
                    (Axis::Z, Side::High, Some(_)) => "A tower's top",
                    (Axis::Z, Side::Low, _) => "The foot",
                    (_, _, Some(_)) => "A wing",
                    (_, _, None) => "An end",
                };
                format!("{part} of {with} for that of {}", of(cut))
            }
            Step::Attach { with, axis, .. } => {
                format!("{with} joined on where both are open, {}", way(*axis))
            }
            Step::Swap { puts, with, .. } => {
                let of = with.as_deref().unwrap_or("its own");
                match puts {
                    Puts::Opening => format!("An opening of {of} put in"),
                    Puts::Stairs => format!("Stairs of {of} put in"),
                    Puts::Wall => "An opening or stairs taken away, the wall carried on".into(),
                }
            }
        }
    }
}

/// The length of the edges on either side of a cut that lie along none of
/// the other side's. Under the ground does not count.
pub fn unmet(mass: &Mass, axis: Axis, at: f32) -> f32 {
    unmet_between(&[mass], axis, at)
}

/// [`unmet`] of a few buildings that stand together.
fn unmet_between(all: &[&Mass], axis: Axis, at: f32) -> f32 {
    let mut sides = [Vec::new(), Vec::new()];
    for mass in all {
        for (all, own) in sides.iter_mut().zip(mass.at_cut(axis, at)) {
            all.extend(own);
        }
    }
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

/// How far a point is from a stretch.
fn off(p: Vec3, [a, b]: [Vec3; 2]) -> f32 {
    let (d, e) = (sub(b, a), sub(p, a));
    let t = (dot(d, e) / dot(d, d).max(1e-9)).clamp(0.0, 1.0);
    length(sub(e, scale(d, t)))
}

/// The share of an edge that lies along any of `others`.
fn along(edge: &[Vec3; 2], others: &[[Vec3; 2]]) -> f32 {
    let [a, b] = *edge;
    let count = (length(sub(b, a)) / STEP).ceil().max(1.0) as usize;
    let met = (0..count).filter(|i| {
        let p = add(a, scale(sub(b, a), (*i as f32 + 0.5) / count as f32));
        others.iter().any(|o| off(p, *o) <= NEAR)
    });
    met.count() as f32 / count as f32
}

/// Two open buildings where they stand against each other: what is still
/// open of both, and how much of that is at the joint they closed.
pub(crate) fn closed_at(
    here: &[[Vec3; 2]],
    there: &[[Vec3; 2]],
    axis: Axis,
    at: f32,
) -> (Vec<[Vec3; 2]>, f32) {
    let k = axis.index();
    let flat = |list: &[[Vec3; 2]]| -> Vec<[Vec3; 2]> {
        let in_it = |e: &&[Vec3; 2]| e.iter().all(|p| (p[k] - at).abs() <= FLAT);
        list.iter().filter(in_it).copied().collect()
    };
    let (ours, theirs) = (flat(here), flat(there));
    let mut left = Vec::new();
    let mut bounds = [[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]];
    for (list, others) in [(here, &theirs), (there, &ours)] {
        for e in list {
            let share = along(e, others);
            if share < 0.99 {
                left.push((*e, share));
            }
            for p in e.iter().filter(|_| share > 0.5) {
                for i in 0..3 {
                    bounds[0][i] = bounds[0][i].min(p[i] - FLAT);
                    bounds[1][i] = bounds[1][i].max(p[i] + FLAT);
                }
            }
        }
    }
    let within = |e: &[Vec3; 2]| {
        let p = scale(add(e[0], e[1]), 0.5);
        (0..3).all(|i| p[i] >= bounds[0][i] && p[i] <= bounds[1][i])
    };
    let open = left
        .iter()
        .filter(|(e, _)| within(e))
        .map(|(e, share)| (1.0 - share) * length(sub(e[1], e[0])))
        .sum();
    (left.into_iter().map(|(e, _)| e).collect(), open)
}

/// The structure a step names.
fn named<'a>(sources: &'a [Source], key: &str) -> Result<&'a Source> {
    let found = sources.iter().find(|s| s.key == key);
    found.ok_or_else(|| Error::Missing(key.into()))
}

/// Puts what a step made in place of a wing beside the rest. Refused when it
/// runs into another wing.
fn beside(rest: &Mass, cut: &Place, added: &[Mass]) -> Result<()> {
    if cut.wing.is_none() {
        return Ok(());
    }
    // A little out of the cut: what stands before it may reach over it.
    let at = cut.at + cut.way() * BESIDE;
    let others = rest.part(cut.axis, at, cut.side, &BTreeSet::new());
    let others = Plots::new(&others);
    if added.iter().any(|m| others.meets(&Plots::new(m))) {
        return Err(Error::Crowded);
    }
    Ok(())
}

/// Does `step` to a building. Gives it back with the seams it made.
pub fn apply(mass: &Mass, step: &Step, sources: &[Source]) -> Result<(Mass, Vec<Seam>)> {
    // The parts in a row, and where each but the first begins.
    let (parts, axis, places) = match step {
        Step::Repeat { cut, to, times } => {
            let whole = mass.loose(cut.axis);
            let [rest, beyond] = mass.split(cut, &whole);
            let far = Place {
                at: *to,
                wing: None,
                ..*cut
            };
            let [bay, end] = beyond.split(&far, &whole);
            let long = to - cut.at;
            let mut parts = vec![rest, bay.clone()];
            for i in 1..=*times {
                parts.push(bay.along(cut.axis, i as f32 * long));
            }
            parts.push(end.along(cut.axis, *times as f32 * long));
            beside(&parts[0], cut, &parts[1..])?;
            let places = (0..parts.len() - 1).map(|i| cut.at + i as f32 * long);
            (parts, cut.axis, places.collect::<Vec<f32>>())
        }
        Step::Drop { cut, to } => {
            let whole = mass.loose(cut.axis);
            let [rest, beyond] = mass.split(cut, &whole);
            let far = Place {
                at: *to,
                wing: None,
                ..*cut
            };
            let [_, end] = beyond.split(&far, &whole);
            let parts = vec![rest, end.along(cut.axis, cut.at - to)];
            beside(&parts[0], cut, &parts[1..])?;
            (parts, cut.axis, vec![cut.at])
        }
        Step::Mirror { axis, at, keep } => {
            // Everything is cut: an object's image meets it as a wall's does.
            let kept = mass.part(*axis, *at, *keep, &BTreeSet::new());
            let image = kept.mirrored(*axis, *at);
            (vec![kept, image], *axis, vec![*at])
        }
        Step::Join {
            cut,
            with,
            theirs,
            moved,
        } => {
            let with = &named(sources, with)?.mass;
            let [rest, _] = mass.split(cut, &mass.loose(cut.axis));
            let [_, other] = with.split(theirs, &with.loose(theirs.axis));
            let parts = vec![rest, other.moved(moved)];
            beside(&parts[0], cut, &parts[1..])?;
            (parts, cut.axis, vec![cut.at])
        }
        Step::Attach {
            axis,
            at,
            with,
            moved,
        } => return attach(mass, &named(sources, with)?.mass.moved(moved), *axis, *at),
        Step::Swap {
            block, with, moved, ..
        } => {
            let other = match with {
                Some(key) => &named(sources, key)?.mass,
                None => mass,
            };
            let (out, seam) = swap(mass, other, block, moved);
            return Ok((out, vec![seam]));
        }
    };
    let seams = places
        .into_iter()
        .enumerate()
        .map(|(i, at)| Seam {
            axis,
            at,
            open: unmet_between(&[&parts[i], &parts[i + 1]], axis, at),
            block: None,
        })
        .collect();
    let mut parts = parts.into_iter();
    let mut out = parts.next().unwrap_or_default();
    parts.for_each(|p| out.add(p));
    Ok((out, seams))
}

/// Stands `other` against a building where both are open.
fn attach(mass: &Mass, other: &Mass, axis: Axis, at: f32) -> Result<(Mass, Vec<Seam>)> {
    // Away from the joint no two parts of them stand on the same ground, or
    // one stands on the other.
    let is_apart = if axis == Axis::Z {
        let ([low, high], [bottom, top]) = (mass.bounds(), other.bounds());
        high[2] <= bottom[2] + BESIDE || top[2] <= low[2] + BESIDE
    } else {
        let none = BTreeSet::new();
        let sides = |of: &Mass| {
            let low = of.part(axis, at - BESIDE, Side::Low, &none);
            let high = of.part(axis, at + BESIDE, Side::High, &none);
            [low, high].map(|m| Plots::new(&m))
        };
        let (ours, theirs) = (sides(mass), sides(other));
        ours.iter().zip(&theirs).all(|(a, b)| !a.meets(b))
    };
    if !is_apart {
        return Err(Error::Crowded);
    }
    let (left, open) = closed_at(&mass.open, &other.open, axis, at);
    let mut out = mass.clone();
    out.add(other.clone());
    out.open = left;
    let seam = Seam {
        axis,
        at,
        open,
        block: None,
    };
    Ok((out, vec![seam]))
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
    use crate::fixtures::{BAY, comb, hall, source};
    use crate::section::CLOSED;

    fn done(mass: &Mass, step: &Step) -> (Mass, f32) {
        let (out, seams) = apply(mass, step, &[]).unwrap();
        (out, seams.iter().map(|s| s.open).sum())
    }

    fn along(at: f32) -> Place {
        Place::whole(Axis::X, at, Side::High)
    }

    fn wing(at: f32, x: f32) -> Place {
        Place {
            wing: Some([x, at]),
            ..Place::whole(Axis::Y, at, Side::High)
        }
    }

    #[test]
    fn a_bay_comes_again_and_the_hall_stays_closed() {
        let step = Step::Repeat {
            cut: along(1.0),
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
            cut: along(1.0),
            to: 1.0 + BAY,
        };
        let (out, open) = done(&hall(3), &step);
        assert!(open <= CLOSED, "{open}");
        assert!((out.area() - hall(2).area()).abs() < 1e-2);
    }

    #[test]
    fn one_wing_grows_and_the_other_does_not() {
        let step = Step::Repeat {
            cut: wing(5.0, 10.0),
            to: 7.0,
            times: 1,
        };
        let (out, open) = done(&comb(), &step);
        assert!(open <= CLOSED, "{open}");
        // The short wing ends at 9, the long one at 12.
        let ends = |m: &Mass, x: [f32; 2]| {
            let points = m.skins.iter().flat_map(|s| s.points());
            let own = points.filter(|p| p[0] >= x[0] && p[0] <= x[1]);
            own.map(|p| p[1]).fold(0.0, f32::max)
        };
        assert_eq!(ends(&comb(), [7.0, 10.0]), 9.0);
        assert!((ends(&out, [7.0, 10.0]) - 11.0).abs() < 1e-4);
        assert_eq!(ends(&out, [0.0, 3.0]), 12.0);
        // Two walls 3 high and a top 3 wide, 2 longer.
        assert!((out.area() - comb().area() - 18.0).abs() < 1e-2);
        assert_eq!(step.says(), "2.0 of one wing across it, once more");
    }

    #[test]
    fn a_wing_is_another_structures_and_may_not_run_into_the_rest() {
        let sources = [source("comb-1", comb())];
        // The source stands with its middle over 0, 0.
        let theirs = Place {
            wing: Some([-5.0, 0.0]),
            ..Place::whole(Axis::Y, 0.0, Side::High)
        };
        // Its long wing in place of the short one, 7 further along.
        let step = |x: f32| Step::Join {
            cut: wing(6.0, 10.0),
            with: "comb-1".into(),
            theirs,
            moved: Transform {
                offset: [x, 6.0, 0.0],
                ..Transform::default()
            },
        };
        let (out, seams) = apply(&comb(), &step(12.0), &sources).unwrap();
        assert!(seams[0].open <= CLOSED, "{seams:?}");
        let points = out.skins.iter().flat_map(|s| s.points());
        let far = points.filter(|p| p[0] > 6.0).map(|p| p[1]);
        assert!((far.fold(0.0, f32::max) - 12.0).abs() < 1e-4);
        assert_eq!(
            apply(&comb(), &step(6.0), &sources),
            Err(Error::Crowded),
            "over the long wing"
        );
    }

    #[test]
    fn two_structures_open_at_the_same_joint_close_each_other() {
        // A hall whose end wall was cut away, and its mirror image.
        let mut open = hall(2);
        let end = 2.0 * BAY;
        open.skins
            .retain(|s| s.points().iter().any(|p| p[0] < end - 1e-3));
        let p = [
            [end, -0.3, 0.0],
            [end, -0.3, 3.0],
            [end, 6.0, 3.0],
            [end, 6.0, 0.0],
        ];
        open.open = vec![[p[0], p[1]], [p[1], p[2]], [p[2], p[3]]];
        let sources = [Source {
            mass: open.clone(),
            ..source("half-1", open.clone())
        }];
        let step = |x: f32| Step::Attach {
            axis: Axis::X,
            at: end,
            with: "half-1".into(),
            moved: Transform {
                mirror: true,
                offset: [x, 0.0, 0.0],
                ..Transform::default()
            },
        };
        let (out, seams) = apply(&open, &step(2.0 * end), &sources).unwrap();
        assert_eq!((out.open.len(), seams[0].open), (0, 0.0));
        assert!((out.bounds()[1][0] - 2.0 * end).abs() < 1e-4);
        // Standing in each other they do not.
        let within = apply(&open, &step(end + 1.0), &sources);
        assert_eq!(within, Err(Error::Crowded));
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
            cut: along(1.0),
            to: 2.25,
        };
        assert!(done(&hall(3), &step).1 > 5.0);
    }

    #[test]
    fn another_structure_has_to_be_there() {
        let step = Step::Join {
            cut: along(1.0),
            with: "tower".into(),
            theirs: along(1.0),
            moved: Transform::default(),
        };
        let why = apply(&hall(1), &step, &[]).unwrap_err().to_string();
        assert_eq!(
            why,
            "The building uses tower, which is not one of its style's structures."
        );
    }
}
