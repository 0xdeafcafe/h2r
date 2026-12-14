//! The object, model, collision and sky layouts on invented tags; the disc
//! tier converts Guardian's objects through the import
//! (`h3_store_import_tests`).

use h1_store::Refs;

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
fn explicit_prop_shadow_policy_requires_the_source_caster_flag_clear() {
    let mut refs = Refs::new();
    let hlmt = refs.id(&TagKey::new(FourCC(*b"hlmt"), "halo3\\objects\\test\\test"));
    let mode = refs.id(&TagKey::new(FourCC(*b"mode"), "halo3\\objects\\test\\test"));
    for (policy, flags, expected) in [(0u16, 0u16, 0), (1, 0, 0), (2, 0x2000, 2), (2, 1, 0), (3, 0, 0)] {
        let mut bytes = with_ref(header::LEN, header::MODEL, b"hlmt", 0xe174_0003);
        bytes[2..4].copy_from_slice(&flags.to_be_bytes());
        bytes[0x18..0x1a].copy_from_slice(&policy.to_be_bytes());
        let h = Header::read(&bytes, "prop").unwrap();
        for group in [b"bloc", b"scen", b"mach", b"ctrl"] {
            let root = object_root(group, &h, hlmt, mode).unwrap();
            assert_eq!(u16_at(&root.bytes, 0x18), expected, "{} flags {flags:#x} policy {policy}", FourCC(*group));
            assert_eq!(u16_at(&root.bytes, 2), 0, "unrelated source flags must stay out");
        }
    }
}

#[test]
#[ignore = "reads the Halo 3 and Halo 2 discs"]
fn disc_last_resort_coil_keeps_its_shadow_policy_and_range() {
    let path = crate::tests::iso_path().expect("set H3_ISO");
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "zanzibar").unwrap();
    let source = crate::materials::read_globals(&mut set.main).unwrap();
    let globals = crate::materials::globals(&crate::tests::disc_halo2_globals(), &source);
    let path = r"objects\gear\human\military\fusion_coil\fusion_coil";
    let id = set.main.find_tag(path, h3_map::FourCc::new("bloc").unwrap()).unwrap();
    let obj = convert_object(&mut set, id, "halo3\\", &globals).unwrap();
    let prop = obj.tags.iter().find(|t| t.key == obj.key).unwrap();
    let model = obj.tags.iter().find(|t| t.key.group.0 == *b"hlmt").unwrap();
    assert_eq!(u16_at(&prop.root.bytes, 0x18), 2);
    assert_eq!(u16_at(&model.root.bytes, 0x4c), 0);
    assert_eq!(f32_at(&model.root.bytes, 0x34 + 4 * 4), 10.0);
    prop.to_store().unwrap();
    model.to_store().unwrap();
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
            group: h3_map::FourCc::new("rmsh").unwrap(),
        }],
        meshes: vec![ModelMesh {
            mesh: Mesh {
                vertices: vec![v([0.0, 0.0, 0.0]), v([1.0, 0.0, 0.0]), v([0.0, 1.0, 0.0])],
                parts: vec![Part { material: 0, kind: 0, triangles: vec![[0, 1, 2]] }],
                left_out: Vec::new(),
                colours: Vec::new(),
                water: Vec::new(),
            },
            node: 0,
        }],
        losses: Vec::new(),
    }
}

#[test]
fn shadow_lod_uses_the_source_detail_distance_in_the_last_halo2_slot() {
    let key = TagKey::new(FourCC(*b"hlmt"), "halo3\\objects\\test\\test");
    let h1 = model::to_halo1(&render_model(), false).unwrap();
    let mode = Refs::new().id(&TagKey::new(FourCC(*b"mode"), key.path.clone()));
    let convert = |source: &[u8]| {
        hlmt_root_edited(&h1, mode, None, None, None, &[], &mut |r| shadow_lod(r, source, &key))
    };
    let mut source = [0u8; 0x50];
    assert!(convert(&source[..0x4f]).is_err());
    for range in [-1.0f32, f32::NAN, f32::INFINITY] {
        source[0x4c..].copy_from_slice(&range.to_be_bytes());
        assert!(convert(&source).is_err());
    }
    source[0x48..0x4c].copy_from_slice(&37.0f32.to_be_bytes()); // animation LOD is separate
    for range in [0.0f32, 2.5, 15.0] {
        source[0x4c..].copy_from_slice(&range.to_be_bytes());
        let root = convert(&source).unwrap();
        let count = u16_at(&root.bytes, 0x4c);
        assert_eq!(count, 0);
        assert_eq!(f32_at(&root.bytes, 0x34 + 4 * usize::from(4 - count)), range);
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
    let root = hlmt_root(&h1, mode, Some((coll, &c, &globals)), None).unwrap();
    assert_eq!(tag_ref_at(&root, 0), Some(mode), "render model at +0");
    assert_eq!(tag_ref_at(&root, 0x20), None, "no physics model");
    assert!(root.fixups.iter().any(|f| matches!(f.kind, FixupKind::TagRef(id) if id == coll)));
    let (n, m) = child(&root, HLMT_MATERIALS).expect("the materials");
    assert_eq!((n, m.bytes.len()), (2, 2 * HLMT_MATERIAL));
    assert_eq!(string_at(m, 0), Some("metal_thin"));
    assert_eq!(string_at(m, 0xc), Some("hard_metal_thin"));
    assert_eq!((u32_at(&m.bytes, 4), u32_at(&m.bytes, 8), u16_at(&m.bytes, 0x10)), (0xffff_0000, 0xffff_0000, 7));
    assert_eq!(u32_at(&m.bytes, HLMT_MATERIAL + 8), 0xffff_0001);
    // With no collision model, no materials.
    let root = hlmt_root(&h1, mode, None, None).unwrap();
    assert!(child(&root, HLMT_MATERIALS).is_none());
}

#[test]
fn a_crate_s_hlmt_names_its_physics_model() {
    // Before, every converted hlmt named no physics model.
    let h1 = model::to_halo1(&render_model(), false).unwrap();
    let mut refs = Refs::new();
    let mode = refs.id(&TagKey::new(FourCC(*b"mode"), "halo3\\objects\\test\\test"));
    let phmo = refs.id(&TagKey::new(FourCC(*b"phmo"), "halo3\\objects\\test\\test"));
    let root = hlmt_root(&h1, mode, None, Some(phmo)).unwrap();
    assert_eq!(tag_ref_at(&root, 0x20), Some(phmo), "physics model at +0x20 (hlmt.txt)");
}

#[test]
fn an_object_root_is_its_halo2_type_with_the_model_as_its_predicted_resource() {
    let mut refs = Refs::new();
    let hlmt = refs.id(&TagKey::new(FourCC(*b"hlmt"), "halo3\\objects\\test\\test"));
    let mode = refs.id(&TagKey::new(FourCC(*b"mode"), "halo3\\objects\\test\\test"));
    let h = Header { object_type: 6, always_cast_shadow: false, bounding_radius: 2.5, bounding_offset: [1.0, 2.0, 3.0], model: None };
    for (group, ty) in [(b"scen", SCENERY_TYPE), (b"mach", MACHINE_TYPE), (b"bloc", CRATE_TYPE)] {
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
    assert!(object_root(b"weap", &h, hlmt, mode).is_err());
    // A crate is the object header and its own tail (bloc.txt, 0xc0), then
    // the water area (0xc0..0x100) at its defaults: no bit, no values.
    let root = object_root(b"bloc", &h, hlmt, mode).unwrap();
    assert_eq!(root.bytes.len(), 0x100);
    assert_eq!(u32_at(&root.bytes, 0xc4), 0, "h3_water_flags");
    assert!(root.bytes[0xc8..].iter().all(|b| *b == 0), "the water values at their defaults");
    // A scenery's area is 0xc8..0x104, a machine's 0x13c..0x178.
    for (group, size, flags) in [(b"scen", 0x104, 0xc8), (b"mach", 0x178, 0x13c)] {
        let root = object_root(group, &h, hlmt, mode).unwrap();
        assert_eq!(root.bytes.len(), size, "{}", FourCC(*group));
        assert_eq!(u32_at(&root.bytes, flags), 0, "{}: h3_water_flags", FourCC(*group));
        assert!(root.bytes[flags + 4..].iter().all(|b| *b == 0), "{}: the water values at their defaults", FourCC(*group));
    }
}

/// A box from `lo` to `hi` as a collision BSP, solid inside: six outward
/// planes (`n . p - d`), a node chain whose fronts are open and whose last
/// back is solid, and the eight corners (what bounds the cells).
fn box_bsp(lo: [f32; 3], hi: [f32; 3]) -> Bsp {
    use tags::collision::{Child, Node3d, Plane, Vertex};
    let mut planes = Vec::new();
    for a in 0..3 {
        let mut n = [0.0f32; 3];
        n[a] = 1.0;
        planes.push(Plane([n[0], n[1], n[2], hi[a]]));
        n[a] = -1.0;
        planes.push(Plane([n[0], n[1], n[2], -lo[a]]));
    }
    Bsp {
        nodes: (0..6u32)
            .map(|i| Node3d { plane: i as u16, front: Child::Leaf(0), back: if i == 5 { Child::None } else { Child::Node(i + 1) } })
            .collect(),
        planes,
        vertices: (0..8)
            .map(|i: usize| Vertex { point: std::array::from_fn(|a| if i >> a & 1 == 1 { hi[a] } else { lo[a] }), edge: 0 })
            .collect(),
        ..Bsp::default()
    }
}

#[test]
fn debris_requires_one_freely_moving_body() {
    use crate::physics_shapes::BodyMotion;
    let body = BodyMotion { motion: Some(2), mass: 6.0, ..Default::default() };
    assert!(debris_body(1, &body));
    assert!(!debris_body(2, &body));
    assert!(!debris_body(1, &BodyMotion { motion: None, ..body }));
    assert!(!debris_body(1, &BodyMotion { phantoms: 1, ..body }));
    assert!(!debris_body(1, &BodyMotion { motors: 1, ..body }));
    assert!(!debris_body(1, &BodyMotion { mass: 0.0, ..body }));
    assert!(!debris_body(1, &BodyMotion { mass: f32::NAN, ..body }));
}

fn crate_collision(bsp: Bsp) -> Collision {
    Collision {
        materials: names(&["metal_thin"]),
        regions: vec![CollRegion {
            name: "default".into(),
            permutations: vec![("default".into(), vec![(0, bsp)]), ("damaged".into(), vec![(0, Bsp::default())])],
        }],
        nodes: vec![("root".into(), 0, -1, -1, -1)],
        spheres: Vec::new(),
        dropped: Default::default(),
    }
}

/// The first rigid body of a built `phmo` (`+0x38`, `0x90` each).
fn first_body(root: &Block) -> Vec<u8> {
    let (n, rbs) = child(root, 0x38).expect("rigid bodies");
    assert_eq!((n, rbs.bytes.len()), (1, 0x90), "one rigid body");
    rbs.bytes.clone()
}

#[test]
fn a_crate_stands_on_one_fixed_body_cut_from_its_collision() {
    // Before, a crate's physics model was not converted and the crate not
    // placed.
    let mut m = render_model();
    m.nodes[0].translation = [0.0, 0.0, 5.0];
    let h1 = model::to_halo1(&m, false).unwrap();
    let c = crate_collision(box_bsp([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]));
    let (root, note) = crate_physics(&c, &h1).unwrap();
    assert!(note.is_none());
    let rb = first_body(&root);
    assert_eq!(u16_at(&rb, 0), u16::MAX, "on the object, node -1");
    // The box, carried by its node's default pose: centre (0.5, 1, 6.5).
    let centre = [8, 0xc, 0x10].map(|at| f32_at(&rb, at));
    assert!((centre[0] - 0.5).abs() < 1e-4 && (centre[1] - 1.0).abs() < 1e-4 && (centre[2] - 6.5).abs() < 1e-4, "{centre:?}");
    let radius = f32_at(&rb, 0x14);
    assert!((radius - 14f32.sqrt() / 2.0).abs() < 1e-4, "{radius}");
    // No flag, motion 5 (Havok's fixed), the size class of its radius.
    assert_eq!((u16_at(&rb, 0x18), u16_at(&rb, 0x1a), u16_at(&rb, 0x1e)), (0, 5, h1_objects::rebuild::size_class(radius)));
    assert_eq!(f32_at(&rb, 0x3c), CRATE_MASS);
    // One cell: one polyhedron (shape type 4) of eight corners.
    assert_eq!((u16_at(&rb, 0x38), u16_at(&rb, 0x3a)), (4, 0));
    let (n, _) = child(&root, 0x70).expect("polyhedra");
    assert_eq!(n, 1);
}

/// A phantom of one box above the crate, of one type.
fn lift_phantoms() -> h1_objects::rebuild::Phantoms {
    use crate::physics_shapes::{Piece, box_points};
    use h1_objects::rebuild::{PhantomBody, PhantomType, Phantoms};
    let id = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let hull = crate::phantoms::hull_of(&Piece { points: box_points([1.0, 1.0, 2.0], &id, [0.0, 0.0, 5.0]), material: 0, flat: false })
        .expect("a box closes");
    Phantoms {
        types: vec![PhantomType { flags: 2, sizes: [1, 4], direction: (8.0, 12.5), ..Default::default() }],
        bodies: vec![PhantomBody { node: -1, pieces: vec![hull], phantom_type: 0 }],
    }
}

#[test]
fn a_crate_with_a_phantom_pushes_through_one_more_fixed_body() {
    let h1 = model::to_halo1(&render_model(), false).unwrap();
    let c = crate_collision(box_bsp([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]));
    let (root, note) = crate_physics_with(&c, &h1, &lift_phantoms()).unwrap();
    assert!(note.is_none());
    // The solid body, then the phantom's: a fixed body of shape type 6.
    let (n, rbs) = child(&root, 0x38).expect("rigid bodies");
    assert_eq!((n, rbs.bytes.len()), (2, 0x120));
    let phantom = &rbs.bytes[0x90..];
    assert_eq!((u16_at(phantom, 0x38), u16_at(phantom, 0x3a)), (6, 0));
    assert_eq!(u16_at(phantom, 0x1a), 5, "fixed");
    assert_eq!(u16_at(phantom, 0x8e), 1, "component processes phantom contacts");
    assert_eq!(u16_at(&rbs.bytes, 0x8e), 0, "solid body");
    assert_eq!(f32_at(phantom, 0x3c), 0.0, "no mass");
    assert_eq!((u16_at(&rbs.bytes, 0x38), u16_at(&rbs.bytes, 0x3a)), (4, 0), "the solid body is as without phantoms");
    // Its shape: the second polyhedron, named by the one type 6 shape.
    let (n, t6) = child(&root, 0x108).expect("type 6 shapes");
    assert_eq!((n, t6.bytes.len()), (1, 0x20));
    assert_eq!((u16_at(&t6.bytes, 0xc), u16_at(&t6.bytes, 0xe)), (4, 1));
    assert_eq!(u32_at(&t6.bytes, 0x1c), 1, "the callback key skips the solid material");
    let (n, polys) = child(&root, 0x70).expect("polyhedra");
    assert_eq!((n, polys.bytes.len()), (2, 0x200));
    // The solid names no wrapper. The phantom names wrapper 0 and material 1.
    assert_eq!((polys.bytes[0x1e], u16_at(&polys.bytes, 4)), (0xff, 0));
    assert_eq!((polys.bytes[0x100 + 0x1e], u16_at(&polys.bytes, 0x100 + 4)), (0, 1));
    // The materials: the solid's with no phantom type, the phantom's with 0.
    let (n, mats) = child(&root, 0x40).expect("materials");
    assert_eq!((n, mats.bytes.len()), (2, 24));
    assert_eq!((u16_at(&mats.bytes, 8) as i16, u16_at(&mats.bytes, 12 + 8) as i16), (-1, 0));
    // The type's terms at their offsets.
    let (n, types) = child(&root, 0x28).expect("phantom types");
    assert_eq!((n, types.bytes.len()), (1, 0x68));
    assert_eq!(u32_at(&types.bytes, 0), 2);
    assert_eq!(&types.bytes[4..6], &[1, 4]);
    assert_eq!((f32_at(&types.bytes, 0x30), f32_at(&types.bytes, 0x34)), (8.0, 12.5));
}

#[test]
fn phantom_callbacks_resolve_reordered_and_shared_materials() {
    let mut ph = lift_phantoms();
    ph.types.push(h1_objects::rebuild::PhantomType { direction: (11.2, 11.2), ..Default::default() });
    let mut launch = ph.bodies[0].clone();
    launch.phantom_type = 1;
    ph.bodies.insert(0, launch.clone());
    // A list shares one callback and material across all its children.
    launch.pieces.push(launch.pieces[0].clone());
    ph.bodies.push(launch);
    let root = h1_objects::rebuild::physics_model_phantoms(&[], &[], h1_objects::rebuild::fixed_body(2.0), &[], None, &ph)
        .unwrap();
    let (_, callbacks) = child(&root, 0x108).unwrap();
    let (_, polys) = child(&root, 0x70).unwrap();
    let wrappers: Vec<_> = polys.bytes.chunks_exact(0x100).map(|row| row[0x1e]).collect();
    assert_eq!(wrappers, [0, 1, 2, 2]);
    let (_, mats) = child(&root, 0x40).unwrap();
    let (_, types) = child(&root, 0x28).unwrap();
    assert_eq!(u16_at(&callbacks.bytes, 2 * 0x20 + 0xc), 0xe);
    for (i, key, speed) in [(0, 1, 11.2), (1, 2, 12.5), (2, 1, 11.2)] {
        let material = u32_at(&callbacks.bytes, i * 0x20 + 0x1c) as usize;
        assert_eq!(material, key);
        let force = u16_at(&mats.bytes, material * 12 + 8) as usize;
        assert_eq!(f32_at(&types.bytes, force * 0x68 + 0x34), speed);
    }
}

#[test]
fn a_model_of_phantoms_alone_builds_with_no_solid_body() {
    let phantoms = lift_phantoms();
    let root = h1_objects::rebuild::physics_model_phantoms(&[], &[], h1_objects::rebuild::fixed_body(2.0), &[], None, &phantoms)
        .unwrap();
    let (n, bodies) = child(&root, 0x38).expect("rigid bodies");
    assert_eq!(n, 1);
    assert_eq!(u16_at(&bodies.bytes, 0x8e), 1, "single phantom body");
    let (n, _) = child(&root, 0x28).expect("phantom types");
    assert_eq!(n, 1);
}

#[test]
fn a_crate_with_no_collision_model_becomes_scenery() {
    // A crate whose model names a collision model or a physics model
    // (`collision`) has a shape to collide with; with neither it is
    // scenery.
    assert_eq!(halo2_group(b"bloc", true), Some(b"bloc"));
    assert_eq!(halo2_group(b"bloc", false), Some(b"scen"));
    assert_eq!(halo2_group(b"scen", false), Some(b"scen"));
    assert_eq!(halo2_group(b"ctrl", true), Some(b"ctrl"));
    assert_eq!(halo2_group(b"eqip", true), Some(b"scen"));
    assert_eq!(halo2_group(b"eqip", false), Some(b"scen"));
    assert_eq!(halo2_group(b"weap", true), None);
    assert!(CRATE_NO_COLLISION.contains("neither a collision model nor a physics model"));
}

#[test]
fn a_crate_with_no_solid_cell_is_refused() {
    let h1 = model::to_halo1(&render_model(), false).unwrap();
    let e = crate_physics(&crate_collision(Bsp::default()), &h1).unwrap_err().to_string();
    assert!(e.contains("no solid cell"), "{e}");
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

/// Valhalla's sun (`haze_skydome` pitch 45, heading 25): the unit vector
/// towards it and its `intensity * solid_angle`.
const VALHALLA_SUN: ([f32; 3], [f32; 3]) = ([0.641, 0.299, 0.707], [2.35, 2.0, 1.59]);

#[test]
fn a_skys_sun_is_a_yaw_and_pitch_and_a_hue() {
    let (yaw, pitch, colour) = sky_light_of(VALHALLA_SUN.0, VALHALLA_SUN.1).unwrap();
    // `sky_light::sun::to_sun` turns it back into the direction.
    let back = [pitch.cos() * yaw.cos(), pitch.cos() * yaw.sin(), pitch.sin()];
    for k in 0..3 {
        assert!((back[k] - VALHALLA_SUN.0[k]).abs() < 2e-3, "{back:?}");
    }
    assert_eq!(colour.iter().copied().fold(0.0f32, f32::max), 1.0, "the brightest channel is 1");
    assert!((colour[1] / colour[0] - 2.0 / 2.35).abs() < 1e-5, "the hue is kept");
    // A direction with no length, a colour with no light or a negative one is no sun.
    assert!(sky_light_of([0.0; 3], [1.0; 3]).is_none());
    assert!(sky_light_of([0.0, 0.0, 1.0], [0.0; 3]).is_none());
    assert!(sky_light_of([0.0, 0.0, 1.0], [1.0, -1.0, 1.0]).is_none());
    assert!(sky_light_of([f32::NAN, 0.0, 1.0], [1.0; 3]).is_none());
}

#[test]
fn a_converted_sky_carries_the_sun_its_model_names_as_its_one_light() {
    let mut refs = Refs::new();
    let mode = refs.id(&TagKey::new(FourCC(*b"mode"), "halo3\\levels\\test\\sky\\sky_strips"));
    let root = sky_root_with_sun(mode, [0.25, 0.5, 0.75], Some(VALHALLA_SUN)).unwrap();
    // `sky +0x78` `lights`, `0x34` each, its yaw and pitch at `+0xc`, `+0x10`.
    let (count, lights) = child(&root, 0x78).expect("a lights block");
    assert_eq!(count, 1);
    let (yaw, pitch) = (f32_at(&lights.bytes, 0xc), f32_at(&lights.bytes, 0x10));
    let (want_yaw, want_pitch, want_colour) = sky_light_of(VALHALLA_SUN.0, VALHALLA_SUN.1).unwrap();
    assert_eq!((yaw, pitch), (want_yaw, want_pitch));
    // Its one parameters element (`+0x2c`, `0x28`): the flags, the colour at `+8`, the power at `+0x14`.
    let (count, params) = child(lights, 0x2c).expect("a parameters block");
    assert_eq!(count, 1);
    assert_eq!(u32_at(&params.bytes, 0), 15);
    assert_eq!([8, 12, 16].map(|at| f32_at(&params.bytes, at)), want_colour);
    assert_eq!(f32_at(&params.bytes, 0x14), 1.0);
    // The rest of the sky is as `sky_root` writes it.
    assert_eq!(tag_ref_at(&root, 0), Some(mode));
    assert_eq!(f32_at(&root.bytes, 0x18), 0.0, "camera translation scale");
}

#[test]
fn a_sky_with_no_sun_has_no_light() {
    let mut refs = Refs::new();
    let mode = refs.id(&TagKey::new(FourCC(*b"mode"), "halo3\\levels\\test\\sky\\sky_strips"));
    for sun in [None, Some(([0.0; 3], [1.0; 3]))] {
        let root = sky_root_with_sun(mode, [0.25, 0.5, 0.75], sun).unwrap();
        assert!(child(&root, 0x78).is_none_or(|(count, _)| count == 0));
    }
}

// ---------------------------------------------------------------------------
// The Halo 2 disc.

/// Every crate placed on a retail Halo 2 map, read as the conversion writes
/// one: the crates block (`scnr +0x328`, `0x4c` each) and its palette
/// (`+0x330`, `0x28` each, the `bloc` at `+0`), the placement's object type
/// byte (`+0x2e`, 11), the `bloc`'s object type (`+0`, 11) and its `hlmt`
/// (`+0x34`), the `hlmt`'s physics model (`+0x20`), and a crate with a
/// physics model having no BSP physics slots in its `coll`
/// (docs/formats/tags/collision.md). Prints each map's count and the
/// physics models' rigid-body words.
///
/// ```sh
/// H2_DISC=... cargo xtask test -p h3_convert --disc
/// ```
#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn disc_retail_crates_are_laid_out_as_the_conversion_writes_them() {
    use std::collections::{BTreeMap, BTreeSet};
    use std::io::BufReader;
    use h1_objects::base::Base;
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let Some(disc) = std::env::var_os("H2_DISC").map(std::path::PathBuf::from).or_else(|| {
        [here.join("../../../disc/halo2.iso"), here.join("../../../../../../disc/halo2.iso")].into_iter().find(|p| p.exists())
    }) else {
        eprintln!("skipped: no Halo 2 disc (set H2_DISC)");
        return;
    };
    let open = || BufReader::new(std::fs::File::open(&disc).unwrap());
    let mut iso = xiso::Xiso::open(open()).unwrap();
    let l = map::scenario_layout::block(map::scenario_layout::BlockKind::Crates);
    let pal = l.palette.as_ref().unwrap();
    let u16_le = |b: &[u8], at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
    let (mut placed, mut maps, mut with_physics) = (0usize, 0usize, 0usize);
    let mut words: BTreeMap<[u16; 3], usize> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for e in iso.entries().unwrap() {
        let file = e.path.rsplit(['/', '\\']).next().unwrap_or("").to_ascii_lowercase();
        if !file.ends_with(".map") || ["shared.map", "single_player_shared.map", "mainmenu.map"].contains(&file.as_str()) {
            continue;
        }
        let at = iso.partition_offset() + u64::from(e.sector) * xiso::SECTOR;
        let mut m = map::Map::from_region(open(), at, e.size.into()).unwrap();
        let base = match Base::read(&mut m) {
            Ok(b) => b,
            Err(err) => {
                eprintln!("{file}: not read: {err}");
                continue;
            }
        };
        let scnr = base.tags.iter().find(|t| t.1 == FourCC(*b"scnr")).map(|t| t.0).expect("a scenario");
        let root = base.head(scnr, tags::defs::Defs::builtin().group(FourCC(*b"scnr")).unwrap().size.into()).unwrap();
        let n = u32_at(&root, l.offset as usize) as usize;
        maps += 1;
        eprintln!("{file}: {n} crates");
        for i in 0..n {
            let p = base.element(&root, l.offset as usize, l.stride as usize, i).unwrap().unwrap();
            assert_eq!(p[crate::scenario::placement::TYPE], crate::scenario::object_type::CRATE, "{file} crate {i}: object type at +0x2e");
            let slot = u16_le(&p, crate::scenario::placement::PALETTE) as i16;
            if slot < 0 {
                continue;
            }
            let entry = base.element(&root, pal.offset as usize, pal.stride as usize, slot as usize).unwrap().unwrap();
            let Some(bloc) = base.reference(&entry, 0) else { continue };
            let (group, name) = base.name(bloc).unwrap();
            assert_eq!(group, FourCC(*b"bloc"), "{file} crate {i}: the palette's +0");
            placed += 1;
            if !seen.insert(name.to_owned()) {
                continue;
            }
            let b = base.head(bloc, 0xc0).unwrap();
            assert_eq!(u32::from(u16_le(&b, 0)), CRATE_TYPE, "{name}: object type");
            let hlmt = base.reference(&b, 0x34).unwrap_or_else(|| panic!("{name}: no hlmt at +0x34"));
            assert_eq!(base.name(hlmt).unwrap().0, FourCC(*b"hlmt"));
            let h = base.head(hlmt, 0xfc).unwrap();
            let Some(phmo) = base.reference(&h, 0x20) else { continue };
            assert_eq!(base.name(phmo).unwrap().0, FourCC(*b"phmo"), "{name}: hlmt +0x20");
            with_physics += 1;
            let p = base.record(Defs::builtin().group(FourCC(*b"phmo")).unwrap(), phmo).unwrap();
            if let Some(Val::Block(rbs)) = p.at("rigid_bodies") {
                for rb in rbs {
                    let (x, y) = (rb.bytes("flags", 4).unwrap(), rb.bytes("no_phantom_body_index", 4).unwrap());
                    *words.entry([u16_le(&x, 0), u16_le(&x, 2), u16_le(&y, 2)]).or_default() += 1;
                }
            }
            // A crate with a physics model has no BSP physics slots.
            if let Some(coll) = base.reference(&h, 0x8) {
                let c = base.head(coll, 0x34).unwrap();
                for g in 0..u32_at(&c, 0x1c) as usize {
                    let region = base.element(&c, 0x1c, 12, g).unwrap().unwrap();
                    for k in 0..u32_at(&region, 4) as usize {
                        let perm = base.element(&region, 4, 0x14, k).unwrap().unwrap();
                        assert_eq!(u32_at(&perm, 0xc), 0, "{name}: region {g} permutation {k} has BSP physics slots");
                    }
                }
            }
        }
    }
    eprintln!("{maps} maps, {placed} crates placed, {} crates, {with_physics} with a physics model", seen.len());
    eprintln!("rigid body words (+0x18 flags, +0x1a motion, +0x1e size class): {words:?}");
    assert!(placed > 0, "no retail map places a crate");
    assert!(with_physics > 0, "no retail crate names a physics model");
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_push_bodies_activate_the_crate_update() {
    let path = crate::tests::iso_path().expect("set H3_ISO");
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "guardian").unwrap();
    // Use the actual target material table. A partial set of Halo 1
    // aliases cannot resolve all of the cannon's collision materials.
    let halo2 = crate::tests::disc_halo2_globals();
    for (name, solid) in [
        ("man_cannon_guardian_ii", true),
        ("man_cannon_guardian_iii", true),
        ("holy_light_guardian", false),
        ("minilift", false),
    ] {
        let tag = format!(r"objects\levels\multi\guardian\{name}\{name}");
        let id = set.main.find_tag(&tag, h3_map::FourCc::new("bloc").unwrap()).unwrap_or_else(|| panic!("no {tag}"));
        let o = convert_object(&mut set, id, "halo3\\", &halo2).unwrap();
        assert_eq!(&o.key.group.0, b"bloc", "{name}");
        assert_eq!(u16_at(&o.tags[0].root.bytes, 0), CRATE_TYPE as u16, "{name}");
        let physics = o.tags.iter().find(|t| t.key.group.0 == *b"phmo").unwrap();
        physics.to_store().unwrap();
        let (n, bodies) = child(&physics.root, 0x38).unwrap();
        let (wrappers, _) = child(&physics.root, 0x108).unwrap();
        assert!(wrappers > 0);
        assert_eq!(n > wrappers, solid, "{name}: {n} bodies, {wrappers} wrappers, {} {:?}", physics.key, o.losses);
        let mut enabled = 0;
        for row in bodies.bytes.chunks_exact(0x90) {
            let runtime = u16_at(row, 0x8e);
            assert_eq!(runtime, u16::from(u16_at(row, 0x38) == 6), "{name}");
            enabled += u32::from(runtime);
        }
        assert_eq!(enabled, wrappers, "{name}");
    }
}

/// Valhalla's pines are crates whose collision (open trunk and branch
/// surfaces) has no solid cell: they are placed as scenery that keeps its
/// collision, not left out.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_a_pine_with_no_solid_cell_is_scenery_with_its_collision() {
    let Some(path) = crate::tests::iso_path() else { return };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "riverworld").unwrap();
    let id = set
        .main
        .find_tag("objects\\levels\\solo\\100_citadel\\foliage\\plant_tree_pine\\plant_tree_pine", h3_map::FourCc::new("bloc").unwrap())
        .unwrap();
    let mut halo2: Vec<String> = h1_convert::materials::MATERIALS.iter().map(|(_, h2)| (*h2).to_owned()).collect();
    halo2.push(crate::materials::DEFAULT.to_owned());
    let o = convert_object(&mut set, id, "halo3\\", &halo2).unwrap();
    assert_eq!(&o.key.group.0, b"scen");
    assert!(o.tags.iter().any(|t| &t.key.group.0 == b"coll"), "its collision is kept");
    assert!(!o.tags.iter().any(|t| &t.key.group.0 == b"phmo"), "no physics model");
    // A static object with an open collision loses nothing by it.
    assert!(!o.losses.iter().any(|(_, why)| why.contains("no solid cell") || why.contains("static:")), "{:?}", o.losses);
}

/// Valhalla's pines draw their branches: the leaf materials are foliage
/// (`rmfl`), which the standard family draws alpha tested, so no material
/// of either pine is left as the placeholder.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_pines_leaves_have_a_native_family() {
    let Some(path) = crate::tests::iso_path() else { return };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "riverworld").unwrap();
    let mut halo2: Vec<String> = h1_convert::materials::MATERIALS.iter().map(|(_, h2)| (*h2).to_owned()).collect();
    halo2.push(crate::materials::DEFAULT.to_owned());
    for name in ["plant_tree_pine", "plant_tree_pine_twist"] {
        let tag = format!("objects\\levels\\solo\\100_citadel\\foliage\\{name}\\{name}");
        let id = set.main.find_tag(&tag, h3_map::FourCc::new("bloc").unwrap()).unwrap_or_else(|| panic!("no {tag}"));
        let o = convert_object(&mut set, id, "halo3\\", &halo2).unwrap();
        let placeholders: Vec<_> = o.losses.iter().filter(|(_, why)| why.contains("no native family")).collect();
        assert!(placeholders.is_empty(), "{name}: {placeholders:?}");
    }
    let leaves: Vec<_> = set.main.tags_of_group(h3_map::FourCc::new("rmfl").unwrap());
    assert!(!leaves.is_empty());
    for id in leaves {
        assert_eq!(crate::shader::family_of(&mut set.main, id), Ok(h3_tags::shader::Family::Standard), "{:?}", set.main.tag_name(id));
    }
}

#[test]
fn shared_model_layouts_commit_prepared_objects_in_placement_order() {
    let mut first = ModelLayouts::default();
    let a = TagKey::new(FourCC(*b"hlmt"), r"halo3\model");
    let b = TagKey::new(FourCC(*b"coll"), r"halo3\collision");
    let prepare = |physics: bool| {
        let mut local = ModelLayouts::default();
        local.bind(&mut a.clone(), Some(&mut b.clone()), !physics, physics);
        local
    };
    for physics in [false, true] {
        let later = prepare(!physics);
        assert!(first.accept(prepare(physics)));
        assert!(first.accept(prepare(physics)));
        assert!(!first.accept(later));
        let (mut model, mut collision) = (a.clone(), b.clone());
        first.bind(&mut model, Some(&mut collision), physics, !physics);
        assert_ne!(model, a);
        assert_ne!(collision, b);
        assert!(first.accept(prepare(physics)));
        first = ModelLayouts::default();
    }
}

#[test]
fn shared_model_layouts_keep_the_first_key_and_reuse_each_other_layout() {
    let model = TagKey::new(FourCC(*b"hlmt"), r"halo3\shared");
    let collision = TagKey::new(FourCC(*b"coll"), r"halo3\shared");
    for first_is_scenery in [false, true] {
        let mut layouts = ModelLayouts::default();
        let mut bind = |scenery, physics| {
            let (mut m, mut c) = (model.clone(), collision.clone());
            layouts.bind(&mut m, Some(&mut c), scenery, physics);
            (m, c)
        };
        let first = bind(first_is_scenery, !first_is_scenery);
        let other = bind(!first_is_scenery, first_is_scenery);
        assert_eq!(first, (model.clone(), collision.clone()));
        assert_ne!(first.0, other.0);
        assert_ne!(first.1, other.1);
        assert_eq!(bind(!first_is_scenery, first_is_scenery), other);
        assert_eq!(bind(first_is_scenery, !first_is_scenery), first);
        // A device and a crate share collision without BSP slots. The
        // device does not name the crate's physics model.
        let device = bind(false, false);
        let body = bind(false, true);
        assert_eq!(device.1, body.1);
        assert_ne!(device.0, body.0);
    }
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_shared_area_emitters_keep_both_collision_layouts() {
    let path = crate::tests::iso_path().expect("set H3_ISO");
    let halo2 = crate::tests::disc_halo2_globals();
    for map in ["guardian", "riverworld", "zanzibar"] {
        let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), map).unwrap();
        let mut layouts = ModelLayouts::default();
        let mut written = BTreeMap::new();
        for (group, name) in [
            ("bloc", r"objects\multi\koth\koth_hill_static"),
            ("scen", r"objects\multi\ctf\ctf_respawn_zone"),
            ("scen", r"objects\multi\vip\vip_respawn_zone"),
        ] {
            let id = set.main.find_tag(name, h3_map::FourCc::new(group).unwrap()).unwrap();
            let o = convert_level_object(&mut set, id, "halo3\\", &halo2, None, None, &mut layouts).unwrap();
            let tag = |code: &[u8; 4]| o.tags.iter().find(|t| &t.key.group.0 == code).unwrap();
            let names = |parent: &Out, child: &Out| {
                parent.root.fixups.iter().any(|f| {
                    matches!(f.kind, FixupKind::TagRef(id) if parent.refs.key(id) == Some(&child.key))
                })
            };
            let (model, collision) = (tag(b"hlmt"), tag(b"coll"));
            assert!(names(&o.tags[0], model) && names(model, collision) && names(model, tag(b"mode")));
            assert_eq!(tag_ref_at(&model.root, 0x20).is_some(), group == "bloc");
            let (_, regions) = child(&collision.root, 0x1c).unwrap();
            let (_, perms) = child(regions, 4).unwrap();
            assert_eq!(child(perms, 0xc).is_some(), group == "scen");
            for t in [model, collision, tag(b"mode")] {
                let bytes = tags::repo::format::encode(&t.to_store().unwrap().tag);
                if let Some(previous) = written.insert(t.key.clone(), bytes.clone()) {
                    assert_eq!(bytes, previous, "{map} {name} {}", t.key);
                }
            }
        }
        assert_eq!(written.len(), 5, "two models, two collisions and one render model on {map}");
    }
}

/// Deadlock's and Zanzibar's machines and controls (Guardian holds none)
/// convert to Halo 2's `mach` and `ctrl` layout with the Halo 3 extension:
/// each written byte is the typed read's value
/// (docs/engine/sim-objects/devices.md, slice 1).
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_deadlock_and_zanzibar_devices_convert_to_halo_2_layout_with_the_extension() {
    let Some(path) = crate::tests::iso_path() else { return };
    let mut halo2: Vec<String> = h1_convert::materials::MATERIALS.iter().map(|(_, h2)| (*h2).to_owned()).collect();
    halo2.push(crate::materials::DEFAULT.to_owned());
    let (mut machines, mut controls) = (0, 0);
    for map in ["deadlock", "zanzibar"] {
        let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), map).unwrap();
        for code in ["mach", "ctrl"] {
            for id in set.main.tags_of_group(h3_map::FourCc::new(code).unwrap()) {
                let name = set.main.tag_name(id).unwrap_or("?").to_owned();
                let typed = set.main.read_typed(id).unwrap().root;
                let o = convert_object(&mut set, id, "halo3\\", &halo2).unwrap_or_else(|e| panic!("{map} {name}: {e}"));
                assert_eq!(o.key.group.0.as_slice(), code.as_bytes(), "{name}: own device class");
                let placed = &o.tags[0];
                assert_eq!(placed.key, o.key);
                placed.to_store().unwrap_or_else(|e| panic!("{name}: {e}"));
                let flags = typed.int("device_flags").unwrap() as u32;
                if code == "mach" {
                    machines += 1;
                    let b = &placed.root.bytes;
                    assert_eq!(b.len(), 0x178, "{name}");
                    assert_eq!(u16_at(b, 0), MACHINE_TYPE as u16);
                    assert_eq!(u32_at(b, 0xbc), flags & 1, "{name}: device flags bit 0");
                    assert_eq!(u32_at(b, 0x138), flags, "{name}: Halo 3's word, whole");
                    assert_eq!(i64::from(u16_at(b, 0x11c)), typed.int("machine_type").unwrap(), "{name}: machine type");
                    assert_eq!(i64::from(u16_at(b, 0x11e)), typed.int("machine_flags").unwrap() & 0x3f, "{name}: machine flags");
                    assert_eq!(f32_at(b, 0x120), typed.float("door_open_time").unwrap(), "{name}: door open time");
                    assert_eq!(f32_at(b, 0xc4), typed.float("power_acceleration_rate").unwrap(), "{name}: power acceleration");
                    assert_eq!(f32_at(b, 0x10c), typed.float("delay_time").unwrap(), "{name}: delay time");
                    if name.ends_with("deadlock_gate_v3") {
                        assert_eq!(u16_at(b, 0x11e), 8, "portal blocker, Halo 3's bit 3");
                        assert!((f32_at(b, 0x10c) - 0.2).abs() < 1e-6);
                    }
                    if name.ends_with("big_wheel") {
                        assert_eq!(u16_at(b, 0x11c), 2, "a gear");
                    }
                } else {
                    controls += 1;
                    assert!(!o.tags.iter().any(|t| &t.key.group.0 == b"mach" && t.key.path == o.key.path));
                    let b = &placed.root.bytes;
                    assert_eq!(b.len(), 0x148, "{name}");
                    assert_eq!(u16_at(b, 0), CONTROL_TYPE as u16);
                    assert_eq!(i64::from(u16_at(b, 0x11c)), typed.int("control_type").unwrap(), "{name}: control type");
                    assert_eq!(i64::from(u16_at(b, 0x11e)), typed.int("control_trigger").unwrap(), "{name}: trigger");
                    assert_eq!(u32_at(b, 0x144), flags, "{name}: Halo 3's word, whole");
                    assert!(
                        placed.root.fixups.iter().any(|f| f.offset == 0x124 && matches!(f.kind, FixupKind::StringId(_))),
                        "{name}: action string"
                    );
                }
            }
        }
    }
    assert!(machines >= 5 && controls >= 3, "{machines} machines, {controls} controls");
}

#[test]
fn a_crate_whose_halo_3_bodies_move_takes_their_motion_and_mass() {
    let m = render_model();
    let h1 = model::to_halo1(&m, false).unwrap();
    let c = crate_collision(box_bsp([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]));
    // A box-inertia body (Halo 3's motion 2, Halo 2's 2) of 35 kg.
    let (root, _) = crate_physics_moving(&c, &h1, &Phantoms::default(), Some((2, 35.0))).unwrap();
    let rb = first_body(&root);
    assert_eq!(u16_at(&rb, 0x1a), 2, "box inertia, not fixed");
    assert_eq!(f32_at(&rb, 0x3c), 35.0);
    // No mass is the crate's default; none moving is the fixed body.
    let (root, _) = crate_physics_moving(&c, &h1, &Phantoms::default(), Some((2, 0.0))).unwrap();
    assert_eq!(f32_at(&first_body(&root), 0x3c), CRATE_MASS);
    let (root, _) = crate_physics_moving(&c, &h1, &Phantoms::default(), None).unwrap();
    assert_eq!(u16_at(&first_body(&root), 0x1a), 5);
}

/// A collision of `n` boxes in a row (one BSP each, all on the first node):
/// `n` solid cells.
fn row_collision(n: usize) -> Collision {
    let mut c = crate_collision(Bsp::default());
    let bsps = (0..n).map(|i| (0, box_bsp([i as f32 * 2.0, 0.0, 0.0], [i as f32 * 2.0 + 1.0, 1.0, 1.0]))).collect();
    c.regions[0].permutations[0].1 = bsps;
    c
}

#[test]
fn a_static_crate_over_64_cells_keeps_every_cell_in_bodies_of_nearby_cells() {
    let h1 = model::to_halo1(&render_model(), false).unwrap();
    let c = row_collision(150);
    let (root, note) = crate_physics(&c, &h1).unwrap();
    assert!(note.is_none(), "nothing is enclosed: {note:?}");
    let (bodies, _) = child(&root, 0x38).expect("rigid bodies");
    let (polys, _) = child(&root, 0x70).expect("polyhedra");
    assert_eq!((bodies, polys), (4, 150), "150 cells halved at the median twice: four bodies of at most 64");
}

#[test]
fn split_cells_cuts_along_the_longest_side_and_loses_none() {
    use crate::physics_shapes::{Piece, box_points};
    use h1_objects::physics::Hull;
    let id = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let hulls: Vec<Hull> = (0..130)
        .map(|i| {
            let p = Piece { points: box_points([0.5, 0.5, 0.5], &id, [i as f32 * 2.0, 0.0, 0.0]), material: 0, flat: false };
            crate::phantoms::hull_of(&p).expect("a box")
        })
        .collect();
    let groups = split_cells(hulls, 64);
    assert_eq!(groups.iter().map(Vec::len).sum::<usize>(), 130);
    assert!(groups.iter().all(|g| !g.is_empty() && g.len() <= 64), "{:?}", groups.iter().map(Vec::len).collect::<Vec<_>>());
    // Along x, each group is a run: the groups' x ranges do not overlap.
    let mut ranges: Vec<(f32, f32)> = groups
        .iter()
        .map(|g| {
            let xs: Vec<f32> = g.iter().map(|h| h.aabb().0[0]).collect();
            (xs.iter().copied().fold(f32::MAX, f32::min), xs.iter().copied().fold(f32::MIN, f32::max))
        })
        .collect();
    ranges.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert!(ranges.windows(2).all(|w| w[0].1 < w[1].0), "{ranges:?}");
    assert_eq!(split_cells(Vec::new(), 64).len(), 1);
}

#[test]
fn a_moving_crate_over_64_cells_is_one_enclosed_body_named_by_design() {
    let h1 = model::to_halo1(&render_model(), false).unwrap();
    let c = row_collision(70);
    let (root, note) = crate_physics_moving(&c, &h1, &Phantoms::default(), Some((2, 35.0))).unwrap();
    let note = note.expect("named");
    assert!(note.contains("70 solid cells") && note.contains("(by design:"), "{note}");
    let (bodies, _) = child(&root, 0x38).expect("rigid bodies");
    assert_eq!(bodies, 1);
}

#[test]
fn a_moving_crate_uses_its_complete_solid_compound_before_enclosing() {
    use crate::physics_shapes::{Piece, Shapes, box_points};
    let mut model = render_model();
    model.nodes[0].translation = [0.0, 0.0, 5.0];
    let h1 = model::to_halo1(&model, false).unwrap();
    let c = row_collision(70);
    let wall = |x| Piece {
        points: box_points([0.25, 1.0, 1.0], &h1_objects::physics::Transform::IDENTITY.r, [x, 0.0, 1.0]),
        material: 0,
        flat: false,
    };
    let mut shapes = Shapes {
        bodies: vec![(0, vec![wall(-2.0), wall(2.0)])],
        ..Default::default()
    };
    let build = |sh: &Shapes| {
        crate_physics_with_shapes(&c, &h1, &Phantoms::default(), Some((2, 35.0)), Some(sh)).unwrap()
    };
    let (root, note) = build(&shapes);
    assert!(note.is_none(), "{note:?}");
    let rb = first_body(&root);
    assert_eq!((u16_at(&rb, 0x1a), u16_at(&rb, 0x38)), (2, 14));
    assert_eq!(f32_at(&rb, 0x3c), 35.0);
    let (count, pieces) = child(&root, 0x70).unwrap();
    assert_eq!(count, 2);
    for (row, x) in pieces.bytes.chunks_exact(0x100).zip([-2.0, 2.0]) {
        assert_eq!(f32_at(row, 0x30), 0.25);
        assert_eq!(f32_at(row, 0x40), x);
        assert_eq!(f32_at(row, 0x48), 6.0);
    }
    // The intact wall alone would open a hole. Retain the named fallback.
    shapes.bodies[0].1[1].points.clear();
    let (root, note) = build(&shapes);
    assert!(note.unwrap().contains("70 solid cells"));
    assert_eq!(u16_at(&first_body(&root), 0x38), 4);
}

#[test]
#[ignore = "reads the Halo 3 and Halo 2 discs"]
fn disc_tsavo_elevator_keeps_its_floor_and_walls_and_all_four_starts_clear() {
    let Some(path) = crate::tests::iso_path() else { return };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "030_outskirts").unwrap();
    let scenario = r"levels\solo\030_outskirts\030_outskirts";
    let scnr = set.main.find_tag(scenario, h3_map::FourCc::new("scnr").unwrap()).unwrap();
    let tag = set.main.read_typed(scnr).unwrap();
    let source = crate::scenario::read(&set.main, &tag.root, scenario).unwrap();
    let lift = source.placements.iter().find(|p| {
        p.object.as_ref().is_some_and(|o| o.name() == "elevator_hangar_damaged")
    }).unwrap();
    assert_eq!(lift.rotation, [0.0; 3]);
    assert!(lift.scale == 0.0 || lift.scale == 1.0);
    let path = &lift.object.as_ref().unwrap().path;
    let id = set.main.find_tag(path, h3_map::FourCc::new("scen").unwrap()).unwrap();
    let object = convert_object(&mut set, id, "halo3\\", &crate::tests::disc_halo2_globals()).unwrap();
    assert_eq!(&object.key.group.0, b"bloc");
    let physics = object.tags.iter().find(|t| t.key.group.0 == *b"phmo").unwrap();
    physics.to_store().unwrap();
    let rb = first_body(&physics.root);
    assert_eq!((u16_at(&rb, 0x1a), u16_at(&rb, 0x38)), (2, 14));
    let (count, polys) = child(&physics.root, 0x70).unwrap();
    assert_eq!(count, 18, "the authored list of boxes");
    let mut boxes = Vec::new();
    for row in polys.bytes.chunks_exact(0x100) {
        let half = [0x30, 0x34, 0x38].map(|i| f32_at(row, i));
        let center = [0x40, 0x44, 0x48].map(|i| f32_at(row, i));
        boxes.push((center, half));
    }
    // All 18 source boxes are axis aligned in the cabin. The bottom plate
    // and both side walls must still be solid in the transformed model.
    for point in [[0.0, 0.0, 0.5], [0.0, -1.2, 0.9], [0.0, 1.2, 0.9]] {
        assert!(boxes.iter().any(|(c, h)| (0..3).all(|i| (point[i] - c[i]).abs() <= h[i])), "{point:?}");
    }
    assert_eq!(source.starts.len(), 4);
    for start in &source.starts {
        // Halo 2's free-spot test (0x23bb70) lifts the standing capsule by
        // 0.0701. Its bottom and top sphere centres are 0.175 and 0.55.
        let [x, y, z] = std::array::from_fn(|i| start.position[i] - lift.position[i]);
        let lo = z + 0.0701 + 0.175;
        let hi = z + 0.0701 + 0.55;
        for (c, h) in &boxes {
            let dx = ((x - c[0]).abs() - h[0]).max(0.0);
            let dy = ((y - c[1]).abs() - h[1]).max(0.0);
            let dz = (lo - c[2] - h[2]).max(c[2] - h[2] - hi).max(0.0);
            assert!(dx * dx + dy * dy + dz * dz > 0.175 * 0.175, "{:?} blocked by {c:?} {h:?}", start.position);
        }
    }
}

#[test]
fn two_models_that_share_a_collision_but_push_differently_have_two_physics_model_tags() {
    // man_cannon_river and its short variant share one collision.
    let coll = TagKey::new(FourCC(*b"coll"), "levels\\man_cannon_river\\man_cannon_river");
    let own = TagKey::new(FourCC(*b"phmo"), "levels\\man_cannon_river_short\\man_cannon_river_short");
    assert_eq!(crate_phmo_key(&coll, None), TagKey::new(FourCC(*b"phmo"), coll.path.clone()));
    assert_eq!(crate_phmo_key(&coll, Some(&own)), own);
}

#[test]
#[ignore = "reads Halo's shielded monitor machine from the Halo 3 disc"]
fn disc_monitor_machine_keeps_the_shield_on_its_own_model() {
    let Some(path) = crate::tests::iso_path() else { return };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "120_halo").unwrap();
    let id = set.main.find_tag(r"objects\characters\monitor\monitor_boss", h3_map::FourCc::new("mach").unwrap()).unwrap();
    let source = crate::materials::read_globals(&mut set.main).unwrap();
    let globals = crate::materials::globals(&crate::tests::disc_halo2_globals(), &source);
    let object = convert_object(&mut set, id, "halo3\\", &globals).unwrap();
    let model = object.tags.iter().find(|t| t.key.group.0 == *b"hlmt").unwrap();
    let (count, row) = child(&model.root, 0x60).unwrap();
    assert_eq!(count, 1);
    assert_eq!(f32_at(&row.bytes, 0x28), 2_000_000_000.);
    assert_eq!(f32_at(&row.bytes, 0x8c), 20.);
    assert_eq!(string_at(row, 0x90), Some("energy_shield_invincible_monitor"));
    model.to_store().unwrap();
}

#[test]
#[ignore = "reads Cortana's shielded scenery and reactor crate from the Halo 3 disc"]
fn disc_cortana_targets_keep_collision_and_authored_shields() {
    let Some(path) = crate::tests::iso_path() else { return };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "110_hc").unwrap();
    let source = crate::materials::read_globals(&mut set.main).unwrap();
    let globals = crate::materials::globals(&crate::tests::disc_halo2_globals(), &source);
    for (path, group, vitality, material) in [
        (r"objects\levels\solo\110_hc\cortana_stasis_field\cortana_stasis_field", "scen", 200., "energy_shield_solid_melee"),
        (r"objects\levels\solo\060_floodship\reactor_pylon_crate\reactor_pylon_crate", "bloc", 60., "hard_metal_thin_cov"),
    ] {
        let id = set.main.find_tag(path, h3_map::FourCc::new(group).unwrap()).unwrap();
        let object = convert_object(&mut set, id, "halo3\\", &globals).unwrap();
        assert!(object.tags.iter().any(|t| t.key.group.0 == *b"coll"));
        let model = object.tags.iter().find(|t| t.key.group.0 == *b"hlmt").unwrap();
        let (count, row) = child(&model.root, 0x60).unwrap();
        assert_eq!(count, 1);
        assert_eq!(f32_at(&row.bytes, 0x28), 1.);
        assert_eq!(f32_at(&row.bytes, 0x8c), vitality);
        assert_eq!(string_at(row, 0x90), Some(material));
        model.to_store().unwrap();
        if group == "bloc" {
            for (tier, capacity) in [("heroic", 120.), ("legendary", 180.)] {
                let body = object.tags.iter().find(|t| t.key == pylons::variant(&object.key, tier)).unwrap();
                let hlmt = object.tags.iter().find(|t| t.key == pylons::variant(&model.key, tier)).unwrap();
                assert!(body.root.fixups.iter().any(|f| matches!(&f.kind,
                    FixupKind::TagRef(id) if body.refs.key(*id) == Some(&hlmt.key))));
                let (_, damage) = child(&hlmt.root, 0x60).unwrap();
                assert_eq!(f32_at(&damage.bytes, 0x8c), capacity);
                assert_eq!(string_at(damage, 0x90), Some(material));
                body.to_store().unwrap();
                hlmt.to_store().unwrap();
            }
        }
    }
}

#[test]
#[ignore = "reads the two Floodgate sky parents and the portal from the Halo 3 disc"]
fn disc_floodgate_binds_the_portal_to_each_sky_and_preserves_invalid_rows() {
    let Some(path) = crate::tests::iso_path() else { return };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "050_floodvoi").unwrap();
    let scnr_id = set.main.singleton(h3_map::FourCc::new("scnr").unwrap()).unwrap();
    let scnr = set.main.read_typed(scnr_id).unwrap();
    let src = crate::scenario::read(&set.main, &scnr.root, set.main.tag_name(scnr_id).unwrap()).unwrap();
    let mut children = src.sky_attachments;
    for (slot, index) in [(0, 126), (2, 181)] {
        let parent = src.skies[slot].as_ref().unwrap();
        let id = set.main.find_tag(&parent.path, h3_map::FourCc::new("scen").unwrap()).unwrap();
        let row = children.iter_mut().find(|a| a.scenery_index == index).unwrap();
        assert_eq!(row.sky_index, slot);
        assert_eq!(row.parent_marker, "portal");
        let (sky, bound) = convert_sky_with_children(
            &mut set, id, "halo3\\", [0.; 3], std::slice::from_ref(row),
        ).unwrap();
        assert_eq!(bound, BTreeSet::from([index]), "{:?}", sky.losses);
        assert!(sky.materials.iter().any(|k| k.group.0 == *b"rmsh" && k.path.ends_with(r"\portal_core@none")), "{:?}", sky.materials);
        let attached = sky.tags.iter().find(|t| t.key.group.0 == *b"mode").unwrap();
        assert!(attached.key.path.ends_with("_attached_strips"));
        for tag in &sky.tags {
            tag.to_store().unwrap();
        }
        row.parent_marker = "nonexistent_sky_socket".into();
        let (base, bound) = convert_sky_with_children(
            &mut set, id, "halo3\\", [0.; 3], std::slice::from_ref(row),
        ).unwrap();
        assert!(bound.is_empty());
        assert!(base.losses.iter().any(|(k, why)| k == &row.child.key("halo3\\")
            && why.contains(&format!("sky attachment for scenery {index}:"))));
        let original = base.tags.iter().find(|t| t.key.group.0 == *b"mode").unwrap();
        assert_ne!(original.key, attached.key);
        let bytes = |m: &Out| m.raw.iter().map(|(b, _)| b.len()).sum::<usize>();
        assert!(bytes(original) < bytes(attached));
    }
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_workertown_binds_the_ark_at_node_zero_and_keeps_the_other_sky_mask() {
    let Some(path) = crate::tests::iso_path() else { return };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "050_floodvoi").unwrap();
    let scnr_id = set.main.singleton(h3_map::FourCc::new("scnr").unwrap()).unwrap();
    let scnr = set.main.read_typed(scnr_id).unwrap();
    let src = crate::scenario::read(&set.main, &scnr.root, set.main.tag_name(scnr_id).unwrap()).unwrap();
    let row = src.sky_attachments.iter().find(|a| a.scenery_index == 180).unwrap();
    assert_eq!((row.sky_index, row.parent_marker.as_str(), row.connection_marker.as_str()), (2, "ark", "ark_object"));
    assert!(row.unsupported.is_none());
    let other = src.sky_attachments.iter().find(|a| a.scenery_index == 92).unwrap();
    assert_eq!(other.bsp_mask, 0x28);
    assert!(other.unsupported.as_deref().unwrap().contains("BSP mask"));
    let parent = src.skies[row.sky_index].as_ref().unwrap();
    let id = set.main.find_tag(&parent.path, h3_map::FourCc::new("scen").unwrap()).unwrap();
    let children: Vec<_> = src.sky_attachments.iter().filter(|a| a.sky_index == row.sky_index).cloned().collect();
    let (sky, bound) = convert_sky_with_children(&mut set, id, "halo3\\", [0.; 3], &children).unwrap();
    assert_eq!(bound, BTreeSet::from([180, 181]), "{:?}", sky.losses);
    for shader in [r"\ark_dome@none", r"\portal_core@none"] {
        assert!(sky.materials.iter().any(|m| m.path.ends_with(shader)), "{shader}: {:?}", sky.materials);
    }
    for tag in &sky.tags {
        tag.to_store().unwrap();
    }
}
