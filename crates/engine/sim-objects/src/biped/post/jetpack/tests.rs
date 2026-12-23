use super::*;
use crate::biped::fake::{Fake, block_on};
use crate::biped::post::{LANDING_SECONDS, jump_update};
use crate::biped::{part, set_core, set_part, set_unit};
use crate::{BipedPart, ObjectCore};
use guest_layout::{Datum, points};

/// The first frame the fake hands out: where the velocity is set from.
const FRAME: u32 = 0x7000_0000;

/// A player's biped on the ground with the jetpack on: ticks of a half
/// second, one second of landing, waking above a speed of one.
fn host() -> (Fake, u32) {
    let mut f = Fake::default();
    f.put(points::GAME_TIME.base, 0x8000);
    f.write16(0x8002, 2);
    f.put(0x8004, 0.5f32.to_bits());
    f.put(LANDING_SECONDS, 1.0f32.to_bits());
    f.put(WAKE_SPEED, 1.0f32.to_bits());
    f.jetpack = true;
    let o = f.biped();
    set_unit(&mut f, o, UnitPart::PLAYER, Datum(1));
    set_core(&mut f, o, ObjectCore::PARENT, Datum::NONE);
    set_unit(&mut f, o, UnitPart::AIM, [0.0, 0.0, 1.0]);
    (f, o)
}

/// Airborne for the landing test: state 1, flagged, two ticks up.
fn airborne(f: &mut Fake, o: u32) {
    set_part(f, o, BipedPart::FLAGS, 1);
    set_part(f, o, BipedPart::STATE, 1);
    set_part(f, o, BipedPart::AIRBORNE_TICKS, 2);
}

fn moving(f: &mut Fake, v: [f32; 3]) {
    f.velocity = v.map(f32::to_bits);
}

/// The velocity the update handed `b7740`.
fn set(f: &Fake) -> [f32; 3] {
    [0, 4, 8].map(|at| f32::from_bits(f.read32(FRAME + at)))
}

fn log(o: u32, calls: &[&str]) -> Vec<String> {
    calls.iter().map(|c| format!("{c}({o:#x})")).collect()
}

#[test]
fn with_the_cheat_off_the_jump_update_is_retails() {
    let (mut f, o) = host();
    f.jetpack = false;
    set_unit(&mut f, o, UnitPart::CONTROL_FLAGS, THRUST | CROUCH);
    airborne(&mut f, o);
    moving(&mut f, [0.0, 0.0, -5.0]);
    assert!(!block_on(jump_update(&mut f, o)));
    assert!(f.log.is_empty(), "no velocity read or set: {:?}", f.log);
    assert_eq!(part(&f, o, BipedPart::JUMP_GATE), 0, "the jump bit is clear, so the gate is");
}

#[test]
fn a_biped_with_no_player_does_not_fly() {
    let (mut f, o) = host();
    set_unit(&mut f, o, UnitPart::PLAYER, Datum::NONE);
    set_unit(&mut f, o, UnitPart::CONTROL_FLAGS, THRUST);
    assert!(!block_on(jump_update(&mut f, o)));
    assert!(f.log.is_empty(), "{:?}", f.log);
}

#[test]
fn thrust_damps_the_speed_off_the_aim_and_pushes_along_it() {
    let (mut f, o) = host();
    set_unit(&mut f, o, UnitPart::CONTROL_FLAGS, THRUST);
    moving(&mut f, [1.0, 0.0, 0.0]);
    assert!(!block_on(jump_update(&mut f, o)), "the answer stays the jump's");
    // Nothing along the aim: a fifth (the debug build's 0.2) of the
    // sideways speed goes, and the push is the half-second tick's 9 * 0.5.
    assert_eq!(set(&f), [1.0 - f32::from_bits(0x3e4c_cccc), 0.0, 4.5]);
    assert_eq!(part(&f, o, BipedPart::FLAGS) & 1, 1, "thrust makes the biped airborne");
    assert_eq!(
        f.log,
        log(o, &["root_velocity", "settle", "set_velocity", "clamp_velocity", "settle", "wake", "wake_for_post"])
    );
}

#[test]
fn the_push_falls_off_with_the_speed_along_the_aim_and_stops_at_forty() {
    // Half way (t = 0.5): 9 + 18 - 11.25 = 15.75 a second, 7.875 a tick.
    assert_eq!(thrust([0.0, 0.0, 20.0], [0.0, 0.0, 1.0], 0.5), [0.0, 0.0, 27.875]);
    // Past forty t is one, and 9 + 36 - 45 pushes nothing.
    assert_eq!(thrust([0.0, 0.0, 80.0], [0.0, 0.0, 1.0], 0.5), [0.0, 0.0, 80.0]);
    // Moving against the aim counts as no speed along it: the full push,
    // and a fifth of the fall goes.
    let k = f32::from_bits(0x3e4c_cccc);
    assert_eq!(thrust([0.0, 0.0, -10.0], [0.0, 0.0, 1.0], 0.5), [0.0, 0.0, 4.5 + (-10.0 - -10.0 * k)]);
}

#[test]
fn crouch_sinks_only_in_the_air() {
    let (mut f, o) = host();
    set_unit(&mut f, o, UnitPart::CONTROL_FLAGS, CROUCH);
    moving(&mut f, [2.0, 0.0, -10.0]);
    block_on(jump_update(&mut f, o));
    assert!(f.log.is_empty(), "on the ground crouch is a crouch: {:?}", f.log);

    airborne(&mut f, o);
    block_on(jump_update(&mut f, o));
    let s = f32::from_bits(SINK);
    assert_eq!(set(&f), [2.0 * s, 0.0, -10.0 * s], "every component times -0.2");
    assert_eq!(f.log, log(o, &["root_velocity", "set_velocity", "clamp_velocity", "settle", "wake", "wake_for_post"]));
}

#[test]
fn a_slow_result_does_not_wake_the_object() {
    let (mut f, o) = host();
    set_unit(&mut f, o, UnitPart::CONTROL_FLAGS, CROUCH);
    airborne(&mut f, o);
    moving(&mut f, [0.0, 0.0, -1.0]);
    block_on(jump_update(&mut f, o));
    assert_eq!(f.log, log(o, &["root_velocity", "set_velocity", "clamp_velocity"]), "0.04 is under the wake speed");
}
