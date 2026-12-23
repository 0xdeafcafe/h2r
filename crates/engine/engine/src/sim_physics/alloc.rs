//! The memory system's four virtuals (docs/engine/sim-havok/havok-step.md,
//! "Allocator"), which Halo's world builders call as well as the step.
//! The model is `sim_havok::mem`: the entry decodes as a [`mem::Call`] from
//! its frame, runs on a journal, and the journal is stored when the model
//! covers the route. A route it does not cover (the overflow object, an
//! unexpected vtable) is `supported == false` and the guest runs.
//!
//! Registers: ebx, esi, edi, ebp and esp are as retail leaves them. eax is
//! the pointer (allocations); frees return nothing a caller reads. ecx, edx
//! and the arithmetic flags are caller-saved scratch in retail and are
//! left undefined here.
use super::*;
use sim_havok::mem::{self, Journal, Returned, Words};
use std::collections::BTreeMap;

pub(super) struct View<'a>(pub &'a Guest);

impl Words for View<'_> {
    fn get(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }
}

/// The entry's call, from the frame: the pool in ecx, then the three stack
/// words the widest entry reads (all three must be readable).
fn call(point: u32, c: &CpuAbi, g: &Guest) -> Option<mem::Call> {
    let at = |n: u32| g.u32(c.esp.wrapping_add(4 + 4 * n)).ok();
    mem::Call::decode(point, c.ecx, &[at(0)?, at(1)?, at(2)?])
}

/// What the entry computes: the stores, `eax`, and the stack cleanup.
struct Outcome {
    writes: BTreeMap<u32, u32>,
    eax: u32,
    pop: u32,
}

fn model(call: mem::Call, g: &Guest) -> Option<Outcome> {
    let view = View(g);
    let mut j = Journal::new(&view);
    let eax = match call.run(&mut j)? {
        Returned::Eax(v) => v,
        Returned::Unread => 0,
    };
    Some(Outcome { writes: j.finish(), eax, pop: call.pop() })
}

/// Whether the model covers this call: it runs the entry on a journal and
/// discards it.
pub(super) fn supported(point: u32, c: &CpuAbi, g: &Guest) -> bool {
    let Some(out) = call(point, c, g).and_then(|call| model(call, g)) else { return false };
    // The stores must be writable before any of them happens.
    out.writes.keys().all(|a| g.check(*a, 4, runtime::guest::Access::Write, 1).is_ok())
}

pub(super) fn run(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Result<TransferAbi> {
    let call = call(pc, c, g).ok_or(GuestFault {
        addr: c.esp, len: 4, access: runtime::guest::Access::Read,
        reason: runtime::guest::FaultReason::Unmapped,
    })?;
    let out = model(call, g).expect("supported() ran the model first");
    for (addr, value) in out.writes {
        g.set_u32(addr, value)?;
    }
    c.eax = out.eax;
    c.eflags_defined &= !ARITH;
    g.ret(c, out.pop)
}
