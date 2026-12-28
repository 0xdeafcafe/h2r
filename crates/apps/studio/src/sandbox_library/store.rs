use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use content::package::{Kind, LOCK_FILE, MANIFEST_FILE, valid_slug};
use serde::{Deserialize, Serialize};
use workspace::{Loaded, PACKAGES_DIR, journal};

use crate::App;
use crate::app::package_doc;
use crate::app::patch_store::SCRATCH;

pub(super) const FILE: &str = "sandbox-mixes.json";

#[derive(Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Saved {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub mixes: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub map_variants: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub game_types: BTreeMap<String, String>,
}

impl Saved {
    pub fn resolve(&self, name: Option<&str>) -> Result<Option<String>, String> {
        let Some(name) = name else { return Ok(None) };
        let id = self
            .mixes
            .get(name)
            .ok_or_else(|| format!("The saved mix {name:?} is missing"))?;
        Ok(Some(id.clone()))
    }
}

pub(super) fn name(text: &str) -> Result<&str, String> {
    let name = text.trim();
    if name.is_empty() || name.chars().any(char::is_control) {
        return Err("Enter a name for the mix on one line".into());
    }
    Ok(name)
}

fn check_package(package: &str) -> Result<(), String> {
    if valid_slug(package) {
        Ok(())
    } else {
        Err("Choose a valid package ID".into())
    }
}

/// The package folder and library live inside the package root. Refuse a
/// symlink at any step, including an unused destination or manifest file.
fn check_path(root: &Path, path: &Path) -> Result<bool, String> {
    if !path.starts_with(root) {
        return Err("The sandbox library must be inside the packages folder".into());
    }
    let mut exists = false;
    for entry in path.ancestors().take_while(|p| p.starts_with(root)) {
        match fs::symlink_metadata(entry) {
            Ok(meta) if meta.is_dir() && entry != path => (),
            Ok(meta) if meta.is_file() && entry == path => exists = true,
            Ok(_) => return Err(format!("{} is not a regular package path", entry.display())),
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            Err(e) => return Err(format!("{}: {e}", entry.display())),
        }
    }
    Ok(exists)
}

pub(super) fn read(data: &Path, dir: &Path, loaded: &Loaded) -> Result<Saved, String> {
    let mut claims = loaded.package.manifest.items.iter().filter(|item| {
        item.source.as_deref() == Some(FILE) || item.inputs.iter().any(|input| input == FILE)
    });
    let Some(item) = claims.next() else {
        return Ok(Saved::default());
    };
    if item.kind != Kind::Data || item.source.as_deref() != Some(FILE) || claims.next().is_some() {
        return Err(format!("{FILE} is used by another package item"));
    }
    check_path(&data.join(PACKAGES_DIR), &dir.join(FILE))?;
    let package = loaded.package.name();
    let bytes = loaded
        .files
        .get(FILE)
        .ok_or_else(|| format!("The sandbox library in {package} is missing"))?;
    let mut saved: Saved = serde_json::from_slice(bytes)
        .map_err(|why| format!("The sandbox library in {package} could not be read: {why}"))?;
    for (name, id) in &mut saved.mixes {
        self::name(name)?;
        *id = super::canonical_id(id)?;
    }
    Ok(saved)
}

pub(super) fn read_local(app: &App, package: &str) -> Result<Saved, String> {
    check_package(package)?;
    let data = app.data_root();
    let set = app.package_set();
    if let Some(entry) = set.on.iter().find(|e| e.loaded.package.name() == package)
        && let workspace::Origin::Local(dir) = &entry.origin
    {
        return read(&data, dir, &entry.loaded);
    }
    let root = data.join(PACKAGES_DIR);
    if package == SCRATCH
        && !set.listed.iter().any(|entry| entry.id == SCRATCH)
        && !check_path(&root, &root.join(SCRATCH).join(MANIFEST_FILE))?
    {
        return Ok(Saved::default());
    }
    let (loaded, dir) = package_doc::loaded_local(&data, package).map_err(|e| e.to_string())?;
    read(&data, &dir, &loaded)
}

pub(super) fn edit(
    app: &App,
    package: &str,
    change: impl FnOnce(&mut Saved) -> Result<(), String>,
) -> Result<(), String> {
    if package == SCRATCH {
        let data = app.data_root();
        let root = data.join(PACKAGES_DIR);
        check_path(&root, &root.join(SCRATCH).join(MANIFEST_FILE))?;
        if package_doc::ensure_unsorted(&data).map_err(|e| e.to_string())? {
            app.packages_changed();
        }
    }
    edit_loaded(app, package, |_, saved| change(saved))
}

pub(super) fn edit_loaded(
    app: &App,
    package: &str,
    change: impl FnOnce(&Loaded, &mut Saved) -> Result<(), String>,
) -> Result<(), String> {
    check_package(package)?;
    let data = app.data_root();
    let root = data.join(PACKAGES_DIR);
    let (loaded, dir) = package_doc::loaded_local(&data, package).map_err(|e| e.to_string())?;
    for file in [MANIFEST_FILE, LOCK_FILE, journal::FILE] {
        check_path(&root, &dir.join(file))?;
    }
    // Checking a child also checks the blob directory, without opening it.
    check_path(&root, &dir.join(journal::BLOBS).join(FILE))?;
    if check_path(&root, &dir.join(FILE))? && !loaded.files.contains_key(FILE) {
        return Err(format!(
            "{FILE} already exists outside the package manifest"
        ));
    }
    let mut saved = read(&data, &dir, &loaded)?;
    let before = serde_json::to_string_pretty(&saved).map_err(|e| e.to_string())?;
    change(&loaded, &mut saved)?;
    let after = serde_json::to_string_pretty(&saved).map_err(|e| e.to_string())?;
    if before == after {
        return Ok(());
    }
    let text = after + "\n";
    if text.len() as u64 > workspace::MAX_FILE_BYTES {
        return Err("The sandbox library is too large for the package".into());
    }
    journal::read(&dir)?;
    let written =
        package_doc::put_item_file(&data, package, Kind::Data, FILE, Default::default(), &text);
    app.packages_changed();
    written.map(drop).map_err(|e| e.to_string())
}
