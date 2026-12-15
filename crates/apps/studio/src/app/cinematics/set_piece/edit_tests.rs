//! The timeline's source edits over invented scripts: cut styles, a call
//! moved, a take's cue put in.
use super::super::read;
use super::*;

/// The main menu's shape: a cut, then shots whose travel outlasts them.
const FLY: &str = "(script continuous fly\n  (begin\n    (camera_control true)\n    \
    (camera_set p1 0)\n    (sleep 90)\n    (camera_set p2 500)\n    (sleep 250)\n    \
    (camera_set p3 60)\n    (sleep 250)\n    (object_create chief)\n    (sleep 10)))\n";

fn fly(source: &str) -> SetPiece {
    read(source, "fly", &|_| false).unwrap()
}

#[test]
fn each_shot_has_a_cut_style() {
    let p = fly(FLY);
    let styles: Vec<_> = p.shots.iter().map(CutStyle::of).collect();
    assert_eq!(styles, [CutStyle::Cut, CutStyle::Travel, CutStyle::Ease]);
    assert_eq!(CutStyle::parse("EASE"), Some(CutStyle::Ease));
    assert_eq!(CutStyle::parse("other"), None, "other is read, not set");
    assert_eq!(CutStyle::Ease.travel(250, Some(500)), Some(125));
    assert_eq!(CutStyle::Ease.travel(250, Some(60)), Some(60));
    assert_eq!(CutStyle::Travel.travel(250, Some(60)), Some(250));
    assert_eq!(CutStyle::Travel.travel(250, Some(500)), Some(500));
}

#[test]
fn a_style_rewrites_the_shots_travel() {
    let p = fly(FLY);
    let cut = set_style(FLY, &p, 1, CutStyle::Cut).unwrap();
    assert!(cut.contains("(camera_set p2 0)"), "{cut}");
    let again = fly(&cut);
    assert_eq!(again.shots[1].travel, Some(0));
    assert_eq!(again.ticks, p.ticks, "the shot's length is its sleeps'");
    let eased = set_travel(FLY, &p, 0, 30).unwrap();
    assert!(eased.contains("(camera_set p1 30)"));
    assert!(set_travel(FLY, &p, 9, 30).is_err());
    // The same style is no edit.
    assert_eq!(set_style(FLY, &p, 1, CutStyle::Travel).unwrap(), FLY);
}

#[test]
fn a_call_goes_in_at_a_tick_splitting_the_sleep_that_covers_it() {
    let p = fly(FLY);
    let cue = recording_cue("chief", "chief_take_1").unwrap();
    // Tick 100 is 10 ticks into the 250-tick sleep after p2.
    let out = insert_at(FLY, &p, 100, &cue).unwrap();
    assert!(out.contains("(sleep 10)\n    (recording_play chief chief_take_1)\n    (sleep 240)"), "{out}");
    let again = fly(&out);
    assert_eq!(again.ticks, p.ticks);
    let rec = again.actors.iter().find(|a| a.name == "chief").unwrap();
    assert!(rec.cues.iter().any(|c| c.call == "recording_play" && c.tick == 100));
    // At a sleep's own start: before it, no split.
    let at = insert_at(FLY, &p, 90, &cue).unwrap();
    assert!(at.contains("(camera_set p2 500)\n    (recording_play chief chief_take_1)\n    (sleep 250)"), "{at}");
    // Past the end: a sleep reaches the tick.
    let past = insert_at(FLY, &p, p.ticks + 20, &cue).unwrap();
    let again = fly(&past);
    assert_eq!(again.ticks, p.ticks + 20);
    assert!(again.calls.iter().any(|c| c.call == "recording_play" && c.tick == p.ticks + 20));
    assert!(recording_cue("(unit x)", "take").is_err());
}

#[test]
fn a_moved_call_keeps_every_other_tick() {
    let p = fly(FLY);
    let create = p.calls.iter().find(|c| c.call == "object_create").unwrap();
    assert_eq!(create.tick, 590);
    let reread = |s: &str| read(s, "fly", &|_| false);
    let out = move_call(FLY, &p, create.span, 45, &reread).unwrap();
    let again = fly(&out);
    assert_eq!(again.ticks, p.ticks);
    let shots: Vec<_> = again.shots.iter().map(|s| (s.start, s.ticks)).collect();
    let before: Vec<_> = p.shots.iter().map(|s| (s.start, s.ticks)).collect();
    assert_eq!(shots, before);
    assert_eq!(again.calls.iter().find(|c| c.call == "object_create").unwrap().tick, 45);
    assert!(move_call(FLY, &p, (0, 1), 45, &reread).is_err());
}

#[test]
fn a_place_after_an_untimed_wait_is_refused() {
    let src = "(script static void w\n  (begin\n    (camera_set p1 0)\n    (sleep_until (done))\n    (sleep 30)))\n";
    let p = read(src, "w", &|_| false).unwrap();
    let e = insert_at(src, &p, 10, "(object_create a)").unwrap_err();
    assert!(e.contains("untimed wait"), "{e}");
}

/// A counted sleep on the camera has no number to split: a place inside
/// it is refused, one after it lands at its real tick.
#[test]
fn a_place_inside_a_sleep_on_the_camera_is_refused() {
    let p = super::super::tests::scene();
    let src = super::super::tests::SCENE;
    let e = insert_at(src, &p, 30, "(object_create a)").unwrap_err();
    assert!(e.contains("no number to split"), "{e}");
    // Inside the literal tail it splits the sleep as before.
    let out = insert_at(src, &p, 70, "(object_create a)").unwrap();
    assert!(out.contains("(sleep 10)\n    (object_create a)\n    (sleep 59)"), "{out}");
}
