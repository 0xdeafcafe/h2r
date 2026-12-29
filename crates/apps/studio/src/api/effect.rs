//! `effect.*`: an effect tag (`effe`) as a timeline of items with their
//! curves, read and edited on the tag's draft ([`super::Provider`],
//! registered in [`super::seams`]). The document is `effect-edit`'s
//! (docs/tools/effect-edit/effect-documents.md); the edits go through
//! `app::effect_edit`. docs/apps/studio/agent-api/agent-api-methods-assets.md,
//! "Effects and shaders as documents".

use effect_edit::{
    CurveId, CurveName, Edit, EffectTag, INPUTS, ItemId, Kind, List, Place, Shape, Template, WAVES,
};
use map::TagId;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err, tag_fields};
use crate::App;
use crate::app::effect_edit::Paste;

/// The provider.
#[derive(Default)]
pub struct Effect;

const TIMELINE: MethodDef = def(
    m::EFFECT_TIMELINE,
    "An effect (effe) as a timeline, with its unsaved edits: its events with their wait, length, start, end and chance, and every item in them (particles, sounds, lights, decals, objects, damage, beams, pushes) with its start, its length when that is known, how long the last of it stays after, its marker, its tag and the row to draw it on. Times are seconds, at the middle of every least and most. fields are the effect's own numbers, notes say what keeps it or an item from playing, and needs is every tag it names, with whether this map has it",
    r#"{"tag":"string"}"#,
    r#"{"tag":"string","events":"[{wait:[least,most],length:[least,most],start,end,chance,items}]","items":"[{id:{event,list,index},kind,name,reference?:{group,path},marker?,start,length?,after,emitters,row}]","length":"number","loops_to":"integer","loops":"boolean","markers":"[string|null]","sound?":"{group,path}","fields":"[{field,label,value,choices?}]","notes":"[{item?,what}]","needs":"[{tag,here}]"}"#,
    r#"{"tag":"effe:invented\\burst"}"#,
);

const ITEM_READ: MethodDef = def(
    m::EFFECT_ITEM,
    "One item of an effect: its plain fields and its curves. A particle system has emitters, each with fields, a movement tag and nine curves; a beam has six curves. Each curve has its keys (shape), what moves it (drive, whose inputs effect.kinds names), how far the keys are from the game's own curve (off), and line, the game's own values at 33 even steps to draw behind the keys, or its colours",
    r#"{"tag":"string","item":"{event,list:parts|beams|pushes|particles,index}"}"#,
    r#"{"tag":"string","item":"{event,list,index}","kind":"string","fields":"[{field,label,value,choices?}]","curves":"[{id,label,drive?,shape,off,each,line}] (a beam's)","emitters":"[{movement?,fields,curves}]"}"#,
    r#"{"tag":"effe:invented\\burst","item":{"event":0,"list":"particles","index":0}}"#,
);

const EDIT: MethodDef = def(
    m::EFFECT_EDIT,
    "Edit an effect, as one undo step: every edit or none. Each has edit: add_event {before, wait, length}; remove_event {event, hold?}; move_event {event, to}; event {event, wait?, length?, chance?, hold?}, hold keeping what comes after at its time; loop_to {event}; play_once {}, so nothing loops it; add {kind, reference?, marker?, at}; remove {items}; move {items, to}; reference {item, reference}; marker {item, marker}; field {item, emitter?, field, value}; effect_field {field, value}; sound {path}; add_emitter {item, like?}; remove_emitter {item, emitter}; movement {item, emitter, path}; curve {at, shape}; function {at, bytes}; drive {at, by}. An item is {event, list, index}, a place is {event} or {time}, a value is {number}, {whole}, {numbers} or {flags}, and a curve is {item, emitter?, curve}. A drag sends the whole move each time with the same run: its edits are one undo step and each starts from the effect as it was before the first. The tags it names have to be in the map, and a list or curve that needs more room needs map growth on",
    r#"{"tag":"string","edits":"[{edit,...}]","run?":"integer"}"#,
    r#"{"tag":"string","done":"[string] (what each edit did)","items":"[{event,list,index}] (where the last edit's items are now)","notes":"[{item?,what}]"}"#,
    r#"{"tag":"effe:invented\\burst","edits":[{"edit":"event","event":0,"length":[0.5,0.5]}]}"#,
);

const COPY: MethodDef = def(
    m::EFFECT_COPY,
    "Copy items of an effect with their curves, their times apart and their markers' names, for effect.paste into this effect or another. It stays until the next copy",
    r#"{"tag":"string","items":"[{event,list,index}]"}"#,
    r#"{"copied":"integer"}"#,
    r#"{"tag":"effe:invented\\burst","items":[{"event":0,"list":"particles","index":0}]}"#,
);

const PASTE: MethodDef = def(
    m::EFFECT_PASTE,
    "Paste into an effect at a time or an event, one undo step: what effect.copy took, or with template everything one of effect.kinds' templates has. A marker the effect lacks is added",
    r#"{"tag":"string","at":"{time:number}|{event:integer}","template?":"blank|spark|explosion|smoke|muzzle_flash|teleport"}"#,
    r#"{"tag":"string","items":"[{event,list,index}] (where they are)","notes":"[{item?,what}]"}"#,
    r#"{"tag":"effe:invented\\burst","at":{"time":2.0},"template":"spark"}"#,
);

const START: MethodDef = def(
    m::EFFECT_START,
    "Make an effect over from a template, one undo step: everything it had goes. wants says what to choose for each item, since the templates name no tags. For a new effect, copy one with tag.new_from first and start the copy",
    r#"{"tag":"string","template":"blank|spark|explosion|smoke|muzzle_flash|teleport"}"#,
    r#"{"tag":"string","wants":"[{item:{event,list,index},what}]","notes":"[{item?,what}]"}"#,
    r#"{"tag":"effe:invented\\burst","template":"smoke"}"#,
);

const FIT: MethodDef = def(
    m::EFFECT_FIT,
    "What the game would make of a curve's new keys, with nothing changed: the shape as the game's form holds it, how far off that is at most, and the line to draw beside the keys. The game has room for a constant, up to three slopes, one cubic, a wave, or up to four colours",
    r#"{"tag":"string","at":"{item,emitter?,curve}","shape":"{shape:number|colour|wave,value,to?}"}"#,
    r#"{"shape":"{shape,value,to?}","off":"number","line":"{values?,to?,colours?,to_colours?}"}"#,
    r#"{"tag":"effe:invented\\burst","at":{"item":{"event":0,"list":"particles","index":0},"emitter":0,"curve":"size"},"shape":{"shape":"number","value":1.5}}"#,
);

const KINDS: MethodDef = def(
    m::EFFECT_KINDS,
    "What effect.edit takes: the kinds of item with the groups of tag each takes, the templates, the inputs a curve is moved by (a drive names one by its number), the curves an emitter and a beam have, and the waves",
    "{}",
    r#"{"kinds":"[{kind,label,takes:[string]}]","templates":"[{template,label,wants:[{item,what}]}]","inputs":"[string]","emitter_curves":"[{curve,label}]","beam_curves":"[{curve,label}]","waves":"[any]"}"#,
    "{}",
);

const FIRE: MethodDef = def(
    m::EFFECT_FIRE,
    "Play an effect once in the connected game, at a point of its level, pointing along forward (default straight up). It plays the effect the game has: an edit shows once the game has it (tune.apply, mirror.apply or a reload). It ends by itself. REFUSED with no game, with a paused one, and where the game's level does not have the effect",
    r#"{"tag":"string","at":"[x,y,z]","forward?":"[x,y,z]"}"#,
    r#"{"tag":"string","at":"[x,y,z]","forward":"[x,y,z]"}"#,
    r#"{"tag":"effe:invented\\burst","at":[0,0,1]}"#,
);

fn invalid(message: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, message)
}

fn refused(e: impl ToString) -> agent_proto::RpcError {
    err(code::REFUSED, e.to_string())
}

/// A param as one of the document's own types.
pub(super) fn typed<T: DeserializeOwned>(p: &P, key: &str) -> Result<T, agent_proto::RpcError> {
    let v = p.get(key).cloned().unwrap_or(Value::Null);
    serde_json::from_value(v).map_err(|e| invalid(format!("{key}: {e}")))
}

fn open(app: &mut App, p: &P) -> Result<(TagId, EffectTag), agent_proto::RpcError> {
    let tag = tag_fields::resolve(app, p)?;
    Ok((tag, app.effect(tag).map_err(refused)?))
}

fn timeline(app: &mut App, p: &P) -> Reply {
    let (_, effect) = open(app, p)?;
    let line = effect.timeline(&|r| app.effect_lasts(r)).map_err(refused)?;
    let mut out = serde_json::to_value(line).map_err(|e| err(code::FAILED, e.to_string()))?;
    out["tag"] = json!(p.str("tag")?);
    out["fields"] = json!(effect.effect_fields());
    out["notes"] = json!(effect.notes().map_err(refused)?);
    out["needs"] = json!(app.effect_needs(&effect).map_err(refused)?);
    Ok(out)
}

/// Steps along a curve that is drawn.
const STEPS: usize = 33;

fn curve(effect: &EffectTag, id: CurveId) -> Reply {
    let view = effect.curve(id).map_err(refused)?;
    let mut out = serde_json::to_value(view).map_err(|e| err(code::FAILED, e.to_string()))?;
    out["line"] = json!(effect.line(id, STEPS).map_err(refused)?);
    Ok(out)
}

fn curves(
    effect: &EffectTag,
    item: ItemId,
    emitter: Option<usize>,
) -> Result<Vec<Value>, agent_proto::RpcError> {
    let names: &[CurveName] = if emitter.is_some() {
        &CurveName::EMITTER
    } else {
        &CurveName::BEAM
    };
    names
        .iter()
        .map(|&curve_name| {
            curve(
                effect,
                CurveId {
                    item,
                    emitter,
                    curve: curve_name,
                },
            )
        })
        .collect()
}

fn item(app: &mut App, p: &P) -> Reply {
    let id: ItemId = typed(p, "item")?;
    let (_, effect) = open(app, p)?;
    let kind = effect.kind(id).map_err(refused)?;
    let mut emitters = Vec::new();
    if id.list == List::Particles {
        let line = effect.timeline(&|_| None).map_err(refused)?;
        let count = line
            .items
            .iter()
            .find(|i| i.id == id)
            .map_or(0, |i| i.emitters);
        for i in 0..count {
            let view = effect.emitter(id, i).map_err(refused)?;
            emitters.push(json!({
                "movement": view.movement,
                "fields": view.fields,
                "curves": curves(&effect, id, Some(i))?,
            }));
        }
    }
    let own = if id.list == List::Beams {
        curves(&effect, id, None)?
    } else {
        Vec::new()
    };
    Ok(json!({
        "tag": p.str("tag")?,
        "item": id,
        "kind": kind,
        "fields": effect.fields(id).map_err(refused)?,
        "curves": own,
        "emitters": emitters,
    }))
}

/// The notes of the effect as an edit left it.
fn notes(app: &App, tag: TagId) -> Result<Value, agent_proto::RpcError> {
    let failed = |e: String| err(code::FAILED, e);
    let notes = app.effect(tag).map_err(failed)?.notes();
    Ok(json!(notes.map_err(|e| failed(e.to_string()))?))
}

fn edit(app: &mut App, p: &P) -> Reply {
    let edits: Vec<Edit> = typed(p, "edits")?;
    let run = p.opt_u64("run")?;
    let tag = tag_fields::resolve(app, p)?;
    let items = app.edit_effect(tag, &edits, run).map_err(refused)?;
    let done: Vec<String> = edits.iter().map(Edit::label).collect();
    Ok(json!({"tag": p.str("tag")?, "done": done, "items": items, "notes": notes(app, tag)?}))
}

fn copy(app: &mut App, p: &P) -> Reply {
    let items: Vec<ItemId> = typed(p, "items")?;
    let tag = tag_fields::resolve(app, p)?;
    let copied = app.copy_effect_items(tag, &items).map_err(refused)?;
    Ok(json!({"copied": copied}))
}

fn paste(app: &mut App, p: &P) -> Reply {
    let at: Place = typed(p, "at")?;
    let what = if p.has("template") {
        Paste::Template(typed(p, "template")?)
    } else {
        Paste::Copied
    };
    let tag = tag_fields::resolve(app, p)?;
    let items = app.paste_effect(tag, what, at).map_err(refused)?;
    Ok(json!({"tag": p.str("tag")?, "items": items, "notes": notes(app, tag)?}))
}

fn wants(template: Template) -> Result<Vec<Value>, agent_proto::RpcError> {
    let wants = template.wants().map_err(refused)?;
    Ok(wants
        .iter()
        .map(|(item, what)| json!({"item": item, "what": what}))
        .collect())
}

fn start(app: &mut App, p: &P) -> Reply {
    let template: Template = typed(p, "template")?;
    let tag = tag_fields::resolve(app, p)?;
    app.start_effect(tag, template).map_err(refused)?;
    Ok(json!({"tag": p.str("tag")?, "wants": wants(template)?, "notes": notes(app, tag)?}))
}

fn fit(app: &mut App, p: &P) -> Reply {
    let at: CurveId = typed(p, "at")?;
    let shape: Shape = typed(p, "shape")?;
    let (_, mut effect) = open(app, p)?;
    let was = effect.function(at).map_err(refused)?;
    let written = effect_edit::fit(&shape, &was, at.curve.carries()).map_err(refused)?;
    effect.apply(&Edit::Curve { at, shape }).map_err(refused)?;
    let made = effect.curve(at).map_err(refused)?;
    let line = effect.line(at, STEPS).map_err(refused)?;
    Ok(json!({"shape": made.shape, "off": written.off, "line": line}))
}

fn kinds() -> Reply {
    const ALL: [Kind; 11] = [
        Kind::Particles,
        Kind::Sound,
        Kind::Light,
        Kind::Flare,
        Kind::Decal,
        Kind::Object,
        Kind::Damage,
        Kind::LightVolume,
        Kind::Trail,
        Kind::Beam,
        Kind::Push,
    ];
    let names = |list: &[CurveName]| -> Vec<Value> {
        list.iter()
            .map(|c| json!({"curve": c, "label": c.label()}))
            .collect()
    };
    let templates = Template::ALL
        .iter()
        .map(|t| Ok(json!({"template": t, "label": t.label(), "wants": wants(*t)?})))
        .collect::<Result<Vec<Value>, agent_proto::RpcError>>()?;
    Ok(json!({
        "kinds": ALL.iter().map(|k| json!({"kind": k, "label": k.label(), "takes": k.takes()})).collect::<Vec<_>>(),
        "templates": templates,
        "inputs": INPUTS,
        "emitter_curves": names(&CurveName::EMITTER),
        "beam_curves": names(&CurveName::BEAM),
        "waves": WAVES,
    }))
}

/// Plays `tag` in the paired game at `at`: what `effect.fire` and the Effect
/// screen's Play here both do. The call is made on a connection of its own,
/// as the previews' are, and answers on the game's next tick.
pub(crate) fn fire_on(app: &App, tag: TagId, at: [f32; 3], forward: Option<[f32; 3]>) -> Reply {
    use agent_proto::{CallError, Client};
    use std::time::Duration;

    const GAME_METHOD: &str = "effect.play";
    const PATIENCE: Option<Duration> = Some(Duration::from_secs(5));
    let entry = app.shown_tags().tag(tag).ok_or_else(|| refused("the open level does not have it"))?;
    if entry.group != effect_edit::EFFE {
        return Err(invalid("tag: only an effect (effe) is played this way"));
    }
    let mut params = json!({"effect": entry.name, "at": at});
    if let Some(forward) = forward {
        params["forward"] = json!(forward);
    }
    let (endpoint, paused) = super::preview::paired(app)?;
    if paused {
        return Err(refused("the game is paused: resume it, then play the effect"));
    }
    let lost = |e: String| refused(format!("the connected game at {endpoint}: {e}"));
    let mut client = Client::connect_with_timeout(&endpoint, PATIENCE).map_err(|e| lost(e.to_string()))?;
    client.set_timeout(PATIENCE).map_err(|e| lost(e.to_string()))?;
    client.call(GAME_METHOD, params).map_err(|e| match e {
        CallError::Rpc(e) if e.code == agent_proto::code::METHOD_NOT_FOUND => {
            refused("this game is of a build that cannot play an effect on request: build it again")
        }
        CallError::Rpc(e) => refused(format!("the game did not play it: {}", e.message)),
        e => lost(e.to_string()),
    })
}

fn fire(app: &mut App, p: &P) -> Reply {
    let at: [f32; 3] = typed(p, "at")?;
    let forward: Option<[f32; 3]> = typed(p, "forward")?;
    let tag = tag_fields::resolve(app, p)?;
    let played = fire_on(app, tag, at, forward)?;
    Ok(json!({"tag": p.str("tag")?, "at": played["at"], "forward": played["forward"]}))
}

impl Provider for Effect {
    fn methods(&self) -> Vec<MethodDef> {
        vec![TIMELINE, ITEM_READ, EDIT, COPY, PASTE, START, FIT, KINDS, FIRE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::EFFECT_TIMELINE => timeline(app, &p),
            m::EFFECT_ITEM => item(app, &p),
            m::EFFECT_EDIT => edit(app, &p),
            m::EFFECT_COPY => copy(app, &p),
            m::EFFECT_PASTE => paste(app, &p),
            m::EFFECT_START => start(app, &p),
            m::EFFECT_FIT => fit(app, &p),
            m::EFFECT_KINDS => kinds(),
            m::EFFECT_FIRE => fire(app, &p),
            _ => return None,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests;
