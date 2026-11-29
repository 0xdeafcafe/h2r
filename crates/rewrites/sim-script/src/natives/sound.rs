//! Sound builtins (`0x2ac9f0`). Each body is checked against its
//! evaluator's disassembly (`h2 disasm`). The impulse and looping builtins
//! (`0x2a9d70`..`0x2aa240`) call the sound system's own starts and move
//! with `sim-sound`'s typed entry points.
use super::{Body, Host, HostResult, Spec, VOID};
use hs::vm::Cell;

/// Sound state the builtins reach.
pub trait SoundHost {
    /// The sound globals' suppress byte (`[0x004ed288] + 0x241`) set: the
    /// ambience update is skipped once after a revert.
    fn suppress_ambience_update_on_revert(&mut self) -> HostResult<()>;
}

pub const SPECS: &[Spec] =
    &[Spec::new(0x002a_c9f0, "sound_suppress_ambience_update_on_revert", suppress_ambience_update as Body)];

/// `0x002ac9f0` (`sound_suppress_ambience_update_on_revert`).
fn suppress_ambience_update(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.suppress_ambience_update_on_revert()?;
    Ok(VOID)
}
