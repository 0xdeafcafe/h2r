use super::*;
use guest_layout::entry::{Regs, testing};
use guest_layout::game_state;
use guest_layout::testing::FakeGuest;

/// The game engine globals, the engine globals, the scenario and the
/// objects' pool, rows and bodies.
const G: u32 = 0x0060_0000;
const E: u32 = 0x0061_0000;
const SCNR: u32 = 0x0062_0000;
const POOL: u32 = 0x0063_0000;
const ROWS: u32 = 0x0063_1000;
const BODIES: u32 = 0x0064_0000;
const BODY: u32 = 0x200;
const STACK: u32 = 0x0070_1000;

fn state_at(i: u32) -> u32 {
    G + STATE + i * STRIDE
}

/// A game with `entries` netgame equipment entries, room for `limits`, the
/// machine in `mode`, and no objects.
fn game(entries: u32, limits: Limits, mode: u8) -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(0x004e_0000, 0xa000)
        .map(G, GLOBALS_SIZE + state_bytes(limits))
        .map(E, 0x200)
        .map(SCNR, 0x200)
        .map(POOL, 0x4c)
        .map(ROWS, 0x100)
        .map(BODIES, 0x1000)
        .map(STACK - 0x100, 0x200);
    g.put_u32(GAME, G).put_u32(ENGINE, E).put_u32(SCENARIO, SCNR).put_u32(OBJECTS, POOL);
    g.put_u8(E + MODE, mode).put_u32(SCNR + ENTRIES, entries);
    g.put_u32(POOL + 0x24, 12).put_u32(POOL + 0x44, ROWS);
    g
}

/// Object slot `slot` of type `kind` with entry byte `byte`: its handle.
fn object(g: &mut FakeGuest, slot: u32, kind: u8, byte: u8) -> u32 {
    let salt = 0xe000 + slot as u16;
    let row = ROWS + slot * 12;
    let body = BODIES + slot * BODY;
    g.put_u16(row, salt).put_u8(row + 3, kind).put_u32(row + 8, body);
    g.put_u8(body + ENTRY_BYTE, byte);
    let high = g.u32(POOL + 0x38).unwrap().max(slot + 1);
    g.put_u32(POOL + 0x38, high);
    (u32::from(salt) << 16) | slot
}

fn byte(g: &FakeGuest, slot: u32) -> u8 {
    g.u8(BODIES + slot * BODY + ENTRY_BYTE).unwrap()
}

#[test]
fn the_engine_holds_ice_fields_and_the_state_follows_retails_globals() {
    assert!(LIMITS.netgame_equipment >= 130);
    assert_eq!(STATE, 0xc9c, "past retail's globals, clear of G+0x7dc");
    assert!(RETAIL_STATE + state_bytes(Limits::RETAIL) <= STATE);
    assert_eq!(state_bytes(Limits::ENGINE), 255 * 8);
}

#[test]
fn initialize_takes_the_globals_and_the_state_in_one_allocation() {
    const ARENA: u32 = 0x0080_0000;
    let mut g = game(0, Limits::ENGINE, 0);
    let size = GLOBALS_SIZE + state_bytes(Limits::ENGINE);
    g.map(ARENA, 0x4000).map(SIDE_BLOCK, 0x100).map(game_state::CRC_TABLE_READY & !0xfff, 0x1000);
    g.put_u32(ARENA_BASE, ARENA).put_u32(ARENA_USED, 0x100).put_u32(GAME, 0).put_u32(ARENA_CRC, 0x1234_5678);
    // Garbage where the globals, the state and the side block go.
    for i in 0..size / 4 {
        g.put_u32(ARENA + 0x100 + 4 * i, 0xdead_beef);
    }
    g.put_u32(SIDE_BLOCK + 0x98, 7);
    let regs = Regs { esp: STACK, ..Regs::default() };
    let f = |cx| -> guest_layout::entry::EntryFuture { Box::pin(initialize(cx, Limits::ENGINE)) };
    let run = testing::run(&f, g, regs, |call, _| panic!("initialize makes no guest call, made {:#x}", call.target));
    run.result.unwrap();
    let g = run.guest;
    assert!(run.calls.is_empty(), "the size checksum is Rust's");
    // The size word is left where the checksum read it, the register has folded its four bytes
    // and the table was built for it.
    assert_eq!(g.u32(STACK - 4).unwrap(), size);
    let mut crc = 0x1234_5678_u32;
    for byte in size.to_le_bytes() {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    assert_eq!(g.u32(ARENA_CRC).unwrap(), crc);
    assert_eq!((g.u8(game_state::CRC_TABLE_READY).unwrap(), g.u32(game_state::CRC_TABLE + 4).unwrap()), (1, 0x7707_3096));
    let globals = ARENA + 0x100;
    assert_eq!(g.u32(GAME).unwrap(), globals);
    assert_eq!(g.u32(ARENA_USED).unwrap(), 0x100 + size);
    assert_eq!(g.u32(globals + 0xc14).unwrap(), u32::MAX);
    assert_eq!(g.u32(globals + STATE + state_bytes(Limits::ENGINE) - 4).unwrap(), 0);
    assert_eq!(g.u32(globals + 0x10).unwrap(), 0);
    assert_eq!(g.u32(SIDE_BLOCK + 0x98).unwrap(), 0);
}

#[test]
fn clear_zeroes_every_slot_and_leaves_no_object() {
    let mut g = game(130, Limits::ENGINE, 0);
    for i in 0..255 {
        g.put_u32(state_at(i), 0x1234).put_u32(state_at(i) + 4, 0x0005_0006);
    }
    clear(&mut g, Limits::ENGINE).unwrap();
    for i in [0, 99, 100, 129, 130, 254] {
        assert_eq!(g.u32(state_at(i)).unwrap(), u32::MAX, "{i}");
        assert_eq!(g.u32(state_at(i) + 4).unwrap(), 0, "{i}");
    }
    // Retail's array is not this one.
    assert_eq!(g.u32(G + RETAIL_STATE).unwrap(), 0);
}

#[test]
fn clear_does_nothing_on_a_client() {
    let mut g = game(3, Limits::ENGINE, CLIENT);
    g.put_u32(state_at(2), 0x1234);
    clear(&mut g, Limits::ENGINE).unwrap();
    assert_eq!(g.u32(state_at(2)).unwrap(), 0x1234);
}

fn reset_run(g: FakeGuest) -> testing::Run {
    let regs = Regs { esp: STACK, ..Regs::default() };
    let f = |cx| -> guest_layout::entry::EntryFuture { Box::pin(reset(cx, Limits::ENGINE)) };
    testing::run(&f, g, regs, |_, _| Regs::default())
}

#[test]
fn reset_deletes_each_entrys_object_and_arms_it_past_entry_127() {
    let mut g = game(131, Limits::ENGINE, 0);
    g.put_u32(E + RESET_FLAGS, 1 << 3);
    for i in 0..131 {
        g.put_u32(state_at(i), u32::MAX).put_u16(state_at(i) + COUNTDOWN, 9).put_u16(state_at(i) + ABANDONS, 3);
    }
    g.put_u32(state_at(5), 0xe005_0005).put_u32(state_at(130), 0xe082_0082);
    // Past the scenario's count: not walked.
    g.put_u16(state_at(131) + COUNTDOWN, 9);
    let run = reset_run(g);
    run.result.unwrap();
    let deleted: Vec<_> = run.calls.iter().map(|c| (c.target, c.args.clone())).collect();
    let delete = points::OBJECT_DELETE.base;
    assert_eq!(deleted, [(delete, vec![0xe005_0005]), (delete, vec![0xe082_0082])]);
    let g = run.guest;
    for i in [0, 5, 127, 128, 130] {
        assert_eq!(g.u32(state_at(i)).unwrap(), u32::MAX, "{i}");
        assert_eq!(g.u16(state_at(i) + COUNTDOWN).unwrap(), 1, "{i}");
        assert_eq!(g.u16(state_at(i) + ABANDONS).unwrap(), 0, "{i}");
    }
    assert_eq!(g.u16(state_at(131) + COUNTDOWN).unwrap(), 9);
}

#[test]
fn reset_waits_for_its_gate_and_skips_a_client() {
    // Bit 3 clear and G+0x6e set: nothing.
    let mut g = game(2, Limits::ENGINE, 0);
    g.put_u16(G + ROUND_WORD, 1).put_u32(state_at(0), 0xe000_0000);
    let run = reset_run(g);
    assert!(run.calls.is_empty());
    assert_eq!(run.guest.u32(state_at(0)).unwrap(), 0xe000_0000);
    // G+0x6e zero opens it.
    let mut g = game(2, Limits::ENGINE, 0);
    g.put_u32(state_at(0), 0xe000_0000).put_u32(state_at(1), u32::MAX);
    assert_eq!(reset_run(g).calls.len(), 1);
    // A client: nothing.
    let mut g = game(2, Limits::ENGINE, CLIENT);
    g.put_u32(E + RESET_FLAGS, 1 << 3).put_u32(state_at(0), 0xe000_0000);
    assert!(reset_run(g).calls.is_empty());
}

#[test]
fn rebind_gives_each_entry_its_object_with_the_byte_unsigned() {
    let mut g = game(140, Limits::ENGINE, 0);
    // A weapon on entry 130 (retail's movsx made it -126: none), a vehicle
    // on entry 3, a garbage on no entry, an equipment past the scenario's
    // count, a biped (not walked) on entry 4, and two weapons on entry 7.
    let weapon = object(&mut g, 0, 2, 130);
    let vehicle = object(&mut g, 1, 1, 3);
    object(&mut g, 2, 4, NETGAME_EQUIPMENT_NONE);
    object(&mut g, 3, 3, 200);
    object(&mut g, 4, 0, 4);
    let first = object(&mut g, 5, 2, 7);
    let second = object(&mut g, 6, 2, 7);
    g.put_u16(state_at(130) + COUNTDOWN, 9);
    rebind(&mut g, Limits::ENGINE).unwrap();
    assert_eq!(g.u32(state_at(130)).unwrap(), weapon);
    assert_eq!(g.u16(state_at(130) + COUNTDOWN).unwrap(), 0);
    assert_eq!(byte(&g, 0), 130);
    assert_eq!(g.u32(state_at(3)).unwrap(), vehicle);
    assert_eq!(byte(&g, 2), NETGAME_EQUIPMENT_NONE);
    assert_eq!(byte(&g, 3), NETGAME_EQUIPMENT_NONE, "past the scenario's count");
    assert_eq!((byte(&g, 4), g.u32(state_at(4)).unwrap()), (4, u32::MAX), "a biped is not walked");
    // The later object takes the entry; the earlier one is handed back.
    assert_eq!(g.u32(state_at(7)).unwrap(), second);
    assert_eq!((byte(&g, 5), byte(&g, 6)), (NETGAME_EQUIPMENT_NONE, 7));
    assert_ne!(first, second);
}

#[test]
fn rebind_holds_entries_to_the_limits() {
    // A retail-sized engine has no state for entry 130: the object's byte
    // is cleared, nothing is written past the array.
    let mut g = game(140, Limits::RETAIL, 0);
    object(&mut g, 0, 2, 130);
    rebind(&mut g, Limits::RETAIL).unwrap();
    assert_eq!(byte(&g, 0), NETGAME_EQUIPMENT_NONE);
}

#[test]
fn release_hands_back_an_entry_past_127_from_its_sign_extended_index() {
    let mut g = game(140, Limits::ENGINE, 0);
    let weapon = object(&mut g, 0, 2, 130);
    g.put_u32(state_at(130), weapon);
    // The delete passes the byte `movsx`: 130 as -126.
    release(&mut g, weapon, 130u8 as i8 as i32 as u32, Limits::ENGINE).unwrap();
    assert_eq!(g.u32(state_at(130)).unwrap(), u32::MAX);
    assert_eq!(byte(&g, 0), NETGAME_EQUIPMENT_NONE);
    // Retail's slot for -126 (`G+0x7dc-0x3f0`) is not written.
    assert_eq!(g.u32(G + RETAIL_STATE - 126 * 8).unwrap(), 0);
}

#[test]
fn release_on_a_client_only_clears_the_byte() {
    let mut g = game(3, Limits::ENGINE, CLIENT);
    let weapon = object(&mut g, 0, 2, 1);
    g.put_u32(state_at(1), weapon);
    release(&mut g, weapon, 1, Limits::ENGINE).unwrap();
    assert_eq!(g.u32(state_at(1)).unwrap(), weapon);
    assert_eq!(byte(&g, 0), NETGAME_EQUIPMENT_NONE);
}

#[test]
fn release_entry_reads_the_object_and_the_index_and_pops_four() {
    let mut g = game(3, Limits::ENGINE, 0);
    let weapon = object(&mut g, 0, 2, 2);
    g.put_u32(state_at(2), weapon).put_u32(STACK + 4, 2);
    let regs = Regs { esp: STACK, eax: weapon, ..Regs::default() };
    let f = |cx| -> guest_layout::entry::EntryFuture { Box::pin(release_entry(cx, Limits::ENGINE)) };
    let run = testing::run(&f, g, regs, |_, _| Regs::default());
    assert_eq!(run.result.unwrap().pop, 4);
    assert_eq!(run.guest.u32(state_at(2)).unwrap(), u32::MAX);
}

#[test]
fn a_map_past_the_limits_is_overfull() {
    let g = game(130, Limits::ENGINE, 0);
    assert_eq!(overfull(&g, Limits::ENGINE).unwrap(), None);
    assert_eq!(overfull(&g, Limits::RETAIL).unwrap(), Some(130));
    let g = game(256, Limits::ENGINE, 0);
    assert_eq!(overfull(&g, Limits::ENGINE).unwrap(), Some(256));
}

#[test]
fn the_state_array_is_none_before_the_globals() {
    let mut g = game(0, Limits::ENGINE, 0);
    assert_eq!(state_array(&g).unwrap(), Some(G + 0xc9c));
    g.put_u32(GAME, 0);
    assert_eq!(state_array(&g).unwrap(), None);
}
