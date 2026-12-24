//! The multiplayer engines' float methods, run natively in place of their
//! lifted bodies: player speeds, flag timers, arming zones and returns,
//! teleporters, and the hill's curve and marker. Each keeps retail's
//! registers, flags, x87 and SSE state and stack bytes; a call retail makes
//! stays a guest call, resumed where retail returns. See
//! docs/recompiler/emit/lift-pruning.md.

use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};

mod cpu;
mod ctf;
mod king;
mod speed;
mod teleporter;
#[cfg(test)]
mod tests;

pub const FEATURE: &str = "host:multiplayer_math";
pub const NAME: &str = "Multiplayer math";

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
    Port { entry: 0x0019_24c0, len: 101, hash: 0xed30_0b1c, body: speed::juggernaut,
        resumes: &[], resume: no_resume, calls: &[] },
    Port { entry: 0x0019_cb90, len: 384, hash: 0x5ccc_4151, body: teleporter::blocked,
        resumes: &[0x0019_cb9a, 0x0019_cbf1, 0x0019_cc50, 0x0019_cc8a, 0x0019_ccf2],
        resume: teleporter::blocked_resume,
        calls: &[0x0032_0560, 0x000d_f5f0, 0x0016_a440, 0x0024_5ef0, 0x000a_7840] },
    Port { entry: 0x0019_ce10, len: 269, hash: 0xb798_db5d, body: teleporter::mark_players,
        resumes: &[0x0019_ce63, 0x0019_cea2, 0x0019_cf0d], resume: teleporter::mark_players_resume,
        calls: &[0x0019_f300, 0x000b_9dd0] },
    Port { entry: 0x0019_cf20, len: 756, hash: 0xde72_1983, body: teleporter::update,
        resumes: &[0x0019_cf96, 0x0019_cfc2, 0x0019_d033, 0x0019_d06e, 0x0019_d0b5, 0x0019_d0f0,
            0x0019_d122, 0x0019_d12a, 0x0019_d145, 0x0019_d15a, 0x0019_d1f7, 0x0019_d1ff],
        resume: teleporter::update_resume,
        calls: &[0x0019_f300, 0x000b_9dd0, 0x0019_cb90, 0x0011_c800, 0x0019_eb90, 0x0003_0bf0,
            0x000b_9a50, 0x000b_75a0, 0x0018_74b0, 0x0019_ca10, 0x000a_8aa0] },
    Port { entry: 0x0024_0e30, len: 76, hash: 0xf2ea_59d9, body: speed::flag_carrier,
        resumes: &[0x0024_0e4a], resume: speed::flag_carrier_resume, calls: &[0x0019_f3c0] },
    leaf(0x0024_1320, 154, 0xaa22_bd84, ctf::time_left),
    Port { entry: 0x0024_2510, len: 325, hash: 0xa2bc_2eb7, body: ctf::bomb_post_team,
        resumes: &[0x0024_2563, 0x0024_258c, 0x0024_259a], resume: ctf::bomb_post_team_resume,
        calls: &[0x000b_9dd0, 0x0016_1e10, 0x0015_8990] },
    Port { entry: 0x0024_2660, len: 1279, hash: 0x5bed_7dbf, body: ctf::reset_flag,
        resumes: &[0x0024_270e, 0x0024_2734, 0x0024_2746, 0x0024_2768, 0x0024_27ce, 0x0024_27dc,
            0x0024_2921, 0x0024_292f, 0x0024_2957, 0x0024_2965, 0x0024_2970, 0x0024_298c,
            0x0024_29e1, 0x0024_2a00, 0x0024_2a54, 0x0024_2a9d, 0x0024_2b0b, 0x0024_2b46],
        resume: ctf::reset_flag_resume,
        calls: &[0x0024_2510, 0x0016_bae0, 0x0024_2e00, 0x000a_7810, 0x000b_9dd0, 0x000b_c190,
            0x0017_6b60, 0x000a_8040, 0x000d_6660, 0x000b_a300, 0x000d_6c80, 0x0024_21d0,
            0x000b_58c0, 0x0015_e360] },
    Port { entry: 0x0024_30a0, len: 254, hash: 0xeb30_6fdb, body: ctf::flag_failure,
        resumes: &[0x0024_315e], resume: ctf::flag_failure_resume, calls: &[0x0019_eb90] },
    Port { entry: 0x0024_3c00, len: 711, hash: 0x6aa6_29bf, body: ctf::arming_zones,
        resumes: &[0x0024_3c68], resume: ctf::arming_zones_resume, calls: &[0x0019_ec40] },
    Port { entry: 0x002b_c3d0, len: 77, hash: 0xbf88_f89f, body: speed::ball_carrier,
        resumes: &[0x002b_c3ea], resume: speed::ball_carrier_resume, calls: &[0x0019_f3c0] },
    leaf(0x002b_dd70, 282, 0x06a6_714f, king::spline_points),
    leaf(0x002b_de90, 438, 0x0b49_d3e6, king::bezier),
    Port { entry: 0x002b_e6d0, len: 427, hash: 0xf007_1f90, body: king::nav_point,
        resumes: &[0x002b_e73f, 0x002b_e7ae, 0x002b_e870], resume: king::nav_point_resume,
        calls: &[0x000b_9dd0, 0x002b_e3b0, 0x0024_e59f] },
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
            .ok_or_else(|| format!("unknown multiplayer math at {entry:#x}"))?;
        if dispatch.override_name(entry).is_some()
            || port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc))
        {
            return Err(format!(
                "duplicate multiplayer math or resume at {entry:#x}"
            ));
        }
        if bytes(entry, port.len).map(fnv1a) != Some(port.hash) {
            return Err(format!("unexpected multiplayer math at {entry:#x}"));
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
