//! A structure as it is shown where it is about to stand
//! (docs/apps/studio/structure-pack.md, "Moved by hand"): its largest faces
//! and its corners, few enough to be sent to a running game at every step of
//! a drag, and all of its faces for the pointer to meet.

use std::collections::BTreeMap;

use mesh_edit::math::{Vec3, cross, dist2, dot, length, normalize, sub};

use crate::level::{EMPTY, grow};
use crate::pack::Packed;

/// The most faces and the most edges shown of one.
pub const FACES: usize = 2000;
pub const EDGES: usize = 3000;
/// Two faces that turn less than this between them share no edge that shows.
const TURN: f32 = 25.0;
/// Corners this near are one, in parts of a unit.
const NEAR: f32 = 1000.0;

/// In the space the pack keeps the structure in.
#[derive(Clone, Debug, PartialEq)]
pub struct Sketch {
    pub bounds: [Vec3; 2],
    pub faces: Vec<[Vec3; 3]>,
    /// The largest of them.
    pub large: Vec<[Vec3; 3]>,
    /// Where two of them meet at an angle or one ends, the longest.
    pub edges: Vec<[Vec3; 2]>,
}

impl Sketch {
    pub fn of(packed: &Packed) -> Sketch {
        Sketch::new(
            packed
                .faces
                .iter()
                .map(|f| f.corners.map(|c| c.position))
                .collect(),
        )
    }

    pub fn new(faces: Vec<[Vec3; 3]>) -> Sketch {
        let mut bounds = EMPTY;
        faces.iter().flatten().for_each(|p| grow(&mut bounds, *p));
        if faces.is_empty() {
            bounds = [[0.0; 3]; 2];
        }
        let edges = edges(&faces);
        let mut large: Vec<(f32, [Vec3; 3])> = faces.iter().map(|f| (area(f), *f)).collect();
        large.sort_by(|a, b| b.0.total_cmp(&a.0));
        large.truncate(FACES);
        Sketch {
            bounds,
            faces,
            large: large.into_iter().map(|(_, f)| f).collect(),
            edges,
        }
    }
}

fn across([a, b, c]: &[Vec3; 3]) -> Vec3 {
    cross(sub(*b, *a), sub(*c, *a))
}

fn area(face: &[Vec3; 3]) -> f32 {
    length(across(face))
}

fn edges(faces: &[[Vec3; 3]]) -> Vec<[Vec3; 2]> {
    let at = |p: Vec3| p.map(|x| (x * NEAR).round() as i64);
    let mut meet: BTreeMap<[[i64; 3]; 2], ([Vec3; 2], Vec<Vec3>)> = BTreeMap::new();
    for face in faces.iter().filter(|f| area(f) > 0.0) {
        let normal = normalize(across(face));
        for k in 0..3 {
            let line = [face[k], face[(k + 1) % 3]];
            let mut key = line.map(at);
            key.sort_unstable();
            if key[0] != key[1] {
                meet.entry(key)
                    .or_insert_with(|| (line, Vec::new()))
                    .1
                    .push(normal);
            }
        }
    }
    let flat = TURN.to_radians().cos();
    let shows = |normals: &[Vec3]| match normals {
        [one, rest @ ..] if !rest.is_empty() => rest.iter().any(|n| dot(*one, *n) < flat),
        _ => true,
    };
    let mut out: Vec<[Vec3; 2]> = meet
        .into_values()
        .filter(|(_, normals)| shows(normals))
        .map(|(line, _)| line)
        .collect();
    out.sort_by(|a, b| dist2(b[0], b[1]).total_cmp(&dist2(a[0], a[1])));
    out.truncate(EDGES);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box from the origin, outward sides.
    fn block([x, y, z]: Vec3) -> Vec<[Vec3; 3]> {
        let p = |i: usize| {
            [
                if i & 1 == 0 { 0.0 } else { x },
                if i & 2 == 0 { 0.0 } else { y },
                if i & 4 == 0 { 0.0 } else { z },
            ]
        };
        let sides = [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ];
        sides
            .iter()
            .flat_map(|s| [[p(s[0]), p(s[1]), p(s[2])], [p(s[0]), p(s[2]), p(s[3])]])
            .collect()
    }

    #[test]
    fn a_box_shows_its_twelve_edges_and_not_the_lines_across_its_sides() {
        let s = Sketch::new(block([4.0, 2.0, 1.0]));
        assert_eq!(s.bounds, [[0.0; 3], [4.0, 2.0, 1.0]]);
        assert_eq!((s.faces.len(), s.large.len()), (12, 12));
        assert_eq!(s.edges.len(), 12);
        let long = |e: &[Vec3; 2]| length(sub(e[1], e[0]));
        assert_eq!(long(&s.edges[0]), 4.0, "the longest are first");
        assert!(s.edges.iter().all(|e| [4.0, 2.0, 1.0].contains(&long(e))));
    }

    #[test]
    fn what_is_left_out_of_a_large_one_is_small() {
        let small = block([0.1; 3]);
        let mut faces: Vec<[Vec3; 3]> = (0..400).flat_map(|_| small.clone()).collect();
        faces.extend(block([10.0; 3]));
        let s = Sketch::new(faces.clone());
        assert_eq!(s.faces.len(), faces.len(), "the pointer meets them all");
        assert_eq!(s.large.len(), FACES);
        assert!(s.large[..12].iter().all(|f| area(f) == 100.0));
    }

    #[test]
    fn nothing_has_no_size() {
        let s = Sketch::new(Vec::new());
        assert_eq!(s.bounds, [[0.0; 3]; 2]);
        assert!(s.large.is_empty() && s.edges.is_empty());
    }
}
