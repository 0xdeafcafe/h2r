//! The lantern: a brass foot and cap turned on a lathe, a glass belly with a
//! flame in it, two shutters before the flame and a ring to hang by. It is
//! ick's own, made of the numbers here and of no game's.

use std::f32::consts::{PI, TAU};

use crate::{Pose, Shape, mix};

/// How many flat sides a turned part has.
const SIDES: usize = 20;
/// Brass, its height from the middle and its radius, foot to belly and
/// belly to crown. 1 is half the lantern's height.
const FOOT: [[f32; 2]; 6] = [[-0.86, 0.0], [-0.86, 0.52], [-0.74, 0.56], [-0.64, 0.40], [-0.56, 0.46], [-0.48, 0.46]];
const CAP: [[f32; 2]; 6] = [[0.36, 0.46], [0.44, 0.52], [0.50, 0.50], [0.66, 0.26], [0.74, 0.20], [0.78, 0.0]];
const GLASS: [[f32; 2]; 6] = [[-0.48, 0.42], [-0.28, 0.56], [-0.06, 0.60], [0.14, 0.57], [0.28, 0.50], [0.36, 0.42]];
/// Where the flame is, from the middle.
const FLAME: f32 = -0.08;

const BRASS: [f32; 3] = [0.80, 0.58, 0.27];
const AMBER: [f32; 3] = [1.0, 0.68, 0.24];
const RED: [f32; 3] = [1.0, 0.24, 0.16];
/// Where the light on the brass comes from: over the left shoulder.
const LIGHT: [f32; 3] = [-0.48, 0.62, 0.62];

/// Right, up and towards the person.
type P3 = [f32; 3];

fn turned(pose: &Pose, [x, y, z]: P3) -> P3 {
    let (s, c) = pose.yaw.sin_cos();
    let [x, z] = [x * c + z * s, z * c - x * s];
    let (s, c) = pose.pitch.sin_cos();
    let [y, z] = [y * c - z * s, z * c + y * s];
    let (s, c) = pose.roll.sin_cos();
    [x * c + y * s, y * c - x * s, z]
}

/// On the window, with a little perspective.
fn placed(pose: &Pose, half: f32, p: P3) -> ([f32; 2], f32) {
    let [x, y, z] = turned(pose, p);
    let near = 4.0 / (4.0 - z);
    ([pose.at[0] + x * near * half, pose.at[1] - y * near * half], z)
}

fn flame_ink(pose: &Pose) -> [f32; 3] {
    std::array::from_fn(|i| mix(AMBER[i], RED[i], pose.red))
}

struct Face {
    depth: f32,
    shape: Shape,
}

fn normal(a: P3, b: P3, c: P3) -> P3 {
    let [u, v]: [P3; 2] = [std::array::from_fn(|i| b[i] - a[i]), std::array::from_fn(|i| c[i] - a[i])];
    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    let long = n.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
    n.map(|x| x / long)
}

/// The turned part `profile`, only the sides that face the person. `ink`
/// is given how much a side faces the light and the person, and its height.
fn lathe(pose: &Pose, half: f32, profile: &[[f32; 2]], out: &mut Vec<Face>, ink: impl Fn(f32, f32, f32) -> [f32; 4]) {
    let ring = |[y, r]: [f32; 2], i: usize| {
        let (s, c) = (TAU * i as f32 / SIDES as f32).sin_cos();
        [r * s, y, r * c]
    };
    for pair in profile.windows(2) {
        for i in 0..SIDES {
            let corners = [ring(pair[0], i), ring(pair[0], i + 1), ring(pair[1], i + 1), ring(pair[1], i)];
            let seen = corners.map(|p| turned(pose, p));
            // The first or the last corner pair meets where the radius is 0.
            let n = if pair[0][1] > 0.0 { normal(seen[0], seen[1], seen[2]) } else { normal(seen[0], seen[2], seen[3]) };
            if n[2] <= 0.0 {
                continue;
            }
            let lit = n.iter().zip(LIGHT).map(|(a, b)| a * b).sum::<f32>().max(0.0);
            let colour = ink(lit, n[2], (pair[0][0] + pair[1][0]) * 0.5);
            let depth = seen.iter().map(|p| p[2]).sum::<f32>() / 4.0;
            out.push(Face { depth, shape: Shape { points: corners.map(|p| placed(pose, half, p).0), inks: [colour; 4] } });
        }
    }
}

/// The faces of him at `pose`, `size` points tall, the furthest first.
pub fn shapes(pose: &Pose, size: f32) -> Vec<Shape> {
    let half = size * 0.5;
    let flame = flame_ink(pose);
    let mut faces = Vec::with_capacity(320);
    // The halo is round him and behind him.
    let mut out = glow(pose, half);
    let brass = |lit: f32, facing: f32, y: f32| {
        // The flame lights the brass next to the glass.
        let warm = pose.glow * 0.35 * (1.0 - (y - FLAME).abs()).max(0.0);
        let shine = lit.powi(12) * 0.55;
        let shade = 0.24 + 0.62 * lit + 0.12 * facing;
        let ink = |i: usize| (BRASS[i] * shade + flame[i] * warm * 0.5 + shine).min(1.0);
        [ink(0), ink(1), ink(2), 1.0]
    };
    lathe(pose, half, &FOOT, &mut faces, brass);
    lathe(pose, half, &CAP, &mut faces, brass);
    handle(pose, half, &mut faces);
    let mut front = Vec::with_capacity(120);
    lathe(pose, half, &GLASS, &mut front, |lit, facing, _| {
        // Glass is clear where it is looked through and thick at its rim.
        let rim = (1.0 - facing).powi(2);
        let shine = lit.powi(18) * 0.7;
        let ink = |i: usize| (flame[i] * (0.35 + 0.65 * pose.glow) * 0.8 + 0.2 + shine).min(1.0);
        [ink(0), ink(1), ink(2), (0.16 + 0.5 * rim + shine).min(0.9)]
    });
    faces.sort_by(|a, b| a.depth.total_cmp(&b.depth));
    front.sort_by(|a, b| a.depth.total_cmp(&b.depth));
    // The flame hangs in the glass: over the brass behind it, under the
    // glass before it.
    out.extend(faces.into_iter().map(|f| f.shape));
    out.extend(fire(pose, half));
    out.extend(shutters(pose, half));
    out.extend(front.into_iter().map(|f| f.shape));
    out
}

/// Where his light leaves him, in points.
pub fn flame(pose: &Pose, size: f32) -> [f32; 2] {
    placed(pose, size * 0.5, [0.0, FLAME, 0.45]).0
}

fn fan(centre: [f32; 2], round: &[[f32; 2]], inner: [f32; 4], outer: [f32; 4], out: &mut Vec<Shape>) {
    for i in 0..round.len() {
        let next = round[(i + 1) % round.len()];
        out.push(Shape { points: [centre, round[i], next, centre], inks: [inner, outer, outer, inner] });
    }
}

fn glow(pose: &Pose, half: f32) -> Vec<Shape> {
    let (centre, _) = placed(pose, half, [0.0, FLAME, 0.0]);
    let [r, g, b] = flame_ink(pose);
    let round: Vec<_> = (0..SIDES).map(|i| {
        let (s, c) = (TAU * i as f32 / SIDES as f32).sin_cos();
        [centre[0] + s * half * 1.45, centre[1] + c * half * 1.45]
    }).collect();
    let mut out = Vec::with_capacity(SIDES);
    fan(centre, &round, [r, g, b, 0.34 * pose.glow], [r, g, b, 0.0], &mut out);
    out
}

fn fire(pose: &Pose, half: f32) -> Vec<Shape> {
    let [r, g, b] = flame_ink(pose);
    let mut out = Vec::with_capacity(28);
    // A drop: round below and drawn to a point above, a pale one in it.
    for (tall, wide, ink) in [(0.42, 0.20, [r, g, b, 0.95]), (0.25, 0.11, [1.0, mix(0.95, 0.75, pose.red), mix(0.78, 0.6, pose.red), 1.0])] {
        let tall = tall * (0.65 + 0.4 * pose.glow);
        let round: Vec<_> = (0..14).map(|i| {
            let a = TAU * i as f32 / 14.0;
            let up = (1.0 - a.cos()) * 0.5;
            let x = wide * a.sin() * (1.0 - up * 0.72);
            placed(pose, half, [x, FLAME - 0.16 + up * tall, 0.0]).0
        }).collect();
        let (middle, _) = placed(pose, half, [0.0, FLAME - 0.16 + tall * 0.35, 0.0]);
        fan(middle, &round, ink, [ink[0], ink[1], ink[2], ink[3] * 0.75], &mut out);
    }
    out
}

/// Two brass leaves that come together over the flame, above and below.
fn shutters(pose: &Pose, half: f32) -> Vec<Shape> {
    let shut = 1.0 - pose.open;
    if shut < 0.02 {
        return Vec::new();
    }
    let ink = [BRASS[0] * 0.5, BRASS[1] * 0.5, BRASS[2] * 0.5, 1.0];
    let leaf = |from: f32, to: f32| {
        (0..6).map(move |i| {
            let side = |i: usize| {
                let (s, c) = (PI * (i as f32 / 6.0 - 0.5) * 0.8).sin_cos();
                [0.5 * s, 0.5 * c]
            };
            let ([x0, z0], [x1, z1]) = (side(i), side(i + 1));
            let at = |x, y, z| placed(pose, half, [x, y, z]).0;
            Shape { points: [at(x0, from, z0), at(x1, from, z1), at(x1, to, z1), at(x0, to, z0)], inks: [ink; 4] }
        })
    };
    leaf(0.34, mix(0.34, 0.02, shut)).chain(leaf(-0.44, mix(-0.44, -0.16, shut))).collect()
}

fn handle(pose: &Pose, half: f32, out: &mut Vec<Face>) {
    const PARTS: usize = 14;
    let at = |i: usize, r: f32| {
        let (s, c) = (TAU * i as f32 / PARTS as f32).sin_cos();
        [r * s, 0.90 + r * c, 0.0]
    };
    for i in 0..PARTS {
        let corners = [at(i, 0.13), at(i + 1, 0.13), at(i + 1, 0.19), at(i, 0.19)];
        let shade = 0.45 + 0.4 * (TAU * i as f32 / PARTS as f32).cos().max(0.0);
        let ink = [BRASS[0] * shade, BRASS[1] * shade, BRASS[2] * shade, 1.0];
        let depth = turned(pose, corners[0])[2];
        out.push(Face { depth, shape: Shape { points: corners.map(|p| placed(pose, half, p).0), inks: [ink; 4] } });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const POSE: Pose = Pose { at: [100.0, 100.0], yaw: 0.0, pitch: 0.0, roll: 0.0, glow: 1.0, open: 1.0, red: 0.0 };

    #[test]
    fn he_keeps_to_his_size_and_is_cheap() {
        for yaw in [-1.1, 0.0, 0.7] {
            for pitch in [-0.6, 0.0, 0.6] {
                let shapes = shapes(&Pose { yaw, pitch, open: 0.3, ..POSE }, 64.0);
                assert!(shapes.len() < 480, "{} faces", shapes.len());
                for p in shapes.iter().flat_map(|s| s.points) {
                    assert!((p[0] - 100.0).abs() < 50.0 && (p[1] - 100.0).abs() < 50.0, "{p:?}");
                }
                assert!(shapes.iter().flat_map(|s| s.inks).flatten().all(|c| (0.0..=1.0).contains(&c)));
            }
        }
    }

    #[test]
    fn he_turns_as_a_solid_thing() {
        let ahead = flame(&POSE, 64.0);
        let right = flame(&Pose { yaw: 0.8, ..POSE }, 64.0);
        let down = flame(&Pose { pitch: 0.5, ..POSE }, 64.0);
        assert!(right[0] > ahead[0] + 5.0, "{ahead:?} {right:?}");
        assert!(down[1] > ahead[1] + 3.0, "{ahead:?} {down:?}");
    }

    #[test]
    fn a_fault_is_red() {
        let ink = |red| flame_ink(&Pose { red, ..POSE });
        assert!(ink(0.0)[1] > 0.6 && ink(1.0)[1] < 0.3);
    }
}
