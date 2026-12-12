//! The simulation mounted or not (docs/apps/studio/game-view.md, "Sim
//! unmounted"): an editor-mode game at rest runs no game tick, so no AI,
//! physics, script or object moves, while the main loop goes on and the
//! renderer draws the whole frame every display frame (world, objects,
//! sky, clouds, the lighting, post) from the tool's private camera
//! (`render.view`).
//!
//! The gate is the engine's own question: once a frame the main loop asks
//! how many ticks to run (`GAME_UPDATE_TICKS`, the count in `eax`, the
//! frame's elapsed seconds written at `ebx`). Unmounted, the answer is 0
//! and 0 seconds, as Theater's pause answers it
//! (`game_theater::theater::pacing`); the loop's other items (input, the
//! camera director, sound) and the render run as before. Mounted, the
//! hook leaves the engine's answer alone.
//!
//! ```text
//!  main loop ─ GAME_UPDATE_TICKS(eax) ─┬─ mounted:   eax ticks run
//!                                      └─ unmounted: 0 ticks, 0.0 s
//!            ─ frame update, director, sound ─ render (every frame)
//! ```
//!
//! `sim.mount {mounted}` sets it (Studio's Play mounts it, Stop unmounts
//! it); `--editor-hold` unmounts it as the level loads
//! (`level_boot::set_holder`). The agent is told each change
//! ([`agent::Agent::set_unmounted`]) so it reads the level between slices.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use agent_proto::{RpcError, code};
use guest_layout::GuestMemory;
use hooks::{Builder, Feature, Manifest};
use serde_json::{Value, json};

pub const ID: &str = "sim-mount";

/// `sim.mount`: read or set whether the simulation runs.
pub const METHOD: &str = "sim.mount";

static MOUNTED: AtomicBool = AtomicBool::new(true);
/// Ticks of a burst left (`cinematic.seek`, `cinematic.step`): an
/// unmounted frame runs up to [`BURST_PER_FRAME`] of them, with the
/// engine's own count ignored, until none are left.
static BURST: AtomicU32 = AtomicU32::new(0);
/// Ticks the gate has let run, in a burst or in real time.
static RAN: AtomicU64 = AtomicU64::new(0);

/// The most ticks a burst runs in one frame: the frame loop runs them
/// back to back, as it catches up after a slow frame.
pub const BURST_PER_FRAME: u32 = 60;
/// Seconds of game time a tick is (30 a second).
const TICK_SECONDS: f32 = 1.0 / 30.0;

type Listener = Arc<dyn Fn(bool) + Send + Sync>;
static LISTENER: Mutex<Option<Listener>> = Mutex::new(None);

type Once = Box<dyn FnOnce() + Send>;
static ON_MOUNT: Mutex<Vec<Once>> = Mutex::new(Vec::new());

/// Runs `f` once, the next time the simulation is mounted: the work a game
/// held at rest leaves until Play (the bots' nav worker, `boot`). The game
/// is mounted until its level loads and holds, so this is asked before the
/// hold and runs at the mount after it.
pub fn on_next_mount(f: impl FnOnce() + Send + 'static) {
    ON_MOUNT.lock().unwrap_or_else(|e| e.into_inner()).push(Box::new(f));
}

/// Whether the simulation runs (the default).
pub fn mounted() -> bool {
    MOUNTED.load(Ordering::Relaxed)
}

/// Mounts (`true`) or unmounts the simulation from the next frame on.
/// Answers whether it changed.
pub fn set_mounted(on: bool) -> bool {
    let changed = MOUNTED.swap(on, Ordering::Relaxed) != on;
    if changed {
        logging::info!(target: "sim_mount", "the simulation is {}", if on { "mounted" } else { "unmounted: no ticks, every frame drawn" });
        let listener = LISTENER.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(listener) = listener {
            listener(!on);
        }
        if on {
            let due = std::mem::take(&mut *ON_MOUNT.lock().unwrap_or_else(|e| e.into_inner()));
            due.into_iter().for_each(|f| f());
        }
    }
    changed
}

/// Whether the bots' nav worker waits for Play: a game a tool holds at rest
/// (`--editor-hold`) with no bots asked for runs no bot until the first
/// mount, and the worker's grids starve the level's own load meanwhile
/// (docs/apps/studio/notes/2026-12-07-game-boot-timeline.md).
pub fn defers_bot_nav(editor: bool, hold: bool, bots_asked: bool) -> bool {
    editor && hold && !bots_asked
}

/// The tick count the frame runs: the engine's own when mounted, none
/// when not, except one when the agent's queued calls wait for a turn
/// (`agent::sim::calls::rest_tick_wanted`): that tick makes the calls and
/// runs no simulation.
pub fn frame_ticks(asked: u32, mounted: bool, calls_wait: bool) -> u32 {
    match (mounted, calls_wait) {
        (true, _) => asked,
        (false, true) => asked.min(1),
        (false, false) => 0,
    }
}

/// What a frame runs of a burst: its ticks and the ticks left after them,
/// `None` when none are left. `per_frame` is the frame's most.
pub fn burst_take(left: u32, per_frame: u32) -> Option<(u32, u32)> {
    let n = left.min(per_frame);
    (n > 0).then_some((n, left - n))
}

/// Takes this frame's share of the burst.
fn take_burst() -> Option<u32> {
    let (n, rest) = burst_take(BURST.load(Ordering::Relaxed), BURST_PER_FRAME)?;
    BURST.store(rest, Ordering::Relaxed);
    Some(n)
}

/// The tick gate `cinematic.*` drives (`agent::cinematic::scrub::Gate`).
struct Scrubber;

impl agent::cinematic::scrub::Gate for Scrubber {
    fn state(&self) -> agent::cinematic::scrub::GateState {
        agent::cinematic::scrub::GateState {
            held: !mounted(),
            left: BURST.load(Ordering::Relaxed),
            ran: RAN.load(Ordering::Relaxed),
        }
    }

    fn hold(&self) {
        BURST.store(0, Ordering::Relaxed);
        set_mounted(false);
    }

    fn release(&self) {
        BURST.store(0, Ordering::Relaxed);
        set_mounted(true);
    }

    fn run(&self, ticks: u32) {
        set_mounted(false);
        BURST.store(ticks, Ordering::Relaxed);
    }
}

/// Writes the unmounted answer: no ticks (`eax`) and no elapsed seconds
/// (the float at `elapsed`). Nothing else is written.
fn answer_none(m: &mut dyn GuestMemory, eax: &mut u32, elapsed: u32) -> Result<(), String> {
    *eax = 0;
    m.write(elapsed, &0f32.to_le_bytes()).map_err(|_| format!("cannot write the frame's elapsed time at {elapsed:#x}"))
}

/// The gate on `GAME_UPDATE_TICKS`.
pub struct SimMount;

impl Feature for SimMount {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "The simulation unmounted: no ticks, every frame drawn").doc("docs/apps/studio/game-view.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), hooks::BuildError> {
        // The switch is a tool's control, like a pause: no guest state of
        // its own to save.
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        b.raw().before(&guest_layout::points::GAME_UPDATE_TICKS, "sim mount", |c| {
            if mounted() {
                RAN.fetch_add(u64::from(c.cpu.eax), Ordering::Relaxed);
                return Ok(hooks::Flow::Continue);
            }
            // A burst runs its ticks whatever the engine asked, with the
            // time they take written as the frame's elapsed.
            if let Some(n) = take_burst() {
                c.cpu.eax = n;
                RAN.fetch_add(u64::from(n), Ordering::Relaxed);
                let seconds = n as f32 * TICK_SECONDS;
                let wrote = {
                    let mut memory = c.ctx.memory();
                    let m: &mut dyn GuestMemory = &mut *memory;
                    m.write(c.cpu.ebx, &seconds.to_le_bytes())
                };
                if wrote.is_err() {
                    logging::warn!(target: "sim_mount", "cannot write the burst's elapsed time at {:#x}", c.cpu.ebx);
                }
                return Ok(hooks::Flow::Continue);
            }
            if c.cpu.eax == 0 {
                return Ok(hooks::Flow::Continue);
            }
            let asked = c.cpu.eax;
            let mut eax = asked;
            let result = {
                let mut memory = c.ctx.memory();
                answer_none(&mut *memory, &mut eax, c.cpu.ebx)
            };
            c.cpu.eax = frame_ticks(asked, false, agent::sim::calls::rest_tick_wanted());
            if let Err(why) = result {
                logging::warn!(target: "sim_mount", "{why}");
            }
            Ok(hooks::Flow::Continue)
        })
        // The gate's answer stands over any other (a film's pacing).
        .last();
        Ok(())
    }
}

/// Adds the gate to a played game's plan.
pub fn install(registry: &mut hooks::Registry) -> anyhow::Result<()> {
    registry.add(&SimMount).map_err(|e| anyhow::anyhow!("sim mount: {e}"))?;
    Ok(())
}

/// `sim.mount {mounted?}`: with `mounted` sets it, and answers
/// `{mounted}`. The agent hears each change.
pub fn install_method(agent: &agent::Agent) {
    agent::cinematic::scrub::set_gate(Arc::new(Scrubber));
    let told = agent.clone();
    *LISTENER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(move |unmounted| told.set_unmounted(unmounted)));
    agent.set_unmounted(!mounted());
    agent.add_method(METHOD, agent::Access::Act, |p: Value| {
        match p.get("mounted") {
            None | Some(Value::Null) => {}
            Some(Value::Bool(on)) => {
                set_mounted(*on);
            }
            Some(_) => return Err(RpcError::new(code::INVALID_PARAMS, "mounted: true or false")),
        }
        Ok(json!({"mounted": mounted()}))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::FlatMemory;

    /// Unmounted, the frame runs no tick and no time passes; mounted, the
    /// engine's count stands.
    #[test]
    fn unmounted_the_frame_ticks_nothing() {
        assert_eq!(frame_ticks(3, true, true), 3);
        assert_eq!(frame_ticks(3, false, false), 0);
        // Queued calls get one tick's turn, which runs no simulation.
        assert_eq!(frame_ticks(3, false, true), 1);
        assert_eq!(frame_ticks(0, false, true), 0);
        let mut mem = FlatMemory::new(0x8000, 0x100);
        mem.write(0x8010, &(1.0f32 / 30.0).to_le_bytes()).unwrap();
        let mut eax = 2;
        answer_none(&mut mem, &mut eax, 0x8010).unwrap();
        assert_eq!(eax, 0);
        let mut b = [0u8; 4];
        mem.read(0x8010, &mut b).unwrap();
        assert_eq!(f32::from_le_bytes(b), 0.0);
    }

    /// A burst gives each frame its share until it is spent.
    #[test]
    fn a_burst_runs_sixty_ticks_a_frame_until_none_are_left() {
        assert_eq!(burst_take(150, BURST_PER_FRAME), Some((60, 90)));
        assert_eq!(burst_take(90, BURST_PER_FRAME), Some((60, 30)));
        assert_eq!(burst_take(30, BURST_PER_FRAME), Some((30, 0)));
        assert_eq!(burst_take(0, BURST_PER_FRAME), None);
    }

    /// Only a held editor game with no bots leaves the nav worker for Play.
    #[test]
    fn only_a_held_editor_game_without_bots_defers_the_nav_worker() {
        assert!(defers_bot_nav(true, true, false));
        assert!(!defers_bot_nav(true, true, true), "--bots needs the mesh at once");
        assert!(!defers_bot_nav(true, false, false), "a running editor game plays at once");
        assert!(!defers_bot_nav(false, true, false), "a plain game");
    }

    /// What waits for Play runs once, at the mount after the hold.
    #[test]
    fn work_left_for_play_runs_once_at_the_next_mount() {
        let ran = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let r = Arc::clone(&ran);
        on_next_mount(move || {
            r.fetch_add(1, Ordering::Relaxed);
        });
        set_mounted(false);
        assert_eq!(ran.load(Ordering::Relaxed), 0, "not at the hold");
        assert!(set_mounted(true));
        assert_eq!(ran.load(Ordering::Relaxed), 1);
        set_mounted(false);
        set_mounted(true);
        assert_eq!(ran.load(Ordering::Relaxed), 1, "once");
    }

    /// The switch says when it changed, and a listener hears it.
    #[test]
    fn the_switch_tells_its_listener() {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let h = Arc::clone(&heard);
        *LISTENER.lock().unwrap() = Some(Arc::new(move |unmounted| h.lock().unwrap().push(unmounted)));
        assert!(set_mounted(false));
        assert!(!mounted());
        assert!(!set_mounted(false), "no change");
        assert!(set_mounted(true));
        assert_eq!(*heard.lock().unwrap(), [true, false]);
        *LISTENER.lock().unwrap() = None;
    }
}
