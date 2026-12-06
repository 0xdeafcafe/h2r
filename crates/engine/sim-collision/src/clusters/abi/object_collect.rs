//! `0x2116f0`: the object collector over a filter. EDX names the query; the
//! callee `0xc8a40` fills a `0x40`-entry buffer of (handle, word, record)
//! triples on the frame; each entry passes the object filter `0x211830`,
//! the bit test of the second argument (a table row's flag bits, `0xc8f60`
//! when the third is 1 or 2) and is copied to the caller's output (`a3`),
//! up to the capacity `a4`. EAX is the number copied. The stack arguments
//! are `(a0, a1, a2, a3, a4)`, `ret 0x14`.
//!
//! The port replays the frame as the original builds it and makes its
//! three guest calls as call transfers resumed at the retail site after
//! each (the pattern of [`super::bsp_switch`]).
use crate::glue::{Memory, Result, add_flags, call, pop, push, ret};
use runtime::CpuAbi;

pub const ENTRY: u32 = 0x0021_16f0;
/// The entry fill the frame's buffer: `(edx, buffer, count, 0x40)`.
const COLLECT: u32 = 0x000c_8a40;
/// The object filter, a ported thunk (`OBJECT_FILTER`).
const FILTER: u32 = 0x0021_1830;
/// The row bit lookup: EAX is the handle, one stack argument; `-1` when none.
const ROW: u32 = 0x000c_8f60;

pub const SITES: &[u32] = &[AFTER_COLLECT, AFTER_FILTER, AFTER_TWO, AFTER_ONE];
const AFTER_COLLECT: u32 = 0x0021_170f;
const AFTER_FILTER: u32 = 0x0021_1758;
const AFTER_TWO: u32 = 0x0021_17c0;
const AFTER_ONE: u32 = 0x0021_17d0;

fn low8(reg: u32, v: u32) -> u32 {
    (reg & !0xff) | (v & 0xff)
}

pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
    match pc {
        ENTRY => {
            // sub esp, 30Ch; push ebp; push 40h; lea eax,[esp+8]; push eax;
            // lea ecx,[esp+18h]; push ecx; xor ebp,ebp; push edx
            c.esp = c.esp.wrapping_sub(0x30c);
            push(c, g, c.ebp)?;
            push(c, g, 0x40)?;
            c.eax = c.esp.wrapping_add(8);
            push(c, g, c.eax)?;
            c.ecx = c.esp.wrapping_add(0x18);
            push(c, g, c.ecx)?;
            c.ebp = 0;
            push(c, g, c.edx)?;
            g.set_u32(c.esp.wrapping_add(0x14), c.ebp)?;
            call(c, g, COLLECT, AFTER_COLLECT)
        }
        AFTER_COLLECT => {
            // movsx eax, word [esp+4]; cmp eax, ebp; mov [esp+0Ch], ebp; jle
            c.eax = g.u16(c.esp.wrapping_add(4))? as i16 as i32 as u32;
            g.set_u32(c.esp.wrapping_add(0xc), c.ebp)?;
            if (c.eax as i32) <= (c.ebp as i32) {
                return done(c, g);
            }
            c.eax = g.u32(c.esp.wrapping_add(0x320))?;
            push(c, g, c.esi)?;
            push(c, g, c.ebx)?;
            g.set_u32(c.esp.wrapping_add(0x10), c.eax)?;
            c.esi = c.esp.wrapping_add(0x20);
            push(c, g, c.edi)?;
            next(c, g)
        }
        AFTER_FILTER => {
            // test al, al; je skip
            if c.eax & 0xff == 0 {
                return skip(c, g);
            }
            c.eax = g.u32(c.esp.wrapping_add(0x324))?;
            // cmp eax, 3; ja bit_table
            if c.eax > 3 {
                return bit_table(c, g);
            }
            match c.eax {
                0 => {
                    c.edx = g.u32(c.esi)?;
                    c.eax = g.u32(c.edx)?;
                    c.eax >>= 2;
                    c.eax = low8(c.eax, !c.eax);
                    flag_bit(c, g)
                }
                1 => {
                    c.eax = g.u32(c.esi)?;
                    c.eax = g.u32(c.eax)?;
                    c.eax >>= 3;
                    flag_bit(c, g)
                }
                2 => {
                    c.ecx = g.u32(c.esi)?;
                    c.eax = g.u32(c.ecx)?;
                    c.edx = c.eax;
                    c.edx >>= 2;
                    if c.edx & 1 != 0 {
                        return skip(c, g);
                    }
                    c.eax >>= 3;
                    if c.eax & 1 == 0 {
                        return bit_table(c, g);
                    }
                    skip(c, g)
                }
                _ => {
                    c.eax = g.u32(c.esi)?;
                    c.eax = g.u32(c.eax)?;
                    c.eax >>= 2;
                    flag_bit(c, g)
                }
            }
        }
        AFTER_TWO => {
            // cmp eax, -1; sete al
            c.eax = low8(c.eax, u32::from(c.eax == u32::MAX));
            bit_result(c, g)
        }
        AFTER_ONE => {
            // cmp eax, -1; setne al
            c.eax = low8(c.eax, u32::from(c.eax != u32::MAX));
            bit_result(c, g)
        }
        _ => unimplemented!("collision: object_collect: entered at {pc:#x}"),
    }
}

/// `0x211732`: the loop head; the entry's fields and the filter call.
fn next(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    // cmp ebp, [esp+330h]; jge exit
    if (c.ebp as i32) >= (g.u32(c.esp.wrapping_add(0x330))? as i32) {
        return exit(c, g);
    }
    c.edi = (c.edi & !0xffff) | u32::from(g.u16(c.esi.wrapping_sub(4))?);
    c.ebx = g.u32(c.esi.wrapping_sub(8))?;
    c.ecx = c.edi as u16 as i16 as i32 as u32;
    push(c, g, c.ecx)?;
    c.ecx = g.u32(c.esp.wrapping_add(0x324))?;
    c.edx = c.ebx;
    call(c, g, FILTER, AFTER_FILTER)
}

/// `0x2117a5`: `and al, 1; test al, al; je skip`, then the bit table.
fn flag_bit(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.eax = low8(c.eax, c.eax & 1);
    if c.eax & 0xff == 0 {
        return skip(c, g);
    }
    bit_table(c, g)
}

/// `0x2117ab`: the third argument picks the row lookup; any other value
/// keeps the entry.
fn bit_table(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.eax = g.u32(c.esp.wrapping_add(0x328))?;
    c.eax = c.eax.wrapping_sub(1);
    if c.eax == 0 {
        push(c, g, c.edi)?;
        c.eax = c.ebx;
        return call(c, g, ROW, AFTER_ONE);
    }
    c.eax = c.eax.wrapping_sub(1);
    if c.eax != 0 {
        return store(c, g);
    }
    push(c, g, c.edi)?;
    c.eax = c.ebx;
    call(c, g, ROW, AFTER_TWO)
}

/// `0x2117d6`: `test al, al; je skip`.
fn bit_result(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    if c.eax & 0xff == 0 {
        return skip(c, g);
    }
    store(c, g)
}

/// `0x2117da`: copy the entry's triple to the output and advance it.
fn store(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.eax = g.u32(c.esp.wrapping_add(0x14))?;
    c.edx = g.u32(c.esi.wrapping_sub(8))?;
    c.ecx = c.eax;
    g.set_u32(c.ecx, c.edx)?;
    c.edx = g.u32(c.esi.wrapping_sub(4))?;
    g.set_u32(c.ecx.wrapping_add(4), c.edx)?;
    c.edx = g.u32(c.esi)?;
    c.ebp = c.ebp.wrapping_add(1);
    c.eax = c.eax.wrapping_add(0xc);
    g.set_u32(c.ecx.wrapping_add(8), c.edx)?;
    g.set_u32(c.esp.wrapping_add(0x14), c.eax)?;
    skip(c, g)
}

/// `0x2117f8`: the next entry, while the index is below the count.
fn skip(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.eax = g.u32(c.esp.wrapping_add(0x18))?;
    c.ecx = g.u16(c.esp.wrapping_add(0x10))? as i16 as i32 as u32;
    c.eax = c.eax.wrapping_add(1);
    c.esi = c.esi.wrapping_add(0xc);
    g.set_u32(c.esp.wrapping_add(0x18), c.eax)?;
    if (c.eax as i32) < (c.ecx as i32) {
        return next(c, g);
    }
    exit(c, g)
}

/// `0x211811`: restore the three callee-saved registers.
fn exit(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.edi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esi = pop(c, g)?;
    done(c, g)
}

/// `0x211814`: the count, the frame and the `add esp` flags.
fn done(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.eax = c.ebp;
    c.ebp = pop(c, g)?;
    add_flags(c, c.esp, 0x30c);
    c.esp = c.esp.wrapping_add(0x30c);
    ret(g, c, 0x14)
}
