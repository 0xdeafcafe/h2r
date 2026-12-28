//! One drag and one clip's first frame are one step each
//! (`app::pose_hand`), on the invented stickman of `pose_tests`.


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

/// The shelf and the grips ask in every frame. None of them reads the
/// animations, and an agent's call has them in its answer.
#[test]
fn his_clips_are_read_off_the_windows_thread() {
    use crate::perf::watched::watch;
    let (_t, mut app) = posed("aside");
    app.loads.background = true;
    let ask = |app: &mut App| {
        let mut said = None;
        let frame = watch(|| said = Some(app.pose_clips()));
        assert_eq!(frame.reads, [""; 0]);
        said.unwrap()
    };
    assert!(ask(&mut app).is_err_and(|why| is_reading(&why)), "they were read in the frame that asked");
    let why = app.pose_clip_start("combat:idle").err();
    assert!(why.as_deref().is_some_and(is_reading), "a clip that is on its way is not said to be missing: {why:?}");
    assert!(app.inline(|app| app.pose_clip_start("combat:idle")).is_ok());

    app.pose.chain = None;
    for _ in 0..5_000 {
        match ask(&mut app) {
            Err(why) if is_reading(&why) => std::thread::sleep(std::time::Duration::from_millis(1)),
            clips => return assert!(clips.unwrap().iter().any(|c| c.name == "combat:idle")),
        }
    }
    panic!("they were never read");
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
