//! Havok's allocator singleton, expandable stack area and sized deletes.

use crate::callback_abi::{Site, site};
use crate::shape_math::{M, Step, run};

#[cfg(test)]
mod tests;

const MEMORY: u32 = 0x48_0118;
const STACK_CLASS: u32 = 0x12;

pub(crate) const CALLEES: [(u32, u32); 0] = [];
pub(crate) const REFERENCES: [u32; 0] = [];

#[rustfmt::skip]
pub(crate) static SITES: [Site; 6] = [
    site(0x2d_6fc0, 17, 0x2581_b09a_c460_f56d, |pc, c, g| run(set_stack_area, pc, c, g), &[]),
    site(0x2d_6fe0, 63, 0xcc15_7090_2b05_7e7c, |pc, c, g| run(replace_instance, pc, c, g), &[0x2d_6fff]),
    site(0x2d_7020, 101, 0xe84d_c6c7_1d77_9a09, |pc, c, g| run(stack_overflow, pc, c, g), &[0x2d_7048]),
    site(0x2d_7090, 66, 0xc656_38d1_2331_48f7, |pc, c, g| run(stack_underflow, pc, c, g), &[0x2d_70cd]),
    site(0x2d_7100, 26, 0xfefd_4590_11bf_f24a, |pc, c, g| run(delete_singleton, pc, c, g), &[0x2d_7118]),
    site(0x2d_7860, 26, 0x0b0b_a10c_9468_904c, |pc, c, g| run(delete_stream, pc, c, g), &[0x2d_7878]),
];

fn set_stack_area(m: &mut M, pc: u32) -> Step {
    m.c.eax = m.stack(pc, 4)?;
    m.c.edx = m.stack(0x2d_6fc4, 8)?;
    m.w32(0x2d_6fc8, m.c.ecx.wrapping_add(8), m.c.eax)?;
    m.w32(0x2d_6fcb, m.c.ecx.wrapping_add(0xc), m.c.edx)?;
    m.ret(0x2d_6fce, 8)
}

/// Install the new allocator after releasing the prior instance's reference.
fn replace_instance(m: &mut M, pc: u32) -> Step {
    if pc == 0x2d_6fff {
        m.c.ecx = m.stack(pc, 4)?;
        m.w32(0x2d_7003, MEMORY, m.c.ecx)?;
        return m.ret(0x2d_7009, 0);
    }
    m.c.eax = m.r32(pc, MEMORY)?;
    if !m.test(m.c.eax) {
        m.c.edx = m.stack(0x2d_700a, 4)?;
        m.w32(0x2d_700e, MEMORY, m.c.edx)?;
        return m.ret(0x2d_7014, 0);
    }

    m.c.edx = m.r32(0x2d_6fe9, m.c.eax.wrapping_add(4))?;
    m.c.ecx = m.c.eax;
    m.c.eax = m.add(m.c.eax, 4);
    m.c.edx = m.dec(m.c.edx);
    let shared = m.test(m.c.edx);
    m.w32(0x2d_6ff4, m.c.eax, m.c.edx)?;
    if shared {
        m.c.eax = m.stack(0x2d_7015, 4)?;
        m.w32(0x2d_7019, MEMORY, m.c.eax)?;
        return m.ret(0x2d_701e, 0);
    }
    m.c.eax = m.r32(0x2d_6ff8, m.c.ecx)?;
    m.push(0x2d_6ffa, 1)?;
    m.call_slot(0x2d_6ffc, m.c.eax, 0x20, 0x2d_6fff)
}

/// Save the four stack fields in the allocation header, then use its body
/// as the new stack area.
fn stack_overflow(m: &mut M, pc: u32) -> Step {
    if pc == 0x2d_7020 {
        m.push(pc, m.c.ebx)?;
        m.push(0x2d_7021, m.c.ebp)?;
        m.push(0x2d_7022, m.c.esi)?;
        m.c.esi = m.stack(0x2d_7023, 0x10)?;
        m.cmp(m.c.esi, 0x1000);
        m.push(0x2d_702d, m.c.edi)?;
        m.c.edi = m.c.ecx;
        m.c.esi = (m.c.esi as i32).max(0x1000) as u32;
        m.c.ecx = m.r32(0x2d_7037, MEMORY)?;
        m.c.eax = m.r32(0x2d_703d, m.c.ecx)?;
        m.push(0x2d_703f, STACK_CLASS)?;
        m.c.edx = m.c.esi.wrapping_add(0x10);
        m.push(0x2d_7044, m.c.edx)?;
        return m.call_slot(0x2d_7045, m.c.eax, 0x10, 0x2d_7048);
    }

    m.c.edx = m.c.edi.wrapping_add(8);
    m.c.ecx = m.c.edx;
    m.c.ebp = m.r32(0x2d_704d, m.c.ecx)?;
    m.c.ebx = m.c.eax;
    m.w32(0x2d_7051, m.c.ebx, m.c.ebp)?;
    for (offset, read, write) in [(4, 0x2d_7053, 0x2d_7056), (8, 0x2d_7059, 0x2d_705c)] {
        m.c.ebp = m.r32(read, m.c.ecx.wrapping_add(offset))?;
        m.w32(write, m.c.ebx.wrapping_add(offset), m.c.ebp)?;
    }
    m.c.ecx = m.r32(0x2d_705f, m.c.ecx.wrapping_add(0xc))?;
    m.w32(0x2d_7062, m.c.ebx.wrapping_add(0xc), m.c.ecx)?;
    m.c.ebx = m.stack(0x2d_7065, 0x14)?;
    m.c.ecx = m.c.eax.wrapping_add(0x10);
    m.c.esi = m.sub(m.c.esi, m.c.ebx);
    m.w32(0x2d_706e, m.c.edi.wrapping_add(0xc), m.c.esi)?;
    m.w32(0x2d_7071, m.c.edi.wrapping_add(0x10), m.c.eax)?;
    m.w32(0x2d_7074, m.c.edi.wrapping_add(0x14), m.c.ecx)?;
    m.c.edi = m.pop(0x2d_7077)?;
    m.c.ebp = m.c.ecx.wrapping_add(m.c.ebx);
    m.c.esi = m.pop(0x2d_707b)?;
    m.w32(0x2d_707c, m.c.edx, m.c.ebp)?;
    m.c.ebp = m.pop(0x2d_707e)?;
    m.c.eax = m.c.ecx;
    m.c.ebx = m.pop(0x2d_7081)?;
    m.ret(0x2d_7082, 4)
}

/// Restore the previous stack fields from the header and release the block.
fn stack_underflow(m: &mut M, pc: u32) -> Step {
    if pc == 0x2d_70cd {
        m.c.edi = m.pop(pc)?;
        m.c.esi = m.pop(0x2d_70ce)?;
        return m.ret(0x2d_70cf, 8);
    }

    m.c.eax = m.r32(pc, m.c.ecx.wrapping_add(0x14))?;
    m.c.edx = m.r32(0x2d_7093, m.c.ecx.wrapping_add(0xc))?;
    m.push(0x2d_7096, m.c.esi)?;
    m.c.esi = m.stack(0x2d_7097, 0xc)?;
    m.c.edx = m.c.edx.wrapping_add(m.c.esi).wrapping_add(0x10);
    m.push(0x2d_709f, m.c.edi)?;
    m.c.eax = m.sub(m.c.eax, 0x10);
    m.c.ecx = m.add(m.c.ecx, 8);
    m.c.esi = m.c.eax;
    for (offset, read, write) in [
        (0, 0x2d_70a8, 0x2d_70aa),
        (4, 0x2d_70ac, 0x2d_70af),
        (8, 0x2d_70b2, 0x2d_70b5),
    ] {
        m.c.edi = m.r32(read, m.c.esi.wrapping_add(offset))?;
        m.w32(write, m.c.ecx.wrapping_add(offset), m.c.edi)?;
    }
    m.c.esi = m.r32(0x2d_70b8, m.c.esi.wrapping_add(0xc))?;
    m.push(0x2d_70bb, STACK_CLASS)?;
    m.w32(0x2d_70bd, m.c.ecx.wrapping_add(0xc), m.c.esi)?;
    m.c.ecx = m.r32(0x2d_70c0, MEMORY)?;
    m.c.esi = m.r32(0x2d_70c6, m.c.ecx)?;
    m.push(0x2d_70c8, m.c.edx)?;
    m.push(0x2d_70c9, m.c.eax)?;
    m.call_slot(0x2d_70ca, m.c.esi, 0x14, 0x2d_70cd)
}

fn delete_singleton(m: &mut M, pc: u32) -> Step {
    delete_sized(m, pc, 0x2d_7100, 0x13)
}

fn delete_stream(m: &mut M, pc: u32) -> Step {
    delete_sized(m, pc, 0x2d_7860, 0x15)
}

/// Both families pass the object's recorded size to the allocator.
fn delete_sized(m: &mut M, pc: u32, entry: u32, class: u32) -> Step {
    if pc != entry {
        m.c.esi = m.pop(pc)?;
        return m.ret(pc + 1, 0);
    }
    m.c.eax = m.stack(pc, 4)?;
    m.c.ecx = m.r32(entry + 4, MEMORY)?;
    m.c.edx = m.r32(entry + 0xa, m.c.ecx)?;
    m.push(entry + 0xc, m.c.esi)?;
    m.c.esi = m.r16(entry + 0xd, m.c.eax.wrapping_add(4))?.into();
    m.push(entry + 0x11, class)?;
    m.push(entry + 0x13, m.c.esi)?;
    m.push(entry + 0x14, m.c.eax)?;
    m.call_slot(entry + 0x15, m.c.edx, 0x14, entry + 0x18)
}
