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
    /// The simulation is held first.
    fn run(&self, ticks: u32);
}

/// What a [`Gate`] reports.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GateState {
    /// No ticks run in real time.
    pub held: bool,
    /// Ticks of a burst still to run.
    pub left: u32,
    /// Ticks the loop has run, in bursts and in real time, since the
    /// process began. A seek's position is counted from it.
    pub ran: u64,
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

/// The answer for `track` with the gate at `g`.
pub fn view(track: Option<&Track>, g: GateState) -> Scrub {
    let tick = track.map_or(0, |t| {
        let since = g.ran.saturating_sub(t.ran0);
        u32::try_from(u64::from(t.base).saturating_add(since)).unwrap_or(u32::MAX)
    });
    Scrub {
        name: track.map(|t| t.name.clone()),
        tick,
        target: track.and_then(|t| t.target),
        left: g.left,
        running: g.left > 0,
        held: g.held,
    }
}

fn now(gate: &dyn Gate) -> Result<Value, RpcError> {
    let v = view(track().as_ref(), gate.state());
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
    let name = match (given, track()) {
        (Some(n), _) => n.to_owned(),
        (None, Some(t)) => t.name,
        (None, None) => return Err(invalid("name: the cutscene to seek")),
    };
    gate.hold();
    let name = if from == 0 { play(&name)? } else { name };
    set_track(Some(Track {
        name,
        base: from,
        ran0: gate.state().ran,
        target: Some(tick),
    }));
    if run > 0 {
        gate.run(run);
    }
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
    if !gate.state().held {
        return Err(RpcError::new(
            code::INVALID_REQUEST,
            "the simulation is running: cinematic.pause first",
        ));
    }
    if let Some(mut t) = track() {
        let at = view(Some(&t), gate.state());
        t.target = Some(at.tick.saturating_add(n));
        set_track(Some(t));
    }
    gate.run(n);
    now(&*gate)
}

/// `cinematic.restore`: the scrub ends. `stop` ends the played scripts'
/// threads and names them.
pub fn restore(stop: impl FnOnce() -> Vec<String>) -> Result<Value, RpcError> {
    let gate = gate()?;
    let was_scrubbing = track().is_some();
    set_track(None);
    gate.hold();
    let stopped = stop();
    serde_json::to_value(Restored { stopped, was_scrubbing })
        .map_err(|e| RpcError::new(code::UNAVAILABLE, e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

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

    #[test]
    fn the_position_is_the_base_plus_the_ticks_run_since() {
        let t = Track { name: "intro".into(), base: 60, ran0: 1000, target: Some(120) };
        let g = GateState { held: true, left: 20, ran: 1040 };
        let v = view(Some(&t), g);
        assert_eq!((v.tick, v.left, v.running, v.held), (100, 20, true, true));
        assert_eq!((v.name.as_deref(), v.target), (Some("intro"), Some(120)));
        let idle = view(None, GateState { held: false, left: 0, ran: 5 });
        assert_eq!((idle.tick, idle.running, idle.name), (0, false, None));
    }

    /// A gate that counts: `run` queues a burst the test then drains.
    #[derive(Default)]
    struct Fake {
        held: std::sync::atomic::AtomicBool,
        left: AtomicU32,
        ran: AtomicU64,
    }

    impl Gate for Fake {
        fn state(&self) -> GateState {
            GateState {
                held: self.held.load(Ordering::SeqCst),
                left: self.left.load(Ordering::SeqCst),
                ran: self.ran.load(Ordering::SeqCst),
            }
        }
        fn hold(&self) {
            self.held.store(true, Ordering::SeqCst);
            self.left.store(0, Ordering::SeqCst);
        }
        fn release(&self) {
            self.held.store(false, Ordering::SeqCst);
        }
        fn run(&self, ticks: u32) {
            self.held.store(true, Ordering::SeqCst);
            self.left.store(ticks, Ordering::SeqCst);
        }
    }

    impl Fake {
        fn drain(&self) {
            let n = self.left.swap(0, Ordering::SeqCst);
            self.ran.fetch_add(u64::from(n), Ordering::SeqCst);
        }
    }

    /// The statics are the process's: one test drives them all.
    #[test]
    fn seek_pause_step_and_restore_walk_a_cutscene() {
        // Without a gate every one says so.
        assert_eq!(seek(wire::SeekParams::default(), |_| unreachable!()).unwrap_err().code, code::UNAVAILABLE);
        assert_eq!(pause(wire::PauseParams::default()).unwrap_err().code, code::UNAVAILABLE);
        let fake = Arc::new(Fake::default());
        set_gate(fake.clone());

        // A seek with no name or a name nothing plays is refused.
        let nameless = wire::SeekParams { tick: Some(30), ..Default::default() };
        assert_eq!(seek(nameless, |_| unreachable!()).unwrap_err().code, code::INVALID_PARAMS);
        let params = |tick, from| wire::SeekParams {
            name: Some(" intro ".into()),
            tick: Some(tick),
            from,
        };
        let refused = seek(params(30, None), |_| Err(invalid("no script")));
        assert_eq!(refused.unwrap_err().code, code::INVALID_PARAMS);

        // From the top: the script is played, a burst of 90 queued.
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
        fake.release();
        let step_error = step(wire::StepParams { ticks: Some(3) }).unwrap_err();
        assert_eq!(step_error.code, code::INVALID_REQUEST);
        pause(wire::PauseParams { on: Some(true) }).unwrap();
        assert_eq!(step(wire::StepParams { ticks: Some(0) }).unwrap_err().code, code::INVALID_PARAMS);
        let v = step(wire::StepParams { ticks: Some(3) }).unwrap();
        assert_eq!((v["tick"].as_u64(), v["target"].as_u64(), v["left"].as_u64()), (Some(100), Some(103), Some(3)));
        fake.drain();

        // Pause with `on: false` lets it run; restore ends the scrub.
        let v = pause(wire::PauseParams { on: Some(false) }).unwrap();
        assert_eq!(v["held"], false);
        let v = restore(|| vec!["intro".into()]).unwrap();
        assert_eq!((v["was_scrubbing"].as_bool(), v["stopped"][0].as_str()), (Some(true), Some("intro")));
        assert!(fake.state().held, "restore holds");
        let v = restore(Vec::new).unwrap();
        assert_eq!(v["was_scrubbing"], false);
    }
}
