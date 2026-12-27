//! Copying a missing `bitmaps.map` or `sounds.map` in beside the Custom
//! Edition levels that use it ([`bring`]).
//!
//! A map in its level's own folder is read as the level's own, by offset
//! as well as by path (`h1_map::ResourceMaps::dir`), so another release's
//! would give wrong pictures and no error. One is copied only when every
//! level that uses it is served by it ([`check`]).

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use h1_map::bitmap::{BITM, Bitmap};
use h1_map::{Group, H1Map, ResourceKind, ResourceMap};
use hostfs::PathExt as _;

/// What can be brought: a level needs no `loc.map` (`sources::needed_up_front`).
const KINDS: [ResourceKind; 2] = [ResourceKind::Bitmaps, ResourceKind::Sounds];
/// How many folders deep one is looked for.
const DEEP: usize = 3;
/// A level may name a few things no release has. With more than one in this
/// many not there, the map is another one's.
const FEW: usize = 10;

/// What one level reads from a resource map.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Uses {
    level: String,
    /// The tags it has by path.
    paths: Vec<String>,
    /// The bytes it has by place: the tag, where they start and how many.
    places: Vec<(String, u32, u32)>,
}

impl Uses {
    fn none(&self) -> bool {
        self.paths.is_empty() && self.places.is_empty()
    }
}

/// What the level `map` reads from its map of `kind`.
fn uses(level: &str, map: &H1Map, kind: ResourceKind) -> h1_map::Result<Uses> {
    let mut out = Uses { level: level.to_owned(), ..Uses::default() };
    for tag in map.tags().iter().filter(|t| ResourceKind::of_group(t.group) == Some(kind)) {
        if tag.resource.is_some() || (tag.group == Group::SOUND && tag.external) {
            out.paths.push(tag.name.clone());
        } else if tag.group == BITM {
            let (space, at) = map.tag_view(tag)?;
            let images = Bitmap::parse(&space, at)?.images;
            out.places.extend(images.iter().filter(|i| i.external()).map(|i| (tag.name.clone(), i.pixel_offset, i.pixel_size)));
        }
    }
    Ok(out)
}

/// Whether `map` has what a level uses; why not, for somebody to read.
/// `folder` is where it is.
fn check(map: &ResourceMap, folder: &str, uses: &Uses) -> Result<(), String> {
    let (file, level) = (map.kind().file_name(), &uses.level);
    let holds = |n: u32, at: u32, size: u32| map.resource(n).is_ok_and(|r| at >= r.offset && u64::from(at) + u64::from(size) <= u64::from(r.offset) + u64::from(r.size));
    let there = |(tag, at, size): &(String, u32, u32)| match map.find(&format!("{tag}__pixels")) {
        Some(n) => holds(n, *at, *size),
        None => (0..map.resources().len() as u32).any(|n| map.resources()[n as usize].name.ends_with("__pixels") && holds(n, *at, *size)),
    };
    if !uses.places.iter().all(there) {
        return Err(format!("The {file} in {folder} is from another version of Halo than {level}, so its pictures would be wrong"));
    }
    let lacks = uses.paths.iter().filter(|p| map.find(p).is_none()).count();
    if lacks * FEW > uses.paths.len() {
        return Err(format!("The {file} in {folder} has not got {lacks} of the {} parts {level} uses", uses.paths.len()));
    }
    Ok(())
}

/// The files that may be the map of `kind` at `place`: itself, or those of
/// its name in the folder and in the folders in it, the nearest first.
fn find(kind: ResourceKind, place: &Path) -> Vec<PathBuf> {
    if place.fs_is_file() {
        let is = hostfs::File::open(place).is_ok_and(|mut f| {
            let mut head = [0u8; 4];
            std::io::Read::read_exact(&mut f, &mut head).is_ok() && u32::from_le_bytes(head) == kind.raw()
        });
        return if is { vec![place.to_owned()] } else { Vec::new() };
    }
    let (mut out, mut folders) = (Vec::new(), vec![place.to_owned()]);
    for _ in 0..=DEEP {
        let mut deeper = Vec::new();
        for folder in folders {
            let Ok(entries) = hostfs::read_dir(&folder) else { continue };
            let mut all: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
            all.sort();
            for path in all {
                if path.fs_is_dir() {
                    deeper.push(path);
                } else if path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(kind.file_name())) {
                    out.push(path);
                }
            }
        }
        folders = deeper;
    }
    out
}

/// Copy into `dir` the shared maps that `levels` (map files of `dir`, by
/// name without `.map`) use and `dir` has not got, from the file or the
/// folder `place`. Each is checked against every one of the levels first,
/// and is written whole or not at all. One that is there is never written
/// over. Answers what was copied; an error is a sentence for somebody.
pub fn bring(dir: &Path, levels: &[String], place: &Path) -> Result<Vec<&'static str>, String> {
    let files: Vec<PathBuf> = hostfs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten().map(|e| e.path()).collect();
    let mut wanted: [Vec<Uses>; 2] = Default::default();
    for level in levels {
        let name = format!("{level}.map");
        let file = files.iter().find(|f| f.file_name().is_some_and(|n| n.eq_ignore_ascii_case(&name)));
        let file = file.ok_or_else(|| format!("{name} is not in {} any more", dir.display()))?;
        let bytes = hostfs::read(file).map_err(|e| format!("{name} could not be read: {e}"))?;
        let map = H1Map::from_bytes(&bytes).map_err(|e| format!("{name} could not be read: {e}"))?;
        for (kind, wanted) in KINDS.into_iter().zip(&mut wanted) {
            wanted.push(uses(level, &map, kind).map_err(|e| format!("{name} could not be read: {e}"))?);
        }
    }
    let (mut brought, mut missing) = (Vec::new(), Vec::new());
    for (kind, wanted) in KINDS.into_iter().zip(wanted) {
        let to = dir.join(kind.file_name());
        if wanted.iter().all(Uses::none) || to.fs_is_file() {
            continue;
        }
        let mut why = None;
        let good = find(kind, place).into_iter().find_map(|file| match open(kind, &file, &wanted) {
            Ok(map) => Some(map),
            Err(e) => {
                why.get_or_insert(e);
                None
            }
        });
        match (good, why) {
            (Some(map), _) => {
                write_whole(&to, map.bytes())?;
                brought.push(kind.file_name());
            }
            (None, Some(why)) => return Err(why),
            (None, None) => missing.push(kind.file_name()),
        }
    }
    if missing.is_empty() {
        return if brought.is_empty() { Err("Nothing is missing any more".to_owned()) } else { Ok(brought) };
    }
    let none = format!("here is no {} at {}", missing.join(" and no "), place.display());
    Err(if brought.is_empty() { format!("T{none}") } else { format!("{} was copied in, but t{none}", brought.join(" and ")) })
}

/// The map of `kind` in `file`, when it is whole and serves all of `wanted`.
fn open(kind: ResourceKind, file: &Path, wanted: &[Uses]) -> Result<ResourceMap, String> {
    let folder = file.parent().unwrap_or(file).display().to_string();
    let name = kind.file_name();
    let bytes = hostfs::read(file).map_err(|e| format!("The {name} in {folder} could not be read: {e}"))?;
    let map = ResourceMap::parse(kind, bytes).map_err(|_| format!("The {name} in {folder} is not a whole one from Halo for Windows"))?;
    wanted.iter().try_for_each(|w| check(&map, &folder, w))?;
    Ok(map)
}

fn write_whole(to: &Path, bytes: &[u8]) -> Result<(), String> {
    let part = to.with_extension("map.part");
    let written = hostfs::write(&part, bytes).and_then(|()| hostfs::rename(&part, to));
    written.map_err(|e| {
        let _ = hostfs::remove_file(&part);
        let folder = to.parent().unwrap_or(to).display();
        match e.kind() {
            ErrorKind::StorageFull => format!("There is no room for it on the disk {folder} is on"),
            ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => format!("ick may not write in {folder}. Copy it there yourself, then try again"),
            _ => format!("It could not be copied into {folder}: {e}"),
        }
    })
}

#[cfg(test)]
#[path = "shared_maps_tests.rs"]
mod tests;
