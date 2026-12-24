//! What the natively run callback ports share: the port table's type and
//! installer, the instruction effects and the differential harness.

use runtime::events::{GuestException, StopReason};
use runtime::{CpuAbi, Dispatch, ExecCtx, Guest, GuestFault, TransferAbi};

pub(super) mod cpu;
#[cfg(test)]
pub(super) mod harness;

/// Run a body from the block at the given address. `TransferAbi::fault(0)`
/// is an unmasked SIMD exception at EIP; `cpu::x87_pending` and
/// `cpu::x87_unmodelled` are the x87 ones.
type Body = fn(&mut CpuAbi, &mut Guest, u32) -> Result<TransferAbi, GuestFault>;

pub(super) struct Port {
    pub(super) entry: u32,
    /// Retail's extent and the FNV-1a of those bytes.
    pub(super) len: usize,
    pub(super) hash: u32,
    pub(super) body: Body,
    /// The return addresses of its calls, and the functions it calls by
    /// address. Calls through guest pointers are not listed.
    pub(super) resumes: &'static [u32],
    pub(super) calls: &'static [u32],
}

pub(super) fn fnv1a(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5, |hash, &byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

/// The SSE and x87 helpers return a fault or stop without an event, with EIP
/// at the instruction. Record it after releasing guest memory.
fn finish(cpu: &CpuAbi, ctx: &mut ExecCtx, transfer: TransferAbi) -> TransferAbi {
    let exception = if transfer == TransferAbi::fault(0) {
        Some(GuestException::SimdException)
    } else if transfer == cpu::x87_pending() {
        Some(GuestException::FpError { status: cpu.x87.status })
    } else if transfer == cpu::x87_unmodelled() {
        None
    } else {
        return transfer;
    };
    let pc = cpu.eip;
    let backtrace = ctx.backtrace(pc);
    match exception {
        Some(exception) => TransferAbi::fault(ctx.emit(runtime::Event::GuestException {
            pc,
            saved_eip: pc,
            exception,
            backtrace,
        })),
        None => TransferAbi::stop(ctx.emit(runtime::Event::GeneratedStop {
            pc,
            saved_eip: pc,
            reason: StopReason::Unmodelled,
            backtrace,
        })),
    }
}

/// Install the ports of `ports` named by `roots`. `bytes` reads the image; a
/// body that is not retail's is refused. `what` names the family in errors.
pub(super) fn install<'a>(
    ports: &'static [Port],
    what: &str,
    name: &'static str,
    dispatch: &mut Dispatch,
    bytes: impl Fn(u32, usize) -> Option<&'a [u8]>,
    roots: impl IntoIterator<Item = u32>,
) -> Result<(), String> {
    for entry in roots {
        let port = ports
            .iter()
            .find(|port| port.entry == entry)
            .ok_or_else(|| format!("unknown {what} at {entry:#x}"))?;
        if dispatch.override_name(entry).is_some() || port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)) {
            return Err(format!("duplicate {what} or resume at {entry:#x}"));
        }
        if bytes(entry, port.len).map(fnv1a) != Some(port.hash) {
            return Err(format!("unexpected {what} at {entry:#x}"));
        }
        let body = port.body;
        dispatch.register_override(entry, name, move |cpu, ctx, _| {
            let transfer = body(cpu, &mut ctx.memory(), entry)?;
            Ok(finish(cpu, ctx, transfer))
        });
        if !port.resumes.is_empty() {
            dispatch.implement_resumes(entry, port.resumes, move |cpu, ctx, pc| {
                let transfer = body(cpu, &mut ctx.memory(), pc)?;
                Ok(finish(cpu, ctx, transfer))
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
