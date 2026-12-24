//! Closest approach of two capsules' segments: `a` from `edi` along `esi`,
//! `b` from `ecx` along a second direction.

use runtime::{GuestFault, TransferAbi};

use super::fpu::*;
use super::sse::*;

type Exit = Result<TransferAbi, GuestFault>;
type Done = Result<(), GuestFault>;

const HALF: u32 = 0x0045_dbbc;
/// The distance standing for an end that was not tried.
const FAR: u32 = 0x0044_aed4;
/// `0x11e000`: a point's squared distance to a segment, in `xmm0`.
const POINT_TO_LINE: u32 = 0x0011_e000;
/// `0x11e5e0`: whether a point is within a radius of a segment, in `al`.
const POINT_IN_PILL: u32 = 0x0011_e5e0;

/// The terms shared by both entries once `xmm4..6` hold `b - a`, `xmm1..3`
/// the cross of the directions and `xmm7` its squared length: each segment's
/// parameter of closest approach, `a`'s in `xmm0` and `b`'s in `xmm1`.
/// `dir` is `b`'s direction and `first` and `second` two scratch slots; the
/// intersection test's copy (`early`) orders two products differently.
fn parameters(o: &mut Op<'_>, dir: u32, [first, second]: [u32; 2], early: bool) -> Done {
    let (sp, a) = (o.c.esp, o.c.esi);
    o.load(0, ONE, 0)?;
    o.div(0, 7)?;
    for r in [1, 2, 3] {
        o.mul(r, 0)?;
    }
    o.load(0, dir, 4)?;
    o.mov(7, 1);
    o.mul(0, 4)?;
    o.store(sp, first, 2)?;
    if early {
        o.load(2, dir, 0)?;
        o.mul(2, 4)?;
        o.store(sp, second, 3)?;
        o.load(3, dir, 0)?;
        o.mov(1, 6);
        o.mulm(1, dir, 8)?;
        o.sub(1, 0)?;
        o.mul(1, 7)?;
        o.mul(3, 6)?;
        o.mov(0, 5);
        o.mulm(0, dir, 8)?;
        o.sub(2, 0)?;
    } else {
        o.store(sp, second, 3)?;
        o.load(3, dir, 0)?;
        o.mov(1, 6);
        o.mulm(1, dir, 8)?;
        o.sub(1, 0)?;
        o.mov(2, 4);
        o.mulm(2, dir, 0)?;
        o.mul(1, 7)?;
        o.mov(0, 5);
        o.mulm(0, dir, 8)?;
        o.sub(2, 0)?;
    }
    o.mulm(2, sp, first)?;
    o.load(0, dir, 4)?;
    if !early {
        o.mul(3, 6)?;
    }
    o.mul(0, 5)?;
    o.sub(0, 3)?;
    o.mulm(0, sp, second)?;
    o.load(3, a, 0)?;
    o.add(0, 2)?;
    o.load(2, a, 8)?;
    o.add(0, 1)?;
    o.load(1, a, 4)?;
    o.mul(1, 4)?;
    o.mul(2, 6)?;
    o.sub(2, 1)?;
    o.load(1, a, 8)?;
    o.mul(1, 5)?;
    o.mul(3, 4)?;
    o.load(4, a, 0)?;
    o.sub(3, 1)?;
    o.load(1, a, 4)?;
    o.mulm(3, sp, first)?;
    o.mul(1, 5)?;
    o.mul(4, 6)?;
    o.sub(1, 4)?;
    o.mulm(1, sp, second)?;
    Ok(())
}

/// The cross product of the two directions and its squared length, stored
/// for the parallel test.
fn cross(o: &mut Op<'_>, dir: u32, slot: u32) -> Done {
    let (sp, a, from, to) = (o.c.esp, o.c.esi, o.c.edi, o.c.ecx);
    o.load(1, a, 4)?;
    o.load(0, dir, 4)?;
    o.mulm(0, a, 8)?;
    o.mulm(1, dir, 8)?;
    o.load(2, a, 8)?;
    o.mulm(2, dir, 0)?;
    o.load(3, dir, 4)?;
    o.mulm(3, a, 0)?;
    o.load(5, to, 0)?;
    o.load(6, to, 4)?;
    o.load(4, to, 8)?;
    o.subm(5, from, 0)?;
    o.subm(6, from, 4)?;
    o.subm(4, from, 8)?;
    o.sub(1, 0)?;
    o.load(0, a, 0)?;
    o.mulm(0, dir, 8)?;
    o.sub(2, 0)?;
    o.load(0, a, 4)?;
    o.mulm(0, dir, 0)?;
    o.sub(3, 0)?;
    o.mov(7, 3);
    o.mul(7, 3)?;
    for r in [2, 1] {
        o.mov(0, r);
        o.mul(0, r)?;
        o.add(7, 0)?;
    }
    o.store(sp, slot, 7)
}

/// Whether the parameter in `xmm{r}` is outside `0..1`, with zero in `xmm2`
/// and one in `xmm{one}`; retail keeps the answer in a byte register.
fn outside(o: &mut Op<'_>, r: usize, one: usize, reg: Reg) -> Result<bool, GuestFault> {
    let out = o.above(2, o.lane(r))? || o.above(r, o.lane(one))?;
    if !out {
        logic_flags(o.c, 0);
    }
    let value = reg(o.c);
    *value = (*value & !0xff) | u32::from(out);
    Ok(out)
}

fn low_byte_set(o: &mut Op<'_>, value: u32) -> bool {
    logic_flags(o.c, value as u8 as i8 as u32);
    value as u8 != 0
}

/// Clamp `xmm{r}` between `xmm{zero}` and `xmm2`, which holds one.
fn clamp(o: &mut Op<'_>, r: usize, zero: usize) -> Done {
    if o.above(zero, o.lane(r))? {
        o.mov(r, zero);
    } else if o.above(r, o.lane(2))? {
        o.mov(r, 2);
    }
    Ok(())
}

/// The distance between the midpoints of the overlap of two parallel
/// segments' projections: the parameter on `a` in `xmm0`, or zero when `a`
/// is a point. `dot` and `spare` are the registers each copy uses.
fn parallel_parameter(o: &mut Op<'_>, dot: usize, spare: usize) -> Done {
    let a = o.c.esi;
    o.comiss(0, o.word(EPSILON, 0)?)?;
    if o.c.eflags & 0x41 != 0 {
        o.zero(0);
        return Ok(());
    }
    if spare == 3 {
        o.load(2, ONE, 0)?;
    }
    o.load(spare, a, 4)?;
    o.mov(1, 2);
    o.div(1, 0)?;
    o.load(0, a, 8)?;
    o.mul(spare, 6)?;
    o.mul(0, 4)?;
    o.add(0, spare)?;
    o.load(spare, a, 0)?;
    o.mul(spare, 5)?;
    o.add(0, spare)?;
    o.zero(spare);
    o.mul(0, 1)?;
    o.comiss(spare, o.lane(0))?;
    let below = o.c.eflags & 0x41 == 0;
    o.mul(1, dot)?;
    o.add(1, 0)?;
    if below {
        o.mov(0, spare);
    } else if o.above(0, o.lane(2))? {
        o.mov(0, 2);
    }
    clamp(o, 1, spare)?;
    o.add(1, 0)?;
    o.mulm(1, HALF, 0)?;
    o.mov(0, 1);
    Ok(())
}

/// `xmm{d}` = `dir . dir`, using `xmm{t}`.
fn length_squared(o: &mut Op<'_>, dir: u32, d: usize, t: usize) -> Done {
    o.load(1, dir, 8)?;
    o.load(d, dir, 4)?;
    o.mov(t, 1);
    o.mul(t, 1)?;
    o.load(1, dir, 0)?;
    o.mul(d, d)?;
    o.add(d, t)?;
    o.mov(t, 1);
    o.mul(t, 1)?;
    o.add(d, t)?;
    o.comiss(d, o.word(EPSILON, 0)?)
}

/// `0x11e130(ecx = b, eax = b's direction, edi = a, esi = a's direction)`:
/// the squared distance between the segments, in `xmm0`.
pub(super) fn segment_distance(o: &mut Op<'_>) -> Exit {
    let dir = o.c.eax;
    o.sub_from(esp, 0x18);
    o.push(o.c.ebx)?;
    cross(o, dir, 0xc)?;
    o.fld(0x0011_e1b7, o.c.esp, 0xc)?;
    o.funary(0x0011_e1bb, unary_op::ABS)?;
    o.bound(0x0011_e1bd, EPSILON)?;
    if o.ja() {
        return parallel_segments(o);
    }
    parameters(o, dir, [0x14, 0x18], false)?;
    let sp = o.c.esp;
    o.load(4, ONE, 0)?;
    o.mul(2, 7)?;
    o.add(1, 3)?;
    o.add(1, 2)?;
    o.zero(2);
    o.comiss(2, o.lane(0))?;
    o.store(sp, 4, 1)?; // Between retail's first `comiss` and its branch.
    let a_out = outside(o, 0, 4, edx)?;
    outside(o, 1, 4, ebx)?;
    if !low_byte_set(o, o.c.edx) && !low_byte_set(o, o.c.ebx) {
        return between(o);
    }
    low_byte_set(o, o.c.edx);
    o.load(3, FAR, 0)?;
    o.store(sp, 8, 3)?;
    o.store(sp, 0xc, 3)?;
    if !a_out {
        return try_b(o);
    }
    if !o.above(2, o.lane(0))? {
        o.mov(2, 4);
    }
    let (a, from) = (o.c.esi, o.c.edi);
    for (off, to) in [(0, 0x10), (4, 0x14), (8, 0x18)] {
        o.load(0, a, off)?;
        o.mul(0, 2)?;
        o.addm(0, from, off)?;
        if off == 8 {
            o.c.edx = sp.wrapping_add(0x10);
        }
        o.store(sp, to, 0)?;
    }
    o.call(POINT_TO_LINE, 0x0011_e341)
}

/// Try `b`'s nearer end against `a`, then take the nearer of both tries.
fn try_b(o: &mut Op<'_>) -> Exit {
    let sp = o.c.esp;
    if low_byte_set(o, o.c.ebx) {
        if !o.above(2, o.lane(1))? {
            o.mov(2, 4);
        }
        let (dir, to) = (o.c.eax, o.c.ecx);
        o.load(0, dir, 0)?;
        o.mul(0, 2)?;
        o.addm(0, to, 0)?;
        o.store(sp, 0x10, 0)?;
        o.load(0, dir, 4)?;
        o.mul(0, 2)?;
        o.mulm(2, dir, 8)?;
        o.addm(0, to, 4)?;
        o.addm(2, to, 8)?;
        o.c.eax = o.c.esi;
        o.c.ecx = o.c.edi;
        o.c.edx = sp.wrapping_add(0x10);
        o.store(sp, 0x14, 0)?;
        o.store(sp, 0x18, 2)?;
        return o.call(POINT_TO_LINE, 0x0011_e3a7);
    }
    nearer(o)
}

fn nearer(o: &mut Op<'_>) -> Exit {
    let sp = o.c.esp;
    o.load(1, sp, 8)?;
    o.load(0, sp, 0xc)?;
    if !o.above(1, o.lane(0))? {
        o.mov(0, 1);
    }
    leave_distance(o)
}

fn leave_distance(o: &mut Op<'_>) -> Exit {
    o.c.ebx = o.pop()?;
    o.add_to(esp, 0x18);
    o.ret(0)
}

pub(super) fn segment_distance_after(o: &mut Op<'_>) -> Exit {
    let sp = o.c.esp;
    if o.pc == 0x0011_e341 {
        o.load(1, sp, 4)?;
        o.zero(2);
        o.load(4, ONE, 0)?;
        o.store(sp, 8, 0)?;
        try_b(o)
    } else {
        o.store(sp, 0xc, 0)?;
        nearer(o)
    }
}

/// Both parameters are inside: the distance between those two points.
fn between(o: &mut Op<'_>) -> Exit {
    let (a, from, to, dir) = (o.c.esi, o.c.edi, o.c.ecx, o.c.eax);
    o.load(3, a, 0)?;
    o.load(4, a, 4)?;
    o.load(5, a, 8)?;
    o.load(2, dir, 4)?;
    o.mul(3, 0)?;
    o.addm(3, from, 0)?;
    o.mul(4, 0)?;
    o.addm(4, from, 4)?;
    o.mul(5, 0)?;
    o.load(0, dir, 0)?;
    o.addm(5, from, 8)?;
    o.mul(0, 1)?;
    o.addm(0, to, 0)?;
    o.mul(2, 1)?;
    o.mulm(1, dir, 8)?;
    o.addm(1, to, 8)?;
    o.addm(2, to, 4)?;
    o.sub(0, 3)?;
    o.mov(3, 0);
    o.sub(1, 5)?;
    o.mov(0, 1);
    o.mul(0, 1)?;
    o.sub(2, 4)?;
    o.mov(1, 2);
    o.mul(1, 2)?;
    o.add(0, 1)?;
    o.mov(1, 3);
    o.mul(1, 3)?;
    o.add(0, 1)?;
    leave_distance(o)
}

fn parallel_segments(o: &mut Op<'_>) -> Exit {
    let (a, dir) = (o.c.esi, o.c.eax);
    let sp = o.c.esp;
    o.load(3, a, 0)?;
    o.mulm(3, dir, 0)?;
    o.load(0, a, 8)?;
    o.mulm(0, dir, 8)?;
    o.load(1, a, 8)?;
    o.load(2, a, 0)?;
    o.add(3, 0)?;
    o.load(0, a, 4)?;
    o.mulm(0, dir, 4)?;
    o.add(3, 0)?;
    o.load(0, a, 4)?;
    o.mov(7, 1);
    o.mul(7, 1)?;
    o.mul(0, 0)?;
    o.mov(1, 2);
    o.mul(1, 2)?;
    o.load(2, ONE, 0)?;
    o.add(0, 7)?;
    o.add(0, 1)?;
    parallel_parameter(o, 3, 7)?;

    // And on `b`.
    length_squared(o, dir, 2, 7)?;
    if o.c.eflags & 0x41 != 0 {
        o.zero(1);
        o.store(sp, 4, 1)?;
    } else {
        o.load(7, ONE, 0)?;
        o.mulm(4, dir, 8)?;
        o.mov(1, 7);
        o.div(1, 2)?;
        o.load(2, dir, 4)?;
        o.mul(2, 6)?;
        o.load(6, dir, 0)?;
        o.mul(6, 5)?;
        o.add(2, 6)?;
        o.add(2, 4)?;
        o.zero(4);
        o.mul(2, 1)?;
        o.store(sp, 0xc, 2)?;
        o.load(5, sp, 0xc)?;
        o.mov(2, 4);
        o.sub(2, 5)?;
        o.comiss(4, o.lane(2))?;
        let below = o.c.eflags & 0x41 == 0;
        o.mul(1, 3)?;
        o.add(1, 2)?;
        if below {
            o.mov(2, 4);
        } else if o.above(2, o.lane(7))? {
            o.mov(2, 7);
        }
        if !o.above(4, o.lane(1))? {
            let over = o.above(1, o.lane(7))?;
            o.mov(4, 7);
            if !over {
                o.mov(4, 1);
            }
        }
        o.add(4, 2)?;
        o.mulm(4, HALF, 0)?;
        o.store(sp, 4, 4)?;
    }
    o.load(1, sp, 4)?;
    between(o)
}

/// `0x11ea30(ecx = b, edx = b's direction, edi = a, esi = a's direction,
/// radius)`: whether the two capsules touch.
pub(super) fn pills_intersect(o: &mut Op<'_>) -> Exit {
    let dir = o.c.edx;
    o.sub_from(esp, 0x1c);
    o.push(o.c.ebx)?;
    cross(o, dir, 4)?;
    o.fld(0x0011_eab7, o.c.esp, 4)?;
    o.funary(0x0011_eabb, unary_op::ABS)?;
    o.bound(0x0011_eabd, EPSILON)?;
    if o.ja() {
        return parallel_pills(o);
    }
    parameters(o, dir, [0xc, 0x10], true)?;
    o.add(1, 3)?;
    o.load(3, ONE, 0)?;
    o.mul(2, 7)?;
    o.add(1, 2)?;
    o.zero(2);
    outside(o, 0, 3, eax)?;
    outside(o, 1, 3, ebx)?;
    let (a, from, sp) = (o.c.esi, o.c.edi, o.c.esp);
    if low_byte_set(o, o.c.eax) {
        o.comiss(2, o.lane(0))?;
        let below = o.c.eflags & 0x41 == 0;
        o.mov(0, 2);
        if !below {
            o.mov(0, 3);
        }
        low_byte_set(o, o.c.ebx);
        let skip = o.c.ebx as u8 == 0;
        for (off, to) in [(0, 8), (4, 0xc), (8, 0x10)] {
            o.load(4, a, off)?;
            o.mul(4, 0)?;
            o.addm(4, from, off)?;
            o.store(sp, to, 4)?;
        }
        if !skip {
            end_of_b(o)?;
        }
        return try_ends(o);
    }
    if low_byte_set(o, o.c.ebx) {
        end_of_b(o)?;
        return try_ends(o);
    }
    touching(o)
}

/// `b`'s nearer end into `[esp+0x14]`.
fn end_of_b(o: &mut Op<'_>) -> Done {
    let (dir, to, sp) = (o.c.edx, o.c.ecx, o.c.esp);
    if !o.above(2, o.lane(1))? {
        o.mov(2, 3);
    }
    o.load(0, dir, 0)?;
    o.mul(0, 2)?;
    o.addm(0, to, 0)?;
    o.store(sp, 0x14, 0)?;
    o.load(0, dir, 4)?;
    o.mul(0, 2)?;
    o.mulm(2, dir, 8)?;
    o.addm(0, to, 4)?;
    o.addm(2, to, 8)?;
    o.store(sp, 0x18, 0)?;
    o.store(sp, 0x1c, 2)
}

fn try_ends(o: &mut Op<'_>) -> Exit {
    let a_out = low_byte_set(o, o.c.eax);
    o.push(o.c.ebp)?;
    o.c.ebp = o.word(o.c.esp, 0x28)?;
    if a_out {
        o.push(o.c.ebp)?;
        o.c.eax = o.c.esp.wrapping_add(0x10);
        return o.call(POINT_IN_PILL, 0x0011_ec75);
    }
    try_second(o)
}

fn try_second(o: &mut Op<'_>) -> Exit {
    if low_byte_set(o, o.c.ebx) {
        o.push(o.c.ebp)?;
        o.c.eax = o.c.esp.wrapping_add(0x1c);
        o.c.edx = o.c.esi;
        o.c.ecx = o.c.edi;
        return o.call(POINT_IN_PILL, 0x0011_ec8b);
    }
    tried(o, false)
}

fn tried(o: &mut Op<'_>, hit: bool) -> Exit {
    o.c.ebp = o.pop()?;
    answer(o, hit)
}

fn answer(o: &mut Op<'_>, hit: bool) -> Exit {
    if hit {
        o.c.eax = 1;
    } else {
        o.c.eax = 0;
        logic_flags(o.c, 0);
    }
    o.c.ebx = o.pop()?;
    o.add_to(esp, 0x1c);
    o.ret(4)
}

pub(super) fn pills_intersect_after(o: &mut Op<'_>) -> Exit {
    let al = o.c.eax;
    if low_byte_set(o, al) {
        tried(o, true)
    } else if o.pc == 0x0011_ec75 {
        try_second(o)
    } else {
        tried(o, false)
    }
}

/// The points at both parameters are within the radius.
fn touching(o: &mut Op<'_>) -> Exit {
    let (a, from, to, dir, sp) = (o.c.esi, o.c.edi, o.c.ecx, o.c.edx, o.c.esp);
    o.load(3, a, 0)?;
    o.load(4, a, 4)?;
    o.load(5, a, 8)?;
    o.load(2, dir, 4)?;
    o.mul(3, 0)?;
    o.addm(3, from, 0)?;
    o.mul(2, 1)?;
    o.addm(2, to, 4)?;
    o.mul(4, 0)?;
    o.addm(4, from, 4)?;
    o.mul(5, 0)?;
    o.load(0, dir, 0)?;
    o.addm(5, from, 8)?;
    o.mul(0, 1)?;
    o.mulm(1, dir, 8)?;
    o.addm(1, to, 8)?;
    o.addm(0, to, 0)?;
    o.sub(1, 5)?;
    o.sub(0, 3)?;
    o.mov(3, 1);
    o.mul(3, 1)?;
    o.sub(2, 4)?;
    o.mov(1, 2);
    o.mul(1, 2)?;
    o.add(3, 1)?;
    o.mov(1, 0);
    o.mul(1, 0)?;
    o.load(0, sp, 0x24)?;
    o.add(3, 1)?;
    o.mov(1, 0);
    o.mul(1, 0)?;
    o.comiss(1, o.lane(3))?;
    let hit = o.c.eflags & 1 == 0;
    answer(o, hit)
}

fn parallel_pills(o: &mut Op<'_>) -> Exit {
    let (a, dir) = (o.c.esi, o.c.edx);
    o.load(7, a, 8)?;
    o.mulm(7, dir, 8)?;
    o.load(0, a, 4)?;
    o.mulm(0, dir, 4)?;
    o.load(1, a, 8)?;
    o.load(2, a, 0)?;
    o.add(7, 0)?;
    o.load(0, a, 0)?;
    o.mulm(0, dir, 0)?;
    o.add(7, 0)?;
    o.load(0, a, 4)?;
    o.mov(3, 1);
    o.mul(3, 1)?;
    o.mul(0, 0)?;
    o.mov(1, 2);
    o.add(0, 3)?;
    o.mul(1, 2)?;
    o.add(0, 1)?;
    parallel_parameter(o, 7, 3)?;

    // And on `b`.
    length_squared(o, dir, 3, 2)?;
    if o.c.eflags & 0x41 != 0 {
        o.zero(1);
        return touching(o);
    }
    o.load(2, ONE, 0)?;
    o.load(1, dir, 4)?;
    o.mulm(4, dir, 8)?;
    o.div(2, 3)?;
    o.load(3, dir, 0)?;
    o.mul(1, 6)?;
    o.mul(3, 5)?;
    o.add(1, 3)?;
    o.add(1, 4)?;
    o.zero(4);
    o.mul(1, 2)?;
    o.mov(3, 4);
    o.sub(3, 1)?;
    o.comiss(4, o.lane(3))?;
    let below = o.c.eflags & 0x41 == 0;
    o.load(1, ONE, 0)?;
    o.mul(2, 7)?;
    o.add(2, 3)?;
    if below {
        o.mov(3, 4);
    } else if o.above(3, o.lane(1))? {
        o.mov(3, 1);
    }
    if o.above(4, o.lane(2))? {
        o.mov(1, 4);
    } else if !o.above(2, o.lane(1))? {
        o.mov(1, 2);
    }
    o.add(1, 3)?;
    o.mulm(1, HALF, 0)?;
    touching(o)
}
