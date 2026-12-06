//! `0x212f40`: the built-in default for one game type kind. ESI is the
//! variant record, EDI the kind (`0..=0x1b`; larger leaves the record at
//! its common fields). The kind's table row (`0x445958`, 12-byte rows)
//! names the default: `0x19d220` clears the record to the base and the
//! name is copied (`0x3207ed`, `0x1f` characters) to `+4`; a jump table
//! of 28 entries then sets the kind's fields.
//!
//! The body replays retail register and flag producer for each of the
//! table's arms, and makes its three guest calls (`0x19d220`, `0x3207ed`
//! and, for kinds 3 and 4, `0xbfe20`) as call transfers resumed at the
//! retail site after each (the pattern of [`super::bsp_switch`]). Every
//! arm ends `pop ebp; pop ebx; ret`.
use crate::glue::{Memory, Result, add_flags, call, logic_flags, pop, push, ret, sub_flags};
use runtime::CpuAbi;

pub const ENTRY: u32 = 0x0021_2f40;
const RESET: u32 = 0x0019_d220;
const COPY: u32 = 0x0032_07ed;
const FLAGS: u32 = 0x000b_fe20;
const ROWS: u32 = 0x0044_5958;

pub const SITES: &[u32] = &[AFTER_RESET, AFTER_COPY, AFTER_FLAGS];
const AFTER_RESET: u32 = 0x0021_2f5d;
const AFTER_COPY: u32 = 0x0021_2f69;
const AFTER_FLAGS: u32 = 0x0021_2fe7;

fn at(base: u32, k: u32) -> u32 {
    base.wrapping_add(k)
}

fn low8(reg: u32, v: u32) -> u32 {
    (reg & !0xff) | (v & 0xff)
}

pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
    match pc {
        ENTRY => {
            push(c, g, c.ebx)?;
            push(c, g, c.ebp)?;
            c.eax = c.edi.wrapping_mul(3);
            c.ebp = g.u32(at(c.eax.wrapping_mul(4), ROWS))?;
            c.eax = at(c.eax.wrapping_mul(4), ROWS);
            c.eax = g.u32(at(c.eax, 8))?;
            push(c, g, c.eax)?;
            push(c, g, c.esi)?;
            call(c, g, RESET, AFTER_RESET)
        }
        AFTER_RESET => {
            push(c, g, 0x1f)?;
            c.ebx = at(c.esi, 4);
            push(c, g, c.ebp)?;
            push(c, g, c.ebx)?;
            call(c, g, COPY, AFTER_COPY)
        }
        AFTER_COPY => {
            c.ebp = 0;
            c.eax = 0x10;
            add_flags(c, c.esp, 0xc);
            c.esp = c.esp.wrapping_add(0xc);
            sub_flags(c, c.edi, 0x1b, 32);
            g.set_u16(at(c.ebx, 0x3e), c.ebp as u16)?;
            g.set_u32(at(c.esi, 0x78), c.eax)?;
            g.set_u32(at(c.esi, 0x74), c.eax)?;
            if c.edi > 0x1b {
                return leave(c, g);
            }
            kind(c, g)
        }
        AFTER_FLAGS => {
            let s = c.esi;
            g.set_u32(at(s, 0x54), 0x168)?;
            g.set_u8(at(s, 0xd4), 2)?;
            let v = g.u32(c.ebx)? & 0xffff_fffd;
            g.set_u32(c.ebx, v)?;
            logic_flags(c, v);
            g.set_u32(at(s, 0x84), c.ebp)?;
            c.ebp = pop(c, g)?;
            g.set_u8(at(s, 0xd6), 8)?;
            g.set_u8(at(s, 0xd7), 1)?;
            c.ebx = pop(c, g)?;
            ret(g, c, 0)
        }
        _ => unimplemented!("collision: variant_defaults: entered at {pc:#x}"),
    }
}

/// `0x213302`: `pop ebp; pop ebx; ret`.
fn leave(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    ret(g, c, 0)
}

/// `or dword [esi+k], imm` (or `and`): the flags of the result.
fn rmw(c: &mut CpuAbi, g: &mut impl Memory, k: u32, f: impl Fn(u32) -> u32) -> std::result::Result<u32, runtime::GuestFault> {
    let v = f(g.u32(at(c.esi, k))?);
    g.set_u32(at(c.esi, k), v)?;
    logic_flags(c, v);
    Ok(v)
}

/// The jump table at `0x213308`: one arm per kind.
fn kind(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    let s = c.esi;
    match c.edi {
        0 => {
            c.ebp = pop(c, g)?;
            g.set_u32(at(s, 0x50), 0xa)?;
        }
        1 | 24 => {
            c.ebp = pop(c, g)?;
            g.set_u32(at(s, 0x54), 0x168)?;
        }
        2 => {
            c.eax = g.u32(at(s, 0x48))? | 1;
            logic_flags(c, c.eax);
            c.ebp = pop(c, g)?;
            g.set_u32(at(s, 0x48), c.eax)?;
        }
        3 | 4 => {
            sub_flags(c, c.edi, 4, 32);
            c.ebx = at(s, 0x48);
            c.edx = low8(c.edx, u32::from(c.edi == 4));
            c.ecx = 0;
            logic_flags(c, 0);
            c.eax = c.ebx;
            return call(c, g, FLAGS, AFTER_FLAGS);
        }
        5 => {
            c.eax = low8(c.eax, 4);
            for k in [0xcf, 0xd0, 0xd1] {
                g.set_u8(at(s, k), 4)?;
            }
            c.eax = low8(c.eax, 6);
            c.ebp = pop(c, g)?;
            g.set_u32(at(s, 0x54), 0x168)?;
            g.set_u8(at(s, 0xd4), 3)?;
            g.set_u8(at(s, 0xd6), 9)?;
            g.set_u8(at(s, 0xd7), 1)?;
            g.set_u8(at(s, 0xd2), 6)?;
            g.set_u8(at(s, 0xd3), 6)?;
        }
        6 => {
            c.ebp = pop(c, g)?;
            g.set_u8(at(s, 0xd4), 0xe)?;
            g.set_u8(at(s, 0xd6), 4)?;
            g.set_u8(at(s, 0xd7), 1)?;
        }
        7 => {
            c.eax = low8(c.eax, 4);
            c.ebp = pop(c, g)?;
            g.set_u32(at(s, 0x50), 0xa)?;
            g.set_u8(at(s, 0xd4), 0xb)?;
            g.set_u8(at(s, 0xd6), 0xd)?;
            for k in [0xd7, 0xcf, 0xd0, 0xd1] {
                g.set_u8(at(s, k), 4)?;
            }
        }
        8 => {
            c.ebp = pop(c, g)?;
            g.set_u8(at(s, 0xd4), 5)?;
            g.set_u8(at(s, 0xd6), 0xb)?;
            g.set_u8(at(s, 0xd7), 1)?;
        }
        9 => {
            c.eax = low8(c.eax, 4);
            g.set_u8(at(s, 0xd4), 4)?;
            c.ecx = low8(c.ecx, 7);
            for k in [0xcf, 0xd0, 0xd1] {
                g.set_u8(at(s, k), 4)?;
            }
            c.eax = low8(c.eax, 6);
            c.ebp = pop(c, g)?;
            g.set_u32(at(s, 0x50), 0xa)?;
            g.set_u8(at(s, 0xd6), 0x11)?;
            g.set_u8(at(s, 0xd7), 1)?;
            g.set_u32(at(s, 0x88), 2)?;
            g.set_u8(at(s, 0xcd), 7)?;
            g.set_u8(at(s, 0xce), 7)?;
            g.set_u8(at(s, 0xd2), 6)?;
            g.set_u8(at(s, 0xd3), 6)?;
        }
        10 => {
            g.set_u8(at(s, 0xd4), 0xc)?;
            rmw(c, g, 0x48, |v| v & 0xffff_fffd)?;
            c.eax = low8(c.eax, 4);
            g.set_u8(at(s, 0xd7), 4)?;
            c.ecx = low8(c.ecx, 7);
            for k in [0xcf, 0xd0, 0xd1] {
                g.set_u8(at(s, k), 4)?;
            }
            c.eax = low8(c.eax, 6);
            c.ebp = pop(c, g)?;
            g.set_u8(at(s, 0xd6), 0xa)?;
            g.set_u8(at(s, 0xcd), 7)?;
            g.set_u8(at(s, 0xce), 7)?;
            g.set_u8(at(s, 0xd2), 6)?;
            g.set_u8(at(s, 0xd3), 6)?;
        }
        11 => {
            g.set_u32(at(s, 0x50), c.ebp)?;
            c.ebp = pop(c, g)?;
            g.set_u32(at(s, 0x4c), 5)?;
            g.set_u32(at(s, 0x7c), 1)?;
        }
        12 | 17 => {
            c.ebp = pop(c, g)?;
            g.set_u32(at(s, 0x54), 0x2d0)?;
        }
        13 => {
            c.eax = g.u32(at(s, 0xf0))? | 0xc;
            logic_flags(c, c.eax);
            c.ebp = pop(c, g)?;
            g.set_u32(at(s, 0xf0), c.eax)?;
        }
        14 => {
            rmw(c, g, 0xf0, |v| v | 0xc)?;
            c.eax = low8(c.eax, 4);
            c.ebp = pop(c, g)?;
            g.set_u8(at(s, 0xd4), 3)?;
            g.set_u8(at(s, 0xd6), 9)?;
            g.set_u8(at(s, 0xd7), 1)?;
            g.set_u8(at(s, 0xcf), 4)?;
            g.set_u8(at(s, 0xd1), 4)?;
        }
        15 => {
            c.eax = 1;
            c.ebp = pop(c, g)?;
            g.set_u32(at(s, 0x4c), 2)?;
            g.set_u32(at(s, 0x54), 0xb4)?;
            g.set_u32(at(s, 0x50), 1)?;
            g.set_u32(at(s, 0x104), 1)?;
        }
        16 | 19 => {
            c.ecx = 5;
            c.eax = 1;
            c.ebp = pop(c, g)?;
            g.set_u32(at(s, 0x4c), 2)?;
            if c.edi == 16 {
                g.set_u32(at(s, 0x54), 0x78)?;
                g.set_u32(at(s, 0x80), 5)?;
                g.set_u32(at(s, 0x50), 1)?;
                g.set_u32(at(s, 0x84), 5)?;
                g.set_u32(at(s, 0x104), 1)?;
                g.set_u32(at(s, 0xf4), 0xf)?;
            } else {
                g.set_u32(at(s, 0x80), 5)?;
                g.set_u32(at(s, 0x54), 0x78)?;
                g.set_u32(at(s, 0x50), 1)?;
                g.set_u32(at(s, 0x84), 5)?;
                g.set_u32(at(s, 0x104), 1)?;
                g.set_u32(at(s, 0xf4), 0x14)?;
            }
        }
        18 => {
            c.eax = 1;
            c.ebp = pop(c, g)?;
            g.set_u32(at(s, 0x4c), 2)?;
            g.set_u32(at(s, 0x50), 1)?;
            g.set_u32(at(s, 0x54), 0xb4)?;
            g.set_u32(at(s, 0x104), 1)?;
        }
        20 => {
            g.set_u32(at(s, 0x104), 2)?;
            g.set_u16(at(s, 0x108), 0xa)?;
            c.ebp = pop(c, g)?;
            g.set_u32(at(s, 0x54), 0x2d0)?;
        }
        21 => {
            c.ebp = pop(c, g)?;
            g.set_u32(at(s, 0x104), 2)?;
            g.set_u16(at(s, 0x108), 0xa)?;
        }
        22 => {
            g.set_u32(at(s, 0xa8), c.ebp)?;
            c.ebp = pop(c, g)?;
            g.set_u32(at(s, 0x54), 0x168)?;
        }
        23 => {
            c.edx = g.u32(at(s, 0x48))?;
            c.eax = 1;
            c.edx |= c.eax;
            logic_flags(c, c.edx);
            g.set_u32(at(s, 0x48), c.edx)?;
            c.ecx = g.u32(at(s, 0xf0))?;
            g.set_u32(at(s, 0xa8), c.ebp)?;
            c.ecx |= c.eax;
            logic_flags(c, c.ecx);
            c.ebp = pop(c, g)?;
            g.set_u32(at(s, 0x80), 0xa)?;
            g.set_u32(at(s, 0xf0), c.ecx)?;
            g.set_u32(at(s, 0x50), 0x3c)?;
        }
        25 => {
            rmw(c, g, 0x48, |v| v | 1)?;
            g.set_u32(at(s, 0xa8), c.ebp)?;
            c.ebp = pop(c, g)?;
            g.set_u32(at(s, 0x80), 0xa)?;
        }
        26 => {
            rmw(c, g, 0x48, |v| v | 1)?;
            g.set_u32(at(s, 0xa8), c.ebp)?;
            c.ebp = pop(c, g)?;
            g.set_u32(at(s, 0x84), 5)?;
            g.set_u16(at(s, 0xf2), 3)?;
            g.set_u32(at(s, 0x50), 0xb4)?;
        }
        27 => {
            rmw(c, g, 0x48, |v| v | 1)?;
            g.set_u32(at(s, 0x54), 0x2d0)?;
            g.set_u16(at(s, 0xf0), 5)?;
            g.set_u32(at(s, 0xa8), c.ebp)?;
            c.ebp = pop(c, g)?;
        }
        _ => unreachable!("kind above 0x1b is the default arm"),
    }
    c.ebx = pop(c, g)?;
    ret(g, c, 0)
}
