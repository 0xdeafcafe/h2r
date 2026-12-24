//! Object lifecycle methods that call into the rest of the engine, as native
//! Rust: activation, reset, garbage release, child creation, attachments,
//! simulation links, definition prediction and their small setters. Every
//! callee runs at its original call and return site, guest memory is read
//! and written in the retail order, and registers and flags are left as the
//! original leaves them. See docs/recompiler/emit/lift-pruning.md.
//!
//! Each method takes the address it starts or resumes at. Its state lives in
//! the guest's registers and stack, as in the original.

use crate::callback_abi::{fnv64 as fnv1a, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{
    CpuAbi, Dispatch, Guest, GuestFault, TransferAbi,
    guest::{Access, FaultReason},
};
use xbe::Xbe;

mod attach;
mod world;

pub(crate) const FEATURE: &str = "host:object-method";
pub(crate) const NAME: &str = "Object method";

/// The object header table: 12-byte entries from the pointer at `+0x44`.
const OBJECTS: u32 = 0x4e0300;
/// The loaded tags: 16-byte entries, the definition at `+8`.
const TAGS: u32 = 0x4e3b44;
const GAME_TIME: u32 = 0x510c54;
const ITERATOR_NEXT: u32 = 0x0baeb0;
/// A handle indexes 16 bits, so a longer sibling list is a cycle.
const MAX_OBJECTS: u32 = 0x1_0000;

type Step = Result<TransferAbi, GuestFault>;

struct Site {
    entry: u32,
    /// The body's length and FNV-1a, so only the retail bytes bind.
    len: usize,
    hash: u64,
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
    /// The return addresses of its calls.
    resumes: &'static [u32],
    /// The callees named in the body.
    targets: &'static [u32],
}

const fn site(
    entry: u32,
    len: usize,
    hash: u64,
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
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
    // Its callees are the object types' own tables.
    site(0x0b68c0, 269, 0xc25fc08f07d3591d, world::dispose,
        &[0x0b68d8, 0x0b68f1, 0x0b6949, 0x0b6969], &[]),
    site(0x0b6d60, 135, 0x61c05d2fb6f5e665, world::should_be_active,
        &[0x0b6daf], &[0x108d30]),
    site(0x0b6df0, 281, 0xaecd26a1e6e4e25c, world::activation,
        &[0x0b6e5f, 0x0b6eb0, 0x0b6ec6, 0x0b6ed1, 0x0b6ef9, 0x0b6f04],
        &[0x0b6d60, 0x0b8540, 0x0b7300, 0x1c5040, 0x0b7290, 0x1c4fc0]),
    site(0x0b73b0, 116, 0xf2d66d43509ea7b6, world::reset,
        &[0x0b73bf, 0x0b73c7, 0x0b73f1, 0x0b73f8, 0x0b7401, 0x0b7406, 0x0b740d, 0x0b7412, 0x0b7418, 0x0b741d],
        &[0x0b77d0, 0x0b9b90, 0x146bf0, 0x1c37f0, 0x278f00, 0x1091b0, 0x1c35f0]),
    site(0x0b9d70, 86, 0xb0b99763e12041f4, set_shadowless, &[], &[]),
    site(0x0bae80, 39, 0x6794187c0fdab0aa, iterator_begin, &[], &[]),
    site(0x0bb780, 43, 0x3c6aaf4c8cdb193d, attach::simulation_entity,
        &[0x0bb7a7], &[0x108e10]),
    site(0x0bb7b0, 50, 0x82b0866b49ee7ddc, attach::detach_simulation_entity,
        &[0x0bb7ce], &[0x108e80]),
    site(0x0bb7f0, 132, 0xeed4ceb434996c9d, attach::detach_all_from_simulation,
        &[0x0bb81d, 0x0bb84e, 0x0bb865], &[ITERATOR_NEXT, 0x108e80]),
    site(0x0bb8f0, 85, 0xccb43d9dad33b416, attach::deleted_player,
        &[0x0bb91c, 0x0bb92e, 0x0bb938], &[ITERATOR_NEXT, 0x108f60]),
    site(0x0bbe00, 86, 0x75e565bfe528e18d, attach::predict_definition,
        &[0x0bbe33, 0x0bbe52], &[0x16e5e0]),
    site(0x0bbe60, 45, 0x2ff4dd1e9dc1d4d8, attach::predict_definition_all,
        &[0x0bbe8b], &[0x16e5e0]),
    site(0x0bbe90, 45, 0x01f5a0f55be400f9, attach::predict_definition_low,
        &[0x0bbebb], &[0x16e5e0]),
    site(0x0bbec0, 113, 0xcd988602dd65208b, attach::predict_object,
        &[0x0bbef0, 0x0bbf1f], &[0x0bbe00, 0x0bbec0]),
    site(0x0be760, 333, 0x3b8c2157b1cad9fa, attach::create_children,
        &[0x0be837, 0x0be842, 0x0be84c, 0x0be876],
        &[0x0b7930, 0x0b9dd0, 0x0b7b40, 0x0b8ee0]),
    // With its four-entry jump table.
    site(0x0beca0, 440, 0x1f4d25149a6a5f2c, attach::new_attachments,
        &[0x0bedbe, 0x0beddb, 0x0bee03, 0x0bee11],
        &[0x0c0230, 0x188f90, 0x1766b0, 0x17bab0]),
    site(0x0bf2c0, 159, 0x9b1f1c7ddcb3fc4e, world::garbage_release,
        &[0x0bf321, 0x0bf334, 0x0bf33c, 0x0bf344],
        &[0x0bba80, 0x0bb950, 0x0b83b0, 0x0b8460]),
    site(0x0bf360, 18, 0x94f893196213b172, world::garbage_compact,
        &[0x0bf36c], &[0x18e470]),
    site(0x0bf890, 89, 0x1e7c1e628172f6e1, attach::set_region_states,
        &[0x0bf8de], &[0x0ba6f0]),
    site(0x0bf8f0, 86, 0x0faa7d5e09e5bcec, attach::add_children_to_list,
        &[0x0bf928, 0x0bf938], &[0x1dedb0, 0x0bf8f0]),
    site(0x0bf950, 73, 0xe7f38da8ce5061c2, attach::list_children,
        &[0x0bf961, 0x0bf992], &[0x1ded60, 0x0bf8f0]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().flat_map(|s| s.targets.iter().copied())
}

/// `add esp, bytes`.
fn release(cpu: &mut CpuAbi, bytes: u32) {
    add_flags(cpu, cpu.esp, bytes);
    cpu.esp = cpu.esp.wrapping_add(bytes);
}

fn word(mem: &Guest, addr: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(addr)?))
}

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

/// The flags of an 8-bit `test` or `and` result: the sign is bit 7.
fn test8(cpu: &mut CpuAbi, v: u8) {
    logic_flags(cpu, v as i8 as u32);
}

/// `inc value`: the flags of adding one, keeping CF.
fn inc(cpu: &mut CpuAbi, value: u32) -> u32 {
    let (carry, valid) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    add_flags(cpu, value, 1);
    cpu.eflags = (cpu.eflags & !1) | carry;
    cpu.eflags_defined = (cpu.eflags_defined & !1) | valid;
    value.wrapping_add(1)
}

/// `dec value`: the flags of subtracting one, keeping CF.
fn dec(cpu: &mut CpuAbi, value: u32) -> u32 {
    let (carry, valid) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    cmp(cpu, value, 1);
    cpu.eflags = (cpu.eflags & !1) | carry;
    cpu.eflags_defined = (cpu.eflags_defined & !1) | valid;
    value.wrapping_sub(1)
}

fn set_low(register: &mut u32, byte: u8) {
    *register = (*register & !0xff) | u32::from(byte);
}

/// The header of the object `handle` in the table's `entries`.
fn header(entries: u32, handle: u32) -> u32 {
    entries.wrapping_add((handle & 0xffff) * 12)
}

/// `0x0b9d70`, `eax` an object: force its shadow off, or restore the
/// definition's choice.
fn set_shadowless(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    let set = mem.u8(cpu.esp.wrapping_add(4))?;
    set_low(&mut cpu.ecx, set);
    cpu.eax &= 0xffff;
    test8(cpu, set);
    cpu.eax = mem.u32(header(cpu.edx, cpu.eax).wrapping_add(8))?;
    let mut shadowless = set != 0;
    if !shadowless {
        cpu.ecx = mem.u32(cpu.eax)?;
        cpu.edx = mem.u32(TAGS)?;
        cpu.ecx = (cpu.ecx & 0xffff) << 4;
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(cpu.edx).wrapping_add(8))?;
        let flags = mem.u8(cpu.ecx.wrapping_add(2))?;
        test8(cpu, flags & 1);
        shadowless = flags & 1 != 0;
    }
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
    cpu.ecx = if shadowless {
        cpu.ecx | 0x1_0000
    } else {
        cpu.ecx & !0x1_0000
    };
    logic_flags(cpu, cpu.ecx);
    mem.set_u32(cpu.eax.wrapping_add(4), cpu.ecx)?;
    mem.ret(cpu, 4)
}

/// `0x0bae80`, `eax` an iterator, `ecx` a type mask (0 for all) and the
/// header flags on the stack.
fn iterator_begin(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    logic_flags(cpu, cpu.ecx);
    mem.set_u32(cpu.eax.wrapping_add(0xc), 0x8686_8686)?;
    if cpu.ecx == 0 {
        cpu.ecx = u32::MAX;
        logic_flags(cpu, cpu.ecx);
    }
    mem.set_u32(cpu.eax, cpu.ecx)?;
    let flags = mem.u8(cpu.esp.wrapping_add(4))?;
    set_low(&mut cpu.ecx, flags);
    mem.write(cpu.eax.wrapping_add(4), [flags])?;
    mem.write(cpu.eax.wrapping_add(6), [0; 2])?;
    mem.set_u32(cpu.eax.wrapping_add(8), u32::MAX)?;
    mem.ret(cpu, 4)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown object method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate object method or resume at {entry:#x}"
        );
        ensure!(
            fnv1a(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected object method at {entry:#x}"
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

#[cfg(test)]
mod tests;
