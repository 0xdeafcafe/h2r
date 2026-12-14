//! Real-data proof of the objects in the tag store (docs/games/h1/asset-store.md,
//! slice 4). Reads `$H1_ISO` (Xbox) or `$H1_CE_DIR` (the Custom Edition
//! `maps` folder with `bitmaps.map`, `sounds.map` and `loc.map` beside the
//! maps), and `$H2_DISC` for the Halo 2 base. The store is a temporary
//! directory; names and counts are printed.
//!
//! ```sh
//! H1_ISO=... H2_DISC=... cargo xtask test -p h1_objects --disc -E 'test(to_store_disc)'
//! H1_CE_DIR=... H2_DISC=... cargo xtask test -p h1_objects --disc -E 'test(to_store_disc)'
//! ```

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufReader, Cursor};
use std::path::PathBuf;

use h1_map::{Group, H1Map};
use h1_objects::base::Base;
use h1_objects::to_store::{BaseTemplates, to_store};
use h1_store::{LevelKind, Outcome, Source, SourceKind, Store};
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
    let disc = h1_map::disc::Disc::open(&mut iso).unwrap();
    // With the disc's bump palette, as the import opens it.
    disc.read_map(&mut iso, name).unwrap_or_else(|e| panic!("{name} on the disc: {e}"))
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
    assert!(seen.iter().all(h1_store::key::is_halo1));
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

#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and exported Halo 2 tags ($H2_TAGS)"]
fn a50_grunt_model_selects_both_torso_images_and_their_own_masks() {
    use tags::repo::{Body, TagKey, TagRepo, TagSource, Value};

    let h1 = disc_map("a50");
    let mut repo = TagRepo::gameplay(
        std::env::var_os("H2_TAGS").unwrap(),
        map::CacheType::Campaign,
    )
    .unwrap();
    let base = Base::from_repo(&mut repo).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let mut src = source(SourceKind::Disc, "a50");
    src.level = LevelKind::Campaign;
    let name = r"characters\grunt\grunt";
    to_store(
        &h1,
        &base,
        &mut h1_objects::to_store::RepoTemplates(&mut repo),
        &mut store,
        &src,
        &[(*b"bipd", name.to_owned())],
    )
    .unwrap();

    let mut references = |key: &TagKey| {
        let tag = store.repo().read(key).unwrap().unwrap();
        let Body::Tree(tree) = tag.body else {
            panic!("expected tree for {key}")
        };
        tree.nodes
            .into_iter()
            .flat_map(|node| node.fields)
            .filter_map(|(_, field)| {
                if let Value::Ref(key) = field {
                    Some(key)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    };
    let model = h1_store::key::key(map::FourCC(*b"mode"), name).unwrap();
    let materials = references(&model);
    for image in 0..2 {
        let material = format!(r"characters\grunt\shaders\grunt torso_permutation_{image}");
        let shader = h1_store::key::key(map::FourCC(*b"shad"), &material).unwrap();
        assert!(
            materials.contains(&shader),
            "{model} does not name {shader}"
        );
        let maps = references(&shader);
        for role in ["base", "changecolour"] {
            let bitmap =
                h1_store::key::key(map::FourCC(*b"bitm"), &format!("{material}_{role}")).unwrap();
            assert!(maps.contains(&bitmap), "{shader} does not name {bitmap}");
            references(&bitmap);
        }
    }
}

/// The bytes of the data field at `at` of a stored tag's root.
fn data_of(tree: &tags::repo::Tree, at: u32) -> Option<Vec<u8>> {
    tree.nodes[0].fields.iter().find_map(|(o, v)| match v {
        tags::repo::Value::Data(child) if *o == at => Some(tree.nodes[*child as usize].bytes.clone()),
        _ => None,
    })
}

#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn xbox_units_name_their_h1mv_entry_and_it_keeps_halo_1s_bytes() {
    use h1_contract::physics::entry::{self, Entry, Kind, Sources};
    use tags::repo::{Body, TagSource, Value};
    let base = h2_base();
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let mut entries = 0;
    let mut refused = Vec::new();
    let mut pelican = false;
    // Vehicles whose animation graph names suspension animations (the
    // tail part, `h1_contract::physics::tail`).
    let mut suspended = Vec::new();
    for stem in ["bloodgulch", "b30", "c10"] {
        let h1 = disc_map(stem);
        let src = source(SourceKind::Disc, stem);
        let matg = h1.tags().iter().find(|t| t.group == Group::new(b"matg")).unwrap();
        let matg = h1.tag_data(matg).unwrap();
        let units: Vec<_> =
            h1.tags().iter().filter(|t| t.group == Group::new(b"vehi") || t.group == Group::new(b"bipd")).collect();
        for t in units {
            let g = t.group.0.to_be_bytes();
            let r = match to_store(&h1, &base, &mut BaseTemplates(&base), &mut store, &src, &[(g, t.name.clone())]) {
                Ok(r) => r,
                Err(e) => {
                    println!("{stem}: {e}");
                    continue;
                }
            };
            let unit = r.roots[0].1.clone();
            let mv = h1_store::key::key(map::FourCC(entry::GROUP), &t.name).unwrap();
            let stored = TagSource::read(store.repo(), &unit).unwrap().unwrap();
            let Body::Tree(tree) = &stored.body else { panic!("{unit} is not a tree") };
            let root = &tree.nodes[0];
            if let Some((k, why)) = r.movement_errors.iter().find(|(k, _)| *k == mv) {
                // No entry, no mark; the error is the store's, for the key.
                assert_ne!(&root.bytes[entry::MARK_AT..entry::MARK_AT + 4], b"H1MV", "{unit}");
                assert!(store.errors_in(stem).iter().any(|(e, _)| *e == k), "{k}");
                refused.push(format!("{} ({why})", t.name));
                continue;
            }
            assert_eq!(&root.bytes[entry::MARK_AT..entry::MARK_AT + 4], b"H1MV", "{unit}");
            assert!(
                root.fields.iter().any(|(o, v)| *o == entry::ID_AT as u32 && *v == Value::Ref(mv.clone())),
                "{unit} names {mv}"
            );
            // The stored entry is the one built from Halo 1's bytes. A build
            // lays each data field's length and address; here the address
            // is the field's own offset.
            let stored = TagSource::read(store.repo(), &mv).unwrap().unwrap();
            let Body::Tree(tree) = &stored.body else { panic!("{mv} is not a tree") };
            let mut root = tree.nodes[0].bytes.clone();
            for at in entry::PARTS {
                let len = data_of(tree, at as u32).map_or(0, |d| d.len() as u32);
                root[at..at + 4].copy_from_slice(&len.to_le_bytes());
                root[at + 4..at + 8].copy_from_slice(&(at as u32).to_le_bytes());
            }
            let back = Entry::from_root(&root, &|_, at| data_of(tree, at)).unwrap();
            let d = h1.tag_data(t).unwrap();
            let named = |at: usize| {
                let id = u32::from_le_bytes(d[at + 12..at + 16].try_into().unwrap());
                (id != u32::MAX).then(|| h1.tag_data(h1.tag(h1_map::TagId(id)).unwrap()).unwrap())
            };
            let kind = if &g == b"vehi" { Kind::Vehicle } else { Kind::Biped };
            let graph = if kind == Kind::Vehicle { named(0x38) } else { None };
            let s = Sources { object: d, phys: named(0x80), model: named(0x28), matg, graph };
            let resolve = |b: h1_contract::physics::BlockField, stride: usize| {
                h1.block(h1_map::Block { count: b.count, address: b.address }, stride).ok()
            };
            assert_eq!(back, entry::from_halo1(kind, &s, &resolve).unwrap(), "{mv}");
            if kind == Kind::Vehicle && !back.read().unwrap().tail.suspension.is_empty() {
                suspended.push(t.name.clone());
            }
            entries += 1;
            pelican |= t.name.contains("pelican");
        }
    }
    println!("{entries} units with an entry; refused: {refused:#?}; suspension animations: {suspended:?}");
    assert!(suspended.iter().any(|n| n.contains("warthog")), "the warthog's graph names its suspension: {suspended:?}");
    assert!(entries > 0);
    // The census's positive-radius vehicles (every type 3) run 0x824b0, so
    // they have an entry like any other.
    assert!(pelican, "a pelican has an entry; refused: {refused:#?}");
    assert!(!refused.iter().any(|r| r.contains("pelican")), "{refused:#?}");
}
