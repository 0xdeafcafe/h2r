//! Short simulation view routines: initialise, detach, the establishment and
//! blocking steps, and the join catch-up checks. Message coding stays lifted.
//! See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, pop, push};

pub(crate) const FEATURE: &str = "host:simulation_view_method";
pub(crate) const NAME: &str = "Simulation view method";

const FIXED_CLOCK: u32 = 0x51_0548;
const FIXED_TIME: u32 = 0x51_054c;
const CATCHING_UP: u32 = 0x51_0ca2;

const INITIALIZE: u32 = 0x08_5540;
const DETACH: u32 = 0x08_5600;
const BACKLOGGED: u32 = 0x08_59b0;
const UPDATE: u32 = 0x08_59d0;
const JOIN_FINISHED: u32 = 0x08_5cb0;
const BLOCK: u32 = 0x08_6140;
const KILL: u32 = 0x08_62c0;
const DEALLOCATED: u32 = 0x08_6aa0;
const JOIN_IN_PROGRESS: u32 = 0x08_6ad0;
const ESTABLISHMENT: u32 = 0x08_6b40;

const CHANNEL_BACKLOG: u32 = 0x07_68b0;
const SET_ESTABLISHMENT: u32 = 0x08_5a70;
const CATCHUP_RELEASE: u32 = 0x08_6590;
const SEND: u32 = 0x08_6bc0;
const NEXT_ENTITY: u32 = 0x09_8480;
const FREE_BUFFER: u32 = 0x12_d520;
const MILLISECONDS: u32 = 0x33_14b0;

const NONE: u32 = u32::MAX;

type Step = Result<TransferAbi, GuestFault>;

struct Method {
    entry: u32,
    len: usize,
    hash: u64,
    resumes: &'static [u32],
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
}

const fn method(
    entry: u32,
    len: usize,
    hash: u64,
    resumes: &'static [u32],
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
) -> Method {
    Method {
        entry,
        len,
        hash,
        resumes,
        run,
    }
}

#[rustfmt::skip]
static METHODS: &[Method] = &[
    method(INITIALIZE, 179, 0xd5ec_b51a_9a3c_32ea, &[], initialize),
    method(DETACH, 80, 0xef38_f423_f846_3f33, &[0x08_562a], detach),
    method(BACKLOGGED, 22, 0xd62e_6bf7_d56d_09fc, &[0x08_59c2], backlogged),
    method(UPDATE, 146, 0xd33b_b7bf_d94f_7d20, &[0x08_5a03, 0x08_5a21, 0x08_5a3b], update),
    method(JOIN_FINISHED, 72, 0xd39c_1dfb_c5d7_5a85, &[0x08_5ccf], join_finished),
    method(BLOCK, 115, 0xd106_f057_ed27_502e, &[0x08_6163, 0x08_618f, 0x08_61ab], block),
    method(KILL, 28, 0xbe08_fcdb_b71b_9079, &[0x08_62d2], kill),
    method(DEALLOCATED, 37, 0x4b77_b344_53ae_7674, &[0x08_6ac1], deallocated),
    method(JOIN_IN_PROGRESS, 98, 0xdcf4_13ce_9507_7b63, &[0x08_6afd, 0x08_6b22], join_in_progress),
    method(ESTABLISHMENT, 113, 0xe5fe_ee49_b723_f29e, &[], establishment),
];

// Each access records its instruction, which a fault reports.
fn ld(cpu: &mut CpuAbi, mem: &Guest, pc: u32, at: u32) -> Result<u32, GuestFault> {
    cpu.eip = pc;
    mem.u32(at)
}

fn ld16(cpu: &mut CpuAbi, mem: &Guest, pc: u32, at: u32) -> Result<u16, GuestFault> {
    cpu.eip = pc;
    mem.u16(at)
}

fn ld8(cpu: &mut CpuAbi, mem: &Guest, pc: u32, at: u32) -> Result<u8, GuestFault> {
    cpu.eip = pc;
    mem.u8(at)
}

fn st(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, at: u32, value: u32) -> Result<(), GuestFault> {
    cpu.eip = pc;
    mem.set_u32(at, value)
}

fn st8(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, at: u32, value: u8) -> Result<(), GuestFault> {
    cpu.eip = pc;
    mem.set_u8(at, value)
}

fn pushed(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, value: u32) -> Result<(), GuestFault> {
    cpu.eip = pc;
    push(cpu, mem, value)
}

fn popped(cpu: &mut CpuAbi, mem: &Guest, pc: u32) -> Result<u32, GuestFault> {
    cpu.eip = pc;
    pop(cpu, mem)
}

fn call(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, target: u32, resume: u32) -> Step {
    cpu.eip = pc;
    mem.call(cpu, target, resume)
}

fn ret(cpu: &mut CpuAbi, mem: &Guest, pc: u32, cleanup: u32) -> Step {
    cpu.eip = pc;
    mem.ret(cpu, cleanup)
}

fn set_low8(reg: &mut u32, value: u8) {
    *reg = *reg & !0xff | u32::from(value);
}

fn set_low16(reg: &mut u32, value: u16) {
    *reg = *reg & !0xffff | u32::from(value);
}

/// `test` of a byte; whether it is nonzero.
fn test8(cpu: &mut CpuAbi, value: u32) -> bool {
    logic_flags(cpu, value as u8 as i8 as u32);
    value as u8 != 0
}

fn test(cpu: &mut CpuAbi, value: u32) -> bool {
    logic_flags(cpu, value);
    value != 0
}

/// `cmp` at `width` bits; whether equal.
fn cmp(cpu: &mut CpuAbi, a: u32, b: u32, width: u32) -> bool {
    sub_flags(cpu, a, b, width);
    a == b
}

/// `shl`: AF, and OF past a count of one, are undefined.
fn shl(cpu: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return value;
    }
    let result = value << count;
    let carry = value >> (32 - count) & 1;
    logic_flags(cpu, result);
    cpu.eflags |= carry;
    if count == 1 {
        cpu.eflags |= (result >> 31 ^ carry) << 11;
    } else {
        cpu.eflags_defined &= !0x800;
    }
    result
}

/// EAX the view, EDX its address record; stack: the manager, type, world and
/// index.
fn initialize(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let view = cpu.eax;
    let at = |offset: u32| view.wrapping_add(offset);
    cpu.ecx = ld(cpu, mem, 0x08_5540, cpu.esp.wrapping_add(8))?;
    pushed(cpu, mem, 0x08_5544, cpu.ebx)?;
    pushed(cpu, mem, 0x08_5545, cpu.esi)?;
    cpu.esi = ld(cpu, mem, 0x08_5546, cpu.esp.wrapping_add(0xc))?;
    st(cpu, mem, 0x08_554a, at(4), cpu.esi)?;
    cpu.esi = ld(cpu, mem, 0x08_554d, cpu.esp.wrapping_add(0x14))?;
    st(cpu, mem, 0x08_5551, at(8), cpu.esi)?;
    cpu.eip = 0x08_5554;
    mem.set_u16(at(2), cpu.ecx as u16)?;
    pushed(cpu, mem, 0x08_5558, cpu.edi)?;
    cpu.edi = ld(cpu, mem, 0x08_5559, cpu.edx)?;
    cpu.esi = at(0x14);
    st(cpu, mem, 0x08_555e, cpu.esi, cpu.edi)?;
    let port = ld16(cpu, mem, 0x08_5560, cpu.edx.wrapping_add(4))?;
    set_low16(&mut cpu.edx, port);
    cpu.eip = 0x08_5564;
    mem.set_u16(cpu.esi.wrapping_add(4), port)?;
    cpu.edx = ld(cpu, mem, 0x08_5568, cpu.esp.wrapping_add(0x1c))?;
    cpu.esi = NONE;
    logic_flags(cpu, NONE);
    cpu.ebx = shl(cpu, 1, cpu.ecx);
    st(cpu, mem, 0x08_5576, at(0x1c), cpu.edx)?;
    cpu.edx = 0;
    logic_flags(cpu, 0);
    st(cpu, mem, 0x08_557b, at(0xc), 0)?;
    test8(cpu, cpu.ebx & 0x14);
    for (pc, offset, value) in [
        (0x08_5581, 0x10, NONE),
        (0x08_5584, 0x20, 0),
        (0x08_5587, 0x24, NONE),
        (0x08_558a, 0x28, 0),
        (0x08_558d, 0x2c, 0),
        (0x08_5590, 0x30, NONE),
        (0x08_5593, 0x34, 0),
        (0x08_5596, 0x38, NONE),
        (0x08_5599, 0x3c, NONE),
        (0x08_559c, 0x40, NONE),
    ] {
        st(cpu, mem, pc, at(offset), value)?;
    }
    st8(cpu, mem, 0x08_559f, at(0x78), 0)?;
    if cpu.ebx & 0x14 != 0 {
        st(cpu, mem, 0x08_55a4, at(0x7c), 0)?;
    }
    cpu.ecx = ld(cpu, mem, 0x08_55a7, cpu.esp.wrapping_add(0x14))?;
    if cmp(cpu, cpu.ecx & 0xffff, 2, 16) {
        cpu.edi = popped(cpu, mem, 0x08_55b1)?;
        st(cpu, mem, 0x08_55b2, at(0x80), NONE)?;
        st(cpu, mem, 0x08_55b8, at(0x84), NONE)?;
        cpu.esi = popped(cpu, mem, 0x08_55be)?;
        for (pc, offset) in [
            (0x08_55bf, 0x90),
            (0x08_55c5, 0x94),
            (0x08_55cb, 0x98),
            (0x08_55d1, 0xac),
        ] {
            st(cpu, mem, pc, at(offset), 0)?;
        }
        st8(cpu, mem, 0x08_55d7, at(0x88), 0)?;
        cpu.ebx = popped(cpu, mem, 0x08_55dd)?;
        return ret(cpu, mem, 0x08_55de, 0x10);
    }
    if cmp(cpu, cpu.ecx & 0xffff, 1, 16) {
        st(cpu, mem, 0x08_55e7, at(0xb0), 0)?;
    }
    cpu.edi = popped(cpu, mem, 0x08_55ed)?;
    cpu.esi = popped(cpu, mem, 0x08_55ee)?;
    cpu.ebx = popped(cpu, mem, 0x08_55ef)?;
    ret(cpu, mem, 0x08_55f0, 0x10)
}

/// EDI the view: frees its catch-up buffer and leaves the world.
fn detach(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let view = cpu.edi;
    let at = |offset: u32| view.wrapping_add(offset);
    if pc == DETACH {
        pushed(cpu, mem, 0x08_5600, cpu.ebx)?;
        cpu.ebx = 0;
        logic_flags(cpu, 0);
        let kind = ld16(cpu, mem, 0x08_5603, at(2))?;
        if cmp(cpu, kind.into(), 2, 16) {
            let buffer = ld(cpu, mem, 0x08_560a, at(0x94))?;
            if !cmp(cpu, buffer, 0, 32) {
                pushed(cpu, mem, 0x08_5612, cpu.esi)?;
                st(cpu, mem, 0x08_5613, at(0x9c), 0)?;
                st(cpu, mem, 0x08_5619, at(0xa0), 0)?;
                cpu.esi = ld(cpu, mem, 0x08_561f, at(0x94))?;
                return call(cpu, mem, 0x08_5625, FREE_BUFFER, 0x08_562a);
            }
        }
    } else {
        st(cpu, mem, 0x08_562a, at(0x94), cpu.ebx)?;
        st(cpu, mem, 0x08_5630, at(0x98), cpu.ebx)?;
        cpu.esi = popped(cpu, mem, 0x08_5636)?;
    }
    cpu.eax = ld(cpu, mem, 0x08_5637, at(0xc))?;
    cpu.ecx = ld(cpu, mem, 0x08_563a, at(0x10))?;
    let slot = cpu.eax.wrapping_add(cpu.ecx.wrapping_mul(4));
    st(cpu, mem, 0x08_563d, slot.wrapping_add(0x40), cpu.ebx)?;
    let count = cpu.eax.wrapping_add(0x3c);
    let old = ld(cpu, mem, 0x08_5641, count)?;
    st(cpu, mem, 0x08_5641, count, old.wrapping_sub(1))?;
    let (carry, defined) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    sub_flags(cpu, old, 1, 32);
    cpu.eflags = cpu.eflags & !1 | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | defined;
    st(cpu, mem, 0x08_5644, at(0xc), cpu.ebx)?;
    st(cpu, mem, 0x08_5647, at(0x10), NONE)?;
    cpu.ebx = popped(cpu, mem, 0x08_564e)?;
    ret(cpu, mem, 0x08_564f, 0)
}

/// ECX the view: whether its channel is backed up, true without one.
fn backlogged(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == BACKLOGGED {
        cpu.eax = ld(cpu, mem, 0x08_59b0, cpu.ecx.wrapping_add(0x24))?;
        if !cmp(cpu, cpu.eax, NONE, 32) {
            cpu.ecx = ld(cpu, mem, 0x08_59b8, cpu.ecx.wrapping_add(0x20))?;
            pushed(cpu, mem, 0x08_59bb, 0x2b)?;
            return call(cpu, mem, 0x08_59bd, CHANNEL_BACKLOG, 0x08_59c2);
        }
        set_low8(&mut cpu.eax, 1);
        return ret(cpu, mem, 0x08_59c5, 0);
    }
    ret(cpu, mem, 0x08_59c2, 0)
}

/// Calls `set_view_establishment(0, -1)` on the view in ESI.
fn reset_view(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, resume: u32) -> Step {
    pushed(cpu, mem, pc, NONE)?;
    pushed(cpu, mem, pc + 2, 0)?;
    cpu.ecx = cpu.esi;
    call(cpu, mem, pc + 6, SET_ESTABLISHMENT, resume)
}

/// EAX the view: ends it on a world failure, else sends to a client.
fn update(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == UPDATE {
        pushed(cpu, mem, 0x08_59d0, cpu.esi)?;
        cpu.esi = cpu.eax;
    }
    let view = cpu.esi;
    let at = |offset: u32| view.wrapping_add(offset);
    loop {
        pc = match pc {
            UPDATE => {
                cpu.eax = ld(cpu, mem, 0x08_59d3, at(0x28))?;
                if test(cpu, cpu.eax) {
                    0x08_5a60
                } else if client(cpu, mem, 0x08_59de)? {
                    cpu.eax = ld(cpu, mem, 0x08_59ee, at(8))?;
                    0x08_59f1
                } else {
                    0x08_5a3b
                }
            }
            0x08_59f1 => {
                let failed = ld8(cpu, mem, 0x08_59f1, cpu.eax.wrapping_add(0x3a))?;
                set_low8(&mut cpu.ecx, failed);
                if test8(cpu, cpu.ecx) {
                    return reset_view(cpu, mem, 0x08_59f8, 0x08_5a03);
                }
                let full = ld8(cpu, mem, 0x08_5a0c, cpu.eax.wrapping_add(0x5079))?;
                set_low8(&mut cpu.ecx, full);
                if test8(cpu, cpu.ecx) {
                    return reset_view(cpu, mem, 0x08_5a16, 0x08_5a21);
                }
                let dead = ld8(cpu, mem, 0x08_5a2a, cpu.eax.wrapping_add(0x6064))?;
                set_low8(&mut cpu.ecx, dead);
                if test8(cpu, cpu.ecx) {
                    pushed(cpu, mem, 0x08_5a34, 0xb)?;
                    return call(cpu, mem, 0x08_5a36, KILL, 0x08_5a3b);
                }
                0x08_5a3b
            }
            0x08_5a03 => {
                st(cpu, mem, 0x08_5a03, at(0x28), 9)?;
                0x08_5a3b
            }
            0x08_5a21 => {
                st(cpu, mem, 0x08_5a21, at(0x28), 0xa)?;
                0x08_5a3b
            }
            0x08_5a3b => {
                cpu.eax = ld(cpu, mem, 0x08_5a3b, at(0x28))?;
                if !test(cpu, cpu.eax) && client(cpu, mem, 0x08_5a42)? {
                    cpu.eax = ld(cpu, mem, 0x08_5a52, at(8))?;
                    add_flags(cpu, cpu.eax, 0x6060);
                    cpu.eax = cpu.eax.wrapping_add(0x6060);
                    cpu.esi = popped(cpu, mem, 0x08_5a5a)?;
                    return Ok(TransferAbi::jump(SEND));
                }
                0x08_5a60
            }
            _ => {
                cpu.esi = popped(cpu, mem, 0x08_5a60)?;
                return ret(cpu, mem, 0x08_5a61, 0);
            }
        };
    }
}

/// Whether the view in ESI is of type 3 or 4.
fn client(cpu: &mut CpuAbi, mem: &Guest, pc: u32) -> Result<bool, GuestFault> {
    let kind = ld16(cpu, mem, pc, cpu.esi.wrapping_add(2))?;
    set_low16(&mut cpu.eax, kind);
    Ok(cmp(cpu, kind.into(), 3, 16) || cmp(cpu, kind.into(), 4, 16))
}

/// EAX the view; AL whether the client's join is done.
fn join_finished(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let mut tail = 0x08_5cf5;
    if pc == JOIN_FINISHED {
        pushed(cpu, mem, 0x08_5cb0, cpu.ecx)?;
        pushed(cpu, mem, 0x08_5cb1, cpu.ebx)?;
        cpu.ebx = cpu.eax;
        let kind = ld16(cpu, mem, 0x08_5cb4, cpu.ebx.wrapping_add(2))?;
        set_low16(&mut cpu.ecx, kind);
        set_low8(&mut cpu.eax, 0);
        logic_flags(cpu, 0);
        let three = cmp(cpu, kind.into(), 3, 16);
        st8(cpu, mem, 0x08_5cbe, cpu.esp.wrapping_add(7), 0)?;
        if three || cmp(cpu, kind.into(), 4, 16) {
            return call(cpu, mem, 0x08_5cca, JOIN_IN_PROGRESS, 0x08_5ccf);
        }
        cpu.ecx = ld(cpu, mem, 0x08_5cd8, cpu.ebx.wrapping_add(0x94))?;
        let mut waiting = test(cpu, cpu.ecx);
        if waiting {
            cpu.ecx = ld(cpu, mem, 0x08_5ce2, cpu.ebx.wrapping_add(0xac))?;
            test(cpu, cpu.ecx);
            waiting = cpu.ecx as i32 > 0;
        }
        if !waiting {
            set_low8(&mut cpu.eax, 1);
            tail = 0x08_5cee;
        }
    } else if test8(cpu, cpu.eax) {
        let value = ld8(cpu, mem, 0x08_5cf1, cpu.esp.wrapping_add(7))?;
        set_low8(&mut cpu.eax, value);
    } else {
        set_low8(&mut cpu.eax, 1);
        tail = 0x08_5cd5;
    }
    cpu.ebx = popped(cpu, mem, tail)?;
    cpu.ecx = popped(cpu, mem, tail + 1)?;
    ret(cpu, mem, tail + 2, 0)
}

/// Whether the milliseconds clock is fixed for the frame.
fn fixed(cpu: &mut CpuAbi, mem: &Guest, pc: u32) -> Result<bool, GuestFault> {
    let value = ld8(cpu, mem, pc, FIXED_CLOCK)?;
    set_low8(&mut cpu.eax, value);
    Ok(test8(cpu, cpu.eax))
}

/// ESI the view, BL whether it is blocked: fails it after two seconds.
fn block(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let view = cpu.esi;
    let at = |offset: u32| view.wrapping_add(offset);
    loop {
        pc = match pc {
            BLOCK => {
                let mut start = test8(cpu, cpu.ebx);
                if start {
                    let blocked = ld8(cpu, mem, 0x08_6144, at(0x88))?;
                    set_low8(&mut cpu.eax, blocked);
                    start = !test8(cpu, cpu.eax);
                }
                if !start {
                    0x08_6169
                } else if fixed(cpu, mem, 0x08_614e)? {
                    cpu.eax = ld(cpu, mem, 0x08_6157, FIXED_TIME)?;
                    0x08_6163
                } else {
                    return call(cpu, mem, 0x08_615e, MILLISECONDS, 0x08_6163);
                }
            }
            0x08_6163 => {
                st(cpu, mem, 0x08_6163, at(0x8c), cpu.eax)?;
                0x08_6169
            }
            0x08_6169 => {
                let blocked = test8(cpu, cpu.ebx);
                st8(cpu, mem, 0x08_616b, at(0x88), cpu.ebx as u8)?;
                if !blocked {
                    0x08_61b2
                } else {
                    let now = fixed(cpu, mem, 0x08_6173)?;
                    pushed(cpu, mem, 0x08_617a, cpu.edi)?;
                    cpu.edi = ld(cpu, mem, 0x08_617b, at(0x8c))?;
                    if !now {
                        return call(cpu, mem, 0x08_618a, MILLISECONDS, 0x08_618f);
                    }
                    cpu.eax = ld(cpu, mem, 0x08_6183, FIXED_TIME)?;
                    0x08_618f
                }
            }
            0x08_618f => {
                sub_flags(cpu, cpu.eax, cpu.edi, 32);
                cpu.eax = cpu.eax.wrapping_sub(cpu.edi);
                sub_flags(cpu, cpu.eax, 0x7d0, 32);
                let late = cpu.eax as i32 >= 0x7d0;
                cpu.edi = popped(cpu, mem, 0x08_6196)?;
                if late {
                    cpu.eax = ld(cpu, mem, 0x08_6199, at(0x28))?;
                    if !test(cpu, cpu.eax) {
                        return reset_view(cpu, mem, 0x08_61a0, 0x08_61ab);
                    }
                }
                0x08_61b2
            }
            0x08_61ab => {
                st(cpu, mem, 0x08_61ab, at(0x28), 4)?;
                0x08_61b2
            }
            _ => return ret(cpu, mem, 0x08_61b2, 0),
        };
    }
}

/// ESI the view and the reason on the stack: fails a healthy view.
fn kill(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == KILL {
        cpu.eax = ld(cpu, mem, 0x08_62c0, cpu.esi.wrapping_add(0x28))?;
        if !test(cpu, cpu.eax) {
            return reset_view(cpu, mem, 0x08_62c7, 0x08_62d2);
        }
    } else {
        cpu.eax = ld(cpu, mem, 0x08_62d2, cpu.esp.wrapping_add(4))?;
        st(cpu, mem, 0x08_62d6, cpu.esi.wrapping_add(0x28), cpu.eax)?;
    }
    ret(cpu, mem, 0x08_62d9, 4)
}

/// Stack: the buffer and its view, which lets go of it.
fn deallocated(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == DEALLOCATED {
        pushed(cpu, mem, 0x08_6aa0, cpu.edi)?;
        cpu.edi = ld(cpu, mem, 0x08_6aa1, cpu.esp.wrapping_add(0xc))?;
        let kind = ld16(cpu, mem, 0x08_6aa5, cpu.edi.wrapping_add(2))?;
        if cmp(cpu, kind.into(), 2, 16) {
            cpu.eax = ld(cpu, mem, 0x08_6aac, cpu.edi.wrapping_add(0x94))?;
            if test(cpu, cpu.eax) {
                let buffer = ld(cpu, mem, 0x08_6ab6, cpu.esp.wrapping_add(8))?;
                if cmp(cpu, cpu.eax, buffer, 32) {
                    return call(cpu, mem, 0x08_6abc, CATCHUP_RELEASE, 0x08_6ac1);
                }
            }
        }
    }
    cpu.edi = popped(cpu, mem, 0x08_6ac1)?;
    ret(cpu, mem, 0x08_6ac2, 8)
}

/// Asks for the next entity of the joining peer, after the one in ESI.
fn next_entity(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = ld(cpu, mem, 0x08_6af0, cpu.ebx.wrapping_add(8))?;
    add_flags(cpu, cpu.edi, 0x30);
    cpu.edi = cpu.edi.wrapping_add(0x30);
    cpu.ecx = cpu.esi;
    call(cpu, mem, 0x08_6af8, NEXT_ENTITY, 0x08_6afd)
}

/// EBX the view; AL whether some entity is still to reach the joining peer.
fn join_in_progress(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let found = match pc {
        JOIN_IN_PROGRESS => {
            cpu.ecx = ld(cpu, mem, 0x08_6ad0, cpu.ebx.wrapping_add(8))?;
            let joining = ld8(cpu, mem, 0x08_6ad3, cpu.ecx.wrapping_add(0x39))?;
            set_low8(&mut cpu.edx, joining);
            set_low8(&mut cpu.eax, 0);
            logic_flags(cpu, 0);
            if !test8(cpu, cpu.edx) {
                return ret(cpu, mem, 0x08_6b31, 0);
            }
            cpu.edx = ld(cpu, mem, 0x08_6adc, cpu.ebx.wrapping_add(0xc))?;
            pushed(cpu, mem, 0x08_6adf, cpu.ebp)?;
            cpu.ebp = ld(cpu, mem, 0x08_6ae0, cpu.edx.wrapping_add(4))?;
            pushed(cpu, mem, 0x08_6ae3, cpu.esi)?;
            add_flags(cpu, cpu.ebp, 0x2098);
            cpu.ebp = cpu.ebp.wrapping_add(0x2098);
            cpu.esi = NONE;
            logic_flags(cpu, NONE);
            pushed(cpu, mem, 0x08_6aed, cpu.edi)?;
            return next_entity(cpu, mem);
        }
        0x08_6afd => {
            cpu.esi = cpu.eax;
            if !cmp(cpu, cpu.esi, NONE, 32) {
                cpu.edx = ld(cpu, mem, 0x08_6b04, cpu.ebp.wrapping_add(0x10))?;
                cpu.eax &= 0x3ff;
                logic_flags(cpu, cpu.eax);
                cpu.eax = shl(cpu, cpu.eax, 5);
                let entry = cpu.eax.wrapping_add(cpu.ebp);
                let kind = ld16(cpu, mem, 0x08_6b0f, entry.wrapping_add(0x18))?;
                cpu.ecx = kind as i16 as u32;
                let slot = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4));
                cpu.ecx = ld(cpu, mem, 0x08_6b14, slot.wrapping_add(4))?;
                cpu.edx = ld(cpu, mem, 0x08_6b18, cpu.ecx)?;
                cpu.eax = entry.wrapping_add(0x14);
                pushed(cpu, mem, 0x08_6b1e, cpu.eax)?;
                let target = ld(cpu, mem, 0x08_6b1f, cpu.edx.wrapping_add(0x18))?;
                return call(cpu, mem, 0x08_6b1f, target, 0x08_6b22);
            }
            false
        }
        _ => {
            if !test8(cpu, cpu.eax) {
                return next_entity(cpu, mem);
            }
            true
        }
    };
    let tail = if found { 0x08_6b26 } else { 0x08_6b2c };
    cpu.edi = popped(cpu, mem, tail)?;
    cpu.esi = popped(cpu, mem, tail + 1)?;
    set_low8(&mut cpu.eax, found.into());
    if !found {
        logic_flags(cpu, 0);
    }
    cpu.ebp = popped(cpu, mem, tail + 4)?;
    ret(cpu, mem, tail + 5, 0)
}

/// `rep stosd` over ECX dwords, honouring DF.
fn fill(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Result<(), GuestFault> {
    let step = if cpu.eflags & 0x400 != 0 {
        4u32.wrapping_neg()
    } else {
        4
    };
    while cpu.ecx != 0 {
        st(cpu, mem, pc, cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

/// EDX the view's world state, AL whether it is establishing.
fn establishment(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let base = cpu.edx;
    let at = |offset: u32| base.wrapping_add(offset);
    pushed(cpu, mem, 0x08_6b40, cpu.ecx)?;
    pushed(cpu, mem, 0x08_6b41, cpu.ebx)?;
    let mut tail = 0x08_6b7f;
    cpu.ebx = 0;
    logic_flags(cpu, 0);
    if !cmp(cpu, cpu.eax & 0xff, 0, 8) {
        cpu.eax = ld(cpu, mem, 0x08_6b48, cpu.edx)?;
        cpu.ecx = 1;
        st(cpu, mem, 0x08_6b4f, cpu.esp.wrapping_add(4), 1)?;
        let kind = ld8(cpu, mem, 0x08_6b53, cpu.eax.wrapping_add(2))?;
        set_low8(&mut cpu.ecx, kind);
        cpu.eax = ld(cpu, mem, 0x08_6b56, cpu.esp.wrapping_add(4))?;
        cpu.eax = shl(cpu, cpu.eax, cpu.ecx);
        pushed(cpu, mem, 0x08_6b5c, cpu.edi)?;
        cpu.edi = at(0xc);
        cpu.ecx = 0x1330;
        let listed = test8(cpu, cpu.eax & 0x14);
        cpu.eax = 0;
        logic_flags(cpu, 0);
        if listed {
            fill(cpu, mem, 0x08_6b6b)?;
            st(cpu, mem, 0x08_6b6d, at(0x4ccc), NONE)?;
            st(cpu, mem, 0x08_6b77, at(8), 0)?;
            st8(cpu, mem, 0x08_6b7a, at(5), 1)?;
            cpu.edi = popped(cpu, mem, 0x08_6b7e)?;
        } else {
            tail = 0x08_6b95;
            fill(cpu, mem, 0x08_6b84)?;
            st(cpu, mem, 0x08_6b86, at(8), 0)?;
            cpu.edi = popped(cpu, mem, 0x08_6b89)?;
            st8(cpu, mem, 0x08_6b8a, CATCHING_UP, 1)?;
            st8(cpu, mem, 0x08_6b91, at(6), 1)?;
        }
    } else {
        let five = ld8(cpu, mem, 0x08_6b98, at(5))?;
        if !cmp(cpu, five.into(), 0, 8) {
            st8(cpu, mem, 0x08_6b9d, at(5), 0)?;
        }
        let six = ld8(cpu, mem, 0x08_6ba0, at(6))?;
        if !cmp(cpu, six.into(), 0, 8) {
            tail = 0x08_6bae;
            st8(cpu, mem, 0x08_6ba5, CATCHING_UP, 0)?;
            st8(cpu, mem, 0x08_6bab, at(6), 0)?;
        }
    }
    cpu.ebx = popped(cpu, mem, tail)?;
    cpu.ecx = popped(cpu, mem, tail + 1)?;
    ret(cpu, mem, tail + 2, 0)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    METHODS.iter().map(|m| m.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [
        CHANNEL_BACKLOG,
        SET_ESTABLISHMENT,
        CATCHUP_RELEASE,
        SEND,
        NEXT_ENTITY,
        FREE_BUFFER,
        MILLISECONDS,
    ]
    .into_iter()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let method = METHODS
            .iter()
            .find(|m| m.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown simulation view method at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && method
                    .resumes
                    .iter()
                    .all(|&pc| !dispatch.resume_claimed(pc)),
            "duplicate simulation view method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected simulation view method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            (method.run)(method.entry, cpu, &mut ctx.memory())
        });
        if !method.resumes.is_empty() {
            dispatch.implement_resumes(entry, method.resumes, move |cpu, ctx, pc| {
                (method.run)(pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
