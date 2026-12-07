use super::*;
use crate::bake_dirty::{NoAreas, Reach};

/// A runner whose runs end when the test says.
#[derive(Default)]
struct Fake {
    next: u64,
    started: Vec<Piece>,
    cancelled: Vec<u64>,
    state: std::collections::BTreeMap<u64, RunState>,
    refuse: Option<String>,
}

impl Runner for Fake {
    fn start(&mut self, piece: &Piece) -> Result<u64, String> {
        if let Some(e) = &self.refuse {
            return Err(e.clone());
        }
        self.next += 1;
        self.started.push(piece.clone());
        self.state.insert(self.next, RunState::Running { percent: 10 });
        Ok(self.next)
    }

    fn poll(&mut self, run: u64) -> RunState {
        self.state.get(&run).cloned().unwrap_or(RunState::Stopped)
    }

    fn cancel(&mut self, run: u64) {
        self.cancelled.push(run);
        self.state.insert(run, RunState::Stopped);
    }
}

fn geometry(bsp: u16) -> Edit {
    Edit { cause: Cause::Geometry, reach: Reach::Bsp(bsp) }
}

fn sun() -> Edit {
    Edit { cause: Cause::Sky("sky[0] s".into()), reach: Reach::Map }
}

fn sched(bsps: u16) -> Scheduler {
    Scheduler::new(Config::default(), 0..bsps)
}

#[test]
fn nothing_is_baked_until_edits_settle() {
    let (mut s, mut r) = (sched(2), Fake::default());
    s.edited(&[sun()], 1_000);
    s.tick(1_500, &mut r, &NoAreas, None);
    assert!(r.started.is_empty());
    assert_eq!(s.phase(1_500), Phase::Settling { at_ms: 3_000 });
    s.edited(&[sun()], 2_900);
    s.tick(3_100, &mut r, &NoAreas, None);
    assert!(r.started.is_empty(), "the second edit moved the start");
    s.tick(4_900, &mut r, &NoAreas, None);
    assert_eq!(r.started, vec![Piece::Bsp(0)]);
}

#[test]
fn pieces_run_one_at_a_time_and_the_active_bsp_goes_first() {
    let (mut s, mut r) = (sched(3), Fake::default());
    s.edited(&[sun()], 0);
    s.tick(5_000, &mut r, &NoAreas, Some(2));
    assert_eq!(r.started, vec![Piece::Bsp(2)]);
    s.tick(5_100, &mut r, &NoAreas, Some(2));
    assert_eq!(r.started.len(), 1, "one GPU bake at a time");
    r.state.insert(1, RunState::Done { seconds: 4.0 });
    s.tick(6_000, &mut r, &NoAreas, Some(2));
    assert_eq!(s.take_applied(), vec![Piece::Bsp(2)]);
    assert_eq!(r.started, vec![Piece::Bsp(2), Piece::Bsp(0)], "the next piece starts when one ends");
    assert!(s.take_applied().is_empty());
}

#[test]
fn an_edit_to_the_baking_bsp_cancels_and_restarts_it() {
    let (mut s, mut r) = (sched(2), Fake::default());
    s.edited(&[geometry(0)], 0);
    s.tick(3_000, &mut r, &NoAreas, None);
    assert_eq!(r.started, vec![Piece::Bsp(0)]);
    s.edited(&[geometry(0)], 4_000);
    s.tick(4_100, &mut r, &NoAreas, None);
    assert_eq!(r.cancelled, vec![1]);
    assert_eq!(s.phase(4_100), Phase::Settling { at_ms: 6_000 });
    s.tick(6_100, &mut r, &NoAreas, None);
    assert_eq!(r.started, vec![Piece::Bsp(0), Piece::Bsp(0)]);
    assert!(s.take_applied().is_empty());
}

#[test]
fn an_edit_to_another_bsp_lets_the_bake_finish() {
    let (mut s, mut r) = (sched(2), Fake::default());
    s.edited(&[geometry(0)], 0);
    s.tick(3_000, &mut r, &NoAreas, None);
    s.edited(&[geometry(1)], 3_500);
    s.tick(3_600, &mut r, &NoAreas, None);
    assert!(r.cancelled.is_empty());
    r.state.insert(1, RunState::Done { seconds: 3.0 });
    s.tick(4_000, &mut r, &NoAreas, None);
    assert_eq!(s.take_applied(), vec![Piece::Bsp(0)]);
    s.tick(5_600, &mut r, &NoAreas, None);
    assert_eq!(r.started.last(), Some(&Piece::Bsp(1)));
}

#[test]
fn a_level_edited_while_a_bake_ended_stays_dirty() {
    let (mut s, mut r) = (sched(1), Fake::default());
    s.edited(&[geometry(0)], 0);
    s.tick(3_000, &mut r, &NoAreas, None);
    s.edited(&[geometry(0)], 3_100);
    r.state.insert(1, RunState::Done { seconds: 3.0 });
    s.tick(3_200, &mut r, &NoAreas, None);
    assert!(!s.dirty().is_clean(), "the result predates the edit");
}

#[test]
fn a_big_level_bakes_on_save() {
    let mut s = sched(60);
    let mut r = Fake::default();
    assert_eq!(s.mode(), Mode::OnSave, "60 BSPs at 6 s is over 240 s");
    s.edited(&[geometry(3)], 0);
    s.tick(60_000, &mut r, &NoAreas, None);
    assert!(r.started.is_empty());
    assert_eq!(s.phase(60_000), Phase::WaitingForSave);
    assert_eq!(s.status(60_000, &NoAreas, None).words(), "Lighting out of date \u{b7} updates when you save");
    s.save();
    s.tick(60_100, &mut r, &NoAreas, None);
    assert_eq!(r.started, vec![Piece::Bsp(3)]);
}

#[test]
fn a_measured_bake_moves_the_threshold() {
    let mut s = sched(10);
    assert_eq!(s.mode(), Mode::Background);
    let mut r = Fake::default();
    s.edited(&[geometry(0)], 0);
    s.tick(3_000, &mut r, &NoAreas, None);
    r.state.insert(1, RunState::Done { seconds: 40.0 });
    s.tick(3_100, &mut r, &NoAreas, None);
    assert_eq!(s.mode(), Mode::OnSave, "10 BSPs at 40 s");
    s.pin_mode(Some(Mode::Background));
    assert_eq!(s.mode(), Mode::Background);
}

#[test]
fn a_failed_bake_waits_for_the_next_edit() {
    let (mut s, mut r) = (sched(1), Fake::default());
    s.edited(&[geometry(0)], 0);
    s.tick(3_000, &mut r, &NoAreas, None);
    r.state.insert(1, RunState::Failed("no GPU".into()));
    s.tick(3_100, &mut r, &NoAreas, None);
    assert_eq!(s.phase(3_100), Phase::Failed("no GPU".into()));
    s.tick(9_000, &mut r, &NoAreas, None);
    assert_eq!(r.started.len(), 1, "no retry loop");
    s.edited(&[geometry(0)], 10_000);
    s.tick(13_000, &mut r, &NoAreas, None);
    assert_eq!(r.started.len(), 2);
}

#[test]
fn a_start_the_runner_refuses_is_a_failure() {
    let (mut s, mut r) = (sched(1), Fake { refuse: Some("another bake runs".into()), ..Fake::default() });
    s.edited(&[geometry(0)], 0);
    s.tick(3_000, &mut r, &NoAreas, None);
    assert_eq!(s.phase(3_000), Phase::Failed("another bake runs".into()));
}

#[test]
fn the_foot_line_says_what_is_left_in_the_editors_words() {
    let (mut s, mut r) = (sched(1), Fake::default());
    assert_eq!(s.status(0, &NoAreas, None).words(), "Lighting up to date");
    let area = |a: u32| Edit { cause: Cause::Light("lamp".into()), reach: Reach::Areas { bsp: 0, areas: BTreeSet::from([a]) } };
    s.edited(&[area(1), area(2), area(3)], 0);
    assert_eq!(s.status(10, &NoAreas, None).words(), "Lighting out of date \u{b7} updates when you stop editing");
    s.tick(3_000, &mut r, &NoAreas, None);
    // NoAreas cannot name the pages, so the baker takes the BSP.
    assert_eq!(r.started, vec![Piece::Bsp(0)]);
    assert_eq!(s.status(3_000, &NoAreas, None).words(), "Updating lighting for 3 areas\u{2026}");
    r.state.insert(1, RunState::Running { percent: 40 });
    s.tick(3_100, &mut r, &NoAreas, None);
    assert_eq!(s.status(3_100, &NoAreas, None).words(), "Updating lighting for 3 areas\u{2026} 40%");
    r.state.insert(1, RunState::Done { seconds: 2.0 });
    s.tick(3_200, &mut r, &NoAreas, None);
    assert_eq!(s.status(3_200, &NoAreas, None).words(), "Lighting up to date");
    let first = Edit { cause: Cause::FirstBake, reach: Reach::Map };
    s.edited(&[first], 4_000);
    s.tick(7_000, &mut r, &NoAreas, None);
    assert_eq!(s.status(7_000, &NoAreas, None).words(), "Lighting the level for the first time\u{2026}");
}

#[test]
fn the_status_json_carries_the_queue_and_the_running_piece() {
    let (mut s, mut r) = (sched(2), Fake::default());
    s.edited(&[sun()], 0);
    s.tick(3_000, &mut r, &NoAreas, None);
    let j = s.status(3_500, &NoAreas, None).json();
    assert_eq!(j["phase"], "baking");
    assert_eq!(j["mode"], "background");
    assert_eq!(j["running"]["piece"]["bsp"], 0);
    assert_eq!(j["queue"].as_array().unwrap().len(), 2);
    assert_eq!(j["dirty"]["bsps"], serde_json::json!([0, 1]));
}

#[test]
fn a_cancelled_bake_is_not_started_again_by_ticks_or_edits() {
    let (mut s, mut r) = (sched(2), Fake::default());
    s.edited(&[sun()], 0);
    s.tick(5_000, &mut r, &NoAreas, None);
    assert_eq!(r.started.len(), 1);
    // The user stops the running bake from outside.
    r.state.insert(1, RunState::Stopped);
    for t in 1..50 {
        s.tick(5_000 + t * 100, &mut r, &NoAreas, None);
    }
    s.edited(&[geometry(1)], 20_000);
    for t in 0..50 {
        s.tick(30_000 + t * 100, &mut r, &NoAreas, None);
    }
    assert_eq!(r.started.len(), 1, "nothing restarted");
    assert!(s.held());
    // Asking for a bake again lets it go on.
    s.resume();
    s.tick(40_000, &mut r, &NoAreas, None);
    assert_eq!(r.started.len(), 2);
}
