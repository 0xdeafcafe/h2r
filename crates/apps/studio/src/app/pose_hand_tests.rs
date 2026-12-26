//! One drag, one typed turn and one clip's first frame are one step each
//! (`app::pose_hand`), on the invented stickman of `pose_tests`.

use tags::anim_sample::hamilton;

use super::*;
use crate::app::tag_tests;

const BIPED: &str = r"invented\stickman";

struct Temp(std::path::PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn posed(name: &str) -> (Temp, App) {
    let dir = std::env::temp_dir().join(format!("h2s-pose-hand-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let t = Temp(dir);
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, crate::api::anim::tests::anim_map(true), tag_tests::registry());
    let id = app.shown_tags().tags().iter().find(|t| t.group.0 == *b"bipd" && t.name == BIPED).expect("the biped").id;
    app.pose_open(id).unwrap();
    (t, app)
}

fn turn(axis: usize, degrees: f32) -> [f32; 4] {
    let (s, c) = (degrees.to_radians() * 0.5).sin_cos();
    let mut q = [0.0, 0.0, 0.0, c];
    q[axis] = s;
    q
}

fn same_turn(a: [f32; 4], b: [f32; 4]) -> bool {
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    (dot.abs() - 1.0).abs() < 1e-4
}

#[test]
fn a_whole_drag_is_one_step() {
    let (_t, mut app) = posed("drag");
    let drag = app.pose_drag().unwrap();
    for degrees in [10.0, 20.0, 35.0] {
        app.pose_put(1, Kind::Rotation, turn(2, degrees), drag).unwrap();
        // The stickman has no sides: the other side is nobody's.
        app.pose_across(&[1], drag).unwrap();
    }
    assert!(same_turn(app.pose_local(1).unwrap().0, turn(2, 35.0)));
    assert!(app.pose_undo(false).unwrap());
    assert_eq!(app.pose_keyed(1).unwrap(), [false, false], "one Undo takes the whole drag back");
}

#[test]
fn a_typed_turn_is_about_the_bone_or_about_the_scene() {
    let (_t, mut app) = posed("typed");
    app.pose_set(0, Some(turn(2, 90.0)), None).unwrap();
    let was = app.pose_world().unwrap()[1].0;
    app.pose_turn_by(1, 0, 40.0, Space::World, false).unwrap();
    let now = app.pose_world().unwrap()[1].0;
    assert!(same_turn(now, hamilton(turn(0, 40.0), was)), "about the scene's x: {now:?}");
    app.pose_undo(false).unwrap();
    app.pose_turn_by(1, 0, 40.0, Space::Local, true).unwrap();
    let now = app.pose_world().unwrap()[1].0;
    assert!(same_turn(now, hamilton(was, turn(0, 40.0))), "about its own x: {now:?}");
}

#[test]
fn a_bone_says_how_it_differs_from_rest() {
    let (_t, mut app) = posed("rest");
    let (turned, moved) = app.pose_off_rest(1).unwrap();
    assert!(same_turn(turned, [0.0, 0.0, 0.0, 1.0]) && moved == [0.0; 3], "it is at rest");
    let (to, at) = app.pose_on_rest(1, turn(1, 25.0), [0.0, 0.1, 0.0]).unwrap();
    let drag = app.pose_drag().unwrap();
    app.pose_put(1, Kind::Rotation, to, drag).unwrap();
    app.pose_put(1, Kind::Translation, at, drag).unwrap();
    let (turned, moved) = app.pose_off_rest(1).unwrap();
    assert!(same_turn(turned, turn(1, 25.0)) && (moved[1] - 0.1).abs() < 1e-5, "{turned:?} {moved:?}");
    app.pose_rest(&[1], &[Kind::Rotation]).unwrap();
    assert_eq!(app.pose_keyed(1).unwrap(), [false, true], "where it is stays");
}

#[test]
fn a_saved_pose_goes_and_the_rest_stay() {
    let (_t, mut app) = posed("forget");
    app.pose_set(1, Some(turn(2, 30.0)), None).unwrap();
    app.pose_preset_save("wave").unwrap();
    app.pose_preset_save("salute").unwrap();
    app.pose_preset_delete(" WAVE ").unwrap();
    let names: Vec<String> = app.pose_presets().unwrap().iter().map(|p| p.name.clone()).collect();
    assert_eq!(names, ["salute"]);
    assert_eq!([(); 2].map(|()| app.pose_preset_copy("Salute").unwrap()), ["salute 2", "salute 3"]);
    assert!(app.pose_preset_delete("wave").unwrap_err().contains("wave"));
}

#[test]
fn he_stands_as_a_clip_starts() {
    let (_t, mut app) = posed("clip");
    let clips = app.pose_clips().unwrap();
    assert!(clips.iter().any(|c| c.name == "combat:idle"), "{clips:?}");
    assert!(clips.iter().all(|c| c.name != crate::app::pose::DOC_NAME), "the pose is no clip of its own");
    app.pose_from_clip("combat:idle").unwrap();
    assert_eq!(app.pose_step_title(true).as_deref(), Some("Stand as combat:idle"));
    app.pose_undo(false).unwrap();
    assert!((0..2).all(|n| app.pose_keyed(n).unwrap() == [false; 2]), "one step");
    assert!(app.pose_from_clip("swim").unwrap_err().contains("swim"));
}
