//! `network_session`'s state that runs with no network: the matchmaking state
//! setters, the session's construction and local resets, its host and election
//! bookkeeping, and the lookups over its peers, players and reservations.
//! Nothing here sends, joins or authenticates; the clock, the disconnect and
//! the player removal stay guest calls.
//! See docs/recompiler/emit/lift-pruning.md.
//!
//! A body runs from its entry (step 0) or from the continuation after one of
//! its calls, numbered in address order.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, imul, pop, push};

pub(crate) const FEATURE: &str = "host:offline_session_methods";
pub(crate) const NAME: &str = "Offline session method";

type Outcome = Result<TransferAbi, GuestFault>;
type Run = fn(At, &mut CpuAbi, &mut Guest) -> Outcome;

struct Site {
    entry: u32,
    /// The retail body's length and fingerprint.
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

/// Where a body runs from.
#[derive(Clone, Copy)]
struct At {
    site: &'static Site,
    step: usize,
}

impl At {
    /// Calls `target`, continuing at `step`.
    fn call(self, cpu: &mut CpuAbi, mem: &mut Guest, target: u32, step: usize) -> Outcome {
        mem.call(cpu, target, self.site.resumes[step - 1])
    }
}

// In address order.
#[rustfmt::skip]
static SITES: [Site; 39] = [
    site(0x05_99f0, 51, 0xec73_55c1_9856_7655, gathering_waiting_to_start, &[]),
    site(0x05_9a30, 126, 0xa1a5_a9c8_0047_76bf, searching, &[]),
    site(0x05_9ab0, 27, 0xbabf_c1fa_c91b_1b29, gathering_waiting_for_map_load, &[]),
    site(0x05_9ad0, 242, 0x5fe4_ab66_6d35_efd9, initialize_session, &[]),
    site(0x05_a2e0, 94, 0x72a6_7b14_4831_306e, handle_removed_peers, &[]),
    site(0x05_a600, 23, 0xa6ee_36f7_200a_df2e, session_id, &[]),
    site(0x05_a6a0, 61, 0xf7e0_a651_8528_ede5, observing_channel, &[]),
    site(0x05_af50, 27, 0xe079_2169_5060_0c9d, membership_is_locked, &[]),
    site(0x05_b080, 35, 0x5cc9_84d5_cc41_4970, matchmaking_composition, &[]),
    site(0x05_bec0, 67, 0x9903_b7e5_9068_c189, stop_countdown_timer, &[0x05_befe]),
    site(0x05_c190, 42, 0xe2f6_7f06_9e0d_ff71, remote_join_data_valid, &[]),
    site(0x05_c490, 66, 0xe76e_8c96_7543_429f, set_maximum_player_count, &[]),
    site(0x05_c8f0, 70, 0x3541_f097_be00_0abe, waiting_for_host_connection, &[]),
    site(0x05_c940, 70, 0xe25b_13d4_7754_f633, join_abort_in_progress, &[]),
    site(0x05_c990, 72, 0xcd7b_fd92_d2df_227d, join_abort_successful, &[]),
    site(0x05_df30, 243, 0x4c9e_fd6b_4566_a8f8, apply_countdown_timer, &[]),
    site(0x05_f6f0, 110, 0x6ca5_2fbd_0180_0e7b, peer_from_unique_identifier, &[]),
    site(0x05_f810, 122, 0xa4f2_0590_d125_d078, all_players_are_present, &[0x05_f867]),
    site(0x05_f890, 97, 0xc774_e453_e59a_8802, player_from_identifier, &[]),
    site(0x05_f900, 109, 0x8730_36ba_f841_dc40, create_local_peer, &[0x05_f965]),
    site(0x05_f970, 189, 0x99c6_a93d_174a_f6ff, disconnect_local_peer, &[]),
    site(0x06_01e0, 31, 0x664c_34cc_91b4_b69e, remove_player_authoritative, &[0x06_01e9]),
    site(0x06_0fa0, 163, 0xbea9_aef2_f34d_a48f, reset_local_host_state, &[]),
    site(0x06_16b0, 38, 0x6d91_8903_0961_fcd2, change_state_dead, &[]),
    site(0x06_16e0, 221, 0xc43b_08ea_ddc6_e443, change_state_election, &[0x06_1711, 0x06_1723, 0x06_173c]),
    site(0x06_1950, 89, 0x3b7d_98cb_692a_0b6c, handoff_remove_peer, &[0x06_19a2]),
    site(0x06_2b70, 161, 0xcde7_2cba_4939_4b81, initial_election_decision, &[]),
    site(0x06_2c20, 125, 0x6546_bbfb_6c9b_6538, update_decision_connectivity, &[0x06_2c60, 0x06_2c86]),
    site(0x06_2ca0, 123, 0x706a_11fd_3b87_0d66, update_decision_agreement, &[0x06_2caf, 0x06_2cdb, 0x06_2cef]),
    site(0x06_2de0, 79, 0x30e3_9992_2435_d444, update_reservations, &[0x06_2e18]),
    site(0x06_2f40, 88, 0x2db0_786c_3e18_5d54, find_reservation, &[]),
    site(0x06_2fa0, 63, 0xc95b_ec88_7e60_1580, remove_player_reservations, &[]),
    site(0x06_3190, 82, 0xdf2e_478b_42ef_6955, find_player, &[]),
    site(0x06_3280, 81, 0xe3ac_f010_9c7b_09d1, find_clan, &[]),
    site(0x06_3510, 57, 0xfc20_8912_91f5_6b97, find_players, &[0x06_3531]),
    site(0x06_3ba0, 90, 0x70f8_2f59_3711_f638, find_peer, &[]),
    site(0x06_3c00, 77, 0xf1cf_971d_d5f4_97eb, add_connected_peer, &[0x06_3c0c]),
    site(0x06_3c50, 77, 0xd5d4_4ce0_fba3_29b7, add_agreeing_peer, &[0x06_3c5c]),
    site(0x06_3ca0, 85, 0xceb5_ee82_995c_71c3, count_peers, &[]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees and tail targets outside this module, which the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES.into_iter().map(|(target, _)| target)
}

const CLOCK: u32 = 0x33_14b0;
const DISCONNECT: u32 = 0x05_a520;
const REMOVE_PLAYER: u32 = 0x06_0200;
/// With the bytes of arguments each pops.
const CALLEES: [(u32, u32); 3] = [(CLOCK, 0), (DISCONNECT, 0), (REMOVE_PLAYER, 4)];

/// The session's mode: below 3 it is not a member, 3 and 4 it joins, 5 to 8 it
/// hosts.
const STATE: u32 = 0x741c;
/// The counter a change to the replicated parameters bumps.
const UPDATES: u32 = 0x4978;
/// Whether `0x51054c` holds the time, over asking the clock.
const TIME_FROZEN: u32 = 0x51_0548;
const FROZEN_TIME: u32 = 0x51_054c;

const CF: u32 = 1;
const PF: u32 = 1 << 2;
const AF: u32 = 1 << 4;
const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const DF: u32 = 1 << 10;
const OF: u32 = 1 << 11;
const STATUS: u32 = CF | PF | AF | ZF | SF | OF;

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

/// `test`, `and`, `or` and `xor` on `width` bits.
fn logic(cpu: &mut CpuAbi, result: u32, width: u32) -> u32 {
    let extend = 32 - width;
    logic_flags(cpu, ((result << extend) as i32 >> extend) as u32);
    result & (u32::MAX >> extend)
}

fn test8(cpu: &mut CpuAbi, value: u32) -> bool {
    logic(cpu, value, 8) != 0
}

fn zero(cpu: &mut CpuAbi) -> u32 {
    logic(cpu, 0, 32)
}

fn low8(register: u32, value: u32) -> u32 {
    register & 0xffff_ff00 | value & 0xff
}

fn low16(register: u32, value: u32) -> u32 {
    register & 0xffff_0000 | value & 0xffff
}

/// `mov al, 1`.
fn yes(cpu: &mut CpuAbi) {
    cpu.eax = low8(cpu.eax, 1);
}

/// `xor al, al`.
fn no(cpu: &mut CpuAbi) {
    logic(cpu, 0, 8);
    cpu.eax = low8(cpu.eax, 0);
}

/// `inc`: every status flag but CF, whose value and validity it keeps.
fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    let (carry, defined) = (cpu.eflags & CF, cpu.eflags_defined & CF);
    add_flags(cpu, a, 1);
    cpu.eflags = cpu.eflags & !CF | carry;
    cpu.eflags_defined = cpu.eflags_defined & !CF | defined;
    a.wrapping_add(1)
}

// INC on memory commits its flags only once the write succeeds.
fn inc_word(cpu: &mut CpuAbi, mem: &mut Guest, addr: u32) -> Result<(), GuestFault> {
    let old = mem.u32(addr)?;
    mem.set_u32(addr, old.wrapping_add(1))?;
    inc(cpu, old);
    Ok(())
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

/// `shl r, cl`. A zero count leaves the flags; OF is defined only for one.
fn shl(cpu: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return a;
    }
    let result = a << count;
    let carry = (a >> (32 - count)) & 1;
    let mut flags = u32::from(result == 0) * ZF
        | (result >> 31) * SF
        | u32::from((result as u8).count_ones() % 2 == 0) * PF
        | carry * CF;
    let mut defined = CF | PF | ZF | SF;
    if count == 1 {
        flags |= ((result >> 31) ^ carry) * OF;
        defined |= OF;
    }
    cpu.eflags = cpu.eflags & !STATUS | flags;
    cpu.eflags_defined = cpu.eflags_defined & !STATUS | defined;
    result
}

/// How far a string instruction steps, by the direction flag.
fn step(cpu: &CpuAbi, size: u32) -> u32 {
    if cpu.eflags & DF != 0 {
        size.wrapping_neg()
    } else {
        size
    }
}

fn read(mem: &Guest, at: u32, size: u32) -> Result<u32, GuestFault> {
    let mut bytes = [0; 4];
    mem.read_bytes(at, &mut bytes[..size as usize], 1)?;
    Ok(u32::from_le_bytes(bytes))
}

fn set_byte(mem: &mut Guest, at: u32, value: u32) -> Result<(), GuestFault> {
    mem.write(at, [value as u8])
}

fn set_word(mem: &mut Guest, at: u32, value: u32) -> Result<(), GuestFault> {
    mem.write(at, (value as u16).to_le_bytes())
}

/// `rep stosd`.
fn rep_stosd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(step(cpu, 4));
        cpu.ecx -= 1;
    }
    Ok(())
}

/// `lea edi, [at]; mov ecx, count; rep stosd`.
fn fill(cpu: &mut CpuAbi, mem: &mut Guest, at: u32, count: u32) -> Result<(), GuestFault> {
    cpu.edi = at;
    cpu.ecx = count;
    rep_stosd(cpu, mem)
}

/// `rep movsd`.
fn rep_movsd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    while cpu.ecx != 0 {
        let value = mem.u32(cpu.esi)?;
        mem.set_u32(cpu.edi, value)?;
        cpu.esi = cpu.esi.wrapping_add(step(cpu, 4));
        cpu.edi = cpu.edi.wrapping_add(step(cpu, 4));
        cpu.ecx -= 1;
    }
    Ok(())
}

/// `repe cmps` of `size` bytes, and whether the last pair compared matched.
fn repe_cmps(cpu: &mut CpuAbi, mem: &Guest, size: u32) -> Result<bool, GuestFault> {
    let mut equal = cpu.eflags & ZF != 0;
    while cpu.ecx != 0 {
        let (a, b) = (read(mem, cpu.esi, size)?, read(mem, cpu.edi, size)?);
        sub_flags(cpu, a, b, 8 * size);
        cpu.esi = cpu.esi.wrapping_add(step(cpu, size));
        cpu.edi = cpu.edi.wrapping_add(step(cpu, size));
        cpu.ecx -= 1;
        equal = a == b;
        if !equal {
            break;
        }
    }
    Ok(equal)
}

/// The dword `offset` bytes above ESP.
fn stack(cpu: &CpuAbi, mem: &Guest, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(cpu.esp.wrapping_add(offset))
}

fn set_stack(cpu: &CpuAbi, mem: &mut Guest, offset: u32, value: u32) -> Result<(), GuestFault> {
    mem.set_u32(cpu.esp.wrapping_add(offset), value)
}

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Outside,
    Joining,
    Hosting,
}

/// The range test over the mode, then the four hosting compares.
fn role(cpu: &mut CpuAbi, state: u32) -> Role {
    cmp(cpu, state, 2);
    if state as i32 <= 2 {
        return Role::Outside;
    }
    cmp(cpu, state, 8);
    if state as i32 > 8 {
        return Role::Outside;
    }
    for hosting in 5..=8 {
        cmp(cpu, state, hosting);
        if state == hosting {
            return Role::Hosting;
        }
    }
    Role::Joining
}

/// The range test alone.
fn member(cpu: &mut CpuAbi, state: u32) -> bool {
    cmp(cpu, state, 2);
    if state as i32 <= 2 {
        return false;
    }
    cmp(cpu, state, 8);
    state as i32 <= 8
}

/// The frozen time into EAX; `false` to ask the clock instead.
fn frozen_time(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.eax = low8(cpu.eax, read(mem, TIME_FROZEN, 1)?);
    let frozen = test8(cpu, cpu.eax);
    if frozen {
        cpu.eax = mem.u32(FROZEN_TIME)?;
    }
    Ok(frozen)
}

/// A matchmaking state: `kind` over six cleared counts, at EAX.
fn matchmaking_state(cpu: &CpuAbi, mem: &mut Guest, kind: u32) -> Result<(), GuestFault> {
    for offset in (4..=0x18).step_by(4) {
        mem.set_u32(cpu.eax.wrapping_add(offset), 0)?;
    }
    mem.set_u32(cpu.eax, kind)
}

/// The waiting states' one count, EDX held to `0..=0x3ff`.
fn waiting(cpu: &mut CpuAbi, mem: &mut Guest, kind: u32, at: u32) -> Outcome {
    cpu.ecx = zero(cpu);
    cmp(cpu, cpu.edx, cpu.ecx);
    matchmaking_state(cpu, mem, kind)?;
    let mut count = cpu.ecx;
    if cpu.edx as i32 >= 0 {
        cmp(cpu, cpu.edx, 0x3ff);
        if cpu.edx as i32 <= 0x3ff {
            count = cpu.edx;
        } else {
            cpu.ecx = 0x3ff;
            count = 0x3ff;
        }
    }
    mem.set_u32(cpu.eax.wrapping_add(at), count)?;
    mem.ret(cpu, 0)
}

fn gathering_waiting_to_start(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    waiting(cpu, mem, 3, 0x18)
}

/// `value` held to `0..=limit` into EDX, after `cmp value, 0`.
fn held(cpu: &mut CpuAbi, value: u32, limit: u32) {
    if (value as i32) < 0 {
        cpu.edx = zero(cpu);
    } else {
        cmp(cpu, value, limit);
        cpu.edx = if value as i32 > limit as i32 {
            limit
        } else {
            value
        };
    }
}

fn searching(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = stack(cpu, mem, 4)?;
    cpu.ecx = zero(cpu);
    cmp(cpu, cpu.edx, cpu.ecx);
    matchmaking_state(cpu, mem, 1)?;
    held(cpu, cpu.edx, 0xf);
    for (at, value, limit) in [(4, cpu.esi, 0xf), (8, cpu.edi, 0x3f)] {
        cmp(cpu, value, cpu.ecx);
        mem.set_u32(cpu.eax.wrapping_add(at), cpu.edx)?;
        held(cpu, value, limit);
    }
    cmp(cpu, cpu.ebx, cpu.ecx);
    mem.set_u32(cpu.eax.wrapping_add(0xc), cpu.edx)?;
    let mut last = cpu.ecx;
    if cpu.ebx as i32 >= 0 {
        cmp(cpu, cpu.ebx, 0x3ff);
        if cpu.ebx as i32 <= 0x3ff {
            last = cpu.ebx;
        } else {
            cpu.ecx = 0x3ff;
            last = 0x3ff;
        }
    }
    mem.set_u32(cpu.eax.wrapping_add(0x10), last)?;
    mem.ret(cpu, 4)
}

fn gathering_waiting_for_map_load(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = zero(cpu);
    matchmaking_state(cpu, mem, 4)?;
    mem.ret(cpu, 0)
}

/// Builds session ESI-th of the table at EAX, in EDX, over the manager in ECX.
fn initialize_session(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let session = cpu.edx;
    let at = |offset: u32| session.wrapping_add(offset);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = stack(cpu, mem, 0x10)?;
    push(cpu, mem, cpu.edi)?;
    for (argument, offset) in [(0x18, 0x14), (0x1c, 0x38), (0x20, 4)] {
        cpu.edi = stack(cpu, mem, argument)?;
        mem.set_u32(at(offset), cpu.edi)?;
    }
    mem.set_u32(at(8), cpu.ecx)?;
    mem.set_u32(at(0xc), cpu.eax)?;
    mem.set_u32(at(0x10), cpu.esi)?;
    mem.set_u32(cpu.eax.wrapping_add(cpu.esi.wrapping_mul(4)), session)?;
    cpu.eax = mem.u32(at(0x10))?;
    cpu.esi = logic(cpu, u32::MAX, 32);
    cpu.eax = cpu.eax.wrapping_mul(9);
    let slot = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4));
    mem.set_u32(slot.wrapping_add(0x18), cpu.esi)?;
    mem.set_u32(slot.wrapping_add(0x1c), cpu.esi)?;
    mem.set_u32(slot.wrapping_add(0x14), session)?;
    cpu.eax = zero(cpu);
    mem.set_u32(at(0x18), cpu.esi)?;
    mem.set_u32(at(0x40), cpu.esi)?;
    set_byte(mem, at(0x48), 0)?;
    cpu.ebp = at(0x4c);
    cpu.edi = cpu.ebp;
    cpu.ebx = at(0x24e0);
    cpu.ecx = 0x925;
    rep_stosd(cpu, mem)?;
    fill(cpu, mem, cpu.ebx, 0x925)?;
    mem.set_u32(cpu.ebx, cpu.esi)?;
    mem.set_u32(cpu.ebp, cpu.esi)?;
    cpu.ebx = at(0x4978);
    cpu.edi = cpu.ebx;
    cpu.ebp = at(0x5e28);
    cpu.ecx = 0x52c;
    rep_stosd(cpu, mem)?;
    fill(cpu, mem, cpu.ebp, 0x52c)?;
    mem.set_u32(cpu.ebx, cpu.esi)?;
    cpu.ebx = zero(cpu);
    mem.set_u32(cpu.ebp, cpu.esi)?;
    mem.set_u32(at(STATE), cpu.ebx)?;
    mem.set_u32(at(0x72d8), cpu.esi)?;
    mem.set_u32(at(0x7618), cpu.ebx)?;
    fill(cpu, mem, at(0x72dc), 0x50)?;
    fill(cpu, mem, at(0x761c), 0xd)?;
    mem.set_u32(at(0x7650), cpu.ebx)?;
    mem.set_u32(at(0x7654), cpu.esi)?;
    mem.set_u32(at(0x7658), cpu.esi)?;
    fill(cpu, mem, at(0x7668), 0x90)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.set_u32(at(0x78a8), cpu.ebx)?;
    set_byte(mem, at(0x78ac), cpu.ebx)?;
    yes(cpu);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0x10)
}

/// Drops the flag at `+0x765c` once no local peer is still marked.
fn handle_removed_peers(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let session = cpu.edx;
    let at = |offset: u32| session.wrapping_add(offset);
    push(cpu, mem, cpu.ecx)?;
    cpu.eax = mem.u32(at(STATE))?;
    match role(cpu, cpu.eax) {
        Role::Joining => mem.set_u32(cpu.esp, cpu.eax)?,
        Role::Outside => {}
        Role::Hosting => {
            cpu.eax = low8(cpu.eax, read(mem, at(0x765c), 1)?);
            if test8(cpu, cpu.eax) {
                cpu.ecx = mem.u32(at(0x54))?;
                cpu.eax = zero(cpu);
                logic(cpu, cpu.ecx, 32);
                push(cpu, mem, cpu.ebx)?;
                let mut marked = false;
                if cpu.ecx as i32 > 0 {
                    cpu.ecx = at(0x72de);
                    loop {
                        let mark = read(mem, cpu.ecx, 1)?;
                        sub_flags(cpu, mark, 0, 8);
                        if mark != 0 {
                            marked = true;
                            break;
                        }
                        cpu.ebx = mem.u32(at(0x54))?;
                        cpu.eax = inc(cpu, cpu.eax);
                        cpu.ecx = add(cpu, cpu.ecx, 0x14);
                        cmp(cpu, cpu.eax, cpu.ebx);
                        if cpu.eax as i32 >= cpu.ebx as i32 {
                            break;
                        }
                    }
                }
                if !marked {
                    set_byte(mem, at(0x765c), 0)?;
                }
                cpu.ebx = pop(cpu, mem)?;
            }
        }
    }
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn session_id(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(STATE))?;
    cpu.eax = zero(cpu);
    if logic(cpu, cpu.edx, 32) != 0 {
        cpu.edx = low8(cpu.edx, read(mem, cpu.ecx.wrapping_add(0x24), 1)?);
        if test8(cpu, cpu.edx) {
            cpu.eax = cpu.ecx.wrapping_add(0x1c);
        }
    }
    mem.ret(cpu, 0)
}

/// AL whether any of the sixteen slots at EAX observes channel EDX.
fn observing_channel(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = logic(cpu, u32::MAX, 32);
    cmp(cpu, cpu.edx, u32::MAX);
    if cpu.edx != u32::MAX {
        cpu.ecx = zero(cpu);
        cpu.eax = add(cpu, cpu.eax, 0x72e0);
        push(cpu, mem, cpu.ebx)?;
        loop {
            cpu.ebx = low8(cpu.ebx, read(mem, cpu.eax.wrapping_sub(4), 1)?);
            if test8(cpu, cpu.ebx) {
                let channel = mem.u32(cpu.eax)?;
                cmp(cpu, channel, cpu.edx);
                if channel == cpu.edx {
                    cpu.esi = cpu.ecx;
                    break;
                }
            }
            cpu.ecx = inc(cpu, cpu.ecx);
            cpu.eax = add(cpu, cpu.eax, 0x14);
            cmp(cpu, cpu.ecx, 0x10);
            if cpu.ecx as i32 >= 0x10 {
                break;
            }
        }
        cpu.ebx = pop(cpu, mem)?;
    }
    cpu.eax = zero(cpu);
    cmp(cpu, cpu.esi, u32::MAX);
    cpu.eax = u32::from(cpu.esi != u32::MAX);
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn membership_is_locked(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.eax.wrapping_add(STATE))?;
    for locked in [7, 6, 8] {
        cmp(cpu, cpu.eax, locked);
        if cpu.eax == locked {
            yes(cpu);
            return mem.ret(cpu, 0);
        }
    }
    no(cpu);
    mem.ret(cpu, 0)
}

fn matchmaking_composition(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(STATE))?;
    cpu.eax = zero(cpu);
    if member(cpu, cpu.ecx) {
        cpu.ecx = low8(cpu.ecx, read(mem, cpu.edx.wrapping_add(0x49fd), 1)?);
        if test8(cpu, cpu.ecx) {
            cpu.eax = cpu.edx.wrapping_add(0x4a00);
        }
    }
    mem.ret(cpu, 0)
}

fn stop_countdown_timer(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step != 0 {
        yes(cpu);
        cpu.edi = pop(cpu, mem)?;
        cpu.ecx = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    push(cpu, mem, cpu.ecx)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(STATE))?;
    no(cpu);
    match role(cpu, cpu.edx) {
        Role::Joining => mem.set_u32(cpu.esp, cpu.edx)?,
        Role::Outside => {}
        Role::Hosting => {
            cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x50))?;
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, 0)?;
            push(cpu, mem, cpu.eax)?;
            cpu.edi = zero(cpu);
            cpu.eax = zero(cpu);
            cpu.edx = low8(cpu.edx, logic(cpu, 0, 8));
            return at.call(cpu, mem, 0x05_df30, 1);
        }
    }
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// AL whether the join data at EAX names another session.
fn remote_join_data_valid(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(STATE))?;
    logic(cpu, cpu.ecx, 32);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.eax;
    yes(cpu);
    if cpu.ecx != 0 && logic(cpu, cpu.esi, 32) != 0 {
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.edx.wrapping_add(0x1c);
        cpu.esi = add(cpu, cpu.esi, 4);
        cpu.ecx = 2;
        cpu.edx = zero(cpu);
        let same = repe_cmps(cpu, mem, 4)?;
        cpu.edi = pop(cpu, mem)?;
        if same {
            no(cpu);
        }
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn set_maximum_player_count(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(STATE))?;
    no(cpu);
    match role(cpu, cpu.ecx) {
        Role::Joining => set_stack(cpu, mem, 4, cpu.ecx)?,
        Role::Outside => {}
        Role::Hosting => {
            cpu.eax = stack(cpu, mem, 4)?;
            mem.set_u32(cpu.edx.wrapping_add(0x4994), cpu.eax)?;
            inc_word(cpu, mem, cpu.edx.wrapping_add(UPDATES))?;
            yes(cpu);
        }
    }
    mem.ret(cpu, 4)
}

/// The tail of the two identifier waits: the length at EDI's `+0x12` and the
/// one in AX, then the bytes at ESI and EDI. ECX holds EDI's length.
fn same_identifier(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    sub_flags(cpu, cpu.eax, cpu.ecx, 16);
    cpu.edx = if cpu.eax as i16 <= cpu.ecx as i16 {
        cpu.eax
    } else {
        cpu.ecx
    };
    logic(cpu, cpu.eax, 16);
    if cpu.eax as i16 <= 0 {
        return Ok(false);
    }
    sub_flags(cpu, cpu.eax, cpu.ecx, 16);
    if cpu.eax & 0xffff != cpu.ecx & 0xffff {
        return Ok(false);
    }
    cpu.ecx = cpu.edx as i16 as u32;
    cpu.eax = zero(cpu);
    repe_cmps(cpu, mem, 1)
}

/// AL whether the session is in `state` and its pending identifier, at
/// `held`, is the one at EAX.
fn waiting_for(cpu: &mut CpuAbi, mem: &mut Guest, state: u32, held: u32) -> Outcome {
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(STATE))?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.eax;
    no(cpu);
    cmp(cpu, cpu.edx, state);
    if cpu.edx == state {
        cpu.eax = low16(cpu.eax, read(mem, cpu.esi.wrapping_add(0x12), 2)?);
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.ecx.wrapping_add(held);
        cpu.ecx = zero(cpu);
        cpu.ecx = read(mem, cpu.edi.wrapping_add(0x12), 2)?;
        if same_identifier(cpu, mem)? {
            yes(cpu);
        } else {
            no(cpu);
        }
        cpu.edi = pop(cpu, mem)?;
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn waiting_for_host_connection(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    waiting_for(cpu, mem, 1, 0x7448)
}

fn join_abort_in_progress(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    waiting_for(cpu, mem, 2, 0x7444)
}

/// Disconnects the session at EAX when the abort it waits on is ECX's.
fn join_abort_successful(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.ecx;
    let state = mem.u32(cpu.eax.wrapping_add(STATE))?;
    cmp(cpu, state, 2);
    if state == 2 {
        cpu.ecx = low16(cpu.ecx, read(mem, cpu.esi.wrapping_add(0x12), 2)?);
        push(cpu, mem, cpu.ebx)?;
        cpu.edx = zero(cpu);
        cpu.edx = read(mem, cpu.eax.wrapping_add(0x7456), 2)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.eax.wrapping_add(0x7444);
        sub_flags(cpu, cpu.ecx, cpu.edx, 16);
        cpu.ebx = if cpu.ecx as i16 <= cpu.edx as i16 {
            cpu.ecx
        } else {
            cpu.edx
        };
        logic(cpu, cpu.ecx, 16);
        let mut matched = false;
        if cpu.ecx as i16 > 0 {
            sub_flags(cpu, cpu.ecx, cpu.edx, 16);
            if cpu.ecx & 0xffff == cpu.edx & 0xffff {
                cpu.ecx = cpu.ebx as i16 as u32;
                cpu.edx = zero(cpu);
                matched = repe_cmps(cpu, mem, 1)?;
            }
        }
        cpu.edi = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        if matched {
            cpu.esi = pop(cpu, mem)?;
            return Ok(TransferAbi::jump(DISCONNECT));
        }
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Sets the session ECX's countdown: DL whether to delay, EDI the reason, EAX
/// the time, then the player and, for reason 1, twelve bytes naming them.
fn apply_countdown_timer(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let session = cpu.ecx;
    let at = |offset: u32| session.wrapping_add(offset);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = stack(cpu, mem, 0xc)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.eax;
    cpu.ebx = low8(cpu.ebx, cpu.edx);
    cpu.edx = low8(cpu.edx, logic(cpu, 0, 8));
    no(cpu);
    let host = mem.u32(at(0x50))?;
    cmp(cpu, cpu.ebp, host);
    if cpu.ebp != host {
        cpu.ebx = low8(cpu.ebx, read(mem, at(0x49a8), 1)?);
    }
    cpu.ebp = mem.u32(at(0x49b0))?;
    if logic(cpu, cpu.ebp, 32) != 0 {
        let until = mem.u32(at(0x49b4))?;
        cmp(cpu, until, cpu.esi);
        if until as i32 > cpu.esi as i32 {
            cpu.eax = zero(cpu);
            mem.set_u32(at(0x49b0), 0)?;
            mem.set_u32(at(0x49b4), u32::MAX)?;
            cpu.ebp = at(0x49b8);
            for offset in [0, 4, 8] {
                mem.set_u32(cpu.ebp.wrapping_add(offset), cpu.eax)?;
            }
            inc_word(cpu, mem, at(UPDATES))?;
            yes(cpu);
        }
    }
    if logic(cpu, cpu.edi, 32) != 0 && test8(cpu, cpu.ebx) {
        let delayed = read(mem, at(0x49a8), 1)?;
        sub_flags(cpu, delayed, 0, 8);
        if delayed != 0 {
            cpu.edx = low8(cpu.edx, 1);
        }
    }
    let delayed = read(mem, at(0x49a8), 1)?;
    sub_flags(cpu, delayed, cpu.ebx, 8);
    let mut same = delayed == cpu.ebx & 0xff;
    for (offset, value) in [(0x49ac, cpu.esi), (0x49b0, cpu.edi)] {
        if same {
            let current = mem.u32(at(offset))?;
            cmp(cpu, current, value);
            same = current == value;
        }
    }
    if !same {
        let delay = test8(cpu, cpu.edx);
        set_byte(mem, at(0x49a8), cpu.ebx)?;
        mem.set_u32(at(0x49ac), cpu.esi)?;
        let mut named = false;
        if delay {
            cmp(cpu, cpu.edi, 1);
            mem.set_u32(at(0x49b0), cpu.edi)?;
            mem.set_u32(at(0x49b4), cpu.esi)?;
            if cpu.edi == 1 {
                cpu.eax = stack(cpu, mem, 0x14)?;
                cpu.esi = mem.u32(cpu.eax)?;
                cpu.edx = at(0x49b8);
                mem.set_u32(cpu.edx, cpu.esi)?;
                cpu.esi = mem.u32(cpu.eax.wrapping_add(4))?;
                mem.set_u32(cpu.edx.wrapping_add(4), cpu.esi)?;
                cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
                mem.set_u32(cpu.edx.wrapping_add(8), cpu.eax)?;
                named = true;
            }
        } else {
            mem.set_u32(at(0x49b0), 0)?;
            mem.set_u32(at(0x49b4), u32::MAX)?;
        }
        if !named {
            cpu.edx = zero(cpu);
            cpu.eax = at(0x49b8);
            for offset in [0, 4, 8] {
                mem.set_u32(cpu.eax.wrapping_add(offset), cpu.edx)?;
            }
        }
        inc_word(cpu, mem, at(UPDATES))?;
        yes(cpu);
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// The peer, of the session at ECX, with the six byte identifier argument.
fn peer_from_unique_identifier(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(STATE))?;
    sub_flags(cpu, cpu.esp, 8, 32);
    cpu.esp = cpu.esp.wrapping_sub(8);
    cpu.eax = logic(cpu, u32::MAX, 32);
    if logic(cpu, cpu.edx, 32) != 0 {
        let version = mem.u32(cpu.ecx.wrapping_add(0x4c))?;
        cmp(cpu, version, cpu.eax);
        if version != cpu.eax {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = mem.u32(cpu.ecx.wrapping_add(0x54))?;
            cpu.edx = zero(cpu);
            if logic(cpu, cpu.ebp, 32) != 0 && cpu.ebp as i32 > 0 {
                push(cpu, mem, cpu.ebx)?;
                push(cpu, mem, cpu.esi)?;
                cpu.ebx = cpu.ecx.wrapping_add(0x62);
                push(cpu, mem, cpu.edi)?;
                let found = loop {
                    cpu.edi = stack(cpu, mem, 0x1c)?;
                    cpu.eax = cpu.ebx;
                    cpu.ecx = mem.u32(cpu.eax)?;
                    cpu.eax = low16(cpu.eax, read(mem, cpu.eax.wrapping_add(4), 2)?);
                    set_stack(cpu, mem, 0x10, cpu.ecx)?;
                    set_word(mem, cpu.esp.wrapping_add(0x14), cpu.eax)?;
                    cpu.ecx = 3;
                    cpu.esi = cpu.esp.wrapping_add(0x10);
                    cpu.eax = zero(cpu);
                    if repe_cmps(cpu, mem, 2)? {
                        break true;
                    }
                    cpu.edx = inc(cpu, cpu.edx);
                    cpu.ebx = add(cpu, cpu.ebx, 0x10c);
                    cmp(cpu, cpu.edx, cpu.ebp);
                    if cpu.edx as i32 >= cpu.ebp as i32 {
                        break false;
                    }
                };
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                if found {
                    cpu.eax = cpu.edx;
                    cpu.ebx = pop(cpu, mem)?;
                } else {
                    cpu.ebx = pop(cpu, mem)?;
                    cpu.eax = logic(cpu, u32::MAX, 32);
                }
            }
            cpu.ebp = pop(cpu, mem)?;
        }
    }
    cpu.esp = add(cpu, cpu.esp, 8);
    mem.ret(cpu, 4)
}

/// AL whether every peer of the session at `[esp+4]` finds each player of the
/// session at ECX.
fn all_players_are_present(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut answered = at.step != 0;
    if !answered {
        cpu.edx = stack(cpu, mem, 4)?;
        cpu.edx = mem.u32(cpu.edx.wrapping_add(STATE))?;
        no(cpu);
        if !member(cpu, cpu.edx) {
            return mem.ret(cpu, 4);
        }
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(STATE))?;
        if !member(cpu, cpu.edx) {
            return mem.ret(cpu, 4);
        }
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = mem.u32(cpu.ecx.wrapping_add(0x111c))?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.ebx = low8(cpu.ebx, 1);
        cpu.esi = zero(cpu);
        cpu.edi = cpu.ecx.wrapping_add(0x1120);
    }
    let present = loop {
        if answered {
            answered = false;
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax == u32::MAX {
                break false;
            }
        } else {
            cpu.eax = 1;
            cpu.ecx = cpu.esi;
            cpu.eax = shl(cpu, cpu.eax, cpu.ecx);
            if logic(cpu, cpu.ebp & cpu.eax, 32) != 0 {
                cpu.ecx = stack(cpu, mem, 0x14)?;
                push(cpu, mem, cpu.edi)?;
                return at.call(cpu, mem, 0x05_f890, 1);
            }
        }
        cpu.esi = inc(cpu, cpu.esi);
        cpu.edi = add(cpu, cpu.edi, 0x13c);
        cmp(cpu, cpu.esi, 0x10);
        if cpu.esi as i32 >= 0x10 {
            break true;
        }
    };
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    if present {
        cpu.eax = low8(cpu.eax, cpu.ebx);
    } else {
        no(cpu);
    }
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// The slot, of the session at ECX, of the player with the twelve byte
/// identifier argument.
fn player_from_identifier(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(STATE))?;
    cpu.eax = logic(cpu, u32::MAX, 32);
    if logic(cpu, cpu.edx, 32) == 0 {
        return mem.ret(cpu, 4);
    }
    let version = mem.u32(cpu.ecx.wrapping_add(0x4c))?;
    cmp(cpu, version, cpu.eax);
    if version == cpu.eax {
        return mem.ret(cpu, 4);
    }
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(cpu.ecx.wrapping_add(0x111c))?;
    push(cpu, mem, cpu.esi)?;
    cpu.edx = zero(cpu);
    cpu.ebx = cpu.ecx.wrapping_add(0x1120);
    push(cpu, mem, cpu.edi)?;
    let found = loop {
        cpu.eax = 1;
        cpu.ecx = cpu.edx;
        cpu.eax = shl(cpu, cpu.eax, cpu.ecx);
        if logic(cpu, cpu.ebp & cpu.eax, 32) != 0 {
            cpu.esi = stack(cpu, mem, 0x14)?;
            cpu.ecx = 3;
            cpu.edi = cpu.ebx;
            cpu.eax = zero(cpu);
            if repe_cmps(cpu, mem, 4)? {
                break true;
            }
        }
        cpu.edx = inc(cpu, cpu.edx);
        cpu.ebx = add(cpu, cpu.ebx, 0x13c);
        cmp(cpu, cpu.edx, 0x10);
        if cpu.edx as i32 >= 0x10 {
            break false;
        }
    };
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = if found {
        cpu.edx
    } else {
        logic(cpu, u32::MAX, 32)
    };
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// Fills peer slot ECX of the session at EDX for this machine.
fn create_local_peer(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        cpu.ecx = cpu.ecx.wrapping_mul(5);
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu
            .edx
            .wrapping_add(cpu.ecx.wrapping_mul(4))
            .wrapping_add(0x72dc);
        cpu.ecx = zero(cpu);
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.esi;
        for offset in [0, 4, 8, 0xc, 0x10] {
            mem.set_u32(cpu.edi.wrapping_add(offset), cpu.ecx)?;
        }
        let slot = cpu.esi;
        let field = |offset: u32| slot.wrapping_add(offset);
        cpu.ecx = stack(cpu, mem, 0xc)?;
        mem.set_u32(field(4), cpu.ecx)?;
        cpu.ecx = logic(cpu, u32::MAX, 32);
        let joined = test8(cpu, cpu.eax);
        set_byte(mem, field(0), 1)?;
        set_byte(mem, field(1), cpu.eax)?;
        mem.set_u32(field(8), cpu.ecx)?;
        mem.set_u32(field(0xc), cpu.ecx)?;
        set_byte(mem, field(3), 0)?;
        if joined {
            cpu.eax = low8(cpu.eax, read(mem, cpu.edx.wrapping_add(0x765c), 1)?);
            if test8(cpu, cpu.eax) {
                set_byte(mem, field(2), 1)?;
            }
        }
        if !frozen_time(cpu, mem)? {
            return at.call(cpu, mem, CLOCK, 1);
        }
    }
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(cpu.esi.wrapping_add(0x10), cpu.eax)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// Clears peer slot EDX of the session at EDI, and its observer's bit.
fn disconnect_local_peer(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let session = cpu.edi;
    push(cpu, mem, cpu.ecx)?;
    cpu.eax = cpu.edx.wrapping_mul(5);
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = session
        .wrapping_add(cpu.eax.wrapping_mul(4))
        .wrapping_add(0x72dc);
    let slot = cpu.ebp;
    let field = |offset: u32| slot.wrapping_add(offset);
    cpu.eax = mem.u32(session.wrapping_add(STATE))?;
    match role(cpu, cpu.eax) {
        Role::Joining => set_stack(cpu, mem, 4, cpu.eax)?,
        Role::Outside => {}
        Role::Hosting => {
            cpu.eax = low8(cpu.eax, read(mem, field(1), 1)?);
            if test8(cpu, cpu.eax) {
                cpu.eax = low8(cpu.eax, read(mem, field(2), 1)?);
                if test8(cpu, cpu.eax) {
                    // Looks for another marked peer, and keeps no answer.
                    cpu.ecx = zero(cpu);
                    cpu.eax = session.wrapping_add(0x72de);
                    push(cpu, mem, cpu.ebx)?;
                    loop {
                        cmp(cpu, cpu.ecx, cpu.edx);
                        if cpu.ecx != cpu.edx {
                            cpu.ebx = low8(cpu.ebx, read(mem, cpu.eax.wrapping_sub(2), 1)?);
                            if test8(cpu, cpu.ebx) {
                                cpu.ebx = low8(cpu.ebx, read(mem, cpu.eax.wrapping_sub(1), 1)?);
                                if test8(cpu, cpu.ebx) {
                                    let mark = read(mem, cpu.eax, 1)?;
                                    sub_flags(cpu, mark, 0, 8);
                                    if mark != 0 {
                                        break;
                                    }
                                }
                            }
                        }
                        cpu.ecx = inc(cpu, cpu.ecx);
                        cpu.eax = add(cpu, cpu.eax, 0x14);
                        cmp(cpu, cpu.ecx, 0x10);
                        if cpu.ecx as i32 >= 0x10 {
                            break;
                        }
                    }
                    cpu.ebx = pop(cpu, mem)?;
                }
            }
        }
    }
    cpu.eax = mem.u32(field(4))?;
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax != u32::MAX {
        cpu.ecx = mem.u32(session.wrapping_add(8))?;
        cpu.eax = imul(cpu, cpu.eax, 0x528);
        cpu.eax = cpu.eax.wrapping_add(cpu.ecx).wrapping_add(0xa8);
        cpu.ecx = mem.u32(session.wrapping_add(0x10))?;
        // MOV DL,1 then SHL DL,CL. The following byte load can fault
        // before AND CL,DL replaces the shift flags.
        let count = cpu.ecx & 31;
        cpu.edx = low8(cpu.edx, 1 << count);
        if count != 0 {
            logic(cpu, cpu.edx, 8);
            if count > 1 {
                cpu.eflags_defined &= !OF;
            }
            if count >= 8 {
                cpu.eflags_defined &= !CF;
            }
        }
        cpu.ecx = low8(cpu.ecx, read(mem, cpu.eax.wrapping_add(9), 1)?);
        cpu.edx = low8(cpu.edx, !cpu.edx);
        cpu.ecx = low8(cpu.ecx, logic(cpu, cpu.ecx & cpu.edx, 8));
        set_byte(mem, cpu.eax.wrapping_add(9), cpu.ecx)?;
        mem.set_u32(field(4), u32::MAX)?;
    }
    cpu.eax = zero(cpu);
    cpu.ecx = cpu.ebp;
    for offset in [0, 4, 8, 0xc, 0x10] {
        mem.set_u32(cpu.ecx.wrapping_add(offset), cpu.eax)?;
    }
    mem.set_u32(field(4), u32::MAX)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn remove_player_authoritative(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx;
        push(cpu, mem, cpu.eax)?;
        return at.call(cpu, mem, REMOVE_PLAYER, 1);
    }
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x4c))?;
    cpu.eax = mem.u32(cpu.esi.wrapping_add(0x7618))?;
    cpu.ecx = inc(cpu, cpu.ecx);
    cpu.eax = inc(cpu, cpu.eax);
    mem.set_u32(cpu.esi.wrapping_add(0x4c), cpu.ecx)?;
    mem.set_u32(cpu.esi.wrapping_add(0x7618), cpu.eax)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Clears what hosting kept for the session at EDX.
fn reset_local_host_state(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let session = cpu.edx;
    let at = |offset: u32| session.wrapping_add(offset);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.esi = at(0x24e0);
    cpu.eax = zero(cpu);
    fill(cpu, mem, cpu.esi, 0x925)?;
    mem.set_u32(cpu.esi, u32::MAX)?;
    cpu.esi = at(0x5e28);
    fill(cpu, mem, cpu.esi, 0x52c)?;
    cpu.ecx = 0x90;
    cpu.edi = at(0x7668);
    mem.set_u32(cpu.esi, u32::MAX)?;
    rep_stosd(cpu, mem)?;
    cpu.eax = mem.u32(at(0x54))?;
    cpu.ebx = zero(cpu);
    cpu.ecx = zero(cpu);
    cmp(cpu, cpu.eax, cpu.ebx);
    set_byte(mem, at(0x765c), 0)?;
    mem.set_u32(at(0x44), u32::MAX)?;
    if cpu.eax as i32 > 0 {
        cpu.eax = at(0x72e4);
        loop {
            set_byte(mem, cpu.eax.wrapping_sub(6), cpu.ebx)?;
            mem.set_u32(cpu.eax, u32::MAX)?;
            mem.set_u32(cpu.eax.wrapping_add(4), u32::MAX)?;
            set_byte(mem, cpu.eax.wrapping_sub(5), cpu.ebx)?;
            cpu.esi = mem.u32(at(0x54))?;
            cpu.ecx = inc(cpu, cpu.ecx);
            cpu.eax = add(cpu, cpu.eax, 0x14);
            cmp(cpu, cpu.ecx, cpu.esi);
            if cpu.ecx as i32 >= cpu.esi as i32 {
                break;
            }
        }
    }
    cpu.eax = low8(cpu.eax, read(mem, cpu.esp.wrapping_add(0x10), 1)?);
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    sub_flags(cpu, cpu.eax, cpu.ebx, 8);
    let announce = cpu.eax & 0xff != 0;
    cpu.ebx = pop(cpu, mem)?;
    if announce {
        cpu.eax = 0x10;
        mem.set_u32(at(0x4990), cpu.eax)?;
        mem.set_u32(at(0x4994), cpu.eax)?;
        inc_word(cpu, mem, at(UPDATES))?;
    }
    mem.ret(cpu, 4)
}

/// `lea edx, [esi+0x7420]; xor eax, eax; rep stosd`: the mode's own data.
fn clear_mode_data(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.edx = cpu.esi.wrapping_add(0x7420);
    cpu.eax = zero(cpu);
    cpu.ecx = 0x7e;
    cpu.edi = cpu.edx;
    rep_stosd(cpu, mem)
}

fn change_state_dead(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.edi)?;
    clear_mode_data(cpu, mem)?;
    cpu.eax = stack(cpu, mem, 8)?;
    mem.set_u32(cpu.edx, cpu.eax)?;
    mem.set_u32(cpu.esi.wrapping_add(STATE), 0xa)?;
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// Puts the session argument into an election, on its own first decision.
fn change_state_election(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = cpu.esp;
        cpu.esp = logic(cpu, cpu.esp & 0xffff_fff8, 32);
        sub_flags(cpu, cpu.esp, 0x11c, 32);
        cpu.esp = cpu.esp.wrapping_sub(0x11c);
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.eax = zero(cpu);
        fill(cpu, mem, cpu.esp.wrapping_add(0x10), 0x46)?;
        if !frozen_time(cpu, mem)? {
            return at.call(cpu, mem, CLOCK, 1);
        }
    }
    if at.step <= 1 {
        cpu.esi = mem.u32(cpu.ebp.wrapping_add(8))?;
        cpu.ebx = cpu.esp.wrapping_add(0x20);
        cpu.edx = cpu.esi;
        set_stack(cpu, mem, 0x10, cpu.eax)?;
        return at.call(cpu, mem, 0x06_2b70, 2);
    }
    if at.step == 2 {
        set_stack(cpu, mem, 0x1c, cpu.eax)?;
        if !frozen_time(cpu, mem)? {
            return at.call(cpu, mem, CLOCK, 3);
        }
    }
    let session = cpu.esi;
    let field = |offset: u32| session.wrapping_add(offset);
    cpu.ecx = mem.u32(field(0x72d8))?;
    set_stack(cpu, mem, 0x18, cpu.eax)?;
    cpu.eax = 1;
    cpu.eax = shl(cpu, cpu.eax, cpu.ecx);
    cpu.ecx = mem.u32(field(0x40))?;
    cpu.edx = 1;
    cpu.edx = shl(cpu, cpu.edx, cpu.ecx);
    set_stack(cpu, mem, 0xe0, cpu.eax)?;
    inc_word(cpu, mem, field(0x7650))?;
    cpu.eax = zero(cpu);
    fill(cpu, mem, field(0x761c), 0xd)?;
    cpu.eax = logic(cpu, u32::MAX, 32);
    mem.set_u32(field(0x7654), cpu.eax)?;
    mem.set_u32(field(0x7658), cpu.eax)?;
    set_stack(cpu, mem, 0xe4, cpu.edx)?;
    clear_mode_data(cpu, mem)?;
    cpu.eax = mem.u32(cpu.ebp.wrapping_add(8))?;
    cpu.ecx = 0x46;
    cpu.esi = cpu.esp.wrapping_add(0x10);
    cpu.edi = cpu.edx;
    rep_movsd(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.set_u32(cpu.eax.wrapping_add(STATE), 9)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// Takes peer ECX out of the handoff the session at ESI is running.
fn handoff_remove_peer(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let session = cpu.esi;
    let field = |offset: u32| session.wrapping_add(offset);
    if at.step == 0 {
        cpu.edx = mem.u32(field(0x7424))?;
        cpu.eax = 1;
        cpu.eax = shl(cpu, cpu.eax, cpu.ecx);
        cpu.eax = !cpu.eax;
        cpu.edx = logic(cpu, cpu.edx & cpu.eax, 32);
        let chosen = mem.u32(field(0x742c))?;
        cmp(cpu, chosen, cpu.ecx);
        mem.set_u32(field(0x7424), cpu.edx)?;
        if chosen != cpu.ecx {
            return mem.ret(cpu, 0);
        }
        cpu.ecx = low8(cpu.ecx, read(mem, TIME_FROZEN, 1)?);
        no(cpu);
        sub_flags(cpu, cpu.ecx, cpu.eax, 8);
        set_byte(mem, field(0x743c), cpu.eax)?;
        set_byte(mem, field(0x7430), cpu.eax)?;
        mem.set_u32(field(0x742c), u32::MAX)?;
        if cpu.ecx & 0xff == 0 {
            return at.call(cpu, mem, CLOCK, 1);
        }
        cpu.eax = mem.u32(FROZEN_TIME)?;
    }
    mem.set_u32(field(0x7428), cpu.eax)?;
    mem.ret(cpu, 0)
}

/// The decision the session at EDX first votes for, into EBX.
fn initial_election_decision(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let session = cpu.edx;
    let at = |offset: u32| session.wrapping_add(offset);
    let out = cpu.ebx;
    let field = |offset: u32| out.wrapping_add(offset);
    cpu.eax = zero(cpu);
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    fill(cpu, mem, out, 0x30)?;
    cpu.eax = mem.u32(at(0x40))?;
    cpu.eax = imul(cpu, cpu.eax, 0x10c);
    cpu.esi = cpu.eax.wrapping_add(at(0x58));
    cpu.ecx = 9;
    cpu.edi = out;
    rep_movsd(cpu, mem)?;
    cpu.ecx = mem.u32(at(0x72d8))?;
    cpu.ecx = imul(cpu, cpu.ecx, 0x10c);
    cpu.esi = cpu.ecx.wrapping_add(at(0x58));
    cpu.edi = field(0x24);
    cpu.ecx = 9;
    rep_movsd(cpu, mem)?;
    cpu.eax = mem.u32(at(0x4c))?;
    mem.set_u32(field(0x48), cpu.eax)?;
    cpu.ecx = mem.u32(at(0x72d8))?;
    mem.set_u32(field(0x4c), cpu.ecx)?;
    cpu.eax = mem.u32(at(0x72d8))?;
    cpu.eax = imul(cpu, cpu.eax, 0x10c);
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(at(0xec)))?;
    mem.set_u32(field(0x50), cpu.ecx)?;
    cpu.eax = mem.u32(at(0x72d8))?;
    cpu.eax = imul(cpu, cpu.eax, 0x10c);
    cpu.eax = cpu.eax.wrapping_add(at(0x58));
    cpu.eax = add(cpu, cpu.eax, 0xa);
    cpu.esi = mem.u32(cpu.eax)?;
    cpu.ecx = field(0x58);
    mem.set_u32(cpu.ecx, cpu.esi)?;
    cpu.eax = low16(cpu.eax, read(mem, cpu.eax.wrapping_add(4), 2)?);
    set_word(mem, cpu.ecx.wrapping_add(4), cpu.eax)?;
    cpu.eax = 1;
    cpu.edi = pop(cpu, mem)?;
    for offset in [0x54, 0xb8, 0xbc] {
        mem.set_u32(field(offset), cpu.eax)?;
    }
    cpu.eax = mem.u32(at(0x72d8))?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Whether `mask` has the peer in CL, into the flags.
fn has_peer(cpu: &mut CpuAbi, mask: u32) -> bool {
    cpu.edx = 1;
    cpu.edx = shl(cpu, cpu.edx, cpu.ecx);
    logic(cpu, mask & cpu.edx, 32) != 0
}

/// AL whether the candidate added a connected peer to the decision, both
/// arguments.
fn update_decision_connectivity(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let added = 'added: {
        if at.step == 0 {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = stack(cpu, mem, 0xc)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.eax = cpu.ebp.wrapping_add(0x24);
            cpu.ecx = 9;
            cpu.edi = cpu.edx;
            cpu.esi = cpu.eax;
            cpu.ebx = zero(cpu);
            if repe_cmps(cpu, mem, 4)? {
                cpu.esi = stack(cpu, mem, 0x18)?;
            } else {
                cpu.edi = stack(cpu, mem, 0x18)?;
                cpu.esi = cpu.eax;
                cpu.ecx = 9;
                cpu.eax = zero(cpu);
                if !repe_cmps(cpu, mem, 4)? {
                    break 'added false;
                }
                cpu.esi = cpu.edx;
            }
            if logic(cpu, cpu.esi, 32) == 0 {
                break 'added false;
            }
            cpu.edx = cpu.esi;
            cpu.ecx = cpu.ebp;
            return at.call(cpu, mem, 0x06_3ba0, 1);
        }
        cmp(cpu, cpu.eax, u32::MAX);
        if at.step == 2 {
            break 'added cpu.eax != u32::MAX;
        }
        if cpu.eax != u32::MAX {
            cpu.edi = mem.u32(cpu.ebp.wrapping_add(0xb8))?;
            cpu.ecx = cpu.eax;
            let connected = has_peer(cpu, cpu.edi);
            cpu.eax = low8(cpu.eax, u32::from(connected));
            if test8(cpu, cpu.eax) {
                break 'added false;
            }
        }
        cpu.eax = cpu.esi;
        cpu.esi = cpu.ebp;
        return at.call(cpu, mem, 0x06_3c00, 2);
    };
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    if added {
        yes(cpu);
    } else {
        no(cpu);
    }
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// AL whether peer EDI's agreement, in the decision at EAX, changed to the
/// argument.
fn update_decision_agreement(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let changed = 'changed: {
        match at.step {
            0 => {
                push(cpu, mem, cpu.ebx)?;
                push(cpu, mem, cpu.esi)?;
                cpu.esi = cpu.eax;
                cpu.edx = cpu.edi;
                cpu.ecx = cpu.esi;
                cpu.ebx = low8(cpu.ebx, logic(cpu, 0, 8));
                return at.call(cpu, mem, 0x06_3ba0, 1);
            }
            1 => {
                cmp(cpu, cpu.eax, u32::MAX);
                if cpu.eax != u32::MAX {
                    cpu.ecx = cpu.eax;
                    cpu.eax = mem.u32(cpu.esi.wrapping_add(0xbc))?;
                    let agreed = has_peer(cpu, cpu.eax);
                    cpu.ebx = low8(cpu.ebx, u32::from(agreed));
                }
                cpu.eax = low8(cpu.eax, read(mem, cpu.esp.wrapping_add(0xc), 1)?);
                if test8(cpu, cpu.eax) {
                    if test8(cpu, cpu.ebx) {
                        break 'changed false;
                    }
                    cpu.eax = cpu.edi;
                    return at.call(cpu, mem, 0x06_3c50, 2);
                }
                if !test8(cpu, cpu.ebx) {
                    break 'changed false;
                }
                cpu.edx = cpu.edi;
                cpu.ecx = cpu.esi;
                return at.call(cpu, mem, 0x06_3ba0, 3);
            }
            2 => break 'changed true,
            _ => {
                cmp(cpu, cpu.eax, u32::MAX);
                if cpu.eax != u32::MAX {
                    cpu.ecx = cpu.eax;
                    cpu.eax = mem.u32(cpu.esi.wrapping_add(0xbc))?;
                    cpu.edx = 1;
                    cpu.edx = shl(cpu, cpu.edx, cpu.ecx);
                    cpu.edx = !cpu.edx;
                    cpu.eax = logic(cpu, cpu.eax & cpu.edx, 32);
                    mem.set_u32(cpu.esi.wrapping_add(0xbc), cpu.eax)?;
                }
                break 'changed true;
            }
        }
    };
    cpu.esi = pop(cpu, mem)?;
    if changed {
        yes(cpu);
    } else {
        no(cpu);
    }
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// Frees the session EAX's reservations that have run out.
fn update_reservations(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut asked = at.step != 0;
    if !asked {
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.eax;
        cpu.esi = add(cpu, cpu.esi, 0x7668);
        cpu.ebx = cpu.esi.wrapping_add(0x240);
        cmp(cpu, cpu.esi, cpu.ebx);
        if cpu.esi >= cpu.ebx {
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            return mem.ret(cpu, 0);
        }
        push(cpu, mem, cpu.edi)?;
    }
    loop {
        let mut due = asked;
        if !asked {
            let used = read(mem, cpu.esi, 1)?;
            sub_flags(cpu, used, 0, 8);
            if used != 0 {
                let limit = mem.u32(cpu.esi.wrapping_add(0x20))?;
                cmp(cpu, limit, u32::MAX);
                if limit != u32::MAX {
                    cpu.eax = low8(cpu.eax, read(mem, TIME_FROZEN, 1)?);
                    let frozen = test8(cpu, cpu.eax);
                    cpu.edi = mem.u32(cpu.esi.wrapping_add(0x1c))?;
                    if !frozen {
                        return at.call(cpu, mem, CLOCK, 1);
                    }
                    cpu.eax = mem.u32(FROZEN_TIME)?;
                    due = true;
                }
            }
        }
        asked = false;
        if due {
            cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x20))?;
            sub_flags(cpu, cpu.eax, cpu.edi, 32);
            cpu.eax = cpu.eax.wrapping_sub(cpu.edi);
            cmp(cpu, cpu.eax, cpu.ecx);
            if cpu.eax > cpu.ecx {
                set_byte(mem, cpu.esi, 0)?;
            }
        }
        cpu.esi = add(cpu, cpu.esi, 0x24);
        cmp(cpu, cpu.esi, cpu.ebx);
        if cpu.esi >= cpu.ebx {
            break;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// AL whether the session EDX holds a reservation for the identifier, and the
/// slot into the second argument.
fn find_reservation(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edx = add(cpu, cpu.edx, 0x7668);
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = cpu.edx.wrapping_add(0x240);
    no(cpu);
    cmp(cpu, cpu.edx, cpu.ebx);
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = stack(cpu, mem, 0xc)?;
    if cpu.edx < cpu.ebx {
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        let found = loop {
            let used = read(mem, cpu.edx, 1)?;
            sub_flags(cpu, used, 0, 8);
            if used != 0 {
                cpu.ecx = 3;
                cpu.edi = cpu.edx.wrapping_add(0xa);
                cpu.esi = cpu.ebp;
                cpu.eax = zero(cpu);
                if repe_cmps(cpu, mem, 4)? {
                    break true;
                }
            }
            cpu.edx = add(cpu, cpu.edx, 0x24);
            cmp(cpu, cpu.edx, cpu.ebx);
            if cpu.edx >= cpu.ebx {
                break false;
            }
        };
        if found {
            cpu.ecx = stack(cpu, mem, 0x18)?;
            logic(cpu, cpu.ecx, 32);
            yes(cpu);
            if cpu.ecx != 0 {
                mem.set_u32(cpu.ecx, cpu.edx)?;
            }
        }
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        if !found {
            cpu.ebp = pop(cpu, mem)?;
            no(cpu);
            cpu.ebx = pop(cpu, mem)?;
            return mem.ret(cpu, 8);
        }
    }
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// EAX how many of the session EDX's reservations for the machine it freed.
fn remove_player_reservations(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edx = add(cpu, cpu.edx, 0x7668);
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = cpu.edx.wrapping_add(0x240);
    cpu.eax = zero(cpu);
    cmp(cpu, cpu.edx, cpu.ebx);
    if cpu.edx < cpu.ebx {
        push(cpu, mem, cpu.ebp)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        loop {
            let used = read(mem, cpu.edx, 1)?;
            sub_flags(cpu, used, 0, 8);
            if used != 0 {
                cpu.esi = stack(cpu, mem, 0x14)?;
                cpu.ecx = 2;
                cpu.edi = cpu.edx.wrapping_add(2);
                cpu.ebp = zero(cpu);
                if repe_cmps(cpu, mem, 4)? {
                    set_byte(mem, cpu.edx, 0)?;
                    cpu.eax = inc(cpu, cpu.eax);
                }
            }
            cpu.edx = add(cpu, cpu.edx, 0x24);
            cmp(cpu, cpu.edx, cpu.ebx);
            if cpu.edx >= cpu.ebx {
                break;
            }
        }
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
    }
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// The index, in the list argument, of the twelve byte identifier argument.
/// The list counts at `count` and holds its identifiers from `first`.
fn find_identifier(cpu: &mut CpuAbi, mem: &mut Guest, count: u32, first: u32) -> Outcome {
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = stack(cpu, mem, 0xc)?;
    cpu.ebx = mem.u32(cpu.ebp.wrapping_add(count))?;
    cpu.eax = logic(cpu, u32::MAX, 32);
    cpu.edx = zero(cpu);
    logic(cpu, cpu.ebx, 32);
    set_stack(cpu, mem, 0xc, cpu.eax)?;
    if cpu.ebx as i32 > 0 {
        push(cpu, mem, cpu.esi)?;
        cpu.ebp = add(cpu, cpu.ebp, first);
        push(cpu, mem, cpu.edi)?;
        loop {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                break;
            }
            cpu.edi = stack(cpu, mem, 0x18)?;
            cpu.ecx = 3;
            cpu.esi = cpu.ebp;
            cpu.eax = zero(cpu);
            if repe_cmps(cpu, mem, 4)? {
                cpu.eax = cpu.edx;
                set_stack(cpu, mem, 0x14, cpu.eax)?;
            } else {
                cpu.eax = stack(cpu, mem, 0x14)?;
            }
            cpu.edx = inc(cpu, cpu.edx);
            cpu.ebp = add(cpu, cpu.ebp, 0xc);
            cmp(cpu, cpu.edx, cpu.ebx);
            if cpu.edx as i32 >= cpu.ebx as i32 {
                break;
            }
        }
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
    }
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn find_player(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    find_identifier(cpu, mem, 0x184, 0x188)
}

fn find_clan(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    find_identifier(cpu, mem, 0, 0x84)
}

/// AL whether the list argument holds any of the identifiers at EAX.
fn find_players(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = stack(cpu, mem, 0x10)?;
        push(cpu, mem, cpu.esi)?;
        cpu.ebx = low8(cpu.ebx, logic(cpu, 0, 8));
        cpu.esi = zero(cpu);
        logic(cpu, cpu.ebp, 32);
        if cpu.ebp as i32 <= 0 {
            return found_players(cpu, mem);
        }
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.eax;
    } else {
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax != u32::MAX {
            cpu.ebx = low8(cpu.ebx, 1);
        }
        cpu.esi = inc(cpu, cpu.esi);
        cpu.edi = add(cpu, cpu.edi, 0xc);
        cmp(cpu, cpu.esi, cpu.ebp);
        if cpu.esi as i32 >= cpu.ebp as i32 {
            cpu.edi = pop(cpu, mem)?;
            return found_players(cpu, mem);
        }
    }
    if test8(cpu, cpu.ebx) {
        cpu.edi = pop(cpu, mem)?;
        return found_players(cpu, mem);
    }
    cpu.eax = stack(cpu, mem, 0x14)?;
    push(cpu, mem, cpu.edi)?;
    push(cpu, mem, cpu.eax)?;
    at.call(cpu, mem, 0x06_3190, 1)
}

fn found_players(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, cpu.ebx);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// The index, in the decision at ECX, of the peer at EDX.
fn find_peer(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    sub_flags(cpu, cpu.esp, 0xc, 32);
    cpu.esp = cpu.esp.wrapping_sub(0xc);
    cpu.edx = add(cpu, cpu.edx, 0xa);
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = mem.u32(cpu.ecx.wrapping_add(0x54))?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(cpu.edx)?;
    cpu.edx = low16(cpu.edx, read(mem, cpu.edx.wrapping_add(4), 2)?);
    cpu.eax = logic(cpu, u32::MAX, 32);
    set_word(mem, cpu.esp.wrapping_add(0x10), cpu.edx)?;
    cpu.edx = zero(cpu);
    logic(cpu, cpu.ebx, 32);
    set_stack(cpu, mem, 8, cpu.eax)?;
    set_stack(cpu, mem, 0xc, cpu.esi)?;
    if cpu.ebx as i32 > 0 {
        push(cpu, mem, cpu.ebp)?;
        push(cpu, mem, cpu.edi)?;
        cpu.ebp = cpu.ecx.wrapping_add(0x58);
        loop {
            cpu.ecx = 3;
            cpu.edi = cpu.ebp;
            cpu.esi = cpu.esp.wrapping_add(0x14);
            cpu.eax = zero(cpu);
            if repe_cmps(cpu, mem, 2)? {
                set_stack(cpu, mem, 0x10, cpu.edx)?;
            }
            cpu.edx = inc(cpu, cpu.edx);
            cpu.ebp = add(cpu, cpu.ebp, 6);
            cmp(cpu, cpu.edx, cpu.ebx);
            if cpu.edx as i32 >= cpu.ebx as i32 {
                break;
            }
        }
        cpu.eax = stack(cpu, mem, 0x10)?;
        cpu.edi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0xc);
    mem.ret(cpu, 0)
}

/// Sets, in the decision at ESI's mask, the bit of the peer at EAX, adding it
/// to the decision's sixteen if it is new.
fn add_peer(at: At, cpu: &mut CpuAbi, mem: &mut Guest, mask: u32) -> Outcome {
    if at.step == 0 {
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.eax;
        cpu.edx = cpu.edi;
        cpu.ecx = cpu.esi;
        return at.call(cpu, mem, 0x06_3ba0, 1);
    }
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax == u32::MAX {
        cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x54))?;
        logic(cpu, cpu.eax, 32);
        cmp(cpu, cpu.ecx, 0x10);
        if cpu.ecx < 0x10 {
            cpu.eax = cpu.ecx;
            cpu.ecx = inc(cpu, cpu.ecx);
            mem.set_u32(cpu.esi.wrapping_add(0x54), cpu.ecx)?;
            cpu.ecx = cpu.eax.wrapping_mul(3);
            cpu.edx = cpu
                .esi
                .wrapping_add(cpu.ecx.wrapping_mul(2))
                .wrapping_add(0x58);
            cpu.edi = add(cpu, cpu.edi, 0xa);
            cpu.ecx = mem.u32(cpu.edi)?;
            mem.set_u32(cpu.edx, cpu.ecx)?;
            cpu.ecx = low16(cpu.ecx, read(mem, cpu.edi.wrapping_add(4), 2)?);
            set_word(mem, cpu.edx.wrapping_add(4), cpu.ecx)?;
        }
        cmp(cpu, cpu.eax, u32::MAX);
    }
    if cpu.eax != u32::MAX {
        cpu.ecx = cpu.eax;
        cpu.edx = 1;
        cpu.edx = shl(cpu, cpu.edx, cpu.ecx);
        let peers = cpu.esi.wrapping_add(mask);
        let value = mem.u32(peers)? | cpu.edx;
        mem.set_u32(peers, value)?;
        logic_flags(cpu, value);
    }
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn add_connected_peer(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    add_peer(at, cpu, mem, 0xb8)
}

fn add_agreeing_peer(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    add_peer(at, cpu, mem, 0xbc)
}

/// EAX the bits set in ECX.
fn count_peers(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut count = cpu.ecx;
    for (shift, mask) in [(1, 0x5555_5555), (2, 0x3333_3333), (4, 0x0f0f_0f0f)] {
        count = (count & mask) + (count >> shift & mask);
    }
    count = (count & 0x00ff_00ff) + (count >> 8 & 0x00ff_00ff);
    cpu.ecx = count & 0xffff;
    cpu.eax = add(cpu, count >> 16, cpu.ecx);
    mem.ret(cpu, 0)
}

/// Runs the body holding `pc`, its entry or one of its continuations.
fn run(site: &'static Site, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let step = site
        .resumes
        .iter()
        .position(|&r| r == pc)
        .map_or(0, |i| i + 1);
    (site.run)(At { site, step }, cpu, mem)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown offline session method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate offline session method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected offline session method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            run(site, entry, cpu, &mut ctx.memory())
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                run(site, pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
