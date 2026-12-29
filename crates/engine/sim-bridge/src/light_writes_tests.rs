use super::*;
use runtime::guest::Permissions;
use sim_objects::lights::{STRIDE, field};

const BASE: u32 = 0x0040_0000;
const LEN: u32 = 0x0020_0000;
const GLOBAL: u32 = guest_layout::global::LIGHTS.base;
const HEADER: u32 = 0x0050_0000;
const BITMAP: u32 = 0x0050_0100;
const DATA: u32 = 0x0050_1000;
const CAPACITY: u32 = 32;

fn put(g: &mut Guest, at: u32, v: &[u8]) {
    GuestMemory::write(g, at, v).unwrap();
}

fn word(g: &Guest, at: u32) -> u32 {
    let mut b = [0u8; 4];
    GuestMemory::read(g, at, &mut b).unwrap();
    u32::from_le_bytes(b)
}

/// A lights array of 32 slots in a runtime guest, whose stores the write
/// watch sees: slots 0 and 2 live, slot 1 free.
fn guest() -> Guest {
    let mut g = Guest::new();
    g.map(BASE, LEN, 0x10_0000, Permissions::RW).unwrap();
    put(&mut g, GLOBAL, &HEADER.to_le_bytes());
    put(&mut g, HEADER, &0x6c69u16.to_le_bytes());
    put(&mut g, HEADER + 0x20, &(CAPACITY as i32).to_le_bytes());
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
        put(&mut g, DATA + slot * STRIDE + 2, &[2]);
    }
    g
}

/// The guest's `datum_new`.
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

fn whole(g: &Guest) -> LightTable {
    LightTable::import(g as &dyn GuestMemory).unwrap().unwrap()
}

/// Reads with no guest write between them: one import, then each read is
/// vouched for by the watch, and the table stays the arena's.
#[test]
fn reads_with_nothing_written_between_import_once() {
    let mut g = guest();
    let table = Mutex::new(LightTable::default());
    let mut reads = LightReads::new("test lights quiet");
    for _ in 0..4 {
        reads.sync(&mut g, &table);
        assert_eq!(lock_lights(&table).encode(), whole(&g).encode());
    }
    assert_eq!((reads.imports(), reads.vouched()), (1, 3));
}

/// A guest store to an element or an allocation between two reads is in the
/// second, a table with a Rust write not scattered is read whole, and a
/// table decoded from a save (stamped by no read) is read whole.
#[test]
fn a_guest_store_is_seen_and_a_changed_or_restored_table_is_read_whole() {
    let mut g = guest();
    let table = Mutex::new(LightTable::default());
    let mut reads = LightReads::new("test lights store");
    reads.sync(&mut g, &table);
    put(&mut g, DATA + 2 * STRIDE + field::OWNER as u32, &9u32.to_le_bytes());
    reads.sync(&mut g, &table);
    {
        let t = lock_lights(&table);
        assert_eq!(t.get(t.handle_at(2).unwrap()).unwrap().owner(), 9);
        assert_eq!(t.encode(), whole(&g).encode());
    }
    assert_eq!(reads.vouched(), 1);
    guest_alloc(&mut g);
    reads.sync(&mut g, &table);
    assert_eq!(lock_lights(&table).len(), 3);
    assert_eq!(lock_lights(&table).encode(), whole(&g).encode());
    // A Rust write not scattered: the guest's array is the truth.
    {
        let mut t = lock_lights(&table);
        let h = t.handle_at(0).unwrap();
        t.get_mut(h).unwrap().set_u32(field::OWNER, 77);
    }
    let before = reads.imports();
    reads.sync(&mut g, &table);
    assert_eq!(reads.imports(), before + 1);
    assert_eq!(lock_lights(&table).encode(), whole(&g).encode());
    let decoded = {
        let t = lock_lights(&table);
        t.decode(LightTable::VERSION, &t.encode()).unwrap()
    };
    assert_eq!(decoded.read_at(), None);
    *lock_lights(&table) = decoded;
    let before = reads.imports();
    reads.sync(&mut g, &table);
    assert_eq!(reads.imports(), before + 1, "a decoded table is read whole");
    assert_eq!(lock_lights(&table).encode(), whole(&g).encode());
}

/// A callout scatters the lights the `World` rows left dirty only when its callee declares them: one that names
/// other stores leaves them dirty and the guest's array as it was, and the next scatter (a seam row's, or a callee
/// that declares them) sends them.
#[test]
fn a_callout_scatters_the_lights_only_when_its_callee_declares_them() {
    use sim_world::{StoreId, StoreSet};
    let owner_at = DATA + field::OWNER as u32;
    let mut g = guest();
    let lights = Mutex::new(whole(&g));
    let game = Mutex::new(sim_game::GameState::default());
    game.lock().unwrap().dirty = Default::default();
    {
        let mut t = lock_lights(&lights);
        let h = t.handle_at(0).unwrap();
        t.get_mut(h).unwrap().set_u32(field::OWNER, 77);
    }
    let send = |g: &mut Guest, callout: bool, stores: &[StoreId]| {
        crate::world::scatter_records(StoreSet::of(stores), callout, g as &mut dyn GuestMemory, &game, &lights).unwrap();
    };
    send(&mut g, true, &[StoreId::Ai, StoreId::Objects, StoreId::Rng]);
    assert_eq!(word(&g, owner_at), 0, "the guest's array is as it was");
    assert!(lock_lights(&lights).is_dirty(), "the lights stay dirty");
    send(&mut g, true, &[StoreId::Lights]);
    assert_eq!(word(&g, owner_at), 77, "a callee that declares the lights gets them");
    assert!(!lock_lights(&lights).is_dirty());
    {
        let mut t = lock_lights(&lights);
        let h = t.handle_at(0).unwrap();
        t.get_mut(h).unwrap().set_u32(field::OWNER, 78);
    }
    send(&mut g, false, &[]);
    assert_eq!(word(&g, owner_at), 78, "a seam row sends them whatever its sets");
}

/// What the lights row leaves is in the guest's array before the next tick's open reads it again: no row after it
/// is a seam row, and the read takes the guest's copy for the truth.
#[test]
fn what_the_lights_row_wrote_is_still_there_at_the_next_tick() {
    let row = engine::lights_seam::row();
    let mut g = guest();
    let table = Mutex::new(LightTable::default());
    let mut reads = LightReads::new("test lights row");
    reads.sync(&mut g, &table);
    let owner = |t: &Mutex<LightTable>| {
        let t = lock_lights(t);
        t.get(t.handle_at(0).unwrap()).unwrap().owner()
    };
    let write = |t: &Mutex<LightTable>, v: u32| {
        let mut t = lock_lights(t);
        let h = t.handle_at(0).unwrap();
        t.get_mut(h).unwrap().set_u32(field::OWNER, v);
    };
    write(&table, 77);
    crate::world::leave_lights(row.writes, &mut g, &table).unwrap();
    reads.sync(&mut g, &table);
    assert_eq!(owner(&table), 77);
    // A row that does not write the lights sends nothing.
    write(&table, 78);
    crate::world::leave_lights(sim_world::StoreSet::EMPTY, &mut g, &table).unwrap();
    assert_eq!(word(&g, DATA + field::OWNER as u32), 77);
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
/// watch, through runs of Rust writes (scattered or not), stores to the
/// elements, and the guest's allocations and frees: after every read the
/// held table is the whole import's, and clean.
#[test]
fn the_watched_read_is_a_whole_import_after_every_step() {
    let mut vouched = 0;
    for seed in 1..=8u64 {
        let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut g = guest();
        let table = Mutex::new(LightTable::default());
        let mut reads = LightReads::new("test lights run");
        reads.sync(&mut g, &table);
        for step in 0..300 {
            let slot = r.below(8) as u32;
            match r.below(9) {
                0 | 1 => {
                    let mut t = lock_lights(&table);
                    if let Some(h) = t.handle_at(slot as u16) {
                        t.get_mut(h).unwrap().set_u32(field::OWNER, r.below(5) as u32);
                    }
                }
                2 => {
                    let t = lock_lights(&table);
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
                _ => {
                    reads.sync(&mut g, &table);
                    let t = lock_lights(&table);
                    assert!(t.encode() == whole(&g).encode(), "seed {seed}, step {step}: the held table is not the arena's");
                    assert!(!t.is_dirty(), "seed {seed}, step {step}: the read leaves the table clean");
                }
            }
        }
        vouched += reads.vouched();
    }
    assert!(vouched > 30, "{vouched} reads vouched for");
}
