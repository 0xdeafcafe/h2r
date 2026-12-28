//! `events.*`: the level's events, read and edited through the Event tool's
//! commands (`app::events`, docs/apps/studio/events.md), so an agent's edit
//! is the same undo step and the same script as the window's. The events
//! are a block of the open game type script, which `rules.*` has whole.

use ::rules::events::{Event, Finding, Part, Resolver};
use agent_proto::RpcError;
use scenario_edit::encounters::Skill;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::encounters::{matches, refusal};
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::events::{EventAction, EventsNow, make, words};

const LIST: MethodDef = def(
    m::EVENTS_LIST,
    "The open level's events, as the World's Events pane lists them. They are a block of the open game type script (rules.get), and state says whether there is a list: ready, no_script (none is open), built_in (the script plays a built-in game, which holds none) or unread (a line of the block was changed in a way the list cannot show; problems name it), with why in words. Each event is its value, as events.edit takes it, and its words. problems are the list's own faults, names the level has lost and the compiler's errors, each at its event and the part of it (event, trigger, condition or action, with the row). names are the level's things an event can name, with what each is; orders are the level's, for a squad; classes are the Firefight kit's, for a squad. search keeps the events whose words have every word. tried is the event the game was last sent alone, and what sets it off when it does not go by itself",
    r#"{"search?":"string"}"#,
    r#"{"state":"ready|no_script|built_in|unread","why":"string|null","events":"[{index,name,value,when,if,after,repeat,do,problems:[string]}]","problems":"[{event,part,row,message}]","names":"[{name,kind}]","classes":"[string]","orders":"[string]","music":"[string]","cinematics":"[string]","selected":"integer|null","action":"integer|null","tried":"{name,waits_for}|null","unsaved":"boolean"}"#,
    "{}",
);

const SELECT: MethodDef = def(
    m::EVENTS_SELECT,
    "Pick an event, and with action one of the things it does, as a click in the Events pane and in the Event pane do; event null picks none, and left out keeps the one picked. skill is the Event tool's Skill: the squads the picked event uses are answered, and named in the picture, with how many come out at it. A try keeps the game's own skill",
    r#"{"event?":"integer|null","action?":"integer|null","skill?":"easy|normal|heroic|legendary"}"#,
    r#"{"event":"integer|null","action":"integer|null","skill":"easy|normal|heroic|legendary","squads":"[{index,name,count}]"}"#,
    r#"{"event":0}"#,
);

const EDIT: MethodDef = def(
    m::EVENTS_EDIT,
    "Change the level's events, as one step of the map's undo. op start opens a new game type script named after the level, for a level with no script to hold them (REFUSED while the open script has unsaved edits: the window asks about it). add puts a new event after the picked one: value, or one that says its name when a round starts, by name or the next free one. set puts value in the place of event (a new name is taken by the events that ask about it or start it), duplicate and remove take event, and move takes it to the place to. value is an event as events.list has it: {name, when, conditions?, delay? (ticks, 30 a second), repeat? (once, once_a_round, always), actions}. An event whose when is started happens when another one has the action {start: {event, after?}}, and {wait: {time}} holds the actions under it that long. A squad of the level's own comes out as the level has it with {spawn_squad: {squad, order?}}, a squad ff_slot_00 to ff_slot_15 of the Firefight kit is placed with {spawn: {squads: [{squad, class, count, at}]}}, and {order: {squad, order}} tells either to go by one of the level's orders. An edit the script cannot hold is REFUSED with the reason and changes nothing: a name the level does not have, an event that asks about one that is not there, a squad with no starting location",
    r#"{"op":"start|add|set|duplicate|remove|move","event?":"integer","name?":"string","value?":"object","to?":"integer"}"#,
    r#"{"event":"integer|null","problems":"[{event,part,row,message}]","unsaved":"boolean"}"#,
    r#"{"op":"add","name":"gate_opens"}"#,
);

const TRY: MethodDef = def(
    m::EVENTS_TRY,
    "Try an event in the paired game: the match starts again with the open script and this event alone, which goes a second into the round, whatever its conditions. One that needs the player who sets it off keeps its own trigger, given as waits_for. back sends the game the whole script again. REFUSED with no paired game, and when the event does not build",
    r#"{"event?":"integer","back?":"boolean"}"#,
    r#"{"tried":"{name,waits_for}|null"}"#,
    r#"{"event":0}"#,
);

/// The Event tool's provider.
pub struct Events;

impl Provider for Events {
    fn methods(&self) -> Vec<MethodDef> {
        vec![LIST, SELECT, EDIT, TRY]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        match method {
            m::EVENTS_LIST => Some(list(app, &P(params))),
            m::EVENTS_SELECT => Some(select(app, &P(params))),
            m::EVENTS_EDIT => Some(edit(app, &P(params))),
            m::EVENTS_TRY => Some(try_one(app, &P(params))),
            _ => None,
        }
    }
}

fn level(app: &App) -> Result<(), RpcError> {
    app.session.scenario().map(|_| ()).ok_or_else(|| err(code::NO_DOCUMENT, "open a map to see its events"))
}

fn finding(f: &Finding) -> Value {
    let (part, row) = match f.part {
        Part::Event => ("event", None),
        Part::Trigger => ("trigger", None),
        Part::Condition(i) => ("condition", Some(i)),
        Part::Action(i) => ("action", Some(i)),
    };
    json!({"event": f.event, "part": part, "row": row, "message": f.problem.to_string()})
}

fn findings(now: &EventsNow) -> Value {
    json!(now.findings.iter().map(finding).collect::<Vec<_>>())
}

fn event(now: &EventsNow, i: usize, e: &Event) -> Value {
    json!({
        "index": i,
        "name": e.name,
        "value": e,
        "when": words::when(&e.when),
        "if": words::only_if(&e.conditions),
        "after": words::time(e.delay),
        "repeat": words::repeat(e.repeat),
        "do": words::does(e),
        "problems": now.problems(i).map(|f| f.problem.to_string()).collect::<Vec<_>>(),
    })
}

fn tried(app: &App) -> Value {
    app.events_tried().map_or(Value::Null, |t| json!({"name": t.name, "waits_for": t.waits}))
}

fn list(app: &mut App, p: &P) -> Reply {
    level(app)?;
    let search = p.opt_str("search")?.unwrap_or("");
    let now = app.events_now();
    let names = &now.level.names;
    let named = Resolver::names(names).into_iter().filter_map(|n| {
        let kind = names.find(&n)?.kind.words();
        Some(json!({"name": n, "kind": kind}))
    });
    Ok(json!({
        "state": now.reading.word(),
        "why": now.reading.why(),
        "events": now
            .list
            .events
            .iter()
            .enumerate()
            .filter(|(_, e)| matches(search, &words::all(e)))
            .map(|(i, e)| event(&now, i, e))
            .collect::<Vec<_>>(),
        "problems": findings(&now),
        "names": named.collect::<Vec<_>>(),
        "classes": make::classes(),
        "orders": now.level.names.orders(),
        "music": now.level.music,
        "cinematics": now.level.cinematics,
        "selected": app.events.selected,
        "action": app.events.action,
        "tried": tried(app),
        "unsaved": app.rules.opened && app.rules.dirty(),
    }))
}

fn select(app: &mut App, p: &P) -> Reply {
    level(app)?;
    if let Some(name) = p.opt_str("skill")? {
        let skill = Skill::ALL.into_iter().find(|s| s.name().eq_ignore_ascii_case(name));
        let skill = skill.ok_or_else(|| err(code::INVALID_PARAMS, format!("skill: no skill {name:?} (easy, normal, heroic, legendary)")))?;
        app.event_apply(EventAction::Skill(skill)).map_err(refusal)?;
    }
    // Null picks none, which is not the same as left out.
    if p.0.get("event").is_some() {
        app.event_apply(EventAction::Select(p.opt_usize("event")?)).map_err(refusal)?;
    }
    if p.has("action") {
        app.event_apply(EventAction::Pick(p.opt_usize("action")?)).map_err(refusal)?;
    }
    let squads = app.event_squads().into_iter().map(|(index, name, count)| json!({"index": index, "name": name, "count": count}));
    let squads: Vec<Value> = squads.collect();
    Ok(json!({
        "event": app.events.selected,
        "action": app.events.action,
        "skill": app.events.skill.name().to_ascii_lowercase(),
        "squads": squads,
    }))
}

fn edit(app: &mut App, p: &P) -> Reply {
    level(app)?;
    let value = match p.get("value") {
        None => None,
        Some(v) => {
            let read = serde_json::from_value::<Event>(v.clone());
            Some(Box::new(read.map_err(|e| err(code::INVALID_PARAMS, format!("value: {e}")))?))
        }
    };
    let action = match p.str("op")? {
        "start" => EventAction::Start,
        "add" => EventAction::Add { name: p.opt_str("name")?.map(str::to_owned), event: value },
        "set" => EventAction::Set {
            event: p.usize("event")?,
            to: value.ok_or_else(|| err(code::INVALID_PARAMS, "value is required"))?,
        },
        "duplicate" => EventAction::Duplicate(p.usize("event")?),
        "remove" => EventAction::Remove(p.usize("event")?),
        "move" => EventAction::Move { from: p.usize("event")?, to: p.usize("to")? },
        op => {
            let why = format!("op: no op {op:?} (start, add, set, duplicate, remove, move)");
            return Err(err(code::INVALID_PARAMS, why));
        }
    };
    let made = app.event_apply(action).map_err(refusal)?;
    let now = app.events_now();
    Ok(json!({"event": made, "problems": findings(&now), "unsaved": app.rules.dirty()}))
}

fn try_one(app: &mut App, p: &P) -> Reply {
    level(app)?;
    let back = p.has("back") && p.bool("back")?;
    let action = if back { EventAction::PutBack } else { EventAction::Try(p.usize("event")?) };
    app.event_apply(action).map_err(refusal)?;
    Ok(json!({"tried": tried(app)}))
}
