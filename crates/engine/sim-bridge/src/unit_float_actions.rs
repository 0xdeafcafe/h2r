//! The unit, biped and unit animation functions that round through the x87
//! stack (`unit_float_actions`), run natively in place of their lifted
//! bodies. Registers, flags, the x87 and SSE state, stack slots and guest
//! memory are left as retail leaves them, at every access, masked or
//! unmasked exception included, and every callee stays one guest call. A
//! port binds only the whole retail body, by length and hash.
//! See docs/recompiler/emit/lift-pruning.md.

use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};

mod animation;
mod cpu;
#[cfg(test)]
mod tests;
mod unit;

pub const FEATURE: &str = "host:unit_float_action";
pub const NAME: &str = "Unit float action";

type Exit = Result<TransferAbi, GuestFault>;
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

fn no_resume(_: &mut CpuAbi, _: &mut Guest, pc: u32) -> Exit {
    unreachable!("a leaf has no resume at {pc:#x}")
}

// In address order.
#[rustfmt::skip]
static PORTS: &[Port] = &[
    Port { entry: 0x000c_5340, len: 113, hash: 0xdf19_8e67, body: unit::camouflage_duration,
        resumes: &[], resume: no_resume, calls: &[] },
    Port { entry: 0x000c_53c0, len: 145, hash: 0xa8cd_eef5, body: unit::camouflage_meter,
        resumes: &[0x000c_5436], resume: unit::camouflage_meter_resume, calls: &[0x000c_5340] },
    Port { entry: 0x000c_fec0, len: 244, hash: 0xf57a_7b6c, body: unit::start_running_blindly,
        resumes: &[0x000c_ff08], resume: unit::start_running_blindly_resume,
        calls: &[0x001e_3370] },
    Port { entry: 0x000e_3f00, len: 277, hash: 0x4e8b_c4bf, body: unit::stun,
        resumes: &[0x000e_3f9e, 0x000e_4008, 0x000e_400f], resume: unit::stun_resume,
        calls: &[0x0011_4b60, 0x000b_9b90, 0x001e_54d0] },
    Port { entry: 0x000e_57e0, len: 89, hash: 0x7325_c348, body: unit::force_airborne,
        resumes: &[0x000e_5835], resume: unit::force_airborne_resume, calls: &[0x000b_9b90] },
    Port { entry: 0x0010_fa80, len: 588, hash: 0xe931_3eb3, body: animation::range_and_ticks,
        resumes: &[0x0010_fb02, 0x0010_fb2a, 0x0010_fb46, 0x0010_fb85, 0x0010_fba7, 0x0010_fbc0,
            0x0010_fbd3, 0x0010_fc03, 0x0010_fc14, 0x0010_fc40],
        resume: animation::range_and_ticks_resume,
        calls: &[0x001c_c3f0, 0x001d_aea0, 0x001c_6390, 0x001d_bc80, 0x001c_b3b0, 0x001c_6470,
            0x001c_6560, 0x001c_6440, 0x001d_ae20, 0x001d_acb0] },
    Port { entry: 0x0011_45f0, len: 143, hash: 0x17e7_cb45, body: animation::speech_duration,
        resumes: &[0x0011_45fb], resume: animation::speech_duration_resume,
        calls: &[0x0020_b3c0] },
    Port { entry: 0x0011_4710, len: 198, hash: 0x882e_5cd5, body: animation::notify_impulse_sound,
        resumes: &[0x0011_47ad, 0x0011_47cc], resume: animation::notify_impulse_sound_resume,
        calls: &[0x0011_4680, 0x0020_d220] },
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
            .ok_or_else(|| format!("unknown unit float action at {entry:#x}"))?;
        if dispatch.override_name(entry).is_some()
            || port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc))
        {
            return Err(format!(
                "duplicate unit float action or resume at {entry:#x}"
            ));
        }
        if bytes(entry, port.len).map(fnv1a) != Some(port.hash) {
            return Err(format!("unexpected unit float action at {entry:#x}"));
        }
        let (body, resume) = (port.body, port.resume);
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let step = body(cpu, &mut ctx.memory());
            cpu::finish(cpu, ctx, step)
        });
        if !port.resumes.is_empty() {
            dispatch.implement_resumes(entry, port.resumes, move |cpu, ctx, pc| {
                let step = resume(cpu, &mut ctx.memory(), pc);
                cpu::finish(cpu, ctx, step)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
