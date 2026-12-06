use super::*;
use runtime::guest::Permissions;

const BASE: u32 = 0x0040_0000;
const LEN: u32 = 0x0020_0000;
const ARRAY: u32 = 0x0050_0000;
const DATA: u32 = 0x0050_1000;
const BITMAP: u32 = 0x0050_2000;
const GLOBALS: u32 = 0x0050_3000;
const FIRST: u32 = 0x0050_4000;

fn put(g: &mut Guest, at: u32, v: &[u8]) {
    GuestMemory::write(g, at, v).unwrap();
}

/// The players array with players in slots 0 and 2, the globals and the
/// first-person block, in a runtime guest whose stores the watch sees.
fn guest() -> Guest {
    let mut g = Guest::new();
    g.map(BASE, LEN, 0x10_0000, Permissions::RW).unwrap();
    put(&mut g, guest_layout::global::PLAYERS.base, &ARRAY.to_le_bytes());
    put(&mut g, guest_layout::global::PLAYER_GLOBALS.base, &GLOBALS.to_le_bytes());
    put(&mut g, guest_layout::global::FIRST_PERSON.base, &FIRST.to_le_bytes());
    put(&mut g, ARRAY + 0x20, &16i32.to_le_bytes());
    put(&mut g, ARRAY + 0x24, &(PLAYER_SIZE as i32).to_le_bytes());
    put(&mut g, ARRAY + 0x38, &3i32.to_le_bytes());
    put(&mut g, ARRAY + 0x3c, &2i32.to_le_bytes());
    put(&mut g, ARRAY + 0x40, &0xec72u16.to_le_bytes());
    put(&mut g, ARRAY + 0x44, &DATA.to_le_bytes());
    put(&mut g, ARRAY + 0x48, &BITMAP.to_le_bytes());
    for (slot, salt) in [(0u32, 0xec70u16), (2, 0xec71)] {
        put(&mut g, DATA + slot * PLAYER_SIZE, &salt.to_le_bytes());
        put(&mut g, DATA + slot * PLAYER_SIZE + 2, &[slot as u8 + 1; 0x40]);
    }
    put(&mut g, BITMAP, &0b101u32.to_le_bytes());
    put(&mut g, GLOBALS + 0xc, &[0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff]);
    g
}

fn import(g: &Guest) -> Vec<u8> {
    PlayersState::import(g as &dyn GuestMemory).unwrap().unwrap().encode()
}

/// Entry after entry with no guest write between: one read, the held
/// store after. A write to the array, the globals or the first-person
/// block is seen by the next entry; a nested take reads whole.
#[test]
fn the_store_is_kept_until_the_guest_writes_it() {
    let mut g = guest();
    let mut r = PlayerReads::new("test players");
    for _ in 0..4 {
        let h = r.take(&mut g).unwrap();
        assert_eq!(h.state.encode(), import(&g));
        r.put(h);
    }
    assert_eq!(r.reads(), 1);
    for (at, v) in [(DATA + 2 * PLAYER_SIZE + 8, 9u8), (GLOBALS + 0x20, 3), (FIRST + 0x6000, 7)] {
        put(&mut g, at, &[v]);
        let h = r.take(&mut g).unwrap();
        assert_eq!(h.state.encode(), import(&g), "a write at {at:#x}");
        r.put(h);
    }
    assert_eq!(r.reads(), 4);
    // A write off the store's pages keeps it.
    put(&mut g, FIRST + 0x9000, &[1]);
    let outer = r.take(&mut g).unwrap();
    assert_eq!(r.reads(), 4);
    // A nested entry finds none held; the outer one is read again after.
    let inner = r.take(&mut g).unwrap();
    assert_eq!(r.reads(), 5);
    r.put(inner);
    r.put(outer);
    let h = r.take(&mut g).unwrap();
    assert_eq!(r.reads(), 6, "the outer store predates the nested drain");
    assert_eq!(h.state.encode(), import(&g));
}
