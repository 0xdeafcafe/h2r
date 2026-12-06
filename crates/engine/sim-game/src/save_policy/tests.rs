use super::*;

/// 30 ticks a second, a check every half second, a lapse at 10 seconds, saves
/// 5 seconds apart, at tick 1000.
fn inputs() -> Inputs {
    Inputs {
        now: 1000,
        rate: 30,
        tick_length: 1.0 / 30.0,
        check_seconds: 0.5,
        lapse_seconds: 10.0,
        apart_seconds: 5.0,
    }
}

fn request(kind: i32) -> State {
    State {
        kind,
        since: 1000,
        ..State::default()
    }
}

#[test]
fn the_record_round_trips() {
    let s = State {
        kind: 2,
        wait: 15,
        since: 900,
        safe: 2,
        blocker: 77,
        last_save: 400,
    };
    let mut w = Writer::new();
    s.write(&mut w);
    let bytes = w.finish();
    let mut r = Reader::new(&bytes);
    assert_eq!(State::read(&mut r), Ok(s));
    assert_eq!(r.end(0), Ok(()));
}

#[test]
fn no_request_does_nothing() {
    let mut s = request(0);
    assert_eq!(s.begin(false, false, &inputs()), Begin::Done);
    assert_eq!(s, request(0));
    assert!(!s.needs_over(false));
}

#[test]
fn a_load_time_request_saves_unless_the_game_is_over() {
    let mut s = request(4);
    assert!(s.needs_over(true));
    assert_eq!(s.begin(true, false, &inputs()), Begin::LoadTimeSave);
    assert_eq!(s.kind, 0);
    let mut s = request(4);
    assert_eq!(s.begin(true, true, &inputs()), Begin::Done);
    assert_eq!(s.kind, 0);
    let mut s = request(1);
    assert_eq!(s.begin(true, false, &inputs()), Begin::Done);
    assert_eq!(s.kind, 1, "a loading world leaves other requests");
}

#[test]
fn three_safe_checks_save_and_stamp() {
    let mut s = request(1);
    s.safe = 2;
    assert_eq!(s.begin(false, false, &inputs()), Begin::Check);
    assert!(!s.start_check(&inputs()));
    assert_eq!(s.blocker, u32::MAX);
    assert!(s.finish_check(true, &inputs()));
    assert_eq!((s.safe, s.wait), (3, 15));
    s.take();
    s.saved(&inputs());
    assert_eq!((s.kind, s.last_save), (0, 1000));
}

#[test]
fn an_unsafe_check_resets_the_run_and_waits() {
    let mut s = request(1);
    s.safe = 2;
    assert_eq!(s.begin(false, false, &inputs()), Begin::Check);
    assert!(!s.finish_check(false, &inputs()));
    assert_eq!((s.safe, s.wait, s.kind), (0, 15, 1));
}

#[test]
fn a_waiting_request_lapses_after_its_seconds() {
    let mut s = State {
        wait: 4,
        since: 700,
        ..request(1)
    };
    assert_eq!(s.begin(false, false, &inputs()), Begin::Done);
    assert_eq!((s.wait, s.kind), (3, 0));
    let mut s = State {
        wait: 4,
        since: 700,
        ..request(2)
    };
    assert_eq!(s.begin(false, false, &inputs()), Begin::Done);
    assert_eq!((s.wait, s.kind), (3, 2), "kind 2 never lapses here");
}

#[test]
fn a_request_of_three_saves_now_unless_the_game_is_over() {
    let mut s = request(3);
    assert_eq!(s.begin(false, false, &inputs()), Begin::Save);
    assert_eq!(s.kind, 3, "the save spends it");
    let mut s = State {
        since: 700,
        ..request(3)
    };
    assert_eq!(s.begin(false, true, &inputs()), Begin::Done);
    assert_eq!(s.kind, 0);
}

#[test]
fn a_recent_save_is_too_soon() {
    let mut s = request(1);
    s.last_save = 900;
    assert!(
        s.start_check(&inputs()),
        "100 ticks after a save, 150 needed"
    );
    s.last_save = 850;
    assert!(s.too_soon(&inputs()), "at the 150th tick still too soon");
    s.last_save = 849;
    assert!(!s.too_soon(&inputs()));
    s.last_save = u32::MAX;
    assert!(!s.too_soon(&inputs()), "never saved");
}

#[test]
fn an_actor_names_itself_as_the_blocker() {
    let mut s = request(1);
    assert!(!s.start_check(&inputs()));
    s.blocked_by(77);
    assert_eq!(s.blocker, 77);
}
