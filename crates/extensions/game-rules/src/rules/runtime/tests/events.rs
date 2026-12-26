//! The events list says which of its parts a game plays
//! (`rules::events::Support`), and this host is held to it: a part that runs
//! is in no script the host refuses, and one that is not in a game yet is.

use std::collections::BTreeMap;

use ::rules::events::{
    Action, Audience, Condition, Decimal, Door, Event, EventList, Kind, Placing, Support, Thing, Ticks, Trigger, Who,
    build,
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

fn hold(what: &str, support: Support, e: Event) {
    match support {
        Support::Runs => assert_eq!(refusal(e), None, "{what} runs"),
        Support::NotInGame(_) => assert!(refusal(e).is_some(), "{what} runs in a game after all"),
        Support::Missing(_) => panic!("{what}: a script has no way to say it, so nothing to hold it to"),
    }
}

fn hello() -> Vec<Action> {
    vec![Action::Message { to: Audience::All, text: "Hello".into() }]
}

#[test]
fn an_events_trigger_and_condition_run_here_when_the_list_says_so() {
    let (gate, yard, wardens) = ("gate".to_string(), "yard".to_string(), "wardens".to_string());
    for when in [
        Trigger::Enters { area: yard.clone(), who: Who::Players },
        Trigger::Leaves { area: yard.clone(), who: Who::Object(gate.clone()) },
        Trigger::SquadDown { squad: wardens.clone() },
        Trigger::SquadBelow { squad: wardens.clone(), count: 2 },
        Trigger::Pressed { switch: gate.clone(), team: None },
        Trigger::Destroyed { object: gate.clone() },
        Trigger::Timer { after: Ticks::seconds(5) },
        Trigger::ObjectiveSet { text: "Go".into() },
        Trigger::RoundStart,
    ] {
        hold(&format!("{when:?}"), when.support(), Event::new("one", when.clone(), hello()));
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
        hold(&format!("{c:?}"), c.support(), e);
    }
}

/// Sounds and music are left out: the host takes them by the loaded map's
/// own tags (`audio`).
#[test]
fn an_events_action_runs_here_when_the_list_says_so() {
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
        Action::TimeOfDay { hour: Decimal::from(19.5), pace: Decimal::from(1.0) },
        Action::ResetTimeOfDay,
        Action::Title { text: "Onwards".into() },
        Action::Checkpoint,
        Action::Damage { object: gate(), percent: 50 },
    ] {
        hold(&format!("{a:?}"), a.support(), Event::new("one", Trigger::RoundStart, vec![a.clone()]));
    }
}
