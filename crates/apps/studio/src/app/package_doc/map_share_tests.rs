use content::package::Kind;

use super::super::{new, put_item_file};
use super::*;

fn of(maps: &[&str]) -> Maps {
    Maps::Names(maps.iter().map(|m| (*m).to_owned()).collect())
}

/// Package `mine`: an item for the yard, one for it and the snow, one for
/// every map, and a patch each for the yard and for both.
fn mine() -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    let data = t.path();
    new(data, "mine", "Mine").unwrap();
    for (file, maps, text) in [("yard.yaml", of(&["yard"]), "a: 1\n"), ("both.yaml", of(&["yard", "snow"]), "b: 1\n"), ("all.yaml", Maps::default(), "c: 1\n")] {
        put_item_file(data, "mine", Kind::Edits, file, maps, text).unwrap();
    }
    let dir = data.join("packages/mine");
    let list = r#"
- {id: p-0001, tag: 'jpt!:invented\impact', maps: [yard], set: [{path: damage_lower_bound, value: 2.0}]}
- {id: p-0002, tag: 'jpt!:invented\impact', maps: [yard, snow], set: [{path: damage_upper_bound, value: 3.0}]}
"#;
    fs::write(dir.join(patches::FILE), list).unwrap();
    for (id, maps) in [("p-0001", of(&["yard"])), ("p-0002", of(&["yard", "snow"]))] {
        put_item_file(data, "mine", Kind::Edits, &patches::derived_source(id), maps, "d: 1\n").unwrap();
    }
    t
}

/// Each item's source and maps, and each patch's number and maps.
fn said(data: &Path) -> Vec<(String, Maps)> {
    let k = known(data);
    let (loaded, _) = k.local("mine").unwrap();
    let mut all: Vec<_> = loaded.package.manifest.items.iter().map(|i| (i.source.clone().unwrap(), i.maps.clone())).collect();
    all.extend(read_patches(data, "mine").unwrap().into_iter().map(|p| (p.id, p.maps)));
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

#[test]
fn what_is_for_the_map_alone_goes_and_comes_back() {
    let t = mine();
    let (data, keep) = (t.path(), t.path().join("aside"));
    let was = said(data);
    assert_eq!(was.len(), 7);
    let share = share_of(data, "mine", "yard").unwrap().unwrap();
    take_share(data, &share, "yard", &keep).unwrap();
    let snow = |name: &str| (name.to_owned(), of(&["snow"]));
    assert_eq!(
        said(data),
        [("all.yaml".to_owned(), Maps::default()), snow("both.yaml"), snow("p-0002"), snow("patches/p-0002.yaml")]
    );
    assert!(!data.join("packages/mine/yard.yaml").exists());
    assert_eq!(fs::read_to_string(keep.join("yard.yaml")).unwrap(), "a: 1\n");
    assert!(share_of(data, "mine", "yard").unwrap().is_none(), "none of it is for the new yard");

    // As it is read back from its file.
    let share: Share = serde_yaml_ng::from_str(&serde_yaml_ng::to_string(&share).unwrap()).unwrap();
    assert_eq!(give_share(data, &share, "yard", &keep).unwrap(), Vec::<String>::new());
    let sorted = |all: Vec<(String, Maps)>| -> Vec<(String, Maps)> {
        let order = |maps| match maps {
            Maps::Names(mut n) => {
                n.sort();
                Maps::Names(n)
            }
            scope => scope,
        };
        all.into_iter().map(|(name, maps)| (name, order(maps))).collect()
    };
    assert_eq!(sorted(said(data)), sorted(was));
    assert_eq!(fs::read_to_string(data.join("packages/mine/yard.yaml")).unwrap(), "a: 1\n");
}

#[test]
fn what_has_its_place_by_now_stays() {
    let t = mine();
    let (data, keep) = (t.path(), t.path().join("aside"));
    let share = share_of(data, "mine", "yard").unwrap().unwrap();
    take_share(data, &share, "yard", &keep).unwrap();
    put_item_file(data, "mine", Kind::Edits, "yard.yaml", Maps::default(), "mine: 2\n").unwrap();
    put_item_file(data, "mine", Kind::Edits, "both.yaml", Maps::default(), "").unwrap();
    // Another change took the number of the one that went.
    let dir = data.join("packages/mine");
    let list = fs::read_to_string(dir.join(patches::FILE)).unwrap() + "- {id: p-0001, tag: 'jpt!:invented\\other', set: [{path: damage_lower_bound, value: 4.0}]}\n";
    fs::write(dir.join(patches::FILE), list).unwrap();
    put_item_file(data, "mine", Kind::Edits, "patches/p-0001.yaml", Maps::default(), "e: 1\n").unwrap();

    let left = give_share(data, &share, "yard", &keep).unwrap();
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(left[0].starts_with("yard.yaml in mine") && left[1].starts_with("both.yaml in mine"), "{left:?}");
    assert_eq!(fs::read_to_string(dir.join("yard.yaml")).unwrap(), "mine: 2\n");
    assert_eq!(fs::read_to_string(dir.join("patches/p-0001.yaml")).unwrap(), "e: 1\n");
    let back = said(data).into_iter().find(|(name, _)| name == "p-0003").expect("it has a number of its own");
    assert_eq!(back.1, of(&["yard"]));
    assert_eq!(fs::read_to_string(dir.join("patches/p-0003.yaml")).unwrap(), "d: 1\n");
}
