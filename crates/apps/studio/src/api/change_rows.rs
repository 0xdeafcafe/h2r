//! `change.rows` and `change.move` (docs/apps/studio/agent-api/agent-api-workspace.md,
//! "Changes"), routed from `api/changes.rs`: what the Changes page does, for agents. `change.rows` lists a
//! local package's rows as the Now tab does; `change.move` moves rows to
//! another package (made when `new_name` is given), as **Move to…** does
//! (`App::move_rows`).
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{P, Reply, err};
use crate::app::App;
use crate::app::changes_rows::RowKey;

pub fn call(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::CHANGE_ROWS => rows(app, p),
        m::CHANGE_MOVE => move_rows(app, p),
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}

/// `change.rows {package?}`: the working package's rows, else `package`'s.
fn rows(app: &mut App, p: &P) -> Reply {
    let pkg = app.patch_package(p.opt_str("package")?);
    let rows = app.package_rows(&pkg);
    if let Some(e) = rows.error {
        return Err(err(code::REFUSED, e));
    }
    let tags: Vec<Value> = rows
        .groups
        .iter()
        .map(|g| {
            json!({
                "tag": g.tag,
                "name": g.name,
                "on": g.on(),
                "rows": g.patches.iter().map(|r| json!({"row": r.id, "what": r.what, "reach": r.reach, "on": r.on})).collect::<Vec<_>>(),
            })
        })
        .collect();
    let items: Vec<Value> = rows.items.iter().map(|i| json!({"row": i.key.word(), "kind": i.kind, "name": i.name, "maps": i.maps})).collect();
    Ok(json!({"package": pkg, "name": app.package_name(&pkg), "tags": tags, "items": items}))
}

/// `change.move {from, to?, new_name?, rows}`.
fn move_rows(app: &mut App, p: &P) -> Reply {
    let from = p.str("from")?.to_owned();
    let words = p
        .get("rows")
        .and_then(Value::as_array)
        .ok_or_else(|| err(code::INVALID_PARAMS, "rows: a list of row ids (p-0001, item:<source>)"))?;
    let rows: Vec<RowKey> = words.iter().filter_map(Value::as_str).map(RowKey::parse).collect();
    if rows.len() != words.len() {
        return Err(err(code::INVALID_PARAMS, "rows: each a string"));
    }
    let to = match (p.opt_str("to")?, p.opt_str("new_name")?) {
        (Some(_), Some(_)) => return Err(err(code::INVALID_PARAMS, "pass to or new_name, not both")),
        (Some(to), None) => to.to_owned(),
        (None, Some(name)) => {
            let id = crate::app::edit_target::slug_of(name);
            crate::app::package_doc::new(&app.data_root(), &id, name.trim()).map_err(super::packages::refuse)?;
            app.packages_changed();
            id
        }
        (None, None) => return Err(err(code::INVALID_PARAMS, "to: the package to move the rows to (or new_name)")),
    };
    let moved = app.move_rows(&from, &to, &rows).map_err(|e| err(code::REFUSED, e))?;
    Ok(moved.json())
}
