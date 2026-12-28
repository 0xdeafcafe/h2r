//! A saved state's threads for changed scripts
//! (docs/formats/hs/script-swap.md, "The threads").
//!
//! The VM reads a script's root each time its thread stands at the root
//! frame, so a thread that is not inside the script runs the new text by
//! itself. One that is inside starts again or finishes the old text, as
//! asked.

use std::collections::BTreeSet;

use super::state::VmState;
use super::thread::{Category, DORMANT, FINISHED, Frame, Thread};
use crate::Datum;

/// What becomes of a thread that is inside a changed script.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Threads {
    /// It starts the new text from its top at the next update.
    #[default]
    StartAgain,
    /// It finishes the old text, and the new one runs from the next time.
    Finish,
}

/// How a changed script stands after the swap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stands {
    /// No thread runs it: it is called, or something starts it.
    NoThread,
    /// Its thread runs the new text from the top.
    StartsAgain,
    /// Its thread is still inside the old text.
    Finishing,
    /// It sleeps until something wakes it, and then runs the new text.
    Asleep,
    /// It ran to its end before the swap and does not run again.
    Finished,
}

fn from_the_top(t: &mut Thread, wake: i32) {
    t.frames.truncate(1);
    t.frames[0] = Frame::new(Datum::NULL);
    t.flags = 0;
    t.wake = wake;
    t.saved_wake = 0;
}

impl VmState {
    /// Settle the threads of `script`, whose text changed. `run_finished`
    /// starts one that had ended.
    pub fn swap_script(&mut self, script: u16, threads: Threads, run_finished: bool) -> Stands {
        let mut stands = Stands::NoThread;
        for t in self.pool.slots.iter_mut().flatten().filter(|t| t.script == Some(script)) {
            let inside = t.frames.len() > 1;
            stands = match (t.wake, threads) {
                (FINISHED, _) if run_finished => {
                    from_the_top(t, 0);
                    Stands::StartsAgain
                }
                (FINISHED, _) => Stands::Finished,
                (_, Threads::Finish) if inside => Stands::Finishing,
                (DORMANT, _) => {
                    from_the_top(t, DORMANT);
                    Stands::Asleep
                }
                _ => {
                    from_the_top(t, 0);
                    Stands::StartsAgain
                }
            };
        }
        stands
    }

    /// A thread for script `script`, new to the level, as the level's load
    /// gives one to each startup, dormant and continuous script. `None`
    /// for a kind that gets no thread; `Some(false)` with no slot left.
    pub fn start_new_script(&mut self, script: u16, kind: u16) -> Option<bool> {
        (kind <= 2).then(|| self.pool.allocate(Category::Script, Some(script), kind == 1).is_some())
    }

    /// The scripts whose threads are inside the text at `nodes`, but for
    /// `script`'s own.
    pub fn inside(&self, nodes: &BTreeSet<usize>, script: u16) -> Vec<u16> {
        let within = |t: &&Thread| t.frames.iter().skip(1).any(|f| f.expr != Datum::NULL && nodes.contains(&f.expr.slot()));
        let found: BTreeSet<u16> = (self.pool.slots.iter().flatten())
            .filter(|t| t.script != Some(script))
            .filter(within)
            .filter_map(|t| t.script)
            .collect();
        found.into_iter().collect()
    }
}
