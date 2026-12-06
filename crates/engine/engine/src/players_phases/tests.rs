use super::*;
use guest_layout::entry::{self, EntryFuture, GuestCall, Regs, Ret};
use guest_layout::testing::FakeGuest;

const STACK: u32 = 0x0030_0000;
const GLOB: u32 = 0x0060_0000;
const PLAYER_ARRAY: u32 = 0x0061_0000;
const PLAYER_DATA: u32 = 0x0062_0000;
const PLAYER_BITMAP: u32 = PLAYER_ARRAY + 0x80;
const FP: u32 = 0x0064_0000;
const OBJ_ARRAY: u32 = 0x0068_0000;
const OBJ_DATA: u32 = 0x0069_0000;
const OBJ: u32 = 0x006a_0000;
const ENG: u32 = 0x006b_0000;
const UNIT_HANDLE: u32 = 0x1234_0002;

/// Users 0 and 2 mapped to players 1 and 0; the others `-1`.
fn guest() -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(STACK - 0x8000, 0x10000).map(0x004e_0000, 0x10000).map(GLOB, 0x1000).map(PLAYER_ARRAY, 0x100);
    g.map(PLAYER_DATA, 0x1000).map(FP, 4 * USER_SIZE).map(OBJ_ARRAY, 0x100).map(OBJ_DATA, 0x1000).map(OBJ, 0x400).map(ENG, 0x100);
    // What the finish reads: the zero page its null pointers reach, its
    // constants and the game time.
    g.map(0, 0x10000).map(0x0044_0000, 0x10000).map(0x0046_0000, 0x10000).map(0x0051_0000, 0x1000);
    g.put_u32(ENGINE, ENG);
    g.map(0x0045_0000, 0x10000).put_u32(slot::ONE, 0x3f80_0000);
    g.put_u32(GLOBALS, GLOB).put_u32(PLAYERS, PLAYER_ARRAY).put_u32(BLOCK, FP).put_u32(OBJECTS, OBJ_ARRAY);
    g.put_u32(PLAYER_ARRAY + 0x20, 16)
        .put_u32(PLAYER_ARRAY + 0x24, PLAYER_SIZE)
        .put_u32(PLAYER_ARRAY + 0x38, 2)
        .put_u32(PLAYER_ARRAY + 0x3c, 2)
        .put_u16(PLAYER_ARRAY + 0x40, 0xec72)
        .put_u32(PLAYER_ARRAY + 0x44, PLAYER_DATA)
        .put_u32(PLAYER_ARRAY + 0x48, PLAYER_BITMAP)
        .put_u32(PLAYER_BITMAP, 3)
        .put_u32(OBJ_ARRAY + 0x44, OBJ_DATA);
    for u in 0..4 {
        g.put_u32(GLOB + 0xc + 4 * u, u32::MAX);
    }
    g.put_u32(GLOB + 0xc, 1).put_u32(GLOB + 0x14, 0);
    // Unit handle slot 2 -> OBJ.
    g.put_u32(OBJ_DATA + 2 * 12 + 8, OBJ);
    // The unit's slot bytes are 0 and 1, which name the ids 0x40 and 0x41.
    g.put_u8(OBJ + SLOT_BYTE + 1, 1).put_u32(OBJ + SLOT_IDS, 0x40).put_u32(OBJ + SLOT_IDS + 4, 0x41);
    for p in [0, 1] {
        let at = PLAYER_DATA + p * PLAYER_SIZE;
        g.put_u16(at, 0xec70 + p as u16).put_u8(at + SELECTED, 0xfe).put_u32(at + UNIT, UNIT_HANDLE);
    }
    g
}

/// The callees answer 0.
fn answer(_: &GuestCall, _: &mut dyn GuestMemory) -> Regs {
    Regs::default()
}

/// The phase's own calls: the finish's and the animation manager's left out
/// (the seat id's unit test and the leaves it calls are Rust).
fn phase_calls(r: &entry::testing::Run) -> Vec<u32> {
    assert!(r.result.is_ok(), "{:?}", r.result);
    r.calls
        .iter()
        .map(|c| c.target)
        .filter(|t| {
            !finish::GUEST_CALLS.contains(t) && !crate::animation_manager::GUEST_CALLS.contains(t)
        })
        .collect()
}

fn tick(g: FakeGuest) -> entry::testing::Run {
    let f = |cx: Cx| -> EntryFuture {
        Box::pin(async move {
            first_person(&cx, 0x40).await?;
            Ok(Ret::new(0, 0))
        })
    };
    entry::testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, answer)
}

#[test]
fn unmapped_users_are_skipped() {
    let mut g = guest();
    g.put_u32(GLOB + 0xc, u32::MAX).put_u32(GLOB + 0x14, u32::MAX);
    let r = tick(g);
    assert!(r.result.is_ok());
    assert!(r.calls.is_empty());
}

#[test]
fn a_changed_block_is_refreshed_and_its_slots_checked() {
    let r = tick(guest());
    assert!(r.result.is_ok());
    // The slot events are Rust now and find no entries in the empty
    // datum arrays: the phase calls nothing in the guest.
    assert_eq!(phase_calls(&r), Vec::<u32>::new());
    // The block holds the unit and the selection, which sign-extends.
    assert_eq!(r.guest.u32(FP + 4).unwrap(), UNIT_HANDLE);
    assert_eq!(r.guest.u32(FP + 8).unwrap(), 0xffff_fffe);
}

#[test]
fn slot_state_events_use_minus_one_for_an_empty_slot() {
    let mut g = guest();
    g.put_u32(FP + SLOT_STATE, u32::MAX);
    let f = |cx: Cx| -> EntryFuture {
        Box::pin(async move {
            for state in [0, UNIT_HANDLE, u32::MAX, u32::MAX] {
                slot::set_state(&cx, 0x40, 0, 0, state).await?;
            }
            Ok(Ret::new(0, 0))
        })
    };
    let r = entry::testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, answer);
    assert!(r.result.is_ok(), "{:?}", r.result);
    assert_eq!(r.guest.u32(FP + SLOT_STATE).unwrap(), u32::MAX);
}

#[test]
fn a_current_block_is_not_refreshed() {
    let mut g = guest();
    g.put_u32(FP + 4, UNIT_HANDLE).put_u32(FP + 8, 0xffff_fffe);
    g.put_u32(FP + SLOT_STATE, 0x40).put_u32(FP + SLOT_STATE + SLOT_STRIDE, 0x41);
    g.put_u32(GLOB + 0x14, u32::MAX);
    let r = tick(g);
    assert!(phase_calls(&r).is_empty());
}

#[test]
fn a_block_left_with_no_unit_stops_before_the_slots() {
    let mut g = guest();
    g.put_u32(GLOB + 0x14, u32::MAX);
    // The player has no unit and the block has none: the refresh does
    // nothing, and the slots are not checked.
    g.put_u32(PLAYER_DATA + PLAYER_SIZE + UNIT, u32::MAX).put_u32(FP + 4, u32::MAX).put_u32(FP + 8, 0);
    let r = tick(g);
    assert!(r.calls.is_empty());
}

#[test]
fn a_block_with_the_unit_but_another_selection_is_left_alone() {
    // `1682bf` tests the unit only; the selection is written with it.
    let mut g = guest();
    g.put_u32(GLOB + 0x14, u32::MAX).put_u32(FP + 4, UNIT_HANDLE).put_u32(FP + 8, 3);
    g.put_u32(FP + SLOT_STATE, 0x40).put_u32(FP + SLOT_STATE + SLOT_STRIDE, 0x41);
    let r = tick(g);
    assert!(phase_calls(&r).is_empty());
    assert_eq!(r.guest.u32(FP + 8).unwrap(), 3);
}

/// Every call the phase made is one the World row declares.
#[test]
fn the_phase_makes_only_declared_callouts() {
    let f = |cx: Cx| -> EntryFuture {
        Box::pin(async move {
            row::run_alone(&cx).await?;
            Ok(Ret::new(0, 0))
        })
    };
    let run = entry::testing::run(&f, guest(), Regs { esp: STACK, ..Default::default() }, answer);
    assert!(run.result.is_ok(), "{:?}", run.result);
    let targets: Vec<u32> = run.calls.iter().map(|c| c.target).collect();
    for t in &targets {
        assert!(row::CALLEES.iter().any(|d| d.entry == *t), "{t:#x} is not declared");
    }
    let plain: Vec<u32> = tick(guest()).calls.iter().map(|c| c.target).collect();
    assert_eq!(targets, plain);
}

#[test]
fn a_slot_id_reads_the_units_word_table() {
    let g = guest();
    assert_eq!(slot_id(&g, UNIT_HANDLE, 0xff).unwrap(), u32::MAX);
    assert_eq!(slot_id(&g, UNIT_HANDLE, 1).unwrap(), 0x41);
}

/// The ten resource-cache callees write guest memory no store holds (the
/// cache's request lists and a resource's flag byte: `0x12cc10`, `0x12dcb0`,
/// `0x1236f0`), so they do not name the seats; the rest of the row's callees
/// that did still do, and the cache's still keep the live block.
#[test]
fn the_cache_callees_name_no_seats() {
    let cache: Vec<_> = row::CALLEES.iter().filter(|c| row::keeps_live_block(c.entry)).collect();
    assert_eq!(cache.len(), 10);
    for c in &cache {
        assert!(!c.writes.contains(sim_world::StoreId::Seats), "{}", c.name);
        assert!(c.writes.contains(sim_world::StoreId::Players), "{}", c.name);
    }
    let seats = row::CALLEES.iter().filter(|c| c.writes.contains(sim_world::StoreId::Seats)).count();
    assert_eq!(seats, 11);
}
