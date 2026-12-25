//! `hkOstream`: a reference to a stream writer at `+8h`.

use super::*;

const VTABLE: u32 = 0x41_1e2c;
const DESTROY_HANDLER: u32 = 0x37_3d28;
const CONSTRUCT_HANDLER: u32 = 0x37_3d53;
/// Written for a null string.
const NULL_TEXT: u32 = 0x41_1e24;
const SIGNED_FORMAT: u32 = 0x41_1e30;
const UNSIGNED_FORMAT: u32 = 0x41_1e34;

/// Drop the writer, destroying it at zero.
pub(super) fn destroy(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2d_8e70 => {
            m.link_unwind(pc, DESTROY_HANDLER)?;
            m.push(0x2d_8e85, m.c.ecx)?;
            m.push(0x2d_8e86, m.c.esi)?;
            m.push(0x2d_8e87, m.c.edi)?;
            m.c.edi = m.c.ecx;
            m.w32(0x2d_8e8a, m.sp(8), m.c.edi)?;
            m.w32(0x2d_8e8e, m.c.edi, VTABLE)?;
            m.c.esi = m.r32(0x2d_8e94, m.c.edi.wrapping_add(8))?;
            let held = m.test(m.c.esi);
            m.w32(0x2d_8e99, m.sp(0x14), 0)?;
            if held && let Some(call) = release(m, 0x2d_8ea3)? {
                return Ok(call);
            }
            destroyed(m)
        }
        0x2d_8eb4 => match released(m, pc)? {
            Some(call) => Ok(call),
            None => destroyed(m),
        },
        _ => destroyed(m),
    }
}

fn destroyed(m: &mut M) -> Step {
    m.c.ecx = m.stack(0x2d_8ecb, 0xc)?;
    m.w32(0x2d_8ecf, m.c.edi, DESTROYED_VTABLE)?;
    m.c.edi = m.pop(0x2d_8ed5)?;
    m.c.esi = m.pop(0x2d_8ed6)?;
    m.w32(0x2d_8ed7, m.c.fs_base, m.c.ecx)?;
    m.c.esp = m.add(m.c.esp, 0x10);
    m.ret(0x2d_8ee1, 0)
}

/// Write the one byte argument.
pub(super) fn put_byte(m: &mut M, pc: u32) -> Step {
    if pc != 0x2d_8ef0 {
        m.c.eax = m.c.esi;
        m.c.esi = m.pop(0x2d_8f04)?;
        return m.ret(0x2d_8f05, 4);
    }
    m.push(pc, m.c.esi)?;
    m.c.esi = m.c.ecx;
    m.c.ecx = m.r32(0x2d_8ef3, m.c.esi.wrapping_add(8))?;
    m.c.eax = m.r32(0x2d_8ef6, m.c.ecx)?;
    m.push(0x2d_8ef8, 1)?;
    m.c.edx = m.sp(0xc);
    m.push(0x2d_8efe, m.c.edx)?;
    m.call_slot(0x2d_8eff, m.c.eax, 8, 0x2d_8f02)
}

/// Write a C string, or a placeholder for null.
pub(super) fn put_string(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2d_8f10 => {
            m.push(pc, m.c.ebx)?;
            m.c.ebx = m.stack(0x2d_8f11, 8)?;
            let text = m.test(m.c.ebx);
            m.push(0x2d_8f17, m.c.esi)?;
            m.push(0x2d_8f18, m.c.edi)?;
            m.c.edi = m.c.ecx;
            m.c.esi = m.r32(0x2d_8f1b, m.c.edi.wrapping_add(8))?;
            if !text {
                m.c.eax = m.r32(0x2d_8f3c, m.c.esi)?;
                m.push(0x2d_8f3e, 6)?;
                m.push(0x2d_8f40, NULL_TEXT)?;
                m.c.ecx = m.c.esi;
                return m.call_slot(0x2d_8f47, m.c.eax, 8, 0x2d_8f4a);
            }
            m.push(0x2d_8f20, m.c.ebp)?;
            m.c.ebp = m.r32(0x2d_8f21, m.c.esi)?;
            m.push(0x2d_8f23, m.c.ebx)?;
            m.call(0x2d_8f24, 0x2d_8d80, 0x2d_8f29)
        }
        0x2d_8f29 => {
            m.c.esp = m.add(m.c.esp, 4);
            m.push(0x2d_8f2c, m.c.eax)?;
            m.push(0x2d_8f2d, m.c.ebx)?;
            m.c.ecx = m.c.esi;
            m.call_slot(0x2d_8f30, m.c.ebp, 8, 0x2d_8f33)
        }
        0x2d_8f33 => {
            m.c.ebp = m.pop(pc)?;
            put_string_return(m, 0x2d_8f34)
        }
        _ => put_string_return(m, 0x2d_8f4a),
    }
}

/// `eax = this` and the three pops both paths end with.
fn put_string_return(m: &mut M, pc: u32) -> Step {
    m.c.eax = m.c.edi;
    m.c.edi = m.pop(pc + 2)?;
    m.c.esi = m.pop(pc + 3)?;
    m.c.ebx = m.pop(pc + 4)?;
    m.ret(pc + 5, 4)
}

/// Format one number into a 400h-byte local and write it. `entry` is the
/// method's address; both methods have the same layout.
fn put_number(m: &mut M, pc: u32, entry: u32, format: u32) -> Step {
    match pc - entry {
        0 => {
            m.c.eax = m.stack(entry, 4)?;
            m.c.esp = m.sub(m.c.esp, 0x400);
            m.push(entry + 0xa, m.c.ebx)?;
            m.push(entry + 0xb, m.c.esi)?;
            m.push(entry + 0xc, m.c.edi)?;
            m.push(entry + 0xd, m.c.eax)?;
            m.push(entry + 0xe, format)?;
            m.c.esi = m.c.ecx;
            m.c.ecx = m.sp(0x14);
            m.push(entry + 0x19, 0x400)?;
            m.push(entry + 0x1e, m.c.ecx)?;
            m.call(entry + 0x1f, 0x2d_8ca0, entry + 0x24)
        }
        0x24 => {
            m.c.edi = m.r32(pc, m.c.esi.wrapping_add(8))?;
            m.c.ebx = m.r32(entry + 0x27, m.c.edi)?;
            m.c.edx = m.sp(0x1c);
            m.push(entry + 0x2d, m.c.edx)?;
            m.call(entry + 0x2e, 0x2d_8d80, entry + 0x33)
        }
        0x33 => {
            m.c.esp = m.add(m.c.esp, 0x14);
            m.push(entry + 0x36, m.c.eax)?;
            m.c.eax = m.sp(0x10);
            m.push(entry + 0x3b, m.c.eax)?;
            m.c.ecx = m.c.edi;
            m.call_slot(entry + 0x3e, m.c.ebx, 8, entry + 0x41)
        }
        _ => {
            m.c.edi = m.pop(pc)?;
            m.c.eax = m.c.esi;
            m.c.esi = m.pop(entry + 0x44)?;
            m.c.ebx = m.pop(entry + 0x45)?;
            m.c.esp = m.add(m.c.esp, 0x400);
            m.ret(entry + 0x4c, 4)
        }
    }
}

pub(super) fn put_signed(m: &mut M, pc: u32) -> Step {
    put_number(m, pc, 0x2d_8f60, SIGNED_FORMAT)
}

pub(super) fn put_unsigned(m: &mut M, pc: u32) -> Step {
    put_number(m, pc, 0x2d_8fb0, UNSIGNED_FORMAT)
}

/// `printf(stream, format, ...)`, cdecl.
pub(super) fn print(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2d_9000 => {
            m.c.ecx = m.stack(pc, 8)?;
            m.c.esp = m.sub(m.c.esp, 0x400);
            m.push(0x2d_900a, m.c.esi)?;
            m.push(0x2d_900b, m.c.edi)?;
            m.c.eax = m.sp(0x414);
            m.push(0x2d_9013, m.c.eax)?;
            m.push(0x2d_9014, m.c.ecx)?;
            m.c.edx = m.sp(0x10);
            m.push(0x2d_9019, 0x400)?;
            m.push(0x2d_901e, m.c.edx)?;
            m.call(0x2d_901f, 0x2d_8c90, 0x2d_9024)
        }
        0x2d_9024 => {
            m.c.eax = m.stack(pc, 0x41c)?;
            m.c.esi = m.r32(0x2d_902b, m.c.eax.wrapping_add(8))?;
            m.c.edi = m.r32(0x2d_902e, m.c.esi)?;
            m.c.ecx = m.sp(0x18);
            m.push(0x2d_9034, m.c.ecx)?;
            m.call(0x2d_9035, 0x2d_8d80, 0x2d_903a)
        }
        0x2d_903a => {
            m.c.esp = m.add(m.c.esp, 0x14);
            m.push(0x2d_903d, m.c.eax)?;
            m.c.edx = m.sp(0xc);
            m.push(0x2d_9042, m.c.edx)?;
            m.c.ecx = m.c.esi;
            m.call_slot(0x2d_9045, m.c.edi, 8, 0x2d_9048)
        }
        _ => {
            m.c.edi = m.pop(pc)?;
            m.c.esi = m.pop(0x2d_9049)?;
            m.c.esp = m.add(m.c.esp, 0x400);
            m.ret(0x2d_9050, 0)
        }
    }
}

/// `jmp writer->vtable[3]`.
pub(super) fn flush_tail(m: &mut M, pc: u32) -> Step {
    m.c.ecx = m.r32(pc, m.c.ecx.wrapping_add(8))?;
    m.c.eax = m.r32(0x2d_9063, m.c.ecx)?;
    let target = m.r32(0x2d_9065, m.c.eax.wrapping_add(0xc))?;
    m.jump(0x2d_9065, target)
}

/// Flush the stream argument and return it.
pub(super) fn flush(m: &mut M, pc: u32) -> Step {
    if pc != 0x2d_9070 {
        m.c.eax = m.c.esi;
        m.c.esi = m.pop(0x2d_907f)?;
        return m.ret(0x2d_9080, 0);
    }
    m.push(pc, m.c.esi)?;
    m.c.esi = m.stack(0x2d_9071, 8)?;
    m.c.ecx = m.r32(0x2d_9075, m.c.esi.wrapping_add(8))?;
    m.c.eax = m.r32(0x2d_9078, m.c.ecx)?;
    m.call_slot(0x2d_907a, m.c.eax, 0xc, 0x2d_907d)
}

/// A stream over an existing writer, taking a reference.
pub(super) fn wrap(m: &mut M, _: u32) -> Step {
    m.c.eax = m.c.ecx;
    m.c.ecx = m.stack(0x2d_9092, 4)?;
    m.w32(0x2d_9096, m.c.eax, VTABLE)?;
    m.w32(0x2d_909c, m.c.eax.wrapping_add(8), m.c.ecx)?;
    m.step_word(0x2d_909f, m.c.ecx.wrapping_add(6), true)?;
    m.ret(0x2d_90a3, 4)
}

/// A stream over a new buffered writer on the caller's memory.
pub(super) fn construct_buffered(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2d_90e0 => {
            m.link_unwind(pc, CONSTRUCT_HANDLER)?;
            m.c.esp = m.sub(m.c.esp, 8);
            m.push(0x2d_90f8, m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.w32(0x2d_90fb, m.sp(4), m.c.esi)?;
            m.w32(0x2d_90ff, m.c.esi, VTABLE)?;
            m.c.ecx = m.r32(0x2d_9105, MEMORY)?;
            m.c.eax = m.r32(0x2d_910b, m.c.ecx)?;
            m.push(0x2d_910d, 0x15)?;
            m.push(0x2d_910f, 0x1c)?;
            m.w32(0x2d_9111, m.sp(0x1c), 0)?;
            m.call_slot(0x2d_9119, m.c.eax, 0x10, 0x2d_911c)
        }
        0x2d_911c => {
            m.w16(pc, m.c.eax.wrapping_add(4), 0x1c)?;
            m.w32(0x2d_9122, m.sp(8), m.c.eax)?;
            m.c.ecx = m.stack(0x2d_9126, 0x24)?;
            m.c.edx = m.stack(0x2d_912a, 0x20)?;
            m.push(0x2d_912e, m.c.ecx)?;
            m.c.ecx = m.stack(0x2d_912f, 0x20)?;
            m.push(0x2d_9133, m.c.edx)?;
            m.push(0x2d_9134, m.c.ecx)?;
            m.c.ecx = m.c.eax;
            m.w8(0x2d_9137, m.sp(0x20), 1)?;
            m.call(0x2d_913c, 0x2d_9f00, 0x2d_9141)
        }
        _ => {
            m.c.ecx = m.stack(pc, 0xc)?;
            m.w32(0x2d_9145, m.c.esi.wrapping_add(8), m.c.eax)?;
            m.c.eax = m.c.esi;
            m.c.esi = m.pop(0x2d_914a)?;
            m.w32(0x2d_914b, m.c.fs_base, m.c.ecx)?;
            m.c.esp = m.add(m.c.esp, 0x14);
            m.ret(0x2d_9155, 0xc)
        }
    }
}
