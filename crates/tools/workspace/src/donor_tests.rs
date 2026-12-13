//! A tags tree with a Halo 2 map `lockout` and a converted Halo 3 level
//! `guardian` that reads its lift at a variant (the main file is a stale
//! copy that names nothing), a Halo 2 bitmap at its own variant, and a
//! converted bitmap the map holds at another copy.

use std::collections::BTreeMap;
use std::path::PathBuf;

use map::FourCC;
use tags::repo::format::encode;
use tags::repo::store::Manifest;
use tags::repo::{Body, LooseTag, Node, TagKey, TagRepo, TagSource, Tree, Value};

use super::*;

fn key(group: &[u8; 4], path: &str) -> TagKey {
    TagKey::new(FourCC(*group), path)
}
fn lift() -> TagKey {
    key(b"scen", "halo3\\objects\\minilift")
}
fn floor() -> TagKey {
    key(b"bitm", "halo3\\bitmaps\\floor")
}
fn halo2() -> TagKey {
    key(b"bitm", "shared\\halo2_bitmap")
}
fn crate_() -> TagKey {
    key(b"scen", "halo3\\objects\\crate")
}
fn held() -> TagKey {
    key(b"bitm", "halo3\\bitmaps\\held")
}

fn loose(k: &TagKey, refs: &[TagKey]) -> LooseTag {
    let size = 4 * refs.len().max(1) as u32;
    LooseTag {
        key: k.clone(),
        body: Body::Tree(Tree {
            nodes: vec![Node {
                bytes: vec![0; size as usize],
                count: 1,
                size,
                align: 4,
                fields: refs
                    .iter()
                    .enumerate()
                    .map(|(i, r)| (4 * i as u32, Value::Ref(r.clone())))
                    .collect(),
            }],
            ..Tree::default()
        }),
    }
}

fn variant(repo: &TagRepo, tag: &LooseTag, name: &str) {
    let path = repo.path_of(&tag.key, Some(name));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, encode(tag)).unwrap();
}

struct Fixture(PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The tree, its root and the level's sandbox.
fn tree(name: &str, sandbox: &str) -> (Fixture, PathBuf) {
    let dir = std::env::temp_dir().join(format!("workspace-donor-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let root = dir.join("tags");
    let mut repo = TagRepo::create(&root).unwrap();
    // The main lift is a stale copy that names nothing.
    repo.put(&loose(&lift(), &[])).unwrap();
    variant(&repo, &loose(&lift(), &[floor(), halo2()]), "v1");
    repo.put(&loose(&floor(), &[])).unwrap();
    repo.put(&loose(&halo2(), &[])).unwrap();
    variant(&repo, &loose(&halo2(), &[floor()]), "vh");
    repo.put(&loose(&crate_(), &[held()])).unwrap();
    repo.put(&loose(&held(), &[])).unwrap();
    variant(&repo, &loose(&held(), &[floor()]), "vc");
    repo.put_manifest(
        &Manifest {
            map: "lockout".into(),
            name: "lockout".into(),
            cache_type: 1,
            tags: vec![(halo2(), None), (held(), None)],
            ..Default::default()
        },
        b"header",
    )
    .unwrap();
    let levels = root.join("halo3/levels");
    std::fs::create_dir_all(&levels).unwrap();
    std::fs::write(
        levels.join("guardian.toml"),
        format!(
            "stem = \"guardian\"\nkind = \"multiplayer\"\nsource = \"disc\"\nsandbox = \"{sandbox}\"\n\
             scenario = 'scnr:halo3\\levels\\multi\\guardian\\guardian'\n\n[variants]\n\
             'scen:halo3\\objects\\minilift' = \"v1\"\n\
             'bitm:shared\\halo2_bitmap' = \"vh\"\n\
             'bitm:halo3\\bitmaps\\held' = \"vc\"\n"
        ),
    )
    .unwrap();
    std::fs::write(root.join("halo3/revision"), "r1\n").unwrap();
    (Fixture(dir), root)
}

fn lockout(root: &std::path::Path) -> BTreeMap<TagKey, Option<String>> {
    TagRepo::open(root)
        .unwrap()
        .manifest("lockout")
        .unwrap()
        .tags
        .into_iter()
        .collect()
}

#[test]
fn a_donor_is_named_by_its_map_name_only() {
    let (_f, root) = tree("find", "halo2");
    let d = find(&root, "HALO3_Guardian").unwrap().unwrap();
    assert_eq!(
        (d.name.as_str(), d.revision.as_deref()),
        ("halo3_guardian", Some("r1"))
    );
    assert_eq!(d.stamp(), "halo3_guardian@r1");
    assert_eq!(d.copy(&lift()), Some("v1"));
    // A bare stem is Halo 2's name; a Halo 2 map is no donor.
    assert!(find(&root, "guardian").unwrap().is_none());
    assert!(find(&root, "lockout").unwrap().is_none());
    assert!(find(&root, "halo3_zanzibar").unwrap().is_none());
}

#[test]
fn the_closure_reads_the_level_copy_and_keeps_the_maps_halo2_tag_named() {
    let (_f, root) = tree("reach", "halo2");
    let d = find(&root, "halo3_guardian").unwrap().unwrap();
    let r = reach(&root, &d, &lift(), "lockout", &lockout(&root)).unwrap();
    assert!(r.blockers.is_empty(), "{:?}", r.blockers);
    // The variant names the floor; the stale main file names nothing.
    let added: Vec<&str> = r.added().map(|t| t.tag.as_str()).collect();
    assert_eq!(
        added,
        [
            "scen:halo3\\objects\\minilift",
            "bitm:halo3\\bitmaps\\floor"
        ]
    );
    assert_eq!(r.held_count(), 1);
    assert!(
        r.notes
            .iter()
            .any(|n| n.contains("keeps its own Halo 2 tag") && n.contains("halo2_bitmap")),
        "{:?}",
        r.notes
    );
}

#[test]
fn a_converted_key_the_map_holds_at_another_copy_blocks() {
    let (_f, root) = tree("collide", "halo2");
    let d = find(&root, "halo3_guardian").unwrap().unwrap();
    let r = reach(&root, &d, &crate_(), "lockout", &lockout(&root)).unwrap();
    assert_eq!(r.blockers.len(), 1, "{:?}", r.blockers);
    assert!(
        r.blockers[0].contains("bitm:halo3\\bitmaps\\held"),
        "{}",
        r.blockers[0]
    );
    assert!(
        r.blockers[0].contains("its variant vc"),
        "{}",
        r.blockers[0]
    );
    let e = take_layer(
        &root,
        "halo3_guardian",
        &crate_(),
        "lockout",
        &lockout(&root),
    )
    .err()
    .unwrap();
    assert!(
        e.contains("taking scen:halo3\\objects\\crate from halo3_guardian"),
        "{e}"
    );
}

#[test]
fn a_missing_variant_is_a_named_blocker_not_the_main_file() {
    let (_f, root) = tree("missing", "halo2");
    let repo = TagRepo::open(&root).unwrap();
    std::fs::remove_file(repo.path_of(&lift(), Some("v1"))).unwrap();
    let d = find(&root, "halo3_guardian").unwrap().unwrap();
    let r = reach(&root, &d, &lift(), "lockout", &lockout(&root)).unwrap();
    assert!(
        r.blockers
            .iter()
            .any(|b| b.contains("minilift is in no layer")),
        "{:?}",
        r.blockers
    );
}

#[test]
fn the_build_layer_gives_only_the_added_tags_at_the_level_copy() {
    let (_f, root) = tree("layer", "halo2");
    let (mut layer, stamp) =
        take_layer(&root, "halo3_guardian", &lift(), "lockout", &lockout(&root))
            .unwrap()
            .unwrap();
    assert_eq!(stamp, "halo3_guardian@r1");
    let copies: BTreeMap<TagKey, Option<String>> = layer
        .copies()
        .map(|(k, c)| (k.clone(), c.map(str::to_owned)))
        .collect();
    assert_eq!(
        copies,
        BTreeMap::from([(floor(), None), (lift(), Some("v1".to_owned()))])
    );
    let read = layer.read(&lift()).unwrap().unwrap();
    assert_eq!(read.references(), [floor(), halo2()]);
    // The map's own Halo 2 tag is not this layer's to give.
    assert!(layer.read(&halo2()).unwrap().is_none());
    assert!(
        take_layer(&root, "lockout", &lift(), "lockout", &lockout(&root))
            .unwrap()
            .is_none()
    );
}

#[test]
fn another_sandbox_is_a_note() {
    let (_f, root) = tree("sandbox", "halo1");
    let d = find(&root, "halo3_guardian").unwrap().unwrap();
    let r = reach(&root, &d, &lift(), "lockout", &lockout(&root)).unwrap();
    assert!(r.blockers.is_empty());
    assert!(
        r.notes.iter().any(|n| n.contains("halo1 sandbox")),
        "{:?}",
        r.notes
    );
}
