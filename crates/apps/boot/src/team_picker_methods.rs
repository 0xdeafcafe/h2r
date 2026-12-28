//! The team picker and the life cycle's lobby state as native Rust. The
//! picker deals squads into teams by skill and trades them to even the teams
//! out; the life cycle answers which session the game is in and leaves it.
//! Registers, flags, the stack and memory are left as the original leaves
//! them; the sessions, matchmaking and stack probe stay lifted.
//! See docs/recompiler/emit/lift-pruning.md.
//!
//! A player is `{skill, index}`; a squad (0x90 bytes) is `{bool clan, player,
//! count, skill, players[16]}`; a team (0x998) is `{squads, clans, squad[16],
//! combined squad}`; the teams are `{count, team[4]}`.

use crate::callback_abi::{fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

mod session_state;
use session_state::SessionState;

pub(crate) const FEATURE: &str = "host:team-picker-methods";
pub(crate) const NAME: &str = "Team picker and lobby state";

/// The life cycle's session globals.
const INITIALIZED: u32 = 0x52_7330;
const STATE: u32 = 0x52_7334;
const SESSIONS: u32 = 0x52_7338;
const SQUAD: u32 = 0x52_7364;
const GROUP: u32 = 0x52_736c;
const LEAVING: u32 = 0x52_737c;

// What the callees are.
const CONSTRUCT_ARRAY: u32 = 0x02_0670;
const LEAVE: u32 = 0x05_a400;
const DISCONNECT: u32 = 0x05_a520;
const ABORT_MATCHMAKING: u32 = 0x05_a6e0;
const FORFEIT: u32 = 0x05_98f0;
const CHKSTK: u32 = 0x32_0560;

/// Each retained direct callee with the bytes of arguments it pops.
const CALLEES: [(u32, u32); 13] = [
    (CONSTRUCT_ARRAY, 0x10),
    (LEAVE, 4),
    (DISCONNECT, 0),
    (ABORT_MATCHMAKING, 0),
    (FORFEIT, 0),
    (0x05_b1e0, 0),
    (0x05_b570, 0),
    (0x06_41f0, 0),
    (0x06_f200, 0xc),
    (0x06_f3a0, 0xc),
    (0x07_0570, 0),
    (0x19_2e60, 0),
    (0x19_3470, 0),
];
/// The stack probe, and a callee reached only by a tail jump.
const OTHERS: [(u32, u32); 2] = [(0x07_05f0, 0xc), (CHKSTK, 0)];

type Step = Result<TransferAbi, GuestFault>;
/// One body, entered at its entry or at one of its resumes.
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Step;

struct Site {
    entry: u32,
    /// The bytes hashed and their FNV-1a, so only the retail bytes bind.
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

// In address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x05_8d20, 38, 0x0e405f0d5d41a4a2, is_host, &[]),
    site(0x05_8d50, 31, 0x00a27798d2c97e00, is_leader, &[]),
    site(0x05_8d70, 22, 0x4a12c59d3e66a279, established, &[]),
    site(0x05_8d90, 64, 0x8c06a3e554d68e89, leaving_session, &[]),
    site(0x05_9200, 45, 0x610302333b399b84, join_online_friend, &[0x05_922a]),
    site(0x05_9230, 43, 0x58d271921e6ef84a, join_game, &[0x05_9257]),
    site(0x05_9260, 24, 0xaad4fc04aac6a9f8, join_in_progress, &[]),
    site(0x05_9280, 79, 0x8c00bc67737bb62d, join_abort, &[]),
    site(0x05_92d0, 18, 0x9e41b98a91aa3ecd, get_state, &[]),
    site(0x05_92f0, 51, 0xfb9093556ebba218, squad_is_leader, &[]),
    site(0x05_9330, 43, 0x752126807b2089b0, squad_exists, &[0x05_9351]),
    site(0x05_9360, 56, 0x92bfa43246707cfe, leave_squad, &[0x05_9377, 0x05_9386]),
    site(0x05_93a0, 56, 0x8a635c0aaf3a6df6, leave_group, &[0x05_93b7, 0x05_93c6]),
    site(0x05_93e0, 132, 0x563382a9538ded05, end, &[0x05_93fa, 0x05_9401, 0x05_9416, 0x05_941d, 0x05_944a, 0x05_945a]),
    site(0x05_9470, 35, 0xfd86af4f3a5c2944, squad_is_offline, &[]),
    site(0x05_94a0, 76, 0x9e8456be8bcc984a, gathering_player_info, &[0x05_94d7]),
    site(0x05_94f0, 16, 0x346e727d3211e094, matchmaking_result, &[]),
    site(0x05_9500, 46, 0xabb2af037e015df4, matchmaking_result_for_display, &[]),
    site(0x05_9530, 54, 0x01b40bf801892e1a, clear_matchmaking_result, &[]),
    site(0x05_9570, 32, 0x5e81951612277834, matchmaking_progress, &[]),
    site(0x05_9590, 71, 0x1594489d993ca9bb, matchmaking_countdown, &[]),
    site(0x05_95e0, 44, 0xb6f87aa963da662b, abort_matchmaking, &[]),
    site(0x05_9610, 88, 0x518eb450bd7eed62, set_pre_game_state, &[0x05_9659]),
    site(0x05_9670, 39, 0x2df2d7c918f8bea0, in_squad_session, &[]),
    site(0x05_96a0, 39, 0x4aceec5fb1b35638, in_group_session, &[]),
    site(0x05_96d0, 165, 0x07aa83d39b453d59, interactive_session, &[0x05_9701, 0x05_970c, 0x05_9715, 0x05_9723, 0x05_972c, 0x05_9739, 0x05_9756]),
    site(0x05_9780, 77, 0x8eded02a38e589c5, in_game_session, &[]),
    site(0x05_97d0, 101, 0x8c4d6656f63ed6aa, in_session, &[]),
    site(0x05_9840, 66, 0x9fdaee156b676991, in_advertisable_session, &[]),
    site(0x09_1530, 16, 0x5e099a7cd53f6b7c, player_new, &[]),
    site(0x09_1540, 53, 0xd30e06c72f87aa39, squad_new, &[]),
    site(0x09_1580, 71, 0x5d95b6f9c8d5f67d, squad_add_player, &[]),
    site(0x09_15d0, 77, 0xf361cd2b25825668, squad_remove_player, &[0x09_15e0]),
    site(0x09_1620, 109, 0x4a4616845747ddd0, team_new, &[0x09_1644, 0x09_1669]),
    site(0x09_1690, 72, 0x433aafc1a1562dc7, team_add_squad, &[0x09_16c3]),
    site(0x09_16e0, 120, 0xab9431baaa86ac79, team_remove_squad, &[0x09_16f0, 0x09_1743]),
    site(0x09_1760, 84, 0x0b5f0aa36a7fb3fc, remove_biggest_squad, &[0x09_17ad]),
    site(0x09_17c0, 55, 0xc72f9f5cfdfe447a, set_empty_teams, &[]),
    site(0x09_1800, 85, 0x3def0a2a26f07720, skill_imbalance, &[]),
    site(0x09_1860, 85, 0x581002eee880dacc, player_imbalance, &[]),
    site(0x09_18c0, 212, 0x84fa8b6dab5e83aa, pairwise_skill_imbalance, &[]),
    site(0x09_19a0, 92, 0x0b7c4e4913e95848, smallest_team, &[]),
    site(0x09_1a00, 46, 0xfcc74f10038d274b, greedy_picker_new, &[0x09_1a16]),
    site(0x09_1a30, 244, 0x6b7253d37ea7bd55, greedy_pick_teams, &[0x09_1a5c, 0x09_1abd, 0x09_1ac2, 0x09_1ad9]),
    site(0x09_1b30, 81, 0x8229f75a906688e9, improver_new, &[0x09_1b46, 0x09_1b66]),
    site(0x09_1b90, 54, 0x62c936fa66c3e385, improve_teams, &[0x09_1bab, 0x09_1bb9]),
    site(0x09_1bd0, 512, 0x97b7319cf8995ebf, trade_squads, &[0x09_1be0, 0x09_1cb6, 0x09_1cca, 0x09_1cd6, 0x09_1ce2, 0x09_1d00, 0x09_1d0b, 0x09_1d1c, 0x09_1d25, 0x09_1d2e, 0x09_1d39, 0x09_1d47, 0x09_1d54]),
    site(0x09_1dd0, 93, 0xf298659d91fbee38, improve, &[0x09_1dfa]),
    site(0x09_1e30, 195, 0x77f13e575580f7d3, can_pick_teams, &[0x09_1e8c]),
    site(0x09_1f00, 190, 0x12c7e1ea64542c30, can_add_squad, &[0x09_1f99]),
    site(0x09_1fc0, 603, 0x2d59c34341ef7d08, pick_teams, &[0x09_1fca, 0x09_1ff2, 0x09_2057, 0x09_2070, 0x09_216f, 0x09_2192, 0x09_21a2, 0x09_21bb]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The direct callees the lift must keep. Calls among these bodies reach
/// their own overrides, and the session's virtual methods take their targets
/// from guest memory.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES.iter().chain(&OTHERS).map(|&(target, _)| target)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown team picker method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate team picker method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected team picker method at {entry:#x}"
        );
        let run = site.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            run(entry, cpu, &mut ctx.memory())
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                run(pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

// Instructions.

fn logic(cpu: &mut CpuAbi, v: u32) -> u32 {
    logic_flags(cpu, v);
    v
}

/// The flags of an 8-bit `test`, `and` or `xor` result.
fn logic8(cpu: &mut CpuAbi, v: u8) {
    logic_flags(cpu, v as i8 as u32);
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn sub(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(cpu, a, b, 32);
    a.wrapping_sub(b)
}

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

/// `inc` and `dec` leave CF as it was.
fn keeping_carry(cpu: &mut CpuAbi, op: impl FnOnce(&mut CpuAbi)) {
    let (carry, defined) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    op(cpu);
    cpu.eflags = cpu.eflags & !1 | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | defined;
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    keeping_carry(cpu, |c| add_flags(c, a, 1));
    a.wrapping_add(1)
}

fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    keeping_carry(cpu, |c| sub_flags(c, a, 1, 32));
    a.wrapping_sub(1)
}

/// The flags of a shift by a nonzero `count`: OF is defined only for one, AF
/// never.
fn shifted(cpu: &mut CpuAbi, result: u32, count: u32, carry: u32, overflow: u32) -> u32 {
    logic_flags(cpu, result);
    cpu.eflags |= carry;
    if count == 1 {
        cpu.eflags |= overflow << 11;
    } else {
        cpu.eflags_defined &= !(1 << 11);
    }
    result
}

fn shl(cpu: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return a;
    }
    let (result, carry) = (a << count, (a >> (32 - count)) & 1);
    shifted(cpu, result, count, carry, (result >> 31) ^ carry)
}

fn set_low(register: &mut u32, byte: u8) {
    *register = *register & !0xff | u32::from(byte);
}

/// `esp + offset`.
fn at(cpu: &CpuAbi, offset: u32) -> u32 {
    cpu.esp.wrapping_add(offset)
}

/// `mov r32, [esp + offset]`.
fn get(cpu: &CpuAbi, mem: &Guest, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(at(cpu, offset))
}

/// `mov [esp + offset], r32`.
fn put(cpu: &CpuAbi, mem: &mut Guest, offset: u32, value: u32) -> Result<(), GuestFault> {
    mem.set_u32(at(cpu, offset), value)
}

/// `mov [esp + offset], r8`.
fn put8(cpu: &CpuAbi, mem: &mut Guest, offset: u32, value: u32) -> Result<(), GuestFault> {
    mem.set_u8(at(cpu, offset), value as u8)
}

/// `add esp, bytes`.
fn release(cpu: &mut CpuAbi, bytes: u32) {
    cpu.esp = add(cpu, cpu.esp, bytes);
}

/// `sub esp, bytes`.
fn reserve(cpu: &mut CpuAbi, bytes: u32) {
    cpu.esp = sub(cpu, cpu.esp, bytes);
}

/// `add esp, frame; ret bytes`.
fn leave(cpu: &mut CpuAbi, mem: &Guest, frame: u32, bytes: u32) -> Step {
    release(cpu, frame);
    mem.ret(cpu, bytes)
}

/// STOSD and MOVSD advance only after a completed element.
fn dword_step(cpu: &CpuAbi) -> u32 {
    if cpu.eflags & 0x400 == 0 {
        4
    } else {
        4u32.wrapping_neg()
    }
}

fn fill(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step = dword_step(cpu);
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

fn copy(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step = dword_step(cpu);
    while cpu.ecx != 0 {
        let value = mem.u32(cpu.esi)?;
        mem.set_u32(cpu.edi, value)?;
        cpu.esi = cpu.esi.wrapping_add(step);
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

/// `imul r32, r/m32`: CF and OF say the product was cut; the rest are left
/// undefined.
fn imul(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let product = i64::from(a as i32) * i64::from(b as i32);
    let cut = i64::from(product as i32) != product;
    cpu.eflags = cpu.eflags & !0x8d5 | u32::from(cut) * 0x801;
    cpu.eflags_defined = cpu.eflags_defined & !0x8d5 | 0x801;
    product as u32
}

/// `xor r8, r8`.
fn zero_low(cpu: &mut CpuAbi, register: impl FnOnce(&mut CpuAbi) -> &mut u32) {
    set_low(register(cpu), 0);
    logic8(cpu, 0);
}

// The life cycle.

/// Whether the session at `[session + 0x741c]` is in `state`'s range of a
/// joined session, 3 to 8, the state being in the register it was read into.
fn joined(cpu: &mut CpuAbi, state: u32) -> bool {
    cmp(cpu, state, 2);
    if state as i32 <= 2 {
        return false;
    }
    cmp(cpu, state, 8);
    state as i32 <= 8
}

/// `cmp eax-or-ecx, [session + 0x50]; sete r8` on the session's leader.
fn leads(cpu: &mut CpuAbi, mem: &Guest, peer: u32, session: u32) -> Result<u8, GuestFault> {
    let local = mem.u32(session.wrapping_add(0x50))?;
    cmp(cpu, peer, local);
    Ok(u8::from(peer == local))
}

/// Whether the life cycle is initialized, as the byte the callers test.
fn initialized(cpu: &mut CpuAbi, mem: &Guest) -> Result<u8, GuestFault> {
    let byte = mem.u8(INITIALIZED)?;
    logic8(cpu, byte);
    Ok(byte)
}

/// Whether the mode is 5 to 8, the host's.
fn hosting(cpu: &mut CpuAbi, mode: u32) -> bool {
    for value in 5..=8 {
        cmp(cpu, mode, value);
        if mode == value {
            return true;
        }
    }
    false
}

fn is_host(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x741c))?;
    zero_low(cpu, |c| &mut c.eax);
    let word = cpu.ecx;
    // Retail compares against 5 through 8 and stops at the first match.
    if SessionState::from_word(word).is_some_and(SessionState::is_host) {
        cmp(cpu, word, word);
        set_low(&mut cpu.eax, 1);
    } else {
        cmp(cpu, word, 8);
        put(cpu, mem, 0, cpu.ecx)?;
    }
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn is_leader(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x741c))?;
    zero_low(cpu, |c| &mut c.eax);
    if joined(cpu, cpu.ecx) {
        cpu.eax = mem.u32(cpu.edx.wrapping_add(0x72d8))?;
        let leads = leads(cpu, mem, cpu.eax, cpu.edx)?;
        set_low(&mut cpu.eax, leads);
    }
    mem.ret(cpu, 0)
}

fn established(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x741c))?;
    if joined(cpu, cpu.eax) {
        set_low(&mut cpu.eax, 1);
    } else {
        zero_low(cpu, |c| &mut c.eax);
    }
    mem.ret(cpu, 0)
}

/// The jump table at 0x58db4 over the states 2 to 8.
fn leaving_session(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x741c))?;
    cpu.ecx = add(cpu, cpu.ecx, -2i32 as u32);
    zero_low(cpu, |c| &mut c.eax);
    cmp(cpu, cpu.ecx, 6);
    match cpu.ecx {
        0 | 2 | 4 => set_low(&mut cpu.eax, 1),
        5 | 6 => {
            let byte = mem.u8(cpu.edx.wrapping_add(0x7420))?;
            set_low(&mut cpu.eax, byte);
        }
        _ => {}
    }
    mem.ret(cpu, 0)
}

/// Marks the pending invite taken before a join.
fn accept_invite(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.eax = mem.u32(0x51_0518)?;
    logic(cpu, cpu.eax);
    if cpu.eax != 0 {
        set_low(&mut cpu.eax, 1);
        mem.set_u8(0x51_051c, 1)?;
        mem.set_u8(0x51_051d, 1)?;
    }
    Ok(())
}

fn join_online_friend(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x05_9200 {
        accept_invite(cpu, mem)?;
        cpu.eax = get(cpu, mem, 4)?;
        push(cpu, mem, cpu.eax)?;
        let byte = mem.u8(at(cpu, 0xc))?;
        set_low(&mut cpu.eax, byte);
        push(cpu, mem, cpu.ecx)?;
        push(cpu, mem, cpu.edx)?;
        cpu.edx = 0x52_73f8;
        return mem.call(cpu, 0x06_f200, 0x05_922a);
    }
    mem.ret(cpu, 8)
}

fn join_game(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x05_9230 {
        accept_invite(cpu, mem)?;
        cpu.eax = get(cpu, mem, 4)?;
        for value in [cpu.ebx, cpu.eax, cpu.ecx, cpu.edx] {
            push(cpu, mem, value)?;
        }
        cpu.ebx = 0x52_73f8;
        return mem.call(cpu, 0x06_f3a0, 0x05_9257);
    }
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn join_in_progress(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let byte = mem.u8(INITIALIZED)?;
    set_low(&mut cpu.ecx, byte);
    zero_low(cpu, |c| &mut c.eax);
    logic8(cpu, byte);
    if byte != 0 {
        let state = mem.u32(STATE)?;
        cmp(cpu, state, 5);
        if state == 5 {
            set_low(&mut cpu.eax, 1);
        }
    }
    mem.ret(cpu, 0)
}

fn join_abort(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let byte = initialized(cpu, mem)?;
    set_low(&mut cpu.eax, byte);
    if byte != 0 && abortable(cpu, mem)? {
        mem.set_u8(0x52_74e1, 1)?;
    }
    mem.ret(cpu, 0)
}

fn abortable(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    let state = mem.u32(STATE)?;
    cmp(cpu, state, 5);
    if state != 5 {
        return Ok(false);
    }
    cpu.eax = mem.u32(0x52_74fc)?;
    logic(cpu, cpu.eax);
    if cpu.eax != 0 {
        return Ok(false);
    }
    cpu.eax = mem.u32(0x52_7400)?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x30))?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x741c))?;
    logic(cpu, cpu.ecx);
    if cpu.ecx == 0 {
        return Ok(true);
    }
    if !joined(cpu, cpu.ecx) {
        return Ok(false);
    }
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x72d8))?;
    let leads = leads(cpu, mem, cpu.ecx, cpu.eax)?;
    set_low(&mut cpu.eax, leads);
    logic8(cpu, leads);
    Ok(leads != 0)
}

fn get_state(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let byte = mem.u8(INITIALIZED)?;
    set_low(&mut cpu.ecx, byte);
    cpu.eax = logic(cpu, 0);
    logic8(cpu, byte);
    if byte != 0 {
        cpu.eax = mem.u32(STATE)?;
    }
    mem.ret(cpu, 0)
}

fn squad_is_leader(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let byte = mem.u8(INITIALIZED)?;
    set_low(&mut cpu.ecx, byte);
    zero_low(cpu, |c| &mut c.eax);
    logic8(cpu, byte);
    if byte != 0 {
        cpu.edx = mem.u32(SQUAD)?;
        cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x741c))?;
        logic(cpu, cpu.ecx);
        if cpu.ecx != 0 && joined(cpu, cpu.ecx) {
            cpu.eax = mem.u32(cpu.edx.wrapping_add(0x72d8))?;
            let leads = leads(cpu, mem, cpu.eax, cpu.edx)?;
            set_low(&mut cpu.eax, leads);
        }
    }
    mem.ret(cpu, 0)
}

fn squad_exists(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x05_9330 {
        let byte = mem.u8(INITIALIZED)?;
        set_low(&mut cpu.eax, byte);
        push(cpu, mem, cpu.ebx)?;
        zero_low(cpu, |c| &mut c.ebx);
        logic8(cpu, byte);
        if byte != 0 {
            cpu.edx = mem.u32(SQUAD)?;
            cpu.eax = mem.u32(cpu.edx.wrapping_add(0x741c))?;
            logic(cpu, cpu.eax);
            if cpu.eax != 0 {
                return mem.call(cpu, 0x05_8d90, 0x05_9351);
            }
        }
    } else {
        let leaving = cpu.eax as u8;
        logic8(cpu, leaving);
        set_low(&mut cpu.eax, 1);
        if leaving == 0 {
            cpu.ebx = pop(cpu, mem)?;
            return mem.ret(cpu, 0);
        }
    }
    set_low(&mut cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Leaves the session at `[slot]`, disconnecting it if the argument says so.
fn leave_session(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    entry: u32,
    (slot, forfeited, done): (u32, u32, u32),
) -> Step {
    if pc == entry {
        cpu.edx = mem.u32(slot)?;
        cpu.eax = mem.u32(cpu.edx.wrapping_add(0x741c))?;
        logic(cpu, cpu.eax);
        if cpu.eax != 0 {
            cpu.eax = cpu.edx;
            return mem.call(cpu, FORFEIT, forfeited);
        }
    } else if pc == forfeited {
        let byte = mem.u8(at(cpu, 4))?;
        set_low(&mut cpu.eax, byte);
        logic8(cpu, byte);
        if byte == 0 {
            put(cpu, mem, 4, 0)?;
            cpu.ecx = cpu.edx;
            return Ok(TransferAbi::jump(LEAVE));
        }
        cpu.eax = cpu.edx;
        return mem.call(cpu, DISCONNECT, done);
    }
    mem.ret(cpu, 4)
}

fn leave_squad(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    leave_session(pc, cpu, mem, 0x05_9360, (SQUAD, 0x05_9377, 0x05_9386))
}

fn leave_group(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    leave_session(pc, cpu, mem, 0x05_93a0, (GROUP, 0x05_93b7, 0x05_93c6))
}

/// Forfeits and disconnects both sessions, then ends the life cycle's state.
fn end(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x05_93e0 => {
            cpu.edx = mem.u32(GROUP)?;
            cpu.eax = mem.u32(cpu.edx.wrapping_add(0x741c))?;
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = logic(cpu, 0);
            cmp(cpu, cpu.eax, cpu.ebx);
            if cpu.eax != cpu.ebx {
                cpu.eax = cpu.edx;
                return mem.call(cpu, FORFEIT, 0x05_93fa);
            }
            end_squad(cpu, mem)
        }
        0x05_93fa => {
            cpu.eax = cpu.edx;
            mem.call(cpu, DISCONNECT, 0x05_9401)
        }
        0x05_9401 => end_squad(cpu, mem),
        0x05_9416 => {
            cpu.eax = cpu.edx;
            mem.call(cpu, DISCONNECT, 0x05_941d)
        }
        0x05_941d => end_state(cpu, mem),
        0x05_944a => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebx)?;
            mem.set_u32(STATE, cpu.ebx)?;
            cpu.edx = mem.u32(cpu.edi)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ecx = cpu.edi;
            let method = mem.u32(cpu.edx.wrapping_add(4))?;
            mem.call(cpu, method, 0x05_945a)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            end_done(cpu, mem)
        }
    }
}

fn end_squad(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(SQUAD)?;
    let state = mem.u32(cpu.edx.wrapping_add(0x741c))?;
    cmp(cpu, state, cpu.ebx);
    if state != cpu.ebx {
        cpu.eax = cpu.edx;
        return mem.call(cpu, FORFEIT, 0x05_9416);
    }
    end_state(cpu, mem)
}

fn end_state(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(STATE)?;
    cmp(cpu, cpu.eax, cpu.ebx);
    mem.set_u8(LEAVING + 1, cpu.ebx as u8)?;
    mem.set_u8(LEAVING, 1)?;
    if cpu.eax == cpu.ebx {
        return end_done(cpu, mem);
    }
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(SESSIONS.wrapping_add(cpu.eax.wrapping_mul(4)))?;
    cpu.eax = mem.u32(cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(SESSIONS)?;
    push(cpu, mem, cpu.edi)?;
    cpu.ecx = cpu.esi;
    let method = mem.u32(cpu.eax.wrapping_add(8))?;
    mem.call(cpu, method, 0x05_944a)
}

fn end_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    mem.set_u8(LEAVING, cpu.ebx as u8)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn squad_is_offline(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(SQUAD)?;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x741c))?;
    if joined(cpu, cpu.eax) {
        cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x18))?;
        logic(cpu, cpu.eax);
        if cpu.eax == 0 {
            set_low(&mut cpu.eax, 1);
            return mem.ret(cpu, 0);
        }
    }
    zero_low(cpu, |c| &mut c.eax);
    mem.ret(cpu, 0)
}

/// `[0x527e78]`, or the gathering's own result while it is 2.
fn result(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cmp(cpu, cpu.eax, 2);
    if cpu.eax == 2 {
        cpu.eax = mem.u32(0x52_7fa8)?;
    }
    Ok(())
}

fn gathering_player_info(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x05_94a0 {
        cpu.eax = mem.u32(0x52_7e78)?;
        push(cpu, mem, cpu.ebx)?;
        zero_low(cpu, |c| &mut c.ebx);
        result(cpu, mem)?;
        cmp(cpu, cpu.eax, 3);
        if cpu.eax == 3 {
            cpu.ecx = mem.u32(STATE)?;
            cpu.eax = logic(cpu, 0);
            cpu.ecx = sub(cpu, cpu.ecx, 6);
            if cpu.ecx == 0 {
                cpu.ecx = 0x52_7500;
                return mem.call(cpu, 0x07_0570, 0x05_94d7);
            }
            cpu.ecx = dec(cpu, cpu.ecx);
            if cpu.ecx != 0 {
                return gathering(cpu, mem);
            }
        }
    } else {
        cmp(cpu, cpu.eax, 2);
        if cpu.eax == 2 {
            return gather(cpu, mem);
        }
        return gathering(cpu, mem);
    }
    no_gathering(cpu, mem)
}

fn gathering(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cmp(cpu, cpu.eax, 4);
    if cpu.eax == 4 {
        return gather(cpu, mem);
    }
    no_gathering(cpu, mem)
}

fn gather(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebx = pop(cpu, mem)?;
    cpu.eax = 0x52_7500;
    Ok(TransferAbi::jump(0x07_05f0))
}

fn no_gathering(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    set_low(&mut cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

fn matchmaking_result(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(0x52_7e78)?;
    result(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn matchmaking_result_for_display(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(SQUAD)?;
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x741c))?;
    cmp(cpu, cpu.ecx, 2);
    cpu.eax = 1;
    if cpu.ecx as i32 > 2 {
        cmp(cpu, cpu.ecx, 8);
        if cpu.ecx as i32 <= 8 {
            cpu.eax = logic(cpu, 0);
            if joined(cpu, cpu.ecx) {
                cpu.eax = mem.u32(cpu.edx.wrapping_add(0x49f8))?;
            }
        }
    }
    mem.ret(cpu, 0)
}

fn clear_matchmaking_result(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(SQUAD)?;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(0x741c))?;
    if joined(cpu, cpu.eax) && joined(cpu, cpu.eax) {
        cpu.eax = mem.u32(cpu.edx.wrapping_add(0x72d8))?;
        let leads = leads(cpu, mem, cpu.eax, cpu.edx)?;
        set_low(&mut cpu.eax, leads);
        logic8(cpu, leads);
        if leads != 0 {
            return Ok(TransferAbi::jump(0x05_b570));
        }
    }
    mem.ret(cpu, 0)
}

fn matchmaking_progress(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(STATE)?;
    cpu.eax = logic(cpu, 0);
    cpu.ecx = sub(cpu, cpu.ecx, 6);
    if cpu.ecx == 0 {
        cpu.ecx = 0x52_7500;
        return Ok(TransferAbi::jump(0x07_0570));
    }
    cpu.ecx = dec(cpu, cpu.ecx);
    if cpu.ecx == 0 {
        cpu.eax = 5;
    }
    mem.ret(cpu, 0)
}

fn matchmaking_countdown(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(STATE)?;
    cpu.eax = logic(cpu, u32::MAX);
    cmp(cpu, cpu.ecx, 7);
    if cpu.ecx == 7 {
        cpu.eax = mem.u32(0x52_7fa0)?;
        cpu.edx = mem.u32(cpu.eax.wrapping_add(0x38))?;
        cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x741c))?;
        cpu.eax = logic(cpu, u32::MAX);
        if joined(cpu, cpu.ecx) {
            cpu.eax = logic(cpu, u32::MAX);
            if joined(cpu, cpu.ecx) {
                let byte = mem.u8(cpu.edx.wrapping_add(0x49a8))?;
                set_low(&mut cpu.ecx, byte);
                logic8(cpu, byte);
                if byte != 0 {
                    cpu.eax = mem.u32(cpu.edx.wrapping_add(0x49ac))?;
                }
            }
        }
    }
    mem.ret(cpu, 0)
}

fn abort_matchmaking(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let state = mem.u32(STATE)?;
    cmp(cpu, state, 6);
    if state != 6 {
        return mem.ret(cpu, 0);
    }
    accept_invite(cpu, mem)?;
    cpu.eax = mem.u32(0x52_7508)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0x30))?;
    Ok(TransferAbi::jump(ABORT_MATCHMAKING))
}

fn set_pre_game_state(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x05_9610 {
        push(cpu, mem, cpu.ecx)?;
        cpu.ecx = mem.u32(STATE)?;
        zero_low(cpu, |c| &mut c.eax);
        logic(cpu, cpu.ecx);
        put8(cpu, mem, 3, cpu.eax)?;
        if cpu.ecx != 0 {
            cmp(cpu, cpu.ecx, 1);
            if cpu.ecx == 1 {
                set_low(&mut cpu.eax, 1);
            } else {
                cpu.ecx = mem.u32(SQUAD)?;
                cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x741c))?;
                if joined(cpu, cpu.edx) {
                    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x72d8))?;
                    let leads = leads(cpu, mem, cpu.edx, cpu.ecx)?;
                    set_low(&mut cpu.edx, leads);
                    logic8(cpu, leads);
                    if leads != 0 {
                        push(cpu, mem, cpu.ebx)?;
                        cpu.ebx = 1;
                        cpu.eax = cpu.ecx;
                        return mem.call(cpu, 0x05_b1e0, 0x05_9659);
                    }
                }
            }
        }
    } else {
        let set = cpu.eax as u8;
        logic8(cpu, set);
        cpu.ebx = pop(cpu, mem)?;
        if set != 0 {
            set_low(&mut cpu.eax, 1);
        } else {
            let byte = mem.u8(at(cpu, 3))?;
            set_low(&mut cpu.eax, byte);
        }
    }
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `in_squad_session` and `in_group_session`: ESI is saved around the test.
fn in_one_session(cpu: &mut CpuAbi, mem: &mut Guest, slot: u32) -> Step {
    let byte = mem.u8(INITIALIZED)?;
    set_low(&mut cpu.ecx, byte);
    zero_low(cpu, |c| &mut c.eax);
    logic8(cpu, byte);
    if byte != 0 {
        cpu.ecx = mem.u32(slot)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x741c))?;
        logic(cpu, cpu.esi);
        let up = cpu.esi != 0;
        cpu.esi = pop(cpu, mem)?;
        if up {
            logic(cpu, cpu.edx);
            if cpu.edx != 0 {
                mem.set_u32(cpu.edx, cpu.ecx)?;
            }
            set_low(&mut cpu.eax, 1);
        }
    }
    mem.ret(cpu, 0)
}

fn in_squad_session(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    in_one_session(cpu, mem, SQUAD)
}

fn in_group_session(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    in_one_session(cpu, mem, GROUP)
}

/// The session the interface drives, by the state's case in the tables at
/// 0x59760: the squad's to state 5, the group's from 7, and while
/// matchmaking the group's only once nothing holds it back.
fn interactive_session(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x05_96d0 => {
            push(cpu, mem, cpu.ecx)?;
            let byte = mem.u8(INITIALIZED)?;
            set_low(&mut cpu.ecx, byte);
            cpu.eax = logic(cpu, 0);
            push(cpu, mem, cpu.ebx)?;
            zero_low(cpu, |c| &mut c.ebx);
            logic8(cpu, byte);
            if byte != 0 {
                cpu.eax = mem.u32(STATE)?;
            }
            cpu.eax = dec(cpu, cpu.eax);
            cmp(cpu, cpu.eax, 8);
            push(cpu, mem, cpu.esi)?;
            match cpu.eax {
                0..=4 => {
                    cpu.eax = 0;
                    cpu.edx = cpu.edi;
                    mem.call(cpu, 0x05_9670, 0x05_9701)
                }
                5 => {
                    cpu.eax = 1;
                    mem.call(cpu, 0x06_41f0, 0x05_970c)
                }
                6..=8 => {
                    cpu.eax = 2;
                    cpu.edx = cpu.edi;
                    mem.call(cpu, 0x05_96a0, 0x05_9756)
                }
                _ => interactive_done(cpu, mem),
            }
        }
        0x05_9701 => {
            cpu.esi = pop(cpu, mem)?;
            set_low(&mut cpu.ebx, cpu.eax as u8);
            cpu.ebx = pop(cpu, mem)?;
            cpu.ecx = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
        0x05_970c => {
            cpu.edx = cpu.edi;
            cpu.esi = cpu.eax;
            mem.call(cpu, 0x05_9670, 0x05_9715)
        }
        0x05_9715 => {
            cmp(cpu, cpu.esi, u32::MAX);
            set_low(&mut cpu.ebx, cpu.eax as u8);
            if cpu.esi == u32::MAX {
                return interactive_done(cpu, mem);
            }
            cpu.eax = cpu.esi;
            mem.call(cpu, 0x19_2e60, 0x05_9723)
        }
        0x05_9723 => {
            logic(cpu, cpu.eax);
            if cpu.eax == 0 {
                return interactive_done(cpu, mem);
            }
            mem.call(cpu, 0x19_3470, 0x05_972c)
        }
        0x05_972c => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                return interactive_done(cpu, mem);
            }
            cpu.edx = at(cpu, 8);
            mem.call(cpu, 0x05_96a0, 0x05_9739)
        }
        0x05_9739 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                logic(cpu, cpu.edi);
                set_low(&mut cpu.ebx, 1);
                if cpu.edi != 0 {
                    cpu.ecx = get(cpu, mem, 8)?;
                    cpu.esi = pop(cpu, mem)?;
                    set_low(&mut cpu.eax, cpu.ebx as u8);
                    mem.set_u32(cpu.edi, cpu.ecx)?;
                    cpu.ebx = pop(cpu, mem)?;
                    cpu.ecx = pop(cpu, mem)?;
                    return mem.ret(cpu, 0);
                }
            }
            interactive_done(cpu, mem)
        }
        _ => {
            set_low(&mut cpu.ebx, cpu.eax as u8);
            interactive_done(cpu, mem)
        }
    }
}

fn interactive_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop(cpu, mem)?;
    set_low(&mut cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn in_game_session(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let byte = mem.u8(INITIALIZED)?;
    set_low(&mut cpu.ecx, byte);
    zero_low(cpu, |c| &mut c.eax);
    logic8(cpu, byte);
    push(cpu, mem, cpu.esi)?;
    if byte != 0 {
        cpu.ecx = mem.u32(GROUP)?;
        cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x741c))?;
        logic(cpu, cpu.esi);
        if cpu.esi != 0 {
            logic(cpu, cpu.edx);
            if cpu.edx != 0 {
                mem.set_u32(cpu.edx, cpu.ecx)?;
            }
            set_low(&mut cpu.eax, 1);
        }
    }
    logic8(cpu, cpu.eax as u8);
    if cpu.eax as u8 == 0 {
        let byte = initialized(cpu, mem)?;
        set_low(&mut cpu.ecx, byte);
        if byte != 0 {
            cpu.ecx = mem.u32(SQUAD)?;
            cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x741c))?;
            logic(cpu, cpu.esi);
            if cpu.esi != 0 {
                logic(cpu, cpu.edx);
                if cpu.edx != 0 {
                    mem.set_u32(cpu.edx, cpu.ecx)?;
                }
                set_low(&mut cpu.eax, 1);
            }
        }
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// The session the state is in, through the tables at 0x59824.
fn in_session(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let byte = mem.u8(INITIALIZED)?;
    set_low(&mut cpu.ecx, byte);
    cpu.edx = logic(cpu, 0);
    zero_low(cpu, |c| &mut c.eax);
    logic8(cpu, byte);
    if byte != 0 {
        cpu.edx = mem.u32(STATE)?;
    }
    cpu.edx = dec(cpu, cpu.edx);
    cmp(cpu, cpu.edx, 8);
    let (case, slot) = match cpu.edx {
        0..=5 => (0, SQUAD),
        6..=8 => (1, GROUP),
        _ => return mem.ret(cpu, 0),
    };
    cpu.edx = case;
    zero_low(cpu, |c| &mut c.eax);
    logic8(cpu, byte);
    if byte != 0 {
        cpu.ecx = mem.u32(slot)?;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x741c))?;
        logic(cpu, cpu.edx);
        if cpu.edx != 0 {
            logic(cpu, cpu.esi);
            if cpu.esi != 0 {
                mem.set_u32(cpu.esi, cpu.ecx)?;
            }
            set_low(&mut cpu.eax, 1);
        }
    }
    mem.ret(cpu, 0)
}

fn in_advertisable_session(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ecx)?;
    let byte = mem.u8(INITIALIZED)?;
    set_low(&mut cpu.ecx, byte);
    zero_low(cpu, |c| &mut c.eax);
    logic8(cpu, byte);
    if byte != 0 {
        cpu.edx = mem.u32(SQUAD)?;
        cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x741c))?;
        if !hosting(cpu, cpu.ecx) {
            put(cpu, mem, 0, cpu.ecx)?;
        } else {
            let privacy = mem.u32(cpu.edx.wrapping_add(0x18))?;
            cmp(cpu, privacy, 1);
            if privacy == 1 {
                logic(cpu, cpu.esi);
                if cpu.esi != 0 {
                    mem.set_u32(cpu.esi, cpu.edx)?;
                }
                set_low(&mut cpu.eax, 1);
            }
        }
    }
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

// The team picker.

fn player_new(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.ecx;
    mem.set_u32(cpu.eax, u32::MAX)?;
    mem.set_u32(cpu.eax.wrapping_add(4), u32::MAX)?;
    mem.ret(cpu, 0)
}

fn squad_new(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.ecx;
    cpu.edx = cpu.eax.wrapping_add(0x10);
    cpu.ecx = 0x10;
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edx, u32::MAX)?;
        mem.set_u32(cpu.edx.wrapping_add(4), u32::MAX)?;
        cpu.edx = add(cpu, cpu.edx, 8);
        cpu.ecx = dec(cpu, cpu.ecx);
    }
    cpu.ecx = logic(cpu, 0);
    mem.set_u32(cpu.eax.wrapping_add(8), 0)?;
    mem.set_u32(cpu.eax.wrapping_add(0xc), 0)?;
    mem.set_u8(cpu.eax, 0)?;
    mem.set_u32(cpu.eax.wrapping_add(4), u32::MAX)?;
    mem.ret(cpu, 0)
}

/// `[edx + ecx * 8 + offset]`, the players of a squad.
fn player_at(cpu: &CpuAbi, offset: u32) -> u32 {
    cpu.edx
        .wrapping_add(cpu.ecx.wrapping_mul(8))
        .wrapping_add(offset)
}

/// Inserts the player at ESI into the squad at EDX, most skilled first.
fn squad_add_player(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let count = cpu.edx.wrapping_add(8);
    cpu.ecx = mem.u32(count)?;
    logic(cpu, cpu.ecx);
    if cpu.ecx as i32 > 0 {
        cpu.eax = player_at(cpu, 8);
        push(cpu, mem, cpu.edi)?;
        loop {
            cpu.edi = mem.u32(cpu.eax)?;
            let skill = mem.u32(cpu.esi)?;
            cmp(cpu, cpu.edi, skill);
            if cpu.edi as i32 >= skill as i32 {
                break;
            }
            mem.set_u32(cpu.eax.wrapping_add(8), cpu.edi)?;
            cpu.edi = mem.u32(cpu.eax.wrapping_add(4))?;
            mem.set_u32(cpu.eax.wrapping_add(0xc), cpu.edi)?;
            cpu.ecx = dec(cpu, cpu.ecx);
            cpu.eax = sub(cpu, cpu.eax, 8);
            logic(cpu, cpu.ecx);
            if cpu.ecx as i32 <= 0 {
                break;
            }
        }
        cpu.edi = pop(cpu, mem)?;
    }
    cpu.eax = mem.u32(cpu.esi)?;
    mem.set_u32(player_at(cpu, 0x10), cpu.eax)?;
    cpu.eax = mem.u32(cpu.esi.wrapping_add(4))?;
    mem.set_u32(player_at(cpu, 0x14), cpu.eax)?;
    cpu.ecx = mem.u32(count)?;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(0xc))?;
    cpu.ecx = inc(cpu, cpu.ecx);
    mem.set_u32(count, cpu.ecx)?;
    cpu.ecx = mem.u32(cpu.esi)?;
    cpu.eax = add(cpu, cpu.eax, cpu.ecx);
    mem.set_u32(cpu.edx.wrapping_add(0xc), cpu.eax)?;
    mem.ret(cpu, 0)
}

/// Removes the player at EDI from the squad at EDX.
fn squad_remove_player(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x09_15d0 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(cpu.edi.wrapping_add(4))?;
        cpu.ecx = logic(cpu, 0);
        cpu.eax = cpu.edx.wrapping_add(0x14);
    }
    // Retail has no count check here. Let the dispatcher preempt a long scan.
    loop {
        let index = mem.u32(cpu.eax)?;
        cmp(cpu, index, cpu.esi);
        if index == cpu.esi {
            break;
        }
        cpu.ecx = inc(cpu, cpu.ecx);
        cpu.eax = add(cpu, cpu.eax, 8);
        if cpu.ecx & 255 == 0 {
            return Ok(TransferAbi::resume(0x09_15e0));
        }
    }
    cpu.esi = mem.u32(cpu.edx.wrapping_add(8))?;
    cpu.esi = dec(cpu, cpu.esi);
    cpu.eax = cpu.esi;
    cmp(cpu, cpu.ecx, cpu.eax);
    mem.set_u32(cpu.edx.wrapping_add(8), cpu.esi)?;
    if (cpu.ecx as i32) < cpu.eax as i32 {
        cpu.eax = player_at(cpu, 0x10);
        loop {
            cpu.esi = mem.u32(cpu.eax.wrapping_add(8))?;
            mem.set_u32(cpu.eax, cpu.esi)?;
            cpu.esi = mem.u32(cpu.eax.wrapping_add(0xc))?;
            mem.set_u32(cpu.eax.wrapping_add(4), cpu.esi)?;
            cpu.esi = mem.u32(cpu.edx.wrapping_add(8))?;
            cpu.ecx = inc(cpu, cpu.ecx);
            cpu.eax = add(cpu, cpu.eax, 8);
            cmp(cpu, cpu.ecx, cpu.esi);
            if cpu.ecx as i32 >= cpu.esi as i32 {
                break;
            }
        }
    }
    cpu.eax = mem.u32(cpu.edi)?;
    let total = mem.u32(cpu.edx.wrapping_add(0xc))?;
    mem.set_u32(cpu.edx.wrapping_add(0xc), total.wrapping_sub(cpu.eax))?;
    sub_flags(cpu, total, cpu.eax, 32);
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Constructs the team's sixteen squads through the array constructor, whose
/// element is the player constructor, then its combined squad.
fn team_new(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x09_1620 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = get(cpu, mem, 0xc)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.esi = cpu.ebp.wrapping_add(8);
            cpu.edi = 0x10;
            cpu.ebx = logic(cpu, 0);
            construct_squad(cpu, mem, 0x10, 0x09_1644)
        }
        0x09_1644 => {
            clear_squad(cpu, mem)?;
            cpu.esi = add(cpu, cpu.esi, 0x90);
            cpu.edi = dec(cpu, cpu.edi);
            if cpu.edi != 0 {
                return construct_squad(cpu, mem, 0x10, 0x09_1644);
            }
            cpu.esi = cpu.ebp.wrapping_add(0x908);
            cpu.ecx = cpu.esi;
            mem.call(cpu, 0x09_1540, 0x09_1669)
        }
        _ => {
            mem.set_u32(cpu.ebp, cpu.ebx)?;
            mem.set_u32(cpu.ebp.wrapping_add(4), cpu.ebx)?;
            cpu.edi = pop(cpu, mem)?;
            clear_squad(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            mem.set_u32(cpu.ebp.wrapping_add(0x90c), cpu.ebx)?;
            cpu.eax = cpu.ebp;
            cpu.ebp = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

/// Calls the array constructor on the squad's players, at `esi + offset`.
fn construct_squad(cpu: &mut CpuAbi, mem: &mut Guest, offset: u32, resume: u32) -> Step {
    push(cpu, mem, 0x9_1530)?;
    push(cpu, mem, 0x10)?;
    push(cpu, mem, 8)?;
    cpu.eax = cpu.esi.wrapping_add(offset);
    push(cpu, mem, cpu.eax)?;
    mem.call(cpu, CONSTRUCT_ARRAY, resume)
}

/// Empties the squad at ESI, EBX being zero.
fn clear_squad(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    mem.set_u32(cpu.esi.wrapping_add(8), cpu.ebx)?;
    mem.set_u32(cpu.esi.wrapping_add(0xc), cpu.ebx)?;
    mem.set_u8(cpu.esi, cpu.ebx as u8)?;
    mem.set_u32(cpu.esi.wrapping_add(4), u32::MAX)
}

/// Adds the squad at `[esp + 4]` to the team at EBX.
fn team_add_squad(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x09_1690 {
        cpu.eax = mem.u32(cpu.ebx)?;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = get(cpu, mem, 8)?;
        push(cpu, mem, cpu.esi)?;
        cpu.eax = cpu.eax.wrapping_mul(9);
        cpu.eax = shl(cpu, cpu.eax, 4);
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.eax.wrapping_add(cpu.ebx).wrapping_add(8);
        cpu.ecx = 0x24;
        cpu.esi = cpu.ebp;
        copy(cpu, mem)?;
        let squads = mem.u32(cpu.ebx)?;
        mem.set_u32(cpu.ebx, squads.wrapping_add(1))?;
        inc(cpu, squads);
        cpu.edi = logic(cpu, 0);
        cpu.esi = cpu.ebp.wrapping_add(0x10);
    } else {
        cpu.edi = inc(cpu, cpu.edi);
        cpu.esi = add(cpu, cpu.esi, 8);
    }
    let count = mem.u32(cpu.ebp.wrapping_add(8))?;
    cmp(cpu, cpu.edi, count);
    if (cpu.edi as i32) < count as i32 {
        cpu.edx = cpu.ebx.wrapping_add(0x908);
        return mem.call(cpu, 0x09_1580, 0x09_16c3);
    }
    count_clan(cpu, mem, 1)
}

/// The epilogue of adding and removing a squad, which counts the clans.
fn count_clan(cpu: &mut CpuAbi, mem: &mut Guest, step: i32) -> Step {
    let clan = mem.u8(cpu.ebp)?;
    sub_flags(cpu, clan.into(), 0, 8);
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    if clan != 0 {
        let clans = mem.u32(cpu.ebx.wrapping_add(4))?;
        mem.set_u32(cpu.ebx.wrapping_add(4), clans.wrapping_add_signed(step))?;
        if step > 0 {
            inc(cpu, clans);
        } else {
            dec(cpu, clans);
        }
    }
    mem.ret(cpu, 4)
}

/// Removes the squad at `[esp + 4]` from the team at EBX.
fn team_remove_squad(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x09_16e0 {
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = get(cpu, mem, 8)?;
        cpu.edx = mem.u32(cpu.ebp.wrapping_add(4))?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.eax = logic(cpu, 0);
        cpu.ecx = cpu.ebx.wrapping_add(0xc);
    }
    if pc != 0x09_1743 {
        loop {
            let id = mem.u32(cpu.ecx)?;
            cmp(cpu, id, cpu.edx);
            if id == cpu.edx {
                break;
            }
            cpu.eax = inc(cpu, cpu.eax);
            cpu.ecx = add(cpu, cpu.ecx, 0x90);
            if cpu.eax & 255 == 0 {
                return Ok(TransferAbi::resume(0x09_16f0));
            }
        }
        cpu.edx = mem.u32(cpu.ebx)?;
        cpu.edx = dec(cpu, cpu.edx);
        cpu.ecx = cpu.edx;
        cmp(cpu, cpu.eax, cpu.ecx);
        mem.set_u32(cpu.ebx, cpu.edx)?;
        if (cpu.eax as i32) < cpu.ecx as i32 {
            cpu.ecx = cpu.eax.wrapping_mul(9);
            cpu.ecx = shl(cpu, cpu.ecx, 4);
            cpu.edx = cpu.ecx.wrapping_add(cpu.ebx).wrapping_add(8);
            loop {
                cpu.esi = cpu.edx.wrapping_add(0x90);
                cpu.edi = cpu.edx;
                cpu.ecx = 0x24;
                copy(cpu, mem)?;
                cpu.ecx = mem.u32(cpu.ebx)?;
                cpu.eax = inc(cpu, cpu.eax);
                cpu.edx = add(cpu, cpu.edx, 0x90);
                cmp(cpu, cpu.eax, cpu.ecx);
                if cpu.eax as i32 >= cpu.ecx as i32 {
                    break;
                }
            }
        }
        cpu.esi = logic(cpu, 0);
        cpu.edi = cpu.ebp.wrapping_add(0x10);
    } else {
        cpu.esi = inc(cpu, cpu.esi);
        cpu.edi = add(cpu, cpu.edi, 8);
    }
    let count = mem.u32(cpu.ebp.wrapping_add(8))?;
    cmp(cpu, cpu.esi, count);
    if (cpu.esi as i32) < count as i32 {
        cpu.edx = cpu.ebx.wrapping_add(0x908);
        return mem.call(cpu, 0x09_15d0, 0x09_1743);
    }
    count_clan(cpu, mem, -1)
}

/// Removes the team's biggest, then most skilled, squad into `[esp + 4]`.
fn remove_biggest_squad(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != 0x09_1760 {
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        return mem.ret(cpu, 4);
    }
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = get(cpu, mem, 0xc)?;
    cpu.ebx = cpu.eax;
    cpu.ecx = mem.u32(cpu.ebx)?;
    cmp(cpu, cpu.ecx, 1);
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.esi = cpu.ebx.wrapping_add(8);
    if cpu.ecx as i32 > 1 {
        cpu.eax = cpu.ebx.wrapping_add(0xa0);
        cpu.edi = cpu.ecx.wrapping_sub(1);
        while cpu.edi != 0 {
            cpu.ecx = mem.u32(cpu.eax)?;
            cpu.edx = mem.u32(cpu.esi.wrapping_add(8))?;
            cmp(cpu, cpu.ecx, cpu.edx);
            let mut bigger = cpu.ecx as i32 > cpu.edx as i32;
            if cpu.ecx == cpu.edx {
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
                let best = mem.u32(cpu.esi.wrapping_add(0xc))?;
                cmp(cpu, cpu.ecx, best);
                bigger = cpu.ecx as i32 > best as i32;
            }
            if bigger {
                cpu.esi = cpu.eax.wrapping_sub(8);
            }
            cpu.eax = add(cpu, cpu.eax, 0x90);
            cpu.edi = dec(cpu, cpu.edi);
        }
    }
    cpu.ecx = 0x24;
    cpu.edi = cpu.ebp;
    push(cpu, mem, cpu.ebp)?;
    copy(cpu, mem)?;
    mem.call(cpu, 0x09_16e0, 0x09_17ad)
}

/// Sets the teams at EAX to EDX empty ones.
fn set_empty_teams(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = logic(cpu, 0);
    cmp(cpu, cpu.edx, cpu.ecx);
    mem.set_u32(cpu.eax, cpu.edx)?;
    if cpu.edx as i32 > 0 {
        cpu.eax = add(cpu, cpu.eax, 0x918);
        while cpu.edx != 0 {
            let team = cpu.eax;
            mem.set_u32(team.wrapping_sub(0x914), 0)?;
            mem.set_u32(team.wrapping_sub(0x910), 0)?;
            mem.set_u32(team.wrapping_sub(4), 0)?;
            mem.set_u32(team, 0)?;
            mem.set_u8(team.wrapping_sub(0xc), 0)?;
            mem.set_u32(team.wrapping_sub(8), u32::MAX)?;
            mem.set_u32(team.wrapping_sub(8), 0)?;
            cpu.eax = add(cpu, cpu.eax, 0x998);
            cpu.edx = dec(cpu, cpu.edx);
        }
    }
    mem.ret(cpu, 0)
}

/// The spread between the most and least of the teams' combined field at
/// `first` for team 0, `0x998` apart.
fn spread(cpu: &mut CpuAbi, mem: &mut Guest, first: u32) -> Step {
    cpu.edx = mem.u32(cpu.ebx)?;
    cmp(cpu, cpu.edx, 1);
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(cpu.ebx.wrapping_add(first))?;
    cpu.eax = cpu.edi;
    if cpu.edx as i32 > 1 {
        push(cpu, mem, cpu.ebp)?;
        cpu.esi = cpu.ebx.wrapping_add(first + 0x998);
        cpu.ebp = cpu.edx.wrapping_sub(1);
        while cpu.ebp != 0 {
            cpu.ecx = mem.u32(cpu.esi)?;
            cmp(cpu, cpu.eax, cpu.ecx);
            if cpu.eax as i32 <= cpu.ecx as i32 {
                cpu.eax = cpu.ecx;
            }
            cpu.esi = add(cpu, cpu.esi, 0x998);
            cpu.ebp = dec(cpu, cpu.ebp);
        }
        cmp(cpu, cpu.edx, 1);
        cpu.ebp = pop(cpu, mem)?;
        cpu.esi = cpu.ebx.wrapping_add(first + 0x998);
        cpu.edx = dec(cpu, cpu.edx);
        while cpu.edx != 0 {
            cpu.ecx = mem.u32(cpu.esi)?;
            cmp(cpu, cpu.edi, cpu.ecx);
            if cpu.edi as i32 > cpu.ecx as i32 {
                cpu.edi = cpu.ecx;
            }
            cpu.esi = add(cpu, cpu.esi, 0x998);
            cpu.edx = dec(cpu, cpu.edx);
        }
    }
    cpu.eax = sub(cpu, cpu.eax, cpu.edi);
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn skill_imbalance(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    spread(cpu, mem, 0x918)
}

fn player_imbalance(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    spread(cpu, mem, 0x914)
}

/// The sum over the player ranks every team reaches of the skill spread at
/// that rank.
fn pairwise_skill_imbalance(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    reserve(cpu, 0x14);
    for value in [cpu.ebx, cpu.ebp, cpu.esi, cpu.edi] {
        push(cpu, mem, value)?;
    }
    cpu.edi = get(cpu, mem, 0x28)?;
    cpu.ebx = mem.u32(cpu.edi.wrapping_add(0x914))?;
    cpu.edx = mem.u32(cpu.edi)?;
    cmp(cpu, cpu.edx, 1);
    cpu.esi = cpu.ebx;
    put(cpu, mem, 0x20, cpu.ebx)?;
    put(cpu, mem, 0x10, cpu.esi)?;
    put(cpu, mem, 0x18, cpu.edx)?;
    if cpu.edx as i32 > 1 {
        cpu.ecx = cpu.edi.wrapping_add(0x12ac);
        cpu.edx = dec(cpu, cpu.edx);
        while cpu.edx != 0 {
            cpu.eax = mem.u32(cpu.ecx)?;
            cmp(cpu, cpu.esi, cpu.eax);
            if cpu.esi as i32 <= cpu.eax as i32 {
                put(cpu, mem, 0x10, cpu.eax)?;
                cpu.esi = cpu.eax;
            }
            cpu.ecx = add(cpu, cpu.ecx, 0x998);
            cpu.edx = dec(cpu, cpu.edx);
        }
    }
    cpu.eax = logic(cpu, 0);
    cpu.ebp = logic(cpu, 0);
    logic(cpu, cpu.esi);
    put(cpu, mem, 0x14, cpu.eax)?;
    if cpu.esi as i32 > 0 {
        cpu.edi = add(cpu, cpu.edi, 0x12b4);
        put(cpu, mem, 0x1c, cpu.edi)?;
        loop {
            rank_spread(cpu, mem)?;
            cpu.edx = sub(cpu, cpu.edx, cpu.ebx);
            cpu.ebx = get(cpu, mem, 0x14)?;
            cpu.ebx = add(cpu, cpu.ebx, cpu.edx);
            cpu.ebp = inc(cpu, cpu.ebp);
            cpu.edi = add(cpu, cpu.edi, 8);
            cmp(cpu, cpu.ebp, cpu.esi);
            put(cpu, mem, 0x14, cpu.ebx)?;
            put(cpu, mem, 0x1c, cpu.edi)?;
            if cpu.ebp as i32 >= cpu.esi as i32 {
                break;
            }
            cpu.ebx = get(cpu, mem, 0x20)?;
        }
        cpu.eax = cpu.ebx;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem, 0x14, 4)
}

/// The most and least skill at rank EBP across the teams, in EDX and EBX.
fn rank_spread(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cmp(cpu, cpu.ebp, cpu.ebx);
    if (cpu.ebp as i32) < cpu.ebx as i32 {
        cpu.edx = mem.u32(cpu.edi.wrapping_sub(0x998))?;
    } else {
        cpu.edx = logic(cpu, 0);
    }
    cpu.eax = get(cpu, mem, 0x18)?;
    cmp(cpu, cpu.eax, 1);
    cpu.ebx = cpu.edx;
    if cpu.eax as i32 <= 1 {
        return Ok(());
    }
    cpu.esi = get(cpu, mem, 0x28)?;
    cpu.esi = add(cpu, cpu.esi, 0x12ac);
    cpu.eax = dec(cpu, cpu.eax);
    while cpu.eax != 0 {
        let count = mem.u32(cpu.esi)?;
        cmp(cpu, cpu.ebp, count);
        if (cpu.ebp as i32) < count as i32 {
            cpu.ecx = mem.u32(cpu.edi)?;
        } else {
            cpu.ecx = logic(cpu, 0);
        }
        cmp(cpu, cpu.edx, cpu.ecx);
        if cpu.edx as i32 <= cpu.ecx as i32 {
            cpu.edx = cpu.ecx;
        }
        cmp(cpu, cpu.ebx, cpu.ecx);
        if cpu.ebx as i32 > cpu.ecx as i32 {
            cpu.ebx = cpu.ecx;
        }
        cpu.esi = add(cpu, cpu.esi, 0x998);
        cpu.edi = add(cpu, cpu.edi, 0x998);
        cpu.eax = dec(cpu, cpu.eax);
    }
    cpu.esi = get(cpu, mem, 0x10)?;
    cpu.edi = get(cpu, mem, 0x1c)?;
    Ok(())
}

/// The index of the team with the fewest players, then the least skill.
fn smallest_team(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = mem.u32(cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.eax = logic(cpu, 0);
    cpu.ebp = 1;
    cmp(cpu, cpu.ecx, cpu.ebp);
    put(cpu, mem, 4, cpu.eax)?;
    if cpu.ecx as i32 > 1 {
        cpu.eax = 0xffff_f6ec;
        push(cpu, mem, cpu.esi)?;
        cpu.edx = logic(cpu, 0);
        cpu.ecx = cpu.ebx.wrapping_add(0x12ac);
        cpu.eax = sub(cpu, cpu.eax, cpu.ebx);
        push(cpu, mem, cpu.edi)?;
        loop {
            cpu.esi = mem.u32(cpu.ecx)?;
            let best = cpu.edx.wrapping_add(cpu.ebx);
            cpu.edi = mem.u32(best.wrapping_add(0x914))?;
            cmp(cpu, cpu.esi, cpu.edi);
            let mut smaller = (cpu.esi as i32) < cpu.edi as i32;
            if cpu.esi == cpu.edi {
                cpu.esi = mem.u32(cpu.ecx.wrapping_add(4))?;
                let skill = mem.u32(best.wrapping_add(0x918))?;
                cmp(cpu, cpu.esi, skill);
                smaller = (cpu.esi as i32) < skill as i32;
            }
            if smaller {
                put(cpu, mem, 0xc, cpu.ebp)?;
                cpu.edx = cpu.eax.wrapping_add(cpu.ecx);
            }
            cpu.esi = mem.u32(cpu.ebx)?;
            cpu.ebp = inc(cpu, cpu.ebp);
            cpu.ecx = add(cpu, cpu.ecx, 0x998);
            cmp(cpu, cpu.ebp, cpu.esi);
            if cpu.ebp as i32 >= cpu.esi as i32 {
                break;
            }
        }
        cpu.eax = get(cpu, mem, 0xc)?;
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
    }
    cpu.ebp = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Constructs the greedy picker's four teams at EBX.
fn greedy_picker_new(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x09_1a00 {
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.esi = cpu.ebx.wrapping_add(8);
        cpu.edi = 4;
    } else {
        cpu.esi = add(cpu, cpu.esi, 0x998);
        cpu.edi = dec(cpu, cpu.edi);
    }
    if cpu.edi != 0 {
        push(cpu, mem, cpu.esi)?;
        return mem.call(cpu, 0x09_1620, 0x09_1a16);
    }
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(cpu.ebx.wrapping_add(4), 0)?;
    mem.set_u8(cpu.ebx, 0)?;
    cpu.eax = cpu.ebx;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Deals the group's squads, biggest first, each to the smallest team, and
/// answers whether the teams' sizes came out within the limit.
fn greedy_pick_teams(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x09_1a30 => {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = cpu.esp;
            cpu.esp = logic(cpu, cpu.esp & 0xffff_fff8);
            reserve(cpu, 0xa2c);
            cpu.eax = mem.u32(cpu.ebp.wrapping_add(0x10))?;
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = mem.u32(cpu.ebp.wrapping_add(8))?;
            mem.set_u32(cpu.ebx.wrapping_add(0x2668), cpu.eax)?;
            mem.set_u8(cpu.ebx, 0)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ebx = add(cpu, cpu.ebx, 4);
            push(cpu, mem, cpu.edi)?;
            cpu.eax = cpu.ebx;
            put(cpu, mem, 0xc, cpu.ebx)?;
            mem.call(cpu, 0x09_17c0, 0x09_1a5c)
        }
        0x09_1a5c => {
            cpu.esi = mem.u32(cpu.ebp.wrapping_add(0xc))?;
            cpu.ecx = 0x266;
            cpu.edi = at(cpu, 0xa0);
            copy(cpu, mem)?;
            cpu.eax = get(cpu, mem, 0xa0)?;
            cpu.edx = logic(cpu, 0);
            cmp(cpu, cpu.eax, cpu.edx);
            if cpu.eax as i32 > 0 {
                cpu.esi = logic(cpu, u32::MAX);
                return deal_next(cpu, mem);
            }
            picked(cpu, mem)
        }
        0x09_1abd => mem.call(cpu, 0x09_19a0, 0x09_1ac2),
        0x09_1ac2 => {
            cpu.eax = imul(cpu, cpu.eax, 0x998);
            cpu.ecx = mem.u32(cpu.ebp.wrapping_add(8))?;
            cpu.edx = at(cpu, 0x10);
            push(cpu, mem, cpu.edx)?;
            cpu.ebx = cpu.eax.wrapping_add(cpu.ecx).wrapping_add(8);
            mem.call(cpu, 0x09_1690, 0x09_1ad9)
        }
        _ => {
            cpu.eax = get(cpu, mem, 0xa0)?;
            logic(cpu, cpu.eax);
            cpu.ebx = get(cpu, mem, 0xc)?;
            if cpu.eax as i32 > 0 {
                cpu.edx = logic(cpu, 0);
                return deal_next(cpu, mem);
            }
            picked(cpu, mem)
        }
    }
}

/// Takes the next squad out of the picker's copy of the group.
fn deal_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = at(cpu, 0x20);
    cpu.ecx = 0x10;
    while cpu.ecx != 0 {
        mem.set_u32(cpu.eax, cpu.esi)?;
        mem.set_u32(cpu.eax.wrapping_add(4), cpu.esi)?;
        cpu.eax = add(cpu, cpu.eax, 8);
        cpu.ecx = dec(cpu, cpu.ecx);
    }
    cpu.ecx = at(cpu, 0x10);
    push(cpu, mem, cpu.ecx)?;
    cpu.eax = at(cpu, 0xa4);
    put(cpu, mem, 0x1c, cpu.edx)?;
    put(cpu, mem, 0x20, cpu.edx)?;
    put8(cpu, mem, 0x14, 0)?;
    put(cpu, mem, 0x18, cpu.esi)?;
    mem.call(cpu, 0x09_1760, 0x09_1abd)
}

fn picked(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.ebx)?;
    cmp(cpu, cpu.eax, 1);
    cpu.edx = mem.u32(cpu.ebx.wrapping_add(0x914))?;
    if cpu.eax as i32 > 1 {
        cpu.ecx = cpu.ebx.wrapping_add(0x12ac);
        cpu.esi = cpu.eax.wrapping_sub(1);
        while cpu.esi != 0 {
            cpu.eax = mem.u32(cpu.ecx)?;
            cmp(cpu, cpu.edx, cpu.eax);
            if cpu.edx as i32 <= cpu.eax as i32 {
                cpu.edx = cpu.eax;
            }
            cpu.ecx = add(cpu, cpu.ecx, 0x998);
            cpu.esi = dec(cpu, cpu.esi);
        }
    }
    let limit = mem.u32(cpu.ebp.wrapping_add(0x10))?;
    cmp(cpu, cpu.edx, limit);
    let within = u8::from(cpu.edx as i32 <= limit as i32);
    cpu.edx = mem.u32(cpu.ebp.wrapping_add(8))?;
    cpu.edi = pop(cpu, mem)?;
    set_low(&mut cpu.eax, within);
    cpu.esi = pop(cpu, mem)?;
    mem.set_u8(cpu.edx, within)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

/// Constructs the improver's working and best teams at EDI.
fn improver_new(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x09_1b30 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.edi.wrapping_add(4);
            cpu.ebx = 4;
            push(cpu, mem, cpu.esi)?;
            mem.call(cpu, 0x09_1620, 0x09_1b46)
        }
        0x09_1b46 => {
            cpu.esi = add(cpu, cpu.esi, 0x998);
            cpu.ebx = dec(cpu, cpu.ebx);
            if cpu.ebx != 0 {
                push(cpu, mem, cpu.esi)?;
                return mem.call(cpu, 0x09_1620, 0x09_1b46);
            }
            cpu.ebx = logic(cpu, 0);
            mem.set_u32(cpu.edi, cpu.ebx)?;
            cpu.esi = cpu.edi.wrapping_add(0x266c);
            cpu.ebp = 4;
            push(cpu, mem, cpu.esi)?;
            mem.call(cpu, 0x09_1620, 0x09_1b66)
        }
        _ => {
            cpu.esi = add(cpu, cpu.esi, 0x998);
            cpu.ebp = dec(cpu, cpu.ebp);
            if cpu.ebp != 0 {
                push(cpu, mem, cpu.esi)?;
                return mem.call(cpu, 0x09_1620, 0x09_1b66);
            }
            cpu.esi = pop(cpu, mem)?;
            mem.set_u32(cpu.edi.wrapping_add(0x2668), cpu.ebx)?;
            cpu.ebp = pop(cpu, mem)?;
            mem.set_u8(cpu.edi.wrapping_add(0x2664), cpu.ebx as u8)?;
            cpu.eax = cpu.edi;
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

/// Copies the teams at EDX into the improver at EAX and improves them until
/// a pass changes nothing.
fn improve_teams(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x09_1b90 => {
            for value in [cpu.ecx, cpu.ebx, cpu.esi, cpu.edi] {
                push(cpu, mem, value)?;
            }
            cpu.ebx = cpu.eax;
            cpu.esi = cpu.edx;
            cpu.ecx = 0x999;
            cpu.edi = cpu.ebx;
            put8(cpu, mem, 0xf, 0)?;
            copy(cpu, mem)?;
            return mem.call(cpu, 0x09_1dd0, 0x09_1bab);
        }
        0x09_1bab => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                put8(cpu, mem, 0xf, 1)?;
                return mem.call(cpu, 0x09_1dd0, 0x09_1bb9);
            }
        }
        _ => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                return mem.call(cpu, 0x09_1dd0, 0x09_1bb9);
            }
        }
    }
    let improved = mem.u8(at(cpu, 0xf))?;
    set_low(&mut cpu.eax, improved);
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Tries every trade of one squad for one between teams ECX and EDX of the
/// improver, keeping the best.
fn trade_squads(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x09_1bd0 => {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = cpu.esp;
            cpu.esp = logic(cpu, cpu.esp & 0xffff_fff8);
            cpu.eax = 0x2694;
            mem.call(cpu, CHKSTK, 0x09_1be0)
        }
        0x09_1be0 => {
            if trade_begin(cpu, mem)? {
                return first_squad(cpu, mem);
            }
            trade_done(cpu, mem)
        }
        0x09_1cb6 => {
            cpu.edi = get(cpu, mem, 0x18)?;
            cpu.edx = get(cpu, mem, 0x14)?;
            cpu.edi = at(cpu, cpu.edi.wrapping_add(0x3c));
            push(cpu, mem, cpu.edx)?;
            cpu.ebx = cpu.edi;
            mem.call(cpu, 0x09_16e0, 0x09_1cca)
        }
        0x09_1cca => {
            cpu.eax = get(cpu, mem, 0x14)?;
            push(cpu, mem, cpu.eax)?;
            cpu.ebx = cpu.esi;
            mem.call(cpu, 0x09_1690, 0x09_1cd6)
        }
        0x09_1cd6 => {
            cpu.ecx = get(cpu, mem, 0x10)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.ebx = cpu.edi;
            mem.call(cpu, 0x09_1690, 0x09_1ce2)
        }
        0x09_1ce2 => {
            cpu.edi = mem.u32(cpu.ebp.wrapping_add(8))?;
            let kept = mem.u8(cpu.edi.wrapping_add(0x2664))?;
            set_low(&mut cpu.eax, kept);
            logic8(cpu, kept);
            cpu.esi = cpu.edi.wrapping_add(0x2668);
            if kept == 0 {
                cpu.esi = cpu.edi;
            }
            cpu.ebx = at(cpu, 0x38);
            mem.call(cpu, 0x09_1860, 0x09_1d00)
        }
        0x09_1d00 => {
            cpu.ebx = cpu.esi;
            put(cpu, mem, 0x30, cpu.eax)?;
            mem.call(cpu, 0x09_1860, 0x09_1d0b)
        }
        0x09_1d0b => {
            cpu.ecx = get(cpu, mem, 0x30)?;
            cmp(cpu, cpu.ecx, cpu.eax);
            if (cpu.ecx as i32) < cpu.eax as i32 {
                return keep_trade(cpu, mem);
            }
            cpu.ebx = at(cpu, 0x38);
            mem.call(cpu, 0x09_1860, 0x09_1d1c)
        }
        0x09_1d1c => {
            cpu.ebx = cpu.esi;
            cpu.edi = cpu.eax;
            mem.call(cpu, 0x09_1860, 0x09_1d25)
        }
        0x09_1d25 => {
            cmp(cpu, cpu.edi, cpu.eax);
            if cpu.edi != cpu.eax {
                return next_trade(cpu, mem);
            }
            mem.call(cpu, 0x09_1800, 0x09_1d2e)
        }
        0x09_1d2e => {
            cpu.edi = cpu.eax;
            push(cpu, mem, cpu.esi)?;
            cpu.edi = imul(cpu, cpu.edi, 7);
            mem.call(cpu, 0x09_18c0, 0x09_1d39)
        }
        0x09_1d39 => {
            cpu.edx = cpu.eax.wrapping_mul(3);
            cpu.ebx = at(cpu, 0x38);
            cpu.edi = add(cpu, cpu.edi, cpu.edx);
            mem.call(cpu, 0x09_1800, 0x09_1d47)
        }
        0x09_1d47 => {
            cpu.esi = cpu.eax;
            cpu.eax = cpu.ebx;
            cpu.esi = imul(cpu, cpu.esi, 7);
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, 0x09_18c0, 0x09_1d54)
        }
        _ => {
            cpu.ecx = cpu.eax.wrapping_mul(3);
            cpu.esi = add(cpu, cpu.esi, cpu.ecx);
            cmp(cpu, cpu.esi, cpu.edi);
            if cpu.esi as i32 >= cpu.edi as i32 {
                return next_trade(cpu, mem);
            }
            cpu.edi = mem.u32(cpu.ebp.wrapping_add(8))?;
            keep_trade(cpu, mem)
        }
    }
}

/// The frame of the trade, answering whether there is a pair to try.
fn trade_begin(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(cpu.ebp.wrapping_add(8))?;
    push(cpu, mem, cpu.edi)?;
    cpu.ebx = cpu.ecx;
    cpu.ebx = imul(cpu, cpu.ebx, 0x998);
    cpu.edi = cpu.edx;
    cpu.edi = imul(cpu, cpu.edi, 0x998);
    cpu.edx = mem.u32(cpu.edi.wrapping_add(cpu.esi).wrapping_add(0x914))?;
    cpu.eax = cpu.ebx.wrapping_add(cpu.esi).wrapping_add(0x914);
    cpu.ecx = cpu.edi.wrapping_add(cpu.esi).wrapping_add(0x914);
    put(cpu, mem, 0x2c, cpu.eax)?;
    cpu.eax = mem.u32(cpu.eax)?;
    cpu.eax = sub(cpu, cpu.eax, cpu.edx);
    put(cpu, mem, 0x24, cpu.ebx)?;
    put(cpu, mem, 0x18, cpu.edi)?;
    put(cpu, mem, 0x34, cpu.ecx)?;
    put(cpu, mem, 0x20, cpu.eax)?;
    if (cpu.eax as i32) < 0 {
        cpu.eax = sub(cpu, 0, cpu.eax);
        put(cpu, mem, 0x20, cpu.eax)?;
    }
    cpu.eax = mem.u32(cpu.ebx.wrapping_add(cpu.esi).wrapping_add(4))?;
    logic(cpu, cpu.eax);
    put(cpu, mem, 0x28, 0)?;
    if cpu.eax as i32 <= 0 {
        return Ok(false);
    }
    cpu.edx = cpu.ebx.wrapping_add(cpu.esi).wrapping_add(0xc);
    put(cpu, mem, 0x10, cpu.edx)?;
    Ok(true)
}

/// The head of the loop over the first team's squads.
fn first_squad(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        cpu.eax = mem.u32(cpu.edi.wrapping_add(cpu.esi).wrapping_add(4))?;
        logic(cpu, cpu.eax);
        put(cpu, mem, 0x1c, 0)?;
        if cpu.eax as i32 > 0 {
            cpu.ecx = cpu.edi.wrapping_add(cpu.esi).wrapping_add(0xc);
            put(cpu, mem, 0x14, cpu.ecx)?;
            if second_squad(cpu, mem)? {
                return try_trade(cpu, mem);
            }
        }
        if !next_first(cpu, mem)? {
            return trade_done(cpu, mem);
        }
    }
}

/// Advances over the second team's squads to the next one that may be traded
/// for the first's: of the same kind, without widening the size difference.
fn second_squad(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    loop {
        let kind = mem.u8(cpu.edx)?;
        set_low(&mut cpu.eax, kind);
        let other = mem.u8(cpu.ecx)?;
        sub_flags(cpu, kind.into(), other.into(), 8);
        if kind == other {
            cpu.eax = mem.u32(cpu.edx.wrapping_add(8))?;
            let size = mem.u32(cpu.ecx.wrapping_add(8))?;
            cpu.eax = sub(cpu, cpu.eax, size);
            cpu.ecx = cpu.eax.wrapping_add(cpu.eax);
            cpu.eax = get(cpu, mem, 0x2c)?;
            cpu.eax = mem.u32(cpu.eax)?;
            cpu.eax = sub(cpu, cpu.eax, cpu.ecx);
            cpu.ecx = get(cpu, mem, 0x34)?;
            let size = mem.u32(cpu.ecx)?;
            cpu.eax = sub(cpu, cpu.eax, size);
            if (cpu.eax as i32) < 0 {
                cpu.eax = sub(cpu, 0, cpu.eax);
            }
            let difference = get(cpu, mem, 0x20)?;
            cmp(cpu, cpu.eax, difference);
            if cpu.eax as i32 <= difference as i32 {
                return Ok(true);
            }
        }
        if !next_second(cpu, mem)? {
            return Ok(false);
        }
    }
}

fn next_second(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.eax = get(cpu, mem, 0x1c)?;
    cpu.ecx = get(cpu, mem, 0x14)?;
    cpu.eax = inc(cpu, cpu.eax);
    cpu.ecx = add(cpu, cpu.ecx, 0x90);
    let squads = mem.u32(cpu.edi.wrapping_add(cpu.esi).wrapping_add(4))?;
    cmp(cpu, cpu.eax, squads);
    put(cpu, mem, 0x1c, cpu.eax)?;
    put(cpu, mem, 0x14, cpu.ecx)?;
    Ok((cpu.eax as i32) < squads as i32)
}

fn next_first(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.eax = get(cpu, mem, 0x28)?;
    cpu.ecx = mem.u32(cpu.ebx.wrapping_add(cpu.esi).wrapping_add(4))?;
    cpu.eax = inc(cpu, cpu.eax);
    cpu.edx = add(cpu, cpu.edx, 0x90);
    cmp(cpu, cpu.eax, cpu.ecx);
    put(cpu, mem, 0x28, cpu.eax)?;
    put(cpu, mem, 0x10, cpu.edx)?;
    Ok((cpu.eax as i32) < cpu.ecx as i32)
}

/// Copies the teams and swaps the two squads in the copy.
fn try_trade(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = 0x999;
    cpu.edi = at(cpu, 0x38);
    copy(cpu, mem)?;
    cpu.esi = at(cpu, cpu.ebx.wrapping_add(0x3c));
    push(cpu, mem, cpu.edx)?;
    cpu.ebx = cpu.esi;
    mem.call(cpu, 0x09_16e0, 0x09_1cb6)
}

fn keep_trade(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    mem.set_u8(cpu.edi.wrapping_add(0x2664), 1)?;
    cpu.ecx = 0x999;
    cpu.esi = at(cpu, 0x38);
    cpu.edi = add(cpu, cpu.edi, 0x2668);
    copy(cpu, mem)?;
    next_trade(cpu, mem)
}

fn next_trade(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = mem.u32(cpu.ebp.wrapping_add(8))?;
    cpu.ebx = get(cpu, mem, 0x24)?;
    cpu.edi = get(cpu, mem, 0x18)?;
    cpu.edx = get(cpu, mem, 0x10)?;
    if next_second(cpu, mem)? && second_squad(cpu, mem)? {
        return try_trade(cpu, mem);
    }
    if next_first(cpu, mem)? {
        return first_squad(cpu, mem);
    }
    trade_done(cpu, mem)
}

fn trade_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// One pass of trades between every pair of the improver's teams at EBX;
/// answers whether one was kept.
fn improve(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x09_1dd0 {
        cpu.eax = mem.u32(cpu.ebx)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = logic(cpu, 0);
        cpu.eax = dec(cpu, cpu.eax);
        logic(cpu, cpu.eax);
        mem.set_u8(cpu.ebx.wrapping_add(0x2664), 0)?;
        if cpu.eax as i32 > 0 {
            push(cpu, mem, cpu.ebp)?;
            return pairs(cpu, mem);
        }
        return improve_done(cpu, mem);
    }
    cpu.eax = mem.u32(cpu.ebx)?;
    cpu.esi = inc(cpu, cpu.esi);
    cmp(cpu, cpu.esi, cpu.eax);
    if (cpu.esi as i32) < cpu.eax as i32 {
        return trade_pair(cpu, mem);
    }
    if next_row(cpu, mem)? {
        return pairs(cpu, mem);
    }
    cpu.ebp = pop(cpu, mem)?;
    improve_done(cpu, mem)
}

fn pairs(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        cpu.eax = mem.u32(cpu.ebx)?;
        cpu.ebp = cpu.edi.wrapping_add(1);
        cmp(cpu, cpu.ebp, cpu.eax);
        cpu.esi = cpu.ebp;
        if (cpu.ebp as i32) < cpu.eax as i32 {
            return trade_pair(cpu, mem);
        }
        if !next_row(cpu, mem)? {
            cpu.ebp = pop(cpu, mem)?;
            return improve_done(cpu, mem);
        }
    }
}

fn trade_pair(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebx)?;
    cpu.edx = cpu.esi;
    cpu.ecx = cpu.edi;
    mem.call(cpu, 0x09_1bd0, 0x09_1dfa)
}

fn next_row(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.ecx = mem.u32(cpu.ebx)?;
    cpu.edi = cpu.ebp;
    cpu.ecx = dec(cpu, cpu.ecx);
    cmp(cpu, cpu.edi, cpu.ecx);
    Ok((cpu.edi as i32) < cpu.ecx as i32)
}

fn improve_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let kept = mem.u8(cpu.ebx.wrapping_add(0x2664))?;
    set_low(&mut cpu.eax, kept);
    logic8(cpu, kept);
    if kept != 0 {
        cpu.ecx = 0x999;
        cpu.esi = cpu.ebx.wrapping_add(0x2668);
        cpu.edi = cpu.ebx;
        copy(cpu, mem)?;
    }
    let kept = mem.u8(cpu.ebx.wrapping_add(0x2664))?;
    set_low(&mut cpu.eax, kept);
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Picks teams for the squad sizes at EDX, answering whether it can and, if
/// asked, the difference between the biggest and smallest team.
fn can_pick_teams(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x09_1e30 {
        reserve(cpu, 0x80);
        for value in [cpu.ebx, cpu.ebp, cpu.esi, cpu.edi] {
            push(cpu, mem, value)?;
        }
        cpu.ebp = get(cpu, mem, 0x94)?;
        cpu.esi = cpu.eax;
        cpu.eax = logic(cpu, 0);
        cpu.ecx = 0x10;
        cpu.edi = at(cpu, 0x10);
        fill(cpu, mem)?;
        cpu.eax = at(cpu, 0x50);
        push(cpu, mem, cpu.eax)?;
        cpu.eax = get(cpu, mem, 0xac)?;
        push(cpu, mem, 0)?;
        cpu.ecx = at(cpu, 0x18);
        push(cpu, mem, cpu.ecx)?;
        cpu.ecx = get(cpu, mem, 0xb0)?;
        push(cpu, mem, cpu.edx)?;
        cpu.edx = get(cpu, mem, 0xb0)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.eax)?;
        cpu.eax = get(cpu, mem, 0xb4)?;
        push(cpu, mem, cpu.ecx)?;
        cpu.ecx = get(cpu, mem, 0xb4)?;
        push(cpu, mem, cpu.edx)?;
        push(cpu, mem, cpu.eax)?;
        push(cpu, mem, cpu.ecx)?;
        push(cpu, mem, cpu.ebp)?;
        return mem.call(cpu, 0x09_1fc0, 0x09_1e8c);
    }
    set_low(&mut cpu.ebx, cpu.eax as u8);
    logic8(cpu, cpu.ebx as u8);
    if cpu.ebx as u8 != 0 {
        team_size_spread(cpu, mem)?;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    set_low(&mut cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem, 0x80, 0x1c)
}

fn team_size_spread(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.eax = logic(cpu, 0);
    logic(cpu, cpu.esi);
    let players = cpu.esi as i32 > 0;
    cpu.ecx = 0x10;
    cpu.edi = at(cpu, 0x10);
    fill(cpu, mem)?;
    if players {
        loop {
            cpu.ecx = get(cpu, mem, cpu.eax.wrapping_mul(4).wrapping_add(0x50))?;
            let slot = cpu.ecx.wrapping_mul(4).wrapping_add(0x10);
            cpu.edi = get(cpu, mem, slot)?;
            cpu.ecx = at(cpu, slot);
            cpu.edi = inc(cpu, cpu.edi);
            cpu.eax = inc(cpu, cpu.eax);
            cmp(cpu, cpu.eax, cpu.esi);
            mem.set_u32(cpu.ecx, cpu.edi)?;
            if cpu.eax as i32 >= cpu.esi as i32 {
                break;
            }
        }
    }
    cpu.ecx = get(cpu, mem, 0x10)?;
    cpu.edx = 1;
    cmp(cpu, cpu.ebp, cpu.edx);
    cpu.esi = cpu.ecx;
    if cpu.ebp as i32 > 1 {
        loop {
            cpu.eax = get(cpu, mem, cpu.edx.wrapping_mul(4).wrapping_add(0x10))?;
            cmp(cpu, cpu.esi, cpu.eax);
            if cpu.esi as i32 > cpu.eax as i32 {
                cpu.esi = cpu.eax;
            }
            cmp(cpu, cpu.ecx, cpu.eax);
            if cpu.ecx as i32 <= cpu.eax as i32 {
                cpu.ecx = cpu.eax;
            }
            cpu.edx = inc(cpu, cpu.edx);
            cmp(cpu, cpu.edx, cpu.ebp);
            if cpu.edx as i32 >= cpu.ebp as i32 {
                break;
            }
        }
    }
    cpu.edx = get(cpu, mem, 0xac)?;
    cpu.ecx = sub(cpu, cpu.ecx, cpu.esi);
    mem.set_u32(cpu.edx, cpu.ecx)
}

/// Whether a squad of the size in EDX could join the EAX squads at ECX and
/// still leave teams that can be picked.
fn can_add_squad(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x09_1f00 {
        reserve(cpu, 0x48);
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = get(cpu, mem, 0x54)?;
        let size = get(cpu, mem, 0x58)?;
        cpu.esi = imul(cpu, cpu.esi, size);
        cpu.ebx = cpu.edx.wrapping_add(cpu.eax);
        cpu.esi = sub(cpu, cpu.esi, cpu.ebx);
        logic(cpu, cpu.eax);
        push(cpu, mem, cpu.edi)?;
        put(cpu, mem, 0xc, 0)?;
        if cpu.eax as i32 > 0 {
            number_squads(cpu, mem)?;
        }
        cmp(cpu, cpu.eax, cpu.ebx);
        if (cpu.eax as i32) < cpu.ebx as i32 {
            cpu.ecx = cpu.ebx;
            cpu.edi = at(cpu, cpu.eax.wrapping_mul(4).wrapping_add(0x14));
            cpu.ecx = sub(cpu, cpu.ecx, cpu.eax);
            cpu.eax = get(cpu, mem, 0xc)?;
            fill(cpu, mem)?;
        }
        cpu.ecx = get(cpu, mem, 0x6c)?;
        cpu.edx = get(cpu, mem, 0x68)?;
        cpu.eax = at(cpu, 0x10);
        push(cpu, mem, cpu.eax)?;
        cpu.eax = get(cpu, mem, 0x68)?;
        push(cpu, mem, cpu.ecx)?;
        cpu.ecx = get(cpu, mem, 0x68)?;
        push(cpu, mem, cpu.edx)?;
        cpu.edx = get(cpu, mem, 0x68)?;
        push(cpu, mem, cpu.eax)?;
        cpu.eax = get(cpu, mem, 0x68)?;
        push(cpu, mem, cpu.ecx)?;
        push(cpu, mem, cpu.edx)?;
        push(cpu, mem, cpu.eax)?;
        cpu.edx = at(cpu, 0x30);
        cpu.eax = cpu.ebx;
        put(cpu, mem, 0x2c, u32::MAX)?;
        return mem.call(cpu, 0x09_1e30, 0x09_1f99);
    }
    logic8(cpu, cpu.eax as u8);
    if cpu.eax as u8 != 0 {
        cpu.eax = get(cpu, mem, 0x10)?;
        cpu.eax = sub(cpu, cpu.eax, cpu.esi);
        cpu.ecx = u32::from((cpu.eax as i32) < 0);
        cpu.ecx = dec(cpu, cpu.ecx);
        cpu.eax = logic(cpu, cpu.eax & cpu.ecx);
        let limit = get(cpu, mem, 0x70)?;
        cmp(cpu, cpu.eax, limit);
        let within = u8::from(cpu.eax as i32 <= limit as i32);
        set_low(&mut cpu.eax, within);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem, 0x48, 0x1c)
}

/// Copies the squad numbers at ECX to the frame, leaving the count of squads
/// they name at `[esp + 0xc]`.
fn number_squads(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = at(cpu, 0x18);
    cpu.ebp = sub(cpu, cpu.ebp, cpu.ecx);
    put(cpu, mem, 0x14, cpu.eax)?;
    loop {
        cpu.edx = mem.u32(cpu.ecx)?;
        cpu.edi = cpu.edx.wrapping_add(1);
        let count = get(cpu, mem, 0x10)?;
        cmp(cpu, count, cpu.edi);
        if count as i32 <= cpu.edi as i32 {
            put(cpu, mem, 0x10, cpu.edi)?;
        }
        mem.set_u32(cpu.ecx.wrapping_add(cpu.ebp), cpu.edx)?;
        cpu.edx = get(cpu, mem, 0x14)?;
        cpu.ecx = add(cpu, cpu.ecx, 4);
        cpu.edx = dec(cpu, cpu.edx);
        put(cpu, mem, 0x14, cpu.edx)?;
        if cpu.edx == 0 {
            break;
        }
    }
    cpu.ebp = pop(cpu, mem)?;
    Ok(())
}

/// Picks teams: builds the group from each player's squad, deals it greedily
/// and then improves it by trading.
fn pick_teams(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x09_1fc0 => {
            cpu.eax = 0x85d8;
            mem.call(cpu, CHKSTK, 0x09_1fca)
        }
        0x09_1fca => {
            for value in [cpu.ebx, cpu.ebp, cpu.esi, cpu.edi] {
                push(cpu, mem, value)?;
            }
            cpu.esi = at(cpu, 0x9b8);
            cpu.edi = 0x10;
            cpu.ebx = logic(cpu, u32::MAX);
            construct_squad(cpu, mem, 8, 0x09_1ff2)
        }
        0x09_1ff2 => {
            cpu.eax = logic(cpu, 0);
            mem.set_u32(cpu.esi, cpu.eax)?;
            mem.set_u32(cpu.esi.wrapping_add(4), cpu.eax)?;
            mem.set_u8(cpu.esi.wrapping_sub(8), 0)?;
            mem.set_u32(cpu.esi.wrapping_sub(4), cpu.ebx)?;
            cpu.esi = add(cpu, cpu.esi, 0x90);
            cpu.edi = dec(cpu, cpu.edi);
            if cpu.edi != 0 {
                return construct_squad(cpu, mem, 8, 0x09_1ff2);
            }
            cpu.eax = get(cpu, mem, 0x8604)?;
            cpu.edi = logic(cpu, 0);
            logic(cpu, cpu.eax);
            if cpu.eax as i32 > 0 {
                cpu.ebx = get(cpu, mem, 0x860c)?;
                cpu.ebp = get(cpu, mem, 0x8608)?;
                cpu.ebp = sub(cpu, cpu.ebp, cpu.ebx);
                return deal_player(cpu, mem);
            }
            build_group(cpu, mem)
        }
        0x09_2057 => {
            cpu.eax = get(cpu, mem, 0x8604)?;
            cpu.edi = inc(cpu, cpu.edi);
            cpu.ebx = add(cpu, cpu.ebx, 4);
            cmp(cpu, cpu.edi, cpu.eax);
            if (cpu.edi as i32) < cpu.eax as i32 {
                return deal_player(cpu, mem);
            }
            build_group(cpu, mem)
        }
        0x09_2070 => {
            gather_group(cpu, mem)?;
            cpu.ebx = at(cpu, 0x12b0);
            mem.call(cpu, 0x09_1a00, 0x09_216f)
        }
        0x09_216f => {
            cpu.ecx = get(cpu, mem, 0x85f0)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.edx = at(cpu, 0x1c);
            push(cpu, mem, cpu.edx)?;
            cpu.edx = get(cpu, mem, 0x85f4)?;
            cpu.eax = at(cpu, 0x12b8);
            push(cpu, mem, cpu.eax)?;
            zero_low(cpu, |c| &mut c.ebx);
            mem.call(cpu, 0x09_1a30, 0x09_2192)
        }
        0x09_2192 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                cpu.edi = at(cpu, 0x391c);
                return mem.call(cpu, 0x09_1b30, 0x09_21a2);
            }
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            set_low(&mut cpu.eax, cpu.ebx as u8);
            cpu.ebx = pop(cpu, mem)?;
            leave(cpu, mem, 0x85d8, 0x2c)
        }
        0x09_21a2 => {
            let improve = mem.u8(at(cpu, 0x8610))?;
            set_low(&mut cpu.eax, improve);
            logic8(cpu, improve);
            if improve != 0 {
                cpu.edx = at(cpu, 0x12b4);
                cpu.eax = cpu.edi;
                return mem.call(cpu, 0x09_1b90, 0x09_21bb);
            }
            cpu.edi = at(cpu, 0x12b4);
            assign_teams(cpu, mem)
        }
        _ => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 == 0 {
                cpu.edi = at(cpu, 0x12b4);
            }
            assign_teams(cpu, mem)
        }
    }
}

/// Adds player EDI to its squad.
fn deal_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let squadded = mem.u8(at(cpu, 0x8600))?;
    set_low(&mut cpu.eax, squadded);
    logic8(cpu, squadded);
    if squadded != 0 {
        cpu.eax = mem.u32(cpu.ebx.wrapping_add(cpu.ebp))?;
    } else {
        cpu.eax = cpu.edi;
    }
    cpu.ecx = mem.u32(cpu.ebx)?;
    cpu.edx = cpu.eax.wrapping_mul(9);
    cpu.edx = shl(cpu, cpu.edx, 4);
    cpu.edx = at(cpu, cpu.edx.wrapping_add(0x9b0));
    cpu.esi = at(cpu, 0x10);
    put(cpu, mem, 0x14, cpu.edi)?;
    put(cpu, mem, 0x10, cpu.ecx)?;
    mem.call(cpu, 0x09_1580, 0x09_2057)
}

fn build_group(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = at(cpu, 0x18);
    push(cpu, mem, cpu.edx)?;
    mem.call(cpu, 0x09_1620, 0x09_2070)
}

/// Adds every squad with a player to the group at `[esp + 0x18]`, marking
/// those whose size is in the clan range.
fn gather_group(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.eax = logic(cpu, 0);
    put(cpu, mem, 0x10, cpu.eax)?;
    cpu.ebx = at(cpu, 0x9b8);
    loop {
        let players = mem.u32(cpu.ebx)?;
        cmp(cpu, players, 0);
        if players as i32 > 0 {
            add_to_group(cpu, mem)?;
        }
        cpu.eax = get(cpu, mem, 0x10)?;
        cpu.eax = inc(cpu, cpu.eax);
        cpu.ebx = add(cpu, cpu.ebx, 0x90);
        cmp(cpu, cpu.eax, 0x10);
        put(cpu, mem, 0x10, cpu.eax)?;
        if cpu.eax as i32 >= 0x10 {
            return Ok(());
        }
    }
}

/// The group's own inline `add_squad` of the squad whose count is at EBX.
fn add_to_group(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    mem.set_u32(cpu.ebx.wrapping_sub(4), cpu.eax)?;
    let ranged = mem.u8(at(cpu, 0x85f4))?;
    set_low(&mut cpu.eax, ranged);
    logic8(cpu, ranged);
    cpu.ebp = cpu.ebx.wrapping_sub(8);
    if ranged != 0 {
        cpu.eax = mem.u32(cpu.ebx)?;
        let least = get(cpu, mem, 0x85f8)?;
        cmp(cpu, cpu.eax, least);
        if cpu.eax as i32 >= least as i32 {
            let most = get(cpu, mem, 0x85fc)?;
            cmp(cpu, cpu.eax, most);
            if cpu.eax as i32 <= most as i32 {
                mem.set_u8(cpu.ebp, 1)?;
            }
        }
    }
    cpu.eax = get(cpu, mem, 0x18)?;
    cpu.edi = cpu.eax.wrapping_mul(9);
    cpu.edi = shl(cpu, cpu.edi, 4);
    cpu.edi = at(cpu, cpu.edi.wrapping_add(0x20));
    cpu.ecx = 0x24;
    cpu.esi = cpu.ebp;
    copy(cpu, mem)?;
    cpu.eax = get(cpu, mem, 0x18)?;
    cpu.ecx = get(cpu, mem, 0x928)?;
    cpu.eax = inc(cpu, cpu.eax);
    put(cpu, mem, 0x18, cpu.eax)?;
    cpu.esi = logic(cpu, 0);
    cpu.edx = cpu.ebx.wrapping_add(8);
    loop {
        let players = mem.u32(cpu.ebx)?;
        cmp(cpu, cpu.esi, players);
        if cpu.esi as i32 >= players as i32 {
            break;
        }
        add_to_combined(cpu, mem)?;
        cpu.esi = inc(cpu, cpu.esi);
        put(cpu, mem, 0x928, cpu.ecx)?;
        put(cpu, mem, 0x92c, cpu.edi)?;
        cpu.edx = add(cpu, cpu.edx, 8);
    }
    let clan = mem.u8(cpu.ebp)?;
    sub_flags(cpu, clan.into(), 0, 8);
    if clan != 0 {
        let clans = get(cpu, mem, 0x1c)?;
        put(cpu, mem, 0x1c, clans.wrapping_add(1))?;
        inc(cpu, clans);
    }
    Ok(())
}

/// The inline `add_player` of the player at EDX into the group's combined
/// squad, whose count is in ECX.
fn add_to_combined(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    logic(cpu, cpu.ecx);
    if cpu.ecx as i32 > 0 {
        cpu.eax = at(cpu, cpu.ecx.wrapping_mul(8).wrapping_add(0x928));
        loop {
            cpu.edi = mem.u32(cpu.eax)?;
            let skill = mem.u32(cpu.edx)?;
            cmp(cpu, cpu.edi, skill);
            if cpu.edi as i32 >= skill as i32 {
                break;
            }
            mem.set_u32(cpu.eax.wrapping_add(8), cpu.edi)?;
            cpu.edi = mem.u32(cpu.eax.wrapping_add(4))?;
            mem.set_u32(cpu.eax.wrapping_add(0xc), cpu.edi)?;
            cpu.ecx = dec(cpu, cpu.ecx);
            cpu.eax = sub(cpu, cpu.eax, 8);
            logic(cpu, cpu.ecx);
            if cpu.ecx as i32 <= 0 {
                break;
            }
        }
    }
    let slot = cpu.ecx.wrapping_mul(8);
    cpu.eax = mem.u32(cpu.edx)?;
    put(cpu, mem, slot.wrapping_add(0x930), cpu.eax)?;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(4))?;
    put(cpu, mem, slot.wrapping_add(0x934), cpu.eax)?;
    cpu.ecx = get(cpu, mem, 0x928)?;
    cpu.eax = mem.u32(cpu.edx)?;
    cpu.edi = get(cpu, mem, 0x92c)?;
    cpu.ecx = inc(cpu, cpu.ecx);
    cpu.edi = add(cpu, cpu.edi, cpu.eax);
    Ok(())
}

/// Writes each player's team from the teams at EDI.
fn assign_teams(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.edi)?;
    cpu.edx = logic(cpu, 0);
    logic(cpu, cpu.eax);
    if cpu.eax as i32 > 0 {
        cpu.esi = cpu.edi.wrapping_add(0x920);
        loop {
            cpu.ecx = logic(cpu, 0);
            cpu.eax = cpu.esi;
            loop {
                let players = mem.u32(cpu.esi.wrapping_sub(0xc))?;
                cmp(cpu, cpu.ecx, players);
                if cpu.ecx as i32 >= players as i32 {
                    break;
                }
                cpu.ebx = mem.u32(cpu.eax)?;
                cpu.ebp = get(cpu, mem, 0x8614)?;
                cpu.ecx = inc(cpu, cpu.ecx);
                mem.set_u32(cpu.ebp.wrapping_add(cpu.ebx.wrapping_mul(4)), cpu.edx)?;
                cpu.eax = add(cpu, cpu.eax, 8);
            }
            cpu.eax = mem.u32(cpu.edi)?;
            cpu.edx = inc(cpu, cpu.edx);
            cpu.esi = add(cpu, cpu.esi, 0x998);
            cmp(cpu, cpu.edx, cpu.eax);
            if cpu.edx as i32 >= cpu.eax as i32 {
                break;
            }
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    set_low(&mut cpu.eax, 1);
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem, 0x85d8, 0x2c)
}

#[cfg(test)]
mod tests;
