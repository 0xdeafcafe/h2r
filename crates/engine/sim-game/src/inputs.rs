//! What the rows of the game store read from stores the world does not hold
//! yet (docs/engine/sim-world/sim-world.md, "Store slots"): the engine's globals
//! and table, the players' data and the network session, the game time and
//! the save module's cell. Derived state, neither saved nor hashed; the
//! engine's seam imports it (`engine::game_seam`) at the points it imports
//! the records, so a row that calls a guest function that writes the game
//! store reads what the function left.
//!
//! `None` is a part the guest has not got: no game is loaded, or the part
//! does not apply (the results are not shown). A row that needs a part it
//! does not have does nothing, as a row over a store with no map has.

use crate::{engine, results, save_policy};

/// The inputs of rows 7, 17 and 22 (rows 19 to 23's are [`crate::rows::Env`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inputs {
    /// The engine's globals, the engine table and the game time.
    pub engine: Option<engine::Env>,
    /// Row 7's players, machines and session, read only while the results
    /// are shown.
    pub results: Option<Results>,
    /// Row 22's clock, constants and flags.
    pub save: Option<Save>,
    /// The cheats of the tick ([`crate::cheats::active`] when the crossing read the game).
    pub cheats: crate::cheats::Cheats,
}

/// What row 7 reads from the players and the network.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Results {
    /// The live players' data and the machines' ids; `teams_present` is
    /// left empty, the row takes it from the engine's words.
    pub inputs: results::Inputs,
    /// The network session, which the row reads when a machine row is used.
    pub net: results::Net,
}

/// What row 22 reads from the clock, the constants and the guest's flags.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Save {
    /// The world is loading (`[0x510c50]` is set and its `+5` byte is).
    pub loading: bool,
    /// The game is over (`E+0x1121`).
    pub over: bool,
    /// The players' globals' byte `+5` is set.
    pub players_blocked: bool,
    /// The clock and the policy's constants.
    pub clock: save_policy::Inputs,
    /// The save module's cell (`[[0x51ebf8]]`): the tick of the last save.
    pub cell: Option<u32>,
}
