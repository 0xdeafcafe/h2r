//! The Event tool drawn over an invented level whose trigger volume is
//! named `yard`.
use ::rules::events::{Action as Does, Audience, Event, Trigger, Who};
use dear_imgui_rs::Key;
use scenario_edit::fixture;

use super::*;
use crate::app::shell_tests::Temp;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};
use crate::ui::screens::world::tests::window;

fn level(t: &Temp) -> App {
    let map = t.0.join("arena.map");
    std::fs::write(&map, fixture::fixture_with_named_volumes()).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.session.build_scenes = false;
    app.dispatch(Action::OpenSource(map));
    app
}

fn click(h: &mut Headless, app: &mut App, target: &str) {
    h.step(app, &Step::Click(target.into(), Button::Left)).unwrap_or_else(|e| panic!("{target}: {e}"));
}

fn events(app: &mut App) -> Vec<Event> {
    app.events_now().list.events.clone()
}

fn says(name: &str, text: &str) -> Event {
    Event::new(name, Trigger::RoundStart, vec![Does::Message { to: Audience::All, text: text.into() }])
}

#[test]
fn with_no_script_the_pane_starts_one_then_an_event_and_its_trigger_is_picked() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("event-hand-start");
    let mut app = level(&t);
    let mut h = window(&mut app, WorldTool::Event);
    assert!(h.scene.find("tools-world>##event-put-area").is_ok());
    assert!(h.scene.find("tools-world>###event-try").is_ok());
    // The list's own tries the picked event: with none it does nothing.
    click(&mut h, &mut app, "pane-world-events>##events-try");
    assert!(app.events.selected.is_none());
    assert!(h.scene.find("pane-world-events>###events-none").is_err());
    click(&mut h, &mut app, "pane-world-event>###event-none");
    assert_eq!(app.events_now().reading, Reading::Ready);
    click(&mut h, &mut app, "pane-world-event>###event-first");
    assert_eq!((events(&mut app).len(), app.events.selected), (1, Some(0)));

    click(&mut h, &mut app, "pane-world-event>###event-happens");
    click(&mut h, &mut app, "###menu-event-kind-0");
    assert_eq!(events(&mut app)[0].when, Trigger::Enters { area: "yard".into(), who: Who::Players });
    // Its own rows come with it, and its row in the list says it.
    assert!(h.scene.find("pane-world-event>###event-area").is_ok());
    assert!(h.scene.find("pane-world-events>###event-0").is_ok());
    let row = |id: &str| h.scene.find(&format!("pane-world-event>###{id}")).unwrap().0[1];
    let when = [
        "event-name-name", "event-happens-name", "event-area-name", "event-who-name",
        "event-after-name", "event-often-name", "event-if", "event-do",
    ];
    assert!(when.windows(2).all(|pair| row(pair[0]) < row(pair[1])));
}

#[test]
fn a_name_typed_under_the_list_is_an_event_and_a_press_picks_its_row() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("event-hand-list");
    let mut app = level(&t);
    app.event_apply(EventAction::Start).unwrap();
    let mut h = window(&mut app, WorldTool::Event);
    for name in ["ambush", "reward"] {
        click(&mut h, &mut app, "pane-world-events>##event-new");
        h.step(&mut app, &Step::Type(name.into())).unwrap();
        h.step(&mut app, &Step::Key(Key::Enter, 1)).unwrap();
        h.step(&mut app, &Step::Wait(3)).unwrap();
    }
    let names: Vec<String> = events(&mut app).into_iter().map(|e| e.name).collect();
    assert_eq!(names, ["ambush", "reward"]);
    assert_eq!(app.events.selected, Some(1));
    click(&mut h, &mut app, "pane-world-level>###level-event-0");
    assert_eq!(app.events.selected, Some(0));
    click(&mut h, &mut app, "pane-world-events>###event-1");
    assert_eq!(app.events.selected, Some(1));
    click(&mut h, &mut app, "pane-world-events>##events-delete");
    assert_eq!(events(&mut app).len(), 1);
}

#[test]
fn a_refused_event_rename_keeps_the_draft_for_correction() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("event-hand-rename");
    let mut app = level(&t);
    app.event_apply(EventAction::Start).unwrap();
    for name in ["ambush", "reward"] {
        app.event_apply(EventAction::Add { name: None, event: Some(Box::new(says(name, "hi"))) }).unwrap();
    }
    let mut h = window(&mut app, WorldTool::Event);
    click(&mut h, &mut app, "pane-world-events>###event-0");
    let draft = "pane-world-events>##event-rename-field";
    for step in [
        Step::Key(Key::F2, 1),
        Step::Wait(2),
        Step::Key(Key::End, 1),
        Step::Key(Key::Backspace, "ambush".len()),
        Step::Key(Key::Enter, 1),
    ] {
        h.step(&mut app, &step).unwrap();
    }
    assert_eq!(events(&mut app)[0].name, "ambush");
    assert!(h.scene.find(draft).is_ok(), "blank names leave the editor open");
    for step in [Step::Type("reward".into()), Step::Key(Key::Enter, 1)] {
        h.step(&mut app, &step).unwrap();
    }
    assert_eq!(events(&mut app)[0].name, "ambush");
    assert!(h.scene.find(draft).is_ok(), "taken names leave the editor open");
    // The field that is refused has focus again on the next frame.
    for step in [Step::Wait(3), Step::Key(Key::End, 1), Step::Type("s".into()), Step::Key(Key::Enter, 1)] {
        h.step(&mut app, &step).unwrap();
    }
    assert_eq!(events(&mut app)[0].name, "rewards");
    assert_eq!(events(&mut app)[1].name, "reward");
}

#[test]
fn what_it_does_is_picked_added_and_taken_out() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("event-hand-do");
    let mut app = level(&t);
    app.event_apply(EventAction::Start).unwrap();
    app.event_apply(EventAction::Add { name: None, event: Some(Box::new(says("hello", "hi"))) }).unwrap();
    let mut h = window(&mut app, WorldTool::Event);
    click(&mut h, &mut app, "pane-world-event>##event-do-add");
    // Title.
    click(&mut h, &mut app, "###menu-event-kind-9");
    assert_eq!(events(&mut app)[0].actions[1], Does::Title { text: "hello".into() });
    assert_eq!(app.events.action, Some(1));
    assert!(h.scene.find("pane-world-event>##do-text").is_ok(), "the picked one shows its rows");
    click(&mut h, &mut app, "pane-world-event>##event-do-0-trail");
    assert_eq!(events(&mut app)[0].actions, [Does::Title { text: "hello".into() }]);
    assert_eq!(app.events.action, Some(0), "the same one stays picked");
}

#[test]
fn the_status_says_what_a_press_does_and_what_is_wrong() {
    let t = Temp::new("event-hand-status");
    let mut app = level(&t);
    let mut hand = Events::default();
    hand.read(&mut app);
    assert!(hand.status(&app).hint.contains("start a script"));
    app.event_apply(EventAction::Start).unwrap();
    app.event_apply(EventAction::Add { name: None, event: Some(Box::new(says("hello", "hi"))) }).unwrap();
    app.event_apply(EventAction::Here).unwrap_err();
    app.session.select_volume(Some(0));
    app.event_apply(EventAction::Here).unwrap();
    hand.read(&mut app);
    let status = hand.status(&app);
    assert!(status.hint.contains("draw an area"));
    assert_eq!(status.cells.iter().map(|c| c.words.as_str()).collect::<Vec<_>>(), ["1 event"]);
    assert_eq!(hand.facts(&app), Some(("hello".into(), "a player enters yard".into())));
    app.dispatch(Action::NameVolume { index: 0, name: None });
    hand.read(&mut app);
    assert_eq!(hand.status(&app).cells[0].words, "1 event has a problem");
    app.event_apply(EventAction::Aim(Put::Place)).unwrap();
    assert!(hand.status(&app).hint.contains("under Do first"));
    app.event_apply(EventAction::Pick(Some(0))).unwrap();
    assert!(hand.status(&app).hint.contains("Message"));
}

#[test]
fn the_event_status_includes_the_chosen_bsp_and_level_wide_events() {
    use scenario_edit::encounters::{Target, Val};

    let t = Temp::new("event-bsp-count");
    let map = t.0.join("squads.map");
    std::fs::write(&map, fixture::fixture_with_encounters_at_end()).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.session.build_scenes = false;
    app.dispatch(Action::OpenSource(map));
    app.encounter_apply(crate::app::EncounterAction::Set {
        target: Target::Zone(0),
        fields: vec![("manual_bsp".into(), Val::Int(0))],
    }).unwrap();
    app.event_apply(EventAction::Start).unwrap();
    for event in [
        says("welcome", "Hi"),
        Event::new("reward", Trigger::SquadDown { squad: "grunts".into() }, vec![Does::Checkpoint]),
    ] {
        app.event_apply(EventAction::Add { name: None, event: Some(Box::new(event)) }).unwrap();
    }
    let mut hand = Events::default();
    let now = hand.read(&mut app);
    let count = |app: &App| hand.status(app).cells.into_iter().find(|c| c.id == "event-count").unwrap().words;
    app.areas.rendered.current = Some(0);
    assert_eq!(count(&app), "2 events");
    app.areas.rendered.current = Some(1);
    assert_eq!(count(&app), "1 of 2 events");
    assert_eq!(scope::here(&app, &now.list.events), [0]);
}
