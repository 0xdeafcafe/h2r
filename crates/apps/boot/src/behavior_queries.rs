//! Small AI behaviour slot methods: a descriptor calls one through a
//! pointer to answer a desire, pick the next behaviour or touch a field of
//! the actor or the request. Each leaves retail's scratch registers and
//! flags. See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::fnv64 as fnv1a;
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:behavior_query";
pub(crate) const NAME: &str = "Behaviour query";

// Globals, each a pointer unless it says otherwise.
/// The actor pool; its records are at `+0x44`, `ACTOR_STRIDE` apart.
const ACTORS: u32 = 0x4f_55f0;
const ACTOR_STRIDE: u32 = 0x888;
const PROPS: u32 = 0x50_2418;
const PROP_STRIDE: u32 = 0x3c;
const JOINTS: u32 = 0x50_2424;
const JOINT_STRIDE: u32 = 0xbc;
const GAME_TIME: u32 = 0x51_0c54;
/// Two answer words of the "next behaviour" slots.
const NEXT_DONE: u32 = 0x46_fbe4;
const NEXT_STAY: u32 = 0x46_fbe8;
const FLEE_OUT: u32 = 0x46_efa0;
const COWER_OUT: u32 = 0x46_efa4;
/// The word both outputs take.
const OUT_VALUE: u32 = 0x46_f348;

/// The body of one method: what it pops on return.
type Body = fn(&mut CpuAbi, &mut Guest) -> Result<u32, GuestFault>;

fn arg(cpu: &CpuAbi, mem: &Guest, n: u32) -> Result<u32, GuestFault> {
    mem.u32(cpu.esp.wrapping_add(4 * n))
}

fn u16_at(mem: &Guest, at: u32) -> Result<u16, GuestFault> {
    mem.read(at).map(u16::from_le_bytes)
}

fn set_u16(mem: &mut Guest, at: u32, value: u16) -> Result<(), GuestFault> {
    mem.write(at, value.to_le_bytes())
}

fn set_low8(reg: &mut u32, value: u8) {
    *reg = *reg & !0xff | u32::from(value);
}

fn set_low16(reg: &mut u32, value: u16) {
    *reg = *reg & !0xffff | u32::from(value);
}

/// The word a `push` leaves below ESP; the matching `pop` restores the
/// register, so only the memory shows.
fn spill(cpu: &CpuAbi, mem: &mut Guest, value: u32) -> Result<(), GuestFault> {
    mem.set_u32(cpu.esp.wrapping_sub(4), value)
}

/// `test`, `xor` or `and` on a `width`-bit result.
fn logic(cpu: &mut CpuAbi, value: u32, width: u32) {
    logic_flags(cpu, value);
    cpu.eflags |= (value >> (width - 1) & 1) << 7;
}

/// `dec` on a `width`-bit operand: SUB 1 that keeps CF.
fn dec(cpu: &mut CpuAbi, value: u32, width: u32) -> u32 {
    let carry = cpu.eflags & 1;
    let defined = cpu.eflags_defined & 1;
    sub_flags(cpu, value, 1, width);
    cpu.eflags = cpu.eflags & !1 | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | defined;
    value.wrapping_sub(1)
}

/// `inc` on a word: CF is kept.
fn inc16(cpu: &mut CpuAbi, value: u16) -> u16 {
    let result = value.wrapping_add(1);
    let flags = u32::from((result as u8).count_ones() % 2 == 0) << 2
        | u32::from((value ^ 1 ^ result) & 0x10)
        | u32::from(result == 0) << 6
        | u32::from(result >> 15) << 7
        | u32::from(result == 0x8000) << 11;
    cpu.eflags = cpu.eflags & !0x8d4 | flags;
    cpu.eflags_defined |= 0x8d4;
    result
}

/// `and reg, 0xffff; imul reg, stride`. The product of a 16-bit index and
/// these strides always fits, so CF and OF are clear; the rest are undefined.
fn scaled(cpu: &mut CpuAbi, handle: u32, stride: u32) -> u32 {
    cpu.eflags &= !0x8d5;
    cpu.eflags_defined = cpu.eflags_defined & !0x8d5 | 0x801;
    (handle & 0xffff) * stride
}

/// The actor of the first argument, addressed through EAX (ECX the pool,
/// EDX its records).
fn actor_in_eax(cpu: &mut CpuAbi, mem: &Guest) -> Result<u32, GuestFault> {
    let handle = arg(cpu, mem, 1)?;
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.eax = scaled(cpu, handle, ACTOR_STRIDE);
    Ok(cpu.eax.wrapping_add(cpu.edx))
}

/// The same through ECX (EDX the pool, then its records).
fn actor_in_ecx(cpu: &mut CpuAbi, mem: &Guest) -> Result<u32, GuestFault> {
    let handle = arg(cpu, mem, 1)?;
    cpu.edx = mem.u32(ACTORS)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.ecx = scaled(cpu, handle, ACTOR_STRIDE);
    Ok(cpu.ecx.wrapping_add(cpu.edx))
}

/// The same with the actor's address left in ECX (EAX the pool, EDX its
/// records).
fn actor_address_in_ecx(cpu: &mut CpuAbi, mem: &Guest) -> Result<u32, GuestFault> {
    let handle = arg(cpu, mem, 1)?;
    cpu.eax = mem.u32(ACTORS)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0x44))?;
    cpu.ecx = scaled(cpu, handle, ACTOR_STRIDE);
    add_flags(cpu, cpu.ecx, cpu.edx);
    cpu.ecx = cpu.ecx.wrapping_add(cpu.edx);
    Ok(cpu.ecx)
}

/// Load the joint index of the request at EAX, then the joint pool (ECX)
/// and its records (EDX).
fn request_joint(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x10))?;
    cpu.ecx = mem.u32(JOINTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    Ok(())
}

fn set_update_level<const LEVEL: u16>(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<u32, GuestFault> {
    let actor = actor_in_eax(cpu, mem)?;
    set_u16(mem, actor.wrapping_add(0x84), LEVEL)?;
    set_low8(&mut cpu.eax, 1);
    Ok(8)
}

/// Stamp the actor's `FIELD` with the game time.
fn stamp_time<const FIELD: u32>(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    let handle = arg(cpu, mem, 1)?;
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.ecx = mem.u32(GAME_TIME)?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
    cpu.eax = scaled(cpu, handle, ACTOR_STRIDE);
    mem.set_u32(cpu.eax.wrapping_add(cpu.edx).wrapping_add(FIELD), cpu.ecx)?;
    Ok(8)
}

fn set_actor_byte<const FIELD: u32, const VALUE: u8, const POP: u32>(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<u32, GuestFault> {
    let actor = actor_in_eax(cpu, mem)?;
    mem.set_u8(actor.wrapping_add(FIELD), VALUE)?;
    Ok(POP)
}

/// "Done" once the request's byte at `FIELD` is set, else "stay".
fn done_when_set<const FIELD: u32>(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    cpu.ecx = arg(cpu, mem, 2)?;
    let flag = mem.u8(cpu.ecx.wrapping_add(FIELD))?;
    set_low8(&mut cpu.edx, flag);
    logic(cpu, flag.into(), 8);
    cpu.eax = mem.u32(NEXT_STAY)?;
    if flag != 0 {
        set_low16(&mut cpu.eax, u16_at(mem, NEXT_DONE)?);
    }
    Ok(12)
}

fn avoid_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    let handle = arg(cpu, mem, 1)?;
    cpu.eax = mem.u32(ACTORS)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0x44))?;
    cpu.eax = mem.u32(NEXT_STAY)?;
    cpu.ecx = scaled(cpu, handle, ACTOR_STRIDE);
    add_flags(cpu, cpu.ecx, cpu.edx);
    cpu.ecx = cpu.ecx.wrapping_add(cpu.edx);
    let state = u16_at(mem, cpu.ecx.wrapping_add(0x358))?;
    sub_flags(cpu, state.into(), 0, 16);
    if state != 0 {
        let flag = mem.u8(cpu.ecx.wrapping_add(0x35e))?;
        set_low8(&mut cpu.edx, flag);
        logic(cpu, flag.into(), 8);
        if flag == 0 {
            return Ok(12);
        }
    }
    set_low16(&mut cpu.eax, u16_at(mem, NEXT_DONE)?);
    Ok(12)
}

fn leaping_charge_update(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    cpu.eax = arg(cpu, mem, 2)?;
    for (field, wanted) in [(0x17, true), (0x12, false)] {
        let flag = mem.u8(cpu.eax.wrapping_add(field))?;
        set_low8(&mut cpu.ecx, flag);
        logic(cpu, flag.into(), 8);
        if (flag != 0) != wanted {
            return Ok(8);
        }
    }
    let handle = arg(cpu, mem, 1)?;
    cpu.edx = mem.u32(ACTORS)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.ecx = scaled(cpu, handle, ACTOR_STRIDE);
    spill(cpu, mem, cpu.ebx)?;
    let busy = mem.u8(cpu.ecx.wrapping_add(cpu.edx).wrapping_add(0x264))?;
    logic(cpu, busy.into(), 8);
    if busy == 0 {
        let at = cpu.eax.wrapping_add(0x1a);
        let ticks = inc16(cpu, u16_at(mem, at)?);
        set_u16(mem, at, ticks)?;
    }
    Ok(8)
}

fn cover_peek_update(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    cpu.ecx = arg(cpu, mem, 2)?;
    let ticks = u16_at(mem, cpu.ecx.wrapping_add(0xe))?;
    logic(cpu, 0, 32);
    cpu.eax = ticks.into();
    logic(cpu, ticks.into(), 16);
    if ticks as i16 > 0 {
        cpu.eax = dec(cpu, cpu.eax, 32);
        set_u16(mem, cpu.ecx.wrapping_add(0xe), cpu.eax as u16)?;
    }
    Ok(8)
}

fn cover_get_desire(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    let handle = arg(cpu, mem, 1)?;
    cpu.edx = mem.u32(ACTORS)?;
    cpu.ecx = scaled(cpu, handle, ACTOR_STRIDE);
    spill(cpu, mem, cpu.esi)?;
    let records = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(records).wrapping_add(0x338))?;
    cpu.ecx = cpu.ecx.wrapping_add(records);
    cpu.eax = 0;
    sub_flags(cpu, cpu.edx, u32::MAX, 32);
    if cpu.edx != u32::MAX {
        let flag = mem.u8(cpu.ecx.wrapping_add(7))?;
        set_low8(&mut cpu.edx, flag);
        logic(cpu, flag.into(), 8);
        if flag == 0 {
            cpu.eax = 3;
        }
    }
    Ok(4)
}

fn vehicle_cover_activate(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    cpu.eax = arg(cpu, mem, 2)?;
    cpu.ecx = 0;
    logic(cpu, 0, 32);
    mem.set_u8(cpu.eax.wrapping_add(0xc), 0)?;
    set_u16(mem, cpu.eax.wrapping_add(0xe), 0)?;
    set_low8(&mut cpu.eax, 1);
    Ok(8)
}

fn cower_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    let actor = actor_in_eax(cpu, mem)?;
    let target = mem.u32(actor.wrapping_add(0x344))?;
    sub_flags(cpu, target, u32::MAX, 32);
    if target == u32::MAX {
        set_low16(&mut cpu.eax, u16_at(mem, NEXT_DONE)?);
        return Ok(12);
    }
    cpu.eax = arg(cpu, mem, 2)?;
    let ticks = u16_at(mem, cpu.eax.wrapping_add(0xe))?;
    sub_flags(cpu, ticks.into(), 0, 16);
    if ticks as i16 > 0 {
        set_low16(&mut cpu.eax, u16_at(mem, NEXT_STAY)?);
    } else {
        cpu.ecx = mem.u32(COWER_OUT)?;
        cpu.edx = mem.u32(OUT_VALUE)?;
        mem.set_u32(cpu.ecx.wrapping_add(8), cpu.edx)?;
        cpu.eax = 0x46;
    }
    Ok(12)
}

fn engage_get_desire(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    let actor = actor_address_in_ecx(cpu, mem)?;
    cpu.ecx = mem.u32(actor.wrapping_add(0x338))?;
    cpu.eax = 0;
    sub_flags(cpu, cpu.ecx, u32::MAX, 32);
    if cpu.ecx == u32::MAX {
        return Ok(4);
    }
    cpu.edx = mem.u32(PROPS)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.ecx = scaled(cpu, cpu.ecx, PROP_STRIDE);
    let kind = u16_at(mem, cpu.ecx.wrapping_add(cpu.edx).wrapping_add(0x18))?;
    sub_flags(cpu, kind.into(), 1, 16);
    if kind == 1 {
        cpu.eax = 3;
    }
    Ok(4)
}

fn flee_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    cpu.ecx = arg(cpu, mem, 2)?;
    let mut flag = mem.u8(cpu.ecx.wrapping_add(0x15))?;
    set_low8(&mut cpu.edx, flag);
    logic(cpu, flag.into(), 8);
    cpu.eax = mem.u32(NEXT_STAY)?;
    if flag == 0 {
        flag = mem.u8(cpu.ecx.wrapping_add(0x16))?;
        set_low8(&mut cpu.edx, flag);
        logic(cpu, flag.into(), 8);
    }
    if flag != 0 {
        cpu.eax = mem.u32(FLEE_OUT)?;
        cpu.ecx = mem.u32(OUT_VALUE)?;
        mem.set_u32(cpu.eax.wrapping_add(8), cpu.ecx)?;
        set_low16(&mut cpu.eax, u16_at(mem, NEXT_DONE)?);
    }
    Ok(12)
}

fn formation_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    cpu.ecx = arg(cpu, mem, 2)?;
    let joint = mem.u32(cpu.ecx.wrapping_add(0x10))?;
    cpu.ecx = mem.u32(JOINTS)?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.eax = mem.u32(NEXT_STAY)?;
    cpu.edx = scaled(cpu, joint, JOINT_STRIDE);
    let owner = mem.u32(cpu.edx.wrapping_add(cpu.ecx).wrapping_add(4))?;
    sub_flags(cpu, owner, u32::MAX, 32);
    if owner == u32::MAX {
        set_low16(&mut cpu.eax, u16_at(mem, NEXT_DONE)?);
    }
    Ok(12)
}

fn obey_get_desire(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    let actor = actor_in_ecx(cpu, mem)?;
    spill(cpu, mem, cpu.esi)?;
    let order = mem.u32(actor.wrapping_add(0x85c))?;
    cpu.eax = 0;
    sub_flags(cpu, order, u32::MAX, 32);
    if order != u32::MAX {
        cpu.eax = 3;
    }
    Ok(4)
}

fn obey_activate(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    cpu.eax = arg(cpu, mem, 2)?;
    set_low8(&mut cpu.ecx, 0);
    logic(cpu, 0, 8);
    mem.set_u8(cpu.eax.wrapping_add(0x12), 0)?;
    mem.set_u8(cpu.eax.wrapping_add(0x11), 0)?;
    set_low8(&mut cpu.eax, 1);
    Ok(8)
}

fn obey_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    let actor = actor_in_ecx(cpu, mem)?;
    cpu.eax = mem.u32(NEXT_STAY)?;
    let order = mem.u32(actor.wrapping_add(0x85c))?;
    sub_flags(cpu, order, u32::MAX, 32);
    if order == u32::MAX {
        cpu.eax = arg(cpu, mem, 2)?;
        mem.set_u8(cpu.eax.wrapping_add(0x11), 1)?;
        set_low16(&mut cpu.eax, u16_at(mem, NEXT_DONE)?);
    }
    Ok(12)
}

fn postcombat_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    cpu.ecx = arg(cpu, mem, 2)?;
    let flag = mem.u8(cpu.ecx.wrapping_add(0x19))?;
    set_low8(&mut cpu.edx, flag);
    logic(cpu, flag.into(), 8);
    cpu.eax = mem.u32(NEXT_STAY)?;
    if flag != 0 {
        cpu.eax = 0x63;
    }
    Ok(12)
}

fn retreat_deactivate(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    let actor = actor_in_eax(cpu, mem)?;
    mem.set_u32(actor.wrapping_add(0x344), u32::MAX)?;
    Ok(8)
}

fn search_deactivate(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    actor_in_eax(cpu, mem)?;
    add_flags(cpu, cpu.eax, cpu.edx);
    cpu.eax = cpu.eax.wrapping_add(cpu.edx);
    set_low8(&mut cpu.ecx, 0);
    logic(cpu, 0, 8);
    mem.set_u8(cpu.eax.wrapping_add(0x220), 0)?;
    mem.set_u8(cpu.eax.wrapping_add(0x221), 0)?;
    Ok(8)
}

/// Let go of the request's joint if it still names the third argument.
fn pursuit_flush_object(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    cpu.eax = arg(cpu, mem, 2)?;
    request_joint(cpu, mem)?;
    cpu.ecx = arg(cpu, mem, 3)?;
    cpu.eax = scaled(cpu, cpu.eax, JOINT_STRIDE);
    add_flags(cpu, cpu.eax, cpu.edx);
    cpu.eax = cpu.eax.wrapping_add(cpu.edx);
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0x84))?;
    sub_flags(cpu, cpu.edx, cpu.ecx, 32);
    if cpu.edx == cpu.ecx {
        mem.set_u32(cpu.eax.wrapping_add(0x84), u32::MAX)?;
    }
    Ok(12)
}

fn pursuit_flush_structure(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    cpu.eax = arg(cpu, mem, 2)?;
    request_joint(cpu, mem)?;
    cpu.eax = scaled(cpu, cpu.eax, JOINT_STRIDE);
    add_flags(cpu, cpu.eax, cpu.edx);
    cpu.eax = cpu.eax.wrapping_add(cpu.edx);
    let kind = u16_at(mem, cpu.eax.wrapping_add(0x94))?;
    sub_flags(cpu, kind.into(), 1, 16);
    if kind == 1 {
        mem.set_u32(cpu.eax.wrapping_add(0x84), u32::MAX)?;
    }
    Ok(8)
}

fn stunned_get_desire(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    let actor = actor_in_ecx(cpu, mem)?;
    spill(cpu, mem, cpu.ebx)?;
    let stunned = mem.u8(actor.wrapping_add(0x3b8))?;
    cpu.eax = 0;
    logic(cpu, stunned.into(), 8);
    if stunned != 0 {
        cpu.eax = 3;
    }
    Ok(4)
}

fn stunned_update(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    cpu.eax = arg(cpu, mem, 2)?;
    let at = cpu.eax.wrapping_add(0xc);
    let ticks = dec(cpu, u16_at(mem, at)?.into(), 16);
    set_u16(mem, at, ticks as u16)?;
    Ok(8)
}

fn stunned_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    cpu.ecx = arg(cpu, mem, 2)?;
    let ticks = u16_at(mem, cpu.ecx.wrapping_add(0xc))?;
    sub_flags(cpu, ticks.into(), 0, 16);
    let answer = if ticks as i16 > 0 {
        NEXT_STAY
    } else {
        NEXT_DONE
    };
    cpu.eax = u16_at(mem, answer)? as i16 as u32;
    Ok(12)
}

fn surprise_update(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    cpu.eax = arg(cpu, mem, 2)?;
    let at = cpu.eax.wrapping_add(0x20);
    let ticks = dec(cpu, mem.u32(at)?, 32);
    mem.set_u32(at, ticks)?;
    Ok(12)
}

fn ready_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    cpu.ecx = arg(cpu, mem, 2)?;
    let at = cpu.ecx.wrapping_add(0xc);
    let ticks = dec(cpu, u16_at(mem, at)?.into(), 16) as u16;
    set_u16(mem, at, ticks)?;
    sub_flags(cpu, ticks.into(), 0, 16);
    cpu.eax = mem.u32(NEXT_STAY)?;
    if ticks as i16 <= 0 {
        set_low16(&mut cpu.eax, u16_at(mem, NEXT_DONE)?);
    }
    Ok(12)
}

fn vehicle_flip_flush_structure(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    cpu.eax = arg(cpu, mem, 2)?;
    let at = cpu.eax.wrapping_add(0x1c);
    let flags = mem.u8(at)? & 0xef;
    logic(cpu, flags.into(), 8);
    mem.set_u8(at, flags)?;
    mem.set_u32(cpu.eax.wrapping_add(0x38), 0)?;
    Ok(8)
}

fn cure_isolation_activate(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<u32, GuestFault> {
    cpu.eax = arg(cpu, mem, 2)?;
    mem.set_u32(cpu.eax.wrapping_add(0xc), 0)?;
    set_low8(&mut cpu.eax, 1);
    Ok(8)
}

struct Method {
    entry: u32,
    /// Length and FNV-1a of the retail body `run` answers for.
    len: usize,
    hash: u64,
    run: Body,
}

const fn method(entry: u32, len: usize, hash: u64, run: Body) -> Method {
    Method {
        entry,
        len,
        hash,
        run,
    }
}

// In address order.
#[rustfmt::skip]
static METHODS: &[Method] = &[
    method(0x1a8380, 39, 0xf950_610b_b90a_9668, set_update_level::<4>),
    method(0x1a93c0, 60, 0xa17f_684a_88c1_9ff8, avoid_next),
    method(0x1ab2c0, 63, 0x1aa8_8964_a30c_e305, leaping_charge_update),
    method(0x1ab3a0, 43, 0x04f2_36a9_0dde_3c8d, stamp_time::<0x1f8>),
    method(0x1abd70, 43, 0x28b5_49a0_751c_dd3f, stamp_time::<0x3e8>),
    method(0x1ac360, 23, 0x9708_5316_0e57_6c69, cover_peek_update),
    method(0x1ac3f0, 58, 0xc9f0_c561_f692_3693, cover_get_desire),
    method(0x1ad590, 18, 0x26d9_bfae_9018_61cc, vehicle_cover_activate),
    method(0x1ade70, 86, 0xbee6_48c3_c49b_d4ff, cower_next),
    method(0x1aeb60, 73, 0xf317_6084_dc7d_0b26, engage_get_desire),
    method(0x1b0270, 46, 0x9dff_6673_d3d2_2077, flee_next),
    method(0x1b0d10, 49, 0xf8ec_a63a_f566_cf5b, formation_next),
    method(0x1b2310, 39, 0xcd89_626c_8162_76c5, set_update_level::<3>),
    method(0x1b2da0, 49, 0xf3a6_9abc_4e91_7138, obey_get_desire),
    method(0x1b2de0, 17, 0xf2f1_6fb4_5208_1665, obey_activate),
    method(0x1b2e40, 57, 0x6f8c_7282_3d8c_11da, obey_next),
    method(0x1b4310, 24, 0x25f6_b9bb_f1ab_d024, postcombat_next),
    method(0x1b5790, 38, 0x32f6_cf11_4dae_7224, retreat_deactivate),
    method(0x1b5dd0, 43, 0x1ba3_a62b_b35e_180b, search_deactivate),
    method(0x1b6880, 35, 0xf8c2_8ae5_91a8_4f1e, set_actor_byte::<0x4a1, 1, 12>),
    method(0x1b68b0, 56, 0x3eb7_2e6b_e9bb_47da, pursuit_flush_object),
    method(0x1b68f0, 52, 0x57c4_c35d_d6c2_6db8, pursuit_flush_structure),
    method(0x1b7740, 48, 0xa9a0_17a6_2667_8df3, stunned_get_desire),
    method(0x1b7850, 11, 0x560e_c565_96c7_cf01, stunned_update),
    method(0x1b7900, 28, 0x1853_711e_bc83_8694, stunned_next),
    method(0x1b8360, 10, 0x6efe_4e6e_d7b4_2f5f, surprise_update),
    method(0x1b8c60, 25, 0x48b9_d70d_e4d8_a081, done_when_set::<0xc>),
    method(0x1bd330, 29, 0xca42_7a63_8642_2f65, ready_next),
    method(0x1be020, 18, 0x4874_b16c_8e1c_8ffa, vehicle_flip_flush_structure),
    method(0x1be6b0, 35, 0x962a_d1a0_688c_1900, set_actor_byte::<0x228, 0, 8>),
    method(0x1c1640, 35, 0x0552_e2b3_b3b0_3117, set_actor_byte::<0x354, 0, 8>),
    method(0x1c2100, 25, 0x0490_2e10_72b1_20e5, done_when_set::<0x10>),
    method(0x1c2120, 16, 0x5a8c_f2e2_870b_1c0a, cure_isolation_activate),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    METHODS.iter().map(|m| m.entry)
}

/// These methods call nothing.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    std::iter::empty()
}

impl Method {
    fn answer(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
        let pop = (self.run)(cpu, mem)?;
        mem.ret(cpu, pop)
    }
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let index = METHODS
            .binary_search_by_key(&entry, |m| m.entry)
            .map_err(|_| anyhow::anyhow!("unknown behaviour query at {entry:#x}"))?;
        let method = &METHODS[index];
        ensure!(
            dispatch.override_name(entry).is_none(),
            "duplicate behaviour query at {entry:#x}"
        );
        ensure!(
            fnv1a(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected behaviour query at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            method.answer(cpu, &mut ctx.memory())
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
