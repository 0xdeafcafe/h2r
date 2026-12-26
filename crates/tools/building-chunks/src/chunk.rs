//! What a building is made of along each axis: the stretches between two
//! cuts that are the same. A stretch where the cut changes and comes back is
//! a bay, or a storey when it stands upright; one where it stays as it is
//! is plain, and only makes the building longer. A wing has its own.

use crate::mass::{Axis, Mass, Side};
use crate::section::Section;
use crate::wing::{Cuts, Place, Wing};

/// The shortest and longest of each, in units: a bay along a wall, and a
/// storey.
const BAY: [f32; 2] = [0.5, 14.0];
const STOREY: [f32; 2] = [1.0, 5.0];
/// The most plain wall one step adds or takes.
const PLAIN: f32 = 4.0;
/// Where a storey may begin: above what stands on the ground.
const BASE: f32 = 0.25;
/// The most cuts looked at beyond each one.
const AHEAD: usize = 16;

/// A stretch a building, or one wing of it, can have more or less of.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Chunk {
    /// Where it begins, and the side it lies on.
    pub cut: Place,
    /// Where it ends, further out along the axis.
    pub to: f32,
    /// The cut does not change between its ends.
    pub plain: bool,
    /// The share of its end where the texture does not run on.
    pub texture: f32,
}

impl Chunk {
    pub fn long(&self) -> f32 {
        (self.to - self.cut.at).abs()
    }

    /// What a report calls it.
    pub fn name(&self) -> &'static str {
        match (self.plain, self.cut.axis) {
            (true, _) => "plain stretch",
            (false, Axis::Z) => "storey",
            (false, _) => "bay",
        }
    }
}

/// Two cuts that are the same.
struct Pair {
    near: usize,
    far: usize,
    plain: bool,
    texture: f32,
}

/// The pairs among cuts across one axis, given from the first one out. More
/// than one may be at the same place, each through its own wing.
fn pairs(cuts: &[&Section]) -> Vec<Pair> {
    let mut out = Vec::new();
    for (near, a) in cuts.iter().enumerate() {
        if a.axis == Axis::Z && a.at < BASE {
            continue;
        }
        let [least, most] = if a.axis == Axis::Z { STOREY } else { BAY };
        let mut plain = true;
        let mut tried = 0;
        let mut next = near + 1;
        while next < cuts.len() {
            let at = cuts[next].at;
            let first = next;
            while next < cuts.len() && cuts[next].at == at {
                next += 1;
            }
            let long = (at - a.at).abs();
            if long == 0.0 {
                continue;
            }
            if long > most || tried >= AHEAD {
                break;
            }
            let mut is_same = false;
            for far in first..next {
                let b = cuts[far];
                let level = (0..2).all(|k| (a.low[k] - b.low[k]).abs() < 0.02);
                if !a.alike(b) || !level {
                    continue;
                }
                tried += 1;
                let Some(meeting) = a.meets(b, [0.0; 2]) else {
                    continue;
                };
                is_same = true;
                if meeting.material == 0.0 && long >= least && (!plain || long <= PLAIN) {
                    out.push(Pair {
                        near,
                        far,
                        plain,
                        texture: meeting.texture,
                    });
                }
            }
            plain &= is_same;
        }
    }
    out
}

/// The chunks of a building, and of each of its wings.
pub fn chunks(cuts: &Cuts) -> Vec<Chunk> {
    let mut out = Vec::new();
    for across in &cuts.across {
        let list: Vec<&Section> = across.iter().collect();
        out.extend(pairs(&list).into_iter().map(|p| Chunk {
            cut: Place::whole(list[p.near].axis, list[p.near].at, Side::High),
            to: list[p.far].at,
            plain: p.plain,
            texture: p.texture,
        }));
    }
    for axis in Axis::ALL {
        for side in [Side::Low, Side::High] {
            let of = |w: &&Wing| w.place.axis == axis && w.place.side == side;
            let mut wings: Vec<&Wing> = cuts.wings.iter().filter(of).collect();
            if side == Side::Low {
                wings.reverse();
            }
            let list: Vec<&Section> = wings.iter().map(|w| &w.section).collect();
            for p in pairs(&list) {
                let (near, far) = (&wings[p.near].place, &wings[p.far].place);
                if cuts.plots.is_one_stretch(near, far) {
                    out.push(Chunk {
                        cut: *near,
                        to: far.at,
                        plain: p.plain,
                        texture: p.texture,
                    });
                }
            }
        }
    }
    out
}

/// How many triangles of a building lie in a chunk that is not a wing's, for
/// a report.
pub fn faces(mass: &Mass, chunk: &Chunk) -> usize {
    let k = chunk.cut.axis.index();
    let middle = |s: &crate::Skin| s.points().iter().map(|p| p[k]).sum::<f32>() / 3.0;
    mass.skins
        .iter()
        .map(middle)
        .filter(|x| *x > chunk.cut.at && *x < chunk.to)
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{BAY, comb, hall};

    #[test]
    fn a_hall_has_bays_and_a_plain_storey() {
        let hall = hall(3);
        let found = chunks(&Cuts::new(&hall));
        assert!(found.iter().all(|c| c.cut.wing.is_none()));
        let along: Vec<&Chunk> = found.iter().filter(|c| c.cut.axis == Axis::X).collect();
        let bay = |c: &&&Chunk| !c.plain && (c.long() - BAY).abs() < 1e-3;
        assert!(
            along.iter().all(|c| !c.plain || c.long() < 2.0),
            "{along:?}"
        );
        let one = along.iter().find(bay).unwrap();
        assert_eq!(one.name(), "bay");
        assert!(faces(&hall, one) >= 10);
        // Nothing changes on the way up.
        let mut up = found.iter().filter(|c| c.cut.axis == Axis::Z).peekable();
        assert!(up.peek().is_some() && up.all(|c| c.plain));
    }

    #[test]
    fn a_wing_can_be_longer_by_itself() {
        let found = chunks(&Cuts::new(&comb()));
        let of_wing: Vec<&Chunk> = found.iter().filter(|c| c.cut.wing.is_some()).collect();
        assert!(!of_wing.is_empty());
        for c in of_wing {
            assert!(c.cut.axis == Axis::Y && c.plain, "{c:?}");
            assert!(c.cut.at > 4.0 && c.to < 9.0 && c.to > c.cut.at, "{c:?}");
        }
    }
}
