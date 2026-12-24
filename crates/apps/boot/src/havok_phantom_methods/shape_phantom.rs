//! The simple shape phantom, the phantoms' broad-phase listener and agent,
//! and the small shape utilities beside them.

use super::*;

pub(super) const SET_PATH: u32 = 0x30b710;
pub(super) const SHAPE_CINFO: u32 = 0x315ba0;
pub(super) const SERIALIZE: u32 = 0x1c3d00;
/// Every sign bit set, the rest clear.
const SIGN_MASK: u32 = 0x4124a0;

/// `hkSimpleShapePhantomCinfo`'s constructor.
pub(super) fn simple_cinfo(pc: u32, m: &mut M) -> Step {
    if pc == 0x30b6a0 {
        m.push(m.c.esi)?;
        m.c.esi = m.c.ecx;
        return m.call(SHAPE_CINFO, 0x30b6a8);
    }
    m.c.eax = m.c.esi;
    m.c.esi = m.pop()?;
    m.ret(0)
}

pub(super) fn serialize_cinfo(_: u32, m: &mut M) -> Step {
    m.c.ecx = m.s(4)?;
    Ok(TransferAbi::jump(SERIALIZE))
}

/// `setPathAndTolerance(path, tolerance)`: keep the path and its length.
pub(super) fn set_path(_: u32, m: &mut M) -> Step {
    m.align_frame()?;
    m.sub_esp(0x20);
    m.c.eax = m.arg(8)?;
    m.load(0x30b71c, 0, m.c.eax)?;
    m.store(0x30b71f, m.c.ecx.wrapping_add(0x10), 0)?;
    m.load(0x30b723, 0, m.c.eax)?;
    m.sse(0x30b726, SseOp::MulPs, 0, 0)?;
    m.spread(1, 0, 0, 0x55);
    m.mov(2, 0);
    m.sse(0x30b733, SseOp::AddSs, 1, 0)?;
    m.shuf(2, 0, 0xaa);
    m.mov(0, 2);
    m.sse(0x30b73e, SseOp::AddSs, 0, 1)?;
    m.store(0x30b742, m.sp(0x10), 0)?;
    m.sse(0x30b747, SseOp::SqrtSs, 0, 0)?;
    m.w32(m.sp(0x10), m.x(0) as u32)?;
    m.load(0x30b751, 0, m.sp(0x10))?;
    m.c.eax = m.sp(0x0c);
    m.w32(m.c.eax, m.x(0) as u32)?;
    m.c.edx = m.s(0x0c)?;
    m.c.eax = m.arg(0x0c)?;
    m.w32(m.c.ecx.wrapping_add(0x24), m.c.edx)?;
    m.w32(m.c.ecx.wrapping_add(8), m.c.eax)?;
    m.leave(8)
}

/// `setShape(shape)`: take the new shape's reference and drop the old one's,
/// then place it in the broad phase.
pub(super) fn set_shape(pc: u32, m: &mut M) -> Step {
    match pc {
        0x30b780 => {
            m.align_frame()?;
            m.sub_esp(0x24);
            m.push(m.c.ebx)?;
            m.push(m.c.esi)?;
            m.c.esi = m.arg(8)?;
            m.c.eax = m.r32(m.c.esi)?;
            m.step_word(m.c.esi.wrapping_add(6), true)?;
            m.push(m.c.edi)?;
            m.c.edi = m.c.ecx;
            m.c.ecx = m.c.esi;
            m.call_at(m.c.eax.wrapping_add(0x14), 0x30b79c)
        }
        0x30b79c => {
            m.c.ebx = m.r32(m.c.edi.wrapping_add(0x0c))?;
            m.w32(m.c.edi.wrapping_add(0x54), m.c.eax)?;
            m.step_word(m.c.ebx.wrapping_add(6), false)?;
            let left = m.r16(m.c.ebx.wrapping_add(6))?;
            m.c.eax = (m.c.eax & !0xffff) | left;
            if m.zf() {
                m.push(m.c.ebx)?;
                return m.call(RELEASE_REFERENCE, 0x30b7b2);
            }
            place_shape(m)
        }
        0x30b7b2 => {
            m.add_esp(4);
            m.test8(m.c.eax);
            if m.zf() {
                m.c.edx = m.r32(m.c.ebx)?;
                m.push(1)?;
                m.c.ecx = m.c.ebx;
                return m.call_at(m.c.edx, 0x30b7c9);
            }
            m.w16(m.c.ebx.wrapping_add(6), 1)?;
            place_shape(m)
        }
        0x30b7c9 => place_shape(m),
        0x30b7f0 => {
            m.c.ecx = m.sp(0x10);
            m.push(m.c.ecx)?;
            m.c.ecx = m.c.edi;
            m.call(UPDATE_BROADPHASE, 0x30b7fc)
        }
        _ => shape_placed(m),
    }
}

fn place_shape(m: &mut M) -> Step {
    m.c.eax = m.r32(m.c.edi.wrapping_add(8))?;
    m.test(m.c.eax);
    m.w32(m.c.edi.wrapping_add(0x0c), m.c.esi)?;
    if m.zf() {
        return shape_placed(m);
    }
    m.c.eax = m.r32(m.c.eax.wrapping_add(0xcc))?;
    m.c.edx = m.r32(m.c.esi)?;
    m.c.ecx = m.sp(0x10);
    m.push(m.c.ecx)?;
    m.c.ecx = m.r32(m.c.eax.wrapping_add(8))?;
    m.push(m.c.ecx)?;
    m.c.eax = m.c.edi.wrapping_add(0x80);
    m.push(m.c.eax)?;
    m.c.ecx = m.c.esi;
    m.call_at(m.c.edx.wrapping_add(0x18), 0x30b7f0)
}

fn shape_placed(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(4)
}

/// `setPositionAndLinearCast(position, input, castCollector, startCollector)`:
/// move, grow the broad-phase box over the path, and cast at every overlap.
pub(super) fn linear_cast(pc: u32, m: &mut M) -> Step {
    match pc {
        0x30b810 => {
            m.align_frame()?;
            m.sub_esp(0x64);
            m.push(m.c.ebx)?;
            m.c.ebx = m.arg(8)?;
            m.load(0x30b81d, 0, m.c.ebx)?;
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            m.c.edi = m.arg(0x0c)?;
            m.c.esi = m.c.ecx;
            m.c.ecx = m.r32(m.c.esi.wrapping_add(0x0c))?;
            m.c.edx = m.sp(0x20);
            m.push(m.c.edx)?;
            m.c.edx = m.r32(m.c.esi.wrapping_add(8))?;
            m.store(0x30b832, m.c.esi.wrapping_add(0xb0), 0)?;
            m.c.edx = m.r32(m.c.edx.wrapping_add(0xcc))?;
            let margin = m.c.edx.wrapping_add(8);
            m.x87(0x30b83f, &[0xd9, 0x42, 0x08], Some(margin))?;
            m.c.eax = m.r32(m.c.ecx)?;
            let tolerance = m.c.edi.wrapping_add(0x14);
            m.x87(0x30b844, &[0xd8, 0x47, 0x14], Some(tolerance))?;
            m.push(m.c.ecx)?;
            m.c.edx = m.c.esi.wrapping_add(0x80);
            let out = m.c.esp;
            m.x87(0x30b84e, &[0xd9, 0x1c, 0x24], Some(out))?;
            m.push(m.c.edx)?;
            m.call_at(m.c.eax.wrapping_add(0x18), 0x30b855)
        }
        0x30b855 => {
            m.load(0x30b855, 1, m.c.ebx)?;
            m.load(0x30b858, 0, m.c.edi)?;
            m.load(0x30b85b, 3, m.sp(0x20))?;
            m.sse(0x30b860, SseOp::SubPs, 0, 1)?;
            m.set_x(1, 0);
            m.mov(2, 1);
            m.sse(0x30b869, SseOp::MinPs, 2, 0)?;
            m.store(0x30b86c, m.sp(0x10), 0)?;
            m.sse(0x30b871, SseOp::MaxPs, 1, 0)?;
            m.load(0x30b874, 0, m.sp(0x30))?;
            m.c.eax = m.sp(0x20);
            m.sse(0x30b87d, SseOp::AddPs, 3, 2)?;
            m.sse(0x30b880, SseOp::AddPs, 0, 1)?;
            m.push(m.c.eax)?;
            m.c.ecx = m.c.esi;
            m.store(0x30b886, m.sp(0x24), 3)?;
            m.store(0x30b88b, m.sp(0x34), 0)?;
            m.call(UPDATE_BROADPHASE, 0x30b895)
        }
        0x30b895 => {
            m.c.ebx = m.r32(m.c.esi.wrapping_add(8))?;
            m.set_s(0x60, 0x3400_0000)?;
            m.c.eax = m.r32(m.c.ebx.wrapping_add(0xcc))?;
            m.c.ecx = m.r32(m.c.eax)?;
            m.set_s(0x40, m.c.ecx)?;
            m.c.edx = m.r32(m.c.eax.wrapping_add(4))?;
            m.set_s(0x44, m.c.edx)?;
            m.c.ecx = m.r32(m.c.eax.wrapping_add(8))?;
            m.set_s(0x48, m.c.ecx)?;
            m.c.edx = m.r32(m.c.eax.wrapping_add(0x0c))?;
            m.c.eax = m.r32(m.c.edi.wrapping_add(0x14))?;
            m.push(m.c.eax)?;
            m.c.ecx = m.sp(0x14);
            m.push(m.c.ecx)?;
            m.c.ecx = m.sp(0x48);
            m.set_s(0x54, m.c.edx)?;
            m.call(SET_PATH, 0x30b8d3)
        }
        0x30b8d3 => {
            m.c.edx = m.r32(m.c.edi.wrapping_add(0x10))?;
            m.c.edi = m.r32(m.c.esi.wrapping_add(0xc4))?;
            m.c.edi = m.dec(m.c.edi);
            m.set_s(0x60, m.c.edx)?;
            m.c.eax = m.r32(m.c.ebx.wrapping_add(0xc8))?;
            m.set_s(0x0c, m.c.eax)?;
            if m.sf() { cast_done(m) } else { cast_at(m) }
        }
        0x30b903 => {
            m.c.ecx = m.r32(m.c.esi.wrapping_add(0x54))?;
            m.c.edx = m.arg(0x14)?;
            m.push(m.c.edx)?;
            m.c.ecx = m.shl(m.c.ecx, 5);
            m.c.ecx = m.add(m.c.ecx, m.c.eax);
            m.c.eax = m.arg(0x10)?;
            m.push(m.c.eax)?;
            m.c.eax = m.r32(m.c.ebx)?;
            m.c.edx = m.sp(0x48);
            m.push(m.c.edx)?;
            m.c.edx = m.s(0x18)?;
            m.push(m.c.eax)?;
            m.c.eax = m.c.esi.wrapping_add(0x0c);
            m.push(m.c.eax)?;
            let caster =
                m.c.edx
                    .wrapping_add(m.c.ecx.wrapping_mul(4))
                    .wrapping_add(0x318c);
            m.call_at(caster, 0x30b92a)
        }
        _ => {
            m.add_esp(0x14);
            m.c.edi = m.dec(m.c.edi);
            if m.sf() { cast_done(m) } else { cast_at(m) }
        }
    }
}

/// Ask the overlap at `edi` for its shape type.
fn cast_at(m: &mut M) -> Step {
    m.c.ecx = m.r32(m.c.esi.wrapping_add(0xc0))?;
    let at = m.c.ecx.wrapping_add(m.c.edi.wrapping_mul(4));
    m.c.edx = m.r32(at)?;
    m.c.ebx = at;
    m.c.ecx = m.r32(m.c.edx)?;
    m.c.eax = m.r32(m.c.ecx)?;
    m.call_at(m.c.eax.wrapping_add(0x14), 0x30b903)
}

fn cast_done(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(0x10)
}

pub(super) fn closest_points(pc: u32, m: &mut M) -> Step {
    each_overlap(pc, m, 0x30b940, 0x218c, [0x30b973, 0x30b993])
}

pub(super) fn penetrations(pc: u32, m: &mut M) -> Step {
    each_overlap(pc, m, 0x30b9b0, 0x118c, [0x30b9e3, 0x30ba03])
}

/// `getClosestPoints` and `getPenetrations(collector)`: the dispatcher's
/// function for each overlap, from the table at `table`, newest first.
fn each_overlap(pc: u32, m: &mut M, entry: u32, table: u32, resumes: [u32; 2]) -> Step {
    let [typed, done] = resumes;
    if pc == entry {
        m.push(m.c.ecx)?;
        m.push(m.c.ebx)?;
        m.push(m.c.ebp)?;
        m.push(m.c.edi)?;
        m.c.edi = m.c.ecx;
        m.c.eax = m.r32(m.c.edi.wrapping_add(8))?;
        m.c.ebp = m.r32(m.c.eax.wrapping_add(0xcc))?;
        m.c.ebx = m.r32(m.c.edi.wrapping_add(0xc4))?;
        m.c.ebx = m.dec(m.c.ebx);
        m.c.ecx = m.r32(m.c.ebp)?;
        m.set_s(0x0c, m.c.ecx)?;
        if m.sf() {
            return overlaps_done(m);
        }
        m.push(m.c.esi)?;
    } else if pc == typed {
        m.c.ecx = m.r32(m.c.edi.wrapping_add(0x54))?;
        m.c.edx = m.s(0x18)?;
        m.push(m.c.edx)?;
        m.c.edx = m.s(0x14)?;
        m.c.ecx = m.shl(m.c.ecx, 5);
        m.c.ecx = m.add(m.c.ecx, m.c.eax);
        m.c.eax = m.r32(m.c.esi)?;
        m.push(m.c.ebp)?;
        m.push(m.c.eax)?;
        m.c.eax = m.c.edi.wrapping_add(0x0c);
        m.push(m.c.eax)?;
        let function =
            m.c.edx
                .wrapping_add(m.c.ecx.wrapping_mul(4))
                .wrapping_add(table);
        return m.call_at(function, done);
    } else {
        m.add_esp(0x10);
        m.c.ebx = m.dec(m.c.ebx);
        if m.sf() {
            m.c.esi = m.pop()?;
            return overlaps_done(m);
        }
    }
    m.c.edx = m.r32(m.c.edi.wrapping_add(0xc0))?;
    let at = m.c.edx.wrapping_add(m.c.ebx.wrapping_mul(4));
    m.c.eax = m.r32(at)?;
    m.c.ecx = m.r32(m.c.eax)?;
    m.c.esi = at;
    m.c.edx = m.r32(m.c.ecx)?;
    m.call_at(m.c.edx.wrapping_add(0x14), typed)
}

fn overlaps_done(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.ebp = m.pop()?;
    m.c.ebx = m.pop()?;
    m.c.ecx = m.pop()?;
    m.ret(4)
}

/// The simple phantom's `removeOverlappingCollidable`: drop it from the
/// array, or tell the listeners it was never there.
pub(super) fn remove_overlap(pc: u32, m: &mut M) -> Step {
    match pc {
        0x30ba20 => {
            m.sub_esp(0x0c);
            m.push(m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.c.ecx = m.s(0x14)?;
            m.cmp(m.r32(m.c.ecx)?, 0);
            m.push(m.c.edi)?;
            if m.zf() {
                return removed(m);
            }
            m.c.edi = m.r32(m.c.esi.wrapping_add(0xc4))?;
            m.c.edi = m.dec(m.c.edi);
            if !m.sf() {
                m.c.eax = m.r32(m.c.esi.wrapping_add(0xc0))?;
                m.c.eax = m.c.eax.wrapping_add(m.c.edi.wrapping_mul(4));
                loop {
                    m.cmp(m.r32(m.c.eax)?, m.c.ecx);
                    if m.zf() {
                        m.push(m.c.ecx)?;
                        m.c.eax = m.c.esp;
                        m.push(m.c.ecx)?;
                        m.c.ecx = m.c.esi;
                        m.w8(m.c.eax, 1)?;
                        return m.call(COLLIDABLE_REMOVED, 0x30ba8e);
                    }
                    m.c.edi = m.dec(m.c.edi);
                    m.c.eax = m.sub(m.c.eax, 4);
                    m.test(m.c.edi);
                    if m.less() {
                        break;
                    }
                }
            }
            m.c.edi = m.r32(m.c.esi.wrapping_add(0x40))?;
            m.c.edi = m.dec(m.c.edi);
            m.set_s(0x0c, m.c.ecx)?;
            m.set_s(8, m.c.esi)?;
            m.w8(m.sp(0x10), 0)?;
            if m.sf() {
                return removed(m);
            }
            tell_removed(m)
        }
        0x30ba75 => {
            m.c.edi = m.dec(m.c.edi);
            if m.sf() { removed(m) } else { tell_removed(m) }
        }
        _ => {
            m.c.eax = m.r32(m.c.esi.wrapping_add(0xc4))?;
            m.c.eax = m.dec(m.c.eax);
            m.w32(m.c.esi.wrapping_add(0xc4), m.c.eax)?;
            m.c.esi = m.r32(m.c.esi.wrapping_add(0xc0))?;
            m.c.ecx = m.r32(m.c.esi.wrapping_add(m.c.eax.wrapping_mul(4)))?;
            m.w32(m.c.esi.wrapping_add(m.c.edi.wrapping_mul(4)), m.c.ecx)?;
            removed(m)
        }
    }
}

fn tell_removed(m: &mut M) -> Step {
    loop {
        m.c.edx = m.r32(m.c.esi.wrapping_add(0x3c))?;
        m.c.ecx = m.r32(m.c.edx.wrapping_add(m.c.edi.wrapping_mul(4)))?;
        m.test(m.c.ecx);
        if !m.zf() {
            m.c.eax = m.r32(m.c.ecx)?;
            m.c.edx = m.sp(8);
            m.push(m.c.edx)?;
            return m.call_at(m.c.eax.wrapping_add(4), 0x30ba75);
        }
        m.c.edi = m.dec(m.c.edi);
        if m.sf() {
            return removed(m);
        }
    }
}

fn removed(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.add_esp(0x0c);
    m.ret(4)
}

/// The simple phantom's `addOverlappingCollidable(collidable, filtered)`.
/// The collidable's argument slot holds whether it was already there.
pub(super) fn add_overlap(pc: u32, m: &mut M) -> Step {
    match pc {
        0x30bab0 => {
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            m.c.edi = m.s(0x0c)?;
            m.cmp(m.r32(m.c.edi)?, 0);
            m.c.esi = m.c.ecx;
            if m.zf() {
                return added(m);
            }
            m.c.eax = (m.c.eax & !0xff) | m.r8(m.sp(0x10))?;
            m.push(m.c.ebx)?;
            m.c.ebx &= !0xff;
            m.zero();
            m.test8(m.c.eax);
            m.w8(m.sp(0x10), m.c.ebx)?;
            if !m.zf() {
                m.c.edx = m.r32(m.c.esi.wrapping_add(0xc4))?;
                m.c.eax = m.zero();
                m.test(m.c.edx);
                if !(m.zf() || m.less()) {
                    m.c.ecx = m.r32(m.c.esi.wrapping_add(0xc0))?;
                    loop {
                        m.cmp(m.r32(m.c.ecx)?, m.c.edi);
                        if m.zf() {
                            m.c.ebx = (m.c.ebx & !0xff) | 1;
                            m.w8(m.sp(0x10), m.c.ebx)?;
                            break;
                        }
                        m.c.eax = m.inc(m.c.eax);
                        m.c.ecx = m.add(m.c.ecx, 4);
                        m.cmp(m.c.eax, m.c.edx);
                        if !m.less() {
                            break;
                        }
                    }
                }
            }
            m.c.eax = m.s(0x10)?;
            m.push(m.c.eax)?;
            m.push(m.c.edi)?;
            m.c.ecx = m.c.esi;
            m.call(COLLIDABLE_ADDED, 0x30bb03)
        }
        0x30bb03 => {
            m.test(m.c.eax);
            if !m.zf() {
                return added_overlap(m);
            }
            m.test8(m.c.ebx);
            if !m.zf() {
                return added_overlap(m);
            }
            m.c.ecx = m.r32(m.c.esi.wrapping_add(0xc8))?;
            m.c.eax = m.r32(m.c.esi.wrapping_add(0xc4))?;
            m.c.esi = m.add(m.c.esi, 0xc0);
            m.c.ecx = m.and(m.c.ecx, 0x7fff_ffff);
            m.cmp(m.c.eax, m.c.ecx);
            if !m.zf() {
                return append(m);
            }
            m.push(4)?;
            m.push(m.c.esi)?;
            m.call(RESERVE_MORE, 0x30bb2f)
        }
        _ => {
            m.add_esp(8);
            append(m)
        }
    }
}

fn append(m: &mut M) -> Step {
    m.c.eax = m.r32(m.c.esi.wrapping_add(4))?;
    m.c.edx = m.r32(m.c.esi)?;
    m.c.ecx = m.c.edx.wrapping_add(m.c.eax.wrapping_mul(4));
    m.c.eax = m.inc(m.c.eax);
    m.w32(m.c.esi.wrapping_add(4), m.c.eax)?;
    m.w32(m.c.ecx, m.c.edi)?;
    added_overlap(m)
}

fn added_overlap(m: &mut M) -> Step {
    m.c.ebx = m.pop()?;
    added(m)
}

fn added(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.ret(8)
}

/// The phantom or other object a broad-phase collidable at `eax` belongs to.
fn owner(m: &mut M, collidable: u32) -> u32 {
    m.test(collidable);
    if m.zf() {
        m.zero()
    } else {
        collidable.wrapping_sub(0x10)
    }
}

/// `addCollisionPair(pair)`: tell each phantom of the pair about the other.
pub(super) fn add_pair(pc: u32, m: &mut M) -> Step {
    match pc {
        0x315e70 => {
            m.push(m.c.esi)?;
            m.c.esi = m.s(8)?;
            m.c.eax = m.r32(m.c.esi)?;
            m.cmp(m.r32(m.c.eax.wrapping_add(8))?, 2);
            if !m.zf() {
                return add_second(m);
            }
            m.c.ecx = owner(m, m.c.eax);
            m.c.eax = m.r32(m.c.esi.wrapping_add(4))?;
            m.c.edx = owner(m, m.c.eax);
            m.c.ecx = m.r32(m.c.ecx.wrapping_add(0x20))?;
            tell_pair(m, 0x315ea5)
        }
        0x315ea5 => add_second(m),
        _ => {
            m.c.esi = m.pop()?;
            m.ret(4)
        }
    }
}

fn add_second(m: &mut M) -> Step {
    m.c.ecx = m.r32(m.c.esi.wrapping_add(4))?;
    m.cmp(m.r32(m.c.ecx.wrapping_add(8))?, 2);
    if !m.zf() {
        m.c.esi = m.pop()?;
        return m.ret(4);
    }
    m.c.eax = m.r32(m.c.esi)?;
    m.c.edx = owner(m, m.c.eax);
    m.test(m.c.ecx);
    let (resume, phantom) = if m.zf() {
        m.c.eax = m.zero();
        (0x315ee6, m.c.eax)
    } else {
        m.c.eax = m.c.ecx.wrapping_sub(0x10);
        (0x315ed1, m.c.eax)
    };
    m.c.ecx = m.r32(phantom.wrapping_add(0x20))?;
    tell_pair(m, resume)
}

/// `[ecx]->slot7(edx, false)`.
fn tell_pair(m: &mut M, resume: u32) -> Step {
    m.push(m.c.ecx)?;
    m.c.eax = m.c.esp;
    m.w8(m.c.eax, 0)?;
    m.c.eax = m.r32(m.c.ecx)?;
    m.push(m.c.edx)?;
    m.call_at(m.c.eax.wrapping_add(0x1c), resume)
}

/// `removeCollisionPair(pair)`: the second removal is a tail call.
pub(super) fn remove_pair(pc: u32, m: &mut M) -> Step {
    if pc == 0x315ef0 {
        m.push(m.c.esi)?;
        m.c.esi = m.s(8)?;
        m.c.eax = m.r32(m.c.esi)?;
        m.cmp(m.r32(m.c.eax.wrapping_add(8))?, 2);
        if m.zf() {
            m.c.ecx = owner(m, m.c.eax);
            m.c.eax = m.r32(m.c.esi.wrapping_add(4))?;
            m.test(m.c.eax);
            m.c.eax = if m.zf() {
                m.zero()
            } else {
                m.add(m.c.eax, 0xffff_fff0)
            };
            m.c.ecx = m.r32(m.c.ecx.wrapping_add(0x20))?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.push(m.c.eax)?;
            return m.call_at(m.c.edx.wrapping_add(0x20), 0x315f1f);
        }
    }
    m.c.ecx = m.r32(m.c.esi.wrapping_add(4))?;
    m.cmp(m.r32(m.c.ecx.wrapping_add(8))?, 2);
    if !m.zf() {
        m.c.esi = m.pop()?;
        return m.ret(4);
    }
    m.c.eax = m.r32(m.c.esi)?;
    m.c.edx = owner(m, m.c.eax);
    m.c.eax = owner(m, m.c.ecx);
    m.c.ecx = m.r32(m.c.eax.wrapping_add(0x20))?;
    m.c.eax = m.r32(m.c.ecx)?;
    m.c.esi = m.pop()?;
    m.set_s(4, m.c.edx)?;
    Ok(TransferAbi::jump(m.r32(m.c.eax.wrapping_add(0x20))?))
}

// Shape utilities and the phantom agent.

/// `hkShape::getCinfo(cinfo)`.
pub(super) fn shape_cinfo(_: u32, m: &mut M) -> Step {
    m.c.eax = m.r32(m.c.ecx.wrapping_add(8))?;
    m.c.ecx = m.s(4)?;
    m.w32(m.c.ecx, m.c.eax)?;
    m.ret(4)
}

/// `hkShape::getMaximumProjection(direction)`: the support of the box at
/// identity along the direction.
pub(super) fn shape_projection(pc: u32, m: &mut M) -> Step {
    if pc == 0x2df220 {
        m.align_frame()?;
        m.sub_esp(0x70);
        m.c.eax = m.r32(m.c.ecx)?;
        m.c.edx = m.sp(0x10);
        m.push(m.c.edx)?;
        m.set_x(0, 0);
        m.push(0)?;
        m.c.edx = m.sp(0x38);
        m.store(0x2df239, m.sp(0x38), 0)?;
        m.store(0x2df23e, m.sp(0x48), 0)?;
        m.store(0x2df243, m.sp(0x58), 0)?;
        m.push(m.c.edx)?;
        for offset in [0x3c, 0x50, 0x64] {
            m.set_s(offset, 0x3f80_0000)?;
        }
        m.store(0x2df261, m.sp(0x6c), 0)?;
        return m.call_at(m.c.eax.wrapping_add(0x18), 0x2df269);
    }
    m.load(0x2df269, 3, m.sp(0x10))?;
    m.load(0x2df26e, 1, m.sp(0x20))?;
    m.c.eax = m.arg(8)?;
    m.load(0x2df276, 2, m.c.eax)?;
    m.set_s(0x0c, 0x3f00_0000)?;
    m.load_ss(0, m.sp(0x0c))?;
    m.mov(4, 1);
    m.sse(0x2df28a, SseOp::SubPs, 1, 3)?;
    m.sse(0x2df28d, SseOp::AddPs, 4, 3)?;
    m.spread(5, 0, 0, 0);
    m.spread(3, 0, 0, 0);
    m.mov(6, 2);
    m.sse(0x2df2a1, SseOp::MulPs, 5, 4)?;
    m.load(0x2df2a4, 4, SIGN_MASK)?;
    m.sse(0x2df2ab, SseOp::MulPs, 3, 1)?;
    m.andps(6, 4);
    m.set_x(3, m.x(3) ^ m.x(6));
    m.mov(0, 3);
    m.sse(0x2df2b7, SseOp::AddPs, 0, 5)?;
    m.sse(0x2df2ba, SseOp::MulPs, 0, 2)?;
    m.spread(1, 0, 0, 0x55);
    m.mov(2, 0);
    m.sse(0x2df2c7, SseOp::AddSs, 1, 0)?;
    m.shuf(2, 0, 0xaa);
    m.c.ecx = m.sp(0x0c);
    m.sse(0x2df2d3, SseOp::AddSs, 2, 1)?;
    m.w32(m.c.ecx, m.x(2) as u32)?;
    let result = m.sp(0x0c);
    m.x87(0x2df2db, &[0xd9, 0x44, 0x24, 0x0c], Some(result))?;
    m.leave(4)
}

/// `hkPhantomCallbackShape::getAabb(localToWorld, tolerance, out)`: empty.
pub(super) fn callback_aabb(_: u32, m: &mut M) -> Step {
    m.push(m.c.ebp)?;
    m.c.ebp = m.c.esp;
    m.c.eax = m.arg(0x10)?;
    m.set_x(0, 0);
    m.c.esp = m.and(m.c.esp, 0xffff_fff0);
    m.store(0x2fdfbc, m.c.eax, 0)?;
    m.store(0x2fdfbf, m.c.eax.wrapping_add(0x10), 0)?;
    m.leave(0x0c)
}

/// The phantom agent's `getPenetrations(bodyA, bodyB, input, collector)`.
pub(super) fn agent_penetrations(pc: u32, m: &mut M) -> Step {
    if pc == 0x2ed7b0 {
        m.c.edx = m.s(8)?;
        m.c.ecx = m.s(0x10)?;
        m.c.eax = m.r32(m.c.ecx)?;
        m.push(m.c.edx)?;
        m.c.edx = m.s(8)?;
        m.push(m.c.edx)?;
        return m.call_at(m.c.eax.wrapping_add(4), 0x2ed7c3);
    }
    m.ret(0x10)
}

/// `hkPhantomAgent(info, bodyA, bodyB)`: keep each body's root collidable and
/// its owner's phantom.
pub(super) fn agent_construct(pc: u32, m: &mut M) -> Step {
    match pc {
        0x2ed810 => {
            m.seh(0x37_4868)?;
            m.push(m.c.ecx)?;
            m.c.eax = m.s(0x1c)?;
            m.push(m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.push(m.c.edi)?;
            m.set_s(8, m.c.esi)?;
            m.w32(m.c.esi.wrapping_add(8), m.c.eax)?;
            m.c.edx = m.s(0x1c)?;
            m.w32(m.c.esi, 0x41_2be4)?;
            m.c.ecx = m.r32(m.c.edx.wrapping_add(0x0c))?;
            m.test(m.c.ecx);
            m.set_s(0x14, 0)?;
            root(m, m.c.edx)?;
            m.c.edi = m.s(0x20)?;
            m.w32(m.c.esi.wrapping_add(0x0c), m.c.eax)?;
            m.c.ecx = m.r32(m.c.edi.wrapping_add(0x0c))?;
            m.test(m.c.ecx);
            root(m, m.c.edi)?;
            m.w32(m.c.esi.wrapping_add(0x10), m.c.eax)?;
            m.c.ecx = m.r32(m.c.edx)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.call_at(m.c.edx.wrapping_add(0x14), 0x2ed883)
        }
        0x2ed883 => {
            m.w32(m.c.esi.wrapping_add(0x1c), m.c.eax)?;
            m.c.ecx = m.r32(m.c.edi)?;
            m.c.eax = m.r32(m.c.ecx)?;
            m.call_at(m.c.eax.wrapping_add(0x14), 0x2ed88d)
        }
        _ => {
            m.c.ecx = m.s(0x0c)?;
            m.w32(m.c.esi.wrapping_add(0x20), m.c.eax)?;
            m.c.edi = m.pop()?;
            m.c.eax = m.c.esi;
            m.c.esi = m.pop()?;
            m.w32(m.c.fs_base, m.c.ecx)?;
            m.add_esp(0x10);
            m.ret(0x0c)
        }
    }
}

/// Follow `+0x0c` from `body` to the root, leaving it in EAX; the flags hold
/// the test of its first parent.
fn root(m: &mut M, body: u32) -> Fault {
    m.c.eax = body;
    while !m.zf() {
        m.c.eax = m.c.ecx;
        m.c.ecx = m.r32(m.c.eax.wrapping_add(0x0c))?;
        m.test(m.c.ecx);
    }
    Ok(())
}

/// `hkWorldObjectCinfo`'s constructor.
pub(super) fn world_object_cinfo(_: u32, m: &mut M) -> Step {
    m.c.eax = m.c.ecx;
    m.c.ecx = m.zero();
    m.w32(m.c.eax.wrapping_add(0x0c), m.c.ecx)?;
    m.w32(m.c.eax.wrapping_add(0x10), m.c.ecx)?;
    m.w32(m.c.eax.wrapping_add(0x14), 0x8000_0000)?;
    m.w32(m.c.eax, m.c.ecx)?;
    m.w32(m.c.eax.wrapping_add(4), m.c.ecx)?;
    m.w8(m.c.eax.wrapping_add(8), 1)?;
    m.ret(0)
}
