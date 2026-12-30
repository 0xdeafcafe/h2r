//! The person's maps, packages and saves: what is on a device beside what
//! this computer has, and any of it sent, removed or brought back.

use std::collections::BTreeMap;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use content::manifest::{MANIFEST_FILE, is_map_name, relative};
use device_link::client::Client;
use device_link::wire::{Has, Set};

use crate::board::{Beside, Item, Sort, Store};
use crate::content::{Hashes, Parcel, Piece, Told, send};
use crate::kept::{at, now, since_1970};

const SAVES: &str = "disk/Partition1/UDATA";
const NAME: &str = "SaveMeta.xbx";

fn set(sort: Sort) -> Set {
    match sort {
        Sort::Map => Set::Maps,
        Sort::Package => Set::Packages,
        Sort::Save => Set::Saves,
    }
}

fn folder(data: &Path, sort: Sort) -> PathBuf {
    match sort {
        Sort::Map => content::store::maps_dir(data),
        Sort::Package => data.join("packages"),
        Sort::Save => data.join(SAVES),
    }
}

/// How many folders deep a thing of its own is: a save has its title's
/// around it.
fn depth(sort: Sort) -> usize {
    match sort {
        Sort::Save => 2,
        Sort::Map | Sort::Package => 1,
    }
}

/// `4d530064/0123456789AB` of a file in it. A loose file is nobody's.
fn owner(path: &str, sort: Sort) -> Option<&str> {
    let (end, _) = path.match_indices('/').nth(depth(sort) - 1)?;
    let owner = &path[..end];
    let last = owner.rsplit('/').next()?;
    (!last.starts_with('.') && owner != content::CACHE_DIR).then_some(owner)
}

pub fn id(sort: Sort, name: &str) -> String {
    format!("{}/{name}", sort.key())
}

/// A thing's sort and its folder, out of its id.
pub fn of_id(id: &str) -> Option<(Sort, &str)> {
    let (sort, name) = id.split_once('/')?;
    let sort = Sort::ALL.into_iter().find(|s| s.key() == sort)?;
    let plain = !name.is_empty()
        && name
            .split('/')
            .all(|p| !p.is_empty() && !p.starts_with('.'));
    let one = name.split('/').count() == depth(sort);
    (plain && one && !name.contains('\\')).then_some((sort, name))
}

/// A thing on one side: its bytes, and when the newest of it was written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Side {
    bytes: u64,
    at: u64,
}

fn there(files: &[Has], sort: Sort) -> BTreeMap<String, Side> {
    let mut out: BTreeMap<String, Side> = BTreeMap::new();
    for file in files {
        if let Some(owner) = owner(&file.path, sort) {
            let side = out.entry(owner.to_owned()).or_default();
            side.bytes += file.size;
            side.at = side.at.max(file.at);
        }
    }
    out
}

fn here(data: &Path, sort: Sort) -> Vec<String> {
    let dirs = |dir: &Path| -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| !n.starts_with('.') && n != content::CACHE_DIR)
            .collect();
        names.sort();
        names
    };
    let root = folder(data, sort);
    let names = dirs(&root);
    if sort != Sort::Save {
        return names;
    }
    names
        .iter()
        .flat_map(|title| {
            dirs(&root.join(title))
                .into_iter()
                .map(move |name| format!("{title}/{name}"))
        })
        .collect()
}

/// The files of one thing here, as they go there. Of a map only those its
/// manifest names go, as every pack of it has.
fn pieces(hashes: &Hashes, data: &Path, sort: Sort, name: &str, told: Told) -> Result<Vec<Piece>> {
    let dir = folder(data, sort).join(name);
    if sort != Sort::Map {
        return hashes.folder_in(&dir, name, told);
    }
    let mut out = Vec::new();
    for file in map_files(&dir, name)?.0 {
        let path = dir.join(&file);
        ensure!(
            path.is_file(),
            "{name} has no {file}: save it as a map again"
        );
        out.push(hashes.file(&path, &format!("{name}/{file}"), told)?);
    }
    Ok(out)
}

/// The files a map package is made of, and the map it is played in place of.
fn map_files(dir: &Path, name: &str) -> Result<(Vec<String>, String)> {
    ensure!(
        is_map_name(name),
        "{name} is no name a device takes: letters, digits, _ and - only"
    );
    let text = fs::read_to_string(dir.join(MANIFEST_FILE))
        .with_context(|| format!("{name} is not saved as a map"))?;
    let manifest = content::Manifest::from_toml(&text)
        .map_err(|e| anyhow::anyhow!("{name}'s manifest does not read: {e}"))?;
    let mut files = vec![MANIFEST_FILE.to_owned()];
    for (file, _) in manifest.files() {
        ensure!(
            relative(file).is_ok(),
            "{name} names {file}, which is not in it"
        );
        files.push(file.to_owned());
    }
    Ok((files, content::package::level_key(&manifest.base.map)))
}

/// The newest baked light of each part of `map` here.
fn lightmaps(data: &Path, map: &str) -> Vec<(PathBuf, String)> {
    let root = data.join("lightmaps");
    let mut out = Vec::new();
    for entry in fs::read_dir(&root).into_iter().flatten().flatten() {
        let Ok(folder) = entry.file_name().into_string() else {
            continue;
        };
        let part = folder
            .strip_prefix(map)
            .and_then(|f| f.strip_prefix("-bsp"))
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if !part {
            continue;
        }
        let newest = fs::read_dir(entry.path())
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "h2lm"))
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
            .max();
        if let Some((_, path)) = newest
            && let Some(file) = path.file_name().and_then(|n| n.to_str())
        {
            let name = format!("{folder}/{file}");
            out.push((path, name));
        }
    }
    out.sort();
    out
}

/// The `Name` a save was given, as the game's own list has it.
fn save_name(meta: &[u8]) -> Option<String> {
    let units: Vec<u16> = meta
        .get(2..)?
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let text = String::from_utf16_lossy(&units);
    let name = text.lines().find_map(|l| l.strip_prefix("Name="))?;
    let name = name.trim_end_matches('\0').trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// What is on the device, and what is only here.
pub fn read(client: &mut Client, hashes: &Hashes, data: &Path, told: Told) -> Result<Store> {
    let status = client.status()?;
    let mut items = Vec::new();
    for sort in Sort::ALL {
        let on = there(&client.files(set(sort))?, sort);
        let mine = here(data, sort);
        for (name, side) in &on {
            let mut newest = side.at;
            let beside = if mine.contains(name) {
                match pieces(hashes, data, sort, name, told) {
                    Ok(pieces) => {
                        let wants: Vec<_> = pieces.iter().map(|p| p.want.clone()).collect();
                        let lacks = client.plan(set(sort), &wants)?.0;
                        let written = written(&folder(data, sort).join(name));
                        if lacks.is_empty() {
                            Beside::Same
                        } else if sort == Sort::Save && side.at > written {
                            Beside::Ahead
                        } else {
                            newest = written;
                            Beside::Behind
                        }
                    }
                    // One here that can't go is nothing to compare with.
                    Err(_) => Beside::There,
                }
            } else {
                Beside::There
            };
            let words = match sort {
                Sort::Save => {
                    let mut meta = Vec::new();
                    let _ = client.get(Set::Saves, &format!("{name}/{NAME}"), &mut meta);
                    save_name(&meta)
                }
                _ => None,
            };
            items.push(Item {
                id: id(sort, name),
                sort,
                name: words.unwrap_or_else(|| name.clone()),
                bytes: side.bytes,
                at: at(newest),
                beside,
                moves: false,
                off: None,
            });
        }
        for name in mine.iter().filter(|n| !on.contains_key(*n)) {
            items.push(only_here(data, sort, name));
        }
    }
    let known = status.whole > 0;
    Ok(Store {
        items,
        free: known.then_some(status.free),
        whole: known.then_some(status.whole),
        reads: false,
        trouble: None,
    })
}

fn only_here(data: &Path, sort: Sort, name: &str) -> Item {
    let dir = folder(data, sort).join(name);
    let off = match sort {
        Sort::Map => map_files(&dir, name).err().map(|e| format!("{e:#}")),
        _ => None,
    };
    let words = match sort {
        Sort::Save => fs::read(dir.join(NAME)).ok().and_then(|m| save_name(&m)),
        _ => None,
    };
    Item {
        id: id(sort, name),
        sort,
        name: words.unwrap_or_else(|| name.to_owned()),
        bytes: size(&dir),
        at: at(written(&dir)),
        beside: Beside::Here,
        moves: false,
        off,
    }
}

fn each(dir: &Path, does: &mut dyn FnMut(&fs::Metadata)) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        match entry.metadata() {
            Ok(meta) if meta.is_dir() => each(&entry.path(), does),
            Ok(meta) if meta.is_file() => does(&meta),
            _ => {}
        }
    }
}

fn size(dir: &Path) -> u64 {
    let mut all = 0;
    each(dir, &mut |m| all += m.len());
    all
}

/// When the newest file under `dir` was written.
fn written(dir: &Path) -> u64 {
    let mut newest = 0;
    each(dir, &mut |m| {
        newest = newest.max(m.modified().map_or(0, since_1970));
    });
    newest
}

/// Puts these there. A map brings its baked light.
pub fn give(
    client: &mut Client,
    hashes: &Hashes,
    data: &Path,
    ids: &[String],
    told: Told,
) -> Result<()> {
    let mut parcels: BTreeMap<Set, Vec<Piece>> = BTreeMap::new();
    for id in ids {
        let (sort, name) = of_id(id).with_context(|| format!("{id} is not a thing to send"))?;
        let new = pieces(hashes, data, sort, name, told)?;
        ensure!(!new.is_empty(), "{name} is not on this computer");
        parcels.entry(set(sort)).or_default().extend(new);
        if sort == Sort::Map {
            let (_, map) = map_files(&folder(data, sort).join(name), name)?;
            for (path, name) in lightmaps(data, &map) {
                let piece = hashes.file(&path, &name, told)?;
                let light = parcels.entry(Set::Lightmaps).or_default();
                // Two packages of one map share it.
                if !light.contains(&piece) {
                    light.push(piece);
                }
            }
        }
    }
    let parcels: Vec<Parcel> = parcels
        .into_iter()
        .map(|(set, pieces)| Parcel::new(set, pieces, false))
        .collect();
    send(client, &parcels, told).map(|_| ())
}

pub fn remove(client: &mut Client, ids: &[String]) -> Result<()> {
    for sort in Sort::ALL {
        let names: Vec<String> = ids
            .iter()
            .filter_map(|id| of_id(id))
            .filter(|(s, _)| *s == sort)
            .map(|(_, name)| name.to_owned())
            .collect();
        if !names.is_empty() {
            client.remove(set(sort), names)?;
        }
    }
    Ok(())
}

/// Copies these saves here. One that is here already is kept beside, in
/// `saves-before`, where the game does not list it.
pub fn bring(client: &mut Client, data: &Path, ids: &[String]) -> Result<()> {
    for id in ids {
        let Some((Sort::Save, name)) = of_id(id) else {
            bail!("only saves are brought back");
        };
        let files = client.files(Set::Saves)?;
        let mine: Vec<&Has> = files
            .iter()
            .filter(|f| owner(&f.path, Sort::Save) == Some(name))
            .collect();
        ensure!(!mine.is_empty(), "that save is not on the device any more");
        let root = folder(data, Sort::Save);
        let to = root.join(name);
        let new = data.join("saves-before").join(format!("coming-{}", now()));
        for file in mine {
            // The device names the files; none may leave the save's folder.
            let inside = relative(&file.path[name.len() + 1..])
                .map_err(|e| anyhow::anyhow!("a file named {}: {e}", file.path))?;
            let mut bytes = Cursor::new(Vec::new());
            client.get(Set::Saves, &file.path, &mut bytes)?;
            let path = new.join(inside);
            fs::create_dir_all(path.parent().context("a file with no folder")?)?;
            fs::write(path, bytes.into_inner())?;
        }
        if to.exists() {
            let aside = data.join("saves-before").join(format!("{name}-{}", now()));
            fs::create_dir_all(aside.parent().context("a save with no folder")?)?;
            fs::rename(&to, &aside)?;
        }
        fs::create_dir_all(to.parent().context("a save with no folder")?)?;
        fs::rename(&new, &to)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::temp::Temp;

    #[test]
    fn a_thing_is_a_folder_and_its_id_says_which() {
        assert_eq!(owner("night/manifest.toml", Sort::Map), Some("night"));
        assert_eq!(owner("cache/x", Sort::Map), None);
        assert_eq!(owner("loose.map", Sort::Map), None);
        assert_eq!(owner("4d53/AB/profile", Sort::Save), Some("4d53/AB"));
        assert_eq!(owner("4d53/title.xbx", Sort::Save), None);
        assert_eq!(of_id("save/4d53/AB"), Some((Sort::Save, "4d53/AB")));
        assert_eq!(of_id("map/night"), Some((Sort::Map, "night")));
        for no in [
            "map/../x",
            "map/a/b",
            "save/one",
            "map/",
            "film/x",
            "map/..",
            "save/a/.b",
        ] {
            assert_eq!(of_id(no), None, "{no}");
        }
    }

    #[test]
    fn a_save_is_called_what_the_player_called_it() {
        let meta: Vec<u8> = "\u{feff}Name=Outskirts\r\nNoCopy=1\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(save_name(&meta).as_deref(), Some("Outskirts"));
        assert_eq!(save_name(b"x"), None);
    }

    #[test]
    fn what_can_not_go_says_why() {
        let temp = Temp::new("items-off");
        fs::create_dir_all(temp.0.join("maps/loose")).unwrap();
        fs::create_dir_all(temp.0.join("maps/cache")).unwrap();
        assert_eq!(here(&temp.0, Sort::Map), ["loose"]);
        let item = only_here(&temp.0, Sort::Map, "loose");
        assert!(item.off.unwrap().contains("not saved as a map"));
    }

    #[test]
    fn only_the_newest_light_of_that_map_goes() {
        let temp = Temp::new("items-light");
        for file in [
            "court-bsp0/a.h2lm",
            "court-bsp0/note.txt",
            "courtyard-bsp0/b.h2lm",
            "court-bspx/c.h2lm",
        ] {
            let path = temp.0.join("lightmaps").join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"x").unwrap();
        }
        let all: Vec<String> = lightmaps(&temp.0, "court")
            .into_iter()
            .map(|l| l.1)
            .collect();
        assert_eq!(all, ["court-bsp0/a.h2lm"]);
    }
}
