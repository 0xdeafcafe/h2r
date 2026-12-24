//! The game results records: the statistic bumps made while a game is
//! recorded, the readers of the finished results, the event ring and the
//! machine list. Each leaves the registers, flags and stack bytes retail's
//! body leaves. See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::fnv64 as hash;
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:result_records";
pub(crate) const NAME: &str = "Game results record";

// Statistics are recorded while the first is set and the second is clear; the
// finished results are readable while both of the other pair are set.
const RECORDING: u32 = 0x0051_0ca0;
const RECORDING_DONE: u32 = 0x0051_0ca1;
const FINAL: u32 = 0x0051_0cb0;
const FINAL_VALID: u32 = 0x0051_0cb1;
const EVENT_NEXT: u32 = 0x0051_0ca4;
const EVENTS: u32 = 0x0051_5c34;
const EVENT_COUNT: u32 = 1000;
const EVENT_WORDS: u32 = 9;
const GAME_TYPE: u32 = 0x0051_0e2c;
const GAME_FLAGS: u32 = 0x0051_0e30;
const PLAYERS: u32 = 0x0051_1034;
const PLAYER_SIZE: u32 = 0xa4;
const TEAMS: u32 = 0x0051_1a74;
const TEAM_SIZE: u32 = 24;
const PLAYER_STATS: u32 = 0x0051_1bf4;
const TEAM_STATS: u32 = 0x0051_5694;
const PLAYER_VERSUS: u32 = 0x0051_5294;
const MEDALS: u32 = 0x0051_1c4e;
const DAMAGE: u32 = 0x0051_1c90;
// Minimum and maximum pairs, 16 bytes apart.
const STATISTIC_LIMITS: u32 = 0x0046_ddc8;
const VERSUS_LIMITS: u32 = 0x0046_e108;
const MEDAL_LIMITS: u32 = 0x0046_e128;
const EMPTY_NAME: u32 = 0x0045_0aac;
const DATUMS: u32 = 0x004e_8c24;
const MACHINES: u32 = 0xdc24;

/// Where the final statistic's call of the internal reader returns.
const GET_INTERNAL: u32 = 0x0019_6960;
const GET_INTERNAL_RETURN: u32 = 0x0019_69c0;
const READ_BITS: u32 = 0x0019_59c0;
const READ_BITS_RETURN: u32 = 0x0019_7621;
const POSITION: u32 = 0x000b_9dd0;
const POSITION_RETURN: u32 = 0x0019_950c;

type Step = fn(&mut CpuAbi, &mut Guest) -> Result<TransferAbi, GuestFault>;

struct Body {
    entry: u32,
    len: u32,
    /// FNV-1a of the retail body.
    hash: u64,
    run: Step,
    /// The callee's return site and what follows it.
    resume: Option<(u32, Step)>,
}

const fn leaf(entry: u32, len: u32, hash: u64, run: Step) -> Body {
    Body {
        entry,
        len,
        hash,
        run,
        resume: None,
    }
}

#[rustfmt::skip]
static BODIES: &[Body] = &[
    leaf(0x1967d0, 214, 0x1b28_2d73_9973_801e, statistic_increment),
    leaf(0x1968b0, 161, 0x06ff_dc87_3b4c_0d55, statistic_set),
    leaf(GET_INTERNAL, 57, 0x2570_8afe_c9da_0379, statistic_get),
    Body {
        entry: 0x1969a0, len: 35, hash: 0xa346_d136_27d3_85a0,
        run: final_statistic, resume: Some((GET_INTERNAL_RETURN, statistic_read)),
    },
    leaf(0x1969d0, 60, 0xef6b_2bc3_a3d1_20a4, final_damage),
    leaf(0x196a10, 53, 0x87d6_bdbb_0d32_da43, final_medal),
    leaf(0x196a50, 57, 0x2f35_87e9_e01e_6baf, final_versus),
    leaf(0x196a90, 28, 0x5603_bcd2_1733_7088, final_game_type),
    leaf(0x196ab0, 66, 0x0037_907f_107a_60ba, set_score_and_standing),
    leaf(0x196b70, 51, 0xd55b_e080_a61f_853d, final_player_score),
    leaf(0x196bb0, 55, 0xe3d2_25ff_28f0_4846, final_team_score),
    leaf(0x196bf0, 109, 0xaff1_6284_72e4_07ee, final_player_standing),
    leaf(0x196c60, 55, 0xa1e1_1d97_7356_a0c4, final_team_standing),
    leaf(0x196ca0, 53, 0x1bf9_fd9e_81af_a130, final_player_name),
    leaf(0x196ce0, 50, 0x19db_6ac2_556e_500c, final_player_identifier),
    leaf(0x196d20, 42, 0x46ae_04d1_355b_5599, final_player_team),
    leaf(0x196d50, 74, 0x4c3f_4a87_d1b0_e739, final_player_appearance),
    leaf(0x196da0, 42, 0x4d73_4846_b452_11ae, final_player_skill),
    leaf(0x196dd0, 130, 0xb200_b3df_9780_7897, versus_increment),
    leaf(0x1970a0, 117, 0x69b2_5651_8f78_799d, medal_increment),
    leaf(0x197120, 63, 0xd43a_ea04_dd22_d7c2, insert_event),
    Body {
        entry: 0x197590, len: 236, hash: 0x6260_e6f5_5e57_0028,
        run: decode_statistics, resume: Some((READ_BITS_RETURN, decoded_bits)),
    },
    leaf(0x1991f0, 92, 0x647b_e030_399d_68a5, add_machine),
    leaf(0x199290, 118, 0x7c20_2f9c_fab3_acec, host_machine_index),
    Body {
        entry: 0x1994d0, len: 66, hash: 0x6509_0c82_97b2_463c,
        run: player_position, resume: Some((POSITION_RETURN, positioned)),
    },
];

fn sext8(v: u8) -> u32 {
    v as i8 as u32
}

fn sext16(v: u16) -> u32 {
    v as i16 as u32
}

fn set_low8(register: &mut u32, value: u8) {
    *register = *register & !0xff | u32::from(value);
}

fn read16(mem: &Guest, at: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(at)?))
}

fn write16(mem: &mut Guest, at: u32, value: u16) -> Result<(), GuestFault> {
    mem.write(at, value.to_le_bytes())
}

/// The dword `n` above ESP.
fn stack(cpu: &CpuAbi, mem: &Guest, n: u32) -> Result<u32, GuestFault> {
    mem.u32(cpu.esp.wrapping_add(n))
}

/// The word a PUSH leaves `depth` bytes below ESP.
fn saved(cpu: &CpuAbi, mem: &mut Guest, depth: u32, value: u32) -> Result<(), GuestFault> {
    mem.set_u32(cpu.esp.wrapping_sub(depth), value)
}

type Register = fn(&mut CpuAbi) -> &mut u32;

fn a(cpu: &mut CpuAbi) -> &mut u32 {
    &mut cpu.eax
}

fn c(cpu: &mut CpuAbi) -> &mut u32 {
    &mut cpu.ecx
}

fn d(cpu: &mut CpuAbi) -> &mut u32 {
    &mut cpu.edx
}

/// `test` of a byte: answers whether it is set.
fn test8(cpu: &mut CpuAbi, value: u8) -> bool {
    logic_flags(cpu, sext8(value));
    value != 0
}

/// `mov r8, [at]; test r8, r8` into the low byte of `register`.
fn flag(cpu: &mut CpuAbi, mem: &Guest, at: u32, register: Register) -> Result<bool, GuestFault> {
    let value = mem.u8(at)?;
    set_low8(register(cpu), value);
    Ok(test8(cpu, value))
}

/// `cmp register, value`, answering whether they were equal.
fn is(cpu: &mut CpuAbi, register: u32, value: u32) -> bool {
    sub_flags(cpu, register, value, 32);
    register == value
}

/// Reads a counter's low 15 bits into EAX; the top one marks a change.
fn counter(cpu: &mut CpuAbi, mem: &Guest, at: u32) -> Result<(), GuestFault> {
    cpu.eax = u32::from(read16(mem, at)? & 0x7fff);
    logic_flags(cpu, cpu.eax);
    Ok(())
}

/// Replaces a counter's low 15 bits and keeps its top bit; answers the
/// stored word.
fn store_counter(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    at: u32,
    old: u16,
    value: u32,
) -> Result<u16, GuestFault> {
    let new = old ^ ((old ^ value as u16) & 0x7fff);
    logic_flags(cpu, sext16(new));
    write16(mem, at, new)?;
    Ok(new)
}

/// Retail's signed clamp: the lower bound wins when it is not reached.
fn clamp(value: u32, min: u32, max: u32) -> u32 {
    if (value as i32) < (min as i32) {
        min
    } else if value as i32 > max as i32 {
        max
    } else {
        value
    }
}

/// Adds `delta` to the counter at `at`; answers the old, clamped and stored
/// values.
fn bump(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    at: u32,
    delta: u32,
    (min, max): (u32, u32),
) -> Result<[u32; 3], GuestFault> {
    let old = read16(mem, at)?;
    let value = clamp(u32::from(old & 0x7fff).wrapping_add(delta), min, max);
    // Increment finishes with a 32-bit XOR on a zero-extended word.
    // The setter instead XORs the destination word in place.
    let new = old ^ ((old ^ value as u16) & 0x7fff);
    logic_flags(cpu, u32::from(new));
    write16(mem, at, new)?;
    Ok([u32::from(old), value, u32::from(new)])
}

fn limits(mem: &Guest, table: u32, statistic: u32) -> Result<(u32, u32), GuestFault> {
    let at = table.wrapping_add(statistic.wrapping_shl(4));
    Ok((
        u32::from(read16(mem, at)?),
        u32::from(read16(mem, at.wrapping_add(2))?),
    ))
}

fn player_statistic(player: u32, statistic: u32) -> u32 {
    PLAYER_STATS.wrapping_add(
        player
            .wrapping_mul(0x1b5)
            .wrapping_add(statistic)
            .wrapping_mul(2),
    )
}

fn team_statistic(team: u32, statistic: u32) -> u32 {
    TEAM_STATS.wrapping_add(
        team.wrapping_mul(0x2d)
            .wrapping_add(statistic)
            .wrapping_mul(2),
    )
}

/// ECX statistic, EAX player, EDX team, one stack argument: the amount.
fn statistic_increment(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let (statistic, team) = (cpu.ecx, cpu.edx);
    saved(cpu, mem, 4, statistic)?;
    saved(cpu, mem, 8, cpu.ebx)?;
    let recording = mem.u8(RECORDING)?;
    let recording = test8(cpu, recording);
    saved(cpu, mem, 12, cpu.esi)?;
    if !recording {
        return mem.ret(cpu, 4);
    }
    let done = mem.u8(RECORDING_DONE)?;
    if test8(cpu, done) {
        return mem.ret(cpu, 4);
    }
    let (min, max) = limits(mem, STATISTIC_LIMITS, statistic)?;
    let delta = stack(cpu, mem, 4)?;
    cpu.edx = min;
    saved(cpu, mem, 16, cpu.edi)?;
    // The maximum lands in the pushed ECX, which the epilogue pops.
    saved(cpu, mem, 4, max)?;
    if !is(cpu, cpu.eax, u32::MAX) {
        let at = player_statistic(cpu.eax, statistic);
        saved(cpu, mem, 20, cpu.ebp)?;
        cpu.eax = bump(cpu, mem, at, delta, (min, max))?[0];
    }
    if !is(cpu, team, u32::MAX) {
        let [old, _, new] = bump(cpu, mem, team_statistic(team, statistic), delta, (min, max))?;
        (cpu.eax, cpu.edx) = (old, new);
    }
    cpu.ecx = max;
    mem.ret(cpu, 4)
}

/// ESI statistic, ECX player, EAX team, EBX the value.
fn statistic_set(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let (statistic, team, player) = (cpu.esi, cpu.eax, cpu.ecx);
    saved(cpu, mem, 4, cpu.ecx)?;
    saved(cpu, mem, 8, cpu.edi)?;
    if !flag(cpu, mem, RECORDING, a)? || flag(cpu, mem, RECORDING_DONE, a)? {
        return mem.ret(cpu, 0);
    }
    cpu.eax = statistic.wrapping_shl(4);
    let (min, max) = limits(mem, STATISTIC_LIMITS, statistic)?;
    cpu.edx = min;
    saved(cpu, mem, 12, cpu.ebp)?;
    saved(cpu, mem, 4, max)?;
    let value = clamp(cpu.ebx, min, max);
    if !is(cpu, player, u32::MAX) {
        cpu.eax = player_statistic(player, statistic);
        let old = read16(mem, cpu.eax)?;
        store_counter(cpu, mem, cpu.eax, old, value)?;
    }
    if !is(cpu, team, u32::MAX) {
        cpu.eax = team_statistic(team, statistic);
        cpu.edx = value;
        let old = read16(mem, cpu.eax)?;
        store_counter(cpu, mem, cpu.eax, old, value)?;
    }
    cpu.ecx = max;
    mem.ret(cpu, 0)
}

/// ESI statistic, ECX player, EDX team; the team's counter wins.
fn read_statistic(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.eax = u32::MAX;
    if !is(cpu, cpu.ecx, u32::MAX) {
        cpu.ecx = cpu.ecx.wrapping_mul(0x1b5).wrapping_add(cpu.esi);
        counter(cpu, mem, PLAYER_STATS.wrapping_add(cpu.ecx.wrapping_mul(2)))?;
    }
    if !is(cpu, cpu.edx, u32::MAX) {
        cpu.edx = cpu.edx.wrapping_mul(0x2d).wrapping_add(cpu.esi);
        counter(cpu, mem, TEAM_STATS.wrapping_add(cpu.edx.wrapping_mul(2)))?;
    }
    Ok(())
}

fn statistic_get(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    read_statistic(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EAX = `none`, then whether the finished results can be read.
fn readable(
    cpu: &mut CpuAbi,
    mem: &Guest,
    none: u32,
    register: Register,
) -> Result<bool, GuestFault> {
    cpu.eax = none;
    Ok(flag(cpu, mem, FINAL, register)? && flag(cpu, mem, FINAL_VALID, register)?)
}

/// The internal reader is also an entry, and can be overridden independently.
fn final_statistic(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if readable(cpu, mem, u32::MAX, c)? {
        cpu.ecx = stack(cpu, mem, 4)?;
        return mem.call(cpu, GET_INTERNAL, GET_INTERNAL_RETURN);
    }
    statistic_read(cpu, mem)
}

fn statistic_read(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    mem.ret(cpu, 4)
}

fn final_damage(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if readable(cpu, mem, u32::MAX, d)? {
        cpu.edx = stack(cpu, mem, 4)?;
        let damage = stack(cpu, mem, 8)?;
        cpu.ecx = cpu
            .ecx
            .wrapping_mul(0x1b5)
            .wrapping_add(cpu.edx)
            .wrapping_add(damage.wrapping_mul(8));
        counter(cpu, mem, DAMAGE.wrapping_add(cpu.ecx.wrapping_mul(2)))?;
    }
    mem.ret(cpu, 8)
}

fn final_medal(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if readable(cpu, mem, u32::MAX, d)? {
        cpu.edx = stack(cpu, mem, 4)?;
        cpu.ecx = cpu.ecx.wrapping_mul(0x1b5).wrapping_add(cpu.edx);
        counter(cpu, mem, MEDALS.wrapping_add(cpu.ecx.wrapping_mul(2)))?;
    }
    mem.ret(cpu, 4)
}

fn final_versus(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if readable(cpu, mem, u32::MAX, d)? {
        cpu.edx = stack(cpu, mem, 4)?;
        let other = stack(cpu, mem, 8)?;
        let row = cpu.ecx.wrapping_shl(4).wrapping_add(cpu.edx);
        cpu.ecx = other.wrapping_add(row.wrapping_mul(2));
        counter(
            cpu,
            mem,
            PLAYER_VERSUS.wrapping_add(cpu.ecx.wrapping_mul(2)),
        )?;
    }
    mem.ret(cpu, 8)
}

fn final_game_type(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if readable(cpu, mem, 0, c)? {
        cpu.eax = mem.u32(GAME_TYPE)?;
    }
    mem.ret(cpu, 0)
}

/// EAX player; two stack arguments: the score and the standing.
fn set_score_and_standing(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if flag(cpu, mem, RECORDING, c)?
        && !flag(cpu, mem, FINAL_VALID, c)?
        && !is(cpu, cpu.eax, u32::MAX)
    {
        cpu.eax = cpu.eax.wrapping_mul(PLAYER_SIZE);
        if flag(cpu, mem, PLAYERS.wrapping_add(cpu.eax), c)? {
            let score = read16(mem, cpu.esp.wrapping_add(4))?;
            cpu.ecx = cpu.ecx & !0xffff | u32::from(score);
            let standing = mem.u8(cpu.esp.wrapping_add(8))?;
            set_low8(&mut cpu.edx, standing);
            write16(mem, cpu.eax.wrapping_add(PLAYERS + 0xa2), score)?;
            mem.set_u8(cpu.eax.wrapping_add(PLAYERS + 0xa0), standing)?;
        }
    }
    mem.ret(cpu, 8)
}

/// ECX player, scaled to its record: the record's address if it is in use.
fn player(cpu: &mut CpuAbi, mem: &Guest) -> Result<Option<u32>, GuestFault> {
    if is(cpu, cpu.ecx, u32::MAX) {
        return Ok(None);
    }
    cpu.ecx = cpu.ecx.wrapping_mul(PLAYER_SIZE);
    let record = PLAYERS.wrapping_add(cpu.ecx);
    Ok(flag(cpu, mem, record, d)?.then_some(record))
}

/// ECX team, below `count`, scaled to its record: the record's address if it
/// is in use.
fn team(cpu: &mut CpuAbi, mem: &Guest, count: u32) -> Result<Option<u32>, GuestFault> {
    logic_flags(cpu, cpu.ecx);
    if (cpu.ecx as i32) < 0 {
        return Ok(None);
    }
    sub_flags(cpu, cpu.ecx, count, 32);
    if cpu.ecx >= count {
        return Ok(None);
    }
    cpu.ecx *= TEAM_SIZE;
    let record = TEAMS + cpu.ecx;
    Ok(flag(cpu, mem, record, d)?.then_some(record))
}

fn final_player_score(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if readable(cpu, mem, 0, d)?
        && let Some(record) = player(cpu, mem)?
    {
        cpu.eax = sext16(read16(mem, record.wrapping_add(0xa2))?);
    }
    mem.ret(cpu, 0)
}

fn final_team_score(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if readable(cpu, mem, 0, d)?
        && let Some(record) = team(cpu, mem, 8)?
    {
        cpu.eax = sext16(read16(mem, record + 2)?);
    }
    mem.ret(cpu, 0)
}

/// With bit 0 of the game's flags, a team game, the standing is the player's
/// team's.
fn final_player_standing(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if readable(cpu, mem, u32::MAX, d)?
        && let Some(record) = player(cpu, mem)?
    {
        let teams = mem.u8(GAME_FLAGS)? & 1;
        if !test8(cpu, teams) {
            cpu.eax = sext8(mem.u8(record.wrapping_add(0xa0))?);
        } else {
            cpu.ecx = sext8(mem.u8(record.wrapping_add(0x8c))?);
            if is(cpu, cpu.ecx, u32::MAX) {
                cpu.eax = u32::MAX;
                logic_flags(cpu, u32::MAX);
            } else if let Some(record) = team(cpu, mem, 16)? {
                cpu.eax = sext8(mem.u8(record + 1)?);
            }
        }
    }
    mem.ret(cpu, 0)
}

fn final_team_standing(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if readable(cpu, mem, 0, d)?
        && let Some(record) = team(cpu, mem, 8)?
    {
        cpu.eax = sext8(mem.u8(record + 1)?);
    }
    mem.ret(cpu, 0)
}

fn final_player_name(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let open = flag(cpu, mem, FINAL, d)?;
    cpu.eax = EMPTY_NAME;
    if open
        && flag(cpu, mem, FINAL_VALID, d)?
        && let Some(record) = player(cpu, mem)?
    {
        cpu.eax = record.wrapping_add(0x10);
    }
    mem.ret(cpu, 0)
}

fn final_player_identifier(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if readable(cpu, mem, 0, d)?
        && let Some(record) = player(cpu, mem)?
    {
        cpu.eax = record.wrapping_add(2);
    }
    mem.ret(cpu, 0)
}

fn final_player_team(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = u32::MAX;
    if flag(cpu, mem, FINAL_VALID, d)?
        && let Some(record) = player(cpu, mem)?
    {
        cpu.eax = sext8(mem.u8(record.wrapping_add(0x8c))?);
    }
    mem.ret(cpu, 0)
}

/// EAX player, ECX out: its 16 appearance bytes, or zeros.
fn final_player_appearance(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if flag(cpu, mem, FINAL_VALID, d)? && !is(cpu, cpu.eax, u32::MAX) {
        cpu.eax = cpu.eax.wrapping_mul(PLAYER_SIZE);
        if flag(cpu, mem, PLAYERS.wrapping_add(cpu.eax), d)? {
            cpu.eax = cpu.eax.wrapping_add(PLAYERS + 0x50);
            for offset in [0, 4, 8] {
                cpu.edx = mem.u32(cpu.eax.wrapping_add(offset))?;
                mem.set_u32(cpu.ecx.wrapping_add(offset), cpu.edx)?;
            }
            cpu.eax = mem.u32(cpu.eax.wrapping_add(12))?;
            mem.set_u32(cpu.ecx.wrapping_add(12), cpu.eax)?;
            return mem.ret(cpu, 0);
        }
    }
    cpu.edx = 0;
    logic_flags(cpu, 0);
    for offset in [0, 4, 8, 12] {
        mem.set_u32(cpu.ecx.wrapping_add(offset), 0)?;
    }
    mem.ret(cpu, 0)
}

fn final_player_skill(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = u32::MAX;
    if flag(cpu, mem, FINAL_VALID, d)?
        && let Some(record) = player(cpu, mem)?
    {
        cpu.eax = sext16(read16(mem, record.wrapping_add(0x98))?);
    }
    mem.ret(cpu, 0)
}

/// ECX player, EAX statistic, EBX amount, one stack argument: the other
/// player.
fn versus_increment(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if !flag(cpu, mem, RECORDING, d)? || flag(cpu, mem, RECORDING_DONE, d)? {
        return mem.ret(cpu, 4);
    }
    cpu.edx = stack(cpu, mem, 4)?;
    let row = cpu.ecx.wrapping_shl(4).wrapping_add(cpu.edx);
    saved(cpu, mem, 4, cpu.esi)?;
    let index = cpu.eax.wrapping_add(row.wrapping_mul(2));
    let limits = limits(mem, VERSUS_LIMITS, cpu.eax)?;
    saved(cpu, mem, 8, cpu.edi)?;
    let at = PLAYER_VERSUS.wrapping_add(index.wrapping_mul(2));
    let [old, value, new] = bump(cpu, mem, at, cpu.ebx, limits)?;
    (cpu.eax, cpu.ecx, cpu.edx) = (old, value, new);
    mem.ret(cpu, 4)
}

/// ECX player, EAX medal, EBX amount.
fn medal_increment(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if !flag(cpu, mem, RECORDING, d)? || flag(cpu, mem, RECORDING_DONE, d)? {
        return mem.ret(cpu, 0);
    }
    let index = cpu.ecx.wrapping_mul(0x1b5).wrapping_add(cpu.eax);
    let limits = limits(mem, MEDAL_LIMITS, cpu.eax)?;
    saved(cpu, mem, 4, cpu.esi)?;
    saved(cpu, mem, 8, cpu.edi)?;
    let at = MEDALS.wrapping_add(index.wrapping_mul(2));
    let [old, value, new] = bump(cpu, mem, at, cpu.ebx, limits)?;
    (cpu.eax, cpu.ecx, cpu.edx) = (old, value, new);
    mem.ret(cpu, 0)
}

/// EDX the event: nine dwords into the ring.
fn insert_event(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if !flag(cpu, mem, RECORDING, a)? || flag(cpu, mem, RECORDING_DONE, a)? {
        return mem.ret(cpu, 0);
    }
    let next = mem.u32(EVENT_NEXT)?;
    saved(cpu, mem, 4, cpu.esi)?;
    saved(cpu, mem, 8, cpu.edi)?;
    let mut to = EVENTS.wrapping_add(next.wrapping_mul(4 * EVENT_WORDS));
    let mut from = cpu.edx;
    // REP MOVSD walks down with DF set.
    let step = if cpu.eflags & 0x400 == 0 {
        4
    } else {
        4u32.wrapping_neg()
    };
    for _ in 0..EVENT_WORDS {
        let word = mem.u32(from)?;
        mem.set_u32(to, word)?;
        (from, to) = (from.wrapping_add(step), to.wrapping_add(step));
    }
    let next = next.wrapping_add(1);
    (cpu.eax, cpu.ecx, cpu.edx) = (next / EVENT_COUNT, EVENT_COUNT, next % EVENT_COUNT);
    // DIV leaves the six status flags undefined.
    cpu.eflags &= !0x8d5;
    cpu.eflags_defined &= !0x8d5;
    mem.set_u32(EVENT_NEXT, cpu.edx)?;
    mem.ret(cpu, 0)
}

/// EAX the bit stream, EBX the counters; stack: the count and the
/// descriptors. Each counter gets its "changed" bit from the stream, and a
/// changed one its value. AL answers whether every value was in range.
fn decode_statistics(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    sub_flags(cpu, cpu.esp, 8, 32);
    cpu.esp = cpu.esp.wrapping_sub(8);
    cpu.ecx = stack(cpu, mem, 0xc)?;
    saved(cpu, mem, 4, cpu.esi)?;
    saved(cpu, mem, 8, cpu.edi)?;
    cpu.esp = cpu.esp.wrapping_sub(8);
    cpu.edi = cpu.eax;
    set_low8(&mut cpu.eax, 1);
    cpu.esi = 0;
    logic_flags(cpu, cpu.ecx);
    mem.set_u8(cpu.esp.wrapping_add(0xb), 1)?;
    if cpu.ecx as i32 <= 0 {
        return decoded(cpu, mem);
    }
    let descriptors = stack(cpu, mem, 0x18)?;
    add_flags(cpu, descriptors, 8);
    cpu.eax = descriptors.wrapping_add(8);
    mem.set_u32(cpu.esp.wrapping_add(0x18), cpu.eax)?;
    cpu.esp = cpu.esp.wrapping_sub(4);
    mem.set_u32(cpu.esp, cpu.ebp)?;
    decode_from(cpu, mem)
}

/// The loop from a counter's changed bit up to the next call or the end.
fn decode_from(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    loop {
        let bits = mem.u32(cpu.edi.wrapping_add(4))?.wrapping_shl(3);
        cpu.ebp = mem.u32(cpu.edi.wrapping_add(0x10))?;
        cpu.ecx = bits;
        set_low8(&mut cpu.eax, 0);
        if cpu.ebp as i32 <= bits as i32 {
            // The signed bit and byte of the position.
            let position = cpu.ebp as i32;
            let mask = 1u32 << (position % 8 & 31);
            cpu.ecx = mask;
            cpu.edx = mem.u32(cpu.edi)?;
            cpu.eax = (position.wrapping_add((position >> 31) & 7) >> 3) as u32;
            let byte = mem.u8(cpu.eax.wrapping_add(cpu.edx))?;
            set_low8(&mut cpu.eax, u8::from(byte & mask as u8 != 0));
        }
        cpu.ebp = cpu.ebp.wrapping_add(1);
        cpu.eax = cpu.eax & !0xffff | cpu.eax & 0xff;
        mem.set_u32(cpu.edi.wrapping_add(0x10), cpu.ebp)?;
        let at = cpu.ebx.wrapping_add(cpu.esi.wrapping_mul(2));
        cpu.ecx = u32::from(read16(mem, at)? & 0x7fff);
        cpu.eax = cpu.eax.wrapping_shl(15) | cpu.ecx;
        test8(cpu, (cpu.eax >> 8) as u8);
        write16(mem, at, cpu.eax as u16)?;
        if cpu.eax & 0x8000 != 0 {
            cpu.edx = stack(cpu, mem, 0x1c)?;
            cpu.eax = mem.u32(cpu.edx.wrapping_add(4))?;
            cpu.esp = cpu.esp.wrapping_sub(4);
            mem.set_u32(cpu.esp, cpu.eax)?;
            return mem.call(cpu, READ_BITS, READ_BITS_RETURN);
        }
        if !next_statistic(cpu, mem)? {
            return finish(cpu, mem);
        }
    }
}

fn next_statistic(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.ecx = stack(cpu, mem, 0x1c)?;
    cpu.eax = stack(cpu, mem, 0x18)?;
    cpu.esi = cpu.esi.wrapping_add(1);
    cpu.ecx = cpu.ecx.wrapping_add(0x10);
    sub_flags(cpu, cpu.esi, cpu.eax, 32);
    mem.set_u32(cpu.esp.wrapping_add(0x1c), cpu.ecx)?;
    Ok((cpu.esi as i32) < cpu.eax as i32)
}

/// After the stream's read: add the minimum, check the range, store.
fn decoded_bits(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = stack(cpu, mem, 0x1c)?;
    cpu.edx = u32::from(read16(mem, cpu.ecx)?);
    cpu.eax = cpu.eax.wrapping_add(cpu.edx);
    let valid = mem.u8(cpu.esp.wrapping_add(0xf))?;
    set_low8(&mut cpu.edx, valid);
    let mut valid = valid != 0;
    if valid {
        cpu.ecx = u32::from(read16(mem, cpu.ecx.wrapping_add(2))?);
        valid = cpu.eax as i32 <= cpu.ecx as i32;
    }
    mem.set_u8(cpu.esp.wrapping_add(0xf), valid.into())?;
    let at = cpu.ebx.wrapping_add(cpu.esi.wrapping_mul(2));
    let old = read16(mem, at)?;
    cpu.edx = u32::from((old ^ cpu.eax as u16) & 0x7fff);
    write16(mem, at, old ^ cpu.edx as u16)?;
    if next_statistic(cpu, mem)? {
        decode_from(cpu, mem)
    } else {
        finish(cpu, mem)
    }
}

fn finish(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let valid = mem.u8(cpu.esp.wrapping_add(0xf))?;
    set_low8(&mut cpu.eax, valid);
    cpu.ebp = mem.u32(cpu.esp)?;
    cpu.esp = cpu.esp.wrapping_add(4);
    decoded(cpu, mem)
}

fn decoded(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edi = mem.u32(cpu.esp)?;
    cpu.esi = mem.u32(cpu.esp.wrapping_add(4))?;
    cpu.esp = cpu.esp.wrapping_add(8);
    add_flags(cpu, cpu.esp, 8);
    cpu.esp = cpu.esp.wrapping_add(8);
    mem.ret(cpu, 8)
}

/// EDX the list's owner, EDI a six-byte address: fills the first free of
/// sixteen 11-byte entries and answers its index, or -1.
fn add_machine(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    saved(cpu, mem, 4, cpu.ebx)?;
    saved(cpu, mem, 8, cpu.esi)?;
    let used = cpu.edx.wrapping_add(MACHINES + 6);
    let mut index = 0;
    while mem.u8(used.wrapping_add(11 * index))? != 0 {
        index += 1;
        if index == 16 {
            (cpu.eax, cpu.ecx) = (u32::MAX, used.wrapping_add(11 * 16));
            sub_flags(cpu, 16, 16, 32);
            return mem.ret(cpu, 0);
        }
    }
    let record = cpu.edx.wrapping_add(11 * index);
    let at = record.wrapping_add(MACHINES);
    mem.set_u32(at, 0)?;
    mem.set_u32(at.wrapping_add(4), 0)?;
    write16(mem, at.wrapping_add(8), 0)?;
    mem.set_u8(at.wrapping_add(10), 0)?;
    mem.set_u8(record.wrapping_add(MACHINES + 6), 1)?;
    logic_flags(cpu, 0);
    let low = mem.u32(cpu.edi)?;
    mem.set_u32(at, low)?;
    let high = read16(mem, cpu.edi.wrapping_add(4))?;
    write16(mem, at.wrapping_add(4), high)?;
    (cpu.eax, cpu.ecx, cpu.edx) = (index, at, low & !0xffff | u32::from(high));
    mem.ret(cpu, 0)
}

/// EDX the list's owner: the first of sixteen entries with both of its bytes
/// set, four at a time. EBX and ESI are pushed and popped.
fn host_machine_index(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let esi = cpu.esi;
    saved(cpu, mem, 4, cpu.ebx)?;
    saved(cpu, mem, 8, esi)?;
    cpu.eax = u32::MAX;
    cpu.ecx = 2;
    add_flags(cpu, cpu.edx, MACHINES + 8);
    cpu.edx = cpu.edx.wrapping_add(MACHINES + 8);
    'found: while is(cpu, cpu.eax, u32::MAX) {
        for (k, first) in [-2i32, 9, 20, 31].into_iter().enumerate() {
            let at = cpu.edx.wrapping_add(first as u32);
            let both = |cpu: &mut CpuAbi| -> Result<bool, GuestFault> {
                let in_use = mem.u8(at)?;
                if !test8(cpu, in_use) {
                    return Ok(false);
                }
                let host = mem.u8(at.wrapping_add(2))?;
                Ok(test8(cpu, host))
            };
            if both(cpu)? {
                cpu.eax = cpu.ecx + k as u32 - 2;
                // The fourth has no test of its own; the loop's finds it.
                if k < 3 && !is(cpu, cpu.eax, u32::MAX) {
                    break 'found;
                }
            }
        }
        cpu.ecx += 4;
        cpu.esi = cpu.ecx - 2;
        cpu.edx = cpu.edx.wrapping_add(0x2c);
        sub_flags(cpu, cpu.esi, 16, 32);
        if cpu.esi >= 16 {
            break;
        }
    }
    cpu.esi = esi;
    mem.ret(cpu, 0)
}

/// ECX a player datum; one stack argument receives its unit's position. AL
/// answers whether it has a unit, or had one last.
fn player_position(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let pool = mem.u32(DATUMS)?;
    let offset = (cpu.ecx & 0xffff).wrapping_mul(0x21c);
    saved(cpu, mem, 4, cpu.esi)?;
    let data = mem.u32(pool.wrapping_add(0x44))?;
    cpu.ecx = offset.wrapping_add(data);
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x2c))?;
    set_low8(&mut cpu.eax, 0);
    if is(cpu, cpu.edx, u32::MAX) {
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x30))?;
        sub_flags(cpu, cpu.ecx, cpu.edx, 32);
        if cpu.ecx == u32::MAX {
            return mem.ret(cpu, 4);
        }
        cpu.edx = cpu.ecx;
        sub_flags(cpu, cpu.edx, u32::MAX, 32);
    }
    cpu.esi = stack(cpu, mem, 4)?;
    cpu.esp = cpu.esp.wrapping_sub(4);
    cpu.eax = cpu.edx;
    mem.call(cpu, POSITION, POSITION_RETURN)
}

fn positioned(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    set_low8(&mut cpu.eax, 1);
    cpu.esi = mem.u32(cpu.esp)?;
    cpu.esp = cpu.esp.wrapping_add(4);
    mem.ret(cpu, 4)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    BODIES.iter().map(|b| b.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [GET_INTERNAL, READ_BITS, POSITION].into_iter()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let body = BODIES
            .iter()
            .find(|b| b.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown results record body at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && body
                    .resume
                    .is_none_or(|(pc, _)| !dispatch.resume_claimed(pc)),
            "duplicate results record body or resume at {entry:#x}"
        );
        ensure!(
            hash(x.bytes_at(entry, body.len as usize)?) == body.hash,
            "unexpected results record body at {entry:#x}"
        );
        let run = body.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| run(cpu, &mut ctx.memory()));
        if let Some((pc, resume)) = &body.resume {
            dispatch.implement_resumes(entry, std::slice::from_ref(pc), move |cpu, ctx, _| {
                resume(cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
