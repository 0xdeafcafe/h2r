//! Carrying on past a guest access to unmapped memory
//! (docs/runtime/switches.md, `H2_GAPS`).
//!
//! An access that faults on an unmapped address (a null object body plus a
//! field offset, most often) logs one error per faulting PC (per faulting address for a callback
//! continuation, whose PC is a fresh token each call), target `gap`,
//! and then succeeds: a read yields zeros and a write is dropped.
//! `H2_GAPS=panic` keeps the stop. Only `Unmapped` reads and writes carry
//! on: protection faults, access traps, MMIO and bad helper calls still
//! stop. Two paths reach it:
//!
//! - **Generated code**: `h2abi_v1_read`/`write` return 0, so the code goes
//!   on to the next instruction. Both tiers (clang and Cranelift) and the
//!   flat window's fixup landings reach memory faults through them. The PC
//!   is the instruction's.
//! - **Rust handlers** (ported sim bodies, HLE): `handler.rs` marks the
//!   thread with the handler's PC ([`RustScope`]) while one runs, and
//!   `Guest`'s accessors complete an unmapped access the same way instead
//!   of returning the fault, so the body goes on from its next statement.
//!   The PC is the handler's (its entry or resume site). A callback
//!   continuation's PC is a token, so its report also names the
//!   continuation's maker and the guest call it resumed after. Other threads
//!   (render, telemetry) are never marked and keep getting the fault.

use std::cell::Cell;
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

/// The Rust code a callback continuation stands for: the name its maker
/// gave it (`ExecCtx::call_guest_named`, else the closure's type name) and
/// the guest function whose return it resumes after.
pub(crate) type ContinuationSite = (&'static str, u32);

type Mark = Option<(u32, Option<ContinuationSite>)>;

thread_local! {
    /// The PC of the Rust handler running on this thread, if any, and for a
    /// callback continuation, whose PC is only a token, what it is.
    static RUST_PC: Cell<Mark> = const { Cell::new(None) };
}

/// Marks the thread as running the Rust handler at `pc` until dropped,
/// then restores the mark it found (a nested run's handler).
pub(crate) struct RustScope(Mark);

impl RustScope {
    pub(crate) fn enter(pc: u32, site: Option<ContinuationSite>) -> Self {
        Self(RUST_PC.with(|c| c.replace(Some((pc, site)))))
    }
}

impl Drop for RustScope {
    fn drop(&mut self) {
        RUST_PC.with(|c| c.set(self.0));
    }
}

/// [`skip`] for a `Guest` accessor: only inside a Rust handler, at its PC.
pub(crate) fn skip_in_rust(fault: &GuestFault) -> bool {
    RUST_PC
        .with(Cell::get)
        .is_some_and(|(pc, site)| skip(pc, site, fault))
}

/// The key a gap logs once under, and the words that say where it ran. A
/// token PC names nothing (a fresh one per call, in the control-only range
/// 0xb0000000..0xf0000000, not host or guest code), so a continuation is
/// told by its maker and the guest call it resumes after; a Rust handler or
/// generated access by its PC.
pub(crate) fn describe(
    pc: u32,
    site: Option<ContinuationSite>,
    addr: u32,
    what: &str,
) -> (String, String) {
    let token = (crate::continuation::BASE..crate::continuation::END).contains(&pc);
    match site {
        Some((origin, target)) => (
            format!("continuation {origin} {target:#x} {addr:#x} {what}"),
            format!(
                "pc {pc:#010x} (a callback token, not code): Rust continuation {origin}, \
                 resuming after guest call to {target:#010x}"
            ),
        ),
        None if token => (
            format!("continuation {addr:#x} {what}"),
            format!("pc {pc:#010x} (a callback token, not code)"),
        ),
        None => (format!("{pc:#x} {what}"), format!("pc {pc:#010x}")),
    }
}

/// Whether the fault at `pc` is one that carries on; logs it the first
/// time `pc` faults with that access. The caller then completes the access
/// as a no-op (zeros for a read).
pub(crate) fn skip(pc: u32, site: Option<ContinuationSite>, fault: &GuestFault) -> bool {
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
    let (key, place) = describe(pc, site, fault.addr, what);
    logging::log_once!(
        error,
        target: "gap",
        key: format_args!("unmapped-access {key}"),
        "unmapped guest {what} at {place}: {len} bytes at {addr:#010x}; {then}, carrying on \
         (H2_GAPS=panic stops here)",
        len = fault.len,
        addr = fault.addr,
    );
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_continuation_gap_names_its_maker_and_guest_call() {
        let (key, place) = describe(0xb000_9201, Some(("scenario_load", 0x1234)), 0x88, "read");
        assert!(place.contains("scenario_load"), "{place}");
        assert!(place.contains("0x00001234"), "{place}");
        assert!(key.contains("scenario_load") && key.contains("0x88"), "{key}");
        // Another resume of the same maker shares the key; another address does not.
        let (again, _) = describe(0xb000_a301, Some(("scenario_load", 0x1234)), 0x88, "read");
        assert_eq!(key, again);
        let (other, _) = describe(0xb000_9201, Some(("scenario_load", 0x1234)), 0x80, "read");
        assert_ne!(key, other);
    }

    #[test]
    fn plain_pcs_keep_their_own_key() {
        let (key, place) = describe(0x2_1000, None, 0x88, "write");
        assert_eq!(place, "pc 0x00021000");
        assert!(key.starts_with("0x21000"));
        let (_, token) = describe(0xb000_0401, None, 0x88, "read");
        assert!(token.contains("callback token"));
    }
}
