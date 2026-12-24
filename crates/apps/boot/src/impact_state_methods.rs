//! Effect creation, lifetime and material responses to impacts. Each call
//! crosses the guest ABI so that hooks, stack effects and continuation PCs
//! are preserved. See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, imul, pop, push};
use crate::simulation_abi::{
    Step, add, clear_low, cmp, cmp8, cmp16, dec, finish, inc, load, local, logic, logic8, release,
    reserve, set_low, set_low_word, set_word, shl, shr, simd_fault, store, word,
};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use ir::SseOp;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

mod effects;
mod impacts;
mod materials;
mod spawn;
#[cfg(test)]
mod tests;

use effects::*;
use impacts::*;
use materials::*;
use spawn::*;

pub(crate) const FEATURE: &str = "host:impact-state-methods";
pub(crate) const NAME: &str = "Impact state methods";
const OBJECTS: u32 = 0x4e_0300;
const TAGS: u32 = 0x4e_3b44;
const NONE: u32 = u32::MAX;
const BODIES: u32 = 0x51_e9b8;
const IMPACTS: u32 = 0x51_ebfc;
const IMPACT_LISTS: u32 = 0x51_ec00;
const SOUND_SLOTS: u32 = 0x50_213c;
const EFFECTS: u32 = 0x4e_a93c;

type Fault = Result<(), GuestFault>;
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Step;

struct Site {
    entry: u32,
    len: usize,
    hash: u64,
    run: Run,
    resumes: &'static [u32],
}
const fn site(entry: u32, len: usize, hash: u64, run: Run, resumes: &'static [u32]) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resumes,
    }
}

#[rustfmt::skip]
const SITES: &[Site] = &[
    site(0x17_65e0, 195, 0x00ef_559f_2427_75e9, spawn_at_point, &[0x17_6613, 0x17_668d, 0x17_6695]),
    site(0x17_66b0, 203, 0x7953_a514_1de9_2d0a, spawn_on_object, &[0x17_674d, 0x17_6758, 0x17_6770]),
    site(0x17_6870, 246, 0xe315_d32f_f333_af31, spawn_at_marker, &[0x17_6935, 0x17_6945, 0x17_695b]),
    site(0x17_6970, 211, 0x07e8_b35a_f637_31a5, spawn_with_locations, &[0x17_6a3d]),
    site(0x17_6ad0, 143, 0x02ce_198a_80fe_e21e, spawn_with_owner, &[0x17_6af0, 0x17_6b59]),
    site(0x17_6b60, 67, 0xd1ae_065f_1d87_2bd5, spawn_with_owner, &[0x17_6b7c, 0x17_6b9d]),
    site(0x17_7310, 139, 0xd6aa_3e2a_4a88_381f, start_effect, &[0x17_7354, 0x17_7384, 0x17_7391]),
    site(0x17_9850, 48, 0xf1b2_29e2_1fff_1cf9, update_effect, &[0x17_9859, 0x17_9862, 0x17_986d, 0x17_987c]),
    site(0x17_ae50, 103, 0x00ce_2188_be3d_56a3, next_location, &[0x17_aeb1]),
    site(0x17_af80, 72, 0x8931_120e_f58b_89ed, remove_system, &[0x17_afbe]),
    site(0x17_b160, 98, 0x8558_ba2b_4ae1_2f25, ping_effect, &[0x17_b1bb]),
    site(0x17_b1d0, 147, 0xa72c_bda1_a28f_d308, model_changed, &[0x17_b260]),
    site(0x22_64a0, 509, 0x3641_662f_d52e_d3ee, impact_new, &[0x22_64b3, 0x22_6565, 0x22_6600, 0x22_6656, 0x22_667e, 0x22_6689]),
    site(0x22_66a0, 573, 0x8fd8_a0ad_88da_1295, impact_delete, &[0x22_6744, 0x22_675a, 0x22_677a, 0x22_67ab, 0x22_681c, 0x22_6828, 0x22_6838, 0x22_68bf, 0x22_68d3]),
    site(0x22_73d0, 274, 0x7a77_adfb_b0e9_454f, sound_scale, &[0x22_74b1, 0x22_74d2]),
    site(0x22_84c0, 267, 0x9c15_e030_7bd6_96c0, select_material, &[0x22_85c4]),
    site(0x22_85d0, 412, 0xddde_755d_8794_813e, emit_impact, &[0x22_8656, 0x22_86ac, 0x22_8764]),
];

// External calls and tail transfers with their argument cleanup.
const CALLEES: &[(u32, u32)] = &[
    (0x0b_8d30, 12),
    (0x0b_9dd0, 0),
    (0x11_bed0, 0),
    (0x11_c120, 4),
    (0x12_01a0, 0),
    (0x16_b840, 0),
    (0x16_ba40, 0),
    (0x17_5100, 4),
    (0x17_5fa0, 4),
    (0x17_6330, 0),
    (0x17_63a0, 4),
    (0x17_6a50, 16),
    (0x17_7260, 4),
    (0x17_82a0, 0),
    (0x17_8360, 16),
    (0x17_8b80, 0),
    (0x17_92b0, 8),
    (0x17_94e0, 4),
    (0x17_9730, 0),
    (0x17_9810, 0),
    (0x18_83e0, 48),
    (0x18_a750, 4),
    (0x1d_0c00, 0),
    (0x22_77b0, 0),
    (0x22_7990, 16),
    (0x22_81a0, 8),
    (0x22_83e0, 0),
    (0x22_9430, 0),
    (0x22_94a0, 12),
    (0x22_a560, 4),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES.iter().map(|&(target, _)| target)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown impact state method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate impact state method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected impact state method at {entry:#x}"
        );
        let run = site.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let step = run(entry, cpu, &mut ctx.memory());
            finish(cpu, ctx, step)
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                let step = run(pc, cpu, &mut ctx.memory());
                finish(cpu, ctx, step)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

fn at(base: u32, off: u32) -> u32 {
    base.wrapping_add(off)
}
fn indexed(base: u32, index: u32, scale: u32, off: u32) -> u32 {
    at(at(base, index.wrapping_mul(scale)), off)
}
fn stack(c: &CpuAbi, m: &Guest, off: u32) -> Result<u32, GuestFault> {
    m.u32(local(c, off))
}
fn restore(c: &mut CpuAbi, m: &Guest) -> Fault {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    Ok(())
}
fn test_al(c: &mut CpuAbi) -> bool {
    logic8(c, c.eax as u8);
    c.eax as u8 != 0
}
fn low(c: &CpuAbi, r: usize) -> u32 {
    u128::from_le_bytes(c.xmm[r]) as u32
}
fn scalar(c: &mut CpuAbi, pc: u32, op: SseOp, r: usize, b: u32) -> Fault {
    let args = [u128::from_le_bytes(c.xmm[r]), b.into()];
    let bits = ir::interp::sse_op(&mut c.mxcsr, op, &args).map_err(|_| simd_fault(pc))?;
    c.xmm[r] = bits.to_le_bytes();
    Ok(())
}
fn body_offset(c: &mut CpuAbi, handle: u32) -> u32 {
    let slot = logic(c, handle & 0xffff);
    shl(c, slot * 5, 5)
}
