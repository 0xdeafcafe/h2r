//! Construction, destruction, bounds and the small virtuals.

use super::cpu::{CURSOR, EAX, EDX, LIMIT, M, Step};

/// The bounding-volume agent's destructor: the hull's agent, the child's if
/// it has one, then itself.
pub(super) fn destroy_bv<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.push(m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.c.ecx = m.r32(m.c.esi.wrapping_add(0x0c))?;
            m.c.eax = m.r32(m.c.ecx)?;
            m.call_at(m.c.eax.wrapping_add(0x14), E + 0x0b)
        }
        0x0b => {
            m.c.ecx = m.r32(m.c.esi.wrapping_add(0x10))?;
            m.test(m.c.ecx);
            if !m.zf() {
                m.c.edx = m.r32(m.c.ecx)?;
                return m.call_at(m.c.edx.wrapping_add(0x14), E + 0x17);
            }
            delete_self(m, E + 0x26)
        }
        0x17 => {
            m.w32(m.c.esi.wrapping_add(0x10), 0)?;
            delete_self(m, E + 0x26)
        }
        _ => {
            m.c.esi = m.pop()?;
            m.ret(0)
        }
    }
}

/// `mov eax,[esi]; push 1; mov ecx,esi; call [eax]`.
fn delete_self(m: &mut M, resume: u32) -> Step {
    m.c.eax = m.r32(m.c.esi)?;
    m.push(1)?;
    m.c.ecx = m.c.esi;
    m.call_at(m.c.eax, resume)
}

pub(super) fn construct_bv<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.seh(0x0037_4368)?;
            m.sub_esp(0x14);
            m.push(m.c.ebx)?;
            m.c.ebx = m.s(0x34)?;
            m.push(m.c.ebp)?;
            m.push(m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.push(m.c.edi)?;
            m.set_s(0x10, m.c.esi)?;
            m.w32(m.c.esi.wrapping_add(8), m.c.ebx)?;
            m.c.eax = m.s(0x34)?;
            m.c.ebp = m.s(0x3c)?;
            m.w32(m.c.esi, 0x0041_29dc)?;
            m.c.ecx = m.r32(m.c.eax.wrapping_add(8))?;
            m.c.edx = m.r32(m.c.eax)?;
            m.set_s(0x20, m.c.eax)?;
            m.set_s(0x1c, m.c.ecx)?;
            m.c.ecx = m.r32(m.c.edx.wrapping_add(0x0c))?;
            m.c.eax = m.r32(m.c.eax.wrapping_add(4))?;
            m.c.edx = m.r32(m.c.ebp)?;
            m.set_s(0x18, m.c.eax)?;
            m.set_s(0x14, m.c.ecx)?;
            m.c.eax = m.r32(m.c.ecx)?;
            m.set_s(0x2c, 0)?;
            m.set_s(0x40, m.c.edx)?;
            m.call_at(m.c.eax.wrapping_add(0x14), E + 0x66)
        }
        0x66 => {
            m.c.ecx = m.s(0x38)?;
            m.c.ecx = m.r32(m.c.ecx)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.c.edi = m.c.eax;
            m.call_at(m.c.edx.wrapping_add(0x14), E + 0x73)
        }
        0x73 => {
            m.c.ecx = m.s(0x38)?;
            m.push(m.c.ebx)?;
            m.c.edi = m.shl(m.c.edi, 5);
            m.c.edi = m.add(m.c.edi, m.c.eax);
            m.c.eax = m.s(0x44)?;
            let entry = m.c.eax.wrapping_add(m.c.edi.wrapping_mul(4));
            m.c.edi = m.r32(entry.wrapping_add(0x18c))?;
            m.push(m.c.ebp)?;
            m.push(m.c.ecx)?;
            m.c.edx = m.sp(0x20);
            m.push(m.c.edx)?;
            m.call(m.c.edi, E + 0x91)
        }
        _ => {
            m.c.ecx = m.s(0x34)?;
            m.add_esp(0x10);
            m.w32(m.c.esi.wrapping_add(0x0c), m.c.eax)?;
            m.c.edi = m.pop()?;
            m.w32(m.c.esi.wrapping_add(0x10), 0)?;
            m.c.eax = m.c.esi;
            m.c.esi = m.pop()?;
            m.c.ebp = m.pop()?;
            m.c.ebx = m.pop()?;
            m.unlink()?;
            m.add_esp(0x20);
            m.ret(0x10)
        }
    }
}

/// The bounding-volume agent's static `getPenetrations`: the hull alone.
pub(super) fn hull_penetrations<const E: u32>(m: &mut M, pc: u32) -> Step {
    if pc == E {
        m.c.eax = m.r32(LIMIT)?;
        m.sub_esp(0x14);
        m.push(m.c.esi)?;
        m.c.esi = m.r32(CURSOR)?;
        m.cmp(m.c.esi, m.c.eax);
        if m.below() {
            m.stamp(m.c.esi, 0x0041_2a24, m.sp(4), EAX)?;
            m.c.esi = m.add(m.c.esi, 0x0c);
            m.w32(CURSOR, m.c.esi)?;
        }
        m.c.eax = m.s(0x1c)?;
        m.c.edx = m.r32(m.c.eax.wrapping_add(8))?;
        m.c.ecx = m.r32(m.c.ecx.wrapping_add(0x0c))?;
        m.set_s(0x14, m.c.eax)?;
        m.set_s(0x10, m.c.edx)?;
        m.c.edx = m.r32(m.c.eax)?;
        m.c.eax = m.r32(m.c.eax.wrapping_add(4))?;
        m.c.edx = m.r32(m.c.edx.wrapping_add(0x0c))?;
        m.set_s(0x0c, m.c.eax)?;
        for _ in 0..3 {
            m.c.eax = m.s(0x28)?;
            m.push(m.c.eax)?;
        }
        m.c.eax = m.sp(0x14);
        m.set_s(0x14, m.c.edx)?;
        m.c.edx = m.r32(m.c.ecx)?;
        m.push(m.c.eax)?;
        return m.call_at(m.c.edx.wrapping_add(4), E + 0x6a);
    }
    m.c.ecx = m.r32(CURSOR)?;
    m.cmp(m.c.ecx, m.r32(LIMIT)?);
    m.c.esi = m.pop()?;
    if m.below() {
        m.stamp(m.c.ecx, 0x0041_22b4, m.sp(0x18), EDX)?;
        m.c.ecx = m.add(m.c.ecx, 0x0c);
        m.w32(CURSOR, m.c.ecx)?;
    }
    m.add_esp(0x14);
    m.ret(0x10)
}

/// The bounding-volume agent's `updateShapeCollectionFilter`: both agents.
pub(super) fn update_bv_filter<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.sub_esp(0x10);
            m.c.eax = m.s(0x14)?;
            m.push(m.c.ebx)?;
            m.c.ebx = m.s(0x20)?;
            m.push(m.c.ebp)?;
            m.c.ebp = m.s(0x20)?;
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            m.c.edi = m.r32(m.c.eax)?;
            m.c.esi = m.c.ecx;
            m.c.ecx = m.r32(m.c.eax.wrapping_add(8))?;
            m.set_s(0x18, m.c.ecx)?;
            m.set_s(0x1c, m.c.eax)?;
            m.c.edx = m.r32(m.c.eax.wrapping_add(4))?;
            m.c.ecx = m.r32(m.c.edi.wrapping_add(0x0c))?;
            m.push(m.c.ebx)?;
            m.set_s(0x18, m.c.edx)?;
            m.set_s(0x14, m.c.ecx)?;
            m.c.ecx = m.r32(m.c.esi.wrapping_add(0x0c))?;
            m.c.eax = m.r32(m.c.ecx)?;
            m.push(m.c.ebp)?;
            m.c.edx = m.sp(0x18);
            m.push(m.c.edx)?;
            return m.call_at(m.c.eax.wrapping_add(0x1c), E + 0x3f);
        }
        0x3f => {
            m.c.eax = m.r32(m.c.esi.wrapping_add(0x10))?;
            m.test(m.c.eax);
            if !m.zf() {
                m.c.eax = m.s(0x1c)?;
                m.c.ecx = m.r32(m.c.eax.wrapping_add(4))?;
                m.c.edi = m.r32(m.c.edi.wrapping_add(0x10))?;
                m.push(m.c.ebx)?;
                m.set_s(0x18, m.c.ecx)?;
                m.c.ecx = m.r32(m.c.esi.wrapping_add(0x10))?;
                m.push(m.c.ebp)?;
                m.c.eax = m.sp(0x18);
                m.set_s(0x18, m.c.edi)?;
                m.c.edx = m.r32(m.c.ecx)?;
                m.push(m.c.eax)?;
                return m.call_at(m.c.edx.wrapping_add(0x1c), E + 0x67);
            }
        }
        _ => {}
    }
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebp = m.pop()?;
    m.c.ebx = m.pop()?;
    m.add_esp(0x10);
    m.ret(0x0c)
}

/// Copy a collision input: six vectors.
pub(super) fn copy_input<const E: u32>(m: &mut M, _pc: u32) -> Step {
    m.c.eax = m.c.ecx;
    m.c.ecx = m.s(4)?;
    for at in (0..0x60).step_by(0x10) {
        m.at(E + 0x06);
        m.load(0, m.c.ecx.wrapping_add(at))?;
        m.at(E + 0x09);
        m.store(m.c.eax.wrapping_add(at), 0)?;
    }
    m.ret(4)
}

/// Set the bounding-volume tree agents' welding flag.
pub(super) fn set_tree_flag(m: &mut M, _pc: u32) -> Step {
    m.c.eax = m.c.eax & !0xff | u32::from(m.r8(m.sp(4))?);
    m.w8(0x0046_1f08, m.c.eax as u8)?;
    m.ret(0)
}

/// The tree agent's destructor: each pair's agent, then itself.
pub(super) fn destroy_tree<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.push(m.c.ebx)?;
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            m.c.edi = m.c.ecx;
            m.c.esi = m.r32(m.c.edi.wrapping_add(0x0c))?;
            m.c.eax = m.r32(m.c.edi.wrapping_add(0x10))?;
            m.c.eax = m.c.eax.wrapping_add(m.c.eax.wrapping_mul(2));
            m.c.ecx = m.c.esi;
            m.c.ebx = m.c.ecx.wrapping_add(m.c.eax.wrapping_mul(4));
            m.cmp(m.c.esi, m.c.ebx);
            if !m.zf() {
                return next_pair::<E>(m);
            }
        }
        0x25 => {
            m.c.esi = m.add(m.c.esi, 0x0c);
            m.cmp(m.c.esi, m.c.ebx);
            if !m.zf() {
                return next_pair::<E>(m);
            }
        }
        _ => {
            m.c.edi = m.pop()?;
            m.c.esi = m.pop()?;
            m.c.ebx = m.pop()?;
            return m.ret(0);
        }
    }
    delete_tree::<E>(m)
}

fn next_pair<const E: u32>(m: &mut M) -> Step {
    loop {
        m.c.eax = m.r32(m.c.esi.wrapping_add(8))?;
        m.test(m.c.eax);
        if !m.zf() {
            m.c.ecx = m.c.eax;
            m.c.edx = m.r32(m.c.ecx)?;
            return m.call_at(m.c.edx.wrapping_add(0x14), E + 0x25);
        }
        m.c.esi = m.add(m.c.esi, 0x0c);
        m.cmp(m.c.esi, m.c.ebx);
        if m.zf() {
            return delete_tree::<E>(m);
        }
    }
}

fn delete_tree<const E: u32>(m: &mut M) -> Step {
    m.c.eax = m.r32(m.c.edi)?;
    m.push(1)?;
    m.c.ecx = m.c.edi;
    m.call_at(m.c.eax, E + 0x34)
}

/// The collection agents' destructor: each child's agent, then itself.
pub(super) fn destroy_children<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            m.c.edi = m.c.ecx;
            m.c.eax = m.r32(m.c.edi.wrapping_add(0x10))?;
            m.c.esi = m.xor(m.c.esi, m.c.esi);
            m.test(m.c.eax);
            if !m.less_or_equal() {
                return next_child::<E>(m);
            }
        }
        0x1c => {
            m.c.eax = m.r32(m.c.edi.wrapping_add(0x10))?;
            m.c.esi = m.inc(m.c.esi);
            m.cmp(m.c.esi, m.c.eax);
            if m.less() {
                return next_child::<E>(m);
            }
        }
        _ => {
            m.c.edi = m.pop()?;
            m.c.esi = m.pop()?;
            return m.ret(0);
        }
    }
    m.c.eax = m.r32(m.c.edi)?;
    m.push(1)?;
    m.c.ecx = m.c.edi;
    m.call_at(m.c.eax, E + 0x2c)
}

fn next_child<const E: u32>(m: &mut M) -> Step {
    m.c.eax = m.r32(m.c.edi.wrapping_add(0x0c))?;
    let entry = m.c.eax.wrapping_add(m.c.esi.wrapping_mul(8));
    m.c.ecx = m.r32(entry.wrapping_add(4))?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.call_at(m.c.edx.wrapping_add(0x14), E + 0x1c)
}

/// The tree agent's child factory: the dispatcher's entry for the two
/// shape types.
pub(super) fn create_child<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.push(m.c.ebx)?;
            m.push(m.c.ebp)?;
            m.c.ebp = m.s(0x0c)?;
            m.c.ecx = m.r32(m.c.ebp)?;
            m.c.eax = m.r32(m.c.ecx)?;
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            m.c.edi = m.s(0x1c)?;
            m.c.ebx = m.r32(m.c.edi)?;
            m.call_at(m.c.eax.wrapping_add(0x14), E + 0x16)
        }
        0x16 => {
            m.c.ecx = m.s(0x18)?;
            m.c.ecx = m.r32(m.c.ecx)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.c.esi = m.c.eax;
            m.call_at(m.c.edx.wrapping_add(0x14), E + 0x23)
        }
        0x23 => {
            m.c.ecx = m.s(0x18)?;
            m.c.esi = m.shl(m.c.esi, 5);
            m.c.esi = m.add(m.c.esi, m.c.eax);
            m.c.eax = m.s(0x20)?;
            let entry = m.c.ebx.wrapping_add(m.c.esi.wrapping_mul(4));
            m.c.esi = m.r32(entry.wrapping_add(0x18c))?;
            m.push(m.c.eax)?;
            m.push(m.c.edi)?;
            m.push(m.c.ecx)?;
            m.push(m.c.ebp)?;
            m.call(m.c.esi, E + 0x3d)
        }
        _ => {
            m.add_esp(0x10);
            m.c.edi = m.pop()?;
            m.c.esi = m.pop()?;
            m.c.ebp = m.pop()?;
            m.c.ebx = m.pop()?;
            m.ret(0)
        }
    }
}

/// The box a shape sweeps over a linear cast, in the other body's space.
pub(super) fn cast_aabb<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.align_frame()?;
            m.sub_esp(0x54);
            m.push(m.c.ebx)?;
            m.push(m.c.esi)?;
            m.c.esi = m.arg(8)?;
            m.c.eax = m.r32(m.c.esi.wrapping_add(8))?;
            m.push(m.c.edi)?;
            m.c.edi = m.arg(0x0c)?;
            m.c.ecx = m.r32(m.c.edi.wrapping_add(8))?;
            m.c.eax = m.add(m.c.eax, 0x20);
            m.c.ecx = m.add(m.c.ecx, 0x20);
            m.push(m.c.eax)?;
            m.push(m.c.ecx)?;
            m.c.ecx = m.sp(0x28);
            m.call(0x002d_a4d0, E + 0x29)
        }
        0x29 => {
            m.c.ecx = m.r32(m.c.esi)?;
            m.c.esi = m.arg(0x14)?;
            m.c.ebx = m.arg(0x10)?;
            m.c.eax = m.r32(m.c.ebx.wrapping_add(8))?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.push(m.c.esi)?;
            m.push(m.c.eax)?;
            m.c.eax = m.sp(0x28);
            m.push(m.c.eax)?;
            m.call_at(m.c.edx.wrapping_add(0x18), E + 0x40)
        }
        0x40 => {
            m.c.ecx = m.r32(m.c.edi.wrapping_add(8))?;
            m.c.ebx = m.add(m.c.ebx, 0x10);
            m.c.ecx = m.add(m.c.ecx, 0x20);
            m.push(m.c.ebx)?;
            m.push(m.c.ecx)?;
            m.c.ecx = m.sp(0x18);
            m.call(0x002d_a730, E + 0x54)
        }
        _ => {
            m.load(1, m.sp(0x10))?;
            m.at(E + 0x59);
            m.load(3, m.c.esi)?;
            m.zero(0);
            m.mov(2, 0);
            m.minps(E + 0x62, 2, 1)?;
            m.addps(E + 0x65, 3, 2)?;
            m.store(m.c.esi, 3)?;
            m.maxps(E + 0x6b, 0, 1)?;
            m.load(1, m.c.esi.wrapping_add(0x10))?;
            m.c.edi = m.pop()?;
            m.addps(E + 0x73, 1, 0)?;
            m.store(m.c.esi.wrapping_add(0x10), 1)?;
            m.c.esi = m.pop()?;
            m.c.ebx = m.pop()?;
            m.leave(0)
        }
    }
}

/// The box one body's shape covers in the other's space.
pub(super) fn static_aabb<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.align_frame()?;
            m.sub_esp(0x4c);
            m.c.ecx = m.arg(0x0c)?;
            m.c.edx = m.r32(m.c.ecx.wrapping_add(8))?;
            m.push(m.c.esi)?;
            m.c.esi = m.arg(8)?;
            m.c.eax = m.r32(m.c.esi.wrapping_add(8))?;
            m.c.eax = m.add(m.c.eax, 0x20);
            m.push(m.c.eax)?;
            m.c.edx = m.add(m.c.edx, 0x20);
            m.push(m.c.edx)?;
            m.c.ecx = m.sp(0x18);
            m.call(0x002d_a4d0, E + 0x27)
        }
        0x27 => {
            m.c.edx = m.arg(0x14)?;
            m.c.ecx = m.r32(m.c.esi)?;
            m.c.eax = m.r32(m.c.ecx)?;
            m.push(m.c.edx)?;
            m.c.edx = m.arg(0x10)?;
            m.c.edx = m.r32(m.c.edx.wrapping_add(8))?;
            m.push(m.c.edx)?;
            m.c.edx = m.sp(0x18);
            m.push(m.c.edx)?;
            m.call_at(m.c.eax.wrapping_add(0x18), E + 0x3e)
        }
        _ => {
            m.c.esi = m.pop()?;
            m.leave(0)
        }
    }
}

/// Quicksort of 32-bit keys, `(keys, low, high, context)`: one side recurses
/// through the guest, the other loops.
pub(super) fn sort_keys<const E: u32>(m: &mut M, pc: u32) -> Step {
    if pc == E {
        m.align_frame()?;
        m.push(m.c.ecx)?;
        m.c.edx = m.arg(0x0c)?;
        m.push(m.c.ebx)?;
        m.c.ebx = m.arg(0x10)?;
        m.push(m.c.esi)?;
        m.c.esi = m.arg(8)?;
        m.push(m.c.edi)?;
    } else {
        m.add_esp(0x10);
        if !sort_tail(m)? {
            return sort_end(m);
        }
    }
    loop {
        m.c.ecx = m.c.edx.wrapping_add(m.c.ebx);
        m.c.ecx = m.sar(m.c.ecx, 1);
        m.c.ecx = m.r32(key(m.c.esi, m.c.ecx))?;
        m.c.eax = m.c.ebx;
        m.c.edi = m.c.edx;
        loop {
            m.cmp(m.r32(key(m.c.esi, m.c.edi))?, m.c.ecx);
            while m.below() {
                m.c.edi = m.inc(m.c.edi);
                m.cmp(m.r32(key(m.c.esi, m.c.edi))?, m.c.ecx);
            }
            m.cmp(m.c.ecx, m.r32(key(m.c.esi, m.c.eax))?);
            while m.below() {
                m.c.eax = m.dec(m.c.eax);
                m.cmp(m.c.ecx, m.r32(key(m.c.esi, m.c.eax))?);
            }
            m.cmp(m.c.eax, m.c.edi);
            if m.less() {
                break;
            }
            if !m.zf() {
                m.c.ebx = m.r32(key(m.c.esi, m.c.edi))?;
                m.c.edx = m.r32(key(m.c.esi, m.c.eax))?;
                m.w32(key(m.c.esi, m.c.eax), m.c.ebx)?;
                m.c.ebx = m.arg(0x10)?;
                m.w32(key(m.c.esi, m.c.edi), m.c.edx)?;
                m.c.edx = m.arg(0x0c)?;
            }
            m.c.eax = m.dec(m.c.eax);
            m.c.edi = m.inc(m.c.edi);
            m.cmp(m.c.edi, m.c.eax);
            if !m.less_or_equal() {
                break;
            }
        }
        m.cmp(m.c.edx, m.c.eax);
        if m.less() {
            m.c.ecx = m.arg(0x14)?;
            m.push(m.c.ecx)?;
            m.push(m.c.eax)?;
            m.push(m.c.edx)?;
            m.push(m.c.esi)?;
            return m.call(E, E + 0x64);
        }
        if !sort_tail(m)? {
            return sort_end(m);
        }
    }
}

fn key(keys: u32, index: u32) -> u32 {
    keys.wrapping_add(index.wrapping_mul(4))
}

/// Whether a right side remains, which becomes the whole range.
fn sort_tail(m: &mut M) -> super::cpu::Fault<bool> {
    m.cmp(m.c.edi, m.c.ebx);
    if !m.less() {
        return Ok(false);
    }
    m.c.edx = m.c.edi;
    m.w32(m.bp(0x0c), m.c.edx)?;
    Ok(true)
}

fn sort_end(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(0)
}

/// An array of 12-byte pairs on the thread's LIFO allocator, `(size)`.
pub(super) fn construct_pairs<const E: u32>(m: &mut M, pc: u32) -> Step {
    if pc == E {
        m.seh(0x0037_4568)?;
        m.push(m.c.ecx)?;
        m.push(m.c.esi)?;
        m.c.esi = m.c.ecx;
        m.c.eax = m.xor(m.c.eax, m.c.eax);
        m.push(m.c.edi)?;
        m.set_s(8, m.c.esi)?;
        m.w32(m.c.esi, m.c.eax)?;
        m.w32(m.c.esi.wrapping_add(4), m.c.eax)?;
        m.w32(m.c.esi.wrapping_add(8), 0x8000_0000)?;
        m.c.edi = m.s(0x1c)?;
        m.c.ecx = m.r32(0x0048_0118)?;
        m.c.edx = m.r32(m.c.ecx.wrapping_add(0x0c))?;
        m.set_s(0x14, m.c.eax)?;
        m.c.eax = m.c.edi.wrapping_add(m.c.edi.wrapping_mul(2));
        m.c.eax = m.c.eax.wrapping_mul(4).wrapping_add(0x0f);
        m.c.eax = m.and(m.c.eax, 0xffff_fff0);
        m.cmp(m.c.eax, m.c.edx);
        if !m.less_or_equal() {
            m.c.edx = m.r32(m.c.ecx)?;
            m.push(m.c.eax)?;
            return m.call_at(m.c.edx.wrapping_add(0x24), E + 0x54);
        }
        m.push(m.c.ebx)?;
        m.c.ebx = m.r32(m.c.ecx.wrapping_add(8))?;
        m.push(m.c.ebp)?;
        m.c.ebp = m.c.ebx.wrapping_add(m.c.eax);
        m.w32(m.c.ecx.wrapping_add(8), m.c.ebp)?;
        m.c.edx = m.sub(m.c.edx, m.c.eax);
        m.c.ebp = m.pop()?;
        m.c.eax = m.c.ebx;
        m.w32(m.c.ecx.wrapping_add(0x0c), m.c.edx)?;
        m.c.ebx = m.pop()?;
    }
    m.c.ecx = m.c.edi;
    m.c.ecx = m.or(m.c.ecx, 0x8000_0000);
    m.w32(m.c.esi.wrapping_add(8), m.c.ecx)?;
    m.c.ecx = m.s(0x0c)?;
    m.w32(m.c.esi.wrapping_add(0x10), m.c.edi)?;
    m.w32(m.c.esi, m.c.eax)?;
    m.w32(m.c.esi.wrapping_add(0x0c), m.c.eax)?;
    m.c.edi = m.pop()?;
    m.c.eax = m.c.esi;
    m.c.esi = m.pop()?;
    m.unlink()?;
    m.add_esp(0x10);
    m.ret(4)
}

/// The tree agent's base state, `(motion)`: an empty pair array and a box no
/// query overlaps.
pub(super) fn construct_tree<const E: u32>(m: &mut M, _pc: u32) -> Step {
    m.align_frame()?;
    m.sub_esp(0x10);
    m.c.eax = m.c.ecx;
    m.c.ecx = m.arg(8)?;
    m.w32(m.c.eax.wrapping_add(8), m.c.ecx)?;
    m.w32(m.c.eax, 0x0041_2a98)?;
    m.c.ecx = m.xor(m.c.ecx, m.c.ecx);
    m.set_s(0x0c, 0x7f7f_ffff)?;
    m.load_ss(0, m.sp(0x0c))?;
    m.w32(m.c.eax.wrapping_add(0x0c), m.c.ecx)?;
    m.w32(m.c.eax.wrapping_add(0x10), m.c.ecx)?;
    m.w32(m.c.eax.wrapping_add(0x14), 0x8000_0000)?;
    m.shuf(0, 0, 0);
    m.at(E + 0x38);
    m.store(m.c.eax.wrapping_add(0x30), 0)?;
    m.store(m.c.eax.wrapping_add(0x20), 0)?;
    m.leave(4)
}
