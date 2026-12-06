use super::*;

/// A quarter-second tick, three rows, row 2 lasting 0.5 + 0.25 s.
fn inputs() -> Inputs {
    let mut rows = [(0, 0); SLOTS];
    rows[0] = (0.25f32.to_bits(), 0.5f32.to_bits());
    Inputs {
        tick_length: 0.25f32.to_bits(),
        one: 1.0f32.to_bits(),
        row_count: 3,
        rows,
    }
}

#[test]
fn idle_does_nothing() {
    let mut s = State::default();
    s.step(&inputs());
    assert_eq!(s, State::default());
}

#[test]
fn the_countdown_runs_out_to_zero() {
    let mut s = State {
        counting: 1,
        countdown: 0.4f32.to_bits(),
        ..State::default()
    };
    s.step(&inputs());
    assert_eq!((s.counting, f32::from_bits(s.countdown)), (1, 0.4 - 0.25));
    s.step(&inputs());
    assert_eq!((s.counting, s.countdown), (0, 0));
}

#[test]
fn the_level_ramps_and_clamps() {
    let mut s = State {
        rising: 1,
        level: 0.9f32.to_bits(),
        ..State::default()
    };
    s.step(&inputs());
    assert_eq!(f32::from_bits(s.level), 1.0);
    s.rising = 0;
    s.level = 0.3f32.to_bits();
    s.step(&inputs());
    assert_eq!(f32::from_bits(s.level), 0.3 - 0.25);
    s.step(&inputs());
    assert_eq!(s.level, 0);
}

#[test]
fn a_slot_expires_at_its_rows_length() {
    // Slot 0 on row 2 at tick 1 (its row's words are rows[0]); slot 1
    // past the rows; slot 2 free.
    let mut s = State::default();
    s.slots[0] = Slot { row: 2, ticks: 1 };
    s.slots[1] = Slot { row: 3, ticks: 9 };
    s.step(&inputs());
    assert_eq!(s.slots[0].ticks, 2, "0.5 s is under 0.75 s");
    assert_eq!(s.slots[1], Slot { row: 3, ticks: 9 }, "no row 3");
    assert_eq!(s.slots[2], Slot::default());
    s.step(&inputs());
    assert_eq!(
        s.slots[0],
        Slot {
            row: 0xffff,
            ticks: 0xffff
        },
        "0.75 s"
    );
}

#[test]
fn a_nan_tick_length_keeps_the_countdown_and_the_slots() {
    let mut s = State {
        counting: 1,
        countdown: 1.0f32.to_bits(),
        ..State::default()
    };
    s.slots[0] = Slot { row: 0, ticks: 0 };
    let i = Inputs {
        tick_length: f32::NAN.to_bits(),
        ..inputs()
    };
    s.step(&i);
    assert_eq!(s.counting, 1, "unordered keeps counting");
    assert_eq!(s.slots[0].row, 0, "unordered keeps the slot");
}

#[test]
fn the_state_round_trips() {
    let mut s = State {
        level: 7,
        rising: 1,
        counting: 1,
        countdown: 9,
        ..State::default()
    };
    s.slots[1] = Slot { row: 2, ticks: 5 };
    let mut w = Writer::new();
    s.write(&mut w);
    let bytes = w.finish();
    assert_eq!(State::read(&mut Reader::new(&bytes)), Ok(s));
}
