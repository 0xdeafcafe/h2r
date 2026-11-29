//! `x`: every call that leaves a lane's own function list
//! (docs/engine/ai-port-plan.md, "How `x::` is bound").
//!
//! `x::<group>::f<addr>(cx, ..)` takes the arguments the callee's own prologue
//! shows, in the order of "Rules for every lane" 3. The coordinator generates
//! the group files from the `PORTS` tables and the object and script crates'
//! own tables; a lane never edits them. `Host` is what the generated bodies
//! reach the world through when a callee has no typed port yet.

use crate::entry::{Args, Ret};

pub mod ai;
pub mod anim;
pub mod biped;
pub mod cache;
pub mod coll;
pub mod dev;
pub mod dmg;
pub mod fx;
pub mod game;
pub mod havok;
pub mod hs;
pub mod math;
pub mod obj;
pub mod players;
pub mod seat;
pub mod sound;
pub mod unit;
pub mod veh;
pub mod weap;


/// The callout seam: a callee outside the AI that has no typed port. In a
/// differential test the host runs the lifted callee on the IR interpreter;
/// in the game each use is a line in `sim-bridge/seam-ledger.toml`.
pub trait Host {
    /// Calls the guest function at `addr` with `args`.
    fn callout(&mut self, addr: u32, args: &Args) -> Ret;
}

/// A host that answers no call: a test whose function reaches no callout uses it.
pub struct NoHost;

impl Host for NoHost {
    fn callout(&mut self, addr: u32, _args: &Args) -> Ret {
        panic!("sim-ai: callout {addr:#x} reached with no host")
    }
}
