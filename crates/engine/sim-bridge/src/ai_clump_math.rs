//! Clump queries, prop list upkeep and dynamic firing set leaves,
//! `0x269da0..0x26e3cf`, run natively.
//!
//! Each port is entered at its entry or at a resume site and keeps retail's
//! registers, flags, x87 and SSE state, stack bytes and order of memory
//! effects. Guest callees stay guest calls. A list walk that makes no call
//! yields to dispatch at its header after 65536 trips.

mod firing;
mod props;
mod queries;
#[cfg(test)]
mod tests;

use runtime::{CpuAbi, Dispatch, Guest};

use crate::behavior_math::cpu;

pub const FEATURE: &str = "host:ai_clump_math";
pub const NAME: &str = "AI clump and firing set";

type Body = fn(&mut CpuAbi, &mut Guest, u32) -> cpu::Step;

struct Port {
    entry: u32,
    len: usize,
    /// FNV-1a of the retail body.
    hash: u32,
    body: Body,
    resumes: &'static [u32],
    calls: &'static [u32],
}

macro_rules! ports {
    ($($entry:literal $len:literal $hash:literal $body:path,
       [$($pc:literal),*] [$($call:literal),*];)*) => {
        const PORTS: &[Port] = &[$(Port {
            entry: $entry,
            len: $len,
            hash: $hash,
            body: $body,
            resumes: &[$($pc),*],
            calls: &[$($call),*],
        }),*];
    };
}

ports! {
    0x26_9da0 53 0xb87f_38c5 queries::compare_temp_props, [] [];
    0x26_9de0 127 0xd4e6_98c2 props::consider_objects, [0x26_9e35, 0x26_9e50] [0x26_9e60, 0x26_9de0];
    0x26_a480 98 0x0e68_834d props::cull, [0x26_a4a6, 0x26_a4d5] [0x26_aaf0];
    0x26_a740 62 0x9307_8938 props::new_prop, [0x26_a768, 0x26_a779] [0x26_9e60, 0x26_a780];
    0x26_a780 80 0xc50f_3cf2 props::new_from_record, [0x26_a793, 0x26_a7c8] [0x26_a4f0, 0x26_a310];
    0x26_aaf0 209 0x9d7c_04f5 props::delete,
        [0x26_ab38, 0x26_ab3f, 0x26_ab52, 0x26_ab5f, 0x26_ab80, 0x26_aba7, 0x26_abbb]
        [0x26_abd0, 0x26_ac60, 0x16_ba40];
    0x26_abd0 136 0xcff5_f6c6 props::remove_ref, [0x26_ac40] [0x1e_2150];
    0x26_b1d0 90 0x3bc4_beaa props::remove_unacknowledged,
        [0x26_b1f1, 0x26_b217, 0x26_b224] [0x26_abd0, 0x16_ba40];
    0x26_b630 38 0x6f2f_017b queries::idle_next_state, [] [];
    0x26_b660 73 0x7a33_62ae queries::postcombat_next_state, [] [];
    0x26_bdd0 46 0x8c13_3700 queries::next_member, [] [];
    0x26_be60 44 0x7f1a_6a8c queries::biped_pathfinding, [] [];
    0x26_be90 119 0xa747_7910 queries::object_pathfinding, [0x26_bea2] [];
    0x26_d370 113 0x5589_8db9 firing::vector_plane, [] [];
    0x26_db50 121 0xb4f3_cca4 firing::find_set, [] [];
    0x26_dc20 97 0x528f_658f firing::discard_set, [0x26_dc48] [0x1e_22d0, 0x16_ba40];
    0x26_e370 95 0x5378_44f3 firing::forget_object, [] [];
}

pub fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.entry)
}

/// The guest bodies the ports call or jump to.
pub fn targets() -> impl Iterator<Item = u32> {
    PORTS.iter().flat_map(|port| port.calls.iter().copied())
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
            .ok_or_else(|| format!("unknown AI clump math at {entry:#x}"))?;
        if dispatch.override_name(entry).is_some()
            || port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc))
        {
            return Err(format!("duplicate AI clump math or resume at {entry:#x}"));
        }
        if bytes(entry, port.len).map(fnv1a) != Some(port.hash) {
            return Err(format!("unexpected AI clump math at {entry:#x}"));
        }
        let body = port.body;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let result = body(cpu, &mut ctx.memory(), entry);
            cpu::finish(cpu, ctx, result)
        });
        if !port.resumes.is_empty() {
            dispatch.implement_resumes(entry, port.resumes, move |cpu, ctx, pc| {
                let result = body(cpu, &mut ctx.memory(), pc);
                cpu::finish(cpu, ctx, result)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
