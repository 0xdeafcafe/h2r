//! `0x18c060(seconds)`: the game's sound update: listeners, dialogue, then
//! every looping sound a listener's clusters reach. Blocks carry their
//! retail addresses; the walk's data array is at `esp + 0x1c` and its index
//! at `esp + 0x24`.

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

use super::cpu::*;

pub(super) const ENTRY: u32 = 0x0018_c060;
const SOUND_GLOBALS: u32 = 0x004e_6380;
const GAME_TIME: u32 = 0x0051_0c54;

pub(super) fn run(c: &mut CpuAbi, m: &mut Guest, mut pc: u32) -> Result<TransferAbi, GuestFault> {
    loop {
        pc = match pc {
            ENTRY => {
                c.eax = m.u32(SOUND_GLOBALS)?;
                set_cl(c, m.u8(c.eax.wrapping_add(0x78))?);
                c.esp = sub(c, c.esp, 0x18);
                let mut on = logic8(c, c.ecx as u8) != 0;
                for offset in [0x79, 0x7a] {
                    if !on {
                        break;
                    }
                    set_cl(c, m.u8(c.eax.wrapping_add(offset))?);
                    on = logic8(c, c.ecx as u8) != 0;
                }
                if on {
                    push(c, m, 0)?;
                    return m.call(c, 0x0012_7400, 0x0018_c084);
                }
                0x0018_c084
            }
            0x0018_c084 => {
                for value in [c.ebx, c.ebp, c.esi, c.edi] {
                    push(c, m, value)?;
                }
                return m.call(c, 0x0018_cb10, 0x0018_c08d);
            }
            0x0018_c08d => {
                c.esi = m.u32(c.esp.wrapping_add(0x2c))?;
                push(c, m, c.esi)?;
                return m.call(c, 0x0018_bb80, 0x0018_c097);
            }
            0x0018_c097 => {
                push(c, m, c.esi)?;
                return m.call(c, 0x0022_5b60, 0x0018_c09d);
            }
            0x0018_c09d => return m.call(c, 0x0018_bf90, 0x0018_c0a2),
            0x0018_c0a2 => {
                c.eax = m.u32(0x0051_0c50)?;
                c.ecx = or(c, c.ecx, u32::MAX);
                logic_flags(c, c.eax);
                let mut paused = false;
                if c.eax != 0 {
                    set_dl(c, m.u8(c.eax.wrapping_add(5))?);
                    paused = logic8(c, c.edx as u8) != 0;
                }
                if paused {
                    c.ecx = and(c, c.ecx, 0);
                } else {
                    c.eax = m.u32(0x004e_d288)?;
                    c.edx = m.u32(c.eax.wrapping_add(0x24))?;
                    c.eax = m.u32(GAME_TIME)?;
                    let time = m.u32(c.eax.wrapping_add(8))?;
                    sub_flags(c, c.edx, time, 32);
                    if (c.edx as i32) >= time as i32 {
                        c.ecx = 1;
                    }
                }
                return m.call(c, 0x0012_72c0, 0x0018_c0d5);
            }
            0x0018_c0d5 => {
                c.ebx = m.u32(LOOPING)?;
                c.ebp = c.ebx;
                m.set_u32(c.esp.wrapping_add(0x1c), c.ebp)?;
                m.set_u32(c.esp.wrapping_add(0x24), u32::MAX)?;
                0x0018_c0f0
            }
            0x0018_c0eb => {
                c.ebp = m.u32(c.esp.wrapping_add(0x1c))?;
                0x0018_c0f0
            }
            // The next live looping sound.
            0x0018_c0f0 => {
                c.eax = m.u32(c.esp.wrapping_add(0x24))?;
                c.eax = inc(c, c.eax);
                let mut found = false;
                if c.eax as i32 >= 0 {
                    c.esi = m.u32(c.ebp.wrapping_add(0x38))?;
                    sub_flags(c, c.eax, c.esi, 32);
                    if (c.eax as i32) < c.esi as i32 {
                        c.edx = m.u32(c.ebp.wrapping_add(0x48))?;
                        loop {
                            c.ecx = c.eax;
                            c.ecx = and(c, c.ecx, 0x1f);
                            c.edi = 1;
                            c.edi = shl(c, c.edi, c.ecx);
                            c.ecx = c.eax;
                            c.ecx = sar(c, c.ecx, 5);
                            let used = m.u32(c.edx.wrapping_add(c.ecx.wrapping_mul(4)))? & c.edi;
                            logic_flags(c, used);
                            if used != 0 {
                                found = true;
                                break;
                            }
                            c.eax = inc(c, c.eax);
                            sub_flags(c, c.eax, c.esi, 32);
                            if c.eax as i32 >= c.esi as i32 {
                                break;
                            }
                        }
                    }
                }
                if found {
                    sub_flags(c, c.eax, u32::MAX, 32);
                    found = c.eax != u32::MAX;
                }
                if found { 0x0018_c139 } else { 0x0018_c11c }
            }
            0x0018_c11c => {
                c.eax = m.u32(SOUND_GLOBALS)?;
                m.set_u8(c.eax.wrapping_add(0x7e), 1)?;
                return m.call(c, 0x0021_d390, 0x0018_c12a);
            }
            0x0018_c12a => return epilogue(c, m, 0x18, 4),
            0x0018_c139 => {
                c.esi = m.u32(c.ebp.wrapping_add(0x24))?;
                c.edi = m.u32(c.ebp.wrapping_add(0x44))?;
                c.esi = imul(c, c.esi, c.eax);
                c.esi = add(c, c.esi, c.edi);
                c.edi = sx16(m, c.esi)?;
                c.edi = shl(c, c.edi, 0x10);
                c.edi = or(c, c.edi, c.eax);
                m.set_u32(c.esp.wrapping_add(0x24), c.eax)?;
                if cmp8(c, m, c.esi.wrapping_add(3), 4)? {
                    c.eax = m.u32(c.esi.wrapping_add(0x10))?;
                    sub_flags(c, c.eax, u32::MAX, 32);
                    if c.eax != u32::MAX {
                        c.edx = m.u32(GAME_TIME)?;
                        let time = m.u32(c.edx.wrapping_add(8))?;
                        sub_flags(c, c.eax, time, 32);
                        if c.eax as i32 <= time as i32 {
                            c.ecx = m.u32(c.ebx.wrapping_add(0x44))?;
                            c.eax = c.edi;
                            c.eax = and(c, c.eax, 0xffff);
                            c.eax = c.eax.wrapping_mul(3);
                            let row = c.ecx.wrapping_add(c.eax.wrapping_mul(8));
                            or8(c, m, row.wrapping_add(4), 2)?;
                            c.eax = row.wrapping_add(4);
                        }
                    }
                }
                if cmp8(c, m, c.esi.wrapping_add(3), 1)? {
                    0x0018_c196
                } else {
                    push(c, m, c.edi)?;
                    return m.call(c, super::audible::ENTRY, 0x0018_c18b);
                }
            }
            0x0018_c18b => {
                c.ebx = m.u32(LOOPING)?;
                0x0018_c0f0
            }
            // On an object: gone, or in an audible cluster.
            0x0018_c196 => {
                if logic8(c, m.u8(c.esi.wrapping_add(4))? & 1) == 0 {
                    0x0018_c1ea
                } else {
                    c.eax = m.u32(c.esi.wrapping_add(0x10))?;
                    push(c, m, u32::MAX)?;
                    return m.call(c, 0x000b_adc0, 0x0018_c1a6);
                }
            }
            0x0018_c1a6 => {
                logic_flags(c, c.eax);
                if c.eax != 0 {
                    0x0018_c1ea
                } else {
                    c.edx = m.u32(c.esi.wrapping_add(0xc))?;
                    push(c, m, c.edx)?;
                    return m.call(c, SOUND_INDEX, 0x0018_c1b3);
                }
            }
            0x0018_c1b3 => {
                sub_flags(c, c.eax, c.edi, 32);
                if c.eax != c.edi {
                    0x0018_c1dc
                } else {
                    c.esi = m.u32(c.esi.wrapping_add(0xc))?;
                    push(c, m, c.esi)?;
                    return m.call(c, SOUND_INDEX, 0x0018_c1c0);
                }
            }
            0x0018_c1c0 => {
                sub_flags(c, c.eax, u32::MAX, 32);
                if c.eax != u32::MAX {
                    c.ecx = m.u32(c.ebx.wrapping_add(0x44))?;
                    c.eax = and(c, c.eax, 0xffff);
                    c.eax = c.eax.wrapping_mul(3);
                    c.eax = c.ecx.wrapping_add(c.eax.wrapping_mul(8));
                    let owner = m.u32(c.eax.wrapping_add(0xc))?;
                    sub_flags(c, owner, c.esi, 32);
                    if owner == c.esi {
                        and8(c, m, c.eax.wrapping_add(4), 0xdf)?;
                    }
                }
                0x0018_c1dc
            }
            0x0018_c1dc => {
                c.eax = c.edi;
                c.edx = c.ebx;
                return m.call(c, 0x0016_ba40, 0x0018_c1e5);
            }
            0x0018_c1e5 => 0x0018_c0f0,
            0x0018_c1ea => {
                c.ebp = m.u32(c.esi.wrapping_add(0x10))?;
                c.eax = c.ebp;
                return m.call(c, 0x000b_9d20, 0x0018_c1f4);
            }
            0x0018_c1f4 => {
                if logic8(c, c.eax as u8) == 0 {
                    0x0018_c0eb
                } else {
                    c.eax = c.esp.wrapping_add(0x10);
                    c.ecx = c.ebp;
                    return m.call(c, 0x000b_a300, 0x0018_c207);
                }
            }
            0x0018_c207 => {
                c.eax = m.u32(c.esp.wrapping_add(0x14))?;
                sub_flags(c, c.eax & 0xffff, 0xffff, 16);
                let mut heard = false;
                if c.eax as u16 != 0xffff {
                    c.eax = c.eax as i16 as u32;
                    c.ecx = c.eax;
                    c.ecx = and(c, c.ecx, 0x1f);
                    c.edx = 1;
                    c.edx = shl(c, c.edx, c.ecx);
                    c.eax = sar(c, c.eax, 5);
                    let word = m.u32(0x0054_e8a0_u32.wrapping_add(c.eax.wrapping_mul(4)))?;
                    logic_flags(c, word & c.edx);
                    heard = word & c.edx != 0;
                }
                if heard {
                    push(c, m, c.edi)?;
                    return m.call(c, super::audible::ENTRY, 0x0018_c232);
                }
                and8(c, m, c.esi.wrapping_add(5), 0xfe)?;
                0x0018_c0eb
            }
            0x0018_c232 => {
                c.ebx = m.u32(LOOPING)?;
                0x0018_c0eb
            }
            _ => unreachable!("no block at {pc:#x}"),
        };
    }
}
