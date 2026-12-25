//! Collision processing for the reversed pair: run the agent with the shapes
//! swapped, then turn the new contacts' normals round.

use crate::shape_math::{M, Step};

const SIGNS: u32 = 0x41_24a0;

/// `(a, b, input, result)`, calling `target`. `result` points at an array of
/// 48-byte contacts whose normal is at `+10h`.
pub(super) fn reversed(m: &mut M, pc: u32, entry: u32, target: u32) -> Step {
    if pc == entry {
        m.frame(pc)?;
        m.c.esp = m.sub(m.c.esp, 8);
        m.c.edx = m.arg(entry + 9, 0x10)?;
        m.push(entry + 0xc, m.c.esi)?;
        m.push(entry + 0xd, m.c.edi)?;
        m.c.edi = m.arg(entry + 0xe, 0x14)?;
        m.c.eax = m.r32(entry + 0x11, m.c.edi)?;
        m.c.esi = m.r32(entry + 0x13, m.c.eax.wrapping_add(4))?;
        m.c.eax = m.arg(entry + 0x16, 8)?;
        m.push(entry + 0x19, m.c.edi)?;
        m.push(entry + 0x1a, m.c.edx)?;
        m.c.edx = m.arg(entry + 0x1b, 0xc)?;
        m.push(entry + 0x1e, m.c.eax)?;
        m.push(entry + 0x1f, m.c.edx)?;
        return m.call(entry + 0x20, target, entry + 0x25);
    }
    m.c.eax = m.r32(entry + 0x25, m.c.edi)?;
    let count = m.r32(entry + 0x27, m.c.eax.wrapping_add(4))?;
    m.cmp(m.c.esi, count);
    if m.less() {
        m.c.ecx = m.c.esi.wrapping_mul(3);
        m.c.ecx = m.shl(m.c.ecx, 4);
        // Counted by ESI up to the contact count.
        loop {
            m.c.eax = m.r32(entry + 0x32, m.c.eax)?;
            let normal = m.c.eax.wrapping_add(m.c.ecx).wrapping_add(0x10);
            m.load_ps(entry + 0x34, 1, normal)?;
            m.load_ps(entry + 0x39, 0, SIGNS)?;
            m.c.eax = normal;
            m.set_x(1, m.x(1) ^ m.x(0));
            m.store_ps(entry + 0x47, 1, m.c.eax)?;
            m.c.eax = m.r32(entry + 0x4a, m.c.edi)?;
            m.c.edx = m.r32(entry + 0x4c, m.c.eax.wrapping_add(4))?;
            m.c.esi = m.inc(m.c.esi);
            m.c.ecx = m.add(m.c.ecx, 0x30);
            m.cmp(m.c.esi, m.c.edx);
            if !m.less() {
                break;
            }
        }
    }
    m.c.edi = m.pop(entry + 0x57)?;
    m.c.esi = m.pop(entry + 0x58)?;
    m.leave(entry + 0x59, 0x10)
}
