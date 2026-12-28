//! Him as a shape: how he is turned and where his eye is on the window. What
//! he looks like is `spark-portrait`'s.

use crate::Pose;

/// Half his height, in the units of his model.
pub const HALF: f32 = 0.11;
/// The person's eye is this many halves of him away.
pub const AWAY: f32 = 4.0;
/// His picture reaches this many halves of him from his middle.
pub const REACH: f32 = 1.75;
/// His eye from his middle, right, up and towards the person: the model's
/// `glow eye` marker, in halves.
pub const EYE: P3 = [0.0, 0.08, 0.84];
/// Right, up and towards the person.
pub type P3 = [f32; 3];

fn turned(pose: &Pose, [x, y, z]: P3) -> P3 {
    let (s, c) = pose.yaw.sin_cos();
    let [x, z] = [x * c + z * s, z * c - x * s];
    let (s, c) = pose.pitch.sin_cos();
    let [y, z] = [y * c - z * s, z * c + y * s];
    let (s, c) = pose.roll.sin_cos();
    [x * c + y * s, y * c - x * s, z]
}

/// On the window, as the camera of his picture sees it.
fn placed(pose: &Pose, half: f32, p: P3) -> [f32; 2] {
    let [x, y, z] = turned(pose, p);
    let near = AWAY / (AWAY - z);
    [pose.at[0] + x * near * half, pose.at[1] - y * near * half]
}

/// His forward, left and up in Halo's axes (forward, left, up) as somebody
/// sees him who stands along +x and looks back at him.
pub fn basis(pose: &Pose) -> [[f32; 3]; 3] {
    [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].map(|axis| {
        let [right, up, near] = turned(pose, axis);
        [near, right, up]
    })
}

/// The square his picture lies on at `pose`, `size` points tall himself:
/// left, top, right, bottom.
pub fn square(pose: &Pose, size: f32) -> [f32; 4] {
    let r = size * 0.5 * REACH;
    [pose.at[0] - r, pose.at[1] - r, pose.at[0] + r, pose.at[1] + r]
}

/// Where the light leaves his eye, in points.
pub fn eye(pose: &Pose, size: f32) -> [f32; 2] {
    placed(pose, size * 0.5, EYE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose() -> Pose {
        Pose { at: [100.0, 100.0], yaw: 0.0, pitch: 0.0, roll: 0.0, glow: 1.0, open: 1.0, red: 0.0, float: [0.0; 2] }
    }

    #[test]
    fn the_eye_goes_where_he_turns() {
        assert!((eye(&pose(), 60.0)[0] - 100.0).abs() < 1e-3);
        let turned = Pose { yaw: 0.8, ..pose() };
        assert!(eye(&turned, 60.0)[0] > 110.0);
        // His model turns the same way: forward leans to the same side.
        let [forward, left, up] = basis(&turned);
        assert!(forward[1] > 0.5 && forward[0] > 0.5);
        let dot = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
        assert!(dot(forward, left).abs() < 1e-5 && dot(left, up).abs() < 1e-5 && (dot(up, up) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn at_rest_his_axes_are_halos() {
        assert_eq!(basis(&pose()), [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
    }

    #[test]
    fn his_eye_stays_on_him() {
        for yaw in [0.0, 0.9, -2.0] {
            let pose = Pose { yaw, pitch: 0.4, ..pose() };
            let [x, y] = eye(&pose, 60.0);
            assert!((x - 100.0).hypot(y - 100.0) < 32.0, "{x} {y}");
        }
    }
}
