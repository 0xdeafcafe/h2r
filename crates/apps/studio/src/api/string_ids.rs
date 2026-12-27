//! `string_id.*`: every name (string ID) of the map shown, where it comes
//! from and what uses it, and a new, renamed or merged one everywhere in
//! one undo step (`app::string_ids`; docs/apps/studio/string-ids.md).
//! `strings.*` is another thing: the text the game shows players.
use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::tag_fields::{resolve, sync_open_tags};
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::string_ids::{self as names, Asked, Only, Origin, Plan};
use crate::app::tag_api;

/// Rows a page has when no limit is asked, and the most it may.
const PAGE: usize = 200;
const MOST: usize = 5000;

const LIST: MethodDef = def(
    m::STRING_ID_LIST,
    "Every name (string ID) of the map shown: `from` says whether it is the game's (in the map's own table) or yours (added since, saved with the map), `uses` how many tag fields hold it. `query` ranks as the field's box does (exact, prefix, word, inside); no query lists by name. `used` false lists the names nothing holds. `sort` uses puts the most used first",
    r#"{"query?":"string","from?":"game|yours","used?":"boolean","sort?":"name|uses","offset?":"integer","limit?":"integer (default 200, max 5000)"}"#,
    r#"{"game":"integer (names of the map's own)","yours":"integer (names added)","matched":"integer","offset":"integer","names":"[{name,value,from:game|yours,uses}]","truncated":"boolean"}"#,
    "{}",
);

const USES: MethodDef = def(
    m::STRING_ID_USES,
    "What uses a name: each tag field that holds it, with its tag.set `path` and the place in words, and `joins`, the kinds of field the name ties together (a seat's label and an animation mode of the same name), the most used first. `read_only` says why a field cannot be changed here. `unread` counts tags whose data is in a shared map: what they use is not known",
    r#"{"name":"string","offset?":"integer","limit?":"integer (default 200, max 5000)"}"#,
    r#"{"name":"string","value":"string","from":"game|yours","count":"integer","tags":"integer","joins":"[{group,path,label,count}]","uses":"[{tag,group,name,display_name,path,place,read_only?}]","truncated":"boolean","unread":"integer"}"#,
    r#"{"name":"brand_new"}"#,
);

const NEW: MethodDef = def(
    m::STRING_ID_NEW,
    "Add a name to the map with no field using it yet, as one undo step. REFUSED when the map has it, or it cannot be a string ID (empty, a control character, a space at either end, 128 bytes or more). A name no field uses is kept in a saved map, not in a package",
    r#"{"name":"string"}"#,
    r#"{"name":"string","value":"string","from":"yours","uses":"integer"}"#,
    r#"{"name":"another_name"}"#,
);

const CHANGE: &str = r#"{"preview":"boolean","to":"string","added":"boolean (the name is new to the map)","changed":"integer (fields)","tags":"integer (tags they are in)","uses":"[{tag,group,name,display_name,path,place}] (the first 200 fields)","kept":"[{tag,group,name,display_name,path,place,why}] (fields that keep the old name, the first 200)","sorted?":"integer (lists put back in the order the game searches them in)","warnings":"[{kind:kept|clash|built|code,text,count,uses}]","unread":"integer (tags whose data is in a shared map, not looked in)"}"#;

const RENAME: MethodDef = def(
    m::STRING_ID_RENAME,
    "Give every field that holds a name a new one, as one undo step: what joined by the old name joins by the new. The new name is added to the map; one the map already has is REFUSED (string_id.merge). `tag`, and `path` in it, change only that tag's or that field's, and may name one the map has. Lists the game searches by name are put back in order. `warnings`: kept (fields left with the old name, which no longer match), clash (two entries of a list with one name), built (longer names with this one in them, which stay), code (a marker the game's own code looks for). `preview` answers the same and changes nothing",
    r#"{"from":"string","to":"string","tag?":"string|integer","path?":"string (a field of the tag)","preview?":"boolean"}"#,
    CHANGE,
    r#"{"from":"brand_new","to":"newer_name"}"#,
);

const MERGE: MethodDef = def(
    m::STRING_ID_MERGE,
    "Give every field that holds one of several names the one name `into`, which the map has, as one undo step. The names merged stay in the map's table with nothing using them. Warnings, sorted lists and `preview` as string_id.rename",
    r#"{"from":"[string]","into":"string","preview?":"boolean"}"#,
    CHANGE,
    r#"{"from":["brand_new"],"into":"other_name"}"#,
);

/// The provider of `string_id.*`.
pub struct StringIds;

impl Provider for StringIds {
    fn methods(&self) -> Vec<MethodDef> {
        vec![LIST, USES, NEW, RENAME, MERGE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::STRING_ID_LIST => Some(list(app, &p)),
            m::STRING_ID_USES => Some(uses(app, &p)),
            m::STRING_ID_NEW => Some(new(app, &p)),
            m::STRING_ID_RENAME => Some(rename(app, &p)),
            m::STRING_ID_MERGE => Some(merge(app, &p)),
            _ => None,
        }
    }
}

/// Read the map's tags first, as `tag.*` does.
fn sync(app: &mut App) -> Result<(), RpcError> {
    match app.browsing() {
        Some(_) => Ok(()),
        None => sync_open_tags(app),
    }
}

fn opt_bool(p: &P, key: &str) -> Result<Option<bool>, RpcError> {
    p.has(key).then(|| p.bool(key)).transpose()
}

fn page(p: &P) -> Result<(usize, usize), RpcError> {
    let limit = p.opt_usize("limit")?.unwrap_or(PAGE);
    if !(1..=MOST).contains(&limit) {
        return Err(err(code::INVALID_PARAMS, format!("limit: 1 to {MOST}")));
    }
    Ok((p.opt_usize("offset")?.unwrap_or(0), limit))
}

fn hex(value: u32) -> String {
    format!("{value:#010x}")
}

fn name_json(n: &names::Name) -> Value {
    json!({ "name": n.text, "value": hex(n.value), "from": n.from.id(), "uses": n.uses })
}

fn list(app: &mut App, p: &P) -> Reply {
    sync(app)?;
    let asked = Asked {
        query: p.opt_str("query")?.unwrap_or_default(),
        from: match p.opt_str("from")? {
            None => None,
            Some("game") => Some(Origin::Game),
            Some("yours") => Some(Origin::Yours),
            Some(other) => return Err(err(code::INVALID_PARAMS, format!("from: game or yours, not {other:?}"))),
        },
        used: opt_bool(p, "used")?,
        by_uses: match p.opt_str("sort")? {
            None | Some("name") => false,
            Some("uses") => true,
            Some(other) => return Err(err(code::INVALID_PARAMS, format!("sort: name or uses, not {other:?}"))),
        },
    };
    let (offset, limit) = page(p)?;
    let doc = app.shown_tags();
    let found = names::names(doc, &asked, &doc.string_uses());
    let yours = doc.new_strings().len();
    Ok(json!({
        "game": names::count(doc) - yours,
        "yours": yours,
        "matched": found.len(),
        "offset": offset,
        "names": found.iter().skip(offset).take(limit).map(name_json).collect::<Vec<_>>(),
        "truncated": found.len() > offset.saturating_add(limit),
    }))
}

fn uses(app: &mut App, p: &P) -> Reply {
    sync(app)?;
    let doc = app.shown_tags();
    let name = names::name(doc, p.str("name")?).map_err(|e| err(code::INVALID_PARAMS, e))?;
    let (offset, limit) = page(p)?;
    let index = doc.string_uses();
    let all = index.uses(name.value);
    let rows: Vec<Value> = all
        .iter()
        .skip(offset)
        .take(limit)
        .map(|u| {
            let mut row = u.json(doc);
            if let Some(why) = doc.write_refusal(u.tag, u.address, 4, true) {
                row["read_only"] = json!(why);
            }
            row
        })
        .collect();
    let joins: Vec<Value> = names::joins(doc, all)
        .into_iter()
        .map(|(group, path, count)| {
            let label = names::words(&path);
            json!({ "group": group, "path": path, "label": label, "count": count })
        })
        .collect();
    let mut out = name_json(&name);
    out["uses"] = json!(rows);
    out["count"] = json!(all.len());
    out["tags"] = json!(names::tags_of(all));
    out["joins"] = json!(joins);
    out["truncated"] = json!(all.len() > offset.saturating_add(limit));
    out["unread"] = json!(index.unread);
    Ok(out)
}

fn new(app: &mut App, p: &P) -> Reply {
    sync(app)?;
    let text = p.str("name")?;
    app.string_add(text).map_err(|e| err(code::REFUSED, e))?;
    let name = names::name(app.shown_tags(), text).map_err(|e| err(code::FAILED, e))?;
    Ok(name_json(&name))
}

fn rename(app: &mut App, p: &P) -> Reply {
    sync(app)?;
    let from = p.str("from")?.to_owned();
    let only = match (p.has("tag"), p.opt_str("path")?) {
        (false, None) => Only::default(),
        (false, Some(_)) => return Err(err(code::INVALID_PARAMS, "path: a field of `tag`, which is not given")),
        (true, path) => {
            let tag = resolve(app, p)?;
            let address = path
                .map(|path| {
                    tag_api::resolve(app.shown_tags(), tag, path)
                        .map(|(at, _, f)| at + f.offset)
                        .map_err(|e| err(code::INVALID_PARAMS, format!("{path}: {e}")))
                })
                .transpose()?;
            Only { tag: Some(tag), address }
        }
    };
    change(app, p, &[from], p.str("to")?, false, only)
}

fn merge(app: &mut App, p: &P) -> Reply {
    sync(app)?;
    let from: Option<Vec<String>> = p
        .get("from")
        .and_then(Value::as_array)
        .and_then(|a| a.iter().map(|v| v.as_str().map(str::to_owned)).collect());
    let from = from.ok_or_else(|| err(code::INVALID_PARAMS, "from: a list of names"))?;
    change(app, p, &from, p.str("into")?, true, Only::default())
}

/// Work the change out, and run it unless `preview` asks what it would do.
fn change(app: &mut App, p: &P, from: &[String], to: &str, merge: bool, only: Only) -> Reply {
    let preview = opt_bool(p, "preview")?.unwrap_or(false);
    let doc = app.shown_tags();
    // A name the map lacks is a wrong call; what the map cannot do is a
    // refusal.
    for f in from {
        names::name(doc, f).map_err(|e| err(code::INVALID_PARAMS, e))?;
    }
    let plan = names::plan(doc, from, to, merge, &only).map_err(|e| err(code::REFUSED, e))?;
    let mut out = plan_json(app, &plan);
    out["preview"] = json!(preview);
    if !preview {
        let done = app.string_apply(&plan).map_err(|e| err(code::REFUSED, e))?;
        out["sorted"] = json!(done.sorted);
    }
    Ok(out)
}

fn plan_json(app: &App, plan: &Plan) -> Value {
    let doc = app.shown_tags();
    json!({
        "to": plan.to,
        "added": plan.adds,
        "changed": plan.change.len(),
        "tags": names::tags_of(&plan.change),
        "uses": plan.change.iter().take(PAGE).map(|u| u.json(doc)).collect::<Vec<_>>(),
        "kept": plan.keep.iter().take(PAGE).map(|(u, why)| {
            let mut row = u.json(doc);
            row["why"] = json!(why);
            row
        }).collect::<Vec<_>>(),
        "warnings": plan.warnings.iter().map(|w| w.json(doc)).collect::<Vec<_>>(),
        "unread": doc.string_uses().unread,
    })
}
