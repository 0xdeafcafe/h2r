//! `tag.picture`: which picture a field's numbers have, what it shows, and
//! opening it under the field's row (`fields::picture`;
//! docs/apps/studio/field-pictures.md). A drag in one is `tag.set` of the
//! fields it lists.
use field_pictures::bars;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Reply, def, err};
use crate::App;
use crate::app::tag_api;
use crate::fields::picture;

pub(super) const PICTURE: MethodDef = def(
    m::TAG_PICTURE,
    "The picture a field's numbers have in the tag's form: position, radius, range, cone, box, times, chance or shares, or null for one with none. `shows` is each field it draws, with its value as tag.read gives it; dragging a handle is tag.set of those. `open` true opens it under the field's row in the tag's tab, false closes it; without it nothing changes. `words` is a chance said in words",
    r#"{"tag":"string|integer","path":"string (a tag.set path)","open?":"boolean"}"#,
    r#"{"tag":"string","path":"string","picture":"position|radius|range|cone|box|times|chance|shares|null","caption":"string|null","words":"string|null","shows":"[{path,value}]","open":"boolean"}"#,
    r#"{"tag":"weap","path":"bounding_offset","open":true}"#,
);

pub(super) fn picture(app: &mut App, p: &P) -> Reply {
    let tag = super::tag_fields::resolve(app, p)?;
    let path = p.str("path")?.to_owned();
    let doc = app.shown_tags();
    let bad = |e| err(code::INVALID_PARAMS, e);
    let (at, layout, field) = tag_api::resolve(doc, tag, &path).map_err(bad)?;
    let element = path.rsplit_once('.').map_or("", |(element, _)| element);
    // `entries[2].weight` is in an entry; `unit.obje.x` is in the root.
    let entry = element.ends_with(']');
    let shape = picture::shape(&layout, &field, entry);
    let shows: Vec<Value> = picture::parts(&layout, &field, entry)
        .iter()
        .filter_map(|name| layout.fields.iter().find(|f| &f.name == name && f.section == field.section))
        .map(|f| {
            let own = if element.is_empty() { f.name.clone() } else { format!("{element}.{}", f.name) };
            json!({ "path": own, "value": tag_api::value(doc, tag, at, f) })
        })
        .collect();
    let words = (shape == Some(field_pictures::Kind::Chance))
        .then(|| tag_api::value(doc, tag, at, &field).as_f64().map(|v| bars::chance_sentence(&field.name, v as f32)))
        .flatten();
    let was = app.tag_views.picture.as_ref().filter(|(of, _)| *of == tag).map_or_else(
        || app.tag_views.live.picture.as_deref().filter(|_| doc.selected == Some(tag)),
        |(_, path)| path.as_deref(),
    );
    let mut open = was == Some(path.as_str());
    if p.has("open") {
        open = p.bool("open")?;
        if open && shape.is_none() {
            return Err(err(code::INVALID_PARAMS, format!("{path} has no picture")));
        }
        if open {
            super::tag_fields::view(app, &P(&json!({ "tag": tag.0, "field": path })))?;
        }
        app.tag_views.picture = Some((tag, open.then(|| path.clone())));
    }
    Ok(json!({
        "tag": format!("{:#010x}", tag.0),
        "path": path,
        "picture": shape.map(|s| s.id()),
        "caption": shape.map(|s| s.caption()),
        "words": words,
        "shows": if shape.is_some() { shows } else { Vec::new() },
        "open": open,
    }))
}
