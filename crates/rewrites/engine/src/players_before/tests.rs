use super::*;
use guest_layout::entry::{self, EntryFuture, Regs, Ret};
use guest_layout::testing::FakeGuest;

const STACK: u32 = 0x0030_0000;
const ARRAY: u32 = 0x0060_0000;
const DATA: u32 = 0x0061_0000;
const BITS: u32 = 0x0062_0000;
const ENG: u32 = 0x0063_0000;
const RNG_AT: u32 = 0x0064_0000;
const CFG: u32 = 0x0065_0000;
const RECORD: u32 = 0x0066_0000;

fn guest(mode: u32, machine: u8) -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(STACK - 0x8000, 0x10000).map(0x004e_0000, 0x10000).map(0x0051_0000, 0x1000).map(0x0054_7000, 0x1000);
    g.map(ARRAY, 0x100).map(DATA, 0x1000).map(BITS, 0x100).map(ENG, 0x400).map(RNG_AT, 0x10).map(CFG, 0x10);
    g.map(RECORD, 0x400).map(0x0068_0000, 0x100);
    g.put_u32(PLAYERS, ARRAY).put_u32(ENGINE, ENG).put_u32(RNG, RNG_AT).put_u32(CONFIG, CFG);
    g.put_u32(ARRAY + 0x38, 2).put_u32(ARRAY + 0x48, BITS).put_u32(ARRAY + 0x24, PLAYER_SIZE).put_u32(ARRAY + 0x44, DATA);
    g.put_u32(ENG + 8, mode).put_u8(ENG + 0xc, machine).put_u32(ENG + 0x1bc, 90);
    g.put_u16(CFG + 2, 30);
    g.put_u32(GLOBALS, 0x0068_0000);
    g
}

fn spawn_ok(c: &GuestCall, _m: &mut dyn GuestMemory) -> Regs {
    Regs { eax: (c.target == SPAWN_OK) as u32, ..Default::default() }
}

fn spawn_fails(_: &GuestCall, _: &mut dyn GuestMemory) -> Regs {
    Regs::default()
}

fn tick(g: FakeGuest, answer: fn(&GuestCall, &mut dyn GuestMemory) -> Regs) -> entry::testing::Run {
    let f = |cx: Cx| -> EntryFuture {
        Box::pin(async move {
            run(&cx, 0x40, RECORD).await?;
            Ok(Ret::new(0, 4))
        })
    };
    entry::testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, answer)
}

fn targets(r: &entry::testing::Run) -> Vec<u32> {
    r.calls.iter().map(|c| c.target).collect()
}

#[test]
fn the_pick_follows_the_generator() {
    assert_eq!(pick(0, 1), (LCG_ADD, 0));
    let next = 5u32.wrapping_mul(LCG_MUL).wrapping_add(LCG_ADD);
    assert_eq!(pick(5, 3), (next, (next >> 16) % 3));
}

#[test]
fn the_respawn_timer_rounds_to_nearest_even() {
    assert_eq!(respawn_timer(90, 30), 2700);
    assert_eq!(fistp(2.5), 2);
    assert_eq!(fistp(3.5), 4);
    assert_eq!(fistp(f32::INFINITY), i32::MIN);
}

#[test]
fn an_empty_array_runs_the_prologue_and_tail_only() {
    let r = tick(guest(2, 0), spawn_ok);
    assert!(r.result.is_ok());
    assert_eq!(targets(&r), [PROLOGUE, TAIL]);
}

#[test]
fn a_waiting_player_joins_the_pick_and_spawns() {
    let mut g = guest(2, 0);
    g.put_u32(BITS, 0b10).put_u16(DATA + PLAYER_SIZE + 2, 1).put_u32(DATA + PLAYER_SIZE + 0x2c, u32::MAX);
    g.put_u16(DATA + PLAYER_SIZE, 0x7fff);
    let r = tick(g, spawn_ok);
    assert_eq!(targets(&r), [PROLOGUE, SPAWN_OK, SPAWN_OK, SPAWN_AT, SPAWN_DONE, TAIL]);
    assert_eq!(r.calls[3].args, vec![0x7fff_0001]);
}

#[test]
fn a_client_machine_respawns_instead() {
    let mut g = guest(2, 4);
    g.put_u32(BITS, 0b1).put_u16(DATA + 2, 1).put_u32(DATA + 0x2c, u32::MAX);
    let r = tick(g, spawn_ok);
    assert_eq!(targets(&r), [PROLOGUE, RESPAWN_A, TAIL]);
}

static SPAWN_CALLS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The scan's `15dd40` says yes, the pick's says no.
fn first_yes(c: &GuestCall, _: &mut dyn GuestMemory) -> Regs {
    let n = if c.target == SPAWN_OK { SPAWN_CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst) } else { 9 };
    Regs { eax: (n == 0) as u32, ..Default::default() }
}

#[test]
fn a_spawn_refused_at_the_pick_sets_the_respawn_timer() {
    let mut g = guest(2, 0);
    // Flags 9: alive, spawns (bit 3); no unit, no spare unit.
    g.put_u32(BITS, 0b1).put_u16(DATA + 2, 9).put_u32(DATA + 0x2c, u32::MAX).put_u32(DATA + 0x30, u32::MAX);
    let r = tick(g, first_yes);
    assert!(r.result.is_ok());
    assert_eq!(targets(&r), [PROLOGUE, SPAWN_OK, SPAWN_OK, TAIL]);
    assert_eq!(r.guest.u32(DATA + 0x164).unwrap(), 2700);
}

#[test]
fn a_client_scan_without_the_spawn_flag_does_nothing() {
    let mut g = guest(1, 0);
    g.put_u32(BITS, 0b1).put_u16(DATA + 2, 1).put_u32(DATA + 0x2c, u32::MAX).put_u32(DATA + 0x30, u32::MAX);
    let r = tick(g, spawn_fails);
    // Mode 1, no flag 8: the seat checks run, the first says no.
    assert_eq!(targets(&r), [PROLOGUE, SEAT_A, TAIL]);
}
