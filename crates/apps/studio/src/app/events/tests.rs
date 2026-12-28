//! The events of an invented level whose trigger volume is named `yard`.
use ::rules::events::{Action as Does, Audience, Condition, Door, Event, Placing, Repeat, Ticks, Trigger, Who};
use agent_proto::rules::{ReloadResult, Reloaded};
use scenario_edit::encounters::{Target, Val};
use scenario_edit::{BlockKind, Command, Value, fixture};

use super::*;
use crate::app::encounters::EncounterAction;
use crate::app::level_file::tests::{Temp as LevelTemp, said};
use crate::app::shell_tests::Temp;
use crate::app::{Action, ToolKind};

fn app(t: &Temp) -> App {
    app_on(t, fixture::fixture_with_named_volumes())
}

fn app_on(t: &Temp, bytes: Vec<u8>) -> App {
    let map = t.0.join("arena.map");
    std::fs::write(&map, bytes).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.session.build_scenes = false;
    app.dispatch(Action::OpenSource(map));
    assert!(app.session.is_open());
    app
}

/// With a script started.
fn started(t: &Temp) -> App {
    let mut app = app(t);
    app.event_apply(EventAction::Start).unwrap();
    app
}

fn started_on(t: &Temp, bytes: Vec<u8>) -> App {
    let mut app = app_on(t, bytes);
    app.event_apply(EventAction::Start).unwrap();
    app
}

fn says(text: &str) -> Does {
    Does::Message { to: Audience::All, text: text.into() }
}

fn enters(name: &str) -> Event {
    Event::new(name, Trigger::Enters { area: "yard".into(), who: Who::Players }, vec![says("in")])
}

fn add(app: &mut App, event: Event) -> usize {
    app.event_apply(EventAction::Add { name: None, event: Some(Box::new(event)) }).unwrap().unwrap()
}

fn names(app: &mut App) -> Vec<String> {
    app.events_now().list.events.iter().map(|e| e.name.clone()).collect()
}

fn paired(app: &mut App) {
    app.pairing.published = Some(serde_json::json!({"state": "connected", "socket": "/tmp/none.sock"}));
}

#[test]
fn a_level_with_no_script_says_so_and_starts_one() {
    let t = Temp::new("events-start");
    let mut app = app(&t);
    assert_eq!(app.events_now().reading, Reading::NoScript);
    let add = EventAction::Add { name: None, event: None };
    let why = app.event_apply(add.clone()).unwrap_err();
    assert!(why.message().contains("Start a script"), "{}", why.message());
    assert_eq!(app.events.refused.as_deref(), Some(why.message()));

    let front = app.front_doc();
    app.event_apply(EventAction::Start).unwrap();
    assert_eq!(app.front_doc(), front, "the level stays in front");
    assert!(!app.rules.show && !app.rules.dirty());
    assert!(app.rules.text.starts_with("rules \"arena\" 1\n"), "{}", app.rules.text);
    assert_eq!(app.events_now().reading, Reading::Ready);
    app.event_apply(add).unwrap();
    assert_eq!(names(&mut app), ["event_1"]);
    assert!(app.events_now().findings.is_empty());
    assert!(app.event_apply(EventAction::Start).is_err(), "there is a script");
}

#[test]
fn a_script_that_plays_a_built_in_game_holds_none() {
    let t = Temp::new("events-uses");
    let mut app = started(&t);
    app.rules.set_text("rules \"Mine\" 1\ntype slayer\nuses slayer\n".into());
    assert_eq!(app.events_now().reading, Reading::BuiltIn("slayer".into()));
    assert!(app.event_apply(EventAction::Add { name: None, event: None }).is_err());
    // It has edits nobody saved, so the script is asked about first.
    assert!(app.event_apply(EventAction::Start).unwrap_err().message().contains("unsaved"));
    assert_eq!(app.rules.replacing, Some(Replacement::Named("arena".into())));
}

#[test]
fn the_list_and_the_script_are_one() {
    let t = Temp::new("events-one");
    let mut app = started(&t);
    let i = add(&mut app, enters("ambush"));
    assert_eq!((i, app.events.selected), (0, Some(0)));
    assert!(app.rules.text.contains("on enter(yard"), "{}", app.rules.text);
    assert!(app.rules.dirty(), "Save has something to write");
    // An edit of the text is in the list.
    let text = app.rules.text.replace("\"in\"", "\"inside\"");
    app.rules.set_text(text);
    assert_eq!(app.events_now().list.events[0].actions, [says("inside")]);
    // One the list cannot show is said, and nothing is written over it.
    let broken = app.rules.text.replace("// ---- end of events ----", "");
    app.rules.set_text(broken.clone());
    assert_eq!(app.events_now().reading, Reading::Unread);
    assert!(!app.events_now().findings.is_empty());
    assert!(app.event_apply(EventAction::Remove(0)).is_err());
    assert_eq!(app.rules.text, broken);
}

#[test]
fn an_edit_the_script_cannot_hold_changes_nothing() {
    let t = Temp::new("events-refused");
    let mut app = started(&t);
    add(&mut app, enters("ambush"));
    let before = app.rules.text.clone();
    let door = Does::Door { door: "gate".into(), to: Door::Open };
    let to = Box::new(Event { actions: vec![door], ..enters("ambush") });
    let why = app.event_apply(EventAction::Set { event: 0, to }).unwrap_err();
    assert!(why.message().contains("nothing named \"gate\""), "{}", why.message());
    assert_eq!(app.rules.text, before);
    // It is not an undo step either: Undo takes the event itself.
    app.dispatch(Action::UndoIn(ToolKind::Scenario));
    assert!(names(&mut app).is_empty());
    assert!(matches!(app.event_apply(EventAction::Remove(3)), Err(Refusal::Params(_))));
}

#[test]
fn a_new_name_is_taken_by_the_events_that_ask_about_it() {
    let t = Temp::new("events-rename");
    let mut app = started(&t);
    add(&mut app, enters("ambush"));
    let asks = vec![Condition::Happened { event: "ambush".into() }];
    add(&mut app, Event { conditions: asks, ..enters("reward") });
    let to = Box::new(enters("trap"));
    app.event_apply(EventAction::Set { event: 0, to }).unwrap();
    let now = app.events_now();
    assert_eq!(now.list.events[1].conditions, [Condition::Happened { event: "trap".into() }]);
    // One that is asked about stays, and the reason names who asks.
    let why = app.event_apply(EventAction::Remove(0)).unwrap_err();
    assert!(why.message().contains("reward"), "{}", why.message());
    app.event_apply(EventAction::Duplicate(1)).unwrap();
    assert_eq!(names(&mut app), ["trap", "reward", "reward_2"]);
    app.event_apply(EventAction::Move { from: 2, to: 0 }).unwrap();
    assert_eq!(names(&mut app), ["reward_2", "trap", "reward"]);
    assert_eq!(app.events.selected, Some(0));
}

#[test]
fn an_event_starts_another_and_is_tried_with_it() {
    let t = Temp::new("events-start");
    let mut app = started(&t);
    let now = app.events_now();
    assert_eq!(make::action(18, 0, &now), Err(make::NONE_STARTS.to_owned()));
    let mut first = enters("ambush");
    add(&mut app, first.clone());
    let told = vec![Does::Message { to: Audience::All, text: "Well done".into() }];
    let asks = vec![Condition::Chance { percent: 1 }];
    add(&mut app, Event { conditions: asks, ..Event::new("reward", Trigger::Started, told) });
    let start = make::action(18, 0, &app.events_now()).unwrap();
    assert_eq!(start, Does::Start { event: "reward".into(), after: Ticks(0) });
    first.actions.extend([make::action(19, 0, &app.events_now()).unwrap(), start]);
    app.event_apply(EventAction::Set { event: 0, to: Box::new(first) }).unwrap();
    assert!(app.events_now().findings.is_empty(), "{:?}", app.events_now().findings);

    // The one it starts goes with it, whatever its conditions, and what the
    // open script has stays.
    let (source, by_itself) = alone(&app.events_now(), 0).unwrap();
    let list = read(&source).unwrap().list;
    let tried: Vec<(&str, usize)> = list.events.iter().map(|e| (e.name.as_str(), e.conditions.len())).collect();
    assert_eq!((tried, by_itself), (vec![("ambush", 0), ("reward", 0)], None));
    // A new name is taken by the one that starts it, and one that is
    // started stays.
    let to = Box::new(Event { name: "prize".into(), ..app.events_now().list.events[1].clone() });
    app.event_apply(EventAction::Set { event: 1, to }).unwrap();
    let starts = Does::Start { event: "prize".into(), after: Ticks(0) };
    assert_eq!(app.events_now().list.events[0].actions.last(), Some(&starts));
    assert!(app.event_apply(EventAction::Remove(1)).unwrap_err().message().contains("ambush"));
}

#[test]
fn a_drag_is_one_step_and_the_map_undoes_events_in_the_order_made() {
    let t = Temp::new("events-undo");
    let mut app = started(&t);
    let flag = |app: &App| {
        app.session.scenario().unwrap().get(BlockKind::NetgameFlags, 0, "position").unwrap().as_vec3().unwrap()[0]
    };
    let was = flag(&app);
    add(&mut app, enters("ambush"));
    let to = Value::Vec3([10.0, 3.0, 3.0]);
    app.session.apply(Command::set(BlockKind::NetgameFlags, 0, "position", to)).unwrap();
    for ticks in [30, 60, 90] {
        let to = Box::new(Event { delay: Ticks(ticks), ..enters("ambush") });
        app.event_apply(EventAction::Gesture { event: 0, to }).unwrap();
        assert_eq!(app.events_now().list.events[0].delay, Ticks(ticks));
    }
    app.event_apply(EventAction::EndGesture).unwrap();

    app.dispatch(Action::UndoIn(ToolKind::Scenario));
    assert_eq!(app.events_now().list.events[0].delay, Ticks(0), "the whole drag");
    assert_eq!(flag(&app), 10.0);
    app.dispatch(Action::UndoIn(ToolKind::Scenario));
    assert_eq!((flag(&app), names(&mut app).len()), (was, 1));
    app.dispatch(Action::UndoIn(ToolKind::Scenario));
    assert!(names(&mut app).is_empty());
    assert_eq!(app.events.selected, None);
    for _ in 0..3 {
        app.dispatch(Action::RedoIn(ToolKind::Scenario));
    }
    assert_eq!((flag(&app), app.events_now().list.events[0].delay), (10.0, Ticks(90)));

    // A script changed by hand since keeps what was typed.
    let typed = format!("// mine\n{}", app.rules.text);
    app.rules.set_text(typed.clone());
    app.dispatch(Action::UndoIn(ToolKind::Scenario));
    assert_eq!((flag(&app), app.rules.text == typed), (was, true));
}

#[test]
fn a_name_the_level_loses_is_a_problem_and_the_event_can_still_be_edited() {
    let t = Temp::new("events-lost");
    let mut app = started(&t);
    add(&mut app, enters("ambush"));
    app.dispatch(Action::NameVolume { index: 0, name: None });
    let now = app.events_now();
    assert!(!now.names(make::Take::Area).contains(&"yard".to_owned()));
    assert!(now.problems(0).any(|f| f.problem.to_string().contains("yard")), "{:?}", now.findings);
    let to = Box::new(Event { delay: Ticks::seconds(2), ..enters("ambush") });
    app.event_apply(EventAction::Set { event: 0, to }).unwrap();
    assert_eq!(app.events_now().list.events[0].delay, Ticks::seconds(2));
}

#[test]
fn an_event_is_tried_alone_and_the_script_put_back() {
    let t = Temp::new("events-try");
    let mut app = started(&t);
    let never = vec![Condition::Chance { percent: 1 }];
    add(&mut app, Event { conditions: never, delay: Ticks(300), ..enters("ambush") });
    let told = Does::Message { to: Audience::Player, text: "you".into() };
    add(&mut app, Event { repeat: Repeat::Always, actions: vec![told], ..enters("greeting") });
    let text = app.rules.text.clone();
    assert!(app.event_apply(EventAction::Try(0)).is_err(), "no game is paired");
    assert!(app.rules.outbox.is_none());

    paired(&mut app);
    app.event_apply(EventAction::Try(0)).unwrap();
    assert_eq!(app.rules.text, text, "the script open here is as it was");
    assert_eq!(app.rules.outbox.as_ref().unwrap()["mode"], "restart");
    let tried = app.events_tried().unwrap().clone();
    assert_eq!((tried.name.as_str(), &tried.waits), ("ambush", &None));
    // One that speaks to who set it off waits for somebody to.
    app.event_apply(EventAction::Try(1)).unwrap();
    assert_eq!(app.events_tried().unwrap().waits.as_deref(), Some("a player enters yard"));

    let done = |hash: &str| {
        ReloadState::Done(ReloadResult { hash: hash.into(), mode: Reloaded::Restarted, reasons: vec![], tick: 1 })
    };
    let hash = app.events_tried().unwrap().hash.clone();
    app.rules.reload = done(&hash);
    assert!(app.events_tried().is_some(), "the game plays it");
    app.rules.reload = done("another");
    assert!(app.events_tried().is_none(), "a reload since took its place");
    app.event_apply(EventAction::Try(0)).unwrap();
    app.event_apply(EventAction::PutBack).unwrap();
    assert!(app.events_tried().is_none() && app.rules.outbox.is_some());
}

#[test]
fn every_new_row_can_be_written_or_says_what_is_missing() {
    let t = Temp::new("events-rows");
    let mut app = started(&t);
    let i = app.event_apply(EventAction::Add { name: Some("one".into()), event: None }).unwrap().unwrap();
    add(&mut app, enters("two"));
    let now = app.events_now();
    let base = now.list.events[i].clone();
    let mut held = 0;
    let mut try_one = |event: Event| {
        app.event_apply(EventAction::Set { event: i, to: Box::new(event) }).unwrap();
        let found = app.events_now().findings.clone();
        assert!(found.is_empty(), "{found:?}");
        held += 1;
    };
    for kind in 0..make::TRIGGERS.len() {
        match make::trigger(kind, &base.when, &now) {
            Ok(when) => {
                assert_eq!(make::trigger_kind(&when), kind);
                try_one(Event { when, ..base.clone() });
            }
            Err(why) => assert!(!why.is_empty()),
        }
    }
    for kind in 0..make::CONDITIONS.len() {
        match make::condition(kind, i, &now) {
            Ok(c) => {
                assert_eq!(make::condition_kind(&c), kind);
                try_one(Event { conditions: vec![c], ..base.clone() });
            }
            Err(why) => assert!(!why.is_empty()),
        }
    }
    for kind in 0..make::ACTIONS.len() {
        match make::action(kind, i, &now) {
            Ok(a) => {
                assert_eq!(make::action_kind(&a), kind);
                try_one(Event { actions: vec![a], ..base.clone() });
            }
            Err(why) => assert!(!why.is_empty()),
        }
    }
    // The level has a named area and nothing to spawn or open.
    assert!(held >= 14, "{held}");
    assert!(make::action(5, i, &now).unwrap_err().contains("Firefight"));
}

#[test]
fn a_press_on_the_level_goes_into_the_event() {
    let t = Temp::new("events-here");
    let mut app = started(&t);
    assert!(app.event_apply(EventAction::Here).is_err(), "nothing is picked in the level");
    // With no event picked it makes one.
    app.session.select_volume(Some(0));
    assert_eq!(app.event_apply(EventAction::Here).unwrap(), Some(0));
    let when = |app: &mut App| app.events_now().list.events[0].when.clone();
    assert_eq!(when(&mut app), Trigger::Enters { area: "yard".into(), who: Who::Players });
    // An area nobody named takes the event's name, so the script finds it.
    app.session.select_volume(Some(1));
    app.event_apply(EventAction::Here).unwrap();
    assert_eq!(when(&mut app), Trigger::Enters { area: "event_1_area".into(), who: Who::Players });
    assert!(app.events_now().findings.is_empty(), "{:?}", app.events_now().findings);
    // The one who leaves it stays the one who sets it off.
    let left = Trigger::Leaves { area: "event_1_area".into(), who: Who::Team(1) };
    let to = Box::new(Event { when: left, ..app.events_now().list.events[0].clone() });
    app.event_apply(EventAction::Set { event: 0, to }).unwrap();
    app.session.select_volume(Some(0));
    app.event_apply(EventAction::Here).unwrap();
    assert_eq!(when(&mut app), Trigger::Leaves { area: "yard".into(), who: Who::Team(1) });

    // An area opens nowhere, and the event stays as it is.
    let before = app.rules.text.clone();
    app.event_apply(EventAction::Aim(make::Put::Door)).unwrap();
    let why = app.event_apply(EventAction::Here).unwrap_err();
    assert!(why.message().contains("an area, and this takes an object"), "{}", why.message());
    app.event_apply(EventAction::Aim(make::Put::Place)).unwrap();
    assert!(app.event_apply(EventAction::Here).unwrap_err().message().contains("has a place"));
    app.event_apply(EventAction::Aim(make::Put::Squad)).unwrap();
    assert!(app.event_apply(EventAction::Here).unwrap_err().message().contains("Firefight"));
    assert_eq!(app.rules.text, before);
}

#[test]
fn an_event_knows_how_it_was_when_the_script_was_saved() {
    let t = Temp::new("events-saved");
    let mut app = started(&t);
    let i = add(&mut app, enters("ambush"));
    let now = app.events_now();
    assert_eq!(app.event_saved(&now, i), None, "the file has no events yet");
    app.rules.mark_saved(std::path::Path::new("arena.rules"));
    app.event_apply(EventAction::Set { event: i, to: Box::new(Event { delay: Ticks(90), ..enters("ambush") }) }).unwrap();
    let now = app.events_now();
    assert_eq!(app.event_saved(&now, i), Some(enters("ambush")));
    // Under another name it is the one in its place.
    app.event_apply(EventAction::Set { event: i, to: Box::new(enters("trap")) }).unwrap();
    let now = app.events_now();
    assert_eq!(app.event_saved(&now, i), Some(enters("ambush")));
}

#[test]
fn an_event_says_what_a_match_makes_of_it() {
    assert!(words::in_a_match(&enters("plain")).is_empty());
    let kept = Event { actions: vec![Does::Checkpoint], ..enters("kept") };
    assert_eq!(words::in_a_match(&kept).len(), 1);
    let gone = Event { actions: vec![Does::Remove { what: "ff_slot_03".into() }], ..enters("gone") };
    assert!(words::in_a_match(&gone)[0].contains("Firefight"));
    let out = Does::SpawnSquad { squad: "hall_elites".into(), order: None };
    let own = Event { actions: vec![out], ..Event::new("own", Trigger::SquadDown { squad: "hall_grunts".into() }, vec![]) };
    let notes = words::in_a_match(&own);
    assert!(notes.len() == 1 && notes[0].contains("Normal count"), "{notes:?}");
}

/// The squads `grunts` and `elites` of the invented level, with the order
/// `advance`, and no Firefight kit.
#[test]
fn an_event_brings_out_the_levels_own_squads() {
    let t = Temp::new("events-own-squads");
    let mut app = started_on(&t, fixture::fixture_with_encounters_at_end());
    let i = add(&mut app, Event::new("ambush", Trigger::RoundStart, vec![says("in")]));
    let now = app.events_now();
    assert_eq!(now.names(make::Take::Squad), ["elites", "grunts"]);
    assert!(now.names(make::Take::Slot).is_empty());
    assert_eq!(now.level.names.orders(), ["advance"]);
    let out = Does::SpawnSquad { squad: "elites".into(), order: None };
    assert_eq!(make::action(5, i, &now).unwrap(), out);
    assert!(make::action(6, i, &now).unwrap_err().contains("Firefight"), "a drop ship brings the kit's");
    assert_eq!(make::action(7, i, &now).unwrap(), Does::Order { squad: "elites".into(), order: "advance".into() });

    // The next one is the squad nothing spawns yet.
    let spawn = Does::SpawnSquad { squad: "elites".into(), order: Some("advance".into()) };
    let to = Box::new(Event::new("ambush", Trigger::RoundStart, vec![spawn.clone()]));
    app.event_apply(EventAction::Set { event: i, to }).unwrap();
    let now = app.events_now();
    assert!(now.findings.is_empty(), "{:?}", now.findings);
    assert_eq!(make::action(5, i, &now).unwrap(), Does::SpawnSquad { squad: "grunts".into(), order: None });

    // A squad that is pressed comes out, or goes by the order that is picked.
    app.event_apply(EventAction::Aim(make::Put::Squad)).unwrap();
    app.event_apply(EventAction::Squad(0)).unwrap();
    let told = Does::Order { squad: "elites".into(), order: "advance".into() };
    let does = vec![spawn, Does::SpawnSquad { squad: "grunts".into(), order: None }, told];
    let to = Box::new(Event { actions: does.clone(), ..app.events_now().list.events[i].clone() });
    assert_eq!(app.events_now().list.events[i].actions, does[..2]);
    app.event_apply(EventAction::Set { event: i, to }).unwrap();
    app.event_apply(EventAction::Pick(Some(2))).unwrap();
    app.event_apply(EventAction::Squad(0)).unwrap();
    let last = app.events_now().list.events[i].actions.last().cloned();
    assert_eq!(last, Some(Does::Order { squad: "grunts".into(), order: "advance".into() }));
    assert!(app.event_apply(EventAction::Squad(9)).is_err());

    // An order the level lacks is refused. One it loses is a problem, and
    // the event can still be edited.
    let of = |order: &str| {
        let told = Does::Order { squad: "grunts".into(), order: order.into() };
        Box::new(Event::new("ambush", Trigger::RoundStart, vec![told]))
    };
    let why = app.event_apply(EventAction::Set { event: i, to: of("retreat") }).unwrap_err();
    assert!(why.message().contains("retreat"), "{}", why.message());
    app.event_apply(EventAction::Set { event: i, to: of("advance") }).unwrap();
    app.rules.set_text(app.rules.text.replace("\"advance\"", "\"retreat\""));
    assert!(app.events_now().problems(i).any(|f| f.problem.to_string().contains("retreat")));
    let to = Box::new(Event { delay: Ticks(60), ..*of("retreat") });
    app.event_apply(EventAction::Set { event: i, to }).unwrap();
}

/// Picked from the whole list, a squad brings its own kind of spawn.
#[test]
fn a_spawn_goes_by_the_kind_of_its_squad() {
    let t = Temp::new("events-settle");
    let mut bytes = fixture::fixture_with_encounters_at_end();
    // The kit's fourth slot in the place of `grunts`.
    let at = bytes.windows(7).position(|w| w == b"grunts\0").unwrap();
    bytes[at..at + 10].copy_from_slice(b"ff_slot_03");
    let mut app = started_on(&t, bytes);
    let i = add(&mut app, Event::new("ambush", Trigger::RoundStart, vec![says("in")]));
    let now = app.events_now();
    let kit = Placing { squad: "ff_slot_03".into(), class: "elite".into(), count: 2, at: "nm".into() };
    let mut does = Does::Spawn { squads: vec![Placing { squad: "elites".into(), ..kit.clone() }] };
    make::settle(&mut does, i, &now);
    assert_eq!(does, Does::SpawnSquad { squad: "elites".into(), order: None });
    if let Does::SpawnSquad { squad, .. } = &mut does {
        *squad = kit.squad.clone();
    }
    make::settle(&mut does, i, &now);
    let Does::Spawn { squads } = &does else { panic!("{does:?}") };
    assert_eq!(squads[0].squad, kit.squad);
    // Two at once are the kit's, and stay.
    let mut wave = Does::Spawn { squads: vec![kit.clone(), kit] };
    let was = wave.clone();
    make::settle(&mut wave, i, &now);
    assert_eq!(wave, was);
}

#[test]
fn the_script_shows_the_picked_event() {
    let t = Temp::new("events-line");
    let mut app = started(&t);
    add(&mut app, enters("ambush"));
    add(&mut app, enters("reward"));
    app.event_apply(EventAction::Select(Some(0))).unwrap();
    let at = |app: &App| app.rules.want_cursor.map(|at| app.rules.text[at..].lines().next().unwrap().to_owned());
    app.event_apply(EventAction::View(EventsView::Script)).unwrap();
    assert!(at(&app).unwrap().contains("ambush"));
    app.event_apply(EventAction::Select(Some(1))).unwrap();
    assert!(at(&app).unwrap().contains("reward"));
}

#[test]
fn the_levels_save_keeps_its_events_and_they_open_with_it() {
    let t = LevelTemp::with("events-kept", &fixture::fixture_with_named_volumes());
    let mut app = t.open();
    app.event_apply(EventAction::Start).unwrap();
    assert!(!app.events_unsaved() && !app.doc_dirty(Doc::Map));
    add(&mut app, enters("ambush"));
    assert!(app.events_unsaved() && app.doc_dirty(Doc::Map), "the level's tab says there is something to save");

    app.dispatch(Action::Save);
    let words = said(&app);
    assert!(words.contains("the events (example.rules)"), "{words}");
    assert!(!words.contains("no edits to save"), "{words}");
    assert!(!app.events_unsaved() && !app.rules.dirty() && !app.doc_dirty(Doc::Map));
    let file = t.package("mine").join("rules/example.rules");
    assert_eq!(app.rules.path.as_deref(), Some(file.as_path()));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), app.rules.text);

    // The next visit has them with the level, which stays in front.
    let mut app = t.open();
    assert_eq!(names(&mut app), ["ambush"]);
    assert_eq!(app.rules.path.as_deref(), Some(file.as_path()));
    assert!(app.front_doc() != Some(Doc::Rules) && !app.rules.show);
    // A second save has nothing of theirs to write.
    app.dispatch(Action::Save);
    assert!(!said(&app).contains("the events"), "{}", said(&app));
}

#[test]
fn starting_a_script_opens_the_one_the_level_has() {
    let t = LevelTemp::with("events-again", &fixture::fixture_with_named_volumes());
    let mut app = t.open();
    app.event_apply(EventAction::Start).unwrap();
    add(&mut app, enters("ambush"));
    app.dispatch(Action::Save);
    // Its tab was closed since.
    app.rules.opened = false;
    assert_eq!(app.events_now().reading, Reading::NoScript);
    app.event_apply(EventAction::Start).unwrap();
    assert_eq!(names(&mut app), ["ambush"]);
}

#[test]
fn events_that_cannot_be_written_are_named_and_kept() {
    let t = LevelTemp::with("events-held", &fixture::fixture_with_named_volumes());
    let mut app = t.open();
    app.event_apply(EventAction::Start).unwrap();
    add(&mut app, enters("ambush"));
    app.rules.conflict = Some("other".into());
    app.dispatch(Action::Save);
    let words = said(&app);
    assert!(words.contains("Not saved: the events in the script example"), "{words}");
    assert!(app.events_unsaved() && app.rules.show, "the script comes forward with its edits");
}

#[test]
fn what_was_typed_beside_the_events_is_not_the_levels_to_save() {
    let t = LevelTemp::with("events-beside", &fixture::fixture_with_named_volumes());
    let mut app = t.open();
    app.event_apply(EventAction::Start).unwrap();
    app.events_now();
    let text = format!("{}\n// a note\n", app.rules.text);
    app.rules.set_text(text);
    assert!(app.rules.dirty() && !app.events_unsaved());
}

#[test]
fn an_event_has_its_squads_counted_at_the_skill() {
    let t = Temp::new("events-skill");
    let mut app = started_on(&t, fixture::fixture_with_encounters_at_end());
    let squad = app.session.encounters().unwrap().now.squads.iter().position(|s| s.name() == "elites").unwrap();
    let fields = vec![("normal_count".to_owned(), Val::Int(3)), ("legendary_count".to_owned(), Val::Int(6))];
    app.encounter_apply(EncounterAction::Set { target: Target::Squad(squad), fields }).unwrap();
    let sends = Event::new("ambush", Trigger::RoundStart, vec![Does::SpawnSquad { squad: "elites".into(), order: None }]);
    add(&mut app, sends);
    let at = |app: &mut App, skill: Skill| {
        app.event_apply(EventAction::Skill(skill)).unwrap();
        app.event_squads()
    };
    assert_eq!(at(&mut app, Skill::Normal), [(squad, "elites".to_owned(), 3)]);
    assert_eq!(at(&mut app, Skill::Heroic), [(squad, "elites".to_owned(), 4)]);
    assert_eq!(at(&mut app, Skill::Legendary), [(squad, "elites".to_owned(), 6)]);
    // No event is picked: no squad is named.
    app.event_apply(EventAction::Select(None)).unwrap();
    assert!(app.event_squads().is_empty());
}
