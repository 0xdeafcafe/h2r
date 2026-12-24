//! The large unit and biped actions (`unit_motion_actions`): seat search and
//! entry reach, tossing a held item and a biped's melee facing quadrant. They
//! run natively in place of their lifted bodies. Registers, flags, the x87
//! and SSE state, stack slots and guest memory are left as retail leaves
//! them, at every access and exception that can fault too, and every callee
//! stays one guest call. A port binds only the whole retail body, by length
//! and hash.
//! See docs/recompiler/emit/lift-pruning.md.

use runtime::events::GuestException;
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi};

mod cpu;
mod item;
mod melee;
mod seats;
#[cfg(test)]
mod tests;

pub const FEATURE: &str = "host:unit_motion_action";
pub const NAME: &str = "Unit motion action";

/// Arithmetic traps carry the instruction address until the guest memory
/// guard has been released and the dispatcher can record the event.
#[derive(Debug)]
enum Trap {
    Memory(GuestFault),
    Exception(u32, GuestException),
    Unmodelled(u32),
}

impl From<GuestFault> for Trap {
    fn from(fault: GuestFault) -> Self {
        Self::Memory(fault)
    }
}

fn finish(
    cpu: &mut CpuAbi,
    ctx: &mut ExecCtx,
    result: Result<TransferAbi, Trap>,
) -> Result<TransferAbi, GuestFault> {
    let event = match result {
        Ok(transfer) => return Ok(transfer),
        Err(Trap::Memory(fault)) => return Err(fault),
        Err(Trap::Exception(pc, exception)) => {
            cpu.eip = pc;
            Event::GuestException {
                pc,
                saved_eip: pc,
                exception,
                backtrace: ctx.backtrace(pc),
            }
        }
        Err(Trap::Unmodelled(pc)) => {
            cpu.eip = pc;
            return Ok(TransferAbi::stop(ctx.emit(Event::GeneratedStop {
                pc,
                saved_eip: pc,
                reason: runtime::events::StopReason::Unmodelled,
                backtrace: ctx.backtrace(pc),
            })));
        }
    };
    Ok(TransferAbi::fault(ctx.emit(event)))
}

type Exit = Result<TransferAbi, Trap>;
type Body = fn(&mut CpuAbi, &mut Guest) -> Exit;
type Resume = fn(&mut CpuAbi, &mut Guest, u32) -> Exit;

struct Port {
    entry: u32,
    len: usize,
    /// FNV-1a of the retail body.
    hash: u32,
    body: Body,
    /// The return addresses of its calls, and their continuation.
    resumes: &'static [u32],
    resume: Resume,
    calls: &'static [u32],
}

// In address order.
#[rustfmt::skip]
static PORTS: &[Port] = &[
    Port { entry: 0x000c_8bb0, len: 830, hash: 0x94ee_c400, body: seats::consider_nearby_seats,
        resumes: &[0x000c_8c07, 0x000c_8cbf, 0x000c_8ce0, 0x000c_8db1, 0x000c_8ddf, 0x000c_8ee0],
        resume: seats::consider_nearby_seats_resume,
        calls: &[0x000c_8a40, 0x000c_6fb0, 0x000c_7160, 0x001c_b920, 0x000c_92c0, 0x001c_9500] },
    Port { entry: 0x000c_9040, len: 441, hash: 0x4077_3371, body: seats::can_use_entry_marker,
        resumes: &[0x000c_90a2, 0x000c_9158, 0x000c_9176, 0x000c_919c, 0x000c_91a9],
        resume: seats::can_use_entry_marker_resume,
        calls: &[0x000c_afc0, 0x0011_cf50, 0x000b_a1d0] },
    Port { entry: 0x000c_e6b0, len: 623, hash: 0xeb4d_7d1b, body: item::toss,
        resumes: &[0x000c_e715, 0x000c_e72e, 0x000c_e735, 0x000c_e73b, 0x000c_e7e0, 0x000c_e81a,
            0x000c_e8c2, 0x000c_e8ce, 0x000c_e8d7, 0x000c_e912],
        resume: item::toss_resume,
        calls: &[0x000b_8d30, 0x000b_8ee0, 0x000b_9a90, 0x0010_b360, 0x0014_6320, 0x000b_a1d0,
            0x0010_cf80, 0x000b_9ef0, 0x000b_c1d0, 0x000b_8540] },
    Port { entry: 0x000e_64e0, len: 798, hash: 0xd2ec_a46e, body: melee::facing_quadrant,
        resumes: &[0x000e_6510, 0x000e_6576, 0x000e_6621], resume: melee::facing_quadrant_resume,
        calls: &[0x0003_0bf0, 0x0012_01a0] },
];

pub fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.entry)
}

/// The functions the lift must keep for the retained calls.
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
            .ok_or_else(|| format!("unknown unit motion action at {entry:#x}"))?;
        if dispatch.override_name(entry).is_some()
            || port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc))
        {
            return Err(format!(
                "duplicate unit motion action or resume at {entry:#x}"
            ));
        }
        if bytes(entry, port.len).map(fnv1a) != Some(port.hash) {
            return Err(format!("unexpected unit motion action at {entry:#x}"));
        }
        let (body, resume) = (port.body, port.resume);
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let result = body(cpu, &mut ctx.memory());
            finish(cpu, ctx, result)
        });
        dispatch.implement_resumes(entry, port.resumes, move |cpu, ctx, pc| {
            let result = resume(cpu, &mut ctx.memory(), pc);
            finish(cpu, ctx, result)
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
