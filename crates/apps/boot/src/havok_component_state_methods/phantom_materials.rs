//! Entities entering and leaving a phantom's material: a list of eight-byte
//! records at `[component+0x94]`, one per material with a count at `+2`.

use super::*;

/// The body data table phantom shapes index.
const BODIES: u32 = 0x51e9b8;

/// The object's physics material definition for body `body`, into the
/// registers the original walks it with. EAX holds the object handle.
fn material(m: &mut M) -> Fault {
    m.c.ecx = m.r32(OBJECTS)?;
    m.c.ecx = m.r32(m.c.ecx.wrapping_add(0x44))?;
    m.c.eax = m.and(m.c.eax, 0xffff);
    m.c.eax = M::lea_scaled(m.c.eax, 2);
    m.c.eax = m.r32(
        m.c.ecx
            .wrapping_add(m.c.eax.wrapping_mul(4))
            .wrapping_add(8),
    )?;
    m.c.ecx = m.r32(m.c.eax)?;
    m.c.eax = m.r32(TAGS)?;
    // The object, its model, collision model and physics model tags.
    for field in [0x38, 0x24] {
        tag(m)?;
        m.c.ecx = m.r32(m.c.ecx.wrapping_add(field))?;
    }
    Ok(())
}

/// The data of the tag ECX names, into ECX.
fn tag(m: &mut M) -> Fault {
    m.c.ecx = m.and(m.c.ecx, 0xffff);
    m.c.ecx = m.shl(m.c.ecx, 4);
    m.c.ecx = m.r32(m.c.ecx.wrapping_add(m.c.eax).wrapping_add(8))?;
    Ok(())
}

pub(super) fn entered_phantom_material(pc: u32, m: &mut M) -> Step {
    match pc {
        0x1d1e40 => {
            if !materials_of(m)? {
                return entered(m);
            }
            m.c.eax = m.c.ebx;
            m.c.edx = m.c.esi;
            m.call(0x1d1d00, 0x1d1eb7)
        }
        0x1d1eb7 => {
            m.test8(m.c.eax);
            if m.zf() {
                return entered(m);
            }
            m.c.edx = m.r32(BODIES)?;
            m.c.esi = m.and(m.c.esi, 0xffff);
            m.c.eax = m.c.esi;
            m.c.esi = m.s(0x18)?;
            m.c.ecx = M::lea_scaled(m.c.eax, 4);
            m.c.eax = m.r32(m.c.edx.wrapping_add(0x44))?;
            m.c.ecx = m.shl(m.c.ecx, 5);
            m.c.ebp = m.r32(m.c.ecx.wrapping_add(m.c.eax).wrapping_add(8))?;
            m.c.eax = m.r32(m.c.esi.wrapping_add(0x94))?;
            m.test(m.c.eax);
            if !m.zf() {
                return search(m);
            }
            m.c.ecx = m.r32(MEMORY)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.push(0x12)?;
            m.push(0x0c)?;
            m.call_at(m.c.edx.wrapping_add(0x10), 0x1d1ef7)
        }
        0x1d1ef7 => {
            m.test(m.c.eax);
            if m.zf() {
                m.c.eax = m.zero();
            } else {
                m.w32(m.c.eax, 0)?;
                m.w32(m.c.eax.wrapping_add(4), 0)?;
                m.w32(m.c.eax.wrapping_add(8), 0x8000_0000)?;
            }
            m.w32(m.c.esi.wrapping_add(0x94), m.c.eax)?;
            search(m)
        }
        _ => {
            m.c.esp = m.add(m.c.esp, 8);
            push_record(m)
        }
    }
}

/// The phantom's and entity's property values; false when there is nothing
/// to record.
fn materials_of(m: &mut M) -> Fault<bool> {
    m.push(m.c.ecx)?;
    m.push(m.c.ebx)?;
    m.c.ebx = m.s(0x14)?;
    m.push(m.c.ebp)?;
    m.push(m.c.esi)?;
    m.push(m.c.edi)?;
    m.c.edi = m.c.eax;
    m.c.eax = m.r32(m.c.edi.wrapping_add(0x34))?;
    m.c.edx = m.zero();
    let mut found = false;
    if m.positive(m.c.eax) {
        m.c.ebp = m.r32(m.c.edi.wrapping_add(0x30))?;
        m.c.esi = m.c.ebp;
        let count = m.c.eax;
        found = find_property(m, 0x2001, ESI, EDX, |_| Ok(count))?;
    }
    if found {
        let at = m.c.ebp.wrapping_add(m.c.edx.wrapping_mul(8));
        m.c.esi = m.r32(at.wrapping_add(4))?;
    } else {
        m.c.esi = m.zero();
    }
    m.c.edx = m.zero();
    let mut found = false;
    if m.positive(m.c.eax) {
        m.c.ebp = m.r32(m.c.edi.wrapping_add(0x30))?;
        m.c.edi = m.c.ebp;
        let count = m.c.eax;
        found = find_property(m, 0x2002, EDI, EDX, |_| Ok(count))?;
    }
    if found {
        let at = m.c.ebp.wrapping_add(m.c.edx.wrapping_mul(8));
        m.c.eax = m.r32(at.wrapping_add(4))?;
        m.set_s(0x10, m.c.eax)?;
    } else {
        m.set_s(0x10, 0)?;
    }
    m.cmp(m.c.esi, u32::MAX);
    if m.zf() {
        return Ok(false);
    }
    m.cmp(m.c.esi, m.c.ecx);
    Ok(!m.zf())
}

/// Count an existing record, or append one.
fn search(m: &mut M) -> Step {
    m.c.edi = m.r32(m.c.esi.wrapping_add(0x94))?;
    m.c.edx = m.r32(m.c.edi.wrapping_add(4))?;
    m.c.ecx = m.zero();
    if m.positive(m.c.edx) {
        m.c.eax = m.r32(m.c.edi)?;
        loop {
            if same_record(m)? {
                return count_record(m);
            }
            m.c.ecx = m.inc(m.c.ecx);
            m.c.eax = m.add(m.c.eax, 8);
            let len = m.r32(m.c.edi.wrapping_add(4))?;
            m.cmp(m.c.ecx, len);
            if !m.less() {
                break;
            }
        }
    }
    m.c.eax = m.r32(m.c.esi.wrapping_add(8))?;
    material(m)?;
    m.c.ecx = m.and(m.c.ecx, 0xffff);
    m.c.ecx = m.shl(m.c.ecx, 4);
    m.c.eax = m.r32(m.c.ecx.wrapping_add(m.c.eax).wrapping_add(8))?;
    m.c.esi = m.r32(m.c.eax.wrapping_add(0x44))?;
    m.c.ecx = M::lea_scaled(m.c.ebx, 2);
    m.c.esi = m.r16s(
        m.c.esi
            .wrapping_add(m.c.ecx.wrapping_mul(4))
            .wrapping_add(8),
    )?;
    m.c.ecx = m.r32(m.c.eax.wrapping_add(0x2c))?;
    m.c.esi = {
        let index = m.c.esi;
        crate::callback_abi::imul(m.c, index, 0x68)
    };
    m.c.eax = m.r32(m.c.edi.wrapping_add(8))?;
    m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
    m.c.esi = m.add(m.c.esi, m.c.ecx);
    m.cmp(m.c.edx, m.c.eax);
    if m.zf() {
        m.push(8)?;
        m.push(m.c.edi)?;
        return m.call(0x2d91d0, 0x1d1fea);
    }
    push_record(m)
}

/// Whether the record at EAX is this shape, material and body. A body that
/// differs after the first field reloads ESI and EBX.
fn same_record(m: &mut M) -> Fault<bool> {
    let shape = m.r32(m.c.eax.wrapping_add(4))?;
    m.cmp(shape, m.c.ebp);
    if !m.zf() {
        return Ok(false);
    }
    for (field, slot) in [(3, 0x1c), (1, 0x10), (0, 0x20)] {
        m.c.esi = m.r8s(m.c.eax.wrapping_add(field))?;
        let wanted = m.s(slot)?;
        m.cmp(m.c.esi, wanted);
        if field == 0 && m.zf() {
            return Ok(true);
        }
        if !m.zf() {
            break;
        }
    }
    m.c.ebx = m.s(0x20)?;
    m.c.esi = m.s(0x18)?;
    Ok(false)
}

fn push_record(m: &mut M) -> Step {
    m.c.ecx = m.r32(m.c.edi.wrapping_add(4))?;
    m.c.edx = m.r32(m.c.edi)?;
    m.c.eax = m.c.edx.wrapping_add(m.c.ecx.wrapping_mul(8));
    m.c.edx = low8(m.c.edx, m.r8(m.sp(0x10))?);
    m.c.ecx = m.inc(m.c.ecx);
    m.w32(m.c.edi.wrapping_add(4), m.c.ecx)?;
    m.c.ecx = low8(m.c.ecx, m.r8(m.sp(0x1c))?);
    m.w8(m.c.eax.wrapping_add(3), m.c.ecx)?;
    m.w8(m.c.eax, m.c.ebx)?;
    m.w8(m.c.eax.wrapping_add(1), m.c.edx)?;
    m.w8(m.c.eax.wrapping_add(2), 0)?;
    m.w32(m.c.eax.wrapping_add(4), m.c.ebp)?;
    let flags = m.r32(m.c.esi)?;
    m.test(flags & 0x100_0000);
    if !m.zf() {
        m.c.edx = m.r32(OBJECTS)?;
        m.c.edx = m.r32(m.c.edx.wrapping_add(0x44))?;
        m.c.ebp = m.and(m.c.ebp, 0xffff);
        m.c.ecx = m.c.ebp;
        m.c.ecx = M::lea_scaled(m.c.ecx, 2);
        m.c.esi = m.c.edx.wrapping_add(m.c.ecx.wrapping_mul(4));
        m.c.ecx = low8(m.c.ecx, m.r8(m.c.esi.wrapping_add(3))?);
        m.c.edx = 1;
        m.c.edx = m.shl(m.c.edx, m.c.ecx & 31);
        m.test8(m.c.edx & 1);
        if !m.zf() {
            m.c.esi = m.r32(m.c.esi.wrapping_add(8))?;
            let holder = m.r32(m.c.esi.wrapping_add(0x3e4))?;
            m.cmp(holder, u32::MAX);
            if m.zf() {
                m.c.ecx = m.s(0x18)?;
                m.c.edx = m.r32(m.c.ecx.wrapping_add(8))?;
                m.w32(m.c.esi.wrapping_add(0x3e4), m.c.edx)?;
            }
        }
    }
    count_record(m)
}

fn count_record(m: &mut M) -> Step {
    m.step_byte(m.c.eax.wrapping_add(2), true)?;
    entered(m)
}

fn entered(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebp = m.pop()?;
    m.c.ebx = m.pop()?;
    m.c.ecx = m.pop()?;
    m.ret(0x0c)
}

pub(super) fn left_phantom_material(pc: u32, m: &mut M) -> Step {
    match pc {
        0x1d2070 => leave_material(m),
        0x1d2252 => free_list(m),
        _ => {
            m.w32(m.c.edi.wrapping_add(0x94), 0)?;
            left(m)
        }
    }
}

fn leave_material(m: &mut M) -> Step {
    m.push(m.c.ebx)?;
    m.push(m.c.esi)?;
    m.c.esi = m.c.eax;
    m.c.eax = m.r32(m.c.esi.wrapping_add(0x34))?;
    m.c.ecx = m.zero();
    m.test(m.c.eax);
    m.push(m.c.edi)?;
    let mut found = false;
    if !m.not_greater() {
        m.c.edi = m.r32(m.c.esi.wrapping_add(0x30))?;
        m.c.edx = m.c.edi;
        let count = m.c.eax;
        found = find_property(m, 0x2001, EDX, ECX, |_| Ok(count))?;
    }
    if found {
        let at = m.c.edi.wrapping_add(m.c.ecx.wrapping_mul(8));
        m.c.ecx = m.r32(at.wrapping_add(4))?;
    } else {
        m.c.ecx = m.zero();
    }
    m.c.edx = m.zero();
    let mut found = false;
    if m.positive(m.c.eax) {
        m.c.edi = m.r32(m.c.esi.wrapping_add(0x30))?;
        m.c.esi = m.c.edi;
        let count = m.c.eax;
        found = find_property(m, 0x2002, ESI, EDX, |_| Ok(count))?;
    }
    if found {
        let at = m.c.edi.wrapping_add(m.c.edx.wrapping_mul(8));
        m.c.edi = m.r32(at.wrapping_add(4))?;
    } else {
        m.c.edi = m.zero();
    }
    m.cmp(m.c.ecx, u32::MAX);
    if m.zf() {
        return left(m);
    }
    let own = m.s(0x14)?;
    m.cmp(m.c.ecx, own);
    if m.zf() {
        return left(m);
    }
    m.c.eax = m.s(0x10)?;
    m.c.edx = m.r32(m.c.eax.wrapping_add(0x94))?;
    m.test(m.c.edx);
    if m.zf() {
        return left(m);
    }
    m.c.ecx = m.and(m.c.ecx, 0xffff);
    m.c.eax = m.c.ecx;
    m.c.ecx = M::lea_scaled(m.c.eax, 4);
    m.c.eax = m.r32(BODIES)?;
    m.c.eax = m.r32(m.c.eax.wrapping_add(0x44))?;
    m.c.ecx = m.shl(m.c.ecx, 5);
    m.c.ecx = m.r32(m.c.ecx.wrapping_add(m.c.eax).wrapping_add(8))?;
    m.c.eax = m.r32(m.c.edx.wrapping_add(4))?;
    m.c.esi = m.zero();
    m.test(m.c.eax);
    m.set_s(0x14, m.c.ecx)?;
    if !m.not_greater() {
        m.c.eax = m.r32(m.c.edx)?;
        m.push(m.c.ebp)?;
        loop {
            if leaving(m)? {
                m.step_byte(m.c.eax.wrapping_add(2), false)?;
                if m.zf() {
                    remove_record(m)?;
                }
                break;
            }
            m.c.ebx = m.r32(m.c.edx.wrapping_add(4))?;
            m.c.esi = m.inc(m.c.esi);
            m.c.eax = m.add(m.c.eax, 8);
            m.cmp(m.c.esi, m.c.ebx);
            if !m.less() {
                break;
            }
        }
        m.c.eax = m.r32(m.c.edx.wrapping_add(4))?;
        m.c.ebp = m.pop()?;
        m.test(m.c.eax);
    }
    if !m.zf() {
        return left(m);
    }
    m.c.edi = m.s(0x10)?;
    m.c.esi = m.r32(m.c.edi.wrapping_add(0x94))?;
    m.test(m.c.esi);
    if m.zf() {
        m.w32(m.c.edi.wrapping_add(0x94), 0)?;
        return left(m);
    }
    m.c.eax = m.r32(m.c.esi.wrapping_add(8))?;
    m.test(m.c.eax);
    if m.sf() {
        return free_list(m);
    }
    m.c.ecx = m.r32(MEMORY)?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
    m.push(0x12)?;
    m.c.eax = m.shl(m.c.eax, 3);
    m.push(m.c.eax)?;
    m.c.eax = m.r32(m.c.esi)?;
    m.push(m.c.eax)?;
    m.call_at(m.c.edx.wrapping_add(0x14), 0x1d2252)
}

/// Whether the record at EAX is the one leaving.
fn leaving(m: &mut M) -> Fault<bool> {
    let shape = m.r32(m.c.eax.wrapping_add(4))?;
    m.cmp(shape, m.c.ecx);
    if !m.zf() {
        return Ok(false);
    }
    m.c.ebx = m.r8s(m.c.eax.wrapping_add(3))?;
    let material = m.s(0x1c)?;
    m.cmp(m.c.ebx, material);
    if !m.zf() {
        return Ok(false);
    }
    m.c.ebx = m.r8s(m.c.eax.wrapping_add(1))?;
    m.cmp(m.c.ebx, m.c.edi);
    if !m.zf() {
        return Ok(false);
    }
    m.c.ebx = m.r8s(m.c.eax)?;
    m.c.ebp = m.s(0x20)?;
    m.cmp(m.c.ebx, m.c.ebp);
    Ok(m.zf())
}

/// Move the last record over the spent one and release the object it held.
fn remove_record(m: &mut M) -> Fault {
    m.c.ecx = m.s(0x14)?;
    m.c.eax = m.r32(m.c.ecx.wrapping_add(8))?;
    m.c.ebx = m.r32(OBJECTS)?;
    m.c.ecx = m.r32(m.c.ebx.wrapping_add(0x44))?;
    m.c.eax = m.and(m.c.eax, 0xffff);
    m.c.eax = M::lea_scaled(m.c.eax, 2);
    m.c.eax = m.r32(
        m.c.ecx
            .wrapping_add(m.c.eax.wrapping_mul(4))
            .wrapping_add(8),
    )?;
    m.c.ecx = m.r32(m.c.eax)?;
    m.c.eax = m.r32(TAGS)?;
    for field in [0x38, 0x24] {
        tag(m)?;
        m.c.ecx = m.r32(m.c.ecx.wrapping_add(field))?;
    }
    tag(m)?;
    m.c.edi = m.r32(m.c.ecx.wrapping_add(0x44))?;
    m.c.eax = M::lea_scaled(m.c.ebp, 2);
    m.c.eax = m.r16s(
        m.c.edi
            .wrapping_add(m.c.eax.wrapping_mul(4))
            .wrapping_add(8),
    )?;
    m.c.ebp = m.r32(m.c.ecx.wrapping_add(0x2c))?;
    m.c.eax = {
        let index = m.c.eax;
        crate::callback_abi::imul(m.c, index, 0x68)
    };
    m.c.edi = m.r32(m.c.edx.wrapping_add(4))?;
    m.c.ecx = m.r32(m.c.edx)?;
    m.c.eax = m.add(m.c.eax, m.c.ebp);
    m.c.edi = m.dec(m.c.edi);
    m.w32(m.c.edx.wrapping_add(4), m.c.edi)?;
    let last = m.c.ecx.wrapping_add(m.c.edi.wrapping_mul(8));
    let spent = m.c.ecx.wrapping_add(m.c.esi.wrapping_mul(8));
    m.c.ebp = m.r32(last)?;
    m.w32(spent, m.c.ebp)?;
    m.c.edi = m.r32(last.wrapping_add(4))?;
    m.w32(spent.wrapping_add(4), m.c.edi)?;
    let flags = m.r32(m.c.eax)?;
    m.test(flags & 0x100_0000);
    if m.zf() {
        return Ok(());
    }
    m.c.eax = m.s(0x18)?;
    m.c.eax = m.and(m.c.eax, 0xffff);
    m.c.ecx = M::lea_scaled(m.c.eax, 2);
    m.c.eax = m.r32(m.c.ebx.wrapping_add(0x44))?;
    m.c.esi = m.c.eax.wrapping_add(m.c.ecx.wrapping_mul(4));
    m.c.ecx = low8(m.c.ecx, m.r8(m.c.esi.wrapping_add(3))?);
    m.c.eax = 1;
    m.c.eax = m.shl(m.c.eax, m.c.ecx & 31);
    m.test8(m.c.eax & 1);
    if m.zf() {
        return Ok(());
    }
    m.c.esi = m.r32(m.c.esi.wrapping_add(8))?;
    m.c.eax = m.s(0x14)?;
    m.c.ecx = m.r32(m.c.esi.wrapping_add(0x3e4))?;
    let handle = m.r32(m.c.eax.wrapping_add(8))?;
    m.cmp(m.c.ecx, handle);
    if m.zf() {
        m.w32(m.c.esi.wrapping_add(0x3e4), u32::MAX)?;
    }
    Ok(())
}

/// `delete` of the twelve-byte list header.
fn free_list(m: &mut M) -> Step {
    m.c.ecx = m.r32(MEMORY)?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.push(0x12)?;
    m.push(0x0c)?;
    m.push(m.c.esi)?;
    m.call_at(m.c.edx.wrapping_add(0x14), 0x1d2262)
}

fn left(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.ret(0x10)
}
