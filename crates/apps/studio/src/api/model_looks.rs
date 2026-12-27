//! `model.look.*`: one look of a model as a thing by itself, with a health
//! of its own (`app/model_view/own_health.rs`; docs/apps/studio/model-tab.md,
//! "A look with its own health").
use map::TagId;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::tag_fields::resolve;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::model_view::Setup;

/// The provider.
#[derive(Default)]
pub struct ModelLooks;

const OWN_HEALTH: MethodDef = def(
    m::MODEL_LOOK_OWN_HEALTH,
    "Give a look its own health. Health and damage are the model's, so every look of it has the same; this copies the thing and its model as one undo step, the copy starting with the look, and answers with both. Edit the copy with model.damage.set and model.setup.set like any other. A second call answers with the ones there are (made is false). With place, what the open level has in the look becomes the copy, as a step of its own; on_level says how many are in the look and are not. The open map's package makes the copies when it is built",
    r#"{"tag":"string (vehi, bipd, weap or another object)","look":"string|integer (its name or its place)","place?":"boolean (default false)"}"#,
    r#"{"tag":"string","hlmt":"string","made":"boolean","placed":"integer","on_level":"integer"}"#,
    r#"{"tag":"bipd:invented\\stickman","look":"default"}"#,
);

const USERS: MethodDef = def(
    m::MODEL_LOOK_USERS,
    "What of the open level uses a look: the things that start with it, those the level has in it, its squads, and the collections, characters and colours that name it. Read it before model.setup.set {delete}: a thing that starts with the look then starts with the first one left, and the others keep its name. The level's scripts are not read",
    r#"{"tag":"string (hlmt, vehi, bipd, weap or another object)","look":"string|integer (its name or its place)"}"#,
    r#"{"look":"string","uses":"[{name,how,times}]"}"#,
    r#"{"tag":"bipd:invented\\stickman","look":"default"}"#,
);

impl Provider for ModelLooks {
    fn methods(&self) -> Vec<MethodDef> {
        vec![OWN_HEALTH, USERS]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::MODEL_LOOK_OWN_HEALTH => Some(own_health(app, &p)),
            m::MODEL_LOOK_USERS => Some(users(app, &p)),
            _ => None,
        }
    }
}

/// The tag, its setup and the look asked for.
fn target(app: &mut App, p: &P) -> Result<(TagId, Setup, usize), agent_proto::RpcError> {
    let tag = resolve(app, p)?;
    let setup = app.model_setup(tag).map_err(|e| err(code::REFUSED, e))?;
    let look = p.get("look").cloned().unwrap_or(Value::Null);
    let index = match look.as_str() {
        Some(name) => setup.variants.iter().position(|v| v.name == name),
        None => look.as_u64().and_then(|n| usize::try_from(n).ok()).filter(|n| *n < setup.variants.len()),
    };
    let index = index.ok_or_else(|| {
        let has: Vec<&str> = setup.variants.iter().map(|v| v.name.as_str()).collect();
        err(code::INVALID_PARAMS, format!("look: the model has {}, no {look}", has.join(", ")))
    })?;
    Ok((tag, setup, index))
}

fn users(app: &mut App, p: &P) -> Reply {
    let (_, setup, index) = target(app, p)?;
    let uses: Vec<Value> = app.look_uses(&setup, index).iter().map(|u| u.to_json()).collect();
    Ok(json!({ "look": setup.variants[index].name, "uses": uses }))
}

fn own_health(app: &mut App, p: &P) -> Reply {
    let (tag, setup, index) = target(app, p)?;
    let place = p.bool("place")?;
    let refused = |e: String| err(code::REFUSED, e);
    let own = app.own_health(tag, index).map_err(refused)?;
    let on_level = app.placed_in_look(&setup, index).len();
    let placed = if place && on_level > 0 { app.wear_own_health(&setup, index).map_err(refused)? } else { 0 };
    let name = |id: TagId| json!(crate::app::edit_lines::tag_ref(&app.tags, id));
    Ok(json!({ "tag": name(own.tag), "hlmt": name(own.hlmt), "made": own.made, "placed": placed, "on_level": on_level - placed }))
}
