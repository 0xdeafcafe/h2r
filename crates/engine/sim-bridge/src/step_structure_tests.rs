//! The structure view over a made-up guest: a structure tag with a BSP of
//! one plane, three leaves, two collision materials, the globals'
//! materials and a breakable table. Every value is invented.

use super::*;
use guest_layout::memory::FlatMemory;

const BASE: u32 = 0x0044_0000;
const STRUCTURE: u32 = 0x0050_0000;
const HEADER: u32 = 0x0050_1000;
const PLANES: u32 = 0x0050_1100;
const LEAVES: u32 = 0x0050_1200;
const MATERIALS: u32 = 0x0050_1300;
const MATG: u32 = 0x0050_2000;
const MATG_ROWS: u32 = 0x0050_2400;
const TABLE: u32 = 0x0050_3000;

fn put(m: &mut FlatMemory, at: u32, v: u32) {
    m.write(at, &v.to_le_bytes()).unwrap();
}

fn guest() -> FlatMemory {
    let mut m = FlatMemory::new(BASE, 0x0011_0000);
    put(&mut m, ACTIVE_STRUCTURE, STRUCTURE);
    // The BSP: every block empty at the header but the planes (block 1).
    put(&mut m, STRUCTURE + sbsp::COLLISION_BSP, HEADER);
    for block in 0..8 {
        put(&mut m, HEADER + 8 * block + 4, HEADER);
    }
    put(&mut m, HEADER + 8, 1);
    put(&mut m, HEADER + 12, PLANES);
    for (k, v) in [0.0f32, 0.0, 1.0, 2.0].into_iter().enumerate() {
        put(&mut m, PLANES + 4 * k as u32, v.to_bits());
    }
    // Three leaves in clusters 0, -1 and 4.
    put(&mut m, STRUCTURE + sbsp::LEAF_COUNT, 3);
    put(&mut m, STRUCTURE + sbsp::LEAVES, LEAVES);
    for (k, c) in [0i16, -1, 4].into_iter().enumerate() {
        m.write(LEAVES + 8 * k as u32, &c.to_le_bytes()).unwrap();
    }
    // Two collision materials: global material 1, and none.
    put(&mut m, STRUCTURE + sbsp::COLLISION_MATERIALS, 2);
    put(&mut m, STRUCTURE + sbsp::COLLISION_MATERIALS + 4, MATERIALS);
    m.write(MATERIALS + sbsp::GLOBAL_MATERIAL, &1i16.to_le_bytes())
        .unwrap();
    m.write(
        MATERIALS + sbsp::COLLISION_MATERIAL + sbsp::GLOBAL_MATERIAL,
        &(-1i16).to_le_bytes(),
    )
    .unwrap();
    // The globals' materials: string IDs 1 and 2 of the strings below.
    put(&mut m, GLOBALS, MATG);
    put(&mut m, MATG + GLOBAL_MATERIALS, 2);
    put(&mut m, MATG + GLOBAL_MATERIALS + 4, MATG_ROWS);
    put(&mut m, MATG_ROWS, 0x0500_0001);
    put(&mut m, MATG_ROWS + GLOBAL_MATERIAL, 0x1200_0002);
    // Bounds, floor and ceiling.
    for (k, v) in [-10.0f32, 10.0, -20.0, 20.0, -1.0, 30.0]
        .into_iter()
        .enumerate()
    {
        put(&mut m, STRUCTURE + sbsp::BOUNDS + 4 * k as u32, v.to_bits());
    }
    put(&mut m, STRUCTURE + sbsp::VEHICLE_FLOOR, (-0.5f32).to_bits());
    put(&mut m, STRUCTURE + sbsp::VEHICLE_CEILING, 25.0f32.to_bits());
    m
}

fn strings() -> Vec<Option<String>> {
    vec![
        None,
        Some("metal".to_owned()),
        Some("hard_terrain_stone".to_owned()),
    ]
}

#[test]
fn the_tables_are_read_from_the_active_structure() {
    let m = guest();
    let g = Memory(&m);
    let key = key(&g).expect("a structure with a BSP");
    assert_eq!((key.structure, key.bsp), (STRUCTURE, HEADER));
    let names = strings();
    let t = read(&g, &key, 7, Some(&names[..])).expect("the tables read");
    assert_eq!(t.generation, 7);
    assert_eq!(t.structure, STRUCTURE);
    assert_eq!(t.bsp.planes.len(), 1);
    assert_eq!(t.leaf_clusters, [0, -1, 4]);
    // Material 0 names global material 1; material 1 names none.
    assert_eq!(t.materials, [Some("hard_terrain_stone".to_owned()), None]);
    assert_eq!(t.world_bounds, ([-10.0, -20.0, -1.0], [10.0, 20.0, 30.0]));
    assert_eq!(t.vehicle_limits, (-0.5, 25.0));
}

#[test]
fn a_material_names_its_global_materials_string() {
    let mut m = guest();
    // Material 0 names global material 0, "metal".
    m.write(MATERIALS + sbsp::GLOBAL_MATERIAL, &0i16.to_le_bytes())
        .unwrap();
    let g = Memory(&m);
    let key = key(&g).unwrap();
    let names = strings();
    let t = read(&g, &key, 1, Some(&names[..])).unwrap();
    assert_eq!(t.materials, [Some("metal".to_owned()), None]);
    // Without strings no material is named; the rest still reads.
    let t = read(&g, &key, 1, None).unwrap();
    assert_eq!(t.materials, [None, None::<String>]);
    assert_eq!(t.leaf_clusters.len(), 3);
}

#[test]
fn no_structure_or_no_bsp_lends_nothing() {
    let mut m = guest();
    put(&mut m, STRUCTURE + sbsp::COLLISION_BSP, 0);
    assert!(key(&Memory(&m)).is_none());
    put(&mut m, ACTIVE_STRUCTURE, 0);
    assert!(key(&Memory(&m)).is_none());
    let mut called = false;
    assert!(!lend(&m, &mut |_: &StructureView<'_>| called = true));
    assert!(!called);
}

#[test]
fn a_leaf_count_past_the_bound_refuses_the_tables() {
    let mut m = guest();
    put(&mut m, STRUCTURE + sbsp::LEAF_COUNT, MAX_LEAVES + 1);
    let g = Memory(&m);
    assert!(read(&g, &key(&g).unwrap(), 1, None).is_none());
}

#[test]
fn the_breakable_mask_is_the_active_structures_32_bytes_from_plus_1() {
    let mut m = guest();
    let g = Memory(&m);
    assert_eq!(breakable_mask(&g), None, "no table");
    put(&mut m, BREAKABLES, TABLE);
    m.write(BSP_INDEX, &1u16.to_le_bytes()).unwrap();
    // Structure 1's mask starts at TABLE + 32 + 1.
    for k in 0..8u32 {
        put(&mut m, TABLE + 33 + 4 * k, 0x100 + k);
    }
    let mask = breakable_mask(&Memory(&m)).expect("a mask");
    assert_eq!(mask, std::array::from_fn(|k| 0x100 + k as u32));
    m.write(BSP_INDEX, &u16::MAX.to_le_bytes()).unwrap();
    assert_eq!(breakable_mask(&Memory(&m)), None, "no active structure");
}

#[test]
fn a_lent_view_borrows_the_kept_tables_until_the_key_moves() {
    let mut m = guest();
    put(&mut m, BREAKABLES, TABLE);
    let mut seen = Vec::new();
    for _ in 0..2 {
        assert!(lend(&m, &mut |v: &StructureView<'_>| {
            seen.push((
                v.generation,
                v.structure,
                v.leaf_clusters.as_ptr() as usize,
                v.intact.map(<[u32]>::len),
            ));
            assert_eq!(v.world_bounds.1, [10.0, 20.0, 30.0]);
            assert_eq!(v.vehicle_limits, (-0.5, 25.0));
            // No map strings registered in this test: no names.
            assert!(v.materials.iter().all(Option::is_none));
        }));
    }
    assert_eq!(seen.len(), 2);
    assert_ne!(seen[0].0, 0, "a kept table promises its generation");
    assert_eq!(seen[0], seen[1], "the same key lends the same tables");
    assert_eq!(seen[0].3, Some(MASK_WORDS));

    // A new header word is a new key: the tables are read again.
    put(&mut m, HEADER + 8, 0);
    assert!(lend(&m, &mut |v: &StructureView<'_>| seen.push((
        v.generation,
        v.structure,
        0,
        None
    ))));
    assert!(seen[2].0 > seen[0].0);
}
