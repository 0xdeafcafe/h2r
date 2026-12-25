//! Refilling, reading and skipping.

use super::{COPY, MOVE, REFILL, method, reader, returned_bool, vcall};
use crate::callback_abi::*;
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

type Step = Result<TransferAbi, GuestFault>;

/// Refills the buffer from the inner stream, keeping the marked bytes.
/// Returns 1 when nothing could be read.
pub(super) fn refill(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        REFILL => {
            push_at(cpu, mem, pc, cpu.ecx)?;
            push_at(cpu, mem, 0x2d_9851, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.ecx = read(cpu, mem, 0x2d_9854, cpu.esi.wrapping_add(reader::INNER))?;
            cpu.eax = read(cpu, mem, 0x2d_9857, cpu.ecx)?;
            cpu.edx = cpu.esp.wrapping_add(7);
            push_at(cpu, mem, 0x2d_985d, cpu.edx)?;
            vcall(cpu, mem, 0x2d_985e, cpu.eax, method::IS_OK, 0x2d_9861)
        }
        0x2d_9861 => {
            if !returned_bool(cpu, mem, pc)? {
                cpu.eax = 1;
                cpu.esi = pop_at(cpu, mem, 0x2d_986b)?;
                cpu.ecx = pop_at(cpu, mem, 0x2d_986c)?;
                return ret(cpu, mem, 0x2d_986d, 0);
            }
            make_room(cpu, mem)
        }
        0x2d_98d1 => moved(cpu, mem),
        _ => filled(cpu, mem),
    }
}

/// Drops the mark, or moves the marked bytes to the front of the buffer.
fn make_room(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let this = cpu.esi;
    let [current, end, mark, limit] = [
        reader::CURRENT,
        reader::END,
        reader::MARK,
        reader::MARK_LIMIT,
    ]
    .map(|field| this.wrapping_add(field));
    cpu.ecx = read(cpu, mem, 0x2d_986e, mark)?;
    push_at(cpu, mem, 0x2d_9871, cpu.ebx)?;
    cpu.edx = zero(cpu);
    sub_flags(cpu, cpu.ecx, 0, 32);
    push_at(cpu, mem, 0x2d_9876, cpu.ebp)?;
    push_at(cpu, mem, 0x2d_9877, cpu.edi)?;
    if (cpu.ecx as i32) < 0 {
        write(cpu, mem, 0x2d_987a, current, 0)?;
        write(cpu, mem, 0x2d_987d, end, 0)?;
        return fill(cpu, mem);
    }
    cpu.ebp = read(cpu, mem, 0x2d_9882, current)?;
    cpu.eax = read(cpu, mem, 0x2d_9885, limit)?;
    sub_flags(cpu, cpu.ebp, cpu.ecx, 32);
    cpu.ebp = cpu.ebp.wrapping_sub(cpu.ecx);
    sub_flags(cpu, cpu.ebp, cpu.eax, 32);
    if cpu.ebp as i32 > cpu.eax as i32 {
        cpu.eax = u32::MAX;
        logic_flags(cpu, cpu.eax);
        for (pc, at, value) in [
            (0x2d_9891, current, 0),
            (0x2d_9894, end, 0),
            (0x2d_9897, mark, u32::MAX),
            (0x2d_989a, limit, u32::MAX),
        ] {
            write(cpu, mem, pc, at, value)?;
        }
        return fill(cpu, mem);
    }
    sub_flags(cpu, cpu.ecx, 0, 32);
    if cpu.ecx == 0 {
        return fill(cpu, mem);
    }
    // EDI pads the kept bytes to a multiple of 512, using the signed
    // remainder.
    cpu.ebx = cpu.ebp & 0x8000_01ff;
    logic_flags(cpu, cpu.ebx);
    if (cpu.ebx as i32) < 0 {
        let less = dec(cpu, cpu.ebx);
        cpu.ebx = less | 0xffff_fe00;
        logic_flags(cpu, cpu.ebx);
        inc_flags(cpu, cpu.ebx);
        cpu.ebx = cpu.ebx.wrapping_add(1);
    }
    if cpu.ebx != 0 {
        sub_flags(cpu, 0x200, cpu.ebx, 32);
        cpu.edi = 0x200u32.wrapping_sub(cpu.ebx);
    } else {
        cpu.edi = zero(cpu);
    }
    cpu.eax = read(cpu, mem, 0x2d_98c2, this.wrapping_add(reader::BUFFER))?;
    add_flags(cpu, cpu.ecx, cpu.eax);
    cpu.ecx = cpu.ecx.wrapping_add(cpu.eax);
    push_at(cpu, mem, 0x2d_98c7, cpu.ebp)?;
    push_at(cpu, mem, 0x2d_98c8, cpu.ecx)?;
    add_flags(cpu, cpu.eax, cpu.edi);
    cpu.eax = cpu.eax.wrapping_add(cpu.edi);
    push_at(cpu, mem, 0x2d_98cb, cpu.eax)?;
    call(cpu, mem, 0x2d_98cc, MOVE, 0x2d_98d1)
}

/// Sets the position and end after the kept bytes moved.
fn moved(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = zero(cpu);
    add_flags(cpu, cpu.esp, 0xc);
    cpu.esp = cpu.esp.wrapping_add(0xc);
    logic_flags(cpu, cpu.ebx);
    cpu.ecx = u32::from(cpu.ebx != 0);
    cpu.eax = cpu.ebp;
    // cdq; and edx, 0x1ff; add; sar: signed division by 512.
    cpu.edx = ((cpu.eax as i32 >> 31) as u32) & 0x1ff;
    cpu.eax = ((cpu.eax.wrapping_add(cpu.edx) as i32) >> 9) as u32;
    cpu.ecx = cpu.ecx.wrapping_add(cpu.eax) << 9;
    cpu.eax = cpu.ecx;
    for (pc, field, value) in [
        (0x2d_98f0, reader::MARK, cpu.edi),
        (0x2d_98f3, reader::CURRENT, cpu.eax),
        (0x2d_98f6, reader::END, cpu.eax),
    ] {
        write(cpu, mem, pc, cpu.esi.wrapping_add(field), value)?;
    }
    cpu.edx = zero(cpu);
    fill(cpu, mem)
}

/// Starts reading into the free tail of the buffer.
fn fill(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = read(cpu, mem, 0x2d_98fb, cpu.esi.wrapping_add(reader::CAPACITY))?;
    let end = read(cpu, mem, 0x2d_98fe, cpu.esi.wrapping_add(reader::END))?;
    sub_flags(cpu, cpu.edi, end, 32);
    cpu.edi = cpu.edi.wrapping_sub(end);
    cpu.ebp = zero(cpu);
    sub_flags(cpu, cpu.edi, cpu.edx, 32);
    if cpu.edi as i32 <= cpu.edx as i32 {
        return finish(cpu, mem);
    }
    read_inner(cpu, mem)
}

fn read_inner(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let this = cpu.esi;
    cpu.eax = read(cpu, mem, 0x2d_9907, this.wrapping_add(reader::CURRENT))?;
    cpu.ebx = read(cpu, mem, 0x2d_990a, this.wrapping_add(reader::BUFFER))?;
    cpu.ecx = read(cpu, mem, 0x2d_990d, this.wrapping_add(reader::INNER))?;
    cpu.edx = read(cpu, mem, 0x2d_9910, cpu.ecx)?;
    push_at(cpu, mem, 0x2d_9912, cpu.edi)?;
    add_flags(cpu, cpu.eax, cpu.ebx);
    cpu.eax = cpu.eax.wrapping_add(cpu.ebx);
    push_at(cpu, mem, 0x2d_9915, cpu.eax)?;
    vcall(cpu, mem, 0x2d_9916, cpu.edx, method::READ, 0x2d_9919)
}

/// Counts what arrived; a full but too small read goes round again.
fn filled(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let end = cpu.esi.wrapping_add(reader::END);
    cpu.edx = read(cpu, mem, 0x2d_9919, end)?;
    add_flags(cpu, cpu.edx, cpu.eax);
    cpu.edx = cpu.edx.wrapping_add(cpu.eax);
    add_flags(cpu, cpu.ebp, cpu.eax);
    cpu.ebp = cpu.ebp.wrapping_add(cpu.eax);
    sub_flags(cpu, cpu.eax, cpu.edi, 32);
    write(cpu, mem, 0x2d_9922, end, cpu.edx)?;
    if cpu.eax == cpu.edi {
        sub_flags(cpu, cpu.ebp, cpu.edi, 32);
        if (cpu.ebp as i32) < cpu.edi as i32 {
            return read_inner(cpu, mem);
        }
        return finish(cpu, mem);
    }
    cpu.edi = pop_at(cpu, mem, 0x2d_9933)?;
    cpu.eax = zero(cpu);
    logic_flags(cpu, cpu.ebp);
    let empty = cpu.ebp == 0;
    cpu.ebp = pop_at(cpu, mem, 0x2d_9938)?;
    cpu.ebx = pop_at(cpu, mem, 0x2d_9939)?;
    set_al(cpu, empty.into());
    cpu.esi = pop_at(cpu, mem, 0x2d_993d)?;
    cpu.ecx = pop_at(cpu, mem, 0x2d_993e)?;
    ret(cpu, mem, 0x2d_993f, 0)
}

fn finish(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop_at(cpu, mem, 0x2d_992b)?;
    cpu.ebp = pop_at(cpu, mem, 0x2d_992c)?;
    cpu.ebx = pop_at(cpu, mem, 0x2d_992d)?;
    cpu.eax = zero(cpu);
    cpu.esi = pop_at(cpu, mem, 0x2d_9930)?;
    cpu.ecx = pop_at(cpu, mem, 0x2d_9931)?;
    ret(cpu, mem, 0x2d_9932, 0)
}

/// `hkBufferedStreamReader::read(buffer, count)`.
pub(super) fn read_bytes(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2d_9940 => {
            push_at(cpu, mem, pc, cpu.ebx)?;
            cpu.ebx = stack(cpu, mem, 0x2d_9941, 0xc)?;
            push_at(cpu, mem, 0x2d_9945, cpu.ebp)?;
            cpu.ebp = stack(cpu, mem, 0x2d_9946, 0xc)?;
            push_at(cpu, mem, 0x2d_994a, cpu.esi)?;
            push_at(cpu, mem, 0x2d_994b, cpu.edi)?;
            cpu.edi = cpu.ecx;
            cpu.eax = read(cpu, mem, 0x2d_994e, cpu.edi.wrapping_add(reader::CURRENT))?;
            if beyond_buffer(cpu, mem, 0x2d_9951)? {
                copy_available(cpu, mem)
            } else {
                copy_rest(cpu, mem)
            }
        }
        // The buffered bytes are copied: consume them and refill.
        0x2d_996d => {
            let current = cpu.edi.wrapping_add(reader::CURRENT);
            cpu.edx = read(cpu, mem, pc, current)?;
            add_flags(cpu, cpu.edx, cpu.esi);
            cpu.edx = cpu.edx.wrapping_add(cpu.esi);
            add_flags(cpu, cpu.esp, 0xc);
            cpu.esp = cpu.esp.wrapping_add(0xc);
            cpu.ecx = cpu.edi;
            add_flags(cpu, cpu.ebp, cpu.esi);
            cpu.ebp = cpu.ebp.wrapping_add(cpu.esi);
            sub_flags(cpu, cpu.ebx, cpu.esi, 32);
            cpu.ebx = cpu.ebx.wrapping_sub(cpu.esi);
            write(cpu, mem, 0x2d_997b, current, cpu.edx)?;
            call(cpu, mem, 0x2d_997e, REFILL, 0x2d_9983)
        }
        0x2d_9983 => {
            logic_flags(cpu, cpu.eax);
            if cpu.eax != 0 {
                return short_read(cpu, mem);
            }
            cpu.eax = read(cpu, mem, 0x2d_9987, cpu.edi.wrapping_add(reader::CURRENT))?;
            if beyond_buffer(cpu, mem, 0x2d_998a)? {
                copy_available(cpu, mem)
            } else {
                copy_rest(cpu, mem)
            }
        }
        _ => {
            let current = cpu.edi.wrapping_add(reader::CURRENT);
            cpu.eax = read(cpu, mem, 0x2d_99a3, current)?;
            add_flags(cpu, cpu.esp, 0xc);
            cpu.esp = cpu.esp.wrapping_add(0xc);
            add_flags(cpu, cpu.eax, cpu.ebx);
            cpu.eax = cpu.eax.wrapping_add(cpu.ebx);
            write(cpu, mem, 0x2d_99ab, current, cpu.eax)?;
            cpu.eax = stack(cpu, mem, 0x2d_99ae, 0x18)?;
            cpu.edi = pop_at(cpu, mem, 0x2d_99b2)?;
            cpu.esi = pop_at(cpu, mem, 0x2d_99b3)?;
            cpu.ebp = pop_at(cpu, mem, 0x2d_99b4)?;
            cpu.ebx = pop_at(cpu, mem, 0x2d_99b5)?;
            ret(cpu, mem, 0x2d_99b6, 8)
        }
    }
}

/// `esi = end - eax; cmp ebx, esi`: is the request larger than what is
/// buffered?
fn beyond_buffer(cpu: &mut CpuAbi, mem: &Guest, pc: u32) -> Result<bool, GuestFault> {
    cpu.esi = read(cpu, mem, pc, cpu.edi.wrapping_add(reader::END))?;
    sub_flags(cpu, cpu.esi, cpu.eax, 32);
    cpu.esi = cpu.esi.wrapping_sub(cpu.eax);
    sub_flags(cpu, cpu.ebx, cpu.esi, 32);
    Ok(cpu.ebx as i32 > cpu.esi as i32)
}

fn copy_available(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = read(cpu, mem, 0x2d_9960, cpu.edi.wrapping_add(reader::BUFFER))?;
    push_at(cpu, mem, 0x2d_9963, cpu.esi)?;
    add_flags(cpu, cpu.ecx, cpu.eax);
    cpu.ecx = cpu.ecx.wrapping_add(cpu.eax);
    push_at(cpu, mem, 0x2d_9966, cpu.ecx)?;
    push_at(cpu, mem, 0x2d_9967, cpu.ebp)?;
    call(cpu, mem, 0x2d_9968, COPY, 0x2d_996d)
}

fn copy_rest(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = read(cpu, mem, 0x2d_9993, cpu.edi.wrapping_add(reader::BUFFER))?;
    cpu.eax = read(cpu, mem, 0x2d_9996, cpu.edi.wrapping_add(reader::CURRENT))?;
    push_at(cpu, mem, 0x2d_9999, cpu.ebx)?;
    add_flags(cpu, cpu.edx, cpu.eax);
    cpu.edx = cpu.edx.wrapping_add(cpu.eax);
    push_at(cpu, mem, 0x2d_999c, cpu.edx)?;
    push_at(cpu, mem, 0x2d_999d, cpu.ebp)?;
    call(cpu, mem, 0x2d_999e, COPY, 0x2d_99a3)
}

/// The refill failed: return the bytes copied.
fn short_read(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = stack(cpu, mem, 0x2d_99b9, 0x18)?;
    cpu.edi = pop_at(cpu, mem, 0x2d_99bd)?;
    cpu.esi = pop_at(cpu, mem, 0x2d_99be)?;
    cpu.ebp = pop_at(cpu, mem, 0x2d_99bf)?;
    sub_flags(cpu, cpu.eax, cpu.ebx, 32);
    cpu.eax = cpu.eax.wrapping_sub(cpu.ebx);
    cpu.ebx = pop_at(cpu, mem, 0x2d_99c2)?;
    ret(cpu, mem, 0x2d_99c3, 8)
}

/// `hkBufferedStreamReader::skip(count)`.
pub(super) fn skip(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d_99d0 {
        push_at(cpu, mem, pc, cpu.ebx)?;
        cpu.ebx = stack(cpu, mem, 0x2d_99d1, 8)?;
        push_at(cpu, mem, 0x2d_99d5, cpu.esi)?;
        cpu.esi = cpu.ecx;
        available(cpu, mem, 0x2d_99d8)?;
        sub_flags(cpu, cpu.ebx, cpu.eax, 32);
        push_at(cpu, mem, 0x2d_99e0, cpu.edi)?;
        cpu.edi = cpu.ebx;
        if cpu.ebx as i32 <= cpu.eax as i32 {
            return advance(cpu, mem);
        }
        return discard(cpu, mem);
    }
    logic_flags(cpu, cpu.eax);
    if cpu.eax != 0 {
        cpu.eax = cpu.ebx;
        sub_flags(cpu, cpu.eax, cpu.edi, 32);
        cpu.eax = cpu.eax.wrapping_sub(cpu.edi);
        cpu.edi = pop_at(cpu, mem, 0x2d_9a10)?;
        cpu.esi = pop_at(cpu, mem, 0x2d_9a11)?;
        cpu.ebx = pop_at(cpu, mem, 0x2d_9a12)?;
        return ret(cpu, mem, 0x2d_9a13, 4);
    }
    available(cpu, mem, 0x2d_99f2)?;
    sub_flags(cpu, cpu.edi, cpu.eax, 32);
    if cpu.edi as i32 > cpu.eax as i32 {
        discard(cpu, mem)
    } else {
        advance(cpu, mem)
    }
}

/// `eax = end - current`.
fn available(cpu: &mut CpuAbi, mem: &Guest, pc: u32) -> Result<(), GuestFault> {
    cpu.eax = read(cpu, mem, pc, cpu.esi.wrapping_add(reader::END))?;
    let current = read(cpu, mem, pc + 3, cpu.esi.wrapping_add(reader::CURRENT))?;
    sub_flags(cpu, cpu.eax, current, 32);
    cpu.eax = cpu.eax.wrapping_sub(current);
    Ok(())
}

/// Drops the buffered bytes and refills.
fn discard(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = cpu.esi;
    sub_flags(cpu, cpu.edi, cpu.eax, 32);
    cpu.edi = cpu.edi.wrapping_sub(cpu.eax);
    call(cpu, mem, 0x2d_99e9, REFILL, 0x2d_99ee)
}

/// The rest of the skip lies in the buffer.
fn advance(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let current = cpu.esi.wrapping_add(reader::CURRENT);
    cpu.eax = read(cpu, mem, 0x2d_99fc, current)?;
    add_flags(cpu, cpu.eax, cpu.edi);
    cpu.eax = cpu.eax.wrapping_add(cpu.edi);
    cpu.edi = pop_at(cpu, mem, 0x2d_9a01)?;
    write(cpu, mem, 0x2d_9a02, current, cpu.eax)?;
    cpu.esi = pop_at(cpu, mem, 0x2d_9a05)?;
    cpu.eax = cpu.ebx;
    cpu.ebx = pop_at(cpu, mem, 0x2d_9a08)?;
    ret(cpu, mem, 0x2d_9a09, 4)
}

/// `hkStreamReader::skip(count)`: reads and drops up to 512 bytes at a time
/// through a stack buffer.
pub(super) fn skip_unbuffered(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d_9c80 {
        sub_flags(cpu, cpu.esp, 0x200, 32);
        cpu.esp = cpu.esp.wrapping_sub(0x200);
        push_at(cpu, mem, 0x2d_9c86, cpu.ebx)?;
        cpu.ebx = stack(cpu, mem, 0x2d_9c87, 0x208)?;
        logic_flags(cpu, cpu.ebx);
        push_at(cpu, mem, 0x2d_9c90, cpu.esi)?;
        push_at(cpu, mem, 0x2d_9c91, cpu.edi)?;
        cpu.edi = cpu.ecx;
        cpu.esi = cpu.ebx;
        if cpu.ebx != 0 {
            return read_chunk(cpu, mem);
        }
    } else {
        logic_flags(cpu, cpu.eax);
        if cpu.eax != 0 {
            sub_flags(cpu, cpu.esi, cpu.eax, 32);
            cpu.esi = cpu.esi.wrapping_sub(cpu.eax);
            if cpu.esi != 0 {
                return read_chunk(cpu, mem);
            }
        }
    }
    cpu.eax = cpu.ebx;
    cpu.edi = pop_at(cpu, mem, 0x2d_9cc6)?;
    sub_flags(cpu, cpu.eax, cpu.esi, 32);
    cpu.eax = cpu.eax.wrapping_sub(cpu.esi);
    cpu.esi = pop_at(cpu, mem, 0x2d_9cc9)?;
    cpu.ebx = pop_at(cpu, mem, 0x2d_9cca)?;
    add_flags(cpu, cpu.esp, 0x200);
    cpu.esp = cpu.esp.wrapping_add(0x200);
    ret(cpu, mem, 0x2d_9cd1, 4)
}

fn read_chunk(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    sub_flags(cpu, cpu.esi, 0x200, 32);
    cpu.eax = if cpu.esi as i32 > 0x200 {
        0x200
    } else {
        cpu.esi
    };
    cpu.edx = read(cpu, mem, 0x2d_9caf, cpu.edi)?;
    push_at(cpu, mem, 0x2d_9cb1, cpu.eax)?;
    cpu.eax = cpu.esp.wrapping_add(0x10);
    push_at(cpu, mem, 0x2d_9cb6, cpu.eax)?;
    cpu.ecx = cpu.edi;
    vcall(cpu, mem, 0x2d_9cb9, cpu.edx, method::READ, 0x2d_9cbc)
}
