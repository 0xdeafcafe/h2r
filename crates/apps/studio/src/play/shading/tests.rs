//! `play::shading` over the invented game (`play::testing::StageGame`).

use serde_json::json;

use super::*;
use crate::play::testing::{StageGame, Temp};

fn modes(game: &StageGame) -> Vec<&str> {
    game.params("render.mode").iter().map(|p| p["name"].as_str().unwrap()).collect()
}

#[test]
fn the_looks_the_game_does_not_draw_say_so() {
    for s in [Shading::Flat, Shading::LightmapOnly, Shading::LightmapDensity] {
        assert!(not_drawn_by_game(s).is_some(), "{s:?}");
    }
    assert_eq!(not_drawn_by_game(Shading::Game), None);
    assert_eq!(not_drawn_by_game(Shading::Collision), None);
}

#[test]
fn flat_and_lightmap_only_reach_the_game_as_render_mode() {
    let t = Temp::new("shading-modes");
    let mut game = StageGame::new(&t.0);
    let mut s = Sync::default();
    let mut overlays = overlays::Sync::default();
    // A new game at Game is sent nothing.
    assert_eq!(s.step(&mut game, 1, Shading::Game, true, &mut overlays), Ok(None));
    assert!(game.calls.is_empty());
    assert_eq!(s.step(&mut game, 1, Shading::Flat, true, &mut overlays), Ok(Some("flat")));
    assert_eq!(s.step(&mut game, 1, Shading::Flat, true, &mut overlays), Ok(None));
    assert_eq!(s.step(&mut game, 1, Shading::LightmapOnly, true, &mut overlays), Ok(Some("lightmap")));
    assert_eq!(s.step(&mut game, 1, Shading::Game, true, &mut overlays), Ok(Some("lit")));
    assert_eq!(modes(&game), ["flat", "lightmap", "lit"]);
    assert_eq!(game.names().len(), 3, "nothing but render.mode");
}

#[test]
fn shading_game_sends_a_new_or_relaunched_game_no_debug_mode() {
    let t = Temp::new("shading-lit");
    let mut game = StageGame::new(&t.0);
    let mut s = Sync::default();
    let mut overlays = overlays::Sync::default();
    for pairing in [1, 2, 3] {
        assert!(s.is_new(pairing));
        assert_eq!(s.step(&mut game, pairing, Shading::Game, true, &mut overlays), Ok(None));
    }
    s.forget();
    s.step(&mut game, 4, Shading::Game, true, &mut overlays).unwrap();
    assert!(game.params("render.mode").is_empty(), "no render.mode at all: the game is lit");
    assert!(game.params("render.toggle").is_empty());
}

#[test]
fn a_new_game_is_sent_the_shading_again() {
    let t = Temp::new("shading-new-game");
    let mut game = StageGame::new(&t.0);
    let mut s = Sync::default();
    let mut overlays = overlays::Sync::default();
    s.step(&mut game, 1, Shading::Flat, true, &mut overlays).unwrap();
    // The same game on later frames: nothing more.
    assert_eq!(s.step(&mut game, 1, Shading::Flat, true, &mut overlays), Ok(None));
    // Another pairing is a new game, which starts lit.
    assert_eq!(s.step(&mut game, 2, Shading::Flat, true, &mut overlays), Ok(Some("flat")));
    assert_eq!(modes(&game), ["flat", "flat"]);
    // No game in between: the next is told again.
    s.forget();
    assert_eq!(s.step(&mut game, 2, Shading::Flat, true, &mut overlays), Ok(Some("flat")));
}

#[test]
fn collision_hides_the_structure_and_draws_the_collision_lines() {
    let t = Temp::new("shading-collision");
    let mut game = StageGame::new(&t.0);
    let mut s = Sync::default();
    let mut overlays = overlays::Sync::default();
    assert!(!overlays.is_on(View::CollisionGeometry));
    s.step(&mut game, 1, Shading::Collision, true, &mut overlays).unwrap();
    // The mode stays lit (the game has no collision mode); the layers go.
    assert!(modes(&game).is_empty());
    let hidden: Vec<_> = game.params("render.toggle").iter().map(|p| (p["name"].as_str().unwrap(), p["on"].as_bool().unwrap())).collect();
    assert_eq!(hidden.len(), STRUCTURE_LAYERS.len());
    assert!(hidden.iter().all(|(n, on)| n.starts_with("structure.layer") && !on), "{hidden:?}");
    assert!(overlays.is_on(View::CollisionGeometry), "the lines are on for the overlay sync to send");

    // Back to Game: the layers return and the lines Collision turned on go.
    s.step(&mut game, 1, Shading::Game, true, &mut overlays).unwrap();
    let shown = game.params("render.toggle").iter().filter(|p| p["on"] == true).count();
    assert_eq!(shown, STRUCTURE_LAYERS.len());
    assert!(!overlays.is_on(View::CollisionGeometry));
}

#[test]
fn collision_leaves_lines_the_panel_turned_on_alone() {
    let t = Temp::new("shading-collision-lines");
    let mut game = StageGame::new(&t.0);
    let mut s = Sync::default();
    let mut overlays = overlays::Sync::default();
    overlays.set(View::CollisionGeometry, true);
    s.step(&mut game, 1, Shading::Collision, true, &mut overlays).unwrap();
    s.step(&mut game, 1, Shading::Flat, true, &mut overlays).unwrap();
    assert!(overlays.is_on(View::CollisionGeometry), "the panel's choice");
    assert_eq!(modes(&game), ["flat"]);
}

#[test]
fn a_game_studio_did_not_start_gets_the_mode_and_no_composition() {
    let t = Temp::new("shading-connected");
    let mut game = StageGame::new(&t.0);
    let mut s = Sync::default();
    let mut overlays = overlays::Sync::default();
    s.step(&mut game, 1, Shading::Collision, false, &mut overlays).unwrap();
    assert!(game.calls.is_empty());
    assert!(!overlays.is_on(View::CollisionGeometry));
    assert_eq!(s.step(&mut game, 1, Shading::Flat, false, &mut overlays), Ok(Some("flat")));
    assert_eq!(game.params("render.mode"), [&json!({"name": "flat"})]);
}

#[test]
fn each_shading_names_the_mode_the_viewport_draws_it_in() {
    for shading in Shading::ALL {
        let drawn = shading.debug_mode().name();
        // Collision's world is not drawn; its objects are lit.
        assert_eq!(mode_name(shading), drawn, "{}", shading.id());
    }
}
