//! Carrying on past a guest access to unmapped memory
//! (docs/runtime/switches.md, `H2_GAPS`).
//!
//! A generated load or store that faults on an unmapped address (a null
//! object body plus a field offset, most often) logs one error per faulting
//! PC, target `gap`, and then succeeds: a read yields zeros and a write is
//! dropped. The helper returns 0, so generated code goes on to the next
//! instruction exactly as after any access; both tiers (clang and
//! Cranelift) and the flat window's fixup landings reach memory faults
//! through these helpers. `H2_GAPS=panic` keeps the stop. Only `Unmapped`
//! reads and writes carry on: protection faults, access traps, MMIO and
//! bad helper calls still stop.

use std::sync::atomic::{AtomicU8, Ordering};

use crate::GuestFault;
use crate::guest::{Access, FaultReason};

/// 0 follows `H2_GAPS`; 1 carries on; 2 stops.
static MODE: AtomicU8 = AtomicU8::new(0);

/// Overrides `H2_GAPS` for this process's unmapped accesses: `Some(true)`
/// carries on, `Some(false)` stops, `None` follows the switch again. For a
/// test binary that proves the carry-on path while xtask sets
/// `H2_GAPS=panic`.
#[doc(hidden)]
pub fn set_carry_on(mode: Option<bool>) {
    MODE.store(
        match mode {
            None => 0,
            Some(true) => 1,
            Some(false) => 2,
        },
        Ordering::Relaxed,
    );
}

fn carries_on() -> bool {
    match MODE.load(Ordering::Relaxed) {
        1 => true,
        2 => false,
        _ => !logging::gap::panics(),
    }
}

/// Whether the fault at `pc` is one that carries on; logs it the first
/// time `pc` faults. The caller then completes the access as a no-op
/// (zeros for a read).
pub(crate) fn skip(pc: u32, fault: &GuestFault) -> bool {
    if fault.reason != FaultReason::Unmapped
        || !matches!(fault.access, Access::Read | Access::Write)
        || !carries_on()
    {
        return false;
    }
    let (what, then) = match fault.access {
        Access::Read => ("read", "read as 0"),
        _ => ("write", "write dropped"),
    };
    logging::log_once!(
        error,
        target: "gap",
        key: format_args!("unmapped-access {pc:#x}"),
        "unmapped guest {what} at pc {pc:#010x}: {len} bytes at {addr:#010x}; {then}, carrying on \
         (H2_GAPS=panic stops here)",
        len = fault.len,
        addr = fault.addr,
    );
    true
}
