use super::*;
use crate::damage::guest::fake::Mem;

/// The image's coefficients: `3 t^2 - 2 t^3` and `6 t^5 - 15 t^4 + 10 t^3`.
const K: Coefficients =
    Coefficients { one: 1.0, ease_square: 3.0, ease_cube: 2.0, heavy_cube: 10.0, heavy_fourth: 15.0, heavy_fifth: 6.0 };

fn state(elapsed: i8, duration: i8, curve: u8, flags: u8) -> Interpolation {
    Interpolation { elapsed, duration, curve, flags }
}

#[test]
fn an_idle_state_has_no_ratio() {
    for curve in 0..6 {
        assert_eq!(state(7, 0, curve, 1).ratio(&K), 0.0);
    }
    assert!(!state(7, 0, 0, 1).live());
    assert!(state(0, 1, 0, 0).live());
}

#[test]
fn the_linear_ratio_is_elapsed_over_the_duration_clamped() {
    assert_eq!(state(3, 6, 0, 0).ratio(&K), 0.5);
    assert_eq!(state(9, 6, 0, 0).ratio(&K), 1.0);
    assert_eq!(state(-2, 6, 0, 0).ratio(&K), 0.0);
    // A duration below one divides by one.
    assert_eq!(state(0, -5, 0, 0).ratio(&K), 0.0);
    assert_eq!(state(1, -5, 0, 0).ratio(&K), 1.0);
    // A curve byte outside `1..=4` is linear.
    for curve in [0, 5, 0x80, 0xff] {
        assert_eq!(state(1, 4, curve, 0).ratio(&K), 0.25, "curve {curve}");
        assert_eq!(Curve::of(curve), Curve::Linear);
    }
}

#[test]
fn each_curve_shapes_the_ratio() {
    let half = |curve| state(2, 4, curve, 0).ratio(&K);
    let quarter = |curve| state(1, 4, curve, 0).ratio(&K);
    assert_eq!([half(1), half(2), half(3), half(4)], [0.5, 0.5, 0.75, 0.875]);
    assert_eq!(quarter(1), 3.0 * 0.0625 - 2.0 * 0.015625);
    assert_eq!(quarter(2), 6.0 / 1024.0 - 15.0 / 256.0 + 10.0 / 64.0);
    assert_eq!(quarter(3), 1.0 - 0.5625);
    assert_eq!(quarter(4), 1.0 - 0.421875);
    // Each runs from zero to one.
    for curve in 1..=4 {
        assert_eq!(state(4, 4, curve, 0).ratio(&K), 1.0, "curve {curve}");
        assert_eq!(state(0, 4, curve, 0).ratio(&K), 0.0, "curve {curve}");
    }
    // Before the start the clamp gives zero, but `3 t^2 - 2 t^3` rises
    // again below zero: at `t = -1` it is 5, clamped to one.
    for curve in 2..=4 {
        assert_eq!(state(-4, 4, curve, 0).ratio(&K), 0.0, "curve {curve}");
    }
    assert_eq!(state(-4, 4, 1, 0).ratio(&K), 1.0);
}

#[test]
fn the_eased_curves_clamp_their_own_result() {
    // `10e8e0` with a large square coefficient overshoots one at `t = 0.5`;
    // its own clamp and the ratio's give one.
    let steep = Coefficients { ease_square: 8.0, ..K };
    assert_eq!(state(2, 4, 1, 0).ratio(&steep), 1.0);
    let negative = Coefficients { heavy_cube: -10.0, ..K };
    assert_eq!(state(2, 4, 2, 0).ratio(&negative), 0.0);
}

#[test]
fn the_ratio_reads_the_coefficients_from_the_image() {
    let mut m = Mem::new();
    m.put_f32(global::EASE_SQUARE, 4.0);
    m.put_f32(global::EASE_CUBE, 2.0);
    m.put_f32(global::HEAVY_CUBE, 10.0);
    m.put_f32(global::HEAVY_FOURTH, 15.0);
    m.put_f32(global::HEAVY_FIFTH, 6.0);
    let at = 0x8000;
    for (k, b) in [2u8, 4, 1, 0].into_iter().enumerate() {
        m.write_u8(at + k as u32, b);
    }
    // `4 t^2 - 2 t^3` at a half.
    assert_eq!(ratio_at(&m, at), 0.75);
}

#[test]
fn a_status_of_no_time_clears_the_state_but_keeps_the_curve() {
    let s = state(5, 29, 2, 1);
    for seconds in [0.0, 0.01, -1.0, f32::NAN, 1.0e30, -1.0e30] {
        assert_eq!(s.set_status(seconds, 30, true), state(0, 0, 2, 0), "{seconds}");
    }
}

#[test]
fn the_duration_is_the_rounded_ticks_less_one_up_to_126() {
    let idle = Interpolation::default();
    assert_eq!(idle.set_status(10.0, 30, true).duration, 126);
    assert_eq!(idle.set_status(1.0, 30, true).duration, 29);
    // Ties round to even.
    assert_eq!(idle.set_status(2.5, 1, true).duration, 1);
    assert_eq!(idle.set_status(3.5, 1, true).duration, 3);
    assert_eq!(idle.set_status(1.5, 1, true).duration, 1);
}

#[test]
fn an_idle_state_starts_at_its_first_or_last_tick() {
    let idle = state(9, 0, 3, 0);
    assert_eq!(idle.set_status(1.0, 30, true), state(1, 29, 3, 1));
    assert_eq!(idle.set_status(1.0, 30, false), state(28, 29, 3, 0));
}

#[test]
fn a_running_state_the_same_way_and_length_is_left_alone() {
    // Even its flag bits past the first survive.
    let s = state(4, 29, 1, 3);
    assert_eq!(s.set_status(1.0, 30, true), s);
    // The other way, it is rebased and the flags rewritten.
    assert_eq!(s.set_status(1.0, 30, false), state(3, 29, 1, 0));
}

#[test]
fn a_running_state_keeps_its_progress_under_a_new_duration() {
    // `trunc(10 / 20 * 28)`.
    assert_eq!(state(10, 20, 0, 1).set_status(1.0, 30, false), state(14, 29, 0, 0));
    // `trunc(-3 / 20 * 28)`: toward zero.
    assert_eq!(state(-3, 20, 0, 1).set_status(1.0, 30, true), state(-4, 29, 0, 1));
    // An old duration below one divides by one.
    assert_eq!(state(2, -1, 0, 0).set_status(0.5, 30, true), state(26, 14, 0, 1));
}

#[test]
fn a_rebased_elapsed_keeps_the_truncations_low_byte() {
    // `trunc(127 / 1 * 125)` is `3e03`: the byte is 3, not a saturated 127.
    assert_eq!(state(127, 1, 0, 1).set_status(10.0, 30, true), state(3, 126, 0, 1));
}

#[test]
fn set_status_at_steps_the_state_at_the_game_times_rate() {
    let mut m = Mem::new();
    let time = 0x9000;
    m.write_u32(guest_layout::global::GAME_TIME.base, time);
    m.write_u16(time + GameTime::TICK_RATE.offset, 60);
    let at = 0x8000;
    for (k, b) in [0u8, 0, 4, 0].into_iter().enumerate() {
        m.write_u8(at + k as u32, b);
    }
    set_status_at(&mut m, at, 0.5, false);
    assert_eq!(read(&m, at), state(28, 29, 4, 0));
    set_status_at(&mut m, at, 0.5, false);
    assert_eq!(read(&m, at), state(28, 29, 4, 0));
    set_status_at(&mut m, at, 0.0, true);
    assert_eq!(read(&m, at), state(0, 0, 4, 0));
}

#[test]
fn the_time_remaining_is_the_ticks_left_forward_or_elapsed_back() {
    let dt = 1.0f32 / 30.0;
    assert_eq!(state(5, 29, 0, 1).time_remaining(dt), 24.0 * dt);
    assert_eq!(state(5, 29, 0, 0).time_remaining(dt), 5.0 * dt);
    // Only bit 0 picks the direction; the curve byte is not read.
    assert_eq!(state(5, 29, 3, 3).time_remaining(dt), 24.0 * dt);
    assert_eq!(state(5, 29, 3, 2).time_remaining(dt), 5.0 * dt);
    // A negative elapsed counts as it is: past the end going forward.
    assert_eq!(state(-3, 9, 0, 1).time_remaining(1.0), 12.0);
    assert_eq!(state(-3, 9, 0, 0).time_remaining(1.0), -3.0);
}

#[test]
fn an_idle_state_has_no_time_remaining() {
    for flags in 0..4 {
        assert_eq!(state(7, 0, 2, flags).time_remaining(1.0 / 30.0), 0.0);
    }
    assert_eq!(Interpolation::default().time_remaining(1.0), 0.0);
}

#[test]
fn the_time_remaining_after_a_status_is_the_duration_less_the_start() {
    let dt = 1.0f32 / 30.0;
    // Forward from 1 of 29: 28 ticks left; back from 28 of 29: 28 elapsed.
    let forward = Interpolation::default().set_status(1.0, 30, true);
    let back = Interpolation::default().set_status(1.0, 30, false);
    assert_eq!(forward.time_remaining(dt), 28.0 * dt);
    assert_eq!(back.time_remaining(dt), 28.0 * dt);
}
