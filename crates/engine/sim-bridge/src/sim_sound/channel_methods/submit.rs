//! Submitting impulse sounds and restoring the game's sounds after a load.
//! Blocks carry their retail addresses.

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

use crate::sim_sound::callback_abi::cpu::*;

pub(super) const IMPULSE: u32 = 0x0018_9340;
pub(super) const UNSPATIALIZED: u32 = 0x0018_9760;
pub(super) const RESTORE: u32 = 0x0018_8ac0;
/// `0x189fe0(request)`: the new impulse sound.
const NEW_IMPULSE: u32 = 0x0018_9fe0;
const TAGS: u32 = 0x004e_3b44;
const LOOPING: u32 = 0x004e_d28c;
const DIALOGUE: u32 = 0x004e_d288;

/// `0x189340(esi, edi = owner callback, six arguments)`.
pub(super) fn impulse(c: &mut CpuAbi, m: &mut Guest, mut pc: u32) -> Result<TransferAbi, GuestFault> {
    loop {
        pc = match pc {
            IMPULSE => {
                sub_flags(c, c.esp, 0x58, 32);
                c.esp = c.esp.wrapping_sub(0x58);
                let flags = m.u8(c.esp.wrapping_add(0x60))?;
                set_al(c, flags);
                push(c, m, c.ebx)?;
                push(c, m, c.ebp)?;
                c.ebp = m.u32(c.esp.wrapping_add(0x6c))?;
                c.ebx = and(c, c.ebx, 0);
                push(c, m, c.ebx)?;
                c.ecx = c.esp.wrapping_add(0x70);
                push(c, m, c.ecx)?;
                push(c, m, c.esi)?;
                m.set_u16(c.esp.wrapping_add(0x14), c.ebx as u16)?;
                m.set_u8(c.esp.wrapping_add(0x78), c.eax as u8)?;
                return m.call(c, 0x0018_d4f0, 0x0018_9364);
            }
            0x0018_9364 => {
                let flags = m.u8(c.esp.wrapping_add(0x6c))?;
                set_al(c, flags);
                c.ecx = m.u32(c.esp.wrapping_add(0x78))?;
                load_ss(c, 0, m.u32(c.esp.wrapping_add(0x70))?);
                set_dl(c, c.eax as u8);
                let high = shl8(c, c.eax as u8, 4);
                set_al(c, high);
                let low = logic8(c, c.edx as u8 & 0xf);
                set_dl(c, low);
                let both = logic8(c, c.edx as u8 | c.eax as u8);
                set_dl(c, both);
                m.set_u8(c.esp.wrapping_add(0xb), c.edx as u8)?;
                c.edx = c.esp.wrapping_add(8);
                push(c, m, c.edx)?;
                m.set_u8(c.esp.wrapping_add(0xe), c.ebx as u8)?;
                m.set_u16(c.esp.wrapping_add(0xc), c.ebx as u16)?;
                m.set_u32(c.esp.wrapping_add(0x14), c.ebx)?;
                c.ebx = m.u32(c.esp.wrapping_add(0x68))?;
                c.eax = u32::MAX;
                push(c, m, c.ebp)?;
                m.set_u32(c.esp.wrapping_add(0x38), c.eax)?;
                m.set_u16(c.esp.wrapping_add(0x3c), c.eax as u16)?;
                let word = m.u16(0x0046_86c4)?;
                low16(&mut c.eax, word);
                push(c, m, c.ebx)?;
                push(c, m, c.esi)?;
                m.set_u16(c.esp.wrapping_add(0x46), c.eax as u16)?;
                m.set_u32(c.esp.wrapping_add(0x1c), bits(c, 0))?;
                m.set_u32(c.esp.wrapping_add(0x6c), c.ecx)?;
                let owner = m.u32(c.edi)?;
                return m.call(c, owner, 0x0018_93be);
            }
            0x0018_93be => {
                if logic8(c, c.eax as u8) == 0 {
                    c.ebp = pop(c, m)?;
                    c.eax = or(c, c.eax, u32::MAX);
                    0x0018_93ec
                } else {
                    c.eax = m.u32(c.esp.wrapping_add(0x74))?;
                    m.set_u32(c.esp.wrapping_add(0x4c), c.eax)?;
                    push(c, m, c.ebx)?;
                    c.eax = c.esp.wrapping_add(0xc);
                    m.set_u32(c.esp.wrapping_add(0x54), c.esi)?;
                    m.set_u32(c.esp.wrapping_add(0x5c), c.ebp)?;
                    m.set_u32(c.esp.wrapping_add(0x58), c.edi)?;
                    return m.call(c, NEW_IMPULSE, 0x0018_93e0);
                }
            }
            0x0018_93e0 => {
                c.ebp = pop(c, m)?;
                0x0018_93ec
            }
            0x0018_93ec => {
                c.ebx = pop(c, m)?;
                c.esp = add(c, c.esp, 0x58);
                return m.ret(c, 0x18);
            }
            _ => unreachable!("no block at {pc:#x}"),
        };
    }
}

/// `0x189760(esi = request)`: an impulse with no place in the world.
pub(super) fn unspatialized(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Result<TransferAbi, GuestFault> {
    match pc {
        UNSPATIALIZED => {
            sub_flags(c, c.esp, 0x58, 32);
            c.esp = c.esp.wrapping_sub(0x58);
            load_ss(c, 0, m.u32(c.esi.wrapping_add(8))?);
            c.eax = m.u32(c.esi)?;
            push(c, m, c.ebx)?;
            c.ebx = and(c, c.ebx, 0);
            m.set_u8(c.esp.wrapping_add(6), c.ebx as u8)?;
            m.set_u16(c.esp.wrapping_add(4), c.ebx as u16)?;
            m.set_u8(c.esp.wrapping_add(7), c.ebx as u8)?;
            m.set_u32(c.esp.wrapping_add(8), bits(c, 0))?;
            m.set_u32(c.esp.wrapping_add(0xc), c.ebx)?;
            m.set_u32(c.esp.wrapping_add(0x4c), u32::MAX)?;
            return m.call(c, 0x0018_d5b0, 0x0018_9791);
        }
        0x0018_9791 => {
            m.set_u32(c.esp.wrapping_add(0x48), c.eax)?;
            c.eax = m.u32(c.esi.wrapping_add(4))?;
            push(c, m, c.eax)?;
            c.eax = c.esp.wrapping_add(8);
            for offset in [0x58, 0x54, 0x5c] {
                m.set_u32(c.esp.wrapping_add(offset), c.ebx)?;
            }
            return m.call(c, NEW_IMPULSE, 0x0018_97ae);
        }
        0x0018_97ae => {
            c.ebx = pop(c, m)?;
            c.esp = add(c, c.esp, 0x58);
            return m.ret(c, 0);
        }
        _ => unreachable!("no block at {pc:#x}"),
    }
}

/// `0x188ac0(flags)`: after a load, restart or delete each looping sound,
/// forget every impulse's channel and reset the listeners.
pub(super) fn restore(c: &mut CpuAbi, m: &mut Guest, mut pc: u32) -> Result<TransferAbi, GuestFault> {
    loop {
        pc = match pc {
            RESTORE => {
                sub_flags(c, c.esp, 0x1c, 32);
                c.esp = c.esp.wrapping_sub(0x1c);
                c.eax = m.u32(c.esp.wrapping_add(0x20))?;
                push(c, m, c.ebp)?;
                push(c, m, c.esi)?;
                push(c, m, c.edi)?;
                c.edi = m.u32(LOOPING)?;
                c.eax = shr(c, c.eax, 6);
                let keep = logic8(c, c.eax as u8 & 1);
                set_al(c, keep);
                c.edx = and(c, c.edx, 0);
                c.ecx = c.edi;
                m.set_u8(c.esp.wrapping_add(0xf), keep)?;
                return m.call(c, 0x0016_bc00, 0x0018_8ae2);
            }
            0x0018_8ae2 => {
                c.ecx = or(c, c.ecx, u32::MAX);
                sub_flags(c, c.eax, u32::MAX, 32);
                if c.eax != u32::MAX {
                    c.ecx = m.u32(c.edi.wrapping_add(0x24))?;
                    c.edx = m.u32(c.edi.wrapping_add(0x44))?;
                    c.ecx = imul(c, c.ecx, c.eax);
                    c.ecx = sx16(m, c.ecx.wrapping_add(c.edx))?;
                    c.ecx = shl(c, c.ecx, 0x10);
                    c.ecx = or(c, c.ecx, c.eax);
                }
                sub_flags(c, c.ecx, u32::MAX, 32);
                c.ebp = c.ecx;
                if c.ecx == u32::MAX {
                    0x0018_8bf5
                } else {
                    push(c, m, c.ebx)?;
                    0x0018_8b10
                }
            }
            // One looping sound.
            0x0018_8b10 => {
                c.ecx = m.u32(c.edi.wrapping_add(0x44))?;
                c.esi = c.ebp;
                c.esi = and(c, c.esi, 0xffff);
                c.eax = c.esi.wrapping_mul(3);
                c.eax = c.ecx.wrapping_add(c.eax.wrapping_mul(8));
                let kind = m.u8(c.eax.wrapping_add(3))?;
                sub_flags(c, u32::from(kind), 2, 8);
                if kind == 2 {
                    0x0018_8b85
                } else {
                    let flags = m.u16(c.eax.wrapping_add(4))?;
                    low16(&mut c.ebx, flags);
                    set_dl(c, c.ebx as u8);
                    let dl = shr8(c, c.edx as u8, 5);
                    set_dl(c, dl);
                    if logic8(c, dl & 1) == 0 {
                        0x0018_8b8e
                    } else {
                        c.eax = m.u32(c.eax.wrapping_add(0xc))?;
                        c.ecx = c.eax;
                        m.set_u32(c.esp.wrapping_add(0x14), c.eax)?;
                        return m.call(c, 0x0018_d360, 0x0018_8b43);
                    }
                }
            }
            0x0018_8b43 => {
                if logic8(c, c.eax as u8) != 0 {
                    let keep = m.u8(c.esp.wrapping_add(0x13))?;
                    set_al(c, keep);
                    if logic8(c, keep) != 0 { 0x0018_8b8e } else { 0x0018_8b4f }
                } else {
                    0x0018_8b4f
                }
            }
            0x0018_8b4f => {
                let bl = shr8(c, c.ebx as u8, 6);
                set_bl(c, bl);
                if logic8(c, bl & 1) != 0 {
                    0x0018_8b85
                } else {
                    c.ecx = m.u32(c.esp.wrapping_add(0x14))?;
                    c.edx = m.u32(TAGS)?;
                    c.eax = c.ecx;
                    c.eax = and(c, c.eax, 0xffff);
                    c.eax = shl(c, c.eax, 4);
                    c.eax = m.u32(c.eax.wrapping_add(c.edx).wrapping_add(8))?;
                    if logic8(c, m.u8(c.eax)? & 2) != 0 {
                        0x0018_8b85
                    } else {
                        c.eax = c.ebp;
                        c.edi = c.ecx;
                        return m.call(c, 0x0018_d290, 0x0018_8b7d);
                    }
                }
            }
            0x0018_8b7d => {
                c.edi = m.u32(LOOPING)?;
                0x0018_8b8e
            }
            0x0018_8b85 => {
                c.edx = c.edi;
                c.eax = c.ebp;
                return m.call(c, 0x0016_ba40, 0x0018_8b8e);
            }
            // The next live datum.
            0x0018_8b8e => {
                sub_flags(c, c.ebp, u32::MAX, 32);
                if c.ebp == u32::MAX {
                    c.eax = and(c, c.eax, 0);
                } else {
                    c.eax = c.esi.wrapping_add(1);
                }
                c.esi = or(c, c.esi, u32::MAX);
                logic_flags(c, c.eax);
                if c.eax as i32 >= 0 {
                    c.ebx = m.u32(c.edi.wrapping_add(0x38))?;
                    sub_flags(c, c.eax, c.ebx, 32);
                    if (c.eax as i32) < c.ebx as i32 {
                        c.edx = m.u32(c.edi.wrapping_add(0x48))?;
                        loop {
                            c.ecx = c.eax;
                            c.ecx = and(c, c.ecx, 0x1f);
                            c.ebp = 1;
                            c.ebp = shl(c, c.ebp, c.ecx);
                            c.ecx = c.eax;
                            c.ecx = sar(c, c.ecx, 5);
                            let used = m.u32(c.edx.wrapping_add(c.ecx.wrapping_mul(4)))? & c.ebp;
                            logic_flags(c, used);
                            if used != 0 {
                                c.esi = c.eax;
                                break;
                            }
                            c.eax = inc(c, c.eax);
                            sub_flags(c, c.eax, c.ebx, 32);
                            if c.eax as i32 >= c.ebx as i32 {
                                break;
                            }
                        }
                    }
                }
                c.eax = or(c, c.eax, u32::MAX);
                sub_flags(c, c.esi, u32::MAX, 32);
                if c.esi != u32::MAX {
                    c.edx = m.u32(c.edi.wrapping_add(0x24))?;
                    c.eax = m.u32(c.edi.wrapping_add(0x44))?;
                    c.edx = imul(c, c.edx, c.esi);
                    c.eax = sx16(m, c.edx.wrapping_add(c.eax))?;
                    c.eax = shl(c, c.eax, 0x10);
                    c.eax = or(c, c.eax, c.esi);
                }
                sub_flags(c, c.eax, u32::MAX, 32);
                c.ebp = c.eax;
                if c.eax != u32::MAX {
                    0x0018_8b10
                } else {
                    c.ebx = pop(c, m)?;
                    0x0018_8bf5
                }
            }
            // Every `snd!` tag forgets its playback's channel.
            0x0018_8bf5 => {
                c.esi = and(c, c.esi, 0);
                c.edi = c.esp.wrapping_add(0x14);
                m.set_u32(c.esp.wrapping_add(0x20), c.esi)?;
                m.set_u32(c.esp.wrapping_add(0x24), 0x736e_6421)?;
                return m.call(c, 0x0012_2c70, 0x0018_8c0c);
            }
            0x0018_8c0c | 0x0018_8c53 => {
                sub_flags(c, c.eax, u32::MAX, 32);
                if c.eax == u32::MAX { 0x0018_8c58 } else { 0x0018_8c11 }
            }
            0x0018_8c11 => {
                c.ecx = m.u32(TAGS)?;
                c.eax = and(c, c.eax, 0xffff);
                c.eax = shl(c, c.eax, 4);
                c.eax = m.u32(c.eax.wrapping_add(c.ecx).wrapping_add(8))?;
                let index = m.u8(c.eax.wrapping_add(0xc))?;
                set_al(c, index);
                sub_flags(c, u32::from(index), 0xff, 8);
                if index != 0xff {
                    c.edx = m.u32(0x0051_ebd4)?;
                    c.ecx = m.u32(c.edx.wrapping_add(0x4c))?;
                    c.eax = c.eax as i8 as u32;
                    c.eax = imul(c, c.eax, 0x1c);
                    c.eax = add(c, c.eax, c.ecx);
                    if c.eax != 0 {
                        m.set_u32(c.eax.wrapping_add(0x10), u32::MAX)?;
                        m.set_u32(c.eax.wrapping_add(0x14), c.esi)?;
                        m.set_u32(c.eax.wrapping_add(0x18), c.esi)?;
                    }
                }
                c.edi = c.esp.wrapping_add(0x14);
                return m.call(c, 0x0012_2c70, 0x0018_8c53);
            }
            0x0018_8c58 => {
                c.esi = m.u32(DIALOGUE)?;
                c.eax = c.esi.wrapping_add(0x228);
                return m.call(c, 0x0022_0fd0, 0x0018_8c69);
            }
            0x0018_8c69 => {
                c.eax = or(c, c.eax, u32::MAX);
                c.ecx = 0x40;
                c.edi = c.esi.wrapping_add(0x128);
                let step = if c.eflags & 0x400 != 0 { 4_u32.wrapping_neg() } else { 4 };
                while c.ecx != 0 {
                    m.set_u32(c.edi, c.eax)?;
                    c.edi = c.edi.wrapping_add(step);
                    c.ecx -= 1;
                }
                return m.call(c, 0x0022_5ab0, 0x0018_8c7e);
            }
            0x0018_8c7e => {
                let update = logic8(c, m.u8(c.esp.wrapping_add(0x2c))? & 0x20) != 0;
                c.edi = pop(c, m)?;
                c.esi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                if !update {
                    c.ecx = m.u32(DIALOGUE)?;
                    m.set_u8(c.ecx.wrapping_add(0x241), 0)?;
                    c.esp = add(c, c.esp, 0x1c);
                    return m.ret(c, 4);
                }
                c.eax = m.u32(DIALOGUE)?;
                let paused = m.u8(c.eax.wrapping_add(0x241))?;
                set_cl(c, paused);
                if logic8(c, paused) == 0 {
                    push(c, m, 0x7f7f_ffff)?;
                    return m.call(c, 0x0018_bb80, 0x0018_8ca1);
                }
                0x0018_8ca6
            }
            0x0018_8ca1 => {
                c.eax = m.u32(DIALOGUE)?;
                0x0018_8ca6
            }
            0x0018_8ca6 => {
                m.set_u8(c.eax.wrapping_add(0x241), 0)?;
                c.esp = add(c, c.esp, 0x1c);
                return m.ret(c, 4);
            }
            _ => unreachable!("no block at {pc:#x}"),
        };
    }
}
