//! AI references as scripts route them to actors, and the script runtime's
//! lookups: console inspection, external globals and threads.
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

pub(crate) const FEATURE: &str = "host:ai_script_method";
pub(crate) const NAME: &str = "AI script method";

// Callees.
const SNPRINTF: u32 = 0x32_03e0;
const STRING_COMPARE: u32 = 0x11_c920;
const DATUM_NEXT_INDEX: u32 = 0x16_bc00;
const DATUM_DELETE: u32 = 0x16_ba40;
const LIST_HOLDS: u32 = 0x1d_ee00;
const LIST_REMOVE: u32 = 0x29_63b0;
const GLOBAL_READ: u32 = 0x20_a2e0;
const GLOBAL_WRITE: u32 = 0x20_a490;
const STACK_POP: u32 = 0x20_9c60;
const SQUAD_ITERATOR_NEW: u32 = 0x20_4d30;
const SQUAD_ITERATOR_NEXT: u32 = 0x20_4d70;
const GROUP_ITERATOR_NEW: u32 = 0x20_4db0;
const GROUP_ITERATOR_NEXT: u32 = 0x20_4e10;
const ACTOR_OF: u32 = 0x27_2b70;

// Globals, each a pointer.
/// The script globals pool: values at `+0x44`, eight bytes apart.
const SCRIPT_GLOBALS: u32 = 0x4f_9380;
const THREADS: u32 = 0x4f_9384;
const THREAD_STRIDE: u32 = 0x418;
const SYNTAX: u32 = 0x4f_9394;
const OBJECTS: u32 = 0x4e_0300;
const SCENARIO: u32 = 0x4e_0350;
const LIST_HEADERS: u32 = 0x4f_55d4;
const LISTS: u32 = 0x4f_55d8;
const ACTORS: u32 = 0x4f_55f0;
const ACTOR_STRIDE: u32 = 0x888;

/// The externals' table of definitions: a type word, then the value's address.
const EXTERNALS: u32 = 0x47_3468;
/// The first script global in the pool, after the externals.
const FIRST_SCRIPT_GLOBAL: u32 = 0x41d;
/// A real global whose address is null reads this.
const DEFAULT_REAL: u32 = 0x47_0010;
const ENUM_NAMES: u32 = 0x44_56fc;
const TRUE: u32 = 0x45_6220;
const FALSE: u32 = 0x45_6218;
/// The jump table of the global read, by type from 5.
const READ_CASES: u32 = 0x20_a3b8;

type Exit = Result<TransferAbi, GuestFault>;
type Run = fn(&mut CpuAbi, &mut Guest, u32) -> Exit;

struct Site {
    entry: u32,
    len: u32,
    /// FNV-1a of the retail body, without its jump table.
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
static SITES: [Site; 13] = [
    site(0x20_8cc0, 67, 0x446b_34b1_57c2_5221, inspect_boolean)
        .calling(&[SNPRINTF], &[0x20_8cde, 0x20_8cf6]),
    site(0x20_8da0, 35, 0x91ff_96bb_93a3_45c5, inspect_string).calling(&[SNPRINTF], &[0x20_8db6]),
    site(0x20_8dd0, 51, 0x49df_b678_cbb3_56ae, inspect_enum).calling(&[SNPRINTF], &[0x20_8df6]),
    site(0x20_95e0, 477, 0xdaf4_cd40_da1c_386d, deleted_object).calling(
        &[
            GLOBAL_READ,
            LIST_HOLDS,
            LIST_REMOVE,
            DATUM_DELETE,
            GLOBAL_WRITE,
        ],
        &[
            0x20_96e1, 0x20_971c, 0x20_9732, 0x20_9760, 0x20_979d, 0x20_97aa, 0x20_97b8,
        ],
    ),
    site(0x20_9bc0, 48, 0x4a73_8d39_9f94_6055, global_value).calling(&[GLOBAL_READ], &[0x20_9bc7]),
    site(0x20_9c60, 31, 0x0982_f98d_7c32_0852, stack_pop),
    site(0x20_9c80, 198, 0x7ca8_d92c_530e_20f3, wake)
        .calling(&[STACK_POP], &[0x20_9d34, 0x20_9d3b]),
    site(0x20_9e70, 141, 0xd48c_216d_8af5_a451, thread_by_script)
        .calling(&[DATUM_NEXT_INDEX], &[0x20_9e81, 0x20_9ed9]),
    site(0x20_9f00, 247, 0xa2c3_0979_e10e_2498, thread_by_name).calling(
        &[DATUM_NEXT_INDEX, STRING_COMPARE],
        &[0x20_9f13, 0x20_9f40, 0x20_9f78],
    ),
    site(0x20_a2e0, 216, 0x1188_e88d_ebd3_e56b, read_global),
    site(0x27_2b70, 205, 0x32a0_e8db_455e_13e9, actor_of).calling(
        &[SQUAD_ITERATOR_NEW, SQUAD_ITERATOR_NEXT],
        &[0x27_2c08, 0x27_2c0f, 0x27_2c23],
    ),
    site(0x27_2d90, 138, 0xde64_e16c_fcdb_5b01, actor_iterator_new).calling(
        &[
            GROUP_ITERATOR_NEW,
            GROUP_ITERATOR_NEXT,
            SQUAD_ITERATOR_NEW,
            ACTOR_OF,
        ],
        &[0x27_2db4, 0x27_2db9, 0x27_2dc6, 0x27_2e12],
    ),
    site(0x27_2e20, 126, 0x2bcc_55a0_e165_fd3a, actor_iterator_next).calling(
        &[SQUAD_ITERATOR_NEXT, GROUP_ITERATOR_NEXT, SQUAD_ITERATOR_NEW],
        &[0x27_2e37, 0x27_2e51, 0x27_2e63],
    ),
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

fn cmp16(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a & 0xffff, b & 0xffff, 16);
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    inc_flags(cpu, a);
    a.wrapping_add(1)
}

fn low(reg: &mut u32, byte: u8) {
    *reg = *reg & !0xff | u32::from(byte);
}

fn low16(reg: &mut u32, half: u16) {
    *reg = *reg & !0xffff | u32::from(half);
}

fn signed16(mem: &Guest, address: u32) -> Result<u32, GuestFault> {
    Ok(mem.u16(address)? as i16 as u32)
}

/// Push `words` in order.
fn push_all(cpu: &mut CpuAbi, mem: &mut Guest, words: &[u32]) -> Result<(), GuestFault> {
    words.iter().try_for_each(|&word| push(cpu, mem, word))
}

/// `add esp,0Ch; mov [edi+esi-1],0; pop edi; pop esi; ret 10h`, after the
/// print.
fn terminate_inspect(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.esp = add(cpu, cpu.esp, 0xc);
    mem.set_u8(at(cpu.edi, cpu.esi).wrapping_sub(1), 0)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0x10)
}

/// The size in `esi` and the buffer in `edi`, both saved.
fn inspect_buffer(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(at(cpu.esp, 0x14))?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(at(cpu.esp, 0x14))?;
    push(cpu, mem, cpu.esi)
}

fn inspect_boolean(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc != 0x20_8cc0 {
        return terminate_inspect(cpu, mem);
    }
    low(&mut cpu.eax, mem.u8(at(cpu.esp, 8))?);
    test8(cpu, cpu.eax);
    inspect_buffer(cpu, mem)?;
    let (text, resume) = if cpu.eax as u8 != 0 {
        (TRUE, 0x20_8cde)
    } else {
        (FALSE, 0x20_8cf6)
    };
    push_all(cpu, mem, &[text, cpu.edi])?;
    mem.call(cpu, SNPRINTF, resume)
}

fn inspect_string(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc != 0x20_8da0 {
        return terminate_inspect(cpu, mem);
    }
    cpu.eax = mem.u32(at(cpu.esp, 8))?;
    inspect_buffer(cpu, mem)?;
    push_all(cpu, mem, &[cpu.eax, cpu.edi])?;
    mem.call(cpu, SNPRINTF, 0x20_8db6)
}

/// The name of value `[esp+8]` of the enum type `[esp+4]`.
fn inspect_enum(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc != 0x20_8dd0 {
        return terminate_inspect(cpu, mem);
    }
    cpu.eax = signed16(mem, at(cpu.esp, 4))?;
    cpu.ecx = signed16(mem, at(cpu.esp, 8))?;
    cpu.edx = mem.u32(at(ENUM_NAMES, cpu.eax.wrapping_mul(8)))?;
    cpu.eax = mem.u32(at(cpu.edx, cpu.ecx.wrapping_mul(4)))?;
    inspect_buffer(cpu, mem)?;
    push_all(cpu, mem, &[cpu.eax, cpu.edi])?;
    mem.call(cpu, SNPRINTF, 0x20_8df6)
}

/// The first datum at or after `eax` of the bit set at `[pool+48h]`, as the
/// inlined scans find it: `ecx` and `bit` are scratch.
fn scan(
    cpu: &mut CpuAbi,
    mem: &Guest,
    bits: u32,
    count: u32,
    set_bit: fn(&mut CpuAbi, u32),
) -> Result<bool, GuestFault> {
    loop {
        cpu.ecx = and(cpu, cpu.eax, 0x1f);
        let mask = 1 << cpu.ecx;
        set_bit(cpu, mask);
        cpu.ecx = (cpu.eax as i32 >> 5) as u32;
        // A fault reading the bitmap exposes SAR's flags.
        logic_flags(cpu, cpu.ecx);
        cpu.eflags |= (cpu.eax >> 4) & 1;
        cpu.eflags_defined &= !0x800;
        let word = mem.u32(at(bits, cpu.ecx.wrapping_mul(4)))?;
        test(cpu, word & mask);
        if word & mask != 0 {
            return Ok(true);
        }
        cpu.eax = inc(cpu, cpu.eax);
        cmp(cpu, cpu.eax, count);
        if cpu.eax as i32 >= count as i32 {
            return Ok(false);
        }
    }
}

/// Visit the script globals after the one at `[esp+1Ch]`, until one holds the
/// deleted object: `ebp` the globals pool.
fn next_global(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    loop {
        cpu.eax = mem.u32(at(cpu.esp, 0x1c))?;
        cpu.eax = inc(cpu, cpu.eax);
        if (cpu.eax as i32) < 0 {
            break;
        }
        cpu.esi = mem.u32(at(cpu.ebp, 0x38))?;
        cmp(cpu, cpu.eax, cpu.esi);
        if cpu.eax as i32 >= cpu.esi as i32 {
            break;
        }
        cpu.edx = mem.u32(at(cpu.ebp, 0x48))?;
        if !scan(cpu, mem, cpu.edx, cpu.esi, |c, v| c.edi = v)? {
            break;
        }
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax == u32::MAX {
            break;
        }
        // The datum in `edi`, its handle in `ecx`.
        cpu.edi = mem.u32(at(cpu.ebp, 0x24))?;
        cpu.esi = mem.u32(at(cpu.ebp, 0x44))?;
        cpu.edi = cpu.edi.wrapping_mul(cpu.eax);
        cpu.ecx = signed16(mem, at(cpu.edi, cpu.esi))?;
        cpu.edi = add(cpu, cpu.edi, cpu.esi);
        cpu.ecx <<= 16;
        cpu.ecx = or(cpu, cpu.ecx, cpu.eax);
        cmp16(cpu, cpu.ecx, FIRST_SCRIPT_GLOBAL);
        mem.set_u32(at(cpu.esp, 0x1c), cpu.eax)?;
        let external = (cpu.ecx as u16 as i16) < FIRST_SCRIPT_GLOBAL as i16;
        low(&mut cpu.eax, u8::from(external));
        test8(cpu, cpu.eax);
        if !external {
            cpu.ecx = add(cpu, cpu.ecx, 0u32.wrapping_sub(FIRST_SCRIPT_GLOBAL));
        }
        // The global's number: externals have the sign bit.
        cpu.eax = if external { 0xffff_8000 } else { 0 };
        cpu.ecx = and(cpu, cpu.ecx, 0x7fff);
        cpu.eax = or(cpu, cpu.eax, cpu.ecx);
        cpu.ebx = cpu.eax;
        test8(cpu, cpu.ebx >> 8);
        cpu.esi = cpu.ebx as u16 as i16 as u32;
        if cpu.ebx & 0x8000 != 0 {
            cpu.edx = and(cpu, cpu.esi, 0x7fff);
            cpu.eax = mem.u32(at(EXTERNALS, cpu.edx.wrapping_mul(4)))?;
            let kind = mem.u16(cpu.eax)?;
            low16(&mut cpu.eax, kind);
        } else {
            cpu.edx = mem.u32(SCENARIO)?;
            cpu.eax = and(cpu, cpu.esi, 0x7fff);
            cpu.ecx = cpu.eax.wrapping_mul(5);
            cpu.eax = mem.u32(at(cpu.edx, 0x1c4))?;
            let kind = mem.u16(at(at(cpu.eax, cpu.ecx.wrapping_mul(8)), 0x20))?;
            low16(&mut cpu.eax, kind);
        }
        let kind = cpu.eax as u16 as i16;
        // Object lists are types 32h to 37h, objects 1Fh.
        cmp16(cpu, cpu.eax, 0x32);
        if kind >= 0x32 {
            cmp16(cpu, cpu.eax, 0x37);
            if kind <= 0x37 {
                cpu.eax = cpu.ebx;
                return mem.call(cpu, GLOBAL_READ, 0x20_96e1);
            }
        }
        cmp16(cpu, cpu.eax, 0x1f);
        if kind == 0x1f {
            cpu.eax = cpu.ebx;
            return mem.call(cpu, GLOBAL_READ, 0x20_9732);
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    finish_deleted(cpu, mem)
}

fn finish_deleted(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.esp = add(cpu, cpu.esp, 0x10);
    mem.ret(cpu, 4)
}

/// The pool index of the global numbered `esi`.
fn pool_index(cpu: &mut CpuAbi) {
    test(cpu, cpu.esi & 0x8000);
    let external = cpu.esi & 0x8000 != 0;
    cpu.esi = and(cpu, cpu.esi, 0x7fff);
    if !external {
        cpu.esi = add(cpu, cpu.esi, FIRST_SCRIPT_GLOBAL);
    }
}

/// `[edi+4] = -1`, then write the global numbered `ebx` back.
fn clear_global(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Exit {
    cpu.eax = cpu.ebx;
    mem.set_u32(at(cpu.edi, 4), u32::MAX)?;
    mem.call(cpu, GLOBAL_WRITE, resume)
}

/// Forget a deleted object in every script global that holds it.
fn deleted_object(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x20_95e0 => {
            cpu.eax = mem.u32(at(cpu.esp, 4))?;
            cpu.ecx = mem.u32(OBJECTS)?;
            cpu.edx = mem.u32(at(cpu.ecx, 0x44))?;
            cpu.eax = and(cpu, cpu.eax, 0xffff).wrapping_mul(3);
            cpu.eax = mem.u32(at(at(cpu.edx, cpu.eax.wrapping_mul(4)), 8))?;
            cpu.ecx = mem.u32(at(cpu.eax, 4))? >> 28;
            cpu.esp = cpu.esp.wrapping_sub(0x10);
            // Only objects of the script-visible kinds.
            test8(cpu, cpu.ecx & 1);
            if cpu.ecx & 1 == 0 {
                return finish_deleted(cpu, mem);
            }
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = mem.u32(SCRIPT_GLOBALS)?;
            push_all(cpu, mem, &[cpu.ebx, cpu.esi])?;
            mem.set_u32(at(cpu.esp, 0x18), u32::MAX)?;
            push(cpu, mem, cpu.edi)?;
            next_global(cpu, mem)
        }
        // A list global: forget it if it holds the object.
        0x20_96e1 => {
            pool_index(cpu);
            cpu.ecx = mem.u32(at(cpu.ebp, 0x44))?;
            cpu.edx = mem.u32(at(cpu.esp, 0x24))?;
            let value = mem.u32(at(at(cpu.ecx, cpu.esi.wrapping_mul(8)), 4))?;
            cmp(cpu, value, cpu.edx);
            if value != cpu.edx {
                return next_global(cpu, mem);
            }
            clear_global(cpu, mem, 0x20_971c)
        }
        0x20_9732 => {
            pool_index(cpu);
            cpu.eax = mem.u32(at(cpu.ebp, 0x44))?;
            cpu.esi = mem.u32(at(at(cpu.eax, cpu.esi.wrapping_mul(8)), 4))?;
            cpu.ecx = mem.u32(at(cpu.esp, 0x24))?;
            cpu.eax = cpu.esi;
            mem.call(cpu, LIST_HOLDS, 0x20_9760)
        }
        0x20_9760 => {
            test8(cpu, cpu.eax);
            if cpu.eax as u8 == 0 {
                return next_global(cpu, mem);
            }
            cmp(cpu, cpu.esi, u32::MAX);
            if cpu.esi == u32::MAX {
                return clear_global(cpu, mem, 0x20_97b8);
            }
            cpu.edx = mem.u32(LISTS)?;
            cpu.eax = and(cpu, cpu.esi, 0xffff);
            cpu.ecx = cpu.eax.wrapping_mul(3);
            cpu.eax = mem.u32(at(cpu.edx, 0x44))?;
            let record = at(cpu.eax, cpu.ecx.wrapping_mul(4));
            let references = mem.u16(at(record, 6))?;
            cmp16(cpu, references.into(), 0);
            cpu.eax = record;
            if references != 0 {
                return next_global(cpu, mem);
            }
            cpu.eax = mem.u32(at(cpu.eax, 8))?;
            cpu.edx = mem.u32(LIST_HEADERS)?;
            mem.call(cpu, LIST_REMOVE, 0x20_979d)
        }
        0x20_979d => {
            cpu.edx = mem.u32(LISTS)?;
            cpu.eax = cpu.esi;
            mem.call(cpu, DATUM_DELETE, 0x20_97aa)
        }
        0x20_97aa => clear_global(cpu, mem, 0x20_97b8),
        // After either write.
        _ => next_global(cpu, mem),
    }
}

/// The value of the global numbered `esi`, externals refreshed first.
fn global_value(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x20_9bc0 {
        cpu.eax = cpu.esi;
        return mem.call(cpu, GLOBAL_READ, 0x20_9bc7);
    }
    cpu.ecx = mem.u32(SCRIPT_GLOBALS)?;
    cpu.edx = mem.u32(at(cpu.ecx, 0x44))?;
    cpu.eax = cpu.esi as u16 as i16 as u32;
    let external = cpu.eax & 0x8000 != 0;
    test8(cpu, cpu.eax >> 8);
    cpu.eax = and(cpu, cpu.eax, 0x7fff);
    if !external {
        cpu.eax = add(cpu, cpu.eax, FIRST_SCRIPT_GLOBAL);
    }
    cpu.eax = mem.u32(at(at(cpu.edx, cpu.eax.wrapping_mul(8)), 4))?;
    mem.ret(cpu, 0)
}

/// Pop the top frame of thread `eax`.
fn stack_pop(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.ecx = mem.u32(THREADS)?;
    cpu.edx = mem.u32(at(cpu.ecx, 0x44))?;
    cpu.eax = and(cpu, cpu.eax, 0xffff).wrapping_mul(THREAD_STRIDE);
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    cpu.edx = mem.u32(at(cpu.eax, 0x10))?;
    cpu.ecx = mem.u32(cpu.edx)?;
    mem.set_u32(at(cpu.eax, 0x10), cpu.ecx)?;
    mem.ret(cpu, 0)
}

/// `pop esi; pop ebp; pop ebx; ret 4`.
fn finish_wake(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// Whether syntax node `handle` in `nodes` is a `sleep_until`.
fn waiting(cpu: &mut CpuAbi, mem: &Guest, nodes: u32, handle: u32) -> Result<bool, GuestFault> {
    let kind = mem.u16(at(at(nodes, handle.wrapping_mul(4)), 2))?;
    cmp16(cpu, kind.into(), 0x15);
    Ok(kind == 0x15)
}

/// Wake thread `[esp+4]`: end its sleep, or unwind the `sleep_until` it is in.
fn wake(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x20_9c80 => {
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = mem.u32(THREADS)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = mem.u32(at(cpu.esp, 0xc))?;
            cpu.eax = and(cpu, cpu.ebp, 0xffff).wrapping_mul(THREAD_STRIDE);
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(at(cpu.ebx, 0x44))?;
            cpu.ecx = mem.u32(at(at(cpu.esi, cpu.eax), 8))?;
            cpu.esi = add(cpu, cpu.esi, cpu.eax);
            cmp(cpu, cpu.ecx, u32::MAX);
            if cpu.ecx == u32::MAX {
                return finish_wake(cpu, mem);
            }
            low(&mut cpu.ecx, mem.u8(at(cpu.esi, 3))?);
            test8(cpu, cpu.ecx & 2);
            mem.set_u32(at(cpu.esi, 8), 0)?;
            if cpu.ecx & 2 != 0 {
                cpu.eax = mem.u32(at(cpu.esi, 0xc))?;
                let flags = cpu.ecx as u8 & 0xfd;
                low(&mut cpu.ecx, flags);
                test8(cpu, flags.into());
                mem.set_u32(at(cpu.esi, 8), cpu.eax)?;
                mem.set_u8(at(cpu.esi, 3), flags)?;
                return finish_wake(cpu, mem);
            }
            cpu.edx = mem.u32(at(cpu.esi, 0x10))?;
            cpu.ecx = mem.u32(at(cpu.edx, 4))?;
            cmp(cpu, cpu.ecx, u32::MAX);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(SYNTAX)?;
            if cpu.ecx != u32::MAX {
                cpu.ebp = mem.u32(at(cpu.edi, 0x44))?;
                cpu.ecx = and(cpu, cpu.ecx, 0xffff).wrapping_mul(5);
                if waiting(cpu, mem, cpu.ebp, cpu.ecx)? {
                    cpu.ecx = mem.u32(at(cpu.ebx, 0x44))?;
                    cpu.edx = mem.u32(at(at(cpu.ecx, cpu.eax), 0x10))?;
                    cpu.ecx = add(cpu, cpu.ecx, cpu.eax);
                    cpu.eax = mem.u32(cpu.edx)?;
                    cpu.edi = pop(cpu, mem)?;
                    cpu.esi = pop(cpu, mem)?;
                    cpu.ebp = pop(cpu, mem)?;
                    mem.set_u32(at(cpu.ecx, 0x10), cpu.eax)?;
                    cpu.ebx = pop(cpu, mem)?;
                    return mem.ret(cpu, 4);
                }
                cpu.ebp = mem.u32(at(cpu.esp, 0x14))?;
            }
            // Or the frame below it.
            cpu.edx = mem.u32(cpu.edx)?;
            test(cpu, cpu.edx);
            if cpu.edx != 0 {
                cpu.eax = mem.u32(at(cpu.edx, 4))?;
                cmp(cpu, cpu.eax, u32::MAX);
                if cpu.eax != u32::MAX {
                    cpu.edx = mem.u32(at(cpu.edi, 0x44))?;
                    cpu.eax = and(cpu, cpu.eax, 0xffff);
                    cpu.ecx = cpu.eax.wrapping_mul(5);
                    if waiting(cpu, mem, cpu.edx, cpu.ecx)? {
                        cpu.eax = cpu.ebp;
                        return mem.call(cpu, STACK_POP, 0x20_9d34);
                    }
                }
            }
        }
        0x20_9d34 => {
            cpu.eax = cpu.ebp;
            return mem.call(cpu, STACK_POP, 0x20_9d3b);
        }
        _ => {
            let flags = mem.u8(at(cpu.esi, 3))? & 0xfe;
            mem.set_u8(at(cpu.esi, 3), flags)?;
            test8(cpu, flags.into());
        }
    }
    cpu.edi = pop(cpu, mem)?;
    finish_wake(cpu, mem)
}

/// `or ecx,-1`, then the handle of the thread at index `eax` in `ecx`. The
/// salts are read through `edx`, loaded here, or else through `edi`.
fn thread_handle(
    cpu: &mut CpuAbi,
    mem: &Guest,
    pool: u32,
    load_edx: bool,
) -> Result<(), GuestFault> {
    cpu.ecx = or(cpu, cpu.ecx, u32::MAX);
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax != u32::MAX {
        cpu.ecx = mem.u32(at(pool, 0x24))?;
        let records = if load_edx {
            cpu.edx = mem.u32(at(pool, 0x44))?;
            cpu.edx
        } else {
            cpu.edi
        };
        cpu.ecx = cpu.ecx.wrapping_mul(cpu.eax);
        cpu.ecx = signed16(mem, at(cpu.ecx, records))? << 16;
        cpu.ecx = or(cpu, cpu.ecx, cpu.eax);
    }
    cmp(cpu, cpu.ecx, u32::MAX);
    Ok(())
}

/// The first thread running script `bx`.
fn thread_by_script(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x20_9e70 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(THREADS)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edx = zero(cpu);
            cpu.ecx = cpu.esi;
            return mem.call(cpu, DATUM_NEXT_INDEX, 0x20_9e81);
        }
        0x20_9e81 => {
            thread_handle(cpu, mem, cpu.esi, true)?;
            cpu.eax = cpu.ecx;
            if cpu.ecx != u32::MAX {
                cpu.edi = mem.u32(at(cpu.esi, 0x44))?;
                cpu.ebx = cpu.ebx as u16 as i16 as u32;
            }
        }
        _ => {
            thread_handle(cpu, mem, cpu.esi, false)?;
            cpu.eax = cpu.ecx;
        }
    }
    if cpu.eax != u32::MAX {
        cpu.ecx = and(cpu, cpu.eax, 0xffff);
        cpu.edx = cpu.ecx.wrapping_mul(THREAD_STRIDE);
        let script = mem.u32(at(at(cpu.edx, cpu.edi), 4))?;
        cmp(cpu, script, cpu.ebx);
        if script != cpu.ebx {
            cmp(cpu, cpu.eax, u32::MAX);
            cpu.edx = at(cpu.ecx, 1);
            cpu.ecx = cpu.esi;
            return mem.call(cpu, DATUM_NEXT_INDEX, 0x20_9ed9);
        }
    } else {
        cpu.eax = or(cpu, cpu.eax, u32::MAX);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `pop edi; pop esi; pop ebp; pop ebx; ret 4`.
fn finish_by_name(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn no_thread(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = or(cpu, cpu.eax, u32::MAX);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// Step `edi` to the thread after index `esi`; false at the end.
fn next_thread(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cmp(cpu, cpu.edi, u32::MAX);
    cpu.eax = if cpu.edi == u32::MAX {
        zero(cpu)
    } else {
        at(cpu.esi, 1)
    };
    cpu.esi = or(cpu, cpu.esi, u32::MAX);
    test(cpu, cpu.eax);
    if cpu.eax as i32 >= 0 {
        cpu.edi = mem.u32(at(cpu.ebx, 0x38))?;
        cmp(cpu, cpu.eax, cpu.edi);
        if (cpu.eax as i32) < cpu.edi as i32 {
            cpu.edx = mem.u32(at(cpu.ebx, 0x48))?;
            if scan(cpu, mem, cpu.edx, cpu.edi, |c, v| c.ebp = v)? {
                cpu.esi = cpu.eax;
            }
        }
    }
    cpu.eax = or(cpu, cpu.eax, u32::MAX);
    cmp(cpu, cpu.esi, u32::MAX);
    if cpu.esi != u32::MAX {
        cpu.edx = mem.u32(at(cpu.ebx, 0x24))?;
        cpu.eax = mem.u32(at(cpu.ebx, 0x44))?;
        cpu.edx = cpu.edx.wrapping_mul(cpu.esi);
        cpu.eax = signed16(mem, at(cpu.edx, cpu.eax))? << 16;
        cpu.eax = or(cpu, cpu.eax, cpu.esi);
    }
    cmp(cpu, cpu.eax, u32::MAX);
    cpu.edi = cpu.eax;
    Ok(cpu.eax != u32::MAX)
}

/// From thread `edi` on, ask the next one with a script for its name.
fn name_threads(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    loop {
        cpu.edx = mem.u32(at(cpu.ebx, 0x44))?;
        cpu.esi = and(cpu, cpu.edi, 0xffff);
        cpu.eax = cpu.esi.wrapping_mul(THREAD_STRIDE);
        cpu.eax = add(cpu, cpu.eax, cpu.edx);
        cpu.eax = mem.u32(at(cpu.eax, 4))?;
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax != u32::MAX {
            cpu.ecx = mem.u32(SCENARIO)?;
            cpu.edx = mem.u32(at(cpu.ecx, 0x1bc))?;
            cpu.eax = cpu.eax.wrapping_mul(5);
            cpu.ecx = at(cpu.edx, cpu.eax.wrapping_mul(8));
            cpu.eax = mem.u32(at(cpu.esp, 0x14))?;
            return mem.call(cpu, STRING_COMPARE, 0x20_9f78);
        }
        if !next_thread(cpu, mem)? {
            return no_thread(cpu, mem);
        }
        // The next lookup uses only DI. An oversized pool can wrap back
        // to an earlier thread indefinitely without calling STRING_COMPARE.
        if cpu.esi > 0xffff {
            return Ok(TransferAbi::resume(0x20_9f40));
        }
    }
}

/// The first thread whose script is named `[esp+4]`.
fn thread_by_name(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x20_9f00 => {
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = mem.u32(THREADS)?;
            push_all(cpu, mem, &[cpu.ebp, cpu.esi, cpu.edi])?;
            cpu.edx = zero(cpu);
            cpu.ecx = cpu.ebx;
            mem.call(cpu, DATUM_NEXT_INDEX, 0x20_9f13)
        }
        0x20_9f13 => {
            thread_handle(cpu, mem, cpu.ebx, true)?;
            cpu.edi = cpu.ecx;
            if cpu.ecx == u32::MAX {
                return no_thread(cpu, mem);
            }
            name_threads(cpu, mem)
        }
        0x20_9f40 => name_threads(cpu, mem),
        _ => {
            test(cpu, cpu.eax);
            if cpu.eax == 0 {
                cpu.eax = cpu.edi;
                return finish_by_name(cpu, mem);
            }
            cpu.ebx = mem.u32(THREADS)?;
            if !next_thread(cpu, mem)? {
                return no_thread(cpu, mem);
            }
            name_threads(cpu, mem)
        }
    }
}

/// Copy an external global, numbered `ax`, into its place in the pool.
fn read_global(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    test8(cpu, cpu.eax >> 8);
    if cpu.eax & 0x8000 == 0 {
        return mem.ret(cpu, 0);
    }
    cpu.eax = cpu.eax as u16 as i16 as u32;
    cpu.ecx = and(cpu, cpu.eax, 0x7fff);
    test8(cpu, cpu.eax >> 8);
    cpu.edx = mem.u32(SCRIPT_GLOBALS)?;
    cpu.edx = mem.u32(at(cpu.edx, 0x44))?;
    cpu.eax = and(cpu, cpu.eax, 0x7fff);
    cpu.eax = mem.u32(at(EXTERNALS, cpu.eax.wrapping_mul(4)))?;
    cpu.edx = at(cpu.edx, cpu.ecx.wrapping_mul(8));
    cpu.ecx = signed16(mem, cpu.eax)?;
    cpu.ecx = add(cpu, cpu.ecx, 0u32.wrapping_sub(5));
    cmp(cpu, cpu.ecx, 0x33);
    if cpu.ecx > 0x33 {
        return mem.ret(cpu, 0);
    }
    let case = mem.u32(at(READ_CASES, cpu.ecx.wrapping_mul(4)))?;
    let slot = at(cpu.edx, 4);
    // Every case starts from the value's address, null when it has none.
    cpu.eax = mem.u32(at(cpu.eax, 4))?;
    test(cpu, cpu.eax);
    let null = cpu.eax == 0;
    match case {
        // Boolean.
        0x20_a32b => {
            if null {
                let answer = zero(cpu);
                low(&mut cpu.eax, answer as u8);
            } else {
                let byte = mem.u8(cpu.eax)?;
                low(&mut cpu.eax, byte);
            }
            mem.set_u8(slot, cpu.eax as u8)?;
        }
        // Real, through XMM0.
        0x20_a33e => {
            // A null address clears it: XORPS.
            let bits = if null { 0 } else { mem.u32(cpu.eax)? };
            cpu.xmm[0] = u128::from(bits).to_le_bytes();
            mem.set_u32(slot, bits)?;
        }
        // Short, zero.
        0x20_a358 => {
            if !null {
                let value = mem.u16(cpu.eax)?;
                low16(&mut cpu.eax, value);
            }
            mem.set_u16(slot, cpu.eax as u16)?;
        }
        // Long, zero.
        0x20_a380 => {
            cpu.eax = if null { zero(cpu) } else { mem.u32(cpu.eax)? };
            mem.set_u32(slot, cpu.eax)?;
        }
        // Long with a default.
        0x20_a36a => {
            cpu.eax = mem.u32(if null { DEFAULT_REAL } else { cpu.eax })?;
            mem.set_u32(slot, cpu.eax)?;
        }
        // Short index, none.
        0x20_a394 => {
            if null {
                cpu.eax = or(cpu, cpu.eax, u32::MAX);
            } else {
                let value = mem.u16(cpu.eax)?;
                low16(&mut cpu.eax, value);
            }
            mem.set_u16(slot, cpu.eax as u16)?;
        }
        // Handle, none.
        0x20_a3a3 => {
            cpu.eax = if null {
                or(cpu, cpu.eax, u32::MAX)
            } else {
                mem.u32(cpu.eax)?
            };
            mem.set_u32(slot, cpu.eax)?;
        }
        _ => {}
    }
    mem.ret(cpu, 0)
}

/// The actor an AI reference `ecx` names, or -1.
fn actor_of(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x27_2b70 => {
            cpu.esp = cpu.esp.wrapping_sub(0xc);
            push(cpu, mem, cpu.edi)?;
            cpu.eax = cpu.ecx >> 30;
            cpu.edi = or(cpu, cpu.edi, u32::MAX);
            cmp(cpu, cpu.eax, 2);
            if cpu.eax == 2 {
                // An actor index: salt it.
                cpu.ecx = and(cpu, cpu.ecx, 0xffff);
                cpu.eax = or(cpu, cpu.eax, u32::MAX);
                cmp(cpu, cpu.ecx, u32::MAX);
                cpu.eax = mem.u32(ACTORS)?;
                cpu.edx = mem.u32(at(cpu.eax, 0x24))?;
                cpu.eax = mem.u32(at(cpu.eax, 0x44))?;
                cpu.edx = cpu.edx.wrapping_mul(cpu.ecx);
                cpu.eax = signed16(mem, at(cpu.edx, cpu.eax))? << 16;
                cpu.eax = or(cpu, cpu.eax, cpu.ecx);
                cpu.edi = cpu.eax;
                cpu.edi = pop(cpu, mem)?;
                cpu.esp = add(cpu, cpu.esp, 0xc);
                return mem.ret(cpu, 0);
            }
            cmp(cpu, cpu.eax, 3);
            if cpu.eax != 3 {
                return finish_actor(cpu, mem);
            }
            // A squad's member.
            cpu.edx = (cpu.ecx as i32 >> 16) as u32;
            cpu.edx = and(cpu, cpu.edx, 0x3fff);
            push_all(cpu, mem, &[cpu.ebx, cpu.esi])?;
            cpu.esi = mem.u32(SCENARIO)?;
            cpu.ebx = mem.u32(at(cpu.esi, 0x160))?;
            cpu.eax = cpu.edx as u16 as i16 as u32;
            cmp(cpu, cpu.eax, cpu.ebx);
            if (cpu.eax as i32) >= cpu.ebx as i32 {
                return unwind_actor(cpu, mem);
            }
            cpu.ebx = mem.u32(at(cpu.esi, 0x164))?;
            cpu.edx = u32::from(cpu.edx as u16).wrapping_mul(0x74);
            cpu.edx = add(cpu, cpu.edx, cpu.ebx);
            logic_flags(cpu, cpu.ecx as u16 as i16 as u32);
            if (cpu.ecx as u16 as i16) < 0 {
                return unwind_actor(cpu, mem);
            }
            cpu.esi = mem.u32(at(cpu.edx, 0x48))?;
            cpu.ecx = cpu.ecx as u16 as i16 as u32;
            cmp(cpu, cpu.ecx, cpu.esi);
            if cpu.ecx as i32 >= cpu.esi as i32 {
                return unwind_actor(cpu, mem);
            }
            cpu.esi = mem.u32(at(cpu.edx, 0x4c))?;
            cpu.ecx = cpu.ecx.wrapping_mul(0x64);
            cpu.ecx = add(cpu, cpu.ecx, cpu.esi);
            cpu.esi = cpu.ecx;
            cpu.ecx = at(cpu.esp, 0xc);
            mem.call(cpu, SQUAD_ITERATOR_NEW, 0x27_2c08)
        }
        0x27_2c08 => {
            cpu.edx = cpu.ecx;
            mem.call(cpu, SQUAD_ITERATOR_NEXT, 0x27_2c0f)
        }
        // With a member from the iterator, or null.
        _ => {
            test(cpu, cpu.eax);
            if cpu.eax == 0 {
                return unwind_actor(cpu, mem);
            }
            if pc == 0x27_2c0f {
                cpu.esi = mem.u32(cpu.esi)?;
            }
            let member = mem.u32(at(cpu.eax, 0x38))?;
            cmp(cpu, member, cpu.esi);
            if member == cpu.esi {
                cpu.edi = mem.u32(at(cpu.esp, 0x10))?;
                return unwind_actor(cpu, mem);
            }
            cpu.edx = at(cpu.esp, 0xc);
            mem.call(cpu, SQUAD_ITERATOR_NEXT, 0x27_2c23)
        }
    }
}

/// `pop esi; pop ebx`, then answer `edi`.
fn unwind_actor(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    finish_actor(cpu, mem)
}

/// `mov eax,edi; pop edi; add esp,0Ch; ret`.
fn finish_actor(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = cpu.edi;
    cpu.edi = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0xc);
    mem.ret(cpu, 0)
}

/// Set up the iterator at `esi` over the actors of AI reference `ecx`.
fn actor_iterator_new(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x27_2d90 => {
            cpu.eax = cpu.ecx >> 30;
            cpu.eax = and(cpu, cpu.eax, 3);
            cmp16(cpu, cpu.eax, 1);
            mem.set_u8(at(cpu.esi, 0xc), 0)?;
            if cpu.eax == 1 {
                // A squad group.
                cpu.eax = and(cpu, cpu.ecx, 0xffff);
                cpu.ecx = at(cpu.esi, 0x1c);
                mem.set_u32(at(cpu.esi, 4), cpu.eax)?;
                return mem.call(cpu, GROUP_ITERATOR_NEW, 0x27_2db4);
            }
            test(cpu, cpu.eax);
            if cpu.eax == 0 {
                // A squad.
                cpu.edx = or(cpu, cpu.edx, u32::MAX);
                cpu.eax = and(cpu, cpu.ecx, 0xffff);
                mem.set_u32(at(cpu.esi, 4), cpu.edx)?;
                mem.set_u32(cpu.esi, cpu.eax)?;
                mem.set_u32(at(cpu.esi, 8), cpu.edx)?;
                cpu.ecx = at(cpu.esi, 0x10);
                return Ok(TransferAbi::jump(SQUAD_ITERATOR_NEW));
            }
            cmp16(cpu, cpu.eax, 2);
            if cpu.eax != 2 {
                cmp16(cpu, cpu.eax, 3);
            }
            cpu.edx = or(cpu, cpu.edx, u32::MAX);
            mem.set_u32(cpu.esi, cpu.edx)?;
            mem.set_u32(at(cpu.esi, 4), cpu.edx)?;
            // One actor.
            if matches!(cpu.eax, 2 | 3) {
                return mem.call(cpu, ACTOR_OF, 0x27_2e12);
            }
            mem.set_u32(at(cpu.esi, 8), cpu.edx)?;
        }
        0x27_2db4 => return mem.call(cpu, GROUP_ITERATOR_NEXT, 0x27_2db9),
        0x27_2db9 => {
            cpu.eax = mem.u32(at(cpu.esi, 0x24))?;
            cpu.ecx = at(cpu.esi, 0x10);
            mem.set_u32(cpu.esi, cpu.eax)?;
            return mem.call(cpu, SQUAD_ITERATOR_NEW, 0x27_2dc6);
        }
        0x27_2dc6 => mem.set_u32(at(cpu.esi, 8), u32::MAX)?,
        _ => {
            mem.set_u32(at(cpu.esi, 8), cpu.eax)?;
            mem.set_u8(at(cpu.esi, 0xc), 1)?;
        }
    }
    mem.ret(cpu, 0)
}

/// `pop edi; pop ebx; ret`.
fn finish_iterator(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// The squads are done: the single actor, if the reference named one.
fn single_actor(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    low(&mut cpu.ecx, mem.u8(at(cpu.esi, 0xc))?);
    test8(cpu, cpu.ecx);
    if cpu.ecx as u8 == 0 {
        cpu.eax = zero(cpu);
        return finish_iterator(cpu, mem);
    }
    cpu.ecx = mem.u32(at(cpu.esi, 8))?;
    cmp(cpu, cpu.ecx, cpu.ebx);
    if cpu.ecx != cpu.ebx {
        cpu.edx = mem.u32(ACTORS)?;
        cpu.eax = mem.u32(at(cpu.edx, 0x44))?;
        cpu.ecx = and(cpu, cpu.ecx, 0xffff).wrapping_mul(ACTOR_STRIDE);
        cpu.ecx = add(cpu, cpu.ecx, cpu.eax);
        cpu.eax = cpu.ecx;
    }
    cpu.edi = pop(cpu, mem)?;
    mem.set_u8(at(cpu.esi, 0xc), 0)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Ask the current squad for its next actor.
fn next_in_squad(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edx = cpu.edi;
    mem.call(cpu, SQUAD_ITERATOR_NEXT, 0x27_2e37)
}

/// The next actor record of the iterator at `esi`, or null.
fn actor_iterator_next(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x27_2e20 => {
            cpu.ecx = mem.u32(cpu.esi)?;
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = or(cpu, cpu.ebx, u32::MAX);
            cpu.eax = zero(cpu);
            cmp(cpu, cpu.ecx, cpu.ebx);
            push(cpu, mem, cpu.edi)?;
            if cpu.ecx == cpu.ebx {
                return single_actor(cpu, mem);
            }
            cpu.edi = at(cpu.esi, 0x10);
            next_in_squad(cpu, mem)
        }
        0x27_2e37 => {
            test(cpu, cpu.eax);
            cpu.ecx = mem.u32(at(cpu.esi, 0x14))?;
            mem.set_u32(at(cpu.esi, 8), cpu.ecx)?;
            if cpu.eax != 0 {
                return finish_iterator(cpu, mem);
            }
            let group = mem.u32(at(cpu.esi, 4))?;
            cmp(cpu, group, cpu.ebx);
            mem.set_u32(at(cpu.esi, 8), cpu.ebx)?;
            if group == cpu.ebx {
                return finish_iterator(cpu, mem);
            }
            cpu.ecx = at(cpu.esi, 0x1c);
            mem.call(cpu, GROUP_ITERATOR_NEXT, 0x27_2e51)
        }
        0x27_2e51 => {
            cpu.ecx = cpu.eax;
            test(cpu, cpu.ecx);
            cpu.eax = mem.u32(at(cpu.esi, 0x24))?;
            mem.set_u32(cpu.esi, cpu.eax)?;
            if cpu.ecx == 0 {
                cpu.eax = zero(cpu);
                return finish_iterator(cpu, mem);
            }
            cpu.ecx = cpu.edi;
            mem.call(cpu, SQUAD_ITERATOR_NEW, 0x27_2e63)
        }
        _ => {
            cpu.ecx = mem.u32(cpu.esi)?;
            cpu.eax = zero(cpu);
            cmp(cpu, cpu.ecx, cpu.ebx);
            if cpu.ecx == cpu.ebx {
                return single_actor(cpu, mem);
            }
            next_in_squad(cpu, mem)
        }
    }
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
            .map_err(|_| anyhow::anyhow!("unknown AI script method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate AI script method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len as usize)?) == site.hash,
            "unexpected AI script method at {entry:#x}"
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
