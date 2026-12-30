//! A file on its way into a local package: whether the package takes it, and
//! the item that is made of it, or of a new tag's source. Every import goes
//! through here (`super::sound_import`, `super::own_picture`), in h2studio
//! and in the browser.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ::workspace::importer::{self, Importer, Options};
use ::workspace::journal::{self, Note, Row};
use ::workspace::{Loaded, added_tag};
use content::package::{Item, Kind as ItemKind, LOCK_FILE, MANIFEST_FILE, Manifest, Maps};
use hostfs::PathExt;
use serde_json::{Value, json};
use tags::defs::fourcc_text;
use tags::repo::TagKey;

use super::App;
use super::package_doc::{add_items, place};
use super::package_journal::{Added, record};
use super::source_asset::tag_id;

/// Why a copy is refused.
#[derive(Debug)]
pub enum CopyRefusal {
    /// A parameter is wrong.
    Params(String),
    /// The package or the tag cannot take it.
    Refused(String),
    /// A file did not write.
    Failed(String),
}

/// Its words alone.
pub(crate) fn words(e: CopyRefusal) -> String {
    match e {
        CopyRefusal::Params(m) | CopyRefusal::Refused(m) | CopyRefusal::Failed(m) => m,
    }
}

/// A refusal of the importer as the assets' kind of one.
pub(crate) fn refusal(e: importer::ImportRefusal) -> CopyRefusal {
    match e {
        importer::ImportRefusal::Params(m) => CopyRefusal::Params(m),
        importer::ImportRefusal::Refused(m) => CopyRefusal::Refused(m),
        importer::ImportRefusal::Failed(m) => CopyRefusal::Failed(m),
    }
}

/// The directory of the local package `package`; a package that is built
/// in has none to write to.
#[track_caller]
pub(crate) fn package_dir(data_root: &Path, package: &str) -> Result<PathBuf, CopyRefusal> {
    use CopyRefusal::{Params, Refused};
    // A form asks this as it is drawn: that package alone, not every one.
    match place(data_root, package) {
        Some(Some(dir)) => Ok(dir),
        Some(None) => Err(Refused(format!(
            "package {package:?} is built in: import into a package under <data>/packages/"
        ))),
        None => Err(Params(format!("no package {package:?}"))),
    }
}

/// Where a new tag called `path` goes in the package in `dir`
/// (`package_doc::own_path`).
pub(crate) fn own_path_in(dir: &Path, path: &str) -> Result<String, CopyRefusal> {
    use CopyRefusal::{Failed, Refused};
    let file = dir.join(MANIFEST_FILE);
    let fail = |e: String| Failed(format!("{}: {e}", file.display()));
    let text = hostfs::read_to_string(&file).map_err(|e| fail(e.to_string()))?;
    let manifest = Manifest::from_toml(&text).map_err(|e| fail(e.to_string()))?;
    super::package_doc::own_path_of(&manifest, path).map_err(|e| Refused(e.to_string()))
}

/// Runs `importer` on `bytes`, what the file `file` holds, and writes it into
/// the local package `package` as a new tag, in the package's own folder; the
/// answer is what the build will write, with the item and the directory.
pub(crate) fn import_bytes(
    importer: &dyn Importer,
    data_root: &Path,
    file: &Path,
    bytes: &[u8],
    package: &str,
    options: &Options,
) -> Result<Value, CopyRefusal> {
    let dir = package_dir(data_root, package)?;
    let tag = importer::clean_tag(&options.tag).map_err(refusal)?;
    let options = Options { tag: own_path_in(&dir, &tag)?, class: options.class.clone() };
    import_as_named(importer, data_root, file, bytes, package, &options)
}

/// [`import_bytes`] at the path as it is given: a sound that is to be heard in
/// place of the game's has the game's path.
pub(crate) fn import_as_named(
    importer: &dyn Importer,
    data_root: &Path,
    file: &Path,
    bytes: &[u8],
    package: &str,
    options: &Options,
) -> Result<Value, CopyRefusal> {
    let dir = package_dir(data_root, package)?;
    let imported = importer.import(file, bytes, options).map_err(refusal)?;
    let added = Added::before(&dir).map_err(CopyRefusal::Failed)?;
    let item = importer::into_package(&dir, package, &imported).map_err(refusal)?;
    added.record(package, &dir).map_err(CopyRefusal::Failed)?;
    let mut out = imported.summary;
    if let Value::Object(map) = &mut out {
        map.insert("package".into(), json!(package));
        map.insert("source".into(), json!(imported.source));
        map.insert("item".into(), json!(item));
        map.insert("dir".into(), json!(dir.display().to_string()));
        if importer.name() == "wav" {
            map.insert("sidecar".into(), json!(imported.sidecar.map(|(p, _)| p)));
        }
    }
    Ok(out)
}

/// Adds the tag `key`, whose source is `yaml`, to the package `package` in `dir`
/// for `maps`: its file, its item and the lock. All of it or nothing.
pub(super) fn write_tag_item(
    dir: &Path,
    package: &str,
    key: &TagKey,
    maps: Maps,
    yaml: &[u8],
    check_source: bool,
) -> Result<Value, CopyRefusal> {
    use CopyRefusal::{Failed, Refused};
    let manifest_path = dir.join(MANIFEST_FILE);
    let lock_path = dir.join(LOCK_FILE);
    let read = |file: &Path| {
        hostfs::read(file).map_err(|e| Failed(format!("{}: {e}", file.display())))
    };
    let before = read(&manifest_path)?;
    let old_lock = lock_path.fs_exists().then(|| read(&lock_path)).transpose()?;
    let text = std::str::from_utf8(&before).map_err(|e| Failed(e.to_string()))?;
    let mut manifest = Manifest::from_toml(text)
        .map_err(|e| Failed(format!("{}: {e}", manifest_path.display())))?;
    let group = fourcc_text(key.group);
    let path = &key.path;
    if manifest
        .items
        .iter()
        .any(|i| added_tag(i).as_ref() == Some(key))
    {
        return Err(Refused(format!(
            "package {package:?} adds {group}:{path} already"
        )));
    }
    let source = format!("tags/{}.{group}.yaml", content::package::short_path(path).replace('\\', "/"));
    let file = dir.join(&source);
    if file.fs_exists() {
        return Err(Refused(format!("{} exists", file.display())));
    }
    let item = Item {
        kind: ItemKind::Tag,
        inputs: Vec::new(),
        source: Some(source.clone()),
        tag: Some(path.clone()),
        maps,
        replaces: None,
        was: None,
        like: None,
        preset: None,
    };
    let added = Added::before(dir).map_err(Failed)?;
    if check_source {
        let builder = ::workspace::builder(ItemKind::Tag).expect("registered tag builder");
        (builder.check)(&::workspace::Job {
            item: &item,
            source: yaml,
            files: &BTreeMap::new(),
        })
        .map_err(|e| Refused(e.why))?;
    }
    manifest.items.push(item);
    manifest.validate().map_err(|e| Failed(e.to_string()))?;
    let now = manifest.to_toml_over(text).map_err(|e| Failed(e.to_string()))?;
    if let Some(parent) = file.parent() {
        hostfs::create_dir_all(parent).map_err(|e| Failed(format!("{}: {e}", parent.display())))?;
    }
    let mut manifest_touched = false;
    let mut lock_touched = false;
    let mut write = || -> std::io::Result<()> {
        hostfs::write(&file, yaml)?;
        manifest_touched = true;
        hostfs::write(&manifest_path, &now)?;
        let loaded = Loaded::from_dir(dir).map_err(std::io::Error::other)?;
        lock_touched = true;
        hostfs::write(&lock_path, loaded.package.lock.to_toml())
    };
    if let Err(e) = write() {
        if manifest_touched {
            let _ = hostfs::write(&manifest_path, before);
        }
        if lock_touched {
            if let Some(bytes) = old_lock {
                let _ = hostfs::write(&lock_path, bytes);
            } else {
                let _ = hostfs::remove_file(&lock_path);
            }
        }
        let _ = hostfs::remove_file(&file);
        return Err(Failed(format!("writing {} to {package}: {e}", tag_id(key))));
    }
    added.record(package, dir).map_err(Failed)?;
    Ok(json!({
        "package": package,
        "tag": tag_id(key),
        "source": source,
        "item": manifest.items.len() - 1,
        "dir": dir.display().to_string(),
    }))
}

/// The folder of the package `pkg` under the data folder `data`; `scratch`
/// is made when missing.
pub(super) fn package_dir_in(data: &Path, pkg: &str) -> Result<PathBuf, String> {
    if pkg == super::patch_store::SCRATCH {
        super::package_doc::ensure_unsorted(data).map_err(|e| e.to_string())?;
    }
    package_dir(data, pkg).map_err(words)
}

/// Files written into a package one by one, and what they took the place of:
/// together one change of its journal, which can be taken back.
pub(super) struct Puts {
    dir: PathBuf,
    rows: Vec<Row>,
}

impl Puts {
    pub fn new(dir: &Path) -> Self {
        Self { dir: dir.to_owned(), rows: Vec::new() }
    }

    /// Writes `bytes` at `rel`. What was there is kept.
    pub fn file(&mut self, rel: &str, bytes: &[u8]) -> Result<(), String> {
        let had = hostfs::read(self.dir.join(rel)).ok();
        let row = journal::file_row(&self.dir, rel, None, had.as_deref(), Some(bytes))?;
        write_file(&self.dir, rel, bytes)?;
        self.rows.extend(row);
        Ok(())
    }

    /// Has each of `items` an item of package `pkg`, as
    /// [`super::package_doc::ensure_items`] does.
    pub fn items(&mut self, data: &Path, pkg: &str, items: &[(ItemKind, String, Option<String>)]) -> Result<(), String> {
        self.rows.extend(add_items(data, pkg, items).map_err(|e| e.to_string())?);
        Ok(())
    }

    /// The rows so far.
    pub fn rows(&self) -> Vec<Row> {
        self.rows.clone()
    }

    /// The files that are others by now.
    pub fn files(&self) -> Vec<String> {
        let file = |row: &Row| match row {
            Row::File(f) => Some(f.file.clone()),
            _ => None,
        };
        self.rows.iter().filter_map(file).collect()
    }

    /// Records them as one change of package `pkg`.
    pub fn record(self, pkg: &str) -> Result<(), String> {
        record(pkg, &self.dir, Note::default(), self.rows).map(drop)
    }
}

/// Write `bytes` at `rel` inside the package `dir`, making its folder.
fn write_file(dir: &Path, rel: &str, bytes: &[u8]) -> Result<(), String> {
    let path = dir.join(rel);
    if let Some(parent) = path.parent() {
        hostfs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    content::store::write_atomic(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

impl App {
    /// The package `package` names (the write target, else `scratch`, made
    /// when missing) and its folder.
    pub(super) fn package_dir_for(&mut self, package: Option<&str>) -> Result<(String, PathBuf), String> {
        let pkg = self.patch_package(package);
        let dir = package_dir_in(&self.data_root(), &pkg)?;
        Ok((pkg, dir))
    }
}
