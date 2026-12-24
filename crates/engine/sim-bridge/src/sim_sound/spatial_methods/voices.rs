//! The platform's effect voices, its silent oscillator buffer and its codec's
//! setup and teardown.

use super::Stop;
use crate::sim_sound::callback_abi::cpu::*;
use runtime::{CpuAbi, Guest, TransferAbi};

pub(super) const EFFECT_VOICE: u32 = 0x0022_0b90;
pub(super) const OSCILLATOR: u32 = 0x0022_1490;
pub(super) const CODEC_INITIALIZE: u32 = 0x0021_ebc0;
pub(super) const CODEC_DISPOSE: u32 = 0x0021_ebe0;

const DEVICE: u32 = 0x0051_ebe4;
/// Where the physical pool's next allocation starts and how much it has given.
const POOL: u32 = 0x0051_0800;
const CODEC: u32 = 0x0047_f0e4;

/// Store `values` at their offsets from ESP, in order.
fn frame(c: &CpuAbi, m: &mut Guest, values: &[(u32, u32)]) -> Result<(), Stop> {
    for &(offset, value) in values {
        m.set_u32(c.esp.wrapping_add(offset), value)?;
    }
    Ok(())
}

/// `0x220b90(cl = flags, mixbin)`: the new voice's row in AX, or -1.
pub(super) fn effect_voice(c: &mut CpuAbi, m: &mut Guest, mut pc: u32) -> Result<TransferAbi, Stop> {
    loop {
        pc = match pc {
            EFFECT_VOICE => {
                c.esp = sub(c, c.esp, 0x80);
                c.edx = m.u32(DEVICE)?;
                push(c, m, c.esi)?;
                c.esi = 0;
                logic_flags(c, 0);
                let count = m.u16(c.edx.wrapping_add(6))?;
                low16(&mut c.esi, count);
                c.eax = or(c, c.eax, u32::MAX);
                sub_flags(c, u32::from(count), 0x40, 16);
                m.set_u32(c.esp.wrapping_add(8), c.esi)?;
                if count as i16 >= 0x40 {
                    return done(c, m);
                }
                return create_mixin(c, m);
            }
            0x0022_0c26 => {
                logic_flags(c, c.eax);
                if (c.eax as i32) < 0 {
                    0x0022_0cb5
                } else {
                    c.ecx = m.u32(c.esi)?;
                    push(c, m, c.ebp)?;
                    push(c, m, c.ecx)?;
                    return Ok(m.call(c, 0x0037_b66f, 0x0022_0c37)?);
                }
            }
            0x0022_0c37 => return route_mixin(c, m),
            0x0022_0caa => {
                c.edx = m.u32(c.esi)?;
                for value in [c.ebp, c.ebp, c.ebp, c.edx] {
                    push(c, m, value)?;
                }
                return Ok(m.call(c, 0x0037_b6df, 0x0022_0cb5)?);
            }
            0x0022_0cb5 => {
                if logic8(c, c.ebx as u8) == 0 {
                    m.set_u32(c.edi.wrapping_add(0x34), c.ebp)?;
                    return release(c, m);
                }
                return create_source(c, m);
            }
            0x0022_0d22 => {
                logic_flags(c, c.eax);
                if (c.eax as i32) < 0 {
                    // Give the row back.
                    c.ecx = m.u32(DEVICE)?;
                    c.edi = pop(c, m)?;
                    c.ebp = pop(c, m)?;
                    c.ebx = pop(c, m)?;
                    c.eax = or(c, c.eax, u32::MAX);
                    let at = c.ecx.wrapping_add(6);
                    let count = m.u16(at)?;
                    m.set_u16(at, count.wrapping_sub(1))?;
                    dec(c, u32::from(count), 16);
                    return done(c, m);
                }
                return route_source(c, m);
            }
            0x0022_0d83 => {
                c.eax = m.u32(c.esi)?;
                c.edx = m.u32(c.esp.wrapping_add(0x94))?;
                push(c, m, 1)?;
                push(c, m, 0x7f7f_ffff)?;
                push(c, m, c.eax)?;
                m.set_u32(c.edi, c.edx)?;
                return Ok(m.call(c, 0x0037_c620, 0x0022_0d9b)?);
            }
            0x0022_0d9b => {
                c.ecx = m.u32(c.esi)?;
                push(c, m, 1)?;
                push(c, m, 0x7f7f_ffff)?;
                push(c, m, c.ecx)?;
                return Ok(m.call(c, 0x0037_c644, 0x0022_0daa)?);
            }
            0x0022_0daa => {
                if logic8(c, c.ebx as u8) == 0 {
                    return release(c, m);
                }
                c.edx = m.u32(c.esi)?;
                for value in [c.ebp, c.ebp, c.ebp, c.edx] {
                    push(c, m, value)?;
                }
                return Ok(m.call(c, 0x0037_b6df, 0x0022_0db9)?);
            }
            0x0022_0db9 => return release(c, m),
            _ => unreachable!("no block at {pc:#x}"),
        };
    }
}

/// Take the next row and create its mix-in buffer.
fn create_mixin(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, Stop> {
    push(c, m, c.ebx)?;
    set_bl(c, c.ecx as u8);
    c.ecx = shr(c, c.ecx, 1);
    let second = logic8(c, c.ecx as u8 & 1);
    set_cl(c, second);
    m.set_u8(c.esp.wrapping_add(0xb), second)?;
    c.ecx = c.esi as i16 as u32;
    c.eax = c.esi.wrapping_add(1);
    c.ecx = imul(c, c.ecx, 0x3c);
    m.set_u16(c.edx.wrapping_add(6), c.eax as u16)?;
    c.eax = 0;
    logic_flags(c, 0);
    frame(c, m, &[(0x18, 0), (0x1c, 0)])?;
    push(c, m, c.ebp)?;
    push(c, m, c.edi)?;
    frame(c, m, &[(0x28, 0)])?;
    c.edi = c.ecx.wrapping_add(c.edx).wrapping_add(0x1a18);
    c.edx = m.u32(c.edx.wrapping_add(0x2ab0))?;
    c.ecx = m.u32(c.esp.wrapping_add(0x94))?;
    frame(c, m, &[(0x2c, 0), (0x30, 0)])?;
    c.ebp = 0;
    logic_flags(c, 0);
    push(c, m, c.ebp)?;
    frame(c, m, &[(0x38, 0)])?;
    c.esi = c.edi.wrapping_add(0x38);
    push(c, m, c.esi)?;
    c.eax = c.esp.wrapping_add(0x28);
    push(c, m, c.eax)?;
    push(c, m, c.edx)?;
    let first = logic8(c, c.ebx as u8 & 1);
    set_bl(c, first);
    frame(c, m, &[(0x30, 0x18), (0x34, 0x0010_0000), (0x44, c.ecx)])?;
    Ok(m.call(c, 0x0037_d4be, 0x0022_0c26)?)
}

/// Route the mix-in to six bins at full volume.
fn route_mixin(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, Stop> {
    c.ecx = m.u32(c.esi)?;
    c.eax = c.esp.wrapping_add(0x18);
    push(c, m, c.eax)?;
    c.edx = c.esp.wrapping_add(0x64);
    push(c, m, c.ecx)?;
    // Six pairs of a bin and its volume, the first bin zero as EBP is.
    for bin in 0..6 {
        let id = if bin == 0 { c.ebp } else { bin };
        frame(c, m, &[(0x68 + 8 * bin, id), (0x6c + 8 * bin, c.ebp)])?;
    }
    frame(c, m, &[(0x24, c.edx), (0x20, 6)])?;
    Ok(m.call(c, 0x0037_c5e4, 0x0022_0caa)?)
}

/// Create the voice that feeds the mix-in.
fn create_source(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, Stop> {
    let second = m.u8(c.esp.wrapping_add(0x13))?;
    set_bl(c, second);
    c.edx = m.u32(c.esp.wrapping_add(0x94))?;
    c.eax = 0;
    logic_flags(c, 0);
    sub_flags(c, 0, u32::from(second), 8);
    set_cl(c, second.wrapping_neg());
    frame(c, m, &[(0x48, 0), (0x4c, 0), (0x50, 0), (0x54, 0), (0x58, 0)])?;
    push(c, m, c.ebp)?;
    let carry = u32::from(second != 0);
    c.ecx = 0u32.wrapping_sub(carry);
    sub_flags(c, 0, carry, 32);
    c.ecx = and(c, c.ecx, 0x8_0000);
    c.ecx = add(c, c.ecx, 0x8_0000);
    c.ecx = or(c, c.ecx, 0x10);
    frame(c, m, &[(0x60, 0)])?;
    c.eax = m.u32(DEVICE)?;
    c.eax = m.u32(c.eax.wrapping_add(0x2ab0))?;
    frame(c, m, &[(0x50, c.ecx)])?;
    c.esi = c.edi.wrapping_add(0x34);
    push(c, m, c.esi)?;
    c.ecx = c.esp.wrapping_add(0x50);
    push(c, m, c.ecx)?;
    push(c, m, c.eax)?;
    frame(c, m, &[(0x58, 0x18), (0x6c, c.edx)])?;
    Ok(m.call(c, 0x0037_d4be, 0x0022_0d22)?)
}

/// Route the voice to its bins.
fn route_source(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, Stop> {
    c.ecx = m.u32(c.esi)?;
    c.eax = c.esp.wrapping_add(0x18);
    push(c, m, c.eax)?;
    c.edx = c.esp.wrapping_add(0x24);
    push(c, m, c.ecx)?;
    frame(
        c,
        m,
        &[
            (0x28, 6),
            (0x2c, c.ebp),
            (0x30, 8),
            (0x34, c.ebp),
            (0x38, 7),
            (0x3c, c.ebp),
        ],
    )?;
    frame(
        c,
        m,
        &[
            (0x40, 9),
            (0x44, c.ebp),
            (0x48, 0xa),
            (0x4c, c.ebp),
            (0x24, c.edx),
            (0x20, 5),
        ],
    )?;
    Ok(m.call(c, 0x0037_c5e4, 0x0022_0d83)?)
}

/// Return the row taken.
fn release(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, Stop> {
    let row = m.u16(c.esp.wrapping_add(0x14))?;
    low16(&mut c.eax, row);
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    done(c, m)
}

fn done(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, Stop> {
    c.esi = pop(c, m)?;
    c.esp = add(c, c.esp, 0x80);
    Ok(m.ret(c, 4)?)
}

/// `0x221490(buffer out)`: a looping buffer of 1000 silent bytes from the
/// physical pool.
pub(super) fn oscillator(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Result<TransferAbi, Stop> {
    match pc {
        OSCILLATOR => return describe(c, m),
        0x0022_153e => return allocate(c, m),
        0x0022_1577 => {
            c.eax = 0;
            logic_flags(c, 0);
            push(c, m, 0x3e8)?;
            c.ecx = 0xfa;
            c.edi = c.esi;
            // `rep stosd`.
            let step = if c.eflags & 0x400 != 0 { 4u32.wrapping_neg() } else { 4 };
            while c.ecx != 0 {
                m.set_u32(c.edi, c.eax)?;
                c.edi = c.edi.wrapping_add(step);
                c.ecx -= 1;
            }
            c.edx = m.u32(c.esp.wrapping_add(0x14))?;
            push(c, m, c.esi)?;
            push(c, m, c.edx)?;
            return Ok(m.call(c, 0x0037_cc4a, 0x0022_1592)?);
        }
        0x0022_1592 => {
            c.eax = m.u32(c.esp.wrapping_add(0x10))?;
            push(c, m, c.ebp)?;
            push(c, m, c.eax)?;
            return Ok(m.call(c, 0x0037_b6a7, 0x0022_159d)?);
        }
        0x0022_159d => {
            c.ecx = m.u32(c.esp.wrapping_add(0x10))?;
            push(c, m, 0xffff_d8f0)?;
            push(c, m, c.ecx)?;
            return Ok(m.call(c, 0x0037_b66f, 0x0022_15ac)?);
        }
        0x0022_15ac => {
            c.edx = m.u32(c.esp.wrapping_add(0x10))?;
            for value in [c.ebx, c.ebp, c.ebp, c.edx] {
                push(c, m, value)?;
            }
            return Ok(m.call(c, 0x0037_b6df, 0x0022_15b9)?);
        }
        0x0022_15b9 => {
            c.eax = m.u32(c.esp.wrapping_add(0x10))?;
            c.ecx = m.u32(c.esp.wrapping_add(0x58))?;
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            m.set_u32(c.ecx, c.eax)?;
            c.ebx = pop(c, m)?;
            c.esp = add(c, c.esp, 0x44);
            return Ok(m.ret(c, 4)?);
        }
        _ => unreachable!("no block at {pc:#x}"),
    }
}

/// Build the buffer and wave format descriptions and create the buffer.
fn describe(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, Stop> {
    c.esp = sub(c, c.esp, 0x44);
    c.eax = 0;
    logic_flags(c, 0);
    frame(c, m, &[(0x18, 0)])?;
    c.ecx = 0;
    logic_flags(c, 0);
    frame(c, m, &[(0x2c, 0), (0x1c, 0)])?;
    push(c, m, c.ebx)?;
    frame(c, m, &[(0x24, 0), (0x34, 0)])?;
    push(c, m, c.ebp)?;
    frame(c, m, &[(0x2c, 0), (0x3c, 0)])?;
    push(c, m, c.esi)?;
    m.set_u16(c.esp.wrapping_add(0x34), 0)?;
    frame(c, m, &[(0x44, 0)])?;
    c.edx = c.esp.wrapping_add(0x24);
    push(c, m, c.edi)?;
    frame(c, m, &[(0x4c, 0), (0x48, c.edx)])?;
    c.eax = c.esp.wrapping_add(0x18);
    c.edx = c.esp.wrapping_add(0x10);
    c.ebp = 0;
    logic_flags(c, 0);
    c.ebx = 1;
    frame(c, m, &[(0x4c, c.eax), (0x50, c.ecx)])?;
    push(c, m, c.edx)?;
    c.eax = c.esp.wrapping_add(0x40);
    c.edi = 0x3e8;
    c.ecx = c.esp.wrapping_add(0x24);
    push(c, m, c.eax)?;
    frame(c, m, &[(0x18, c.ebp)])?;
    m.set_u16(c.esp.wrapping_add(0x30), c.ebx as u16)?;
    m.set_u16(c.esp.wrapping_add(0x32), c.ebx as u16)?;
    frame(c, m, &[(0x34, c.edi), (0x38, c.edi)])?;
    m.set_u16(c.esp.wrapping_add(0x3c), c.ebx as u16)?;
    m.set_u16(c.esp.wrapping_add(0x3e), 8)?;
    m.set_u16(c.esp.wrapping_add(0x40), c.ebp as u16)?;
    frame(
        c,
        m,
        &[
            (0x44, 0x18),
            (0x4c, c.ebp),
            (0x20, c.ebx),
            (0x24, c.ecx),
            (0x28, 0xe),
            (0x2c, c.ebp),
        ],
    )?;
    Ok(m.call(c, 0x0037_d7de, 0x0022_153e)?)
}

/// Take the samples' room from the physical pool.
fn allocate(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, Stop> {
    c.edx = m.u32(POOL + 4)?;
    c.ecx = m.u32(POOL)?;
    c.ecx = add(c, c.ecx, c.edx);
    c.esi = c.ecx.wrapping_add(3);
    c.esi = and(c, c.esi, !3);
    c.eax = c.esi;
    c.eax = sub(c, c.eax, c.ecx);
    c.eax = add(c, c.eax, c.edi);
    c.edx = add(c, c.edx, c.eax);
    frame(c, m, &[(0x14, c.eax)])?;
    push(c, m, POOL + 8)?;
    c.edi = 4;
    c.eax = c.esp.wrapping_add(0x18);
    m.set_u32(POOL + 4, c.edx)?;
    Ok(m.call(c, 0x0016_3ba0, 0x0022_1577)?)
}

/// `0x21ebc0(configuration)`: start the codec, on the one that has it.
pub(super) fn codec_initialize(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Result<TransferAbi, Stop> {
    match pc {
        CODEC_INITIALIZE => {
            let configuration = m.u32(c.esp.wrapping_add(4))?;
            sub_flags(c, configuration, 1, 32);
            if configuration != 1 {
                return Ok(m.ret(c, 4)?);
            }
            push(c, m, c.edi)?;
            c.edi = 0x0047_f0d0;
            Ok(m.call(c, 0x002a_e1d0, 0x0021_ebd2)?)
        }
        0x0021_ebd2 => {
            c.edi = pop(c, m)?;
            Ok(m.ret(c, 4)?)
        }
        _ => unreachable!("no block at {pc:#x}"),
    }
}

/// `0x21ebe0()`: forget the codec.
pub(super) fn codec_dispose(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Result<TransferAbi, Stop> {
    assert_eq!(pc, CODEC_DISPOSE, "no block at {pc:#x}");
    c.eax = m.u32(CODEC)?;
    logic_flags(c, c.eax);
    if c.eax != 0 {
        m.set_u32(CODEC, 0)?;
    }
    Ok(m.ret(c, 0)?)
}
