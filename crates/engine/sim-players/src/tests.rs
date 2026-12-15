use super::*;
use guest_layout::player::Player as View;
use guest_layout::{FlatRam, Mem, MemMut};

const BASE: u32 = 0x0040_0000;
const ARRAY: u32 = 0x0050_0000;
const DATA: u32 = 0x0050_1000;
const BITMAP: u32 = 0x0050_2000;
const GLOBALS: u32 = 0x0050_3000;
const FIRST: u32 = 0x0050_4000;

fn w(ram: &mut FlatRam, at: u32, v: &[u8]) {
    ram.write_bytes(at, v).unwrap();
}

/// An arena with the players array of `salts` (0 is a free slot), the
/// globals block (`globals[0xc..]` the local-user map) and the first-person
/// block, each byte of a live player `slot as u8 + 1` from `+2`.
fn arena(salts: &[u16], next_salt: u16, scan: u32) -> FlatRam {
    let mut ram = FlatRam::new(BASE, 0x20_0000);
    w(&mut ram, guest_layout::global::PLAYERS.base, &ARRAY.to_le_bytes());
    w(&mut ram, guest_layout::global::PLAYER_GLOBALS.base, &GLOBALS.to_le_bytes());
    w(&mut ram, guest_layout::global::FIRST_PERSON.base, &FIRST.to_le_bytes());
    w(&mut ram, ARRAY + 0x20, &16i32.to_le_bytes());
    w(&mut ram, ARRAY + 0x24, &(PLAYER_SIZE as i32).to_le_bytes());
    w(&mut ram, ARRAY + 0x34, &(scan as i32).to_le_bytes());
    w(&mut ram, ARRAY + 0x38, &(salts.len() as i32).to_le_bytes());
    w(&mut ram, ARRAY + 0x3c, &(salts.iter().filter(|s| **s != 0).count() as i32).to_le_bytes());
    w(&mut ram, ARRAY + 0x40, &next_salt.to_le_bytes());
    w(&mut ram, ARRAY + 0x44, &DATA.to_le_bytes());
    w(&mut ram, ARRAY + 0x48, &BITMAP.to_le_bytes());
    let mut bits = 0u32;
    for (slot, &salt) in salts.iter().enumerate() {
        if salt == 0 {
            continue;
        }
        bits |= 1 << slot;
        let at = DATA + slot as u32 * PLAYER_SIZE;
        w(&mut ram, at, &salt.to_le_bytes());
        w(&mut ram, at + 2, &[slot as u8 + 1; RECORD_SIZE]);
    }
    w(&mut ram, BITMAP, &bits.to_le_bytes());
    w(&mut ram, GLOBALS + 0xc, &[0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff]);
    w(&mut ram, FIRST + 4, &0xe26f_0001u32.to_le_bytes());
    w(&mut ram, FIRST + 3 * FIRST_PERSON_USER_SIZE as u32 + 0x10, &[7; 16]);
    ram
}

/// `players_initialize`'s array: salts start at `"pl" | 0x8000`, and an
/// import keeps the allocation state with the live slots.
#[test]
fn import_reads_the_array_and_its_allocation_state() {
    let ram = arena(&[0xec70, 0, 0xec72], 0xec73, 1);
    let s = PlayersState::import(&ram).unwrap().unwrap();
    assert_eq!((s.players.len(), s.players.high_water(), s.players.free_scan_start()), (2, 3, 1));
    assert_eq!(s.players.next_salt(), 0xec73);
    let live: Vec<_> = s.iter().map(|(h, r)| (h.raw(), r.bytes[2], r.bytes[RECORD_SIZE + 1])).collect();
    assert_eq!(live, [(0xec70_0000, 1, 1), (0xec72_0002, 3, 3)]);
    assert_eq!((s.globals.addr, s.first_person.addr), (GLOBALS, FIRST));
    assert_eq!(s.globals.record.bytes[0xc..0x14], [0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff]);
}

#[test]
fn no_players_global_is_no_state() {
    let ram = FlatRam::new(BASE, 0x20_0000);
    assert!(PlayersState::import(&ram).unwrap().is_none());
}

#[test]
fn an_array_with_another_element_size_is_corrupt() {
    let mut ram = arena(&[0xec70], 0xec71, 1);
    w(&mut ram, ARRAY + 0x24, &0x200i32.to_le_bytes());
    assert_eq!(
        PlayersState::import(&ram).err(),
        Some(ImportError::Corrupt("element size is not a player's"))
    );
}

/// Scatter writes back what import read, bit for bit, and clears a freed
/// slot's salt and bitmap bit.
#[test]
fn scatter_writes_the_state_back_bit_for_bit() {
    let ram = arena(&[0xec70, 0, 0xec72], 0xec73, 1);
    let mut s = PlayersState::import(&ram).unwrap().unwrap();
    // Into an arena that has the arrays' storage but none of the state.
    let mut out = arena(&[], 0xec70, 0);
    s.scatter(&mut out).unwrap();
    assert_eq!(out, ram);
    // A delete clears the salt, the bit and lowers the high water.
    let gone = s.players.handle_at(2).unwrap();
    s.delete(gone).unwrap();
    s.scatter(&mut out).unwrap();
    let mut salt = [0u8; 2];
    out.read_bytes(DATA + 2 * PLAYER_SIZE, &mut salt).unwrap();
    assert_eq!(salt, [0, 0]);
    let mut bits = [0u8; 4];
    out.read_bytes(BITMAP, &mut bits).unwrap();
    assert_eq!(u32::from_le_bytes(bits), 1);
    let mut high = [0u8; 4];
    out.read_bytes(ARRAY + 0x38, &mut high).unwrap();
    assert_eq!(i32::from_le_bytes(high), 1);
}

/// A memory that counts its stores.
struct Counting(FlatRam, usize);

impl Mem for Counting {
    fn read_bytes(&self, addr: u32, buf: &mut [u8]) -> Result<(), guest_layout::Fault> {
        self.0.read_bytes(addr, buf)
    }
}

impl MemMut for Counting {
    fn write_bytes(&mut self, addr: u32, data: &[u8]) -> Result<(), guest_layout::Fault> {
        self.1 += 1;
        self.0.write_bytes(addr, data)
    }
}

/// A scatter of the state the guest holds stores nothing, so the pages a
/// write watch covers stay unwritten; a changed player stores its datum.
#[test]
fn a_scatter_of_what_the_guest_holds_stores_nothing() {
    let ram = arena(&[0xec70, 0, 0xec72], 0xec73, 1);
    let s = PlayersState::import(&ram).unwrap().unwrap();
    let mut m = Counting(ram.clone(), 0);
    s.scatter(&mut m).unwrap();
    assert_eq!((m.1, &m.0), (0, &ram), "nothing differs, nothing stored");
    let mut changed = PlayersState::import(&ram).unwrap().unwrap();
    let h = changed.players.handle_at(2).unwrap();
    changed.players.get_mut(h).unwrap().bytes[4] ^= 1;
    changed.scatter(&mut m).unwrap();
    assert_eq!(m.1, 1, "the one changed datum");
}

/// `datum_delete` clears the salt word only: a freed player keeps its body,
/// with the edits made before the free.
#[test]
fn a_freed_player_keeps_its_body_and_only_its_salt_clears() {
    let ram = arena(&[0xec70, 0, 0xec72], 0xec73, 1);
    let mut s = PlayersState::import(&ram).unwrap().unwrap();
    let mut out = ram.clone();
    let gone = s.players.handle_at(2).unwrap();
    s.players.get_mut(gone).unwrap().bytes[10] = 0xee;
    s.delete(gone).unwrap();
    s.scatter(&mut out).unwrap();
    let mut after = vec![0u8; PLAYER_SIZE as usize];
    out.read_bytes(DATA + 2 * PLAYER_SIZE, &mut after).unwrap();
    assert_eq!(&after[..2], &[0, 0], "the salt clears");
    assert_eq!(after[10], 0xee, "the edit before the free stays");
    assert_eq!(after[2], 3, "the body is not zeroed");
    assert_eq!(after[PLAYER_SIZE as usize - 1], 3);
}

/// Allocation is `datum_new`: first free slot from the scan start, salts
/// from the name seed, capacity 16.
#[test]
fn allocation_follows_datum_new() {
    let mut s = PlayersState::default();
    let a = s.alloc(Player::default()).unwrap();
    let b = s.alloc(Player::default()).unwrap();
    assert_eq!((a.raw(), b.raw()), (0xec70_0000, 0xec71_0001));
    s.delete(a).unwrap();
    assert_eq!(s.alloc(Player::default()).unwrap().raw(), 0xec72_0000);
    for _ in 2..16 {
        s.alloc(Player::default()).unwrap();
    }
    assert!(s.alloc(Player::default()).is_none());
}

#[test]
fn encode_decode_round_trips_with_free_slots_in_place() {
    let ram = arena(&[0xec70, 0, 0xec72], 0xec73, 1);
    let s = PlayersState::import(&ram).unwrap().unwrap();
    let bytes = s.encode();
    let back = PlayersState::decode(PlayersState::VERSION, &bytes).unwrap();
    assert_eq!(back.encode(), bytes);
    assert_eq!(back.section_hash(), s.section_hash());
    assert_eq!(back.players.next_salt(), 0xec73);
    let mut after = back;
    assert_eq!(after.alloc(Player::default()).unwrap().index(), 1);
}

#[test]
fn a_truncated_or_trailing_section_is_refused() {
    let s = PlayersState::default();
    let bytes = s.encode();
    assert!(PlayersState::decode(PlayersState::VERSION, &bytes[..bytes.len() - 1]).is_err());
    let mut more = bytes.clone();
    more.push(0);
    assert!(PlayersState::decode(PlayersState::VERSION, &more).is_err());
    assert!(PlayersState::decode(9, &bytes).is_err());
}

/// The typed views read the pool as they read the arena.
#[test]
fn players_mem_reads_as_the_arena_does() {
    let mut ram = arena(&[0xec70, 0, 0xec72], 0xec73, 1);
    // The marker bytes put slot 2's LEAVING bit (flags bit 1) up; clear the flags word.
    w(&mut ram, DATA + 2 * PLAYER_SIZE + 2, &[0, 0]);
    let s = PlayersState::import(&ram).unwrap().unwrap();
    let mem = PlayersMem::new(&s);
    let array = DatumArray::at(guest_layout::global::PLAYERS.pointer(&mem).unwrap().unwrap());
    assert_eq!(array.high_water(&mem).unwrap(), 3);
    assert_eq!(array.active_count(&mem).unwrap(), 2);
    let p = View::at(array.data(&mem).unwrap() + 2 * PLAYER_SIZE);
    assert_eq!(p.salt(&mem).unwrap(), 0xec72);
    assert!(p.listed(&mem).unwrap());
    let free = View::at(array.data(&mem).unwrap() + PLAYER_SIZE);
    assert!(!free.listed(&mem).unwrap());
    let fp = guest_layout::global::FIRST_PERSON.pointer(&mem).unwrap().unwrap();
    let mut unit = [0u8; 4];
    mem.read_bytes(fp + 4, &mut unit).unwrap();
    assert_eq!(u32::from_le_bytes(unit), 0xe26f_0001);
    let mut nothing = [0u8; 4];
    assert!(mem.read_bytes(0x1234, &mut nothing).is_err());
}

/// Before a game imports them, the globals and first-person pointers are
/// null: zeroed local users must not read as player 0.
#[test]
fn an_unimported_state_has_no_globals() {
    let s = PlayersState::default();
    let mem = PlayersMem::new(&s);
    assert_eq!(guest_layout::global::PLAYER_GLOBALS.pointer(&mem).unwrap(), None);
    assert_eq!(guest_layout::global::FIRST_PERSON.pointer(&mem).unwrap(), None);
}

/// The typed accessors decode the retail layout, and the globals' fields
/// follow the block.
#[test]
fn the_records_decode_their_fields() {
    let ram = arena(&[0xec70], 0xec71, 0);
    let s = PlayersState::import(&ram).unwrap().unwrap();
    let (_, p) = s.iter().next().unwrap();
    assert_eq!((p.unit(), p.team(), p.local_user()), (0x0101_0101, 0x01, 0x0101));
    assert_eq!(s.globals.record.local_users(), [0, u32::MAX, 0, 0]);
    assert_eq!(Player::UNTYPED, 442);
    // `from_retail` and `to_retail` are inverses on the datum after its salt.
    let image = p.to_retail();
    assert_eq!(&image[..2], [0, 0]);
    assert_eq!(&Player::from_retail(&image), p);
}

#[test]
fn scattering_player_records_preserves_live_first_person_writes() {
    let mut ram = arena(&[0xec70], 0xec71, 1);
    let mut state = PlayersState::import(&ram).unwrap().unwrap();
    let player = state.players.handle_at(0).unwrap();
    state.players.get_mut(player).unwrap().set_unit(0xe26f_0002);
    w(&mut ram, FIRST + 4, &0xe26f_0003u32.to_le_bytes());

    state.scatter_records(&mut ram).unwrap();

    let restored = PlayersState::import(&ram).unwrap().unwrap();
    assert_eq!(restored.players.get(player).unwrap().unit(), 0xe26f_0002);
    assert_eq!(&restored.first_person.bytes[4..8], &0xe26f_0003u32.to_le_bytes());

    state.capture_first_person(&ram).unwrap();
    assert_eq!(state.first_person, restored.first_person);
}

#[test]
fn the_typed_block_is_the_stores_bytes() {
    let ram = arena(&[0xec70], 0xec71, 1);
    let mut state = PlayersState::import(&ram).unwrap().unwrap();
    assert_eq!(state.block(0).unwrap().unit(), 0xe26f_0001);
    assert!(state.block(FIRST_PERSON_USERS).is_none());
    let mut block = state.block(3).unwrap();
    assert_eq!(block.slot(0).state(), 0x0707_0707, "user 3's slot 0 state is the arena's");
    block.set_unit(0xe26f_0009);
    assert!(state.set_block(3, &block));
    let at = 3 * FIRST_PERSON_USER_SIZE;
    assert_eq!(&state.first_person.bytes[at + 4..at + 8], &0xe26f_0009u32.to_le_bytes());
    let mut out = FlatRam::new(BASE, 0x20_0000);
    state.scatter_first_person(&mut out).unwrap();
    let mut seen = [0u8; 4];
    out.read_bytes(FIRST + at as u32 + 4, &mut seen).unwrap();
    assert_eq!(u32::from_le_bytes(seen), 0xe26f_0009);
    let mut none = PlayersState::default();
    assert!(none.block(0).is_none());
    assert!(!none.set_block(0, &block));
}

/// The import through a memory that allows plain spans against one that
/// refuses them (`guest_layout::testing::Logged`): the same state, fewer
/// accesses, and the same fault when memory ends inside a live element
/// (docs/hooking/guest-layout/guest-layout.md, "Span accesses").
#[test]
fn the_import_reads_the_same_with_spans() {
    use guest_layout::testing::Logged;
    let ram = arena(&[0xec70, 0, 0xec72], 0xec73, 1);
    let both = |m: &FlatRam| (Logged::new(m.clone(), true), Logged::new(m.clone(), false));
    let (plain, each) = both(&ram);
    let (a, b) = (PlayersState::import(&plain).unwrap().unwrap(), PlayersState::import(&each).unwrap().unwrap());
    assert_eq!(a.encode(), b.encode());
    assert!(plain.count() < each.count(), "import: {} with spans, {} field by field", plain.count(), each.count());
    let short = FlatRam::from_bytes(ram.base(), ram.bytes()[..(DATA + 2 * PLAYER_SIZE + 0x10 - ram.base()) as usize].to_vec());
    let (plain, each) = both(&short);
    let (fa, fb) = (PlayersState::import(&plain).err(), PlayersState::import(&each).err());
    assert_eq!(fa, fb);
    assert!(fa.is_some());
}

#[test]
fn comparison_scratch_reloads_every_byte_and_propagates_read_faults() {
    let mut ram = arena(&[0x8010], 0x8011, 1);
    for size in [2, GLOBALS_SIZE, FIRST_PERSON_SIZE, FIRST_PERSON_SIZE - 1] {
        let bytes = vec![17; size];
        w(&mut ram, FIRST, &bytes);
        assert!(matches_guest(&ram, FIRST, &bytes).unwrap());
        w(&mut ram, FIRST + size as u32 - 1, &[18]);
        assert!(!matches_guest(&ram, FIRST, &bytes).unwrap());
        assert!(matches_guest(&ram, BASE - 1, &bytes).is_err());
    }
}

/// A free slot read by a handle (`stale_at`): a player freed since the scatter is the player as
/// freed; any other free slot is the guest's element; no players array reads zero.
#[test]
fn a_free_slot_reads_as_retails_unchecked_read_finds_it() {
    let mut ram = arena(&[0xec70, 0, 0xec72], 0xec73, 1);
    w(&mut ram, DATA + PLAYER_SIZE + 2, &[0x5a; 4]);
    let mut s = PlayersState::import(&ram).unwrap().unwrap();
    assert_eq!(s.stale_at(&ram, 0xec71_0001).bytes[2..6], [0x5a; 4], "the guest's element");
    let gone = s.players.handle_at(2).unwrap();
    s.players.get_mut(gone).unwrap().bytes[10] = 0xee;
    s.delete(gone).unwrap();
    let freed = s.stale_at(&ram, gone.raw());
    assert_eq!((freed.bytes[2], freed.bytes[10]), (3, 0xee), "the player as freed");
    let empty = FlatRam::new(BASE, 0x1000);
    assert_eq!(PlayersState::default().stale_at(&empty, 3), Player::from_retail(&[0; PLAYER_SIZE as usize]));
}
