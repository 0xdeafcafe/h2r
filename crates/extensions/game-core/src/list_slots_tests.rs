use super::*;
use content::map_list::SLOT_LEN;

const ARRAY: u32 = 0x5000_0000;
const NAME: u32 = 0x5008_0000;

/// A slot with map id `id` (`u32::MAX` for a free one), sort order `sort`
/// and flags byte `flags`.
fn slot(id: u32, sort: i32, flags: u8) -> Slot {
    let mut bytes = vec![0u8; SLOT_LEN];
    bytes[..4].copy_from_slice(&id.to_le_bytes());
    bytes[0xc4c..0xc50].copy_from_slice(&sort.to_le_bytes());
    bytes[0xc50] = flags;
    Slot { at: 0, bytes }
}

fn guest() -> guest_layout::testing::FakeGuest {
    let mut g = guest_layout::testing::FakeGuest::new();
    g.map(ARRAY, 0x2000);
    g.map(NAME, 0x1000);
    g
}

/// The ids and lock bytes the array holds, in slot order.
fn held(g: &guest_layout::testing::FakeGuest) -> Vec<(u32, u8)> {
    let a = DatumArray::at(ARRAY);
    let hw = a.header(g).unwrap().high_water;
    (0..hw)
        .filter_map(|i| a.get_absolute(g, i).unwrap())
        .map(|e| (g.u32(e + 4).unwrap(), g.u8(e + 2).unwrap()))
        .collect()
}

#[test]
fn the_plan_is_the_used_slots_by_sort_order_with_the_locked_ones_marked() {
    let slots = [
        slot(30, 5, 0),
        slot(u32::MAX, 0, 0),
        slot(10, -3, 0x3),
        slot(20, 5, 0x2),
        slot(40, 1, 0x1),
    ];
    // Bit 0 locks; equal orders keep the slots' order; a free slot is out.
    assert_eq!(
        build_plan(&slots),
        [(10, true), (40, true), (30, false), (20, false)]
    );
    let free: Vec<Slot> = (0..3).map(|_| slot(u32::MAX, 0, 0)).collect();
    assert!(build_plan(&free).is_empty());
}

#[test]
fn the_multiplayer_array_is_built_as_retail_s_and_holds_the_ceiling() {
    let mut g = guest();
    init_array(&mut g, ARRAY, NAME, MP_CAPACITY).unwrap();
    let a = DatumArray::at(ARRAY);
    let h = a.header(&g).unwrap();
    assert_eq!(
        (h.maximum_count, h.element_size, h.alignment_bits, h.allocator),
        (content::map_list::MAX_SLOTS as i32, 8, 0, 0)
    );
    assert_eq!(h.flags & datum::flags::CONTIGUOUS, datum::flags::CONTIGUOUS);
    assert!(!h.valid, "the refresh makes it valid");
    assert_eq!(h.signature, datum::SIGNATURE);
    assert_eq!(g.u32(ARRAY + layout::DATA).unwrap(), ARRAY + 0x4c);
    assert_eq!(
        g.u32(ARRAY + layout::BITMAP).unwrap(),
        ARRAY + 0x4c + MP_CAPACITY as u32 * 8,
        "the bitmap follows the elements"
    );
    // The memory asked for is what retail's own sizes give, for 50 and 20.
    assert_eq!(datum::allocation_size(0x32, ELEMENT, 0), 0x1e4);
    assert_eq!(datum::allocation_size(CAMPAIGN_CAPACITY, ELEMENT, 0), 0xf0);
}

#[test]
fn more_slots_than_retail_has_all_reach_the_array_in_order() {
    let mut g = guest();
    init_array(&mut g, ARRAY, NAME, MP_CAPACITY).unwrap();
    let a = DatumArray::at(ARRAY);
    a.make_valid(&mut g).unwrap();
    // 200 used slots (past retail's 50 and its stack buffers' 46), every
    // seventh locked, sorted in reverse of their order, 30 free between.
    let mut slots: Vec<Slot> = (0..200u32)
        .map(|i| slot(0x1000 + i, 1000 - i as i32, u8::from(i % 7 == 0)))
        .collect();
    slots.extend((0..30).map(|_| slot(u32::MAX, 0, 0)));
    fill(&mut g, ARRAY, &slots).unwrap();
    let got = held(&g);
    assert_eq!(got.len(), 200);
    let want: Vec<(u32, u8)> = (0..200u32)
        .rev()
        .map(|i| (0x1000 + i, u8::from(i % 7 == 0)))
        .collect();
    assert_eq!(got, want);
    // Built again with fewer: only those, the old ones gone.
    fill(&mut g, ARRAY, &slots[..3]).unwrap();
    assert_eq!(
        held(&g),
        [(0x1002, 0), (0x1001, 0), (0x1000, 1)]
    );
}

#[test]
fn a_list_past_the_ceiling_fills_the_array_and_stops() {
    let mut g = guest();
    init_array(&mut g, ARRAY, NAME, MP_CAPACITY).unwrap();
    DatumArray::at(ARRAY).make_valid(&mut g).unwrap();
    let slots: Vec<Slot> = (0..MP_CAPACITY as u32 + 40).map(|i| slot(i, i as i32, 0)).collect();
    fill(&mut g, ARRAY, &slots).unwrap();
    assert_eq!(held(&g).len(), MP_CAPACITY as usize);
}
