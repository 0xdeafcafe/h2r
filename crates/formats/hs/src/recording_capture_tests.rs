//! A captured take encoded, then read back with the player's own walk.
use super::*;
use crate::recording::{Value, decode_stream};

fn still() -> Sample {
    Sample {
        throttle: [0.0, 0.0],
        flags: 0,
        facing: [1.0, 0.0, 0.0],
        aiming: [1.0, 0.0, 0.0],
        looking: [1.0, 0.0, 0.0],
        weapon: 0,
        second_weapon: -1,
    }
}

fn reals(d: &crate::recording::Decoded, name: &str) -> Vec<f32> {
    match d.initial.fields.iter().find(|f| f.0 == name).map(|f| &f.1) {
        Some(Value::Reals(r)) => r.clone(),
        other => panic!("{name}: {other:?}"),
    }
}

#[test]
fn angles_round_trip_through_the_handlers_unit() {
    assert_eq!(quantize([1.0, 0.0, 0.0]), [0, 0]);
    assert_eq!(quantize([0.0, 1.0, 0.0]), [500, 0]);
    assert_eq!(quantize([0.0, 0.0, 1.0]), [0, 500]);
    // Straight back is +π, held at the end of the range, not wrapped.
    assert_eq!(quantize([-1.0, -1e-7, 0.0])[0].abs(), 1000);
    assert_eq!(quantize([0.0, 0.0, 0.0]), [0, 0]);
    assert_eq!(quantize([f32::NAN, 0.0, 0.0]), [0, 0]);
    let v = direction([250, 100]);
    assert_eq!(quantize(v), [250, 100]);
}

#[test]
fn a_still_take_is_its_initial_state_and_an_end() {
    let (s, ticks) = encode(&[still(); 90], 1).unwrap();
    let d = decode_stream(Game::Halo2, 1, &s).unwrap();
    assert_eq!((ticks, d.ticks), (90, 90));
    assert_eq!(d.events.len(), 1, "{:?}", d.events);
    assert_eq!(d.events[0].name, "end");
    assert_eq!(reals(&d, "facing"), [1.0, 0.0, 0.0]);
    assert_eq!(d.initial.trailer, [0; 12], "three (yaw, pitch) accumulators at 0");
    let mode = d.initial.fields.iter().find(|f| f.0 == "animation_state").unwrap();
    assert_eq!(mode.1, Value::Unsigned(map::recording::COMBAT));
}

#[test]
fn changes_are_events_at_their_ticks() {
    let mut takes = vec![still(); 5];
    for t in &mut takes[2..] {
        t.throttle = [1.0, 0.0];
        t.flags = 2;
    }
    takes[4].weapon = 1;
    let (s, ticks) = encode(&takes, 4).unwrap();
    let d = decode_stream(Game::Halo2, 4, &s).unwrap();
    assert_eq!(ticks, 5);
    let ev: Vec<_> = d.events.iter().map(|e| (e.tick, e.name)).collect();
    assert_eq!(
        ev,
        [(2, "throttle"), (2, "control_flags"), (4, "weapon_index"), (5, "end")]
    );
    assert_eq!(d.events[0].fields, [("value", Value::Reals(vec![1.0, 0.0]))]);
}

#[test]
fn a_turn_is_one_delta_for_every_vector_that_shares_it() {
    let mut takes = vec![still(); 3];
    let left = direction([10, 0]);
    takes[1].facing = left;
    takes[1].aiming = left;
    takes[1].looking = left;
    // Then the aim alone goes up a long way: a short delta.
    takes[2] = takes[1];
    takes[2].aiming = direction([10, 300]);
    let (s, _) = encode(&takes, 1).unwrap();
    let d = decode_stream(Game::Halo2, 1, &s).unwrap();
    let turn = &d.events[0];
    // Type 7 + mask 7 (facing, aiming, looking): bytes 10, 0.
    assert_eq!((turn.tick, turn.kind), (1, 7 + 7));
    assert_eq!(turn.payload, [10, 0]);
    let aim = &d.events[1];
    assert_eq!((aim.tick, aim.kind), (2, 15 + 2), "aiming alone, as shorts");
    assert_eq!(aim.payload, [0, 0, 44, 1]);
}

#[test]
fn a_yaw_across_the_back_stays_inside_the_handlers_range() {
    let mut acc = [[990, 0], [0, 0], [0, 0]];
    let want = [[-990, 0], [0, 0], [0, 0]];
    let d = deltas(&mut acc, &want);
    assert_eq!(d, [(1, [-1980, 0])]);
    assert_eq!(acc[0], [-990, 0]);
}

#[test]
fn long_holds_and_bad_requests() {
    let mut takes = vec![still(); 70_000];
    takes[69_999].flags = 1;
    let (s, ticks) = encode(&takes, 1).unwrap();
    let d = decode_stream(Game::Halo2, 1, &s).unwrap();
    assert_eq!(ticks, 70_000);
    assert_eq!(d.ticks, 70_000);
    assert_eq!(d.events.iter().find(|e| e.name == "control_flags").unwrap().tick, 69_999);
    assert!(encode(&[], 1).is_err());
    assert!(encode(&[still()], 0).is_err());
    assert!(encode(&[still()], 5).is_err());
}
