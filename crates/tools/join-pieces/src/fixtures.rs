//! Invented sides for the tests. Nothing here is from a disc.

use building_kit::{Corner, Face, Part};
use mesh_edit::math::{Vec3, cross, normalize, sub};

use crate::{Area, Join, Problem, Skin};

pub const FLOOR: &str = r"scenarios\shaders\yard\metal_floor";
pub const WALL: &str = r"scenarios\shaders\yard\metal_panel";
pub const GLASS: &str = r"scenarios\shaders\yard\blue_glass";

pub fn skin() -> Skin {
    Skin { faces: Vec::new(), materials: [FLOOR, WALL, GLASS].map(str::to_owned).into() }
}

/// Four corners, counter-clockwise from the side that shows. Its picture goes
/// twice into a unit.
pub fn quad(skin: &mut Skin, p: [Vec3; 4], material: u16) {
    let normal = normalize(cross(sub(p[1], p[0]), sub(p[2], p[0])));
    let corner = |p: Vec3| {
        let [u, v] = match normal {
            n if n[2].abs() > 0.5 => [p[0], p[1]],
            n if n[1].abs() > 0.5 => [p[0], p[2]],
            _ => [p[1], p[2]],
        };
        Corner { position: p, normal, uv: [2.0 * u, 2.0 * v] }
    };
    for t in [[p[0], p[1], p[2]], [p[0], p[2], p[3]]] {
        skin.faces.push(Face { corners: t.map(corner), material, part: Part::Room(0) });
    }
}

/// A level floor from `a` to `b` at height `z`, a unit a square so that its
/// edge has many corners.
pub fn floor(skin: &mut Skin, a: [f32; 2], b: [f32; 2], z: f32) {
    let steps = [b[0] - a[0], b[1] - a[1]].map(|w| w.round() as i32);
    for i in 0..steps[0] {
        for j in 0..steps[1] {
            let (x, y) = (a[0] + i as f32, a[1] + j as f32);
            quad(skin, [[x, y, z], [x + 1.0, y, z], [x + 1.0, y + 1.0, z], [x, y + 1.0, z]], 0);
        }
    }
}

/// A box, closed all round.
pub fn block(skin: &mut Skin, a: Vec3, b: Vec3) {
    let p = |x: usize, y: usize, z: usize| [[a, b][x][0], [a, b][y][1], [a, b][z][2]];
    quad(skin, [p(0, 0, 1), p(1, 0, 1), p(1, 1, 1), p(0, 1, 1)], 0);
    quad(skin, [p(0, 1, 0), p(1, 1, 0), p(1, 0, 0), p(0, 0, 0)], 1);
    quad(skin, [p(0, 0, 0), p(1, 0, 0), p(1, 0, 1), p(0, 0, 1)], 1);
    quad(skin, [p(1, 0, 0), p(1, 1, 0), p(1, 1, 1), p(1, 0, 1)], 1);
    quad(skin, [p(1, 1, 0), p(0, 1, 0), p(0, 1, 1), p(1, 1, 1)], 1);
    quad(skin, [p(0, 1, 0), p(0, 0, 0), p(0, 0, 1), p(0, 1, 1)], 1);
}

/// A box round what is meant.
pub fn around(a: Vec3, b: Vec3) -> Area {
    Area { within: Some([a, b]), ..Area::default() }
}

/// A corridor along x from `a` to `b`, 4 wide and 2 high, cut open at both
/// ends.
pub fn corridor(a: f32, b: f32, z: f32) -> Skin {
    let mut out = skin();
    floor(&mut out, [a, -2.0], [b, 2.0], z);
    let (l, h) = (z, z + 2.0);
    quad(&mut out, [[a, 2.0, l], [b, 2.0, l], [b, 2.0, h], [a, 2.0, h]], 1);
    quad(&mut out, [[b, -2.0, l], [a, -2.0, l], [a, -2.0, h], [b, -2.0, h]], 1);
    quad(&mut out, [[a, 2.0, h], [b, 2.0, h], [b, -2.0, h], [a, -2.0, h]], 1);
    out
}

/// A floor cut off at x 0 and another at x 8, `rise` higher.
pub fn platforms(rise: f32) -> [Skin; 2] {
    let (mut a, mut b) = (skin(), skin());
    floor(&mut a, [-4.0, -2.0], [0.0, 2.0], 0.0);
    floor(&mut b, [8.0, -2.0], [12.0, 2.0], rise);
    [a, b]
}

pub fn joined([a, b]: &[Skin; 2], areas: [&Area; 2]) -> Result<Join, Problem> {
    Join::new([a, b], areas, ["Lockout".into(), "Blackout".into()])
}

/// The two platforms, joined.
pub fn across(rise: f32) -> Join {
    let areas = [around([-1.0, -1.0, -0.5], [0.5, 1.0, 0.5]), around([7.5, -1.0, rise - 0.5], [9.0, 1.0, rise + 0.5])];
    joined(&platforms(rise), [&areas[0], &areas[1]]).unwrap()
}

/// A round floor at height 0, in 24 parts.
pub fn round(middle: [f32; 2], radius: f32) -> Skin {
    let mut out = skin();
    let at = |i: usize| {
        let (s, c) = (i as f32 * std::f32::consts::TAU / 24.0).sin_cos();
        [middle[0] + radius * c, middle[1] + radius * s, 0.0]
    };
    let corner = |p: Vec3| Corner { position: p, normal: [0.0, 0.0, 1.0], uv: [2.0 * p[0], 2.0 * p[1]] };
    for i in 0..24 {
        let t = [[middle[0], middle[1], 0.0], at(i), at((i + 1) % 24)];
        out.faces.push(Face { corners: t.map(corner), material: 0, part: Part::Room(0) });
    }
    out
}

/// Two corridors with open ends at x 0 and x 8, and a pane of glass in one.
pub fn corridors() -> Join {
    let (mut a, b) = (corridor(-6.0, 0.0, 0.0), corridor(8.0, 14.0, 0.0));
    quad(&mut a, [[-4.0, 1.99, 0.5], [-5.0, 1.99, 0.5], [-5.0, 1.99, 1.5], [-4.0, 1.99, 1.5]], 2);
    let areas = [around([-1.0, -1.0, -0.5], [0.5, 1.0, 0.5]), around([7.5, -1.0, -0.5], [9.0, 1.0, 0.5])];
    joined(&[a, b], [&areas[0], &areas[1]]).unwrap()
}
