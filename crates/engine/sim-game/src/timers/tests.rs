use super::*;

/// `(left, repeats, period, a, b, value)` as a timer.
fn t(left: i16, repeats: u16, period: u16, a: i16, b: i16, value: u8) -> Timer {
    Timer {
        a,
        b,
        period,
        value,
        fired: 0,
        repeats,
        left: left as u16,
        ..Timer::default()
    }
}

fn state(timers: &[Timer]) -> State {
    State {
        timers: timers.to_vec(),
        ..State::default()
    }
}

fn bit(table: &[u32; PAIR_WORDS], n: usize) -> bool {
    table[n / 32] & (1 << (n % 32)) != 0
}

#[test]
fn timers_count_down_and_restart() {
    let mut s = state(&[
        t(5, 2, 9, 1, 2, 1),
        t(1, 3, 9, 1, 2, 1),
        t(0, 1, 9, 1, 2, 1),
        t(-4, 1, 9, 1, 2, 1),
    ]);
    assert!(s.step_all().is_empty());
    assert_eq!(s.timers[0].left, 4);
    assert_eq!((s.timers[1].left, s.timers[1].repeats), (9, 2), "restarted");
    assert_eq!(s.timers[2].left, 0, "stopped");
    assert_eq!(s.timers[3].left as i16, -4);
}

#[test]
fn the_last_repeat_fires_the_pair() {
    let mut s = state(&[t(3, 1, 9, 0, 0, 0), t(1, 1, 9, 2, 5, 1)]);
    assert_eq!(
        s.step_all(),
        [Notice {
            timer: 1,
            a: 2,
            b: 5
        }]
    );
    assert_eq!((s.timers[1].value, s.timers[1].fired), (0, 1));
    for table in [&s.pairs_a, &s.pairs_b] {
        assert!(bit(table, 2 * 16 + 5) && bit(table, 5 * 16 + 2));
    }
    assert_eq!(s.timers[1].repeats, 0);
}

#[test]
fn a_timer_already_at_its_value_fires_nothing() {
    let mut s = state(&[t(1, 1, 9, 2, 5, 0)]);
    assert!(s.step_all().is_empty());
    assert!(!bit(&s.pairs_a, 2 * 16 + 5));
    assert_eq!(s.timers[0].fired, 0);
}

#[test]
fn a_pair_off_the_table_notices_without_bits() {
    let mut s = state(&[t(1, 1, 9, 16, 5, 1)]);
    assert_eq!(
        s.step_all(),
        [Notice {
            timer: 0,
            a: 16,
            b: 5
        }]
    );
    assert_eq!((s.pairs_a, s.pairs_b), ([0; PAIR_WORDS], [0; PAIR_WORDS]));
}

#[test]
fn force_clears_the_first_table_and_value_one_clears_the_second() {
    let mut s = state(&[t(1, 1, 9, 1, 1, 0)]);
    s.pairs_a = [u32::MAX; PAIR_WORDS];
    s.pairs_b = [u32::MAX; PAIR_WORDS];
    assert_eq!(
        s.fire(0, 1, 1),
        Some(Notice {
            timer: 0,
            a: 1,
            b: 1
        })
    );
    assert!(!bit(&s.pairs_a, 17));
    assert!(
        !bit(&s.pairs_b, 17),
        "value 1 is not 0: the second table clears too"
    );
    assert_eq!(s.timers[0].value, 1);
}

#[test]
#[should_panic(expected = "outside the 16x16 table")]
fn a_negative_pair_is_a_named_panic() {
    state(&[t(1, 1, 9, -1, 5, 1)]).step_all();
}

#[test]
fn the_state_round_trips_and_refuses_too_many_timers() {
    let mut s = state(&[t(5, 2, 9, 1, 2, 1), t(1, 1, 9, 2, 5, 1)]);
    s.step_all();
    let mut w = Writer::new();
    s.write(&mut w);
    let bytes = w.finish();
    let mut r = Reader::new(&bytes);
    assert_eq!(State::read(&mut r), Ok(s));
    assert!(r.is_empty());
    let mut bad = bytes;
    bad[0] = MAX_TIMERS as u8 + 1;
    assert_eq!(
        State::read(&mut Reader::new(&bad)),
        Err(RestoreError::Corrupt {
            kind: kind::GAME,
            what: "timer count"
        })
    );
}
