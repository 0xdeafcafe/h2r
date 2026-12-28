//! A package as it is read: its manifest, what each item builds, its lock
//! and what is wrong with it.

use std::path::Path;

use ::workspace::{
    GameSet, Loaded, TagEdit, added_tag, builder, changes_map, check_package, check_set, forbidden_files, lock_findings, parse_edits, read_lock,
    store_findings,
};
use content::disc_mark::{self, Way};
use content::package::{Item, LOCK_FILE, Set};
use serde_json::{Value, json};

use super::files::{Known, Res, alone, known, root, set_file};
use super::load_set::{target, target_id};
use crate::app::package_set::read_set;

/// `package.list`: the set in order, then the packages that are off, with
/// why, and the edit target.
pub fn list(data: &Path) -> Value {
    let set = read_set(data);
    let target = target(data);
    let rows: Vec<Value> = set
        .listed
        .iter()
        .map(|l| {
            let mut v = serde_json::to_value(l).unwrap_or(Value::Null);
            v["target"] = json!(target.as_deref() == Some(l.id.as_str()));
            v["editable"] = json!(l.dir.is_some());
            v
        })
        .collect();
    json!({
        "packages": rows,
        "problems": set.problems,
        "content_hash": set.content_hash.map(|h| h.to_string()),
        "target": target,
        "dir": root(data).display().to_string(),
    })
}

/// What an item adds to a map, by builder (docs/apps/studio/studio-redesign.md,
/// "Contents").
fn builds(item: &Item) -> Vec<String> {
    use content::package::Kind::*;
    let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    match item.kind {
        Tag => match added_tag(item) {
            Some(k) => vec![format!("{}:{}", tags::defs::fourcc_text(k.group), k.path)],
            None => Vec::new(),
        },
        Edits => words(&["changed fields"]),
        Model => words(&["bitm", "shad", "mode", "phmo", "hlmt"]),
        Bitmap => words(&["bitm"]),
        Animation => words(&["jmad"]),
        Sound if changes_map(item) => words(&["snd!", "ugh!"]),
        Cinematic => words(&["scripts", "camera points", "cutscene flags"]),
        Screens => words(&["wgit", "wgtz"]),
        ScreenEdits => words(&["wgit"]),
        Links => words(&["menu buttons"]),
        Skin => words(&["skin", "wigl"]),
        _ => Vec::new(),
    }
}

fn scope_word(s: content::package::ItemScope) -> &'static str {
    use content::package::ItemScope::*;
    match s {
        Sim => "sim",
        Client => "client",
        Live => "live",
        PerFeature => "per-feature",
    }
}

/// The findings `h2 package check` makes about one package, as rows. With
/// `store`, the tag store's root, a file that is a raw resource or a tag
/// file of that store is a finding too (`workspace::store_findings`).
fn findings(k: &Known, id: &str, store: Option<&Path>) -> Res<Vec<Value>> {
    let (loaded, dir) = k.need(id)?;
    let mut out: Vec<Value> = Vec::new();
    let row = |kind: &str, message: String| json!({ "kind": kind, "message": message });
    if let Some(dir) = dir {
        match read_lock(dir) {
            Ok(Some(on_disc)) => {
                for f in lock_findings(&on_disc, &loaded.package.lock) {
                    out.push(row("lock", f));
                }
            }
            Ok(None) => out.push(row(
                "lock",
                format!("no {LOCK_FILE} (`h2 package build` or any package.* edit writes it)"),
            )),
            Err(e) => out.push(row("lock", e.to_string())),
        }
        for f in forbidden_files(dir) {
            out.push(row("files", f));
        }
    }
    if let Some(store) = store {
        for f in store_findings(store, loaded) {
            let mut r = row("store", f.what.clone());
            r["item"] = json!(f.item);
            r["file"] = json!(f.file);
            out.push(r);
        }
    }
    for f in check_package(loaded) {
        let mut r = row("item", f.what.clone());
        r["item"] = json!(f.item);
        r["file"] = json!(f.file);
        r["line"] = json!(f.line);
        out.push(r);
    }
    let file = set_file(&k.data)?;
    match Set::new(k.packages(), &file) {
        Ok(set) => {
            for p in set.problems.iter().filter(|p| p.package() == id) {
                out.push(row("set", p.to_string()));
            }
            let in_order: Vec<Loaded> = set
                .loaded
                .iter()
                .filter_map(|p| k.get(p.name()).map(|(l, _)| l.clone()))
                .collect();
            for f in check_set(&in_order) {
                if f.package == id || f.what.contains(&format!("package {id:?}")) {
                    let mut r = row("conflict", f.to_string());
                    r["item"] = json!(f.item);
                    out.push(r);
                }
            }
        }
        Err(e) => out.push(row("set", e.to_string())),
    }
    Ok(out)
}

/// `package.read`: the manifest, each item with what it builds, the lock
/// and the findings.
pub fn read(data: &Path, id: &str) -> Res {
    read_with(data, id, None)
}

/// [`read`], with the findings over `store` (the tag store's root).
pub fn read_with(data: &Path, id: &str, store: Option<&Path>) -> Res {
    let k = known(data);
    let problems = findings(&k, id, store)?;
    over(&k, &read_set(data), id, problems)
}

/// [`read_with`] for the window, which has the set: without the findings,
/// which take a walk of the whole tag store ([`problems`]).
pub(in crate::app) fn read_unchecked(data: &Path, set: &GameSet, id: &str) -> Res {
    // The others are asked nothing.
    let k = match alone(data, id) {
        Some(k) => k,
        None => known(data),
    };
    over(&k, set, id, Vec::new())
}

/// The findings of [`read_with`] alone. What kept them from being read is
/// one too.
pub(in crate::app) fn problems(data: &Path, id: &str, store: Option<&Path>) -> Vec<Value> {
    findings(&known(data), id, store).unwrap_or_else(|e| vec![json!({"kind": "read", "message": e.to_string()})])
}

fn over(k: &Known, set: &GameSet, id: &str, problems: Vec<Value>) -> Res {
    let (loaded, dir) = k.need(id)?;
    let manifest = &loaded.package.manifest;
    let items: Vec<Value> = manifest
        .items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let mut v = serde_json::to_value(item).unwrap_or(Value::Null);
            v["index"] = json!(i);
            v["asset"] = json!(format!("item:{id}:{i}"));
            v["builder"] = json!(builder(item.kind).map(|b| b.name));
            v["builds"] = json!(builds(item));
            v["scope"] = json!(scope_word(item.kind.scope()));
            v["changes_map"] = json!(changes_map(item));
            if ::workspace::edits::scoped_tag(item).is_some() {
                match edits_of(loaded, item)
                    .and_then(|edits| serde_json::to_value(edits).map_err(|e| e.to_string()))
                {
                    Ok(edits) => v["edits"] = edits,
                    Err(why) => v["edits_error"] = Value::String(why),
                }
            }
            v
        })
        .collect();
    let lock: Vec<Value> = loaded
        .package
        .lock
        .files
        .iter()
        .map(|(f, h)| json!({ "file": f, "sha256": h.to_string() }))
        .collect();
    let row = set.listed.iter().find(|l| l.id == id);
    let files = loaded.files.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice()));
    let from_disc = disc_mark::check_package(manifest, files, Way::Export).is_err();
    Ok(json!({
        "id": id,
        "package_id": loaded.package.id.to_string(),
        "origin": if dir.is_some() { "local" } else { "baked" },
        "dir": dir.as_ref().map(|d| d.display().to_string()),
        "editable": dir.is_some(),
        "on": row.is_some_and(|r| r.on),
        "why": row.and_then(|r| r.why.clone()),
        "target": dir.is_some() && target_id(&k.data).as_deref() == Some(id),
        "package": manifest.package,
        "from_disc": from_disc,
        "credit": manifest.credit,
        "items": items,
        "lock": lock,
        "problems": problems,
    }))
}

/// `package.check`: the refusals `h2 package check` makes for one package
/// (a stale lock, a cache map, a bundle or a dataset folder in its folder,
/// an item with no builder, a missing source, a source its builder refuses),
/// and its conflicts with the rest of the set.
pub fn check(data: &Path, id: &str) -> Res {
    check_with(data, id, None)
}

/// [`check`], with the findings over `store` (the tag store's root): a
/// file of the package that is a raw resource or a tag file of the user's
/// own store.
pub fn check_with(data: &Path, id: &str, store: Option<&Path>) -> Res {
    let k = known(data);
    let found = findings(&k, id, store)?;
    Ok(json!({
        "id": id,
        "ok": found.is_empty(),
        "count": found.len(),
        "findings": found,
    }))
}

/// The entries of an `edits` item's file.
pub(in crate::app) fn edits_of(loaded: &Loaded, item: &Item) -> Result<Vec<TagEdit>, String> {
    let source = item.source.as_deref().ok_or_else(|| "an edits item has no source".to_owned())?;
    let bytes = loaded.files.get(source).ok_or_else(|| format!("{source}: not in the package"))?;
    let text = String::from_utf8_lossy(bytes);
    parse_edits(&text)
        .map(|list| list.into_iter().map(|(e, _)| e).collect())
        .map_err(|f| format!("{source}: {}", f.why))
}
