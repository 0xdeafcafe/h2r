//! A new projectile's state, its speed scale and its spin.

use super::cpu::*;
use runtime::{CpuAbi, Guest, TransferAbi};

const OBJECTS: u32 = 0x4e_0300;
const TAGS: u32 = 0x4e_3b44;
const ONE: u32 = 0x45_dbc0;
const EPSILON: u32 = 0x45_dbdc;
const GAME: u32 = 0x4e_6948;
const TICKS: u32 = 0x51_0c54;
const RANDOM: u32 = 0x4e_7408;
const STRUCTURE: u32 = 0x4e_0348;

pub(super) fn velocity_multiplier(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(TAGS)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.edx = g.u32(at(at(c.eax, c.ecx), 8))?;
    c.eax = g.u32(at(c.edx, 0xbc))?;
    c.eax >>= 0xa;
    c.ecx = 1;
    test8(c, c.ecx & c.eax);
    if equal(c) {
        load_ss(c, g, 0, ONE)?;
        return g.ret(c, 4).map_err(Into::into);
    }
    let team = g.u32(at(c.esp, 4))?;
    cmp(c, team, u32::MAX);
    if !equal(c) {
        load_ss(c, g, 0, 0x43_ff08)?;
        return g.ret(c, 4).map_err(Into::into);
    }
    c.eax = g.u32(GAME)?;
    let mode = g.u32(at(c.eax, 8))?;
    cmp(c, mode, c.ecx);
    if equal(c) {
        c.ecx = sx16(half(g, at(c.eax, 0x132))?);
    }
    g.set_u32(at(c.esp, 4), 0xa)?;
    Ok(TransferAbi::jump(0x1e_96a0))
}

pub(super) fn angular_velocity(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x10);
    c.ecx = g.u32(OBJECTS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    c.eax = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    c.ecx = at(c.eax, 0x94);
    copy(g, &mut c.edx, c.ecx, at(c.esp, 4))?;
    c.edx = g.u32(at(c.ecx, 4))?;
    c.ecx = g.u32(at(c.ecx, 8))?;
    g.set_u32(at(c.esp, 0xc), c.ecx)?;
    fld(c, g, (0xfbd6e, 0x144), at(c.esp, 0xc))?;
    fmul(c, g, (0xfbd72, 0x04c), at(c.esp, 0xc))?;
    g.set_u32(at(c.esp, 8), c.edx)?;
    fld(c, g, (0xfbd7a, 0x144), at(c.esp, 8))?;
    load_ss(c, g, 2, ONE)?;
    fmul(c, g, (0xfbd86, 0x04c), at(c.esp, 8))?;
    faddp(c, (0xfbd8a, 0x6c1))?;
    fld(c, g, (0xfbd8c, 0x144), at(c.esp, 4))?;
    fmul(c, g, (0xfbd90, 0x04c), at(c.esp, 4))?;
    faddp(c, (0xfbd94, 0x6c1))?;
    fsqrt(c, (0xfbd96, 0x1fa))?;
    fst(c, g, (0xfbd98, 0x114), c.esp)?;
    fabs(c, (0xfbd9b, 0x1e1))?;
    fld(c, g, (0xfbd9d, 0x105), EPSILON)?;
    fcompi(c, (0xfbda3, 0x7f1))?;
    fdrop(c, (0xfbda5, 0x5d8))?;
    if above(c) {
        return still(c, g);
    }
    load_ss(c, g, 1, c.esp)?;
    let epsilon = g.u32(EPSILON)?;
    comiss(c, 0xfbdb2, 1, epsilon)?;
    movaps(c, 0, 2);
    divss(c, 0xfbdbc, 0, low_ss(c, 1))?;
    movaps(c, 3, 0);
    let x = g.u32(at(c.esp, 4))?;
    mulss(c, 0xfbdc3, 3, x)?;
    store_ss(c, g, 3, at(c.esp, 4))?;
    for (offset, pc) in [(8, 0xfbdd5), (0xc, 0xfbde5)] {
        load_ss(c, g, 3, at(c.esp, offset))?;
        mulss(c, pc, 3, low_ss(c, 0))?;
        store_ss(c, g, 3, at(c.esp, offset))?;
    }
    if !above(c) {
        return still(c, g);
    }
    c.edx = g.u32(TICKS)?;
    fld(c, g, (0xfbdf7, 0x104), c.esp)?;
    fmul(c, g, (0xfbdfa, 0x04a), at(c.edx, 4))?;
    c.ecx = g.u32(at(c.eax, 0x12c))?;
    c.ecx = or(c, c.ecx, 1);
    g.set_u32(at(c.eax, 0x12c), c.ecx)?;
    fld_st(c, (0xfbe0c, 0x1c0))?;
    c.edx = g.u32(at(c.esp, 4))?;
    fsin(c, (0xfbe12, 0x1fe))?;
    c.ecx = at(c.eax, 0x174);
    g.set_u32(c.ecx, c.edx)?;
    c.edx = g.u32(at(c.esp, 8))?;
    g.set_u32(at(c.ecx, 4), c.edx)?;
    c.edx = g.u32(at(c.esp, 0xc))?;
    g.set_u32(at(c.ecx, 8), c.edx)?;
    fstp(c, g, (0xfbe2a, 0x198), at(c.eax, 0x180))?;
    fcos(c, (0xfbe30, 0x1ff))?;
    fstp(c, g, (0xfbe32, 0x198), at(c.eax, 0x184))?;
    c.esp = add(c, c.esp, 0x10);
    g.ret(c, 0).map_err(Into::into)
}

/// No spin: a zero sine and a cosine of one.
fn still(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(at(c.eax, 0x12c))?;
    clear(c, 0);
    c.ecx = and(c, c.ecx, !1);
    g.set_u32(at(c.eax, 0x12c), c.ecx)?;
    store_ss(c, g, 0, at(c.eax, 0x180))?;
    store_ss(c, g, 2, at(c.eax, 0x184))?;
    c.esp = add(c, c.esp, 0x10);
    g.ret(c, 0).map_err(Into::into)
}

pub(super) fn new(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ecx)?;
    c.eax = g.u32(at(c.esp, 8))?;
    c.edx = g.u32(OBJECTS)?;
    c.eax = and(c, c.eax, 0xffff);
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    c.ebp = c.eax.wrapping_mul(3);
    c.eax = g.u32(at(c.edx, 0x44))?;
    c.ebp = shl(c, c.ebp, 2);
    push(c, g, c.esi)?;
    c.esi = g.u32(at(at(c.eax, c.ebp), 8))?;
    c.ecx = g.u32(c.esi)?;
    c.eax = g.u32(TAGS)?;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = shl(c, c.ecx, 4);
    push(c, g, c.edi)?;
    c.edi = g.u32(at(at(c.ecx, c.eax), 8))?;
    let flags = g.u32(at(c.esi, 0x12c))?;
    let flags = flags | 2;
    g.set_u32(at(c.esi, 0x12c), flags)?;
    test(c, flags);
    c.eax = or(c, c.eax, u32::MAX);
    g.set_u32(at(c.esi, 0x144), c.eax)?;
    set_half(g, at(c.esi, 0x148), c.eax)?;
    set_half(g, at(c.esi, 0x130), 0)?;
    let none = half(g, 0x47_d8e0)?;
    set_low16(&mut c.ecx, none);
    set_half(g, at(c.esi, 0x132), c.ecx)?;
    c.ecx = g.u32(0x46_87b0)?;
    c.ebx = g.u32(c.ecx)?;
    c.eax = at(c.esi, 0x134);
    g.set_u32(c.eax, c.ebx)?;
    c.ebx = g.u32(at(c.ecx, 4))?;
    g.set_u32(at(c.eax, 4), c.ebx)?;
    c.ecx = g.u32(at(c.ecx, 8))?;
    c.ebx = g.u32(at(c.esp, 0x1c))?;
    g.set_u32(at(c.eax, 8), c.ecx)?;
    c.eax = g.u32(at(c.ebx, 0x60))?;
    c.ecx = or(c, c.ecx, u32::MAX);
    cmp(c, c.eax, u32::MAX);
    if !equal(c) {
        c.edx = g.u32(at(c.edx, 0x44))?;
        return root(c, g, 0xf8291);
    }
    launch(c, g)
}

fn launch(c: &mut CpuAbi, g: &mut Guest) -> Step {
    load_ss(c, g, 1, ONE)?;
    c.eax = g.u32(c.esi)?;
    g.set_u32(at(c.esi, 0x140), c.ecx)?;
    store_ss(c, g, 1, at(c.esi, 0x188))?;
    set_half(g, at(c.esi, 0x1a8), 0xffff)?;
    set_half(g, at(c.esi, 0x1aa), 0)?;
    c.ecx = g.u32(at(c.ebx, 0x5c))?;
    push(c, g, c.ecx)?;
    g.call(c, 0x0f_d8b0, 0xf82da).map_err(Into::into)
}

/// Climb from the object `eax` to its topmost parent, left in `ecx`; `edx` is
/// the object headers.
fn root(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    for _ in 0..256 {
        c.ecx = c.eax;
        c.eax = and(c, c.eax, 0xffff);
        c.eax = c.eax.wrapping_mul(3);
        c.eax = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
        c.eax = g.u32(at(c.eax, 0x14))?;
        cmp(c, c.eax, u32::MAX);
        if equal(c) {
            if pc == 0xf8291 {
                return launch(c, g);
            }
            inherit_seat(c, g)?;
            return created(c, g);
        }
    }
    Ok(TransferAbi::resume(pc))
}

/// Advance the random seed in EAX and store it before extracting its high word.
fn draw(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.eax = imul(c, c.eax, 0x0019_660d);
    c.eax = add(c, c.eax, 0x3c6e_f35f);
    g.set_u32(c.ecx, c.eax).map_err(Into::into)
}

/// `shr eax, 0x10`; `test eax, eax`.
fn high_half(c: &mut CpuAbi) {
    c.eax >>= 0x10;
    test(c, c.eax);
}

fn lifetime(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(RANDOM)?;
    store_ss(c, g, 0, at(c.esi, 0x16c))?;
    load_ss(c, g, 0, at(c.edi, 0x184))?;
    let upper = g.u32(at(c.edi, 0x188))?;
    ucomiss(c, 0xf82f0, 0, upper)?;
    let ah = lahf(c);
    test8(c, ah & 0x44);
    if !parity(c) {
        copy(g, &mut c.edx, at(c.edi, 0x184), at(c.esi, 0x18c))?;
    } else {
        c.eax = g.u32(c.ecx)?;
        fld(c, g, (0xf830d, 0x187), at(c.edi, 0x188))?;
        fld(c, g, (0xf8313, 0x187), at(c.edi, 0x184))?;
        draw(c, g)?;
        high_half(c);
        g.set_u32(at(c.esp, 0x10), c.eax)?;
        fild(c, g, (0xf832f, 0x344), at(c.esp, 0x10))?;
        if sign(c) {
            fadd(c, g, (0xf8335, 0x005), 0x45_dbb8)?;
        }
        fmul(c, g, (0xf833b, 0x00d), 0x45_dc50)?;
        fxch(c, (0xf8341, 0x1ca), 2)?;
        fsub_st(c, (0xf8343, 0x0e1))?;
        fmulp_st2(c, (0xf8345, 0x6ca))?;
        fxch(c, (0xf8347, 0x1c9), 1)?;
        fadd_st(c, (0xf8349, 0x0c1))?;
        fstp(c, g, (0xf834b, 0x19e), at(c.esi, 0x18c))?;
        fdrop(c, (0xf8351, 0x5d8))?;
    }
    fuse(c, g)
}

/// Ticks of the fuse, from the definition's range in seconds.
fn fuse(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.edi, 0xbc))?;
    c.eax >>= 2;
    test8(c, c.eax & 1);
    if !equal(c) {
        c.ecx = g.u32(TICKS)?;
        c.edx = sx16(half(g, at(c.ecx, 2))?);
        scaled_fuse(c, g, c.edx, 0xf836d)?;
    } else {
        load_ss(c, g, 0, at(c.edi, 0xd4))?;
        let upper = g.u32(at(c.edi, 0xd8))?;
        ucomiss(c, 0xf8386, 0, upper)?;
        let ah = lahf(c);
        test8(c, ah & 0x44);
        if parity(c) {
            drawn_fuse(c, g)?;
        } else {
            c.ecx = g.u32(TICKS)?;
            c.eax = sx16(half(g, at(c.ecx, 2))?);
            scaled_fuse(c, g, c.eax, 0xf83a0)?;
        }
    }
    rates(c, g)
}

/// One duration: the tick rate times the seconds.
fn scaled_fuse(c: &mut CpuAbi, g: &mut Guest, rate: u32, pc: u32) -> Fault {
    c.ecx = add(c, c.ecx, 2);
    cvtsi2ss(c, pc, 0, rate)?;
    let seconds = g.u32(at(c.edi, 0xd4))?;
    mulss(c, pc + 4, 0, seconds)
}

/// A random duration from the range, in ticks, through the stack slot.
fn drawn_fuse(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.eax = g.u32(c.ecx)?;
    fld(c, g, (0xf83b0, 0x187), at(c.edi, 0xd8))?;
    fld(c, g, (0xf83b6, 0x187), at(c.edi, 0xd4))?;
    draw(c, g)?;
    c.ecx = g.u32(TICKS)?;
    c.eax >>= 0x10;
    c.ecx = add(c, c.ecx, 2);
    test(c, c.eax);
    g.set_u32(at(c.esp, 0x10), c.eax)?;
    fild(c, g, (0xf83db, 0x344), at(c.esp, 0x10))?;
    if sign(c) {
        fadd(c, g, (0xf83e1, 0x005), 0x45_dbb8)?;
    }
    fmul(c, g, (0xf83e7, 0x00d), 0x45_dc50)?;
    c.edx = sx16(half(g, c.ecx)?);
    fxch(c, (0xf83f0, 0x1ca), 2)?;
    fsub_st(c, (0xf83f2, 0x0e1))?;
    g.set_u32(at(c.esp, 0x10), c.edx)?;
    fmulp_st2(c, (0xf83f8, 0x6ca))?;
    fxch(c, (0xf83fa, 0x1c9), 1)?;
    fadd_st(c, (0xf83fc, 0x0c1))?;
    fimul(c, g, (0xf83fe, 0x24c), at(c.esp, 0x10))?;
    fstp(c, g, (0xf8402, 0x15c), at(c.esp, 0x10))?;
    load_ss(c, g, 0, at(c.esp, 0x10))?;
    fdrop(c, (0xf840c, 0x5d8))
}

fn rates(c: &mut CpuAbi, g: &mut Guest) -> Step {
    comiss(c, 0xf840e, 0, low_ss(c, 1))?;
    if !below(c) {
        movaps(c, 2, 1);
        divss(c, 0xf8416, 2, low_ss(c, 0))?;
        store_ss(c, g, 2, at(c.esi, 0x15c))?;
    }
    c.eax = sx16(half(g, c.ecx)?);
    cvtsi2ss(c, 0xf8425, 0, c.eax)?;
    let arming = g.u32(at(c.edi, 0xcc))?;
    mulss(c, 0xf8429, 0, arming)?;
    comiss(c, 0xf8431, 0, low_ss(c, 1))?;
    if !below(c) {
        divss(c, 0xf8436, 1, low_ss(c, 0))?;
        store_ss(c, g, 1, at(c.esi, 0x164))?;
    }
    // Find the definition's first contrail attachment.
    g.set_u32(at(c.esi, 0x14c), u32::MAX)?;
    c.edx = g.u32(at(c.edi, 0x94))?;
    c.ecx = zero(c);
    test(c, c.edx);
    if less_or_equal(c) {
        return inherit_velocity(c, g);
    }
    c.ebx = g.u32(at(c.edi, 0x98))?;
    c.eax = zero(c);
    contrail(c, g)
}

/// Retail compares a sign-extended word against a dword count. An oversized
/// array can wrap the index indefinitely even when every read succeeds.
fn contrail(c: &mut CpuAbi, g: &mut Guest) -> Step {
    for _ in 0..256 {
        c.eax = c.eax.wrapping_mul(3);
        let group = g.u32(at(c.ebx, c.eax.wrapping_mul(8)))?;
        cmp(c, group, 0x636f_6e74);
        if equal(c) {
            c.ecx = sx16(c.ecx);
            g.set_u32(at(c.esi, 0x14c), c.ecx)?;
            return inherit_velocity(c, g);
        }
        c.ecx = inc(c, c.ecx);
        c.eax = sx16(c.ecx);
        cmp(c, c.eax, c.edx);
        if !less(c) {
            return inherit_velocity(c, g);
        }
    }
    Ok(TransferAbi::resume(0xf8460))
}

fn inherit_velocity(c: &mut CpuAbi, g: &mut Guest) -> Step {
    load_ss(c, g, 0, at(c.esi, 0x16c))?;
    let speed = g.u32(at(c.edi, 0x17c))?;
    mulss(c, 0xf8487, 0, speed)?;
    for (from, to, pc) in [
        (0x70, 0x88, 0xf8494),
        (0x74, 0x8c, 0xf84ad),
        (0x78, 0x90, 0xf84c6),
    ] {
        load_ss(c, g, 1, at(c.esi, from))?;
        mulss(c, pc, 1, low_ss(c, 0))?;
        let velocity = g.u32(at(c.esi, to))?;
        addss(c, pc + 4, 1, velocity)?;
        store_ss(c, g, 1, at(c.esi, to))?;
    }
    load_ss(c, g, 0, at(c.esi, 0x16c))?;
    let speed = g.u32(at(c.edi, 0x17c))?;
    mulss(c, 0xf84e2, 0, speed)?;
    store_ss(c, g, 0, at(c.esi, 0x190))?;
    let flags = g.u32(at(c.esi, 0x12c))?;
    let flags = flags & 0xffff_feff;
    g.set_u32(at(c.esi, 0x12c), flags)?;
    test(c, flags);
    medium(c, g)
}

/// Whether the projectile starts under water, then its spin.
fn medium(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let cluster = half(g, at(c.esi, 0x2c))?;
    set_low16(&mut c.eax, cluster);
    let cleared = zero(c);
    set_low8(&mut c.ebx, cleared);
    cmp16(c, c.eax, 0xffff);
    if !equal(c) && submerged(c, g)? {
        set_low8(&mut c.ebx, 1);
    }
    test8(c, c.ebx);
    c.eax = g.u32(at(c.esi, 4))?;
    if equal(c) {
        c.eax = and(c, c.eax, !8);
    } else {
        c.eax = or(c, c.eax, 8);
    }
    g.set_u32(at(c.esi, 4), c.eax)?;
    c.eax = g.u32(at(c.esp, 0x18))?;
    g.call(c, 0x0f_bd40, 0xf8592).map_err(Into::into)
}

fn submerged(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    c.edx = g.u32(STRUCTURE)?;
    c.edi = g.u32(at(c.edx, 0xa0))?;
    c.eax = sx16(c.eax);
    c.eax = imul(c, c.eax, 0xb0);
    c.eax = add(c, c.eax, c.edi);
    let water = byte(g, at(c.eax, 0x70))?;
    set_low8(&mut c.eax, water);
    cmp8(c, c.eax, 0xff);
    if equal(c) {
        return Ok(false);
    }
    c.edx = g.u32(at(c.edx, 0x68))?;
    c.ecx = zero(c);
    set_low8(&mut c.ecx, c.eax);
    c.ecx = and(c, c.ecx, 0x7f);
    c.ecx = c.ecx.wrapping_mul(3);
    let entry = at(c.edx, c.ecx.wrapping_mul(8));
    let surface = half(g, at(entry, 2))?;
    cmp16(c, surface, 0xffff);
    c.ecx = entry;
    if equal(c) {
        return Ok(false);
    }
    test8(c, c.eax);
    if !sign(c) {
        return Ok(true);
    }
    load_ss(c, g, 0, at(c.ecx, 0xc))?;
    let z = g.u32(at(c.esi, 0x38))?;
    mulss(c, 0xf8547, 0, z)?;
    for (plane, position, pc) in [(8, 0x34, 0xf8551), (4, 0x30, 0xf855f)] {
        load_ss(c, g, 1, at(c.ecx, plane))?;
        let value = g.u32(at(c.esi, position))?;
        mulss(c, pc, 1, value)?;
        addss(c, pc + 5, 0, low_ss(c, 1))?;
    }
    let distance = g.u32(at(c.ecx, 0x10))?;
    subss(c, 0xf8568, 0, distance)?;
    clear(c, 1);
    comiss(c, 0xf8570, 1, low_ss(c, 0))?;
    Ok(above(c))
}

fn initial_state(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = g.u32(OBJECTS)?;
    c.eax = g.u32(at(c.edi, 0x44))?;
    c.eax = g.u32(at(at(c.eax, c.ebp), 8))?;
    c.ecx = g.u32(c.eax)?;
    c.edx = g.u32(TAGS)?;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = shl(c, c.ecx, 4);
    c.ecx = g.u32(at(at(c.ecx, c.edx), 8))?;
    c.edx = g.u32(at(c.eax, 4))?;
    c.edx >>= 3;
    test8(c, c.edx & 1);
    let speed = if equal(c) { 0x16c } else { 0x178 };
    load_ss(c, g, 0, at(c.ecx, speed))?;
    store_ss(c, g, 0, at(c.eax, 0x170))?;
    c.ebx = g.u32(at(c.esi, 4))?;
    c.eax = g.u32(at(c.esp, 0x1c))?;
    c.ebx = or(c, c.ebx, 0x1_0000);
    g.set_u32(at(c.esi, 4), c.ebx)?;
    c.edx = c.ebx;
    c.edx = or(c, c.edx, 0x2_0000);
    g.set_u32(at(c.esi, 4), c.edx)?;
    c.ecx = at(c.eax, 0x1c);
    c.ebx = g.u32(c.ecx)?;
    c.edx = at(c.esi, 0x198);
    g.set_u32(c.edx, c.ebx)?;
    c.ebx = g.u32(at(c.ecx, 4))?;
    g.set_u32(at(c.edx, 4), c.ebx)?;
    c.ecx = g.u32(at(c.ecx, 8))?;
    g.set_u32(at(c.edx, 8), c.ecx)?;
    g.set_u32(at(c.esi, 0x1a4), u32::MAX)?;
    c.eax = g.u32(at(c.eax, 0x60))?;
    cmp(c, c.eax, u32::MAX);
    if !equal(c) {
        c.edx = g.u32(at(c.edi, 0x44))?;
        return root(c, g, 0xf8626);
    }
    created(c, g)
}

fn created(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    set_low8(&mut c.eax, 1);
    c.ebx = pop(c, g)?;
    c.ecx = pop(c, g)?;
    g.ret(c, 0xc).map_err(Into::into)
}

/// Copy the firing biped's state when its root parent is one driving or held.
fn inherit_seat(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = c.ecx.wrapping_mul(3);
    c.eax = at(c.edx, c.ecx.wrapping_mul(4));
    let object_type = byte(g, at(c.eax, 3))?;
    set_low8(&mut c.ecx, object_type);
    c.edx = 1;
    c.edx = shl(c, c.edx, c.ecx);
    test8(c, c.edx & 1);
    if equal(c) {
        return Ok(());
    }
    c.edi = g.u32(at(c.eax, 8))?;
    c.ebp = g.u32(at(c.edi, 0x3e8))?;
    cmp(c, c.ebp, u32::MAX);
    if equal(c) {
        return Ok(());
    }
    let flags = half(g, at(c.edi, 0xc0))?;
    set_low16(&mut c.ecx, flags);
    set_low8(&mut c.edx, c.ecx);
    let halved = (c.edx & 0xff) >> 1;
    set_low8(&mut c.edx, halved);
    test8(c, c.edx & 1);
    if equal(c) {
        let quartered = (c.ecx & 0xff) >> 2;
        set_low8(&mut c.ecx, quartered);
        test8(c, c.ecx & 1);
        if equal(c) {
            let driver = g.u32(at(c.edi, 0x3e4))?;
            cmp(c, c.ebp, driver);
            if !equal(c) {
                return Ok(());
            }
        }
    }
    let state = g.u32(at(c.esi, 0x12c))?;
    let state = state | 0x8000;
    g.set_u32(at(c.esi, 0x12c), state)?;
    test(c, state);
    for (shift, bit) in [(2, 4), (1, 2)] {
        c.ecx = g.u32(at(c.eax, 8))?;
        let value = byte(g, at(c.ecx, 0xc0))? >> shift;
        set_low8(&mut c.edx, value);
        test8(c, value & 1);
        let set = !equal(c);
        let current = byte(g, at(c.esi, 0xc0))?;
        let next = if set { current | bit } else { current & !bit };
        set_byte(g, at(c.esi, 0xc0), next)?;
        test8(c, next);
    }
    c.eax = g.u32(at(c.eax, 8))?;
    c.ecx = g.u32(at(c.eax, 0xb8))?;
    g.set_u32(at(c.esi, 0xb8), c.ecx).map_err(Into::into)
}

pub(super) fn new_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0xf8291 | 0xf8626 => root(c, g, pc),
        0xf82da => lifetime(c, g),
        0xf8460 => contrail(c, g),
        _ => initial_state(c, g),
    }
}
