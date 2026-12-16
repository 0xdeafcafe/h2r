//! The placed-object mask's layout at and past each retail limit, and the
//! pass over a scripted guest past them. The pass against the lifted body
//! for a retail-sized scenario is `sim_bridge::sim_placement_respawn`'s.

use map::limits::{PLACEMENT_BLOCKS, OBJECT_TYPE_NAMES};

use super::*;
use crate::damage::guest::fake::{Mem, delegate_guest_mem};

/// Retail's first bits: the running sum of `0x44074c` over the types with
/// a block, -1 for garbage and projectiles.
const RETAIL_BASES: [i32; OBJECT_TYPES] = [0, 128, 384, 512, -1, -1, 768, 2768, 3168, 3268, 3768, 4024, 5048];

/// Every type with a block holding `count(t)` placements.
fn counts(count: impl Fn(usize) -> i32) -> [Option<i32>; OBJECT_TYPES] {
    std::array::from_fn(|t| PLACEMENT_BLOCKS[t].map(|_| count(t)))
}

fn retail_counts() -> [Option<i32>; OBJECT_TYPES] {
    counts(|t| Limits::RETAIL.placements[t] as i32)
}

/// The next type after `t` with a block.
fn next_type(t: usize) -> Option<usize> {
    (t + 1..OBJECT_TYPES).find(|&n| PLACEMENT_BLOCKS[n].is_some())
}

#[test]
fn a_retail_sized_scenario_gets_the_table_at_44074c() {
    for c in [counts(|_| 0), retail_counts()] {
        let l = Layout::new(&Limits::RETAIL, &c);
        assert_eq!(l.bases, RETAIL_BASES);
        // `mov ecx, 0A2h; rep stosd` at `0xd5655`.
        assert_eq!(l.words, 0xa2);
    }
}

#[test]
fn at_each_retail_limit_the_last_slot_is_the_types_own() {
    let l = Layout::new(&Limits::RETAIL, &retail_counts());
    for t in (0..OBJECT_TYPES).filter(|&t| PLACEMENT_BLOCKS[t].is_some()) {
        let last = Limits::RETAIL.placements[t] as u32 - 1;
        let mut mask = Mask::new(l.clone());
        assert!(mask.mark(t as i8, last as i16), "{}", OBJECT_TYPE_NAMES[t]);
        assert!(mask.is_set(t, last), "{}", OBJECT_TYPE_NAMES[t]);
        if let Some(n) = next_type(t) {
            assert!(!mask.is_set(n, 0), "{}", OBJECT_TYPE_NAMES[t]);
        }
    }
}

#[test]
fn past_each_retail_limit_a_type_keeps_its_own_bits() {
    for t in (0..OBJECT_TYPES).filter(|&t| PLACEMENT_BLOCKS[t].is_some()) {
        let name = OBJECT_TYPE_NAMES[t];
        let limit = Limits::RETAIL.placements[t];
        // On retail's layout the first index past the limit is the next
        // type's first bit (the creatures' runs into the mask's padding).
        let mut retail = Mask::new(Layout::new(&Limits::RETAIL, &retail_counts()));
        assert!(retail.mark(t as i8, limit as i16), "{name}");
        match next_type(t) {
            Some(n) => assert!(retail.is_set(n, 0), "{name}: retail spills into the next type"),
            None => assert_eq!(retail.layout.bit(t as i8, limit as i16), Some(5176), "{name}"),
        }
        // With the block one past its limit, the layout gives it the slot.
        let grown = counts(|u| Limits::RETAIL.placements[u] as i32 + i32::from(u == t));
        let l = Layout::new(&Limits::RETAIL, &grown);
        for u in 0..OBJECT_TYPES {
            let shift = i32::from(u > t && PLACEMENT_BLOCKS[u].is_some());
            assert_eq!(l.bases[u], RETAIL_BASES[u] + shift, "{name}: the first bit of {}", OBJECT_TYPE_NAMES[u]);
        }
        let mut mask = Mask::new(l);
        assert!(mask.mark(t as i8, limit as i16), "{name}");
        assert!(mask.is_set(t, limit as u32), "{name}");
        if let Some(n) = next_type(t) {
            assert!(!mask.is_set(n, 0), "{name}: the next type is untouched");
        }
        assert_eq!(mask.words.iter().map(|w| w.count_ones()).sum::<u32>(), 1, "{name}");
    }
}

#[test]
fn a_mask_holds_a_block_at_the_engine_limit() {
    let engine = counts(|t| Limits::ENGINE.placements[t] as i32);
    let l = Layout::new(&Limits::RETAIL, &engine);
    let total: usize = Limits::ENGINE.placements.iter().sum();
    assert_eq!(l.words, total.div_ceil(32));
    let mut mask = Mask::new(l);
    for t in (0..OBJECT_TYPES).filter(|&t| PLACEMENT_BLOCKS[t].is_some()) {
        let last = Limits::ENGINE.placements[t] - 1;
        assert!(mask.mark(t as i8, last as i16));
        assert!(mask.is_set(t, last as u32));
        assert!(!mask.is_set(t, last as u32 + 1), "past the slots reads clear");
    }
}

#[test]
fn a_placed_object_without_an_index_marks_the_last_slot_of_the_type_before() {
    // Scenery's index is not kept: -1 lands on equipment's last slot, as
    // retail's `base + index` does.
    let mut mask = Mask::new(Layout::new(&Limits::RETAIL, &retail_counts()));
    assert!(mask.mark(6, -1));
    assert!(mask.is_set(3, 255));
    // With more equipment the last slot is the block's own last.
    let mut grown = Mask::new(Layout::new(&Limits::RETAIL, &counts(|t| if t == 3 { 300 } else { 0 })));
    assert!(grown.mark(6, -1));
    assert!(grown.is_set(3, 299));
}

#[test]
fn a_bit_outside_the_mask_is_dropped() {
    let mut mask = Mask::new(Layout::new(&Limits::RETAIL, &retail_counts()));
    // Bipeds start at 0: retail writes the creature's first bit's top bit.
    assert!(!mask.mark(0, -1));
    assert!(!mask.mark(13, 0));
    assert!(!mask.mark(-1, 5));
    assert!(mask.words.iter().all(|&w| w == 0));
    // A type with no block keeps retail's -1 first bit.
    assert!(mask.mark(4, 3));
    assert!(mask.is_set(0, 2));
}

// The pass over a scripted guest.

const SCNR: u32 = 0x0020_0000;
const DESCS: u32 = 0x0030_0000;
const ARRAY: u32 = 0x0040_0000;
const SLOTS: u32 = 0x0041_0000;
const BODY: u32 = 0x0042_0000;
const POOL_AT: u32 = 0x0043_0000;
/// Each type's records, 0x10000 apart.
const RECORDS: u32 = 0x0100_0000;
const STRIDES: [u16; OBJECT_TYPES] = [0x54, 0x54, 0x54, 0x38, 0, 0, 0x5c, 0x48, 0x44, 0x54, 0x50, 0x4c, 0x34];

#[derive(Debug, PartialEq, Eq)]
enum Call {
    Collect,
    Compact(u32),
    Create { record: u32, object_type: u32, index: u32, palette: u32 },
}

struct Scripted {
    m: Mem,
    calls: Vec<Call>,
}

delegate_guest_mem!(Scripted, m);

impl RespawnHost for Scripted {
    async fn collect(&mut self) {
        self.calls.push(Call::Collect);
    }
    async fn compact(&mut self, pool: u32) {
        self.calls.push(Call::Compact(pool));
    }
    async fn create(&mut self, record: u32, object_type: u32, index: u32, palette: u32) {
        self.calls.push(Call::Create { record, object_type, index, palette });
    }
    fn palette_entry(&mut self, _: u32, _: u32) -> u32 {
        0
    }
    fn kind_live(&mut self, _: u8, _: u32) -> bool {
        false
    }
    fn ready(&mut self, _: u32) -> bool {
        false
    }
}

fn record(t: usize, i: u32) -> u32 {
    RECORDS + t as u32 * 0x10_0000 + i * u32::from(STRIDES[t])
}

impl Scripted {
    /// A scenario with `counts` unnamed placements, each made whenever its
    /// bit is clear (word `+2c` none); no live object.
    fn new(counts: &[u32; OBJECT_TYPES]) -> Self {
        let mut s = Scripted { m: Mem::new(), calls: Vec::new() };
        s.write_u32(SCENARIO, SCNR);
        s.write_u32(POOL, POOL_AT);
        for t in 0..OBJECT_TYPES {
            let d = DESCS + 0x10 * t as u32;
            s.write_u32(DESCRIPTORS + 4 * t as u32, d);
            let (block, palette) = PLACEMENT_BLOCKS[t].map_or((0xffff, 0xffff), |b| (b as u16, b as u16 + 8));
            s.write_u16(d + 0xa, block);
            s.write_u16(d + 0xc, palette);
            s.write_u16(d + 0xe, STRIDES[t]);
            if let Some(b) = PLACEMENT_BLOCKS[t] {
                s.write_u32(SCNR + b, counts[t]);
                s.write_u32(SCNR + b + 4, record(t, 0));
                for i in 0..counts[t] {
                    s.write_u16(record(t, i) + 2, 0xffff);
                    s.write_u16(record(t, i) + 0x2c, 0xffff);
                }
            }
        }
        s.write_u32(OBJECTS, ARRAY);
        s.write_u32(ARRAY + 0x44, SLOTS);
        s
    }

    /// A live object at `slot` from placement `index` of `object_type`.
    fn placed(&mut self, slot: u32, object_type: u8, index: i16) {
        let body = BODY + slot * 0x100;
        let count = self.read_u32(ARRAY + 0x38).max(slot + 1);
        self.write_u32(ARRAY + 0x38, count);
        self.write_u16(SLOTS + slot * 12, 0xe000 + slot as u16);
        self.write_u32(SLOTS + slot * 12 + 8, body);
        self.write_u8(body + 0xab, 1);
        self.write_u8(body + 0xaa, object_type);
        self.write_u16(body + 0x1a, index as u16);
    }

    fn run(&mut self) {
        let mut f = std::pin::pin!(respawn(self, &Limits::RETAIL));
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(f.as_mut().poll(&mut cx).is_ready(), "a scripted host answers at once");
    }

    fn made(&self, t: usize) -> Vec<u32> {
        self.calls
            .iter()
            .filter_map(|c| match *c {
                Call::Create { object_type, index, .. } if object_type == t as u32 => Some(index),
                _ => None,
            })
            .collect()
    }
}

#[test]
fn past_the_vehicle_limit_a_live_vehicle_hides_only_its_own_placement() {
    let mut c = [0; OBJECT_TYPES];
    c[1] = 300;
    c[2] = 30;
    let mut s = Scripted::new(&c);
    // Vehicle 280: on retail its bit is 128 + 280 = 408, weapon 24's.
    s.placed(0, 1, 280);
    s.run();
    let vehicles = s.made(1);
    assert_eq!(vehicles.len(), 299);
    assert!(!vehicles.contains(&280));
    assert_eq!(s.made(2), (0..30).collect::<Vec<_>>(), "weapon 24 is made");
}

#[test]
fn the_pass_calls_in_retails_order() {
    let mut c = [0; OBJECT_TYPES];
    c[6] = 2;
    let mut s = Scripted::new(&c);
    s.placed(0, 6, 1);
    s.run();
    let mut want = Vec::new();
    for t in (0..OBJECT_TYPES).filter(|&t| PLACEMENT_BLOCKS[t].is_some()) {
        want.push(Call::Collect);
        want.push(Call::Compact(POOL_AT));
        if t == 6 {
            let palette = SCNR + PLACEMENT_BLOCKS[6].unwrap() + 8;
            want.push(Call::Create { record: record(6, 0), object_type: 6, index: 0, palette });
            want.push(Call::Collect);
        }
    }
    assert_eq!(s.calls, want);
}
