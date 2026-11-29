//! The stage's checks on invented pictures and levels, each passing and
//! failing, and `stage.run`'s game half over the invented game
//! (`play::testing::StageGame`).

use std::path::Path;

use content_kit::stage::fits::{self as fit, Room};
use serde_json::{Value, json};

use super::*;
use crate::play::testing::{StageGame, Temp};

const GREY: [u8; 4] = [128, 128, 128, 255];
const BLUE: [u8; 4] = [90, 140, 200, 255];
const BLACK_PX: [u8; 4] = [0, 0, 0, 255];
const MB: u32 = 1 << 20;

/// The empty stage: one grey.
fn empty() -> Picture {
    Picture::filled(32, 18, GREY)
}

/// The stage with a blue thing over its left half.
fn with_thing() -> Picture {
    let mut p = empty();
    p.paint(0, 0, 16, 18, BLUE);
    p
}

#[test]
fn pictures_read_back_as_written() {
    let t = Temp::new("checks-png");
    let path = t.0.join("a.png");
    with_thing().write(&path).unwrap();
    assert_eq!(Picture::read(&path).unwrap(), with_thing());
    assert!(Picture::read(&t.0.join("none.png")).is_err());
}

#[test]
fn lit_passes_a_lit_subject_and_fails_a_black_or_blown_one() {
    let e = empty();
    let v = lit(&with_thing(), Some(&e));
    assert!(v.ok, "{v:?}");
    assert_eq!(v.value["over"], "subject");

    let mut black = empty();
    black.paint(0, 0, 16, 18, BLACK_PX);
    let v = lit(&black, Some(&e));
    assert!(!v.ok, "{v:?}");
    assert_eq!(v.value["mean_luma"], json!(0.0));

    let mut white = empty();
    white.paint(0, 0, 16, 18, [255, 255, 255, 255]);
    assert!(!lit(&white, Some(&e)).ok);
    // No empty shot: the whole frame.
    let v = lit(&with_thing(), None);
    assert!(v.ok);
    assert_eq!(v.value["over"], "frame");
}

#[test]
fn first_person_fails_a_black_or_one_colour_view() {
    assert!(first_person(&with_thing()).ok);
    assert!(!first_person(&Picture::filled(32, 18, BLACK_PX)).ok);
    let v = first_person(&Picture::filled(32, 18, BLUE));
    assert!(!v.ok);
    assert_eq!(v.value["one_colour"], json!(1.0));
}

#[test]
fn not_clipped_fails_a_white_subject() {
    let e = empty();
    assert!(not_clipped(&with_thing(), Some(&e)).ok);
    let mut white = empty();
    white.paint(0, 0, 16, 18, [255, 255, 255, 255]);
    let v = not_clipped(&white, Some(&e));
    assert!(!v.ok);
    assert_eq!(v.value["white"], json!(1.0));
}

#[test]
fn visible_fails_a_shot_the_same_as_the_empty_stage() {
    let e = empty();
    assert!(visible(&with_thing(), &e).unwrap().ok);
    let v = visible(&e, &e).unwrap();
    assert!(!v.ok);
    assert_eq!(v.value["differs"], json!(0.0));
    assert!(visible(&Picture::filled(8, 8, GREY), &e).is_err(), "sizes differ");
}

#[test]
fn golden_fails_a_shot_that_moved_from_its_reference() {
    assert!(golden(&with_thing(), &with_thing()).unwrap().ok);
    assert!(!golden(&empty(), &with_thing()).unwrap().ok);
    // Within the channel bar is the same picture.
    let mut near = with_thing();
    near.paint(0, 0, 16, 18, [92, 142, 202, 255]);
    assert!(golden(&near, &with_thing()).unwrap().ok);
}

#[test]
fn agrees_fails_a_render_with_another_silhouette_or_colour() {
    // A thing from column `x0` rightwards; the top-left pixel is the
    // background.
    let right = |x0: u32, colour: [u8; 4]| {
        let mut p = empty();
        p.paint(x0, 0, 32, 18, colour);
        p
    };
    assert!(agrees(&right(16, BLUE), &right(16, BLUE)).unwrap().ok);
    assert!(agrees(&right(16, BLUE), &right(18, BLUE)).unwrap().ok, "loose on purpose");
    let v = agrees(&right(16, BLUE), &right(28, BLUE)).unwrap();
    assert!(!v.ok, "{v:?}");
    let v = agrees(&right(16, [220, 20, 20, 255]), &right(16, BLUE)).unwrap();
    assert!(!v.ok, "{v:?}");
    assert_eq!(v.value["overlap"], json!(1.0));
    assert!(agrees(&right(16, BLUE), &Picture::filled(8, 8, GREY)).is_err());
}

#[test]
fn spawned_and_scale_pass_and_fail() {
    assert!(spawned(true, Some(true)).ok);
    assert!(spawned(true, None).ok);
    assert!(!spawned(false, None).ok);
    assert!(!spawned(true, Some(false)).ok);
    assert!(scale([0.5, 0.2, 1.0], [0.52, 0.2, 0.95]).ok);
    let v = scale([0.5, 0.2, 1.0], [5.0, 2.0, 10.0]);
    assert!(!v.ok, "a model in the wrong units");
}

fn level(lufs: f64, clipped: u64) -> Level {
    Level {
        cue: "pogo/spring".into(),
        at: None,
        peak_db: lufs + 11.0,
        rms_db: lufs - 1.0,
        lufs,
        clipped,
    }
}

#[test]
fn loud_holds_a_band_about_the_reference() {
    let r = Reference::stand_in();
    assert!(loud(&level(-20.0, 0), &r).ok);
    let hot = loud(&level(-8.0, 0), &r);
    assert!(!hot.ok, "12 dB over");
    assert_eq!(hot.shot.as_deref(), Some("pogo/spring"));
    assert!(!loud(&level(-40.0, 0), &r).ok, "too quiet");
    assert!(!loud(&level(-20.0, 3), &r).ok, "clipped");
    let measured = Reference {
        lufs: -10.0,
        ..Reference::stand_in()
    };
    assert!(loud(&level(-8.0, 0), &measured).ok);
}

#[test]
fn the_reference_is_read_from_its_file() {
    let t = Temp::new("checks-ref");
    let path = t.0.join("loudness.json");
    assert!(Reference::read(&path).is_none());
    std::fs::write(&path, r#"{"lufs": -16.5}"#).unwrap();
    let r = Reference::read(&path).unwrap();
    assert_eq!(r.lufs, -16.5);
    assert_eq!(r.source, "measured");
    assert_eq!(r.above, Reference::stand_in().above);
}

#[test]
fn fits_fails_when_one_map_has_no_room() {
    let rooms = [Room::new("lockout", 5 * MB, 7 * MB), Room::new("full", 7 * MB, 7 * MB)];
    let v = fits(&fit::fits(1024, &rooms[..1]));
    assert!(v.ok, "{v:?}");
    let v = fits(&fit::fits(1024, &rooms));
    assert!(!v.ok);
    assert_eq!(v.value["tightest"]["map"], "full");
    assert!(!fits(&[]).ok, "no maps is no evidence");
}

#[test]
fn worst_keeps_the_first_failure_and_counts() {
    let e = empty();
    let rows = vec![
        lit(&with_thing(), Some(&e)).of("a"),
        lit(&Picture::filled(32, 18, BLACK_PX), Some(&e)).of("b"),
        lit(&with_thing(), Some(&e)).of("c"),
    ];
    let v = worst(rows).unwrap();
    assert!(!v.ok);
    assert_eq!((v.over, v.failed), (3, 1));
    assert_eq!(v.shot.as_deref(), Some("b"));
    assert!(worst(Vec::new()).is_none());
}

#[test]
fn references_are_keyed_by_stage_key_and_tier() {
    let data = Path::new("/data");
    assert_eq!(
        golden_dir(data, "pogo", "abc123", "fast"),
        Path::new("/data/stage/goldens/pogo/abc123/fast")
    );
    assert_ne!(golden_dir(data, "pogo", "abc123", "fast"), golden_dir(data, "pogo", "abc124", "fast"));
    assert_ne!(golden_dir(data, "pogo", "abc123", "fast"), golden_dir(data, "pogo", "abc123", "clang"));
    assert_eq!(
        empty_dir(Path::new("/cache"), 3, "clang"),
        Path::new("/cache/stage/empty/v3/clang")
    );
}

/// The empty stage's shots of the flat bay under `dir`.
fn empty_shots(dir: &Path) {
    for stem in shot_stems(STAGE_BAY, true).unwrap() {
        empty().write(&dir.join(format!("{stem}.png"))).unwrap();
    }
}

fn plan(t: &Temp) -> RunPlan {
    let empty = t.0.join("empty");
    empty_shots(&empty);
    RunPlan {
        bays: vec![STAGE_BAY.to_owned()],
        out: t.0.join("run"),
        cues: vec!["pogo/spring".into()],
        empty: Empty::Here(empty),
        goldens: Goldens::None,
        strict: false,
        reference: Reference::stand_in(),
        fits: Ok(fit::fits(64 * 1024, &[Room::new("lockout", 5 * MB, 7 * MB)])),
        placed: Vec::new(),
        skip: vec![("scale", "no bounds".into())],
    }
}

fn check<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("no {name} in {report}"))
}

fn skipped(report: &Value) -> Vec<&str> {
    report["skipped"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["check"].as_str().unwrap())
        .collect()
}

#[test]
fn a_run_of_a_lit_item_passes_every_check_that_runs() {
    let t = Temp::new("run-ok");
    let mut game = StageGame::new(&t.0);
    game.picture = Some(with_thing());
    let report = run(&mut game, &plan(&t)).unwrap();
    assert_eq!(report["ok"], true, "{report}");
    for name in ["visible", "lit", "not-clipped", "first-person", "loud", "fits"] {
        assert_eq!(check(&report, name)["ok"], true, "{name}: {report}");
    }
    assert_eq!(check(&report, "lit")["value"]["over"], "subject");
    // 13 cameras and first, in both lightings.
    assert_eq!(report["shots"].as_array().unwrap().len(), 28);
    assert_eq!(check(&report, "first-person")["over"], 2);
    assert_eq!(report["levels"][0]["lufs"], json!(-20.0));
    assert_eq!(report["fits"][0]["map"], "lockout");
    let s = skipped(&report);
    assert!(s.contains(&"spawned") && s.contains(&"golden"), "{s:?}");
    let why = &report["skipped"].as_array().unwrap().iter().find(|c| c["check"] == "spawned").unwrap()["why"];
    assert_eq!(why, "no content given");
    assert_eq!(game.params("audio.meter")[0], &json!({"play": "pogo/spring"}));
    assert_eq!(game.names().last(), Some(&"audio.meter"));
}

/// The Pogo with a blacked atlas: every capture is black.
#[test]
fn a_run_on_a_blacked_image_fails_lit_and_first_person() {
    let t = Temp::new("run-black");
    let mut game = StageGame::new(&t.0);
    game.picture = Some(Picture::filled(32, 18, BLACK_PX));
    let report = run(&mut game, &plan(&t)).unwrap();
    assert_eq!(report["ok"], false, "{report}");
    assert_eq!(check(&report, "lit")["ok"], false);
    assert_eq!(check(&report, "first-person")["ok"], false);
    assert_eq!(check(&report, "first-person")["failed"], 2, "both lightings");
    assert_eq!(check(&report, "loud")["ok"], true);
}

/// The Pogo's clip raised 12 dB through the mixer.
#[test]
fn a_run_on_a_clip_raised_12_db_fails_loud() {
    let t = Temp::new("run-loud");
    let mut game = StageGame::new(&t.0);
    game.picture = Some(with_thing());
    game.gain_db = 12.0;
    let report = run(&mut game, &plan(&t)).unwrap();
    assert_eq!(report["ok"], false, "{report}");
    let loud = check(&report, "loud");
    assert_eq!(loud["ok"], false);
    assert_eq!(loud["value"]["lufs"], json!(-8.0));
    assert_eq!(loud["shot"], "pogo/spring");
    assert_eq!(check(&report, "lit")["ok"], true);
    assert_eq!(check(&report, "first-person")["ok"], true);
}

#[test]
fn a_run_that_does_not_fit_a_map_is_not_ok() {
    let t = Temp::new("run-fits");
    let mut game = StageGame::new(&t.0);
    game.picture = Some(with_thing());
    let mut plan = plan(&t);
    plan.fits = Ok(fit::fits(2 * MB, &[Room::new("lockout", 5 * MB, 7 * MB), Room::new("full", 7 * MB, 7 * MB)]));
    let report = run(&mut game, &plan).unwrap();
    assert_eq!(report["ok"], false);
    assert_eq!(check(&report, "fits")["ok"], false);
    // No rows: fits is skipped with why, and the run is judged on the rest.
    plan.fits = Err("no disc".into());
    let report = run(&mut game, &plan).unwrap();
    assert_eq!(report["ok"], true, "{report}");
    assert!(report["fits"].is_null());
    assert!(skipped(&report).contains(&"fits"));
}

#[test]
fn golden_is_advisory_unless_strict() {
    let t = Temp::new("run-golden");
    let refs = t.0.join("refs");
    for stem in shot_stems(STAGE_BAY, true).unwrap() {
        with_thing().write(&refs.join(format!("{stem}.png"))).unwrap();
    }
    let mut game = StageGame::new(&t.0);
    game.picture = Some(with_thing());
    let mut plan = plan(&t);
    plan.goldens = Goldens::Here(refs.clone());
    let report = run(&mut game, &plan).unwrap();
    let g = check(&report, "golden");
    assert_eq!(g["ok"], true, "{report}");
    assert_eq!(g["over"], 28);
    assert_eq!(g["value"]["unreferenced"], 0);

    // The item moved: golden fails, the run stays ok unless strict.
    let mut moved = empty();
    moved.paint(16, 0, 32, 18, BLUE);
    game.picture = Some(moved);
    let report = run(&mut game, &plan).unwrap();
    assert_eq!(check(&report, "golden")["ok"], false);
    assert_eq!(check(&report, "golden")["advisory"], true);
    assert_eq!(report["ok"], true, "{report}");
    plan.strict = true;
    let report = run(&mut game, &plan).unwrap();
    assert_eq!(report["ok"], false);

    plan.goldens = Goldens::Stale("other key".into());
    let report = run(&mut game, &plan).unwrap();
    assert!(skipped(&report).contains(&"golden"));
}

#[test]
fn with_no_empty_stage_visible_is_skipped_and_lit_reads_the_frame() {
    let t = Temp::new("run-no-empty");
    let mut game = StageGame::new(&t.0);
    game.picture = Some(with_thing());
    let mut plan = plan(&t);
    plan.empty = Empty::Missing("no empty-stage shots".into());
    plan.cues.clear();
    let report = run(&mut game, &plan).unwrap();
    let s = skipped(&report);
    assert!(s.contains(&"visible") && s.contains(&"loud"), "{s:?}");
    assert_eq!(check(&report, "lit")["value"]["over"], "frame");
    assert!(game.params("audio.meter").is_empty());
    assert_eq!(report["ok"], true, "{report}");
}

#[test]
fn a_capture_that_fails_stops_the_run_with_the_games_words() {
    let t = Temp::new("run-fail");
    let mut game = StageGame::new(&t.0);
    game.picture = Some(with_thing());
    game.fail = Some("render.capture");
    let why = run(&mut game, &plan(&t)).unwrap_err();
    assert!(why.contains("render.capture"), "{why}");
}

fn placed(in_world: bool, held: Option<bool>) -> crate::play::stage::Placed {
    use crate::play::stage::{Group, Item, Placed};
    Placed {
        item: Item { group: Group::Weapon, tag: r"objects\weapons\x\x".into() },
        tag: r"objects\weapons\x\x".into(),
        object: Some("e1230045".into()),
        point: [3.0, 0.0, 0.25],
        in_world,
        held,
    }
}

/// With content placed, `spawned` runs (and is not skipped); a weapon
/// the player does not hold, or an object no query finds, fails it.
#[test]
fn a_run_with_placed_content_runs_spawned() {
    let t = Temp::new("run-spawned");
    let mut game = StageGame::new(&t.0);
    game.picture = Some(with_thing());
    let mut p = plan(&t);
    p.placed = vec![placed(true, Some(true))];
    let report = run(&mut game, &p).unwrap();
    assert_eq!(check(&report, "spawned")["ok"], true, "{report}");
    assert!(!skipped(&report).contains(&"spawned"));

    p.placed = vec![placed(true, Some(false))];
    let report = run(&mut game, &p).unwrap();
    assert_eq!(check(&report, "spawned")["ok"], false, "{report}");
    p.placed = vec![placed(false, None)];
    let report = run(&mut game, &p).unwrap();
    assert_eq!(check(&report, "spawned")["ok"], false, "{report}");
}
