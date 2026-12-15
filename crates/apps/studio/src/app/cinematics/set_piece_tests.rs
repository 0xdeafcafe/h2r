//! The set piece read from invented script sources, and its shots
//! retimed and added as source edits.
use hs::cinematic::level::Flag;

use super::*;

/// Three shots: `cam_a` for a second, `cam_b` travelled to over 60 ticks
/// and held three seconds, then back to `cam_a` after a branch (so the
/// last shot's start is a lower bound). The chief is created, teleported
/// to `flag_one` and plays `chief_walk`; an elite plays an animation; a
/// line is spoken, a title shown, and a squad line played in the branch.
const INTRO: &str = "(script static void intro\n  (begin\n    (cinematic_start)\n    \
    (camera_set cam_a 0)\n    (object_create chief)\n    (object_teleport chief flag_one)\n    \
    (recording_play chief chief_walk)\n    (sound_impulse_start sound\\dialog\\intro\\line_one chief 1)\n    \
    (sleep 30)\n    (camera_set cam_b 60)\n    (cinematic_set_title title_one)\n    \
    (custom_animation elite objects\\characters\\elite\\elite \"intro:point\" true)\n    \
    (sleep 90)\n    (if (some_test) (begin (sleep 10) (ai_play_line elite_squad intro_line)))\n    \
    (camera_set cam_a 0)\n    (sleep 15)\n    (cinematic_stop)))\n";

fn intro() -> SetPiece {
    read(INTRO, "intro", &|_| false).unwrap()
}

#[test]
fn the_shots_run_from_each_camera_call_to_the_next() {
    let p = intro();
    assert_eq!((p.ticks, p.open), (135, 1));
    let shots: Vec<_> = p
        .shots
        .iter()
        .map(|s| (s.start, s.ticks, s.points.clone(), s.travel, s.open))
        .collect();
    assert_eq!(
        shots,
        [
            (0, 30, vec!["cam_a".to_owned()], Some(0), false),
            (30, 90, vec!["cam_b".to_owned()], Some(60), false),
            // After the branch: its start is a lower bound.
            (120, 15, vec!["cam_a".to_owned()], Some(0), true),
        ]
    );
    // Each shot's length is set by its last sleep on the script's own
    // sequence; the branch's sleep is not one.
    let sleeps: Vec<_> = p.shots.iter().map(|s| s.sleep.as_ref().map(|s| s.ticks)).collect();
    assert_eq!(sleeps, [Some(30), Some(90), Some(15)]);
    assert!(p.sleeps.iter().any(|s| s.ticks == 10 && !s.top));
    assert_eq!(p.shot_at(45).map(|s| s.index), Some(1));
    assert_eq!(p.shot_at(200).map(|s| s.index), Some(2));
}

#[test]
fn the_actors_lines_and_calls_are_read_with_their_ticks() {
    let p = intro();
    let actors: Vec<_> = p
        .actors
        .iter()
        .map(|a| (a.name.as_str(), a.kind, a.cues.len(), a.named))
        .collect();
    assert_eq!(
        actors,
        [
            // Created and teleported, but shown by the recording it plays.
            ("chief", ActorKind::Recording, 3, true),
            ("elite", ActorKind::Animation, 1, true),
        ]
    );
    assert_eq!(p.actors[0].cues[2].source.as_deref(), Some("chief_walk"));
    assert_eq!(p.actors[0].cues[1].source.as_deref(), Some("flag_one"));
    assert_eq!(
        p.actors[1].cues[0].source.as_deref(),
        Some("objects\\characters\\elite\\elite intro:point")
    );
    assert_eq!(p.actors[1].cues[0].tick, 30);

    let lines: Vec<_> = p
        .lines
        .iter()
        .map(|l| (l.tick, l.call.as_str(), l.sound.as_deref(), l.text.as_deref()))
        .collect();
    assert_eq!(
        lines,
        [
            (0, "sound_impulse_start", Some("sound\\dialog\\intro\\line_one"), None),
            (30, "cinematic_set_title", None, Some("title_one")),
            // The branch's own sleep puts its line 10 ticks after the branch.
            (130, "ai_play_line", None, Some("intro_line")),
        ]
    );
    // The line is inside the branch, off the script's own sequence.
    assert_eq!(
        p.calls.iter().find(|c| c.call == "ai_play_line").map(|c| (c.tick, c.top)),
        Some((130, false))
    );
    let calls: Vec<_> = p.calls.iter().map(|c| (c.tick, c.track, c.call.as_str())).collect();
    assert!(calls.contains(&(0, "control", "cinematic_start")));
    assert!(calls.contains(&(0, "actor", "object_create")));
    assert!(calls.contains(&(30, "title", "cinematic_set_title")));
    assert!(calls.contains(&(135, "control", "cinematic_stop")));
    // The branch's test is not a call of the cutscene's.
    assert!(!calls.iter().any(|c| c.2 == "some_test"));
}

#[test]
fn an_actor_stands_at_its_teleport_flag_else_its_placement() {
    let mut p = intro();
    let flags = [Flag {
        name: "flag_one".into(),
        position: [7.0, 8.0, 9.0],
        facing: [0.0, 0.0],
    }];
    let chief = p.actors[0].stand_at(0, &flags).unwrap();
    assert_eq!((chief.position, chief.at), ([7.0, 8.0, 9.0], "flag"));
    assert!(p.actors[1].stand_at(60, &flags).is_none(), "no placement, no flag");
    p.actors[1].placed = Some([1.0, 2.0, 3.0]);
    assert_eq!(p.actors[1].stand_at(60, &flags).unwrap().at, "placement");

    p.time_recordings(&|name| (name == "chief_walk").then_some(200));
    assert_eq!(p.actors[0].cues[2].ticks, Some(200));
    assert_eq!(p.actors[0].span(), (0, 200));
}

#[test]
fn a_retime_rewrites_the_shots_last_sleep() {
    let p = intro();
    let longer = retime(INTRO, &p, 0, 45).unwrap();
    assert!(longer.contains("(sleep 45)") && !longer.contains("(sleep 30)"));
    let again = read(&longer, "intro", &|_| false).unwrap();
    assert_eq!((again.shots[0].ticks, again.shots[1].start), (45, 45));
    assert_eq!(again.ticks, 150);

    let shorter = retime(INTRO, &p, 1, 20).unwrap();
    let again = read(&shorter, "intro", &|_| false).unwrap();
    assert_eq!((again.shots[1].ticks, again.shots[2].start), (20, 50));

    assert!(retime(INTRO, &p, 9, 10).unwrap_err().contains("no shot 9"));
}

#[test]
fn a_retime_past_its_sleep_or_without_one_is_refused() {
    let two = "(script static void s (camera_set a 0) (sleep 10) (sleep 20) (camera_set b 0))";
    let p = read(two, "s", &|_| false).unwrap();
    assert_eq!(p.shots[0].ticks, 30);
    // The last sleep is 20 of the 30: 5 ticks would take it below 0.
    assert!(retime(two, &p, 0, 5).unwrap_err().contains("cannot be 5 ticks"));
    assert!(retime(two, &p, 0, 10).unwrap().contains("(sleep 0)"));

    let waits = "(script static void s (camera_set a 0) (sleep_until (ready)) (camera_set b 0))";
    let p = read(waits, "s", &|_| false).unwrap();
    assert!(p.shots[0].open && p.shots[0].sleep.is_none());
    assert!(retime(waits, &p, 0, 30).unwrap_err().contains("no literal (sleep N)"));
}

#[test]
fn an_added_shot_goes_before_the_next_and_after_the_last() {
    let p = intro();
    let more = add_shot(INTRO, &p, 0, "cam_c", 20, 0).unwrap();
    let again = read(&more, "intro", &|_| false).unwrap();
    let shots: Vec<_> = again
        .shots
        .iter()
        .map(|s| (s.points[0].as_str(), s.start, s.ticks))
        .collect();
    assert_eq!(
        shots,
        [("cam_a", 0, 30), ("cam_c", 30, 20), ("cam_b", 50, 90), ("cam_a", 140, 15)]
    );
    // It takes the indentation of the line it joins.
    assert!(more.contains("\n    (camera_set cam_c 0)\n    (sleep 20)\n    (camera_set cam_b 60)"));

    let last = add_shot(INTRO, &p, 2, "cam_b", 20, 10).unwrap();
    let again = read(&last, "intro", &|_| false).unwrap();
    assert_eq!(again.shots.len(), 4);
    assert_eq!(
        (again.shots[3].start, again.shots[3].ticks, again.shots[3].travel),
        (135, 20, Some(10))
    );
    assert_eq!(again.ticks, 155);

    assert!(add_shot(INTRO, &p, 0, "two words", 20, 0).is_err());
    assert!(add_shot(INTRO, &p, 7, "cam_a", 20, 0).is_err());
}

/// A branch that only sleeps still makes what follows a lower bound, and a
/// call inside the first uncertain branch is inferred too; an empty branch
/// leaves the clock certain.
#[test]
fn a_branch_makes_what_it_holds_and_what_follows_inferred() {
    let sleeps = "(script static void s\n  (begin\n    (camera_set cam_a 0)\n    (sleep 30)\n    \
        (if (some_test) (sleep 10))\n    (camera_set cam_b 0)\n    (sleep 20)))\n";
    let p = read(sleeps, "s", &|_| false).unwrap();
    assert_eq!(p.open, 1);
    assert_eq!(p.shots.iter().map(|s| s.open).collect::<Vec<_>>(), [false, true]);

    let holds = "(script static void s\n  (begin\n    (camera_set cam_a 0)\n    (sleep 30)\n    \
        (if (some_test) (begin (camera_set cam_b 0) (sleep 20)))\n    (camera_set cam_c 0)\n    (sleep 5)))\n";
    let p = read(holds, "s", &|_| false).unwrap();
    assert_eq!(p.shots.iter().map(|s| s.open).collect::<Vec<_>>(), [false, true, true]);

    let empty = "(script static void s\n  (begin\n    (camera_set cam_a 0)\n    (sleep 30)\n    \
        (if (some_test) (begin))\n    (camera_set cam_b 0)\n    (sleep 20)))\n";
    let p = read(empty, "s", &|_| false).unwrap();
    assert_eq!((p.open, p.shots.iter().any(|s| s.open)), (0, false));
}

/// A Halo 2 cutscene as `01b_spacestation`'s `c01_outro_scene_06` is
/// written: camera and actors on animations at one anchor, sleeps on
/// what is left of the camera's, then a tail after it.
pub(super) const SCENE: &str = r#"(script static void scene_06
  (begin
    (scene_06_setup)
    (camera_set_animation_relative "objects\\characters\\cinematic_camera\\scene\\scene" scene_06 none anchor_flag)
    (custom_animation_relative chief "objects\\characters\\masterchief\\scene\\scene" chief_06 false anchor)
    (scenery_animation_start_relative pickle "objects\\pickle\\scene\\scene" pickle_06 anchor)
    (sleep
      (-
        (camera_time) sound_offset))
    (sound_impulse_predict "sound\\scene_fol")
    (sleep
      (camera_time))
    (fade_out 0.0 0.0 0.0 0)
    (sleep 69)
    (scene_06_cleanup)))
"#;

fn scene_frames(graph: &str, animation: &str) -> Option<u32> {
    match (graph, animation) {
        (r"objects\characters\cinematic_camera\scene\scene", "scene_06") => Some(60),
        (r"objects\characters\masterchief\scene\scene", "chief_06") => Some(58),
        (r"objects\pickle\scene\scene", "pickle_06") => Some(60),
        _ => None,
    }
}

/// [`SCENE`] read with its animations' lengths and `sound_offset` 15.
pub(super) fn scene() -> SetPiece {
    let is_script = |n: &str| n.starts_with("scene_06_");
    let global = |n: &str| (n == "sound_offset").then_some(15.0);
    let lookup = Lookup { is_script: &is_script, frames: &scene_frames, global: &global };
    read_in(SCENE, "scene_06", &lookup).unwrap()
}

#[test]
fn a_camera_animation_is_one_timed_shot_and_its_actors_play_their_frames() {
    let p = scene();
    // The animation, then the 69-tick tail; nothing open.
    assert_eq!((p.ticks, p.open), (129, 0));
    let shots: Vec<_> = p.shots.iter().map(|s| (s.start, s.ticks, s.open, s.sleep.is_some())).collect();
    // The shot ends with its animation, and no literal sleep retimes it.
    assert_eq!(shots, [(0, 60, false, false)]);
    let cues: Vec<_> = p
        .actors
        .iter()
        .map(|a| (a.name.as_str(), a.cues[0].tick, a.cues[0].ticks, a.span()))
        .collect();
    assert_eq!(cues, [("chief", 0, Some(58), (0, 58)), ("pickle", 0, Some(60), (0, 60))]);
    // The sleeps on the camera are counted, on their own track; the calls
    // after them are at their real ticks.
    let calls: Vec<_> = p
        .calls
        .iter()
        .filter(|c| matches!(c.call.as_str(), "sleep" | "fade_out" | "scene_06_cleanup"))
        .map(|c| (c.call.as_str(), c.track, c.tick, c.ticks, c.after_open))
        .collect();
    assert_eq!(
        calls,
        [
            ("sleep", COUNTED, 0, Some(45), false),
            ("sleep", COUNTED, 45, Some(15), false),
            ("fade_out", "fade", 60, Some(0), false),
            ("scene_06_cleanup", "script", 129, None, false),
        ]
    );
    assert!(retime(SCENE, &p, 0, 90).is_err());

    // Without the map, the same source reads as before: untimed.
    let bare = read(SCENE, "scene_06", &|n| n.starts_with("scene_06_")).unwrap();
    assert_eq!((bare.ticks, bare.open), (69, 2));
    assert!(bare.shots[0].open);
    assert_eq!(bare.actors[0].cues[0].ticks, None);
}
