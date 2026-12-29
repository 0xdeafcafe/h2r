//! `join.*` (docs/apps/studio/whole-levels.md, "Join"): what goes between two
//! things of the open map. The caller gives a rough area on each. It can take
//! what goes straight across, give shapes of its own, or have the person's
//! model make four, as the Join window does.
//!
//! What a model is told of a disc's edges goes with a person's press in that
//! window alone, so `join.make` is refused `ai.disc_upload` for them, and
//! `join.look` gives no point of them.

use agent_proto::RpcError;
use join_pieces::{Answer, Area, Made, Problem, Ticked};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::ai::fail;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::join::{Asked, Looked, Run, Side, Turn, picture_off};
use crate::assistant::conversation::Choice;

/// The `join.*` methods.
pub struct Joins;

macro_rules! side {
    () => {
        "{id?: integer (structure.placed; without it the level's own structure), points?: [[x,y,z]], within?: [[x,y,z],[x,y,z]], faces?: [integer]}"
    };
}
macro_rules! option {
    () => {
        "{state: waiting|making|in|failed|stopped, name?, shapes?, faces?, ends?: [{short, step, is_met}], why?}"
    };
}

impl Provider for Joins {
    fn methods(&self) -> Vec<MethodDef> {
        let example = r#"{"from":{"id":1},"to":{"id":2}}"#;
        vec![
            def(
                m::JOIN_LOOK,
                "What two rough areas of the open map are joined at. An area only says where: larger or smaller than the edge it is the same edge, and an `id` alone means all of that thing. `kind` is edge (an open edge, as a cut leaves), rim (the side of a whole floor), wall or ground. `frame` is what the shapes are given in: x from the first side to the second, y to the left, z up, from the first edge. `with` is the program that would be asked, who receives it, and why it is sent no picture. Changes nothing. INVALID_PARAMS when an area holds no face, the two meet already, or there is no such thing",
                concat!(r#"{"from":""#, side!(), r#"","to":""#, side!(), r#""}"#),
                r#"{"from":"{name,kind,walkable}","to":"{name,kind,walkable}","frame":"{length,rise,ends:[{kind,x,skew,y:[right,left],z,is_walkable,ceiling}]}","counts":"{edges,around,materials}","materials":"[string]","with":"{id,receives,picture_off}"}"#,
                example,
            ),
            def(
                m::JOIN_STRAIGHT,
                "What goes straight from one edge to the other with no model asked: a floor or a ramp, and walls and a roof where both openings have them. Changes nothing; join.keep stands it. REFUSED when it would be too steep to walk",
                concat!(r#"{"from":""#, side!(), r#"","to":""#, side!(), r#""}"#),
                concat!(r#"{"option":""#, option!(), r#""}"#),
                example,
            ),
            def(
                m::JOIN_CHECK,
                "Checks `answer`, shapes of the caller's own, as a model's are checked: known materials (join.look), inside the space, at most 80, and nothing in the way of a player who walks from one edge to the other. Ends that nearly reach an edge are taken to it, and `ends` says what is left. A floor's from and to run along the middle of its top (size: width, thickness), a roof's along its underside, a wall's and a window's along its foot (thickness, height), a beam's along its middle. Changes nothing. REFUSED with the reason when it does not pass",
                concat!(r#"{"from":""#, side!(), r#"","to":""#, side!(), r#"","answer":"{name, shapes: [{what: wall|floor|roof|ramp|beam|window, from, to, size: [a,b], slope, material}]}"}"#),
                concat!(r#"{"option":""#, option!(), r#""}"#),
                r#"{"from":{"id":1},"to":{"id":2},"answer":{"name":"A plank","shapes":[{"what":"floor","from":[0,0,0],"to":[8,0,0],"size":[2,0.2],"slope":0,"material":""}]}}"#,
            ),
            def(
                m::JOIN_MAKE,
                "Asks the person's own Claude, Codex or Ollama for four that do as `words` say, each its own way, two at a time, and answers at once: join.result has them as they come. `send` says what goes beside the sizes: all but the picture by default, and with it only what it names. One that does not pass its check is asked for once more with the reason. Refused `ai.disc_upload` when a side is of a disc or `send.picture` is asked for: those go with Make in the Join window alone. `ai.over_budget` past the month's limit without `confirm`. INVALID_PARAMS as join.look, and while four are being made",
                concat!(r#"{"from":""#, side!(), r#"","to":""#, side!(), r#"","words":"string","send?":"{edges: boolean, around: number|null (world units, at most 4), materials: boolean, picture: false}","with?":"claude|codex|rush-claude|rush-codex|ollama (default: the assistant's)","confirm?":"boolean"}"#),
                r#"{"run":"integer"}"#,
                r#"{"from":{"id":1},"to":{"id":2},"words":"A covered bridge with windows"}"#,
            ),
            def(
                m::JOIN_RESULT,
                "The last four, whoever asked: what each is, or why it is not",
                "{}",
                concat!(r#"{"run":"integer|null","working":"boolean","with":"string|null","options":"["#, option!(), r#"]"}"#),
                "{}",
            ),
            def(m::JOIN_STOP, "Stops those of the last four that are not in. Those that are stay", "{}", r#"{"run":"integer|null"}"#, "{}"),
            def(
                m::JOIN_KEEP,
                "Stands one in the open map as one solid thing, one undo step: `option` of join.result (0 to 3), or between `from` and `to` what goes straight across (`straight`) or the caller's `answer`. The map is built with it as after any move. REFUSED when it does not pass its check, when that option is not there, or when the map was not made by map.new",
                concat!(r#"{"option?":"integer","from?":""#, side!(), r#"","to?":""#, side!(), r#"","straight?":"boolean","answer?":"as join.check"}"#),
                r#"{"id":"integer (structure.placed)","name":"string","stage":"string"}"#,
                r#"{"option":0}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::JOIN_LOOK => Some(look(app, &p)),
            m::JOIN_STRAIGHT => Some(straight(app, &p)),
            m::JOIN_CHECK => Some(check(app, &p)),
            m::JOIN_MAKE => Some(make(app, &p)),
            m::JOIN_RESULT => Some(result(app)),
            m::JOIN_STOP => Some(stop(app)),
            m::JOIN_KEEP => Some(keep(app, &p)),
            _ => None,
        }
    }
}

fn invalid(why: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, why)
}

fn refused(why: impl Into<String>) -> RpcError {
    err(code::REFUSED, why)
}

/// A side, as `side!` says.
fn side(p: &P, key: &str) -> Result<Side, RpcError> {
    let mut given = p.get(key).cloned().ok_or_else(|| invalid(format!("{key}: {}", side!())))?;
    let fields = given.as_object_mut().ok_or_else(|| invalid(format!("{key}: {}", side!())))?;
    let id = match fields.remove("id") {
        None | Some(Value::Null) => None,
        Some(id) => {
            let id = id.as_u64().and_then(|id| u32::try_from(id).ok());
            Some(id.ok_or_else(|| invalid(format!("{key}.id: a number of structure.placed")))?)
        }
    };
    let is_all = id.is_some() && fields.is_empty();
    let mut area: Area = serde_json::from_value(given).map_err(|e| invalid(format!("{key}: {e}")))?;
    if is_all {
        area.within = Some([[-1e6; 3], [1e6; 3]]);
    }
    let numbers = area.points.iter().chain(area.within.iter().flatten()).flatten();
    if !numbers.copied().all(f32::is_finite) {
        return Err(invalid(format!("{key}: its places are numbers")));
    }
    Ok(Side { id, area })
}

fn sides(p: &P) -> Result<[Side; 2], RpcError> {
    Ok([side(p, "from")?, side(p, "to")?])
}

fn looked(app: &mut App, p: &P) -> Result<std::sync::Arc<Looked>, RpcError> {
    let sides = sides(p)?;
    app.join_looked(&sides).map_err(|why| match why {
        Problem::Nothing(at) => invalid(format!("{}: {why}", ["from", "to"][at.min(1)])),
        Problem::Words(why) => invalid(why),
    })
}

fn flag(p: &P, key: &str) -> Result<bool, RpcError> {
    let Some(v) = p.get(key) else { return Ok(false) };
    v.as_bool().ok_or_else(|| invalid(format!("{key}: expected a boolean, not {v}")))
}

fn made(made: &Made) -> Value {
    let end = |e: &join_pieces::Meets| json!({"short": e.short, "step": e.step, "is_met": e.is_met()});
    json!({
        "state": "in",
        "name": made.answer.name,
        "shapes": made.answer.shapes,
        "faces": made.faces.len(),
        "ends": made.ends.iter().map(end).collect::<Vec<Value>>(),
    })
}

fn option(turn: &Turn) -> Value {
    match turn {
        Turn::Waiting => json!({"state": "waiting"}),
        Turn::Making => json!({"state": "making"}),
        Turn::Stopped => json!({"state": "stopped"}),
        Turn::Not(why) => json!({"state": "failed", "why": why}),
        Turn::In(it) => made(it),
    }
}

fn look(app: &mut App, p: &P) -> Reply {
    let looked = looked(app, p)?;
    app.assistant_open();
    let choice = app.assistant.settings().choice;
    let join = &looked.join;
    let of = |n: usize| {
        let lip = &join.lips[n];
        json!({"name": looked.things[n].name, "kind": lip.kind, "walkable": lip.is_walkable})
    };
    Ok(json!({
        "from": of(0),
        "to": of(1),
        "frame": {"length": join.frame.length, "rise": join.frame.rise, "ends": join.frame.ends},
        "counts": join.counts(&Ticked::default()),
        "materials": join.materials.names,
        "with": {"id": choice.id(), "receives": app.join_receiver(choice), "picture_off": picture_off(choice)},
    }))
}

fn straight(app: &mut App, p: &P) -> Reply {
    let it = looked(app, p)?.join.straight().map_err(refused)?;
    Ok(json!({"option": made(&it)}))
}

/// The caller's own shapes.
fn answer(p: &P) -> Result<Answer, RpcError> {
    let given = p.get("answer").ok_or_else(|| invalid("answer: {name, shapes}"))?;
    serde_json::from_value(given.clone()).map_err(|e| invalid(format!("answer: {e}")))
}

fn check(app: &mut App, p: &P) -> Reply {
    let answer = answer(p)?;
    let it = looked(app, p)?.join.make(answer, false).map_err(refused)?;
    Ok(json!({"option": made(&it)}))
}

fn make(app: &mut App, p: &P) -> Reply {
    let none = Ticked { picture: false, ..Ticked::default() };
    let ticked = match p.get("send") {
        None => none,
        // What is not named does not go.
        Some(v) => {
            let of = |key: &str| v.get(key).cloned().unwrap_or(Value::Null);
            let whole = json!({
                "picture": of("picture") == true, "edges": of("edges") == true, "around": of("around"), "materials": of("materials") == true,
            });
            serde_json::from_value(whole).map_err(|e| invalid(format!("send: {e}")))?
        }
    };
    if ticked.picture {
        let why = "Press Make in the Join window to send a picture of the map";
        return Err(fail(crate::ai::AiError::DiscUpload(why.into())));
    }
    let choice = match p.opt_str("with")? {
        None => None,
        Some(id) => Some(Choice::of(id).ok_or_else(|| invalid(format!("with: there is no {id}")))?),
    };
    let asked = Asked {
        sides: sides(p)?,
        words: p.str("words")?.to_owned(),
        ticked,
        picture: None,
        choice,
        confirm: flag(p, "confirm")?,
    };
    Ok(json!({"run": app.join_make_api(asked).map_err(fail)?}))
}

fn result(app: &mut App) -> Reply {
    app.poll_join();
    let Some(run) = app.join_run() else {
        return Ok(json!({"run": null, "working": false, "with": null, "options": []}));
    };
    let options: Vec<Value> = run.turns.iter().map(option).collect();
    Ok(json!({"run": run.id, "working": run.is_working(), "with": run.choice.id(), "options": options}))
}

fn stop(app: &mut App) -> Reply {
    app.join_stop();
    Ok(json!({"run": app.join_run().map(|run: &Run| run.id)}))
}

fn keep(app: &mut App, p: &P) -> Reply {
    app.poll_join();
    let id = if let Some(n) = p.opt_u64("option")? {
        app.join_keep_turn(n as usize)
    } else {
        let given = p.get("answer").is_some().then(|| answer(p)).transpose()?;
        if given.is_none() && !flag(p, "straight")? {
            return Err(invalid("one of option, straight and answer"));
        }
        let looked = looked(app, p)?;
        let it = match given {
            Some(answer) => looked.join.make(answer, false),
            None => looked.join.straight(),
        };
        app.join_keep(&looked, &it.map_err(refused)?)
    };
    let id = id.map_err(refused)?;
    Ok(json!({"id": id, "name": app.structure_name(id).map_err(refused)?, "stage": app.stage().words()}))
}
