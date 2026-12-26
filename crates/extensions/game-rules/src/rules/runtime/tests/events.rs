//! Everything an events list may hold (`rules::events`) runs in a match:
//! this host refuses no script for a part of one.

use std::collections::BTreeMap;

use ::rules::events::{
    Action, Audience, Condition, Decimal, Door, Event, EventList, Kind, Placing, Thing, Ticks, Trigger, Who, build,
};

use super::*;

fn level() -> BTreeMap<String, Thing> {
    let thing = |name: &str, kind: Kind| (name.to_string(), Thing { kind, label: name.into() });
    BTreeMap::from([
        thing("gate", Kind::Machine),
        thing("crate", Kind::Object),
        thing("yard", Kind::Area),
        thing("drop", Kind::SquadPlace),
        thing("wardens", Kind::Squad(0)),
        thing("hall_elites", Kind::LevelSquad),
    ])
}

/// The host's word on a script whose events are `e` and one that sets the
/// objective a trigger waits for.
fn refusal(e: Event) -> Option<String> {
    let set = Action::Objective { team: None, text: "Go".into() };
    let events = vec![Event::new("setter", Trigger::RoundStart, vec![set]), e];
    let (ir, _) = build("rules \"Events\" 1\ntype slayer\n", &EventList { events }, &level())
        .unwrap_or_else(|f| panic!("{}", f.iter().map(|f| format!("{f}\n")).collect::<String>()));
    host_refusal(&ir)
}

fn hello() -> Vec<Action> {
    vec![Action::Message { to: Audience::All, text: "Hello".into() }]
}

#[test]
fn every_trigger_and_condition_of_an_event_runs_here() {
    let (gate, yard, wardens) = ("gate".to_string(), "yard".to_string(), "wardens".to_string());
    for when in [
        Trigger::Enters { area: yard.clone(), who: Who::Players },
        Trigger::Leaves { area: yard.clone(), who: Who::Object(gate.clone()) },
        Trigger::SquadDown { squad: wardens.clone() },
        Trigger::SquadBelow { squad: wardens.clone(), count: 2 },
        Trigger::SquadDown { squad: "hall_elites".into() },
        Trigger::SquadBelow { squad: "hall_elites".into(), count: 2 },
        Trigger::Pressed { switch: gate.clone(), team: None },
        Trigger::Destroyed { object: gate.clone() },
        Trigger::Timer { after: Ticks::seconds(5) },
        Trigger::ObjectiveSet { text: "Go".into() },
        Trigger::RoundStart,
        Trigger::Started,
    ] {
        assert_eq!(refusal(Event::new("one", when.clone(), hello())), None, "{when:?}");
    }
    for c in [
        Condition::SquadBelow { squad: wardens.clone(), count: 2 },
        Condition::SquadAtLeast { squad: wardens, count: 2 },
        Condition::PlayersIn { area: yard, at_least: 1 },
        Condition::Standing { object: gate },
        Condition::Happened { event: "setter".into() },
        Condition::Chance { percent: 50 },
    ] {
        let mut e = Event::new("one", Trigger::RoundStart, hello());
        e.conditions = vec![c.clone()];
        assert_eq!(refusal(e), None, "{c:?}");
    }
}

/// Sounds and music are left out: the host takes them by the loaded map's
/// own tags (`audio`).
#[test]
fn every_action_of_an_event_runs_here() {
    let gate = || "gate".to_string();
    let squad = Placing { squad: "wardens".into(), class: "elite".into(), count: 2, at: "drop".into() };
    for a in [
        Action::Door { door: gate(), to: Door::Open },
        Action::Door { door: gate(), to: Door::Close },
        Action::Door { door: gate(), to: Door::Lock },
        Action::Door { door: gate(), to: Door::Unlock },
        Action::GoTo { machine: gate(), percent: 50 },
        Action::Move { object: "crate".into(), to: "yard".into(), over: Ticks::seconds(2) },
        Action::Spawn { squads: vec![squad.clone()] },
        Action::DropShip { squad },
        Action::Message { to: Audience::Team(1), text: "Hello".into() },
        Action::Objective { team: Some(0), text: "Hold".into() },
        Action::Remove { what: gate() },
        Action::Remove { what: "wardens".into() },
        Action::Remove { what: "hall_elites".into() },
        Action::SpawnSquad { squad: "hall_elites".into(), order: Some("hold_hall".into()) },
        Action::Order { squad: "wardens".into(), order: "hold_hall".into() },
        Action::TimeOfDay { hour: Decimal::from(19.5), pace: Decimal::from(1.0) },
        Action::ResetTimeOfDay,
        Action::Wait { time: Ticks::seconds(2) },
        Action::Title { text: "Onwards".into() },
        Action::Checkpoint,
        Action::Damage { object: gate(), percent: 50 },
        Action::Cinematic { name: "gate_falls".into() },
    ] {
        assert_eq!(refusal(Event::new("one", Trigger::RoundStart, vec![a.clone()])), None, "{a:?}");
    }
    let again = Action::Start { event: "one".into(), after: Ticks::seconds(2) };
    assert_eq!(refusal(Event::new("one", Trigger::Started, vec![again])), None);
}
