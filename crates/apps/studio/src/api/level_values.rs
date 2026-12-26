//! `tag.level.*`: a tag's values for the open level alone, over its values
//! everywhere (`app/level_values.rs`; docs/apps/studio/editor-tags.md,
//! "Everywhere, or one level"). `tag.set` takes `for` to say which one
//! value; `tag.data` gives each row its `level`.
use std::collections::BTreeMap;

use map::TagId;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::tag_fields::{resolve, sync_open_tags};
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::level_values::{self, FieldValues, Reach};
use crate::app::{edit_lines, tag_api};
use crate::fields::row;

/// The provider.
#[derive(Default)]
pub struct LevelValues;

const READ: MethodDef = def(
    m::TAG_LEVEL_READ,
    "A field's value on the open level (`here`: what the tab shows) and on every other map (`everywhere`), with the disc's. `for` is whose value `here` is: `level` (this level's own), `everywhere`, or null for the disc's. `text` is the row's grey words, only for a level's own. `everywhere` is null where it cannot be told, with `why` (an entry of a list this level has its own entries in). Angles in degrees",
    r#"{"tag":"string|integer","path":"string (a tag.set path)"}"#,
    r#"{"tag":"string","path":"string","words":"string","here":"any","everywhere":"any|null","disc":"any","for":"level|everywhere|null","text":"string|null","why":"string|null","unsaved":"boolean","package":"string|null","patch":"string|null","unit?":"string"}"#,
    r#"{"tag":"weap","path":"speed"}"#,
);

const LIST: MethodDef = def(
    m::TAG_LEVEL_LIST,
    "Every value of the open level's own, saved or not, of one tag or of all: each as tag.level.read answers it, by tag and path. `tags` counts them by tag, for the dot a tag with any has",
    r#"{"tag?":"string|integer"}"#,
    r#"{"map":"string","values":"[tag.level.read]","tags":"{tag: count}"}"#,
    r#"{}"#,
);

const REACH: MethodDef = def(
    m::TAG_LEVEL_REACH,
    "What the next edits are for, as the tag's header says it: `everywhere`, or `level` for the open level alone. The last choice made for the level, else where the bench's edits go",
    r#"{"tag?":"string|integer"}"#,
    r#"{"map":"string","reach":"everywhere|level","label":"string","choices":"[{reach,label}]"}"#,
    r#"{}"#,
);

const CHOOSE: MethodDef = def(
    m::TAG_LEVEL_CHOOSE,
    "Choose what the next edits on the open level are for. Edits made before stay for what they were made for, and a field with a value of this level's own keeps it: an edit changes that value until tag.level.move moves it",
    r#"{"reach":"everywhere|level"}"#,
    r#"{"map":"string","reach":"everywhere|level","label":"string","choices":"[{reach,label}]"}"#,
    r#"{"reach":"everywhere"}"#,
);

const CLEAR: MethodDef = def(
    m::TAG_LEVEL_CLEAR,
    "Take the open level's own value of a field away: it is what it is everywhere again. One undo step, saved with the draft",
    r#"{"tag":"string|integer","path":"string"}"#,
    r#"{"tag":"string","path":"string","words":"string","here":"any","everywhere":"any|null","disc":"any","for":"level|everywhere|null","text":"string|null","why":"string|null","unsaved":"boolean","package":"string|null","patch":"string|null","unit?":"string"}"#,
    r#"{"tag":"weap","path":"speed"}"#,
);

const MOVE: MethodDef = def(
    m::TAG_LEVEL_MOVE,
    "Move a field's value from the open level to everywhere, or back to the level alone. An unsaved value is filed there at Save (`saved` false). A saved one moves in its package at once, whole or not at all: `change` names the step in the package's history, which takes it back. Moved to everywhere, it replaces the value everywhere had; other levels keep values of their own",
    r#"{"tag":"string|integer","path":"string","to":"everywhere|level"}"#,
    r#"{"tag":"string","path":"string","words":"string","here":"any","everywhere":"any|null","disc":"any","for":"level|everywhere|null","text":"string|null","why":"string|null","unsaved":"boolean","package":"string|null","patch":"string|null","unit?":"string","saved":"boolean","change":"{package,id,name}|null"}"#,
    r#"{"tag":"weap","path":"speed","to":"everywhere"}"#,
);

impl Provider for LevelValues {
    fn methods(&self) -> Vec<MethodDef> {
        vec![READ, LIST, REACH, CHOOSE, CLEAR, MOVE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::TAG_LEVEL_READ => read(app, &p),
            m::TAG_LEVEL_LIST => list(app, &p),
            m::TAG_LEVEL_REACH => reach(app, &p),
            m::TAG_LEVEL_CHOOSE => choose(app, &p),
            m::TAG_LEVEL_CLEAR => clear(app, &p),
            m::TAG_LEVEL_MOVE => shift(app, &p),
            _ => return None,
        })
    }
}

fn refused(e: String) -> agent_proto::RpcError {
    err(code::REFUSED, e)
}

/// `everywhere` or `level`, as param `key` says it.
pub(super) fn reach_param(p: &P, key: &str) -> Result<Option<Reach>, agent_proto::RpcError> {
    p.opt_str(key)?
        .map(|s| {
            level_values::from_word(s)
                .ok_or_else(|| err(code::INVALID_PARAMS, format!("{key}: everywhere or level, not {s:?}")))
        })
        .transpose()
}

/// A field's values as [`READ`] answers them, an angle's in degrees.
fn row_json(app: &App, v: &FieldValues) -> Value {
    let angle = tag_api::resolve(app.shown_tags(), v.tag, &v.path).is_ok_and(|(_, _, f)| row::is_angle(&f));
    let shown = |x: &Value| if angle { row::degrees_json(x) } else { x.clone() };
    let v = FieldValues { here: shown(&v.here), everywhere: v.everywhere.as_ref().map(shown), disc: shown(&v.disc), ..v.clone() };
    let mut out = json!({
        "tag": v.tag_ref,
        "path": v.path,
        "words": crate::app::field_addr::FieldPath::new(v.path.as_str()).words(),
        "here": v.here,
        "everywhere": v.everywhere,
        "disc": v.disc,
        "for": v.reach.map(level_values::word),
        "text": v.words(),
        "why": v.why,
        "unsaved": v.unsaved,
        "package": v.package,
        "patch": v.patch,
    });
    if angle {
        out["unit"] = json!("degrees");
    }
    out
}

/// The `level` of each of a tag's rows that has one, by the row's path.
pub(super) fn of_rows(app: &mut App, tag: TagId) -> BTreeMap<String, Value> {
    let values = app.level_values(Some(tag)).unwrap_or_default();
    values.iter().map(|v| (v.path.clone(), row_json(app, v))).collect()
}

fn read(app: &mut App, p: &P) -> Reply {
    let tag = resolve(app, p)?;
    let v = app.field_values(tag, p.str("path")?).map_err(refused)?;
    Ok(row_json(app, &v))
}

fn shown_map(app: &mut App) -> Result<String, agent_proto::RpcError> {
    if app.browsing().is_none() {
        sync_open_tags(app)?;
    }
    app.map_of(app.shown_of()).ok_or_else(|| err(code::NO_DOCUMENT, "open a map first"))
}

fn list(app: &mut App, p: &P) -> Reply {
    let map = shown_map(app)?;
    let only = if p.has("tag") { Some(resolve(app, p)?) } else { None };
    let values = app.level_values(only).map_err(refused)?;
    let mut tags: BTreeMap<&str, usize> = BTreeMap::new();
    for v in &values {
        *tags.entry(v.tag_ref.as_str()).or_default() += 1;
    }
    let rows: Vec<Value> = values.iter().map(|v| row_json(app, v)).collect();
    Ok(json!({ "map": map, "values": rows, "tags": tags }))
}

fn reach_json(app: &App, map: &str, tag: &str) -> Value {
    let r = app.reach_in_force(app.shown_of(), tag);
    let choice = |r| json!({ "reach": level_values::word(r), "label": level_values::label(r, map) });
    json!({
        "map": map,
        "reach": level_values::word(r),
        "label": level_values::label(r, map),
        "choices": [choice(Reach::Everywhere), choice(Reach::Level)],
    })
}

fn reach(app: &mut App, p: &P) -> Reply {
    let map = shown_map(app)?;
    let tag = if p.has("tag") {
        let id = resolve(app, p)?;
        edit_lines::tag_ref(app.shown_tags(), id).unwrap_or_default()
    } else {
        String::new()
    };
    Ok(reach_json(app, &map, &tag))
}

fn choose(app: &mut App, p: &P) -> Reply {
    let map = shown_map(app)?;
    let r = reach_param(p, "reach")?.ok_or_else(|| err(code::INVALID_PARAMS, "reach: everywhere or level"))?;
    app.set_reach(r).map_err(refused)?;
    Ok(reach_json(app, &map, ""))
}

fn clear(app: &mut App, p: &P) -> Reply {
    let tag = resolve(app, p)?;
    let v = app.level_clear(tag, p.str("path")?).map_err(refused)?;
    Ok(row_json(app, &v))
}

fn shift(app: &mut App, p: &P) -> Reply {
    let tag = resolve(app, p)?;
    let to = reach_param(p, "to")?.ok_or_else(|| err(code::INVALID_PARAMS, "to: everywhere or level"))?;
    let (v, change) = app.level_move(tag, p.str("path")?, to).map_err(refused)?;
    let mut out = row_json(app, &v);
    out["saved"] = json!(!v.unsaved);
    out["change"] = json!(change);
    Ok(out)
}
