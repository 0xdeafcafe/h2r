//! `biped_find_surface` (`0xdf880`), which finds the surface under a point,
//! and `biped_approximate_surface_index` (`0xdfba0`), which picks the point
//! and the sweep it gives it.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `df880` | `eax` point or 0, `ebx` object or -1, `ecx` `&sweep`, stack: unit, object or -1, depth, six outs or 0, `ret 24` | `al` |
//! | `dfba0` | `edi` unit, stack: two arguments, five outs, `ret 1c` | `al` |

use super::Trap;
use runtime::{CpuAbi, Guest, GuestFault};
use sim_collision_bridge::glue::{add_flags, logic_flags, sub_flags};

use super::Exit;

const OBJECTS: u32 = 0x004e_0300;
/// Pointers to the world's up and zero vectors.
const UP_VECTOR: u32 = 0x0046_87b0;
const ZERO_VECTOR: u32 = 0x0046_87bc;
/// How much of the sweep lies behind the point.
const BEHIND: u32 = 0x0045_dd30;
/// The share of a velocity or normal swept down, and of `up` raised.
const DOWN: u32 = 0x0045_dbcc;
const RAISE: u32 = 0x0045_dc1c;
/// What the collision tests hit.
const COLLISION: u32 = 0x0084_000d;
const COLLISION_STANDING: u32 = 0x0080_0001;
const NONE: u32 = u32::MAX;

const ZF: u32 = 1 << 6;

fn zero(c: &CpuAbi) -> bool {
    c.eflags & ZF != 0
}

fn cmp(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 32);
}

/// `test`, `and` and `xor` at 32 bits.
fn logic(c: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(c, value);
    value
}

/// `test al, al`.
fn test_al(c: &mut CpuAbi) {
    logic_flags(c, c.eax as u8 as i8 as u32);
}

fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
}

fn push(c: &mut CpuAbi, m: &mut Guest, value: u32) -> Result<(), GuestFault> {
    let esp = c.esp.wrapping_sub(4);
    m.set_u32(esp, value)?;
    c.esp = esp;
    Ok(())
}

fn pop(c: &mut CpuAbi, m: &Guest) -> Result<u32, GuestFault> {
    let value = m.u32(c.esp)?;
    c.esp = c.esp.wrapping_add(4);
    Ok(value)
}

fn local(c: &CpuAbi, m: &Guest, off: u32) -> Result<u32, GuestFault> {
    m.u32(c.esp.wrapping_add(off))
}

fn set_local(c: &CpuAbi, m: &mut Guest, off: u32, value: u32) -> Result<(), GuestFault> {
    m.set_u32(c.esp.wrapping_add(off), value)
}

fn field(m: &Guest, base: u32, off: u32) -> Result<u32, GuestFault> {
    m.u32(base.wrapping_add(off))
}

fn low(c: &CpuAbi, r: usize) -> u32 {
    u128::from_le_bytes(c.xmm[r]) as u32
}

/// `movss` from memory: the upper lanes clear.
fn load(c: &mut CpuAbi, m: &Guest, r: usize, at: u32) -> Result<(), GuestFault> {
    c.xmm[r] = u128::from(m.u32(at)?).to_le_bytes();
    Ok(())
}

fn store_local(c: &CpuAbi, m: &mut Guest, r: usize, off: u32) -> Result<(), GuestFault> {
    set_local(c, m, off, low(c, r))
}

type Scalar = fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>;

/// A scalar operation; an unmasked exception leaves the destination alone.
fn ss(c: &mut CpuAbi, pc: u32, op: Scalar, r: usize, source: u32) -> Result<(), Trap> {
    let value =
        op(&mut c.mxcsr, u128::from_le_bytes(c.xmm[r]), source).map_err(|_| Trap::Simd(pc))?;
    c.xmm[r] = value.to_le_bytes();
    Ok(())
}

pub(super) fn find(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    sub_flags(c, c.esp, 0x74, 32);
    c.esp = c.esp.wrapping_sub(0x74);
    logic(c, c.eax);
    push(c, m, c.ebp)?;
    c.ebp = local(c, m, 0x80)?;
    push(c, m, c.edi)?;
    c.edi = c.ecx;
    if c.eax != 0 {
        c.ecx = m.u32(c.eax)?;
        c.edx = field(m, c.eax, 4)?;
        c.eax = field(m, c.eax, 8)?;
        set_local(c, m, 8, c.ecx)?;
        set_local(c, m, 0xc, c.edx)?;
        set_local(c, m, 0x10, c.eax)?;
        return sweep(c, m);
    }
    c.eax = local(c, m, 0x80)?;
    push(c, m, c.esi)?;
    c.esi = c.esp.wrapping_add(0xc);
    m.call(c, 0x000b_9dd0, 0x000d_f8b9).map_err(Into::into)
}

/// Moves the point back along the sweep, scales the sweep by the depth and
/// runs the first test.
fn sweep(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    cmp(c, c.ebx, NONE);
    let at = c.esp;
    load(c, m, 0, BEHIND)?;
    load(c, m, 1, c.edi)?;
    load(c, m, 2, at.wrapping_add(8))?;
    ss(c, 0xdf8cf, simd::mulss, 1, low(c, 0))?;
    ss(c, 0xdf8d3, simd::subss, 2, low(c, 1))?;
    load(c, m, 1, c.edi.wrapping_add(4))?;
    ss(c, 0xdf8dc, simd::mulss, 1, low(c, 0))?;
    store_local(c, m, 2, 8)?;
    load(c, m, 2, at.wrapping_add(0xc))?;
    ss(c, 0xdf8ec, simd::subss, 2, low(c, 1))?;
    load(c, m, 1, c.edi.wrapping_add(8))?;
    ss(c, 0xdf8f5, simd::mulss, 1, low(c, 0))?;
    load(c, m, 0, at.wrapping_add(0x10))?;
    ss(c, 0xdf8ff, simd::subss, 0, low(c, 1))?;
    load(c, m, 1, c.edi)?;
    store_local(c, m, 0, 0x10)?;
    load(c, m, 0, at.wrapping_add(0x88))?;
    ss(c, 0xdf916, simd::mulss, 1, low(c, 0))?;
    store_local(c, m, 1, 0x14)?;
    load(c, m, 1, c.edi.wrapping_add(4))?;
    ss(c, 0xdf925, simd::mulss, 1, low(c, 0))?;
    store_local(c, m, 1, 0x18)?;
    load(c, m, 1, c.edi.wrapping_add(8))?;
    ss(c, 0xdf934, simd::mulss, 1, low(c, 0))?;
    store_local(c, m, 2, 0xc)?;
    store_local(c, m, 1, 0x1c)?;
    m.set_u16(at.wrapping_add(0x44), 0xffff)?;
    if zero(c) {
        return against_object(c, m);
    }
    c.ecx = c.esp.wrapping_add(0x14);
    push(c, m, c.ecx)?;
    c.edx = c.esp.wrapping_add(0xc);
    push(c, m, c.edx)?;
    push(c, m, c.ebx)?;
    c.edi = c.esp.wrapping_add(0x2c);
    c.eax = COLLISION;
    m.call(c, 0x0016_9430, 0x000d_f966).map_err(Into::into)
}

fn against_object(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    cmp(c, c.ebp, NONE);
    if zero(c) {
        return standing(c, m);
    }
    push(c, m, NONE)?;
    push(c, m, NONE)?;
    c.eax = c.esp.wrapping_add(0x1c);
    push(c, m, c.eax)?;
    c.ecx = c.esp.wrapping_add(0x14);
    push(c, m, c.ecx)?;
    push(c, m, c.ebp)?;
    c.edi = c.esp.wrapping_add(0x34);
    c.eax = COLLISION;
    m.call(c, 0x0016_96d0, 0x000d_f990).map_err(Into::into)
}

/// Asks whether the unit stands, before the test against the world.
fn standing(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.eax = local(c, m, 0x80)?;
    m.call(c, 0x000d_df60, 0x000d_f9a4).map_err(Into::into)
}

pub(super) fn find_resume(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x000d_f8b9 => {
            c.esi = pop(c, m)?;
            sweep(c, m)
        }
        0x000d_f966 => {
            test_al(c);
            if zero(c) {
                return against_object(c, m);
            }
            c.eax = c.eax & !0xff | 1;
            answer(c, m)
        }
        0x000d_f990 => {
            test_al(c);
            if zero(c) {
                return standing(c, m);
            }
            c.eax = c.eax & !0xff | 1;
            answer(c, m)
        }
        0x000d_f9a4 => {
            c.edx = c.esp.wrapping_add(0x20);
            push(c, m, c.edx)?;
            push(c, m, NONE)?;
            push(c, m, NONE)?;
            test_al(c);
            c.eax = c.esp.wrapping_add(0x20);
            c.ecx = c.esp.wrapping_add(0x14);
            push(c, m, c.eax)?;
            push(c, m, c.ecx)?;
            let flags = if zero(c) {
                COLLISION
            } else {
                COLLISION_STANDING
            };
            push(c, m, flags)?;
            m.call(c, 0x0016_97c0, 0x000d_f9cc).map_err(Into::into)
        }
        0x000d_f9cc => {
            test_al(c);
            if zero(c) { leave(c, m) } else { answer(c, m) }
        }
        _ => unreachable!("no resume at {pc:#x}"),
    }
}

/// Copies what was hit to the outs that are not null.
fn answer(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    for (out, from) in [(0x94, 0x70), (0x9c, 0x60), (0xa0, 0x68)] {
        word_out(c, m, out, from)?;
    }
    for (out, from) in [(0x8c, 0x28), (0x90, 0x48)] {
        c.ecx = local(c, m, out)?;
        logic(c, c.ecx);
        if c.ecx != 0 {
            for i in 0..3 {
                c.edx = local(c, m, from + 4 * i)?;
                m.set_u32(c.ecx.wrapping_add(4 * i), c.edx)?;
            }
        }
    }
    word_out(c, m, 0x98, 0x5c)?;
    leave(c, m)
}

fn word_out(c: &mut CpuAbi, m: &mut Guest, out: u32, from: u32) -> Result<(), GuestFault> {
    c.ecx = local(c, m, out)?;
    logic(c, c.ecx);
    if c.ecx != 0 {
        c.edx = local(c, m, from)?;
        m.set_u32(c.ecx, c.edx)?;
    }
    Ok(())
}

fn leave(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 0x74);
    m.ret(c, 0x24).map_err(Into::into)
}

pub(super) fn approximate(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    sub_flags(c, c.esp, 0x18, 32);
    c.esp = c.esp.wrapping_sub(0x18);
    c.ecx = m.u32(OBJECTS)?;
    c.edx = field(m, c.ecx, 0x44)?;
    push(c, m, c.ebx)?;
    c.eax = logic(c, c.edi & 0xffff) * 3;
    push(c, m, c.ebp)?;
    c.ebp = local(c, m, 0x3c)?;
    push(c, m, c.esi)?;
    c.esi = field(m, c.edx.wrapping_add(c.eax * 4), 8)?;
    // The point starts at the body's last ground point.
    c.eax = c.esi.wrapping_add(0x368);
    c.ecx = m.u32(c.eax)?;
    c.edx = field(m, c.eax, 4)?;
    c.eax = field(m, c.eax, 8)?;
    set_local(c, m, 0x14, c.eax)?;
    c.eax = field(m, c.esi, 0x12c)?;
    cmp(c, c.eax, NONE);
    set_local(c, m, 0xc, c.ecx)?;
    set_local(c, m, 0x10, c.edx)?;
    if zero(c) {
        return from_body(c, m);
    }
    c.ebx = c.esp.wrapping_add(0x18);
    c.ecx = c.esp.wrapping_add(0xc);
    m.call(c, 0x001f_55e0, 0x000d_fbf3).map_err(Into::into)
}

/// Picks the sweep, and the point, from the body's state.
fn from_body(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    let state = m.u8(c.esi.wrapping_add(0x3dc))?;
    sub_flags(c, u32::from(state), 5, 8);
    if zero(c) {
        load(c, m, 0, DOWN)?;
        for (i, pc) in [(0, 0xdfc11), (1, 0xdfc20), (2, 0xdfc2f)] {
            load(c, m, 1, c.esi.wrapping_add(0x70 + 4 * i))?;
            ss(c, pc, simd::mulss, 1, low(c, 0))?;
            store_local(c, m, 1, 0x18 + 4 * i)?;
        }
        return find_below(c, m);
    }
    c.ecx = logic(c, 0);
    c.ecx = u32::from(m.u16(c.esi.wrapping_add(0x348))?) >> 12;
    logic_flags(c, c.ecx & 1);
    if !zero(c) {
        load(c, m, 1, c.esi.wrapping_add(0x374))?;
        load(c, m, 0, DOWN)?;
        ss(c, 0xdfc5f, simd::mulss, 1, low(c, 0))?;
        store_local(c, m, 1, 0x18)?;
        load(c, m, 1, c.esi.wrapping_add(0x378))?;
        ss(c, 0xdfc71, simd::mulss, 1, low(c, 0))?;
        store_local(c, m, 1, 0x1c)?;
        load(c, m, 1, c.esi.wrapping_add(0x37c))?;
        c.esi = add(c, c.esi, 0x380);
        c.edx = m.u32(c.esi)?;
        c.eax = field(m, c.esi, 4)?;
        c.ecx = field(m, c.esi, 8)?;
        ss(c, 0xdfc91, simd::mulss, 1, low(c, 0))?;
        store_local(c, m, 1, 0x20)?;
        set_local(c, m, 0xc, c.edx)?;
        set_local(c, m, 0x10, c.eax)?;
        set_local(c, m, 0x14, c.ecx)?;
    } else {
        c.edx = m.u32(ZERO_VECTOR)?;
        c.eax = m.u32(c.edx)?;
        c.ecx = field(m, c.edx, 4)?;
        c.edx = field(m, c.edx, 8)?;
        set_local(c, m, 0x18, c.eax)?;
        set_local(c, m, 0x1c, c.ecx)?;
        set_local(c, m, 0x20, c.edx)?;
    }
    c.eax = m.u32(UP_VECTOR)?;
    load(c, m, 0, RAISE)?;
    for (i, mul, add) in [
        (0, 0xdfcd4, 0xdfcd8),
        (1, 0xdfce9, 0xdfced),
        (2, 0xdfcfe, 0xdfd02),
    ] {
        load(c, m, 1, c.eax.wrapping_add(4 * i))?;
        ss(c, mul, simd::mulss, 1, low(c, 0))?;
        let point = local(c, m, 0xc + 4 * i)?;
        ss(c, add, simd::addss, 1, point)?;
        store_local(c, m, 1, 0xc + 4 * i)?;
    }
    find_below(c, m)
}

/// Calls [`find`] with a depth of two.
fn find_below(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.esi = local(c, m, 0x3c)?;
    c.eax = local(c, m, 0x38)?;
    c.ecx = local(c, m, 0x34)?;
    c.edx = local(c, m, 0x30)?;
    c.ebx = local(c, m, 0x2c)?;
    push(c, m, c.ebp)?;
    push(c, m, c.esi)?;
    push(c, m, c.eax)?;
    c.eax = local(c, m, 0x34)?;
    push(c, m, c.ecx)?;
    push(c, m, 0)?;
    push(c, m, c.edx)?;
    push(c, m, 0x4000_0000)?;
    push(c, m, c.eax)?;
    push(c, m, c.edi)?;
    c.ecx = c.esp.wrapping_add(0x3c);
    c.eax = c.esp.wrapping_add(0x30);
    m.call(c, 0x000d_f880, 0x000d_fd41).map_err(Into::into)
}

pub(super) fn approximate_resume(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x000d_fbf3 => {
            test_al(c);
            if zero(c) {
                from_body(c, m)
            } else {
                find_below(c, m)
            }
        }
        0x000d_fd41 => {
            test_al(c);
            if zero(c) {
                c.ecx = local(c, m, 0x34)?;
                c.edx = local(c, m, 0x38)?;
                for out in [c.ecx, c.esi, c.ebp, c.edx] {
                    m.set_u32(out, NONE)?;
                }
            }
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.ebx = pop(c, m)?;
            c.esp = add(c, c.esp, 0x18);
            m.ret(c, 0x1c).map_err(Into::into)
        }
        _ => unreachable!("no resume at {pc:#x}"),
    }
}
