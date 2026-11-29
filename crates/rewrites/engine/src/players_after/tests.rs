use super::*;
use guest_layout::entry::{self, EntryFuture, Regs, Ret};
use guest_layout::memory::GuestMemory;
use guest_layout::testing::FakeGuest;

const STACK: u32 = 0x0030_0000;
const ARRAY: u32 = 0x0060_0000;
const DATA: u32 = 0x0061_0000;
const BITS: u32 = 0x0062_0000;
const ENG: u32 = 0x0063_0000;
const CFG: u32 = 0x0065_0000;
const G: u32 = 0x0068_0000;
const GAME_AT: u32 = 0x0069_0000;
const OBJ_HDR: u32 = 0x006a_0000;
const OBJ_DATA: u32 = 0x006a_1000;
const OBJ: u32 = 0x006b_0000;

fn guest(machine: u8) -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(STACK - 0x8000, 0x10000)
        .map(0x004e_0000, 0x10000)
        .map(0x0046_8000, 0x1000)
        .map(0x0051_0000, 0x1000);
    g.map(0x0050_2000, 0x1000).map(0x0055_e000, 0x1000);
    g.map(ARRAY, 0x100)
        .map(DATA, 0x1000)
        .map(BITS, 0x100)
        .map(ENG, 0x400)
        .map(CFG, 0x10)
        .map(G, 0x100);
    g.map(GAME_AT, 0x1000)
        .map(OBJ_HDR, 0x100)
        .map(OBJ_DATA, 0x100)
        .map(OBJ, 0x400);
    g.put_u32(PLAYERS, ARRAY)
        .put_u32(ENGINE, ENG)
        .put_u32(CONFIG, CFG)
        .put_u32(GLOBALS, G)
        .put_u32(GAME, GAME_AT);
    g.put_u32(ARRAY + 0x38, 1)
        .put_u32(ARRAY + 0x48, BITS)
        .put_u32(ARRAY + 0x24, PLAYER_SIZE)
        .put_u32(ARRAY + 0x44, DATA);
    g.put_u32(crate::players_phases::OBJECTS, OBJ_HDR)
        .put_u32(OBJ_HDR + 0x44, OBJ_DATA);
    g.put_u32(OBJ_DATA + 8, OBJ)
        .put_u32(OBJ + 0x14, NONE)
        .put_u32(RECORDS, ENG);
    g.put_u8(ENG + 0xc, machine).put_u32(G + 0xa8, NONE);
    g.put_u32(BITS, 1)
        .put_u32(DATA + 0x2c, NONE)
        .put_u16(DATA + 0x28, 0xffff);
    g
}

fn tick(g: FakeGuest) -> entry::testing::Run {
    let f = |cx: Cx| -> EntryFuture {
        Box::pin(async move {
            run(&cx, 0x40).await?;
            Ok(Ret::new(0, 0))
        })
    };
    entry::testing::run(
        &f,
        g,
        Regs {
            esp: STACK,
            ..Default::default()
        },
        |c, _| Regs {
            eax: (c.target == held::QUERY) as u32,
            ..Default::default()
        },
    )
}

fn targets(r: &entry::testing::Run) -> Vec<u32> {
    r.calls.iter().map(|c| c.target).collect()
}

#[test]
fn the_counts_follow_the_guest() {
    assert_eq!(held_count(0, 0, 0, || true), 1);
    assert_eq!(held_count(1, 0, 0, || panic!("not due")), 0);
    assert_eq!(held_count(1, 0, 5, || true), 6);
    assert_eq!(held_count(1, 0, 0xfe, || true), 0xfe);
    assert_eq!(held_count(-3, 3, 0, || false), 0);
    assert_eq!(held_limit(30), 15);
    assert_eq!(held_limit(15), 8);
    assert_eq!(count_down(1), 0);
    assert_eq!(count_down(0), 0);
    assert_eq!(count_down(0x80), 0x80);
    assert_eq!(progress(0.5, 7), 3.5);
}

#[test]
fn an_empty_array_ages_the_pending_record() {
    let mut g = guest(0);
    g.put_u32(ARRAY + 0x38, 0)
        .put_u32(G + 0xa8, 7)
        .put_u16(G + 0xa6, 12);
    let r = tick(g);
    assert!(r.result.is_ok());
    assert!(r.calls.is_empty());
    assert_eq!(r.guest.u32(G + 0xa8).unwrap(), NONE);
    assert_eq!(r.guest.u16(G + 0xa6).unwrap(), 0);
}

#[test]
fn a_player_without_a_unit_runs_the_step_only() {
    let r = tick(guest(0));
    assert_eq!(targets(&r), [STEP]);
    assert_eq!(r.calls[0].args, vec![0]);
}

#[test]
fn a_slot_adds_the_slot_step() {
    let mut g = guest(0);
    g.put_u16(DATA + 0x28, 3);
    let r = tick(g);
    assert_eq!(targets(&r), [STEP, SLOT_STEP]);
}

#[test]
fn the_counters_tick_down() {
    let mut g = guest(0);
    g.put_u8(DATA + 0x3f, 3)
        .put_u8(DATA + 0x40, 0)
        .put_u16(DATA + 0x180, 5);
    let r = tick(g);
    assert_eq!(r.guest.u8(DATA + 0x3f).unwrap(), 2);
    assert_eq!(r.guest.u16(DATA + 0x180).unwrap(), 4);
}

#[test]
fn the_respawn_count_ends_with_the_sound_and_a_cleared_record() {
    let mut g = guest(0);
    g.put_u32(DATA + 0x16c, 1).put_u16(DATA + 0x28, 1);
    g.put_u32(GAME_AT + 0xc14, 0)
        .put_u32(ENGINE_TABLE, 1)
        .put_u32(GAME_AT + 0x2c, 0x1234);
    g.put_u32(SLOT_RECORDS, 0x0069_0800)
        .put_u32(0x0069_0800 + 0x88 + 0x80, 0x3f80_0000);
    // The entity flags (`b58c0`) run in Rust: off a host in state 4 they
    // write nothing (leaves::tests covers the host).
    g.map(0x004c_f000, 0x1000).put_u32(0x004c_f77c, 0x0069_0f00);
    let r = tick(g);
    assert_eq!(targets(&r), [STEP, SLOT_STEP]);
    assert_eq!(r.guest.u32(DATA + 0x16c).unwrap(), 0);
    assert_eq!(r.guest.u32(0x0069_0800 + 0x88 + 0x80).unwrap(), 0);
}

#[test]
fn a_unit_with_the_counter_flag_below_three_fades() {
    let mut g = guest(0);
    g.put_u32(DATA + 0x2c, 0)
        .put_u8(DATA + 2, 4)
        .put_u16(DATA + 0x28, 2);
    g.put_f32(CFG + 4, 1.0)
        .put_u32(CFG + 8, 1)
        .put_u16(CFG + 2, 30);
    g.put_u32(OBJ + 4, 0);
    // The fade (`153bd0`) and the timers (`1521d0`) run in Rust.
    g.map(0x0045_d000, 0x1000)
        .put_f32(0x0045_dbc0, 1.0)
        .put_u32(0x0045_ddb0, 0)
        .put_u32(0x0045_ddb4, 0x4059_0000);
    g.put_u32(0x0051_0c5c, 0x0069_0000)
        .put_u32(0x0046_86cc, 0x0046_8100)
        .put_u32(SLOT_RECORDS, 0x0069_0800);
    let r = tick(g);
    // Tick 1, index 0: not due, count 0, so no hold test.
    assert_eq!(targets(&r), [STEP, SLOT_STEP]);
    assert_eq!(
        r.guest.f32(0x0069_0800 + 2 * 0x88 + 0x80).unwrap(),
        1.0f32 / 3.0
    );
    assert_eq!(
        r.guest.f32(0x0069_0800 + 2 * 0x88 + 0x84).unwrap(),
        1.0f32 / 3.0
    );
    assert_eq!(r.guest.u32(DATA + 0x16c).unwrap(), 1);
    assert_eq!(r.guest.u8(DATA + 2).unwrap() & 4, 0);
}
