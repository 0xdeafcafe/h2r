//! The game sound's scalar calculations and accessors, run natively in place
//! of their lifted bodies. Each keeps retail's registers, flags, x87 and SSE
//! state and stack bytes. See docs/recompiler/emit/lift-pruning.md.

use runtime::events::GuestException;
use runtime::{CpuAbi, Dispatch, ExecCtx, Guest, GuestFault, TransferAbi};

mod cpu;
mod definitions;
mod math;
mod tables;
#[cfg(test)]
mod tests;

pub const FEATURE: &str = "host:sound_scalar";
pub const NAME: &str = "Sound scalar";

type Body = fn(&mut CpuAbi, &mut Guest) -> Result<TransferAbi, GuestFault>;

/// Entry, retail length, FNV-1a of those bytes, body.
#[rustfmt::skip]
const PORTS: &[(u32, usize, u32, Body)] = &[
    (0x0018_8790,  56, 0xca2b_f282, math::quantize_cone_angle),
    (0x0018_a5e0,  27, 0x6fbe_4283, tables::impact_loop_stop),
    (0x0018_a720,  41, 0x8d12_7476, tables::impact_loop_set_alternate),
    (0x0018_c960,  27, 0x4042_cd3c, definitions::attachments_equivalent),
    (0x0018_d360,  99, 0x734d_4dea, definitions::looping_is_music),
    (0x0018_d5b0, 126, 0x2980_90c7, definitions::find_playback_by_label),
    (0x0018_d630,  57, 0x3349_44d6, definitions::find_playback),
    (0x0018_d6e0,  65, 0xefa2_3c10, definitions::fixed_fadeout_time),
    (0x0019_14f0,  84, 0x4016_758b, tables::speaker_index),
    // With the jump table after its `ret`.
    (0x0019_1660, 124, 0x5cc3_48aa, tables::effect_dsp_flags),
    (0x0020_b100,  52, 0x475c_baab, tables::deterministic_random_range),
    (0x0021_8c60,  64, 0x7cda_0e7c, definitions::language_neutral_play_time),
    (0x0021_8d30,  64, 0xc7c3_aa72, definitions::maximum_distance),
    (0x0022_1810,  62, 0xf60e_7770, definitions::sound_class),
];

pub fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.0)
}

/// Every body returns to its caller; the calls among them run inline.
pub fn targets() -> impl Iterator<Item = u32> {
    std::iter::empty()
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
        let &(_, len, hash, body) = PORTS
            .iter()
            .find(|port| port.0 == entry)
            .ok_or_else(|| format!("unknown sound scalar at {entry:#x}"))?;
        if dispatch.override_name(entry).is_some() {
            return Err(format!("duplicate sound scalar at {entry:#x}"));
        }
        if bytes(entry, len).map(fnv1a) != Some(hash) {
            return Err(format!("unexpected sound scalar at {entry:#x}"));
        }
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let transfer = body(cpu, &mut ctx.memory())?;
            Ok(finish(cpu, ctx, transfer))
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
