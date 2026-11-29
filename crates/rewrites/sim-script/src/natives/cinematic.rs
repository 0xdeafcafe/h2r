//! Cinematic state: the skip flag, the letterbox, the outro (builtins at
//! `0x2a9780`, `0x2a97a0`, `0x2a9810`, `0x2ac3e0`). Each body is checked
//! against its evaluator's disassembly (`h2 disasm`).
//!
//! `cinematic_start` (`0x2a9740`) and `cinematic_stop` (`0x2a9760`) call
//! `0x0013bff0` and `0x0013ca80`, the cinematic system's own entry and
//! exit; they move here with that system.
use super::{Body, Host, HostResult, Spec, VOID};
use hs::vm::Cell;

/// The cinematic state block (`[0x00510c50]`).
pub trait CinematicHost {
    /// The skip byte (`+6`).
    fn set_skip(&mut self, skipping: bool) -> HostResult<()>;
    /// The letterbox in one step: the shown byte (`+4`) as given, and the
    /// amount (`+0`, bits).
    fn set_letterbox_immediate(&mut self, shown: u8, amount: u32) -> HostResult<()>;
    /// The outro byte (`+0x22`) set.
    fn start_outro(&mut self) -> HostResult<()>;
}

/// 1.0 (`[0x0045dbc0]`), the full letterbox.
const LETTERBOX_FULL: u32 = 0x3f80_0000;

pub const SPECS: &[Spec] = &[
    Spec::new(0x002a_9780, "cinematic_skip_start_internal", skip_start as Body),
    Spec::new(0x002a_97a0, "cinematic_skip_stop_internal", skip_stop),
    Spec::new(0x002a_9810, "cinematic_show_letterbox_immediate", show_letterbox_immediate),
    Spec::new(0x002a_c3e0, "cinematic_outro_start", outro_start),
];

/// `0x002a9780` (`cinematic_skip_start_internal`).
fn skip_start(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.set_skip(true)?;
    Ok(VOID)
}

/// `0x002a97a0` (`cinematic_skip_stop_internal`).
fn skip_stop(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.set_skip(false)?;
    Ok(VOID)
}

/// `0x002a9810` (`cinematic_show_letterbox_immediate`): the argument byte
/// is stored as it is; the amount is 1.0 for a nonzero byte, else 0.
fn show_letterbox_immediate(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let shown = args[0].0 as u8;
    h.set_letterbox_immediate(shown, if shown != 0 { LETTERBOX_FULL } else { 0 })?;
    Ok(VOID)
}

/// `0x002ac3e0` (`cinematic_outro_start`).
fn outro_start(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.start_outro()?;
    Ok(VOID)
}
