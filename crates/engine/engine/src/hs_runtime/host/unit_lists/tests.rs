//! Expected values come from the disassembly (`h2 disasm`) of each
//! function, cited per test; no lifted differential exists for these host
//! paths (they run on `GuestMemory`, not the lifted image).

use super::*;
use guest_layout::testing::FakeGuest;

const OBJ_HEADER: u32 = 0x0062_0000;
const OBJ_SLOTS: u32 = 0x0062_1000;
const BODY: u32 = 0x0063_0000;
const LIGHT_HEADER: u32 = 0x0064_0000;
const LIGHT_DATA: u32 = 0x0064_1000;

/// One datum array header: element size, data, bitmap, high-water mark.
fn array(g: &mut FakeGuest, header: u32, size: u32, data: u32, high: u32) {
    g.map(header, 0x1000).map(data, 0x2000);
    g.put_u32(header + 0x24, size).put_u32(header + 0x44, data).put_u32(header + 0x48, header + 0x100);
    g.put_u32(header + 0x34, high).put_u32(header + 0x38, high).put_u32(header + 0x3c, high);
    for i in 0..high {
        let word = header + 0x100 + i / 32 * 4;
        let bits = g.u32(word).unwrap() | 1 << (i % 32);
        g.put_u32(word, bits);
        g.put_u16(data + i * size, 1);
    }
}

fn world() -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(0x004d_e000, 0x3000);
    g.put_u32(0x004e_0300, OBJ_HEADER).put_u32(0x004e_030c, LIGHT_HEADER);
    array(&mut g, OBJ_HEADER, 12, OBJ_SLOTS, 4);
    g.map(BODY, 0x1000);
    g
}

/// A cluster-list record at `at`: four cluster heads, an element array
/// (`0x20` bytes), a cell array (`0x10` bytes); returns the three.
fn lists(g: &mut FakeGuest, at: u32, base: u32, elements: u32, cells: u32) -> (u32, u32, u32) {
    let (heads, e, c) = (base, base + 0x1000, base + 0x4000);
    g.map(heads, 0x100);
    for cluster in 0..4 {
        g.put_u32(heads + cluster * 4, u32::MAX);
    }
    array(g, e, 0x20, e + 0x1000, elements);
    array(g, c, 0x10, c + 0x1000, cells);
    g.put_u32(at, heads).put_u32(at + 4, e).put_u32(at + 8, c);
    (heads, e, c)
}

/// `0x16b430` (disassembly `0x16b430..0x16b4f6`): bit 0 deleted slot or
/// hidden, bit 1 body `+4` bit 20, bit 2 bit 22 clear, bit 3 bit 31 clear,
/// then type byte `+0xaa`: 0 reads `+0x10a >> 2` (bit 4) and `+0x348 >> 3`
/// (bit 5), `0xb` reads `+0x12c >> 1` (bit 6), others stop.
#[test]
fn the_collision_flags_follow_the_disassembly() {
    let mut g = world();
    g.put_u32(OBJ_SLOTS + 8, BODY);
    let flags = |g: &FakeGuest| collision_flags(g, 0).unwrap();
    // type 0, nothing set: bit 22 and bit 31 clear give bits 2 and 3.
    assert_eq!(flags(&g), 0xc);
    g.put_u8(BODY + 0x10a, 4).put_u8(BODY + 0x348, 8);
    assert_eq!(flags(&g), 0x3c);
    g.put_u32(BODY + 4, 1 << 20 | 1 << 22 | 1 << 31 | 1);
    assert_eq!(flags(&g), 0x33);
    g.put_u32(BODY + 4, 0).put_u8(OBJ_SLOTS + 2, 0x10);
    assert_eq!(flags(&g), 0x3d);
    g.put_u8(OBJ_SLOTS + 2, 0).put_u8(BODY + 0xaa, 0xb).put_u32(BODY + 0x12c, 2);
    assert_eq!(flags(&g), 0x4c, "type 0xb reads +0x12c");
    g.put_u32(BODY + 0x12c, 0);
    assert_eq!(flags(&g), 0xc);
    g.put_u8(BODY + 0xaa, 5).put_u8(BODY + 0x10a, 4);
    assert_eq!(flags(&g), 0xc, "other types read nothing further");
}

/// `0xb8b70`, `0xb88e0`, `0x1cadf0`, `0x2962e0`: the record is written to
/// `+0xc` of the unit's entry in each list of the cells at body `+0x60`,
/// and only to that unit's entry.
#[test]
fn the_prediction_record_updates_only_the_units_entries() {
    let mut g = world();
    let (heads, elements, cells) = lists(&mut g, 0x004d_e2e0, 0x0070_0000, 3, 2);
    let unit = 0x1234_0002;
    let other = 0x1234_0003;
    let slot = OBJ_SLOTS + 2 * 12;
    g.put_u32(slot + 8, BODY).put_u8(slot + 2, 0x40);
    g.put_u32(BODY + 4, 1 << 9).put_u8(BODY + 0xaa, 0xff).put_u32(BODY + 0x60, 0);
    for (i, w) in [0x1111_1111u32, 0x2222_2222, 0x3333_3333].into_iter().enumerate() {
        g.put_u32(BODY + 0x40 + i as u32 * 4, w);
    }
    g.put_u32(BODY + 0x4c, 0x4444_4444);
    // Cell 0: cluster 1, next cell 1; cell 1: cluster 2, last.
    g.put_u16(cells + 0x1000 + 4, 1).put_u32(cells + 0x1000 + 8, 1);
    g.put_u16(cells + 0x1010 + 4, 2).put_u32(cells + 0x1010 + 8, u32::MAX);
    // Cluster 1: entry 0 (the other) then entry 1 (the unit); cluster 2: entry 2.
    let entry = |i: u32| elements + 0x1000 + i * 0x20;
    g.put_u32(heads + 4, 0).put_u32(heads + 8, 2);
    g.put_u32(entry(0) + 4, other).put_u32(entry(0) + 8, 1);
    g.put_u32(entry(1) + 4, unit).put_u32(entry(1) + 8, u32::MAX);
    g.put_u32(entry(2) + 4, unit).put_u32(entry(2) + 8, u32::MAX);
    let mark = [0xeeu8; RECORD_BYTES];
    for i in 0..3 {
        g.put(entry(i) + 0xc, &mark);
    }
    record_prediction(&mut g, unit).unwrap();
    // Word 0 the type byte (-1), word 1 the flags (0xc: bits 22 and 31
    // clear), then body +0x40 (12 bytes) and +0x4c.
    let mut expect = vec![0xff, 0xff, 0x0c, 0x00];
    for w in [0x1111_1111u32, 0x2222_2222, 0x3333_3333, 0x4444_4444] {
        expect.extend(w.to_le_bytes());
    }
    assert_eq!(g.bytes(entry(1) + 0xc, RECORD_BYTES).unwrap(), expect);
    assert_eq!(g.bytes(entry(2) + 0xc, RECORD_BYTES).unwrap(), expect);
    assert_eq!(g.bytes(entry(0) + 0xc, RECORD_BYTES).unwrap(), mark, "another unit's entry is left");
    // No root bit, no record.
    g.put(entry(1) + 0xc, &mark).put_u8(slot + 2, 0);
    record_prediction(&mut g, unit).unwrap();
    assert_eq!(g.bytes(entry(1) + 0xc, RECORD_BYTES).unwrap(), mark);
}

/// `0xc3220` and `0x1cae40`: every cell of the light's chain is freed, the
/// light's element comes out of each cluster's list, the cell goes `-1` and
/// bit 3 clears; a light without bit 1 is left alone.
#[test]
fn unlinking_a_light_frees_its_cells_and_list_entries() {
    let mut g = world();
    array(&mut g, LIGHT_HEADER, 0x110, LIGHT_DATA, 3);
    let (heads, elements, cells) = lists(&mut g, 0x004e_0310, 0x0071_0000, 3, 2);
    let light = 0x0001_0001;
    let at = LIGHT_DATA + 0x110;
    g.put_u8(at + 2, 0x0a).put_u32(at + 0x10, 0);
    let cell = |i: u32| cells + 0x1000 + i * 0x10;
    let entry = |i: u32| elements + 0x1000 + i * 0x20;
    g.put_u16(cell(0) + 4, 2).put_u32(cell(0) + 8, 1);
    g.put_u16(cell(1) + 4, 3).put_u32(cell(1) + 8, u32::MAX);
    g.put_u32(heads + 8, 0).put_u32(heads + 12, 2);
    g.put_u32(entry(0) + 4, 0x0001_0000).put_u32(entry(0) + 8, 1);
    g.put_u32(entry(1) + 4, light).put_u32(entry(1) + 8, u32::MAX);
    g.put_u32(entry(2) + 4, light).put_u32(entry(2) + 8, u32::MAX);
    // A light without bit 1 is not touched.
    g.put_u8(LIGHT_DATA + 2, 0x08);
    unlink_light(&mut g, 0x0001_0000).unwrap();
    assert_eq!(g.u8(LIGHT_DATA + 2).unwrap(), 0x08);
    unlink_light(&mut g, light).unwrap();
    assert_eq!(g.u8(at + 2).unwrap(), 0x02, "bit 3 cleared");
    assert_eq!(g.u32(at + 0x10).unwrap(), u32::MAX);
    assert_eq!(g.u16(cell(0)).unwrap() | g.u16(cell(1)).unwrap(), 0, "both cells freed");
    assert_eq!(g.u16(entry(1)).unwrap() | g.u16(entry(2)).unwrap(), 0, "both of the light's entries freed");
    assert_eq!(g.u16(entry(0)).unwrap(), 1, "the other light's entry stays");
    assert_eq!(g.u32(heads + 8).unwrap(), 0);
    assert_eq!(g.u32(entry(0) + 8).unwrap(), u32::MAX, "the freed entry is unlinked");
    assert_eq!(g.u32(heads + 12).unwrap(), u32::MAX);
    assert_eq!(g.u32(cells + 0x3c).unwrap(), 0, "the cell array's live count is 0");
}

/// `0xc1720`: only the lights whose parent (`+0x58`) is the object are
/// unlinked, and counted.
#[test]
fn the_object_lights_unlink_only_the_objects_own() {
    let mut g = world();
    array(&mut g, LIGHT_HEADER, 0x110, LIGHT_DATA, 3);
    lists(&mut g, 0x004e_0310, 0x0071_0000, 1, 3);
    let object = 0x0007_0002;
    for i in 0..3u32 {
        let at = LIGHT_DATA + i * 0x110;
        g.put_u8(at + 2, 0x02).put_u32(at + 0x10, u32::MAX).put_u32(at + 0x58, if i == 1 { 0x0007_0009 } else { object });
    }
    assert_eq!(object_lights(&mut g, object, true, None).unwrap(), 2);
    assert_eq!(g.u8(LIGHT_DATA + 2).unwrap(), 0x02, "bit 1 still set: the list holds no cell, nothing to clear");
    // Without `unlink` or `link` it only walks.
    assert_eq!(object_lights(&mut g, 0x0009_0009, true, None).unwrap(), 0);
    assert_eq!(object_lights(&mut g, object, false, None).unwrap(), 2);
    // With `link` it answers the handles to link, in index order.
    let mut links = Vec::new();
    assert_eq!(object_lights(&mut g, object, false, Some(&mut links)).unwrap(), 2);
    assert_eq!(links, [0x0001_0000, 0x0001_0002]);
}
