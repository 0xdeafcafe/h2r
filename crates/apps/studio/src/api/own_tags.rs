//! `tag.own.*`: a tag of its own for one use on the open level, and back to
//! the shared one (`app/own_tags.rs`; docs/apps/studio/click-to-edit.md,
//! "Only here, everywhere on this map, in every map"). `dry_run` answers
//! what a call would do in the same shape, and does nothing.
use agent_proto::RpcError;
use map::TagId;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::tag_fields::{resolve, sync_open_tags};
use super::{MethodDef, P, Provider, Reply, def, err, params};
use crate::App;
use crate::app::edit_lines;
use crate::app::own_tags::{Back, Look, OwnTag, Plan, Room, Use};

/// The provider.
#[derive(Default)]
pub struct OwnTags;

const READ: MethodDef = def(
    m::TAG_OWN_READ,
    "What on the open level uses a tag, itself or through other tags, and what giving one of them a tag of its own takes. `here` picks the uses that are meant; without it they are those selected on the level, or the only one. `plan` is what tag.own.make would do and `room` the tag memory it needs, with what is left on the original Xbox. Null `plan` comes with `refused`, why. A tag that is this level's own already says which it is a copy of in `shared`",
    r#"{"tag":"string|integer","here?":"[{block,index} or {structure,names,list?}]"}"#,
    r#"{"tag":"string","shared":"string|null","count":"string","uses":"[{kind: placed|structure|level|tag, says, here, takes_own, ...}]","plan":"{alone,others,copies:[{tag,like,bytes}],points:[{tag,path,to}]}|null","refused":"string|null","room":"{needs,limit,left,xbox_left}|null"}"#,
    r#"{"tag":"weap:objects\\test\\rifle","here":[{"block":"weapons","index":0}]}"#,
);

const LIST: MethodDef = def(
    m::TAG_OWN_LIST,
    "Every tag the open level has for itself, by path: the shared tag it is a copy of, and what uses it. `built` ones are in the level's file; the others are the package's to make",
    r#"{}"#,
    r#"{"tags":"[{tag,shared,uses:[string],built}]"}"#,
    r#"{}"#,
);

const MAKE: MethodDef = def(
    m::TAG_OWN_MAKE,
    "Only here: give one use of a tag a copy of its own, with a copy of each tag between them that has to name it, and nothing else. One undo step. Answers the tag to edit from here on. With nothing else on the level that uses the tag (`alone`) nothing is copied: its next edits are for this level alone. Refused by name when the level has no tag memory left for the copies. Not saved: doc.save or tag.save does that",
    r#"{"tag":"string|integer","here?":"[{block,index} or {structure,names,list?}] (default: as tag.own.read)","dry_run?":"boolean"}"#,
    r#"{"dry_run":"boolean","tag":"string (the one to edit)","like":"string","alone":"boolean","others":"integer","copies":"[{tag,like,bytes}]","points":"[{tag,path,to}]","room":"{needs,limit,left,xbox_left}|null"}"#,
    r#"{"tag":"weap:objects\\test\\rifle","here":[{"block":"weapons","index":0}]}"#,
);

const SHARE: MethodDef = def(
    m::TAG_OWN_SHARE,
    "Back to shared: what has the level's own `tag` gets the shared one again, and the copy goes with the copies that were made only to name it. One undo step; the edits of the copy go with it. `stays` are copies a build put in the level's file: nothing uses them any more, and they stay in it",
    r#"{"tag":"string|integer","dry_run?":"boolean"}"#,
    r#"{"dry_run":"boolean","tag":"string","to":"string","drops":"[string]","stays":"[string]","placed":"[{block,index}]","points":"[{tag,path,to}]"}"#,
    r#"{"tag":"weap:halo2\\user\\unsorted-00000001\\objects\\test\\rifle__example"}"#,
);

impl Provider for OwnTags {
    fn methods(&self) -> Vec<MethodDef> {
        vec![READ, LIST, MAKE, SHARE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::TAG_OWN_READ => read(app, &p),
            m::TAG_OWN_LIST => list(app),
            m::TAG_OWN_MAKE => make(app, &p),
            m::TAG_OWN_SHARE => share(app, &p),
            _ => return None,
        })
    }
}

fn refused(e: String) -> RpcError {
    err(code::REFUSED, e)
}

fn key(app: &App, tag: TagId) -> String {
    edit_lines::tag_ref(&app.tags, tag).unwrap_or_else(|| format!("{:#010x}", tag.0))
}

/// The uses `here` names.
fn asked(app: &App, p: &P) -> Result<Option<Vec<Use>>, RpcError> {
    let Some(here) = p.get("here") else { return Ok(None) };
    let all = here.as_array().filter(|all| !all.is_empty());
    let all = all.ok_or_else(|| err(code::INVALID_PARAMS, "here: a list of {block, index} or {structure, names}"))?;
    let one = |of: &Value| -> Result<Use, RpcError> {
        let of = P(of);
        if of.has("block") {
            let (block, index) = of.entry(app)?;
            return Ok(Use::Placed { block, index });
        }
        let tag = |k: &str| {
            let want = of.get(k).ok_or_else(|| err(code::INVALID_PARAMS, format!("here: a {{block, index}}, or a {{structure, names}}: {k} is missing")))?;
            crate::app::tag_api::lookup(&app.tags, want).map_err(|e| err(code::INVALID_PARAMS, format!("here.{k}: {e}")))
        };
        Ok(Use::Structure { tag: tag("structure")?, list: of.opt_str("list")?.unwrap_or("materials").to_owned(), names: tag("names")? })
    };
    all.iter().map(one).collect::<Result<Vec<_>, _>>().map(Some)
}

fn use_json(app: &App, look: &Look, at: usize) -> Value {
    let of = &look.uses[at];
    let mut out = match of {
        Use::Placed { block, index } => json!({"kind": "placed", "block": params::block_name(*block), "index": index}),
        Use::Structure { tag, list, names } => json!({"kind": "structure", "structure": key(app, *tag), "list": list, "names": key(app, *names)}),
        Use::Level { field } => json!({"kind": "level", "field": field}),
        Use::Tag { tag } => json!({"kind": "tag", "tag": key(app, *tag)}),
    };
    out["says"] = json!(look.says[at]);
    out["here"] = json!(look.here.contains(of));
    out["takes_own"] = json!(of.takes_own());
    out
}

fn room_json(room: Option<Room>) -> Value {
    json!(room.map(|r| json!({"needs": r.needs, "limit": r.limit, "left": r.left, "xbox_left": r.xbox_left})))
}

/// The tag `like` is copied as, by its key.
fn copy_key(app: &App, plan: &Plan, like: TagId) -> Option<String> {
    let copy = plan.copies.iter().find(|c| c.like == like)?;
    let group = app.tags.tag(like).map(|t| ::tags::defs::fourcc_text(t.group))?;
    let path = app.own_path_shown(None, &copy.path).unwrap_or_else(|_| copy.path.clone());
    Some(format!("{group}:{path}"))
}

fn plan_json(app: &App, plan: &Plan) -> Value {
    let named = |t: TagId| copy_key(app, plan, t).unwrap_or_else(|| key(app, t));
    json!({
        "alone": plan.others.is_empty(),
        "others": plan.others.len(),
        "copies": plan.copies.iter().map(|c| json!({"tag": named(c.like), "like": key(app, c.like), "bytes": c.bytes})).collect::<Vec<_>>(),
        "points": plan.points.iter().map(|p| json!({"tag": named(p.from), "path": p.path, "to": named(p.to)})).collect::<Vec<_>>(),
    })
}

fn read(app: &mut App, p: &P) -> Reply {
    let tag = resolve(app, p)?;
    let here = asked(app, p)?;
    let look = app.own_look(tag, here.as_deref()).map_err(refused)?;
    Ok(json!({
        "tag": key(app, tag),
        "shared": look.shared.map(|t| key(app, t)),
        "count": look.count(),
        "uses": (0..look.uses.len()).map(|i| use_json(app, &look, i)).collect::<Vec<_>>(),
        "plan": look.plan.as_ref().ok().map(|plan| plan_json(app, plan)),
        "refused": look.plan.as_ref().err(),
        "room": room_json(look.room),
    }))
}

fn list(app: &mut App) -> Reply {
    sync_open_tags(app)?;
    let own = app.own_tags().map_err(refused)?;
    let row = |o: &OwnTag| json!({"tag": key(app, o.tag), "shared": key(app, o.shared), "uses": o.says, "built": o.built});
    Ok(json!({ "tags": own.iter().map(row).collect::<Vec<_>>() }))
}

fn make(app: &mut App, p: &P) -> Reply {
    let dry = p.bool("dry_run")?;
    let tag = resolve(app, p)?;
    let here = asked(app, p)?;
    let look = app.own_look(tag, here.as_deref()).map_err(refused)?;
    let plan = look.plan.as_ref().map_err(|e| refused(e.clone()))?;
    let mut out = plan_json(app, plan);
    out["dry_run"] = json!(dry);
    out["like"] = json!(key(app, tag));
    out["tag"] = json!(copy_key(app, plan, tag).unwrap_or_else(|| key(app, tag)));
    out["room"] = room_json(look.room);
    if !dry {
        let made = app.make_own(tag, here.as_deref()).map_err(refused)?;
        out["tag"] = json!(key(app, made.tag));
    }
    Ok(out)
}

fn share(app: &mut App, p: &P) -> Reply {
    let dry = p.bool("dry_run")?;
    let tag = resolve(app, p)?;
    // Told before it is done: a copy that is gone has no name.
    let back = app.back_look(tag).map_err(refused)?;
    let mut out = back_json(app, &back);
    out["dry_run"] = json!(dry);
    if !dry {
        app.share_again(tag).map_err(refused)?;
    }
    Ok(out)
}

fn back_json(app: &App, back: &Back) -> Value {
    let keys = |tags: &[TagId]| tags.iter().map(|t| key(app, *t)).collect::<Vec<_>>();
    json!({
        "tag": key(app, back.tag),
        "to": key(app, back.to),
        "drops": keys(&back.drops),
        "stays": keys(&back.stays),
        "placed": back.placed().into_iter().map(|(block, index)| json!({"block": params::block_name(block), "index": index})).collect::<Vec<_>>(),
        "points": back.points.iter().map(|p| json!({"tag": key(app, p.from), "path": p.path, "to": key(app, p.to)})).collect::<Vec<_>>(),
    })
}
