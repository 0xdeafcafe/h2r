//! `0x00211060`: the slide sweep. A body slides along the surfaces a
//! swept sphere meets: up to three rounds of the segment test `0x1697c0`
//! over the position scaled by the step, the contact folded into the
//! position, the velocity and the step remaining, then a final fold by the
//! `0x11bed0` resolver when no round ran. `eax` is the position's vector
//! (`esi`), ten stack arguments (`ret 0x28`) (`guest_layout::points::SLIDE_SWEEP`).
//!
//! The body replays retail instruction for instruction: the frame, every
//! stack word it writes, the registers each exit leaves and the final
//! flag producer (`add esp, 8Ch` on every exit). Its four guest calls
//! (`0x211b70`, `0x211b30`, `0x1697c0`, `0x11bed0`) are call transfers
//! resumed at the retail site after each. SSE work runs under
//! [`sim_core::det::Fp`] at retail operation order; the one x87 sequence
//! (`fld`, `fmul`, `fst`, `fld`, `fucomip`, `fstp`) runs on the lifter's
//! x87 model.
use crate::glue::{Memory, Result, add_flags, call, pop, push, ret};
use crate::queries::abi::regs::{self, addr, lo, movaps, mulr, mulss, subss};
use crate::replay::{self, Fpu};
use runtime::{CpuAbi, GuestFault};
use sim_core::det::Fp;
use std::cmp::Ordering;

type Fault<T> = std::result::Result<T, GuestFault>;

const WHO: &str = "slide sweep";

/// The retail PC after each guest call the port makes.
pub const SITES: &[u32] = &[
    AFTER_CHECK_SELF,
    AFTER_CHECK_OTHER,
    AFTER_SEGMENT,
    AFTER_RESOLVE,
];
const AFTER_CHECK_SELF: u32 = 0x0021_10f5;
const AFTER_CHECK_OTHER: u32 = 0x0021_110b;
const AFTER_SEGMENT: u32 = 0x0021_134c;
const AFTER_RESOLVE: u32 = 0x0021_15b9;

/// The callees.
pub const CHECK_SELF: u32 = 0x0021_1b70;
pub const CHECK_OTHER: u32 = 0x0021_1b30;
pub const SEGMENT: u32 = 0x0016_97c0;
pub const RESOLVE: u32 = 0x0011_bed0;

/// The step below which the sweep ends (compared against, `ucomiss`).
const FLOOR: u32 = 0x0045_dbd8;
const ONE: u32 = 0x0045_dbc0;
const SCALE: u32 = 0x0045_dc0c;
/// The double the product of the step and its reciprocal is compared with.
const PRODUCT_LIMIT: u32 = 0x0045_dbe0;
const SKIN: u32 = 0x0045_e21c;
const PAD_SIDE: u32 = 0x004f_93ac;
const PAD_FRONT: u32 = 0x004f_93b0;
/// The world's globals: `+4` and `+8` are the two clearances.
const WORLD: u32 = 0x0051_e9c4;

fn at(base: u32, k: u32) -> u32 {
    base.wrapping_add(k)
}

fn sp(c: &CpuAbi, k: u32) -> u32 {
    at(c.esp, k)
}

/// `movss xmm[r], [at]`.
fn ldm(c: &mut CpuAbi, g: &impl Memory, r: usize, a: u32) -> Fault<()> {
    regs::load(c, r, g.u32(a)?);
    Ok(())
}

/// `movss [at], xmm[r]`.
fn stm(c: &CpuAbi, g: &mut impl Memory, a: u32, r: usize) -> Fault<()> {
    g.set_u32(a, lo(c, r))
}

fn mulm(c: &mut CpuAbi, fp: &mut Fp, g: &impl Memory, r: usize, a: u32) -> Fault<()> {
    mulss(c, fp, r, g.u32(a)?);
    Ok(())
}

fn addm(c: &mut CpuAbi, fp: &mut Fp, g: &impl Memory, r: usize, a: u32) -> Fault<()> {
    regs::addss(c, fp, r, g.u32(a)?);
    Ok(())
}

fn subm(c: &mut CpuAbi, fp: &mut Fp, g: &impl Memory, r: usize, a: u32) -> Fault<()> {
    subss(c, fp, r, g.u32(a)?);
    Ok(())
}

/// `divss xmm[d], src`.
fn divss(c: &mut CpuAbi, fp: &mut Fp, d: usize, src: u32) {
    let r = fp.div(lo(c, d), src);
    regs::set_lo(c, d, r);
}

/// The EFLAGS an `ucomiss`/`comiss`/`fucomip` leaves: ZF, PF, CF as given,
/// OF, SF and AF clear, all six defined.
fn comi_flags(c: &mut CpuAbi, zf: bool, pf: bool, cf: bool) {
    let bits = u32::from(zf) << 6 | u32::from(pf) << 2 | u32::from(cf);
    c.eflags = (c.eflags & !0x8d5) | bits;
    c.eflags_defined |= 0x8d5;
}

fn comi_order(c: &mut CpuAbi, o: Option<Ordering>) {
    match o {
        None => comi_flags(c, true, true, true),
        Some(Ordering::Greater) => comi_flags(c, false, false, false),
        Some(Ordering::Less) => comi_flags(c, false, false, true),
        Some(Ordering::Equal) => comi_flags(c, true, false, false),
    }
}

/// `lahf`: AH becomes the low flags byte.
fn lahf(c: &mut CpuAbi) {
    let ah = (c.eflags & 0xd5) | 2;
    c.eax = (c.eax & !0xff00) | ah << 8;
}

/// `lahf; test ah, 44h; jnp`: taken exactly when one of ZF and PF is set
/// (an ordered equal compare).
fn equal_only(c: &mut CpuAbi, o: Option<Ordering>) -> bool {
    comi_order(c, o);
    lahf(c);
    o == Some(Ordering::Equal)
}

/// The epilogue every exit shares: `add esp, 8Ch; ret 28h`.
fn leave(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    add_flags(c, c.esp, 0x8c);
    c.esp = c.esp.wrapping_add(0x8c);
    ret(g, c, 0x28)
}

/// The sweep, from its entry or from a resume site after one of its
/// calls. Registers and stack are the guest's at that PC.
pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
    let mut fp = regs::begin(c, WHO);
    let transfer = match pc {
        _ if pc == guest_layout::points::SLIDE_SWEEP.base => entry(c, g, &mut fp),
        AFTER_CHECK_SELF => after_check(c, g, &mut fp),
        AFTER_CHECK_OTHER => {
            // mov bl, al
            c.ebx = regs::low8(c.ebx, c.eax as u8);
            after_check(c, g, &mut fp)
        }
        AFTER_SEGMENT => after_segment(c, g, &mut fp),
        AFTER_RESOLVE => after_resolve(c, g),
        _ => unimplemented!("collision: slide sweep: entered at {pc:#x}"),
    }?;
    regs::end(c, &fp, WHO);
    Ok(transfer)
}

fn entry(c: &mut CpuAbi, g: &mut impl Memory, fp: &mut Fp) -> Result {
    ldm(c, g, 0, sp(c, 0x28))?;
    c.esp = c.esp.wrapping_sub(0x8c);
    push(c, g, c.ebp)?;
    c.ebp = g.u32(sp(c, 0x98))?;
    c.ecx = 0;
    let order = fp.ucomiss(lo(c, 0), g.u32(FLOOR)?);
    push(c, g, c.esi)?;
    c.esi = c.eax;
    if equal_only(c, order) {
        // 0x2115e7: the step is the floor itself; nothing to do.
        c.esi = pop(c, g)?;
        c.eax = c.ecx;
        c.ebp = pop(c, g)?;
        return leave(c, g);
    }
    ldm(c, g, 0, sp(c, 0xb8))?;
    ldm(c, g, 7, at(c.ebp, 4))?;
    g.set_u32(sp(c, 0x20), c.ecx)?;
    c.ecx = g.u32(c.ebp)?;
    c.eax = (c.ecx & 0xff) >> 3;
    movaps(c, 6, 0);
    mulr(c, fp, 6, 0);
    movaps(c, 1, 6);
    c.eax &= 1;
    let bit4 = c.ecx & 0x10 != 0;
    mulr(c, fp, 1, 0);
    stm(c, g, sp(c, 0x10), 1)?;
    if bit4 {
        c.eax |= 2;
    } else {
        c.eax &= !2;
    }
    push(c, g, c.ebx)?;
    c.ebx = g.u32(sp(c, 0x9c))?;
    let low_bit = c.ebx & 1 != 0;
    push(c, g, c.edi)?;
    c.edi = sp(c, 0x1c);
    push(c, g, c.eax)?;
    if low_bit {
        c.eax = g.u32(sp(c, 0xb4))?;
        c.ebx >>= 1;
        push(c, g, c.eax)?;
        c.eax = g.u32(sp(c, 0xb4))?;
        c.ebx = regs::low8(c.ebx, (c.ebx & 1) as u8);
        return call(c, g, CHECK_SELF, AFTER_CHECK_SELF);
    }
    c.ecx = g.u32(sp(c, 0xb4))?;
    push(c, g, c.ecx)?;
    c.ecx = g.u32(sp(c, 0xb0))?;
    call(c, g, CHECK_OTHER, AFTER_CHECK_OTHER)
}

/// `0x21110d`: the side the check chose picks the pad and the axis.
fn after_check(c: &mut CpuAbi, g: &mut impl Memory, fp: &mut Fp) -> Result {
    let side = c.ebx & 0xff != 0;
    c.ecx = g.u32(WORLD)?;
    if side {
        ldm(c, g, 0, PAD_SIDE)?;
        ldm(c, g, 1, at(c.ecx, 4))?;
        addm(c, fp, g, 1, at(c.ebp, 0x20))?;
        addr(c, fp, 0, 7);
        ldm(c, g, 7, ONE)?;
        stm(c, g, sp(c, 0x14), 0)?;
        ldm(c, g, 0, at(c.ebp, 0x20))?;
        mulm(c, fp, g, 0, SCALE)?;
        let d = lo(c, 1);
        divss(c, fp, 0, d);
        ldm(c, g, 1, at(c.ebp, 0x28))?;
        movaps(c, 2, 7);
        g.set_u32(sp(c, 0x10), 2)?;
    } else {
        ldm(c, g, 0, PAD_FRONT)?;
        ldm(c, g, 1, at(c.ecx, 8))?;
        addm(c, fp, g, 1, at(c.ebp, 0x20))?;
        ldm(c, g, 2, ONE)?;
        addr(c, fp, 0, 7);
        stm(c, g, sp(c, 0x14), 0)?;
        ldm(c, g, 0, at(c.ebp, 0x20))?;
        mulm(c, fp, g, 0, SCALE)?;
        let d = lo(c, 1);
        divss(c, fp, 0, d);
        ldm(c, g, 1, at(c.ebp, 0x24))?;
        g.set_u32(sp(c, 0x10), 1)?;
        movaps(c, 7, 2);
    }
    // 0x2111a3
    let flag = g.u8(c.ebp)? & 0x20 != 0;
    c.xmm[5] = [0; 16];
    subss(c, fp, 2, lo(c, 0));
    mulr(c, fp, 1, 6);
    if flag {
        movaps(c, 2, 5);
    }
    // fld dword [esp+14h]; fmul dword [esp+18h]; fst dword [esp+14h];
    // fld qword [limit]; fucomip st, st(1); fstp st(0)
    let mut x87 = Fpu::new(c, WHO, 2);
    x87.fld32(g.u32(sp(c, 0x14))?);
    ldm(c, g, 4, sp(c, 0xc4))?;
    x87.arith(
        replay::arith_op::MUL,
        0,
        replay::src_kind::F32,
        u64::from(g.u32(sp(c, 0x18))?),
    );
    g.set_u32(sp(c, 0x14), x87.fst32_store())?;
    x87.fld64(g.u64(PRODUCT_LIMIT)?);
    let (zf, pf, cf) = x87.fucomip_flags();
    x87.pop_st0();
    x87.commit(c);
    comi_flags(c, zf, pf, cf);
    lahf(c);
    if zf && !pf {
        // 0x211241: the product is the limit; the reach is the step or zero.
        let o = fp.ucomiss(lo(c, 1), lo(c, 5));
        comi_order(c, o);
        lahf(c);
        movaps(c, 0, 7);
        if o == Some(Ordering::Equal) {
            movaps(c, 0, 5);
        }
    } else {
        movaps(c, 3, 4);
        let d = g.u32(sp(c, 0x14))?;
        divss(c, fp, 3, d);
        movaps(c, 0, 3);
        mulr(c, fp, 0, 1);
        if !replay::below_equal(fp.comiss(lo(c, 5), lo(c, 0))) {
            movaps(c, 0, 5);
        } else if !replay::below_equal(fp.comiss(lo(c, 0), lo(c, 7))) {
            movaps(c, 0, 7);
        }
        c.eax = g.u32(sp(c, 0xb4))?;
        if c.eax != 0 {
            for k in [0, 4, 8] {
                ldm(c, g, 1, at(c.eax, k))?;
                mulr(c, fp, 1, 3);
                addm(c, fp, g, 1, at(c.esi, k))?;
                stm(c, g, at(c.esi, k), 1)?;
            }
        }
    }
    // 0x211250
    ldm(c, g, 1, c.ecx)?;
    mulr(c, fp, 1, 2);
    ldm(c, g, 2, sp(c, 0x20))?;
    subm(c, fp, g, 2, at(c.esi, 4))?;
    mulr(c, fp, 1, 4);
    addm(c, fp, g, 1, at(c.esi, 8))?;
    stm(c, g, at(c.esi, 8), 1)?;
    ldm(c, g, 1, sp(c, 0x1c))?;
    subm(c, fp, g, 1, c.esi)?;
    mulr(c, fp, 2, 0);
    addm(c, fp, g, 2, at(c.esi, 4))?;
    stm(c, g, at(c.esi, 4), 2)?;
    ldm(c, g, 2, sp(c, 0x24))?;
    subm(c, fp, g, 2, at(c.esi, 8))?;
    mulr(c, fp, 1, 0);
    addm(c, fp, g, 1, c.esi)?;
    mulr(c, fp, 2, 0);
    addm(c, fp, g, 2, at(c.esi, 8))?;
    stm(c, g, c.esi, 1)?;
    stm(c, g, at(c.esi, 8), 2)?;
    // 0x2112ae: the result mask.
    c.eax = g.u32(c.ebp)?;
    c.ebx = 0x0080_0005;
    if c.eax & 2 == 0 {
        c.ebx = g.u32(sp(c, 0x28))?;
    }
    if c.eax & 4 != 0 {
        c.ebx |= 0x0080_0002;
    }
    if c.ebx == 0 || g.u8(sp(c, 0xa0))? & 4 != 0 {
        return resolve(c, g, fp);
    }
    g.set_u32(sp(c, 0x14), 0)?;
    round(c, g, fp)
}

/// `0x2112f1`: one round of the sweep, while fewer than three have run.
fn round(c: &mut CpuAbi, g: &mut impl Memory, fp: &mut Fp) -> Result {
    if (g.u16(sp(c, 0x14))? as i16) >= 3 {
        return finish(c, g);
    }
    ldm(c, g, 0, c.esi)?;
    c.edi = g.u32(sp(c, 0xb0))?;
    c.edx = sp(c, 0x34);
    push(c, g, c.edx)?;
    push(c, g, u32::MAX)?;
    mulr(c, fp, 0, 4);
    stm(c, g, sp(c, 0x24), 0)?;
    ldm(c, g, 0, at(c.esi, 4))?;
    push(c, g, u32::MAX)?;
    c.eax = sp(c, 0x28);
    mulr(c, fp, 0, 4);
    push(c, g, c.eax)?;
    stm(c, g, sp(c, 0x30), 0)?;
    ldm(c, g, 0, at(c.esi, 8))?;
    push(c, g, c.edi)?;
    mulr(c, fp, 0, 4);
    push(c, g, c.ebx)?;
    g.set_u16(sp(c, 0x70), 0xffff)?;
    stm(c, g, sp(c, 0x3c), 0)?;
    call(c, g, SEGMENT, AFTER_SEGMENT)
}

/// `0x211528`: the sweep's exit with the contact flags.
fn finish(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.eax = g.u32(sp(c, 0x10))?;
    c.edi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    leave(c, g)
}

/// `0x21134c`: the segment test returned.
fn after_segment(c: &mut CpuAbi, g: &mut impl Memory, fp: &mut Fp) -> Result {
    if c.eax & 0xff == 0 {
        // 0x211539: no contact; the contact record clears, the point is the end.
        c.eax = g.u32(sp(c, 0x50))?;
        if c.eax != u32::MAX {
            c.ecx = g.u32(sp(c, 0xa8))?;
            c.edx = g.u32(sp(c, 0x54))?;
            g.set_u32(c.ecx, c.eax)?;
            g.set_u32(at(c.ecx, 4), c.edx)?;
        }
        c.eax = g.u32(sp(c, 0x3c))?;
        c.ecx = g.u32(sp(c, 0x40))?;
        c.edx = g.u32(sp(c, 0x44))?;
        g.set_u32(c.edi, c.eax)?;
        c.eax = g.u32(sp(c, 0x10))?;
        g.set_u32(at(c.edi, 4), c.ecx)?;
        g.set_u32(at(c.edi, 8), c.edx)?;
        c.edi = pop(c, g)?;
        c.ebx = pop(c, g)?;
        c.esi = pop(c, g)?;
        c.ebp = pop(c, g)?;
        return leave(c, g);
    }
    ldm(c, g, 0, SKIN)?;
    ldm(c, g, 1, sp(c, 0xc0))?;
    let above = replay::above(fp.comiss(lo(c, 1), lo(c, 0)));
    stm(c, g, sp(c, 0x18), 0)?;
    if !above {
        stm(c, g, sp(c, 0x18), 1)?;
    }
    c.eax = g.u32(sp(c, 0x34))?;
    if c.eax == 2 {
        c.eax = g.u32(sp(c, 0x10))? | 8;
        g.set_u32(sp(c, 0x10), c.eax)?;
    } else if c.eax == 1 {
        c.eax = g.u32(sp(c, 0x10))? | 4;
        g.set_u32(sp(c, 0x10), c.eax)?;
    }
    c.eax = g.u32(sp(c, 0xb8))?;
    if c.eax != 0 {
        c.ecx = g.u32(sp(c, 0x5c))?;
        c.edx = g.u32(sp(c, 0x60))?;
        g.set_u32(c.eax, c.ecx)?;
        c.ecx = g.u32(sp(c, 0x64))?;
        g.set_u32(at(c.eax, 4), c.edx)?;
        g.set_u32(at(c.eax, 8), c.ecx)?;
    }
    c.eax = g.u32(sp(c, 0xbc))?;
    if c.eax != 0 {
        c.edx = (c.edx & !0xffff) | u32::from(g.u16(sp(c, 0x58))?);
        g.set_u16(c.eax, c.edx as u16)?;
    }
    ldm(c, g, 0, at(c.esi, 8))?;
    ldm(c, g, 3, sp(c, 0x64))?;
    ldm(c, g, 1, at(c.esi, 4))?;
    ldm(c, g, 4, sp(c, 0x60))?;
    ldm(c, g, 5, sp(c, 0x5c))?;
    ldm(c, g, 7, at(c.esi, 4))?;
    ldm(c, g, 6, c.esi)?;
    mulr(c, fp, 0, 3);
    mulr(c, fp, 1, 4);
    addr(c, fp, 0, 1);
    ldm(c, g, 1, c.esi)?;
    c.eax = g.u32(sp(c, 0x50))?;
    let no_contact = c.eax == u32::MAX;
    mulr(c, fp, 1, 5);
    addr(c, fp, 0, 1);
    movaps(c, 2, 0);
    movaps(c, 1, 0);
    mulr(c, fp, 0, 3);
    stm(c, g, sp(c, 0x98), 0)?;
    mulr(c, fp, 1, 5);
    subss(c, fp, 6, lo(c, 1));
    mulr(c, fp, 2, 4);
    subss(c, fp, 7, lo(c, 2));
    stm(c, g, sp(c, 0x2c), 7)?;
    ldm(c, g, 7, at(c.esi, 8))?;
    subss(c, fp, 7, lo(c, 0));
    ldm(c, g, 0, ONE)?;
    subm(c, fp, g, 0, at(c.ebp, 0x2c))?;
    mulr(c, fp, 0, 6);
    ldm(c, g, 6, at(c.ebp, 0x30))?;
    mulr(c, fp, 6, 1);
    subss(c, fp, 0, lo(c, 6));
    stm(c, g, c.esi, 0)?;
    ldm(c, g, 0, ONE)?;
    ldm(c, g, 6, at(c.ebp, 0x30))?;
    movaps(c, 1, 0);
    subm(c, fp, g, 1, at(c.ebp, 0x2c))?;
    mulm(c, fp, g, 1, sp(c, 0x2c))?;
    mulr(c, fp, 6, 2);
    subss(c, fp, 1, lo(c, 6));
    stm(c, g, at(c.esi, 4), 1)?;
    subm(c, fp, g, 0, at(c.ebp, 0x2c))?;
    ldm(c, g, 1, at(c.ebp, 0x30))?;
    mulm(c, fp, g, 1, sp(c, 0x98))?;
    mulr(c, fp, 0, 7);
    subss(c, fp, 0, lo(c, 1));
    stm(c, g, at(c.esi, 8), 0)?;
    if !no_contact {
        c.ecx = g.u32(sp(c, 0xa8))?;
        g.set_u32(c.ecx, c.eax)?;
        c.eax = g.u32(sp(c, 0x54))?;
        g.set_u32(at(c.ecx, 4), c.eax)?;
    }
    // 0x2114bc: advance the position by the reach and the step by what it spent.
    ldm(c, g, 0, sp(c, 0x18))?;
    c.edx = g.u32(sp(c, 0x14))?;
    ldm(c, g, 1, sp(c, 0x38))?;
    mulr(c, fp, 5, 0);
    addm(c, fp, g, 5, sp(c, 0x3c))?;
    mulr(c, fp, 4, 0);
    addm(c, fp, g, 4, sp(c, 0x40))?;
    mulr(c, fp, 3, 0);
    ldm(c, g, 0, sp(c, 0xc4))?;
    addm(c, fp, g, 3, sp(c, 0x44))?;
    c.edx = c.edx.wrapping_add(1);
    mulr(c, fp, 1, 0);
    subss(c, fp, 0, lo(c, 1));
    let o = fp.ucomiss(lo(c, 0), g.u32(FLOOR)?);
    comi_order(c, o);
    lahf(c);
    stm(c, g, c.edi, 5)?;
    stm(c, g, at(c.edi, 4), 4)?;
    stm(c, g, at(c.edi, 8), 3)?;
    stm(c, g, sp(c, 0xc4), 0)?;
    g.set_u32(sp(c, 0x14), c.edx)?;
    if o != Some(Ordering::Equal) {
        // jp 0x2112e8
        ldm(c, g, 4, sp(c, 0xc4))?;
        return round(c, g, fp);
    }
    finish(c, g)
}

/// `0x211577`: nothing to sweep; fold the step into the position and
/// resolve it.
fn resolve(c: &mut CpuAbi, g: &mut impl Memory, fp: &mut Fp) -> Result {
    c.edx = g.u32(sp(c, 0xb0))?;
    mulr(c, fp, 1, 4);
    addm(c, fp, g, 1, c.edx)?;
    stm(c, g, c.edx, 1)?;
    ldm(c, g, 0, at(c.esi, 4))?;
    mulr(c, fp, 0, 4);
    addm(c, fp, g, 0, at(c.edx, 4))?;
    stm(c, g, at(c.edx, 4), 0)?;
    ldm(c, g, 0, at(c.esi, 8))?;
    mulr(c, fp, 0, 4);
    addm(c, fp, g, 0, at(c.edx, 8))?;
    c.esi = sp(c, 0x28);
    stm(c, g, at(c.edx, 8), 0)?;
    call(c, g, RESOLVE, AFTER_RESOLVE)
}

/// `0x2115b9`: the resolver returned.
fn after_resolve(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.eax = g.u32(sp(c, 0x28))?;
    if c.eax == u32::MAX {
        return finish(c, g);
    }
    c.ecx = g.u32(sp(c, 0xa8))?;
    c.edi = pop(c, g)?;
    g.set_u32(c.ecx, c.eax)?;
    c.eax = g.u32(sp(c, 0x28))?;
    c.ebx = pop(c, g)?;
    c.esi = pop(c, g)?;
    g.set_u32(at(c.ecx, 4), c.eax)?;
    c.eax = g.u32(sp(c, 4))?;
    c.ebp = pop(c, g)?;
    leave(c, g)
}
