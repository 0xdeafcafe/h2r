//! PK3 (docs/apps/studio/studio-redesign.md): the game's set and
//! [`PackageRewrite`] on an invented map. No disc bytes.
use std::path::{Path, PathBuf};

use content::package::{Package, SetError, SetFile};
use map::Map;
use std::io::Cursor;
use vfs::Rewrite as _;

use super::*;
use crate::tests::{A, ADD_C, ADD_C_FILE, C, adds_c, base, cc, edit_text, edits, pkg, target};

const D: &str = "invented\\dmg\\d";

/// A package that adds a damage tag at `path`, for every map.
fn adds(id: &str, path: &str) -> Loaded {
    pkg(
        id,
        &[],
        &[("tag", ADD_C_FILE, Some(path), "all")],
        &[(ADD_C_FILE, ADD_C.as_bytes())],
    )
}

/// A fresh folder under the system's temp dir.
fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("workspace-pk3-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The invented base map's bytes.
fn base_map() -> Vec<u8> {
    base().build().expect("the invented map builds").0
}

fn has_tag(bytes: &[u8], group: &[u8; 4], name: &str) -> bool {
    let map = Map::from_reader(Cursor::new(bytes)).unwrap();
    map.tags()
        .iter()
        .any(|t| t.group == cc(group) && t.name.as_deref() == Some(name))
}

fn with_features(l: Loaded, features: &[&str]) -> Loaded {
    let mut manifest = l.package.manifest.clone();
    manifest.package.features = features.iter().map(|f| (*f).to_owned()).collect();
    Loaded {
        package: Package::new(manifest, l.package.lock.clone()).unwrap(),
        files: l.files,
    }
}

fn all_on(_: &str) -> bool {
    true
}

const PATH: &str = "maps\\tiny.map";

#[test]
fn a_package_preview_skips_enabled_rewrites_only_for_its_map() {
    let dir = temp("preview-map");
    let bytes = base_map();
    std::fs::write(dir.join("tiny.map"), &bytes).unwrap();
    assert!(crate::serve::preview_map(&dir).is_none());
    crate::serve::mark_preview_map(&dir, "tiny").unwrap();
    let mut rewrite = PackageRewrite::new(vec![adds("another", D)])
        .with_preview_map(crate::serve::preview_map(&dir));
    assert!(rewrite.wants(PATH));
    assert!(rewrite.rewrite(PATH, &bytes).is_none());
    assert!(rewrite.rewrite("maps\\other.map", &bytes).is_some());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_rewrites_bytes_equal_the_builds() {
    let original = base_map();
    let packages = vec![adds("c", C), adds("d", D)];
    let mut rw = PackageRewrite::new(packages.clone());
    assert!(rw.wants(PATH));
    assert!(rw.wants("MAPS\\Tiny.map"));
    assert!(!rw.wants("maps\\sub\\tiny.map"));
    assert!(!rw.wants("sound\\tiny.map"));
    let served = rw.rewrite(PATH, &original).expect("the set adds to tiny");

    // workspace::build on the map's TagSet, by hand.
    let mut m = Map::from_reader(Cursor::new(original.as_slice())).unwrap();
    let unpin = MapUnpin::new(&mut m).ok();
    let mut set = map::build::TagSet::from_map(&mut m).unwrap();
    set.check_tag_memory = false;
    if let Some(p) = set.pinned.as_mut() {
        p.clear_index_tail();
    }
    let unpin = unpin.as_ref().map(|u| u as &dyn Unpin);
    build(&mut set, &packages, &target(), unpin).unwrap();
    let by_hand = set.build().unwrap().0;
    assert!(
        served == by_hand,
        "the rewrite's map differs from the build's"
    );
    let (shared, _) = build_map(&original, &packages, &target()).unwrap();
    assert!(served == shared);
    assert!(has_tag(&served, b"jpt!", C) && has_tag(&served, b"jpt!", D));
    assert!(has_tag(&served, b"jpt!", A));

    let rec = rw.served().lock().unwrap()["tiny"].clone();
    assert_eq!(rec.scope, "multiplayer");
    assert_eq!(rec.packages, ["c", "d"]);
    assert_eq!((rec.hits, rec.builds), (0, 1));
    assert_eq!(rec.added, 2);
}

#[test]
fn a_second_read_is_a_cache_hit() {
    let data = temp("cache");
    let original = base_map();
    let packages = vec![adds_c("c")];
    let mut first = PackageRewrite::new(packages.clone()).with_cache(&data);
    let built = first.rebuild("tiny", &original).unwrap().unwrap();
    assert!(!built.from_cache);
    let file = built.file.clone().expect("cached");
    assert!(file.starts_with(data.join("packages").join("cache")));
    let base_hex = content_hash::Sha256::of(&original).to_string();
    let name = file.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with(&base_hex[..16]), "{name}");

    // The same rewrite again, and a new one (the next boot).
    let again = first.rebuild("tiny", &original).unwrap().unwrap();
    assert!(again.from_cache);
    assert!(again.bytes == built.bytes);
    let mut next = PackageRewrite::new(packages.clone()).with_cache(&data);
    let hit = next.rewrite(PATH, &original).unwrap();
    assert!(hit == built.bytes);
    let rec = next.served().lock().unwrap()["tiny"].clone();
    assert_eq!((rec.hits, rec.builds), (1, 0));
    let rec = first.served().lock().unwrap()["tiny"].clone();
    assert_eq!((rec.hits, rec.builds), (1, 1));

    // A changed package is a new key; a damaged cache file builds anew.
    let changed = vec![adds_c("c2")];
    let other = PackageRewrite::new(changed)
        .with_cache(&data)
        .rebuild("tiny", &original)
        .unwrap()
        .unwrap();
    assert!(!other.from_cache);
    std::fs::write(&file, b"not the map").unwrap();
    let rebuilt = PackageRewrite::new(packages)
        .with_cache(&data)
        .rebuild("tiny", &original)
        .unwrap()
        .unwrap();
    assert!(!rebuilt.from_cache);
    assert!(rebuilt.bytes == built.bytes);
    let _ = std::fs::remove_dir_all(&data);
}

#[test]
fn a_package_off_or_with_its_feature_off_adds_nothing() {
    let original = base_map();
    let pogo = with_features(adds_c("pogo"), &["pogo"]);
    let off = |file: SetFile, feature: &dyn Fn(&str) -> bool| {
        let set = GameSet::assemble(vec![pogo.clone()], Vec::new(), Ok(file), feature);
        let mut rw = PackageRewrite::new(set.loaded());
        let served = rw.rebuild("tiny", &original).unwrap();
        (set, rw.wants(PATH), served.is_none())
    };

    let (set, wants, none) = off(
        SetFile {
            off: vec!["pogo".into()],
            ..SetFile::default()
        },
        &all_on,
    );
    assert!(!wants && none);
    assert_eq!(
        set.listed[0].why.as_deref(),
        Some("switched off in set.toml")
    );
    assert!(!set.listed[0].on);

    let (set, wants, none) = off(SetFile::default(), &|f| f != "pogo");
    assert!(!wants && none);
    assert_eq!(
        set.listed[0].why.as_deref(),
        Some("feature \"pogo\" is off")
    );

    let (set, wants, none) = off(SetFile::default(), &all_on);
    assert!(wants && !none);
    assert!(set.listed[0].on);
}

#[test]
fn a_map_that_holds_the_content_is_left_alone() {
    let original = base_map();
    let packages = vec![adds_c("c")];
    let mut rw = PackageRewrite::new(packages);
    let once = rw.rebuild("tiny", &original).unwrap().unwrap().bytes;
    // The built map, read again (say a map package made with it).
    let mut again = PackageRewrite::new(vec![adds_c("c")]);
    assert!(again.rewrite(PATH, &once).is_none());
    let rec = again.served().lock().unwrap()["tiny"].clone();
    assert_eq!(rec.held, ["c"]);
    assert!(rec.packages.is_empty());
}

#[test]
fn items_for_other_maps_leave_a_map_alone() {
    let original = base_map();
    let rw_named = PackageRewrite::new(vec![edits("e", &[], &edit_text(A, 1.0))]);
    // `edits` here is for multiplayer maps: wanted, by class.
    assert!(rw_named.wants("maps\\anything.map"));
    let mut campaign = PackageRewrite::new(vec![pkg(
        "only",
        &[],
        &[("edits", "e.yaml", None, "campaign")],
        &[("e.yaml", edit_text(A, 1.0).as_bytes())],
    )]);
    assert!(campaign.rebuild("tiny", &original).unwrap().is_none());
    let named = PackageRewrite::new(vec![pkg(
        "named",
        &[],
        &[("edits", "e.yaml", None, "[\"lockout\"]")],
        &[("e.yaml", edit_text(A, 1.0).as_bytes())],
    )]);
    assert!(named.wants("maps\\Lockout.map"));
    assert!(!named.wants(PATH));
}

#[test]
fn scoped_edits_rewrite_only_a_map_holding_the_tag_or_receiving_it_earlier() {
    let original = base_map();
    let patch = pkg(
        "patch",
        &[],
        &[("edits", "c.yaml", Some(&format!("jpt!:{C}")), "all")],
        &[("c.yaml", edit_text(C, 7.0).as_bytes())],
    );
    let mut absent = PackageRewrite::new(vec![patch.clone()]);
    assert!(absent.rebuild("tiny", &original).unwrap().is_none());
    let rec = absent.served().lock().unwrap()["tiny"].clone();
    assert!(rec.packages.is_empty() && rec.refused.is_empty());

    let add = adds_c("adds");
    let expected = build_map(
        &original,
        &[add.clone(), edits("strict", &[], &edit_text(C, 7.0))],
        &target(),
    )
    .unwrap()
    .0;
    let mut added = PackageRewrite::new(vec![add, patch]);
    let built = added.rebuild("tiny", &original).unwrap().unwrap();
    assert!(
        built.bytes == expected,
        "the patch must see the earlier addition"
    );
}

#[test]
fn a_failed_build_is_served_unchanged_and_recorded() {
    let original = base_map();
    let bad = pkg(
        "e",
        &[],
        &[("edits", "e.yaml", None, "multiplayer")],
        &[("e.yaml", b"- tag: [unclosed")],
    );
    // One of ours stops the map's build.
    let mut rw = PackageRewrite::new(vec![bad.clone()]).strict(["e".to_owned()].into());
    assert!(rw.rewrite(PATH, &original).is_none());
    let rec = rw.served().lock().unwrap()["tiny"].clone();
    assert!(rec.error.is_some() && rec.refused.is_empty());
    // A person's is off for the map, and the others are in it.
    let mut rw = PackageRewrite::new(vec![bad, adds_c("c")]);
    let built = rw.rebuild("tiny", &original).unwrap().unwrap();
    assert!(has_tag(&built.bytes, b"jpt!", C));
    let rec = rw.served().lock().unwrap()["tiny"].clone();
    assert!(rec.error.is_none());
    assert_eq!(rec.packages, ["c"]);
    assert_eq!(rec.refused.len(), 1);
    assert!(rec.refused[0].why.contains("item 0 (Edits e.yaml"), "{rec:?}");
}

#[test]
fn a_refused_package_is_off_for_the_map_whole_and_recorded() {
    let original = base_map();
    // A key the map lacks: off with the key, not a failed build.
    let bad = edits("e", &[], &edit_text("invented\\dmg\\missing", 1.0));
    let mut rw = PackageRewrite::new(vec![bad]);
    assert!(rw.rebuild("tiny", &original).unwrap().is_none());
    let rec = rw.served().lock().unwrap()["tiny"].clone();
    assert!(rec.error.is_none());
    assert!(rec.packages.is_empty());
    assert_eq!(rec.refused.len(), 1);
    assert_eq!(rec.refused[0].package, "e");
    assert!(
        rec.refused[0].why.contains("invented\\dmg\\missing"),
        "{rec:?}"
    );
    // The next read asks the build for nothing.
    assert!(rw.rebuild("tiny", &original).unwrap().is_none());
    let rec = rw.served().lock().unwrap()["tiny"].clone();
    assert_eq!((rec.hits, rec.builds), (0, 0));
    assert_eq!(rec.refused.len(), 1);
}

#[test]
fn a_map_takes_what_is_not_refused_and_shares_its_cache() {
    let data = temp("refused");
    let original = base_map();
    let good = adds_c("c");
    let bad = edits("e", &[], &edit_text("invented\\dmg\\missing", 1.0));
    let mut rw = PackageRewrite::new(vec![good.clone(), bad]).with_cache(&data);
    let built = rw.rebuild("tiny", &original).unwrap().unwrap();
    assert!(!built.from_cache);
    assert!(has_tag(&built.bytes, b"jpt!", C));
    let rec = rw.served().lock().unwrap()["tiny"].clone();
    assert_eq!(rec.packages, ["c"]);
    assert_eq!(rec.refused.len(), 1);
    assert_eq!((rec.builds, rec.hits), (1, 0));
    // The next boot, with a set that never had the refused package: a hit on
    // the same file, as the cache is keyed by what the map takes.
    let hit = PackageRewrite::new(vec![good])
        .with_cache(&data)
        .rebuild("tiny", &original)
        .unwrap()
        .unwrap();
    assert!(hit.from_cache);
    assert!(hit.bytes == built.bytes);
    let _ = std::fs::remove_dir_all(&data);
}

fn write_package(root: &Path, l: &Loaded) -> PathBuf {
    let dir = root.join(l.package.name());
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("package.toml"), l.package.manifest.to_toml()).unwrap();
    for (n, b) in &l.files {
        std::fs::write(dir.join(n), b).unwrap();
    }
    dir
}

#[test]
fn the_game_set_reads_baked_then_the_data_folder_and_set_toml() {
    let data = temp("set");
    let root = data.join("packages");
    let core = pkg(
        "core",
        &[],
        &[("edits", "e.yaml", None, "all")],
        &[("e.yaml", b"[]\n")],
    );
    write_package(&root, &adds_c("mine"));
    write_package(&root, &edits("needs-ghost", &["ghost"], "[]\n"));
    // A local package with a baked one's id is refused, by name.
    write_package(&root, &core);
    std::fs::create_dir_all(root.join("cache")).unwrap();
    std::fs::write(root.join("set.toml"), "order = [\"mine\"]\n").unwrap();
    let set = GameSet::read(vec![core.clone()], &data, &all_on);
    let on: Vec<&str> = set.on.iter().map(|e| e.loaded.package.name()).collect();
    assert_eq!(on, ["mine", "core"]);
    assert_eq!(set.on[0].origin, Origin::Local(root.join("mine")));
    assert_eq!(set.on[1].origin, Origin::Baked);
    assert!(
        set.problems
            .iter()
            .any(|p| p.contains("\"core\" is already built in")),
        "{:?}",
        set.problems
    );
    let ghost = set.listed.iter().find(|l| l.id == "needs-ghost").unwrap();
    assert!(!ghost.on);
    assert!(ghost.why.as_deref().unwrap().contains("\"ghost\""));
    let core_row = set.listed.iter().find(|l| l.id == "core").unwrap();
    assert!(core_row.always_on && core_row.signed);
    let mine = set.listed.iter().find(|l| l.id == "mine").unwrap();
    assert!(!mine.signed);
    assert_eq!(mine.items.get("tag"), Some(&1));
    assert_eq!(mine.scopes, ["sim"]);
    // `mine` adds a tag (sim) and is not signed: local games only.
    let why = set.network_refusal().unwrap();
    assert!(why.contains("\"mine\""), "{why}");

    // A set file that turns core off is not used, and says so.
    std::fs::write(root.join("set.toml"), "off = [\"core\", \"mine\"]\n").unwrap();
    let set = GameSet::read(vec![core], &data, &all_on);
    assert!(set.on.iter().any(|e| e.loaded.package.name() == "mine"));
    assert!(
        set.problems
            .iter()
            .any(|p| p.contains(&SetError::AlwaysOn("core".into()).to_string())),
        "{:?}",
        set.problems
    );
    let _ = std::fs::remove_dir_all(&data);
}

#[test]
fn an_always_on_package_ignores_its_features() {
    let core = with_features(adds_c("core"), &["pogo"]);
    let set = GameSet::assemble(vec![core], Vec::new(), Ok(SetFile::default()), &|_| false);
    assert_eq!(set.on.len(), 1);
    assert!(set.network_refusal().is_none());
}

#[test]
fn baked_packages_read_from_their_files() {
    let files: &[(&str, &[u8])] = &[
        (
            "package.toml",
            b"[package]\nformat = 1\nid = \"b\"\nname = \"B\"\n[[item]]\nkind = \"tag\"\nsource = \"dmg_c.jpt!.yaml\"\ntag = 'invented\\dmg\\c'\n",
        ),
        ("dmg_c.jpt!.yaml", b"fields: {}\n"),
    ];
    let broken: &[(&str, &[u8])] = &[("package.toml", b"[package]\n")];
    let (loaded, problems) = baked(&[("b", files), ("broken", broken)]);
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].package.name(), "b");
    assert_eq!(loaded[0].files.len(), 1);
    assert_eq!(problems.len(), 1);
    assert!(problems[0].starts_with("content/broken"), "{problems:?}");
}

#[test]
fn the_list_has_each_package_and_each_map_read() {
    let original = base_map();
    let set = GameSet::assemble(
        vec![adds_c("c"), with_features(adds("d", D), &["off-one"])],
        Vec::new(),
        Ok(SetFile::default()),
        &|f| f != "off-one",
    );
    let mut rw = PackageRewrite::new(set.loaded());
    rw.rebuild("tiny", &original).unwrap().unwrap();
    let v = set.list(&rw.served());
    let packages = v["packages"].as_array().unwrap();
    assert_eq!(packages.len(), 2);
    assert_eq!(packages[0]["id"], "c");
    assert_eq!(packages[0]["on"], true);
    assert_eq!(packages[0]["origin"], "baked");
    assert_eq!(packages[0]["items"]["tag"], 1);
    assert_eq!(packages[1]["id"], "d");
    assert_eq!(packages[1]["on"], false);
    assert_eq!(packages[1]["why"], "feature \"off-one\" is off");
    assert!(v["content_hash"].is_string());
    assert!(v["local_only"].is_null());
    assert_eq!(v["maps"]["tiny"]["packages"], serde_json::json!(["c"]));
    assert_eq!(v["maps"]["tiny"]["builds"], 1);
}

#[test]
fn a_package_of_huds_leaves_every_map_alone() {
    let original = base_map();
    let huds = pkg(
        "h",
        &[],
        &[("hud", "i.hud.yaml", None, "all")],
        &[(
            "i.hud.yaml",
            b"name: invented\nelements:\n  - {id: i.line, kind: prompt, longest: Hello}\n",
        )],
    );
    let mut rw = PackageRewrite::new(vec![huds]);
    assert!(rw.is_empty());
    assert!(rw.rebuild("tiny", &original).unwrap().is_none());
}

/// A base whose source names its bytes is hashed once: the next rewrite
/// (the next boot) with the same identity reads the kept hash, not the map;
/// another identity, or no cache, hashes again.
#[test]
fn a_named_base_is_hashed_once_across_rewrites() {
    use crate::base::Base;
    let data = temp("base-ids");
    let (a, b) = (vec![1u8; 4096], vec![2u8; 4096]);
    let (sha_a, sha_b) = (content_hash::Sha256::of(&a), content_hash::Sha256::of(&b));
    let first = PackageRewrite::new(vec![adds_c("c")]).with_cache(&data);
    assert_eq!(first.base_id("tiny", Base::from(&a), Some("disc 1")), Ok(sha_a));
    let next = PackageRewrite::new(vec![adds_c("c")]).with_cache(&data);
    // The kept hash is the answer: these bytes are not read.
    assert_eq!(next.base_id("tiny", Base::from(&b), Some("disc 1")), Ok(sha_a));
    assert_eq!(next.base_id("tiny", Base::from(&b), Some("disc 2")), Ok(sha_b));
    assert_eq!(next.base_id("tiny", Base::from(&b), None), Ok(sha_b));
    // A damaged record is hashed again and kept anew.
    let kept = data
        .join("packages")
        .join("cache")
        .join("base-ids")
        .join(content_hash::Sha256::of(b"disc 1").to_string());
    std::fs::write(&kept, "disc 1\nnot a hash\n").unwrap();
    assert_eq!(next.base_id("tiny", Base::from(&b), Some("disc 1")), Ok(sha_b));
    assert_eq!(first.base_id("tiny", Base::from(&a), Some("disc 1")), Ok(sha_b));
    // Without a cache (the browser) the name is the map's name and length.
    let bare = PackageRewrite::new(vec![adds_c("c")]);
    assert_ne!(bare.base_id("tiny", Base::from(&a), Some("disc 1")), Ok(sha_a));
    let _ = std::fs::remove_dir_all(&data);
}
