//! `0x211b70`: the offset an effect record places on an object. AX is the
//! record index into the effect table (`0x4f9cc0`, 32-byte entries, count
//! `i16` at `0x4f9cbc`), EDI the output vector, two stack arguments (the
//! object handle word and a flag byte), `ret 8`.
//!
//! A bad index or an empty entry writes the fallback vector (`[0x4687a4]`'s
//! three words) and leaves. Otherwise the entry's object-type tag
//! (`0x4e3b44` table) gives a scale `+0x10`, `+0x14` a callee argument
//! (`0x211fd0`, with the handle and the frame's 3-float result); each
//! output component is the entry's float times `1 - scale` plus the
//! callee's. Flag bit 1 clears the scale to 0 first, bit 2 scales the
//! result by `1 - [tag+0x18]` again.
//!
//! The body replays retail register, spill and flag producer for each
//! exit; its one guest call runs as a call transfer resumed at the retail
//! site (the pattern of [`super::bsp_switch`]).
use crate::glue::{Memory, Result, add_flags, call, pop, push, ret};
use crate::queries::abi::regs::{self, load, lo, movaps, mulr, mulss, subss};
use runtime::CpuAbi;

pub const ENTRY: u32 = 0x0021_1b70;
pub const SITES: &[u32] = &[AFTER_CALL];
const AFTER_CALL: u32 = 0x0021_1bf7;
/// The callee: EDX the handle, EAX the 3-float result, one stack argument.
const PLACE: u32 = 0x0021_1fd0;

const COUNT: u32 = 0x004f_9cbc;
const TABLE: u32 = 0x004f_9cc0;
const FALLBACK: u32 = 0x0046_87a4;
const OBJECTS: u32 = 0x004e_0348;
const TAG_DATA: u32 = 0x004e_3b44;
const ONE: u32 = 0x0045_dbc0;

pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
    match pc {
        ENTRY => entry(c, g),
        AFTER_CALL => after_call(c, g),
        _ => unimplemented!("collision: effect_offset: entered at {pc:#x}"),
    }
}

/// The fallback vector to EDI, `ecx` the pointer's first word.
fn fallback(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.ecx = g.u32(FALLBACK)?;
    c.edx = g.u32(c.ecx)?;
    g.set_u32(c.edi, c.edx)?;
    c.eax = g.u32(c.ecx.wrapping_add(4))?;
    g.set_u32(c.edi.wrapping_add(4), c.eax)?;
    c.ecx = g.u32(c.ecx.wrapping_add(8))?;
    g.set_u32(c.edi.wrapping_add(8), c.ecx)?;
    c.ebx = pop(c, g)?;
    frame_ret(c, g)
}

fn frame_ret(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    add_flags(c, c.esp, 0xc);
    c.esp = c.esp.wrapping_add(0xc);
    ret(g, c, 8)
}

fn entry(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    // sub esp, 0Ch; test ax, ax; push ebx; mov bl, [esp+18h]
    c.esp = c.esp.wrapping_sub(0xc);
    push(c, g, c.ebx)?;
    c.ebx = (c.ebx & !0xff) | u32::from(g.u8(c.esp.wrapping_add(0x18))?);
    let index = c.eax as u16 as i16;
    if index < 0 || index >= g.u16(COUNT)? as i16 {
        return fallback(c, g);
    }
    c.eax = index as i32 as u32;
    push(c, g, c.esi)?;
    c.esi = (c.eax << 5).wrapping_add(TABLE);
    if g.u8(c.esi)? == 0 {
        // 0x211c7f: the same fallback, with ESI restored first.
        c.eax = g.u32(FALLBACK)?;
        c.ecx = g.u32(c.eax)?;
        g.set_u32(c.edi, c.ecx)?;
        c.edx = g.u32(c.eax.wrapping_add(4))?;
        g.set_u32(c.edi.wrapping_add(4), c.edx)?;
        c.eax = g.u32(c.eax.wrapping_add(8))?;
        c.esi = pop(c, g)?;
        g.set_u32(c.edi.wrapping_add(8), c.eax)?;
        c.ebx = pop(c, g)?;
        return frame_ret(c, g);
    }
    c.ecx = g.u32(OBJECTS)?;
    c.eax = c.eax.wrapping_mul(0x88);
    c.edx = g.u32(c.ecx.wrapping_add(0x88))?;
    c.eax = g.u32(c.eax.wrapping_add(c.edx).wrapping_add(0x50))?;
    c.ecx = g.u32(TAG_DATA)?;
    let mut fp = regs::begin(c, "effect offset");
    c.xmm[5] = [0; 16];
    c.eax = (c.eax & 0xffff) << 4;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(c.eax.wrapping_add(c.ecx).wrapping_add(8))?;
    if c.ebx & 1 == 0 {
        load(c, 5, g.u32(c.ebp.wrapping_add(0x10))?);
    }
    c.edx = g.u32(c.ebp.wrapping_add(0x14))?;
    load(c, 3, g.u32(c.ebp.wrapping_add(0x10))?);
    mulss(c, &mut fp, 3, g.u32(c.esi.wrapping_add(0x10))?);
    push(c, g, c.edx)?;
    c.edx = g.u32(c.esp.wrapping_add(0x20))?;
    c.eax = c.esp.wrapping_add(0x10);
    regs::end(c, &fp, "effect offset");
    call(c, g, PLACE, AFTER_CALL)
}

fn after_call(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    let mut fp = regs::begin(c, "effect offset");
    // test bl, 2 (kept for the je below); the SSE tail.
    load(c, 2, g.u32(c.esi.wrapping_add(0x14))?);
    load(c, 1, g.u32(ONE)?);
    movaps(c, 0, 1);
    let s5 = lo(c, 5);
    subss(c, &mut fp, 0, s5);
    mulr(c, &mut fp, 2, 0);
    regs::addss(c, &mut fp, 2, g.u32(c.esp.wrapping_add(0xc))?);
    g.set_u32(c.edi, lo(c, 2))?;
    load(c, 2, g.u32(c.esi.wrapping_add(0x18))?);
    mulr(c, &mut fp, 2, 0);
    regs::addss(c, &mut fp, 2, g.u32(c.esp.wrapping_add(0x10))?);
    g.set_u32(c.edi.wrapping_add(4), lo(c, 2))?;
    load(c, 2, g.u32(c.esi.wrapping_add(0x1c))?);
    mulr(c, &mut fp, 2, 0);
    regs::addss(c, &mut fp, 2, g.u32(c.esp.wrapping_add(0x14))?);
    g.set_u32(c.edi.wrapping_add(8), lo(c, 2))?;
    if c.ebx & 2 != 0 {
        let k = g.u32(c.ebp.wrapping_add(0x18))?;
        movaps(c, 0, 1);
        subss(c, &mut fp, 0, k);
        mulss(c, &mut fp, 0, g.u32(c.edi)?);
        g.set_u32(c.edi, lo(c, 0))?;
        movaps(c, 0, 1);
        subss(c, &mut fp, 0, k);
        mulss(c, &mut fp, 0, g.u32(c.edi.wrapping_add(4))?);
        g.set_u32(c.edi.wrapping_add(4), lo(c, 0))?;
        subss(c, &mut fp, 1, k);
        let s2 = lo(c, 2);
        mulss(c, &mut fp, 1, s2);
        g.set_u32(c.edi.wrapping_add(8), lo(c, 1))?;
    }
    regs::end(c, &fp, "effect offset");
    c.ebp = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    frame_ret(c, g)
}
