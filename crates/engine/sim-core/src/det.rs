//! The float rules for every Rust sim kernel (docs/engine/sim-rewrite.md
//! section 3, "Float rules"), and the arithmetic that follows them.
//!
//! - IEEE binary32 or binary64 arithmetic, each operation rounded once.
//!   No `mul_add` (the crate's clippy.toml forbids it) and no fast-math.
//! - Reciprocal and reciprocal square root estimates are the Pentium III's
//!   tables from the `simd` crate, never the host's `rcp`/`rsqrt`.
//! - The guest's float environment is checked once per call, at entry
//!   ([`fast_env`]), not reset per operation.
//! - [`checked`] tests the thread's host float status around its scalar
//!   operations. [`Chain`] reproduces masked, round-to-nearest x87 chains
//!   in single and double precision. [`x87_neg_quotient`] also handles
//!   extended precision for the bounded BSP split.
//!
//! [`Fp`] provides range-proved arithmetic. Each operation computes
//! the correctly rounded host result and records whether its operands lie
//! in the fast-path range ([`crate::lanes::ordinary1`]). When every operand
//! of every operation did, and [`fast_env`] and [`host_fast_env`] held
//! at entry, the results match guest SSE and the guest's MXCSR is unchanged.
//! When any input fails, [`Fp::exact`] is false and the caller must
//! discard the results and let the original code run.
mod chain;
mod guest87;
mod host;
mod region;

pub use chain::Chain;
pub use guest87::{St, X87};
pub use region::{
    Checked, checked, checked_env, checked_guest, checked_guest_env, checked_inputs, host_fast_env,
};

use crate::lanes::{self, Op, Vec4};

/// MXCSR in the state the fast path needs: all exceptions masked, round to
/// nearest, precision already sticky. FZ and DAZ have nothing to act on
/// in the fast path, so either value is fine.
pub fn fast_env(mxcsr: u32) -> bool {
    mxcsr & 0x1f80 == 0x1f80 && mxcsr & 0x6020 == 0x20
}

/// [`fast_env`] but for PE: all exceptions masked and round to nearest,
/// with PE sticky or not. [`Fp::tracked`] runs the fast path under it and
/// raises PE as the guest would; the live game runs at `0x1f80`.
pub fn guest_env(mxcsr: u32) -> bool {
    fast_env(mxcsr | 0x20)
}

/// Exact-or-decline binary32 arithmetic. See the module docs.
///
/// [`Fp::guest`] runs under the guest's MXCSR instead: an operation on the
/// fast path (the MXCSR passes [`fast_env`], the operands are ordinary)
/// takes the host result, and every other one takes the `simd` crate's
/// SSE model, which rounds as the MXCSR says and raises its flags. Only an
/// unmasked exception, which the guest would deliver as `#XM`, leaves
/// [`Fp::exact`] false. [`Fp::mxcsr`] is the guest's MXCSR afterwards.
///
/// [`Fp::tracked`] is the fast path under the guest's MXCSR when that
/// MXCSR passes [`guest_env`] but PE is not yet sticky: it declines as
/// [`Fp::new`] does, and models operations only until one raises PE.
#[derive(Clone, Copy, Debug)]
pub struct Fp {
    ok: bool,
    guest: Option<u32>,
    /// [`Fp::tracked`]: an operand off the fast path declines.
    strict: bool,
    /// Avoid host arithmetic even for ordinary operands with PE sticky.
    modeled: bool,
}

impl Default for Fp {
    fn default() -> Self {
        Self::new()
    }
}

impl Fp {
    pub const fn new() -> Self {
        Self { ok: true, guest: None, strict: false, modeled: false }
    }

    /// Arithmetic under the guest's `mxcsr`, as the instructions would run.
    pub const fn guest(mxcsr: u32) -> Self {
        Self { ok: true, guest: Some(mxcsr), strict: false, modeled: false }
    }

    /// Run every operation in the SSE model, including ordinary operands
    /// when the host thread's rounding or exception controls are unsuitable.
    pub const fn modeled(mxcsr: u32) -> Self {
        Self { modeled: true, ..Self::guest(mxcsr) }
    }

    /// Use the host fast path only where it is bit-exact. Directed
    /// rounding and unmasked exceptions always stay in the SSE model.
    pub fn for_guest(mxcsr: u32) -> Self {
        if guest_env(mxcsr) && host_fast_env() {
            Self::guest(mxcsr)
        } else {
            Self::modeled(mxcsr)
        }
    }

    /// [`Fp::new`]'s fast path under the guest's `mxcsr`, which needs only
    /// [`guest_env`]: results are the host's, an operand off the fast path
    /// declines, and [`Fp::mxcsr`] gains the flags (PE) the operations
    /// raise. Operations run through the SSE model until PE is sticky,
    /// then on the host.
    pub const fn tracked(mxcsr: u32) -> Self {
        Self { ok: true, guest: Some(mxcsr), strict: true, modeled: false }
    }

    /// The guest's MXCSR after the operations so far, for [`Fp::guest`].
    pub fn mxcsr(&self) -> Option<u32> {
        self.guest
    }

    /// Under [`Fp::guest`], raise `flags` as an instruction outside the
    /// arithmetic would (a conversion's PE); an unmasked one refuses.
    /// Without `guest` nothing changes.
    pub fn raise(&mut self, flags: u32) {
        let Some(m) = self.guest else { return };
        let masked = (m >> simd::MASK_SHIFT) & 0x3f;
        if flags & !masked & 0x3f != 0 {
            self.ok = false;
        } else {
            self.guest = Some(m | flags);
        }
    }

    /// One modelled instruction: its result, or a refusal on `#XM`.
    fn model<T: Copy>(&mut self, mxcsr: u32, fallback: T, run: impl FnOnce(&mut u32) -> Result<T, simd::Xm>) -> T {
        if self.modeled && !self.ok {
            return fallback;
        }
        let mut m = mxcsr;
        match run(&mut m) {
            Ok(r) => {
                self.guest = Some(m);
                r
            }
            Err(simd::Xm) => {
                if self.modeled {
                    self.guest = Some(m);
                }
                self.ok = false;
                fallback
            }
        }
    }

    /// Whether every operation so far stayed on the fast path.
    pub fn exact(&self) -> bool {
        self.ok
    }

    /// Record operands that some other instruction (a compare, a
    /// conversion) consumes, under the same range rule.
    ///
    /// Under [`Fp::guest`] the operand is a `comiss` operand: a NaN raises
    /// IE and a subnormal DE (unless DAZ), as the compare would.
    #[inline]
    pub fn check(&mut self, x: u32) {
        if self.modeled {
            let _ = self.modeled_compare(x, 0, simd::comiss);
            return;
        }
        let Some(m) = self.guest.filter(|_| !self.strict) else {
            // An ordinary operand raises nothing in a compare.
            self.ok &= lanes::ordinary1(x);
            return;
        };
        let bits = x & 0x7fff_ffff;
        let flag = if bits > 0x7f80_0000 {
            simd::IE
        } else if bits != 0 && bits < 0x0080_0000 && m & 0x40 == 0 {
            simd::DE
        } else {
            0
        };
        if flag != 0 {
            if m & (flag << simd::MASK_SHIFT) == 0 {
                self.ok = false;
            } else {
                self.guest = Some(m | flag);
            }
        }
    }

    /// Record an operand that is only compared (`comiss`, `fcom`) and
    /// never enters arithmetic. Zero, normal and infinite magnitudes
    /// compare without raising a flag, so even `FLT_MAX` stays on the fast
    /// path; a NaN (invalid) or a subnormal (denormal) does not.
    #[inline]
    pub fn check_compared(&mut self, x: u32) {
        self.ok &= lanes::compared1(x);
    }

    /// `comiss a, b`: the order, `None` when unordered (ZF, PF and CF
    /// all set, so `jb` and `jbe` are taken and `ja` and `jae` are not).
    /// Under [`Fp::guest`] both operands raise what the compare raises
    /// ([`Fp::check`]); otherwise they must pass [`Fp::check_compared`].
    #[inline]
    pub fn comiss(&mut self, a: u32, b: u32) -> Option<std::cmp::Ordering> {
        if self.modeled {
            return self.modeled_compare(a, b, simd::comiss);
        }
        if self.guest.is_some() && !self.strict {
            self.check(a);
            self.check(b);
        } else {
            self.check_compared(a);
            self.check_compared(b);
        }
        comiss(a, b)
    }

    /// `ucomiss a, b`: [`Fp::comiss`], but under [`Fp::guest`] only a
    /// signalling NaN raises IE (a subnormal still raises DE).
    #[inline]
    pub fn ucomiss(&mut self, a: u32, b: u32) -> Option<std::cmp::Ordering> {
        if self.modeled {
            return self.modeled_compare(a, b, simd::ucomiss);
        }
        if self.guest.is_some() && !self.strict {
            for x in [a, b] {
                let bits = x & 0x7fff_ffff;
                let quiet_nan = bits > 0x7f80_0000 && bits & 0x0040_0000 != 0;
                if !quiet_nan {
                    self.check(x);
                }
            }
        } else {
            self.check_compared(a);
            self.check_compared(b);
        }
        comiss(a, b)
    }

    fn modeled_compare(
        &mut self,
        a: u32,
        b: u32,
        compare: fn(&mut u32, u32, u32) -> Result<u32, simd::Xm>,
    ) -> Option<std::cmp::Ordering> {
        use std::cmp::Ordering;
        match self.model(self.guest.unwrap(), 0x45, |m| compare(m, a, b)) {
            0 => Some(Ordering::Greater),
            1 => Some(Ordering::Less),
            0x40 => Some(Ordering::Equal),
            _ => None,
        }
    }

    #[inline]
    fn scalar(&mut self, op: Op, a: u32, b: u32) -> u32 {
        let fast = lanes::ordinary1(a) & lanes::ordinary1(b);
        if let Some(m) = self.guest
            && (self.modeled || !(fast && fast_env(m)))
            && (fast || !self.strict)
        {
            let host = if self.modeled { a } else { lanes::binary1(op, a, b) };
            return self.model(m, host, |m| {
                let a = u128::from(a);
                match op {
                    Op::Add => simd::addss(m, a, b),
                    Op::Sub => simd::subss(m, a, b),
                    Op::Mul => simd::mulss(m, a, b),
                }
                .map(|r| r as u32)
            });
        }
        self.ok &= fast;
        lanes::binary1(op, a, b)
    }

    #[inline]
    pub fn add(&mut self, a: u32, b: u32) -> u32 {
        self.scalar(Op::Add, a, b)
    }

    #[inline]
    pub fn sub(&mut self, a: u32, b: u32) -> u32 {
        self.scalar(Op::Sub, a, b)
    }

    #[inline]
    pub fn mul(&mut self, a: u32, b: u32) -> u32 {
        self.scalar(Op::Mul, a, b)
    }

    /// `divss` of two ordinary values: one correctly rounded host division.
    /// The quotient of ordinary values is zero or of magnitude in
    /// `(2^-126, 2^126)`, so it is normal in binary32, only PE (already
    /// sticky) can be raised, and the result cannot depend on FTZ or DAZ
    /// (the argument [`x87_neg_quotient`] makes in every precision). A zero
    /// divisor is excluded: its infinity is exact, but `0/0` is a NaN whose
    /// payload the host picks.
    #[inline]
    pub fn div(&mut self, a: u32, b: u32) -> u32 {
        let fast = lanes::ordinary1(a) & lanes::ordinary1(b) & (b & 0x7fff_ffff != 0);
        let host = if self.modeled { a } else { (f32::from_bits(a) / f32::from_bits(b)).to_bits() };
        if let Some(m) = self.guest
            && (self.modeled || !(fast && fast_env(m)))
            && (fast || !self.strict)
        {
            return self.model(m, host, |m| simd::divss(m, u128::from(a), b).map(|r| r as u32));
        }
        self.ok &= fast;
        host
    }

    #[inline]
    fn packed(&mut self, op: Op, a: Vec4, b: Vec4) -> Vec4 {
        // The range check controls both SSE dispatch and exactness. Use
        // the same lanes for both instead of rescanning eight operands.
        let vector = lanes::enabled();
        let fast = if vector { lanes::ordinary(a, b) } else { lanes::scalar::ordinary(a, b) };
        if let Some(m) = self.guest
            && (self.modeled || !(fast && fast_env(m)))
            && (fast || !self.strict)
        {
            let host = if self.modeled { a } else { lanes::scalar::binary32(op, a, b) };
            let pack = |v: Vec4| v.iter().rev().fold(0u128, |bits, &x| (bits << 32) | u128::from(x));
            let (a, b) = (pack(a), pack(b));
            return self.model(m, host, |m| {
                match op {
                    Op::Add => simd::addps(m, a, b),
                    Op::Sub => simd::subps(m, a, b),
                    Op::Mul => simd::mulps(m, a, b),
                }
                .map(|r| std::array::from_fn(|i| (r >> (32 * i)) as u32))
            });
        }
        self.ok &= fast;
        if vector {
            lanes::binary32(op, a, b)
        } else {
            lanes::scalar::binary32(op, a, b)
        }
    }

    /// `addps`: four lanes, each rounded once.
    #[inline]
    pub fn add4(&mut self, a: Vec4, b: Vec4) -> Vec4 {
        self.packed(Op::Add, a, b)
    }

    #[inline]
    pub fn sub4(&mut self, a: Vec4, b: Vec4) -> Vec4 {
        self.packed(Op::Sub, a, b)
    }

    #[inline]
    pub fn mul4(&mut self, a: Vec4, b: Vec4) -> Vec4 {
        self.packed(Op::Mul, a, b)
    }

    /// `sqrtss`: the correctly rounded root. Off the fast path (a negative,
    /// NaN, infinite or subnormal operand) only [`Fp::guest`] models it.
    #[inline]
    pub fn sqrt(&mut self, a: u32) -> u32 {
        let fast = lanes::ordinary1(a) && a >> 31 == 0;
        let host = if self.modeled { a } else { f32::from_bits(a).sqrt().to_bits() };
        if let Some(m) = self.guest
            && (self.modeled || !(fast && fast_env(m)))
            && (fast || !self.strict)
        {
            return self.model(m, host, |m| simd::sqrtss(m, 0, a).map(|r| r as u32));
        }
        self.ok &= fast;
        host
    }

    /// `cmpleps a, b`: each lane all ones when `a <= b`, else zero
    /// (unordered is false). The compare signals: under [`Fp::guest`] a NaN
    /// lane raises IE and a subnormal DE; otherwise every lane must pass
    /// [`Fp::check_compared`].
    #[inline]
    pub fn cmple4(&mut self, a: Vec4, b: Vec4) -> Vec4 {
        let host = if self.modeled {
            a
        } else {
            std::array::from_fn(|i| if f32::from_bits(a[i]) <= f32::from_bits(b[i]) { u32::MAX } else { 0 })
        };
        if let Some(m) = self.guest
            && !self.strict
        {
            let pack = |v: Vec4| v.iter().rev().fold(0u128, |bits, &x| (bits << 32) | u128::from(x));
            return self.model(m, host, |m| {
                simd::cmpps(m, pack(a), pack(b), 2).map(|r| std::array::from_fn(|i| (r >> (32 * i)) as u32))
            });
        }
        for i in 0..4 {
            self.check_compared(a[i]);
            self.check_compared(b[i]);
        }
        host
    }
}

/// `rsqrtss`/`rsqrtps` per lane: the Pentium III estimate. Raises nothing.
#[inline]
pub fn rsqrt(x: u32) -> u32 {
    simd::rsqrt_approx(x)
}

/// `rcpss`: the Pentium III estimate. Raises nothing.
#[inline]
pub fn rcp(x: u32) -> u32 {
    simd::rcp_approx(x)
}

/// `cvtsi2ss` of a value the kernel knows is exactly representable
/// (`|x| < 2^24`); larger values round to nearest, which with PE sticky
/// changes nothing either.
#[inline]
pub fn from_int(x: i32) -> u32 {
    (x as f32).to_bits()
}

/// `cvttss2si` in the fast path: `x` is ordinary and below `2^31` in
/// magnitude ([`truncates`]), so the result is the truncation and only PE,
/// already sticky, could be raised.
#[inline]
pub fn truncate(x: u32) -> i32 {
    f32::from_bits(x) as i32
}

/// Whether [`truncate`] matches `cvttss2si` without raising IE.
#[inline]
pub fn truncates(x: u32) -> bool {
    lanes::ordinary1(x) && x & 0x7fff_ffff < 0x4f00_0000
}

/// `comiss a, b` on any operands: `None` when unordered. Raises nothing;
/// [`Fp::comiss`] records the flags.
#[inline]
pub fn comiss(a: u32, b: u32) -> Option<std::cmp::Ordering> {
    f32::from_bits(a).partial_cmp(&f32::from_bits(b))
}

/// `comiss a, b` for ordinary operands: `Some(Ordering)` (never unordered
/// in the fast path). Signed zeros compare equal.
#[inline]
pub fn compare(a: u32, b: u32) -> std::cmp::Ordering {
    f32::from_bits(a)
        .partial_cmp(&f32::from_bits(b))
        .unwrap_or(std::cmp::Ordering::Equal)
}

/// Kernels that rely on round-to-nearest require it in addition to the
/// stack, precision and exception checks in [`x87_soft_env`].
pub fn x87_env(control: u16, status: u16, tag: u16, free: u32) -> bool {
    control & 0xc00 == 0 && x87_soft_env(control, status, tag, free)
}

/// For kernels that model every x87 operation and store under the guest's
/// rounding mode. All six exceptions must be masked, none pending, with
/// single, double or extended precision and `free` empty registers below
/// TOP. `tag` is the full tag word (two bits per register, 3 empty).
pub fn x87_soft_env(control: u16, status: u16, tag: u16, free: u32) -> bool {
    if control & 0x3f != 0x3f || control & 0x300 == 0x100 {
        return false;
    }
    if status & 0x80 != 0 || free > 8 {
        return false;
    }
    let top = u32::from(status >> 11) & 7;
    (1..=free).all(|k| {
        let r = (top + 8 - k) & 7;
        (tag >> (2 * r)) & 3 == 3
    })
}

/// The bits `fld a; fdiv b; fchs; fstp m32` leaves, and whether it set the
/// x87 precision flag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct X87Store {
    pub value: u32,
    pub inexact: bool,
}

/// `fld dword a; fdiv dword b; fchs; fstp dword`, under [`x87_env`] with
/// `a` and `b` on the fast path ([`crate::lanes::ordinary1`]) and `b`
/// nonzero.
///
/// Why one host `f32` division gives the guest's bits in every precision
/// control. The quotient of two such values has magnitude zero or in
/// `(2^-126, 2^126)`, so it is normal in every format and no flag but PE can
/// be raised. With precision single, `fdiv` rounds it to 24 bits once. With
/// double or extended it rounds to 53 or 64 bits and `fstp` rounds that to
/// 24: a double rounding, which for a quotient is innocuous whenever the
/// first precision is at least `2p + 2 = 50` bits (Figueroa, "When is double
/// rounding innocuous?", 1995). `fchs` only flips the sign. PE is set when
/// the exact quotient is not a binary32 value, which is when the rounded
/// single times `b` (exact in `f64`: 24 by 24 bits) differs from `a`.
pub fn x87_neg_quotient(a: u32, b: u32) -> X87Store {
    let (x, y) = (f32::from_bits(a), f32::from_bits(b));
    let q = x / y;
    X87Store {
        value: (-q).to_bits(),
        inexact: f64::from(q) * f64::from(y) != f64::from(x),
    }
}

/// [`x87_neg_quotient`] under the guest's x87 `control` for any operands:
/// the stored bits and the exception flags (`0x3f` of the status word) the
/// sequence raises. Operands on the fast path take the host division;
/// the rest run on the `x87` crate's model, which rounds as `control`
/// says. `control` must pass [`x87_env`], so every exception is masked.
pub fn x87_neg_quotient_under(control: u16, a: u32, b: u32) -> X87Guest {
    if lanes::ordinary1(a) && lanes::ordinary1(b) && b & 0x7fff_ffff != 0 {
        let q = x87_neg_quotient(a, b);
        return X87Guest {
            value: q.value,
            flags: if q.inexact { 0x20 } else { 0 },
        };
    }
    use x87::abi as fp;
    let mut s = fp::X87Abi {
        control,
        tag: 0xffff,
        ..Default::default()
    };
    fp::ld_f32(&mut s, a);
    fp::arith(&mut s, fp::arith_op::DIV, 0, fp::src_kind::F32, u64::from(b));
    fp::unary(&mut s, fp::unary_op::CHS);
    let (_, store) = fp::st_f32(&s, 0);
    fp::store_commit(&mut s, store.status, true);
    X87Guest {
        value: store.value,
        flags: s.status & 0x3f,
    }
}

/// What [`x87_neg_quotient_under`] stores and raises.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct X87Guest {
    pub value: u32,
    /// IE, DE, ZE, OE, UE and PE as the status word gains them.
    pub flags: u16,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modeled_sse_preserves_directed_rounding_and_the_first_exception() {
        let one = 1.0f32.to_bits();
        let half_ulp = (1.0f32 / 16_777_216.0).to_bits();
        for (mode, expected) in [(0x1fa0, one), (0x3f80, one), (0x5f80, one + 1), (0x7f80, one)] {
            let mut fp = Fp::modeled(mode);
            assert_eq!(fp.add(one, half_ulp), expected);
            assert_eq!(fp.add4([one; 4], [half_ulp; 4]), [expected; 4]);
            assert_eq!(fp.comiss(0x8000_0000, 0), Some(std::cmp::Ordering::Equal));
            assert_eq!(fp.mxcsr(), Some(mode | simd::PE));
            assert!(fp.exact());
        }
        let mut fp = Fp::for_guest(0x0f80);
        fp.add(one, half_ulp);
        assert!(!fp.exact());
        fp.sqrt(0xbf80_0000);
        assert_eq!(fp.mxcsr(), Some(0x0f80 | simd::PE));
    }

    #[test]
    fn packed_range_controls_both_guest_dispatch_and_tracked_decline() {
        let one = 1.0f32.to_bits();
        for word in [0, 0x8000_0000, 1, lanes::LOW - 1, lanes::LOW, lanes::HIGH - 1,
                     lanes::HIGH, 0x7f80_0000, 0xffc0_1234] {
            for i in 0..8 {
                let mut operands = [[one; 4]; 2];
                operands[i / 4][i % 4] = word;
                let [a, b] = operands;
                let mut tracked = Fp::tracked(0x1fa0);
                tracked.mul4(a, b);
                assert_eq!(tracked.exact(), lanes::ordinary1(word));
                for mode in [0x1f80, 0x1fa0, 0x5fa0] {
                    let mut guest = Fp::guest(mode);
                    let mut model = Fp::modeled(mode);
                    assert_eq!(guest.mul4(a, b), model.mul4(a, b));
                    assert_eq!(guest.mxcsr(), model.mxcsr());
                    assert_eq!(guest.exact(), model.exact());
                }
            }
        }
    }

    #[test]
    fn guest_arithmetic_runs_under_any_masked_mxcsr() {
        let (a, b) = (1.1f32.to_bits(), 3.3f32.to_bits());
        // PE clear: the result is the host's and PE comes out set.
        let mut fp = Fp::guest(0x1f80);
        assert_eq!(fp.mul(a, b), (1.1f32 * 3.3).to_bits());
        assert_eq!(fp.mxcsr(), Some(0x1fa0));
        let q = fp.mul4([a; 4], [b; 4]);
        assert_eq!(q, [(1.1f32 * 3.3).to_bits(); 4]);
        assert!(fp.exact());
        // An exact operation leaves PE clear.
        let mut fp = Fp::guest(0x1f80);
        assert_eq!(fp.add(1.0f32.to_bits(), 2.0f32.to_bits()), 3.0f32.to_bits());
        assert_eq!(fp.mxcsr(), Some(0x1f80));
        // Operands off the fast range take the SSE model: a product that
        // underflows raises UE and PE, and the result is the model's.
        let tiny = 1.0e-30f32.to_bits();
        let mut fp = Fp::guest(0x1fa0);
        let mut m = 0x1fa0;
        let want = simd::mulss(&mut m, u128::from(tiny), tiny).unwrap() as u32;
        assert_eq!(fp.mul(tiny, tiny), want);
        assert_eq!(fp.mxcsr(), Some(m));
        assert_ne!(m & simd::UE, 0);
        assert!(fp.exact());
        // A comiss operand: a NaN raises IE.
        fp.check(0x7fc0_0000);
        assert_ne!(fp.mxcsr().unwrap() & simd::IE, 0);
        // Round toward zero is modelled, not refused.
        let mut fp = Fp::guest(0x7f80);
        assert_eq!(fp.div(1.0f32.to_bits(), 3.0f32.to_bits()), 0x3eaa_aaaa);
        assert!(fp.exact());
        // An unmasked exception is the guest's `#XM`: refused.
        let mut fp = Fp::guest(0x0f80);
        fp.mul(a, b);
        assert!(!fp.exact());
        // Without `guest` nothing changes: off-range operands refuse.
        let mut fp = Fp::new();
        fp.mul(tiny, tiny);
        assert!(!fp.exact());
        assert_eq!(fp.mxcsr(), None);
    }

    #[test]
    fn x87_environment_needs_masked_nearest_and_free_registers() {
        // TOP 0, every register empty.
        assert!(x87_env(0x037f, 0, 0xffff, 2));
        assert!(x87_env(0x027f, 0, 0xffff, 2));
        assert!(x87_env(0x007f, 0, 0xffff, 2));
        assert!(!x87_env(0x037f, 0, 0xffff, 9), "more than eight pushes");
        assert!(!x87_env(0x017f, 0, 0xffff, 2), "reserved precision");
        assert!(!x87_env(0x0b7f, 0, 0xffff, 2), "round up");
        assert!(!x87_env(0x037e, 0, 0xffff, 2), "IE unmasked");
        assert!(!x87_env(0x037f, 0x80, 0xffff, 2), "exception pending");
        // TOP 0: pushes go to physical 7 then 6.
        let tag = 0xffff & !(3 << 12);
        assert!(x87_env(0x037f, 0, tag, 1));
        assert!(!x87_env(0x037f, 0, tag, 2));
        // TOP 3: pushes go to physical 2 then 1.
        let status = 3 << 11;
        assert!(x87_env(0x037f, status, 0xffff & !(3 << 6), 2));
        assert!(!x87_env(0x037f, status, 0xffff & !(3 << 2), 2));
    }

    #[test]
    fn software_x87_accepts_every_rounding_mode_with_the_same_safety_checks() {
        for rc in [0, 0x400, 0x800, 0xc00] {
            for pc in [0x007f, 0x027f, 0x037f] {
                let control = pc | rc;
                assert!(x87_soft_env(control, 0, 0xffff, 8));
                assert_eq!(x87_env(control, 0, 0xffff, 8), rc == 0);
            }
            let control = 0x027f | rc;
            assert!(!x87_soft_env(0x017f | rc, 0, 0xffff, 8), "reserved precision");
            for bit in 0..6 {
                assert!(!x87_soft_env(control & !(1 << bit), 0, 0xffff, 8), "unmasked exception {bit}");
            }
            assert!(!x87_soft_env(control, 0x80, 0xffff, 8), "exception pending");
            assert!(!x87_soft_env(control, 0, 0xffff, 9), "too many pushes");
            // TOP 3, physical register 1 occupied on the second push.
            let tag = 0xffff & !(3 << 2);
            assert!(x87_soft_env(control, 3 << 11, tag, 1));
            assert!(!x87_soft_env(control, 3 << 11, tag, 2));
        }
    }

    /// The guest sequence on the `x87` crate, in each precision control.
    fn guest_neg_quotient(control: u16, a: u32, b: u32) -> X87Store {
        use x87::abi as fp;
        let mut s = fp::X87Abi {
            control,
            tag: 0xffff,
            ..Default::default()
        };
        fp::ld_f32(&mut s, a);
        fp::arith(&mut s, fp::arith_op::DIV, 0, fp::src_kind::F32, u64::from(b));
        fp::unary(&mut s, fp::unary_op::CHS);
        let (_, store) = fp::st_f32(&s, 0);
        fp::store_commit(&mut s, store.status, true);
        X87Store {
            value: store.value,
            inexact: s.status & fp::H2_FP_PE != 0,
        }
    }

    #[test]
    fn guest_quotient_models_operands_off_the_fast_path() {
        let tiny = 1.0e-30f32.to_bits();
        let sub = 0x0000_0001;
        let cases = [
            (1.0f32.to_bits(), 3.0f32.to_bits()),
            (tiny, 3.0f32.to_bits()),
            (1.0f32.to_bits(), tiny),
            (sub, 1.0f32.to_bits()),
            (1.0f32.to_bits(), 0),
            (0, 0),
            (0x7fc0_0000, 1.0f32.to_bits()),
            (0x7f80_0000, 2.0f32.to_bits()),
        ];
        for (a, b) in cases {
            for control in [0x007f, 0x027f, 0x037f] {
                use x87::abi as fp;
                let mut s = fp::X87Abi {
                    control,
                    tag: 0xffff,
                    ..Default::default()
                };
                fp::ld_f32(&mut s, a);
                fp::arith(&mut s, fp::arith_op::DIV, 0, fp::src_kind::F32, u64::from(b));
                fp::unary(&mut s, fp::unary_op::CHS);
                let (_, store) = fp::st_f32(&s, 0);
                fp::store_commit(&mut s, store.status, true);
                let got = x87_neg_quotient_under(control, a, b);
                assert_eq!(got.value, store.value, "{a:#x} / {b:#x} control {control:#x}");
                assert_eq!(got.flags, s.status & 0x3f, "{a:#x} / {b:#x} control {control:#x}");
            }
        }
        // A subnormal dividend raises DE; a zero divisor ZE.
        assert_ne!(x87_neg_quotient_under(0x027f, sub, 1.0f32.to_bits()).flags & 0x02, 0);
        assert_ne!(x87_neg_quotient_under(0x027f, 1.0f32.to_bits(), 0).flags & 0x04, 0);
    }

    #[test]
    fn guest_comiss_orders_nan_as_unordered_and_raises_ie() {
        let mut fp = Fp::guest(0x1f80);
        assert_eq!(fp.comiss(0x7fc0_0000, 0), None);
        assert_ne!(fp.mxcsr().unwrap() & simd::IE, 0);
        assert!(fp.exact());
        let mut fp = Fp::guest(0x1f80);
        assert_eq!(fp.comiss(1, 0), Some(std::cmp::Ordering::Greater));
        assert_ne!(fp.mxcsr().unwrap() & simd::DE, 0);
        // Off guest the same operands decline.
        let mut fp = Fp::new();
        assert_eq!(fp.comiss(0x7fc0_0000, 0), None);
        assert!(!fp.exact());
    }

    #[test]
    fn guest_ucomiss_raises_ie_only_for_a_signalling_nan() {
        let mut fp = Fp::guest(0x1f80);
        assert_eq!(fp.ucomiss(0x7fc0_0000, 0), None);
        assert_eq!(fp.mxcsr(), Some(0x1f80));
        assert_eq!(fp.ucomiss(0x7fa0_0000, 0), None);
        assert_ne!(fp.mxcsr().unwrap() & simd::IE, 0);
        let mut fp = Fp::guest(0x1f80);
        assert_eq!(fp.ucomiss(1, 0), Some(std::cmp::Ordering::Greater));
        assert_ne!(fp.mxcsr().unwrap() & simd::DE, 0);
        let mut fp = Fp::new();
        assert_eq!(fp.ucomiss(0x7fc0_0000, 0), None);
        assert!(!fp.exact());
    }

    #[test]
    fn negated_quotient_matches_the_x87_in_every_precision() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let edges = [
            0u32,
            0x8000_0000,
            crate::lanes::LOW,
            crate::lanes::HIGH - 1,
            0x3f80_0000,
            0xbf80_0000,
            0x4040_0000,
            0x3eaa_aaab,
        ];
        for i in 0..20_000 {
            let r = next();
            let pick = |w: u64| {
                if w % 5 == 0 {
                    edges[(w >> 8) as usize % edges.len()]
                } else {
                    // Magnitudes across the whole fast-path range.
                    let span = crate::lanes::HIGH - crate::lanes::LOW;
                    let m = crate::lanes::LOW + (w >> 3) as u32 % span;
                    m | (((w >> 40) as u32 & 1) << 31)
                }
            };
            let a = pick(r);
            let mut b = pick((r >> 17) | ((i as u64) << 47));
            if b & 0x7fff_ffff == 0 {
                b = 0x3f80_0000;
            }
            let got = x87_neg_quotient(a, b);
            for control in [0x007f, 0x027f, 0x037f] {
                assert_eq!(
                    got,
                    guest_neg_quotient(control, a, b),
                    "{a:#x} / {b:#x} control {control:#x}"
                );
            }
        }
    }

    #[test]
    fn tracked_arithmetic_is_the_fast_path_and_raises_pe() {
        let (a, b) = (1.1f32.to_bits(), 3.3f32.to_bits());
        // The live MXCSR, PE clear: host results, PE out set.
        let mut fp = Fp::tracked(0x1f80);
        assert_eq!(fp.add(1.0f32.to_bits(), 2.0f32.to_bits()), 3.0f32.to_bits());
        assert_eq!(fp.mxcsr(), Some(0x1f80), "an exact add raises nothing");
        assert_eq!(fp.mul(a, b), (1.1f32 * 3.3).to_bits());
        assert_eq!(fp.div(a, b), (1.1f32 / 3.3).to_bits());
        assert_eq!(fp.mul4([a; 4], [b; 4]), [(1.1f32 * 3.3).to_bits(); 4]);
        fp.check(a);
        assert_eq!(fp.mxcsr(), Some(0x1fa0));
        assert!(fp.exact());
        // An operand off the fast path declines, as under `new`, in a
        // scalar, a packed operation and a compare alike.
        let runs: [fn(&mut Fp); 4] = [
            |fp| {
                fp.mul(1.0e-30f32.to_bits(), 1.0e-30f32.to_bits());
            },
            |fp| {
                fp.add4([0; 4], [0x7f80_0000, 0, 0, 0]);
            },
            |fp| {
                fp.div(1.0f32.to_bits(), 0);
            },
            |fp| fp.check(0x7fc0_0000),
        ];
        for run in runs {
            let mut fp = Fp::tracked(0x1f80);
            run(&mut fp);
            assert!(!fp.exact());
        }
        assert!(guest_env(0x1f80) && guest_env(0x1fa0));
        assert!(!guest_env(0x3f80) && !guest_env(0x1f00));
    }

    #[test]
    fn environment_needs_masked_nearest_and_sticky_precision() {
        assert!(fast_env(0x1fa0));
        assert!(fast_env(0x9fe0));
        assert!(!fast_env(0x1f80));
        assert!(!fast_env(0x3fa0));
        assert!(!fast_env(0x1f20));
    }

    #[test]
    fn out_of_range_operands_decline() {
        let mut fp = Fp::new();
        assert_eq!(fp.add(1.5f32.to_bits(), 2.0f32.to_bits()), 3.5f32.to_bits());
        assert!(fp.exact());
        fp.mul(1.0f32.to_bits(), 1);
        assert!(!fp.exact());
        let mut fp = Fp::new();
        fp.add4([0; 4], [0x7f80_0000, 0, 0, 0]);
        assert!(!fp.exact());
    }

    #[test]
    fn truncation_range_excludes_overflow() {
        assert!(truncates(2.5f32.to_bits()));
        assert!(truncates((-2147483520.0f32).to_bits()));
        assert!(!truncates(2147483648.0f32.to_bits()));
        assert_eq!(truncate((-2.75f32).to_bits()), -2);
    }

    #[test]
    fn division_rounds_once_and_declines_zero_divisors() {
        let mut fp = Fp::new();
        assert_eq!(fp.div(1.0f32.to_bits(), 3.0f32.to_bits()), (1.0f32 / 3.0).to_bits());
        assert_eq!(fp.div(0x8000_0000, 2.0f32.to_bits()), 0x8000_0000, "-0 / 2 = -0");
        assert!(fp.exact());
        fp.div(1.0f32.to_bits(), 0);
        assert!(!fp.exact(), "0/0's NaN payload is the host's");
        let mut fp = Fp::new();
        fp.div(0x7f80_0000, 2.0f32.to_bits());
        assert!(!fp.exact(), "an infinity operand is off the fast path");
    }
}
