//! Weapon simulation state, network payloads and event application.
//! The item layer, bitstream and unit actions retain their guest calling
//! conventions. See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, pop, push};
use crate::simulation_abi::{
    above, add, clear_low, cmp, cmp8, cmp16, dec, describe, describe_creation, finish, inc, load,
    local, logic, logic8, release, reserve, set_low, set_low_word, set_word, shl, simd_fault,
    store, word, x87,
};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use ir::SseOp;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

mod codec;
mod events;
mod state;
#[cfg(test)]
mod tests;

use codec::*;
use events::*;
use state::*;

pub(crate) const FEATURE: &str = "host:simulation-weapon-methods";
pub(crate) const NAME: &str = "Simulation weapon methods";
const OBJECTS: u32 = 0x4e_0300;
const TAGS: u32 = 0x4e_3b44;
const SCENARIO: u32 = 0x4e_0350;
const NONE: u32 = u32::MAX;
const FLAGS: u32 = 0x800;
const REGISTRATION: u32 = 0x1000;
const AMMO: u32 = 0x2000;

type Step = Result<TransferAbi, GuestFault>;
type Fault = Result<(), GuestFault>;

/// Direct call and tail targets with the bytes of arguments each pops.
const CALLEES: [(u32, u32); 46] = [
    (0x08_2b30, 0),
    (0x08_6d20, 8),
    (0x08_6e40, 8),
    (0x08_6f10, 4),
    (0x08_6f50, 4),
    (0x0a_02e0, 16),
    (0x0a_0350, 20),
    (0x0a_0540, 16),
    (0x0a_0640, 12),
    (0x0a_58d0, 0),
    (0x0a_5bd0, 0),
    (0x0a_6430, 4),
    (0x0a_6660, 4),
    (0x0a_6810, 0),
    (0x0a_6900, 0),
    (0x0a_7180, 0),
    (0x0a_8dd0, 4),
    (0x0a_a4d0, 20),
    (0x0a_a8e0, 4),
    (0x0a_b5e0, 0),
    (0x0a_b700, 0),
    (0x0b_5650, 4),
    (0x0b_56e0, 0),
    (0x0b_5760, 0),
    (0x0b_66f0, 0),
    (0x0b_8c00, 4),
    (0x0b_9b90, 4),
    (0x0c_d4e0, 8),
    (0x0c_d7b0, 12),
    (0x0d_0930, 0),
    (0x0e_68c0, 4),
    (0x0e_6900, 0),
    (0x0f_d980, 4),
    (0x10_0f00, 0),
    (0x10_2fb0, 8),
    (0x10_3e60, 4),
    (0x11_c9c0, 0),
    (0x14_2570, 4),
    (0x15_e050, 8),
    (0x15_e130, 0),
    (0x17_5fa0, 4),
    (0x19_4bc0, 4),
    (0x19_5720, 4),
    (0x19_57d0, 0),
    (0x19_59c0, 4),
    (0x24_f6b0, 0),
];

/// A body, entered at its entry or at one of its resumes.
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Step;

#[derive(Clone, Copy)]
enum Body {
    Code(Run),
    /// The event description around virtual method `+0x1c`, with its format.
    Describe(u32),
    /// The creation description of a weapon, with its format.
    Creation(u32),
}

struct Site {
    entry: u32,
    /// The body's length and FNV-1a, so only the retail bytes bind.
    len: usize,
    hash: u64,
    body: Body,
    resumes: &'static [u32],
}

impl Site {
    fn run(&self, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
        match self.body {
            Body::Code(run) => run(pc, cpu, mem),
            Body::Describe(format) => describe(pc - self.entry, self.entry, format, cpu, mem),
            Body::Creation(format) => {
                describe_creation(pc - self.entry, self.entry, format, cpu, mem)
            }
        }
    }
}

const fn site(entry: u32, len: usize, hash: u64, body: Body, resumes: &'static [u32]) -> Site {
    Site {
        entry,
        len,
        hash,
        body,
        resumes,
    }
}

use Body::{Code, Creation, Describe};

// In address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x09_dcd0, 25, 0x5e7a_49ce_3d0f_5254, Code(interpolation), &[]),
    site(0x0a_1eb0, 85, 0x00dd_8d41_684a_9b95, Code(creation), &[]),
    site(0x0a_1f10, 86, 0xfa8e_ca4d_bfd3_5b16, Code(baseline), &[0x0a_1f3b]),
    site(0x0a_1f70, 430, 0xf74c_a446_0a55_8e8b, Code(collect_update), &[0x0a_1fac, 0x0a_2071]),
    site(0x0a_2120, 21, 0xd4f9_5875_70ac_102b, Code(create), &[]),
    site(0x0a_2140, 452, 0x242f_19dd_e8e2_3533, Code(apply_update), &[0x0a_218a, 0x0a_219c, 0x0a_227a, 0x0a_2294]),
    site(0x0a_2310, 105, 0x384f_4d45_9bb0_2729, Creation(0x45_275c), &[0x0a_234e, 0x0a_2370]),
    site(0x0a_2380, 25, 0x2633_beaa_ff13_69c4, Code(encode_creation), &[0x0a_2394]),
    site(0x0a_23a0, 67, 0x7c30_eec7_1ee9_5273, Code(decode_creation), &[0x0a_23b6]),
    site(0x0a_23f0, 121, 0x29a2_bd4b_90a6_3b2d, Code(update_bits), &[0x0a_2404]),
    site(0x0a_2470, 593, 0x6dc5_1caf_587f_99be, Code(encode_update), &[0x0a_24b6, 0x0a_2530, 0x0a_255c, 0x0a_256a, 0x0a_2573, 0x0a_2584, 0x0a_25b1, 0x0a_25bf, 0x0a_25c8, 0x0a_25d9, 0x0a_260f, 0x0a_261d, 0x0a_264b, 0x0a_2659, 0x0a_2689, 0x0a_2692]),
    site(0x0a_26d0, 279, 0xcfb1_05f8_c358_b400, Code(decode_update), &[0x0a_26ee, 0x0a_26f8, 0x0a_2703, 0x0a_2714, 0x0a_271f, 0x0a_2754, 0x0a_275f, 0x0a_276d, 0x0a_277b]),
    site(0x0a_27f0, 85, 0xa486_df62_7645_8095, Code(lossy), &[0x0a_2808]),
    site(0x0a_2870, 43, 0xd2b2_926d_9ce1_2fdc, Code(fire_bits), &[]),
    site(0x0a_28a0, 54, 0xccb1_bfc4_6206_f626, Describe(0x45_26e8), &[0x0a_28b6, 0x0a_28ce]),
    site(0x0a_28e0, 408, 0xd096_5a00_8280_3f9e, Code(encode_fire), &[0x0a_2910, 0x0a_2925, 0x0a_292e, 0x0a_294c, 0x0a_295a, 0x0a_29c3, 0x0a_29d1, 0x0a_29df, 0x0a_29e9, 0x0a_29f2, 0x0a_2a54, 0x0a_2a62, 0x0a_2a6b]),
    site(0x0a_2a80, 278, 0xc68e_b8e3_7b43_70a2, Code(decode_fire), &[0x0a_2a91, 0x0a_2ab5, 0x0a_2af6, 0x0a_2b11, 0x0a_2b1f, 0x0a_2b33, 0x0a_2b3d, 0x0a_2b52, 0x0a_2b5c, 0x0a_2b61, 0x0a_2b6f, 0x0a_2b79, 0x0a_2b82]),
    site(0x0a_2ba0, 663, 0xfcc7_5579_28b8_543f, Code(apply_fire), &[0x0a_2bb4, 0x0a_2ce7, 0x0a_2d49, 0x0a_2d7e, 0x0a_2d95, 0x0a_2dc1, 0x0a_2dd2, 0x0a_2de6, 0x0a_2df4, 0x0a_2dfa]),
    site(0x0a_2e50, 54, 0x2135_fb70_2c21_b05f, Describe(0x45_26b8), &[0x0a_2e66, 0x0a_2e7e]),
    site(0x0a_2e90, 113, 0xfbe3_8c3a_e488_e254, Code(reload), &[0x0a_2e9f, 0x0a_2ee2, 0x0a_2eed, 0x0a_2ef3]),
    site(0x0a_2f40, 54, 0x8107_8abe_8f9a_709c, Describe(0x45_268c), &[0x0a_2f56, 0x0a_2f6e]),
    site(0x0a_2f80, 135, 0x1de9_eea5_20c7_285f, Code(encode_slot), &[0x0a_2faf, 0x0a_2fc4, 0x0a_2fe3, 0x0a_2ff1, 0x0a_2ffa]),
    site(0x0a_3010, 145, 0xcde5_8bd2_ee92_1587, Code(decode_slot), &[0x0a_301e, 0x0a_302c, 0x0a_303a]),
    site(0x0a_30b0, 183, 0x8723_2a4c_ec4f_e362, Code(drop_weapon), &[0x0a_30bc, 0x0a_3151]),
    site(0x0a_3180, 54, 0xf2f0_8c58_def2_2dee, Describe(0x45_2658), &[0x0a_3196, 0x0a_31ae]),
    site(0x0a_31c0, 174, 0xdb8d_28f6_19d4_cfc7, Code(put_away), &[0x0a_31cb, 0x0a_3259]),
    site(0x0a_3290, 54, 0xf7da_d033_b8dc_7a8b, Describe(0x45_2628), &[0x0a_32a6, 0x0a_32be]),
    site(0x0a_32d0, 219, 0x4756_fa4e_365a_d018, Code(encode_pickup), &[0x0a_3301, 0x0a_3316, 0x0a_3336, 0x0a_3344, 0x0a_3364, 0x0a_3372, 0x0a_3390, 0x0a_339e]),
    site(0x0a_33b0, 112, 0x36c5_bf84_7a48_8e29, Code(decode_pickup), &[0x0a_33bd, 0x0a_33cc, 0x0a_33d8, 0x0a_33e4]),
    site(0x0a_3420, 354, 0x09cb_24be_3273_08a8, Code(pickup), &[0x0a_3437, 0x0a_3441, 0x0a_34fc, 0x0a_356e]),
    site(0x0a_35c0, 54, 0x2187_8964_431f_aac0, Describe(0x45_25f8), &[0x0a_35d6, 0x0a_35ee]),
    site(0x0a_3600, 94, 0xf90b_25da_fff0_826e, Code(encode_effect), &[0x0a_362d, 0x0a_3642, 0x0a_3652]),
    site(0x0a_3660, 56, 0xef8d_7ba0_2d0e_e75f, Code(decode_effect), &[0x0a_366d, 0x0a_3680]),
    site(0x0a_36a0, 736, 0xecde_0ef3_39ff_7066, Code(effect), &[0x0a_36b2, 0x0a_3957]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The direct callees the lift must keep. Virtual calls take their targets
/// from guest memory.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES.iter().map(|&(target, _)| target)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown simulation weapon method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate simulation weapon method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected simulation weapon method at {entry:#x}"
        );
        if entry == 0x0a_3420 {
            // The four pickup actions select bytes 0, 2, 1, 3 respectively.
            for (i, branch) in [0x0a_3512u32, 0x0a_3518, 0x0a_351e, 0x0a_3524]
                .into_iter()
                .enumerate()
            {
                ensure!(
                    x.bytes_at(0x0a_3584 + 4 * i as u32, 4)? == branch.to_le_bytes(),
                    "unexpected weapon pickup table"
                );
            }
        }
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let step = site.run(entry, cpu, &mut ctx.memory());
            finish(cpu, ctx, step)
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                let step = site.run(pc, cpu, &mut ctx.memory());
                finish(cpu, ctx, step)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

fn stack(cpu: &CpuAbi, mem: &Guest, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(local(cpu, offset))
}

fn test_al(cpu: &mut CpuAbi) -> bool {
    logic8(cpu, cpu.eax as u8);
    cpu.eax as u8 != 0
}

fn restore(cpu: &mut CpuAbi, mem: &Guest) -> Fault {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    Ok(())
}

fn sse(cpu: &mut CpuAbi, pc: u32, op: SseOp, reg: usize, rhs: u32) -> Fault {
    let lhs = u128::from_le_bytes(cpu.xmm[reg]);
    let result =
        ir::interp::sse_op(&mut cpu.mxcsr, op, &[lhs, rhs.into()]).map_err(|_| simd_fault(pc))?;
    cpu.xmm[reg] = result.to_le_bytes();
    Ok(())
}

/// Complete each word before advancing either pointer so that faults and
/// overlapping records retain the original direction and partial progress.
fn dwords(cpu: &mut CpuAbi, mem: &mut Guest, count: u32, copy: bool) -> Fault {
    let step = if cpu.eflags & 0x400 == 0 {
        4
    } else {
        0xffff_fffc
    };
    cpu.ecx = count;
    while cpu.ecx != 0 {
        let value = if copy { mem.u32(cpu.esi)? } else { cpu.eax };
        mem.set_u32(cpu.edi, value)?;
        if copy {
            cpu.esi = at(cpu.esi, step)
        }
        cpu.edi = at(cpu.edi, step);
        cpu.ecx -= 1;
    }
    Ok(())
}
