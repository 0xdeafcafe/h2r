//! The object types' dispatch and the simulation's object entries, as native
//! Rust. A dispatch runs one callback along a type definition's chain of
//! parents; the simulation entries tie objects to replicated entities and
//! encode their creation. Every callee runs at its original call and return
//! site, guest memory is read and written in the retail order, and registers
//! and flags are left as the original leaves them. See
//! docs/recompiler/emit/lift-pruning.md.
//!
//! Each body takes the address it starts or resumes at. Its state lives in
//! the guest's registers and stack, as in the original.

use crate::callback_abi::{fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{
    CpuAbi, Dispatch, ExecCtx, Guest, GuestFault, TransferAbi,
    events::GuestException,
    guest::{Access, FaultReason},
};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:object-type";
pub(crate) const NAME: &str = "Object type";

/// The object header table: 12-byte entries from the pointer at `+0x44`.
const OBJECTS: u32 = 0x4e0300;
/// The loaded tags: 16-byte entries, the group first and the definition at
/// `+8`.
const TAGS: u32 = 0x4e3b44;
/// The thirteen object types' definitions.
const TYPES: u32 = 0x468630;
/// The head of the list threading every type definition once.
const TYPE_LIST: u32 = 0x4e0330;
const SCENARIO: u32 = 0x4e0350;
const NETWORK: u32 = 0x4cf77c;
const ENTITY_TYPES: u32 = 0x4cf784;
/// A chain's index is sixteen bits, so a longer one is a cycle.
const MAX_LINKS: u32 = 0x1_0000;

type Step = Result<TransferAbi, GuestFault>;
type Code = fn(u32, &mut CpuAbi, &mut Guest) -> Step;

#[derive(Clone, Copy)]
enum Body {
    /// Run the callback at this definition offset on the object `ebx`.
    Object(u32),
    /// The same, with one argument of its own.
    Argument(u32),
    /// The same, with two.
    Arguments(u32),
    Code(Code),
}

struct Site {
    entry: u32,
    /// The body's length and FNV-1a, so only the retail bytes bind.
    len: usize,
    hash: u64,
    body: Body,
    /// The return addresses of its calls.
    resumes: &'static [u32],
    /// The callees named in the body.
    targets: &'static [u32],
}

const fn site(
    entry: u32,
    len: usize,
    hash: u64,
    body: Body,
    resumes: &'static [u32],
    targets: &'static [u32],
) -> Site {
    Site {
        entry,
        len,
        hash,
        body,
        resumes,
        targets,
    }
}

// In address order. Callbacks come from the guest's own tables.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x0a58d0, 87, 0x9dc099444f26e47f, Body::Code(replicated_object), &[0x0a5912], &[]),
    site(0x0a5930, 80, 0xdcfc65798f30da61, Body::Code(authoritative_entity), &[], &[]),
    site(0x0a5980, 80, 0x59fd4cc55cff6a9e, Body::Code(predictive_entity), &[], &[]),
    site(0x0a59d0, 26, 0x53211a1ee10c86fc, Body::Code(replication_required), &[], &[]),
    site(0x0a59f0, 16, 0xbd22244b35edce5d, Body::Code(build_creation_data), &[], &[]),
    site(0x0a5a00, 88, 0x5908cce72f50ff42, Body::Code(build_updated_state), &[0x0a5a4e], &[]),
    site(0x0a5a60, 176, 0xf9ff526e5883078e, Body::Code(create_game_entity),
        &[0x0a5a8f, 0x0a5ad9, 0x0a5af9], &[0x108e10]),
    site(0x0a5b10, 42, 0x3a746610a9c650a3, Body::Code(update_game_entity), &[0x0a5b34], &[]),
    site(0x0a5b40, 55, 0xd0f2ee0f5d0235f7, Body::Code(delete_game_entity),
        &[0x0a5b55, 0x0a5b61, 0x0a5b6a], &[0x0bb7b0, 0x0b8540]),
    site(0x0a5b80, 34, 0xafd2c7bae78555e1, Body::Code(promote_entity), &[], &[]),
    site(0x0a5bb0, 27, 0xbb4fc820d662ab05, Body::Code(entity_attached), &[], &[]),
    site(0x0a5bd0, 437, 0x82224924b68fc9bc, Body::Code(baseline_state),
        &[0x0a5be9, 0x0a5cd7], &[0x122c10, 0x11df60]),
    site(0x0a5d90, 210, 0x67f908f85912ada6, Body::Code(placement_data),
        &[0x0a5db2], &[0x0b7930]),
    site(0x0a6430, 548, 0x9bb7f61067c974ed, Body::Code(apply_update),
        &[0x0a644a, 0x0a64e0, 0x0a64f0, 0x0a650c, 0x0a6524, 0x0a6574, 0x0a65bb, 0x0a6640],
        &[0x0dc0a0, 0x0a76b0, 0x0a9f70, 0x0aa260, 0x0b7680, 0x0bf830, 0x0bf890, 0x0dbc80, 0x0b9b90]),
    site(0x0a6660, 431, 0x276f7b1f05447cb5, Body::Code(encode_creation),
        &[0x0a6679, 0x0a66dd, 0x0a66eb, 0x0a6711, 0x0a671f, 0x0a679b, 0x0a67a9, 0x0a67c8,
          0x0a67d6, 0x0a67f5, 0x0a6803],
        &[0x0aa8e0, 0x0b66f0, 0x195720]),
    site(0x0a6810, 228, 0xd1580870ce1b116a, Body::Code(decode_creation),
        &[0x0a681f, 0x0a685e, 0x0a6869, 0x0a687a, 0x0a6884, 0x0a688f, 0x0a6899, 0x0a68a3],
        &[0x1959c0, 0x1957d0]),
    site(0x0a6900, 151, 0x98189f0f31181475, Body::Code(update_requirements), &[], &[]),
    site(0x0a73b0, 257, 0x2b66c2cd87d117a1, Body::Code(create_by_scenario_index),
        &[0x0a7431, 0x0a743b, 0x0a7490], &[0x0bf760, 0x0a7ab0, 0x0bf0f0]),
    site(0x1088a0, 56, 0xce265e01e12eba28, Body::Code(type_of_definition), &[], &[]),
    site(0x1088e0, 124, 0x8108dabc5e62ccd2, Body::Code(initialize), &[0x10894d], &[]),
    site(0x108960, 101, 0xb4a4da0a21ddb13d, Body::Object(0x20), &[0x1089ac], &[]),
    site(0x1089d0, 101, 0x182823e666f46bc9, Body::Object(0x24), &[0x108a1c], &[]),
    site(0x108a40, 66, 0x9241e5ce8a0e179f, Body::Code(adjust_placement),
        &[0x108a4a, 0x108a6f], &[0x1088a0]),
    site(0x108b10, 105, 0x7a359246772b06f7, Body::Argument(0x30), &[0x108b5d], &[]),
    site(0x108b80, 101, 0xa04b39af31a31a25, Body::Object(0x38), &[0x108bcc], &[]),
    site(0x108bf0, 101, 0x808eb5c842bf70b1, Body::Object(0x3c), &[0x108c3c], &[]),
    site(0x108d30, 81, 0xb17b1e7e331d0671, Body::Code(compute_activation), &[0x108d75], &[]),
    site(0x108e10, 101, 0x537a76d21b8fe12d, Body::Object(0x50), &[0x108e5c], &[]),
    site(0x108e80, 101, 0x76bf86dce453e679, Body::Object(0x54), &[0x108ecc], &[]),
    site(0x108ef0, 105, 0xb95ca3143e58c9bf, Body::Argument(0x58), &[0x108f3d], &[]),
    site(0x108f60, 105, 0xabff20861344fbf3, Body::Argument(0x5c), &[0x108fad], &[]),
    site(0x108fd0, 114, 0xf5ed257b2b51784d, Body::Code(parent_destroyed), &[0x10901d], &[]),
    site(0x1091b0, 101, 0xaf73185e142d4665, Body::Object(0x78), &[0x1091fc], &[]),
    site(0x109220, 110, 0x2a7b002214b638c5, Body::Arguments(0x7c), &[0x109272], &[]),
    site(0x109290, 100, 0xe55f0b1158e95347, Body::Code(fix_transform), &[0x1092e3], &[]),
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

/// `sub esp, bytes`.
fn reserve(cpu: &mut CpuAbi, bytes: u32) {
    sub_flags(cpu, cpu.esp, bytes, 32);
    cpu.esp = cpu.esp.wrapping_sub(bytes);
}

fn word(mem: &Guest, addr: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(addr)?))
}

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

/// The flags of an 8-bit `test`, `and`, `or` or `xor` result.
fn test8(cpu: &mut CpuAbi, v: u8) {
    logic_flags(cpu, v as i8 as u32);
}

fn set_low(register: &mut u32, byte: u8) {
    *register = (*register & !0xff) | u32::from(byte);
}

/// The object pointer of `handle` in the table's `entries`.
fn object_at(mem: &Guest, entries: u32, handle: u32) -> Result<u32, GuestFault> {
    mem.u32(entries.wrapping_add((handle & 0xffff) * 12).wrapping_add(8))
}

fn cycle(addr: u32) -> GuestFault {
    GuestFault {
        addr,
        len: 4,
        access: Access::Read,
        reason: FaultReason::InvalidOperation,
    }
}

/// `ecx` = the type of the object in `handle`, through `ecx`, `edx` and
/// `eax` as every dispatch opens.
fn object_type(cpu: &mut CpuAbi, mem: &Guest, handle: u32) -> Result<(), GuestFault> {
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.eax = handle & 0xffff;
    logic_flags(cpu, cpu.eax);
    cpu.eax = object_at(mem, cpu.edx, cpu.eax)?;
    cpu.ecx = mem.u8(cpu.eax.wrapping_add(0xaa))? as i8 as u32;
    Ok(())
}

fn type_definition(mem: &Guest, kind: u32) -> Result<u32, GuestFault> {
    mem.u32(TYPES.wrapping_add(kind.wrapping_mul(4)))
}

/// Start the chain of the definition in `edi`: `eax` at its first link,
/// `esi` counting. Whether it has one.
fn first_link(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.ecx = mem.u32(cpu.edi.wrapping_add(0x84))?;
    cpu.eax = cpu.edi.wrapping_add(0x84);
    cpu.esi = 0;
    logic_flags(cpu, cpu.ecx);
    Ok(cpu.ecx != 0)
}

/// Step to the next link, with the index in `index`.
fn next_link(cpu: &mut CpuAbi, mem: &Guest) -> Result<(u32, bool), GuestFault> {
    cpu.esi = cpu.esi.wrapping_add(1);
    let index = cpu.esi as u16 as i16 as u32;
    let link = cpu
        .edi
        .wrapping_add(index.wrapping_mul(4))
        .wrapping_add(0x84);
    cpu.ecx = mem.u32(link)?;
    cpu.eax = link;
    logic_flags(cpu, cpu.ecx);
    Ok((index, cpu.ecx != 0))
}

/// Run a body from `pc`: its own code, or one of the three dispatch shapes.
fn run(site: &Site, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let (slot, arguments) = match site.body {
        Body::Object(slot) => (slot, 0),
        Body::Argument(slot) => (slot, 1),
        Body::Arguments(slot) => (slot, 2),
        Body::Code(code) => return code(pc, cpu, mem),
    };
    let mut more = if pc == site.entry {
        object_type(cpu, mem, cpu.ebx)?;
        let kind = cpu.ecx;
        if arguments != 0 {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = mem.u32(cpu.esp.wrapping_add(4 + 4 * arguments))?;
        }
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = type_definition(mem, kind)?;
        first_link(cpu, mem)?
    } else {
        step_link(cpu, mem, arguments)?
    };
    for _ in 0..MAX_LINKS {
        if !more {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            if arguments != 0 {
                cpu.ebp = pop(cpu, mem)?;
            }
            return mem.ret(cpu, 4 * arguments);
        }
        cpu.eax = mem.u32(cpu.eax)?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(slot))?;
        logic_flags(cpu, cpu.eax);
        if cpu.eax != 0 {
            match arguments {
                0 => push(cpu, mem, cpu.ebx)?,
                1 => {
                    push(cpu, mem, cpu.ebp)?;
                    push(cpu, mem, cpu.ebx)?;
                }
                _ => {
                    cpu.edx = mem.u32(cpu.esp.wrapping_add(0x10))?;
                    push(cpu, mem, cpu.ebp)?;
                    push(cpu, mem, cpu.edx)?;
                    push(cpu, mem, cpu.ebx)?;
                }
            }
            return mem.call(cpu, cpu.eax, site.resumes[0]);
        }
        more = step_link(cpu, mem, arguments)?;
    }
    Err(cycle(cpu.eax))
}

/// The two-argument shape indexes through `eax`, the others through `edx`.
fn step_link(cpu: &mut CpuAbi, mem: &Guest, arguments: u32) -> Result<bool, GuestFault> {
    let (index, more) = next_link(cpu, mem)?;
    if arguments != 2 {
        cpu.edx = index;
    }
    Ok(more)
}

/// `0x1088a0`, a tag index on the stack: the object type whose tag group it
/// is, or -1.
fn type_of_definition(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = word(mem, cpu.esp.wrapping_add(4))? as i16 as u32;
    cpu.ecx = mem.u32(TAGS)?;
    cpu.eax <<= 4;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(cpu.ecx))?;
    push(cpu, mem, cpu.esi)?;
    cpu.edx = u32::MAX;
    cpu.eax = 0;
    loop {
        cpu.esi = type_definition(mem, cpu.eax)?;
        let group = mem.u32(cpu.esi.wrapping_add(4))?;
        cmp(cpu, group, cpu.ecx);
        if group == cpu.ecx {
            break;
        }
        cpu.eax += 1;
        cmp(cpu, cpu.eax, 13);
        if cpu.eax == 13 {
            cpu.eax = cpu.edx;
            break;
        }
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `0x1088e0`: list every definition of every chain once, then initialize
/// each.
fn initialize(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != 0x1088e0 {
        cpu.esi = mem.u32(cpu.esi.wrapping_add(0xc4))?;
        logic_flags(cpu, cpu.esi);
        if cpu.esi == 0 {
            return initialized(cpu, mem);
        }
        return initialize_types(cpu, mem);
    }
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = TYPE_LIST;
    cpu.ebx = TYPES;
    while (cpu.ebx as i32) < (TYPES + 13 * 4) as i32 {
        cpu.esi = mem.u32(cpu.ebx)?;
        mem.set_u32(cpu.edi, cpu.esi)?;
        cpu.edi = cpu.esi.wrapping_add(0xc4);
        cpu.edx = 0;
        while (cpu.edx as u16) < 16 {
            cpu.eax = cpu.edx as u16 as i16 as u32;
            cpu.eax = mem.u32(
                cpu.esi
                    .wrapping_add(cpu.eax.wrapping_mul(4))
                    .wrapping_add(0x84),
            )?;
            logic_flags(cpu, cpu.eax);
            if cpu.eax == 0 {
                break;
            }
            cpu.ebp = mem.u32(cpu.eax.wrapping_add(0xc4))?;
            cpu.ecx = cpu.eax.wrapping_add(0xc4);
            if cpu.ebp == 0 {
                mem.set_u32(cpu.edi, cpu.eax)?;
                cpu.edi = cpu.ecx;
            }
            cpu.edx += 1;
        }
        cpu.ebx += 4;
    }
    cmp(cpu, cpu.ebx, TYPES + 13 * 4);
    mem.set_u32(cpu.edi, 0)?;
    cpu.esi = mem.u32(TYPE_LIST)?;
    logic_flags(cpu, cpu.esi);
    if cpu.esi == 0 {
        return initialized(cpu, mem);
    }
    initialize_types(cpu, mem)
}

fn initialize_types(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    for _ in 0..MAX_LINKS {
        cpu.eax = mem.u32(cpu.esi.wrapping_add(0x10))?;
        logic_flags(cpu, cpu.eax);
        if cpu.eax != 0 {
            return mem.call(cpu, cpu.eax, 0x10894d);
        }
        cpu.esi = mem.u32(cpu.esi.wrapping_add(0xc4))?;
        logic_flags(cpu, cpu.esi);
        if cpu.esi == 0 {
            return initialized(cpu, mem);
        }
    }
    Err(cycle(cpu.esi))
}

fn initialized(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `0x108a40`, `ebx` a placement: let the chain of its definition's type
/// adjust it.
fn adjust_placement(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let mut more = match pc {
        0x108a40 => {
            cpu.eax = mem.u32(cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, cpu.eax)?;
            return mem.call(cpu, 0x1088a0, 0x108a4a);
        }
        0x108a4a => {
            cpu.edi = type_definition(mem, cpu.eax)?;
            first_link(cpu, mem)?
        }
        _ => next_placement_link(cpu, mem)?,
    };
    for _ in 0..MAX_LINKS {
        if !more {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            return mem.ret(cpu, 0);
        }
        cpu.eax = mem.u32(cpu.eax)?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x28))?;
        logic_flags(cpu, cpu.eax);
        if cpu.eax != 0 {
            push(cpu, mem, cpu.ebx)?;
            return mem.call(cpu, cpu.eax, 0x108a6f);
        }
        more = next_placement_link(cpu, mem)?;
    }
    Err(cycle(cpu.eax))
}

/// As [`next_link`], but the index is left in `ecx` and the link compared.
fn next_placement_link(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.esi = cpu.esi.wrapping_add(1);
    cpu.ecx = cpu.esi as u16 as i16 as u32;
    cpu.eax = cpu
        .edi
        .wrapping_add(cpu.ecx.wrapping_mul(4))
        .wrapping_add(0x84);
    let link = mem.u32(cpu.eax)?;
    cmp(cpu, link, 0);
    Ok(link != 0)
}

/// `0x108d30`, `edi` an object, `ebx` the answer and a mask on the stack:
/// ask the chain until one callback answers.
fn compute_activation(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x108d30 {
        object_type(cpu, mem, cpu.edi)?;
        cpu.ecx = type_definition(mem, cpu.ecx)?;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = mem.u32(cpu.esp.wrapping_add(8))?;
        push(cpu, mem, cpu.esi)?;
        set_low(&mut cpu.eax, 0);
        logic_flags(cpu, 0);
        cpu.esi = cpu.ecx.wrapping_add(0x84);
    } else if !unanswered(cpu) {
        return activation_done(cpu, mem);
    }
    for _ in 0..MAX_LINKS {
        cpu.ecx = mem.u32(cpu.esi)?;
        logic_flags(cpu, cpu.ecx);
        if cpu.ecx == 0 {
            return activation_done(cpu, mem);
        }
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x48))?;
        logic_flags(cpu, cpu.ecx);
        if cpu.ecx != 0 {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.edi)?;
            return mem.call(cpu, cpu.ecx, 0x108d75);
        }
        if !unanswered(cpu) {
            return activation_done(cpu, mem);
        }
    }
    Err(cycle(cpu.esi))
}

fn unanswered(cpu: &mut CpuAbi) -> bool {
    cpu.esi = cpu.esi.wrapping_add(4);
    test8(cpu, cpu.eax as u8);
    cpu.eax as u8 == 0
}

fn activation_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `0x108fd0`, an object on the stack: tell the whole chain; `al` if any
/// callback claims it.
fn parent_destroyed(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let mut more = if pc == 0x108fd0 {
        cpu.ecx = mem.u32(OBJECTS)?;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = mem.u32(cpu.esp.wrapping_add(0xc))?;
        cpu.eax = object_at(mem, cpu.edx, cpu.ebp)?;
        cpu.ecx = mem.u8(cpu.eax.wrapping_add(0xaa))? as i8 as u32;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = type_definition(mem, cpu.ecx)?;
        set_low(&mut cpu.ebx, 0);
        first_link(cpu, mem)?
    } else {
        test8(cpu, cpu.eax as u8);
        if cpu.eax as u8 != 0 {
            set_low(&mut cpu.ebx, 1);
        }
        step_link(cpu, mem, 0)?
    };
    for _ in 0..MAX_LINKS {
        if !more {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            set_low(&mut cpu.eax, cpu.ebx as u8);
            cpu.ebx = pop(cpu, mem)?;
            return mem.ret(cpu, 4);
        }
        cpu.eax = mem.u32(cpu.eax)?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x64))?;
        logic_flags(cpu, cpu.eax);
        if cpu.eax != 0 {
            push(cpu, mem, cpu.ebp)?;
            return mem.call(cpu, cpu.eax, 0x10901d);
        }
        more = step_link(cpu, mem, 0)?;
    }
    Err(cycle(cpu.eax))
}

/// `0x109290`, `edi` an object, `ebx` and two arguments on the stack.
fn fix_transform(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let mut more = if pc == 0x109290 {
        object_type(cpu, mem, cpu.edi)?;
        cpu.eax = type_definition(mem, cpu.ecx)?;
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x84))?;
        cpu.eax = cpu.eax.wrapping_add(0x84);
        logic_flags(cpu, cpu.ecx);
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = mem.u32(cpu.esp.wrapping_add(0xc))?;
        if cpu.ecx == 0 {
            cpu.ebp = pop(cpu, mem)?;
            return mem.ret(cpu, 8);
        }
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.eax;
        true
    } else {
        next_transform(cpu, mem)?
    };
    for _ in 0..MAX_LINKS {
        if !more {
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            return mem.ret(cpu, 8);
        }
        cpu.eax = mem.u32(cpu.eax)?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x68))?;
        logic_flags(cpu, cpu.eax);
        if cpu.eax != 0 {
            cpu.edx = mem.u32(cpu.esp.wrapping_add(0xc))?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.edx)?;
            push(cpu, mem, cpu.edi)?;
            return mem.call(cpu, cpu.eax, 0x1092e3);
        }
        more = next_transform(cpu, mem)?;
    }
    Err(cycle(cpu.esi))
}

fn next_transform(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(4))?;
    cpu.esi = cpu.esi.wrapping_add(4);
    logic_flags(cpu, cpu.ecx);
    cpu.eax = cpu.esi;
    Ok(cpu.ecx != 0)
}

/// `0x0a58d0`, `ecx` an entity: its object if it replicates one, or -1.
fn replicated_object(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x0a58d0 {
        push(cpu, mem, cpu.edi)?;
        cpu.edi = u32::MAX;
        cmp(cpu, cpu.ecx, u32::MAX);
        if cpu.ecx == u32::MAX {
            cpu.eax = cpu.edi;
            cpu.edi = pop(cpu, mem)?;
            return mem.ret(cpu, 0);
        }
        cpu.eax = mem.u32(NETWORK)?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
        cpu.edx = (cpu.ecx & 0x3ff) << 5;
        cpu.eax = cpu.eax.wrapping_add(0x2098);
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.edx.wrapping_add(cpu.eax).wrapping_add(0x14);
        let id = mem.u32(cpu.esi)?;
        cmp(cpu, id, cpu.ecx);
        if id == cpu.ecx {
            logic_flags(cpu, cpu.esi);
            if cpu.esi != 0 {
                cpu.eax = word(mem, cpu.esi.wrapping_add(4))? as i16 as u32;
                cpu.ecx = mem.u32(ENTITY_TYPES)?;
                cpu.ecx = mem.u32(
                    cpu.ecx
                        .wrapping_add(cpu.eax.wrapping_mul(4))
                        .wrapping_add(4),
                )?;
                cpu.edx = mem.u32(cpu.ecx)?;
                push(cpu, mem, cpu.esi)?;
                let replicates = mem.u32(cpu.edx.wrapping_add(0x1c))?;
                return mem.call(cpu, replicates, 0x0a5912);
            }
        }
        cpu.eax = cpu.edi;
    } else {
        let replicates = cpu.eax as u8;
        test8(cpu, replicates);
        let mut object = u32::MAX;
        if replicates != 0 {
            cpu.eax = mem.u32(cpu.esi.wrapping_add(8))?;
            cmp(cpu, cpu.eax, u32::MAX);
            object = cpu.eax;
        }
        if object == u32::MAX {
            cpu.eax = cpu.edi;
        }
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// The entity of the object `ecx` into `eax`, when its row's predicted bit
/// is `predicted`; else -1.
fn entity_of(cpu: &mut CpuAbi, mem: &mut Guest, predicted: bool) -> Step {
    cpu.eax = u32::MAX;
    logic_flags(cpu, cpu.eax);
    cmp(cpu, cpu.ecx, u32::MAX);
    if cpu.ecx == u32::MAX {
        return mem.ret(cpu, 0);
    }
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.ecx &= 0xffff;
    cpu.ecx *= 3;
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(cpu.ecx * 4).wrapping_add(8))?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0xd4))?;
    cmp(cpu, cpu.ecx, u32::MAX);
    if cpu.ecx == u32::MAX {
        return mem.ret(cpu, 0);
    }
    cpu.edx = mem.u32(NETWORK)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(4))?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(0x20a4))?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.ecx & 0x3ff;
    let flags = mem.u8(cpu.edx.wrapping_add(cpu.esi * 8).wrapping_add(0x44))?;
    set_low(&mut cpu.ebx, flags);
    cpu.esi = pop(cpu, mem)?;
    test8(cpu, flags & 4);
    cpu.ebx = pop(cpu, mem)?;
    if (flags & 4 != 0) == predicted {
        cpu.eax = cpu.ecx;
    }
    mem.ret(cpu, 0)
}

fn authoritative_entity(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    entity_of(cpu, mem, true)
}

fn predictive_entity(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    entity_of(cpu, mem, false)
}

/// `edx = [[esp+4]+8]`, the object of the record passed.
fn record_object(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.edx = mem.u32(cpu.esp.wrapping_add(4))?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(8))?;
    Ok(())
}

/// `xor al, al; cmp edx, -1`.
fn no_object(cpu: &mut CpuAbi, object: u32) -> bool {
    set_low(&mut cpu.eax, 0);
    logic_flags(cpu, 0);
    cmp(cpu, object, u32::MAX);
    object == u32::MAX
}

/// Tail call the method at `slot` of the vtable of `ecx` with the object in
/// place of the record.
fn forward(cpu: &mut CpuAbi, mem: &mut Guest, slot: u32) -> Step {
    cpu.eax = mem.u32(cpu.ecx)?;
    mem.set_u32(cpu.esp.wrapping_add(4), cpu.edx)?;
    Ok(TransferAbi::jump(mem.u32(cpu.eax.wrapping_add(slot))?))
}

fn replication_required(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    record_object(cpu, mem)?;
    if no_object(cpu, cpu.edx) {
        return mem.ret(cpu, 4);
    }
    forward(cpu, mem, 0x70)
}

fn build_creation_data(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    record_object(cpu, mem)?;
    forward(cpu, mem, 0x68)
}

fn build_updated_state(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x0a5a00 {
        record_object(cpu, mem)?;
        if no_object(cpu, cpu.edx) {
            return mem.ret(cpu, 0x10);
        }
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = mem.u32(OBJECTS)?;
        cpu.ebx = mem.u32(cpu.ebx.wrapping_add(0x44))?;
        cpu.eax = cpu.edx & 0xffff;
        logic_flags(cpu, cpu.eax);
        cpu.eax = object_at(mem, cpu.ebx, cpu.eax)?;
        let kind = mem.u8(cpu.eax.wrapping_add(0xaa))?;
        sub_flags(cpu, u32::from(kind), 1, 8);
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = mem.u32(cpu.esp.wrapping_add(0x14))?;
        cpu.esi = mem.u32(cpu.edi)?;
        if kind == 1 {
            cpu.esi &= 0x3ff;
            logic_flags(cpu, cpu.esi);
        }
        cpu.ebx = mem.u32(cpu.esp.wrapping_add(0x1c))?;
        cpu.eax = mem.u32(cpu.ecx)?;
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = mem.u32(cpu.esp.wrapping_add(0x1c))?;
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edx)?;
        let build = mem.u32(cpu.eax.wrapping_add(0x6c))?;
        return mem.call(cpu, build, 0x0a5a4e);
    }
    mem.set_u32(cpu.edi, cpu.eax)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    set_low(&mut cpu.eax, 1);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0x10)
}

/// `0x0a5a60`: make the entity's object and tie the two together.
fn create_game_entity(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a5a60 => {
            cpu.eax = mem.u32(cpu.esp.wrapping_add(0x10))?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            mem.set_u32(cpu.esp.wrapping_add(0x1c), cpu.eax)?;
            cpu.eax = mem.u32(cpu.esp.wrapping_add(0x24))?;
            push(cpu, mem, cpu.eax)?;
            cpu.esi = cpu.ecx;
            cpu.ecx = mem.u32(cpu.esp.wrapping_add(0x24))?;
            cpu.edx = mem.u32(cpu.esi)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = mem.u32(cpu.esp.wrapping_add(0x20))?;
            cpu.eax = cpu.esp.wrapping_add(0x24);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = mem.u32(cpu.esp.wrapping_add(0x20))?;
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = cpu.esi;
            set_low(&mut cpu.ebx, 0);
            logic_flags(cpu, 0);
            let create = mem.u32(cpu.edx.wrapping_add(0x74))?;
            mem.call(cpu, create, 0x0a5a8f)
        }
        0x0a5a8f => {
            cmp(cpu, cpu.eax, u32::MAX);
            cpu.edi = mem.u32(cpu.esp.wrapping_add(0x10))?;
            mem.set_u32(cpu.edi.wrapping_add(8), cpu.eax)?;
            if cpu.eax == u32::MAX {
                return entity_created(cpu, mem);
            }
            cpu.edx = mem.u32(OBJECTS)?;
            cpu.ecx = cpu.eax & 0xffff;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = mem.u32(cpu.edx.wrapping_add(0x44))?;
            cpu.ecx *= 3;
            let flags = mem.u8(cpu.ebp.wrapping_add(cpu.ecx * 4).wrapping_add(2))?;
            test8(cpu, flags & 0x10);
            cpu.ebp = pop(cpu, mem)?;
            if flags & 0x10 != 0 {
                mem.set_u32(cpu.edi.wrapping_add(8), u32::MAX)?;
                return entity_created(cpu, mem);
            }
            cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
            cpu.ecx = cpu.eax & 0xffff;
            logic_flags(cpu, cpu.ecx);
            cpu.ecx *= 3;
            cpu.ecx = mem.u32(cpu.edx.wrapping_add(cpu.ecx * 4).wrapping_add(8))?;
            cpu.edx = mem.u32(cpu.edi)?;
            cpu.ebx = cpu.eax;
            mem.set_u32(cpu.ecx.wrapping_add(0xd4), cpu.edx)?;
            mem.call(cpu, 0x108e10, 0x0a5ad9)
        }
        0x0a5ad9 => {
            cpu.eax = mem.u32(cpu.esp.wrapping_add(0x1c))?;
            logic_flags(cpu, cpu.eax);
            set_low(&mut cpu.ebx, 1);
            if cpu.eax == 0 {
                return entity_created(cpu, mem);
            }
            cpu.ecx = mem.u32(cpu.esp.wrapping_add(0x24))?;
            cpu.edx = mem.u32(cpu.esi)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = mem.u32(cpu.esp.wrapping_add(0x24))?;
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.eax)?;
            cpu.eax = mem.u32(cpu.edi.wrapping_add(8))?;
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = cpu.esi;
            let apply = mem.u32(cpu.edx.wrapping_add(0x7c))?;
            mem.call(cpu, apply, 0x0a5af9)
        }
        _ => entity_created(cpu, mem),
    }
}

fn entity_created(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    set_low(&mut cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0x18)
}

fn update_game_entity(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x0a5b10 {
        record_object(cpu, mem)?;
        if no_object(cpu, cpu.edx) {
            return mem.ret(cpu, 0x10);
        }
        cpu.eax = mem.u32(cpu.ecx)?;
        push(cpu, mem, cpu.esi)?;
        for _ in 0..3 {
            cpu.esi = mem.u32(cpu.esp.wrapping_add(0x14))?;
            push(cpu, mem, cpu.esi)?;
        }
        push(cpu, mem, cpu.edx)?;
        let update = mem.u32(cpu.eax.wrapping_add(0x7c))?;
        return mem.call(cpu, update, 0x0a5b34);
    }
    set_low(&mut cpu.eax, 1);
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0x10)
}

fn delete_game_entity(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a5b40 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(cpu.esp.wrapping_add(8))?;
            cpu.edx = mem.u32(cpu.esi.wrapping_add(8))?;
            if no_object(cpu, cpu.edx) {
                cpu.esi = pop(cpu, mem)?;
                return mem.ret(cpu, 4);
            }
            cpu.eax = mem.u32(cpu.ecx)?;
            push(cpu, mem, cpu.edx)?;
            let keeps = mem.u32(cpu.eax.wrapping_add(0x78))?;
            mem.call(cpu, keeps, 0x0a5b55)
        }
        0x0a5b55 => {
            let kept = cpu.eax as u8;
            test8(cpu, kept);
            if kept != 0 {
                return entity_deleted(cpu, mem);
            }
            cpu.eax = mem.u32(cpu.esi.wrapping_add(8))?;
            mem.call(cpu, 0x0bb7b0, 0x0a5b61)
        }
        0x0a5b61 => {
            cpu.ecx = mem.u32(cpu.esi.wrapping_add(8))?;
            push(cpu, mem, cpu.ecx)?;
            mem.call(cpu, 0x0b8540, 0x0a5b6a)
        }
        _ => entity_deleted(cpu, mem),
    }
}

fn entity_deleted(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    mem.set_u32(cpu.esi.wrapping_add(8), u32::MAX)?;
    set_low(&mut cpu.eax, 1);
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn promote_entity(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(cpu.esp.wrapping_add(4))?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(cpu.edx.wrapping_add(8))?;
    let none = no_object(cpu, cpu.esi);
    cpu.esi = pop(cpu, mem)?;
    if none {
        return mem.ret(cpu, 4);
    }
    cpu.eax = mem.u32(cpu.ecx)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(8))?;
    mem.set_u32(cpu.esp.wrapping_add(4), cpu.edx)?;
    Ok(TransferAbi::jump(mem.u32(cpu.eax.wrapping_add(0x80))?))
}

fn entity_attached(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.esp.wrapping_add(4))?;
    let object = mem.u32(cpu.eax.wrapping_add(8))?;
    cmp(cpu, object, u32::MAX);
    let mut attached = false;
    if object != u32::MAX {
        let flag = mem.u8(cpu.eax.wrapping_add(6))?;
        set_low(&mut cpu.ecx, flag);
        test8(cpu, flag);
        attached = flag != 0;
    }
    set_low(&mut cpu.eax, u8::from(attached));
    if !attached {
        logic_flags(cpu, 0);
    }
    mem.ret(cpu, 4)
}

/// Copy a dword, returning it for the register that carried it.
fn copy(mem: &mut Guest, from: u32, to: u32) -> Result<u32, GuestFault> {
    let value = mem.u32(from)?;
    mem.set_u32(to, value)?;
    Ok(value)
}

/// `movss xmm, [addr]`.
fn load_float(
    cpu: &mut CpuAbi,
    mem: &Guest,
    register: usize,
    addr: u32,
) -> Result<u32, GuestFault> {
    let bytes: [u8; 4] = mem.read(addr)?;
    cpu.xmm[register] = [0; 16];
    cpu.xmm[register][..4].copy_from_slice(&bytes);
    Ok(u32::from_le_bytes(bytes))
}

/// COMISS against the zero in XMM1. JBE skips the store on unordered inputs.
fn above_zero(cpu: &mut CpuAbi, bits: u32) -> Option<bool> {
    let args = [bits.into(), 0];
    let flags = ir::interp::sse_op(&mut cpu.mxcsr, ir::SseOp::Comiss, &args).ok()? as u32;
    cpu.eflags = cpu.eflags & !0x8d5 | flags;
    cpu.eflags_defined |= 0x8d5;
    Some(flags == 0)
}

/// `movss [addr], xmm`.
fn store_float(
    cpu: &CpuAbi,
    mem: &mut Guest,
    register: usize,
    addr: u32,
) -> Result<(), GuestFault> {
    let x = cpu.xmm[register];
    mem.write(addr, [x[0], x[1], x[2], x[3]])
}

const ONE: u32 = 0x45dbc0;

/// `0x0a5bd0`, `eax` the creation data and `esi` the state: the state an
/// object starts from. `al` if its definition gives one.
fn baseline_state(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a5bd0 => {
            reserve(cpu, 8);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.eax;
            cpu.ecx = mem.u32(cpu.edi.wrapping_add(4))?;
            cpu.ebx = u32::from_be_bytes(*b"obje");
            mem.write(cpu.esp.wrapping_add(0xb), [0])?;
            mem.call(cpu, 0x122c10, 0x0a5be9)
        }
        0x0a5be9 => {
            logic_flags(cpu, cpu.eax);
            if cpu.eax == 0 {
                let answer = mem.u8(cpu.esp.wrapping_add(0xb))?;
                set_low(&mut cpu.eax, answer);
                return baseline_done(cpu, mem);
            }
            baseline_defaults(cpu, mem)
        }
        _ => {
            let scale = load_float(cpu, mem, 0, cpu.edi.wrapping_add(0x20))?;
            cpu.xmm[1] = [0; 16];
            let Some(positive) = above_zero(cpu, scale) else {
                cpu.eip = 0x0a5cdf;
                return Ok(TransferAbi::fault(0));
            };
            if positive {
                store_float(cpu, mem, 0, cpu.esi.wrapping_add(0x24))?;
                load_float(cpu, mem, 0, ONE)?;
            } else {
                load_float(cpu, mem, 0, ONE)?;
                store_float(cpu, mem, 0, cpu.esi.wrapping_add(0x24))?;
            }
            baseline_flags(cpu, mem)
        }
    }
}

fn baseline_defaults(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.edi.wrapping_add(4))?;
    cpu.ecx = mem.u32(TAGS)?;
    cpu.eax = (cpu.eax & 0xffff) << 4;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(8))?;
    cpu.eax = mem.u32(0x468788)?;
    mem.set_u32(cpu.esp.wrapping_add(0xc), cpu.edx)?;
    cpu.edx = mem.u32(cpu.eax)?;
    load_float(cpu, mem, 0, ONE)?;
    cpu.ecx = cpu.esi;
    mem.set_u32(cpu.ecx, cpu.edx)?;
    cpu.edx = copy(mem, cpu.eax.wrapping_add(4), cpu.ecx.wrapping_add(4))?;
    cpu.eax = copy(mem, cpu.eax.wrapping_add(8), cpu.ecx.wrapping_add(8))?;
    cpu.ecx = mem.u32(0x4687a8)?;
    cpu.ebx = mem.u32(cpu.ecx)?;
    cpu.edx = cpu.esi.wrapping_add(0xc);
    cpu.eax = cpu.edx;
    mem.set_u32(cpu.eax, cpu.ebx)?;
    cpu.ebx = copy(mem, cpu.ecx.wrapping_add(4), cpu.eax.wrapping_add(4))?;
    cpu.ecx = copy(mem, cpu.ecx.wrapping_add(8), cpu.eax.wrapping_add(8))?;
    cpu.eax = mem.u32(0x4687b0)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(cpu.eax)?;
    cpu.ecx = cpu.esi.wrapping_add(0x18);
    cpu.ebx = cpu.ecx;
    mem.set_u32(cpu.ebx, cpu.ebp)?;
    cpu.ebp = copy(mem, cpu.eax.wrapping_add(4), cpu.ebx.wrapping_add(4))?;
    cpu.eax = copy(mem, cpu.eax.wrapping_add(8), cpu.ebx.wrapping_add(8))?;
    store_float(cpu, mem, 0, cpu.esi.wrapping_add(0x24))?;
    cpu.eax = mem.u32(cpu.edi)?;
    cpu.ebp = u32::MAX;
    logic_flags(cpu, cpu.ebp);
    cmp(cpu, cpu.eax, cpu.ebp);
    if cpu.eax != u32::MAX {
        cpu.edi = mem.u32(cpu.esp.wrapping_add(0x10))?;
        if let Some(placement) = scenario_placement(cpu, mem)? {
            cpu.edi = placement;
            cpu.eax = placement.wrapping_add(8);
            cpu.ebp = mem.u32(cpu.eax)?;
            cpu.ebx = cpu.esi;
            mem.set_u32(cpu.ebx, cpu.ebp)?;
            cpu.ebp = copy(mem, cpu.eax.wrapping_add(4), cpu.ebx.wrapping_add(4))?;
            cpu.eax = copy(mem, cpu.eax.wrapping_add(8), cpu.ebx.wrapping_add(8))?;
            cpu.eax = cpu.edi.wrapping_add(0x14);
            return mem.call(cpu, 0x11df60, 0x0a5cd7);
        }
    }
    cpu.xmm[1] = [0; 16];
    baseline_flags(cpu, mem)
}

/// The scenario placement at index `eax` of the type of the definition
/// `edi`, when its type keeps placements and the index is in range.
fn scenario_placement(cpu: &mut CpuAbi, mem: &Guest) -> Result<Option<u32>, GuestFault> {
    cpu.edi = word(mem, cpu.edi)? as i16 as u32;
    cpu.ebx = type_definition(mem, cpu.edi)?;
    for offset in [0xa, 0xc] {
        let block = word(mem, cpu.ebx.wrapping_add(offset))?;
        sub_flags(cpu, u32::from(block), cpu.ebp, 16);
        if block == cpu.ebp as u16 {
            return Ok(None);
        }
    }
    cpu.edi = cpu.ebx;
    cpu.ebp = word(mem, cpu.edi.wrapping_add(0xe))? as i16 as u32;
    cpu.edi = word(mem, cpu.edi.wrapping_add(0xa))? as i16 as u32;
    let scenario = mem.u32(SCENARIO)?;
    add_flags(cpu, cpu.edi, scenario);
    cpu.edi = cpu.edi.wrapping_add(scenario);
    logic_flags(cpu, cpu.eax);
    if (cpu.eax as i32) < 0 {
        cpu.ebx = 0;
        logic_flags(cpu, 0);
    } else {
        cpu.ebx = mem.u32(cpu.edi)?.wrapping_sub(1);
        cmp(cpu, cpu.ebx, cpu.eax);
        if (cpu.ebx as i32) < cpu.eax as i32 {
            return Ok(None);
        }
        cpu.ebx = cpu.eax;
    }
    cmp(cpu, cpu.ebx, cpu.eax);
    if cpu.ebx != cpu.eax {
        return Ok(None);
    }
    cpu.ebx = mem.u32(cpu.edi.wrapping_add(4))?;
    cpu.eax = cpu.eax.wrapping_mul(cpu.ebp);
    add_flags(cpu, cpu.eax, cpu.ebx);
    cpu.eax = cpu.eax.wrapping_add(cpu.ebx);
    Ok(Some(cpu.eax))
}

/// The state's flags, from the definition's model.
fn baseline_flags(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(cpu.esp.wrapping_add(0x10))?;
    set_low(&mut cpu.edx, 1);
    mem.write(cpu.esi.wrapping_add(0x50), [1])?;
    mem.write(cpu.esi.wrapping_add(0x61), [0])?;
    mem.write(cpu.esi.wrapping_add(0x44), [1])?;
    mem.write(cpu.esi.wrapping_add(0x4c), [1])?;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x38))?;
    cmp(cpu, cpu.eax, u32::MAX);
    cpu.ebp = pop(cpu, mem)?;
    if cpu.eax != u32::MAX {
        cpu.ecx = mem.u32(TAGS)?;
        cpu.eax = (cpu.eax & 0xffff) << 4;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(8))?;
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x60))?;
        logic_flags(cpu, cpu.ecx);
        if cpu.ecx as i32 > 0 {
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x64))?;
            for (field, flag, pc) in [(0x28, 0x40, 0x0a5d42), (0x8c, 0x48, 0x0a5d54)] {
                let value = load_float(cpu, mem, 2, cpu.ecx.wrapping_add(field))?;
                let Some(positive) = above_zero(cpu, value) else {
                    cpu.eip = pc;
                    return Ok(TransferAbi::fault(0));
                };
                if positive {
                    store_float(cpu, mem, 0, cpu.esi.wrapping_add(flag))?;
                }
            }
            let variant = mem.u8(cpu.ecx.wrapping_add(0xe0))?;
            set_low(&mut cpu.ecx, variant);
            mem.write(cpu.esi.wrapping_add(0x61), [variant])?;
        }
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x70))?;
        logic_flags(cpu, cpu.ecx);
        if cpu.ecx as i32 > 0 {
            set_low(&mut cpu.eax, cpu.ecx as u8);
            mem.write(cpu.esi.wrapping_add(0x50), [cpu.ecx as u8])?;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    set_low(&mut cpu.eax, cpu.edx as u8);
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 8);
    mem.ret(cpu, 0)
}

fn baseline_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 8);
    mem.ret(cpu, 0)
}

/// `0x0a5d90`, `eax` the placement, `ebx` the creation data, `edi` the
/// state's flags: fill a placement from a replicated state.
fn placement_data(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x0a5d90 {
        cpu.ecx = mem.u32(cpu.ebx)?;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = mem.u32(cpu.esp.wrapping_add(8))?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.eax;
        set_low(&mut cpu.eax, 0);
        logic_flags(cpu, 0);
        cmp(cpu, cpu.ecx, u32::MAX);
        if cpu.ecx != u32::MAX {
            return placement_done(cpu, mem);
        }
        cpu.eax = mem.u32(cpu.ebx.wrapping_add(4))?;
        push(cpu, mem, 0)?;
        push(cpu, mem, u32::MAX)?;
        push(cpu, mem, cpu.eax)?;
        return mem.call(cpu, 0x0b7930, 0x0a5db2);
    }
    let flags = mem.u32(cpu.esi.wrapping_add(0x18))? | 0x12;
    mem.set_u32(cpu.esi.wrapping_add(0x18), flags)?;
    cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0xc))?;
    mem.set_u32(cpu.esi.wrapping_add(0xa8), cpu.ecx)?;
    if wanted(cpu, mem, 2)? {
        cpu.eax = cpu.ebp;
        cpu.ecx = mem.u32(cpu.eax)?;
        cpu.edx = cpu.esi.wrapping_add(0x1c);
        mem.set_u32(cpu.edx, cpu.ecx)?;
        cpu.ecx = copy(mem, cpu.eax.wrapping_add(4), cpu.edx.wrapping_add(4))?;
        cpu.eax = copy(mem, cpu.eax.wrapping_add(8), cpu.edx.wrapping_add(8))?;
        taken(cpu, mem, 2)?;
    }
    if wanted(cpu, mem, 4)? {
        cpu.ecx = cpu.ebp.wrapping_add(0xc);
        cpu.eax = mem.u32(cpu.ecx)?;
        cpu.edx = cpu.esi.wrapping_add(0x28);
        mem.set_u32(cpu.edx, cpu.eax)?;
        cpu.eax = copy(mem, cpu.ecx.wrapping_add(4), cpu.edx.wrapping_add(4))?;
        cpu.ecx = copy(mem, cpu.ecx.wrapping_add(8), cpu.edx.wrapping_add(8))?;
        cpu.edx = cpu.ebp.wrapping_add(0x18);
        cpu.ecx = mem.u32(cpu.edx)?;
        cpu.eax = cpu.esi.wrapping_add(0x34);
        mem.set_u32(cpu.eax, cpu.ecx)?;
        cpu.ecx = copy(mem, cpu.edx.wrapping_add(4), cpu.eax.wrapping_add(4))?;
        cpu.edx = copy(mem, cpu.edx.wrapping_add(8), cpu.eax.wrapping_add(8))?;
        taken(cpu, mem, 4)?;
    }
    if wanted(cpu, mem, 8)? {
        cpu.eax = copy(mem, cpu.ebp.wrapping_add(0x24), cpu.esi.wrapping_add(0x58))?;
        taken(cpu, mem, 8)?;
    }
    if wanted(cpu, mem, 0x10)? {
        cpu.ecx = cpu.ebp.wrapping_add(0x28);
        cpu.eax = mem.u32(cpu.ecx)?;
        cpu.edx = cpu.esi.wrapping_add(0x40);
        mem.set_u32(cpu.edx, cpu.eax)?;
        cpu.eax = copy(mem, cpu.ecx.wrapping_add(4), cpu.edx.wrapping_add(4))?;
        cpu.ecx = copy(mem, cpu.ecx.wrapping_add(8), cpu.edx.wrapping_add(8))?;
        taken(cpu, mem, 0x10)?;
    }
    if wanted(cpu, mem, 0x20)? {
        cpu.ebp = cpu.ebp.wrapping_add(0x34);
        cpu.edx = mem.u32(cpu.ebp)?;
        cpu.esi = cpu.esi.wrapping_add(0x4c);
        mem.set_u32(cpu.esi, cpu.edx)?;
        cpu.eax = copy(mem, cpu.ebp.wrapping_add(4), cpu.esi.wrapping_add(4))?;
        cpu.ecx = copy(mem, cpu.ebp.wrapping_add(8), cpu.esi.wrapping_add(8))?;
        taken(cpu, mem, 0x20)?;
    }
    set_low(&mut cpu.eax, 1);
    placement_done(cpu, mem)
}

/// `test byte [edi], bit`.
fn wanted(cpu: &mut CpuAbi, mem: &Guest, bit: u8) -> Result<bool, GuestFault> {
    let set = mem.u8(cpu.edi)? & bit;
    test8(cpu, set);
    Ok(set != 0)
}

/// `and dword [edi], !bit`.
fn taken(cpu: &mut CpuAbi, mem: &mut Guest, bit: u32) -> Result<(), GuestFault> {
    let left = mem.u32(cpu.edi)? & !bit;
    logic_flags(cpu, left);
    mem.set_u32(cpu.edi, left)
}

fn placement_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `0x0a6430`, `esi` an object, `edi` the state and a mask of its fields on
/// the stack: apply a replicated update.
fn apply_update(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a6430 => {
            reserve(cpu, 0x10);
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = mem.u32(cpu.esp.wrapping_add(0x18))?;
            test8(cpu, cpu.ebx as u8 & 1);
            if cpu.ebx & 1 != 0 {
                let flag = mem.u8(cpu.edi.wrapping_add(0x4d))?;
                set_low(&mut cpu.eax, flag);
                test8(cpu, flag);
                if flag != 0 {
                    push(cpu, mem, cpu.esi)?;
                    return mem.call(cpu, 0x0dc0a0, 0x0a644a);
                }
            }
            apply_motion(cpu, mem)
        }
        0x0a644a => apply_motion(cpu, mem),
        0x0a64e0 => {
            // neg al; sbb eax, eax; neg eax
            cpu.eax = u32::from(cpu.eax as u8 != 0).wrapping_neg();
            push(cpu, mem, cpu.ebx)?;
            sub_flags(cpu, 0, cpu.eax, 32);
            cpu.eax = cpu.eax.wrapping_neg();
            cpu.ebp = cpu.eax;
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.esi)?;
            mem.call(cpu, 0x0a9f70, 0x0a64f0)
        }
        0x0a64f0 => {
            cpu.ecx = mem.u32(cpu.esp.wrapping_add(8))?;
            cpu.edx = mem.u32(cpu.esp.wrapping_add(0xc))?;
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = mem.u32(cpu.esp.wrapping_add(0x14))?;
            push(cpu, mem, cpu.edx)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = mem.u32(cpu.esp.wrapping_add(0x20))?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.edx = cpu.esi;
            mem.call(cpu, 0x0aa260, 0x0a650c)
        }
        0x0a650c => {
            cpu.ebx = mem.u32(cpu.esp.wrapping_add(0x1c))?;
            cpu.ebp = pop(cpu, mem)?;
            apply_scale(cpu, mem)
        }
        0x0a6524 => apply_damage(cpu, mem),
        0x0a6574 => apply_regions(cpu, mem),
        0x0a65bb => {
            cpu.ebx = mem.u32(cpu.esp.wrapping_add(0x18))?;
            apply_attached(cpu, mem)
        }
        _ => update_applied(cpu, mem, true),
    }
}

/// Position, facing and velocity, for an object without a parent.
fn apply_motion(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = cpu.ebx & 2;
    logic_flags(cpu, cpu.ecx);
    if cpu.ecx == 0 {
        test8(cpu, cpu.ebx as u8 & 0x34);
        if cpu.ebx & 0x34 == 0 {
            return apply_scale(cpu, mem);
        }
    }
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.eax = (cpu.esi & 0xffff) * 3;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.edx.wrapping_add(cpu.eax * 4);
    cpu.eax = mem.u32(cpu.ebp.wrapping_add(8))?;
    let parent = mem.u32(cpu.eax.wrapping_add(0x14))?;
    cmp(cpu, parent, u32::MAX);
    if parent != u32::MAX {
        cpu.ebp = pop(cpu, mem)?;
        return apply_scale(cpu, mem);
    }
    cpu.ebx = 0;
    logic_flags(cpu, 0);
    cmp(cpu, cpu.ecx, cpu.ebx);
    let moved = cpu.ecx != 0;
    for local in [0x10, 0xc, 0x14, 8] {
        mem.set_u32(cpu.esp.wrapping_add(local), 0)?;
    }
    if moved {
        let kind = mem.u8(cpu.ebp.wrapping_add(3))?;
        set_low(&mut cpu.ecx, kind);
        cpu.edx = 1u32.wrapping_shl(cpu.ecx);
        cpu.ebx = cpu.edi;
        test8(cpu, cpu.edx as u8 & 0x1c);
        if cpu.edx & 0x1c != 0 {
            let flags = mem.u8(cpu.eax.wrapping_add(0x12c))? & 0xbf;
            test8(cpu, flags);
            mem.write(cpu.eax.wrapping_add(0x12c), [flags])?;
        }
    }
    let mask = mem.u8(cpu.esp.wrapping_add(0x1c))?;
    set_low(&mut cpu.eax, mask);
    test8(cpu, mask & 4);
    if mask & 4 != 0 {
        cpu.ecx = cpu.edi.wrapping_add(0xc);
        cpu.edx = cpu.edi.wrapping_add(0x18);
        mem.set_u32(cpu.esp.wrapping_add(0x10), cpu.ecx)?;
        mem.set_u32(cpu.esp.wrapping_add(0xc), cpu.edx)?;
    }
    test8(cpu, mask & 0x10);
    if mask & 0x10 != 0 {
        cpu.ecx = cpu.edi.wrapping_add(0x28);
        mem.set_u32(cpu.esp.wrapping_add(0x14), cpu.ecx)?;
    }
    test8(cpu, mask & 0x20);
    if mask & 0x20 != 0 {
        cpu.edx = cpu.edi.wrapping_add(0x34);
        mem.set_u32(cpu.esp.wrapping_add(8), cpu.edx)?;
    }
    push(cpu, mem, cpu.esi)?;
    cpu.edx = 0;
    logic_flags(cpu, 0);
    mem.call(cpu, 0x0a76b0, 0x0a64e0)
}

fn apply_scale(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    test8(cpu, cpu.ebx as u8 & 8);
    if cpu.ebx & 8 != 0 {
        load_float(cpu, mem, 3, cpu.edi.wrapping_add(0x24))?;
        push(cpu, mem, 0)?;
        cpu.eax = cpu.esi;
        return mem.call(cpu, 0x0b7680, 0x0a6524);
    }
    apply_damage(cpu, mem)
}

fn apply_damage(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    test8(cpu, cpu.ebx as u8 & 0x40);
    if cpu.ebx & 0x40 != 0 {
        let alive = mem.u8(cpu.edi.wrapping_add(0x44))?;
        set_low(&mut cpu.eax, alive);
        cpu.ecx = u32::from(alive == 0);
        cpu.eax = cpu.esi & 0xffff;
        logic_flags(cpu, cpu.eax);
        cpu.edx = cpu.eax * 3;
        cpu.eax = mem.u32(OBJECTS)?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x44))?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.edx * 4).wrapping_add(8))?;
        cpu.edx = copy(mem, cpu.edi.wrapping_add(0x40), cpu.eax.wrapping_add(0xec))?;
        mem.write(cpu.eax.wrapping_add(0x106), (cpu.ecx as u16).to_le_bytes())?;
    }
    test8(cpu, cpu.ebx as u8);
    if (cpu.ebx as u8 as i8) < 0 {
        let flag = mem.u8(cpu.edi.wrapping_add(0x4c))?;
        set_low(&mut cpu.edx, flag);
        load_float(cpu, mem, 0, cpu.edi.wrapping_add(0x48))?;
        cpu.eax = 0;
        logic_flags(cpu, 0);
        test8(cpu, flag);
        cpu.eax = u32::from(flag == 0);
        push(cpu, mem, cpu.eax)?;
        cpu.eax = cpu.esi;
        return mem.call(cpu, 0x0bf830, 0x0a6574);
    }
    apply_regions(cpu, mem)
}

fn apply_regions(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    test8(cpu, (cpu.ebx >> 8) as u8 & 1);
    if cpu.ebx & 0x100 != 0 {
        cpu.edx = mem.u32(OBJECTS)?;
        cpu.eax = cpu.esi & 0xffff;
        cpu.ecx = cpu.eax * 3;
        cpu.eax = mem.u32(cpu.edx.wrapping_add(0x44))?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.ecx * 4).wrapping_add(8))?;
        cpu.ecx = word(mem, cpu.eax.wrapping_add(0x118))? as i16 as u32;
        // The block's size over ten, by reciprocal.
        let product = i64::from(cpu.ecx as i32) * 0x6666_6667;
        cpu.ecx = u32::from(mem.u8(cpu.edi.wrapping_add(0x50))?);
        cpu.edx = ((product >> 32) as i32 >> 2) as u32;
        cpu.eax = cpu.edx >> 31;
        add_flags(cpu, cpu.eax, cpu.edx);
        cpu.eax = cpu.eax.wrapping_add(cpu.edx);
        cmp(cpu, cpu.eax, cpu.ecx);
        if cpu.eax == cpu.ecx {
            cpu.ecx = cpu.edi.wrapping_add(0x51);
            push(cpu, mem, cpu.ecx)?;
            cpu.ebx = cpu.esi;
            return mem.call(cpu, 0x0bf890, 0x0a65bb);
        }
    }
    apply_attached(cpu, mem)
}

/// The attachment the state names, on an object whose model variant allows.
fn apply_attached(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    test8(cpu, (cpu.ebx >> 8) as u8 & 2);
    let skip = cpu.ebx & 0x200 == 0;
    cpu.ebx = pop(cpu, mem)?;
    if skip {
        return update_applied(cpu, mem, false);
    }
    cpu.eax = cpu.esi & 0xffff;
    cpu.edx = cpu.eax * 3;
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x44))?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(cpu.edx * 4).wrapping_add(8))?;
    cpu.eax = mem.u32(cpu.edx)?;
    cpu.ecx = mem.u32(TAGS)?;
    cpu.eax = (cpu.eax & 0xffff) << 4;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(8))?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x38))?;
    cpu.edx = 0;
    logic_flags(cpu, 0);
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax != u32::MAX {
        cpu.eax = (cpu.eax & 0xffff) << 4;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(8))?;
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x60))?;
        logic_flags(cpu, cpu.ecx);
        if cpu.ecx as i32 > 0 {
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x64))?;
            cpu.edx = mem.u32(cpu.ecx.wrapping_add(0xe0))?;
        }
    }
    cpu.eax = u32::from(mem.u8(cpu.edi.wrapping_add(0x61))?);
    cmp(cpu, cpu.eax, cpu.edx);
    if cpu.eax != cpu.edx {
        return update_applied(cpu, mem, false);
    }
    cpu.eax = 0;
    logic_flags(cpu, 0);
    let first = word(mem, cpu.edi.wrapping_add(0x62))?;
    cpu.eax = u32::from(first);
    logic_flags(cpu, first as i16 as u32);
    if first == 0 {
        let second = word(mem, cpu.edi.wrapping_add(0x64))?;
        sub_flags(cpu, u32::from(second), cpu.eax, 16);
        if second == 0 {
            return update_applied(cpu, mem, false);
        }
    }
    logic_flags(cpu, 0);
    cpu.ecx = u32::from(word(mem, cpu.edi.wrapping_add(0x64))?);
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, cpu.esi)?;
    mem.call(cpu, 0x0dbc80, 0x0a6640)
}

/// Return, or after attaching, tail call the object's wake.
fn update_applied(cpu: &mut CpuAbi, mem: &mut Guest, attached: bool) -> Step {
    release(cpu, 0x10);
    if !attached {
        return mem.ret(cpu, 4);
    }
    mem.set_u32(cpu.esp.wrapping_add(4), cpu.esi)?;
    set_low(&mut cpu.edx, 0);
    logic_flags(cpu, 0);
    Ok(TransferAbi::jump(0x0b9b90))
}

/// Whether the bit stream `edi` has room for one more bit.
fn has_room(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.eax = mem.u32(cpu.edi.wrapping_add(4))?;
    cpu.ecx = mem.u32(cpu.edi.wrapping_add(0x10))?;
    cpu.eax = (cpu.eax << 3).wrapping_sub(cpu.ecx);
    cmp(cpu, cpu.eax, 1);
    Ok(cpu.eax as i32 >= 1)
}

/// Set the bit at the position in `ecx`.
fn set_bit(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.eax = cpu.ecx;
    cpu.edx = ((cpu.eax as i32 >> 31) as u32) & 7;
    cpu.eax = cpu.eax.wrapping_add(cpu.edx);
    cpu.edx = mem.u32(cpu.edi)?;
    cpu.eax = ((cpu.eax as i32 >> 3) as u32).wrapping_add(cpu.edx);
    cpu.ecx = (cpu.ecx as i32 % 8) as u32;
    let mask = 1u32.wrapping_shl(cpu.ecx) as u8;
    set_low(&mut cpu.edx, mask);
    let byte = mem.u8(cpu.eax)? | mask;
    test8(cpu, byte);
    mem.write(cpu.eax, [byte])
}

fn advance(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let at = cpu.edi.wrapping_add(0x10);
    let position = mem.u32(at)?;
    mem.set_u32(at, position.wrapping_add(1))
}

/// Report `ebx` as out of range of `limit` unless below it.
fn over(cpu: &mut CpuAbi, mem: &mut Guest, limit: u32, resume: u32) -> Option<Step> {
    cmp(cpu, cpu.ebx, limit);
    if cpu.ebx < limit {
        return None;
    }
    Some(report(cpu, mem, limit, resume))
}

fn report(cpu: &mut CpuAbi, mem: &mut Guest, limit: u32, resume: u32) -> Step {
    push(cpu, mem, limit)?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, 0x453e78)?;
    cpu.esi = cpu.esp.wrapping_add(0x18);
    mem.write(cpu.esp.wrapping_add(0x18), [0])?;
    mem.call(cpu, 0x0b66f0, resume)
}

/// Write `ebx` in `bits` bits.
fn put(cpu: &mut CpuAbi, mem: &mut Guest, bits: u32, resume: u32) -> Step {
    push(cpu, mem, bits)?;
    cpu.edx = cpu.ebx;
    cpu.eax = cpu.edi;
    mem.call(cpu, 0x195720, resume)
}

fn put_checked(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    limit: u32,
    bits: u32,
    reported: u32,
    written: u32,
) -> Step {
    match over(cpu, mem, limit, reported) {
        Some(step) => step,
        None => put(cpu, mem, bits, written),
    }
}

/// `ebx = byte [ebp+field]`, then write it.
fn put_byte(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    field: u32,
    (limit, bits): (u32, u32),
    reported: u32,
    written: u32,
) -> Step {
    cpu.ebx = u32::from(mem.u8(cpu.ebp.wrapping_add(field))?);
    put_checked(cpu, mem, limit, bits, reported, written)
}

/// `ebx` = the signed byte at `ebp+8` plus one, then write it.
fn put_team(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebx = (mem.u8(cpu.ebp.wrapping_add(8))? as i8 as u32).wrapping_add(1);
    put_checked(cpu, mem, 0x80, 7, 0x0a6711, 0x0a671f)
}

/// `0x0a6660`, `edi` a bit stream and the creation data on the stack: encode
/// an object's creation.
fn encode_creation(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a6660 => {
            reserve(cpu, 0x100);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = mem.u32(cpu.esp.wrapping_add(0x10c))?;
            cpu.ecx = mem.u32(cpu.ebp.wrapping_add(4))?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            mem.call(cpu, 0x0aa8e0, 0x0a6679)
        }
        0x0a6679 => {
            if has_room(cpu, mem)? {
                let index = mem.u32(cpu.ebp)?;
                cmp(cpu, index, u32::MAX);
                if index != u32::MAX {
                    set_bit(cpu, mem)?;
                }
            }
            advance(cpu, mem)?;
            cpu.ebx = mem.u32(cpu.ebp)?;
            cmp(cpu, cpu.ebx, u32::MAX);
            if cpu.ebx == u32::MAX {
                return put_team(cpu, mem);
            }
            put_checked(cpu, mem, 0x2000, 0xd, 0x0a66dd, 0x0a66eb)
        }
        0x0a66dd => {
            release(cpu, 0xc);
            put(cpu, mem, 0xd, 0x0a66eb)
        }
        0x0a66eb => put_team(cpu, mem),
        0x0a6711 => {
            release(cpu, 0xc);
            put(cpu, mem, 7, 0x0a671f)
        }
        0x0a671f => {
            for field in [0xc, 0xd, 0xe] {
                let byte = mem.u8(cpu.ebp.wrapping_add(field))?;
                set_low(&mut cpu.eax, byte);
                test8(cpu, byte);
                if byte != 0 {
                    if has_room(cpu, mem)? {
                        set_bit(cpu, mem)?;
                    }
                    advance(cpu, mem)?;
                    return put_byte(cpu, mem, 0xc, (0x40, 6), 0x0a679b, 0x0a67a9);
                }
            }
            cpu.eax = mem.u32(cpu.edi.wrapping_add(0x10))?;
            cpu.esi = pop(cpu, mem)?;
            cpu.eax = cpu.eax.wrapping_add(1);
            cpu.ebp = pop(cpu, mem)?;
            mem.set_u32(cpu.edi.wrapping_add(0x10), cpu.eax)?;
            cpu.ebx = pop(cpu, mem)?;
            release(cpu, 0x100);
            mem.ret(cpu, 4)
        }
        0x0a679b => {
            release(cpu, 0xc);
            put(cpu, mem, 6, 0x0a67a9)
        }
        0x0a67a9 => put_byte(cpu, mem, 0xd, (0x40, 6), 0x0a67c8, 0x0a67d6),
        0x0a67c8 => {
            release(cpu, 0xc);
            put(cpu, mem, 6, 0x0a67d6)
        }
        0x0a67d6 => put_byte(cpu, mem, 0xe, (0x10, 4), 0x0a67f5, 0x0a6803),
        0x0a67f5 => {
            release(cpu, 0xc);
            put(cpu, mem, 4, 0x0a6803)
        }
        _ => {
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            release(cpu, 0x100);
            mem.ret(cpu, 4)
        }
    }
}

/// Read `bits` bits into `eax`.
fn take(cpu: &mut CpuAbi, mem: &mut Guest, bits: u32, resume: u32) -> Step {
    push(cpu, mem, bits)?;
    mem.call(cpu, 0x1959c0, resume)
}

/// `0x0a6810`, `eax` a bit stream and `esi` the creation data: decode an
/// object's creation. `al` if it is valid.
fn decode_creation(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a6810 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.eax;
            push(cpu, mem, 9)?;
            cpu.ebp = u32::MAX;
            logic_flags(cpu, cpu.ebp);
            mem.call(cpu, 0x1959c0, 0x0a681f)
        }
        0x0a681f => {
            cpu.ebx = mem.u32(SCENARIO)?;
            cpu.eax = cpu.eax.wrapping_sub(1);
            if let Some(object_name) = scenario_name(cpu, mem)? {
                cpu.ebp = object_name;
            }
            mem.set_u32(cpu.esi.wrapping_add(4), cpu.ebp)?;
            mem.call(cpu, 0x1957d0, 0x0a685e)
        }
        0x0a685e => {
            let present = cpu.eax as u8;
            test8(cpu, present);
            if present != 0 {
                return take(cpu, mem, 0xd, 0x0a6869);
            }
            mem.set_u32(cpu.esi, u32::MAX)?;
            take(cpu, mem, 7, 0x0a687a)
        }
        0x0a6869 => {
            mem.set_u32(cpu.esi, cpu.eax)?;
            take(cpu, mem, 7, 0x0a687a)
        }
        0x0a687a => {
            let team = cpu.eax as u8;
            let (carry, valid) = (cpu.eflags & 1, cpu.eflags_defined & 1);
            sub_flags(cpu, u32::from(team), 1, 8);
            cpu.eflags = (cpu.eflags & !1) | carry;
            cpu.eflags_defined = (cpu.eflags_defined & !1) | valid;
            set_low(&mut cpu.eax, team.wrapping_sub(1));
            mem.write(cpu.esi.wrapping_add(8), [team.wrapping_sub(1)])?;
            mem.call(cpu, 0x1957d0, 0x0a6884)
        }
        0x0a6884 => {
            let present = cpu.eax as u8;
            test8(cpu, present);
            if present != 0 {
                return take(cpu, mem, 6, 0x0a688f);
            }
            for field in [0xc, 0xd, 0xe] {
                mem.write(cpu.esi.wrapping_add(field), [0])?;
            }
            decoded(cpu, mem)
        }
        0x0a688f => {
            push(cpu, mem, 6)?;
            mem.write(cpu.esi.wrapping_add(0xc), [cpu.eax as u8])?;
            mem.call(cpu, 0x1959c0, 0x0a6899)
        }
        0x0a6899 => {
            push(cpu, mem, 4)?;
            mem.write(cpu.esi.wrapping_add(0xd), [cpu.eax as u8])?;
            mem.call(cpu, 0x1959c0, 0x0a68a3)
        }
        _ => {
            mem.write(cpu.esi.wrapping_add(0xe), [cpu.eax as u8])?;
            decoded(cpu, mem)
        }
    }
}

/// The scenario's object name at the index in `eax`.
fn scenario_name(cpu: &mut CpuAbi, mem: &Guest) -> Result<Option<u32>, GuestFault> {
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax == u32::MAX {
        return Ok(None);
    }
    cpu.ebp = u32::MAX;
    logic_flags(cpu, cpu.ebp);
    logic_flags(cpu, cpu.ebx);
    if cpu.ebx == 0 {
        return Ok(None);
    }
    cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0x3d8))?;
    logic_flags(cpu, cpu.ecx);
    if cpu.ecx as i32 <= 0 {
        return Ok(None);
    }
    logic_flags(cpu, cpu.eax);
    let mut inside = false;
    if (cpu.eax as i32) < 0 {
        cpu.ecx = 0;
        logic_flags(cpu, 0);
    } else {
        cpu.ecx = cpu.ecx.wrapping_sub(1);
        cmp(cpu, cpu.eax, cpu.ecx);
        inside = cpu.eax as i32 <= cpu.ecx as i32;
    }
    if !inside {
        cmp(cpu, cpu.ecx, cpu.eax);
        if cpu.ecx != cpu.eax {
            return Ok(None);
        }
    }
    cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0x3dc))?;
    Ok(Some(
        mem.u32(cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4)))?,
    ))
}

fn decoded(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(cpu.edi.wrapping_add(4))?;
    cpu.eax = mem.u32(cpu.edi.wrapping_add(0x10))?;
    cpu.edx <<= 3;
    cmp(cpu, cpu.eax, cpu.edx);
    let mut valid = false;
    if cpu.eax as i32 <= cpu.edx as i32 {
        let name = mem.u32(cpu.esi.wrapping_add(4))?;
        cmp(cpu, name, u32::MAX);
        valid = name != u32::MAX;
    }
    set_low(&mut cpu.eax, u8::from(valid));
    if !valid {
        logic_flags(cpu, 0);
    }
    let team = mem.u8(cpu.esi.wrapping_add(8))?;
    set_low(&mut cpu.ecx, team);
    sub_flags(cpu, u32::from(team), 0xff, 8);
    if team != 0xff {
        let mut known = false;
        test8(cpu, u8::from(valid));
        if valid {
            test8(cpu, team);
            if team as i8 >= 0 {
                cpu.eax = team as i8 as u32;
                let count = mem.u32(cpu.ebx.wrapping_add(0x120))?;
                cmp(cpu, cpu.eax, count);
                known = (cpu.eax as i32) < count as i32;
            }
        }
        set_low(&mut cpu.eax, u8::from(known));
        if !known {
            logic_flags(cpu, 0);
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `0x0a6900`, `ecx` a pointer to the changed fields and `edx` the answer:
/// the smallest update priority any of them asks.
fn update_requirements(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(cpu.ecx)?;
    cpu.eax = 0x7fff_ffff;
    for (fields, cap) in [
        (2, 0x3a),
        (4, 0x1f),
        (8, 0x11),
        (0x30, 0x21),
        (0x40, 0x13),
        (0x80, 0x13),
        (1, 0x0b),
        (0x100, 0x3e),
    ] {
        if cpu.ecx & fields != 0 {
            cpu.eax = cpu.eax.min(cap);
        }
    }
    if cpu.ecx & 0x200 != 0 {
        cmp(cpu, cpu.eax, 0x2f);
        if cpu.eax > 0x2f {
            cpu.eax = 0x2f;
            mem.set_u32(cpu.edx, cpu.eax)?;
            return mem.ret(cpu, 0);
        }
    }
    cmp(cpu, cpu.eax, 0x7fff_ffff);
    if cpu.eax == 0x7fff_ffff {
        cpu.eax = 0;
        logic_flags(cpu, 0);
    }
    mem.set_u32(cpu.edx, cpu.eax)?;
    mem.ret(cpu, 0)
}

/// `0x0a73b0`, the creation data on the stack: the object of the scenario
/// placement it names, made anew. -1 if it names none.
fn create_by_scenario_index(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a73b0 => find_placement(cpu, mem),
        0x0a7431 => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                return mem.call(cpu, 0x0a7ab0, 0x0a743b);
            }
            make_placement(cpu, mem)
        }
        0x0a743b => make_placement(cpu, mem),
        _ => {
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            cpu.edi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

fn find_placement(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(cpu.esp.wrapping_add(4))?;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(4))?;
    cpu.ecx = mem.u32(TAGS)?;
    cpu.eax = (cpu.eax & 0xffff) << 4;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(8))?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = word(mem, cpu.eax)? as i16 as u32;
    cpu.eax = type_definition(mem, cpu.ebp)?;
    cpu.ecx = u32::MAX;
    logic_flags(cpu, cpu.ecx);
    let block = word(mem, cpu.eax.wrapping_add(0xa))?;
    sub_flags(cpu, u32::from(block), 0xffff, 16);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.ecx;
    let mut kept = block != 0xffff;
    if kept {
        let names = word(mem, cpu.eax.wrapping_add(0xc))?;
        sub_flags(cpu, u32::from(names), 0xffff, 16);
        kept = names != 0xffff;
    }
    if !kept {
        cpu.eax = cpu.edi;
        cpu.edi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
        return mem.ret(cpu, 4);
    }
    cpu.ecx = word(mem, cpu.eax.wrapping_add(0xa))? as i16 as u32;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = mem.u32(SCENARIO)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = word(mem, cpu.eax.wrapping_add(0xe))? as i16 as u32;
    cpu.eax = mem.u32(cpu.edx)?;
    add_flags(cpu, cpu.ecx, cpu.ebx);
    cpu.ecx = cpu.ecx.wrapping_add(cpu.ebx);
    logic_flags(cpu, cpu.eax);
    let mut inside = true;
    if (cpu.eax as i32) < 0 {
        cpu.edx = 0;
        logic_flags(cpu, 0);
    } else {
        cpu.edx = mem.u32(cpu.ecx)?.wrapping_sub(1);
        cmp(cpu, cpu.edx, cpu.eax);
        inside = cpu.edx as i32 >= cpu.eax as i32;
        if inside {
            cpu.edx = cpu.eax;
        }
    }
    if inside {
        cmp(cpu, cpu.edx, cpu.eax);
        inside = cpu.edx == cpu.eax;
    }
    if !inside {
        cpu.esi = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        cpu.eax = cpu.edi;
        cpu.edi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
        return mem.ret(cpu, 4);
    }
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(4))?;
    cpu.eax = cpu.eax.wrapping_mul(cpu.esi);
    add_flags(cpu, cpu.eax, cpu.edx);
    cpu.eax = cpu.eax.wrapping_add(cpu.edx);
    cpu.esi = cpu.eax;
    cpu.edi = cpu.esi.wrapping_add(0x28);
    mem.call(cpu, 0x0bf760, 0x0a7431)
}

/// Make the placement at `esi` if its name still points at the same object.
fn make_placement(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = type_definition(mem, cpu.ebp)?;
    cpu.eax = word(mem, cpu.ecx.wrapping_add(0xc))? as i16 as u32;
    let name = word(mem, cpu.esi)?;
    cpu.ecx = (cpu.ecx & !0xffff) | u32::from(name);
    add_flags(cpu, cpu.eax, cpu.ebx);
    cpu.eax = cpu.eax.wrapping_add(cpu.ebx);
    sub_flags(cpu, u32::from(name), 0xffff, 16);
    let mut same = name != 0xffff;
    if same {
        logic_flags(cpu, name as i16 as u32);
        if (name as i16) < 0 {
            cpu.edx = 0;
            logic_flags(cpu, 0);
        } else {
            cpu.edx = mem.u32(cpu.eax)?;
            cpu.edi = name as i16 as u32;
            cpu.edx = cpu.edx.wrapping_sub(1);
            cmp(cpu, cpu.edi, cpu.edx);
            if cpu.edi as i32 <= cpu.edx as i32 {
                cpu.edx = cpu.edi;
            }
        }
        cpu.ecx = name as i16 as u32;
        cmp(cpu, cpu.edx, cpu.ecx);
        same = cpu.edx == cpu.ecx;
    }
    if same {
        cpu.edx = cpu.ecx.wrapping_mul(5);
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(cpu.edx * 8).wrapping_add(4))?;
        cpu.ecx = mem.u32(cpu.esp.wrapping_add(0x14))?;
        let definition = mem.u32(cpu.ecx.wrapping_add(4))?;
        cmp(cpu, cpu.edx, definition);
        same = cpu.edx == definition;
    }
    if !same {
        cpu.esi = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        cpu.edi = pop(cpu, mem)?;
        cpu.eax = u32::MAX;
        logic_flags(cpu, cpu.eax);
        cpu.ebp = pop(cpu, mem)?;
        return mem.ret(cpu, 4);
    }
    cpu.ecx = mem.u32(cpu.ecx)?;
    push(cpu, mem, 0)?;
    push(cpu, mem, 0)?;
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.eax = cpu.esi;
    mem.call(cpu, 0x0bf0f0, 0x0a7490)
}

/// The baseline can raise #XM on either resume. Record it after releasing guest memory.
fn resume(site: &Site, pc: u32, cpu: &mut CpuAbi, ctx: &mut ExecCtx) -> Step {
    let transfer = run(site, pc, cpu, &mut ctx.memory())?;
    if transfer != TransferAbi::fault(0) {
        return Ok(transfer);
    }
    let pc = cpu.eip;
    Ok(TransferAbi::fault(ctx.emit(
        runtime::Event::GuestException {
            pc,
            saved_eip: pc,
            exception: GuestException::SimdException,
            backtrace: ctx.backtrace(pc),
        },
    )))
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown object type entry at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate object type entry or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected object type entry at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            run(site, entry, cpu, &mut ctx.memory())
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                resume(site, pc, cpu, ctx)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
