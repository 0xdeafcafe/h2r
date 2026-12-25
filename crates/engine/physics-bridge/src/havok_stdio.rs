//! Havok's file stream factory and the file-backed readers' and writers'
//! destructors. File I/O stays behind the guest CRT calls.

use crate::callback_abi::{Site, site};
use crate::shape_math::{M, R, Step};

const MEMORY: u32 = 0x48_0118;
const BASE_VTABLE: u32 = 0x45_2c30;
const READER_VTABLE: u32 = 0x41_1d5c;
const WRITER_VTABLE: u32 = 0x41_1d88;
const READER_HANDLER: u32 = 0x37_3c56;
const WRITER_HANDLER: u32 = 0x37_3c76;
const LAST_REFERENCE: u32 = 0x27_9740;
const READER: u32 = 0x2d_7880;
const WRITER: u32 = 0x2d_7aa0;
const BUFFERED_READER: u32 = 0x2d_9c00;
const BUFFERED_WRITER: u32 = 0x2d_9f80;
const FCLOSE: u32 = 0x32_1c71;

pub(crate) const CALLEES: [(u32, u32); 6] = [
    (LAST_REFERENCE, 0),
    (READER, 4),
    (WRITER, 4),
    (BUFFERED_READER, 8),
    (BUFFERED_WRITER, 8),
    (FCLOSE, 0),
];
pub(crate) const REFERENCES: [u32; 5] = [
    0x0a_9ef0,
    0x2d_8640,
    0x2d_86a0,
    READER_HANDLER,
    WRITER_HANDLER,
];

macro_rules! body {
    ($handler:path) => {
        |pc, cpu, mem| crate::shape_math::run($handler, pc, cpu, mem)
    };
}

pub(crate) static SITES: [Site; 4] = [
    site(
        0x2d_7750,
        261,
        0x9189_73bc_c19b_cae3,
        body!(open_reader),
        &[
            0x2d_7776, 0x2d_7794, 0x2d_77aa, 0x2d_77c8, 0x2d_77e7, 0x2d_7802, 0x2d_782c,
        ],
    ),
    site(
        0x2d_7990,
        33,
        0x153a_535f_497a_7df6,
        body!(destroy_reader),
        &[0x2d_79a6],
    ),
    site(
        0x2d_79c0,
        215,
        0x2286_c5d2_4247_6d28,
        body!(open_writer),
        &[
            0x2d_79e7, 0x2d_7a05, 0x2d_7a1e, 0x2d_7a3d, 0x2d_7a58, 0x2d_7a82,
        ],
    ),
    site(
        0x2d_7bd0,
        47,
        0x0882_0742_a9f4_400f,
        body!(destroy_writer),
        &[0x2d_7bed],
    ),
];

#[cfg(test)]
mod tests;

fn open_reader(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2d_7750 => {
            m.link_unwind(pc, READER_HANDLER)?;
            m.push(0x2d_7765, m.c.ecx)?;
            m.c.ecx = m.r32(0x2d_7766, MEMORY)?;
            m.c.eax = m.r32(0x2d_776c, m.c.ecx)?;
            m.push(0x2d_776e, m.c.esi)?;
            m.push(0x2d_776f, 0x15)?;
            m.push(0x2d_7771, 0x14)?;
            m.call_slot(0x2d_7773, m.c.eax, 0x10, 0x2d_7776)
        }
        0x2d_7776 => {
            m.w16(pc, m.c.eax.wrapping_add(4), 0x14)?;
            m.w32(0x2d_777c, m.sp(4), m.c.eax)?;
            m.c.ecx = m.stack(0x2d_7780, 0x18)?;
            m.push(0x2d_7784, m.c.ecx)?;
            m.c.ecx = m.c.eax;
            m.w32(0x2d_7787, m.sp(0x14), 0)?;
            m.call(0x2d_778f, READER, 0x2d_7794)
        }
        0x2d_7794 => {
            m.c.esi = m.c.eax;
            m.c.edx = m.r32(0x2d_7796, m.c.esi)?;
            m.c.eax = m.sp(0x18);
            m.push(0x2d_779c, m.c.eax)?;
            m.c.ecx = m.c.esi;
            m.w32(0x2d_779f, m.sp(0x14), u32::MAX)?;
            m.call_slot(0x2d_77a7, m.c.edx, 0x10, 0x2d_77aa)
        }
        0x2d_77aa => open_buffered_reader(m),
        0x2d_77c8 => {
            m.w16(pc, m.c.eax.wrapping_add(4), 0x24)?;
            m.w32(0x2d_77ce, m.sp(8), m.c.eax)?;
            m.push(0x2d_77d2, 0x1000)?;
            m.push(0x2d_77d7, m.c.esi)?;
            m.c.ecx = m.c.eax;
            m.w32(0x2d_77da, m.sp(0x1c), 1)?;
            m.call(0x2d_77e2, BUFFERED_READER, 0x2d_77e7)
        }
        0x2d_77e7 => {
            let last = drop_stream_ref(m, pc)?;
            m.c.ebx = m.c.eax;
            m.w32(0x2d_77f2, m.sp(0x14), u32::MAX)?;
            if last {
                m.push(0x2d_77fc, m.c.esi)?;
                m.call(0x2d_77fd, LAST_REFERENCE, 0x2d_7802)
            } else {
                return_buffered_reader(m)
            }
        }
        0x2d_7802 => {
            m.c.esp = m.add(m.c.esp, 4);
            if m.test8(m.c.eax as u8) {
                m.c.eax = m.c.ebx;
                m.c.ebx = m.pop(0x2d_780b)?;
                m.w16(0x2d_780c, m.c.esi.wrapping_add(6), 1)?;
                m.c.esi = m.pop(0x2d_7812)?;
                m.c.ecx = m.stack(0x2d_7813, 4)?;
                unlink_and_return(m, 0x2d_7817, 4)
            } else {
                delete_stream(m, 0x2d_7824)
            }
        }
        0x2d_782c => return_buffered_reader(m),
        _ => unreachable!("stdio reader factory dispatch at {pc:#x}"),
    }
}

fn open_buffered_reader(m: &mut M) -> Step {
    let ok = m.r8(0x2d_77aa, m.c.eax)?;
    m.cmp8(ok, 0);
    m.c.eax = (m.c.eax & !0xff) | u32::from(m.zero_flag());
    if !m.test8(m.c.eax as u8) {
        m.c.ecx = m.stack(0x2d_7841, 8)?;
        m.c.eax = m.c.esi;
        m.c.esi = m.pop(0x2d_7847)?;
        return unlink_and_return(m, 0x2d_7848, 4);
    }

    m.c.ecx = m.r32(0x2d_77b8, MEMORY)?;
    m.c.edx = m.r32(0x2d_77be, m.c.ecx)?;
    m.push(0x2d_77c0, m.c.ebx)?;
    m.push(0x2d_77c1, 0x15)?;
    m.push(0x2d_77c3, 0x24)?;
    m.call_slot(0x2d_77c5, m.c.edx, 0x10, 0x2d_77c8)
}

fn return_buffered_reader(m: &mut M) -> Step {
    m.c.eax = m.c.ebx;
    m.c.ebx = m.pop(0x2d_782e)?;
    m.c.esi = m.pop(0x2d_782f)?;
    m.c.ecx = m.stack(0x2d_7830, 4)?;
    unlink_and_return(m, 0x2d_7834, 4)
}

fn open_writer(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2d_79c0 => {
            m.link_unwind(pc, WRITER_HANDLER)?;
            m.push(0x2d_79d5, m.c.ecx)?;
            m.c.ecx = m.r32(0x2d_79d6, MEMORY)?;
            m.c.eax = m.r32(0x2d_79dc, m.c.ecx)?;
            m.push(0x2d_79de, m.c.esi)?;
            m.push(0x2d_79df, m.c.edi)?;
            m.push(0x2d_79e0, 0x15)?;
            m.push(0x2d_79e2, 0x10)?;
            m.call_slot(0x2d_79e4, m.c.eax, 0x10, 0x2d_79e7)
        }
        0x2d_79e7 => {
            m.w16(pc, m.c.eax.wrapping_add(4), 0x10)?;
            m.w32(0x2d_79ed, m.sp(8), m.c.eax)?;
            m.c.ecx = m.stack(0x2d_79f1, 0x1c)?;
            m.push(0x2d_79f5, m.c.ecx)?;
            m.c.ecx = m.c.eax;
            m.w32(0x2d_79f8, m.sp(0x18), 0)?;
            m.call(0x2d_7a00, WRITER, 0x2d_7a05)
        }
        0x2d_7a05 => {
            m.c.ecx = m.r32(pc, MEMORY)?;
            m.c.edx = m.r32(0x2d_7a0b, m.c.ecx)?;
            m.push(0x2d_7a0d, 0x15)?;
            m.push(0x2d_7a0f, 0x1c)?;
            m.c.esi = m.c.eax;
            m.w32(0x2d_7a13, m.sp(0x1c), u32::MAX)?;
            m.call_slot(0x2d_7a1b, m.c.edx, 0x10, 0x2d_7a1e)
        }
        0x2d_7a1e => {
            m.w16(pc, m.c.eax.wrapping_add(4), 0x1c)?;
            m.w32(0x2d_7a24, m.sp(0x1c), m.c.eax)?;
            m.push(0x2d_7a28, 0x1000)?;
            m.push(0x2d_7a2d, m.c.esi)?;
            m.c.ecx = m.c.eax;
            m.w32(0x2d_7a30, m.sp(0x1c), 1)?;
            m.call(0x2d_7a38, BUFFERED_WRITER, 0x2d_7a3d)
        }
        0x2d_7a3d => {
            let last = drop_stream_ref(m, pc)?;
            m.c.edi = m.c.eax;
            m.w32(0x2d_7a48, m.sp(0x14), u32::MAX)?;
            if last {
                m.push(0x2d_7a52, m.c.esi)?;
                m.call(0x2d_7a53, LAST_REFERENCE, 0x2d_7a58)
            } else {
                return_buffered_writer(m)
            }
        }
        0x2d_7a58 => {
            m.c.esp = m.add(m.c.esp, 4);
            if m.test8(m.c.eax as u8) {
                m.c.eax = m.c.edi;
                m.c.edi = m.pop(0x2d_7a61)?;
                m.w16(0x2d_7a62, m.c.esi.wrapping_add(6), 1)?;
                m.c.esi = m.pop(0x2d_7a68)?;
                m.c.ecx = m.stack(0x2d_7a69, 4)?;
                unlink_and_return(m, 0x2d_7a6d, 4)
            } else {
                delete_stream(m, 0x2d_7a7a)
            }
        }
        0x2d_7a82 => return_buffered_writer(m),
        _ => unreachable!("stdio writer factory dispatch at {pc:#x}"),
    }
}

fn return_buffered_writer(m: &mut M) -> Step {
    m.c.ecx = m.stack(0x2d_7a82, 0xc)?;
    m.c.eax = m.c.edi;
    m.c.edi = m.pop(0x2d_7a88)?;
    m.c.esi = m.pop(0x2d_7a89)?;
    unlink_and_return(m, 0x2d_7a8a, 4)
}

fn drop_stream_ref(m: &mut M, pc: u32) -> R<bool> {
    let count = m.c.esi.wrapping_add(6);
    m.step_word(pc, count, false)?;
    let left = m.r16(pc + 4, count)?;
    m.cmp16(left, 0);
    Ok(m.zero_flag())
}

fn delete_stream(m: &mut M, pc: u32) -> Step {
    m.c.eax = m.r32(pc, m.c.esi)?;
    m.push(pc + 2, 1)?;
    m.c.ecx = m.c.esi;
    m.call_slot(pc + 6, m.c.eax, 0, pc + 8)
}

fn unlink_and_return(m: &mut M, pc: u32, pops: u32) -> Step {
    m.w32(pc, m.c.fs_base, m.c.ecx)?;
    m.c.esp = m.add(m.c.esp, 0x10);
    m.ret(pc + 10, pops)
}

fn destroy_reader(m: &mut M, pc: u32) -> Step {
    if pc == 0x2d_7990 {
        m.push(pc, m.c.esi)?;
        m.c.esi = m.c.ecx;
        m.c.eax = m.r32(0x2d_7993, m.c.esi.wrapping_add(0xc))?;
        let open = m.test(m.c.eax);
        m.w32(0x2d_7998, m.c.esi, READER_VTABLE)?;
        if open {
            m.push(0x2d_79a0, m.c.eax)?;
            return m.call(0x2d_79a1, FCLOSE, 0x2d_79a6);
        }
    } else {
        m.c.esp = m.add(m.c.esp, 4);
    }
    m.w32(0x2d_79a9, m.c.esi, BASE_VTABLE)?;
    m.c.esi = m.pop(0x2d_79af)?;
    m.ret(0x2d_79b0, 0)
}

fn destroy_writer(m: &mut M, pc: u32) -> Step {
    if pc == 0x2d_7bd0 {
        m.push(pc, m.c.esi)?;
        m.c.esi = m.c.ecx;
        m.c.eax = m.r32(0x2d_7bd3, m.c.esi.wrapping_add(8))?;
        let open = m.test(m.c.eax);
        m.w32(0x2d_7bd8, m.c.esi, WRITER_VTABLE)?;
        if open {
            let owned = m.r8(0x2d_7be0, m.c.esi.wrapping_add(0xc))?;
            m.c.ecx = (m.c.ecx & !0xff) | u32::from(owned);
            if m.test8(owned) {
                m.push(0x2d_7be7, m.c.eax)?;
                return m.call(0x2d_7be8, FCLOSE, 0x2d_7bed);
            }
        }
    } else {
        m.c.esp = m.add(m.c.esp, 4);
    }
    m.w32(0x2d_7bf0, m.c.esi.wrapping_add(8), 0)?;
    m.w32(0x2d_7bf7, m.c.esi, BASE_VTABLE)?;
    m.c.esi = m.pop(0x2d_7bfd)?;
    m.ret(0x2d_7bfe, 0)
}
