//! The editor camera predicted over the game's late frame
//! (docs/apps/studio/game-view.md, "Live camera and latency").
//!
//! The World shows the game's picture, drawn from the pose the game had
//! when it drew it ([`agent_proto::picture::PictureCamera`], in every
//! frame). The editor camera moves at once in Studio; the game's frame of
//! the new pose comes a round trip later, longer when the game is busy.
//! Until it does, the newest frame is redrawn as seen from the camera now:
//! each point of the pane is looked up along the new camera's ray, at an
//! assumed depth ([`DEPTH`]), in the frame that was drawn. A turn is exact
//! (the depth drops out); a move is right at that depth and close near it.
//! The game's next frame of the new pose replaces the guess
//! (reconciliation is the newest frame, always).
//!
//! A frame too far from the camera ([`MAX_MOVE`], [`MAX_TURN`]: a teleport,
//! a new map) is drawn as it is rather than guessed at.

use agent_proto::picture::PictureCamera;

/// The depth, in world units, the frame is taken to be at when the eye
/// has moved since it was drawn.
pub const DEPTH: f32 = 16.0;
/// An eye that moved further than this from the frame's is not guessed at.
pub const MAX_MOVE: f32 = 8.0;
/// A view turned further than this (radians) from the frame's is not
/// guessed at.
pub const MAX_TURN: f32 = 1.2;
/// Cells across and down the warped pane.
pub const GRID: usize = 12;
/// Below these the camera is the frame's: drawn as it is.
const SAME_MOVE: f32 = 1e-3;
const SAME_TURN: f32 = 1e-4;

type V3 = [f32; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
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
fn norm(a: V3) -> Option<V3> {
    let l = dot(a, a).sqrt();
    (l > 1e-6 && l.is_finite()).then(|| scale(a, 1.0 / l))
}

/// A pinhole camera: an eye, a basis and a vertical field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub eye: V3,
    forward: V3,
    right: V3,
    up: V3,
    /// `tan(fov_y / 2)`.
    half: f32,
}

impl View {
    /// A camera at `eye` looking along `forward`, `up` above, with a
    /// vertical field of `fov_y` radians. `None` when not a camera.
    pub fn new(eye: V3, forward: V3, up: V3, fov_y: f32) -> Option<View> {
        let forward = norm(forward)?;
        let right = norm(cross(forward, up))?;
        let up = cross(right, forward);
        let ok = eye.iter().all(|v| v.is_finite()) && fov_y > 0.0 && fov_y < std::f32::consts::PI;
        ok.then(|| View { eye, forward, right, up, half: (fov_y * 0.5).tan() })
    }

    /// The camera a frame was drawn from.
    pub fn of_picture(c: &PictureCamera) -> Option<View> {
        View::new(c.position, c.forward, c.up, c.fov)
    }

    /// The unit direction through `uv` (0..1, x right, y down) of a
    /// picture `aspect` wide over high.
    pub fn ray(&self, uv: [f32; 2], aspect: f32) -> V3 {
        let x = (uv[0] * 2.0 - 1.0) * self.half * aspect;
        let y = (1.0 - uv[1] * 2.0) * self.half;
        let d = add(add(self.forward, scale(self.right, x)), scale(self.up, y));
        norm(d).unwrap_or(self.forward)
    }

    /// Where the world point `p` falls in the picture, or `None` behind
    /// the eye.
    pub fn project(&self, p: V3, aspect: f32) -> Option<[f32; 2]> {
        let d = sub(p, self.eye);
        let z = dot(d, self.forward);
        if z <= 1e-4 {
            return None;
        }
        let x = dot(d, self.right) / (z * self.half * aspect);
        let y = dot(d, self.up) / (z * self.half);
        let uv = [(x + 1.0) * 0.5, (1.0 - y) * 0.5];
        uv.iter().all(|v| v.is_finite()).then_some(uv)
    }

    /// The angle between the two views' forward directions.
    fn turn(&self, other: &View) -> f32 {
        dot(self.forward, other.forward).clamp(-1.0, 1.0).acos()
    }
}

/// Whether `now` is far enough from `drawn` to warp and near enough to
/// guess at.
pub fn warps(drawn: &View, now: &View) -> bool {
    let moved = dot(sub(now.eye, drawn.eye), sub(now.eye, drawn.eye)).sqrt();
    let turn = drawn.turn(now);
    let rolled = 1.0 - dot(drawn.up, now.up);
    let zoomed = (drawn.half - now.half).abs();
    let same = moved < SAME_MOVE && turn < SAME_TURN && rolled < SAME_TURN && zoomed < SAME_TURN;
    !same && moved <= MAX_MOVE && turn <= MAX_TURN
}

/// The frame's texture coordinates to sample at each point of a
/// `(GRID + 1)²` grid over the pane, row by row from the top left, for a
/// pane that shows the frame's `crop` (`[u0, v0, u1, v1]`,
/// `pane_size::cover`) of a frame `aspect` wide over high, drawn from
/// `drawn` and looked at from `now`. A point the frame cannot show (behind
/// its camera) is `None`. `None` when no warp is wanted ([`warps`]).
pub fn warp(drawn: &View, now: &View, aspect: f32, crop: [f32; 4]) -> Option<Vec<Option<[f32; 2]>>> {
    if !warps(drawn, now) || !(aspect.is_finite() && aspect > 0.0) {
        return None;
    }
    let n = GRID as f32;
    let mut out = Vec::with_capacity((GRID + 1) * (GRID + 1));
    for j in 0..=GRID {
        for i in 0..=GRID {
            let s = [i as f32 / n, j as f32 / n];
            let uv = [crop[0] + s[0] * (crop[2] - crop[0]), crop[1] + s[1] * (crop[3] - crop[1])];
            let at = add(now.eye, scale(now.ray(uv, aspect), DEPTH));
            out.push(drawn.project(at, aspect));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASPECT: f32 = 16.0 / 9.0;
    const WHOLE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

    fn looking(yaw: f32) -> View {
        let f = [yaw.cos(), yaw.sin(), 0.0];
        View::new([0.0, 0.0, 1.0], f, [0.0, 0.0, 1.0], 1.0).unwrap()
    }

    fn near(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3
    }

    #[test]
    fn the_same_camera_draws_the_frame_as_it_is() {
        assert_eq!(warp(&looking(0.3), &looking(0.3), ASPECT, WHOLE), None);
    }

    #[test]
    fn a_turn_slides_the_frame_the_other_way_at_once() {
        let drawn = looking(0.0);
        // Turned left (yaw up about +z): the frame's centre is now right of
        // the pane's centre.
        let now = looking(0.1);
        let grid = warp(&drawn, &now, ASPECT, WHOLE).unwrap();
        let centre = grid[(GRID / 2) * (GRID + 1) + GRID / 2].unwrap();
        assert!(centre[0] < 0.5, "the pane's centre samples left of the frame's: {centre:?}");
        assert!((centre[1] - 0.5).abs() < 1e-3);
        // A turn is exact: the pane's centre ray is the frame's ray there.
        let ray = now.ray([0.5, 0.5], ASPECT);
        assert!(near(drawn.project(add(drawn.eye, ray), ASPECT).unwrap(), centre));
    }

    #[test]
    fn a_point_at_the_depth_lands_where_the_new_camera_sees_it() {
        let drawn = looking(0.0);
        let mut now = drawn;
        now.eye = [2.0, 1.0, 1.5];
        let grid = warp(&drawn, &now, ASPECT, WHOLE).unwrap();
        for (k, uv) in grid.iter().enumerate() {
            let s = [(k % (GRID + 1)) as f32 / GRID as f32, (k / (GRID + 1)) as f32 / GRID as f32];
            let at = add(now.eye, scale(now.ray(s, ASPECT), DEPTH));
            assert_eq!(*uv, drawn.project(at, ASPECT));
        }
    }

    #[test]
    fn a_crop_samples_only_its_part_of_the_frame() {
        let grid = warp(&looking(0.0), &looking(0.0001 + SAME_TURN * 2.0), ASPECT, [0.25, 0.0, 0.75, 1.0]).unwrap();
        let first = grid[0].unwrap();
        let last = grid[(GRID + 1) * (GRID + 1) - 1].unwrap();
        assert!(near(first, [0.25, 0.0]) || (first[0] - 0.25).abs() < 0.01, "{first:?}");
        assert!((last[0] - 0.75).abs() < 0.01 && (last[1] - 1.0).abs() < 0.01, "{last:?}");
    }

    #[test]
    fn a_teleport_or_a_half_turn_is_not_guessed_at() {
        let drawn = looking(0.0);
        let mut far = drawn;
        far.eye = [MAX_MOVE + 1.0, 0.0, 1.0];
        assert_eq!(warp(&drawn, &far, ASPECT, WHOLE), None);
        assert_eq!(warp(&drawn, &looking(MAX_TURN + 0.1), ASPECT, WHOLE), None);
    }

    #[test]
    fn behind_the_frame_is_left_out() {
        let drawn = looking(0.0);
        let now = looking(1.1);
        let grid = warp(&drawn, &now, ASPECT, WHOLE).unwrap();
        assert!(grid.iter().any(Option::is_some));
        let p = add(drawn.eye, scale(drawn.forward, -1.0));
        assert_eq!(drawn.project(p, ASPECT), None);
    }

    #[test]
    fn not_a_camera_is_none() {
        assert_eq!(View::new([0.0; 3], [0.0; 3], [0.0, 0.0, 1.0], 1.0), None);
        assert_eq!(View::new([0.0; 3], [1.0, 0.0, 0.0], [1.0, 0.0, 0.0], 1.0), None);
        assert_eq!(View::new([0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], 0.0), None);
    }
}
