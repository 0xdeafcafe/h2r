use std::sync::Arc;

use sim_world::{StoreSet, World};

use super::*;
use crate::timers::Timer;
use crate::{Shared, lock};

/// A world holding a game store over `shared`.
fn world(shared: &Shared) -> World {
    let mut w = World::new(1);
    w.attach(Box::new(GameStore(Arc::clone(shared)))).expect("a world without one takes the game store");
    w
}

/// Runs `row` as a `World` row declaring the game store.
fn run(w: &mut World, name: &'static str, row: fn(&mut Access<'_>, &Tick), t: &Tick) {
    let mut a = Access::new(w, name, StoreSet::EMPTY, StoreSet::of(&[StoreId::Game]));
    row(&mut a, t);
}

fn tick(dt: f32) -> Tick {
    Tick { tick: 9, rate_hz: 4, dt }
}

fn fires_next_tick(a: i16, b: i16) -> Timer {
    Timer { a, b, period: 7, value: 1, fired: 0, repeats: 1, left: 1, ..Timer::default() }
}

#[test]
fn the_timed_block_row_steps_the_block_by_the_tick() {
    let shared = Shared::default();
    let mut w = world(&shared);
    {
        let mut g = lock(&shared);
        g.env.block = true;
        g.env.one = 1.0f32.to_bits();
        g.clock.rising = 1;
        g.clock.level = 0.9f32.to_bits();
    }
    run(&mut w, "time_clock_13c680", time_clock, &tick(0.25));
    let g = lock(&shared);
    assert_eq!(f32::from_bits(g.clock.level), 1.0, "the level clamps at the top");
    assert!(g.dirty.clock && !g.dirty.timers && !g.dirty.over);
    assert_eq!(g.time, crate::time::Clock { tick: 9, rate_hz: 4 });
}

#[test]
fn a_null_timed_block_is_left_alone() {
    let shared = Shared::default();
    let mut w = world(&shared);
    lock(&shared).clock.counting = 1;
    run(&mut w, "time_clock_13c680", time_clock, &tick(0.25));
    assert_eq!(lock(&shared).clock.counting, 1);
    assert!(!lock(&shared).dirty.clock);
}

/// Row 19's steps from the first timer to the last: the notices it asks for.
fn run_timers(w: &mut World, t: &Tick) -> Vec<crate::timers::Notice> {
    let mut a = Access::new(w, "state_4f55ec_update", StoreSet::EMPTY, StoreSet::of(&[StoreId::Game]));
    timers_begin(&mut a, t);
    let (mut next, mut heard) = (0, Vec::new());
    while let Some(notice) = timer_step(&mut a, &mut next) {
        heard.extend(notice);
    }
    heard
}

#[test]
fn the_timers_row_steps_each_timer_and_names_each_notice_in_order() {
    let shared = Shared::default();
    let mut w = world(&shared);
    lock(&shared).timers.timers = vec![fires_next_tick(1, 2), Timer::default(), fires_next_tick(3, 4)];
    let heard = run_timers(&mut w, &tick(0.25));
    assert_eq!(
        heard,
        [crate::timers::Notice { timer: 0, a: 1, b: 2 }, crate::timers::Notice { timer: 2, a: 3, b: 4 }]
    );
    assert!(lock(&shared).dirty.timers);
    assert_eq!(lock(&shared).time.tick, 9);
}

#[test]
fn the_timers_row_matches_step_all() {
    let shared = Shared::default();
    let mut w = world(&shared);
    let start = vec![fires_next_tick(1, 2), fires_next_tick(5, 6)];
    lock(&shared).timers.timers = start.clone();
    let mut reference = crate::timers::State { timers: start, ..Default::default() };
    let wanted = reference.step_all();
    let heard = run_timers(&mut w, &tick(0.25));
    assert_eq!(heard, wanted);
    assert_eq!(lock(&shared).timers, reference);
}

#[test]
fn the_check_row_follows_its_inputs_and_a_client_does_nothing() {
    let shared = Shared::default();
    let mut w = world(&shared);
    run(&mut w, "game_over_check", game_over_check, &tick(0.25));
    assert_eq!(lock(&shared).over, crate::over::State::default(), "no inputs: a client");
    assert!(!lock(&shared).dirty.over);
    lock(&shared).env.check = Some(CheckInputs {
        mode: 1,
        kind: 1,
        over_byte: 1,
        rate: 4,
        countdown_seconds: 3.0,
        ..CheckInputs::default()
    });
    run(&mut w, "game_over_check", game_over_check, &tick(0.25));
    let g = lock(&shared);
    assert_eq!((g.over.over, g.over.left), (1, 11), "fistp(4 * 3) less this tick's step");
    assert!(g.dirty.over);
}

#[test]
fn the_fade_row_says_when_the_end_fade_is_due_and_records_it_once_called() {
    let shared = Shared::default();
    let mut w = world(&shared);
    {
        let mut g = lock(&shared);
        g.over.finished = 1;
        g.over.after = 9;
        g.env.fade_at = 2.0;
    }
    let fade = |w: &mut World| {
        let mut a = Access::new(w, "script_globals_step", StoreSet::EMPTY, StoreSet::of(&[StoreId::Game]));
        game_over_fade(&mut a, &tick(0.25))
    };
    // 0.25 s a tick: 8 ticks left is 2 s, at the threshold.
    assert!(fade(&mut w), "the end fade is due");
    assert_eq!(lock(&shared).over.faded, 0, "until the body has made the call");
    let mut a = Access::new(&mut w, "script_globals_step", StoreSet::EMPTY, StoreSet::of(&[StoreId::Game]));
    end_fade_done(&mut a);
    {
        let g = lock(&shared);
        assert_eq!((g.over.faded, g.over.after), (1, 8), "the fade is recorded");
        assert!(g.dirty.over);
    }
    assert!(!fade(&mut w), "once faded, it only counts down");
    assert_eq!(lock(&shared).over.after, 7);
}

#[test]
fn a_game_that_is_not_over_does_nothing() {
    let shared = Shared::default();
    let mut w = world(&shared);
    let mut a = Access::new(&mut w, "script_globals_step", StoreSet::EMPTY, StoreSet::of(&[StoreId::Game]));
    assert!(!game_over_fade(&mut a, &tick(0.25)));
    assert!(!lock(&shared).dirty.any());
}

#[test]
#[should_panic(expected = "row timers_row writes store game it did not declare")]
fn a_row_without_the_game_store_declared_panics_by_name() {
    let shared = Shared::default();
    let mut w = world(&shared);
    let mut a = Access::new(&mut w, "timers_row", StoreSet::EMPTY, StoreSet::EMPTY);
    timers_begin(&mut a, &tick(0.25));
}

#[test]
fn the_clock_is_in_the_section_and_the_row_inputs_are_not() {
    let shared = Shared::default();
    let mut w = world(&shared);
    {
        let mut g = lock(&shared);
        g.env.one = 7;
        g.dirty.clock = true;
    }
    let base = w.save();
    lock(&shared).env.one = 8;
    lock(&shared).dirty.timers = true;
    assert_eq!(w.save(), base, "derived state is not saved");
    run(&mut w, "game_over_check", game_over_check, &tick(0.25));
    assert_ne!(w.save(), base, "the clock is");
}
