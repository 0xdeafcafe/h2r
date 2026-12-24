//! The child agents a list, collection or tree agent keeps: building them and
//! keeping them in step with the shape filter.

use super::cpu::{Fault, M, Step};

/// The dispatcher's create table inside its object.
const CREATE: u32 = 0x18c;
/// The capacity bits of an array's capacity-and-flags word.
const CAPACITY: u32 = 0x7fff_ffff;

/// `esi/edi = first * 32 + second`, then the dispatcher's entry at `base`.
fn create_entry(m: &M, base: u32, pair: u32) -> Fault<u32> {
    let entry = base.wrapping_add(pair.wrapping_mul(4));
    m.r32(entry.wrapping_add(CREATE))
}

/// Whether an array of `size` entries has no room for another.
fn at_capacity(m: &mut M, size: u32, capacity: u32) -> bool {
    m.c.ecx = m.and(capacity, CAPACITY);
    m.cmp(size, m.c.ecx);
    m.zf()
}

/// The list agent's constructor: an agent for each child of the list.
pub(super) fn construct_list<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.align_frame()?;
            m.seh(0x0037_450f)?;
            m.sub_esp(0x98);
            m.c.eax = m.arg(0x14)?;
            m.push(m.c.ebx)?;
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            m.set_s(0x18, m.c.ecx)?;
            m.w32(m.c.ecx.wrapping_add(8), m.c.eax)?;
            m.c.edi = m.c.ecx.wrapping_add(0x0c);
            m.w32(m.c.ecx, 0x0041_2a54)?;
            m.c.eax = m.xor(m.c.eax, m.c.eax);
            m.c.ecx = m.c.edi.wrapping_add(0x0c);
            m.set_s(0xac, m.c.eax)?;
            m.w32(m.c.edi, m.c.ecx)?;
            m.w32(m.c.edi.wrapping_add(4), m.c.eax)?;
            m.w32(m.c.edi.wrapping_add(8), 0x8000_0004)?;
            m.c.esi = m.arg(8)?;
            m.c.ebx = m.r32(m.c.esi)?;
            m.c.eax = m.r32(m.c.edi.wrapping_add(8))?;
            m.c.ecx = m.r32(m.c.ebx.wrapping_add(0x0c))?;
            m.c.eax = m.and(m.c.eax, CAPACITY);
            m.cmp(m.c.eax, m.c.ecx);
            let room = !m.less();
            m.w8(m.sp(0xac), 1)?;
            m.set_s(0x14, m.c.ecx)?;
            if !room {
                m.c.eax = m.add(m.c.eax, m.c.eax);
                m.cmp(m.c.ecx, m.c.eax);
                if !m.less() {
                    m.c.eax = m.c.ecx;
                }
                m.push(8)?;
                m.push(m.c.eax)?;
                m.push(m.c.edi)?;
                return m.call(0x002d_9160, E + 0x80);
            }
            list_shape(m, E + 0x8e)
        }
        0x80 => {
            m.add_esp(0x0c);
            list_shape(m, E + 0x8e)
        }
        0x8e => {
            m.c.eax = m.r32(m.c.esi.wrapping_add(8))?;
            m.at(E + 0x91);
            m.load(0, m.c.eax)?;
            m.store(m.sp(0x40), 0)?;
            m.load(0, m.c.eax.wrapping_add(0x10))?;
            m.store(m.sp(0x50), 0)?;
            m.load(2, m.c.eax.wrapping_add(0x20))?;
            m.store(m.sp(0x60), 2)?;
            m.load(4, m.c.eax.wrapping_add(0x30))?;
            m.store(m.sp(0x70), 4)?;
            m.load(3, m.c.eax.wrapping_add(0x40))?;
            m.store(m.sp(0x80), 3)?;
            m.load(0, m.c.eax.wrapping_add(0x50))?;
            m.c.eax = m.s(0x14)?;
            m.c.edx = m.sp(0x40);
            m.c.ebx = m.add(m.c.ebx, 0x10);
            m.test(m.c.eax);
            let none = m.less_or_equal();
            m.w8(m.sp(0xac), 2)?;
            m.store(m.sp(0x90), 0)?;
            m.set_s(0x3c, m.c.esi)?;
            m.set_s(0x38, m.c.edx)?;
            m.set_s(0x10, 0)?;
            if none {
                list_done::<E>(m)
            } else {
                list_child::<E>(m)
            }
        }
        0x176 => {
            m.c.esi = m.c.eax;
            m.c.eax = m.arg(0x0c)?;
            m.c.ecx = m.r32(m.c.eax)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.call_at(m.c.edx.wrapping_add(0x14), E + 0x182)
        }
        0x182 => {
            m.c.ecx = m.arg(0x14)?;
            m.c.edx = m.arg(0x10)?;
            m.c.esi = m.shl(m.c.esi, 5);
            m.c.esi = m.add(m.c.esi, m.c.eax);
            m.c.eax = m.s(0x2c)?;
            m.c.esi = create_entry(m, m.c.eax, m.c.esi)?;
            m.c.eax = m.arg(0x0c)?;
            m.push(m.c.ecx)?;
            m.push(m.c.edx)?;
            m.push(m.c.eax)?;
            m.c.ecx = m.sp(0x3c);
            m.push(m.c.ecx)?;
            m.call(m.c.esi, E + 0x1a5)
        }
        0x1a5 => {
            m.c.esi = m.c.eax;
            m.add_esp(0x10);
            m.test(m.c.esi);
            if m.zf() {
                return next_list_child::<E>(m);
            }
            m.c.edx = m.r32(m.c.edi.wrapping_add(8))?;
            m.c.eax = m.r32(m.c.edi.wrapping_add(4))?;
            m.c.edx = m.and(m.c.edx, CAPACITY);
            m.cmp(m.c.eax, m.c.edx);
            if m.zf() {
                m.push(8)?;
                m.push(m.c.edi)?;
                return m.call(0x002d_91d0, E + 0x1c6);
            }
            keep_child::<E>(m)
        }
        0x1c6 => {
            m.add_esp(8);
            keep_child::<E>(m)
        }
        _ => list_return(m),
    }
}

/// The list constructor's way out, returning the agent.
fn list_return(m: &mut M) -> Step {
    m.c.ecx = m.s(0xa4)?;
    m.c.eax = m.s(0x18)?;
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.unlink()?;
    m.c.ebx = m.pop()?;
    m.leave(0x10)
}

fn list_shape(m: &mut M, resume: u32) -> Step {
    m.push(0)?;
    m.c.ecx = m.sp(0x20);
    m.call(0x002d_ef90, resume)
}

fn list_child<const E: u32>(m: &mut M) -> Step {
    m.at(E + 0x110);
    m.load(0, m.c.ebx)?;
    m.c.eax = m.r32(m.c.esi.wrapping_add(8))?;
    m.c.edx = m.s(0x10)?;
    m.mov(1, 0);
    m.shuf(1, 0, 0);
    m.mulps(E + 0x121, 2, 1)?;
    m.mov(1, 2);
    m.mov(2, 0);
    m.shuf(2, 0, 0x55);
    m.shuf(0, 0, 0xaa);
    m.c.eax = m.add(m.c.eax, 0x50);
    m.mulps(E + 0x135, 3, 0)?;
    m.at(E + 0x138);
    m.load(0, m.c.eax)?;
    m.mulps(E + 0x13b, 4, 2)?;
    m.addps(E + 0x13e, 1, 4)?;
    m.addps(E + 0x141, 1, 3)?;
    m.addps(E + 0x144, 0, 1)?;
    m.store(m.sp(0x90), 0)?;
    m.c.eax = m.r32(m.c.ebx.wrapping_add(0x0c))?;
    m.set_s(0x28, m.c.eax)?;
    m.c.eax = m.arg(0x10)?;
    m.c.ecx = m.sp(0x1c);
    m.set_s(0x30, m.c.ecx)?;
    m.c.ecx = m.r32(m.c.eax)?;
    m.set_s(0x34, m.c.edx)?;
    m.c.edx = m.s(0x1c)?;
    m.set_s(0x2c, m.c.ecx)?;
    m.c.ecx = m.sp(0x1c);
    m.call_at(m.c.edx.wrapping_add(0x14), E + 0x176)
}

fn keep_child<const E: u32>(m: &mut M) -> Step {
    m.c.eax = m.r32(m.c.edi.wrapping_add(4))?;
    m.c.ecx = m.r32(m.c.edi)?;
    m.c.edx = m.s(0x10)?;
    m.c.ecx = m.c.ecx.wrapping_add(m.c.eax.wrapping_mul(8));
    m.c.eax = m.inc(m.c.eax);
    m.w32(m.c.edi.wrapping_add(4), m.c.eax)?;
    m.w32(m.c.ecx.wrapping_add(4), m.c.esi)?;
    m.w32(m.c.ecx, m.c.edx)?;
    next_list_child::<E>(m)
}

fn next_list_child<const E: u32>(m: &mut M) -> Step {
    m.c.eax = m.s(0x10)?;
    m.c.ecx = m.s(0x14)?;
    m.c.ebx = m.add(m.c.ebx, 0x10);
    m.c.eax = m.inc(m.c.eax);
    m.cmp(m.c.eax, m.c.ecx);
    let more = m.less();
    m.set_s(0x10, m.c.eax)?;
    if !more {
        return list_done::<E>(m);
    }
    m.load(3, m.sp(0x80))?;
    m.load(4, m.sp(0x70))?;
    m.load(2, m.sp(0x60))?;
    m.c.esi = m.arg(8)?;
    list_child::<E>(m)
}

fn list_done<const E: u32>(m: &mut M) -> Step {
    m.set_s(0x1c, 0x0045_2c1c)?;
    m.c.eax = m.s(0x20)?;
    m.test8((m.c.eax >> 8) as u8);
    let owned = m.sf();
    m.w8(m.sp(0xac), 3)?;
    if !owned {
        return list_return(m);
    }
    let byte = m.r8(m.sp(0x21))?;
    let byte = m.and(u32::from(byte), 0x7f) as u8;
    m.w8(m.sp(0x21), byte)?;
    m.push(0)?;
    m.c.ecx = m.sp(0x20);
    m.call(0x002d_7240, E + 0x21e)
}

/// The collection agent's constructor: an agent for each child the filter
/// lets collide.
pub(super) fn construct_collection<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.align_frame()?;
            m.seh(0x0037_4759)?;
            m.sub_esp(0x128);
            m.c.eax = m.arg(0x14)?;
            m.push(m.c.ebx)?;
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            m.set_s(0x18, m.c.ecx)?;
            m.w32(m.c.ecx.wrapping_add(8), m.c.eax)?;
            m.c.edi = m.c.ecx.wrapping_add(0x0c);
            m.w32(m.c.ecx, 0x0041_2b60)?;
            m.c.eax = m.xor(m.c.eax, m.c.eax);
            m.c.ecx = m.c.edi.wrapping_add(0x0c);
            m.set_s(0x13c, m.c.eax)?;
            m.w32(m.c.edi, m.c.ecx)?;
            m.w32(m.c.edi.wrapping_add(4), m.c.eax)?;
            m.w32(m.c.edi.wrapping_add(8), 0x8000_0004)?;
            m.c.eax = m.arg(8)?;
            m.c.edx = m.r32(m.c.eax.wrapping_add(8))?;
            m.c.ebx = m.r32(m.c.eax)?;
            m.set_s(0x2c, m.c.eax)?;
            m.set_s(0x28, m.c.edx)?;
            m.c.eax = m.r32(m.c.ebx)?;
            m.c.ecx = m.c.ebx;
            m.w8(m.sp(0x13c), 1)?;
            m.call_at(m.c.eax.wrapping_add(0x28), E + 0x6e)
        }
        0x6e => {
            m.c.ecx = m.r32(m.c.edi.wrapping_add(8))?;
            m.c.ecx = m.and(m.c.ecx, CAPACITY);
            m.cmp(m.c.ecx, m.c.eax);
            let room = !m.less();
            m.set_s(0x10, m.c.eax)?;
            if !room {
                m.c.ecx = m.add(m.c.ecx, m.c.ecx);
                m.cmp(m.c.eax, m.c.ecx);
                if m.less() {
                    m.c.eax = m.c.ecx;
                }
                m.push(8)?;
                m.push(m.c.eax)?;
                m.push(m.c.edi)?;
                return m.call(0x002d_9160, E + 0x90);
            }
            first_key(m, E + 0x9a)
        }
        0x90 => {
            m.add_esp(0x0c);
            first_key(m, E + 0x9a)
        }
        0x9a => {
            m.c.esi = m.c.eax;
            m.c.eax = m.s(0x10)?;
            m.test(m.c.eax);
            let none = m.less_or_equal();
            m.set_s(0x0c, m.c.esi)?;
            if none {
                return collected(m);
            }
            m.set_s(0x10, m.c.eax)?;
            collect_shape::<E>(m)
        }
        0xc3 => {
            m.c.edx = m.arg(0x10)?;
            m.c.ecx = m.r32(m.c.edx.wrapping_add(4))?;
            m.c.edx = m.arg(8)?;
            m.push(m.c.esi)?;
            m.push(m.c.ebx)?;
            m.push(m.c.edx)?;
            for offset in [0x0c, 0x10] {
                m.c.edx = m.arg(offset)?;
                m.push(m.c.edx)?;
            }
            m.c.edx = m.sp(0x2b);
            m.set_s(0x34, m.c.eax)?;
            m.set_s(0x38, m.c.esi)?;
            m.c.eax = m.r32(m.c.ecx)?;
            m.push(m.c.edx)?;
            m.call_at(m.c.eax, E + 0xe8)
        }
        0xe8 => {
            m.cmp8(m.r8(m.c.eax)?);
            if m.zf() {
                return next_key::<E>(m);
            }
            m.c.eax = m.arg(0x10)?;
            m.c.ecx = m.r32(m.c.eax)?;
            m.set_s(0x1c, m.c.ecx)?;
            m.c.ecx = m.s(0x20)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.call_at(m.c.edx.wrapping_add(0x14), E + 0xff)
        }
        0xff => {
            m.c.esi = m.c.eax;
            m.c.eax = m.arg(0x0c)?;
            m.c.ecx = m.r32(m.c.eax)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.call_at(m.c.edx.wrapping_add(0x14), E + 0x10b)
        }
        0x10b => {
            m.c.ecx = m.arg(0x14)?;
            m.c.edx = m.arg(0x10)?;
            m.c.esi = m.shl(m.c.esi, 5);
            m.c.esi = m.add(m.c.esi, m.c.eax);
            m.c.eax = m.s(0x1c)?;
            m.c.esi = create_entry(m, m.c.eax, m.c.esi)?;
            m.c.eax = m.arg(0x0c)?;
            m.push(m.c.ecx)?;
            m.push(m.c.edx)?;
            m.push(m.c.eax)?;
            m.c.ecx = m.sp(0x2c);
            m.push(m.c.ecx)?;
            m.call(m.c.esi, E + 0x12e)
        }
        0x12e => {
            m.c.esi = m.c.eax;
            m.add_esp(0x10);
            m.test(m.c.esi);
            if !m.zf() {
                m.c.edx = m.r32(m.c.edi.wrapping_add(8))?;
                m.c.eax = m.r32(m.c.edi.wrapping_add(4))?;
                m.c.edx = m.and(m.c.edx, CAPACITY);
                m.cmp(m.c.eax, m.c.edx);
                if m.zf() {
                    m.push(8)?;
                    m.push(m.c.edi)?;
                    return m.call(0x002d_91d0, E + 0x14f);
                }
                keep_keyed(m)?;
            }
            m.c.esi = m.s(0x0c)?;
            next_key::<E>(m)
        }
        0x14f => {
            m.add_esp(8);
            keep_keyed(m)?;
            m.c.esi = m.s(0x0c)?;
            next_key::<E>(m)
        }
        _ => {
            m.set_s(0x0c, m.c.eax)?;
            let left = m.s(0x10)?;
            let left = m.dec(left);
            m.set_s(0x10, left)?;
            if m.zf() {
                return collected(m);
            }
            m.c.esi = m.s(0x0c)?;
            collect_shape::<E>(m)
        }
    }
}

fn first_key(m: &mut M, resume: u32) -> Step {
    m.c.edx = m.r32(m.c.ebx)?;
    m.c.ecx = m.c.ebx;
    m.call_at(m.c.edx.wrapping_add(0x2c), resume)
}

fn collect_shape<const E: u32>(m: &mut M) -> Step {
    m.c.eax = m.r32(m.c.ebx)?;
    m.c.ecx = m.sp(0x30);
    m.push(m.c.ecx)?;
    m.push(m.c.esi)?;
    m.c.ecx = m.c.ebx;
    m.call_at(m.c.eax.wrapping_add(0x34), E + 0xc3)
}

/// Append `(key, agent)` to the array at EDI.
fn keep_keyed(m: &mut M) -> Fault {
    m.c.eax = m.r32(m.c.edi.wrapping_add(4))?;
    m.c.ecx = m.r32(m.c.edi)?;
    m.c.edx = m.s(0x0c)?;
    m.c.ecx = m.c.ecx.wrapping_add(m.c.eax.wrapping_mul(8));
    m.c.eax = m.inc(m.c.eax);
    m.w32(m.c.edi.wrapping_add(4), m.c.eax)?;
    m.w32(m.c.ecx.wrapping_add(4), m.c.esi)?;
    m.w32(m.c.ecx, m.c.edx)
}

fn next_key<const E: u32>(m: &mut M) -> Step {
    m.c.eax = m.r32(m.c.ebx)?;
    m.push(m.c.esi)?;
    m.c.ecx = m.c.ebx;
    m.call_at(m.c.eax.wrapping_add(0x30), E + 0x173)
}

fn collected(m: &mut M) -> Step {
    m.c.ecx = m.s(0x134)?;
    m.c.eax = m.s(0x18)?;
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.unlink()?;
    m.c.ebx = m.pop()?;
    m.leave(0x10)
}

/// The collection agent's `updateShapeCollectionFilter`: create, update or
/// drop each child's agent.
pub(super) fn update_filter<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.align_frame()?;
            m.sub_esp(0x134);
            m.c.eax = m.arg(8)?;
            m.push(m.c.ebx)?;
            m.c.ebx = m.c.ecx;
            m.c.ecx = m.r32(m.c.eax.wrapping_add(8))?;
            m.push(m.c.esi)?;
            m.c.esi = m.r32(m.c.eax)?;
            m.set_s(0x34, m.c.ecx)?;
            m.set_s(0x38, m.c.eax)?;
            m.c.edx = m.r32(m.c.esi)?;
            m.push(m.c.edi)?;
            m.c.ecx = m.c.esi;
            m.set_s(0x20, m.c.esi)?;
            m.call_at(m.c.edx.wrapping_add(0x28), E + 0x2c)
        }
        0x2c => {
            m.set_s(0x1c, m.c.eax)?;
            m.c.eax = m.r32(m.c.esi)?;
            m.c.ecx = m.c.esi;
            m.call_at(m.c.eax.wrapping_add(0x2c), E + 0x37)
        }
        0x37 => {
            m.c.edi = m.c.eax;
            m.c.eax = m.s(0x1c)?;
            m.test(m.c.eax);
            let none = m.less_or_equal();
            m.set_s(0x18, m.c.edi)?;
            if none {
                return updated(m);
            }
            m.set_s(0x1c, m.c.eax)?;
            filter_shape::<E>(m)
        }
        0x64 => {
            m.set_s(0x30, m.c.eax)?;
            m.c.eax = m.r32(m.c.ebx.wrapping_add(0x10))?;
            m.c.esi = m.xor(m.c.esi, m.c.esi);
            m.test(m.c.eax);
            let empty = m.less_or_equal();
            m.set_s(0x34, m.c.edi)?;
            let mut found = false;
            if !empty {
                m.c.ecx = m.r32(m.c.ebx.wrapping_add(0x0c))?;
                loop {
                    m.cmp(m.r32(m.c.ecx)?, m.c.edi);
                    if m.zf() {
                        found = true;
                        break;
                    }
                    m.c.esi = m.inc(m.c.esi);
                    m.c.ecx = m.add(m.c.ecx, 8);
                    m.cmp(m.c.esi, m.c.eax);
                    if !m.less() {
                        break;
                    }
                }
            }
            if !found {
                m.c.esi = m.or(m.c.esi, u32::MAX);
            }
            m.c.eax = m.s(0x18)?;
            m.c.edi = m.arg(0x10)?;
            m.c.ecx = m.r32(m.c.edi.wrapping_add(4))?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.push(m.c.eax)?;
            m.c.eax = m.s(0x24)?;
            m.push(m.c.eax)?;
            m.c.eax = m.arg(8)?;
            m.push(m.c.eax)?;
            m.c.eax = m.arg(0x0c)?;
            m.push(m.c.eax)?;
            m.push(m.c.edi)?;
            m.c.eax = m.sp(0x3b);
            m.push(m.c.eax)?;
            m.call_at(m.c.edx, E + 0xa9)
        }
        0xa9 => {
            m.cmp8(m.r8(m.c.eax)?);
            let collides = !m.zf();
            m.cmp(m.c.esi, u32::MAX);
            let new = m.zf();
            match (collides, new) {
                (false, true) => next_filtered::<E>(m),
                (false, false) => {
                    m.c.ecx = m.r32(m.c.ebx.wrapping_add(0x0c))?;
                    let entry = m.c.ecx.wrapping_add(m.c.esi.wrapping_mul(8));
                    m.c.ecx = m.r32(entry.wrapping_add(4))?;
                    m.c.edx = m.r32(m.c.ecx)?;
                    m.call_at(m.c.edx.wrapping_add(0x14), E + 0x16a)
                }
                (true, false) => {
                    m.c.eax = m.arg(0x0c)?;
                    m.c.ecx = m.r32(m.c.ebx.wrapping_add(0x0c))?;
                    let entry = m.c.ecx.wrapping_add(m.c.esi.wrapping_mul(8));
                    m.c.ecx = m.r32(entry.wrapping_add(4))?;
                    m.c.edx = m.r32(m.c.ecx)?;
                    m.push(m.c.edi)?;
                    m.push(m.c.eax)?;
                    m.c.eax = m.sp(0x38);
                    m.push(m.c.eax)?;
                    m.call_at(m.c.edx.wrapping_add(0x1c), E + 0x157)
                }
                (true, true) => {
                    m.c.ecx = m.r32(m.c.ebx.wrapping_add(0x14))?;
                    m.c.eax = m.r32(m.c.ebx.wrapping_add(0x10))?;
                    m.c.esi = m.c.ebx.wrapping_add(0x0c);
                    let (size, capacity) = (m.c.eax, m.c.ecx);
                    if at_capacity(m, size, capacity) {
                        m.push(8)?;
                        m.push(m.c.esi)?;
                        return m.call(0x002d_91d0, E + 0xd6);
                    }
                    add_key::<E>(m)
                }
            }
        }
        0xd6 => {
            m.add_esp(8);
            add_key::<E>(m)
        }
        0x100 => {
            m.c.edi = m.c.eax;
            m.c.eax = m.arg(0x0c)?;
            m.c.ecx = m.r32(m.c.eax)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.call_at(m.c.edx.wrapping_add(0x14), E + 0x10c)
        }
        0x10c => {
            m.c.ecx = m.r32(m.c.esi.wrapping_add(4))?;
            m.c.edx = m.r32(m.c.esi)?;
            m.c.edi = m.shl(m.c.edi, 5);
            m.c.edi = m.add(m.c.edi, m.c.eax);
            m.c.eax = m.s(0x28)?;
            m.c.edi = create_entry(m, m.c.eax, m.c.edi)?;
            m.c.eax = m.s(0x2c)?;
            m.push(m.c.eax)?;
            m.c.esi =
                m.c.edx
                    .wrapping_add(m.c.ecx.wrapping_mul(8))
                    .wrapping_sub(8);
            m.c.ecx = m.arg(0x10)?;
            m.c.edx = m.arg(0x0c)?;
            m.push(m.c.ecx)?;
            m.push(m.c.edx)?;
            m.c.eax = m.sp(0x3c);
            m.push(m.c.eax)?;
            m.call(m.c.edi, E + 0x139)
        }
        0x139 => {
            m.add_esp(0x10);
            m.w32(m.c.esi.wrapping_add(4), m.c.eax)?;
            next_filtered::<E>(m)
        }
        0x157 => next_filtered::<E>(m),
        0x16a => {
            m.c.eax = m.r32(m.c.ebx.wrapping_add(0x10))?;
            m.c.eax = m.dec(m.c.eax);
            m.w32(m.c.ebx.wrapping_add(0x10), m.c.eax)?;
            m.c.ecx = m.c.eax;
            m.c.eax = m.r32(m.c.ebx.wrapping_add(0x0c))?;
            let last = m.c.eax.wrapping_add(m.c.ecx.wrapping_mul(8));
            let gone = m.c.eax.wrapping_add(m.c.esi.wrapping_mul(8));
            m.c.edx = m.r32(last)?;
            m.w32(gone, m.c.edx)?;
            m.c.ecx = m.r32(last.wrapping_add(4))?;
            m.w32(gone.wrapping_add(4), m.c.ecx)?;
            next_filtered::<E>(m)
        }
        _ => {
            m.set_s(0x18, m.c.eax)?;
            let left = m.s(0x1c)?;
            let left = m.dec(left);
            m.set_s(0x1c, left)?;
            if m.zf() {
                return updated(m);
            }
            m.c.esi = m.s(0x20)?;
            m.c.edi = m.s(0x18)?;
            filter_shape::<E>(m)
        }
    }
}

fn filter_shape<const E: u32>(m: &mut M) -> Step {
    m.c.edx = m.r32(m.c.esi)?;
    m.c.eax = m.sp(0x40);
    m.push(m.c.eax)?;
    m.push(m.c.edi)?;
    m.c.ecx = m.c.esi;
    m.call_at(m.c.edx.wrapping_add(0x34), E + 0x64)
}

fn add_key<const E: u32>(m: &mut M) -> Step {
    m.c.edx = m.r32(m.c.esi.wrapping_add(4))?;
    m.c.ecx = m.s(0x18)?;
    m.c.edx = m.inc(m.c.edx);
    m.w32(m.c.esi.wrapping_add(4), m.c.edx)?;
    m.c.eax = m.r32(m.c.esi)?;
    let slot = m.c.eax.wrapping_add(m.c.edx.wrapping_mul(8));
    m.w32(slot.wrapping_sub(8), m.c.ecx)?;
    m.c.edx = m.r32(m.c.ebx.wrapping_add(8))?;
    m.c.ecx = m.s(0x30)?;
    m.c.eax = m.r32(m.c.edi)?;
    m.set_s(0x2c, m.c.edx)?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.set_s(0x28, m.c.eax)?;
    m.call_at(m.c.edx.wrapping_add(0x14), E + 0x100)
}

fn next_filtered<const E: u32>(m: &mut M) -> Step {
    m.c.ecx = m.s(0x20)?;
    m.c.eax = m.s(0x18)?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.push(m.c.eax)?;
    m.call_at(m.c.edx.wrapping_add(0x30), E + 0x192)
}

fn updated(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(0x0c)
}

/// The tree agent's `updateShapeCollectionFilter`: swap each pair between a
/// real child agent and the empty one as the filter now says.
pub(super) fn update_tree_filter<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.align_frame()?;
            m.sub_esp(0x124);
            m.push(m.c.ebx)?;
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            m.c.edi = m.arg(0x0c)?;
            m.c.eax = m.r32(m.c.edi)?;
            m.c.esi = m.c.ecx;
            m.c.ecx = m.r32(m.c.eax.wrapping_add(0x0c))?;
            m.c.eax = m.r32(m.c.esi.wrapping_add(0x10))?;
            m.c.ebx = m.xor(m.c.ebx, m.c.ebx);
            m.cmp(m.c.eax, m.c.ebx);
            let none = m.less_or_equal();
            m.set_s(0x18, m.c.ecx)?;
            m.set_s(0x14, m.c.ebx)?;
            if none {
                return filtered(m);
            }
            filter_pair::<E>(m)
        }
        0x48 => {
            m.c.ecx = m.r32(m.c.edi.wrapping_add(8))?;
            m.c.edx = m.r32(m.c.esi.wrapping_add(0x0c))?;
            m.c.edx = m.add(m.c.edx, m.c.ebx);
            m.set_s(0x2c, m.c.edi)?;
            m.c.edi = m.arg(0x10)?;
            m.set_s(0x28, m.c.ecx)?;
            m.c.ecx = m.r32(m.c.edx)?;
            m.set_s(0x24, m.c.ecx)?;
            m.c.ecx = m.r32(m.c.edi.wrapping_add(4))?;
            m.set_s(0x20, m.c.eax)?;
            m.c.edx = m.r32(m.c.edx)?;
            m.c.eax = m.r32(m.c.ecx)?;
            m.push(m.c.edx)?;
            m.c.edx = m.s(0x1c)?;
            m.push(m.c.edx)?;
            m.c.edx = m.arg(0x0c)?;
            m.push(m.c.edx)?;
            m.c.edx = m.arg(8)?;
            m.push(m.c.edx)?;
            m.push(m.c.edi)?;
            m.c.edx = m.sp(0x27);
            m.push(m.c.edx)?;
            m.call_at(m.c.eax, E + 0x82)
        }
        0x82 => {
            m.cmp8(m.r8(m.c.eax)?);
            if m.zf() {
                m.c.ecx = m.r32(m.c.esi.wrapping_add(0x0c))?;
                m.c.edi = m.r32(m.c.ebx.wrapping_add(m.c.ecx).wrapping_add(8))?;
                return m.call(0x0030_1a40, E + 0x10c);
            }
            m.c.eax = m.r32(m.c.esi.wrapping_add(0x0c))?;
            m.c.ecx = m.r32(m.c.ebx.wrapping_add(m.c.eax).wrapping_add(8))?;
            m.set_s(0x0c, m.c.ecx)?;
            m.call(0x0030_1a40, E + 0x97)
        }
        0x97 => {
            m.c.ecx = m.s(0x0c)?;
            m.cmp(m.c.ecx, m.c.eax);
            if !m.zf() {
                m.c.edx = m.r32(m.c.ecx)?;
                m.push(m.c.edi)?;
                m.c.eax = m.sp(0x24);
                m.push(m.c.eax)?;
                m.c.eax = m.arg(8)?;
                m.push(m.c.eax)?;
                return m.call_at(m.c.edx.wrapping_add(0x1c), E + 0xfe);
            }
            m.c.edx = m.r32(m.c.esi.wrapping_add(8))?;
            m.c.ecx = m.arg(8)?;
            m.c.ecx = m.r32(m.c.ecx)?;
            m.c.eax = m.r32(m.c.edi)?;
            m.set_s(0x1c, m.c.edx)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.set_s(0x0c, m.c.eax)?;
            m.call_at(m.c.edx.wrapping_add(0x14), E + 0xb6)
        }
        0xb6 => {
            m.c.ecx = m.s(0x20)?;
            m.c.edi = m.c.eax;
            m.c.eax = m.r32(m.c.ecx)?;
            m.call_at(m.c.eax.wrapping_add(0x14), E + 0xc1)
        }
        0xc1 => {
            m.c.ecx = m.s(0x0c)?;
            m.c.edx = m.s(0x1c)?;
            m.c.edi = m.shl(m.c.edi, 5);
            m.c.edi = m.add(m.c.edi, m.c.eax);
            m.c.eax = create_entry(m, m.c.ecx, m.c.edi)?;
            m.c.ecx = m.arg(0x10)?;
            m.c.edi = m.r32(m.c.esi.wrapping_add(0x0c))?;
            m.push(m.c.edx)?;
            m.push(m.c.ecx)?;
            m.c.ecx = m.arg(8)?;
            m.c.edx = m.sp(0x28);
            m.push(m.c.edx)?;
            m.push(m.c.ecx)?;
            m.c.edi = m.add(m.c.edi, m.c.ebx);
            m.call(m.c.eax, E + 0xea)
        }
        0xea => {
            m.add_esp(0x10);
            swapped::<E>(m)
        }
        0xfe => next_filter_pair::<E>(m),
        0x10c => {
            m.cmp(m.c.edi, m.c.eax);
            if m.zf() {
                return next_filter_pair::<E>(m);
            }
            m.c.edx = m.r32(m.c.edi)?;
            m.c.ecx = m.c.edi;
            m.call_at(m.c.edx.wrapping_add(0x14), E + 0x117)
        }
        0x117 => {
            m.c.edi = m.r32(m.c.esi.wrapping_add(0x0c))?;
            m.c.edi = m.add(m.c.edi, m.c.ebx);
            m.call(0x0030_1a40, E + 0x121)
        }
        _ => swapped::<E>(m),
    }
}

fn filter_pair<const E: u32>(m: &mut M) -> Step {
    m.c.ecx = m.s(0x18)?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.c.eax = m.sp(0x30);
    m.push(m.c.eax)?;
    m.c.eax = m.r32(m.c.esi.wrapping_add(0x0c))?;
    m.c.eax = m.r32(m.c.ebx.wrapping_add(m.c.eax))?;
    m.push(m.c.eax)?;
    m.call_at(m.c.edx.wrapping_add(0x34), E + 0x48)
}

/// `mov [edi+8],eax`, then the next pair.
fn swapped<const E: u32>(m: &mut M) -> Step {
    m.w32(m.c.edi.wrapping_add(8), m.c.eax)?;
    next_filter_pair::<E>(m)
}

fn next_filter_pair<const E: u32>(m: &mut M) -> Step {
    m.c.eax = m.s(0x14)?;
    m.c.ecx = m.r32(m.c.esi.wrapping_add(0x10))?;
    m.c.eax = m.inc(m.c.eax);
    m.c.ebx = m.add(m.c.ebx, 0x0c);
    m.cmp(m.c.eax, m.c.ecx);
    let more = m.less();
    m.set_s(0x14, m.c.eax)?;
    if !more {
        return filtered(m);
    }
    m.c.edi = m.arg(0x0c)?;
    m.c.ecx = m.s(0x18)?;
    filter_pair::<E>(m)
}

fn filtered(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(0x0c)
}
