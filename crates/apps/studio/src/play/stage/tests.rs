//! `play::stage` over the invented game (`play::testing::StageGame`): the
//! calls made in order, both lightings shot, and each refusal.

use std::path::PathBuf;

use serde_json::json;

use super::*;
use crate::play::testing::{StageGame, Temp};

fn plan(t: &Temp, shots: &[&str]) -> Plan {
    let names: Vec<String> = shots.iter().map(|s| (*s).to_owned()).collect();
    Plan {
        bay: "flat".into(),
        cameras: cameras(&layout().unwrap(), "flat", &names).unwrap(),
        out: t.0.join("shots"),
        first: false,
    }
}

#[test]
fn open_loads_the_package_by_id_then_waits_for_gameplay_on_its_map() {
    let t = Temp::new("stage-open");
    let mut game = StageGame::new(&t.0);
    let opened = open(&mut game, "0123abcd", "flat").unwrap();
    assert_eq!(game.names(), ["maps.load", "session.wait"]);
    assert_eq!(game.params("maps.load")[0]["map_id"], "0123abcd");
    let until = &game.params("session.wait")[0]["until"];
    assert_eq!(until["map"], "stage");
    assert_eq!(until["phase"], "gameplay");
    assert_eq!(opened["map"], "stage");
    assert_eq!(opened["activation"], 7);
    assert_eq!(opened["bay"], "flat");
    let place = content_kit::stage::subject_place("flat").unwrap();
    assert_eq!(opened["subject"]["pad"], json!(place.point));
}

#[test]
fn a_refused_load_stops_the_open_with_the_games_words() {
    let t = Temp::new("stage-open-refused");
    let mut game = StageGame::new(&t.0);
    game.fail = Some("maps.load");
    let why = open(&mut game, "0123abcd", "flat").unwrap_err();
    assert!(why.contains("maps.load") && why.contains("refused"), "{why}");
    assert_eq!(game.names(), ["maps.load"], "nothing waits on a map that did not load");
}

#[test]
fn an_unknown_bay_is_named_before_any_call() {
    let t = Temp::new("stage-open-bay");
    let mut game = StageGame::new(&t.0);
    let why = open(&mut game, "0123abcd", "attic").unwrap_err();
    assert!(why.contains("attic"), "{why}");
    assert!(game.calls.is_empty());
}

#[test]
fn shoot_takes_each_camera_in_one_light_then_the_other_and_never_pauses() {
    let t = Temp::new("stage-shoot");
    let mut game = StageGame::new(&t.0);
    let plan = plan(&t, &["ground", "front"]);
    let shot = shoot(&mut game, &plan).unwrap();
    assert_eq!(
        game.names(),
        [
            "settings.list",
            "session.wait",
            "settings.set",
            "session.wait",
            "render.view",
            "render.capture",
            "render.view",
            "render.capture",
            "settings.set",
            "session.wait",
            "render.view",
            "render.capture",
            "render.view",
            "render.capture",
            "render.view",
            "settings.set",
        ]
    );
    assert_eq!(game.params("session.wait")[0]["until"]["map_ticks"], SHOT_TICK);
    // The last view call releases the private camera.
    assert_eq!(game.params("render.view")[4], &json!({"reset": true}));
    // The camera is the layout's.
    let eye = &game.params("render.view")[0]["eye"];
    for (i, v) in eye.as_array().unwrap().iter().enumerate() {
        assert_eq!(v.as_f64().unwrap() as f32, plan.cameras[0].eye[i]);
    }
    // The player's own light is back once both are shot.
    let lightings: Vec<Value> = game.params("settings.set").iter().map(|p| p["value"].clone()).collect();
    assert_eq!(lightings, [json!("retail"), json!("dynamic"), json!(2)]);
    assert!(game.params("settings.set").iter().all(|p| p["key"] == "graphics.lighting"));

    let shots = shot["shots"].as_array().unwrap();
    assert_eq!(shot["tick"], shots[0]["tick"]);
    let names: Vec<(String, String)> = shots
        .iter()
        .map(|s| (s["name"].as_str().unwrap().into(), s["lighting"].as_str().unwrap().into()))
        .collect();
    assert_eq!(
        names,
        [("ground", "retail"), ("ground", "dynamic"), ("front", "retail"), ("front", "dynamic")]
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
    );
    for s in shots {
        let path = PathBuf::from(s["path"].as_str().unwrap());
        assert!(path.starts_with(&plan.out), "{}", path.display());
        assert!(path.is_file(), "{}", path.display());
        assert_eq!(s["size"], json!([1280, 720]));
    }
    assert!(plan.out.join("flat-ground-retail.png").is_file());
    assert!(plan.out.join("flat-front-dynamic.png").is_file());
}

#[test]
fn a_failed_capture_still_releases_the_view_and_puts_the_light_back() {
    let t = Temp::new("stage-shoot-failed");
    let mut game = StageGame::new(&t.0);
    game.fail = Some("render.capture");
    let why = shoot(&mut game, &plan(&t, &["ground"])).unwrap_err();
    assert!(why.contains("render.capture"), "{why}");
    let names = game.names();
    assert_eq!(&names[names.len() - 2..], ["render.view", "settings.set"]);
    assert_eq!(game.params("render.view").last().unwrap(), &&json!({"reset": true}));
    assert_eq!(game.lighting, json!(2), "the light it was found in");
}

#[test]
fn a_light_that_cannot_be_put_back_is_not_changed() {
    let t = Temp::new("stage-shoot-light");
    let mut game = StageGame::new(&t.0);
    game.fail = Some("settings.list");
    let why = shoot(&mut game, &plan(&t, &["ground"])).unwrap_err();
    assert!(why.contains("settings.list"), "{why}");
    assert_eq!(game.names(), ["settings.list"]);

    // A game whose light is fixed for the run says so, with no shot taken.
    let mut game = StageGame::new(&t.0);
    game.fail = Some("settings.set");
    let why = shoot(&mut game, &plan(&t, &["ground"])).unwrap_err();
    assert!(why.contains("settings.set") && why.contains("not put back"), "{why}");
    assert!(game.params("render.capture").is_empty());
}

#[test]
fn every_camera_of_the_bay_is_shot_when_none_is_named() {
    let layout = layout().unwrap();
    let all = cameras(&layout, "flat", &[]).unwrap();
    let names: Vec<&str> = all.iter().map(|c| c.name.as_str()).collect();
    for want in ["ground", "front", "side", "ruler", "third", "orbit-0", "orbit-7"] {
        assert!(names.contains(&want), "{want} in {names:?}");
    }
}

#[test]
fn a_shot_or_bay_the_layout_lacks_is_named_with_what_it_has() {
    let layout = layout().unwrap();
    let why = cameras(&layout, "flat", &["nope".to_owned()]).unwrap_err();
    assert!(why.contains("no shot nope") && why.contains("ground"), "{why}");
    let why = cameras(&layout, "attic", &[]).unwrap_err();
    assert!(why.contains("attic") && why.contains("day"), "{why}");
}

#[test]
fn loaded_reads_the_map_the_game_says() {
    let t = Temp::new("stage-loaded");
    let mut game = StageGame::new(&t.0);
    assert_eq!(loaded(&mut game).unwrap().as_deref(), Some("stage"));
    assert!(is_stage("Stage"));
    game.map = "lockout";
    let map = loaded(&mut game).unwrap().unwrap();
    assert!(!is_stage(&map));
}

#[test]
fn the_stage_is_refused_by_name_before_anything_is_built() {
    let t = Temp::new("stage-preflight");
    let ok = Preflight {
        disc: Some(t.0.join("halo2.iso")),
        image: Some(t.0.join("h2")),
        data: t.0.join("data"),
    };
    assert_eq!(ok.check(), Ok(()));

    let no_disc = Preflight { disc: None, ..ok.clone() };
    assert_eq!(no_disc.check(), Err(Refusal::NoDisc));
    let no_image = Preflight { image: None, ..ok.clone() };
    assert_eq!(no_image.check(), Err(Refusal::NoImage));

    // A data root in a Git checkout is refused first.
    let checkout = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scratch-data");
    let in_git = Preflight { data: checkout, disc: None, image: None };
    let refusal = in_git.check().unwrap_err();
    assert!(matches!(refusal, Refusal::GitData(_)), "{refusal:?}");
    assert!(refusal.why().contains("Git checkout"));

    assert_eq!(Refusal::NoDisc.name(), "no-disc");
    assert_eq!(Refusal::NoImage.name(), "no-image");
    assert_eq!(refusal.name(), "git-data-root");
    assert!(Refusal::NoDisc.why().contains("no disc"));
    assert!(Refusal::NoImage.why().contains("never builds"));
}

#[test]
fn first_is_the_players_own_view_after_the_cameras_in_both_lightings() {
    let t = Temp::new("stage-shoot-first");
    let mut game = StageGame::new(&t.0);
    let mut plan = plan(&t, &["ground"]);
    plan.first = true;
    let shot = shoot(&mut game, &plan).unwrap();
    assert_eq!(
        game.names(),
        [
            "settings.list",
            "session.wait",
            "settings.set",
            "session.wait",
            "render.view",
            "render.capture",
            "render.view",
            "render.capture",
            "settings.set",
            "session.wait",
            "render.view",
            "render.capture",
            "render.view",
            "render.capture",
            "render.view",
            "settings.set",
        ]
    );
    // The view is released before the player's own is captured.
    assert_eq!(game.params("render.view")[1], &json!({"reset": true}));
    assert_eq!(game.params("render.view")[3], &json!({"reset": true}));
    let shots = shot["shots"].as_array().unwrap();
    assert_eq!(shots[2]["name"], FIRST_SHOT);
    assert!(shots[2]["camera"].is_null());
    assert!(plan.out.join("flat-first-retail.png").is_file());
    assert!(plan.out.join("flat-first-dynamic.png").is_file());
}

#[test]
fn listen_meters_a_host_cue_through_the_mixer() {
    let t = Temp::new("stage-listen");
    let mut game = StageGame::new(&t.0);
    game.gain_db = 12.0;
    let level = listen(&mut game, "pogo/spring").unwrap();
    assert_eq!(game.names(), ["audio.meter"]);
    assert_eq!(game.params("audio.meter")[0], &json!({"play": "pogo/spring"}));
    assert_eq!(level["lufs"], json!(-8.0));
    assert_eq!(level["play"]["clip"], "pogo/spring");
}

const POGO: &str = r"objects\weapons\multiplayer\pogo\unsc\pogo_unsc";

fn weapon(tag: &str) -> Item {
    Item { group: Group::Weapon, tag: tag.to_owned() }
}

/// A weapon goes to the subject's pad (the editor's subject place, lifted
/// as its spawn is), is looked for in the map first, is found by a world
/// query there and is given to the player.
#[test]
fn place_stands_a_weapon_on_the_pad_and_gives_it() {
    let t = Temp::new("stage-place");
    let mut game = StageGame::new(&t.0);
    let placed = place(&mut game, &[weapon(POGO)], "flat").unwrap();
    assert_eq!(game.names(), ["edit.tags", "sim.spawn", "world.query", "sim.give"]);
    let pad = content_kit::stage::subject_place("flat").unwrap();
    let spawn = game.params("sim.spawn")[0];
    assert_eq!(spawn["tag"], format!("weap:{POGO}"));
    assert_eq!(spawn["pos"][0], json!(pad.point[0]));
    assert_eq!(spawn["pos"][1], json!(pad.point[1]));
    assert_eq!(spawn["pos"][2], json!(pad.point[2] + crate::play::LIFT));
    assert!((spawn["yaw"].as_f64().unwrap() - f64::from(pad.facing.to_degrees())).abs() < 1e-3);
    assert_eq!(game.params("sim.give")[0], &json!({"player": "player.0", "weapon": format!("weap:{POGO}")}));
    assert_eq!(placed.len(), 1);
    assert!(placed[0].in_world);
    assert_eq!(placed[0].held, Some(true));
    assert_eq!(placed[0].object.as_deref(), Some("e1230045"));
}

/// Scenery is placed and not given; the path is matched with either slash
/// and any case.
#[test]
fn place_gives_only_weapons_and_matches_the_path_loosely() {
    let t = Temp::new("stage-place-scen");
    let mut game = StageGame::new(&t.0);
    let item = Item { group: Group::Scenery, tag: "Objects/Scenery/Crate/crate".into() };
    let placed = place(&mut game, &[item], "flat").unwrap();
    assert_eq!(game.names(), ["edit.tags", "sim.spawn", "world.query"]);
    assert_eq!(placed[0].held, None);
}

/// A tag the map does not hold is refused by name, before anything is
/// spawned.
#[test]
fn place_refuses_a_missing_tag_by_name() {
    let t = Temp::new("stage-place-missing");
    let mut game = StageGame::new(&t.0);
    let e = place(&mut game, &[weapon(r"objects\weapons\nope\nope")], "flat").unwrap_err();
    let PlaceError::Missing(why) = e else { panic!("{e:?}") };
    assert!(why.contains(r"objects\weapons\nope\nope"), "{why}");
    assert_eq!(game.names(), ["edit.tags"], "nothing is spawned");
}

/// An object no query finds at the pad, and a weapon not held, are
/// reported as such for `spawned` to fail on.
#[test]
fn place_reports_what_the_game_did_not_do() {
    let t = Temp::new("stage-place-unfound");
    let mut game = StageGame::new(&t.0);
    game.finds = false;
    game.holds = false;
    let placed = place(&mut game, &[weapon(POGO)], "flat").unwrap();
    assert!(!placed[0].in_world);
    assert_eq!(placed[0].held, Some(false));
}

#[test]
fn place_names_an_unknown_bay_before_any_call() {
    let t = Temp::new("stage-place-bay");
    let mut game = StageGame::new(&t.0);
    let e = place(&mut game, &[weapon(POGO)], "attic").unwrap_err();
    assert!(e.why().contains("attic"), "{e:?}");
    assert!(game.calls.is_empty());
}

#[test]
fn the_pogo_kit_places_its_first_look_and_a_group_word_parses() {
    assert_eq!(kit_items("pogo"), vec![weapon(POGO)]);
    assert!(kit_items("hud").is_empty());
    assert_eq!(Group::parse("Weapon").unwrap(), Group::Weapon);
    assert_eq!(Group::parse("bipd").unwrap(), Group::Biped);
    assert!(Group::parse("crate").is_err());
    assert_eq!(weapon(POGO).name(), "weapon-pogo_unsc");
}
