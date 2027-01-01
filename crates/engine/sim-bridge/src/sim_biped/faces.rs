//! The faces near a stepped biped, gathered once and asked many times.
//!
//! A step sweeps each sphere of its pill round by round, and each round asks
//! for the nearest surface. The sphere contact query (`0x16a8e0`) tests every
//! face near the sphere against every other face, edge and corner for each
//! answer, which fine ground makes the most of a tick. Here the volume query
//! (`0x16a440`) lists the faces round a sphere once, and the nearest point on
//! them answers every sphere that stays inside ([`Gathered`]).

type Vec3 = [f32; 3];

/// The volume query's block: three counts, then the corners, the edges and
/// the faces ([`FACES_AT`]), at most [`MOST`] of each.
pub(super) const BLOCK: u32 = FACES_AT + MOST as u32 * FACE as u32;
/// The count of each kind, one word each from here.
pub(super) const COUNTS: usize = 3;
pub(super) const FACES_AT: u32 = 0x4c08;
/// A face record: its plane (`+0x10`, `+0x1c`), the axis and side it is laid
/// out on (`+0x24`, `+0x26`) and its corners, two coordinates each.
pub(super) const FACE: usize = 0x6c;
/// A query that lists this many of a kind may have left some out.
pub(super) const MOST: usize = 256;
const CORNERS: usize = 8;

/// A centre this far behind a face's plane is in the body the face is of,
/// and the face does not stop it.
const BEHIND: f32 = 1e-3;
/// An edge this near a face's plane is ground of that face.
const LEVEL: f32 = 1e-3;
/// The least approach taken as a move into a surface: `step_host`'s.
const INTO: f32 = 1e-4;

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] - b[i])
}

fn along(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    std::array::from_fn(|i| a[i] + t * b[i])
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn length(a: Vec3) -> f32 {
    dot(a, a).sqrt()
}

/// A flat convex face of the level or of an object.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Face {
    normal: Vec3,
    distance: f32,
    corners: [Vec3; CORNERS],
    count: usize,
}

impl Face {
    /// A record of the volume query. `axes` answers the two coordinates an
    /// axis and a side lay a corner's numbers on. `None` for one that can't
    /// be read as a face.
    pub(super) fn of(record: &[u8], axes: impl Fn(u16, u8) -> Option<[usize; 2]>) -> Option<Face> {
        let word = |at: usize| record.get(at..at + 4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes);
        let real = |at: usize| word(at).map(f32::from_bits).filter(|f| f.is_finite());
        let normal = [real(0x10)?, real(0x14)?, real(0x18)?];
        let distance = real(0x1c)?;
        let axis = u16::from_le_bytes(record.get(0x24..0x26)?.try_into().ok()?);
        let [i, j] = axes(axis, *record.get(0x26)?)?;
        if i > 2 || j > 2 || i == j {
            return None;
        }
        let k = 3 - i - j;
        let count = word(0x28)? as usize;
        if !(3..=CORNERS).contains(&count) || normal[k].abs() < 1e-6 {
            return None;
        }
        let mut corners = [[0.0; 3]; CORNERS];
        for (n, corner) in corners.iter_mut().enumerate().take(count) {
            let (a, b) = (real(0x2c + 8 * n)?, real(0x30 + 8 * n)?);
            corner[i] = a;
            corner[j] = b;
            corner[k] = (distance - normal[i] * a - normal[j] * b) / normal[k];
        }
        Some(Face { normal, distance, corners, count })
    }

    /// The point of the face nearest `center`, and whether it is inside the
    /// face rather than on its edge.
    fn nearest(&self, center: Vec3) -> (Vec3, bool) {
        let foot = along(center, self.normal, self.distance - dot(self.normal, center));
        let corners = &self.corners[..self.count];
        let mut best: Option<(f32, Vec3)> = None;
        let (mut left, mut right) = (false, false);
        for (n, &a) in corners.iter().enumerate() {
            let side = sub(corners[(n + 1) % self.count], a);
            let (long, from) = (dot(side, side), sub(foot, a));
            if long <= 0.0 {
                continue;
            }
            // The corners run one way round or the other.
            match dot(cross(side, from), self.normal) {
                s if s > 0.0 => left = true,
                s if s < 0.0 => right = true,
                _ => {}
            }
            let p = along(a, side, (dot(from, side) / long).clamp(0.0, 1.0));
            let away = length(sub(foot, p));
            if best.is_none_or(|(d, _)| away < d) {
                best = Some((away, p));
            }
        }
        match best {
            Some((_, p)) if left && right => (p, false),
            _ => (foot, true),
        }
    }
}

/// The nearest point of `faces` a sphere at `center` can meet within `reach`.
/// Of the faces it moves into along `direction` the nearest, or the nearest
/// of all when it moves into none.
///
/// An edge that lies level with a face under the sphere is part of that
/// face's ground: a flat floor is many faces, and the seams between them stop
/// nobody.
pub(super) fn nearest(faces: &[Face], center: Vec3, reach: f32, direction: Vec3) -> Option<Vec3> {
    let mut under: Vec<&Face> = Vec::new();
    let mut edges: Vec<(Vec3, f32)> = Vec::new();
    let mut best: Option<(bool, f32, Vec3)> = None;
    let mut take = |p: Vec3, d: f32| {
        let into = d > 0.0 && dot(direction, sub(center, p)) < -INTO * d;
        if best.is_none_or(|(was, least, _)| (into && !was) || (into == was && d < least)) {
            best = Some((into, d, p));
        }
    };
    for f in faces {
        let height = dot(f.normal, center) - f.distance;
        if !(-BEHIND..=reach).contains(&height) {
            continue;
        }
        let (p, inside) = f.nearest(center);
        let d = length(sub(center, p));
        if inside {
            under.push(f);
            if d <= reach {
                take(p, d);
            }
        } else if d <= reach {
            edges.push((p, d));
        }
    }
    for (p, d) in edges {
        if !under.iter().any(|f| (dot(f.normal, p) - f.distance).abs() <= LEVEL) {
            take(p, d);
        }
    }
    best.map(|(_, _, p)| p)
}

/// The faces a volume query listed round a ball.
#[derive(Clone, Debug)]
pub(super) struct Gathered {
    pub flags: u32,
    pub center: Vec3,
    pub radius: f32,
    /// `None` when the query may have left some out.
    pub faces: Option<Vec<Face>>,
}

impl Gathered {
    /// Whether it holds every face a sphere of `reach` at `center` can touch.
    pub(super) fn covers(&self, flags: u32, center: Vec3, reach: f32) -> bool {
        self.flags == flags && length(sub(center, self.center)) + reach <= self.radius
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: f32 = 0.12;

    fn face(corners: &[Vec3]) -> Face {
        let n = cross(sub(corners[1], corners[0]), sub(corners[2], corners[0]));
        let normal = n.map(|x| x / length(n));
        let mut all = [[0.0; 3]; CORNERS];
        all[..corners.len()].copy_from_slice(corners);
        Face { normal, distance: dot(normal, corners[0]), corners: all, count: corners.len() }
    }

    /// A floor in two triangles, and a wall standing on its far side.
    fn room() -> [Face; 3] {
        [
            face(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]]),
            face(&[[0.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]]),
            face(&[[1.0, 0.0, 0.0], [1.0, 0.0, 1.0], [1.0, 1.0, 1.0], [1.0, 1.0, 0.0]]),
        ]
    }

    fn close(a: Option<Vec3>, b: Vec3) {
        assert!(a.is_some_and(|a| length(sub(a, b)) < 1e-5), "{a:?}, not {b:?}");
    }

    #[test]
    fn a_seam_in_a_floor_is_not_met() {
        // Just before the seam, moving over it.
        let at = [0.5, 0.49, R + 1e-3];
        close(nearest(&room(), at, 0.3, [0.0, 1.0, 0.0]), [0.5, 0.49, 0.0]);
    }

    #[test]
    fn the_wall_it_moves_into_comes_before_the_floor_it_stands_on() {
        let at = [0.8, 0.5, R];
        close(nearest(&room(), at, 0.3, [1.0, 0.0, 0.0]), [1.0, 0.5, R]);
        close(nearest(&room(), at, 0.3, [-1.0, 0.0, 0.0]), [0.8, 0.5, 0.0]);
        close(nearest(&room(), at, 0.3, [0.0; 3]), [0.8, 0.5, 0.0]);
    }

    #[test]
    fn a_ledge_holds_a_sphere_past_its_edge() {
        let at = [-0.05, 0.5, 0.1];
        close(nearest(&room()[..2], at, 0.3, [0.0, 0.0, -1.0]), [0.0, 0.5, 0.0]);
    }

    #[test]
    fn a_face_seen_from_behind_or_out_of_reach_is_none() {
        assert_eq!(nearest(&room(), [0.5, 0.4, -0.2], 0.3, [0.0; 3]), None);
        assert_eq!(nearest(&room(), [0.5, 0.4, 0.5], 0.3, [0.0; 3]), None);
    }

    #[test]
    fn a_record_is_read_back_as_the_face_it_was() {
        let wall = room()[2];
        let mut record = [0u8; FACE];
        let mut put = |at: usize, v: f32| record[at..at + 4].copy_from_slice(&v.to_le_bytes());
        for i in 0..3 {
            put(0x10 + 4 * i, wall.normal[i]);
        }
        put(0x1c, wall.distance);
        for (n, c) in wall.corners[..wall.count].iter().enumerate() {
            put(0x2c + 8 * n, c[1]);
            put(0x30 + 8 * n, c[2]);
        }
        record[0x28] = wall.count as u8;
        assert_eq!(Face::of(&record, |_, _| Some([1, 2])), Some(wall));
        assert_eq!(Face::of(&record, |_, _| Some([0, 1])), None, "edge on to those two");
        assert_eq!(Face::of(&record[..0x40], |_, _| Some([1, 2])), None);
    }

    #[test]
    fn a_ball_covers_what_stays_inside_it() {
        let ball = Gathered { flags: 1, center: [0.0; 3], radius: 0.5, faces: None };
        assert!(ball.covers(1, [0.2, 0.0, 0.0], 0.3));
        assert!(!ball.covers(1, [0.3, 0.0, 0.0], 0.3) && !ball.covers(5, [0.0; 3], 0.1));
    }
}
