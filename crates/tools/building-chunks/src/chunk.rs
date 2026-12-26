//! What a building is made of along each axis: the stretches between two
//! cuts that are the same. A stretch where the cut changes and comes back is
//! a bay, or a storey when it stands upright; one where it stays as it is
//! is plain, and only makes the building longer.

use crate::mass::{Axis, Mass};
use crate::section::Section;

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

/// A stretch a building can have more or less of.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Chunk {
    pub axis: Axis,
    pub from: f32,
    pub to: f32,
    /// The cut does not change between its ends.
    pub plain: bool,
    /// The share of its end where the texture does not run on.
    pub texture: f32,
}

impl Chunk {
    pub fn long(&self) -> f32 {
        self.to - self.from
    }

    /// What a report calls it.
    pub fn name(&self) -> &'static str {
        match (self.plain, self.axis) {
            (true, _) => "plain stretch",
            (false, Axis::Z) => "storey",
            (false, _) => "bay",
        }
    }
}

/// The chunks between the cuts across one axis, by where they begin.
pub fn chunks(cuts: &[Section]) -> Vec<Chunk> {
    let mut out = Vec::new();
    for (i, a) in cuts.iter().enumerate() {
        if a.axis == Axis::Z && a.at < BASE {
            continue;
        }
        let [least, most] = if a.axis == Axis::Z { STOREY } else { BAY };
        let mut plain = true;
        let mut tried = 0;
        for b in &cuts[i + 1..] {
            let long = b.at - a.at;
            if long > most || tried == AHEAD {
                break;
            }
            let level = (0..2).all(|k| (a.low[k] - b.low[k]).abs() < 0.02);
            if !a.alike(b) || !level {
                plain = false;
                continue;
            }
            tried += 1;
            let Some(meeting) = a.meets(b, [0.0; 2]) else {
                plain = false;
                continue;
            };
            if meeting.material == 0.0 && long >= least && (!plain || long <= PLAIN) {
                out.push(Chunk {
                    axis: a.axis,
                    from: a.at,
                    to: b.at,
                    plain,
                    texture: meeting.texture,
                });
            }
        }
    }
    out
}

/// How many triangles of a building lie in a chunk, for a report.
pub fn faces(mass: &Mass, chunk: &Chunk) -> usize {
    let k = chunk.axis.index();
    let middle = |s: &crate::Skin| s.points().iter().map(|p| p[k]).sum::<f32>() / 3.0;
    mass.skins
        .iter()
        .map(middle)
        .filter(|x| *x > chunk.from && *x < chunk.to)
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{BAY, hall};
    use crate::section::sections;

    #[test]
    fn a_hall_has_bays_and_a_plain_storey() {
        let hall = hall(3);
        let along = chunks(&sections(&hall, Axis::X));
        let bay = |c: &&Chunk| !c.plain && (c.long() - BAY).abs() < 1e-3;
        assert!(along.iter().any(|c| bay(&c)));
        assert!(
            along.iter().all(|c| !c.plain || c.long() < 2.0),
            "{along:?}"
        );
        let found = along.iter().find(bay).unwrap();
        assert_eq!(found.name(), "bay");
        assert!(faces(&hall, found) >= 10);
        // Nothing changes on the way up.
        let up = chunks(&sections(&hall, Axis::Z));
        assert!(!up.is_empty() && up.iter().all(|c| c.plain));
    }
}
