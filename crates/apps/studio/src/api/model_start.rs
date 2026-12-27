//! `model.needs` and `model.start`: what a thing still lacks to be whole,
//! and giving it the model of another (`app/model_view/blank.rs`;
//! docs/apps/studio/design/model.md, "States").
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::tag_fields::resolve;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::{edit_lines::tag_ref, tag_api};

/// The provider.
#[derive(Default)]
pub struct ModelStart;

const NEEDS: MethodDef = def(
    m::MODEL_NEEDS,
    "What a thing needs to be whole and what of it it has: a shape, a skin for shots, shapes to move by, and for some kinds clips and seats. has is the tag it has for it (for seats, how many), null while it lacks it. blank is true while there is nothing to draw: it names no model, or its model names no render model. off says why it can't start from another thing (model.start)",
    r#"{"tag":"string (hlmt, vehi, bipd, weap or another object)"}"#,
    r#"{"blank":"boolean","needs":"[{what,has}]","off":"string|null"}"#,
    r#"{"tag":"bipd:invented\\stickman"}"#,
);

const START: MethodDef = def(
    m::MODEL_START,
    "Give an object the model of another as one undo step, starting with the look that one does. A tag a package adds (tag.new_from) gets a copy of the model with its looks and damage; a tag of the open level names the same model, so a change to it changes both, as a map file can't name a copy",
    r#"{"tag":"string (vehi, bipd, weap or another object)","from":"string (an object, or a hlmt)"}"#,
    r#"{"hlmt":"string","copied":"boolean"}"#,
    r#"{"tag":"bipd:invented\\blank","from":"bipd:invented\\stickman"}"#,
);

impl Provider for ModelStart {
    fn methods(&self) -> Vec<MethodDef> {
        vec![NEEDS, START]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::MODEL_NEEDS => Some(needs(app, &p)),
            m::MODEL_START => Some(start(app, &p)),
            _ => None,
        }
    }
}

fn needs(app: &mut App, p: &P) -> Reply {
    let tag = resolve(app, p)?;
    let needs: Vec<Value> = app.model_needs(tag).iter().map(|n| json!({ "what": n.what.word(), "has": n.has })).collect();
    Ok(json!({ "blank": app.nothing_to_draw(tag), "needs": needs, "off": app.no_model_start(tag) }))
}

fn start(app: &mut App, p: &P) -> Reply {
    let tag = resolve(app, p)?;
    let want = json!(p.str("from")?);
    let from = tag_api::lookup(app.shown_tags(), &want).map_err(|e| err(code::INVALID_PARAMS, format!("from: {e}")))?;
    let (hlmt, copied) = app.start_model(tag, from).map_err(|e| err(code::REFUSED, e))?;
    Ok(json!({ "hlmt": tag_ref(&app.tags, hlmt), "copied": copied }))
}
