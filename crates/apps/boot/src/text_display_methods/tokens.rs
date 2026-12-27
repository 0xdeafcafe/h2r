//! The placeholder parsers: `parse(unit at [esp+4], out at [esp+8])`.

use super::*;
use sim_bridge::net_world::{MenuClan, online_menu_get_clan};
use SseOp::{Cvtsi2ss, MulSs, Ucomiss};

/// Copies the wide string at EAX to ESI.
const COPY: u32 = 0x08_cc20;
/// Writes the string of the ID in EAX to ESI.
const STRING: u32 = 0x23_620d;
const PRINT: u32 = 0x16_30e0;
/// Copies at most EAX units of EDX to ECX.
const COPY_BOUNDED: u32 = 0x13_fc90;
const VARIANT: u32 = 0x06_49c0;
const DEFAULT_VARIANT: u32 = 0x54_e4a0;
/// `L"%d"`.
const DECIMAL: u32 = 0x45_30bc;

/// `pop esi; ret 8`.
fn done(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    ret(cpu, mem, 8)
}

/// `leave; ret 8`.
fn close(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    leave(cpu, mem)?;
    ret(cpu, mem, 8)
}

/// `pop esi; leave; ret 8`.
fn done_close(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    close(cpu, mem)
}

/// `push esi; mov esi, [esp+0xc]`: ESI the output string.
fn output(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = stack(cpu, mem, 0xc)?;
    Ok(())
}

/// `dec eax` until zero: which of `0..count` EAX was, or `count`.
fn countdown(cpu: &mut CpuAbi, count: u32) -> u32 {
    for index in 1..count {
        cpu.eax = dec(cpu, cpu.eax);
        if cpu.eax == 0 {
            return index;
        }
    }
    count
}

/// `sub eax, 0` then `dec eax`: EAX's value in `0..count`, or `count`.
fn selector(cpu: &mut CpuAbi, count: u32) -> u32 {
    cpu.eax = sub(cpu, cpu.eax, 0);
    if cpu.eax == 0 {
        return 0;
    }
    countdown(cpu, count)
}

/// `0x22d456`: the variant's game type name.
pub(super) fn gametype(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    /// `0x22d4c8`, `0x22d4c9`.
    fn skip(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
        cpu.esi = stack(cpu, mem, 0xc)?;
        cpu.eax = 0x55_c6e4;
        at.call(cpu, mem, COPY, 4)
    }
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            at.call(cpu, mem, 0x14_8350, 1)
        }
        1 => {
            cpu.esi = cpu.eax;
            logic(cpu, cpu.esi);
            if cpu.esi == 0 {
                return skip(at, cpu, mem);
            }
            at.call(cpu, mem, VARIANT, 2)
        }
        2 => {
            logic(cpu, cpu.eax);
            cpu.esi = mem.u32(cpu.esi.wrapping_add(0x14c))?;
            if cpu.eax == 0 {
                cpu.eax = DEFAULT_VARIANT;
            }
            cpu.eax = mem.u32(cpu.eax.wrapping_add(0x44))?;
            cmp(cpu, cpu.eax, 9);
            if cpu.eax > 9 {
                return skip(at, cpu, mem);
            }
            push(cpu, mem, cpu.edi)?;
            let target = mem.u32(cpu.eax.wrapping_mul(4).wrapping_add(0x22_d4db))?;
            cpu.edi = match target {
                0x22_d486 => 0x0800_010b,
                0x22_d48d => 0x1000_010d,
                0x22_d494 => 0x0700_010e,
                0x22_d49b => 0x0600_010f,
                0x22_d4a2 => 0x0700_0110,
                0x22_d4a9 => 0x1000_0111,
                0x22_d4b0 => 0x0a00_0113,
                0x22_d4b7 => 0x0b00_0115,
                0x22_d4c8 => {
                    cpu.edi = pop(cpu, mem)?;
                    return skip(at, cpu, mem);
                }
                _ => return Ok(TransferAbi::jump(target)),
            };
            push(cpu, mem, 0x55_c6e4)?;
            cpu.eax = cpu.esi;
            at.call(cpu, mem, 0x1a_0180, 3)
        }
        3 => {
            cpu.edi = pop(cpu, mem)?;
            skip(at, cpu, mem)
        }
        _ => done(cpu, mem),
    }
}

/// `0x22d503`: the variant's name.
pub(super) fn variant_name(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => at.call(cpu, mem, VARIANT, 1),
        1 => {
            logic(cpu, cpu.eax);
            if cpu.eax == 0 {
                cpu.eax = DEFAULT_VARIANT;
            }
            push(cpu, mem, cpu.esi)?;
            cpu.eax = add(cpu, cpu.eax, 4);
            cpu.esi = 0x55_c4e4;
            at.call(cpu, mem, COPY, 2)
        }
        2 => {
            cpu.eax = cpu.esi;
            cpu.esi = stack(cpu, mem, 0xc)?;
            at.call(cpu, mem, COPY, 3)
        }
        _ => done(cpu, mem),
    }
}

/// `0x22d52e` and `0x22d566`: the hopper's title or description.
fn hopper(at: At, cpu: &mut CpuAbi, mem: &mut Guest, size: u32, target: u32) -> Outcome {
    const HOPPER: u32 = 0x55_c2e0;
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, size);
            at.call(cpu, mem, 0x06_41f0, 1)
        }
        1 => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                mem.set_u32(HOPPER, cpu.eax)?;
            }
            cpu.eax = local(cpu, 0).wrapping_sub(size);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = mem.u32(HOPPER)?;
            at.call(cpu, mem, target, 2)
        }
        2 => {
            logic8(cpu, cpu.eax);
            if cpu.eax as u8 == 0 {
                return close(cpu, mem);
            }
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(local(cpu, 0xc))?;
            cpu.eax = local(cpu, 0).wrapping_sub(size);
            at.call(cpu, mem, COPY, 3)
        }
        _ => done_close(cpu, mem),
    }
}

pub(super) fn hopper_name(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    hopper(at, cpu, mem, 0x20, 0x19_44c0)
}

pub(super) fn hopper_description(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    hopper(at, cpu, mem, 0x100, 0x19_4540)
}

/// `0x22d5a7`: the session's or the menu's map name.
pub(super) fn map_name(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    /// `0x22d5ec`.
    fn found(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
        logic(cpu, cpu.eax);
        if cpu.eax != 0 {
            return at.call(cpu, mem, COPY, 8);
        }
        menu_map(at, cpu, mem)
    }
    /// `0x22d5f0`.
    fn menu_map(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
        let campaign = mem.u32(0x54_e7c0)?;
        cmp(cpu, campaign, u32::MAX);
        if campaign == u32::MAX {
            return last(at, cpu, mem);
        }
        cpu.eax = mem.u32(0x54_e7c4)?;
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax == u32::MAX {
            return last(at, cpu, mem);
        }
        push(cpu, mem, cpu.eax)?;
        at.call(cpu, mem, 0x19_c1f0, 6)
    }
    /// `0x22d61c`.
    fn last(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
        cpu.eax = cpu.esi;
        cpu.esi = mem.u32(local(cpu, 0xc))?;
        at.call(cpu, mem, COPY, 9)
    }
    match at.step {
        0 => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.esi)?;
            for offset in [-4, -8] {
                cpu.eax = local(cpu, offset);
                push(cpu, mem, cpu.eax)?;
            }
            at.call(cpu, mem, 0x19_a84e, 1)
        }
        1 => {
            logic8(cpu, cpu.eax);
            cpu.esi = 0x55_c2e4;
            if cpu.eax as u8 == 0 {
                return menu_map(at, cpu, mem);
            }
            let campaign = mem.u32(local(cpu, -8))?;
            cmp(cpu, campaign, u32::MAX);
            push_memory(cpu, mem, local(cpu, -4))?;
            if campaign == u32::MAX {
                return at.call(cpu, mem, 0x19_c5f0, 4);
            }
            at.call(cpu, mem, 0x19_c1f0, 2)
        }
        step @ (2 | 4 | 6) => {
            logic(cpu, cpu.eax);
            if cpu.eax == 0 {
                return match step {
                    6 => last(at, cpu, mem),
                    _ => menu_map(at, cpu, mem),
                };
            }
            push(cpu, mem, cpu.eax)?;
            let target = if step == 4 { 0x2a_fd70 } else { 0x2a_fd10 };
            at.call(cpu, mem, target, step + 1)
        }
        3 | 5 => found(at, cpu, mem),
        7 => {
            logic(cpu, cpu.eax);
            if cpu.eax == 0 {
                return last(at, cpu, mem);
            }
            at.call(cpu, mem, COPY, 8)
        }
        8 => last(at, cpu, mem),
        _ => done_close(cpu, mem),
    }
}

/// `0x22d62b`: whether the variant has the motion sensor.
pub(super) fn motion_sensor(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            at.call(cpu, mem, VARIANT, 1)
        }
        1 => {
            logic(cpu, cpu.eax);
            cpu.esi = stack(cpu, mem, 0xc)?;
            let mut enabled = false;
            if cpu.eax != 0 {
                cpu.eax = mem.u32(cpu.eax.wrapping_add(0x48))?;
                cpu.eax = shr_one(cpu, cpu.eax);
                logic8(cpu, cpu.eax & 1);
                enabled = cpu.eax & 1 != 0;
                cpu.eax = 0x0200_0181;
            }
            if !enabled {
                cpu.eax = 0x0300_0182;
            }
            at.call(cpu, mem, STRING, 2)
        }
        _ => done(cpu, mem),
    }
}

/// `0x22d655`: whether the variant has teams.
pub(super) fn teams(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            at.call(cpu, mem, VARIANT, 1)
        }
        1 => {
            logic(cpu, cpu.eax);
            cpu.esi = stack(cpu, mem, 0xc)?;
            let mut enabled = false;
            if cpu.eax != 0 {
                let flags = mem.u8(cpu.eax.wrapping_add(0x48))?;
                logic8(cpu, u32::from(flags) & 1);
                enabled = flags & 1 != 0;
                cpu.eax = 0x0700_0183;
            }
            if !enabled {
                cpu.eax = 0x0800_0184;
            }
            at.call(cpu, mem, STRING, 2)
        }
        _ => done(cpu, mem),
    }
}

/// `0x22d67c`.
pub(super) fn weapon_set(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step != 0 {
        return done(cpu, mem);
    }
    push(cpu, mem, cpu.esi)?;
    cpu.esi = stack(cpu, mem, 0xc)?;
    cpu.eax = 0x0600_00b8;
    at.call(cpu, mem, STRING, 1)
}

/// `0x22d68f`: a player's profile name, or the default.
pub(super) fn profile_name(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x1e0);
            cpu.eax = mem.u32(local(cpu, 8))?;
            cpu.eax = sub(cpu, cpu.eax, 0xe40f);
            push(cpu, mem, cpu.esi)?;
            let player = if cpu.eax == 0 {
                Some(0)
            } else {
                match countdown(cpu, 4) {
                    4 => None,
                    index => Some(index),
                }
            };
            match player {
                Some(0) => cpu.ecx = logic(cpu, 0),
                Some(1) => {
                    cpu.ecx = logic(cpu, 0);
                    cpu.ecx = inc(cpu, cpu.ecx);
                }
                Some(index) => {
                    push(cpu, mem, index)?;
                    cpu.ecx = pop(cpu, mem)?;
                }
                None => {
                    cpu.esi = mem.u32(local(cpu, 0xc))?;
                    cpu.eax = 0x54_e5e0;
                    return at.call(cpu, mem, COPY, 3);
                }
            }
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = local(cpu, 8);
            cpu.eax = local(cpu, -0x1e0);
            at.call(cpu, mem, 0x18_fc44, 1)
        }
        1 => {
            cpu.esi = mem.u32(local(cpu, 0xc))?;
            cpu.eax = local(cpu, -0x1d8);
            at.call(cpu, mem, COPY, 2)
        }
        2 => {
            cpu.ebx = pop(cpu, mem)?;
            done_close(cpu, mem)
        }
        _ => done_close(cpu, mem),
    }
}

/// `0x22d6ee`: a player's gamertag.
pub(super) fn gamertag(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x70);
            cpu.eax = mem.u32(local(cpu, 8))?;
            cpu.eax = sub(cpu, cpu.eax, 0xe429);
            let player = if cpu.eax == 0 { 0 } else { countdown(cpu, 3) };
            match player {
                0 => cpu.eax = logic(cpu, 0),
                1 => {
                    cpu.eax = logic(cpu, 0);
                    cpu.eax = inc(cpu, cpu.eax);
                }
                index => {
                    push(cpu, mem, index)?;
                    cpu.eax = pop(cpu, mem)?;
                }
            }
            cpu.edx = local(cpu, -0x70);
            at.call(cpu, mem, 0x18_ff47, 1)
        }
        1 => {
            cpu.ecx = mem.u32(local(cpu, 0xc))?;
            cpu.eax = 0x100;
            cpu.edx = local(cpu, -0x64);
            at.call(cpu, mem, COPY_BOUNDED, 2)
        }
        _ => close(cpu, mem),
    }
}

/// `0x22d730`: the game's countdown as `m:ss`.
pub(super) fn countdown_clock(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            at.call(cpu, mem, 0x19_a902, 1)
        }
        1 => {
            logic8(cpu, cpu.eax);
            if cpu.eax as u8 == 0 {
                cpu.esi = stack(cpu, mem, 0xc)?;
                cpu.eax = 0x45_7718;
                return at.call(cpu, mem, COPY, 4);
            }
            at.call(cpu, mem, 0x19_a8d0, 2)
        }
        2 => {
            cpu.ecx = cpu.eax;
            push(cpu, mem, 0x3c)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.edx = ((cpu.eax as i32) >> 31) as u32;
            let dividend = i64::from(cpu.eax as i32);
            let divisor = i64::from(cpu.esi as i32);
            cpu.eax = (dividend / divisor) as u32;
            cpu.edx = (dividend % divisor) as u32;
            undefined_flags(cpu);
            cpu.esi = stack(cpu, mem, 0xc)?;
            cpu.edx = cpu.eax;
            cpu.edx = imul(cpu, cpu.edx, 0x3c);
            cpu.ecx = sub(cpu, cpu.ecx, cpu.edx);
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, 0x45_7724)?;
            at.call(cpu, mem, PRINT, 3)
        }
        3 => {
            cpu.esp = add(cpu, cpu.esp, 0xc);
            done(cpu, mem)
        }
        _ => done(cpu, mem),
    }
}

/// `pop ecx; pop ecx` after a two argument print.
fn drop_two(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.ecx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    Ok(())
}

/// `0x22d775`: the matchmaking countdown.
pub(super) fn matchmaking_countdown(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            at.call(cpu, mem, 0x05_9590, 1)
        }
        1 => {
            cmp(cpu, cpu.eax, u32::MAX);
            cpu.esi = stack(cpu, mem, 0xc)?;
            if cpu.eax == u32::MAX {
                cpu.eax = 0x45_7704;
                return at.call(cpu, mem, COPY, 3);
            }
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, 0x45_770c)?;
            at.call(cpu, mem, PRINT, 2)
        }
        2 => {
            drop_two(cpu, mem)?;
            done(cpu, mem)
        }
        _ => done(cpu, mem),
    }
}

/// `0x22d7a1`: the new content glyph.
pub(super) fn new_content(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step != 0 {
        drop_two(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        return ret(cpu, mem, 8);
    }
    let flag = mem.u8(0x51_055d)?;
    sub_flags(cpu, flag.into(), 0, 8);
    if flag == 0 {
        cpu.eax = stack(cpu, mem, 8)?;
        clear_word(cpu, mem, cpu.eax)?;
        return ret(cpu, mem, 8);
    }
    output(cpu, mem)?;
    push(cpu, mem, 0xe007)?;
    push(cpu, mem, 0x45_76fc)?;
    at.call(cpu, mem, PRINT, 1)
}

/// `0x22d7ce`: the map load's percentage.
pub(super) fn load_percent(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    fn print(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
        let scale = mem.u32(0x44_5420)?;
        sse(cpu, 0x22_d7e9, MulSs, 0, scale)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = stack(cpu, mem, 0xc)?;
        cpu.eax = truncate(cpu, 0x22_d7f6, low(cpu, 0))?;
        push(cpu, mem, cpu.eax)?;
        push(cpu, mem, DECIMAL)?;
        at.call(cpu, mem, PRINT, 3)
    }
    match at.step {
        0 => {
            cpu.xmm[0] = [0; 16];
            at.call(cpu, mem, 0x14_8d61, 1)
        }
        1 => {
            logic(cpu, cpu.eax);
            if cpu.eax == 0 {
                return print(at, cpu, mem);
            }
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, 0)?;
            cpu.eax = add(cpu, cpu.eax, 8);
            push(cpu, mem, cpu.eax)?;
            cpu.ebx = logic(cpu, 0);
            at.call(cpu, mem, 0x12_2dd0, 2)
        }
        2 => {
            cpu.ebx = pop(cpu, mem)?;
            print(at, cpu, mem)
        }
        _ => {
            drop_two(cpu, mem)?;
            done(cpu, mem)
        }
    }
}

/// `0x22d80b`: who last delayed the countdown.
pub(super) fn delayer(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => at.call(cpu, mem, 0x06_4b00, 1),
        1 => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax == u32::MAX {
                return ret(cpu, mem, 8);
            }
            at.call(cpu, mem, 0x19_aaa5, 2)
        }
        2 => {
            logic(cpu, cpu.eax);
            if cpu.eax == 0 {
                return ret(cpu, mem, 8);
            }
            output(cpu, mem)?;
            at.call(cpu, mem, COPY, 3)
        }
        _ => done(cpu, mem),
    }
}

/// `0x22d82f`: the squad leader's name.
pub(super) fn squad_leader(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    fn copy(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
        cpu.eax = cpu.esi;
        cpu.esi = stack(cpu, mem, 0xc)?;
        at.call(cpu, mem, COPY, 4)
    }
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            at.call(cpu, mem, 0x19_ac53, 1)
        }
        1 => {
            cpu.eax = cpu.eax as i16 as u32;
            cmp(cpu, cpu.eax, u32::MAX);
            cpu.esi = 0x55_c8e4;
            if cpu.eax == u32::MAX {
                return copy(at, cpu, mem);
            }
            at.call(cpu, mem, 0x19_aaa5, 2)
        }
        2 => {
            logic(cpu, cpu.eax);
            if cpu.eax == 0 {
                return copy(at, cpu, mem);
            }
            at.call(cpu, mem, COPY, 3)
        }
        3 => copy(at, cpu, mem),
        _ => done(cpu, mem),
    }
}

/// `0x22d85f`: a Live quality of service figure.
pub(super) fn service_quality(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    /// `0x22d8a3`: prints ESI.
    fn number(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(local(cpu, 0xc))?;
        push(cpu, mem, DECIMAL)?;
        at.call(cpu, mem, PRINT, 2)
    }
    /// `0x22d904`: kilo units as a float.
    fn kilo(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
        let scale = mem.u32(0x45_dfec)?;
        sse(cpu, 0x22_d904, MulSs, 0, scale)?;
        let zero = mem.u32(0x45_dbd8)?;
        let value = u128::from_le_bytes(cpu.xmm[0]);
        let flags = sse_value(cpu, 0x22_d90c, Ucomiss, &[value, zero.into()])? as u32;
        cpu.eflags = cpu.eflags & !STATUS | flags;
        cpu.eflags_defined |= STATUS;
        // `lahf; test ah, 0x44; jnp`: skips exact zeros.
        let ah = (cpu.eflags & 0xd5) as u8 | 2;
        cpu.eax = cpu.eax & !0xff00 | u32::from(ah) << 8;
        logic8(cpu, u32::from(ah) & 0x44);
        save(cpu, mem, 0, local(cpu, 8))?;
        if cpu.eflags & PF == 0 {
            return number(at, cpu, mem);
        }
        let source = local(cpu, 8);
        x87(cpu, mem, 0x22_d91e, &[0xd9, 0x45, 0x08], Some(source))?;
        cpu.esi = mem.u32(local(cpu, 0xc))?;
        push(cpu, mem, cpu.ecx)?;
        push(cpu, mem, cpu.ecx)?;
        x87(cpu, mem, 0x22_d926, &[0xdd, 0x1c, 0x24], Some(cpu.esp))?;
        push(cpu, mem, 0x45_76f0)?;
        at.call(cpu, mem, PRINT, 3)
    }
    fn pick(cpu: &mut CpuAbi, mem: &Guest, offset: i32) -> Result<(), GuestFault> {
        cpu.esi = mem.u32(local(cpu, offset))?;
        Ok(())
    }
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x2c);
            push(cpu, mem, cpu.esi)?;
            for offset in [-0xc, -4, -8] {
                cpu.eax = local(cpu, offset);
                push(cpu, mem, cpu.eax)?;
            }
            cpu.edx = local(cpu, -0x2c);
            cpu.esi = logic(cpu, 0);
            at.call(cpu, mem, 0x06_48b0, 1)
        }
        1 => {
            logic8(cpu, cpu.eax);
            if cpu.eax as u8 == 0 {
                return number(at, cpu, mem);
            }
            cpu.ecx = mem.u32(local(cpu, 8))?;
            cpu.eax = 0xe41b;
            cmp(cpu, cpu.ecx, cpu.eax);
            if (cpu.ecx as i32) > 0xe41b {
                cpu.eax = cpu.ecx;
                cpu.eax = sub(cpu, cpu.eax, 0xe41c);
                let index = if cpu.eax == 0 { 0 } else { countdown(cpu, 3) };
                match index {
                    0 => {
                        let value = mem.u32(local(cpu, -0x1c))?;
                        sse(cpu, 0x22_d8ff, Cvtsi2ss, 0, value)?;
                        return kilo(at, cpu, mem);
                    }
                    1 => pick(cpu, mem, -0xc)?,
                    2 => pick(cpu, mem, -8)?,
                    _ => {
                        cpu.eax = sub(cpu, cpu.eax, 0x14);
                        if cpu.eax == 0 {
                            let value = mem.u32(local(cpu, -4))?;
                            sse(cpu, 0x22_d8e2, Cvtsi2ss, 0, value)?;
                            let scale = mem.u32(0x45_dfec)?;
                            sse(cpu, 0x22_d8e7, MulSs, 0, scale)?;
                            cpu.esi = truncate(cpu, 0x22_d8ef, low(cpu, 0))?;
                        }
                    }
                }
                return number(at, cpu, mem);
            }
            if cpu.ecx == 0xe41b {
                let value = mem.u32(local(cpu, -0x18))?;
                sse(cpu, 0x22_d8c7, Cvtsi2ss, 0, value)?;
                return kilo(at, cpu, mem);
            }
            cpu.eax = cpu.ecx;
            cpu.eax = sub(cpu, cpu.eax, 0xe417);
            let index = if cpu.eax == 0 { 0 } else { countdown(cpu, 4) };
            if let Some(offset) = [-0x2c, -0x28, -0x24, -0x20].get(index as usize) {
                pick(cpu, mem, *offset)?;
            }
            number(at, cpu, mem)
        }
        2 => {
            drop_two(cpu, mem)?;
            done_close(cpu, mem)
        }
        _ => {
            cpu.esp = add(cpu, cpu.esp, 0xc);
            done_close(cpu, mem)
        }
    }
}

/// `0x22d93b`: the active multiplayer protocol's name.
pub(super) fn protocol(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    const LAST: u32 = 0x55_cae8;
    match at.step {
        0 => at.call(cpu, mem, 0x19_989d, 1),
        1 => {
            const IDS: [u32; 7] = [
                0x1000_05be,
                0x1200_05c0,
                0x1000_05c1,
                0x1200_05c3,
                0x0900_05c4,
                0x0b00_05c6,
                0x0e00_05c8,
            ];
            if let Some(&id) = IDS.get(selector(cpu, 7) as usize) {
                cpu.eax = id;
                mem.set_u32(LAST, cpu.eax)?;
            }
            cpu.eax = mem.u32(LAST)?;
            output(cpu, mem)?;
            at.call(cpu, mem, STRING, 2)
        }
        _ => done(cpu, mem),
    }
}

/// `0x22d99e`: the Live driver's gamertag.
pub(super) fn driver_gamertag(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step != 0 {
        return ret(cpu, mem, 8);
    }
    cpu.ecx = stack(cpu, mem, 8)?;
    cpu.eax = 0x100;
    cpu.edx = 0x54_e438;
    at.call(cpu, mem, COPY_BOUNDED, 1)
}

/// `0x22d9b4`: the Live driver's clan.
pub(super) fn driver_clan(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x6a4);
            cpu.eax = local(cpu, -0x6a4);
            // Preserve the call-site word under the local record.
            push(cpu, mem, 0x22_d9c8)?;
            let status = online_menu_get_clan(&mut MenuClan { cpu, mem })?;
            cpu.eax = set_low(cpu.eax, status);
            pop(cpu, mem)?;
            logic8(cpu, cpu.eax);
            if cpu.eax as u8 == 0 {
                return close(cpu, mem);
            }
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(local(cpu, 0xc))?;
            cpu.eax = local(cpu, -0x698);
            at.call(cpu, mem, COPY, 1)
        }
        _ => done_close(cpu, mem),
    }
}

/// Prints the value in EAX as a decimal.
fn decimal(at: At, cpu: &mut CpuAbi, mem: &mut Guest, format: u32, step: usize) -> Outcome {
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, format)?;
    at.call(cpu, mem, PRINT, step)
}

/// After [`decimal`].
fn printed(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    drop_two(cpu, mem)?;
    done(cpu, mem)
}

/// `0x22d9e0`: the HUD's quantity.
pub(super) fn quantity(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step != 0 {
        return printed(cpu, mem);
    }
    cpu.eax = logic(cpu, 0);
    let unit = stack(cpu, mem, 4)?;
    cmp(cpu, unit, 0xe422);
    if unit == 0xe422 {
        cpu.eax = mem.u32(0x51_0c4c)?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x1b0))?;
    }
    output(cpu, mem)?;
    decimal(at, cpu, mem, DECIMAL, 1)
}

/// `0x22da0d`: `??`, or the betraying player's name.
pub(super) fn betrayer(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    fn finish(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
        cpu.edi = pop(cpu, mem)?;
        done(cpu, mem)
    }
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = logic(cpu, u32::MAX);
            let unit = stack(cpu, mem, 0xc)?;
            cmp(cpu, unit, 0xe458);
            if unit == 0xe458 {
                cpu.eax = mem.u32(0x51_0c4c)?;
                cpu.edi = mem.u32(cpu.eax.wrapping_add(0x1b8))?;
            }
            cpu.esi = stack(cpu, mem, 0x10)?;
            push(cpu, mem, 0x45_76e8)?;
            at.call(cpu, mem, PRINT, 1)
        }
        1 => {
            cmp(cpu, cpu.edi, u32::MAX);
            cpu.ecx = pop(cpu, mem)?;
            if cpu.edi == u32::MAX {
                return finish(cpu, mem);
            }
            cpu.esi = mem.u32(0x4e_8c24)?;
            cpu.eax = cpu.edi;
            at.call(cpu, mem, 0x16_bae0, 2)
        }
        2 => {
            logic(cpu, cpu.eax);
            if cpu.eax == 0 {
                return finish(cpu, mem);
            }
            cpu.esi = stack(cpu, mem, 0x10)?;
            cpu.eax = add(cpu, cpu.eax, 0x44);
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, 0x45_3a2c)?;
            at.call(cpu, mem, PRINT, 3)
        }
        _ => {
            drop_two(cpu, mem)?;
            finish(cpu, mem)
        }
    }
}

/// `0x22da65`: the scoreboard's string.
pub(super) fn scoreboard(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step != 0 {
        return ret(cpu, mem, 8);
    }
    cpu.eax = stack(cpu, mem, 8)?;
    cpu.ecx = stack(cpu, mem, 4)?;
    at.call(cpu, mem, 0x13_934d, 1)
}

/// `0x22da75`: the round's time left.
pub(super) fn round_time(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x28);
            cpu.eax = mem.u32(0x4e_6948)?;
            let state = mem.u32(cpu.eax.wrapping_add(8))?;
            cmp(cpu, state, 2);
            if state != 2 {
                return close(cpu, mem);
            }
            cpu.eax = mem.u32(local(cpu, 8))?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, 0x14)?;
            cpu.ecx = pop(cpu, mem)?;
            cpu.edx = local(cpu, -0x28);
            at.call(cpu, mem, 0x15_ea80, 1)
        }
        1 => {
            cpu.esi = mem.u32(local(cpu, 0xc))?;
            cpu.eax = local(cpu, -0x28);
            at.call(cpu, mem, COPY, 2)
        }
        _ => done_close(cpu, mem),
    }
}

/// `0x22daa5`: the target player's gamertag.
pub(super) fn target_gamertag(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x78);
            cpu.eax = local(cpu, -0x78);
            at.call(cpu, mem, 0x14_887e, 1)
        }
        1 => {
            cpu.ecx = cpu.eax;
            at.call(cpu, mem, 0x14_8956, 2)
        }
        2 => {
            cpu.edx = cpu.eax;
            logic(cpu, cpu.edx);
            if cpu.edx == 0 {
                return close(cpu, mem);
            }
            cpu.ecx = mem.u32(local(cpu, 0xc))?;
            cpu.eax = 0x100;
            at.call(cpu, mem, COPY_BOUNDED, 3)
        }
        _ => close(cpu, mem),
    }
}

/// `0x22dad1`: the network game's player count.
pub(super) fn player_count(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    const LAST: u32 = 0x55_cae4;
    /// `0x22db6b`: keeps a count of 1 to 16.
    fn pick(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
        logic(cpu, cpu.eax);
        if cpu.eax as i32 >= 0 {
            cmp(cpu, cpu.eax, 0x10);
            if cpu.eax as i32 > 0x10 {
                push(cpu, mem, 0x10)?;
                cpu.eax = pop(cpu, mem)?;
            }
            logic(cpu, cpu.eax);
            if cpu.eax != 0 {
                mem.set_u32(LAST, cpu.eax)?;
            }
        }
        cpu.eax = mem.u32(LAST)?;
        cpu.esi = mem.u32(local(cpu, 0xc))?;
        cpu.eax = mem.u32(local(cpu, -0x44).wrapping_add(cpu.eax.wrapping_mul(4)))?;
        at.call(cpu, mem, STRING, 5)
    }
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x44);
            push(cpu, mem, cpu.esi)?;
            for index in 0..17u32 {
                let id = if index < 10 {
                    0x0100_030a + index
                } else {
                    0x0200_030a + index
                };
                mem.set_u32(local(cpu, -0x44).wrapping_add(index * 4), id)?;
            }
            at.call(cpu, mem, 0x19_9ef8, 1)
        }
        1 => {
            cpu.esi = cpu.eax;
            at.call(cpu, mem, 0x19_9ebc, 2)
        }
        2 => {
            cmp(cpu, cpu.eax, cpu.esi);
            if cpu.eax as i32 > cpu.esi as i32 {
                return at.call(cpu, mem, 0x19_9ebc, 3);
            }
            at.call(cpu, mem, 0x19_9ef8, 4)
        }
        3 | 4 => pick(at, cpu, mem),
        _ => done_close(cpu, mem),
    }
}

/// `0x22db96` and `0x22dbe0`: the co-op level's name or description.
fn coop_level(at: At, cpu: &mut CpuAbi, mem: &mut Guest, target: u32) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.ecx)?;
            fill(cpu, mem, local(cpu, -8))?;
            fill(cpu, mem, local(cpu, -4))?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(local(cpu, 0xc))?;
            clear_word(cpu, mem, cpu.esi)?;
            for offset in [-4, -8] {
                cpu.eax = local(cpu, offset);
                push(cpu, mem, cpu.eax)?;
            }
            at.call(cpu, mem, 0x19_a84e, 1)
        }
        1 => {
            for offset in [-8, -4] {
                let value = mem.u32(local(cpu, offset))?;
                cmp(cpu, value, u32::MAX);
                if value == u32::MAX {
                    return done_close(cpu, mem);
                }
            }
            push_memory(cpu, mem, local(cpu, -4))?;
            at.call(cpu, mem, 0x19_c1f0, 2)
        }
        2 => {
            logic(cpu, cpu.eax);
            if cpu.eax == 0 {
                return done_close(cpu, mem);
            }
            push(cpu, mem, cpu.eax)?;
            at.call(cpu, mem, target, 3)
        }
        3 => at.call(cpu, mem, COPY, 4),
        _ => done_close(cpu, mem),
    }
}

pub(super) fn coop_name(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    coop_level(at, cpu, mem, 0x2a_fd10)
}

pub(super) fn coop_description(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    coop_level(at, cpu, mem, 0x2a_fd40)
}

/// `0x22dc2a`: the co-op difficulty's name.
pub(super) fn coop_difficulty(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => at.call(cpu, mem, 0x06_4a10, 1),
        1 => {
            cpu.eax = cpu.eax as i16 as u32;
            let id = match selector(cpu, 4) {
                0 => 0x0400_028e,
                2 => 0x0600_028f,
                3 => 0x0900_0290,
                _ => 0x0600_00b8,
            };
            cpu.eax = id;
            output(cpu, mem)?;
            at.call(cpu, mem, STRING, 2)
        }
        _ => done(cpu, mem),
    }
}

/// `0x22dc68`: a storage figure in blocks.
pub(super) fn storage_blocks(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    fn print(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
        output(cpu, mem)?;
        decimal(at, cpu, mem, DECIMAL, 4)
    }
    match at.step {
        0 => {
            cpu.ecx = stack(cpu, mem, 4)?;
            cpu.eax = logic(cpu, 0);
            cpu.ecx = sub(cpu, cpu.ecx, 0xe433);
            if cpu.ecx == 0 {
                cpu.eax = logic(cpu, 0);
                return at.call(cpu, mem, 0x21_6c40, 3);
            }
            cpu.ecx = dec(cpu, cpu.ecx);
            if cpu.ecx == 0 {
                cpu.eax = logic(cpu, 0);
                cpu.eax = inc(cpu, cpu.eax);
                return at.call(cpu, mem, 0x21_6c40, 3);
            }
            cpu.ecx = dec(cpu, cpu.ecx);
            cpu.ecx = dec(cpu, cpu.ecx);
            if cpu.ecx == 0 {
                cpu.eax = 0x04a2_b1e2;
                return print(at, cpu, mem);
            }
            cpu.ecx = sub(cpu, cpu.ecx, 0xe);
            if cpu.ecx == 0 {
                return at.call(cpu, mem, 0x14_8c9d, 2);
            }
            cpu.ecx = dec(cpu, cpu.ecx);
            if cpu.ecx == 0 {
                return at.call(cpu, mem, 0x14_8d0d, 1);
            }
            print(at, cpu, mem)
        }
        1..=3 => print(at, cpu, mem),
        _ => printed(cpu, mem),
    }
}

/// `0x22dcbc`: the glyph of the button bound to an action.
pub(super) fn controller_button(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    /// `0x22de4b`.
    fn finish(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
        done_close(cpu, mem)
    }
    /// `0x22de40`: copies the glyph.
    fn glyph(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
        cpu.esi = mem.u32(local(cpu, 0xc))?;
        cpu.eax = local(cpu, 8);
        at.call(cpu, mem, COPY, 3)
    }
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x21c);
            cpu.ecx = mem.u32(0x4b_9ed8)?;
            at.call(cpu, mem, 0x14_de70, 1)
        }
        1 => {
            cpu.ecx = mem.u32(local(cpu, 8))?;
            cpu.ecx = add(cpu, cpu.ecx, 0xffff_1bba);
            let target = mem.u32(cpu.ecx.wrapping_mul(4).wrapping_add(0x22_de60))?;
            match target {
                0x22_dd20 => {
                    cpu.edx = set_low(cpu.edx, 0xff);
                    logic8(cpu, 0xff);
                }
                0x22_dce0 => {
                    cpu.edx = set_low(cpu.edx, 0);
                    logic8(cpu, 0);
                }
                0x22_dce4..=0x22_dd1c if (target - 0x22_dce0) % 4 == 0 => {
                    cpu.edx = set_low(cpu.edx, ((target - 0x22_dce0) / 4) as u8);
                }
                _ => return Ok(TransferAbi::jump(target)),
            }
            cmp(cpu, cpu.eax, u32::MAX);
            push(cpu, mem, cpu.esi)?;
            if cpu.eax == u32::MAX {
                cpu.esi = mem.u32(local(cpu, 0xc))?;
                push(cpu, mem, 0x45_0b30)?;
                return at.call(cpu, mem, PRINT, 4);
            }
            cpu.ecx = mem.u32(0x4e_8c24)?;
            cpu.eax = logic(cpu, cpu.eax & 0xffff);
            cpu.eax = imul(cpu, cpu.eax, 0x21c);
            let players = mem.u32(cpu.ecx.wrapping_add(0x44))?;
            cpu.eax = add(cpu, cpu.eax, players);
            cpu.esi = mem.u32(cpu.eax.wrapping_add(0x24))?;
            cmp(cpu, cpu.esi, u32::MAX);
            if cpu.esi == u32::MAX {
                return finish(cpu, mem);
            }
            clear_word(cpu, mem, local(cpu, -0x21c))?;
            cpu.esi = imul(cpu, cpu.esi, 0x1c);
            clear_word(cpu, mem, local(cpu, 0xa))?;
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, 7)?;
            cpu.eax = pop(cpu, mem)?;
            cpu.esi = add(cpu, cpu.esi, 0x51_ea18);
            let action = cpu.edx as u8;
            sub_flags(cpu, action.into(), 0xff, 8);
            cpu.ecx = cpu.eax;
            cpu.edi = local(cpu, -0x1c);
            rep_movsd(cpu, mem)?;
            put_word(mem, local(cpu, 8), 0x3f)?;
            cpu.edi = pop(cpu, mem)?;
            // With no action, EAX keeps the table size of 7 and layout 7
            // takes button 6, past the bounds check.
            let mut bounded = true;
            if action == 0xff {
                let layout = mem.u8(local(cpu, -0xd))?;
                sub_flags(cpu, layout.into(), 7, 8);
                if layout == 7 {
                    push(cpu, mem, 6)?;
                    cpu.eax = pop(cpu, mem)?;
                    bounded = false;
                }
            } else {
                cpu.eax = action as i8 as u32;
                let at_action = local(cpu, -0x14).wrapping_add(cpu.eax);
                cpu.eax = mem.u8(at_action)?.into();
            }
            if bounded {
                cmp(cpu, cpu.eax, 0xf);
                if cpu.eax > 0xf {
                    return glyph(at, cpu, mem);
                }
            }
            let target = mem.u32(cpu.eax.wrapping_mul(4).wrapping_add(0x22_dec4))?;
            const BUTTONS: [u32; 14] = [
                0x22_dd9d, 0x22_dda8, 0x22_ddb3, 0x22_ddbe, 0x22_ddc6, 0x22_ddce, 0x22_ddd6,
                0x22_ddde, 0x22_dde6, 0x22_ddee, 0x22_ddf6, 0x22_ddfe, 0x22_de06, 0x22_de0e,
            ];
            if let Some(index) = BUTTONS.iter().position(|&label| label == target) {
                put_word(mem, local(cpu, 8), 0xe100 + index as u16)?;
                return glyph(at, cpu, mem);
            }
            let unit = match target {
                0x22_de16 => 0xe459,
                0x22_de24 => 0xe45a,
                _ => return Ok(TransferAbi::jump(target)),
            };
            cpu.eax = local(cpu, -0x21c);
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, unit)?;
            at.call(cpu, mem, 0x22_e1ed, 2)
        }
        2 => {
            cpu.eax = set_word(cpu.eax, word(mem, local(cpu, -0x21c))?);
            put_word(mem, local(cpu, 8), cpu.eax as u16)?;
            glyph(at, cpu, mem)
        }
        3 => finish(cpu, mem),
        _ => {
            cpu.ecx = pop(cpu, mem)?;
            finish(cpu, mem)
        }
    }
}

/// `0x22df04`: the glyph of the stick a movement is on.
pub(super) fn controller_stick(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    /// `0x22df73`: copies the glyph.
    fn glyph(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
        cpu.esi = mem.u32(local(cpu, 0xc))?;
        cpu.eax = local(cpu, -8);
        at.call(cpu, mem, COPY, 2)
    }
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x24);
            cpu.ecx = mem.u32(0x4b_9ed8)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            at.call(cpu, mem, 0x14_de70, 1)
        }
        1 => {
            cpu.ecx = cpu.eax;
            cpu.eax = logic(cpu, 0);
            cmp(cpu, cpu.ecx, u32::MAX);
            cpu.edi = local(cpu, -8);
            stosd(cpu, mem)?;
            stosd(cpu, mem)?;
            if cpu.ecx == u32::MAX {
                return glyph(at, cpu, mem);
            }
            cpu.eax = mem.u32(0x4e_8c24)?;
            cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
            cpu.ecx = imul(cpu, cpu.ecx, 0x21c);
            let players = mem.u32(cpu.eax.wrapping_add(0x44))?;
            cpu.ecx = add(cpu, cpu.ecx, players);
            cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x24))?;
            cmp(cpu, cpu.esi, u32::MAX);
            if cpu.esi == u32::MAX {
                return glyph(at, cpu, mem);
            }
            cpu.esi = imul(cpu, cpu.esi, 0x1c);
            push(cpu, mem, 7)?;
            cpu.esi = add(cpu, cpu.esi, 0x51_ea18);
            let unit = mem.u32(local(cpu, 8))?;
            cmp(cpu, unit, 0xe456);
            cpu.ecx = pop(cpu, mem)?;
            cpu.edi = local(cpu, -0x24);
            rep_movsd(cpu, mem)?;
            // Which layouts put the movement on the left stick.
            let right = if unit == 0xe456 {
                [false, true, false, true]
            } else {
                let unit = mem.u32(local(cpu, 8))?;
                cmp(cpu, unit, 0xe457);
                if unit != 0xe457 {
                    return glyph(at, cpu, mem);
                }
                [true, false, true, false]
            };
            cpu.eax = signed(mem, local(cpu, -0xc))?;
            let layout = selector(cpu, 4);
            if let Some(&right) = right.get(layout as usize) {
                put_word(mem, local(cpu, -8), if right { 0xe111 } else { 0xe110 })?;
            }
            glyph(at, cpu, mem)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            done_close(cpu, mem)
        }
    }
}

/// `add ebp, 0x70; leave; ret 8`.
fn close_biased(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ebp = add(cpu, cpu.ebp, 0x70);
    close(cpu, mem)
}

/// `push ebp; lea ebp, [esp-0x70]`.
fn biased_frame(cpu: &mut CpuAbi, mem: &mut Guest, size: u32) -> Result<(), GuestFault> {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp.wrapping_sub(0x70);
    reserve(cpu, size);
    Ok(())
}

/// `dec eax; je; dec eax; jne`: whether EAX was one or two.
fn one_or_two(cpu: &mut CpuAbi) -> bool {
    cpu.eax = dec(cpu, cpu.eax);
    if cpu.eax == 0 {
        return true;
    }
    cpu.eax = dec(cpu, cpu.eax);
    cpu.eax == 0
}

/// `mov eax, [first]; or eax, [second]`: whether the pair is set.
fn either(cpu: &mut CpuAbi, mem: &Guest, first: i32, second: i32) -> Result<bool, GuestFault> {
    cpu.eax = mem.u32(local(cpu, first))?;
    let other = mem.u32(local(cpu, second))?;
    cpu.eax = logic(cpu, cpu.eax | other);
    Ok(cpu.eax != 0)
}

/// `0x22dfa9`: the target player's clan.
pub(super) fn target_clan(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            biased_frame(cpu, mem, 0x738)?;
            cpu.eax = local(cpu, -0xc);
            at.call(cpu, mem, 0x14_887e, 1)
        }
        1 => {
            cpu.eax = mem.u32(local(cpu, -0xc))?;
            if !one_or_two(cpu) || !either(cpu, mem, -8, -4)? {
                return close_biased(cpu, mem);
            }
            cpu.eax = local(cpu, -0x24);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = local(cpu, -0x6c8);
            at.call(cpu, mem, 0x14_896e, 2)
        }
        2 => {
            if !either(cpu, mem, -0x6c8, -0x6c4)? {
                return close_biased(cpu, mem);
            }
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(local(cpu, 0x7c))?;
            cpu.eax = local(cpu, -0x6bc);
            at.call(cpu, mem, COPY, 3)
        }
        _ => {
            cpu.esi = pop(cpu, mem)?;
            close_biased(cpu, mem)
        }
    }
}

/// `0x22e001`: the target player's game title.
pub(super) fn target_title(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            biased_frame(cpu, mem, 0x8c)?;
            cpu.eax = local(cpu, -0x14);
            at.call(cpu, mem, 0x14_887e, 1)
        }
        1 => {
            cpu.eax = mem.u32(local(cpu, -0x14))?;
            if !one_or_two(cpu) || !either(cpu, mem, -0x10, -0xc)? {
                return close_biased(cpu, mem);
            }
            push(cpu, mem, 0)?;
            for offset in [0x6d, 0x68, 0x64, 0x6e, 0x6f, -0x10] {
                cpu.eax = local(cpu, offset);
                push(cpu, mem, cpu.eax)?;
            }
            at.call(cpu, mem, 0x1a_33c4, 2)
        }
        2 => {
            let title = mem.u32(local(cpu, 0x68))?;
            cmp(cpu, title, 0);
            if title == 0 {
                return close_biased(cpu, mem);
            }
            push(cpu, mem, cpu.esi)?;
            push_memory(cpu, mem, local(cpu, 0x68))?;
            cpu.eax = local(cpu, -0x1c);
            push(cpu, mem, 0x40)?;
            cpu.esi = pop(cpu, mem)?;
            at.call(cpu, mem, 0x1a_353a, 3)
        }
        3 => {
            cpu.esi = mem.u32(local(cpu, 0x7c))?;
            cpu.eax = local(cpu, -0x1c);
            at.call(cpu, mem, COPY, 4)
        }
        _ => {
            cpu.esi = pop(cpu, mem)?;
            close_biased(cpu, mem)
        }
    }
}

/// The clan level names, by level 0 to 3.
fn level_name(cpu: &mut CpuAbi) -> Option<u32> {
    let index = if cpu.eax == 0 { 0 } else { countdown(cpu, 4) };
    [0x0400_02c6, 0x0600_02c7, 0x0d00_02c8, 0x0900_02c9]
        .get(index as usize)
        .copied()
}

/// `0x22e06c`: the target player's clan level.
pub(super) fn target_clan_level(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x738);
            cpu.eax = local(cpu, -0x94);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = local(cpu, -0x738);
            cpu.edx = logic(cpu, 0);
            at.call(cpu, mem, 0x14_896e, 1)
        }
        1 => {
            if either(cpu, mem, -0x738, -0x734)? && either(cpu, mem, -0x94, -0x90)? {
                cpu.eax = mem.u32(local(cpu, -0x78))?;
                cpu.eax = sub(cpu, cpu.eax, cpu.edx);
                if let Some(name) = level_name(cpu) {
                    cpu.edx = name;
                }
            }
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(local(cpu, 0xc))?;
            cpu.eax = cpu.edx;
            at.call(cpu, mem, STRING, 2)
        }
        _ => done_close(cpu, mem),
    }
}

/// `0x22e0df`: the Live driver's clan level.
pub(super) fn driver_clan_level(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x94);
            cpu.eax = mem.u32(0x46_e7b8)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.ecx = local(cpu, -0x94);
            cpu.edi = logic(cpu, 0);
            at.call(cpu, mem, 0x18_ffc3, 1)
        }
        1 => {
            logic8(cpu, cpu.eax);
            if cpu.eax as u8 != 0 && either(cpu, mem, -0x94, -0x90)? {
                cpu.eax = mem.u32(local(cpu, -0x78))?;
                cpu.eax = sub(cpu, cpu.eax, cpu.edi);
                if let Some(name) = level_name(cpu) {
                    cpu.edi = name;
                }
            }
            cpu.esi = mem.u32(local(cpu, 0xc))?;
            cpu.eax = cpu.edi;
            at.call(cpu, mem, STRING, 2)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            done_close(cpu, mem)
        }
    }
}

/// `0x22e148`: the clock's hour, 12 or 24.
pub(super) fn hour(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step != 0 {
        return printed(cpu, mem);
    }
    let unit = stack(cpu, mem, 4)?;
    cmp(cpu, unit, 0xe43e);
    cpu.eax = mem.u32(0x54_e7d6)?;
    if unit == 0xe43e {
        sub_flags(cpu, cpu.eax & 0xffff, 0xc, 16);
        if cpu.eax as u16 > 0xc {
            cpu.eax = add(cpu, cpu.eax, 0xffff_fff4);
        }
    }
    cpu.eax &= 0xffff;
    output(cpu, mem)?;
    decimal(at, cpu, mem, DECIMAL, 1)
}

/// A clock field printed as a decimal.
fn clock(at: At, cpu: &mut CpuAbi, mem: &mut Guest, field: u32, format: u32) -> Outcome {
    if at.step != 0 {
        return printed(cpu, mem);
    }
    cpu.eax = word(mem, field)?.into();
    output(cpu, mem)?;
    decimal(at, cpu, mem, format, 1)
}

pub(super) fn minute(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    clock(at, cpu, mem, 0x54_e7d8, 0x45_76dc)
}

pub(super) fn day(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    clock(at, cpu, mem, 0x54_e7d4, DECIMAL)
}

pub(super) fn month(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    clock(at, cpu, mem, 0x54_e7d0, DECIMAL)
}

pub(super) fn year(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    clock(at, cpu, mem, 0x54_e7ce, DECIMAL)
}

/// `0x22e1ed`: the animating thumbstick's frame by the UI clock.
pub(super) fn thumbstick(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step != 0 {
        cpu.esi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
        return ret(cpu, mem, 8);
    }
    frame(cpu, mem)?;
    cpu.eax = mem.u32(0x54_d5b8)?;
    cpu.edx = logic(cpu, 0);
    cpu.ecx = 0x1f4;
    cpu.edx = cpu.eax % cpu.ecx;
    cpu.eax /= cpu.ecx;
    undefined_flags(cpu);
    cpu.eax = mem.u32(local(cpu, 8))?;
    cmp(cpu, cpu.edx, 0xa6);
    let glyphs = if cpu.edx < 0xa6 {
        [0xe12c, 0xe12f]
    } else {
        cmp(cpu, cpu.edx, 0x14d);
        if cpu.edx < 0x14d {
            [0xe12d, 0xe130]
        } else {
            [0xe12e, 0xe131]
        }
    };
    cpu.eax = sub(cpu, cpu.eax, 0xe459);
    let glyph = if cpu.eax == 0 {
        glyphs[0]
    } else {
        cpu.eax = dec(cpu, cpu.eax);
        if cpu.eax == 0 { glyphs[1] } else { 0x3f }
    };
    put_word(mem, local(cpu, 8), glyph)?;
    clear_word(cpu, mem, local(cpu, 0xa))?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(local(cpu, 0xc))?;
    cpu.eax = local(cpu, 8);
    at.call(cpu, mem, COPY, 1)
}
