//! The sound managers' methods, run natively in place of their lifted
//! bodies. Each keeps retail's registers, flags, x87 and SSE state and stack
//! bytes; a call retail makes stays a guest call, resumed where retail
//! returns. See docs/recompiler/emit/lift-pruning.md.

use runtime::events::GuestException;
use runtime::{CpuAbi, Dispatch, ExecCtx, Guest, GuestFault, TransferAbi};

mod attach;
mod cpu;
mod impulse;
mod looping;
#[cfg(test)]
mod tests;
mod voice;

pub const FEATURE: &str = "host:sound_method";
pub const NAME: &str = "Sound method";

type Body = fn(&mut CpuAbi, &mut Guest) -> Result<TransferAbi, GuestFault>;
type Resume = fn(&mut CpuAbi, &mut Guest, u32) -> Result<TransferAbi, GuestFault>;

struct Port {
    entry: u32,
    /// Retail's extent and the FNV-1a of those bytes.
    len: usize,
    hash: u32,
    body: Body,
    /// The return addresses of its calls, and the functions it calls.
    resumes: &'static [u32],
    resume: Resume,
    calls: &'static [u32],
}

/// A body that calls nothing never resumes.
fn no_resume(_: &mut CpuAbi, _: &mut Guest, _: u32) -> Result<TransferAbi, GuestFault> {
    Ok(TransferAbi::stop(0))
}

const fn leaf(entry: u32, len: usize, hash: u32, body: Body) -> Port {
    Port {
        entry,
        len,
        hash,
        body,
        resumes: &[],
        resume: no_resume,
        calls: &[],
    }
}

#[rustfmt::skip]
const PORTS: &[Port] = &[
    Port { entry: 0x0012_5df0, len: 101, hash: 0x327a_582a, body: voice::reset_platform_sound_mix,
        resumes: &[0x0012_5e33], resume: voice::reset_platform_sound_mix_resume, calls: &[0x0021_f6d0] },
    leaf(0x0018_8850, 20, 0xe7c3_7258, attach::dispose),
    Port { entry: 0x0018_89d0, len: 236, hash: 0x340d_e5ba, body: looping::clear,
        resumes: &[0x0018_89e1, 0x0018_8a2b, 0x0018_8a38], resume: looping::clear_resume,
        calls: &[0x0016_bc00, 0x0018_d1c0] },
    Port { entry: 0x0018_8d60, len: 99, hash: 0x40ee_8a77, body: attach::fade_in_at_game_begin,
        resumes: &[0x0018_8d7e, 0x0018_8d8b, 0x0018_8d98, 0x0018_8da8, 0x0018_8db5, 0x0018_8dc2],
        resume: attach::fade_in_at_game_begin_resume, calls: &[0x0021_97f0, 0x0022_1980] },
    leaf(0x0018_9010, 77, 0x57b8_e592, attach::link_to_owner),
    leaf(0x0018_92a0, 152, 0x9513_f060, attach::initialize_attachment_data),
    Port { entry: 0x0018_a5a0, len: 60, hash: 0xa6d4_019d, body: looping::unattached_start,
        resumes: &[0x0018_a5b4], resume: looping::unattached_start_resume, calls: &[0x0018_8f90] },
    Port { entry: 0x0018_a600, len: 191, hash: 0xce99_fe37, body: looping::music_start,
        resumes: &[0x0018_a61d], resume: looping::music_start_resume, calls: &[0x0016_b840] },
    Port { entry: 0x0018_bf90, len: 194, hash: 0x09a6_2cc5, body: impulse::impulses_update,
        resumes: &[0x0018_bfc1, 0x0018_bfe8, 0x0018_c007], resume: impulse::impulses_update_resume,
        calls: &[0x000b_adc0, 0x0020_b3c0, 0x0018_c720] },
    Port { entry: 0x0018_c630, len: 104, hash: 0x47f4_f88e, body: impulse::object_impulse_playing_in_channel,
        resumes: &[0x0018_c652, 0x0018_c661, 0x0018_c694],
        resume: impulse::object_impulse_playing_in_channel_resume,
        calls: &[0x000b_adc0, 0x0022_1810, 0x0012_de70] },
    leaf(0x0018_c810, 163, 0x7d31_b633, attach::update_impulse_sound_output),
    leaf(0x0018_c980, 41, 0xfdbf_13e8, attach::object_identifiers_are_equal),
    Port { entry: 0x0018_cb10, len: 170, hash: 0x6503_b660, body: attach::compute_combined_pas,
        resumes: &[0x0018_cb7c], resume: attach::compute_combined_pas_resume, calls: &[0x0024_9d60] },
    Port { entry: 0x0018_d290, len: 76, hash: 0x813f_48ca, body: looping::reset_internal,
        resumes: &[0x0018_d299], resume: looping::reset_internal_resume, calls: &[0x0018_d1c0] },
    Port { entry: 0x0018_d2e0, len: 122, hash: 0xe3d4_286a, body: looping::stop_internal,
        resumes: &[0x0018_d2eb, 0x0018_d31f], resume: looping::stop_internal_resume,
        calls: &[0x0018_d1c0] },
    Port { entry: 0x0018_d3d0, len: 217, hash: 0x0dbc_3fa2, body: looping::music_stop_all,
        resumes: &[0x0018_d3e1, 0x0018_d436, 0x0018_d441], resume: looping::music_stop_all_resume,
        calls: &[0x0016_bc00, 0x0018_d360, 0x0018_d2e0] },
    leaf(0x0018_d670, 105, 0x1ad9_e6d5, attach::audible_to_any_listener),
];

pub fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.entry)
}

/// The functions the lift must keep for the retained calls.
pub fn targets() -> impl Iterator<Item = u32> {
    PORTS.iter().flat_map(|port| port.calls.iter().copied())
}

fn fnv1a(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5, |hash, &byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

/// Only the SSE helpers return a fault without an event, with EIP at the
/// instruction. Record it after releasing guest memory.
fn finish(cpu: &CpuAbi, ctx: &mut ExecCtx, transfer: TransferAbi) -> TransferAbi {
    if transfer != TransferAbi::fault(0) {
        return transfer;
    }
    let pc = cpu.eip;
    TransferAbi::fault(ctx.emit(runtime::Event::GuestException {
        pc,
        saved_eip: pc,
        exception: GuestException::SimdException,
        backtrace: ctx.backtrace(pc),
    }))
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
            .ok_or_else(|| format!("unknown sound method at {entry:#x}"))?;
        if dispatch.override_name(entry).is_some() || port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)) {
            return Err(format!("duplicate sound method or resume at {entry:#x}"));
        }
        if bytes(entry, port.len).map(fnv1a) != Some(port.hash) {
            return Err(format!("unexpected sound method at {entry:#x}"));
        }
        let (body, resume) = (port.body, port.resume);
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let transfer = body(cpu, &mut ctx.memory())?;
            Ok(finish(cpu, ctx, transfer))
        });
        if !port.resumes.is_empty() {
            dispatch.implement_resumes(entry, port.resumes, move |cpu, ctx, pc| {
                let transfer = resume(cpu, &mut ctx.memory(), pc)?;
                Ok(finish(cpu, ctx, transfer))
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
