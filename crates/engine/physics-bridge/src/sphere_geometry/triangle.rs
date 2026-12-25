//! `hkSphereTriangleAgent`: the sphere's centre against the triangle, which
//! `0x308d90` returns a normal and distance for.

use x87::abi::arith_op;

use super::frame::{self, Close, EAX, EBX, ECX, EDI, EDX, END, ESI, HEAD, Record};
use super::manifold;
use crate::shape_math::{M, R, Step};

const CLOSEST_OPEN: Record = Record::new(0x2f_1292, 0x1c, frame::ECX, frame::EAX);
const STATIC_OPEN: Record = Record::new(0x2f_13fd, 0x18, frame::ECX, frame::EAX);
const METHOD_OPEN: Record = Record::new(0x2f_157b, 0x0c, frame::ESI, frame::EAX);
const PAIR_OPEN: Record = Record::new(0x2f_16aa, 0x0c, frame::ECX, frame::EAX);
const OPEN: Record = Record::new(0x2f_109f, 0x14, frame::ECX, frame::EAX);

/// The closest features of a point and a triangle.
const TRIANGLE: u32 = 0x30_8d90;
/// Builds the triangle's cached edge data.
const PREPARE: u32 = 0x30_8910;
/// The timer record's label.
const LABEL: u32 = 0x41_2d88;
const CLOSEST_CLOSE: Close = Close::new(0x2f_13ac, 0x18, EDX, 0x10);
const STATIC_CLOSE: Close = Close::new(0x2f_152c, 0x18, EDX, 0);
const METHOD_CLOSE: Close = Close::new(0x2f_164f, 0x0c, EAX, 0x10);
const PAIR_CLOSE: Close = Close::new(0x2f_1790, 0x0c, EDX, 0);
const CLOSE: Close = Close::new(0x2f_1239, 0x1c, EAX, 0x10);

pub(super) fn closest_method(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2f_13c2 => CLOSEST_CLOSE.resumed(m),
        0x2f_1270 => {
            m.frame(pc)?;
            m.c.esp = m.sub(m.c.esp, 0x94);
            m.c.eax = m.r32(0x2f_127c, END)?;
            m.push(0x2f_1281, m.c.ebx)?;
            m.w32(0x2f_1282, m.sp(0x10), m.c.ecx)?;
            m.c.ecx = m.r32(0x2f_1286, HEAD)?;
            m.cmp(m.c.ecx, m.c.eax);
            m.push(0x2f_128e, m.c.esi)?;
            m.push(0x2f_128f, m.c.edi)?;
            CLOSEST_OPEN.open(m, LABEL)?;
            locate_method(m)
        }
        0x2f_129a => {
            CLOSEST_OPEN.commit(m)?;
            locate_method(m)
        }
        0x2f_133b => {
            m.c.edx = m.stack(pc, 0x2c)?;
            m.fld(0x2f_133f, 0x142, m.c.edx.wrapping_add(0xc))?;
            m.w32(0x2f_1342, m.sp(0x28), m.c.eax)?;
            m.farith(0x2f_1346, 0x043, arith_op::ADD, m.c.ebx.wrapping_add(0xc))?;
            m.c.eax = m.arg(0x2f_1349, 0x10)?;
            m.c.esp = m.add(m.c.esp, 0x10);
            report(m, 0x2f_134f, 0x20, ESI)
        }
        _ => CLOSEST_CLOSE.run(m),
    }
}

fn locate_method(m: &mut M) -> Step {
    m.c.eax = m.arg(0x2f_12ae, 8)?;
    m.c.edi = m.arg(0x2f_12b1, 0xc)?;
    m.c.ecx = m.r32(0x2f_12b4, m.c.eax)?;
    m.c.ebx = m.r32(0x2f_12b6, m.c.edi)?;
    m.c.esi = m.r32(0x2f_12b8, m.c.eax.wrapping_add(8))?;
    m.w32(0x2f_12bb, m.sp(0x40), m.c.eax)?;
    m.c.eax = m.r32(0x2f_12bf, m.c.edi.wrapping_add(8))?;
    m.w32(0x2f_12c2, m.sp(0x44), m.c.edi)?;
    m.c.edx = m.c.ebx.wrapping_add(0x10);
    m.c.edi = m.sp(0x70);
    m.w32(0x2f_12cd, m.sp(0x1c), m.c.ecx)?;
    m.c.esi = m.add(m.c.esi, 0x50);
    m.c.eax = m.add(m.c.eax, 0x20);
    m.c.edi = m.sub(m.c.edi, m.c.edx);
    m.c.ecx = 3;
    frame::transform(m, 0x2f_12e0, [EDX, EDI, ECX])?;
    m.c.eax = m.stack(0x2f_1323, 0x18)?;
    m.c.edx = m.sp(0x50);
    m.push(0x2f_132b, m.c.edx)?;
    m.c.eax = m.add(m.c.eax, 0x10);
    m.push(0x2f_132f, m.c.eax)?;
    m.c.ecx = m.sp(0x78);
    m.push(0x2f_1334, m.c.ecx)?;
    m.push(0x2f_1335, m.c.esi)?;
    m.call(0x2f_1336, TRIANGLE, 0x2f_133b)
}

pub(super) fn closest_static(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2f_1542 => STATIC_CLOSE.resumed(m),
        0x2f_13e0 => {
            m.frame(pc)?;
            m.c.esp = m.sub(m.c.esp, 0xa4);
            m.c.ecx = m.r32(0x2f_13ec, HEAD)?;
            let end = m.r32(0x2f_13f2, END)?;
            m.cmp(m.c.ecx, end);
            m.push(0x2f_13f8, m.c.ebx)?;
            m.push(0x2f_13f9, m.c.esi)?;
            m.push(0x2f_13fa, m.c.edi)?;
            STATIC_OPEN.open(m, LABEL)?;
            prepare(m)
        }
        0x2f_1405 => {
            STATIC_OPEN.commit(m)?;
            prepare(m)
        }
        0x2f_142c => {
            m.c.eax = m.arg(pc, 8)?;
            m.c.ecx = m.r32(0x2f_142f, m.c.eax)?;
            m.c.edi = m.r32(0x2f_1431, m.c.eax.wrapping_add(8))?;
            m.c.ebx = m.r32(0x2f_1434, m.c.esi)?;
            m.w32(0x2f_1436, m.sp(0x58), m.c.eax)?;
            m.c.eax = m.r32(0x2f_143a, m.c.esi.wrapping_add(8))?;
            m.w32(0x2f_143d, m.sp(0x20), m.c.ecx)?;
            m.c.ecx = m.c.ebx.wrapping_add(0x10);
            m.c.edx = m.sp(0x88);
            m.c.esp = m.add(m.c.esp, 8);
            m.w32(0x2f_144e, m.sp(0x54), m.c.esi)?;
            m.c.edi = m.add(m.c.edi, 0x50);
            m.c.eax = m.add(m.c.eax, 0x20);
            m.c.edx = m.sub(m.c.edx, m.c.ecx);
            m.c.esi = 3;
            frame::transform(m, 0x2f_1460, [ECX, EDX, ESI])?;
            m.c.edx = m.sp(0x60);
            m.push(0x2f_14a7, m.c.edx)?;
            m.c.eax = m.sp(0x20);
            m.push(0x2f_14ac, m.c.eax)?;
            m.c.ecx = m.sp(0x88);
            m.push(0x2f_14b4, m.c.ecx)?;
            m.push(0x2f_14b5, m.c.edi)?;
            m.call(0x2f_14b6, TRIANGLE, 0x2f_14bb)
        }
        0x2f_14bb => {
            m.c.edx = m.stack(pc, 0x28)?;
            m.fld(0x2f_14bf, 0x142, m.c.edx.wrapping_add(0xc))?;
            m.w32(0x2f_14c2, m.sp(0x3c), m.c.eax)?;
            m.farith(0x2f_14c6, 0x043, arith_op::ADD, m.c.ebx.wrapping_add(0xc))?;
            m.c.eax = m.arg(0x2f_14c9, 0x10)?;
            m.c.esp = m.add(m.c.esp, 0x10);
            report(m, 0x2f_14cf, 0x30, EDI)
        }
        _ => STATIC_CLOSE.run(m),
    }
}

fn prepare(m: &mut M) -> Step {
    m.c.esi = m.arg(0x2f_1419, 0xc)?;
    m.c.edx = m.r32(0x2f_141c, m.c.esi)?;
    m.c.ecx = m.sp(0x1c);
    m.push(0x2f_1422, m.c.ecx)?;
    m.c.edx = m.add(m.c.edx, 0x10);
    m.push(0x2f_1426, m.c.edx)?;
    m.call(0x2f_1427, PREPARE, 0x2f_142c)
}

/// The end of both closest point queries, from the `fld st(0)` at `pc`: the
/// point is built at `[esp + out]` from the centre at `[centre]`, with the
/// callee's normal and distance 30h and 40h above it.
fn report(m: &mut M, pc: u32, out: u32, centre: frame::Reg) -> Step {
    // Offsets from the virtual body's `fld st(0)` at 0x2f134f.
    let at = |address: u32| address - 0x2f_134f + pc;
    let close = if pc == 0x2f_134f {
        CLOSEST_CLOSE
    } else {
        STATIC_CLOSE
    };
    let (normal, distance) = (out + 0x30, out + 0x40);
    m.fld_top(pc)?;
    m.farith(at(0x2f_1351), 0x040, arith_op::ADD, m.c.eax.wrapping_add(8))?;
    m.fcomp(at(0x2f_1354), 0x05c, m.sp(distance))?;
    if m.status_any(0x41) {
        m.fdrop(at(0x2f_13aa))?;
        return close.run(m);
    }
    m.fld(at(0x2f_135f), 0x143, m.c.ebx.wrapping_add(0xc))?;
    m.load_ps(at(0x2f_1362), 1, m.sp(normal))?;
    m.farith(at(0x2f_1367), 0x064, arith_op::SUB, m.sp(distance))?;
    m.c.ecx = m.arg(at(0x2f_136b), 0x14)?;
    m.c.edx = m.r32(at(0x2f_136e), m.c.ecx)?;
    m.c.eax = m.sp(out);
    m.fst(at(0x2f_1374), 0x15c, m.sp(0x18), true)?;
    m.load_ss(at(0x2f_1378), 0, m.sp(0x18))?;
    m.fld(at(0x2f_137e), 0x144, m.sp(distance))?;
    m.pick(2, 0, 0);
    m.freg(at(0x2f_1389), 0x0e1, arith_op::SUB, 0, 1)?;
    let base = *centre(m.c);
    m.load_ps(at(0x2f_138b), 0, base)?;
    m.mulps(at(0x2f_138e), 2, 1)?;
    m.addps(at(0x2f_1391), 0, 2)?;
    m.store_ps(at(0x2f_1394), 0, m.sp(out))?;
    m.fst(at(0x2f_1399), 0x15c, m.sp(out + 0xc), true)?;
    m.push(at(0x2f_139d), m.c.eax)?;
    m.store_ps(at(0x2f_139e), 1, m.sp(out + 0x14))?;
    m.fdrop(at(0x2f_13a3))?;
    let add = m.r32(at(0x2f_13a5), m.c.edx.wrapping_add(4))?;
    m.call(at(0x2f_13a5), add, at(0x2f_13a8))
}

pub(super) fn penetrations_method(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2f_1560 => {
            m.frame(pc)?;
            m.c.esp = m.sub(m.c.esp, 0x34);
            m.c.eax = m.r32(0x2f_1569, END)?;
            m.push(0x2f_156e, m.c.ebx)?;
            m.push(0x2f_156f, m.c.esi)?;
            m.c.esi = m.r32(0x2f_1570, HEAD)?;
            m.cmp(m.c.esi, m.c.eax);
            m.push(0x2f_1578, m.c.edi)?;
            METHOD_OPEN.open(m, LABEL)?;
            query_method(m)
        }
        0x2f_1583 => {
            METHOD_OPEN.commit(m)?;
            query_method(m)
        }
        0x2f_162d => {
            m.fld(pc, 0x146, m.c.esi.wrapping_add(0xc))?;
            m.c.eax = m.stack(0x2f_1630, 0x1c)?;
            m.farith(0x2f_1634, 0x040, arith_op::ADD, m.c.eax.wrapping_add(0xc))?;
            m.c.esp = m.add(m.c.esp, 0x10);
            m.fcomp(0x2f_163a, 0x05c, m.sp(0x30))?;
            if m.status_any(0x41) {
                return METHOD_CLOSE.run(m);
            }
            m.c.ecx = m.arg(0x2f_1645, 0x14)?;
            m.c.edx = m.r32(0x2f_1648, m.c.ecx)?;
            m.push(0x2f_164a, m.c.ebx)?;
            m.push(0x2f_164b, m.c.edi)?;
            let add = m.r32(0x2f_164c, m.c.edx.wrapping_add(4))?;
            m.call(0x2f_164c, add, 0x2f_164f)
        }
        0x2f_1665 => METHOD_CLOSE.resumed(m),
        _ => METHOD_CLOSE.run(m),
    }
}

/// Up to the triangle call: the centre in the triangle's space, which is
/// the transpose of its transform applied to the centre's offset.
fn query_method(m: &mut M) -> Step {
    m.c.edi = m.arg(0x2f_1597, 8)?;
    m.c.edx = m.r32(0x2f_159a, m.c.edi)?;
    m.c.ebx = m.arg(0x2f_159c, 0xc)?;
    m.c.eax = m.r32(0x2f_159f, m.c.ebx.wrapping_add(8))?;
    m.load_ps(0x2f_15a2, 3, m.c.eax.wrapping_add(0x40))?;
    m.load_ps(0x2f_15a6, 1, m.c.eax.wrapping_add(0x50))?;
    m.load_ps(0x2f_15aa, 5, m.c.eax.wrapping_add(0x30))?;
    m.load_ps(0x2f_15ae, 2, m.c.eax.wrapping_add(0x20))?;
    m.c.esi = m.r32(0x2f_15b2, m.c.ebx)?;
    m.c.eax = m.add(m.c.eax, 0x20);
    m.w32(0x2f_15b7, m.sp(0xc), m.c.edx)?;
    m.c.edx = m.r32(0x2f_15bb, m.c.edi.wrapping_add(8))?;
    m.load_ps(0x2f_15be, 0, m.c.edx.wrapping_add(0x50))?;
    m.subps(0x2f_15c2, 0, 1)?;
    m.pick(4, 3, 0x44);
    m.movaps(7, 3);
    m.movaps(1, 2);
    m.shufps(1, 5, 0x44);
    m.shufps(7, 3, 0xee);
    m.shufps(2, 5, 0xee);
    m.movaps(5, 1);
    m.c.eax = m.sp(0x20);
    m.push(0x2f_15e5, m.c.eax)?;
    m.c.ecx = m.add(m.c.ecx, 0x10);
    m.pick(3, 0, 0x55);
    m.push(0x2f_15f0, m.c.ecx)?;
    m.shufps(5, 4, 0xdd);
    m.mulps(0x2f_15f5, 5, 3)?;
    m.shufps(1, 4, 0x88);
    m.movaps(3, 0);
    m.c.ecx = m.c.esi.wrapping_add(0x10);
    m.movaps(6, 0);
    m.shufps(3, 0, 0);
    m.mulps(0x2f_1609, 1, 3)?;
    m.shufps(6, 0, 0xaa);
    m.shufps(2, 7, 0x88);
    m.push(0x2f_1614, m.c.ecx)?;
    m.c.edx = m.sp(0x1c);
    m.mulps(0x2f_1619, 2, 6)?;
    m.addps(0x2f_161c, 1, 5)?;
    m.addps(0x2f_161f, 1, 2)?;
    m.push(0x2f_1622, m.c.edx)?;
    m.store_ps(0x2f_1623, 1, m.sp(0x20))?;
    m.call(0x2f_1628, TRIANGLE, 0x2f_162d)
}

pub(super) fn penetrations_static(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2f_1690 => {
            m.frame(pc)?;
            m.c.esp = m.sub(m.c.esp, 0x44);
            m.c.ecx = m.r32(0x2f_1699, HEAD)?;
            let end = m.r32(0x2f_169f, END)?;
            m.cmp(m.c.ecx, end);
            m.push(0x2f_16a5, m.c.ebx)?;
            m.push(0x2f_16a6, m.c.esi)?;
            m.push(0x2f_16a7, m.c.edi)?;
            PAIR_OPEN.open(m, LABEL)?;
            prepare_pair(m)
        }
        0x2f_16b2 => {
            PAIR_OPEN.commit(m)?;
            prepare_pair(m)
        }
        0x2f_16e2 => {
            query_static(m)?;
            m.call(0x2f_1766, TRIANGLE, 0x2f_176b)
        }
        0x2f_176b => {
            m.fld(pc, 0x146, m.c.esi.wrapping_add(0xc))?;
            m.c.eax = m.stack(0x2f_176e, 0x24)?;
            m.farith(0x2f_1772, 0x040, arith_op::ADD, m.c.eax.wrapping_add(0xc))?;
            m.c.esp = m.add(m.c.esp, 0x18);
            m.fcomp(0x2f_1778, 0x05c, m.sp(0x40))?;
            if m.status_any(0x41) {
                return PAIR_CLOSE.run(m);
            }
            m.c.eax = m.arg(0x2f_1783, 0xc)?;
            m.c.ecx = m.arg(0x2f_1786, 0x14)?;
            m.c.edx = m.r32(0x2f_1789, m.c.ecx)?;
            m.push(0x2f_178b, m.c.eax)?;
            m.push(0x2f_178c, m.c.ebx)?;
            let add = m.r32(0x2f_178d, m.c.edx.wrapping_add(4))?;
            m.call(0x2f_178d, add, 0x2f_1790)
        }
        0x2f_17a6 => PAIR_CLOSE.resumed(m),
        _ => PAIR_CLOSE.run(m),
    }
}

fn prepare_pair(m: &mut M) -> Step {
    m.c.edx = m.arg(0x2f_16c6, 0xc)?;
    m.c.esi = m.r32(0x2f_16c9, m.c.edx)?;
    m.c.ebx = m.arg(0x2f_16cb, 8)?;
    m.c.ecx = m.r32(0x2f_16ce, m.c.ebx)?;
    m.c.eax = m.sp(0x10);
    m.push(0x2f_16d4, m.c.eax)?;
    m.c.edi = m.c.esi.wrapping_add(0x10);
    m.push(0x2f_16d8, m.c.edi)?;
    m.w32(0x2f_16d9, m.sp(0x14), m.c.ecx)?;
    m.call(0x2f_16dd, PREPARE, 0x2f_16e2)
}

/// [`query_method`]'s calculation as the static form schedules it.
fn query_static(m: &mut M) -> R {
    m.c.ecx = m.arg(0x2f_16e2, 0xc)?;
    m.c.eax = m.r32(0x2f_16e5, m.c.ecx.wrapping_add(8))?;
    m.load_ps(0x2f_16e8, 3, m.c.eax.wrapping_add(0x40))?;
    m.load_ps(0x2f_16ec, 1, m.c.eax.wrapping_add(0x50))?;
    m.c.edx = m.r32(0x2f_16f0, m.c.ebx.wrapping_add(8))?;
    m.load_ps(0x2f_16f3, 0, m.c.edx.wrapping_add(0x50))?;
    m.load_ps(0x2f_16f7, 2, m.c.eax.wrapping_add(0x20))?;
    m.load_ps(0x2f_16fb, 5, m.c.eax.wrapping_add(0x30))?;
    m.subps(0x2f_16ff, 0, 1)?;
    m.c.eax = m.add(m.c.eax, 0x20);
    m.pick(4, 3, 0x44);
    m.movaps(7, 3);
    m.movaps(1, 2);
    m.shufps(1, 5, 0x44);
    m.shufps(7, 3, 0xee);
    m.shufps(2, 5, 0xee);
    m.movaps(5, 1);
    m.c.eax = m.sp(0x38);
    m.push(0x2f_1725, m.c.eax)?;
    m.pick(3, 0, 0x55);
    m.shufps(5, 4, 0xdd);
    m.mulps(0x2f_1731, 5, 3)?;
    m.c.ecx = m.sp(0x1c);
    m.shufps(1, 4, 0x88);
    m.push(0x2f_173c, m.c.ecx)?;
    m.movaps(3, 0);
    m.movaps(6, 0);
    m.shufps(3, 0, 0);
    m.mulps(0x2f_1747, 1, 3)?;
    m.shufps(6, 0, 0xaa);
    m.shufps(2, 7, 0x88);
    m.c.edx = m.sp(0x30);
    m.mulps(0x2f_1756, 2, 6)?;
    m.addps(0x2f_1759, 1, 5)?;
    m.push(0x2f_175c, m.c.edi)?;
    m.addps(0x2f_175d, 1, 2)?;
    m.push(0x2f_1760, m.c.edx)?;
    m.store_ps(0x2f_1761, 1, m.sp(0x38))
}

pub(super) fn process(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2f_1080 => {
            m.frame(pc)?;
            m.c.esp = m.sub(m.c.esp, 0x64);
            m.c.eax = m.r32(0x2f_1089, END)?;
            m.push(0x2f_108e, m.c.ebx)?;
            m.w32(0x2f_108f, m.sp(0x10), m.c.ecx)?;
            m.c.ecx = m.r32(0x2f_1093, HEAD)?;
            m.cmp(m.c.ecx, m.c.eax);
            m.push(0x2f_109b, m.c.esi)?;
            m.push(0x2f_109c, m.c.edi)?;
            OPEN.open(m, LABEL)?;
            enter(m)
        }
        0x2f_10a7 => {
            OPEN.commit(m)?;
            enter(m)
        }
        0x2f_10d8 => {
            m.c.esp = m.add(m.c.esp, 8);
            vertices(m)
        }
        0x2f_117b => contact(m),
        0x2f_11f5 => {
            manifold::settle(m, pc, EBX, EAX)?;
            CLOSE.run(m)
        }
        0x2f_124f => CLOSE.resumed(m),
        _ => {
            m.w16(pc, m.c.ebx.wrapping_add(0xc), 0xffff)?;
            CLOSE.run(m)
        }
    }
}

fn enter(m: &mut M) -> Step {
    if let Some(grow) = manifold::reserve(m, 0x2f_10bb)? {
        return grow;
    }
    vertices(m)
}

/// Claim a contact and move the triangle into world space.
fn vertices(m: &mut M) -> Step {
    m.c.eax = m.r32(0x2f_10db, m.c.edi.wrapping_add(4))?;
    m.c.ecx = m.r32(0x2f_10de, m.c.edi)?;
    m.c.edx = m.arg(0x2f_10e0, 0xc)?;
    m.c.esi = m.c.eax.wrapping_mul(3);
    m.c.esi = m.shl(m.c.esi, 4);
    m.c.esi = m.add(m.c.esi, m.c.ecx);
    m.c.eax = m.inc(m.c.eax);
    m.w32(0x2f_10ec, m.c.edi.wrapping_add(4), m.c.eax)?;
    m.c.eax = m.arg(0x2f_10ef, 8)?;
    m.c.ecx = m.r32(0x2f_10f2, m.c.eax)?;
    m.c.edi = m.r32(0x2f_10f4, m.c.eax.wrapping_add(8))?;
    m.c.eax = m.r32(0x2f_10f7, m.c.edx.wrapping_add(8))?;
    m.w32(0x2f_10fa, m.sp(0x14), m.c.ecx)?;
    m.c.ecx = m.r32(0x2f_10fe, m.c.edx)?;
    m.w32(0x2f_1100, m.sp(0x1c), m.c.ecx)?;
    m.c.ecx = m.add(m.c.ecx, 0x10);
    m.c.edx = m.sp(0x40);
    m.c.edi = m.add(m.c.edi, 0x50);
    m.c.eax = m.add(m.c.eax, 0x20);
    m.c.edx = m.sub(m.c.edx, m.c.ecx);
    m.c.ebx = 3;
    frame::transform(m, 0x2f_1120, [ECX, EDX, EBX])?;
    m.c.ebx = m.stack(0x2f_1163, 0x18)?;
    m.c.edx = m.sp(0x20);
    m.push(0x2f_116b, m.c.edx)?;
    m.c.eax = m.c.ebx.wrapping_add(0x10);
    m.push(0x2f_116f, m.c.eax)?;
    m.c.ecx = m.sp(0x48);
    m.push(0x2f_1174, m.c.ecx)?;
    m.push(0x2f_1175, m.c.edi)?;
    m.call(0x2f_1176, TRIANGLE, 0x2f_117b)
}

/// Fill the claimed contact and give it to the manager, or give it back.
fn contact(m: &mut M) -> Step {
    m.c.edx = m.stack(0x2f_117b, 0x24)?;
    m.fld(0x2f_117f, 0x142, m.c.edx.wrapping_add(0xc))?;
    m.c.ecx = m.stack(0x2f_1182, 0x2c)?;
    m.farith(0x2f_1186, 0x041, arith_op::ADD, m.c.ecx.wrapping_add(0xc))?;
    m.c.edx = m.arg(0x2f_1189, 0x10)?;
    m.w32(0x2f_118c, m.sp(0x28), m.c.eax)?;
    m.c.esp = m.add(m.c.esp, 0x10);
    m.fld_top(0x2f_1193)?;
    m.farith(0x2f_1195, 0x042, arith_op::ADD, m.c.edx.wrapping_add(8))?;
    m.fcomp(0x2f_1198, 0x05c, m.sp(0x30))?;
    if m.status_any(0x41) {
        return miss(m);
    }
    m.fld(0x2f_11a3, 0x141, m.c.ecx.wrapping_add(0xc))?;
    m.load_ps(0x2f_11a6, 1, m.sp(0x20))?;
    m.farith(0x2f_11ab, 0x064, arith_op::SUB, m.sp(0x30))?;
    m.fst(0x2f_11af, 0x15c, m.sp(0x1c), true)?;
    m.load_ss(0x2f_11b3, 0, m.sp(0x1c))?;
    m.fld(0x2f_11b9, 0x144, m.sp(0x30))?;
    m.pick(2, 0, 0);
    m.freg(0x2f_11c4, 0x0e1, arith_op::SUB, 0, 1)?;
    m.load_ps(0x2f_11c6, 0, m.c.edi)?;
    m.mulps(0x2f_11c9, 2, 1)?;
    m.addps(0x2f_11cc, 0, 2)?;
    m.store_ps(0x2f_11cf, 0, m.c.esi)?;
    m.store_ps(0x2f_11d2, 1, m.c.esi.wrapping_add(0x10))?;
    m.fst(0x2f_11d6, 0x15e, m.c.esi.wrapping_add(0xc), true)?;
    let id = m.r16(0x2f_11d9, m.c.ebx.wrapping_add(0xc))?;
    m.cmp16(id, 0xffff);
    m.fdrop(0x2f_11df)?;
    if !m.zero_flag() {
        manifold::publish(m, 0x2f_11f5, EBX, EAX)?;
        return CLOSE.run(m);
    }
    m.c.ecx = m.r32(0x2f_11e3, m.c.ebx.wrapping_add(8))?;
    m.c.eax = m.r32(0x2f_11e6, m.c.ecx)?;
    m.push(0x2f_11e8, m.c.esi)?;
    m.push(0x2f_11e9, m.c.edx)?;
    m.c.edx = m.arg(0x2f_11ea, 0xc)?;
    m.push(0x2f_11ed, m.c.edx)?;
    m.c.edx = m.arg(0x2f_11ee, 8)?;
    m.push(0x2f_11f1, m.c.edx)?;
    let add = m.r32(0x2f_11f2, m.c.eax.wrapping_add(4))?;
    m.call(0x2f_11f2, add, 0x2f_11f5)
}

/// The triangle's release keeps the result in ECX and the agent in EBX.
fn miss(m: &mut M) -> Step {
    m.c.ecx = m.arg(0x2f_1214, 0x14)?;
    m.fdrop(0x2f_1217)?;
    m.c.eax = m.r32(0x2f_1219, m.c.ecx)?;
    m.decrement(0x2f_121b, m.c.eax.wrapping_add(4))?;
    m.c.eax = m.or(0, 0);
    m.c.eax = u32::from(m.r16(0x2f_1220, m.c.ebx.wrapping_add(0xc))?);
    m.cmp16(m.c.eax as u16, 0xffff);
    if m.zero_flag() {
        return CLOSE.run(m);
    }
    m.c.ecx = m.r32(0x2f_122a, m.c.ebx.wrapping_add(8))?;
    m.c.edx = m.r32(0x2f_122d, m.c.ecx)?;
    m.push(0x2f_122f, m.c.eax)?;
    let remove = m.r32(0x2f_1230, m.c.edx.wrapping_add(8))?;
    m.call(0x2f_1230, remove, 0x2f_1233)
}
