//! `held-weapons`: one biped holding each weapon, drawn by
//! `model.render {view: third_person}`.
//!
//! - `hold` (the default view): `pose: "hold"`, the biped at frame 0 of
//!   its graph's `combat` idle for the weapon's class and type, the
//!   weapon at the posed hand marker (`app/in_hands/hold.rs`).
//! - `rest`: the biped unanimated, the weapon at the hand marker's rest
//!   frame.

use std::path::Path;

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{Drawn, Failed, Item, Kind, Plan};
use crate::App;
use crate::api::{Api, err};

pub const KIND: Kind = Kind {
    name: "held-weapons",
    summary: "One biped holding each weapon, drawn by model.render's third_person view: hold (its graph's combat idle for the weapon's class and type, the weapon at the posed hand) or rest (unanimated)",
    subject: "a bipd tag (0x... id, group:name, name or a unique part of one)",
    over: "weap (every weap tag of the map, as model.list lists them), another object group, or a list of tags",
    views: &["hold", "rest"],
    default_views: &["hold"],
    failures: &[
        "not_a_weapon",
        "model_fails",
        "biped_fails",
        "hand_marker_missing",
        "no_animation_graph",
        "no_animation_for_weapon_class",
        "pose_fails",
    ],
    items,
    draw,
};

fn items(api: &mut Api, app: &mut App, plan: &mut Plan) -> Result<Vec<Item>, RpcError> {
    let subject = api.call(app, m::MODEL_READ, plan.with_map(json!({"tag": plan.subject})))?;
    if subject["group"] != "bipd" {
        return Err(err(
            code::INVALID_PARAMS,
            format!("subject: a bipd, and {} is a {}", plan.subject, subject["group"]),
        ));
    }
    plan.subject_tag = subject["tag"].as_str().map(str::to_owned);
    let item = |v: &Value| Item {
        name: v["name"].as_str().unwrap_or_default().to_owned(),
        tag: v["tag"].as_str().unwrap_or_default().to_owned(),
        group: v["group"].as_str().map(str::to_owned),
    };
    match plan.over.clone() {
        Some(Value::Array(tags)) => tags
            .iter()
            .map(|t| -> Result<Item, RpcError> {
                let read = api.call(app, m::MODEL_READ, plan.with_map(json!({"tag": t})))?;
                Ok(item(&read))
            })
            .collect(),
        over => {
            let group = over.as_ref().and_then(Value::as_str).unwrap_or("weap");
            let list = api.call(app, m::MODEL_LIST, plan.with_map(json!({"group": group})))?;
            Ok(list["objects"]
                .as_array()
                .map(|a| a.iter().map(item).collect())
                .unwrap_or_default())
        }
    }
}

fn draw(api: &mut Api, app: &mut App, plan: &Plan, item: &Item, view: &str, out: &Path) -> Result<Drawn, Failed> {
    if item.group.as_deref() != Some("weap") {
        return Err(Failed::new(
            "not_a_weapon",
            format!(
                "{} is a {}, and only a weap is held",
                item.name,
                item.group.as_deref().unwrap_or("tag of no object group")
            ),
        ));
    }
    let biped = plan.subject_tag.as_deref().unwrap_or(&plan.subject);
    let mut params = plan.with_map(json!({
        "tag": item.tag,
        "view": "third_person",
        "biped": biped,
        "pose": view,
        // Every weapon of a map, to be compared with one another.
        "plain": true,
        "out": out.display().to_string(),
    }));
    if let Some(size) = &plan.size {
        params["size"] = size.clone();
    } else {
        params["size"] = json!(crate::app::ui_screens::gallery::THUMB);
    }
    let drawn = api.call(app, m::MODEL_RENDER, params).map_err(Failed::of)?;
    Ok(Drawn {
        path: drawn["path"].as_str().map_or_else(|| out.to_path_buf(), Into::into),
        notes: drawn["notes"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_owned).collect())
            .unwrap_or_default(),
    })
}
