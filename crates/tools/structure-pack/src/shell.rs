//! Whether something is a shell: faces on the side players see and nothing
//! behind them, as a level's backdrop is built.
//!
//! It is looked at level from eight ways round. Where a view ends on the
//! back of a face, there was nothing behind to stop it.

use std::collections::BTreeSet;

use building_kit::Face;
use mesh_edit::math::{Vec3, add, cross, dot, sub};

use crate::level::{EMPTY, Level, grow, points};
use crate::matter::Matter;
use crate::take::Taken;

const VIEWS: usize = 8;
/// Each view's side, in samples.
const SIDE: usize = 64;
/// What stands this close round it can hide its back.
const ROUND: f32 = 2.0;
/// A back this much further off than a front is the other side of one wall.
const THIN: f32 = 0.01;

#[derive(Copy, Clone, PartialEq)]
enum Seen {
    Nothing,
    Front,
    Back,
    /// Something else, in front of it.
    Other,
}

/// The share of what is seen of a structure that is the back of a face.
pub(crate) fn backs(level: &Level, taken: &Taken, matters: &[Matter]) -> f32 {
    if taken.faces.is_empty() {
        return 0.0;
    }
    let solid = |f: &Face| {
        let is = matters.get(usize::from(f.material)).copied();
        matches!(is, Some(Matter::Built | Matter::Glow | Matter::Ground))
    };
    let mine: BTreeSet<u32> = taken.faces.iter().map(|f| f.from).collect();
    let within = [
        taken.bounds[0].map(|x| x - ROUND),
        taken.bounds[1].map(|x| x + ROUND),
    ];
    let near = |f: &Face| {
        let mut bounds = EMPTY;
        points(f).into_iter().for_each(|p| grow(&mut bounds, p));
        (0..3).all(|k| bounds[0][k] <= within[1][k] && bounds[1][k] >= within[0][k])
    };
    let own = taken.faces.iter().map(|f| (&f.face, true));
    let round = level.structure.faces.iter().enumerate();
    let round = round
        .filter(|(i, f)| !mine.contains(&(*i as u32)) && near(f))
        .map(|(_, f)| (f, false));
    let faces: Vec<([Vec3; 3], Vec3, bool)> = own
        .chain(round)
        .filter(|(f, _)| solid(f))
        .map(|(f, own)| {
            let p = points(f);
            let normal = cross(sub(p[1], p[0]), sub(p[2], p[0]));
            let shown = f.corners.iter().fold([0.0; 3], |n, c| add(n, c.normal));
            let way = if dot(normal, shown) < 0.0 { -1.0 } else { 1.0 };
            (p, normal.map(|x| x * way), own)
        })
        .collect();

    let mut counts = [0usize; 2];
    for k in 0..VIEWS {
        // A little off square, so no wall is seen on its edge.
        let turn = 0.17 + k as f32 * std::f32::consts::TAU / VIEWS as f32;
        for seen in view(&faces, turn, &taken.bounds) {
            counts[0] += usize::from(seen == Seen::Front);
            counts[1] += usize::from(seen == Seen::Back);
        }
    }
    counts[1] as f32 / (counts[0] + counts[1]).max(1) as f32
}

fn view(faces: &[([Vec3; 3], Vec3, bool)], turn: f32, bounds: &[Vec3; 2]) -> Vec<Seen> {
    let (s, c) = turn.sin_cos();
    let (eye, right) = ([c, s, 0.0], [-s, c, 0.0]);
    let middle: Vec3 = std::array::from_fn(|k| 0.5 * (bounds[0][k] + bounds[1][k]));
    let half: Vec3 = std::array::from_fn(|k| 0.5 * (bounds[1][k] - bounds[0][k]));
    let wide = (half[0] * right[0].abs() + half[1] * right[1].abs()).max(0.05);
    let high = half[2].max(0.05);
    let side = SIDE as f32;
    let place = |p: Vec3| {
        let p = sub(p, middle);
        [
            side * (0.5 + 0.5 * dot(p, right) / wide),
            side * (0.5 + 0.5 * p[2] / high),
            dot(p, eye),
        ]
    };
    let mut near = vec![(f32::NEG_INFINITY, Seen::Nothing); SIDE * SIDE];
    for (p, normal, own) in faces {
        let front = dot(*normal, eye) > 0.0;
        let what = match (own, front) {
            (false, _) => Seen::Other,
            (true, true) => Seen::Front,
            (true, false) => Seen::Back,
        };
        let further = if front { 0.0 } else { THIN };
        let q = p.map(place);
        let turn = |a: Vec3, b: Vec3, x: f32, y: f32| {
            (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])
        };
        let whole = turn(q[0], q[1], q[2][0], q[2][1]);
        if whole.abs() < 1e-6 {
            continue;
        }
        let span = |k: usize| {
            let low = q.iter().map(|q| q[k]).fold(f32::INFINITY, f32::min);
            let high = q.iter().map(|q| q[k]).fold(f32::NEG_INFINITY, f32::max);
            low.max(0.0) as usize..(high.max(0.0) as usize + 1).min(SIDE)
        };
        for y in span(1) {
            for x in span(0) {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let a = turn(q[1], q[2], fx, fy) / whole;
                let b = turn(q[2], q[0], fx, fy) / whole;
                let c = 1.0 - a - b;
                if a < 0.0 || b < 0.0 || c < 0.0 {
                    continue;
                }
                let at = a * q[0][2] + b * q[1][2] + c * q[2][2] - further;
                let there = &mut near[y * SIDE + x];
                if at > there.0 {
                    *there = (at, what);
                }
            }
        }
    }
    near.into_iter().map(|(_, seen)| seen).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{STONE, Sketch, recipe};
    use crate::matter::{Words, matter};
    use crate::recipe::Volume;
    use crate::take::take;

    fn share(s: &Sketch) -> f32 {
        let level = s.level();
        let words = Words::default();
        let materials = level.structure.materials.iter();
        let matters: Vec<Matter> = materials.map(|m| matter(m, &words)).collect();
        let all = recipe(vec![Volume::Prism {
            prism: vec![[-1.0, -1.0], [9.0, -1.0], [9.0, 7.0], [-1.0, 7.0]],
            from: -1.0,
            to: 9.0,
        }]);
        backs(&level, &take(&level, &all, &words), &matters)
    }

    /// A wall eight long and four tall at `y`, seen from one side.
    fn wall(s: &mut Sketch, y: f32, shows_back: bool) {
        let ends = if shows_back { [8.0, 0.0] } else { [0.0, 8.0] };
        let [a, b] = ends;
        s.quad([[a, y, 0.0], [b, y, 0.0], [b, y, 4.0], [a, y, 4.0]], STONE);
    }

    #[test]
    fn a_building_shows_no_backs_and_a_wall_of_one_side_shows_half() {
        let mut s = Sketch::new();
        s.cuboid([0.0; 3], [8.0, 6.0, 4.0], STONE);
        assert_eq!(share(&s), 0.0);

        let mut s = Sketch::new();
        wall(&mut s, 0.0, false);
        let one = share(&s);
        assert!((one - 0.5).abs() < 0.1, "{one}");
        // Its other side a hair behind, as walls are built.
        wall(&mut s, 0.0, true);
        assert_eq!(share(&s), 0.0);
    }

    #[test]
    fn a_back_against_something_else_is_not_seen() {
        let mut s = Sketch::new();
        wall(&mut s, 6.0, false);
        // A hill behind it, past what is taken.
        s.cuboid([-9.0, 7.5, -1.0], [17.0, 8.0, 9.0], STONE);
        let hidden = share(&s);
        assert!(hidden < 0.35, "{hidden}");
    }
}
