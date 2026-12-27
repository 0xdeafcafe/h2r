//! The package document (docs/apps/studio/studio-redesign.md, "Packages" and
//! "Studio's side"): what `package.*` reads and writes. A package is a
//! folder under `<data>/packages/<id>/` with a `package.toml`, its files and
//! a `package.lock`; the user's order and what is off are
//! `<data>/packages/set.toml`; the edit target is `<data>/packages/target.txt`.
//!
//! Every write goes through one path: the new manifest is written, read back
//! with its files (`Loaded::from_dir`), put in the set (`content::package::Set`,
//! which keeps the always-on rule and refuses a cycle), and only then locked.
//! A manifest the set refuses is put back as it was.
//!
//! The built-in packages (`boot::packages::baked`) are read and listed; they
//! are never written.

use std::collections::BTreeSet;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Instant;

use ::workspace::journal::{self, Note, Row};
use ::workspace::{
    Loaded, PACKAGES_DIR, Target, added_tag, build_map, builder, changes_map, check_package,
    check_set, forbidden_files, lock_findings, read_lock, scope_of, store_findings,
};
use content::disc_mark::{self, Way};
use content::package::{
    ALWAYS_ON, Credit, Header, Item, Kind, LOCK_FILE, MANIFEST_FILE, Manifest, MapScope, Maps, PACKAGE_FORMAT,
    SET_FILE, Set, SetFile, valid_slug,
};
use serde_json::{Value, json};

use super::assets::read_set;

mod field_patch;
pub(crate) use field_patch::put_field_patch;

pub(crate) mod archive;
mod map_fork;
pub(crate) use map_fork::fork_map;
pub(crate) mod scenery;

/// The edit target's file under `<data>/packages/`: the package id and a
/// newline.
pub const TARGET_FILE: &str = "target.txt";

/// Why a call is refused.
#[derive(Debug)]
pub enum Refusal {
    /// A parameter is wrong.
    Params(String),
    /// The package, the set or the build cannot take it.
    Refused(String),
    /// A file did not read or write.
    Failed(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Params(m) | Refusal::Refused(m) | Refusal::Failed(m) => f.write_str(m),
        }
    }
}

type Res<T = Value> = Result<T, Refusal>;

use Refusal::{Failed, Params, Refused};

fn root(data: &Path) -> PathBuf {
    data.join(PACKAGES_DIR)
}

/// Every package that reads: the built-in ones, then the folders under
/// `<data>/packages/`, with the folder of a local one.
struct Known {
    data: PathBuf,
    all: Vec<(Loaded, Option<PathBuf>)>,
}

fn known(data: &Path) -> Known {
    let (baked, _) = boot::packages::baked();
    let mut all: Vec<(Loaded, Option<PathBuf>)> = baked.into_iter().map(|l| (l, None)).collect();
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root(data))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join(MANIFEST_FILE).is_file())
        .collect();
    dirs.sort();
    for dir in dirs {
        if let Ok(l) = Loaded::from_dir(&dir)
            && !all
                .iter()
                .any(|(b, _)| b.package.name() == l.package.name())
        {
            all.push((l, Some(dir)));
        }
    }
    Known {
        data: data.to_owned(),
        all,
    }
}

impl Known {
    fn packages(&self) -> Vec<content::package::Package> {
        self.all.iter().map(|(l, _)| l.package.clone()).collect()
    }

    fn get(&self, id: &str) -> Option<&(Loaded, Option<PathBuf>)> {
        self.all.iter().find(|(l, _)| l.package.name() == id)
    }

    /// The package, or why it is not here (a folder that does not read says
    /// what is wrong with it).
    fn need(&self, id: &str) -> Res<&(Loaded, Option<PathBuf>)> {
        if let Some(found) = self.get(id) {
            return Ok(found);
        }
        let dir = root(&self.data).join(id);
        if dir.join(MANIFEST_FILE).is_file()
            && let Err(e) = Loaded::from_dir(&dir)
        {
            return Err(Failed(e.to_string()));
        }
        Err(Params(format!(
            "no package {id:?} (package.list names them)"
        )))
    }

    /// A package under `<data>/packages/`, with its folder.
    fn local(&self, id: &str) -> Res<(&Loaded, PathBuf)> {
        let (loaded, dir) = self.need(id)?;
        match dir {
            Some(d) => Ok((loaded, d.clone())),
            None => Err(Refused(format!(
                "package {id:?} is built in: only a package under <data>/packages/ is edited"
            ))),
        }
    }
}

/// `set.toml`, or the default when there is none. A file that does not read
/// (or turns an always-on package off) is refused by what it says.
fn set_file(data: &Path) -> Res<SetFile> {
    match std::fs::read_to_string(root(data).join(SET_FILE)) {
        Ok(text) => SetFile::from_toml(&text).map_err(|e| Refused(e.to_string())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(SetFile::default()),
        Err(e) => Err(Failed(format!("{SET_FILE}: {e}"))),
    }
}

fn write_set_file(data: &Path, file: &SetFile) -> Res<()> {
    file.check().map_err(|e| Refused(e.to_string()))?;
    let dir = root(data);
    std::fs::create_dir_all(&dir).map_err(|e| Failed(format!("{}: {e}", dir.display())))?;
    let path = dir.join(SET_FILE);
    std::fs::write(&path, file.to_toml()).map_err(|e| Failed(format!("{}: {e}", path.display())))
}

/// The set the packages and `file` make, or why they cannot be ordered.
fn ordered(known: &Known, file: &SetFile) -> Res<Set> {
    Set::new(known.packages(), file).map_err(|e| Refused(e.to_string()))
}

// ---- the edit target ----

/// The edit target's id as the file holds it, whether or not it is still a
/// package.
fn target_id(data: &Path) -> Option<String> {
    let text = std::fs::read_to_string(root(data).join(TARGET_FILE)).ok()?;
    let id = text.trim();
    (!id.is_empty()).then(|| id.to_owned())
}

/// The edit target when it is a package under `<data>/packages/`.
pub fn target(data: &Path) -> Option<String> {
    let id = target_id(data)?;
    known(data)
        .get(&id)
        .is_some_and(|(_, d)| d.is_some())
        .then_some(id)
}

/// `package.target`: read the edit target, set it to the local package `id`,
/// or clear it.
pub fn edit_target(data: &Path, id: Option<&str>, clear: bool) -> Res {
    let file = root(data).join(TARGET_FILE);
    if clear && id.is_some() {
        return Err(Params("pass an id or clear, not both".into()));
    }
    if clear {
        match std::fs::remove_file(&file) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(Failed(format!("{}: {e}", file.display()))),
        }
    } else if let Some(id) = id {
        let k = known(data);
        k.local(id)?;
        std::fs::create_dir_all(root(data)).map_err(|e| Failed(e.to_string()))?;
        std::fs::write(&file, format!("{id}\n"))
            .map_err(|e| Failed(format!("{}: {e}", file.display())))?;
    }
    let k = known(data);
    let held = target_id(data);
    Ok(match held {
        Some(id) => match k.get(&id) {
            Some((l, Some(d))) => json!({
                "target": id,
                "name": l.package.manifest.package.name,
                "dir": d.display().to_string(),
            }),
            _ => json!({
                "target": null,
                "stale": id,
                "why": format!("{TARGET_FILE} names {id:?}, which is not a package under <data>/packages/"),
            }),
        },
        None => json!({ "target": null }),
    })
}

// ---- reading ----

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
                match super::mods::edits_of(loaded, item)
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
    let listed = read_set(data);
    let row = listed.listed.iter().find(|l| l.id == id);
    let problems = findings(&k, id, store)?;
    Ok(json!({
        "id": id,
        "package_id": loaded.package.id.to_string(),
        "origin": if dir.is_some() { "local" } else { "baked" },
        "dir": dir.as_ref().map(|d| d.display().to_string()),
        "editable": dir.is_some(),
        "on": row.is_some_and(|r| r.on),
        "why": row.and_then(|r| r.why.clone()),
        "target": target(data).as_deref() == Some(id),
        "package": manifest.package,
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

// ---- writing the manifest ----

fn safe_path(path: &str) -> bool {
    !path.is_empty()
        && !path.contains("..")
        && !path.starts_with(['/', '\\'])
        && !path.contains(':')
        && !path.contains('\0')
}

fn check_item_paths(item: &Item) -> Res<()> {
    for f in item.source.iter().chain(item.inputs.iter()) {
        if !safe_path(f) {
            return Err(Refused(format!(
                "{f:?} is not a path inside the package: no .., no drive or leading slash"
            )));
        }
    }
    Ok(())
}

/// Write `manifest` to `dir`, read the package back, put it in the set and
/// lock it. Anything refused puts the old manifest back.
fn commit(data: &Path, dir: &Path, manifest: &Manifest) -> Res<Loaded> {
    manifest.validate().map_err(|e| Refused(e.to_string()))?;
    for item in &manifest.items {
        check_item_paths(item)?;
    }
    let path = dir.join(MANIFEST_FILE);
    let old =
        std::fs::read_to_string(&path).map_err(|e| Failed(format!("{}: {e}", path.display())))?;
    content::store::write_atomic(&path, manifest.to_toml().as_bytes())
        .map_err(|e| Failed(format!("{}: {e}", path.display())))?;
    let undo = |why: Refusal| {
        let _ = content::store::write_atomic(&path, old.as_bytes());
        why
    };
    let loaded = Loaded::from_dir(dir).map_err(|e| undo(Refused(e.to_string())))?;
    let file = set_file(data).map_err(&undo)?;
    ordered(&known(data), &file).map_err(&undo)?;
    let lock = dir.join(LOCK_FILE);
    content::store::write_atomic(&lock, loaded.package.lock.to_toml().as_bytes())
        .map_err(|e| undo(Failed(format!("{}: {e}", lock.display()))))?;
    Ok(loaded)
}

/// Writes the lock of the package in `dir` again: a file of it changed.
pub(super) fn relock(dir: &Path) -> Res<()> {
    let loaded = Loaded::from_dir(dir).map_err(|e| Refused(e.to_string()))?;
    let lock = dir.join(LOCK_FILE);
    content::store::write_atomic(&lock, loaded.package.lock.to_toml().as_bytes())
        .map_err(|e| Failed(format!("{}: {e}", lock.display())))
}

/// A file of a package that goes elsewhere in it or out of it, or says
/// something else.
pub(super) struct Moved {
    pub from: String,
    /// `None` is out of the package.
    pub to: Option<String>,
    /// What is in it from then on; `None` is what was.
    pub bytes: Option<Vec<u8>>,
}

impl Moved {
    pub fn out(from: String) -> Self {
        Moved { from, to: None, bytes: None }
    }

    /// It stays where it is, with `text` in it.
    pub fn written(file: String, text: String) -> Self {
        Moved { to: Some(file.clone()), from: file, bytes: Some(text.into_bytes()) }
    }
}

/// Moves files of local package `id`, and the items they are of, as one
/// change. All are as they were when it is refused.
pub(super) fn move_files(data: &Path, id: &str, moves: &[Moved]) -> Res<()> {
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let was = &loaded.package.manifest;
    // Each file before and after.
    let mut files = std::collections::BTreeMap::<&str, [Option<Vec<u8>>; 2]>::new();
    for m in moves {
        if let Some(bad) = [Some(&m.from), m.to.as_ref()].into_iter().flatten().find(|p| !safe_path(p)) {
            return Err(Refused(format!("{bad:?} is not a path inside the package")));
        }
        let path = dir.join(&m.from);
        let before = std::fs::read(&path).map_err(|e| Failed(format!("{}: {e}", path.display())))?;
        if let Some(to) = &m.to {
            let after = m.bytes.clone().unwrap_or_else(|| before.clone());
            if files.entry(to).or_default()[1].replace(after).is_some() {
                return Err(Refused(format!("two files would be {to}")));
            }
        }
        files.entry(&m.from).or_default()[0] = Some(before);
    }
    let from = |source: &str| moves.iter().find(|m| m.from == source);
    for (rel, [before, _]) in &mut files {
        if from(rel).is_none() {
            *before = std::fs::read(dir.join(rel)).ok();
        }
    }
    let mut manifest = was.clone();
    manifest.items.retain_mut(|item| {
        let Some(source) = item.source.clone() else { return true };
        match from(&source) {
            Some(Moved { to: None, .. }) => false,
            Some(Moved { to, .. }) => {
                item.source.clone_from(to);
                true
            }
            // What was where another goes.
            None => !files.contains_key(source.as_str()),
        }
    });
    let put = |after: bool| -> std::io::Result<()> {
        for (rel, states) in &files {
            let path = dir.join(rel);
            match &states[usize::from(after)] {
                Some(bytes) => {
                    if let Some(folder) = path.parent() {
                        std::fs::create_dir_all(folder)?;
                    }
                    content::store::write_atomic(&path, bytes)?;
                }
                None => match std::fs::remove_file(&path) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                    _ => {}
                },
            }
        }
        Ok(())
    };
    let done = put(true).map_err(|e| Failed(format!("{}: {e}", dir.display()))).and_then(|()| commit(data, &dir, &manifest));
    if let Err(why) = done {
        return Err(match put(false) {
            Ok(()) => why,
            Err(e) => Failed(format!("{why}. Could not put the files back: {e}")),
        });
    }
    for rel in files.iter().filter(|(_, states)| states[1].is_none()).map(|(rel, _)| rel) {
        // A folder goes with the last file in it.
        if let Some(folder) = dir.join(rel).parent() {
            let _ = std::fs::remove_dir(folder);
        }
    }
    let changed = files.iter().filter(|(_, [before, after])| before != after);
    let files = changed.map(|(rel, [before, after])| (*rel, before.as_deref(), after.as_deref())).collect();
    Wrote { files, ..Wrote::manifest(was, &manifest) }.record(id, &dir, Vec::new())
}

/// Save an editor's source, updating its original item when it belongs to
/// this target. A new document gets an unused path even if the title matches.
pub(super) fn put_document(
    data: &Path,
    id: &str,
    kind: Kind,
    origin: Option<&Path>,
    suggested: &str,
    bytes: &[u8],
) -> Res<PathBuf> {
    put_source(data, id, kind, origin, suggested, None, bytes).map(|(path, _)| path)
}

/// Where [`put_document`] would write in package `id`, read and not
/// written: the source of the item `origin` is, and true; else the free
/// path it would add, and false. What an editor shows as its Save
/// destination, so the two never disagree.
pub(super) fn document_place(data: &Path, id: &str, kind: Kind, origin: Option<&Path>, suggested: &str) -> Res<(String, bool)> {
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let own = loaded.package.manifest.items.iter().find(|i| {
        i.kind == kind && i.source.as_ref().is_some_and(|p| origin.is_some_and(|path| path == dir.join(p)))
    });
    match own {
        Some(item) => item.source.clone().map(|s| (s, true)).ok_or_else(|| Refused("the item has no source".into())),
        None => Ok((free_source(loaded, &dir, suggested), false)),
    }
}

/// `suggested`, or the first `<stem>-<n>.<ext>` no file of the package
/// holds.
fn free_source(loaded: &Loaded, dir: &Path, suggested: &str) -> String {
    let used = |s: &str| loaded.files.contains_key(s) || dir.join(s).symlink_metadata().is_ok();
    let mut source = suggested.to_owned();
    let (stem, extension) = suggested.rsplit_once('.').expect("editor sources have extensions");
    let mut suffix = 2;
    while used(&source) {
        source = format!("{stem}-{suffix}.{extension}");
        suffix += 1;
    }
    source
}

/// Save a grip in its package, checking that the item the editor opened
/// still points to the same source and that its bytes were unchanged.
pub(super) fn put_grip(
    data: &Path,
    id: &str,
    original: Option<(usize, &str, &str)>,
    suggested: &str,
    bytes: &[u8],
) -> Res<(PathBuf, usize)> {
    let path = if let Some((index, source, text)) = original {
        let known = known(data);
        let (loaded, dir) = known.local(id)?;
        let same_item = loaded.package.manifest.items.get(index).is_some_and(|item| {
            item.kind == Kind::VrGrip && item.source.as_deref() == Some(source)
        });
        if !same_item || loaded.files.get(source).map(Vec::as_slice) != Some(text.as_bytes()) {
            return Err(Refused(format!("{id}: {source} changed on disk. Reopen it before editing.")));
        }
        Some(dir.join(source))
    } else {
        None
    };
    put_source(data, id, Kind::VrGrip, path.as_deref(), suggested, None, bytes)
}

/// The tag the `sound` item of `package` with source `source` writes.
pub(super) fn item_tag(data: &Path, package: &str, source: &str) -> Option<String> {
    let known = known(data);
    let (loaded, _) = known.get(package)?;
    let mut items = loaded.package.manifest.items.iter();
    items.find(|i| i.kind == Kind::Sound && i.source.as_deref() == Some(source))?.tag.clone()
}

/// The folder of package `id` and its `sound` items: the path of the tag
/// each is for, and its source. Unsorted has none before it is made.
pub(super) fn sound_sources(data: &Path, id: &str) -> Res<(PathBuf, Vec<(String, String)>)> {
    tag_sources(data, id, Kind::Sound)
}

/// The folder of package `id` and its items of `kind`: the path of the tag
/// each is for, and its source. Unsorted has none before it is made.
pub(super) fn tag_sources(data: &Path, id: &str, kind: Kind) -> Res<(PathBuf, Vec<(String, String)>)> {
    let k = known(data);
    let (loaded, dir) = match k.need(id) {
        Ok(found) => found,
        Err(Params(_)) if id == "scratch" => return Ok((root(data).join(id), Vec::new())),
        Err(e) => return Err(e),
    };
    let items = loaded.package.manifest.items.iter().filter(|i| i.kind == kind);
    let items = items.filter_map(|i| i.tag.clone().zip(i.source.clone())).collect();
    Ok((dir.clone().unwrap_or_else(|| root(data).join(id)), items))
}

/// Writes `text` as `source`, the file of the tag at path `tag` that names
/// sounds of package `id`'s own. The build has only the tags of the items
/// before an item, so its item goes after the last of them.
pub(super) fn put_after_sounds(data: &Path, id: &str, source: &str, tag: &str, text: &str) -> Res<()> {
    if !safe_path(source) {
        return Err(Refused(format!("{source:?} is not a path inside the package")));
    }
    let (loaded, dir) = known(data).local(id).map(|(l, dir)| (l.clone(), dir))?;
    let path = dir.join(source);
    let old = std::fs::read(&path).ok();
    let mut manifest = loaded.package.manifest.clone();
    let mine = |i: &Item| i.kind == Kind::Tag && i.source.as_deref() == Some(source);
    let item = manifest.items.iter().find(|i| mine(i)).cloned().unwrap_or_else(|| Item {
        kind: Kind::Tag,
        source: Some(source.to_owned()),
        inputs: Vec::new(),
        tag: Some(tag.to_owned()),
        maps: Maps::default(),
        replaces: None,
        was: None,
        like: None,
        preset: None,
    });
    manifest.items.retain(|i| !mine(i));
    let patches = read_patches(data, id)?;
    let own = |i: &Item| i.kind == Kind::Sound && !::workspace::patches::is_lowered(&patches, i);
    let at = manifest.items.iter().rposition(own).map_or(0, |n| n + 1);
    manifest.items.insert(at, item);
    let failed = |e: std::io::Error| Failed(format!("{}: {e}", path.display()));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(failed)?;
    }
    content::store::write_atomic(&path, text.as_bytes()).map_err(failed)?;
    if let Err(why) = commit(data, &dir, &manifest) {
        let _ = match &old {
            Some(old) => content::store::write_atomic(&path, old),
            None => std::fs::remove_file(&path),
        };
        return Err(why);
    }
    let mut wrote = Wrote::manifest(&loaded.package.manifest, &manifest);
    wrote.files.push((source, old.as_deref(), Some(text.as_bytes())));
    wrote.record(id, &dir, Vec::new())
}

/// Sounds have an identity even across sessions: their target tag or clip id.
pub(super) fn put_sound(
    data: &Path,
    id: &str,
    clip: &str,
    tag: Option<&str>,
    bytes: &[u8],
) -> Res<PathBuf> {
    let tag = tag.map(|t| t.trim().replace('/', "\\"));
    if let Some(t) = &tag
        && (t.is_empty() || t.contains("..") || t.starts_with('\\') || t.contains('\0'))
    {
        return Err(Params(format!("{t:?} is not a tag path")));
    }
    let source = match &tag {
        Some(t) => format!(
            "sounds/{}-{}.wav",
            super::sound_import::file_stem(t, "sound"),
            &content_hash::Sha256::of(t.to_ascii_lowercase().as_bytes()).to_string()[..16],
        ),
        None => format!("sounds/{clip}.wav"),
    };
    let wav = ::workspace::import::read_wav(bytes).map_err(|e| Refused(e.to_string()))?;
    ::workspace::import::encode(&wav).map_err(|e| Refused(e.to_string()))?;
    let dir = known(data).local(id)?.1;
    put_source(data, id, Kind::Sound, Some(&dir.join(&source)), &source, tag.map(|t| (t, Maps::default())), bytes).map(|(path, _)| path)
}

fn put_source(
    data: &Path,
    id: &str,
    kind: Kind,
    origin: Option<&Path>,
    suggested: &str,
    binding: Option<(String, Maps)>,
    bytes: &[u8],
) -> Res<(PathBuf, usize)> {
    let (tag, maps) = binding.unzip();
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let mut manifest = loaded.package.manifest.clone();
    // Mouths given to a sound are no audio of it to write over.
    let mouths = |i: &Item| i.source.as_ref().is_some_and(|s| s.ends_with(::sound_edit::mouths::EXTENSION));
    let at = manifest.items.iter().position(|i| {
        i.kind == kind && !mouths(i) && (i.source.as_ref().is_some_and(|p| origin.is_some_and(|path| path == dir.join(p)))
            || (kind == Kind::Sound && tag.as_ref().zip(i.tag.as_ref()).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))))
    });
    let existing = at.map(|i| &manifest.items[i]);
    let source = if let Some(item) = existing {
        if kind == Kind::Sound && item.tag != tag
            && !item.tag.as_ref().zip(tag.as_ref()).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
        {
            return Err(Refused(format!("{suggested} belongs to another sound")));
        }
        item.source.clone().ok_or_else(|| Refused("the item has no source".into()))?
    } else {
        let used = |s: &str| loaded.files.contains_key(s) || dir.join(s).symlink_metadata().is_ok();
        if kind == Kind::Sound && used(suggested) {
            return Err(Refused(format!("{suggested} already exists")));
        }
        free_source(loaded, &dir, suggested)
    };
    if !safe_path(&source) || bytes.len() as u64 > ::workspace::MAX_FILE_BYTES {
        return Err(Refused(format!("invalid package source {source:?}")));
    }
    if manifest.items.iter().enumerate().any(|(i, item)| {
        Some(i) != at && (item.source.as_deref() == Some(&source) || item.inputs.contains(&source))
    }) {
        return Err(Refused(format!("{source} is shared by another item")));
    }
    let path = dir.join(&source);
    let root = root(data);
    for entry in path.ancestors().take_while(|p| p.starts_with(&root)) {
        match entry.symlink_metadata() {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(Refused(format!("{} is a symlink", entry.display())));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(Failed(format!("{}: {e}", entry.display()))),
        }
    }
    let added = existing.is_none().then(|| Item {
        kind, source: Some(source.clone()), inputs: Vec::new(), tag,
        maps: maps.unwrap_or_default(), replaces: None, was: None, like: None, preset: None,
    });
    if let Some(item) = &added {
        manifest.items.push(item.clone());
    }
    let old = loaded.files.get(&source).cloned();
    let write = |bytes: &[u8]| content::store::write_atomic(&path, bytes);
    write(bytes).map_err(|e| Failed(format!("{}: {e}", path.display())))?;
    if let Err(why) = commit(data, &dir, &manifest) {
        let restored = match loaded.files.get(&source) {
            Some(old) => write(old),
            None => std::fs::remove_file(&path),
        };
        return Err(match restored {
            Ok(()) => why,
            Err(e) => Failed(format!("{why}. Could not restore {}: {e}", path.display())),
        });
    }
    journal_file(id, &dir, &source, added, old.as_deref(), Some(bytes))?;
    Ok((path, at.unwrap_or(manifest.items.len() - 1)))
}

/// One change in package `id`'s journal (`app::package_journal`): file
/// `rel` from `before` to `after`, with the manifest entry `item` the
/// write added or took out.
fn journal_file(id: &str, dir: &Path, rel: &str, item: Option<Item>, before: Option<&[u8]>, after: Option<&[u8]>) -> Res<()> {
    let row = journal::file_row(dir, rel, item, before, after).map_err(Failed)?;
    super::package_journal::record(id, dir, Note::default(), row.into_iter().collect())
        .map(drop)
        .map_err(Failed)
}

/// What a package write leaves in its journal: the manifest before and
/// after, the files it wrote with their bytes before and after, and the
/// change's name when Studio's own does not say it.
#[derive(Default)]
struct Wrote<'a> {
    manifest: Option<(&'a Manifest, &'a Manifest)>,
    files: Vec<(&'a str, Option<&'a [u8]>, Option<&'a [u8]>)>,
    note: Note,
}

impl<'a> Wrote<'a> {
    fn manifest(before: &'a Manifest, after: &'a Manifest) -> Self {
        Self { manifest: Some((before, after)), ..Self::default() }
    }

    fn named(mut self, name: String) -> Self {
        self.note.name = Some(name);
        self
    }

    /// One change in package `id`'s journal; none when nothing changed.
    fn record(self, id: &str, dir: &Path, mut rows: Vec<Row>) -> Res<()> {
        for (rel, before, after) in self.files {
            rows.extend(journal::file_row(dir, rel, None, before, after).map_err(Failed)?);
        }
        if let Some((before, after)) = self.manifest {
            rows.extend(journal::diff_manifest(before, after).map_err(Failed)?);
        }
        super::package_journal::record(id, dir, self.note, rows).map(drop).map_err(Failed)
    }
}

/// The manifest of local package `id`.
pub(super) fn manifest_of(data: &Path, id: &str) -> Res<Manifest> {
    Ok(known(data).local(id)?.0.package.manifest.clone())
}

/// A revert's manifest (`App::change_revert`), locked. The journal records
/// the revert, not this write.
pub(super) fn restore_manifest(data: &Path, id: &str, manifest: &Manifest) -> Res<()> {
    let dir = local_dir(data, id)?;
    commit(data, &dir, manifest).map(drop)
}

/// The folder of local package `id`.
pub fn local_dir(data: &Path, id: &str) -> Res<PathBuf> {
    known(data).local(id).map(|(_, d)| d)
}

/// A revert's file (`App::change_revert`): put `bytes` in `rel` and add the
/// manifest entry `item` when the package has none for it, or with no
/// bytes take the file and `item` out; then lock. The journal records the
/// revert, not this write.
pub fn restore_file(data: &Path, id: &str, rel: &str, item: Option<&Item>, bytes: Option<&[u8]>) -> Res<()> {
    if !safe_path(rel) {
        return Err(Refused(format!("{rel:?} is not a path inside the package")));
    }
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let mut manifest = loaded.package.manifest.clone();
    let names = |i: &Item, it: &Item| i.kind == it.kind && i.source == it.source;
    let path = dir.join(rel);
    let fail = |e: std::io::Error| Failed(format!("{}: {e}", path.display()));
    match bytes {
        Some(b) => {
            if let Some(it) = item
                && !manifest.items.iter().any(|i| names(i, it))
            {
                manifest.items.push(it.clone());
            }
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(fail)?;
            }
            content::store::write_atomic(&path, b).map_err(fail)?;
            commit(data, &dir, &manifest)?;
        }
        None => {
            if let Some(it) = item {
                manifest.items.retain(|i| !names(i, it));
            }
            commit(data, &dir, &manifest)?;
            match std::fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(fail(e)),
            }
            let lock = dir.join(LOCK_FILE);
            let l = Loaded::from_dir(&dir).map_err(|e| Refused(e.to_string()))?;
            content::store::write_atomic(&lock, l.package.lock.to_toml().as_bytes())
                .map_err(|e| Failed(format!("{}: {e}", lock.display())))?;
        }
    }
    Ok(())
}

fn changed(id: &str, loaded: &Loaded) -> Value {
    json!({
        "id": id,
        "package_id": loaded.package.id.to_string(),
        "items": loaded.package.manifest.items.len(),
    })
}

/// `package.new`: an empty package folder with its manifest and lock.
pub fn new(data: &Path, id: &str, name: &str) -> Res {
    new_with_item(data, id, name, None)
}

/// Make Unsorted (the local package `scratch`, `patch_store::SCRATCH`)
/// when it is not there: every save with no package chosen goes to it
/// (docs/apps/studio/frame.md, "Saves to"). Answers whether it was made.
pub fn ensure_unsorted(data: &Path) -> Res<bool> {
    let id = super::patch_store::SCRATCH;
    if read(data, id).is_ok() {
        return Ok(false);
    }
    new(data, id, super::patch_store::SCRATCH_LABEL)?;
    Ok(true)
}

fn new_with_item(data: &Path, id: &str, name: &str, first: Option<(Item, &[u8])>) -> Res {
    if !valid_slug(id) {
        return Err(Params(format!(
            "{id:?} is not a package id: lowercase letters, digits and '-'"
        )));
    }
    if ALWAYS_ON.contains(&id) {
        return Err(Refused(format!(
            "{id:?} is always on and is ours: choose another id"
        )));
    }
    let dir = root(data).join(id);
    if known(data).get(id).is_some() || dir.exists() {
        return Err(Refused(format!("package {id:?} exists")));
    }
    let manifest = Manifest {
        package: Header {
            format: PACKAGE_FORMAT,
            id: id.to_owned(),
            name: name.to_owned(),
            description: None,
            image: None,
            requires: Vec::new(),
            after: Vec::new(),
            features: Vec::new(),
            built_from_disc: false,
        },
        credit: Credit::default(),
        items: first.iter().map(|(item, _)| item.clone()).collect(),
    };
    manifest.validate().map_err(|e| Params(e.to_string()))?;
    std::fs::create_dir_all(root(data)).and_then(|()| std::fs::create_dir(&dir)).map_err(|e| Failed(format!("{}: {e}", dir.display())))?;
    let made = (|| -> Res<Loaded> {
        if let Some((item, bytes)) = first {
            let source = item.source.expect("the first patch has a source");
            content::store::write_atomic(&dir.join(&source), bytes)
                .map_err(|e| Failed(format!("{source}: {e}")))?;
        }
        let path = dir.join(MANIFEST_FILE);
        std::fs::write(&path, manifest.to_toml())
            .map_err(|e| Failed(format!("{}: {e}", path.display())))?;
        let loaded = Loaded::from_dir(&dir).map_err(|e| Failed(e.to_string()))?;
        std::fs::write(dir.join(LOCK_FILE), loaded.package.lock.to_toml())
            .map_err(|e| Failed(format!("{LOCK_FILE}: {e}")))?;
        Ok(loaded)
    })();
    match made {
        Ok(loaded) => {
            let mut v = changed(id, &loaded);
            v["dir"] = json!(dir.display().to_string());
            Ok(v)
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(&dir);
            Err(e)
        }
    }
}

/// The manifest with `path` set in its `[package]` table (`name`,
/// `description`, `image`, `requires`, `after`, `features`) or `[credit]`
/// (`credit.authors`, `credit.notes`, ...). A null value removes an optional
/// field. A field the table does not have, or a value of the wrong type, is
/// refused by the manifest's own reader.
fn edit_header(m: &Manifest, path: &str, value: &Value) -> Result<Manifest, String> {
    let (table, key) = match path.split_once('.') {
        Some(("credit", key)) => ("credit", key),
        Some(_) => {
            return Err(format!(
                "{path:?} is a [package] field (name, description, image, requires, after, features) or credit.<field>"
            ));
        }
        None => ("package", path),
    };
    if table == "package" && matches!(key, "id" | "format") {
        return Err(format!(
            "a package's {key} is not edited: the id is its folder's name, so make a new package"
        ));
    }
    let mut v = serde_json::to_value(m).map_err(|e| e.to_string())?;
    let obj = v
        .get_mut(table)
        .and_then(Value::as_object_mut)
        .ok_or_else(|| format!("the manifest has no {table} table"))?;
    if value.is_null() {
        obj.remove(key);
    } else {
        obj.insert(key.to_owned(), value.clone());
    }
    serde_json::from_value(v).map_err(|e| format!("{path}: {e}"))
}

/// `package.set`.
pub fn set(data: &Path, id: &str, path: &str, value: &Value) -> Res {
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let manifest = edit_header(&loaded.package.manifest, path, value).map_err(Params)?;
    let l = commit(data, &dir, &manifest)?;
    Wrote::manifest(&loaded.package.manifest, &manifest).record(id, &dir, Vec::new())?;
    let mut v = changed(id, &l);
    v["path"] = json!(path);
    v["value"] = value.clone();
    Ok(v)
}

/// The file a package's own picture goes in, by its form.
const PICTURE: &str = "picture";

/// `package.picture`: the PNG or JPEG at `from` becomes the package's
/// picture (`[package] image`), copied into its folder; `None` takes the
/// picture off, and leaves its file.
pub fn picture(data: &Path, id: &str, from: Option<&Path>) -> Res {
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let before = &loaded.package.manifest;
    let mut manifest = before.clone();
    let Some(from) = from else {
        manifest.package.image = None;
        let l = commit(data, &dir, &manifest)?;
        Wrote::manifest(before, &manifest).record(id, &dir, Vec::new())?;
        return Ok(changed(id, &l));
    };
    let bytes = std::fs::read(from).map_err(|_| Params(format!("Can't read the picture {}", from.display())))?;
    if bytes.len() > live_proto::map_variants::MAX_PREVIEW {
        return Err(Refused(format!("The picture is over {} KB", live_proto::map_variants::MAX_PREVIEW / 1024)));
    }
    content::map_list::decode_image(&bytes)
        .map_err(|e| Refused(format!("{} is not a PNG or JPEG Studio can read: {e}", from.display())))?;
    let form = if bytes.starts_with(b"\x89PNG") { "png" } else { "jpg" };
    let rel = format!("{PICTURE}.{form}");
    let path = dir.join(&rel);
    let old = std::fs::read(&path).ok();
    // An item's own file is not written over.
    if before.items.iter().any(|i| i.source.as_ref() == Some(&rel) || i.inputs.contains(&rel)) {
        return Err(Refused(format!("an item of {id} is {rel}: rename its file first")));
    }
    let failed = |e: std::io::Error| Failed(format!("{}: {e}", path.display()));
    content::store::write_atomic(&path, &bytes).map_err(failed)?;
    manifest.package.image = Some(rel.clone());
    let l = commit(data, &dir, &manifest).inspect_err(|_| {
        let _ = match &old {
            Some(old) => std::fs::write(&path, old),
            None => std::fs::remove_file(&path),
        };
    })?;
    Wrote {
        files: vec![(rel.as_str(), old.as_deref(), Some(bytes.as_slice()))],
        ..Wrote::manifest(before, &manifest)
    }
    .record(id, &dir, Vec::new())?;
    let mut v = changed(id, &l);
    v["image"] = json!(rel);
    Ok(v)
}

fn item_index(m: &Manifest, index: usize) -> Res<()> {
    if index >= m.items.len() {
        return Err(Params(format!(
            "the package has {} items: no item {index}",
            m.items.len()
        )));
    }
    Ok(())
}

/// `package.item.add`: an item from its manifest form (`{kind, source?,
/// inputs?, tag?, maps?}`), at `at` or last. Its files must be in the
/// package already.
pub fn item_add(data: &Path, id: &str, item: &Value, at: Option<usize>) -> Res {
    item_add_as(data, id, item, at, Note::default())
}

/// [`item_add`] with the journal's `note`: an item moved here from another
/// package (`App::move_rows`).
pub(super) fn item_add_as(data: &Path, id: &str, item: &Value, at: Option<usize>, note: Note) -> Res {
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let item: Item =
        serde_json::from_value(item.clone()).map_err(|e| Params(format!("item: {e}")))?;
    let mut manifest = loaded.package.manifest.clone();
    let at = at.unwrap_or(manifest.items.len());
    if at > manifest.items.len() {
        return Err(Params(format!(
            "at: the package has {} items",
            manifest.items.len()
        )));
    }
    manifest.items.insert(at, item);
    let l = commit(data, &dir, &manifest)?;
    Wrote { note, ..Wrote::manifest(&loaded.package.manifest, &manifest) }.record(id, &dir, Vec::new())?;
    let mut v = changed(id, &l);
    v["item"] = json!(at);
    v["asset"] = json!(format!("item:{id}:{at}"));
    Ok(v)
}

/// `package.item.set`: one field of an item (`kind`, `source`, `inputs`,
/// `tag`, `maps`); null removes an optional one.
pub fn item_set(data: &Path, id: &str, index: usize, path: &str, value: &Value) -> Res {
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    item_index(&loaded.package.manifest, index)?;
    let mut v =
        serde_json::to_value(&loaded.package.manifest).map_err(|e| Failed(e.to_string()))?;
    let item = v
        .get_mut("item")
        .and_then(|i| i.get_mut(index))
        .and_then(Value::as_object_mut)
        .ok_or_else(|| Failed("the manifest has no item table".into()))?;
    if value.is_null() {
        item.remove(path);
    } else {
        item.insert(path.to_owned(), value.clone());
    }
    let manifest: Manifest =
        serde_json::from_value(v).map_err(|e| Params(format!("item {index} {path}: {e}")))?;
    let l = commit(data, &dir, &manifest)?;
    Wrote::manifest(&loaded.package.manifest, &manifest).record(id, &dir, Vec::new())?;
    let mut out = changed(id, &l);
    out["item"] = json!(index);
    out["path"] = json!(path);
    Ok(out)
}

/// `package.item.remove`: the item leaves the manifest; its files stay in
/// the folder.
pub fn item_remove(data: &Path, id: &str, index: usize) -> Res {
    item_remove_as(data, id, index, Note::default())
}

/// [`item_remove`] with the journal's `note`: an item moved to another
/// package (`App::move_rows`).
pub(super) fn item_remove_as(data: &Path, id: &str, index: usize, note: Note) -> Res {
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    item_index(&loaded.package.manifest, index)?;
    let mut manifest = loaded.package.manifest.clone();
    let gone = manifest.items.remove(index);
    let l = commit(data, &dir, &manifest)?;
    Wrote { note, ..Wrote::manifest(&loaded.package.manifest, &manifest) }.record(id, &dir, Vec::new())?;
    let mut v = changed(id, &l);
    v["removed"] = serde_json::to_value(&gone).unwrap_or(Value::Null);
    v["index"] = json!(index);
    Ok(v)
}

/// Each `(kind, source, tag)` of `items` an item of local package `id`,
/// added last unless an item of that kind already has that source; their
/// files must be in the package already. The music editor's sidecars and
/// the sound editor's extra permutations (docs/apps/studio/rich-editors.md,
/// "Replace a permutation"). Whether the manifest changed.
pub fn ensure_items(data: &Path, id: &str, items: &[(Kind, String, Option<String>)]) -> Res<bool> {
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let mut manifest = loaded.package.manifest.clone();
    let mut added = false;
    for (kind, source, tag) in items {
        if manifest.items.iter().any(|i| i.kind == *kind && i.source.as_deref() == Some(source.as_str())) {
            continue;
        }
        manifest.items.push(Item {
            kind: *kind,
            source: Some(source.clone()),
            inputs: Vec::new(),
            tag: tag.clone(),
            maps: Maps::default(),
            replaces: None,
            was: None,
            like: None,
            preset: None,
        });
        added = true;
    }
    if added {
        commit(data, &dir, &manifest)?;
        Wrote::manifest(&loaded.package.manifest, &manifest).record(id, &dir, Vec::new())?;
    }
    Ok(added)
}

/// The edits file the window and `tag.set` write for `map`: a path in the
/// package, which is also the `edits` item's source.
pub fn edits_file(map: &str) -> String {
    format!("edits/{map}.yaml")
}

/// Put `text` in the local package `id` as `edits/<map>.yaml`, with the
/// `edits` item that names it (its `maps` just `map`), and lock the
/// package. Empty text removes the file and its item. Answers whether
/// anything changed on disc.
pub fn put_edits(data: &Path, id: &str, map: &str, text: &str) -> Res<bool> {
    if map.is_empty() || !map.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err(Params(format!(
            "map {map:?} cannot name a file: letters, digits, '_' and '-'"
        )));
    }
    put_edits_at(
        data,
        id,
        &edits_file(map),
        content::package::Maps::Names(vec![map.to_owned()]),
        text,
    )
}

/// [`put_edits`] for any file of the package: `rel` is the file and the
/// `edits` item's source, `maps` the item's scope when the item is made.
/// Empty text removes the file and its item.
pub fn put_edits_at(
    data: &Path,
    id: &str,
    rel: &str,
    maps: content::package::Maps,
    text: &str,
) -> Res<bool> {
    put_item_file(data, id, content::package::Kind::Edits, rel, maps, text)
}

/// The text of file `rel` of the local package `id`, when one of its items
/// of `kind` has it as its source; `None` when there is no such item or the
/// file is not there.
pub fn item_file(data: &Path, id: &str, kind: Kind, rel: &str) -> Res<Option<String>> {
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let has = loaded
        .package
        .manifest
        .items
        .iter()
        .any(|i| i.kind == kind && i.source.as_deref() == Some(rel));
    if !has {
        return Ok(None);
    }
    match std::fs::read_to_string(dir.join(rel)) {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Failed(format!("{}: {e}", dir.join(rel).display()))),
    }
}

/// [`put_edits_at`] for an item of any `kind` whose source is one text
/// file: put `text` in `rel` with the item that names it, and lock the
/// package; empty text removes the file and its item.
pub fn put_item_file(
    data: &Path,
    id: &str,
    kind: Kind,
    rel: &str,
    maps: content::package::Maps,
    text: &str,
) -> Res<bool> {
    if !safe_path(rel) {
        return Err(Refused(format!(
            "{rel:?} is not a path inside the package: no .., no drive or leading slash"
        )));
    }
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let path = dir.join(rel);
    let at = loaded
        .package
        .manifest
        .items
        .iter()
        .position(|i| i.kind == kind && i.source.as_deref() == Some(rel));
    let relock = |dir: &Path| -> Res<()> {
        let l = Loaded::from_dir(dir).map_err(|e| Refused(e.to_string()))?;
        let lock = dir.join(LOCK_FILE);
        std::fs::write(&lock, l.package.lock.to_toml())
            .map_err(|e| Failed(format!("{}: {e}", lock.display())))
    };
    if text.is_empty() {
        let Some(at) = at else {
            return Ok(false);
        };
        let mut manifest = loaded.package.manifest.clone();
        let item = manifest.items.remove(at);
        let old = loaded.files.get(rel).cloned();
        commit(data, &dir, &manifest)?;
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(Failed(format!("{}: {e}", path.display()))),
        }
        relock(&dir)?;
        journal_file(id, &dir, rel, Some(item), old.as_deref(), None)?;
        return Ok(true);
    }
    if at.is_some() && std::fs::read_to_string(&path).is_ok_and(|t| t == text) {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| Failed(format!("{}: {e}", parent.display())))?;
    }
    let old = std::fs::read(&path).ok();
    std::fs::write(&path, text).map_err(|e| Failed(format!("{}: {e}", path.display())))?;
    if at.is_some() {
        relock(&dir)?;
        journal_file(id, &dir, rel, None, old.as_deref(), Some(text.as_bytes()))?;
        return Ok(true);
    }
    let mut manifest = loaded.package.manifest.clone();
    let item = Item {
        kind,
        source: Some(rel.to_owned()),
        inputs: Vec::new(),
        tag: None,
        maps,
        replaces: None,
        was: None,
        like: None,
        preset: None,
    };
    manifest.items.push(item.clone());
    if let Err(e) = commit(data, &dir, &manifest) {
        let _ = std::fs::remove_file(&path);
        return Err(e);
    }
    journal_file(id, &dir, rel, Some(item), old.as_deref(), Some(text.as_bytes()))?;
    Ok(true)
}

/// The patches of local package `id` (`patches.yaml`); none when it has no
/// list yet, and none for `scratch` before it exists.
pub fn read_patches(data: &Path, id: &str) -> Res<Vec<::workspace::patches::Patch>> {
    let k = known(data);
    let dir = match k.local(id) {
        Ok((_, dir)) => dir,
        Err(Params(_)) if id == "scratch" => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let file = dir.join(::workspace::patches::FILE);
    match std::fs::read_to_string(&file) {
        Ok(text) => ::workspace::patches::parse(&text).map_err(Refused),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(Failed(format!("{}: {e}", file.display()))),
    }
}

/// Write `list` as local package `id`'s `patches.yaml` and what it lowers
/// to ([`::workspace::patches::lower`]): the files under `patches/` and the
/// items that name them, in place of the items the list made before. The
/// package's other items stay. Answers whether anything changed on disc.
pub fn put_patches(
    data: &Path,
    id: &str,
    list: &[::workspace::patches::Patch],
    lowered: &::workspace::patches::Lowered,
) -> Res<bool> {
    use ::workspace::patches as pt;
    let old_list = read_patches(data, id)?;
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let text = pt::text(list).map_err(Refused)?;
    let file = dir.join(pt::FILE);
    let old_text = std::fs::read_to_string(&file).unwrap_or_default();
    let mut manifest = loaded.package.manifest.clone();
    manifest
        .items
        .retain(|i| !(pt::is_lowered(&old_list, i) || pt::is_lowered(list, i)));
    manifest.items.extend(lowered.items.iter().cloned());
    let mut changed = manifest != loaded.package.manifest || old_text != text;
    for rel in lowered.files.keys() {
        if !safe_path(rel) {
            return Err(Refused(format!("{rel:?} is not a path inside the package")));
        }
    }
    let fail = |p: &Path, e: std::io::Error| Failed(format!("{}: {e}", p.display()));
    let folder = dir.join(pt::DIR);
    if let Ok(read) = std::fs::read_dir(&folder) {
        for e in read.flatten() {
            let rel = format!("{}/{}", pt::DIR, e.file_name().to_string_lossy());
            if e.path().is_file() && !lowered.files.contains_key(&rel) {
                std::fs::remove_file(e.path()).map_err(|x| fail(&e.path(), x))?;
                changed = true;
            }
        }
    }
    for (rel, bytes) in &lowered.files {
        let path = dir.join(rel);
        if std::fs::read(&path).is_ok_and(|b| &b == bytes) {
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|x| fail(parent, x))?;
        }
        content::store::write_atomic(&path, bytes).map_err(|x| fail(&path, x))?;
        changed = true;
    }
    if !changed {
        return Ok(false);
    }
    if text.is_empty() {
        match std::fs::remove_file(&file) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(fail(&file, e)),
        }
    } else {
        content::store::write_atomic(&file, text.as_bytes()).map_err(|x| fail(&file, x))?;
    }
    if let Err(why) = commit(data, &dir, &manifest) {
        let _ = if old_text.is_empty() {
            std::fs::remove_file(&file)
        } else {
            std::fs::write(&file, &old_text)
        };
        return Err(why);
    }
    Ok(true)
}

/// The files of a ground map in its package: its `map.toml` (the `map`
/// item's source) and the ground file it names.
pub fn ground_files(name: &str) -> (String, String) {
    (format!("maps/{name}/map.toml"), format!("maps/{name}/ground.yaml"))
}

/// What [`put_map_ground`] did.
pub struct GroundPut {
    /// The `map` item's place in the manifest.
    pub item: usize,
    /// The ground file's path in the package.
    pub ground: String,
    /// Whether anything changed on disc.
    pub changed: bool,
}

/// Put the AI ground of a map in the local package `id`: a `map` item
/// (`onto`, over the disc map `base`, served as `name`) with the ground file
/// `yaml`, and lock the package. The `edits` items of the map `takes` also
/// name the new map, so it is the open map as edited, with its ground built
/// over it. The item and its files are replaced when `name` is in the
/// package already.
pub fn put_map_ground(
    data: &Path,
    id: &str,
    base: &str,
    name: &str,
    takes: &str,
    yaml: &str,
) -> Res<GroundPut> {
    let (toml_file, ground) = ground_files(name);
    let toml = format!(
        "mode = \"onto\"\nbase = \"{}\"\nname = \"{name}\"\nground = \"{ground}\"\n",
        base.to_ascii_lowercase()
    );
    ::workspace::MapSpec::parse(toml.as_bytes()).map_err(Params)?;
    ::workspace::GroundFile::parse(yaml.as_bytes()).map_err(Params)?;
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let mut manifest = loaded.package.manifest.clone();
    let existing = manifest
        .items
        .iter()
        .position(|i| i.kind == Kind::Map && i.source.as_deref() == Some(toml_file.as_str()));
    let item = existing.unwrap_or(manifest.items.len());
    if existing.is_none() {
        manifest.items.push(Item {
            kind: Kind::Map,
            source: Some(toml_file.clone()),
            inputs: vec![ground.clone()],
            tag: None,
            maps: content::package::Maps::Scope(MapScope::All),
            replaces: None,
            was: None,
            like: None,
            preset: None,
        });
    }
    // The loader reads only the files items name: the ground file is the map item's input.
    let mut inputs_changed = false;
    if let Some(i) = existing
        && !manifest.items[i].inputs.contains(&ground)
    {
        manifest.items[i].inputs.push(ground.clone());
        inputs_changed = true;
    }
    // The new map takes what the open map's edits change.
    let mut renamed = false;
    for i in &mut manifest.items {
        if i.kind != Kind::Edits {
            continue;
        }
        if let content::package::Maps::Names(names) = &mut i.maps
            && names.iter().any(|n| n.eq_ignore_ascii_case(takes))
            && !names.iter().any(|n| n.eq_ignore_ascii_case(name))
        {
            names.push(name.to_owned());
            renamed = true;
        }
    }
    let mut changed = existing.is_none() || renamed || inputs_changed;
    let mut written = Vec::new();
    let mut files = Vec::new();
    for (rel, text) in [(&toml_file, toml.as_str()), (&ground, yaml)] {
        let path = dir.join(rel);
        let old = std::fs::read(&path).ok();
        if old.as_deref() == Some(text.as_bytes()) {
            continue;
        }
        files.push((rel.as_str(), old, text.as_bytes()));
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| Failed(format!("{}: {e}", parent.display())))?;
        }
        std::fs::write(&path, text).map_err(|e| Failed(format!("{}: {e}", path.display())))?;
        written.push(path);
        changed = true;
    }
    if let Err(e) = commit(data, &dir, &manifest) {
        if existing.is_none() {
            for path in written {
                let _ = std::fs::remove_file(path);
            }
        }
        return Err(e);
    }
    Wrote {
        files: files.iter().map(|(rel, old, new)| (*rel, old.as_deref(), Some(*new))).collect(),
        ..Wrote::manifest(&loaded.package.manifest, &manifest)
    }
    .named(format!("{name} \u{b7} AI ground"))
    .record(id, &dir, Vec::new())?;
    Ok(GroundPut {
        item,
        ground,
        changed,
    })
}

/// The files of a map's geometry edits in its package: the patch (the
/// `map-patch` item's source) and the base file it names.
pub fn mesh_patch_files(map: &str) -> (String, String) {
    (format!("maps/{map}/geometry.bps"), format!("maps/{map}/geometry.base.toml"))
}

/// What [`put_map_patch`] did.
pub struct PatchPut {
    /// The `map-patch` item's place in the manifest.
    pub item: usize,
    /// The patch and its base file, as paths in the package.
    pub patch: String,
    pub base: String,
    /// Whether anything changed on disc.
    pub changed: bool,
}

/// Put a map's geometry edits in the local package `id` as a `map-patch`
/// item (docs/apps/studio/model-editor.md, "Save"): `patch` turns the disc
/// map `map` (SHA-256 `base`) into the map as edited, and the base file
/// names both, as `workspace`'s `map-patch` builder reads them. A second
/// save for the map replaces its files and keeps the item; the lock
/// follows.
pub fn put_map_patch(data: &Path, id: &str, map: &str, base: content_hash::Sha256, patch: &[u8]) -> Res<PatchPut> {
    let map = map.to_ascii_lowercase();
    let (patch_file, base_file) = mesh_patch_files(&map);
    let toml = format!("map = \"{map}\"\nsha256 = \"{base}\"\ntitle = \"{map} geometry edits\"\n");
    ::workspace::PatchBase::parse(toml.as_bytes()).map_err(Params)?;
    if !content::patch::Patch::recognises(patch) {
        return Err(Params("the patch is not a PPF, IPS or BPS file".into()));
    }
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let mut manifest = loaded.package.manifest.clone();
    let existing = manifest
        .items
        .iter()
        .position(|i| i.kind == Kind::MapPatch && i.source.as_deref() == Some(patch_file.as_str()));
    let item = existing.unwrap_or(manifest.items.len());
    if existing.is_none() {
        manifest.items.push(Item {
            kind: Kind::MapPatch,
            source: Some(patch_file.clone()),
            inputs: vec![base_file.clone()],
            tag: None,
            maps: content::package::Maps::Scope(MapScope::All),
            replaces: None,
            was: None,
            like: None,
            preset: None,
        });
    } else if let Some(i) = existing {
        manifest.items[i].inputs = vec![base_file.clone()];
    }
    let mut changed = existing.is_none();
    let mut written = Vec::new();
    let mut files = Vec::new();
    for (rel, bytes) in [(&patch_file, patch), (&base_file, toml.as_bytes())] {
        let path = dir.join(rel);
        let old = std::fs::read(&path).ok();
        if old.as_deref() == Some(bytes) {
            continue;
        }
        files.push((rel.as_str(), old, bytes));
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| Failed(format!("{}: {e}", parent.display())))?;
        }
        std::fs::write(&path, bytes).map_err(|e| Failed(format!("{}: {e}", path.display())))?;
        written.push(path);
        changed = true;
    }
    if let Err(e) = commit(data, &dir, &manifest) {
        if existing.is_none() {
            for path in written {
                let _ = std::fs::remove_file(path);
            }
        }
        return Err(e);
    }
    Wrote {
        files: files.iter().map(|(rel, old, new)| (*rel, old.as_deref(), Some(*new))).collect(),
        ..Wrote::manifest(&loaded.package.manifest, &manifest)
    }
    .named(format!("{map} \u{b7} geometry edits"))
    .record(id, &dir, Vec::new())?;
    Ok(PatchPut {
        item,
        patch: patch_file,
        base: base_file,
        changed,
    })
}

// ---- the set file ----

/// `package.enable`: switch a package on or off in `set.toml`. An always-on
/// package is refused by name. The result lists the packages the change
/// leaves out because they `require` this one.
pub fn enable(data: &Path, id: &str, on: bool) -> Res {
    if !on && ALWAYS_ON.contains(&id) {
        return Err(Refused(
            content::package::SetError::AlwaysOn(id.to_owned()).to_string(),
        ));
    }
    let k = known(data);
    k.need(id)?;
    let mut file = set_file(data)?;
    file.off.retain(|n| n != id);
    if !on {
        file.off.push(id.to_owned());
    }
    let set = ordered(&k, &file)?;
    write_set_file(data, &file)?;
    let left_out: Vec<Value> = set
        .problems
        .iter()
        .map(|p| json!({ "package": p.package(), "why": p.to_string() }))
        .collect();
    Ok(json!({
        "id": id,
        "on": on,
        "off": file.off,
        "left_out": left_out,
        "order": set.loaded.iter().map(|p| p.name()).collect::<Vec<_>>(),
    }))
}

/// `package.order`: the user's load order, first to load first. It breaks
/// ties the dependencies leave. An order that puts a package before one it
/// `requires` (or follows with `after`) is refused naming both.
pub fn order(data: &Path, ids: &[String]) -> Res {
    let k = known(data);
    for (i, id) in ids.iter().enumerate() {
        k.need(id)?;
        if ids[..i].contains(id) {
            return Err(Params(format!("ids: {id:?} is listed twice")));
        }
    }
    let at = |n: &str| ids.iter().position(|i| i == n);
    for id in ids {
        let h = &k.need(id)?.0.package.manifest.package;
        for (list, word) in [(&h.requires, "requires"), (&h.after, "follows")] {
            for dep in list {
                if let (Some(me), Some(them)) = (at(id), at(dep))
                    && them > me
                {
                    return Err(Refused(format!(
                        "package {id:?} {word} {dep:?}, so {dep:?} must come before it in the order"
                    )));
                }
            }
        }
    }
    let mut file = set_file(data)?;
    file.order = ids.to_vec();
    let set = ordered(&k, &file)?;
    write_set_file(data, &file)?;
    Ok(json!({
        "order": ids,
        "loaded": set.loaded.iter().map(|p| p.name()).collect::<Vec<_>>(),
        "left_out": set.problems.iter().map(|p| json!({
            "package": p.package(), "why": p.to_string(),
        })).collect::<Vec<_>>(),
    }))
}

// ---- building ----

/// A map the build can start from: where its file is.
#[derive(Debug, Clone)]
pub struct BaseMap {
    pub name: String,
    pub path: PathBuf,
    /// `(offset, length)` inside `path` for a map in a disc image.
    pub region: Option<(u64, u64)>,
}

fn scope_at(base: &BaseMap) -> Result<MapScope, String> {
    let mut f = File::open(&base.path).map_err(|e| format!("{}: {e}", base.path.display()))?;
    let (at, len) = match base.region {
        Some(r) => r,
        None => (
            0,
            f.metadata()
                .map_err(|e| format!("{}: {e}", base.path.display()))?
                .len(),
        ),
    };
    let h = map::Header::read_region(&mut f, at, len).map_err(|e| format!("not a map: {e}"))?;
    Ok(scope_of(h.cache_type))
}

/// The class of `base`'s map, read from its header.
pub fn scope_of_base(base: &BaseMap) -> Result<MapScope, String> {
    scope_at(base)
}

/// The package `id` as loaded, built in or local: its manifest and files.
pub fn loaded(data: &Path, id: &str) -> Res<Loaded> {
    Ok(known(data).need(id)?.0.clone())
}

/// The local package `id` as loaded, with its folder; a built-in one is
/// refused.
pub fn loaded_local(data: &Path, id: &str) -> Res<(Loaded, PathBuf)> {
    let k = known(data);
    let (l, dir) = k.local(id)?;
    Ok((l.clone(), dir))
}

/// Every package the set has on, in load order: what a level is built over.
pub fn in_order(data: &Path) -> Res<Vec<Loaded>> {
    let k = known(data);
    let file = set_file(data)?;
    let set = ordered(&k, &file)?;
    Ok(set
        .loaded
        .iter()
        .filter_map(|p| k.get(p.name()).map(|(l, _)| l.clone()))
        .collect())
}

pub(super) fn build_packages(data: &Path, id: &str) -> Res<Vec<Loaded>> {
    closure(data, &known(data), id)
}

/// The packages a build of `id` applies, in load order: `id` and what it
/// `requires`, transitively. A package that is off is refused with why.
fn closure(data: &Path, k: &Known, id: &str) -> Res<Vec<Loaded>> {
    k.need(id)?;
    let file = set_file(data)?;
    let set = ordered(k, &file)?;
    if !set.loaded.iter().any(|p| p.name() == id) {
        let why = read_set(data)
            .listed
            .into_iter()
            .find(|l| l.id == id)
            .and_then(|l| l.why)
            .unwrap_or_else(|| "it is not in the set".into());
        return Err(Refused(format!(
            "package {id:?} is off ({why}): package.enable turns it on"
        )));
    }
    let mut want = BTreeSet::new();
    let mut todo = vec![id.to_owned()];
    while let Some(n) = todo.pop() {
        if want.insert(n.clone())
            && let Some((l, _)) = k.get(&n)
        {
            todo.extend(l.package.manifest.package.requires.iter().cloned());
        }
    }
    Ok(set
        .loaded
        .iter()
        .filter(|p| want.contains(p.name()))
        .filter_map(|p| k.get(p.name()).map(|(l, _)| l.clone()))
        .collect())
}

/// `package.build`: what the package (and what it requires) gives each of
/// `bases`. With `only_touched`, a map the package has no item for is left
/// out; otherwise it is answered with `touched: false` and not built. Each
/// row is `{map, scope, touched, took_ms, tags, added, changed, overrides,
/// bytes, problems}`; a build that fails has `problems`. With `out`, each
/// built map is written to `<out>/<map>.map`.
pub fn build(
    data: &Path,
    id: &str,
    bases: &[BaseMap],
    only_touched: bool,
    out: Option<&Path>,
) -> Res<Vec<Value>> {
    let k = known(data);
    let packages = closure(data, &k, id)?;
    let me = k.need(id)?.0.package.manifest.clone();
    let mut rows = Vec::new();
    for base in bases {
        let row = |touched: bool, problems: Vec<String>| {
            json!({
                "map": base.name,
                "touched": touched,
                "took_ms": 0,
                "tags": 0,
                "added": 0,
                "changed": 0,
                "overrides": [],
                "bytes": 0,
                "problems": problems,
            })
        };
        let scope = match scope_at(base) {
            Ok(s) => s,
            Err(e) => {
                if !only_touched {
                    rows.push(row(false, vec![e]));
                }
                continue;
            }
        };
        let target = Target {
            name: &base.name,
            scope,
        };
        let touched = me
            .items
            .iter()
            .any(|i| changes_map(i) && target.takes(&i.maps));
        if !touched {
            if !only_touched {
                let mut r = row(false, Vec::new());
                r["scope"] = json!(scope.word());
                rows.push(r);
            }
            continue;
        }
        let began = Instant::now();
        let built = scenario_edit::MapSource::region(&base.path, base.region)
            .read_base()
            .map_err(|e| format!("{}: {e}", base.path.display()))
            .and_then(|bytes| build_map(&bytes, &packages, &target));
        let mut r = match built {
            Ok((_, report)) if !report.packages.iter().any(|(p, count)| p == id && *count > 0) => {
                if only_touched { continue; }
                row(false, Vec::new())
            }
            Ok((bytes, report)) => {
                let mut problems = Vec::new();
                if let Some(dir) = out {
                    let file = dir.join(format!("{}.map", base.name));
                    if let Err(e) =
                        std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&file, &bytes))
                    {
                        problems.push(format!("{}: {e}", file.display()));
                    }
                }
                let mut r = row(true, problems);
                r["tags"] = json!(report.added.len() + report.changed.len());
                r["added"] = json!(report.added.len());
                r["changed"] = json!(report.changed.len());
                r["overrides"] = json!(
                    report
                        .overrides
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                );
                r["bytes"] = json!(bytes.len());
                r
            }
            Err(e) => row(true, vec![e]),
        };
        r["scope"] = json!(scope.word());
        r["took_ms"] = json!(began.elapsed().as_millis() as u64);
        rows.push(r);
    }
    Ok(rows)
}

/// The local package `id` and its folder, when it may be sent: no file a
/// package may not hold, nothing the store holds, every named file inside
/// the folder.
pub(crate) fn exportable(data: &Path, store: &Path, id: &str) -> Res<(Loaded, PathBuf)> {
    if !valid_slug(id) {
        return Err(Params(format!("invalid package id {id:?}")));
    }
    let (loaded, dir) = loaded_local(data, id)?;
    let files = loaded.files.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice()));
    disc_mark::check_package(&loaded.package.manifest, files, Way::Export)
        .map_err(|e| Refused(e.to_string()))?;
    let mut refused = forbidden_files(&dir);
    refused.extend(store_findings(store, &loaded).into_iter().map(|f| f.what));
    if !refused.is_empty() {
        return Err(Refused(refused.join("\n")));
    }
    let package_dir = dir.canonicalize().map_err(|e| Failed(e.to_string()))?;
    for name in loaded.files.keys() {
        let source = dir.join(name).canonicalize().map_err(|e| Failed(format!("{name}: {e}")))?;
        if !source.starts_with(&package_dir)
            || source == package_dir.join(MANIFEST_FILE)
            || source == package_dir.join(LOCK_FILE)
        {
            return Err(Refused(format!("{name:?} is not an exportable package source")));
        }
    }
    Ok((loaded, dir))
}

/// Export the manifest and only its named files, with a lock for these bytes.
pub(crate) fn export(data: &Path, store: &Path, id: &str, out: &Path) -> Res {
    let (loaded, _dir) = exportable(data, store, id)?;
    let failed = |e: std::io::Error| Failed(format!("{}: {e}", out.display()));
    std::fs::create_dir(out).map_err(failed)?;
    let write = || -> std::io::Result<()> {
        std::fs::write(out.join(MANIFEST_FILE), loaded.package.manifest.to_toml())?;
        std::fs::write(out.join(LOCK_FILE), loaded.package.lock.to_toml())?;
        for (name, bytes) in &loaded.files {
            let file = out.join(name);
            if let Some(parent) = file.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(file, bytes)?;
        }
        Ok(())
    };
    if let Err(e) = write() {
        let _ = std::fs::remove_dir_all(out);
        return Err(failed(e));
    }
    Ok(json!({"id": id, "out": out, "files": loaded.files.len() + 2}))
}

/// The package tab and its most recent command's result.
#[derive(Default)]
pub(crate) struct Document {
    pub read: Option<Value>,
    /// An item selected by a failed package check on Home.
    pub picked_item: Option<String>,
    pub reveal_item: bool,
    pub result: Option<(&'static str, Result<Value, String>)>,
    /// What the last command did, in words ([`receipt`]); the page shows it
    /// in place of the reply.
    pub receipt: Option<String>,
    pub revision: u64,
}

impl Document {
    pub fn id(&self) -> Option<&str> {
        self.read.as_ref()?["id"].as_str()
    }

    pub fn name(&self) -> Option<&str> {
        self.read.as_ref()?["package"]["name"].as_str()
    }
}

impl super::App {
    pub(super) fn open_package_document(&mut self, id: &str) {
        if !valid_slug(id) {
            return self.error(format!("invalid package id {id:?}"));
        }
        match read_with(&self.data_root(), id, Some(&self.tags_root())) {
            Ok(read) => {
                self.package_document.read = Some(read);
                self.package_document.picked_item = None;
                self.package_document.reveal_item = false;
                self.package_document.result = None;
                self.open_doc(super::Doc::Package);
            }
            Err(e) => self.error(e.to_string()),
        }
    }

    pub(crate) fn refresh_package_document(&mut self) {
        self.package_document.revision += 1;
        if let Some(id) = self.package_document.id()
            && let Ok(read) = read_with(&self.data_root(), id, Some(&self.tags_root()))
        {
            self.package_document.read = Some(read);
            self.package_document.picked_item = None;
            self.package_document.reveal_item = false;
        }
    }

    pub(super) fn package_command(&mut self, method: &'static str, params: Value) {
        use crate::api::{P, packages};
        use studio_proto::method as m;

        // The name before a rename, for the receipt.
        let before = self.package_document.name().map(str::to_owned);
        let answer = packages::call(self, method, &P(&params)).and_then(|reply| {
            if let Some(id) = reply["id"].as_str() {
                if method == m::PACKAGE_NEW {
                    packages::call(self, m::PACKAGE_TARGET, &P(&json!({"id": id})))?;
                }
                if matches!(method, m::PACKAGE_NEW | m::PACKAGE_PATCH_ADD) {
                    self.open_package_document(id);
                }
            }
            Ok(reply)
        });
        // The page and the status bar say what was done in words; the Log
        // keeps the reply.
        self.package_document.receipt = None;
        match &answer {
            Ok(reply) => {
                self.log_only(format!("{method} {reply}"));
                let said = receipt(method, &params, before.as_deref(), reply);
                self.info(said.clone());
                self.package_document.receipt = Some(said);
            }
            Err(e) => self.error(e.message.clone()),
        }
        self.package_document.result = Some((method, answer.map_err(|e| e.message)));
    }
}

/// What a package command did, in words: the package page and the status
/// bar say it, and the Log keeps the reply. `before` is the package's name
/// before the command.
pub(crate) fn receipt(method: &str, params: &Value, before: Option<&str>, reply: &Value) -> String {
    use studio_proto::method as m;
    let id = reply["id"].as_str().or(params["id"].as_str()).unwrap_or("the package");
    match method {
        m::PACKAGE_SET if params["path"] == "name" => {
            let new = params["value"].as_str().unwrap_or_default();
            match before {
                Some(old) if old != new => format!("Renamed {old} to {new}. Package ID stays {id}."),
                _ => format!("Named {new}. Package ID stays {id}."),
            }
        }
        m::PACKAGE_SET => format!("Set {} of {id}.", params["path"].as_str().unwrap_or("a field")),
        m::PACKAGE_NEW => format!("Made {} ({id}). Edits go to it.", params["name"].as_str().unwrap_or(id)),
        m::PACKAGE_TARGET => format!("Edits go to {id}."),
        m::PACKAGE_ENABLE if params["on"] == true => format!("{id} is on."),
        m::PACKAGE_ENABLE => format!("{id} is off."),
        m::PACKAGE_EXPORT => match reply["out"].as_str() {
            Some(out) => format!("Exported {id} to {out}."),
            None => format!("Exported {id}."),
        },
        m::PACKAGE_PICTURE if reply["image"].is_string() => format!("{id} has a new picture."),
        m::PACKAGE_PICTURE => format!("{id} has no picture."),
        m::PACKAGE_ITEM_REMOVE => format!("Took an item out of {id}. Its file stays in the folder."),
        m::PACKAGE_PLAY => format!("Playing {id} on {}.", params["map"].as_str().unwrap_or("its map")),
        m::PACKAGE_CHECK => format!("Checked {id}."),
        m::PACKAGE_BUILD => format!("Built {id}."),
        _ => format!("{method} done for {id}. The Log has its reply."),
    }
}

#[cfg(test)]
mod receipt_tests {
    use super::receipt;
    use serde_json::json;
    use studio_proto::method as m;

    #[test]
    fn a_rename_says_the_old_and_new_names_and_that_the_id_stays() {
        let params = json!({"id": "ux-5", "path": "name", "value": "ReviewUX"});
        let reply = json!({"id": "ux-5", "items": 0, "hash": "0123456789abcdef", "path": "name", "value": "ReviewUX"});
        assert_eq!(
            receipt(m::PACKAGE_SET, &params, Some("Review"), &reply),
            "Renamed Review to ReviewUX. Package ID stays ux-5."
        );
        assert_eq!(
            receipt(m::PACKAGE_ENABLE, &json!({"id": "ux-5", "on": false}), None, &json!({})),
            "ux-5 is off."
        );
        // No command's receipt is its reply.
        let other = receipt(m::PACKAGE_CHECK, &json!({"id": "ux-5"}), None, &reply);
        assert!(!other.contains("0123456789abcdef"), "{other}");
    }
}
