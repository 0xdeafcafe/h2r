//! Node boxes and world origin shifts: the x87 quantisation and the SSE
//! vector moves, instruction for instruction.

use super::{ARRAY_GROW, Fault, Op, Step};
use ir::SseOp::{AddPs, SubPs};

/// The quantisation's numerator, divided by each axis scale.
const RANGE: u32 = 0x45_dbc0;
/// The sign bits `xorps` negates a vector with.
const NEGATE: u32 = 0x41_24a0;

/// `fld dword [RANGE]`.
fn load_range(s: &mut Op, pc: u32) -> Fault {
    s.x87m(pc, &[0xd9, 0x05, 0xc0, 0xdb, 0x45, 0], RANGE)
}

/// `2e0000`: the bytes an AABB cache needs for the nodes.
pub(super) fn cache_size(s: &mut Op, _: u32) -> Step {
    s.c.eax = s.r32(s.c.ecx.wrapping_add(0x44))?;
    let markers = s.r32(s.c.ecx.wrapping_add(0x70))?;
    s.c.eax = s.sub(s.c.eax, markers);
    s.c.eax = s.c.eax.wrapping_mul(3).wrapping_mul(8).wrapping_add(0x24);
    s.ret(0)
}

/// `2e0020`: a node's world box from its six endpoint values.
pub(super) fn node_aabb(s: &mut Op, _: u32) -> Step {
    s.align()?;
    s.c.esp = s.sub(s.c.esp, 0x24);
    load_range(s, 0x2e_0029)?;
    s.c.eax = s.r32(s.c.ebp.wrapping_add(8))?;
    s.x87m(0x2e_0032, &[0xd8, 0x71, 0x30], s.c.ecx.wrapping_add(0x30))?;
    s.c.edx = s.r32(s.c.ecx.wrapping_add(0x4c))?;
    s.push_all(&[s.c.ebx, s.c.esi])?;
    // `movzx r, word [table + index * 4]`, the index a node's half.
    let endpoint = |s: &Op, table: u32, index: u32| s.r16(table.wrapping_add(index * 4));
    s.c.esi = s.r16(s.c.eax.wrapping_add(8))?;
    s.c.esi = endpoint(s, s.c.edx, s.c.esi)?;
    s.set_arg(0x14, s.c.esi)?;
    s.c.esi = s.r32(s.c.ecx.wrapping_add(0x58))?;
    s.push(s.c.edi)?;
    s.c.edi = s.r16(s.c.eax)?;
    s.c.edi = endpoint(s, s.c.esi, s.c.edi)?;
    s.c.ebx = s.r16(s.c.eax.wrapping_add(2))?;
    s.load_vector(2, s.c.ecx.wrapping_add(0x10))?;
    s.set_arg(0x2c, 0)?;
    s.x87m(0x2e_0061, &[0xdb, 0x44, 0x24, 0x18], s.sp(0x18))?;
    s.set_arg(0x18, s.c.edi)?;
    s.c.edi = s.r32(s.c.ecx.wrapping_add(0x64))?;
    s.c.ebx = endpoint(s, s.c.edi, s.c.ebx)?;
    s.fpu(0x2e_0070, &[0xd8, 0xc9])?;
    s.set_arg(0x1c, s.c.ebx)?;
    s.x87m(0x2e_0076, &[0xd9, 0x5c, 0x24, 0x20], s.sp(0x20))?;
    load_range(s, 0x2e_007a)?;
    s.x87m(0x2e_0080, &[0xd8, 0x71, 0x34], s.c.ecx.wrapping_add(0x34))?;
    s.x87m(0x2e_0083, &[0xdb, 0x44, 0x24, 0x18], s.sp(0x18))?;
    s.fpu(0x2e_0087, &[0xd8, 0xc9])?;
    s.x87m(0x2e_0089, &[0xd9, 0x5c, 0x24, 0x24], s.sp(0x24))?;
    load_range(s, 0x2e_008d)?;
    s.x87m(0x2e_0093, &[0xd8, 0x71, 0x38], s.c.ecx.wrapping_add(0x38))?;
    s.c.ecx = s.r16(s.c.eax.wrapping_add(0x0a))?;
    s.c.edx = endpoint(s, s.c.edx, s.c.ecx)?;
    s.c.ecx = s.r16(s.c.eax.wrapping_add(4))?;
    s.c.eax = s.r16(s.c.eax.wrapping_add(6))?;
    s.x87m(0x2e_00a6, &[0xd9, 0x5c, 0x24, 0x18], s.sp(0x18))?;
    s.x87m(0x2e_00aa, &[0xdb, 0x44, 0x24, 0x1c], s.sp(0x1c))?;
    s.set_arg(0x1c, s.c.edx)?;
    s.c.edx = endpoint(s, s.c.esi, s.c.ecx)?;
    s.c.ecx = endpoint(s, s.c.edi, s.c.eax)?;
    s.x87m(0x2e_00ba, &[0xd8, 0x4c, 0x24, 0x18], s.sp(0x18))?;
    s.c.eax = s.r32(s.c.ebp.wrapping_add(0x0c))?;
    s.x87m(0x2e_00c1, &[0xd9, 0x5c, 0x24, 0x28], s.sp(0x28))?;
    s.load_vector(0, s.sp(0x20))?;
    s.x87m(0x2e_00ca, &[0xdb, 0x44, 0x24, 0x1c], s.sp(0x1c))?;
    s.set_arg(0x1c, s.c.edx)?;
    s.c.edi = s.pop()?;
    s.set_arg(0x28, 0)?;
    s.fpu(0x2e_00db, &[0xd8, 0xca])?;
    s.c.esi = s.pop()?;
    s.packed(0x2e_00de, SubPs, 0, 2)?;
    s.store_vector(s.c.eax, 0)?;
    s.x87m(0x2e_00e4, &[0xd9, 0x5c, 0x24, 0x18], s.sp(0x18))?;
    s.c.ebx = s.pop()?;
    s.x87m(0x2e_00e9, &[0xdb, 0x44, 0x24, 0x10], s.sp(0x10))?;
    s.set_arg(0x10, s.c.ecx)?;
    s.fpu(0x2e_00f1, &[0xd8, 0xc9])?;
    s.x87m(0x2e_00f3, &[0xd9, 0x5c, 0x24, 0x18], s.sp(0x18))?;
    s.fpu(0x2e_00f7, &[0xdd, 0xd8])?;
    s.fpu(0x2e_00f9, &[0xdd, 0xd8])?;
    s.x87m(0x2e_00fb, &[0xdb, 0x44, 0x24, 0x10], s.sp(0x10))?;
    s.x87m(0x2e_00ff, &[0xd8, 0x4c, 0x24, 0x0c], s.sp(0x0c))?;
    s.x87m(0x2e_0103, &[0xd9, 0x5c, 0x24, 0x1c], s.sp(0x1c))?;
    s.load_vector(1, s.sp(0x14))?;
    s.packed(0x2e_010c, SubPs, 1, 2)?;
    s.store_vector(s.c.eax.wrapping_add(0x10), 1)?;
    s.leave(8)
}

/// `2e0120`: move the broadphase's origin by the negated shift.
pub(super) fn shift_broadphase(s: &mut Op, pc: u32) -> Step {
    if pc == 0x2e_0156 {
        return shifted(s);
    }
    s.align()?;
    s.c.esp = s.sub(s.c.esp, 0x2c);
    s.c.eax = s.r32(s.c.ebp.wrapping_add(8))?;
    s.load_vector(1, s.c.eax)?;
    s.c.eax = s.r32(s.c.ebp.wrapping_add(0x10))?;
    s.load_vector(0, NEGATE)?;
    s.push(s.c.esi)?;
    s.c.esi = s.c.ecx;
    s.c.edx = s.r32(s.c.esi)?;
    s.push(s.c.eax)?;
    s.c.ecx = s.sp(0x24);
    s.push(s.c.ecx)?;
    s.c.eax = s.sp(0x18);
    s.xorps(1, 0);
    s.push(s.c.eax)?;
    s.c.ecx = s.c.esi;
    s.store_vector(s.sp(0x1c), 1)?;
    s.virtual_call(s.c.edx, 0x28, 0x2e_0156)
}

fn shifted(s: &mut Op) -> Step {
    load_range(s, 0x2e_0156)?;
    s.load_vector(1, s.c.esi.wrapping_add(0x10))?;
    s.load_vector(0, s.sp(0x20))?;
    s.packed(0x2e_0165, AddPs, 1, 0)?;
    s.store_vector(s.c.esi.wrapping_add(0x10), 1)?;
    s.x87m(0x2e_016c, &[0xd8, 0x76, 0x30], s.c.esi.wrapping_add(0x30))?;
    s.load_vector(2, s.c.esi.wrapping_add(0x10))?;
    s.c.ecx = s.r32(s.c.ebp.wrapping_add(0x0c))?;
    s.set_arg(0x1c, 0)?;
    s.x87m(0x2e_017e, &[0xd9, 0x5c, 0x24, 0x10], s.sp(0x10))?;
    load_range(s, 0x2e_0182)?;
    s.x87m(0x2e_0188, &[0xd8, 0x76, 0x34], s.c.esi.wrapping_add(0x34))?;
    s.x87m(0x2e_018b, &[0xd9, 0x5c, 0x24, 0x14], s.sp(0x14))?;
    load_range(s, 0x2e_018f)?;
    s.x87m(0x2e_0195, &[0xd8, 0x76, 0x38], s.c.esi.wrapping_add(0x38))?;
    s.x87m(0x2e_0198, &[0xd9, 0x5c, 0x24, 0x18], s.sp(0x18))?;
    s.load_vector(1, s.sp(0x10))?;
    s.packed(0x2e_01a1, AddPs, 2, 1)?;
    s.store_vector(s.c.esi.wrapping_add(0x20), 2)?;
    s.load_vector(1, NEGATE)?;
    s.xorps(0, 1);
    s.store_vector(s.c.ecx, 0)?;
    s.c.esi = s.pop()?;
    s.leave(0x0c)
}

/// `2e1640`: quantise the shift to an even step on each axis, then move every
/// interior endpoint by it, listing the objects whose endpoints leave range.
pub(super) fn shift_objects(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x2e_1724 => {
            s.c.esp = s.add(s.c.esp, 8);
            append_low(s)
        }
        0x2e_1772 => {
            s.c.esp = s.add(s.c.esp, 8);
            append_high(s)
        }
        _ => {
            quantise(s)?;
            axis(s)
        }
    }
}

fn quantise(s: &mut Op) -> Fault {
    s.align()?;
    s.c.esp = s.sub(s.c.esp, 0x34);
    s.c.eax = s.r32(s.c.ebp.wrapping_add(8))?;
    s.load_vector(0, s.c.eax)?;
    s.push_all(&[s.c.ebx, s.c.esi, s.c.edi])?;
    s.set_arg(0x10, s.c.ecx)?;
    s.store_vector(s.sp(0x30), 0)?;
    s.c.edx = s.c.ecx.wrapping_add(0x30);
    s.c.eax = s.zero();
    loop {
        let from = s.sp(0x30).wrapping_add(s.c.eax);
        s.x87m(0x2e_1660, &[0xd9, 0x44, 0x04, 0x30], from)?;
        s.x87m(0x2e_1664, &[0xd8, 0x0a], s.c.edx)?;
        s.x87m(0x2e_1666, &[0xd9, 0x5c, 0x24, 0x18], s.sp(0x18))?;
        s.x87m(0x2e_166a, &[0xd9, 0x44, 0x24, 0x18], s.sp(0x18))?;
        s.x87m(0x2e_166e, &[0xdb, 0x5c, 0x24, 0x14], s.sp(0x14))?;
        s.c.esi = s.arg(0x14)?;
        s.c.esi = s.and(s.c.esi, 0xffff_fffe);
        s.set_arg(0x18, s.c.esi)?;
        s.x87m(0x2e_167d, &[0xdb, 0x44, 0x24, 0x18], s.sp(0x18))?;
        s.w32(s.sp(0x24).wrapping_add(s.c.eax), s.c.esi)?;
        s.c.eax = s.add(s.c.eax, 4);
        s.x87m(0x2e_1688, &[0xd8, 0x32], s.c.edx)?;
        s.c.edx = s.add(s.c.edx, 4);
        s.cmp(s.c.eax, 0x0c);
        let to = s.sp(0x2c).wrapping_add(s.c.eax);
        s.x87m(0x2e_1690, &[0xd9, 0x5c, 0x04, 0x2c], to)?;
        if !s.less() {
            break;
        }
    }
    s.c.edx = s.r32(s.c.ebp.wrapping_add(0x0c))?;
    s.load_vector(0, s.sp(0x30))?;
    s.c.esi = s.r32(s.c.ebp.wrapping_add(0x10))?;
    s.store_vector(s.c.edx, 0)?;
    s.c.eax = s.zero();
    s.c.edx = s.c.ecx.wrapping_add(0x50);
    s.set_arg(0x18, s.c.eax)?;
    s.set_arg(0x0c, s.c.edx)
}

/// `2e16b1`: axis `eax`, its `{data, size}` at `edx - 4`.
fn axis(s: &mut Op) -> Step {
    loop {
        s.c.edi = s.r32(s.sp(0x24).wrapping_add(s.c.eax.wrapping_mul(4)))?;
        s.c.ebx = s.r32(s.c.edx)?;
        s.set_arg(0x1c, s.c.edi)?;
        s.c.edi = 1;
        s.c.ebx = s.dec(s.c.ebx);
        s.cmp(s.c.ebx, s.c.edi);
        s.set_arg(0x14, s.c.edi)?;
        if !s.not_greater() {
            return endpoints(s);
        }
        if let Some(done) = next_axis(s)? {
            return Ok(done);
        }
    }
}

/// `2e17ad`: the next axis, or the return.
fn next_axis(s: &mut Op) -> Fault<Option<runtime::TransferAbi>> {
    s.c.eax = s.inc(s.c.eax);
    s.c.edx = s.add(s.c.edx, 0x0c);
    s.cmp(s.c.eax, 3);
    s.set_arg(0x18, s.c.eax)?;
    s.set_arg(0x0c, s.c.edx)?;
    if s.less() {
        return Ok(None);
    }
    s.c.edi = s.pop()?;
    s.c.esi = s.pop()?;
    s.c.ebx = s.pop()?;
    s.leave(0x0c).map(Some)
}

/// `2e16d0`: the interior endpoints of one axis, from endpoint `edi`.
fn endpoints(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.edx.wrapping_sub(4))?;
    s.c.ebx = s.c.eax.wrapping_add(s.c.edi.wrapping_mul(4));
    s.c.eax = s.r16(s.c.ebx)?;
    s.cmp(s.c.eax, 1);
    if s.not_greater() {
        return next_endpoint(s);
    }
    s.cmp(s.c.eax, 0xfffc);
    if !s.less() {
        return next_endpoint(s);
    }
    s.c.edi = s.arg(0x1c)?;
    s.c.edi = s.add(s.c.edi, s.c.eax);
    if s.sf() {
        s.c.edx = s.r16(s.c.ebx.wrapping_add(2))?;
        s.c.eax = s.and(s.c.eax, 1);
        s.c.edx = s.shl(s.c.edx, 4);
        s.c.edi = s.c.eax;
        s.c.eax = s.r32(s.c.ecx.wrapping_add(0x40))?;
        s.c.ecx = s.c.edx.wrapping_add(s.c.eax).wrapping_add(0x0c);
        s.c.edx = s.r32(s.c.esi.wrapping_add(8))?;
        s.c.eax = s.r32(s.c.esi.wrapping_add(4))?;
        s.c.edx = s.and(s.c.edx, 0x7fff_ffff);
        s.cmp(s.c.eax, s.c.edx);
        s.set_arg(0x20, s.c.ecx)?;
        if s.zf() {
            return s.grow(s.c.esi, 0x2e_1724);
        }
        return append_low(s);
    }
    s.cmp(s.c.edi, 0xfffc);
    if s.less() {
        return store_endpoint(s);
    }
    s.c.ecx = s.r32(s.c.ecx.wrapping_add(0x40))?;
    s.c.eax = s.and(s.c.eax, 1);
    s.c.eax = s.or(s.c.eax, 0xfffc);
    s.c.edi = s.c.eax;
    s.c.eax = s.r16(s.c.ebx.wrapping_add(2))?;
    s.c.eax = s.shl(s.c.eax, 4);
    s.c.edx = s.c.eax.wrapping_add(s.c.ecx).wrapping_add(0x0c);
    s.c.eax = s.r32(s.c.esi.wrapping_add(8))?;
    s.c.ecx = s.r32(s.c.esi.wrapping_add(4))?;
    s.c.eax = s.and(s.c.eax, 0x7fff_ffff);
    s.cmp(s.c.ecx, s.c.eax);
    s.set_arg(0x20, s.c.edx)?;
    if s.zf() {
        s.push_all(&[4, s.c.esi])?;
        return s.call(ARRAY_GROW, 0x2e_1772);
    }
    append_high(s)
}

fn append_low(s: &mut Op) -> Step {
    s.c.edx = s.arg(0x20)?;
    s.c.eax = s.r32(s.c.esi.wrapping_add(4))?;
    s.c.ecx = s.r32(s.c.esi)?;
    s.c.edx = s.r32(s.c.edx)?;
    s.w32(s.c.ecx.wrapping_add(s.c.eax.wrapping_mul(4)), s.c.edx)?;
    appended(s)
}

fn append_high(s: &mut Op) -> Step {
    s.c.eax = s.arg(0x20)?;
    s.c.ecx = s.r32(s.c.esi.wrapping_add(4))?;
    s.c.edx = s.r32(s.c.esi)?;
    s.c.eax = s.r32(s.c.eax)?;
    s.w32(s.c.edx.wrapping_add(s.c.ecx.wrapping_mul(4)), s.c.eax)?;
    appended(s)
}

/// `2e1783`.
fn appended(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.esi.wrapping_add(4))?;
    s.c.ecx = s.arg(0x10)?;
    s.c.edx = s.arg(0x0c)?;
    s.c.eax = s.inc(s.c.eax);
    s.w32(s.c.esi.wrapping_add(4), s.c.eax)?;
    store_endpoint(s)
}

/// `2e1792`.
fn store_endpoint(s: &mut Op) -> Step {
    s.w16(s.c.ebx, s.c.edi)?;
    s.c.edi = s.arg(0x14)?;
    next_endpoint(s)
}

/// `2e1799`.
fn next_endpoint(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.edx)?;
    s.c.edi = s.inc(s.c.edi);
    s.c.eax = s.dec(s.c.eax);
    s.cmp(s.c.edi, s.c.eax);
    s.set_arg(0x14, s.c.edi)?;
    if s.less() {
        return endpoints(s);
    }
    s.c.eax = s.arg(0x18)?;
    match next_axis(s)? {
        Some(done) => Ok(done),
        None => axis(s),
    }
}
