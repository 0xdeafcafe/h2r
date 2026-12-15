use super::*;
use guest_layout::datum::layout as array;
use guest_layout::testing::FakeGuest;
use live_telemetry::layout;
use std::f32::consts::TAU;

const PG: u32 = 0x0080_0000;
const PH: u32 = 0x0081_0000;
const PS: u32 = 0x0082_0000;
const CONTROL: u32 = 0x0088_0000;
const USER: u32 = 1;
const PORT: u32 = 2;
const PLAYER: u32 = 0x0002_0003;
const P: u32 = PS + 3 * layout::PLAYER_SIZE;
const PC: u32 = CONTROL + pc::PC_HEADER + pc::PC_STRIDE * USER;

/// Local user 1 on controller 2, alive, facing yaw 1.0 and pitch 0.2.
fn fixture() -> FakeGuest {
    let mut m = FakeGuest::new();
    m.put_u32(PLAYERS_GLOBALS, PG)
        .put_u8(PG + INPUT_DISABLED, 0)
        .put_u32(PG + LOCAL_USERS, u32::MAX)
        .put_u32(PG + LOCAL_USERS + 4 * USER, PLAYER)
        .put_u32(layout::PLAYERS_PTR, PH)
        .put_u32(PH + array::DATA, PS)
        .put_u32(PH + array::ELEMENT_SIZE, layout::PLAYER_SIZE)
        .put_u32(PH + array::HIGH_WATER, 4)
        .put_u16(P, 2)
        .put_u16(P + layout::PLAYER_LOCAL_USER, USER as u16)
        .put_u32(P + PLAYER_CONTROLLER, PORT)
        .put_u32(pc::PLAYER_CONTROL, CONTROL)
        .put_u32(PC + pc::PC_UNIT, 0x0003_0005)
        .put_f32(PC + pc::PC_YAW, 1.0)
        .put_f32(PC + pc::PC_PITCH, 0.2)
        .put_f32(PC + pc::PC_PITCH_MIN, -1.2)
        .put_f32(PC + pc::PC_PITCH_MAX, 1.2)
        .put_u8(pc::LOOK_LOCKED + pc::LOOK_LOCKED_STRIDE * USER, 0)
        .put_u8(RATES + RATES_SIZE * PORT + RATES_INVERT, 0);
    for flag in [
        0x004e_d39d, 0x0054_7f73, 0x0054_7f6e, 0x0054_7f6f, 0x0054_7f72, 0x0054_7f70, 0x0054_7f71,
        0x0054_7f76,
    ] {
        m.put_u8(flag, 0);
    }
    m.put_u32(0x004e_6470, 0).put_u32(0x004e_64a0, 0);
    m
}

fn facing(m: &FakeGuest) -> (f32, f32) {
    (m.f32(PC + pc::PC_YAW).unwrap(), m.f32(PC + pc::PC_PITCH).unwrap())
}

#[test]
fn the_user_on_the_port_turns_by_the_angle_exactly() {
    let mut m = fixture();
    assert_eq!(user_of_port(&m, PORT), Some(USER));
    assert_eq!(user_of_port(&m, 0), None, "no user on controller 0");
    // Right 0.1, up 0.05: Halo's yaw grows turning left.
    assert!(apply(&mut m, PORT, [0.1, 0.05]));
    let (yaw, pitch) = facing(&m);
    assert_eq!(yaw, (1.0f64 - f64::from(0.1f32)) as f32);
    assert_eq!(pitch, (f64::from(0.2f32) + f64::from(0.05f32)) as f32);
    // The same turn on another port: nobody there.
    assert!(!apply(&mut m, 0, [0.1, 0.05]));
    assert_eq!(facing(&m), (yaw, pitch));
}

#[test]
fn many_small_turns_add_up_with_no_deadzone_or_ceiling() {
    let mut m = fixture();
    let tiny = input::look::direct_turn((1.0, 0.0), 0.04, false, 1.0);
    for _ in 0..100 {
        assert!(apply(&mut m, PORT, tiny), "one count turns");
    }
    let turned = 1.0 - facing(&m).0;
    let want = 100.0 * tiny[0];
    assert!((turned - want).abs() < 1e-4, "{turned} {want}");
    // A flick far past any stick rate: a whole turn and a half, kept in
    // [0, 2pi).
    let mut m = fixture();
    assert!(apply(&mut m, PORT, [3.0 * std::f32::consts::PI, 0.0]));
    let yaw = facing(&m).0;
    assert!((0.0..TAU).contains(&yaw));
    let want = (1.0f64 - 3.0 * std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) as f32;
    assert!((yaw - want).abs() < 1e-5, "{yaw} {want}");
}

#[test]
fn the_profiles_inversion_and_the_pitch_limits_apply() {
    let mut m = fixture();
    m.put_u8(RATES + RATES_SIZE * PORT + RATES_INVERT, 1);
    assert_eq!(game_turn(&m, PORT, [0.25, 0.5]), (0.25, -0.5));
    assert!(apply(&mut m, PORT, [0.0, 0.1]));
    assert!((facing(&m).1 - 0.1).abs() < 1e-6, "inverted: up looks down");
    // Past the record's limit: clamped to it.
    assert!(apply(&mut m, PORT, [0.0, -5.0]));
    assert_eq!(facing(&m).1, 1.2);
}

#[test]
fn no_turn_while_the_game_holds_look() {
    let held_by: [(&str, fn(&mut FakeGuest)); 5] = [
        ("scripted control", |m| {
            m.put_u8(pc::LOOK_LOCKED + pc::LOOK_LOCKED_STRIDE * USER, 1);
        }),
        ("unit input disabled", |m| {
            m.put_u8(PG + INPUT_DISABLED, 1);
        }),
        ("a cinematic", |m| {
            m.put_u8(0x0054_7f73, 1);
        }),
        ("no unit", |m| {
            m.put_u32(PC + pc::PC_UNIT, u32::MAX);
        }),
        ("a leaving player", |m| {
            m.put_u16(P + 2, 2);
        }),
    ];
    for (why, hold) in held_by {
        let mut m = fixture();
        hold(&mut m);
        assert!(!apply(&mut m, PORT, [0.1, 0.1]), "{why}");
        assert_eq!(facing(&m), (1.0, 0.2), "{why}");
    }
    let mut m = fixture();
    assert!(!apply(&mut m, PORT, [f32::NAN, 0.0]));
    assert!(!apply(&mut m, PORT, [0.0, 0.0]));
    assert_eq!(facing(&m), (1.0, 0.2));
}

#[test]
fn a_recorded_read_replays_to_the_same_facing_bit_for_bit() {
    // What a log or a tape holds for a read is the turn's bits; giving
    // them back to the same guest state gives the same facing.
    let turns: Vec<input::look::Turn> = (0..50)
        .map(|i| input::look::direct_turn((f64::from(i % 7) - 3.0, f64::from(i % 5) - 2.0), 0.04, false, 1.0))
        .collect();
    let logged: Vec<[u32; 2]> = turns.iter().map(|t| input::look::turn_bits(*t)).collect();
    let (mut live, mut replay) = (fixture(), fixture());
    for (t, bits) in turns.iter().zip(&logged) {
        apply(&mut live, PORT, *t);
        apply(&mut replay, PORT, input::look::turn_from_bits(*bits));
    }
    let bits = |m: &FakeGuest| {
        let (y, p) = facing(m);
        (y.to_bits(), p.to_bits())
    };
    assert_eq!(bits(&live), bits(&replay));
    assert_ne!(facing(&live), (1.0, 0.2), "it turned");
}
