//! `.h2pkg`: a local package as one file, and a file read back as a package
//! (docs/tools/workspace/tag-workspace.md, "Packages"; the container is
//! `workspace::h2pkg`). [`pack`] is the sender's side; [`read`] checks an
//! archive and says what it holds before anything is written; [`install`]
//! writes it under `<data>/packages/` and leaves it off until it is ticked.
//!
//! An import writes into a staging folder under `<data>/staging/`, reads it
//! back as a package and compares its lock with the files, and only then
//! moves it in, so a refused archive leaves the packages as they were.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ::workspace::patches::{self, Patch};
use ::workspace::{Loaded, forbidden_files, h2pkg, lock_findings, read_lock, store_findings};
use content::disc_mark::{self, Way};
use content::package::{LOCK_FILE, Lock, MANIFEST_FILE, valid_slug};
use hostfs::{self as fs, PathExt};
use serde_json::{Value, json};

use super::files::Refusal::{Failed, Params, Refused};
use super::files::{Res, known, loaded_local, root};
use super::load_set::enable;

/// The local package `id` and its folder, when it may be sent: no file a
/// package may not hold, nothing the store holds where there is one, every
/// named file inside the folder.
pub(in crate::app) fn exportable(data: &Path, store: Option<&Path>, id: &str) -> Res<(Loaded, PathBuf)> {
    if !valid_slug(id) {
        return Err(Params(format!("invalid package id {id:?}")));
    }
    let (loaded, dir) = loaded_local(data, id)?;
    let files = loaded.files.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice()));
    disc_mark::check_package(&loaded.package.manifest, files, Way::Export)
        .map_err(|e| Refused(e.to_string()))?;
    let mut refused = forbidden_files(&dir);
    refused.extend(store.into_iter().flat_map(|store| store_findings(store, &loaded)).map(|f| f.what));
    if !refused.is_empty() {
        return Err(Refused(refused.join("\n")));
    }
    let package_dir = dir.fs_canonicalize().map_err(|e| Failed(e.to_string()))?;
    for name in loaded.files.keys() {
        let source = dir.join(name).fs_canonicalize().map_err(|e| Failed(format!("{name}: {e}")))?;
        if !source.starts_with(&package_dir)
            || source == package_dir.join(MANIFEST_FILE)
            || source == package_dir.join(LOCK_FILE)
        {
            return Err(Refused(format!("{name:?} is not an exportable package source")));
        }
    }
    Ok((loaded, dir))
}

/// The package folder `id` as `.h2pkg` bytes: the manifest, the lock, the
/// patch list and the files the manifest names. `store` is the root of the
/// tag store, where there is one.
pub fn pack(data: &Path, store: Option<&Path>, id: &str) -> Res<Vec<u8>> {
    let (loaded, dir) = exportable(data, store, id)?;
    let mut files: BTreeMap<String, Vec<u8>> = loaded.files.clone();
    files.insert(
        MANIFEST_FILE.to_owned(),
        loaded.package.manifest.to_toml().into_bytes(),
    );
    files.insert(LOCK_FILE.to_owned(), loaded.package.lock.to_toml().into_bytes());
    match fs::read(dir.join(patches::FILE)) {
        Ok(bytes) if !bytes.is_empty() => {
            disc_mark::check(patches::FILE, &bytes, Way::Export).map_err(|e| Refused(e.to_string()))?;
            files.insert(patches::FILE.to_owned(), bytes);
        }
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(Failed(format!("{}: {e}", patches::FILE))),
    }
    h2pkg::pack(&files).map_err(Refused)
}

/// An archive that read: what it is, before it is written anywhere.
#[derive(Debug, Clone)]
pub struct Archive {
    pub id: String,
    pub name: String,
    pub files: BTreeMap<String, Vec<u8>>,
    pub patches: Vec<Patch>,
    /// The packages it `requires`.
    pub requires: Vec<String>,
    /// A local package of this id is here.
    pub exists: bool,
}

impl Archive {
    /// The part of the preflight the archive alone says.
    pub fn brief(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "files": self.files.len(),
            "patches": self.patches.len(),
            "requires": self.requires,
            "exists": self.exists,
        })
    }
}

/// Read and check `bytes`. Refused, by what is wrong: not an archive, a file
/// that fails its hash, a path out of the package or a kind a package may
/// not hold, no manifest, a manifest that does not read or names a file the
/// archive lacks, a lock that is not for these bytes, a patch list that does
/// not read, an id that is a built-in package.
pub fn read(data: &Path, bytes: &[u8]) -> Res<Archive> {
    let files = h2pkg::unpack(bytes).map_err(Refused)?;
    if !files.contains_key(MANIFEST_FILE) {
        return Err(Refused(format!("no {MANIFEST_FILE} in the archive")));
    }
    let loaded = Loaded::from_files("the archive", &files).map_err(|e| Refused(e.to_string()))?;
    let id = loaded.package.name().to_owned();
    if !valid_slug(&id) {
        return Err(Refused(format!("the package id {id:?} is not letters, digits and '-'")));
    }
    let lock = files
        .get(LOCK_FILE)
        .ok_or_else(|| Refused(format!("no {LOCK_FILE} in the archive")))?;
    let lock = std::str::from_utf8(lock)
        .map_err(|e| Refused(format!("{LOCK_FILE}: {e}")))
        .and_then(|t| Lock::from_toml(t).map_err(|e| Refused(format!("{LOCK_FILE}: {e}"))))?;
    let findings = lock_findings(&lock, &loaded.package.lock);
    if !findings.is_empty() {
        return Err(Refused(format!(
            "the lock is not for these files: {}",
            findings.join("; ")
        )));
    }
    let list = match files.get(patches::FILE) {
        Some(bytes) => {
            let text = std::str::from_utf8(bytes)
                .map_err(|e| Refused(format!("{}: {e}", patches::FILE)))?;
            patches::parse(text).map_err(Refused)?
        }
        None => Vec::new(),
    };
    let k = known(data);
    let exists = match k.get(&id) {
        Some((_, Some(_))) => true,
        Some((_, None)) => {
            return Err(Refused(format!(
                "{id:?} is a built-in package: an archive cannot replace it"
            )));
        }
        None => false,
    };
    Ok(Archive {
        id,
        name: loaded.package.manifest.package.name.clone(),
        requires: loaded.package.manifest.package.requires.clone(),
        files,
        patches: list,
        exists,
    })
}

/// Write `archive` as the local package `archive.id` and switch it off in
/// the set: it is on only when the user ticks it. A package of that id is
/// replaced only with `replace`. The files are checked again from the folder
/// before they are moved in.
pub fn install(data: &Path, archive: &Archive, replace: bool) -> Res {
    if archive.exists && !replace {
        return Err(Refused(format!(
            "a package {:?} is already here: import with replace to take its place",
            archive.id
        )));
    }
    let staging = data
        .join("staging")
        .join(format!("import-{}-{}", archive.id, hostfs::tmp_id()));
    let fail = |p: &Path, e: std::io::Error| Failed(format!("{}: {e}", p.display()));
    let _ = fs::remove_dir_all(&staging);
    let written = (|| -> Res<()> {
        for (name, bytes) in &archive.files {
            if !h2pkg::safe_path(name) {
                return Err(Params(format!("{name:?} is not a path inside the package")));
            }
            let path = staging.join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|e| fail(parent, e))?;
            }
            fs::write(&path, bytes).map_err(|e| fail(&path, e))?;
        }
        let loaded = Loaded::from_dir(&staging).map_err(|e| Refused(e.to_string()))?;
        let lock = read_lock(&staging)
            .map_err(|e| Refused(e.to_string()))?
            .ok_or_else(|| Refused(format!("no {LOCK_FILE} was written")))?;
        let findings = lock_findings(&lock, &loaded.package.lock);
        if !findings.is_empty() {
            return Err(Refused(findings.join("; ")));
        }
        let forbidden = forbidden_files(&staging);
        if !forbidden.is_empty() {
            return Err(Refused(forbidden.join("; ")));
        }
        Ok(())
    })();
    if let Err(e) = written {
        let _ = fs::remove_dir_all(&staging);
        return Err(e);
    }
    let dest = root(data).join(&archive.id);
    let moved = (|| -> Res<()> {
        fs::create_dir_all(root(data)).map_err(|e| fail(&root(data), e))?;
        if dest.fs_exists() {
            fs::remove_dir_all(&dest).map_err(|e| fail(&dest, e))?;
        }
        fs::rename(&staging, &dest).map_err(|e| fail(&dest, e))
    })();
    if let Err(e) = moved {
        let _ = fs::remove_dir_all(&staging);
        return Err(e);
    }
    // Off until it is ticked: a package that was sent is not trusted to run.
    enable(data, &archive.id, false)?;
    Ok(json!({"id": archive.id, "name": archive.name, "on": false, "dir": dest}))
}
