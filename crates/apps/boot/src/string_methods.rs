//! The engine's `unicode` helpers: UTF-16 copies and conversions, the UTF-8
//! codec, and the line-breaking classes of a character.
//!
//! Each body takes the program counter it runs from: the entry, or a
//! continuation after one of its calls.

use crate::callback_abi::{fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:string_method";
pub(crate) const NAME: &str = "String method";

const STRNCPY_WIDE: u32 = 0x32_07ed;
const VSNPRINTF_WIDE: u32 = 0x32_1ef9;
const TICKS: u32 = 0x33_14b0;
const IN_LIST: u32 = 0x13_fcd0;
const EAST_ASIAN: u32 = 0x13_fd90;
const NON_BEGINNING: u32 = 0x13_fde0;
const NON_ENDING: u32 = 0x14_0260;
const ENCODE_UTF8: u32 = 0x14_05a0;

/// The ranges of characters a line may always break after.
const BREAKING_RANGES: u32 = 0x45_36cc;
/// When the escape helper last answered for an unknown escape.
const ESCAPE_TIME: u32 = 0x55_e730;
/// Where the character-class switches go for a member.
const MEMBER: u32 = 0x13_fe3d;
const PUNCTUATION_MEMBER: u32 = 0x14_0293;

type Exit = Result<TransferAbi, GuestFault>;
type Run = fn(&mut CpuAbi, &mut Guest, u32) -> Exit;

struct Site {
    entry: u32,
    len: u32,
    /// FNV-1a of the retail body, without its jump tables.
    hash: u64,
    run: Run,
    targets: &'static [u32],
    resumes: &'static [u32],
}

const fn site(entry: u32, len: u32, hash: u64, run: Run) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        targets: &[],
        resumes: &[],
    }
}

impl Site {
    const fn calling(mut self, targets: &'static [u32], resumes: &'static [u32]) -> Self {
        self.targets = targets;
        self.resumes = resumes;
        self
    }
}

// In address order.
static SITES: [Site; 17] = [
    site(0x13_fa70, 67, 0x80fe_d27a_b689_cfb2, append),
    site(0x13_fac0, 22, 0xecb6_55a3_a5e7_fc88, copy).calling(&[STRNCPY_WIDE], &[0x13_facb]),
    site(0x13_fae0, 97, 0xd8f1_888a_78bf_1ec9, upper_case),
    site(0x13_fb50, 25, 0xe734_450c_e20e_3600, format).calling(&[VSNPRINTF_WIDE], &[0x13_fb65]),
    site(0x13_fb70, 31, 0x0fec_98b3_78a0_1251, format_terminated)
        .calling(&[VSNPRINTF_WIDE], &[0x13_fb84]),
    site(0x13_fb90, 49, 0x3b27_e08d_4fa6_1a09, narrow),
    site(0x13_fbd0, 190, 0x0d3c_9b67_1453_8a14, escape).calling(&[TICKS], &[0x13_fc5a]),
    site(0x13_fc90, 56, 0x6720_247d_2327_e5e3, widen),
    site(0x13_fcd0, 79, 0x7132_6cd3_875e_ec23, in_list),
    site(0x13_fd20, 103, 0x4b0c_37a6_3727_c989, can_line_break).calling(
        &[NON_BEGINNING, NON_ENDING, IN_LIST, EAST_ASIAN],
        &[0x13_fd37, 0x13_fd3f, 0x13_fd53, 0x13_fd5d, 0x13_fd67],
    ),
    site(0x13_fd90, 70, 0x170b_2ca7_0ed0_9e03, is_east_asian),
    site(0x13_fde0, 479, 0xe7da_f6fa_603f_8e9f, is_non_beginning),
    site(0x14_0260, 201, 0xce6c_7ad6_39c5_a85a, is_non_ending),
    site(0x14_0420, 19, 0xd565_5aee_0b90_4cba, is_private_use),
    site(0x14_0440, 345, 0xfeda_5690_ef2c_3bf1, utf8_to_wide),
    site(0x14_05a0, 163, 0x11aa_7684_bcfc_fa79, encode_utf8),
    site(0x14_0650, 94, 0x2cee_6dd3_404c_d5db, wide_to_utf8).calling(&[ENCODE_UTF8], &[0x14_0675]),
];

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

fn test(cpu: &mut CpuAbi, v: u32) {
    logic_flags(cpu, v);
}

fn test8(cpu: &mut CpuAbi, v: u32) {
    logic_flags(cpu, v as u8 as i8 as u32);
}

fn test16(cpu: &mut CpuAbi, v: u32) {
    logic_flags(cpu, v as u16 as i16 as u32);
}

/// `xor r,r`.
fn zero(cpu: &mut CpuAbi) -> u32 {
    logic_flags(cpu, 0);
    0
}

fn and(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(cpu, a & b);
    a & b
}

fn or(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(cpu, a | b);
    a | b
}

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

fn cmp8(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a & 0xff, b & 0xff, 8);
}

fn cmp16(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a & 0xffff, b & 0xffff, 16);
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn sub(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    cmp(cpu, a, b);
    a.wrapping_sub(b)
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    inc_flags(cpu, a);
    a.wrapping_add(1)
}

/// `dec`: CF stays.
fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    let (carry, known) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    cmp(cpu, a, 1);
    cpu.eflags = cpu.eflags & !1 | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | known;
    a.wrapping_sub(1)
}

fn low(reg: &mut u32, byte: u8) {
    *reg = *reg & !0xff | u32::from(byte);
}

fn low16(reg: &mut u32, half: u16) {
    *reg = *reg & !0xffff | u32::from(half);
}

fn append(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    let first = mem.u16(cpu.eax)?;
    cmp16(cpu, first.into(), 0);
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.esi = cpu.ecx;
    cpu.edi = cpu.edx;
    cpu.ecx = cpu.eax;
    if first != 0 {
        loop {
            cpu.ecx = add(cpu, cpu.ecx, 2);
            cpu.esi = dec(cpu, cpu.esi);
            let unit = mem.u16(cpu.ecx)?;
            cmp16(cpu, unit.into(), 0);
            if unit == 0 {
                break;
            }
        }
    }
    low16(&mut cpu.edx, mem.u16(cpu.edi)?);
    test16(cpu, cpu.edx);
    while cpu.edx as u16 != 0 {
        cmp(cpu, cpu.esi, 1);
        if cpu.esi as i32 <= 1 {
            break;
        }
        mem.set_u16(cpu.ecx, cpu.edx as u16)?;
        cpu.edi = add(cpu, cpu.edi, 2);
        cpu.edx = zero(cpu);
        low16(&mut cpu.edx, mem.u16(cpu.edi)?);
        cpu.ecx = add(cpu, cpu.ecx, 2);
        cpu.esi = dec(cpu, cpu.esi);
        test16(cpu, cpu.edx);
    }
    cpu.edi = pop(cpu, mem)?;
    mem.set_u16(cpu.ecx, 0)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `mov word ptr [edi+esi*2-2],0; ret`.
fn terminate(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let last = at(cpu.edi, cpu.esi.wrapping_mul(2).wrapping_sub(2));
    mem.set_u16(last, 0)?;
    mem.ret(cpu, 0)
}

/// Copy at most `esi` units from `ecx` to `edi`, always terminated.
fn copy(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x13_fac0 {
        cpu.eax = cpu.esi.wrapping_sub(1);
        for word in [cpu.eax, cpu.ecx, cpu.edi] {
            push(cpu, mem, word)?;
        }
        return mem.call(cpu, STRNCPY_WIDE, 0x13_facb);
    }
    cpu.esp = add(cpu, cpu.esp, 0xc);
    terminate(cpu, mem)
}

fn upper_case(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    let first = mem.u16(cpu.eax)?;
    cmp16(cpu, first.into(), 0);
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.ecx;
    cpu.esi = cpu.eax;
    if first != 0 {
        loop {
            test(cpu, cpu.edi);
            if (cpu.edi as i32) < 0 {
                break;
            }
            cpu.ecx = zero(cpu);
            low16(&mut cpu.ecx, mem.u16(cpu.esi)?);
            let unit = cpu.ecx;
            cmp16(cpu, unit, 0x61);
            let lower = unit >= 0x61 && {
                cmp16(cpu, unit, 0x7a);
                unit <= 0x7a
            };
            if lower {
                cpu.ecx = add(cpu, cpu.ecx, 0xffe0);
            } else {
                cmp16(cpu, unit, 0x7f);
                if unit > 0x7f {
                    cpu.ecx = unit;
                    cpu.edx = sub(cpu, unit, 0xe9);
                    if cpu.edx == 0 {
                        cpu.ecx = 0xc9;
                    } else {
                        cpu.edx = sub(cpu, cpu.edx, 0xa);
                        if cpu.edx == 0 {
                            cpu.ecx = 0xd3;
                        }
                    }
                }
            }
            mem.set_u16(cpu.esi, cpu.ecx as u16)?;
            cpu.esi = add(cpu, cpu.esi, 2);
            cpu.edi = dec(cpu, cpu.edi);
            let next = mem.u16(cpu.esi)?;
            cmp16(cpu, next.into(), 0);
            if next == 0 {
                break;
            }
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn format(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x13_fb50 {
        cpu.ecx = mem.u32(at(cpu.esp, 8))?;
        cpu.eax = at(cpu.esp, 0xc);
        push(cpu, mem, cpu.eax)?;
        cpu.eax = mem.u32(at(cpu.esp, 8))?;
        for word in [cpu.ecx, cpu.edx, cpu.eax] {
            push(cpu, mem, word)?;
        }
        return mem.call(cpu, VSNPRINTF_WIDE, 0x13_fb65);
    }
    cpu.esp = add(cpu, cpu.esp, 0x10);
    mem.ret(cpu, 0)
}

fn format_terminated(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x13_fb70 {
        cpu.ecx = mem.u32(at(cpu.esp, 4))?;
        cpu.eax = at(cpu.esp, 8);
        push(cpu, mem, cpu.eax)?;
        push(cpu, mem, cpu.ecx)?;
        cpu.edx = cpu.esi.wrapping_sub(1);
        push(cpu, mem, cpu.edx)?;
        push(cpu, mem, cpu.edi)?;
        return mem.call(cpu, VSNPRINTF_WIDE, 0x13_fb84);
    }
    cpu.esp = add(cpu, cpu.esp, 0x10);
    terminate(cpu, mem)
}

/// At most `edx` characters from `eax` to ASCII at `ecx`, `?` for the rest.
fn narrow(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    test(cpu, cpu.edx);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.eax;
    if cpu.edx as i32 > 0 {
        loop {
            cmp(cpu, cpu.edx, 1);
            low16(&mut cpu.eax, mem.u16(cpu.esi)?);
            if cpu.edx == 1 {
                mem.set_u8(cpu.ecx, 0)?;
            } else {
                cmp16(cpu, cpu.eax, 0x7f);
                let byte = if cpu.eax as u16 > 0x7f {
                    b'?'
                } else {
                    cpu.eax as u8
                };
                mem.set_u8(cpu.ecx, byte)?;
            }
            cpu.esi = add(cpu, cpu.esi, 2);
            cpu.ecx = inc(cpu, cpu.ecx);
            cpu.edx = dec(cpu, cpu.edx);
            test16(cpu, cpu.eax);
            if cpu.eax as u16 == 0 {
                break;
            }
            test(cpu, cpu.edx);
            if cpu.edx as i32 <= 0 {
                break;
            }
        }
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// At most `eax` characters from `edx` to UTF-16 at `ecx`.
fn widen(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    test(cpu, cpu.eax);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.edx;
    if cpu.eax as i32 > 0 {
        loop {
            cmp(cpu, cpu.eax, 1);
            low(&mut cpu.edx, mem.u8(cpu.esi)?);
            if cpu.eax == 1 {
                mem.set_u16(cpu.ecx, 0)?;
            } else {
                cmp8(cpu, cpu.edx, 0x7f);
                if cpu.edx as u8 > 0x7f {
                    mem.set_u16(cpu.ecx, 0x25a1)?;
                } else {
                    let wide = cpu.edx as u8 as i8 as u16;
                    low16(&mut cpu.edx, wide);
                    mem.set_u16(cpu.ecx, cpu.edx as u16)?;
                }
            }
            let byte = mem.u8(cpu.esi)?;
            cmp8(cpu, byte.into(), 0);
            if byte == 0 {
                break;
            }
            cpu.ecx = add(cpu, cpu.ecx, 2);
            cpu.esi = inc(cpu, cpu.esi);
            cpu.eax = dec(cpu, cpu.eax);
            test(cpu, cpu.eax);
            if cpu.eax as i32 <= 0 {
                break;
            }
        }
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `pop esi; pop ebx; add esp,38h; ret`.
fn escaped(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x38);
    mem.ret(cpu, 0)
}

/// The character the escape `\dx` stands for, `[edi]` whether it is one.
fn escape(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x13_fc5a {
        let last = mem.u32(ESCAPE_TIME)?;
        cmp(cpu, cpu.eax, last);
        mem.set_u8(cpu.edi, cpu.ebx as u8)?;
        if cpu.eax > last {
            cpu.eax = add(cpu, cpu.eax, 0xea60);
            mem.set_u32(ESCAPE_TIME, cpu.eax)?;
        }
        cpu.eax = cpu.esi;
        return escaped(cpu, mem);
    }
    cpu.esp = sub(cpu, cpu.esp, 0x38);
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = zero(cpu);
    cpu.eax = 0x7c;
    push(cpu, mem, cpu.esi)?;
    mem.set_u16(at(cpu.esp, 8), cpu.eax as u16)?;
    mem.set_u32(at(cpu.esp, 0xc), cpu.eax)?;
    // The escape letters and what each stands for.
    for (slot, letter, value) in [
        (0x10, 0x6c, 0xe405),
        (0x18, 0x72, 0xe406),
        (0x20, 0x63, 0xe407),
        (0x28, 0x6e, 0xd),
        (0x30, 0x74, 9),
    ] {
        mem.set_u16(at(cpu.esp, slot), letter)?;
        mem.set_u32(at(cpu.esp, slot + 4), value)?;
    }
    mem.set_u16(at(cpu.esp, 0x38), cpu.ebx as u16)?;
    mem.set_u32(at(cpu.esp, 0x3c), cpu.ebx)?;
    cpu.esi = cpu.eax;
    cpu.ecx = zero(cpu);
    loop {
        cmp16(cpu, cpu.edx, cpu.eax);
        if cpu.edx as u16 == cpu.eax as u16 {
            let slot = at(cpu.esp, cpu.ecx.wrapping_mul(8));
            cpu.eax = mem.u32(at(slot, 0xc))?;
            low(&mut cpu.edx, 1);
            cpu.esi = pop(cpu, mem)?;
            mem.set_u8(cpu.edi, cpu.edx as u8)?;
            cpu.ebx = pop(cpu, mem)?;
            cpu.esp = add(cpu, cpu.esp, 0x38);
            return mem.ret(cpu, 0);
        }
        let slot = at(cpu.esp, cpu.ecx.wrapping_mul(8));
        low16(&mut cpu.eax, mem.u16(at(slot, 0x10))?);
        cpu.ecx = inc(cpu, cpu.ecx);
        cmp16(cpu, cpu.eax, cpu.ebx);
        if cpu.eax as u16 == cpu.ebx as u16 {
            break;
        }
    }
    cmp16(cpu, cpu.edx, cpu.ebx);
    if cpu.edx as u16 != cpu.ebx as u16 {
        return mem.call(cpu, TICKS, 0x13_fc5a);
    }
    mem.set_u8(cpu.edi, cpu.ebx as u8)?;
    cpu.eax = cpu.esi;
    escaped(cpu, mem)
}

/// Whether `[esp+4]` is in one of the `ecx` sorted ranges at `[esp+8]`.
fn in_list(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(at(cpu.esp, 0x10))?;
    push(cpu, mem, cpu.esi)?;
    let flag = zero(cpu);
    low(&mut cpu.ebx, flag as u8);
    cpu.esi = zero(cpu);
    cpu.ecx = dec(cpu, cpu.ecx);
    let mut found = false;
    if cpu.ecx as i32 >= 0 {
        push(cpu, mem, cpu.edi)?;
        cpu.edi = mem.u32(at(cpu.esp, 0x14))?;
        loop {
            cpu.eax = at(cpu.ecx, cpu.esi);
            cpu.edx = (cpu.eax as i32 >> 31) as u32;
            cpu.eax = (cpu.eax.wrapping_sub(cpu.edx) as i32 >> 1) as u32;
            let range = at(cpu.ebp, cpu.eax.wrapping_mul(4));
            let first = mem.u16(range)?;
            cmp16(cpu, cpu.edi, first.into());
            if (cpu.edi as u16) < first {
                cpu.ecx = cpu.eax.wrapping_sub(1);
            } else {
                let last = mem.u16(at(range, 2))?;
                cmp16(cpu, cpu.edi, last.into());
                if cpu.edi as u16 <= last {
                    found = true;
                    break;
                }
                cpu.esi = at(cpu.eax, 1);
            }
            cmp(cpu, cpu.esi, cpu.ecx);
            if cpu.esi as i32 > cpu.ecx as i32 {
                break;
            }
        }
        cpu.edi = pop(cpu, mem)?;
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    let answer = if found { 1 } else { cpu.ebx as u8 };
    low(&mut cpu.eax, answer);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn break_refused(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    let answer = zero(cpu);
    low(&mut cpu.eax, answer as u8);
    cpu.ebx = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// A break between a listed or East Asian pair, unless the first may not
/// begin a line or the second may not end one.
fn break_allowed(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    test8(cpu, cpu.ebx);
    if cpu.ebx as u8 != 0 {
        return break_refused(cpu, mem);
    }
    low(&mut cpu.eax, mem.u8(at(cpu.esp, 0x10))?);
    test8(cpu, cpu.eax);
    if cpu.eax as u8 != 0 {
        return break_refused(cpu, mem);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    low(&mut cpu.eax, 1);
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn can_line_break(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x13_fd20 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(at(cpu.esp, 8))?;
            let answer = zero(cpu);
            low(&mut cpu.eax, answer as u8);
            test(cpu, cpu.esi);
            if cpu.esi == 0 {
                cpu.esi = pop(cpu, mem)?;
                return mem.ret(cpu, 8);
            }
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(at(cpu.esp, 0x14))?;
            push(cpu, mem, cpu.edi)?;
            mem.call(cpu, NON_BEGINNING, 0x13_fd37)
        }
        0x13_fd37 => {
            push(cpu, mem, cpu.esi)?;
            low(&mut cpu.ebx, cpu.eax as u8);
            mem.call(cpu, NON_ENDING, 0x13_fd3f)
        }
        0x13_fd3f => {
            push(cpu, mem, BREAKING_RANGES)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ecx = 0xc;
            mem.set_u8(at(cpu.esp, 0x18), cpu.eax as u8)?;
            mem.call(cpu, IN_LIST, 0x13_fd53)
        }
        0x13_fd53 => {
            test8(cpu, cpu.eax);
            if cpu.eax as u8 != 0 {
                return break_allowed(cpu, mem);
            }
            push(cpu, mem, cpu.esi)?;
            mem.call(cpu, EAST_ASIAN, 0x13_fd5d)
        }
        0x13_fd5d => {
            test8(cpu, cpu.eax);
            if cpu.eax as u8 != 0 {
                return break_allowed(cpu, mem);
            }
            push(cpu, mem, cpu.edi)?;
            mem.call(cpu, EAST_ASIAN, 0x13_fd67)
        }
        _ => {
            test8(cpu, cpu.eax);
            if cpu.eax as u8 != 0 {
                return break_allowed(cpu, mem);
            }
            break_refused(cpu, mem)
        }
    }
}

/// `mov al,1; ret 4`.
fn member(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    low(&mut cpu.eax, 1);
    mem.ret(cpu, 4)
}

fn is_east_asian(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.eax = mem.u32(at(cpu.esp, 4))?;
    // Hangul Jamo, CJK through Hangul, and compatibility ideographs.
    for (first, last) in [(0x1100, 0x11ff), (0x3000, 0xd7af), (0xf900, 0xfaff)] {
        cmp(cpu, cpu.eax, first);
        if cpu.eax as i32 >= first as i32 {
            cmp(cpu, cpu.eax, last);
            if cpu.eax as i32 <= last as i32 {
                return member(cpu, mem);
            }
        }
    }
    // The half- and full-width forms.
    cmp(cpu, cpu.eax, 0xff00);
    if cpu.eax as i32 >= 0xff00 {
        cmp(cpu, cpu.eax, 0xffdc);
        if cpu.eax as i32 <= 0xffdc {
            return member(cpu, mem);
        }
    }
    let answer = zero(cpu);
    low(&mut cpu.eax, answer as u8);
    mem.ret(cpu, 4)
}

/// The index byte of `ecx` in `bytes`: whether its jump table entry is
/// `label`.
fn switch(
    cpu: &mut CpuAbi,
    mem: &Guest,
    bytes: u32,
    table: u32,
    label: u32,
    into_edx: bool,
) -> Result<bool, GuestFault> {
    let index = u32::from(mem.u8(at(cpu.ecx, bytes))?);
    if into_edx {
        cpu.edx = index;
    } else {
        cpu.ecx = index;
    }
    Ok(mem.u32(at(table, index * 4))? == label)
}

/// `cmp ecx,value`, answering how they order.
fn against(cpu: &mut CpuAbi, value: u32) -> std::cmp::Ordering {
    cmp(cpu, cpu.ecx, value);
    cpu.ecx.cmp(&value)
}

/// `sub ecx,value` for each, until one leaves nothing.
fn one_of(cpu: &mut CpuAbi, steps: &[u32]) -> bool {
    steps.iter().any(|&step| {
        cpu.ecx = sub(cpu, cpu.ecx, step);
        cpu.ecx == 0
    })
}

/// The characters that may not begin a line.
fn non_beginning(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    use std::cmp::Ordering::{Equal, Greater, Less};
    Ok(match against(cpu, 0x3085) {
        Equal => true,
        Less => match against(cpu, 0x2033) {
            Greater => match against(cpu, 0x301e) {
                Equal => true,
                Less => match against(cpu, 0x300d) {
                    Equal => true,
                    Greater => one_of(cpu, &[0x300f, 2, 4]),
                    Less => match against(cpu, 0x3009) {
                        Equal => true,
                        Greater => against(cpu, 0x300b) == Equal,
                        Less => {
                            against(cpu, 0x2103) == Equal
                                || against(cpu, 0x3000) == Greater
                                    && against(cpu, 0x3002) != Greater
                        }
                    },
                },
                Greater => {
                    cpu.ecx = add(cpu, cpu.ecx, 0xffff_cfbf);
                    against(cpu, 0x42) != Greater
                        && switch(cpu, mem, 0x14_0024, 0x14_001c, MEMBER, false)?
                }
            },
            _ if against(cpu, 0x2032) != Less => true,
            _ => match against(cpu, 0x7d) {
                Equal => true,
                Less => {
                    cpu.ecx = add(cpu, cpu.ecx, 0xffff_ffdf);
                    against(cpu, 0x3c) != Greater
                        && switch(cpu, mem, 0x13_ffc8, 0x13_ffc0, MEMBER, false)?
                }
                Greater => match against(cpu, 0x2019) {
                    Equal => true,
                    Greater => {
                        cpu.ecx = add(cpu, cpu.ecx, 0xffff_dfe3);
                        against(cpu, 0xa) != Greater
                            && switch(cpu, mem, 0x14_0010, 0x14_0008, MEMBER, true)?
                    }
                    Less => match against(cpu, 0xb7) {
                        Equal => true,
                        Less => against(cpu, 0xb0) == Equal,
                        Greater => against(cpu, 0x2013) != Less && against(cpu, 0x2014) != Greater,
                    },
                },
            },
        },
        Greater => match against(cpu, 0xfe5a) {
            Equal => true,
            Less => match against(cpu, 0x30e3) {
                Equal => true,
                Less => {
                    cpu.ecx = add(cpu, cpu.ecx, 0xffff_cf79);
                    against(cpu, 0x3c) != Greater
                        && switch(cpu, mem, 0x14_0070, 0x14_0068, MEMBER, true)?
                }
                Greater => match against(cpu, 0x30fc) {
                    Equal => true,
                    Less => one_of(cpu, &[0x30e5, 2, 7]),
                    Greater => {
                        cpu.ecx = add(cpu, cpu.ecx, 0xffff_01d0);
                        against(cpu, 0x27) != Greater
                            && switch(cpu, mem, 0x14_00b8, 0x14_00b0, MEMBER, false)?
                    }
                },
            },
            Greater => match against(cpu, 0xff1f) {
                Equal => true,
                Less => {
                    cpu.ecx = add(cpu, cpu.ecx, 0xffff_01a4);
                    against(cpu, 0xbf) != Greater
                        && switch(cpu, mem, 0x14_00e8, 0x14_00e0, MEMBER, true)?
                }
                Greater => {
                    cpu.ecx = add(cpu, cpu.ecx, 0xffff_00c3);
                    against(cpu, 0xa3) != Greater
                        && switch(cpu, mem, 0x14_01b0, 0x14_01a8, MEMBER, false)?
                }
            },
        },
    })
}

/// The characters that may not end a line.
fn non_ending(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    use std::cmp::Ordering::{Equal, Greater, Less};
    Ok(match against(cpu, 0x3010) {
        Equal => true,
        Less => match against(cpu, 0x201c) {
            Equal => true,
            Less => match against(cpu, 0x5c) {
                Greater => against(cpu, 0x7b) == Equal || against(cpu, 0x2018) == Equal,
                _ => against(cpu, 0x5b) != Less || one_of(cpu, &[0x22, 2, 4]),
            },
            Greater => match against(cpu, 0x300a) {
                Equal => true,
                Less => against(cpu, 0x2035) == Equal || against(cpu, 0x3008) == Equal,
                Greater => one_of(cpu, &[0x300c, 2]),
            },
        },
        Greater => match against(cpu, 0xff04) {
            Equal => true,
            Less => match against(cpu, 0xfe59) {
                Equal => true,
                Less => one_of(cpu, &[0x3014, 9]),
                Greater => one_of(cpu, &[0xfe5b, 2]),
            },
            Greater => {
                cpu.ecx = add(cpu, cpu.ecx, 0xffff_00f8);
                against(cpu, 0xde) != Greater
                    && switch(cpu, mem, 0x14_0334, 0x14_032c, PUNCTUATION_MEMBER, false)?
            }
        },
    })
}

/// `ecx` the argument and `al` clear, as both class tests begin.
fn class_argument(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.ecx = mem.u32(at(cpu.esp, 4))?;
    let answer = zero(cpu);
    low(&mut cpu.eax, answer as u8);
    Ok(())
}

fn class_answer(cpu: &mut CpuAbi, mem: &mut Guest, is: bool) -> Exit {
    if is {
        low(&mut cpu.eax, 1);
    }
    mem.ret(cpu, 4)
}

fn is_non_beginning(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    class_argument(cpu, mem)?;
    let is = non_beginning(cpu, mem)?;
    class_answer(cpu, mem, is)
}

fn is_non_ending(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    class_argument(cpu, mem)?;
    let is = non_ending(cpu, mem)?;
    class_answer(cpu, mem, is)
}

fn is_private_use(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    let answer = zero(cpu);
    low(&mut cpu.eax, answer as u8);
    cmp16(cpu, cpu.ecx, 0xe000);
    if cpu.ecx as u16 >= 0xe000 {
        cmp16(cpu, cpu.ecx, 0xf8ff);
        if cpu.ecx as u16 <= 0xf8ff {
            low(&mut cpu.eax, 1);
        }
    }
    mem.ret(cpu, 0)
}

/// The sequence at `edi` led by `eax`: its bits in `ecx`, its length in
/// `esi`, `bl` whether it is well formed.
fn decode_sequence(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    test8(cpu, cpu.eax);
    low(&mut cpu.ebx, 1);
    if (cpu.eax as u8 as i8) >= 0 {
        cpu.ecx = cpu.eax;
        cpu.esi = 1;
    } else {
        let mut lead = None;
        for (mask, bits, value, length) in [
            (0xe0, 0xc0, 0xffff_ff1f, 2),
            (0xf0, 0xe0, 0xffff_ff0f, 3),
            (0xf8, 0xf0, 0xffff_ff07, 4),
        ] {
            cpu.edx = and(cpu, cpu.eax, mask);
            cmp8(cpu, cpu.edx, bits);
            if cpu.edx as u8 as u32 == bits {
                lead = Some((value, length));
                break;
            }
        }
        let Some((value, length)) = lead else {
            let answer = zero(cpu);
            low(&mut cpu.ebx, answer as u8);
            return Ok(());
        };
        cpu.eax = and(cpu, cpu.eax, value);
        cpu.ecx = cpu.eax;
        cpu.esi = length;
    }
    cpu.edx = 1;
    loop {
        cmp(cpu, cpu.edx, cpu.esi);
        if cpu.edx as i32 >= cpu.esi as i32 {
            break;
        }
        cpu.eax = mem.u8(at(cpu.edi, cpu.edx))?.into();
        cpu.ebp = and(cpu, cpu.eax, 0xffff_ff3f);
        cpu.ecx <<= 6;
        let top = cpu.eax as u8 & 0xc0;
        low(&mut cpu.eax, top);
        test8(cpu, top.into());
        cpu.ecx = or(cpu, cpu.ecx, cpu.ebp);
        cmp8(cpu, cpu.eax, 0x80);
        if top != 0x80 {
            let answer = zero(cpu);
            low(&mut cpu.ebx, answer as u8);
        }
        cpu.ebp = mem.u32(at(cpu.esp, 0x14))?;
        cpu.edx = inc(cpu, cpu.edx);
        test8(cpu, cpu.ebx);
        if cpu.ebx as u8 == 0 {
            return Ok(());
        }
    }
    // `test bl,bl`, after the loop's compare.
    test8(cpu, cpu.ebx);
    Ok(())
}

/// UTF-8 at `[esp+4]` to UTF-16 at `[esp+8]`, of `[esp+0xc]` units. A
/// malformed byte is skipped.
fn utf8_to_wide(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.esp = sub(cpu, cpu.esp, 8);
    cpu.eax = mem.u32(at(cpu.esp, 0xc))?;
    low(&mut cpu.ecx, mem.u8(cpu.eax)?);
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = zero(cpu);
    test8(cpu, cpu.ecx);
    mem.set_u32(at(cpu.esp, 4), cpu.ebp)?;
    mem.set_u32(at(cpu.esp, 8), cpu.ebp)?;
    if cpu.ecx as u8 != 0 {
        cpu.ecx = mem.u32(at(cpu.esp, 0x14))?;
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        loop {
            cpu.eax = mem.u32(at(cpu.esp, 0x1c))?;
            cpu.edx = mem.u32(at(cpu.esp, 0x10))?;
            cpu.edi = at(cpu.edx, cpu.eax);
            cpu.eax = mem.u8(cpu.edi)?.into();
            decode_sequence(cpu, mem)?;
            cpu.eax = mem.u32(at(cpu.esp, 0x10))?;
            if cpu.ebx as u8 == 0 {
                cpu.eax = inc(cpu, cpu.eax);
            } else {
                cpu.eax = add(cpu, cpu.eax, cpu.esi);
            }
            test8(cpu, cpu.ebx);
            mem.set_u32(at(cpu.esp, 0x10), cpu.eax)?;
            if cpu.ebx as u8 != 0 {
                let capacity = mem.u32(at(cpu.esp, 0x24))?;
                cmp(cpu, cpu.ebp, capacity);
                if (cpu.ebp as i32) < capacity as i32 {
                    cmp(cpu, cpu.ecx, u32::MAX);
                    cpu.eax = mem.u32(at(cpu.esp, 0x20))?;
                    mem.set_u16(at(cpu.eax, cpu.ebp.wrapping_mul(2)), cpu.ecx as u16)?;
                    cpu.ebp = inc(cpu, cpu.ebp);
                    mem.set_u32(at(cpu.esp, 0x14), cpu.ebp)?;
                }
            }
            cpu.eax = mem.u32(at(cpu.esp, 0x1c))?;
            cpu.edx = mem.u32(at(cpu.esp, 0x10))?;
            let next = mem.u8(at(cpu.edx, cpu.eax))?;
            cmp8(cpu, next.into(), 0);
            if next == 0 {
                break;
            }
        }
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
    }
    let capacity = mem.u32(at(cpu.esp, 0x18))?;
    cmp(cpu, cpu.ebp, capacity);
    if (cpu.ebp as i32) < capacity as i32 {
        cpu.eax = mem.u32(at(cpu.esp, 0x14))?;
        mem.set_u16(at(cpu.eax, cpu.ebp.wrapping_mul(2)), 0)?;
    } else {
        test(cpu, cpu.ebp);
        if cpu.ebp as i32 > 0 {
            cpu.ecx = mem.u32(at(cpu.esp, 0x14))?;
            let last = cpu.ebp.wrapping_mul(2).wrapping_sub(2);
            mem.set_u16(at(cpu.ecx, last), 0)?;
        }
    }
    cpu.ebp = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 8);
    mem.ret(cpu, 0xc)
}

/// The character `edi` as UTF-8 at `eax`, of `[esp+4]` bytes; answers its
/// length.
fn encode_utf8(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cmp(cpu, cpu.edi, 0x7f);
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(at(cpu.esp, 8))?;
    push(cpu, mem, cpu.esi)?;
    let lead = if cpu.edi <= 0x7f {
        cpu.ecx = cpu.edi;
        cpu.esi = 1;
        true
    } else {
        let mut lead = false;
        for (limit, marker, shift, length) in [
            (0x7ff, 0x3000, 6, 2),
            (0xffff, 0xe_0000, 12, 3),
            (0x1f_ffff, 0x3c0_0000, 18, 4),
        ] {
            cmp(cpu, cpu.edi, limit);
            if cpu.edi <= limit {
                cpu.ecx = or(cpu, cpu.edi, marker) >> shift;
                cpu.esi = length;
                lead = true;
                break;
            }
        }
        if !lead {
            cpu.esi = zero(cpu);
        }
        lead
    };
    if lead {
        test(cpu, cpu.ebp);
        if cpu.ebp as i32 > 0 {
            mem.set_u8(cpu.eax, cpu.ecx as u8)?;
        }
    }
    cpu.edx = 1;
    cmp(cpu, cpu.ebp, cpu.edx);
    if cpu.ebp as i32 > 1 {
        push(cpu, mem, cpu.ebx)?;
        loop {
            cmp(cpu, cpu.edx, cpu.esi);
            if cpu.edx as i32 >= cpu.esi as i32 {
                break;
            }
            cpu.ecx = cpu.esi.wrapping_sub(cpu.edx).wrapping_mul(3);
            cpu.ecx = cpu.ecx.wrapping_mul(2).wrapping_sub(6);
            cpu.ebx = cpu.edi >> (cpu.ecx & 31);
            let byte = cpu.ebx as u8 & 0x3f | 0x80;
            low(&mut cpu.ebx, byte);
            test8(cpu, byte.into());
            mem.set_u8(at(cpu.edx, cpu.eax), byte)?;
            cpu.edx = inc(cpu, cpu.edx);
            cmp(cpu, cpu.edx, cpu.ebp);
            if cpu.edx as i32 >= cpu.ebp as i32 {
                break;
            }
        }
        cpu.ebx = pop(cpu, mem)?;
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// Encode the unit at `eax` into what is left of the destination.
fn encode_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = mem.u16(cpu.eax)?.into();
    cpu.esi = mem.u32(at(cpu.esp, 0x18))?;
    cpu.eax = mem.u32(at(cpu.esp, 0x14))?;
    cpu.esi = sub(cpu, cpu.esi, cpu.ebx);
    push(cpu, mem, cpu.esi)?;
    cpu.eax = add(cpu, cpu.eax, cpu.ebx);
    mem.call(cpu, ENCODE_UTF8, 0x14_0675)
}

fn finish_utf8(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let capacity = mem.u32(at(cpu.esp, 0xc))?;
    cmp(cpu, cpu.ebx, capacity);
    if (cpu.ebx as i32) < capacity as i32 {
        cpu.ecx = mem.u32(at(cpu.esp, 8))?;
        mem.set_u8(at(cpu.ebx, cpu.ecx), 0)?;
    } else {
        test(cpu, cpu.ebx);
        if cpu.ebx as i32 > 0 {
            cpu.edx = mem.u32(at(cpu.esp, 8))?;
            mem.set_u8(at(cpu.ebx, cpu.edx).wrapping_sub(1), 0)?;
        }
    }
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// UTF-16 at `eax` to UTF-8 at `[esp+4]`, of `[esp+8]` bytes.
fn wide_to_utf8(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x14_0650 {
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = zero(cpu);
        let first = mem.u16(cpu.eax)?;
        cmp16(cpu, first.into(), 0);
        if first == 0 {
            return finish_utf8(cpu, mem);
        }
        push(cpu, mem, cpu.ebp)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.ebp = cpu.eax;
        return encode_next(cpu, mem);
    }
    cmp(cpu, cpu.eax, cpu.esi);
    if cpu.eax as i32 <= cpu.esi as i32 {
        cpu.esi = cpu.eax;
    }
    cpu.ebp = add(cpu, cpu.ebp, 2);
    cpu.ebx = add(cpu, cpu.ebx, cpu.esi);
    let next = mem.u16(cpu.ebp)?;
    cmp16(cpu, next.into(), 0);
    cpu.eax = cpu.ebp;
    if next != 0 {
        return encode_next(cpu, mem);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    finish_utf8(cpu, mem)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().flat_map(|s| s.targets.iter().copied())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown string method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate string method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len as usize)?) == site.hash,
            "unexpected string method at {entry:#x}"
        );
        let run = site.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            run(cpu, &mut ctx.memory(), entry)
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                run(cpu, &mut ctx.memory(), pc)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
