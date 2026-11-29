//! AI builtins that touch the AI globals alone (`0x2a4dc0`). Each body is
//! checked against its evaluator's disassembly (`h2 disasm`). The builtins
//! that walk actors and squads (`ai_get_object`, `ai_living_count`,
//! `ai_actors`, `ai_vehicle_get` and the `cs_` family) stay with
//! `engine::hs_runtime::ai` until `sim-ai`'s store has a typed API.
use super::{Body, Host, HostResult, Spec, VOID};
use hs::vm::Cell;

/// AI state the builtins reach.
pub trait AiHost {
    /// The AI globals' dialogue byte (`[0x004f55d0] + 0x20`).
    fn set_dialogue_enabled(&mut self, enabled: u8) -> HostResult<()>;
}

pub const SPECS: &[Spec] = &[Spec::new(0x002a_4dc0, "ai_dialogue_enable", dialogue_enable as Body)];

/// `0x002a4dc0` (`ai_dialogue_enable`): the argument byte as it is.
fn dialogue_enable(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.set_dialogue_enabled(args[0].0 as u8)?;
    Ok(VOID)
}
