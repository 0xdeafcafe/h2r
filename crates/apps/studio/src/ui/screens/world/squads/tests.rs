//! The Squad tool in the World, over the invented level's encounters.
use dear_imgui_rs::Key;
use scenario_edit::fixture;

use super::*;
use crate::app::shell_tests::Temp;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};
use crate::ui::screens::world::tests::window;

fn level(t: &Temp, bytes: Vec<u8>) -> App {
    let map = t.0.join("arena.map");
    std::fs::write(&map, bytes).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.session.build_scenes = false;
    app.dispatch(Action::OpenSource(map));
    app.dispatch(Action::SetAllowGrowth(true));
    app
}

fn click(h: &mut Headless, app: &mut App, target: &str) {
    h.step(app, &Step::Click(target.into(), Button::Left)).unwrap_or_else(|e| panic!("{target}: {e}"));
    h.step(app, &Step::Wait(3)).unwrap();
}

#[test]
fn the_squad_opens_the_action_that_calls_it() {
    use crate::app::events::EventAction;
    use ::rules::events::{Action as Does, Event, Trigger};
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("squad-hand-arrival");
    let mut app = level(&t, fixture::fixture_with_encounters_at_end());
    app.event_apply(EventAction::Start).unwrap();
    let event = Event::new("ambush", Trigger::RoundStart, vec![Does::SpawnSquad { squad: "grunts".into(), order: None }]);
    app.event_apply(EventAction::Add { name: None, event: Some(Box::new(event)) }).unwrap();
    app.event_apply(EventAction::Select(None)).unwrap();
    let mut h = window(&mut app, WorldTool::Squad);
    click(&mut h, &mut app, "pane-world-squads>###squads-0");
    let row = |id: &str| h.scene.find(&format!("pane-world-squad>###{id}")).unwrap().0[1];
    assert!(row("squad-event-0-0") < row("squad-event-0-0-when"));
    assert!(row("squad-event-0-0-after") < row("squad-event-open"));
    click(&mut h, &mut app, "pane-world-squad>###squad-event-0-0");
    assert_eq!((app.events.selected, app.events.action), (Some(0), Some(0)));
    assert!(h.scene.find("pane-world-event>###event-happens").is_ok());
}

#[test]
fn a_squad_picked_in_the_list_shows_its_members_and_the_one_picked_its_rows() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("squad-hand-pick");
    let mut app = level(&t, fixture::fixture_with_encounters_at_end());
    let mut h = window(&mut app, WorldTool::Squad);
    assert!(app.desk().encounters_open(), "the picture shows the squads");
    assert_eq!(app.encounters.selected, Some(Target::Squad(0)));
    assert_eq!(app.encounters.placing, Some(Placing::Start));
    click(&mut h, &mut app, "pane-world-squads>###squads-0");
    assert_eq!(app.encounters.selected, Some(Target::Squad(0)));
    assert_eq!(app.encounters.placing, Some(Placing::Start), "the next press adds to it");
    assert!(h.scene.find("pane-world-squad>###squad-character").is_ok());
    assert!(h.scene.find("pane-world-squad>###start-character").is_err());
    click(&mut h, &mut app, "pane-world-squad>###squad-start-1");
    assert_eq!(app.encounters.selected, Some(Target::Start(0, 1)));
    assert!(h.scene.find("pane-world-squad>###start-character-name").is_err(), "character overrides are under More");
    let row = |field: &str| h.scene.find(&format!("pane-world-squad>###{field}")).unwrap().0[1];
    assert!(row("squad-team-name") < row("squad-start-1"));
    assert!(row("squad-start-1") < row("start-initial_weapon-name"));
    assert!(row("start-initial_weapon-name") < row("start-position-name"));
    assert!(row("start-position-name") < row("start-facing-name"));
    assert!(row("start-facing-name") < row("squad-initial_order-name"));
    click(&mut h, &mut app, "pane-world-squad>###squad-more");
    assert!(h.scene.find("pane-world-squad>###start-character").is_ok());
    // A repeat pick follows the member again. The squad row returns to its parent.
    click(&mut h, &mut app, "pane-world-squad>###squad-start-1");
    assert_eq!(app.encounters.selected, Some(Target::Start(0, 1)));
    click(&mut h, &mut app, "pane-world-squads>###squads-0");
    assert_eq!(app.encounters.selected, Some(Target::Squad(0)));
    // Escape: what is picked, then the tool.
    app.dispatch(Action::StepOut);
    assert_eq!((app.encounters.selected, app.world_tool()), (None, WorldTool::Squad));
    app.dispatch(Action::StepOut);
    assert_eq!(app.world_tool(), WorldTool::Select);
}

#[test]
fn a_name_typed_under_the_list_is_a_squad_and_the_next_press_goes_into_it() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("squad-hand-new");
    let mut app = level(&t, fixture::fixture_with_encounters_at_end());
    let mut h = window(&mut app, WorldTool::Squad);
    click(&mut h, &mut app, "pane-world-squads>##squad-new");
    h.step(&mut app, &Step::Type("hall".into())).unwrap();
    h.step(&mut app, &Step::Key(Key::Enter, 1)).unwrap();
    h.step(&mut app, &Step::Wait(3)).unwrap();
    assert_eq!(app.session.encounters().unwrap().now.squads[2].name(), "hall");
    assert_eq!((app.encounters.selected, app.encounters.placing), (Some(Target::Squad(2)), Some(Placing::Start)));
    // The map's own stay, and one made here goes.
    click(&mut h, &mut app, "pane-world-squads>##squads-delete");
    assert_eq!(app.session.encounters().unwrap().now.squads.len(), 2);
}

#[test]
fn a_level_with_no_squads_says_how_to_put_one_there() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("squad-hand-none");
    let mut app = level(&t, fixture::fixture_with_named_volumes());
    let mut h = window(&mut app, WorldTool::Squad);
    assert!(h.scene.find("pane-world-squads>##squad-new").is_ok());
    app.encounter_apply(EncounterAction::Arm(None)).unwrap();
    h.frames(&mut app, 3).unwrap();
    click(&mut h, &mut app, "pane-world-squad>###squad-first");
    assert_eq!(app.encounters.placing, Some(Placing::Squad));
    assert!(app.session.encounters().unwrap().now.squads.is_empty(), "the first click on the ground places the squad");
}

#[test]
fn the_status_says_what_a_press_does_and_the_facts_what_is_picked() {
    let t = Temp::new("squad-hand-status");
    let mut app = level(&t, fixture::fixture_with_encounters_at_end());
    app.choose_level_tab(crate::app::level_tab::LevelTab::Encounters);
    let hand = Squads::default();
    app.encounter_apply(EncounterAction::Arm(Some(Placing::Squad))).unwrap();
    assert!(hand.status(&app).hint.contains("a new squad"));
    app.encounter_apply(EncounterAction::Select(Some(Target::Squad(0)))).unwrap();
    assert!(hand.status(&app).hint.contains("add one to grunts"));
    assert_eq!(hand.facts(&app), Some(("grunts".into(), "2 members, zone_a".into())));
    app.encounter_apply(EncounterAction::Select(Some(Target::Area(0, 0)))).unwrap();
    assert!(hand.status(&app).hint.contains("firing point to front"));
    assert_eq!(hand.facts(&app), Some(("front".into(), "2 firing points, zone_a".into())));
    assert!(hand.status(&app).cells.iter().any(|c| c.words == "2 squads"));
    // Off, the bar says why.
    assert_eq!(put_off(&app, Placing::Start), Some("Pick a squad first"));
    assert_eq!(put_off(&app, Placing::Position), None);
}

#[test]
fn f2_retries_a_taken_squad_name_without_losing_the_draft() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("squad-hand-rename");
    let mut app = level(&t, fixture::fixture_with_encounters_at_end());
    let mut h = window(&mut app, WorldTool::Squad);
    let taken = app.session.encounters().unwrap().now.squads[1].name();
    click(&mut h, &mut app, "pane-world-squads>###squads-0");
    h.step(&mut app, &Step::Key(Key::F2, 1)).unwrap();
    h.step(&mut app, &Step::Wait(3)).unwrap();
    assert!(h.scene.find("pane-world-squads>##squads-0-rename").is_ok());
    h.hold(Key::ModCtrl, true);
    h.step(&mut app, &Step::Key(Key::A, 1)).unwrap();
    h.hold(Key::ModCtrl, false);
    h.step(&mut app, &Step::Type(taken.clone())).unwrap();
    h.step(&mut app, &Step::Key(Key::Enter, 1)).unwrap();
    h.step(&mut app, &Step::Wait(3)).unwrap();
    assert_eq!(app.session.encounters().unwrap().now.squads[0].name(), "grunts");
    assert!(h.scene.find("pane-world-squads>##squads-0-rename").is_ok(), "the rejected name stays in its field");

    h.step(&mut app, &Step::Key(Key::End, 1)).unwrap();
    h.step(&mut app, &Step::Type("_new".into())).unwrap();
    h.step(&mut app, &Step::Key(Key::Enter, 1)).unwrap();
    h.step(&mut app, &Step::Wait(3)).unwrap();
    assert_eq!(app.session.encounters().unwrap().now.squads[0].name(), format!("{taken}_new"));
}

#[test]
fn area_names_are_unique_within_their_zone() {
    let t = Temp::new("squad-area-rename");
    let app = level(&t, fixture::fixture_with_encounters_at_end());
    let mut e = app.session.encounters().unwrap().now.clone();
    let extra = e.add_area(0, "holding").unwrap();
    let other = e.add_zone("next_zone").unwrap();
    assert!(e.check_rename(Target::Area(0, extra), "FRONT").is_err());
    assert!(e.check_rename(Target::Area(other, 0), "FRONT").is_ok());
    assert!(e.check_rename(Target::Zone(other), "ZONE_A").is_err());
    assert!(e.check_rename(Target::Area(0, extra), " ").is_err());
    assert!(!names::can_rename(Target::Start(0, 0)));
}

#[test]
fn the_squad_count_uses_the_chosen_bsp_even_with_all_rows_visible() {
    use scenario_edit::encounters::Val;

    let t = Temp::new("squad-bsp-count");
    let mut app = level(&t, fixture::fixture_with_encounters_at_end());
    for (target, field, value) in [
        (Target::Zone(0), "manual_bsp", 0),
        (Target::Squad(1), "initial_zone", -1),
    ] {
        app.encounter_apply(EncounterAction::Set { target, fields: vec![(field.into(), Val::Int(value))] }).unwrap();
    }
    let count = |app: &App| {
        Squads::default().status(app).cells.into_iter().find(|c| c.id == "squad-count").unwrap().words
    };
    app.areas.rendered.current = Some(0);
    assert!(!app.bsp_only());
    assert_eq!(count(&app), "1 squad");
    app.areas.rendered.only = true;
    assert!(visible(&app, Target::Squad(0)));
    assert!(!visible(&app, Target::Squad(1)));
    app.areas.rendered.current = Some(1);
    assert_eq!(count(&app), "0 squads");
    app.areas.rendered.current = None;
    assert_eq!(count(&app), "2 squads");
}
