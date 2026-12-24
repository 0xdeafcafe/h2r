//! The Xbox voices' setup: mixbins, formats, stream sources, effect data and
//! the low-frequency buffer. DirectSound stays behind its guest calls.
//! Blocks carry their retail addresses.

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

use crate::sim_sound::callback_abi::cpu::*;

pub(super) const MIXBIN_CONFIG: u32 = 0x0021_e3b0;
pub(super) const HEADROOM: u32 = 0x0021_f490;
pub(super) const WAVEFORMAT: u32 = 0x0021_e410;
pub(super) const SOURCE: u32 = 0x0021_f4e0;
pub(super) const CALLBACK: u32 = 0x0022_0730;
pub(super) const EFFECT_DATA: u32 = 0x0021_f960;
pub(super) const LOW_FREQUENCY: u32 = 0x0021_f720;
const DEVICE: u32 = 0x0051_ebe4;
const EFFECTS: u32 = 0x0051_0c90;

/// `0x21e3b0(esi = configuration)`: swap the mixbin configuration object.
pub(super) fn mixbin_config(c: &mut CpuAbi, m: &mut Guest, mut pc: u32) -> Result<TransferAbi, GuestFault> {
    loop {
        pc = match pc {
            MIXBIN_CONFIG => {
                c.eax = m.u32(DEVICE)?;
                c.ecx = m.u32(c.eax.wrapping_add(0x2ab4))?;
                logic_flags(c, c.ecx);
                if c.ecx != 0 {
                    c.eax = c.ecx;
                    c.edx = m.u32(c.eax)?;
                    let release = m.u32(c.edx.wrapping_add(4))?;
                    return m.call(c, release, 0x0021_e3c6);
                }
                0x0021_e3cb
            }
            0x0021_e3c6 => {
                c.eax = m.u32(DEVICE)?;
                0x0021_e3cb
            }
            0x0021_e3cb => {
                c.ecx = and(c, c.ecx, 0);
                let channels = m.u8(c.eax.wrapping_add(1))?;
                set_cl(c, channels);
                m.set_u32(c.eax.wrapping_add(0x2ab4), c.esi)?;
                c.edx = m.u32(c.esi)?;
                push(c, m, c.ecx)?;
                c.ecx = c.eax.wrapping_add(0x2a4c);
                push(c, m, c.ecx)?;
                c.eax = add(c, c.eax, 0x2a0c);
                push(c, m, c.eax)?;
                c.ecx = c.esi;
                let select = m.u32(c.edx)?;
                return m.call(c, select, 0x0021_e3ea);
            }
            0x0021_e3ea => {
                c.eax = m.u32(DEVICE)?;
                c.ecx = m.u32(c.eax.wrapping_add(0x2ab4))?;
                c.eax = u32::from(m.u8(c.eax.wrapping_add(1))?);
                c.edx = m.u32(c.ecx)?;
                push(c, m, c.eax)?;
                push(c, m, 0x0047_0060)?;
                let apply = m.u32(c.edx.wrapping_add(8))?;
                return m.call(c, apply, 0x0021_e404);
            }
            0x0021_e404 => return m.ret(c, 0),
            _ => unreachable!("no block at {pc:#x}"),
        };
    }
}

/// `0x21f490(edx = mixbin, eax = headroom)`: clamp the headroom to 0..7,
/// for a mixbin from 0 to 31.
pub(super) fn headroom(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Result<TransferAbi, GuestFault> {
    match pc {
        HEADROOM => {
            logic_flags(c, c.edx);
            let clamped = if (c.edx as i32) < 0 {
                c.ecx = and(c, c.ecx, 0);
                true
            } else {
                sub_flags(c, c.edx, 0x1f, 32);
                let above = c.edx as i32 > 0x1f;
                if above {
                    c.ecx = 0x1f;
                }
                above
            };
            if clamped {
                sub_flags(c, c.ecx, c.edx, 32);
                if c.ecx != c.edx {
                    return m.ret(c, 0);
                }
            }
            logic_flags(c, c.eax);
            let negative = (c.eax as i32) < 0;
            if negative {
                c.eax = and(c, c.eax, 0);
            } else {
                sub_flags(c, c.eax, 7, 32);
                if c.eax as i32 > 7 {
                    c.eax = 7;
                }
            }
            // Retail has two copies of this call, one per branch.
            let resume = if negative { 0x0021_f4bf } else { 0x0021_f4dd };
            push(c, m, c.eax)?;
            c.eax = m.u32(DEVICE)?;
            c.ecx = m.u32(c.eax.wrapping_add(0x2ab0))?;
            push(c, m, c.edx)?;
            push(c, m, c.ecx)?;
            return m.call(c, 0x0037_b637, resume);
        }
        0x0021_f4bf | 0x0021_f4dd => return m.ret(c, 0),
        _ => unreachable!("no block at {pc:#x}"),
    }
}

/// `0x21e410(eax = codec, esi = format, edi = default mixbins)`.
pub(super) fn waveformat(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Result<TransferAbi, GuestFault> {
    match pc {
        WAVEFORMAT => {
            push(c, m, c.ecx)?;
            sub_flags(c, c.eax, 2, 32);
            if c.eax == 2 {
                for (offset, value) in [(0, 1), (2, 2)] {
                    m.set_u16(c.esi.wrapping_add(offset), value)?;
                }
                m.set_u32(c.esi.wrapping_add(4), 0xac44)?;
                m.set_u32(c.esi.wrapping_add(8), 0x0002_b110)?;
                for (offset, value) in [(0xc, 4), (0xe, 0x10), (0x10, 0)] {
                    m.set_u16(c.esi.wrapping_add(offset), value)?;
                }
                m.set_u32(c.edi, 0x0047_f0d0)?;
                c.ecx = pop(c, m)?;
                return m.ret(c, 0);
            }
            sub_flags(c, c.eax, 1, 32);
            load_ss(c, 0, m.u32(0x0045_dc0c)?);
            m.set_u16(c.esi, 0x69)?;
            m.set_u16(c.esi.wrapping_add(0xe), 4)?;
            if c.eax != 1 {
                load_ss(c, 0, m.u32(0x0045_dbc0)?);
            }
            m.set_u32(c.esp, bits(c, 0))?;
            let channels = m.u32(c.esp)?;
            if let Some(transfer) = fld(c, 0x0021_e43b, 0x104, c.esp, channels) {
                return Ok(transfer);
            }
            return m.call(c, 0x0032_2b0c, 0x0021_e443);
        }
        // An ADPCM format of as many channels.
        0x0021_e443 => {
            m.set_u16(c.esi.wrapping_add(2), c.eax as u16)?;
            m.set_u32(c.esi.wrapping_add(4), 0xac44)?;
            m.set_u16(c.esi.wrapping_add(0x10), 2)?;
            m.set_u16(c.esi.wrapping_add(0x12), 0x40)?;
            c.eax = c.eax.wrapping_mul(9);
            c.eax = shl(c, c.eax, 2);
            m.set_u16(c.esi.wrapping_add(0xc), c.eax as u16)?;
            c.eax &= 0xffff;
            c.eax = imul(c, c.eax, 0x2b1);
            m.set_u32(c.esi.wrapping_add(8), c.eax)?;
            m.set_u32(c.edi, 0x0047_f0f0)?;
            c.ecx = pop(c, m)?;
            return m.ret(c, 0);
        }
        _ => unreachable!("no block at {pc:#x}"),
    }
}

/// `0x21f4e0(ebx = codec, voice)`: create the voice's stream.
pub(super) fn source(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Result<TransferAbi, GuestFault> {
    match pc {
        SOURCE => {
            sub_flags(c, c.esp, 0x30, 32);
            c.esp = c.esp.wrapping_sub(0x30);
            c.ecx = m.u32(DEVICE)?;
            push(c, m, c.ebp)?;
            c.ebp = m.u32(c.esp.wrapping_add(0x38))?;
            c.eax = c.ebp;
            c.eax = imul(c, c.eax, 0x34);
            c.edx = c.eax.wrapping_add(c.ecx).wrapping_add(0xc);
            c.eax = and(c, c.eax, 0);
            for offset in [0x1c, 0x20, 0x24, 0x28] {
                m.set_u32(c.esp.wrapping_add(offset), c.eax)?;
            }
            push(c, m, c.esi)?;
            m.set_u32(c.esp.wrapping_add(0x30), c.eax)?;
            push(c, m, c.edi)?;
            m.set_u32(c.esp.wrapping_add(0x38), c.eax)?;
            c.edi = c.esp.wrapping_add(0x40);
            c.esi = c.esp.wrapping_add(0x10);
            c.eax = c.ebx;
            m.set_u32(c.esp.wrapping_add(0xc), c.edx)?;
            m.set_u32(c.esp.wrapping_add(0x40), 0)?;
            return m.call(c, WAVEFORMAT, 0x0021_f52e);
        }
        0x0021_f52e => {
            c.eax = m.u32(c.esp.wrapping_add(0xc))?;
            c.ecx = c.esi;
            m.set_u32(c.esp.wrapping_add(0x2c), c.ecx)?;
            c.ecx = m.u32(c.esp.wrapping_add(0x40))?;
            push(c, m, c.ebx)?;
            c.edi = c.esp.wrapping_add(0x28);
            m.set_u32(c.esp.wrapping_add(0x28), 0)?;
            m.set_u32(c.esp.wrapping_add(0x2c), 2)?;
            m.set_u32(c.esp.wrapping_add(0x34), CALLBACK)?;
            m.set_u32(c.esp.wrapping_add(0x38), c.ebp)?;
            return m.call(c, 0x002a_e660, 0x0021_f562);
        }
        0x0021_f562 => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.esp = add(c, c.esp, 0x30);
            return m.ret(c, 4);
        }
        _ => unreachable!("no block at {pc:#x}"),
    }
}

/// `0x220730(voice, packet, status)`: the stream's packet callback.
pub(super) fn callback(c: &mut CpuAbi, m: &mut Guest, mut pc: u32) -> Result<TransferAbi, GuestFault> {
    loop {
        pc = match pc {
            CALLBACK => {
                push(c, m, c.ebx)?;
                c.ebx = m.u32(c.esp.wrapping_add(0xc))?;
                logic_flags(c, c.ebx);
                if c.ebx == 0 {
                    0x0022_0784
                } else {
                    c.eax = m.u32(c.esp.wrapping_add(8))?;
                    logic_flags(c, c.eax);
                    c.edx = m.u32(DEVICE)?;
                    let negative = (c.eax as i32) < 0;
                    let mut valid = false;
                    if negative {
                        c.ecx = and(c, c.ecx, 0);
                    } else {
                        c.ecx = sx16(m, c.edx.wrapping_add(4))?;
                        c.ecx = dec(c, c.ecx, 32);
                        sub_flags(c, c.eax, c.ecx, 32);
                        valid = c.eax as i32 <= c.ecx as i32;
                    }
                    if !valid {
                        sub_flags(c, c.ecx, c.eax, 32);
                        valid = c.ecx == c.eax;
                    }
                    if valid { 0x0022_0758 } else { 0x0022_0784 }
                }
            }
            0x0022_0758 => {
                c.eax = imul(c, c.eax, 0x34);
                c.ecx = m.u32(c.eax.wrapping_add(c.edx).wrapping_add(0x3c))?;
                push(c, m, c.esi)?;
                push(c, m, c.edi)?;
                c.edi = m.u32(c.esp.wrapping_add(0x18))?;
                c.esi = c.eax.wrapping_add(c.edx).wrapping_add(0xc);
                c.eax = m.u32(c.ecx)?;
                for value in [c.edi, c.ebx, c.esi] {
                    push(c, m, value)?;
                }
                let packet = m.u32(c.eax.wrapping_add(0x18))?;
                return m.call(c, packet, 0x0022_0771);
            }
            0x0022_0771 => {
                logic_flags(c, c.edi);
                if c.edi == 0 && logic8(c, m.u8(c.esi.wrapping_add(3))? & 0xc) == 0 {
                    c.eax = c.esi;
                    return m.call(c, 0x002a_e820, 0x0022_0782);
                }
                0x0022_0782
            }
            0x0022_0782 => {
                c.edi = pop(c, m)?;
                c.esi = pop(c, m)?;
                0x0022_0784
            }
            0x0022_0784 => {
                c.ebx = pop(c, m)?;
                return m.ret(c, 0xc);
            }
            _ => unreachable!("no block at {pc:#x}"),
        };
    }
}

/// `0x21f960(eax = size, records)`: send each changed effect parameter to
/// its effect, or set the effect's mixbin mask.
pub(super) fn effect_data(c: &mut CpuAbi, m: &mut Guest, mut pc: u32) -> Result<TransferAbi, GuestFault> {
    loop {
        // The record at `esi + 4 * ebp`.
        let record = |c: &CpuAbi, offset: u32| c.esi.wrapping_add(c.ebp.wrapping_mul(4)).wrapping_add(offset);
        pc = match pc {
            EFFECT_DATA => {
                sub_flags(c, c.esp, 0x18, 32);
                c.esp = c.esp.wrapping_sub(0x18);
                push(c, m, c.esi)?;
                c.esi = m.u32(c.esp.wrapping_add(0x20))?;
                logic_flags(c, c.esi);
                if c.esi == 0 {
                    0x0021_f9ed
                } else {
                    logic_flags(c, c.eax);
                    if c.eax == 0 {
                        0x0021_f9ed
                    } else {
                        c.eax = add(c, c.eax, 4_u32.wrapping_neg());
                        c.eax = shr(c, c.eax, 2);
                        push(c, m, c.ebp)?;
                        c.ebp = and(c, c.ebp, 0);
                        logic_flags(c, c.eax);
                        m.set_u32(c.esp.wrapping_add(0x1c), c.eax)?;
                        if c.eax as i32 <= 0 {
                            0x0021_f9ec
                        } else {
                            push(c, m, c.ebx)?;
                            push(c, m, c.edi)?;
                            0x0021_f987
                        }
                    }
                }
            }
            0x0021_f987 => {
                if logic8(c, m.u8(record(c, 8))? & 2) != 0 {
                    0x0021_f9d9
                } else {
                    c.edi = m.u32(record(c, 4))?;
                    m.set_u32(c.esp.wrapping_add(0x14), c.edi)?;
                    m.set_u32(c.esp.wrapping_add(0x18), u32::MAX)?;
                    0x0021_f9a4
                }
            }
            0x0021_f9a0 => {
                c.edi = m.u32(c.esp.wrapping_add(0x14))?;
                0x0021_f9a4
            }
            // The record's next set bit, one effect each.
            0x0021_f9a4 => {
                c.eax = m.u32(c.esp.wrapping_add(0x18))?;
                c.eax = inc(c, c.eax);
                sub_flags(c, c.eax, 0x20, 32);
                let mut found = false;
                while c.eax < 0x20 {
                    c.edx = 1;
                    c.ecx = c.eax;
                    c.edx = shl(c, c.edx, c.ecx);
                    sub_flags(c, c.edi, c.edx, 32);
                    if c.edi < c.edx {
                        break;
                    }
                    logic_flags(c, c.edi & c.edx);
                    if c.edi & c.edx != 0 {
                        found = true;
                        break;
                    }
                    c.eax = inc(c, c.eax);
                    sub_flags(c, c.eax, 0x20, 32);
                }
                if found { 0x0021_f9f4 } else { 0x0021_f9c7 }
            }
            0x0021_f9c7 => {
                c.eax = m.u32(EFFECTS)?;
                let mask = m.u16(record(c, 4))?;
                low16(&mut c.ecx, mask);
                let at = c.eax.wrapping_add(0x22);
                let value = m.u16(at)? | mask;
                m.set_u16(at, value)?;
                logic16(c, value);
                c.eax = m.u32(c.esp.wrapping_add(0x24))?;
                0x0021_f9d9
            }
            0x0021_f9d9 => {
                c.edx = u32::from(m.u16(record(c, 0xe))?);
                c.edx = add(c, c.edx, 0xf);
                c.edx = sar(c, c.edx, 2);
                c.ebp = add(c, c.ebp, c.edx);
                sub_flags(c, c.ebp, c.eax, 32);
                if (c.ebp as i32) < c.eax as i32 {
                    0x0021_f987
                } else {
                    c.edi = pop(c, m)?;
                    c.ebx = pop(c, m)?;
                    0x0021_f9ec
                }
            }
            0x0021_f9ec => {
                c.ebp = pop(c, m)?;
                0x0021_f9ed
            }
            0x0021_f9ed => {
                c.esi = pop(c, m)?;
                c.esp = add(c, c.esp, 0x18);
                return m.ret(c, 4);
            }
            0x0021_f9f4 => {
                let flags = m.u8(record(c, 8))?;
                logic8(c, flags & 1);
                m.set_u32(c.esp.wrapping_add(0x18), c.eax)?;
                if flags & 1 == 0 {
                    0x0021_fa0e
                } else {
                    push(c, m, 0)?;
                    c.ecx = record(c, 0x10);
                    push(c, m, c.ecx)?;
                    push(c, m, c.eax)?;
                    return m.call(c, 0x0037_ba6f, 0x0021_fa0c);
                }
            }
            0x0021_fa0c => 0x0021_f9a4,
            // Unchanged parameters are not sent again.
            0x0021_fa0e => {
                c.edi = m.u32(EFFECTS)?;
                c.edi = m.u32(c.edi)?;
                c.edx = u32::from(m.u16(record(c, 0xe))?);
                c.ebx = u32::from(m.u16(record(c, 0xc))?);
                c.ecx = c.eax;
                c.ecx = shl(c, c.ecx, 5);
                c.ecx = add(c, c.ecx, c.edi);
                m.set_u32(c.esp.wrapping_add(0x10), c.ecx)?;
                c.ecx = m.u32(c.ecx.wrapping_add(0x14))?;
                c.edi = c.ebx.wrapping_add(c.edx);
                c.ecx = shl(c, c.ecx, 2);
                sub_flags(c, c.edi, c.ecx, 32);
                if c.edi > c.ecx {
                    0x0021_f9a0
                } else {
                    c.edi = m.u32(c.esp.wrapping_add(0x10))?;
                    c.edi = m.u32(c.edi.wrapping_add(0x10))?;
                    c.edi = add(c, c.edi, c.ebx);
                    c.esi = record(c, 0x10);
                    c.ecx = c.edx;
                    c.ebx = and(c, c.ebx, 0);
                    let step = if c.eflags & 0x400 != 0 { u32::MAX } else { 1 };
                    // `repe cmpsb`; a fault leaves the flags from before it.
                    let mut last = None;
                    while c.ecx != 0 {
                        let (a, b) = (m.u8(c.esi)?, m.u8(c.edi)?);
                        c.esi = c.esi.wrapping_add(step);
                        c.edi = c.edi.wrapping_add(step);
                        c.ecx -= 1;
                        last = Some((a, b));
                        if a != b {
                            break;
                        }
                    }
                    if let Some((a, b)) = last {
                        sub_flags(c, u32::from(a), u32::from(b), 8);
                    }
                    c.esi = m.u32(c.esp.wrapping_add(0x2c))?;
                    if c.eflags & 0x40 != 0 {
                        0x0021_f9a0
                    } else {
                        push(c, m, c.ebx)?;
                        push(c, m, c.edx)?;
                        c.edx = m.u32(DEVICE)?;
                        c.ecx = record(c, 0x10);
                        push(c, m, c.ecx)?;
                        c.ecx = u32::from(m.u16(record(c, 0xc))?);
                        push(c, m, c.ecx)?;
                        push(c, m, c.eax)?;
                        c.eax = m.u32(c.edx.wrapping_add(0x2ab0))?;
                        push(c, m, c.eax)?;
                        return m.call(c, 0x0037_b60d, 0x0021_fa79);
                    }
                }
            }
            0x0021_fa79 => 0x0021_f9a0,
            _ => unreachable!("no block at {pc:#x}"),
        };
    }
}

/// `0x21f720(description)`: refill a low-frequency effect's buffer from its
/// curve, one byte per step, and restart it.
pub(super) fn low_frequency(c: &mut CpuAbi, m: &mut Guest, mut pc: u32) -> Result<TransferAbi, GuestFault> {
    loop {
        pc = match pc {
            LOW_FREQUENCY => {
                sub_flags(c, c.esp, 0x10, 32);
                c.esp = c.esp.wrapping_sub(0x10);
                push(c, m, c.edi)?;
                c.edi = m.u32(c.esp.wrapping_add(0x18))?;
                let bin = m.u16(c.edi.wrapping_add(2))?;
                low16(&mut c.eax, bin);
                clamp(c, bin, 0x1f);
                c.eax = bin as i16 as u32;
                sub_flags(c, c.ecx, c.eax, 32);
                if c.ecx != c.eax {
                    0x0021_f896
                } else {
                    let buffer = m.u16(c.edi)?;
                    low16(&mut c.eax, buffer);
                    clamp(c, buffer, 1);
                    push(c, m, c.ebx)?;
                    c.ebx = buffer as i16 as u32;
                    sub_flags(c, c.ecx, c.ebx, 32);
                    if c.ecx != c.ebx { 0x0021_f895 } else { 0x0021_f774 }
                }
            }
            0x0021_f774 => {
                c.eax = m.u32(DEVICE)?;
                c.ecx = m.u32(c.edi.wrapping_add(0xc))?;
                let slot = c.eax.wrapping_add(c.ebx.wrapping_mul(4));
                let sent = m.u32(slot.wrapping_add(0x2a98))?;
                sub_flags(c, c.ecx, sent, 32);
                push(c, m, c.ebp)?;
                c.ebp = m.u32(slot.wrapping_add(0x2a90))?;
                if c.ecx == sent {
                    0x0021_f884
                } else {
                    push(c, m, c.esi)?;
                    push(c, m, 1)?;
                    push(c, m, c.ebp)?;
                    return m.call(c, 0x0037_b73f, 0x0021_f79a);
                }
            }
            0x0021_f79a => {
                for _ in 0..3 {
                    push(c, m, 0)?;
                }
                c.edx = c.esp.wrapping_add(0x1c);
                push(c, m, c.edx)?;
                c.eax = c.esp.wrapping_add(0x24);
                for value in [c.eax, 0x3e8, 0, c.ebp] {
                    push(c, m, value)?;
                }
                return m.call(c, 0x0037_b7b3, 0x0021_f7b7);
            }
            0x0021_f7b7 => {
                c.eax = m.u32(c.esp.wrapping_add(0x10))?;
                c.esi = and(c, c.esi, 0);
                logic_flags(c, c.eax);
                if c.eax == 0 { 0x0021_f86c } else { 0x0021_f7c5 }
            }
            0x0021_f7c5 => {
                c.edi = m.u32(c.edi.wrapping_add(8))?;
                c.eax = m.u32(c.edi.wrapping_add(4))?;
                logic_flags(c, c.eax);
                let mut sampled = c.eax != 0;
                if sampled {
                    let count = m.u32(c.edi)?;
                    sub_flags(c, count, 0, 32);
                    sampled = count as i32 > 0;
                }
                if sampled {
                    push(c, m, 0)?;
                    push(c, m, c.ecx)?;
                    if !sse(c, 0x0021_f7d7, simd::cvtsi2ss, 0, c.esi) {
                        return Ok(TransferAbi::fault(0));
                    }
                    if !sse(c, 0x0021_f7db, simd::mulss, 0, m.u32(0x0045_dc70)?) {
                        return Ok(TransferAbi::fault(0));
                    }
                    m.set_u32(c.esp, bits(c, 0))?;
                    return m.call(c, 0x0013_b390, 0x0021_f7ed);
                }
                c.xmm[0] = [0; 16];
                0x0021_f82c
            }
            // Map the curve's value into its range.
            0x0021_f7ed => {
                c.edi = m.u32(c.edi.wrapping_add(4))?;
                if logic8(c, m.u8(c.edi.wrapping_add(1))? & 0xf0) != 0 {
                    0x0021_f82c
                } else {
                    c.xmm[3] = [0; 16];
                    let Some(negative) = comiss(c, 0x0021_f7f9, bits(c, 3), bits(c, 0)) else {
                        return Ok(TransferAbi::fault(0));
                    };
                    load_ss(c, 2, m.u32(c.edi.wrapping_add(4))?);
                    load_ss(c, 1, m.u32(c.edi.wrapping_add(8))?);
                    let mut clamp = negative;
                    if !clamp {
                        load_ss(c, 3, m.u32(0x0045_dbc0)?);
                        let Some(above) = comiss(c, 0x0021_f810, bits(c, 0), bits(c, 3)) else {
                            return Ok(TransferAbi::fault(0));
                        };
                        clamp = above;
                    }
                    if clamp {
                        c.xmm[0] = c.xmm[3];
                    }
                    if !sse(c, 0x0021_f818, simd::subss, 1, bits(c, 2)) {
                        return Ok(TransferAbi::fault(0));
                    }
                    if !sse(c, 0x0021_f81c, simd::mulss, 1, bits(c, 0)) {
                        return Ok(TransferAbi::fault(0));
                    }
                    if !sse(c, 0x0021_f820, simd::addss, 1, bits(c, 2)) {
                        return Ok(TransferAbi::fault(0));
                    }
                    c.xmm[0] = c.xmm[1];
                    0x0021_f82c
                }
            }
            0x0021_f82c => {
                if !sse(c, 0x0021_f82c, simd::mulss, 0, m.u32(0x0045_dc38)?) {
                    return Ok(TransferAbi::fault(0));
                }
                m.set_u32(c.esp.wrapping_add(0x18), bits(c, 0))?;
                let scaled = m.u32(c.esp.wrapping_add(0x18))?;
                if let Some(transfer) = fld(c, 0x0021_f83a, 0x144, c.esp.wrapping_add(0x18), scaled) {
                    return Ok(transfer);
                }
                if let Some(transfer) = fistp(c, m, 0x0021_f83e, 0x35c, c.esp.wrapping_add(0x1c))? {
                    return Ok(transfer);
                }
                let byte = m.u8(c.esp.wrapping_add(0x1c))?;
                set_al(c, byte);
                // `cmp al, 0xff; jbe` is always taken.
                sub_flags(c, u32::from(byte), 0xff, 8);
                c.eax = u32::from(byte);
                c.ecx = m.u32(c.esp.wrapping_add(0x14))?;
                c.edi = m.u32(c.esp.wrapping_add(0x24))?;
                m.set_u8(c.esi.wrapping_add(c.ecx), byte)?;
                c.eax = m.u32(c.esp.wrapping_add(0x10))?;
                c.esi = inc(c, c.esi);
                sub_flags(c, c.esi, c.eax, 32);
                if c.esi < c.eax { 0x0021_f7c5 } else { 0x0021_f86c }
            }
            0x0021_f86c => {
                push(c, m, 0)?;
                push(c, m, c.ebp)?;
                return m.call(c, 0x0037_b73f, 0x0021_f874);
            }
            0x0021_f874 => {
                c.edx = m.u32(c.edi.wrapping_add(0xc))?;
                c.eax = m.u32(DEVICE)?;
                m.set_u32(c.eax.wrapping_add(c.ebx.wrapping_mul(4)).wrapping_add(0x2a98), c.edx)?;
                c.esi = pop(c, m)?;
                0x0021_f884
            }
            0x0021_f884 => {
                push(c, m, 0)?;
                push(c, m, c.ebp)?;
                return m.call(c, 0x0037_b797, 0x0021_f88c);
            }
            0x0021_f88c => {
                push(c, m, 0)?;
                push(c, m, c.ebp)?;
                return m.call(c, 0x0037_b66f, 0x0021_f894);
            }
            0x0021_f894 => {
                c.ebp = pop(c, m)?;
                0x0021_f895
            }
            0x0021_f895 => {
                c.ebx = pop(c, m)?;
                0x0021_f896
            }
            0x0021_f896 => {
                c.edi = pop(c, m)?;
                c.esp = add(c, c.esp, 0x10);
                return m.ret(c, 4);
            }
            _ => unreachable!("no block at {pc:#x}"),
        };
    }
}

/// ECX = the signed word in AX clamped to `0..=high`, with retail's flags.
fn clamp(c: &mut CpuAbi, value: u16, high: u16) {
    logic16(c, value);
    if (value as i16) < 0 {
        c.ecx = and(c, c.ecx, 0);
    } else {
        sub_flags(c, u32::from(value), u32::from(high), 16);
        c.ecx = if value as i16 > high as i16 {
            u32::from(high)
        } else {
            value as i16 as u32
        };
    }
}
