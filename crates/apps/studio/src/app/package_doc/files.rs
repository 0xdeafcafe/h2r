//! A package's folder as every editor writes it: the packages there are, a
//! new one, a file with the item that names it, and the lock and the journal
//! after each. It goes through `hostfs`, so the browser's Studio keeps its
//! packages by the same code (docs/apps/studio-web/web-editor.md, "What is
//! kept").

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ::workspace::journal::{self, Note, Row};
use ::workspace::{Loaded, PACKAGES_DIR};
use content::package::{
    ALWAYS_ON, Credit, Header, Item, Kind, LOCK_FILE, MANIFEST_FILE, Manifest, Maps, PACKAGE_FORMAT, SET_FILE, Set, SetFile, valid_slug,
};
use hostfs::{self as fs, PathExt};
use serde_json::{Value, json};

use super::kept;
use crate::app::{package_journal, patch_store};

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

pub(super) type Res<T = Value> = Result<T, Refusal>;

use Refusal::{Failed, Params, Refused};

pub(super) fn root(data: &Path) -> PathBuf {
    data.join(PACKAGES_DIR)
}

/// Reads every package under `data`, so that the window finds them read.
#[cfg(feature = "native")]
pub(in crate::app) fn warm(data: &Path) {
    known(data);
}

/// Every package that reads: the built-in ones, then the folders under
/// `<data>/packages/`, with the folder of a local one.
pub(super) struct Known {
    pub(super) data: PathBuf,
    all: Vec<(Arc<Loaded>, Option<PathBuf>)>,
}

#[track_caller]
pub(super) fn known(data: &Path) -> Known {
    crate::perf::reads_files("every package, one by one");
    let mut all: Vec<(Arc<Loaded>, Option<PathBuf>)> = kept::baked().iter().map(|l| (Arc::clone(l), None)).collect();
    let mut dirs: Vec<PathBuf> = fs::read_dir(root(data))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join(MANIFEST_FILE).fs_is_file())
        .collect();
    dirs.sort();
    for dir in dirs {
        if let Ok(l) = kept::folder(&dir)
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

/// Package `id` with nothing beside it: a built-in one, or the one in the
/// folder of its name. `None` where another folder may have it.
pub(super) fn alone(data: &Path, id: &str) -> Option<Known> {
    let built_in = kept::baked().iter().find(|l| l.package.name() == id).map(|l| (Arc::clone(l), None));
    let one = built_in.or_else(|| {
        let dir = root(data).join(id);
        dir.join(MANIFEST_FILE).fs_is_file().then(|| kept::folder(&dir).ok()).flatten().map(|l| (l, Some(dir)))
    });
    one.filter(|(l, _)| l.package.name() == id).map(|one| Known { data: data.to_owned(), all: vec![one] })
}

/// What there is to know of package `id`: it [`alone`], or every package
/// where another folder may have it. For what asks after one package, so that
/// asking after each of them does not go through all of them each time.
#[track_caller]
pub(super) fn one(data: &Path, id: &str) -> Known {
    match alone(data, id) {
        Some(k) => k,
        None => known(data),
    }
}

impl Known {
    pub(super) fn packages(&self) -> Vec<content::package::Package> {
        self.all.iter().map(|(l, _)| l.package.clone()).collect()
    }

    pub(super) fn get(&self, id: &str) -> Option<(&Loaded, &Option<PathBuf>)> {
        self.all.iter().find(|(l, _)| l.package.name() == id).map(|(l, dir)| (&**l, dir))
    }

    /// The package, or why it is not here (a folder that does not read says
    /// what is wrong with it).
    pub(super) fn need(&self, id: &str) -> Res<(&Loaded, &Option<PathBuf>)> {
        if let Some(found) = self.get(id) {
            return Ok(found);
        }
        let dir = root(&self.data).join(id);
        if dir.join(MANIFEST_FILE).fs_is_file()
            && let Err(e) = Loaded::from_dir(&dir)
        {
            return Err(Failed(e.to_string()));
        }
        Err(Params(format!(
            "no package {id:?} (package.list names them)"
        )))
    }

    /// A package under `<data>/packages/`, with its folder.
    pub(super) fn local(&self, id: &str) -> Res<(&Loaded, PathBuf)> {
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
pub(super) fn set_file(data: &Path) -> Res<SetFile> {
    match fs::read_to_string(root(data).join(SET_FILE)) {
        Ok(text) => SetFile::from_toml(&text).map_err(|e| Refused(e.to_string())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(SetFile::default()),
        Err(e) => Err(Failed(format!("{SET_FILE}: {e}"))),
    }
}

pub(super) fn write_set_file(data: &Path, file: &SetFile) -> Res<()> {
    file.check().map_err(|e| Refused(e.to_string()))?;
    let dir = root(data);
    fs::create_dir_all(&dir).map_err(|e| Failed(format!("{}: {e}", dir.display())))?;
    let path = dir.join(SET_FILE);
    fs::write(&path, file.to_toml()).map_err(|e| Failed(format!("{}: {e}", path.display())))
}

/// The set the packages and `file` make, or why they cannot be ordered.
pub(super) fn ordered(known: &Known, file: &SetFile) -> Res<Set> {
    Set::new(known.packages(), file).map_err(|e| Refused(e.to_string()))
}

pub(super) fn safe_path(path: &str) -> bool {
    ::workspace::h2pkg::safe_path(path) && !path.contains("..")
}

pub(super) fn check_item_paths(item: &Item) -> Res<()> {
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
pub(super) fn commit(data: &Path, dir: &Path, manifest: &Manifest) -> Res<Loaded> {
    manifest.validate().map_err(|e| Refused(e.to_string()))?;
    for item in &manifest.items {
        check_item_paths(item)?;
    }
    let path = dir.join(MANIFEST_FILE);
    let old =
        fs::read_to_string(&path).map_err(|e| Failed(format!("{}: {e}", path.display())))?;
    // A person's own lines and comments in it stay.
    let now = manifest.to_toml_over(&old).map_err(|e| Failed(e.to_string()))?;
    content::store::write_atomic(&path, now.as_bytes())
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
pub(in crate::app) fn relock(dir: &Path) -> Res<()> {
    let loaded = Loaded::from_dir(dir).map_err(|e| Refused(e.to_string()))?;
    let lock = dir.join(LOCK_FILE);
    content::store::write_atomic(&lock, loaded.package.lock.to_toml().as_bytes())
        .map_err(|e| Failed(format!("{}: {e}", lock.display())))
}

/// A file of a package that goes elsewhere in it or out of it, or says
/// something else.
pub(in crate::app) struct Moved {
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

/// Files of a package by their paths, each before and after; `None` is no
/// file.
pub(super) type Sides<'a> = BTreeMap<&'a str, [Option<Vec<u8>>; 2]>;

/// Puts `files` of the package in `dir` as they are after, and `manifest`, as
/// one change. All are as they were when it is refused.
pub(super) fn put_files(data: &Path, dir: &Path, files: &Sides<'_>, manifest: &Manifest) -> Res<()> {
    let put = |after: bool| -> std::io::Result<()> {
        for (rel, states) in files {
            let path = dir.join(rel);
            match &states[usize::from(after)] {
                Some(bytes) => {
                    if let Some(folder) = path.parent() {
                        fs::create_dir_all(folder)?;
                    }
                    content::store::write_atomic(&path, bytes)?;
                }
                None => match fs::remove_file(&path) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                    _ => {}
                },
            }
        }
        Ok(())
    };
    let done = put(true).map_err(|e| Failed(format!("{}: {e}", dir.display()))).and_then(|()| commit(data, dir, manifest));
    if let Err(why) = done {
        return Err(match put(false) {
            Ok(()) => why,
            Err(e) => Failed(format!("{why}. Could not put the files back: {e}")),
        });
    }
    for rel in files.iter().filter(|(_, states)| states[1].is_none()).map(|(rel, _)| rel) {
        // A folder goes with the last file in it.
        if let Some(folder) = dir.join(rel).parent() {
            let _ = fs::remove_dir(folder);
        }
    }
    Ok(())
}

/// Keep generated files and the items that read them as one journal change.
pub(in crate::app) fn put_asset_set(
    data: &Path,
    id: &str,
    before: &Manifest,
    after: &Manifest,
    writes: &BTreeMap<String, Option<Vec<u8>>>,
    name: String,
) -> Res<Option<String>> {
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    if loaded.package.manifest != *before {
        return Err(Refused(format!("{id} changed while the pictures were prepared")));
    }
    let mut files = Sides::new();
    for (rel, bytes) in writes {
        if !safe_path(rel) {
            return Err(Refused(format!("{rel:?} is not a path inside the package")));
        }
        let path = dir.join(rel);
        let had = match fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(Failed(format!("{}: {e}", path.display()))),
        };
        files.insert(rel, [had, bytes.clone()]);
    }
    let mut rows = journal::diff_manifest(before, after).map_err(Failed)?;
    for (rel, [had, bytes]) in &files {
        rows.extend(journal::file_row(&dir, rel, None, had.as_deref(), bytes.as_deref()).map_err(Failed)?);
    }
    if rows.is_empty() {
        return Ok(None);
    }
    put_files(data, &dir, &files, after)?;
    let note = Note { name: Some(name), ..Note::default() };
    match package_journal::record(id, &dir, note, rows) {
        Ok(change) => Ok(change.map(|c| c.id)),
        Err(why) => {
            for states in files.values_mut() {
                states.swap(0, 1);
            }
            put_files(data, &dir, &files, before)
                .map_err(|e| Failed(format!("{why}. Could not put the files back: {e}")))?;
            Err(Failed(why))
        }
    }
}

/// Moves files of local package `id`, and the items they are of, as one
/// change. All are as they were when it is refused.
pub(in crate::app) fn move_files(data: &Path, id: &str, moves: &[Moved]) -> Res<()> {
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let was = &loaded.package.manifest;
    let mut files = Sides::new();
    for m in moves {
        if let Some(bad) = [Some(&m.from), m.to.as_ref()].into_iter().flatten().find(|p| !safe_path(p)) {
            return Err(Refused(format!("{bad:?} is not a path inside the package")));
        }
        let path = dir.join(&m.from);
        let before = fs::read(&path).map_err(|e| Failed(format!("{}: {e}", path.display())))?;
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
            *before = fs::read(dir.join(rel)).ok();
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
    put_files(data, &dir, &files, &manifest)?;
    let changed = files.iter().filter(|(_, [before, after])| before != after);
    let files = changed.map(|(rel, [before, after])| (*rel, before.as_deref(), after.as_deref())).collect();
    Wrote { files, ..Wrote::manifest(was, &manifest) }.record(id, &dir, Vec::new())
}

/// One change in package `id`'s journal (`app::package_journal`): file
/// `rel` from `before` to `after`, with the manifest entry `item` the
/// write added or took out.
pub(super) fn journal_file(id: &str, dir: &Path, rel: &str, item: Option<Item>, before: Option<&[u8]>, after: Option<&[u8]>) -> Res<()> {
    let row = journal::file_row(dir, rel, item, before, after).map_err(Failed)?;
    package_journal::record(id, dir, Note::default(), row.into_iter().collect())
        .map(drop)
        .map_err(Failed)
}

/// What a package write leaves in its journal: the manifest before and
/// after, the files it wrote with their bytes before and after, and the
/// change's name when Studio's own does not say it.
#[derive(Default)]
pub(super) struct Wrote<'a> {
    pub(super) manifest: Option<(&'a Manifest, &'a Manifest)>,
    pub(super) files: Vec<(&'a str, Option<&'a [u8]>, Option<&'a [u8]>)>,
    pub(super) note: Note,
}

impl<'a> Wrote<'a> {
    pub(super) fn manifest(before: &'a Manifest, after: &'a Manifest) -> Self {
        Self { manifest: Some((before, after)), ..Self::default() }
    }

    pub(super) fn named(mut self, name: String) -> Self {
        self.note.name = Some(name);
        self
    }

    /// One change in package `id`'s journal; none when nothing changed.
    pub(super) fn record(self, id: &str, dir: &Path, mut rows: Vec<Row>) -> Res<()> {
        for (rel, before, after) in self.files {
            rows.extend(journal::file_row(dir, rel, None, before, after).map_err(Failed)?);
        }
        if let Some((before, after)) = self.manifest {
            rows.extend(journal::diff_manifest(before, after).map_err(Failed)?);
        }
        package_journal::record(id, dir, self.note, rows).map(drop).map_err(Failed)
    }
}

/// Where package `id` is, asked after alone: `None` when it is not there, and
/// no folder for one that is built in.
#[track_caller]
pub(in crate::app) fn place(data: &Path, id: &str) -> Option<Option<PathBuf>> {
    one(data, id).get(id).map(|(_, dir)| dir.clone())
}

/// The folder of local package `id`.
#[track_caller]
pub fn local_dir(data: &Path, id: &str) -> Res<PathBuf> {
    one(data, id).local(id).map(|(_, d)| d)
}

/// The folder of local package `id`, for a write. Unsorted is made by its
/// first.
pub fn package_dir(data: &Path, id: &str) -> Result<PathBuf, String> {
    if id == patch_store::SCRATCH {
        ensure_unsorted(data).map_err(|e| e.to_string())?;
    }
    local_dir(data, id).map_err(|e| e.to_string())
}

pub(super) fn changed(id: &str, loaded: &Loaded) -> Value {
    json!({
        "id": id,
        "package_id": loaded.package.id.to_string(),
        "items": loaded.package.manifest.items.len(),
    })
}

/// `package.new`: an empty package folder with its manifest and lock. It
/// gets the folder its own new tags are in here (`content::package::space`).
pub fn new(data: &Path, id: &str, name: &str) -> Res {
    new_with_item(data, id, name, None)
}

/// Where a new tag called `path` goes in the local package `id`: under the
/// package's own folder (`content::package::space`). Every maker of a tag
/// asks here, so nobody types the folder.
#[track_caller]
pub fn own_path(data: &Path, id: &str, path: &str) -> Res<String> {
    let k = one(data, id);
    let (loaded, dir) = k.local(id)?;
    let mut manifest = loaded.package.manifest.clone();
    if give_space(&mut manifest)? {
        commit(data, &dir, &manifest)?;
    }
    own_path_of(&manifest, path)
}

/// Gives the package that `manifest` is of a folder for its new tags, when it
/// has none and has made no tag yet. Whether it was given one: the manifest is
/// then to be written.
pub(super) fn give_space(manifest: &mut Manifest) -> Res<bool> {
    if manifest.package.space.is_some() || manifest.items.iter().any(|i| i.adds_tag()) {
        return Ok(false);
    }
    manifest.package.space = Some(crate::app::slug::new_space(&manifest.package.name).map_err(Failed)?);
    Ok(true)
}

/// [`own_path`] of the package that `manifest` is of.
pub(super) fn own_path_of(manifest: &Manifest, path: &str) -> Res<String> {
    let own = manifest.own_path(path);
    own.ok_or_else(|| Refused(format!("{} has no folder for new tags: make a new mod for this one", manifest.package.name)))
}

/// Make Unsorted (the local package `scratch`, `patch_store::SCRATCH`)
/// when it is not there: every save with no package chosen goes to it
/// (docs/apps/studio/frame.md, "Saves to"). Answers whether it was made.
pub fn ensure_unsorted(data: &Path) -> Res<bool> {
    let id = patch_store::SCRATCH;
    if known(data).get(id).is_some() {
        return Ok(false);
    }
    new(data, id, patch_store::SCRATCH_LABEL)?;
    Ok(true)
}

pub(super) fn new_with_item(data: &Path, id: &str, name: &str, first: Option<(Item, &[u8])>) -> Res {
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
    if known(data).get(id).is_some() || dir.fs_exists() {
        return Err(Refused(format!("package {id:?} exists")));
    }
    let space = crate::app::slug::new_space(name).map_err(Failed)?;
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
            space: Some(space),
            holds: Vec::new(),
        },
        credit: Credit::default(),
        items: first.iter().map(|(item, _)| item.clone()).collect(),
    };
    manifest.validate().map_err(|e| Params(e.to_string()))?;
    fs::create_dir_all(root(data)).and_then(|()| fs::create_dir(&dir)).map_err(|e| Failed(format!("{}: {e}", dir.display())))?;
    let made = (|| -> Res<Loaded> {
        if let Some((item, bytes)) = first {
            let source = item.source.expect("the first patch has a source");
            content::store::write_atomic(&dir.join(&source), bytes)
                .map_err(|e| Failed(format!("{source}: {e}")))?;
        }
        let path = dir.join(MANIFEST_FILE);
        fs::write(&path, manifest.to_toml())
            .map_err(|e| Failed(format!("{}: {e}", path.display())))?;
        let loaded = Loaded::from_dir(&dir).map_err(|e| Failed(e.to_string()))?;
        fs::write(dir.join(LOCK_FILE), loaded.package.lock.to_toml())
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
            let _ = fs::remove_dir_all(&dir);
            Err(e)
        }
    }
}

/// The text of file `rel` of the local package `id`, when one of its items
/// of `kind` has it as its source; `None` when there is no such item or the
/// file is not there.
#[track_caller]
pub fn item_file(data: &Path, id: &str, kind: Kind, rel: &str) -> Res<Option<String>> {
    let k = one(data, id);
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
    match fs::read_to_string(dir.join(rel)) {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Failed(format!("{}: {e}", dir.join(rel).display()))),
    }
}

/// For an item of any `kind` whose source is one text file: put `text` in
/// `rel` with the item that names it, and lock the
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
    if text.is_empty() {
        let Some(at) = at else {
            return Ok(false);
        };
        let mut manifest = loaded.package.manifest.clone();
        let item = manifest.items.remove(at);
        let old = loaded.files.get(rel).cloned();
        commit(data, &dir, &manifest)?;
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(Failed(format!("{}: {e}", path.display()))),
        }
        relock(&dir)?;
        journal_file(id, &dir, rel, Some(item), old.as_deref(), None)?;
        return Ok(true);
    }
    if at.is_some() && fs::read_to_string(&path).is_ok_and(|t| t == text) {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| Failed(format!("{}: {e}", parent.display())))?;
    }
    let old = fs::read(&path).ok();
    fs::write(&path, text).map_err(|e| Failed(format!("{}: {e}", path.display())))?;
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
        let _ = fs::remove_file(&path);
        return Err(e);
    }
    journal_file(id, &dir, rel, Some(item), old.as_deref(), Some(text.as_bytes()))?;
    Ok(true)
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

/// Has the package say `item` for the file `source` of its kind, in place of
/// what it says of that file already, or say nothing of it; and locks it,
/// since the file itself may have changed. A tag its item names stays named.
/// Answers whether anything was written.
pub(in crate::app) fn keep_item(data: &Path, id: &str, kind: Kind, source: &str, item: Option<Item>) -> Res<bool> {
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let was = &loaded.package.manifest;
    let mut manifest = was.clone();
    let at = manifest.items.iter().position(|i| i.kind == kind && i.source.as_deref() == Some(source));
    match (at, item) {
        (Some(at), Some(item)) => {
            let tag = manifest.items[at].tag.take().or(item.tag);
            manifest.items[at] = Item { tag, ..item };
        }
        (None, Some(item)) => manifest.items.push(item),
        (Some(at), None) => {
            manifest.items.remove(at);
        }
        (None, None) => {}
    }
    let locked = fs::read_to_string(dir.join(LOCK_FILE)).ok();
    if manifest == *was && locked.as_deref() == Some(&*loaded.package.lock.to_toml()) {
        return Ok(false);
    }
    commit(data, &dir, &manifest)?;
    Wrote::manifest(was, &manifest).record(id, &dir, Vec::new())?;
    Ok(true)
}

/// The folder of package `id` and its `sound` items: the path of the tag
/// each is for, and its source. Unsorted has none before it is made.
pub(in crate::app) fn sound_sources(data: &Path, id: &str) -> Res<(PathBuf, Vec<(String, String)>)> {
    tag_sources(data, id, Kind::Sound)
}

/// The folder of package `id` and its items of `kind`: the path of the tag
/// each is for, and its source. Unsorted has none before it is made.
pub(in crate::app) fn tag_sources(data: &Path, id: &str, kind: Kind) -> Res<(PathBuf, Vec<(String, String)>)> {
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

/// Each `(kind, source, tag)` of `items` an item of local package `id`,
/// added last unless an item of that kind already has that source; their
/// files must be in the package already. The music editor's sidecars and
/// the sound editor's extra permutations (docs/apps/studio/rich-editors.md,
/// "Replace a permutation"). Whether the manifest changed.
pub fn ensure_items(data: &Path, id: &str, items: &[(Kind, String, Option<String>)]) -> Res<bool> {
    let rows = add_items(data, id, items)?;
    let added = !rows.is_empty();
    if added {
        package_journal::record(id, &local_dir(data, id)?, Note::default(), rows).map_err(Failed)?;
    }
    Ok(added)
}

/// [`ensure_items`] as a part of a larger change: the rows it is in the
/// package's journal, which the caller records.
pub(in crate::app) fn add_items(data: &Path, id: &str, items: &[(Kind, String, Option<String>)]) -> Res<Vec<Row>> {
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
    if !added {
        return Ok(Vec::new());
    }
    commit(data, &dir, &manifest)?;
    journal::diff_manifest(&loaded.package.manifest, &manifest).map_err(Failed)
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::play::testing::Temp;

    #[test]
    fn a_package_made_without_a_folder_gets_one_with_its_first_tag() {
        let t = Temp::new("package-space");
        let dir = root(&t.0).join("mine");
        std::fs::create_dir_all(&dir).unwrap();
        let old = "[package]\nformat = 1\nid = \"mine\"\nname = \"Mine\"\n";
        std::fs::write(dir.join(MANIFEST_FILE), old).unwrap();
        std::fs::write(dir.join(LOCK_FILE), Loaded::from_dir(&dir).unwrap().package.lock.to_toml()).unwrap();
        let made = r"halo2\user\mine-00000001\effects\bang";
        assert_eq!(own_path(&t.0, "mine", r"effects\bang").unwrap(), made);
        let (loaded, _) = loaded_local(&t.0, "mine").unwrap();
        assert_eq!(loaded.package.manifest.package.space.as_deref(), Some("mine-00000001"));
        assert_eq!(own_path(&t.0, "mine", made).unwrap(), made, "the second tag goes in the same one");
    }
}
