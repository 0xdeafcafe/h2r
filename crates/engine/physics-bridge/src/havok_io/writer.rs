//! `hkBufferedStreamWriter`: the sink at `+8h`, the buffer at `+0Ch`, its fill
//! at `+10h`, capacity at `+14h` and whether it owns the buffer at `+18h`.

use super::*;

const VTABLE: u32 = 0x41_1eac;
/// The destructor and both constructors share one.
const HANDLER: u32 = 0x37_3d88;

/// Hand the buffer to the sink until it is empty or the sink stops taking.
pub(super) fn flush_buffer(m: &mut M, pc: u32) -> Step {
    if pc == 0x2d_9ce0 {
        m.push(pc, m.c.edi)?;
        m.c.edi = m.c.ecx;
        m.c.eax = m.r32(0x2d_9ce3, m.c.edi.wrapping_add(8))?;
        if !m.test(m.c.eax) {
            m.c.eax = 0;
            m.test(0);
            m.c.edi = m.pop(0x2d_9d21)?;
            return m.ret(0x2d_9d22, 0);
        }
        m.push(0x2d_9cea, m.c.ebx)?;
        m.c.ebx = m.r32(0x2d_9ceb, m.c.edi.wrapping_add(0x10))?;
        m.push(0x2d_9cee, m.c.esi)?;
        m.c.esi = 0;
        m.test(0);
        m.test(m.c.ebx);
        if m.less_or_equal() {
            return emptied(m);
        }
        return hand_over(m);
    }
    m.c.esi = m.add(m.c.esi, m.c.eax);
    if !m.test(m.c.eax) {
        return flushed(m);
    }
    m.cmp(m.c.esi, m.c.ebx);
    if m.less() {
        return hand_over(m);
    }
    emptied(m)
}

fn hand_over(m: &mut M) -> Step {
    m.c.ecx = m.r32(0x2d_9cf5, m.c.edi.wrapping_add(8))?;
    m.c.eax = m.r32(0x2d_9cf8, m.c.ecx)?;
    m.c.edx = m.c.ebx;
    m.c.edx = m.sub(m.c.edx, m.c.esi);
    m.push(0x2d_9cfe, m.c.edx)?;
    m.c.edx = m.r32(0x2d_9cff, m.c.edi.wrapping_add(0xc))?;
    m.c.edx = m.add(m.c.edx, m.c.esi);
    m.push(0x2d_9d04, m.c.edx)?;
    m.call_slot(0x2d_9d05, m.c.eax, 8, 0x2d_9d08)
}

fn emptied(m: &mut M) -> Step {
    m.w32(0x2d_9d12, m.c.edi.wrapping_add(0x10), 0)?;
    flushed(m)
}

fn flushed(m: &mut M) -> Step {
    m.c.eax = m.c.esi;
    m.c.esi = m.pop(0x2d_9d1b)?;
    m.c.ebx = m.pop(0x2d_9d1c)?;
    m.c.edi = m.pop(0x2d_9d1d)?;
    m.ret(0x2d_9d1e, 0)
}

/// `write(data, length)`: fill the buffer, flushing it through the sink each
/// time it is full. Returns the length taken.
pub(super) fn write(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2d_9d30 => {
            m.push(pc, m.c.ebx)?;
            m.c.ebx = m.stack(0x2d_9d31, 8)?;
            m.push(0x2d_9d35, m.c.ebp)?;
            m.c.ebp = m.stack(0x2d_9d36, 0x10)?;
            m.push(0x2d_9d3a, m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.c.ecx = m.r32(0x2d_9d3d, m.c.esi.wrapping_add(0x10))?;
            m.push(0x2d_9d40, m.c.edi)?;
            m.c.edi = m.r32(0x2d_9d41, m.c.esi.wrapping_add(0x14))?;
            m.c.edi = m.sub(m.c.edi, m.c.ecx);
            m.cmp(m.c.ebp, m.c.edi);
            if m.less_or_equal() {
                return remainder(m);
            }
            fill(m)
        }
        0x2d_9d60 => filled(m),
        0x2d_9d95 => {
            m.c.edi = m.add(m.c.edi, m.c.eax);
            if !m.test(m.c.eax) {
                return drained(m);
            }
            m.cmp(m.c.edi, m.c.ebx);
            if m.less() {
                return drain(m);
            }
            empty(m)
        }
        _ => {
            m.c.eax = m.r32(pc, m.c.esi.wrapping_add(0x10))?;
            m.c.esp = m.add(m.c.esp, 0xc);
            m.c.eax = m.add(m.c.eax, m.c.ebp);
            m.c.edi = m.pop(0x2d_9dd2)?;
            m.w32(0x2d_9dd3, m.c.esi.wrapping_add(0x10), m.c.eax)?;
            m.c.eax = m.stack(0x2d_9dd6, 0x14)?;
            m.c.esi = m.pop(0x2d_9dda)?;
            m.c.ebp = m.pop(0x2d_9ddb)?;
            m.c.ebx = m.pop(0x2d_9ddc)?;
            m.ret(0x2d_9ddd, 8)
        }
    }
}

/// Copy as much as fits.
fn fill(m: &mut M) -> Step {
    m.c.eax = m.r32(0x2d_9d50, m.c.esi.wrapping_add(0x10))?;
    m.c.ecx = m.r32(0x2d_9d53, m.c.esi.wrapping_add(0xc))?;
    m.push(0x2d_9d56, m.c.edi)?;
    m.c.eax = m.add(m.c.eax, m.c.ecx);
    m.push(0x2d_9d59, m.c.ebx)?;
    m.push(0x2d_9d5a, m.c.eax)?;
    m.call(0x2d_9d5b, 0x2d_8db0, 0x2d_9d60)
}

fn filled(m: &mut M) -> Step {
    m.c.edx = m.r32(0x2d_9d60, m.c.esi.wrapping_add(0x10))?;
    m.c.eax = m.r32(0x2d_9d63, m.c.esi.wrapping_add(8))?;
    m.c.ebx = m.add(m.c.ebx, m.c.edi);
    m.c.edx = m.add(m.c.edx, m.c.edi);
    m.c.ebp = m.sub(m.c.ebp, m.c.edi);
    m.c.esp = m.add(m.c.esp, 0xc);
    m.c.edi = 0;
    m.test(0);
    let sink = m.test(m.c.eax);
    m.w32(0x2d_9d73, m.sp(0x14), m.c.ebx)?;
    m.w32(0x2d_9d77, m.c.esi.wrapping_add(0x10), m.c.edx)?;
    m.c.ebx = m.c.edx;
    if !sink {
        return drained(m);
    }
    m.test(m.c.ebx);
    if m.less_or_equal() {
        return empty(m);
    }
    drain(m)
}

fn drain(m: &mut M) -> Step {
    m.c.ecx = m.r32(0x2d_9d82, m.c.esi.wrapping_add(8))?;
    m.c.edx = m.r32(0x2d_9d85, m.c.ecx)?;
    m.c.eax = m.c.ebx;
    m.c.eax = m.sub(m.c.eax, m.c.edi);
    m.push(0x2d_9d8b, m.c.eax)?;
    m.c.eax = m.r32(0x2d_9d8c, m.c.esi.wrapping_add(0xc))?;
    m.c.eax = m.add(m.c.eax, m.c.edi);
    m.push(0x2d_9d91, m.c.eax)?;
    m.call_slot(0x2d_9d92, m.c.edx, 8, 0x2d_9d95)
}

fn empty(m: &mut M) -> Step {
    m.w32(0x2d_9d9f, m.c.esi.wrapping_add(0x10), 0)?;
    drained(m)
}

/// Carry on while the sink took everything.
fn drained(m: &mut M) -> Step {
    m.cmp(m.c.edi, m.c.ebx);
    if !m.zero_flag() {
        m.c.eax = m.stack(0x2d_9de0, 0x18)?;
        m.c.edi = m.pop(0x2d_9de4)?;
        m.c.esi = m.pop(0x2d_9de5)?;
        m.c.eax = m.sub(m.c.eax, m.c.ebp);
        m.c.ebp = m.pop(0x2d_9de8)?;
        m.c.ebx = m.pop(0x2d_9de9)?;
        return m.ret(0x2d_9dea, 8);
    }
    m.c.edi = m.r32(0x2d_9daa, m.c.esi.wrapping_add(0x14))?;
    m.c.ecx = m.r32(0x2d_9dad, m.c.esi.wrapping_add(0x10))?;
    m.c.ebx = m.stack(0x2d_9db0, 0x14)?;
    m.c.edi = m.sub(m.c.edi, m.c.ecx);
    m.cmp(m.c.ebp, m.c.edi);
    if !m.less_or_equal() {
        return fill(m);
    }
    remainder(m)
}

/// The last part fits.
fn remainder(m: &mut M) -> Step {
    m.c.ecx = m.r32(0x2d_9dba, m.c.esi.wrapping_add(0xc))?;
    m.c.edi = m.r32(0x2d_9dbd, m.c.esi.wrapping_add(0x10))?;
    m.push(0x2d_9dc0, m.c.ebp)?;
    m.c.ecx = m.add(m.c.ecx, m.c.edi);
    m.push(0x2d_9dc3, m.c.ebx)?;
    m.push(0x2d_9dc4, m.c.ecx)?;
    m.call(0x2d_9dc5, 0x2d_8db0, 0x2d_9dca)
}

/// Ask the sink whether it is good; without one, whether the buffer has room.
pub(super) fn is_ok(m: &mut M, pc: u32) -> Step {
    if pc != 0x2d_9e00 {
        let value = m.r8(pc, m.c.eax)?;
        m.c.edx = m.c.edx & !0xff | u32::from(value);
        return answer(m, 0x2d_9e16);
    }
    m.push(pc, m.c.ecx)?;
    m.c.eax = m.r32(0x2d_9e01, m.c.ecx.wrapping_add(8))?;
    if m.test(m.c.eax) {
        m.c.ecx = m.c.eax;
        m.c.eax = m.r32(0x2d_9e0a, m.c.ecx)?;
        m.c.edx = m.sp(3);
        m.push(0x2d_9e10, m.c.edx)?;
        return m.call_slot(0x2d_9e11, m.c.eax, 4, 0x2d_9e14);
    }
    m.c.eax = m.r32(0x2d_9e20, m.c.ecx.wrapping_add(0x10))?;
    let capacity = m.r32(0x2d_9e23, m.c.ecx.wrapping_add(0x14))?;
    m.cmp(m.c.eax, capacity);
    let room = u8::from(!m.zero_flag());
    m.c.ecx = m.c.ecx & !0xff | u32::from(room);
    m.c.eax = m.sp(3);
    m.w8(0x2d_9e2d, m.sp(3), room)?;
    let value = m.r8(0x2d_9e31, m.c.eax)?;
    m.c.edx = m.c.edx & !0xff | u32::from(value);
    answer(m, 0x2d_9e33)
}

/// Store DL through the result pointer and return it.
fn answer(m: &mut M, pc: u32) -> Step {
    m.c.eax = m.stack(pc, 8)?;
    m.w8(pc + 4, m.c.eax, m.c.edx as u8)?;
    m.c.ecx = m.pop(pc + 6)?;
    m.ret(pc + 7, 4)
}

pub(super) fn destroy(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2d_9e40 => {
            m.link_unwind(pc, HANDLER)?;
            m.push(0x2d_9e55, m.c.ecx)?;
            m.push(0x2d_9e56, m.c.esi)?;
            m.push(0x2d_9e57, m.c.edi)?;
            m.c.edi = m.c.ecx;
            m.w32(0x2d_9e5a, m.sp(8), m.c.edi)?;
            m.w32(0x2d_9e5e, m.c.edi, VTABLE)?;
            m.w32(0x2d_9e64, m.sp(0x14), 0)?;
            m.call(0x2d_9e6c, 0x2d_9ce0, 0x2d_9e71)
        }
        0x2d_9e71 => {
            m.c.esi = m.r32(pc, m.c.edi.wrapping_add(8))?;
            if m.test(m.c.esi)
                && let Some(call) = release(m, 0x2d_9e78)?
            {
                return Ok(call);
            }
            free_buffer(m)
        }
        0x2d_9e89 => match released(m, pc)? {
            Some(call) => Ok(call),
            None => free_buffer(m),
        },
        0x2d_9ea0 => free_buffer(m),
        _ => destroyed(m),
    }
}

/// Free the buffer when the writer owns it.
fn free_buffer(m: &mut M) -> Step {
    let owned = m.r8(0x2d_9ea0, m.c.edi.wrapping_add(0x18))?;
    m.c.eax = m.c.eax & !0xff | u32::from(owned);
    if !m.test8(owned) {
        return destroyed(m);
    }
    m.c.ecx = m.r32(0x2d_9ea7, MEMORY)?;
    m.c.eax = m.r32(0x2d_9ead, m.c.edi.wrapping_add(0xc))?;
    m.c.edx = m.r32(0x2d_9eb0, m.c.ecx)?;
    m.push(0x2d_9eb2, m.c.eax)?;
    m.call_slot(0x2d_9eb3, m.c.edx, 0xc, 0x2d_9eb6)
}

fn destroyed(m: &mut M) -> Step {
    m.c.ecx = m.stack(0x2d_9eb6, 0xc)?;
    m.w32(0x2d_9eba, m.c.edi, DESTROYED_VTABLE)?;
    m.c.edi = m.pop(0x2d_9ec0)?;
    m.c.esi = m.pop(0x2d_9ec1)?;
    m.w32(0x2d_9ec2, m.c.fs_base, m.c.ecx)?;
    m.c.esp = m.add(m.c.esp, 0x10);
    m.ret(0x2d_9ecc, 0)
}

/// A writer on the caller's memory, `(buffer, size, terminate)`: with the
/// flag, the last byte is kept back and the buffer is cleared.
pub(super) fn construct_over(m: &mut M, pc: u32) -> Step {
    if pc != 0x2d_9f00 {
        m.c.esp = m.add(m.c.esp, 0xc);
        return constructed_over(m);
    }
    m.link_unwind(pc, HANDLER)?;
    m.push(0x2d_9f15, m.c.ecx)?;
    m.push(0x2d_9f16, m.c.ebx)?;
    m.push(0x2d_9f17, m.c.esi)?;
    m.c.esi = m.c.ecx;
    m.push(0x2d_9f1a, m.c.edi)?;
    m.w32(0x2d_9f1b, m.sp(0xc), m.c.esi)?;
    m.w16(0x2d_9f1f, m.c.esi.wrapping_add(6), 1)?;
    let terminate = m.r8(0x2d_9f25, m.sp(0x28))?;
    m.c.edx = m.c.edx & !0xff | u32::from(terminate);
    m.c.edi = m.stack(0x2d_9f29, 0x20)?;
    m.c.ecx = m.stack(0x2d_9f2d, 0x24)?;
    m.c.ebx = 0;
    m.test(0);
    m.cmp8(terminate, 0);
    let plain = m.zero_flag();
    m.w32(0x2d_9f35, m.sp(0x18), 0)?;
    m.w32(0x2d_9f39, m.c.esi, VTABLE)?;
    m.w32(0x2d_9f3f, m.c.esi.wrapping_add(8), 0)?;
    m.w32(0x2d_9f42, m.c.esi.wrapping_add(0xc), m.c.edi)?;
    m.w32(0x2d_9f45, m.c.esi.wrapping_add(0x10), 0)?;
    m.c.eax = m.c.ecx.wrapping_sub(1);
    if plain {
        m.c.eax = m.c.ecx;
    }
    m.cmp8(terminate, 0);
    m.w32(0x2d_9f51, m.c.esi.wrapping_add(0x14), m.c.eax)?;
    m.w8(0x2d_9f54, m.c.esi.wrapping_add(0x18), 0)?;
    if plain {
        return constructed_over(m);
    }
    m.push(0x2d_9f59, m.c.ecx)?;
    m.push(0x2d_9f5a, m.c.ebx)?;
    m.push(0x2d_9f5b, m.c.edi)?;
    m.call(0x2d_9f5c, 0x2d_8de0, 0x2d_9f61)
}

fn constructed_over(m: &mut M) -> Step {
    m.c.ecx = m.stack(0x2d_9f64, 0x10)?;
    m.c.edi = m.pop(0x2d_9f68)?;
    m.c.eax = m.c.esi;
    m.c.esi = m.pop(0x2d_9f6b)?;
    m.c.ebx = m.pop(0x2d_9f6c)?;
    m.w32(0x2d_9f6d, m.c.fs_base, m.c.ecx)?;
    m.c.esp = m.add(m.c.esp, 0x10);
    m.ret(0x2d_9f77, 0xc)
}

/// A writer over a sink with its own buffer, `(sink, size)`.
pub(super) fn construct(m: &mut M, pc: u32) -> Step {
    if pc != 0x2d_9f80 {
        m.c.ecx = m.stack(pc, 0xc)?;
        m.w32(0x2d_9fe2, m.c.esi.wrapping_add(0x14), m.c.edi)?;
        m.w32(0x2d_9fe5, m.c.esi.wrapping_add(0xc), m.c.eax)?;
        m.w32(0x2d_9fe8, m.c.esi.wrapping_add(0x10), 0)?;
        m.c.edi = m.pop(0x2d_9fef)?;
        m.c.eax = m.c.esi;
        m.c.esi = m.pop(0x2d_9ff2)?;
        m.w32(0x2d_9ff3, m.c.fs_base, m.c.ecx)?;
        m.c.esp = m.add(m.c.esp, 0x10);
        return m.ret(0x2d_9ffd, 8);
    }
    m.link_unwind(pc, HANDLER)?;
    m.push(0x2d_9f95, m.c.ecx)?;
    m.push(0x2d_9f96, m.c.esi)?;
    m.c.esi = m.c.ecx;
    m.c.eax = 1;
    m.push(0x2d_9f9e, m.c.edi)?;
    m.w32(0x2d_9f9f, m.sp(8), m.c.esi)?;
    m.w16(0x2d_9fa3, m.c.esi.wrapping_add(6), m.c.eax as u16)?;
    m.c.ecx = m.stack(0x2d_9fa7, 0x1c)?;
    m.w32(0x2d_9fab, m.c.esi.wrapping_add(8), m.c.ecx)?;
    m.w32(0x2d_9fae, m.c.esi, VTABLE)?;
    m.w8(0x2d_9fb4, m.c.esi.wrapping_add(0x18), m.c.eax as u8)?;
    m.c.eax = m.r32(0x2d_9fb7, m.c.esi.wrapping_add(8))?;
    let sink = m.test(m.c.eax);
    m.w32(0x2d_9fbc, m.sp(0x14), 0)?;
    if sink {
        m.step_word(0x2d_9fc6, m.c.eax.wrapping_add(6), true)?;
    }
    m.c.edi = m.stack(0x2d_9fca, 0x20)?;
    m.c.ecx = m.r32(0x2d_9fce, MEMORY)?;
    m.c.edx = m.r32(0x2d_9fd4, m.c.ecx)?;
    m.push(0x2d_9fd6, 0x15)?;
    m.push(0x2d_9fd8, m.c.edi)?;
    m.push(0x2d_9fd9, 0x40)?;
    m.call_slot(0x2d_9fdb, m.c.edx, 8, 0x2d_9fde)
}
