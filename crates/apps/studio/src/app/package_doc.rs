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

use ::workspace::{Loaded, Target, build_map, changes_map, scope_of};
use content::package::{Item, Kind, LOCK_FILE, MANIFEST_FILE, MapScope, Maps};
use serde_json::{Value, json};

use super::assets::read_set;

mod files;
pub(super) use files::{Moved, move_files, relock};
pub(super) use files::keep_item;
pub use files::{Refusal, ensure_unsorted, item_file, loaded, loaded_local, local_dir, new, package_dir, put_item_file};
use files::Refusal::{Failed, Params, Refused};
use files::{Known, Res, Wrote, changed, commit, journal_file, known, new_with_item, ordered, root, safe_path, set_file};

mod load_set;
pub use load_set::{TARGET_FILE, edit_target, enable, order, target};
mod read;
pub(super) use read::edits_of;
pub use read::{check, check_with, list, read, read_with};
mod manifest;
pub(super) use manifest::{item_add_as, item_remove_as, manifest_of, restore_manifest};
pub use manifest::{item_add, item_remove, item_set, picture, restore_file, set};
mod patches_file;
pub use patches_file::{put_patches, read_patches};
mod document;
pub(crate) use document::Document;
pub mod method;

mod map_patch;
pub use map_patch::{PatchPut, kept_map_patch, kept_map_patches, mesh_patch_files, put_map_patch};

mod field_patch;
pub(crate) use field_patch::put_field_patch;

pub(crate) mod archive;
use archive::exportable;
mod map_fork;
pub(crate) use map_fork::fork_map;
pub(crate) mod scenery;

// ---- writing the manifest ----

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

/// Sounds have an identity even across sessions: their target tag or clip
/// id. A tag comes with the maps it is for; an item that was for every map
/// and gets named ones is for those from then on.
pub(super) fn put_sound(
    data: &Path,
    id: &str,
    clip: &str,
    tag: Option<(&str, Maps)>,
    bytes: &[u8],
) -> Res<PathBuf> {
    let (tag, maps) = tag.unzip();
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
    put_source(data, id, Kind::Sound, Some(&dir.join(&source)), &source, tag.zip(maps), bytes).map(|(path, _)| path)
}

/// The sound item whose file is `source` is for `maps`.
pub(super) fn sound_maps(data: &Path, id: &str, source: &str, maps: Maps) -> Res<()> {
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let mut manifest = loaded.package.manifest.clone();
    let item = manifest.items.iter_mut().find(|i| i.kind == Kind::Sound && i.source.as_deref() == Some(source));
    item.ok_or_else(|| Refused(format!("package {id:?} has no sound item with source {source}")))?.maps = maps;
    commit(data, &dir, &manifest).map(drop)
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
    let new = existing.is_none();
    if let Some(i) = at
        && kind == Kind::Sound
        && manifest.items[i].maps == Maps::default()
        && let Some(maps) = &maps
    {
        manifest.items[i].maps = maps.clone();
    }
    let added = new.then(|| Item {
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
                r["notes"] = json!(report.notes);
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

impl super::App {
    /// A `package.*` call, as the agent API's are.
    pub(super) fn package_call(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        crate::api::packages::call(self, method, &crate::api::P(params)).map_err(|e| e.message)
    }
}

/// Export the manifest and only its named files, with a lock for these bytes.
pub(crate) fn export(data: &Path, store: &Path, id: &str, out: &Path) -> Res {
    let (loaded, _dir) = exportable(data, Some(store), id)?;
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
