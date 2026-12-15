//! Assets into the tag store (docs/games/h1/asset-store.md, "Assets into
//! the store"): invented maps for the key scheme, the references and the
//! named errors; the owner's disc and Custom Edition maps for the real
//! conversions (`#[ignore]`).

use std::collections::{BTreeMap, BTreeSet};

use h1_assets::sounds::convert::ConvertedSound;
use h1_assets::sounds::h1::{HEADER_LEN, PERMUTATION_LEN, PITCH_RANGE_LEN};
use h1_assets::sounds::looping::{H1_DETAIL, H1_LEN};
use h1_assets::store::{Ctx, Error};
use h1_convert::shad::StoreTemplates;
use h1_convert::store::{Env, to_store};
use h1_map::testing::{BASE, SCNR_ID, Spec, build_with_extra_tags, put};
use h1_map::{Group, H1Map};
use h1_store::{LevelKind, Outcome, Source, SourceKind, Store, key};
use tags::repo::{Body, TagKey, TagSource};

fn source(stem: &str) -> Source {
    Source {
        kind: SourceKind::Disc,
        stem: stem.into(),
        level: LevelKind::Multiplayer,
        file: None,
    }
}

fn spec(group: &'static [u8; 4], name: &'static str, len: usize) -> Spec {
    Spec {
        group,
        parent: None,
        name,
        data: Some(vec![0; len]),
    }
}

/// An invented map with a sound, a looping sound naming it, a lens naming
/// the fixture's bitmap, and the fixture's scenario, shader and text.
fn invented() -> H1Map {
    let mut fixture = build_with_extra_tags(
        &Default::default(),
        vec![
            spec(b"snd!", "sound\\engine_sample", 0x180),
            spec(b"lsnd", "sound\\engine", H1_LEN + H1_DETAIL),
            spec(b"lens", "weapons\\flare", 0xf0),
            spec(b"sky ", "sky\\empty\\empty", 0xd0),
        ],
    );
    let slot = fixture.data_at.len() - 4;
    let sound = fixture.data_at[slot].unwrap();
    let range = sound + HEADER_LEN;
    let perm = range + PITCH_RANGE_LEN;
    let address = |off: usize| BASE + (off - h1_map::HEADER_LEN) as u32;
    let f = &mut fixture.file;
    put(f, sound + 4, 13);
    put(f, sound + 0x7c, u32::MAX);
    put(f, sound + 0x98, 1);
    put(f, sound + 0x9c, address(range));
    put(f, range + 0x2c, 1);
    put(f, range + 0x3c, 1);
    put(f, range + 0x40, address(perm));
    f[perm + 0x2a..perm + 0x2c].copy_from_slice(&u16::MAX.to_le_bytes());
    put(f, perm + 0x40, 4);
    put(f, perm + 0x48, (perm + PERMUTATION_LEN) as u32);
    f[perm + PERMUTATION_LEN..][..4].copy_from_slice(&[1, 2, 3, 4]);

    let looping = fixture.data_at[slot + 1].unwrap();
    let detail = looping + H1_LEN;
    put(f, looping + 0x38, u32::MAX);
    put(f, looping + 0x48, 1);
    put(f, looping + 0x4c, address(detail));
    put(f, detail, Group::new(b"snd!").0);
    put(f, detail + 12, SCNR_ID + slot as u32);

    // The lens names the fixture's bitmap (tag 4) at +0x20; its
    // reflections block is empty.
    let lens = fixture.data_at[slot + 2].unwrap();
    put(f, lens + 0x20, Group::new(b"bitm").0);
    put(f, lens + 0x2c, SCNR_ID + 4);

    // The sky has no model, animation or fog and no lights.
    let sky = fixture.data_at[slot + 3].unwrap();
    for at in [0x0c, 0x1c, 0x98 + 0x0c] {
        put(f, sky + at, u32::MAX);
    }
    H1Map::from_decompressed(fixture.file).unwrap()
}

fn by_name<'m>(map: &'m H1Map, name: &str) -> &'m h1_map::Tag {
    map.tags().iter().find(|t| t.name == name).expect(name)
}

fn read(store: &mut Store, key: &TagKey) -> tags::repo::LooseTag {
    TagSource::read(store.repo(), key).unwrap().unwrap()
}

/// Every reference of a tag is a `halo1\` key or one of its listed Halo 2
/// templates; here every tag is checked against the store's own keys too.
fn refs_are_halo1_or_templates(tag: &tags::repo::LooseTag, templates: &[TagKey]) {
    for r in tag.references() {
        assert!(
            key::is_halo1(&r) || templates.contains(&r),
            "{} names {r}",
            tag.key
        );
    }
}

#[test]
fn sounds_lens_and_the_named_errors() {
    let map = invented();
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let src = source("tiny");
    let mut ctx = Ctx {
        store: &mut store,
        source: &src,
        map: &map,
    };
    let env = Env::new(&ctx, StoreTemplates::default()).unwrap();

    // A sound: one key, the header with no gestalt, its samples as payload.
    let snd = to_store(&mut ctx, by_name(&map, "sound\\engine_sample"), &env).unwrap();
    assert_eq!(snd.len(), 1);
    assert_eq!(snd[0].key.path, "halo1\\sound\\engine_sample");
    assert_eq!(&snd[0].key.group.0, b"snd!");
    assert_eq!(snd[0].outcome, Outcome::New);
    let tag = read(&mut store, &snd[0].key);
    let Body::Tree(t) = &tag.body else { panic!("alias") };
    assert_eq!(t.nodes[0].bytes.len(), 20);
    assert_eq!(t.raws.len(), 1, "the payload, which no field names");
    assert!(t.nodes[0].fields.is_empty());
    let payload = store.repo().raw_by_hash(&tags::repo::hex(&t.raws[0].hash)).unwrap();
    let sound = ConvertedSound::from_payload(&payload).unwrap();
    assert_eq!(sound.ranges[0].permutations[0].chunks, vec![vec![1, 2, 3, 4]]);

    // A looping sound names that sound by key.
    let mut ctx = Ctx {
        store: &mut store,
        source: &src,
        map: &map,
    };
    let lsnd = to_store(&mut ctx, by_name(&map, "sound\\engine"), &env).unwrap();
    assert_eq!(lsnd[0].key.path, "halo1\\sound\\engine");
    let tag = read(&mut store, &lsnd[0].key);
    assert_eq!(tag.references(), vec![snd[0].key.clone()]);
    refs_are_halo1_or_templates(&tag, &[]);

    // A lens names its bitmap by key.
    let mut ctx = Ctx {
        store: &mut store,
        source: &src,
        map: &map,
    };
    let lens = to_store(&mut ctx, by_name(&map, "weapons\\flare"), &env).unwrap();
    assert_eq!(&lens[0].key.group.0, b"lens");
    let tag = read(&mut store, &lens[0].key);
    assert_eq!(
        tag.references(),
        vec![key::key("bitm".parse().unwrap(), "levels\\test\\tiny\\bitmaps\\floor").unwrap()]
    );

    // A sky: its key, and the model's nearest surface (none here) as the
    // payload its map build picks the model scale from.
    let mut ctx = Ctx {
        store: &mut store,
        source: &src,
        map: &map,
    };
    let sky = to_store(&mut ctx, by_name(&map, "sky\\empty\\empty"), &env).unwrap();
    assert_eq!(sky[0].key.path, "halo1\\sky\\empty\\empty");
    assert_eq!(&sky[0].key.group.0, b"sky ");
    let tag = read(&mut store, &sky[0].key);
    assert!(tag.references().is_empty());
    let Body::Tree(t) = &tag.body else { panic!("alias") };
    let payload = store.repo().raw_by_hash(&tags::repo::hex(&t.raws[0].hash)).unwrap();
    assert_eq!(h1_assets::sky::store::nearest_of(&payload), None);

    // A group no converter of this slice handles is a named error, with the
    // map, the group and the path, recorded for the key; nothing is put in
    // its place.
    let mut ctx = Ctx {
        store: &mut store,
        source: &src,
        map: &map,
    };
    let scnr = by_name(&map, "levels\\test\\tiny\\tiny");
    let e = to_store(&mut ctx, scnr, &env).unwrap_err();
    assert!(matches!(e, Error::Unhandled { .. }), "{e}");
    let text = e.to_string();
    assert!(
        text.contains("tiny") && text.contains("scnr") && text.contains("levels\\test\\tiny\\tiny"),
        "{text}"
    );
    let errors = store.errors_in("tiny");
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].0.path, "halo1\\levels\\test\\tiny\\tiny");
    assert_eq!(store.keys().filter(|k| &k.group.0 == b"scnr").count(), 0);

    // A shader whose definition is not read is a named error too, not a
    // Halo 2 shader.
    let mut ctx = Ctx {
        store: &mut store,
        source: &src,
        map: &map,
    };
    let e = to_store(&mut ctx, by_name(&map, "levels\\test\\tiny\\shaders\\floor"), &env).unwrap_err();
    assert!(matches!(e, Error::Convert { .. }), "{e}");
    assert!(e.to_string().contains("senv"), "{e}");
}

/// Two tags that give nothing are not errors: a shader Halo 1 draws as
/// nothing makes no `shad`, and a graph with no nodes of its own is left to
/// the object that animates it (it needs that model's skeleton).
#[test]
fn a_shader_that_draws_nothing_and_a_nodeless_graph_are_not_errors() {
    let names = ["Levels\\Test\\Tiny\\Shaders\\Glass Tint", "Vehicles\\Warthog\\Warthog"];
    let fixture = build_with_extra_tags(
        &Default::default(),
        vec![spec(b"sotr", names[0], 0x100), spec(b"antr", names[1], 0x100)],
    );
    let map = H1Map::from_decompressed(fixture.file).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let src = source("tiny");
    let mut ctx = Ctx {
        store: &mut store,
        source: &src,
        map: &map,
    };
    let env = Env::new(&ctx, StoreTemplates::default()).unwrap();
    for name in names {
        let put = to_store(&mut ctx, by_name(&map, name), &env).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(put.is_empty(), "{name}: no tag is made");
    }
    assert!(store.errors_in("tiny").is_empty(), "{:?}", store.errors_in("tiny"));
}

// ---- the owner's maps ---------------------------------------------------

/// Converts every tag of `map` the slice handles. Returns the outcomes by
/// key and the named errors by group with their first message.
struct Census {
    new: usize,
    reused: usize,
    variant: usize,
    disc_wins: usize,
    errors: BTreeMap<String, (usize, String)>,
    ok_groups: BTreeSet<String>,
}

fn convert_map(store: &mut Store, src: &Source, map: &H1Map) -> Census {
    let mut census = Census {
        new: 0,
        reused: 0,
        variant: 0,
        disc_wins: 0,
        errors: BTreeMap::new(),
        ok_groups: BTreeSet::new(),
    };
    let mut ctx = Ctx {
        store,
        source: src,
        map,
    };
    let env = Env::new(&ctx, StoreTemplates::default()).expect("skies read");
    for tag in map.tags() {
        if h1_convert::store::h2_group(tag.group).is_none() {
            continue;
        }
        match to_store(&mut ctx, tag, &env) {
            Ok(v) => {
                census.ok_groups.insert(tag.group.to_string());
                for s in v {
                    match s.outcome {
                        Outcome::New => census.new += 1,
                        Outcome::Reused { .. } => census.reused += 1,
                        Outcome::Variant(_) => census.variant += 1,
                        Outcome::DiscWins => census.disc_wins += 1,
                    }
                }
            }
            Err(e) => {
                // A named error carries the map and the tag.
                let text = e.to_string();
                assert!(text.contains(&src.stem) && text.contains(&tag.name), "{text}");
                let slot = census.errors.entry(tag.group.to_string()).or_default();
                slot.0 += 1;
                if slot.1.is_empty() {
                    slot.1 = text;
                }
            }
        }
    }
    census
}

/// Prints the census, and appends it to `$H1_STORE_REPORT` when that names
/// a file (a passing test prints nothing).
fn report(name: &str, c: &Census) {
    let mut text = format!(
        "{name}: new {} reused {} variant {} disc-wins {}\n",
        c.new, c.reused, c.variant, c.disc_wins
    );
    for (g, (n, first)) in &c.errors {
        text.push_str(&format!("  {g}: {n} error(s), first: {first}\n"));
    }
    eprint!("{text}");
    if let Some(path) = std::env::var_os("H1_STORE_REPORT") {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        f.write_all(text.as_bytes()).unwrap();
    }
}

/// What every converted tag of the store names is a `halo1\` key or a Halo
/// 2 template the converters list (shader stems and default bitmaps).
fn store_refs_are_listed(store: &mut Store) {
    let templates: BTreeSet<TagKey> = h1_convert::shad::LAYOUTS
        .iter()
        .map(|l| TagKey::new("stem".parse().unwrap(), l.stem))
        .chain(
            h1_convert::shad::Fixed::ALL
                .iter()
                .map(|f| TagKey::new("bitm".parse().unwrap(), f.path())),
        )
        .chain(std::iter::once(TagKey::new(
            "vrtx".parse().unwrap(),
            h1_convert::shad::program::glass::GLASS_VERTEX,
        )))
        .collect();
    let keys: Vec<TagKey> = store.keys().cloned().collect();
    for k in keys {
        assert!(key::is_halo1(&k), "{k}");
        let tag = read(store, &k);
        for r in tag.references() {
            assert!(key::is_halo1(&r) || templates.contains(&r), "{k} names {r}");
        }
    }
}

fn disc() -> xiso::Xiso<std::io::BufReader<std::fs::File>> {
    let path = std::env::var("H1_ISO").expect("set H1_ISO to the Halo 1 disc");
    let f = std::fs::File::open(path).expect("H1_ISO opens");
    xiso::Xiso::open(std::io::BufReader::new(f)).expect("an XDVDFS image")
}

/// One disc map's assets convert, and a second map adds only its new keys:
/// what it shares is reused (same content), not stored again.
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn disc_assets_convert_and_a_second_map_adds_only_new_keys() {
    let mut iso = disc();
    let d = h1_map::disc::Disc::open(&mut iso).unwrap();
    let sources: Vec<Source> = h1_store::sources::disc_sources(&d)
        .unwrap()
        .into_iter()
        .filter(|s| s.level == LevelKind::Multiplayer)
        .take(2)
        .collect();
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let mut seen: BTreeSet<TagKey> = BTreeSet::new();
    for (n, src) in sources.iter().enumerate() {
        // With the disc's bump palette, as the import opens it.
        let map = d.read_map(&mut iso, &src.stem).unwrap();
        let c = convert_map(&mut store, src, &map);
        report(&src.stem, &c);
        assert!(c.ok_groups.contains("bitm"), "bitmaps convert");
        let now: BTreeSet<TagKey> = store.keys().cloned().collect();
        assert_eq!(now.len(), seen.len() + c.new, "{}: only new keys are added", src.stem);
        if n > 0 {
            assert!(c.reused > 0, "a second map shares assets with the first");
        }
        seen = now;
    }
    store_refs_are_listed(&mut store);
}

/// Custom Edition maps, from `$H1_CE_DIR` (`bitmaps.map`, `sounds.map` and
/// `loc.map` beside them): dangercanyon, then timberland, which adds only
/// its new keys.
#[test]
#[ignore = "reads the Custom Edition maps ($H1_CE_DIR)"]
fn ce_assets_convert_and_the_second_map_adds_only_new_keys() {
    let dir = std::path::PathBuf::from(
        std::env::var_os("H1_CE_DIR").expect("H1_CE_DIR names the Custom Edition maps"),
    );
    let all = h1_store::sources::ce_sources(&dir).unwrap();
    let store_dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(store_dir.path()).unwrap();
    let mut seen: BTreeSet<TagKey> = BTreeSet::new();
    for (n, stem) in ["dangercanyon", "timberland"].iter().enumerate() {
        let src = all.iter().find(|s| s.stem == *stem).expect(stem).clone();
        let map = H1Map::open_ce(src.file.as_ref().unwrap(), &dir).unwrap();
        let c = convert_map(&mut store, &src, &map);
        report(stem, &c);
        assert!(c.ok_groups.contains("bitm"), "bitmaps convert");
        let now: BTreeSet<TagKey> = store.keys().cloned().collect();
        assert_eq!(now.len(), seen.len() + c.new, "{stem}: only new keys are added");
        if n > 0 {
            assert!(c.reused > 0, "a second map shares assets with the first");
        }
        seen = now;
    }
    store_refs_are_listed(&mut store);
}




/// Hang 'Em High's lamp shader through the store's route (`to_store`, as
/// `h2 import halo1` puts it): the stored `shad`'s parameter element
/// (`+0x0c`, `0x50` bytes) carries the radiosity emission, colour at
/// `+0x10` and `lightmap_emission` 50 (power 100 times 0.5) at `+0x1c`
/// (docs/engine/native-render/h1-shaders.md, "Radiosity emitters").
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn hangemhighs_lamp_shad_is_stored_with_its_emission() {
    let mut iso = disc();
    let d = h1_map::disc::Disc::open(&mut iso).unwrap();
    let src = h1_store::sources::disc_sources(&d).unwrap().into_iter().find(|s| s.stem == "hangemhigh").unwrap();
    let map = d.read_map(&mut iso, &src.stem).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let mut ctx = Ctx { store: &mut store, source: &src, map: &map };
    let env = Env::new(&ctx, StoreTemplates::default()).expect("skies read");
    let tag = by_name(&map, r"levels\test\hangemhigh\shaders\hangemhigh blue light");
    let stored = to_store(&mut ctx, tag, &env).unwrap();
    let key = stored.iter().map(|s| s.key.clone()).find(|k| k.to_string().ends_with(".shad")).expect("a shad");
    let loose = read(&mut store, &key);
    let Body::Tree(t) = &loose.body else { panic!("a tree") };
    let f = |b: &[u8], at: usize| f32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    let params: Vec<_> = t.nodes.iter().filter(|n| n.size == 0x50 && n.count == 1).collect();
    eprintln!("{key}: {} nodes of 0x50: {:?}", params.len(), params.iter().map(|n| (f(&n.bytes, 0x10), f(&n.bytes, 0x1c))).collect::<Vec<_>>());
    assert!(params.iter().any(|n| f(&n.bytes, 0x1c) == 50.0 && (f(&n.bytes, 0x10) - 0.604).abs() < 1e-3));
}
