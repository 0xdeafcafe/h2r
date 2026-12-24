//! The multi-ray convex agent: rays from a convex shape's points, each with
//! its own contact point in the manager.

use super::cpu::{CURSOR, EAX, EDX, LIMIT, M, Step};

const VTABLE: u32 = 0x0041_2f14;
/// `hkArray`'s reserve and one-element growth.
const RESERVE: u32 = 0x002d_9160;
const GROW: u32 = 0x002d_91d0;
/// `hkTransform::setMulInverseMul(this, a, b)`.
const COMPOSE: u32 = 0x002d_a4d0;
/// Set a point, and rotate a direction, into a contact.
const SET_POSITION: u32 = 0x002d_a610;
const SET_NORMAL: u32 = 0x002d_a6e0;
/// The float 1.0 and four of them.
const ONE_AT: u32 = 0x0045_dbc0;
const ONES: u32 = 0x0041_2420;
/// The profiling records' names.
const BEGIN: u32 = 0x0041_2f04;
const END: u32 = 0x0041_22b4;

/// Retire the contact points, then delete this agent.
pub(super) fn cleanup<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.push(m.c.ebx)?;
            m.push(m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.c.ebx = m.r32(m.c.esi.wrapping_add(0x10))?;
            m.push(m.c.edi)?;
            m.c.edi = m.xor(m.c.edi, m.c.edi);
            m.test(m.c.ebx);
            if m.less_or_equal() {
                delete::<E>(m)
            } else {
                retire::<E>(m)
            }
        }
        0x2a => after_retire::<E>(m),
        _ => {
            m.c.edi = m.pop()?;
            m.c.esi = m.pop()?;
            m.c.ebx = m.pop()?;
            m.ret(0)
        }
    }
}

fn retire<const E: u32>(m: &mut M) -> Step {
    loop {
        m.c.eax = m.r32(m.c.esi.wrapping_add(0x0c))?;
        let entry = m.c.eax.wrapping_add(m.c.edi.wrapping_mul(4));
        let live = m.r8(entry)?;
        m.c.ecx = m.c.ecx & !0xff | u32::from(live);
        m.test8(live);
        m.c.eax = entry;
        if !m.zf() {
            m.c.eax = u32::from(m.r16(m.c.eax.wrapping_add(2))?);
            m.c.ecx = m.r32(m.c.esi.wrapping_add(8))?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.push(m.c.eax)?;
            return m.call_at(m.c.edx.wrapping_add(8), E + 0x2a);
        }
        m.c.edi = m.inc(m.c.edi);
        m.cmp(m.c.edi, m.c.ebx);
        if !m.less() {
            return delete::<E>(m);
        }
    }
}

fn after_retire<const E: u32>(m: &mut M) -> Step {
    m.c.edi = m.inc(m.c.edi);
    m.cmp(m.c.edi, m.c.ebx);
    if m.less() {
        retire::<E>(m)
    } else {
        delete::<E>(m)
    }
}

fn delete<const E: u32>(m: &mut M) -> Step {
    m.c.edx = m.r32(m.c.esi)?;
    m.push(1)?;
    m.c.ecx = m.c.esi;
    m.call_at(m.c.edx, E + 0x37)
}

/// `0x2f8ff0(this, pair, filter, manager)`: a slot per ray, none holding a
/// point.
pub(super) fn construct<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.seh(0x0037_4c13)?;
            m.push(m.c.ecx)?;
            m.c.eax = m.s(0x20)?;
            m.push(m.c.ebp)?;
            m.c.ebp = m.c.ecx;
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            m.set_s(0x0c, m.c.ebp)?;
            m.w32(m.c.ebp.wrapping_add(8), m.c.eax)?;
            m.c.esi = m.c.ebp.wrapping_add(0x0c);
            m.w32(m.c.ebp, VTABLE)?;
            m.c.ecx = m.c.esi.wrapping_add(0x0c);
            m.set_s(0x18, 0)?;
            m.w32(m.c.esi, m.c.ecx)?;
            m.w32(m.c.esi.wrapping_add(4), 0)?;
            m.w32(m.c.esi.wrapping_add(8), 0x8000_0004)?;
            m.c.edx = m.s(0x20)?;
            m.c.eax = m.r32(m.c.edx)?;
            m.c.edi = m.r32(m.c.eax.wrapping_add(0x14))?;
            m.c.eax = m.r32(m.c.esi.wrapping_add(8))?;
            m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
            m.cmp(m.c.eax, m.c.edi);
            m.w8(m.sp(0x18), 1)?;
            if m.less() {
                m.c.eax = m.add(m.c.eax, m.c.eax);
                m.cmp(m.c.edi, m.c.eax);
                if !m.less() {
                    m.c.eax = m.c.edi;
                }
                m.push(4)?;
                m.push(m.c.eax)?;
                m.push(m.c.esi)?;
                return m.call(RESERVE, E + 0x76);
            }
            clear_slots(m)
        }
        _ => {
            m.add_esp(0x0c);
            clear_slots(m)
        }
    }
}

fn clear_slots(m: &mut M) -> Step {
    m.c.eax = m.xor(m.c.eax, m.c.eax);
    m.test(m.c.edi);
    m.w32(m.c.esi.wrapping_add(4), m.c.edi)?;
    if !m.less_or_equal() {
        loop {
            m.c.ecx = m.r32(m.c.esi)?;
            m.w8(m.c.ecx.wrapping_add(m.c.eax.wrapping_mul(4)), 0)?;
            m.c.eax = m.inc(m.c.eax);
            m.cmp(m.c.eax, m.c.edi);
            if !m.less() {
                break;
            }
        }
    }
    m.c.ecx = m.s(0x10)?;
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.eax = m.c.ebp;
    m.c.ebp = m.pop()?;
    m.unlink()?;
    m.add_esp(0x10);
    m.ret(0x10)
}

/// Where one copy of the ray query keeps its locals, from the current
/// `esp` at each instruction.
struct Frame {
    /// The composed rotation's three columns and its translation.
    columns: [u32; 3],
    translation: u32,
    /// The child agent's shape pointer.
    shape: u32,
    /// The ray's two ends, and the second end's address after two pushes.
    from: u32,
    to: u32,
    /// The arguments' addresses at each push.
    hit: u32,
    end: u32,
    start: u32,
    /// The ray's end fraction after the third push.
    fraction: u32,
    /// The closest form's last three instructions sit this much further on.
    shift: u32,
}

const CLOSEST_FRAME: Frame = Frame {
    columns: [0xa0, 0xb0, 0xc0],
    translation: 0xd0,
    shape: 0x18,
    from: 0x20,
    to: 0x38,
    hit: 0x80,
    end: 0x24,
    start: 0x24,
    fraction: 0xa0,
    shift: 3,
};

const COLLIDE_FRAME: Frame = Frame {
    columns: [0x80, 0x90, 0xa0],
    translation: 0xb0,
    shape: 0x2c,
    from: 0x30,
    to: 0x48,
    hit: 0x60,
    end: 0x34,
    start: 0x30,
    fraction: 0x80,
    shift: 0,
};

/// Take the ray from the point at `[esi]` and its direction at `[esi+0x10]`
/// into the other shape's frame, and query that shape.
fn ray<const E: u32>(m: &mut M, f: &Frame, resume: u32) -> Step {
    m.at(E + 0x90);
    m.load(0, m.c.esi)?;
    m.at(E + 0x93);
    m.load(4, m.sp(f.translation))?;
    m.mov(1, 0);
    m.shuf(1, 0, 0xaa);
    m.mov(2, 1);
    m.at(E + 0xa5);
    m.load(1, m.sp(f.columns[2]))?;
    m.c.ecx = m.s(f.shape)?;
    m.mov(3, 1);
    m.mulps(E + 0xb4, 3, 2)?;
    m.addps(E + 0xb7, 3, 4)?;
    m.mov(5, 3);
    m.mov(2, 0);
    m.shuf(2, 0, 0x55);
    m.mov(3, 2);
    m.at(E + 0xc7);
    m.load(2, m.sp(f.columns[1]))?;
    m.mov(6, 2);
    m.mulps(E + 0xd2, 6, 3)?;
    m.mov(3, 0);
    m.shuf(3, 0, 0);
    m.mov(0, 3);
    m.at(E + 0xdf);
    m.load(3, m.sp(f.columns[0]))?;
    m.mov(7, 3);
    m.mulps(E + 0xea, 7, 0)?;
    m.addps(E + 0xed, 7, 6)?;
    m.addps(E + 0xf0, 7, 5)?;
    m.at(E + 0xf3);
    m.store(m.sp(f.from), 7)?;
    m.at(E + 0xf8);
    m.load(0, m.c.esi.wrapping_add(0x10))?;
    m.mov(5, 0);
    m.shuf(5, 0, 0xaa);
    m.mulps(E + 0x103, 1, 5)?;
    m.addps(E + 0x106, 1, 4)?;
    m.mov(4, 0);
    m.shuf(4, 0, 0x55);
    m.mulps(E + 0x110, 2, 4)?;
    m.c.eax = m.sp(f.hit);
    m.push(m.c.eax)?;
    m.mov(4, 0);
    m.shuf(4, 0, 0);
    m.mulps(E + 0x11f + f.shift, 3, 4)?;
    m.c.eax = m.sp(f.end);
    m.push(m.c.eax)?;
    m.addps(E + 0x127 + f.shift, 3, 2)?;
    m.addps(E + 0x12a + f.shift, 3, 1)?;
    m.c.eax = m.sp(f.start);
    m.at(E + 0x131 + f.shift);
    m.store(m.sp(f.to), 3)?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.push(m.c.eax)?;
    m.set_s(f.fraction, 0x3f80_0000)?;
    m.call_at(m.c.edx.wrapping_add(0x20), resume)
}

/// The closest points (`POP` 0x10) and the static form (`POP` 0): one point
/// per ray that hits, handed to the collector.
pub(super) fn closest_points<const E: u32, const POP: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.align_frame()?;
            m.sub_esp(0xd4);
            m.c.ecx = m.r32(CURSOR)?;
            m.cmp(m.c.ecx, m.r32(LIMIT)?);
            let record = m.below();
            m.push(m.c.ebx)?;
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            if record {
                m.stamp(m.c.ecx, BEGIN, m.sp(0x10), EAX)?;
                m.c.ecx = m.add(m.c.ecx, 0x0c);
                m.w32(CURSOR, m.c.ecx)?;
            }
            m.c.ebx = m.arg(8)?;
            m.c.edi = m.arg(0x0c)?;
            m.c.edx = m.r32(m.c.ebx.wrapping_add(8))?;
            m.c.ecx = m.r32(m.c.edi)?;
            m.c.eax = m.r32(m.c.edi.wrapping_add(8))?;
            m.c.esi = m.r32(m.c.ebx)?;
            m.c.edx = m.add(m.c.edx, 0x20);
            m.push(m.c.edx)?;
            m.c.eax = m.add(m.c.eax, 0x20);
            m.set_s(0x1c, m.c.ecx)?;
            m.push(m.c.eax)?;
            m.c.ecx = m.sp(0xa8);
            m.call(COMPOSE, E + 0x61)
        }
        0x61 => {
            m.c.eax = m.r32(m.c.esi.wrapping_add(0x14))?;
            m.test(m.c.eax);
            m.c.esi = m.r32(m.c.esi.wrapping_add(0x10))?;
            m.set_s(0x70, m.c.ebx)?;
            m.set_s(0x74, m.c.edi)?;
            m.set_s(0x44, 0)?;
            if m.less_or_equal() {
                return closest_end::<POP>(m);
            }
            m.c.ebx = m.arg(0x14)?;
            m.set_s(0x10, m.c.eax)?;
            ray::<E>(m, &CLOSEST_FRAME, E + 0x14a)
        }
        0x14a => {
            let hit = m.r8(m.sp(0x1c))?;
            m.c.eax = m.c.eax & !0xff | u32::from(hit);
            m.test8(hit);
            if m.zf() {
                return closest_next::<E, POP>(m);
            }
            add_hit::<E>(m)
        }
        _ => closest_next::<E, POP>(m),
    }
}

fn closest_next<const E: u32, const POP: u32>(m: &mut M) -> Step {
    m.c.eax = m.s(0x10)?;
    m.c.esi = m.add(m.c.esi, 0x20);
    m.c.eax = m.dec(m.c.eax);
    m.set_s(0x10, m.c.eax)?;
    if m.zf() {
        closest_end::<POP>(m)
    } else {
        ray::<E>(m, &CLOSEST_FRAME, E + 0x14a)
    }
}

/// Hand the hit at `[esp+0x80]` to the collector.
fn add_hit<const E: u32>(m: &mut M) -> Step {
    m.c.ecx = m.s(0x94)?;
    m.fld((E + 0x15d, 0x184), m.sp(0x94))?;
    m.c.eax = m.r32(m.c.edi.wrapping_add(8))?;
    m.fsub((E + 0x167, 0x025), ONE_AT)?;
    m.at(E + 0x16d);
    m.load(1, m.sp(0x30))?;
    m.load(3, ONES)?;
    m.set_s(0x14, m.c.ecx)?;
    m.load_ss(0, m.sp(0x14))?;
    m.shuf(0, 0, 0);
    m.subps(E + 0x187, 3, 0)?;
    m.mov(2, 0);
    m.mulps(E + 0x18d, 2, 1)?;
    m.at(E + 0x190);
    m.load(1, m.sp(0x20))?;
    m.mov(0, 3);
    m.at(E + 0x198);
    m.load(3, m.c.eax.wrapping_add(0x40))?;
    m.mulps(E + 0x19c, 0, 1)?;
    m.at(E + 0x19f);
    m.load(1, m.c.eax.wrapping_add(0x50))?;
    m.addps(E + 0x1a3, 0, 2)?;
    m.spread(2, 0, 0xaa);
    m.mulps(E + 0x1ad, 3, 2)?;
    m.at(E + 0x1b0);
    m.load(2, m.c.eax.wrapping_add(0x30))?;
    m.addps(E + 0x1b4, 3, 1)?;
    m.spread(1, 0, 0x55);
    m.mulps(E + 0x1be, 2, 1)?;
    m.spread(1, 0, 0);
    m.at(E + 0x1c8);
    m.load(0, m.c.eax.wrapping_add(0x20))?;
    m.mulps(E + 0x1cc, 0, 1)?;
    m.c.edx = m.r32(m.c.ebx)?;
    m.addps(E + 0x1d1, 0, 2)?;
    m.addps(E + 0x1d4, 0, 3)?;
    m.at(E + 0x1d7);
    m.store(m.sp(0x50), 0)?;
    m.at(E + 0x1dc);
    m.load(0, m.sp(0x80))?;
    m.fmul((E + 0x1e4, 0x04e), m.c.esi.wrapping_add(0x0c))?;
    m.spread(1, 0, 0xaa);
    m.fstp((E + 0x1ee, 0x15c), m.sp(0x5c))?;
    m.at(E + 0x1f2);
    m.load(2, m.c.eax.wrapping_add(0x40))?;
    m.at(E + 0x1f6);
    m.load(3, m.c.eax.wrapping_add(0x30))?;
    m.mulps(E + 0x1fa, 2, 1)?;
    m.spread(1, 0, 0x55);
    m.mulps(E + 0x204, 3, 1)?;
    m.spread(1, 0, 0);
    m.at(E + 0x20e);
    m.load(0, m.c.eax.wrapping_add(0x20))?;
    m.mulps(E + 0x212, 0, 1)?;
    m.c.eax = m.sp(0x50);
    m.addps(E + 0x219, 0, 3)?;
    m.addps(E + 0x21c, 0, 2)?;
    m.push(m.c.eax)?;
    m.c.ecx = m.c.ebx;
    m.at(E + 0x222);
    m.store(m.sp(0x64), 0)?;
    m.call_at(m.c.edx.wrapping_add(4), E + 0x22a)
}

fn closest_end<const POP: u32>(m: &mut M) -> Step {
    m.c.ecx = m.r32(CURSOR)?;
    m.cmp(m.c.ecx, m.r32(LIMIT)?);
    if m.below() {
        m.stamp(m.c.ecx, END, m.sp(0x14), EDX)?;
        m.c.ecx = m.add(m.c.ecx, 0x0c);
        m.w32(CURSOR, m.c.ecx)?;
    }
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(POP)
}

/// `processCollision`: keep one contact point in the manager per ray that
/// hits.
pub(super) fn collide<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.align_frame()?;
            m.sub_esp(0xc4);
            m.c.eax = m.r32(LIMIT)?;
            m.push(m.c.ebx)?;
            m.c.ebx = m.c.ecx;
            m.c.ecx = m.r32(CURSOR)?;
            m.cmp(m.c.ecx, m.c.eax);
            let record = m.below();
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            if record {
                m.stamp(m.c.ecx, BEGIN, m.sp(0x18), EAX)?;
                m.c.ecx = m.add(m.c.ecx, 0x0c);
                m.w32(CURSOR, m.c.ecx)?;
            }
            m.c.eax = m.arg(8)?;
            m.c.edi = m.r32(m.c.eax)?;
            m.c.ecx = m.arg(0x0c)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.c.eax = m.r32(m.c.eax.wrapping_add(8))?;
            m.c.ecx = m.r32(m.c.ecx.wrapping_add(8))?;
            m.c.eax = m.add(m.c.eax, 0x20);
            m.c.ecx = m.add(m.c.ecx, 0x20);
            m.push(m.c.eax)?;
            m.push(m.c.ecx)?;
            m.c.ecx = m.sp(0x88);
            m.set_s(0x34, m.c.edx)?;
            m.call(COMPOSE, E + 0x64)
        }
        0x64 => {
            m.c.eax = m.r32(m.c.edi.wrapping_add(0x14))?;
            m.set_s(0x54, 0)?;
            m.c.esi = m.r32(m.c.edi.wrapping_add(0x10))?;
            m.c.edi = m.xor(m.c.edi, m.c.edi);
            m.test(m.c.eax);
            m.set_s(0x20, m.c.eax)?;
            m.set_s(0x18, m.c.esi)?;
            if m.less_or_equal() {
                return collide_end(m);
            }
            ray::<E>(m, &COLLIDE_FRAME, E + 0x147)
        }
        0x147 => {
            let hit = m.r8(m.sp(0x28))?;
            m.c.eax = m.c.eax & !0xff | u32::from(hit);
            m.test8(hit);
            if !m.zf() {
                return place::<E>(m);
            }
            m.c.ecx = m.r32(m.c.ebx.wrapping_add(0x0c))?;
            m.c.eax = m.c.ecx.wrapping_add(m.c.edi.wrapping_mul(4));
            m.cmp8(m.r8(m.c.eax)?);
            if m.zf() {
                return collide_next::<E>(m);
            }
            m.c.eax = u32::from(m.r16(m.c.eax.wrapping_add(2))?);
            m.c.ecx = m.r32(m.c.ebx.wrapping_add(8))?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.push(m.c.eax)?;
            m.call_at(m.c.edx.wrapping_add(8), E + 0x16b)
        }
        0x16b => {
            m.c.ecx = m.r32(m.c.ebx.wrapping_add(0x0c))?;
            m.w8(m.c.ecx.wrapping_add(m.c.edi.wrapping_mul(4)), 0)?;
            collide_next::<E>(m)
        }
        0x197 => {
            m.add_esp(8);
            append::<E>(m)
        }
        0x202 => {
            m.c.eax = m.arg(0x0c)?;
            m.c.ecx = m.r32(m.c.eax.wrapping_add(8))?;
            m.c.edx = m.sp(0x60);
            m.c.ecx = m.add(m.c.ecx, 0x20);
            m.push(m.c.edx)?;
            m.push(m.c.ecx)?;
            m.c.ecx = m.c.esi.wrapping_add(0x10);
            m.call(SET_NORMAL, E + 0x219)
        }
        0x219 => register::<E>(m),
        0x253 => {
            m.c.ecx = m.s(0x1c)?;
            m.w16(m.c.ecx.wrapping_add(2), m.c.eax as u16)?;
            m.c.edx = m.r32(m.c.ebx.wrapping_add(0x0c))?;
            let entry = m.c.edx.wrapping_add(m.c.edi.wrapping_mul(4));
            let id = m.r16(entry.wrapping_add(2))?;
            m.cmp16(id, 0xffff);
            m.c.eax = entry;
            if m.zf() {
                m.c.edx = m.arg(0x14)?;
                m.c.eax = m.r32(m.c.edx)?;
                let count = m.r32(m.c.eax.wrapping_add(4))?;
                let count = m.dec(count);
                m.w32(m.c.eax.wrapping_add(4), count)?;
            } else {
                m.w8(m.c.eax, 1)?;
                stamp_id(m)?;
            }
            stamp_id(m)?;
            next_row::<E>(m)
        }
        _ => collide_next::<E>(m),
    }
}

/// The contact takes its ray's point id.
fn stamp_id(m: &mut M) -> super::cpu::Fault {
    m.c.eax = m.r32(m.c.ebx.wrapping_add(0x0c))?;
    let id = m.r16(
        m.c.eax
            .wrapping_add(m.c.edi.wrapping_mul(4))
            .wrapping_add(2),
    )?;
    m.c.ecx = m.c.ecx & !0xffff | u32::from(id);
    m.w16(m.c.esi.wrapping_add(0x20), id)
}

/// Make room in the contact array for the hit.
fn place<const E: u32>(m: &mut M) -> Step {
    m.c.edx = m.arg(0x14)?;
    m.c.esi = m.r32(m.c.edx)?;
    m.c.eax = m.r32(m.c.esi.wrapping_add(8))?;
    m.c.ecx = m.r32(m.c.esi.wrapping_add(4))?;
    m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
    m.cmp(m.c.ecx, m.c.eax);
    m.set_s(0x1c, m.c.esi)?;
    if m.zf() {
        m.push(0x30)?;
        m.push(m.c.esi)?;
        return m.call(GROW, E + 0x197);
    }
    append::<E>(m)
}

/// Take the next contact and set its position.
fn append<const E: u32>(m: &mut M) -> Step {
    m.c.eax = m.r32(m.c.esi.wrapping_add(4))?;
    m.c.ecx = m.s(0x1c)?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.c.esi = m.c.eax.wrapping_add(m.c.eax.wrapping_mul(2));
    m.c.esi = m.shl(m.c.esi, 4);
    m.c.esi = m.add(m.c.esi, m.c.edx);
    m.c.eax = m.inc(m.c.eax);
    m.w32(m.c.ecx.wrapping_add(4), m.c.eax)?;
    m.c.ecx = m.s(0x74)?;
    m.c.eax = m.arg(0x0c)?;
    m.at(E + 0x1b6);
    m.load(1, m.sp(0x40))?;
    m.load(3, ONES)?;
    m.set_s(0x24, m.c.ecx)?;
    m.load_ss(0, m.sp(0x24))?;
    m.c.ecx = m.r32(m.c.eax.wrapping_add(8))?;
    m.shuf(0, 0, 0);
    m.c.edx = m.sp(0xc0);
    m.mov(2, 0);
    m.mulps(E + 0x1dd, 2, 1)?;
    m.at(E + 0x1e0);
    m.load(1, m.sp(0x30))?;
    m.c.ecx = m.add(m.c.ecx, 0x20);
    m.subps(E + 0x1e8, 3, 0)?;
    m.push(m.c.edx)?;
    m.mulps(E + 0x1ec, 3, 1)?;
    m.push(m.c.ecx)?;
    m.addps(E + 0x1f0, 3, 2)?;
    m.c.ecx = m.c.esi;
    m.at(E + 0x1f5);
    m.store(m.sp(0xc8), 3)?;
    m.call(SET_POSITION, E + 0x202)
}

/// Set the contact's distance and add a new point to the manager.
fn register<const E: u32>(m: &mut M) -> Step {
    m.fld((E + 0x219, 0x144), m.sp(0x74))?;
    m.fsub((E + 0x21d, 0x025), ONE_AT)?;
    m.c.edx = m.s(0x18)?;
    m.fmul((E + 0x227, 0x04a), m.c.edx.wrapping_add(0x0c))?;
    m.fstp((E + 0x22a, 0x15e), m.c.esi.wrapping_add(0x0c))?;
    m.c.eax = m.r32(m.c.ebx.wrapping_add(0x0c))?;
    let entry = m.c.eax.wrapping_add(m.c.edi.wrapping_mul(4));
    let live = m.r8(entry)?;
    m.c.ecx = m.c.ecx & !0xff | u32::from(live);
    m.test8(live);
    m.c.eax = entry;
    m.set_s(0x1c, m.c.eax)?;
    if !m.zf() {
        stamp_id(m)?;
        return next_row::<E>(m);
    }
    m.c.eax = m.arg(0x10)?;
    m.c.ecx = m.r32(m.c.ebx.wrapping_add(8))?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.push(m.c.esi)?;
    m.push(m.c.eax)?;
    m.c.eax = m.arg(0x0c)?;
    m.push(m.c.eax)?;
    m.c.eax = m.arg(8)?;
    m.push(m.c.eax)?;
    m.call_at(m.c.edx.wrapping_add(4), E + 0x253)
}

/// After a hit `esi` holds the contact: take the ray back.
fn next_row<const E: u32>(m: &mut M) -> Step {
    m.c.esi = m.s(0x18)?;
    collide_next::<E>(m)
}

fn collide_next<const E: u32>(m: &mut M) -> Step {
    m.c.eax = m.s(0x20)?;
    m.c.esi = m.add(m.c.esi, 0x20);
    m.c.edi = m.inc(m.c.edi);
    m.cmp(m.c.edi, m.c.eax);
    m.set_s(0x18, m.c.esi)?;
    if m.less() {
        ray::<E>(m, &COLLIDE_FRAME, E + 0x147)
    } else {
        collide_end(m)
    }
}

fn collide_end(m: &mut M) -> Step {
    m.c.ecx = m.r32(CURSOR)?;
    m.cmp(m.c.ecx, m.r32(LIMIT)?);
    if m.below() {
        m.stamp(m.c.ecx, END, m.sp(0x20), EDX)?;
        m.c.ecx = m.add(m.c.ecx, 0x0c);
        m.w32(CURSOR, m.c.ecx)?;
    }
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(0x10)
}
