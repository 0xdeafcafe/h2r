//! `0x2118c0`: the per-tick update of the effect table. For each object
//! record of the active structure (count at `+0x84`, `0x88`-byte records at
//! `+0x88`) whose `+0x50` tag handle is not `-1`, three of the entry's
//! scalars random-walk by a step drawn from the generator at `[0x4e7408] +
//! 4` (a linear congruential step, `s * 0x19660d + 0x3c6ef35f`; the top bit
//! picks the step's sign) and clamp to their ranges; the entry's
//! direction is then rebuilt from the record's vector (`+0x54..+0x5c`)
//! with the x87 `fpatan`, `fsqrt`, `fcos` and `fsin` the original runs. An
//! entry whose handle is `-1` is marked empty. The entry count is then
//! published (`0x4f9cbc`).
//!
//! The body replays retail register, spill and flag producer for each
//! exit, SSE operation by operation (`sim_core::det::Fp`) and the x87
//! sequence through the lifter's x87 model (`x87::abi`; its
//! transcendentals are not proven correctly rounded:
//! `x87::TRANSCENDENTAL_IS_CORRECTLY_ROUNDED`). It makes no guest call.
use crate::glue::{Memory, Result, add_flags, pop, push, ret};
use crate::queries::abi::regs::{self, addr, load, lo, movaps, mulr, mulss};
use crate::replay::{self, Fpu, POP, arith_op, src_kind, unary_op};
use runtime::CpuAbi;
use sim_core::det::Fp;
use x87::abi as fp87;

pub const ENTRY: u32 = 0x0021_18c0;
pub const SITES: &[u32] = &[];

const COUNTER: u32 = 0x004f_a0c0;
const STRUCTURE: u32 = 0x004e_0348;
const TAG_DATA: u32 = 0x004e_3b44;
const RANDOM: u32 = 0x004e_7408;
const TABLE: u32 = 0x004f_9cc0;
const PUBLISHED: u32 = 0x004f_9cbc;
const STEP_UP: u32 = 0x0045_dc7c;
const STEP_DOWN: u32 = 0x0045_e024;
const ONE: u32 = 0x0045_dbc0;
const LOW: u32 = 0x0045_dbcc;
const TURN: u32 = 0x0045_dbbc;

fn at(base: u32, k: u32) -> u32 {
    base.wrapping_add(k)
}

fn x87_done(code: u32) {
    assert_eq!(code >> 24, 0, "collision: effect update: x87 did not complete ({code:#x})");
}

/// `fld st(i)`.
fn ld_st(f: &mut Fpu, i: u32) {
    x87_done(fp87::ld_st(&mut f.0, i));
}

/// `fstp st(i)`.
fn stp_st(f: &mut Fpu, i: u32) {
    x87_done(fp87::st_st(&mut f.0, i, true));
}

/// `fstp dword [addr]`.
fn stp_mem(f: &mut Fpu, g: &mut impl Memory, to: u32) -> std::result::Result<(), runtime::GuestFault> {
    let (code, store) = fp87::st_f32(&f.0, 0);
    x87_done(code);
    g.set_u32(to, store.value)?;
    fp87::store_commit(&mut f.0, store.status, true);
    Ok(())
}

/// One generator step; the new state's top bit is returned (the `shr
/// 10h; shl 1; shr 10h` of the original), ESI holding it.
fn step(c: &mut CpuAbi, g: &mut impl Memory) -> std::result::Result<(), runtime::GuestFault> {
    c.esi = g.u32(at(c.edi, 4))?;
    c.esi = c.esi.wrapping_mul(0x0019_660d);
    c.esi = c.esi.wrapping_add(0x3c6e_f35f);
    g.set_u32(at(c.edi, 4), c.esi)?;
    shrink(c);
    Ok(())
}

fn shrink(c: &mut CpuAbi) {
    c.esi >>= 16;
    c.esi <<= 1;
    c.esi >>= 16;
}

/// `xmm1` the step (up when the bit is set), then the scalar at `slot`
/// is stepped and clamped between `low` and `xmm2`.
fn walk(
    c: &mut CpuAbi,
    g: &mut impl Memory,
    fp: &mut Fp,
    slot: u32,
    low: usize,
) -> std::result::Result<(), runtime::GuestFault> {
    movaps(c, 1, 4);
    if c.esi & 0xffff == 0 {
        movaps(c, 1, 5);
    }
    load(c, 0, g.u32(slot)?);
    addr(c, fp, 0, 1);
    let cmp = fp.comiss(lo(c, low), lo(c, 0));
    g.set_u32(slot, lo(c, 0))?;
    if replay::below_equal(cmp) {
        if !replay::below_equal(fp.comiss(lo(c, 0), lo(c, 2))) {
            movaps(c, 0, 2);
        }
    } else {
        movaps(c, 0, low);
    }
    g.set_u32(slot, lo(c, 0))?;
    Ok(())
}

pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
    assert_eq!(pc, ENTRY, "effect update: entered at {pc:#x}");
    // sub esp, 8; edx = ++[counter]; push ebx; ebx = [structure]
    c.esp = c.esp.wrapping_sub(8);
    c.edx = g.u32(COUNTER)?.wrapping_add(1);
    push(c, g, c.ebx)?;
    c.ebx = g.u32(STRUCTURE)?;
    g.set_u32(COUNTER, c.edx)?;
    c.ecx = g.u32(at(c.ebx, 0x84))?;
    c.eax = 0;
    g.set_u32(at(c.esp, 8), c.eax)?;
    if (c.ecx as i32) <= 0 {
        // mov cx, [ebx+84h]; mov [4F9CBCh], cx
        c.ecx = (c.ecx & !0xffff) | u32::from(g.u16(at(c.ebx, 0x84))?);
        g.set_u16(PUBLISHED, c.ecx as u16)?;
        return finish(c, g);
    }
    let mut sse = regs::begin(c, "effect update");
    let fp = &mut sse;
    load(c, 4, g.u32(STEP_UP)?);
    load(c, 5, g.u32(STEP_DOWN)?);
    c.xmm[6] = [0; 16];
    load(c, 2, g.u32(ONE)?);
    load(c, 3, g.u32(LOW)?);
    push(c, g, c.ebp)?;
    c.ebp = g.u32(TAG_DATA)?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.edi = g.u32(RANDOM)?;
    loop {
        c.edx = g.u32(at(c.ebx, 0x88))?;
        c.ecx = c.eax.wrapping_mul(0x88).wrapping_add(c.edx);
        c.edx = g.u32(at(c.ecx, 0x50))?;
        c.eax = (c.eax << 5).wrapping_add(TABLE);
        if c.edx == u32::MAX {
            g.set_u8(c.eax, 0)?;
        } else {
            // The first step's loads are interleaved with the handle's tag
            // lookup in the original; the memory effects are the same.
            c.esi = g.u32(at(c.edi, 4))?;
            c.esi = c.esi.wrapping_mul(0x0019_660d);
            c.edx &= 0xffff;
            c.esi = c.esi.wrapping_add(0x3c6e_f35f);
            c.edx <<= 4;
            c.edx = g.u32(c.edx.wrapping_add(c.ebp).wrapping_add(8))?;
            g.set_u32(at(c.edi, 4), c.esi)?;
            shrink(c);
            walk(c, g, fp, at(c.eax, 4), 6)?;
            step(c, g)?;
            walk(c, g, fp, at(c.eax, 0xc), 3)?;
            step(c, g)?;
            walk(c, g, fp, at(c.eax, 8), 3)?;
            g.set_u32(at(c.esp, 0x10), lo(c, 0))?;
            load(c, 0, g.u32(at(c.edx, 4))?);
            regs::subss(c, fp, 0, g.u32(c.edx)?);
            mulss(c, fp, 0, g.u32(at(c.eax, 4))?);
            regs::addss(c, fp, 0, g.u32(c.edx)?);
            g.set_u32(at(c.eax, 0x10), lo(c, 0))?;
            direction(c, g, fp)?;
            g.set_u8(c.eax, 1)?;
        }
        // eax = [esp+14h] + 1; movsx; the count again
        c.eax = g.u32(at(c.esp, 0x14))?;
        c.ecx = g.u32(at(c.ebx, 0x84))?;
        c.eax = c.eax.wrapping_add(1);
        g.set_u32(at(c.esp, 0x14), c.eax)?;
        c.eax = c.eax as u16 as i16 as i32 as u32;
        if (c.eax as i32) >= (c.ecx as i32) {
            break;
        }
    }
    regs::end(c, &sse, "effect update");
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.eax = (c.eax & !0xffff) | (c.ecx & 0xffff);
    c.ebp = pop(c, g)?;
    g.set_u16(PUBLISHED, c.eax as u16)?;
    finish(c, g)
}

/// `0x211b13`: `pop ebx; add esp, 8; ret`.
fn finish(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.ebx = pop(c, g)?;
    add_flags(c, c.esp, 8);
    c.esp = c.esp.wrapping_add(8);
    ret(g, c, 0)
}

/// `0x211a4c`..`0x211ae5`: the entry's direction from its record's vector
/// and the scalars just stepped.
fn direction(c: &mut CpuAbi, g: &mut impl Memory, fp: &mut Fp) -> std::result::Result<(), runtime::GuestFault> {
    let mut f = Fpu::new(c, "effect update", 5);
    let rec = c.ecx;
    f.fld32(g.u32(at(rec, 0x58))?);
    f.fld32(g.u32(at(rec, 0x54))?);
    f.unary(unary_op::PATAN);
    f.fld32(g.u32(at(rec, 0x58))?);
    f.fld32(g.u32(at(rec, 0x54))?);
    f.fld32(g.u32(at(rec, 0x5c))?);
    ld_st(&mut f, 2);
    f.arith(arith_op::MUL | POP, 3, src_kind::ST, 0);
    ld_st(&mut f, 1);
    f.arith(arith_op::MUL, 0, src_kind::ST, 2);
    f.arith(arith_op::ADD | POP, 3, src_kind::ST, 0);
    f.xch(2);
    f.unary(unary_op::SQRT);
    f.xch(2);
    f.xch(1);
    f.xch(2);
    f.unary(unary_op::PATAN);
    stp_st(&mut f, 1);
    f.fld32(g.u32(at(c.edx, 0xc))?);
    f.arith(arith_op::MUL, 0, src_kind::F32, u64::from(g.u32(at(c.eax, 0xc))?));
    f.arith(arith_op::MUL, 0, src_kind::F32, u64::from(g.u32(TURN)?));
    f.arith(arith_op::ADD | POP, 1, src_kind::ST, 0);
    f.fld32(g.u32(at(c.esp, 0x10))?);
    f.arith(arith_op::MUL, 0, src_kind::F32, u64::from(g.u32(at(c.edx, 8))?));
    f.arith(arith_op::MUL, 0, src_kind::F32, u64::from(g.u32(TURN)?));
    f.arith(arith_op::ADD, 0, src_kind::ST, 2);
    ld_st(&mut f, 1);
    f.unary(unary_op::COS);
    ld_st(&mut f, 1);
    f.unary(unary_op::COS);
    f.arith(arith_op::MUL, 0, src_kind::ST, 1);
    stp_mem(&mut f, g, at(c.eax, 0x14))?;
    f.xch(1);
    f.unary(unary_op::SIN);
    f.arith(arith_op::MUL, 0, src_kind::ST, 1);
    stp_mem(&mut f, g, at(c.eax, 0x18))?;
    stp_st(&mut f, 0);
    f.unary(unary_op::SIN);
    stp_st(&mut f, 1);
    stp_mem(&mut f, g, at(c.eax, 0x1c))?;
    f.commit(c);
    // The scale: xmm0 = [ecx+60h] * [eax+10h]; each component times it.
    load(c, 0, g.u32(at(rec, 0x60))?);
    mulss(c, fp, 0, g.u32(at(c.eax, 0x10))?);
    for k in [0x14, 0x18, 0x1c] {
        load(c, 1, g.u32(at(c.eax, k))?);
        mulr(c, fp, 1, 0);
        g.set_u32(at(c.eax, k), lo(c, 1))?;
    }
    Ok(())
}
