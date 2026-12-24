//! The bodies retail stamps out more than once across the agents, each
//! generic over its entry and the words that differ between its copies.

use super::cpu::{Fault, M, Step};

/// The sign bit of each lane.
pub(super) const NEGATE: u32 = 0x0041_24a0;
/// The memory pool the agents allocate from and free to.
pub(super) const POOL: u32 = 0x0048_0118;

/// The collectors' vtables: stop at the first hit, keep the closest, and
/// flip each cast hit.
pub(super) const ANY_HIT: u32 = 0x0041_2980;
pub(super) const CLOSEST_HIT: u32 = 0x0041_2970;
pub(super) const FLIP_HIT: u32 = 0x0041_2978;

/// The exception record's way out: `mov ecx,[esp+slot]; mov fs:[0],ecx`.
pub(super) fn restore(m: &mut M, slot: u32) -> Fault {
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
    m.set_s(0, ANY_HIT)?;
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
    m.set_s(0, CLOSEST_HIT)?;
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

/// The static `getPenetrations`: the same collector over a cdecl query.
pub(super) fn static_penetrations<const E: u32, const HANDLER: u32, const TARGET: u32>(
    m: &mut M,
    pc: u32,
) -> Step {
    if pc != E {
        restore(m, 0x1c)?;
        m.add_esp(0x28);
        return m.ret(0);
    }
    m.seh(HANDLER)?;
    m.sub_esp(0x0c);
    m.c.ecx = m.s(0x28)?;
    m.c.eax = m.xor(m.c.eax, m.c.eax);
    m.w8(m.sp(4), m.c.eax as u8)?;
    m.set_s(0, ANY_HIT)?;
    m.set_s(8, m.c.ecx)?;
    m.c.ecx = m.s(0x1c)?;
    m.c.edx = m.c.esp;
    m.push(m.c.edx)?;
    m.c.edx = m.s(0x24)?;
    m.set_s(0x18, m.c.eax)?;
    m.c.eax = m.s(0x28)?;
    m.push(m.c.eax)?;
    m.push(m.c.ecx)?;
    m.push(m.c.edx)?;
    m.call(TARGET, E + 0x49)
}

/// The static `getClosestPoint` over a cdecl query.
pub(super) fn static_closest<const E: u32, const HANDLER: u32, const TARGET: u32>(
    m: &mut M,
    pc: u32,
) -> Step {
    if pc != E {
        restore(m, 0x1c)?;
        m.add_esp(0x28);
        return m.ret(0);
    }
    m.seh(HANDLER)?;
    m.sub_esp(0x0c);
    m.c.eax = m.s(0x28)?;
    m.set_s(4, 0x7f7f_ffff)?;
    m.set_s(0, CLOSEST_HIT)?;
    m.set_s(8, m.c.eax)?;
    m.c.edx = m.s(0x24)?;
    m.c.eax = m.s(0x1c)?;
    m.c.ecx = m.c.esp;
    m.push(m.c.ecx)?;
    m.c.ecx = m.s(0x24)?;
    m.push(m.c.edx)?;
    m.push(m.c.eax)?;
    m.push(m.c.ecx)?;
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
            if !next_contact(m, normal)? {
                break;
            }
        }
    }
    negated(m)
}

/// Store the flipped normal in `xmm1 ^ xmm0` and advance to the next contact.
pub(super) fn next_contact(m: &mut M, normal: u32) -> Fault<bool> {
    m.xorps(1, 0);
    m.store(normal, 1)?;
    m.c.eax = m.r32(m.c.edi)?;
    m.c.edx = m.r32(m.c.eax.wrapping_add(4))?;
    m.c.esi = m.inc(m.c.esi);
    m.c.ecx = m.add(m.c.ecx, 0x30);
    m.cmp(m.c.esi, m.c.edx);
    Ok(m.less())
}

/// The way out of the contact-negating bodies.
pub(super) fn negated(m: &mut M) -> Step {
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
    m.c.edx = FLIP_HIT;
    m.xorps(2, 1);
    m.set_s(0x18, m.c.esi)?;
    m.at(E + 0x69);
    m.store(m.sp(0x20), 2)?;
    m.set_s(0x44, 0x7f7f_ffff)?;
    m.set_s(0x40, m.c.edx)?;
    m.at(E + 0x7a);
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
        m.at(E + 0xa1);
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

/// The static reversed `linearCast`, over a cdecl cast.
pub(super) fn static_reversed_cast<const E: u32, const HANDLER: u32, const TARGET: u32>(
    m: &mut M,
    pc: u32,
) -> Step {
    if pc != E {
        m.c.ecx = m.s(0xa8)?;
        m.add_esp(0x14);
        m.unlink()?;
        return m.leave(0);
    }
    m.align_frame()?;
    m.seh(HANDLER)?;
    m.sub_esp(0x94);
    m.c.eax = m.arg(0x10)?;
    m.at(E + 0x24);
    m.load(0, m.c.eax.wrapping_add(0x10))?;
    m.load(1, NEGATE)?;
    m.c.ecx = m.c.eax;
    m.c.edx = m.r32(m.c.ecx)?;
    m.set_s(0, m.c.edx)?;
    m.c.edx = m.r32(m.c.ecx.wrapping_add(4))?;
    m.set_s(4, m.c.edx)?;
    m.c.edx = m.r32(m.c.ecx.wrapping_add(8))?;
    m.c.ecx = m.r32(m.c.ecx.wrapping_add(0x0c))?;
    m.set_s(8, m.c.edx)?;
    m.c.edx = m.r32(m.c.eax.wrapping_add(0x20))?;
    m.set_s(0x0c, m.c.ecx)?;
    m.c.ecx = m.r32(m.c.eax.wrapping_add(0x24))?;
    m.set_s(0x20, m.c.edx)?;
    m.c.edx = m.arg(0x14)?;
    m.set_s(0x24, m.c.ecx)?;
    m.mov(2, 0);
    m.c.ecx = FLIP_HIT;
    m.xorps(2, 1);
    m.at(E + 0x67);
    m.store(m.sp(0x10), 2)?;
    m.set_s(0x34, 0x7f7f_ffff)?;
    m.set_s(0x30, m.c.ecx)?;
    m.at(E + 0x78);
    m.store(m.sp(0x40), 0)?;
    m.set_s(0x50, m.c.edx)?;
    m.c.eax = m.arg(0x18)?;
    m.test(m.c.eax);
    m.set_s(0x9c, 0)?;
    if m.zf() {
        m.c.ecx = m.arg(8)?;
        m.push(0)?;
        m.c.edx = m.sp(0x34);
        m.push(m.c.edx)?;
        m.c.edx = m.arg(0x0c)?;
        m.c.eax = m.sp(8);
        m.push(m.c.eax)?;
        m.push(m.c.ecx)?;
        m.push(m.c.edx)?;
    } else {
        m.set_s(0x64, 0x7f7f_ffff)?;
        m.set_s(0x60, m.c.ecx)?;
        m.at(E + 0x9f);
        m.store(m.sp(0x70), 0)?;
        m.set_s(0x80, m.c.eax)?;
        m.c.eax = m.sp(0x60);
        m.push(m.c.eax)?;
        m.c.eax = m.arg(8)?;
        m.c.ecx = m.sp(0x34);
        m.push(m.c.ecx)?;
        m.c.ecx = m.arg(0x0c)?;
        m.c.edx = m.sp(8);
        m.push(m.c.edx)?;
        m.push(m.c.eax)?;
        m.w8(m.sp(0xac), 1)?;
        m.push(m.c.ecx)?;
    }
    m.call(TARGET, E + 0xe5)
}

/// Pick the static query of the pair's two shape types out of the
/// dispatcher's `TABLE` and run it. `CAST` also passes the cdecl arguments'
/// fifth word, the start collector.
pub(super) fn by_type<const E: u32, const TABLE: u32, const CAST: bool>(
    m: &mut M,
    pc: u32,
) -> Step {
    match pc - E {
        0 => {
            m.sub_esp(0x10);
            m.c.eax = m.s(0x14)?;
            m.c.ecx = m.r32(m.c.eax.wrapping_add(8))?;
            m.c.edx = m.r32(m.c.eax)?;
            m.push(m.c.ebx)?;
            m.push(m.c.esi)?;
            m.set_s(0x10, m.c.ecx)?;
            m.set_s(0x14, m.c.eax)?;
            m.c.esi = m.r32(m.c.edx.wrapping_add(0x0c))?;
            m.c.eax = m.r32(m.c.eax.wrapping_add(4))?;
            m.push(m.c.edi)?;
            m.c.edi = m.s(0x24)?;
            m.c.ecx = m.r32(m.c.edi)?;
            m.set_s(0x10, m.c.eax)?;
            m.set_s(0x0c, m.c.esi)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.call_at(m.c.edx.wrapping_add(0x14), E + 0x30)
        }
        0x30 => {
            m.c.ebx = m.c.eax;
            m.c.eax = m.r32(m.c.esi)?;
            m.c.ecx = m.c.esi;
            m.call_at(m.c.eax.wrapping_add(0x14), E + 0x39)
        }
        0x39 if CAST => {
            m.c.esi = m.s(0x30)?;
            m.c.ecx = m.s(0x28)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.push(m.c.esi)?;
            m.c.esi = m.s(0x30)?;
            m.push(m.c.esi)?;
            m.push(m.c.ecx)?;
            m.c.eax = m.shl(m.c.eax, 5);
            m.c.ecx = m.sp(0x18);
            m.push(m.c.edi)?;
            m.c.eax = m.add(m.c.eax, m.c.ebx);
            m.push(m.c.ecx)?;
            let entry = m.c.edx.wrapping_add(m.c.eax.wrapping_mul(4));
            m.call_at(entry.wrapping_add(TABLE), E + 0x5c)
        }
        0x39 => {
            m.c.ecx = m.s(0x28)?;
            m.c.esi = m.s(0x2c)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.push(m.c.esi)?;
            m.push(m.c.ecx)?;
            m.c.eax = m.shl(m.c.eax, 5);
            m.c.ecx = m.sp(0x14);
            m.push(m.c.edi)?;
            m.c.eax = m.add(m.c.eax, m.c.ebx);
            m.push(m.c.ecx)?;
            let entry = m.c.edx.wrapping_add(m.c.eax.wrapping_mul(4));
            m.call_at(entry.wrapping_add(TABLE), E + 0x57)
        }
        _ => {
            m.add_esp(if CAST { 0x14 } else { 0x10 });
            m.c.edi = m.pop()?;
            m.c.esi = m.pop()?;
            m.c.ebx = m.pop()?;
            m.add_esp(0x10);
            m.ret(0)
        }
    }
}

/// Allocate `SIZE` bytes from the pool and record the size in the object.
fn allocate(m: &mut M, size: u32, resume: u32, keep_esi: bool) -> Step {
    m.c.ecx = m.r32(POOL)?;
    m.c.eax = m.r32(m.c.ecx)?;
    if keep_esi {
        m.push(m.c.esi)?;
    }
    m.push(0x1a)?;
    m.push(size)?;
    m.call_at(m.c.eax.wrapping_add(0x10), resume)
}

/// `create*Agent`: allocate and construct.
pub(super) fn create<const E: u32, const HANDLER: u32, const SIZE: u32, const CTOR: u32>(
    m: &mut M,
    pc: u32,
) -> Step {
    match pc - E {
        0 => {
            m.seh(HANDLER)?;
            m.push(m.c.ecx)?;
            allocate(m, SIZE, E + 0x25, false)
        }
        0x25 => {
            m.w16(m.c.eax.wrapping_add(4), SIZE as u16)?;
            m.set_s(0, m.c.eax)?;
            m.c.ecx = m.s(0x20)?;
            m.c.edx = m.s(0x1c)?;
            m.push(m.c.ecx)?;
            m.c.ecx = m.s(0x1c)?;
            m.push(m.c.edx)?;
            m.c.edx = m.s(0x1c)?;
            m.push(m.c.ecx)?;
            m.push(m.c.edx)?;
            m.c.ecx = m.c.eax;
            m.set_s(0x1c, 0)?;
            m.call(CTOR, E + 0x51)
        }
        _ => {
            restore(m, 4)?;
            m.add_esp(0x10);
            m.ret(0)
        }
    }
}

/// `create*Agent` for the pair the other way round: the same construction
/// with the flipping vtable over it.
pub(super) fn create_flipped<
    const E: u32,
    const HANDLER: u32,
    const SIZE: u32,
    const CTOR: u32,
    const VTABLE: u32,
>(
    m: &mut M,
    pc: u32,
) -> Step {
    match pc - E {
        0 => {
            m.seh(HANDLER)?;
            m.push(m.c.ecx)?;
            allocate(m, SIZE, E + 0x26, true)
        }
        0x26 => {
            m.c.esi = m.c.eax;
            m.w16(m.c.esi.wrapping_add(4), SIZE as u16)?;
            m.set_s(4, m.c.esi)?;
            m.c.ecx = m.s(0x24)?;
            m.c.edx = m.s(0x20)?;
            m.c.eax = m.s(0x18)?;
            m.push(m.c.ecx)?;
            m.c.ecx = m.s(0x20)?;
            m.push(m.c.edx)?;
            m.push(m.c.eax)?;
            m.push(m.c.ecx)?;
            m.c.ecx = m.c.esi;
            m.set_s(0x20, 0)?;
            m.call(CTOR, E + 0x55)
        }
        _ => {
            m.c.ecx = m.s(8)?;
            m.w32(m.c.esi, VTABLE)?;
            m.c.eax = m.c.esi;
            m.c.esi = m.pop()?;
            m.unlink()?;
            m.add_esp(0x10);
            m.ret(0)
        }
    }
}

/// Free an array `hkArray` owns: `SHIFT` is its element size's log two and
/// `after` retail's offset past the call.
pub(super) fn free_array<const E: u32, const SHIFT: u32, const AFTER: u32>(
    m: &mut M,
    pc: u32,
) -> Step {
    if pc != E {
        m.c.esi = m.pop()?;
        return m.ret(0);
    }
    m.c.edx = m.c.ecx;
    m.c.eax = m.r32(m.c.edx.wrapping_add(8))?;
    m.test(m.c.eax);
    if m.sf() {
        return m.ret(0);
    }
    m.c.ecx = m.r32(POOL)?;
    m.push(m.c.esi)?;
    m.c.esi = m.r32(m.c.ecx)?;
    if SHIFT == 0 {
        m.push(0x12)?;
        m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
    } else {
        m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
        m.push(0x12)?;
        m.c.eax = m.shl(m.c.eax, SHIFT);
    }
    m.push(m.c.eax)?;
    m.c.eax = m.r32(m.c.edx)?;
    m.push(m.c.eax)?;
    m.call_at(m.c.esi.wrapping_add(0x14), E + AFTER)
}

/// Destroy an agent that keeps one pointer per child.
pub(super) fn destroy_children<const E: u32, const HANDLER: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.seh(HANDLER)?;
            m.push(m.c.ecx)?;
            m.push(m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.set_s(4, m.c.esi)?;
            m.c.eax = m.r32(m.c.esi.wrapping_add(0x14))?;
            m.test(m.c.eax);
            m.set_s(0x10, 0)?;
            if m.sf() {
                return destroyed(m);
            }
            m.c.ecx = m.r32(POOL)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
            m.push(0x12)?;
            m.c.eax = m.shl(m.c.eax, 2);
            m.push(m.c.eax)?;
            m.c.eax = m.r32(m.c.esi.wrapping_add(0x0c))?;
            m.push(m.c.eax)?;
            m.call_at(m.c.edx.wrapping_add(0x14), E + 0x46)
        }
        _ => destroyed(m),
    }
}

fn destroyed(m: &mut M) -> Step {
    m.c.ecx = m.s(8)?;
    m.w32(m.c.esi, 0x0045_2c30)?;
    m.c.esi = m.pop()?;
    m.unlink()?;
    m.add_esp(0x10);
    m.ret(0)
}

/// A `jmp` to another function.
pub(super) fn thunk<const TARGET: u32>(_: &mut M, _: u32) -> Step {
    Ok(runtime::TransferAbi::jump(TARGET))
}
