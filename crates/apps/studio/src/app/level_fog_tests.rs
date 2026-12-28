use scenario_edit::fixture;

use super::super::Action;
use super::super::level_file::tests::{Temp, said};
use super::*;

/// The invented level, lit as Retail.
fn open(name: &str) -> (Temp, App) {
    let t = Temp::with(name, &fixture::fixture_with_spare(*b"DECR"));
    let mut app = t.open();
    app.pairing.engine.lighting = Some(Lighting::Retail);
    (t, app)
}

fn haze(full: f32) -> Ramps {
    Ramps { near: Some(Ramp { colour: [0.1, 0.2, 0.3], starts: 5.0, full, thickest: 0.6 }), beyond: None }
}

fn full(app: &App) -> Option<f32> {
    app.level_air().ramps.near.map(|r| r.full)
}

#[test]
fn a_drag_of_the_air_is_one_step_and_undo_gives_the_level_its_own() {
    let (_t, mut app) = open("fog-steps");
    let came = app.level_air();
    assert_eq!((came.whose, app.level_haze()), (Whose::Level, Haze::default()), "a level as it came is drawn as it came");
    for to in [90.0, 80.0, 70.0] {
        app.set_level_air(haze(to)).unwrap();
    }
    app.fog_let_go();
    app.set_level_air(haze(40.0)).unwrap();
    assert_eq!((app.level_air().whose, full(&app)), (Whose::Document, Some(40.0)));
    app.dispatch(Action::Undo);
    assert_eq!(full(&app), Some(70.0), "the next one is a step of its own");
    app.dispatch(Action::Undo);
    assert_eq!(app.level_air(), came, "and the drag was one");
    app.dispatch(Action::Redo);
    assert_eq!(full(&app), Some(70.0));
    app.drop_level_air().unwrap();
    assert_eq!(app.level_air(), came);
}

#[test]
fn air_and_mist_are_saved_in_the_package_and_open_again() {
    let (t, mut app) = open("fog-round");
    app.fog_preset("marsh").unwrap();
    let laid = app.session.fog().cloned().unwrap();
    assert!(
        laid.air.is_some() && laid.mist.as_ref().is_some_and(|m| m.sheets.is_none()),
        "the level has no sheets of its own"
    );
    assert!(app.is_dirty());
    app.dispatch(Action::Save);
    assert!(said(&app).contains("fog in mine"), "{}", said(&app));
    assert!(!app.is_dirty());
    let file = t.package("mine").join(fog_doc::file("example"));
    assert!(file.is_file());

    let mut again = t.open();
    assert_eq!(again.session.fog(), Some(&laid));
    assert_eq!(again.level_file.fog.package.as_deref(), Some("mine"));
    assert!(!again.is_dirty(), "what was opened is saved");

    again.drop_level_air().unwrap();
    again.set_level_mist(None).unwrap();
    again.dispatch(Action::Save);
    assert!(!again.is_dirty() && !file.exists(), "{}", said(&again));
}

#[test]
fn a_fog_document_that_does_not_open_is_left_alone() {
    let (t, mut app) = open("fog-unread");
    app.fog_preset("marsh").unwrap();
    app.dispatch(Action::Save);
    let file = t.package("mine").join(fog_doc::file("example"));
    let newer = std::fs::read_to_string(&file).unwrap().replacen("version = 1", "version = 99", 1);
    std::fs::write(&file, &newer).unwrap();

    let mut again = t.open();
    assert_eq!(again.level_air().whose, Whose::Level);
    assert!(said(&again).contains("version 99"), "{}", said(&again));
    assert!(again.fog_preset("dust").unwrap_err().contains("did not open"));
    again.dispatch(Action::Save);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), newer);
}

#[test]
fn the_handles_move_the_sight_and_the_mist() {
    let (_t, mut app) = open("fog-handles");
    assert!(app.set_level_sight(50.0).is_err() || app.level_sight().is_some(), "clear air has no distance to set");
    app.fog_preset("marsh").unwrap();
    let laid = app.session.fog().cloned();
    app.hold(Some(Drag::Sight { z: 0.0 }));
    for far in [120.0, 80.0, 50.0] {
        app.set_sight(far);
    }
    app.hold(None);
    assert!(app.sight().is_some_and(|far| (far - 50.0).abs() < 0.1), "{:?}", app.sight());
    app.hold(Some(Drag::Height { at: [0.0; 3], grab: 0.0 }));
    app.set_mist_height(4.0);
    app.set_mist_height(4.5);
    app.hold(None);
    assert_eq!((app.mist_height(), app.held()), (Some(4.5), None));
    assert!(!app.level_mist().unwrap().height.is_keyed(), "one height is all day's");
    app.dispatch(Action::Undo);
    app.dispatch(Action::Undo);
    assert_eq!(app.session.fog().cloned(), laid, "each drag is one step");

    app.pairing.engine.lighting = Some(Lighting::Dynamic);
    app.fog.placing.take(Way::Box);
    assert_eq!(app.mist_height(), None, "a whole-level arrow must not take a box gesture");
    app.fog.placing.take(Way::Air);
    assert!(app.mist_height().is_some(), "the arrow returns with Air");
}

#[test]
fn the_picture_has_the_air_and_the_mist_of_the_document() {
    let (_t, mut app) = open("fog-veils");
    app.set_level_mist(Some(app.usual_mist())).unwrap();
    let veils = app.level_haze().veils.expect("mist");
    assert_eq!((veils.mists.len(), veils.airs.len()), (1, usize::from(app.level_air().ramps != Ramps::default())));
    assert!(veils.air_is_drawn, "the level's own air is the picture's already");
    app.set_level_air(haze(60.0)).unwrap();
    let veils = app.level_haze().veils.expect("both");
    assert!(!veils.air_is_drawn && veils.airs.len() == 1 && veils.check().is_ok());
    assert!(Arc::ptr_eq(&veils, &app.level_haze().veils.unwrap()), "the same is drawn once");
}

#[test]
fn a_preset_that_is_pointed_at_is_in_the_picture_alone() {
    let (_t, mut app) = open("fog-trying");
    app.set_level_air(haze(60.0)).unwrap();
    app.set_level_mist(Some(app.usual_mist())).unwrap();
    let (had, kept) = (app.level_haze(), app.session.fog().cloned());
    app.fog.trying = Some("marsh");
    assert_eq!(app.level_haze(), had, "the tool is not in hand");
    app.take_world_tool(WorldTool::Fog).unwrap();
    let tried = app.level_haze();
    assert!(tried.mist.is_none() && tried.veils.is_some() && tried.veils != had.veils);
    app.pairing.engine.lighting = Some(Lighting::Dynamic);
    let tried = app.level_haze();
    assert!(tried.veils.unwrap().mists.is_empty());
    assert_ne!(tried.mist.unwrap().fog.mist.as_ref(), app.level_mist());
    assert_eq!(app.session.fog().cloned(), kept, "the level keeps its own");
    app.pairing.engine.lighting = Some(Lighting::Retail);
    app.fog.trying = None;
    assert_eq!(app.level_haze(), had);
}

#[test]
fn the_picture_has_the_mist_as_a_plane_under_retail_and_as_volumes_under_evolve() {
    let (_t, mut app) = open("fog-volumes");
    app.set_level_air(haze(60.0)).unwrap();
    app.set_level_mist(Some(app.usual_mist())).unwrap();
    let retail = app.level_haze();
    assert!(retail.mist.is_none() && retail.veils.unwrap().mists.len() == 1);
    app.pairing.engine.lighting = Some(Lighting::Dynamic);
    let evolve = app.level_haze();
    let veils = evolve.veils.expect("its air");
    assert!(veils.mists.is_empty() && veils.airs.len() == 1, "no mist twice");
    let mist = evolve.mist.expect("a volume");
    assert_eq!((mist.fog.mist.as_ref(), mist.fog.air.as_ref(), mist.hour), (app.level_mist(), None, app.mist_hour()));
    assert!(Arc::ptr_eq(&mist, &app.level_haze().mist.unwrap()), "the same is sent once");
    app.set_level_mist(None).unwrap();
    assert!(app.level_haze().mist.is_none());
}

#[test]
fn as_in_game_leaves_out_the_volumes_a_map_of_the_disc_has_none_of() {
    let (_t, mut app) = open("fog-as-in-game");
    app.set_level_mist(Some(app.usual_mist())).unwrap();
    assert!(app.fog_look(FogView::Game).is_err(), "Retail's picture is the game's");
    app.pairing.engine.lighting = Some(Lighting::Dynamic);
    app.take_world_tool(WorldTool::Fog).unwrap();
    assert_eq!(app.fog_look(FogView::Game).is_ok(), GAME_SKIPS_THE_DISCS);
    if GAME_SKIPS_THE_DISCS {
        let shown = app.level_haze();
        assert!(shown.mist.is_none() && shown.veils.unwrap().mists.len() == 1, "the flat one of the game");
        app.fog_look_or_all(FogView::Game).unwrap();
    }
    let all = app.level_haze();
    assert!(all.mist.is_some() && all.veils.is_none_or(|v| v.mists.is_empty()));
}

#[test]
fn without_fog_the_picture_is_clear_and_the_level_keeps_its_own() {
    let (_t, mut app) = open("fog-off");
    app.pairing.engine.lighting = Some(Lighting::Dynamic);
    app.take_world_tool(WorldTool::Fog).unwrap();
    app.set_level_air(haze(60.0)).unwrap();
    app.set_level_mist(Some(app.usual_mist())).unwrap();
    let (had, kept) = (app.level_haze(), app.session.fog().cloned());
    app.fog_look_or_all(FogView::Off).unwrap();
    let clear = app.level_haze();
    let veils = clear.veils.expect("the level's own fog is not drawn either");
    assert!(clear.mist.is_none() && veils.is_empty() && !veils.air_is_drawn);
    app.take_world_tool(WorldTool::Select).unwrap();
    assert_eq!((app.fog_view(), app.level_haze()), (FogView::All, had.clone()), "its switch is the Fog tool's");
    app.take_world_tool(WorldTool::Fog).unwrap();
    app.fog_look_or_all(FogView::Off).unwrap();
    assert_eq!((app.level_haze(), app.session.fog().cloned()), (had, kept));
}

#[test]
fn a_mist_whose_light_is_held_off_is_dark_in_the_picture_alone() {
    let (_t, mut app) = open("fog-dark");
    app.pairing.engine.lighting = Some(Lighting::Dynamic);
    app.take_world_tool(WorldTool::Fog).unwrap();
    app.set_level_mist(Some(app.usual_mist())).unwrap();
    let takes = app.level_mist().unwrap().body.takes;
    assert!(takes > 0.0);
    let lit = |app: &mut App| app.level_haze().mist.unwrap().fog.mist.as_ref().unwrap().body.takes;
    app.fog.dark = true;
    assert_eq!((lit(&mut app), app.level_mist().unwrap().body.takes), (0.0, takes));
    app.fog.dark = false;
    assert_eq!(lit(&mut app), takes);
}

#[test]
fn mist_with_keys_is_shown_and_changed_at_the_hour_the_game_has_it() {
    let (_t, mut app) = open("fog-keys");
    app.fog_preset("dawn mist").unwrap();
    let laid = app.level_mist().cloned().unwrap();
    assert!(laid.is_keyed() && laid.amount.is_keyed() && laid.colour.is_keyed());
    // The tags hold no hours: it is as it is when there is most of it.
    assert_eq!((app.tag_hour(), app.mist_hour()), (6.5, 6.5));
    let low = app.fog_ground().low;
    let height = app.mist_height().unwrap();
    assert!((height - low - 1.8).abs() < 1e-3, "{height} over {low}");
    assert_eq!(app.level_haze().veils.unwrap().mists.len(), 1);
    app.set_mist_height(low + 3.0);
    let now = app.level_mist().unwrap();
    assert_eq!(now.height.curve().unwrap().keys().len(), laid.height.curve().unwrap().keys().len(), "its key moved");
    assert!((now.at(6.5).unwrap().height - low - 3.0).abs() < 1e-3);
    assert_eq!(now.at(19.0), laid.at(19.0));

    app.set_level_mist(Some(LevelMist { hidden: true, ..laid })).unwrap();
    assert!(app.mist_now().is_none() && app.mist_height().is_none());
    assert!(app.level_haze().veils.is_none_or(|v| v.mists.is_empty()), "a hidden one is not drawn");
}

#[test]
fn a_level_with_a_file_of_its_own_says_why_it_has_no_mist() {
    let t = Temp::with("fog-nowhere", &fixture::fixture_with_spare(*b"DECR"));
    let mut app = App::new();
    app.set_data_root(t.data());
    assert_eq!(app.fog_refusal().as_deref(), Some(NO_LEVEL));
    app.dispatch(Action::OpenSource(t.data().parent().unwrap().join("example.map")));
    assert_eq!(app.set_level_mist(Some(app.usual_mist())), Err(OWN_FILE.into()));
    assert_eq!(app.fog_preset("dust"), Err(OWN_FILE.into()));
}

#[test]
fn a_map_of_the_disc_is_told_that_its_game_draws_no_volumes() {
    let mut app = App::new();
    app.pairing.engine.lighting = Some(Lighting::Retail);
    assert!(!app.game_skips_volumes(), "Retail says why itself");
    app.pairing.engine.lighting = Some(Lighting::Dynamic);
    assert_eq!(app.game_skips_volumes(), GAME_SKIPS_THE_DISCS);
}

#[test]
fn what_only_volumes_show_is_offered_where_they_are_drawn() {
    assert_eq!(no_volumes(Lighting::Dynamic), None);
    assert!(no_volumes(Lighting::Retail).is_some(), "Retail has none");
}

#[test]
fn the_air_gives_back_less_light_and_keeps_its_colour() {
    let (_t, mut app) = open("fog-air-takes");
    app.set_level_air(haze(60.0)).unwrap();
    app.fog_let_go();
    let near = |app: &App| app.level_air().ramps.near.unwrap();
    let whole = near(&app);
    app.set_air_takes(0.5).unwrap();
    app.fog_let_go();
    let half = near(&app);
    for (is, was) in half.colour.into_iter().zip(whole.colour) {
        assert!((is - was * 0.5).abs() < 2e-3, "{is} of {was}");
    }
    assert_eq!((half.full, app.air_takes()), (whole.full, Some(0.5)));
    // Its other numbers are changed through the colour one sees.
    app.set_level_sight(30.0).unwrap();
    app.fog_let_go();
    assert_eq!(near(&app).colour, half.colour, "the colour did not wander");
    app.set_air_takes(1.0).unwrap();
    assert_eq!(near(&app).colour, whole.colour, "and all of it is there again");
    app.dispatch(Action::Undo);
    assert_eq!(app.air_takes(), Some(0.5), "one step");
    app.drop_level_air().unwrap();
    assert_eq!(app.air_takes(), Some(1.0));
}
