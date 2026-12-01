//! SSE floating point without the helper (docs/recompiler/lowering/lowering.md,
//! "SSE"): for the forms the lifted code uses most, a recipe that does the
//! common case with the host's own floats, exactly as the integer
//! reference (`simd`, which the helper `ir::interp::sse_helper` runs) does
//! it, and leaves every other case to the helper having changed nothing.
//!
//! A recipe takes the helper's arguments: `(mxcsr, args, out)`, pointers
//! to the guest's MXCSR, the operands (operand `k` at `args + 16 * k`,
//! little-endian, at its width) and the result's place. It answers done
//! having written the result (and MXCSR when the instruction sets a
//! flag); its fallback is the helper call with the same arguments.
//!
//! - Arithmetic (`addss` to `sqrtps`): the guarded range of the C tier's
//!   native path (docs/recompiler/emit/sse-native.md, which has the
//!   proof). The guest's MXCSR must be round to nearest with every
//!   exception masked; every operand lane a signed zero or a normal with
//!   biased exponent 67 to 187; a divisor not zero, a square root's
//!   operand not negative (-0 is). Then the result rounds once, is never
//!   tiny, infinite or NaN, and PE (sticky, so only worked out while
//!   clear) is the only flag it can set: exact add and sub by FastTwoSum,
//!   mul, div and sqrt by an exact binary64 product.
//! - `comiss` and `ucomiss`: neither operand a NaN or a denormal. Then no
//!   flag is set whatever MXCSR holds, and the answer is the ordered
//!   compare.
//! - `cvtsi2ss`: an integer of magnitude at most 2^24, which converts
//!   exactly: no flag, whatever the rounding.
//!
//! Lanes 1-3 of a scalar form's destination are the first operand's bits,
//! copied as integers.

use crate::steps::{Bin, Builder, Cmp, FBin, FCmp, Recipe, Ty, V};

/// The forms with a recipe, in [`Form::ALL`] order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Form {
    AddSs,
    AddPs,
    SubSs,
    SubPs,
    MulSs,
    MulPs,
    DivSs,
    DivPs,
    SqrtSs,
    SqrtPs,
    Comiss,
    Ucomiss,
    Cvtsi2ss,
}

/// What a [`Form`] computes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Arith(Arith, u32),
    Comi,
    Cvtsi2ss,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arith {
    Add,
    Sub,
    Mul,
    Div,
    Sqrt,
}

/// MXCSR's exception masks and rounding control (bits 7-14): every
/// exception masked, round to nearest. FTZ (bit 15) cannot matter in the
/// arithmetic range, where no result is tiny.
pub const MODE_MASK: u32 = 0x7f80;
pub const MODE_DEFAULT: u32 = 0x1f80;
/// MXCSR's precision (inexact) flag.
pub const PE: u32 = 0x20;
/// The arithmetic range: biased exponents `EXP_LO..=EXP_LO + EXP_SPAN`.
pub const EXP_LO: u64 = 67;
pub const EXP_SPAN: u64 = 120;
/// `cvtsi2ss` converts exactly within `-2^24..=2^24`.
pub const EXACT_INT: u64 = 1 << 24;

const SIGN: u64 = 0x8000_0000;
const MAG: u64 = 0x7fff_ffff;

impl Form {
    pub const ALL: [Form; 13] = {
        use Form::*;
        [AddSs, AddPs, SubSs, SubPs, MulSs, MulPs, DivSs, DivPs, SqrtSs, SqrtPs, Comiss, Ucomiss, Cvtsi2ss]
    };

    /// The form's index in [`Form::ALL`]: a backend's table of recipes.
    pub fn index(self) -> usize {
        Form::ALL.iter().position(|&f| f == self).expect("in ALL")
    }

    /// The form of the lifter's SSE operation, if it has a recipe.
    #[cfg(feature = "ir")]
    pub fn of(op: ir::SseOp) -> Option<Form> {
        use ir::SseOp as S;
        Some(match op {
            S::AddSs => Form::AddSs,
            S::AddPs => Form::AddPs,
            S::SubSs => Form::SubSs,
            S::SubPs => Form::SubPs,
            S::MulSs => Form::MulSs,
            S::MulPs => Form::MulPs,
            S::DivSs => Form::DivSs,
            S::DivPs => Form::DivPs,
            S::SqrtSs => Form::SqrtSs,
            S::SqrtPs => Form::SqrtPs,
            S::Comiss => Form::Comiss,
            S::Ucomiss => Form::Ucomiss,
            S::Cvtsi2ss => Form::Cvtsi2ss,
            _ => return None,
        })
    }

    fn kind(self) -> Kind {
        use Form::*;
        match self {
            AddSs => Kind::Arith(Arith::Add, 1),
            AddPs => Kind::Arith(Arith::Add, 4),
            SubSs => Kind::Arith(Arith::Sub, 1),
            SubPs => Kind::Arith(Arith::Sub, 4),
            MulSs => Kind::Arith(Arith::Mul, 1),
            MulPs => Kind::Arith(Arith::Mul, 4),
            DivSs => Kind::Arith(Arith::Div, 1),
            DivPs => Kind::Arith(Arith::Div, 4),
            SqrtSs => Kind::Arith(Arith::Sqrt, 1),
            SqrtPs => Kind::Arith(Arith::Sqrt, 4),
            Comiss | Ucomiss => Kind::Comi,
            Cvtsi2ss => Kind::Cvtsi2ss,
        }
    }

    fn name(self) -> &'static str {
        use Form::*;
        match self {
            AddSs => "sse addss",
            AddPs => "sse addps",
            SubSs => "sse subss",
            SubPs => "sse subps",
            MulSs => "sse mulss",
            MulPs => "sse mulps",
            DivSs => "sse divss",
            DivPs => "sse divps",
            SqrtSs => "sse sqrtss",
            SqrtPs => "sse sqrtps",
            Comiss => "sse comiss",
            Ucomiss => "sse ucomiss",
            Cvtsi2ss => "sse cvtsi2ss",
        }
    }
}

/// `form`'s recipe with pointers of type `ptr`: parameters `mxcsr`,
/// `args` and `out`, no result.
pub fn recipe(form: Form, ptr: Ty) -> Recipe {
    let mut b = Builder::new(form.name(), ptr);
    let mx = b.param("mxcsr", ptr);
    let args = b.param("args", ptr);
    let out = b.param("out", ptr);
    match form.kind() {
        Kind::Arith(op, lanes) => arith(&mut b, op, lanes, mx, args, out),
        Kind::Comi => comi(&mut b, args, out),
        Kind::Cvtsi2ss => cvtsi2ss(&mut b, args, out),
    }
    b.result(None);
    b.finish()
}

/// Every form's recipe, in [`Form::ALL`] order.
pub fn all(ptr: Ty) -> Vec<Recipe> {
    Form::ALL.iter().map(|&f| recipe(f, ptr)).collect()
}

fn and(b: &mut Builder, x: V, y: V) -> V {
    b.bin(Bin::And, x, y)
}

/// 1 when the `I32` lane is a signed zero or a normal in the arithmetic
/// range.
fn in_range(b: &mut Builder, x: V) -> V {
    let mag = b.bin_c(Bin::And, x, MAG);
    let zero = b.cmp_c(Cmp::Eq, mag, 0);
    let e = b.bin_c(Bin::ShrU, mag, 23);
    let d = b.bin_c(Bin::Sub, e, EXP_LO);
    let ok = b.cmp_c(Cmp::LeU, d, EXP_SPAN);
    b.bin(Bin::Or, zero, ok)
}

fn arith(b: &mut Builder, op: Arith, lanes: u32, mx_at: V, args: V, out: V) {
    // A one-operand packed form (sqrtps) has its operand first.
    let b_off = if op == Arith::Sqrt && lanes == 4 { 0 } else { 16 };
    let mx = b.load(Ty::I32, mx_at, 0);
    let m = b.bin_c(Bin::And, mx, u64::from(MODE_MASK));
    let mut ok = b.cmp_c(Cmp::Eq, m, u64::from(MODE_DEFAULT));
    let mut ops = Vec::new();
    for i in 0..lanes {
        let y = b.load(Ty::I32, args, b_off + 4 * i);
        let r = in_range(b, y);
        ok = and(b, ok, r);
        let x = if op == Arith::Sqrt {
            None
        } else {
            let x = b.load(Ty::I32, args, 4 * i);
            let r = in_range(b, x);
            ok = and(b, ok, r);
            Some(x)
        };
        match op {
            Arith::Div => {
                let mag = b.bin_c(Bin::And, y, MAG);
                let nz = b.cmp_c(Cmp::Ne, mag, 0);
                ok = and(b, ok, nz);
            }
            Arith::Sqrt => {
                // Not negative, or -0.
                let r = b.cmp_c(Cmp::LeU, y, SIGN);
                ok = and(b, ok, r);
            }
            _ => {}
        }
        ops.push((x, y));
    }
    b.require(ok);

    // The results, and whether each was exact.
    let mut results = Vec::new();
    let mut lanes_f = Vec::new();
    for &(x, y) in &ops {
        // sub is add of the negated operand, as IEEE 754 defines it.
        let y = if op == Arith::Sub { b.bin_c(Bin::Xor, y, SIGN) } else { y };
        let fy = b.bits(y);
        let (fx, r) = match x {
            None => (None, b.sqrt(fy)),
            Some(x) => {
                let fx = b.bits(x);
                let f = match op {
                    Arith::Add | Arith::Sub => FBin::Add,
                    Arith::Mul => FBin::Mul,
                    _ => FBin::Div,
                };
                (Some(fx), b.float(f, fx, fy))
            }
        };
        results.push(b.bits(r));
        lanes_f.push((x, y, fx, fy, r));
    }

    // PE is sticky: reconstructed only while it is clear.
    let pe = b.bin_c(Bin::And, mx, u64::from(PE));
    let clear = b.cmp_c(Cmp::Eq, pe, 0);
    b.when(clear);
    let mut inexact = None;
    for &(x, y, fx, fy, r) in &lanes_f {
        let exact = match op {
            Arith::Add | Arith::Sub => {
                // FastTwoSum: with |big| >= |small|, r - big is exact, so it
                // equals small iff big + small was.
                let (x, fx) = (x.expect("two operands"), fx.expect("two operands"));
                let mx_ = b.bin_c(Bin::And, x, MAG);
                let my = b.bin_c(Bin::And, y, MAG);
                let swap = b.cmp(Cmp::LtU, mx_, my);
                let big = b.select(swap, fy, fx);
                let small = b.select(swap, fx, fy);
                let d = b.float(FBin::Sub, r, big);
                b.fcmp(FCmp::Eq, d, small)
            }
            Arith::Mul => {
                let (dx, dy, dr) = (b.promote(fx.expect("two operands")), b.promote(fy), b.promote(r));
                let p = b.float(FBin::Mul, dx, dy);
                b.fcmp(FCmp::Eq, dr, p)
            }
            Arith::Div => {
                let (dx, dy, dr) = (b.promote(fx.expect("two operands")), b.promote(fy), b.promote(r));
                let p = b.float(FBin::Mul, dr, dy);
                b.fcmp(FCmp::Eq, p, dx)
            }
            Arith::Sqrt => {
                let (dy, dr) = (b.promote(fy), b.promote(r));
                let p = b.float(FBin::Mul, dr, dr);
                b.fcmp(FCmp::Eq, p, dy)
            }
        };
        let not = b.bin_c(Bin::Xor, exact, 1);
        inexact = Some(match inexact {
            None => not,
            Some(i) => b.bin(Bin::Or, i, not),
        });
    }
    let inexact = inexact.expect("a lane");
    let flag = b.bin_c(Bin::Shl, inexact, 5);
    let new = b.bin(Bin::Or, mx, flag);
    b.store(mx_at, 0, new);
    b.end_when();

    for (i, &r) in results.iter().enumerate() {
        b.store(out, 4 * i as u32, r);
    }
    if lanes == 1 {
        upper_lanes(b, args, out);
    }
}

/// Lanes 1-3 of the first operand into the result's.
fn upper_lanes(b: &mut Builder, args: V, out: V) {
    let l1 = b.load(Ty::I32, args, 4);
    let l23 = b.load(Ty::I64, args, 8);
    b.store(out, 4, l1);
    b.store(out, 8, l23);
}

/// 1 when the `I32` is neither a NaN nor a denormal.
fn comparable(b: &mut Builder, x: V) -> V {
    let mag = b.bin_c(Bin::And, x, MAG);
    let not_nan = b.cmp_c(Cmp::LeU, mag, 0x7f80_0000);
    let e = b.bin_c(Bin::ShrU, mag, 23);
    let normal = b.cmp_c(Cmp::Ne, e, 0);
    let zero = b.cmp_c(Cmp::Eq, mag, 0);
    let not_denormal = b.bin(Bin::Or, normal, zero);
    b.bin(Bin::And, not_nan, not_denormal)
}

/// `comiss`/`ucomiss` (the same outside NaNs): ZF, PF and CF as EFLAGS
/// bits, less 0x01, equal 0x40, greater 0.
fn comi(b: &mut Builder, args: V, out: V) {
    let x = b.load(Ty::I32, args, 0);
    let y = b.load(Ty::I32, args, 16);
    let ox = comparable(b, x);
    let oy = comparable(b, y);
    let ok = b.bin(Bin::And, ox, oy);
    b.require(ok);
    let (fx, fy) = (b.bits(x), b.bits(y));
    let lt = b.fcmp(FCmp::Lt, fx, fy);
    let eq = b.fcmp(FCmp::Eq, fx, fy);
    let zf = b.bin_c(Bin::Shl, eq, 6);
    let r = b.bin(Bin::Or, lt, zf);
    b.store(out, 0, r);
}

/// `cvtsi2ss` of an integer that converts exactly.
fn cvtsi2ss(b: &mut Builder, args: V, out: V) {
    let i = b.load(Ty::I32, args, 16);
    let biased = b.bin_c(Bin::Add, i, EXACT_INT);
    let ok = b.cmp_c(Cmp::LeU, biased, 2 * EXACT_INT);
    b.require(ok);
    let f = b.from_int(Ty::F32, i);
    let r = b.bits(f);
    b.store(out, 0, r);
    upper_lanes(b, args, out);
}
