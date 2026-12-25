//! Havok's console writer sends a terminated buffer to the debug sink and
//! standard output. It owns a temporary copy when the last byte is nonzero.

use crate::callback_abi::{Site, site};
use crate::shape_math::{M, Step, run};

const MEMORY: u32 = 0x48_0118;
const OUTPUT_DEBUG_STRING: u32 = 0x33_1cf9;
const PRINTF: u32 = 0x32_137e;
const STRING_FORMAT: u32 = 0x45_58ec;
const TEMPORARY: u32 = 0x12;

pub(crate) const CALLEES: [(u32, u32); 2] = [(OUTPUT_DEBUG_STRING, 4), (PRINTF, 0)];
pub(crate) const REFERENCES: [u32; 0] = [];

fn invoke(pc: u32, cpu: &mut runtime::CpuAbi, mem: &mut runtime::Guest) -> guest_callback::Result {
    run(write, pc, cpu, mem)
}

pub(crate) static SITES: [Site; 3] = [
    site(
        0x2d_7c00,
        155,
        0xb7b5_6218_b5a8_1ec8,
        invoke,
        &[
            0x2d_7c20, 0x2d_7c2b, 0x2d_7c48, 0x2d_7c65, 0x2d_7c70, 0x2d_7c8c,
        ],
    ),
    // Discovery also exposes these post-call labels as entries. The write
    // body owns the continuations for all three entry points.
    site(0x2d_7c20, 21, 0x28d4_cc16_0610_d6cc, invoke, &[]),
    site(0x2d_7c65, 48, 0x6992_6d68_b8d2_926e, invoke, &[]),
];

#[cfg(test)]
mod tests;

fn write(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2d_7c00 => {
            m.push(pc, m.c.esi)?;
            m.c.esi = m.stack(0x2d_7c01, 12)?;
            if !m.test(m.c.esi) {
                return written(m, 0x2d_7c97);
            }
            m.push(0x2d_7c0d, m.c.ebp)?;
            m.c.ebp = m.stack(0x2d_7c0e, 12)?;
            let end = m.c.esi.wrapping_add(m.c.ebp).wrapping_sub(1);
            let last = m.r8(0x2d_7c12, end)?;
            m.c.eax = (m.c.eax & !0xff) | u32::from(last);
            if m.test8(last) {
                m.c.ecx = m.r32(0x2d_7c35, MEMORY)?;
                m.c.eax = m.r32(0x2d_7c3b, m.c.ecx)?;
                m.push(0x2d_7c3d, m.c.ebx)?;
                m.push(0x2d_7c3e, m.c.edi)?;
                m.push(0x2d_7c3f, TEMPORARY)?;
                m.c.ebx = m.c.esi.wrapping_add(1);
                m.push(0x2d_7c44, m.c.ebx)?;
                m.call_slot(0x2d_7c45, m.c.eax, 0x10, 0x2d_7c48)
            } else {
                m.push(0x2d_7c1a, m.c.ebp)?;
                m.call(0x2d_7c1b, OUTPUT_DEBUG_STRING, 0x2d_7c20)
            }
        }
        0x2d_7c20 => print(m.c.ebp, m, pc),
        0x2d_7c2b => {
            m.c.esp = m.add(m.c.esp, 8);
            m.c.ebp = m.pop(0x2d_7c2e)?;
            written(m, 0x2d_7c31)
        }
        0x2d_7c48 => {
            m.test(m.c.esi);
            m.c.edi = m.c.eax;
            if !m.less_or_equal() {
                m.c.ebp = m.sub(m.c.ebp, m.c.edi);
                m.c.ecx = m.c.esi;
                while m.c.ecx != 0 {
                    let source = m.c.eax.wrapping_add(m.c.ebp);
                    let byte = m.r8(0x2d_7c52, source)?;
                    m.c.edx = (m.c.edx & !0xff) | u32::from(byte);
                    m.w8(0x2d_7c55, m.c.eax, byte)?;
                    m.c.eax = m.inc(m.c.eax);
                    m.c.ecx = m.dec(m.c.ecx);
                }
            }
            m.push(0x2d_7c5b, m.c.edi)?;
            m.w8(0x2d_7c5c, m.c.edi.wrapping_add(m.c.esi), 0)?;
            m.call(0x2d_7c60, OUTPUT_DEBUG_STRING, 0x2d_7c65)
        }
        0x2d_7c65 => print(m.c.edi, m, pc),
        0x2d_7c70 => {
            m.c.esp = m.add(m.c.esp, 8);
            m.test(m.c.ebx);
            if m.sign_flag() {
                return release_saved(m);
            }
            m.c.ecx = m.r32(0x2d_7c77, MEMORY)?;
            m.c.eax = m.r32(0x2d_7c7d, m.c.ecx)?;
            m.push(0x2d_7c7f, TEMPORARY)?;
            m.c.ebx = m.and(m.c.ebx, 0x7fff_ffff);
            m.push(0x2d_7c87, m.c.ebx)?;
            m.push(0x2d_7c88, m.c.edi)?;
            m.call_slot(0x2d_7c89, m.c.eax, 0x14, 0x2d_7c8c)
        }
        0x2d_7c8c => release_saved(m),
        _ => unreachable!("Havok debug writer at {pc:#x}"),
    }
}

fn print(data: u32, m: &mut M, pc: u32) -> Step {
    m.push(pc, data)?;
    m.push(pc + 1, STRING_FORMAT)?;
    m.call(pc + 6, PRINTF, pc + 11)
}

fn release_saved(m: &mut M) -> Step {
    m.c.edi = m.pop(0x2d_7c8c)?;
    m.c.ebx = m.pop(0x2d_7c8d)?;
    m.c.ebp = m.pop(0x2d_7c8e)?;
    written(m, 0x2d_7c91)
}

fn written(m: &mut M, pop_pc: u32) -> Step {
    m.c.eax = m.c.esi;
    m.c.esi = m.pop(pop_pc)?;
    m.ret(pop_pc + 1, 8)
}
