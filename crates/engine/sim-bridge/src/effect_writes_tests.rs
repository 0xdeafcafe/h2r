use super::*;
use runtime::guest::Permissions;
use sim_effects::table::{ARRAY, EffectLimits, STRIDE};

const BASE: u32 = 0x0040_0000;
const LEN: u32 = 0x0020_0000;
const HEADER: u32 = 0x0050_0000;
const BITMAP: u32 = 0x0050_0100;
const DATA: u32 = 0x0050_1000;
/// The bytes a save keeps: the header, the bitmap and every element.
const SAVED: std::ops::Range<u32> = HEADER..DATA + EffectLimits::RETAIL.effects * STRIDE;

fn put(g: &mut Guest, at: u32, v: &[u8]) {
    GuestMemory::write(g, at, v).unwrap();
}

fn word(g: &Guest, at: u32) -> u32 {
    let mut b = [0u8; 4];
    GuestMemory::read(g, at, &mut b).unwrap();
    u32::from_le_bytes(b)
}

/// An effects array of 256 slots in a runtime guest, whose stores the write
/// watch sees: slots 0 and 2 live, slot 1 free.
fn guest() -> Guest {
    let mut g = Guest::new();
    g.map(BASE, LEN, 0x10_0000, Permissions::RW).unwrap();
    put(&mut g, ARRAY, &HEADER.to_le_bytes());
    put(&mut g, HEADER, &0x6566u16.to_le_bytes());
    put(&mut g, HEADER + 0x20, &(EffectLimits::RETAIL.effects as i32).to_le_bytes());
    put(&mut g, HEADER + 0x24, &(STRIDE as i32).to_le_bytes());
    put(&mut g, HEADER + 0x34, &1i32.to_le_bytes());
    put(&mut g, HEADER + 0x38, &3i32.to_le_bytes());
    put(&mut g, HEADER + 0x3c, &2i32.to_le_bytes());
    put(&mut g, HEADER + 0x40, &0xe572u16.to_le_bytes());
    put(&mut g, HEADER + 0x44, &DATA.to_le_bytes());
    put(&mut g, HEADER + 0x48, &BITMAP.to_le_bytes());
    put(&mut g, BITMAP, &0b101u32.to_le_bytes());
    for (slot, salt) in [(0u32, 0xe566u16), (2, 0xe568)] {
        put(&mut g, DATA + slot * STRIDE, &salt.to_le_bytes());
        put(&mut g, DATA + slot * STRIDE + 0xfc, &u32::MAX.to_le_bytes());
    }
    g
}

/// The guest's `datum_new` on the first 32 slots, as lifted code makes it.
fn guest_alloc(g: &mut Guest) {
    let (scan, high, count) = (word(g, HEADER + 0x34), word(g, HEADER + 0x38), word(g, HEADER + 0x3c));
    let salt = word(g, HEADER + 0x40) as u16;
    let bits = word(g, BITMAP);
    let Some(slot) = (scan..high.max(scan) + 1).find(|&s| s < 32 && bits & (1 << s) == 0) else { return };
    put(g, DATA + slot * STRIDE, &salt.to_le_bytes());
    put(g, BITMAP, &(bits | 1 << slot).to_le_bytes());
    put(g, HEADER + 0x34, &(slot + 1).to_le_bytes());
    put(g, HEADER + 0x38, &high.max(slot + 1).to_le_bytes());
    put(g, HEADER + 0x3c, &(count + 1).to_le_bytes());
    let next = if salt == 0xfffe { 0x8000 } else { salt + 1 };
    put(g, HEADER + 0x40, &next.to_le_bytes());
}

/// The guest's `datum_delete`.
fn guest_free(g: &mut Guest, slot: u32) {
    let bits = word(g, BITMAP);
    if bits & (1 << slot) == 0 {
        return;
    }
    let bits = bits & !(1 << slot);
    put(g, DATA + slot * STRIDE, &0u16.to_le_bytes());
    put(g, BITMAP, &bits.to_le_bytes());
    let scan = word(g, HEADER + 0x34).min(slot);
    put(g, HEADER + 0x34, &scan.to_le_bytes());
    put(g, HEADER + 0x38, &(32 - bits.leading_zeros()).to_le_bytes());
    let count = word(g, HEADER + 0x3c) - 1;
    put(g, HEADER + 0x3c, &count.to_le_bytes());
}

fn whole(g: &Guest) -> EffectTable {
    EffectTable::import(g as &dyn GuestMemory).unwrap().unwrap()
}

/// Reads with no guest write between them: one import, then each read is
/// vouched for by the watch, and the table stays the arena's.
#[test]
fn reads_with_nothing_written_between_import_once() {
    let mut g = guest();
    let table = Mutex::new(EffectTable::default());
    let mut reads = EffectReads::new("test effects quiet");
    for _ in 0..4 {
        reads.sync(&mut g, &table);
        assert_eq!(table::lock(&table).encode(), whole(&g).encode());
    }
    assert_eq!((reads.imports(), reads.vouched()), (1, 3));
}

/// A guest store to one element between two reads is in the second, and a
/// table decoded from a save (stamped by no read) is read whole.
#[test]
fn a_guest_store_is_seen_and_a_restored_table_is_not_vouched_for() {
    let mut g = guest();
    let table = Mutex::new(EffectTable::default());
    let mut reads = EffectReads::new("test effects store");
    reads.sync(&mut g, &table);
    put(&mut g, DATA + 2 * STRIDE + 0x6c, &9u32.to_le_bytes());
    reads.sync(&mut g, &table);
    {
        let t = table::lock(&table);
        assert_eq!(t.get(t.handle_at(2).unwrap()).unwrap().value_a(), 9);
        assert_eq!(t.encode(), whole(&g).encode());
    }
    assert_eq!(reads.vouched(), 1);
    let decoded = {
        let t = table::lock(&table);
        t.decode(EffectTable::VERSION, &t.encode()).unwrap()
    };
    assert_eq!(decoded.read_at(), None);
    *table::lock(&table) = decoded;
    reads.sync(&mut g, &table);
    assert_eq!(reads.vouched(), 1, "a decoded table is read whole");
    assert_eq!(table::lock(&table).encode(), whole(&g).encode());
}

/// xorshift64.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

/// The watched read against a whole import over the runtime's own write
/// watch, through runs of Rust writes (scattered or not), lifted stores to
/// the elements, the guest's allocations and frees, and reverts (the table
/// decoded from a save, the arena's bytes put back): after every read the
/// held table is the whole import's, and clean.
#[test]
fn the_watched_read_is_a_whole_import_after_every_step() {
    let mut vouched = 0;
    for seed in 1..=8u64 {
        let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut g = guest();
        let table = Mutex::new(EffectTable::default());
        let mut reads = EffectReads::new("test effects run");
        reads.sync(&mut g, &table);
        let mut saved: Option<(Vec<u8>, Vec<u8>)> = None;
        for step in 0..300 {
            let high = table::lock(&table).high_water();
            let slot = r.below(u64::from(high) + 2).min(31) as u32;
            match r.below(11) {
                0 | 1 => {
                    let mut t = table::lock(&table);
                    if let Some(h) = t.handle_at(slot as u16) {
                        let at = 2 + r.below(u64::from(STRIDE) - 2) as usize;
                        t.get_mut(h).unwrap().bytes[at] = r.below(3) as u8;
                    }
                }
                2 => {
                    let t = table::lock(&table);
                    let m: &mut dyn GuestMemory = &mut g;
                    t.scatter(m).unwrap();
                    t.clear_dirty();
                }
                3 | 4 => {
                    let at = DATA + slot * STRIDE + 2 + r.below(u64::from(STRIDE) - 2) as u32;
                    put(&mut g, at, &[r.below(3) as u8]);
                }
                5 => guest_alloc(&mut g),
                6 => guest_free(&mut g, slot),
                7 => {
                    let mut bytes = vec![0u8; SAVED.len()];
                    GuestMemory::read(&g, SAVED.start, &mut bytes).unwrap();
                    saved = Some((table::lock(&table).encode(), bytes));
                }
                8 => {
                    if let Some((enc, bytes)) = &saved {
                        let t = table::lock(&table).decode(EffectTable::VERSION, enc).unwrap();
                        *table::lock(&table) = t;
                        put(&mut g, SAVED.start, bytes);
                    }
                }
                _ => {
                    reads.sync(&mut g, &table);
                    let t = table::lock(&table);
                    assert!(t.encode() == whole(&g).encode(), "seed {seed}, step {step}: the held table is not the arena's");
                    assert!(!t.is_dirty(), "seed {seed}, step {step}: the read leaves the table clean");
                }
            }
        }
        vouched += reads.vouched();
    }
    assert!(vouched > 50, "{vouched} reads vouched for");
}
