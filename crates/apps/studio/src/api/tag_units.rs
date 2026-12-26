//! `tag.units`: what each number of a kind of tag is measured in, a
//! sensible range to slide it over and what one step of a drag changes
//! (`app::field_units`; docs/apps/studio/tag-fields.md, "Units, sliders
//! and drags"). `tag.data` gives the same for a tag's rows as `drag`.
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Reply, def, err};
use crate::App;
use crate::app::field_units;

pub(super) const UNITS: MethodDef = def(
    m::TAG_UNITS,
    "Every number field of a tag group with its unit, a sensible range and a drag step, by the field's definition: `path` is its place, lists without entry numbers. `from` says where the unit is from (definition, table, or name, a guess), `range_from` where the range is (definition, table, or unit: only the unit's own span). `word` is the unit as a box writes it, and `scale` what the value is multiplied by to show it so (a fraction of 0.35 is 35 percent); min, max and step are in the value's own unit, degrees for an angle. The range limits nothing: only `range` in tag.data does. `query` keeps the fields with every word in their path or label. Needs no map",
    r#"{"group":"string (a tag group, as tag.list writes it)","query?":"string"}"#,
    r#"{"group":"string","fields":"[{path,label,unit:string|null,word:string|null,from:definition|table|name|null,scale,min:number|null,max:number|null,range_from:definition|table|unit|null,fills:boolean,step}]"}"#,
    r#"{"group":"weap","query":"recovery"}"#,
);

pub(super) fn units(app: &App, p: &P) -> Reply {
    let group = super::tags::group_code(p.get("group").unwrap_or(&Value::Null))?;
    let registry = app.shown_tags().registry();
    let name = tags::defs::fourcc_text(group);
    if registry.group(group).is_none() {
        return Err(err(code::INVALID_PARAMS, format!("group: no kind of tag is called {name:?}")));
    }
    let query = p.opt_str("query")?.unwrap_or_default().to_lowercase();
    let fields: Vec<Value> = field_units::list(registry, group)
        .into_iter()
        .filter(|f| {
            let text = format!("{} {}", f.place, f.label).to_lowercase();
            query.split_whitespace().all(|w| text.contains(w))
        })
        .map(|f| {
            let mut row = f.guide.json();
            row["path"] = json!(f.place);
            row["label"] = json!(f.label);
            row
        })
        .collect();
    Ok(json!({ "group": name, "fields": fields }))
}
