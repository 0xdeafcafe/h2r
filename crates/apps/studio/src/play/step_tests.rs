use std::time::{Duration, Instant};

use serde_json::json;

use super::*;

/// The own game held at rest in Edit, with a build that can step it.
fn at_rest() -> Facts {
    Facts { paired: true, own: true, mounts: true, rest_step: true, unmounted: true, ..Facts::default() }
}

fn pending(now: Instant, ticks: u32) -> Pending {
    Pending {
        ticks,
        game: Some("unix:/tmp/own.sock".into()),
        map: Some("ascension".into()),
        sent: now,
        left: None,
        reading: false,
        last_read: None,
    }
}

/// Edit at rest steps through the gate, not `session.step`, and needs no
/// `session.pause` first.
#[test]
fn edit_at_rest_steps_the_unmounted_simulation() {
    assert_eq!(route(at_rest(), 1), Route::Rest);
    assert_eq!(route(at_rest(), MAX_STEP), Route::Rest);
    // Paused in place after Play is unmounted too.
    let paused_in_place = Facts { session_paused: false, ..at_rest() };
    assert_eq!(route(paused_in_place, 30), Route::Rest);
    // Even with session.step missing from the build.
    let no_session_step = Facts { session_step: Some("the game does not offer session.step"), ..at_rest() };
    assert_eq!(route(no_session_step, 5), Route::Rest);
}

#[test]
fn ticks_are_one_to_six_hundred() {
    assert!(route(at_rest(), 0).refusal().unwrap().contains("between 1 and 600"));
    assert!(route(at_rest(), MAX_STEP + 1).refusal().is_some());
    let paused = Facts { paired: true, session_paused: true, ..Facts::default() };
    assert!(route(paused, 601).refusal().is_some(), "the bound holds for session.step too");
}

/// A game Studio did not start is never stepped through the gate, held
/// or not: only its own `session.pause` and `session.step`.
#[test]
fn an_unrelated_game_is_never_stepped_at_rest() {
    let other = Facts { own: false, ..at_rest() };
    assert_eq!(route(other, 1), Route::Refused("pause the game before stepping"));
    let other_paused = Facts { own: false, session_paused: true, ..at_rest() };
    assert_eq!(route(other_paused, 1), Route::Session);
    let unpaired = Facts { paired: false, ..at_rest() };
    assert_eq!(route(unpaired, 1), Route::Refused("pair with a game first"));
}

#[test]
fn a_build_without_the_gate_step_says_so() {
    let old = Facts { rest_step: false, ..at_rest() };
    assert!(route(old, 1).refusal().unwrap().contains("cinematic.step"));
    let no_mount = Facts { mounts: false, unmounted: false, session_paused: true, ..at_rest() };
    assert_eq!(route(no_mount, 1), Route::Session, "a game without sim.mount pauses with session.pause");
}

#[test]
fn a_running_game_or_a_running_step_refuses() {
    let playing = Facts { unmounted: false, ..at_rest() };
    assert_eq!(route(playing, 1), Route::Refused("pause the game before stepping"));
    let busy = Facts { busy: true, ..at_rest() };
    assert_eq!(route(busy, 1), Route::Refused("a step is still running"));
    let unmounting = Facts { unmounted: false, unmounting: true, ..at_rest() };
    assert_eq!(route(unmounting, 1), Route::Refused("the game is still pausing"));
}

/// The step ends when the game says no tick is left, and reports the
/// ticks it ran.
#[test]
fn a_step_ends_after_its_ticks_ran() {
    let now = Instant::now();
    let mut s = RestStep { pending: Some(pending(now, 90)), ..RestStep::default() };
    assert_eq!(s.heard(Said { left: 90, held: true }, now), None);
    assert_eq!(s.status()["left"], 90);
    assert_eq!(s.heard(Said { left: 30, held: true }, now), None);
    assert_eq!(s.heard(Said { left: 0, held: true }, now), Some(90));
    assert!(s.pending.is_none());
    assert_eq!(s.last, Some(90));
    assert_eq!(s.status(), json!({"running": false, "ticks": null, "left": null, "last": 90, "failed": null}));
    assert_eq!(s.heard(Said { left: 0, held: true }, now), None, "nothing pending");
}

#[test]
fn the_game_answer_is_read() {
    let v = json!({"tick": 0, "left": 12, "running": true, "held": true});
    assert_eq!(said(&v), Ok(Said { left: 12, held: true }));
    assert!(said(&json!({"mounted": false})).is_err());
}

/// A running step is read every 100 ms, one read at a time.
#[test]
fn a_running_step_is_read_until_it_ends() {
    let now = Instant::now();
    let g = Some("unix:/tmp/own.sock");
    let m = Some("ascension");
    let mut p = pending(now, 1);
    assert_eq!(pump(&p, g, m, now), Pump::Read);
    p.reading = true;
    assert_eq!(pump(&p, g, m, now), Pump::Wait);
    p.reading = false;
    p.last_read = Some(now);
    assert_eq!(pump(&p, g, m, now + Duration::from_millis(50)), Pump::Wait);
    assert_eq!(pump(&p, g, m, now + Duration::from_millis(150)), Pump::Read);
}

/// A map change or another game ends the step; so does its deadline.
#[test]
fn a_step_is_dropped_on_a_map_change_or_in_time() {
    let now = Instant::now();
    let p = pending(now, 1);
    assert_eq!(pump(&p, Some("unix:/tmp/own.sock"), Some("lockout"), now), Pump::Moved);
    assert_eq!(pump(&p, Some("unix:/tmp/other.sock"), Some("ascension"), now), Pump::Moved);
    assert_eq!(pump(&p, None, None, now), Pump::Moved);
    assert_eq!(pump(&p, Some("unix:/tmp/own.sock"), Some("ascension"), now + deadline(1) + Duration::from_millis(1)), Pump::TimedOut);
    assert_eq!(deadline(600), Duration::from_secs(125));
}

#[test]
fn a_failed_step_is_reported_once_dropped() {
    let now = Instant::now();
    let mut s = RestStep { pending: Some(pending(now, 4)), last: Some(1), ..RestStep::default() };
    assert!(s.fail("the game changed map before the step ended").is_some());
    assert_eq!(s.status()["running"], false);
    assert_eq!(s.status()["failed"], "the game changed map before the step ended");
    assert_eq!(s.status()["last"], 1, "the last finished step stays");
}
