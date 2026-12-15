//! The seek's choices and calls, over an invented game that keeps its
//! snapshots and its cutscene position as the real one does.

use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use super::*;

fn cps(ticks: &[u32]) -> Vec<Checkpoint> {
    ticks.iter().map(|t| Checkpoint { tick: *t, state: format!("s{t}") }).collect()
}

#[test]
fn the_plan_takes_the_nearest_start_at_or_before_the_target() {
    let have = [0, 150, 300];
    // Forward from where the machine is: no load.
    let p = plan(Some(200), 260, &have);
    assert_eq!((p.origin, p.from, p.run), (Origin::Here, 200, 60));
    // A checkpoint nearer the target than the machine.
    let p = plan(Some(10), 320, &have);
    assert_eq!((p.origin, p.from, p.run), (Origin::Checkpoint(2), 300, 20));
    // Back: the checkpoint at or before.
    let p = plan(Some(320), 200, &have);
    assert_eq!((p.origin, p.from, p.run), (Origin::Checkpoint(1), 150, 50));
    let p = plan(Some(320), 100, &have);
    assert_eq!((p.origin, p.from, p.run), (Origin::Checkpoint(0), 0, 100));
    // A tie keeps the machine: no load for the same tick.
    let p = plan(Some(150), 160, &have);
    assert_eq!((p.origin, p.from, p.run), (Origin::Here, 150, 10));
    let p = plan(Some(150), 150, &have);
    assert_eq!((p.origin, p.run), (Origin::Here, 0));
    // A machine whose place is not known loads.
    let p = plan(None, 160, &have);
    assert_eq!((p.origin, p.from, p.run), (Origin::Checkpoint(1), 150, 10));
    // Nothing held but the start.
    let p = plan(None, 90, &[0]);
    assert_eq!((p.origin, p.from, p.run), (Origin::Checkpoint(0), 0, 90));
}

#[test]
fn a_run_leaves_a_checkpoint_at_each_interval_it_lacks() {
    assert_eq!(stops(0, 400, &[0], 150), [150, 300]);
    assert_eq!(stops(150, 450, &[0, 150], 150), [300, 450]);
    assert_eq!(stops(0, 400, &[0, 150], 150), [300]);
    assert_eq!(stops(10, 149, &[0], 150), Vec::<u32>::new());
    assert_eq!(stops(300, 300, &[], 150), Vec::<u32>::new());
    assert_eq!(stops(0, 100, &[], 0), Vec::<u32>::new());
}

#[test]
fn eviction_keeps_the_start_and_spreads_the_rest() {
    let mut held = cps(&[0, 150, 300, 330, 600]);
    let gone = evict(&mut held, 3);
    // The one whose loss leaves the smallest gap goes: 300 (150 to 330).
    assert_eq!(gone.iter().map(|c| c.tick).collect::<Vec<_>>(), [300]);
    assert_eq!(held.iter().map(|c| c.tick).collect::<Vec<_>>(), [0, 150, 330, 600]);
    assert!(evict(&mut held, 3).is_empty());
    // Never the start, even when it is the closest.
    let mut held = cps(&[0, 10, 500]);
    let gone = evict(&mut held, 1);
    assert_eq!(gone[0].tick, 10);
    assert_eq!(held[0].tick, 0);
}

#[test]
fn the_playhead_seeks_only_a_held_own_game_that_answers() {
    assert!(gate(Stance::Edit).is_ok());
    assert!(gate(Stance::Foreign("not paired")).unwrap_err().contains("own game"));
    assert!(gate(Stance::Playing).unwrap_err().contains("Stop"));
    assert!(gate(Stance::SessionPaused).unwrap_err().contains("paused"));
}

/// Stop to Warm, P from live Play and a held start all leave the game
/// unmounted: Edit, which seek accepts. Only a real session pause refuses.
#[test]
fn an_unmounted_game_is_seekable_and_only_a_session_pause_is_not() {
    use crate::play::mode_switch::{Rest, rest_of, stance};
    use crate::play::warm::PlayState;
    let seekable = |state, held, sim_paused, session_paused| {
        let s = stance(Ok(()), rest_of(state, held, sim_paused, session_paused), session_paused);
        gate(s).is_ok()
    };
    assert!(seekable(PlayState::Playing, true, false, false), "a held start");
    assert!(seekable(PlayState::Playing, false, true, false), "P from live Play");
    assert!(seekable(PlayState::Warm, true, false, false), "Stop to Warm");
    assert!(!seekable(PlayState::Playing, false, false, false), "running Play");
    assert!(!seekable(PlayState::Playing, false, false, true), "a mounted session pause");
    assert!(!seekable(PlayState::Warm, true, false, true), "an unmounted game that is session-paused");
    assert_eq!(rest_of(PlayState::Idle, false, false, false), Rest::Gone);
    assert!(gate(stance(Err("another map"), Rest::Unmounted, false)).unwrap_err().contains("another map"));
}

/// A game that holds snapshots and a cutscene position.
#[derive(Default)]
struct Fake {
    calls: Vec<(String, Value)>,
    saved: BTreeSet<String>,
    mounted: bool,
    /// The cutscene tick, and the one a seek's burst is still running to.
    tick: u32,
    held: bool,
    /// What the snapshot at a name holds.
    at: std::collections::BTreeMap<String, u32>,
    /// Polls a seek answers `running` for.
    polls: u32,
    target: Option<u32>,
    refuse: Option<&'static str>,
    /// Ticks whose `state.save` answers busy.
    busy_saves: BTreeSet<u32>,
    /// `state.load` fails.
    fail_load: bool,
    /// Polls a seek answers `running` for, when more than one.
    slow: u32,
    /// Raised by the first poll: a cancel that comes while a burst runs.
    cancel_on_poll: Option<std::sync::Arc<AtomicBool>>,
    /// `sim.bsp.switch` fails.
    refuse_bsp: bool,
}

impl Fake {
    fn held() -> Self {
        Fake { held: true, ..Fake::default() }
    }

    fn names(&self) -> Vec<String> {
        self.calls
            .iter()
            .map(|(m, p)| match m.as_str() {
                "cinematic.seek" if p.get("tick").is_some() => {
                    format!("seek {}..{}", p["from"], p["tick"])
                }
                "cinematic.seek" => "poll".to_owned(),
                "state.save" | "state.load" | "state.drop" => {
                    let name = p["name"].as_str().unwrap();
                    format!("{m} {}", name.rsplit('-').next().unwrap())
                }
                m => m.to_owned(),
            })
            .collect()
    }

    fn scrub(&self) -> Value {
        json!({
            "name": "intro", "tick": self.tick, "target": self.target, "left": 0,
            "running": self.polls > 0, "held": self.held,
        })
    }
}

impl Game for Fake {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.calls.push((method.to_owned(), params.clone()));
        if let Some(why) = self.refuse {
            return Err(format!("{method}: {why}"));
        }
        let name = params["name"].as_str().unwrap_or_default().to_owned();
        match method {
            "sim.mount" => Ok(json!({"mounted": self.mounted})),
            "state.save" => {
                let tick = name.rsplit('-').next().and_then(|t| t.parse::<u32>().ok()).unwrap_or(0);
                if self.busy_saves.contains(&tick) {
                    return Err("state.save: BUSY at the boundary".into());
                }
                self.saved.insert(name.clone());
                self.at.insert(name, self.tick);
                Ok(json!({}))
            }
            "state.load" => {
                if self.fail_load {
                    return Err("state.load: BUSY".into());
                }
                if !self.saved.contains(&name) {
                    return Err(format!("no snapshot {name}"));
                }
                self.tick = self.at[&name];
                Ok(json!({}))
            }
            "state.drop" => {
                self.saved.remove(&name);
                Ok(json!({}))
            }
            "cinematic.seek" if params.get("tick").is_some() => {
                self.held = true;
                self.tick = params["tick"].as_u64().unwrap() as u32;
                self.target = Some(self.tick);
                self.polls = self.slow.max(1);
                Ok(self.scrub())
            }
            "cinematic.seek" => {
                if let Some(flag) = &self.cancel_on_poll {
                    flag.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                self.polls = self.polls.saturating_sub(1);
                Ok(self.scrub())
            }
            "cinematic.pause" => {
                self.held = params["on"] == json!(true);
                self.mounted = !self.held;
                if self.held {
                    self.polls = 0;
                }
                Ok(self.scrub())
            }
            "cinematic.step" => {
                self.tick += params["ticks"].as_u64().unwrap() as u32;
                Ok(self.scrub())
            }
            "cinematic.restore" => Ok(json!({"stopped": [], "was_scrubbing": true})),
            "sim.bsp.switch" if self.refuse_bsp => Err("sim.bsp.switch: no bsp 9".into()),
            "sim.bsp.switch" => Ok(json!({"bsp": params["bsp"], "queued": true})),
            m => Err(format!("{m}: not invented")),
        }
    }
}

fn session() -> Session {
    let mut s = Session::new();
    s.poll = Duration::ZERO;
    s
}

#[test]
fn the_first_seek_saves_the_start_and_leaves_checkpoints_on_the_way() {
    let (mut g, mut s) = (Fake::held(), session());
    let r = s.seek(&mut g, "intro", 400).unwrap();
    assert_eq!(
        g.names(),
        [
            "sim.mount", "state.save 0", "seek 0..150", "poll", "state.save 150", "seek 150..300", "poll",
            "state.save 300", "seek 300..400", "poll",
        ]
    );
    assert_eq!((r.tick, r.ran, r.loaded, r.saved.clone(), r.checkpoints), (400, 400, None, vec![150, 300], 3));
    assert!(r.line().contains("tick 400"), "{}", r.line());
    // The script is played by the first burst only: later ones go on.
    assert_eq!(g.calls[2].1["from"], 0);
    assert_eq!(g.calls[5].1["from"], 150);
}

#[test]
fn a_seek_forward_goes_on_and_one_back_loads_the_checkpoint_before_it() {
    let (mut g, mut s) = (Fake::held(), session());
    s.seek(&mut g, "intro", 400).unwrap();
    g.calls.clear();
    // Forward from 400: no load, and the checkpoint at 450 on the way.
    let r = s.seek(&mut g, "intro", 460).unwrap();
    assert_eq!(g.names(), ["seek 400..450", "poll", "state.save 450", "seek 450..460", "poll"]);
    assert_eq!((r.tick, r.loaded), (460, None));
    g.calls.clear();
    // Back to 200: the 150 checkpoint, then 50 ticks.
    let r = s.seek(&mut g, "intro", 200).unwrap();
    assert_eq!(g.names(), ["state.load 150", "seek 150..200", "poll"]);
    assert_eq!((r.tick, r.loaded, r.ran), (200, Some(150), 50));
    g.calls.clear();
    // Back to 60: only the start is before it; the script plays again.
    let r = s.seek(&mut g, "intro", 60).unwrap();
    assert_eq!(g.names(), ["state.load 0", "seek 0..60", "poll"]);
    assert_eq!(r.loaded, Some(0));
    assert_eq!(g.calls[1].1["from"], 0);
    g.calls.clear();
    // The same tick again costs no load.
    s.seek(&mut g, "intro", 60).unwrap();
    assert_eq!(g.names(), ["seek 60..60", "poll"]);
}

#[test]
fn checkpoints_are_bounded_and_the_evicted_are_dropped_from_the_game() {
    let (mut g, mut s) = (Fake::held(), session());
    s.seek(&mut g, "intro", 150 * (MAX_CHECKPOINTS as u32 + 3)).unwrap();
    assert_eq!(s.checkpoints().len(), MAX_CHECKPOINTS + 1);
    assert_eq!(s.checkpoints()[0].tick, 0);
    assert_eq!(g.saved.len(), MAX_CHECKPOINTS + 1, "what is held is what the game keeps");
    let drops = g.calls.iter().filter(|(m, _)| m == "state.drop").count();
    assert_eq!(drops, 3);
}

#[test]
fn running_in_real_time_forgets_where_the_machine_is() {
    let (mut g, mut s) = (Fake::held(), session());
    s.seek(&mut g, "intro", 100).unwrap();
    g.calls.clear();
    s.pause(&mut g, false).unwrap();
    s.pause(&mut g, true).unwrap();
    s.seek(&mut g, "intro", 120).unwrap();
    // The game left running is held again before the checkpoint loads.
    assert_eq!(g.names()[2..4], ["cinematic.pause", "state.load 0"], "{:?}", g.names());
}

#[test]
fn a_step_moves_the_known_place_on() {
    let (mut g, mut s) = (Fake::held(), session());
    s.seek(&mut g, "intro", 100).unwrap();
    g.calls.clear();
    let r = s.step(&mut g, 3).unwrap();
    assert_eq!(r.tick, 103);
    s.seek(&mut g, "intro", 110).unwrap();
    assert!(!g.names().iter().any(|n| n.starts_with("state.load")), "{:?}", g.names());
}

#[test]
fn restore_loads_the_start_and_drops_what_the_scrub_took() {
    let (mut g, mut s) = (Fake::held(), session());
    s.seek(&mut g, "intro", 400).unwrap();
    g.calls.clear();
    let r = s.restore(&mut g).unwrap();
    assert!(r.restored);
    assert_eq!(
        g.names(),
        ["state.load 0", "cinematic.restore", "state.drop 0", "state.drop 150", "state.drop 300"]
    );
    assert!(g.saved.is_empty());
    assert!(!s.active());
    // The next seek starts a scrub again.
    g.calls.clear();
    s.seek(&mut g, "intro", 10).unwrap();
    assert_eq!(g.names()[1], "state.save 0");
}

#[test]
fn a_running_simulation_or_a_refusing_game_is_an_error_and_forgets_the_place() {
    let (mut g, mut s) = (Fake::default(), session());
    g.mounted = true;
    let e = s.seek(&mut g, "intro", 10).unwrap_err();
    assert!(e.contains("Stop the game"), "{e}");
    assert!(!s.active());
    // A co-op game says no to the first act.
    let (mut g, mut s) = (Fake::held(), session());
    s.seek(&mut g, "intro", 10).unwrap();
    g.refuse = Some("a co-op session is not written");
    let e = s.seek(&mut g, "intro", 20).unwrap_err();
    assert!(e.contains("co-op"), "{e}");
    g.refuse = None;
    g.calls.clear();
    s.seek(&mut g, "intro", 20).unwrap();
    assert_eq!(g.names()[..2], ["cinematic.pause", "state.load 0"], "an error leaves the place unknown");
}

#[test]
fn a_seek_that_lands_short_is_an_error() {
    struct Short(Fake);
    impl Game for Short {
        fn call(&mut self, m: &str, p: Value) -> Result<Value, String> {
            let mut v = self.0.call(m, p)?;
            if m == "cinematic.seek" {
                v["tick"] = json!(1);
                v["running"] = json!(false);
            }
            Ok(v)
        }
    }
    let mut s = session();
    let e = s.seek(&mut Short(Fake::held()), "intro", 50).unwrap_err();
    assert!(e.contains("stopped at tick 1 of 50"), "{e}");
}

#[test]
fn a_drag_seeks_a_few_times_a_second_and_the_release_at_once() {
    let now = Instant::now();
    assert!(due(true, None, now));
    assert!(!due(true, Some(now), now + LIVE_EVERY / 2));
    assert!(due(true, Some(now), now + LIVE_EVERY));
    assert!(due(false, Some(now), now), "a release is never held back");
}

#[test]
fn the_driver_keeps_only_the_latest_request_while_one_runs() {
    let endpoint = Endpoint::Unix("/nonexistent/seek-test.sock".into());
    let job = |tick, live| Job::new(endpoint.clone(), Op::Seek { name: "intro".into(), tick }, live, 0);
    let mut d = Driver::default();
    let t0 = Instant::now();
    d.request(job(10, true), t0);
    assert!(d.busy());
    // Within the interval a live request waits, and a later one replaces it.
    d.request(job(20, true), t0 + LIVE_EVERY / 3);
    d.request(job(30, true), t0 + LIVE_EVERY / 2);
    assert_eq!(d.queued.as_ref().map(|j| j.op.clone()), Some(Op::Seek { name: "intro".into(), tick: 30 }));
    // The first job fails to connect; its outcome comes back.
    let mut out = Vec::new();
    let end = Instant::now() + Duration::from_secs(10);
    while out.is_empty() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
        out = d.pump(t0 + LIVE_EVERY / 2);
    }
    assert_eq!(out.len(), 1);
    assert!(out[0].out.as_ref().unwrap_err().contains("connecting"), "{:?}", out[0]);
}

fn bind(rev: u64) -> Binding {
    Binding { endpoint: "unix:/game".into(), rev }
}

/// Seeks the held fake game to `ticks` under `bind`.
fn seek_in(s: &mut Session, g: &mut Fake, b: &Binding, name: &str, ticks: u32) -> Result<Report, String> {
    s.seek_in(g, b, name, ticks)
}

#[test]
fn a_busy_start_leaves_no_scrub_and_nothing_to_put_back() {
    let (mut g, mut s) = (Fake::held(), session());
    g.busy_saves.insert(0);
    let e = s.seek(&mut g, "intro", 100).unwrap_err();
    assert!(e.contains("could not save its state") && e.contains("Seek again"), "{e}");
    assert!(!s.active(), "no baseline: the scrub never began");
    assert!(g.calls.iter().all(|(m, _)| m != "cinematic.seek"), "{:?}", g.names());
    // Stop with no baseline neither loads nor claims a put back.
    g.calls.clear();
    let r = s.restore(&mut g).unwrap();
    assert!(!r.restored && r.ended);
    assert!(g.calls.is_empty(), "{:?}", g.names());
    // The game recovers: the next seek begins.
    g.busy_saves.clear();
    assert!(s.seek(&mut g, "intro", 100).is_ok());
    assert!(s.active());
}

#[test]
fn a_busy_checkpoint_mid_seek_is_skipped_and_the_seek_lands() {
    let (mut g, mut s) = (Fake::held(), session());
    g.busy_saves.insert(150);
    let r = s.seek(&mut g, "intro", 400).unwrap();
    assert_eq!((r.tick, r.saved.clone(), r.skipped.clone()), (400, vec![300], vec![150]));
    assert_eq!(s.checkpoints().iter().map(|c| c.tick).collect::<Vec<_>>(), [0, 300]);
}

#[test]
fn a_start_that_will_not_load_is_kept_and_the_error_says_to_retry() {
    let (mut g, mut s) = (Fake::held(), session());
    s.seek(&mut g, "intro", 400).unwrap();
    g.calls.clear();
    g.fail_load = true;
    let e = s.restore(&mut g).unwrap_err();
    assert!(e.contains("start is kept") && e.contains("Stop again"), "{e}");
    assert!(s.active(), "the baseline is still there");
    assert_eq!(s.checkpoints().len(), 3);
    assert!(g.calls.iter().all(|(m, _)| m != "cinematic.restore" && m != "state.drop"), "{:?}", g.names());
    // Stop again, and the game takes it.
    g.fail_load = false;
    let r = s.restore(&mut g).unwrap();
    assert!(r.restored);
    assert!(!s.active());
}

#[test]
fn a_restore_after_the_load_ends_no_script_the_baseline_had() {
    let (mut g, mut s) = (Fake::held(), session());
    s.seek(&mut g, "intro", 10).unwrap();
    g.calls.clear();
    s.restore(&mut g).unwrap();
    let restore = g.calls.iter().find(|(m, _)| m == "cinematic.restore").expect("restore is called");
    assert_eq!(restore.1, json!({"loaded": true}), "the game ends nothing the load put back");
    let at = g.names().iter().position(|n| n == "cinematic.restore").unwrap();
    assert_eq!(g.names()[at - 1], "state.load 0", "the load comes first");
}

#[test]
fn a_map_change_between_seeks_drops_the_old_checkpoints_and_never_loads_them() {
    let (mut g, mut s) = (Fake::held(), session());
    seek_in(&mut s, &mut g, &bind(1), "intro", 400).unwrap();
    let old = g.saved.clone();
    assert_eq!(old.len(), 3);
    g.calls.clear();
    // The map reloaded (or an edit, an undo): another revision. Going
    // back to 100 would load a snapshot of the old world.
    let r = seek_in(&mut s, &mut g, &bind(2), "intro", 100).unwrap();
    assert!(g.calls.iter().all(|(m, _)| m != "state.load"), "an obsolete snapshot is never loaded: {:?}", g.names());
    assert!(old.iter().all(|n| !g.saved.contains(n)), "the old snapshots are dropped");
    assert_eq!((r.tick, r.loaded), (100, None));
    assert_eq!(s.checkpoints().len(), 1, "a new start under the new revision");
    // And the old game instance is another binding the same way.
    let other = Binding { endpoint: "unix:/other".into(), rev: 2 };
    g.calls.clear();
    seek_in(&mut s, &mut g, &other, "intro", 50).unwrap();
    assert!(g.calls.iter().all(|(m, _)| m != "state.load"), "{:?}", g.names());
}

#[test]
fn a_stop_after_an_edit_ends_the_scrub_without_loading_the_old_start() {
    let (mut g, mut s) = (Fake::held(), session());
    seek_in(&mut s, &mut g, &bind(1), "intro", 200).unwrap();
    g.calls.clear();
    let r = s.restore_in(&mut g, &bind(2)).unwrap();
    assert!(!r.restored && r.ended, "nothing is put back over the new document");
    assert!(g.calls.iter().all(|(m, _)| m != "state.load"), "{:?}", g.names());
    assert!(g.calls.iter().any(|(m, p)| m == "cinematic.restore" && p == &json!({})));
    assert!(g.saved.is_empty());
    assert!(!s.active());
}

#[test]
fn another_scene_puts_the_old_start_back_on_the_same_connection_first() {
    let (mut g, mut s) = (Fake::held(), session());
    seek_in(&mut s, &mut g, &bind(1), "intro", 200).unwrap();
    g.calls.clear();
    seek_in(&mut s, &mut g, &bind(1), "outro", 50).unwrap();
    let names = g.names();
    let load = names.iter().position(|n| n == "state.load 0").expect("the old baseline loads");
    let save = names.iter().position(|n| n == "state.save 0").expect("the new one is saved");
    assert!(load < save, "the old scene is put back before the new start: {names:?}");
    assert_eq!(s.name(), Some("outro"));
}

/// A failed put back of the old scene keeps it and refuses the new seek.
#[test]
fn a_scene_switch_that_cannot_restore_the_old_start_does_not_begin() {
    let (mut g, mut s) = (Fake::held(), session());
    seek_in(&mut s, &mut g, &bind(1), "intro", 200).unwrap();
    g.fail_load = true;
    assert!(seek_in(&mut s, &mut g, &bind(1), "outro", 50).is_err());
    assert_eq!(s.name(), Some("intro"));
    assert!(s.active());
}

#[test]
fn the_worst_rewind_stays_one_interval_while_the_checkpoints_cover_the_cutscene() {
    let (mut g, mut s) = (Fake::held(), session());
    // Within MAX_CHECKPOINTS intervals every tick rewinds at most one.
    s.seek(&mut g, "intro", INTERVAL * MAX_CHECKPOINTS as u32).unwrap();
    for at in 0..=INTERVAL * MAX_CHECKPOINTS as u32 {
        assert!(rewind_cost(s.checkpoints(), at) < INTERVAL, "tick {at}");
    }
    // Past it, the playhead's end keeps its spacing and the old end thins
    // out: a rewind near the newest costs at most one interval, any other
    // costs less than the gap it falls in.
    let end = INTERVAL * 14;
    s.seek(&mut g, "intro", end).unwrap();
    assert!(s.checkpoints().len() <= MAX_CHECKPOINTS + 1);
    let gaps: Vec<u32> = s.checkpoints().windows(2).map(|w| w[1].tick - w[0].tick).collect();
    let widest = *gaps.iter().max().unwrap();
    for at in 0..=end {
        assert!(rewind_cost(s.checkpoints(), at) < widest.max(INTERVAL), "tick {at}: {:?}", s.checkpoints());
    }
    for at in end - 2 * INTERVAL..=end {
        assert!(rewind_cost(s.checkpoints(), at) < INTERVAL, "tick {at}: {:?}", s.checkpoints());
    }
}

#[test]
fn a_cancel_ends_a_running_burst_in_the_game_and_the_job() {
    let flag = Arc::new(AtomicBool::new(false));
    let mut s = Session::with_cancel(flag.clone());
    s.poll = Duration::ZERO;
    let mut g = Fake::held();
    g.slow = 5;
    g.cancel_on_poll = Some(flag.clone());
    let e = s.seek(&mut g, "intro", 100).unwrap_err();
    assert!(e.contains("cancelled"), "{e}");
    assert!(g.names().contains(&"cinematic.pause".to_owned()), "the burst stops in the game: {:?}", g.names());
    // A job that starts cancelled runs nothing.
    let mut g = Fake::held();
    let mut s = Session::with_cancel(Arc::new(AtomicBool::new(true)));
    assert!(s.seek(&mut g, "intro", 100).unwrap_err().contains("cancelled"));
    assert!(g.calls.iter().all(|(m, p)| !(m == "cinematic.seek" && p.get("tick").is_some())));
}

#[test]
fn play_or_stop_makes_what_was_asked_stale_and_a_restore_goes_first() {
    let endpoint = Endpoint::Unix("/nonexistent/seek-test.sock".into());
    let job = |op, live| Job::new(endpoint.clone(), op, live, 0);
    let seek = |tick| Op::Seek { name: "intro".into(), tick };
    let mut d = Driver::default();
    let t0 = Instant::now();
    d.request(job(seek(10), false), t0);
    d.request(job(seek(20), false), t0);
    let before = d.epoch();
    // Play: what waits is dropped and the epoch moves.
    d.invalidate();
    assert!(d.epoch() > before);
    assert!(d.queued.is_none());
    // Stop: the restore waits behind the one running and goes first.
    d.request(job(seek(30), true), t0);
    d.priority(job(Op::Restore, true), t0);
    assert_eq!(d.queued.as_ref().map(|j| (j.op.clone(), j.live)), Some((Op::Restore, false)));
    let mut seen = Vec::new();
    let end = Instant::now() + Duration::from_secs(10);
    while !seen.iter().any(|d: &Done| d.restore) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
        seen.extend(d.pump(t0 + Duration::from_secs(1)));
    }
    assert!(seen.iter().any(|d| d.restore), "the restore ran after the seek ended");
    assert!(seen.iter().filter(|d| !d.restore).all(|d| d.out.is_err()));
}

/// A scene that plays in another BSP has the game switch to it once the
/// start is saved, before the first burst: the burst's ticks take the
/// switch. A game that will not switch runs nothing and keeps no start.
#[test]
fn a_scene_in_another_bsp_switches_after_the_start_is_saved() {
    let (mut g, mut s) = (Fake::held(), session());
    s.bsp = Some(2);
    s.seek(&mut g, "intro", 100).unwrap();
    assert_eq!(g.names(), ["sim.mount", "state.save 0", "sim.bsp.switch", "seek 0..100", "poll"]);
    assert_eq!(g.calls[2].1, json!({"bsp": 2, "queue": true}));
    // The next seek of the same scene does not switch again.
    g.calls.clear();
    s.seek(&mut g, "intro", 120).unwrap();
    assert!(g.names().iter().all(|n| n != "sim.bsp.switch"), "{:?}", g.names());

    let (mut g, mut s) = (Fake::held(), session());
    s.bsp = Some(9);
    g.refuse_bsp = true;
    let e = s.seek(&mut g, "intro", 100).unwrap_err();
    assert!(e.contains("BSP 9") && e.contains("seek again") && e.contains("no bsp 9"), "{e}");
    assert!(!s.active(), "no start is kept");
    assert!(g.calls.iter().all(|(m, _)| m != "cinematic.seek"), "{:?}", g.names());
    assert!(g.saved.is_empty(), "the start was dropped");
}

/// Studio's play from the playhead: the game lands there, then runs on.
#[test]
fn a_play_from_the_playhead_lands_and_then_runs() {
    let (mut g, mut s) = (Fake::held(), session());
    let r = s.run_from(&mut g, &bind(1), "intro", 60).unwrap();
    assert_eq!(g.names(), ["sim.mount", "state.save 0", "seek 0..60", "poll", "cinematic.pause"]);
    assert_eq!(g.calls[4].1, json!({"on": false}));
    assert_eq!(r.tick, 60);
    assert!(!r.held, "the game runs");
    assert!(g.mounted);
}
