//! `creature.*`: the open level's flocks and herds, read and edited through
//! the Creature tool's commands (`app::creatures`,
//! docs/apps/studio/creatures.md), so an agent's edit is the same undo step
//! and the same document as the window's.

use ::content::creatures_doc::{Flock, MANNERS, MOST, Manner, N, NUMBERS, Rule, Sink, Source};
use agent_proto::RpcError;
use scenario_edit::volumes::Frame;
use serde_json::{Map, Value, json};
use studio_proto::{code, method as m};

use super::encounters::refusal;
use super::params::vec3;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::CreatureAction;
use crate::app::creatures::{Change, Pick, Put, flock_frame};

const LIST: MethodDef = def(
    m::CREATURE_LIST,
    "The open level's flocks and herds: what each is of (a creature tag, crea:<path>), the box it stays in, how many there are at the least and the most, where they come from (sources) and go (sinks), its rules and its numbers, in the units creature.kinds says. manner is the way of going about its numbers are exactly those of, null for its own. moving is how many go about in the picture. problems is what keeps it from doing in the game what it says. off says why flocks cannot be changed here. The game runs most flocks of one structure at once",
    "{}",
    r#"{"flocks":"[{index,name,creature,structure,area:{volume,name,box:{at,size,yaw}|null}|null,count:[integer],held,waits,manner,rules:[string],numbers:{number:value},sources:[{index,at,yaw,radius,weight}],sinks:[{index,at,radius}],moving,problems:[string]}]","selected":"{flock,source?|sink?}|null","most":"integer","off?":"string"}"#,
    "{}",
);

const KINDS: MethodDef = def(
    m::CREATURE_KINDS,
    "What a flock can be made of: the creatures of the open level (here false: one brought in from another level, which the level's copy will hold; flies and speed are read from its tag), the ways of going about to start from (birds, fish, a herd, a swarm, passing through), the rules (each with its numbers, its strength first: a strength of 0 is a flock without the rule) and every number with what it does, its unit and the ends a hand is offered. The creatures of the other levels are palettes.list's animals: any crea:<path> of them can be given to creature.edit, and is brought in",
    "{}",
    r#"{"creatures":"[{id,name,here,flies?,speed?}]","manners":"[{id,name,does,count:[integer]}]","rules":"[{id,name,does,numbers:[string]}]","numbers":"[{id,name,does,unit,least,most}]"}"#,
    "{}",
);

const SELECT: MethodDef = def(
    m::CREATURE_SELECT,
    "Select a flock, one of the places it comes from (source) or one it goes to (sink): the picture's handles, the Flock pane and the graph follow it. With no flock, nothing is selected. show brings the camera to it",
    r#"{"flock?":"integer|null","source?":"integer","sink?":"integer","show?":"boolean"}"#,
    r#"{"selected":"{flock,source?|sink?}|null"}"#,
    "{}",
);

const EDIT: MethodDef = def(
    m::CREATURE_EDIT,
    "Edit the flocks as one undo step of the map. op add: a flock that stays in box (at the middle of its floor, its size along, across and up, yaw in radians), of creature (else the tool's), going about as manner (else by whether its creature flies), with one place it comes from in the middle, and an end to go to for one that passes through. The box is a trigger volume of the level, so a full block needs Edit > Allow growing full blocks. op set: what is given of flock: name (what scripts call it), creature (crea:<path>, brought in when it is of another level), manner (all its numbers but the sizes), rules ({rule: boolean}), numbers ({number: value}), count ([least, most]), held (never leaves the box), waits (none come until a script calls flock_start), structure, box (its volume is moved; for a flock with none one is added, which is a step of its own), or volume (an existing trigger volume, -1 for none). op source and op sink: a place it comes from or goes to: a new one at at, or with index the one there changed. op remove: a flock, or its source or sink. op copy: one like it beside it. Answers what was made or edited and the flock as creature.list has it",
    r#"{"op":"add|set|source|sink|remove|copy","flock?":"integer","name?":"string","creature?":"string","manner?":"string","box?":"{at,size,yaw?}","volume?":"integer","rules?":"object","numbers?":"object","count?":"[integer]","held?":"boolean","waits?":"boolean","structure?":"integer","index?":"integer","at?":"[x,y,z]","yaw?":"number (radians)","radius?":"number","weight?":"number","source?":"integer","sink?":"integer"}"#,
    r#"{"selected":"{flock,source?|sink?}|null","flock":"object|null"}"#,
    r#"{"op":"add","manner":"herd","box":{"at":[0,0,0],"size":[12,10,4]}}"#,
);

const TOOL: MethodDef = def(
    m::CREATURE_TOOL,
    "The Creature tool's settings: what the next press on the picture puts down (a flock, a source or a sink of the selected flock, its area; null: a press only picks), what a new flock is of, how it goes about, and whether the flocks go about in the picture (they do while the tool is in hand: world.tool creature). flight shows the selected flock’s recent path, restart resets the preview with the same seed. Answers the current settings",
    r#"{"placing?":"flock|source|sink|area|null","creature?":"string","manner?":"string","moving?":"boolean","flight?":"boolean","restart?":"boolean"}"#,
    r#"{"placing":"flock|source|sink|area|null","creature":"string|null","manner":"string","moving":"boolean","flight":"boolean","in_hand":"boolean"}"#,
    r#"{"placing":"flock","moving":true}"#,
);

pub struct Creatures;

impl Provider for Creatures {
    fn methods(&self) -> Vec<MethodDef> {
        vec![LIST, KINDS, SELECT, EDIT, TOOL]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        match method {
            m::CREATURE_LIST => Some(list(app)),
            m::CREATURE_KINDS => Some(kinds(app)),
            m::CREATURE_SELECT => Some(select(app, &P(params))),
            m::CREATURE_EDIT => Some(edit(app, &P(params))),
            m::CREATURE_TOOL => Some(tool(app, &P(params))),
            _ => None,
        }
    }
}

fn bad(why: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, why)
}

fn open(app: &App) -> Result<(), RpcError> {
    app.session.scenario().map(|_| ()).ok_or_else(|| err(code::NO_DOCUMENT, "open a map to see its creatures"))
}

/// Whether number `n` is said in degrees: the document has it in radians.
fn degrees(n: N) -> bool {
    n.is().unit == "degrees"
}

fn pick_json(pick: Option<Pick>) -> Value {
    match pick {
        None => Value::Null,
        Some(Pick::Flock(f)) => json!({"flock": f}),
        Some(Pick::Source(f, n)) => json!({"flock": f, "source": n}),
        Some(Pick::Sink(f, n)) => json!({"flock": f, "sink": n}),
    }
}

/// A box as the calls write it: by the middle of its floor.
fn box_json(frame: &Frame) -> Option<Value> {
    let [forward, left, _] = frame.axes()?;
    let at: [f32; 3] = std::array::from_fn(|k| frame.origin[k] + (forward[k] * frame.size[0] + left[k] * frame.size[1]) * 0.5);
    Some(json!({"at": at, "size": frame.size, "yaw": forward[1].atan2(forward[0])}))
}

fn box_of(v: &Value) -> Result<Frame, RpcError> {
    let p = P(v);
    let (at, size) = (p.vec3("at")?, p.vec3("size")?);
    if size.iter().any(|s| *s <= 0.0) {
        return Err(bad("box.size: each side is over 0"));
    }
    let (sin, cos) = p.opt_f32("yaw")?.unwrap_or(0.0).sin_cos();
    let (forward, left) = ([cos, sin, 0.0], [-sin, cos, 0.0]);
    let origin = std::array::from_fn(|k| at[k] - (forward[k] * size[0] + left[k] * size[1]) * 0.5);
    Ok(Frame { origin, forward, up: [0.0, 0.0, 1.0], size })
}

fn flock_json(app: &App, index: usize) -> Value {
    let Some(f) = app.session.flocks().get(index) else { return Value::Null };
    let area = usize::try_from(f.area).ok().map(|volume| {
        let name = app.session.volumes().and_then(|v| v.triggers.get(volume).map(|_| v.label(volume)));
        json!({"volume": volume, "name": name, "box": flock_frame(&app.session, index).as_ref().and_then(box_json)})
    });
    let numbers: Map<String, Value> = NUMBERS
        .iter()
        .map(|n| {
            let v = f.numbers[n.of];
            (n.id.to_owned(), json!(if degrees(n.of) { v.to_degrees() } else { v }))
        })
        .collect();
    let sources: Vec<Value> = f
        .sources
        .iter()
        .enumerate()
        .map(|(n, s)| json!({"index": n, "at": s.at, "yaw": s.yaw, "radius": s.radius, "weight": s.weight}))
        .collect();
    let sinks: Vec<Value> = f.sinks.iter().enumerate().map(|(n, s)| json!({"index": n, "at": s.at, "radius": s.radius})).collect();
    json!({
        "index": index,
        "name": f.name,
        "creature": f.creature,
        "structure": f.bsp,
        "area": area,
        "count": f.count,
        "held": f.is(Flock::HELD),
        "waits": f.is(Flock::WAITS),
        "manner": f.manner().map(|m| m.id),
        "rules": Rule::ALL.iter().filter(|r| f.has(**r)).map(|r| r.id()).collect::<Vec<_>>(),
        "numbers": numbers,
        "sources": sources,
        "sinks": sinks,
        "moving": app.creatures.life.count(index),
        "problems": app.flock_faults(index),
    })
}

fn list(app: &mut App) -> Reply {
    open(app)?;
    let flocks: Vec<Value> = (0..app.session.flocks().len()).map(|f| flock_json(app, f)).collect();
    let mut out = json!({"flocks": flocks, "selected": pick_json(app.desk().creature_selected()), "most": MOST});
    if let Some(why) = app.creatures_off() {
        out["off"] = json!(why);
    }
    Ok(out)
}

fn kinds(app: &mut App) -> Reply {
    open(app)?;
    app.sync_tags();
    let creatures: Vec<Value> = app
        .species()
        .into_iter()
        .map(|s| {
            let mut out = json!({"id": s.id, "name": s.name, "here": s.here});
            if let Some(body) = s.body {
                out["flies"] = json!(body.flies);
                out["speed"] = json!(body.speed);
            }
            out
        })
        .collect();
    let manners: Vec<Value> = MANNERS.iter().map(|m| json!({"id": m.id, "name": m.name, "does": m.does, "count": m.count})).collect();
    let rules: Vec<Value> = Rule::ALL
        .iter()
        .map(|r| {
            let numbers: Vec<&str> = r.numbers().iter().map(|n| n.is().id).collect();
            json!({"id": r.id(), "name": r.name(), "does": r.does(), "numbers": numbers})
        })
        .collect();
    let numbers: Vec<Value> = NUMBERS
        .iter()
        .map(|n| json!({"id": n.id, "name": n.name, "does": n.does, "unit": n.unit, "least": n.ends[0], "most": n.ends[1]}))
        .collect();
    Ok(json!({"creatures": creatures, "manners": manners, "rules": rules, "numbers": numbers}))
}

/// The flock, source or sink `p` names. None when it names no flock.
fn pick_of(p: &P) -> Result<Option<Pick>, RpcError> {
    let (source, sink) = (p.opt_usize("source")?, p.opt_usize("sink")?);
    let Some(flock) = p.opt_usize("flock")? else {
        return if source.or(sink).is_some() { Err(bad("flock is required")) } else { Ok(None) };
    };
    Ok(Some(match (source, sink) {
        (None, None) => Pick::Flock(flock),
        (Some(n), None) => Pick::Source(flock, n),
        (None, Some(n)) => Pick::Sink(flock, n),
        (Some(_), Some(_)) => return Err(bad("source or sink, not both")),
    }))
}

fn select(app: &mut App, p: &P) -> Reply {
    open(app)?;
    let pick = pick_of(p)?;
    app.creature_apply(CreatureAction::Select(pick)).map_err(refusal)?;
    if let Some(pick) = pick.filter(|_| p.get("show") == Some(&Value::Bool(true))) {
        app.creature_apply(CreatureAction::Frame(pick)).map_err(refusal)?;
    }
    Ok(json!({"selected": pick_json(pick)}))
}

fn manner_of(p: &P) -> Result<Option<&'static Manner>, RpcError> {
    let Some(id) = p.opt_str("manner")? else { return Ok(None) };
    let all = || MANNERS.iter().map(|m| m.id).collect::<Vec<_>>().join(", ");
    Manner::from_id(id).map(Some).ok_or_else(|| bad(format!("manner: no way {id:?} ({})", all())))
}

fn opt_bool(p: &P, k: &str) -> Result<Option<bool>, RpcError> {
    p.has(k).then(|| p.bool(k)).transpose()
}

/// The fields of object `k`, none when it is not given.
fn object<'a>(p: &'a P, k: &str) -> Result<Vec<(&'a String, &'a Value)>, RpcError> {
    let Some(v) = p.get(k) else { return Ok(Vec::new()) };
    v.as_object().map(|o| o.iter().collect()).ok_or_else(|| bad(format!("{k}: expected an object")))
}

fn small(k: &str, v: &Value) -> Result<i16, RpcError> {
    v.as_i64().and_then(|n| i16::try_from(n).ok()).ok_or_else(|| bad(format!("{k}: expected a small whole number, not {v}")))
}

/// What `op set` asks, in the order it is done: the creature first, which
/// may have to come from another level, and the numbers after what sets
/// them all.
fn changes(p: &P) -> Result<Vec<Change>, RpcError> {
    let mut out = Vec::new();
    if let Some(id) = p.opt_str("creature")? {
        out.push(Change::Creature(id.to_owned()));
    }
    if let Some(name) = p.opt_str("name")? {
        out.push(Change::Name(name.to_owned()));
    }
    if let Some(manner) = manner_of(p)? {
        out.push(Change::Manner(manner));
    }
    for (id, on) in object(p, "rules")? {
        let rule = Rule::from_id(id).ok_or_else(|| bad(format!("rules: no rule {id:?} (creature.kinds lists them)")))?;
        let on = on.as_bool().ok_or_else(|| bad(format!("rules.{id}: expected true or false")))?;
        out.push(Change::Rule(rule, on));
    }
    for (id, v) in object(p, "numbers")? {
        let n = N::from_id(id).ok_or_else(|| bad(format!("numbers: no number {id:?} (creature.kinds lists them)")))?;
        let v = v.as_f64().map(|v| v as f32).filter(|v| v.is_finite()).ok_or_else(|| bad(format!("numbers.{id}: expected a number")))?;
        out.push(Change::Number(n, if degrees(n) { v.to_radians() } else { v }));
    }
    if let Some(v) = p.get("count") {
        let Some([least, most]) = v.as_array().map(Vec::as_slice) else { return Err(bad("count: expected [least, most]")) };
        out.push(Change::Count([small("count", least)?, small("count", most)?]));
    }
    for (k, flag) in [("held", Flock::HELD), ("waits", Flock::WAITS)] {
        if let Some(on) = opt_bool(p, k)? {
            out.push(Change::Flag(flag, on));
        }
    }
    if let Some(v) = p.get("structure") {
        out.push(Change::Structure(small("structure", v)?));
    }
    if let Some(v) = p.get("volume") {
        if p.has("box") {
            return Err(bad("box or volume, not both"));
        }
        out.push(Change::Area(usize::try_from(small("volume", v)?).ok()));
    }
    Ok(out)
}

/// `actions` as one step. One that is refused takes back those before it.
fn as_one(app: &mut App, actions: Vec<CreatureAction>) -> Result<(), RpcError> {
    let was = app.session.flocks().to_vec();
    let mut done = Ok(());
    for action in actions {
        done = app.creature_apply(action).map(|_| ());
        if done.is_err() {
            break;
        }
    }
    // Ending a drag is never refused.
    let _ = app.creature_apply(CreatureAction::EndGesture);
    if done.is_err() && app.session.flocks() != was {
        app.dispatch(crate::app::Action::Undo);
    }
    done.map_err(refusal)
}

fn edit(app: &mut App, p: &P) -> Reply {
    open(app)?;
    let made = match p.str("op")? {
        "add" => add(app, p)?,
        "set" => {
            let flock = p.usize("flock")?;
            let mut actions: Vec<CreatureAction> =
                changes(p)?.into_iter().map(|change| CreatureAction::Change { flock, change, drag: true }).collect();
            let frame = p.get("box").map(box_of).transpose()?;
            if actions.is_empty() && frame.is_none() {
                return Err(bad("nothing to set: name, creature, manner, rules, numbers, count, held, waits, structure, box or volume"));
            }
            app.creature_apply(CreatureAction::Select(Some(Pick::Flock(flock)))).map_err(refusal)?;
            // A volume that is added is a step of its own, so it goes first.
            let adds = frame.filter(|_| flock_frame(&app.session, flock).is_none());
            if let Some(frame) = adds {
                app.creature_apply(CreatureAction::Area { flock, frame, drag: false }).map_err(refusal)?;
            } else if let Some(frame) = frame {
                actions.push(CreatureAction::Area { flock, frame, drag: true });
            }
            if let Err(why) = as_one(app, actions) {
                if adds.is_some() {
                    app.dispatch(crate::app::Action::Undo);
                }
                return Err(why);
            }
            Some(Pick::Flock(flock))
        }
        "source" => Some(source(app, p)?),
        "sink" => Some(sink(app, p)?),
        "remove" => {
            let pick = pick_of(p)?.ok_or_else(|| bad("flock is required"))?;
            app.creature_apply(CreatureAction::Remove(pick)).map_err(refusal)?
        }
        "copy" => app.creature_apply(CreatureAction::Copy(p.usize("flock")?)).map_err(refusal)?,
        op => return Err(bad(format!("op: no op {op:?} (add, set, source, sink, remove, copy)"))),
    };
    let flock = made.map_or(Value::Null, |pick| flock_json(app, pick.flock()));
    Ok(json!({"selected": pick_json(made), "flock": flock}))
}

/// A flock of what is given, and the tool holds what it held before.
fn add(app: &mut App, p: &P) -> Result<Option<Pick>, RpcError> {
    let area = box_of(p.get("box").ok_or_else(|| bad("box is required"))?)?;
    let name = p.opt_str("name")?.map(str::to_owned);
    let (creature, manner) = (p.opt_str("creature")?.map(str::to_owned), manner_of(p)?);
    // On another map than the last command's, what was held is let go first.
    let placing = app.creatures.placing;
    app.creature_apply(CreatureAction::Arm(placing)).map_err(refusal)?;
    let was = (app.creatures.creature.clone(), app.creatures.manner);
    // A new creature goes about as it would, whatever the last one did.
    app.creatures.manner = None;
    let made = app
        .creature_apply(CreatureAction::Hold { creature, manner })
        .and_then(|_| app.creature_apply(CreatureAction::Add { name, area }));
    (app.creatures.creature, app.creatures.manner) = was;
    made.map_err(refusal)
}

/// A distance or a share: 0 or more.
fn over(p: &P, k: &str) -> Result<Option<f32>, RpcError> {
    p.opt_f32(k)?.map_or(Ok(None), |v| if v < 0.0 { Err(bad(format!("{k}: expected 0 or more"))) } else { Ok(Some(v)) })
}

fn at_of(p: &P, now: Option<[f32; 3]>) -> Result<[f32; 3], RpcError> {
    match (p.get("at"), now) {
        (Some(v), _) => vec3("at", v),
        (None, Some(now)) => Ok(now),
        (None, None) => Err(bad("at is required for a new place")),
    }
}

fn source(app: &mut App, p: &P) -> Result<Pick, RpcError> {
    let (flock, index) = (p.usize("flock")?, p.opt_usize("index")?);
    let there = |n: usize| app.session.flocks().get(flock)?.sources.get(n).copied();
    let now = index.map(|n| there(n).ok_or_else(|| bad(format!("flock {flock} comes from no place {n}")))).transpose()?;
    let like = now.unwrap_or(Source { radius: 1.0, ..Source::default() });
    let source = Source {
        at: at_of(p, now.map(|s| s.at))?,
        yaw: p.opt_f32("yaw")?.unwrap_or(like.yaw),
        radius: over(p, "radius")?.unwrap_or(like.radius),
        weight: over(p, "weight")?.unwrap_or(like.weight),
        ..like
    };
    match index {
        None => made(app, CreatureAction::AddSource { flock, source }),
        Some(n) => put(app, Pick::Source(flock, n), Change::Source(n, source)),
    }
}

fn sink(app: &mut App, p: &P) -> Result<Pick, RpcError> {
    let (flock, index) = (p.usize("flock")?, p.opt_usize("index")?);
    let there = |n: usize| app.session.flocks().get(flock)?.sinks.get(n).copied();
    let now = index.map(|n| there(n).ok_or_else(|| bad(format!("flock {flock} goes to no place {n}")))).transpose()?;
    let radius = over(p, "radius")?.unwrap_or(now.map_or(1.0, |s| s.radius));
    let sink = Sink { at: at_of(p, now.map(|s| s.at))?, radius };
    match index {
        None => made(app, CreatureAction::AddSink { flock, sink }),
        Some(n) => put(app, Pick::Sink(flock, n), Change::Sink(n, sink)),
    }
}

/// `action` makes a place: which.
fn made(app: &mut App, action: CreatureAction) -> Result<Pick, RpcError> {
    app.creature_apply(action).map_err(refusal)?.ok_or_else(|| err(code::REFUSED, "nothing was made"))
}

/// The place `pick` becomes what `change` says, and is selected.
fn put(app: &mut App, pick: Pick, change: Change) -> Result<Pick, RpcError> {
    app.creature_apply(CreatureAction::Select(Some(pick))).map_err(refusal)?;
    app.creature_apply(CreatureAction::Change { flock: pick.flock(), change, drag: false }).map_err(refusal)?;
    Ok(pick)
}

fn tool(app: &mut App, p: &P) -> Reply {
    let placing = match p.0.get("placing") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(v) => {
            let put = v.as_str().and_then(Put::from_id);
            Some(Some(put.ok_or_else(|| bad(format!("placing: flock, source, sink, area or null, not {v}")))?))
        }
    };
    let (creature, manner, moving) = (p.opt_str("creature")?.map(str::to_owned), manner_of(p)?, opt_bool(p, "moving")?);
    let flight = opt_bool(p, "flight")?;
    let restart = opt_bool(p, "restart")?.unwrap_or(false);
    if creature.is_some() || manner.is_some() {
        app.creature_apply(CreatureAction::Hold { creature, manner }).map_err(refusal)?;
    }
    if let Some(put) = placing {
        app.creature_apply(CreatureAction::Arm(put)).map_err(refusal)?;
    }
    if let Some(on) = flight {
        app.creatures.show_flight = on;
    }
    if restart {
        app.creatures.restart();
    }
    if let Some(on) = moving {
        app.creature_apply(CreatureAction::Moving(on)).map_err(refusal)?;
    }
    let held = app.creature_held();
    Ok(json!({
        "placing": app.creatures.placing.map(Put::id),
        "creature": held,
        "manner": app.manner_held(held.as_deref().unwrap_or_default()).id,
        "moving": app.creatures.moving,
        "flight": app.creatures.show_flight,
        "in_hand": app.creatures.on,
    }))
}

/// The `creatures` area of `check.run`: what keeps a flock from doing in
/// the game what it says.
pub fn content_check(app: &mut App, target: Option<&str>) -> Result<Vec<super::checks::Finding>, String> {
    use super::checks::{Finding, Severity};
    if app.session.scenario().is_none() {
        return Err("no map is open".into());
    }
    if app.session.flocks().is_empty() {
        return Err("the level has no flocks".into());
    }
    let findings = (0..app.session.flocks().len()).flat_map(|f| {
        app.flock_faults(f).into_iter().map(move |why| Finding {
            area: "creatures",
            code: "creatures.flock".into(),
            severity: Severity::Warning,
            message: why.to_owned(),
            target: format!("flock:{f}"),
            path: None,
        })
    });
    Ok(findings.filter(|f| target.is_none_or(|t| f.target == t)).collect())
}
