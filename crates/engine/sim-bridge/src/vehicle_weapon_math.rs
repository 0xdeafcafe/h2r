//! Vehicle and weapon bodies with float, shift or x87 arithmetic, run
//! natively in place of their lifted bodies. Each keeps retail's registers,
//! flags, x87 and SSE state and stack bytes, and its callees stay guest
//! calls. See docs/recompiler/emit/lift-pruning.md.

use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};

mod control;
mod cpu;
mod curves;
mod interface;
mod inventory;
mod proximity;
#[cfg(test)]
mod tests;
mod weapon;

pub const FEATURE: &str = "host:vehicle_weapon_math";
pub const NAME: &str = "Vehicle and weapon math";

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
    calls: &'static [u32],
}

fn no_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Result<TransferAbi, GuestFault> {
    g.ret(c, 0)
}

#[rustfmt::skip]
const PORTS: &[Port] = &[
    Port {
        entry: 0x000e_ec90, len: 979, hash: 0xd5db_d23f,
        body: control::control,
        resumes: &[
            0x0e_ed64, 0x0e_ed6f, 0x0e_ed95, 0x0e_edac, 0x0e_edf8,
            0x0e_ee0d, 0x0e_ee5a, 0x0e_ee6f, 0x0e_ef27,
        ],
        resume: control::control_resume,
        calls: &[0x0f_42f0, 0x0d_1210, 0x20_54b0, 0x20_53c0, 0x37_2d48],
    },
    Port {
        entry: 0x000f_1540, len: 142, hash: 0xd18b_f633,
        body: curves::gear_torque,
        resumes: &[0x0f_158b, 0x0f_15b4],
        resume: curves::gear_torque_resume,
        calls: &[0x0f_15d0],
    },
    Port {
        entry: 0x000f_15d0, len: 362, hash: 0x79e3_8bfa,
        body: curves::torque_curve,
        resumes: &[0x0f_171d],
        resume: curves::torque_curve_resume,
        calls: &[0x37_2d48],
    },
    Port {
        entry: 0x000f_5dc0, len: 64, hash: 0xb7af_7156,
        body: curves::is_flipped,
        resumes: &[],
        resume: no_resume,
        calls: &[],
    },
    Port {
        entry: 0x000f_7a60, len: 562, hash: 0xf12a_6276,
        body: proximity::near_moving,
        resumes: &[0x0f_7ae6, 0x0f_7b20, 0x0f_7bd8],
        resume: proximity::near_moving_resume,
        calls: &[0x0b_aeb0],
    },
    Port {
        entry: 0x000f_7ca0, len: 549, hash: 0xe55a_657e,
        body: proximity::near_driven,
        resumes: &[0x0f_7d2a, 0x0f_7d60, 0x0f_7e2b],
        resume: proximity::near_driven_resume,
        calls: &[0x0b_aeb0],
    },
    Port {
        entry: 0x000f_fc60, len: 731, hash: 0xc981_ae0f,
        body: inventory::take_rounds,
        resumes: &[
            0x0f_fcf4, 0x0f_fd80, 0x0f_fe35, 0x0f_fe40, 0x0f_fe75, 0x0f_fe8b,
            0x0f_fed6, 0x0f_feef, 0x0f_fef8, 0x0f_ff2d,
        ],
        resume: inventory::take_rounds_resume,
        calls: &[0x0b_7360, 0x10_1640, 0x0b_8540, 0x18_96c0, 0x0a_88a0, 0x0a_7cd0, 0x0b_58c0],
    },
    Port {
        entry: 0x0010_0430, len: 233, hash: 0x3177_6b03,
        body: weapon::owner_update,
        resumes: &[0x10_047e, 0x10_04ab, 0x10_04da, 0x10_0512],
        resume: weapon::owner_update_resume,
        calls: &[0x32_2b0c, 0x10_1f20, 0x10_61c0, 0x0b_7360],
    },
    Port {
        entry: 0x0010_0520, len: 853, hash: 0x0d7e_f64c,
        body: interface::interface_state,
        resumes: &[0x10_0672, 0x10_06f1, 0x10_0726, 0x10_078b],
        resume: interface::interface_state_resume,
        calls: &[0x10_08f0, 0x10_6280, 0x0b_adc0, 0x0b_8d30],
    },
    Port {
        entry: 0x0010_0b40, len: 60, hash: 0xeea3_dcf3,
        body: weapon::rounds_total,
        resumes: &[0x10_0b71],
        resume: weapon::rounds_total_resume,
        calls: &[0x10_08f0],
    },
    Port {
        entry: 0x0010_1a10, len: 243, hash: 0x148e_38c4,
        body: weapon::set_current_amount,
        resumes: &[0x10_1a45, 0x10_1a7f, 0x10_1a86, 0x10_1af6, 0x10_1afd],
        resume: weapon::set_current_amount_resume,
        calls: &[0x10_1d20, 0x0b_7360, 0x0a_7cd0],
    },
    Port {
        entry: 0x0010_1b80, len: 243, hash: 0xb5c1_5608,
        body: weapon::trigger_position,
        resumes: &[0x10_1b8a, 0x10_1b9a, 0x10_1bab, 0x10_1bba],
        resume: weapon::trigger_position_resume,
        calls: &[0x32_0560, 0x10_1ec0, 0x10_1b10, 0x0b_8d30],
    },
    Port {
        entry: 0x0010_1c80, len: 152, hash: 0x0d2a_f0f1,
        body: weapon::report_kill,
        resumes: &[0x10_1cd2, 0x10_1d13],
        resume: weapon::report_kill_resume,
        calls: &[0x0b_adc0, 0x10_1db0],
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
            .ok_or_else(|| format!("unknown vehicle or weapon math at {entry:#x}"))?;
        if dispatch.override_name(entry).is_some()
            || port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc))
        {
            return Err(format!(
                "duplicate vehicle or weapon math or resume at {entry:#x}"
            ));
        }
        if bytes(entry, port.len).map(fnv1a) != Some(port.hash) {
            return Err(format!("unexpected vehicle or weapon math at {entry:#x}"));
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
