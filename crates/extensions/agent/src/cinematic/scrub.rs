//! `cinematic.seek`, `.pause`, `.step` and `.restore`: scrubbing a cutscene
//! in the game (docs/apps/studio/cinematics.md, "Seek in the game";
//! docs/extensions/agent/agent-api-input.md, "`cinematic`: play a cutscene").
//!
//! The game holds its simulation and runs ticks in bursts: a seek plays
//! the script from its top (or goes on from a checkpoint the caller loaded
//! with `state.load`) and has the frame loop run the ticks up to the
//! target, many to a frame and not paced to real time, then hold. The
//! gate on the frame's tick count is `game_core::sim_mount`, reached
//! through [`Gate`]; this module keeps which cutscene is being scrubbed
//! and where it stands, and the rules a request must meet.
//!
//! ```text
//!   caller: state.save start --> cinematic.seek {name, tick} --> poll cinematic.seek {}
//!           state.load cp    --> cinematic.seek {name, tick, from: cp's tick}
//! ```
//!
//! Saving and loading machine snapshots is the caller's: they run between
//! slices on the connection's own job (`exec/snap.rs`), which a game
//! method cannot wait for.

use std::sync::{Arc, Mutex};

use agent_proto::cinematic::{self as wire, MAX_RUN, MAX_STEP, Restored, Scrub};
use agent_proto::{RpcError, code};
use serde_json::Value;

/// The frame loop's tick gate (`game_core::sim_mount` implements it).
pub trait Gate: Send + Sync {
    /// Where the gate stands.
    fn state(&self) -> GateState;
    /// Stop running ticks and drop any burst left.
    fn hold(&self);
    /// Run ticks in real time again.
    fn release(&self);
    /// Run `ticks` more ticks as fast as the frame loop allows, then hold.
    /// False, and nothing reserved, when the simulation runs (a Play took
    /// the gate since the caller held it).
    fn run(&self, ticks: u32) -> bool;
}

/// What a [`Gate`] reports.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GateState {
    /// No ticks run in real time.
    pub held: bool,
    /// Ticks of a burst reserved and not yet taken by a frame.
    pub left: u32,
    /// Ticks a frame took and is still running: not counted in `ran`.
    pub pending: u32,
    /// Ticks the loop has finished simulating, in bursts and in real
    /// time, since the process began. A seek's position is counted from
    /// it.
    pub ran: u64,
    /// Changes with every mount or unmount: a position kept from before
    /// is no longer the machine's.
    pub generation: u64,
}

impl GateState {
    /// Ticks reserved or running that are not done.
    pub fn outstanding(&self) -> u32 {
        self.left.saturating_add(self.pending)
    }
}

static GATE: Mutex<Option<Arc<dyn Gate>>> = Mutex::new(None);
static TRACK: Mutex<Option<Track>> = Mutex::new(None);

/// Gives the game's tick gate. Called once by the game that can hold its
/// simulation (`sim.mount`).
pub fn set_gate(gate: Arc<dyn Gate>) {
    *GATE.lock().unwrap_or_else(|e| e.into_inner()) = Some(gate);
}

/// The cutscene being scrubbed and the gate's count when it was at `base`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub name: String,
    /// The cutscene tick at `ran0`.
    pub base: u32,
    pub ran0: u64,
    /// The tick the last seek or step runs to.
    pub target: Option<u32>,
    /// The gate's generation the scrub holds the simulation in: a mount
    /// (Play) since ends it.
    pub generation: u64,
}

fn gate() -> Result<Arc<dyn Gate>, RpcError> {
    GATE.lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .ok_or_else(|| {
            RpcError::new(
                code::UNAVAILABLE,
                "this game cannot hold its simulation (it offers no sim.mount)",
            )
        })
}

fn track() -> Option<Track> {
    TRACK.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn set_track(t: Option<Track>) {
    *TRACK.lock().unwrap_or_else(|e| e.into_inner()) = t;
}

fn invalid(why: impl Into<String>) -> RpcError {
    RpcError::new(code::INVALID_PARAMS, why.into())
}

/// The ticks a seek from cutscene tick `from` to `tick` runs.
pub fn seek_run(from: u32, tick: u32) -> Result<u32, String> {
    let run = tick
        .checked_sub(from)
        .ok_or_else(|| format!("tick {tick} is before from {from}: load the checkpoint before it"))?;
    if run > MAX_RUN {
        return Err(format!("{run} ticks to run: at most {MAX_RUN} (30 minutes) a seek"));
    }
    Ok(run)
}

/// The ticks a step runs: 1 when not given.
pub fn step_ticks(ticks: Option<u32>) -> Result<u32, String> {
    let n = ticks.unwrap_or(1);
    if (1..=MAX_STEP).contains(&n) {
        Ok(n)
    } else {
        Err(format!("ticks: 1 to {MAX_STEP}"))
    }
}

/// The scrub the gate still holds: one a mount (Play) came after is over.
fn live(g: &GateState) -> Option<Track> {
    track().filter(|t| t.generation == g.generation && g.held)
}

/// The answer for `track` with the gate at `g`. `tick` counts only ticks
/// the loop has finished; `left` and `running` count those reserved or
/// still running.
pub fn view(track: Option<&Track>, g: GateState) -> Scrub {
    let tick = track.map_or(0, |t| {
        let since = g.ran.saturating_sub(t.ran0);
        u32::try_from(u64::from(t.base).saturating_add(since)).unwrap_or(u32::MAX)
    });
    Scrub {
        name: track.map(|t| t.name.clone()),
        tick,
        target: track.and_then(|t| t.target),
        left: g.outstanding(),
        running: g.outstanding() > 0,
        held: g.held,
    }
}

fn now(gate: &dyn Gate) -> Result<Value, RpcError> {
    let g = gate.state();
    let v = view(live(&g).as_ref(), g);
    serde_json::to_value(v).map_err(|e| RpcError::new(code::UNAVAILABLE, e.to_string()))
}

/// `cinematic.seek`. `play` plays the named script from its top and
/// answers its name as the map spells it.
pub fn seek(
    p: wire::SeekParams,
    play: impl FnOnce(&str) -> Result<String, RpcError>,
) -> Result<Value, RpcError> {
    let gate = gate()?;
    let Some(tick) = p.tick else {
        return now(&*gate);
    };
    let from = p.from.unwrap_or(0);
    let run = seek_run(from, tick).map_err(invalid)?;
    let given = p.name.as_deref().map(str::trim).filter(|n| !n.is_empty());
    let before = gate.state();
    let name = match (given, live(&before).or_else(track)) {
        (Some(n), _) => n.to_owned(),
        (None, Some(t)) => t.name,
        (None, None) => return Err(invalid("name: the cutscene to seek")),
    };
    // A batch that goes on from a checkpoint belongs to a held game: a
    // Play (or `pause {on: false}`) since means it is stale, and holding
    // the game again would freeze the world under the player.
    if from > 0 && !before.held {
        return Err(RpcError::new(
            code::INVALID_REQUEST,
            "the simulation is running (Play or pause {on: false} took it): hold it before going on from a checkpoint",
        ));
    }
    gate.hold();
    let name = if from == 0 {
        match play(&name) {
            Ok(name) => name,
            Err(e) => {
                // A refused script leaves the game as it was.
                if !before.held {
                    gate.release();
                }
                return Err(e);
            }
        }
    } else {
        name
    };
    if run > 0 && !gate.run(run) {
        return Err(RpcError::new(code::INVALID_REQUEST, "the simulation was mounted during the seek: Play took the gate"));
    }
    // The position counts from the ticks done, and those a frame has taken
    // but not finished count as before the seek.
    let g = gate.state();
    set_track(Some(Track {
        name,
        base: from,
        ran0: g.ran + u64::from(g.pending),
        target: Some(tick),
        generation: g.generation,
    }));
    now(&*gate)
}

/// `cinematic.pause`.
pub fn pause(p: wire::PauseParams) -> Result<Value, RpcError> {
    let gate = gate()?;
    match p.on {
        Some(true) => gate.hold(),
        Some(false) => gate.release(),
        None => {}
    }
    now(&*gate)
}

/// `cinematic.step`: a held simulation runs `ticks` and holds.
pub fn step(p: wire::StepParams) -> Result<Value, RpcError> {
    let gate = gate()?;
    let n = step_ticks(p.ticks).map_err(invalid)?;
    let g = gate.state();
    if !g.held {
        return Err(RpcError::new(
            code::INVALID_REQUEST,
            "the simulation is running: cinematic.pause first",
        ));
    }
    // One burst at a time: a step does not replace one still running.
    if g.outstanding() > 0 {
        return Err(RpcError::new(
            code::INVALID_REQUEST,
            format!("a burst of {} ticks is still running: poll cinematic.seek until it is not", g.outstanding()),
        ));
    }
    if !gate.run(n) {
        return Err(RpcError::new(code::INVALID_REQUEST, "the simulation was mounted: Play took the gate"));
    }
    if let Some(mut t) = live(&g) {
        let at = view(Some(&t), g);
        t.target = Some(at.tick.saturating_add(n));
        set_track(Some(t));
    }
    now(&*gate)
}

/// `cinematic.restore`: the scrub ends and the game holds. `loaded` says
/// the caller put the machine back from the checkpoint taken before the
/// scrub, which ends nothing of the game's: a script that played before it
/// goes on. Otherwise `stop` ends the scrubbed script's thread (given its
/// name) and names what it ended.
pub fn restore(loaded: bool, stop: impl FnOnce(&str) -> Vec<String>) -> Result<Value, RpcError> {
    let gate = gate()?;
    let scrub = track();
    let was_scrubbing = scrub.is_some();
    set_track(None);
    gate.hold();
    let stopped = match scrub {
        Some(t) if !loaded => stop(&t.name),
        _ => Vec::new(),
    };
    serde_json::to_value(Restored { stopped, was_scrubbing })
        .map_err(|e| RpcError::new(code::UNAVAILABLE, e.to_string()))
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

    /// The statics are the process's: tests that drive them take turns.
    static TURN: Mutex<()> = Mutex::new(());

    #[test]
    fn a_seek_runs_the_ticks_between_where_it_is_and_where_it_goes() {
        assert_eq!(seek_run(0, 90), Ok(90));
        assert_eq!(seek_run(60, 90), Ok(30));
        assert_eq!(seek_run(90, 90), Ok(0));
        assert!(seek_run(91, 90).unwrap_err().contains("load the checkpoint"));
        assert!(seek_run(0, MAX_RUN + 1).is_err());
        assert_eq!(seek_run(0, MAX_RUN), Ok(MAX_RUN));
    }

    #[test]
    fn a_step_is_one_to_the_most() {
        assert_eq!(step_ticks(None), Ok(1));
        assert_eq!(step_ticks(Some(MAX_STEP)), Ok(MAX_STEP));
        assert!(step_ticks(Some(0)).is_err());
        assert!(step_ticks(Some(MAX_STEP + 1)).is_err());
    }

    fn state(held: bool, left: u32, pending: u32, ran: u64) -> GateState {
        GateState { held, left, pending, ran, generation: 0 }
    }

    #[test]
    fn the_position_is_the_base_plus_the_ticks_finished_since() {
        let t = Track { name: "intro".into(), base: 60, ran0: 1000, target: Some(120), generation: 0 };
        let v = view(Some(&t), state(true, 20, 0, 1040));
        assert_eq!((v.tick, v.left, v.running, v.held), (100, 20, true, true));
        assert_eq!((v.name.as_deref(), v.target), (Some("intro"), Some(120)));
        let idle = view(None, state(false, 0, 0, 5));
        assert_eq!((idle.tick, idle.running, idle.name), (0, false, None));
        // Ticks a frame took and has not finished are still outstanding
        // and not yet in the position.
        let v = view(Some(&t), state(true, 0, 30, 1040));
        assert_eq!((v.tick, v.left, v.running), (100, 30, true));
    }

    /// A gate that counts: `run` reserves a burst the test then drains.
    #[derive(Default)]
    struct Fake {
        held: AtomicBool,
        left: AtomicU32,
        pending: AtomicU32,
        ran: AtomicU64,
        generation: AtomicU64,
    }

    impl Gate for Fake {
        fn state(&self) -> GateState {
            GateState {
                held: self.held.load(Ordering::SeqCst),
                left: self.left.load(Ordering::SeqCst),
                pending: self.pending.load(Ordering::SeqCst),
                ran: self.ran.load(Ordering::SeqCst),
                generation: self.generation.load(Ordering::SeqCst),
            }
        }
        fn hold(&self) {
            self.left.store(0, Ordering::SeqCst);
            if !self.held.swap(true, Ordering::SeqCst) {
                self.generation.fetch_add(1, Ordering::SeqCst);
            }
        }
        fn release(&self) {
            self.left.store(0, Ordering::SeqCst);
            if self.held.swap(false, Ordering::SeqCst) {
                self.generation.fetch_add(1, Ordering::SeqCst);
            }
        }
        fn run(&self, ticks: u32) -> bool {
            if !self.held.load(Ordering::SeqCst) {
                return false;
            }
            self.left.store(ticks, Ordering::SeqCst);
            true
        }
    }

    impl Fake {
        /// A frame takes up to 60 of the reserved ticks.
        fn frame(&self) {
            self.ran.fetch_add(u64::from(self.pending.swap(0, Ordering::SeqCst)), Ordering::SeqCst);
            let left = self.left.load(Ordering::SeqCst);
            let n = left.min(60);
            self.left.store(left - n, Ordering::SeqCst);
            self.pending.store(n, Ordering::SeqCst);
        }
        /// Frames until the burst is done and settled.
        fn drain(&self) {
            while self.state().outstanding() > 0 {
                self.frame();
            }
        }
    }

    fn params(tick: u32, from: Option<u32>) -> wire::SeekParams {
        wire::SeekParams { name: Some(" intro ".into()), tick: Some(tick), from }
    }

    fn fresh() -> (std::sync::MutexGuard<'static, ()>, Arc<Fake>) {
        let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let fake = Arc::new(Fake::default());
        set_gate(fake.clone());
        set_track(None);
        (turn, fake)
    }

    #[test]
    fn without_a_gate_every_method_says_so() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        *GATE.lock().unwrap_or_else(|e| e.into_inner()) = None;
        assert_eq!(seek(wire::SeekParams::default(), |_| unreachable!()).unwrap_err().code, code::UNAVAILABLE);
        assert_eq!(pause(wire::PauseParams::default()).unwrap_err().code, code::UNAVAILABLE);
    }

    #[test]
    fn seek_pause_step_and_restore_walk_a_cutscene() {
        let (_turn, fake) = fresh();

        // A seek with no name or a name nothing plays is refused.
        let nameless = wire::SeekParams { tick: Some(30), ..Default::default() };
        assert_eq!(seek(nameless, |_| unreachable!()).unwrap_err().code, code::INVALID_PARAMS);
        let refused = seek(params(30, None), |_| Err(invalid("no script")));
        assert_eq!(refused.unwrap_err().code, code::INVALID_PARAMS);

        // From the top: the script is played, a burst of 90 reserved.
        let mut played = Vec::new();
        let v = seek(params(90, None), |n| {
            played.push(n.to_owned());
            Ok("Intro".into())
        })
        .unwrap();
        assert_eq!(played, ["intro"]);
        assert_eq!((v["name"].as_str(), v["tick"].as_u64(), v["left"].as_u64()), (Some("Intro"), Some(0), Some(90)));
        assert_eq!(v["running"], true);
        fake.drain();
        let v = seek(wire::SeekParams::default(), |_| unreachable!()).unwrap();
        assert_eq!((v["tick"].as_u64(), v["running"].as_bool(), v["held"].as_bool()), (Some(90), Some(false), Some(true)));

        // On from a checkpoint: no script is played, the name is kept.
        let go = wire::SeekParams { tick: Some(100), from: Some(90), ..Default::default() };
        let v = seek(go, |_| unreachable!()).unwrap();
        assert_eq!((v["name"].as_str(), v["tick"].as_u64(), v["left"].as_u64()), (Some("Intro"), Some(90), Some(10)));
        fake.drain();

        // Step: held only, and the target moves.
        pause(wire::PauseParams { on: Some(false) }).unwrap();
        let step_error = step(wire::StepParams { ticks: Some(3) }).unwrap_err();
        assert_eq!(step_error.code, code::INVALID_REQUEST);
        // The place is gone with the Play; a new seek holds again.
        let v = seek(params(100, None), |_| Ok("Intro".into())).unwrap();
        assert_eq!(v["left"].as_u64(), Some(100));
        fake.drain();
        assert_eq!(step(wire::StepParams { ticks: Some(0) }).unwrap_err().code, code::INVALID_PARAMS);
        let v = step(wire::StepParams { ticks: Some(3) }).unwrap();
        assert_eq!((v["tick"].as_u64(), v["target"].as_u64(), v["left"].as_u64()), (Some(100), Some(103), Some(3)));
        fake.drain();

        // Restore ends the scrub, stopping the scrubbed script's thread.
        let mut stopped = Vec::new();
        let v = restore(false, |n| {
            stopped.push(n.to_owned());
            vec!["intro".into()]
        })
        .unwrap();
        assert_eq!(stopped, ["Intro"]);
        assert_eq!((v["was_scrubbing"].as_bool(), v["stopped"][0].as_str()), (Some(true), Some("intro")));
        assert!(fake.state().held, "restore holds");
        let v = restore(false, |_| unreachable!()).unwrap();
        assert_eq!(v["was_scrubbing"], false);
    }

    /// A caller that loaded the checkpoint has the machine as it was: no
    /// thread of a script that played before the scrub is ended.
    #[test]
    fn a_restore_after_a_load_ends_no_script() {
        let (_turn, _fake) = fresh();
        seek(params(10, None), |_| Ok("Intro".into())).unwrap();
        let v = restore(true, |_| unreachable!("a loaded checkpoint stops nothing")).unwrap();
        assert_eq!((v["was_scrubbing"].as_bool(), v["stopped"].as_array().map(Vec::len)), (Some(true), Some(0)));
    }

    /// A burst is done when the loop finished its ticks, not when a frame
    /// took them: the position and `running` say so between the two.
    #[test]
    fn a_burst_taken_by_a_frame_is_still_running_until_it_settles() {
        let (_turn, fake) = fresh();
        seek(params(90, None), |_| Ok("Intro".into())).unwrap();
        fake.frame();
        let v = seek(wire::SeekParams::default(), |_| unreachable!()).unwrap();
        assert_eq!((v["tick"].as_u64(), v["left"].as_u64(), v["running"].as_bool()), (Some(0), Some(90), Some(true)));
        fake.frame();
        let v = seek(wire::SeekParams::default(), |_| unreachable!()).unwrap();
        assert_eq!((v["tick"].as_u64(), v["running"].as_bool()), (Some(60), Some(true)));
        fake.frame();
        fake.frame();
        let v = seek(wire::SeekParams::default(), |_| unreachable!()).unwrap();
        assert_eq!((v["tick"].as_u64(), v["running"].as_bool()), (Some(90), Some(false)));
    }

    /// Play between batches: the burst is cancelled and the batch that
    /// goes on from a checkpoint is refused, not re-held.
    #[test]
    fn play_between_batches_cancels_the_rest_and_refuses_the_next_batch() {
        let (_turn, fake) = fresh();
        seek(params(150, None), |_| Ok("Intro".into())).unwrap();
        fake.frame();
        fake.release();
        assert_eq!(fake.state().left, 0, "Play cancelled the rest");
        let go = wire::SeekParams { tick: Some(300), from: Some(150), ..Default::default() };
        let e = seek(go, |_| unreachable!()).unwrap_err();
        assert_eq!(e.code, code::INVALID_REQUEST);
        assert!(!fake.state().held, "the world was not frozen again");
        // And the position the scrub had is no longer the game's.
        let v = seek(wire::SeekParams::default(), |_| unreachable!()).unwrap();
        assert_eq!((v["name"].as_str(), v["tick"].as_u64()), (None, Some(0)));
    }

    /// A step does not replace the burst still running.
    #[test]
    fn an_overlapping_step_is_refused() {
        let (_turn, fake) = fresh();
        seek(params(90, None), |_| Ok("Intro".into())).unwrap();
        let e = step(wire::StepParams { ticks: Some(5) }).unwrap_err();
        assert_eq!(e.code, code::INVALID_REQUEST);
        assert_eq!(fake.state().left, 90, "the burst's budget stands");
        fake.frame();
        assert!(step(wire::StepParams { ticks: Some(5) }).is_err(), "taken is not done");
        fake.drain();
        assert!(step(wire::StepParams { ticks: Some(5) }).is_ok());
    }

    /// A seek that cannot play its script leaves a running game running.
    #[test]
    fn an_invalid_seek_from_live_play_leaves_the_game_running() {
        let (_turn, fake) = fresh();
        assert!(!fake.state().held);
        let e = seek(params(30, None), |_| Err(invalid("no script named intro"))).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS);
        assert!(!fake.state().held, "the world is not frozen by a refused script");
        assert!(track().is_none());
        // One that was held stays held.
        fake.hold();
        let _ = seek(params(30, None), |_| Err(invalid("no script")));
        assert!(fake.state().held);
    }

    /// Play took the gate between the hold and the run: the seek says so
    /// rather than reserving a burst on a running game.
    #[test]
    fn a_run_on_a_mounted_gate_is_refused() {
        let (_turn, fake) = fresh();
        let e = seek(params(30, None), |_| {
            fake.release();
            Ok("Intro".into())
        })
        .unwrap_err();
        assert_eq!(e.code, code::INVALID_REQUEST);
        assert_eq!(fake.state().left, 0);
    }
}
