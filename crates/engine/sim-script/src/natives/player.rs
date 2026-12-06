//! Players as a set (builtins at `0x2a0d10`). Each body is checked against
//! its evaluator's disassembly (`h2 disasm`).
use super::{Body, Host, HostResult, Spec};
use hs::vm::Cell;

/// The player table the builtins read.
pub trait PlayerHost {
    /// The unit handle of every player that has one, in player-table order
    /// (the player datum's `+0x2c`, none skipped).
    fn player_units(&mut self) -> HostResult<Vec<u32>>;
}

pub const SPECS: &[Spec] = &[Spec::new(0x002a_0d10, "players", players as Body)];

/// `0x002a0d10` (`players`): a new object list of the players' units. The
/// evaluator is `call 0x0029f480; mov ecx,[esp+8]; call 0x00209ae0`.
fn players(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    let units = h.player_units()?;
    Ok(Cell(h.new_list(&units)?))
}
