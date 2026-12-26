//! The tag page's outline and location for the agent API: `tag.outline`
//! answers one level of the outline as the page draws it
//! (`ui::tags::outline`), and `tag.view`'s `location` is the tab's view
//! (`app::tag_view`): the lens, the selection, the path bar, the scroll
//! and the panes.

use map::TagId;
use serde_json::{Value, json};
use studio_proto::{code, method as m};
use tags::repo::TagKey;

use super::{MethodDef, P, Reply, def, err};
use crate::App;
use crate::app::graph::Address;
use crate::ui::tags::outline;

pub(super) const OUTLINE: MethodDef = def(
    m::TAG_OUTLINE,
    "One level of a tag's outline, as the form lays it out: without `at`, the sections (in storage order, what the type is built on first, or the type's own first while `own_first`, the tab's switch) with their field counts; with `at` (a node's `key`), that node's children: a section's blocks, its folded `Empty lists` and `Unnamed` nodes, a block's shown element, an element's child blocks. Each node has its `key`, `kind` (section, block, element, unnamed, empty), `label`, `count` (fields on a section, elements on a block), `open`, `marked` (unsaved changes inside) and the `path` a click goes to. Reads only: the tab's open nodes are not changed",
    r#"{"tag?":"string|integer","at?":"string (a node key: s:item, b:parts, el:parts)","own_first?":"boolean"}"#,
    r#"{"tag":"string","own_first":"boolean","at":"string|null","nodes":"[{key,depth,kind,label,count,open,marked,path}]"}"#,
    r#"{"tag":"weap","at":"b:parts"}"#,
);

pub(super) fn outline(app: &mut App, p: &P) -> Reply {
    let id = if p.has("tag") {
        super::tag_fields::resolve(app, p)?
    } else {
        app.shown_tags().selected.ok_or_else(|| err(code::INVALID_PARAMS, "tag: select a tag first"))?
    };
    let at = p.opt_str("at")?;
    let own_first = match p.get("own_first") {
        Some(v) => v.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, "own_first: a boolean"))?,
        None => app.tag_views.live.own_first,
    };
    let mut flipped = app.tag_views.live.outline_open.clone();
    if let Some(key) = at
        && !key.starts_with("el:")
        && !outline::is_open(key, &flipped)
        && !flipped.remove(key)
    {
        flipped.insert(key.to_owned());
    }
    let ask = outline::Ask { own_first, flipped: &flipped, shown: &app.tag_fields.form };
    let all = outline::nodes(app.shown_tags(), id, &ask);
    if all.is_empty() {
        return Err(err(code::REFUSED, "ick has no field names for this tag"));
    }
    let level: Vec<&outline::Node> = match at {
        None => all.iter().filter(|n| n.depth == 0).collect(),
        Some(key) => {
            let i = all
                .iter()
                .position(|n| n.key == key)
                .ok_or_else(|| err(code::INVALID_PARAMS, format!("at: no node `{key}` in this tag's outline")))?;
            let depth = all[i].depth;
            all[i + 1..].iter().take_while(|n| n.depth > depth).filter(|n| n.depth == depth + 1).collect()
        }
    };
    Ok(json!({
        "tag": format!("{:#010x}", id.0),
        "own_first": own_first,
        "at": at,
        "nodes": level.iter().map(|n| n.json()).collect::<Vec<_>>(),
    }))
}

/// `tag.view`'s `location`: the view of the tab showing `tag`, in front or
/// parked; null for a tag no tab has shown.
pub(super) fn location(app: &App, tag: TagId) -> Value {
    let Some(t) = app.shown_tags().tag(tag) else { return Value::Null };
    let address = Address::tag(&TagKey::new(t.group, &t.name)).to_string();
    let lens = app.frame.chain.current().map_or("data", |l| l.lens.as_str());
    if app.tag_views.live.address == address {
        return app.tag_views.live.location(lens);
    }
    app.tag_views.parked(&address).map_or(Value::Null, |v| v.location("data"))
}
