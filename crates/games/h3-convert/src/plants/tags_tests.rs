//! On a made-up set.
use super::*;
use tags::repo::{Node, Tree};

fn shape(z: f32) -> Shape {
    let v = |x: f32, y: f32| crate::geometry::Vertex { position: [x, y, z], normal: [0.0, 0.0, 1.0], ..Default::default() };
    Shape { vertices: vec![v(0.0, 0.0), v(1.0, 0.0), v(0.0, 1.0)], triangles: vec![[0, 1, 2]] }
}

fn made(is_two_sided: bool) -> Set {
    Set {
        path: "made\\up".into(),
        model: h3_map::TagId(0),
        texture: None,
        look: super::super::Look::Still,
        is_two_sided,
        fade: [6.0, 12.0],
        shade: [0.0; 2],
        lobe: [0.0; 3],
        hangs: false,
        kinds: Vec::new(),
    }
}

fn u16s(b: &Block, at: usize, n: usize) -> Vec<u16> {
    b.bytes[at..at + n * 2].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
}

fn child(b: &Block, at: u32) -> &Block {
    match &b.fixups.iter().find(|f| f.offset == at).expect("an array").kind {
        map::build::FixupKind::Block { child, .. } => child,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_set_reads_back_as_what_the_brush_and_the_import_lay() {
    let out = set("halo3\\", &made(false), &[shape(0.0), shape(1.0)]).unwrap();
    assert_eq!(out.key, set_key("halo3\\", "made\\up"));
    let read = tags::decorators::read_look(&out.root, &mut |_| Ok(None)).unwrap();
    assert_eq!(read, look(2));
    let variants = child(child(&out.root, 0x10), 0xc);
    // Each kind twice, faded by 16 units.
    let of = |i: usize| (variants.bytes[i * VARIANT + 9], variants.bytes[i * VARIANT + 0xa]);
    assert_eq!([of(0), of(1), of(2), of(3)], [(1, 0), (1, 1), (1, 0), (1, 1)]);
    assert!(set("halo3\\", &made(false), &[]).is_err());
    assert!(out.to_store().is_ok());
}

#[test]
fn a_two_sided_set_has_each_triangle_both_ways() {
    for (sides, indices) in [(false, vec![3, 4, 5]), (true, vec![3, 4, 5, 3, 5, 4])] {
        let root = set("halo3\\", &made(sides), &[shape(0.0), shape(1.0)]).unwrap().root;
        let n = indices.len();
        assert_eq!(u16s(child(&root, 0x18), 8 + 4, 2), [n as u16, n as u16]);
        assert_eq!(u16s(child(&root, 0x28), n * 2, n), indices);
    }
}

#[test]
fn a_shape_wound_against_its_normals_is_turned() {
    let mut s = shape(0.0);
    assert!(!faces_away(&s));
    s.triangles = vec![[0, 2, 1]];
    assert!(faces_away(&s));
}

#[test]
fn the_shader_takes_the_sets_picture() {
    let (grey, stem) = (TagKey::new(FourCC(*b"bitm"), "grey"), TagKey::new(FourCC(*b"stem"), "tex"));
    let node = |bytes: usize, fields| Node { bytes: vec![0; bytes], count: 1, size: bytes as u32, align: 4, fields };
    let template = LooseTag {
        key: TagKey::new(FourCC(*b"shad"), TEMPLATE),
        body: Body::Tree(Tree {
            nodes: vec![
                node(0x54, vec![(4, Value::Ref(stem.clone())), (0x20, Value::Block(1))]),
                node(0x7c, vec![(4, Value::Block(2))]),
                node(0xc, vec![(0, Value::Ref(grey.clone()))]),
            ],
            ..Tree::default()
        }),
    };
    let picture = TagKey::new(FourCC(*b"bitm"), "halo3\\leaf");
    let built = shader("halo3\\", "made\\up", &template, &picture, [256, 256]).unwrap();
    assert_eq!((built.tag.key, built.templates), (shader_key("halo3\\", "made\\up"), vec![stem]));
    let Body::Tree(tree) = built.tag.body else { panic!("an alias") };
    assert_eq!(tree.nodes[2].fields, [(0, Value::Ref(picture.clone()))]);
    assert_eq!(tree.nodes[2].bytes[8..], h1_convert::shad::lod_offset(256, 256).to_le_bytes());

    let mut bare = template;
    let Body::Tree(tree) = &mut bare.body else { panic!("an alias") };
    tree.nodes[2].fields.clear();
    assert!(shader("halo3\\", "made\\up", &bare, &picture, [256, 256]).is_err(), "no picture to change");
}
