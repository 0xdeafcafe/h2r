//! The bodies retail stamps out more than once, each generic over its entry
//! and the words that differ between its copies.

use super::cpu::{CURSOR, EAX, EDX, LIMIT, M, Step};

/// The sign bit of each lane.
const NEGATE: u32 = 0x0041_24a0;

/// The exception record's way out: `mov ecx,[esp+slot]; mov fs:[0],ecx`.
fn restore(m: &mut M, slot: u32) -> super::cpu::Fault {
    m.c.ecx = m.s(slot)?;
    m.unlink()
}

/// `getPenetrations` as `getClosestPoints` with a collector that stops at
/// the first hit.
pub(super) fn penetrations_wrapper<const E: u32, const HANDLER: u32, const TARGET: u32>(
    m: &mut M,
    pc: u32,
) -> Step {
    if pc != E {
        restore(m, 0x0c)?;
        m.add_esp(0x18);
        return m.ret(0x10);
    }
    m.seh(HANDLER)?;
    m.sub_esp(0x0c);
    m.c.edx = m.s(0x28)?;
    m.c.eax = m.xor(m.c.eax, m.c.eax);
    m.w8(m.sp(4), m.c.eax as u8)?;
    m.set_s(0, 0x0041_2980)?;
    m.set_s(8, m.c.edx)?;
    m.c.edx = m.s(0x24)?;
    m.set_s(0x14, m.c.eax)?;
    m.c.eax = m.c.esp;
    m.push(m.c.eax)?;
    m.c.eax = m.s(0x20)?;
    m.push(m.c.edx)?;
    m.c.edx = m.s(0x28)?;
    m.push(m.c.eax)?;
    m.push(m.c.edx)?;
    m.call(TARGET, E + 0x49)
}

/// `getClosestPoint` through `getClosestPoints` with a closest-hit collector.
pub(super) fn closest_wrapper<const E: u32, const HANDLER: u32, const TARGET: u32>(
    m: &mut M,
    pc: u32,
) -> Step {
    if pc != E {
        restore(m, 0x0c)?;
        m.add_esp(0x18);
        return m.ret(0x10);
    }
    m.seh(HANDLER)?;
    m.sub_esp(0x0c);
    m.c.eax = m.s(0x28)?;
    m.set_s(4, 0x7f7f_ffff)?;
    m.set_s(0, 0x0041_2970)?;
    m.set_s(8, m.c.eax)?;
    m.c.eax = m.s(0x24)?;
    m.c.edx = m.c.esp;
    m.push(m.c.edx)?;
    m.c.edx = m.s(0x20)?;
    m.push(m.c.eax)?;
    m.c.eax = m.s(0x28)?;
    m.push(m.c.edx)?;
    m.push(m.c.eax)?;
    m.set_s(0x24, 0)?;
    m.call(TARGET, E + 0x4f)
}

/// A process-collision that runs the reversed pair and negates the normals
/// of the contacts it appended.
pub(super) fn negate_contacts<const E: u32, const TARGET: u32>(m: &mut M, pc: u32) -> Step {
    if pc == E {
        m.align_frame()?;
        m.sub_esp(8);
        m.c.edx = m.arg(0x10)?;
        m.push(m.c.esi)?;
        m.push(m.c.edi)?;
        m.c.edi = m.arg(0x14)?;
        m.c.eax = m.r32(m.c.edi)?;
        m.c.esi = m.r32(m.c.eax.wrapping_add(4))?;
        m.c.eax = m.arg(8)?;
        m.push(m.c.edi)?;
        m.push(m.c.edx)?;
        m.c.edx = m.arg(0x0c)?;
        m.push(m.c.eax)?;
        m.push(m.c.edx)?;
        return m.call(TARGET, E + 0x25);
    }
    m.c.eax = m.r32(m.c.edi)?;
    m.cmp(m.c.esi, m.r32(m.c.eax.wrapping_add(4))?);
    if m.less() {
        m.c.ecx = m.c.esi.wrapping_add(m.c.esi.wrapping_mul(2));
        m.c.ecx = m.shl(m.c.ecx, 4);
        loop {
            m.c.eax = m.r32(m.c.eax)?;
            let normal = m.c.eax.wrapping_add(m.c.ecx).wrapping_add(0x10);
            m.at(E + 0x34);
            m.load(1, normal)?;
            m.load(0, NEGATE)?;
            m.c.eax = normal;
            m.xorps(1, 0);
            m.store(normal, 1)?;
            m.c.eax = m.r32(m.c.edi)?;
            m.c.edx = m.r32(m.c.eax.wrapping_add(4))?;
            m.c.esi = m.inc(m.c.esi);
            m.c.ecx = m.add(m.c.ecx, 0x30);
            m.cmp(m.c.esi, m.c.edx);
            if !m.less() {
                break;
            }
        }
    }
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.leave(0x10)
}

/// A three-argument virtual that forwards to the member function.
pub(super) fn forward<const E: u32, const TARGET: u32>(m: &mut M, pc: u32) -> Step {
    if pc != E {
        return m.ret(0x0c);
    }
    m.c.eax = m.s(0x0c)?;
    m.c.edx = m.s(4)?;
    m.push(m.c.eax)?;
    m.c.eax = m.s(0x0c)?;
    m.push(m.c.edx)?;
    m.push(m.c.eax)?;
    m.call(TARGET, E + 0x14)
}

/// `linearCast` for the pair the other way round: the displacement negates
/// and the collectors are wrapped to flip each hit.
pub(super) fn reversed_cast<const E: u32, const HANDLER: u32, const TARGET: u32>(
    m: &mut M,
    pc: u32,
) -> Step {
    if pc != E {
        restore(m, 0xa4)?;
        m.c.esi = m.pop()?;
        return m.leave(0x14);
    }
    m.align_frame()?;
    m.seh(HANDLER)?;
    m.sub_esp(0xa0);
    m.c.eax = m.arg(0x10)?;
    m.at(E + 0x24);
    m.load(0, m.c.eax.wrapping_add(0x10))?;
    m.load(1, NEGATE)?;
    m.push(m.c.esi)?;
    m.c.edx = m.c.eax;
    m.c.esi = m.r32(m.c.edx)?;
    m.set_s(0x10, m.c.esi)?;
    m.c.esi = m.r32(m.c.edx.wrapping_add(4))?;
    m.set_s(0x14, m.c.esi)?;
    m.c.esi = m.r32(m.c.edx.wrapping_add(8))?;
    m.c.edx = m.r32(m.c.edx.wrapping_add(0x0c))?;
    m.set_s(0x1c, m.c.edx)?;
    m.c.edx = m.r32(m.c.eax.wrapping_add(0x20))?;
    m.set_s(0x30, m.c.edx)?;
    m.c.edx = m.r32(m.c.eax.wrapping_add(0x24))?;
    m.c.eax = m.arg(0x14)?;
    m.set_s(0x34, m.c.edx)?;
    m.mov(2, 0);
    m.c.edx = 0x0041_2978;
    m.xorps(2, 1);
    m.set_s(0x18, m.c.esi)?;
    m.store(m.sp(0x20), 2)?;
    m.set_s(0x44, 0x7f7f_ffff)?;
    m.set_s(0x40, m.c.edx)?;
    m.store(m.sp(0x50), 0)?;
    m.set_s(0x60, m.c.eax)?;
    m.c.eax = m.arg(0x18)?;
    m.test(m.c.eax);
    m.set_s(0xac, 0)?;
    if m.zf() {
        m.push(0)?;
    } else {
        m.set_s(0x74, 0x7f7f_ffff)?;
        m.set_s(0x70, m.c.edx)?;
        m.store(m.sp(0x80), 0)?;
        m.set_s(0x90, m.c.eax)?;
        m.c.edx = m.sp(0x70);
        m.w8(m.sp(0xac), 1)?;
        m.push(m.c.edx)?;
    }
    m.c.eax = m.sp(0x44);
    m.push(m.c.eax)?;
    m.c.eax = m.arg(8)?;
    m.c.edx = m.sp(0x18);
    m.push(m.c.edx)?;
    m.c.edx = m.arg(0x0c)?;
    m.push(m.c.eax)?;
    m.push(m.c.edx)?;
    m.call(TARGET, E + 0xd8)
}

/// The bounding-volume agent's closest points (`E` `0x2e6e90`) and
/// penetrations: test the hull, and keep the child agent alive only while it
/// hits. `LOCALS` is retail's frame and `SLOT` the child's virtual.
pub(super) fn bv_query<const E: u32, const LOCALS: u32, const SLOT: u32>(
    m: &mut M,
    pc: u32,
) -> Step {
    // The larger frame's offsets; the smaller one's lie four bytes lower.
    let o = |offset: u32| offset + LOCALS - 0x1c;
    match pc - E {
        0 => {
            m.seh_late(0x0037_43a8)?;
            m.sub_esp(LOCALS);
            m.push(m.c.ebx)?;
            m.push(m.c.ebp)?;
            m.push(m.c.esi)?;
            m.c.esi = m.r32(LIMIT)?;
            m.push(m.c.edi)?;
            m.c.edi = m.c.ecx;
            m.c.ecx = m.r32(CURSOR)?;
            m.cmp(m.c.ecx, m.c.esi);
            m.c.eax = m.c.eax & !0xff | u32::from(m.below());
            m.test8(m.c.eax as u8);
            if !m.zf() {
                m.stamp(m.c.ecx, 0x0041_2a08, m.sp(0x10), EAX)?;
                m.c.ecx = m.add(m.c.ecx, 0x0c);
                m.w32(CURSOR, m.c.ecx)?;
            }
            m.c.eax = m.s(o(0x3c))?;
            m.c.ecx = m.r32(m.c.eax.wrapping_add(8))?;
            m.c.esi = m.r32(m.c.eax)?;
            m.set_s(o(0x28), m.c.eax)?;
            m.set_s(o(0x24), m.c.ecx)?;
            m.c.ecx = m.r32(m.c.esi.wrapping_add(0x0c))?;
            m.c.edx = m.r32(m.c.eax.wrapping_add(4))?;
            m.set_s(o(0x20), m.c.edx)?;
            m.set_s(o(0x1c), m.c.ecx)?;
            m.set_s(o(0x14), 0x0041_29cc)?;
            m.w8(m.sp(o(0x18)), 0)?;
            m.c.ebp = m.s(o(0x44))?;
            m.c.ebx = m.s(o(0x40))?;
            m.c.ecx = m.r32(m.c.edi.wrapping_add(0x0c))?;
            m.c.eax = m.r32(m.c.ecx)?;
            m.c.edx = m.sp(o(0x14));
            m.push(m.c.edx)?;
            m.push(m.c.ebp)?;
            m.push(m.c.ebx)?;
            m.c.edx = m.sp(o(0x28));
            m.push(m.c.edx)?;
            m.set_s(o(0x44), 0)?;
            m.call_at(m.c.eax.wrapping_add(4), E + 0x9f)
        }
        0x9f => {
            m.c.eax = m.c.eax & !0xff | u32::from(m.r8(m.sp(o(0x18)))?);
            m.test8(m.c.eax as u8);
            if m.zf() {
                m.c.ecx = m.r32(m.c.edi.wrapping_add(0x10))?;
                m.test(m.c.ecx);
                if m.zf() {
                    return bv_end::<LOCALS>(m);
                }
                m.c.edx = m.r32(m.c.ecx)?;
                return m.call_at(m.c.edx.wrapping_add(0x14), E + 0x150);
            }
            m.c.ecx = m.r32(CURSOR)?;
            m.cmp(m.c.ecx, m.r32(LIMIT)?);
            if m.below() {
                m.stamp(m.c.ecx, 0x0041_2a00, m.sp(o(0x3c)), EAX)?;
                m.c.ecx = m.add(m.c.ecx, 0x0c);
                m.w32(CURSOR, m.c.ecx)?;
            }
            m.c.edx = m.s(o(0x28))?;
            m.c.eax = m.r32(m.c.edx.wrapping_add(4))?;
            m.c.ecx = m.r32(m.c.esi.wrapping_add(0x10))?;
            m.set_s(o(0x20), m.c.eax)?;
            m.c.eax = m.r32(m.c.edi.wrapping_add(0x10))?;
            m.test(m.c.eax);
            m.set_s(o(0x1c), m.c.ecx)?;
            if !m.zf() {
                return bv_child::<E, LOCALS, SLOT>(m);
            }
            m.c.edx = m.r32(m.c.edi.wrapping_add(8))?;
            m.c.eax = m.r32(m.c.ebp)?;
            m.set_s(o(0x44), m.c.edx)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.set_s(o(0x3c), m.c.eax)?;
            m.call_at(m.c.edx.wrapping_add(0x14), E + 0x101)
        }
        0x101 => {
            m.c.ecx = m.r32(m.c.ebx)?;
            m.c.esi = m.c.eax;
            m.c.eax = m.r32(m.c.ecx)?;
            m.call_at(m.c.eax.wrapping_add(0x14), E + 0x10a)
        }
        0x10a => {
            m.c.edx = m.s(o(0x44))?;
            m.c.ecx = m.s(o(0x3c))?;
            m.push(m.c.edx)?;
            m.c.esi = m.shl(m.c.esi, 5);
            m.c.esi = m.add(m.c.esi, m.c.eax);
            let entry = m.c.ecx.wrapping_add(m.c.esi.wrapping_mul(4));
            m.c.esi = m.r32(entry.wrapping_add(0x18c))?;
            m.push(m.c.ebp)?;
            m.c.eax = m.sp(o(0x24));
            m.push(m.c.ebx)?;
            m.push(m.c.eax)?;
            m.call(m.c.esi, E + 0x128)
        }
        0x128 => {
            m.add_esp(0x10);
            m.w32(m.c.edi.wrapping_add(0x10), m.c.eax)?;
            bv_child::<E, LOCALS, SLOT>(m)
        }
        0x142 => bv_end::<LOCALS>(m),
        _ => {
            m.w32(m.c.edi.wrapping_add(0x10), 0)?;
            bv_end::<LOCALS>(m)
        }
    }
}

fn bv_child<const E: u32, const LOCALS: u32, const SLOT: u32>(m: &mut M) -> Step {
    let o = |offset: u32| offset + LOCALS - 0x1c;
    m.c.eax = m.s(o(0x48))?;
    m.c.ecx = m.r32(m.c.edi.wrapping_add(0x10))?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.push(m.c.eax)?;
    m.push(m.c.ebp)?;
    m.push(m.c.ebx)?;
    m.c.eax = m.sp(o(0x28));
    m.push(m.c.eax)?;
    m.call_at(m.c.edx.wrapping_add(SLOT), E + 0x142)
}

fn bv_end<const LOCALS: u32>(m: &mut M) -> Step {
    let o = |offset: u32| offset + LOCALS - 0x1c;
    m.c.ecx = m.r32(CURSOR)?;
    m.cmp(m.c.ecx, m.r32(LIMIT)?);
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebp = m.pop()?;
    m.c.ebx = m.pop()?;
    if m.below() {
        m.stamp(m.c.ecx, 0x0041_29fc, m.sp(o(0x2c)), EAX)?;
        m.c.ecx = m.add(m.c.ecx, 0x0c);
        m.w32(CURSOR, m.c.ecx)?;
    }
    restore(m, o(0x1c))?;
    m.add_esp(LOCALS + 0x0c);
    m.ret(0x10)
}

/// The multi-sphere agent's closest points (`E` `0x2e7dc0`) and
/// penetrations: one child query per sphere, last first.
pub(super) fn sphere_queries<const E: u32, const SLOT: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.align_frame()?;
            m.seh(0x0037_4456)?;
            m.sub_esp(0x88);
            m.push(m.c.ebx)?;
            m.c.ebx = m.arg(8)?;
            m.c.eax = m.r32(m.c.ebx)?;
            m.set_s(0x14, m.c.eax)?;
            m.c.eax = m.r32(m.c.ebx.wrapping_add(8))?;
            m.at(E + 0x2e);
            m.load(0, m.c.eax)?;
            m.store(m.sp(0x28), 0)?;
            m.load(0, m.c.eax.wrapping_add(0x10))?;
            m.store(m.sp(0x38), 0)?;
            m.load(0, m.c.eax.wrapping_add(0x20))?;
            m.store(m.sp(0x48), 0)?;
            m.load(0, m.c.eax.wrapping_add(0x30))?;
            m.push(m.c.esi)?;
            m.store(m.sp(0x5c), 0)?;
            m.load(0, m.c.eax.wrapping_add(0x40))?;
            m.push(m.c.edi)?;
            m.c.edi = m.c.ecx;
            m.store(m.sp(0x70), 0)?;
            m.load(0, m.c.eax.wrapping_add(0x50))?;
            m.push(0)?;
            m.c.ecx = m.sp(0x10);
            m.store(m.sp(0x84), 0)?;
            m.call(0x002d_ef90, E + 0x75)
        }
        0x75 => {
            m.c.esi = m.r32(m.c.edi.wrapping_add(0x0c))?;
            m.c.edi = m.r32(m.c.edi.wrapping_add(0x10))?;
            m.c.edi = m.dec(m.c.edi);
            m.c.ecx = m.sp(0x30);
            m.set_s(0x9c, 0)?;
            m.set_s(0x2c, m.c.ebx)?;
            m.set_s(0x28, m.c.ecx)?;
            if m.sf() {
                sphere_done(m, E + 0x156)
            } else {
                one_sphere::<E, SLOT>(m)
            }
        }
        0x121 => {
            m.c.esi = m.add(m.c.esi, 8);
            m.c.edi = m.dec(m.c.edi);
            if m.sf() {
                sphere_done(m, E + 0x156)
            } else {
                one_sphere::<E, SLOT>(m)
            }
        }
        _ => sphere_return(m),
    }
}

/// The multi-sphere queries' way out, past the transform they built.
pub(super) fn sphere_return(m: &mut M) -> Step {
    m.c.ecx = m.s(0x94)?;
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.unlink()?;
    m.c.ebx = m.pop()?;
    m.leave(0x10)
}

fn one_sphere<const E: u32, const SLOT: u32>(m: &mut M) -> Step {
    m.c.eax = m.r32(m.c.esi)?;
    m.c.ecx = m.s(0x1c)?;
    m.load(1, m.sp(0x50))?;
    m.load(3, m.sp(0x60))?;
    m.c.eax = m.inc(m.c.eax);
    m.c.eax = m.shl(m.c.eax, 4);
    m.at(E + 0xb4);
    m.load(0, m.c.eax.wrapping_add(m.c.ecx))?;
    m.c.eax = m.add(m.c.eax, m.c.ecx);
    m.c.ecx = m.r32(m.c.ebx.wrapping_add(8))?;
    m.mov(2, 0);
    m.shuf(2, 0, 0);
    m.mulps(E + 0xc4, 1, 2)?;
    m.mov(2, 0);
    m.shuf(2, 0, 0x55);
    m.mulps(E + 0xce, 3, 2)?;
    m.load(2, m.sp(0x70))?;
    m.shuf(0, 0, 0xaa);
    m.mulps(E + 0xda, 2, 0)?;
    m.at(E + 0xdd);
    m.load(0, m.c.ecx.wrapping_add(0x50))?;
    m.c.ecx = m.add(m.c.ecx, 0x50);
    m.addps(E + 0xe4, 1, 3)?;
    m.addps(E + 0xe7, 1, 2)?;
    m.addps(E + 0xea, 0, 1)?;
    m.store(m.sp(0x80), 0)?;
    m.c.edx = m.r32(m.c.eax.wrapping_add(0x0c))?;
    m.c.eax = m.sp(0x0c);
    m.set_s(0x20, m.c.eax)?;
    m.c.eax = m.arg(0x14)?;
    m.push(m.c.eax)?;
    m.c.eax = m.arg(0x10)?;
    m.push(m.c.eax)?;
    m.c.eax = m.arg(0x0c)?;
    m.set_s(0x20, m.c.edx)?;
    m.set_s(0x2c, m.c.edi)?;
    m.c.ecx = m.r32(m.c.esi.wrapping_add(4))?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.push(m.c.eax)?;
    m.c.eax = m.sp(0x2c);
    m.push(m.c.eax)?;
    m.call_at(m.c.edx.wrapping_add(SLOT), E + 0x121)
}

/// Drop the temporary shape, freeing its array if it owns one.
pub(super) fn sphere_done(m: &mut M, resume: u32) -> Step {
    m.set_s(0x0c, 0x0045_2c1c)?;
    m.c.eax = m.s(0x10)?;
    m.test8((m.c.eax >> 8) as u8);
    let owned = m.sf();
    m.set_s(0x9c, 1)?;
    if !owned {
        return sphere_return(m);
    }
    let byte = m.r8(m.sp(0x11))?;
    let byte = m.and(u32::from(byte), 0x7f) as u8;
    m.w8(m.sp(0x11), byte)?;
    m.push(0)?;
    m.c.ecx = m.sp(0x10);
    m.call(0x002d_7240, resume)
}

/// The shape-collection agent's closest points (`E` `0x2ebc80`) and
/// penetrations: one child query per stored agent.
pub(super) fn child_queries<const E: u32, const SLOT: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.align_frame()?;
            m.sub_esp(0x114);
            m.c.edx = m.r32(CURSOR)?;
            m.cmp(m.c.edx, m.r32(LIMIT)?);
            let record = m.below();
            m.push(m.c.ebx)?;
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            if record {
                m.c.esi = m.c.edx;
                m.stamp(m.c.esi, 0x0041_2b4c, m.sp(0x0c), EAX)?;
                m.c.edx = m.c.esi.wrapping_add(0x0c);
                m.w32(CURSOR, m.c.edx)?;
            }
            m.c.eax = m.arg(8)?;
            m.c.ebx = m.r32(m.c.eax)?;
            m.c.esi = m.r32(m.c.ecx.wrapping_add(0x0c))?;
            m.set_s(0x1c, m.c.eax)?;
            m.c.eax = m.r32(m.c.eax.wrapping_add(8))?;
            m.set_s(0x18, m.c.eax)?;
            m.c.eax = m.r32(m.c.ecx.wrapping_add(0x10))?;
            m.c.eax = m.dec(m.c.eax);
            if m.sf() {
                return children_done(m);
            }
            m.c.eax = m.inc(m.c.eax);
            m.set_s(0x0c, m.c.eax)?;
            child_shape::<E>(m)
        }
        0x6f => {
            m.set_s(0x10, m.c.eax)?;
            m.c.eax = m.arg(0x14)?;
            m.push(m.c.eax)?;
            m.c.eax = m.arg(0x10)?;
            m.push(m.c.eax)?;
            m.c.eax = m.arg(0x0c)?;
            m.set_s(0x1c, m.c.edi)?;
            m.c.ecx = m.r32(m.c.esi.wrapping_add(4))?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.push(m.c.eax)?;
            m.c.eax = m.sp(0x1c);
            m.push(m.c.eax)?;
            m.call_at(m.c.edx.wrapping_add(SLOT), E + 0x90)
        }
        _ => {
            m.c.eax = m.s(0x0c)?;
            m.c.esi = m.add(m.c.esi, 8);
            m.c.eax = m.dec(m.c.eax);
            m.set_s(0x0c, m.c.eax)?;
            if m.zf() {
                children_done(m)
            } else {
                child_shape::<E>(m)
            }
        }
    }
}

fn child_shape<const E: u32>(m: &mut M) -> Step {
    m.c.edi = m.r32(m.c.esi)?;
    m.c.edx = m.r32(m.c.ebx)?;
    m.c.eax = m.sp(0x20);
    m.push(m.c.eax)?;
    m.push(m.c.edi)?;
    m.c.ecx = m.c.ebx;
    m.call_at(m.c.edx.wrapping_add(0x34), E + 0x6f)
}

fn children_done(m: &mut M) -> Step {
    m.c.edx = m.r32(CURSOR)?;
    m.cmp(m.c.edx, m.r32(LIMIT)?);
    if m.below() {
        m.c.ecx = m.c.edx;
        m.stamp(m.c.ecx, 0x0041_22b4, m.sp(0x0c), EDX)?;
        m.c.ecx = m.add(m.c.ecx, 0x0c);
        m.w32(CURSOR, m.c.ecx)?;
    }
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(0x10)
}
