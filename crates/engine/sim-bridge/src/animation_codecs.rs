//! The animation channel codecs that interpolate or search a track
//! (`animation_codecs`), run natively in place of their lifted bodies. Each
//! takes no arguments: the sampler's globals name the stream, the track, the
//! frame and the output record. Registers, flags, MMX, SSE and stack bytes
//! are retail's, at every access that can fault too.
//! See docs/engine/sim-anim/anim-sampling.md "Codec functions" and
//! docs/recompiler/emit/lift-pruning.md.

use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};

mod cpu;
mod rotation;
#[cfg(test)]
mod tests;
mod vector;

pub const FEATURE: &str = "host:animation_codec";
pub const NAME: &str = "Animation codec";

type Body = fn(&mut CpuAbi, &mut Guest) -> Result<TransferAbi, GuestFault>;

/// Entry, retail length, FNV-1a of those bytes, body.
#[rustfmt::skip]
const PORTS: &[(u32, usize, u32, Body)] = &[
    (0x0028_c5d0, 211, 0xdaaf_c6ed, vector::lerp_translation),
    (0x0028_c6b0,  90, 0xeb6d_a2dd, vector::lerp_scale),
    (0x0028_c880, 211, 0x013a_e1bd, vector::lerp_translation_second),
    (0x0028_c9e0, 396, 0x871c_6dd3, rotation::blend_keys),
    (0x0028_ccc0, 225, 0x0b1f_4444, vector::blend_scale_keys),
    (0x0028_cdb0, 391, 0xed48_f4ed, rotation::keys),
    (0x0028_cf40, 327, 0xbdbb_8572, vector::translation_keys),
    (0x0028_d090, 223, 0xe767_776b, vector::scale_keys),
    (0x0028_d180, 404, 0x2a21_383a, rotation::blend_wide_keys),
    (0x0028_d320, 327, 0x00dc_7212, vector::blend_wide_translation_keys),
    (0x0028_d470, 227, 0xd7c0_adae, vector::blend_wide_scale_keys),
    (0x0028_d560, 391, 0x39df_be5a, rotation::wide_keys),
    (0x0028_d6f0, 329, 0xca0a_f2dd, vector::wide_translation_keys),
    (0x0028_d840, 226, 0xa2ce_0b1b, vector::wide_scale_keys),
];

pub fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.0)
}

/// The codecs call nothing.
pub fn targets() -> impl Iterator<Item = u32> {
    std::iter::empty()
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
        let &(_, len, hash, body) = PORTS
            .iter()
            .find(|port| port.0 == entry)
            .ok_or_else(|| format!("unknown animation codec at {entry:#x}"))?;
        if dispatch.override_name(entry).is_some() {
            return Err(format!("duplicate animation codec at {entry:#x}"));
        }
        if bytes(entry, len).map(fnv1a) != Some(hash) {
            return Err(format!("unexpected animation codec at {entry:#x}"));
        }
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| body(cpu, &mut ctx.memory()));
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
