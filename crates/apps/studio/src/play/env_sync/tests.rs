//! `play::env_sync` over the invented game (`play::testing::StageGame`).

use serde_json::json;

use super::*;
use crate::play::testing::{StageGame, Temp};

fn ring() -> Vec<Body> {
    vec![Body::of(sky3d::BodyKind::Ring)]
}

fn covered(coverage: f32) -> SkyClouds {
    let mut l = SkyClouds::default();
    assert!(l.set_field("coverage", coverage));
    l
}

#[test]
fn a_fresh_game_is_sent_nothing_while_the_panel_is_at_the_games_own() {
    let t = Temp::new("env-fresh");
    let mut game = StageGame::new(&t.0);
    let mut s = Sync::default();
    let want = params(SkyChoice::Original, &[], Cloud::Untouched);
    assert_eq!(s.step(&mut game, 1, want.clone()), Ok(false));
    assert_eq!(s.step(&mut game, 1, want), Ok(false));
    assert!(game.calls.is_empty());
}

#[test]
fn the_3d_sky_reaches_the_game_with_its_bodies_and_again_to_a_new_game() {
    let t = Temp::new("env-sky");
    let mut game = StageGame::new(&t.0);
    let mut s = Sync::default();
    let want = params(SkyChoice::Threed, &ring(), Cloud::Untouched);
    assert_eq!(s.step(&mut game, 1, want.clone()), Ok(true));
    assert_eq!(s.step(&mut game, 1, want.clone()), Ok(false), "once for the same game");
    let sent = game.params("render.environment");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["sky"], "3d");
    assert_eq!(sent[0]["bodies"][0]["kind"], "ring");
    assert!(sent[0].get("clouds").is_none(), "no cloud edit: the game's own layer stands");
    // A new game takes the full state, though nothing changed.
    assert_eq!(s.step(&mut game, 2, want), Ok(true));
    assert_eq!(game.params("render.environment").len(), 2);
    // Back to the original sky is a change too.
    assert_eq!(s.step(&mut game, 2, params(SkyChoice::Original, &[], Cloud::Untouched)), Ok(true));
    assert_eq!(game.params("render.environment")[2]["sky"], "original");
}

#[test]
fn clouds_reach_the_game_as_the_whole_layer_and_follow_each_edit() {
    let t = Temp::new("env-clouds");
    let mut game = StageGame::new(&t.0);
    let mut s = Sync::default();
    assert!(!s.clouds_sent());
    let first = params(SkyChoice::Original, &[], Cloud::Layer(covered(0.7)));
    assert_eq!(s.step(&mut game, 1, first), Ok(true));
    assert!(s.clouds_sent());
    let sent = &game.params("render.environment")[0]["clouds"];
    for (name, _) in sky_clouds::FIELDS {
        assert!(sent.get(*name).is_some_and(|v| v.is_number()), "{name} is in the layer sent");
    }
    assert!((sent["coverage"].as_f64().unwrap() - 0.7).abs() < 1e-6);
    // One more edit: the layer again, and a layer at the default is sent too
    // once the game has one of ours.
    assert_eq!(s.step(&mut game, 1, params(SkyChoice::Original, &[], Cloud::Layer(covered(0.2)))), Ok(true));
    assert!((game.params("render.environment")[1]["clouds"]["coverage"].as_f64().unwrap() - 0.2).abs() < 1e-6);
    // Remove clears it.
    assert_eq!(s.step(&mut game, 1, params(SkyChoice::Original, &[], Cloud::Removed)), Ok(true));
    assert_eq!(game.params("render.environment")[2]["clouds"], json!(null));
    // A new game gets the removal.
    assert_eq!(s.step(&mut game, 2, params(SkyChoice::Original, &[], Cloud::Removed)), Ok(true));
    assert_eq!(game.params("render.environment")[3]["clouds"], json!(null));
}

#[test]
fn no_game_in_between_means_the_next_is_told_again() {
    let t = Temp::new("env-forget");
    let mut game = StageGame::new(&t.0);
    let mut s = Sync::default();
    let want = params(SkyChoice::Threed, &ring(), Cloud::Layer(covered(0.5)));
    s.step(&mut game, 1, want.clone()).unwrap();
    s.forget();
    assert!(!s.clouds_sent());
    assert_eq!(s.step(&mut game, 1, want), Ok(true));
    assert_eq!(game.names(), ["render.environment", "render.environment"]);
}

#[test]
fn a_refusal_names_the_method_and_is_not_taken_as_sent() {
    let t = Temp::new("env-refused");
    let mut game = StageGame::new(&t.0);
    game.fail = Some("render.environment");
    let mut s = Sync::default();
    let want = params(SkyChoice::Threed, &ring(), Cloud::Untouched);
    assert!(s.step(&mut game, 1, want.clone()).is_err_and(|e| e.contains("render.environment")));
    game.fail = None;
    assert_eq!(s.step(&mut game, 1, want), Ok(true), "tried again");
}
