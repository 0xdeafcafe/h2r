//! The game engine's queries over the running variant: teams, players, the
//! waypoint talkers and the simulation messages. Each leaves the registers,
//! flags and stack bytes retail's body leaves, and calls what retail calls.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64 as hash, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:game_engine_queries";
pub(crate) const NAME: &str = "Game engine query";

/// The game options record.
const OPTIONS: u32 = 0x004e_6948;
/// The game engine's running state.
const ENGINE: u32 = 0x004e_9ae8;
/// The engine implementation for each engine index; zero for none.
const ENGINES: u32 = 0x0055_e4d0;
/// The player data array.
const PLAYERS: u32 = 0x004e_8c24;
/// The local users' record.
const USERS: u32 = 0x004e_8c20;
const NETWORK: u32 = 0x004c_f77c;
const PLAYER_SIZE: u32 = 0x21c;

const NEXT_PLAYER: u32 = 0x0019_f240;
const QUEUE_ENTITY: u32 = 0x000b_58c0;
const RECORD_TEAMS: u32 = 0x0019_6780;
const OUT_OF_LIVES: u32 = 0x0015_db30;
const SET_COLORS: u32 = 0x0007_f790;
const TEAM_COLOR: u32 = 0x0007_f720;
const TEAM_EVER_ACTIVE: u32 = 0x0016_1e60;
const STATBORG: u32 = 0x0016_2030;
const PLAYER_DATUM: u32 = 0x0016_bae0;
const COPY_WIDE: u32 = 0x0032_07ed;

type Step = fn(&mut CpuAbi, &mut Guest) -> Result<TransferAbi, GuestFault>;
type Resume = fn(u32, &mut CpuAbi, &mut Guest) -> Result<TransferAbi, GuestFault>;

struct Body {
    entry: u32,
    len: u32,
    /// FNV-1a of the retail body.
    hash: u64,
    run: Step,
    /// The return sites of the body's calls and what follows them.
    resume: Option<(&'static [u32], Resume)>,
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

const fn calling(
    entry: u32,
    len: u32,
    hash: u64,
    run: Step,
    sites: &'static [u32],
    resume: Resume,
) -> Body {
    Body {
        entry,
        len,
        hash,
        run,
        resume: Some((sites, resume)),
    }
}

#[rustfmt::skip]
const BODIES: &[Body] = &[
    leaf(0x157790, 476, 0x09a5_c9e7_5ed2_96ce, build_initial_teams),
    calling(0x157a80, 84, 0xad9c_0ad0_a6d2_1a30, reset_unit_timers, &[0x157aa2, 0x157aca], reset_unit_timer),
    calling(0x158140, 390, 0x2461_a6df_3d94_a0df, recompute_teams, &[0x1581ef, 0x1581f4], recomputed_teams),
    leaf(0x1584c0, 107, 0x8154_4828_7239_2511, user_has_new_unit),
    leaf(0x1587b0, 52, 0x48d3_cb4c_246b_2044, player_score),
    calling(0x1587f0, 89, 0xad2e_2da4_8f46_b832, team_score, &[0x15882d, 0x158836], team_score_resume),
    leaf(0x158850, 82, 0x10ab_9e28_4949_f998, timer),
    leaf(0x158990, 185, 0xe5e1_6827_28d7_f691, team_designator),
    leaf(0x159d80, 72, 0x14c4_c52a_e6b1_4bd8, must_be_readied),
    leaf(0x159dd0, 80, 0x1621_ef99_824d_7d28, infinite_ammo),
    leaf(0x15a090, 174, 0x8d5a_f009_8b5f_27dd, match_game_type),
    calling(0x15d770, 423, 0x4514_a0e4_118d_ef27, player_is_out, &[0x15d7cf, 0x15d825, 0x15d863, 0x15d8c0, 0x15d8f1], player_is_out_resume),
    calling(0x15dc40, 201, 0x75f5_a5a0_6f63_916f, reset_respawn_timers, &[0x15dc61, 0x15dcfb], reset_respawn_timer),
    leaf(0x15e410, 77, 0xf1dc_d948_4835_e0d2, multiplayer_weapon),
    leaf(0x15eaf0, 39, 0x8460_26ef_2c2f_2852, has_teams),
    leaf(0x15eb20, 94, 0xdf1d_859e_6cb6_0069, player_has_shield),
    calling(0x15f330, 109, 0x6120_2d61_10ee_a719, change_colors, &[0x15f395], change_colors_set),
    calling(0x15fe20, 33, 0x3dbf_9e75_d631_3b58, team_color, &[0x15fe2d], team_color_copy),
    leaf(0x161e10, 78, 0x3ee3_fc2c_4dac_3e80, team_is_active),
    leaf(0x161e60, 78, 0xd9ba_2e41_7f6b_641a, team_is_ever_active),
    leaf(0x161eb0, 50, 0x80b7_859b_e9a4_497b, next_active_team),
    leaf(0x162420, 65, 0x5f0f_413d_0693_9b2b, detach_from_simulation),
    calling(0x162bf0, 93, 0xf11a_f359_02f9_f0c2, respond_to_betrayal, &[0x162c49], betrayal_queued),
    calling(0x162c50, 169, 0x6735_1d75_baee_3a88, dead_by_griefer, &[0x162c81], griefer_found),
    calling(0x162fd0, 111, 0x021d_bc33_be4c_172d, current_talker, &[0x162ffb, 0x163031], next_talker),
    leaf(0x163040, 50, 0x0a0c_1a97_32ed_a179, messages_should_not_fade),
    leaf(0x163080, 36, 0x0399_6fb7_0281_8df0, restricts_effect_objects),
    leaf(0x1630b0, 48, 0x3f88_cc9b_0131_9758, set_all),
    calling(0x163140, 165, 0x9d98_7f18_6781_acf7, pack_message::<0x1631af>, &[0x1631af], packed_message::<0x44>),
    calling(0x1631f0, 165, 0xbd73_81b3_a113_a81e, pack_message::<0x16325f>, &[0x16325f], packed_message::<0x60>),
    calling(0x1632a0, 165, 0x4c54_12dd_69eb_b1e5, pack_message::<0x16330f>, &[0x16330f], packed_message::<0x3c>),
    calling(0x163350, 168, 0x28b8_a0ad_1a48_8c89, pack_message::<0x1633bf>, &[0x1633bf], packed_message::<0xd8>),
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

fn set_low16(register: &mut u32, value: u16) {
    *register = *register & !0xffff | u32::from(value);
}

fn read16(mem: &Guest, at: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(at)?))
}

fn write16(mem: &mut Guest, at: u32, value: u16) -> Result<(), GuestFault> {
    mem.write(at, value.to_le_bytes())
}

/// `add esp, bytes`, then `ret`.
fn leave(cpu: &mut CpuAbi, mem: &Guest, bytes: u32) -> Result<TransferAbi, GuestFault> {
    add_flags(cpu, cpu.esp, bytes);
    cpu.esp = cpu.esp.wrapping_add(bytes);
    mem.ret(cpu, 0)
}

fn test8(cpu: &mut CpuAbi, value: u8) -> bool {
    logic_flags(cpu, sext8(value));
    value != 0
}

/// `cmp a, b`, answering whether they were equal.
fn is(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    sub_flags(cpu, a, b, 32);
    a == b
}

fn inc(cpu: &mut CpuAbi, value: u32) -> u32 {
    inc_flags(cpu, value);
    value.wrapping_add(1)
}

/// `imul r, imm`: CF and OF say whether the signed product was cut; the other
/// status flags are undefined, and zero.
fn imul(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let product = i64::from(a as i32) * i64::from(b as i32);
    let cut = i64::from(product as i32) != product;
    cpu.eflags = (cpu.eflags & !0x8d5) | if cut { 0x801 } else { 0 };
    cpu.eflags_defined = (cpu.eflags_defined & !0x8d5) | 0x801;
    product as u32
}

/// The flags `shl value, count` leaves, for counts from 2 to 31.
fn shl_flags(cpu: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let result = value << count;
    logic_flags(cpu, result);
    cpu.eflags = (cpu.eflags & !0x800) | ((value >> (32 - count)) & 1);
    cpu.eflags_defined &= !0x800;
    result
}

fn engine_at(mem: &Guest, index: u32) -> Result<u32, GuestFault> {
    mem.u32(ENGINES.wrapping_add(index.wrapping_mul(4)))
}

/// The engine implementation running, or zero.
fn running_engine(mem: &Guest, state: u32) -> Result<(u32, u32), GuestFault> {
    let index = mem.u32(state.wrapping_add(0xc14))?;
    Ok((index, engine_at(mem, index)?))
}

/// EAX an entity: queues its update when this machine hosts it.
fn mark_entity(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.edx = mem.u32(NETWORK)?;
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(8))?;
    if !is(cpu, cpu.ecx, 4) && !is(cpu, cpu.ecx, 5) {
        return Ok(());
    }
    if is(cpu, cpu.ecx, 3) || is(cpu, cpu.ecx, 5) {
        return Ok(());
    }
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(4))?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x20a4))?;
    cpu.ecx = cpu.ecx.wrapping_add(0x2098);
    cpu.eax &= 0x3ff;
    let row = cpu.edx.wrapping_add(cpu.eax * 8);
    let replicated = mem.u8(row.wrapping_add(0x44))? & 4;
    if test8(cpu, replicated) {
        cpu.eax = (cpu.eax << 5).wrapping_add(cpu.ecx).wrapping_add(0x14);
        let at = cpu.eax.wrapping_add(0xc);
        let word = mem.u32(at)? | 1;
        mem.set_u32(at, word)?;
        logic_flags(cpu, word);
    }
    Ok(())
}

/// The teams the roster names, filled up to the variant's team count.
fn build_initial_teams(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edx = mem.u32(OPTIONS)?;
    for word in [cpu.ebx, cpu.ebp, cpu.esi, cpu.edi] {
        push(cpu, mem, word)?;
    }
    let roster = cpu.edx.wrapping_add(0x374);
    let (mut teams, mut count) = (0u32, 0u32);
    for slot in 0..16 {
        let record = roster.wrapping_add(slot * 0xe4);
        if mem.u8(record.wrapping_sub(0x98))? == 0 {
            continue;
        }
        let team = sext8(mem.u8(record)?);
        if team == u32::MAX {
            continue;
        }
        let bit = 1u32 << (team & 31);
        if teams & 0xffff & bit == 0 {
            teams |= bit;
            count += 1;
        }
    }
    cpu.ecx = mem.u32(OPTIONS)?;
    let mut most = mem.u32(cpu.ecx.wrapping_add(0x1f0))?;
    if most == 0 {
        most = 8;
    }
    let state = mem.u32(ENGINE)?;
    cpu.ecx = u32::from(read16(mem, state.wrapping_add(4))?);
    cpu.edx = (cpu.ecx & 0xff).count_ones();
    most = (most as i32).min(cpu.edx as i32) as u32;
    if count as i32 > 0 && (count as i32) < most as i32 {
        for team in 0..8 {
            cpu.edx = 1 << team;
            if teams & 0xffff & cpu.edx != 0 {
                continue;
            }
            teams |= cpu.edx;
            count += 1;
            if count == most {
                break;
            }
        }
    }
    write16(mem, state.wrapping_add(6), teams as u16)?;
    let (index, running) = running_engine(mem, state)?;
    (cpu.eax, cpu.ecx) = (index, running);
    logic_flags(cpu, running);
    if running != 0 {
        cpu.eax = mem.u32(state.wrapping_add(0x24))?;
        if !is(cpu, cpu.eax, u32::MAX) {
            mark_entity(cpu, mem)?;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Iterates the players with an iterator on the stack.
fn reset_unit_timers(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esp = cpu.esp.wrapping_sub(0x10);
    cpu.eax = mem.u32(PLAYERS)?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.ebx = u32::MAX;
    logic_flags(cpu, cpu.ebx);
    cpu.esi = cpu.esp.wrapping_add(8);
    mem.set_u32(cpu.esp.wrapping_add(0xc), cpu.eax)?;
    mem.set_u32(cpu.esp.wrapping_add(0x14), cpu.ebx)?;
    mem.set_u32(cpu.esp.wrapping_add(0x10), cpu.ebx)?;
    mem.call(cpu, NEXT_PLAYER, 0x157aa2)
}

fn reset_unit_timer(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if !test8(cpu, cpu.eax as u8) {
        cpu.esi = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        return leave(cpu, mem, 0x10);
    }
    cpu.eax = mem.u32(cpu.esp.wrapping_add(8))?;
    mem.set_u8(cpu.eax.wrapping_add(0x1a7), 0)?;
    cpu.esi = cpu.esp.wrapping_add(8);
    mem.set_u8(cpu.eax.wrapping_add(0x1a8), cpu.ebx as u8)?;
    mem.call(cpu, NEXT_PLAYER, 0x157aca)
}

/// The teams with a player, now and ever, against the engine's two words.
fn recompute_teams(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esp = cpu.esp.wrapping_sub(0x10);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(ENGINE)?;
    cpu.eax = u32::from(read16(mem, cpu.ebp.wrapping_add(0xc))?);
    let ever = read16(mem, cpu.ebp.wrapping_add(0xe))?;
    set_low16(&mut cpu.ecx, ever);
    mem.set_u32(cpu.esp.wrapping_add(0x14), cpu.eax)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(PLAYERS)?;
    mem.set_u32(cpu.esp.wrapping_add(0x14), 0)?;
    mem.set_u32(cpu.esp.wrapping_add(0x10), 0)?;
    write16(mem, cpu.esp.wrapping_add(0x18), ever)?;

    let mut index = 0u32;
    loop {
        cpu.esi = mem.u32(cpu.edi.wrapping_add(0x38))?;
        let size = cpu.esi as i32;
        if index as i32 >= size {
            break;
        }
        let used = mem.u32(cpu.edi.wrapping_add(0x48))?;
        while (index as i32) < size
            && mem.u32(used.wrapping_add((index >> 5) * 4))? & (1 << (index & 31)) == 0
        {
            index += 1;
        }
        if index as i32 >= size {
            break;
        }
        let data = mem.u32(cpu.edi.wrapping_add(0x44))?;
        let player = mem
            .u32(cpu.edi.wrapping_add(0x24))?
            .wrapping_mul(index)
            .wrapping_add(data);
        if player == 0 {
            break;
        }
        let team = sext8(mem.u8(player.wrapping_add(0xc0))?);
        if team != u32::MAX {
            let bit = 1u32 << (team & 31);
            let ever = mem.u32(cpu.esp.wrapping_add(0x10))? | bit;
            mem.set_u32(cpu.esp.wrapping_add(0x10), ever)?;
            if mem.u8(player.wrapping_add(2))? & 2 == 0 {
                let present = mem.u32(cpu.esp.wrapping_add(0x14))? | bit;
                mem.set_u32(cpu.esp.wrapping_add(0x14), present)?;
            }
        }
        index += 1;
    }

    cpu.edx = mem.u32(cpu.esp.wrapping_add(0x14))?;
    cpu.ebx = mem.u32(cpu.esp.wrapping_add(0x1c))?;
    let same = is(cpu, cpu.edx, cpu.ebx);
    cpu.ecx = mem.u32(cpu.esp.wrapping_add(0x18))?;
    if same {
        cpu.esi = mem.u32(cpu.esp.wrapping_add(0x10))?;
        cpu.eax = cpu.ecx & 0xffff;
        if is(cpu, cpu.esi, cpu.eax) {
            return teams_recomputed(cpu, mem);
        }
    }
    cpu.eax = mem.u32(cpu.ebp.wrapping_add(0xc14))?;
    cpu.ebx = !cpu.ebx & cpu.edx;
    write16(mem, cpu.ebp.wrapping_add(0xc), cpu.edx as u16)?;
    cpu.ecx |= mem.u32(cpu.esp.wrapping_add(0x10))?;
    write16(mem, cpu.ebp.wrapping_add(0xe), cpu.ecx as u16)?;
    cpu.ecx = mem.u32(ENGINES.wrapping_add(cpu.eax.wrapping_mul(4)))?;
    logic_flags(cpu, cpu.ecx);
    if cpu.ecx != 0 {
        cpu.eax = mem.u32(cpu.ebp.wrapping_add(0x24))?;
        if !is(cpu, cpu.eax, u32::MAX) {
            push(cpu, mem, 1)?;
            push(cpu, mem, cpu.eax)?;
            return mem.call(cpu, QUEUE_ENTITY, 0x1581ef);
        }
    }
    mem.call(cpu, RECORD_TEAMS, 0x1581f4)
}

/// After the teams are recorded, a new team's first statistic starts at one.
fn recomputed_teams(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if pc == 0x1581ef {
        return mem.call(cpu, RECORD_TEAMS, 0x1581f4);
    }
    let max = read16(mem, 0x46_ddca)?;
    let min = read16(mem, 0x46_ddc8)?;
    set_low16(&mut cpu.edi, max);
    set_low16(&mut cpu.ebp, min);
    let start = if min > 1 {
        min
    } else if max < 1 {
        max
    } else {
        1
    };
    cpu.ecx = 0;
    cpu.eax = 0x51_5694;
    while cpu.ecx < 8 {
        cpu.edx = 1 << cpu.ecx;
        if cpu.ebx & cpu.edx != 0 {
            let recording = mem.u8(0x51_0ca0)?;
            set_low8(&mut cpu.edx, recording);
            if recording != 0 {
                let done = mem.u8(0x51_0ca1)?;
                set_low8(&mut cpu.edx, done);
                if done == 0 {
                    cpu.edx = u32::from(start);
                    let old = read16(mem, cpu.eax)?;
                    let changed = (old ^ start) & 0x7fff;
                    cpu.esi = u32::from(changed);
                    write16(mem, cpu.eax, old ^ changed)?;
                }
            }
        }
        cpu.eax += 0x5a;
        cpu.ecx += 1;
    }
    teams_recomputed(cpu, mem)
}

fn teams_recomputed(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem, 0x10)
}

/// ESI a local user.
fn user_has_new_unit(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let user = cpu.esi;
    cpu.eax = u32::MAX;
    if !is(cpu, user, u32::MAX) {
        cpu.eax = mem.u32(USERS)?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(user.wrapping_mul(4)).wrapping_add(0xc))?;
    }
    let seconds = mem.u32(0x45_dbc0)?;
    cpu.xmm[0] = u128::from(seconds).to_le_bytes();
    cpu.ecx = user;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(ENGINE)?;
    let shift = cpu.ecx & 31;
    let bit = if shift < 8 { 1u8 << shift } else { 0 };
    set_low8(&mut cpu.edx, bit);
    mem.set_u32(
        cpu.edi
            .wrapping_add(user.wrapping_mul(4))
            .wrapping_add(0xe4),
        seconds,
    )?;
    let users = mem.u8(cpu.edi.wrapping_add(0xf4))? | bit;
    set_low8(&mut cpu.ecx, users);
    let none = is(cpu, cpu.eax, u32::MAX);
    mem.set_u8(cpu.edi.wrapping_add(0xf4), users)?;
    cpu.edi = pop(cpu, mem)?;
    if !none {
        cpu.ecx = mem.u32(PLAYERS)?;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
        cpu.ecx = mem.u32(OPTIONS)?;
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x1bc))?;
        cpu.eax &= 0xffff;
        cpu.eax = imul(cpu, cpu.eax, PLAYER_SIZE);
        mem.set_u32(cpu.eax.wrapping_add(cpu.edx).wrapping_add(0x170), cpu.ecx)?;
    }
    mem.ret(cpu, 0)
}

/// ECX a player.
fn player_score(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edx = mem.u32(ENGINE)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(cpu.edx.wrapping_add(0xc14))?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = engine_at(mem, cpu.esi)?;
    cpu.eax = 0;
    let running = cpu.edi != 0;
    logic_flags(cpu, cpu.edi);
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    if running {
        add_flags(cpu, cpu.edx, 0x304);
        cpu.edx = cpu.edx.wrapping_add(0x304);
        if cpu.edx != 0 {
            cpu.ecx &= 0xffff;
            cpu.ecx = imul(cpu, cpu.ecx, 0x1c);
            cpu.eax = sext16(read16(mem, cpu.ecx.wrapping_add(cpu.edx).wrapping_add(4))?);
        }
    }
    mem.ret(cpu, 0)
}

/// The body of the two team tests: ECX a team, `word` the engine's mask.
/// ECX comes back with the flag byte its stack slot took.
fn team_test(cpu: &mut CpuAbi, mem: &mut Guest, word: u32) -> Result<(), GuestFault> {
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(ENGINE)?;
    cpu.edx = mem.u32(cpu.esi.wrapping_add(0xc14))?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = engine_at(mem, cpu.edx)?;
    set_low8(&mut cpu.eax, 0);
    logic_flags(cpu, cpu.edi);
    if cpu.edi != 0 {
        cpu.edx = mem.u32(OPTIONS)?;
        let teams = mem.u8(cpu.edx.wrapping_add(0x184))? & 1;
        set_low8(&mut cpu.edx, teams);
        mem.set_u8(cpu.esp.wrapping_add(0xb), teams)?;
        if test8(cpu, teams) {
            logic_flags(cpu, cpu.ecx);
            if cpu.ecx as i32 >= 0 {
                sub_flags(cpu, cpu.ecx, 8, 32);
                if (cpu.ecx as i32) < 8 {
                    cpu.eax = u32::from(read16(mem, cpu.esi.wrapping_add(word))?);
                    cpu.edx = 1 << cpu.ecx;
                    let active = cpu.edx & cpu.eax;
                    logic_flags(cpu, active);
                    set_low8(&mut cpu.eax, u8::from(active != 0));
                }
            }
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    Ok(())
}

fn team_is_active(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    team_test(cpu, mem, 0xc)?;
    mem.ret(cpu, 0)
}

fn team_is_ever_active(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    team_test(cpu, mem, 0xe)?;
    mem.ret(cpu, 0)
}

/// EDI a team. Retail checks its activity before fetching the score table.
fn team_score(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.ecx)?;
    cpu.eax = mem.u32(ENGINE)?;
    let (index, running) = running_engine(mem, cpu.eax)?;
    (cpu.ecx, cpu.edx) = (index, running);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = u32::MAX;
    logic_flags(cpu, running);
    if running != 0 {
        add_flags(cpu, cpu.eax, 0x304);
        cpu.eax = cpu.eax.wrapping_add(0x304);
        if cpu.eax != 0 {
            cpu.edx = mem.u32(OPTIONS)?;
            let teams = mem.u8(cpu.edx.wrapping_add(0x184))? & 1;
            set_low8(&mut cpu.eax, teams);
            mem.set_u8(cpu.esp.wrapping_add(7), teams)?;
            if test8(cpu, teams) {
                cpu.ecx = cpu.edi;
                return mem.call(cpu, TEAM_EVER_ACTIVE, 0x15882d);
            }
        }
    }
    no_team_score(cpu, mem)
}

fn no_team_score(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn team_score_resume(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    if pc == 0x15882d {
        if !test8(cpu, cpu.eax as u8) {
            return no_team_score(cpu, mem);
        }
        return mem.call(cpu, STATBORG, 0x158836);
    }
    cpu.ecx = cpu.edi.wrapping_mul(9);
    let at = cpu
        .eax
        .wrapping_add(cpu.ecx.wrapping_mul(2))
        .wrapping_add(0x1c4);
    cpu.eax = sext16(read16(mem, at)?);
    cpu.esi = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EAX receives the timer's kind, ECX its seconds.
fn timer(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edx = mem.u32(OPTIONS)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(cpu.edx.wrapping_add(0x190))?;
    logic_flags(cpu, cpu.esi);
    let limited = cpu.esi != 0;
    cpu.esi = pop(cpu, mem)?;
    let left = if limited {
        mem.set_u32(cpu.eax, 2)?;
        cpu.eax = mem.u32(ENGINE)?;
        read16(mem, cpu.eax.wrapping_add(0xe0))?
    } else {
        cpu.edx = mem.u32(ENGINE)?;
        mem.set_u32(cpu.eax, 1)?;
        read16(mem, cpu.edx.wrapping_add(0xe0))?
    };
    set_low16(&mut cpu.eax, left);
    logic_flags(cpu, sext16(left));
    if left as i16 > 0 {
        cpu.eax = sext16(left);
    } else {
        cpu.eax = 0;
        logic_flags(cpu, 0);
    }
    mem.set_u32(cpu.ecx, cpu.eax)?;
    mem.ret(cpu, 0)
}

/// One stack argument, a team; EAX its designator among the nine, or -1.
fn team_designator(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(ENGINE)?;
    push(cpu, mem, cpu.edi)?;
    let (mut designator, mut last) = (9u32, 11u32);
    'scan: for first in [0u32, 3, 6] {
        for (step, offset) in [(0, 0x10u32), (1, 0x12), (2, 0x14)] {
            let slot = first + step;
            let present = u32::from(read16(mem, cpu.esi.wrapping_add(8))?);
            cpu.ecx = (present >> slot) & 1;
            if cpu.ecx == 0 {
                continue;
            }
            cpu.ecx = sext16(read16(mem, cpu.esi.wrapping_add(offset + 2 * first))?);
            if is(cpu, cpu.ecx, mem.u32(cpu.esp.wrapping_add(0x14))?) {
                (designator, last) = (slot, first + 2);
                break 'scan;
            }
        }
    }
    cpu.eax = designator;
    cpu.edx = last;
    let missing = is(cpu, cpu.eax, 9);
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    if missing {
        cpu.eax = u32::MAX;
        logic_flags(cpu, cpu.eax);
    }
    mem.ret(cpu, 4)
}

/// AL: whether the variant's weapons must be readied.
fn must_be_readied(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edx = mem.u32(OPTIONS)?;
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x180))?;
    set_low8(&mut cpu.eax, 0);
    if is(cpu, cpu.ecx, 1) || is(cpu, cpu.ecx, 9) {
        cpu.eax = mem.u32(cpu.edx.wrapping_add(0x22c))? >> 4;
        let clear = !(cpu.eax as u8) & 1;
        set_low8(&mut cpu.eax, clear);
    } else if is(cpu, cpu.ecx, 3) {
        let clear = !mem.u8(cpu.edx.wrapping_add(0x22c))? & 1;
        set_low8(&mut cpu.eax, clear);
    }
    cpu.ecx = 0;
    let value = cpu.eax as u8;
    test8(cpu, value);
    cpu.ecx = u32::from(value == 0);
    set_low8(&mut cpu.eax, cpu.ecx as u8);
    mem.ret(cpu, 0)
}

/// One stack argument, a player's bit.
fn infinite_ammo(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(ENGINE)?;
    let (index, running) = running_engine(mem, cpu.ecx)?;
    (cpu.edx, cpu.ecx) = (index, running);
    set_low8(&mut cpu.eax, 0);
    logic_flags(cpu, running);
    if running != 0 {
        cpu.edx = mem.u32(OPTIONS)?;
        let kind = mem.u32(cpu.edx.wrapping_add(0x180))?;
        if is(cpu, kind, 7) {
            let player = mem.u8(cpu.esp.wrapping_add(4))?;
            set_low8(&mut cpu.ecx, player);
            push(cpu, mem, cpu.esi)?;
            cpu.esi = 1u32 << (cpu.ecx & 31);
            cpu.ecx = mem.u32(0x51_0c9c)?;
            cpu.ecx = u32::from(read16(mem, cpu.ecx)?);
            let selected = cpu.ecx & cpu.esi;
            logic_flags(cpu, selected);
            cpu.esi = pop(cpu, mem)?;
            if selected != 0 {
                let trait_bit = mem.u8(cpu.edx.wrapping_add(0x22c))? & 0x20;
                if test8(cpu, trait_bit) {
                    set_low8(&mut cpu.eax, 1);
                }
            }
        }
    }
    mem.ret(cpu, 4)
}

/// EDI the types, EDX the game type, one stack argument: the count. EAX the
/// first match's index, or -1. With no engine, the first unset slot matches.
fn match_game_type(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(ENGINE)?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0xc14))?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(cpu.esp.wrapping_add(8))?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = engine_at(mem, cpu.ecx)?;
    let count = cpu.ebp;
    cpu.eax = u32::MAX;
    logic_flags(cpu, cpu.esi);
    if cpu.esi == 0 {
        cpu.ecx = 0;
        logic_flags(cpu, 0);
        logic_flags(cpu, count);
        while count as i32 > 0 {
            let at = cpu.edi.wrapping_add(cpu.ecx.wrapping_mul(2));
            let slot = read16(mem, at)?;
            sub_flags(cpu, slot.into(), 0, 16);
            if slot == 0 {
                cpu.eax = cpu.ecx;
                break;
            }
            cpu.ecx = inc(cpu, cpu.ecx);
            sub_flags(cpu, cpu.ecx, count, 32);
            if cpu.ecx as i32 >= count as i32 {
                break;
            }
        }
    } else {
        cpu.esi = 0;
        logic_flags(cpu, 0);
        logic_flags(cpu, count);
        if count as i32 > 0 {
            push(cpu, mem, cpu.ebx)?;
            let wanted = cpu.edx;
            let grouped = wanted == 9 || wanted == 1;
            loop {
                let slot = read16(mem, cpu.edi.wrapping_add(cpu.esi.wrapping_mul(2)))?;
                set_low16(&mut cpu.ecx, slot);
                let mut matches = sext16(slot) == wanted || (grouped && (slot == 9 || slot == 1));
                match slot {
                    12 => matches = true,
                    13 | 14 => {
                        cpu.ecx = u32::from(!grouped);
                        matches |= !grouped;
                    }
                    _ => {}
                }
                test8(cpu, matches.into());
                if matches {
                    cpu.eax = cpu.esi;
                    break;
                }
                cpu.esi = inc(cpu, cpu.esi);
                sub_flags(cpu, cpu.esi, count, 32);
                if cpu.esi as i32 >= count as i32 {
                    break;
                }
            }
            cpu.ebx = pop(cpu, mem)?;
        }
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// EAX a player: whether the others' lives leave them out.
fn player_is_out(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esp = cpu.esp.wrapping_sub(0x20);
    cpu.ecx = mem.u32(OPTIONS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x1b4))?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = mem.u32(PLAYERS)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(cpu.ebx.wrapping_add(0x44))?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.eax & 0xffff;
    mem.set_u32(cpu.esp.wrapping_add(0x14), cpu.edi)?;
    cpu.edi = imul(cpu, cpu.edi, PLAYER_SIZE);
    add_flags(cpu, cpu.edi, cpu.esi);
    cpu.edi = cpu.edi.wrapping_add(cpu.esi);
    set_low8(&mut cpu.eax, 0);
    logic_flags(cpu, 0);
    logic_flags(cpu, cpu.edx);
    if cpu.edx as i32 <= 0 {
        return out_answered(cpu, mem);
    }
    cpu.edx = mem.u32(cpu.edi.wrapping_add(0x2c))?;
    cpu.ecx = u32::MAX;
    if !is(cpu, cpu.edx, cpu.ecx) {
        return out_answered(cpu, mem);
    }
    push(cpu, mem, cpu.ebp)?;
    cpu.esi = cpu.esp.wrapping_add(0x20);
    cpu.ebp = 0;
    logic_flags(cpu, 0);
    mem.set_u32(cpu.esp.wrapping_add(0x24), cpu.ebx)?;
    mem.set_u32(cpu.esp.wrapping_add(0x2c), cpu.ecx)?;
    mem.set_u32(cpu.esp.wrapping_add(0x28), cpu.ecx)?;
    mem.call(cpu, NEXT_PLAYER, 0x15d7cf)
}

fn player_is_out_resume(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x15d7cf | 0x15d825 => count_player(cpu, mem),
        0x15d863 | 0x15d8f1 => next_survivor(cpu, mem),
        _ => judge_survivor(cpu, mem),
    }
}

/// With teams on, whether the player at `other` is on this player's team.
fn same_team(cpu: &mut CpuAbi, mem: &Guest, other: u32) -> Result<bool, GuestFault> {
    let team = mem.u8(cpu.edi.wrapping_add(0xc0))?;
    set_low8(&mut cpu.ecx, team);
    let theirs = mem.u8(other.wrapping_add(0xc0))?;
    sub_flags(cpu, team.into(), theirs.into(), 8);
    Ok(team == theirs)
}

/// Counts the others that have a unit.
fn count_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if !test8(cpu, cpu.eax as u8) {
        cpu.edx = mem.u32(OPTIONS)?;
        cpu.eax = mem.u32(cpu.edx.wrapping_add(0x1b4))?;
        sub_flags(cpu, cpu.eax, cpu.ebp, 32);
        if cpu.eax as i32 <= cpu.ebp as i32 {
            set_low8(&mut cpu.eax, 1);
            cpu.ebp = pop(cpu, mem)?;
            return out_answered(cpu, mem);
        }
        mem.set_u32(cpu.esp.wrapping_add(0x24), cpu.ebx)?;
        cpu.eax = cpu.eax.wrapping_sub(cpu.ebp);
        cpu.ebx = u32::MAX;
        logic_flags(cpu, cpu.ebx);
        cpu.esi = cpu.esp.wrapping_add(0x20);
        mem.set_u32(cpu.esp.wrapping_add(0x1c), cpu.eax)?;
        mem.set_u32(cpu.esp.wrapping_add(0x14), 0)?;
        mem.set_u32(cpu.esp.wrapping_add(0x2c), cpu.ebx)?;
        mem.set_u32(cpu.esp.wrapping_add(0x28), cpu.ebx)?;
        return mem.call(cpu, NEXT_PLAYER, 0x15d863);
    }
    cpu.edx = mem.u32(ENGINE)?;
    let (index, running) = running_engine(mem, cpu.edx)?;
    (cpu.eax, cpu.ecx) = (index, running);
    logic_flags(cpu, running);
    cpu.eax = mem.u32(cpu.esp.wrapping_add(0x20))?;
    let mut counted = true;
    if running != 0 {
        cpu.ecx = mem.u32(OPTIONS)?;
        let teams = mem.u8(cpu.ecx.wrapping_add(0x184))? & 1;
        set_low8(&mut cpu.edx, teams);
        mem.set_u8(cpu.esp.wrapping_add(0x13), teams)?;
        if test8(cpu, teams) {
            counted = same_team(cpu, mem, cpu.eax)?;
        }
    }
    if counted {
        let unit = mem.u32(cpu.eax.wrapping_add(0x2c))?;
        if !is(cpu, unit, u32::MAX) && !is(cpu, cpu.eax, cpu.edi) {
            cpu.ebp = inc(cpu, cpu.ebp);
        }
    }
    cpu.esi = cpu.esp.wrapping_add(0x20);
    mem.call(cpu, NEXT_PLAYER, 0x15d825)
}

fn next_survivor(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if !test8(cpu, cpu.eax as u8) {
        cpu.edx = mem.u32(cpu.esp.wrapping_add(0x1c))?;
        let survivors = mem.u32(cpu.esp.wrapping_add(0x14))?;
        sub_flags(cpu, survivors, cpu.edx, 32);
        if survivors as i32 >= cpu.edx as i32 {
            set_low8(&mut cpu.eax, 1);
            cpu.ebp = pop(cpu, mem)?;
        } else {
            cpu.ebp = pop(cpu, mem)?;
            set_low8(&mut cpu.eax, 0);
            logic_flags(cpu, 0);
        }
        return out_answered(cpu, mem);
    }
    cpu.eax = mem.u32(ENGINE)?;
    let (index, running) = running_engine(mem, cpu.eax)?;
    (cpu.ecx, cpu.eax) = (index, running);
    logic_flags(cpu, running);
    cpu.esi = mem.u32(cpu.esp.wrapping_add(0x20))?;
    if running != 0 {
        cpu.edx = mem.u32(OPTIONS)?;
        let teams = mem.u8(cpu.edx.wrapping_add(0x184))? & 1;
        set_low8(&mut cpu.eax, teams);
        mem.set_u8(cpu.esp.wrapping_add(0x13), teams)?;
        if test8(cpu, teams) && !same_team(cpu, mem, cpu.esi)? {
            return survivor_judged(cpu, mem);
        }
    }
    let unit = mem.u32(cpu.esi.wrapping_add(0x2c))?;
    if !is(cpu, unit, cpu.ebx) || is(cpu, cpu.esi, cpu.edi) {
        return survivor_judged(cpu, mem);
    }
    cpu.ebp = mem.u32(cpu.esp.wrapping_add(0x28))?;
    cpu.ecx = cpu.ebp;
    mem.call(cpu, OUT_OF_LIVES, 0x15d8c0)
}

/// A player without a unit and with lives survives ahead of this one.
fn judge_survivor(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if !test8(cpu, cpu.eax as u8) {
        cpu.eax = mem.u32(cpu.esi.wrapping_add(0x1b4))?;
        cpu.ecx = mem.u32(cpu.edi.wrapping_add(0x1b4))?;
        sub_flags(cpu, cpu.eax, cpu.ecx, 32);
        let mut counted = (cpu.eax as i32) <= cpu.ecx as i32;
        if counted && cpu.eax == cpu.ecx {
            cpu.eax = mem.u32(cpu.esp.wrapping_add(0x18))?;
            cpu.ebp &= 0xffff;
            sub_flags(cpu, cpu.eax, cpu.ebp, 32);
            counted = cpu.eax as i32 >= cpu.ebp as i32;
        }
        if counted {
            let at = cpu.esp.wrapping_add(0x14);
            let survivors = mem.u32(at)?;
            let survivors = inc(cpu, survivors);
            mem.set_u32(at, survivors)?;
        }
    }
    survivor_judged(cpu, mem)
}

fn survivor_judged(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esi = cpu.esp.wrapping_add(0x20);
    mem.call(cpu, NEXT_PLAYER, 0x15d8f1)
}

fn out_answered(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem, 0x20)
}

fn reset_respawn_timers(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esp = cpu.esp.wrapping_sub(0x10);
    cpu.eax = mem.u32(PLAYERS)?;
    mem.set_u32(cpu.esp.wrapping_add(4), cpu.eax)?;
    cpu.eax = u32::MAX;
    logic_flags(cpu, cpu.eax);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.esp.wrapping_add(4);
    mem.set_u32(cpu.esp.wrapping_add(0x10), cpu.eax)?;
    mem.set_u32(cpu.esp.wrapping_add(0xc), cpu.eax)?;
    mem.call(cpu, NEXT_PLAYER, 0x15dc61)
}

fn reset_respawn_timer(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let first = pc == 0x15dc61;
    if !test8(cpu, cpu.eax as u8) {
        if !first {
            cpu.edi = pop(cpu, mem)?;
        }
        cpu.esi = pop(cpu, mem)?;
        return leave(cpu, mem, 0x10);
    }
    if first {
        push(cpu, mem, cpu.edi)?;
        cpu.edi = mem.u32(ENGINE)?;
    }
    cpu.eax = mem.u32(cpu.esp.wrapping_add(0x10))?;
    cpu.ecx = mem.u32(cpu.esp.wrapping_add(8))?;
    cpu.eax &= 0xffff;
    mem.set_u32(cpu.ecx.wrapping_add(0x164), 0)?;
    cpu.edx = cpu.eax * 3 + 0xab;
    mem.set_u8(cpu.edi.wrapping_add(cpu.edx.wrapping_mul(8)), 0)?;
    let (index, running) = running_engine(mem, cpu.edi)?;
    (cpu.ecx, cpu.edx) = (index, running);
    logic_flags(cpu, running);
    if running != 0 {
        cpu.edx = sext16(cpu.eax as u16);
        cpu.eax = mem.u32(
            cpu.edi
                .wrapping_add(cpu.edx.wrapping_mul(4))
                .wrapping_add(0x2c),
        )?;
        if !is(cpu, cpu.eax, u32::MAX) {
            mark_entity(cpu, mem)?;
        }
    }
    cpu.esi = cpu.esp.wrapping_add(8);
    mem.call(cpu, NEXT_PLAYER, 0x15dcfb)
}

/// BX a weapon's identifier; EAX its multiplayer record, or zero.
fn multiplayer_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(ENGINE)?;
    let (index, running) = running_engine(mem, cpu.edi)?;
    (cpu.ecx, cpu.edx) = (index, running);
    cpu.eax = 0;
    logic_flags(cpu, running);
    if running != 0 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(cpu.edi.wrapping_add(0xc18))?;
        cpu.ecx = 0;
        logic_flags(cpu, 0);
        logic_flags(cpu, cpu.esi);
        if cpu.esi as i32 > 0 {
            cpu.edx = cpu.edi.wrapping_add(0xc20);
            loop {
                let id = read16(mem, cpu.edx)?;
                sub_flags(cpu, id.into(), cpu.ebx, 16);
                if id == cpu.ebx as u16 {
                    cpu.ecx = shl_flags(cpu, cpu.ecx, 4);
                    cpu.eax = cpu.ecx.wrapping_add(cpu.edi).wrapping_add(0xc1c);
                    break;
                }
                cpu.ecx = inc(cpu, cpu.ecx);
                cpu.edx = cpu.edx.wrapping_add(0x10);
                sub_flags(cpu, cpu.ecx, cpu.esi, 32);
                if cpu.ecx as i32 >= cpu.esi as i32 {
                    break;
                }
            }
        }
        cpu.esi = pop(cpu, mem)?;
    }
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn has_teams(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(ENGINE)?;
    let (index, running) = running_engine(mem, cpu.ecx)?;
    (cpu.edx, cpu.ecx) = (index, running);
    set_low8(&mut cpu.eax, 0);
    logic_flags(cpu, running);
    if running != 0 {
        cpu.eax = mem.u32(OPTIONS)?;
        let teams = mem.u8(cpu.eax.wrapping_add(0x184))? & 1;
        set_low8(&mut cpu.eax, teams);
        logic_flags(cpu, teams.into());
    }
    mem.ret(cpu, 0)
}

/// ECX a player.
fn player_has_shield(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(ENGINE)?;
    cpu.esi = mem.u32(cpu.esi.wrapping_add(0xc14))?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = engine_at(mem, cpu.esi)?;
    logic_flags(cpu, cpu.edi);
    cpu.edx = 1;
    set_low8(&mut cpu.eax, 1);
    if cpu.edi != 0 && !is(cpu, cpu.ecx, u32::MAX) {
        cpu.eax = mem.u32(OPTIONS)?;
        let mut decided = false;
        let kind = mem.u32(cpu.eax.wrapping_add(0x180))?;
        if is(cpu, kind, 7) {
            cpu.esi = 1u32 << (cpu.ecx & 31);
            cpu.ecx = mem.u32(0x51_0c9c)?;
            cpu.ecx = u32::from(read16(mem, cpu.ecx)?);
            logic_flags(cpu, cpu.ecx & cpu.esi);
            if cpu.ecx & cpu.esi != 0 {
                let trait_bit = mem.u8(cpu.eax.wrapping_add(0x22c))? & 2;
                if test8(cpu, trait_bit) {
                    set_low8(&mut cpu.eax, 1);
                    decided = true;
                }
            }
        }
        if !decided {
            let shields = mem.u32(cpu.eax.wrapping_add(0x1c4))?;
            let off = is(cpu, shields, cpu.edx);
            set_low8(&mut cpu.eax, u8::from(!off));
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EAX the object's appearance, CX a team.
fn change_colors(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esp = cpu.esp.wrapping_sub(8);
    push(cpu, mem, cpu.ebx)?;
    cpu.edx = u32::MAX;
    sub_flags(cpu, cpu.ecx, 0xffff, 16);
    let none = cpu.ecx as u16 == 0xffff;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.eax;
    set_low8(&mut cpu.eax, none.into());
    mem.set_u8(cpu.esp.wrapping_add(0xc), none.into())?;
    cpu.eax = mem.u32(ENGINE)?;
    cpu.eax = running_engine(mem, cpu.eax)?.1;
    set_low8(&mut cpu.ebx, 0);
    logic_flags(cpu, cpu.eax);
    let mut colored = true;
    if cpu.eax == 0 {
        let custom = mem.u8(cpu.edi.wrapping_add(7))? & 8;
        if test8(cpu, custom) {
            logic_flags(cpu, cpu.eax);
        } else {
            colored = false;
        }
    } else {
        cpu.eax = mem.u32(OPTIONS)?;
        let teams = mem.u8(cpu.eax.wrapping_add(0x184))? & 1;
        set_low8(&mut cpu.eax, teams);
        mem.set_u8(cpu.esp.wrapping_add(0xb), teams)?;
        let team = cpu.ecx as u16;
        if test8(cpu, teams) {
            logic_flags(cpu, sext16(team));
            if team as i16 >= 0 {
                sub_flags(cpu, team.into(), 8, 16);
                if (team as i16) < 8 {
                    cpu.edx = sext16(team);
                }
            }
        }
    }
    if colored {
        set_low8(&mut cpu.ebx, 1);
    }
    cpu.ecx = mem.u32(cpu.esp.wrapping_add(0xc))?;
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.edx)?;
    mem.call(cpu, SET_COLORS, 0x15f395)
}

fn change_colors_set(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edi = pop(cpu, mem)?;
    let colored = cpu.ebx as u8;
    set_low8(&mut cpu.eax, colored);
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem, 8)
}

/// EAX a team, ESI receives its colour.
fn team_color(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    sub_flags(cpu, cpu.esp, 0xc, 32);
    cpu.esp = cpu.esp.wrapping_sub(0xc);
    push(cpu, mem, cpu.eax)?;
    cpu.eax = cpu.esp.wrapping_add(4);
    mem.call(cpu, TEAM_COLOR, 0x15fe2d)
}

fn team_color_copy(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(cpu.eax)?;
    mem.set_u32(cpu.esi, cpu.ecx)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(4))?;
    mem.set_u32(cpu.esi.wrapping_add(4), cpu.edx)?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
    mem.set_u32(cpu.esi.wrapping_add(8), cpu.eax)?;
    leave(cpu, mem, 0xc)
}

/// ECX a team; EAX the next active one, or -1.
fn next_active_team(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(ENGINE)?;
    cpu.esi = u32::from(read16(mem, cpu.esi.wrapping_add(0xc))?);
    cpu.eax = u32::MAX;
    logic_flags(cpu, cpu.eax);
    push(cpu, mem, cpu.edi)?;
    cpu.edx = 0;
    logic_flags(cpu, 0);
    loop {
        cpu.ecx = inc(cpu, cpu.ecx);
        if is(cpu, cpu.ecx, 8) {
            cpu.ecx = 0;
            logic_flags(cpu, 0);
        }
        cpu.edi = 1 << (cpu.ecx & 31);
        logic_flags(cpu, cpu.esi & cpu.edi);
        if cpu.esi & cpu.edi != 0 {
            cpu.eax = cpu.ecx;
            break;
        }
        cpu.edx = inc(cpu, cpu.edx);
        sub_flags(cpu, cpu.edx, 7, 32);
        if cpu.edx as i32 >= 7 {
            break;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn detach_from_simulation(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(ENGINE)?;
    cpu.ecx = u32::MAX;
    logic_flags(cpu, cpu.ecx);
    mem.set_u32(cpu.eax.wrapping_add(0x24), cpu.ecx)?;
    mem.set_u32(cpu.eax.wrapping_add(0x28), cpu.ecx)?;
    add_flags(cpu, cpu.eax, 0x2c);
    cpu.eax = cpu.eax.wrapping_add(0x2c);
    for index in 0..16 {
        mem.set_u32(cpu.eax.wrapping_add(index * 4), cpu.ecx)?;
    }
    mem.ret(cpu, 0)
}

/// ECX a player, one stack argument: who betrayed them.
fn respond_to_betrayal(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edx = mem.u32(PLAYERS)?;
    cpu.eax = cpu.ecx & 0xffff;
    cpu.eax = imul(cpu, cpu.eax, PLAYER_SIZE);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(cpu.esi).wrapping_add(0x1b0))?;
    cpu.eax = cpu.eax.wrapping_add(cpu.esi);
    if is(cpu, cpu.edx, u32::MAX) {
        cpu.edx = mem.u32(cpu.esp.wrapping_add(8))?;
        mem.set_u32(cpu.eax.wrapping_add(0x1b0), cpu.edx)?;
        cpu.eax = mem.u32(ENGINE)?;
        let (index, running) = running_engine(mem, cpu.eax)?;
        (cpu.edx, cpu.esi) = (index, running);
        logic_flags(cpu, running);
        if running != 0 {
            cpu.ecx = sext16(cpu.ecx as u16);
            cpu.eax = mem.u32(
                cpu.eax
                    .wrapping_add(cpu.ecx.wrapping_mul(4))
                    .wrapping_add(0x2c),
            )?;
            if !is(cpu, cpu.eax, u32::MAX) {
                push(cpu, mem, 0x40)?;
                push(cpu, mem, cpu.eax)?;
                return mem.call(cpu, QUEUE_ENTITY, 0x162c49);
            }
        }
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn betrayal_queued(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// EAX a player, one stack argument receives the griefer who killed them.
fn dead_by_griefer(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax &= 0xffff;
    cpu.eax = imul(cpu, cpu.eax, PLAYER_SIZE);
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(PLAYERS)?;
    let data = mem.u32(cpu.esi.wrapping_add(0x44))?;
    add_flags(cpu, cpu.eax, data);
    cpu.eax = cpu.eax.wrapping_add(data);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.eax;
    let unit = mem.u32(cpu.edi.wrapping_add(0x2c))?;
    if is(cpu, unit, u32::MAX) {
        cpu.ebp = mem.u32(cpu.edi.wrapping_add(0x1b0))?;
        if !is(cpu, cpu.ebp, u32::MAX) {
            cpu.eax = cpu.ebp;
            return mem.call(cpu, PLAYER_DATUM, 0x162c81);
        }
    }
    griefer_cleared(cpu, mem)
}

fn griefer_found(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    logic_flags(cpu, cpu.eax);
    if cpu.eax == 0 {
        return griefer_cleared(cpu, mem);
    }
    let local = mem.u8(cpu.eax.wrapping_add(0xc4))?;
    set_low8(&mut cpu.ecx, local);
    if !test8(cpu, local) {
        return griefer_cleared(cpu, mem);
    }
    let user = read16(mem, cpu.eax.wrapping_add(0x28))?;
    sub_flags(cpu, user.into(), 0xffff, 16);
    if user != 0xffff {
        return griefer_cleared(cpu, mem);
    }
    let quit = mem.u8(cpu.eax.wrapping_add(2))? & 2;
    if test8(cpu, quit) {
        return griefer_cleared(cpu, mem);
    }
    cpu.edx = mem.u32(0x51_0c54)?;
    cpu.eax = sext16(read16(mem, cpu.edx.wrapping_add(2))?);
    cpu.ecx = cpu.eax.wrapping_mul(5);
    cpu.eax = u32::from(read16(mem, cpu.edi.wrapping_add(2))?);
    cpu.ecx = cpu.ecx.wrapping_shl(1);
    if cpu.eax & 0x1000 == 0 {
        cpu.eax |= 0x1000;
        write16(mem, cpu.edi.wrapping_add(2), cpu.eax as u16)?;
        cpu.eax = mem.u32(cpu.edx.wrapping_add(8))?;
        mem.set_u32(cpu.edi.wrapping_add(0x190), cpu.eax)?;
    }
    cpu.edx = mem.u32(cpu.edx.wrapping_add(8))?;
    let since = mem.u32(cpu.edi.wrapping_add(0x190))?;
    cpu.edx = cpu.edx.wrapping_sub(since);
    sub_flags(cpu, cpu.edx, cpu.ecx, 32);
    if cpu.edx as i32 >= cpu.ecx as i32 {
        return griefer_expired(cpu, mem);
    }
    cpu.eax = mem.u32(cpu.esp.wrapping_add(0x10))?;
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(cpu.eax, cpu.ebp)?;
    cpu.esi = pop(cpu, mem)?;
    set_low8(&mut cpu.eax, 1);
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn griefer_cleared(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let flags = mem.u8(cpu.edi.wrapping_add(3))? & 0xef;
    mem.set_u8(cpu.edi.wrapping_add(3), flags)?;
    mem.set_u32(cpu.edi.wrapping_add(0x190), 0)?;
    griefer_expired(cpu, mem)
}

fn griefer_expired(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    set_low8(&mut cpu.eax, 0);
    logic_flags(cpu, 0);
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// EAX a team; EAX the player of it talking with the lowest priority, or -1.
fn current_talker(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esp = cpu.esp.wrapping_sub(0x10);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.esi)?;
    cpu.ebx = cpu.eax;
    cpu.eax = mem.u32(PLAYERS)?;
    cpu.ebp = u32::MAX;
    logic_flags(cpu, cpu.ebp);
    push(cpu, mem, cpu.edi)?;
    cpu.esi = cpu.esp.wrapping_add(0x10);
    cpu.edi = 0x7fff;
    mem.set_u32(cpu.esp.wrapping_add(0x14), cpu.eax)?;
    mem.set_u32(cpu.esp.wrapping_add(0x1c), cpu.ebp)?;
    mem.set_u32(cpu.esp.wrapping_add(0x18), cpu.ebp)?;
    mem.call(cpu, NEXT_PLAYER, 0x162ffb)
}

fn next_talker(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if !test8(cpu, cpu.eax as u8) {
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.eax = cpu.ebp;
        cpu.ebp = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        return leave(cpu, mem, 0x10);
    }
    if pc == 0x162ffb {
        cpu.ebx = cpu.ebx.wrapping_shl(4);
    }
    cpu.ecx = mem.u32(cpu.esp.wrapping_add(0x18))?;
    cpu.edx = (cpu.ecx & 0xffff).wrapping_add(cpu.ebx);
    let at = cpu.edx.wrapping_mul(2).wrapping_add(0x4e_9b38);
    cpu.eax = sext16(read16(mem, at)?);
    sub_flags(cpu, cpu.eax, 4, 32);
    if cpu.eax as i32 >= 4 {
        cpu.edx = sext16(cpu.edi as u16);
        sub_flags(cpu, cpu.eax, cpu.edx, 32);
        if (cpu.eax as i32) < cpu.edx as i32 {
            cpu.edi = cpu.eax;
            cpu.ebp = cpu.ecx;
        }
    }
    cpu.esi = cpu.esp.wrapping_add(0x10);
    mem.call(cpu, NEXT_PLAYER, 0x163031)
}

/// One stack argument, a local user.
fn messages_should_not_fade(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edx = mem.u32(ENGINE)?;
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(0xc14))?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = engine_at(mem, cpu.ecx)?;
    set_low8(&mut cpu.eax, 0);
    logic_flags(cpu, cpu.esi);
    let running = cpu.esi != 0;
    cpu.esi = pop(cpu, mem)?;
    if running {
        cpu.ecx = mem.u32(cpu.esp.wrapping_add(4))?;
        cpu.eax = 1u32 << (cpu.ecx & 31);
        let held = mem.u8(cpu.edx.wrapping_add(0xf4))? & cpu.eax as u8;
        let held = test8(cpu, held);
        set_low8(&mut cpu.eax, held.into());
    }
    mem.ret(cpu, 4)
}

fn restricts_effect_objects(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(ENGINE)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0xc14))?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = engine_at(mem, cpu.edx)?;
    set_low8(&mut cpu.eax, 0);
    logic_flags(cpu, cpu.esi);
    let running = cpu.esi != 0;
    cpu.esi = pop(cpu, mem)?;
    if running {
        let restricted = mem.u8(cpu.ecx.wrapping_add(0xc10))? & 1;
        set_low8(&mut cpu.eax, restricted);
        logic_flags(cpu, restricted.into());
    }
    mem.ret(cpu, 0)
}

/// Sixteen dwords of EAX from ECX.
fn set_all(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    for index in 0..16 {
        mem.set_u32(cpu.ecx.wrapping_add(index * 4), cpu.eax)?;
    }
    mem.ret(cpu, 0)
}

/// EDX the message's two words, ESI the message, ECX and EAX sixteen bytes
/// each; stack: the name, its length and a byte. Copies the name through the
/// wide copy.
fn pack_message<const RETURN: u32>(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    cpu.esp = cpu.esp.wrapping_sub(8);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(cpu.edx)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(4))?;
    mem.set_u32(cpu.esp.wrapping_add(0x10), cpu.edx)?;
    // SHR leaves bit 15 in CF, which both decrements keep.
    let carry = (cpu.edx >> 15) & 1;
    cpu.edx >>= 16;
    let high = (cpu.edx as u16).wrapping_sub(1);
    set_low16(&mut cpu.edx, high);
    let at = cpu.esp.wrapping_add(0x10);
    let low = read16(mem, at)?;
    sub_flags(cpu, low.into(), 1, 16);
    cpu.eflags = cpu.eflags & !1 | carry;
    write16(mem, at, low.wrapping_sub(1))?;
    write16(mem, cpu.esp.wrapping_add(0x12), high)?;
    cpu.edx = mem.u32(at)?;
    mem.set_u32(cpu.esi.wrapping_add(4), cpu.edx)?;
    cpu.ebp = mem.u32(cpu.esp.wrapping_add(0x1c))?;
    mem.set_u32(cpu.esi, cpu.edi)?;
    cpu.edx = cpu.esi.wrapping_add(0x14);
    for offset in [0, 4, 8] {
        cpu.ebx = mem.u32(cpu.ecx.wrapping_add(offset))?;
        mem.set_u32(cpu.edx.wrapping_add(offset), cpu.ebx)?;
    }
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0xc))?;
    mem.set_u32(cpu.edx.wrapping_add(0xc), cpu.ecx)?;
    cpu.ecx = mem.u32(cpu.eax)?;
    cpu.edx = cpu.esi.wrapping_add(0x24);
    mem.set_u32(cpu.edx, cpu.ecx)?;
    for offset in [4, 8] {
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(offset))?;
        mem.set_u32(cpu.edx.wrapping_add(offset), cpu.ecx)?;
    }
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0xc))?;
    cpu.ecx = cpu.ebp.wrapping_sub(1);
    mem.set_u32(cpu.edx.wrapping_add(0xc), cpu.eax)?;
    cpu.edx = mem.u32(cpu.esp.wrapping_add(0x18))?;
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.edx)?;
    cpu.ebx = cpu.esi.wrapping_add(0x38);
    push(cpu, mem, cpu.ebx)?;
    mem.call(cpu, COPY_WIDE, RETURN)
}

/// Terminates the name, writes the header and sets the message's kind byte.
fn packed_message<const KIND: u32>(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(cpu.esp.wrapping_add(0x1c))?;
    let byte = mem.u8(cpu.esp.wrapping_add(0x2c))?;
    set_low8(&mut cpu.eax, byte);
    let end = cpu
        .ebx
        .wrapping_add(cpu.ebp.wrapping_mul(2))
        .wrapping_sub(2);
    write16(mem, end, 0)?;
    cpu.esp = cpu.esp.wrapping_add(0xc);
    mem.set_u32(cpu.esi.wrapping_add(0xa), cpu.edi)?;
    let count = read16(mem, cpu.esi.wrapping_add(0xa))?.wrapping_sub(1);
    write16(mem, cpu.esi.wrapping_add(0xa), count)?;
    let size = read16(mem, cpu.esi.wrapping_add(0xc))?.wrapping_add(2);
    write16(mem, cpu.esi.wrapping_add(0xc), size)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.set_u32(cpu.esi.wrapping_add(0xe), cpu.ecx)?;
    let rest = read16(mem, cpu.esi.wrapping_add(0x10))?.wrapping_add(0xfffe);
    write16(mem, cpu.esi.wrapping_add(0x10), rest)?;
    mem.set_u8(cpu.esi.wrapping_add(8), byte)?;
    mem.set_u8(cpu.esi.wrapping_add(KIND), 1)?;
    cpu.ebx = pop(cpu, mem)?;
    add_flags(cpu, cpu.esp, 8);
    cpu.esp = cpu.esp.wrapping_add(8);
    mem.ret(cpu, 0xc)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    BODIES.iter().map(|b| b.entry)
}

/// Guest call targets, including the team test implemented in this family.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [
        NEXT_PLAYER,
        QUEUE_ENTITY,
        RECORD_TEAMS,
        OUT_OF_LIVES,
        SET_COLORS,
        TEAM_COLOR,
        TEAM_EVER_ACTIVE,
        STATBORG,
        PLAYER_DATUM,
        COPY_WIDE,
    ]
    .into_iter()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let body = BODIES
            .iter()
            .find(|b| b.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown game engine query at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && body
                    .resume
                    .is_none_or(|(sites, _)| sites.iter().all(|&pc| !dispatch.resume_claimed(pc))),
            "duplicate game engine query or resume at {entry:#x}"
        );
        ensure!(
            hash(x.bytes_at(entry, body.len as usize)?) == body.hash,
            "unexpected game engine query at {entry:#x}"
        );
        let run = body.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| run(cpu, &mut ctx.memory()));
        if let Some((sites, resume)) = body.resume {
            dispatch.implement_resumes(entry, sites, move |cpu, ctx, pc| {
                resume(pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
