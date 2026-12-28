//! An invented take for the Motion capture page: a drawn figure that waves
//! and shifts its weight. Nobody was filmed and no camera is opened.

use serde_json::{Value, json};
use studio_proto::code;

use mocap::{Frame, Joint, Source, TAKE_FORMAT, Take};

use crate::App;
use crate::api::{MethodDef, Reply, def, err};
use crate::app::mocap::{Act, Step};

pub(super) const METHOD: MethodDef = def(
    "tour.mocap",
    "Put an invented take on the Motion capture page as a stand-in for its drawings, and show the part of the page given. Requires isolated serve. The figure's right hand waves, its left hand is out of view for a while, and it has no pictures of a person: the page says so.",
    r#"{"step?":"set_up|record|clean_up|put_in (default clean_up)"}"#,
    r#"{"take":"integer","frames":"integer"}"#,
    r#"{}"#,
);

const FRAMES: usize = 126;
/// Metres from the hips: right, up and towards the camera.
const STANDS: [(Joint, [f32; 3]); mocap::JOINTS] = [
    (Joint::Root, [0.0, 0.0, 0.0]),
    (Joint::Spine, [0.0, 0.25, 0.0]),
    (Joint::CenterShoulder, [0.0, 0.5, 0.0]),
    (Joint::CenterHead, [0.0, 0.66, 0.02]),
    (Joint::TopHead, [0.0, 0.8, 0.02]),
    (Joint::LeftShoulder, [0.19, 0.48, 0.0]),
    (Joint::LeftElbow, [0.27, 0.22, 0.0]),
    (Joint::LeftWrist, [0.3, -0.02, 0.04]),
    (Joint::RightShoulder, [-0.19, 0.48, 0.0]),
    (Joint::RightElbow, [-0.42, 0.42, 0.05]),
    (Joint::RightWrist, [-0.5, 0.66, 0.1]),
    (Joint::LeftHip, [0.1, -0.04, 0.0]),
    (Joint::LeftKnee, [0.12, -0.48, 0.03]),
    (Joint::LeftAnkle, [0.13, -0.92, 0.0]),
    (Joint::RightHip, [-0.1, -0.04, 0.0]),
    (Joint::RightKnee, [-0.12, -0.48, 0.03]),
    (Joint::RightAnkle, [-0.13, -0.92, 0.0]),
];
/// From the camera to the hips, and how much of the picture is a metre there.
const AWAY: f32 = 3.0;
const METRE: [f32; 2] = [0.22, 0.4];

fn frame(n: usize) -> Frame {
    let time = n as f64 / 30.0;
    let wave = (time as f32 * 8.0).sin();
    let mut frame = Frame { time, root: [0.03 * (time as f32 * 1.5).sin(), 0.0, -AWAY], ..Frame::default() };
    for (joint, mut at) in STANDS {
        if joint == Joint::RightWrist {
            at[0] += 0.14 * wave;
        }
        let k = joint as usize;
        frame.joints[k] = at;
        frame.seen[k] = 1.0;
        frame.flat[k] = [0.5 + (at[0] + frame.root[0]) * METRE[0], 0.5 - at[1] * METRE[1]];
    }
    // A hand goes behind the back.
    if (60..78).contains(&n) {
        frame.seen[Joint::LeftWrist as usize] = 0.0;
    }
    frame
}

pub(super) fn open(app: &mut App, params: &Value) -> Reply {
    let step = match params.as_object() {
        Some(p) if p.keys().all(|k| k == "step") => p.get("step").cloned(),
        _ => return Err(err(code::INVALID_PARAMS, "tour.mocap takes step alone")),
    };
    let step = step.map(serde_json::from_value).transpose().map_err(|e: serde_json::Error| err(code::INVALID_PARAMS, e.to_string()))?.unwrap_or(Step::CleanUp);
    let refused = |why: String| err(code::REFUSED, why);
    app.mocap_new();
    if app.mocap.name.is_empty() {
        app.mocap_act(&Act::Open { name: None }).map_err(refused)?;
    }
    let take = Take { format: TAKE_FORMAT, name: "Take 1".to_owned(), source: Source::File("invented".to_owned()), height: 1.8, frames: (0..FRAMES).map(frame).collect(), shape: None };
    let id = app.mocap_take_in(take, Vec::new()).map_err(refused)?;
    app.mocap.head = 1.9;
    app.mocap_act(&Act::Step { step }).map_err(refused)?;
    Ok(json!({"take": id, "frames": FRAMES}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::shell_tests::Temp;

    #[test]
    fn the_figure_is_whole_and_in_the_picture() {
        for n in 0..FRAMES {
            let frame = frame(n);
            assert!(frame.flat.iter().flatten().all(|v| (0.0..=1.0).contains(v)), "frame {n}");
        }
        assert!(Joint::ALL.iter().all(|j| STANDS[*j as usize].0 == *j), "in the order of the joints");
    }

    #[test]
    fn the_take_is_there_when_its_recording_is_opened_again() {
        let temp = Temp::new("tour-mocap");
        let mut app = crate::app::shell_tests::app(&temp.0);
        app.set_data_root(temp.0.join("data"));
        open(&mut app, &json!({})).unwrap();
        let name = app.mocap.name.clone();
        let mut again = crate::app::shell_tests::app(&temp.0);
        again.set_data_root(temp.0.join("data"));
        again.mocap_act(&Act::Open { name: Some(name) }).unwrap();
        assert_eq!(again.mocap.taken().map(|t| t.take.frames.len()), Some(FRAMES));
    }
}
