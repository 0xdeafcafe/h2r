//! The angles between vectors: a clamped cosine handed to the CRT's `acos`
//! (`0x322bd8`, on `st(0)`).

use runtime::{GuestFault, TransferAbi};

use super::fpu::*;
use super::sse::*;

type Exit = Result<TransferAbi, GuestFault>;

const ACOS: u32 = 0x0032_2bd8;
const HALF: u32 = 0x0045_dbbc;
const MINUS_ONE: u32 = 0x0045_dbcc;
const PI: u32 = 0x0054_76c4;

/// Which arm of retail's clamp stored the cosine at `[esp]`.
#[derive(PartialEq, Eq)]
pub(super) enum Arm {
    /// The arm whose compiled copy makes its own call, in `0x11cf50`.
    Low,
    Other,
}

/// Clamp `xmm0` to `[-1, 1]` into `[esp]`, with `-1` in `xmm{low}` and `1` in
/// `xmm{high}`; `lazy` loads the latter only when first needed.
fn clamp(o: &mut Op<'_>, low: usize, high: usize, lazy: bool) -> Result<Arm, GuestFault> {
    let sp = o.c.esp;
    if o.above(low, o.lane(0))? {
        o.mov(0, low);
    } else {
        if lazy {
            o.load(high, ONE, 0)?;
        }
        if o.above(0, o.lane(high))? {
            o.mov(0, high);
        } else if o.above(low, o.lane(0))? {
            o.store(sp, 0, low)?;
            return Ok(Arm::Low);
        } else {
            let over = o.above(0, o.lane(high))?;
            o.store(sp, 0, high)?;
            if over {
                return Ok(Arm::Other);
            }
        }
    }
    o.store(sp, 0, 0)?;
    Ok(Arm::Other)
}

/// `0x11cc90(edi = a, esi = b)`: the signed angle between 2D vectors.
pub(super) fn signed_angle2(o: &mut Op<'_>) -> Exit {
    o.push(o.c.ecx)?;
    let (a, b) = (o.c.edi, o.c.esi);
    o.load(0, a, 0)?;
    o.load(1, b, 4)?;
    o.mulm(1, a, 4)?;
    o.mulm(0, b, 0)?;
    o.add(0, 1)?;
    o.load(1, MINUS_ONE, 0)?;
    clamp(o, 1, 2, true)?;
    o.fld(0x0011_cce6, o.c.esp, 0)?;
    o.call(ACOS, 0x0011_ccee)
}

pub(super) fn signed_angle2_after(o: &mut Op<'_>) -> Exit {
    let (a, b, sp) = (o.c.edi, o.c.esi, o.c.esp);
    o.load(1, b, 4)?;
    o.load(0, b, 0)?;
    o.mulm(0, a, 4)?;
    o.mulm(1, a, 0)?;
    o.sub(1, 0)?;
    o.zero(0);
    o.fstp(0x0011_cd07, sp, 0)?;
    o.comiss(0, o.lane(1))?;
    o.subm(0, sp, 0)?;
    if !(o.c.eflags & 0x41 == 0) {
        o.load(0, sp, 0)?;
    }
    o.c.ecx = o.pop()?;
    o.ret(0)
}

/// From the dot product in `xmm2` and the product of the squared lengths in
/// `xmm1`: the cosine of the double angle, clamped, to `acos`.
fn double_angle(o: &mut Op<'_>, call_at: u32) -> Exit {
    let sp = o.c.esp;
    o.mov(0, 2);
    o.div(0, 1)?;
    o.load(1, ONE, 0)?;
    o.mul(0, 2)?;
    o.mulm(0, TWO, 0)?;
    o.store(sp, 4, 2)?;
    o.load(2, MINUS_ONE, 0)?;
    o.sub(0, 1)?;
    clamp(o, 2, 1, false)?;
    o.fld(call_at - 3, sp, 0)?;
    o.call(ACOS, call_at + 5)
}

/// `0x11cd20(ecx = a, edx = b)`: the angle between 2D vectors.
pub(super) fn angle2(o: &mut Op<'_>) -> Exit {
    let (a, b) = (o.c.ecx, o.c.edx);
    o.load(4, b, 4)?;
    o.load(3, a, 0)?;
    o.load(2, a, 4)?;
    o.load(1, b, 0)?;
    o.zero(0);
    o.mov(5, 4);
    o.mul(5, 4)?;
    o.mov(4, 3);
    o.mul(4, 3)?;
    o.mul(1, 1)?;
    o.mov(3, 2);
    o.mul(3, 2)?;
    o.sub_from(esp, 8);
    o.add(1, 5)?;
    o.add(4, 3)?;
    o.mul(1, 4)?;
    o.ucomiss(1, o.lane(0))?;
    if o.equal() {
        o.add_to(esp, 8);
        return o.ret(0);
    }
    o.load(2, b, 0)?;
    o.mulm(2, a, 0)?;
    o.load(0, b, 4)?;
    o.mulm(0, a, 4)?;
    o.add(2, 0)?;
    double_angle(o, 0x0011_cddf)
}

/// `0x11ce20(ecx = a, edx = b)`: the angle between 3D vectors.
pub(super) fn angle3(o: &mut Op<'_>) -> Exit {
    let (a, b) = (o.c.ecx, o.c.edx);
    o.sub_from(esp, 8);
    o.load(6, b, 4)?;
    o.load(5, b, 8)?;
    o.load(4, a, 0)?;
    o.load(3, a, 4)?;
    o.load(2, a, 8)?;
    o.load(1, b, 0)?;
    o.zero(0);
    for (d, s) in [(7, 6), (6, 5), (5, 4), (4, 3)] {
        o.mov(d, s);
        o.mul(d, s)?;
    }
    o.mul(1, 1)?;
    o.add(1, 7)?;
    o.mov(3, 2);
    o.add(5, 4)?;
    o.mul(3, 2)?;
    o.add(1, 6)?;
    o.add(5, 3)?;
    o.mul(1, 5)?;
    o.ucomiss(1, o.lane(0))?;
    let zero = o.equal();
    o.store(o.c.esp, 0, 0)?;
    if zero {
        o.load(0, o.c.esp, 0)?;
        o.add_to(esp, 8);
        return o.ret(0);
    }
    o.load(2, b, 8)?;
    o.mulm(2, a, 8)?;
    o.load(0, b, 4)?;
    o.mulm(0, a, 4)?;
    o.add(2, 0)?;
    o.load(0, b, 0)?;
    o.mulm(0, a, 0)?;
    o.add(2, 0)?;
    double_angle(o, 0x0011_cf12)
}

/// Halve `acos` of the double angle, and take it from pi when the dot
/// product was negative.
pub(super) fn angle_after(o: &mut Op<'_>) -> Exit {
    let fmul = if o.pc == 0x0011_cde4 {
        0x0011_cdec
    } else {
        0x0011_cf1f
    };
    let sp = o.c.esp;
    o.zero(0);
    o.comiss(0, o.word(sp, 4)?)?;
    let negative = o.c.eflags & 0x41 == 0;
    o.fop_m(fmul, arith_op::MUL, HALF, 0)?;
    o.fstp(fmul + 6, sp, 0)?;
    if negative {
        o.load(0, PI, 0)?;
        o.subm(0, sp, 0)?;
    } else {
        o.load(0, sp, 0)?;
    }
    o.add_to(esp, 8);
    o.ret(0)
}

/// `0x11cf50(ecx = a, eax = b)`: the angle between unit vectors.
pub(super) fn normal_angle(o: &mut Op<'_>) -> Exit {
    let (a, b) = (o.c.ecx, o.c.eax);
    o.push(o.c.ecx)?;
    let mut same = true;
    for off in [0, 4, 8] {
        o.c.edx = o.word(a, off)?;
        let other = o.word(b, off)?;
        sub_flags(o.c, o.c.edx, other, 32);
        if o.c.edx != other {
            same = false;
            break;
        }
    }
    if same {
        o.zero(0);
        o.c.ecx = o.pop()?;
        return o.ret(0);
    }
    o.load(0, a, 8)?;
    o.mulm(0, b, 8)?;
    o.load(1, a, 4)?;
    o.mulm(1, b, 4)?;
    o.add(0, 1)?;
    o.load(1, a, 0)?;
    o.mulm(1, b, 0)?;
    o.add(0, 1)?;
    o.load(1, MINUS_ONE, 0)?;
    let (fld, resume) = match clamp(o, 1, 2, true)? {
        Arm::Low => (0x0011_cfbe, 0x0011_cfc6),
        Arm::Other => (0x0011_cfdf, 0x0011_cfe7),
    };
    o.fld(fld, o.c.esp, 0)?;
    o.call(ACOS, resume)
}

pub(super) fn normal_angle_after(o: &mut Op<'_>) -> Exit {
    let sp = o.c.esp;
    o.fstp(o.pc, sp, 0)?;
    o.load(0, sp, 0)?;
    o.c.ecx = o.pop()?;
    o.ret(0)
}
