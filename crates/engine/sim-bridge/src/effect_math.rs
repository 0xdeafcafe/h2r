//! Effect bodies with float, SSE or x87 arithmetic, run natively in place of
//! their lifted bodies. Each keeps retail's registers, flags, x87 and SSE
//! state and stack bytes, and its callees stay guest calls. See
//! docs/recompiler/emit/lift-pruning.md.

use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};

mod cpu;
mod generators;
mod math;
mod placements;
mod systems;
#[cfg(test)]
mod tests;

pub const FEATURE: &str = "host:effect_math";
pub const NAME: &str = "Effect math";

type Body = fn(&mut CpuAbi, &mut Guest) -> Result<TransferAbi, GuestFault>;
type Resume = fn(&mut CpuAbi, &mut Guest, u32) -> Result<TransferAbi, GuestFault>;

struct Port {
    entry: u32,
    /// Retail length and FNV-1a of those bytes.
    len: usize,
    hash: u32,
    body: Body,
    resumes: &'static [u32],
    /// Unused while `resumes` is empty.
    resume: Resume,
    /// The guest bodies it calls by address.
    calls: &'static [u32],
}

fn no_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Result<TransferAbi, GuestFault> {
    g.ret(c, 0)
}

#[rustfmt::skip]
const PORTS: &[Port] = &[
    Port {
        entry: 0x0017_6210, len: 276, hash: 0xec6a_b52c,
        body: math::in_player_range,
        resumes: &[0x17_6297],
        resume: math::in_player_range_resume,
        calls: &[0x16_f3a0],
    },
    Port {
        entry: 0x0017_63a0, len: 566, hash: 0x880e_a9a9,
        body: math::chain_points,
        resumes: &[],
        resume: no_resume,
        calls: &[],
    },
    Port {
        entry: 0x0017_7c50, len: 190, hash: 0xdb73_af09,
        body: math::random_value,
        resumes: &[],
        resume: no_resume,
        calls: &[],
    },
    Port {
        entry: 0x0017_86f0, len: 758, hash: 0xce86_0ddb,
        body: math::marker,
        resumes: &[0x17_88e7],
        resume: math::marker_resume,
        calls: &[0x11_d000],
    },
    Port {
        entry: 0x0017_8bc0, len: 186, hash: 0x09eb_f4f0,
        body: systems::location_point,
        resumes: &[0x17_8bed, 0x17_8bfa, 0x17_8c03, 0x17_8c69],
        resume: systems::location_point_resume,
        calls: &[0x17_af30, 0x14_2a60, 0x03_eb20, 0x03_ebd0],
    },
    Port {
        entry: 0x0017_8c80, len: 534, hash: 0xdb06_baf9,
        body: systems::pulse_system,
        resumes: &[
            0x17_8cb0, 0x17_8ce0, 0x17_8ce8, 0x17_8cf1, 0x17_8cfa,
            0x17_8d0a, 0x17_8d20, 0x17_8e42, 0x17_8e66, 0x17_8e82,
        ],
        resume: systems::pulse_system_resume,
        calls: &[
            0x17_5180, 0x17_51d0, 0x13_7bd0, 0x17_5a80, 0x17_ae50,
            0x17_8bc0, 0x17_5270,
        ],
    },
    Port {
        entry: 0x0017_8eb0, len: 366, hash: 0x2592_3194,
        body: systems::create_system,
        resumes: &[
            0x17_8f0b, 0x17_8f1d, 0x17_8f4f, 0x17_8f6a, 0x17_8f86,
            0x17_8fec, 0x17_9006,
        ],
        resume: systems::create_system_resume,
        calls: &[
            0x15_5760, 0x17_b270, 0x17_ae50, 0x17_8020, 0x17_3fd0,
            0x17_5070, 0x17_8c80,
        ],
    },
    Port {
        entry: 0x0017_9880, len: 1525, hash: 0x0c07_f226,
        body: placements::placements,
        resumes: &[
            0x17_98d6, 0x17_9947, 0x17_996b, 0x17_9a24, 0x17_9cd2,
            0x17_9d1b, 0x17_9d28, 0x17_9deb, 0x17_9e31, 0x17_9e41,
        ],
        resume: placements::placements_resume,
        calls: &[
            0x15_5760, 0x17_ae50, 0x17_aec0, 0x17_ca10, 0x03_e9c0,
            0x02_dba0, 0x04_2850, 0x0c_40f0,
        ],
    },
    Port {
        entry: 0x0017_9e80, len: 290, hash: 0x52c2_44ce,
        body: systems::beam_points,
        resumes: &[0x17_9ed0, 0x17_9f3d, 0x17_9f4e, 0x17_9f5a, 0x17_9f6f],
        resume: systems::beam_points_resume,
        calls: &[0x17_aec0, 0x14_2a60, 0x15_6b60],
    },
    Port {
        entry: 0x0017_9fb0, len: 966, hash: 0x1364_b618,
        body: generators::accelerations,
        resumes: &[0x17_a020, 0x17_a083, 0x17_a0ac, 0x17_a26a, 0x17_a343],
        resume: generators::accelerations_resume,
        calls: &[0x17_ae50, 0x17_aec0, 0x14_6320, 0x0b_7880],
    },
    Port {
        entry: 0x0017_a380, len: 1286, hash: 0x2e51_130d,
        body: generators::parts,
        resumes: &[
            0x17_a3cb, 0x17_a445, 0x17_a474, 0x17_a77b, 0x17_a79a,
            0x17_a7bc, 0x17_a7d9, 0x17_a84c, 0x17_a859,
        ],
        resume: generators::parts_resume,
        calls: &[
            0x17_ae50, 0x17_aec0, 0x0b_af40, 0x16_a8e0, 0x11_c120,
            0x17_a8a0,
        ],
    },
    Port {
        entry: 0x0017_b030, len: 304, hash: 0x51d5_fa57,
        body: systems::ping,
        resumes: &[0x17_b100, 0x17_b110],
        resume: systems::ping_resume,
        calls: &[],
    },
    Port {
        entry: 0x0017_b5d0, len: 372, hash: 0xd942_fa08,
        body: systems::lighting_samples,
        resumes: &[
            0x17_b60e, 0x17_b619, 0x17_b61f, 0x17_b6b4, 0x17_b6c5,
            0x17_b6d7, 0x17_b6ec,
        ],
        resume: systems::lighting_samples_resume,
        calls: &[
            0x0b_adc0, 0x0b_af80, 0x03_ddd0, 0x0d_2bb0, 0x17_ae50,
            0x17_8bc0, 0x0d_2a50,
        ],
    },
];

pub fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.entry)
}

/// The guest bodies the ports call.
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
            .ok_or_else(|| format!("unknown effect math at {entry:#x}"))?;
        if dispatch.override_name(entry).is_some()
            || port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc))
        {
            return Err(format!("duplicate effect math or resume at {entry:#x}"));
        }
        if bytes(entry, port.len).map(fnv1a) != Some(port.hash) {
            return Err(format!("unexpected effect math at {entry:#x}"));
        }
        let body = port.body;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| body(cpu, &mut ctx.memory()));
        if !port.resumes.is_empty() {
            let resume = port.resume;
            dispatch.implement_resumes(entry, port.resumes, move |cpu, ctx, pc| {
                resume(cpu, &mut ctx.memory(), pc)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
