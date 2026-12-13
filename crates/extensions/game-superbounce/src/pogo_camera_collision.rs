//! Clearance for the private view. The scan covers the structure and its
//! placed instances. Its sight rays are open at both ends, so extend each
//! segment before asking, even for short moves between display samples.

use engine::view_projection::guest::CAMERA_FOV;
use engine::view_records::{FAR, NEAR, record};
use frame_scene::{Camera, blend};
use guest_layout::GuestMemory;
use superbounce::Vec3;

use super::{Pose, SEARCH};

/// Clearance in world units, independent of boom length. Also covers
/// rounding at a polygon edge and the slight bow of a rotating corner.
const SKIN: f32 = 0.012;

pub(super) fn segment(from: Vec3, to: Vec3, clear: &dyn Fn(Vec3, Vec3) -> bool) -> bool {
    let d: Vec3 = std::array::from_fn(|i| to[i] - from[i]);
    let length = d[0].hypot(d[1]).hypot(d[2]);
    if !length.is_finite() {
        return false;
    }
    if length == 0.0 {
        return true;
    }
    let pad = (superbounce::view::SIGHT_END + SKIN) / length;
    clear(
        std::array::from_fn(|i| from[i] - d[i] * pad),
        std::array::from_fn(|i| to[i] + d[i] * pad),
    )
}

/// Keep a tested position. Dip, framing and motion can all change the
/// direction of a probe when retracting, so never scale a hit afterwards.
pub(super) fn limit(max: f32, fits: impl Fn(f32) -> bool) -> f32 {
    if fits(max) {
        return max;
    }
    let (mut lo, mut hi) = (0.0, max);
    for _ in 0..SEARCH {
        let mid = (lo + hi) * 0.5;
        if fits(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

/// The private record keeps the player's lens but draw_chase_view replaces
/// both clip ranges with the globals (or its default pair). Account for
/// display aspect as well as the guest's 4:3 viewport.
pub(super) fn camera(guest: &dyn GuestMemory, view: u32, eye: Pose) -> Camera {
    let (near, far) = match (guest.f32(NEAR), guest.f32(FAR)) {
        (Ok(n), Ok(f)) if n > 0.0 && f > n && f.is_finite() => (n, f),
        _ => (0.06, 1024.0),
    };
    let viewport = [0, 2, 4, 6].map(|offset| {
        view.checked_add(record::CAMERA + record::VIEWPORT + offset)
            .and_then(|at| guest.u16(at).ok())
            .unwrap_or(0) as i16
    });
    let [top, left, bottom, right] = viewport;
    let viewport = if right > left && bottom > top {
        viewport
    } else {
        [0, 0, 480, 640]
    };
    let fov = [record::CAMERA, record::SCRATCH]
        .into_iter()
        .filter_map(|at| guest.f32(view.checked_add(at + CAMERA_FOV)?).ok())
        .filter(|&v| v > 0.0 && v < std::f32::consts::PI)
        .reduce(f32::max)
        .unwrap_or_else(|| crate::spectator_view::vertical_fov(70.0));
    let (forward, up) = eye.axes();
    let mut lens = Camera {
        position: eye.position,
        forward,
        up,
        fov,
        projection_xy: None,
        viewport,
        near,
        far,
    };
    let (w, h) = crate::render_aspect::layout_output();
    if w > 0 && h > 0 {
        let aspect = w as f32 / h as f32;
        let x = (fov * 0.5).tan() * aspect.max(lens.aspect());
        lens.projection_xy = Some([x.recip(), aspect / x, 0.0, 0.0]);
    }
    lens
}

pub(super) fn placed(lens: Camera, pose: Pose) -> Camera {
    let (forward, up) = pose.axes();
    Camera {
        position: pose.position,
        forward,
        up,
        ..lens
    }
}

fn corners(camera: &Camera) -> [Vec3; 4] {
    let basis = camera.view();
    let projection = camera.projection();
    let width = camera.near / projection[0][0] + SKIN;
    let height = camera.near / projection[1][1] + SKIN;
    [
        (-width, height),
        (width, height),
        (width, -height),
        (-width, -height),
    ]
    .map(|(x, y)| {
        std::array::from_fn(|i| {
            camera.position[i] + camera.forward[i] * camera.near + basis[i][0] * x + basis[i][1] * y
        })
    })
}

pub(super) struct Clearance<'a> {
    pub lens: Camera,
    pub clear: &'a dyn Fn(Vec3, Vec3) -> bool,
}

impl Clearance<'_> {
    /// The whole near rectangle must be on the rider's side. Probe both
    /// from the pivot and across the lens so a grazing wall or a low lip
    /// cannot hide behind an otherwise clear centre ray.
    pub fn fits(&self, pose: Pose) -> bool {
        let eye = self.lens.position;
        if !segment(eye, pose.position, self.clear) {
            return false;
        }
        let points = corners(&placed(self.lens, pose));
        segment(points[0], points[2], self.clear)
            && segment(points[1], points[3], self.clear)
            && (0..4).all(|i| {
                segment(eye, points[i], self.clear)
                    && segment(pose.position, points[i], self.clear)
                    && segment(points[i], points[(i + 1) % 4], self.clear)
            })
    }

    /// Display frames interpolate the position along a chord, even when
    /// the two radial boom tests both pass on opposite sides of a pillar.
    /// Sweep the corners too, subdividing wide turns on the renderer's
    /// actual rotation. A cut has no intervening display frames.
    pub fn travel(&self, last: Camera, pose: Pose) -> bool {
        let next = placed(self.lens, pose);
        if last == next || blend::camera_jumped(&last, &next) {
            return true;
        }
        if !segment(last.position, next.position, self.clear) {
            return false;
        }
        let turn = |a: Vec3, b: Vec3| (0..3).map(|i| a[i] * b[i]).sum::<f32>();
        let steps = if turn(last.forward, next.forward).min(turn(last.up, next.up)) < 0.9 {
            4
        } else {
            1
        };
        let mut prev = corners(&last);
        for i in 1..=steps {
            let cam = if i == steps {
                next
            } else {
                let Some(mid) = blend::blend_camera(&last, &next, i as f32 / steps as f32) else {
                    return false;
                };
                mid
            };
            let points = corners(&cam);
            if !(0..4).all(|k| segment(prev[k], points[k], self.clear)) {
                return false;
            }
            prev = points;
        }
        true
    }
}
