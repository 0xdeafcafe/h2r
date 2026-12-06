//! `0x212c20`: find a game variant by name. Three stack arguments (`ret
//! 0xc`): a name (wide string), an optional variant record to fill (`0x130`
//! bytes) and an optional output for the handle; AL is 1 when found.
//!
//! For each variant kind `1..=9` it enumerates the kind's handles
//! (`0x215900`, up to `0x1000`), names each (`0x215b50`) and compares the
//! name (`0x320e4c`); the first match is checked against the record's
//! kind by `0x212bc0` when a record is wanted, and its handle stored. An
//! empty name with a record asks for the built-in default: the record is
//! filled in place by the retail's field writes.
//!
//! The frame is `0x433c` bytes (bought by the stack probe `0x320560`).
//! The body replays the frame's offsets exactly, since every callee reads
//! and writes them, and makes its seven guest calls as call transfers
//! resumed at the retail site after each (the pattern of
//! [`super::bsp_switch`]).
use crate::glue::{Memory, Result, add_flags, call, pop, push, ret};
use runtime::CpuAbi;

pub const ENTRY: u32 = 0x0021_2c20;
const PROBE: u32 = 0x0032_0560;
const ENUMERATE: u32 = 0x0021_5900;
const NAME: u32 = 0x0021_5b50;
const COMPARE: u32 = 0x0032_0e4c;
const VALID: u32 = 0x0021_2bc0;
const STRING: u32 = 0x001a_0180;
const COPY: u32 = 0x0032_07ed;

pub const SITES: &[u32] = &[
    AFTER_PROBE,
    AFTER_ENUMERATE,
    AFTER_NAME,
    AFTER_COMPARE,
    AFTER_VALID,
    AFTER_STRING,
    AFTER_COPY,
];
const AFTER_PROBE: u32 = 0x0021_2c2a;
const AFTER_ENUMERATE: u32 = 0x0021_2c8a;
const AFTER_NAME: u32 = 0x0021_2cb0;
const AFTER_COMPARE: u32 = 0x0021_2cbe;
const AFTER_VALID: u32 = 0x0021_2ce8;
const AFTER_STRING: u32 = 0x0021_2d8e;
const AFTER_COPY: u32 = 0x0021_2da2;

const FRAME: u32 = 0x433c;
/// The scenario's header; `+0x16c` the handle whose tag names the default.
const SCENARIO: u32 = 0x004e_034c;
const TAG_DATA: u32 = 0x004e_3b44;

fn at(base: u32, k: u32) -> u32 {
    base.wrapping_add(k)
}

fn low8(reg: u32, v: u32) -> u32 {
    (reg & !0xff) | (v & 0xff)
}

pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
    match pc {
        ENTRY => {
            c.eax = FRAME;
            call(c, g, PROBE, AFTER_PROBE)
        }
        AFTER_PROBE => {
            c.ecx = g.u32(at(c.esp, 0x4348))?;
            push(c, g, c.ebx)?;
            push(c, g, c.ebp)?;
            c.ebx = 0;
            c.eax = low8(c.eax, 0);
            push(c, g, c.esi)?;
            push(c, g, c.edi)?;
            let s = c.esp;
            g.set_u8(at(s, 0x13), c.eax as u8)?;
            if c.ecx != 0 {
                g.set_u32(c.ecx, u32::MAX)?;
            }
            c.ecx = g.u32(at(s, 0x4350))?;
            if g.u16(c.ecx)? == 0 {
                return default_record(c, g);
            }
            c.ecx = 1;
            g.set_u32(at(s, 0x14), c.ecx)?;
            next_kind(c, g)
        }
        AFTER_ENUMERATE => {
            let s = c.esp;
            c.ebp = u32::from(g.u16(at(s, 0x18))?);
            c.edi = 0;
            if (c.ebp as i32) <= 0 {
                return kind_done(c, g);
            }
            name_entry(c, g)
        }
        AFTER_NAME => {
            let s = c.esp;
            c.ecx = g.u32(at(s, 0x4350))?;
            push(c, g, c.ecx)?;
            push(c, g, c.eax)?;
            call(c, g, COMPARE, AFTER_COMPARE)
        }
        AFTER_COMPARE => {
            add_flags(c, c.esp, 8);
            c.esp = c.esp.wrapping_add(8);
            if c.eax == 0 {
                return matched(c, g);
            }
            c.edi = c.edi.wrapping_add(1);
            if (c.edi as i32) < (c.ebp as i32) {
                return name_entry(c, g);
            }
            kind_done(c, g)
        }
        AFTER_VALID => {
            let s = c.esp;
            g.set_u8(at(s, 0x13), c.eax as u8)?;
            if c.eax & 0xff == 0 {
                return kind_done(c, g);
            }
            store_handle(c, g)
        }
        AFTER_STRING => copy_name(c, g),
        AFTER_COPY => fill_default(c, g),
        _ => unimplemented!("collision: variant_find: entered at {pc:#x}"),
    }
}

/// `0x212c60`: the next kind, unless a match is already found.
fn next_kind(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    if c.eax & 0xff != 0 {
        return exit(c, g);
    }
    push(c, g, 1)?;
    c.edx = at(c.esp, 0x350);
    push(c, g, c.edx)?;
    c.eax = at(c.esp, 0x20);
    push(c, g, c.eax)?;
    push(c, g, c.ecx)?;
    push(c, g, 0xff)?;
    g.set_u32(at(c.esp, 0x2c), 0x1000)?;
    call(c, g, ENUMERATE, AFTER_ENUMERATE)
}

/// `0x212ca0`: name the handle EDI of the list and compare it.
fn name_entry(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    let s = c.esp;
    c.edx = g.u32(at(s, c.edi.wrapping_mul(4).wrapping_add(0x34c)))?;
    c.esi = at(s, 0x1c);
    call(c, g, NAME, AFTER_NAME)
}

/// `0x212ccc`: the name matched; check the record's kind when one is wanted.
fn matched(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    let s = c.esp;
    c.eax = g.u32(at(s, 0x4354))?;
    g.set_u8(at(s, 0x13), 1)?;
    if c.eax != 0 {
        c.edx = g.u32(at(s, c.edi.wrapping_mul(4).wrapping_add(0x34c)))?;
        return call(c, g, VALID, AFTER_VALID);
    }
    store_handle(c, g)
}

/// `0x212cf0`: store the handle through the optional output.
fn store_handle(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    let s = c.esp;
    c.eax = g.u32(at(s, 0x4358))?;
    if c.eax != 0 {
        c.edx = g.u32(at(s, c.edi.wrapping_mul(4).wrapping_add(0x34c)))?;
        g.set_u32(c.eax, c.edx)?;
    }
    kind_done(c, g)
}

/// `0x212d04`: the next kind while it is at most 9.
fn kind_done(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    let s = c.esp;
    c.ecx = g.u32(at(s, 0x14))?;
    c.eax = low8(c.eax, u32::from(g.u8(at(s, 0x13))?));
    c.ecx = c.ecx.wrapping_add(1);
    g.set_u32(at(s, 0x14), c.ecx)?;
    if (c.ecx as i32) <= 9 {
        return next_kind(c, g);
    }
    exit(c, g)
}

/// `0x212d1a` / `0x212eac`: the frame, the flags of `add esp` and the return.
fn exit(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    add_flags(c, c.esp, FRAME);
    c.esp = c.esp.wrapping_add(FRAME);
    ret(g, c, 0xc)
}

/// `0x212d27`: an empty name asks for the default record.
fn default_record(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    let s = c.esp;
    c.ebp = g.u32(at(s, 0x4354))?;
    if c.ebp == 0 {
        return exit(c, g);
    }
    c.eax = 0;
    c.ecx = 0x4c;
    c.edi = at(s, 0x1c);
    for i in 0..0x4c {
        g.set_u32(at(c.edi, 4 * i), 0)?;
    }
    c.edi = at(c.edi, 0x130);
    c.ecx = 0;
    c.eax = g.u32(SCENARIO)?;
    g.set_u16(at(s, 0x14c), 0)?;
    if c.eax != 0 {
        c.eax = g.u32(at(c.eax, 0x16c))?;
        if c.eax != u32::MAX {
            c.ecx = g.u32(TAG_DATA)?;
            c.eax = (c.eax & 0xffff) << 4;
            c.edx = g.u32(c.eax.wrapping_add(c.ecx).wrapping_add(8))?;
            c.eax = g.u32(at(c.edx, 4))?;
            c.eax = g.u32(at(c.eax, 0x1c))?;
            if c.eax != u32::MAX {
                c.ecx = at(s, 0x14c);
                push(c, g, c.ecx)?;
                c.edi = 0x0e00_0780;
                return call(c, g, STRING, AFTER_STRING);
            }
        }
    }
    copy_name(c, g)
}

/// `0x212d8e`: copy the default's name into the record.
fn copy_name(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    push(c, g, 0x1f)?;
    c.edx = at(c.esp, 0x150);
    push(c, g, c.edx)?;
    c.eax = at(c.esp, 0x28);
    push(c, g, c.eax)?;
    call(c, g, COPY, AFTER_COPY)
}

/// `0x212da2`: the record's default fields, then copied to the caller.
fn fill_default(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    let s0 = c.esp;
    c.eax = g.u32(at(s0, 0x70))?;
    c.edx = g.u32(at(s0, 0x118))?;
    c.eax = (c.eax & 0xffff_8f9a) | 0x0f9a;
    g.set_u32(at(s0, 0x70), c.eax)?;
    c.ecx = 2;
    c.eax = 0x10;
    g.set_u32(at(s0, 0x9c), c.eax)?;
    g.set_u32(at(s0, 0xa0), c.eax)?;
    c.eax = 5;
    c.edx &= 0xffff_fffa;
    add_flags(c, c.esp, 0xc);
    c.esp = c.esp.wrapping_add(0xc);
    c.edx |= c.ecx;
    let s = c.esp;
    g.set_u32(at(s, 0x60), c.ecx)?;
    g.set_u32(at(s, 0xc4), c.ecx)?;
    g.set_u32(at(s, 0x9c), c.eax)?;
    g.set_u32(at(s, 0xa0), c.eax)?;
    c.ecx = 0x4c;
    c.esi = at(s, 0x1c);
    c.edi = c.ebp;
    g.set_u16(at(s, 0x5e), 0)?;
    g.set_u8(at(s, 0x1f), 0xff)?;
    g.set_u32(at(s, 0x68), 0)?;
    g.set_u32(at(s, 0x6c), 0x19)?;
    g.set_u32(at(s, 0x70), 0x1e0)?;
    g.set_u32(at(s, 0x74), 0)?;
    g.set_u32(at(s, 0x98), 0)?;
    g.set_u32(at(s, 0xa4), 0)?;
    g.set_u32(at(s, 0xc0), 0)?;
    g.set_u32(at(s, 0xc8), 0xa)?;
    g.set_u32(at(s, 0xcc), 0)?;
    for k in 0xe8..=0xf3 {
        g.set_u8(at(s, k), 0)?;
    }
    g.set_u32(at(s, 0x10c), c.edx)?;
    for i in 0..0x4c {
        let v = g.u32(at(c.esi, 4 * i))?;
        g.set_u32(at(c.edi, 4 * i), v)?;
    }
    c.esi = at(c.esi, 0x130);
    c.edi = at(c.edi, 0x130);
    c.ecx = 0;
    c.eax = low8(c.eax, 1);
    exit(c, g)
}
