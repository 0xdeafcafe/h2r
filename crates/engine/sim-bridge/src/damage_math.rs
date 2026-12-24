//! Object damage and impact effect bodies, run natively in place of their
//! lifted bodies. Each keeps retail's registers, flags, SSE state and stack
//! bytes, and its callees stay guest calls. See
//! docs/recompiler/emit/lift-pruning.md.

use runtime::{CpuAbi, Dispatch, Guest};

pub(crate) mod cpu;
mod impacts;
mod queries;
mod regions;
mod response;
#[cfg(test)]
mod tests;

use cpu::{Step, finish};

pub const FEATURE: &str = "host:damage_math";
pub const NAME: &str = "Damage math";

type Body = fn(&mut CpuAbi, &mut Guest) -> Step;
type Resume = fn(&mut CpuAbi, &mut Guest, u32) -> Step;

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

fn no_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    g.ret(c, 0).map_err(Into::into)
}

#[rustfmt::skip]
const PORTS: &[Port] = &[
    Port {
        entry: 0x000d_5bc0, len: 201, hash: 0xef5a_cab0,
        body: queries::scale,
        resumes: &[0x0d_5c21, 0x0d_5c53],
        resume: queries::scale_resume,
        calls: &[0x13_ddd0],
    },
    Port {
        entry: 0x000d_5c90, len: 132, hash: 0xba6f_37c7,
        body: queries::set_vitality,
        resumes: &[0x0d_5cad],
        resume: queries::set_vitality_resume,
        calls: &[0x0d_5b60],
    },
    Port {
        entry: 0x000d_5d20, len: 89, hash: 0xf30f_8179,
        body: queries::maximum_body,
        resumes: &[0x0d_5d70],
        resume: queries::maximum_resume,
        calls: &[0x1e_9720],
    },
    Port {
        entry: 0x000d_5d80, len: 89, hash: 0x21c4_fe76,
        body: queries::maximum_shield,
        resumes: &[0x0d_5dd0],
        resume: queries::maximum_resume,
        calls: &[0x1e_9720],
    },
    Port {
        entry: 0x000d_6660, len: 104, hash: 0x8a1d_1a1b,
        body: queries::reset_record,
        resumes: &[],
        resume: no_resume,
        calls: &[],
    },
    Port {
        entry: 0x000d_66d0, len: 190, hash: 0xdad0_9864,
        body: queries::owner,
        resumes: &[],
        resume: no_resume,
        calls: &[],
    },
    Port {
        entry: 0x000d_6790, len: 98, hash: 0x85f9_debd,
        body: queries::deplete_body,
        resumes: &[0x0d_67ed],
        resume: queries::deplete_resume,
        calls: &[0x0b_58c0],
    },
    Port {
        entry: 0x000d_6af0, len: 99, hash: 0xfc9f_e181,
        body: queries::deplete_shield,
        resumes: &[],
        resume: no_resume,
        calls: &[],
    },
    Port {
        entry: 0x000d_8a40, len: 157, hash: 0xdfe6_af17,
        body: response::section,
        resumes: &[0x0d_8a57, 0x0d_8aae, 0x0d_8ac8, 0x0d_8ad5],
        resume: response::section_resume,
        calls: &[0x0d_5b60, 0x0d_aaa0, 0x0d_bc80, 0x0d_6bc0],
    },
    Port {
        entry: 0x000d_8ae0, len: 98, hash: 0xd88a_40a3,
        body: queries::region_material,
        resumes: &[],
        resume: no_resume,
        calls: &[],
    },
    Port {
        entry: 0x000d_9d60, len: 260, hash: 0x68b5_9c58,
        body: response::effect,
        resumes: &[0x0d_9d9c, 0x0d_9dc1, 0x0d_9dce, 0x0d_9dde, 0x0d_9e57],
        resume: response::effect_resume,
        calls: &[0x17_6870, 0x0b_8d30, 0x0b_a1d0, 0x17_6330, 0x17_6ad0],
    },
    Port {
        entry: 0x000d_b110, len: 246, hash: 0x42ea_4a31,
        body: regions::attached,
        resumes: &[0x0d_b154, 0x0d_b15b, 0x0d_b17a, 0x0d_b18f, 0x0d_b1b6, 0x0d_b1ea],
        resume: regions::attached_resume,
        calls: &[0x0d_0620, 0x0d_0690, 0x0b_adc0, 0x0d_b110],
    },
    Port {
        entry: 0x000d_b4c0, len: 122, hash: 0xff06_ee6d,
        body: regions::damaged,
        resumes: &[0x0d_b4cb],
        resume: regions::region_flag_resume,
        calls: &[0x0d_5b60],
    },
    Port {
        entry: 0x000d_b540, len: 122, hash: 0xfe2e_2943,
        body: regions::destroyed,
        resumes: &[0x0d_b54b],
        resume: regions::region_flag_resume,
        calls: &[0x0d_5b60],
    },
    Port {
        entry: 0x000d_b5c0, len: 169, hash: 0x4ece_009d,
        body: regions::restore,
        resumes: &[0x0d_b5f1, 0x0d_b654],
        resume: regions::restore_resume,
        calls: &[0x0d_5b60, 0x0b_a6f0],
    },
    Port {
        entry: 0x000d_b670, len: 235, hash: 0xa830_e060,
        body: regions::destroy,
        resumes: &[0x0d_b6b1, 0x0d_b6b8, 0x0d_b6ee],
        resume: regions::destroy_resume,
        calls: &[0x0d_0620, 0x0d_0690],
    },
    Port {
        entry: 0x000d_b760, len: 170, hash: 0x972a_453d,
        body: response::breakage,
        resumes: &[0x0d_b772, 0x0d_b7cf, 0x0d_b801],
        resume: response::breakage_resume,
        calls: &[0x0d_5b60, 0x0d_9d60, 0x0d_a110],
    },
    Port {
        entry: 0x000d_b810, len: 803, hash: 0xeda4_a07e,
        body: regions::collision_regions,
        resumes: &[0x0d_b81a, 0x0d_b897, 0x0d_b8ec, 0x0d_b901, 0x0d_b92e, 0x0d_bb13],
        resume: regions::collision_regions_resume,
        calls: &[0x32_0560, 0x18_1a80, 0x1e_b110, 0x1e_b1b0, 0x0d_b4c0, 0x1e_b160],
    },
    Port {
        entry: 0x000d_bb40, len: 305, hash: 0x3276_96f8,
        body: regions::weakest,
        resumes: &[0x0d_bc33],
        resume: regions::weakest_resume,
        calls: &[0x16_d890],
    },
    Port {
        entry: 0x000d_c0a0, len: 386, hash: 0x43a0_bbac,
        body: response::death,
        resumes: &[0x0d_c10c, 0x0d_c12a, 0x0d_c152, 0x0d_c159, 0x0d_c175, 0x0d_c191, 0x0d_c1f6, 0x0d_c216],
        resume: response::death_resume,
        calls: &[0x0c_c410, 0x0b_a1d0, 0x15_5b60, 0x0d_6a70, 0x0d_6800, 0x0d_6660, 0x0d_9490, 0x0d_9640],
    },
    Port {
        entry: 0x000d_c310, len: 94, hash: 0x4131_5f8a,
        body: queries::vulnerable,
        resumes: &[0x0d_c335],
        resume: queries::vulnerable_resume,
        calls: &[0x0d_5b60],
    },
    Port {
        entry: 0x0012_2cf0, len: 15, hash: 0x8f2f_ad58,
        body: queries::difference,
        resumes: &[],
        resume: no_resume,
        calls: &[],
    },
    Port {
        entry: 0x0022_63c0, len: 121, hash: 0xc5c5_beb1,
        body: impacts::allocate,
        resumes: &[0x22_63d4, 0x22_63f2, 0x22_640d, 0x22_642b],
        resume: impacts::allocate_resume,
        calls: &[0x16_b5f0],
    },
    Port {
        entry: 0x0022_6440, len: 85, hash: 0xdc20_e734,
        body: impacts::dispose,
        resumes: &[0x22_6465, 0x22_6485],
        resume: impacts::dispose_resume,
        calls: &[],
    },
    Port {
        entry: 0x0022_77b0, len: 90, hash: 0x142c_0df8,
        body: impacts::expire,
        resumes: &[0x22_77e5, 0x22_77f1, 0x22_7801],
        resume: impacts::expire_resume,
        calls: &[0x22_7990, 0x22_9430, 0x22_94a0],
    },
    Port {
        entry: 0x0022_a060, len: 122, hash: 0xb035_51f5,
        body: impacts::stop,
        resumes: &[0x22_a0c1, 0x22_a0d2],
        resume: impacts::stop_resume,
        calls: &[0x17_7260],
    },
    Port {
        entry: 0x0022_a4b0, len: 168, hash: 0xcbae_fe80,
        body: impacts::follow,
        resumes: &[0x22_a506, 0x22_a535],
        resume: impacts::follow_resume,
        calls: &[0x0b_9dd0, 0x03_0bf0],
    },
    Port {
        entry: 0x0022_a560, len: 214, hash: 0x6176_701b,
        body: impacts::nearest_listener,
        resumes: &[],
        resume: no_resume,
        calls: &[],
    },
];

pub fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.entry)
}

/// The guest bodies the ports call by address.
pub fn targets() -> impl Iterator<Item = u32> {
    // The difference callback is also passed as a function pointer.
    PORTS
        .iter()
        .flat_map(|port| port.calls.iter().copied())
        .chain([0x12_2cf0])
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
            .ok_or_else(|| format!("unknown damage math at {entry:#x}"))?;
        if dispatch.override_name(entry).is_some()
            || port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc))
        {
            return Err(format!("duplicate damage math or resume at {entry:#x}"));
        }
        if bytes(entry, port.len).map(fnv1a) != Some(port.hash) {
            return Err(format!("unexpected damage math at {entry:#x}"));
        }
        let body = port.body;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let step = body(cpu, &mut ctx.memory());
            finish(cpu, ctx, step)
        });
        if !port.resumes.is_empty() {
            let resume = port.resume;
            dispatch.implement_resumes(entry, port.resumes, move |cpu, ctx, pc| {
                let step = resume(cpu, &mut ctx.memory(), pc);
                finish(cpu, ctx, step)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
