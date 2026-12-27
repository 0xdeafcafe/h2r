//! The files of a package that its items are made of: a document's, and a
//! sound's. The browser's sounds are put in a package here too.
use std::path::{Path, PathBuf};

use ::workspace::Loaded;
use content::package::{Item, Kind, Maps};
use hostfs as fs;

use super::files::Refusal::{Failed, Params, Refused};
use super::files::{Res, Wrote, commit, journal_file, known, root, safe_path};
use super::patches_file::read_patches;

/// `suggested`, or the first `<stem>-<n>.<ext>` no file of the package
/// holds.
fn free_source(loaded: &Loaded, dir: &Path, suggested: &str) -> String {
    let used = |s: &str| loaded.files.contains_key(s) || fs::symlink_metadata(dir.join(s)).is_ok();
    let mut source = suggested.to_owned();
    let (stem, extension) = suggested.rsplit_once('.').expect("editor sources have extensions");
    let mut suffix = 2;
    while used(&source) {
        source = format!("{stem}-{suffix}.{extension}");
        suffix += 1;
    }
    source
}

/// Save an editor's source, updating its original item when it belongs to
/// this target. A new document gets an unused path even if the title matches.
pub(in crate::app) fn put_document(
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
pub(in crate::app) fn document_place(data: &Path, id: &str, kind: Kind, origin: Option<&Path>, suggested: &str) -> Res<(String, bool)> {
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

/// The tag the `sound` item of `package` with source `source` writes.
pub(in crate::app) fn item_tag(data: &Path, package: &str, source: &str) -> Option<String> {
    let known = known(data);
    let (loaded, _) = known.get(package)?;
    let mut items = loaded.package.manifest.items.iter();
    items.find(|i| i.kind == Kind::Sound && i.source.as_deref() == Some(source))?.tag.clone()
}

/// Writes `text` as `source`, the file of the tag at path `tag` that names
/// sounds of package `id`'s own. The build has only the tags of the items
/// before an item, so its item goes after the last of them.
pub(in crate::app) fn put_after_sounds(data: &Path, id: &str, source: &str, tag: &str, text: &str) -> Res<()> {
    if !safe_path(source) {
        return Err(Refused(format!("{source:?} is not a path inside the package")));
    }
    let (loaded, dir) = known(data).local(id).map(|(l, dir)| (l.clone(), dir))?;
    let path = dir.join(source);
    let old = fs::read(&path).ok();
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
        fs::create_dir_all(parent).map_err(failed)?;
    }
    content::store::write_atomic(&path, text.as_bytes()).map_err(failed)?;
    if let Err(why) = commit(data, &dir, &manifest) {
        let _ = match &old {
            Some(old) => content::store::write_atomic(&path, old),
            None => fs::remove_file(&path),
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
pub(in crate::app) fn put_sound(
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
            ::workspace::importer::file_stem(t, "sound"),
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
pub(in crate::app) fn sound_maps(data: &Path, id: &str, source: &str, maps: Maps) -> Res<()> {
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let mut manifest = loaded.package.manifest.clone();
    let item = manifest.items.iter_mut().find(|i| i.kind == Kind::Sound && i.source.as_deref() == Some(source));
    item.ok_or_else(|| Refused(format!("package {id:?} has no sound item with source {source}")))?.maps = maps;
    commit(data, &dir, &manifest).map(drop)
}

pub(super) fn put_source(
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
        let used = |s: &str| loaded.files.contains_key(s) || fs::symlink_metadata(dir.join(s)).is_ok();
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
        match fs::symlink_metadata(entry) {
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
            None => fs::remove_file(&path),
        };
        return Err(match restored {
            Ok(()) => why,
            Err(e) => Failed(format!("{why}. Could not restore {}: {e}", path.display())),
        });
    }
    journal_file(id, &dir, &source, added, old.as_deref(), Some(bytes))?;
    Ok((path, at.unwrap_or(manifest.items.len() - 1)))
}
