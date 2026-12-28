//! A person as BlazePose has them, as a [`Frame`]: 33 points on the skin,
//! where a frame has the 17 joints inside. The browser finds people this way
//! (docs/apps/studio-web/web-editor.md, "A person in front of the camera").

use crate::{Frame, JOINTS, Joint};

/// How many points a person has.
pub const POINTS: usize = 33;
/// The numbers of a point: metres from the hips to the right of the picture,
/// down and away from the camera, how well it is seen, and where it is in the
/// picture, in shares of it.
pub const NUMBERS: usize = 6;

/// How far away a camera sees a thing as wide as its picture's longer side is
/// long, in lengths of that side. A desk camera sees about 64 degrees.
const LENS: f32 = 0.8;
/// From the ears to the crown, in lengths of the shoulders to the ears.
const CROWN: f32 = 0.6;

const EARS: [usize; 2] = [7, 8];
const SHOULDERS: [usize; 2] = [11, 12];
const HIPS: [usize; 2] = [23, 24];
/// The joints that are where a point is.
const OWN: [(Joint, usize); 12] = [
    (Joint::LeftShoulder, 11),
    (Joint::RightShoulder, 12),
    (Joint::LeftElbow, 13),
    (Joint::RightElbow, 14),
    (Joint::LeftWrist, 15),
    (Joint::RightWrist, 16),
    (Joint::LeftHip, 23),
    (Joint::RightHip, 24),
    (Joint::LeftKnee, 25),
    (Joint::RightKnee, 26),
    (Joint::LeftAnkle, 27),
    (Joint::RightAnkle, 28),
];

#[derive(Clone, Copy)]
struct Point {
    at: [f32; 3],
    flat: [f32; 2],
    seen: f32,
}

impl Point {
    /// The same share of the way from `self` to `to`, in the room and in the
    /// picture. It is seen as well as the worse of the two.
    fn toward(self, to: Self, share: f32) -> Self {
        Self {
            at: std::array::from_fn(|k| self.at[k] + (to.at[k] - self.at[k]) * share),
            flat: std::array::from_fn(|k| self.flat[k] + (to.flat[k] - self.flat[k]) * share),
            seen: self.seen.min(to.seen),
        }
    }
}

/// How many pixels a metre is where the person stands, from how far apart the
/// points are in both. None for points that are all in one place.
fn pixels_a_metre(points: &[Point], size: [f32; 2]) -> Option<f32> {
    let middle = |of: &dyn Fn(&Point) -> f32| points.iter().map(of).sum::<f32>() / points.len() as f32;
    let spread = |of: &dyn Fn(&Point) -> f32| {
        let mid = middle(of);
        points.iter().map(|p| (of(p) - mid).powi(2)).sum::<f32>()
    };
    let room = spread(&|p| p.at[0]) + spread(&|p| p.at[1]);
    let flat = spread(&|p| p.flat[0] * size[0]) + spread(&|p| p.flat[1] * size[1]);
    (room > 1e-4 && flat > 1.0).then(|| (flat / room).sqrt())
}

/// The person of `numbers`, [`NUMBERS`] for each of [`POINTS`], in a picture
/// `size` pixels large at `time` seconds. None when the numbers are no person.
pub fn frame(time: f64, numbers: &[f32], size: [u32; 2]) -> Option<Frame> {
    if numbers.len() != POINTS * NUMBERS || numbers.iter().any(|n| !n.is_finite()) || size.contains(&0) {
        return None;
    }
    let size = size.map(|v| v as f32);
    // A frame counts up and towards the camera.
    let points: Vec<Point> = numbers.chunks_exact(NUMBERS).map(|n| Point { at: [n[0], -n[1], -n[2]], flat: [n[4], n[5]], seen: n[3].clamp(0.0, 1.0) }).collect();
    let between = |[a, b]: [usize; 2]| points[a].toward(points[b], 0.5);
    let (hips, neck, head) = (between(HIPS), between(SHOULDERS), between(EARS));

    let mut joints = [hips; JOINTS];
    joints[Joint::Spine as usize] = hips.toward(neck, 0.5);
    joints[Joint::CenterShoulder as usize] = neck;
    joints[Joint::CenterHead as usize] = head;
    joints[Joint::TopHead as usize] = neck.toward(head, 1.0 + CROWN);
    for (joint, point) in OWN {
        joints[joint as usize] = points[point];
    }

    let lens = LENS * size[0].max(size[1]);
    let away = lens / pixels_a_metre(&points, size)?;
    let aside = |k: usize| (hips.flat[k] - 0.5) * size[k] * away / lens;
    Some(Frame {
        time,
        joints: joints.map(|j| std::array::from_fn(|k| j.at[k] - hips.at[k])),
        root: [aside(0), -aside(1), -away],
        // What is out of the picture is a guess, however sure of it the model is.
        seen: joints.map(|j| if j.flat.iter().all(|v| (0.0..=1.0).contains(v)) { j.seen } else { 0.0 }),
        flat: joints.map(|j| j.flat.map(|v| v.clamp(0.0, 1.0))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Somebody 1.6 m tall to the ears, facing a camera 1,000 by 800 pixels
    /// large, `away` metres from it and `aside` to its right.
    fn person(away: f32, aside: f32) -> Vec<f32> {
        let mut at = [[0.0, 0.0, 0.0]; POINTS];
        for (n, p) in [
            (7, [0.08, 0.7, 0.0]),
            (8, [-0.08, 0.7, 0.0]),
            (11, [0.2, 0.5, 0.0]),
            (12, [-0.2, 0.5, 0.0]),
            (15, [0.4, 0.1, 0.3]),
            (23, [0.1, 0.0, 0.0]),
            (24, [-0.1, 0.0, 0.0]),
            (27, [0.1, -0.9, 0.0]),
            (28, [-0.1, -0.9, 0.0]),
        ] {
            at[n] = p;
        }
        at.iter()
            .flat_map(|&[x, y, z]| {
                let by = LENS * 1000.0 / away;
                [x, -y, -z, 0.9, 0.5 + (x + aside) * by / 1000.0, 0.5 - y * by / 800.0]
            })
            .collect()
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.02
    }

    #[test]
    fn the_axes_and_the_joints_between_are_a_frames() {
        let frame = frame(1.5, &person(3.0, 0.5), [1000, 800]).unwrap();
        let at = |j: Joint| frame.joints[j as usize];
        assert_eq!((frame.time, at(Joint::Root)), (1.5, [0.0; 3]));
        assert!(near(at(Joint::CenterShoulder)[1], 0.5) && near(at(Joint::Spine)[1], 0.25), "up is up");
        assert!(near(at(Joint::LeftWrist)[2], 0.3), "towards the camera");
        assert!(at(Joint::TopHead)[1] > at(Joint::CenterHead)[1]);
        assert!(near(frame.root[2], -3.0) && near(frame.root[0], 0.5), "{:?}", frame.root);
        assert!(near(frame.seen[Joint::LeftAnkle as usize], 0.9));
    }

    #[test]
    fn a_joint_out_of_the_picture_is_not_seen() {
        let frame = frame(0.0, &person(1.0, 0.0), [1000, 800]).unwrap();
        assert_eq!(frame.seen[Joint::LeftAnkle as usize], 0.0, "the feet are below it");
        assert!(frame.seen[Joint::LeftShoulder as usize] > 0.5);
        assert!(frame.flat.iter().flatten().all(|v| (0.0..=1.0).contains(v)));
    }

    #[test]
    fn numbers_that_are_no_person_are_none() {
        assert!(frame(0.0, &[0.0; 12], [10, 10]).is_none());
        assert!(frame(0.0, &[0.0; POINTS * NUMBERS], [10, 10]).is_none(), "all in one place");
        let mut broken = person(3.0, 0.0);
        broken[40] = f32::NAN;
        assert!(frame(0.0, &broken, [1000, 800]).is_none());
    }
}
