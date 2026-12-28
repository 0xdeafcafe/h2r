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

/// Adding clouds to a disc map, or opening one the package gives them,
/// shows them in the game with no slider moved.
#[test]
fn a_layer_the_map_does_not_hold_goes_to_the_game_with_no_edit() {
    let layer = covered(0.4);
    assert_eq!(cloud_for(false, false, false, false, Some(layer)), Cloud::Layer(layer), "a disc map");
    assert_eq!(cloud_for(false, true, false, false, Some(layer)), Cloud::Untouched, "the game's copy holds the tag");
    assert_eq!(cloud_for(false, true, true, false, Some(layer)), Cloud::Layer(layer), "a draft over it");
    assert_eq!(cloud_for(false, true, false, true, Some(layer)), Cloud::Layer(layer), "back at the tag's, over the one sent");
    assert_eq!(cloud_for(false, false, false, false, None), Cloud::Untouched, "a map with none");
    assert_eq!(cloud_for(false, false, false, true, None), Cloud::Removed, "none, over the one sent");
    assert_eq!(cloud_for(true, false, false, false, Some(layer)), Cloud::Removed);

    let t = Temp::new("env-disc-map");
    let mut game = StageGame::new(&t.0);
    let mut s = Sync::default();
    let want = params(SkyChoice::Original, &[], cloud_for(false, false, false, false, Some(layer)));
    assert_eq!(s.step(&mut game, 1, want), Ok(true));
    let sent = &game.params("render.environment")[0]["clouds"];
    assert_eq!(sent.as_object().map(|o| o.len()), Some(sky_clouds::FIELDS.len()), "the whole layer");
    let call = game.params("render.environment")[0];
    assert!(call.get("sky").is_none() && call.get("bodies").is_none(), "the game's own sky stands: {call}");
    // A sky changed with it is named, whole.
    let want = params(SkyChoice::Threed, &ring(), Cloud::Layer(layer));
    assert_eq!(s.step(&mut game, 1, want), Ok(true));
    let call = game.params("render.environment")[1];
    assert_eq!((call["sky"].clone(), call["bodies"][0]["kind"].clone()), (json!("3d"), json!("ring")));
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

#[test]
fn the_clouds_row_is_put_on_a_new_game_and_follows_the_layer() {
    let t = Temp::new("env-row");
    let mut game = StageGame::new(&t.0);
    let mut s = Sync::default();
    // With no layer a new game draws the painted clouds: nothing to send.
    assert_eq!(s.step_clouds_row(&mut game, 1, false), Ok(false));
    assert!(game.calls.is_empty());
    // A layer in force turns the row on at once, held or playing.
    assert_eq!(s.step_clouds_row(&mut game, 1, true), Ok(true));
    assert_eq!(s.step_clouds_row(&mut game, 1, true), Ok(false), "once");
    assert_eq!(game.params("settings.set")[0], &clouds_row_params(true));
    assert_eq!(game.params("settings.set")[0]["key"], "graphics.clouds");
    // A new game is told again; removing the layer turns it off.
    assert_eq!(s.step_clouds_row(&mut game, 2, true), Ok(true));
    assert_eq!(s.step_clouds_row(&mut game, 2, false), Ok(true));
    assert_eq!(game.params("settings.set")[2]["value"], "off");
    // No game in between: told again.
    s.forget();
    assert_eq!(s.step_clouds_row(&mut game, 2, true), Ok(true));
}

#[test]
fn a_change_is_sent_at_once_with_sky_bodies_and_clouds_together() {
    let t = Temp::new("env-once");
    let mut game = StageGame::new(&t.0);
    let mut s = Sync::default();
    let want = params(SkyChoice::Threed, &ring(), Cloud::Layer(covered(0.5)));
    assert_eq!(s.step(&mut game, 1, want), Ok(true));
    let sent = &game.params("render.environment")[0];
    assert_eq!((sent["sky"].clone(), sent["bodies"][0]["kind"].clone()), (json!("3d"), json!("ring")));
    assert!((sent["clouds"]["coverage"].as_f64().unwrap() - 0.5).abs() < 1e-6);
}
