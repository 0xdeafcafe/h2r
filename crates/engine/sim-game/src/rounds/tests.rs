use super::*;
use crate::inputs::Inputs;

fn game(env: Option<Env>, finished: u8) -> GameState {
    let mut g = GameState { inputs: Inputs { engine: env, ..Inputs::default() }, ..GameState::default() };
    g.over.finished = finished;
    g
}

#[test]
fn the_plan_follows_the_engine_the_machine_and_the_game_over_flag() {
    let host = Env { engine: 1, ..Env::default() };
    assert_eq!(plan(&game(None, 0)), Plan::Idle);
    assert_eq!(plan(&game(Some(Env::default()), 0)), Plan::Idle);
    assert_eq!(plan(&game(Some(Env { client: true, ..host }), 1)), Plan::Idle);
    assert_eq!(plan(&game(Some(host), 0)), Plan::Round);
    assert_eq!(plan(&game(Some(host), 1)), Plan::Over);
}

#[test]
fn the_countdown_falls_for_states_two_and_three_only() {
    let mut s = State { state: 1, countdown: 5, ..State::default() };
    assert_eq!(s.count_down(), Round::Tick);
    assert_eq!(s.countdown, 5);
    s.state = 2;
    assert_eq!(s.count_down(), Round::Tick);
    assert_eq!(s.countdown, 4);
}

#[test]
fn state_three_changes_with_the_ranked_mark_state_two_changes_or_ends_the_last_round() {
    let mut s = State { state: 3, countdown: 1, ..State::default() };
    assert_eq!(s.count_down(), Round::Change { edx: 1, or: true });
    s.mark_ranked();
    assert_eq!(s.flags, 0x20);
    let mut s = State { state: 2, countdown: 1, round: 0x1e, ..State::default() };
    assert_eq!(s.count_down(), Round::Change { edx: 3, or: false });
    let mut s = State { state: 2, countdown: 0, round: 0x1f, ..State::default() };
    assert_eq!(s.count_down(), Round::Last, "a countdown that wraps below zero is over");
    assert_eq!(s.countdown, u32::MAX);
}

#[test]
fn a_change_is_the_next_state_against_the_sign_extended_state() {
    let mut s = State { state: -1, next: u32::MAX, ..State::default() };
    assert_eq!(s.change(), Change::None);
    s.next = 3;
    assert_eq!(s.change(), Change::To(3));
    s.settle();
    assert_eq!(s.state, 3);
    assert_eq!(s.change(), Change::None);
}

#[test]
fn the_arms_set_the_countdown_from_the_games_rate() {
    let e = Env { rate: 30, show: true, now: 77, ..Env::default() };
    let mut s = State { round: 2, ..State::default() };
    s.next_round();
    s.one_second(&e);
    assert_eq!((s.round, s.countdown), (3, 30));
    s.five_seconds(&e);
    assert_eq!((s.countdown, s.quiet), (150, 1));
    let mut s = State::default();
    s.five_seconds(&Env { client: true, ..e });
    assert_eq!(s.quiet, 0);
    s.began(&e);
    assert_eq!(s.played, 77);
}

#[test]
fn banking_hands_over_each_teams_word_and_clears_it_until_the_game_is_over() {
    let mut s = State { scores: [0, 5, 0, -3, 0, 0, 0, 9], ..State::default() };
    assert_eq!(s.bank_scores(false), [0, 5, 0, -3, 0, 0, 0, 9]);
    assert_eq!(s.scores, [0; Limits::RETAIL.teams]);
    assert_eq!(s.bank_scores(false), [0; Limits::RETAIL.teams], "nothing left to hand over");
    let mut s = State { scores: [0, 5, 0, -3, 0, 0, 0, 9], ..State::default() };
    assert_eq!(s.bank_scores(true), [0, 5, 0, -3, 0, 0, 0, 9]);
    assert_eq!(s.scores, [0, 5, 0, -3, 0, 0, 0, 9], "the words stay once the game is over");
}

#[test]
fn a_client_does_not_move_the_round() {
    // `0x15fe50` leaves `G+0xc04` alone on a client.
    let mut s = State { next: 3, ..State::default() };
    s.set_next(&Env { client: true, ..Env::default() }, 1);
    assert_eq!(s.next, 3);
    s.set_next(&Env::default(), 1);
    assert_eq!(s.next, 1);
}
