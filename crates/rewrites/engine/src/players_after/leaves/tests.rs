use super::*;
use guest_layout::testing::FakeGuest;

const OBJ_HDR: u32 = 0x0061_0000;
const OBJ_DATA: u32 = 0x0061_1000;
const OBJ: u32 = 0x0062_0000;
const OBJ2: u32 = 0x0062_1000;
const NET: u32 = 0x0063_0000;
const SESS: u32 = 0x0064_0000;
const ROWS: u32 = 0x0066_0000;
const PLAYERS_AT: u32 = 0x0067_0000;
const PDATA: u32 = 0x0067_1000;
const RECS: u32 = 0x0068_0000;
const TIME_AT: u32 = 0x0068_0e00;

fn guest() -> FakeGuest {
    let mut g = FakeGuest::new();
    for page in [
        0x0045_d000,
        0x0046_7000,
        0x0046_8000,
        0x0047_d000,
        0x004c_f000,
        0x004e_0000,
        0x004e_8000,
        0x0050_2000,
        0x0051_0000,
    ] {
        g.map(page, 0x1000);
    }
    g.map(OBJ_HDR, 0x2000)
        .map(OBJ, 0x2000)
        .map(NET, 0x100)
        .map(SESS, 0x8000)
        .map(ROWS, 0x4000);
    g.map(PLAYERS_AT, 0x2000).map(RECS, 0x1000);
    g.put_u32(crate::players_phases::OBJECTS, OBJ_HDR)
        .put_u32(OBJ_HDR + 0x44, OBJ_DATA);
    g.put_u32(OBJ_DATA + 8, OBJ)
        .put_u32(OBJ_DATA + 12 + 8, OBJ2);
    g.put_u32(PLAYERS, PLAYERS_AT)
        .put_u32(PLAYERS_AT + 0x44, PDATA);
    g.put_u32(NETWORK, NET)
        .put_u32(NET + 4, SESS)
        .put_u32(SESS + 0x20a4, ROWS);
    g.put_f32(ONE, 1.0)
        .put_u32(SLOT_RECORDS, RECS)
        .put_u32(TIME, TIME_AT);
    g
}

/// The queued word of entity `i`: `session + 0x2098 + 32 i + 0x20`.
fn queued(i: u32) -> u32 {
    SESS + 0x2098 + 32 * i + 0x20
}

#[test]
fn entity_flags_or_into_a_replicated_entity_on_a_host_in_state_four() {
    let mut g = guest();
    g.put_u8(ROWS + 0x005 * 8 + 0x44, 4)
        .put_u32(queued(5), 0x10);
    // Entity 0x0405: the row is the low ten bits, 5.
    for (state, want) in [(4, 0x18), (5, 0x10), (3, 0x10), (0, 0x10)] {
        let mut m = g.clone();
        m.put_u32(NET + 8, state);
        entity_flags(&mut m, 0x0405, 8).unwrap();
        assert_eq!(m.u32(queued(5)).unwrap(), want, "state {state}");
    }
    // Not replicated: nothing.
    g.put_u32(NET + 8, 4).put_u8(ROWS + 5 * 8 + 0x44, 3);
    entity_flags(&mut g, 5, 8).unwrap();
    assert_eq!(g.u32(queued(5)).unwrap(), 0x10);
}

#[test]
fn fade_clear_zeroes_the_slot_record() {
    let mut g = guest();
    g.put_u16(PDATA + 0x21c + 0x28, 3)
        .put_f32(RECS + 3 * 0x88 + 0x80, 2.0)
        .put_f32(RECS + 3 * 0x88 + 0x84, 2.0);
    fade_clear(&mut g, 0x7001_0001).unwrap();
    assert_eq!(g.u32(RECS + 3 * 0x88 + 0x80).unwrap(), 0);
    assert_eq!(g.u32(RECS + 3 * 0x88 + 0x84).unwrap(), 0);
    // No slot: nothing (record 0 keeps its bytes).
    g.put_u16(PDATA + 0x28, 0xffff).put_f32(RECS + 0x80, 5.0);
    fade_clear(&mut g, 0).unwrap();
    assert_eq!(g.f32(RECS + 0x80).unwrap(), 5.0);
}

#[test]
fn timers_count_down_and_the_first_reaching_zero_fades_the_unit() {
    let mut g = guest();
    g.put_f32(UNIT_FADE_SCALE, 0.25);
    g.put_u16(PDATA + 0x198, 1)
        .put_u16(PDATA + 0x19a, 1)
        .put_u32(PDATA + 0x2c, 0x8000_0001);
    g.put_u32(OBJ2 + 0x134, 0xff).put_u32(OBJ2 + 0xd4, u32::MAX);
    timers(&mut g, 0).unwrap();
    assert_eq!(g.u16(PDATA + 0x198).unwrap(), 0);
    assert_eq!(g.u16(PDATA + 0x19a).unwrap(), 0);
    // `d0e00(unit, 1.0)`: bits 3 and 4 clear, `+0x2b8` = 1.0 * 0.25.
    assert_eq!(g.u32(OBJ2 + 0x134).unwrap(), 0xe7);
    assert_eq!(g.f32(OBJ2 + 0x2b8).unwrap(), 0.25);
    // The second timer alone reaching 0 does nothing more; a negative
    // timer stays.
    g.put_u32(OBJ2 + 0x134, 0xff)
        .put_u16(PDATA + 0x198, 0xfffe)
        .put_u16(PDATA + 0x19a, 1);
    timers(&mut g, 0).unwrap();
    assert_eq!(g.u16(PDATA + 0x198).unwrap(), 0xfffe);
    assert_eq!(g.u32(OBJ2 + 0x134).unwrap(), 0xff);
}

#[test]
fn unit_fade_marks_the_entity() {
    let mut g = guest();
    g.put_f32(UNIT_FADE_SCALE, 2.0)
        .put_u32(OBJ + 0xd4, 7)
        .put_u32(NET + 8, 4)
        .put_u8(ROWS + 7 * 8 + 0x44, 4);
    unit_fade(&mut g, 0, 1.5).unwrap();
    assert_eq!(g.f32(OBJ + 0x2b8).unwrap(), 3.0);
    assert_eq!(g.u32(queued(7)).unwrap(), 0x80_0000);
}

#[test]
fn damage_init_writes_the_defaults() {
    let mut g = guest();
    let d = RECS + 0x400;
    for i in 0..0x22 {
        g.put_u32(d + 4 * i, 0xaaaa_aaaa);
    }
    g.put_u16(DAMAGE_WORD, 0x1234).put_u16(DAMAGE_KIND, 0x0003);
    damage_init(&mut g, d, 0x55).unwrap();
    let want: [(u32, u32); 12] = [
        (0, 0x55),
        (4, 0),
        (8, u32::MAX),
        (0xc, u32::MAX),
        (0x10, 0x0000_ffff),
        (0x14, u32::MAX),
        (0x18, u32::MAX),
        (0x1c, u32::MAX),
        (0x20, 0x0003_ffff),
        (0x54, 0x3f80_0000),
        (0x7c, 0xffff_1234),
        (0x84, 0),
    ];
    for (off, v) in want {
        assert_eq!(g.u32(d + off).unwrap(), v, "+{off:#x}");
    }
    assert_eq!(g.u32(d + 0x24).unwrap(), 0);
    assert_eq!(g.u32(d + 0x80).unwrap(), 0);
}

#[test]
fn damage_owner_follows_the_driver_then_names_the_owner() {
    let mut g = guest();
    let out = RECS + 0x800;
    // Object 0 is a unit (type 0) driven by object 1, a unit with an owner.
    g.put_u8(OBJ + 0xaa, 0).put_u32(OBJ + 0x248, 0x8000_0001);
    g.put_u8(OBJ2 + 0xaa, 1)
        .put_u32(OBJ2 + 0x248, u32::MAX)
        .put_u32(OBJ2 + 0x12c, u32::MAX);
    g.put_u32(OBJ2 + 0x13c, 0x99).put_u16(OBJ2 + 0x138, 0x42);
    damage_owner(&mut g, 0x8000_0000, out).unwrap();
    assert_eq!(
        (
            g.u32(out).unwrap(),
            g.u32(out + 4).unwrap(),
            g.u16(out + 8).unwrap()
        ),
        (0x99, 0x8000_0001, 0x42)
    );
    // No owner fields: the object's own `+0xc4`, `+0xc8`, `+0xc2`.
    g.put_u32(OBJ2 + 0x13c, u32::MAX)
        .put_u32(OBJ2 + 0xc4, 1)
        .put_u32(OBJ2 + 0xc8, 2)
        .put_u16(OBJ2 + 0xc2, 3);
    damage_owner(&mut g, 0x8000_0001, out).unwrap();
    assert_eq!(
        (
            g.u32(out).unwrap(),
            g.u32(out + 4).unwrap(),
            g.u16(out + 8).unwrap()
        ),
        (1, 2, 3)
    );
    // A type that is not a unit (2) skips the unit fields.
    g.put_u8(OBJ2 + 0xaa, 2).put_u32(OBJ2 + 0x13c, 0x99);
    damage_owner(&mut g, 0x8000_0001, out).unwrap();
    assert_eq!(g.u32(out).unwrap(), 1);
    // No object: the three dwords at `[0x467420]`.
    g.put_u32(NO_OWNER, RECS + 0x900)
        .put_u32(RECS + 0x900, 4)
        .put_u32(RECS + 0x904, 5)
        .put_u32(RECS + 0x908, 6);
    damage_owner(&mut g, u32::MAX, out).unwrap();
    assert_eq!(
        (
            g.u32(out).unwrap(),
            g.u32(out + 4).unwrap(),
            g.u32(out + 8).unwrap()
        ),
        (4, 5, 6)
    );
}

#[test]
fn fade_builds_the_frame_and_feeds_both_screen_blocks() {
    let mut g = guest();
    let screen = SESS;
    let block = screen + 2 * 0xa0 + 0x30;
    let frame = RECS + 0xc00;
    let colour = RECS + 0xb00;
    g.put_u32(SCREEN, screen).put_u32(FADE_COLOUR, colour);
    for i in 0..4 {
        g.put_u32(colour + 4 * i, 0x100 + i);
    }
    // 0.5 as an f64.
    g.put_u32(FADE_SCALE, 0)
        .put_u32(FADE_SCALE + 4, 0x3fe0_0000);
    g.put_u16(TIME_AT + 2, 30).put_f32(TIME_AT + 4, 1.0 / 30.0);
    g.put_u16(EFFECT_KINDS + 2, 1);
    // The tint block: priority word `+0x1a` 0, not above the frame's 2.
    // The flash block: `+0x82` 0 ticks left and `+0x98` 0.
    fade(&mut g, 2, 0.75, frame).unwrap();
    assert_eq!(g.f32(RECS + 2 * 0x88 + 0x80).unwrap(), 0.75);
    assert_eq!(g.f32(RECS + 2 * 0x88 + 0x84).unwrap(), 0.75);
    assert_eq!(g.f32(frame + 8).unwrap(), 0.375);
    assert_eq!(g.u32(frame + 0x38).unwrap(), 0x103);
    // `154d70`: the frame's eight dwords from `+0x1c` at `block+0x18`,
    // then `+0x1c` (the frame's 1.0 at `+0x20`) times 30 and its ticks.
    assert_eq!(g.u16(block + 0x18).unwrap(), 1);
    assert_eq!(g.u16(block + 0x1a).unwrap(), 2);
    assert_eq!(g.f32(block + 0x1c).unwrap(), 30.0);
    assert_eq!(g.u16(block + 0x7e).unwrap(), 30);
    // `+0x24` is the frame's `+0x28` (0.75) times 0.75; `+0x2c` the
    // frame's `+0x30`, the colour's second dword.
    assert_eq!(g.f32(block + 0x24).unwrap(), 0.5625);
    assert_eq!(g.u32(block + 0x2c).unwrap(), 0x101);
    // `155240`: the frame's first seven dwords at `+0x50`, the fade at
    // `+0x98`, and `fistp(30 * 1.0)` ticks.
    assert_eq!(g.f32(block + 0x50).unwrap(), 1.0);
    assert_eq!(g.f32(block + 0x58).unwrap(), 0.375);
    assert_eq!(g.f32(block + 0x98).unwrap(), 0.75);
    assert_eq!(g.u16(block + 0x82).unwrap(), 30);
    assert_eq!(g.u8(block + 0x88).unwrap(), 5);
}

#[test]
fn fade_with_no_slot_does_nothing() {
    let mut g = guest();
    let before = g.clone();
    fade(&mut g, u32::MAX, 1.0, RECS).unwrap();
    assert_eq!(g.u32(RECS).unwrap(), before.u32(RECS).unwrap());
}

#[test]
fn the_tint_keeps_a_longer_effect_of_higher_priority() {
    let mut g = guest();
    let (block, effect) = (RECS, RECS + 0x200);
    g.put_u16(TIME_AT + 2, 30).put_f32(TIME_AT + 4, 0.5);
    g.put_u16(block + 0x1a, 5)
        .put_u16(block + 0x7e, 10)
        .put_u16(effect + 2, 1)
        .put_f32(effect + 4, 4.0);
    g.put_u16(EFFECT_KINDS, 1);
    // 10 ticks * 0.5 = 5.0 > 4.0: kept.
    screen_tint(&mut g, block, effect, 1.0).unwrap();
    assert_eq!(g.u8(block + 0x88).unwrap(), 0);
    // 6.0 seconds asked for: replaced.
    g.put_f32(effect + 4, 6.0);
    screen_tint(&mut g, block, effect, 1.0).unwrap();
    assert_eq!(g.u8(block + 0x88).unwrap(), 1);
    assert_eq!(g.u16(block + 0x7e).unwrap(), 180);
}

#[test]
fn cvtt_truncates_with_the_indefinite() {
    assert_eq!(cvtt(2.9), 2);
    assert_eq!(cvtt(-2.9), -2);
    assert_eq!(cvtt(f32::NAN), i32::MIN);
    assert_eq!(cvtt(3.0e9), i32::MIN);
}
