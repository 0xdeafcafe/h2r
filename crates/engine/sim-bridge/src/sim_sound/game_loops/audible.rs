//! `0x18a7b0(loop)`: moves one potentially audible looping sound along:
//! is its source alive, can a listener hear it, then update, refresh or
//! delete it. Blocks carry their retail addresses; ESP is level at every
//! one, with the source at `esp + 0x34` and its copy at `esp + 0x78`.

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

use super::cpu::*;

pub(super) const ENTRY: u32 = 0x0018_a7b0;
/// `0x21a250`: the looping sound manager's update.
const LOOP_UPDATE: u32 = 0x0021_a250;

/// The stack slot `offset` above ESP.
fn slot(c: &CpuAbi, offset: u32) -> u32 {
    c.esp.wrapping_add(offset)
}

/// Whether EBP's looping sound plays on an object, with the `cmp`'s flags.
fn on_object(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    cmp8(c, m, c.ebp.wrapping_add(3), 1)
}

pub(super) fn run(c: &mut CpuAbi, m: &mut Guest, mut pc: u32) -> Result<TransferAbi, GuestFault> {
    loop {
        pc = match pc {
            ENTRY => {
                c.esp = sub(c, c.esp, 0xac);
                c.edx = m.u32(TAGS)?;
                for value in [c.ebx, c.ebp, c.esi, c.edi] {
                    push(c, m, value)?;
                }
                c.edi = m.u32(slot(c, 0xc0))?;
                c.eax = c.edi;
                c.eax = and(c, c.eax, 0xffff);
                c.esi = c.eax.wrapping_mul(3);
                c.eax = m.u32(LOOPING)?;
                c.ebp = m.u32(c.eax.wrapping_add(0x44))?;
                c.esi = shl(c, c.esi, 3);
                c.ecx = m.u32(c.ebp.wrapping_add(c.esi).wrapping_add(0xc))?;
                load_ss(c, 0, m.u32(c.ebp.wrapping_add(c.esi).wrapping_add(8))?);
                c.ebp = add(c, c.ebp, c.esi);
                c.ecx = and(c, c.ecx, 0xffff);
                c.ecx = shl(c, c.ecx, 4);
                c.eax = m.u32(c.ecx.wrapping_add(c.edx).wrapping_add(8))?;
                m.set_u32(slot(c, 0x14), c.eax)?;
                m.set_u32(slot(c, 0x24), bits(c, 0))?;
                let flags = m.u16(c.ebp.wrapping_add(4))?;
                c.eax = (c.eax & !0xffff) | u32::from(flags);
                set_bl(c, (c.eax >> 8) as u8);
                let owner = logic8(c, c.ebx as u8 & 1);
                set_bl(c, owner);
                set_cl(c, c.eax as u8);
                logic8(c, c.ecx as u8 & 1);
                m.set_u8(slot(c, 0x1b), c.ebx as u8)?;
                if c.ecx & 1 != 0 {
                    0x0018_a841
                } else {
                    let object = on_object(c, m)?;
                    c.edx = m.u32(c.ebp.wrapping_add(0x14))?;
                    if object {
                        c.eax = m.u32(c.ebp.wrapping_add(0x10))?;
                    }
                    c.ecx = slot(c, 0x24);
                    push(c, m, c.ecx)?;
                    if object {
                        push(c, m, c.edx)?;
                    } else {
                        c.eax = or(c, c.eax, u32::MAX);
                        push(c, m, c.edx)?;
                    }
                    push(c, m, c.eax)?;
                    let resume = if object { 0x0018_a82b } else { 0x0018_a83f };
                    return m.call(c, 0x000b_ab40, resume);
                }
            }
            0x0018_a82b | 0x0018_a83f => 0x0018_a847,
            0x0018_a841 => {
                let al = shr8(c, c.eax as u8, 1);
                set_al(c, !al);
                let al = logic8(c, c.eax as u8 & 1);
                set_al(c, al);
                0x0018_a847
            }
            0x0018_a847 => {
                m.set_u8(slot(c, 0x13), c.eax as u8)?;
                c.eax = m.u32(LOOPING)?;
                c.eax = m.u32(c.eax.wrapping_add(0x44))?;
                set_cl(c, m.u8(c.eax.wrapping_add(c.esi).wrapping_add(3))?);
                c.eax = add(c, c.eax, c.esi);
                logic8(c, c.ecx as u8);
                m.set_u32(slot(c, 0x20), c.edi)?;
                if c.ecx as u8 == 0 {
                    c.ecx = sx8(m, c.eax.wrapping_add(0x14))?;
                    sub_flags(c, c.ecx, u32::MAX, 32);
                    if c.ecx != u32::MAX {
                        c.eax = m.u32(c.eax.wrapping_add(0xc))?;
                        c.eax = or(c, c.eax, 0x8000);
                        m.set_u32(slot(c, 0x20), c.eax)?;
                    }
                }
                0x0018_a876
            }
            // The identity of a sound its class keeps one of per owner.
            0x0018_a876 => {
                c.ecx = m.u32(slot(c, 0x14))?;
                c.edx = m.u32(c.ecx)?;
                logic8(c, c.edx as u8 & 0x10);
                m.set_u32(slot(c, 0x1c), u32::MAX)?;
                let mut owned = c.edx & 0x10 != 0 && on_object(c, m)?;
                let mut keyed = owned;
                if !owned {
                    logic8(c, c.edx as u8 & 0x20);
                    keyed = c.edx & 0x20 != 0;
                    owned = keyed && on_object(c, m)?;
                }
                if keyed {
                    let mut identity = false;
                    if owned {
                        c.eax = m.u32(c.ebp.wrapping_add(0x10))?;
                        sub_flags(c, c.eax, u32::MAX, 32);
                        identity = c.eax != u32::MAX;
                    }
                    if !identity {
                        c.eax = c.edi;
                        c.eax = or(c, c.eax, 0x2000);
                    }
                    m.set_u32(slot(c, 0x1c), c.eax)?;
                }
                0x0018_a8ad
            }
            0x0018_a8ad => {
                set_al(c, m.u8(slot(c, 0x13))?);
                if logic8(c, c.eax as u8) != 0 {
                    0x0018_a8d5
                } else {
                    set_al(c, m.u8(c.ebp.wrapping_add(2))?);
                    sub_flags(c, c.eax & 0xff, 3, 8);
                    if c.eax as u8 == 3 {
                        0x0018_aa26
                    } else if logic8(c, c.ebx as u8) != 0 {
                        0x0018_a8d5
                    } else {
                        sub_flags(c, c.eax & 0xff, 3, 8);
                        m.set_u8(c.ebp.wrapping_add(2), 3)?;
                        0x0018_aa26
                    }
                }
            }
            0x0018_a8d5 => {
                set_cl(c, m.u8(c.ebp.wrapping_add(3))?);
                set_al(c, !(c.edx as u8));
                c.ebx = u32::from(c.eax as u8);
                c.eax = 1;
                c.eax = shl(c, c.eax, c.ecx);
                c.ebx = shr(c, c.ebx, 3);
                c.ebx = and(c, c.ebx, 1);
                if logic8(c, c.eax as u8 & 0xe) != 0 && logic8(c, c.edx as u8 & 0x40) == 0 {
                    c.ebx = or(c, c.ebx, 2);
                } else {
                    c.ebx = and(c, c.ebx, !2);
                }
                c.ecx = slot(c, 0x34);
                c.eax = c.edi;
                m.set_u16(slot(c, 0x34), 0)?;
                return m.call(c, super::source::ENTRY, 0x0018_a90f);
            }
            0x0018_a90f => {
                set_cl(c, m.u8(slot(c, 0x34))?);
                set_dl(c, c.ecx as u8);
                let dl = shr8(c, c.edx as u8, 3);
                set_dl(c, dl);
                if logic8(c, dl & 1) != 0 {
                    load_ss(c, 3, m.u32(slot(c, 0x6c))?);
                } else {
                    c.eax = m.u32(slot(c, 0x14))?;
                    load_ss(c, 3, m.u32(c.eax.wrapping_add(0x10))?);
                }
                c.eax = and(c, c.eax, 0);
                c.eax = u32::from(m.u16(c.ebp.wrapping_add(4))?);
                c.edi = u32::from(c.eax as u8);
                c.edi = shr(c, c.edi, 4);
                set_dl(c, c.eax as u8);
                let dl = shr8(c, c.edx as u8, 7);
                set_dl(c, dl);
                c.edi = and(c, c.edi, 1);
                logic8(c, c.edx as u8 & 1);
                m.set_u32(slot(c, 0x14), c.eax)?;
                c.edi = if c.edx & 1 != 0 {
                    or(c, c.edi, 4)
                } else {
                    and(c, c.edi, !4)
                };
                c.edi = if cmp8(c, m, c.ebp.wrapping_add(3), 4)? {
                    or(c, c.edi, 0x10)
                } else {
                    and(c, c.edi, !0x10)
                };
                if logic8(c, c.ebx as u8 & 2) == 0 {
                    0x0018_a987
                } else {
                    let cl = shr8(c, c.ecx as u8, 1);
                    set_cl(c, cl);
                    if logic8(c, cl & 1) != 0 {
                        0x0018_a987
                    } else {
                        c.esi = slot(c, 0x40);
                        return m.call(c, 0x0018_d670, 0x0018_a976);
                    }
                }
            }
            0x0018_a976 => {
                if logic8(c, c.eax as u8) != 0 {
                    c.eax = m.u32(slot(c, 0x14))?;
                    0x0018_a987
                } else {
                    and8(c, m, c.ebp.wrapping_add(5), 0xfe)?;
                    0x0018_aa1f
                }
            }
            0x0018_a987 => {
                set_cl(c, m.u8(slot(c, 0x13))?);
                if logic8(c, c.ecx as u8) == 0 {
                    0x0018_aafa
                } else {
                    0x0018_a993
                }
            }
            // Heard: the state the manager is told, then the update.
            0x0018_a993 => {
                c.eax = m.u32(0x0051_0c50)?;
                logic_flags(c, c.eax);
                let mut keep = false;
                if c.eax != 0 {
                    set_cl(c, m.u8(c.eax.wrapping_add(5))?);
                    if logic8(c, c.ecx as u8) != 0 && on_object(c, m)? {
                        c.ecx = m.u32(OBJECTS)?;
                        c.eax = m.u32(c.ebp.wrapping_add(0x10))?;
                        c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
                        c.eax = and(c, c.eax, 0xffff);
                        c.eax = c.eax.wrapping_mul(3);
                        c.ecx = 1;
                        m.set_u32(slot(c, 0x14), c.ecx)?;
                        set_cl(c, m.u8(c.edx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(3))?);
                        c.eax = m.u32(slot(c, 0x14))?;
                        c.eax = shl(c, c.eax, c.ecx);
                        keep = logic8(c, c.eax as u8 & 2) != 0;
                    }
                }
                if !keep {
                    set_cl(c, m.u8(c.ebp.wrapping_add(2))?);
                    c.edx = 1;
                    c.edx = shl(c, c.edx, c.ecx);
                    keep = logic8(c, c.edx as u8 & 3) != 0;
                }
                if keep {
                    c.eax = 1;
                } else {
                    c.eax = and(c, c.eax, 0);
                }
                m.set_u8(c.ebp.wrapping_add(2), c.eax as u8)?;
                c.esi = m.u32(slot(c, 0x1c))?;
                c.ecx = m.u32(slot(c, 0x20))?;
                c.edx = m.u32(c.ebp.wrapping_add(0xc))?;
                for value in [0, c.edi, c.eax] {
                    push(c, m, value)?;
                }
                c.eax = slot(c, 0x40);
                for value in [c.eax, c.esi, c.ecx, c.ebx, c.edx] {
                    push(c, m, value)?;
                }
                return m.call(c, LOOP_UPDATE, 0x0018_aa0f);
            }
            0x0018_aa0f => {
                if logic8(c, c.eax as u8) == 0 {
                    0x0018_aa88
                } else {
                    or8(c, m, c.ebp.wrapping_add(4), 2)?;
                    0x0018_aa17
                }
            }
            0x0018_aa17 => {
                m.set_u8(c.ebp.wrapping_add(2), 3)?;
                0x0018_aa1b
            }
            0x0018_aa1b => {
                or8(c, m, c.ebp.wrapping_add(5), 1)?;
                0x0018_aa1f
            }
            0x0018_aa1f => {
                c.edi = m.u32(slot(c, 0xc0))?;
                0x0018_aa26
            }
            // A stopped one-shot is deleted.
            0x0018_aa26 => {
                if !cmp8(c, m, c.ebp.wrapping_add(2), 3)? {
                    0x0018_aa7b
                } else {
                    set_al(c, m.u8(c.ebp.wrapping_add(4))?);
                    if logic8(c, c.eax as u8 & 0xe) == 0 || logic8(c, c.eax as u8 & 1) == 0 {
                        0x0018_aa7b
                    } else {
                        c.ecx = m.u32(c.ebp.wrapping_add(0xc))?;
                        push(c, m, c.ecx)?;
                        return m.call(c, SOUND_INDEX, 0x0018_aa40);
                    }
                }
            }
            0x0018_aa40 => {
                sub_flags(c, c.eax, c.edi, 32);
                if c.eax != c.edi {
                    0x0018_aa6e
                } else {
                    c.ebp = m.u32(c.ebp.wrapping_add(0xc))?;
                    push(c, m, c.ebp)?;
                    return m.call(c, SOUND_INDEX, 0x0018_aa4d);
                }
            }
            0x0018_aa4d => {
                sub_flags(c, c.eax, u32::MAX, 32);
                if c.eax != u32::MAX {
                    c.eax = and(c, c.eax, 0xffff);
                    c.edx = c.eax.wrapping_mul(3);
                    c.eax = m.u32(LOOPING)?;
                    c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
                    c.eax = c.ecx.wrapping_add(c.edx.wrapping_mul(8));
                    let owner = m.u32(c.eax.wrapping_add(0xc))?;
                    sub_flags(c, owner, c.ebp, 32);
                    if owner == c.ebp {
                        and8(c, m, c.eax.wrapping_add(4), 0xdf)?;
                    }
                }
                0x0018_aa6e
            }
            0x0018_aa6e => {
                c.edx = m.u32(LOOPING)?;
                c.eax = c.edi;
                return m.call(c, 0x0016_ba40, 0x0018_aa7b);
            }
            0x0018_aa7b => return epilogue(c, m, 0xac, 4),
            // Refused: an identified sound takes the new source instead.
            0x0018_aa88 => {
                sub_flags(c, c.esi, u32::MAX, 32);
                if c.esi == u32::MAX {
                    0x0018_aa1b
                } else {
                    let object = on_object(c, m)?;
                    c.ecx = 0x11;
                    c.esi = slot(c, 0x34);
                    c.edi = slot(c, 0x78);
                    let step = if c.eflags & 0x400 != 0 { 4_u32.wrapping_neg() } else { 4 };
                    while c.ecx != 0 {
                        let value = m.u32(c.esi)?;
                        m.set_u32(c.edi, value)?;
                        c.esi = c.esi.wrapping_add(step);
                        c.edi = c.edi.wrapping_add(step);
                        c.ecx -= 1;
                    }
                    if !object {
                        0x0018_aae7
                    } else {
                        c.ebx = m.u32(c.ebp.wrapping_add(0x10))?;
                        c.esi = slot(c, 0x84);
                        c.eax = c.ebx;
                        return m.call(c, 0x000b_9dd0, 0x0018_aab3);
                    }
                }
            }
            0x0018_aab3 => {
                c.edi = and(c, c.edi, 0);
                c.esi = slot(c, 0x28);
                c.eax = c.ebx;
                return m.call(c, 0x000b_9fc0, 0x0018_aac0);
            }
            0x0018_aac0 => {
                c.eax = c.esi;
                return m.call(c, 0x0018_8dd0, 0x0018_aac7);
            }
            0x0018_aac7 => {
                m.set_u32(slot(c, 0x4c), c.eax)?;
                if on_object(c, m)? {
                    c.eax = m.u32(c.ebp.wrapping_add(0x10))?;
                } else {
                    c.eax = or(c, c.eax, u32::MAX);
                }
                push(c, m, 0)?;
                c.ecx = slot(c, 0x98);
                return m.call(c, 0x000b_a1d0, 0x0018_aae7);
            }
            0x0018_aae7 => {
                c.eax = slot(c, 0x78);
                push(c, m, c.eax)?;
                c.eax = m.u32(slot(c, 0x20))?;
                return m.call(c, 0x0021_9c30, 0x0018_aaf5);
            }
            0x0018_aaf5 => 0x0018_aa1b,
            // Not heard: fade it out.
            0x0018_aafa => {
                set_cl(c, c.eax as u8);
                let cl = shr8(c, c.ecx as u8, 2);
                set_cl(c, cl);
                if logic8(c, cl & 1) != 0 {
                    return m.call(c, 0x0018_d6e0, 0x0018_ab09);
                }
                load_ss(c, 0, m.u32(0x0045_dc7c)?);
                let al = shr8(c, c.eax as u8, 3);
                set_al(c, al);
                if logic8(c, al & 1) == 0 {
                    c.xmm[0] = [0; 16];
                }
                0x0018_ab1d
            }
            0x0018_ab09 => 0x0018_ab1d,
            0x0018_ab1d => {
                set_al(c, m.u8(slot(c, 0x1b))?);
                logic8(c, c.eax as u8);
                m.set_u32(slot(c, 0x14), bits(c, 0))?;
                if c.eax as u8 == 0 {
                    0x0018_aa17
                } else {
                    c.edx = m.u32(slot(c, 0x14))?;
                    c.ecx = m.u32(slot(c, 0x1c))?;
                    push(c, m, c.edx)?;
                    c.edx = m.u32(slot(c, 0x24))?;
                    for value in [c.edi, 2] {
                        push(c, m, value)?;
                    }
                    c.eax = slot(c, 0x40);
                    push(c, m, c.eax)?;
                    c.eax = m.u32(c.ebp.wrapping_add(0xc))?;
                    for value in [c.ecx, c.edx, c.ebx, c.eax] {
                        push(c, m, value)?;
                    }
                    return m.call(c, LOOP_UPDATE, 0x0018_ab50);
                }
            }
            0x0018_ab50 => {
                if logic8(c, c.eax as u8) != 0 {
                    0x0018_aa17
                } else {
                    m.set_u8(c.ebp.wrapping_add(2), 2)?;
                    0x0018_aa1b
                }
            }
            _ => unreachable!("no block at {pc:#x}"),
        };
    }
}
