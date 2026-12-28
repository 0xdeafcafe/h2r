//! The built-in Firefight kits made over the visitor's disc for the game in
//! the browser (docs/apps/web-runtime/web-forge.md, "Firefight"): what the
//! game asks (`web_runtime::firefight`), done in a worker of the page's. The
//! build is the desktop's, `firefight_kit::builtin::ensure_some`; the ships,
//! the pod and the Elite's rows it reads out of the tag tree come from the
//! two levels that have them, extracted here and forgotten with the worker.

use std::path::{Path, PathBuf};

use content::manifest::MANIFEST_FILE;
use firefight_kit::builtin::{self, DiscMaps, SHIP_DONORS};
use hostfs::PathExt as _;
use serde::Serialize;
use tag_repo_build::drive::{MapInfo, Run, SHARED_CACHES, extract};
use tag_repo_build::extract::file_hash;
use tags::repo::TagRepo;
use tags::repo::store::MapSet;

use crate::forge_maps::{Part, find};

/// One built kit: its package's files, their bytes one after another in the
/// binary result, and the stamp that says it is current.
#[derive(Debug, PartialEq, Serialize)]
pub struct Kit {
    pub map: String,
    pub stamp: String,
    pub files: Vec<Part>,
}

/// The kits built, and a line for each that could not be.
#[derive(Debug, Default, PartialEq)]
pub struct Made {
    pub kits: Vec<Kit>,
    pub failures: Vec<String>,
    pub bytes: Vec<u8>,
}

/// The disc's maps in a folder, by name in any letters.
struct Folder<'a>(&'a Path);

impl DiscMaps for Folder<'_> {
    fn read_map(&self, name: &str) -> anyhow::Result<Vec<u8>> {
        let path = find(self.0, name).ok_or_else(|| anyhow::anyhow!("the disc has no {name}.map"))?;
        Ok(hostfs::read(path)?)
    }
}

/// The kits of `wanted` from the disc's maps in `maps`, built in the empty
/// folder `out`. `says` hears what is under way.
pub fn run(wanted: &[String], maps: &Path, out: &Path, says: &dyn Fn(&str, usize, usize)) -> Made {
    let tree = out.join("tags");
    let built = out.join("maps");
    says("Reading the campaign's ships", 0, 1);
    if let Err(why) = donors(maps, &tree) {
        // Every kit needs them, so there is one reason and no kit.
        return Made { failures: vec![why], ..Made::default() };
    }
    let reports = builtin::ensure_some(wanted, &Folder(maps), &tree, &built, &|map, at, of| {
        says(&format!("Making the {map} kit"), at, of);
    });
    let mut made = Made::default();
    for report in reports {
        if let Some(line) = report.line() {
            made.failures.push(line);
            continue;
        }
        match take(&report.map, &built, &mut made.bytes) {
            Ok(kit) => made.kits.push(kit),
            Err(why) => made.failures.push(format!("{}: {why}", report.map)),
        }
    }
    made
}

/// The kit of `map` in `built`, its files' bytes put after `bytes`.
fn take(map: &str, built: &Path, bytes: &mut Vec<u8>) -> std::io::Result<Kit> {
    let stamp = hostfs::read_to_string(builtin::stamp_path(built, map))?;
    let dir = built.join(builtin::package_dir(map));
    let mut names: Vec<String> = hostfs::read_dir(&dir)?
        .flatten()
        .filter(|e| e.path().fs_is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort_by_key(|name| (name != MANIFEST_FILE, name.clone()));
    let mut files = Vec::with_capacity(names.len());
    for name in names {
        let one = hostfs::read(dir.join(&name))?;
        files.push(Part { name, len: one.len() });
        bytes.extend_from_slice(&one);
    }
    Ok(Kit { map: map.to_owned(), stamp, files })
}

/// Puts the tags of the levels a kit copies from ([`SHIP_DONORS`], the first
/// of them the Elite's) in a tag tree at `tree`.
fn donors(maps: &Path, tree: &Path) -> Result<(), String> {
    extract_levels(maps, tree, &SHIP_DONORS.map(str::to_owned)).map_err(|e| format!("the campaign's ships were not read: {e}"))
}

/// Puts the tags of `levels` in a tag tree at `tree`, as `h2 tags extract`
/// does.
pub(crate) fn extract_levels(maps: &Path, tree: &Path, levels: &[String]) -> tags::repo::Result<()> {
    let at = |stem: &str| -> tags::repo::Result<PathBuf> {
        find(maps, stem).ok_or_else(|| tags::repo::Error::Invalid(format!("the disc has no {stem}.map")))
    };
    let mut infos = Vec::new();
    for stem in SHARED_CACHES.into_iter().chain(levels.iter().map(String::as_str)) {
        let hash = file_hash(hostfs::File::open(at(stem)?)?)?;
        infos.push(MapInfo { stem: stem.to_owned(), set: MapSet::Disc, hash });
    }
    let mut repo = TagRepo::create(tree)?;
    let mut open = |stem: &str| -> tags::repo::Result<map::Map<hostfs::File>> {
        Ok(map::Map::from_reader(hostfs::File::open(at(stem)?)?)?)
    };
    let run = Run { wanted: Some(levels), ..Run::default() };
    extract(&mut repo, &infos, run, &mut open, &mut |_| {}, &mut |_, _| {})?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disc_without_the_ships_level_makes_no_kit_and_says_which() {
        let maps = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let made = run(&["lockout".into()], maps.path(), out.path(), &|_, _, _| {});
        assert_eq!(made.failures, ["the campaign's ships were not read: the disc has no mainmenu.map"]);
        assert!(made.kits.is_empty() && made.bytes.is_empty());
    }

    #[test]
    fn a_kit_is_its_files_with_the_manifest_first_and_its_stamp() {
        let built = tempfile::tempdir().unwrap();
        let dir = built.path().join("firefight-lockout");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(MANIFEST_FILE), "name").unwrap();
        std::fs::write(dir.join("kit-00.ppf"), "patch").unwrap();
        assert!(take("lockout", built.path(), &mut Vec::new()).is_err(), "no stamp: the build stopped part way");
        std::fs::write(built.path().join(".firefight-kit-lockout.stamp"), "stamp").unwrap();
        let mut bytes = b"before".to_vec();
        let kit = take("lockout", built.path(), &mut bytes).unwrap();
        let part = |name: &str, len| Part { name: name.into(), len };
        assert_eq!(kit, Kit { map: "lockout".into(), stamp: "stamp".into(), files: vec![part(MANIFEST_FILE, 4), part("kit-00.ppf", 5)] });
        assert_eq!(bytes, b"beforenamepatch");
    }
}
