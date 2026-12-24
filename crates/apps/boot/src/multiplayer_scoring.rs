//! The multiplayer engines' scoring and state transitions: the CTF flag's
//! pick-up, drop and reset bookkeeping, pick-up and spawn rules, simulation
//! words, goal and ball colours, and nav point walks. Each leaves the
//! registers, flags and stack bytes retail's body leaves, and calls what
//! retail calls. See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64 as hash, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:multiplayer_scoring";
pub(crate) const NAME: &str = "Multiplayer scoring";

/// The player data array, `0x21c` bytes a player.
const PLAYERS: u32 = 0x004e_8c24;
/// The local users: the player of each at `+0xc`.
const USERS: u32 = 0x004e_8c20;
/// The object data array.
const OBJECTS: u32 = 0x004e_0300;
const SCENARIO: u32 = 0x004e_0350;
const TAGS: u32 = 0x004e_3b44;
const OPTIONS: u32 = 0x004e_6948;
const ENGINE: u32 = 0x004e_9ae8;
const ENGINES: u32 = 0x0055_e4d0;
const CLOCK: u32 = 0x0051_0c54;
const JUGGERNAUTS: u32 = 0x0051_0c9c;
const CTF: u32 = 0x0051_ec80;
const KING: u32 = 0x0051_ecc8;
/// The local user being drawn for, or -1.
const RENDERING_USER: u32 = 0x004b_9ed8;
const PLAYER_SIZE: u32 = 0x21c;

// Retail callees.
const FIND_NETPOINT: u32 = 0x0024_3b10;
const ARMING_ZONE: u32 = 0x0024_3c00;
const NETPOINT_OF_TEAM: u32 = 0x0015_8990;
const QUEUE_ENTITY: u32 = 0x000b_58c0;
const CREATE_FLAG_AT: u32 = 0x0024_2210;
const REGISTER_WEAPON: u32 = 0x0015_e050;
const FLAG_EXISTS: u32 = 0x0024_3a80;
const UNREGISTER_WEAPON: u32 = 0x0015_e130;
const DELETE_OBJECT: u32 = 0x000b_8540;
const CREATE_FLAG: u32 = 0x0024_22d0;
const PLAYER_STATISTIC: u32 = 0x0019_67d0;
const TEAM_STATISTIC: u32 = 0x0019_70a0;
const DIRTY_STATE: u32 = 0x000a_7810;
const EVENT_INITIALIZE: u32 = 0x0019_ebb0;
const EVENT_PLAYER: u32 = 0x0019_ebe0;
const EVENT_POST: u32 = 0x0019_eb90;
const GAME_RUNNING: u32 = 0x0010_1280;
const MULTIPLAYER_WEAPON: u32 = 0x0015_e410;
const FLAG_RESET: u32 = 0x0024_2660;
const FLAG_FAILURE: u32 = 0x0024_30a0;
const TEAM_COLOR: u32 = 0x0007_f720;
const HILL_NAV_POINTS: u32 = 0x002b_e6d0;
const NEXT_PLAYER: u32 = 0x0019_f240;
const PLAYER_NAV_POINT: u32 = 0x0016_2550;
const ADD_NAV_POINT: u32 = 0x0024_e59f;
const CARRIED_WEAPON: u32 = 0x0019_f3c0;
const BALL_NAV_POINT: u32 = 0x002b_cf90;
const BALL_COLOR: u32 = 0x002b_c5c0;
const ADD_BALL_POINT: u32 = 0x002b_cf10;
const SWITCH_SIDES: u32 = 0x0024_32e0;
const TEAM_IN_GAME: u32 = 0x0016_1e10;
const DRAW_DISC: u32 = 0x0024_4630;

type Step = fn(&mut CpuAbi, &mut Guest) -> Result<TransferAbi, GuestFault>;
type Resume = fn(u32, &mut CpuAbi, &mut Guest) -> Result<TransferAbi, GuestFault>;

struct Body {
    entry: u32,
    /// The retail extent.
    len: u32,
    /// FNV-1a of those bytes.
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
    calling(0x192780, 240, 0xbd7b_8d0e_bca4_a7a5, juggernaut_nav_points, &[0x1927f8, 0x19283a, 0x192848, 0x192856, 0x19285f], juggernaut_nav_resume),
    calling(0x240160, 289, 0x237d_bc44_219c_81a2, new_map, &[0x2401af, 0x2401c1, 0x2401d2, 0x2401e6], new_map_resume),
    calling(0x240ff0, 438, 0x7690_30ab_f6f3_8eb4, weapon_picked_up, &[0x2410ca, 0x2410db, 0x2410eb, 0x241111, 0x241138, 0x241175, 0x24117e, 0x24119c], picked_up_resume),
    calling(0x2411b0, 364, 0x1b7e_aa21_f99c_ad07, weapon_dropped, &[0x24127b, 0x2412b0, 0x2412ec, 0x2412f5, 0x241313], dropped_resume),
    calling(0x2413f0, 284, 0x88d1_da0e_3486_5484, spawn_zone_valid, &[0x241480, 0x2414da], spawn_zone_resume),
    calling(0x241520, 256, 0x1268_059d_1516_1638, allow_pickup, &[0x2415bd], allow_pickup_resume),
    calling(0x241620, 379, 0x3e47_07f8_bc2f_a098, nearby_weapon, &[0x2416f8, 0x241704, 0x241715, 0x24173c, 0x241745, 0x241763, 0x24176e, 0x241791], nearby_weapon_resume),
    calling(0x2417a0, 342, 0x197c_789d_3f81_dfe1, render_bombs, &[0x2417f6, 0x24184e, 0x24189a, 0x2418de], render_bombs_resume),
    calling(0x2422d0, 279, 0x9b36_fd60_9ccf_da54, create_flag, &[0x242314, 0x24234c, 0x242378, 0x242391, 0x2423d2, 0x2423de], create_flag_resume),
    calling(0x2423f0, 284, 0xe766_bcec_3448_abe9, ensure_flags, &[0x242466, 0x2424cb, 0x2424d1, 0x2424e5, 0x2424f5], ensure_flags_resume),
    calling(0x243400, 923, 0x5484_af5d_1f10_8cb9, build_update, &[0x243428], build_update_resume),
    calling(0x2437a0, 636, 0x24cd_53a4_069c_5706, apply_update, &[0x2437c1, 0x2437e3], apply_update_resume),
    leaf(0x243ed0, 459, 0xf754_d7e6_ca4c_357f, goal_nav_point),
    calling(0x2bc5c0, 275, 0xb92b_ab1b_3a17_878e, ball_color, &[0x2bc5cb, 0x2bc647], ball_color_resume),
    calling(0x2bc6e0, 575, 0x634d_c36b_addd_9caf, ball_nav_points, &[0x2bc755, 0x2bc762, 0x2bc7c9, 0x2bc7dd, 0x2bc7e9, 0x2bc85b, 0x2bc8a1, 0x2bc8af, 0x2bc8bc, 0x2bc8ec, 0x2bc8f7, 0x2bc901, 0x2bc90a], ball_nav_resume),
    calling(0x2bd820, 228, 0xc788_8f55_0280_636c, king_nav_points, &[0x2bd84e, 0x2bd88f, 0x2bd8ce, 0x2bd8dc, 0x2bd8ea, 0x2bd8f3], king_nav_resume),
];

// Registers and flags.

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

/// The flags of a logical operation's result, and that result.
fn logic(cpu: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(cpu, value);
    value
}

/// A byte `test`, answering whether any bit was set.
fn test8(cpu: &mut CpuAbi, value: u8) -> bool {
    logic_flags(cpu, sext8(value));
    value != 0
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn sub(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(cpu, a, b, 32);
    a.wrapping_sub(b)
}

fn inc(cpu: &mut CpuAbi, value: u32) -> u32 {
    inc_flags(cpu, value);
    value.wrapping_add(1)
}

/// `dec`, which preserves the carry.
fn dec(cpu: &mut CpuAbi, value: u32) -> u32 {
    let carry = cpu.eflags & 1;
    let defined = cpu.eflags_defined & 1;
    sub_flags(cpu, value, 1, 32);
    cpu.eflags = cpu.eflags & !1 | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | defined;
    value.wrapping_sub(1)
}

/// `cmp a, b`, answering whether they were equal.
fn is(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    sub_flags(cpu, a, b, 32);
    a == b
}

fn is8(cpu: &mut CpuAbi, a: u8, b: u8) -> bool {
    sub_flags(cpu, a.into(), b.into(), 8);
    a == b
}

fn is16(cpu: &mut CpuAbi, a: u16, b: u16) -> bool {
    sub_flags(cpu, a.into(), b.into(), 16);
    a == b
}

/// `cmp a, b`, answering the signed `a < b`.
fn below(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    sub_flags(cpu, a, b, 32);
    (a as i32) < b as i32
}

/// `imul`: CF and OF say whether the product was cut.
fn imul(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let product = i64::from(a as i32) * i64::from(b as i32);
    let cut = i64::from(product as i32) != product;
    cpu.eflags = (cpu.eflags & !0x8d5) | if cut { 0x801 } else { 0 };
    cpu.eflags_defined = (cpu.eflags_defined & !0x8d5) | 0x801;
    product as u32
}

/// `shl value, count`; a count of zero leaves the flags.
fn shl(cpu: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return value;
    }
    let result = value << count;
    logic_flags(cpu, result);
    let carry = (value >> (32 - count)) & 1;
    cpu.eflags |= carry;
    if count == 1 {
        cpu.eflags |= ((result >> 31) ^ carry) << 11;
    } else {
        cpu.eflags_defined &= !0x800;
    }
    result
}

// Memory.

fn read8(mem: &Guest, at: u32) -> Result<u8, GuestFault> {
    Ok(mem.read::<1>(at)?[0])
}

fn write8(mem: &mut Guest, at: u32, value: u8) -> Result<(), GuestFault> {
    mem.write(at, [value])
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

fn set_stack(cpu: &CpuAbi, mem: &mut Guest, n: u32, value: u32) -> Result<(), GuestFault> {
    mem.set_u32(cpu.esp.wrapping_add(n), value)
}

/// `rep stosd` of EAX, ECX dwords from EDI.
fn stosd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step = if cpu.eflags & 0x400 == 0 {
        4
    } else {
        4u32.wrapping_neg()
    };
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

/// `add esp, locals; ret popped`.
fn leave(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    locals: u32,
    popped: u32,
) -> Result<TransferAbi, GuestFault> {
    cpu.esp = add(cpu, cpu.esp, locals);
    mem.ret(cpu, popped)
}

/// The event kind (3, or 10 outside Assault), built at `buffer`.
fn start_event(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    game: u32,
    buffer: u32,
    event: u32,
    resume: u32,
) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = logic(cpu, 0);
    let other_game = !is(cpu, game, 9);
    set_low8(&mut cpu.ecx, other_game.into());
    cpu.eax = cpu.esp.wrapping_add(buffer);
    cpu.edx = event;
    cpu.ecx = dec(cpu, cpu.ecx);
    cpu.ecx = logic(cpu, cpu.ecx & 7);
    cpu.ecx = add(cpu, cpu.ecx, 3);
    mem.call(cpu, EVENT_INITIALIZE, resume)
}

/// Names the event's team from SI (-1 for the neutral 8) at `slot`, and
/// posts it.
fn post_event(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    slot: u32,
    buffer: u32,
    through_ecx: bool,
    resume: u32,
) -> Result<TransferAbi, GuestFault> {
    let team = cpu.esi as u16;
    cpu.eax = if is16(cpu, team, 8) {
        logic(cpu, u32::MAX)
    } else {
        sext16(team)
    };
    let named = sext16(cpu.eax as u16);
    if through_ecx {
        cpu.ecx = named;
    }
    cpu.eax = cpu.esp.wrapping_add(buffer);
    set_stack(cpu, mem, slot, named)?;
    mem.call(cpu, EVENT_POST, resume)
}

// CTF.

fn new_map(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    for word in [cpu.ecx, cpu.ebx, cpu.ebp, cpu.esi] {
        push(cpu, mem, word)?;
    }
    cpu.esi = mem.u32(ENGINE)?;
    cpu.esi = add(cpu, cpu.esi, 0xfc);
    cpu.eax = logic(cpu, 0);
    push(cpu, mem, cpu.edi)?;
    cpu.ecx = 0x82;
    cpu.edi = cpu.esi;
    stosd(cpu, mem)?;
    cpu.ebp = logic(cpu, u32::MAX);
    cpu.eax = cpu.ebp;
    for offset in [0x26, 0x2a, 0x2e, 0x32] {
        mem.set_u32(cpu.esi.wrapping_add(offset), cpu.eax)?;
    }
    mem.set_u32(CTF, cpu.esi)?;
    write16(mem, cpu.esi.wrapping_add(0x36), cpu.eax as u16)?;
    cpu.edi = logic(cpu, 0);
    cpu.ebx = cpu.esi.wrapping_add(0x14);
    map_team(cpu, mem)
}

/// The next team's two net points.
fn map_team(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, 0)?;
    set_low8(&mut cpu.eax, 1);
    cpu.edx = cpu.edi;
    set_stack(cpu, mem, 0x14, cpu.ebp)?;
    mem.call(cpu, FIND_NETPOINT, 0x2401af)
}

fn new_map_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x2401af => {
            cpu.ecx = cpu.esp.wrapping_add(0x10);
            write16(mem, cpu.ebx.wrapping_sub(0x12), cpu.eax as u16)?;
            push(cpu, mem, cpu.ecx)?;
            logic(cpu, 0);
            set_low8(&mut cpu.eax, 0);
            cpu.edx = cpu.edi;
            mem.call(cpu, FIND_NETPOINT, 0x2401c1)
        }
        0x2401c1 => {
            let word = read16(mem, cpu.esp.wrapping_add(0x10))?;
            set_low16(&mut cpu.edx, word);
            write16(mem, cpu.ebx, cpu.eax as u16)?;
            write16(mem, cpu.ebx.wrapping_add(0x12), cpu.edx as u16)?;
            mem.call(cpu, ARMING_ZONE, 0x2401d2)
        }
        0x2401d2 => {
            cpu.edi = inc(cpu, cpu.edi);
            cpu.ebx = add(cpu, cpu.ebx, 2);
            if below(cpu, cpu.edi, 9) {
                return map_team(cpu, mem);
            }
            push(cpu, mem, 0)?;
            set_low8(&mut cpu.eax, 1);
            cpu.edx = cpu.ebp;
            mem.call(cpu, FIND_NETPOINT, 0x2401e6)
        }
        _ => {
            mem.set_u32(cpu.esi.wrapping_add(0x38), cpu.eax)?;
            write8(mem, cpu.esi, 1)?;
            cpu.eax = cpu.ebp;
            for offset in [0x114, 0x118, 0x11c, 0x120] {
                mem.set_u32(cpu.esi.wrapping_add(offset), cpu.eax)?;
            }
            write16(mem, cpu.esi.wrapping_add(0x124), cpu.eax as u16)?;
            for offset in (0x14c..0x170).step_by(4) {
                mem.set_u32(cpu.esi.wrapping_add(offset), cpu.ebp)?;
            }
            cpu.edi = pop(cpu, mem)?;
            for offset in (0x17c..0x1a0).step_by(4) {
                mem.set_u32(cpu.esi.wrapping_add(offset), cpu.ebp)?;
            }
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            set_low8(&mut cpu.eax, 1);
            cpu.ebx = pop(cpu, mem)?;
            cpu.ecx = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

fn weapon_picked_up(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(OPTIONS)?;
    let kind = read8(mem, cpu.eax.wrapping_add(0xc))?;
    set_low8(&mut cpu.ecx, kind);
    cpu.esp = sub(cpu, cpu.esp, 0x24);
    if is8(cpu, kind, 4) {
        return leave(cpu, mem, 0x24, 8);
    }
    cpu.ecx = stack(cpu, mem, 0x28)?;
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0x44))?;
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
    cpu.ecx = cpu.ecx.wrapping_add(cpu.ecx * 2);
    cpu.ecx = shl(cpu, cpu.ecx, 2);
    cpu.edx = mem.u32(cpu.edx.wrapping_add(cpu.ecx).wrapping_add(8))?;
    cpu.edx = mem.u32(cpu.edx)?;
    cpu.edx = logic(cpu, cpu.edx & 0xffff);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(TAGS)?;
    cpu.edx = shl(cpu, cpu.edx, 4);
    cpu.edx = mem.u32(cpu.edx.wrapping_add(cpu.esi).wrapping_add(8))?;
    let weapon = read16(mem, cpu.edx.wrapping_add(0x290))?;
    if !is16(cpu, weapon, 1) {
        cpu.esi = pop(cpu, mem)?;
        return leave(cpu, mem, 0x24, 8);
    }
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0x44))?;
    cpu.eax = stack(cpu, mem, 0x30)?;
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(cpu.ecx).wrapping_add(8))?;
    cpu.esi = sext16(read16(mem, cpu.ecx.wrapping_add(0x17e))?);
    cpu.eax = logic(cpu, cpu.eax & 0xffff);
    let none = is(cpu, cpu.esi, u32::MAX);
    cpu.eax = cpu.eax.wrapping_add(cpu.eax * 2);
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = mem.u32(cpu.edx.wrapping_add(cpu.eax * 4).wrapping_add(8))?;
    set_stack(cpu, mem, 0x30, cpu.ebx)?;
    if none {
        return picked_up_done(cpu, mem, false);
    }
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(CTF)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(cpu.ebx.wrapping_add(0x13c))?;
    if is(cpu, cpu.edi, u32::MAX) {
        return take_flag(cpu, mem);
    }
    cpu.edx = mem.u32(PLAYERS)?;
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.edi = logic(cpu, cpu.edi & 0xffff);
    cpu.eax = cpu.edi;
    cpu.eax = imul(cpu, cpu.eax, PLAYER_SIZE);
    cpu.eax = add(cpu, cpu.eax, cpu.ecx);
    let state = read8(mem, carried(cpu))?;
    if test8(cpu, state & 1) {
        return take_flag(cpu, mem);
    }
    cpu.ecx = mem.u32(OPTIONS)?;
    let game = mem.u32(cpu.ecx.wrapping_add(0x180))?;
    let assault = is(cpu, game, 9);
    cpu.edx = sext8(read8(mem, cpu.eax.wrapping_add(0xc0))?);
    push(cpu, mem, 1)?;
    cpu.eax = cpu.edi;
    cpu.ecx = if assault { 0x15 } else { 0xf };
    let resume = if assault { 0x2410eb } else { 0x2410ca };
    mem.call(cpu, PLAYER_STATISTIC, resume)
}

/// The team's flag byte: `[CTF + team + 0x170]` with CTF in EBP.
fn carried(cpu: &CpuAbi) -> u32 {
    cpu.esi.wrapping_add(cpu.ebp).wrapping_add(0x170)
}

fn take_flag(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let mut state = read8(mem, carried(cpu))? | 1;
    logic(cpu, sext8(state));
    set_low8(&mut cpu.eax, state);
    state &= 0xfd;
    set_low8(&mut cpu.edx, cpu.eax as u8);
    logic(cpu, sext8(state));
    set_low8(&mut cpu.edx, state);
    write8(mem, carried(cpu), cpu.eax as u8)?;
    push(cpu, mem, 0x200)?;
    write8(mem, carried(cpu), state)?;
    mem.call(cpu, DIRTY_STATE, 0x241111)
}

fn picked_up_announce(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edi = mem.u32(cpu.ebx.wrapping_add(0x13c))?;
    if is(cpu, cpu.edi, u32::MAX) {
        return picked_up_done(cpu, mem, true);
    }
    logic(cpu, cpu.esi);
    if (cpu.esi as i32) < 0 || !below(cpu, cpu.esi, 9) {
        return picked_up_done(cpu, mem, true);
    }
    cpu.edx = mem.u32(OPTIONS)?;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(0x180))?;
    start_event(cpu, mem, cpu.eax, 0x10, 1, 0x241175)
}

fn picked_up_done(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    saved: bool,
) -> Result<TransferAbi, GuestFault> {
    if saved {
        cpu.edi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
    }
    cpu.ebx = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem, 0x24, 8)
}

fn picked_up_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x2410ca => {
            cpu.ebx = 1;
            cpu.eax = 0x12;
            cpu.ecx = cpu.edi;
            mem.call(cpu, TEAM_STATISTIC, 0x2410db)
        }
        0x2410db => {
            cpu.ebx = stack(cpu, mem, 0x38)?;
            take_flag(cpu, mem)
        }
        0x2410eb => take_flag(cpu, mem),
        0x241111 => {
            logic(cpu, cpu.esi);
            if (cpu.esi as i32) < 0 || !below(cpu, cpu.esi, 9) {
                return picked_up_announce(cpu, mem);
            }
            push(cpu, mem, 0x80)?;
            let at = cpu.ebp.wrapping_add(cpu.esi.wrapping_mul(2));
            write16(mem, at.wrapping_add(0x114), 0xffff)?;
            write16(mem, at.wrapping_add(0x126), 0)?;
            mem.call(cpu, DIRTY_STATE, 0x241138)
        }
        0x241138 => picked_up_announce(cpu, mem),
        0x241175 => {
            cpu.ecx = cpu.eax;
            cpu.eax = cpu.edi;
            mem.call(cpu, EVENT_PLAYER, 0x24117e)
        }
        0x24117e => post_event(cpu, mem, 0x28, 0x10, false, 0x24119c),
        _ => picked_up_done(cpu, mem, true),
    }
}

fn weapon_dropped(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edx = mem.u32(OPTIONS)?;
    let kind = read8(mem, cpu.edx.wrapping_add(0xc))?;
    set_low8(&mut cpu.eax, kind);
    cpu.esp = sub(cpu, cpu.esp, 0x24);
    if is8(cpu, kind, 4) {
        return leave(cpu, mem, 0x24, 8);
    }
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x44))?;
    cpu.eax = stack(cpu, mem, 0x28)?;
    cpu.eax = logic(cpu, cpu.eax & 0xffff);
    push(cpu, mem, cpu.esi)?;
    cpu.eax = cpu.eax.wrapping_add(cpu.eax * 2);
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(cpu.eax * 4).wrapping_add(8))?;
    cpu.esi = mem.u32(cpu.eax)?;
    cpu.esi = logic(cpu, cpu.esi & 0xffff);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(TAGS)?;
    cpu.esi = shl(cpu, cpu.esi, 4);
    cpu.esi = mem.u32(cpu.esi.wrapping_add(cpu.edi).wrapping_add(8))?;
    let weapon = read16(mem, cpu.esi.wrapping_add(0x290))?;
    if !is16(cpu, weapon, 1) {
        return dropped_done(cpu, mem, false);
    }
    cpu.esi = sext16(read16(mem, cpu.eax.wrapping_add(0x17e))?);
    logic(cpu, cpu.esi);
    if (cpu.esi as i32) < 0 || !below(cpu, cpu.esi, 9) {
        return dropped_done(cpu, mem, false);
    }
    cpu.eax = stack(cpu, mem, 0x34)?;
    cpu.edi = mem.u32(CTF)?;
    cpu.eax = logic(cpu, cpu.eax & 0xffff);
    cpu.eax = cpu.eax.wrapping_add(cpu.eax * 2);
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(cpu.ecx.wrapping_add(cpu.eax * 4).wrapping_add(8))?;
    let state = read8(mem, dropped_flag(cpu))?;
    let word = cpu.edi.wrapping_add(cpu.esi.wrapping_mul(2));
    if test8(cpu, state & 1) {
        let time = read16(mem, cpu.edx.wrapping_add(0x230))?;
        set_low16(&mut cpu.ecx, time);
        cpu.edx = mem.u32(CLOCK)?;
        write16(mem, word.wrapping_add(0x114), cpu.ecx as u16)?;
        let rate = read16(mem, cpu.edx.wrapping_add(2))?;
        set_low16(&mut cpu.eax, rate);
        write16(mem, word.wrapping_add(0x126), cpu.eax as u16)?;
    } else {
        write16(mem, word.wrapping_add(0x114), 0xffff)?;
        write16(mem, word.wrapping_add(0x126), 0)?;
    }
    push(cpu, mem, 0x80)?;
    mem.call(cpu, DIRTY_STATE, 0x24127b)
}

/// The team's flag byte with CTF in EDI.
fn dropped_flag(cpu: &CpuAbi) -> u32 {
    cpu.edi.wrapping_add(cpu.esi).wrapping_add(0x170)
}

fn dropped_done(cpu: &mut CpuAbi, mem: &mut Guest, saved: bool) -> Result<TransferAbi, GuestFault> {
    if saved {
        cpu.ebp = pop(cpu, mem)?;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem, 0x24, 8)
}

/// With the options in EAX: the carrier's event, unless the game is over.
fn dropped_announce(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ebp = mem.u32(cpu.ebp.wrapping_add(0x13c))?;
    if is(cpu, cpu.ebp, u32::MAX) {
        return dropped_done(cpu, mem, true);
    }
    let over = read8(mem, cpu.edi.wrapping_add(0x204))?;
    if test8(cpu, over & 1) {
        return dropped_done(cpu, mem, true);
    }
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0x180))?;
    start_event(cpu, mem, cpu.edx, 0xc, 2, 0x2412ec)
}

fn dropped_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x24127b => {
            cpu.eax = mem.u32(OPTIONS)?;
            let game = mem.u32(cpu.eax.wrapping_add(0x180))?;
            if !is(cpu, game, 9) {
                return dropped_announce(cpu, mem);
            }
            let state = read8(mem, dropped_flag(cpu))?;
            let mut keep = false;
            if test8(cpu, state & 1) {
                let option = read8(mem, cpu.eax.wrapping_add(0x22c))?;
                keep = test8(cpu, option & 0x20);
            }
            if !keep {
                let at = cpu.edi.wrapping_add(cpu.esi.wrapping_mul(2));
                write16(mem, at.wrapping_add(0x1a0), 0xffff)?;
            }
            push(cpu, mem, 0x100)?;
            mem.call(cpu, DIRTY_STATE, 0x2412b0)
        }
        0x2412b0 => {
            cpu.eax = mem.u32(OPTIONS)?;
            dropped_announce(cpu, mem)
        }
        0x2412ec => {
            cpu.ecx = cpu.eax;
            cpu.eax = cpu.ebp;
            mem.call(cpu, EVENT_PLAYER, 0x2412f5)
        }
        0x2412f5 => post_event(cpu, mem, 0x24, 0xc, true, 0x241313),
        _ => dropped_done(cpu, mem, true),
    }
}

fn spawn_zone_valid(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.ecx)?;
    cpu.eax = stack(cpu, mem, 0xc)?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0xc))?;
    cpu.ecx = mem.u32(OPTIONS)?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.ebx = 1;
    cpu.esi = cpu.eax;
    cpu.esi = logic(cpu, cpu.esi & cpu.ebx);
    push(cpu, mem, cpu.edi)?;
    write8(mem, cpu.esp.wrapping_add(0xf), cpu.ebx as u8)?;
    set_stack(cpu, mem, 0x18, cpu.eax)?;
    if cpu.esi != 0 {
        return attacking_zone(cpu, mem);
    }
    let flags = cpu.eax as u8;
    let defending = test8(cpu, flags & 2);
    cpu.edx = 9;
    if defending {
        let game = mem.u32(cpu.ecx.wrapping_add(0x180))?;
        if !is(cpu, game, cpu.edx) {
            return attacking_zone(cpu, mem);
        }
    }
    cpu.edi = cpu.eax;
    cpu.edi = logic(cpu, cpu.edi & 4);
    if cpu.edi == 0 {
        if !test8(cpu, flags & 8) {
            return spawn_zone_done(cpu, mem);
        }
        let game = mem.u32(cpu.ecx.wrapping_add(0x180))?;
        if !is(cpu, game, cpu.edx) {
            return spawn_zone_done(cpu, mem);
        }
    }
    let rule = mem.u32(cpu.ecx.wrapping_add(0x240))?;
    let fixed = is(cpu, rule, cpu.ebx);
    cpu.esi = mem.u32(CTF)?;
    if fixed {
        cpu.ebx = mem.u32(cpu.esi.wrapping_add(0x1f4))?;
    } else {
        player_team(cpu, mem)?;
    }
    mem.call(cpu, MULTIPLAYER_WEAPON, 0x241480)
}

fn attacking_zone(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let rule = mem.u32(cpu.ecx.wrapping_add(0x240))?;
    let fixed = is(cpu, rule, cpu.ebx);
    cpu.edi = mem.u32(CTF)?;
    if fixed {
        cpu.ebx = mem.u32(cpu.edi.wrapping_add(0x1f4))?;
    } else {
        player_team(cpu, mem)?;
    }
    mem.call(cpu, MULTIPLAYER_WEAPON, 0x2414da)
}

/// EBX the team of the player argument.
fn player_team(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.ecx = stack(cpu, mem, 0x14)?;
    cpu.edx = mem.u32(PLAYERS)?;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
    cpu.ecx = imul(cpu, cpu.ecx, PLAYER_SIZE);
    cpu.ebx = sext8(read8(
        mem,
        cpu.ecx.wrapping_add(cpu.eax).wrapping_add(0xc0),
    )?);
    Ok(())
}

fn spawn_zone_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let answer = read8(mem, cpu.esp.wrapping_add(0xf))?;
    set_low8(&mut cpu.eax, answer);
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn spawn_zone_resume(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    logic(cpu, cpu.eax);
    if cpu.eax == 0 {
        return spawn_zone_done(cpu, mem);
    }
    let attacking = pc == 0x2414da;
    let ctf = if attacking { cpu.edi } else { cpu.esi };
    let state = read8(mem, ctf.wrapping_add(cpu.ebx).wrapping_add(0x170))?;
    let home = !state & 1;
    logic(cpu, sext8(home));
    set_low8(&mut cpu.eax, home);
    let wanted = if attacking { cpu.esi } else { cpu.edi };
    logic(cpu, wanted);
    if wanted == 0 || !test8(cpu, home) {
        let flags = read8(mem, cpu.esp.wrapping_add(0x18))?;
        if !test8(cpu, flags & if attacking { 2 } else { 8 }) || test8(cpu, home) {
            return spawn_zone_done(cpu, mem);
        }
    }
    write8(mem, cpu.esp.wrapping_add(0xf), 0)?;
    spawn_zone_done(cpu, mem)
}

fn allow_pickup(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.ecx)?;
    cpu.eax = mem.u32(ENGINE)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0xc14))?;
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(cpu.ecx.wrapping_mul(4).wrapping_add(ENGINES))?;
    logic(cpu, cpu.esi);
    set_low8(&mut cpu.edx, 1);
    write8(mem, cpu.esp.wrapping_add(0xb), cpu.edx as u8)?;
    let mut playing = false;
    if cpu.esi != 0 {
        let phase = read16(mem, cpu.eax.wrapping_add(0x6c))?;
        if is16(cpu, phase, 1) {
            cpu.ebp = mem.u32(OPTIONS)?;
            let kind = read8(mem, cpu.ebp.wrapping_add(0xc))?;
            playing = is8(cpu, kind, 4) || {
                let state = mem.u32(cpu.eax.wrapping_add(0xc04))?;
                is(cpu, state, 1)
            };
        }
    }
    if !playing {
        let zero = logic(cpu, 0);
        set_low8(&mut cpu.edx, zero as u8);
        return refuse_pickup(cpu, mem);
    }
    cpu.ecx = stack(cpu, mem, 0x10)?;
    if is(cpu, cpu.ecx, u32::MAX) {
        return refuse_pickup(cpu, mem);
    }
    cpu.eax = stack(cpu, mem, 0x14)?;
    if is(cpu, cpu.eax, u32::MAX) {
        return refuse_pickup(cpu, mem);
    }
    cpu.edx = mem.u32(PLAYERS)?;
    cpu.esi = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
    cpu.ecx = imul(cpu, cpu.ecx, PLAYER_SIZE);
    cpu.ecx = add(cpu, cpu.ecx, cpu.esi);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.ecx;
    cpu.ecx = cpu.eax;
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
    cpu.ecx = cpu.ecx.wrapping_add(cpu.ecx * 2);
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(cpu.ecx * 4).wrapping_add(8))?;
    cpu.esi = sext16(read16(mem, cpu.ecx.wrapping_add(0x17e))?);
    mem.call(cpu, GAME_RUNNING, 0x2415bd)
}

/// `pop esi; mov al, dl; pop ebp; pop ecx; ret 8`.
fn refuse_pickup(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esi = pop(cpu, mem)?;
    set_low8(&mut cpu.eax, cpu.edx as u8);
    cpu.ebp = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn allow_pickup_resume(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let refused = !pickup_allowed(cpu, mem)?;
    if refused {
        cpu.edi = pop(cpu, mem)?;
        let zero = logic(cpu, 0);
        set_low8(&mut cpu.edx, zero as u8);
    } else {
        let answer = read8(mem, cpu.esp.wrapping_add(0xf))?;
        set_low8(&mut cpu.edx, answer);
        cpu.edi = pop(cpu, mem)?;
    }
    refuse_pickup(cpu, mem)
}

fn pickup_allowed(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    let running = cpu.eax as u16;
    if !is16(cpu, running, 1) || is(cpu, cpu.esi, u32::MAX) {
        return Ok(true);
    }
    cpu.eax = mem.u32(cpu.ebp.wrapping_add(0x180))?;
    if is(cpu, cpu.eax, 9) {
        cpu.edx = mem.u32(CTF)?;
        let state = read8(mem, cpu.edx.wrapping_add(cpu.esi).wrapping_add(0x170))?;
        if test8(cpu, state & 2) {
            return Ok(false);
        }
    }
    if is(cpu, cpu.esi, 8) {
        return Ok(true);
    }
    if !is(cpu, cpu.eax, 9) {
        cpu.ecx = sext8(read8(mem, cpu.edi.wrapping_add(0xc0))?);
        if is(cpu, cpu.esi, cpu.ecx) {
            return Ok(false);
        }
        if !is(cpu, cpu.eax, 9) {
            return Ok(true);
        }
    }
    cpu.edx = sext8(read8(mem, cpu.edi.wrapping_add(0xc0))?);
    Ok(is(cpu, cpu.esi, cpu.edx))
}

fn nearby_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(PLAYERS)?;
    cpu.esp = sub(cpu, cpu.esp, 0x24);
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = stack(cpu, mem, 0x2c)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.ecx = stack(cpu, mem, 0x34)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.ebx;
    cpu.edi = logic(cpu, cpu.edi & 0xffff);
    cpu.eax = cpu.edi;
    cpu.eax = imul(cpu, cpu.eax, PLAYER_SIZE);
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
    cpu.edx = cpu.ecx.wrapping_add(cpu.ecx * 2);
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(cpu.edx * 4).wrapping_add(8))?;
    cpu.eax = add(cpu, cpu.eax, cpu.esi);
    cpu.esi = sext16(read16(mem, cpu.edx.wrapping_add(0x17e))?);
    if is(cpu, cpu.esi, u32::MAX) || is(cpu, cpu.esi, 8) {
        return nearby_done(cpu, mem, false);
    }
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(OPTIONS)?;
    cpu.ecx = mem.u32(cpu.ebp.wrapping_add(0x180))?;
    let mut own = false;
    if !is(cpu, cpu.ecx, 9) {
        cpu.edx = sext8(read8(mem, cpu.eax.wrapping_add(0xc0))?);
        own = is(cpu, cpu.esi, cpu.edx);
        if !own && !is(cpu, cpu.ecx, 9) {
            return nearby_done(cpu, mem, true);
        }
    }
    if !own {
        cpu.edx = sext8(read8(mem, cpu.eax.wrapping_add(0xc0))?);
        if is(cpu, cpu.esi, cpu.edx) {
            return nearby_done(cpu, mem, true);
        }
    }
    set_low8(&mut cpu.eax, 4);
    let options = read8(mem, cpu.ebp.wrapping_add(0x22c))?;
    if !test8(cpu, options & 4) {
        cpu.edx = mem.u32(CTF)?;
        let state = read8(mem, cpu.edx.wrapping_add(cpu.esi).wrapping_add(0x170))?;
        if !test8(cpu, state & 1) {
            return nearby_done(cpu, mem, true);
        }
        let zero = logic(cpu, 0);
        set_low8(&mut cpu.eax, zero as u8);
        cpu.ecx = cpu.ebx;
        return mem.call(cpu, FLAG_FAILURE, 0x241791);
    }
    let kind = read8(mem, cpu.ebp.wrapping_add(0xc))?;
    if is8(cpu, kind, 4) {
        return nearby_done(cpu, mem, true);
    }
    let paused = read8(mem, cpu.ebp.wrapping_add(0x1128))?;
    set_low8(&mut cpu.eax, paused);
    if test8(cpu, paused) {
        return nearby_done(cpu, mem, true);
    }
    cpu.eax = mem.u32(CTF)?;
    let state = read8(mem, cpu.eax.wrapping_add(cpu.esi).wrapping_add(0x170))?;
    if !test8(cpu, state & 1) {
        return nearby_done(cpu, mem, true);
    }
    let assault = is(cpu, cpu.ecx, 9);
    cpu.eax = cpu.edi;
    push(cpu, mem, 1)?;
    cpu.ecx = if assault { 0x16 } else { 0x11 };
    let resume = if assault { 0x2416f8 } else { 0x241704 };
    mem.call(cpu, PLAYER_STATISTIC, resume)
}

fn nearby_done(cpu: &mut CpuAbi, mem: &mut Guest, saved: bool) -> Result<TransferAbi, GuestFault> {
    if saved {
        cpu.ebp = pop(cpu, mem)?;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem, 0x24, 8)
}

fn return_event(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(cpu.ebp.wrapping_add(0x180))?;
    start_event(cpu, mem, cpu.eax, 0x10, 3, 0x24173c)
}

fn nearby_weapon_resume(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x2416f8 => return_event(cpu, mem),
        0x241704 => {
            cpu.ebx = 1;
            cpu.eax = 0x14;
            cpu.ecx = cpu.edi;
            mem.call(cpu, TEAM_STATISTIC, 0x241715)
        }
        0x241715 => {
            cpu.ebx = stack(cpu, mem, 0x38)?;
            return_event(cpu, mem)
        }
        0x24173c => {
            cpu.ecx = cpu.eax;
            cpu.eax = cpu.ebx;
            mem.call(cpu, EVENT_PLAYER, 0x241745)
        }
        0x241745 => post_event(cpu, mem, 0x28, 0x10, true, 0x241763),
        0x241763 => {
            cpu.eax = stack(cpu, mem, 0x3c)?;
            push(cpu, mem, 0)?;
            mem.call(cpu, FLAG_RESET, 0x24176e)
        }
        _ => nearby_done(cpu, mem, true),
    }
}

fn render_bombs(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(OPTIONS)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x180))?;
    cpu.esp = sub(cpu, cpu.esp, 0xc);
    if !is(cpu, cpu.ecx, 9) {
        return leave(cpu, mem, 0xc, 4);
    }
    cpu.ecx = mem.u32(PLAYERS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x240))?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = stack(cpu, mem, 0x18)?;
    cpu.ebp = logic(cpu, cpu.ebp & 0xffff);
    cpu.ebp = imul(cpu, cpu.ebp, PLAYER_SIZE);
    cpu.ebp = add(cpu, cpu.ebp, cpu.edx);
    if is(cpu, cpu.ecx, 2) {
        return render_teams(cpu, mem);
    }
    let team = read8(mem, cpu.ebp.wrapping_add(0xc0))?;
    set_low8(&mut cpu.eax, team);
    if is8(cpu, team, 0xff) {
        return render_done(cpu, mem);
    }
    set_low16(&mut cpu.ebx, sext8(team) as u16);
    mem.call(cpu, MULTIPLAYER_WEAPON, 0x2417f6)
}

fn render_teams(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = logic(cpu, 0);
    cpu.ebx = logic(cpu, u32::MAX);
    cpu.esi = 0x14;
    render_team(cpu, mem)
}

fn render_team(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edx = mem.u32(ENGINE)?;
    let word = read16(mem, cpu.esi.wrapping_add(cpu.edx).wrapping_sub(4))?;
    set_low16(&mut cpu.eax, word);
    if is16(cpu, word, 0xffff) {
        return render_next(cpu, mem);
    }
    let own = sext8(read8(mem, cpu.ebp.wrapping_add(0xc0))?) as u16;
    set_low16(&mut cpu.ecx, own);
    if is16(cpu, word, own) {
        return render_next(cpu, mem);
    }
    cpu.ecx = sext16(word);
    mem.call(cpu, TEAM_IN_GAME, 0x24184e)
}

/// Draws the disc at net point AX for the side named by ECX.
fn render_disc(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    side: u32,
    resume: u32,
) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(SCENARIO)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x11c))?;
    cpu.eax = sext16(cpu.eax as u16);
    cpu.eax = shl(cpu, cpu.eax, 5);
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(cpu.edx).wrapping_add(4))?;
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    cpu.edx = mem.u32(cpu.eax)?;
    set_stack(cpu, mem, 0x10, cpu.edx)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(8))?;
    set_stack(cpu, mem, 0x14, cpu.ecx)?;
    cpu.eax = cpu.esp.wrapping_add(0x10);
    cpu.ecx = side;
    set_stack(cpu, mem, 0x18, cpu.edx)?;
    mem.call(cpu, DRAW_DISC, resume)
}

fn render_goal(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(CTF)?;
    let word = read16(mem, cpu.esi.wrapping_add(cpu.eax).wrapping_add(0x12))?;
    set_low16(&mut cpu.eax, word);
    if is16(cpu, word, 0xffff) {
        return render_next(cpu, mem);
    }
    render_disc(cpu, mem, cpu.ebx, 0x2418de)
}

fn render_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edi = inc(cpu, cpu.edi);
    cpu.esi = add(cpu, cpu.esi, 2);
    cpu.ebx = dec(cpu, cpu.ebx);
    if below(cpu, cpu.esi, 0x26) {
        return render_team(cpu, mem);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    render_done(cpu, mem)
}

fn render_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem, 0xc, 4)
}

fn render_bombs_resume(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x2417f6 => {
            logic(cpu, cpu.eax);
            if cpu.eax == 0 {
                return render_done(cpu, mem);
            }
            let held = mem.u32(cpu.eax)?;
            if is(cpu, held, u32::MAX) {
                return render_done(cpu, mem);
            }
            render_teams(cpu, mem)
        }
        0x24184e => {
            if !test8(cpu, cpu.eax as u8) {
                return render_next(cpu, mem);
            }
            cpu.edx = mem.u32(CTF)?;
            let word = read16(mem, cpu.esi.wrapping_add(cpu.edx))?;
            set_low16(&mut cpu.eax, word);
            if is16(cpu, word, 0xffff) {
                return render_goal(cpu, mem);
            }
            render_disc(cpu, mem, cpu.edi, 0x24189a)
        }
        0x24189a => render_goal(cpu, mem),
        _ => render_next(cpu, mem),
    }
}

fn create_flag(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esp = sub(cpu, cpu.esp, 0xc);
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = stack(cpu, mem, 0x14)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(ENGINE)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(CTF)?;
    let at = cpu.edi.wrapping_add(cpu.ebp.wrapping_mul(2));
    write16(mem, at.wrapping_add(0x1a0), 0xffff)?;
    cpu.eax = mem.u32(cpu.esi.wrapping_add(0xc14))?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_mul(4).wrapping_add(ENGINES))?;
    logic(cpu, cpu.ecx);
    if cpu.ecx != 0 {
        cpu.eax = mem.u32(cpu.esi.wrapping_add(0x24))?;
        if !is(cpu, cpu.eax, u32::MAX) {
            push(cpu, mem, 0x100)?;
            push(cpu, mem, cpu.eax)?;
            return mem.call(cpu, QUEUE_ENTITY, 0x242314);
        }
    }
    flag_cleared(cpu, mem)
}

fn flag_cleared(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let at = cpu.edi.wrapping_add(cpu.ebp.wrapping_mul(2));
    write16(mem, at.wrapping_add(0x114), 0xffff)?;
    write16(mem, at.wrapping_add(0x126), 0)?;
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(0xc14))?;
    cpu.eax = mem.u32(cpu.ecx.wrapping_mul(4).wrapping_add(ENGINES))?;
    logic(cpu, cpu.eax);
    if cpu.eax != 0 {
        cpu.eax = mem.u32(cpu.esi.wrapping_add(0x24))?;
        if !is(cpu, cpu.eax, u32::MAX) {
            push(cpu, mem, 0x80)?;
            push(cpu, mem, cpu.eax)?;
            return mem.call(cpu, QUEUE_ENTITY, 0x24234c);
        }
    }
    flag_timed(cpu, mem)
}

fn flag_timed(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    write8(mem, cpu.edi.wrapping_add(cpu.ebp).wrapping_add(0x170), 0)?;
    cpu.edx = mem.u32(cpu.esi.wrapping_add(0xc14))?;
    cpu.eax = mem.u32(cpu.edx.wrapping_mul(4).wrapping_add(ENGINES))?;
    logic(cpu, cpu.eax);
    if cpu.eax != 0 {
        cpu.esi = mem.u32(cpu.esi.wrapping_add(0x24))?;
        if !is(cpu, cpu.esi, u32::MAX) {
            push(cpu, mem, 0x200)?;
            push(cpu, mem, cpu.esi)?;
            return mem.call(cpu, QUEUE_ENTITY, 0x242378);
        }
    }
    flag_spawn(cpu, mem)
}

fn flag_spawn(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if is(cpu, cpu.ebp, 8) {
        cpu.eax = mem.u32(cpu.edi.wrapping_add(0x38))?;
        return flag_at_netpoint(cpu, mem);
    }
    logic(cpu, cpu.ebp);
    if (cpu.ebp as i32) < 0 || !below(cpu, cpu.ebp, 8) {
        return create_done(cpu, mem);
    }
    push(cpu, mem, cpu.ebp)?;
    mem.call(cpu, NETPOINT_OF_TEAM, 0x242391)
}

fn flag_at_netpoint(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if is(cpu, cpu.eax, u32::MAX) {
        return create_done(cpu, mem);
    }
    cpu.ecx = mem.u32(SCENARIO)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x11c))?;
    cpu.eax = shl(cpu, cpu.eax, 5);
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(cpu.edx).wrapping_add(4))?;
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    cpu.edx = mem.u32(cpu.eax)?;
    set_stack(cpu, mem, 0xc, cpu.edx)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(8))?;
    cpu.edi = cpu.esp.wrapping_add(0xc);
    set_stack(cpu, mem, 0x10, cpu.ecx)?;
    set_stack(cpu, mem, 0x14, cpu.edx)?;
    mem.call(cpu, CREATE_FLAG_AT, 0x2423d2)
}

fn create_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    leave(cpu, mem, 0xc, 4)
}

fn create_flag_resume(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x242314 => flag_cleared(cpu, mem),
        0x24234c => flag_timed(cpu, mem),
        0x242378 => flag_spawn(cpu, mem),
        0x242391 => {
            cpu.eax = sext16(cpu.eax as u16);
            if is(cpu, cpu.eax, u32::MAX) {
                return create_done(cpu, mem);
            }
            let at = cpu.edi.wrapping_add(cpu.eax.wrapping_mul(2));
            cpu.eax = sext16(read16(mem, at.wrapping_add(2))?);
            flag_at_netpoint(cpu, mem)
        }
        0x2423d2 => {
            if is(cpu, cpu.eax, u32::MAX) {
                return create_done(cpu, mem);
            }
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, REGISTER_WEAPON, 0x2423de)
        }
        _ => create_done(cpu, mem),
    }
}

fn ensure_flags(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esp = sub(cpu, cpu.esp, 0x50);
    cpu.eax = logic(cpu, u32::MAX);
    for offset in (0x2c..0x44).step_by(4) {
        set_stack(cpu, mem, offset, cpu.eax)?;
    }
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = mem.u32(ENGINE)?;
    set_stack(cpu, mem, 0x48, cpu.eax)?;
    set_stack(cpu, mem, 0x4c, cpu.eax)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = logic(cpu, 0);
    set_stack(cpu, mem, 0x54, cpu.eax)?;
    let weapons = mem.u32(cpu.ebx.wrapping_add(0xc18))?;
    sub_flags(cpu, weapons, cpu.ebp, 32);
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    write8(mem, cpu.esp.wrapping_add(0x13), 1)?;
    set_stack(cpu, mem, 0x14, cpu.ebp)?;
    set_stack(cpu, mem, 0x18, cpu.ebp)?;
    if weapons as i32 <= 0 {
        return delete_strays(cpu, mem);
    }
    cpu.ebx = add(cpu, cpu.ebx, 0xc1c);
    next_weapon(cpu, mem)
}

fn next_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ebp = mem.u32(cpu.ebx)?;
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.eax = cpu.ebp;
    cpu.eax = logic(cpu, cpu.eax & 0xffff);
    cpu.ecx = cpu.eax.wrapping_add(cpu.eax * 2);
    cpu.eax = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.edi = mem.u32(cpu.eax.wrapping_add(cpu.ecx * 4).wrapping_add(8))?;
    cpu.esi = sext16(read16(mem, cpu.edi.wrapping_add(0x17e))?);
    mem.call(cpu, FLAG_EXISTS, 0x242466)
}

/// Deletes the flags the walk listed as strays, then makes the missing ones.
fn delete_strays(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esi = logic(cpu, 0);
    logic(cpu, cpu.ebp);
    if cpu.ebp as i32 > 0 {
        return delete_stray(cpu, mem);
    }
    missing_flags(cpu, mem)
}

fn delete_stray(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edi = mem.u32(
        cpu.esp
            .wrapping_add(cpu.esi.wrapping_mul(4))
            .wrapping_add(0x1c),
    )?;
    cpu.eax = cpu.edi;
    mem.call(cpu, UNREGISTER_WEAPON, 0x2424cb)
}

fn missing_flags(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esi = logic(cpu, 0);
    cpu.edi = logic(cpu, u32::MAX);
    mem.call(cpu, FLAG_EXISTS, 0x2424e5)
}

fn next_team(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esi = inc(cpu, cpu.esi);
    if below(cpu, cpu.esi, 9) {
        return mem.call(cpu, FLAG_EXISTS, 0x2424e5);
    }
    let answer = read8(mem, cpu.esp.wrapping_add(0x13))?;
    set_low8(&mut cpu.eax, answer);
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem, 0x50, 0)
}

/// The team's slot of the per-team flag list at `esp + 0x3c`.
fn team_slot(cpu: &CpuAbi, team: u32) -> u32 {
    cpu.esp
        .wrapping_add(team.wrapping_mul(4))
        .wrapping_add(0x3c)
}

fn ensure_flags_resume(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x242466 => {
            let mut claimed = false;
            if test8(cpu, cpu.eax as u8) {
                cpu.eax = sext16(read16(mem, cpu.edi.wrapping_add(0x17e))?);
                cpu.ecx = mem.u32(team_slot(cpu, cpu.eax))?;
                let free = is(cpu, cpu.ecx, u32::MAX);
                cpu.eax = team_slot(cpu, cpu.eax);
                if free {
                    mem.set_u32(cpu.eax, cpu.ebp)?;
                    claimed = true;
                }
            }
            if !claimed {
                cpu.eax = stack(cpu, mem, 0x14)?;
                let at = cpu.eax.wrapping_mul(4).wrapping_add(0x1c);
                set_stack(cpu, mem, at, cpu.ebp)?;
                cpu.eax = inc(cpu, cpu.eax);
                write8(mem, cpu.esp.wrapping_add(0x13), 0)?;
                set_stack(cpu, mem, 0x14, cpu.eax)?;
            }
            cpu.eax = stack(cpu, mem, 0x18)?;
            cpu.ecx = mem.u32(ENGINE)?;
            cpu.edx = mem.u32(cpu.ecx.wrapping_add(0xc18))?;
            cpu.eax = inc(cpu, cpu.eax);
            cpu.ebx = add(cpu, cpu.ebx, 0x10);
            let more = below(cpu, cpu.eax, cpu.edx);
            set_stack(cpu, mem, 0x18, cpu.eax)?;
            if more {
                return next_weapon(cpu, mem);
            }
            cpu.ebp = stack(cpu, mem, 0x14)?;
            delete_strays(cpu, mem)
        }
        0x2424cb => {
            push(cpu, mem, cpu.edi)?;
            mem.call(cpu, DELETE_OBJECT, 0x2424d1)
        }
        0x2424d1 => {
            cpu.esi = inc(cpu, cpu.esi);
            if below(cpu, cpu.esi, cpu.ebp) {
                return delete_stray(cpu, mem);
            }
            missing_flags(cpu, mem)
        }
        0x2424e5 => {
            if test8(cpu, cpu.eax as u8) {
                let held = mem.u32(team_slot(cpu, cpu.esi))?;
                if is(cpu, held, cpu.edi) {
                    push(cpu, mem, cpu.esi)?;
                    return mem.call(cpu, CREATE_FLAG, 0x2424f5);
                }
            }
            next_team(cpu, mem)
        }
        _ => {
            write8(mem, cpu.esp.wrapping_add(0x13), 0)?;
            next_team(cpu, mem)
        }
    }
}

// The simulation words.

/// The nine words at `from` (in ECX) copied where the baseline differs.
fn diff_words(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    from: u32,
    to: u32,
    bit: u32,
) -> Result<(), GuestFault> {
    for n in 0..9 {
        let word = read16(mem, cpu.ecx.wrapping_add(from + n * 2))?;
        set_low16(&mut cpu.edx, word);
        let old = read16(mem, cpu.esi.wrapping_add(to + n * 2))?;
        if !is16(cpu, old, word) {
            cpu.eax = logic(cpu, cpu.eax | bit);
            write16(mem, cpu.esi.wrapping_add(to + n * 2), word)?;
            set_stack(cpu, mem, 0xc, cpu.eax)?;
        }
    }
    Ok(())
}

fn build_update(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = stack(cpu, mem, 0xc)?;
    cpu.edx = mem.u32(cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = stack(cpu, mem, 0x18)?;
    cpu.eax = logic(cpu, 0);
    cpu.edx = logic(cpu, cpu.edx & 0x1f);
    push(cpu, mem, cpu.edi)?;
    set_stack(cpu, mem, 0xc, cpu.eax)?;
    if cpu.edx != 0 {
        cpu.eax = mem.u32(cpu.ecx)?;
        push(cpu, mem, cpu.esi)?;
        cpu.edi = cpu.esp.wrapping_add(0x10);
        push(cpu, mem, cpu.edi)?;
        push(cpu, mem, cpu.edx)?;
        let target = mem.u32(cpu.eax.wrapping_add(0xa8))?;
        return mem.call(cpu, target, 0x243428);
    }
    build_ctf(cpu, mem)
}

fn build_update_resume(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    cpu.eax = stack(cpu, mem, 0xc)?;
    build_ctf(cpu, mem)
}

fn build_ctf(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let mask = read8(mem, cpu.ebx)?;
    let wanted = test8(cpu, mask & 0x20);
    cpu.ecx = mem.u32(CTF)?;
    if wanted {
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x1f4))?;
        let old = mem.u32(cpu.esi.wrapping_add(0x24))?;
        if !is(cpu, old, cpu.edx) {
            cpu.eax = logic(cpu, cpu.eax | 0x20);
            mem.set_u32(cpu.esi.wrapping_add(0x24), cpu.edx)?;
            set_stack(cpu, mem, 0xc, cpu.eax)?;
        }
    }
    let mask = read8(mem, cpu.ebx)?;
    is8(cpu, mask, 0);
    if mask & 0x80 != 0 {
        diff_words(cpu, mem, 0x114, 0x2c, 0x80)?;
    }
    cpu.edx = mem.u32(cpu.ebx)?;
    if test8(cpu, (cpu.edx >> 8) as u8 & 1) {
        diff_words(cpu, mem, 0x1a0, 0x3e, 0x100)?;
    }
    cpu.edx = mem.u32(cpu.ebx)?;
    if test8(cpu, (cpu.edx >> 8) as u8 & 2) {
        for n in 0..9 {
            let byte = read8(mem, cpu.ecx.wrapping_add(0x170 + n))?;
            set_low8(&mut cpu.edx, byte);
            let old = read8(mem, cpu.esi.wrapping_add(0x50 + n))?;
            if !is8(cpu, old, byte) {
                cpu.eax = logic(cpu, cpu.eax | 0x200);
                write8(mem, cpu.esi.wrapping_add(0x50 + n), byte)?;
                set_stack(cpu, mem, 0xc, cpu.eax)?;
            }
        }
    }
    cpu.edx = mem.u32(cpu.ebx)?;
    if test8(cpu, (cpu.edx >> 8) as u8 & 4) {
        diff_carriers(cpu, mem)?;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.set_u32(cpu.ebx, cpu.eax)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

/// ECX a handle's index, or -1.
fn handle_index(cpu: &mut CpuAbi) {
    cpu.ecx = if is(cpu, cpu.ecx, u32::MAX) {
        logic(cpu, cpu.ecx)
    } else {
        logic(cpu, cpu.ecx & 0xffff)
    };
}

/// Three groups of three carriers, as absolute indices.
fn diff_carriers(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.edx = cpu.esi.wrapping_add(0x60);
    cpu.esi = cpu.ecx.wrapping_add(0x180);
    cpu.edi = 3;
    while cpu.edi != 0 {
        for offset in [-4i32, 0, 4] {
            let to = cpu.edx.wrapping_add_signed(offset);
            cpu.ecx = mem.u32(cpu.esi.wrapping_add_signed(offset))?;
            handle_index(cpu);
            let old = mem.u32(to)?;
            if !is(cpu, old, cpu.ecx) {
                changed_at(cpu, mem, to)?;
            }
        }
        cpu.esi = add(cpu, cpu.esi, 0xc);
        cpu.edx = add(cpu, cpu.edx, 0xc);
        cpu.edi = dec(cpu, cpu.edi);
    }
    Ok(())
}

fn changed_at(cpu: &mut CpuAbi, mem: &mut Guest, to: u32) -> Result<(), GuestFault> {
    cpu.eax = logic(cpu, cpu.eax | 0x400);
    mem.set_u32(to, cpu.ecx)?;
    set_stack(cpu, mem, 0xc, cpu.eax)
}

fn apply_update(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = stack(cpu, mem, 0xc)?;
    cpu.eax = cpu.ebx;
    cpu.eax = logic(cpu, cpu.eax & 0x1f);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = stack(cpu, mem, 0x18)?;
    write8(mem, cpu.esp.wrapping_add(0xb), 1)?;
    if cpu.eax != 0 {
        cpu.edx = mem.u32(cpu.ecx)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.eax)?;
        let target = mem.u32(cpu.edx.wrapping_add(0xac))?;
        return mem.call(cpu, target, 0x2437c1);
    }
    apply_sides(cpu, mem)
}

fn apply_sides(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let switching = test8(cpu, cpu.ebx as u8 & 0x20);
    cpu.eax = mem.u32(CTF)?;
    if switching {
        cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x24))?;
        let old = mem.u32(cpu.eax.wrapping_add(0x1f4))?;
        if !is(cpu, old, cpu.ecx) {
            push(cpu, mem, cpu.ecx)?;
            return mem.call(cpu, SWITCH_SIDES, 0x2437e3);
        }
    }
    apply_ctf(cpu, mem)
}

fn apply_update_resume(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    if pc == 0x2437c1 {
        let applied = test8(cpu, cpu.eax as u8);
        write8(mem, cpu.esp.wrapping_add(0xb), applied.into())?;
        return apply_sides(cpu, mem);
    }
    cpu.eax = mem.u32(CTF)?;
    apply_ctf(cpu, mem)
}

/// Copies nine words from the update, through the two registers in turn.
fn apply_words(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    from: u32,
    to: u32,
    dx_first: bool,
) -> Result<(), GuestFault> {
    for n in 0..9 {
        let word = read16(mem, cpu.esi.wrapping_add(from + n * 2))?;
        let register = if (n % 2 == 0) == dx_first {
            &mut cpu.edx
        } else {
            &mut cpu.ecx
        };
        set_low16(register, word);
        write16(mem, cpu.eax.wrapping_add(to + n * 2), word)?;
    }
    Ok(())
}

fn apply_ctf(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    logic(cpu, sext8(cpu.ebx as u8));
    if cpu.ebx & 0x80 != 0 {
        apply_words(cpu, mem, 0x2c, 0x114, false)?;
    }
    let high = (cpu.ebx >> 8) as u8;
    if test8(cpu, high & 1) {
        apply_words(cpu, mem, 0x3e, 0x1a0, true)?;
    }
    if test8(cpu, high & 2) {
        for n in 0..9 {
            let byte = read8(mem, cpu.esi.wrapping_add(0x50 + n))?;
            let register = if n % 2 == 0 {
                &mut cpu.ecx
            } else {
                &mut cpu.edx
            };
            set_low8(register, byte);
            write8(mem, cpu.eax.wrapping_add(0x170 + n), byte)?;
        }
    }
    if test8(cpu, high & 4) {
        apply_carriers(cpu, mem)?;
    }
    let answer = read8(mem, cpu.esp.wrapping_add(0xb))?;
    set_low8(&mut cpu.eax, answer);
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

/// The handle of the player at `index`, or -1, with ESI its datum.
fn player_handle(
    cpu: &mut CpuAbi,
    mem: &Guest,
    index: u32,
    dst: fn(&mut CpuAbi) -> &mut u32,
) -> Result<(), GuestFault> {
    cpu.esi = logic(cpu, 0);
    if !is(cpu, index, u32::MAX) {
        logic(cpu, index);
        if index as i32 >= 0 {
            let count = mem.u32(cpu.edx.wrapping_add(0x38))?;
            if below(cpu, index, count) {
                let size = mem.u32(cpu.edx.wrapping_add(0x24))?;
                let datum = imul(cpu, size, index);
                *dst(cpu) = datum;
                let data = mem.u32(cpu.edx.wrapping_add(0x44))?;
                let datum = add(cpu, datum, data);
                *dst(cpu) = datum;
                let salt = read16(mem, datum)?;
                if !is16(cpu, salt, 0) {
                    cpu.esi = datum;
                }
            }
        }
    }
    let mut handle = logic(cpu, u32::MAX);
    *dst(cpu) = handle;
    logic(cpu, cpu.esi);
    if cpu.esi != 0 {
        handle = logic(cpu, u32::MAX);
        if !is(cpu, index, u32::MAX) {
            let size = mem.u32(cpu.edx.wrapping_add(0x24))?;
            *dst(cpu) = size;
            cpu.esi = mem.u32(cpu.edx.wrapping_add(0x44))?;
            let offset = imul(cpu, size, index);
            *dst(cpu) = offset;
            let salt = sext16(read16(mem, offset.wrapping_add(cpu.esi))?);
            handle = shl(cpu, salt, 16);
            handle = logic(cpu, handle | index);
        }
    }
    *dst(cpu) = handle;
    Ok(())
}

fn apply_carriers(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.edx = mem.u32(PLAYERS)?;
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.edi)?;
    cpu.ebx = cpu.eax.wrapping_add(0x180);
    cpu.edi = cpu.esi.wrapping_add(0x60);
    cpu.ebp = 3;
    while cpu.ebp != 0 {
        cpu.ecx = mem.u32(cpu.edi.wrapping_sub(4))?;
        player_handle(cpu, mem, cpu.ecx, |c| &mut c.eax)?;
        mem.set_u32(cpu.ebx.wrapping_sub(4), cpu.eax)?;
        for offset in [0, 4] {
            cpu.eax = mem.u32(cpu.edi.wrapping_add(offset))?;
            player_handle(cpu, mem, cpu.eax, |c| &mut c.ecx)?;
            mem.set_u32(cpu.ebx.wrapping_add(offset), cpu.ecx)?;
        }
        cpu.edi = add(cpu, cpu.edi, 0xc);
        cpu.ebx = add(cpu, cpu.ebx, 0xc);
        cpu.ebp = dec(cpu, cpu.ebp);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    Ok(())
}

// Colours.

/// ESI the colour for the drawn user: brighter for a team-blind one.
fn user_color(
    cpu: &mut CpuAbi,
    mem: &Guest,
    users: u32,
    pool: u32,
    through_ebx: bool,
) -> Result<(), GuestFault> {
    cpu.edx = mem.u32(RENDERING_USER)?;
    let none = is(cpu, cpu.edx, u32::MAX);
    cpu.esi = 0x46_8c84;
    if none {
        return Ok(());
    }
    cpu.edx = mem.u32(
        users
            .wrapping_add(cpu.edx.wrapping_mul(4))
            .wrapping_add(0xc),
    )?;
    if is(cpu, cpu.edx, u32::MAX) {
        return Ok(());
    }
    let data = mem.u32(pool.wrapping_add(0x44))?;
    if through_ebx {
        cpu.ebx = data;
    } else {
        cpu.eax = data;
    }
    cpu.edx = logic(cpu, cpu.edx & 0xffff);
    cpu.edx = imul(cpu, cpu.edx, PLAYER_SIZE);
    cpu.edx = add(cpu, cpu.edx, data);
    let kind = read8(mem, cpu.edx.wrapping_add(0x88))?;
    set_low8(&mut cpu.edx, kind);
    if is8(cpu, kind, 1) || is8(cpu, kind, 3) {
        cpu.esi = 0x46_8c94;
    }
    Ok(())
}

fn goal_nav_point(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.xmm[0] = [0; 16];
    let one = mem.u32(0x45_dc68)?;
    cpu.xmm[1] = u128::from(one).to_le_bytes();
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = mem.u32(USERS)?;
    push(cpu, mem, cpu.esi)?;
    let nav = cpu.ecx;
    write8(mem, nav, 1)?;
    write8(mem, nav.wrapping_add(1), 0)?;
    mem.set_u32(nav.wrapping_add(4), 1)?;
    cpu.esi = mem.u32(cpu.edx)?;
    cpu.eax = nav.wrapping_add(8);
    mem.set_u32(cpu.eax, cpu.esi)?;
    cpu.esi = mem.u32(cpu.edx.wrapping_add(4))?;
    mem.set_u32(cpu.eax.wrapping_add(4), cpu.esi)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(8))?;
    mem.set_u32(cpu.eax.wrapping_add(8), cpu.edx)?;
    mem.set_u32(nav.wrapping_add(0x14), 0)?;
    mem.set_u32(nav.wrapping_add(0x18), one)?;
    mem.set_u32(nav.wrapping_add(0x1c), 0)?;
    mem.set_u32(nav.wrapping_add(0x20), u32::MAX)?;
    cpu.edx = mem.u32(RENDERING_USER)?;
    sub_flags(cpu, cpu.edx, u32::MAX, 32);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(PLAYERS)?;
    let mut alpha = 0;
    for (n, offset) in [0x24, 0x30, 0x4c, 0x58].into_iter().enumerate() {
        user_color(cpu, mem, cpu.ebx, cpu.edi, n == 3)?;
        cpu.edx = mem.u32(cpu.esi)?;
        if n == 1 {
            alpha = mem.u32(0x45_dbc0)?;
            cpu.xmm[0] = u128::from(alpha).to_le_bytes();
        }
        cpu.eax = nav.wrapping_add(offset);
        mem.set_u32(cpu.eax, cpu.edx)?;
        cpu.edx = mem.u32(cpu.esi.wrapping_add(4))?;
        mem.set_u32(cpu.eax.wrapping_add(4), cpu.edx)?;
        cpu.edx = mem.u32(cpu.esi.wrapping_add(8))?;
        if n == 3 {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
        }
        mem.set_u32(cpu.eax.wrapping_add(8), cpu.edx)?;
        if n == 1 {
            mem.set_u32(nav.wrapping_add(0x3c), alpha)?;
            mem.set_u32(nav.wrapping_add(0x40), alpha)?;
            mem.set_u32(nav.wrapping_add(0x44), 1)?;
        }
    }
    mem.set_u32(nav.wrapping_add(0x48), 0)?;
    mem.set_u32(nav.wrapping_add(0x64), alpha)?;
    mem.set_u32(nav.wrapping_add(0x68), u32::MAX)?;
    set_low8(&mut cpu.eax, 1);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn ball_color(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esp = sub(cpu, cpu.esp, 0x10);
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = cpu.eax;
    mem.call(cpu, MULTIPLAYER_WEAPON, 0x2bc5cb)
}

/// `pop ebx; add esp, 0x10; ret`.
fn color_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem, 0x10, 0)
}

fn ball_color_resume(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    if pc == 0x2bc647 {
        cpu.ecx = mem.u32(cpu.eax)?;
        mem.set_u32(cpu.esi, cpu.ecx)?;
        cpu.edx = mem.u32(cpu.eax.wrapping_add(4))?;
        mem.set_u32(cpu.esi.wrapping_add(4), cpu.edx)?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
        mem.set_u32(cpu.esi.wrapping_add(8), cpu.eax)?;
        return color_done(cpu, mem);
    }
    logic(cpu, cpu.eax);
    if cpu.eax == 0 {
        cpu.ecx = mem.u32(0x46_8714)?;
        cpu.edx = mem.u32(cpu.ecx)?;
        mem.set_u32(cpu.esi, cpu.edx)?;
        cpu.eax = mem.u32(cpu.ecx.wrapping_add(4))?;
        mem.set_u32(cpu.esi.wrapping_add(4), cpu.eax)?;
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
        mem.set_u32(cpu.esi.wrapping_add(8), cpu.ecx)?;
        return color_done(cpu, mem);
    }
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0xc))?;
    if is(cpu, cpu.eax, u32::MAX) {
        cpu.eax = mem.u32(0x46_8714)?;
        cpu.ecx = mem.u32(cpu.eax)?;
        mem.set_u32(cpu.esi, cpu.ecx)?;
        cpu.edx = mem.u32(cpu.eax.wrapping_add(4))?;
        mem.set_u32(cpu.esi.wrapping_add(4), cpu.edx)?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
        mem.set_u32(cpu.esi.wrapping_add(8), cpu.eax)?;
        return color_done(cpu, mem);
    }
    cpu.ecx = mem.u32(ENGINE)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0xc14))?;
    cpu.ecx = mem.u32(cpu.edx.wrapping_mul(4).wrapping_add(ENGINES))?;
    logic(cpu, cpu.ecx);
    if cpu.ecx != 0 {
        cpu.ecx = mem.u32(OPTIONS)?;
        let team_colors = read8(mem, cpu.ecx.wrapping_add(0x184))? & 1;
        logic(cpu, team_colors.into());
        set_low8(&mut cpu.edx, team_colors);
        write8(mem, cpu.esp.wrapping_add(7), team_colors)?;
        if team_colors != 0 {
            cpu.ecx = mem.u32(PLAYERS)?;
            cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
            cpu.eax = logic(cpu, cpu.eax & 0xffff);
            cpu.eax = imul(cpu, cpu.eax, PLAYER_SIZE);
            let team = cpu.eax.wrapping_add(cpu.edx).wrapping_add(0xc0);
            cpu.eax = sext8(read8(mem, team)?);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = cpu.esp.wrapping_add(0xc);
            return mem.call(cpu, TEAM_COLOR, 0x2bc647);
        }
    }
    cpu.eax = mem.u32(RENDERING_USER)?;
    let none = is(cpu, cpu.eax, u32::MAX);
    cpu.ecx = 0x46_8c84;
    if !none {
        cpu.edx = mem.u32(USERS)?;
        cpu.eax = mem.u32(
            cpu.edx
                .wrapping_add(cpu.eax.wrapping_mul(4))
                .wrapping_add(0xc),
        )?;
        if !is(cpu, cpu.eax, u32::MAX) {
            cpu.edx = mem.u32(PLAYERS)?;
            cpu.ebx = mem.u32(cpu.edx.wrapping_add(0x44))?;
            cpu.eax = logic(cpu, cpu.eax & 0xffff);
            cpu.eax = imul(cpu, cpu.eax, PLAYER_SIZE);
            cpu.eax = add(cpu, cpu.eax, cpu.ebx);
            let kind = read8(mem, cpu.eax.wrapping_add(0x88))?;
            set_low8(&mut cpu.eax, kind);
            if is8(cpu, kind, 1) || is8(cpu, kind, 3) {
                cpu.ecx = 0x46_8c94;
            }
        }
    }
    cpu.eax = mem.u32(cpu.ecx)?;
    mem.set_u32(cpu.esi, cpu.eax)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(4))?;
    mem.set_u32(cpu.esi.wrapping_add(4), cpu.edx)?;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(8))?;
    mem.set_u32(cpu.esi.wrapping_add(8), cpu.eax)?;
    color_done(cpu, mem)
}

// Nav points.

/// The player of local user `user`.
fn user_player(mem: &Guest, users: u32, user: u32) -> Result<u32, GuestFault> {
    mem.u32(users.wrapping_add(user.wrapping_mul(4)).wrapping_add(0xc))
}

/// Calls the engine's `+0x6c` with the two teams, keeping its table in ESI
/// (pushing EDX first) or in EBP (EAX first). `None` where there is no engine.
fn ally_check(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    through_esi: bool,
    resume: u32,
) -> Result<Option<TransferAbi>, GuestFault> {
    logic(cpu, cpu.ecx);
    if cpu.ecx == 0 {
        return Ok(None);
    }
    let engine = mem.u32(cpu.ecx)?;
    let (first, second) = if through_esi {
        cpu.esi = engine;
        (cpu.edx, cpu.eax)
    } else {
        cpu.ebp = engine;
        (cpu.eax, cpu.edx)
    };
    push(cpu, mem, first)?;
    push(cpu, mem, second)?;
    let target = mem.u32(engine.wrapping_add(0x6c))?;
    mem.call(cpu, target, resume).map(Some)
}

/// ECX the running engine.
fn current_engine(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.ecx = mem.u32(ENGINE)?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0xc14))?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_mul(4).wrapping_add(ENGINES))?;
    Ok(())
}

fn team_of(mem: &Guest, player: u32) -> Result<u16, GuestFault> {
    Ok(sext8(read8(mem, player.wrapping_add(0xc0))?) as u16)
}

fn juggernaut_nav_points(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = stack(cpu, mem, 4)?;
    cpu.edx = logic(cpu, u32::MAX);
    cpu.esp = sub(cpu, cpu.esp, 0xa0);
    if is(cpu, cpu.eax, cpu.edx) {
        return leave(cpu, mem, 0xa0, 4);
    }
    cpu.ecx = mem.u32(USERS)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = user_player(mem, cpu.ecx, cpu.eax)?;
    if is(cpu, cpu.ebx, cpu.edx) {
        return juggernaut_done(cpu, mem, 0);
    }
    cpu.ecx = cpu.ebx;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(JUGGERNAUTS)?;
    cpu.esi = read16(mem, cpu.esi)?.into();
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
    cpu.eax = 1;
    cpu.eax = shl(cpu, cpu.eax, cpu.ecx);
    logic(cpu, cpu.esi & cpu.eax);
    if cpu.esi & cpu.eax != 0 {
        return juggernaut_done(cpu, mem, 1);
    }
    cpu.eax = mem.u32(PLAYERS)?;
    cpu.ecx = imul(cpu, cpu.ecx, PLAYER_SIZE);
    let data = mem.u32(cpu.eax.wrapping_add(0x44))?;
    cpu.ecx = add(cpu, cpu.ecx, data);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.ecx;
    let unit = mem.u32(cpu.edi.wrapping_add(0x2c))?;
    if is(cpu, unit, cpu.edx) {
        return juggernaut_done(cpu, mem, 2);
    }
    cpu.esi = cpu.esp.wrapping_add(0xc);
    set_stack(cpu, mem, 0x10, cpu.eax)?;
    set_stack(cpu, mem, 0x18, cpu.edx)?;
    set_stack(cpu, mem, 0x14, cpu.edx)?;
    mem.call(cpu, NEXT_PLAYER, 0x1927f8)
}

/// Pops the `saved` registers pushed after EBX, then EBX.
fn juggernaut_done(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    saved: u32,
) -> Result<TransferAbi, GuestFault> {
    if saved > 1 {
        cpu.edi = pop(cpu, mem)?;
    }
    if saved > 0 {
        cpu.esi = pop(cpu, mem)?;
    }
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem, 0xa0, 4)
}

fn juggernaut_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esi = stack(cpu, mem, 0x18)?;
    if is(cpu, cpu.esi, cpu.ebx) {
        return juggernaut_next(cpu, mem);
    }
    cpu.ecx = stack(cpu, mem, 0x10)?;
    let other = team_of(mem, cpu.ecx)?;
    set_low16(&mut cpu.edx, other);
    current_engine(cpu, mem)?;
    let own = team_of(mem, cpu.edi)?;
    set_low16(&mut cpu.eax, own);
    match ally_check(cpu, mem, false, 0x19283a)? {
        Some(transfer) => Ok(transfer),
        None => juggernaut_locate(cpu, mem),
    }
}

fn juggernaut_locate(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.esi)?;
    cpu.eax = cpu.esp.wrapping_add(0x24);
    mem.call(cpu, PLAYER_NAV_POINT, 0x192848)
}

fn juggernaut_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esi = cpu.esp.wrapping_add(0x10);
    mem.call(cpu, NEXT_PLAYER, 0x19285f)
}

fn juggernaut_nav_resume(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x1927f8 => {
            if !test8(cpu, cpu.eax as u8) {
                return juggernaut_done(cpu, mem, 2);
            }
            push(cpu, mem, cpu.ebp)?;
            juggernaut_player(cpu, mem)
        }
        0x19283a => {
            if test8(cpu, cpu.eax as u8) {
                return juggernaut_next(cpu, mem);
            }
            juggernaut_locate(cpu, mem)
        }
        0x192848 => {
            if !test8(cpu, cpu.eax as u8) {
                return juggernaut_next(cpu, mem);
            }
            cpu.edx = cpu.esp.wrapping_add(0x20);
            push(cpu, mem, cpu.edx)?;
            mem.call(cpu, ADD_NAV_POINT, 0x192856)
        }
        0x192856 => juggernaut_next(cpu, mem),
        _ => {
            if test8(cpu, cpu.eax as u8) {
                return juggernaut_player(cpu, mem);
            }
            cpu.ebp = pop(cpu, mem)?;
            juggernaut_done(cpu, mem, 2)
        }
    }
}

fn king_nav_points(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esp = sub(cpu, cpu.esp, 0xa0);
    for word in [cpu.ebx, cpu.esi, cpu.edi] {
        push(cpu, mem, word)?;
    }
    cpu.edi = stack(cpu, mem, 0xb0)?;
    cpu.esi = logic(cpu, u32::MAX);
    let none = is(cpu, cpu.edi, cpu.esi);
    cpu.ebx = cpu.esi;
    if !none {
        cpu.eax = mem.u32(USERS)?;
        cpu.ebx = user_player(mem, cpu.eax, cpu.edi)?;
    }
    cpu.ecx = mem.u32(KING)?;
    push(cpu, mem, cpu.ecx)?;
    mem.call(cpu, HILL_NAV_POINTS, 0x2bd84e)
}

fn king_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem, 0xa0, 4)
}

fn king_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esi = stack(cpu, mem, 0x18)?;
    if is(cpu, cpu.esi, cpu.ebx) {
        return king_next(cpu, mem);
    }
    current_engine(cpu, mem)?;
    cpu.edx = stack(cpu, mem, 0x10)?;
    let own = team_of(mem, cpu.edi)?;
    set_low16(&mut cpu.eax, own);
    let other = team_of(mem, cpu.edx)?;
    set_low16(&mut cpu.edx, other);
    match ally_check(cpu, mem, false, 0x2bd8ce)? {
        Some(transfer) => Ok(transfer),
        None => king_locate(cpu, mem),
    }
}

fn king_locate(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.esi)?;
    cpu.eax = cpu.esp.wrapping_add(0x24);
    mem.call(cpu, PLAYER_NAV_POINT, 0x2bd8dc)
}

fn king_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esi = cpu.esp.wrapping_add(0x10);
    mem.call(cpu, NEXT_PLAYER, 0x2bd8f3)
}

fn king_nav_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x2bd84e => {
            if is(cpu, cpu.ebx, cpu.esi) {
                return king_done(cpu, mem);
            }
            cpu.eax = mem.u32(PLAYERS)?;
            cpu.edx = mem.u32(cpu.eax.wrapping_add(0x44))?;
            cpu.edi = cpu.ebx;
            cpu.edi = logic(cpu, cpu.edi & 0xffff);
            cpu.edi = imul(cpu, cpu.edi, PLAYER_SIZE);
            cpu.ecx = mem.u32(cpu.edi.wrapping_add(cpu.edx).wrapping_add(0x2c))?;
            cpu.edi = add(cpu, cpu.edi, cpu.edx);
            if is(cpu, cpu.ecx, cpu.esi) {
                return king_done(cpu, mem);
            }
            set_stack(cpu, mem, 0x18, cpu.esi)?;
            set_stack(cpu, mem, 0x14, cpu.esi)?;
            cpu.esi = cpu.esp.wrapping_add(0xc);
            set_stack(cpu, mem, 0x10, cpu.eax)?;
            mem.call(cpu, NEXT_PLAYER, 0x2bd88f)
        }
        0x2bd88f => {
            if !test8(cpu, cpu.eax as u8) {
                return king_done(cpu, mem);
            }
            push(cpu, mem, cpu.ebp)?;
            king_player(cpu, mem)
        }
        0x2bd8ce => {
            if test8(cpu, cpu.eax as u8) {
                return king_next(cpu, mem);
            }
            king_locate(cpu, mem)
        }
        0x2bd8dc => {
            if !test8(cpu, cpu.eax as u8) {
                return king_next(cpu, mem);
            }
            cpu.edx = cpu.esp.wrapping_add(0x20);
            push(cpu, mem, cpu.edx)?;
            mem.call(cpu, ADD_NAV_POINT, 0x2bd8ea)
        }
        0x2bd8ea => king_next(cpu, mem),
        _ => {
            if test8(cpu, cpu.eax as u8) {
                return king_player(cpu, mem);
            }
            cpu.ebp = pop(cpu, mem)?;
            king_done(cpu, mem)
        }
    }
}

fn ball_nav_points(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esp = sub(cpu, cpu.esp, 0xbc);
    cpu.eax = stack(cpu, mem, 0xc0)?;
    for word in [cpu.ebx, cpu.ebp, cpu.esi] {
        push(cpu, mem, word)?;
    }
    cpu.edx = logic(cpu, u32::MAX);
    let none = is(cpu, cpu.eax, cpu.edx);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.edx;
    set_stack(cpu, mem, 0x10, cpu.edi)?;
    if !none {
        cpu.ecx = mem.u32(USERS)?;
        cpu.eax = user_player(mem, cpu.ecx, cpu.eax)?;
        set_stack(cpu, mem, 0x10, cpu.eax)?;
        cpu.edi = cpu.eax;
    }
    cpu.ecx = mem.u32(PLAYERS)?;
    cpu.ebx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.ecx = mem.u32(OPTIONS)?;
    cpu.eax = sext16(read16(mem, cpu.ecx.wrapping_add(0x236))?);
    cpu.ebp = cpu.edi;
    cpu.ebp = logic(cpu, cpu.ebp & 0xffff);
    cpu.ebp = imul(cpu, cpu.ebp, PLAYER_SIZE);
    set_stack(cpu, mem, 0x18, cpu.eax)?;
    cpu.eax = sext16(read16(mem, cpu.ecx.wrapping_add(0x230))?);
    cpu.ebp = add(cpu, cpu.ebp, cpu.ebx);
    cpu.ebx = logic(cpu, 0);
    logic(cpu, cpu.eax);
    set_stack(cpu, mem, 0x1c, cpu.eax)?;
    if cpu.eax as i32 > 0 {
        return mem.call(cpu, MULTIPLAYER_WEAPON, 0x2bc755);
    }
    player_points(cpu, mem)
}

fn next_ball(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = stack(cpu, mem, 0x1c)?;
    cpu.ebx = inc(cpu, cpu.ebx);
    if below(cpu, cpu.ebx, cpu.eax) {
        return mem.call(cpu, MULTIPLAYER_WEAPON, 0x2bc755);
    }
    cpu.ecx = mem.u32(OPTIONS)?;
    cpu.edi = stack(cpu, mem, 0x10)?;
    cpu.edx = logic(cpu, u32::MAX);
    player_points(cpu, mem)
}

/// The nav points of the other players, for an engine that shows them.
fn player_points(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if is(cpu, cpu.edi, cpu.edx) {
        return ball_done(cpu, mem);
    }
    cpu.eax = mem.u32(ENGINE)?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0xc14))?;
    cpu.esi = mem.u32(cpu.eax.wrapping_mul(4).wrapping_add(ENGINES))?;
    logic(cpu, cpu.esi);
    if cpu.esi == 0 {
        return ball_done(cpu, mem);
    }
    let shown = read8(mem, cpu.ecx.wrapping_add(0x184))? & 1;
    logic(cpu, shown.into());
    set_low8(&mut cpu.ecx, shown);
    write8(mem, cpu.esp.wrapping_add(0x17), shown)?;
    if shown == 0 {
        return ball_done(cpu, mem);
    }
    let unit = mem.u32(cpu.ebp.wrapping_add(0x2c))?;
    if is(cpu, unit, cpu.edx) {
        return ball_done(cpu, mem);
    }
    cpu.eax = mem.u32(PLAYERS)?;
    cpu.esi = cpu.esp.wrapping_add(0x20);
    set_stack(cpu, mem, 0x24, cpu.eax)?;
    set_stack(cpu, mem, 0x2c, cpu.edx)?;
    set_stack(cpu, mem, 0x28, cpu.edx)?;
    mem.call(cpu, NEXT_PLAYER, 0x2bc85b)
}

fn ball_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem, 0xbc, 4)
}

fn ball_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esi = stack(cpu, mem, 0x28)?;
    if is(cpu, cpu.esi, cpu.edi) {
        return ball_next_player(cpu, mem);
    }
    cpu.ecx = stack(cpu, mem, 0x20)?;
    let other = team_of(mem, cpu.ecx)?;
    set_low16(&mut cpu.edx, other);
    current_engine(cpu, mem)?;
    logic(cpu, cpu.ecx);
    let own = team_of(mem, cpu.ebp)?;
    set_low16(&mut cpu.eax, own);
    if cpu.ecx != 0 {
        cpu.ebx = mem.u32(cpu.ecx)?;
        push(cpu, mem, cpu.eax)?;
        push(cpu, mem, cpu.edx)?;
        let target = mem.u32(cpu.ebx.wrapping_add(0x6c))?;
        return mem.call(cpu, target, 0x2bc8a1);
    }
    ball_locate(cpu, mem)
}

fn ball_locate(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.esi)?;
    cpu.eax = cpu.esp.wrapping_add(0x40);
    mem.call(cpu, PLAYER_NAV_POINT, 0x2bc8af)
}

fn ball_add_point(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = cpu.esp.wrapping_add(0x3c);
    push(cpu, mem, cpu.eax)?;
    mem.call(cpu, ADD_NAV_POINT, 0x2bc901)
}

fn ball_next_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esi = cpu.esp.wrapping_add(0x20);
    mem.call(cpu, NEXT_PLAYER, 0x2bc90a)
}

fn ball_nav_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x2bc755 => {
            cpu.edi = cpu.eax;
            cpu.esi = cpu.esp.wrapping_add(0x30);
            cpu.eax = cpu.ebx;
            mem.call(cpu, BALL_COLOR, 0x2bc762)
        }
        0x2bc762 => {
            logic(cpu, cpu.edi);
            if cpu.edi == 0 {
                return next_ball(cpu, mem);
            }
            cpu.eax = stack(cpu, mem, 0x18)?;
            cpu.eax = sub(cpu, cpu.eax, 0);
            if cpu.eax != 0 {
                cpu.eax = dec(cpu, cpu.eax);
                if cpu.eax != 0 {
                    return next_ball(cpu, mem);
                }
                let carrier = mem.u32(cpu.edi.wrapping_add(0xc))?;
                if !is(cpu, carrier, u32::MAX) {
                    return next_ball(cpu, mem);
                }
                return ball_point(cpu, mem);
            }
            cpu.eax = mem.u32(cpu.edi.wrapping_add(0xc))?;
            if is(cpu, cpu.eax, u32::MAX) {
                return ball_point(cpu, mem);
            }
            cpu.ecx = mem.u32(PLAYERS)?;
            cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
            let own = team_of(mem, cpu.ebp)?;
            set_low16(&mut cpu.edx, own);
            cpu.eax = logic(cpu, cpu.eax & 0xffff);
            cpu.eax = imul(cpu, cpu.eax, PLAYER_SIZE);
            let other = team_of(mem, cpu.eax.wrapping_add(cpu.ecx))?;
            set_low16(&mut cpu.eax, other);
            current_engine(cpu, mem)?;
            match ally_check(cpu, mem, true, 0x2bc7c9)? {
                Some(transfer) => Ok(transfer),
                None => next_ball(cpu, mem),
            }
        }
        0x2bc7c9 => {
            if test8(cpu, cpu.eax as u8) {
                return ball_point(cpu, mem);
            }
            next_ball(cpu, mem)
        }
        0x2bc7dd => {
            if !test8(cpu, cpu.eax as u8) {
                return next_ball(cpu, mem);
            }
            cpu.eax = cpu.esi;
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, ADD_NAV_POINT, 0x2bc7e9)
        }
        0x2bc7e9 => next_ball(cpu, mem),
        0x2bc85b => {
            if !test8(cpu, cpu.eax as u8) {
                return ball_done(cpu, mem);
            }
            ball_player(cpu, mem)
        }
        0x2bc8a1 => {
            if test8(cpu, cpu.eax as u8) {
                return ball_next_player(cpu, mem);
            }
            ball_locate(cpu, mem)
        }
        0x2bc8af => {
            if !test8(cpu, cpu.eax as u8) {
                return ball_next_player(cpu, mem);
            }
            push(cpu, mem, 2)?;
            cpu.eax = cpu.esi;
            mem.call(cpu, CARRIED_WEAPON, 0x2bc8bc)
        }
        0x2bc8bc => {
            if is(cpu, cpu.eax, u32::MAX) {
                return ball_add_point(cpu, mem);
            }
            let kind = stack(cpu, mem, 0x18)?;
            if is(cpu, kind, 3) {
                return ball_add_point(cpu, mem);
            }
            cpu.eax = logic(cpu, cpu.eax & 0xffff);
            cpu.edx = cpu.eax.wrapping_add(cpu.eax * 2);
            cpu.eax = mem.u32(OBJECTS)?;
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x44))?;
            cpu.edx = mem.u32(cpu.ecx.wrapping_add(cpu.edx * 4).wrapping_add(8))?;
            cpu.eax = sext16(read16(mem, cpu.edx.wrapping_add(0x17e))?);
            cpu.esi = cpu.esp.wrapping_add(0x30);
            mem.call(cpu, BALL_COLOR, 0x2bc8ec)
        }
        0x2bc8ec => {
            cpu.ecx = cpu.esi;
            cpu.eax = cpu.esp.wrapping_add(0x3c);
            mem.call(cpu, ADD_BALL_POINT, 0x2bc8f7)
        }
        0x2bc8f7 => ball_add_point(cpu, mem),
        0x2bc901 => ball_next_player(cpu, mem),
        _ => {
            if test8(cpu, cpu.eax as u8) {
                return ball_player(cpu, mem);
            }
            ball_done(cpu, mem)
        }
    }
}

/// The ball's nav point, built from its weapon's object.
fn ball_point(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edx = mem.u32(cpu.edi)?;
    push(cpu, mem, cpu.edx)?;
    cpu.edi = cpu.esp.wrapping_add(0x34);
    cpu.esi = cpu.esp.wrapping_add(0x40);
    mem.call(cpu, BALL_NAV_POINT, 0x2bc7dd)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    BODIES.iter().map(|body| body.entry)
}

/// The retail callees the bodies keep. The engines' virtuals are called
/// through their tables.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [
        FIND_NETPOINT,
        ARMING_ZONE,
        NETPOINT_OF_TEAM,
        QUEUE_ENTITY,
        CREATE_FLAG_AT,
        REGISTER_WEAPON,
        FLAG_EXISTS,
        UNREGISTER_WEAPON,
        DELETE_OBJECT,
        PLAYER_STATISTIC,
        TEAM_STATISTIC,
        DIRTY_STATE,
        EVENT_INITIALIZE,
        EVENT_PLAYER,
        EVENT_POST,
        GAME_RUNNING,
        MULTIPLAYER_WEAPON,
        FLAG_RESET,
        FLAG_FAILURE,
        TEAM_COLOR,
        HILL_NAV_POINTS,
        NEXT_PLAYER,
        PLAYER_NAV_POINT,
        ADD_NAV_POINT,
        CARRIED_WEAPON,
        BALL_NAV_POINT,
        ADD_BALL_POINT,
        SWITCH_SIDES,
        TEAM_IN_GAME,
        DRAW_DISC,
    ]
    .into_iter()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let body = BODIES
            .iter()
            .find(|b| b.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown multiplayer scoring body at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && body
                    .resume
                    .is_none_or(|(sites, _)| sites.iter().all(|&pc| !dispatch.resume_claimed(pc))),
            "duplicate multiplayer scoring body or resume at {entry:#x}"
        );
        ensure!(
            hash(x.bytes_at(entry, body.len as usize)?) == body.hash,
            "unexpected multiplayer scoring body at {entry:#x}"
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
