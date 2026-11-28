//! The island's agent pass `0x003173f0` (docs/engine/havok-collide.md,
//! "The agent pass"): thiscall on the island, `(added, n, removed, m)`,
//! `ret 16`, the broadphase pass's last call. A frame replay: the frame,
//! its exception record, the collector's cursors, both copies of the pair
//! array and its regrowth run here; the two pair sorts (`0x00372b50`), the
//! scratch array's constructor and destructor (`0x0030d9a0`, `0x0030da30`),
//! the pair manager's update (`0x003728c0`, which creates and destroys the
//! agents) and the LIFO's free and allocate virtuals stay guest calls,
//! resumed in this frame with retail's registers and stack.
use super::*;
use crate::sim_objects::alu::shl;

pub const GUEST_CALLS: &[u32] = &[SORT, SCRATCH_INIT, UPDATE, SCRATCH_FREE];

pub(super) const SITES: &[u32] = &[0x31742d, 0x317438, 0x31744a, 0x3174b8, 0x317561, 0x317576, 0x3175c2];

const HANDLER: u32 = 0x0037_5d48;
const LIFO: u32 = 0x0048_0118;
const SORT: u32 = 0x372b50;
const SCRATCH_INIT: u32 = 0x30d9a0;
const SCRATCH_FREE: u32 = 0x30da30;
const UPDATE: u32 = 0x3728c0;

/// The island's words: the world, the pair array (`+0x68` storage, `+0x6c`
/// count, `+0x70` capacity with the borrowed bit), and the collector (its
/// object at `+0x1c`, `+0x98` the input, `+0x9c`/`+0xa0` the old pairs'
/// cursor and end, `+0xa4` the new pairs' cursor).
const I_WORLD: u32 = 0x20;
const I_COLLECTOR: u32 = 0x1c;
const I_PAIRS: u32 = 0x68;
const I_PAIR_COUNT: u32 = 0x6c;
const I_PAIR_CAPACITY: u32 = 0x70;
const I_INPUT: u32 = 0x98;
const I_OLD: u32 = 0x9c;
const I_OLD_END: u32 = 0xa0;
const I_NEW: u32 = 0xa4;
/// The world's words: the input source, the filter, the pair manager
/// (`+0x24` its current collector).
const W_INPUT_SOURCE: u32 = 0xcc;
const W_FILTER: u32 = 0xd0;
const W_MANAGER: u32 = 0x138;
const M_COLLECTOR: u32 = 0x24;
const M_OWN_COLLECTOR: u32 = 0x100;

/// `T`, esp after `push ebp`: `T+0x10` the scratch array's storage,
/// `T+0x14` the pair count, `T+0x2c` the scope state, `T+0x34..` the
/// arguments.
fn t(c: &CpuAbi, off: u32) -> u32 {
    c.esp.wrapping_add(off)
}

/// `sar r32, n` (`n` 2..31): CF the last bit out, OF and AF undefined.
fn sar(c: &mut CpuAbi, v: u32, n: u32) -> u32 {
    let r = ((v as i32) >> n) as u32;
    let cf = (v >> (n - 1)) & 1;
    c.eflags = (c.eflags & !ARITH) | status(r, 1 << 31) | cf;
    c.eflags_defined = (c.eflags_defined | ARITH) & !0x810;
    r
}

pub(super) fn run(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Result<TransferAbi> {
    match pc {
        0x3173f0 => {
            c.eax = g.u32(c.fs_base)?;
            push(c, g, u32::MAX)?;
            push(c, g, HANDLER)?;
            push(c, g, c.eax)?;
            g.set_u32(c.fs_base, c.esp)?;
            c.esp = arithmetic(c, c.esp, 0x14, true);
            push(c, g, c.ebx)?;
            c.ebx = g.u32(c.esp.wrapping_add(0x34))?;
            push(c, g, c.esi)?;
            push(c, g, c.edi)?;
            c.edi = g.u32(c.esp.wrapping_add(0x34))?;
            logic(c, c.edi, 1 << 31);
            c.esi = c.ecx;
            if c.edi == 0 {
                logic(c, c.ebx, 1 << 31);
                if c.ebx == 0 {
                    return leave(c, g);
                }
            }
            push(c, g, c.ebp)?;
            c.ebp = g.u32(t(c, 0x34))?;
            push(c, g, c.edi)?;
            push(c, g, c.ebp)?;
            g.call(c, SORT, SITES[0])
        }
        0x31742d => {
            c.eax = g.u32(c.esp.wrapping_add(0x44))?;
            push(c, g, c.ebx)?;
            push(c, g, c.eax)?;
            g.call(c, SORT, SITES[1])
        }
        0x317438 => {
            c.eax = g.u32(c.esi.wrapping_add(I_PAIR_COUNT))?;
            c.esp = arithmetic(c, c.esp, 0x10, false);
            c.eax = arithmetic(c, c.eax, c.edi, false);
            push(c, g, c.eax)?;
            c.ecx = c.esp.wrapping_add(0x14);
            g.call(c, SCRATCH_INIT, SITES[2])
        }
        0x31744a => {
            c.eax = g.u32(c.esi.wrapping_add(I_PAIRS))?;
            c.edx = g.u32(t(c, 0x10))?;
            g.set_u32(c.esi.wrapping_add(I_OLD), c.eax)?;
            c.ecx = g.u32(c.esi.wrapping_add(I_PAIR_COUNT))?;
            c.ecx = shl(c, c.ecx, 4, 32);
            c.ecx = arithmetic(c, c.ecx, c.eax, false);
            c.eax = g.u32(c.esi.wrapping_add(I_WORLD))?;
            g.set_u32(c.esi.wrapping_add(I_OLD_END), c.ecx)?;
            g.set_u32(c.esi.wrapping_add(I_NEW), c.edx)?;
            c.ecx = g.u32(c.eax.wrapping_add(W_INPUT_SOURCE))?;
            g.set_u32(c.esi.wrapping_add(I_INPUT), c.ecx)?;
            c.eax = g.u32(c.eax.wrapping_add(W_MANAGER))?;
            c.ecx = c.esi.wrapping_add(I_COLLECTOR);
            g.set_u32(c.eax.wrapping_add(M_COLLECTOR), c.ecx)?;
            c.eax = g.u32(c.esi.wrapping_add(I_WORLD))?;
            c.ecx = g.u32(c.eax.wrapping_add(W_FILTER))?;
            logic(c, c.ecx, 1 << 31);
            g.set_u32(t(c, 0x2c), 0)?;
            if c.ecx != 0 {
                c.ecx = arithmetic(c, c.ecx, 8, false);
            } else {
                c.ecx = 0;
                logic(c, 0, 1 << 31);
            }
            c.eax = g.u32(c.eax.wrapping_add(W_MANAGER))?;
            push(c, g, c.ecx)?;
            c.ecx = g.u32(c.esp.wrapping_add(0x40))?;
            push(c, g, c.ebx)?;
            push(c, g, c.ecx)?;
            push(c, g, c.edi)?;
            push(c, g, c.ebp)?;
            c.ecx = c.eax;
            g.call(c, UPDATE, SITES[3])
        }
        0x3174b8 => {
            c.edx = g.u32(c.esi.wrapping_add(I_WORLD))?;
            c.eax = g.u32(c.edx.wrapping_add(W_MANAGER))?;
            c.ecx = c.eax.wrapping_add(M_OWN_COLLECTOR);
            g.set_u32(c.eax.wrapping_add(M_COLLECTOR), c.ecx)?;
            // The pairs the update kept after the ones it added.
            c.edx = g.u32(c.esi.wrapping_add(I_OLD))?;
            let end = g.u32(c.esi.wrapping_add(I_OLD_END))?;
            arithmetic(c, c.edx, end, true);
            c.edi = 0x10;
            if c.edx < end {
                loop {
                    c.eax = g.u32(c.esi.wrapping_add(I_OLD))?;
                    c.edx = g.u32(c.eax)?;
                    c.ecx = g.u32(c.esi.wrapping_add(I_NEW))?;
                    g.set_u32(c.ecx, c.edx)?;
                    for k in 1..4 {
                        let v = g.u32(c.eax.wrapping_add(4 * k))?;
                        if k < 3 {
                            c.edx = v;
                        } else {
                            c.eax = v;
                        }
                        g.set_u32(c.ecx.wrapping_add(4 * k), v)?;
                    }
                    c.edx = g.u32(c.esi.wrapping_add(I_NEW))?;
                    c.ecx = g.u32(c.esi.wrapping_add(I_OLD))?;
                    c.edx = arithmetic(c, c.edx, c.edi, false);
                    c.ecx = arithmetic(c, c.ecx, c.edi, false);
                    g.set_u32(c.esi.wrapping_add(I_NEW), c.edx)?;
                    g.set_u32(c.esi.wrapping_add(I_OLD), c.ecx)?;
                    let end = g.u32(c.esi.wrapping_add(I_OLD_END))?;
                    arithmetic(c, c.ecx, end, true);
                    if c.ecx >= end {
                        break;
                    }
                }
            }
            // 0x00317526: the new count; regrow the pair array when its
            // capacity is short.
            c.edx = g.u32(t(c, 0x10))?;
            c.eax = g.u32(c.esi.wrapping_add(I_NEW))?;
            c.ecx = g.u32(c.esi.wrapping_add(I_PAIR_CAPACITY))?;
            c.eax = arithmetic(c, c.eax, c.edx, true);
            c.edx = c.ecx;
            c.eax = sar(c, c.eax, 4);
            c.edx &= 0x7fff_ffff;
            logic(c, c.edx, 1 << 31);
            arithmetic(c, c.edx, c.eax, true);
            g.set_u32(t(c, 0x14), c.eax)?;
            if (c.edx as i32) >= (c.eax as i32) {
                return copy_back(c, g);
            }
            logic(c, c.ecx, 1 << 31);
            if (c.ecx as i32) < 0 {
                return allocate(c, g);
            }
            c.eax = g.u32(c.esi.wrapping_add(I_PAIRS))?;
            c.ecx = g.u32(LIFO)?;
            c.ebx = g.u32(c.ecx)?;
            push(c, g, 0x12)?;
            c.edx = shl(c, c.edx, 4, 32);
            push(c, g, c.edx)?;
            push(c, g, c.eax)?;
            let f = g.u32(c.ebx.wrapping_add(0x14))?;
            g.call(c, f, SITES[4])
        }
        0x317561 => {
            c.eax = g.u32(t(c, 0x14))?;
            allocate(c, g)
        }
        0x317576 => {
            g.set_u32(c.esi.wrapping_add(I_PAIRS), c.eax)?;
            c.eax = g.u32(t(c, 0x14))?;
            g.set_u32(c.esi.wrapping_add(I_PAIR_CAPACITY), c.eax)?;
            copy_back(c, g)
        }
        0x3175c2 => {
            c.ebp = pop(c, g)?;
            leave(c, g)
        }
        _ => unreachable!(),
    }
}

/// `0x00317565`: the pair array's new storage, `vt[+0x10](count * 16,
/// 0x12)`.
fn allocate(c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.ecx = g.u32(LIFO)?;
    c.edx = g.u32(c.ecx)?;
    push(c, g, 0x12)?;
    c.eax = shl(c, c.eax, 4, 32);
    push(c, g, c.eax)?;
    let f = g.u32(c.edx.wrapping_add(0x10))?;
    g.call(c, f, SITES[5])
}

/// `0x00317580`: the scratch pairs back into the island's array, then the
/// scratch array's destructor.
fn copy_back(c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    logic(c, c.eax, 1 << 31);
    c.edx = g.u32(c.esi.wrapping_add(I_PAIRS))?;
    g.set_u32(c.esi.wrapping_add(I_PAIR_COUNT), c.eax)?;
    if (c.eax as i32) > 0 {
        c.ecx = g.u32(t(c, 0x10))?;
        loop {
            c.esi = c.ecx;
            c.ebx = c.edx;
            for k in 0..3 {
                c.ebp = g.u32(c.esi.wrapping_add(4 * k))?;
                g.set_u32(c.ebx.wrapping_add(4 * k), c.ebp)?;
            }
            c.esi = g.u32(c.esi.wrapping_add(0xc))?;
            c.ecx = arithmetic(c, c.ecx, c.edi, false);
            c.edx = arithmetic(c, c.edx, c.edi, false);
            c.eax = step_by(c, c.eax);
            g.set_u32(c.ebx.wrapping_add(0xc), c.esi)?;
            if c.eax == 0 {
                break;
            }
        }
    }
    c.ecx = t(c, 0x10);
    g.set_u32(t(c, 0x2c), u32::MAX)?;
    g.call(c, SCRATCH_FREE, SITES[6])
}

/// `dec` keeps the carry flag.
fn step_by(c: &mut CpuAbi, x: u32) -> u32 {
    let carry = (c.eflags & 1, c.eflags_defined & 1);
    let out = arithmetic(c, x, 1, true);
    c.eflags = (c.eflags & !1) | carry.0;
    c.eflags_defined = (c.eflags_defined & !1) | carry.1;
    out
}

/// `0x003175c3`: esp is S.
fn leave(c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.ecx = g.u32(c.esp.wrapping_add(0x20))?;
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    g.set_u32(c.fs_base, c.ecx)?;
    c.esp = arithmetic(c, c.esp, 0x20, false);
    g.ret(c, 16)
}
