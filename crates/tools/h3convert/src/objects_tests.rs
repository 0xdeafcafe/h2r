//! The object, model, collision and sky layouts on invented tags; the disc
//! tier converts Guardian's objects through the import
//! (`h3_store_import_tests`).

use h1store::Refs;

use super::*;
use crate::geometry::{Mesh, Part, Vertex};
use crate::model::{Material, ModelMesh, Node, Permutation, Region};

/// `len` bytes with a reference to `group`, datum `datum`, at `at`.
fn with_ref(len: usize, at: usize, group: &[u8; 4], datum: u32) -> Vec<u8> {
    let mut b = vec![0u8; len];
    b[at..at + 4].copy_from_slice(group);
    b[at + 12..at + 16].copy_from_slice(&datum.to_be_bytes());
    b
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn child(b: &Block, at: u32) -> Option<(u32, &Block)> {
    b.fixups.iter().find_map(|f| match &f.kind {
        FixupKind::Block { count, child } if f.offset == at => Some((*count, child)),
        _ => None,
    })
}

fn string_at(b: &Block, at: u32) -> Option<&str> {
    b.fixups.iter().find_map(|f| match &f.kind {
        FixupKind::StringId(s) if f.offset == at => Some(s.as_str()),
        _ => None,
    })
}

fn tag_ref_at(b: &Block, at: u32) -> Option<TagId> {
    b.fixups.iter().find_map(|f| match f.kind {
        FixupKind::TagRef(id) if f.offset == at => Some(id),
        _ => None,
    })
}

#[test]
fn a_reference_names_its_group_or_is_an_error() {
    let b = with_ref(0x20, 0x10, b"coll", 0xe174_0002);
    assert_eq!(reference(&b, 0x10, "coll", "t").unwrap(), Some(H3Id(0xe174_0002)));
    let e = reference(&b, 0x10, "phmo", "t").unwrap_err().to_string();
    assert!(e.contains("\"coll\"") && e.contains("phmo"), "{e}");
    let null = with_ref(0x20, 0x10, b"coll", u32::MAX);
    assert_eq!(reference(&null, 0x10, "phmo", "t").unwrap(), None, "a null reference is none");
    assert!(reference(&b, 0x18, "coll", "t").is_err(), "a reference past the end");
}

#[test]
fn the_object_header_is_its_type_bounding_sphere_and_model() {
    let mut b = with_ref(header::LEN, header::MODEL, b"hlmt", 0xe174_0003);
    b[0..2].copy_from_slice(&6u16.to_be_bytes());
    b[4..8].copy_from_slice(&2.5f32.to_be_bytes());
    for (k, v) in [1.0f32, 2.0, 3.0].iter().enumerate() {
        b[8 + 4 * k..12 + 4 * k].copy_from_slice(&v.to_be_bytes());
    }
    let h = Header::read(&b, "t").unwrap();
    assert_eq!(h.object_type, 6);
    assert_eq!(h.bounding_radius, 2.5);
    assert_eq!(h.bounding_offset, [1.0, 2.0, 3.0]);
    assert_eq!(h.model, Some(H3Id(0xe174_0003)));
    assert!(Header::read(&b[..0x40], "t").is_err(), "short of the header");
    let wrong = with_ref(header::LEN, header::MODEL, b"mode", 1);
    assert!(Header::read(&wrong, "t").is_err(), "a model that is not an hlmt");
}

#[test]
fn the_model_references_are_checked_by_group() {
    let mut b = vec![0xffu8; hlmt::LEN];
    for (at, g, d) in [(hlmt::RENDER, b"mode", 1u32), (hlmt::COLLISION, b"coll", 2), (hlmt::PHYSICS, b"phmo", 4)] {
        b[at..at + 4].copy_from_slice(g);
        b[at + 12..at + 16].copy_from_slice(&d.to_be_bytes());
    }
    let r = ModelRefs::read(&b, "t").unwrap();
    assert_eq!((r.render, r.collision, r.animation, r.physics), (Some(H3Id(1)), Some(H3Id(2)), None, Some(H3Id(4))));
    b[hlmt::COLLISION..hlmt::COLLISION + 4].copy_from_slice(b"phmo");
    assert!(ModelRefs::read(&b, "t").is_err());
}

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn collision_materials_take_halo2_global_materials_or_are_named() {
    let halo2 = names(&["default_material", "hard_metal_thin", "hard_terrain_stone"]);
    let got = global_materials(&names(&["metal_thin", "stone", ""]), &halo2).unwrap();
    assert_eq!(
        got,
        [("hard_metal_thin".to_string(), 1), ("hard_terrain_stone".to_string(), 2), ("default_material".to_string(), 0)]
    );
    let e = global_materials(&names(&["metal_thin", "covenant_glow"]), &halo2).unwrap_err();
    assert_eq!(e, "\"covenant_glow\"");
}

#[test]
fn render_regions_find_their_collision_regions_by_name() {
    let render = vec![
        ("hull".to_string(), names(&["base", "damaged"])),
        ("glow".to_string(), names(&["base"])),
    ];
    let coll = vec![("hull".to_string(), names(&["damaged", "base"]))];
    assert_eq!(region_map(&render, &coll), [(0, vec![1, 0]), (-1, vec![-1])]);
}

fn collision() -> Collision {
    Collision {
        materials: names(&["metal_thin", "default_material"]),
        regions: vec![CollRegion { name: "default".into(), permutations: vec![("base".into(), vec![(0, Bsp::default())])] }],
        nodes: vec![("root".into(), 0, -1, -1, -1)],
        spheres: vec![(0, [1.0, 2.0, 3.0], 4.0)],
        dropped: Default::default(),
    }
}

#[test]
fn the_collision_model_is_halo2_s_layout() {
    let c = collision();
    let root = coll_root(&c, false);
    let (n, materials) = child(&root, 0x14).unwrap();
    assert_eq!(n, 2);
    assert_eq!(string_at(materials, 4), Some("default_material"));
    let (n, regions) = child(&root, 0x1c).unwrap();
    assert_eq!(n, 1);
    assert_eq!(string_at(regions, 0), Some("default"));
    let (_, perms) = child(regions, 4).unwrap();
    let (n, bsps) = child(perms, 4).unwrap();
    assert_eq!((n, bsps.bytes.len()), (1, BSP_SIZE));
    assert!(child(perms, 0xc).is_none(), "no BSP physics");
    let (_, spheres) = child(&root, 0x24).unwrap();
    assert_eq!((f32_at(&spheres.bytes, 4), f32_at(&spheres.bytes, 0x10)), (1.0, 4.0));
    let (_, nodes) = child(&root, 0x2c).unwrap();
    assert_eq!((u16_at(&nodes.bytes, 4), u16_at(&nodes.bytes, 6)), (0, u16::MAX));
    // A scenery's BSPs each get a BSP physics slot, as retail Halo 2
    // scenery with no physics model.
    let root = coll_root(&c, true);
    let (_, regions) = child(&root, 0x1c).unwrap();
    let (_, perms) = child(regions, 4).unwrap();
    let (n, slots) = child(perms, 0xc).expect("BSP physics");
    assert_eq!((n, slots.bytes.len()), (1, BSP_PHYSICS_SIZE));
}

fn render_model() -> crate::model::RenderModel {
    let v = |position| Vertex { position, normal: [0.0, 0.0, 1.0], ..Vertex::default() };
    crate::model::RenderModel {
        path: "objects\\test\\test".into(),
        nodes: vec![Node {
            name: "root".into(),
            parent: -1,
            first_child: -1,
            next_sibling: -1,
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            distance_from_parent: 0.0,
        }],
        regions: vec![
            Region { name: "default".into(), permutations: vec![Permutation { name: "base".into(), mesh: 0, count: 1 }] },
        ],
        markers: Vec::new(),
        materials: vec![Material {
            key: TagKey::new(FourCC(*b"shad"), "halo3\\objects\\test\\shaders\\test"),
            group: h3map::FourCc::new("rmsh").unwrap(),
        }],
        meshes: vec![ModelMesh {
            mesh: Mesh {
                vertices: vec![v([0.0, 0.0, 0.0]), v([1.0, 0.0, 0.0]), v([0.0, 1.0, 0.0])],
                parts: vec![Part { material: 0, kind: 0, triangles: vec![[0, 1, 2]] }],
                left_out: Vec::new(),
            },
            node: 0,
        }],
        losses: Vec::new(),
    }
}

#[test]
fn the_hlmt_names_the_models_and_one_material_per_collision_material() {
    let h1 = model::to_halo1(&render_model(), false).unwrap();
    let mut refs = Refs::new();
    let mode = refs.id(&TagKey::new(FourCC(*b"mode"), "halo3\\objects\\test\\test"));
    let coll = refs.id(&TagKey::new(FourCC(*b"coll"), "halo3\\objects\\test\\test"));
    let c = collision();
    let globals = vec![("hard_metal_thin".to_string(), 7i16), ("default_material".to_string(), 0)];
    let root = hlmt_root(&h1, mode, Some((coll, &c, &globals))).unwrap();
    assert_eq!(tag_ref_at(&root, 0), Some(mode), "render model at +0");
    assert!(root.fixups.iter().any(|f| matches!(f.kind, FixupKind::TagRef(id) if id == coll)));
    let (n, m) = child(&root, HLMT_MATERIALS).expect("the materials");
    assert_eq!((n, m.bytes.len()), (2, 2 * HLMT_MATERIAL));
    assert_eq!(string_at(m, 0), Some("metal_thin"));
    assert_eq!(string_at(m, 0xc), Some("hard_metal_thin"));
    assert_eq!((u32_at(&m.bytes, 4), u32_at(&m.bytes, 8), u16_at(&m.bytes, 0x10)), (0xffff_0000, 0xffff_0000, 7));
    assert_eq!(u32_at(&m.bytes, HLMT_MATERIAL + 8), 0xffff_0001);
    // With no collision model, no materials.
    let root = hlmt_root(&h1, mode, None).unwrap();
    assert!(child(&root, HLMT_MATERIALS).is_none());
}

#[test]
fn an_object_root_is_its_halo2_type_with_the_model_as_its_predicted_resource() {
    let mut refs = Refs::new();
    let hlmt = refs.id(&TagKey::new(FourCC(*b"hlmt"), "halo3\\objects\\test\\test"));
    let mode = refs.id(&TagKey::new(FourCC(*b"mode"), "halo3\\objects\\test\\test"));
    let h = Header { object_type: 6, bounding_radius: 2.5, bounding_offset: [1.0, 2.0, 3.0], model: None };
    for (group, ty) in [(b"scen", SCENERY_TYPE), (b"mach", MACHINE_TYPE)] {
        let root = object_root(group, &h, hlmt, mode).unwrap();
        assert_eq!(u16_at(&root.bytes, 0), ty as u16, "{}", FourCC(*group));
        assert_eq!(f32_at(&root.bytes, 4), 2.5);
        assert!(root.fixups.iter().any(|f| matches!(f.kind, FixupKind::TagRef(id) if id == hlmt)));
        let predicted = root.fixups.iter().find_map(|f| match &f.kind {
            FixupKind::Block { count: 1, child } if child.fixups.iter().any(|g| matches!(g.kind, FixupKind::TagId(id) if id == mode)) => Some(child),
            _ => None,
        });
        let p = predicted.expect("the mode as a predicted resource");
        assert_eq!(u16_at(&p.bytes, 0), 2, "kind 2");
        assert_eq!(u16_at(&p.bytes, 2), u16::MAX, "index -1");
        if group == b"mach" {
            assert_eq!(u16_at(&root.bytes, 0x11c), PLATFORM as u16, "machine type platform");
        }
    }
    assert!(object_root(b"bloc", &h, hlmt, mode).is_err());
}

#[test]
fn the_sky_stays_where_it_was_built() {
    let mut refs = Refs::new();
    let mode = refs.id(&TagKey::new(FourCC(*b"mode"), "halo3\\levels\\test\\sky\\sky_strips"));
    let root = sky_root(mode, [0.25, 0.5, 0.75]).unwrap();
    assert_eq!(tag_ref_at(&root, 0), Some(mode));
    assert_eq!(f32_at(&root.bytes, 0x14), 1.0, "model scale");
    // The camera translation scale's default is 1 (the sky follows the
    // camera); 0 keeps Halo 3's sky object where it stands.
    assert_eq!(f32_at(&root.bytes, 0x18), 0.0);
    assert_eq!([0x34, 0x38, 0x3c].map(|at| f32_at(&root.bytes, at)), [0.25, 0.5, 0.75]);
}
