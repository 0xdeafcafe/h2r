//! The list and the source say the same, the source plays, and a finding is
//! at the event it is about. Every fixture is invented.

use super::*;
use crate::fake::FakeGame;
use crate::vm::{Arg, Input, Vm};

const BASE: &str = "rules \"Arena\" 1\ntype slayer\n";

const GATE: u32 = 0x4001_0000;
const YARD: u32 = 0x4001_0001;
const CORE: u32 = 0x4001_0002;
/// A player's body.
const BODY: u32 = 0x4002_0000;
/// A squad of the level's own, named as a level may and a label may not.
const HALL: &str = "Hall elites #1";

fn level() -> BTreeMap<String, Thing> {
    let thing = |name: &str, kind: Kind, label: &str| (name.to_string(), Thing { kind, label: label.into() });
    BTreeMap::from([
        thing("Main gate", Kind::Machine, "main_gate"),
        thing("Lift", Kind::Machine, "lift"),
        thing("Core", Kind::Object, "core"),
        thing("Lever", Kind::Object, "lever"),
        thing("Yard", Kind::Area, "yard"),
        thing("Upper floor", Kind::Area, "upper"),
        thing("West door", Kind::SquadPlace, "west_door"),
        thing("Wardens", Kind::Squad(3), ""),
        thing(HALL, Kind::LevelSquad, ""),
    ])
}

fn list(events: Vec<Event>) -> EventList {
    EventList { events }
}

fn enters(area: &str, who: Who) -> Trigger {
    Trigger::Enters { area: area.into(), who }
}

fn message(text: &str) -> Action {
    Action::Message { to: Audience::All, text: text.into() }
}

fn door(to: Door) -> Action {
    Action::Door { door: "Main gate".into(), to }
}

fn placing(count: u32) -> Placing {
    Placing { squad: "Wardens".into(), class: "elite".into(), count, at: "West door".into() }
}

fn source(events: &EventList) -> String {
    match write(BASE, events, &level()) {
        Ok(w) => w.source,
        Err(f) => panic!("{}", shown(&f)),
    }
}

fn shown(findings: &[Finding]) -> String {
    findings.iter().map(|f| format!("{f}\n")).collect()
}

/// The list goes to source and back, twice, and nothing differs.
fn round_trips(events: &EventList) -> String {
    let src = source(events);
    let back = read(&src).unwrap_or_else(|f| panic!("{}\n{src}", shown(&f)));
    assert_eq!(back.list, *events, "{src}");
    assert_eq!(back.base, BASE, "{src}");
    assert_eq!(write(&back.base, &back.list, &level()).unwrap().source, src);
    src
}

fn errors(base: &str, events: &EventList) -> Vec<Finding> {
    check(base, events, &level())
}

fn compiles(events: &EventList) {
    let found = errors(BASE, events);
    assert!(found.is_empty(), "{}\n{}", shown(&found), source(events));
}

fn game(events: &EventList) -> (Vm, FakeGame) {
    let (ir, _) = build(BASE, events, &level()).unwrap_or_else(|f| panic!("{}\n{}", shown(&f), source(events)));
    let mut g = FakeGame::with_players(2);
    g.label("main_gate", GATE, 0, 1);
    g.label("yard", YARD, 0, 2);
    g.label("core", CORE, 0, 3);
    g.units.insert(BODY, 1);
    g.object_positions.insert(GATE, [0; 3]);
    g.level_squads = ir.level_squads().into_iter().map(str::to_owned).collect();
    let mut vm = Vm::new(ir, 0, 0).unwrap();
    vm.begin_tick(0);
    vm.fire(&mut g, Input::RoundStart);
    (vm, g)
}

fn step(vm: &mut Vm, g: &mut FakeGame, tick: u32) {
    vm.begin_tick(tick);
    vm.update(g);
}

fn steps(vm: &mut Vm, g: &mut FakeGame, from: u32, to: u32) {
    for tick in from..=to {
        step(vm, g, tick);
    }
}

fn said(g: &FakeGame) -> Vec<&str> {
    g.messages.iter().map(|m| m.line.as_str()).collect()
}

fn every_trigger() -> Vec<Trigger> {
    let area = || "Yard".to_string();
    vec![
        enters("Yard", Who::Players),
        enters("Yard", Who::Team(1)),
        enters("Yard", Who::Anything),
        enters("Yard", Who::Object("Lift".into())),
        Trigger::Leaves { area: area(), who: Who::Players },
        Trigger::Leaves { area: area(), who: Who::Team(0) },
        Trigger::Leaves { area: area(), who: Who::Anything },
        Trigger::Leaves { area: area(), who: Who::Object("Core".into()) },
        Trigger::SquadDown { squad: "Wardens".into() },
        Trigger::SquadBelow { squad: "Wardens".into(), count: 3 },
        Trigger::SquadDown { squad: HALL.into() },
        Trigger::SquadBelow { squad: HALL.into(), count: 2 },
        Trigger::Pressed { switch: "Lever".into(), team: None },
        Trigger::Pressed { switch: "Lever".into(), team: Some(1) },
        Trigger::Destroyed { object: "Core".into() },
        Trigger::Timer { after: Ticks::seconds(30) },
        Trigger::ObjectiveSet { text: "Take the base".into() },
        Trigger::RoundStart,
        Trigger::Started,
    ]
}

fn every_condition() -> Vec<Condition> {
    vec![
        Condition::SquadBelow { squad: "Wardens".into(), count: 4 },
        Condition::SquadAtLeast { squad: "Wardens".into(), count: 2 },
        Condition::SquadBelow { squad: HALL.into(), count: 3 },
        Condition::SquadAtLeast { squad: HALL.into(), count: 1 },
        Condition::PlayersIn { area: "Yard".into(), at_least: 2 },
        Condition::Standing { object: "Core".into() },
        Condition::Happened { event: "Setter".into() },
        Condition::NotHappened { event: "Setter".into() },
        Condition::Chance { percent: 40 },
        Condition::Script { test: "now() > 5s or count(players) > 1".into() },
    ]
}

/// Every action a script can hold with no player at hand.
fn every_action() -> Vec<Action> {
    vec![
        door(Door::Open),
        door(Door::Close),
        door(Door::Lock),
        door(Door::Unlock),
        Action::Move { object: "Core".into(), to: "Upper floor".into(), over: Ticks(45) },
        Action::Move { object: "Core".into(), to: "Lift".into(), over: Ticks(7) },
        Action::Door { door: "Core".into(), to: Door::Open },
        Action::GoTo { machine: "Lift".into(), percent: 0 },
        Action::GoTo { machine: "Lift".into(), percent: 75 },
        Action::Spawn { squads: vec![placing(3)] },
        Action::Spawn { squads: vec![placing(3), placing(1)] },
        Action::DropShip { squad: placing(4) },
        Action::StopMusic,
        message("The \"gate\" is open"),
        Action::Message { to: Audience::Team(1), text: "Hold on".into() },
        Action::Objective { team: Some(0), text: "Hold the yard".into() },
        Action::Objective { team: None, text: "Take the base".into() },
        Action::Remove { what: "Core".into() },
        Action::Remove { what: "Wardens".into() },
        Action::Remove { what: HALL.into() },
        Action::SpawnSquad { squad: HALL.into(), order: None },
        Action::SpawnSquad { squad: HALL.into(), order: Some("hold the \"hall\"".into()) },
        Action::Order { squad: HALL.into(), order: "hold_hall".into() },
        Action::Order { squad: "Wardens".into(), order: "hold_hall".into() },
        Action::Title { text: "The Silent \"Yard\"".into() },
        Action::Cinematic { name: "yard-falls_2".into() },
        Action::Checkpoint,
        Action::Damage { object: "Core".into(), percent: 50 },
        Action::TimeOfDay { hour: Decimal::from(19.5), pace: Decimal::from(-1.0) },
        Action::ResetTimeOfDay,
        Action::Wait { time: Ticks::seconds(2) },
        Action::Script { lines: "// mind the gap".into() },
        Action::Script { lines: "for each players one { score(one, 1) }".into() },
        Action::Script { lines: "if count(players) > 1 {\nmusic_stop()\n} else {\nreset_time_of_day()\n}".into() },
        // One line the list has a row for stays the script it was written as.
        Action::Script { lines: "music_stop()".into() },
    ]
}

/// The event the others ask about, which sets the objective they wait for.
fn setter() -> Event {
    let set = Action::Objective { team: None, text: "Take the base".into() };
    Event::new("Setter", Trigger::RoundStart, vec![set])
}

#[test]
fn every_trigger_goes_to_source_and_back_however_often_and_late() {
    for when in every_trigger() {
        for repeat in [Repeat::Always, Repeat::OnceARound, Repeat::Once] {
            for delay in [Ticks(0), Ticks(45), Ticks(7)] {
                for conditions in [vec![], every_condition()] {
                    let actions = vec![message("Go")];
                    let e = Event { name: "Main".into(), when: when.clone(), conditions, delay, repeat, actions };
                    let events = list(vec![setter(), e]);
                    round_trips(&events);
                    compiles(&events);
                }
            }
        }
    }
}

#[test]
fn every_action_goes_to_source_and_back() {
    for a in every_action() {
        for delay in [Ticks(0), Ticks::seconds(5)] {
            let mut e = Event::new("One", Trigger::RoundStart, vec![a.clone()]);
            e.delay = delay;
            let events = list(vec![e]);
            round_trips(&events);
            compiles(&events);
        }
    }
    let events = list(vec![Event::new("All", Trigger::RoundStart, every_action())]);
    round_trips(&events);
    compiles(&events);
}

/// Sounds need the map's tags to compile against nothing but their path's
/// shape, and a player's message needs a player.
#[test]
fn sounds_and_a_players_message_go_to_source_and_back() {
    let sound = |at: Option<&str>| Action::PlaySound { sound: "sound/bell".into(), at: at.map(str::to_string) };
    let mut e = Event::new(
        "Bell",
        enters("Yard", Who::Players),
        vec![
            Action::PlayMusic { track: "sound/theme".into() },
            sound(None),
            sound(Some("Core")),
            sound(Some("Upper floor")),
            Action::Message { to: Audience::Player, text: "You are in".into() },
            Action::Message { to: Audience::TheirTeam, text: "They are in".into() },
        ],
    );
    round_trips(&list(vec![e.clone()]));
    compiles(&list(vec![e.clone()]));
    e.delay = Ticks::seconds(2);
    e.repeat = Repeat::Once;
    round_trips(&list(vec![e.clone()]));
    compiles(&list(vec![e]));
}

/// A cinematic is one call with its script's name, and a name no script has
/// is refused at the action.
#[test]
fn a_cinematic_is_played_by_its_scripts_name() {
    let one = |name: &str| {
        let action = Action::Cinematic { name: name.into() };
        list(vec![Event::new("Gate falls", Trigger::RoundStart, vec![message("Look"), action])])
    };
    let events = one("gate_falls");
    let src = round_trips(&events);
    assert!(src.contains("play_cinematic(\"gate_falls\")\n") && src.contains("requires hud.message"), "{src}");
    compiles(&events);
    let (_, g) = game(&events);
    assert_eq!(g.calls_to("play_cinematic"), [&vec![Arg::Text("gate_falls".into())]]);
    for bad in ["", "two words", "1st"] {
        let found = errors(BASE, &one(bad));
        assert_eq!(found.len(), 1, "{bad:?}: {}", shown(&found));
        assert_eq!((found[0].event, found[0].part), (Some(0), Part::Action(1)), "{}", shown(&found));
    }
}

/// Every percent is a part of its own, a part between two is the script a
/// person wrote, and a title longer than the game's line holds is refused.
#[test]
fn damage_is_a_whole_percent_and_a_title_one_short_line() {
    for percent in 1..=100 {
        let hit = Action::Damage { object: "Core".into(), percent };
        round_trips(&list(vec![Event::new("Hit", Trigger::RoundStart, vec![hit])]));
    }
    let hit = Action::Damage { object: "Core".into(), percent: 50 };
    let src = round_trips(&list(vec![Event::new("Hit", Trigger::RoundStart, vec![hit])]));
    assert!(src.contains(", 0.5)"), "{src}");
    let back = read(&src.replace(", 0.5)", ", 0.505)")).unwrap().list;
    assert!(matches!(&back.events[0].actions[..], [Action::Script { lines }] if lines.contains("0.505")), "{back:?}");
    for (action, n) in [
        (Action::Title { text: "x".repeat(62) }, 0),
        (Action::Title { text: "x".repeat(63) }, 1),
        (Action::Damage { object: "Core".into(), percent: 0 }, 1),
        (Action::Damage { object: "Nothing".into(), percent: 10 }, 1),
        (Action::GoTo { machine: "Lift".into(), percent: 100 }, 0),
        (Action::GoTo { machine: "Lift".into(), percent: 101 }, 1),
        (Action::GoTo { machine: "Yard".into(), percent: 10 }, 1),
    ] {
        let found = errors(BASE, &list(vec![Event::new("One", Trigger::RoundStart, vec![action])]));
        assert_eq!(found.len(), n, "{}", shown(&found));
    }
}

/// Picking "move" gives a door or a lift its own way and the rest a place
/// to go, and the wrong one of the two is refused with the right one named.
#[test]
fn a_lift_goes_by_its_machine_and_a_crate_is_moved() {
    let one = |a: Action| list(vec![Event::new("One", Trigger::RoundStart, vec![a])]);
    let moving = |name: &str| Action::moving(name, "Upper floor", Ticks(30), &level());
    assert_eq!(moving("Lift"), Action::GoTo { machine: "Lift".into(), percent: 100 });
    assert_eq!(moving("Core"), Action::Move { object: "Core".into(), to: "Upper floor".into(), over: Ticks(30) });
    for name in ["Lift", "Core"] {
        compiles(&one(moving(name)));
    }
    let lift = Action::Move { object: "Lift".into(), to: "Upper floor".into(), over: Ticks(30) };
    assert_eq!(
        shown(&errors(BASE, &one(lift.clone()))),
        "event \"One\", action 1: \"Lift\" is a door or a lift, and it goes along its own way: use Go to and not Move\n"
    );
    // The same when another event has named the lift already.
    let events = list(vec![
        Event::new("First", Trigger::RoundStart, vec![moving("Lift")]),
        Event::new("Second", Trigger::RoundStart, vec![lift]),
    ]);
    let found = errors(BASE, &events);
    assert!(matches!(&found[..], [f] if f.event == Some(1) && f.problem == Problem::GoTo { name: "Lift".into() }));
    assert_eq!(
        shown(&errors(BASE, &one(Action::GoTo { machine: "Core".into(), percent: 10 }))),
        "event \"One\", action 1: \"Core\" is an object, and this takes a door or a lift\n"
    );
}

/// A script's own label for a lift is an object's, as the language has one
/// word for both.
#[test]
fn a_scripts_own_label_for_a_lift_is_used() {
    let base = format!("{BASE}label lifter: object = \"lift\"\n");
    let up = Action::GoTo { machine: "Lift".into(), percent: 100 };
    let events = list(vec![Event::new("Up", Trigger::RoundStart, vec![up])]);
    let src = write(&base, &events, &level()).unwrap_or_else(|f| panic!("{}", shown(&f))).source;
    assert!(src.contains("\n// machine lifter \"Lift\"\n"), "{src}");
    assert!(src.contains("    set_position(lifter, 1.0)\n"), "{src}");
    assert_eq!(read(&src).unwrap().list, events);
}

#[test]
fn a_list_is_the_same_saved_as_json() {
    let mut e = Event::new("All", enters("Yard", Who::Team(1)), every_action());
    e.conditions = every_condition();
    e.delay = Ticks(45);
    let events = list(vec![setter(), e]);
    let json = serde_json::to_string_pretty(&events).unwrap();
    assert!(json.contains("\"hour\": 19.5"), "{json}");
    assert_eq!(serde_json::from_str::<EventList>(&json).unwrap(), events);
}

#[test]
fn a_decimal_reads_back_as_the_number_it_was() {
    for raw in [0, 1, 32768, 65535, 65536, 65537, 19 * 65536 + 6554, -1, -65536, -98304] {
        let e = Event::new(
            "Sun",
            Trigger::RoundStart,
            vec![Action::TimeOfDay { hour: Decimal(raw.max(0)), pace: Decimal(raw) }],
        );
        round_trips(&list(vec![e]));
        assert_eq!(Decimal::from(f64::from(Decimal(raw))), Decimal(raw));
    }
}

#[test]
fn an_event_happens_once_once_a_round_or_each_time() {
    let event = |name: &str, repeat: Repeat| {
        let mut e = Event::new(name, enters("Yard", Who::Players), vec![message(name)]);
        e.repeat = repeat;
        e
    };
    let (mut vm, mut g) = game(&list(vec![
        event("once", Repeat::Once),
        event("round", Repeat::OnceARound),
        event("always", Repeat::Always),
    ]));
    let enter = Input::Enter { zone: YARD, object: BODY };
    vm.fire(&mut g, enter.clone());
    assert_eq!(said(&g), ["once", "round", "always"]);
    vm.fire(&mut g, enter.clone());
    assert_eq!(said(&g)[3..], ["always"]);
    vm.fire(&mut g, Input::RoundStart);
    vm.fire(&mut g, enter);
    assert_eq!(said(&g)[4..], ["round", "always"]);
}

#[test]
fn only_who_the_event_names_sets_it_off() {
    let event = |name: &str, who: Who| Event::new(name, enters("Yard", who), vec![message(name)]);
    let (mut vm, mut g) = game(&list(vec![
        event("player", Who::Players),
        event("red", Who::Team(0)),
        event("blue", Who::Team(1)),
        event("core", Who::Object("Core".into())),
        event("anything", Who::Anything),
    ]));
    vm.fire(&mut g, Input::Enter { zone: YARD, object: BODY });
    assert_eq!(said(&g), ["player", "red", "anything"]);
    vm.fire(&mut g, Input::Enter { zone: YARD, object: CORE });
    assert_eq!(said(&g)[3..], ["core", "anything"]);
}

#[test]
fn a_delay_waits_and_still_knows_the_player() {
    let mut e = Event::new(
        "Late",
        enters("Yard", Who::Players),
        vec![Action::Message { to: Audience::Player, text: "You".into() }],
    );
    e.delay = Ticks::seconds(1);
    let (mut vm, mut g) = game(&list(vec![e]));
    let enter = Input::Enter { zone: YARD, object: BODY };
    vm.fire(&mut g, enter.clone());
    steps(&mut vm, &mut g, 1, 10);
    // Not heard again while it waits.
    vm.fire(&mut g, enter);
    steps(&mut vm, &mut g, 11, 29);
    assert!(g.messages.is_empty());
    steps(&mut vm, &mut g, 30, 90);
    assert_eq!(said(&g), ["You"]);
    assert_eq!(g.messages[0].audience, crate::show::player(1));
}

/// What is under a wait comes that much later, to the player who set the
/// event off, and the event is not heard again before the last of it.
#[test]
fn what_is_under_a_wait_comes_later() {
    let you = |text: &str| Action::Message { to: Audience::Player, text: text.into() };
    let pause = |n: u32| Action::Wait { time: Ticks(n) };
    let actions = vec![you("One"), pause(10), message("Two"), pause(5), you("Three")];
    for repeat in [Repeat::Always, Repeat::OnceARound, Repeat::Once] {
        for delay in [Ticks(0), Ticks(20)] {
            let mut e = Event::new("Steps", enters("Yard", Who::Players), actions.clone());
            (e.repeat, e.delay) = (repeat, delay);
            let events = list(vec![e]);
            round_trips(&events);
            compiles(&events);
        }
    }
    let (mut vm, mut g) = game(&list(vec![Event::new("Steps", enters("Yard", Who::Players), actions)]));
    let enter = Input::Enter { zone: YARD, object: BODY };
    vm.fire(&mut g, enter.clone());
    steps(&mut vm, &mut g, 1, 9);
    assert_eq!(said(&g), ["One"]);
    vm.fire(&mut g, enter.clone());
    steps(&mut vm, &mut g, 10, 12);
    vm.fire(&mut g, enter.clone());
    assert_eq!(said(&g), ["One", "Two"]);
    steps(&mut vm, &mut g, 13, 40);
    assert_eq!(said(&g), ["One", "Two", "Three"]);
    assert_eq!(g.messages[2].audience, crate::show::player(1));
    vm.fire(&mut g, enter);
    assert_eq!(said(&g).len(), 4);
}

#[test]
fn an_event_starts_another_at_once_or_later() {
    let start = |event: &str, after: u32| Action::Start { event: event.into(), after: Ticks(after) };
    let waits = |name: &str, actions: Vec<Action>| Event::new(name, Trigger::Started, actions);
    let mut last = waits("Last", vec![message("Last")]);
    last.conditions = vec![Condition::Happened { event: "Next".into() }];
    let events = list(vec![
        Event::new("First", Trigger::RoundStart, vec![start("Next", 0), start("Last", 20)]),
        waits("Next", vec![message("Next"), start("Next", 50)]),
        last,
    ]);
    let src = round_trips(&events);
    assert!(src.contains("next_start = 1t\n") && src.contains("on timer(next_start) {"), "{src}");
    let forgets = src.find("on round_start { next_start = 0s }").unwrap();
    assert!(forgets < src.find("// event first").unwrap(), "{src}");
    compiles(&events);
    let (mut vm, mut g) = game(&events);
    assert!(g.messages.is_empty());
    steps(&mut vm, &mut g, 1, 19);
    assert_eq!(said(&g), ["Next"]);
    steps(&mut vm, &mut g, 20, 49);
    assert_eq!(said(&g), ["Next", "Last"]);
    steps(&mut vm, &mut g, 50, 60);
    assert_eq!(said(&g), ["Next", "Last", "Next"]);
}

#[test]
fn only_an_event_that_waits_for_it_is_started() {
    let one = |event: &str, after: u32| {
        let start = Action::Start { event: event.into(), after: Ticks(after) };
        let own = Event::new("Again", Trigger::Started, vec![start]);
        shown(&errors(BASE, &list(vec![own, Event::new("Round", Trigger::RoundStart, vec![message("Go")])])))
    };
    assert_eq!(one("Again", 30), "");
    assert!(one("Again", 0).contains("needs a time to wait"));
    assert!(one("Round", 0).contains("\"Round\" does not wait for another event to start it"));
    assert!(one("Nobody", 0).starts_with("event \"Again\", action 1: "));
    let never = Event::new("Never", Trigger::RoundStart, vec![Action::Wait { time: Ticks(0) }]);
    assert_eq!(errors(BASE, &list(vec![never])).len(), 1);
}

#[test]
fn a_timer_goes_off_once_or_again_and_again() {
    let event = |name: &str, repeat: Repeat| {
        let mut e = Event::new(name, Trigger::Timer { after: Ticks(10) }, vec![message(name)]);
        e.repeat = repeat;
        e
    };
    let (mut vm, mut g) = game(&list(vec![event("once", Repeat::Once), event("again", Repeat::Always)]));
    steps(&mut vm, &mut g, 1, 9);
    assert!(g.messages.is_empty());
    steps(&mut vm, &mut g, 10, 35);
    assert_eq!(said(&g).iter().filter(|m| **m == "once").count(), 1);
    assert_eq!(said(&g).iter().filter(|m| **m == "again").count(), 3);
}

#[test]
fn a_locked_door_stays_shut_until_it_is_unlocked() {
    let at = |name: &str, tick: u32, to: Door| {
        let mut e = Event::new(name, Trigger::Timer { after: Ticks(tick) }, vec![door(to)]);
        e.repeat = Repeat::Once;
        e
    };
    let (mut vm, mut g) = game(&list(vec![
        at("lock", 1, Door::Lock),
        at("try", 2, Door::Open),
        at("unlock", 3, Door::Unlock),
        at("open", 4, Door::Open),
    ]));
    // The VM holds a gate for each barrier that is out of the way.
    let open = |vm: &Vm| vm.gates().iter().any(|gate| gate.object == GATE);
    steps(&mut vm, &mut g, 1, 3);
    assert!(!open(&vm));
    step(&mut vm, &mut g, 4);
    assert!(open(&vm));
}

/// A door the map has a machine for is locked in the game too, against a
/// switch and whoever walks up to it, and a lift goes as far as it is told.
#[test]
fn a_door_of_the_map_is_locked_in_the_game_and_a_lift_goes_part_of_the_way() {
    use crate::vm::Travel;
    let at = |name: &str, tick: u32, action: Action| {
        let mut e = Event::new(name, Trigger::Timer { after: Ticks(tick) }, vec![action]);
        e.repeat = Repeat::Once;
        e
    };
    let (mut vm, mut g) = game(&list(vec![
        at("open", 1, door(Door::Open)),
        at("lock", 2, door(Door::Lock)),
        at("try", 3, door(Door::Open)),
        at("unlock", 4, door(Door::Unlock)),
        at("part", 5, Action::GoTo { machine: "Main gate".into(), percent: 25 }),
    ]));
    g.machines.insert(GATE, Travel::default());
    let shut = Travel { locked: true, ..Travel::default() };
    let mut stands = |tick: u32| {
        step(&mut vm, &mut g, tick);
        g.machines[&GATE]
    };
    let open = Travel { to: fixed::ONE, stays: true, locked: false };
    assert_eq!([1, 2, 3, 4].map(&mut stands), [open, shut, shut, Travel::default()]);
    assert_eq!(stands(5), Travel { to: fixed::ONE / 4, ..open });
    assert!(vm.gates().is_empty() && g.steps.is_empty(), "nothing was moved as an object");
}

#[test]
fn an_object_is_destroyed_once_its_health_has_been_seen() {
    let e = Event::new("Down", Trigger::Destroyed { object: "Core".into() }, vec![message("Down")]);
    let (mut vm, mut g) = game(&list(vec![e]));
    steps(&mut vm, &mut g, 1, 3);
    assert!(g.messages.is_empty(), "nothing had health yet");
    g.health.insert(CORE, fixed::ONE);
    steps(&mut vm, &mut g, 4, 5);
    g.health.insert(CORE, 0);
    steps(&mut vm, &mut g, 6, 9);
    assert_eq!(said(&g), ["Down"]);
    // One put back can go down again.
    g.health.insert(CORE, fixed::ONE);
    step(&mut vm, &mut g, 10);
    g.health.remove(&CORE);
    step(&mut vm, &mut g, 11);
    assert_eq!(said(&g), ["Down", "Down"]);
}

#[test]
fn a_squad_below_a_count_is_told_as_it_falls_there() {
    let below = Trigger::SquadBelow { squad: "Wardens".into(), count: 3 };
    let (mut vm, mut g) = game(&list(vec![Event::new("Few", below, vec![message("Few")])]));
    step(&mut vm, &mut g, 1);
    g.squad_alive[3] = 4;
    step(&mut vm, &mut g, 2);
    assert!(g.messages.is_empty());
    g.squad_alive[3] = 2;
    steps(&mut vm, &mut g, 3, 6);
    assert_eq!(said(&g), ["Few"]);
}

#[test]
fn an_objective_one_event_sets_starts_another() {
    let text = "Take the base".to_string();
    let (mut vm, mut g) = game(&list(vec![
        setter(),
        Event::new("Follow", Trigger::ObjectiveSet { text }, vec![message("Follow")]),
    ]));
    assert!(g.messages.is_empty());
    steps(&mut vm, &mut g, 1, 5);
    assert_eq!(said(&g), ["Follow"]);
}

#[test]
fn an_event_asks_whether_another_has_happened() {
    let mut after = Event::new("After", enters("Yard", Who::Players), vec![message("After")]);
    after.conditions = vec![Condition::Happened { event: "First".into() }];
    let first = Event::new("First", Trigger::Timer { after: Ticks(5) }, vec![message("First")]);
    let (mut vm, mut g) = game(&list(vec![after, first]));
    let enter = Input::Enter { zone: YARD, object: BODY };
    vm.fire(&mut g, enter.clone());
    assert!(g.messages.is_empty());
    steps(&mut vm, &mut g, 1, 5);
    vm.fire(&mut g, enter);
    assert_eq!(said(&g), ["First", "After"]);
}

#[test]
fn a_finding_is_at_the_event_and_the_part() {
    let problem = |events: &EventList| {
        let found = errors(BASE, events);
        assert_eq!(found.len(), 1, "{}", shown(&found));
        found.into_iter().next().unwrap()
    };
    let bad = |actions: Vec<Action>| list(vec![setter(), Event::new("Bad", Trigger::RoundStart, actions)]);
    let open = |name: &str| Action::Door { door: name.into(), to: Door::Open };

    let f = problem(&bad(vec![message("ok"), open("main gate")]));
    assert_eq!((f.event, f.part), (Some(1), Part::Action(1)));
    assert_eq!(
        f.to_string(),
        "event \"Bad\", action 2: the level has nothing named \"main gate\". Did you mean \"Main gate\"?"
    );
    let f = problem(&bad(vec![open("Yard")]));
    assert_eq!(f.to_string(), "event \"Bad\", action 1: \"Yard\" is an area, and this takes an object");
    let f = problem(&bad(vec![Action::Message { to: Audience::Player, text: "You".into() }]));
    assert_eq!(f.problem, Problem::NoPlayer);
    let f = problem(&bad(vec![]));
    assert_eq!((f.part, f.problem), (Part::Event, Problem::NoActions));
    let f = problem(&bad(vec![Action::Script { lines: "if true {".into() }]));
    assert!(matches!(f.problem, Problem::Text(_)), "{f}");

    let when = Trigger::ObjectiveSet { text: "Nobody sets it".into() };
    let f = problem(&list(vec![Event::new("Wait", when, vec![message("x")])]));
    assert_eq!((f.part, f.problem), (Part::Trigger, Problem::NeverSet("Nobody sets it".into())));

    let mut e = Event::new("Self", Trigger::RoundStart, vec![message("x")]);
    e.conditions = vec![Condition::Chance { percent: 50 }, Condition::Happened { event: "Self".into() }];
    let f = problem(&list(vec![e.clone()]));
    assert_eq!((f.part, f.problem), (Part::Condition(1), Problem::Itself));
    e.conditions = vec![Condition::Happened { event: "Nobody".into() }];
    assert_eq!(problem(&list(vec![e])).problem, Problem::UnknownEvent("Nobody".into()));

    let f = problem(&list(vec![setter(), setter()]));
    assert_eq!((f.event, f.problem), (Some(1), Problem::NameTwice));
}

#[test]
fn a_compilers_error_is_at_the_line_that_has_it() {
    let mut e = Event::new(
        "Bad",
        Trigger::RoundStart,
        vec![message("ok"), Action::Script { lines: "music_stop()\nno_such_call()".into() }],
    );
    let found = errors(BASE, &list(vec![setter(), e.clone()]));
    assert!(!found.is_empty());
    for f in &found {
        assert_eq!((f.event, f.part), (Some(1), Part::Action(1)), "{f}");
        assert!(matches!(&f.problem, Problem::Script { message, .. } if message.contains("no_such_call")), "{f}");
    }
    e.actions = vec![message("ok")];
    e.conditions = vec![Condition::Chance { percent: 50 }, Condition::Script { test: "missing > 3".into() }];
    let found = errors(BASE, &list(vec![e]));
    assert!(!found.is_empty());
    assert!(found.iter().all(|f| (f.event, f.part) == (Some(0), Part::Condition(1))), "{}", shown(&found));
}

#[test]
fn a_press_and_a_squad_removed_have_nothing_against_them() {
    let press = Event::new("Press", Trigger::Pressed { switch: "Lever".into(), team: None }, vec![message("x")]);
    let remove = |what: &str| Event::new("Gone", Trigger::RoundStart, vec![Action::Remove { what: what.into() }]);
    for e in [press, remove("Wardens"), remove("Core")] {
        let found = check(BASE, &list(vec![e]), &level());
        assert!(found.is_empty(), "{}", shown(&found));
    }
}

#[test]
fn a_wave_of_more_than_a_match_holds_is_refused() {
    let wave = |counts: &[u32]| {
        let squads = counts.iter().map(|&n| placing(n)).collect();
        let e = Event::new("Wave", Trigger::RoundStart, vec![Action::Spawn { squads }]);
        errors(BASE, &list(vec![e]))
    };
    assert!(wave(&[16, 16]).is_empty());
    assert!(matches!(wave(&[16, 17])[..], [Finding { problem: Problem::Range { value: 33, .. }, .. }]));
    assert!(matches!(wave(&[33])[..], [Finding { problem: Problem::Range { value: 33, .. }, .. }]));
}

/// A level names its things one by one, so a squad's place is the label of
/// one of them, or of a set.
#[test]
fn a_squad_comes_to_an_object_an_area_or_a_set_of_places() {
    let at = |place: &str| Placing { at: place.into(), ..placing(3) };
    for (place, label) in [("Core", "core"), ("Main gate", "main_gate"), ("Yard", "yard"), ("West door", "west_door")] {
        for (action, call) in [
            (Action::Spawn { squads: vec![at(place)] }, "place_squad"),
            (Action::DropShip { squad: at(place) }, "drop_squad"),
        ] {
            let e = Event::new("Wave", Trigger::RoundStart, vec![action]);
            round_trips(&list(vec![e.clone()]));
            let (mut vm, mut g) = game(&list(vec![e]));
            steps(&mut vm, &mut g, 1, 2);
            vm.flush_queue(&mut g);
            let args = vec![Arg::Squad(3), Arg::Class(Some("elite".into())), Arg::Int(3), Arg::Label(label.into())];
            assert_eq!(g.calls_to(call), [&args], "{place}");
        }
    }
    let e = Event::new("Wave", Trigger::RoundStart, vec![Action::DropShip { squad: at("Wardens") }]);
    let wants = "an object, an area or a squad place";
    let problem = errors(BASE, &list(vec![e])).remove(0).problem;
    assert_eq!(problem, Problem::WrongKind { name: "Wardens".into(), is: "a squad", wants });
}

/// The level's own squad comes out as the level has it, with its order, and
/// is a squad to the rest of the list. It takes no class and no count, and
/// one of the kit's has nothing of its own to come out with.
#[test]
fn a_squad_of_the_level_comes_out_with_its_order_and_is_heard_to_fall() {
    let out = Action::SpawnSquad { squad: HALL.into(), order: Some("hold_hall".into()) };
    let events = list(vec![
        Event::new("Arrive", Trigger::RoundStart, vec![out]),
        Event::new("Clear", Trigger::SquadDown { squad: HALL.into() }, vec![message("Clear")]),
    ]);
    let src = round_trips(&events);
    assert!(src.contains("// own_squad hall_elites_1 \"Hall elites #1\""), "{src}");
    let line = "spawn_squad(level_squad(\"Hall elites #1\")); order_squad(level_squad(\"Hall elites #1\"), \"hold_hall\")";
    assert!(src.contains(line), "{src}");
    let (mut vm, mut g) = game(&events);
    // A squad comes out and gets its order at the next tick's boundary.
    vm.begin_tick(1);
    vm.flush_queue(&mut g);
    assert_eq!(g.calls_to("spawn_squad"), [&vec![Arg::Squad(16)]]);
    assert_eq!(g.calls_to("order_squad"), [&vec![Arg::Squad(16), Arg::Text("hold_hall".into())]]);
    vm.fire(&mut g, Input::SquadDead(3));
    assert!(said(&g).is_empty());
    vm.fire(&mut g, Input::SquadDead(16));
    assert_eq!(said(&g), ["Clear"]);

    let problem = |a: Action| {
        errors(BASE, &list(vec![Event::new("One", Trigger::RoundStart, vec![a])])).remove(0).problem.to_string()
    };
    let kits = Placing { squad: HALL.into(), ..placing(2) };
    let why = "\"Hall elites #1\" is a squad of the level's own, and this takes a squad of the Firefight kit";
    assert_eq!(problem(Action::Spawn { squads: vec![kits.clone()] }), why);
    assert_eq!(problem(Action::DropShip { squad: kits }), why);
    assert_eq!(
        problem(Action::SpawnSquad { squad: "Wardens".into(), order: None }),
        "\"Wardens\" is a squad, and this takes a squad of the level's own"
    );
    for order in ["", &"x".repeat(32)] {
        let why = "the name of a squad or an order is 1 to 31 characters";
        assert_eq!(problem(Action::Order { squad: HALL.into(), order: order.into() }), why);
    }
}

/// In a loop over things, a name that is a field of the member is the field,
/// and any other is the label. A label of spawn areas is no place.
#[test]
fn a_squads_place_in_a_script_is_a_label_and_no_value() {
    let with = |body: &str| {
        crate::build(&format!(
            "rules \"T\" 1\ntype slayer\nrequires ai.squads\nlabel core: object\nlabel yard: zone\n\
             label crates: objects\nlabel posts: spawns\non tick {{ {body} }}\n"
        ))
        .map(|_| ())
    };
    for place in ["core", "yard", "crates"] {
        with(&format!("place_squad(squad(0), \"elite\", 1, {place})")).unwrap();
    }
    with("for each crates c { place_squad(squad(0), \"elite\", 1, core) }").unwrap();
    assert!(with("place_squad(squad(0), \"elite\", 1, posts)").is_err());
    assert!(with("for each crates c { place_squad(squad(0), \"elite\", 1, c) }").is_err());
    assert!(with("let core = 1\nplace_squad(squad(0), \"elite\", 1, core)").is_err());
}

/// A name the level has and no script can find says what it is; a name it
/// lacks has the nearest one.
#[test]
fn a_name_out_of_a_scripts_reach_says_why() {
    struct Level;
    impl Resolver for Level {
        fn find(&self, _name: &str) -> Option<Thing> {
            None
        }
        fn why_not(&self, name: &str) -> Option<String> {
            (name == "Cellar").then(|| "a trigger volume".into())
        }
    }
    let found = |area: &str| {
        let e = Event::new("In", enters(area, Who::Players), vec![message("x")]);
        check(BASE, &list(vec![e]), &Level).remove(0).problem
    };
    assert_eq!(found("Cellar"), Problem::OutOfReach { name: "Cellar".into(), why: "a trigger volume".into() });
    assert_eq!(found("Attic"), Problem::Unknown { name: "Attic".into(), near: None });
}

#[test]
fn two_things_with_one_label_are_refused() {
    let mut level = level();
    level.insert("Side gate".into(), Thing { kind: Kind::Object, label: "main_gate".into() });
    let open = |name: &str| Action::Door { door: name.into(), to: Door::Open };
    let e = Event::new("Both", Trigger::RoundStart, vec![open("Main gate"), open("Side gate")]);
    let found = check(BASE, &list(vec![e]), &level);
    let same = Problem::SameLabel { name: "Side gate".into(), other: "Main gate".into() };
    assert_eq!((found[0].part, &found[0].problem), (Part::Action(1), &same));
}

#[test]
fn the_block_uses_the_scripts_own_label_and_no_word_of_its() {
    let base = "rules \"Arena\" 1\ntype slayer\nrequires hud.message\n\
                label front: object = \"main_gate\"\nglobal var yard: int = 0\n\
                on tick { if object_health(front) > 0.5 { yard = yard + 1 } }\n";
    let e = Event::new("Yard", enters("Yard", Who::Players), vec![door(Door::Open), message("Yard")]);
    let events = list(vec![e]);
    let found = errors(base, &events);
    assert!(found.is_empty(), "{}", shown(&found));
    let src = write(base, &events, &level()).unwrap().source;
    assert!(src.starts_with(base), "{src}");
    assert!(src.contains("\n// machine front \"Main gate\"\n"), "{src}");
    assert!(src.contains("label yard_2: zone = \"yard\" // area yard_2 \"Yard\"\n"), "{src}");
    assert!(src.contains("requires objects.move\n"), "{src}");
    let back = read(&src).unwrap();
    assert_eq!((back.base.as_str(), &back.list), (base, &events));
}

#[test]
fn a_script_with_no_block_is_all_base_and_an_empty_list_writes_none() {
    let back = read(BASE).unwrap();
    assert_eq!((back.base.as_str(), back.list.events.len()), (BASE, 0));
    let src = source(&list(vec![setter()]));
    assert_eq!(write(&src, &EventList::default(), &level()).unwrap().source, BASE);
    // Writing over a block replaces it, and keeps what stands under it.
    let under = format!("{src}\non kill(v, k) {{ }}\n");
    let again = write(&under, &list(vec![setter()]), &level()).unwrap().source;
    assert_eq!(again.matches("// ---- events ----").count(), 1);
    assert!(again.starts_with(&format!("{BASE}\non kill(v, k) {{ }}\n")), "{again}");
}

/// A gate that opens five seconds after a player of team 1 walks in, once.
fn gate_opens() -> EventList {
    let mut e = Event::new("Gate opens", enters("Yard", Who::Team(1)), vec![door(Door::Open), message("Go")]);
    e.conditions = vec![Condition::Chance { percent: 40 }];
    e.delay = Ticks::seconds(5);
    e.repeat = Repeat::Once;
    list(vec![e])
}

#[test]
fn a_hand_edit_the_list_can_show_reads_back() {
    let src = source(&gate_opens());
    let edited = src
        .replace("gate_opens_wait = 5s", "gate_opens_wait = 240t   // a while")
        .replace("random(100) < 40 {", "random(100) < 55 and count(players) > 2 {")
        .replace("message(all, \"Go\")", "message(all, \"Go now\")\nfor each players one {\nscore(one, 1)\n}");
    // The remark on a line the list writes has no place in it.
    let found = read(&edited).unwrap_err();
    assert_eq!((found.len(), found[0].event), (1, Some(0)), "{}", shown(&found));
    let edited = edited.replace("   // a while", "");
    let back = read(&edited).unwrap_or_else(|f| panic!("{}\n{edited}", shown(&f)));
    let e = &back.list.events[0];
    assert_eq!(e.delay, Ticks(240));
    assert_eq!(
        e.conditions,
        [Condition::Chance { percent: 55 }, Condition::Script { test: "count(players) > 2".into() }]
    );
    assert_eq!(
        e.actions,
        [
            door(Door::Open),
            message("Go now"),
            Action::Script { lines: "for each players one {\nscore(one, 1)\n}".into() },
        ]
    );
    round_trips(&back.list);
}

#[test]
fn a_remark_on_an_actions_line_keeps_the_line_as_script() {
    let src = source(&gate_opens());
    let edited = src.replace(", true)\n", ", true) // mind your head\n");
    assert_ne!(src, edited);
    let back = read(&edited).unwrap();
    let Action::Script { lines } = &back.list.events[0].actions[0] else { panic!("{:?}", back.list) };
    assert!(lines.ends_with(", true) // mind your head"), "{lines}");
}

/// The door is named by nothing but the line with the remark, so the writer
/// has to find it in the level again. A lock's flag and an objective's timer
/// stay the same way.
#[test]
fn a_line_with_a_remark_is_written_back_as_it_was() {
    let src = source(&gate_opens());
    let edited = src.replace(", true)\n", ", true) // mind your head\n");
    let back = read(&edited).unwrap_or_else(|f| panic!("{}\n{edited}", shown(&f)));
    assert_eq!(source(&back.list), edited);
    compiles(&back.list);

    let set = Action::Objective { team: None, text: "Take the base".into() };
    let when = Trigger::ObjectiveSet { text: "Take the base".into() };
    let both = list(vec![
        Event::new("Shut", Trigger::RoundStart, vec![door(Door::Lock), set]),
        Event::new("Taken", when, vec![door(Door::Open)]),
    ]);
    let edited: String = source(&both)
        .lines()
        .map(|l| {
            let action = l.contains("main_gate_locked = true") || l.contains("take_the_base_set = 1t");
            if action { format!("{l} // by hand\n") } else { format!("{l}\n") }
        })
        .collect();
    let back = read(&edited).unwrap_or_else(|f| panic!("{}\n{edited}", shown(&f)));
    assert!(back.list.events[0].actions.iter().all(|a| matches!(a, Action::Script { .. })), "{:?}", back.list);
    assert_eq!(source(&back.list), edited);
    compiles(&back.list);
}

#[test]
fn a_hand_edit_the_list_cannot_show_is_a_finding_and_never_a_guess() {
    let src = source(&gate_opens());
    let refused = |edited: String| {
        assert_ne!(edited, src);
        let found = read(&edited).unwrap_err();
        assert!(!found.is_empty());
        found
    };
    // The event's own state, its test and its handler.
    for (old, new) in [
        ("gate_opens_done = true", "gate_opens_done = false"),
        ("random(100) < 40 {", "random(100) < 40 or true {"),
        ("on timer(gate_opens_wait) {", "on timer(gate_opens_wait) {\n}\non tick {"),
        ("p.team == team 1", "p.team != team 1"),
    ] {
        let found = refused(src.replace(old, new));
        assert!(found.iter().all(|f| f.event == Some(0)), "{old}: {}", shown(&found));
        assert!(found.iter().all(|f| matches!(f.problem, Problem::Changed { .. })), "{old}: {}", shown(&found));
    }
    let line = src.lines().position(|l| l == "// ---- events ----").unwrap() as u32 + 2;
    let found = refused(src.replace("// ---- events ----\n", "// ---- events ----\nglobal var mine: int = 0\n"));
    assert_eq!((found[0].event, &found[0].problem), (None, &Problem::Stray { line }));
    let found = refused(src.replace("// ---- end of events ----\n", ""));
    assert_eq!(found[0].problem, Problem::NoEnd);
    // Nor is what stands under a block with no end written over.
    let open = src.replace("// ---- end of events ----\n", "");
    assert_eq!(write(&open, &gate_opens(), &level()).unwrap_err()[0].problem, Problem::NoEnd);
}

#[test]
fn names_that_make_one_word_get_a_word_each() {
    let events = list(vec![
        Event::new("Gate!", Trigger::RoundStart, vec![message("a")]),
        Event::new("gate", Trigger::RoundStart, vec![message("b")]),
        Event::new("on", Trigger::RoundStart, vec![message("c")]),
        Event::new("3 wardens", Trigger::RoundStart, vec![message("d")]),
        Event::new("Ворота \"west\"", Trigger::RoundStart, vec![message("e")]),
        Event::new("gate_done", Trigger::RoundStart, vec![message("f")]),
    ]);
    let src = round_trips(&events);
    for head in ["// event gate \"Gate!\"", "// event gate_2 \"gate\"", "// event event_3_wardens \"3 wardens\""] {
        assert!(src.contains(head), "{src}");
    }
    compiles(&events);
}

#[test]
fn a_name_the_level_lost_stays_in_the_script_and_the_check_says_so() {
    let events = list(vec![
        Event::new("In", enters("Yard", Who::Players), vec![door(Door::Open)]),
        Event::new("Wave", Trigger::RoundStart, vec![Action::Spawn { squads: vec![placing(2)] }]),
    ]);
    // One of the labels is the script's own.
    let base = format!("{BASE}label gate: object = \"main_gate\"\n");
    let written = write(&base, &events, &level()).unwrap().source;
    let script = read(&written).unwrap();
    for (name, thing) in &script.things {
        assert_eq!(level().get(name), Some(thing), "{name}");
    }
    assert_eq!(script.things.len(), 4);

    let bare: BTreeMap<String, Thing> = BTreeMap::new();
    let known = Known { level: &bare, script: &script.things, list: &script.list };
    assert_eq!(write(&script.base, &script.list, &known).unwrap().source, written);
    let lost = check(&script.base, &script.list, &bare);
    assert!(matches!(&lost[0].problem, Problem::Unknown { name, .. } if name == "Yard"), "{}", shown(&lost));
}

#[test]
fn the_block_is_the_events_lines_and_nothing_else() {
    assert_eq!(super::block(BASE), None);
    let events = list(vec![Event::new("In", Trigger::RoundStart, vec![message("a")])]);
    let written = write(BASE, &events, &level()).unwrap().source;
    let block = super::block(&written).expect("a block");
    assert!(block.contains("// event in \"In\""), "{block}");
    assert!(!block.contains(BASE.lines().next().unwrap()), "{block}");
    // What else the script says does not change it.
    let more = format!("{written}\n// a note\n");
    assert_eq!(super::block(&more), Some(block));
    // One whose end was taken off is still a block.
    let cut = written.replace("// ---- end of events ----", "");
    assert!(super::block(&cut).is_some_and(|b| b != block));
}

#[test]
fn an_event_has_the_squads_it_waits_for_asks_about_and_sends() {
    let spawn = |squad: &str| Action::SpawnSquad { squad: squad.into(), order: None };
    let mut event = Event::new("In", Trigger::SquadDown { squad: "elites".into() }, vec![
        spawn("grunts"),
        Action::Checkpoint,
        spawn("Elites"),
        Action::Order { squad: "jackals".into(), order: "hold".into() },
    ]);
    event.conditions = vec![Condition::SquadBelow { squad: "brutes".into(), count: 2 }];
    assert_eq!(event.squads(), ["elites", "brutes", "grunts", "jackals"]);
    assert!(Event::new("Quiet", Trigger::RoundStart, vec![message("a")]).squads().is_empty());
}
