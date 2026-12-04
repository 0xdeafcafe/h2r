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
//!
//! [`single_pass`] is what a stage draws both eyes in one multiview pass
//! with (docs/rewrites/native-render/stereo-single-pass.md).

use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(feature = "gpu")]
pub mod single_pass;

use frame_scene::RenderCamera;

/// The eye separation in world units: 64 mm of pupil distance, a world
/// unit being 3.048 m (10 ft). Taken as 0.064 world units it was three
/// times too wide, and the headset's eyes could not fuse the pair.
pub const IPD: f32 = 0.064 / 3.048;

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

/// Whether the stereo draw runs: the switch is on, or a headset pose is
/// held ([`crate::immersive`]), whose eyes are its own.
pub fn active() -> bool {
    on() || crate::immersive::present()
}

/// The left and right eye of `camera`: the same view through the same
/// lens (the viewport and the projection terms are the camera's own),
/// the positions offset along the camera's right by half the [`IPD`]
/// either way. Each eye draws the whole frame on a target of its own
/// (`Renderer`'s eye targets) and the present composes the two into the
/// window's halves; the separation is a present-time concern, not a
/// camera one. A camera whose axes do not read keeps itself for both
/// eyes.
pub fn eyes(camera: &RenderCamera) -> [RenderCamera; 2] {
    if normalise(camera.forward).is_none() || normalise(camera.up).is_none() {
        return [*camera, *camera];
    }
    let right = camera_right(camera);
    let offset = |eye: f32| {
        [
            camera.position[0] + right[0] * eye * IPD * 0.5,
            camera.position[1] + right[1] * eye * IPD * 0.5,
            camera.position[2] + right[2] * eye * IPD * 0.5,
        ]
    };
    [
        RenderCamera {
            position: offset(-1.0),
            ..*camera
        },
        RenderCamera {
            position: offset(1.0),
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
    normalise(cross(f, u)).unwrap_or([f32::NAN; 3])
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
    fn the_eyes_are_the_same_view_apart_along_the_right() {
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
        // Everything else is the camera's own: the lens, the viewport,
        // the rotation. The separation is a present-time concern.
        for eye in [left, right] {
            assert_eq!(eye.forward, camera().forward);
            assert_eq!(eye.up, camera().up);
            assert_eq!(eye.fov, camera().fov);
            assert_eq!(eye.viewport, camera().viewport);
            assert_eq!(eye.projection_xy, camera().projection_xy);
        }
        assert_eq!(left.position[0], 1.0);
        assert_eq!(left.position[2], 3.0);
    }

    #[test]
    fn an_unreadable_camera_keeps_itself_for_both_eyes() {
        let broken = RenderCamera {
            forward: [0.0; 3],
            up: [0.0; 3],
            ..camera()
        };
        assert_eq!(eyes(&broken), [broken, broken]);
        set(true);
        assert!(on());
        set(false);
        assert!(!on());
    }
}
