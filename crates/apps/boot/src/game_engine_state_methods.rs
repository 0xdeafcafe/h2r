//! Match lifecycle, team assignment, player state and round completion.
//! Each guest call returns to the instruction following it. This keeps
//! player iterators, rule hooks and the selected engine's virtual methods
//! live across a suspension. See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, imul, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

mod map;
mod players;
mod round;
#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:game_engine_state_methods";
pub(crate) const NAME: &str = "Game engine state method";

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
    site(0x1574c0, 428, 0x98e6_d6b0_b8d0_22dd, map::new_map, &[0x157598, 0x15759d, 0x1575a2, 0x1575ad, 0x1575bf, 0x1575d3, 0x1575d8]),
    site(0x157670, 286, 0xe70b_15c6_188b_e9ce, map::team_mapping, &[0x15768b, 0x157728]),
    site(0x157970, 126, 0xe55b_674f_4baf_0df1, map::designators, &[0x1579be]),
    site(0x1579f0, 79, 0x3748_9991_e38c_d741, map::build_teams, &[0x157a30, 0x157a35]),
    site(0x157a40, 55, 0xcdb6_bad0_1c9e_b0a8, map::available_teams, &[]),
    site(0x157bb0, 43, 0xe19a_d7de_fe10_f556, map::dispose_map, &[0x157bcb]),
    site(0x157ed0, 294, 0xa70e_2d52_39a8_986e, players::rejoin, &[0x157f1c, 0x157f2f, 0x157f8f, 0x157f98, 0x157f9d]),
    site(0x158090, 161, 0xc0de_943d_7f8f_d7fa, players::prepare_team_change, &[0x158109, 0x158119]),
    site(0x1582d0, 254, 0x5c97_ade6_fcb4_031c, players::changed_team, &[0x158321, 0x158334, 0x158345, 0x1583bd, 0x1583c6]),
    site(0x158a50, 83, 0x0017_e0f9_8adc_7817, round::player_is_playing, &[0x158a99]),
    site(0x158ab0, 332, 0x6a92_1847_7ce9_3e20, round::ever_active, &[]),
    site(0x158c00, 288, 0xa51d_1e21_88b9_051f, round::living_or_connecting, &[0x158cee]),
    site(0x158d20, 255, 0x629a_bb4b_89e4_8fa8, round::should_end, &[0x158d55, 0x158d6c, 0x158db0]),
    site(0x158e20, 97, 0x9d8f_272d_f637_4f9d, round::build_lighting, &[0x158e44, 0x158e5a]),
    site(0x158e90, 31, 0x6022_3f7c_7583_2dec, round::team_place, &[0x158ea9]),
    site(0x158eb0, 146, 0x95b1_a4bd_f632_160a, round::teams_tied, &[0x158f23]),
    site(0x158f50, 146, 0x2538_dbd7_08a2_6dfd, round::players_tied, &[0x158f7e, 0x158fac, 0x158fbe]),
    site(0x158ff0, 92, 0xf8e9_2ae7_19f5_db10, players::has_passengers, &[0x159038]),
    site(0x15ba20, 108, 0x1662_8953_4413_a9cc, round::test_end, &[0x15ba74, 0x15ba87]),
    site(0x15cba0, 74, 0xb8dd_7bc3_1eb1_d3e3, map::client_state, &[0x15cbc4]),
    site(0x15d6c0, 169, 0x60ac_0583_a3a4_5949, players::inherit_respawn, &[0x15d6fd, 0x15d738, 0x15d755]),
    site(0x15db80, 179, 0x20ff_e7a7_f7a1_b73d, players::team_out_of_lives, &[0x15dbe2, 0x15dc17]),
    site(0x15dea0, 24, 0x8c74_68cc_761d_4506, map::running, &[]),
    site(0x15e020, 33, 0xb607_709d_8350_f286, map::enemies, &[]),
    site(0x15ebd0, 258, 0x7692_1c67_163d_0e62, players::update_states, &[0x15ec1d]),
    site(0x15ed60, 201, 0x0f66_91c4_c2db_8c2e, players::sitting_out, &[0x15ed93, 0x15edb1, 0x15edbc, 0x15ee14, 0x15ee1d]),
    site(0x162030, 34, 0x95aa_9ebe_2e88_3d30, map::statborg, &[]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// Direct calls and tails. Virtual calls use the live engine vtable.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [
        0x0a7c50,
        0x0b58c0,
        0x0c8f60,
        0x0dbfb0,
        0x14cad0,
        0x1523c0,
        0x157670,
        0x157790,
        0x157970,
        0x1579f0,
        0x157a80,
        0x158140,
        0x158a50,
        0x158ab0,
        0x158c00,
        0x158d20,
        0x159e20,
        0x15ace0,
        0x15b3a0,
        0x15d770,
        0x15d920,
        0x15db30,
        0x15eaf0,
        0x15ee30,
        0x196470,
        0x19cad0,
        0x19eb30,
        NEXT_PLAYER,
        0x1e9c90,
        0x23aea0,
        0x23f0a0,
        0x23f260,
        0x23f360,
    ]
    .into_iter()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let s = SITES
            .iter()
            .find(|s| s.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown game engine state entry {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && s.resumes.iter().all(|&pc| !dispatch.resume_claimed(pc)),
            "duplicate game engine state entry or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, s.len)?) == s.hash,
            "unexpected game engine state body at {entry:#x}"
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
const USERS: u32 = 0x4e8c20;
const PLAYERS: u32 = 0x4e8c24;
const PLAYER_SIZE: u32 = 0x21c;
const CLOCK: u32 = 0x510c54;
const GLOBALS: u32 = 0x4e034c;
const TAGS: u32 = 0x4e3b44;
const USER_STATES: u32 = 0x4e9b08;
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
