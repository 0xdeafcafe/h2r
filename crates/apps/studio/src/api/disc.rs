//! The Disc browser's search, selection, bookmarks and reference lists.
use agent_proto::RpcError;
use map::TagId;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::app::{
    Action, App,
    disc::DiscAction,
    disc_search::{DiscTag, Grouping, Reference},
    tag_api,
};

pub(super) struct Disc;

impl Provider for Disc {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::DISC_SEARCH,
                "Find tags across the source and set the Disc browser's query and grouping.",
                r#"{"query?":"string","grouping?":"folders|kind|level|used_by","any?":"boolean","limit?":"integer"}"#,
                r#"{"query":"string","grouping":"string","any":"boolean","total":"integer","tags":"[tag]","groups":"{label:[tag]}","problems":"[string]"}"#,
                r#"{"query":"group:weap","grouping":"kind"}"#,
            ),
            def(
                m::DISC_VALUES,
                "Search decoded field values, including list elements, across the source. `group:weap`, `in:lockout` and `field:speed` in the query keep to a class, a level or a field; `field:` with no words lists every tag that sets it.",
                r#"{"query":"string","any?":"boolean"}"#,
                r#"{"hits":"[{map,tag,name,group,path,field,value,display,target}]","truncated":"boolean","problems":"[string]"}"#,
                r#"{"query":"blaster"}"#,
            ),
            def(
                m::DISC_OPEN,
                "Inspect a search result or reference in its map. A field path focuses the matching row.",
                r#"{"map?":"string","tag":"integer or shown tag name","field?":"string"}"#,
                r#"{"map":"string","tag":"integer","group":"string","name":"string","path":"string","field":"string|null"}"#,
                r#"{"tag":"scnr"}"#,
            ),
            def(
                m::DISC_FAVOURITE,
                "Save or remove a favourite in the inspected map.",
                r#"{"tag":"integer or shown tag name","on":"boolean"}"#,
                r#"{"favourite":"boolean"}"#,
                r#"{"tag":"scnr","on":true}"#,
            ),
            def(
                m::DISC_SAVED,
                "List favourites and recent tags for this source, with map-qualified destinations.",
                "{}",
                r#"{"favourites":"[tag]","recents":"[tag]"}"#,
                "null",
            ),
            def(
                m::DISC_REFERENCES,
                "List Uses and Used by, with each referring field and its tag destination.",
                r#"{"map?":"string","tag":"integer or shown tag name"}"#,
                r#"{"uses":"[{map,tag,name,group,path,field,focus}]","used_by":"[{map,tag,name,group,path,field,focus}]","incomplete":"boolean"}"#,
                r#"{"tag":"scnr"}"#,
            ),
            def(
                m::DISC_UNREFERENCED,
                "Find tags with no known incoming reference in their map.",
                r#"{"query?":"string","limit?":"integer"}"#,
                r#"{"total":"integer","tags":"[tag]","problems":"[string]","incomplete_maps":"[string]"}"#,
                r#"{"query":"group:weap"}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        if !method.starts_with("disc.") {
            return None;
        }
        app.sync_tags();
        Some(call(app, method, &P(params)))
    }
}

fn invalid(why: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, why)
}

fn tag_json(t: &DiscTag) -> Value {
    json!({"map":t.map, "tag":t.tag, "group":t.group, "name":t.name, "path":t.path})
}

fn apply(app: &mut App, action: DiscAction) -> Result<(), RpcError> {
    app.perform(Action::Disc(action), false)
        .map(|_| ())
        .map_err(super::scenario::refused)
}

fn destination(app: &App, p: &P) -> Result<(String, TagId), RpcError> {
    let shown = app.shown_map_name();
    let map = p
        .opt_str("map")?
        .or(shown)
        .ok_or_else(|| err(code::NO_DOCUMENT, "Choose a map first"))?;
    let want = p.get("tag").ok_or_else(|| invalid("A tag is required"))?;
    let id = if shown.is_some_and(|s| map.eq_ignore_ascii_case(s)) {
        tag_api::lookup(app.shown_tags(), want).map_err(invalid)?
    } else {
        TagId(
            want.as_u64()
                .and_then(|n| n.try_into().ok())
                .ok_or_else(|| invalid("Use the map and numeric tag returned by disc.search"))?,
        )
    };
    Ok((map.to_owned(), id))
}

fn limit(p: &P) -> Result<usize, RpcError> {
    Ok(p.opt_usize("limit")?.unwrap_or(200))
}

fn call(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::DISC_SEARCH => {
            let query = p.opt_str("query")?.unwrap_or(&app.disc.query).to_owned();
            let any = if p.has("any") {
                p.bool("any")?
            } else {
                app.disc.any
            };
            let grouping = match p.opt_str("grouping")? {
                None => app.disc.grouping,
                Some(key) => {
                    Grouping::parse(key).ok_or_else(|| invalid("Unknown Disc grouping"))?
                }
            };
            let limit = limit(p)?;
            apply(app, DiscAction::Search { query, any })?;
            apply(app, DiscAction::Group(grouping))?;
            let mut cache = app.disc_index.borrow_mut();
            let index = cache.index(app);
            let hits = index.search(&app.disc.query, any);
            let page = &hits[..hits.len().min(limit)];
            let groups = index
                .groups(app, page, grouping)
                .map_err(|e| err(code::REFUSED, e))?;
            let groups: serde_json::Map<String, Value> = groups
                .into_iter()
                .map(|(name, ids)| {
                    (
                        name,
                        Value::Array(ids.iter().map(|&i| tag_json(&index.rows[i])).collect()),
                    )
                })
                .collect();
            Ok(
                json!({"query":app.disc.query, "any":any, "grouping":grouping.as_str(), "total":hits.len(),
                "tags":page.iter().map(|&i| tag_json(&index.rows[i])).collect::<Vec<_>>(), "groups":groups,
                "problems":index.problems}),
            )
        }
        m::DISC_VALUES => {
            let query = p.str("query")?.to_owned();
            let any = p.bool("any")?;
            apply(app, DiscAction::Search { query, any })?;
            let results =
                crate::app::disc_values::search(app, &app.disc.query, any, 200).map_err(invalid)?;
            let reply = results.json();
            app.disc.values = Some(results);
            Ok(reply)
        }
        m::DISC_OPEN => {
            let (map, tag) = destination(app, p)?;
            let field = p.opt_str("field")?.map(str::to_owned);
            apply(
                app,
                DiscAction::Open {
                    map: map.clone(),
                    tag,
                    field: field.clone(),
                },
            )?;
            let t = app.shown_tags().tag(tag).expect("opened tag");
            Ok(
                json!({"map":map,"tag":tag.0,"name":tag_api::display_name(app.shown_tags(), tag),
                "group":crate::app::kinds::group_id(t.group),"path":t.name,"field":field}),
            )
        }
        m::DISC_FAVOURITE => {
            let (_, tag) = destination(app, p)?;
            let on = p
                .get("on")
                .and_then(Value::as_bool)
                .ok_or_else(|| invalid("on requires a boolean"))?;
            apply(app, DiscAction::Favourite { tag, on })?;
            Ok(json!({"favourite":app.tag_is_favourite(tag)}))
        }
        m::DISC_SAVED => {
            let mut cache = app.disc_index.borrow_mut();
            let index = cache.index(app);
            let saved = |recent| {
                app.disc_saved_tags(recent, index)
                    .into_iter()
                    .filter_map(|(map, tag)| index.row_for(&map, tag.0))
                    .map(|i| tag_json(&index.rows[i]))
                    .collect::<Vec<_>>()
            };
            Ok(json!({"favourites":saved(false),"recents":saved(true)}))
        }
        m::DISC_REFERENCES => {
            let (map, tag) = destination(app, p)?;
            let mut cache = app.disc_index.borrow_mut();
            let index = cache.index(app);
            let i = index
                .row_for(&map, tag.0)
                .ok_or_else(|| invalid("Tag is missing from this map"))?;
            let links = index
                .references(app, i)
                .map_err(|e| err(code::REFUSED, e))?;
            let rows = |refs: &[Reference], incoming: bool| {
                refs.iter()
                    .map(|r| {
                        let mut t = tag_json(&index.rows[r.row]);
                        t["field"] = json!(r.field);
                        t["focus"] = json!(r.focus().filter(|_| incoming));
                        t
                    })
                    .collect::<Vec<_>>()
            };
            Ok(
                json!({"uses":rows(&links.uses, false),"used_by":rows(&links.used_by, true),"incomplete":links.incomplete}),
            )
        }
        m::DISC_UNREFERENCED => {
            let mut cache = app.disc_index.borrow_mut();
            let index = cache.index(app);
            let hits = index.search(p.opt_str("query")?.unwrap_or(""), false);
            let ids = index
                .unreferenced(app, &hits)
                .map_err(|e| err(code::REFUSED, e))?;
            let tags = ids
                .iter()
                .take(limit(p)?)
                .map(|&i| tag_json(&index.rows[i]))
                .collect::<Vec<_>>();
            Ok(
                json!({"total":ids.len(),"tags":tags,"problems":index.problems,"incomplete_maps":index.incomplete_maps()}),
            )
        }
        _ => Err(err(code::METHOD_NOT_FOUND, method)),
    }
}
