use super::*;

/// ECX the screen: follows the matchmaking stage.
pub(super) fn update_matchmaking(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        pc = match pc {
            0x25_1b39 => {
                push_at(cpu, mem, pc, cpu.ebp)?;
                cpu.ebp = cpu.esp;
                pushes(cpu, mem, 0x25_1b3c, &[cpu.ecx, cpu.ebx])?;
                cpu.eax = zero(cpu);
                cpu.ebx = cpu.ecx;
                let flags = byte(cpu, mem, 0x25_1b42, cpu.ebx.wrapping_add(0x42))?;
                cpu.eax = u32::from(flags >> 1);
                if test8(cpu, cpu.eax & 1) {
                    0x25_1bf5
                } else {
                    push_at(cpu, mem, 0x25_1b4f, cpu.esi)?;
                    return go(cpu, mem, 0x25_142f, 0x25_1b55);
                }
            }
            0x25_1b55 => {
                cpu.esi = cpu.eax;
                let shown = read(cpu, mem, 0x25_1b57, cpu.ebx.wrapping_add(0x618))?;
                if equal(cpu, shown, cpu.esi) {
                    0x25_1bad
                } else {
                    cpu.eax = frame(cpu, -4);
                    push_at(cpu, mem, 0x25_1b62, cpu.eax)?;
                    cpu.ecx = cpu.ebx;
                    write(cpu, mem, 0x25_1b65, frame(cpu, -4), cpu.esi)?;
                    return go(cpu, mem, 0x23_0427, 0x25_1b6d);
                }
            }
            0x25_1b6d => return go(cpu, mem, 0x19_9d7c, 0x25_1b72),
            0x25_1b72 => {
                write(cpu, mem, pc, cpu.ebx.wrapping_add(0x610), cpu.eax)?;
                write(cpu, mem, 0x25_1b78, cpu.ebx.wrapping_add(0x618), cpu.esi)?;
                return go(cpu, mem, 0x7_5870, 0x25_1b83);
            }
            0x25_1b83 => {
                let shown = read(cpu, mem, pc, cpu.ebx.wrapping_add(0x618))?;
                let early = less(cpu, shown, 1);
                write(cpu, mem, 0x25_1b8a, cpu.ebx.wrapping_add(0x614), cpu.eax)?;
                if early {
                    0x25_1b97
                } else {
                    return go(cpu, mem, 0x14_8523, 0x25_1b97);
                }
            }
            0x25_1b97 => {
                if equal(cpu, cpu.esi, 3) {
                    push_at(cpu, mem, 0x25_1b9c, 0xc)?;
                    cpu.eax = pop_at(cpu, mem, 0x25_1b9e)?;
                    return go(cpu, mem, 0x23_6299, 0x25_1ba4);
                }
                0x25_1ba4
            }
            0x25_1ba4 => {
                push_at(cpu, mem, pc, 1)?;
                cpu.eax = cpu.ebx;
                return go(cpu, mem, 0x22_ecb4, 0x25_1bad);
            }
            0x25_1bad => {
                cpu.esi = sub(cpu, cpu.esi, 0);
                if cpu.esi == 0 {
                    push_at(cpu, mem, 0x25_1bc9, cpu.ebx)?;
                    return go(cpu, mem, 0x25_1c68, 0x25_1bcf);
                }
                cpu.esi = dec(cpu, cpu.esi);
                if cpu.esi == 0 {
                    return go(cpu, mem, 0x25_1f8d, 0x25_1bc7);
                }
                cpu.esi = dec(cpu, cpu.esi);
                if cpu.esi == 0 {
                    0x25_1bcf
                } else {
                    cpu.esi = dec(cpu, cpu.esi);
                    if cpu.esi == 0 {
                        return go(cpu, mem, 0x25_1d84, 0x25_1bc0);
                    }
                    0x25_1bcf
                }
            }
            0x25_1bc0 | 0x25_1bc7 => 0x25_1bcf,
            0x25_1bcf => return go(cpu, mem, 0x6_c7e0, 0x25_1bd4),
            0x25_1bd4 => {
                if test8(cpu, cpu.eax) {
                    return go(cpu, mem, 0x18_f911, 0x25_1bdd);
                }
                0x25_1be2
            }
            0x25_1bdd => {
                logic_flags(cpu, cpu.eax as u16 as i16 as u32);
                if cpu.eax as u16 != 0 {
                    0x25_1bf4
                } else {
                    0x25_1be2
                }
            }
            0x25_1be2 => {
                push_at(cpu, mem, pc, cpu.ebx)?;
                cpu.esi = zero(cpu);
                write(cpu, mem, 0x25_1be5, cpu.ebx.wrapping_add(0x610), 1)?;
                return go(cpu, mem, 0x25_217b, 0x25_1bf4);
            }
            0x25_1bf4 => {
                cpu.esi = pop_at(cpu, mem, pc)?;
                0x25_1bf5
            }
            0x25_1bf5 => {
                cpu.ecx = cpu.ebx;
                return go(cpu, mem, UPDATE_WIDGET, 0x25_1bfc);
            }
            _ => {
                cpu.ebx = pop_at(cpu, mem, 0x25_1bfc)?;
                return leave_ret(cpu, mem, 0x25_1bfd, 0);
            }
        };
    }
}

/// ESI a 256-character buffer and the screen on the stack: the clans
/// matched, one per team.
pub(super) fn clan_matchup(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    const PREFIX: u32 = 0x42_d494;
    let terminate = |cpu: &mut CpuAbi, mem: &mut Guest, at: u32| {
        logic_flags(cpu, 0);
        set_word(cpu, mem, at, cpu.esi.wrapping_add(0x1fe), 0)
    };
    loop {
        pc = match pc {
            0x25_1c91 => {
                enter(cpu, mem, pc, 0x214)?;
                set_word(cpu, mem, 0x25_1c9a, frame(cpu, -0x214), 0)?;
                logic_flags(cpu, 0);
                cpu.eax = zero(cpu);
                pushes(cpu, mem, 0x25_1ca4, &[cpu.ebx, cpu.edi])?;
                // One flag per team, fifteen more cleared after the first.
                set_byte(cpu, mem, 0x25_1ca6, frame(cpu, -0x14), 0)?;
                cpu.edi = frame(cpu, -0x13);
                for _ in 0..3 {
                    write(cpu, mem, 0x25_1cad, cpu.edi, 0)?;
                    cpu.edi = cpu.edi.wrapping_add(string_step(cpu, 4));
                }
                set_word(cpu, mem, 0x25_1cb0, cpu.edi, 0)?;
                cpu.edi = cpu.edi.wrapping_add(string_step(cpu, 2));
                set_byte(cpu, mem, 0x25_1cb2, cpu.edi, 0)?;
                cpu.edi = cpu.edi.wrapping_add(string_step(cpu, 1));
                cpu.eax = frame(cpu, -0x214);
                push_at(cpu, mem, 0x25_1cb9, cpu.eax)?;
                cpu.eax = read(cpu, mem, 0x25_1cba, frame(cpu, 8))?;
                set_byte(cpu, mem, 0x25_1cbd, frame(cpu, -1), 1)?;
                return go(cpu, mem, 0x22_f871, 0x25_1cc6);
            }
            0x25_1cc6 => {
                cpu.eax = read(cpu, mem, pc, cpu.eax.wrapping_add(0x1c))?;
                cpu.edi = 0x600_0442;
                return go(cpu, mem, 0x1a_0180, 0x25_1cd3);
            }
            0x25_1cd3 => {
                write(cpu, mem, pc, frame(cpu, 8), 0)?;
                logic_flags(cpu, 0);
                cpu.edi = 0x100;
                0x25_1cdc
            }
            0x25_1cdc => {
                cpu.eax = read(cpu, mem, pc, frame(cpu, 8))?;
                return go(cpu, mem, 0x19_a9b4, 0x25_1ce4);
            }
            0x25_1ce4 => {
                if !test8(cpu, cpu.eax) {
                    0x25_1d71
                } else {
                    cpu.eax = read(cpu, mem, 0x25_1cec, frame(cpu, 8))?;
                    return go(cpu, mem, 0x19_ab0e, 0x25_1cf4);
                }
            }
            0x25_1cf4 => {
                cpu.ebx = cpu.eax;
                let team = byte(cpu, mem, 0x25_1cf6, cpu.ebx.wrapping_add(0x7c))?;
                cpu.eax = team as i8 as u32;
                let at = frame(cpu, -0x14).wrapping_add(cpu.eax);
                let named = byte(cpu, mem, 0x25_1cfa, at)?;
                if !equal8(cpu, named.into(), 0) {
                    0x25_1d71
                } else {
                    let first = byte(cpu, mem, 0x25_1d01, frame(cpu, -1))?;
                    sub_flags(cpu, first.into(), 0, 8);
                    cpu.eax = cpu.esi;
                    cpu.ecx = cpu.edi;
                    cpu.edx = if first != 0 {
                        cpu.ebx.wrapping_add(0x50)
                    } else {
                        PREFIX
                    };
                    let resume = if first != 0 { 0x25_1d13 } else { 0x25_1d23 };
                    return go(cpu, mem, 0x13_fa70, resume);
                }
            }
            0x25_1d13 => {
                set_byte(cpu, mem, pc, frame(cpu, -1), 0)?;
                0x25_1d60
            }
            0x25_1d23 => {
                terminate(cpu, mem, pc)?;
                cpu.ecx = cpu.edi;
                cpu.edx = frame(cpu, -0x214);
                cpu.eax = cpu.esi;
                return go(cpu, mem, 0x13_fa70, 0x25_1d3a);
            }
            0x25_1d3a => {
                terminate(cpu, mem, pc)?;
                cpu.ecx = cpu.edi;
                cpu.edx = PREFIX;
                return go(cpu, mem, 0x13_fa70, 0x25_1d4e);
            }
            0x25_1d4e => {
                terminate(cpu, mem, pc)?;
                cpu.edx = cpu.ebx.wrapping_add(0x50);
                cpu.ecx = cpu.edi;
                return go(cpu, mem, 0x13_fa70, 0x25_1d60);
            }
            0x25_1d60 => {
                terminate(cpu, mem, pc)?;
                let team = byte(cpu, mem, 0x25_1d68, cpu.ebx.wrapping_add(0x7c))?;
                cpu.eax = team as i8 as u32;
                let at = frame(cpu, -0x14).wrapping_add(cpu.eax);
                set_byte(cpu, mem, 0x25_1d6c, at, 1)?;
                0x25_1d71
            }
            0x25_1d71 => {
                let next = read(cpu, mem, pc, frame(cpu, 8))?;
                let next = inc(cpu, next);
                write(cpu, mem, pc, frame(cpu, 8), next)?;
                if less(cpu, next, 0x10) {
                    0x25_1cdc
                } else {
                    0x25_1d7e
                }
            }
            _ => {
                cpu.edi = pop_at(cpu, mem, 0x25_1d7e)?;
                cpu.ebx = pop_at(cpu, mem, 0x25_1d7f)?;
                return leave_ret(cpu, mem, 0x25_1d80, 4);
            }
        };
    }
}

/// EBX the screen: the match found, its map, rules and clans.
pub(super) fn update_countdown(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    // The frame sits 78h below the saved EBP, holding the children.
    const BUFFER: i32 = -0x1b0;
    let find = |cpu: &mut CpuAbi, mem: &mut Guest, at: i32, kind: u32, index: u32, resume: u32| {
        write(cpu, mem, resume - 8, frame(cpu, at), cpu.eax)?;
        child(cpu, mem, cpu.ebx, kind, index, resume)
    };
    loop {
        pc = match pc {
            0x25_1d84 => {
                push_at(cpu, mem, pc, cpu.ebp)?;
                cpu.ebp = cpu.esp.wrapping_sub(0x78);
                cpu.esp = sub(cpu, cpu.esp, 0x228);
                pushes(cpu, mem, 0x25_1d8f, &[cpu.esi, cpu.edi])?;
                return go(cpu, mem, 0x6_49c0, 0x25_1d96);
            }
            0x25_1d96 => {
                cpu.esi = zero(cpu);
                cpu.edi = 6;
                write(cpu, mem, 0x25_1da1, frame(cpu, 0x70), cpu.eax)?;
                return child(cpu, mem, cpu.ebx, 6, 2, 0x25_1da9);
            }
            0x25_1da9 => return find(cpu, mem, 0x54, 6, 0xd, 0x25_1db7),
            0x25_1db7 => return find(cpu, mem, 0x50, 6, 6, 0x25_1dc4),
            0x25_1dc4 => return find(cpu, mem, 0x60, 6, 7, 0x25_1dd2),
            0x25_1dd2 => return find(cpu, mem, 0x68, 6, 8, 0x25_1de0),
            0x25_1de0 => return find(cpu, mem, 0x58, 6, 9, 0x25_1dee),
            0x25_1dee => return find(cpu, mem, 0x64, 6, 0xa, 0x25_1dfc),
            0x25_1dfc => return find(cpu, mem, 0x5c, 6, 0xb, 0x25_1e0a),
            0x25_1e0a => return find(cpu, mem, 0x6c, 6, 4, 0x25_1e18),
            0x25_1e18 => {
                cpu.edi = cpu.eax;
                return child(cpu, mem, cpu.ebx, 8, 0xc, 0x25_1e26);
            }
            0x25_1e26 => {
                let titled = !equal(cpu, cpu.edi, cpu.esi);
                write(cpu, mem, 0x25_1e28, frame(cpu, 0x74), cpu.eax)?;
                if titled {
                    push_at(cpu, mem, 0x25_1e2d, 0x0f00_01df)?;
                    return go(cpu, mem, SET_STRING, 0x25_1e37);
                }
                0x25_1e37
            }
            0x25_1e37 => return go(cpu, mem, 0x19_a107, 0x25_1e3c),
            0x25_1e3c => {
                if !test8(cpu, cpu.eax) {
                    0x25_1e6b
                } else {
                    set_word(cpu, mem, 0x25_1e40, frame(cpu, BUFFER), cpu.esi as u16)?;
                    push_at(cpu, mem, 0x25_1e47, cpu.ebx)?;
                    cpu.esi = frame(cpu, BUFFER);
                    return go(cpu, mem, 0x25_1c91, 0x25_1e53);
                }
            }
            0x25_1e53 => {
                cpu.ecx = read(cpu, mem, pc, frame(cpu, 0x50))?;
                cpu.eax = read(cpu, mem, 0x25_1e56, cpu.ecx)?;
                return virtual_call(cpu, mem, cpu.eax, 0x3c, 0x25_1e5b);
            }
            0x25_1e5b => {
                cpu.edx = read(cpu, mem, pc, cpu.eax)?;
                cpu.ecx = frame(cpu, BUFFER);
                push_at(cpu, mem, 0x25_1e63, cpu.ecx)?;
                cpu.ecx = cpu.eax;
                return virtual_call(cpu, mem, cpu.edx, 4, 0x25_1e69);
            }
            0x25_1e69 => {
                cpu.esi = zero(cpu);
                0x25_1e6b
            }
            0x25_1e6b => {
                let map = read(cpu, mem, pc, frame(cpu, 0x70))?;
                if equal(cpu, map, cpu.esi) {
                    0x25_1f6b
                } else {
                    let widget = read(cpu, mem, 0x25_1e74, frame(cpu, 0x6c))?;
                    if equal(cpu, widget, cpu.esi) {
                        0x25_1f6b
                    } else {
                        cpu.eax = cpu.ebx;
                        return go(cpu, mem, 0x22_f871, 0x25_1e84);
                    }
                }
            }
            0x25_1e84 => {
                cpu.ecx = read(cpu, mem, pc, frame(cpu, 0x74))?;
                cpu.edi = cpu.eax;
                cpu.eax = read(cpu, mem, 0x25_1e89, frame(cpu, 0x70))?;
                return go(cpu, mem, 0x25_0a43, 0x25_1e91);
            }
            0x25_1e91 => {
                if equal(cpu, cpu.edi, cpu.esi) {
                    0x25_1f6b
                } else {
                    cpu.eax = read(cpu, mem, 0x25_1e99, cpu.edi.wrapping_add(0x1c))?;
                    let none = equal(cpu, cpu.eax, u32::MAX);
                    set_word(cpu, mem, 0x25_1e9f, frame(cpu, BUFFER), cpu.esi as u16)?;
                    write(cpu, mem, 0x25_1ea6, frame(cpu, 0x74), cpu.eax)?;
                    if none {
                        0x25_1ec7
                    } else {
                        cpu.eax = frame(cpu, BUFFER);
                        push_at(cpu, mem, 0x25_1eb1, cpu.eax)?;
                        cpu.esi = zero(cpu);
                        cpu.ecx = zero(cpu);
                        cpu.edx = cpu.edi;
                        return go(cpu, mem, 0x23_0195, 0x25_1ebd);
                    }
                }
            }
            0x25_1ebd => {
                cpu.edi = cpu.eax;
                cpu.eax = read(cpu, mem, 0x25_1ebf, frame(cpu, 0x74))?;
                return go(cpu, mem, 0x1a_0180, 0x25_1ec7);
            }
            // The six rule lines, each with its own slot in the screen.
            0x25_1ec7 | 0x25_1ee4 | 0x25_1eff | 0x25_1f1a | 0x25_1f35 | 0x25_1f50 => {
                if pc == 0x25_1ec7 {
                    cpu.edi = read(cpu, mem, pc, frame(cpu, 0x70))?;
                }
                let (line, widget, resume) = match pc {
                    0x25_1ec7 => (0, 0x60, 0x25_1ee4),
                    0x25_1ee4 => (1, 0x68, 0x25_1eff),
                    0x25_1eff => (2, 0x58, 0x25_1f1a),
                    0x25_1f1a => (3, 0x64, 0x25_1f35),
                    0x25_1f35 => (4, 0x5c, 0x25_1f50),
                    _ => (5, 0x6c, 0x25_1f6b),
                };
                cpu.eax = cpu.ebx.wrapping_add(0x622 + line * 0x200);
                push_at(cpu, mem, resume - 0x1a, cpu.eax)?;
                cpu.eax = frame(cpu, BUFFER);
                push_at(cpu, mem, resume - 0x13, cpu.eax)?;
                let widget = read(cpu, mem, resume - 0xc, frame(cpu, widget))?;
                push_at(cpu, mem, resume - 0xc, widget)?;
                match line {
                    0 => cpu.eax = zero(cpu),
                    1 => {
                        cpu.eax = zero(cpu);
                        cpu.eax = inc(cpu, cpu.eax);
                    }
                    _ => {
                        push_at(cpu, mem, resume - 9, line)?;
                        cpu.eax = pop_at(cpu, mem, resume - 7)?;
                    }
                }
                cpu.ecx = cpu.edi;
                return go(cpu, mem, 0x25_092c, resume);
            }
            0x25_1f6b => {
                cpu.edi = read(cpu, mem, pc, frame(cpu, 0x54))?;
                if equal(cpu, cpu.edi, cpu.esi) {
                    0x25_1f80
                } else {
                    return go(cpu, mem, 0x5_9590, 0x25_1f77);
                }
            }
            0x25_1f77 => {
                let chosen = !equal(cpu, cpu.eax, u32::MAX);
                set_al(cpu, chosen.into());
                set_byte(
                    cpu,
                    mem,
                    0x25_1f7d,
                    cpu.edi.wrapping_add(0x6e),
                    chosen.into(),
                )?;
                0x25_1f80
            }
            0x25_1f80 => {
                push_at(cpu, mem, pc, cpu.ebx)?;
                return go(cpu, mem, 0x25_20ff, 0x25_1f86);
            }
            _ => {
                cpu.edi = pop_at(cpu, mem, 0x25_1f86)?;
                cpu.esi = pop_at(cpu, mem, 0x25_1f87)?;
                cpu.ebp = add(cpu, cpu.ebp, 0x78);
                return leave_ret(cpu, mem, 0x25_1f8b, 0);
            }
        };
    }
}

/// EBX the screen: the players gathered so far.
pub(super) fn update_gathering(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        pc = match pc {
            0x25_1f8d => {
                enter(cpu, mem, pc, 0x414)?;
                pushes(cpu, mem, 0x25_1f96, &[cpu.esi, cpu.edi])?;
                cpu.eax = frame(cpu, -0x10);
                push_at(cpu, mem, 0x25_1f9b, cpu.eax)?;
                cpu.eax = frame(cpu, -0x14);
                push_at(cpu, mem, 0x25_1f9f, cpu.eax)?;
                cpu.eax = frame(cpu, -8);
                cpu.esi = zero(cpu);
                push_at(cpu, mem, 0x25_1fa5, cpu.eax)?;
                write(cpu, mem, 0x25_1fa6, frame(cpu, -0x10), 0)?;
                write(cpu, mem, 0x25_1fa9, frame(cpu, -8), 0)?;
                return go(cpu, mem, 0x19_9dc9, 0x25_1fb1);
            }
            0x25_1fb1 => {
                set_byte(cpu, mem, 0x25_1fb8, frame(cpu, -1), cpu.eax as u8)?;
                return child(cpu, mem, cpu.ebx, 6, 2, 0x25_1fc0);
            }
            0x25_1fc0 => {
                cpu.edi = cpu.eax;
                return child(cpu, mem, cpu.ebx, 6, 5, 0x25_1fce);
            }
            0x25_1fce => {
                write(cpu, mem, 0x25_1fd5, frame(cpu, -0xc), cpu.eax)?;
                return child(cpu, mem, cpu.ebx, 6, 7, 0x25_1fdd);
            }
            0x25_1fdd => {
                let titled = !equal(cpu, cpu.edi, cpu.esi);
                write(cpu, mem, 0x25_1fdf, frame(cpu, -0x14), cpu.eax)?;
                if titled {
                    cpu.eax = cpu.ebx;
                    return go(cpu, mem, 0x25_1bff, 0x25_1feb);
                }
                0x25_1ff1
            }
            0x25_1feb => {
                push_at(cpu, mem, pc, cpu.eax)?;
                return go(cpu, mem, SET_STRING, 0x25_1ff1);
            }
            0x25_1ff1 => {
                cpu.edi = cpu.ebx.wrapping_add(0x61c);
                let since = read(cpu, mem, 0x25_1ff7, cpu.edi)?;
                push_at(cpu, mem, 0x25_1ff7, since)?;
                return go(cpu, mem, 0x7_5890, 0x25_1ffe);
            }
            0x25_1ffe => {
                sub_flags(cpu, cpu.eax, 0x3a98, 32);
                if (cpu.eax as i32) <= 0x3a98 {
                    0x25_2013
                } else {
                    set_byte(cpu, mem, 0x25_2005, cpu.ebx.wrapping_add(0x620), 0)?;
                    return go(cpu, mem, 0x7_5870, 0x25_2011);
                }
            }
            0x25_2011 => {
                write(cpu, mem, pc, cpu.edi, cpu.eax)?;
                0x25_2013
            }
            0x25_2013 => {
                let named = byte(cpu, mem, pc, cpu.ebx.wrapping_add(0x620))?;
                if !equal8(cpu, named.into(), 0) {
                    0x25_204f
                } else {
                    cpu.eax = frame(cpu, -0x214);
                    pushes(cpu, mem, 0x25_2022, &[cpu.eax, 1])?;
                    set_word(cpu, mem, 0x25_2025, frame(cpu, -0x214), cpu.esi as u16)?;
                    return go(cpu, mem, 0x8_ca70, 0x25_2031);
                }
            }
            0x25_2031 => {
                if test8(cpu, cpu.eax) {
                    cpu.esi = cpu.ebx.wrapping_add(0x1222);
                    cpu.eax = frame(cpu, -0x214);
                    return go(cpu, mem, 0x8_cc20, 0x25_2046);
                }
                0x25_2048
            }
            0x25_2046 => {
                cpu.esi = zero(cpu);
                0x25_2048
            }
            0x25_2048 => {
                set_byte(cpu, mem, pc, cpu.ebx.wrapping_add(0x620), 1)?;
                0x25_204f
            }
            0x25_204f => {
                cpu.edi = read(cpu, mem, pc, frame(cpu, -0x14))?;
                if equal(cpu, cpu.edi, cpu.esi) {
                    0x25_207a
                } else {
                    cpu.ecx = cpu.ebx.wrapping_add(0x1222);
                    return go(cpu, mem, 0x21_7b70, 0x25_2061);
                }
            }
            0x25_2061 => {
                test(cpu, cpu.eax);
                if (cpu.eax as i32) <= 0 {
                    0x25_207a
                } else {
                    return text_of(cpu, mem, cpu.edi, 0x25_206c);
                }
            }
            0x25_206c => {
                cpu.edx = read(cpu, mem, pc, cpu.eax)?;
                cpu.ecx = cpu.ebx.wrapping_add(0x1222);
                push_at(cpu, mem, 0x25_2074, cpu.ecx)?;
                cpu.ecx = cpu.eax;
                return virtual_call(cpu, mem, cpu.edx, 4, 0x25_207a);
            }
            0x25_207a => {
                cpu.eax = read(cpu, mem, pc, frame(cpu, -0xc))?;
                if equal(cpu, cpu.eax, cpu.esi) {
                    0x25_20fb
                } else {
                    let counting = byte(cpu, mem, 0x25_2081, frame(cpu, -1))?;
                    if equal8(cpu, counting.into(), 0) {
                        0x25_20f7
                    } else {
                        cpu.edi = read(cpu, mem, 0x25_2087, frame(cpu, -0x10))?;
                        let gathered = read(cpu, mem, 0x25_208a, frame(cpu, -8))?;
                        if less(cpu, gathered, cpu.edi) {
                            0x25_20a1
                        } else {
                            push_at(cpu, mem, 0x25_208f, 0x1100_0762)?;
                            cpu.edi = cpu.eax;
                            return go(cpu, mem, SET_STRING, 0x25_209b);
                        }
                    }
                }
            }
            0x25_209b => {
                set_byte(cpu, mem, pc, cpu.edi.wrapping_add(0x6e), 1)?;
                0x25_20fb
            }
            0x25_20a1 => {
                set_word(cpu, mem, pc, frame(cpu, -0x414), cpu.esi as u16)?;
                set_word(cpu, mem, 0x25_20a8, frame(cpu, -0x214), cpu.esi as u16)?;
                cpu.esi = frame(cpu, -0x214);
                cpu.ecx = 0x0e00_0761;
                cpu.eax = cpu.ebx;
                return go(cpu, mem, 0x23_0134, 0x25_20c1);
            }
            0x25_20c1 => {
                let gathered = read(cpu, mem, pc, frame(cpu, -8))?;
                cpu.edi = sub(cpu, cpu.edi, gathered);
                cpu.eax = frame(cpu, -0x214);
                pushes(cpu, mem, 0x25_20ca, &[cpu.edi, cpu.eax])?;
                cpu.esi = frame(cpu, -0x414);
                return go(cpu, mem, 0x16_30e0, 0x25_20d7);
            }
            0x25_20d7 => {
                cpu.esi = read(cpu, mem, pc, frame(cpu, -0xc))?;
                cpu.eax = read(cpu, mem, 0x25_20da, cpu.esi)?;
                cpu.ecx = pop_at(cpu, mem, 0x25_20dc)?;
                cpu.ecx = pop_at(cpu, mem, 0x25_20dd)?;
                cpu.ecx = cpu.esi;
                return virtual_call(cpu, mem, cpu.eax, 0x3c, 0x25_20e3);
            }
            0x25_20e3 => {
                cpu.edx = read(cpu, mem, pc, cpu.eax)?;
                cpu.ecx = frame(cpu, -0x414);
                push_at(cpu, mem, 0x25_20eb, cpu.ecx)?;
                cpu.ecx = cpu.eax;
                return virtual_call(cpu, mem, cpu.edx, 4, 0x25_20f1);
            }
            0x25_20f1 => {
                set_byte(cpu, mem, pc, cpu.esi.wrapping_add(0x6e), 1)?;
                0x25_20fb
            }
            0x25_20f7 => {
                set_byte(cpu, mem, pc, cpu.eax.wrapping_add(0x6e), 0)?;
                0x25_20fb
            }
            _ => {
                cpu.edi = pop_at(cpu, mem, 0x25_20fb)?;
                cpu.esi = pop_at(cpu, mem, 0x25_20fc)?;
                return leave_ret(cpu, mem, 0x25_20fd, 0);
            }
        };
    }
}
