//! `to_store` on invented tags and maps. The real maps are
//! `tests/to_store_disc.rs`.

use std::io::Cursor;

use h1_map::testing::{Opts, build};
use map::build::{Block, TagPayload, TagSet};
use map::{CacheType, Map};
use tag_repo_build::lay;

use super::*;
use crate::Converted;
use crate::convert::{looping, sound};

const SMG: &str = "objects\\weapons\\rifle\\smg\\smg";

/// A Halo 2 base with one weapon tag, `SMG`.
fn base() -> Base {
    let mut set = TagSet::new(CacheType::Multiplayer, "h2base", "invented\\h2base");
    set.add_group(FourCC(*b"weap"), None, None);
    set.add_tag(FourCC(*b"weap"), SMG, TagPayload::Built(Block::zeroed(0x20)))
        .unwrap();
    let (bytes, _) = set.build().unwrap();
    let mut map = Map::from_reader(Cursor::new(bytes)).unwrap();
    Base::read(&mut map).unwrap()
}

fn h1() -> H1Map {
    let b = build(&Opts::default());
    H1Map::from_decompressed(b.file).unwrap()
}

fn src(kind: h1_store::SourceKind, stem: &str) -> Source {
    Source {
        kind,
        stem: stem.into(),
        level: h1_store::LevelKind::Multiplayer,
        file: None,
    }
}

fn converted(group: &[u8; 4], build: impl FnOnce(&mut Block)) -> Converted {
    let mut root = Block::zeroed(0x40);
    build(&mut root);
    Converted {
        group: FourCC(*group),
        root,
        raw: Vec::new(),
    }
}

fn looping_named(name: &str) -> h1_assets::sounds::looping::Looping {
    h1_assets::sounds::looping::Looping {
        name: name.into(),
        flags: 0,
        min_distance: 1.0,
        max_distance: 0.0,
        tracks: Vec::new(),
        details: Vec::new(),
        sounds: Vec::new(),
        notes: Vec::new(),
    }
}

/// A tree of an `hlmt` over a `mode` (an asset), a template of the base, a
/// sound, a string and some data, and a `weap` naming a looping sound and
/// itself.
fn tree(base: &Base) -> Tree {
    let smg = base.find(b"weap", SMG).unwrap();
    Tree {
        tags: vec![
            ("invented\\a".into(), converted(b"mode", |_| {})),
            (
                "invented\\b".into(),
                converted(b"hlmt", |r| {
                    r.tag_ref(0, local(0));
                    r.tag_ref(8, smg);
                    r.tag_ref(16, TagId::NULL);
                    r.tag_id(24, local(0));
                    r.tag_ref(28, sound(0));
                    r.string_id(36, "marker");
                    r.data(40, Block::new(vec![1, 2, 3]));
                    r.block(48, 2, Block::new(vec![7; 8]));
                }),
            ),
            (
                "invented\\c".into(),
                converted(b"weap", |r| {
                    r.tag_ref(0, crate::convert::local(1));
                    r.tag_ref(8, looping(0));
                    r.tag_id(16, h1_assets::models::SELF_ID);
                }),
            ),
        ],
        sounds: vec![("invented\\hit".into(), h1_assets::sounds::ConvertedSound {
            header: [0; 0x14],
            playback: [0; 0x38],
            scale: [0; 0x14],
            ranges: Vec::new(),
            promotion: None,
        })],
        loops: vec![looping_named("invented\\wind")],
        ..Tree::default()
    }
}

fn local(k: usize) -> TagId {
    crate::convert::local(k)
}

fn loose_of(base: &Base, tree: &Tree, i: usize) -> (LooseTag, Refs) {
    let keys = tree_keys(tree).unwrap();
    let r = Resolver { tree, keys: &keys, base };
    let mut refs = Refs::default();
    let c = &tree.tags[i].1;
    let (t, _) = to_loose(&keys[i], &c.root, &c.raw, &r, &mut refs).unwrap();
    (t, refs)
}

#[test]
fn keys_follow_the_tag_path_scheme() {
    let b = base();
    let keys = tree_keys(&tree(&b)).unwrap();
    let s: Vec<String> = keys.iter().map(|k| k.to_string()).collect();
    assert_eq!(
        s,
        [
            "halo1\\invented\\a.mode",
            "halo1\\invented\\b.hlmt",
            "halo1\\invented\\c.weap"
        ]
    );
    // Halo 1 paths are case-insensitive: one key whatever the spelling.
    let mut t = tree(&b);
    t.tags[0].0 = "Invented\\Upper_permutation_0_Base".into();
    assert_eq!(
        tree_keys(&t).unwrap()[0].to_string(),
        "halo1\\invented\\upper_permutation_0_base.mode"
    );
    // A name that is no Halo 1 path is the store's named error.
    let mut t = tree(&b);
    t.tags[0].0 = "invented/slash".into();
    assert!(matches!(
        tree_keys(&t),
        Err(Error::Store(h1_store::Error::BadPath { .. }))
    ));
}

#[test]
fn every_ref_is_a_halo1_key_or_a_listed_template() {
    let b = base();
    let t = tree(&b);
    let (hlmt, refs) = loose_of(&b, &t, 1);
    let assets: Vec<String> = refs.assets.iter().map(|k| k.to_string()).collect();
    assert_eq!(assets, ["halo1\\invented\\a.mode", "halo1\\invented\\hit.snd!"]);
    assert_eq!(
        refs.templates.iter().map(|k| k.to_string()).collect::<Vec<_>>(),
        [format!("{SMG}.weap")]
    );
    for k in hlmt.references() {
        assert!(
            key::is_halo1(&k) || refs.templates.contains(&k),
            "{k} is neither a halo1 key nor a listed template"
        );
    }
    let (weap, refs) = loose_of(&b, &t, 2);
    assert!(refs.templates.is_empty());
    assert_eq!(
        refs.assets.iter().map(|k| k.to_string()).collect::<Vec<_>>(),
        ["halo1\\invented\\wind.lsnd"]
    );
    // The tag's own datum is its own key.
    assert!(weap.references().contains(&TagKey::new(
        FourCC(*b"weap"),
        "halo1\\invented\\c"
    )));
    // Null stays null, in both words.
    let node = &hlmt.tree().unwrap().nodes[0];
    assert_eq!(&node.bytes[16..24], &[0xff; 8]);
}

#[test]
fn fields_are_zero_in_the_bytes_and_the_tree_lays_out() {
    let b = base();
    let t = tree(&b);
    let (h, _) = loose_of(&b, &t, 1);
    let tree = h.tree().unwrap();
    let root = &tree.nodes[0];
    let at = |o: u32| root.fields.iter().find(|f| f.0 == o).map(|f| &f.1);
    assert!(matches!(at(4), Some(Value::Ref(k)) if k.path == "halo1\\invented\\a"));
    assert!(matches!(at(12), Some(Value::Ref(k)) if k.path == SMG));
    assert!(matches!(at(24), Some(Value::Ref(_))));
    assert_eq!(at(36), Some(&Value::String("marker".into())));
    let Some(Value::Data(d)) = at(40) else {
        panic!("data")
    };
    assert_eq!(tree.nodes[*d as usize].bytes, [1, 2, 3]);
    let Some(Value::Block(c)) = at(48) else {
        panic!("block")
    };
    let child = &tree.nodes[*c as usize];
    assert_eq!((child.count, child.size, child.bytes.len()), (2, 4, 8));
    assert_eq!(&root.bytes[48..52], &2u32.to_le_bytes(), "a block keeps its count");
    assert_eq!(&root.bytes[52..56], &[0; 4]);
    assert_eq!(&root.bytes[4..8], &[0; 4]);
    lay(&h.key, tree).unwrap();
}

#[test]
fn what_a_loose_tag_cannot_hold_is_a_named_error() {
    let b = base();
    let t = tree(&b);
    let keys = tree_keys(&t).unwrap();
    let r = Resolver { tree: &t, keys: &keys, base: &b };
    let err = |c: &Converted| {
        to_loose(&keys[1], &c.root, &c.raw, &r, &mut Refs::default())
            .unwrap_err()
            .to_string()
    };
    // A local raw resource (a graph's animation data) is stored beside
    // the tag; one in a shared cache is refused.
    let mut c = converted(b"hlmt", |r| {
        r.raw(0, RawRef::Local(map::build::RawId(0)));
    });
    c.raw.push((vec![1, 2, 3], 4));
    let (t1, bytes) = to_loose(&keys[1], &c.root, &c.raw, &r, &mut Refs::default()).unwrap();
    assert_eq!(bytes, vec![vec![1, 2, 3]]);
    let Body::Tree(tr) = &t1.body else { panic!("tree") };
    assert_eq!(tr.raws.len(), 1);
    assert!(tr.nodes[0].fields.iter().any(|(o, v)| *o == 0 && matches!(v, Value::Raw(0))));
    let c = converted(b"hlmt", |r| {
        r.raw(
            0,
            RawRef::External {
                file: map::ResourceFile::Shared,
                offset: 0,
            },
        );
    });
    let e = err(&c);
    assert!(e.contains("halo1\\invented\\b.hlmt") && e.contains("a raw resource"), "{e}");
    // A datum no tree, sound or base tag has: never nulled.
    let c = converted(b"hlmt", |r| {
        r.tag_ref(0, TagId(0x1234_5678));
    });
    assert!(err(&c).contains("no tag of the tree or the base"));
}

#[test]
fn an_unhandled_group_is_a_named_error_for_the_map() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let b = base();
    let e = to_store(
        &h1(),
        &b,
        &mut BaseTemplates(&b),
        &mut store,
        &src(h1_store::SourceKind::Disc, "mapx"),
        &[(*b"bitm", "invented\\picture".into())],
    )
    .unwrap_err();
    let Error::Store(h1_store::Error::Unhandled { map, key }) = &e else {
        panic!("{e}")
    };
    assert_eq!(map, "mapx");
    assert_eq!(key.to_string(), "halo1\\invented\\picture.bitm");
    assert!(e.to_string().contains("mapx") && e.to_string().contains("picture"));
    assert_eq!(store.errors_in("mapx").len(), 1);
    // No Halo 2 tag took its place: nothing was stored.
    assert_eq!(store.keys().count(), 0);
}

#[test]
fn a_missing_halo1_tag_is_named_with_its_map() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let b = base();
    let e = to_store(
        &h1(),
        &b,
        &mut BaseTemplates(&b),
        &mut store,
        &src(h1_store::SourceKind::Disc, "mapx"),
        &[(*b"weap", "invented\\gun".into())],
    )
    .unwrap_err();
    assert!(
        matches!(&e, Error::Convert { map, tag, .. } if map == "mapx" && tag.contains("invented\\gun")),
        "{e}"
    );
}

#[test]
fn a_tree_is_stored_once_and_a_second_map_adds_nothing() {
    let b = base();
    let h = h1();
    // The fixture's first named tag stands for the Halo 1 source.
    let name = h.tags().iter().find(|t| !t.name.is_empty()).unwrap().name.clone();
    let smg = b.find(b"weap", SMG).unwrap();
    let make = || Tree {
        tags: vec![(name.clone(), converted(b"hlmt", |r| {
            r.tag_ref(0, smg);
        }))],
        ..Tree::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let run = |store: &mut Store, kind, stem| {
        put_tree(
            &h,
            &b,
            &mut Fixed,
            store,
            &src(kind, stem),
            &[],
            &[],
            None,
            make(),
        )
        .unwrap()
    };
    let a = run(&mut store, h1_store::SourceKind::Disc, "one");
    assert_eq!(a.tags.len(), 1);
    assert_eq!(a.tags[0].1, Outcome::New);
    assert_eq!(a.templates.len(), 1);
    let again = run(&mut store, h1_store::SourceKind::Disc, "two");
    assert_eq!((again.reused, again.tags.len()), (1, 1));
    assert_eq!(again.tags[0].1, Outcome::Reused { variant: None });
    // The disc has the key: a Custom Edition map adds nothing.
    let ce = run(&mut store, h1_store::SourceKind::CustomEdition, "ce");
    assert_eq!(ce.disc_wins, 1);
    assert_eq!(ce.tags[0].1, Outcome::DiscWins);
    assert_eq!(store.keys().count(), 1);
}

/// Every template is there, with the same content.
struct Fixed;

impl Templates for Fixed {
    fn hash(&mut self, _: &TagKey) -> Result<Option<[u8; 32]>> {
        Ok(Some([1; 32]))
    }
}

/// A graph with no nodes of its own is stored with the object that
/// animates it (the asset stage cannot convert it without that model's
/// skeleton); a model of the tree stays the asset stage's.
#[test]
fn a_nodeless_graph_is_stored_by_the_object_stage() {
    use h1_map::testing::{Spec, build_with_extra_tags};
    let name = "Vehicles\\Warthog\\Warthog";
    let f = build_with_extra_tags(
        &Opts::default(),
        vec![Spec {
            group: b"antr",
            parent: None,
            name,
            data: Some(vec![0; 0x100]),
        }],
    );
    let h = H1Map::from_decompressed(f.file).unwrap();
    let b = base();
    let tree = Tree {
        tags: vec![
            (name.into(), converted(b"jmad", |_| {})),
            (name.into(), converted(b"mode", |_| {})),
        ],
        ..Tree::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let report = put_tree(
        &h,
        &b,
        &mut Fixed,
        &mut store,
        &src(h1_store::SourceKind::Disc, "mapx"),
        &[],
        &[],
        None,
        tree,
    )
    .unwrap();
    let stored: Vec<String> = report.tags.iter().map(|(k, _)| k.to_string()).collect();
    assert_eq!(stored, ["halo1\\vehicles\\warthog\\warthog.jmad"]);
    assert_eq!(
        report.assets.iter().map(|k| k.to_string()).collect::<Vec<_>>(),
        ["halo1\\vehicles\\warthog\\warthog.mode"]
    );
}

/// The asset pass stores the native spla. An hlmt still needs the separate
/// shad the object converter built for the shield, even without a level.
#[test]
fn the_elite_shield_instance_is_stored_with_its_model() {
    use h1_map::testing::{Spec, build_with_extra_tags};
    let shield = r"characters\elite\shaders\shield plasma";
    let f = build_with_extra_tags(
        &Opts::default(),
        vec![Spec {
            group: b"spla",
            parent: Some(b"shdr"),
            name: shield,
            data: Some(vec![0; 0x100]),
        }],
    );
    let h = H1Map::from_decompressed(f.file).unwrap();
    let b = base();
    let tree = Tree {
        tags: vec![
            (shield.into(), converted(b"shad", |r| {
                r.tag_ref(0, local(1));
            })),
            (shield.into(), converted(b"stem", |_| {})),
            (shield.into(), converted(b"hlmt", |r| {
                r.tag_ref(0, local(0));
            })),
            (r"levels\test\tiny\shaders\floor".into(), converted(b"shad", |_| {})),
        ],
        ..Tree::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let report = put_tree(
        &h,
        &b,
        &mut Fixed,
        &mut store,
        &src(h1_store::SourceKind::Disc, "mapx"),
        &[],
        &[],
        None,
        tree,
    )
    .unwrap();
    let root = key::key(FourCC(*b"hlmt"), shield).unwrap();
    let closure = tags::repo::closure(store.repo(), &[root]).unwrap();
    assert!(closure.missing.is_empty(), "{:?}", closure.missing);
    assert_eq!(closure.tags.len(), 3);
    assert_eq!(report.tags.len(), 3, "ordinary shader stays with the asset pass");
}

/// Like the Grunt's two torso images. Conversion builds the image pairs,
/// then their shader instances, then the model and finally its owner.
#[test]
fn stored_model_keeps_each_permutations_base_and_colour_mask() {
    let h = h1();
    let b = base();
    let name = &h.tags().iter().find(|t| !t.name.is_empty()).unwrap().name;
    let mut tree = Tree::default();
    for image in 0..2 {
        let material = format!(r"{name}\torso_permutation_{image}");
        for role in ["base", "changecolour"] {
            tree.tags
                .push((format!("{material}_{role}"), converted(b"bitm", |_| {})));
        }
        tree.material_variants.insert(local(tree.tags.len()));
        tree.tags.push((
            material,
            converted(b"shad", |r| {
                r.tag_id(0, local(3 * image));
                r.tag_id(4, local(3 * image + 1));
            }),
        ));
    }
    tree.material_variants.insert(local(6));
    tree.tags.push((
        name.clone(),
        converted(b"mode", |r| {
            r.tag_ref(0, local(2));
            r.tag_ref(8, local(5));
        }),
    ));
    tree.tags.push((
        name.clone(),
        converted(b"hlmt", |r| {
            r.tag_ref(0, local(6));
        }),
    ));
    let keys = tree_keys(&tree).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    put_tree(
        &h,
        &b,
        &mut Fixed,
        &mut store,
        &src(h1_store::SourceKind::Disc, "mapx"),
        &[],
        &[],
        Some(name),
        tree,
    )
    .unwrap();
    let closure = tags::repo::closure(store.repo(), &[keys[7].clone()]).unwrap();
    assert!(closure.missing.is_empty(), "{:?}", closure.missing);
    assert_eq!(closure.tags.len(), 8);
    for image in 0..2 {
        let shader = &keys[3 * image + 2];
        let deps = tags::repo::closure(store.repo(), std::slice::from_ref(shader)).unwrap();
        assert_eq!(deps.tags.len(), 3);
        for k in &keys[3 * image..3 * image + 2] {
            assert!(deps.get(k).is_some(), "{shader} does not name {k}");
        }
    }
}

/// A bitmap the converter derived (a campaign unit HUD's `<name>_alpha_<aa>`
/// sprites) has no Halo 1 bitmap of its name, so no asset converter stores
/// it: the object stage stores it with the HUD that names it. One nothing
/// stored names stays out.
#[test]
fn a_derived_bitmap_is_stored_with_the_hud_that_names_it() {
    let b = base();
    let h = h1();
    let name = h.tags().iter().find(|t| !t.name.is_empty()).unwrap().name.clone();
    assert!(h.find(h1_map::Group::new(b"bitm"), &format!("{name}_alpha_a0")).is_none());
    let tree = Tree {
        tags: vec![
            (name.clone(), converted(b"nhdt", |r| {
                r.tag_ref(0, local(1));
            })),
            (format!("{name}_alpha_a0"), converted(b"bitm", |_| {})),
            (format!("{name}_meter"), converted(b"bitm", |_| {})),
        ],
        ..Tree::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let report = put_tree(
        &h,
        &b,
        &mut Fixed,
        &mut store,
        &src(h1_store::SourceKind::Disc, "mapx"),
        &[],
        &[],
        None,
        tree,
    )
    .unwrap();
    let key = |suffix: &str, g: &[u8; 4]| {
        key::key(FourCC(*g), &format!("{name}{suffix}").to_ascii_lowercase()).unwrap()
    };
    let alpha = key("_alpha_a0", b"bitm");
    let stored: Vec<&TagKey> = report.tags.iter().map(|(k, _)| k).collect();
    assert!(stored.contains(&&alpha), "{stored:?}");
    assert!(!stored.contains(&&key("_meter", b"bitm")), "{stored:?}");
    assert!(store.keys().any(|k| *k == alpha));
}
