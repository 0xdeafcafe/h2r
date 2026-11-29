//! `AiCx`: everything a ported AI function reads and writes
//! (docs/engine/ai-port-plan.md, "The skeleton"), and `gap!`.

use sim_world::{Rng, Tick};

use crate::nav::Nav;
use crate::store::Ai;
use crate::tags::AiTags;
use crate::x;

/// The object store the AI calls into.
pub type Objects = sim_objects::ObjectTable;
/// The players store.
pub type Players = sim_players::PlayersState;
/// The game store.
pub type Game = sim_game::GameState;

/// The context of one AI call. A ported function takes `cx: &mut AiCx` first.
pub struct AiCx<'a> {
    pub ai: &'a mut Ai,
    pub objects: &'a mut Objects,
    pub players: &'a Players,
    pub game: &'a Game,
    /// The shared stream `[0x4e7408]`: one `rng.next_u32()` per retail draw, at the same place.
    pub rng: &'a mut Rng,
    pub tick: Tick,
    pub tags: &'a AiTags,
    pub nav: &'a Nav,
    /// How a call that leaves the AI's own functions is answered (`x`).
    pub host: &'a mut dyn x::Host,
}

/// A case a port cannot do yet. The only body an unported case may have:
/// it panics `sim-ai gap: <name> (<addr>)`, so a gap reached in the game is a
/// named crash. Never a call to lifted code, never a default value.
#[macro_export]
macro_rules! gap {
    ($name:expr, $addr:expr) => {
        panic!("sim-ai gap: {} ({:#x})", $name, $addr)
    };
}
