//! `patches.*` (docs/tools/workspace/tag-workspace.md, "Patches"): the write
//! target's patch list, the maps picker's counts before anything is
//! written, rescope, revert and toggle, and the build receipt of what each
//! map gets. A write goes through `App::patches_edit`, which lowers the
//! patches to the package's items.
use content::package::Maps;
use serde_json::{Value, json};
use studio_proto::{code, method as m};
use ::workspace::patches::{self, Patch, Receipt};

use super::{P, Reply, RpcError, err};
use crate::app::App;
use crate::app::patch_store::resolution_json;

pub fn call(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::PATCHES_LIST => list(app, p),
        m::PATCHES_PICKER => picker(app, p),
        m::PATCHES_ADD => add(app, p),
        m::PATCHES_RESCOPE => rescope(app, p),
        m::PATCHES_REVERT => revert(app, p),
        m::PATCHES_TOGGLE => toggle(app, p),
        m::PATCHES_RECEIPT => receipt(app, p),
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}

fn refused(e: String) -> RpcError {
    err(code::REFUSED, e)
}

/// A patch as the API shows it.
pub(super) fn patch_json(p: &Patch) -> Value {
    json!({
        "id": p.id,
        "label": p.label,
        "tag": p.tag,
        "op": p.op().map_or("none", |o| o.word()),
        "maps": serde_json::to_value(&p.maps).unwrap_or(Value::Null),
        "maps_text": p.maps_word(),
        "on": p.on,
        "effect": p.effect(),
    })
}

fn package(app: &App, p: &P) -> Result<String, RpcError> {
    Ok(app.patch_package(p.opt_str("package")?))
}

pub(super) fn maps_param(p: &P) -> Result<Option<Maps>, RpcError> {
    p.get("maps")
        .map(|v| patches::maps_from_json(v).map_err(|e| err(code::INVALID_PARAMS, format!("maps: {e}"))))
        .transpose()
}

/// `tag` as `<group>:<path>`.
fn tag_param(p: &P) -> Result<String, RpcError> {
    let text = p.str("tag")?;
    ::workspace::edits::parse_key(text)
        .map(|k| ::workspace::edits::key_text(&k))
        .map_err(|e| err(code::INVALID_PARAMS, format!("tag: {e}")))
}

fn receipt_counts(r: &Receipt) -> Value {
    let applies: usize = r.maps.values().map(|m| m.applies.len()).sum();
    let skips: usize = r.maps.values().map(|m| m.skips.len()).sum();
    json!({"maps": r.maps.len(), "applies": applies, "skips": skips, "off": r.off})
}

/// The patches with where each stands over the maps.
fn rows(app: &mut App, list: &[Patch]) -> Vec<Value> {
    let resolved = app.patch_resolutions(list);
    list.iter()
        .map(|p| {
            let mut v = patch_json(p);
            match &resolved {
                Ok(all) => {
                    if let Some((_, r)) = all.iter().find(|(id, _)| *id == p.id) {
                        v["resolution"] = resolution_json(p, r);
                    }
                }
                Err(e) => v["resolution_error"] = json!(e),
            }
            v
        })
        .collect()
}

fn list(app: &mut App, p: &P) -> Reply {
    let pkg = package(app, p)?;
    let patches = app.patches_read(&pkg).map_err(refused)?;
    let rows = rows(app, &patches);
    Ok(json!({"package": pkg, "patches": rows}))
}

/// The picker's counts for a tag, per scope, before anything is written.
/// The patch the counts are for is `patch`, else the package's first patch
/// of the tag, else a probe that holds no guard.
fn picker(app: &mut App, p: &P) -> Reply {
    let tag = tag_param(p)?;
    let pkg = package(app, p)?;
    let key = ::workspace::edits::parse_key(&tag).map_err(|e| err(code::INVALID_PARAMS, e))?;
    let held = app.patches_read(&pkg).map_err(refused)?;
    let base: Patch = match p.opt_str("patch")? {
        Some(id) => held
            .iter()
            .find(|x| x.id == id)
            .cloned()
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("patch: no patch {id:?} in {pkg}")))?,
        None => held.iter().find(|x| x.tag == tag).cloned().unwrap_or_else(|| {
            Patch::set(
                "probe",
                &tag,
                Maps::default(),
                ::workspace::SetLine::from_json("", &Value::Null)
                    .expect("null is a value"),
            )
        }),
    };
    let found = app.picker_rows(&base, maps_param(p)?).map_err(refused)?;
    let rows: Vec<Value> = found
        .iter()
        .map(|r| {
            let mut v = resolution_json(&base, &r.resolution);
            v["key"] = json!(r.key);
            v["label"] = json!(r.label);
            v["maps"] = serde_json::to_value(&r.maps).unwrap_or(Value::Null);
            v
        })
        .collect();
    let ix = super::nodes::index_of(app)?;
    let variants: Vec<Value> = ix
        .variants(&key)
        .into_iter()
        .map(|(v, maps)| json!({"variant": v, "count": maps.len(), "maps": maps}))
        .collect();
    // Which row the patch holds now, when it holds one of the scopes.
    let chosen = found.iter().find(|r| r.maps == base.maps).map(|r| r.key.clone());
    Ok(json!({
        "tag": tag,
        "package": pkg,
        "patch": if base.id == "probe" { Value::Null } else { json!(base.id) },
        "rows": rows,
        "chosen": chosen,
        "variants": variants,
        "effect": base.effect(),
    }))
}

/// A `set` patch from the strip: one field of one tag, over the maps the
/// bench's scope names (`maps` says others). The same field of the same
/// maps updates its patch.
fn add(app: &mut App, p: &P) -> Reply {
    let tag = tag_param(p)?;
    let path = p.str("path")?;
    let value = p
        .get("value")
        .ok_or_else(|| err(code::INVALID_PARAMS, "value is required"))?;
    let mut line = ::workspace::edits::checked_line(&tag, path, value)
        .map_err(|e| err(code::INVALID_PARAMS, e))?;
    if let Some(f) = p.get("from") {
        line.from = Some(
            ::workspace::SetLine::from_json("from", f)
                .map_err(|e| err(code::INVALID_PARAMS, e))?
                .value,
        );
    }
    let pkg = package(app, p)?;
    let maps = match maps_param(p)? {
        Some(m) => m,
        None => app.default_maps(&tag),
    };
    let label = p.opt_str("label")?.map(str::to_owned);
    let mut id = String::new();
    let (list, _) = app
        .patches_edit(&pkg, |list| {
            let same = list.iter_mut().find(|x| {
                x.tag == tag
                    && x.maps == maps
                    && x.block.is_empty()
                    && x.raw.is_none()
                    && x.new.is_none()
                    && x.take.is_none()
                    && x.set.len() == 1
                    && x.set[0].path == path
            });
            match same {
                Some(x) => {
                    x.set[0].value = line.value.clone();
                    if line.from.is_some() {
                        x.set[0].from = line.from.clone();
                    }
                    if label.is_some() {
                        x.label = label.clone();
                    }
                    id = x.id.clone();
                }
                None => {
                    id = patches::next_id(list);
                    let mut made = Patch::set(&id, &tag, maps.clone(), line.clone());
                    made.label = label.clone();
                    list.push(made);
                }
            }
            Ok(())
        })
        .map_err(refused)?;
    answer(app, &pkg, &list, &id)
}

/// A write's answer: the patch, where it stands, and the receipt's counts.
fn answer(app: &mut App, pkg: &str, list: &[Patch], id: &str) -> Reply {
    let receipt = app.patch_receipt(pkg).map_err(refused)?;
    let made = list.iter().find(|x| x.id == id);
    let row = made.map(|x| rows(app, std::slice::from_ref(x)).remove(0));
    Ok(json!({"package": pkg, "patch": row, "receipt": receipt_counts(&receipt)}))
}

fn rescope(app: &mut App, p: &P) -> Reply {
    let pkg = package(app, p)?;
    let id = p.str("id")?.to_owned();
    let maps = maps_param(p)?.ok_or_else(|| err(code::INVALID_PARAMS, "maps is required"))?;
    let (list, _) = app
        .patches_edit(&pkg, |list| patches::rescope(list, &id, maps))
        .map_err(refused)?;
    answer(app, &pkg, &list, &id)
}

fn revert(app: &mut App, p: &P) -> Reply {
    let pkg = package(app, p)?;
    let id = p.str("id")?.to_owned();
    let mut gone = None;
    let (list, _) = app
        .patches_edit(&pkg, |list| {
            gone = Some(patches::revert(list, &id)?);
            Ok(())
        })
        .map_err(refused)?;
    let receipt = app.patch_receipt(&pkg).map_err(refused)?;
    Ok(json!({
        "package": pkg,
        "reverted": gone.as_ref().map(patch_json),
        "left": list.len(),
        "receipt": receipt_counts(&receipt),
    }))
}

fn toggle(app: &mut App, p: &P) -> Reply {
    let pkg = package(app, p)?;
    let id = p.str("id")?.to_owned();
    let on = p
        .get("on")
        .and_then(Value::as_bool)
        .ok_or_else(|| err(code::INVALID_PARAMS, "on: expected true or false"))?;
    let (list, _) = app
        .patches_edit(&pkg, |list| patches::toggle(list, &id, on))
        .map_err(refused)?;
    answer(app, &pkg, &list, &id)
}

fn receipt(app: &mut App, p: &P) -> Reply {
    let pkg = package(app, p)?;
    let r = app.patch_receipt(&pkg).map_err(refused)?;
    Ok(json!({
        "package": pkg,
        "counts": receipt_counts(&r),
        "receipt": serde_json::to_value(&r).unwrap_or(Value::Null),
    }))
}

/// `tag.new_from` and `tag.take`: a copy of a tag as a new tag, and a tag
/// taken from one map into maps that lack it, each a patch in the write
/// target. With `preflight` the closure of every map is counted and nothing
/// is written; without it the patch is written only when every closure can
/// be (a blocker is REFUSED, named). A take's `from` may be a converted
/// level (`halo3_guardian`, or its stem for a `halo1\` or `halo3\` tag):
/// the same preview, with its `donor` (`app/patch_store/bring.rs`).
pub fn bring(app: &mut App, method: &str, p: &P) -> Reply {
    let pkg = package(app, p)?;
    let tag = tag_param(p)?;
    let key = ::workspace::edits::parse_key(&tag).map_err(|e| err(code::INVALID_PARAMS, e))?;
    let maps = match maps_param(p)? {
        Some(m) => m,
        None => app
            .bring_default_maps()
            .map_err(|e| err(code::INVALID_PARAMS, e))?,
    };
    let mut preview = if method == m::TAG_TAKE {
        let from = app
            .bring_donor(&key, p.opt_str("from")?)
            .map_err(refused)?;
        app.bring_preview_take(&pkg, &key, &from, maps)
    } else {
        let to = p.str("path")?.to_owned();
        app.bring_preview_copy(&pkg, &key, &to, maps)
    }
    .map_err(refused)?;
    // A converted donor's preview labels the patch with where it comes
    // from; a label given wins.
    if let Some(label) = p.opt_str("label")? {
        preview.patch.label = Some(label.to_owned());
    }
    let mut v = preview.json();
    if p.get("preflight").and_then(Value::as_bool).unwrap_or(false) {
        v["wrote"] = json!(false);
        return Ok(v);
    }
    let (_, receipt) = app.bring_write(&preview).map_err(refused)?;
    v["wrote"] = json!(true);
    v["receipt"] = receipt_counts(&receipt);
    Ok(v)
}
