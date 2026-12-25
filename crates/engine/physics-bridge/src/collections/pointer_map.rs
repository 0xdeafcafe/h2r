//! `hkPointerMapBase`: open addressing with linear probing. `elements` holds
//! `mask + 1` keys, zero for empty, then as many values.

use super::{ALLOCATE, FREE, HUNG, MAP_CLASS, MEMORY, Step, vcall};
use crate::callback_abi::*;
use runtime::{CpuAbi, Guest, GuestFault};

const ELEMENTS: u32 = 0;
const COUNT: u32 = 4;
const MASK: u32 = 8;

const INSERT: u32 = 0x2d_92f0;
const RESIZE: u32 = 0x2d_94d0;
const MEMSET: u32 = 0x2d_8de0;

/// The key's home slot.
fn home(cpu: &mut CpuAbi, key: u32, mask: u32) -> u32 {
    let slot = imul(cpu, key >> 4, 0x9e37_79b1) & mask;
    logic_flags(cpu, slot);
    slot
}

fn slot(elements: u32, index: u32) -> u32 {
    elements.wrapping_add(index.wrapping_mul(4))
}

/// `cmp dword [at], value`.
fn compare(
    cpu: &mut CpuAbi,
    mem: &Guest,
    pc: u32,
    at: u32,
    value: u32,
) -> Result<bool, GuestFault> {
    let found = read(cpu, mem, pc, at)?;
    sub_flags(cpu, found, value, 32);
    Ok(found == value)
}

/// Advances the index in EAX, whose key is at ECX, past empty slots up to
/// the last index in EDX.
fn skip_empty(cpu: &mut CpuAbi, mem: &Guest, pc: u32) -> Result<(), GuestFault> {
    // A counted loop up to EDX.
    while compare(cpu, mem, pc, cpu.ecx, 0)? {
        inc_flags(cpu, cpu.eax);
        cpu.eax = cpu.eax.wrapping_add(1);
        add_flags(cpu, cpu.ecx, 4);
        cpu.ecx = cpu.ecx.wrapping_add(4);
        sub_flags(cpu, cpu.eax, cpu.edx, 32);
        if cpu.eax as i32 > cpu.edx as i32 {
            break;
        }
    }
    Ok(())
}

pub(super) fn iterator(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = read(cpu, mem, pc, cpu.ecx.wrapping_add(MASK))?;
    cpu.eax = zero(cpu);
    logic_flags(cpu, cpu.edx);
    if cpu.edx as i32 >= 0 {
        cpu.ecx = read(cpu, mem, 0x2d_9249, cpu.ecx)?;
        skip_empty(cpu, mem, 0x2d_9250)?;
    }
    ret(cpu, mem, 0x2d_925d, 0)
}

pub(super) fn next(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = stack(cpu, mem, pc, 4)?;
    cpu.edx = read(cpu, mem, 0x2d_92a4, cpu.ecx.wrapping_add(MASK))?;
    inc_flags(cpu, cpu.eax);
    cpu.eax = cpu.eax.wrapping_add(1);
    sub_flags(cpu, cpu.eax, cpu.edx, 32);
    if cpu.eax as i32 <= cpu.edx as i32 {
        let elements = read(cpu, mem, 0x2d_92ac, cpu.ecx)?;
        cpu.ecx = slot(elements, cpu.eax);
        skip_empty(cpu, mem, 0x2d_92b1)?;
    }
    ret(cpu, mem, 0x2d_92be, 4)
}

/// The address of the value the iterator argument names.
fn value_slot(cpu: &mut CpuAbi, mem: &Guest, entry: u32) -> Result<u32, GuestFault> {
    cpu.eax = read(cpu, mem, entry, cpu.ecx.wrapping_add(MASK))?;
    cpu.edx = stack(cpu, mem, entry + 3, 4)?;
    cpu.ecx = read(cpu, mem, entry + 7, cpu.ecx.wrapping_add(ELEMENTS))?;
    add_flags(cpu, cpu.eax, cpu.edx);
    cpu.eax = cpu.eax.wrapping_add(cpu.edx);
    Ok(slot(cpu.ecx, cpu.eax).wrapping_add(4))
}

pub(super) fn value(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let at = value_slot(cpu, mem, pc)?;
    cpu.eax = read(cpu, mem, 0x2d_926b, at)?;
    ret(cpu, mem, 0x2d_926f, 4)
}

pub(super) fn set_value(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let at = value_slot(cpu, mem, pc)?;
    cpu.edx = stack(cpu, mem, 0x2d_928b, 8)?;
    write(cpu, mem, 0x2d_928f, at, cpu.edx)?;
    ret(cpu, mem, 0x2d_9293, 8)
}

pub(super) fn is_valid(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = read(cpu, mem, pc, cpu.ecx.wrapping_add(MASK))?;
    cpu.eax = stack(cpu, mem, 0x2d_92d3, 8)?;
    sub_flags(cpu, cpu.eax, cpu.edx, 32);
    let valid = u8::from(cpu.eax as i32 <= cpu.edx as i32);
    cpu.eax = stack(cpu, mem, 0x2d_92d9, 4)?;
    cpu.ecx = cpu.ecx & !0xff | u32::from(valid);
    set_byte(cpu, mem, 0x2d_92e0, cpu.eax, valid)?;
    ret(cpu, mem, 0x2d_92e2, 8)
}

/// Grows a half full table, then stores the pair.
pub(super) fn insert(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != INSERT {
        return place(cpu, mem);
    }
    push_at(cpu, mem, pc, cpu.ebx)?;
    push_at(cpu, mem, 0x2d_92f1, cpu.ebp)?;
    push_at(cpu, mem, 0x2d_92f2, cpu.esi)?;
    cpu.esi = cpu.ecx;
    cpu.ecx = read(cpu, mem, 0x2d_92f5, cpu.esi.wrapping_add(COUNT))?;
    cpu.eax = read(cpu, mem, 0x2d_92f8, cpu.esi.wrapping_add(MASK))?;
    cpu.ecx <<= 1;
    sub_flags(cpu, cpu.ecx, cpu.eax, 32);
    push_at(cpu, mem, 0x2d_92ff, cpu.edi)?;
    if cpu.ecx as i32 <= cpu.eax as i32 {
        return place(cpu, mem);
    }
    cpu.edx = cpu.eax.wrapping_add(cpu.eax).wrapping_add(2);
    push_at(cpu, mem, 0x2d_9306, cpu.edx)?;
    cpu.ecx = cpu.esi;
    call(cpu, mem, 0x2d_9309, RESIZE, 0x2d_930e)
}

fn place(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = stack(cpu, mem, 0x2d_930e, 0x14)?;
    cpu.edx = read(cpu, mem, 0x2d_9312, cpu.esi.wrapping_add(MASK))?;
    cpu.ecx = read(cpu, mem, 0x2d_9315, cpu.esi.wrapping_add(ELEMENTS))?;
    cpu.eax = home(cpu, cpu.edi, cpu.edx);
    if !compare(cpu, mem, 0x2d_9324, slot(cpu.ecx, cpu.eax), 0)? {
        let mut probes = 0..=cpu.edx;
        loop {
            if probes.next().is_none() {
                return Ok(HUNG);
            }
            if compare(cpu, mem, 0x2d_9330, slot(cpu.ecx, cpu.eax), cpu.edi)? {
                break;
            }
            cpu.ebx = read(cpu, mem, 0x2d_9335, cpu.esi.wrapping_add(ELEMENTS))?;
            cpu.eax = cpu.eax.wrapping_add(1) & cpu.edx;
            logic_flags(cpu, cpu.eax);
            if compare(cpu, mem, 0x2d_933a, slot(cpu.ebx, cpu.eax), 0)? {
                break;
            }
        }
    }
    cpu.ebp = read(cpu, mem, 0x2d_9340, slot(cpu.ecx, cpu.eax))?;
    cpu.ebx = read(cpu, mem, 0x2d_9343, cpu.esi.wrapping_add(COUNT))?;
    cpu.edx = u32::from(cpu.ebp != cpu.edi);
    cpu.ebx = cpu.ebx.wrapping_add(cpu.edx);
    add_flags(cpu, cpu.ebx.wrapping_sub(cpu.edx), cpu.edx);
    write(cpu, mem, 0x2d_934f, cpu.esi.wrapping_add(COUNT), cpu.ebx)?;
    write(cpu, mem, 0x2d_9352, slot(cpu.ecx, cpu.eax), cpu.edi)?;
    cpu.ecx = read(cpu, mem, 0x2d_9355, cpu.esi.wrapping_add(MASK))?;
    cpu.edx = read(cpu, mem, 0x2d_9358, cpu.esi.wrapping_add(ELEMENTS))?;
    cpu.edi = pop_at(cpu, mem, 0x2d_935a)?;
    cpu.esi = pop_at(cpu, mem, 0x2d_935b)?;
    add_flags(cpu, cpu.ecx, cpu.eax);
    cpu.ecx = cpu.ecx.wrapping_add(cpu.eax);
    cpu.eax = stack(cpu, mem, 0x2d_935e, 0x10)?;
    cpu.ebp = pop_at(cpu, mem, 0x2d_9362)?;
    let at = slot(cpu.edx, cpu.ecx).wrapping_add(4);
    write(cpu, mem, 0x2d_9363, at, cpu.eax)?;
    cpu.ebx = pop_at(cpu, mem, 0x2d_9367)?;
    ret(cpu, mem, 0x2d_9368, 8)
}

/// The key's slot, or `mask + 1` when it is absent.
pub(super) fn find_key(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = read(cpu, mem, pc, cpu.ecx.wrapping_add(MASK))?;
    push_at(cpu, mem, 0x2d_9373, cpu.esi)?;
    cpu.esi = read(cpu, mem, 0x2d_9374, cpu.ecx.wrapping_add(ELEMENTS))?;
    push_at(cpu, mem, 0x2d_9376, cpu.edi)?;
    cpu.edi = stack(cpu, mem, 0x2d_9377, 0xc)?;
    cpu.eax = home(cpu, cpu.edi, cpu.edx);
    cpu.ecx = read(cpu, mem, 0x2d_9388, slot(cpu.esi, cpu.eax))?;
    let mut probes = 0..=cpu.edx;
    let mut found = false;
    while test(cpu, cpu.ecx) {
        if probes.next().is_none() {
            return Ok(HUNG);
        }
        sub_flags(cpu, cpu.ecx, cpu.edi, 32);
        if cpu.ecx == cpu.edi {
            found = true;
            break;
        }
        cpu.eax = cpu.eax.wrapping_add(1) & cpu.edx;
        logic_flags(cpu, cpu.eax);
        cpu.ecx = read(cpu, mem, 0x2d_9397, slot(cpu.esi, cpu.eax))?;
    }
    if !found {
        cpu.eax = cpu.edx.wrapping_add(1);
    }
    cpu.edi = pop_at(cpu, mem, 0x2d_93a1)?;
    cpu.esi = pop_at(cpu, mem, 0x2d_93a2)?;
    ret(cpu, mem, 0x2d_93a3, 4)
}

/// Whether the entry at `at`, homed at `home`, must stay where it is rather
/// than move back into `hole`, in a cluster whose lowest slot is `low`.
fn stays(at: u32, home: u32, hole: u32, low: u32) -> bool {
    at >= low && home > hole
        || at < hole && (home > hole || home <= at)
        || home > hole && home < low
}

/// Empties the iterator's slot and moves later entries back into it.
pub(super) fn remove(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = read(cpu, mem, pc, cpu.ecx.wrapping_add(COUNT))?;
    push_at(cpu, mem, 0x2d_93b3, cpu.ebx)?;
    cpu.eax = dec(cpu, cpu.eax);
    push_at(cpu, mem, 0x2d_93b5, cpu.ebp)?;
    write(cpu, mem, 0x2d_93b6, cpu.ecx.wrapping_add(COUNT), cpu.eax)?;
    cpu.eax = read(cpu, mem, 0x2d_93b9, cpu.ecx.wrapping_add(ELEMENTS))?;
    push_at(cpu, mem, 0x2d_93bb, cpu.esi)?;
    push_at(cpu, mem, 0x2d_93bc, cpu.edi)?;
    cpu.edi = stack(cpu, mem, 0x2d_93bd, 0x14)?;
    write(cpu, mem, 0x2d_93c1, slot(cpu.eax, cpu.edi), 0)?;
    cpu.esi = read(cpu, mem, 0x2d_93c8, cpu.ecx.wrapping_add(MASK))?;
    cpu.edx = read(cpu, mem, 0x2d_93cb, cpu.ecx.wrapping_add(ELEMENTS))?;
    cpu.eax = cpu.esi.wrapping_add(cpu.edi) & cpu.esi;
    logic_flags(cpu, cpu.eax);
    let mask = cpu.esi;
    // Walk down to the empty slot below the cluster.
    if !compare(cpu, mem, 0x2d_93d2, slot(cpu.edx, cpu.eax), 0)? {
        cpu.ebx = cpu.edx;
        let mut probes = 0..=mask;
        loop {
            if probes.next().is_none() {
                return Ok(HUNG);
            }
            add_flags(cpu, cpu.eax, cpu.esi);
            cpu.eax = cpu.eax.wrapping_add(cpu.esi) & cpu.esi;
            logic_flags(cpu, cpu.eax);
            if compare(cpu, mem, 0x2d_93e4, slot(cpu.ebx, cpu.eax), 0)? {
                break;
            }
        }
    }
    cpu.eax = cpu.eax.wrapping_add(1) & cpu.esi;
    logic_flags(cpu, cpu.eax);
    write(cpu, mem, 0x2d_93ed, cpu.esp.wrapping_add(0x14), cpu.eax)?;
    cpu.eax = cpu.edi.wrapping_add(1) & cpu.esi;
    logic_flags(cpu, cpu.eax);
    let mut occupied = !compare(cpu, mem, 0x2d_93f6, slot(cpu.edx, cpu.eax), 0)?;
    let mut probes = 0..=mask;
    while occupied {
        if probes.next().is_none() {
            return Ok(HUNG);
        }
        cpu.ebx = read(cpu, mem, 0x2d_9400, cpu.ecx.wrapping_add(ELEMENTS))?;
        cpu.ebp = read(cpu, mem, 0x2d_9402, slot(cpu.ebx, cpu.eax))?;
        cpu.edx = home(cpu, cpu.ebp, cpu.esi);
        cpu.esi = stack(cpu, mem, 0x2d_9412, 0x14)?;
        if !stays(cpu.eax, cpu.edx, cpu.edi, cpu.esi) {
            move_back(cpu, mem)?;
        }
        cpu.esi = read(cpu, mem, 0x2d_9452, cpu.ecx.wrapping_add(MASK))?;
        cpu.edx = read(cpu, mem, 0x2d_9455, cpu.ecx.wrapping_add(ELEMENTS))?;
        cpu.eax = cpu.eax.wrapping_add(1) & cpu.esi;
        logic_flags(cpu, cpu.eax);
        occupied = !compare(cpu, mem, 0x2d_945a, slot(cpu.edx, cpu.eax), 0)?;
    }
    cpu.edi = pop_at(cpu, mem, 0x2d_9460)?;
    cpu.esi = pop_at(cpu, mem, 0x2d_9461)?;
    cpu.ebp = pop_at(cpu, mem, 0x2d_9462)?;
    cpu.ebx = pop_at(cpu, mem, 0x2d_9463)?;
    ret(cpu, mem, 0x2d_9464, 4)
}

/// Moves the pair at EAX into the hole at EDI, leaving the hole at EAX.
fn move_back(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    write(cpu, mem, 0x2d_9432, slot(cpu.ebx, cpu.edi), cpu.ebp)?;
    cpu.edx = read(cpu, mem, 0x2d_9435, cpu.ecx.wrapping_add(MASK))?;
    cpu.esi = read(cpu, mem, 0x2d_9438, cpu.ecx.wrapping_add(ELEMENTS))?;
    cpu.ebx = cpu.edx.wrapping_add(cpu.eax);
    add_flags(cpu, cpu.edx, cpu.edi);
    cpu.edx = cpu.edx.wrapping_add(cpu.edi);
    cpu.edi = read(cpu, mem, 0x2d_943f, slot(cpu.esi, cpu.ebx).wrapping_add(4))?;
    let value = slot(cpu.esi, cpu.edx).wrapping_add(4);
    write(cpu, mem, 0x2d_9443, value, cpu.edi)?;
    cpu.edx = read(cpu, mem, 0x2d_9447, cpu.ecx.wrapping_add(ELEMENTS))?;
    write(cpu, mem, 0x2d_9449, slot(cpu.edx, cpu.eax), 0)?;
    cpu.edi = cpu.eax;
    Ok(())
}

/// Sixteen empty slots.
pub(super) fn construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2d_9470 => {
            push_at(cpu, mem, pc, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.ecx = read(cpu, mem, 0x2d_9473, MEMORY)?;
            cpu.eax = read(cpu, mem, 0x2d_9479, cpu.ecx)?;
            push_at(cpu, mem, 0x2d_947b, MAP_CLASS)?;
            push_at(cpu, mem, 0x2d_947d, 0x80)?;
            vcall(cpu, mem, 0x2d_9482, cpu.eax, ALLOCATE, 0x2d_9485)
        }
        0x2d_9485 => {
            push_at(cpu, mem, pc, 0x80)?;
            push_at(cpu, mem, 0x2d_948a, 0)?;
            push_at(cpu, mem, 0x2d_948c, cpu.eax)?;
            write(cpu, mem, 0x2d_948d, cpu.esi.wrapping_add(ELEMENTS), cpu.eax)?;
            call(cpu, mem, 0x2d_948f, MEMSET, 0x2d_9494)
        }
        _ => {
            add_flags(cpu, cpu.esp, 0xc);
            cpu.esp = cpu.esp.wrapping_add(0xc);
            write(cpu, mem, 0x2d_9497, cpu.esi.wrapping_add(COUNT), 0)?;
            write(cpu, mem, 0x2d_949e, cpu.esi.wrapping_add(MASK), 0xf)?;
            cpu.eax = cpu.esi;
            cpu.esi = pop_at(cpu, mem, 0x2d_94a7)?;
            ret(cpu, mem, 0x2d_94a8, 0)
        }
    }
}

pub(super) fn destroy(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d_94b0 {
        push_at(cpu, mem, pc, cpu.esi)?;
        cpu.eax = cpu.ecx;
        cpu.esi = read(cpu, mem, 0x2d_94b3, cpu.eax.wrapping_add(MASK))?;
        cpu.ecx = read(cpu, mem, 0x2d_94b6, MEMORY)?;
        cpu.eax = read(cpu, mem, 0x2d_94bc, cpu.eax.wrapping_add(ELEMENTS))?;
        cpu.edx = read(cpu, mem, 0x2d_94be, cpu.ecx)?;
        push_at(cpu, mem, 0x2d_94c0, MAP_CLASS)?;
        cpu.esi = cpu.esi.wrapping_mul(8).wrapping_add(8);
        push_at(cpu, mem, 0x2d_94c9, cpu.esi)?;
        push_at(cpu, mem, 0x2d_94ca, cpu.eax)?;
        return vcall(cpu, mem, 0x2d_94cb, cpu.edx, FREE, 0x2d_94ce);
    }
    cpu.esi = pop_at(cpu, mem, pc)?;
    ret(cpu, mem, 0x2d_94cf, 0)
}

/// Allocates the new table and inserts every old pair.
pub(super) fn resize(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        RESIZE => {
            push_at(cpu, mem, pc, cpu.ebx)?;
            cpu.ebx = stack(cpu, mem, 0x2d_94d1, 8)?;
            push_at(cpu, mem, 0x2d_94d5, cpu.ebp)?;
            push_at(cpu, mem, 0x2d_94d6, cpu.esi)?;
            push_at(cpu, mem, 0x2d_94d7, cpu.edi)?;
            cpu.esi = cpu.ecx;
            cpu.ecx = read(cpu, mem, 0x2d_94da, MEMORY)?;
            cpu.edi = read(cpu, mem, 0x2d_94e0, cpu.esi.wrapping_add(MASK))?;
            cpu.eax = read(cpu, mem, 0x2d_94e3, cpu.ecx)?;
            cpu.ebp = read(cpu, mem, 0x2d_94e5, cpu.esi.wrapping_add(ELEMENTS))?;
            push_at(cpu, mem, 0x2d_94e7, MAP_CLASS)?;
            cpu.edx = cpu.ebx.wrapping_mul(8);
            push_at(cpu, mem, 0x2d_94f0, cpu.edx)?;
            inc_flags(cpu, cpu.edi);
            cpu.edi = cpu.edi.wrapping_add(1);
            vcall(cpu, mem, 0x2d_94f2, cpu.eax, ALLOCATE, 0x2d_94f5)
        }
        0x2d_94f5 => {
            cpu.ecx = cpu.ebx.wrapping_mul(4);
            push_at(cpu, mem, 0x2d_94fc, cpu.ecx)?;
            push_at(cpu, mem, 0x2d_94fd, 0)?;
            push_at(cpu, mem, 0x2d_94ff, cpu.eax)?;
            write(cpu, mem, 0x2d_9500, cpu.esi.wrapping_add(ELEMENTS), cpu.eax)?;
            call(cpu, mem, 0x2d_9502, MEMSET, 0x2d_9507)
        }
        0x2d_9507 => {
            add_flags(cpu, cpu.esp, 0xc);
            cpu.esp = cpu.esp.wrapping_add(0xc);
            cpu.ebx = dec(cpu, cpu.ebx);
            write(cpu, mem, 0x2d_950b, cpu.esi.wrapping_add(MASK), cpu.ebx)?;
            cpu.ebx = zero(cpu);
            logic_flags(cpu, cpu.edi);
            write(cpu, mem, 0x2d_9512, cpu.esi.wrapping_add(COUNT), 0)?;
            if cpu.edi as i32 <= 0 {
                return release_old(cpu, mem);
            }
            cpu.edx = slot(cpu.ebp, cpu.edi);
            write(cpu, mem, 0x2d_951f, cpu.esp.wrapping_add(0x14), cpu.edx)?;
            rehash(cpu, mem)
        }
        0x2d_953a => {
            if advance(cpu, mem)? {
                rehash(cpu, mem)
            } else {
                release_old(cpu, mem)
            }
        }
        _ => {
            cpu.edi = pop_at(cpu, mem, 0x2d_9560)?;
            cpu.esi = pop_at(cpu, mem, 0x2d_9561)?;
            cpu.ebp = pop_at(cpu, mem, 0x2d_9562)?;
            cpu.ebx = pop_at(cpu, mem, 0x2d_9563)?;
            ret(cpu, mem, 0x2d_9564, 4)
        }
    }
}

/// Inserts the next occupied old slot, else frees the old table.
fn rehash(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    // A counted loop up to EDI.
    loop {
        cpu.eax = read(cpu, mem, 0x2d_9523, slot(cpu.ebp, cpu.ebx))?;
        if test(cpu, cpu.eax) {
            cpu.ecx = stack(cpu, mem, 0x2d_952b, 0x14)?;
            cpu.edx = read(cpu, mem, 0x2d_952f, cpu.ecx)?;
            push_at(cpu, mem, 0x2d_9531, cpu.edx)?;
            push_at(cpu, mem, 0x2d_9532, cpu.eax)?;
            cpu.ecx = cpu.esi;
            return call(cpu, mem, 0x2d_9535, INSERT, 0x2d_953a);
        }
        if !advance(cpu, mem)? {
            return release_old(cpu, mem);
        }
    }
}

/// Steps the old key index in EBX and the value cursor on the stack.
fn advance(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.ecx = stack(cpu, mem, 0x2d_953a, 0x14)?;
    cpu.ebx = cpu.ebx.wrapping_add(1);
    cpu.ecx = cpu.ecx.wrapping_add(4);
    sub_flags(cpu, cpu.ebx, cpu.edi, 32);
    write(cpu, mem, 0x2d_9544, cpu.esp.wrapping_add(0x14), cpu.ecx)?;
    Ok((cpu.ebx as i32) < cpu.edi as i32)
}

fn release_old(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = read(cpu, mem, 0x2d_954a, MEMORY)?;
    cpu.eax = read(cpu, mem, 0x2d_9550, cpu.ecx)?;
    push_at(cpu, mem, 0x2d_9552, MAP_CLASS)?;
    cpu.edx = cpu.edi.wrapping_mul(8);
    push_at(cpu, mem, 0x2d_955b, cpu.edx)?;
    push_at(cpu, mem, 0x2d_955c, cpu.ebp)?;
    vcall(cpu, mem, 0x2d_955d, cpu.eax, FREE, 0x2d_9560)
}
