//! `change.*`: a package's journal (docs/apps/studio/agent-api/agent-api-workspace.md,
//! "Changes"; docs/tools/workspace/package-journal.md). The reads and writes
//! are `app::package_journal`'s; this file is the wire: params, the working
//! package as the default `package`, and each change as JSON.

use serde_json::{Value, json};
use studio_proto::{code, method as m};
use ::workspace::journal::{Change, Row};

use super::{P, Reply, err};
use crate::App;

/// `package`, else the package new changes join (the edit target, else
/// `scratch`).
fn package(app: &App, p: &P) -> Result<String, agent_proto::RpcError> {
    Ok(app.patch_package(p.opt_str("package")?))
}

/// A change as the API answers it: its rows and, for the list, the tags
/// and files it touched.
pub(crate) fn change_json(c: &Change) -> Value {
    let mut v = serde_json::to_value(c).unwrap_or(Value::Null);
    let mut keys: Vec<&str> = Vec::new();
    let mut files: Vec<&str> = Vec::new();
    for r in &c.rows {
        match r {
            Row::Field(f) if !keys.contains(&f.key.as_str()) => keys.push(&f.key),
            Row::Patch(p) if !keys.contains(&p.key.as_str()) => keys.push(&p.key),
            Row::File(f) => files.push(&f.file),
            _ => {}
        }
    }
    v["keys"] = json!(keys);
    v["files"] = json!(files);
    v["count"] = json!(c.rows.len());
    v
}

fn list(app: &App, p: &P) -> Reply {
    let pkg = package(app, p)?;
    let by = p.opt_str("by")?;
    let tag = p.opt_str("tag")?.map(|t| t.strip_prefix("tag:").unwrap_or(t).to_owned());
    let all = app.change_list(&pkg).map_err(|e| err(code::FAILED, e))?;
    let total = all.len();
    let changes: Vec<Value> = all
        .iter()
        .rev()
        .filter(|c| by.is_none_or(|b| c.by == b || (b == "agents" && c.by != ::workspace::journal::OWNER)))
        .filter(|c| {
            tag.as_deref().is_none_or(|t| {
                c.rows.iter().any(|r| match r {
                    Row::Field(f) => f.key.eq_ignore_ascii_case(t),
                    Row::Patch(x) => x.key.eq_ignore_ascii_case(t),
                    Row::File(_) | Row::Header(_) | Row::Item(_) => false,
                })
            })
        })
        .map(|c| {
            let mut v = change_json(c);
            v.as_object_mut().map(|o| o.remove("rows"));
            v
        })
        .collect();
    Ok(json!({ "package": pkg, "changes": changes, "total": total }))
}

fn read(app: &App, p: &P) -> Reply {
    let pkg = package(app, p)?;
    let c = app.change_read(&pkg, p.str("id")?).map_err(|e| err(code::INVALID_PARAMS, e))?;
    Ok(json!({ "package": pkg, "change": change_json(&c) }))
}

fn rename(app: &mut App, p: &P) -> Reply {
    let pkg = package(app, p)?;
    let id = p.str("id")?;
    let c = app.change_rename(&pkg, id, p.str("name")?).map_err(|e| {
        let code = if e.starts_with("no change") || e.contains("has no change") { code::INVALID_PARAMS } else { code::REFUSED };
        err(code, e)
    })?;
    Ok(json!({ "package": pkg, "change": change_json(&c) }))
}

/// `change.revert {id | value, package?}`: a change of the journal, or one
/// value of a patch by its `change.page` id.
fn revert(app: &mut App, p: &P) -> Reply {
    let pkg = package(app, p)?;
    if let Some(value) = p.opt_str("value")? {
        if p.opt_str("id")?.is_some() {
            return Err(err(code::INVALID_PARAMS, "pass id or value, not both"));
        }
        app.value_out(&pkg, value).map_err(|e| err(code::REFUSED, e))?;
        let last = app.change_list(&pkg).map_err(|e| err(code::FAILED, e))?.pop();
        return Ok(json!({ "package": pkg, "reverted": value, "change": last.as_ref().map(change_json) }));
    }
    let id = p.str("id")?;
    let c = app.change_revert(&pkg, id).map_err(|e| err(code::REFUSED, e))?;
    Ok(json!({ "package": pkg, "reverted": id, "change": change_json(&c) }))
}

pub fn call(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::CHANGE_LIST => list(app, p),
        m::CHANGE_READ => read(app, p),
        m::CHANGE_RENAME => rename(app, p),
        m::CHANGE_REVERT => revert(app, p),
        m::CHANGE_ROWS | m::CHANGE_MOVE => super::change_rows::call(app, method, p),
        m::CHANGE_TIMELINE | m::CHANGE_PAGE | m::CHANGE_DISC => super::change_page::call(app, method, p),
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}
