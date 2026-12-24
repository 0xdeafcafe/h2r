//! Game setup, saved-state I/O, and match results. Guest calls resume
//! through the dispatcher, with scratch records and in-flight score
//! changes held in guest memory. See docs/recompiler/emit/lift-pruning.md.
use crate::callback_abi::{fnv64, imul, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

mod apply;
mod delta;
mod game;
mod initialize;
mod options;
mod results;
mod storage;
#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:match_state_methods";
pub(crate) const NAME: &str = "Match state method";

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
    site(0x123b00, 47, 0xc3a1_0762_b0c4_30d4, storage::reset_mapping, &[0x123b15, 0x123b2b]),
    site(0x123bf0, 38, 0xc43b_2b8c_585e_b1be, storage::dispose, &[0x123c06]),
    site(0x123d20, 20, 0x0380_b6fd_cb2e_909a, storage::new_bsp, &[]),
    site(0x124190, 23, 0xded1_ac24_7cb5_440f, storage::terminated, &[0x1241a3]),
    site(0x124360, 20, 0x2dc9_e7ca_1c88_9740, storage::read_header, &[0x124373]),
    site(0x124490, 144, 0x3f96_8b22_3435_dff0, storage::file_reference, &[0x1244da, 0x124504, 0x124510]),
    site(0x124620, 21, 0x84ac_3951_8159_8a91, storage::revert_time, &[]),
    site(0x124640, 189, 0x3d1c_0d60_e8aa_a2a3, storage::read_core, &[0x124656, 0x124666, 0x12468d, 0x1246a2, 0x1246bf, 0x1246c6, 0x1246d3, 0x1246dc, 0x1246e3]),
    site(0x124750, 18, 0x8b20_ba35_15ad_8b22, storage::restore_allocator, &[]),
    site(0x124770, 21, 0xf70d_85e3_c2d6_2a6a, storage::make_valid, &[0x124783]),
    site(0x124790, 97, 0xdf18_8fb3_eeaf_066c, storage::blocking, &[0x1247b1, 0x1247ca, 0x1247cf]),
    site(0x124800, 63, 0x366d_b859_0659_d707, storage::blocking, &[0x124815, 0x12482c, 0x124831]),
    site(0x124840, 109, 0x58e5_75d6_a20c_8498, storage::blocking, &[0x12486c, 0x124886, 0x12488b]),
    site(0x137dd0, 107, 0x5569_a69a_2cab_0ef1, game::map_options, &[0x137e0a]),
    site(0x137e40, 139, 0x887f_f0f3_27d4_17bb, game::create_players, &[0x137e6a, 0x137e84, 0x137e9a, 0x137ec4]),
    site(0x1384a0, 339, 0xdebe_11e0_c1d7_297d, options::matches, &[0x1384b5]),
    site(0x138600, 58, 0x12cd_36bc_01e7_f1f8, options::compare_controller, &[]),
    site(0x138640, 448, 0x1241_110a_6514_d082, options::setup, &[0x138731, 0x1387b4, 0x1386b0]),
    site(0x138800, 25, 0x80d0_22ff_9616_1f0a, game::in_progress, &[]),
    site(0x138820, 30, 0xfa5c_20a7_e917_d23e, game::cooperative, &[]),
    site(0x138840, 25, 0x17cd_ac41_a501_7027, game::networked, &[]),
    site(0x138860, 28, 0x25fa_7f0a_683c_8b54, game::authority, &[]),
    site(0x138880, 19, 0xc0ac_3a6e_4b48_7bd2, game::authority, &[]),
    site(0x1388e0, 114, 0x9425_deea_5e0b_9cf1, game::won, &[0x138923, 0x13893e]),
    site(0x138a10, 34, 0x254c_2d84_c8f2_c25c, game::finished, &[]),
    site(0x138a40, 109, 0x1a31_654d_5852_fb3c, game::camera, &[0x138a7b]),
    site(0x138f10, 135, 0xa16c_d44a_9f0e_1bcc, game::launch_script, &[0x138f26, 0x138f3a, 0x138f51, 0x138f67, 0x138f7b, 0x138f86, 0x138f8c]),
    site(0x138fa0, 130, 0x4100_e1b6_95c3_c65b, game::ragdoll, &[0x138fc7, 0x138fda]),
    site(0x139030, 83, 0x31b1_28d9_90bb_1841, game::date, &[0x139051]),
    site(0x139090, 160, 0x213a_d5d2_7318_7e31, game::holiday, &[0x1390a0]),
    site(0x195a40, 1100, 0x7963_695f_e0bb_0318, initialize::start, &[0x195a5d, 0x195ab4, 0x195b19, 0x195bad, 0x195bc0, 0x195ce7, 0x195d55, 0x195dc1, 0x195dcf, 0x195e12, 0x195e20, 0x195e82, 0x195e87, 0x195bc3, 0x195e47]),
    site(0x195e90, 60, 0x8bd5_a37a_3b6e_4da9, results::dispose, &[]),
    site(0x196390, 148, 0x0fc4_0256_8401_3527, results::finalize, &[0x1963ae, 0x1963c6, 0x1963de, 0x1963ed, 0x19641f]),
    site(0x196430, 64, 0x48f0_c1d7_9621_6d34, results::finished, &[0x19643b, 0x19644b, 0x196467, 0x19646e]),
    site(0x196b00, 111, 0x3957_d4d4_dbcd_ebed, results::standing, &[]),
    site(0x196e60, 133, 0x165b_14e7_61a3_66c2, results::damage, &[]),
    site(0x197160, 168, 0x2e24_9974_c72d_ac14, results::kill, &[0x1971be, 0x1971d4, 0x1971e4, 0x1971f6, 0x197202]),
    site(0x197360, 134, 0xab59_8e16_4a90_cf1c, delta::snapshot, &[]),
    site(0x1973f0, 130, 0xdf79_3b12_86d6_cc47, delta::restore, &[]),
    site(0x197480, 263, 0xc9fd_4d87_d162_6cdd, delta::encode, &[0x19754b, 0x19755c]),
    site(0x1984e0, 89, 0xf331_4522_e535_fdea, delta::stats, &[0x1984f6]),
    site(0x198540, 927, 0x6d2d_0b10_dfd6_bad5, delta::calculate, &[0x19875e, 0x198775, 0x1987a6, 0x198825, 0x198867]),
    site(0x1988e0, 1839, 0xfc17_cd34_e9a7_b343, apply::update, &[]),
    site(0x199010, 68, 0xaa2b_e98b_7101_bef6, results::compare, &[]),
    site(0x199060, 68, 0xa41c_6ac9_cfdc_bda4, results::compare, &[]),
    site(0x1990b0, 311, 0x691d_f4e2_e1d6_3700, results::sorted, &[0x199158, 0x1991d2]),
    site(0x1994a0, 33, 0x2cdd_5c67_7457_619d, results::host, &[]),
];
pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [
        0x073b10, 0x073ca0, 0x075d30, 0x083510, 0x083b80, 0x0b3e90, 0x0b66c0, 0x0b66f0, 0x11bed0,
        0x124490, 0x124840, 0x125d60, 0x12b980, 0x12d520, 0x136970, 0x137320, 0x1373c0, 0x1389c0,
        0x139030, 0x13de30, 0x140440, 0x14bc00, 0x14c630, 0x14c880, 0x18e960, 0x19043f, 0x192e60,
        0x195720, 0x196390, 0x196470, 0x196780, 0x196ef0, 0x197120, 0x1984e0, 0x1991f0, 0x199250,
        0x199290, 0x1994a0, 0x1994d0, 0x19d650, 0x19f240, 0x1e73b0, 0x209c80, 0x209f00, 0x2150f0,
        0x2174b0, 0x217520, 0x232d77, 0x2d15da, 0x2d1d3e, 0x2d1d66, 0x2d1f3a, 0x2d2084, 0x2d2241,
        0x3207ed, 0x321460, 0x321940, 0x321aae, 0x321b42, 0x321b55, 0x321b9f, 0x321c71, 0x33198b,
    ]
    .into_iter()
}
pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let s = SITES
            .iter()
            .find(|s| s.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown match state entry {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && s.resumes.iter().all(|&pc| !dispatch.resume_claimed(pc)),
            "duplicate match state entry or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, s.len)?) == s.hash,
            "unexpected match state body at {entry:#x}"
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
const CLOCK: u32 = 0x510c54;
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

const RESULTS: u32 = 0x510cb0;
const RESULT_PLAYERS: u32 = 0x511034;
const RESULT_TEAMS: u32 = 0x511a74;
const RESULT_STATS: u32 = 0x511bf4;
const MACHINES: u32 = 0x51e8d4;

fn step(c: &CpuAbi, n: u32) -> u32 {
    if c.eflags & 0x400 == 0 {
        n
    } else {
        n.wrapping_neg()
    }
}
fn copy(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    let stride = step(c, 4);
    while c.ecx != 0 {
        let v = m.u32(c.esi)?;
        m.set_u32(c.edi, v)?;
        c.esi = at(c.esi, stride);
        c.edi = at(c.edi, stride);
        c.ecx -= 1;
    }
    Ok(())
}
fn fill(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    let stride = step(c, 4);
    while c.ecx != 0 {
        m.set_u32(c.edi, c.eax)?;
        c.edi = at(c.edi, stride);
        c.ecx -= 1;
    }
    Ok(())
}
fn same(c: &mut CpuAbi, m: &Guest, width: u32) -> Result<bool, GuestFault> {
    let stride = step(c, width);
    while c.ecx != 0 {
        let read = |a| match width {
            1 => Ok(m.u8(a)? as u32),
            2 => word(m, a),
            _ => m.u32(a),
        };
        let (left, right) = (read(c.esi)?, read(c.edi)?);
        sub_flags(c, left, right, 8 * width);
        c.esi = at(c.esi, stride);
        c.edi = at(c.edi, stride);
        c.ecx -= 1;
        if left != right {
            return Ok(false);
        }
    }
    Ok(true)
}
fn load_al(c: &mut CpuAbi, m: &Guest, addr: u32) -> Result<bool, GuestFault> {
    byte(&mut c.eax, m.u8(addr)?);
    Ok(test_al(c))
}
