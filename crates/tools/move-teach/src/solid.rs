//! Solid shapes as lit faces, flattened onto the picture far ones first.

use std::f32::consts::TAU;

use crate::V3;

/// How many sides a shaft, a head and a ring's tube have.
const SIDES: usize = 10;
/// How many pieces a whole ring is made of.
const ROUND: usize = 64;
/// Of an arrow's length, its head.
const HEAD: f32 = 0.24;
/// How much wider than its shaft a head is.
const FLARE: f32 = 2.8;
/// Where the light comes from, and the least a face is lit.
const LIGHT: V3 = [-0.4, -0.5, 0.77];
const DIM: f32 = 0.45;

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn scale(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn unit(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l > 1e-9 { scale(a, 1.0 / l) } else { [0.0; 3] }
}

/// Two directions square to `axis` and to each other, so that the first
/// turned about `axis` goes towards the second.
fn across(axis: V3) -> (V3, V3) {
    let a = unit(axis);
    let other = if a[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
    let u = unit(cross(other, a));
    (u, cross(a, u))
}

/// `v` turned `radians` about the unit `axis`, counter-clockwise seen from its end.
fn turned(v: V3, axis: V3, radians: f32) -> V3 {
    let (s, c) = radians.sin_cos();
    add(add(scale(v, c), scale(cross(axis, v), s)), scale(axis, dot(axis, v) * (1.0 - c)))
}

/// One flat face of a solid: its corners in order and the way it faces out.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub corners: Vec<V3>,
    pub out: V3,
}

fn circle(centre: V3, u: V3, v: V3, radius: f32, i: usize) -> V3 {
    let (s, c) = (i as f32 / SIDES as f32 * TAU).sin_cos();
    add(centre, add(scale(u, c * radius), scale(v, s * radius)))
}

/// A round shaft of `radius` from `from`, ending in a head whose point is `to`.
pub fn arrow(from: V3, to: V3, radius: f32) -> Vec<Face> {
    let way = sub(to, from);
    let dir = unit(way);
    let (u, v) = across(dir);
    let neck = add(from, scale(way, 1.0 - HEAD));
    let wide = radius * FLARE;
    let mut out = Vec::with_capacity(SIDES * 3 + 1);
    for i in 0..SIDES {
        let side = |at: V3, r: f32, i: usize| circle(at, u, v, r, i);
        let mid = unit(add(circle([0.0; 3], u, v, 1.0, i), circle([0.0; 3], u, v, 1.0, i + 1)));
        out.push(Face {
            corners: vec![side(from, radius, i), side(from, radius, i + 1), side(neck, radius, i + 1), side(neck, radius, i)],
            out: mid,
        });
        out.push(Face { corners: vec![side(neck, wide, i), side(neck, wide, i + 1), to], out: unit(add(mid, scale(dir, 0.5))) });
        out.push(Face { corners: vec![neck, side(neck, wide, i + 1), side(neck, wide, i)], out: scale(dir, -1.0) });
    }
    out
}

/// A box about `centre`, `half` as far as each of its faces along `axes`.
pub fn block(centre: V3, axes: [V3; 3], half: f32) -> Vec<Face> {
    let axes = axes.map(unit);
    let mut out = Vec::with_capacity(6);
    for k in 0..3 {
        let (u, v) = (scale(axes[(k + 1) % 3], half), scale(axes[(k + 2) % 3], half));
        for side in [1.0, -1.0] {
            let way = scale(axes[k], side);
            let at = add(centre, scale(way, half));
            let corner = |a: f32, b: f32| add(at, add(scale(u, a), scale(v, b)));
            out.push(Face { corners: vec![corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)], out: way });
        }
    }
    out
}

/// A ring of `radius` about `axis` through `centre`, its tube `tube` thick.
pub fn ring(centre: V3, axis: V3, radius: f32, tube: f32) -> Vec<Face> {
    let a = unit(axis);
    let (u, v) = across(a);
    let at = |i: usize, j: usize| {
        let (s, c) = (i as f32 / ROUND as f32 * TAU).sin_cos();
        let spoke = add(scale(u, c), scale(v, s));
        let (s, c) = (j as f32 / SIDES as f32 * TAU).sin_cos();
        let normal = add(scale(spoke, c), scale(a, s));
        (add(add(centre, scale(spoke, radius)), scale(normal, tube)), normal)
    };
    let mut out = Vec::with_capacity(ROUND * SIDES);
    for i in 0..ROUND {
        for j in 0..SIDES {
            let corners = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
            let normal = unit(corners.iter().fold([0.0; 3], |n, c| add(n, c.1)));
            out.push(Face { corners: corners.map(|c| c.0).to_vec(), out: normal });
        }
    }
    out
}

/// A face on the picture: its corners, how lit it is (0 to 1) and whether it
/// lies behind the middle of what it belongs to.
#[derive(Clone, Debug, PartialEq)]
pub struct Flat {
    pub corners: Vec<[f32; 2]>,
    pub light: f32,
    pub behind: bool,
    far: f32,
}

/// Put the corners of a convex shape on the picture (y down) in clockwise
/// order, as a filled shape's smooth edge needs.
pub fn clockwise(corners: &mut [[f32; 2]]) {
    let next = corners.iter().cycle().skip(1);
    let area: f32 = corners.iter().zip(next).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum();
    if area < 0.0 {
        corners.reverse();
    }
}

/// The faces of `faces` that look at `eye`, projected, the far ones first.
/// `middle` parts the near half of a shape from the half behind.
pub fn flatten(faces: &[Face], eye: V3, middle: V3, project: impl Fn(V3) -> Option<[f32; 2]>) -> Vec<Flat> {
    let light = unit(LIGHT);
    let reach = dot(sub(middle, eye), sub(middle, eye));
    let mut out: Vec<Flat> = faces
        .iter()
        .filter_map(|f| {
            let sum = f.corners.iter().fold([0.0; 3], |n, c| add(n, *c));
            let centre = scale(sum, 1.0 / f.corners.len().max(1) as f32);
            let to = sub(centre, eye);
            if dot(to, f.out) >= 0.0 {
                return None;
            }
            let mut corners = f.corners.iter().map(|c| project(*c)).collect::<Option<Vec<_>>>()?;
            clockwise(&mut corners);
            let lit = DIM + (1.0 - DIM) * dot(f.out, light).max(0.0);
            let far = dot(to, to);
            Some(Flat { corners, light: lit, behind: far > reach, far })
        })
        .collect();
    out.sort_by(|a, b| b.far.total_cmp(&a.far));
    out
}

/// The one turn that takes the axes `from` to the axes `to`: its axis and its
/// angle in radians, never negative. No turn gives Z and nothing.
pub fn turn_between(from: [V3; 3], to: [V3; 3]) -> (V3, f32) {
    // R = to * from-transposed, row a and column b.
    let m = |a: usize, b: usize| (0..3).map(|k| to[k][a] * from[k][b]).sum::<f32>();
    let v = [m(2, 1) - m(1, 2), m(0, 2) - m(2, 0), m(1, 0) - m(0, 1)].map(|x| 0.5 * x);
    let sin = dot(v, v).sqrt();
    let cos = 0.5 * (m(0, 0) + m(1, 1) + m(2, 2) - 1.0);
    let angle = sin.atan2(cos);
    if sin > 1e-5 {
        return (scale(v, 1.0 / sin), angle);
    }
    if cos > 0.0 {
        return ([0.0, 0.0, 1.0], 0.0);
    }
    // Half a turn: the axis is the longest column of R + I.
    let column = |b: usize| [0, 1, 2].map(|a| m(a, b) + if a == b { 1.0 } else { 0.0 });
    let longest = (0..3).map(column).max_by(|a, b| dot(*a, *a).total_cmp(&dot(*b, *b))).unwrap_or([0.0, 0.0, 1.0]);
    (unit(longest), angle)
}

/// The rim of the wedge a turn sweeps: `facing`, flattened square to `axis`,
/// turned `radians` about it, `radius` out from `centre`.
pub fn sweep(centre: V3, axis: V3, facing: V3, radians: f32, radius: f32) -> Vec<V3> {
    let a = unit(axis);
    let flat = sub(facing, scale(a, dot(facing, a)));
    let from = if dot(flat, flat) > 1e-6 { unit(flat) } else { across(a).0 };
    let steps = (radians.abs() / TAU * ROUND as f32).ceil().clamp(1.0, ROUND as f32) as usize;
    (0..=steps).map(|i| add(centre, scale(turned(from, a, radians * i as f32 / steps as f32), radius))).collect()
}

/// The marks of a ruler along `axis` from `start` over `distance`: one each
/// quarter of a world unit and past both ends by one, whole units marked.
pub fn ticks(start: V3, axis: V3, distance: f32) -> Vec<(V3, bool)> {
    const MOST: i32 = 400;
    let a = unit(axis);
    let low = ((distance.min(0.0) - 1.0) * 4.0).floor() as i32;
    let high = ((distance.max(0.0) + 1.0) * 4.0).ceil() as i32;
    (low.max(-MOST)..=high.min(MOST)).map(|k| (add(start, scale(a, k as f32 / 4.0)), k % 4 == 0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const AXES: [V3; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

    fn close(a: V3, b: V3) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4)
    }

    #[test]
    fn an_arrow_ends_at_its_point() {
        let faces = arrow([0.0; 3], [2.0, 0.0, 0.0], 0.05);
        let far = faces.iter().flat_map(|f| &f.corners).map(|c| c[0]).fold(0.0, f32::max);
        assert!((far - 2.0).abs() < 1e-5);
        for f in &faces {
            assert!((dot(f.out, f.out) - 1.0).abs() < 1e-4, "{f:?}");
        }
    }

    #[test]
    fn only_faces_that_look_at_the_eye_are_drawn_and_the_far_ones_first() {
        let faces = ring([0.0; 3], AXES[2], 1.0, 0.05);
        let flat = flatten(&faces, [0.0, -10.0, 5.0], [0.0; 3], |p| Some([p[0], p[2]]));
        assert!(!flat.is_empty() && flat.len() < faces.len() * 3 / 4);
        assert!(flat.windows(2).all(|w| w[0].far >= w[1].far));
        assert!(flat[0].behind && !flat[flat.len() - 1].behind);
    }

    #[test]
    fn the_turn_between_two_poses_is_found_and_sweeps_from_one_to_the_other() {
        let quarter = std::f32::consts::FRAC_PI_2;
        let (axis, angle) = turn_between(AXES, [AXES[1], [-1.0, 0.0, 0.0], AXES[2]]);
        assert!(close(axis, AXES[2]) && (angle - quarter).abs() < 1e-4, "{axis:?} {angle}");
        let rim = sweep([0.0; 3], axis, [1.0, 0.0, 0.5], angle, 2.0);
        assert!(close(rim[0], [2.0, 0.0, 0.0]) && close(rim[rim.len() - 1], [0.0, 2.0, 0.0]), "{rim:?}");
        assert_eq!(turn_between(AXES, AXES).1, 0.0);
        let (axis, angle) = turn_between(AXES, [[-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], AXES[2]]);
        assert!(close(axis, AXES[2]) && (angle - std::f32::consts::PI).abs() < 1e-3);
    }

    #[test]
    fn a_ruler_marks_quarters_and_names_whole_units() {
        let marks = ticks([0.0; 3], AXES[0], -1.5);
        assert!(close(marks[0].0, [-2.5, 0.0, 0.0]) && close(marks[marks.len() - 1].0, [1.0, 0.0, 0.0]));
        assert_eq!(marks.iter().filter(|m| m.1).count(), 4);
    }
}
