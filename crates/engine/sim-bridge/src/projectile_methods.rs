//! Projectile bodies, run natively in place of their lifted bodies. Each keeps
//! retail's registers, flags, x87 and SSE state and stack bytes, and its
//! callees stay guest calls. See docs/recompiler/emit/lift-pruning.md.

use runtime::{CpuAbi, Dispatch, Guest};

mod aim;
mod cpu;
mod creation;
mod effects;
mod state;
#[cfg(test)]
mod tests;

use cpu::{Step, finish};

pub const FEATURE: &str = "host:projectile_methods";
pub const NAME: &str = "Projectile methods";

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
    /// The guest bodies it calls or jumps to by address.
    calls: &'static [u32],
}

fn no_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    g.ret(c, 0).map_err(Into::into)
}

#[rustfmt::skip]
const PORTS: &[Port] = &[
    Port {
        entry: 0x000f_8200, len: 1261, hash: 0x059f_fcb6,
        body: creation::new,
        resumes: &[0x0f_8291, 0x0f_82da, 0x0f_8460, 0x0f_8592, 0x0f_8626],
        resume: creation::new_resume,
        calls: &[0x0f_d8b0, 0x0f_bd40],
    },
    Port {
        entry: 0x000f_8db0, len: 39, hash: 0x3132_3335,
        body: state::set_targeting,
        resumes: &[],
        resume: no_resume,
        calls: &[],
    },
    Port {
        entry: 0x000f_a170, len: 46, hash: 0x9d5e_d3ec,
        body: aim::ballistic_acceleration,
        resumes: &[],
        resume: no_resume,
        calls: &[],
    },
    Port {
        entry: 0x000f_a580, len: 277, hash: 0x2e4b_be39,
        body: aim::linear,
        resumes: &[],
        resume: no_resume,
        calls: &[],
    },
    Port {
        entry: 0x000f_a6a0, len: 270, hash: 0x54e9_bff1,
        body: aim::aim,
        resumes: &[0x0f_a6f2, 0x0f_a774, 0x0f_a79f],
        resume: aim::aim_resume,
        calls: &[0x1e_96a0, 0x0f_a1a0, 0x0f_a580],
    },
    Port {
        entry: 0x000f_a7b0, len: 105, hash: 0x7f1b_3c06,
        body: aim::time_to_target,
        resumes: &[0x0f_a7ed],
        resume: aim::time_resume,
        calls: &[0x1e_96a0],
    },
    Port {
        entry: 0x000f_a9a0, len: 79, hash: 0xeb0d_e306,
        body: state::dangerous_near_player,
        resumes: &[0x0f_a9d1],
        resume: state::dangerous_resume,
        calls: &[0x0b_aeb0],
    },
    Port {
        entry: 0x000f_a9f0, len: 56, hash: 0x2ce3_89a1,
        body: state::deleted_target,
        resumes: &[],
        resume: no_resume,
        calls: &[],
    },
    Port {
        entry: 0x000f_bd40, len: 290, hash: 0x2e54_5781,
        body: creation::angular_velocity,
        resumes: &[],
        resume: no_resume,
        calls: &[],
    },
    Port {
        entry: 0x000f_cdd0, len: 198, hash: 0x1078_0864,
        body: effects::detonation_sound,
        resumes: &[0x0f_ce2b, 0x0f_ce48, 0x0f_ce8e],
        resume: effects::sound_resume,
        calls: &[0x11_bed0, 0x18_8dd0, 0x18_95f0],
    },
    Port {
        entry: 0x000f_d0e0, len: 727, hash: 0x1706_0c3e,
        body: effects::impact,
        resumes: &[0x0f_d130, 0x0f_d14d, 0x0f_d23b, 0x0f_d265, 0x0f_d28a, 0x0f_d2b7, 0x0f_d2fc, 0x0f_d398],
        resume: effects::impact_resume,
        calls: &[0x11_bed0, 0x17_63a0, 0x0f_d740, 0x17_5fa0, 0x18_8dd0, 0x18_9fe0],
    },
    Port {
        entry: 0x000f_d3c0, len: 70, hash: 0x1155_3271,
        body: state::parent_destroyed,
        resumes: &[0x0f_d400],
        resume: state::parent_resume,
        calls: &[0x0b_9a90],
    },
    Port {
        entry: 0x000f_d4c0, len: 145, hash: 0x706d_7395,
        body: state::material_response,
        resumes: &[0x0f_d4e0, 0x0f_d520],
        resume: state::material_resume,
        calls: &[],
    },
    Port {
        entry: 0x000f_d8b0, len: 95, hash: 0x11c2_7557,
        body: creation::velocity_multiplier,
        resumes: &[],
        resume: no_resume,
        calls: &[0x1e_96a0],
    },
];

pub fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.entry)
}

/// The guest bodies the ports call by address.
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
            .ok_or_else(|| format!("unknown projectile method at {entry:#x}"))?;
        if dispatch.override_name(entry).is_some()
            || port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc))
        {
            return Err(format!(
                "duplicate projectile method or resume at {entry:#x}"
            ));
        }
        if bytes(entry, port.len).map(fnv1a) != Some(port.hash) {
            return Err(format!("unexpected projectile method at {entry:#x}"));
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
