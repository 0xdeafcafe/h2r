//! The placeholder expansion over a UI string, and the helpers around it.

use super::*;

const LENGTH: u32 = 0x32_0870;
const EXPAND: u32 = 0x22_d2ee;
/// 131 placeholders: a code unit, its handler and its name.
const PLACEHOLDERS: u32 = 0x47_0204;
/// 18 named spellings and the code unit each stands for.
const NAMES: u32 = 0x44_a3f0;

/// `0x22d28d`: EDX a wide string of at most `[esp+4]` units; its private use
/// characters become U+25A1.
pub(super) fn strip_private_use(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step != 0 {
        logic8(cpu, cpu.eax);
        if cpu.eax as u8 != 0 {
            put_word(mem, cpu.edx, 0x25a1)?;
        }
        cpu.edx = inc(cpu, cpu.edx);
        cpu.edx = inc(cpu, cpu.edx);
        let count = cpu.esp.wrapping_add(4);
        let left = mem.u32(count)?;
        let left = dec(cpu, left);
        mem.set_u32(count, left)?;
    }
    let left = stack(cpu, mem, 4)?;
    cmp(cpu, left, 0);
    if left as i32 > 0 {
        cpu.ecx = logic(cpu, 0);
        cpu.ecx = set_word(cpu.ecx, word(mem, cpu.edx)?);
        logic16(cpu, cpu.ecx);
        if cpu.ecx as u16 != 0 {
            return at.call(cpu, mem, 0x14_0420, 1);
        }
    }
    ret(cpu, mem, 4)
}

/// `0x22d2b7`: parses the string at `[esp+4]` through a 256 unit copy.
pub(super) fn parse_string(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x200);
            cpu.ecx = mem.u32(local(cpu, 8))?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.esi = 0x100;
            cpu.edi = local(cpu, -0x200);
            at.call(cpu, mem, 0x13_fac0, 1)
        }
        1 => {
            push(cpu, mem, cpu.esi)?;
            cpu.eax = cpu.edi;
            push(cpu, mem, cpu.eax)?;
            at.call(cpu, mem, EXPAND, 2)
        }
        2 => {
            cpu.esi = mem.u32(local(cpu, 8))?;
            cpu.eax = cpu.edi;
            at.call(cpu, mem, 0x08_cc20, 3)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            leave(cpu, mem)?;
            ret(cpu, mem, 4)
        }
    }
}

/// `0x22d315`: at the unit at EBX, finds its placeholder or tries the names.
fn scan(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = word(mem, cpu.ebx)?.into();
    cmp(cpu, cpu.ecx, 0xe000);
    put_word(mem, local(cpu, -0x214), cpu.edi as u16)?;
    mem.set_u32(local(cpu, -0x14), cpu.edi)?;
    if cpu.ecx < 0xe000 {
        return name(at, cpu, mem);
    }
    cmp(cpu, cpu.ecx, 0xf8ff);
    if cpu.ecx > 0xf8ff {
        return name(at, cpu, mem);
    }
    cpu.eax = logic(cpu, 0);
    cpu.edx = logic(cpu, 0);
    loop {
        let unit = mem.u32(cpu.edx.wrapping_add(PLACEHOLDERS))?;
        cmp(cpu, cpu.ecx, unit);
        if cpu.ecx == unit {
            return handle(at, cpu, mem);
        }
        cpu.edx = add(cpu, cpu.edx, 0xc);
        cpu.eax = inc(cpu, cpu.eax);
        cmp(cpu, cpu.edx, 0x624);
        if cpu.edx >= 0x624 {
            return name(at, cpu, mem);
        }
    }
}

/// `0x22d42b`: the placeholder at index EAX.
fn handle(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = cpu.eax.wrapping_add(cpu.eax.wrapping_mul(2));
    cpu.eax = mem.u32(cpu.eax.wrapping_mul(4).wrapping_add(PLACEHOLDERS + 4))?;
    cmp(cpu, cpu.eax, cpu.edi);
    if cpu.eax == cpu.edi {
        return name(at, cpu, mem);
    }
    cpu.edx = local(cpu, -0x214);
    push(cpu, mem, cpu.edx)?;
    push(cpu, mem, cpu.ecx)?;
    put_word(mem, local(cpu, -0x214), cpu.edi as u16)?;
    at.call(cpu, mem, cpu.eax, 7)
}

/// `0x22d34e`: the length of the name at offset EDI.
fn name(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = cpu.edi.wrapping_add(NAMES);
    push_memory(cpu, mem, cpu.esi)?;
    at.call(cpu, mem, LENGTH, 2)
}

/// `0x22d3a2`: the next name, or the replacement's length.
fn next_name(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = add(cpu, cpu.edi, 8);
    cmp(cpu, cpu.edi, 0x90);
    if cpu.edi < 0x90 {
        return name(at, cpu, mem);
    }
    cpu.edi = mem.u32(local(cpu, -0x14))?;
    measure(at, cpu, mem)
}

/// `0x22d3b0`.
fn measure(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = local(cpu, -0x214);
    push(cpu, mem, cpu.eax)?;
    at.call(cpu, mem, LENGTH, 5)
}

/// `0x22d413`: past this unit.
fn advance(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let offset = local(cpu, -4);
    let value = mem.u32(offset)?;
    let value = add(cpu, value, 2);
    mem.set_u32(offset, value)?;
    cpu.ebx = inc(cpu, cpu.ebx);
    cpu.ebx = inc(cpu, cpu.ebx);
    cpu.edi = logic(cpu, 0);
    let unit = word(mem, cpu.ebx)?;
    sub_flags(cpu, unit.into(), 0, 16);
    if unit != 0 {
        return scan(at, cpu, mem);
    }
    cpu.esi = pop(cpu, mem)?;
    finish_expansion(cpu, mem)
}

/// `0x22d425`.
fn finish_expansion(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    ret(cpu, mem, 8)
}

/// `0x22d2ee`: expands the placeholders of the `[esp+4]` string in place,
/// within `[esp+8]` units.
pub(super) fn expand(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x214);
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = mem.u32(local(cpu, 8))?;
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, cpu.ebx)?;
            at.call(cpu, mem, LENGTH, 1)
        }
        1 => {
            cpu.edi = logic(cpu, 0);
            let first = word(mem, cpu.ebx)?;
            sub_flags(cpu, first.into(), 0, 16);
            cpu.ecx = pop(cpu, mem)?;
            mem.set_u32(local(cpu, -0xc), cpu.eax)?;
            if first == 0 {
                return finish_expansion(cpu, mem);
            }
            mem.set_u32(local(cpu, -4), cpu.edi)?;
            push(cpu, mem, cpu.esi)?;
            scan(at, cpu, mem)
        }
        2 => {
            cpu.esi = mem.u32(cpu.esi)?;
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            mem.set_u32(local(cpu, -8), cpu.eax)?;
            at.call(cpu, mem, 0x32_1ce4, 3)
        }
        3 => {
            cpu.esp = add(cpu, cpu.esp, 0x10);
            logic(cpu, cpu.eax);
            if cpu.eax != 0 {
                return next_name(at, cpu, mem);
            }
            cpu.eax = set_word(cpu.eax, word(mem, cpu.edi.wrapping_add(NAMES + 4))?);
            clear_word(cpu, mem, local(cpu, -0xe))?;
            put_word(mem, local(cpu, -0x10), cpu.eax as u16)?;
            push(cpu, mem, 0xff)?;
            for offset in [-0x10, -0x214] {
                cpu.eax = local(cpu, offset);
                push(cpu, mem, cpu.eax)?;
            }
            at.call(cpu, mem, 0x32_07ed, 4)
        }
        4 => {
            cpu.eax = mem.u32(local(cpu, -8))?;
            cpu.esp = add(cpu, cpu.esp, 0xc);
            clear_word(cpu, mem, local(cpu, -0x16))?;
            mem.set_u32(local(cpu, -0x14), cpu.eax)?;
            next_name(at, cpu, mem)
        }
        5 => {
            cpu.edx = mem.u32(local(cpu, -0xc))?;
            cpu.ecx = pop(cpu, mem)?;
            cpu.ecx = cpu.eax;
            cpu.ecx = sub(cpu, cpu.ecx, cpu.edi);
            cpu.ecx = add(cpu, cpu.ecx, cpu.edx);
            let limit = mem.u32(local(cpu, 0xc))?;
            cmp(cpu, cpu.ecx, limit);
            mem.set_u32(local(cpu, -8), cpu.ecx)?;
            if cpu.ecx as i32 >= limit as i32 {
                return advance(at, cpu, mem);
            }
            cpu.esi = cpu.eax.wrapping_add(cpu.eax);
            cpu.eax = mem.u32(local(cpu, -4))?;
            cpu.eax = halve(cpu, cpu.eax);
            cpu.ecx = cpu.edx;
            cpu.ecx = sub(cpu, cpu.ecx, cpu.eax);
            cpu.ecx = double(cpu, cpu.ecx);
            push(cpu, mem, cpu.ecx)?;
            cpu.eax = cpu.ebx.wrapping_add(cpu.edi.wrapping_mul(2));
            push(cpu, mem, cpu.eax)?;
            cpu.eax = cpu.esi.wrapping_add(cpu.ebx);
            push(cpu, mem, cpu.eax)?;
            at.call(cpu, mem, 0x32_0890, 6)
        }
        6 => {
            cpu.ecx = cpu.esi;
            cpu.eax = cpu.ecx;
            cpu.ecx = shr(cpu, cpu.ecx, 2);
            cpu.esi = local(cpu, -0x214);
            cpu.edi = cpu.ebx;
            rep_movsd(cpu, mem)?;
            cpu.ecx = cpu.eax;
            cpu.eax = mem.u32(local(cpu, -8))?;
            cpu.ecx = logic(cpu, cpu.ecx & 3);
            rep_movsb(cpu, mem)?;
            cpu.ecx = mem.u32(local(cpu, 8))?;
            cpu.esp = add(cpu, cpu.esp, 0xc);
            let end = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(2));
            clear_word(cpu, mem, end)?;
            mem.set_u32(local(cpu, -0xc), cpu.eax)?;
            advance(at, cpu, mem)
        }
        _ => {
            cpu.edi = logic(cpu, 0);
            cpu.edi = inc(cpu, cpu.edi);
            measure(at, cpu, mem)
        }
    }
}
