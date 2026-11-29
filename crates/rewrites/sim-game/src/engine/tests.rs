use super::*;

#[test]
fn the_state_round_trips_through_its_record() {
    let mut s = State {
        flags: 0x21,
        teams: 0b101,
        object: 7,
        state: 2,
        round: -3,
        played: 99,
        countdown: 4,
        next: 3,
        ended: 1,
        index: 5,
        quiet: 1,
        ..State::default()
    };
    s.units[3] = 0x1234_0003;
    s.scores[2] = -4;
    let mut w = Writer::new();
    s.write(&mut w);
    let bytes = w.finish();
    assert_eq!(State::read(&mut Reader::new(&bytes)), Ok(s));
}

#[test]
fn a_team_plays_when_the_game_has_an_engine_and_teams_and_the_mask_names_it() {
    let s = State { teams: 0b101, scores: [10, 11, 12, 13, 14, 15, 16, 17], ..State::default() };
    let on = Env { engine: 1, teams_on: true, ..Env::default() };
    assert_eq!([0, 1, 2, 8, -1].map(|t| s.team_present(&on, t)), [true, false, true, false, false]);
    assert_eq!([0, 1, 2].map(|t| s.team_score(&on, t)), [10, -1, 12]);
    assert!(!s.team_present(&Env { engine: 0, ..on }, 0));
    assert!(!s.team_present(&Env { teams_on: false, ..on }, 0));
    assert_eq!(s.team_score(&Env { engine: 0, ..on }, 0), -1);
    assert_eq!(s.teams_present(&on)[..3], [true, false, true]);
    assert_eq!(s.team_scores(&on)[..3], [10, -1, 12]);
}

#[test]
fn the_results_show_when_up_and_not_held() {
    assert!(Env { show: true, ..Env::default() }.shown());
    assert!(!Env { show: true, held: true, ..Env::default() }.shown());
    assert!(!Env::default().shown());
}
