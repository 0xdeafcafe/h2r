//! The network session's membership queries and host parameter updates,
//! reached through direct calls. A session's state is at `+0x741c`: queries
//! answer in states 3 to 8, host updates apply in 5 to 8. Each method keeps
//! retail's registers, flags and stack residue.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::fnv32 as fnv1a;
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:session_member";
pub(crate) const NAME: &str = "Session membership";

const STATE: u32 = 0x741c;
/// Bumped by every host parameter change, so peers see it.
const UPDATES: u32 = 0x4978;

type Run = fn(&mut CpuAbi, &mut Guest) -> Result<u32, GuestFault>;

struct Method {
    entry: u32,
    /// The retail body this replaces: its length and FNV-1a.
    len: usize,
    hash: u32,
    /// Answers the argument bytes its return pops.
    run: Run,
}

const fn method(entry: u32, len: usize, hash: u32, run: Run) -> Method {
    Method {
        entry,
        len,
        hash,
        run,
    }
}

// In address order.
#[rustfmt::skip]
const METHODS: &[Method] = &[
    method(0x0599b0, 51, 0x5673_1e56, set_gathering),
    method(0x05a680, 27, 0xf964_b761, membership),
    method(0x05ae50, 82, 0x6ef9_fcbe, assume_leadership),
    method(0x05aed0, 116, 0x5c95_137f, set_player_properties),
    method(0x05af70, 65, 0xddbc_ae41, is_full),
    method(0x05b040, 25, 0x4d1d_7730, end_game),
    method(0x05b060, 26, 0x0b3d_04f5, hopper),
    method(0x05b0b0, 26, 0xdbdd_af76, voice_repeater),
    method(0x05b0d0, 76, 0x5f65_53e2, map),
    method(0x05b120, 35, 0x49f1_0049, game_instance),
    method(0x05b180, 28, 0x4d65_9979, maximum_players),
    method(0x05c240, 68, 0x37a0_0d59, clear_matchmaking_abort),
    method(0x05c290, 75, 0xc81d_fd76, set_matchmaking_result),
    method(0x05c2e0, 99, 0x9f2e_0e25, set_matchmaking_state),
    method(0x05c4e0, 76, 0x2808_019e, set_game_instance),
    method(0x05c530, 60, 0xabb8_1f68, clear_end_game),
    method(0x05c570, 66, 0xf396_e09f, set_random_seed),
    method(0x05c5c0, 147, 0x4123_89d6, set_initial_participants),
    method(0x05c660, 103, 0xc15d_fcec, set_gateway_session),
    method(0x05c6d0, 66, 0xf12c_f1e8, set_voice_repeater),
    method(0x05f5c0, 54, 0x79b5_dd05, peer_index),
    method(0x05f670, 43, 0x9039_63da, peer_from_channel),
    method(0x062b40, 46, 0x3c48_a3a8, reset_connection),
    method(0x062e30, 57, 0x651a_2136, player_space),
    method(0x0631f0, 46, 0x0ba6_95fa, maximum_skill),
    method(0x063340, 122, 0x7361_c327, parameters_valid),
];

// Flag effects. CMP and SUB share theirs.

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

/// Logical instructions undefine AF. Sign-extend byte results for SF.
fn test(cpu: &mut CpuAbi, result: u32, width: u32) {
    let value = if width == 8 {
        result as i8 as u32
    } else {
        result
    };
    logic_flags(cpu, value);
}

/// INC and DEC leave CF's value and validity alone.
fn keeping_carry(cpu: &mut CpuAbi, flags: impl FnOnce(&mut CpuAbi)) {
    let (carry, defined) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    flags(cpu);
    cpu.eflags = cpu.eflags & !1 | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | defined;
}

fn inc(cpu: &mut CpuAbi, value: u32) -> u32 {
    keeping_carry(cpu, |cpu| add_flags(cpu, value, 1));
    value.wrapping_add(1)
}

fn dec(cpu: &mut CpuAbi, value: u32) -> u32 {
    keeping_carry(cpu, |cpu| cmp(cpu, value, 1));
    value.wrapping_sub(1)
}

/// The flags IMUL leaves: CF and OF say whether the signed product was cut;
/// the other status flags are undefined, and zero.
fn imul_flags(cpu: &mut CpuAbi, a: u32, b: u32) {
    const STATUS: u32 = 0x8d5;
    const CUT: u32 = 0x801;
    let cut = (a as i32).checked_mul(b as i32).is_none();
    cpu.eflags = cpu.eflags & !STATUS | if cut { CUT } else { 0 };
    cpu.eflags_defined = cpu.eflags_defined & !STATUS | CUT;
}

fn set_al(cpu: &mut CpuAbi, value: u8) {
    cpu.eax = cpu.eax & !0xff | u32::from(value);
}

fn clear_al(cpu: &mut CpuAbi) {
    test(cpu, 0, 8);
    set_al(cpu, 0);
}

/// The `n`th stack argument.
fn arg(cpu: &CpuAbi, m: &Guest, n: u32) -> Result<u32, GuestFault> {
    m.u32(cpu.esp.wrapping_add(4 * n))
}

/// The `n`th word a method pushes; its POP leaves the word behind.
fn push(cpu: &CpuAbi, m: &mut Guest, n: u32, value: u32) -> Result<(), GuestFault> {
    m.set_u32(cpu.esp.wrapping_sub(4 * n), value)
}

/// MOVSD, STOSD and CMPSD start at the supplied address in either direction.
fn word_offsets(eflags: u32, words: u32) -> impl Iterator<Item = u32> {
    let step = if eflags & 0x400 == 0 {
        4
    } else {
        4u32.wrapping_neg()
    };
    (0..words).map(move |i| i.wrapping_mul(step))
}

fn copy(cpu: &CpuAbi, m: &mut Guest, from: u32, to: u32, words: u32) -> Result<(), GuestFault> {
    for at in word_offsets(cpu.eflags, words) {
        let value = m.u32(from.wrapping_add(at))?;
        m.set_u32(to.wrapping_add(at), value)?;
    }
    Ok(())
}

fn zero(cpu: &CpuAbi, m: &mut Guest, to: u32, words: u32) -> Result<(), GuestFault> {
    for at in word_offsets(cpu.eflags, words) {
        m.set_u32(to.wrapping_add(at), 0)?;
    }
    Ok(())
}

fn bump(cpu: &mut CpuAbi, m: &mut Guest, session: u32) -> Result<(), GuestFault> {
    let at = session.wrapping_add(UPDATES);
    let next = inc(cpu, m.u32(at)?);
    m.set_u32(at, next)
}

/// States 3 to 8, by signed compares.
fn active(cpu: &mut CpuAbi, state: u32) -> bool {
    cmp(cpu, state, 2);
    if state as i32 <= 2 {
        return false;
    }
    cmp(cpu, state, 8);
    state as i32 <= 8
}

/// Of the active states, the ones hosting: 5 to 8.
fn hosting(cpu: &mut CpuAbi, state: u32) -> bool {
    [5, 6, 7, 8].into_iter().any(|host| {
        cmp(cpu, state, host);
        state == host
    })
}

/// Where the common host update keeps the state of a session that is active
/// but not hosting.
#[derive(Clone, Copy)]
enum Spill {
    /// PUSH ECX's slot, which the closing POP ECX reads back.
    Saved,
    /// The first argument's slot.
    Argument,
}

/// XOR AL, the two gates, then `update` for a host. ECX holds the state.
fn host_update(
    cpu: &mut CpuAbi,
    m: &mut Guest,
    spill: Spill,
    update: impl FnOnce(&mut CpuAbi, &mut Guest) -> Result<(), GuestFault>,
) -> Result<(), GuestFault> {
    if matches!(spill, Spill::Saved) {
        push(cpu, m, 1, cpu.ecx)?;
    }
    let state = m.u32(cpu.edx.wrapping_add(STATE))?;
    cpu.ecx = state;
    clear_al(cpu);
    if active(cpu, state) {
        if hosting(cpu, state) {
            update(cpu, m)?;
        } else {
            let at = match spill {
                Spill::Saved => cpu.esp.wrapping_sub(4),
                Spill::Argument => cpu.esp.wrapping_add(4),
            };
            m.set_u32(at, state)?;
        }
    }
    if matches!(spill, Spill::Saved) {
        cpu.ecx = m.u32(cpu.esp.wrapping_sub(4))?;
    }
    Ok(())
}

// Queries.

fn membership(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    test(cpu, cpu.eax, 32);
    if cpu.eax != 0 {
        push(cpu, m, 1, cpu.esi)?;
        let local = m.u32(cpu.ecx.wrapping_add(0x72d8))?;
        m.set_u32(cpu.eax, local)?;
    }
    test(cpu, cpu.edx, 32);
    if cpu.edx != 0 {
        cpu.eax = m.u32(cpu.ecx.wrapping_add(0x40))?;
        m.set_u32(cpu.edx, cpu.eax)?;
    }
    cpu.eax = cpu.ecx.wrapping_add(0x4c);
    Ok(0)
}

/// A dword at `session+offset`, or `fallback` outside an active session.
fn query(cpu: &mut CpuAbi, m: &mut Guest, offset: u32) -> Result<(), GuestFault> {
    if active(cpu, cpu.ecx) {
        cpu.eax = m.u32(cpu.edx.wrapping_add(offset))?;
    }
    Ok(())
}

fn end_game(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    cpu.ecx = m.u32(cpu.edx.wrapping_add(STATE))?;
    clear_al(cpu);
    if active(cpu, cpu.ecx) {
        set_al(cpu, m.u8(cpu.edx.wrapping_add(0x49c4))?);
    }
    Ok(0)
}

fn optional_index(cpu: &mut CpuAbi, m: &mut Guest, offset: u32) -> Result<u32, GuestFault> {
    cpu.ecx = m.u32(cpu.edx.wrapping_add(STATE))?;
    cpu.eax = u32::MAX;
    test(cpu, cpu.eax, 32);
    query(cpu, m, offset)?;
    Ok(0)
}

fn hopper(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    optional_index(cpu, m, 0x49c8)
}

fn voice_repeater(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    optional_index(cpu, m, 0x5e20)
}

fn maximum_players(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    cpu.ecx = m.u32(cpu.edx.wrapping_add(STATE))?;
    cpu.eax = 16;
    query(cpu, m, 0x4994)?;
    Ok(0)
}

fn game_instance(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    cpu.ecx = m.u32(cpu.esi.wrapping_add(STATE))?;
    cpu.eax = u32::MAX;
    cpu.edx = u32::MAX;
    test(cpu, u32::MAX, 32);
    if active(cpu, cpu.ecx) {
        cpu.eax = m.u32(cpu.esi.wrapping_add(0x4da0))?;
        cpu.edx = m.u32(cpu.esi.wrapping_add(0x4da4))?;
    }
    Ok(0)
}

fn map(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    let session = cpu.ecx;
    cpu.edx = m.u32(session.wrapping_add(STATE))?;
    clear_al(cpu);
    if !active(cpu, cpu.edx) {
        return Ok(8);
    }
    let map = m.u32(session.wrapping_add(0x4d0c))?;
    cmp(cpu, map, u32::MAX);
    if map == u32::MAX {
        return Ok(8);
    }
    push(cpu, m, 1, cpu.ebx)?;
    let first = m.u8(session.wrapping_add(0x4d10))?;
    cpu.edx = session.wrapping_add(0x4d10);
    test(cpu, first.into(), 8);
    if first == 0 {
        return Ok(8);
    }
    cpu.eax = m.u32(session.wrapping_add(0x4d08))?;
    m.set_u32(cpu.esi, cpu.eax)?;
    cpu.ecx = m.u32(session.wrapping_add(0x4d0c))?;
    cpu.eax = arg(cpu, m, 1)?;
    m.set_u32(cpu.eax, cpu.ecx)?;
    cpu.ecx = arg(cpu, m, 2)?;
    m.set_u32(cpu.ecx, cpu.edx)?;
    set_al(cpu, 1);
    Ok(8)
}

fn is_full(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    let session = cpu.ecx;
    cpu.edx = m.u32(session.wrapping_add(STATE))?;
    clear_al(cpu);
    if !active(cpu, cpu.edx) {
        return Ok(8);
    }
    // Players then squads: the count with the request against its limit.
    cpu.edx = arg(cpu, m, 1)?;
    cpu.eax = m.u32(session.wrapping_add(0x54))?;
    add_flags(cpu, cpu.eax, cpu.edx);
    cpu.eax = cpu.eax.wrapping_add(cpu.edx);
    let limit = m.u32(session.wrapping_add(0x4990))?;
    cmp(cpu, cpu.eax, limit);
    if cpu.eax as i32 <= limit as i32 {
        cpu.eax = arg(cpu, m, 2)?;
        cpu.edx = m.u32(session.wrapping_add(0x1118))?;
        add_flags(cpu, cpu.edx, cpu.eax);
        cpu.edx = cpu.edx.wrapping_add(cpu.eax);
        let limit = m.u32(session.wrapping_add(0x4994))?;
        cmp(cpu, cpu.edx, limit);
        if cpu.edx as i32 <= limit as i32 {
            clear_al(cpu);
            return Ok(8);
        }
    }
    set_al(cpu, 1);
    Ok(8)
}

/// The index of the used peer whose channel is `channel`, else -1.
fn find_peer(cpu: &mut CpuAbi, m: &mut Guest, channel: u32, depth: u32) -> Result<(), GuestFault> {
    cpu.eax = u32::MAX;
    test(cpu, cpu.eax, 32);
    cmp(cpu, channel, u32::MAX);
    if channel == u32::MAX {
        return Ok(());
    }
    cpu.edx = 0;
    test(cpu, 0, 32);
    add_flags(cpu, cpu.ecx, 0x72e0);
    cpu.ecx = cpu.ecx.wrapping_add(0x72e0);
    push(cpu, m, depth, cpu.ebx)?;
    loop {
        let used = m.u8(cpu.ecx.wrapping_sub(4))?;
        test(cpu, used.into(), 8);
        if used != 0 {
            let held = m.u32(cpu.ecx)?;
            cmp(cpu, held, channel);
            if held == channel {
                cpu.eax = cpu.edx;
                return Ok(());
            }
        }
        cpu.edx = inc(cpu, cpu.edx);
        add_flags(cpu, cpu.ecx, 0x14);
        cpu.ecx = cpu.ecx.wrapping_add(0x14);
        cmp(cpu, cpu.edx, 16);
        if cpu.edx >= 16 {
            return Ok(());
        }
    }
}

fn peer_index(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    push(cpu, m, 1, cpu.esi)?;
    let channel = arg(cpu, m, 1)?;
    find_peer(cpu, m, channel, 2)?;
    Ok(4)
}

fn peer_from_channel(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    find_peer(cpu, m, cpu.esi, 1)?;
    Ok(0)
}

/// The player limit less the players and the reservations not yet taken.
fn player_space(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    cpu.eax = cpu.esi.wrapping_add(0x7668);
    cpu.ecx = cpu.eax.wrapping_add(0x240);
    cpu.edx = 0;
    test(cpu, 0, 32);
    cmp(cpu, cpu.eax, cpu.ecx);
    push(cpu, m, 1, cpu.ebx)?;
    while cpu.eax < cpu.ecx {
        let used = m.u8(cpu.eax)?;
        cmp8(cpu, used, 0);
        if used != 0 {
            let taken = m.u8(cpu.eax.wrapping_add(1))?;
            test(cpu, taken.into(), 8);
            if taken == 0 {
                cpu.edx = inc(cpu, cpu.edx);
            }
        }
        add_flags(cpu, cpu.eax, 0x24);
        cpu.eax = cpu.eax.wrapping_add(0x24);
        cmp(cpu, cpu.eax, cpu.ecx);
    }
    let players = m.u32(cpu.esi.wrapping_add(0x1118))?;
    let limit = m.u32(cpu.esi.wrapping_add(0x4994))?;
    let free = limit.wrapping_sub(players);
    cmp(cpu, free, cpu.edx);
    cpu.eax = free.wrapping_sub(cpu.edx);
    Ok(0)
}

fn cmp8(cpu: &mut CpuAbi, a: u8, b: u8) {
    sub_flags(cpu, a.into(), b.into(), 8);
}

/// The largest of the players' skills in squad EDI, else -1.
fn maximum_skill(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    cpu.edx = m.u32(cpu.ecx.wrapping_add(0x184))?;
    cpu.eax = u32::MAX;
    test(cpu, cpu.eax, 32);
    test(cpu, cpu.edx, 32);
    if cpu.edx as i32 <= 0 {
        return Ok(0);
    }
    push(cpu, m, 1, cpu.esi)?;
    add_flags(cpu, cpu.ecx, 0x248);
    cpu.ecx = cpu.ecx.wrapping_add(0x248);
    let mut left = cpu.edx;
    while left != 0 {
        let squad = m.u32(cpu.ecx.wrapping_add(0x80))?;
        cmp(cpu, squad, cpu.edi);
        if squad == cpu.edi {
            cpu.edx = m.u32(cpu.ecx)?;
            cmp(cpu, cpu.eax, cpu.edx);
            if cpu.eax as i32 <= cpu.edx as i32 {
                cpu.eax = cpu.edx;
            }
        }
        add_flags(cpu, cpu.ecx, 4);
        cpu.ecx = cpu.ecx.wrapping_add(4);
        left = dec(cpu, left);
    }
    Ok(0)
}

/// Whether `value` is `none` or in `0..=max`, with retail's compares.
fn none_or_within(cpu: &mut CpuAbi, value: u32, max: u32) -> bool {
    cmp(cpu, value, u32::MAX);
    if value == u32::MAX {
        return true;
    }
    test(cpu, value, 32);
    if (value as i32) < 0 {
        return false;
    }
    cmp(cpu, value, max);
    value as i32 <= max as i32
}

/// TEST then `cmp max`: a count in `0..=max`.
fn count_within(cpu: &mut CpuAbi, value: u32, max: u32) -> bool {
    test(cpu, value, 32);
    if (value as i32) < 0 {
        return false;
    }
    cmp(cpu, value, max);
    value as i32 <= max as i32
}

fn parameters_valid(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    let parameters = cpu.ecx;
    push(cpu, m, 1, cpu.esi)?;
    push(cpu, m, 2, cpu.edi)?;
    let squads = m.u32(parameters)?;
    let mut valid = count_within(cpu, squads, 16);
    if valid {
        cpu.eax = m.u32(parameters.wrapping_add(0x184))?;
        valid = count_within(cpu, cpu.eax, 16);
    }
    if valid {
        set_al(cpu, 1);
    } else {
        clear_al(cpu);
    }
    let players = m.u32(parameters.wrapping_add(0x184))?;
    cpu.edx = 0;
    test(cpu, 0, 32);
    test(cpu, players, 32);
    if players as i32 <= 0 {
        return Ok(0);
    }
    add_flags(cpu, cpu.ecx, 0x248);
    cpu.ecx = cpu.ecx.wrapping_add(0x248);
    loop {
        test(cpu, cpu.eax & 0xff, 8);
        if cpu.eax & 0xff == 0 {
            return Ok(0);
        }
        cpu.eax = m.u32(cpu.ecx.wrapping_add(0x80))?;
        test(cpu, cpu.eax, 32);
        let mut valid = cpu.eax as i32 >= 0;
        if valid {
            cmp(cpu, cpu.eax, squads);
            valid = (cpu.eax as i32) < squads as i32;
        }
        if valid {
            cpu.eax = m.u32(cpu.ecx)?;
            valid = none_or_within(cpu, cpu.eax, 0x7f);
        }
        if valid {
            cpu.eax = m.u32(cpu.ecx.wrapping_add(0x40))?;
            valid = none_or_within(cpu, cpu.eax, 0x3fff_ffff);
        }
        if valid {
            set_al(cpu, 1);
        } else {
            clear_al(cpu);
        }
        cpu.edx = inc(cpu, cpu.edx);
        add_flags(cpu, cpu.ecx, 4);
        cpu.ecx = cpu.ecx.wrapping_add(4);
        cmp(cpu, cpu.edx, players);
        if cpu.edx as i32 >= players as i32 {
            return Ok(0);
        }
    }
}

// Updates.

/// State 2 with the waiting count in `0..=1023`.
fn set_gathering(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    let at = cpu.eax;
    cpu.ecx = 0;
    test(cpu, 0, 32);
    cmp(cpu, cpu.edx, 0);
    for offset in [4, 8, 12, 16, 20, 24] {
        m.set_u32(at.wrapping_add(offset), 0)?;
    }
    m.set_u32(at, 2)?;
    if cpu.edx as i32 >= 0 {
        cmp(cpu, cpu.edx, 0x3ff);
        if cpu.edx as i32 <= 0x3ff {
            m.set_u32(at.wrapping_add(20), cpu.edx)?;
            return Ok(0);
        }
        cpu.ecx = 0x3ff;
    }
    m.set_u32(at.wrapping_add(20), cpu.ecx)?;
    Ok(0)
}

fn assume_leadership(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    host_update(cpu, m, Spill::Saved, |cpu, m| {
        let session = cpu.edx;
        cpu.eax = m.u32(session.wrapping_add(0x72d8))?;
        let leader = m.u32(session.wrapping_add(0x50))?;
        cmp(cpu, leader, cpu.eax);
        if leader != cpu.eax {
            cpu.ecx = m.u32(session.wrapping_add(0x4c))?;
            m.set_u32(session.wrapping_add(0x50), cpu.eax)?;
            cpu.eax = m.u32(session.wrapping_add(0x7618))?;
            cpu.ecx = inc(cpu, cpu.ecx);
            cpu.eax = inc(cpu, cpu.eax);
            m.set_u32(session.wrapping_add(0x4c), cpu.ecx)?;
            m.set_u32(session.wrapping_add(0x7618), cpu.eax)?;
        }
        set_al(cpu, 1);
        Ok(())
    })?;
    Ok(0)
}

/// Only state 5 copies player EAX's 0x90 bytes: retail gates 7 out, then
/// gates 6, 7 and 8 out again.
fn set_player_properties(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    let session = cpu.edx;
    cpu.ecx = m.u32(session.wrapping_add(STATE))?;
    push(cpu, m, 1, cpu.esi)?;
    let player = cpu.eax;
    clear_al(cpu);
    if !active(cpu, cpu.ecx) {
        return Ok(4);
    }
    let state = cpu.ecx;
    cmp(cpu, state, 5);
    if state != 5 {
        cmp(cpu, state, 6);
        if state != 6 {
            cmp(cpu, state, 7);
            if state == 7 {
                return Ok(4);
            }
            cmp(cpu, state, 8);
            if state != 8 {
                m.set_u32(cpu.esp.wrapping_add(4), state)?;
                return Ok(4);
            }
        }
    }
    for gate in [7, 6, 8] {
        cmp(cpu, state, gate);
        if state == gate {
            return Ok(4);
        }
    }
    // A faulting copy shows IMUL's flags; the INCs below keep its CF.
    imul_flags(cpu, player, 0x13c);
    push(cpu, m, 2, cpu.edi)?;
    let to = player
        .wrapping_mul(0x13c)
        .wrapping_add(session)
        .wrapping_add(0x11c8);
    let from = arg(cpu, m, 1)?;
    copy(cpu, m, from, to, 0x24)?;
    cpu.ecx = m.u32(session.wrapping_add(0x4c))?;
    cpu.eax = m.u32(session.wrapping_add(0x7618))?;
    cpu.ecx = inc(cpu, cpu.ecx);
    cpu.eax = inc(cpu, cpu.eax);
    m.set_u32(session.wrapping_add(0x7618), cpu.eax)?;
    m.set_u32(session.wrapping_add(0x4c), cpu.ecx)?;
    set_al(cpu, 1);
    Ok(4)
}

fn clear_matchmaking_abort(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    host_update(cpu, m, Spill::Saved, |cpu, m| {
        let flag = cpu.edx.wrapping_add(0x49fc);
        let set = m.u8(flag)?;
        cmp8(cpu, set, 0);
        if set != 0 {
            m.set_u8(flag, 0)?;
            bump(cpu, m, cpu.edx)?;
        }
        set_al(cpu, 1);
        Ok(())
    })?;
    Ok(0)
}

fn set_matchmaking_result(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    host_update(cpu, m, Spill::Saved, |cpu, m| {
        let held = cpu.edx.wrapping_add(0x49f8);
        let result = m.u32(held)?;
        cmp(cpu, result, cpu.esi);
        if result != cpu.esi {
            let at = cpu.edx.wrapping_add(UPDATES);
            cpu.eax = m.u32(at)?;
            cpu.eax = inc(cpu, cpu.eax);
            m.set_u32(held, cpu.esi)?;
            m.set_u32(at, cpu.eax)?;
        }
        set_al(cpu, 1);
        Ok(())
    })?;
    Ok(0)
}

/// Seven words from EBX, copied only when they differ.
fn set_matchmaking_state(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    host_update(cpu, m, Spill::Saved, |cpu, m| {
        push(cpu, m, 2, cpu.ebp)?;
        push(cpu, m, 3, cpu.esi)?;
        push(cpu, m, 4, cpu.edi)?;
        let held = cpu.edx.wrapping_add(0x49cc);
        cpu.eax = held;
        test(cpu, 0, 32);
        let mut same = true;
        for at in word_offsets(cpu.eflags, 7) {
            let new = m.u32(cpu.ebx.wrapping_add(at))?;
            let old = m.u32(held.wrapping_add(at))?;
            cmp(cpu, new, old);
            same = new == old;
            if !same {
                break;
            }
        }
        if !same {
            cpu.eax = m.u32(cpu.edx.wrapping_add(UPDATES))?;
            cpu.eax = inc(cpu, cpu.eax);
            copy(cpu, m, cpu.ebx, held, 7)?;
            m.set_u32(cpu.edx.wrapping_add(UPDATES), cpu.eax)?;
        }
        set_al(cpu, 1);
        Ok(())
    })?;
    Ok(0)
}

fn set_game_instance(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    host_update(cpu, m, Spill::Argument, |cpu, m| {
        cpu.eax = arg(cpu, m, 1)?;
        cpu.ecx = arg(cpu, m, 2)?;
        m.set_u32(cpu.edx.wrapping_add(0x4da0), cpu.eax)?;
        bump(cpu, m, cpu.edx)?;
        m.set_u32(cpu.edx.wrapping_add(0x4da4), cpu.ecx)?;
        set_al(cpu, 1);
        Ok(())
    })?;
    Ok(8)
}

fn clear_end_game(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    host_update(cpu, m, Spill::Saved, |cpu, m| {
        m.set_u8(cpu.edx.wrapping_add(0x49c4), 0)?;
        bump(cpu, m, cpu.edx)?;
        set_al(cpu, 1);
        Ok(())
    })?;
    Ok(0)
}

fn set_random_seed(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    host_update(cpu, m, Spill::Argument, |cpu, m| {
        cpu.eax = arg(cpu, m, 1)?;
        m.set_u32(cpu.edx.wrapping_add(0x4da8), cpu.eax)?;
        bump(cpu, m, cpu.edx)?;
        set_al(cpu, 1);
        Ok(())
    })?;
    Ok(4)
}

/// The participants at EAX and the argument's block, or both cleared.
fn set_initial_participants(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    let session = cpu.edx;
    cpu.ecx = m.u32(session.wrapping_add(STATE))?;
    push(cpu, m, 1, cpu.esi)?;
    let participants = cpu.eax;
    cpu.eax = 0;
    test(cpu, 0, 32);
    if !active(cpu, cpu.ecx) {
        return Ok(4);
    }
    if !hosting(cpu, cpu.ecx) {
        m.set_u32(cpu.esp.wrapping_add(4), cpu.ecx)?;
        return Ok(4);
    }
    cmp(cpu, participants, 0);
    push(cpu, m, 2, cpu.edi)?;
    let (flag, ids, data) = (
        session.wrapping_add(0x4f20),
        session.wrapping_add(0x4f24),
        session.wrapping_add(0x4f90),
    );
    if participants != 0 {
        cpu.eax = m.u32(session.wrapping_add(UPDATES))?;
        m.set_u8(flag, 1)?;
        copy(cpu, m, participants, ids, 0x1b)?;
        let from = arg(cpu, m, 1)?;
        copy(cpu, m, from, data, 0x390)?;
        cpu.eax = inc(cpu, cpu.eax);
        m.set_u32(session.wrapping_add(UPDATES), cpu.eax)?;
    } else {
        m.set_u8(flag, 0)?;
        test(cpu, 0, 32);
        zero(cpu, m, ids, 0x1b)?;
        zero(cpu, m, data, 0x390)?;
        bump(cpu, m, session)?;
    }
    cpu.ecx = 0;
    set_al(cpu, 1);
    Ok(4)
}

fn set_gateway_session(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    host_update(cpu, m, Spill::Saved, |cpu, m| {
        test(cpu, cpu.esi, 32);
        set_al(cpu, 1);
        let present = cpu.edx.wrapping_add(0x4998);
        if cpu.esi == 0 {
            cpu.ecx = m.u32(cpu.edx.wrapping_add(UPDATES))?;
            cpu.ecx = inc(cpu, cpu.ecx);
            m.set_u8(present, 0)?;
            m.set_u32(cpu.edx.wrapping_add(UPDATES), cpu.ecx)?;
        } else {
            m.set_u8(present, 1)?;
            for at in [0, 4] {
                cpu.ecx = m.u32(cpu.esi.wrapping_add(at))?;
                m.set_u32(cpu.edx.wrapping_add(0x4999 + at), cpu.ecx)?;
            }
            bump(cpu, m, cpu.edx)?;
        }
        Ok(())
    })?;
    Ok(0)
}

/// Returns false whatever it does.
fn set_voice_repeater(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    let session = cpu.ecx;
    cpu.eax = m.u32(session.wrapping_add(STATE))?;
    if active(cpu, cpu.eax) {
        if hosting(cpu, cpu.eax) {
            cpu.eax = arg(cpu, m, 1)?;
            m.set_u32(session.wrapping_add(0x5e20), cpu.eax)?;
            bump(cpu, m, session)?;
        } else {
            m.set_u32(cpu.esp.wrapping_add(4), cpu.eax)?;
        }
    }
    clear_al(cpu);
    Ok(4)
}

fn reset_connection(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    let session = cpu.edx;
    cpu.eax = m.u32(session.wrapping_add(0x7650))?;
    cpu.eax = inc(cpu, cpu.eax);
    crate::callback_abi::push(cpu, m, cpu.edi)?;
    m.set_u32(session.wrapping_add(0x7650), cpu.eax)?;
    cpu.eax = 0;
    test(cpu, 0, 32);
    cpu.ecx = 13;
    cpu.edi = session.wrapping_add(0x761c);
    // REP STOSD commits one word at a time. A fault leaves the remaining
    // count and the address of the first word that could not be written.
    let stride = if cpu.eflags & 0x400 == 0 { 4 } else { -4 };
    while cpu.ecx != 0 {
        m.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add_signed(stride);
        cpu.ecx -= 1;
    }
    cpu.eax = u32::MAX;
    test(cpu, cpu.eax, 32);
    m.set_u32(session.wrapping_add(0x7654), cpu.eax)?;
    m.set_u32(session.wrapping_add(0x7658), cpu.eax)?;
    cpu.edi = crate::callback_abi::pop(cpu, m)?;
    Ok(0)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    METHODS.iter().map(|method| method.entry)
}

/// These methods call and jump to nothing.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    std::iter::empty()
}

fn invoke(run: Run, cpu: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let pop = run(cpu, m)?;
    m.ret(cpu, pop)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let method = METHODS
            .iter()
            .find(|method| method.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown session method at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none(),
            "duplicate session method at {entry:#x}"
        );
        ensure!(
            fnv1a(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected session method at {entry:#x}"
        );
        let run = method.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            invoke(run, cpu, &mut ctx.memory())
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
