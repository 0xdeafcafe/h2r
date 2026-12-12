//! A tags tree with a Halo 2 map `lockout`, a Halo 3 store whose level
//! `guardian` converted a minilift and a bitmap it names, and a crate that
//! did not.

use ::tags::repo::store::Manifest;
use ::tags::repo::{Body, LooseTag, Node, TagRepo, Tree, Value as TagValue};

use super::*;
use crate::app::graph::tests::{Temp, key};

fn lift() -> TagKey {
    key(b"scen", "halo3\\objects\\minilift")
}
fn floor() -> TagKey {
    key(b"bitm", "halo3\\bitmaps\\floor")
}
fn broken() -> TagKey {
    key(b"bloc", "halo3\\objects\\crate")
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
                    .map(|(i, r)| (4 * i as u32, TagValue::Ref(r.clone())))
                    .collect(),
            }],
            ..Tree::default()
        }),
    }
}

fn line(group: &str, path: &str, level: &str) -> String {
    format!("{group}\t{path}\t00\tdisc\t{level}\t61\t-\n")
}

fn tree(tag: &str) -> Temp {
    let t = Temp::new(tag);
    let root = t.path("tags");
    let mut repo = TagRepo::create(&root).unwrap();
    repo.put(&loose(&lift(), &[floor()])).unwrap();
    repo.put(&loose(&floor(), &[])).unwrap();
    repo.put_manifest(
        &Manifest {
            map: "lockout".into(),
            name: "lockout".into(),
            cache_type: 1,
            ..Default::default()
        },
        b"header",
    )
    .unwrap();
    let store = root.join("halo3");
    std::fs::create_dir_all(store.join("levels")).unwrap();
    std::fs::write(
        store.join("levels/guardian.toml"),
        "stem = \"guardian\"\nkind = \"multiplayer\"\nsource = \"disc\"\nsandbox = \"halo2\"\nscenario = 'scnr:halo3\\levels\\multi\\guardian\\guardian'\n",
    )
    .unwrap();
    let index = [
        line("scen", &lift().path, "guardian"),
        line("bitm", &floor().path, "guardian"),
        // A Halo 2 path the converter wrote a variant of is not listed.
        line("bipd", "objects\\characters\\elite\\elite", "guardian"),
    ];
    std::fs::write(store.join("index"), index.concat()).unwrap();
    std::fs::write(
        store.join("errors.txt"),
        format!(
            "error\tguardian\tbloc\t{}\tno Halo 2 form\t61\n",
            broken().path
        ),
    )
    .unwrap();
    t
}

#[test]
fn a_converted_tag_is_listed_with_its_level_and_an_error_blocks_with_its_reason() {
    let t = tree("cross-list");
    let c = Converted::read(&t.path("tags"));
    assert_eq!(c.tags.len(), 3, "{:?}", c.tags.keys().collect::<Vec<_>>());
    assert_eq!(c.tags[&lift()][0].map_name(), "halo3_guardian");
    let (a, why) = c.judge(&lift());
    assert_eq!(a, Availability::CheckRequired);
    assert!(why.contains("halo3_guardian"), "{why}");
    let (a, why) = c.judge(&broken());
    assert_eq!(a, Availability::Blocked);
    assert!(why.contains("no Halo 2 form"), "{why}");
    assert_eq!(
        c.judge(&key(b"scen", "halo3\\absent")).0,
        Availability::Blocked
    );
}

#[test]
fn the_donors_are_the_levels_with_the_tags_each_holds_cleanly() {
    let t = tree("cross-donors");
    let c = Converted::read(&t.path("tags"));
    let donors = c.donors();
    assert_eq!(donors.keys().collect::<Vec<_>>(), ["halo3_guardian"]);
    assert_eq!(donors["halo3_guardian"], BTreeSet::from([lift(), floor()]));
    // By stem or map name; a fault is the error with its reason.
    assert_eq!(
        c.clean_donor(&lift(), Some("guardian")).unwrap().map_name(),
        "halo3_guardian"
    );
    assert_eq!(
        c.clean_donor(&lift(), None).unwrap().map_name(),
        "halo3_guardian"
    );
    let e = c.clean_donor(&broken(), None).unwrap_err();
    assert!(e.contains("no Halo 2 form"), "{e}");
    assert!(c.clean_donor(&lift(), Some("zanzibar")).is_err());
}

#[test]
fn a_closure_adding_a_tag_that_did_not_convert_names_it() {
    let t = tree("cross-closure");
    let c = Converted::read(&t.path("tags"));
    let from = c.clean_donor(&lift(), None).unwrap().clone();
    let added = |tag: &str| ::workspace::reach::Reached {
        tag: tag.to_owned(),
        named_by: None,
        held: false,
        raw_bytes: 0,
        shared_pointers: 0,
        campaign_shared: 0,
    };
    let closure = Reach {
        tags: vec![added(&key_text(&lift())), added(&key_text(&broken()))],
        ..Reach::default()
    };
    let problems = c.closure_problems(&from, &closure);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].contains("crate: conversion error in halo3_guardian: no Halo 2 form"),
        "{problems:?}"
    );
}

#[test]
fn a_donation_is_labelled_with_its_level_and_goes_stale_with_the_store() {
    let t = tree("cross-donation");
    let root = t.path("tags");
    std::fs::write(root.join("halo3/revision"), "r1\n").unwrap();
    let c = Converted::read(&root);
    let from = c.clean_donor(&lift(), None).unwrap().clone();
    let donor = ::workspace::donor::find(&root, "halo3_guardian")
        .unwrap()
        .unwrap();
    let d = Donation::of(from, &donor, &lift());
    assert_eq!(d.label(), "from Halo 3 guardian (disc, converter 61)");
    assert_eq!((d.copy.as_deref(), d.sandbox.as_str()), (None, "halo2"));
    assert_eq!(d.json()["map_name"], "halo3_guardian");
    assert!(d.stale(&root).is_none());
    std::fs::write(root.join("halo3/revision"), "r2\n").unwrap();
    let why = d.stale(&root).unwrap();
    assert!(why.contains("count again"), "{why}");
}
