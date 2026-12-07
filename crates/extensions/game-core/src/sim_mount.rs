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

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use agent_proto::{RpcError, code};
use guest_layout::GuestMemory;
use hooks::{Builder, Feature, Manifest};
use serde_json::{Value, json};

pub const ID: &str = "sim-mount";

/// `sim.mount`: read or set whether the simulation runs.
pub const METHOD: &str = "sim.mount";

static MOUNTED: AtomicBool = AtomicBool::new(true);

type Listener = Arc<dyn Fn(bool) + Send + Sync>;
static LISTENER: Mutex<Option<Listener>> = Mutex::new(None);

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
    }
    changed
}

/// The tick count the frame runs: the engine's own when mounted, none
/// when not.
pub fn frame_ticks(asked: u32, mounted: bool) -> u32 {
    if mounted { asked } else { 0 }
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
            if mounted() || c.cpu.eax == 0 {
                return Ok(hooks::Flow::Continue);
            }
            let mut eax = c.cpu.eax;
            let result = {
                let mut memory = c.ctx.memory();
                answer_none(&mut *memory, &mut eax, c.cpu.ebx)
            };
            c.cpu.eax = frame_ticks(eax, false);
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
        assert_eq!(frame_ticks(3, true), 3);
        assert_eq!(frame_ticks(3, false), 0);
        let mut mem = FlatMemory::new(0x8000, 0x100);
        mem.write(0x8010, &(1.0f32 / 30.0).to_le_bytes()).unwrap();
        let mut eax = 2;
        answer_none(&mut mem, &mut eax, 0x8010).unwrap();
        assert_eq!(eax, 0);
        let mut b = [0u8; 4];
        mem.read(0x8010, &mut b).unwrap();
        assert_eq!(f32::from_le_bytes(b), 0.0);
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
