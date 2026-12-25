//! Havok's default console owns the two ostream fields backed by the
//! platform stream factory. Their guest frames track partial construction.

use crate::callback_abi::{Site, site};
use crate::shape_math::{M, R, Step};

const STREAM_FACTORY: u32 = 0x48_0180;
const CONSOLE_VTABLE: u32 = 0x41_1d20;
const BASE_VTABLE: u32 = 0x45_2c30;
const CREATE_HANDLER: u32 = 0x37_3c0e;
const DESTROY_HANDLER: u32 = 0x37_3c33;
const LAST_REFERENCE: u32 = 0x27_9740;
const WRAP_WRITER: u32 = 0x2d_9090;
const DESTROY_OSTREAM: u32 = 0x2d_8e70;

pub(crate) const CALLEES: [(u32, u32); 3] =
    [(LAST_REFERENCE, 0), (DESTROY_OSTREAM, 0), (WRAP_WRITER, 4)];
pub(crate) const REFERENCES: [u32; 7] = [
    0x0a_9ef0,
    0x17_5f40,
    0x2d_7750,
    0x2d_79c0,
    0x2d_7c00,
    CREATE_HANDLER,
    DESTROY_HANDLER,
];

macro_rules! body {
    ($handler:path) => {
        |pc, cpu, mem| crate::shape_math::run($handler, pc, cpu, mem)
    };
}

pub(crate) static SITES: [Site; 2] = [
    site(
        0x2d_7570,
        224,
        0x6ceb_2b4e_aaa4_bec2,
        body!(create_console),
        &[
            0x2d_75b2, 0x2d_75bb, 0x2d_75cc, 0x2d_75d5, 0x2d_75ee, 0x2d_7602, 0x2d_7616, 0x2d_763c,
        ],
    ),
    site(
        0x2d_76a0,
        80,
        0x12b9_5e93_ae73_9193,
        body!(destroy_console),
        &[0x2d_76cd, 0x2d_76da],
    ),
];

#[cfg(test)]
mod tests;

fn create_console(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2d_7570 => {
            m.link_unwind(pc, CREATE_HANDLER)?;
            m.push(0x2d_7585, m.c.ecx)?;
            m.push(0x2d_7586, m.c.ebx)?;
            m.push(0x2d_7587, m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.c.ebx = 1;
            m.push(0x2d_758f, m.c.edi)?;
            m.w32(0x2d_7590, m.sp(0xc), m.c.esi)?;
            m.w16(0x2d_7594, m.c.esi.wrapping_add(6), m.c.ebx as u16)?;
            m.w32(0x2d_7598, m.c.esi, CONSOLE_VTABLE)?;
            m.c.ecx = m.r32(0x2d_759e, STREAM_FACTORY)?;
            m.c.eax = m.r32(0x2d_75a4, m.c.ecx)?;
            m.push(0x2d_75a6, m.c.ebx)?;
            m.w32(0x2d_75a7, m.sp(0x1c), 0)?;
            m.call_slot(0x2d_75af, m.c.eax, 4, 0x2d_75b2)
        }
        0x2d_75b2 => {
            m.push(pc, m.c.eax)?;
            m.c.ecx = m.c.esi.wrapping_add(8);
            m.call(0x2d_75b6, WRAP_WRITER, 0x2d_75bb)
        }
        0x2d_75bb => {
            m.c.ecx = m.r32(pc, STREAM_FACTORY)?;
            m.c.edx = m.r32(0x2d_75c1, m.c.ecx)?;
            m.push(0x2d_75c3, 2)?;
            m.w8(0x2d_75c5, m.sp(0x1c), m.c.ebx as u8)?;
            m.call_slot(0x2d_75c9, m.c.edx, 4, 0x2d_75cc)
        }
        0x2d_75cc => {
            m.push(pc, m.c.eax)?;
            m.c.ecx = m.c.esi.wrapping_add(0x14);
            m.call(0x2d_75d0, WRAP_WRITER, 0x2d_75d5)
        }
        0x2d_75d5 => {
            m.c.edi = m.r32(pc, m.c.esi.wrapping_add(0x10))?;
            let last = last_reference(m, 0x2d_75d8)?;
            m.w8(0x2d_75e1, m.sp(0x18), 2)?;
            if last {
                m.push(0x2d_75e8, m.c.edi)?;
                m.call(0x2d_75e9, LAST_REFERENCE, 0x2d_75ee)
            } else {
                release_error_writer(m)
            }
        }
        0x2d_75ee => {
            m.c.esp = m.add(m.c.esp, 4);
            if m.test8(m.c.eax as u8) {
                m.w16(0x2d_75f5, m.c.edi.wrapping_add(6), m.c.ebx as u16)?;
                release_error_writer(m)
            } else {
                m.c.eax = m.r32(0x2d_75fb, m.c.edi)?;
                m.push(0x2d_75fd, m.c.ebx)?;
                m.c.ecx = m.c.edi;
                m.call_slot(0x2d_7600, m.c.eax, 0, 0x2d_7602)
            }
        }
        0x2d_7602 => release_error_writer(m),
        0x2d_7616 => {
            m.c.esp = m.add(m.c.esp, 4);
            if m.test8(m.c.eax as u8) {
                m.w16(0x2d_761d, m.c.edi.wrapping_add(6), m.c.ebx as u16)?;
                m.c.edi = m.pop(0x2d_7621)?;
                m.c.eax = m.c.esi;
                m.c.esi = m.pop(0x2d_7624)?;
                m.c.ebx = m.pop(0x2d_7625)?;
                m.c.ecx = m.stack(0x2d_7626, 4)?;
                unlink(m, 0x2d_762a)
            } else {
                m.c.edx = m.r32(0x2d_7635, m.c.edi)?;
                m.push(0x2d_7637, m.c.ebx)?;
                m.c.ecx = m.c.edi;
                m.call_slot(0x2d_763a, m.c.edx, 0, 0x2d_763c)
            }
        }
        0x2d_763c => console_created(m),
        _ => unreachable!("Havok console constructor dispatch at {pc:#x}"),
    }
}

fn last_reference(m: &mut M, pc: u32) -> R<bool> {
    let count = m.c.edi.wrapping_add(6);
    m.step_word(pc, count, false)?;
    let left = m.r16(pc + 4, count)?;
    m.cmp16(left, 0);
    Ok(m.zero_flag())
}

fn release_error_writer(m: &mut M) -> Step {
    m.c.edi = m.r32(0x2d_7602, m.c.esi.wrapping_add(0x1c))?;
    if last_reference(m, 0x2d_7605)? {
        m.push(0x2d_7610, m.c.edi)?;
        m.call(0x2d_7611, LAST_REFERENCE, 0x2d_7616)
    } else {
        console_created(m)
    }
}

fn console_created(m: &mut M) -> Step {
    m.c.ecx = m.stack(0x2d_763c, 0x10)?;
    m.c.edi = m.pop(0x2d_7640)?;
    m.c.eax = m.c.esi;
    m.c.esi = m.pop(0x2d_7643)?;
    m.c.ebx = m.pop(0x2d_7644)?;
    unlink(m, 0x2d_7645)
}

fn destroy_console(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2d_76a0 => {
            m.link_unwind(pc, DESTROY_HANDLER)?;
            m.push(0x2d_76b5, m.c.ecx)?;
            m.push(0x2d_76b6, m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.w32(0x2d_76b9, m.sp(4), m.c.esi)?;
            m.c.ecx = m.c.esi.wrapping_add(0x14);
            m.w32(0x2d_76c0, m.sp(0x10), 1)?;
            m.call(0x2d_76c8, DESTROY_OSTREAM, 0x2d_76cd)
        }
        0x2d_76cd => {
            m.c.ecx = m.c.esi.wrapping_add(8);
            m.w8(0x2d_76d0, m.sp(0x10), 0)?;
            m.call(0x2d_76d5, DESTROY_OSTREAM, 0x2d_76da)
        }
        0x2d_76da => {
            m.c.ecx = m.stack(pc, 8)?;
            m.w32(0x2d_76de, m.c.esi, BASE_VTABLE)?;
            m.c.esi = m.pop(0x2d_76e4)?;
            unlink(m, 0x2d_76e5)
        }
        _ => unreachable!("Havok console destructor dispatch at {pc:#x}"),
    }
}

fn unlink(m: &mut M, pc: u32) -> Step {
    m.w32(pc, m.c.fs_base, m.c.ecx)?;
    m.c.esp = m.add(m.c.esp, 0x10);
    m.ret(pc + 10, 0)
}
