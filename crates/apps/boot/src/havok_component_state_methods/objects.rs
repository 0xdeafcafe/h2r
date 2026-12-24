//! The component's bodies: clearing them, the biped's choice of physics, and
//! the deactivation frequency answer.

use super::*;

const HAS_WORLD_PHYSICS: u32 = 0x1d1910;
const DEFAULT_DEACTIVATION: u32 = 0x3144b0;
const FIND_PROPERTY: u32 = 0x3123a0;
const REMOVE_PROPERTY: u32 = 0x312530;

pub(super) fn deactivate_high_frequency(pc: u32, m: &mut M) -> Step {
    match pc {
        0x1d1870 => {
            m.push(m.c.ecx)?;
            m.push(m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.c.eax = m.c.esi;
            m.call(HAS_WORLD_PHYSICS, 0x1d187b)
        }
        0x1d187b => {
            m.test8(m.c.eax);
            if m.zf() {
                m.c.eax = m.s(0x10)?;
                m.push(m.c.eax)?;
                m.c.ecx = m.sp(0x0b);
                m.push(m.c.ecx)?;
                m.c.ecx = m.c.esi;
                return m.call(DEFAULT_DEACTIVATION, 0x1d18a6);
            }
            m.c.eax = m.sp(0x10);
            m.w8(m.sp(0x10), 0)?;
            answer(m)
        }
        _ => answer(m),
    }
}

/// `*[esp+0Ch] = *eax`.
fn answer(m: &mut M) -> Step {
    m.c.edx = low8(m.c.edx, m.r8(m.c.eax)?);
    m.c.eax = m.s(0x0c)?;
    m.w8(m.c.eax, m.c.edx)?;
    m.c.esi = m.pop()?;
    m.c.ecx = m.pop()?;
    m.ret(8)
}

/// Drop a reference to the object at ESI, at `+6`; true when it was the last
/// and EFLAGS hold the word compare.
fn dereference(m: &mut M, compare_register: bool) -> Fault<bool> {
    m.step_word(m.c.esi.wrapping_add(6), false)?;
    let left = m.r16(m.c.esi.wrapping_add(6))?;
    let zero = if compare_register { m.c.ecx } else { 0 };
    m.cmp16(left, zero);
    Ok(m.zf())
}

/// Release every held object: the listeners at `+0x7c`, the bodies at
/// `+0x70`, and the two phantoms.
pub(super) fn clear_rigid_bodies(pc: u32, m: &mut M) -> Step {
    match pc {
        0x1d01c0 => {
            m.c.eax = m.s(4)?;
            m.c.ecx = m.r32(m.c.eax.wrapping_add(0x80))?;
            m.c.esp = m.sub(m.c.esp, 8);
            m.push(m.c.ebx)?;
            m.push(m.c.ebp)?;
            m.push(m.c.esi)?;
            m.c.ebx = m.zero();
            m.test(m.c.ecx);
            m.push(m.c.edi)?;
            if m.not_greater() {
                return bodies(m);
            }
            m.c.ebp = m.zero();
            listeners(m)
        }
        // The reference check's answer.
        0x1d01fa => {
            m.c.esp = m.add(m.c.esp, 4);
            m.test8(m.c.eax);
            if m.zf() {
                m.c.eax = m.r32(m.c.esi)?;
                m.push(1)?;
                m.c.ecx = m.c.esi;
                return m.call_at(m.c.eax, 0x1d0211);
            }
            m.w16(m.c.esi.wrapping_add(6), 1)?;
            listener_released(m)
        }
        0x1d0211 => listener_released(m),
        0x1d027b => remove_property(m, 0x2001, 0x1d028b),
        0x1d028b => second_property(m),
        0x1d02bd => remove_property(m, 0x2002, 0x1d02cd),
        0x1d02cd => release_body(m),
        0x1d0323 => body_released(m),
        0x1d0348 => next_body(m),
        0x1d0390 => {
            m.c.esp = m.add(m.c.esp, 4);
            m.test8(m.c.eax);
            if m.zf() {
                m.c.edx = m.r32(m.c.esi)?;
                m.push(1)?;
                m.c.ecx = m.c.esi;
                return m.call_at(m.c.edx, 0x1d03a7);
            }
            m.w16(m.c.esi.wrapping_add(6), 1)?;
            first_released(m)
        }
        0x1d03a7 => first_released(m),
        0x1d03cd => {
            m.c.esp = m.add(m.c.esp, 4);
            m.test8(m.c.eax);
            if m.zf() {
                m.c.eax = m.r32(m.c.esi)?;
                m.push(1)?;
                m.c.ecx = m.c.esi;
                return m.call_at(m.c.eax, 0x1d03e4);
            }
            m.w16(m.c.esi.wrapping_add(6), 1)?;
            second_released(m)
        }
        _ => second_released(m),
    }
}

fn listeners(m: &mut M) -> Step {
    loop {
        m.c.edi = m.r32(m.c.eax.wrapping_add(0x7c))?;
        m.c.esi = m.r32(m.c.edi.wrapping_add(m.c.ebp).wrapping_add(8))?;
        m.c.edi = m.add(m.c.edi, m.c.ebp);
        if dereference(m, false)? {
            m.push(m.c.esi)?;
            return m.call(RELEASE_REFERENCE, 0x1d01fa);
        }
        if !next_listener(m)? {
            return bodies(m);
        }
    }
}

fn listener_released(m: &mut M) -> Step {
    m.c.eax = m.s(0x1c)?;
    if next_listener(m)? {
        return listeners(m);
    }
    bodies(m)
}

fn next_listener(m: &mut M) -> Fault<bool> {
    m.w32(m.c.edi.wrapping_add(8), 0)?;
    m.c.ecx = m.r32(m.c.eax.wrapping_add(0x80))?;
    m.c.ebx = m.inc(m.c.ebx);
    m.c.ebp = m.add(m.c.ebp, 0x0c);
    m.cmp(m.c.ebx, m.c.ecx);
    Ok(m.less())
}

fn bodies(m: &mut M) -> Step {
    m.c.ecx = m.r32(m.c.eax.wrapping_add(0x74))?;
    m.c.ebx = m.zero();
    m.test(m.c.ecx);
    if m.not_greater() {
        return phantoms(m);
    }
    m.c.ebp = m.zero();
    body(m)
}

/// One body: remove its two properties, then release it.
fn body(m: &mut M) -> Step {
    m.c.edi = m.r32(m.c.eax.wrapping_add(0x70))?;
    m.c.esi = m.r32(m.c.edi.wrapping_add(m.c.ebp).wrapping_add(0x40))?;
    m.c.ecx = m.r32(m.c.esi.wrapping_add(0x34))?;
    m.c.edi = m.add(m.c.edi, m.c.ebp);
    m.c.eax = m.zero();
    if has_property(m, 0x2001)? {
        m.push(0x2001)?;
        m.c.ecx = m.sp(0x14);
        m.push(m.c.ecx)?;
        m.c.ecx = m.c.esi;
        return m.call(FIND_PROPERTY, 0x1d027b);
    }
    // Removal runs whether or not the property is there.
    remove_property(m, 0x2001, 0x1d028b)
}

/// The body's property walk, which reloads the count into EDX.
fn has_property(m: &mut M, key: u32) -> Fault<bool> {
    if !m.positive(m.c.ecx) {
        return Ok(false);
    }
    m.c.ecx = m.r32(m.c.esi.wrapping_add(0x30))?;
    find_property(m, key, ECX, EAX, |m| {
        m.c.edx = m.r32(m.c.esi.wrapping_add(0x34))?;
        Ok(m.c.edx)
    })
}

fn remove_property(m: &mut M, key: u32, resume: u32) -> Step {
    m.c.eax = m.or(m.c.eax, u32::MAX);
    m.push(m.c.eax)?;
    m.push(key)?;
    m.c.ecx = m.c.esi;
    m.call(REMOVE_PROPERTY, resume)
}

fn second_property(m: &mut M) -> Step {
    m.c.ecx = m.r32(m.c.esi.wrapping_add(0x34))?;
    m.c.eax = m.zero();
    if has_property(m, 0x2002)? {
        m.push(0x2002)?;
        m.c.edx = m.sp(0x18);
        m.push(m.c.edx)?;
        m.c.ecx = m.c.esi;
        return m.call(FIND_PROPERTY, 0x1d02bd);
    }
    remove_property(m, 0x2002, 0x1d02cd)
}

/// Drop the body's reference, except for bodies inside the static pool.
fn release_body(m: &mut M) -> Step {
    if !dereference(m, false)? {
        return body_released(m);
    }
    m.cmp(m.c.esi, 0x8006_1000);
    let pooled = if m.less() {
        m.c.eax = 0x8006_1000;
        false
    } else {
        m.c.eax = low8(m.c.eax, m.r8(0x54_76f8)?);
        m.c.ecx = m.r32(0x54_771c)?;
        let moved = m.c.eax & 0xff != 0;
        // `neg dl; sbb edx,edx` selects the pool's offset.
        m.c.edx = if moved { m.c.ecx } else { 0 };
        m.c.edx = m.add(m.c.edx, 0x8006_1000);
        m.cmp(m.c.esi, m.c.edx);
        let pooled = m.not_greater();
        if !pooled {
            m.c.eax = if moved { m.c.ecx } else { 0 };
            m.c.eax = m.add(m.c.eax, 0x8006_1000);
        }
        pooled
    };
    if !pooled {
        m.cmp(m.c.eax, m.c.esi);
        if !m.zf() {
            m.c.eax = m.r32(m.c.esi)?;
            m.push(1)?;
            m.c.ecx = m.c.esi;
            return m.call_at(m.c.eax, 0x1d0323);
        }
    }
    m.w16(m.c.esi.wrapping_add(6), 1)?;
    body_released(m)
}

fn body_released(m: &mut M) -> Step {
    m.w32(m.c.edi.wrapping_add(0x40), 0)?;
    m.c.eax = m.r32(m.c.edi.wrapping_add(0x50))?;
    m.test(m.c.eax);
    if m.sf() {
        return next_body(m);
    }
    m.c.ecx = m.r32(MEMORY)?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.push(0x12)?;
    m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
    m.push(m.c.eax)?;
    m.c.eax = m.r32(m.c.edi.wrapping_add(0x48))?;
    m.push(m.c.eax)?;
    m.call_at(m.c.edx.wrapping_add(0x14), 0x1d0348)
}

fn next_body(m: &mut M) -> Step {
    m.c.ecx = m.s(0x1c)?;
    m.c.eax = m.r32(m.c.ecx.wrapping_add(0x74))?;
    m.c.ebx = m.inc(m.c.ebx);
    m.c.ebp = m.add(m.c.ebp, 0x60);
    m.cmp(m.c.ebx, m.c.eax);
    m.c.eax = m.c.ecx;
    if m.less() {
        return body(m);
    }
    phantoms(m)
}

fn phantoms(m: &mut M) -> Step {
    m.c.esi = m.r32(m.c.eax.wrapping_add(0x98))?;
    m.c.ecx = m.zero();
    m.cmp(m.c.esi, m.c.ecx);
    m.w32(m.c.eax.wrapping_add(4), m.c.ecx)?;
    m.w8(m.c.eax.wrapping_add(0x1c), m.c.ecx)?;
    m.w8(m.c.eax.wrapping_add(0x18), 0xff)?;
    m.w8(m.c.eax.wrapping_add(0x19), 0xff)?;
    m.w32(m.c.eax.wrapping_add(0x74), m.c.ecx)?;
    m.w32(m.c.eax.wrapping_add(0x80), m.c.ecx)?;
    if m.zf() {
        return second_phantom(m);
    }
    if dereference(m, true)? {
        m.push(m.c.esi)?;
        return m.call(RELEASE_REFERENCE, 0x1d0390);
    }
    first_cleared(m)
}

fn first_released(m: &mut M) -> Step {
    m.c.eax = m.s(0x1c)?;
    first_cleared(m)
}

fn first_cleared(m: &mut M) -> Step {
    m.c.ecx = m.zero();
    m.w32(m.c.eax.wrapping_add(0x98), m.c.ecx)?;
    second_phantom(m)
}

fn second_phantom(m: &mut M) -> Step {
    m.c.esi = m.r32(m.c.eax.wrapping_add(0x9c))?;
    m.cmp(m.c.esi, m.c.ecx);
    if m.zf() {
        return cleared(m);
    }
    if dereference(m, true)? {
        m.push(m.c.esi)?;
        return m.call(RELEASE_REFERENCE, 0x1d03cd);
    }
    second_cleared(m)
}

fn second_released(m: &mut M) -> Step {
    m.c.eax = m.s(0x1c)?;
    second_cleared(m)
}

fn second_cleared(m: &mut M) -> Step {
    m.w32(m.c.eax.wrapping_add(0x9c), 0)?;
    cleared(m)
}

fn cleared(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebp = m.pop()?;
    m.c.ebx = m.pop()?;
    m.c.esp = m.add(m.c.esp, 8);
    m.ret(4)
}

/// Build a biped's physics: a full model when it has one and may ragdoll,
/// else the character controller.
pub(super) fn build_biped_component(pc: u32, m: &mut M) -> Step {
    match pc {
        0x1d6b80 => biped(m),
        0x1d6bdd => {
            m.test8(m.c.eax);
            m.w8(m.sp(0x0c), 0)?;
            if m.zf() {
                return choose(m);
            }
            m.w8(m.sp(0x0c), 1)?;
            choose(m)
        }
        0x1d6c32 => {
            m.w8(m.c.edi.wrapping_add(0x1c), m.c.eax)?;
            m.c.eax = m.r32(m.c.edi.wrapping_add(0x74))?;
            m.test(m.c.eax);
            if m.zf() {
                m.push(m.c.edi)?;
                return m.call(0x1d01c0, 0x1d6c42);
            }
            m.c.eax = m.r32(m.c.edi.wrapping_add(4))?;
            m.c.esi = m.pop()?;
            m.c.eax = m.or(m.c.eax, 0x4_0000);
            m.c.ebp = m.pop()?;
            m.w32(m.c.edi.wrapping_add(4), m.c.eax)?;
            m.c.ebx = m.pop()?;
            m.c.esp = m.add(m.c.esp, 0x0c);
            m.ret(0)
        }
        0x1d6c42 => {
            m.c.edx = m.s(0x10)?;
            m.c.eax = m.s(0x0c)?;
            m.push(m.c.edx)?;
            m.push(m.c.eax)?;
            m.push(0x0a)?;
            character(m)
        }
        _ => {
            m.c.esi = m.pop()?;
            m.c.ebp = m.pop()?;
            m.c.ebx = m.pop()?;
            m.c.esp = m.add(m.c.esp, 0x0c);
            m.ret(0)
        }
    }
}

fn biped(m: &mut M) -> Step {
    m.c.esp = m.sub(m.c.esp, 0x0c);
    m.c.eax = m.r32(m.c.edi.wrapping_add(8))?;
    m.c.edx = m.r32(OBJECTS)?;
    m.c.edx = m.r32(m.c.edx.wrapping_add(0x44))?;
    m.push(m.c.ebx)?;
    m.c.ecx = m.c.eax;
    m.c.ecx = m.and(m.c.ecx, 0xffff);
    m.push(m.c.ebp)?;
    m.c.ecx = M::lea_scaled(m.c.ecx, 2);
    m.push(m.c.esi)?;
    m.c.esi = m.r32(
        m.c.edx
            .wrapping_add(m.c.ecx.wrapping_mul(4))
            .wrapping_add(8),
    )?;
    m.c.edx = m.r32(m.c.esi)?;
    m.c.ecx = m.r32(TAGS)?;
    m.c.edx = m.and(m.c.edx, 0xffff);
    m.c.edx = m.shl(m.c.edx, 4);
    m.c.ebp = m.r32(m.c.edx.wrapping_add(m.c.ecx).wrapping_add(8))?;
    m.c.edx = m.r32(m.c.ebp.wrapping_add(0x38))?;
    m.c.edx = m.and(m.c.edx, 0xffff);
    m.c.edx = m.shl(m.c.edx, 4);
    m.c.ecx = m.r32(m.c.edx.wrapping_add(m.c.ecx).wrapping_add(8))?;
    m.c.edx = m.r32(m.c.esi.wrapping_add(0x134))?;
    m.c.edx >>= 0x17;
    m.test8(m.c.edx & 1);
    m.set_s(0x14, m.c.ecx)?;
    if !m.zf() {
        m.w8(m.sp(0x0c), 1)?;
        return choose(m);
    }
    m.call(0xe0dc0, 0x1d6bdd)
}

fn choose(m: &mut M) -> Step {
    m.c.edx = low8(m.c.edx, m.r8(m.c.esi.wrapping_add(0x3dc))?);
    m.c.ebx = m.c.esi.wrapping_add(0x3dc);
    m.cmp8(m.c.edx, 3);
    m.c.eax = low8(m.c.eax, m.zf().into());
    m.test8(m.c.eax);
    m.w8(m.sp(0x10), m.c.eax)?;
    if !m.zf() && may_ragdoll(m)? {
        m.push(1)?;
        m.push(0)?;
        m.push(0)?;
        m.push(m.c.edi)?;
        return m.call(0x1d5940, 0x1d6c32);
    }
    m.c.ecx = m.s(0x10)?;
    m.c.edx = m.s(0x0c)?;
    m.push(m.c.ecx)?;
    m.c.ecx = low8(m.c.ecx, m.r8(m.c.esi.wrapping_add(0x34b))?);
    m.c.eax = m.zero();
    m.cmp8(m.c.ecx, 2);
    m.c.eax = low8(m.c.eax, m.zf().into());
    m.push(m.c.edx)?;
    m.c.eax = m.add(m.c.eax, 0x0a);
    m.push(m.c.eax)?;
    character(m)
}

fn may_ragdoll(m: &mut M) -> Fault<bool> {
    m.c.eax = m.s(0x14)?;
    let model = m.r32(m.c.eax.wrapping_add(0x24))?;
    m.cmp(model, u32::MAX);
    if m.zf() {
        return Ok(false);
    }
    let state = m.r8(m.c.esi.wrapping_add(0x34b))?;
    m.cmp8(state, 1);
    if m.zf() {
        return Ok(true);
    }
    m.c.ecx = m.r32(m.c.ebp.wrapping_add(0x1f0))?;
    m.c.ecx >>= 0x0b;
    m.test8(m.c.ecx & 1);
    Ok(!m.zf())
}

fn character(m: &mut M) -> Step {
    m.push(9)?;
    m.push(m.c.ebx)?;
    m.c.ebp = m.add(m.c.ebp, 0x264);
    m.push(m.c.ebp)?;
    m.push(m.c.edi)?;
    m.call(0x1d6d00, 0x1d6c8e)
}
