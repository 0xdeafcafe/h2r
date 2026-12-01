//! A slice that spends its transfers (`Machine::max_transfers_per_slice`)
//! without ending: by default the machine stops on `TransferLimit`; with
//! `Machine::transfer_yields` the host gets its thread back and the next
//! `run` resumes the thread first. The spinner is the browser's case: a
//! guest call made from an atomic continuation (an async hook body) that
//! spins on work only the host runs between steps, a flag here that the
//! test sets between runs.
mod common;
use common::*;
use kernel::{Machine, RunOutcome};
use runtime::{CpuAbi, Event, ExecCtx, TransferAbi};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Thread 1's entry: calls `SPIN` from an atomic continuation, as a hook
/// body does, and returns what it returned.
const BODY: u32 = CODE;
/// Spins, one transfer a trip and no counted memory access, until the
/// host's flag is set; then returns 1.
const SPIN: u32 = CODE + 0x100;

fn machine(transfers: u64, yields: Option<u64>) -> (Machine, Arc<AtomicBool>) {
    let h = Harness::new();
    let ready = Arc::new(AtomicBool::new(false));
    let seen = ready.clone();
    h.runtime.edit_dispatch(|d| {
        d.register_override(BODY, "test hook body", |cpu: &mut CpuAbi, ctx: &mut ExecCtx, _| {
            let rt = ctx.runtime().clone();
            let mut memory = rt.memory();
            ctx.call_guest_atomic(cpu, &mut memory, SPIN, "test body", |cpu: &mut CpuAbi, ctx: &mut ExecCtx| {
                ctx.memory().ret(cpu, 0)
            })
        });
        d.register_override(SPIN, "test spin", move |cpu: &mut CpuAbi, ctx: &mut ExecCtx, _| {
            if !seen.load(Ordering::SeqCst) {
                return Ok(TransferAbi::jump(SPIN));
            }
            cpu.eax = 1;
            ctx.memory().ret(cpu, 0)
        });
    });
    let mut m = Machine::new(h.runtime, h.kernel, h.cpu, STACK_BOTTOM, STACK_TOP).unwrap();
    m.max_transfers_per_slice = transfers;
    m.transfer_yields = yields;
    (m, ready)
}

fn stopped_on_limit(m: &Machine, outcome: &RunOutcome) -> bool {
    let RunOutcome::Stopped { thread, transfer } = outcome else {
        return false;
    };
    let event = m.thread(*thread).and_then(|t| t.ctx.event(transfer.event_id));
    matches!(event, Some(Event::TransferLimit))
}

#[test]
fn a_spent_budget_stops_the_machine_by_default() {
    let (mut m, _) = machine(1000, None);
    let outcome = m.run(10).unwrap();
    assert!(stopped_on_limit(&m, &outcome), "{outcome:?}");
    assert_eq!(m.held(), None);
}

#[test]
fn a_spent_budget_holds_the_thread_until_the_hosts_work_lets_it_on() {
    let (mut m, ready) = machine(1000, Some(5));
    // Each run ends on the spent budget at once, whatever its slice count:
    // the host has its thread back with the spinner held.
    for n in 1..=3 {
        assert_eq!(m.run(10).unwrap(), RunOutcome::SliceLimit);
        assert_eq!(m.held(), Some(1));
        assert_eq!(m.transfer_yields_taken(), n);
    }
    // The host's work between runs (a background job, in the browser).
    ready.store(true, Ordering::SeqCst);
    let outcome = m.run(10).unwrap();
    assert_eq!(outcome, RunOutcome::Complete { exits: [(1, 1)].into() });
    assert_eq!(m.held(), None);
    assert_eq!(m.preemptions(), 0, "the atomic body never gave up its thread");
}

#[test]
fn a_thread_held_too_often_in_a_row_stops_on_the_limit() {
    let (mut m, _) = machine(1000, Some(2));
    assert_eq!(m.run(10).unwrap(), RunOutcome::SliceLimit);
    assert_eq!(m.run(10).unwrap(), RunOutcome::SliceLimit);
    let outcome = m.run(10).unwrap();
    assert!(stopped_on_limit(&m, &outcome), "{outcome:?}");
    assert_eq!(m.transfer_yields_taken(), 2);
}
