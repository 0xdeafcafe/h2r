//! Joints: where a structure was parted from something larger, and another
//! piece can join it (docs/apps/studio/structure-pack.md, "Joints").
//!
//! An opening is a joint when all of it lies in one plane, square across or
//! level, and its outlines close. Any other opening is only a hole.

use std::collections::{BTreeMap, BTreeSet};

use mesh_edit::math::{Vec3, add, dot, newell, normalize, scale};
use serde::{Deserialize, Serialize};

use crate::close::{Closed, Hole, Was};
use crate::level::Level;
use crate::pack::Stand;
use crate::recipe::Recipe;
use crate::rim::{Across, OpenEdge, Weld};
use crate::volume::{Convex, Side};

/// How far off its plane an edge of a section may lie.
const FLAT: f32 = 0.1;
/// Ends this close are one corner.
const WELD: f32 = 0.05;
/// An outline may be open this near its foot: ground or a floor closes it.
const FOOT: f32 = 0.3;
/// Outlines on one side of a cut this close are one section: the outside of
/// a wall and its inside.
const TOGETHER: f32 = 0.5;
/// The widest and highest doorway, about 6 by 5 m, and end of a walkway.
const DOORWAY: [f32; 2] = [2.0, 1.7];
const BRIDGE: [f32; 2] = [5.0, 5.0];
/// A turn that meets another joint is kept to this part of a degree.
const FINE: f32 = 1000.0;

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JointKind {
    Doorway,
    /// The end of a walkway or a corridor.
    Bridge,
    /// Level, between one floor and the next.
    Storey,
    /// Upright and wider or higher than a walkway: a building goes on there.
    Bay,
}

impl JointKind {
    pub fn key(self) -> &'static str {
        match self {
            JointKind::Doorway => "doorway",
            JointKind::Bridge => "bridge",
            JointKind::Storey => "storey",
            JointKind::Bay => "bay",
        }
    }
}

/// Where another piece can join.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Joint {
    /// Its kind and a number, `doorway-1`: its own in one structure.
    pub name: String,
    pub kind: JointKind,
    /// The middle of the foot of the section; of a storey, its middle.
    pub at: Vec3,
    /// Square to the section and out of the structure. It is level, or
    /// straight up or down for a storey.
    pub out: Vec3,
    /// Across and up, round every outline of it; for a storey, along x and y.
    pub size: [f32; 2],
    /// The open edges, the structure on the left seen from the side each
    /// face shows. They may be several outlines: a wall has two sides.
    pub edges: Vec<[Vec3; 2]>,
}

impl Joint {
    /// Whether another could be the other side of it: a quick first test, by
    /// kind and size. Their outlines say whether nothing is left open.
    pub fn fits(&self, other: &Joint, slack: f32) -> bool {
        self.kind == other.kind
            && (0..2).all(|k| (self.size[k] - other.size[k]).abs() <= slack)
            && (self.kind != JointKind::Storey || self.out[2] * other.out[2] < 0.0)
    }

    /// Where the structure this is a joint of stands to meet `other`, of a
    /// structure that stands at `there`: face to face, foot on foot. A storey
    /// is turned as the other structure is.
    pub fn meet(&self, other: &Joint, there: &Stand) -> Stand {
        let turn = if self.kind == JointKind::Storey {
            there.turn
        } else {
            let out = there.vector(other.out);
            let way = (-out[1]).atan2(-out[0]) - self.out[1].atan2(self.out[0]);
            // Quarter turns are exact in a `Stand`, so nothing small is left
            // over beside one.
            (way.to_degrees() * FINE).round().rem_euclid(360.0 * FINE) / FINE
        };
        let turned = Stand { at: [0.0; 3], turn };
        let (goal, own) = (there.point(other.at), turned.vector(self.at));
        Stand { at: std::array::from_fn(|k| goal[k] - own[k]), turn }
    }

    /// Whether nothing is left open between this joint of a structure at
    /// `here` and `other` of one at `there`: the ends of every open edge of
    /// each lie on an open edge of the other, within `slack`.
    pub fn shuts(&self, here: &Stand, other: &Joint, there: &Stand, slack: f32) -> bool {
        let placed = |joint: &Joint, stand: &Stand| -> Vec<[Vec3; 2]> {
            joint.edges.iter().map(|e| e.map(|p| stand.point(p))).collect()
        };
        let (mine, theirs) = (placed(self, here), placed(other, there));
        let covers = |of: &[[Vec3; 2]], by: &[[Vec3; 2]]| {
            of.iter().flatten().all(|p| by.iter().any(|e| off_edge(*p, *e) <= slack))
        };
        !mine.is_empty() && covers(&mine, &theirs) && covers(&theirs, &mine)
    }
}

/// How far `p` is from the edge from `a` to `b`.
fn off_edge(p: Vec3, [a, b]: [Vec3; 2]) -> f32 {
    let [way, to] = [b, p].map(|q| add(q, scale(a, -1.0)));
    let long = dot(way, way);
    let along = if long > 0.0 { (dot(to, way) / long).clamp(0.0, 1.0) } else { 0.0 };
    let left = add(to, scale(way, -along));
    dot(left, left).sqrt()
}

/// The joint that a section's open edges make, without a name. `None` when
/// they are not in one plane square to `out`, or do not close. The ground may
/// close the foot of an upright one.
pub fn of(edges: &[[Vec3; 2]], out: Vec3) -> Option<Joint> {
    let storey = out[2].abs() > 0.95;
    if edges.is_empty() || (!storey && out[2].abs() > 0.2) {
        return None;
    }
    let out = if storey {
        [0.0, 0.0, out[2].signum()]
    } else {
        normalize([out[0], out[1], 0.0])
    };
    let across = if storey {
        [1.0, 0.0, 0.0]
    } else {
        [-out[1], out[0], 0.0]
    };
    let up = if storey {
        [0.0, 1.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    // Along the section, up it, and out of it.
    let mut spans = [[f32::INFINITY, f32::NEG_INFINITY]; 3];
    for p in edges.iter().flatten() {
        for (span, way) in spans.iter_mut().zip([across, up, out]) {
            let x = dot(way, *p);
            *span = [span[0].min(x), span[1].max(x)];
        }
    }
    if spans[2][1] - spans[2][0] > 2.0 * FLAT {
        return None;
    }

    let mut weld = Weld::new(WELD);
    let mut ends: BTreeMap<usize, usize> = BTreeMap::new();
    for [a, b] in edges {
        let (a, b) = (weld.at(*a), weld.at(*b));
        if a != b {
            *ends.entry(a).or_default() += 1;
            *ends.entry(b).or_default() += 1;
        }
    }
    let mut loose = ends.iter().filter(|(_, n)| *n % 2 == 1);
    let foot = spans[1][0];
    if !loose.all(|(p, _)| !storey && weld.points[*p][2] <= foot + FOOT) {
        return None;
    }

    let size = [spans[0][1] - spans[0][0], spans[1][1] - spans[1][0]];
    if size.iter().any(|x| *x < 2.0 * FLAT) {
        return None;
    }
    let within = |most: [f32; 2]| size[0] <= most[0] && size[1] <= most[1];
    let kind = match () {
        _ if storey => JointKind::Storey,
        _ if within(DOORWAY) => JointKind::Doorway,
        _ if within(BRIDGE) => JointKind::Bridge,
        _ => JointKind::Bay,
    };
    let middle = |span: [f32; 2]| 0.5 * (span[0] + span[1]);
    let height = if storey { middle(spans[1]) } else { foot };
    let at = [
        scale(across, middle(spans[0])),
        scale(up, height),
        scale(out, middle(spans[2])),
    ];
    Some(Joint {
        name: String::new(),
        kind,
        at: at.into_iter().fold([0.0; 3], add),
        out,
        size,
        edges: edges.to_vec(),
    })
}

/// Names joints by kind, in the order they are in.
pub fn name(joints: &mut [Joint]) {
    let mut counts: BTreeMap<JointKind, usize> = BTreeMap::new();
    for j in joints {
        let n = counts.entry(j.kind).or_default();
        *n += 1;
        j.name = format!("{}-{n}", j.kind.key());
    }
}

/// The joints of a structure: its doorways, and the openings its own cut
/// made. An opening that is one is no longer among `closed`'s holes.
pub(crate) fn joints(
    level: &Level,
    recipe: &Recipe,
    edges: &[OpenEdge],
    closed: &mut Closed,
) -> Vec<Joint> {
    let mut out: Vec<Joint> = Vec::new();
    for door in &closed.doors {
        let points = &level.structure.openings[usize::from(*door)].points;
        let round: Vec<[Vec3; 2]> = (0..points.len())
            .map(|i| [points[i], points[(i + 1) % points.len()]])
            .collect();
        let open = edges.iter().filter(|e| {
            e.door == Some(*door)
                && match e.across {
                    Across::Cut(_) => true,
                    Across::Left { matter, .. } => matter.belongs(),
                    Across::Open => false,
                }
        });
        let open: Vec<&OpenEdge> = open.collect();
        let facing = open
            .iter()
            .fold([0.0; 3], |sum, e| add(sum, scale(e.facing, e.length())));
        let way = normalize(newell(points));
        let way = if dot(way, facing) < 0.0 {
            scale(way, -1.0)
        } else {
            way
        };
        if let Some(joint) = of(&round, way) {
            out.push(Joint {
                edges: open.iter().map(|e| e.ends).collect(),
                ..joint
            });
        }
    }

    // The holes one side of the cut made alone, those beside each other
    // together.
    let mut sides: BTreeMap<Side, Vec<Vec<usize>>> = BTreeMap::new();
    for (i, (hole, _)) in closed.left.iter().enumerate() {
        let [Was::Cut(side)] = hole.was[..] else {
            continue;
        };
        let lots = sides.entry(side).or_default();
        let beside = |lot: &Vec<usize>| lot.iter().any(|j| together(hole, &closed.left[*j].0));
        let (with, without): (Vec<_>, Vec<_>) = lots.drain(..).partition(beside);
        let mut lot = with.concat();
        lot.push(i);
        *lots = without;
        lots.push(lot);
    }
    let mut joined: BTreeSet<usize> = BTreeSet::new();
    for (side, lots) in sides {
        let volume = recipe.cut.get(usize::from(side.volume));
        let shape = volume.filter(|_| !side.leave).and_then(Convex::new);
        let Some((way, _)) = shape.and_then(|s| s.sides.get(usize::from(side.plane)).copied())
        else {
            continue;
        };
        for lot in lots {
            let of_lot = lot.iter().flat_map(|i| &closed.left[*i].0.edges);
            let round: Vec<[Vec3; 2]> = of_lot.map(|e| edges[*e as usize].ends).collect();
            if let Some(joint) = of(&round, way) {
                out.push(joint);
                joined.extend(lot);
            }
        }
    }
    let mut i = 0;
    closed.left.retain(|_| {
        i += 1;
        !joined.contains(&(i - 1))
    });
    name(&mut out);
    out
}

fn together(a: &Hole, b: &Hole) -> bool {
    (0..3).all(|k| {
        a.bounds[0][k] <= b.bounds[1][k] + TOGETHER && b.bounds[0][k] <= a.bounds[1][k] + TOGETHER
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rectangle square to x, its corner at `[x, y, z]`.
    fn round(x: f32, y: f32, z: f32, wide: f32, high: f32) -> Vec<[Vec3; 2]> {
        let p = [
            [x, y, z],
            [x, y + wide, z],
            [x, y + wide, z + high],
            [x, y, z + high],
        ];
        (0..4).map(|i| [p[i], p[(i + 1) % 4]]).collect()
    }

    #[test]
    fn a_section_is_a_joint_by_its_size_and_the_way_it_faces() {
        let door = of(&round(4.0, 1.0, 2.0, 1.0, 1.2), [1.0, 0.0, 0.0]).unwrap();
        assert_eq!(door.kind, JointKind::Doorway);
        assert_eq!((door.at, door.out), ([4.0, 1.5, 2.0], [1.0, 0.0, 0.0]));
        assert!((door.size[0] - 1.0).abs() < 1e-5 && (door.size[1] - 1.2).abs() < 1e-5);
        let walk = of(&round(4.0, 0.0, 0.0, 3.0, 2.0), [-1.0, 0.0, 0.0]).unwrap();
        assert_eq!(walk.kind, JointKind::Bridge);
        assert_eq!(walk.at, [4.0, 1.5, 0.0]);
        let bay = of(&round(4.0, 0.0, 0.0, 9.0, 3.0), [1.0, 0.0, 0.0]).unwrap();
        assert_eq!(bay.kind, JointKind::Bay);
        assert!(!door.fits(&walk, 0.1) && walk.fits(&walk.clone(), 0.0));
        let level: Vec<[Vec3; 2]> = round(0.0, 1.0, 2.0, 4.0, 3.0)
            .iter()
            .map(|e| e.map(|[x, y, z]| [z, y, x + 5.0]))
            .collect();
        let storey = of(&level, [0.0, 0.0, 1.0]).unwrap();
        assert_eq!(
            (storey.kind, storey.at),
            (JointKind::Storey, [3.5, 3.0, 5.0])
        );
        let below = of(&level, [0.0, 0.0, -1.0]).unwrap();
        assert!(storey.fits(&below, 0.0) && !storey.fits(&storey.clone(), 0.0));
    }

    #[test]
    fn a_structure_stands_with_its_doorway_against_another() {
        // The tower's doorway faces its front, the walkway's its left.
        let tower = of(&round(4.0, 1.0, 2.0, 1.0, 1.2), [1.0, 0.0, 0.0]).unwrap();
        let turned: Vec<[Vec3; 2]> =
            round(3.0, 0.0, 0.5, 1.0, 1.2).iter().map(|e| e.map(|[x, y, z]| [y, x, z])).collect();
        let walkway = of(&turned, [0.0, 1.0, 0.0]).unwrap();
        for there in [
            Stand { at: [0.0; 3], turn: 0.0 },
            Stand { at: [10.0, -4.0, 1.5], turn: 90.0 },
            Stand { at: [-3.0, 8.0, 0.0], turn: 37.5 },
        ] {
            let here = walkway.meet(&tower, &there);
            let (met, goal) = (here.point(walkway.at), there.point(tower.at));
            assert!((0..3).all(|k| (met[k] - goal[k]).abs() < 1e-3), "{met:?} and {goal:?}");
            let faces = dot(here.vector(walkway.out), there.vector(tower.out));
            assert!((faces + 1.0).abs() < 1e-3, "back to back, not {faces}");
            assert!(walkway.shuts(&here, &tower, &there, 0.01));
            let aside = Stand { at: [here.at[0], here.at[1], here.at[2] + 0.2], ..here };
            assert!(!walkway.shuts(&aside, &tower, &there, 0.01));
        }
        assert_eq!(walkway.meet(&tower, &Stand { at: [0.0; 3], turn: 0.0 }).turn, 90.0);
    }

    #[test]
    fn an_opening_of_the_same_size_and_another_outline_does_not_shut() {
        let door = of(&round(0.0, 0.0, 0.0, 1.0, 1.0), [1.0, 0.0, 0.0]).unwrap();
        let p = [[0.0, 0.5, 0.0], [0.0, 1.0, 0.5], [0.0, 0.5, 1.0], [0.0, 0.0, 0.5]];
        let diamond: Vec<[Vec3; 2]> = (0..4).map(|i| [p[i], p[(i + 1) % 4]]).collect();
        let diamond = of(&diamond, [-1.0, 0.0, 0.0]).unwrap();
        assert!(door.fits(&diamond, 1e-4));
        let there = Stand { at: [0.0; 3], turn: 0.0 };
        assert!(!door.shuts(&door.meet(&diamond, &there), &diamond, &there, 0.05));
    }

    #[test]
    fn a_wall_with_two_sides_is_one_section() {
        let both = [
            round(4.0, 0.0, 0.0, 4.0, 3.0),
            round(4.0, 0.3, 0.2, 3.4, 2.6),
        ]
        .concat();
        let joint = of(&both, [1.0, 0.0, 0.0]).unwrap();
        assert_eq!((joint.size, joint.edges.len()), ([4.0, 3.0], 8));
    }

    #[test]
    fn what_does_not_close_or_is_not_flat_is_none() {
        let mut open = round(4.0, 0.0, 0.0, 3.0, 2.0);
        // The ground may close the foot, and nothing the top.
        open.remove(0);
        assert!(of(&open, [1.0, 0.0, 0.0]).is_some());
        let mut open = round(4.0, 0.0, 0.0, 3.0, 2.0);
        open.remove(2);
        assert!(of(&open, [1.0, 0.0, 0.0]).is_none());
        let mut bent = round(4.0, 0.0, 0.0, 3.0, 2.0);
        bent[2][0][0] += 1.0;
        bent[1][1][0] += 1.0;
        assert!(of(&bent, [1.0, 0.0, 0.0]).is_none());
        let sloped = normalize([1.0, 0.0, 1.0]);
        assert!(of(&round(4.0, 0.0, 0.0, 3.0, 2.0), sloped).is_none());
    }

    #[test]
    fn names_count_by_kind() {
        let door = of(&round(4.0, 1.0, 2.0, 1.0, 1.2), [1.0, 0.0, 0.0]).unwrap();
        let bay = of(&round(4.0, 0.0, 0.0, 9.0, 3.0), [1.0, 0.0, 0.0]).unwrap();
        let mut all = [door.clone(), bay, door];
        name(&mut all);
        assert_eq!(all.map(|j| j.name), ["doorway-1", "bay-1", "doorway-2"]);
    }
}
