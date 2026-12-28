use std::collections::BTreeMap;

use content::package::{Kind, Maps};

use super::*;
use crate::app::light_bake::gate::studio_map;
use crate::app::map_cards_tests::Temp;
use crate::app::string_drafts::DraftKey;

const SCENARIO: &str = r"levels\yard\yard";
const REPORT: &str = r#"{"kind":"multiplayer","scenario":"levels\\yard\\yard"}"#;

fn put(data: &Path, rel: impl AsRef<Path>, text: &str) {
    let at = data.join(rel);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, text).unwrap();
}

/// The files of the data directory that are of the yard, or of a package, by
/// their paths. A package's journal says what was done to it, and stays.
fn files(data: &Path) -> BTreeMap<PathBuf, String> {
    fn walk(root: &Path, at: &Path, out: &mut BTreeMap<PathBuf, String>) {
        for e in std::fs::read_dir(at).into_iter().flatten().flatten() {
            let path = e.path();
            if path.is_dir() {
                walk(root, &path, out);
                continue;
            }
            let rel = path.strip_prefix(root).unwrap().to_path_buf();
            out.insert(rel, String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned());
        }
    }
    let mut out = BTreeMap::new();
    for folder in ["maps", "lightmaps", "light-sets", "drafts", "studio/map-text"] {
        walk(data, &data.join(folder), &mut out);
    }
    for file in ["package.toml", "yard.yaml", "snow.yaml"] {
        if let Ok(text) = std::fs::read_to_string(data.join("packages/mine").join(file)) {
            out.insert(PathBuf::from(file), text);
        }
    }
    out
}

/// The map Yard with one of each thing a map can have, open, and the Yard it
/// took the place of, which had none.
fn yard(name: &str) -> (Temp, App) {
    let t = Temp::new(name);
    let data = t.0.join("data");
    studio_map(&data, "yard");
    put(&data, "maps/yard/report.json", REPORT);
    for file in ["ruin.building.yaml", "placed.toml", "terrain.json", "sky.json", "water.json", "fog.toml", "plan.yaml"] {
        put(&data, format!("maps/yard/sources/yard/{file}"), file);
    }
    put(&data, "lightmaps/yard-bsp0/a.h2lm", "baked");
    put(&data, "light-sets/yard.json", "{}");
    put(&data, "drafts/yard.yaml", "unsaved");
    put(&data, map_text::file_of_made("yard", SCENARIO), "[]");
    package_doc::new(&data, "mine", "Mine").unwrap();
    for (file, map) in [("yard.yaml", "yard"), ("snow.yaml", "snow")] {
        let maps = Maps::Names(vec![map.to_owned()]);
        package_doc::put_item_file(&data, "mine", Kind::Edits, file, maps, "[]\n").unwrap();
    }

    let before = replaced::folder(&data, "yard", 1);
    studio_map(&before, "yard");
    put(&before, "maps/yard/report.json", REPORT);

    let mut app = App::new();
    app.set_data_root(data);
    app.open_package_for_test("yard");
    app.set_loaded_map("yard");
    (t, app)
}

#[test]
fn a_map_in_place_of_another_starts_afresh_and_the_other_comes_back() {
    let (t, mut app) = yard("replaced-map");
    let data = t.0.join("data");
    let had = files(&data);
    app.pairing.environment.map = Some("yard".into());
    app.plan.map = Some("yard".into());
    assert_eq!(app.bring_back_off(), None);

    let back = app.bring_back_map("yard", None).ok().unwrap();
    assert_eq!((back.map.id, back.replaced, back.left.len()), (1, Some(2), 0));
    let now = files(&data);
    let names: Vec<&Path> = now.keys().map(PathBuf::as_path).collect();
    let bare = ["maps/yard/manifest.toml", "maps/yard/report.json", "maps/yard/yard.map", "package.toml", "snow.yaml"].map(Path::new);
    assert_eq!(names, bare, "none of what the other had");
    let manifest = &now[Path::new("package.toml")];
    assert!(!manifest.contains("yard.yaml") && manifest.contains("snow.yaml"));
    assert!(app.plan.map.is_none(), "nor of what was held of it");
    assert_eq!(replaced::list(&data, "yard").iter().map(|r| r.id).collect::<Vec<_>>(), [2]);

    // The other way round: the two swap.
    app.wait_loads();
    let back = app.bring_back_map("yard", Some(2)).ok().unwrap();
    assert_eq!((back.replaced, back.left.len()), (Some(3), 0));
    let sorted = |mut all: BTreeMap<PathBuf, String>| {
        // The item is last now.
        let mut lines: Vec<String> = all.remove(Path::new("package.toml")).unwrap().lines().map(str::to_owned).collect();
        lines.sort();
        (all, lines)
    };
    assert_eq!(sorted(files(&data)), sorted(had));
}

#[test]
fn a_map_with_unsaved_edits_stays() {
    let (t, mut app) = yard("replaced-map-unsaved");
    let data = t.0.join("data");
    let had = files(&data);
    let key = DraftKey { map: "yard".into(), language: "English".into(), id: "x".into(), package: String::new() };
    app.string_drafts.set(key, "words".into());
    let Err(Refused(why)) = app.bring_back_map("yard", None) else { panic!("its edits would be lost") };
    assert!(why.starts_with("yard has unsaved edits (") && why.contains("1 string"), "{why}");
    assert_eq!(files(&data), had);
    assert!(app.replace_refusal("hill").is_none(), "another name's edits stay where they are");
}

#[test]
fn what_is_not_there_is_not_brought_back() {
    let (_t, mut app) = yard("replaced-map-none");
    assert!(matches!(app.bring_back_map("hill", None), Err(NoDocument(_))));
    assert!(matches!(app.bring_back_map("yard", Some(9)), Err(NoDocument(_))));
    assert!(matches!(app.bring_back_map("../yard", None), Err(StructureError::Invalid(_))));
    app.open_package_for_test("hill");
    assert_eq!(app.bring_back_off(), Some("The open map took no other's place"));
}

/// Yard with a new structure, and the one before it kept as a copy of it.
fn restructured(name: &str) -> (Temp, App) {
    let (t, app) = yard(name);
    let data = t.0.join("data");
    let report = r#"{"kind":"multiplayer","scenario":"levels\\yard\\yard","level":"a"}"#;
    put(&data, "maps/yard/report.json", report);
    let before = replaced::folder(&data, "yard", 1);
    put(&before, "maps/yard/report.json", report);
    put(&before, "same-level", "");
    (t, app)
}

#[test]
fn a_level_with_its_old_structure_keeps_what_others_have_for_it() {
    let (t, mut app) = restructured("replaced-structure");
    let data = t.0.join("data");
    let others = |data: &Path| {
        let mut all = files(data);
        all.retain(|file, _| file.starts_with("studio") || file.components().count() == 1);
        all
    };
    let had = others(&data);
    assert!(had.keys().any(|file| file.starts_with("studio/map-text")) && had.contains_key(Path::new("yard.yaml")));
    app.bring_back_map("yard", None).ok().unwrap();
    assert!(!data.join("maps/yard/sources/yard/terrain.json").exists(), "the level is the other one");
    assert_eq!(others(&data), had);
    assert!(replaced::same_level(&data, "yard", 2));
}

#[test]
fn a_new_structure_is_an_entry_that_is_undone_and_done_again() {
    use crate::app::past::{Ask, Entry, MapChange, Stands};
    let (t, mut app) = restructured("past-structure");
    let data = t.0.join("data");
    let ground = data.join("maps/yard/sources/yard/terrain.json");
    let entry = |app: &mut App, words: &str| {
        app.past_follow();
        let book = app.past.book.clone().unwrap();
        book.entries().iter().find(|e| e.words == words).map(|e| Entry::clone(e)).unwrap_or_else(|| panic!("no {words} in {:?}", book.entries()))
    };
    app.run_past(Ask::Point("As it began".into()));
    app.past_map_changed(MapChange { map: "yard".into(), title: "Yard".into(), gone: Some(1), back: None, structure: true, by: "owner".into() });

    let new = entry(&mut app, "Yard has a new structure");
    app.past_detail(&new.key);
    let detail = app.past.details[&new.key].clone();
    assert_eq!(detail.things[0].note, "Another structure");
    assert!(detail.things[0].values.last().unwrap().is.contains("water"), "{detail:?}");
    app.run_past(Ask::Undo { key: new.key.clone(), thing: None });
    assert!(!ground.exists());
    assert_eq!(entry(&mut app, "Yard has a new structure").stands, Stands::Undone);
    let undid = entry(&mut app, "Undid: Yard has a new structure").key;
    assert_eq!(app.past.page.picked, Some(undid));

    app.wait_loads();
    app.run_past(Ask::Again(new.key));
    assert!(ground.exists());
    assert_eq!(entry(&mut app, "Yard has a new structure").stands, Stands::Kept);

    // A save point has the map as it was too.
    app.wait_loads();
    let point = entry(&mut app, "As it began").key;
    app.run_past(Ask::Look(Some(point.clone())));
    app.past_detail(&point);
    assert_eq!(app.past.front().unwrap().1.unwrap().things.len(), 1);
    app.run_past(Ask::BringBack { key: point, thing: None });
    assert!(!ground.exists());
}
