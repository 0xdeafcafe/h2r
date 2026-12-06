//! Thread-local floating-point status: the hardware's on the two native
//! simulation targets, [`soft`]'s elsewhere (wasm32).
//! Arithmetic whose flags matter uses side-effecting asm. Ordinary Rust
//! arithmetic can be folded or hoisted even when its result is black_box'ed.
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
use core::arch::asm;

#[cfg(target_arch = "x86_64")]
mod status {
    use super::asm;

    pub type Word = u32;
    // IE, ZE, OE, UE in MXCSR.
    pub const REJECT: Word = 0x1d;
    // PE in MXCSR.
    pub const INEXACT: Word = 0x20;

    pub fn read() -> Word {
        let mut word = 0u32;
        // SAFETY: SSE2 is baseline and the destination is a writable m32.
        unsafe { asm!("stmxcsr [{p}]", p = in(reg) &mut word, options(nostack, preserves_flags)) };
        word
    }

    pub fn write(word: Word) {
        // SAFETY: all control/reserved bits come from this thread's MXCSR.
        unsafe { asm!("ldmxcsr [{p}]", p = in(reg) &word, options(nostack)) };
    }

    pub fn fast_env() -> bool {
        read() & 0x7f80 == 0x1f80
    }

    pub fn start() -> Option<Word> {
        let old = read();
        // All six exceptions masked, nearest-even, gradual underflow.
        if old & 0xffc0 != 0x1f80 {
            return None;
        }
        write(old & !0x3f);
        Some(old)
    }

    #[test]
    fn unsupported_mxcsr_controls_decline_before_arithmetic() {
        struct Restore(Word);
        impl Drop for Restore {
            fn drop(&mut self) {
                write(self.0);
            }
        }
        let saved = Restore(read());
        // Preserve the status bits and set masked exceptions and nearest
        // rounding. Flip one supported control bit in each case.
        let baseline = (saved.0 & !0xffc0) | 0x1f80;
        for bit in [1 << 15, 1 << 13] {
            write(baseline | bit);
            assert_eq!(crate::det::checked::<()>(|_| panic!("kernel ran")), None);
            assert_eq!(fast_env(), bit == 1 << 15);
        }
    }
}

#[cfg(target_arch = "aarch64")]
mod status {
    use super::asm;

    pub type Word = u64;
    // IOC, DZC, OFC, UFC in FPSR.
    pub const REJECT: Word = 0xf;
    // IXC in FPSR.
    pub const INEXACT: Word = 0x10;

    pub fn read() -> Word {
        let word;
        // SAFETY: FPSR is readable in userspace.
        unsafe { asm!("mrs {}, fpsr", out(reg) word, options(nostack, preserves_flags)) };
        word
    }

    pub fn write(word: Word) {
        // SAFETY: restores userspace status or clears its cumulative flags.
        unsafe { asm!("msr fpsr, {}", in(reg) word, options(nostack)) };
    }

    fn control() -> u64 {
        let control: u64;
        // SAFETY: FPCR is readable in userspace.
        unsafe { asm!("mrs {}, fpcr", out(reg) control, options(nostack, preserves_flags)) };
        control
    }

    // Nearest rounding, masked exceptions, standard FP behavior (AH=0).
    const FAST_CONTROL: u64 = (3 << 22) | (1 << 15) | (0x1f << 8) | (1 << 1);
    pub fn fast_env() -> bool {
        control() & FAST_CONTROL == 0
    }

    pub fn start() -> Option<Word> {
        // FZ and FIZ must also be clear for a full-range operation.
        if control() & (FAST_CONTROL | (1 << 24) | 1) != 0 {
            return None;
        }
        let old = read();
        write(old & !0x9f);
        Some(old)
    }

    #[test]
    fn unsupported_fpcr_controls_decline_before_arithmetic() {
        fn set_control(value: u64) {
            // SAFETY: changes only this test thread's userspace FPCR.
            unsafe { asm!("msr fpcr, {}", in(reg) value, options(nostack)) };
        }
        struct Restore(u64);
        impl Drop for Restore {
            fn drop(&mut self) {
                set_control(self.0);
            }
        }
        let saved = Restore(control());
        let baseline = saved.0 & !(FAST_CONTROL | (1 << 24) | 1);
        for bit in [1 << 24, 1 << 22] {
            set_control(baseline | bit);
            assert_eq!(crate::det::checked::<()>(|_| panic!("kernel ran")), None);
            assert_eq!(fast_env(), bit == 1 << 24);
        }
    }
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
mod status {
    pub use super::soft::{read, write, Word, INEXACT, REJECT};

    /// WebAssembly's float is IEEE 754 with nearest-even rounding, gradual
    /// underflow and no traps, always: the fast controls.
    pub fn fast_env() -> bool {
        true
    }

    pub fn start() -> Option<Word> {
        let old = read();
        write(old & !0x3f);
        Some(old)
    }
}

pub(super) use status::*;

/// The exception flags in software, for a target with no floating-point
/// status to read (wasm32): a thread's sticky word in MXCSR's layout, and
/// each operation's IEEE 754 flags, nearest-even with every exception
/// masked. Binary32 is the `simd` crate's bit-exact SSE model. Binary64 is
/// the target's own correctly rounded operation, with inexact proven
/// exactly: by the rounding error of a sum (TwoSum), and for a product,
/// quotient or root by integer arithmetic on the significands (the result
/// times the divisor is the dividend, the root squared is the operand). Built natively too, so its tests hold it to the
/// host's hardware flags (`soft_flags_match_the_hardware`).
#[cfg_attr(any(target_arch = "x86_64", target_arch = "aarch64"), allow(dead_code))]
pub(super) mod soft {
    use std::cell::Cell;

    pub type Word = u32;
    const IE: Word = 0x01;
    const ZE: Word = 0x04;
    const OE: Word = 0x08;
    const UE: Word = 0x10;
    const PE: Word = 0x20;
    // IE, ZE, OE, UE.
    pub const REJECT: Word = IE | ZE | OE | UE;
    pub const INEXACT: Word = PE;

    thread_local! {
        static STATUS: Cell<Word> = const { Cell::new(0) };
    }

    pub fn read() -> Word {
        STATUS.with(Cell::get)
    }

    pub fn write(word: Word) {
        STATUS.with(|s| s.set(word));
    }

    fn raise(flags: Word) {
        STATUS.with(|s| s.set(s.get() | flags));
    }

    /// MXCSR with every exception masked and nearest rounding.
    const MASKED: u32 = 0x1f80;

    fn sse(model: fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>, a: f32, b: f32) -> f32 {
        let mut mxcsr = MASKED;
        let r = model(&mut mxcsr, u128::from(a.to_bits()), b.to_bits()).expect("every exception is masked");
        raise(mxcsr & 0x3f);
        f32::from_bits(r as u32)
    }

    pub fn add32(a: f32, b: f32) -> f32 {
        sse(simd::addss, a, b)
    }
    pub fn sub32(a: f32, b: f32) -> f32 {
        sse(simd::subss, a, b)
    }
    pub fn mul32(a: f32, b: f32) -> f32 {
        sse(simd::mulss, a, b)
    }
    pub fn div32(a: f32, b: f32) -> f32 {
        sse(simd::divss, a, b)
    }
    pub fn sqrt32(value: f32) -> f32 {
        sse(simd::sqrtss, 0.0, value)
    }

    fn signalling64(v: f64) -> bool {
        v.is_nan() && v.to_bits() & (1 << 51) == 0
    }

    /// The flags of a binary64 result `r` of finite or special operands:
    /// `exact` is whether `r` is the exact value, asked only of a finite
    /// result from finite operands.
    fn flags64(r: f64, operands: &[f64], zero_divide: bool, exact: impl FnOnce() -> bool) -> Word {
        if operands.iter().any(|&v| signalling64(v)) {
            return IE;
        }
        if operands.iter().any(|v| v.is_nan()) {
            return 0;
        }
        if r.is_nan() {
            return IE;
        }
        if zero_divide {
            return ZE;
        }
        if !operands.iter().all(|v| v.is_finite()) {
            return 0;
        }
        if r.is_infinite() {
            return OE | PE;
        }
        if exact() {
            return 0;
        }
        if r.abs() < f64::MIN_POSITIVE { UE | PE } else { PE }
    }

    /// `|v|` as `m * 2^e` exactly, `m` an integer of at most 53 bits:
    /// finite, nonzero `v` only.
    fn parts(v: f64) -> (u128, i32) {
        let bits = v.to_bits() & 0x7fff_ffff_ffff_ffff;
        let (exp, frac) = ((bits >> 52) as i32, bits & ((1 << 52) - 1));
        if exp == 0 { (u128::from(frac), -1074) } else { (u128::from(frac | 1 << 52), exp - 1075) }
    }

    /// `p * 2^ep == q * 2^eq` for nonzero `p` and `q`.
    fn same_value((mut p, mut ep): (u128, i32), (mut q, mut eq): (u128, i32)) -> bool {
        let (zp, zq) = (p.trailing_zeros(), q.trailing_zeros());
        p >>= zp;
        ep += zp as i32;
        q >>= zq;
        eq += zq as i32;
        p == q && ep == eq
    }

    /// `x * y` exactly, for nonzero finite `x` and `y`: at most 106 bits.
    fn product(x: f64, y: f64) -> (u128, i32) {
        let ((mx, ex), (my, ey)) = (parts(x), parts(y));
        (mx * my, ex + ey)
    }

    pub fn add64(a: f64, b: f64) -> f64 {
        let r = a + b;
        raise(flags64(r, &[a, b], false, || {
            // TwoSum: the error of a + b, exact for any finite sum.
            let bv = r - a;
            let av = r - bv;
            (a - av) + (b - bv) == 0.0
        }));
        r
    }

    pub fn sub64(a: f64, b: f64) -> f64 {
        let r = a - b;
        raise(flags64(r, &[a, b], false, || {
            let bv = r - a;
            let av = r - bv;
            (a - av) + (-b - bv) == 0.0
        }));
        r
    }

    pub fn mul64(a: f64, b: f64) -> f64 {
        let r = a * b;
        raise(flags64(r, &[a, b], false, || {
            if a == 0.0 || b == 0.0 {
                return true;
            }
            r != 0.0 && same_value(product(a, b), parts(r))
        }));
        r
    }

    pub fn div64(a: f64, b: f64) -> f64 {
        let r = a / b;
        let zero_divide = b == 0.0 && a.is_finite() && a != 0.0;
        raise(flags64(r, &[a, b], zero_divide, || {
            // Exact when the quotient times the divisor is the dividend.
            if a == 0.0 {
                return true;
            }
            r != 0.0 && same_value(product(r, b), parts(a))
        }));
        r
    }

    pub fn sqrt64(value: f64) -> f64 {
        let r = value.sqrt();
        raise(flags64(r, &[value], false, || r == 0.0 || same_value(product(r, r), parts(value))));
        r
    }

    /// `cvtsd2ss`: binary64 to binary32, nearest-even.
    pub fn narrow(value: f64) -> f32 {
        let r = value as f32;
        let flags = if signalling64(value) {
            IE
        } else if !value.is_finite() {
            0
        } else if r.is_infinite() {
            OE | PE
        } else if f64::from(r) == value {
            0
        } else if r.abs() < f32::MIN_POSITIVE {
            UE | PE
        } else {
            PE
        };
        raise(flags);
        r
    }
}

// The scalar instructions must execute even if a later comparison discards
// the result. Do not mark these asm blocks pure or preserves_flags:
// floating-point status is a side effect of every operation.
macro_rules! binary {
    ($name:ident, $ty:ty, $x86:literal, $arm:literal, $width:literal) => {
        #[inline]
        pub(super) fn $name(a: $ty, b: $ty) -> $ty {
            #[cfg(target_arch = "x86_64")]
            {
                let mut out = a;
                // SAFETY: SSE2 baseline; register operands, no memory access.
                unsafe { asm!(concat!($x86, " {out}, {b}"),
                    out = inout(xmm_reg) out, b = in(xmm_reg) b, options(nostack)) };
                out
            }
            #[cfg(target_arch = "aarch64")]
            {
                let out;
                // SAFETY: AArch64 baseline scalar FP, register operands.
                unsafe { asm!(concat!($arm, " {out:", $width, "}, {a:", $width, "}, {b:", $width, "}"),
                    out = lateout(vreg) out, a = in(vreg) a, b = in(vreg) b, options(nostack)) };
                out
            }
            #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
            {
                soft::$name(a, b)
            }
        }
    };
}

binary!(add32, f32, "addss", "fadd", "s");
binary!(sub32, f32, "subss", "fsub", "s");
binary!(mul32, f32, "mulss", "fmul", "s");
binary!(div32, f32, "divss", "fdiv", "s");
binary!(add64, f64, "addsd", "fadd", "d");
binary!(sub64, f64, "subsd", "fsub", "d");
binary!(mul64, f64, "mulsd", "fmul", "d");
binary!(div64, f64, "divsd", "fdiv", "d");

macro_rules! unary {
    ($name:ident, $src:ty, $dst:ty, $x86:literal, $arm:literal) => {
        #[inline]
        pub(super) fn $name(value: $src) -> $dst {
            #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
            {
                let out;
                // SAFETY: baseline scalar FP instructions, register operands.
                unsafe {
                    #[cfg(target_arch = "x86_64")]
                    asm!($x86, out = lateout(xmm_reg) out, value = in(xmm_reg) value, options(nostack));
                    #[cfg(target_arch = "aarch64")]
                    asm!($arm, out = lateout(vreg) out, value = in(vreg) value, options(nostack));
                }
                out
            }
            #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
            {
                soft::$name(value)
            }
        }
    };
}

unary!(
    narrow,
    f64,
    f32,
    "cvtsd2ss {out}, {value}",
    "fcvt {out:s}, {value:d}"
);
unary!(
    sqrt32,
    f32,
    f32,
    "sqrtss {out}, {value}",
    "fsqrt {out:s}, {value:s}"
);
unary!(
    sqrt64,
    f64,
    f64,
    "sqrtsd {out}, {value}",
    "fsqrt {out:d}, {value:d}"
);

/// [`soft`] against the hardware: the same result and the same flags for
/// each operation over edge and random operands. Underflow is compared
/// away from the normal/subnormal boundary only, where hosts detect
/// tininess differently (the region declines such results anyway), and a
/// NaN result's payload is not compared.
#[cfg(all(test, any(target_arch = "x86_64", target_arch = "aarch64")))]
mod soft_tests {
    use super::*;

    /// The hardware's flags as (invalid, divide, overflow, underflow, inexact).
    fn hardware_flags() -> [bool; 5] {
        // `Word` is u64 on aarch64 (FPSR) and u32 elsewhere (MXCSR).
        #[allow(clippy::useless_conversion)]
        let w = u64::from(read());
        #[cfg(target_arch = "x86_64")]
        let bits = [0x01, 0x04, 0x08, 0x10, 0x20];
        #[cfg(target_arch = "aarch64")]
        let bits = [0x01, 0x02, 0x04, 0x08, 0x10];
        bits.map(|b| w & b != 0)
    }

    fn soft_flags() -> [bool; 5] {
        let w = soft::read();
        [0x01, 0x04, 0x08, 0x10, 0x20].map(|b| w & b != 0)
    }

    fn hardware<T>(op: impl FnOnce() -> T) -> (T, [bool; 5]) {
        let saved = read();
        let _ = start();
        let r = op();
        let flags = hardware_flags();
        write(saved);
        (r, flags)
    }

    fn software<T>(op: impl FnOnce() -> T) -> (T, [bool; 5]) {
        soft::write(0);
        let r = op();
        (r, soft_flags())
    }

    fn same(what: &str, operands: &str, hw: (u64, [bool; 5]), sw: (u64, [bool; 5]), nan: bool, tiny: bool) {
        if !nan {
            assert_eq!(hw.0, sw.0, "{what}({operands}): result");
        }
        let mut h = hw.1;
        let mut s = sw.1;
        if tiny {
            h[3] = false;
            s[3] = false;
        }
        assert_eq!(h, s, "{what}({operands}): flags [invalid, divide, overflow, underflow, inexact]");
    }

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
    }

    fn values32(rng: &mut Rng) -> Vec<f32> {
        let mut v = vec![
            0.0, -0.0, 1.0, -1.0, 3.0, 0.1, 1.5, 2.0, 1e30, -1e30, 3.4e38, f32::MAX, f32::MIN_POSITIVE,
            f32::MIN_POSITIVE * 3.0, 1e-40, -1e-45, f32::INFINITY, f32::NEG_INFINITY, f32::NAN, 1e-20, 7.0e-39,
        ];
        v.extend((0..400).map(|_| f32::from_bits(rng.next() as u32)));
        v.extend((0..200).map(|_| (rng.next() % 4096) as f32 / 16.0 - 128.0));
        v
    }

    fn values64(rng: &mut Rng) -> Vec<f64> {
        let mut v = vec![
            0.0, -0.0, 1.0, -1.0, 3.0, 0.1, 1.5, 2.0, 1e300, -1e300, f64::MAX, f64::MIN_POSITIVE,
            f64::MIN_POSITIVE * 3.0, 1e-310, -5e-324, f64::INFINITY, f64::NEG_INFINITY, f64::NAN, 1e-160, 1e-200,
            f64::from_bits(0x7ff4_0000_0000_0000),
        ];
        v.extend((0..300).map(|_| f64::from_bits(rng.next())));
        v.extend((0..200).map(|_| (rng.next() % 65536) as f64 / 256.0 - 128.0));
        v.extend((0..200).map(|_| f64::from(f32::from_bits(rng.next() as u32))));
        v
    }

    #[test]
    fn soft_flags_match_the_hardware() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        let v32 = values32(&mut rng);
        type Op32 = (&'static str, fn(f32, f32) -> f32, fn(f32, f32) -> f32);
        let ops32: [Op32; 4] = [
            ("add32", add32, soft::add32),
            ("sub32", sub32, soft::sub32),
            ("mul32", mul32, soft::mul32),
            ("div32", div32, soft::div32),
        ];
        let tiny32 = |r: f32| r != 0.0 && r.abs() <= f32::MIN_POSITIVE * 2.0;
        for (i, &a) in v32.iter().enumerate() {
            for &b in v32.iter().skip(i % 7).step_by(7) {
                for (name, hw, sw) in ops32 {
                    let h = hardware(|| hw(a, b));
                    let s = software(|| sw(a, b));
                    let operands = format!("{a:e} {:#x}, {b:e} {:#x}", a.to_bits(), b.to_bits());
                    let nan = h.0.is_nan() && s.0.is_nan();
                    let tiny = tiny32(h.0) || tiny32(s.0);
                    same(name, &operands, (u64::from(h.0.to_bits()), h.1), (u64::from(s.0.to_bits()), s.1), nan, tiny);
                }
            }
            let h = hardware(|| sqrt32(a));
            let s = software(|| soft::sqrt32(a));
            same("sqrt32", &format!("{a:e}"), (u64::from(h.0.to_bits()), h.1), (u64::from(s.0.to_bits()), s.1), h.0.is_nan() && s.0.is_nan(), false);
        }

        let v64 = values64(&mut rng);
        type Op64 = (&'static str, fn(f64, f64) -> f64, fn(f64, f64) -> f64);
        let ops64: [Op64; 4] = [
            ("add64", add64, soft::add64),
            ("sub64", sub64, soft::sub64),
            ("mul64", mul64, soft::mul64),
            ("div64", div64, soft::div64),
        ];
        let tiny64 = |r: f64| r != 0.0 && r.abs() <= f64::MIN_POSITIVE * 2.0;
        for (i, &a) in v64.iter().enumerate() {
            for &b in v64.iter().skip(i % 7).step_by(7) {
                for (name, hw, sw) in ops64 {
                    let h = hardware(|| hw(a, b));
                    let s = software(|| sw(a, b));
                    let operands = format!("{a:e} {:#x}, {b:e} {:#x}", a.to_bits(), b.to_bits());
                    let nan = h.0.is_nan() && s.0.is_nan();
                    let tiny = tiny64(h.0) || tiny64(s.0);
                    same(name, &operands, (h.0.to_bits(), h.1), (s.0.to_bits(), s.1), nan, tiny);
                }
            }
            let h = hardware(|| sqrt64(a));
            let s = software(|| soft::sqrt64(a));
            same("sqrt64", &format!("{a:e}"), (h.0.to_bits(), h.1), (s.0.to_bits(), s.1), h.0.is_nan() && s.0.is_nan(), false);
            let h = hardware(|| narrow(a));
            let s = software(|| soft::narrow(a));
            let tiny = tiny32(h.0) || tiny32(s.0);
            same("narrow", &format!("{a:e}"), (u64::from(h.0.to_bits()), h.1), (u64::from(s.0.to_bits()), s.1), h.0.is_nan() && s.0.is_nan(), tiny);
        }
    }

    /// A region runs on the soft status as it does on the hardware's:
    /// inexact is reported, an overflow declines.
    #[test]
    fn soft_status_sticks_and_clears() {
        soft::write(0);
        let _ = soft::add32(0.1, 0.2);
        assert_eq!(soft::read() & soft::INEXACT, soft::INEXACT);
        let _ = soft::mul64(f64::MAX, 2.0);
        assert_ne!(soft::read() & soft::REJECT, 0);
        soft::write(0);
        let _ = soft::add64(1.5, 2.25);
        assert_eq!(soft::read(), 0, "an exact sum raises nothing");
    }
}
