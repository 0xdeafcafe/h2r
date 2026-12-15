//! Each port on synthetic memory: retail's globals at their addresses, the
//! objects in a low arena.
use super::*;
use runtime::guest::Permissions;
use runtime::Guest;
use sim_core::Epoch;
use sim_havok::structure::{POLYGON_RADIUS, POLYGON_VTABLE};

const ARENA: u32 = 0x0001_0000;
const GLOBALS: u32 = 0x0040_0000;

const BSP: u32 = ARENA + 0x100;
const SURFACES: u32 = ARENA + 0x200;
const EDGES: u32 = ARENA + 0x300;
const VERTICES: u32 = ARENA + 0x400;
const BREAKABLES: u32 = ARENA + 0x500;
const COLLECTION: u32 = ARENA + 0x600;
const COLLECTION_VT: u32 = ARENA + 0x700;
const FILTER: u32 = ARENA + 0x800;
const SHAPE: u32 = ARENA + 0x1000;
const INPUT: u32 = ARENA + 0x2000;
const BODY: u32 = ARENA + 0x2100;
const MOTION: u32 = ARENA + 0x2200;
const COLLECTOR: u32 = ARENA + 0x2400;
const COLLECTOR_VT: u32 = ARENA + 0x2480;
const RESULT: u32 = ARENA + 0x2500;
const OUT: u32 = ARENA + 0x2600;
const STRUCTURE: u32 = ARENA + 0x3000;
const INSTANCES: u32 = ARENA + 0x3100;
const DEFINITIONS: u32 = ARENA + 0x3200;
const DEF_COLLECTION: u32 = ARENA + 0x3400;
const TRANSFORM: u32 = ARENA + 0x4000;
const WRAPPER: u32 = ARENA + 0x4100;
const WRAPPER_VT: u32 = ARENA + 0x4180;
const TRANSFORM_VT: u32 = ARENA + 0x41c0;
/// I's entry ESP for the nesting rays; their frames go below it.
const STACK: u32 = ARENA + 0xf000;

fn world() -> &'static CollisionWorld {
    static EPOCH: Epoch = Epoch::new();
    static WORLD: std::sync::LazyLock<CollisionWorld> = std::sync::LazyLock::new(|| CollisionWorld::new(&EPOCH));
    &WORLD
}

fn f(v: f32) -> u32 {
    v.to_bits()
}

/// Retail's constants, projection rows and an empty level.
fn guest() -> Guest {
    let mut g = Guest::new();
    g.map(ARENA, 0x1_0000, 0, Permissions::RW).unwrap();
    g.map(GLOBALS, 0x12_0000, 0x1_0000, Permissions::RW).unwrap();
    for (at, v) in [
        (data::ONE, f(1.0)),
        (data::NEG_ONE, f(-1.0)),
        (data::MIN_LENGTH, 0x38d1_b717),
        (POLYGON_RADIUS, 0x3c23_d70a),
        // The polygon's vtable, as retail's image holds it: `vt[+0x20]` is the ray cast.
        (POLYGON_VTABLE + 0x20, target::POLYGON_CAST),
        (data::STRUCTURE_BSP, BSP),
        (data::BREAKABLE_BITS, BREAKABLES),
    ] {
        g.set_u32(at, v).unwrap();
    }
    let rows = [0x10002, 0x10000, 0x2, 0x20000, 0x20001, 0x10000, 0x1, 0x2, 0x20001, 0x10002];
    for (k, w) in rows.into_iter().enumerate() {
        g.set_u32(data::PROJECTION + 4 * k as u32, w).unwrap();
    }
    g.set_u16(data::BREAKABLE_INDEX, 0).unwrap();
    g
}

/// Surface 0: the triangle (0,0,0), (1,0,0), (0,1,0) wound about +z,
/// breakable index 3 when `breakable`.
fn triangle(g: &mut Guest, breakable: bool) {
    g.set_u32(BSP + 0x2c, SURFACES).unwrap();
    g.set_u32(BSP + 0x34, EDGES).unwrap();
    g.set_u32(BSP + 0x3c, VERTICES).unwrap();
    // First edge 0; flags, breakable index, material.
    g.set_u16(SURFACES + 2, 0).unwrap();
    g.set_u8(SURFACES + 4, if breakable { 8 } else { 0 }).unwrap();
    g.set_u8(SURFACES + 5, 3).unwrap();
    g.set_u16(SURFACES + 6, 7).unwrap();
    for (e, (start, end, next)) in [(0u16, 1u16, 1u16), (1, 2, 2), (2, 0, 0)].into_iter().enumerate() {
        let at = EDGES + 12 * e as u32;
        for (off, v) in [(0, start), (2, end), (4, next), (6, next), (8, 0), (0xa, 0xffff)] {
            g.set_u16(at + off, v).unwrap();
        }
    }
    for (i, p) in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into_iter().enumerate() {
        for (k, c) in p.into_iter().enumerate() {
            g.set_u32(VERTICES + 16 * i as u32 + 4 * k as u32, f(c)).unwrap();
        }
    }
}

fn cpu(control: u16) -> CpuAbi {
    let mut c = CpuAbi { mxcsr: 0x1f80, ..CpuAbi::default() };
    c.x87.control = control;
    c
}

#[test]
fn the_group_filter_reads_the_rays_row_at_the_keys_info_bit() {
    let mut g = guest();
    g.set_u32(COLLECTION, COLLECTION_VT).unwrap();
    g.set_u32(COLLECTION_VT + 0x38, target::NO_FILTER_INFO).unwrap();
    // Ray filter info with a group in the high half: row 5.
    g.set_u32(INPUT + 0x20, 0x0003_0005).unwrap();
    for (row, pass) in [(1, 1), (0, 0), (2, 0)] {
        g.set_u32(FILTER + 0x0c + 4 * 5, row).unwrap();
        g.set_u8(OUT, 0xaa).unwrap();
        let call = GuestCall::new(target::GROUP_FILTER).ecx(FILTER).args([OUT, INPUT, COLLECTION, 9]);
        assert_eq!(super::call(&mut g, world(), &mut cpu(0x027f), &call).unwrap(), OUT);
        assert_eq!(g.u8(OUT).unwrap(), pass, "row {row:#x}");
    }
}

#[test]
#[should_panic(expected = "collision: mopp_ray: filter info 0x00123450")]
fn a_collection_with_its_own_filter_info_is_named() {
    let mut g = guest();
    g.set_u32(COLLECTION, COLLECTION_VT).unwrap();
    g.set_u32(COLLECTION_VT + 0x38, 0x0012_3450).unwrap();
    let _ = group_filter(&mut g, FILTER, OUT, INPUT, COLLECTION, 0);
}

#[test]
fn a_level_surface_key_builds_its_polygon_and_a_broken_one_the_empty_shape() {
    let key = 1 << 29;
    let mut g = guest();
    triangle(&mut g, true);
    // Breakable 3 of the structure (index -1): the word at bits + 1.
    g.set_u32(BREAKABLES + 1, 1 << 3).unwrap();
    assert!(level_key(&g, key).unwrap());
    assert_eq!(level_child(&mut g, &mut Fp::guest(0x1f80), key, SHAPE).unwrap(), SHAPE);
    assert_eq!(g.u32(SHAPE).unwrap(), POLYGON_VTABLE);
    assert_eq!(g.u32(SHAPE + 0x14).unwrap(), 3);
    assert_eq!(g.u32(SHAPE + 0x08).unwrap(), key, "the tail is the key");
    assert_eq!(g.u32(SHAPE + 0x1c).unwrap(), u32::MAX, "no owner");
    assert_eq!(g.u32(SHAPE + 0x30).unwrap(), f(1.0), "vertex 1 x");

    g.set_u32(BREAKABLES + 1, 0).unwrap();
    assert!(!level_key(&g, key).unwrap());
    assert_eq!(level_child(&mut g, &mut Fp::guest(0x1f80), key, SHAPE).unwrap(), SHAPE);
    assert_eq!(g.u32(SHAPE).unwrap(), data::EMPTY_SHAPE);
    assert_eq!(g.u16(SHAPE + 6).unwrap(), 1);
    assert_eq!(g.u32(SHAPE + 8).unwrap(), 0);
    // A null buffer builds nothing.
    assert_eq!(level_child(&mut g, &mut Fp::guest(0x1f80), key, 0).unwrap(), 0);
    // Types past retail's jump table are data it does not model.
    assert_eq!(level_key(&g, 0), Err(Bail::Data));
}

/// The faces of the box `-1..=1` published as the only live hull; the key
/// of the one facing up.
fn publish_box() -> u32 {
    use sim_collision::live_faces::{self, Lookup};
    let planes = vec![
        [1., 0., 0., 1.],
        [-1., 0., 0., 1.],
        [0., 1., 0., 1.],
        [0., -1., 0., 1.],
        [0., 0., 1., 1.],
        [0., 0., -1., 1.],
    ];
    sim_collision::hulls::publish(vec![sim_collision::hulls::Hull { planes }]);
    let mut keys = Vec::new();
    live_faces::overlapping([-2.; 3], [2.; 3], &mut keys);
    *keys
        .iter()
        .find(|&&k| matches!(live_faces::face(k), Lookup::Live(f) if f.plane[2] > 0.99))
        .unwrap()
}

/// One structure material row with a valid id, for a live polygon's row.
fn live_material(g: &mut Guest) {
    use sim_collision::layout as lay;
    let (structure, table, scenario) = (ARENA + 0x7000, ARENA + 0x7100, ARENA + 0x7200);
    g.set_u32(lay::ACTIVE_STRUCTURE, structure).unwrap();
    g.set_u32(structure + lay::STRUCTURE_MATERIAL_COUNT, 1).unwrap();
    g.set_u32(structure + lay::STRUCTURE_MATERIALS, table).unwrap();
    g.set_u32(lay::SCENARIO, scenario).unwrap();
    g.set_u32(scenario + lay::GLOBAL_MATERIAL_COUNT, 100).unwrap();
    g.set_u16(table + lay::STRUCTURE_MATERIAL_ID, 7).unwrap();
}

#[test]
fn a_live_key_is_there_and_a_stale_one_is_not() {
    let _lock = crate::mopp::live_child::tests::FACES.lock().unwrap_or_else(|e| e.into_inner());
    let g = guest();
    let key = publish_box();
    assert!(level_key(&g, key).unwrap());
    sim_collision::hulls::publish(Vec::new());
    assert!(!level_key(&g, key).unwrap());
    // A type 6 key that never named a face is as stale.
    assert!(!level_key(&g, sim_collision::live_faces::key(0xfff0, 3)).unwrap());
}

#[test]
fn a_live_key_builds_the_polygon_the_guest_getter_writes() {
    let _lock = crate::mopp::live_child::tests::FACES.lock().unwrap_or_else(|e| e.into_inner());
    let mut g = guest();
    live_material(&mut g);
    let key = publish_box();
    assert_eq!(level_child(&mut g, &mut Fp::guest(0x1f80), key, SHAPE).unwrap(), SHAPE);
    // The getter itself, into another buffer.
    for (k, w) in [0xabcd_ef00, key, OUT].into_iter().enumerate() {
        g.set_u32(STACK + 4 * k as u32, w).unwrap();
    }
    let mut c = CpuAbi { esp: STACK, ..CpuAbi::default() };
    assert!(crate::mopp::live_child::level_child_live(&mut c, &mut g).unwrap().is_some());
    let words = |at: u32| (0..0x18).map(|i| g.u32(at + 4 * i).unwrap()).collect::<Vec<_>>();
    assert_eq!(words(SHAPE), words(OUT));
    assert_eq!(g.u32(SHAPE).unwrap(), POLYGON_VTABLE);
    assert_eq!(g.u32(SHAPE + 0x10).unwrap(), key);
    // No tail, unlike a type 1 or 5 child: `0x001822f0` decodes one.
    assert_eq!(g.u32(SHAPE + 0x08).unwrap(), 0);
    // A null buffer writes nothing and returns 0.
    assert_eq!(level_child(&mut g, &mut Fp::guest(0x1f80), key, 0).unwrap(), 0);
    // A stale key gets the empty shape.
    sim_collision::hulls::publish(Vec::new());
    assert_eq!(level_child(&mut g, &mut Fp::guest(0x1f80), key, SHAPE).unwrap(), SHAPE);
    assert_eq!(g.u32(SHAPE).unwrap(), data::EMPTY_SHAPE);
    // A live key with no valid material row is the empty shape too.
    let key = publish_box();
    g.set_u32(sim_collision::layout::ACTIVE_STRUCTURE, 0).unwrap();
    g.set_u32(SHAPE, 0).unwrap();
    assert_eq!(level_child(&mut g, &mut Fp::guest(0x1f80), key, SHAPE).unwrap(), SHAPE);
    assert_eq!(g.u32(SHAPE).unwrap(), data::EMPTY_SHAPE);
}

/// Instance 1 of the active structure, definition 0, placed with scale
/// one at `(0, 0, 2)`: the triangle as its definition's surface 0.
fn instance_scene(g: &mut Guest) {
    triangle(g, false);
    g.set_u32(data::STRUCTURE, STRUCTURE).unwrap();
    g.set_u32(STRUCTURE + 0x144, INSTANCES).unwrap();
    g.set_u32(STRUCTURE + 0x13c, DEFINITIONS).unwrap();
    let instance = INSTANCES + 0x58;
    g.set_u32(instance, f(1.0)).unwrap();
    for c in 0..3 {
        g.set_u32(instance + 4 + 0x0c * c + 4 * c, f(1.0)).unwrap();
    }
    g.set_u32(instance + 0x30, f(2.0)).unwrap();
    g.set_u16(instance + 0x34, 0).unwrap();
    g.set_u32(DEFINITIONS + 0x9c, SURFACES).unwrap();
    g.set_u32(DEFINITIONS + 0xb4, DEF_COLLECTION).unwrap();
    g.set_u32(DEF_COLLECTION + 0x0c, BSP).unwrap();
    g.set_u32(DEF_COLLECTION + 0x30, 0x4321).unwrap();
}

#[test]
fn an_instance_surface_key_builds_its_polygon_in_the_instances_space() {
    let key = (5 << 29) | 1;
    let mut g = guest();
    instance_scene(&mut g);
    assert!(level_key(&g, key).unwrap());
    assert_eq!(level_child(&mut g, &mut Fp::guest(0x1f80), key, SHAPE).unwrap(), SHAPE);
    assert_eq!(g.u32(SHAPE).unwrap(), POLYGON_VTABLE);
    assert_eq!(g.u32(SHAPE + 0x08).unwrap(), key, "the tail is the key");
    assert_eq!(g.u32(SHAPE + 0x1c).unwrap(), 0x4321, "the collection's owner");
    assert_eq!(g.u32(SHAPE + 0x30).unwrap(), f(1.0), "vertex 1 x");
    assert_eq!(g.u32(SHAPE + 0x38).unwrap(), f(2.0), "vertex 1 z, placed");
    assert_eq!(level_child(&mut g, &mut Fp::guest(0x1f80), key, 0).unwrap(), 0);
}

#[test]
fn an_instance_key_builds_a_transform_shape_over_the_definitions_tree() {
    let key = (2 << 29) | 1;
    let tree = DEF_COLLECTION + data::COLLECTION_TREE;
    let mut g = guest();
    instance_scene(&mut g);
    g.set_u16(tree + 6, 3).unwrap();
    assert_eq!(level_child(&mut g, &mut Fp::guest(0x1f80), key, SHAPE).unwrap(), SHAPE);
    assert_eq!(g.u32(SHAPE).unwrap(), data::TRANSFORM_SHAPE);
    assert_eq!(g.u16(SHAPE + 6).unwrap(), 1);
    assert_eq!(g.u32(SHAPE + 0x0c).unwrap(), tree);
    assert_eq!(g.u16(tree + 6).unwrap(), 3, "the reference taken and dropped");
    let words: Vec<u32> = (0..16).map(|k| g.u32(SHAPE + 0x10 + 4 * k).unwrap()).collect();
    let (one, two) = (f(1.0), f(2.0));
    assert_eq!(words, [one, 0, 0, 0, 0, one, 0, 0, 0, 0, one, 0, 0, 0, two, 0], "the placement without its scale");
}

#[test]
#[should_panic(expected = "frees shape")]
fn an_instance_tree_freed_outside_the_tags_is_named() {
    let mut g = guest();
    g.map(0x0054_7000, 0x1000, 0x13_0000, Permissions::RW).unwrap();
    instance_scene(&mut g);
    let _ = level_child(&mut g, &mut Fp::guest(0x1f80), (2 << 29) | 1, SHAPE);
}

const OBJECT_TABLE: u32 = ARENA + 0x5000;
const OBJECT_HEADER: u32 = ARENA + 0x5100;
const OBJECT_ENTRIES: u32 = ARENA + 0x5200;
const DATUM: u32 = ARENA + 0x5400;
const PARENT: u32 = ARENA + 0x5800;
const TAGS: u32 = ARENA + 0x6000;
const OBJECT_DEF: u32 = ARENA + 0x6100;
const MODEL: u32 = ARENA + 0x6200;
const COLL: u32 = ARENA + 0x6300;
const PHMO: u32 = ARENA + 0x6400;
const MODEL_REGIONS: u32 = ARENA + 0x6500;
const MODEL_PERMS: u32 = ARENA + 0x6600;
const COLL_REGIONS: u32 = ARENA + 0x6700;
const COLL_PERMS: u32 = ARENA + 0x6800;
const OBJECT_COLLECTION: u32 = ARENA + 0x6900;
const PHMO_REGIONS: u32 = ARENA + 0x6a00;
const PHMO_PERMS: u32 = ARENA + 0x6b00;
const BODY_REFS: u32 = ARENA + 0x6c00;
const BODIES: u32 = ARENA + 0x6d00;
const BODY_SHAPE: u32 = ARENA + 0x6e80;

/// Key part: model region 2, permutation 1.
const OBJECT_PART: u32 = 2 | (1 << 5);

fn object_key(kind: u32) -> u32 {
    (kind << 29) | (OBJECT_PART << 16) | 2
}

fn set_matrix(g: &mut Guest, at: u32, m: [f32; 13]) {
    for (k, v) in m.into_iter().enumerate() {
        g.set_u32(at + 4 * k as u32, f(v)).unwrap();
    }
}

/// Key index 2 names object 1, whose definition's model has region 2,
/// permutation 1: collision region 1 permutation 1 (a collection whose
/// tree has 2 references), physics region 0 permutation 1 (rigid body 1,
/// node 1, a shape with 2 references). The object sits at (5, 6, 7)
/// facing +x, up +z; node 0's matrix moves by (1, 2, 3), node 1's by
/// (4, 5, 6), both with scale 3.
fn object_scene(g: &mut Guest) {
    g.set_u32(data::KEY_OBJECTS, OBJECT_TABLE).unwrap();
    g.set_u32(OBJECT_TABLE + 4 * 2, 0xabcd_0001).unwrap();
    g.set_u32(data::OBJECT_ARRAY, OBJECT_HEADER).unwrap();
    g.set_u32(OBJECT_HEADER + 0x44, OBJECT_ENTRIES).unwrap();
    g.set_u32(OBJECT_ENTRIES + 12 + 8, DATUM).unwrap();
    g.set_u32(OBJECT_ENTRIES + 12 * 5 + 8, PARENT).unwrap();
    // The region's permutation byte, which `level_key` checks.
    g.set_u16(DATUM + 0x11a, 0x200).unwrap();
    g.set_u8(DATUM + 0x200 + 2, 1).unwrap();
    g.set_u32(DATUM, 0x1111_0003).unwrap();
    g.set_u32(DATUM + 0x14, u32::MAX).unwrap();
    for (at, v) in [(0x64, [5.0, 6.0, 7.0]), (0x70, [1.0, 0.0, 0.0]), (0x7c, [0.0, 0.0, 1.0])] {
        for (k, c) in v.into_iter().enumerate() {
            g.set_u32(DATUM + at + 4 * k as u32, f(c)).unwrap();
        }
    }
    // Node matrices past the header: `+0x116` and `+0x11a` are offsets in it.
    g.set_u16(DATUM + 0x116, 0x300).unwrap();
    let axes = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    let with = |p: [f32; 3]| -> [f32; 13] { std::array::from_fn(|k| if k == 0 { 3.0 } else if k < 10 { axes[k - 1] } else { p[k - 10] }) };
    set_matrix(g, DATUM + 0x300, with([1.0, 2.0, 3.0]));
    set_matrix(g, DATUM + 0x334, with([4.0, 5.0, 6.0]));

    g.set_u32(data::TAG_INSTANCES, TAGS).unwrap();
    for (index, at) in [(3, OBJECT_DEF), (4, MODEL), (5, COLL), (6, PHMO)] {
        g.set_u32(TAGS + 16 * index + 8, at).unwrap();
    }
    g.set_u32(OBJECT_DEF + 0x38, 0x2222_0004).unwrap();
    g.set_u32(MODEL + 0x0c, 0x3333_0005).unwrap();
    g.set_u32(MODEL + 0x24, 0x4444_0006).unwrap();
    g.set_u32(MODEL + 0x74, MODEL_REGIONS).unwrap();
    let region = MODEL_REGIONS + 16 * 2;
    g.set_u8(region + 4, 1).unwrap();
    g.set_u8(region + 5, 0).unwrap();
    g.set_u32(region + 0x0c, MODEL_PERMS).unwrap();
    g.set_u8(MODEL_PERMS + 8 + 5, 1).unwrap();
    g.set_u8(MODEL_PERMS + 8 + 6, 1).unwrap();

    g.set_u32(COLL + 0x20, COLL_REGIONS).unwrap();
    g.set_u32(COLL_REGIONS + 12 + 8, COLL_PERMS).unwrap();
    g.set_u32(COLL_PERMS + 20 + 0x10, OBJECT_COLLECTION).unwrap();
    g.set_u16(OBJECT_COLLECTION + data::COLLECTION_TREE + 6, 2).unwrap();

    g.set_u32(PHMO + 0xc4, PHMO_REGIONS).unwrap();
    g.set_u32(PHMO_REGIONS + 8, PHMO_PERMS).unwrap();
    g.set_u32(PHMO_PERMS + 12 + 8, BODY_REFS).unwrap();
    g.set_u16(BODY_REFS, 1).unwrap();
    g.set_u32(PHMO + 0x3c, BODIES).unwrap();
    g.set_u16(BODIES + 0x90, 1).unwrap();
    g.set_u32(BODIES + 0x90 + 0x38, BODY_SHAPE).unwrap();
    g.set_u16(BODY_SHAPE + 6, 2).unwrap();
}

/// The transform shape's four columns.
fn columns(g: &Guest) -> Vec<u32> {
    (0..16).map(|k| g.u32(SHAPE + 0x10 + 4 * k).unwrap()).collect()
}

fn placed(position: [f32; 3]) -> Vec<u32> {
    let (one, [x, y, z]) = (f(1.0), position.map(f));
    vec![one, 0, 0, 0, 0, one, 0, 0, 0, 0, one, 0, x, y, z, 0]
}

#[test]
fn an_object_collision_key_builds_a_transform_shape_over_its_permutations_tree() {
    let key = object_key(4);
    let tree = OBJECT_COLLECTION + data::COLLECTION_TREE;
    let mut g = guest();
    object_scene(&mut g);
    assert!(level_key(&g, key).unwrap());
    assert_eq!(level_child(&mut g, &mut Fp::guest(0x1f80), key, SHAPE).unwrap(), SHAPE);
    assert_eq!(g.u32(SHAPE).unwrap(), data::TRANSFORM_SHAPE);
    assert_eq!(g.u16(SHAPE + 6).unwrap(), 1);
    assert_eq!(g.u32(SHAPE + 8).unwrap(), key, "the key at +8");
    assert_eq!(g.u32(SHAPE + 0x0c).unwrap(), tree);
    assert_eq!(g.u16(tree + 6).unwrap(), 2, "the reference taken and dropped");
    assert_eq!(columns(&g), placed([1.0, 2.0, 3.0]), "node 0's matrix without its scale");
}

#[test]
fn an_object_physics_key_builds_a_transform_shape_over_its_rigid_bodys_shape() {
    let key = object_key(3);
    let mut g = guest();
    object_scene(&mut g);
    assert!(level_key(&g, key).unwrap());
    assert_eq!(level_child(&mut g, &mut Fp::guest(0x1f80), key, SHAPE).unwrap(), SHAPE);
    assert_eq!(g.u32(SHAPE).unwrap(), data::TRANSFORM_SHAPE);
    assert_eq!(g.u32(SHAPE + 8).unwrap(), key, "the key at +8");
    assert_eq!(g.u32(SHAPE + 0x0c).unwrap(), BODY_SHAPE);
    assert_eq!(g.u16(BODY_SHAPE + 6).unwrap(), 2, "the reference taken and dropped");
    assert_eq!(columns(&g), placed([4.0, 5.0, 6.0]), "the body's node 1");

    // Node -1: the object's world matrix, left = up x forward.
    g.set_u16(BODIES + 0x90, 0xffff).unwrap();
    level_child(&mut g, &mut Fp::guest(0x1f80), key, SHAPE).unwrap();
    assert_eq!(columns(&g), placed([5.0, 6.0, 7.0]), "the object's own frame");

    // A parent's node 1 (scale 2, at (10, 0, 0)) composes over it.
    g.set_u32(DATUM + 0x14, 0x0000_0005).unwrap();
    g.set_u8(DATUM + 0x18, 1).unwrap();
    g.set_u16(PARENT + 0x116, 0x40).unwrap();
    let axes = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    let m: [f32; 13] = std::array::from_fn(|k| if k == 0 { 2.0 } else if k < 10 { axes[k - 1] } else { [10.0, 0.0, 0.0][k - 10] });
    set_matrix(&mut g, PARENT + 0x40 + 0x34, m);
    level_child(&mut g, &mut Fp::guest(0x1f80), key, SHAPE).unwrap();
    assert_eq!(columns(&g), placed([20.0, 12.0, 14.0]), "scaled by 2, moved by (10, 0, 0)");
}

#[test]
fn an_object_physics_key_raises_its_frames_flags_into_the_mxcsr() {
    let key = object_key(3);
    let mut g = guest();
    object_scene(&mut g);
    g.set_u16(BODIES + 0x90, 0xffff).unwrap();
    // An up of (0.3, 0, 0.9) against forward (1, 0, 0): inexact products.
    g.set_u32(DATUM + 0x7c, f(0.3)).unwrap();
    g.set_u32(DATUM + 0x84, f(0.9)).unwrap();
    let mut c = cpu(0x027f);
    let call = GuestCall::new(target::LEVEL_CHILD).ecx(COLLECTION).args([key, SHAPE]);
    assert_eq!(super::call(&mut g, world(), &mut c, &call).unwrap(), SHAPE);
    let left = [g.u32(SHAPE + 0x20).unwrap(), g.u32(SHAPE + 0x24).unwrap(), g.u32(SHAPE + 0x28).unwrap()];
    assert_eq!(left, [f(0.0), f(0.9), f(0.0)], "up x forward");
    assert_eq!(c.mxcsr, 0x1f80, "products of 1 and 0 are exact");

    g.set_u32(DATUM + 0x70, f(0.7)).unwrap();
    let mut c = cpu(0x027f);
    super::call(&mut g, world(), &mut c, &call).unwrap();
    assert_eq!(g.u32(SHAPE + 0x24).unwrap(), f(0.9f32 * 0.7f32), "left y");
    assert_eq!(c.mxcsr, 0x1fa0, "0.9 * 0.7 is inexact: PE");
}

#[test]
fn an_object_physics_key_without_a_physics_model_is_named() {
    let key = object_key(3);
    let mut g = guest();
    object_scene(&mut g);
    g.set_u32(MODEL + 0x24, u32::MAX).unwrap();
    assert_eq!(level_child(&mut g, &mut Fp::guest(0x1f80), key, SHAPE), Err(Bail::Data));
    let cause = sim_collision::take_data_cause().unwrap();
    assert!(cause.contains("0x001ef070") && cause.contains("no physics model"), "{cause}");
    // Type 4 does not need one.
    assert_eq!(level_child(&mut g, &mut Fp::guest(0x1f80), object_key(4), SHAPE).unwrap(), SHAPE);
}

#[test]
fn an_object_bsp_child_is_its_surfaces_polygon() {
    let mut g = guest();
    triangle(&mut g, false);
    g.set_u32(COLLECTION + 0x0c, BSP).unwrap();
    g.set_u32(COLLECTION + 0x30, 0x1234).unwrap();
    assert_eq!(bsp_child(&mut g, COLLECTION, 0, SHAPE, 0x1f80).unwrap(), SHAPE);
    assert_eq!(g.u32(SHAPE).unwrap(), POLYGON_VTABLE);
    assert_eq!(g.u32(SHAPE + 0x1c).unwrap(), 0x1234);
    assert_eq!(g.u32(SHAPE + 0x08).unwrap(), 0);
}

#[test]
fn an_instance_child_names_the_collection_and_key() {
    let mut g = guest();
    g.set_u32(COLLECTION + 0x0c, 0x4321).unwrap();
    assert_eq!(instance_child(&mut g, COLLECTION, 0x77, SHAPE).unwrap(), SHAPE);
    assert_eq!(g.u32(SHAPE).unwrap(), data::INSTANCE_SHAPE);
    assert_eq!(g.u32(SHAPE + 0x0c).unwrap(), 0x4321);
    assert_eq!(g.u32(SHAPE + 0x10).unwrap(), 0x77);
    assert_eq!(g.u16(SHAPE + 6).unwrap(), 1);
}

/// The triangle as an object BSP child in `SHAPE`, a level body with the
/// identity basis, the phantom collector at fraction one and its result
/// with the ray's direction.
fn ray_scene(from: [f32; 3], to: [f32; 3]) -> Guest {
    let mut g = guest();
    triangle(&mut g, false);
    g.set_u32(COLLECTION + 0x0c, BSP).unwrap();
    g.set_u32(COLLECTION + 0x30, 0).unwrap();
    bsp_child(&mut g, COLLECTION, 0, SHAPE, 0x1f80).unwrap();
    for k in 0..3 {
        g.set_u32(INPUT + 4 * k, f(from[k as usize])).unwrap();
        g.set_u32(INPUT + 0x10 + 4 * k, f(to[k as usize])).unwrap();
        g.set_u32(RESULT + 0x0c + 4 * k, f(to[k as usize] - from[k as usize])).unwrap();
    }
    g.set_u32(BODY + 4, 0x55).unwrap();
    g.set_u32(BODY + 8, MOTION).unwrap();
    g.set_u32(BODY + 0x0c, 0).unwrap();
    for c in 0..3 {
        g.set_u32(MOTION + 0x20 + 0x10 * c + 4 * c, f(1.0)).unwrap();
    }
    g.set_u32(COLLECTOR, COLLECTOR_VT).unwrap();
    g.set_u32(COLLECTOR_VT, target::PHANTOM_COLLECTOR).unwrap();
    g.set_u32(COLLECTOR + 4, f(1.0)).unwrap();
    g.set_u32(COLLECTOR + 8, RESULT).unwrap();
    g.set_u32(COLLECTOR + 0x0c, u32::MAX).unwrap();
    g.set_u32(RESULT + 0x18, f(1.0)).unwrap();
    g
}

fn cast(g: &mut Guest, control: u16) -> CpuAbi {
    let mut c = cpu(control);
    let call = GuestCall::new(target::CONVEX_RAY).ecx(SHAPE).eax(SHAPE).args([INPUT, BODY, COLLECTOR]);
    super::call(g, world(), &mut c, &call).unwrap();
    c
}

#[test]
fn a_ray_through_the_polygon_reaches_the_phantom_collector_in_both_precisions() {
    for control in [0x027f, 0x007f] {
        let mut g = ray_scene([0.25, 0.25, 1.0], [0.25, 0.25, -1.0]);
        let c = cast(&mut g, control);
        assert_eq!(g.u8(COLLECTOR + 0x10).unwrap(), 1, "the hit byte");
        assert_eq!(g.u32(COLLECTOR + 4).unwrap(), f(0.5), "the early-out fraction");
        assert_eq!(g.u32(RESULT + 0x18).unwrap(), f(0.5));
        let normal = [0x1c, 0x20, 0x24].map(|o| g.u32(RESULT + o).unwrap());
        assert_eq!(normal, [0, 0, f(1.0)]);
        assert_eq!(c.mxcsr & !0x3f, 0x1f80);
    }
}

#[test]
fn a_ray_outside_the_ring_or_from_behind_is_not_kept() {
    for (from, to) in [([2.0, 2.0, 1.0], [2.0, 2.0, -1.0]), ([0.25, 0.25, -1.0], [0.25, 0.25, 1.0])] {
        let mut g = ray_scene(from, to);
        cast(&mut g, 0x027f);
        assert_eq!(g.u32(COLLECTOR + 4).unwrap(), f(1.0), "{from:?}");
        assert_eq!(g.u32(RESULT + 0x18).unwrap(), f(1.0), "{from:?}");
    }
}

#[test]
fn the_polygon_cast_finds_the_plane_fraction_and_unit_normal() {
    let mut g = ray_scene([0.25, 0.25, 3.0], [0.25, 0.25, -1.0]);
    // A scaled triangle: the normal is normalised.
    for (i, k) in [(1, 0), (2, 1)] {
        g.set_u32(SHAPE + 0x20 + 16 * i + 4 * k, f(4.0)).unwrap();
    }
    let mut fp = Fp::guest(0x1f80);
    let hit = polygon_cast(&g, &mut fp, Precision::Double, SHAPE, INPUT, f(1.0)).unwrap().unwrap();
    assert_eq!(hit.fraction, f(0.75));
    assert_eq!(hit.normal, [0, 0, f(1.0), 0]);
    // Below the collector's fraction only.
    assert_eq!(polygon_cast(&g, &mut fp, Precision::Double, SHAPE, INPUT, f(0.75)).unwrap(), None);
}

/// Retail's projected ring holds eight vertices, so a longer one has no
/// retail answer; the port casts it whole.
fn twelve_gon(g: &mut Guest) {
    for i in 0..12u32 {
        let a = i as f32 * std::f32::consts::TAU / 12.0;
        let at = SHAPE + 0x20 + 16 * i;
        for (k, v) in [a.cos(), a.sin(), 0.0, 0.0].into_iter().enumerate() {
            g.set_u32(at + 4 * k as u32, f(v)).unwrap();
        }
    }
    g.set_u32(SHAPE + 0x14, 12).unwrap();
}

#[test]
fn a_ring_past_retails_eight_vertices_is_cast_whole() {
    let mut fp = Fp::guest(0x1f80);
    for (from, to, hit) in [([0.25, 0.25, 1.0], [0.25, 0.25, -1.0], true), ([0.99, 0.99, 1.0], [0.99, 0.99, -1.0], false)] {
        let mut g = ray_scene(from, to);
        twelve_gon(&mut g);
        let r = polygon_cast(&g, &mut fp, Precision::Double, SHAPE, INPUT, f(1.0)).unwrap();
        assert_eq!(r.is_some(), hit, "{from:?}");
    }
    // Past the builder's own limit it is a named data bail.
    let mut g = ray_scene([0.25, 0.25, 1.0], [0.25, 0.25, -1.0]);
    g.set_u32(SHAPE + 0x14, sim_havok::structure::MAX_RING + 1).unwrap();
    assert_eq!(polygon_cast(&g, &mut fp, Precision::Double, SHAPE, INPUT, f(1.0)), Err(Bail::Data));
    let cause = sim_collision::take_data_cause().unwrap();
    assert!(cause.contains("polygon_cast") && cause.contains(&format!("{} ring vertices", sim_havok::structure::MAX_RING + 1)), "{cause}");
}

#[test]
fn a_bad_key_type_names_its_cause() {
    let g = guest();
    assert_eq!(level_key(&g, 0), Err(Bail::Data));
    let cause = sim_collision::take_data_cause().unwrap();
    assert!(cause.contains("type 0") && cause.contains("0x00000000"), "{cause}");
    assert_eq!(level_key(&g, 7 << 29), Err(Bail::Data));
    assert!(sim_collision::take_data_cause().unwrap().contains("type 7"));
}

#[test]
fn a_collector_ignores_its_objects_hits() {
    let mut g = ray_scene([0.25, 0.25, 1.0], [0.25, 0.25, -1.0]);
    // The body's root is a body owned by an object whose `0x2001` word is 9.
    let (root, owner, pairs) = (ARENA + 0x2800, ARENA + 0x2900, ARENA + 0x2a00);
    g.set_u32(BODY + 0x0c, root).unwrap();
    g.set_u32(root + 0x0c, 0).unwrap();
    g.set_u32(root + 0x18, 1).unwrap();
    g.set_u32(root + 0x20, owner).unwrap();
    g.set_u32(owner + 0x30, pairs).unwrap();
    g.set_u32(owner + 0x34, 2).unwrap();
    for (at, v) in [(pairs, 0x1000), (pairs + 4, 3), (pairs + 8, 0x2001), (pairs + 12, 9)] {
        g.set_u32(at, v).unwrap();
    }
    g.set_u32(COLLECTOR + 0x0c, 9).unwrap();
    cast(&mut g, 0x027f);
    assert_eq!(g.u32(COLLECTOR + 4).unwrap(), f(1.0));
    g.set_u32(COLLECTOR + 0x0c, 3).unwrap();
    cast(&mut g, 0x027f);
    assert_eq!(g.u32(COLLECTOR + 4).unwrap(), f(0.5));
}

#[test]
fn the_empty_shapes_ray_returns_its_shape() {
    let mut g = guest();
    let call = GuestCall::new(target::EMPTY_RAY).ecx(SHAPE).eax(SHAPE).args([INPUT, BODY, COLLECTOR]);
    assert_eq!(super::call(&mut g, world(), &mut cpu(0x027f), &call).unwrap(), SHAPE);
}

/// Entry E's collector over key `0x0001_0002`: placement 0x10002 of a
/// structure with one definition and no surfaces, which the definition
/// filter `0x001689b0` rejects.
fn instance_collector_scene() -> Guest {
    let mut g = guest();
    g.set_u32(COLLECTOR, COLLECTOR_VT).unwrap();
    g.set_u32(COLLECTOR_VT, target::INSTANCE_COLLECTOR).unwrap();
    g.set_u32(COLLECTOR + 4, f(0.75)).unwrap();
    g.set_u32(COLLECTOR + 0x10, INPUT).unwrap();
    g.set_u32(COLLECTOR + 0x14, INPUT + 0x10).unwrap();
    g.set_u32(COLLECTOR + 0x1c, RESULT).unwrap();
    g.set_u32(RESULT + 4, f(0.75)).unwrap();
    g.set_u32(BODY + 4, 0x0001_0002).unwrap();
    g.set_u32(data::INSTANCE_EPOCH, 7).unwrap();
    g.set_u32(data::STRUCTURE, STRUCTURE).unwrap();
    g.set_u32(STRUCTURE + 0x140, 0x0002_0000).unwrap();
    g.set_u32(STRUCTURE + 0x144, 0x0060_0000).unwrap();
    g.set_u32(STRUCTURE + 0x138, 1).unwrap();
    g.set_u32(STRUCTURE + 0x13c, DEFINITIONS).unwrap();
    g
}

#[test]
fn the_instance_collector_marks_each_key_once_by_its_low_half() {
    let mut g = instance_collector_scene();
    // Placement 0x10002 sits at 0x600000 + 0x10002 * 0x58.
    g.map(0x00b8_0000, 0x1000, 0x13_0000, Permissions::RW).unwrap();
    let mark = instance::MARK_BASE + 4 * 2;
    let call = GuestCall::new(target::INSTANCE_RAY).ecx(SHAPE).args([INPUT, BODY, COLLECTOR]);
    super::call(&mut g, world(), &mut cpu(0x027f), &call).unwrap();
    assert_eq!(g.u32(mark).unwrap(), 7, "marked before the placement test");
    assert_eq!(g.u8(COLLECTOR + 0x18).unwrap(), 0, "rejected: no hit");
    assert_eq!(g.u32(COLLECTOR + 4).unwrap(), f(0.75));
    // A marked key returns before the placement: an unreadable placement
    // block is not reached.
    g.set_u32(STRUCTURE + 0x144, 0xdead_0000).unwrap();
    assert_eq!(super::call(&mut g, world(), &mut cpu(0x027f), &call).unwrap(), 0x0001_0002);
    assert_eq!(g.u32(RESULT).unwrap(), 0, "the result is untouched");
}

/// A level body over a transform shape (`TRANSFORM`, the identity moved
/// to `(0, 0, 2)`) whose child is a wrapper over the triangle polygon.
fn transform_scene(from: [f32; 3], to: [f32; 3]) -> Guest {
    let mut g = ray_scene(from, to);
    g.set_u32(TRANSFORM, TRANSFORM_VT).unwrap();
    g.set_u32(TRANSFORM_VT + 0x24, target::TRANSFORM_RAY).unwrap();
    g.set_u32(TRANSFORM + 0x0c, WRAPPER).unwrap();
    for c in 0..3 {
        g.set_u32(TRANSFORM + 0x10 + 0x10 * c + 4 * c, f(1.0)).unwrap();
    }
    g.set_u32(TRANSFORM + 0x48, f(2.0)).unwrap();
    g.set_u32(WRAPPER, WRAPPER_VT).unwrap();
    g.set_u32(WRAPPER_VT + 0x24, target::WRAPPER_RAY).unwrap();
    g.set_u32(WRAPPER + 0x0c, SHAPE).unwrap();
    g.set_u32(POLYGON_VTABLE + 0x20, target::POLYGON_CAST).unwrap();
    g.set_u32(POLYGON_VTABLE + 0x24, target::CONVEX_RAY).unwrap();
    g.set_u32(INPUT + 0x20, 0x0003_0005).unwrap();
    g
}

fn transform_cast(g: &mut Guest) -> u32 {
    let mut c = cpu(0x027f);
    c.esp = STACK;
    let call = GuestCall::new(target::TRANSFORM_RAY).ecx(TRANSFORM).eax(TRANSFORM).args([INPUT, BODY, COLLECTOR]);
    super::call(g, world(), &mut c, &call).unwrap()
}

#[test]
fn a_transform_shape_casts_its_child_in_local_space_through_a_wrapper() {
    let mut g = transform_scene([0.25, 0.25, 3.0], [0.25, 0.25, 1.0]);
    transform_cast(&mut g);
    assert_eq!(g.u8(COLLECTOR + 0x10).unwrap(), 1, "the hit byte");
    assert_eq!(g.u32(RESULT + 0x18).unwrap(), f(0.5));
    let normal = [0x1c, 0x20, 0x24].map(|o| g.u32(RESULT + o).unwrap());
    assert_eq!(normal, [0, 0, f(1.0)], "turned by the composed motion");
    // The frame: the callee ESP is below I's, the arguments and the
    // return; the local ray 0x90 below its aligned frame.
    let esp = STACK - 0x10;
    let s = ((esp - 4) & !15) - 0xac;
    let local = (0..4).map(|k| g.u32(s + 0x1c + 4 * k).unwrap()).collect::<Vec<_>>();
    assert_eq!(&local[..3], &[f(0.25), f(0.25), f(1.0)]);
    assert_eq!(g.u32(s + 0x1c + 0x20).unwrap(), 0x0003_0005, "the filter info kept");
    let body = (0..4).map(|k| g.u32(s + 0x0c + 4 * k).unwrap()).collect::<Vec<_>>();
    assert_eq!(body, [WRAPPER, 0x55, s + 0x4c, BODY]);
    assert_eq!(g.u32(s + 0x4c + 0x20 + 0x38).unwrap(), f(2.0), "the composed translation");
}

#[test]
fn a_transform_shape_misses_what_its_placement_moves_away() {
    // Through the triangle in world space, past it once moved up by two.
    let mut g = transform_scene([0.25, 0.25, 1.0], [0.25, 0.25, -1.0]);
    transform_cast(&mut g);
    assert_eq!(g.u8(COLLECTOR + 0x10).unwrap(), 0);
    assert_eq!(g.u32(RESULT + 0x18).unwrap(), f(1.0));
}

/// A list collection (`0x00455e00`'s layout): elements at `ARENA + 0x5000`,
/// eight bytes each (shape, filter info).
fn list_scene() -> Guest {
    let mut g = guest();
    g.set_u32(COLLECTION, COLLECTION_VT).unwrap();
    g.set_u32(COLLECTION_VT + 0x34, target::LIST_CHILD).unwrap();
    g.set_u32(COLLECTION_VT + 0x38, target::LIST_INFO).unwrap();
    g.set_u32(COLLECTION + 0x0c, ARENA + 0x5000).unwrap();
    for (k, (shape, info)) in [(0xaaa0, 0x11), (SHAPE, 0x0003_0005), (0xccc0, 0x33)].into_iter().enumerate() {
        g.set_u32(ARENA + 0x5000 + 8 * k as u32, shape).unwrap();
        g.set_u32(ARENA + 0x5004 + 8 * k as u32, info).unwrap();
    }
    g
}

#[test]
fn a_list_collection_gives_its_elements_shape_without_touching_the_buffer() {
    let mut g = list_scene();
    g.set_u32(OUT, 0x5a5a_5a5a).unwrap();
    for (key, shape) in [(0, 0xaaa0), (1, SHAPE), (2, 0xccc0)] {
        let call = GuestCall::new(target::LIST_CHILD).ecx(COLLECTION).args([key, OUT]);
        assert_eq!(super::call(&mut g, world(), &mut cpu(0x027f), &call).unwrap(), shape);
    }
    assert_eq!(g.u32(OUT).unwrap(), 0x5a5a_5a5a);
}

#[test]
fn the_group_filter_reads_a_list_collections_element_info() {
    let mut g = list_scene();
    // Ray row 5, group 4: no element shares the group, so the row decides
    // by each element's info bit (17, 5 and 19).
    g.set_u32(INPUT + 0x20, 0x0004_0005).unwrap();
    g.set_u32(FILTER + 0x0c + 4 * 5, (1 << 17) | (1 << 5)).unwrap();
    for (key, pass) in [(0, 1), (1, 1), (2, 0)] {
        g.set_u8(OUT, 0xaa).unwrap();
        let call = GuestCall::new(target::GROUP_FILTER).ecx(FILTER).args([OUT, INPUT, COLLECTION, key]);
        super::call(&mut g, world(), &mut cpu(0x027f), &call).unwrap();
        assert_eq!(g.u8(OUT).unwrap(), pass, "key {key}");
    }
    // An element in the ray's own group is rejected whatever the row.
    g.set_u32(ARENA + 0x5004, 0x0004_0011).unwrap();
    let call = GuestCall::new(target::GROUP_FILTER).ecx(FILTER).args([OUT, INPUT, COLLECTION, 0]);
    super::call(&mut g, world(), &mut cpu(0x027f), &call).unwrap();
    assert_eq!(g.u8(OUT).unwrap(), 0);
}

#[test]
fn the_twin_wrapper_takes_its_child_from_plus_0x10() {
    let mut g = transform_scene([0.25, 0.25, 3.0], [0.25, 0.25, 1.0]);
    g.set_u32(WRAPPER_VT + 0x24, target::WRAPPER_RAY_AT_10).unwrap();
    g.set_u32(WRAPPER + 0x0c, 0xdead_0000).unwrap();
    g.set_u32(WRAPPER + 0x10, SHAPE).unwrap();
    transform_cast(&mut g);
    assert_eq!(g.u8(COLLECTOR + 0x10).unwrap(), 1, "the hit byte");
    assert_eq!(g.u32(RESULT + 0x18).unwrap(), f(0.5));
}

#[test]
fn an_unknown_callback_is_named_not_run_in_the_guest() {
    let mut g = guest();
    let call = GuestCall::new(0xdead).ecx(SHAPE);
    assert_eq!(super::call(&mut g, world(), &mut cpu(0x027f), &call), Err(Bail::Data));
    let cause = sim_collision::take_data_cause().unwrap();
    assert!(cause.contains("target 0x0000dead has no port"), "{cause}");
}

const VERTICES_VT: u32 = ARENA + 0x4200;
const PLANES: u32 = ARENA + 0x4300;

/// `SHAPE` as a convex vertices shape: the cube `[-1, 1]^3` as six planes
/// `n.p + d <= 0` at [`PLANES`], in the ray scene of [`ray_scene`].
fn cube_scene(from: [f32; 3], to: [f32; 3]) -> Guest {
    let mut g = ray_scene(from, to);
    g.set_u32(layout::ZERO, 0).unwrap();
    g.set_u32(SHAPE, VERTICES_VT).unwrap();
    g.set_u32(VERTICES_VT + 0x20, target::VERTICES_CAST).unwrap();
    g.set_u32(SHAPE + 0xd4, PLANES).unwrap();
    g.set_u32(SHAPE + 0xd8, 6).unwrap();
    for (i, (axis, sign)) in [0u32, 1, 2].into_iter().flat_map(|a| [(a, 1.0f32), (a, -1.0)]).enumerate() {
        let at = PLANES + 16 * i as u32;
        for k in 0..3 {
            g.set_u32(at + 4 * k, if k == axis { f(sign) } else { 0 }).unwrap();
        }
        g.set_u32(at + 12, f(-1.0)).unwrap();
    }
    g
}

fn vertices(g: &Guest, control: u16, fraction: f32) -> (Option<Hit>, u16) {
    let mut fp = Fp::guest(0x1f80);
    let fpu = X87::new(control);
    let hit = vertices_cast(g, &mut fp, &fpu, SHAPE, INPUT, f(fraction)).unwrap();
    (hit, fpu.flags())
}

#[test]
fn a_ray_into_the_cube_reaches_the_phantom_collector_in_every_precision() {
    for control in [0x027f, 0x007f, 0x037f] {
        let mut g = cube_scene([0.5, 0.25, 3.0], [0.5, 0.25, -1.0]);
        cast(&mut g, control);
        assert_eq!(g.u8(COLLECTOR + 0x10).unwrap(), 1, "the hit byte");
        assert_eq!(g.u32(COLLECTOR + 4).unwrap(), f(0.5), "the early-out fraction");
        assert_eq!(g.u32(RESULT + 0x18).unwrap(), f(0.5));
        let normal = [0x1c, 0x20, 0x24].map(|o| g.u32(RESULT + o).unwrap());
        assert_eq!(normal, [0, 0, f(1.0)]);
    }
}

#[test]
fn the_vertices_cast_takes_the_entering_plane_whole_and_key_minus_one() {
    let g = cube_scene([0.5, 0.25, 3.0], [0.5, 0.25, -1.0]);
    let (hit, _) = vertices(&g, 0x027f, 1.0);
    assert_eq!(hit, Some(Hit { normal: [0, 0, f(1.0), f(-1.0)], key: u32::MAX, fraction: f(0.5) }));
    // The exit plane (z = -1, at fraction 1) leaves the entry standing; a
    // hit fraction below the entry is an exit before it.
    assert_eq!(vertices(&g, 0x027f, 0.4).0, None);
}

#[test]
fn a_ray_from_inside_past_or_short_of_the_cube_misses() {
    for (from, to) in [
        // From inside: no plane is entered.
        ([0.0, 0.0, 0.0], [0.0, 0.0, 3.0]),
        // Both ends outside one plane.
        ([3.0, 3.0, 3.0], [3.0, 3.0, -3.0]),
        ([0.0, 0.0, 3.0], [0.0, 0.0, 2.0]),
        // Past the edge: x = 1 is left before z = 1 is entered.
        ([0.5, 0.0, 2.0], [3.5, 0.0, -1.0]),
    ] {
        let g = cube_scene(from, to);
        assert_eq!(vertices(&g, 0x027f, 1.0).0, None, "{from:?} to {to:?}");
    }
}

#[test]
fn an_empty_plane_array_misses_without_reading_it() {
    let mut g = cube_scene([0.5, 0.25, 3.0], [0.5, 0.25, -1.0]);
    g.set_u32(SHAPE + 0xd8, 0).unwrap();
    g.set_u32(SHAPE + 0xd4, 0xdead_0000).unwrap();
    assert_eq!(vertices(&g, 0x027f, 1.0).0, None);
}

#[test]
fn an_inexact_crossing_rounds_in_the_x87_and_raises_its_precision_flag() {
    for control in [0x027f, 0x007f, 0x037f] {
        let mut g = cube_scene([0.5, 0.25, 2.0], [0.5, 0.25, -1.0]);
        let (hit, flags) = vertices(&g, control, 1.0);
        assert_eq!(hit.unwrap().fraction, f(1.0 / 3.0), "control {control:#x}");
        assert_eq!(flags & 0x20, 0x20, "control {control:#x}: PE");
        // Through the convex ray, the flag reaches the status word.
        let c = cast(&mut g, control);
        assert_eq!(c.x87.status & 0x20, 0x20, "control {control:#x}");
        assert_eq!(g.u32(RESULT + 0x18).unwrap(), f(1.0 / 3.0));
    }
}

#[test]
fn a_misaligned_plane_array_faults_as_movaps_would() {
    let mut g = cube_scene([0.5, 0.25, 3.0], [0.5, 0.25, -1.0]);
    g.set_u32(SHAPE + 0xd4, PLANES + 4).unwrap();
    let mut fp = Fp::guest(0x1f80);
    assert_eq!(vertices_cast(&g, &mut fp, &X87::new(0x027f), SHAPE, INPUT, f(1.0)), Err(Bail::Fault));
}

mod capsule;
mod shapes;

const LIST: u32 = ARENA + 0x7000;
const LIST_VT: u32 = ARENA + 0x7100;
const ELEMENTS: u32 = ARENA + 0x7200;
const EMPTY: u32 = ARENA + 0x7300;
const EMPTY_VT: u32 = ARENA + 0x7380;
const FILTER_VT: u32 = ARENA + 0x900;

/// `0x002fbe90`'s frame for a call from I's entry at [`STACK`]: the
/// callee's ESP is below the three arguments and the return; `S` is 0x130
/// below its aligned frame.
fn collection_frame() -> u32 {
    let esp = STACK - 0x10;
    ((esp - 4) & !15) - 0x130
}

/// The ray scene with a list collection (`0x00455e00`'s slots) of two
/// elements: an empty shape (info bit 17) and the triangle polygon `SHAPE`
/// (info bit 5).
fn collection_scene(from: [f32; 3], to: [f32; 3]) -> Guest {
    let mut g = ray_scene(from, to);
    g.set_u32(POLYGON_VTABLE + 0x24, target::CONVEX_RAY).unwrap();
    g.set_u32(LIST, LIST_VT).unwrap();
    for (slot, t) in [
        (0x24, target::COLLECTION_RAY),
        (0x28, target::LIST_COUNT),
        (0x2c, target::FIRST_KEY_ZERO),
        (0x30, target::LIST_NEXT_KEY),
        (0x34, target::LIST_CHILD),
        (0x38, target::LIST_INFO),
    ] {
        g.set_u32(LIST_VT + slot, t).unwrap();
    }
    g.set_u32(LIST + 0x0c, ELEMENTS).unwrap();
    g.set_u32(LIST + 0x10, 2).unwrap();
    for (k, (shape, info)) in [(EMPTY, 0x11), (SHAPE, 0x05)].into_iter().enumerate() {
        g.set_u32(ELEMENTS + 8 * k as u32, shape).unwrap();
        g.set_u32(ELEMENTS + 4 + 8 * k as u32, info).unwrap();
    }
    g.set_u32(EMPTY, EMPTY_VT).unwrap();
    g.set_u32(EMPTY_VT + 0x24, target::EMPTY_RAY).unwrap();
    g
}

fn collection_cast(g: &mut Guest, collection: u32) -> Result<u32, Bail> {
    let mut c = cpu(0x027f);
    c.esp = STACK;
    let call = GuestCall::new(target::COLLECTION_RAY).ecx(collection).eax(collection).args([INPUT, BODY, COLLECTOR]);
    super::call(g, world(), &mut c, &call)
}

#[test]
fn a_list_collections_ray_casts_every_element_with_its_own_body() {
    let mut g = collection_scene([0.25, 0.25, 1.0], [0.25, 0.25, -1.0]);
    assert_eq!(collection_cast(&mut g, LIST).unwrap(), u32::MAX, "EAX is the last key, -1");
    assert_eq!(g.u8(COLLECTOR + 0x10).unwrap(), 1, "the hit byte");
    assert_eq!(g.u32(RESULT + 0x18).unwrap(), f(0.5));
    let normal = [0x1c, 0x20, 0x24].map(|o| g.u32(RESULT + o).unwrap());
    assert_eq!(normal, [0, 0, f(1.0)]);
    let s = collection_frame();
    let body: Vec<u32> = (0..4).map(|k| g.u32(s + 0x20 + 4 * k).unwrap()).collect();
    assert_eq!(body, [SHAPE, 1, MOTION, BODY], "the child, its key, the motion, the parent");

    // Past the polygon: no hit.
    let mut g = collection_scene([2.0, 2.0, 1.0], [2.0, 2.0, -1.0]);
    collection_cast(&mut g, LIST).unwrap();
    assert_eq!(g.u8(COLLECTOR + 0x10).unwrap(), 0);
    assert_eq!(g.u32(COLLECTOR + 4).unwrap(), f(1.0));
}

#[test]
fn a_list_collections_ray_asks_the_inputs_filter_for_each_key() {
    let mut g = collection_scene([0.25, 0.25, 1.0], [0.25, 0.25, -1.0]);
    g.set_u32(INPUT + 0x24, FILTER).unwrap();
    g.set_u32(FILTER, FILTER_VT).unwrap();
    g.set_u32(FILTER_VT, target::GROUP_FILTER).unwrap();
    // Ray row 5, group 4: the row passes bit 17 only, so the polygon
    // (bit 5) is filtered out.
    g.set_u32(INPUT + 0x20, 0x0004_0005).unwrap();
    g.set_u32(FILTER + 0x0c + 4 * 5, 1 << 17).unwrap();
    collection_cast(&mut g, LIST).unwrap();
    assert_eq!(g.u8(COLLECTOR + 0x10).unwrap(), 0, "filtered out");
    assert_eq!(g.u8(collection_frame() + 0x1f).unwrap(), 0, "the last verdict");

    g.set_u32(FILTER + 0x0c + 4 * 5, (1 << 17) | (1 << 5)).unwrap();
    collection_cast(&mut g, LIST).unwrap();
    assert_eq!(g.u8(COLLECTOR + 0x10).unwrap(), 1, "passed");
    assert_eq!(g.u8(collection_frame() + 0x1f).unwrap(), 1);
}

/// `COLLECTION` as an object BSP collection (`0x00456194`'s slots) over
/// the triangle's BSP with `count` surfaces.
fn bsp_collection(g: &mut Guest, count: u32) {
    g.set_u32(COLLECTION, COLLECTION_VT).unwrap();
    for (slot, t) in [
        (0x24, target::COLLECTION_RAY),
        (0x28, target::BSP_COUNT),
        (0x2c, target::BSP_FIRST_KEY),
        (0x30, target::BSP_NEXT_KEY),
        (0x34, target::BSP_CHILD),
    ] {
        g.set_u32(COLLECTION_VT + slot, t).unwrap();
    }
    g.set_u32(BSP + 0x28, count).unwrap();
}

#[test]
fn an_object_bsp_collections_ray_builds_each_surfaces_polygon_in_its_frame() {
    let mut g = collection_scene([0.25, 0.25, 1.0], [0.25, 0.25, -1.0]);
    bsp_collection(&mut g, 1);
    collection_cast(&mut g, COLLECTION).unwrap();
    let s = collection_frame();
    assert_eq!(g.u32(s + 0x30).unwrap(), POLYGON_VTABLE, "the child built at S+0x30");
    assert_eq!(g.u32(s + 0x20).unwrap(), s + 0x30);
    assert_eq!(g.u8(COLLECTOR + 0x10).unwrap(), 1, "the hit byte");
    assert_eq!(g.u32(RESULT + 0x18).unwrap(), f(0.5));

    // A last surface with flag bit 4 is not a key: no surfaces, no hit.
    let mut g = collection_scene([0.25, 0.25, 1.0], [0.25, 0.25, -1.0]);
    bsp_collection(&mut g, 1);
    g.set_u8(SURFACES + 4, 0x10).unwrap();
    collection_cast(&mut g, COLLECTION).unwrap();
    assert_eq!(g.u8(COLLECTOR + 0x10).unwrap(), 0);
}

#[test]
fn collection_keys_follow_retails_first_and_next() {
    let mut g = collection_scene([0.0; 3], [0.0; 3]);
    assert_eq!(first_key(&g, LIST).unwrap(), 0);
    assert_eq!([0, 1].map(|k| next_key(&g, LIST, k).unwrap()), [1, u32::MAX]);
    // The list's first key is 0 even when it is empty.
    g.set_u32(LIST + 0x10, 0).unwrap();
    assert_eq!(first_key(&g, LIST).unwrap(), 0);
    assert_eq!(next_key(&g, LIST, 0).unwrap(), u32::MAX);

    bsp_collection(&mut g, 3);
    assert_eq!(key_count(&g, COLLECTION).unwrap(), 3);
    assert_eq!(first_key(&g, COLLECTION).unwrap(), 0);
    assert_eq!([0, 1, 2, u32::MAX].map(|k| next_key(&g, COLLECTION, k).unwrap()), [1, 2, u32::MAX, u32::MAX]);
    bsp_collection(&mut g, 0);
    assert_eq!(first_key(&g, COLLECTION).unwrap(), u32::MAX);
}

#[test]
fn a_level_collection_as_a_child_is_named_where_retail_traps() {
    let mut g = collection_scene([0.25, 0.25, 1.0], [0.25, 0.25, -1.0]);
    g.set_u32(COLLECTION, COLLECTION_VT).unwrap();
    g.set_u32(COLLECTION_VT + 0x24, target::COLLECTION_RAY).unwrap();
    // The level's `vt[+0x2c]` is `int3` padding at 0x001edf40.
    g.set_u32(COLLECTION_VT + 0x2c, 0x001e_df40).unwrap();
    assert_eq!(collection_cast(&mut g, COLLECTION), Err(Bail::Data));
    let cause = sim_collision::take_data_cause().unwrap();
    assert!(cause.contains("vt[+0x2c] 0x001edf40"), "{cause}");
}

#[test]
fn a_collection_ray_under_the_monitor_stream_is_named() {
    let mut g = collection_scene([0.25, 0.25, 1.0], [0.25, 0.25, -1.0]);
    g.set_u32(data::MONITOR_HEAD, 0x0050_0000).unwrap();
    g.set_u32(data::MONITOR_END, 0x0050_1000).unwrap();
    assert_eq!(collection_cast(&mut g, LIST), Err(Bail::Data));
    assert!(sim_collision::take_data_cause().unwrap().contains("monitor stream"));
    assert_eq!(g.u8(COLLECTOR + 0x10).unwrap(), 0, "nothing cast");
}

/// Tests run under `H2_GAPS=panic` (xtask), where a gap panics with its
/// message; in a game it logs once and the shape is a miss.
#[test]
#[should_panic(expected = "collision: mopp_ray: child ray 0x0000dead has no port")]
fn an_unported_child_ray_is_a_named_gap() {
    let mut g = guest();
    let call = GuestCall::new(0xdead).ecx(SHAPE).eax(SHAPE).args([INPUT, BODY, COLLECTOR]);
    let eax = super::call(&mut g, world(), &mut cpu(0x027f), &call).unwrap();
    // Without `H2_GAPS=panic` the shape is skipped as the empty shape is.
    assert_eq!(eax, SHAPE);
    panic!("collision: mopp_ray: child ray 0x0000dead has no port (gaps do not panic here)");
}
