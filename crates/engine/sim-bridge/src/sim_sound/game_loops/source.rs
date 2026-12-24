//! `0x18cbc0(eax = loop, ecx = source)`: a looping sound's source, from its
//! object, its impact, its effect or nothing. Blocks carry their retail
//! addresses; ESP is level at every one of them.

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

use super::cpu::*;

pub(super) const ENTRY: u32 = 0x0018_cbc0;

/// Whether ESI's looping sound plays on an object, with the `cmp`'s flags.
fn on_object(c: &mut CpuAbi, m: &Guest, against: u8) -> Result<bool, GuestFault> {
    cmp8(c, m, c.esi.wrapping_add(3), against)
}

/// The object datum at `esi + 0x10` if it plays on one, else -1 in `held`.
fn object_or_none(c: &mut CpuAbi, m: &Guest, against: u8, held: u32) -> Result<u32, GuestFault> {
    if on_object(c, m, against)? {
        m.u32(c.esi.wrapping_add(0x10))
    } else {
        Ok(or(c, held, u32::MAX))
    }
}

/// Nine zero dwords of position and velocity.
fn zero_position(m: &mut Guest, at: u32, zero: u32) -> Result<(), GuestFault> {
    for offset in (0..0x24).step_by(4) {
        m.set_u32(at.wrapping_add(offset), zero)?;
    }
    Ok(())
}

/// No sound to place: the flag and a zero scale.
fn silence(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    or8(c, m, c.edi, 2)?;
    c.xmm[0] = [0; 16];
    m.set_u32(c.edi.wrapping_add(4), 0)
}

/// `xmm1 = [ebx + offset]; comiss xmm1, xmm0; ja`, with XMM0 zero.
fn above_zero(c: &mut CpuAbi, m: &Guest, pc: u32, offset: u32) -> Result<Option<bool>, GuestFault> {
    load_ss(c, 1, m.u32(c.ebx.wrapping_add(offset))?);
    Ok(comiss(c, pc, bits(c, 1), bits(c, 0)))
}

pub(super) fn run(c: &mut CpuAbi, m: &mut Guest, mut pc: u32) -> Result<TransferAbi, GuestFault> {
    loop {
        pc = match pc {
            ENTRY => {
                c.esp = sub(c, c.esp, 0x80);
                push(c, m, c.ebx)?;
                push(c, m, c.ebp)?;
                c.eax = and(c, c.eax, 0xffff);
                push(c, m, c.esi)?;
                c.eax = c.eax.wrapping_mul(3);
                push(c, m, c.edi)?;
                c.edi = c.ecx;
                c.ecx = m.u32(LOOPING)?;
                c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
                c.ecx = m.u32(TAGS)?;
                c.esi = c.edx.wrapping_add(c.eax.wrapping_mul(8));
                c.eax = m.u32(c.esi.wrapping_add(0xc))?;
                c.eax = and(c, c.eax, 0xffff);
                c.eax = shl(c, c.eax, 4);
                c.ebp = m.u32(c.eax.wrapping_add(c.ecx).wrapping_add(8))?;
                m.set_u16(c.edi, 0)?;
                set_al(c, m.u8(c.esi.wrapping_add(3))?);
                let free = logic8(c, c.eax as u8) == 0;
                c.eax = c.esi.wrapping_add(0x10);
                if !free {
                    c.eax = 0x0044_4ae0;
                }
                c.eax = m.u32(c.eax)?;
                m.set_u32(c.edi.wrapping_add(8), c.eax)?;
                m.set_u8(c.edi.wrapping_add(2), 0)?;
                set_cl(c, m.u8(c.esi.wrapping_add(3))?);
                c.eax = c.ecx as u8 as i8 as u32;
                c.eax = sub(c, c.eax, 0);
                if c.eax == 0 {
                    0x0018_cd7b
                } else {
                    c.eax = sub(c, c.eax, 2);
                    if c.eax == 0 {
                        0x0018_cd05
                    } else {
                        c.eax = dec(c, c.eax, 32);
                        if c.eax == 0 { 0x0018_cc31 } else { 0x0018_cdab }
                    }
                }
            }
            // An effect's attached sound.
            0x0018_cc31 => {
                set_dl(c, m.u8(c.edi.wrapping_add(3))?);
                let dl = logic8(c, c.edx as u8 & 0xf1);
                set_dl(c, dl);
                let dl = logic8(c, c.edx as u8 | 1);
                set_dl(c, dl);
                m.set_u8(c.edi.wrapping_add(3), c.edx as u8)?;
                set_al(c, m.u8(c.esi.wrapping_add(4))?);
                let al = shr8(c, c.eax as u8, 1);
                set_al(c, al);
                if logic8(c, al & 1) != 0 {
                    0x0018_ccb5
                } else {
                    c.eax = m.u32(c.esi.wrapping_add(0x10))?;
                    c.ecx = c.edi.wrapping_add(4);
                    push(c, m, c.ecx)?;
                    c.edx = c.esp.wrapping_add(0x18);
                    c.ebx = c.edi.wrapping_add(0xc);
                    push(c, m, c.edx)?;
                    return m.call(c, 0x0017_b2d0, 0x0018_cc5a);
                }
            }
            0x0018_cc5a => {
                // `neg al; sbb al, al; inc al`: whether it failed. The `inc`
                // keeps the borrow, so a success leaves 0x55 and AL zero.
                let failed = u8::from(c.eax as u8 == 0);
                set_al(c, failed);
                c.eflags = (c.eflags & !0x8d5) | if failed == 0 { 0x55 } else { 0 };
                c.eflags_defined |= 0x8d5;
                m.set_u8(c.esp.wrapping_add(0x13), failed)?;
                if failed != 0 {
                    0x0018_ccb5
                } else {
                    c.eax = c.esp.wrapping_add(0x14);
                    return m.call(c, 0x0018_8dd0, 0x0018_cc6f);
                }
            }
            0x0018_cc6f => {
                c.ecx = m.u32(0x004e_a93c)?;
                m.set_u32(c.edi.wrapping_add(0x18), c.eax)?;
                c.eax = m.u32(c.esi.wrapping_add(0x10))?;
                c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
                c.eax = and(c, c.eax, 0xffff);
                c.eax = imul(c, c.eax, 0x190);
                c.eax = c.eax.wrapping_add(c.edx).wrapping_add(0x30);
                c.edx = m.u32(c.eax)?;
                c.ecx = c.edi.wrapping_add(0x1c);
                m.set_u32(c.ecx, c.edx)?;
                c.edx = m.u32(c.eax.wrapping_add(4))?;
                m.set_u32(c.ecx.wrapping_add(4), c.edx)?;
                c.eax = m.u32(c.eax.wrapping_add(8))?;
                c.esi = c.edi.wrapping_add(0x28);
                c.edx = c.ebx;
                m.set_u32(c.ecx.wrapping_add(8), c.eax)?;
                return m.call(c, 0x0011_bed0, 0x0018_ccaa);
            }
            0x0018_ccaa | 0x0018_cd41 => return epilogue(c, m, 0x80, 0),
            0x0018_ccb5 => {
                silence(c, m)?;
                c.ecx = and(c, c.ecx, 0);
                c.edx = c.edi.wrapping_add(0xc);
                zero_position(m, c.edx, c.ecx)?;
                0x0018_ccdf
            }
            0x0018_ccdf => {
                c.edx = m.u32(0x0046_8788)?;
                c.esi = c.edi.wrapping_add(0x28);
                return m.call(c, 0x0011_bed0, 0x0018_cced);
            }
            0x0018_cced => {
                c.eax = m.u32(0x0046_87b0)?;
                return m.call(c, 0x0018_8dd0, 0x0018_ccf7);
            }
            0x0018_ccf7 => {
                m.set_u32(c.edi.wrapping_add(0x18), c.eax)?;
                return epilogue(c, m, 0x80, 0);
            }
            // An impact's looping sound.
            0x0018_cd05 => {
                set_al(c, m.u8(c.edi.wrapping_add(3))?);
                let al = logic8(c, c.eax as u8 & 0xf1);
                set_al(c, al);
                let al = logic8(c, c.eax as u8 | 1);
                set_al(c, al);
                m.set_u8(c.edi.wrapping_add(3), c.eax as u8)?;
                set_cl(c, m.u8(c.esi.wrapping_add(4))?);
                let cl = shr8(c, c.ecx as u8, 1);
                set_cl(c, cl);
                if logic8(c, cl & 1) != 0 {
                    silence(c, m)?;
                    c.edx = and(c, c.edx, 0);
                    c.eax = c.edi.wrapping_add(0xc);
                    zero_position(m, c.eax, c.edx)?;
                    0x0018_ccdf
                } else {
                    c.esi = m.u32(c.esi.wrapping_add(0x10))?;
                    c.ecx = m.u32(0x0051_ebfc)?;
                    c.edx = c.edi.wrapping_add(4);
                    c.esi = and(c, c.esi, 0xffff);
                    push(c, m, c.edx)?;
                    c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
                    c.eax = c.esi.wrapping_mul(5);
                    c.edi = add(c, c.edi, 0xc);
                    c.eax = shl(c, c.eax, 5);
                    push(c, m, c.edi)?;
                    c.eax = add(c, c.eax, c.edx);
                    push(c, m, c.eax)?;
                    return m.call(c, 0x0022_a110, 0x0018_cd41);
                }
            }
            // An unattached sound's marker.
            0x0018_cd7b => {
                if logic8(c, c.ecx as u8) == 0 {
                    c.eax = sx16(m, c.esi.wrapping_add(0x16))?;
                    sub_flags(c, c.eax, u32::MAX, 32);
                    if c.eax != u32::MAX {
                        m.set_u16(c.edi.wrapping_add(0x2c), c.eax as u16)?;
                        m.set_u32(c.edi.wrapping_add(0x28), u32::MAX)?;
                        set_al(c, m.u8(c.esi.wrapping_add(3))?);
                        if logic8(c, c.eax as u8) == 0 {
                            c.eax = sx8(m, c.esi.wrapping_add(0x15))?;
                        } else {
                            c.eax = or(c, c.eax, u32::MAX);
                        }
                        or8(c, m, c.edi.wrapping_add(1), 0x10)?;
                        m.set_u16(c.edi.wrapping_add(0x2e), c.eax as u16)?;
                    }
                }
                0x0018_cdab
            }
            0x0018_cdab => {
                if logic8(c, m.u8(c.esi.wrapping_add(4))? & 1) != 0 {
                    c.eax = m.u32(c.esi.wrapping_add(8))?;
                    m.set_u32(c.edi.wrapping_add(4), c.eax)?;
                    0x0018_cecd
                } else {
                    c.eax = object_or_none(c, m, 1, c.eax)?;
                    c.ecx = m.u32(OBJECTS)?;
                    c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
                    c.eax = and(c, c.eax, 0xffff);
                    c.eax = c.eax.wrapping_mul(3);
                    set_cl(c, m.u8(c.edx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(3))?);
                    c.ebx = 1;
                    c.ebx = shl(c, c.ebx, c.ecx);
                    if logic8(c, (c.ebx >> 8) as u8 & 4) == 0 {
                        0x0018_ce9b
                    } else {
                        0x0018_cde8
                    }
                }
            }
            // A sound scenery object's overrides.
            0x0018_cde8 => {
                c.eax = m.u32(c.esi.wrapping_add(0x10))?;
                c.xmm[0] = [0; 16];
                c.eax = and(c, c.eax, 0xffff);
                c.ecx = c.eax.wrapping_mul(3);
                c.ebx = m.u32(c.edx.wrapping_add(c.ecx.wrapping_mul(4)).wrapping_add(8))?;
                set_dl(c, m.u8(c.ebx.wrapping_add(0x12c))?);
                m.set_u8(c.edi.wrapping_add(2), c.edx as u8)?;
                c.eax = m.u32(c.ebx.wrapping_add(0x130))?;
                m.set_u32(c.edi.wrapping_add(0x30), c.eax)?;
                let Some(above) = above_zero(c, m, 0x0018_ce14, 0x134)? else {
                    return Ok(TransferAbi::fault(0));
                };
                if above {
                    or8(c, m, c.edi, 4)?;
                    c.ecx = m.u32(c.ebx.wrapping_add(0x134))?;
                    m.set_u32(c.edi.wrapping_add(0x34), c.ecx)?;
                }
                let Some(above) = above_zero(c, m, 0x0018_ce2d, 0x138)? else {
                    return Ok(TransferAbi::fault(0));
                };
                if above {
                    or8(c, m, c.edi, 8)?;
                    c.edx = m.u32(c.ebx.wrapping_add(0x138))?;
                    m.set_u32(c.edi.wrapping_add(0x38), c.edx)?;
                }
                let Some(above) = above_zero(c, m, 0x0018_ce46, 0x13c)? else {
                    return Ok(TransferAbi::fault(0));
                };
                if above {
                    or8(c, m, c.edi, 0x10)?;
                    load_ss(c, 1, m.u32(c.ebx.wrapping_add(0x13c))?);
                    return m.call(c, 0x0018_8790, 0x0018_ce5b);
                }
                0x0018_ce62
            }
            0x0018_ce5b => {
                c.xmm[0] = [0; 16];
                m.set_u16(c.edi.wrapping_add(0x3c), c.eax as u16)?;
                0x0018_ce62
            }
            0x0018_ce62 => {
                let Some(above) = above_zero(c, m, 0x0018_ce6a, 0x140)? else {
                    return Ok(TransferAbi::fault(0));
                };
                if above {
                    or8(c, m, c.edi, 0x20)?;
                    load_ss(c, 1, m.u32(c.ebx.wrapping_add(0x140))?);
                    return m.call(c, 0x0018_8790, 0x0018_ce7f);
                }
                0x0018_ce86
            }
            0x0018_ce7f => {
                c.xmm[0] = [0; 16];
                m.set_u16(c.edi.wrapping_add(0x3e), c.eax as u16)?;
                0x0018_ce86
            }
            0x0018_ce86 => {
                let gain = m.u32(c.ebx.wrapping_add(0x144))?;
                let Some(above) = comiss(c, 0x0018_ce86, bits(c, 0), gain) else {
                    return Ok(TransferAbi::fault(0));
                };
                if above {
                    or8(c, m, c.edi, 0x40)?;
                    c.eax = m.u32(c.ebx.wrapping_add(0x144))?;
                    m.set_u32(c.edi.wrapping_add(0x40), c.eax)?;
                }
                0x0018_ce9b
            }
            0x0018_ce9b => {
                let object = on_object(c, m, 1)?;
                c.edx = m.u32(c.esi.wrapping_add(0x14))?;
                if object {
                    c.eax = m.u32(c.esi.wrapping_add(0x10))?;
                }
                c.ecx = c.edi.wrapping_add(4);
                push(c, m, c.ecx)?;
                if object {
                    push(c, m, c.edx)?;
                } else {
                    c.eax = or(c, c.eax, u32::MAX);
                    push(c, m, c.edx)?;
                }
                push(c, m, c.eax)?;
                let resume = if object { 0x0018_ceb2 } else { 0x0018_cec5 };
                return m.call(c, 0x000b_ab40, resume);
            }
            0x0018_ceb2 | 0x0018_cec5 => 0x0018_cecd,
            0x0018_cecd => {
                if !on_object(c, m, 1)? {
                    set_al(c, m.u8(c.edi.wrapping_add(3))?);
                    let al = logic8(c, c.eax as u8 & 0xf0);
                    set_al(c, al);
                    0x0018_cfa9
                } else {
                    c.ecx = and(c, c.ecx, 0);
                    c.ecx = u32::from(m.u16(c.esi.wrapping_add(6))?);
                    c.eax = and(c, c.eax, 0);
                    sub_flags(c, c.ecx, 0xffff, 16);
                    if c.ecx as u16 != 0xffff {
                        c.eax = c.ecx;
                        c.ecx = m.u32(c.esi.wrapping_add(0x10))?;
                        return m.call(c, 0x000b_8c40, 0x0018_ceef);
                    }
                    0x0018_ceef
                }
            }
            0x0018_ceef => {
                c.ecx = m.u32(c.esi.wrapping_add(0x10))?;
                for value in [1, c.eax, c.ecx] {
                    push(c, m, value)?;
                }
                set_cl(c, 0);
                logic8(c, 0);
                c.ebx = c.esp.wrapping_add(0x2c);
                return m.call(c, 0x000b_8d30, 0x0018_cf01);
            }
            // The marker's position, then the velocity, ownership and place.
            0x0018_cf01 => {
                c.edx = m.u32(c.esp.wrapping_add(0x80))?;
                c.eax = m.u32(c.esp.wrapping_add(0x84))?;
                c.ecx = c.edi.wrapping_add(0xc);
                m.set_u32(c.ecx, c.edx)?;
                c.edx = m.u32(c.esp.wrapping_add(0x88))?;
                m.set_u32(c.ecx.wrapping_add(4), c.eax)?;
                c.eax = c.esp.wrapping_add(0x5c);
                m.set_u32(c.ecx.wrapping_add(8), c.edx)?;
                return m.call(c, 0x0018_8dd0, 0x0018_cf2a);
            }
            0x0018_cf2a => {
                m.set_u32(c.edi.wrapping_add(0x18), c.eax)?;
                set_al(c, m.u8(c.esi.wrapping_add(3))?);
                set_bl(c, 1);
                sub_flags(c, c.eax & 0xff, 1, 8);
                if c.eax as u8 == 1 {
                    c.eax = m.u32(c.esi.wrapping_add(0x10))?;
                } else {
                    c.eax = or(c, c.eax, u32::MAX);
                }
                push(c, m, 0)?;
                c.ecx = c.edi.wrapping_add(0x1c);
                return m.call(c, 0x000b_a1d0, 0x0018_cf48);
            }
            0x0018_cf48 => {
                c.ecx = object_or_none(c, m, c.ebx as u8, c.ecx)?;
                c.eax = c.edi.wrapping_add(0x28);
                return m.call(c, 0x000b_a300, 0x0018_cf5d);
            }
            0x0018_cf5d => {
                c.eax = object_or_none(c, m, c.ebx as u8, c.eax)?;
                push(c, m, 0)?;
                c.ecx = c.esp.wrapping_add(0x17);
                push(c, m, c.ecx)?;
                push(c, m, c.eax)?;
                m.set_u8(c.esp.wrapping_add(0x1f), c.ebx as u8)?;
                return m.call(c, 0x0018_d4f0, 0x0018_cf7b);
            }
            0x0018_cf7b => {
                set_dl(c, m.u8(c.edi.wrapping_add(3))?);
                set_cl(c, m.u8(c.esp.wrapping_add(0x13))?);
                set_bl(c, m.u8(c.edi.wrapping_add(3))?);
                let dl = logic8(c, c.edx as u8 ^ c.ecx as u8);
                set_dl(c, dl);
                let dl = logic8(c, c.edx as u8 & 0xf);
                set_dl(c, dl);
                let bl = logic8(c, c.ebx as u8 ^ c.edx as u8);
                set_bl(c, bl);
                m.set_u8(c.edi.wrapping_add(3), c.ebx as u8)?;
                let spatial = logic8(c, m.u8(c.ebp)? & 8) != 0;
                set_al(c, c.ebx as u8);
                if spatial && logic8(c, c.eax as u8 & 0xf) == 0 {
                    let al = logic8(c, c.eax as u8 & 0xf1);
                    set_al(c, al);
                    let al = logic8(c, c.eax as u8 | 1);
                    set_al(c, al);
                    or8(c, m, c.edi, 1)?;
                    0x0018_cfa9
                } else {
                    0x0018_cfac
                }
            }
            0x0018_cfa9 => {
                m.set_u8(c.edi.wrapping_add(3), c.eax as u8)?;
                0x0018_cfac
            }
            0x0018_cfac => {
                set_al(c, m.u8(c.esi.wrapping_add(4))?);
                let al = shr8(c, c.eax as u8, 5);
                set_al(c, al);
                if logic8(c, al & 1) != 0 {
                    or8(c, m, c.edi.wrapping_add(1), 4)?;
                }
                return epilogue(c, m, 0x80, 0);
            }
            _ => unreachable!("no block at {pc:#x}"),
        };
    }
}
