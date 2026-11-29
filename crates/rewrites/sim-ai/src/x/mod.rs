//! `x`: every call that leaves a lane's own function list
//! (docs/engine/ai-port-plan.md, "How `x::` is bound").
//!
//! `x::<group>::f<addr>(cx, ..)` takes the arguments the callee's own prologue
//! shows, in the order of "Rules for every lane" 3. The coordinator generates
//! the group files from the `PORTS` tables and the object and script crates'
//! own tables; a lane never edits them. `Host` is what the generated bodies
//! reach the world through when a callee has no typed port yet.

use crate::entry::{Args, Ret};

mod ai;
mod anim;
mod biped;
mod cache;
mod coll;
mod dev;
mod dmg;
mod fx;
mod game;
mod havok;
mod hs;
mod math;
mod obj;
mod players;
mod seat;
mod sound;
mod unit;
mod veh;
mod weap;

pub use ai::*;
pub use anim::*;
pub use biped::*;
pub use cache::*;
pub use coll::*;
pub use dev::*;
pub use dmg::*;
pub use fx::*;
pub use game::*;
pub use havok::*;
pub use hs::*;
pub use math::*;
pub use obj::*;
pub use players::*;
pub use seat::*;
pub use sound::*;
pub use unit::*;
pub use veh::*;
pub use weap::*;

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
