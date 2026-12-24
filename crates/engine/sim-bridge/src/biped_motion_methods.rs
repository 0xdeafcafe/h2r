//! The biped's ground queries (`biped_motion_methods`), run natively in
//! place of their lifted bodies. Registers, flags, MXCSR, XMM, stack slots
//! and guest memory are left as retail leaves them, at every access and SIMD
//! exception that can fault too, and every callee stays one guest call. A
//! port binds only the whole retail body, by length and hash.
//! See docs/recompiler/emit/lift-pruning.md.

use runtime::{
    CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi, events::GuestException,
};

mod surface;
#[cfg(test)]
mod tests;

#[derive(Debug)]
enum Trap {
    Memory(GuestFault),
    Simd(u32),
}

impl From<GuestFault> for Trap {
    fn from(fault: GuestFault) -> Self {
        Self::Memory(fault)
    }
}

/// Publish arithmetic faults after dropping the guest memory guard.
fn finish(cpu: &mut CpuAbi, ctx: &mut ExecCtx, step: Exit) -> Result<TransferAbi, GuestFault> {
    let (pc, exception) = match step {
        Ok(transfer) => return Ok(transfer),
        Err(Trap::Memory(fault)) => return Err(fault),
        Err(Trap::Simd(pc)) => (pc, GuestException::SimdException),
    };
    cpu.eip = pc;
    Ok(TransferAbi::fault(ctx.emit(Event::GuestException {
        pc,
        saved_eip: pc,
        exception,
        backtrace: ctx.backtrace(pc),
    })))
}

pub const FEATURE: &str = "host:biped_motion_method";
pub const NAME: &str = "Biped motion method";

type Exit = Result<TransferAbi, Trap>;

struct Port {
    entry: u32,
    len: usize,
    /// FNV-1a of the retail body.
    hash: u32,
    body: fn(&mut CpuAbi, &mut Guest) -> Exit,
    /// The return addresses of its calls, and their continuation.
    resumes: &'static [u32],
    resume: fn(&mut CpuAbi, &mut Guest, u32) -> Exit,
    calls: &'static [u32],
}

// In address order.
#[rustfmt::skip]
static PORTS: &[Port] = &[
    Port { entry: 0x000d_f880, len: 478, hash: 0x493a_fc9d, body: surface::find,
        resumes: &[0x000d_f8b9, 0x000d_f966, 0x000d_f990, 0x000d_f9a4, 0x000d_f9cc],
        resume: surface::find_resume,
        calls: &[0x000b_9dd0, 0x0016_9430, 0x0016_96d0, 0x000d_df60, 0x0016_97c0] },
    Port { entry: 0x000d_fba0, len: 463, hash: 0x02ff_3936, body: surface::approximate,
        resumes: &[0x000d_fbf3, 0x000d_fd41],
        resume: surface::approximate_resume,
        calls: &[0x001f_55e0, 0x000d_f880] },
];

pub fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.entry)
}

/// The callees the lift must keep: those this module does not replace.
pub fn targets() -> impl Iterator<Item = u32> {
    PORTS
        .iter()
        .flat_map(|port| port.calls.iter().copied())
        .filter(|&t| entries().all(|entry| entry != t))
}

fn fnv1a(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5, |hash, &byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

/// Install the ports named by `roots`. `bytes` reads the image; a body that
/// is not retail's is refused.
pub fn install<'a>(
    dispatch: &mut Dispatch,
    bytes: impl Fn(u32, usize) -> Option<&'a [u8]>,
    roots: impl IntoIterator<Item = u32>,
) -> Result<(), String> {
    for entry in roots {
        let port = PORTS
            .iter()
            .find(|port| port.entry == entry)
            .ok_or_else(|| format!("unknown biped motion method at {entry:#x}"))?;
        if dispatch.override_name(entry).is_some()
            || port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc))
        {
            return Err(format!(
                "duplicate biped motion method or resume at {entry:#x}"
            ));
        }
        if bytes(entry, port.len).map(fnv1a) != Some(port.hash) {
            return Err(format!("unexpected biped motion method at {entry:#x}"));
        }
        let (body, resume) = (port.body, port.resume);
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let step = body(cpu, &mut ctx.memory());
            finish(cpu, ctx, step)
        });
        dispatch.implement_resumes(entry, port.resumes, move |cpu, ctx, pc| {
            let step = resume(cpu, &mut ctx.memory(), pc);
            finish(cpu, ctx, step)
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
