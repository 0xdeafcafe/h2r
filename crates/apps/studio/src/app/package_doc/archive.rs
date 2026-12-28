//! `.h2pkg`: a local package as one file, and a file read back as a package
//! (docs/tools/workspace/tag-workspace.md, "Packages"; the container is
//! `workspace::h2pkg`). [`pack`] is the sender's side; [`read`] checks an
//! archive and says what it holds before anything is written; [`install`]
//! writes it under `<data>/packages/` and leaves it off until it is ticked.
//!
//! An import writes into a staging folder under `<data>/staging/`, reads it
//! back as a package and compares its lock with the files, and only then
//! moves it in, so a refused archive leaves the packages as they were. One
//! that takes the place of a package that is here is written over it as one
//! change of its journal ([`replace_with`]), so what was there can come back.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ::workspace::patches::{self, Patch};
use ::workspace::{Loaded, forbidden_files, h2pkg, journal, lock_findings, read_lock, store_findings};
use content::disc_mark::{self, Way};
use content::package::{LOCK_FILE, Lock, MANIFEST_FILE, Manifest, valid_slug};
use hostfs::{self as fs, PathExt};
use serde_json::{Value, json};

use super::files::Refusal::{Failed, Params, Refused};
use super::files::{Res, Sides, Wrote, known, loaded_local, put_files, root};
use super::load_set::enable;
use super::patches_file::read_patches;

/// The package's files that carry the disc mark in their bytes.
pub(in crate::app) fn marked_files(loaded: &Loaded) -> impl Iterator<Item = &str> {
    loaded.files.iter().filter_map(|(name, bytes)| disc_mark::holds(bytes).then_some(name.as_str()))
}

/// The local package `id` and its folder, when it may be sent: no file a
/// package may not hold, nothing the store holds where there is one, every
/// named file inside the folder.
pub(in crate::app) fn exportable(data: &Path, store: Option<&Path>, id: &str) -> Res<(Loaded, PathBuf)> {
    let (loaded, dir) = export_sources(data, store, id)?;
    export_patches(&dir)?;
    Ok((loaded, dir))
}

fn export_sources(data: &Path, store: Option<&Path>, id: &str) -> Res<(Loaded, PathBuf)> {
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
    let (loaded, dir) = export_sources(data, store, id)?;
    let mut files = loaded.files;
    files.insert(
        MANIFEST_FILE.to_owned(),
        loaded.package.manifest.to_toml().into_bytes(),
    );
    files.insert(LOCK_FILE.to_owned(), loaded.package.lock.to_toml().into_bytes());
    if let Some(bytes) = export_patches(&dir)? {
        files.insert(patches::FILE.to_owned(), bytes);
    }
    h2pkg::pack(&files).map_err(Refused)
}

fn export_patches(dir: &Path) -> Res<Option<Vec<u8>>> {
    match fs::read(dir.join(patches::FILE)) {
        Ok(bytes) if !bytes.is_empty() => {
            disc_mark::check(patches::FILE, &bytes, Way::Export).map_err(|e| Refused(e.to_string()))?;
            Ok(Some(bytes))
        }
        Ok(_) => Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Failed(format!("{}: {e}", patches::FILE))),
    }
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

/// What the package in `dir` holds beside its manifest, its lock and its
/// journal, by path. What a package may not hold is this machine's own, such
/// as a bake, and is left out; so is a repository's folder.
fn holds(dir: &Path) -> std::io::Result<BTreeMap<String, Vec<u8>>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) -> std::io::Result<()> {
        for e in fs::read_dir(dir)? {
            let path = e?.path();
            let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            if path.fs_is_dir() {
                if rel != journal::BLOBS && rel != ".git" {
                    walk(root, &path, out)?;
                }
            } else if ![MANIFEST_FILE, LOCK_FILE, journal::FILE].contains(&rel.as_str()) && h2pkg::forbidden_name(&rel).is_none() {
                out.insert(rel, fs::read(&path)?);
            }
        }
        Ok(())
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out)?;
    Ok(out)
}

/// Writes `archive` over the local package of its id, as one change of that
/// package's journal. The package is as it was when it is refused.
fn replace_with(data: &Path, archive: &Archive) -> Res<PathBuf> {
    let (loaded, dir) = loaded_local(data, &archive.id)?;
    let was = &loaded.package.manifest;
    let text = std::str::from_utf8(&archive.files[MANIFEST_FILE]).map_err(|e| Refused(e.to_string()))?;
    let manifest = Manifest::from_toml(text).map_err(|e| Refused(e.to_string()))?;
    let patches_before = read_patches(data, &archive.id)?;
    let had = holds(&dir).map_err(|e| Failed(format!("{}: {e}", dir.display())))?;
    let mut files = Sides::new();
    for (rel, bytes) in &had {
        files.entry(rel).or_default()[0] = Some(bytes.clone());
    }
    for (rel, bytes) in archive.files.iter().filter(|(rel, _)| ![MANIFEST_FILE, LOCK_FILE].contains(&rel.as_str())) {
        if !h2pkg::safe_path(rel) {
            return Err(Params(format!("{rel:?} is not a path inside the package")));
        }
        files.entry(rel).or_default()[1] = Some(bytes.clone());
    }
    files.retain(|_, [before, after]| before != after);
    put_files(data, &dir, &files, &manifest)?;
    // The rows of the patches say their file, and those that are made of it.
    let made = |rel: &str| rel == patches::FILE || rel.strip_prefix(patches::DIR).is_some_and(|r| r.starts_with('/'));
    let own = files.iter().filter(|(rel, _)| !made(rel)).map(|(rel, [before, after])| (*rel, before.as_deref(), after.as_deref())).collect();
    let rows = journal::diff_patches(&patches_before, &archive.patches);
    Wrote { files: own, ..Wrote::manifest(was, &manifest) }
        .named(format!("{} was replaced by the one from a file", was.package.name))
        .record(&archive.id, &dir, rows)?;
    Ok(dir)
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
    if archive.exists {
        let dir = replace_with(data, archive)?;
        enable(data, &archive.id, false)?;
        return Ok(json!({"id": archive.id, "name": archive.name, "on": false, "dir": dir}));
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
        // It does not read as a package, and someone may still want it.
        if dest.fs_exists() {
            return Err(Refused(format!("{} is there and does not read as a package: move it away first", dest.display())));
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
