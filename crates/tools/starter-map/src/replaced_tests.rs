use std::collections::BTreeMap;

use super::*;
use crate::tests::built;
use crate::write;

fn put(data: &Path, rel: &str, text: &str) {
    let at = data.join(rel);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, text).unwrap();
}

/// Every file under `root` but the replaced maps, by its path, as it is.
fn files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, at: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in std::fs::read_dir(at).unwrap().flatten() {
            let path = e.path();
            let rel = path.strip_prefix(root).unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                if rel != FOLDER {
                    walk(root, &path, out);
                }
            } else {
                out.insert(rel, std::fs::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

/// The map Yard, with one of each thing a map can have, and a map whose name
/// starts as its does.
fn lived_in(data: &Path) {
    write(&built("Yard"), data, false).unwrap();
    let own = "maps/yard/sources/yard";
    for (file, text) in [
        ("ruin.building.yaml", "building"),
        ("placed.toml", "not one that reads"),
        ("terrain.json", "ground"),
        ("terrain-built.json", "ground"),
        ("sky.json", "sky"),
        ("sky-worn.json", "sky"),
        ("water.json", "water"),
        ("fog.toml", "mist"),
        ("fog-built.toml", "mist"),
        ("structure.glb", "mesh"),
        ("structure.yaml", "mesh"),
        ("blockout.yaml", "brushes"),
        ("plan.yaml", "plan"),
        ("plan.receipt.json", "plan"),
    ] {
        put(data, &format!("{own}/{file}"), text);
    }
    put(data, "maps/yard/sources/colours.json", "colours");
    put(data, "maps/yard/sources/levels/paths.yaml", "paths");
    put(data, "lightmaps/yard-bsp0/a.h2lm", "baked");
    put(data, "lightmaps/yard-bsp1/b.h2lm", "baked");
    put(data, "light-sets/yard.json", "{}");
    put(data, "drafts/yard.yaml", "unsaved");
    put(data, "lightmaps/yard-bspoke-bsp0/c.h2lm", "another's");
    put(data, "lightmaps/yard2-bsp0/c.h2lm", "another's");
    put(data, "light-sets/yard2.json", "{}");
}

const OTHERS: [&str; 3] = ["lightmaps/yard-bspoke-bsp0/c.h2lm", "lightmaps/yard2-bsp0/c.h2lm", "light-sets/yard2.json"];

#[test]
fn a_map_in_place_of_another_has_nothing_of_it() {
    let (free, taken) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    write(&built("Yard"), free.path(), false).unwrap();
    lived_in(taken.path());
    assert!(write(&built("Yard"), taken.path(), false).is_err(), "it is only replaced when that is asked for");
    assert!(list(taken.path(), "yard").is_empty());

    let written = write(&built("Yard"), taken.path(), true).unwrap();
    assert_eq!(written.replaced, Some(1));
    let names = |data: &Path| files(data).into_keys().filter(|f| !OTHERS.contains(&f.as_str())).collect::<Vec<_>>();
    assert_eq!(names(taken.path()), names(free.path()), "as if the name had been free");
    for other in OTHERS {
        assert!(taken.path().join(other).is_file(), "{other} is another map's");
    }
}

#[test]
fn what_was_replaced_comes_back_and_the_new_one_takes_its_place() {
    let data = tempfile::tempdir().unwrap();
    let data = data.path();
    lived_in(data);
    let before = files(data);
    write(&built("Yard"), data, true).unwrap();
    let new = files(data);

    let had = list(data, "yard");
    assert_eq!((had.len(), had[0].id, had[0].title.as_str()), (1, 1, "Yard"));
    assert_eq!(names(data), ["yard"]);
    assert_eq!(bring_back(data, "yard", 1).unwrap(), Some(2));
    assert_eq!(files(data), before, "every file as it was");
    forget(data, "yard", 1);
    assert_eq!(list(data, "yard").iter().map(|r| r.id).collect::<Vec<_>>(), [2]);
    assert!(bring_back(data, "yard", 1).is_err(), "it is not there twice");
    assert_eq!(files(data), before);
    // And the new one again.
    assert_eq!(bring_back(data, "yard", 2).unwrap(), Some(3));
    assert_eq!(files(data), new);
}

#[test]
fn it_says_what_a_map_has() {
    let data = tempfile::tempdir().unwrap();
    let data = data.path();
    write(&built("Yard"), data, false).unwrap();
    assert!(holds(data, "yard").is_empty(), "{:?}", holds(data, "yard"));
    lived_in_again(data);
    assert_eq!(holds(data, "yard"), ["1 building", "ground", "a mesh", "sky", "water", "mist", "baked light"]);
    assert_eq!(title(data, "yard"), "Yard");
}

fn lived_in_again(data: &Path) {
    std::fs::remove_dir_all(data.join("maps")).unwrap();
    lived_in(data);
}

#[test]
fn one_that_cannot_be_written_leaves_the_map_that_was_there() {
    let data = tempfile::tempdir().unwrap();
    let data = data.path();
    lived_in(data);
    let before = files(data);
    let mut bad = built("Yard");
    // No package has a name of nothing.
    bad.request.title = String::new();
    assert!(write(&bad, data, true).is_err());
    assert_eq!(files(data), before);
    assert!(list(data, "yard").is_empty());
}

#[test]
fn the_last_few_of_a_name_are_kept() {
    let data = tempfile::tempdir().unwrap();
    let data = data.path();
    write(&built("Yard"), data, false).unwrap();
    for _ in 0..KEPT + 2 {
        write(&built("Yard"), data, true).unwrap();
    }
    let ids: Vec<u32> = list(data, "yard").iter().map(|r| r.id).collect();
    assert_eq!(ids, [5, 4, 3]);
}

#[test]
fn a_level_with_another_structure_is_the_same_one_and_goes_back() {
    let data = tempfile::tempdir().unwrap();
    let data = data.path();
    write(&built("Yard"), data, false).unwrap();
    let file = data.join("maps/yard/report.json");
    let had = files(data);
    let mut report: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();

    // What a restructure does: the copy, then the package written over.
    let id = keep_copy(data, "yard", &mut report).unwrap();
    assert_eq!(files(data), had, "a copy moves nothing");
    std::fs::write(&file, report.to_string()).unwrap();
    put(data, "maps/yard/sources/yard/structure.glb", "the new one");
    assert!(same_level(data, "yard", id));
    assert!(list(data, "yard")[0].same_level);

    let now = bring_back(data, "yard", id).unwrap().unwrap();
    assert!(!data.join("maps/yard/sources/yard/structure.glb").exists());
    assert!(same_level(data, "yard", now), "and the other way again");

    // Another map in its place is another level, and what others have for the
    // first went with that one.
    write(&built("Yard"), data, true).unwrap();
    let moved = last(data, "yard").unwrap();
    assert!(!same_level(data, "yard", now));
    assert_eq!(moved_with(data, "yard", now), Some(moved));
}

#[test]
fn copies_do_not_push_out_the_maps_that_were_moved() {
    let data = tempfile::tempdir().unwrap();
    let data = data.path();
    write(&built("Yard"), data, false).unwrap();
    write(&built("Yard"), data, true).unwrap();
    for _ in 0..KEPT + 1 {
        keep_copy(data, "yard", &mut serde_json::json!({})).unwrap();
        trim(data, "yard");
    }
    let ids: Vec<u32> = list(data, "yard").iter().map(|r| r.id).collect();
    assert_eq!(ids, [5, 4, 3, 1]);
}
