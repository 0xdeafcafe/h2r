//! What scripts ask of running AI: squad membership, vehicle candidates, unit
//! minds, sounds, finding players and vehicle speed.
//!
//! Each body takes the program counter it runs from: the entry, a continuation
//! after one of its calls, or the head of a list walk that has used up its
//! turn. See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, imul, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions};
use ir::{
    SseOp,
    x87::{GUEST_CS, GUEST_DS, SW_ES},
};
use runtime::events::{GuestException, StopReason};
use runtime::guest::{Access, FaultReason};
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:ai_script_runtime";
pub(crate) const NAME: &str = "AI script runtime";

// Callees.
const LIST_FIRST: u32 = 0x1d_ee80;
const AI_ITERATOR_NEW: u32 = 0x27_2d90;
const AI_ITERATOR_NEXT: u32 = 0x27_2e20;
const SQUAD_MEMBER: u32 = 0x20_52d0;
const ACTOR_DIE: u32 = 0x29_0040;
const ACTOR_SILENCE: u32 = 0x1e_31b0;
const SOUND_PLAY: u32 = 0x18_9cd0;
const OBJECT_LOCATION: u32 = 0x0b_8d30;
const UNIT_STOP: u32 = 0x10_b010;

// Globals, each a pointer unless noted.
const OBJECTS: u32 = 0x4e_0300;
const PLAYERS: u32 = 0x4e_8c24;
const THREAD_STATES: u32 = 0x50_2408;
const GAME_TIME: u32 = 0x51_0c54;
const LIST_HEADERS: u32 = 0x4f_55d4;
const LISTS: u32 = 0x4f_55d8;
const ACTORS: u32 = 0x4f_55f0;
const PROPS: u32 = 0x50_2418;
const ORPHANS: u32 = 0x50_241c;
// Globals holding values.
/// The script thread a command script verb runs for, and its actor.
const CURRENT_THREAD: u32 = 0x50_2410;
const CURRENT_ACTOR: u32 = 0x50_240c;
const SOUND_SCALE: u32 = 0x44_4ae0;
const SEARCH_RANGE: u32 = 0x44_aed4;
const SPEED_LIMIT: u32 = 0x43_ff08;
const SPEED_ZERO: u32 = 0x45_dbd8;
const FORWARD: u32 = 0x45_dcc0;
const BACKWARD: u32 = 0x45_dfa8;

const ACTOR_STRIDE: u32 = 0x888;
const THREAD_STRIDE: u32 = 0xd4;
/// List nodes a walk visits before it yields to the dispatcher.
const BUDGET: u32 = 0x1_0000;
const NONE: u32 = u32::MAX;

type Exit = Result<TransferAbi, GuestFault>;
type Run = fn(&mut CpuAbi, &mut Guest, u32) -> Exit;
type Fault = Result<(), GuestFault>;

struct Site {
    entry: u32,
    len: u32,
    /// FNV-1a of the retail body, without its jump table.
    hash: u64,
    run: Run,
    targets: &'static [u32],
    resumes: &'static [u32],
}

const fn site(entry: u32, len: u32, hash: u64, run: Run) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        targets: &[],
        resumes: &[],
    }
}

impl Site {
    const fn calling(mut self, targets: &'static [u32], resumes: &'static [u32]) -> Self {
        self.targets = targets;
        self.resumes = resumes;
        self
    }
}

// In address order.
static SITES: [Site; 7] = [
    site(0x27_2c40, 52, 0xf184_4930_badc_daa6, member_of).calling(&[SQUAD_MEMBER], &[0x27_2c6e]),
    site(0x27_4a10, 63, 0x1e87_3106_d44c_9f5f, compare_candidates),
    site(0x27_4f30, 556, 0x41ec_c7ae_dc0c_f4b6, braindead_by_unit).calling(
        &[LIST_FIRST, ACTOR_DIE, ACTOR_SILENCE],
        &[
            0x27_4f5d, 0x27_4f70, 0x27_5023, 0x27_5031, 0x27_5060, 0x27_50d7, 0x27_50e5,
        ],
    ),
    site(0x27_60a0, 188, 0x5240_3a21_28eb_7f19, play_sound).calling(&[SOUND_PLAY], &[0x27_60db]),
    site(0x27_65e0, 260, 0x64bf_9be5_4809_ed30, player_nearby).calling(
        &[AI_ITERATOR_NEW, AI_ITERATOR_NEXT],
        &[0x27_65f4, 0x27_65f9, 0x27_6644],
    ),
    site(0x27_6dd0, 418, 0x365d_00f6_5ad7_4b17, find_player_unit)
        .calling(&[OBJECT_LOCATION], &[0x27_6e16, 0x27_6ee8]),
    site(0x27_7680, 259, 0x1a6c_2376_0c44_b36f, vehicle_speed).calling(&[UNIT_STOP], &[0x27_7707]),
];

// Instruction effects.

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

fn logic(c: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(c, value);
    value
}

fn logic8(c: &mut CpuAbi, value: u32) {
    logic_flags(c, value as u8 as i8 as u32);
}

/// `xor r,r`.
fn zero(c: &mut CpuAbi) -> u32 {
    logic(c, 0)
}

/// `xor bl,bl` and `xor al,al`.
fn zero8(c: &mut CpuAbi, register: u32) -> u32 {
    logic_flags(c, 0);
    register & !0xff
}

fn cmp(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 32);
}

fn cmp16(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 16);
}

fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
}

fn inc(c: &mut CpuAbi, a: u32) -> u32 {
    inc_flags(c, a);
    a.wrapping_add(1)
}

fn esp_add(c: &mut CpuAbi, bytes: u32) {
    c.esp = add(c, c.esp, bytes);
}

fn esp_sub(c: &mut CpuAbi, bytes: u32) {
    sub_flags(c, c.esp, bytes, 32);
    c.esp = c.esp.wrapping_sub(bytes);
}

/// `shr` and `sar` by `count` of one to thirty-one; `result` is the shifted
/// value.
fn shifted(c: &mut CpuAbi, value: u32, result: u32, count: u32) -> u32 {
    logic_flags(c, result);
    c.eflags |= value >> (count - 1) & 1;
    if count == 1 {
        c.eflags |= (value >> 31) << 11;
    } else {
        c.eflags_defined &= !0x800;
    }
    result
}

fn shr(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    shifted(c, value, value >> count, count)
}

fn sar(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    shifted(c, value, ((value as i32) >> count) as u32, count)
}

/// `shl value, cl`: a zero count leaves the flags.
fn shl(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return value;
    }
    let result = logic(c, value << count);
    let carry = value >> (32 - count) & 1;
    c.eflags |= carry;
    if count == 1 {
        c.eflags |= (result >> 31 ^ carry) << 11;
    } else {
        c.eflags_defined &= !0x800;
    }
    result
}

/// `and reg, 0FFFFh` then `imul reg, stride`: a handle's record offset.
fn record(c: &mut CpuAbi, handle: u32, stride: u32) -> u32 {
    let index = logic(c, handle & 0xffff);
    imul(c, index, stride)
}

fn low8(register: &mut u32, value: u32) {
    *register = *register & !0xff | value & 0xff;
}

fn low16(register: &mut u32, value: u32) {
    *register = *register & !0xffff | value & 0xffff;
}

fn signed16(m: &Guest, address: u32) -> Result<u32, GuestFault> {
    Ok(m.u16(address)? as i16 as u32)
}

fn push_all(c: &mut CpuAbi, m: &mut Guest, words: &[u32]) -> Fault {
    words.iter().try_for_each(|&word| push(c, m, word))
}

// SSE and x87.

// A body hands a guest exception out as a zero-width execution fault, the
// reason naming the unit; `finish` records it once the memory guard is gone.
const SIMD: FaultReason = FaultReason::InvalidOperation;
const X87: FaultReason = FaultReason::InvalidBuffer;

fn raised(pc: u32, reason: FaultReason) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 0,
        access: Access::Execute,
        reason,
    }
}

fn lane(c: &CpuAbi, register: usize) -> u32 {
    u128::from_le_bytes(c.xmm[register]) as u32
}

/// `movss` from memory.
fn load(c: &mut CpuAbi, m: &Guest, register: usize, address: u32) -> Fault {
    c.xmm[register] = u128::from(m.u32(address)?).to_le_bytes();
    Ok(())
}

fn scalar(
    c: &mut CpuAbi,
    pc: u32,
    op: SseOp,
    register: usize,
    source: u32,
) -> Result<u128, GuestFault> {
    let arguments = [u128::from_le_bytes(c.xmm[register]), source.into()];
    ir::interp::sse_op(&mut c.mxcsr, op, &arguments).map_err(|_| raised(pc, SIMD))
}

fn sse(c: &mut CpuAbi, pc: u32, op: SseOp, register: usize, source: u32) -> Fault {
    c.xmm[register] = scalar(c, pc, op, register, source)?.to_le_bytes();
    Ok(())
}

fn comiss(c: &mut CpuAbi, pc: u32, register: usize, source: u32) -> Fault {
    let flags = scalar(c, pc, SseOp::Comiss, register, source)? as u32;
    c.eflags = (c.eflags & !0x8d5) | flags;
    c.eflags_defined |= 0x8d5;
    Ok(())
}

/// `jbe` not taken: neither CF nor ZF.
fn above(c: &CpuAbi) -> bool {
    c.eflags & 0x41 == 0
}

struct Operands<'a> {
    m: &'a mut Guest,
    fault: Option<GuestFault>,
}

impl recomp::x87::Mem for Operands<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), u32> {
        self.m.read_bytes(addr, buf, 1).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }

    // Every store here is a dword.
    fn write(&mut self, addr: u32, buf: &[u8]) -> Result<(), u32> {
        let bytes: [u8; 4] = buf.try_into().map_err(|_| addr)?;
        self.m.write(addr, bytes).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }
}

/// The x87 instruction `bytes` at `pc`, with its memory operand's address.
fn x87(c: &mut CpuAbi, m: &mut Guest, pc: u32, bytes: &[u8], operand: Option<u32>) -> Fault {
    // Every instruction here waits: a pending exception comes before its operand.
    if c.x87.status & SW_ES != 0 {
        return Err(raised(pc, X87));
    }
    let ins = Decoder::with_ip(32, bytes, pc.into(), DecoderOptions::NONE).decode();
    let mut interp = lifted::cpu::to_interp(c);
    let mut io = Operands { m, fault: None };
    if recomp::x87::exec(&mut interp, &mut io, &ins).is_err() {
        return Err(io.fault.unwrap_or(raised(pc, X87)));
    }
    interp.x87.instruction_pointer = pc;
    interp.x87.instruction_selector = GUEST_CS;
    interp.x87.opcode = u16::from(bytes[0] & 7) << 8 | u16::from(bytes[1]);
    if let Some(address) = operand {
        interp.x87.data_pointer = address;
        interp.x87.data_selector = GUEST_DS;
    }
    let after = lifted::cpu::from_interp(&interp);
    c.x87 = after.x87;
    c.eflags = after.eflags;
    c.eflags_defined = after.eflags_defined;
    Ok(())
}

/// An x87 instruction on `[esp + offset]`.
fn x87_esp(c: &mut CpuAbi, m: &mut Guest, pc: u32, opcode: [u8; 2], offset: u8) -> Fault {
    let address = at(c.esp, offset.into());
    let bytes = [opcode[0], opcode[1], 0x24, offset];
    x87(c, m, pc, &bytes, Some(address))
}

/// An x87 instruction on the absolute `address`.
fn x87_abs(c: &mut CpuAbi, m: &mut Guest, pc: u32, opcode: [u8; 2], address: u32) -> Fault {
    let a = address.to_le_bytes();
    let bytes = [opcode[0], opcode[1], a[0], a[1], a[2], a[3]];
    x87(c, m, pc, &bytes, Some(address))
}

// AI references.

/// Whether the AI reference in EAX names the squad in ECX.
fn member_of(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Exit {
    if pc == 0x27_2c40 {
        push(c, m, c.esi)?;
        c.esi = c.eax;
        c.edx = shr(c, c.esi, 30);
        c.eax = zero8(c, c.eax);
        cmp(c, c.edx, 3);
        if c.edx <= 1 {
            c.esi = logic(c, c.esi & 0xffff);
            if c.edx == 1 {
                return m.call(c, SQUAD_MEMBER, 0x27_2c6e);
            }
            cmp(c, c.ecx, c.esi);
            low8(&mut c.eax, u32::from(c.ecx == c.esi));
        } else {
            c.eax = zero8(c, c.eax);
        }
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// Orders the two candidates named on the stack: kind, then larger score.
fn compare_candidates(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Exit {
    c.eax = m.u32(at(c.esp, 4))?;
    c.edx = m.u32(at(c.esp, 8))?;
    low8(&mut c.ecx, m.u8(at(c.eax, 8))?.into());
    let other = m.u8(at(c.edx, 8))?;
    sub_flags(c, c.ecx, other.into(), 8);
    if c.ecx as u8 != other {
        c.eax = zero(c);
        logic8(c, c.ecx);
        low8(&mut c.eax, u32::from(c.ecx as u8 != 0));
        c.eax = at(c.eax, c.eax).wrapping_sub(1);
        return m.ret(c, 0);
    }
    load(c, m, 0, at(c.edx, 4))?;
    let score = m.u32(at(c.eax, 4))?;
    comiss(c, 0x27_4a31, 0, score)?;
    if above(c) {
        c.eax = logic(c, NONE);
        return m.ret(c, 0);
    }
    load(c, m, 0, at(c.eax, 4))?;
    let score = m.u32(at(c.edx, 4))?;
    comiss(c, 0x27_4a40, 0, score)?;
    c.eax = if above(c) { 1 } else { zero(c) };
    m.ret(c, 0)
}

// Units.

/// Reads the first unit of the object list in ECX into the slot above the saved
/// EBX, calling for it unless ECX is none. EAX is none there.
fn first_of_list(c: &mut CpuAbi, m: &mut Guest, resume: u32) -> Result<Option<Exit>, GuestFault> {
    push(c, m, c.ecx)?;
    c.eax = logic(c, NONE);
    cmp(c, c.ecx, NONE);
    push(c, m, c.ebx)?;
    if c.ecx == NONE {
        return Ok(None);
    }
    c.ecx = logic(c, c.ecx & 0xffff);
    c.eax = c.ecx.wrapping_mul(3);
    c.ecx = m.u32(LISTS)?;
    c.edx = m.u32(at(c.ecx, 0x44))?;
    c.eax = m.u32(at(at(c.edx, c.eax.wrapping_mul(4)), 8))?;
    c.ebx = at(c.esp, 4);
    m.set_u32(at(c.esp, 4), c.eax)?;
    Ok(Some(m.call(c, LIST_FIRST, resume)))
}

/// Kills or revives the minds of the units in the object list in ECX and of
/// everything they carry; the argument says which.
fn braindead_by_unit(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x27_4f30 => match first_of_list(c, m, 0x27_4f5d)? {
            Some(call) => call,
            None => braindead_start(c, m),
        },
        0x27_4f5d => braindead_start(c, m),
        0x27_4f70 => braindead_list(c, m),
        0x27_5023 | 0x27_5031 => {
            m.set_u8(at(c.esi, 8), 1)?;
            braindead_holder(c, m)
        }
        0x27_5060 => braindead_children(c, m),
        0x27_50d7 | 0x27_50e5 => {
            m.set_u8(at(c.esi, 8), 1)?;
            braindead_sibling(c, m)
        }
        _ => unreachable!("not a resume of braindead_by_unit: {pc:#x}"),
    }
}

fn braindead_start(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    cmp(c, c.eax, NONE);
    c.edx = c.eax;
    if c.eax == NONE {
        return braindead_done(c, m);
    }
    c.ebx = m.u32(at(c.esp, 4))?;
    push_all(c, m, &[c.ebp, c.esi, c.edi])?;
    braindead_list(c, m)
}

fn braindead_done(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 4)
}

/// The object named by EDX in ESI, or zero.
fn object_of(c: &mut CpuAbi, m: &Guest) -> Fault {
    c.esi = zero(c);
    cmp(c, c.edx, NONE);
    if c.edx == NONE {
        return Ok(());
    }
    c.edi = m.u32(OBJECTS)?;
    c.eax = m.u32(at(c.edi, 0x38))?;
    c.ecx = c.edx;
    c.ecx = logic(c, c.ecx & 0xffff);
    cmp(c, c.ecx, c.eax);
    if c.ecx as i32 >= c.eax as i32 {
        return Ok(());
    }
    c.eax = m.u32(at(c.edi, 0x24))?;
    c.ebp = m.u32(at(c.edi, 0x44))?;
    c.eax = imul(c, c.eax, c.ecx);
    let salt = m.u16(at(c.eax, c.ebp))?;
    low16(&mut c.ecx, salt.into());
    c.eax = add(c, c.eax, c.ebp);
    logic_flags(c, salt as i16 as u32);
    if salt == 0 {
        return Ok(());
    }
    c.ecx = salt as i16 as u32;
    c.edx = sar(c, c.edx, 16);
    cmp(c, c.ecx, c.edx);
    if c.ecx == c.edx {
        c.esi = c.eax;
    }
    Ok(())
}

/// The next unit of the list, from its handle in EDX.
fn braindead_list(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    for _ in 0..BUDGET {
        object_of(c, m)?;
        logic_flags(c, c.esi);
        if c.esi != 0 {
            low8(&mut c.ecx, m.u8(at(c.esi, 3))?.into());
            c.edx = shl(c, 1, c.ecx);
            logic8(c, c.edx & 3);
            if c.edx & 3 != 0 {
                c.ebp = m.u32(at(c.esi, 8))?;
                logic_flags(c, c.ebp);
                if c.ebp != 0 {
                    c.eax = m.u32(at(c.ebp, 0x12c))?;
                    cmp(c, c.eax, NONE);
                    if c.eax != NONE {
                        if let Some(call) = braindead_actor(c, m, 0x27_5023, 0x27_5031)? {
                            return call;
                        }
                    }
                    return braindead_holder(c, m);
                }
            }
        }
        if !braindead_advance(c, m)? {
            return braindead_leave(c, m);
        }
    }
    Ok(TransferAbi::resume(0x27_4f70))
}

/// Set the mind of actor EAX, returning the call that does it.
fn braindead_actor(
    c: &mut CpuAbi,
    m: &mut Guest,
    died: u32,
    silenced: u32,
) -> Result<Option<Exit>, GuestFault> {
    c.ecx = m.u32(ACTORS)?;
    c.ecx = m.u32(at(c.ecx, 0x44))?;
    low8(&mut c.edx, m.u8(at(c.esp, 0x18))?.into());
    c.eax = record(c, c.eax, ACTOR_STRIDE);
    c.ecx = add(c, c.ecx, c.eax);
    logic8(c, c.edx);
    if c.edx as u8 == 0 {
        let state = m.u16(at(c.ecx, 0x84))?;
        cmp16(c, state.into(), 0);
        if state == 0 {
            m.set_u16(at(c.ecx, 0x84), 3)?;
        }
        return Ok(None);
    }
    c.edx = m.u32(ACTORS)?;
    m.set_u16(at(c.ecx, 0x84), 0)?;
    c.esi = m.u32(at(c.edx, 0x44))?;
    c.esi = add(c, c.esi, c.eax);
    low8(&mut c.eax, m.u8(at(c.esi, 7))?.into());
    logic8(c, c.eax);
    if c.eax as u8 != 0 {
        c.eax = m.u32(at(c.esi, 0x1c))?;
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            return Ok(Some(m.call(c, ACTOR_DIE, died)));
        }
    }
    c.edi = m.u32(at(c.esi, 0x18))?;
    Ok(Some(m.call(c, ACTOR_SILENCE, silenced)))
}

/// After the listed unit in EBP: what it carries.
fn braindead_holder(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.eax = m.u32(at(c.ebp, 0x10))?;
    cmp(c, c.eax, NONE);
    if c.eax != NONE {
        return braindead_children(c, m);
    }
    braindead_resume_list(c, m)
}

/// The carried object with its handle in EAX, and its siblings.
fn braindead_children(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    for _ in 0..BUDGET {
        c.ecx = m.u32(OBJECTS)?;
        c.edx = m.u32(at(c.ecx, 0x44))?;
        c.eax = logic(c, c.eax & 0xffff);
        c.eax = c.eax.wrapping_mul(3);
        c.ebp = m.u32(at(at(c.edx, c.eax.wrapping_mul(4)), 8))?;
        low8(&mut c.ecx, m.u8(at(c.ebp, 0xaa))?.into());
        c.eax = shl(c, 1, c.ecx);
        logic8(c, c.eax & 3);
        if c.eax & 3 != 0 {
            c.eax = m.u32(at(c.ebp, 0x12c))?;
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                if let Some(call) = braindead_actor(c, m, 0x27_50d7, 0x27_50e5)? {
                    return call;
                }
            }
        }
        c.eax = m.u32(at(c.ebp, 0xc))?;
        cmp(c, c.eax, NONE);
        if c.eax == NONE {
            return braindead_resume_list(c, m);
        }
    }
    Ok(TransferAbi::resume(0x27_5060))
}

fn braindead_sibling(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.eax = m.u32(at(c.ebp, 0xc))?;
    cmp(c, c.eax, NONE);
    if c.eax != NONE {
        return braindead_children(c, m);
    }
    braindead_resume_list(c, m)
}

fn braindead_resume_list(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if braindead_advance(c, m)? {
        braindead_list(c, m)
    } else {
        braindead_leave(c, m)
    }
}

/// Step the list node in EBX; EDX is the next unit.
fn braindead_advance(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    cmp(c, c.ebx, NONE);
    if c.ebx != NONE {
        c.eax = m.u32(LIST_HEADERS)?;
        c.edx = m.u32(at(c.eax, 0x24))?;
        c.esi = m.u32(at(c.eax, 0x44))?;
        c.ebx = record(c, c.ebx, c.edx);
        c.ebx = add(c, c.ebx, c.esi);
        c.edi = c.ebx;
        c.ecx = m.u32(at(c.edi, 8))?;
        cmp(c, c.ecx, NONE);
        if c.ecx != NONE {
            c.eax = c.ecx;
            c.eax = record(c, c.eax, c.edx);
            c.eax = add(c, c.eax, c.esi);
        }
        c.edi = m.u32(at(c.edi, 4))?;
        c.ebx = c.ecx;
    } else {
        c.edi = logic(c, NONE);
    }
    cmp(c, c.edi, NONE);
    c.edx = c.edi;
    Ok(c.edi != NONE)
}

fn braindead_leave(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    braindead_done(c, m)
}

// Effects and events.

/// Plays the sound for actor EDX, then times the thread EDI (or else the
/// actor) for its length.
fn play_sound(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Exit {
    if pc == 0x27_60a0 {
        push_all(c, m, &[c.esi, c.edi])?;
        c.edi = c.eax;
        c.esi = c.edx;
        c.edx = m.u32(at(c.esp, 0x14))?;
        c.eax = at(c.esp, 0x14);
        push(c, m, c.eax)?;
        c.eax = m.u32(SOUND_SCALE)?;
        push(c, m, c.ecx)?;
        c.esi = logic(c, c.esi & 0xffff);
        push(c, m, c.eax)?;
        c.esi = imul(c, c.esi, ACTOR_STRIDE);
        push(c, m, c.eax)?;
        c.eax = m.u32(ACTORS)?;
        c.ecx = m.u32(at(c.eax, 0x44))?;
        c.eax = m.u32(at(c.esp, 0x1c))?;
        push(c, m, c.edx)?;
        c.edx = m.u32(at(at(c.ecx, c.esi), 0x18))?;
        push_all(c, m, &[c.edx, c.eax])?;
        return m.call(c, SOUND_PLAY, 0x27_60db);
    }
    c.ecx = m.u32(GAME_TIME)?;
    c.edx = signed16(m, at(c.ecx, 2))?;
    load(c, m, 0, at(c.esp, 0x14))?;
    let seconds = m.u32(at(c.esp, 0x10))?;
    sse(c, 0x27_60eb, SseOp::MulSs, 0, seconds)?;
    sse(c, 0x27_60f1, SseOp::Cvtsi2ss, 1, c.edx)?;
    let ticks = lane(c, 0);
    sse(c, 0x27_60f5, SseOp::MulSs, 1, ticks)?;
    m.set_u32(at(c.esp, 0xc), lane(c, 1))?;
    x87_esp(c, m, 0x27_60ff, [0xd9, 0x44], 0xc)?;
    x87_esp(c, m, 0x27_6103, [0xdb, 0x5c], 0x14)?;
    cmp(c, c.edi, NONE);
    if c.edi != NONE {
        c.eax = m.u32(THREAD_STATES)?;
        c.ecx = m.u32(at(c.eax, 0x44))?;
        let ticks = m.u32(at(c.esp, 0x14))?;
        sse(c, 0x27_6114, SseOp::Cvtsi2ss, 1, ticks)?;
        c.edi = record(c, c.edi, THREAD_STRIDE);
        c.edi = add(c, c.edi, c.ecx);
        m.set_u16(at(c.edi, 4), 0)?;
        m.set_u32(at(c.edi, 8), lane(c, 1))?;
    } else {
        c.ecx = m.u32(ACTORS)?;
        c.eax = m.u32(at(c.ecx, 0x44))?;
        c.ecx = m.u32(at(c.esp, 0x14))?;
        c.eax = add(c, c.eax, c.esi);
        let remaining = m.u16(at(c.eax, 0x620))?;
        cmp16(c, remaining.into(), c.ecx);
        if (remaining as i16) < c.ecx as u16 as i16 {
            m.set_u16(at(c.eax, 0x620), c.ecx as u16)?;
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0xc)
}

/// The record of the current thread in EAX, if there is one.
fn current_thread(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    c.eax = m.u32(CURRENT_THREAD)?;
    cmp(c, c.eax, NONE);
    Ok(c.eax != NONE)
}

/// Sets the speed of the current actor's vehicle at once.
fn vehicle_speed(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Exit {
    if pc == 0x27_7680 {
        c.ecx = m.u32(CURRENT_ACTOR)?;
        cmp(c, c.ecx, NONE);
        if c.ecx == NONE {
            return m.ret(c, 4);
        }
        if !current_thread(c, m)? {
            return m.ret(c, 4);
        }
        c.edx = m.u32(ACTORS)?;
        c.ecx = record(c, c.ecx, ACTOR_STRIDE);
        c.eax = logic(c, c.eax & 0xffff);
        push(c, m, c.ebx)?;
        c.eax = imul(c, c.eax, THREAD_STRIDE);
        push(c, m, c.edi)?;
        let actors = m.u32(at(c.edx, 0x44))?;
        c.ecx = add(c, c.ecx, actors);
        c.edi = c.ecx;
        c.ecx = m.u32(THREAD_STATES)?;
        let threads = m.u32(at(c.ecx, 0x44))?;
        c.eax = add(c, c.eax, threads);
        c.ebx = c.eax;
        low8(&mut c.eax, m.u8(at(c.edi, 0x266))?.into());
        logic8(c, c.eax);
        if c.eax as u8 == 0 {
            return speed_done(c, m);
        }
        load(c, m, 6, at(c.esp, 0xc))?;
        push_all(c, m, &[c.ebp, c.esi])?;
        c.esi = m.u32(at(c.edi, 0x26c))?;
        c.eax = c.esi;
        c.eax = logic(c, c.eax & 0xffff);
        c.edx = c.eax.wrapping_mul(3);
        c.eax = m.u32(OBJECTS)?;
        c.ecx = m.u32(at(c.eax, 0x44))?;
        c.ebp = m.u32(at(at(c.ecx, c.edx.wrapping_mul(4)), 8))?;
        push_all(c, m, &[0, 0])?;
        return m.call(c, UNIT_STOP, 0x27_7707);
    }
    x87_esp(c, m, 0x27_7707, [0xd9, 0x44], 0x14)?;
    load(c, m, 0, at(c.esp, 0x14))?;
    x87(c, m, 0x27_7711, &[0xd9, 0xe1], None)?;
    x87_abs(c, m, 0x27_7713, [0xd9, 0x05], SPEED_LIMIT)?;
    m.set_u32(at(c.ebp, 0x354), lane(c, 0))?;
    c.esi = pop(c, m)?;
    x87(c, m, 0x27_7722, &[0xdf, 0xf1], None)?;
    x87(c, m, 0x27_7724, &[0xdd, 0xd8], None)?;
    m.set_u8(at(c.ebx, 0x64), 1)?;
    m.set_u32(at(c.ebx, 0x68), lane(c, 0))?;
    c.ebp = pop(c, m)?;
    if above(c) {
        c.xmm[0] = [0; 16];
    } else {
        let zero = m.u32(SPEED_ZERO)?;
        comiss(c, 0x27_7737, 0, zero)?;
        if above(c) {
            x87_abs(c, m, 0x27_7740, [0xdd, 0x05], FORWARD)?;
        } else {
            x87_abs(c, m, 0x27_7748, [0xdd, 0x05], BACKWARD)?;
        }
        x87_esp(c, m, 0x27_774e, [0xd9, 0x5c], 0xc)?;
        load(c, m, 0, at(c.esp, 0xc))?;
    }
    c.eax = signed16(m, at(c.edi, 0x270))?;
    cmp(c, c.eax, 3);
    let kind = c.eax;
    c.eax = kind.wrapping_sub(3);
    if kind == 3 {
        m.set_u32(at(c.edi, 0x658), lane(c, 0))?;
    } else {
        cmp(c, c.eax, 2);
        c.eax = c.eax.wrapping_sub(2);
        if kind == 5 {
            m.set_u32(at(c.edi, 0x674), lane(c, 0))?;
        }
    }
    speed_done(c, m)
}

fn speed_done(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.edi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

// Searches over the players.

/// Whether a player's unit stands within XMM3 of an actor of the reference in
/// ECX.
fn player_nearby(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x27_65e0 => {
            esp_sub(c, 0x30);
            push_all(c, m, &[c.ebx, c.esi])?;
            c.esi = at(c.esp, 8);
            let range = lane(c, 3);
            sse(c, 0x27_65e9, SseOp::MulSs, 3, range)?;
            c.ebx = zero8(c, c.ebx);
            m.call(c, AI_ITERATOR_NEW, 0x27_65f4)
        }
        0x27_65f4 => m.call(c, AI_ITERATOR_NEXT, 0x27_65f9),
        0x27_65f9 => {
            logic_flags(c, c.eax);
            if c.eax == 0 {
                c.esi = pop(c, m)?;
                low8(&mut c.eax, c.ebx);
                c.ebx = pop(c, m)?;
                esp_add(c, 0x30);
                return m.ret(c, 0);
            }
            push(c, m, c.ebp)?;
            c.ebp = m.u32(PLAYERS)?;
            push(c, m, c.edi)?;
            c.edx = logic(c, NONE);
            nearby_from(c, m)
        }
        _ => {
            logic_flags(c, c.eax);
            if c.eax != 0 {
                c.edx = logic(c, NONE);
                return nearby_from(c, m);
            }
            c.edi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.eax = zero8(c, c.eax);
            c.ebx = pop(c, m)?;
            esp_add(c, 0x30);
            m.ret(c, 0)
        }
    }
}

/// The first player after EDX, left in EDX.
fn player_after(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    c.edx = inc(c, c.edx);
    if (c.edx as i32) < 0 {
        return Ok(false);
    }
    c.edi = m.u32(at(c.ebp, 0x38))?;
    cmp(c, c.edx, c.edi);
    if c.edx as i32 >= c.edi as i32 {
        return Ok(false);
    }
    c.esi = m.u32(at(c.ebp, 0x48))?;
    loop {
        c.ecx = logic(c, c.edx & 0x1f);
        c.ebx = shl(c, 1, c.ecx);
        c.ecx = sar(c, c.edx, 5);
        let word = m.u32(at(c.esi, c.ecx.wrapping_mul(4)))?;
        logic_flags(c, word & c.ebx);
        if word & c.ebx != 0 {
            cmp(c, c.edx, NONE);
            return Ok(c.edx != NONE);
        }
        c.edx = inc(c, c.edx);
        cmp(c, c.edx, c.edi);
        if c.edx as i32 >= c.edi as i32 {
            return Ok(false);
        }
    }
}

/// Look for a player near the actor in EAX, after player EDX.
fn nearby_from(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    loop {
        if !player_after(c, m)? {
            break;
        }
        c.ecx = m.u32(at(c.ebp, 0x24))?;
        c.esi = m.u32(at(c.ebp, 0x44))?;
        c.ecx = imul(c, c.ecx, c.edx);
        c.ecx = add(c, c.ecx, c.esi);
        if c.ecx == 0 {
            break;
        }
        c.ecx = m.u32(at(c.ecx, 0x2c))?;
        cmp(c, c.ecx, NONE);
        if c.ecx == NONE {
            continue;
        }
        c.esi = m.u32(OBJECTS)?;
        c.esi = m.u32(at(c.esi, 0x44))?;
        c.ecx = logic(c, c.ecx & 0xffff);
        c.ecx = c.ecx.wrapping_mul(3);
        c.ecx = m.u32(at(at(c.esi, c.ecx.wrapping_mul(4)), 8))?;
        for (pc, register, object, actor) in [
            (0x27_6687, 2, 0x38, 0x240),
            (0x27_6694, 0, 0x30, 0x238),
            (0x27_66a1, 1, 0x34, 0x23c),
        ] {
            load(c, m, register, at(c.ecx, object))?;
            let from = m.u32(at(c.eax, actor))?;
            sse(c, pc, SseOp::SubSs, register, from)?;
        }
        c.ecx = add(c, c.ecx, 0x30);
        c.xmm[4] = c.xmm[2];
        sse(c, 0x27_66af, SseOp::MulSs, 4, lane(c, 2))?;
        c.xmm[2] = c.xmm[0];
        sse(c, 0x27_66b6, SseOp::MulSs, 2, lane(c, 0))?;
        c.xmm[0] = c.xmm[1];
        sse(c, 0x27_66bd, SseOp::AddSs, 4, lane(c, 2))?;
        sse(c, 0x27_66c1, SseOp::MulSs, 0, lane(c, 1))?;
        sse(c, 0x27_66c5, SseOp::AddSs, 4, lane(c, 0))?;
        comiss(c, 0x27_66c9, 3, lane(c, 4))?;
        if above(c) {
            c.edi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.esi = pop(c, m)?;
            low8(&mut c.eax, 1);
            c.ebx = pop(c, m)?;
            esp_add(c, 0x30);
            return m.ret(c, 0);
        }
    }
    c.esi = at(c.esp, 0x10);
    m.call(c, AI_ITERATOR_NEXT, 0x27_6644)
}

/// The unit of the player nearest to where the actor in EAX remembers one.
fn find_player_unit(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x27_6dd0 => {
            esp_sub(c, 0x88);
            c.ecx = m.u32(ACTORS)?;
            c.edx = m.u32(at(c.ecx, 0x44))?;
            load(c, m, 1, SEARCH_RANGE)?;
            c.eax = record(c, c.eax, ACTOR_STRIDE);
            c.ecx = m.u32(at(at(c.eax, c.edx), 0x58))?;
            push_all(c, m, &[c.ebx, c.ebp])?;
            c.ebx = logic(c, NONE);
            c.eax = add(c, c.eax, c.edx);
            c.edx = m.u32(PROPS)?;
            push(c, m, c.esi)?;
            c.esi = m.u32(ORPHANS)?;
            push(c, m, c.edi)?;
            c.xmm[0] = c.xmm[1];
            m.set_u32(at(c.esp, 0x10), c.ebx)?;
            m.set_u32(at(c.esp, 0x18), c.eax)?;
            cmp(c, c.ecx, NONE);
            remembered(c, m)
        }
        0x27_6e16 => remembered(c, m),
        _ => {
            c.eax = m.u32(at(c.esp, 0x8c))?;
            c.edx = m.u32(at(c.esp, 0x88))?;
            c.ecx = m.u32(at(c.esp, 0x90))?;
            m.set_u32(at(c.esp, 0x20), c.eax)?;
            c.eax = m.u32(at(c.esp, 0x18))?;
            load(c, m, 2, at(c.eax, 0x230))?;
            let value = m.u32(at(c.esp, 0x20))?;
            sse(c, 0x27_6f0d, SseOp::SubSs, 2, value)?;
            load(c, m, 1, at(c.eax, 0x22c))?;
            load(c, m, 0, at(c.eax, 0x234))?;
            c.xmm[3] = c.xmm[2];
            sse(c, 0x27_6f26, SseOp::MulSs, 3, lane(c, 2))?;
            m.set_u32(at(c.esp, 0x1c), c.edx)?;
            let value = m.u32(at(c.esp, 0x1c))?;
            sse(c, 0x27_6f2e, SseOp::SubSs, 1, value)?;
            m.set_u32(at(c.esp, 0x24), c.ecx)?;
            let value = m.u32(at(c.esp, 0x24))?;
            sse(c, 0x27_6f38, SseOp::SubSs, 0, value)?;
            sse(c, 0x27_6f3e, SseOp::MulSs, 0, lane(c, 0))?;
            c.xmm[2] = c.xmm[1];
            sse(c, 0x27_6f45, SseOp::MulSs, 2, lane(c, 1))?;
            load(c, m, 1, at(c.esp, 0x14))?;
            sse(c, 0x27_6f4f, SseOp::AddSs, 0, lane(c, 3))?;
            sse(c, 0x27_6f53, SseOp::AddSs, 0, lane(c, 2))?;
            comiss(c, 0x27_6f57, 1, lane(c, 0))?;
            if above(c) {
                c.edx = m.u32(at(c.esi, 0x2c))?;
                m.set_u32(at(c.esp, 0x10), c.edx)?;
                m.set_u32(at(c.esp, 0x14), lane(c, 0))?;
            }
            c.ebx = m.u32(at(c.esp, 0x10))?;
            nearest_after(c, m)
        }
    }
}

/// The walk of the actor's props, from the handle in ECX: the freshest visible
/// orphan of a player within range.
fn remembered(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    for _ in 0..BUDGET {
        cmp(c, c.ecx, NONE);
        if c.ecx == NONE {
            cmp(c, c.ebx, NONE);
            if c.ebx != NONE {
                return found(c, m);
            }
            c.ebp = m.u32(PLAYERS)?;
            m.set_u32(at(c.esp, 0x14), lane(c, 1))?;
            c.edi = logic(c, c.edi | c.ebx);
            return nearest_after(c, m);
        }
        c.ebp = m.u32(at(c.edx, 0x44))?;
        c.eax = c.ecx;
        c.eax = record(c, c.eax, 0x3c);
        c.ecx = m.u32(at(at(c.eax, c.ebp), 0x2c))?;
        c.eax = add(c, c.eax, c.ebp);
        let kind = m.u16(at(c.eax, 0x24))?;
        cmp16(c, kind.into(), 1);
        if (kind as i16) < 1 {
            continue;
        }
        c.edi = m.u32(at(c.eax, 8))?;
        c.ebp = m.u32(at(c.esi, 0x44))?;
        c.edi = record(c, c.edi, 0xc4);
        let player = m.u8(at(at(c.edi, c.ebp), 0x25))?;
        sub_flags(c, player.into(), 0, 8);
        if player == 0 {
            continue;
        }
        let distance = m.u32(at(c.eax, 0x28))?;
        comiss(c, 0x27_6e4e, 0, distance)?;
        if above(c) {
            c.edi = m.u32(at(c.eax, 0x20))?;
            load(c, m, 0, at(c.eax, 0x28))?;
            m.set_u32(at(c.esp, 0x10), c.edi)?;
            c.ebx = c.edi;
        }
    }
    Ok(TransferAbi::resume(0x27_6e16))
}

fn found(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.eax = c.ebx;
    c.ebx = pop(c, m)?;
    esp_add(c, 0x88);
    m.ret(c, 0)
}

/// The next player after EDI with a unit: asks for its location.
fn nearest_after(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    loop {
        c.eax = at(c.edi, 1);
        logic_flags(c, c.eax);
        if (c.eax as i32) < 0 {
            break;
        }
        c.esi = m.u32(at(c.ebp, 0x38))?;
        cmp(c, c.eax, c.esi);
        if c.eax as i32 >= c.esi as i32 {
            break;
        }
        c.edx = m.u32(at(c.ebp, 0x48))?;
        let mut set = false;
        while !set {
            c.ecx = logic(c, c.eax & 0x1f);
            c.edi = shl(c, 1, c.ecx);
            c.ecx = sar(c, c.eax, 5);
            let word = m.u32(at(c.edx, c.ecx.wrapping_mul(4)))?;
            logic_flags(c, word & c.edi);
            set = word & c.edi != 0;
            if !set {
                c.eax = inc(c, c.eax);
                cmp(c, c.eax, c.esi);
                if c.eax as i32 >= c.esi as i32 {
                    break;
                }
            }
        }
        if !set {
            break;
        }
        cmp(c, c.eax, NONE);
        if c.eax == NONE {
            break;
        }
        c.esi = m.u32(at(c.ebp, 0x24))?;
        c.ecx = m.u32(at(c.ebp, 0x44))?;
        c.esi = imul(c, c.esi, c.eax);
        c.esi = add(c, c.esi, c.ecx);
        c.edi = c.eax;
        if c.esi == 0 {
            break;
        }
        c.eax = m.u32(at(c.esi, 0x2c))?;
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            push_all(c, m, &[1, 0x400_0095, c.eax])?;
            c.ecx = zero8(c, c.ecx);
            c.ebx = at(c.esp, 0x34);
            return m.call(c, OBJECT_LOCATION, 0x27_6ee8);
        }
    }
    found(c, m)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().flat_map(|s| s.targets.iter().copied())
}

/// Records #XM, #MF or an unmodelled x87 stop as generated code does, `eip` at
/// the instruction.
fn finish(cpu: &mut CpuAbi, ctx: &mut ExecCtx, step: Exit) -> Exit {
    let (pc, reason) = match step {
        Err(f) if f == raised(f.addr, SIMD) || f == raised(f.addr, X87) => (f.addr, f.reason),
        other => return other,
    };
    cpu.eip = pc;
    if reason == SIMD {
        let fault = TransferAbi::fault(0);
        return Ok(crate::callback_abi::finish_simd(cpu, ctx, fault));
    }
    let backtrace = ctx.backtrace(pc);
    Ok(if cpu.x87.status & SW_ES != 0 {
        TransferAbi::fault(ctx.emit(Event::GuestException {
            pc,
            saved_eip: pc,
            exception: GuestException::FpError {
                status: cpu.x87.status,
            },
            backtrace,
        }))
    } else {
        TransferAbi::stop(ctx.emit(Event::GeneratedStop {
            pc,
            saved_eip: pc,
            reason: StopReason::Unmodelled,
            backtrace,
        }))
    })
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown AI script runtime routine at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate AI script runtime routine or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len as usize)?) == site.hash,
            "unexpected AI script runtime routine at {entry:#x}"
        );
        let run = site.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let step = run(cpu, &mut ctx.memory(), entry);
            finish(cpu, ctx, step)
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                let step = run(cpu, &mut ctx.memory(), pc);
                finish(cpu, ctx, step)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
