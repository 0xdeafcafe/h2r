//! The maps made here (docs/apps/studio-web/web-editor.md, "A map made
//! here"), as Studio's files have them: a package each, as `h2studio` keeps
//! one, but for its first layer, the map itself. That is tens of megabytes
//! made of the visitor's own game, and stays with the page
//! (`web/src/halo2/studio/madeMaps.ts`), which is told it by the sum the
//! package names it by.

use std::io;
use std::path::Path;

use content::Manifest;
use content::manifest::MANIFEST_FILE;
use hostfs::portable as fs;
use serde::Deserialize;

use super::files::data_file;
use super::kept::walk;

/// The folder of the packages.
const MAPS: &str = "/data/maps";
/// The structures the visitor stood in them, which a build reads again
/// (`starter_map::placed::BUILDINGS`).
const BUILDINGS: &str = "/data/studio/buildings";
/// The maps that others took the place of (`starter_map::replaced`).
const REPLACED: &str = "/data/studio/replaced-maps";
/// What a build says of its map, beside the manifest.
const REPORT: &str = "report.json";

/// A map made here, as Home lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    /// Its package's folder, and what the map itself is called.
    pub name: String,
    pub title: String,
    /// `multiplayer` or `campaign`.
    pub kind: String,
}

/// The files of a map's package, to be opened or built again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Own {
    pub name: String,
    /// The SHA-256 of the map, which the page has.
    pub layer: String,
    /// Those of the maps it took the place of, which the page keeps too.
    pub kept: Vec<String>,
    pub files: Vec<(String, Vec<u8>)>,
}

/// What a build changed of Studio's files.
#[derive(Debug, Default)]
pub struct Built {
    pub name: String,
    /// What there is to say of the map, a line each.
    pub notes: Vec<String>,
    pub files: Vec<(String, Vec<u8>)>,
    pub gone: Vec<String>,
    /// Why the browser does not have the map for the next visit.
    pub unkept: Option<String>,
}

/// Where a map made here is opened from: no disc has a path like it.
pub fn path_of(name: &str) -> String {
    format!("{MAPS}/{name}/{name}.map")
}

/// The map made here that `path` is of.
pub fn name_of(path: &str) -> Option<&str> {
    let (name, _) = path.strip_prefix(MAPS)?.strip_prefix('/')?.split_once('/')?;
    (path_of(name) == path).then_some(name)
}

fn folder(name: &str) -> String {
    format!("{MAPS}/{name}")
}

/// Whether a map of this name was made here.
pub fn is_there(name: &str) -> bool {
    fs::exists(format!("{}/{MANIFEST_FILE}", folder(name))).unwrap_or(false)
}

fn manifest(name: &str) -> Result<Manifest, String> {
    let text = fs::read_to_string(format!("{}/{MANIFEST_FILE}", folder(name))).map_err(|e| format!("the map {name} does not read: {e}"))?;
    Manifest::from_toml(&text).map_err(|e| format!("the map {name} does not read: {e}"))
}

/// Every map made here, by title.
pub fn list() -> Vec<Made> {
    #[derive(Deserialize)]
    struct Report {
        kind: String,
    }
    let folders = fs::read_dir(MAPS).into_iter().flatten().flatten();
    let mut all: Vec<Made> = folders
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let title = manifest(&name).ok()?.package.name;
            let report = fs::read(format!("{}/{REPORT}", folder(&name))).ok()?;
            let kind = serde_json::from_slice::<Report>(&report).ok()?.kind;
            Some(Made { name, title, kind })
        })
        .collect();
    all.sort_by_key(|made| made.title.to_lowercase());
    all
}

/// The package of the map `name`, and with `to_build` what a build reads
/// beside it.
pub fn own(name: &str, to_build: bool) -> Result<Own, String> {
    let layers = manifest(name)?.patches;
    let layer = layers.first().ok_or_else(|| format!("the package of {name} names no map"))?.sha256.to_string();
    let mut files = Vec::new();
    let mut take = |folder: &str| walk(Path::new(folder), &mut files).map_err(|e| format!("the map {name} does not read: {e}"));
    take(&folder(name))?;
    if to_build && fs::exists(BUILDINGS).unwrap_or(false) {
        take(BUILDINGS)?;
    }
    Ok(Own { name: name.to_owned(), layer, kept: kept_layers(name), files })
}

/// Puts what a build changed in Studio's files. One that is written is
/// written whole.
pub fn put(built: &Built) -> io::Result<()> {
    if let Some(path) = built.files.iter().map(|(path, _)| path).chain(&built.gone).find(|path| !data_file(path)) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{path} is not one of Studio's files")));
    }
    for (path, bytes) in &built.files {
        if let Some(folder) = Path::new(path).parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(path, bytes)?;
    }
    for path in &built.gone {
        if fs::exists(path)? {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

/// The maps that others called `name` took the place of and that can be
/// brought back (`starter_map::replaced`), each by its SHA-256.
pub fn kept_layers(name: &str) -> Vec<String> {
    let folders = fs::read_dir(format!("{REPLACED}/{name}")).into_iter().flatten().flatten();
    let mut all: Vec<String> = folders
        .filter_map(|entry| {
            let text = fs::read_to_string(entry.path().join("maps").join(name).join(MANIFEST_FILE)).ok()?;
            Some(Manifest::from_toml(&text).ok()?.patches.first()?.sha256.to_string())
        })
        .collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// Deletes the package of the map `name`.
pub fn delete(name: &str) -> io::Result<()> {
    fs::remove_dir_all(folder(name))
}

#[cfg(test)]
mod tests {
    use super::super::files::Files;
    use super::*;

    const HILL: &str = "[package]\nformat = 1\nname = \"High Hill\"\ntool = \"studio\"\n\n[base]\nmap = \"high_hill\"\nderived = true\n\n[[patch]]\nfile = \"high_hill.map\"\nsha256 = \"0101010101010101010101010101010101010101010101010101010101010101\"\n";

    fn hill() -> Built {
        let file = |path: &str, text: &str| (format!("/data/maps/high_hill/{path}"), text.as_bytes().to_vec());
        let files = vec![file(MANIFEST_FILE, HILL), file(REPORT, r#"{"kind":"multiplayer","title":"High Hill"}"#), file("sources/high_hill/ground.json", "{}")];
        Built { name: "high_hill".into(), files, ..Built::default() }
    }

    #[test]
    fn a_path_is_a_made_map_s_or_the_disc_s() {
        assert_eq!(name_of(&path_of("high_hill")), Some("high_hill"));
        for path in ["/maps/zanzibar.map", "maps/high_hill/high_hill.map", "/data/maps/high_hill/other.map", "/data/maps/high_hill.map"] {
            assert_eq!(name_of(path), None, "{path}");
        }
    }

    #[test]
    fn a_build_s_files_are_a_map_that_is_listed_opened_and_deleted() {
        Files::new().in_written(|| {
            assert!(list().is_empty() && !is_there("high_hill"));
            put(&hill()).unwrap();
            assert_eq!(list(), [Made { name: "high_hill".into(), title: "High Hill".into(), kind: "multiplayer".into() }]);
            fs::create_dir_all(BUILDINGS).unwrap();
            fs::write(format!("{BUILDINGS}/tower.bin"), "tower").unwrap();
            let own_of = |to_build| own("high_hill", to_build).unwrap();
            assert_eq!((own_of(false).layer, own_of(false).files.len()), ("01".repeat(32), 3));
            assert_eq!(own_of(true).files.len(), 4, "a build reads the structures stood in it");
            put(&Built { gone: vec!["/data/maps/high_hill/sources/high_hill/ground.json".into()], ..Built::default() }).unwrap();
            assert_eq!(own_of(false).files.len(), 2);
            delete("high_hill").unwrap();
            assert!(list().is_empty() && own("high_hill", false).is_err());
        });
    }

    #[test]
    fn the_maps_another_took_the_place_of_are_named_with_it() {
        Files::new().in_written(|| {
            put(&hill()).unwrap();
            assert!(own("high_hill", false).unwrap().kept.is_empty());
            let aside = format!("{REPLACED}/high_hill/1/maps");
            fs::create_dir_all(&aside).unwrap();
            fs::rename(folder("high_hill"), format!("{aside}/high_hill")).unwrap();
            assert_eq!(kept_layers("high_hill"), ["01".repeat(32)]);
            assert!(kept_layers("hill").is_empty());
            put(&hill()).unwrap();
            assert_eq!(own("high_hill", false).unwrap().kept, ["01".repeat(32)]);
        });
    }

    #[test]
    fn a_build_writes_nothing_outside_studio_s_files() {
        Files::new().in_written(|| {
            for path in ["/maps/a.map", "/database", "/data/../maps/a.map"] {
                let built = Built { files: vec![(path.into(), b"x".to_vec())], ..hill() };
                assert!(put(&built).is_err(), "{path}");
            }
            assert!(!is_there("high_hill"));
        });
    }
}
