//! The stage a tag is tried on: a floor with a ramp, a slope and a drop. In the
//! room it is part of the map ([`crate::room`]). Over an open level it is made
//! of live instances (`world.instance.set`) in clear air, and taken away
//! after. Nothing of the level is moved for it.
//!
//! ```text
//!  y                 +-----+          a ramp at 30 degrees, open at its end
//!  |    start        |ramp>|
//!  +--x  o>    | |  | |    | |        boards, when something is fired
//!              +---------+-------+
//!              | slope > | deck  |    15 degrees up to a drop of 5 units
//!              +---------+-------+
//! ```

use scenario_core::geometry::{Ray, Vec3};
use serde_json::{Value, json};

use crate::{Kind, LIFT};

/// A part of the stage a vehicle is put at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Start,
    Ramp,
    Slope,
    Drop,
}

impl Part {
    pub const ALL: [Self; 4] = [Self::Start, Self::Ramp, Self::Slope, Self::Drop];

    pub fn id(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Ramp => "ramp",
            Self::Slope => "slope",
            Self::Drop => "drop",
        }
    }
}

/// The floor, in the stage's own space: from its low corner to its high one.
const FLOOR: [[f32; 2]; 2] = [[-12.0, -14.0], [44.0, 14.0]];
const THICK: f32 = 1.0;
/// Clear air kept over the floor.
const HEAD: f32 = 7.0;
/// Along x, across y, and how high at the far end.
const RAMP: Wedge = Wedge { x: [14.0, 20.0], y: [4.0, 10.0], high: 3.464 };
const SLOPE: Wedge = Wedge { x: [6.25, 25.0], y: [-12.0, -4.0], high: 5.0 };
/// The slope goes on level to here, and stops.
const EDGE: f32 = 34.0;
/// How far from where you stand each board is, in whole world units.
pub const BOARDS: [u8; 4] = [5, 10, 20, 30];
/// How high over the ground the floor is tried, lowest first, in whole
/// world units.
const HEIGHTS: [u8; 4] = [3, 8, 16, 28];
/// How far up a drop is with no stage to drop from.
const LIFTED: f32 = 5.0;

const GROUND: &str = "starter/human_floor";
const RAISED: &str = "starter/human_concrete";
const BOARD: &str = "starter/human_metal";

struct Wedge {
    x: [f32; 2],
    y: [f32; 2],
    high: f32,
}

/// How a thing stands: `world.object.set`'s three.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub pos: Vec3,
    pub forward: Vec3,
    pub up: Vec3,
}

impl Pose {
    /// Level, facing `yaw` degrees from +x.
    pub fn upright(pos: Vec3, yaw: f32) -> Self {
        let (s, c) = yaw.to_radians().sin_cos();
        Self { pos, forward: [c, s, 0.0], up: [0.0, 0.0, 1.0] }
    }

    /// The way it faces, in degrees from +x.
    pub fn yaw(&self) -> f32 {
        self.forward[1].atan2(self.forward[0]).to_degrees()
    }
}

/// Where the stage is, or the piece of ground that stands in for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    /// The top of the floor under the start.
    pub at: Vec3,
    /// Quarter turns from +x to the way the stage runs.
    pub quarter: u8,
    /// The stage is made there. False on the level's own ground.
    pub built: bool,
}

impl Spot {
    fn turned(&self, v: Vec3) -> Vec3 {
        let (c, s) = match self.quarter % 4 {
            0 => (1.0, 0.0),
            1 => (0.0, 1.0),
            2 => (-1.0, 0.0),
            _ => (0.0, -1.0),
        };
        [v[0] * c - v[1] * s, v[0] * s + v[1] * c, v[2]]
    }

    /// A point of the stage in the world.
    pub fn point(&self, p: Vec3) -> Vec3 {
        let v = self.turned(p);
        [self.at[0] + v[0], self.at[1] + v[1], self.at[2] + v[2]]
    }

    /// The way the stage runs, in degrees from +x.
    pub fn yaw(&self) -> f32 {
        f32::from(self.quarter % 4) * 90.0
    }

    /// Where the player stands: beside a vehicle, or before a thing that is
    /// shot at.
    pub fn stand(&self, kind: Kind) -> Vec3 {
        self.point(match kind {
            Kind::Drive => [-6.0, 4.0, LIFT],
            Kind::Fire | Kind::Damage => [-8.0, 0.0, LIFT],
        })
    }

    /// Where the thing tried is made.
    pub fn start(&self, kind: Kind) -> Vec3 {
        self.point(match kind {
            Kind::Drive | Kind::Fire => [-6.0, 0.0, LIFT],
            Kind::Damage => [-1.0, 0.0, LIFT],
        })
    }

    /// How the thing tried stands as it is made: a vehicle down the stage, and
    /// what is shot at side on.
    pub fn made(&self, kind: Kind) -> Pose {
        Pose::upright(self.start(kind), self.yaw() + if kind == Kind::Damage { 90.0 } else { 0.0 })
    }

    /// How a vehicle is put at `part`, or `None` where the level's own
    /// ground has no such thing.
    pub fn pose(&self, part: Part) -> Option<Pose> {
        let level = |p: Vec3| Pose { pos: self.point(p), forward: self.turned([1.0, 0.0, 0.0]), up: [0.0, 0.0, 1.0] };
        let middle = |w: &Wedge| (w.y[0] + w.y[1]) * 0.5;
        Some(match part {
            Part::Start => level([-6.0, 0.0, LIFT]),
            Part::Drop if !self.built => level([-6.0, 0.0, LIFTED]),
            _ if !self.built => return None,
            Part::Ramp => level([RAMP.x[0] - 8.0, middle(&RAMP), LIFT]),
            Part::Drop => level([EDGE - 3.0, middle(&SLOPE), SLOPE.high + LIFT]),
            Part::Slope => {
                let run = SLOPE.x[1] - SLOPE.x[0];
                let long = run.hypot(SLOPE.high);
                let (c, s) = (run / long, SLOPE.high / long);
                let on = [(SLOPE.x[0] + SLOPE.x[1]) * 0.5, middle(&SLOPE), SLOPE.high * 0.5];
                Pose {
                    pos: self.point([on[0] - s * LIFT, on[1], on[2] + c * LIFT]),
                    forward: self.turned([c, 0.0, s]),
                    up: self.turned([-s, 0.0, c]),
                }
            }
        })
    }

    /// The live instances the stage is made of. With `boards`, something to
    /// shoot at too.
    pub fn instances(&self, boards: bool) -> Vec<Value> {
        let flat = |x: [f32; 2], z: [f32; 2]| vec![[x[0], z[0]], [x[1], z[0]], [x[1], z[1]], [x[0], z[1]]];
        let rise = |w: &Wedge| vec![[w.x[0], 0.0], [w.x[1], 0.0], [w.x[1], w.high]];
        let mut out = vec![
            self.solid("floor", &flat([FLOOR[0][0], FLOOR[1][0]], [-THICK, 0.0]), [FLOOR[0][1], FLOOR[1][1]], GROUND),
            self.solid("ramp", &rise(&RAMP), RAMP.y, RAISED),
            self.solid("slope", &rise(&SLOPE), SLOPE.y, RAISED),
            self.solid("deck", &flat([SLOPE.x[1], EDGE], [0.0, SLOPE.high]), SLOPE.y, RAISED),
        ];
        if boards {
            for (n, far) in BOARDS.into_iter().enumerate() {
                let x = -8.0 + f32::from(far);
                let y = if n % 2 == 0 { -1.5 } else { 1.5 };
                out.push(self.solid(&board(n), &flat([x, x + 0.1], [0.0, 1.2]), [y - 0.5, y + 0.5], BOARD));
            }
        }
        out
    }

    /// `profile`, a convex outline in x and z, drawn out from one y to
    /// another.
    fn solid(&self, name: &str, profile: &[[f32; 2]], y: [f32; 2], material: &str) -> Value {
        let at = |p: [f32; 2], y: f32| self.point([p[0], y, p[1]]);
        let mut rings: Vec<Vec<Vec3>> = y.iter().map(|y| profile.iter().map(|p| at(*p, *y)).collect()).collect();
        for (n, a) in profile.iter().enumerate() {
            let b = profile[(n + 1) % profile.len()];
            rings.push(vec![at(*a, y[0]), at(b, y[0]), at(b, y[1]), at(*a, y[1])]);
        }
        let middle = mean(&rings[..2].concat());
        let mut faces = Vec::new();
        let mut planes = Vec::new();
        for mut ring in rings {
            let mut n = normal(&ring);
            let d = dot(n, ring[0]);
            if dot(n, middle) > d {
                ring.reverse();
                n = n.map(|v| -v);
            }
            planes.push(json!([n[0], n[1], n[2], dot(n, ring[0])]));
            faces.push(json!({"ring": ring, "material": material}));
        }
        json!({"id": id(name), "light": "quick", "hulls": [{"faces": faces, "planes": planes}]})
    }
}

fn id(name: &str) -> String {
    format!("try-it:{name}")
}

fn board(n: usize) -> String {
    format!("board-{n}")
}

/// Every instance a stage can have, for `world.instance.remove`.
pub fn ids(boards: bool) -> Vec<String> {
    let boards = if boards { BOARDS.len() } else { 0 };
    ["floor", "ramp", "slope", "deck"].into_iter().map(id).chain((0..boards).map(|n| id(&board(n)))).collect()
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn mean(points: &[Vec3]) -> Vec3 {
    let n = points.len().max(1) as f32;
    std::array::from_fn(|i| points.iter().map(|p| p[i]).sum::<f32>() / n)
}

/// The way a flat ring faces, by its first three corners.
fn normal(ring: &[Vec3]) -> Vec3 {
    let side = |a: Vec3, b: Vec3| -> Vec3 { std::array::from_fn(|i| b[i] - a[i]) };
    let (u, v) = (side(ring[0], ring[1]), side(ring[1], ring[2]));
    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    let long = dot(n, n).sqrt().max(f32::MIN_POSITIVE);
    n.map(|v| v / long)
}

/// Whether nothing of the level is between `a` and `b`.
fn open(a: Vec3, b: Vec3, cast: &impl Fn(&Ray) -> Option<Vec3>) -> bool {
    let d: Vec3 = std::array::from_fn(|i| b[i] - a[i]);
    let long = dot(d, d).sqrt();
    let ray = Ray { origin: a, dir: d.map(|v| v / long) };
    cast(&ray).is_none_or(|hit| {
        let d: Vec3 = std::array::from_fn(|i| hit[i] - a[i]);
        dot(d, d).sqrt() >= long
    })
}

/// Whether the stage fits at `spot`: no wall through it, and the level under
/// every corner, so it is inside.
fn fits(spot: &Spot, cast: &impl Fn(&Ray) -> Option<Vec3>) -> bool {
    let [[x0, y0], [x1, y1]] = FLOOR;
    let across = |n: usize| y0 + (y1 - y0) * n as f32 / 4.0;
    let along = |n: usize| x0 + (x1 - x0) * n as f32 / 4.0;
    let clear = |a: Vec3, b: Vec3| open(spot.point(a), spot.point(b), cast);
    for n in 0..5 {
        for z in [-THICK, 1.0, HEAD] {
            if !clear([x0, across(n), z], [x1, across(n), z]) || !clear([along(n), y0, z], [along(n), y1, z]) {
                return false;
            }
        }
    }
    [[x0, y0], [x0, y1], [x1, y0], [x1, y1], [(x0 + x1) * 0.5, 0.0]].into_iter().all(|[x, y]| {
        clear([x, y, -THICK], [x, y, HEAD]) && cast(&Ray { origin: spot.point([x, y, -THICK]), dir: [0.0, 0.0, -1.0] }).is_some()
    })
}

/// The first place over one of `near` with room for the stage.
pub fn find(near: &[Vec3], cast: &impl Fn(&Ray) -> Option<Vec3>) -> Option<Spot> {
    for p in near {
        let Some(ground) = cast(&Ray { origin: [p[0], p[1], p[2] + 1.0], dir: [0.0, 0.0, -1.0] }) else { continue };
        for up in HEIGHTS {
            let at = [ground[0], ground[1], ground[2] + f32::from(up)];
            if !open([at[0], at[1], ground[2] + 0.1], [at[0], at[1], at[2] + HEAD], cast) {
                break;
            }
            for quarter in 0..4 {
                let spot = Spot { at, quarter, built: true };
                if fits(&spot, cast) {
                    return Some(spot);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPOT: Spot = Spot { at: [100.0, 50.0, 20.0], quarter: 1, built: true };

    /// Open ground at z 0 with one wall across x at `wall`.
    fn field(wall: f32) -> impl Fn(&Ray) -> Option<Vec3> {
        move |ray: &Ray| {
            let along = |t: f32| -> Vec3 { std::array::from_fn(|i| ray.origin[i] + ray.dir[i] * t) };
            let meets = |axis: usize, at: f32| Some((at - ray.origin[axis]) / ray.dir[axis]).filter(|t| t.is_finite() && *t > 0.0);
            [meets(2, 0.0), meets(0, wall)].into_iter().flatten().min_by(f32::total_cmp).map(along)
        }
    }

    fn points(v: &Value) -> Vec<Vec3> {
        v.as_array().unwrap().iter().map(|p| std::array::from_fn(|i| p[i].as_f64().unwrap() as f32)).collect()
    }

    /// Every plane faces out of its solid and holds its own ring, wound the
    /// way the game reads it.
    #[test]
    fn a_solid_is_closed_and_faces_out() {
        let made = SPOT.instances(true);
        assert_eq!(made.len(), 4 + BOARDS.len());
        assert_eq!(made.iter().map(|i| i["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>(), ids(true));
        for one in &made {
            let hull = &one["hulls"][0];
            let (faces, planes) = (hull["faces"].as_array().unwrap(), hull["planes"].as_array().unwrap());
            assert_eq!(faces.len(), planes.len());
            let all: Vec<Vec3> = faces.iter().flat_map(|f| points(&f["ring"])).collect();
            for (face, plane) in faces.iter().zip(planes) {
                let p: Vec<f32> = plane.as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();
                let n = [p[0], p[1], p[2]];
                assert!((dot(n, n) - 1.0).abs() < 1e-4);
                let ring = points(&face["ring"]);
                assert!(dot(normal(&ring), n) > 0.99, "{}: wound the other way", one["id"]);
                assert!(ring.iter().all(|q| (dot(n, *q) - p[3]).abs() < 1e-2));
                assert!(all.iter().all(|q| dot(n, *q) <= p[3] + 1e-2), "{}: a corner outside", one["id"]);
            }
        }
    }

    #[test]
    fn the_boards_stand_at_the_distances_said() {
        let spot = Spot { quarter: 0, ..SPOT };
        let stand = spot.stand(Kind::Fire);
        for (made, far) in spot.instances(true)[4..].iter().zip(BOARDS) {
            let near = made["hulls"][0]["faces"].as_array().unwrap().iter().flat_map(|f| points(&f["ring"])).map(|p| p[0]).fold(f32::MAX, f32::min);
            assert!((near - stand[0] - f32::from(far)).abs() < 1e-3);
        }
    }

    /// A vehicle's forward and up are at right angles wherever it is put, as
    /// `world.object.set` asks.
    #[test]
    fn a_vehicle_is_put_square_at_every_part() {
        for part in Part::ALL {
            let pose = SPOT.pose(part).unwrap();
            assert!(dot(pose.forward, pose.up).abs() < 1e-5, "{part:?}");
            assert!((dot(pose.forward, pose.forward) - 1.0).abs() < 1e-5 && (dot(pose.up, pose.up) - 1.0).abs() < 1e-5);
            assert!(pose.pos[2] > SPOT.at[2]);
        }
        let ground = Spot { built: false, ..SPOT };
        assert_eq!((ground.pose(Part::Ramp), ground.pose(Part::Slope)), (None, None));
        assert!(ground.pose(Part::Drop).unwrap().pos[2] > ground.pose(Part::Start).unwrap().pos[2] + 1.0);
    }

    #[test]
    fn the_stage_goes_where_it_fits_or_nowhere() {
        let spot = find(&[[0.0, 0.0, 2.0]], &field(1000.0)).unwrap();
        assert_eq!((spot.at, spot.quarter), ([0.0, 0.0, f32::from(HEIGHTS[0])], 0));
        // A wall ahead: it is turned until it runs clear of it.
        let spot = find(&[[0.0, 0.0, 2.0]], &field(20.0)).unwrap();
        assert_eq!(spot.quarter, 1);
        // Walls close on both sides, and no ground at all.
        let close = |ray: &Ray| field(6.0)(ray).or_else(|| field(-6.0)(ray));
        assert_eq!(find(&[[0.0, 0.0, 2.0]], &close), None);
        assert_eq!(find(&[[0.0, 0.0, 2.0]], &|_: &Ray| None), None);
    }
}
