//! A converted block tree as a stored tag: every field kind, the refused
//! ones, and `put_built` under the dedup rows. Invented blocks.

use h1_store::{Built, Error, Outcome, Refs, Source, SourceKind, Store, LevelKind, key};
use map::build::{Block, RawId, RawRef};
use map::{FourCC, TagId};
use tags::repo::{Body, Origin, TagKey, Value};
use tag_repo_build::lay;

const SELF: TagId = TagId(0xfffe_fffe);

#[test]
fn generated_cast_preserves_native_biped_movement_without_changing_normal_imports() {
    use tags::repo::{TagFormat, TagSource};

    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let disc = source(SourceKind::Disc, "a10");
    let key = key::key(g(b"bipd"), r"characters\cast\cast").unwrap();
    let mut built = Built::new(
        key.clone(),
        &Block::zeroed(0x314),
        &[],
        None,
        &Refs::new(),
        None,
    )
    .unwrap();
    assert!(
        store
            .put_generated_halo2_biped(&disc, 1, &built.tag)
            .is_err()
    );
    let Body::Tree(tree) = &mut built.tag.body else {
        panic!("expected tree")
    };
    tree.format = TagFormat::Halo2;
    assert_eq!(
        store
            .put_generated_halo2_biped(&disc, 1, &built.tag)
            .unwrap(),
        Outcome::New
    );
    assert_eq!(
        store.repo().read(&key).unwrap().unwrap().format(),
        TagFormat::Halo2
    );
    assert_eq!(
        store
            .put_generated_halo2_biped(&disc, 1, &built.tag)
            .unwrap(),
        Outcome::Reused { variant: None }
    );
    built.tag.key.group = g(b"mode");
    assert!(
        store
            .put_generated_halo2_biped(&disc, 1, &built.tag)
            .is_err()
    );
    built.tag.key = key::key(g(b"bipd"), r"characters\other\other").unwrap();
    store.put_generated_built(&disc, 1, &built).unwrap();
    assert_eq!(
        store.repo().read(&built.tag.key).unwrap().unwrap().format(),
        TagFormat::Halo1
    );
}

fn g(s: &[u8; 4]) -> FourCC {
    FourCC(*s)
}

fn source(kind: SourceKind, stem: &str) -> Source {
    Source {
        kind,
        stem: stem.into(),
        level: LevelKind::Multiplayer,
        file: None,
    }
}

fn tree(b: &Built) -> &tags::repo::Tree {
    match &b.tag.body {
        Body::Tree(t) => t,
        Body::Alias { .. } => panic!("alias"),
    }
}

/// A tag with a block, a data, both reference kinds, a string, a raw, a
/// null reference and the tag's own datum.
fn sample(refs: &mut Refs, shader: &TagKey) -> (TagKey, Block, Vec<(Vec<u8>, u32)>) {
    let me = key::key(g(b"bitm"), "a\\me").unwrap();
    let sid = refs.id(shader);
    let mut child = Block::zeroed(8);
    child.tag_ref(0, sid);
    let mut root = Block::zeroed(0x40);
    root.block(0, 1, child)
        .data(8, Block::new(vec![1, 2, 3]))
        .tag_ref(0x10, sid)
        .tag_ref(0x18, TagId::NULL)
        .tag_id(0x20, SELF)
        .tag_id(0x24, sid)
        .string_id(0x28, "head")
        .raw(0x2c, RawRef::Local(RawId(0)))
        .raw(0x30, RawRef::Null)
        .block(0x34, 0, Block::new(Vec::new()));
    (me, root, vec![(vec![7u8; 600], 0x200)])
}

#[test]
fn a_block_tree_lays_out_as_a_tag_with_halo1_and_template_refs() {
    let mut refs = Refs::new();
    let shader = key::key(g(b"shad"), "a\\s").unwrap();
    let template = TagKey::new(g(b"stem"), "shaders\\t");
    let (me, mut root, raw) = sample(&mut refs, &shader);
    root.tag_id(0x38, refs.id(&template));
    let b = Built::new(me.clone(), &root, &raw, Some(SELF), &refs, None).unwrap();
    let t = tree(&b);
    // Root, the block's element, the data.
    assert_eq!(t.nodes.len(), 3);
    let fields = &t.nodes[0].fields;
    let at = |o: u32| fields.iter().find(|(f, _)| *f == o).map(|(_, v)| v.clone());
    assert!(matches!(at(0), Some(Value::Block(1))));
    assert!(matches!(at(8), Some(Value::Data(2))));
    assert_eq!(at(0x14), Some(Value::Ref(shader.clone())));
    assert_eq!(at(0x20), Some(Value::Ref(me.clone())), "own datum is the key");
    assert_eq!(at(0x28), Some(Value::String("head".into())));
    assert!(matches!(at(0x2c), Some(Value::Raw(0))));
    assert_eq!(at(0x18), None, "a null reference has no field");
    assert_eq!(at(0x34), None, "an empty block has no field");
    // Group word kept; null is all ones; the count is in the bytes.
    assert_eq!(&t.nodes[0].bytes[0x10..0x14], &g(b"shad").as_u32().to_le_bytes());
    assert_eq!(&t.nodes[0].bytes[0x18..0x20], &[0xff; 8]);
    assert_eq!(&t.nodes[0].bytes[0x30..0x34], &[0xff; 4]);
    assert_eq!(&t.nodes[0].bytes[0..4], &1u32.to_le_bytes());
    assert_eq!(t.nodes[2].count, 3);
    assert_eq!(t.nodes[2].size, 1);
    // Every reference is a halo1 key or a listed Halo 2 template.
    assert_eq!(b.templates, vec![template.clone()]);
    for r in b.tag.references() {
        assert!(key::is_halo1(&r) || b.templates.contains(&r), "{r}");
    }
    assert_eq!(t.raws.len(), 1);
    assert_eq!(t.raws[0].origin, Origin::Local);
    assert_eq!(b.raws, vec![vec![7u8; 600]]);
    // It lays out for the builder.
    lay(&me, t).unwrap();
    // A Halo 1 tag says so; one built for Halo 3 says that.
    assert_eq!(t.format, tags::repo::TagFormat::Halo1);
    let h3 = TagKey::new(g(b"shad"), "halo3\\a\\s");
    let b3 = Built::new_in(key::Game::Halo3, h3, &Block::zeroed(20), &[], None, &Refs::new(), None).unwrap();
    assert_eq!(b3.tag.format(), tags::repo::TagFormat::Halo3);
}

#[test]
fn a_payload_is_a_raw_no_field_names() {
    let refs = Refs::new();
    let me = key::key(g(b"snd!"), "a\\s").unwrap();
    let b = Built::new(me, &Block::zeroed(20), &[], None, &refs, Some(b"payload")).unwrap();
    assert_eq!(tree(&b).raws.len(), 1);
    assert!(tree(&b).nodes[0].fields.is_empty());
    assert_eq!(b.raws, vec![b"payload".to_vec()]);
}

#[test]
fn what_a_stored_tag_cannot_hold_is_a_named_error() {
    let refs = Refs::new();
    let me = key::key(g(b"bitm"), "a\\me").unwrap();
    let mut r = Block::zeroed(8);
    r.fixup(0, map::build::FixupKind::Pointer(Block::new(vec![1])));
    let e = Built::new(me.clone(), &r, &[], None, &refs, None).unwrap_err();
    assert!(matches!(e, Error::Unsupported { .. }), "{e}");
    let mut r = Block::zeroed(8);
    r.tag_id(0, TagId(0x1234));
    let e = Built::new(me.clone(), &r, &[], None, &refs, None).unwrap_err();
    assert!(matches!(e, Error::Unresolved { .. }), "{e}");
    let mut r = Block::zeroed(8);
    r.raw(
        0,
        RawRef::External {
            file: map::ResourceFile::Shared,
            offset: 0,
        },
    );
    assert!(Built::new(me, &r, &[], None, &refs, None).is_err());
}

#[test]
fn a_sorted_block_is_a_loss_line() {
    let refs = Refs::new();
    let me = key::key(g(b"jmad"), "a\\g").unwrap();
    let mut child = Block::zeroed(8);
    child.sort_by_string_id = Some(8);
    let mut root = Block::zeroed(8);
    root.block(0, 1, child);
    let b = Built::new(me, &root, &[], None, &refs, None).unwrap();
    assert_eq!(tree(&b).losses.len(), 1);
}

#[test]
fn put_built_follows_the_dedup_rows() {
    let d = tempfile::tempdir().unwrap();
    let mut store = Store::open(d.path()).unwrap();
    let mut refs = Refs::new();
    let shader = key::key(g(b"shad"), "a\\s").unwrap();
    let (me, root, raw) = sample(&mut refs, &shader);
    let b = Built::new(me.clone(), &root, &raw, Some(SELF), &refs, None).unwrap();
    let disc = source(SourceKind::Disc, "a10");
    assert_eq!(store.put_built(&disc, 1, &b).unwrap(), Outcome::New);
    // The raw bytes are in the raw store.
    let hash = tags::repo::hex(&tags::repo::sha256(&raw[0].0));
    assert_eq!(store.repo().raw_by_hash(&hash).unwrap(), raw[0].0);
    // Same content from another map: reused, not stored again.
    let other = source(SourceKind::Disc, "a30");
    assert!(matches!(
        store.put_built(&other, 1, &b).unwrap(),
        Outcome::Reused { variant: None }
    ));
    // Other content under the key: a variant.
    let (_, mut root2, _) = sample(&mut refs, &shader);
    root2.bytes[0x3c] = 9;
    let b2 = Built::new(me.clone(), &root2, &raw, Some(SELF), &refs, None).unwrap();
    assert!(matches!(
        store.put_built(&other, 1, &b2).unwrap(),
        Outcome::Variant(_)
    ));
    // A Custom Edition map met after the disc: the disc's tag stands, read
    // as the key's latest disc line (a30's variant; `Store::disc_copy`).
    let ce = source(SourceKind::CustomEdition, "dangercanyon");
    assert!(matches!(
        store.put_built(&ce, 1, &b2).unwrap(),
        Outcome::Reused { variant: Some(_) }
    ));
}

#[test]
fn a_new_generated_version_replaces_main_and_each_rig_keeps_its_own_fit() {
    use std::collections::BTreeMap;
    use tags::repo::TagSource;

    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let key = key::key(g(b"mode"), r"characters\elite\fp\fp").unwrap();
    let arms = |byte: u8| {
        Built::new(key.clone(), &Block::new(vec![byte; 4]), &[], None, &Refs::new(), None).unwrap()
    };
    let disc = source(SourceKind::Disc, "bloodgulch");
    let pc = source(SourceKind::Pc, "timberland");
    let old = arms(1);
    let new = arms(2);
    let different_fit = arms(3);
    store.put_built(&disc, 17, &old).unwrap();
    store.commit().unwrap();

    // A PC-only reimport upgrades the legacy disc-owned main immediately.
    assert_eq!(store.put_generated_built(&pc, 18, &new).unwrap(), Outcome::New);
    let old_variant = store.entries(&key).iter().find(|e| e.converter == 17)
        .unwrap().variant.clone().unwrap();
    assert_eq!(store.put_generated_built(&disc, 18, &new).unwrap(), Outcome::Reused { variant: None });
    let Outcome::Variant(other) = store.put_generated_built(&disc, 18, &different_fit).unwrap() else {
        panic!("different rig must get its own fit")
    };

    store.commit().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    assert_eq!(store.repo().read(&key).unwrap().unwrap(), new.tag);
    for (variant, expected) in [(old_variant, old.tag), (other.clone(), different_fit.tag.clone())] {
        let variants = BTreeMap::from([(key.clone(), variant)]);
        assert_eq!(h1_store::View::new(store.repo(), &variants).read(&key).unwrap().unwrap(), expected);
    }
    assert_eq!(
        store.put_generated_built(&pc, 18, &different_fit).unwrap(),
        Outcome::Reused { variant: Some(other) },
    );
    assert_eq!(store.entries(&key).len(), 3);

    // With an Xbox main, importing another rig from PC still chooses the
    // generated PC fit. Source-owned assets would return DiscWins here.
    assert_eq!(store.put_generated_built(&disc, 19, &different_fit).unwrap(), Outcome::New);
    assert!(matches!(store.put_generated_built(&pc, 19, &new).unwrap(), Outcome::Variant(_)));
    assert_eq!(store.repo().read(&key).unwrap().unwrap(), different_fit.tag);
}

#[test]
fn the_games_own_prefix_is_not_a_template() {
    use h1_store::key::Game;
    let mut refs = Refs::new();
    let own = TagKey::new(g(b"shad"), "halo3\\a\\s");
    let h1 = TagKey::new(g(b"shad"), "halo1\\a\\s");
    let template = TagKey::new(g(b"stem"), "shaders\\t");
    let mut root = Block::zeroed(0x10);
    root.tag_ref(0, refs.id(&own)).tag_ref(8, refs.id(&h1));
    let me = TagKey::new(g(b"bitm"), "halo3\\a\\me");
    let b3 = Built::new_in(Game::Halo3, me.clone(), &root, &[], None, &refs, None).unwrap();
    assert_eq!(b3.templates, vec![h1.clone()]);
    let mut root = Block::zeroed(0x10);
    root.tag_ref(0, refs.id(&own)).tag_ref(8, refs.id(&template));
    let b1 = Built::new(me, &root, &[], None, &refs, None).unwrap();
    assert_eq!(b1.templates, vec![own, template], "Halo 1 files every other key as a template");
}

/// A Halo 1 reimport under a new converter: the sweep removes the
/// superseded variant, and the raw prune after it the pixels only that
/// variant named. Every raw file left is named (docs/games/h1/asset-store.md,
/// "Sweeping old variants").
#[test]
fn a_reimport_leaves_no_unnamed_raws() {
    use std::time::Duration;
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("tags");
    std::fs::create_dir_all(&root).unwrap();
    let mut store = Store::open(&root).unwrap();
    let me = key::key(g(b"snd!"), "a\\pixels").unwrap();
    let built = |n: u8| Built::new(me.clone(), &Block::zeroed(20), &[], None, &Refs::new(), Some(&[n; 64])).unwrap();
    let hash = |n: u8| tags::repo::hex(&tags::repo::sha256(&[n; 64]));
    let (a10, a30) = (source(SourceKind::Disc, "a10"), source(SourceKind::Disc, "a30"));
    // Converter 1: a10's main file, a30's own variant.
    assert_eq!(store.put_built(&a10, 1, &built(1)).unwrap(), Outcome::New);
    assert!(matches!(store.put_built(&a30, 1, &built(2)).unwrap(), Outcome::Variant(_)));
    store.commit().unwrap();
    // Converter 2: a30's tag changes.
    assert!(matches!(store.put_built(&a30, 2, &built(3)).unwrap(), Outcome::Variant(_)));
    store.commit().unwrap();
    assert!(store.prune_raws(h1_store::RAW_GRACE).unwrap().removed.is_empty(), "too young");
    assert_eq!(store.sweep(Duration::ZERO).unwrap().files.len(), 1);
    let pruned = store.prune_raws(Duration::ZERO).unwrap();
    assert_eq!(pruned.removed, [hash(2)]);
    let named = tags::repo::prune::named_raws(&root, &tags::repo::prune::beside(&root)).unwrap();
    let mut left = Vec::new();
    for dir in std::fs::read_dir(root.join("raw")).unwrap().flatten() {
        for f in std::fs::read_dir(dir.path()).unwrap().flatten() {
            left.push(f.file_name().into_string().unwrap());
        }
    }
    left.sort();
    let mut want = vec![hash(1), hash(3)];
    want.sort();
    assert_eq!(left, want);
    assert!(left.iter().all(|h| named.contains(h)));
}
