//! `names.*`: what scripts call the open map's objects, trigger volumes,
//! squads, squad groups and device groups
//! (docs/tools/scenario-edit/scenario-editor.md, "Names").

use agent_proto::RpcError;
use scenario_edit::encounters::{Target, Val};
use scenario_edit::{BlockKind, NameKind, NameRow, Scenario};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::params::block_name;
use super::scenario::{open, refused};
use super::{P, Reply, err};
use crate::App;
use crate::app::Action;
use crate::app::encounters::{EncounterAction, Refusal};

fn kind(name: &str) -> Result<NameKind, RpcError> {
    NameKind::from_name(name).ok_or_else(|| {
        err(
            code::INVALID_PARAMS,
            format!("kind: object, volume, squad, squad_group or device_group, not {name:?}"),
        )
    })
}

fn row(r: &NameRow) -> Value {
    json!({
        "kind": r.kind.name(),
        "index": r.index,
        "name": r.name,
        "of": r.of.map(|(block, index)| json!({"block": block_name(block), "index": index})),
        "script_value": format!("{:#010x}", r.kind.script_value(r.index)),
    })
}

fn list(s: &Scenario, p: &P) -> Reply {
    let only = p.opt_str("kind")?.map(kind).transpose()?;
    let wanted = p.opt_str("query")?.map(str::to_ascii_lowercase);
    let rows: Vec<Value> = s
        .script_names()
        .iter()
        .filter(|r| only.is_none_or(|k| k == r.kind))
        .filter(|r| {
            wanted
                .as_ref()
                .is_none_or(|q| r.name.to_ascii_lowercase().contains(q))
        })
        .map(row)
        .collect();
    Ok(json!({ "names": rows }))
}

fn set(app: &mut App, p: &P) -> Reply {
    let kind = kind(p.str("kind")?)?;
    // Taking a name off is asked for, never the result of leaving it out.
    if p.0.get("name").is_none() {
        return Err(err(
            code::INVALID_PARAMS,
            "name is required: the new name, or null to take it off",
        ));
    }
    let name = p.opt_str("name")?.map(str::to_owned);
    let preview = p.bool("preview")?;
    let update_scripts = p.bool("update_scripts")?;
    if preview || update_scripts {
        if !matches!(kind, NameKind::Squad | NameKind::Volume) {
            return Err(err(code::INVALID_PARAMS, "Only squads and trigger volumes support updating references"));
        }
        let name = name.as_deref().ok_or_else(|| {
            err(code::INVALID_PARAMS, "A new name is required when updating references")
        })?;
        let index = p.usize("index")?;
        let references = if preview {
            app.preview_script_rename(kind, index, name)
        } else {
            app.rename_with_scripts(kind, index, name)
        }
        .map_err(|why| err(code::REFUSED, why))?;
        return Ok(json!({
            "name": named(open(app)?, kind, Some(index)),
            "references": references,
            "preview": preview,
        }));
    }
    match kind {
        NameKind::Object => {
            let (block, index) = p.entry(app)?;
            app.perform(Action::NameObject { block, index, name }, false)
                .map_err(refused)?;
            let s = open(app)?;
            let now = s.object_name(block, index);
            Ok(json!({ "name": named(s, kind, now) }))
        }
        NameKind::Volume => {
            let index = p.usize("index")?;
            let count = open(app)?.volumes.triggers.len();
            if index >= count {
                return Err(err(
                    code::INVALID_PARAMS,
                    format!("no trigger volume {index} (the map has {count})"),
                ));
            }
            app.perform(Action::NameVolume { index, name }, false)
                .map_err(refused)?;
            Ok(json!({ "name": named(open(app)?, kind, Some(index)) }))
        }
        NameKind::DeviceGroup => {
            let index = p.usize("index")?;
            let block = BlockKind::DeviceGroups;
            let count = open(app)?.block(block).len();
            if index >= count {
                return Err(err(
                    code::INVALID_PARAMS,
                    format!("no device group {index} (the map has {count})"),
                ));
            }
            app.perform(Action::NameObject { block, index, name }, false)
                .map_err(refused)?;
            Ok(json!({ "name": named(open(app)?, kind, Some(index)) }))
        }
        NameKind::Squad | NameKind::SquadGroup => {
            let index = p.usize("index")?;
            let Some(name) = name else {
                return Err(err(
                    code::INVALID_PARAMS,
                    "name: a squad and a squad group always have one",
                ));
            };
            let target = if kind == NameKind::Squad {
                Target::Squad(index)
            } else {
                Target::Group(index)
            };
            app.encounter_apply(EncounterAction::Set {
                target,
                fields: vec![("name".to_owned(), Val::Text(name))],
            })
            .map_err(|e| match e {
                Refusal::Params(why) => err(code::INVALID_PARAMS, why),
                Refusal::Refused(why) => err(code::REFUSED, why),
            })?;
            Ok(json!({ "name": named(open(app)?, kind, Some(index)) }))
        }
    }
}

/// The row of name `index` of `kind`, or null when it has none.
fn named(s: &Scenario, kind: NameKind, index: Option<usize>) -> Value {
    s.script_names()
        .iter()
        .find(|r| r.kind == kind && Some(r.index) == index)
        .map_or(Value::Null, row)
}

pub fn call(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::NAMES_LIST => list(open(app)?, p),
        m::NAMES_SET => set(app, p),
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method:?}"))),
    }
}
