use super::*;

/// A host at 30 Hz with a 3 s countdown and a gate at 10 s, tick 100.
fn host() -> CheckInputs {
    CheckInputs {
        mode: 1,
        kind: 1,
        rate: 30,
        countdown_seconds: 3.0,
        time_ticks: 100,
        tick_length: 1.0 / 30.0,
        two_32: 4_294_967_296.0,
        gate_seconds: 10.0,
        ..CheckInputs::default()
    }
}

#[test]
fn a_client_or_a_non_host_does_nothing() {
    let mut s = State::default();
    s.check(&CheckInputs {
        over_byte: 1,
        kind: 4,
        ..host()
    });
    s.check(&CheckInputs {
        over_byte: 1,
        mode: 2,
        ..host()
    });
    assert_eq!(s, State::default());
}

#[test]
fn the_game_ending_starts_the_countdown_and_steps_it() {
    let mut s = State::default();
    let i = CheckInputs {
        over_byte: 1,
        ..host()
    };
    s.check(&i);
    assert_eq!(
        (s.over, s.left),
        (1, 89),
        "fistp(30 * 3) less this tick's step"
    );
    s.left = 1;
    s.check(&i);
    assert_eq!((s.left, s.ended), (0, 1));
}

#[test]
fn the_flag_clears_with_the_players_globals() {
    let mut s = State {
        over: 1,
        left: 7,
        ..State::default()
    };
    s.check(&host());
    assert_eq!((s.over, s.left), (0, 7));
}

#[test]
fn a_late_round_reads_the_other_byte() {
    let late = |held: bool, round_state: i16| {
        let mut s = State::default();
        s.check(&CheckInputs {
            late_flag: true,
            held,
            round_state,
            late_over_byte: 1,
            ..host()
        });
        s.over
    };
    assert_eq!(late(true, 0), 1, "held: +5");
    assert_eq!(late(false, 0), 0, "not held: +4");
    assert_eq!(late(false, 3), 1, "state 3 holds");
}

fn gated() -> State {
    State {
        gate_on: 1,
        gate_armed: 1,
        gate_slot: 1,
        ..State::default()
    }
}

#[test]
fn the_gate_counts_to_five_then_flips_the_slot() {
    let mut s = gated();
    let i = CheckInputs {
        gate_since: 0,
        time_ticks: 0,
        ..host()
    };
    for n in 1..5u16 {
        s.gate_step(&i);
        assert_eq!(s.gate_count, n);
    }
    s.gate_step(&i);
    assert_eq!(s.gate_slot, 0);
    assert_eq!((s.gate_on, s.gate_armed), (1, 0));
    s.gate_step(&i);
    assert_eq!(s.gate_count, 0, "disarmed resets");
}

#[test]
fn the_gate_resets_past_its_seconds_and_reads_a_negative_span_unsigned() {
    let at = |since: i32| {
        let mut s = State {
            gate_count: 3,
            ..gated()
        };
        s.gate_step(&CheckInputs {
            time_ticks: 100,
            gate_since: since,
            ..host()
        });
        s.gate_count
    };
    assert_eq!(
        at(100i32.wrapping_sub(300)),
        0,
        "300 ticks is 10 s: not under"
    );
    assert_eq!(at(101), 0, "-1 is 2^32 - 1 ticks");
    assert_eq!(at(99), 4);
}

fn fade_of(after: i32, faded: u8) -> (i32, u8) {
    let mut s = State {
        finished: 1,
        after,
        faded,
        ..State::default()
    };
    if s.fade(&FadeInputs {
        tick_length: 0.25,
        fade_at: 2.0,
    }) {
        s.fade_done();
    }
    (s.after, s.faded)
}

#[test]
fn not_finished_does_nothing() {
    let mut s = State {
        after: 20,
        ..State::default()
    };
    assert!(!s.fade(&FadeInputs {
        tick_length: 0.25,
        fade_at: 2.0
    }));
    assert_eq!(s.after, 20);
}

#[test]
fn the_after_game_countdown_falls_and_stops_at_zero() {
    assert_eq!(fade_of(20, 0), (19, 0), "4.75 s left: no fade");
    assert_eq!(fade_of(0, 0), (0, 0));
    assert_eq!(fade_of(-3, 0), (-3, 0));
}

#[test]
fn the_fade_runs_once_at_the_threshold() {
    assert_eq!(fade_of(10, 0), (9, 0), "2.25 s left is over 2 s: 9 * 0.25");
    assert_eq!(fade_of(9, 0), (8, 1), "2 s left: at the threshold");
    assert_eq!(fade_of(9, 1), (8, 1), "already faded");
    assert_eq!(fade_of(2, 0), (1, 1), "under the threshold");
}

#[test]
fn a_nan_tick_length_never_fades() {
    let mut s = State {
        finished: 1,
        after: 5,
        ..State::default()
    };
    assert!(!s.fade(&FadeInputs {
        tick_length: f32::NAN,
        fade_at: 2.0
    }));
}

#[test]
fn the_state_round_trips() {
    let s = State {
        over: 1,
        left: -3,
        ended: 1,
        gate_on: 1,
        gate_armed: 1,
        gate_slot: 1,
        gate_count: 4,
        finished: 1,
        faded: 1,
        after: 9,
    };
    let mut w = Writer::new();
    s.write(&mut w);
    let bytes = w.finish();
    assert_eq!(State::read(&mut Reader::new(&bytes)), Ok(s));
}

#[test]
fn the_last_rounds_end_finishes_the_game_once_with_its_countdown_unfaded() {
    let mut s = State { faded: 1, ..State::default() };
    s.finish_last(30, 2.5);
    assert_eq!((s.finished, s.after, s.faded), (1, 75, 0));
    // `fistp` rounds to nearest even: 30 * 0.075 = 2.25 -> 2, 30 * 0.25 = 7.5 -> 8.
    let mut s = State::default();
    s.finish_last(30, 0.075);
    assert_eq!(s.after, 2);
    let mut s = State::default();
    s.finish_last(30, 0.25);
    assert_eq!(s.after, 8);
    // A game already over keeps its countdown and its fade.
    let mut s = State { finished: 1, after: 9, faded: 1, ..State::default() };
    s.finish_last(30, 2.5);
    assert_eq!((s.after, s.faded), (9, 1));
    // The rate is a signed half-word.
    let mut s = State::default();
    s.finish_last(-2, 3.0);
    assert_eq!(s.after, -6);
}
