//! Havok base methods: the singletons' replacement and teardown, the file
//! streams, the error reports, the array and map helpers and the string
//! functions, as native Rust. Guest memory is read and written in the retail
//! order, calls run at their retail sites, and registers and flags are left
//! as the original leaves them. State lives in the guest's registers and
//! stack, so each body takes the address it starts or resumes at.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, imul, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use std::cmp::Ordering;
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:havok-base";
pub(crate) const NAME: &str = "Havok base method";

/// The Havok memory manager; `+0x10` allocates, `+0x14` frees.
const MEMORY: u32 = 0x480118;
/// The three replaceable singletons, in the order of their setters.
const SINGLETONS: u32 = 0x480178;
/// The error handler singleton.
const ERROR: u32 = 0x48017c;
/// Whether the base system is up.
const INITIALIZED: u32 = 0x48014c;
/// The direction flag in `eflags`.
const DF: u32 = 0x400;

const REPLACE_STRIDE: u32 = 0x70;
const REPLACE_FIRST: u32 = 0x2d73f0;
const REPLACE_SECOND: u32 = 0x2d7460;
const REPLACE_THIRD: u32 = 0x2d74d0;
const REPLACE_FOURTH: u32 = 0x2d6fe0;
const BASE_QUIT: u32 = 0x2d7dd0;
const CLOSE: u32 = 0x2d7b10;
const SHOW: u32 = 0x2d8080;
const IS_DISABLED: u32 = 0x2d81f0;
const FIND_STRING: u32 = 0x2d8280;
const ERASE: u32 = 0x2d8410;
const FIND_OR_INSERT: u32 = 0x2d8460;
const STRCASECMP: u32 = 0x2d8ce0;
const STRRCHR: u32 = 0x2d8da0;
const MEMCPY: u32 = 0x2d8db0;
const RESERVE: u32 = 0x2d9160;
const RELEASE_REFERENCE: u32 = 0x279740;
const FOPEN: u32 = 0x321b42;
const FCLOSE: u32 = 0x321c71;
const FREAD: u32 = 0x3224dd;
const FSEEK: u32 = 0x3225b8;
const FTELL: u32 = 0x322763;
const FWRITE: u32 = 0x3228bb;
const FFLUSH: u32 = 0x322a67;
const VSNPRINTF: u32 = 0x321980;
const VSPRINTF: u32 = 0x322b81;
const STRNCPY: u32 = 0x3203e0;
const PLATFORM_MESSAGE: u32 = 0x2d8f10;
const PLATFORM_PRINT: u32 = 0x2d9070;

type Step = Result<TransferAbi, GuestFault>;
/// A body from its entry or one of its resume points, named by `pc`.
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Step;

struct Site {
    entry: u32,
    /// The body's length and FNV-1a, so only the retail bytes bind.
    len: usize,
    hash: u64,
    run: Run,
    /// The return addresses of its calls.
    resumes: &'static [u32],
    /// The callees named in the body.
    targets: &'static [u32],
}

const fn site(
    entry: u32,
    len: usize,
    hash: u64,
    run: Run,
    resumes: &'static [u32],
    targets: &'static [u32],
) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resumes,
        targets,
    }
}

// In address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x2d73f0, 101, 0x3c4f3bb2e2a09db0, replace_instance,
        &[0x2d7411, 0x2d7431], &[RELEASE_REFERENCE]),
    site(0x2d7460, 101, 0x903649dd9c8951cb, replace_instance,
        &[0x2d7481, 0x2d74a1], &[RELEASE_REFERENCE]),
    site(0x2d74d0, 101, 0x86008da6f0a74a7f, replace_instance,
        &[0x2d74f1, 0x2d7511], &[RELEASE_REFERENCE]),
    site(0x2d76f0, 36, 0x64ec19710d255f9a, open_console, &[0x2d76ff], &[]),
    site(0x2d7880, 63, 0x49fa0acb0c7a0636, open_reader, &[0x2d78ab], &[FOPEN]),
    site(0x2d78c0, 25, 0xa026edefbf02ef3c, set_mark, &[0x2d78c8], &[]),
    site(0x2d78e0, 12, 0x606715e12af093f3, rewind_to_mark, &[0x2d78eb], &[]),
    site(0x2d78f0, 39, 0x386e523bbef548cb, read, &[0x2d7908], &[FREAD]),
    site(0x2d7920, 12, 0xebdd4288fd2099af, reader_is_ok, &[], &[]),
    site(0x2d7930, 31, 0xf579ec9f40f119b0, seek, &[0x2d7943], &[FSEEK]),
    site(0x2d7950, 13, 0xc88ad2aa6871d265, tell, &[0x2d7959], &[FTELL]),
    site(0x2d7aa0, 48, 0x1fcf17636d071c64, open_writer, &[0x2d7ac4], &[FOPEN]),
    site(0x2d7ad0, 58, 0xb62d32b8b253f3e2, write, &[0x2d7aed, 0x2d7afd], &[FWRITE, CLOSE]),
    site(0x2d7b10, 35, 0xdd46b2fee1993b37, close, &[0x2d7b27], &[FCLOSE]),
    site(0x2d7b40, 15, 0xe6e62734fa258fe8, flush, &[0x2d7b4d], &[FFLUSH]),
    site(0x2d7b50, 17, 0xc384ee63620981e6, writer_is_ok, &[], &[]),
    site(0x2d7b70, 31, 0xfd212f4bdfaa4ea2, seek, &[0x2d7b83], &[FSEEK]),
    site(0x2d7b90, 13, 0x2f27637dd057385a, tell, &[0x2d7b99], &[FTELL]),
    site(0x2d7f00, 55, 0xd86ab05065d1f113, quit,
        &[0x2d7f0e, 0x2d7f15, 0x2d7f1c, 0x2d7f23, 0x2d7f2a],
        &[BASE_QUIT, REPLACE_FIRST, REPLACE_SECOND, REPLACE_THIRD, REPLACE_FOURTH]),
    site(0x2d7f40, 34, 0xdb0e3a6e0c0d83b3, create_dummy, &[0x2d7f4f], &[]),
    site(0x2d7f70, 53, 0x6bb9227e1b6825c4, file_base_name, &[0x2d7f8e], &[STRRCHR]),
    site(0x2d7fb0, 33, 0xe6eed8e55aca4d77, show_string,
        &[0x2d7fc0, 0x2d7fc7, 0x2d7fcd], &[PLATFORM_MESSAGE, PLATFORM_PRINT]),
    site(0x2d7fe0, 70, 0x79acceeea044382c, is_enabled, &[], &[]),
    site(0x2d8030, 71, 0xdc0825ec5f5695d3, report, &[0x2d804f, 0x2d8070], &[IS_DISABLED, SHOW]),
    site(0x2d81f0, 129, 0xf407b422f5bc33b8, is_disabled, &[0x2d8203, 0x2d821c], &[FIND_STRING]),
    site(0x2d8280, 91, 0x944dc7beb5c4d00f, find_string, &[0x2d82b0], &[STRCASECMP]),
    site(0x2d82e0, 71, 0x30d8affcbf6faa9d, report, &[0x2d82ff, 0x2d8320], &[IS_DISABLED, SHOW]),
    site(0x2d8330, 71, 0x8557057404ce420d, report, &[0x2d834f, 0x2d8370], &[IS_DISABLED, SHOW]),
    site(0x2d8380, 132, 0x42c4f1f8a9acc8fd, set_enabled,
        &[0x2d83c4, 0x2d83f8], &[ERASE, FIND_OR_INSERT]),
    site(0x2d8410, 80, 0x512c2a818d57d7fd, erase, &[], &[]),
    site(0x2d8460, 114, 0x69da2af909b892d6, find_or_insert, &[0x2d84ad], &[RESERVE]),
    site(0x2d85a0, 152, 0x1b337bb9a1c014c9, find_or_insert_string,
        &[0x2d85d0, 0x2d8605], &[STRCASECMP, RESERVE]),
    site(0x2d8700, 122, 0xf7a84f6c941008c2, erase_string, &[0x2d8731], &[STRCASECMP]),
    site(0x2d8ca0, 29, 0x265be687affc1f89, snprintf, &[0x2d8cb9], &[VSNPRINTF]),
    site(0x2d8cc0, 24, 0xb868821ae0185490, sprintf, &[0x2d8cd4], &[VSPRINTF]),
    site(0x2d8ce0, 122, 0xa8f5e1a877ef2672, strcasecmp, &[], &[]),
    site(0x2d8d60, 18, 0x34986a762ee907c6, strncpy, &[], &[STRNCPY]),
    site(0x2d8d80, 17, 0x172d17adf306d7c9, strlen, &[], &[]),
    site(0x2d8db0, 31, 0xd8d1711f0954574a, memcpy, &[], &[]),
    site(0x2d8de0, 43, 0x17a33b0a602a2475, memset, &[], &[]),
    site(0x2d8e10, 61, 0x84853782e090d64c, strdup, &[0x2d8e37], &[]),
    site(0x2d8e50, 26, 0x673b71faa987c24a, free_memory, &[0x2d8e68], &[]),
    site(0x2d9160, 98, 0xf9b149bc09c2a276, reserve, &[0x2d917f, 0x2d9195, 0x2d91b8], &[MEMCPY]),
    site(0x2d91d0, 109, 0xe5d327389890efb4, reserve_more,
        &[0x2d91fe, 0x2d9210, 0x2d9233], &[MEMCPY]),
    site(0x378af0, 21, 0xa7c6bd5a1c64f76c, link_initializer, &[], &[]),
];

fn site_at(entry: u32) -> Option<&'static Site> {
    let i = SITES.binary_search_by_key(&entry, |s| s.entry).ok()?;
    Some(&SITES[i])
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES
        .iter()
        .flat_map(|s| s.targets.iter().copied())
        .filter(|&t| site_at(t).is_none())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let site = site_at(entry)
            .ok_or_else(|| anyhow::anyhow!("unknown Havok base method at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate Havok base method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected Havok base method at {entry:#x}"
        );
        let run = site.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            run(entry, cpu, &mut ctx.memory())
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                run(pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

// Memory and flags.

fn esp(cpu: &CpuAbi, offset: u32) -> u32 {
    cpu.esp.wrapping_add(offset)
}

fn stack(cpu: &CpuAbi, mem: &Guest, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(esp(cpu, offset))
}

fn set_half(mem: &mut Guest, addr: u32, value: u32) -> Result<(), GuestFault> {
    mem.write(addr, (value as u16).to_le_bytes())
}

fn set_low(register: &mut u32, value: u32) {
    *register = (*register & 0xffff_ff00) | (value & 0xff);
}

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

fn cmp8(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 8);
}

fn test(cpu: &mut CpuAbi, value: u32) {
    logic_flags(cpu, value);
}

fn test8(cpu: &mut CpuAbi, value: u32) {
    logic_flags(cpu, value as u8 as i8 as u32);
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn sub(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(cpu, a, b, 32);
    a.wrapping_sub(b)
}

fn and(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(cpu, a & b);
    a & b
}

fn zero(cpu: &mut CpuAbi) -> u32 {
    logic_flags(cpu, 0);
    0
}

/// `inc` and `dec` keep CF.
fn keeping_carry(cpu: &mut CpuAbi, f: impl FnOnce(&mut CpuAbi) -> u32) -> u32 {
    let (carry, defined) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    let value = f(cpu);
    cpu.eflags = (cpu.eflags & !1) | carry;
    cpu.eflags_defined = (cpu.eflags_defined & !1) | defined;
    value
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    keeping_carry(cpu, |c| add(c, a, 1))
}

fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    keeping_carry(cpu, |c| sub(c, a, 1))
}

/// The flags of a shift by 2 to 31: AF and OF are undefined, and read 0.
fn shifted(cpu: &mut CpuAbi, value: u32, carry: bool) -> u32 {
    logic_flags(cpu, value);
    cpu.eflags |= u32::from(carry);
    cpu.eflags_defined = (cpu.eflags_defined | 1) & !0x800;
    value
}

/// The distance a string instruction moves its pointers, by DF.
fn step(cpu: &CpuAbi, size: u32) -> u32 {
    if cpu.eflags & DF != 0 {
        size.wrapping_neg()
    } else {
        size
    }
}

/// `rep movs` of `ecx` elements of `N` bytes. The registers count only
/// completed elements, so a fault leaves the progress made.
fn rep_move<const N: usize>(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step = step(cpu, N as u32);
    while cpu.ecx != 0 {
        let element = mem.read::<N>(cpu.esi)?;
        mem.write(cpu.edi, element)?;
        cpu.esi = cpu.esi.wrapping_add(step);
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

/// `rep stos` of `ecx` elements from the low `N` bytes of `eax`.
fn rep_store<const N: usize>(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step = step(cpu, N as u32);
    let mut element = [0; N];
    element.copy_from_slice(&cpu.eax.to_le_bytes()[..N]);
    while cpu.ecx != 0 {
        mem.write(cpu.edi, element)?;
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

// The singletons.

/// Drop the old singleton's reference, deleting it on the last, and store
/// the new one.
fn replace_instance(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let index = (pc - REPLACE_FIRST) / REPLACE_STRIDE;
    let entry = REPLACE_FIRST + index * REPLACE_STRIDE;
    let global = SINGLETONS + index * 4;
    match pc - entry {
        0 => {
            cpu.eax = mem.u32(global)?;
            test(cpu, cpu.eax);
            if cpu.eax == 0 {
                cpu.ecx = stack(cpu, mem, 4)?;
                mem.set_u32(global, cpu.ecx)?;
                return mem.ret(cpu, 0);
            }
            let count = cpu.eax.wrapping_add(6);
            let left = sx16(mem, count)?;
            set_half(mem, count, left.wrapping_sub(1))?;
            keeping_carry(cpu, |c| {
                sub_flags(c, left, 1, 16);
                left.wrapping_sub(1)
            });
            let left = sx16(mem, count)?;
            sub_flags(cpu, left, 0, 16);
            push(cpu, mem, cpu.esi)?;
            cpu.esi = count;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.eax;
            if left as u16 != 0 {
                cpu.edx = stack(cpu, mem, 0xc)?;
                cpu.edi = pop(cpu, mem)?;
                mem.set_u32(global, cpu.edx)?;
                cpu.esi = pop(cpu, mem)?;
                return mem.ret(cpu, 0);
            }
            push(cpu, mem, cpu.edi)?;
            return mem.call(cpu, RELEASE_REFERENCE, entry + 0x21);
        }
        0x21 => {
            cpu.esp = add(cpu, cpu.esp, 4);
            test8(cpu, cpu.eax);
            if cpu.eax & 0xff == 0 {
                cpu.edx = mem.u32(cpu.edi)?;
                push(cpu, mem, 1)?;
                cpu.ecx = cpu.edi;
                let target = mem.u32(cpu.edx)?;
                return mem.call(cpu, target, entry + 0x41);
            }
            cpu.eax = stack(cpu, mem, 0xc)?;
            set_half(mem, cpu.esi, 1)?;
        }
        _ => cpu.eax = stack(cpu, mem, 0xc)?,
    }
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(global, cpu.eax)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn sx16(mem: &Guest, addr: u32) -> Result<u32, GuestFault> {
    Ok(i16::from_le_bytes(mem.read::<2>(addr)?) as u32)
}

/// A new stream object of `size` bytes, with the given table.
fn new_object(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    size: u32,
    resume: u32,
) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(MEMORY)?;
    cpu.eax = mem.u32(cpu.ecx)?;
    push(cpu, mem, size)?;
    push(cpu, mem, 8)?;
    let target = mem.u32(cpu.eax.wrapping_add(0x10))?;
    mem.call(cpu, target, resume)
}

fn init_object(cpu: &CpuAbi, mem: &mut Guest, table: u32) -> Result<(), GuestFault> {
    set_half(mem, cpu.eax.wrapping_add(4), 8)?;
    set_half(mem, cpu.eax.wrapping_add(6), 1)?;
    mem.set_u32(cpu.eax, table)
}

fn open_console(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d76f0 {
        return new_object(cpu, mem, 0x15, 0x2d76ff);
    }
    init_object(cpu, mem, 0x411d3c)?;
    mem.ret(cpu, 4)
}

fn create_dummy(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d7f40 {
        return new_object(cpu, mem, 0x13, 0x2d7f4f);
    }
    init_object(cpu, mem, 0x411d18)?;
    mem.ret(cpu, 0)
}

/// Run the base teardown and drop the singletons, once.
fn quit(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let (target, resume) = match pc {
        0x2d7f00 => {
            let up = u32::from(mem.u8(INITIALIZED)?);
            cmp8(cpu, up, 1);
            if up != 1 {
                cpu.eax = zero(cpu);
                return mem.ret(cpu, 0);
            }
            return mem.call(cpu, BASE_QUIT, 0x2d7f0e);
        }
        0x2d7f0e => (REPLACE_FIRST, 0x2d7f15),
        0x2d7f15 => (REPLACE_SECOND, 0x2d7f1c),
        0x2d7f1c => (REPLACE_THIRD, 0x2d7f23),
        0x2d7f23 => (REPLACE_FOURTH, 0x2d7f2a),
        _ => {
            cpu.esp = add(cpu, cpu.esp, 0x10);
            mem.write(INITIALIZED, [0])?;
            cpu.eax = zero(cpu);
            return mem.ret(cpu, 0);
        }
    };
    push(cpu, mem, 0)?;
    mem.call(cpu, target, resume)
}

fn link_initializer(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(0x480174)?;
    mem.set_u32(0x461dfc, cpu.eax)?;
    mem.set_u32(0x480174, 0x461df8)?;
    mem.ret(cpu, 0)
}

// The file streams.

fn open_reader(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d7880 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx;
        cpu.eax = 1;
        set_half(mem, cpu.esi.wrapping_add(6), cpu.eax)?;
        mem.set_u32(cpu.esi.wrapping_add(8), u32::MAX)?;
        mem.set_u32(cpu.esi, 0x411d5c)?;
        mem.write(cpu.esi.wrapping_add(0x10), [1])?;
        cpu.eax = stack(cpu, mem, 8)?;
        push(cpu, mem, 0x411d58)?;
        push(cpu, mem, cpu.eax)?;
        return mem.call(cpu, FOPEN, 0x2d78ab);
    }
    cpu.esp = add(cpu, cpu.esp, 8);
    test(cpu, cpu.eax);
    mem.set_u32(cpu.esi.wrapping_add(0xc), cpu.eax)?;
    let open = u32::from(cpu.eax != 0);
    set_low(&mut cpu.ecx, open);
    mem.write(cpu.esi.wrapping_add(0x10), [open as u8])?;
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn open_writer(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d7aa0 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx;
        cpu.eax = 1;
        set_half(mem, cpu.esi.wrapping_add(6), cpu.eax)?;
        mem.set_u32(cpu.esi, 0x411d88)?;
        mem.write(cpu.esi.wrapping_add(0xc), [1])?;
        cpu.eax = stack(cpu, mem, 8)?;
        push(cpu, mem, 0x411d84)?;
        push(cpu, mem, cpu.eax)?;
        return mem.call(cpu, FOPEN, 0x2d7ac4);
    }
    mem.set_u32(cpu.esi.wrapping_add(8), cpu.eax)?;
    cpu.esp = add(cpu, cpu.esp, 8);
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn set_mark(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d78c0 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx;
        cpu.eax = mem.u32(cpu.esi)?;
        let target = mem.u32(cpu.eax.wrapping_add(0x24))?;
        return mem.call(cpu, target, 0x2d78c8);
    }
    cpu.ecx = zero(cpu);
    cmp(cpu, cpu.eax, u32::MAX);
    cpu.ecx = u32::from(cpu.eax == u32::MAX);
    mem.set_u32(cpu.esi.wrapping_add(8), cpu.eax)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.eax = cpu.ecx;
    mem.ret(cpu, 4)
}

fn rewind_to_mark(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d78e0 {
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(8))?;
        cpu.eax = mem.u32(cpu.ecx)?;
        push(cpu, mem, 0)?;
        push(cpu, mem, cpu.edx)?;
        let target = mem.u32(cpu.eax.wrapping_add(0x20))?;
        return mem.call(cpu, target, 0x2d78eb);
    }
    mem.ret(cpu, 0)
}

fn read(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d78f0 {
        cpu.edx = stack(cpu, mem, 4)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx;
        cpu.eax = mem.u32(cpu.esi.wrapping_add(0xc))?;
        cpu.ecx = stack(cpu, mem, 0xc)?;
        push(cpu, mem, cpu.eax)?;
        push(cpu, mem, cpu.ecx)?;
        push(cpu, mem, 1)?;
        push(cpu, mem, cpu.edx)?;
        return mem.call(cpu, FREAD, 0x2d7908);
    }
    cpu.esp = add(cpu, cpu.esp, 0x10);
    test(cpu, cpu.eax);
    if cpu.eax as i32 <= 0 {
        mem.write(cpu.esi.wrapping_add(0x10), [0])?;
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn reader_is_ok(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let ok = mem.u8(cpu.ecx.wrapping_add(0x10))?;
    set_low(&mut cpu.ecx, ok.into());
    cpu.eax = stack(cpu, mem, 4)?;
    mem.write(cpu.eax, [ok])?;
    mem.ret(cpu, 4)
}

/// The reader keeps its file at `+0xc`, the writer at `+8`.
fn file_of(entry_or_resume: u32) -> u32 {
    if entry_or_resume < 0x2d7b00 { 0xc } else { 8 }
}

fn seek(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d7930 || pc == 0x2d7b70 {
        cpu.eax = stack(cpu, mem, 8)?;
        cpu.edx = stack(cpu, mem, 4)?;
        push(cpu, mem, cpu.eax)?;
        cpu.eax = mem.u32(cpu.ecx.wrapping_add(file_of(pc)))?;
        push(cpu, mem, cpu.edx)?;
        push(cpu, mem, cpu.eax)?;
        let resume = if pc == 0x2d7930 { 0x2d7943 } else { 0x2d7b83 };
        return mem.call(cpu, FSEEK, resume);
    }
    cpu.esp = add(cpu, cpu.esp, 0xc);
    // neg eax; sbb eax,eax; neg eax
    let failed = u32::from(cpu.eax != 0);
    let mask = failed.wrapping_neg();
    cpu.eax = sub(cpu, 0, mask);
    mem.ret(cpu, 8)
}

fn tell(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d7950 || pc == 0x2d7b90 {
        cpu.eax = mem.u32(cpu.ecx.wrapping_add(file_of(pc)))?;
        push(cpu, mem, cpu.eax)?;
        let resume = if pc == 0x2d7950 { 0x2d7959 } else { 0x2d7b99 };
        return mem.call(cpu, FTELL, resume);
    }
    cpu.esp = add(cpu, cpu.esp, 4);
    mem.ret(cpu, 0)
}

fn write(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2d7ad0 => {
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ecx;
            cpu.eax = mem.u32(cpu.edi.wrapping_add(8))?;
            test(cpu, cpu.eax);
            if cpu.eax == 0 {
                cpu.eax = zero(cpu);
                cpu.edi = pop(cpu, mem)?;
                return mem.ret(cpu, 8);
            }
            cpu.ecx = stack(cpu, mem, 8)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.eax)?;
            cpu.eax = stack(cpu, mem, 0x14)?;
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, 1)?;
            push(cpu, mem, cpu.ecx)?;
            return mem.call(cpu, FWRITE, 0x2d7aed);
        }
        0x2d7aed => {
            cpu.esi = cpu.eax;
            cpu.esp = add(cpu, cpu.esp, 0x10);
            test(cpu, cpu.esi);
            if cpu.esi as i32 <= 0 {
                cpu.ecx = cpu.edi;
                return mem.call(cpu, CLOSE, 0x2d7afd);
            }
        }
        _ => {}
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn close(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d7b10 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx;
        cpu.eax = mem.u32(cpu.esi.wrapping_add(8))?;
        test(cpu, cpu.eax);
        if cpu.eax != 0 {
            let owned = mem.u8(cpu.esi.wrapping_add(0xc))?;
            set_low(&mut cpu.ecx, owned.into());
            test8(cpu, owned.into());
            if owned != 0 {
                push(cpu, mem, cpu.eax)?;
                return mem.call(cpu, FCLOSE, 0x2d7b27);
            }
        }
    } else {
        cpu.esp = add(cpu, cpu.esp, 4);
    }
    mem.set_u32(cpu.esi.wrapping_add(8), 0)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn flush(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d7b40 {
        cpu.eax = mem.u32(cpu.ecx.wrapping_add(8))?;
        test(cpu, cpu.eax);
        if cpu.eax != 0 {
            push(cpu, mem, cpu.eax)?;
            return mem.call(cpu, FFLUSH, 0x2d7b4d);
        }
    } else {
        cpu.ecx = pop(cpu, mem)?;
    }
    mem.ret(cpu, 0)
}

fn writer_is_ok(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(8))?;
    test(cpu, cpu.eax);
    let ok = u32::from(cpu.eax != 0);
    cpu.eax = stack(cpu, mem, 4)?;
    set_low(&mut cpu.ecx, ok);
    mem.write(cpu.eax, [ok as u8])?;
    mem.ret(cpu, 4)
}

// The error reports.

/// The base name after the last of either path separator.
fn file_base_name(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d7f70 {
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = stack(cpu, mem, 0xc)?;
        cpu.esi = zero(cpu);
    } else {
        cpu.esp = add(cpu, cpu.esp, 8);
        test(cpu, cpu.eax);
        if cpu.eax != 0 {
            cpu.edi = cpu.eax.wrapping_add(1);
        }
        cpu.esi = inc(cpu, cpu.esi);
        cmp(cpu, cpu.esi, 2);
        if cpu.esi as i32 >= 2 {
            cpu.eax = cpu.edi;
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            return mem.ret(cpu, 4);
        }
    }
    cpu.eax = mem.u8(cpu.esi.wrapping_add(0x411ddc))? as i8 as u32;
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, cpu.edi)?;
    mem.call(cpu, STRRCHR, 0x2d7f8e)
}

fn show_string(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2d7fb0 => {
            cpu.ecx = mem.u32(ERROR)?;
            cpu.eax = stack(cpu, mem, 4)?;
            cpu.edx = mem.u32(cpu.ecx)?;
            push(cpu, mem, cpu.eax)?;
            let target = mem.u32(cpu.edx.wrapping_add(8))?;
            mem.call(cpu, target, 0x2d7fc0)
        }
        0x2d7fc0 => {
            cpu.ecx = cpu.eax;
            mem.call(cpu, PLATFORM_MESSAGE, 0x2d7fc7)
        }
        0x2d7fc7 => {
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, PLATFORM_PRINT, 0x2d7fcd)
        }
        _ => {
            cpu.ecx = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

/// Walk the pairs of words from `ecx` for the key in `edi`, `eax`
/// counting. The caller has checked the count is positive.
fn pair_index(
    cpu: &mut CpuAbi,
    mem: &Guest,
    limit: impl Fn(&CpuAbi) -> Result<u32, GuestFault>,
) -> Result<bool, GuestFault> {
    loop {
        let key = mem.u32(cpu.ecx)?;
        cmp(cpu, key, cpu.edi);
        if key == cpu.edi {
            return Ok(true);
        }
        cpu.eax = inc(cpu, cpu.eax);
        cpu.ecx = add(cpu, cpu.ecx, 8);
        let end = limit(cpu)?;
        cmp(cpu, cpu.eax, end);
        if cpu.eax as i32 >= end as i32 {
            return Ok(false);
        }
    }
}

/// Write to the flag whether the key has no entry in the map.
fn is_enabled(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x18))?;
    push(cpu, mem, cpu.esi)?;
    cpu.eax = zero(cpu);
    test(cpu, cpu.edx);
    push(cpu, mem, cpu.edi)?;
    let mut found = false;
    if cpu.edx as i32 > 0 {
        cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x14))?;
        cpu.edi = stack(cpu, mem, 0x10)?;
        cpu.ecx = cpu.esi;
        found = pair_index(cpu, mem, |c| Ok(c.edx))?;
    }
    if found {
        cpu.eax = cpu
            .esi
            .wrapping_add(cpu.eax.wrapping_mul(8))
            .wrapping_add(4);
    } else {
        cpu.eax = zero(cpu);
    }
    test(cpu, cpu.eax);
    let missing = u32::from(cpu.eax == 0);
    cpu.eax = stack(cpu, mem, 0xc)?;
    cpu.edi = pop(cpu, mem)?;
    set_low(&mut cpu.ecx, missing);
    cpu.esi = pop(cpu, mem)?;
    mem.write(cpu.eax, [missing as u8])?;
    mem.ret(cpu, 8)
}

/// Ask the handler for its group, then look up the group or the message.
fn is_disabled(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2d81f0 => {
            cpu.esp = sub(cpu, cpu.esp, 8);
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.ecx = stack(cpu, mem, 0x14)?;
            cpu.eax = mem.u32(cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = cpu.esi;
            let target = mem.u32(cpu.eax.wrapping_add(0x34))?;
            return mem.call(cpu, target, 0x2d8203);
        }
        0x2d8203 => {
            cpu.edx = stack(cpu, mem, 0x1c)?;
            mem.set_u32(esp(cpu, 8), cpu.eax)?;
            cpu.eax = esp(cpu, 8);
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = cpu.esi.wrapping_add(8);
            mem.set_u32(esp(cpu, 0x10), cpu.edx)?;
            return mem.call(cpu, FIND_STRING, 0x2d821c);
        }
        _ => {}
    }
    test(cpu, cpu.eax);
    let mut disabled = cpu.eax != 0;
    if !disabled {
        cpu.edx = mem.u32(cpu.esi.wrapping_add(0x18))?;
        test(cpu, cpu.edx);
        if cpu.edx as i32 > 0 {
            cpu.esi = mem.u32(cpu.esi.wrapping_add(0x14))?;
            cpu.edi = stack(cpu, mem, 0x20)?;
            cpu.ecx = cpu.esi;
            if pair_index(cpu, mem, |c| Ok(c.edx))? {
                cpu.eax = cpu
                    .esi
                    .wrapping_add(cpu.eax.wrapping_mul(8))
                    .wrapping_add(4);
                test(cpu, cpu.eax);
                disabled = cpu.eax != 0;
            }
        }
    }
    cpu.eax = stack(cpu, mem, 0x14)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.write(cpu.eax, [u8::from(disabled)])?;
    cpu.esp = add(cpu, cpu.esp, 8);
    mem.ret(cpu, 0x10)
}

/// Assert, error and warning: show the message unless it is disabled.
fn report(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let entry = match pc {
        0x2d8030..0x2d8077 => 0x2d8030,
        0x2d82e0..0x2d8327 => 0x2d82e0,
        _ => 0x2d8330,
    };
    let (kind, flag) = match entry {
        0x2d8030 => (2, 1),
        0x2d82e0 => (0, 1),
        _ => (3, 0),
    };
    if pc == entry {
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = stack(cpu, mem, 0x18)?;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = stack(cpu, mem, 0x18)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = stack(cpu, mem, 0x18)?;
        push(cpu, mem, cpu.edi)?;
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.ebp)?;
        cpu.eax = esp(cpu, 0x24);
        push(cpu, mem, cpu.eax)?;
        cpu.esi = cpu.ecx;
        return mem.call(cpu, IS_DISABLED, entry + 0x1f);
    }
    if pc == entry + 0x1f {
        let disabled = u32::from(mem.u8(cpu.eax)?);
        cmp8(cpu, disabled, 0);
        if disabled == 0 {
            cpu.edx = stack(cpu, mem, 0x14)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = stack(cpu, mem, 0x20)?;
            cpu.eax = cpu.esp;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, cpu.edx)?;
            push(cpu, mem, kind)?;
            cpu.ecx = cpu.esi;
            mem.write(cpu.eax, [flag])?;
            return mem.call(cpu, SHOW, entry + 0x40);
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0x14)
}

// Arrays and maps: data, size, capacity and flags.

/// Disable or enable a message id: an entry in the map disables it.
fn set_enabled(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2d8380 => {
            let enable = mem.u8(esp(cpu, 8))?;
            set_low(&mut cpu.eax, enable.into());
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x18))?;
            cpu.ecx = add(cpu, cpu.ecx, 0x14);
            test8(cpu, enable.into());
            push(cpu, mem, cpu.edi)?;
            cpu.eax = zero(cpu);
            test(cpu, cpu.esi);
            let mut found = false;
            if cpu.esi as i32 > 0 {
                cpu.edi = mem.u32(cpu.ecx)?;
                cpu.ebx = stack(cpu, mem, 0x10)?;
                cpu.edx = cpu.edi;
                found = loop {
                    let key = mem.u32(cpu.edx)?;
                    cmp(cpu, key, cpu.ebx);
                    if key == cpu.ebx {
                        break true;
                    }
                    cpu.eax = inc(cpu, cpu.eax);
                    cpu.edx = add(cpu, cpu.edx, 8);
                    cmp(cpu, cpu.eax, cpu.esi);
                    if cpu.eax as i32 >= cpu.esi as i32 {
                        break false;
                    }
                };
            }
            if found {
                cpu.eax = cpu
                    .edi
                    .wrapping_add(cpu.eax.wrapping_mul(8))
                    .wrapping_add(4);
                test(cpu, cpu.eax);
                found = cpu.eax != 0;
            }
            if enable != 0 && found {
                cpu.eax = esp(cpu, 0x10);
                push(cpu, mem, cpu.eax)?;
                return mem.call(cpu, ERASE, 0x2d83c4);
            }
            if enable == 0 && !found {
                cpu.edx = esp(cpu, 0x10);
                push(cpu, mem, cpu.edx)?;
                return mem.call(cpu, FIND_OR_INSERT, 0x2d83f8);
            }
        }
        0x2d83f8 => mem.set_u32(cpu.eax, 1)?,
        _ => {}
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// Remove the last pair with the key, moving the final pair into its place.
fn erase(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(4))?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.eax.wrapping_sub(1);
    cpu.eax = cpu.edi;
    test(cpu, cpu.eax);
    let mut found = false;
    if cpu.eax as i32 >= 0 {
        cpu.esi = stack(cpu, mem, 0x10)?;
        cpu.edx = mem.u32(cpu.ecx)?;
        cpu.ebx = mem.u32(cpu.esi)?;
        cpu.esi = cpu.edx.wrapping_add(cpu.eax.wrapping_mul(8));
        found = loop {
            let key = mem.u32(cpu.esi)?;
            cmp(cpu, key, cpu.ebx);
            if key == cpu.ebx {
                break true;
            }
            cpu.eax = dec(cpu, cpu.eax);
            cpu.esi = sub(cpu, cpu.esi, 8);
            test(cpu, cpu.eax);
            if (cpu.eax as i32) < 0 {
                break false;
            }
        };
    }
    if found {
        mem.set_u32(cpu.ecx.wrapping_add(4), cpu.edi)?;
        let last = cpu.edx.wrapping_add(cpu.edi.wrapping_mul(8));
        let at = cpu.edx.wrapping_add(cpu.eax.wrapping_mul(8));
        cpu.ecx = mem.u32(last)?;
        mem.set_u32(at, cpu.ecx)?;
        cpu.ecx = mem.u32(last.wrapping_add(4))?;
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        mem.set_u32(at.wrapping_add(4), cpu.ecx)?;
        cpu.eax = zero(cpu);
    } else {
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.eax = 1;
    }
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// Whether the array of `count` needs growing; then push the growth call.
/// `ebx` is the size and `edi` becomes the new one.
fn grow(cpu: &mut CpuAbi, mem: &mut Guest, size: u32) -> Result<bool, GuestFault> {
    cpu.eax = mem.u32(cpu.esi.wrapping_add(8))?;
    cpu.edi = cpu.ebx.wrapping_add(1);
    cpu.eax = and(cpu, cpu.eax, 0x7fff_ffff);
    cmp(cpu, cpu.eax, cpu.edi);
    if cpu.eax as i32 >= cpu.edi as i32 {
        return Ok(false);
    }
    cpu.eax = add(cpu, cpu.eax, cpu.eax);
    cmp(cpu, cpu.edi, cpu.eax);
    if (cpu.edi as i32) >= cpu.eax as i32 {
        cpu.eax = cpu.edi;
    }
    push(cpu, mem, size)?;
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, cpu.esi)?;
    Ok(true)
}

/// The value slot of the key's pair, appending the pair if it is new.
fn find_or_insert(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d8460 {
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = stack(cpu, mem, 0xc)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx;
        cpu.ebx = mem.u32(cpu.esi.wrapping_add(4))?;
        cpu.eax = zero(cpu);
        test(cpu, cpu.ebx);
        push(cpu, mem, cpu.edi)?;
        if cpu.ebx as i32 > 0 {
            cpu.edx = mem.u32(cpu.esi)?;
            cpu.edi = mem.u32(cpu.ebp)?;
            cpu.ecx = cpu.edx;
            let size = cpu.esi.wrapping_add(4);
            if pair_index(cpu, mem, |_| mem.u32(size))? {
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                cpu.ebp = pop(cpu, mem)?;
                cpu.eax = cpu
                    .edx
                    .wrapping_add(cpu.eax.wrapping_mul(8))
                    .wrapping_add(4);
                cpu.ebx = pop(cpu, mem)?;
                return mem.ret(cpu, 4);
            }
        }
        if grow(cpu, mem, 8)? {
            return mem.call(cpu, RESERVE, 0x2d84ad);
        }
    } else {
        cpu.esp = add(cpu, cpu.esp, 0xc);
    }
    cpu.eax = mem.u32(cpu.esi)?;
    mem.set_u32(cpu.esi.wrapping_add(4), cpu.edi)?;
    cpu.ecx = mem.u32(cpu.ebp)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.eax = cpu.eax.wrapping_add(cpu.ebx.wrapping_mul(8));
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.set_u32(cpu.eax, cpu.ecx)?;
    cpu.eax = add(cpu, cpu.eax, 4);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// Compare the entry at `eax + offset` with the key at `ebp`: the hash, then
/// the string. Returns whether the call was made.
fn compare_entry(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    offset: u32,
    resume: u32,
) -> Result<Option<TransferAbi>, GuestFault> {
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(offset).wrapping_add(4))?;
    cpu.edx = mem.u32(cpu.ebp.wrapping_add(4))?;
    cpu.eax = add(cpu, cpu.eax, offset);
    cmp(cpu, cpu.ecx, cpu.edx);
    if cpu.ecx != cpu.edx {
        return Ok(None);
    }
    cpu.edx = mem.u32(cpu.ebp)?;
    cpu.eax = mem.u32(cpu.eax)?;
    push(cpu, mem, cpu.edx)?;
    push(cpu, mem, cpu.eax)?;
    mem.call(cpu, STRCASECMP, resume).map(Some)
}

/// Whether the comparison just returned a match.
fn matched(cpu: &mut CpuAbi) -> bool {
    cpu.esp = add(cpu, cpu.esp, 8);
    test(cpu, cpu.eax);
    cpu.eax == 0
}

/// The value slot of entry `index` of twelve bytes each.
fn string_value(cpu: &mut CpuAbi, index: u32) {
    cpu.ecx = index.wrapping_add(index.wrapping_mul(2));
    cpu.eax = cpu
        .edx
        .wrapping_add(cpu.ecx.wrapping_mul(4))
        .wrapping_add(8);
}

fn find_string(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let mut resumed = pc != 0x2d8280;
    let mut search = true;
    if !resumed {
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.ebp)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx;
        cpu.eax = mem.u32(cpu.esi.wrapping_add(4))?;
        cpu.ebx = zero(cpu);
        test(cpu, cpu.eax);
        push(cpu, mem, cpu.edi)?;
        search = cpu.eax as i32 > 0;
        if search {
            cpu.ebp = stack(cpu, mem, 0x14)?;
            cpu.edi = zero(cpu);
        }
    } else if matched(cpu) {
        cpu.edx = mem.u32(cpu.esi)?;
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        string_value(cpu, cpu.ebx);
        cpu.ebp = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        return mem.ret(cpu, 4);
    }
    while search {
        if !resumed {
            cpu.eax = mem.u32(cpu.esi)?;
            if let Some(call) = compare_entry(cpu, mem, cpu.edi, 0x2d82b0)? {
                return Ok(call);
            }
        }
        resumed = false;
        cpu.eax = mem.u32(cpu.esi.wrapping_add(4))?;
        cpu.ebx = inc(cpu, cpu.ebx);
        cpu.edi = add(cpu, cpu.edi, 0xc);
        cmp(cpu, cpu.ebx, cpu.eax);
        search = (cpu.ebx as i32) < cpu.eax as i32;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = zero(cpu);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// The value slot of the string's entry, appending the entry if it is new.
fn find_or_insert_string(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != 0x2d8605 {
        let mut resumed = pc == 0x2d85d0;
        let mut search = true;
        if !resumed {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = stack(cpu, mem, 0xc)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.eax = mem.u32(cpu.esi.wrapping_add(4))?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = zero(cpu);
            test(cpu, cpu.eax);
            search = cpu.eax as i32 > 0;
            if search {
                cpu.ebx = zero(cpu);
            }
        } else if matched(cpu) {
            cpu.edx = mem.u32(cpu.esi)?;
            string_value(cpu, cpu.edi);
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            return mem.ret(cpu, 4);
        }
        while search {
            if !resumed {
                cpu.eax = mem.u32(cpu.esi)?;
                if let Some(call) = compare_entry(cpu, mem, cpu.ebx, 0x2d85d0)? {
                    return Ok(call);
                }
            }
            resumed = false;
            cpu.eax = mem.u32(cpu.esi.wrapping_add(4))?;
            cpu.edi = inc(cpu, cpu.edi);
            cpu.ebx = add(cpu, cpu.ebx, 0xc);
            cmp(cpu, cpu.edi, cpu.eax);
            search = (cpu.edi as i32) < cpu.eax as i32;
        }
        cpu.ebx = mem.u32(cpu.esi.wrapping_add(4))?;
        if grow(cpu, mem, 0xc)? {
            return mem.call(cpu, RESERVE, 0x2d8605);
        }
    } else {
        cpu.esp = add(cpu, cpu.esp, 0xc);
    }
    cpu.ecx = mem.u32(cpu.esi)?;
    mem.set_u32(cpu.esi.wrapping_add(4), cpu.edi)?;
    cpu.edx = mem.u32(cpu.ebp)?;
    cpu.eax = cpu.ebx.wrapping_add(cpu.ebx.wrapping_mul(2));
    cpu.eax = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4));
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(cpu.eax, cpu.edx)?;
    cpu.ecx = mem.u32(cpu.ebp.wrapping_add(4))?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.set_u32(cpu.eax.wrapping_add(4), cpu.ecx)?;
    cpu.eax = add(cpu, cpu.eax, 8);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// Remove the last entry with the string, moving the final one into place.
fn erase_string(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let mut resumed = pc != 0x2d8700;
    let mut search = true;
    if !resumed {
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.ebp)?;
        push(cpu, mem, cpu.esi)?;
        cpu.ebx = cpu.ecx;
        cpu.esi = mem.u32(cpu.ebx.wrapping_add(4))?;
        cpu.esi = dec(cpu, cpu.esi);
        push(cpu, mem, cpu.edi)?;
        search = cpu.esi as i32 >= 0;
        if search {
            cpu.ebp = stack(cpu, mem, 0x14)?;
            cpu.edi = cpu.esi.wrapping_add(cpu.esi.wrapping_mul(2));
            let carry = cpu.edi & 0x4000_0000 != 0;
            cpu.edi = shifted(cpu, cpu.edi << 2, carry);
        }
    } else if matched(cpu) {
        cpu.eax = mem.u32(cpu.ebx.wrapping_add(4))?;
        cpu.eax = dec(cpu, cpu.eax);
        mem.set_u32(cpu.ebx.wrapping_add(4), cpu.eax)?;
        cpu.ebx = mem.u32(cpu.ebx)?;
        cpu.ecx = cpu.eax.wrapping_add(cpu.eax.wrapping_mul(2));
        cpu.edx = cpu.ebx.wrapping_add(cpu.ecx.wrapping_mul(4));
        cpu.eax = cpu.esi.wrapping_add(cpu.esi.wrapping_mul(2));
        cpu.ecx = cpu.ebx.wrapping_add(cpu.eax.wrapping_mul(4));
        cpu.eax = mem.u32(cpu.edx)?;
        mem.set_u32(cpu.ecx, cpu.eax)?;
        cpu.eax = mem.u32(cpu.edx.wrapping_add(4))?;
        cpu.edi = pop(cpu, mem)?;
        mem.set_u32(cpu.ecx.wrapping_add(4), cpu.eax)?;
        cpu.edx = mem.u32(cpu.edx.wrapping_add(8))?;
        cpu.esi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
        mem.set_u32(cpu.ecx.wrapping_add(8), cpu.edx)?;
        cpu.eax = zero(cpu);
        cpu.ebx = pop(cpu, mem)?;
        return mem.ret(cpu, 4);
    }
    while search {
        if !resumed {
            cpu.eax = mem.u32(cpu.ebx)?;
            if let Some(call) = compare_entry(cpu, mem, cpu.edi, 0x2d8731)? {
                return Ok(call);
            }
        }
        resumed = false;
        cpu.esi = dec(cpu, cpu.esi);
        cpu.edi = sub(cpu, cpu.edi, 0xc);
        test(cpu, cpu.esi);
        search = cpu.esi as i32 >= 0;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = 1;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// Move the array at `esi`, of `ebx`-byte elements, into the block just
/// allocated, then free the old one if the array owns it.
fn relocate(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Step {
    cpu.ecx = mem.u32(cpu.esi)?;
    cpu.edi = cpu.eax;
    cpu.eax = mem.u32(cpu.esi.wrapping_add(4))?;
    cpu.eax = imul(cpu, cpu.eax, cpu.ebx);
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.edi)?;
    mem.call(cpu, MEMCPY, resume)
}

/// After the copy: free an owned block, else store the new one at once.
/// The capacity word's sign bit marks memory the array does not own.
fn release(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Step {
    cpu.eax = mem.u32(cpu.esi.wrapping_add(8))?;
    cpu.esp = add(cpu, cpu.esp, 0xc);
    test(cpu, cpu.eax);
    if (cpu.eax as i32) < 0 {
        return store(cpu, mem);
    }
    cpu.ecx = mem.u32(MEMORY)?;
    cpu.edx = mem.u32(cpu.ecx)?;
    cpu.eax = and(cpu, cpu.eax, 0x7fff_ffff);
    cpu.eax = imul(cpu, cpu.eax, cpu.ebx);
    push(cpu, mem, 0x12)?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = mem.u32(cpu.esi)?;
    push(cpu, mem, cpu.eax)?;
    let target = mem.u32(cpu.edx.wrapping_add(0x14))?;
    mem.call(cpu, target, resume)
}

fn store(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    mem.set_u32(cpu.esi, cpu.edi)?;
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(cpu.esi.wrapping_add(8), cpu.ebp)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Allocate `ebp` elements of `ebx` bytes.
fn allocate(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Step {
    cpu.edx = cpu.ebp;
    cpu.edx = imul(cpu, cpu.edx, cpu.ebx);
    push(cpu, mem, 0x12)?;
    push(cpu, mem, cpu.edx)?;
    let target = mem.u32(cpu.eax.wrapping_add(0x10))?;
    mem.call(cpu, target, resume)
}

fn reserve(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2d9160 => {
            cpu.ecx = mem.u32(MEMORY)?;
            cpu.eax = mem.u32(cpu.ecx)?;
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = stack(cpu, mem, 0x10)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = stack(cpu, mem, 0x10)?;
            cpu.edx = cpu.ebp;
            cpu.edx = imul(cpu, cpu.edx, cpu.ebx);
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, 0x12)?;
            push(cpu, mem, cpu.edx)?;
            let target = mem.u32(cpu.eax.wrapping_add(0x10))?;
            mem.call(cpu, target, 0x2d917f)
        }
        0x2d917f => {
            cpu.esi = stack(cpu, mem, 0x14)?;
            relocate(cpu, mem, 0x2d9195)
        }
        0x2d9195 => release(cpu, mem, 0x2d91b8),
        _ => store(cpu, mem),
    }
}

fn reserve_more(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2d91d0 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = stack(cpu, mem, 0x10)?;
            cpu.eax = mem.u32(cpu.esi.wrapping_add(4))?;
            test(cpu, cpu.eax);
            push(cpu, mem, cpu.edi)?;
            cpu.ebp = cpu.eax.wrapping_add(cpu.eax);
            if cpu.eax == 0 {
                cpu.ebp = 1;
            }
            cpu.ebx = stack(cpu, mem, 0x18)?;
            cpu.ecx = mem.u32(MEMORY)?;
            cpu.eax = mem.u32(cpu.ecx)?;
            allocate(cpu, mem, 0x2d91fe)
        }
        0x2d91fe => relocate(cpu, mem, 0x2d9210),
        0x2d9210 => release(cpu, mem, 0x2d9233),
        _ => store(cpu, mem),
    }
}

// Strings and memory.

fn snprintf(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d8ca0 {
        cpu.ecx = stack(cpu, mem, 0xc)?;
        cpu.edx = stack(cpu, mem, 8)?;
        cpu.eax = esp(cpu, 0x10);
        push(cpu, mem, cpu.eax)?;
        cpu.eax = stack(cpu, mem, 8)?;
        push(cpu, mem, cpu.ecx)?;
        push(cpu, mem, cpu.edx)?;
        push(cpu, mem, cpu.eax)?;
        return mem.call(cpu, VSNPRINTF, 0x2d8cb9);
    }
    cpu.esp = add(cpu, cpu.esp, 0x10);
    mem.ret(cpu, 0)
}

fn sprintf(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d8cc0 {
        cpu.ecx = stack(cpu, mem, 8)?;
        cpu.edx = stack(cpu, mem, 4)?;
        cpu.eax = esp(cpu, 0xc);
        push(cpu, mem, cpu.eax)?;
        push(cpu, mem, cpu.ecx)?;
        push(cpu, mem, cpu.edx)?;
        return mem.call(cpu, VSPRINTF, 0x2d8cd4);
    }
    cpu.esp = add(cpu, cpu.esp, 0xc);
    mem.ret(cpu, 0)
}

/// `cmp r8,'A'; jl; cmp r8,'Z'; jg` with signed bytes, then `add r8,20h`.
fn lower(cpu: &mut CpuAbi, byte: u32) -> u32 {
    cmp8(cpu, byte, 0x41);
    if (byte as i8) < 0x41 {
        return byte;
    }
    cmp8(cpu, byte, 0x5a);
    if byte as i8 > 0x5a {
        return byte;
    }
    // A read can fault before the next compare, so these flags show.
    let lowered = byte + 0x20;
    logic_flags(cpu, lowered);
    cpu.eflags = (cpu.eflags & !0x10) | ((byte ^ 0x20 ^ lowered) & 0x10);
    cpu.eflags_defined |= 0x10;
    lowered
}

fn strcasecmp(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = stack(cpu, mem, 8)?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = stack(cpu, mem, 0x10)?;
    cpu.esi = cpu.eax;
    cpu.edi = sub(cpu, cpu.edi, cpu.eax);
    let result = loop {
        let a = u32::from(mem.u8(cpu.edi.wrapping_add(cpu.esi))?);
        set_low(&mut cpu.eax, a);
        test8(cpu, a);
        if a == 0 {
            let b = u32::from(mem.u8(cpu.esi)?);
            cmp8(cpu, b, 0);
            if b == 0 {
                break Ordering::Equal;
            }
        }
        let low_a = lower(cpu, a);
        set_low(&mut cpu.ebx, low_a);
        let b = u32::from(mem.u8(cpu.esi)?);
        set_low(&mut cpu.ecx, b);
        let low_b = lower(cpu, b);
        set_low(&mut cpu.edx, low_b);
        cmp8(cpu, low_a, low_b);
        if (low_a as i8) < low_b as i8 {
            break Ordering::Less;
        }
        let again_a = lower(cpu, a);
        set_low(&mut cpu.eax, again_a);
        let again_b = lower(cpu, b);
        set_low(&mut cpu.ecx, again_b);
        cmp8(cpu, again_a, again_b);
        if again_a as i8 > again_b as i8 {
            break Ordering::Greater;
        }
        cpu.esi = inc(cpu, cpu.esi);
    };
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    match result {
        Ordering::Equal => cpu.eax = zero(cpu),
        Ordering::Less => {
            logic_flags(cpu, u32::MAX);
            cpu.eax = u32::MAX;
        }
        Ordering::Greater => cpu.eax = 1,
    }
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// A zero length copies nothing; else tail-jump to the C library's copy.
fn strncpy(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = stack(cpu, mem, 0xc)?;
    test(cpu, cpu.eax);
    if cpu.eax == 0 {
        return mem.ret(cpu, 0);
    }
    mem.set_u32(esp(cpu, 0xc), cpu.eax)?;
    Ok(TransferAbi::jump(STRNCPY))
}

/// `mov r8,[from]; inc from; test r8,r8` to the NUL, the byte in `register`.
fn scan(
    cpu: &mut CpuAbi,
    mem: &Guest,
    from: fn(&mut CpuAbi) -> &mut u32,
    register: fn(&mut CpuAbi) -> &mut u32,
) -> Result<(), GuestFault> {
    loop {
        let byte = u32::from(mem.u8(*from(cpu))?);
        set_low(register(cpu), byte);
        let at = *from(cpu);
        let next = inc(cpu, at);
        *from(cpu) = next;
        test8(cpu, byte);
        if byte == 0 {
            return Ok(());
        }
    }
}

fn strlen(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = stack(cpu, mem, 4)?;
    cpu.edx = cpu.eax.wrapping_add(1);
    scan(cpu, mem, |c| &mut c.eax, |c| &mut c.ecx)?;
    cpu.eax = sub(cpu, cpu.eax, cpu.edx);
    mem.ret(cpu, 0)
}

fn memcpy(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = stack(cpu, mem, 0xc)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = stack(cpu, mem, 0xc)?;
    cpu.eax = cpu.ecx;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = stack(cpu, mem, 0xc)?;
    let carry = cpu.ecx & 2 != 0;
    cpu.ecx = shifted(cpu, cpu.ecx >> 2, carry);
    rep_move::<4>(cpu, mem)?;
    cpu.ecx = cpu.eax;
    cpu.ecx = and(cpu, cpu.ecx, 3);
    rep_move::<1>(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn memset(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let value = u32::from(mem.u8(esp(cpu, 8))?);
    set_low(&mut cpu.eax, value);
    cpu.ecx = stack(cpu, mem, 0xc)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = (cpu.ebx & 0xffff_0000) | (value * 0x101);
    cpu.edx = cpu.ecx;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = stack(cpu, mem, 0xc)?;
    let carry = cpu.ecx & 2 != 0;
    cpu.ecx = shifted(cpu, cpu.ecx >> 2, carry);
    cpu.eax = cpu.ebx;
    let carry = cpu.eax & 0x1_0000 != 0;
    cpu.eax = shifted(cpu, cpu.eax << 16, carry);
    cpu.eax = (cpu.eax & 0xffff_0000) | (cpu.ebx & 0xffff);
    rep_store::<4>(cpu, mem)?;
    cpu.ecx = cpu.edx;
    cpu.ecx = and(cpu, cpu.ecx, 3);
    rep_store::<1>(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn strdup(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d8e10 {
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = stack(cpu, mem, 0xc)?;
        cpu.eax = cpu.edi;
        cpu.edx = cpu.eax.wrapping_add(1);
        scan(cpu, mem, |c| &mut c.eax, |c| &mut c.ecx)?;
        cpu.ecx = mem.u32(MEMORY)?;
        cpu.eax = sub(cpu, cpu.eax, cpu.edx);
        cpu.edx = mem.u32(cpu.ecx)?;
        push(cpu, mem, 0x11)?;
        cpu.eax = inc(cpu, cpu.eax);
        push(cpu, mem, cpu.eax)?;
        let target = mem.u32(cpu.edx)?;
        return mem.call(cpu, target, 0x2d8e37);
    }
    cpu.esi = cpu.eax;
    cpu.ecx = cpu.edi;
    cpu.esi = sub(cpu, cpu.esi, cpu.edi);
    loop {
        let byte = u32::from(mem.u8(cpu.ecx)?);
        set_low(&mut cpu.edx, byte);
        mem.write(cpu.esi.wrapping_add(cpu.ecx), [byte as u8])?;
        cpu.ecx = inc(cpu, cpu.ecx);
        test8(cpu, byte);
        if byte == 0 {
            break;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Free a string block: its size word plus the header.
fn free_memory(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d8e50 {
        push(cpu, mem, cpu.esi)?;
        cpu.eax = cpu.ecx;
        cpu.esi = mem.u32(cpu.eax.wrapping_add(4))?;
        cpu.ecx = mem.u32(MEMORY)?;
        cpu.edx = mem.u32(cpu.ecx)?;
        push(cpu, mem, 0x11)?;
        cpu.esi = add(cpu, cpu.esi, 0xd);
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.eax)?;
        let target = mem.u32(cpu.edx.wrapping_add(0x14))?;
        return mem.call(cpu, target, 0x2d8e68);
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

#[cfg(test)]
mod tests;
