//! Whether a building is one body: what touches hangs together, whichever
//! faces share an edge. A post on a floor is one body with it, two halls a
//! street apart are two.

use std::collections::BTreeMap;

use building_kit::geom::{Vec3, length};

use crate::mass::Mass;
use crate::source::ON_GROUND;

/// Things in one cube of this side touch.
const CELL: f32 = 0.5;
/// And things this near the next cube reach into it.
const SLACK: f32 = 0.05;

/// How much of a building is not of its largest body, as shares of its area.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Bodies {
    /// Of every other body.
    pub apart: f32,
    /// Of the bodies that stand on nothing.
    pub floating: f32,
}

fn root(of: &mut [u32], mut i: u32) -> u32 {
    while of[i as usize] != i {
        of[i as usize] = of[of[i as usize] as usize];
        i = of[i as usize];
    }
    i
}

fn join(of: &mut [u32], a: u32, b: u32) {
    let (a, b) = (root(of, a), root(of, b));
    of[a.max(b) as usize] = a.min(b);
}

fn cube(x: f32) -> i32 {
    (x / CELL).floor() as i32
}

/// Hands `put` each cube a face runs through.
fn cubes(p: [Vec3; 3], normal: Vec3, mut put: impl FnMut([i32; 3])) {
    // Looked at along the axis it faces most.
    let k = (0..3)
        .max_by(|a, b| normal[*a].abs().total_cmp(&normal[*b].abs()))
        .unwrap_or(2);
    let (u, v) = ((k + 1) % 3, (k + 2) % 3);
    let span = |i: usize| {
        let low = p.iter().map(|p| p[i]).fold(f32::INFINITY, f32::min);
        let high = p.iter().map(|p| p[i]).fold(f32::NEG_INFINITY, f32::max);
        [low - SLACK, high + SLACK]
    };
    let ([a, b], [c, d], [low, high]) = (span(u), span(v), span(k));
    let lean = [normal[u] / normal[k], normal[v] / normal[k]];
    let half = 0.5 * CELL + SLACK;
    let deep = half * (lean[0].abs() + lean[1].abs()) + SLACK;
    for i in cube(a)..=cube(b) {
        for j in cube(c)..=cube(d) {
            let middle = [i, j].map(|n| (n as f32 + 0.5) * CELL);
            let is_in = (0..3).all(|e| {
                let (from, to) = (p[e], p[(e + 1) % 3]);
                let out = [to[v] - from[v], from[u] - to[u]];
                let off = p.map(|p| (p[u] - middle[0]) * out[0] + (p[v] - middle[1]) * out[1]);
                let far = half * (out[0].abs() + out[1].abs());
                off.iter().any(|x| *x <= far) && off.iter().any(|x| *x >= -far)
            });
            if !is_in {
                continue;
            }
            let here = p[0][k] - lean[0] * (middle[0] - p[0][u]) - lean[1] * (middle[1] - p[0][v]);
            for n in cube((here - deep).max(low))..=cube((here + deep).min(high)) {
                let mut at = [0; 3];
                (at[u], at[v], at[k]) = (i, j, n);
                put(at);
            }
        }
    }
}

/// Finds the bodies of a building. What is under the ground joins what
/// stands on it, and is not counted itself.
pub fn bodies(mass: &Mass) -> Bodies {
    let mut of: Vec<u32> = (0..mass.skins.len() as u32).collect();
    // Faces that share a corner first, which leaves few to tell apart.
    let mut corners: BTreeMap<[i32; 3], u32> = BTreeMap::new();
    for (i, s) in mass.skins.iter().enumerate() {
        for p in s.points() {
            let key = p.map(|x| (x * 64.0).round() as i32);
            let there = *corners.entry(key).or_insert(i as u32);
            join(&mut of, i as u32, there);
        }
    }
    let is_one = |of: &mut [u32]| {
        let first = (!of.is_empty()).then(|| root(of, 0));
        (0..of.len() as u32).all(|i| Some(root(of, i)) == first)
    };
    if is_one(&mut of) {
        return measured(mass, &mut of);
    }
    let mut held: Vec<([i32; 3], u32)> = Vec::new();
    for (i, s) in mass.skins.iter().enumerate() {
        let normal = s.normal();
        if length(normal) > 0.0 {
            let own = root(&mut of, i as u32);
            cubes(s.points(), normal, |at| held.push((at, own)));
        }
    }
    held.sort_unstable();
    held.dedup();
    for pair in held.windows(2) {
        if pair[0].0 == pair[1].0 {
            join(&mut of, pair[0].1, pair[1].1);
        }
    }
    measured(mass, &mut of)
}

fn measured(mass: &Mass, of: &mut [u32]) -> Bodies {
    /// A body's area and its lowest point.
    struct Body {
        area: f32,
        low: f32,
    }
    let mut found: BTreeMap<u32, Body> = BTreeMap::new();
    for (i, s) in mass.skins.iter().enumerate() {
        let p = s.points();
        let body = found.entry(root(of, i as u32)).or_insert(Body {
            area: 0.0,
            low: f32::INFINITY,
        });
        if p.iter().any(|p| p[2] > 0.0) {
            body.area += 0.5 * length(s.normal());
        }
        body.low = p.iter().map(|p| p[2]).fold(body.low, f32::min);
    }
    let all: f32 = found.values().map(|b| b.area).sum();
    if all <= 0.0 {
        return Bodies::default();
    }
    let most = found.values().map(|b| b.area).fold(0.0, f32::max);
    let in_air = found.values().filter(|b| b.low > ON_GROUND);
    Bodies {
        apart: (1.0 - most / all).max(0.0),
        floating: in_air.map(|b| b.area).fold(0.0, |sum, a| sum + a) / all,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{hall, quad};
    use crate::mass::Axis;

    /// A post by itself, from `low` up.
    fn post(at: [f32; 2], low: f32) -> Mass {
        let mut m = Mass::default();
        let ([a, b], [c, d]) = (at, [at[0] + 0.4, at[1] + 0.4]);
        let high = low + 2.0;
        for [p, q] in [
            [[a, b], [c, b]],
            [[c, b], [c, d]],
            [[c, d], [a, d]],
            [[a, d], [a, b]],
        ] {
            quad(
                &mut m,
                [
                    [p[0], p[1], low],
                    [q[0], q[1], low],
                    [q[0], q[1], high],
                    [p[0], p[1], high],
                ],
            );
        }
        m
    }

    #[test]
    fn what_stands_on_a_building_is_of_it() {
        let mut m = hall(3);
        assert_eq!(bodies(&m), Bodies::default());
        // On the roof, which has no corner there.
        m.add(post([3.1, 3.3], 3.0));
        assert_eq!(bodies(&m), Bodies::default());
    }

    #[test]
    fn what_hangs_over_it_is_not_and_floats() {
        let mut m = hall(3);
        m.add(post([3.1, 3.3], 4.5));
        let found = bodies(&m);
        assert!(found.floating > 0.01, "{found:?}");
        assert!((found.apart - found.floating).abs() < 1e-5);
    }

    #[test]
    fn two_halls_apart_are_two_bodies_that_stand() {
        let mut m = hall(3);
        m.add(hall(3).along(Axis::X, 12.0));
        let found = bodies(&m);
        assert!((found.apart - 0.5).abs() < 1e-3, "{found:?}");
        assert_eq!(found.floating, 0.0);
    }

    #[test]
    fn a_face_that_leans_is_followed_all_along() {
        let mut m = Mass::default();
        quad(
            &mut m,
            [
                [0.0, 0.0, 0.0],
                [9.0, 0.0, 0.0],
                [9.0, 4.0, 5.0],
                [0.0, 4.0, 5.0],
            ],
        );
        // On its middle, away from any corner.
        m.add(post([4.0, 1.8], 2.4));
        assert_eq!(bodies(&m).apart, 0.0);
    }
}
