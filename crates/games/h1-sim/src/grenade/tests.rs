//! The release's parts over invented numbers (no game data); the oracle
//! (`tests/h1_oracle_grenade.rs`) checks them against `0x40320`.

use sim_objects::grenade_steps::{DropShare, NoHost};

use super::*;

fn thrower(aim: [f32; 3]) -> Throwing {
    Throwing {
        unit: 1,
        definition: 2,
        origin: [1.0, 2.0, 3.0],
        aim,
        crouch: 0.0,
        player: true,
        actor: false,
        standing: true,
        held_velocity: [0.0; 3],
        dropped: None,
    }
}

const WORDS: Words = Words { grenade_velocity: 15.0, camera_heights: [0.62, 0.35], origin: [0.25, -0.1, -0.05] };

#[test]
fn the_launch_velocity_is_the_units_speed_a_tick_along_the_aim() {
    let v = velocity(15.0, [0.6, 0.8, 0.0]);
    let s = 15.0f64 * f64::from(TICK);
    assert_eq!(v, [(s * 0.6f32 as f64) as f32, (s * 0.8f32 as f64) as f32, 0.0]);
}

#[test]
fn the_head_blends_the_camera_heights_by_the_crouch() {
    assert_eq!(head([1.0, 2.0, 3.0], 0.0, [0.62, 0.35]), [1.0, 2.0, (0.62f64 as f32 as f64 + 3.0) as f32]);
    assert_eq!(head([1.0, 2.0, 3.0], 1.0, [0.62, 0.35]), [1.0, 2.0, (f64::from(0.35f32) + 3.0) as f32]);
    let half = head([0.0; 3], 0.5, [0.6, 0.4])[2];
    assert!((half - 0.5).abs() < 1e-6);
}

#[test]
fn a_level_aim_places_the_grenade_along_the_aim_the_side_and_the_up() {
    // Aim along +x: the side is UP x aim = +y, the up aim x side = +z.
    let p = player_position([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.25, -0.1, -0.05]);
    assert!((p[0] - 0.25).abs() < 1e-7);
    assert!((p[1] + 0.1).abs() < 1e-7);
    assert!((p[2] - 0.95).abs() < 1e-7);
}

#[test]
fn an_aim_straight_up_takes_up_as_the_side() {
    // UP x UP is zero: the side falls back to UP (0x40405), the up is
    // aim x UP, zero, and stays zero through the normalize.
    let p = player_position([0.0; 3], UP, [0.25, 0.5, 2.0]);
    assert_eq!(p, [0.0, 0.0, 0.75]);
}

#[test]
fn a_dropped_grenade_blends_its_velocity_with_a_random_push() {
    let v = [0.3, 0.0, 0.0];
    assert_eq!(dropped(v, [0.0, 1.0, 0.0], 3, 3, 0.02), v);
    assert_eq!(dropped(v, [0.0, 1.0, 0.0], 1, 0, 0.02), v);
    assert_eq!(dropped(v, [0.0, 1.0, 0.0], 0, 0, 0.02), v);
    let d = dropped(v, [0.0, 1.0, 0.0], 1, 4, 0.04);
    assert!((d[0] - 0.075).abs() < 1e-7);
    assert!((d[1] - 0.03).abs() < 1e-7);
    assert_eq!(d[2], 0.0);
}

#[test]
fn the_count_falls_unless_infinite_for_a_player_or_an_actor_throws() {
    assert!(takes_count(true, false, false));
    assert!(!takes_count(true, true, false));
    assert!(takes_count(false, true, false));
    assert!(!takes_count(false, false, true));
}

#[test]
fn the_applied_velocity_is_the_target() {
    assert_eq!(applied([0.5, -1.0, 0.0], [0.25, 0.0, 2.0]), [0.25, 0.0, 2.0]);
}

#[test]
fn a_release_answers_a_seconds_velocity_and_places_only_a_players_grenade() {
    let t = thrower([1.0, 0.0, 0.0]);
    let l = release(&WORDS, &t).unwrap();
    assert!((l.velocity[0] - 15.0).abs() < 1e-3);
    assert_eq!((l.velocity[1], l.velocity[2]), (0.0, 0.0));
    assert!(l.position.is_some());
    let unplaced = release(&WORDS, &Throwing { player: false, ..t }).unwrap();
    assert_eq!(unplaced.position, None);
    assert_eq!(release(&WORDS, &Throwing { standing: false, ..t }), Err(NOT_STANDING));
}

#[test]
fn the_step_keeps_an_actors_release_and_names_a_missing_store() {
    let step = Halo1Launch;
    assert!(step.claims(TagFormat::Halo1) && !step.claims(TagFormat::Halo2));
    let t = thrower([1.0, 0.0, 0.0]);
    assert_eq!(step.launch(&Throwing { actor: true, ..t }, &mut NoHost), Ok(None));
    assert_eq!(step.launch(&t, &mut NoHost), Err(NO_STORE));
}

#[test]
fn a_release_cut_short_blends_the_drop_with_the_hosts_draw() {
    let t = thrower([0.0, 1.0, 0.0]);
    let whole = release(&WORDS, &t).unwrap();
    let cut = release(&WORDS, &Throwing { dropped: Some(DropShare { share: 0.5, draw: 0.0 }), ..t }).unwrap();
    // Half the throw's velocity plus half of 0.02 a tick along the aim.
    let expect = (whole.velocity[1] * TICK_HOST * 0.5 + 0.01) / TICK_HOST;
    assert!((cut.velocity[1] - expect).abs() < 1e-3, "{} {expect}", cut.velocity[1]);
    let full = release(&WORDS, &Throwing { dropped: Some(DropShare { share: 1.0, draw: 0.5 }), ..t }).unwrap();
    assert_eq!(full.velocity, whole.velocity);
    assert!((random_speed(1.0) - f64::from(f32::from_bits(DROP_HIGH))).abs() < 1e-9);
}

const TICK_HOST: f32 = crate::host::TICK;
