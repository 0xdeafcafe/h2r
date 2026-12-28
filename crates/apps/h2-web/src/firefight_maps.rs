//! The built-in Firefight kits made over the visitor's disc for the game in
//! the browser (docs/apps/web-runtime/web-forge.md, "Firefight"): what the
//! game asks (`web_runtime::firefight`), done in a worker of the page's. The
//! build is the desktop's, `firefight_kit::builtin::ensure_some`; the ships,
//! the pod and the Elite's rows it reads out of the tag tree come from the
//! two levels that have them, extracted here and forgotten with the worker.
//!
//! A Map Pack map is no built-in: its kit is the one `h2 firefight kit MAP`
//! makes, with the generator's bases and drops ([`PackKits`]).

use std::path::{Path, PathBuf};

use content::manifest::MANIFEST_FILE;
use firefight_kit::builtin::{self, DiscMaps, HOVER_MAPS, SHIP_DONORS};
use firefight_kit::ship::HoverSurvey;
use firefight_kit::{Classes, Config, EliteRows, KIT_VERSION, Mode};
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
    let (own, pack): (Vec<String>, Vec<String>) = wanted.iter().cloned().partition(|map| !content::map_pack::is_map(map));
    let reports = builtin::ensure_some(&own, &Folder(maps), &tree, &built, &|map, at, _| {
        says(&format!("Making the {map} kit"), at, wanted.len());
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
    let mut kits = None;
    for (at, map) in pack.iter().enumerate() {
        let title = content::map_pack::title(map).unwrap_or(map);
        says(&format!("Making the {title} kit"), own.len() + at, wanted.len());
        let kits = kits.get_or_insert_with(|| PackKits::read(maps, &tree));
        let kit = kits.as_ref().map_err(|why| anyhow::anyhow!("{why}"))
            .and_then(|kits| kits.build(map, &built))
            .and_then(|()| Ok(take(map, &built, &mut made.bytes)?));
        match kit {
            Ok(kit) => made.kits.push(kit),
            Err(why) => made.failures.push(builtin::refusal_line(title, &why)),
        }
    }
    made
}

/// What the kits of the Map Pack's maps share: what the built-in kits are
/// given by `ensure_some`, which takes no other map.
struct PackKits<'a> {
    maps: Folder<'a>,
    tree: &'a Path,
    elite: EliteRows,
    /// How high the campaign holds the ships.
    hovers: &'static HoverSurvey,
}

impl<'a> PackKits<'a> {
    fn read(maps: &'a Path, tree: &'a Path) -> Result<Self, String> {
        let elite = EliteRows::from_tree(tree)?;
        let maps = Folder(maps);
        let mut hovers = HoverSurvey::default();
        for name in HOVER_MAPS {
            let Ok(bytes) = maps.read_map(name) else { continue };
            let Ok(mut map) = map::Map::from_reader(std::io::Cursor::new(bytes)) else { continue };
            // A level that does not read adds no sample, as on the desktop.
            let _ = hovers.add_map(name, &mut map);
        }
        // Read once, and the worker ends with the kits.
        Ok(Self { maps, tree, elite, hovers: Box::leak(Box::new(hovers)) })
    }

    /// The kit of `map` in the maps folder `built`, with its stamp.
    fn build(&self, map: &str, built: &Path) -> anyhow::Result<()> {
        let base = self.maps.read_map(map)?;
        let classes = Classes { tree: self.tree, donors: SHIP_DONORS.to_vec(), specs: Vec::new(), cut_to_fit: false };
        let config = Config { ship_hovers: Some(self.hovers), ..Config::default() };
        let folder = builtin::package_dir(map);
        firefight_kit::build_package_with(&base, map, Mode::Kit, &config, Some(&classes), &self.elite, built, &folder, true)?;
        Ok(hostfs::write(builtin::stamp_path(built, map), pack_stamp())?)
    }
}

/// The stamp of a kit with no layout of ours and with the ships, which is
/// current while `builtin::pending_with` says so.
fn pack_stamp() -> String {
    format!("firefight kit {KIT_VERSION} layout {:016x} variant ships\n", 0)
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
    fn a_map_pack_kits_stamp_is_the_one_the_game_looks_for() {
        let built = tempfile::tempdir().unwrap();
        let target = builtin::Target { map: "turf", config: Config::default(), layout_hash: 0 };
        assert_eq!(builtin::pending_with(&[target], built.path()), ["turf"]);
        let dir = built.path().join(builtin::package_dir("turf"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(MANIFEST_FILE), "name").unwrap();
        std::fs::write(builtin::stamp_path(built.path(), "turf"), pack_stamp()).unwrap();
        assert!(builtin::pending_with(&[target], built.path()).is_empty());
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
