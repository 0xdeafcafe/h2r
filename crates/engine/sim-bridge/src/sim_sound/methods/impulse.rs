//! Impulse sounds: the listener effect and the unit dialogue timers.

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

use super::cpu::*;

const TAGS: u32 = 0x004e_3b44;
const GESTALT: u32 = 0x0051_ebd4;
const DIALOGUE: u32 = 0x004e_d288;
const GAME_TIME: u32 = 0x0051_0c54;
/// `0x0badc0(datum, type mask)`: the object, or zero.
const OBJECT_GET: u32 = 0x000b_adc0;

/// `0x18c630(object, tag, _, _)`: the class's effect on the listener.
pub(super) fn object_impulse_playing_in_channel(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.eax = m.u32(c.esp.wrapping_add(8))?;
    c.ecx = m.u32(TAGS)?;
    c.eax = shl(c, c.eax & 0xffff, 4);
    let saved = c.esi;
    push(c, m, saved)?;
    c.esi = m.u32(c.eax.wrapping_add(c.ecx).wrapping_add(8))?;
    c.eax = m.u32(c.esp.wrapping_add(8))?;
    push(c, m, 3)?;
    m.call(c, OBJECT_GET, 0x0018_c652)
}

pub(super) fn object_impulse_playing_in_channel_resume(
    c: &mut CpuAbi,
    m: &mut Guest,
    pc: u32,
) -> Result<TransferAbi, GuestFault> {
    'done: {
        match pc {
            0x0018_c652 => {
                logic_flags(c, c.eax);
                if c.eax == 0 {
                    break 'done;
                }
                let class = sx8(m, c.esi.wrapping_add(2))? as u16;
                c.edx = (c.edx & !0xffff) | u32::from(class);
                let argument = c.edx;
                push(c, m, argument)?;
                return m.call(c, 0x0022_1810, 0x0018_c661);
            }
            0x0018_c661 => {
                let flags = m.u8(c.eax.wrapping_add(8))? >> 1;
                set_al(c, flags);
                logic8(c, flags & 1);
                if flags & 1 == 0 {
                    break 'done;
                }
                let effect = m.u16(c.esi.wrapping_add(0xe))?;
                c.eax = (c.eax & !0xffff) | u32::from(effect);
                sub_flags(c, u32::from(effect), 0xffff, 16);
                if effect == 0xffff {
                    break 'done;
                }
                c.ecx = m.u32(GESTALT)?;
                c.edx = m.u32(c.ecx.wrapping_add(0x54))?;
                c.eax = (effect as i16 as u32).wrapping_mul(0x2c);
                add_flags(c, c.eax, c.edx);
                c.eax = c.eax.wrapping_add(c.edx);
                if c.eax == 0 {
                    break 'done;
                }
                c.ecx = c.eax.wrapping_add(8);
                c.eax = 2;
                return m.call(c, 0x0012_de70, 0x0018_c694);
            }
            _ => {}
        }
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0x10)
}

/// `0x18bf90()`: expires the dialogue records whose speaker is gone or done.
pub(super) fn impulses_update(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.esp = c.esp.wrapping_sub(8);
    for saved in [c.ebp, c.esi, c.edi] {
        push(c, m, saved)?;
    }
    c.edi = m.u32(GAME_TIME)?;
    c.ebp = 0;
    records(c, m)
}

/// The record loop from the record at EBP.
fn records(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    loop {
        c.eax = m.u32(DIALOGUE)?;
        c.esi = c.eax.wrapping_add(c.ebp).wrapping_add(0x128);
        set_al(c, m.u8(c.esi.wrapping_add(0xe))?);
        logic8(c, c.eax as u8);
        if c.eax as u8 != 0 {
            c.eax = m.u32(c.esi.wrapping_add(8))?;
            push(c, m, 3)?;
            return m.call(c, OBJECT_GET, 0x0018_bfc1);
        }
        if let Some(done) = next_record(c, m)? {
            return Ok(done);
        }
    }
}

fn next_record(c: &mut CpuAbi, m: &mut Guest) -> Result<Option<TransferAbi>, GuestFault> {
    c.ebp = c.ebp.wrapping_add(0x10);
    sub_flags(c, c.ebp, 0x100, 32);
    if (c.ebp as i32) < 0x100 {
        return Ok(None);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    add_flags(c, c.esp, 8);
    c.esp = c.esp.wrapping_add(8);
    m.ret(c, 0).map(Some)
}

fn expire(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    m.set_u32(c.esi, u32::MAX)?;
    m.set_u8(c.esi.wrapping_add(0xe), 0)?;
    m.set_u32(c.esi.wrapping_add(8), u32::MAX)
}

pub(super) fn impulses_update_resume(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x0018_bfc1 => {
            logic_flags(c, c.eax);
            if c.eax == 0 {
                expire(c, m)?;
            } else {
                c.ecx = m.u32(c.edi.wrapping_add(8))?;
                c.edx = m.u32(c.esi.wrapping_add(4))?;
                c.eax = m.u32(c.esi)?;
                sub_flags(c, c.ecx, c.edx, 32);
                c.ecx = c.ecx.wrapping_sub(c.edx);
                if !scalar(c, 0x0018_bfcf, simd::cvtsi2ss, 0, c.ecx) {
                    return Ok(TransferAbi::fault(0));
                }
                let scale = m.u32(c.edi.wrapping_add(4))?;
                if !scalar(c, 0x0018_bfd3, simd::mulss, 0, scale) {
                    return Ok(TransferAbi::fault(0));
                }
                c.edi = c.esi.wrapping_add(0xc);
                c.edx = c.edi;
                m.set_u32(c.esp.wrapping_add(0xc), low(c, 0))?;
                return m.call(c, 0x0020_b3c0, 0x0018_bfe8);
            }
        }
        0x0018_bfe8 => {
            c.edx = m.u32(c.esp.wrapping_add(0xc))?;
            c.eax = sx8(m, c.esi.wrapping_add(0xd))?;
            c.ecx = sx8(m, c.edi)?;
            c.edi = m.u32(c.esi)?;
            let elapsed = c.edx;
            push(c, m, elapsed)?;
            c.edx = m.u32(c.esi.wrapping_add(8))?;
            for value in [c.eax, c.ecx, c.edx] {
                push(c, m, value)?;
            }
            m.set_u32(c.esp.wrapping_add(0x20), low(c, 0))?;
            return m.call(c, 0x0018_c720, 0x0018_c007);
        }
        _ => {
            c.edi = m.u32(GAME_TIME)?;
            load_ss(c, 0, m.u32(c.edi.wrapping_add(4))?);
            let rate = m.u32(0x0045_dc00)?;
            if !scalar(c, 0x0018_c012, simd::mulss, 0, rate) {
                return Ok(TransferAbi::fault(0));
            }
            let duration = m.u32(c.esp.wrapping_add(0x10))?;
            if !scalar(c, 0x0018_c01a, simd::addss, 0, duration) {
                return Ok(TransferAbi::fault(0));
            }
            load_ss(c, 1, m.u32(c.esp.wrapping_add(0xc))?);
            let Some(flags) = comiss(c, 0x0018_c026, 1, low(c, 0)) else {
                return Ok(TransferAbi::fault(0));
            };
            // `ja`.
            if flags & 0x41 == 0 {
                expire(c, m)?;
            }
        }
    }
    match next_record(c, m)? {
        Some(done) => Ok(done),
        None => records(c, m),
    }
}
