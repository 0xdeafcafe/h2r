//! Hand-worked cases for each leaf, from the retail bodies.

use super::*;
use guest_layout::testing::FakeGuest;

const ENG: u32 = 0x0063_0000;
const ARRAY: u32 = 0x0060_0000;
const DATA: u32 = 0x0061_0000;
const OBJ_TABLE: u32 = 0x0062_0000;
const OBJ_SLOTS: u32 = 0x0062_1000;
const OBJ: u32 = 0x0062_8000;
const CFG: u32 = 0x0065_0000;
const G: u32 = 0x0066_0000;
const E: u32 = 0x0067_0000;

fn guest() -> FakeGuest {
    let mut g = FakeGuest::new();
    g.put_u32(ENGINE, ENG)
        .put_u32(PLAYERS, ARRAY)
        .put_u32(OBJECTS, OBJ_TABLE)
        .put_u32(CONFIG, CFG)
        .put_u32(GLOBALS, G);
    g.put_u32(ARRAY + 0x38, 4)
        .put_u32(ARRAY + 0x24, PLAYER_SIZE)
        .put_u32(ARRAY + 0x44, DATA);
    g.put_u32(OBJ_TABLE + 0x44, OBJ_SLOTS)
        .map(ENG, 0x2000)
        .map(DATA, 0x1000)
        .map(CFG, 0x10)
        .map(G, 0x100)
        .map(E, 0x100);
    g.put_u16(CFG + 2, 30);
    g.put_f32(RANGE_MAX, 1.0)
        .put_f32(RANGE_MIN, -1.0)
        .put_f32(COOP_DELAY, 3.5)
        .put_f32(SETTLE, 0.25);
    g
}

/// The entry `14d0a0` accepts: every float in range, no seat, no action.
fn good_entry(g: &mut FakeGuest) {
    for o in [0x20, 0x21] {
        g.put_u8(E + o, 0xff);
    }
    for o in [0x22, 0x24] {
        g.put_u16(E + o, 0xffff);
    }
}

#[test]
fn coop_game_wants_mode_1_and_the_flag() {
    let mut g = guest();
    assert!(!coop_game(&g).unwrap());
    g.put_u32(ENG + 8, 1);
    assert!(!coop_game(&g).unwrap());
    g.put_u8(ENG + 0x134, 1);
    assert!(coop_game(&g).unwrap());
}

#[test]
fn coop_respawns_unless_held_or_legendary() {
    let mut g = guest();
    g.put_u32(ENG + 8, 2).put_u8(0x004f_55e7, 0);
    assert!(coop_respawns(&g).unwrap());
    g.put_u32(ENG + 8, 1);
    assert!(coop_respawns(&g).unwrap());
    g.put_u16(ENG + 0x132, 3);
    assert!(!coop_respawns(&g).unwrap());
    g.put_u16(ENG + 0x132, 2).put_u8(0x004f_55e7, 1);
    assert!(!coop_respawns(&g).unwrap());
}

#[test]
fn coop_start_rounds_the_delay_once() {
    let mut g = guest();
    // 30 * 3.5 = 105.0; rate 3: 10.5 rounds to the even 10.
    coop_start(&mut g).unwrap();
    assert_eq!(
        (g.u8(G + 0x9e).unwrap(), g.u32(G + 0xa0).unwrap()),
        (1, 105)
    );
    g.put_u16(CFG + 2, 3).put_u32(G + 0xa0, 7);
    coop_start(&mut g).unwrap();
    assert_eq!(g.u32(G + 0xa0).unwrap(), 7, "already running");
    g.put_u8(G + 0x9e, 0).put_u8(G + 0x9f, 9);
    coop_start(&mut g).unwrap();
    assert_eq!((g.u8(G + 0x9f).unwrap(), g.u32(G + 0xa0).unwrap()), (0, 10));
}

#[test]
fn fistp_follows_the_rounding_control() {
    assert_eq!(fistp_rc(2.5, TICK_CONTROL), 2);
    assert_eq!(fistp_rc(-2.5, TICK_CONTROL), -2);
    assert_eq!(fistp_rc(2.5, 0x067f), 2, "down");
    assert_eq!(fistp_rc(-2.5, 0x067f), -3, "down");
    assert_eq!(fistp_rc(2.1, 0x0a7f), 3, "up");
    assert_eq!(fistp_rc(-2.9, 0x0e7f), -2, "truncate");
    assert_eq!(fistp_rc(f32::NAN, TICK_CONTROL), i32::MIN);
    assert_eq!(fistp_rc(3.0e9, TICK_CONTROL), i32::MIN);
}

#[test]
fn entry_ok_takes_a_neutral_entry() {
    let mut g = guest();
    good_entry(&mut g);
    assert!(entry_ok(&g, E).unwrap());
    assert!(!entry_ok(&g, 0).unwrap());
}

#[test]
fn entry_ok_refuses_each_bad_field() {
    type Bad = fn(&mut FakeGuest);
    let cases: [(&str, Bad); 12] = [
        ("+8 inf", |g| {
            g.put_f32(E + 8, f32::INFINITY);
        }),
        ("+4 NaN", |g| {
            g.put_f32(E + 4, f32::NAN);
        }),
        ("+0x14 below 0", |g| {
            g.put_f32(E + 0x14, -0.5);
        }),
        ("+0x14 above max", |g| {
            g.put_f32(E + 0x14, 1.5);
        }),
        ("+0xc below min", |g| {
            g.put_f32(E + 0xc, -1.5);
        }),
        ("+0x20 is 4", |g| {
            g.put_u8(E + 0x20, 4);
        }),
        ("+0x20 equals +0x21", |g| {
            g.put_u8(E + 0x20, 2).put_u8(E + 0x21, 2);
        }),
        ("+0x22 is 2", |g| {
            g.put_u16(E + 0x22, 2);
        }),
        ("+0x1d bit 1", |g| {
            g.put_u8(E + 0x1d, 2);
        }),
        ("+0x50 NaN", |g| {
            g.put_f32(E + 0x50, f32::NAN);
        }),
        ("moving with no target", |g| {
            g.put_f32(E + 0x54, 0.5).put_u32(E + 0x34, u32::MAX);
        }),
        ("an action with no argument", |g| {
            g.put_u16(E + 0x28, 3).put_u32(E + 0x2c, u32::MAX);
        }),
    ];
    for (why, bad) in cases {
        let mut g = guest();
        good_entry(&mut g);
        bad(&mut g);
        assert!(!entry_ok(&g, E).unwrap(), "{why}");
    }
    let mut g = guest();
    good_entry(&mut g);
    g.put_u8(E + 0x20, 1)
        .put_u8(E + 0x21, 0xff)
        .put_u8(E + 0x1d, 1)
        .put_f32(E + 0x54, 0.5)
        .put_u32(E + 0x34, 9);
    g.put_u16(E + 0x28, 8)
        .put_u32(E + 0x2c, 1)
        .put_f32(E + 0xc, -1.0);
    assert!(entry_ok(&g, E).unwrap(), "every field at its edge");
}

#[test]
fn neutral_entry_keeps_words_4_and_8() {
    let mut g = guest();
    for w in 0..0x17 {
        g.put_u32(E + 4 * w, 0x1111_1111 * (w % 15 + 1));
    }
    neutral_entry(&mut g, E).unwrap();
    assert_eq!(g.u32(E).unwrap(), 0);
    assert_eq!(g.u32(E + 4).unwrap(), 0x2222_2222);
    assert_eq!(g.u32(E + 8).unwrap(), 0x3333_3333);
    assert_eq!(g.u32(E + 0x1c).unwrap(), 0xffff_0000);
    assert_eq!(g.u32(E + 0x20).unwrap(), u32::MAX);
    assert_eq!(g.u32(E + 0x24).unwrap(), 0x0000_ffff);
    assert_eq!(g.u32(E + 0x28).unwrap(), 0);
    for o in [0x2c, 0x30, 0x34, 0x38, 0x3c] {
        assert_eq!(g.u32(E + o).unwrap(), u32::MAX, "{o:#x}");
    }
    for o in [0x40, 0x4c, 0x50, 0x54, 0x58] {
        assert_eq!(g.u32(E + o).unwrap(), 0, "{o:#x}");
    }
}

#[test]
fn entry_flags_edges_and_latches() {
    let mut g = guest();
    let p = DATA + PLAYER_SIZE;
    // Held last tick 0x5; now 0x7: only 2 is new. Entry bit 0 down with the
    // latch up (pressed), bit 4 up with the latch down (released).
    g.put_u32(p + 0x38, 0x5)
        .put_u32(E, 0x7)
        .put_u8(p + 0x3c, 0x10)
        .put_u16(E + 0x1c, 0x0001);
    entry_flags(&mut g, 1, E).unwrap();
    assert_eq!(g.u32(E).unwrap(), 0x2);
    assert_eq!(g.u32(p + 0x38).unwrap(), 0x4);
    // Bit 2 (newly down), bit 7 (bit 4 released); the latch takes bit 0.
    assert_eq!(g.u16(E + 0x1c).unwrap(), 0x0085);
    assert_eq!(g.u8(p + 0x3c).unwrap(), 0x01);
    // Next tick: bit 0 released, bit 4 pressed.
    g.put_u16(E + 0x1c, 0x0010);
    entry_flags(&mut g, 1, E).unwrap();
    assert_eq!(g.u16(E + 0x1c).unwrap(), 0x0058);
    assert_eq!(g.u8(p + 0x3c).unwrap(), 0x10);
    // The player's `+2` bits 4 and 5 clear the low nibble and follow.
    g.put_u16(p + 2, 0x30).put_u16(E + 0x1c, 0x0001);
    entry_flags(&mut g, 1, E).unwrap();
    assert_eq!(g.u16(E + 0x1c).unwrap() & 0xf, 0);
    assert_eq!(g.u16(p + 2).unwrap(), 0x10);
}

#[test]
fn user_entry_shifts_the_history_and_counts_seat_changes() {
    let mut g = guest();
    let users = 0x0068_0000;
    g.put_u32(USERS, users).map(users, 0x400);
    let (p, u) = (DATA, users + USER_SIZE);
    g.put_u16(p + 0x28, 1).put_u32(p + 0x2c, 0x8000_0002);
    g.put_u32(OBJ_SLOTS + 2 * 12 + 8, OBJ)
        .put_u16(OBJ + 0x1fc, 0xffff)
        .put_u8(OBJ + 0x216, 0)
        .map(OBJ, 0x400);
    g.put_u32(u + 0x88, 0xaaaa).put_u8(u + 0x197, 4);
    g.put_u8(E + 0x20, 1)
        .put_u16(E + 0x28, 3)
        .put_u32(E + 0x2c, 9)
        .put_u8(E + 0x2a, 0x77)
        .put_u8(E + 0x1c, 8);
    user_entry(&mut g, 0, E).unwrap();
    assert_eq!(g.u32(u + 0xe4).unwrap(), 0xaaaa);
    assert_eq!(g.u32(u + 0x88 + 0x2c).unwrap(), 9);
    assert_eq!(
        (g.u8(u + 0x197).unwrap(), g.u8(u + 0x196).unwrap()),
        (5, 60)
    );
    // The action state restarted, then counted (kind 3 with bit 3).
    let s = u + 0x140;
    assert_eq!(
        (
            g.u16(s).unwrap(),
            g.u32(s + 4).unwrap(),
            g.u16(s + 0xc).unwrap()
        ),
        (3, 9, 0x77)
    );
    assert_eq!(g.u16(s + 8).unwrap(), 1);
    user_entry(&mut g, 0, E).unwrap();
    assert_eq!(g.u16(s + 8).unwrap(), 2, "the same action counts on");
    // No local user: nothing.
    g.put_u16(p + 0x28, 0xffff);
    user_entry(&mut g, 0, E).unwrap();
    assert_eq!(g.u16(s + 8).unwrap(), 2);
}

#[test]
fn entry_action_compares_the_kind_sign_extended() {
    let mut g = guest();
    let s = 0x0069_0000;
    g.map(s, 0x10)
        .put_u16(s, 0xffff)
        .put_u32(s + 4, 5)
        .put_u16(s + 8, 3);
    g.put_u16(E + 0x28, 0xffff).put_u32(E + 0x2c, 5);
    entry_action(&mut g, s, E).unwrap();
    // -1 sign-extended is not 0xffff zero-extended: restarted.
    assert_eq!(g.u16(s + 8).unwrap(), 0);
}

#[test]
fn spectate_waits_ten_seconds_then_stops() {
    let mut g = guest();
    let (p, t, slot) = (DATA, DATA + PLAYER_SIZE, 0x0069_0000);
    g.map(slot, 4).put_u32(ARRAY + 0x38, 4);
    g.put_u32(p + 0x2c, u32::MAX)
        .put_u32(p + 0x1b0, 0x7001_0001);
    g.put_u16(t, 0x7001)
        .put_u8(t + 0xc4, 1)
        .put_u16(t + 0x28, 0xffff);
    g.put_u32(CFG + 8, 1000);
    assert!(spectate(&mut g, 0, slot).unwrap());
    assert_eq!(g.u32(slot).unwrap(), 0x7001_0001);
    assert_eq!(
        (g.u16(p + 2).unwrap(), g.u32(p + 0x190).unwrap()),
        (0x1000, 1000)
    );
    g.put_u32(CFG + 8, 1299);
    assert!(spectate(&mut g, 0, slot).unwrap());
    g.put_u32(CFG + 8, 1300);
    assert!(!spectate(&mut g, 0, slot).unwrap());
    assert_eq!(
        g.u32(p + 0x190).unwrap(),
        1000,
        "the run-out keeps the stamp"
    );
    // A stale salt clears the bit and the stamp.
    g.put_u16(t, 0x7002);
    assert!(!spectate(&mut g, 0, slot).unwrap());
    assert_eq!((g.u16(p + 2).unwrap(), g.u32(p + 0x190).unwrap()), (0, 0));
}

#[test]
fn marks_count_against_the_cap() {
    let mut g = guest();
    g.put_u32(MARKS, 3)
        .put_u32(MARK_CAP, 3)
        .put_u32(TICK_COUNT, 0x0069_0000)
        .put_u32(0x0069_0000, 4242);
    g.put_u32(MARK_TIME, 0).put_u8(MARK_FLAG, 0);
    g.put_u32(DATA + 0x24, u32::MAX);
    assert!(!may_mark(&g, 0).unwrap(), "no camera");
    mark(&mut g, 0).unwrap();
    assert_eq!(g.u32(MARKS).unwrap(), 3);
    g.put_u32(DATA + 0x24, 0);
    assert!(may_mark(&g, 0).unwrap());
    mark(&mut g, 0).unwrap();
    assert_eq!(
        (
            g.u32(MARKS).unwrap(),
            g.u32(MARK_TIME).unwrap(),
            g.u8(MARK_FLAG).unwrap()
        ),
        (4, 4242, 1)
    );
    assert!(!may_mark(&g, 0).unwrap(), "4 > 3");
    assert!(!may_mark(&g, u32::MAX).unwrap());
}

#[test]
fn entity_queue_marks_a_replicated_entity_in_state_4() {
    let mut g = guest();
    let (n, base, rows) = (0x006a_0000, 0x006b_0000, 0x006c_0000);
    g.put_u32(NETWORK, n)
        .put_u32(n + 8, 5)
        .put_u32(n + 4, base)
        .put_u32(base + 0x20a4, rows);
    g.put_u8(rows + 3 * 8 + 0x44, 4)
        .put_u32(base + 0x2098 + (3 << 5) + 0x20, 1);
    entity_queue(&mut g, 0x0400_0003, 0x200).unwrap();
    assert_eq!(
        g.u32(base + 0x2098 + (3 << 5) + 0x20).unwrap(),
        1,
        "state 5"
    );
    g.put_u32(n + 8, 4);
    entity_queue(&mut g, 0x0400_0003, 0x200).unwrap();
    assert_eq!(g.u32(base + 0x2098 + (3 << 5) + 0x20).unwrap(), 0x201);
}

#[test]
fn object_typed_and_falling() {
    let mut g = guest();
    let hdr = 0x006d_0000;
    g.put_u32(OBJ_TABLE + 0x38, 4)
        .put_u32(OBJ_TABLE + 0x24, 12)
        .put_u32(OBJ_TABLE + 0x44, hdr);
    g.put_u16(hdr + 24, 0x8002)
        .put_u8(hdr + 24 + 3, 0)
        .put_u32(hdr + 24 + 8, OBJ)
        .map(OBJ, 0x400);
    g.put_u32(hdr + 24 + 8, OBJ);
    assert_eq!(object_typed(&g, 0x8002_0002, 1).unwrap(), OBJ);
    assert_eq!(
        object_typed(&g, 0x8002_0002, 2).unwrap(),
        0,
        "not a vehicle"
    );
    assert_eq!(object_typed(&g, 0x8003_0002, 1).unwrap(), 0, "stale salt");
    assert_eq!(
        object_typed(&g, 0x8002_0004, 1).unwrap(),
        0,
        "past the count"
    );
    // `e4050` reads the object through the slot table (`object_of`).
    g.put_u32(OBJECTS, OBJ_TABLE)
        .put_u32(OBJ_TABLE + 0x44, OBJ_SLOTS)
        .put_u32(OBJ_SLOTS + 2 * 12 + 8, OBJ);
    g.put_u8(OBJ + 0x348, 1)
        .put_u8(OBJ + 0x3dc, 3)
        .put_u32(OBJ + 0x14, u32::MAX);
    // 30 * 0.25 = 7.5 rounds to 8.
    g.put_u8(OBJ + 0x399, 7);
    assert!(!falling(&g, 2).unwrap());
    g.put_u8(OBJ + 0x399, 8);
    assert!(falling(&g, 2).unwrap());
    g.put_u8(OBJ + 0x3dc, 2);
    assert!(!falling(&g, 2).unwrap());
}

#[test]
fn iterate_walks_then_parks_at_the_end() {
    let mut g = guest();
    let (bits, it) = (0x006e_0000, 0x006f_0000);
    g.put_u32(ARRAY + 0x48, bits)
        .put_u32(bits, 0b1010)
        .put_u32(ARRAY + 0x20, 77);
    g.put_u16(DATA + PLAYER_SIZE, 0x7001)
        .put_u16(DATA + 3 * PLAYER_SIZE, 0xf003);
    g.map(it, 0x10)
        .put_u32(it + 4, ARRAY)
        .put_u32(it + 0xc, u32::MAX);
    assert!(iterate(&mut g, it).unwrap());
    assert_eq!(
        (g.u32(it).unwrap(), g.u32(it + 8).unwrap()),
        (DATA + PLAYER_SIZE, 0x7001_0001)
    );
    assert!(iterate(&mut g, it).unwrap());
    assert_eq!(g.u32(it + 8).unwrap(), 0xf003_0003);
    assert!(!iterate(&mut g, it).unwrap());
    assert_eq!(
        (
            g.u32(it).unwrap(),
            g.u32(it + 8).unwrap(),
            g.u32(it + 0xc).unwrap()
        ),
        (0, u32::MAX, 77)
    );
}
