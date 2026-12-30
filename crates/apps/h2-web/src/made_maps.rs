//! A map built for Studio in the browser (docs/apps/studio-web/web-editor.md,
//! "A map made here"): `starter_map`, as `h2studio` runs it, over a disc whose
//! maps are read where they lie. The page runs it in a worker of its own.
//!
//! A job works on Studio's files as they are under one folder, and what it
//! answers is which of them it changed. A map's own file, the first layer of
//! its package, is one of them, and stays with the page: it is made of the
//! visitor's game and goes nowhere else.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use editor_core::MapSource;
use hostfs::PathExt;
use serde::{Deserialize, Serialize};
use starter_map::disc::Folder;
use starter_map::placed::{self, Add, Change, Pack, Placements};
use starter_map::{Kind, Request, Template, progress};
use structure_pack::Recipe;
use structure_pack::pack::FOLDER as PACK;

/// What is asked of a job.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Ask {
    /// A new map called `title`. `replace` takes the place of a map of that
    /// name. `space` is the folder of its tags, which the page chooses.
    New { title: String, #[serde(default, skip_serializing_if = "Option::is_none")] space: Option<String>, kind: String, template: String, #[serde(default, skip_serializing_if = "Option::is_none")] modes: Option<Vec<starter_map::Mode>>, replace: bool },
    /// A multiplayer level built around one supplied mesh.
    Mesh { title: String, #[serde(default, skip_serializing_if = "Option::is_none")] space: Option<String>, file: String },
    /// The map `name` again, out of what its package keeps now.
    Again { name: String },
    /// The map `name` again, with exactly the structures of `placed` (a
    /// `Placements` as TOML) standing in it.
    Stand { name: String, placed: String, building: Option<Building> },
    /// The map `name` again, with rocks of other levels stood in its ground
    /// as well: `add` places them and `recipes` cut them out of the disc.
    Rocks { name: String, add: Vec<Add>, recipes: Vec<Recipe> },
}

/// A building that is stood for the first time: Studio has its shape, and the
/// pictures of its materials are found here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Building {
    /// What it is kept under (`starter_map::placed::building`).
    pub key: String,
    /// The levels that have its materials.
    pub levels: Vec<String>,
}

/// The files of a folder by their path in it, each part after a `/`.
pub type Files = BTreeMap<String, Vec<u8>>;

/// What a job made.
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    /// The map's name, which its package has too.
    pub name: String,
    /// What there is to say of it, a line each.
    pub notes: Vec<String>,
    /// The files that are new, or not as they were.
    pub files: Files,
    /// Those that are gone.
    pub gone: Vec<String>,
}

/// Every file under `folder`.
pub fn files_of(folder: &Path) -> io::Result<Files> {
    files_but(folder, None)
}

/// Every file under `folder` but for those of its folder `skipped`.
fn files_but(folder: &Path, skipped: Option<&str>) -> io::Result<Files> {
    fn walk(folder: &Path, named: &str, skipped: Option<&str>, out: &mut Files) -> io::Result<()> {
        for entry in hostfs::read_dir(folder)? {
            let entry = entry?;
            let name = format!("{named}{}", entry.file_name().to_string_lossy());
            if entry.file_type()?.is_dir() {
                if skipped != Some(name.as_str()) {
                    walk(&entry.path(), &format!("{name}/"), skipped, out)?;
                }
            } else {
                out.insert(name, hostfs::read(entry.path())?);
            }
        }
        Ok(())
    }
    let mut out = Files::new();
    if folder.fs_exists() {
        walk(folder, "", skipped, &mut out)?;
    }
    Ok(out)
}

/// Does `ask` on Studio's files in `data`, with the disc's maps in the folder
/// `maps`. `says` hears each step as it starts, how many are done and of how
/// many.
pub fn run(ask: &Ask, data: &Path, maps: &Path, says: impl Fn(&str, usize, usize) + 'static) -> Result<Made, String> {
    let read = |e: io::Error| format!("the files of the map do not read: {e}");
    // The page brings the structures the map uses. No build changes them.
    let before = files_but(data, Some(PACK)).map_err(read)?;
    let pack = data.join(PACK);
    if pack.fs_exists() {
        level_read::pack_levels::gather(&pack).map_err(|e| format!("the structures cut from your disc do not read: {e:#}"))?;
    }
    let disc = Folder(maps.to_owned());
    let written = progress::watched(says, || match ask {
        Ask::New { title, space, kind, template, modes, replace } => {
            let mut request = Request::new(title, Kind::parse(kind)?)?;
            request.space.clone_from(space);
            let mut starter = Template::named(template)?;
            if request.kind == Kind::Multiplayer && let Some(modes) = modes {
                starter.multiplayer.modes.clone_from(modes);
            }
            let built = starter_map::build::build_from(&starter, &request, &disc, None)?;
            starter_map::write(&built, data, *replace)
        }
        Ask::Mesh { title, space, file } => {
            let path = mesh_path(maps, file).map_err(starter_map::Error::Structure)?;
            let mesh = starter_map::Mesh::read(&path, Default::default()).map_err(|why| starter_map::Error::Structure(why.to_string()))?;
            let mut request = Request::new(title, Kind::Multiplayer)?;
            request.space.clone_from(space);
            let built = starter_map::build::build_from(&Template::named("empty")?, &request, &disc, Some(&mesh))?;
            starter_map::write(&built, data, false)
        }
        Ask::Again { name } => {
            let placed = starter_map::load_placed(&content::store::maps_dir(data).join(name), name)?;
            cut_lacking(data, maps, &placed)?;
            starter_map::build::rebuild_from(data, name, None, &disc)
        }
        Ask::Stand { name, placed, building } => {
            let placed = Placements::parse(placed).map_err(starter_map::Error::Structure)?;
            if let Some(building) = building {
                dress(building, data, maps)?;
            }
            cut_lacking(data, maps, &placed)?;
            starter_map::build::rebuild_from(data, name, Some(&placed), &disc)
        }
        Ask::Rocks { name, add, recipes } => {
            let mut placed = starter_map::load_placed(&content::store::maps_dir(data).join(name), name)?;
            cut_lacking(data, maps, &placed)?;
            cut_more(data, maps, recipes)?;
            let pack = Pack::open(data)?;
            placed.change(&pack.index, &Change { add: add.clone(), ..Change::default() }).map_err(starter_map::Error::Structure)?;
            starter_map::build::rebuild_from(data, name, Some(&placed), &disc)
        }
    });
    let written = written.map_err(|e| e.to_string())?;
    let mut files = files_but(data, Some(PACK)).map_err(read)?;
    let report = files.get(&format!("maps/{}/report.json", written.name));
    let notes = report.map_or_else(Vec::new, |bytes| notes_of(bytes));
    let gone = before.keys().filter(|path| !files.contains_key(*path)).cloned().collect();
    files.retain(|path, bytes| before.get(path) != Some(bytes));
    Ok(Made { name: written.name, notes, files, gone })
}

/// Cuts the structures that stand in a map and the pack is not handed: rocks,
/// which are no part of any level's own list. A building is no part of the
/// pack.
fn cut_lacking(data: &Path, maps: &Path, placed: &Placements) -> starter_map::Result<()> {
    let stands = |r: &&Recipe| placed.placed.iter().any(|p| p.key == r.key);
    let recipes: Vec<Recipe> = placed.recipes.iter().filter(stands).cloned().collect();
    cut_more(data, maps, &recipes)
}

fn cut_more(data: &Path, maps: &Path, recipes: &[Recipe]) -> starter_map::Result<()> {
    let source = MapSource::Folder(maps.to_owned());
    let cut = level_read::pack_levels::add(&source, &data.join(PACK), recipes);
    cut.map(drop).map_err(|e| starter_map::Error::Structure(format!("{e:#}")))
}

/// The picker supplies one named file, mounted alongside the base maps.
fn mesh_path(maps: &Path, file: &str) -> Result<std::path::PathBuf, String> {
    let path = Path::new(file);
    let supported = path.extension().is_some_and(|ext| {
        structure_import::EXTENSIONS.iter().any(|kind| ext.eq_ignore_ascii_case(kind))
    });
    if !supported || file.contains(['/', '\\']) {
        return Err("Choose one GLB, glTF or OBJ mesh".to_owned());
    }
    Ok(maps.join("meshes").join(path))
}

/// Gives `building` the picture of each of its materials that has none.
fn dress(building: &Building, data: &Path, maps: &Path) -> starter_map::Result<()> {
    let mut packed = placed::building(data, &building.key)?;
    let bare: Vec<&str> = packed.materials.iter().filter(|m| m.picture.is_none()).map(|m| m.shader.as_str()).collect();
    if bare.is_empty() {
        return Ok(());
    }
    let source = MapSource::Folder(maps.to_owned());
    let found = level_read::chunks::textures(&source, &building.levels, &data.join(placed::BUILDINGS), &bare);
    let found = found.map_err(|e| starter_map::Error::Structure(format!("{e:#}")))?;
    for look in &mut packed.materials {
        if let Some(drawn) = found.get(&look.shader) {
            (look.picture, look.cut_out) = (Some(drawn.file.clone()), drawn.cut_out);
        }
    }
    packed.summary.missing = packed.materials.iter().filter(|m| m.picture.is_none()).map(|m| m.shader.clone()).collect();
    placed::keep_building(data, &packed)
}

/// The map of package `name` in `data` whole, with what is saved in the
/// package on it.
pub fn whole(data: &Path, name: &str) -> Result<Vec<u8>, String> {
    starter_map::package_map(data, name).map_err(|e| e.to_string())
}

fn notes_of(report: &[u8]) -> Vec<String> {
    #[derive(Deserialize)]
    struct Report {
        #[serde(default)]
        notes: Vec<String>,
        imported: Option<Imported>,
    }
    #[derive(Deserialize)]
    struct Imported {
        #[serde(default)]
        problems: Vec<String>,
    }
    let Ok(mut report) = serde_json::from_slice::<Report>(report) else { return Vec::new() };
    if let Some(imported) = report.imported {
        for problem in imported.problems {
            if !report.notes.contains(&problem) {
                report.notes.push(problem);
            }
        }
    }
    report.notes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ask_is_read_as_the_page_writes_it() {
        let read = |text: &str| serde_json::from_str::<Ask>(text).expect("an ask");
        let new = Ask::New { title: "High Hill".into(), space: Some("high-hill-0123abcd".into()), kind: "multiplayer".into(), template: "ground".into(), modes: None, replace: false };
        assert_eq!(read(r#"{"new":{"title":"High Hill","space":"high-hill-0123abcd","kind":"multiplayer","template":"ground","replace":false}}"#), new);
        let mesh = Ask::Mesh { title: "Yard".into(), space: None, file: "Yard.GLB".into() };
        assert_eq!(read(r#"{"mesh":{"title":"Yard","file":"Yard.GLB"}}"#), mesh);
        assert_eq!(read(r#"{"again":{"name":"high_hill"}}"#), Ask::Again { name: "high_hill".into() });
        let stand = |building| Ask::Stand { name: "hill".into(), placed: String::new(), building };
        assert_eq!(read(r#"{"stand":{"name":"hill","placed":"","building":null}}"#), stand(None));
        let building = Building { key: "k".into(), levels: vec!["lockout".into()] };
        assert_eq!(read(r#"{"stand":{"name":"hill","placed":"","building":{"key":"k","levels":["lockout"]}}}"#), stand(Some(building)));
    }

    #[test]
    fn a_folder_s_files_are_named_by_their_path_in_it() {
        let dir = tempfile::tempdir().expect("a folder");
        assert_eq!(files_of(&dir.path().join("none")).expect("no folder has no files"), Files::new());
        std::fs::create_dir_all(dir.path().join("maps/hill")).expect("a folder");
        std::fs::write(dir.path().join("maps/hill/report.json"), "{}").expect("a file");
        std::fs::write(dir.path().join("one"), "1").expect("a file");
        std::fs::create_dir_all(dir.path().join(PACK)).expect("a folder");
        std::fs::write(dir.path().join(PACK).join("structures.h2s"), "x").expect("a file");
        assert_eq!(files_of(dir.path()).expect("they read").len(), 3);
        let named = files_but(dir.path(), Some(PACK)).expect("they read");
        let want = [("maps/hill/report.json".to_owned(), b"{}".to_vec()), ("one".to_owned(), b"1".to_vec())];
        assert_eq!(named, Files::from(want));
    }

    #[test]
    fn a_disc_without_the_base_makes_no_map_and_says_what_is_missing() {
        let dir = tempfile::tempdir().expect("a folder");
        let ask = Ask::New { title: "Hill".into(), space: None, kind: "multiplayer".into(), template: "courtyard".into(), modes: None, replace: false };
        let why = run(&ask, &dir.path().join("data"), &dir.path().join("maps"), |_, _, _| {}).expect_err("no disc");
        assert!(why.contains("coagulation"), "{why}");
    }

    #[test]
    fn a_mesh_build_reads_the_visitor_s_file_as_a_structure() {
        let dir = tempfile::tempdir().unwrap();
        let maps = dir.path();
        let data = maps.join("data");
        let file = "Yard.OBJ";
        assert_eq!(mesh_path(maps, file).unwrap(), maps.join("meshes").join(file));
        for bad in ["../Yard.glb", r"other\Yard.obj", "coagulation.map"] {
            assert!(mesh_path(maps, bad).is_err(), "{bad}");
        }
        let ask = Ask::Mesh { title: "Yard".into(), space: None, file: file.into() };
        std::fs::create_dir(maps.join("meshes")).unwrap();
        std::fs::write(maps.join("meshes").join(file), "v 0 0 0\nv 5 0 0\nv 0 0 5\nf 1 3 2\n").unwrap();
        let why = run(&ask, &data, maps, |_, _, _| {}).unwrap_err();
        assert!(why.contains("coagulation"), "{why}");
        assert!(!data.exists());
    }

    #[test]
    fn the_notes_of_a_report_are_its_own() {
        assert_eq!(notes_of(br#"{"notes":["ground: 4 by 4"],"kind":"multiplayer"}"#), ["ground: 4 by 4"]);
        assert!(notes_of(b"not a report").is_empty());
        assert_eq!(notes_of(br#"{"notes":["flat"],"imported":{"problems":["flat","missing material"]}}"#), ["flat", "missing material"]);
    }
}
