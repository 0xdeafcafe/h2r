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
//!   The PC is the handler's (its entry or resume site). Other threads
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

thread_local! {
    /// The PC of the Rust handler running on this thread, if any.
    static RUST_PC: Cell<Option<u32>> = const { Cell::new(None) };
}

/// Marks the thread as running the Rust handler at `pc` until dropped,
/// then restores the mark it found (a nested run's handler).
pub(crate) struct RustScope(Option<u32>);

impl RustScope {
    pub(crate) fn enter(pc: u32) -> Self {
        Self(RUST_PC.with(|c| c.replace(Some(pc))))
    }
}

impl Drop for RustScope {
    fn drop(&mut self) {
        RUST_PC.with(|c| c.set(self.0));
    }
}

/// [`skip`] for a `Guest` accessor: only inside a Rust handler, at its PC.
pub(crate) fn skip_in_rust(fault: &GuestFault) -> bool {
    RUST_PC.with(Cell::get).is_some_and(|pc| skip(pc, fault))
}

/// Whether the fault at `pc` is one that carries on; logs it the first
/// time `pc` faults with that access. The caller then completes the access
/// as a no-op (zeros for a read).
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
    // A callback continuation runs at a token (crate::continuation) that is
    // fresh for every call, so a token keys nothing: those log once per
    // faulting address instead.
    let token = (crate::continuation::BASE..crate::continuation::END).contains(&pc);
    let site = if token { format!("continuation {:#x}", fault.addr) } else { format!("{pc:#x}") };
    logging::log_once!(
        error,
        target: "gap",
        key: format_args!("unmapped-access {site} {what}"),
        "unmapped guest {what} at pc {pc:#010x}: {len} bytes at {addr:#010x}; {then}, carrying on \
         (H2_GAPS=panic stops here)",
        len = fault.len,
        addr = fault.addr,
    );
    true
}
