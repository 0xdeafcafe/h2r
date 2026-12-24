//! The bounding-volume tree agent's refresh of its pairs: collect the shape
//! keys under the swept box, sort them, then keep, create and drop child
//! agents to match. With the flag at [`IN_PLACE`] the pair array is edited
//! where it stands, otherwise a second array is merged and copied back.
//!
//! Stack slots, from ESP after the prologue: `0x2c` the merged array, `0x40`
//! the box, `0x60` the collection, `0x64` the other body, `0x80` the child
//! shape's buffer, `0x180` the key array, `0x39c` the unwind state.

use super::cpu::{M, Step};

const IN_PLACE: u32 = 0x0048_0398;
/// The pointer to the heap object.
const HEAP: u32 = 0x0048_0118;
const SORT: u32 = 0x002e_9360;
const GROW: u32 = 0x002d_9160;
/// Retail's empty child agent.
const NULL_AGENT: u32 = 0x0030_1a40;
const CAPACITY: u32 = 0x7fff_ffff;

pub(super) fn prepare<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => start::<E>(m),
        0x40 => boxed::<E>(m),
        0x94 => {
            m.c.eax = m.s(0x184)?;
            m.cmp(m.c.eax, 1);
            let few = m.less_or_equal();
            m.c.edi = m.r32(m.c.edi.wrapping_add(0x0c))?;
            m.w8(m.sp(0x1c), 0)?;
            if few {
                return sorted::<E>(m);
            }
            m.c.ecx = m.s(0x1c)?;
            m.c.edx = m.s(0x180)?;
            m.push(m.c.ecx)?;
            m.c.eax = m.dec(m.c.eax);
            m.push(m.c.eax)?;
            m.push(0)?;
            m.push(m.c.edx)?;
            m.call(SORT, E + 0xbe)
        }
        0xbe => {
            m.c.eax = m.s(0x194)?;
            m.add_esp(0x10);
            sorted::<E>(m)
        }
        0x15b => {
            removed(m)?;
            kept_step::<E>(m)
        }
        0x261 => {
            m.c.edx = m.s(0x1c)?;
            m.add_esp(0x0c);
            insert::<E>(m)
        }
        0x2e5 => {
            m.set_s(0x64, m.c.eax)?;
            m.c.eax = m.s(0x10)?;
            m.set_s(0x68, m.c.ebx)?;
            m.c.eax = m.r32(m.c.eax)?;
            m.c.ebx = m.arg(0x10)?;
            m.c.ecx = m.r32(m.c.ebx.wrapping_add(4))?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.push(m.c.eax)?;
            m.c.eax = m.s(0x64)?;
            m.push(m.c.eax)?;
            m.c.eax = m.sp(0x6c);
            m.push(m.c.eax)?;
            m.c.eax = m.arg(8)?;
            m.push(m.c.eax)?;
            m.push(m.c.ebx)?;
            m.c.eax = m.sp(0x2b);
            m.push(m.c.eax)?;
            m.call_at(m.c.edx, E + 0x312)
        }
        0x312 => {
            m.cmp8(m.r8(m.c.eax)?);
            if m.zf() {
                return m.call(NULL_AGENT, E + 0x333);
            }
            m.c.ecx = m.s(0x24)?;
            m.c.eax = m.arg(8)?;
            m.push(m.c.ecx)?;
            m.push(m.c.ebx)?;
            m.c.edx = m.sp(0x6c);
            m.push(m.c.edx)?;
            m.push(m.c.eax)?;
            m.call_at(m.bp(0x14), E + 0x329)
        }
        0x329 => {
            m.add_esp(0x10);
            inserted::<E>(m)
        }
        0x333 => inserted::<E>(m),
        0x393 => {
            m.c.eax = m.s(0x194)?;
            m.add_esp(0x10);
            merge::<E>(m)
        }
        0x3cc => {
            m.c.eax = m.s(0x34)?;
            m.c.ecx = m.s(0x184)?;
            m.c.eax = m.and(m.c.eax, CAPACITY);
            m.cmp(m.c.eax, m.c.ecx);
            let room = !m.less();
            m.w8(m.sp(0x39c), 1)?;
            m.c.ebx = m.c.ecx;
            if !room {
                m.c.eax = m.add(m.c.eax, m.c.eax);
                m.cmp(m.c.ecx, m.c.eax);
                if !m.less() {
                    m.c.eax = m.c.ecx;
                }
                m.push(0x0c)?;
                m.push(m.c.eax)?;
                m.c.eax = m.sp(0x34);
                m.push(m.c.eax)?;
                return m.call(GROW, E + 0x3ff);
            }
            merge_pairs::<E>(m)
        }
        0x3ff => {
            m.add_esp(0x0c);
            merge_pairs::<E>(m)
        }
        0x46a => {
            m.c.ecx = m.s(0x18)?;
            m.c.edx = m.arg(0x10)?;
            m.set_s(0x68, m.c.ecx)?;
            m.c.ecx = m.r32(m.c.edx.wrapping_add(4))?;
            m.set_s(0x64, m.c.eax)?;
            m.c.edx = m.r32(m.c.esi)?;
            m.c.eax = m.r32(m.c.ecx)?;
            m.push(m.c.edx)?;
            m.c.edx = m.s(0x64)?;
            m.push(m.c.edx)?;
            m.c.edx = m.sp(0x6c);
            m.push(m.c.edx)?;
            m.c.edx = m.arg(8)?;
            m.push(m.c.edx)?;
            m.c.edx = m.arg(0x10)?;
            m.push(m.c.edx)?;
            m.c.edx = m.sp(0x2b);
            m.push(m.c.edx)?;
            m.call_at(m.c.eax, E + 0x49a)
        }
        0x49a => {
            m.cmp8(m.r8(m.c.eax)?);
            if m.zf() {
                return m.call(NULL_AGENT, E + 0x4cb);
            }
            m.c.eax = m.s(0x1c)?;
            m.c.ecx = m.arg(0x10)?;
            m.push(m.c.eax)?;
            m.c.eax = m.arg(8)?;
            m.push(m.c.ecx)?;
            m.c.edx = m.sp(0x6c);
            m.push(m.c.edx)?;
            m.push(m.c.eax)?;
            m.call_at(m.bp(0x14), E + 0x4b4)
        }
        0x4b4 => {
            m.w32(m.c.ebx.wrapping_add(8), m.c.eax)?;
            m.c.ecx = m.r32(m.c.esi)?;
            m.w32(m.c.ebx, m.c.ecx)?;
            m.add_esp(0x10);
            m.c.ebx = m.add(m.c.ebx, 0x0c);
            m.c.esi = m.add(m.c.esi, 4);
            merge_step::<E>(m)
        }
        0x4cb => {
            m.w32(m.c.ebx.wrapping_add(8), m.c.eax)?;
            m.c.ecx = m.r32(m.c.esi)?;
            m.w32(m.c.ebx, m.c.ecx)?;
            m.c.ebx = m.add(m.c.ebx, 0x0c);
            m.c.esi = m.add(m.c.esi, 4);
            merge_step::<E>(m)
        }
        0x4e8 => {
            m.c.edi = m.add(m.c.edi, 0x0c);
            merge_step::<E>(m)
        }
        0x50e => dropped::<E>(m),
        0x534 => {
            m.set_s(0x64, m.c.eax)?;
            m.set_s(0x68, m.c.edi)?;
            m.c.eax = m.r32(m.c.esi)?;
            m.c.edi = m.arg(0x10)?;
            m.c.ecx = m.r32(m.c.edi.wrapping_add(4))?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.push(m.c.eax)?;
            m.c.eax = m.s(0x64)?;
            m.push(m.c.eax)?;
            m.c.eax = m.sp(0x6c);
            m.push(m.c.eax)?;
            m.c.eax = m.arg(8)?;
            m.push(m.c.eax)?;
            m.push(m.c.edi)?;
            m.c.eax = m.sp(0x2b);
            m.push(m.c.eax)?;
            m.call_at(m.c.edx, E + 0x55d)
        }
        0x55d => {
            m.cmp8(m.r8(m.c.eax)?);
            if m.zf() {
                return m.call(NULL_AGENT, E + 0x57e);
            }
            m.c.ecx = m.s(0x1c)?;
            m.c.eax = m.arg(8)?;
            m.push(m.c.ecx)?;
            m.push(m.c.edi)?;
            m.c.edx = m.sp(0x6c);
            m.push(m.c.edx)?;
            m.push(m.c.eax)?;
            m.call_at(m.bp(0x14), E + 0x574)
        }
        0x574 => {
            m.add_esp(0x10);
            appended::<E>(m)
        }
        0x57e => appended::<E>(m),
        0x5c5 => allocate::<E>(m),
        0x5dd => {
            m.c.edx = m.s(0x30)?;
            m.w32(m.c.esi.wrapping_add(0x0c), m.c.eax)?;
            m.w32(m.c.esi.wrapping_add(0x14), m.c.edx)?;
            copy_back::<E>(m)
        }
        0x625 => {
            m.c.ecx = m.s(0x180)?;
            release::<E>(m)
        }
        _ => finish(m),
    }
}

fn start<const E: u32>(m: &mut M) -> Step {
    m.align_frame()?;
    m.seh(0x0037_45d6)?;
    m.sub_esp(0x388);
    m.push(m.c.ebx)?;
    m.c.ebx = m.arg(8)?;
    m.push(m.c.esi)?;
    m.push(m.c.edi)?;
    m.c.edi = m.arg(0x0c)?;
    m.c.esi = m.c.ecx;
    m.c.ecx = m.arg(0x10)?;
    m.c.eax = m.sp(0x40);
    m.push(m.c.eax)?;
    m.push(m.c.ecx)?;
    m.push(m.c.edi)?;
    m.push(m.c.ebx)?;
    m.set_s(0x34, m.c.esi)?;
    m.call(0x002e_9140, E + 0x40)
}

/// Keep the box, then ask the tree for the keys under it.
fn boxed<const E: u32>(m: &mut M) -> Step {
    m.load(0, m.sp(0x50))?;
    m.at(E + 0x45);
    m.store(m.c.esi.wrapping_add(0x20), 0)?;
    m.load(0, m.sp(0x60))?;
    m.c.edx = m.sp(0x19c);
    m.c.eax = m.xor(m.c.eax, m.c.eax);
    m.store(m.c.esi.wrapping_add(0x30), 0)?;
    m.c.edi = m.r32(m.c.edi)?;
    m.add_esp(0x10);
    m.set_s(0x180, m.c.edx)?;
    m.set_s(0x184, m.c.eax)?;
    m.set_s(0x188, 0x8000_0080)?;
    m.c.ecx = m.sp(0x180);
    m.push(m.c.ecx)?;
    m.c.edx = m.sp(0x44);
    m.set_s(0x3a0, m.c.eax)?;
    m.c.eax = m.r32(m.c.edi)?;
    m.push(m.c.edx)?;
    m.c.ecx = m.c.edi;
    m.call_at(m.c.eax.wrapping_add(0x30), E + 0x94)
}

fn sorted<const E: u32>(m: &mut M) -> Step {
    m.c.ecx = m.r32(m.c.ebx.wrapping_add(8))?;
    m.set_s(0x6c, m.c.ecx)?;
    m.c.ecx = m.c.ecx & !0xff | u32::from(m.r8(IN_PLACE)?);
    m.test8(m.c.ecx as u8);
    m.set_s(0x70, m.c.ebx)?;
    m.set_s(0x60, m.c.edi)?;
    if m.zf() {
        return sort_again::<E>(m);
    }
    m.c.edx = m.r32(m.c.esi.wrapping_add(8))?;
    m.c.eax = m.r32(m.c.esi.wrapping_add(0x10))?;
    m.c.edi = m.r32(m.c.esi.wrapping_add(0x0c))?;
    m.c.ecx = m.s(0x180)?;
    m.c.esi = m.add(m.c.esi, 0x0c);
    m.c.eax = m.c.eax.wrapping_add(m.c.eax.wrapping_mul(2));
    m.set_s(0x24, m.c.edx)?;
    m.c.edx = m.c.edi.wrapping_add(m.c.eax.wrapping_mul(4));
    m.cmp(m.c.edi, m.c.edx);
    let empty = m.zf();
    m.c.eax = m.s(0x184)?;
    m.c.eax = m.c.ecx.wrapping_add(m.c.eax.wrapping_mul(4));
    m.set_s(0x20, m.c.edx)?;
    m.c.ebx = m.c.ecx;
    m.set_s(0x1c, m.c.eax)?;
    if empty {
        inserts::<E>(m)
    } else {
        prune::<E>(m)
    }
}

/// In place, first pass: drop each pair whose key is gone. EDI is the pair,
/// EBX the key expected next.
fn prune<const E: u32>(m: &mut M) -> Step {
    loop {
        m.cmp(m.c.ebx, m.c.eax);
        let mut next = false;
        if !m.zf() {
            m.c.edx = m.r32(m.c.edi)?;
            m.cmp(m.c.edx, m.r32(m.c.ebx)?);
            if m.zf() {
                m.c.ebx = m.add(m.c.ebx, 4);
                next = true;
            }
        }
        if !next {
            m.cmp(m.c.ecx, m.c.eax);
            m.c.ebx = m.c.ecx;
            let none = m.zf();
            m.set_s(0x10, m.c.ebx)?;
            let mut found = false;
            if !none {
                m.c.edx = m.r32(m.c.edi)?;
                loop {
                    m.cmp(m.c.edx, m.r32(m.c.ebx)?);
                    if m.zf() {
                        found = true;
                        break;
                    }
                    m.c.ebx = m.add(m.c.ebx, 4);
                    m.cmp(m.c.ebx, m.c.eax);
                    if m.zf() {
                        break;
                    }
                }
                if !found {
                    m.set_s(0x10, m.c.ebx)?;
                }
            }
            if !found {
                m.c.ecx = m.r32(m.c.edi.wrapping_add(8))?;
                m.c.eax = m.r32(m.c.ecx)?;
                return m.call_at(m.c.eax.wrapping_add(0x14), E + 0x15b);
            }
            m.set_s(0x10, m.c.ebx)?;
            m.c.ebx = m.add(m.c.ebx, 4);
        }
        if !advance(m)? {
            return inserts::<E>(m);
        }
    }
}

/// Step to the next pair; false at the end.
fn advance(m: &mut M) -> super::cpu::Fault<bool> {
    m.c.edx = m.s(0x20)?;
    m.c.edi = m.add(m.c.edi, 0x0c);
    m.cmp(m.c.edi, m.c.edx);
    Ok(!m.zf())
}

/// Close the gap a destroyed pair leaves, stepping EDI and the end back.
fn removed(m: &mut M) -> super::cpu::Fault {
    m.c.ecx = m.r32(m.c.esi.wrapping_add(4))?;
    m.c.eax = m.r32(m.c.esi)?;
    m.c.ecx = m.dec(m.c.ecx);
    m.w32(m.c.esi.wrapping_add(4), m.c.ecx)?;
    m.c.ecx = m.c.edi;
    m.c.ecx = m.sub(m.c.ecx, m.c.eax);
    // The offset divided by twelve.
    m.c.eax = 0x2aaa_aaab;
    m.imul_wide(m.c.ecx);
    m.c.ecx = m.r32(m.c.esi.wrapping_add(4))?;
    m.c.edx = m.sar(m.c.edx, 1);
    m.c.eax = m.c.edx;
    m.c.eax = m.shr(m.c.eax, 31);
    m.c.eax = m.add(m.c.eax, m.c.edx);
    m.cmp(m.c.eax, m.c.ecx);
    if m.less() {
        m.c.ecx = m.c.eax.wrapping_add(m.c.eax.wrapping_mul(2));
        m.c.ecx = m.shl(m.c.ecx, 2);
        m.set_s(0x18, m.c.ecx)?;
        loop {
            m.c.edx = m.r32(m.c.esi)?;
            m.c.ecx = m.add(m.c.ecx, m.c.edx);
            m.c.edx = m.c.ecx.wrapping_add(0x0c);
            m.c.ebx = m.r32(m.c.edx)?;
            m.w32(m.c.ecx, m.c.ebx)?;
            m.c.ebx = m.r32(m.c.edx.wrapping_add(4))?;
            m.w32(m.c.ecx.wrapping_add(4), m.c.ebx)?;
            m.c.edx = m.r32(m.c.edx.wrapping_add(8))?;
            m.w32(m.c.ecx.wrapping_add(8), m.c.edx)?;
            m.c.ecx = m.s(0x18)?;
            m.c.edx = m.r32(m.c.esi.wrapping_add(4))?;
            m.c.eax = m.inc(m.c.eax);
            m.c.ecx = m.add(m.c.ecx, 0x0c);
            m.cmp(m.c.eax, m.c.edx);
            m.set_s(0x18, m.c.ecx)?;
            if !m.less() {
                break;
            }
        }
        m.c.ebx = m.s(0x10)?;
    }
    m.c.eax = m.s(0x20)?;
    m.c.ecx = m.s(0x180)?;
    m.c.edi = m.sub(m.c.edi, 0x0c);
    m.c.eax = m.sub(m.c.eax, 0x0c);
    m.set_s(0x20, m.c.eax)?;
    m.c.eax = m.s(0x1c)?;
    Ok(())
}

fn kept_step<const E: u32>(m: &mut M) -> Step {
    if advance(m)? {
        prune::<E>(m)
    } else {
        inserts::<E>(m)
    }
}

/// In place, second pass: the keys and pairs differ only by new keys.
fn inserts<const E: u32>(m: &mut M) -> Step {
    m.c.eax = m.r32(m.c.esi.wrapping_add(4))?;
    m.cmp(m.s(0x184)?, m.c.eax);
    if m.zf() {
        return release::<E>(m);
    }
    m.c.edi = m.r32(m.c.esi)?;
    m.c.ebx = m.s(0x184)?;
    m.c.edx = m.c.eax.wrapping_add(m.c.eax.wrapping_mul(2));
    m.c.edx = m.c.edi.wrapping_add(m.c.edx.wrapping_mul(4));
    m.c.ebx = m.c.ecx.wrapping_add(m.c.ebx.wrapping_mul(4));
    m.cmp(m.c.ecx, m.c.ebx);
    let none = m.zf();
    m.set_s(0x18, m.c.edx)?;
    m.c.edx = m.c.ecx;
    m.set_s(0x10, m.c.edx)?;
    m.set_s(0x28, m.c.ebx)?;
    if none {
        release::<E>(m)
    } else {
        insert_scan::<E>(m)
    }
}

/// EDX walks the keys, EDI the pairs.
fn insert_scan<const E: u32>(m: &mut M) -> Step {
    loop {
        m.cmp(m.c.edi, m.s(0x18)?);
        if !m.zf() {
            m.c.ebx = m.r32(m.c.edi)?;
            m.cmp(m.c.ebx, m.r32(m.c.edx)?);
            if m.zf() {
                m.c.ebx = m.s(0x28)?;
                if !next_wanted(m)? {
                    return release::<E>(m);
                }
                continue;
            }
        }
        m.c.edi = m.c.edx;
        m.c.edi = m.sub(m.c.edi, m.c.ecx);
        m.c.ebx = m.c.eax.wrapping_add(1);
        m.c.edi = m.sar(m.c.edi, 2);
        m.c.eax = m.sub(m.c.eax, m.c.edi);
        m.set_s(0x1c, m.c.eax)?;
        m.c.eax = m.r32(m.c.esi.wrapping_add(8))?;
        m.c.eax = m.and(m.c.eax, CAPACITY);
        m.cmp(m.c.eax, m.c.ebx);
        let room = !m.less();
        m.set_s(0x20, m.c.ebx)?;
        if !room {
            m.c.eax = m.add(m.c.eax, m.c.eax);
            m.cmp(m.c.ebx, m.c.eax);
            if !m.less() {
                m.c.eax = m.c.ebx;
            }
            m.push(0x0c)?;
            m.push(m.c.eax)?;
            m.push(m.c.esi)?;
            return m.call(GROW, E + 0x261);
        }
        return insert::<E>(m);
    }
}

fn next_wanted(m: &mut M) -> super::cpu::Fault<bool> {
    m.c.edx = m.add(m.c.edx, 4);
    m.c.edi = m.add(m.c.edi, 0x0c);
    m.cmp(m.c.edx, m.c.ebx);
    m.set_s(0x10, m.c.edx)?;
    Ok(!m.zf())
}

/// Shift the later pairs up and ask for the new key's shape.
fn insert<const E: u32>(m: &mut M) -> Step {
    m.c.ecx = m.r32(m.c.esi)?;
    m.c.eax = m.c.edi.wrapping_add(m.c.edi.wrapping_mul(2));
    m.c.eax = m.shl(m.c.eax, 2);
    m.c.edi = m.c.ecx.wrapping_add(m.c.eax);
    m.c.ecx = m.s(0x1c)?;
    m.c.ecx = m.dec(m.c.ecx);
    if !m.sf() {
        m.c.ebx = m.c.edi.wrapping_add(0x0c);
        m.c.edx = m.c.ecx.wrapping_add(m.c.ecx.wrapping_mul(2));
        m.c.edi = m.sub(m.c.edi, m.c.ebx);
        m.c.ecx = m.inc(m.c.ecx);
        m.c.edx = m.c.ebx.wrapping_add(m.c.edx.wrapping_mul(4));
        m.set_s(0x1c, m.c.edi)?;
        m.set_s(0x18, m.c.ecx)?;
        loop {
            m.c.edi = m.add(m.c.edi, m.c.edx);
            m.c.ebx = m.r32(m.c.edi)?;
            m.c.ecx = m.c.edx;
            m.w32(m.c.ecx, m.c.ebx)?;
            m.c.ebx = m.r32(m.c.edi.wrapping_add(4))?;
            m.w32(m.c.ecx.wrapping_add(4), m.c.ebx)?;
            m.c.edi = m.r32(m.c.edi.wrapping_add(8))?;
            m.w32(m.c.ecx.wrapping_add(8), m.c.edi)?;
            m.c.ecx = m.s(0x18)?;
            m.c.edx = m.sub(m.c.edx, 0x0c);
            m.c.ecx = m.dec(m.c.ecx);
            m.set_s(0x18, m.c.ecx)?;
            if m.zf() {
                break;
            }
            m.c.edi = m.s(0x1c)?;
        }
        m.c.ebx = m.s(0x20)?;
        m.c.edx = m.s(0x10)?;
    }
    m.c.edi = m.r32(m.c.esi)?;
    m.c.ecx = m.s(0x60)?;
    m.c.edi = m.add(m.c.edi, m.c.eax);
    m.w32(m.c.esi.wrapping_add(4), m.c.ebx)?;
    m.c.ebx = m.r32(m.c.edx)?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.c.eax = m.sp(0x80);
    m.push(m.c.eax)?;
    m.push(m.c.ebx)?;
    m.call_at(m.c.edx.wrapping_add(0x34), E + 0x2e5)
}

/// Store the new pair and resume the scan.
fn inserted<const E: u32>(m: &mut M) -> Step {
    m.c.ecx = m.s(0x10)?;
    m.w32(m.c.edi.wrapping_add(8), m.c.eax)?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.w32(m.c.edi, m.c.edx)?;
    m.c.eax = m.r32(m.c.esi.wrapping_add(4))?;
    m.c.edx = m.r32(m.c.esi)?;
    m.c.ecx = m.c.eax.wrapping_add(m.c.eax.wrapping_mul(2));
    m.c.ecx = m.c.edx.wrapping_add(m.c.ecx.wrapping_mul(4));
    m.c.edx = m.s(0x10)?;
    m.set_s(0x18, m.c.ecx)?;
    m.c.ecx = m.s(0x180)?;
    m.c.ebx = m.s(0x28)?;
    if next_wanted(m)? {
        insert_scan::<E>(m)
    } else {
        release::<E>(m)
    }
}

fn sort_again<const E: u32>(m: &mut M) -> Step {
    m.cmp(m.c.eax, 1);
    let few = m.less_or_equal();
    m.w8(m.sp(0x28), 0)?;
    if few {
        return merge::<E>(m);
    }
    m.c.edx = m.s(0x28)?;
    m.push(m.c.edx)?;
    m.c.eax = m.dec(m.c.eax);
    m.push(m.c.eax)?;
    m.c.eax = m.s(0x188)?;
    m.push(0)?;
    m.push(m.c.eax)?;
    m.call(SORT, E + 0x393)
}

fn merge<const E: u32>(m: &mut M) -> Step {
    m.c.ecx = m.r32(m.c.esi.wrapping_add(8))?;
    m.c.edi = m.r32(m.c.esi.wrapping_add(0x0c))?;
    m.c.esi = m.r32(m.c.esi.wrapping_add(0x10))?;
    m.c.edx = m.c.esi.wrapping_add(m.c.esi.wrapping_mul(2));
    m.c.esi = m.s(0x180)?;
    m.set_s(0x1c, m.c.ecx)?;
    m.c.ecx = m.c.edi.wrapping_add(m.c.edx.wrapping_mul(4));
    m.set_s(0x20, m.c.ecx)?;
    m.c.edx = m.c.esi.wrapping_add(m.c.eax.wrapping_mul(4));
    m.push(m.c.eax)?;
    m.c.ecx = m.sp(0x30);
    m.set_s(0x14, m.c.edx)?;
    m.call(0x002e_93e0, E + 0x3cc)
}

fn merge_pairs<const E: u32>(m: &mut M) -> Step {
    m.c.eax = m.s(0x20)?;
    m.cmp(m.c.edi, m.c.eax);
    let none = m.zf();
    m.set_s(0x30, m.c.ebx)?;
    m.c.ebx = m.s(0x2c)?;
    if none {
        drain::<E>(m)
    } else {
        merge_scan::<E>(m)
    }
}

/// ESI walks the keys, EDI the old pairs, EBX the merged ones.
fn merge_scan<const E: u32>(m: &mut M) -> Step {
    loop {
        m.cmp(m.c.esi, m.s(0x10)?);
        if m.zf() {
            m.cmp(m.c.edi, m.c.eax);
            if m.zf() {
                return drain::<E>(m);
            }
            return drop_rest::<E>(m);
        }
        m.c.eax = m.r32(m.c.esi)?;
        m.c.ecx = m.r32(m.c.edi)?;
        m.cmp(m.c.eax, m.c.ecx);
        let (same, lower) = (m.zf(), m.below());
        m.set_s(0x18, m.c.eax)?;
        if same {
            m.c.ecx = m.c.edi;
            m.c.eax = m.r32(m.c.ecx)?;
            m.c.edx = m.c.ebx;
            m.w32(m.c.edx, m.c.eax)?;
            m.c.eax = m.r32(m.c.ecx.wrapping_add(4))?;
            m.w32(m.c.edx.wrapping_add(4), m.c.eax)?;
            m.c.ecx = m.r32(m.c.ecx.wrapping_add(8))?;
            m.c.ebx = m.add(m.c.ebx, 0x0c);
            m.c.edi = m.add(m.c.edi, 0x0c);
            m.w32(m.c.edx.wrapping_add(8), m.c.ecx)?;
            m.c.esi = m.add(m.c.esi, 4);
        } else if lower {
            m.c.ecx = m.s(0x60)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.c.eax = m.sp(0x80);
            m.push(m.c.eax)?;
            m.c.eax = m.s(0x1c)?;
            m.push(m.c.eax)?;
            return m.call_at(m.c.edx.wrapping_add(0x34), E + 0x46a);
        } else {
            m.c.eax = m.r32(m.c.edi.wrapping_add(8))?;
            m.test(m.c.eax);
            if !m.zf() {
                m.c.ecx = m.c.eax;
                m.c.edx = m.r32(m.c.ecx)?;
                return m.call_at(m.c.edx.wrapping_add(0x14), E + 0x4e8);
            }
            m.c.edi = m.add(m.c.edi, 0x0c);
        }
        m.c.eax = m.s(0x20)?;
        m.cmp(m.c.edi, m.c.eax);
        if m.zf() {
            return drain::<E>(m);
        }
    }
}

fn merge_step<const E: u32>(m: &mut M) -> Step {
    m.c.eax = m.s(0x20)?;
    m.cmp(m.c.edi, m.c.eax);
    if m.zf() {
        drain::<E>(m)
    } else {
        merge_scan::<E>(m)
    }
}

/// The keys ran out: destroy the remaining old pairs' agents.
fn drop_rest<const E: u32>(m: &mut M) -> Step {
    loop {
        m.c.eax = m.r32(m.c.edi.wrapping_add(8))?;
        m.test(m.c.eax);
        if !m.zf() {
            m.c.ecx = m.c.eax;
            m.c.eax = m.r32(m.c.ecx)?;
            return m.call_at(m.c.eax.wrapping_add(0x14), E + 0x50e);
        }
        if !dropped_step(m)? {
            return drain::<E>(m);
        }
    }
}

fn dropped_step(m: &mut M) -> super::cpu::Fault<bool> {
    m.c.eax = m.s(0x20)?;
    m.c.edi = m.add(m.c.edi, 0x0c);
    m.cmp(m.c.edi, m.c.eax);
    Ok(!m.zf())
}

fn dropped<const E: u32>(m: &mut M) -> Step {
    if dropped_step(m)? {
        drop_rest::<E>(m)
    } else {
        drain::<E>(m)
    }
}

/// The old pairs ran out: every remaining key is new.
fn drain<const E: u32>(m: &mut M) -> Step {
    m.cmp(m.c.esi, m.s(0x10)?);
    if m.zf() {
        store_merged::<E>(m)
    } else {
        append::<E>(m)
    }
}

fn append<const E: u32>(m: &mut M) -> Step {
    m.c.edi = m.r32(m.c.esi)?;
    m.c.ecx = m.s(0x60)?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.c.eax = m.sp(0x80);
    m.push(m.c.eax)?;
    m.push(m.c.edi)?;
    m.call_at(m.c.edx.wrapping_add(0x34), E + 0x534)
}

fn appended<const E: u32>(m: &mut M) -> Step {
    m.w32(m.c.ebx.wrapping_add(8), m.c.eax)?;
    m.c.ecx = m.r32(m.c.esi)?;
    m.c.eax = m.s(0x10)?;
    m.w32(m.c.ebx, m.c.ecx)?;
    m.c.esi = m.add(m.c.esi, 4);
    m.c.ebx = m.add(m.c.ebx, 0x0c);
    m.cmp(m.c.esi, m.c.eax);
    if m.zf() {
        store_merged::<E>(m)
    } else {
        append::<E>(m)
    }
}

/// Make the agent's array hold the merged pairs, reallocating if short.
fn store_merged<const E: u32>(m: &mut M) -> Step {
    m.c.esi = m.s(0x24)?;
    m.c.ecx = m.r32(m.c.esi.wrapping_add(0x14))?;
    m.c.edx = m.s(0x30)?;
    m.c.eax = m.c.ecx;
    m.c.eax = m.and(m.c.eax, CAPACITY);
    m.cmp(m.c.eax, m.c.edx);
    if !m.less() {
        return copy_back::<E>(m);
    }
    m.test(m.c.ecx);
    if m.sf() {
        return allocate::<E>(m);
    }
    m.c.edx = m.r32(m.c.esi.wrapping_add(0x0c))?;
    m.c.ecx = m.r32(HEAP)?;
    m.c.edi = m.r32(m.c.ecx)?;
    m.c.eax = m.c.eax.wrapping_add(m.c.eax.wrapping_mul(2));
    m.push(0x12)?;
    m.c.eax = m.shl(m.c.eax, 2);
    m.push(m.c.eax)?;
    m.push(m.c.edx)?;
    m.call_at(m.c.edi.wrapping_add(0x14), E + 0x5c5)
}

fn allocate<const E: u32>(m: &mut M) -> Step {
    m.c.eax = m.s(0x30)?;
    m.c.ecx = m.r32(HEAP)?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.c.eax = m.c.eax.wrapping_add(m.c.eax.wrapping_mul(2));
    m.push(0x12)?;
    m.c.eax = m.shl(m.c.eax, 2);
    m.push(m.c.eax)?;
    m.call_at(m.c.edx.wrapping_add(0x10), E + 0x5dd)
}

fn copy_back<const E: u32>(m: &mut M) -> Step {
    m.test(m.c.edx);
    let none = m.less_or_equal();
    m.w32(m.c.esi.wrapping_add(0x10), m.c.edx)?;
    m.c.esi = m.r32(m.c.esi.wrapping_add(0x0c))?;
    if !none {
        m.c.eax = m.s(0x2c)?;
        m.c.ecx = m.c.esi;
        loop {
            m.c.esi = m.c.eax;
            m.c.ebx = m.r32(m.c.esi)?;
            m.c.edi = m.c.ecx;
            m.w32(m.c.edi, m.c.ebx)?;
            m.c.ebx = m.r32(m.c.esi.wrapping_add(4))?;
            m.w32(m.c.edi.wrapping_add(4), m.c.ebx)?;
            m.c.esi = m.r32(m.c.esi.wrapping_add(8))?;
            m.c.eax = m.add(m.c.eax, 0x0c);
            m.c.ecx = m.add(m.c.ecx, 0x0c);
            m.c.edx = m.dec(m.c.edx);
            m.w32(m.c.edi.wrapping_add(8), m.c.esi)?;
            if m.zf() {
                break;
            }
        }
    }
    m.c.ecx = m.sp(0x2c);
    m.w8(m.sp(0x39c), 0)?;
    m.call(0x002e_9480, E + 0x625)
}

/// Free the key array if the heap holds it, and return.
fn release<const E: u32>(m: &mut M) -> Step {
    m.c.eax = m.s(0x188)?;
    m.test(m.c.eax);
    let borrowed = m.sf();
    m.set_s(0x39c, u32::MAX)?;
    if borrowed {
        return finish(m);
    }
    m.c.edx = m.r32(HEAP)?;
    m.c.esi = m.r32(m.c.edx)?;
    m.c.eax = m.and(m.c.eax, CAPACITY);
    m.push(0x12)?;
    m.c.eax = m.shl(m.c.eax, 2);
    m.push(m.c.eax)?;
    m.push(m.c.ecx)?;
    m.c.ecx = m.c.edx;
    m.call_at(m.c.esi.wrapping_add(0x14), E + 0x65b)
}

fn finish(m: &mut M) -> Step {
    m.c.ecx = m.s(0x394)?;
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.unlink()?;
    m.c.ebx = m.pop()?;
    m.leave(0x10)
}
