use serde_json::{Value, json};
use studio_proto::code;

use crate::App;
use crate::api::{MethodDef, P, Provider, Reply, err};

use super::{bind, current, kept, list_in, save_in, selected_for, swap};
use crate::ui::sandbox::mixer;

pub struct Library;

const LIST: &str = "sandbox.library.list";
const SAVE: &str = "sandbox.library.save";
const DELETE: &str = "sandbox.library.delete";
const BIND: &str = "sandbox.library.bind";
const SELECTED: &str = "sandbox.library.selected";

const fn method(
    name: &'static str,
    summary: &'static str,
    params: &'static str,
    result: &'static str,
    example: &'static str,
) -> MethodDef {
    MethodDef {
        name,
        summary,
        params,
        result,
        example,
        planned: None,
    }
}

impl Provider for Library {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            method(
                LIST,
                "List the saved sandbox mixes in a package (the working package by default).",
                r#"{"package?":"string"}"#,
                r#"{"package":"string","mixes":[{"name":"string","id":"string"}]}"#,
                r#"{}"#,
            ),
            method(
                SAVE,
                "Save a mix under a name in a package, over one of that name. With no id it is the mix the mixer shows, which is then the saved one. The package journal records the edit.",
                r#"{"package?":"string","name":"string","id?":"string"}"#,
                r#"{"package":"string","name":"string","id":"string"}"#,
                r#"{"name":"Halo HUD","id":"mix:hud=halo1,weapons=native,vehicles=native,bipeds=native,gameplay=native,campaign=native"}"#,
            ),
            method(
                DELETE,
                "Delete a saved mix and what Play uses it for. The mixer's Undo brings back one of the working package.",
                r#"{"package?":"string","name":"string"}"#,
                r#"{"package":"string","deleted":"string"}"#,
                r#"{"name":"Halo HUD"}"#,
            ),
            method(
                BIND,
                "Bind a package or one of its map variants or game types to a saved mix in that package. Omit name to clear.",
                r#"{"asset":"string","name?":"string"}"#,
                r#"{"asset":"string","name":"string or null"}"#,
                r#"{"asset":"package:arena","name":"Halo HUD"}"#,
            ),
            method(
                SELECTED,
                "Show the sandbox binding for Play. Omit all fields to use the current Studio context.",
                r#"{"package?":"string","map_variant?":"string","game_type?":"string"}"#,
                r#"{"id":"string or null"}"#,
                r#"{}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        if !matches!(method, LIST | SAVE | DELETE | BIND | SELECTED) {
            return None;
        }
        let p = P(params);
        let refused = |why| err(code::REFUSED, why);
        Some((|| match method {
            LIST | SAVE => {
                let package = p
                    .opt_str("package")?
                    .map(str::to_owned)
                    .unwrap_or_else(|| app.patch_package(None));
                if method == LIST {
                    let mixes: Vec<_> = list_in(app, &package)
                        .map_err(refused)?
                        .into_iter()
                        .map(|(name, id)| json!({"name": name, "id": id}))
                        .collect();
                    Ok(json!({"package": package, "mixes": mixes}))
                } else {
                    let name = p.str("name")?.trim();
                    let Some(id) = p.opt_str("id")? else {
                        if package != app.patch_package(None) {
                            return Err(refused("The mixer saves to the working package. Give an id, or choose that package first".into()));
                        }
                        mixer::save_as(app, name).map_err(refused)?;
                        return Ok(json!({"package": package, "name": name, "id": mixer::id(app)}));
                    };
                    let id = save_in(app, &package, name, id).map_err(refused)?;
                    Ok(json!({"package": package, "name": name, "id": id}))
                }
            }
            DELETE => {
                let working = app.patch_package(None);
                let package = p.opt_str("package")?.map_or_else(|| working.clone(), str::to_owned);
                let name = p.str("name")?.trim();
                if package == working && app.session.is_open() {
                    mixer::delete(app, name)
                } else {
                    kept(app, &package, name).and_then(|mix| swap(app, &package, Some(&mix), None))
                }
                .map_err(refused)?;
                Ok(json!({"package": package, "deleted": name}))
            }
            BIND => {
                let asset = p.str("asset")?;
                let name = p.opt_str("name")?.map(str::trim);
                bind(app, asset, name).map_err(refused)?;
                Ok(json!({"asset": asset, "name": name}))
            }
            SELECTED => {
                let package = p.opt_str("package")?;
                let map_variant = p.opt_str("map_variant")?;
                let game_type = p.opt_str("game_type")?;
                let id = if package.is_some() || map_variant.is_some() || game_type.is_some() {
                    selected_for(app, package, map_variant, game_type)
                } else {
                    current(app)
                }
                .map_err(refused)?;
                Ok(json!({"id": id}))
            }
            _ => unreachable!("checked library method"),
        })())
    }
}
