//! `vista_mcc_anim` on invented graphs: both forms are built here from one list
//! of animations, so each test can compare a conversion with the form it
//! should give. No game data.
use crate::bytes::{put_u16, put_u32};
use crate::vista_mcc_anim::*;
use crate::repo::{Body, LooseTag, Node, Origin, RawRes, Region, TagKey, Tree, Value, sha256};
use map::FourCC;

fn key() -> TagKey {
    TagKey::new(FourCC(*b"jmad"), "test\\graph")
}

/// One invented animation: its data length and whether it has a frame event.
#[derive(Clone, Copy)]
struct Anim {
    len: usize,
    events: bool,
}

const fn anim(len: usize, events: bool) -> Anim {
    Anim { len, events }
}

/// Animation `i`'s data bytes.
fn blob(i: usize, len: usize) -> Vec<u8> {
    (0..len).map(|k| (k * 7 + i * 31 + 1) as u8).collect()
}

/// Sizes that add up to `len`: two 4-byte flag sets and an animated stream.
fn sizes(len: usize) -> [u8; 16] {
    assert!(len >= 8);
    let mut s = [0u8; 16];
    s[0] = 4;
    s[1] = 4;
    put_u32(&mut s, 0xc, (len - 8) as u32);
    s
}

/// The root's bytes up to `+0xac`, the same in both forms but for `+9`.
fn root_bytes(size: usize, anims: usize, xbox: bool) -> Vec<u8> {
    let mut b = vec![0u8; size];
    b[0..8].fill(0xff);
    b[9] = if xbox { 0x35 } else { 0x25 };
    b[0xa] = 6;
    put_u32(&mut b, 0x0c, 1);
    put_u32(&mut b, 0x2c, anims as u32);
    put_u32(&mut b, 0x5c, 0x1234_5678);
    b
}

fn skeleton() -> Node {
    Node {
        bytes: vec![0; 0x20],
        count: 1,
        size: 0x20,
        align: 4,
        fields: vec![(0, Value::String("pelvis".into()))],
    }
}

fn frame_event() -> Node {
    Node {
        bytes: vec![0, 0, 1, 0],
        count: 1,
        size: 4,
        align: 4,
        fields: Vec::new(),
    }
}

/// The bytes both forms share, written at their own offsets.
fn common(b: &mut [u8], i: usize, a: Anim, xbox: bool) {
    b[0x13] = 3;
    put_u16(b, 0x14, 2 + i as u16);
    b[0x16] = if xbox { 0x90 } else { 0x80 };
    b[0x17] = i as u8;
    put_u32(b, 0x1c, 0.5f32.to_bits());
    let (loop_frame, sizes_at, events_at) = if xbox { (0x2e, 0x3c, 0x4c) } else { (0x20, 0x30, 0x40) };
    put_u16(b, loop_frame, 1);
    put_u16(b, loop_frame + 2, u16::MAX);
    put_u16(b, loop_frame + 4, i as u16 + 1);
    b[sizes_at..sizes_at + 16].copy_from_slice(&sizes(a.len));
    if a.events {
        put_u32(b, events_at, 1);
    }
}

/// The Xbox form: animation `i` at `places[i]` (group, offset) of groups
/// `group_lens` long. Nodes are in the order `to_vista_mcc`'s output keeps.
fn xbox_tag(anims: &[Anim], places: &[(u32, u32)], group_lens: &[usize]) -> (LooseTag, Vec<Vec<u8>>) {
    let mut groups: Vec<Vec<u8>> = group_lens.iter().map(|&n| vec![0u8; n]).collect();
    let mut nodes = vec![Node::default(), skeleton()];
    let mut an = Node {
        bytes: vec![0; anims.len() * 0x6c],
        count: anims.len() as u32,
        size: 0x6c,
        align: 4,
        fields: Vec::new(),
    };
    let mut kids = Vec::new();
    for (i, (&a, &(g, at))) in anims.iter().zip(places).enumerate() {
        let x = i * 0x6c;
        let b = &mut an.bytes[x..x + 0x6c];
        common(b, i, a, true);
        put_u32(b, 0x20, u32::MAX);
        put_u32(b, 0x24, g);
        put_u32(b, 0x28, at);
        put_u16(b, 0x2c, u16::MAX);
        groups[g as usize][at as usize..at as usize + a.len].copy_from_slice(&blob(i, a.len));
        an.fields.push((x as u32, Value::String(format!("anim{i}"))));
        if a.events {
            kids.push(frame_event());
            an.fields.push((x as u32 + 0x4c, Value::Block(2 + kids.len() as u32)));
        }
    }
    nodes.push(an);
    nodes.extend(kids);
    let mut res = Node {
        bytes: vec![0; groups.len() * 0x14],
        count: groups.len() as u32,
        size: 0x14,
        align: 4,
        fields: Vec::new(),
    };
    for (i, g) in groups.iter().enumerate() {
        let e = i * 0x14;
        put_u32(&mut res.bytes, e + 4, g.len() as u32);
        put_u32(&mut res.bytes, e + 0xc, u32::MAX);
        put_u32(&mut res.bytes, e + 0x10, 1);
        res.fields.push((e as u32, Value::Ref(key())));
        res.fields.push((e as u32 + 8, Value::Raw(i as u32)));
    }
    let mut root = root_bytes(0xbc, anims.len(), true);
    put_u32(&mut root, 0xac, groups.len() as u32);
    nodes[0] = Node {
        bytes: root,
        count: 1,
        size: 0xbc,
        align: 4,
        fields: vec![
            (0x0c, Value::Block(1)),
            (0x2c, Value::Block(2)),
            (0xac, Value::Block(nodes.len() as u32)),
        ],
    };
    nodes.push(res);
    let raws = groups
        .iter()
        .map(|g| RawRes {
            origin: Origin::Local,
            len: g.len() as u32,
            hash: sha256(g),
        })
        .collect();
    (tag(nodes, raws), groups)
}

/// The Vista/MCC form of the same animations.
fn vista_mcc_tag(anims: &[Anim]) -> LooseTag {
    let mut nodes = vec![Node::default(), skeleton()];
    let mut an = Node {
        bytes: vec![0; anims.len() * 0x60],
        count: anims.len() as u32,
        size: 0x60,
        align: 4,
        fields: Vec::new(),
    };
    let mut kids = Vec::new();
    for (i, &a) in anims.iter().enumerate() {
        let p = i * 0x60;
        let b = &mut an.bytes[p..p + 0x60];
        common(b, i, a, false);
        put_u32(b, 0x28, a.len as u32);
        an.fields.push((p as u32, Value::String(format!("anim{i}"))));
        kids.push(Node {
            bytes: blob(i, a.len),
            count: a.len as u32,
            size: 1,
            align: 16,
            fields: Vec::new(),
        });
        an.fields.push((p as u32 + 0x28, Value::Data(2 + kids.len() as u32)));
        if a.events {
            kids.push(frame_event());
            an.fields.push((p as u32 + 0x40, Value::Block(2 + kids.len() as u32)));
        }
    }
    nodes[0] = Node {
        bytes: root_bytes(0xac, anims.len(), false),
        count: 1,
        size: 0xac,
        align: 4,
        fields: vec![(0x0c, Value::Block(1)), (0x2c, Value::Block(2))],
    };
    nodes.push(an);
    nodes.extend(kids);
    tag(nodes, Vec::new())
}

fn tag(nodes: Vec<Node>, raws: Vec<RawRes>) -> LooseTag {
    LooseTag {
        key: key(),
        body: Body::Tree(Tree {
            region: Region::Metadata,
            nodes,
            raws,
            losses: Vec::new(),
            format: Default::default(),
        }),
    }
}

fn nodes(t: &LooseTag) -> &[Node] {
    match &t.body {
        Body::Tree(t) => &t.nodes,
        Body::Alias { .. } => panic!("an alias"),
    }
}

/// `to_vista_mcc` reading groups from `groups` by hash.
fn convert(xbox: &LooseTag, groups: &[Vec<u8>]) -> LooseTag {
    let mut raw = |r: &RawRes| groups.iter().find(|g| sha256(g) == r.hash).cloned();
    to_vista_mcc(xbox, &mut raw).expect("to_vista_mcc")
}

#[test]
fn to_vista_mcc_then_from_vista_mcc_restores_the_tree_and_bytes() {
    let anims = [anim(0x24, true), anim(0x30, false), anim(0x18, true)];
    // Where `from_vista_mcc` puts them: one group, each at the next 16-byte boundary.
    let (xbox, groups) = xbox_tag(&anims, &[(0, 0), (0, 0x30), (0, 0x60)], &[0x78]);
    let pc = convert(&xbox, &groups);
    assert_eq!(pc, vista_mcc_tag(&anims));
    let (back, back_groups) = from_vista_mcc(&pc).expect("from_vista_mcc");
    assert_eq!(back, xbox);
    assert_eq!(back_groups, groups);
}

#[test]
fn from_vista_mcc_then_to_vista_mcc_restores_the_vista_mcc_form() {
    let anims = [anim(0x5000, false), anim(0x10, true), anim(0x5000, true)];
    let pc = vista_mcc_tag(&anims);
    let (xbox, groups) = from_vista_mcc(&pc).expect("from_vista_mcc");
    // The third would end past GROUP_CAP in the first group.
    let (want, want_groups) = xbox_tag(&anims, &[(0, 0), (0, 0x5000), (1, 0)], &[0x5010, 0x5000]);
    assert_eq!(groups, want_groups);
    assert_eq!(xbox, want);
    assert_eq!(convert(&xbox, &groups), pc);
}

#[test]
fn two_animations_in_one_group_are_cut_at_their_offsets() {
    let anims = [anim(0x20, false), anim(0x28, false)];
    // Out of animation order, with a gap and bytes after the last.
    let (xbox, groups) = xbox_tag(&anims, &[(0, 0x40), (0, 0x8)], &[0x80]);
    let pc = convert(&xbox, &groups);
    let n = nodes(&pc);
    let an = &n[2];
    for (i, a) in anims.iter().enumerate() {
        let Some((_, Value::Data(d))) = an.fields.iter().find(|(o, _)| *o == i as u32 * 0x60 + 0x28) else {
            panic!("animation {i} has no data");
        };
        assert_eq!(n[*d as usize].bytes, blob(i, a.len), "animation {i}");
        assert_eq!(n[*d as usize].count as usize, a.len);
        assert_eq!(crate::bytes::u32_at(&an.bytes, i * 0x60 + 0x28) as usize, a.len);
    }
    assert_eq!(&groups[0][0x40..0x60], &blob(0, 0x20)[..]);
    assert_eq!(&groups[0][0x8..0x30], &blob(1, 0x28)[..]);
}

#[test]
fn a_missing_raw_resource_is_refused() {
    let (xbox, _) = xbox_tag(&[anim(0x20, false)], &[(0, 0)], &[0x20]);
    let err = to_vista_mcc(&xbox, &mut |_: &RawRes| -> Option<Vec<u8>> { None }).expect_err("a missing group");
    assert!(err.to_string().contains("missing"), "{err}");
}

#[test]
fn roots_and_elements_have_their_form_sizes() {
    let anims = [anim(0x20, true), anim(0x40, false)];
    let (xbox, groups) = xbox_tag(&anims, &[(0, 0), (0, 0x20)], &[0x60]);
    let pc = convert(&xbox, &groups);
    for (t, root, element) in [(&xbox, 0xbc_u32, 0x6c_u32), (&pc, 0xac, 0x60)] {
        let n = nodes(t);
        assert_eq!((n[0].size, n[0].bytes.len()), (root, root as usize));
        assert_eq!((n[2].size, n[2].bytes.len()), (element, 2 * element as usize));
    }
    let (back, _) = from_vista_mcc(&pc).expect("from_vista_mcc");
    let n = nodes(&back);
    assert_eq!((n[0].size, n[0].bytes.len()), (0xbc, 0xbc));
    assert_eq!((n[2].size, n[2].bytes.len()), (0x6c, 2 * 0x6c));
}

#[test]
fn a_field_with_no_vista_mcc_offset_is_refused() {
    let (mut xbox, groups) = xbox_tag(&[anim(0x20, false)], &[(0, 0)], &[0x20]);
    if let Body::Tree(t) = &mut xbox.body {
        t.nodes[2].fields.push((0x34, Value::Data(1)));
    }
    let mut raw = |r: &RawRes| groups.iter().find(|g| sha256(g) == r.hash).cloned();
    let err = to_vista_mcc(&xbox, &mut raw).expect_err("inline data");
    assert!(err.to_string().contains("+0x34"), "{err}");
}

#[test]
fn vista_mcc_data_that_disagrees_with_its_sizes_is_refused() {
    let mut pc = vista_mcc_tag(&[anim(0x20, false)]);
    if let Body::Tree(t) = &mut pc.body {
        t.nodes[3].bytes.push(0);
        t.nodes[3].count += 1;
    }
    let err = from_vista_mcc(&pc).expect_err("a long blob");
    assert!(err.to_string().contains("animation 0"), "{err}");
}
