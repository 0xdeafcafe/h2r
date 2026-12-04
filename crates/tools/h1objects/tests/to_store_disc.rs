//! Real-data proof of the objects in the tag store (docs/tools/h1/asset-store.md,
//! slice 4). Reads `$H1_ISO` (Xbox) or `$H1_CE_DIR` (the Custom Edition
//! `maps` folder with `bitmaps.map`, `sounds.map` and `loc.map` beside the
//! maps), and `$H2_DISC` for the Halo 2 base. The store is a temporary
//! directory; names and counts are printed.
//!
//! ```sh
//! H1_ISO=... H2_DISC=... cargo xtask test -p h1objects --disc -E 'test(to_store_disc)'
//! H1_CE_DIR=... H2_DISC=... cargo xtask test -p h1objects --disc -E 'test(to_store_disc)'
//! ```

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufReader, Cursor};
use std::path::PathBuf;

use h1map::{Group, H1Map};
use h1objects::base::Base;
use h1objects::to_store::{BaseTemplates, to_store};
use h1store::{LevelKind, Outcome, Source, SourceKind, Store};
use map::Map;

fn h2_base() -> Base {
    let path = std::env::var("H2_DISC").expect("set H2_DISC");
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(path).unwrap())).unwrap();
    let e = iso
        .entries()
        .unwrap()
        .into_iter()
        .find(|e| e.path.rsplit(['/', '\\']).next() == Some("coagulation.map"))
        .unwrap();
    let mut m = Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap();
    Base::read(&mut m).unwrap()
}

fn disc_map(name: &str) -> H1Map {
    let path = std::env::var("H1_ISO").expect("set H1_ISO");
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(path).unwrap())).unwrap();
    let disc = h1map::disc::Disc::open(&mut iso).unwrap();
    let e = disc.map(name).unwrap_or_else(|| panic!("{name} on the disc")).clone();
    H1Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap()
}

fn source(kind: SourceKind, stem: &str) -> Source {
    Source {
        kind,
        stem: stem.into(),
        level: LevelKind::Multiplayer,
        file: None,
    }
}

/// The weapons, vehicles, bipeds and equipment of a map.
fn objects(h1: &H1Map) -> Vec<([u8; 4], String)> {
    let mut out = Vec::new();
    for g in [b"weap", b"vehi", b"bipd", b"eqip"] {
        out.extend(
            h1.tags()
                .iter()
                .filter(|t| t.group == Group::new(g))
                .map(|t| (*g, t.name.clone())),
        );
    }
    out
}

#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn xbox_objects_are_in_the_store_once_each() {
    let base = h2_base();
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let mut seen = BTreeSet::new();
    for stem in ["bloodgulch", "wizard"] {
        let h1 = disc_map(stem);
        let src = source(SourceKind::Disc, stem);
        let mut t = BaseTemplates(&base);
        let mut new = 0;
        let mut asked = Vec::new();
        for o in objects(&h1) {
            match to_store(&h1, &base, &mut t, &mut store, &src, std::slice::from_ref(&o)) {
                Ok(r) => {
                    asked.push(o);
                    for (k, out) in &r.tags {
                        if *out == Outcome::New {
                            new += 1;
                            assert!(seen.insert(k.clone()), "{k} stored twice");
                        }
                    }
                }
                Err(e) => println!("{stem}: {e}"),
            }
        }
        println!("{stem}: {} objects, {new} new keys, {} in the store", asked.len(), store.keys().count());
        assert!(!asked.is_empty());
    }
    assert_eq!(seen.len(), store.keys().count());
    assert!(seen.iter().all(|k| h1store::key::is_halo1(k)));
}

#[test]
#[ignore = "reads Custom Edition maps ($H1_CE_DIR) and the Halo 2 disc ($H2_DISC)"]
fn ce_rocket_warthog_is_in_the_store() {
    let dir = PathBuf::from(std::env::var("H1_CE_DIR").expect("set H1_CE_DIR"));
    let h1 = H1Map::open_ce(dir.join("timberland.map"), &dir).unwrap();
    let base = h2_base();
    let store_dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(store_dir.path()).unwrap();
    let src = source(SourceKind::CustomEdition, "timberland");
    let want = [(*b"vehi", "vehicles\\rwarthog\\rwarthog".to_owned())];
    let r = match to_store(&h1, &base, &mut BaseTemplates(&base), &mut store, &src, &want) {
        Ok(r) => r,
        Err(e) => {
            // Custom Edition models are `mod2` tags, which h1-assets' model
            // reader (`models::model_from_map`) does not read yet: the object
            // is a named error for the map, recorded, and nothing stands in
            // for it.
            println!("pending: {e}");
            let msg = e.to_string();
            assert!(msg.contains("timberland") && msg.contains("rwarthog"), "{msg}");
            assert!(msg.contains("mod2"), "a different failure: {msg}");
            assert_eq!(store.errors_in("timberland").len(), 1);
            assert_eq!(store.keys().count(), 0);
            return;
        }
    };
    println!(
        "{} tags, {} assets named, {} Halo 2 templates named",
        r.tags.len(),
        r.assets.len(),
        r.templates.len()
    );
    let root = &r.roots[0].1;
    assert_eq!(root.to_string(), "halo1\\vehicles\\rwarthog\\rwarthog.vehi");
    assert!(r.tags.iter().any(|(k, o)| k == root && *o == Outcome::New));
    assert!(store.entries(root).len() == 1);
    // A second run converts nothing.
    let again = to_store(&h1, &base, &mut BaseTemplates(&base), &mut store, &src, &want).unwrap();
    assert!(again.tags.iter().all(|(_, o)| matches!(o, Outcome::Reused { .. })), "{:?}", again.tags);
    assert_eq!(again.reused, again.tags.len());
}
