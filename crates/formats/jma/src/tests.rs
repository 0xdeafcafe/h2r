//! The reader over invented files, and the camera import, flip and check
//! over invented tracks and the retail values the evidence names.

use super::camera_track::{self, ImportOptions, Point, Severity, check, elevation, flip, import, pitch_orientation};
use super::*;

/// An invented 16392 JMA: a root and its child `camera`, `frames` frames
/// with the camera on a circle of 300 JMA units round the root, looking
/// at it, from straight down (above) to straight up (below). The stored
/// rotations are conjugated, as a version before 16394 has them.
pub fn invented(frames: usize) -> String {
    let mut s = format!("16392\n{frames}\n30\n1\nunnamedActor\n2\n0\nroot\n1\n-1\ncamera\n-1\n-1\n");
    for f in 0..frames {
        let pitch = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * f as f32 / (frames - 1) as f32;
        // Behind and above for a downward look: forward is (cos p, 0, sin p),
        // the camera 3 world units back along it.
        let (x, z) = (-300.0 * pitch.cos(), -300.0 * pitch.sin());
        let q = conj(camera_track::pitch_orientation(pitch));
        s.push_str("0\t0\t0\n0\t0\t0\t1\n1\n");
        s.push_str(&format!("{x}\t0\t{z}\n{}\t{}\t{}\t{}\n1\n", q[0], q[1], q[2], q[3]));
    }
    s
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn a_16392_file_reads_its_nodes_parents_and_frames() {
    let j = parse(&invented(9)).unwrap();
    assert_eq!(j.version, 16392);
    assert_eq!(j.frame_rate, 30);
    assert_eq!(j.actors, ["unnamedActor"]);
    assert_eq!(j.nodes.len(), 2);
    assert_eq!(j.nodes[0].parent, None);
    assert_eq!(j.nodes[1].parent, Some(0));
    assert_eq!(j.frames.len(), 9);
    assert!(j.conjugated());
}

#[test]
fn a_16394_file_names_parents_and_takes_its_checksum_first() {
    let text = "16394\n77\n1\n30\n1\nactor\n2\nroot\n-1\nframe camera\n0\n0 0 0\n0 0 0 1\n1\n100 0 50\n0 0 0 1\n1\n";
    let j = parse(text).unwrap();
    assert_eq!(j.node_checksum, 77);
    assert_eq!(j.nodes[1].name, "frame camera");
    assert_eq!(j.nodes[1].parent, Some(0));
    assert!(!j.conjugated());
    let (p, _) = j.model(0, 1, false);
    assert!(close(p[0], 1.0) && close(p[2], 0.5), "{p:?}");
}

#[test]
fn bad_files_say_the_line_and_why() {
    let e = parse("12\n").unwrap_err();
    assert_eq!(e.line, 1);
    assert!(e.why.contains("16390"), "{e}");
    let e = parse("16392\n1\n30\n1\na\n1\n0\nroot\n-1\n-1\n0 0 0\n0 0 0\n").unwrap_err();
    assert!(e.why.contains("the file ends"), "{e}");
    let e = parse("16394\n0\n1\n30\n1\na\n1\nroot\n4\n").unwrap_err();
    assert!(e.why.contains("parent"), "{e}");
}

#[test]
// The retail track's quaternions as stored, not the std constant.
#[allow(clippy::approx_constant)]
fn the_retail_pitch_form_matches_the_warthog_driver_track() {
    // V: camera\warthog_d_camera's second point, (0, -0.5, 0, -0.866) at -60.
    let q = pitch_orientation((-60.0f32).to_radians());
    assert!(close(q[1], -0.5) && close(q[3], -0.8660254), "{q:?}");
    assert!(close(elevation(q).to_degrees(), -60.0));
    assert!(close(elevation([0.0, 0.7071068, 0.0, -0.7071068]).to_degrees(), 90.0));
}

#[test]
fn import_takes_one_point_a_frame_with_the_pitch_rising() {
    let j = parse(&invented(13)).unwrap();
    let got = import(&j, &ImportOptions::default()).unwrap();
    assert_eq!(got.node, "camera");
    assert_eq!(got.points.len(), 13);
    assert!(!got.reversed);
    assert!(got.dropped.is_empty());
    assert!(close(got.points[0].pitch().to_degrees(), -90.0));
    assert!(close(got.points[12].pitch().to_degrees(), 90.0));
    // Straight down from 3 units above.
    assert!(close(got.points[0].position[2], 3.0), "{:?}", got.points[0]);
    assert!(check(&got.points).is_empty(), "{:?}", check(&got.points));
}

#[test]
fn import_turns_falling_frames_round_and_reports_it() {
    let j = parse(&invented(9)).unwrap();
    let frames: Vec<usize> = (0..9).rev().collect();
    let got = import(&j, &ImportOptions { frames: Some(frames), ..Default::default() }).unwrap();
    assert!(got.reversed);
    assert_eq!(got.frames[0], 0);
    assert!(got.points[0].pitch() < got.points[8].pitch());
}

#[test]
fn reading_the_rotations_the_other_way_is_caught_by_the_check() {
    let j = parse(&invented(9)).unwrap();
    let got = import(&j, &ImportOptions { conjugate: Some(false), ..Default::default() }).unwrap();
    // The pitch is mirrored, the import turns it round to rise, and the
    // camera looking down is now the low one.
    assert!(got.reversed);
    assert!(check(&got.points).iter().any(|f| f.code == "looks_down"));
}

#[test]
fn import_refuses_an_unnamed_camera_among_many_nodes() {
    let text = "16394\n0\n1\n30\n1\na\n2\nroot\n-1\nhead\n0\n0 0 0\n0 0 0 1\n1\n0 0 0\n0 0 0 1\n1\n";
    let j = parse(text).unwrap();
    let e = import(&j, &ImportOptions::default()).unwrap_err();
    assert!(e.contains("root, head"), "{e}");
    assert!(import(&j, &ImportOptions { node: Some("HEAD".into()), ..Default::default() }).is_ok());
}

/// Halo 2's `globals\default_unit_camera_track` as stored (V: the tag
/// repository's copy; positions rounded): its pitch falls from +90 to -90.
// The track as the retail tag stores it, digits and all.
#[allow(clippy::approx_constant)]
fn default_track() -> Vec<Point> {
    let rows: [([f32; 3], [f32; 4]); 3] = [
        ([0.239, -0.006, 3.886], [0.0, -0.7071068, 0.0, 0.7071068]),
        ([-3.683, 0.0, 0.575], [0.0, 0.0, 0.0, 1.0]),
        ([-0.038, -0.004, -1.979], [0.0, 0.7071068, 0.0, 0.7071068]),
    ];
    rows.iter().map(|&(position, orientation)| Point { position, orientation }).collect()
}

#[test]
fn the_default_track_falls_and_its_flip_rises_from_above_looking_down() {
    let stored = default_track();
    assert!(camera_track::falls(&stored));
    assert!(check(&stored).iter().any(|f| f.code == "order" && f.severity == Severity::Error));
    let flipped = flip(&stored);
    assert!(!camera_track::falls(&flipped));
    assert!(close(flipped[0].pitch().to_degrees(), -90.0));
    assert_eq!(flipped[0].position, stored[0].position);
    let found = check(&flipped);
    assert!(!camera_track::has_error(&found), "{found:?}");
    // Three points: unlike retail, but not an error.
    assert!(found.iter().all(|f| f.severity == Severity::Warning && f.code == "count"), "{found:?}");
}

#[test]
fn the_check_refuses_too_few_points_and_long_quaternions() {
    let one = [Point::at_pitch([0.0; 3], 0.0)];
    assert!(check(&one).iter().any(|f| f.code == "count" && f.severity == Severity::Error));
    let mut two = vec![Point::at_pitch([0.0, 0.0, 1.0], -1.0), Point::at_pitch([0.0; 3], 1.0)];
    two[1].orientation = [0.0, 0.0, 0.0, 2.0];
    assert!(check(&two).iter().any(|f| f.code == "unit" && f.point == Some(1)));
}

#[test]
fn the_camera_frames_are_read_in_order_and_turn_into_yaw_pitch_and_roll() {
    let j = parse(&invented(9)).unwrap();
    let read = camera_track::camera_frames(&j, &ImportOptions::default()).unwrap();
    assert_eq!((read.node.as_str(), read.frames.len(), read.poses.len()), ("camera", 9, 9));
    // In frame order, not turned round as a track's points are: the third
    // frame looks 45 degrees down.
    let third = camera_track::yaw_pitch_roll(read.poses[2].1);
    assert!(close(third[1], -std::f32::consts::FRAC_PI_4), "{third:?}");
    let ypr = camera_track::yaw_pitch_roll(pitch_orientation(0.4));
    assert!(close(ypr[0], 0.0) && close(ypr[1], 0.4) && close(ypr[2], 0.0), "{ypr:?}");
    let (h, r) = (0.3f32, 0.2f32);
    let yaw = [0.0, 0.0, h.sin(), h.cos()];
    assert!(close(camera_track::yaw_pitch_roll(yaw)[0], 0.6));
    let roll = [r.sin(), 0.0, 0.0, r.cos()];
    assert!(close(camera_track::yaw_pitch_roll(roll)[2], 0.4));
}
