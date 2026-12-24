//! Starting and following impulse sounds: the unit, scripted, unattached and
//! flyby constructors and the trackers that move a playing one.

use super::fx::*;
use super::{Out, Trap, call, ret};
use crate::callback_abi::{imul, pop, push};
use engine::sim_native::{logic_flags, sub_flags};
use ir::SseOp::{self, AddSs, Comiss, Cvtsi2ss, DivSs, MulSs, SubSs, Ucomiss};
use runtime::{CpuAbi, Guest, GuestFault};

const NONE: u32 = u32::MAX;
const ONE: u32 = 0x0045_dbc0;
const ZERO_F: u32 = 0x0045_dbd8;
const TAGS: u32 = 0x004e_3b44;
const GLOBALS: u32 = 0x004e_6380;
const GESTALT: u32 = 0x0051_ebd4;
const SCRIPT_SOUND: u32 = 0x004e_d288;
const TIME: u32 = 0x0051_0c54;
const OBJECTS: u32 = 0x004e_0300;
const PLAYER_UNITS: u32 = 0x004e_8c20;
const ORIGIN: u32 = 0x0046_87a4;
const FORWARD: u32 = 0x0046_87a8;

/// `and reg, 0xffff; shl reg, 4`.
fn row(c: &mut CpuAbi, value: u32) -> u32 {
    let index = logic(c, value & 0xffff);
    shl(c, index, 4)
}

/// `movss dst, [..]` then the scalar instructions `(pc, op, dst, address)`.
fn sse_each(c: &mut CpuAbi, m: &Guest, steps: &[(u32, SseOp, usize, u32)]) -> Result<(), Trap> {
    steps
        .iter()
        .try_for_each(|&(pc, op, register, address)| sse_m(c, m, pc, op, register, address))
}

fn sse_r(c: &mut CpuAbi, pc: u32, op: SseOp, to: usize, from: usize) -> Result<(), Trap> {
    let source = low(c, from);
    sse(c, pc, op, to, source)
}

pub(super) fn unattached(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x18_9400 => {
            sub_esp(c, 0x40);
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.esi = stack(c, m, 0x4c)?;
            push(c, m, c.edi)?;
            c.edi = logic(c, NONE);
            cmp(c, c.esi, NONE);
            store(c, m, 0x10, c.edi)?;
            if c.esi == NONE {
                return unattached_direct(c, m);
            }
            c.eax = stack(c, m, 0x54)?;
            c.ecx = m.u32(TAGS)?;
            c.eax = row(c, c.eax);
            c.edx = m.u32(at(c.eax, c.ecx).wrapping_add(8))?;
            let flags = m.u8(c.edx)?;
            test8(c, flags & 4);
            m.set_u8(at(c.esp, 0xf), 1)?;
            if flags & 4 == 0 {
                c.eax = at(c.esp, 0x10);
                push(c, m, c.eax)?;
                c.ecx = at(c.esp, 0x13);
                push(c, m, c.ecx)?;
                push(c, m, c.esi)?;
                return call(c, m, 0x18_d4f0, 0x18_9446);
            }
            unattached_check(c, m)
        }
        0x18_9446 => {
            c.edi = stack(c, m, 0x10)?;
            unattached_check(c, m)
        }
        0x18_94b1 => unattached_place(c, m),
        _ => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            add_esp(c, 0x40);
            ret(c, m, 0xc)
        }
    }
}

/// `0x18944a`.
fn unattached_check(c: &mut CpuAbi, m: &mut Guest) -> Out {
    let heard = m.u8(at(c.esp, 0xf))?;
    cmp8(c, heard, 1);
    c.eax = low8(c.eax, u8::from(heard == 1));
    if test8(c, c.eax as u8) {
        return unattached_direct(c, m);
    }
    cmp(c, c.edi, NONE);
    c.ebp = m.u32(GLOBALS)?;
    if c.edi != NONE {
        c.edx = c.edi.wrapping_mul(9);
        c.eax = low8(
            c.eax,
            m.u8(at(c.ebp, c.edx.wrapping_mul(8)).wrapping_add(0x8e))?,
        );
        let clear = !test8(c, c.eax as u8);
        c.eax = low8(c.eax, u8::from(clear));
        if test8(c, c.eax as u8) {
            return unattached_direct(c, m);
        }
    }
    c.ecx = stack(c, m, 0x54)?;
    c.eax = m.u32(FORWARD)?;
    push(c, m, c.esi)?;
    push(c, m, c.ecx)?;
    c.ecx = m.u32(0x0046_8788)?;
    c.esi = at(c.esp, 0x2c);
    c.edx = logic(c, NONE);
    m.set_u8(at(c.esp, 0x2d), 0)?;
    call(c, m, 0x18_92a0, 0x18_94b1)
}

/// `0x189474`.
fn unattached_direct(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = stack(c, m, 0x54)?;
    load(c, m, 0, at(c.esp, 0x58))?;
    push(c, m, c.eax)?;
    c.edx = c.ebx;
    call(c, m, 0x18_95f0, 0x18_9486)
}

/// `0x1894b1`: pick the cluster's side of the plane and start the sound.
fn unattached_place(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = m.u32(0x004e_034c)?;
    c.ecx = m.u32(at(c.eax, 0xc0))?;
    logic_flags(c, c.ecx);
    c.eax = if c.ecx != 0 {
        m.u32(at(c.eax, 0xc4))?
    } else {
        zero(c)
    };
    c.eax = m.u32(at(c.eax, 0x14))?;
    cmp(c, c.eax, NONE);
    if c.eax != NONE {
        c.edx = m.u32(TAGS)?;
        c.eax = row(c, c.eax);
        c.ecx = m.u32(at(c.eax, c.edx).wrapping_add(8))?;
        c.eax = c.edi.wrapping_mul(9);
        let base = at(c.ebp, c.eax.wrapping_mul(8));
        load(c, m, 1, at(base, 0xbc))?;
        load(c, m, 0, at(base, 0xc0))?;
        c.eax = at(base, 0x88);
        c.edx = at(c.eax, 0x18);
        c.esi = m.u32(c.edx)?;
        store(c, m, 0x14, c.esi)?;
        c.esi = m.u32(at(c.edx, 4))?;
        c.edx = m.u32(at(c.edx, 8))?;
        load(c, m, 4, at(c.esp, 0x14))?;
        store(c, m, 0x18, c.esi)?;
        load(c, m, 2, at(c.esp, 0x18))?;
        sse_r(c, 0x18_9523, MulSs, 1, 2)?;
        store(c, m, 0x1c, c.edx)?;
        load(c, m, 3, at(c.esp, 0x1c))?;
        sse_r(c, 0x18_9531, MulSs, 0, 3)?;
        sse_r(c, 0x18_9535, AddSs, 1, 0)?;
        load(c, m, 0, at(c.eax, 0x30))?;
        sse_r(c, 0x18_953e, MulSs, 0, 4)?;
        sse_r(c, 0x18_9542, AddSs, 1, 0)?;
        load(c, m, 0, at(c.ebx, 4))?;
        sse_r(c, 0x18_954b, MulSs, 0, 2)?;
        load(c, m, 2, at(c.ebx, 8))?;
        sse_r(c, 0x18_9554, MulSs, 2, 3)?;
        sse_r(c, 0x18_9558, AddSs, 0, 2)?;
        load(c, m, 2, c.ebx)?;
        sse_r(c, 0x18_9560, MulSs, 2, 4)?;
        sse_r(c, 0x18_9564, AddSs, 0, 2)?;
        sse_r(c, 0x18_9568, SubSs, 0, 1)?;
        save(c, m, 0, at(c.esp, 0x10))?;
        fpus(
            c,
            m,
            &[0x18_9572, 0x18_9576, 0x18_9578, 0x18_957e, 0x18_9580],
        )?;
        let near = c.eflags & CF == 0;
        let side = if near {
            Some(8)
        } else {
            let zero = m.u32(ZERO_F)?;
            compare(c, 0x18_9594, Comiss, 0, zero)?;
            above(c).then_some(0)
        };
        match side {
            Some(8) => {
                c.eax = m.u32(at(c.ecx, 8))?;
                store(c, m, 0x40, c.eax)?;
                c.ecx = m.u32(at(c.ecx, 0xc))?;
                store(c, m, 0x44, c.ecx)?;
            }
            Some(_) => {
                c.edx = m.u32(c.ecx)?;
                store(c, m, 0x40, c.edx)?;
                c.eax = m.u32(at(c.ecx, 4))?;
                store(c, m, 0x44, c.eax)?;
            }
            None => {
                c.edx = m.u32(at(c.ecx, 0x10))?;
                store(c, m, 0x40, c.edx)?;
                c.eax = m.u32(at(c.ecx, 0x14))?;
                store(c, m, 0x44, c.eax)?;
            }
        }
        byte_op(c, m, at(c.esp, 0x25), |v| v | 2)?;
    }
    c.ecx = stack(c, m, 0x58)?;
    c.eax = stack(c, m, 0x54)?;
    c.esi = stack(c, m, 0x50)?;
    push(c, m, 0)?;
    push(c, m, NONE)?;
    push(c, m, c.ecx)?;
    c.edx = at(c.esp, 0x30);
    push(c, m, c.edx)?;
    push(c, m, 0)?;
    push(c, m, c.eax)?;
    c.edi = 0x44_4b5c;
    call(c, m, 0x18_9340, 0x18_95de)
}

/// Play a projectile's flyby sound if the listener is beside its path.
pub(super) fn flyby(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x18_97c0 => {
            c.edx = m.u32(GLOBALS)?;
            sub_esp(c, 0x3c);
            push(c, m, c.ebp)?;
            c.ebp = stack(c, m, 0x44)?;
            c.ecx = c.ebp.wrapping_mul(9);
            push(c, m, c.esi)?;
            c.esi = at(c.edx, c.ecx.wrapping_mul(8)).wrapping_add(0x88);
            c.ecx = low8(c.ecx, m.u8(at(c.esi, 6))?);
            c.eax = low8(c.eax, logic8(c, 0));
            if test8(c, c.ecx as u8) {
                c.eax = c.ebp;
                return call(c, m, 0x15_5760, 0x18_97ee);
            }
        }
        0x18_97ee => {
            c.edx = 1;
            c.ecx = c.eax;
            c.edx = shl(c, c.edx, c.ecx);
            if test8(c, c.edx as u8 & 3) {
                c.eax = logic(c, NONE);
                cmp(c, c.ebp, NONE);
                if c.ebp != NONE {
                    c.eax = m.u32(PLAYER_UNITS)?;
                    c.eax = m.u32(at(c.eax, c.ebp.wrapping_mul(4)).wrapping_add(0xc))?;
                }
                let owner = stack(c, m, 0x4c)?;
                cmp(c, owner, c.eax);
                if owner == c.eax {
                    return flyby_missed(c, m);
                }
            }
            c.ebp = stack(c, m, 0x50)?;
            c.eax = c.ebp;
            return call(c, m, 0x21_8d30, 0x18_9822);
        }
        0x18_9822 => return flyby_test(c, m),
        0x18_99f2 => {
            c.eax = at(c.esp, 0x14);
            return call(c, m, 0x18_8dd0, 0x18_99fb);
        }
        0x18_99fb => {
            c.ecx = m.u32(ORIGIN)?;
            c.edx = m.u32(c.ecx)?;
            load(c, m, 0, ONE)?;
            store(c, m, 0x2c, c.eax)?;
            c.eax = m.u32(at(c.ecx, 4))?;
            c.ecx = m.u32(at(c.ecx, 8))?;
            store(c, m, 0x34, c.eax)?;
            c.eax = stack(c, m, 0x54)?;
            store(c, m, 0x30, c.edx)?;
            c.edx = m.u32(c.eax)?;
            c.eax = m.u32(at(c.eax, 4))?;
            store(c, m, 0x3c, c.edx)?;
            push(c, m, c.ebp)?;
            c.edx = at(c.esp, 0x24);
            store(c, m, 0x3c, c.ecx)?;
            store(c, m, 0x44, c.eax)?;
            return call(c, m, 0x18_95f0, 0x18_9a3c);
        }
        _ => {
            c.esi = pop(c, m)?;
            c.eax = low8(c.eax, 1);
            c.ebp = pop(c, m)?;
            add_esp(c, 0x3c);
            return ret(c, m, 0x10);
        }
    }
    flyby_leave(c, m)
}

/// `0x189a46`.
fn flyby_missed(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = low8(c.eax, logic8(c, 0));
    flyby_leave(c, m)
}

fn flyby_leave(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    add_esp(c, 0x3c);
    ret(c, m, 0x10)
}

/// `0x189822`: the listener's offset from the velocity at EDI and the point of
/// closest approach, which the sound plays from.
fn flyby_test(c: &mut CpuAbi, m: &mut Guest) -> Out {
    load(c, m, 1, at(c.edi, 8))?;
    load(c, m, 5, at(c.edi, 4))?;
    load(c, m, 2, at(c.esi, 0x30))?;
    load(c, m, 3, at(c.esi, 0x34))?;
    load(c, m, 4, at(c.esi, 0x38))?;
    sse_each(
        c,
        m,
        &[
            (0x18_983b, SubSs, 2, c.ebx),
            (0x18_983f, SubSs, 3, at(c.ebx, 4)),
            (0x18_9844, SubSs, 4, at(c.ebx, 8)),
        ],
    )?;
    save(c, m, 0, at(c.esp, 0x48))?;
    load(c, m, 0, c.edi)?;
    sse_r(c, 0x18_9853, MulSs, 5, 5)?;
    movaps(c, 6, 1);
    sse_r(c, 0x18_985a, MulSs, 6, 1)?;
    sse_r(c, 0x18_985e, AddSs, 5, 6)?;
    xorps(c, 6);
    sse_r(c, 0x18_9865, MulSs, 0, 0)?;
    sse_r(c, 0x18_9869, AddSs, 5, 0)?;
    let zero_value = low(c, 6);
    compare(c, 0x18_986d, Ucomiss, 5, zero_value)?;
    let moving = unordered_or_unequal(c);
    save(c, m, 2, at(c.esp, 0x14))?;
    save(c, m, 3, at(c.esp, 0x18))?;
    save(c, m, 4, at(c.esp, 0x1c))?;
    if moving {
        load(c, m, 6, c.edi)?;
        load(c, m, 7, at(c.edi, 8))?;
        sse_r(c, 0x18_9891, MulSs, 6, 2)?;
        sse_r(c, 0x18_9895, MulSs, 1, 4)?;
        sse_r(c, 0x18_9899, AddSs, 1, 6)?;
        load(c, m, 6, at(c.edi, 4))?;
        sse_r(c, 0x18_98a2, MulSs, 6, 3)?;
        sse_r(c, 0x18_98a6, AddSs, 1, 6)?;
        load(c, m, 6, at(c.edi, 4))?;
        sse_r(c, 0x18_98af, DivSs, 1, 5)?;
        load(c, m, 5, c.edi)?;
        sse_r(c, 0x18_98b7, MulSs, 5, 1)?;
        sse_r(c, 0x18_98bb, MulSs, 6, 1)?;
        sse_r(c, 0x18_98bf, MulSs, 7, 1)?;
        sse_r(c, 0x18_98c3, SubSs, 2, 5)?;
        sse_r(c, 0x18_98c7, SubSs, 3, 6)?;
        sse_r(c, 0x18_98cb, SubSs, 4, 7)?;
        save(c, m, 2, at(c.esp, 8))?;
        save(c, m, 3, at(c.esp, 0xc))?;
        save(c, m, 4, at(c.esp, 0x10))?;
    } else {
        c.ecx = stack(c, m, 0x14)?;
        c.edx = stack(c, m, 0x18)?;
        c.eax = stack(c, m, 0x1c)?;
        store(c, m, 8, c.ecx)?;
        load(c, m, 2, at(c.esp, 8))?;
        store(c, m, 0xc, c.edx)?;
        load(c, m, 3, at(c.esp, 0xc))?;
        store(c, m, 0x10, c.eax)?;
        load(c, m, 4, at(c.esp, 0x10))?;
        movaps(c, 5, 6);
        movaps(c, 7, 6);
    }
    load(c, m, 1, at(c.edi, 8))?;
    sse_r(c, 0x18_9918, MulSs, 1, 7)?;
    load(c, m, 7, at(c.edi, 4))?;
    sse_r(c, 0x18_9921, MulSs, 7, 6)?;
    load(c, m, 6, c.edi)?;
    sse_r(c, 0x18_9929, AddSs, 1, 7)?;
    sse_r(c, 0x18_992d, MulSs, 6, 5)?;
    sse_r(c, 0x18_9931, AddSs, 1, 6)?;
    let limit = m.u32(ZERO_F)?;
    compare(c, 0x18_9935, Comiss, 1, limit)?;
    if c.eflags & CF != 0 {
        return flyby_missed(c, m);
    }
    load(c, m, 6, at(c.edi, 4))?;
    load(c, m, 5, at(c.edi, 8))?;
    movaps(c, 7, 6);
    sse_r(c, 0x18_994f, MulSs, 7, 6)?;
    movaps(c, 6, 5);
    sse_r(c, 0x18_9956, MulSs, 6, 5)?;
    sse_r(c, 0x18_995a, AddSs, 7, 6)?;
    sse_r(c, 0x18_995e, AddSs, 7, 0)?;
    let along = low(c, 1);
    compare(c, 0x18_9962, Comiss, 7, along)?;
    if !above(c) {
        return flyby_missed(c, m);
    }
    movaps(c, 0, 4);
    sse_r(c, 0x18_996e, MulSs, 0, 4)?;
    movaps(c, 1, 3);
    sse_r(c, 0x18_9975, MulSs, 1, 3)?;
    sse_r(c, 0x18_9979, AddSs, 0, 1)?;
    movaps(c, 1, 2);
    sse_r(c, 0x18_9980, MulSs, 1, 2)?;
    sse_r(c, 0x18_9984, AddSs, 0, 1)?;
    load(c, m, 1, at(c.esp, 0x48))?;
    movaps(c, 2, 1);
    sse_r(c, 0x18_9991, MulSs, 2, 1)?;
    let distance = low(c, 0);
    compare(c, 0x18_9995, Comiss, 2, distance)?;
    save(c, m, 0, at(c.esp, 0x4c))?;
    if !above(c) {
        return flyby_missed(c, m);
    }
    fpu(c, m, 0x18_99a4)?;
    c.eax = m.u32(at(c.edi, 8))?;
    fpu(c, m, 0x18_99ab)?;
    c.ecx = m.u32(c.edi)?;
    c.edx = m.u32(at(c.edi, 4))?;
    store(c, m, 0x1c, c.eax)?;
    c.eax = at(c.esp, 0x14);
    store(c, m, 0x14, c.ecx)?;
    store(c, m, 0x18, c.edx)?;
    fpus(
        c,
        m,
        &[
            0x18_99c2, 0x18_99c4, 0x18_99c8, 0x18_99ca, 0x18_99cd, 0x18_99d1, 0x18_99d5, 0x18_99d7,
        ],
    )?;
    fpus(
        c,
        m,
        &[
            0x18_99da, 0x18_99de, 0x18_99e2, 0x18_99e4, 0x18_99e7, 0x18_99eb,
        ],
    )?;
    call(c, m, 0x03_0bf0, 0x18_99f2)
}

/// Place a scripted sound relative to the first local player's listener.
pub(super) fn scripted_3d(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x18_9b20 => {
            c.ecx = m.u32(PLAYER_UNITS)?;
            sub_esp(c, 0x30);
            c.edx = logic(c, NONE);
            c.eax = zero(c);
            c.ecx = add(c, c.ecx, 0xc);
            push(c, m, c.esi)?;
            loop {
                let unit = m.u32(c.ecx)?;
                cmp(c, unit, NONE);
                if unit != NONE {
                    c.edx = c.eax;
                    break;
                }
                c.eax = inc(c, c.eax);
                c.ecx = add(c, c.ecx, 4);
                cmp(c, c.eax, 4);
                if c.eax as i32 >= 4 {
                    break;
                }
            }
            c.ecx = m.u32(GLOBALS)?;
            c.eax = c.edx.wrapping_mul(9);
            c.esi = at(c.ecx, c.eax.wrapping_mul(8)).wrapping_add(0x88);
            c.eax = low8(c.eax, m.u8(at(c.esi, 6))?);
            if !test8(c, c.eax as u8) {
                return scripted_3d_leave(c, m);
            }
            fpu(c, m, 0x18_9b5f)?;
            c.eax = m.u32(TAGS)?;
            fpu(c, m, 0x18_9b68)?;
            c.edx = c.edi;
            c.edx = row(c, c.edx);
            fpu(c, m, 0x18_9b79)?;
            c.eax = m.u32(at(c.edx, c.eax).wrapping_add(8))?;
            let flags = m.u8(at(c.eax, 1))?;
            test8(c, flags & 4);
            fpus(c, m, &[0x18_9b83, 0x18_9b85, 0x18_9b89, 0x18_9b8b])?;
            if c.eflags & ZF == 0 {
                c.ecx = low16(c.ecx, sx8(m.u8(at(c.eax, 2))?) as u16);
                push(c, m, c.ecx)?;
                return call(c, m, 0x22_1810, 0x18_9b9c);
            }
            c.edx = sx16(m.u16(at(c.eax, 6))?);
            c.eax = m.u32(GESTALT)?;
            c.edx = imul(c, c.edx, 0x38);
            c.ecx = m.u32(at(c.eax, 4))?;
            load(c, m, 2, at(c.edx, c.ecx))?;
            scripted_3d_offset(c, m)
        }
        0x18_9b9c => {
            load(c, m, 2, at(c.eax, 0x18))?;
            scripted_3d_offset(c, m)
        }
        0x18_9c83 => {
            c.edx = m.u32(ORIGIN)?;
            store(c, m, 0x1c, c.eax)?;
            c.eax = m.u32(c.edx)?;
            c.ecx = m.u32(at(c.edx, 4))?;
            c.edx = m.u32(at(c.edx, 8))?;
            store(c, m, 0x28, c.edx)?;
            c.edx = at(c.esp, 0x10);
            c.esi = at(c.esp, 0x2c);
            store(c, m, 0x20, c.eax)?;
            store(c, m, 0x24, c.ecx)?;
            call(c, m, 0x11_bed0, 0x18_9cae)
        }
        0x18_9cae => {
            load(c, m, 0, at(c.esp, 0x3c))?;
            push(c, m, c.edi)?;
            c.edx = at(c.esp, 0x14);
            call(c, m, 0x18_95f0, 0x18_9cbe)
        }
        _ => scripted_3d_leave(c, m),
    }
}

fn scripted_3d_leave(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esi = pop(c, m)?;
    add_esp(c, 0x30);
    ret(c, m, 8)
}

/// `0x189bb7`: transform the angle's offset by the listener's matrix.
fn scripted_3d_offset(c: &mut CpuAbi, m: &mut Guest) -> Out {
    load(c, m, 3, at(c.esi, 8))?;
    let one = m.u32(ONE)?;
    compare(c, 0x18_9bbc, Ucomiss, 3, one)?;
    let scaled = unordered_or_unequal(c);
    movaps(c, 0, 2);
    sse_m(c, m, 0x18_9bca, MulSs, 0, at(c.esp, 4))?;
    movaps(c, 1, 2);
    sse_m(c, m, 0x18_9bd3, MulSs, 1, at(c.esp, 8))?;
    sse_m(c, m, 0x18_9bd9, MulSs, 2, ZERO_F)?;
    if scaled {
        sse_r(c, 0x18_9be3, MulSs, 0, 3)?;
        sse_r(c, 0x18_9be7, MulSs, 1, 3)?;
        sse_r(c, 0x18_9beb, MulSs, 2, 3)?;
    }
    load(c, m, 3, at(c.esi, 0x24))?;
    load(c, m, 4, at(c.esi, 0x18))?;
    sse_r(c, 0x18_9bf9, MulSs, 3, 2)?;
    c.eax = m.u32(FORWARD)?;
    sse_r(c, 0x18_9c02, MulSs, 4, 1)?;
    sse_r(c, 0x18_9c06, AddSs, 3, 4)?;
    load(c, m, 4, at(c.esi, 0xc))?;
    sse_r(c, 0x18_9c0f, MulSs, 4, 0)?;
    sse_r(c, 0x18_9c13, AddSs, 3, 4)?;
    sse_m(c, m, 0x18_9c17, AddSs, 3, at(c.esi, 0x30))?;
    load(c, m, 4, at(c.esi, 0x1c))?;
    save(c, m, 3, at(c.esp, 0x10))?;
    load(c, m, 3, at(c.esi, 0x28))?;
    sse_r(c, 0x18_9c2c, MulSs, 3, 2)?;
    sse_r(c, 0x18_9c30, MulSs, 4, 1)?;
    sse_r(c, 0x18_9c34, AddSs, 3, 4)?;
    load(c, m, 4, at(c.esi, 0x10))?;
    sse_r(c, 0x18_9c3d, MulSs, 4, 0)?;
    sse_r(c, 0x18_9c41, AddSs, 3, 4)?;
    sse_m(c, m, 0x18_9c45, AddSs, 3, at(c.esi, 0x34))?;
    save(c, m, 3, at(c.esp, 0x14))?;
    load(c, m, 3, at(c.esi, 0x2c))?;
    sse_r(c, 0x18_9c55, MulSs, 3, 2)?;
    load(c, m, 2, at(c.esi, 0x20))?;
    sse_r(c, 0x18_9c5e, MulSs, 2, 1)?;
    load(c, m, 1, at(c.esi, 0x14))?;
    sse_r(c, 0x18_9c67, AddSs, 3, 2)?;
    sse_r(c, 0x18_9c6b, MulSs, 1, 0)?;
    sse_r(c, 0x18_9c6f, AddSs, 3, 1)?;
    sse_m(c, m, 0x18_9c73, AddSs, 3, at(c.esi, 0x38))?;
    save(c, m, 3, at(c.esp, 0x18))?;
    call(c, m, 0x18_8dd0, 0x18_9c83)
}

/// Start a scripted line: claim its row and hand it to the unit or the mixer.
pub(super) fn scripted_new(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x18_9cd0 => {
            sub_esp(c, 0xa0);
            push(c, m, c.ebp)?;
            c.ebp = stack(c, m, 0xa8)?;
            cmp(c, c.ebp, NONE);
            if c.ebp == NONE {
                return scripted_silent(c, m);
            }
            push(c, m, c.ebp)?;
            call(c, m, 0x18_9ee0, 0x18_9ced)
        }
        0x18_9ced => {
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                return scripted_silent(c, m);
            }
            c.ecx = m.u32(SCRIPT_SOUND)?;
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            c.esi = stack(c, m, 0xc8)?;
            c.eax = shl(c, c.eax, 4);
            logic_flags(c, c.esi);
            c.ebx = at(c.eax, c.ecx).wrapping_add(0x128);
            let wanted = c.esi != 0;
            push(c, m, c.edi)?;
            store(c, m, 0x14, c.ebx)?;
            if wanted {
                c.edx = at(c.ebx, 0xc);
                c.eax = c.ebp;
                return call(c, m, 0x20_b3c0, 0x18_9d22);
            }
            scripted_describe(c, m)
        }
        0x18_9d22 => {
            save(c, m, 0, c.esi)?;
            scripted_describe(c, m)
        }
        0x18_9dde => {
            store(c, m, 0x84, c.eax)?;
            c.eax = at(c.ebx, 0xc);
            store(c, m, 0x94, c.eax)?;
            push(c, m, c.ebp)?;
            c.eax = at(c.esp, 0x44);
            store(c, m, 0x94, c.esi)?;
            store(c, m, 0x90, 0x44_4b3c)?;
            call(c, m, 0x18_9fe0, 0x18_9e0b)
        }
        0x18_9e0b => {
            c.esi = c.eax;
            scripted_record(c, m)
        }
        0x18_9e2f => {
            c.edx = stack(c, m, 0x40)?;
            push(c, m, c.esi)?;
            push(c, m, c.ebp)?;
            c.esi = at(c.esp, 0x20);
            c.eax = at(c.esp, 0x50);
            c.ecx = at(c.esp, 0x74);
            call(c, m, 0x18_92a0, 0x18_9e46)
        }
        0x18_9e46 => {
            c.ebx = stack(c, m, 0x14)?;
            scripted_attach(c, m)
        }
        0x18_9e6c => {
            c.ebx = low8(c.ebx, m.u8(at(c.esp, 0x17))?);
            c.ecx = stack(c, m, 0xc0)?;
            push(c, m, c.eax)?;
            c.eax = zero(c);
            let set = test8(c, c.ebx as u8);
            c.ebx = stack(c, m, 0xc0)?;
            c.eax = low8(c.eax, u8::from(set));
            push(c, m, c.ecx)?;
            c.edx = at(c.esp, 0x24);
            push(c, m, c.edx)?;
            c.edi = 0x44_4b3c;
            c.esi = c.ebx;
            c.eax = inc(c, c.eax);
            push(c, m, c.eax)?;
            push(c, m, c.ebp)?;
            call(c, m, 0x18_9340, 0x18_9e9b)
        }
        0x18_9e9b => {
            c.esi = c.eax;
            cmp(c, c.esi, NONE);
            if c.esi != NONE {
                cmp(c, c.ebx, NONE);
                if c.ebx != NONE {
                    push(c, m, c.esi)?;
                    push(c, m, c.ebp)?;
                    return call(c, m, 0x10_9220, 0x18_9eae);
                }
            }
            c.ebx = stack(c, m, 0x14)?;
            scripted_record(c, m)
        }
        _ => {
            c.ebx = stack(c, m, 0x14)?;
            scripted_record(c, m)
        }
    }
}

/// `0x189d26`.
fn scripted_describe(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = m.u32(TAGS)?;
    c.edx = c.ebp;
    c.edx = row(c, c.edx);
    c.ecx = m.u32(at(c.edx, c.eax).wrapping_add(8))?;
    c.eax = sx16(m.u16(at(c.ecx, 6))?);
    c.edx = m.u32(GESTALT)?;
    c.eax = imul(c, c.eax, 0x38);
    c.eax = add(c, c.eax, m.u32(at(c.edx, 4))?);
    c.ecx = low8(c.ecx, m.u8(at(c.eax, 0x28))?);
    c.eax = add(c, c.eax, 0x28);
    c.edi = zero(c);
    let mut spatial = false;
    if test8(c, c.ecx as u8 & 7) {
        c.edi = c.eax;
        logic_flags(c, c.edi);
        if c.edi != 0 {
            let flags = m.u8(c.edi)?;
            test8(c, flags & 1);
            m.set_u8(at(c.esp, 0x13), 1)?;
            spatial = flags & 1 != 0;
        }
    }
    if !spatial {
        m.set_u8(at(c.esp, 0x13), 0)?;
    }
    load(c, m, 0, at(c.esp, 0xbc))?;
    xorps(c, 1);
    let scale = low(c, 0);
    compare(c, 0x18_9d78, Comiss, 1, scale)?;
    let mut clamp = above(c);
    if !clamp {
        load(c, m, 1, ONE)?;
        let limit = low(c, 1);
        compare(c, 0x18_9d85, Comiss, 0, limit)?;
        clamp = above(c);
    }
    if clamp {
        movaps(c, 0, 1);
        save(c, m, 0, at(c.esp, 0xbc))?;
    }
    c.esi = stack(c, m, 0xb8)?;
    cmp(c, c.esi, NONE);
    if c.esi == NONE {
        c.eax = low8(c.eax, m.u8(at(c.esp, 0x13))?);
        if !test8(c, c.eax as u8) {
            c.eax = stack(c, m, 0xc8)?;
            c.esi = zero(c);
            m.set_u8(at(c.esp, 0x42), 0)?;
            m.set_u16(at(c.esp, 0x40), 0x400)?;
            m.set_u8(at(c.esp, 0x43), 0)?;
            save(c, m, 0, at(c.esp, 0x44))?;
            store(c, m, 0x48, c.esi)?;
            store(c, m, 0x88, NONE)?;
            return call(c, m, 0x18_d5b0, 0x18_9dde);
        }
    }
    cmp(c, c.esi, NONE);
    m.set_u8(at(c.esp, 0x19), 0)?;
    if c.esi != NONE {
        push(c, m, 1)?;
        push(c, m, 0x400_0095)?;
        push(c, m, c.esi)?;
        c.ecx = low8(c.ecx, logic8(c, 0));
        c.ebx = at(c.esp, 0x4c);
        return call(c, m, 0x0b_8d30, 0x18_9e2f);
    }
    scripted_attach(c, m)
}

/// `0x189e4a`.
fn scripted_attach(c: &mut CpuAbi, m: &mut Guest) -> Out {
    logic_flags(c, c.edi);
    c.eax = low8(c.eax, m.u8(at(c.esp, 0x19))?);
    let flags = if c.edi != 0 {
        c.eax as u8 | 1
    } else {
        c.eax as u8 & 0xfe
    };
    c.eax = low8(c.eax, logic8(c, flags));
    m.set_u8(at(c.esp, 0x19), c.eax as u8)?;
    c.eax = stack(c, m, 0xc8)?;
    c.ebx = add(c, c.ebx, 0xc);
    push(c, m, c.ebx)?;
    call(c, m, 0x18_d5b0, 0x18_9e6c)
}

/// `0x189eb2`: remember the sound on its row.
fn scripted_record(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop(c, m)?;
    m.set_u32(at(c.ebx, 8), c.esi)?;
    cmp(c, c.esi, NONE);
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    if c.eflags & ZF == 0 {
        return scripted_leave(c, m);
    }
    scripted_silent(c, m)
}

/// `0x189ebd`: no sound, so report no length.
fn scripted_silent(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = stack(c, m, 0xc0)?;
    logic_flags(c, c.eax);
    if c.eax != 0 {
        xorps(c, 0);
        save(c, m, 0, c.eax)?;
    }
    scripted_leave(c, m)
}

fn scripted_leave(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ebp = pop(c, m)?;
    add_esp(c, 0xa0);
    ret(c, m, 0x1c)
}

/// Find the script row playing the tag at `[esp+4]`, or claim a free one.
pub(super) fn scripted_create(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x18_9ee0 => {
            sub_esp(c, 0xc);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.ebx = logic(c, NONE);
            push(c, m, c.edi)?;
            c.edi = m.u32(SCRIPT_SOUND)?;
            c.ebp = zero(c);
            store(c, m, 0x10, c.ebx)?;
            c.esi = zero(c);
            scan_rows(c, m)
        }
        0x18_9f24 => {
            c.edi = m.u32(SCRIPT_SOUND)?;
            c.ebx = c.ebp;
            if next_row(c) {
                return scan_rows(c, m);
            }
            claim_row(c, m)
        }
        0x18_9f46 => {
            c.eax = m.u32(TIME)?;
            c.ecx = sx16(m.u16(at(c.eax, 2))?);
            sse(c, 0x18_9f4f, Cvtsi2ss, 1, c.ecx)?;
            sse_r(c, 0x18_9f53, MulSs, 1, 0)?;
            save(c, m, 1, at(c.esp, 0x14))?;
            fpus(c, m, &[0x18_9f5d, 0x18_9f61])?;
            c.ecx = stack(c, m, 0x18)?;
            c.edx = m.u32(at(c.esi, c.edi).wrapping_add(0x12c))?;
            c.edx = add(c, c.edx, c.ecx);
            let now = m.u32(at(c.eax, 8))?;
            cmp(c, c.edx, now);
            if signed_le(c.edx, now) {
                store(c, m, 0x10, c.ebp)?;
            }
            if next_row(c) {
                return scan_rows(c, m);
            }
            claim_row(c, m)
        }
        _ => {
            c.edx = m.u32(TIME)?;
            c.eax = m.u32(at(c.edx, 8))?;
            c.ecx = stack(c, m, 0x20)?;
            m.set_u32(at(c.esi, 4), c.eax)?;
            m.set_u32(c.esi, c.ecx)?;
            m.set_u8(at(c.esi, 0xe), 0)?;
            row_leave(c, m)
        }
    }
}

/// Advance the scan; true while rows remain.
fn next_row(c: &mut CpuAbi) -> bool {
    c.esi = add(c, c.esi, 0x10);
    c.ebp = inc(c, c.ebp);
    cmp(c, c.esi, 0x100);
    (c.esi as i32) < 0x100
}

/// `0x189f00`.
fn scan_rows(c: &mut CpuAbi, m: &mut Guest) -> Out {
    loop {
        c.eax = m.u32(at(c.esi, c.edi).wrapping_add(0x128))?;
        let wanted = stack(c, m, 0x20)?;
        cmp(c, c.eax, wanted);
        if c.eax == wanted {
            c.eax = low8(c.eax, m.u8(at(c.esi, c.edi).wrapping_add(0x136))?);
            if !test8(c, c.eax as u8) {
                c.ebx = m.u32(at(c.esi, c.edi).wrapping_add(0x130))?;
                return call(c, m, 0x12_6360, 0x18_9f24);
            }
            c.ebx = c.ebp;
        } else {
            let free = stack(c, m, 0x10)?;
            cmp(c, free, NONE);
            if free == NONE {
                cmp(c, c.eax, NONE);
                if c.eax != NONE {
                    c.edx = at(c.esi, c.edi).wrapping_add(0x134);
                    return call(c, m, 0x20_b3c0, 0x18_9f46);
                }
                store(c, m, 0x10, c.ebp)?;
            }
        }
        if !next_row(c) {
            return claim_row(c, m);
        }
    }
}

/// `0x189f8b`.
fn claim_row(c: &mut CpuAbi, m: &mut Guest) -> Out {
    cmp(c, c.ebx, NONE);
    if c.ebx == NONE {
        c.eax = stack(c, m, 0x10)?;
        cmp(c, c.eax, c.ebx);
        if c.eax == c.ebx {
            return row_leave(c, m);
        }
        c.ebx = c.eax;
    }
    c.eax = c.ebx;
    c.eax = shl(c, c.eax, 4);
    c.esi = at(c.eax, c.edi).wrapping_add(0x128);
    c.eax = stack(c, m, 0x20)?;
    push(c, m, 0)?;
    c.ecx = at(c.esi, 0xc);
    push(c, m, c.ecx)?;
    call(c, m, 0x20_b140, 0x18_9fb5)
}

fn row_leave(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.eax = c.ebx;
    c.ebx = pop(c, m)?;
    add_esp(c, 0xc);
    ret(c, m, 4)
}

/// Build an impulse's request from the source at `EAX` and queue it.
pub(super) fn impulse_new(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x18_9fe0 => impulse_request(c, m),
        0x18_a087 => impulse_queue(c, m),
        0x18_a111 => {
            c.esi = c.eax;
            cmp(c, c.esi, NONE);
            if c.esi == NONE {
                return impulse_done(c, m);
            }
            c.ecx = low16(c.ecx, sx8(m.u8(at(c.ebp, 2))?) as u16);
            push(c, m, c.ecx)?;
            call(c, m, 0x22_1810, 0x18_a127)
        }
        _ => {
            c.eax = low16(c.eax, m.u16(at(c.eax, 8))?);
            c.edx = low8(c.edx, c.eax as u8);
            c.edx = low8(c.edx, shr8(c, c.edx as u8, 1));
            if !test8(c, c.edx as u8 & 1) {
                return impulse_done(c, m);
            }
            c.eax = low8(c.eax, shr8(c, c.eax as u8, 2));
            if !test8(c, c.eax as u8 & 1) {
                return impulse_done(c, m);
            }
            impulse_time(c, m)
        }
    }
}

fn impulse_request(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = stack(c, m, 4)?;
    sub_esp(c, 0xa8);
    push(c, m, c.ebx)?;
    c.ebx = c.eax;
    c.eax = logic(c, NONE);
    cmp(c, c.ecx, NONE);
    if c.ecx == NONE {
        return impulse_leave(c, m);
    }
    c.eax = m.u32(TAGS)?;
    c.edx = m.u32(at(c.ebx, 0x4c))?;
    c.ecx = row(c, c.ecx);
    c.ecx = m.u32(at(c.ecx, c.eax).wrapping_add(8))?;
    store(c, m, 4, c.ecx)?;
    c.ecx = low8(c.ecx, m.u8(at(c.ebx, 3))?);
    c.ecx = low8(c.ecx, logic8(c, c.ecx as u8 & 0xf));
    c.ecx = low8(c.ecx, neg8(c, c.ecx as u8));
    c.eax = c.edx;
    push(c, m, c.ebp)?;
    c.ebp = m.u32(at(c.ebx, 0x48))?;
    // `sbb ecx, ecx` spreads the NEG's carry.
    let carry = c.eflags & CF;
    sub_flags(c, 0, carry, 32);
    c.ecx = 0_u32.wrapping_sub(carry);
    c.ecx = logic(c, c.ecx & 2);
    c.ecx = inc(c, c.ecx);
    sub_flags(c, 0, c.eax, 32);
    let carry = c.eflags & CF;
    sub_flags(c, 0, carry, 32);
    c.eax = 0_u32.wrapping_sub(carry);
    c.eax = logic(c, c.eax & 0x20);
    c.eax = add(c, c.eax, 5);
    cmp(c, c.ebp, NONE);
    c.eax = if c.ebp != NONE {
        logic(c, c.eax | 8)
    } else {
        logic(c, c.eax & !8)
    };
    push(c, m, c.esi)?;
    let marker = m.u32(at(c.ebx, 0x44))?;
    cmp(c, marker, NONE);
    c.eax = if marker != NONE {
        logic(c, c.eax | 0x100)
    } else {
        logic(c, c.eax & !0x100)
    };
    push(c, m, c.edi)?;
    store(c, m, 0x1c, c.ecx)?;
    store(c, m, 0x18, c.eax)?;
    c.eax = m.u32(at(c.ebx, 0x44))?;
    c.ecx = 0x11;
    c.esi = c.ebx;
    c.edi = at(c.esp, 0x24);
    copy(c, m)?;
    store(c, m, 0x68, c.ebp)?;
    c.ebp = stack(c, m, 0x10)?;
    store(c, m, 0x70, c.edx)?;
    c.edx = low16(c.edx, sx8(m.u8(at(c.ebp, 2))?) as u16);
    store(c, m, 0xb0, c.eax)?;
    push(c, m, c.edx)?;
    call(c, m, 0x22_1810, 0x18_a087)
}

/// `0x18a087`.
fn impulse_queue(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = low8(c.eax, m.u8(at(c.eax, 0xa))?);
    c.eax = low8(c.eax, shr8(c, c.eax as u8, 7));
    if test8(c, c.eax as u8 & 1) {
        let flags = m.u8(at(c.ebp, 1))?;
        if !test8(c, flags & 1) {
            byte_op(c, m, at(c.esp, 0x25), |v| v | 8)?;
        }
    }
    c.esi = m.u32(at(c.ebx, 0x50))?;
    logic_flags(c, c.esi);
    if c.esi != 0 {
        c.ecx = 0xa;
        c.edi = at(c.esp, 0x74);
        copy(c, m)?;
        m.set_u16(at(c.esp, 0xa4), 0x28)?;
    } else {
        m.set_u16(at(c.esp, 0xa4), 0)?;
    }
    c.eax = m.u32(at(c.ebx, 0x54))?;
    logic_flags(c, c.eax);
    let present = c.eax != 0;
    c.edi = pop(c, m)?;
    if present && listed(c, m, 1)? && listed(c, m, 0)? {
        c.ebx = m.u32(at(c.ebx, 0x54))?;
        c.eax = stack(c, m, 0x14)?;
        c.ecx = low16(c.ecx, sx8(m.u8(c.ebx)?) as u16);
        c.edx = low16(c.edx, sx8(m.u8(at(c.ebx, 1))?) as u16);
        c.eax = logic(c, c.eax | 0x400);
        store(c, m, 0x14, c.eax)?;
        m.set_u16(at(c.esp, 0xb0), c.ecx as u16)?;
        m.set_u16(at(c.esp, 0xb2), c.edx as u16)?;
    }
    c.eax = stack(c, m, 0xb8)?;
    push(c, m, c.eax)?;
    c.eax = at(c.esp, 0x18);
    call(c, m, 0x21_d110, 0x18_a111)
}

/// `cmp byte [eax+offset], -1`: whether the byte names something.
fn listed(c: &mut CpuAbi, m: &Guest, offset: u32) -> Result<bool, GuestFault> {
    let byte = m.u8(at(c.eax, offset))?;
    cmp8(c, byte, 0xff);
    Ok(byte != 0xff)
}

/// `0x18a13b`: remember when the longest dialogue ends.
fn impulse_time(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = m.u32(TIME)?;
    c.ecx = sx16(m.u16(at(c.eax, 2))?);
    let length = m.u32(at(c.ebp, 0x10))?;
    sse(c, 0x18_a144, Cvtsi2ss, 0, length)?;
    sse_m(c, m, 0x18_a149, MulSs, 0, 0x0045_dc70)?;
    sse(c, 0x18_a151, Cvtsi2ss, 1, c.ecx)?;
    sse_r(c, 0x18_a155, MulSs, 0, 1)?;
    save(c, m, 0, at(c.esp, 0xc))?;
    fpus(c, m, &[0x18_a15f, 0x18_a163])?;
    c.edx = m.u32(at(c.eax, 8))?;
    c.eax = stack(c, m, 0x10)?;
    c.eax = at(c.edx, c.eax).wrapping_add(0xa);
    c.edx = m.u32(SCRIPT_SOUND)?;
    c.ecx = m.u32(at(c.edx, 0x20))?;
    cmp(c, c.eax, c.ecx);
    if c.eax as i32 > c.ecx as i32 {
        c.ecx = c.eax;
    }
    m.set_u32(at(c.edx, 0x20), c.ecx)?;
    let mut counts = m.u8(at(c.esp, 0x21))?;
    let mut extend = test8(c, counts & 1);
    if !extend {
        c.ecx = stack(c, m, 0x20)?;
        c.ecx = shr(c, c.ecx, 0xb);
        extend = test8(c, c.ecx as u8 & 1);
    }
    if !extend {
        counts = m.u8(at(c.esp, 0x23))?;
        extend = !test8(c, counts & 0xf);
    }
    if extend {
        c.ecx = m.u32(at(c.edx, 0x24))?;
        cmp(c, c.eax, c.ecx);
        if signed_le(c.eax, c.ecx) {
            c.eax = c.ecx;
        }
        m.set_u32(at(c.edx, 0x24), c.eax)?;
    }
    impulse_done(c, m)
}

fn impulse_done(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = c.esi;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    impulse_leave(c, m)
}

fn impulse_leave(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ebx = pop(c, m)?;
    add_esp(c, 0xa8);
    ret(c, m, 4)
}

/// Where a scripted impulse is now, turned by its mouth's angle.
pub(super) fn track_scripted(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x18_c250 {
        push(c, m, c.ebx)?;
        c.ebx = stack(c, m, 8)?;
        cmp(c, c.ebx, NONE);
        push(c, m, c.esi)?;
        c.esi = stack(c, m, 0x18)?;
        push(c, m, c.edi)?;
        c.edi = stack(c, m, 0x14)?;
        if c.ebx != NONE {
            c.eax = stack(c, m, 0x18)?;
            push(c, m, c.esi)?;
            push(c, m, c.eax)?;
            push(c, m, c.edi)?;
            push(c, m, c.ebx)?;
            return call(c, m, 0x18_c3b0, 0x18_c271);
        }
        c.eax = low8(c.eax, 1);
    } else if test8(c, c.eax as u8) {
        c.eax = low8(c.eax, 1);
    }
    cmp(c, c.ebx, NONE);
    if c.ebx == NONE || test8(c, c.eax as u8) {
        cone(c, m)?;
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    ret(c, m, 0x10)
}

/// `0x18c284`: swing the source's forward vector by the permutation's angle.
fn cone(c: &mut CpuAbi, m: &mut Guest) -> Result<(), Trap> {
    c.ecx = m.u32(TAGS)?;
    c.edi = row(c, c.edi);
    c.edx = m.u32(at(c.edi, c.ecx).wrapping_add(8))?;
    c.ecx = sx16(m.u16(at(c.edx, 6))?);
    c.edx = m.u32(GESTALT)?;
    c.ecx = imul(c, c.ecx, 0x38);
    c.ecx = add(c, c.ecx, m.u32(at(c.edx, 4))?);
    c.edx = low8(c.edx, m.u8(at(c.ecx, 0x28))?);
    c.ecx = add(c, c.ecx, 0x28);
    if !test8(c, c.edx as u8 & 7) {
        return Ok(());
    }
    logic_flags(c, c.ecx);
    if c.ecx == 0 || !test8(c, c.edx as u8 & 1) {
        return Ok(());
    }
    byte_op(c, m, c.esi, |v| v | 1)?;
    c.edx = m.u32(ORIGIN)?;
    c.edi = m.u32(c.edx)?;
    c.eax = at(c.esi, 0x1c);
    m.set_u32(c.eax, c.edi)?;
    c.edi = m.u32(at(c.edx, 4))?;
    m.set_u32(at(c.eax, 4), c.edi)?;
    c.edx = m.u32(at(c.edx, 8))?;
    m.set_u32(at(c.eax, 8), c.edx)?;
    c.edx = m.u32(FORWARD)?;
    c.edi = m.u32(c.edx)?;
    c.eax = at(c.esi, 0xc);
    c.esi = c.eax;
    m.set_u32(c.esi, c.edi)?;
    c.edi = m.u32(at(c.edx, 4))?;
    m.set_u32(at(c.esi, 4), c.edi)?;
    c.edx = m.u32(at(c.edx, 8))?;
    m.set_u32(at(c.esi, 8), c.edx)?;
    fpus(c, m, &[0x18_c2fe, 0x18_c301])?;
    load(c, m, 0, at(c.eax, 4))?;
    load(c, m, 2, c.eax)?;
    load(c, m, 3, c.eax)?;
    load(c, m, 5, c.eax)?;
    fpus(c, m, &[0x18_c314, 0x18_c318])?;
    c.ecx = m.u32(0x0046_87b0)?;
    fpu(c, m, 0x18_c321)?;
    sse_m(c, m, 0x18_c323, MulSs, 0, at(c.ecx, 8))?;
    load(c, m, 1, at(c.ecx, 4))?;
    sse_each(
        c,
        m,
        &[
            (0x18_c32d, MulSs, 1, at(c.eax, 8)),
            (0x18_c332, MulSs, 2, at(c.ecx, 8)),
            (0x18_c337, MulSs, 3, at(c.ecx, 4)),
        ],
    )?;
    load(c, m, 4, at(c.esp, 0x1c))?;
    sse_r(c, 0x18_c342, SubSs, 1, 0)?;
    load(c, m, 0, c.ecx)?;
    sse_m(c, m, 0x18_c34a, MulSs, 0, at(c.eax, 8))?;
    sse_r(c, 0x18_c34f, SubSs, 2, 0)?;
    load(c, m, 0, at(c.eax, 4))?;
    sse_m(c, m, 0x18_c358, MulSs, 0, c.ecx)?;
    sse_r(c, 0x18_c35c, SubSs, 0, 3)?;
    sse_r(c, 0x18_c360, MulSs, 1, 4)?;
    sse_r(c, 0x18_c364, MulSs, 2, 4)?;
    sse_r(c, 0x18_c368, MulSs, 0, 4)?;
    fpu(c, m, 0x18_c36c)?;
    load(c, m, 3, at(c.esp, 0x10))?;
    sse_r(c, 0x18_c376, MulSs, 5, 3)?;
    sse_r(c, 0x18_c37a, AddSs, 5, 1)?;
    load(c, m, 1, at(c.eax, 4))?;
    sse_r(c, 0x18_c383, MulSs, 1, 3)?;
    sse_m(c, m, 0x18_c387, MulSs, 3, at(c.eax, 8))?;
    sse_r(c, 0x18_c38c, AddSs, 1, 2)?;
    sse_r(c, 0x18_c390, AddSs, 0, 3)?;
    save(c, m, 5, c.eax)?;
    save(c, m, 1, at(c.eax, 4))?;
    save(c, m, 0, at(c.eax, 8))?;
    c.eax = low8(c.eax, 1);
    Ok(())
}

/// Where an object's impulse is now: its marker, facing and cluster.
pub(super) fn track_object(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x18_c3b0 => {
            sub_esp(c, 0x18);
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            c.esi = stack(c, m, 0x24)?;
            push(c, m, c.edi)?;
            push(c, m, NONE)?;
            c.eax = c.esi;
            c.ebx = low8(c.ebx, logic8(c, 0));
            call(c, m, 0x0b_adc0, 0x18_c3c5)
        }
        0x18_c3c5 => {
            c.edi = c.eax;
            logic_flags(c, c.edi);
            if c.edi == 0 {
                return object_gone(c, m);
            }
            c.ecx = c.esi;
            call(c, m, 0x0b_9ce0, 0x18_c3d6)
        }
        0x18_c3d6 => {
            if test8(c, c.eax as u8) {
                return object_gone(c, m);
            }
            c.eax = low8(c.eax, m.u8(at(c.edi, 0x10a))?);
            c.eax = low8(c.eax, shr8(c, c.eax as u8, 2));
            if test8(c, c.eax as u8 & 1) {
                c.ecx = stack(c, m, 0x2c)?;
                c.edx = m.u32(TAGS)?;
                c.ecx = row(c, c.ecx);
                c.eax = m.u32(at(c.ecx, c.edx).wrapping_add(8))?;
                c.ecx = low16(c.ecx, sx8(m.u8(at(c.eax, 2))?) as u16);
                push(c, m, c.ecx)?;
                return call(c, m, 0x22_1810, 0x18_c40d);
            }
            object_location(c, m)
        }
        0x18_c40d => {
            c.edx = zero(c);
            c.edx = low16(c.edx, m.u16(at(c.eax, 0xa))?);
            c.edx = shr(c, c.edx, 0xb);
            if test8(c, c.edx as u8 & 1) {
                return object_gone(c, m);
            }
            object_location(c, m)
        }
        0x18_c42a => {
            let cluster = m.u16(at(c.esp, 0x14))?;
            sub_flags(c, cluster.into(), 0xffff, 16);
            if cluster == 0xffff {
                return object_gone(c, m);
            }
            c.edi = stack(c, m, 0x30)?;
            c.eax = c.esi;
            c.eax = logic(c, c.eax & 0xffff);
            push(c, m, c.ebp)?;
            c.ebp = c.eax.wrapping_mul(3);
            c.eax = m.u32(OBJECTS)?;
            c.ecx = m.u32(at(c.eax, 0x44))?;
            c.eax = low8(c.eax, m.u8(c.edi)?);
            c.ebp = shl(c, c.ebp, 2);
            cmp8(c, c.eax as u8, 0xff);
            c.edx = u32::from(m.u8(at(c.ecx, c.ebp).wrapping_add(3))?);
            store(c, m, 0x10, c.edx)?;
            c.eax = if (c.eax as u8) < 0xff {
                u32::from(c.eax as u8)
            } else {
                zero(c)
            };
            push(c, m, c.eax)?;
            c.eax = c.esi;
            call(c, m, 0x0b_8bd0, 0x18_c46e)
        }
        0x18_c46e => {
            c.ebx = stack(c, m, 0x38)?;
            c.esi = c.eax;
            c.edx = at(c.ebx, 0xc);
            c.eax = at(c.edi, 4);
            push(c, m, c.esi)?;
            call(c, m, 0x14_2570, 0x18_c480)
        }
        0x18_c480 => object_facing(c, m),
        0x18_c513 => {
            c.edi = stack(c, m, 0x2c)?;
            m.set_u32(at(c.ebx, 0x18), c.eax)?;
            push(c, m, 0)?;
            c.ecx = at(c.ebx, 0x1c);
            c.eax = c.edi;
            call(c, m, 0x0b_a1d0, 0x18_c526)
        }
        0x18_c526 => {
            c.esi = stack(c, m, 0x10)?;
            c.eax = 1;
            c.ecx = c.esi;
            c.eax = shl(c, c.eax, c.ecx);
            if test8(c, c.eax as u8 & 3) {
                c.ecx = c.edi;
                return call(c, m, 0x11_b930, 0x18_c53e);
            }
            cmp(c, c.esi, 7);
            if c.esi == 7 {
                c.ecx = m.u32(OBJECTS)?;
                c.edx = m.u32(at(c.ecx, 0x44))?;
                c.ebp = m.u32(at(c.edx, c.ebp).wrapping_add(8))?;
                c.ebp = low16(c.ebp, m.u16(at(c.ebp, 0x1da))?);
                sub_flags(c, c.ebp & 0xffff, 0xffff, 16);
                if c.ebp & 0xffff != 0xffff {
                    return call(c, m, 0x12_5360, 0x18_c57f);
                }
            }
            object_store(c, m)
        }
        0x18_c53e => {
            if !test8(c, c.eax as u8) {
                return object_store(c, m);
            }
            c.edx = at(c.ebx, 0xc);
            c.esi = at(c.esp, 0x14);
            call(c, m, 0x11_bed0, 0x18_c552)
        }
        0x18_c552 => object_store(c, m),
        0x18_c57f => {
            logic_flags(c, c.eax);
            if c.eax != 0 {
                c.ecx = low8(c.ecx, m.u8(at(c.eax, 6))?);
                if test8(c, c.ecx as u8) {
                    c.eax = sx16(m.u16(at(c.eax, 4))?);
                    sub_flags(c, c.eax & 0xffff, 0xffff, 16);
                    store(c, m, 0x34, c.eax)?;
                    if c.eax & 0xffff != 0xffff {
                        c.esi = m.u32(0x004e_0348)?;
                        c.edi = sx16(c.ebp as u16);
                        c.ecx = c.esi;
                        return call(c, m, 0x24_9e20, 0x18_c5a8);
                    }
                }
            }
            object_store(c, m)
        }
        0x18_c5a8 => {
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                c.ecx = sx16(m.u16(at(c.esp, 0x34))?);
                push(c, m, c.eax)?;
                c.edx = c.esi;
                return call(c, m, 0x24_9e60, 0x18_c5ba);
            }
            object_store(c, m)
        }
        0x18_c5ba => {
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                c.edx = m.u32(at(c.esi, 0x220))?;
                c.edx = m.u32(at(c.edx, 0xc))?;
                c.ecx = u32::from(c.ebp as u16);
                c.ecx = sx16(m.u16(at(c.edx, c.ecx.wrapping_mul(2)))?);
                c.ecx = c.ecx.wrapping_mul(9);
                c.edx = at(c.eax, c.ecx.wrapping_mul(2));
                c.eax = m.u32(at(c.esi, 0x60))?;
                c.ecx = low16(c.ecx, m.u16(at(c.eax, c.edx.wrapping_mul(2)))?);
                m.set_u16(at(c.esp, 0x18), c.ecx as u16)?;
            }
            object_store(c, m)
        }
        _ => {
            c.edx = low8(c.edx, m.u8(at(c.ebx, 3))?);
            c.edx = low8(c.edx, logic8(c, c.edx as u8 ^ c.eax as u8));
            c.eax = low8(c.eax, m.u8(at(c.ebx, 3))?);
            c.ebp = pop(c, m)?;
            c.edx = low8(c.edx, logic8(c, c.edx as u8 & 0xf));
            c.edi = pop(c, m)?;
            c.eax = low8(c.eax, logic8(c, c.eax as u8 ^ c.edx as u8));
            m.set_u8(at(c.ebx, 3), c.eax as u8)?;
            c.esi = pop(c, m)?;
            c.eax = low8(c.eax, 1);
            c.ebx = pop(c, m)?;
            add_esp(c, 0x18);
            ret(c, m, 0x10)
        }
    }
}

fn object_gone(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.eax = low8(c.eax, c.ebx as u8);
    c.ebx = pop(c, m)?;
    add_esp(c, 0x18);
    ret(c, m, 0x10)
}

/// `0x18c41f`.
fn object_location(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = at(c.esp, 0x10);
    c.ecx = c.esi;
    call(c, m, 0x0b_a300, 0x18_c42a)
}

/// `0x18c480`: turn the marker offset by the object's matrix at ESI.
fn object_facing(c: &mut CpuAbi, m: &mut Guest) -> Out {
    load(c, m, 1, at(c.edi, 0x14))?;
    load(c, m, 2, at(c.edi, 0x18))?;
    load(c, m, 3, at(c.esi, 0x1c))?;
    load(c, m, 4, at(c.esi, 0x10))?;
    load(c, m, 0, at(c.edi, 0x10))?;
    for (column, pcs) in [
        (
            0_u32,
            [0x18_c499, 0x18_c49d, 0x18_c4a1, 0x18_c4aa, 0x18_c4ae],
        ),
        (4, [0x18_c4c2, 0x18_c4c6, 0x18_c4ca, 0x18_c4d3, 0x18_c4d7]),
    ] {
        if column != 0 {
            load(c, m, 4, at(c.esi, 0x14))?;
            save(c, m, 3, at(c.esp, 0x1c))?;
            load(c, m, 3, at(c.esi, 0x20))?;
        }
        sse_r(c, pcs[0], MulSs, 3, 2)?;
        sse_r(c, pcs[1], MulSs, 4, 1)?;
        sse_r(c, pcs[2], AddSs, 3, 4)?;
        load(c, m, 4, at(c.esi, 4 + column))?;
        sse_r(c, pcs[3], MulSs, 4, 0)?;
        sse_r(c, pcs[4], AddSs, 3, 4)?;
    }
    save(c, m, 3, at(c.esp, 0x20))?;
    load(c, m, 3, at(c.esi, 0x24))?;
    sse_r(c, 0x18_c4e6, MulSs, 3, 2)?;
    load(c, m, 2, at(c.esi, 0x18))?;
    sse_r(c, 0x18_c4ef, MulSs, 2, 1)?;
    load(c, m, 1, at(c.esi, 0xc))?;
    sse_r(c, 0x18_c4f8, AddSs, 3, 2)?;
    sse_r(c, 0x18_c4fc, MulSs, 1, 0)?;
    sse_r(c, 0x18_c500, AddSs, 3, 1)?;
    c.eax = at(c.esp, 0x1c);
    save(c, m, 3, at(c.esp, 0x24))?;
    call(c, m, 0x18_8dd0, 0x18_c513)
}

/// `0x18c5e1`: store the cluster and the object's location.
fn object_store(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = stack(c, m, 0x18)?;
    c.ecx = stack(c, m, 0x2c)?;
    c.edx = stack(c, m, 0x14)?;
    m.set_u32(at(c.ebx, 0x2c), c.eax)?;
    c.eax = low8(c.eax, m.u8(at(c.ebx, 3))?);
    push(c, m, 0)?;
    push(c, m, c.ecx)?;
    c.ecx = stack(c, m, 0x38)?;
    c.eax = low8(c.eax, sar8(c, c.eax as u8, 4));
    m.set_u32(at(c.ebx, 0x28), c.edx)?;
    call(c, m, 0x18_d4b0, 0x18_c605)
}

/// Keep a talking unit's mouth and its permutation's subtitle current.
pub(super) fn update_unit(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x18_c720 => {
            c.ecx = m.u32(TAGS)?;
            c.eax = c.edi;
            c.eax = logic(c, c.eax & 0xffff);
            push(c, m, c.ebp)?;
            c.ebp = stack(c, m, 0x10)?;
            c.eax = shl(c, c.eax, 4);
            push(c, m, c.esi)?;
            c.esi = m.u32(at(c.eax, c.ecx).wrapping_add(8))?;
            let flags = m.u8(at(c.esi, 1))?;
            if !test8(c, flags & 2) {
                c.edx = low16(c.edx, sx8(m.u8(at(c.esi, 2))?) as u16);
                push(c, m, c.edx)?;
                return call(c, m, 0x22_1810, 0x18_c74f);
            }
        }
        0x18_c74f => {
            c.eax = low8(c.eax, m.u8(at(c.eax, 8))?);
            c.eax = low8(c.eax, shr8(c, c.eax as u8, 1));
            if test8(c, c.eax as u8 & 1) {
                c.eax = low16(c.eax, m.u16(at(c.esi, 0xe))?);
                sub_flags(c, c.eax & 0xffff, 0xffff, 16);
                if c.eax & 0xffff != 0xffff {
                    c.ecx = m.u32(GESTALT)?;
                    push(c, m, c.ebx)?;
                    c.ebx = sx16(c.eax as u16);
                    c.eax = m.u32(at(c.ecx, 0x54))?;
                    c.ebx = imul(c, c.ebx, 0x2c);
                    c.ebx = add(c, c.ebx, c.eax);
                    if c.ebx == 0 {
                        c.ebx = pop(c, m)?;
                    } else {
                        c.ecx = at(c.ebx, 8);
                        c.eax = 2;
                        return call(c, m, 0x12_de70, 0x18_c78f);
                    }
                }
            }
        }
        0x18_c78f => {
            let mut wanted = test8(c, c.eax as u8);
            if !wanted {
                let lines = m.u32(c.ebx)?;
                cmp(c, lines, 0);
                wanted = lines as i32 > 0;
            }
            if wanted {
                return unit_line(c, m);
            }
            c.ebx = pop(c, m)?;
        }
        0x18_c7db => {
            c.eax = stack(c, m, 0x10)?;
            return call(c, m, 0x18_c9b0, 0x18_c7e4);
        }
        0x18_c7e4 => {
            c.edx = sx16(m.u16(at(c.ebx, 8))?);
            c.ecx = stack(c, m, 0x1c)?;
            c.ebx = m.u32(at(c.esi, 0x2c))?;
            c.eax = stack(c, m, 0x10)?;
            c.edx = add(c, c.edx, c.ebp);
            push(c, m, c.ecx)?;
            c.edx = shl(c, c.edx, 4);
            c.edx = add(c, c.edx, c.ebx);
            push(c, m, c.edx)?;
            push(c, m, c.edi)?;
            push(c, m, c.eax)?;
            return call(c, m, 0x18_ca20, 0x18_c803);
        }
        _ => c.ebx = pop(c, m)?,
    }
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    ret(c, m, 0x10)
}

/// `0x18c798`.
fn unit_line(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = sx16(m.u16(at(c.esi, 8))?);
    c.edx = stack(c, m, 0x14)?;
    c.esi = m.u32(GESTALT)?;
    c.ecx = m.u32(at(c.esi, 0x24))?;
    load(c, m, 0, at(c.esp, 0x1c))?;
    sse_m(c, m, 0x18_c7af, MulSs, 0, 0x0045_dcfc)?;
    c.eax = add(c, c.eax, c.edx);
    c.eax = c.eax.wrapping_mul(3);
    c.ebx = at(c.ecx, c.eax.wrapping_mul(4));
    save(c, m, 0, at(c.esp, 0x18))?;
    fpus(c, m, &[0x18_c7c5, 0x18_c7c9])?;
    c.eax = stack(c, m, 0x14)?;
    push(c, m, c.eax)?;
    c.ecx = c.ebp;
    c.eax = c.edi;
    call(c, m, 0x21_8e50, 0x18_c7db)
}
