use crate::Table;
use crate::convert::*;
use map::FourCC;
use vista_mcc_map::VistaMccKind;
use tags::vista_mcc_anim;
use tags::repo::{Body, LooseTag, Node, Origin, RawRes, TagKey, Tree, Value, sha256};

fn g(name: &str) -> FourCC {
    FourCC(name.as_bytes().try_into().unwrap())
}

fn s(text: &str) -> Value {
    Value::String(text.into())
}

fn put(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn node(size: u32, count: u32, fields: Vec<(u32, Value)>) -> Node {
    Node {
        bytes: vec![0; (size * count) as usize],
        count,
        size,
        align: 4,
        fields,
    }
}

fn raw_res(n: u8) -> RawRes {
    RawRes {
        origin: Origin::Local,
        len: 4,
        hash: [n; 32],
    }
}

fn tree_tag(group: &str, nodes: Vec<Node>, raws: Vec<RawRes>) -> LooseTag {
    LooseTag {
        key: TagKey::new(g(group), "test\\tag"),
        body: Body::Tree(Tree {
            nodes,
            raws,
            ..Tree::default()
        }),
    }
}

fn tree(t: &LooseTag) -> &Tree {
    match &t.body {
        Body::Tree(t) => t,
        Body::Alias { .. } => panic!("an alias"),
    }
}

fn no_raw(_: &RawRes) -> Option<Vec<u8>> {
    None
}

/// Invented groups:
/// - `apnd`: root grows by 4 at the end.
/// - `insr`: Vista inserts a string ID and a tag reference at +4, the rest
///   moves by 0xc; MCC inserts a block before the last string ID.
/// - `nest`: a block's elements grow by a datum in front, and the block
///   inside them grows by 4.
/// - `drop`: the root keeps only its last 8 bytes.
const EDITS: &str = "\
edit vista apnd root 0x8 -> 0xc
  copy 0x0 0x8 -> 0x0
edit vista insr root 0x10 -> 0x1c
  copy 0x0 0x4 -> 0x0
  copy 0x4 0xc -> 0x10
  0x4 string
  0x8 tagref
edit mcc insr root 0x1c -> 0x24
  copy 0x0 0x18 -> 0x0
  copy 0x18 0x4 -> 0x20
  0x18 block 0x4 align 4
    0x0 string
edit vista nest 0x4 0x8 -> 0xc
  copy 0x0 0x8 -> 0x4
  0x0 datum
edit vista nest 0x4/0x0 0x4 -> 0x8
  copy 0x0 0x4 -> 0x0
edit vista drop root 0x10 -> 0x8
  copy 0x8 0x8 -> 0x0
";

fn table() -> Table {
    Table::parse(EDITS).unwrap()
}

/// Xbox `insr`: a string at +0, a block of two 4-byte elements at +4, a
/// string at +0xc.
fn insr() -> LooseTag {
    let mut root = node(
        0x10,
        1,
        vec![(0, s("a")), (4, Value::Block(1)), (0xc, s("b"))],
    );
    put(&mut root.bytes, 4, 2);
    let child = node(4, 2, vec![(0, s("c")), (4, s("d"))]);
    tree_tag("insr", vec![root, child], vec![])
}

#[test]
fn an_appended_root_grows_and_shrinks_back() {
    let mut root = node(8, 1, vec![(0, s("name"))]);
    root.bytes[4] = 9;
    let tag = tree_tag("apnd", vec![root], vec![]);
    let pc = to_vista_mcc_with(&table(), &tag, VistaMccKind::Vista, &mut no_raw).unwrap();
    assert!(pc.raws.is_empty());
    let r = &tree(&pc.tag).nodes[0];
    assert_eq!(r.size, 0xc);
    assert_eq!(r.bytes, [0, 0, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(r.fields, vec![(0, s("name"))]);
    let back = to_xbox_with(&table(), &pc.tag, VistaMccKind::Vista).unwrap();
    assert_eq!(back.tag, tag);
}

#[test]
fn an_inserted_span_moves_the_fields_after_it() {
    let tag = insr();
    let pc = to_vista_mcc_with(&table(), &tag, VistaMccKind::Vista, &mut no_raw).unwrap();
    let n = &tree(&pc.tag).nodes;
    assert_eq!(n[0].size, 0x1c);
    assert_eq!(
        n[0].fields,
        vec![(0, s("a")), (0x10, Value::Block(1)), (0x18, s("b"))]
    );
    // The added string ID is none (zero), the added reference null.
    let mut want = vec![0u8; 0x1c];
    want[8..0x10].fill(0xff);
    put(&mut want, 0x10, 2);
    assert_eq!(n[0].bytes, want);
    assert_eq!(n[1], tree(&tag).nodes[1]);
}

#[test]
fn a_nested_edited_block_converts_at_its_source_path() {
    // Root +4: two elements of 8 bytes, each a block at +0 and a string at
    // +4; each inner block one element of 4 bytes with a string.
    let mut root = node(0x10, 1, vec![(4, Value::Block(1))]);
    put(&mut root.bytes, 4, 2);
    let mut outer = node(
        8,
        2,
        vec![
            (0, Value::Block(2)),
            (4, s("x")),
            (8, Value::Block(3)),
            (0xc, s("y")),
        ],
    );
    put(&mut outer.bytes, 0, 1);
    put(&mut outer.bytes, 8, 1);
    let inner_a = node(4, 1, vec![(0, s("p"))]);
    let inner_b = node(4, 1, vec![(0, s("q"))]);
    let tag = tree_tag("nest", vec![root.clone(), outer, inner_a, inner_b], vec![]);

    let pc = to_vista_mcc_with(&table(), &tag, VistaMccKind::Vista, &mut no_raw).unwrap();
    let n = &tree(&pc.tag).nodes;
    assert_eq!(n[0], root);
    assert_eq!(n[1].size, 0xc);
    assert_eq!(
        n[1].fields,
        vec![
            (4, Value::Block(2)),
            (8, s("x")),
            (0x10, Value::Block(3)),
            (0x14, s("y"))
        ]
    );
    let mut want = vec![0u8; 0x18];
    want[0..4].fill(0xff);
    put(&mut want, 4, 1);
    want[0xc..0x10].fill(0xff);
    put(&mut want, 0x10, 1);
    assert_eq!(n[1].bytes, want);
    for (i, text) in [(2, "p"), (3, "q")] {
        assert_eq!(n[i].size, 8);
        assert_eq!(n[i].bytes, vec![0; 8]);
        assert_eq!(n[i].fields, vec![(0, s(text))]);
    }

    let back = to_xbox_with(&table(), &pc.tag, VistaMccKind::Vista).unwrap();
    assert_eq!(back.tag, tag);
}

#[test]
fn a_dropped_field_loses_its_subtree() {
    // Root: a block at +0 (its node names raw 1), raw 0 at +8, a string at
    // +0xc. The edit keeps only +8..+0x10.
    let mut root = node(
        0x10,
        1,
        vec![(0, Value::Block(1)), (8, Value::Raw(0)), (0xc, s("kept"))],
    );
    put(&mut root.bytes, 0, 1);
    root.bytes[4] = 7;
    let child = node(4, 1, vec![(0, Value::Raw(1))]);
    let tag = tree_tag("drop", vec![root, child], vec![raw_res(1), raw_res(2)]);

    let pc = to_vista_mcc_with(&table(), &tag, VistaMccKind::Vista, &mut no_raw).unwrap();
    let t = tree(&pc.tag);
    assert_eq!(t.nodes.len(), 1);
    assert_eq!(t.raws, vec![raw_res(1)]);
    assert_eq!(t.nodes[0].size, 8);
    assert_eq!(t.nodes[0].bytes, vec![0; 8]);
    assert_eq!(t.nodes[0].fields, vec![(0, Value::Raw(0)), (4, s("kept"))]);

    // Back: the block, its count and the byte the edit does not copy are
    // gone.
    let back = to_xbox_with(&table(), &pc.tag, VistaMccKind::Vista).unwrap();
    let want = tree_tag(
        "drop",
        vec![node(0x10, 1, vec![(8, Value::Raw(0)), (0xc, s("kept"))])],
        vec![raw_res(1)],
    );
    assert_eq!(back.tag, want);
}

#[test]
fn to_vista_mcc_then_to_xbox_restores_the_tree() {
    let tag = insr();
    for kind in [VistaMccKind::Vista, VistaMccKind::Mcc] {
        let pc = to_vista_mcc_with(&table(), &tag, kind, &mut no_raw).unwrap();
        let back = to_xbox_with(&table(), &pc.tag, kind).unwrap();
        assert_eq!(back.tag, tag, "{kind:?}");
        assert!(back.raws.is_empty());
    }
    // MCC: the Vista edit, then the MCC one (an empty block at +0x18, the
    // last string ID moved to +0x20).
    let mcc = to_vista_mcc_with(&table(), &tag, VistaMccKind::Mcc, &mut no_raw).unwrap();
    let r = &tree(&mcc.tag).nodes[0];
    assert_eq!(r.size, 0x24);
    assert_eq!(
        r.fields,
        vec![(0, s("a")), (0x10, Value::Block(1)), (0x20, s("b"))]
    );
    assert_eq!(&r.bytes[0x18..0x20], &[0; 8]);
}

#[test]
fn wgit_gains_its_cursor_reference_and_loses_it() {
    let mut root = node(0x68, 1, vec![(0, s("title"))]);
    root.bytes[0x20] = 5;
    let tag = tree_tag("wgit", vec![root], vec![]);
    for kind in [VistaMccKind::Vista, VistaMccKind::Mcc] {
        let pc = to_vista_mcc(&tag, kind, &mut no_raw).unwrap();
        let r = &tree(&pc.tag).nodes[0];
        assert_eq!(r.size, 0x70);
        assert_eq!(&r.bytes[0x68..0x6c], &MCSR.as_u32().to_le_bytes());
        assert_eq!(&r.bytes[0x6c..0x70], &[0; 4]);
        assert_eq!(
            r.fields,
            vec![
                (0, s("title")),
                (0x6c, Value::Ref(TagKey::new(MCSR, WGIT_CURSOR)))
            ]
        );
        let back = to_xbox(&pc.tag, kind).unwrap();
        assert_eq!(back.tag, tag, "{kind:?}");
    }
}

#[test]
fn a_replaced_group_is_refused_and_others_pass() {
    let spas = tree_tag("spas", vec![node(0x24, 1, vec![])], vec![]);
    for kind in [VistaMccKind::Vista, VistaMccKind::Mcc] {
        let e = to_vista_mcc(&spas, kind, &mut no_raw).unwrap_err().to_string();
        assert!(e.contains("spas"), "{e}");
        let e = to_xbox(&spas, kind).unwrap_err().to_string();
        assert!(e.contains("spas"), "{e}");
    }

    // `snd!` is replaced on MCC only.
    let snd = tree_tag("snd!", vec![node(0x14, 1, vec![])], vec![]);
    assert_eq!(to_vista_mcc(&snd, VistaMccKind::Vista, &mut no_raw).unwrap().tag, snd);
    let e = to_vista_mcc(&snd, VistaMccKind::Mcc, &mut no_raw)
        .unwrap_err()
        .to_string();
    assert!(e.contains("snd!"), "{e}");

    // No entry: unchanged.
    let none = tree_tag("zzzz", vec![node(4, 1, vec![(0, s("z"))])], vec![]);
    for kind in [VistaMccKind::Vista, VistaMccKind::Mcc] {
        assert_eq!(to_vista_mcc(&none, kind, &mut no_raw).unwrap().tag, none);
        assert_eq!(to_xbox(&none, kind).unwrap().tag, none);
    }

    // An alias: unchanged, even of a refused group.
    let alias = LooseTag {
        key: TagKey::new(g("spas"), "test\\alias"),
        body: Body::Alias {
            owner: TagKey::new(g("spas"), "test\\tag"),
            offset: 0,
        },
    };
    assert_eq!(
        to_vista_mcc(&alias, VistaMccKind::Vista, &mut no_raw).unwrap().tag,
        alias
    );
    assert_eq!(to_xbox(&alias, VistaMccKind::Mcc).unwrap().tag, alias);
}

#[test]
fn jmad_round_trips_through_vista_mcc_anim() {
    // An Xbox graph: one animation of 16 bytes in one resource group.
    let blob: Vec<u8> = (1..=16).collect();
    let res = RawRes {
        origin: Origin::Local,
        len: 16,
        hash: sha256(&blob),
    };
    let key = TagKey::new(JMAD, "test\\graph");
    let mut root = node(
        vista_mcc_anim::XBOX_ROOT_SIZE,
        1,
        vec![(0x2c, Value::Block(1)), (0xac, Value::Block(2))],
    );
    root.bytes[9] = vista_mcc_anim::ROOT_FLAG_GROUPS;
    put(&mut root.bytes, 0x2c, 1);
    put(&mut root.bytes, 0xac, 1);
    let mut anim = node(vista_mcc_anim::XBOX_ANIMATION_SIZE, 1, vec![(0, s("idle"))]);
    anim.bytes[0x10] = 3;
    anim.bytes[0x16] = vista_mcc_anim::ANIMATION_FLAG_GROUPS;
    put(&mut anim.bytes, 0x20, u32::MAX); // parent graph
    anim.bytes[0x2c..0x2e].fill(0xff); // static pose
    anim.bytes[0x2e] = 2; // loop frame
    anim.bytes[0x3c] = 16; // data sizes: 16 bytes
    let mut group = node(
        vista_mcc_anim::GROUP_SIZE,
        1,
        vec![(0, Value::Ref(key.clone())), (8, Value::Raw(0))],
    );
    put(&mut group.bytes, 4, 16);
    put(&mut group.bytes, 0xc, u32::MAX);
    put(&mut group.bytes, 0x10, 1);
    let tag = LooseTag {
        key,
        body: Body::Tree(Tree {
            nodes: vec![root, anim, group],
            raws: vec![res.clone()],
            ..Tree::default()
        }),
    };

    for kind in [VistaMccKind::Vista, VistaMccKind::Mcc] {
        let mut raw = |r: &RawRes| (*r == res).then(|| blob.clone());
        let pc = to_vista_mcc(&tag, kind, &mut raw).unwrap();
        assert!(pc.raws.is_empty());
        let t = tree(&pc.tag);
        assert_eq!(t.nodes[0].size, vista_mcc_anim::VISTA_MCC_ROOT_SIZE);
        assert!(t.raws.is_empty());
        assert!(t.nodes.iter().any(|n| n.bytes == blob));

        let back = to_xbox(&pc.tag, kind).unwrap();
        assert_eq!(back.tag, tag, "{kind:?}");
        assert_eq!(back.raws, vec![blob.clone()]);
    }
}
