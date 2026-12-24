//! Game engine scores, standings, rule events and status strings.
//! Calls preserve the live iterator and score accumulators across resumes.
//! See docs/recompiler/emit/lift-pruning.md.
use crate::callback_abi::{fnv64, imul, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

mod events;
mod player;
mod results;
mod standing;
#[cfg(test)]
mod tests;
mod text;

pub(crate) const FEATURE: &str = "host:game_engine_rules_methods";
pub(crate) const NAME: &str = "Game engine rules method";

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
    site(0x159050, 213, 0x90e1_86f1_0177_10dd, text::place_string, &[0x15911e]),
    site(0x159130, 53, 0xa0fc_0480_8a7d_3d51, text::score_string, &[0x159153, 0x159160]),
    site(0x159460, 358, 0xb26e_5b3c_ce0a_85d6, results::winning_status, &[0x1594be, 0x1594d4, 0x1594dd, 0x159541, 0x15958f]),
    site(0x15b330, 100, 0x7106_4abd_5a9d_307a, results::choose_winner, &[0x15b341]),
    site(0x15b3a0, 682, 0xa759_139f_f5f7_1612, results::end_round, &[0x15b3ff, 0x15b419, 0x15b4aa, 0x15b504, 0x15b53f, 0x15b54e, 0x15b55b, 0x15b560, 0x15b61c, 0x15b635]),
    site(0x15b650, 359, 0xfc30_7cfc_5a9a_6850, results::team_score, &[0x15b6c2, 0x15b722, 0x15b748, 0x15b78c, 0x15b7ad]),
    site(0x15c6f0, 796, 0x40ea_e2bc_9772_1df7, standing::update, &[0x15c732, 0x15c7d9, 0x15c7ea, 0x15c811, 0x15c822, 0x15c83b, 0x15c8aa, 0x15c8bf, 0x15c8ef, 0x15c991, 0x15c9a2, 0x15c9be, 0x15c9e2, 0x15c9fa, 0x15c740, 0x15c8f5]),
    site(0x15cbf0, 171, 0x6e34_865e_03e2_77bf, events::damaged, &[0x15cc6f, 0x15cc96]),
    site(0x15cd90, 223, 0x332f_e287_eac8_d4e7, events::shot_hit, &[0x15ce24, 0x15ce45, 0x15ce5d, 0x15ce33]),
    site(0x15d920, 513, 0x9655_a1f7_efc6_6e7e, player::force_even, &[0x15d9be, 0x15d9df, 0x15d9ea, 0x15da12, 0x15da27, 0x15da86, 0x15dab9, 0x15daf5]),
    site(0x15e4d0, 81, 0xb4c5_d914_0db6_b8ac, events::delete_weapons, &[0x15e50f, 0x15e515, 0x15e4f0]),
    site(0x15e730, 110, 0x1254_54af_be52_8e28, events::object_list, &[0x15e736, 0x15e77a]),
    site(0x15e7a0, 71, 0xf611_d2c8_b37b_2438, events::deleted_object, &[0x15e7e3]),
    site(0x15e7f0, 238, 0x6bbb_59d6_fb00_0adc, events::entered_vehicle, &[0x15e8b5, 0x15e8bc, 0x15e8d7]),
    site(0x15e8e0, 130, 0xc387_2821_ae8f_e8cd, events::nearby_item, &[0x15e94b]),
    site(0x15ea50, 35, 0xd4d8_27c0_ffbc_ef49, events::nav_points, &[0x15ea72]),
    site(0x15ea80, 105, 0x94e9_b3bb_acce_714c, text::parse_character, &[0x15ea9d, 0x15eace, 0x15eadd]),
    site(0x15eb80, 74, 0x573b_4f8b_9ef9_2c66, events::weapon_index, &[0x15ebb8]),
    site(0x15ee30, 556, 0x7c11_4f68_f600_ea9d, player::state, &[0x15ee5c, 0x15ee8f, 0x15ef0a, 0x15f010]),
    site(0x15fef0, 87, 0x7c0c_fb0d_58b6_061b, events::motion_sensor, &[]),
    site(0x15ff50, 36, 0x319e_8bdb_8a9f_ad07, events::test_trait, &[]),
    site(0x161be0, 165, 0x63d7_d09c_3947_6667, text::time_string, &[0x161c28, 0x161c38, 0x161c56, 0x161c77]),
    site(0x161ef0, 57, 0x2048_e252_acb1_aa4a, text::universal_string, &[]),
    site(0x162b10, 82, 0xcd03_f525_23c2_7423, events::bomb, &[]),
    site(0x162b70, 32, 0x6501_fcb8_557e_06f9, events::arming, &[0x162b87]),
    site(0x1630e0, 36, 0xc667_bb4d_1e96_3539, text::print, &[0x1630f5]),
    site(0x163110, 33, 0x8f9a_1ca0_8e90_6dbe, text::print, &[0x163122]),
];
pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [
        0x0b58c0, 0x0b8540, 0x1389c0, 0x13fb70, 0x1587f0, 0x158e90, 0x158eb0, 0x158f50, 0x159460,
        0x15b3a0, 0x15b980, 0x15d770, 0x15db30, 0x15e130, 0x161be0, 0x161e10, 0x161e60, 0x162030,
        0x1628f0, 0x1630e0, 0x16bae0, 0x1967d0, 0x1968b0, 0x196ab0, 0x196b00, 0x196e60, 0x196ef0,
        0x1970a0, 0x19eb90, 0x19ebe0, 0x19f240, 0x1a0180, 0x1ded60, 0x1dedb0, 0x1e9ce0, 0x1e9df0,
        0x23f260, 0x23f360, 0x23f3e0, 0x242140, 0x321ef9,
    ]
    .into_iter()
}
pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let s = SITES
            .iter()
            .find(|s| s.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown game engine rules entry {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && s.resumes.iter().all(|&pc| !dispatch.resume_claimed(pc)),
            "duplicate game engine rules entry or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, s.len)?) == s.hash,
            "unexpected game engine rules body at {entry:#x}"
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

const ENGINE: u32 = 0x4e9ae8;
const ENGINES: u32 = 0x55e4d0;
const OPTIONS: u32 = 0x4e6948;
const PLAYERS: u32 = 0x4e8c24;
const PLAYER_SIZE: u32 = 0x21c;
const CLOCK: u32 = 0x510c54;
const GLOBALS: u32 = 0x4e034c;
const TAGS: u32 = 0x4e3b44;
const NEXT_PLAYER: u32 = 0x19f240;
const NONE: u32 = u32::MAX;

fn engine(m: &Guest, index: u32) -> Result<u32, GuestFault> {
    m.u32(ENGINES.wrapping_add(index.wrapping_mul(4)))
}

fn mode(m: &Guest, state: u32) -> Result<u32, GuestFault> {
    m.u32(state.wrapping_add(0xc14))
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
fn dec(c: &mut CpuAbi, v: u32) -> u32 {
    let (carry, defined) = (c.eflags & 1, c.eflags_defined & 1);
    sub_flags(c, v, 1, 32);
    c.eflags = (c.eflags & !1) | carry;
    c.eflags_defined = (c.eflags_defined & !1) | defined;
    v.wrapping_sub(1)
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

/// All three words are visible to the iterator, including the two
/// independent sentinels for the handle and the absolute slot.
fn player_iterator(m: &mut Guest, at: u32, pool: u32) -> Result<(), GuestFault> {
    m.set_u32(at.wrapping_add(4), pool)?;
    m.set_u32(at.wrapping_add(12), NONE)?;
    m.set_u32(at.wrapping_add(8), NONE)
}

fn at(base: u32, off: u32) -> u32 {
    base.wrapping_add(off)
}
fn sp(c: &CpuAbi, off: u32) -> u32 {
    at(c.esp, off)
}
fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    at(a, b)
}
fn sub(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(c, a, b, 32);
    a.wrapping_sub(b)
}
fn short(m: &Guest, a: u32) -> Result<u32, GuestFault> {
    Ok(word(m, a)? as i16 as u32)
}

fn shl(c: &mut CpuAbi, value: u32, n: u32) -> u32 {
    let count = n & 31;
    if count == 0 {
        return value;
    }
    let shifted = value << count;
    logic_flags(c, shifted);
    let carry = (value >> (32 - count)) & 1;
    c.eflags |= carry;
    if count == 1 {
        c.eflags |= ((shifted >> 31) ^ carry) << 11
    } else {
        c.eflags_defined &= !0x800
    }
    shifted
}
fn cmp8(c: &mut CpuAbi, v: u8, rhs: u8) -> bool {
    sub_flags(c, v.into(), rhs.into(), 8);
    v == rhs
}
fn cmp16(c: &mut CpuAbi, v: u32, rhs: u32) -> bool {
    sub_flags(c, v & 0xffff, rhs & 0xffff, 16);
    v as u16 == rhs as u16
}
fn mask_slot(c: &mut CpuAbi, v: u32) -> u32 {
    let slot = v & 0xffff;
    logic_flags(c, slot);
    slot
}
fn bit(c: &mut CpuAbi, n: u32) -> u32 {
    shl(c, 1, n)
}
fn select_engine(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    c.ecx = m.u32(ENGINE)?;
    c.edx = mode(m, c.ecx)?;
    c.ecx = engine(m, c.edx)?;
    Ok(test(c, c.ecx))
}
