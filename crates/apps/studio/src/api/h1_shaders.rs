//! Halo 1's nine shader groups in the agent API
//! (docs/rewrites/native-render/h1-shaders.md, "Checks"): the answer
//! `shader.preview` gives for a tag of one of them, `view.stats`' `halo1`
//! section and the `shaders` area of `check.run`. A group's look is the
//! family's ([`scenario_edit::native_view::h1_look`]); until its family
//! slice is built it is the placeholder, which the check reports.

use map::{FourCC, TagId};
use scenario_edit::native_view::h1_look::{self, Summary};
use serde_json::{Value, json};
use tags::material::H1Group;

use super::checks::{Finding, Severity};
use crate::App;

/// The Halo 1 group of a tag's group word.
pub fn group_of(group: FourCC) -> Option<H1Group> {
    H1Group::from_fourcc(group)
}

/// The group of tag `id` in the shown document, when it is one of the nine.
pub fn tag_group(app: &App, id: TagId) -> Option<H1Group> {
    app.shown_tags().tag(id).and_then(|t| group_of(t.group))
}

fn look_json(s: &Summary) -> Value {
    json!({
        "group": s.group,
        "family": s.family,
        "placeholder": s.placeholder,
        "slot": s.slot,
        "sort": s.sort,
        "blend": s.blend,
        "fade": s.fade,
        "depth_write": s.depth_write,
    })
}

/// `shader.preview` for a tag of Halo 1 group `group`: its look, with no
/// picture (the preview scene draws translated materials), and what
/// `passes_drawn` and `refusals` say of it: the family draws in the world
/// pass, so no translated pass is drawn here and a group on the placeholder
/// is refused by name.
pub fn preview(app: &App, tag: TagId, group: H1Group, shape: &str, time: f64) -> Value {
    let s = h1_look::summary(group, tag);
    let name = app.shown_tags().tag_label(tag.0);
    let refusals: Vec<Value> = s
        .gap()
        .map(|why| json!({"layer": 3, "passes": 1, "why": why}))
        .into_iter()
        .collect();
    json!({
        "tag": name,
        "png": null,
        "width": 0,
        "height": 0,
        "covered": 0,
        "shape": shape,
        "time": time,
        "animation": [],
        "passes_drawn": 0,
        "refusals": refusals,
        "base": null,
        "unresolved": [],
        "notes": [if group == H1Group::Spla {
            "a Halo 1 plasma: its look is the family's (h1-shaders.md), read here without a picture; an object part draws it, so render a model that carries it (model.render)"
        } else {
            "a Halo 1 shader tag: its look is the family's (h1-shaders.md), read here without a picture; the level draws it in the world pass"
        }],
        "h1": look_json(&s),
    })
}

/// `view.stats`' `halo1`: per group, the shader tags of the shown map and
/// the look each draws with.
pub fn stats(app: &App) -> Value {
    let tags = app.shown_tags().tags();
    let rows: Vec<Value> = H1Group::ALL
        .iter()
        .map(|&g| {
            let n = tags.iter().filter(|t| group_of(t.group) == Some(g)).count();
            let mut row = look_json(&h1_look::summary(g, TagId(0)));
            row["tags"] = json!(n);
            row
        })
        .collect();
    let total: u64 = rows.iter().map(|r| r["tags"].as_u64().unwrap_or(0)).sum();
    let on_placeholder: u64 = rows
        .iter()
        .filter(|r| r["placeholder"] == true)
        .map(|r| r["tags"].as_u64().unwrap_or(0))
        .sum();
    json!({"tags": total, "on_placeholder": on_placeholder, "groups": rows})
}

/// `check.run` area `shaders`: every Halo 1 shader tag of the open map has a
/// look, and each group whose look is the placeholder is one finding that
/// counts its tags (nothing should draw on the placeholder). `target`
/// narrows it to the tags whose name contains it.
pub fn check(app: &mut App, target: Option<&str>) -> Result<Vec<Finding>, String> {
    let doc = app.shown_tags();
    let mut out = Vec::new();
    for g in H1Group::ALL {
        let named: Vec<&str> = doc
            .tags()
            .iter()
            .filter(|t| group_of(t.group) == Some(g))
            .filter(|t| target.is_none_or(|x| t.name.contains(x)))
            .map(|t| t.name.as_str())
            .collect();
        if named.is_empty() {
            continue;
        }
        let s = h1_look::summary(g, TagId(0));
        if let Some(gap) = s.gap() {
            out.push(Finding {
                area: "shaders",
                code: "shaders.h1.placeholder".to_owned(),
                severity: Severity::Warning,
                message: format!("{gap}: {} tag(s), e.g. {}", named.len(), named[0]),
                target: g.name().to_owned(),
                path: None,
            });
        }
    }
    Ok(out)
}
