use super::*;

// ---- matchmaking progress ----

/// ECX the screen: fills the list's rows with the players or the slots
/// still wanted, sorted once the match is made.
pub(super) fn update_roster(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        pc = match pc {
            0x25_14fd => {
                enter(cpu, mem, pc, 0x54)?;
                pushes(cpu, mem, 0x25_1503, &[cpu.ebx, cpu.esi, cpu.edi])?;
                cpu.esi = zero(cpu);
                cpu.edi = zero(cpu);
                write(cpu, mem, 0x25_150a, frame(cpu, -0x14), cpu.ecx)?;
                write(cpu, mem, 0x25_150d, frame(cpu, -0x10), 0)?;
                write(cpu, mem, 0x25_1510, frame(cpu, -8), 0)?;
                return go(cpu, mem, 0x25_142f, 0x25_1518);
            }
            0x25_1518 => {
                cpu.ebx = cpu.eax;
                return go(cpu, mem, 0x19_a0c5, 0x25_151f);
            }
            0x25_151f => {
                set_byte(cpu, mem, pc, frame(cpu, -1), cpu.eax as u8)?;
                return go(cpu, mem, 0x19_a127, 0x25_1527);
            }
            0x25_1527 => {
                let found = equal(cpu, cpu.ebx, 3);
                set_byte(cpu, mem, 0x25_152a, frame(cpu, -2), cpu.eax as u8)?;
                if found {
                    0x25_159c
                } else if less(cpu, cpu.ebx, 1) {
                    0x25_153a
                } else {
                    let ranked = byte(cpu, mem, 0x25_1534, frame(cpu, -1))?;
                    if equal8(cpu, ranked.into(), 0) {
                        0x25_159c
                    } else {
                        0x25_153a
                    }
                }
            }
            0x25_153a => return go(cpu, mem, 0x19_9ebc, 0x25_153f),
            0x25_153f => {
                write(cpu, mem, pc, frame(cpu, -0xc), 0)?;
                logic_flags(cpu, 0);
                cpu.esi = cpu.eax;
                push_at(cpu, mem, 0x25_1545, 0)?;
                cpu.eax = frame(cpu, -0xc);
                push_at(cpu, mem, 0x25_154a, cpu.eax)?;
                cpu.eax = frame(cpu, -0x10);
                push_at(cpu, mem, 0x25_154e, cpu.eax)?;
                return go(cpu, mem, 0x19_9dc9, 0x25_1554);
            }
            0x25_1554 => {
                spread_al(cpu);
                let wanted = read(cpu, mem, 0x25_1558, frame(cpu, -0xc))?;
                cpu.eax = and(cpu, cpu.eax, wanted);
                write(cpu, mem, 0x25_155b, frame(cpu, -0xc), cpu.esi)?;
                sub_flags(cpu, cpu.esi, cpu.eax, 32);
                if (cpu.esi as i32) <= (cpu.eax as i32) {
                    write(cpu, mem, 0x25_1562, frame(cpu, -0xc), cpu.eax)?;
                }
                cpu.esi = zero(cpu);
                0x25_1567
            }
            0x25_1567 => {
                cpu.eax = cpu.esi;
                return go(cpu, mem, 0x19_a951, 0x25_156e);
            }
            0x25_156e => {
                if test8(cpu, cpu.eax) {
                    let at = frame(cpu, -0x54).wrapping_add(cpu.edi.wrapping_mul(4));
                    write(cpu, mem, 0x25_1572, at, cpu.esi)?;
                    cpu.edi = inc(cpu, cpu.edi);
                }
                cpu.esi = inc(cpu, cpu.esi);
                if less(cpu, cpu.esi, 0x10) {
                    0x25_1567
                } else {
                    push_at(cpu, mem, 0x25_157d, 0x10)?;
                    cpu.ecx = pop_at(cpu, mem, 0x25_157f)?;
                    let room = less(cpu, cpu.edi, cpu.ecx);
                    write(cpu, mem, 0x25_1582, frame(cpu, -8), cpu.edi)?;
                    if room {
                        let count = read(cpu, mem, 0x25_158b, frame(cpu, -8))?;
                        cpu.ecx = sub(cpu, cpu.ecx, count);
                        cpu.edi = frame(cpu, -0x54).wrapping_add(cpu.edi.wrapping_mul(4));
                        cpu.eax = ones(cpu);
                        fill(cpu, mem, 0x25_1595)?;
                    }
                    0x25_1642
                }
            }
            0x25_159c => return go(cpu, mem, 0x19_9ef8, 0x25_15a1),
            0x25_15a1 => {
                write(cpu, mem, pc, frame(cpu, -0x10), cpu.eax)?;
                0x25_15a4
            }
            0x25_15a4 => {
                cpu.eax = cpu.esi;
                return go(cpu, mem, 0x19_a9b4, 0x25_15ab);
            }
            0x25_15ab => {
                if test8(cpu, cpu.eax) {
                    let at = frame(cpu, -0x54).wrapping_add(cpu.edi.wrapping_mul(4));
                    write(cpu, mem, 0x25_15af, at, cpu.esi)?;
                    cpu.edi = inc(cpu, cpu.edi);
                }
                cpu.esi = inc(cpu, cpu.esi);
                if less(cpu, cpu.esi, 0x10) {
                    0x25_15a4
                } else {
                    push_at(cpu, mem, 0x25_15ba, 0x10)?;
                    cpu.ecx = pop_at(cpu, mem, 0x25_15bc)?;
                    let room = less(cpu, cpu.edi, cpu.ecx);
                    write(cpu, mem, 0x25_15bf, frame(cpu, -8), cpu.edi)?;
                    if room {
                        let count = read(cpu, mem, 0x25_15c4, frame(cpu, -8))?;
                        cpu.ecx = sub(cpu, cpu.ecx, count);
                        cpu.edi = frame(cpu, -0x54).wrapping_add(cpu.edi.wrapping_mul(4));
                        cpu.eax = ones(cpu);
                        fill(cpu, mem, 0x25_15ce)?;
                        cpu.edi = read(cpu, mem, 0x25_15d0, frame(cpu, -8))?;
                    }
                    if equal(cpu, cpu.ebx, 1) {
                        cpu.eax = zero(cpu);
                        push_at(cpu, mem, 0x25_15da, 0)?;
                        cpu.ecx = frame(cpu, -0xc);
                        pushes(cpu, mem, 0x25_15de, &[cpu.ecx, 0])?;
                        write(cpu, mem, 0x25_15e0, frame(cpu, -0xc), 0)?;
                        return go(cpu, mem, 0x19_9dc9, 0x25_15e8);
                    }
                    let found = equal(cpu, cpu.ebx, 3);
                    cpu.eax = read(cpu, mem, 0x25_1603, frame(cpu, -0x10))?;
                    write(cpu, mem, 0x25_1606, frame(cpu, -0xc), cpu.eax)?;
                    if found { 0x25_160b } else { 0x25_1642 }
                }
            }
            0x25_15e8 => {
                cpu.ecx = read(cpu, mem, pc, frame(cpu, -0x10))?;
                spread_al(cpu);
                let wanted = read(cpu, mem, 0x25_15ef, frame(cpu, -0xc))?;
                cpu.eax = and(cpu, cpu.eax, wanted);
                sub_flags(cpu, cpu.ecx, cpu.eax, 32);
                let larger = if (cpu.ecx as i32) > (cpu.eax as i32) {
                    cpu.ecx
                } else {
                    cpu.eax
                };
                write(cpu, mem, 0x25_15f6, frame(cpu, -0xc), larger)?;
                0x25_1642
            }
            0x25_160b => {
                let ranked = byte(cpu, mem, pc, frame(cpu, -1))?;
                let teams;
                if !equal8(cpu, ranked.into(), 0) {
                    teams = byte(cpu, mem, 0x25_1611, frame(cpu, -2))?;
                    sub_flags(cpu, teams.into(), 0, 8);
                    cpu.eax = frame(cpu, -0x54);
                    let order = if teams != 0 { 0x25_1384 } else { 0x25_13fc };
                    push_at(cpu, mem, 0x25_161a, order)?;
                    0x25_1636
                } else {
                    teams = byte(cpu, mem, 0x25_1621, frame(cpu, -2))?;
                    if equal8(cpu, teams.into(), 0) {
                        0x25_1642
                    } else {
                        push_at(cpu, mem, 0x25_1627, 0x25_13c9)?;
                        cpu.eax = frame(cpu, -0x54);
                        0x25_1636
                    }
                }
            }
            0x25_1636 => {
                pushes(cpu, mem, pc, &[4, cpu.edi, cpu.eax])?;
                return go(cpu, mem, 0x32_1460, 0x25_163f);
            }
            0x25_163f => {
                cpu.esp = add(cpu, cpu.esp, 0x10);
                0x25_1642
            }
            0x25_1642 => {
                cpu.eax = read(cpu, mem, pc, frame(cpu, -0x14))?;
                cpu.esi = read(cpu, mem, 0x25_1645, cpu.eax.wrapping_add(0x70))?;
                return go(cpu, mem, DATUMS_EMPTY, 0x25_164d);
            }
            0x25_164d => {
                cpu.edi = zero(cpu);
                let rows = read(cpu, mem, 0x25_164f, frame(cpu, -0xc))?;
                sub_flags(cpu, rows, 0, 32);
                if (rows as i32) <= 0 {
                    0x25_169e
                } else {
                    cpu.esi = 0xffff;
                    0x25_1659
                }
            }
            0x25_1659 => {
                cpu.ebx = read(cpu, mem, pc, frame(cpu, -0x14))?;
                cpu.edx = read(cpu, mem, 0x25_165c, cpu.ebx.wrapping_add(0x70))?;
                return go(cpu, mem, ADD_DATUM, 0x25_1664);
            }
            0x25_1664 => {
                if !equal(cpu, cpu.eax, u32::MAX) {
                    cpu.ecx = read(cpu, mem, 0x25_1669, cpu.ebx.wrapping_add(0x70))?;
                    cpu.ecx = read(cpu, mem, 0x25_166c, cpu.ecx.wrapping_add(0x44))?;
                    cpu.eax = and(cpu, cpu.eax, cpu.esi);
                    let slot = cpu
                        .ecx
                        .wrapping_add(cpu.eax.wrapping_mul(4))
                        .wrapping_add(2);
                    let count = read(cpu, mem, 0x25_1671, frame(cpu, -8))?;
                    if less(cpu, cpu.edi, count) {
                        let at = frame(cpu, -0x54).wrapping_add(cpu.edi.wrapping_mul(4));
                        let player = word(cpu, mem, 0x25_1676, at)?;
                        low16(&mut cpu.edx, player);
                        set_word(cpu, mem, 0x25_167b, slot, player)?;
                    } else {
                        let wanted = read(cpu, mem, 0x25_1682, frame(cpu, -0x10))?;
                        if less(cpu, cpu.edi, wanted) {
                            set_word(cpu, mem, 0x25_168f, slot, 0x10)?;
                        } else {
                            set_word(cpu, mem, 0x25_1687, slot, 0xffff)?;
                            logic_flags(cpu, u32::MAX);
                        }
                    }
                }
                cpu.edi = inc(cpu, cpu.edi);
                let rows = read(cpu, mem, 0x25_1697, frame(cpu, -0xc))?;
                if less(cpu, cpu.edi, rows) {
                    0x25_1659
                } else {
                    0x25_16a1
                }
            }
            0x25_169e => {
                cpu.ebx = read(cpu, mem, pc, frame(cpu, -0x14))?;
                0x25_16a1
            }
            0x25_16a1 => return go(cpu, mem, 0x24_c0c4, 0x25_16a6),
            0x25_16a6 => {
                cpu.ecx = read(cpu, mem, pc, frame(cpu, -0x14))?;
                return go(cpu, mem, LIST_UPDATE, 0x25_16ae);
            }
            _ => {
                cpu.edi = pop_at(cpu, mem, 0x25_16ae)?;
                cpu.esi = pop_at(cpu, mem, 0x25_16af)?;
                cpu.ebx = pop_at(cpu, mem, 0x25_16b0)?;
                return leave_ret(cpu, mem, 0x25_16b1, 0);
            }
        };
    }
}

/// `(list, row, player)`: the player's plate, voice icon and clan.
pub(super) fn format_player(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        pc = match pc {
            0x25_17e2 => {
                enter(cpu, mem, pc, 0x7c)?;
                cpu.ecx = read(cpu, mem, 0x25_17e8, frame(cpu, 0xc))?;
                pushes(cpu, mem, 0x25_17eb, &[cpu.ebx, cpu.esi, cpu.edi])?;
                cpu.ebx = zero(cpu);
                return child(cpu, mem, cpu.ecx, 6, 0, 0x25_17f9);
            }
            0x25_17f9 => {
                cpu.ecx = read(cpu, mem, pc, frame(cpu, 0xc))?;
                cpu.esi = cpu.eax;
                return child(cpu, mem, cpu.ecx, 0xa, 0, 0x25_1807);
            }
            0x25_1807 => {
                cpu.edi = cpu.eax;
                return child(cpu, mem, cpu.edi, 8, 1, 0x25_1815);
            }
            0x25_1815 => {
                write(cpu, mem, 0x25_181c, frame(cpu, -4), cpu.eax)?;
                return child(cpu, mem, cpu.edi, 8, 2, 0x25_1824);
            }
            0x25_1824 => {
                write(cpu, mem, 0x25_182b, frame(cpu, -8), cpu.eax)?;
                return child(cpu, mem, cpu.edi, 8, 3, 0x25_1833);
            }
            0x25_1833 => {
                cpu.edi = cpu.eax;
                return go(cpu, mem, 0x25_142f, 0x25_183a);
            }
            0x25_183a => {
                let found = equal(cpu, cpu.eax, 3);
                let visible = cpu.ebx as u8;
                cpu.ecx = read(cpu, mem, 0x25_183d, frame(cpu, -4))?;
                set_byte(cpu, mem, 0x25_1840, cpu.esi.wrapping_add(0x6e), visible)?;
                set_byte(cpu, mem, 0x25_1843, cpu.ecx.wrapping_add(0x6e), visible)?;
                cpu.ecx = read(cpu, mem, 0x25_1846, frame(cpu, -8))?;
                set_byte(cpu, mem, 0x25_1849, cpu.edi.wrapping_add(0x6e), visible)?;
                set_byte(cpu, mem, 0x25_184c, cpu.ecx.wrapping_add(0x6e), 1)?;
                if found {
                    0x25_187f
                } else if less(cpu, cpu.eax, 1) {
                    0x25_1860
                } else {
                    return go(cpu, mem, 0x19_a0c5, 0x25_185c);
                }
            }
            0x25_185c => {
                if test8(cpu, cpu.eax) {
                    0x25_1860
                } else {
                    0x25_187f
                }
            }
            0x25_1860 => {
                cpu.eax = read(cpu, mem, pc, frame(cpu, 0x10))?;
                return go(cpu, mem, 0x19_a951, 0x25_1868);
            }
            0x25_1868 => {
                if !test8(cpu, cpu.eax) {
                    0x25_1951
                } else {
                    cpu.eax = read(cpu, mem, 0x25_1870, frame(cpu, 0x10))?;
                    return go(cpu, mem, 0x19_aaa5, 0x25_1878);
                }
            }
            0x25_1878 => {
                cpu.esi = cpu.eax;
                write(cpu, mem, 0x25_187a, frame(cpu, -4), cpu.esi)?;
                0x25_189c
            }
            0x25_187f => {
                cpu.eax = read(cpu, mem, pc, frame(cpu, 0x10))?;
                return go(cpu, mem, 0x19_a9b4, 0x25_1887);
            }
            0x25_1887 => {
                if !test8(cpu, cpu.eax) {
                    0x25_1951
                } else {
                    cpu.eax = read(cpu, mem, 0x25_188f, frame(cpu, 0x10))?;
                    return go(cpu, mem, 0x19_ab0e, 0x25_1897);
                }
            }
            0x25_1897 => {
                write(cpu, mem, pc, frame(cpu, -4), cpu.eax)?;
                cpu.esi = cpu.eax;
                0x25_189c
            }
            0x25_189c => {
                if equal(cpu, cpu.esi, cpu.ebx) {
                    0x25_1951
                } else {
                    write(cpu, mem, 0x25_18a4, frame(cpu, -0x7c), cpu.ebx)?;
                    return go(cpu, mem, 0x19_a0c5, 0x25_18ac);
                }
            }
            0x25_18ac => {
                if test8(cpu, cpu.eax) {
                    let rank = byte(cpu, mem, 0x25_18b0, cpu.esi.wrapping_add(0x7e))?;
                    cpu.edi = rank as i8 as u32;
                    cpu.eax = frame(cpu, -0x7c);
                    push_at(cpu, mem, 0x25_18b7, cpu.eax)?;
                    return go(cpu, mem, 0x2b_01a2, 0x25_18bd);
                }
                cpu.edi = ones(cpu);
                return go(cpu, mem, 0x14_9ead, 0x25_18c7);
            }
            0x25_18c7 => {
                cpu.ecx = cpu.eax;
                cpu.eax = frame(cpu, -0x7c);
                return go(cpu, mem, 0x2b_01b5, 0x25_18d1);
            }
            0x25_18bd => 0x25_18d1,
            0x25_18d1 => {
                cpu.esi = add(cpu, cpu.esi, 0x40);
                cpu.edi = frame(cpu, -0x34);
                copy16(cpu, mem, 0x25_18d7)?;
                cpu.esi = read(cpu, mem, 0x25_18db, frame(cpu, -4))?;
                let title = byte(cpu, mem, 0x25_18de, cpu.esi.wrapping_add(0x81))?;
                cpu.eax = title as i8 as u32;
                let flags = frame(cpu, -0x7c);
                for bit in [2, 1] {
                    let value = read(cpu, mem, 0x25_18e5, flags)? | bit;
                    write(cpu, mem, 0x25_18e5, flags, value)?;
                    logic_flags(cpu, value);
                }
                let second = byte(cpu, mem, 0x25_18ed, frame(cpu, -0x7b))? | 1;
                set_byte(cpu, mem, 0x25_18ed, frame(cpu, -0x7b), second)?;
                test8(cpu, second.into());
                write(cpu, mem, 0x25_18f1, frame(cpu, -0x78), cpu.esi)?;
                write(cpu, mem, 0x25_18f4, frame(cpu, -0x18), cpu.eax)?;
                return go(cpu, mem, 0x5_9590, 0x25_18fc);
            }
            0x25_18fc => {
                if equal(cpu, cpu.eax, u32::MAX) {
                    0x25_1937
                } else {
                    return go(cpu, mem, 0x19_a127, 0x25_1906);
                }
            }
            0x25_1906 => {
                if !test8(cpu, cpu.eax) {
                    0x25_1937
                } else {
                    let team = byte(cpu, mem, 0x25_190a, cpu.esi.wrapping_add(0x7c))?;
                    set_al(cpu, team);
                    sub_flags(cpu, team.into(), cpu.ebx, 8);
                    let mut colored = false;
                    if (team as i8) >= (cpu.ebx as u8 as i8) {
                        sub_flags(cpu, team.into(), 8, 8);
                        colored = (team as i8) < 8;
                    }
                    if colored {
                        low16(&mut cpu.eax, team as i8 as u16);
                        set_word(cpu, mem, 0x25_1919, frame(cpu, -0x20), cpu.eax as u16)?;
                        set_byte(cpu, mem, 0x25_191d, frame(cpu, -0x1d), cpu.ebx as u8)?;
                        0x25_192f
                    } else if equal8(cpu, team.into(), 0xff) {
                        set_word(cpu, mem, 0x25_1926, frame(cpu, -0x20), 0xffff)?;
                        logic_flags(cpu, u32::MAX);
                        set_byte(cpu, mem, 0x25_192b, frame(cpu, -0x1d), 1)?;
                        0x25_192f
                    } else {
                        0x25_1937
                    }
                }
            }
            0x25_192f => {
                let flags = frame(cpu, -0x7c);
                let value = read(cpu, mem, pc, flags)? | 4;
                write(cpu, mem, pc, flags, value)?;
                let low = byte(cpu, mem, 0x25_1933, flags)? | 0x80;
                set_byte(cpu, mem, 0x25_1933, flags, low)?;
                test8(cpu, low.into());
                0x25_1937
            }
            0x25_1937 => {
                push_at(cpu, mem, pc, 1)?;
                let row = read(cpu, mem, 0x25_1939, frame(cpu, 0xc))?;
                push_at(cpu, mem, 0x25_1939, row)?;
                cpu.eax = frame(cpu, -0x7c);
                return go(cpu, mem, 0x22_f042, 0x25_1944);
            }
            0x25_1944 => {
                cpu.eax = read(cpu, mem, pc, frame(cpu, 0x10))?;
                cpu.ecx = read(cpu, mem, 0x25_1947, frame(cpu, 0xc))?;
                return go(cpu, mem, 0x25_1977, 0x25_194f);
            }
            0x25_1951 => {
                let list = read(cpu, mem, pc, frame(cpu, 8))?;
                push_at(cpu, mem, pc, list)?;
                cpu.esi = read(cpu, mem, 0x25_1954, frame(cpu, 0xc))?;
                return go(cpu, mem, 0x25_1778, 0x25_195c);
            }
            _ => {
                cpu.edi = pop_at(cpu, mem, 0x25_195c)?;
                cpu.esi = pop_at(cpu, mem, 0x25_195d)?;
                cpu.ebx = pop_at(cpu, mem, 0x25_195e)?;
                return leave_ret(cpu, mem, 0x25_195f, 0xc);
            }
        };
    }
}
