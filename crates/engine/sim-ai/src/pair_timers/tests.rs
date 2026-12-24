use super::*;

fn set(words: &mut [u32; 8], index: usize) {
    words[index >> 5] |= 1 << (index & 31);
}

fn timer(a: i16, b: i16) -> Timer {
    Timer { a, b, period: 20, target: 2, ab: 1, ba: 0, repeats: 1, left: 5, ..Timer::default() }
}

fn state(timers: &[Timer]) -> State {
    State { timers: timers.to_vec(), ..State::default() }
}

#[test]
fn war_is_set_in_the_first_matrix_and_clear_in_the_second() {
    let mut s = State::default();
    set(&mut s.pairs_a, 2 * 16 + 5);
    assert!(game_team_is_traitor(&s, 1, 2, 5));
    assert!(!game_team_is_traitor(&s, 1, 5, 2), "the other way round is another bit");
    set(&mut s.pairs_b, 2 * 16 + 5);
    assert!(!game_team_is_traitor(&s, 1, 2, 5), "a peace bit ends it");
}

#[test]
fn war_needs_two_distinct_teams_in_range_in_mode_one() {
    let mut s = State::default();
    s.pairs_a = [u32::MAX; 8];
    assert!(game_team_is_traitor(&s, 1, 0, 15));
    assert!(!game_team_is_traitor(&s, 2, 0, 15), "mode 2");
    assert!(!game_team_is_traitor(&s, 1, 3, 3), "the same team");
    assert!(!game_team_is_traitor(&s, 1, -1, 3));
    assert!(!game_team_is_traitor(&s, 1, 3, -1));
    assert!(!game_team_is_traitor(&s, 1, 16, 3), "past the matrix");
    assert!(!game_team_is_traitor(&s, 1, 3, -2), "below it, which is not none");
}

#[test]
fn an_added_pair_is_set_up_and_fired_once() {
    let mut s = State::default();
    let n = game_allegiance_create(&mut s, 1, &Limits::RETAIL, 4, 7, 1, 2, 9, 30);
    assert_eq!(n, Some(AiNotice { timer: 0, a: 4, b: 7, value: 0, force: 0 }));
    let t = s.timers[0];
    assert_eq!((t.a, t.b, t.target, t.period, t.ba, t.ab), (4, 7, 9, 30, 1, 2));
    assert_eq!((t.repeats, t.left, t.value, t.fired), (0, 0, 0, 0), "fired with value 0, fired flag cleared again");
    assert!(bit(&s.pairs_a, 4 * 16 + 7) && bit(&s.pairs_a, 7 * 16 + 4), "the first matrix is marked both ways on a fire with force 0");
    assert!(bit(&s.pairs_b, 4 * 16 + 7), "the second matrix is marked for value 0");
}

#[test]
fn a_pair_that_is_there_is_found_either_way_round_and_reset() {
    let mut s = state(&[timer(1, 2), timer(3, 4)]);
    game_allegiance_create(&mut s, 1, &Limits::RETAIL, 4, 3, 0, 1, 5, 6);
    assert_eq!(s.timers.len(), 2);
    assert_eq!((s.timers[1].a, s.timers[1].b), (4, 3), "the pair is rewritten as it was given");
    assert_eq!((s.timers[1].target, s.timers[1].period, s.timers[1].repeats, s.timers[1].left), (5, 6, 0, 0));
    assert_eq!(s.timers[0], timer(1, 2));
}

/// Retail's limits with a table of `n` timers.
fn timers(n: usize) -> Limits {
    Limits { pair_timers: n, ..Limits::RETAIL }
}

#[test]
fn the_table_limit_is_a_value() {
    let mut s = state(&[timer(1, 2), timer(3, 4)]);
    assert_eq!(game_allegiance_create(&mut s, 1, &timers(2), 5, 6, 0, 0, 0, 0), None);
    assert_eq!(s.timers.len(), 2, "full at 2");
    assert!(game_allegiance_create(&mut s, 1, &timers(3), 5, 6, 0, 0, 0, 0).is_some());
    assert_eq!(s.timers.len(), 3);
}

#[test]
fn a_pair_is_not_added_outside_mode_one() {
    let mut s = State::default();
    assert_eq!(game_allegiance_create(&mut s, 2, &Limits::RETAIL, 1, 2, 0, 0, 0, 0), None);
    assert!(s.timers.is_empty());
}

#[test]
fn removing_fires_forced_and_moves_the_last_timer_in() {
    let mut s = state(&[timer(1, 2), timer(3, 4), timer(5, 6)]);
    s.timers[0].value = 0;
    let (gone, n) = game_allegiance_remove(&mut s, 1, 2, 1);
    assert!(gone);
    assert_eq!(n, Some(AiNotice { timer: 0, a: 1, b: 2, value: 1, force: 1 }), "the notice names the timer before it is replaced");
    assert_eq!(s.timers.iter().map(|t| (t.a, t.b)).collect::<Vec<_>>(), [(5, 6), (3, 4)]);
    assert!(!bit(&s.pairs_a, 0x12), "a forced fire clears the first matrix");
    assert!(!bit(&s.pairs_b, 0x12), "value 1 clears the second");
}

#[test]
fn removing_the_last_timer_moves_nothing() {
    let mut s = state(&[timer(1, 2), timer(3, 4)]);
    assert!(game_allegiance_remove(&mut s, 1, 3, 4).0);
    assert_eq!(s.timers, vec![timer(1, 2)]);
    assert_eq!(game_allegiance_remove(&mut s, 1, 9, 9), (false, None));
    assert_eq!(game_allegiance_remove(&mut s, 2, 1, 2), (false, None), "mode 2");
    assert_eq!(s.timers.len(), 1);
}

/// A timer flagged for the (a, b) way round, five ticks since its stamp at a rate of 30: the grace is
/// `round(30 * 0.2)` = 6 ticks.
fn raised() -> State {
    let mut t = timer(1, 2);
    t.stamp = 100;
    t.repeats = 0;
    state(&[t])
}

#[test]
fn a_raise_inside_the_grace_does_nothing() {
    let mut s = raised();
    assert_eq!(game_allegiance_incident(&mut s, 1, 106, 30, 1, 2, 0), (false, vec![]));
    assert_eq!(s.timers[0].stamp, 100);
    assert_eq!(s.timers[0].repeats, 0);
}

#[test]
fn a_raise_past_the_grace_counts_and_restarts_the_timer() {
    let mut s = raised();
    s.timers[0].target = 5;
    let (fired, n) = game_allegiance_incident(&mut s, 1, 107, 30, 1, 2, 1);
    assert!(!fired, "3 of 5");
    assert!(n.is_empty());
    let t = s.timers[0];
    assert_eq!((t.stamp, t.repeats, t.left), (107, 3, 20));
}

#[test]
fn reaching_the_target_fires_and_notices_twice() {
    let mut s = raised();
    s.timers[0].target = 3;
    let (fired, n) = game_allegiance_incident(&mut s, 1, 107, 30, 2, 1, 1);
    assert!(!fired, "(2, 1) is not flagged: the byte for that way round is clear");
    assert!(n.is_empty());
    s.timers[0].ba = 1;
    let (fired, n) = game_allegiance_incident(&mut s, 1, 107, 30, 2, 1, 1);
    assert!(fired);
    assert_eq!(
        n,
        [AiNotice { timer: 0, a: 1, b: 2, value: 1, force: 0 }, AiNotice { timer: 0, a: 1, b: 2, value: 1, force: 0 }],
        "the fire's own notice, then the one the raise adds"
    );
    assert_eq!(s.timers[0].value, 1);
}

#[test]
fn a_timer_already_at_value_one_notices_only_once() {
    let mut s = raised();
    s.timers[0].target = 3;
    s.timers[0].value = 1;
    let (fired, n) = game_allegiance_incident(&mut s, 1, 107, 30, 1, 2, 1);
    assert!(fired);
    assert_eq!(n.len(), 1, "1df9c0 does nothing at the same value");
}

#[test]
fn kinds_raise_by_one_three_and_minus_one() {
    for (kind, want) in [(0, 1), (1, 3), (2, 0xffff), (3, 0), (-1, 0)] {
        let mut s = raised();
        s.timers[0].target = -1;
        s.timers[0].repeats = 0;
        game_allegiance_incident(&mut s, 1, 107, 30, 1, 2, kind);
        assert_eq!(s.timers[0].repeats, want, "kind {kind}");
    }
}

#[test]
fn an_unset_target_or_period_is_left_alone() {
    let mut s = raised();
    s.timers[0].target = -1;
    s.timers[0].period = u16::MAX;
    s.timers[0].left = 9;
    assert!(!game_allegiance_incident(&mut s, 1, 107, 30, 1, 2, 0).0);
    assert_eq!(s.timers[0].left, 9, "a period of none leaves the ticks");
}

#[test]
fn the_first_flagged_timer_out_of_grace_is_raised() {
    let mut a = timer(1, 2);
    a.stamp = 105;
    let mut b = timer(1, 2);
    b.stamp = 0;
    let mut s = state(&[a, b]);
    game_allegiance_incident(&mut s, 1, 107, 30, 1, 2, 0);
    assert_eq!((s.timers[0].stamp, s.timers[1].stamp), (105, 107), "the first is still in its grace");
}

#[test]
fn the_grace_follows_the_rate() {
    let mut s = raised();
    s.timers[0].target = -1;
    assert!(!game_allegiance_incident(&mut s, 1, 102, 10, 1, 2, 0).0, "grace 2, 2 ticks: not past");
    assert_eq!(s.timers[0].stamp, 100);
    game_allegiance_incident(&mut s, 1, 103, 10, 1, 2, 0);
    assert_eq!(s.timers[0].stamp, 103, "3 ticks is past a grace of 2");
}

#[test]
fn a_restart_needs_repeats_and_a_period() {
    let mut t = timer(1, 2);
    t.left = 1;
    let mut s = state(&[t]);
    s.timers[0].repeats = 0;
    game_allegiance_provoke(&mut s, 1, 1, 2);
    assert_eq!(s.timers[0].left, 1, "no repeats");
    s.timers[0].repeats = 2;
    game_allegiance_provoke(&mut s, 1, 1, 2);
    assert_eq!(s.timers[0].left, 20);
    s.timers[0].left = 1;
    s.timers[0].period = u16::MAX;
    game_allegiance_provoke(&mut s, 1, 1, 2);
    assert_eq!(s.timers[0].left, 1, "a period of none");
    s.timers[0].period = 20;
    game_allegiance_provoke(&mut s, 1, 2, 1);
    assert_eq!(s.timers[0].left, 1, "the (b, a) byte is clear");
    game_allegiance_provoke(&mut s, 2, 1, 2);
    assert_eq!(s.timers[0].left, 1, "mode 2");
}

#[test]
fn only_the_first_flagged_timer_restarts() {
    let mut s = state(&[timer(1, 2), timer(1, 2)]);
    s.timers[0].left = 1;
    s.timers[1].left = 1;
    game_allegiance_provoke(&mut s, 1, 1, 2);
    assert_eq!((s.timers[0].left, s.timers[1].left), (20, 1));
}
