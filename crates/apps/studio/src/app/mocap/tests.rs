//! The page's work without a window, a camera or a game: what the camera says
//! is given by hand.

use serde_json::json;

use super::*;
use crate::app::shell_tests::Temp;

fn app(name: &str) -> (Temp, App) {
    let temp = Temp::new(name);
    let mut app = App::default();
    app.data_root = Some(temp.0.clone());
    app.mocap_act(&Act::Open { name: None }).unwrap();
    (temp, app)
}

/// A person who stands there, all of them seen.
fn frame(time: f64) -> Frame {
    Frame { time, seen: [1.0; mocap::JOINTS], ..Frame::default() }
}

fn take(frames: usize) -> Take {
    let frames = (0..frames).map(|n| frame(n as f64 / 30.0)).collect();
    Take { format: mocap::TAKE_FORMAT, name: "Take".to_owned(), source: mocap::Source::File("wave.mov".to_owned()), height: 1.8, frames, shape: Some([720, 1280]) }
}

fn set(value: Value) -> Act {
    Act::Clean { set: value.as_object().unwrap().clone() }
}

/// Read a video of `frames` that has nothing before it.
fn video(app: &mut App, frames: usize) {
    app.mocap.from = Some(From::Video("wave.mov".into()));
    app.mocap.recorder.begin(Rules { limit: Some(VIDEO), ..Rules::FILE }, 0.0);
    app.mocap.recorder.tick(0.0);
    for n in 0..frames {
        let picture = Picture { width: 4, height: 2, rgba: vec![200; 32] };
        app.mocap_event(Event::Frame { frame: frame(5.0 + n as f64 / 30.0), picture });
    }
}

#[test]
fn a_video_that_ends_is_a_take_from_its_first_frame() {
    let (_temp, mut app) = app("mocap-video");
    video(&mut app, 31);
    app.mocap_event(Event::Ended);
    let taken = app.mocap.taken().expect("a take is in front");
    assert_eq!(taken.id, 1);
    assert_eq!(taken.take.frames.len(), 31);
    assert_eq!(taken.take.frames[0].time, 0.0);
    assert!((taken.length() - 1.0).abs() < 1e-4);
    assert_eq!(taken.pictures.len(), 31, "each frame has its picture while ick is open");
    assert!(!app.mocap.busy());
}

#[test]
fn what_is_thrown_away_is_not_kept() {
    let (temp, mut app) = app("mocap-discard");
    video(&mut app, 10);
    app.mocap_act(&Act::Discard {}).unwrap();
    assert!(app.mocap.taken().is_none());
    assert!(!temp.0.join("studio/mocap/motion_1").exists(), "nothing is written before there is a take");
    assert_eq!(app.mocap_act(&Act::Stop {}), Err("Nothing is being recorded".to_owned()));
}

#[test]
fn an_unknown_setting_is_refused_and_changes_nothing() {
    let (_temp, mut app) = app("mocap-clean");
    assert!(app.mocap_act(&set(json!({"looping": true}))).is_err(), "there is no take yet");
    app.mocap.add(take(30), Vec::new());
    assert!(app.mocap_act(&set(json!({"looping": true, "smoothness": 1}))).unwrap_err().contains("smoothness"));
    assert!(!app.mocap.clean().unwrap().looping);
    app.mocap_act(&set(json!({"looping": true, "smooth_arms": 0.5}))).unwrap();
    assert!(app.mocap.clean().unwrap().looping);
    app.mocap_history(true);
    assert_eq!(app.mocap.clean(), Some(&Clean::default()), "both settings were one step");
}

#[test]
fn a_take_off_the_list_comes_back() {
    let (_temp, mut app) = app("mocap-remove");
    app.mocap.add(take(30), Vec::new());
    app.mocap.add(take(30), Vec::new());
    app.mocap_act(&Act::Best { take: 2 }).unwrap();
    app.mocap_act(&Act::Remove { take: 2 }).unwrap();
    assert_eq!((app.mocap.take, app.mocap.edits.now().best), (Some(1), None));
    app.mocap_history(true);
    assert_eq!(app.mocap.takes().count(), 2);
    assert_eq!(app.mocap.edits.now().best, Some(2));
    assert!(app.mocap_act(&Act::Take { take: 9 }).is_err());
}

#[test]
fn a_capture_is_there_again_without_its_pictures() {
    let (_temp, mut app) = app("mocap-kept");
    video(&mut app, 30);
    app.mocap_event(Event::Ended);
    app.mocap_act(&Act::Rename { name: "wave_them_on".to_owned() }).unwrap();
    app.mocap_act(&set(json!({"trim_start": 0.25}))).unwrap();
    app.mocap_act(&Act::Open { name: None }).unwrap();
    assert!(app.mocap.taken().is_none());
    app.mocap_act(&Act::Open { name: Some("wave_them_on".to_owned()) }).unwrap();
    let taken = app.mocap.taken().unwrap();
    assert_eq!((taken.take.frames.len(), taken.pictures.len()), (30, 0));
    assert_eq!(app.mocap.clean().unwrap().trim_start, Some(0.25));
}

#[test]
fn no_part_is_reached_without_what_it_needs() {
    let (_temp, mut app) = app("mocap-steps");
    assert!(app.mocap_act(&Act::Step { step: Step::CleanUp }).is_err());
    app.mocap.add(take(30), Vec::new());
    app.mocap.take = None;
    app.mocap_act(&Act::Step { step: Step::CleanUp }).unwrap();
    assert_eq!(app.mocap.take, Some(1), "the last take is in front");
    assert_eq!(app.mocap_put_off(), Some("Choose who you become first"));
}

#[test]
fn what_is_out_of_view_is_said() {
    let mut there = frame(0.0);
    assert_eq!(unseen(&there), None);
    there.seen[Joint::LeftAnkle as usize] = 0.1;
    assert_eq!(unseen(&there), Some("Step back. Your feet are out of view."));
    let mut some = take(10);
    assert_eq!(take_words(&some), "Seen all through");
    some.frames[0] = there;
    assert_eq!(take_words(&some), "Legs and feet not seen for 10%");
}

fn joins(value: Value) -> Act {
    Act::Join { set: value.as_object().unwrap().clone() }
}

#[test]
fn how_it_joins_is_one_step_and_is_kept() {
    let (_temp, mut app) = app("mocap-joins");
    app.mocap_take_in(take(30), Vec::new()).unwrap();
    app.mocap_act(&Act::Rename { name: "wave".to_owned() }).unwrap();
    app.mocap_act(&joins(json!({"blend_in": 4, "times": 3, "legs": "stance"}))).unwrap();
    assert_eq!((app.mocap.joined().blend_in, app.mocap.joined().times), (4, 3));
    for wrong in [json!({"blend_in": 61}), json!({"times": 0}), json!({"moves": "ears"}), json!({"hat": true})] {
        assert!(app.mocap_act(&joins(wrong)).is_err());
    }
    app.mocap_history(true);
    assert_eq!(app.mocap.joined(), &Joined::default(), "all of them were one step");
    app.mocap_history(false);
    app.mocap_act(&Act::Open { name: None }).unwrap();
    app.mocap_act(&Act::Open { name: Some("wave".to_owned()) }).unwrap();
    assert_eq!(app.mocap.joined().times, 3);
}

#[test]
fn a_joint_is_put_somewhere_once_near_a_time() {
    let (_temp, mut app) = app("mocap-fix");
    app.mocap.add(take(60), Vec::new());
    let fix = |at, x| Act::Fix { part: Joint::LeftWrist, at: Some(at), to: [x, 0.0, 0.0] };
    app.mocap_act(&fix(1.0, 0.1)).unwrap();
    app.mocap_act(&fix(1.1, 0.2)).unwrap();
    assert_eq!(app.mocap.clean().unwrap().fixes.len(), 1, "the later one stands");
    app.mocap_act(&fix(1.6, 0.2)).unwrap();
    assert_eq!(app.mocap.clean().unwrap().fixes.len(), 2);
    assert!(app.mocap_act(&fix(9.0, 0.2)).is_err(), "past the end");
    assert!(app.mocap_act(&Act::Fix { part: Joint::Root, at: None, to: [0.0; 3] }).is_err());
    app.mocap_act(&Act::Unfix { part: Joint::LeftWrist, at: Some(1.6) }).unwrap();
    assert!(app.mocap_act(&Act::Unfix { part: Joint::LeftWrist, at: Some(1.6) }).is_err());
    app.mocap_history(true);
    assert_eq!(app.mocap.clean().unwrap().fixes.len(), 2);
}

#[test]
fn the_pictures_are_in_a_file_only_while_they_were_asked_for() {
    let (temp, mut app) = app("mocap-pictures");
    video(&mut app, 30);
    app.mocap_event(Event::Ended);
    app.mocap_act(&Act::Rename { name: "wave".to_owned() }).unwrap();
    let file = temp.0.join("studio/mocap/wave/1.pictures");
    assert!(!file.exists());
    app.mocap_act(&Act::Pictures { keep: true }).unwrap();
    assert!(file.is_file());
    app.mocap_act(&Act::Open { name: None }).unwrap();
    app.mocap_act(&Act::Open { name: Some("wave".to_owned()) }).unwrap();
    assert_eq!(app.mocap.taken().unwrap().pictures.len(), 30);
    app.mocap_act(&Act::Pictures { keep: false }).unwrap();
    assert!(!file.exists());
}

#[test]
fn nothing_is_put_in_the_game_without_a_character() {
    let (_temp, mut app) = app("mocap-try");
    app.mocap.add(take(30), Vec::new());
    for act in [Act::Put {}, Act::Try {}, Act::PutBack {}, Act::Yours { yours: false }, Act::Over { clip: Some(0) }] {
        assert!(app.mocap_act(&act).is_err(), "{act:?}");
    }
    assert!(!app.mocap_plays_level());
}
