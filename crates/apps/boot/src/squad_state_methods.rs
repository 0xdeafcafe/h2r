//! AI squad placement, membership and firing position reservations.
//! Preserve the data-array cursors and linked-list edges across calls.
//! Long walks resume at their guest back edges, including cyclic lists.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, imul, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

mod membership;
mod pools;
mod positions;
#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:squad_state_methods";
pub(crate) const NAME: &str = "Squad state method";

type Outcome = Result<TransferAbi, GuestFault>;
type Method = fn(u32, &mut CpuAbi, &mut Guest) -> Outcome;

struct Site {
    entry: u32,
    len: usize,
    hash: u64,
    run: Method,
    resumes: &'static [u32],
}

const fn site(entry: u32, len: usize, hash: u64, run: Method, resumes: &'static [u32]) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resumes,
    }
}

// Hash the entire span including any alignment skipped by local branches.

#[rustfmt::skip]
const SITES: &[Site] = &[
    site(0x200c20, 350, 0xd815_7b3b_ee6c_eaa2, pools::new_squad, &[0x200c30, 0x200d59]),
    site(0x200d80, 217, 0x8bae_b54b_9bbd_6323, pools::create_for_map, &[0x200e30, 0x200db0, 0x200dd4]),
    site(0x201a50, 121, 0x7acc_f0c9_c2f9_80f1, pools::remove_vehicle, &[0x201a80]),
    site(0x202370, 169, 0x7a71_117d_ec58_ba93, pools::group_roots, &[0x20240f, 0x2023a0, 0x2023c0]),
    site(0x2024c0, 169, 0x7a71_117d_ec58_ba93, pools::group_roots, &[0x20255f, 0x2024f0, 0x202510]),
    site(0x203bf0, 199, 0x13f9_00a3_8b85_a697, membership::activate, &[0x203c37, 0x203c7a, 0x203c88, 0x203c8f]),
    site(0x203cc0, 174, 0xfd49_e1db_598d_7e5f, membership::deactivate, &[0x203d10]),
    site(0x203d70, 341, 0x1124_2dc3_86ce_5cd1, membership::attach, &[0x203dc3, 0x203def, 0x203e30, 0x203e37, 0x203e6f, 0x203e99, 0x203eb3]),
    site(0x203ed0, 142, 0x50d0_eed5_d919_f3a5, membership::detach, &[0x203f20]),
    site(0x203f60, 75, 0xdbdc_c2d3_aa5a_107d, membership::attach_loose, &[0x203fa8]),
    site(0x203fb0, 92, 0xa55f_bdbe_4ff3_fbb0, membership::detach_loose, &[0x203fe0]),
    site(0x204390, 182, 0x6f75_9c4c_1d45_11fb, membership::within_bsp, &[0x2043fc, 0x204431, 0x204411]),
    site(0x204ca0, 140, 0x41fd_7680_6ef7_f7dc, membership::adopt, &[0x204cf0, 0x204d01, 0x204d14]),
    site(0x204d30, 64, 0x70ed_f243_5b86_d5c2, membership::actor_iterator, &[]),
    site(0x205320, 147, 0xa30f_c86c_2195_d16b, pools::deleted_unit, &[0x205350, 0x205364]),
    site(0x25dd20, 15, 0x75fd_934e_a1fd_dc77, positions::hash_position, &[]),
    site(0x25dd30, 18, 0x55db_4bd1_f5e3_98f6, positions::compare_positions, &[]),
    site(0x260060, 62, 0xc4f3_71dc_9d84_3815, positions::pre_evaluate, &[0x26008f, 0x260074]),
    site(0x2600a0, 60, 0x0d76_02a4_bfe3_d906, positions::post_evaluate, &[0x2600d0, 0x2600b0]),
    site(0x260160, 141, 0x679b_b0be_4be4_7f6a, positions::forced_evaluation, &[0x2601be, 0x2601d7, 0x2601e3]),
    site(0x2605d0, 154, 0x4e7c_0c8c_ca0f_b6ec, positions::select, &[0x2605da, 0x260611, 0x260633, 0x260660]),
    site(0x2626b0, 327, 0xb20f_e02b_1a96_b967, positions::change_position, &[0x2626e4, 0x2626f0, 0x262717, 0x262729, 0x262737, 0x262744, 0x262753, 0x26277d, 0x2627d5, 0x2627ea]),
    site(0x262800, 135, 0x846b_d0e5_48a1_7786, positions::discard, &[]),
    site(0x2628f0, 314, 0x3c9c_aa1b_c05b_92f7, positions::set_position, &[0x262930, 0x262957, 0x2629b9, 0x2629fd, 0x262978, 0x2629d0]),
    site(0x262a30, 85, 0x9780_a78d_26d4_9ef1, positions::owner, &[0x262a4d, 0x262a68]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// Include the evaluator table heads as well as direct call targets.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [
        0x13e270, 0x13e2d0, 0x13e320, 0x16b840, 0x16bae0, 0x1e1150, 0x1e11b0, 0x1e13f0, 0x1e22d0,
        0x1e3400, 0x1e4990, 0x1f4280, 0x1f46f0, 0x201520, 0x202420, 0x202570, 0x203bf0, 0x203ed0,
        0x203f60, 0x204b20, 0x204d30, 0x25dd50, 0x25f7b0, 0x25ff90, 0x260060, 0x2600a0, 0x260670,
        0x261510, 0x261d20, 0x262800, 0x2628f0, 0x262b40, 0x26def0, 0x320560,
    ]
    .into_iter()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let s = SITES
            .iter()
            .find(|s| s.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown squad state entry {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && s.resumes.iter().all(|&pc| !dispatch.resume_claimed(pc)),
            "duplicate squad state entry or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, s.len)?) == s.hash,
            "unexpected squad state body at {entry:#x}"
        );
        let run = s.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            run(entry, cpu, &mut ctx.memory())
        });
        if !s.resumes.is_empty() {
            dispatch.implement_resumes(entry, s.resumes, move |cpu, ctx, pc| {
                run(pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

const NONE: u32 = u32::MAX;
const AI: u32 = 0x4f55d0;
const CLOCK: u32 = 0x510c54;
const ACTORS: u32 = 0x4f55f0;
const SQUADS: u32 = 0x51e9d8;
const GROUPS: u32 = 0x51e9dc;
const BSP: u32 = 0x4686c4;
const SQUAD: u32 = 0x98;
const ACTOR: u32 = 0x888;
const WALK: u32 = 0x10000;

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}
fn sp(c: &CpuAbi, offset: u32) -> u32 {
    at(c.esp, offset)
}
fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    at(a, b)
}
fn offset(c: &mut CpuAbi, handle: u32, stride: u32) -> u32 {
    imul(c, handle & 0xffff, stride)
}
fn short(m: &Guest, addr: u32) -> Result<u32, GuestFault> {
    Ok(word(m, addr)? as i16 as u32)
}
fn flags8(c: &mut CpuAbi, v: u8) -> bool {
    test(c, v as i8 as u32)
}
fn low(c: &mut CpuAbi, v: u8) -> bool {
    byte(&mut c.eax, v);
    flags8(c, v)
}

fn word(m: &Guest, at: u32) -> Result<u32, GuestFault> {
    Ok(u16::from_le_bytes(m.read(at)?) as u32)
}
fn set_word(m: &mut Guest, at: u32, value: u32) -> Result<(), GuestFault> {
    m.write(at, (value as u16).to_le_bytes())
}
fn byte(r: &mut u32, v: u8) {
    *r = (*r & !0xff) | v as u32;
}
fn half(r: &mut u32, v: u32) {
    *r = (*r & !0xffff) | (v & 0xffff);
}
fn test(c: &mut CpuAbi, v: u32) -> bool {
    logic_flags(c, v);
    v != 0
}
fn test_al(c: &mut CpuAbi) -> bool {
    test(c, c.eax as i8 as u32)
}
fn equal(c: &mut CpuAbi, a: u32, b: u32) -> bool {
    sub_flags(c, a, b, 32);
    a == b
}
fn inc(c: &mut CpuAbi, v: u32) -> u32 {
    inc_flags(c, v);
    v.wrapping_add(1)
}

fn reserve(c: &mut CpuAbi, n: u32) {
    sub_flags(c, c.esp, n, 32);
    c.esp = c.esp.wrapping_sub(n);
}
fn release(c: &mut CpuAbi, n: u32) {
    add_flags(c, c.esp, n);
    c.esp = c.esp.wrapping_add(n);
}
fn restore_saved(c: &mut CpuAbi, m: &Guest) -> Result<(), GuestFault> {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    Ok(())
}
