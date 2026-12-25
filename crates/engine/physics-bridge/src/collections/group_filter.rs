//! `hkGroupFilter`: a filter info holds a system group above its layer.
//! Two infos of one system group never collide; others follow the layers'
//! table, one row of bits per layer.

use super::{Step, vcall};
use crate::callback_abi::*;
use runtime::{CpuAbi, Guest, GuestFault};

const SYSTEM: u32 = 0xffff_0000;
const LAYER: u32 = 0x1f;
/// The table in the filter itself; the other queries run on interfaces
/// further into the object.
const TABLE: u32 = 0x1c;

const BODY_INFO: u32 = 0x1c;
const PHANTOM_INFO: u32 = 0x24;
/// Virtual slots.
const SHAPE_TYPE: u32 = 0x14;
const CHILD_INFO: u32 = 0x38;

/// Whether both infos name one system group. The flags are retail's two
/// tests.
fn same_system(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    !test(cpu, (a ^ b) & SYSTEM) && test(cpu, a & SYSTEM)
}

/// `and reg, 0x1f`.
fn layer(cpu: &mut CpuAbi, info: u32) -> u32 {
    logic_flags(cpu, info & LAYER);
    info & LAYER
}

fn row(table: u32, layer: u32) -> u32 {
    table.wrapping_add(layer * 4)
}

fn bit(layer: u32) -> u32 {
    1u32.wrapping_shl(layer)
}

/// The end the three pair queries share, from its `xor`: the infos are in
/// EAX and ECX, the table's object in EDX and the result pointer is the
/// first argument.
fn pair_tail(cpu: &mut CpuAbi, mem: &mut Guest, xor: u32, table: u32) -> Step {
    cpu.esi = cpu.eax ^ cpu.ecx;
    if same_system(cpu, cpu.eax, cpu.ecx) {
        cpu.eax = stack(cpu, mem, xor + 0x11, 8)?;
        set_byte(cpu, mem, xor + 0x15, cpu.eax, 0)?;
        cpu.esi = pop_at(cpu, mem, xor + 0x18)?;
        return ret(cpu, mem, xor + 0x19, 12);
    }
    cpu.ecx = layer(cpu, cpu.ecx);
    cpu.esi = bit(cpu.ecx);
    cpu.eax = layer(cpu, cpu.eax);
    cpu.ecx = read(
        cpu,
        mem,
        xor + 0x29,
        row(cpu.edx.wrapping_add(table), cpu.eax),
    )?;
    cpu.eax = stack(cpu, mem, xor + 0x2d, 8)?;
    let collides = test(cpu, cpu.ecx & cpu.esi);
    cpu.ecx = cpu.ecx & !0xff | u32::from(collides);
    set_byte(cpu, mem, xor + 0x36, cpu.eax, collides.into())?;
    cpu.esi = pop_at(cpu, mem, xor + 0x38)?;
    ret(cpu, mem, xor + 0x39, 12)
}

pub(super) fn infos_collide(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = stack(cpu, mem, pc, 8)?;
    push_at(cpu, mem, 0x2d_f8a4, cpu.esi)?;
    cpu.edx = cpu.ecx;
    cpu.ecx = stack(cpu, mem, 0x2d_f8a7, 0x10)?;
    pair_tail(cpu, mem, 0x2d_f8ad, TABLE)
}

/// Two bodies; the first one's info is at `offset`.
fn pair(cpu: &mut CpuAbi, mem: &mut Guest, entry: u32, offset: u32, table: u32) -> Step {
    cpu.eax = stack(cpu, mem, entry, 0xc)?;
    cpu.edx = cpu.ecx;
    cpu.ecx = read(cpu, mem, entry + 6, cpu.eax.wrapping_add(BODY_INFO))?;
    cpu.eax = stack(cpu, mem, entry + 9, 8)?;
    cpu.eax = read(cpu, mem, entry + 0xd, cpu.eax.wrapping_add(offset))?;
    push_at(cpu, mem, entry + 0x10, cpu.esi)?;
    pair_tail(cpu, mem, entry + 0x13, table)
}

pub(super) fn bodies_collide(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    pair(cpu, mem, pc, BODY_INFO, 0x14)
}

pub(super) fn phantom_collides(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    pair(cpu, mem, pc, PHANTOM_INFO, 8)
}

/// A body against one child of a shape collection.
pub(super) fn child_collides(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d_f8f0 {
        cpu.edx = stack(cpu, mem, pc, 0x10)?;
        push_at(cpu, mem, 0x2d_f8f4, cpu.esi)?;
        cpu.esi = cpu.ecx;
        cpu.ecx = stack(cpu, mem, 0x2d_f8f7, 0x10)?;
        cpu.eax = read(cpu, mem, 0x2d_f8fb, cpu.ecx)?;
        push_at(cpu, mem, 0x2d_f8fd, cpu.edx)?;
        return vcall(cpu, mem, 0x2d_f8fe, cpu.eax, CHILD_INFO, 0x2d_f901);
    }
    cpu.ecx = stack(cpu, mem, 0x2d_f901, 0xc)?;
    cpu.edx = read(cpu, mem, 0x2d_f905, cpu.ecx.wrapping_add(0x20))?;
    cpu.ecx = cpu.edx ^ cpu.eax;
    if same_system(cpu, cpu.edx, cpu.eax) {
        cpu.eax = stack(cpu, mem, 0x2d_f91c, 8)?;
        set_byte(cpu, mem, 0x2d_f920, cpu.eax, 0)?;
        cpu.esi = pop_at(cpu, mem, 0x2d_f923)?;
        return ret(cpu, mem, 0x2d_f924, 0x10);
    }
    cpu.ecx = layer(cpu, cpu.eax);
    cpu.eax = bit(cpu.ecx);
    cpu.edx = layer(cpu, cpu.edx);
    cpu.ecx = read(cpu, mem, 0x2d_f936, row(cpu.esi.wrapping_add(0xc), cpu.edx))?;
    cpu.esi = pop_at(cpu, mem, 0x2d_f93a)?;
    let collides = test(cpu, cpu.ecx & cpu.eax);
    cpu.eax = stack(cpu, mem, 0x2d_f93d, 4)?;
    cpu.ecx = cpu.ecx & !0xff | u32::from(collides);
    set_byte(cpu, mem, 0x2d_f944, cpu.eax, collides.into())?;
    ret(cpu, mem, 0x2d_f946, 0x10)
}

/// Sets the bits of every layer pair drawn from the two masks.
pub(super) fn enable(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push_at(cpu, mem, pc, cpu.esi)?;
    cpu.esi = stack(cpu, mem, 0x2d_f951, 8)?;
    cpu.eax = cpu.ecx;
    push_at(cpu, mem, 0x2d_f957, cpu.edi)?;
    cpu.edi = stack(cpu, mem, 0x2d_f958, 0x10)?;
    cpu.edx = cpu.eax.wrapping_add(TABLE);
    for index in 0..32 {
        cpu.ecx = index;
        cpu.eax = 1 << index;
        for (pc, mask, bits) in [(0x2d_f96c, cpu.esi, cpu.edi), (0x2d_f972, cpu.edi, cpu.esi)] {
            if test(cpu, mask & cpu.eax) {
                let row = read(cpu, mem, pc, cpu.edx)? | bits;
                write(cpu, mem, pc, cpu.edx, row)?;
                logic_flags(cpu, row);
            }
        }
        cpu.edx = cpu.edx.wrapping_add(4);
    }
    cpu.ecx = 32;
    sub_flags(cpu, cpu.ecx, 32, 32);
    cpu.edi = pop_at(cpu, mem, 0x2d_f97d)?;
    cpu.esi = pop_at(cpu, mem, 0x2d_f97e)?;
    ret(cpu, mem, 0x2d_f97f, 8)
}

/// `edi = !(1 << layer); ecx = [at] & edi`, with `layer` first in ECX.
fn without(cpu: &mut CpuAbi, mem: &Guest, pc: u32, at: u32, layer: u32) -> Result<(), GuestFault> {
    cpu.ecx = layer;
    cpu.edi = bit(layer);
    let row = read(cpu, mem, pc, at)?;
    cpu.edi = !cpu.edi;
    cpu.ecx = row & cpu.edi;
    logic_flags(cpu, cpu.ecx);
    Ok(())
}

/// Clears both directions of one layer pair.
pub(super) fn disable(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = stack(cpu, mem, pc, 4)?;
    cpu.eax = cpu.ecx;
    push_at(cpu, mem, 0x2d_f996, cpu.esi)?;
    cpu.esi = stack(cpu, mem, 0x2d_f997, 0xc)?;
    push_at(cpu, mem, 0x2d_f99b, cpu.edi)?;
    let table = cpu.eax.wrapping_add(TABLE);
    let first = table.wrapping_add(cpu.edx.wrapping_mul(4));
    without(cpu, mem, 0x2d_f9a5, first, cpu.esi)?;
    write(cpu, mem, 0x2d_f9ad, first, cpu.ecx)?;
    let second = table.wrapping_add(cpu.esi.wrapping_mul(4));
    without(cpu, mem, 0x2d_f9ba, second, cpu.edx)?;
    cpu.edi = pop_at(cpu, mem, 0x2d_f9c2)?;
    write(cpu, mem, 0x2d_f9c3, second, cpu.ecx)?;
    cpu.esi = pop_at(cpu, mem, 0x2d_f9c7)?;
    ret(cpu, mem, 0x2d_f9c8, 8)
}

/// A collector's test of one hit: finds the hit body's info, up its parent
/// chain or through the first child whose shape type keeps its own.
pub(super) fn hit_collides(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2d_fa20 => {
            push_at(cpu, mem, pc, cpu.ecx)?;
            cpu.edx = stack(cpu, mem, 0x2d_fa21, 0x1c)?;
            push_at(cpu, mem, 0x2d_fa25, cpu.ebp)?;
            push_at(cpu, mem, 0x2d_fa26, cpu.esi)?;
            write(cpu, mem, 0x2d_fa27, cpu.esp.wrapping_add(8), cpu.ecx)?;
            cpu.ecx = stack(cpu, mem, 0x2d_fa2b, 0x20)?;
            cpu.eax = read(cpu, mem, 0x2d_fa2f, cpu.ecx)?;
            push_at(cpu, mem, 0x2d_fa31, cpu.edi)?;
            push_at(cpu, mem, 0x2d_fa32, cpu.edx)?;
            vcall(cpu, mem, 0x2d_fa33, cpu.eax, CHILD_INFO, 0x2d_fa36)
        }
        0x2d_fa36 => {
            cpu.edi = stack(cpu, mem, pc, 0x1c)?;
            cpu.ebp = cpu.eax;
            let key = read(cpu, mem, 0x2d_fa3c, cpu.edi.wrapping_add(4))?;
            sub_flags(cpu, key, u32::MAX, 32);
            if key == u32::MAX {
                return root_info(cpu, mem);
            }
            cpu.esi = read(cpu, mem, 0x2d_fa5e, cpu.edi.wrapping_add(0xc))?;
            push_at(cpu, mem, 0x2d_fa61, cpu.ebx)?;
            cpu.ebx = stack(cpu, mem, 0x2d_fa62, 0x1c)?;
            shape_type(cpu, mem)
        }
        0x2d_fa6d => {
            cpu.ecx = read(cpu, mem, pc, cpu.ebx)?;
            let at = cpu
                .ecx
                .wrapping_add(cpu.eax.wrapping_mul(4))
                .wrapping_add(0x10c);
            cpu.edx = read(cpu, mem, 0x2d_fa6f, at)? >> 2;
            logic_flags(cpu, cpu.edx & 1);
            if cpu.edx & 1 != 0 {
                cpu.ecx = read(cpu, mem, 0x2d_faa9, cpu.esi)?;
                cpu.edi = read(cpu, mem, 0x2d_faab, cpu.edi.wrapping_add(4))?;
                cpu.eax = read(cpu, mem, 0x2d_faae, cpu.ecx)?;
                push_at(cpu, mem, 0x2d_fab0, cpu.edi)?;
                return vcall(cpu, mem, 0x2d_fab1, cpu.eax, CHILD_INFO, 0x2d_fab4);
            }
            cpu.esi = read(cpu, mem, 0x2d_fa7e, cpu.esi.wrapping_add(0xc))?;
            if test(cpu, cpu.esi) {
                return shape_type(cpu, mem);
            }
            cpu.eax = zero(cpu);
            leave_chain(cpu, mem)
        }
        _ => leave_chain(cpu, mem),
    }
}

fn shape_type(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = read(cpu, mem, 0x2d_fa66, cpu.esi)?;
    cpu.eax = read(cpu, mem, 0x2d_fa68, cpu.ecx)?;
    vcall(cpu, mem, 0x2d_fa6a, cpu.eax, SHAPE_TYPE, 0x2d_fa6d)
}

/// The info of the outermost parent.
fn root_info(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = read(cpu, mem, 0x2d_fa42, cpu.edi.wrapping_add(0xc))?;
    cpu.ecx = cpu.edi;
    let mut depth = 0..0x1000;
    while test(cpu, cpu.eax) {
        if depth.next().is_none() {
            return Ok(super::HUNG);
        }
        cpu.ecx = cpu.eax;
        cpu.eax = read(cpu, mem, 0x2d_fa52, cpu.ecx.wrapping_add(0xc))?;
    }
    cpu.eax = read(cpu, mem, 0x2d_fa59, cpu.ecx.wrapping_add(BODY_INFO))?;
    verdict(cpu, mem)
}

fn leave_chain(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebx = pop_at(cpu, mem, 0x2d_fa87)?;
    verdict(cpu, mem)
}

/// The hit's info is in EAX, the queried child's in EBP.
fn verdict(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = cpu.eax ^ cpu.ebp;
    if same_system(cpu, cpu.eax, cpu.ebp) {
        cpu.eax = stack(cpu, mem, 0x2d_fa9b, 0x14)?;
        cpu.edi = pop_at(cpu, mem, 0x2d_fa9f)?;
        cpu.esi = pop_at(cpu, mem, 0x2d_faa0)?;
        set_byte(cpu, mem, 0x2d_faa1, cpu.eax, 0)?;
        cpu.ebp = pop_at(cpu, mem, 0x2d_faa4)?;
        cpu.ecx = pop_at(cpu, mem, 0x2d_faa5)?;
        return ret(cpu, mem, 0x2d_faa6, 0x18);
    }
    cpu.ecx = layer(cpu, cpu.ebp);
    cpu.edx = bit(cpu.ecx);
    cpu.ecx = stack(cpu, mem, 0x2d_fac2, 0xc)?;
    cpu.eax = layer(cpu, cpu.eax);
    cpu.esi = read(
        cpu,
        mem,
        0x2d_fac9,
        row(cpu.ecx.wrapping_add(0x10), cpu.eax),
    )?;
    cpu.eax = stack(cpu, mem, 0x2d_facd, 0x14)?;
    let collides = test(cpu, cpu.esi & cpu.edx);
    cpu.edi = pop_at(cpu, mem, 0x2d_fad3)?;
    cpu.edx = cpu.edx & !0xff | u32::from(collides);
    cpu.esi = pop_at(cpu, mem, 0x2d_fad7)?;
    set_byte(cpu, mem, 0x2d_fad8, cpu.eax, collides.into())?;
    cpu.ebp = pop_at(cpu, mem, 0x2d_fada)?;
    cpu.ecx = pop_at(cpu, mem, 0x2d_fadb)?;
    ret(cpu, mem, 0x2d_fadc, 0x18)
}
