use frame_scene::decorator::DecalTopology;

use guest_layout::memory::FlatMemory;
use scene_extract::layout::decorators::{
    CACHE_DATA, CACHE_ENTRIES, CACHE_ENTRY_SIZE, CACHE_ENTRY_STAMP, CACHE_STAMP, GEOMETRY_CACHE,
    ACTIVE_BSP, BLOCK_GEOMETRY, BLOCK_PLACEMENTS, BSP_DECORATORS, CLASS_SIZE, GEOMETRY_SIZE,
    LOD_FACTORS, PLACEMENT_SIZE, SCENARIO, SCENARIO_PALETTE, SET_CLASSES, TAG_TABLE, constant,
};

use super::*;

const ESP: u32 = 0x0058_0000;
const ENTRY: u32 = 0x0058_0100;
const BSP: u32 = 0x0057_0000;
const BLOCK: u32 = 0x0057_0100;
const PLACEMENTS: u32 = 0x0057_0200;
const RECORDS: u32 = 0x0057_0400;
const SCEN: u32 = 0x0057_0800;
const PALETTE: u32 = 0x0057_0900;
const TAGS: u32 = 0x0057_0a00;
const SET: u32 = 0x0057_0c00;
const CLASSES: u32 = 0x0057_0d00;
const CACHE: u32 = 0x0057_1000;
const CACHE_DATA_AT: u32 = 0x0057_1100;
const CACHE_ENTRIES_AT: u32 = 0x0057_1200;
const SHADER: u32 = 0xe3c0_0011;
/// Placement 2 at detail level 1.
const ARGUMENT: u32 = 1 << 30 | 2 << 8 | 7;
const STAMP_AT: u32 = CACHE_ENTRIES_AT + 5 * CACHE_ENTRY_SIZE + CACHE_ENTRY_STAMP;

/// Placement 2, with vertices 40 to 47 in BSP cache block 3.
fn mem() -> FlatMemory {
    let mut m = FlatMemory::new(0x0040_0000, 0x0020_0000);
    m.set_u32(ACTIVE_BSP, BSP).unwrap();
    m.set_u32(BSP + BSP_DECORATORS, BLOCK).unwrap();
    m.set_u32(BLOCK + BLOCK_PLACEMENTS, PLACEMENTS).unwrap();
    m.set_u32(BLOCK + BLOCK_GEOMETRY, RECORDS).unwrap();
    let placement = PLACEMENTS + 2 * PLACEMENT_SIZE;
    m.set_u8(placement, 1).unwrap();
    m.set_u8(placement + 1, 1).unwrap();
    m.set_u16(placement + 6, 3).unwrap();
    m.set_u16(placement + 0xc, 40).unwrap();
    m.set_u16(placement + 0xe, 8).unwrap();
    let record = RECORDS + 3 * GEOMETRY_SIZE;
    m.set_u8(record + 0x1e, 1).unwrap();
    m.set_u16(record + 0x20, 5).unwrap();
    m.set_u32(SCENARIO, SCEN).unwrap();
    m.set_u32(SCEN + SCENARIO_PALETTE, PALETTE).unwrap();
    m.set_u32(PALETTE + 8 + 4, 0xe1f0_0004).unwrap();
    m.set_u32(TAG_TABLE, TAGS).unwrap();
    m.set_u32(TAGS + 4 * 0x10 + 8, SET).unwrap();
    m.set_u32(SET + SET_CLASSES, CLASSES).unwrap();
    m.set_u8(CLASSES + CLASS_SIZE + 4, 1).unwrap();
    m.set_u32(GEOMETRY_CACHE, CACHE).unwrap();
    m.set_u32(CACHE + CACHE_STAMP, 0x77).unwrap();
    m.set_u32(CACHE + CACHE_DATA, CACHE_DATA_AT).unwrap();
    m.set_u32(CACHE_DATA_AT + CACHE_ENTRIES, CACHE_ENTRIES_AT)
        .unwrap();
    m.set_f32(LOD_FACTORS[0] + 4, 1.5).unwrap();
    m.set_f32(LOD_FACTORS[1] + 4, 2.5).unwrap();
    m.set_f32(constant::ONE, 1.0).unwrap();
    for (n, w) in [SHADER, 0, 0, 15, 1, ARGUMENT, ENTRY]
        .into_iter()
        .enumerate()
    {
        m.set_u32(ESP + 4 + 4 * n as u32, w).unwrap();
    }
    m
}

#[test]
fn the_call_names_the_bsp_resource_range_and_shader_pass() {
    let (item, stamp) = read_call(&mem(), ESP).unwrap();
    assert_eq!(item, DecalDecorator {
        placement: 2,
        geometry: 3,
        vertices: 40..48,
        topology: DecalTopology::Quads,
        shader: SHADER,
        variant: 0,
        layer: 15,
        pass: 1,
        lod_constant: [1.5, 2.5, 0.0, 1.0],
    });
    assert_eq!(stamp, Some((STAMP_AT, 0x77)));
}

#[test]
fn a_triangle_placement_can_draw_from_the_map_while_the_guest_cache_is_cold() {
    let mut m = mem();
    m.set_u8(CLASSES + CLASS_SIZE + 4, 2).unwrap();
    m.set_u8(RECORDS + 3 * GEOMETRY_SIZE + 0x1e, 0).unwrap();
    let (item, stamp) = read_call(&m, ESP).unwrap();
    assert_eq!(item.topology, DecalTopology::Triangles);
    assert_eq!(stamp, None);
}
