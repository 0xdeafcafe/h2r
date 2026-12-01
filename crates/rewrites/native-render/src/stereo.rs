//! The stereo draw (docs/extensions/game/vr-head-look.md, "The stereo
//! draw"): the player's view drawn twice, once per eye, into the two
//! halves of the presented frame.
//!
//! [`eyes`] derives the pair from the view's camera as the frame drew it
//! (the head-look turn already on): the same rotation, the positions
//! offset ±[`IPD`] / 2 along the camera's right, each eye's viewport the
//! eye's half of the guest canvas, the projection left to the viewport's
//! own aspect (the game's lens terms are the whole frame's). [`set`]
//! turns the mode on for the renderer's draw
//! (`frame_graph::Renderer::draw` walks the frame once per eye), and the
//! glue publishes it from `H2_HEAD_STEREO`.

use std::sync::atomic::{AtomicBool, Ordering};

use frame_scene::RenderCamera;

/// The eye separation, metres: the two pupils' distance the parallax
/// recreates.
pub const IPD: f32 = 0.064;

static ON: AtomicBool = AtomicBool::new(false);

/// Turns the stereo draw on or off (`H2_HEAD_STEREO`, published by the
/// head-look glue).
pub fn set(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// Whether the stereo draw is on.
pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// The left and right eye of `camera`: the same rotation and lens angle,
/// the positions offset along the camera's right by half the [`IPD`]
/// either way, each viewport the eye's half of the camera's own (the two
/// halves of the guest canvas in a full-frame view). The game's own
/// projection terms are dropped: they are the whole frame's, and each
/// eye's projection follows its viewport's aspect. A camera whose axes
/// do not read keeps itself for both eyes.
pub fn eyes(camera: &RenderCamera) -> [RenderCamera; 2] {
    let [top, left, bottom, right] = camera.viewport;
    if !(right > left) {
        return [*camera, *camera];
    }
    let middle = left + (right - left) / 2;
    let offset = |eye: f32| {
        let r = camera_right(camera);
        [
            camera.position[0] + r[0] * eye * IPD * 0.5,
            camera.position[1] + r[1] * eye * IPD * 0.5,
            camera.position[2] + r[2] * eye * IPD * 0.5,
        ]
    };
    [
        RenderCamera {
            position: offset(-1.0),
            viewport: [top, left, bottom, middle],
            projection_xy: None,
            ..*camera
        },
        RenderCamera {
            position: offset(1.0),
            viewport: [top, middle, bottom, right],
            projection_xy: None,
            ..*camera
        },
    ]
}

/// The camera's right: forward crossed with up, normalised (the view
/// row's own right, `RenderCamera::view`).
fn camera_right(camera: &RenderCamera) -> [f32; 3] {
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let f = normalise(camera.forward).unwrap_or([1.0, 0.0, 0.0]);
    let u = normalise(camera.up).unwrap_or([0.0, 0.0, 1.0]);
    normalise(cross(f, u)).unwrap_or([0.0, -1.0, 0.0])
}

fn normalise(v: [f32; 3]) -> Option<[f32; 3]> {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (l.is_finite() && l > 1e-6).then(|| [v[0] / l, v[1] / l, v[2] / l])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera() -> RenderCamera {
        RenderCamera {
            position: [1.0, 2.0, 3.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 70f32.to_radians(),
            projection_xy: Some([0.8, 1.2, -0.1, 0.2]),
            viewport: [0, 0, 480, 640],
            near: 0.1,
            far: 1000.0,
        }
    }

    #[test]
    fn the_eyes_split_the_frame_and_separate_along_the_right() {
        let [left, right] = eyes(&camera());
        // Looking along +x with z up, the camera's right is -y.
        assert!(
            (left.position[1] - (2.0 + IPD * 0.5)).abs() < 1e-6,
            "{left:?}"
        );
        assert!(
            (right.position[1] - (2.0 - IPD * 0.5)).abs() < 1e-6,
            "{right:?}"
        );
        assert_eq!(left.position[0], 1.0);
        // The halves of the frame, the same rotation and lens angle, the
        // whole frame's projection terms dropped for the viewport's own.
        assert_eq!(left.viewport, [0, 0, 480, 320]);
        assert_eq!(right.viewport, [0, 320, 480, 640]);
        for eye in [left, right] {
            assert_eq!(eye.forward, camera().forward);
            assert_eq!(eye.up, camera().up);
            assert_eq!(eye.fov, camera().fov);
            assert_eq!(eye.projection_xy, None);
        }
    }

    #[test]
    fn an_unreadable_camera_keeps_itself_for_both_eyes() {
        let broken = RenderCamera {
            viewport: [0, 0, 0, 0],
            ..camera()
        };
        assert_eq!(eyes(&broken), [broken, broken]);
        set(true);
        assert!(on());
        set(false);
        assert!(!on());
    }
}
