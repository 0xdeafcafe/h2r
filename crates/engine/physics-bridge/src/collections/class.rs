//! `hkClass`: a type's reflection record. Enum and member indices count the
//! parent's first.

use super::{HUNG, Step, vcall};
use crate::callback_abi::*;
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

const VTABLE: u32 = 0x41_1e40;
const REFERENCES: u32 = 6;
const NAME: u32 = 8;
const PARENT: u32 = 0xc;
const ENUMS: u32 = 0x18;
const NUM_ENUMS: u32 = 0x1c;
const MEMBERS: u32 = 0x20;
const NUM_MEMBERS: u32 = 0x24;

/// Virtual slots.
const GET_CLASS: u32 = 0xc;
const GET_ENUM: u32 = 0x18;
const GET_NUM_ENUMS: u32 = 0x1c;
const GET_MEMBER: u32 = 0x20;
const GET_NUM_MEMBERS: u32 = 0x24;

const STRNCPY: u32 = 0x2d_8d60;
const STRLEN: u32 = 0x2d_8d80;
/// Longer parent chains than any real class has.
const MAX_DEPTH: u32 = 0x1000;

/// Each `hkClassCinfo` word's offset, in argument order, from 8 on in the
/// class: name, parent, the interface count and the declared tables.
const CINFO: [u32; 8] = [0, 8, 4, 0xc, 0x10, 0x14, 0x18, 0x1c];

fn field(index: usize) -> u32 {
    NAME + 4 * index as u32
}

fn header(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    count_pc: u32,
    vtable_pc: u32,
) -> Result<(), GuestFault> {
    set_word(cpu, mem, count_pc, cpu.eax.wrapping_add(REFERENCES), 1)?;
    write(cpu, mem, vtable_pc, cpu.eax, VTABLE)
}

pub(super) fn from_cinfo(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.ecx;
    cpu.ecx = stack(cpu, mem, 0x2d_96c2, 4)?;
    header(cpu, mem, 0x2d_96c6, 0x2d_96cc)?;
    let copies = [
        (pc + 0x12, 0x2d_96d4),
        (0x2d_96d7, 0x2d_96da),
        (0x2d_96dd, 0x2d_96e0),
        (0x2d_96e3, 0x2d_96e6),
        (0x2d_96e9, 0x2d_96ec),
        (0x2d_96ef, 0x2d_96f2),
        (0x2d_96f5, 0x2d_96f8),
    ];
    for (index, (load, store)) in copies.into_iter().enumerate() {
        cpu.edx = read(cpu, mem, load, cpu.ecx.wrapping_add(CINFO[index]))?;
        let to = cpu.eax.wrapping_add(field(index));
        write(cpu, mem, store, to, cpu.edx)?;
    }
    cpu.ecx = read(cpu, mem, 0x2d_96fb, cpu.ecx.wrapping_add(CINFO[7]))?;
    write(cpu, mem, 0x2d_96fe, cpu.eax.wrapping_add(field(7)), cpu.ecx)?;
    ret(cpu, mem, 0x2d_9701, 4)
}

/// Writes the cinfo back, all but its two enum words.
pub(super) fn cinfo(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = read(cpu, mem, pc, cpu.ecx.wrapping_add(field(0)))?;
    cpu.eax = stack(cpu, mem, 0x2d_9573, 4)?;
    write(cpu, mem, 0x2d_9577, cpu.eax, cpu.edx)?;
    for (index, load, store) in [
        (1, 0x2d_9579, 0x2d_957c),
        (2, 0x2d_957f, 0x2d_9582),
        (3, 0x2d_9585, 0x2d_9588),
        (6, 0x2d_958b, 0x2d_958e),
    ] {
        cpu.edx = read(cpu, mem, load, cpu.ecx.wrapping_add(field(index)))?;
        let to = cpu.eax.wrapping_add(CINFO[index]);
        write(cpu, mem, store, to, cpu.edx)?;
    }
    cpu.ecx = read(cpu, mem, 0x2d_9591, cpu.ecx.wrapping_add(field(7)))?;
    write(cpu, mem, 0x2d_9594, cpu.eax.wrapping_add(CINFO[7]), cpu.ecx)?;
    ret(cpu, mem, 0x2d_9597, 4)
}

/// The eight cinfo words as arguments.
pub(super) fn construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = stack(cpu, mem, pc, 8)?;
    cpu.eax = cpu.ecx;
    cpu.ecx = stack(cpu, mem, 0x2d_9756, 4)?;
    write(cpu, mem, 0x2d_975a, cpu.eax.wrapping_add(field(0)), cpu.ecx)?;
    // Each step loads argument `n` into one register and stores the one
    // before it from the other.
    let steps = [
        (0x2d_975d, 0x2d_9761),
        (0x2d_9764, 0x2d_9768),
        (0x2d_976b, 0x2d_976f),
        (0x2d_9772, 0x2d_9776),
        (0x2d_9779, 0x2d_977d),
    ];
    for (n, (load, store)) in (3..).zip(steps) {
        let loaded = stack(cpu, mem, load, 4 * n)?;
        let previous = if n % 2 == 1 {
            cpu.ecx = loaded;
            cpu.edx
        } else {
            cpu.edx = loaded;
            cpu.ecx
        };
        let to = cpu.eax.wrapping_add(field(n as usize - 2));
        write(cpu, mem, store, to, previous)?;
    }
    cpu.edx = stack(cpu, mem, 0x2d_9780, 0x20)?;
    header(cpu, mem, 0x2d_9784, 0x2d_978a)?;
    write(cpu, mem, 0x2d_9790, cpu.eax.wrapping_add(field(6)), cpu.ecx)?;
    write(cpu, mem, 0x2d_9793, cpu.eax.wrapping_add(field(7)), cpu.edx)?;
    ret(cpu, mem, 0x2d_9796, 0x20)
}

/// Copies the name into the caller's buffer and returns its length.
pub(super) fn name(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2d_95a0 => {
            cpu.eax = stack(cpu, mem, pc, 8)?;
            cpu.edx = stack(cpu, mem, 0x2d_95a4, 4)?;
            push_at(cpu, mem, 0x2d_95a8, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.ecx = read(cpu, mem, 0x2d_95ab, cpu.esi.wrapping_add(NAME))?;
            push_at(cpu, mem, 0x2d_95ae, cpu.eax)?;
            push_at(cpu, mem, 0x2d_95af, cpu.ecx)?;
            push_at(cpu, mem, 0x2d_95b0, cpu.edx)?;
            call(cpu, mem, 0x2d_95b1, STRNCPY, 0x2d_95b6)
        }
        0x2d_95b6 => {
            cpu.eax = read(cpu, mem, pc, cpu.esi.wrapping_add(NAME))?;
            push_at(cpu, mem, 0x2d_95b9, cpu.eax)?;
            call(cpu, mem, 0x2d_95ba, STRLEN, 0x2d_95bf)
        }
        _ => {
            add_flags(cpu, cpu.esp, 0x10);
            cpu.esp = cpu.esp.wrapping_add(0x10);
            cpu.esi = pop_at(cpu, mem, 0x2d_95c2)?;
            ret(cpu, mem, 0x2d_95c3, 8)
        }
    }
}

/// The prefix the four queries share: asks the parent's `slot`, if there
/// is a parent. The four bodies have the same layout up to the call.
fn ask_parent(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    entry: u32,
    slot: u32,
) -> Result<Option<TransferAbi>, GuestFault> {
    push_at(cpu, mem, entry, cpu.esi)?;
    cpu.esi = cpu.ecx;
    cpu.eax = read(cpu, mem, entry + 3, cpu.esi.wrapping_add(PARENT))?;
    if !test(cpu, cpu.eax) {
        return Ok(None);
    }
    cpu.ecx = cpu.eax;
    cpu.eax = read(cpu, mem, entry + 0xc, cpu.ecx)?;
    vcall(cpu, mem, entry + 0xe, cpu.eax, slot, entry + 0x11).map(Some)
}

/// The parent's count plus this class's own at `field`.
fn inherited_count(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    entry: u32,
    slot: u32,
    field: u32,
) -> Step {
    let parentless = pc == entry;
    if parentless {
        if let Some(transfer) = ask_parent(cpu, mem, entry, slot)? {
            return Ok(transfer);
        }
    } else {
        cpu.ecx = cpu.eax;
    }
    let (load, pop) = if parentless {
        (entry + 0x1a, entry + 0x21)
    } else {
        (entry + 0x13, entry + 0x18)
    };
    cpu.eax = read(cpu, mem, load, cpu.esi.wrapping_add(field))?;
    if parentless {
        cpu.ecx = zero(cpu);
    }
    add_flags(cpu, cpu.eax, cpu.ecx);
    cpu.eax = cpu.eax.wrapping_add(cpu.ecx);
    cpu.esi = pop_at(cpu, mem, pop)?;
    ret(cpu, mem, pop + 1, 0)
}

pub(super) fn num_enums(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    inherited_count(pc, cpu, mem, 0x2d_9620, GET_NUM_ENUMS, NUM_ENUMS)
}

pub(super) fn num_members(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    inherited_count(pc, cpu, mem, 0x2d_9690, GET_NUM_MEMBERS, NUM_MEMBERS)
}

/// A tail call with the argument slot replaced.
fn forward(cpu: &mut CpuAbi, mem: &Guest, pc: u32, table: u32, slot: u32) -> Step {
    let target = read(cpu, mem, pc, table.wrapping_add(slot))?;
    cpu.eip = target;
    Ok(TransferAbi::jump(target))
}

pub(super) fn enum_at(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d_95e0 {
        if let Some(transfer) = ask_parent(cpu, mem, pc, GET_NUM_ENUMS)? {
            return Ok(transfer);
        }
        cpu.eax = zero(cpu);
    }
    cpu.edx = stack(cpu, mem, 0x2d_95f5, 8)?;
    sub_flags(cpu, cpu.edx, cpu.eax, 32);
    if (cpu.edx as i32) < cpu.eax as i32 {
        cpu.ecx = read(cpu, mem, 0x2d_95fd, cpu.esi.wrapping_add(PARENT))?;
        cpu.eax = read(cpu, mem, 0x2d_9600, cpu.ecx)?;
        cpu.esi = pop_at(cpu, mem, 0x2d_9602)?;
        write(cpu, mem, 0x2d_9603, cpu.esp.wrapping_add(4), cpu.edx)?;
        return forward(cpu, mem, 0x2d_9607, cpu.eax, GET_ENUM);
    }
    cpu.ecx = read(cpu, mem, 0x2d_960a, cpu.esi.wrapping_add(ENUMS))?;
    sub_flags(cpu, cpu.edx, cpu.eax, 32);
    cpu.edx = cpu.edx.wrapping_sub(cpu.eax);
    let at = cpu.ecx.wrapping_add(cpu.edx.wrapping_mul(4));
    cpu.eax = read(cpu, mem, 0x2d_960f, at)?;
    cpu.esi = pop_at(cpu, mem, 0x2d_9612)?;
    ret(cpu, mem, 0x2d_9613, 4)
}

pub(super) fn member_at(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d_9650 {
        if let Some(transfer) = ask_parent(cpu, mem, pc, GET_NUM_MEMBERS)? {
            return Ok(transfer);
        }
        cpu.ecx = zero(cpu);
    } else {
        cpu.ecx = cpu.eax;
    }
    cpu.eax = stack(cpu, mem, 0x2d_9667, 8)?;
    sub_flags(cpu, cpu.eax, cpu.ecx, 32);
    if (cpu.eax as i32) < cpu.ecx as i32 {
        cpu.ecx = read(cpu, mem, 0x2d_966f, cpu.esi.wrapping_add(PARENT))?;
        cpu.edx = read(cpu, mem, 0x2d_9672, cpu.ecx)?;
        cpu.esi = pop_at(cpu, mem, 0x2d_9674)?;
        write(cpu, mem, 0x2d_9675, cpu.esp.wrapping_add(4), cpu.eax)?;
        return forward(cpu, mem, 0x2d_9679, cpu.edx, GET_MEMBER);
    }
    cpu.eax = cpu.eax.wrapping_sub(cpu.ecx);
    cpu.ecx = read(cpu, mem, 0x2d_967e, cpu.esi.wrapping_add(MEMBERS))?;
    // `shl` by four, then `add`, which sets every flag.
    cpu.eax <<= 4;
    add_flags(cpu, cpu.eax, cpu.ecx);
    cpu.eax = cpu.eax.wrapping_add(cpu.ecx);
    cpu.esi = pop_at(cpu, mem, 0x2d_9686)?;
    ret(cpu, mem, 0x2d_9687, 4)
}

/// Whether this class is the argument object's class or one of its parents.
pub(super) fn is_super(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d_9710 {
        push_at(cpu, mem, pc, cpu.esi)?;
        cpu.esi = cpu.ecx;
        cpu.ecx = stack(cpu, mem, 0x2d_9713, 0xc)?;
        cpu.eax = read(cpu, mem, 0x2d_9717, cpu.ecx)?;
        return vcall(cpu, mem, 0x2d_9719, cpu.eax, GET_CLASS, 0x2d_971c);
    }
    let mut depth = 0..MAX_DEPTH;
    let mut found = false;
    while test(cpu, cpu.eax) {
        if depth.next().is_none() {
            return Ok(HUNG);
        }
        sub_flags(cpu, cpu.eax, cpu.esi, 32);
        if cpu.eax == cpu.esi {
            found = true;
            break;
        }
        cpu.eax = read(cpu, mem, 0x2d_9724, cpu.eax.wrapping_add(PARENT))?;
    }
    let (load, store, pop) = if found {
        (0x2d_9736, 0x2d_973a, 0x2d_973d)
    } else {
        (0x2d_972b, 0x2d_972f, 0x2d_9732)
    };
    cpu.eax = stack(cpu, mem, load, 8)?;
    set_byte(cpu, mem, store, cpu.eax, found.into())?;
    cpu.esi = pop_at(cpu, mem, pop)?;
    ret(cpu, mem, pop + 1, 8)
}
