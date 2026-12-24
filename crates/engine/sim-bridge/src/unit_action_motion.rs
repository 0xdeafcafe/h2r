//! Retail's unit action callbacks that move a unit (`unit_action_motion`):
//! melee starts, vaults and climbs, and seat entries, swaps and exits, run
//! natively in place of their lifted bodies. Registers, flags, the x87 and
//! SSE state, stack slots and guest memory are left as retail leaves them,
//! at every access, unmasked exceptions included, and every callee stays one
//! guest call, so hooks on callees still run. A port binds only the whole
//! retail body, by length and hash.
//! See docs/recompiler/emit/lift-pruning.md.

use runtime::{CpuAbi, Dispatch, Guest};

mod climb;
mod cpu;
mod items;
mod melee;
mod seats;
#[cfg(test)]
mod tests;

use cpu::{Exit, Op};

pub const FEATURE: &str = "host:unit_action_motion";
pub const NAME: &str = "Unit action motion";

type Body = fn(&mut Op) -> Exit;
type Resume = fn(&mut Op, u32) -> Exit;

#[derive(Clone, Copy)]
struct Port {
    entry: u32,
    len: usize,
    /// FNV-1a of the retail body.
    hash: u32,
    body: Body,
    /// The direct callees.
    callees: &'static [u32],
    /// The return addresses of those calls, and their continuation.
    resumes: &'static [u32],
    resume: Resume,
}

const fn port(
    entry: u32,
    len: usize,
    hash: u32,
    body: Body,
    callees: &'static [u32],
    resumes: &'static [u32],
    resume: Resume,
) -> Port {
    Port {
        entry,
        len,
        hash,
        body,
        callees,
        resumes,
        resume,
    }
}

// In address order.
#[rustfmt::skip]
static PORTS: &[Port] = &[
    port(0x000e_7110, 360, 0x7cd9_d5ac, melee::lunge,
        &[0x0c_86e0, 0x0c_bd50, 0x0e_69c0, 0x0e_6fe0, 0x10_1490, 0x10_29d0, 0x11_0ab0, 0x11_3e90],
        &[0x0e_7163, 0x0e_71b8, 0x0e_71d0, 0x0e_71de, 0x0e_71ea, 0x0e_71f6, 0x0e_7217,
          0x0e_722a, 0x0e_7237, 0x0e_723f, 0x0e_7259],
        melee::lunge_resume),
    port(0x000e_7440, 533, 0xa414_a132, melee::select,
        &[0x11_3e90],
        &[0x0e_7497, 0x0e_74b1, 0x0e_74cb, 0x0e_74e5, 0x0e_74ff, 0x0e_7519, 0x0e_7533,
          0x0e_754d, 0x0e_7567, 0x0e_7581, 0x0e_759b, 0x0e_75b5, 0x0e_75cf, 0x0e_75e9,
          0x0e_7603, 0x0e_761d, 0x0e_7637, 0x0e_7651],
        melee::selected),
    port(0x000e_8980, 402, 0x5d8c_4248, melee::grip,
        &[0x0c_d6a0, 0x0e_69c0, 0x0e_6fe0, 0x0e_8510, 0x0e_8720, 0x11_0ab0],
        &[0x0e_89e7, 0x0e_8a18, 0x0e_8a68, 0x0e_8a79, 0x0e_8a85, 0x0e_8a91, 0x0e_8a9d,
          0x0e_8ab3, 0x0e_8acb],
        melee::grip_resume),
    port(0x000e_8de0, 538, 0xc5ef_fccb, seats::drop_weapon,
        &[0x0b_adc0, 0x0c_d660, 0x0c_e920, 0x0e_69c0, 0x0e_8460, 0x0e_8720, 0x10_1740,
          0x19_1f3a],
        &[0x0e_8e7a, 0x0e_8f0d, 0x0e_8f19, 0x0e_8f25, 0x0e_8f2e, 0x0e_8f3a, 0x0e_8f46,
          0x0e_8f52, 0x0e_8f5a, 0x0e_8f70, 0x0e_8f83, 0x0e_8f8c, 0x0e_8fa2, 0x0e_8fee],
        seats::drop_weapon_resume),
    port(0x000e_9000, 359, 0xc76b_ffaf, seats::pickup,
        &[0x0c_86e0, 0x0c_bd50, 0x0c_d0c0, 0x0c_d7b0, 0x0e_69c0, 0x14_de90, 0x19_1fab],
        &[0x0e_9043, 0x0e_9091, 0x0e_90c7, 0x0e_90d3, 0x0e_90dc, 0x0e_90e8, 0x0e_90f4,
          0x0e_9100, 0x0e_9111, 0x0e_911d, 0x0e_912d, 0x0e_914f, 0x0e_9158],
        seats::pickup_resume),
    port(0x000e_9190, 328, 0x2404_6ebf, seats::swap_weapons,
        &[0x0c_d0c0, 0x0e_8de0, 0x1c_a260],
        &[0x0e_925a, 0x0e_9263, 0x0e_9279, 0x0e_929b, 0x0e_92b7, 0x0e_92cc],
        seats::swap_resume),
    port(0x000e_9830, 345, 0x7aef_1f1d, melee::leap,
        &[0x0e_4050, 0x0e_9780, 0x10_f430, 0x10_f5f0, 0x11_0ab0],
        &[0x0e_983f, 0x0e_989a, 0x0e_98b6, 0x0e_9924, 0x0e_995d],
        melee::leap_resume),
    port(0x000e_9ed0, 437, 0x8555_71b2, melee::request,
        &[0x0a_8cf0, 0x0c_86e0, 0x0e_6900, 0x0e_69c0, 0x0e_9a20],
        &[0x0e_9fe0, 0x0e_9fec, 0x0e_9ff5, 0x0e_a001, 0x0e_a036, 0x0e_a03f, 0x0e_a058,
          0x0e_a06b],
        melee::request_resume),
    port(0x000e_a8e0, 483, 0x1914_38bb, seats::eject,
        &[0x0b_58c0, 0x0b_8b70, 0x0b_9a90, 0x0b_9b90, 0x0b_9d20, 0x0b_d020, 0x0b_ef30,
          0x0c_bd50, 0x0c_c810, 0x0c_deb0, 0x0d_1000, 0x0d_12b0, 0x0d_b670, 0x0e_0070,
          0x0e_8720, 0x0e_e460, 0x10_eef0, 0x1b_ba70, 0x1b_bcc0],
        &[0x0e_a955, 0x0e_a97e, 0x0e_a9a3, 0x0e_a9ab, 0x0e_a9c9, 0x0e_a9db, 0x0e_a9e0,
          0x0e_a9fd, 0x0e_aa1b, 0x0e_aa2e, 0x0e_aa41, 0x0e_aa4d, 0x0e_aa57, 0x0e_aa71,
          0x0e_aa7b, 0x0e_aa91, 0x0e_aaaa, 0x0e_aab2, 0x0e_aab9],
        seats::eject_resume),
    port(0x000e_ac90, 456, 0xcb93_37c0, seats::launch,
        &[0x0b_7360, 0x0b_a160, 0x0e_a8e0, 0x1c_bfd0],
        &[0x0e_ad1a, 0x0e_ad26, 0x0e_adde, 0x0e_ae4e],
        seats::launch_resume),
    port(0x000e_b090, 469, 0x9a04_c317, seats::flip_board,
        &[0x0a_8b90, 0x0c_c810, 0x0d_12b0, 0x0e_69c0, 0x0e_af50, 0x11_3e90, 0x18_74b0],
        &[0x0e_b15a, 0x0e_b170, 0x0e_b17e, 0x0e_b18c, 0x0e_b19a, 0x0e_b1af, 0x0e_b1cc,
          0x0e_b204, 0x0e_b241, 0x0e_b24d],
        seats::flip_board_resume),
    port(0x000e_b3c0, 343, 0xc6fd_e1d0, seats::leave,
        &[0x0c_c810, 0x0e_6960, 0x0e_69c0, 0x10_f430],
        &[0x0e_b421, 0x0e_b44b, 0x0e_b457, 0x0e_b463, 0x0e_b46f, 0x0e_b47b, 0x0e_b487,
          0x0e_b49e, 0x0e_b4aa, 0x0e_b4d6, 0x0e_b4fd],
        seats::leave_resume),
    port(0x000e_b5d0, 519, 0x854d_b6bb, climb::hoist,
        &[0x0b_a160, 0x0d_66d0, 0x0f_5dc0],
        &[0x0e_b60e, 0x0e_b69d, 0x0e_b6b0, 0x0e_b786],
        climb::hoist_resume),
    port(0x000e_b7e0, 371, 0xe8b4_a76d, climb::vault,
        &[0x03_0bf0, 0x0b_75a0, 0x0b_9a50, 0x0e_56f0, 0x0e_e090],
        &[0x0e_b850, 0x0e_b859, 0x0e_b878, 0x0e_b883, 0x0e_b905],
        climb::vault_resume),
    port(0x000e_b960, 320, 0xfe31_4651, climb::settle,
        &[0x0b_a160, 0x0e_56f0, 0x0e_c0d0, 0x10_f9b0, 0x14_1590, 0x14_1f60, 0x14_2a60],
        &[0x0e_b9ae, 0x0e_b9c8, 0x0e_b9e0, 0x0e_b9f8, 0x0e_ba07, 0x0e_ba2c, 0x0e_ba3f,
          0x0e_ba54, 0x0e_ba61],
        climb::settle_resume),
    port(0x000e_bb40, 487, 0xf727_2a82, climb::mantle_up,
        &[0x0b_9dd0, 0x0e_e090, 0x10_f630],
        &[0x0e_bbe3, 0x0e_bbf8, 0x0e_bcda],
        climb::mantle_up_resume),
    port(0x000e_bd30, 487, 0x74f5_6ca0, climb::mantle_down,
        &[0x0b_9dd0, 0x0e_e090, 0x10_f630],
        &[0x0e_bdd3, 0x0e_bde8, 0x0e_beca],
        climb::mantle_down_resume),
    port(0x000e_c380, 364, 0xb37b_d873, items::throw,
        &[0x0e_69c0, 0x0e_dff0, 0x11_3e90, 0x1c_6ee0],
        &[0x0e_c3e6, 0x0e_c3f2, 0x0e_c3fb, 0x0e_c407, 0x0e_c41e, 0x0e_c430, 0x0e_c4cb],
        items::throw_resume),
    port(0x000e_c9a0, 375, 0x033a_ee43, climb::dismount,
        &[0x0b_9dd0, 0x0e_5750, 0x0e_e090, 0x10_f430],
        &[0x0e_c9d9, 0x0e_c9e8, 0x0e_ca02, 0x0e_cb04],
        climb::dismount_resume),
    port(0x000e_cdc0, 353, 0xab41_2c92, climb::ground_probe,
        &[0x0b_7360, 0x0b_7740, 0x0b_9b90, 0x0b_9dd0, 0x0b_ba20, 0x0e_c0d0, 0x0f_a1a0,
          0x1c_4b00],
        &[0x0e_cdda, 0x0e_ce05, 0x0e_ce39, 0x0e_ce71, 0x0e_cebd, 0x0e_cec9, 0x0e_cf0a,
          0x0e_cf11, 0x0e_cf18],
        climb::ground_probe_resume),
    port(0x000e_d600, 125, 0x7d16_f92f, items::cook,
        &[0x11_3e90, 0x1c_6ee0],
        &[0x0e_d61d, 0x0e_d62a],
        items::cook_resume),
    port(0x000e_e7f0, 171, 0x5d37_47df, items::feedback,
        &[0x0b_adc0, 0x16_8896],
        &[0x0e_e801, 0x0e_e81c, 0x0e_e896],
        items::feedback_resume),
];

pub fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.entry)
}

/// The callees the lift must keep: those this module does not replace.
pub fn targets() -> impl Iterator<Item = u32> {
    PORTS
        .iter()
        .flat_map(|port| port.callees.iter().copied())
        .filter(|&t| PORTS.binary_search_by_key(&t, |port| port.entry).is_err())
}

fn fnv1a(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5, |hash, &byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

/// Runs `step` on the guest, reporting what an instruction raised.
fn run(
    cpu: &mut CpuAbi,
    ctx: &mut runtime::ExecCtx,
    step: impl FnOnce(&mut CpuAbi, &mut Guest) -> Exit,
) -> Exit {
    let step = step(cpu, &mut ctx.memory());
    cpu::finish(cpu, ctx, step)
}

/// Install the ports named by `roots`. `bytes` reads the image; a body that
/// is not retail's is refused.
pub fn install<'a>(
    dispatch: &mut Dispatch,
    bytes: impl Fn(u32, usize) -> Option<&'a [u8]>,
    roots: impl IntoIterator<Item = u32>,
) -> Result<(), String> {
    for entry in roots {
        let port = *PORTS
            .iter()
            .find(|port| port.entry == entry)
            .ok_or_else(|| format!("unknown unit action motion at {entry:#x}"))?;
        if dispatch.override_name(entry).is_some()
            || port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc))
        {
            return Err(format!(
                "duplicate unit action motion or resume at {entry:#x}"
            ));
        }
        if bytes(entry, port.len).map(fnv1a) != Some(port.hash) {
            return Err(format!("unexpected unit action motion at {entry:#x}"));
        }
        let (body, resume) = (port.body, port.resume);
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            run(cpu, ctx, |c, m| body(&mut Op { c, m }))
        });
        dispatch.implement_resumes(entry, port.resumes, move |cpu, ctx, pc| {
            run(cpu, ctx, |c, m| resume(&mut Op { c, m }, pc))
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
