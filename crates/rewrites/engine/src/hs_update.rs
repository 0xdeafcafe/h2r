//! Tick phase 8, the HaloScript update `0x00209310` (`SCRIPT_UPDATE`), in
//! Rust (docs/formats/hs/hs_vm.md, "Guest adapter"; docs/rewrites/sim-rewrite.md,
//! "The tick driver"). The scheduler is the Rust VM's
//! ([`crate::hs_runtime::update`]); the tail call's object-list sweep is
//! [`crate::hs_object_lists::sweep`].
//!
//! The guest body, whole:
//!
//! | Step | Guest | Here |
//! |---|---|---|
//! | 1 | scripts off (`[0x4f9388]` 0): return | the same, and no tail call |
//! | 2 | the tick `[[0x510c54] + 8]`, kept for the pass | `Vm::update` reads it once |
//! | 3 | each thread in slot order that is not external and whose wake `+8` is in `0..=tick`: `call 0x209850` | `Vm::update`; a builtin with no Rust body parks the pass and its lifted evaluator runs ([`crate::hs_guest`]) |
//! | 4 | the scripts-on byte read again after each thread | the VM's own switch |
//! | 5 | `jmp 0x1deed0` (a tail call, nothing on the stack) | [`crate::hs_object_lists::sweep`] |
//! | 6 | none (ours) | with `game.skip_cutscenes` on, [`crate::cinematic_skip::after_scripts`] asks for a skippable cutscene's skip |
//!
//! With no map's scripts loaded in the VM there are no threads, as after
//! the guest's own clear.

use guest_layout::entry::{Cx, EntryError};
use guest_layout::memory::MemFault;
use std::sync::Mutex;

/// The phase's guest entry.
pub const ENTRY: u32 = 0x0020_9310;
/// The thread executor the lifted scheduler handed each thread to; the VM
/// replaces it.
pub const EXECUTE: u32 = 0x0020_9850;
/// The update's tail call, the object-list sweep ([`crate::hs_object_lists`]).
pub const AFTER: u32 = crate::hs_object_lists::ENTRY;
/// Scripts on.
pub const ENABLED: u32 = 0x004f_9388;

/// The phase's counters since start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Updates with scripts on.
    pub passes: u64,
    /// Thread executions the VM made, from its own count.
    pub executed: u64,
}

static STATS: Mutex<Stats> = Mutex::new(Stats { passes: 0, executed: 0 });

pub fn stats() -> Stats {
    let mut s = *STATS.lock().unwrap_or_else(|e| e.into_inner());
    s.executed = crate::hs_runtime::executions();
    s
}

/// The phase. `reserve` is the stack the driver keeps below its entry.
pub async fn run(cx: &Cx, reserve: u32) -> Result<(), EntryError> {
    if cx.read(|m| m.u8(ENABLED))? == 0 {
        return Ok(());
    }
    STATS.lock().unwrap_or_else(|e| e.into_inner()).passes += 1;
    crate::hs_runtime::update(cx, reserve).await?;
    cx.write(|m| -> Result<(), MemFault> {
        crate::hs_object_lists::sweep(m)?;
        // `game.skip_cutscenes`: a skippable cutscene the scripts started
        // is skipped as a press skips it (crate::cinematic_skip).
        crate::cinematic_skip::after_scripts(m, crate::cinematic_skip::auto())?;
        Ok(())
    })?;
    Ok(())
}
