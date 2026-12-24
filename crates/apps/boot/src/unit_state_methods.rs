//! Unit control, seat traversal, weapon selection and view state. Each call
//! crosses the guest ABI so that hooks, stack effects and continuation PCs
//! are preserved. See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, imul, pop, push};
use crate::simulation_abi::{
    Step, above, add, clear_low, cmp, cmp8, cmp16, dec, finish, inc, load, local, logic, logic8,
    release, reserve, set_low, set_low_word, set_word, shl, shr, simd_fault, store, word, x87,
};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use ir::SseOp;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

mod axes;
mod control;
mod inventory;
mod seats;
mod selection;
#[cfg(test)]
mod tests;
mod zoom;

use axes::*;
use control::*;
use inventory::*;
use seats::*;
use selection::*;
use zoom::*;

pub(crate) const FEATURE: &str = "host:unit-state-methods";
pub(crate) const NAME: &str = "Unit state methods";
const OBJECTS: u32 = 0x4e_0300;
const TAGS: u32 = 0x4e_3b44;
const GLOBALS: u32 = 0x4e_034c;
const NONE: u32 = u32::MAX;
const ONE: u32 = 0x45_dbc0;
const ZERO: u32 = 0x45_dbd8;
const MARK_UPDATE: u32 = 0x0b_58c0;
const CAN_ZOOM: u32 = 0x10_0f70;
const SUBMIT: u32 = 0x0e_6900;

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

// The next-weapon fingerprint includes eight alignment bytes before its loop.
#[rustfmt::skip]
const SITES:&[Site]=&[
    site(0x0c_75d0, 374, 0x1ad1_4fd9_9c01_09b5, couple_axes, &[]),
    site(0x0c_7750, 227, 0x3992_1c39_fd13_fa66, advance_axis, &[]),
    site(0x0c_8200, 140, 0x567f_fd06_c82c_b73f, seat_animation, &[0x0c_8280]),
    site(0x0c_86e0, 376, 0xcc11_c0ef_ff47_75aa, unzoom, &[0x0c_8706, 0x0c_8721, 0x0c_8780]),
    site(0x0c_8880, 216, 0xacc1_8279_cf1a_64a9, magnification, &[0x0c_88c7]),
    site(0x0c_8a10, 46, 0x3460_3efe_68ed_4459, sprinting, &[]),
    site(0x0c_8a40, 306, 0x3b20_af27_bc9b_d5a8, collect_seats, &[0x0c_8b62]),
    site(0x0c_9d00, 297, 0xc3d1_3c10_930a_610e, weapon_state, &[0x0c_9e04, 0x0c_9e23]),
    site(0x0c_bf60, 166, 0x2789_c2c9_a440_71ef, active_control, &[0x0c_bff4, 0x0c_c000]),
    site(0x0c_cd60, 159, 0x2a3b_c1ac_9f08_b397, starting_weapon, &[0x0c_cd8a, 0x0c_cd92, 0x0c_cde0]),
    site(0x0c_cff0, 200, 0xf3c7_6353_60c2_94ec, delete_weapons, &[0x0c_d05f, 0x0c_d0a7, 0x0c_d0ae]),
    site(0x0c_d4e0, 211, 0x531d_ae7b_cec8_31a6, put_away, &[0x0c_d574, 0x0c_d585, 0x0c_d595]),
    site(0x0c_d6a0, 265, 0x0f64_c09d_768b_d781, weapon_in_seat, &[0x0c_d789]),
    site(0x0c_deb0, 311, 0xf5bd_e973_bc66_dd87, next_weapon, &[0x0c_df32]),
    site(0x0c_ea70, 187, 0x2ca4_6a40_1174_21bf, set_weapon, &[0x0c_eaa5, 0x0c_eaac, 0x0c_eae6, 0x0c_eb1b, 0x0c_eb24]),
    site(0x0d_03b0, 48, 0x16a2_a642_c21d_7619, flying, &[]),
    site(0x0d_0e00, 96, 0x22e4_6f0d_b4f6_8d54, disable_camouflage, &[0x0d_0e5f]),
    site(0x0d_0e60, 200, 0x43bc_f70e_586c_cdcf, reduce_camouflage, &[0x0d_0e8e]),
];

// External calls and tail transfers with their argument cleanup.
const CALLEES: &[(u32, u32)] = &[
    (0x0b_58c0, 8),
    (0x0b_7930, 12),
    (0x0b_7b40, 4),
    (0x0b_adc0, 4),
    (0x0c_5740, 4),
    (0x0c_c810, 4),
    (0x0c_cf20, 0),
    (0x0c_e470, 0),
    (0x0c_ea00, 0),
    (0x0e_4050, 0),
    (0x0e_68c0, 4),
    (0x0e_6900, 0),
    (0x10_0f70, 0),
    (0x10_1090, 0),
    (0x10_1980, 8),
    (0x10_ca80, 4),
    (0x10_ccc0, 0),
    (0x10_cd50, 0),
    (0x10_fcd0, 12),
    (0x15_20f0, 0),
    (0x18_96c0, 4),
    (0x1c_b920, 0),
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
            .map_err(|_| anyhow::anyhow!("unknown unit state method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate unit state method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected unit state method at {entry:#x}"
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
fn header(body_table: u32, tripled: u32) -> u32 {
    indexed(body_table, tripled, 4, 8)
}
fn sx(v: u32) -> u32 {
    v as i16 as u32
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
