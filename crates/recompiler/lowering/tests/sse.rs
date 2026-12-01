//! The SSE recipes (`lowering::sse`) through the model against the
//! interpreter's SSE code (`ir::interp::sse_op`, what the helper runs):
//! over edge values (signed zeros, denormals, the range's exponent edges,
//! infinities, quiet and signalling NaNs of both signs, the exact-integer
//! bounds) and random lanes, under every rounding mode, FTZ, sticky flags
//! and unmasked exceptions. A recipe that answers done has written
//! exactly the helper's result and MXCSR; one that falls back has changed
//! nothing. Every form takes its recipe for some of the records.

use ir::SseOp;
use lowering::model::{Memory, Ran, run};
use lowering::sse::{self, Form};
use lowering::steps::Ty;

const MX: u64 = 0x100;
const ARGS: u64 = 0x200;
const OUT: u64 = 0x300;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }

    /// A lane: an edge value, a normal in or near the arithmetic range, a
    /// small integer's float, or raw bits.
    fn lane(&mut self) -> u32 {
        let r = self.next();
        match r % 6 {
            0 => EDGES[(r >> 8) as usize % EDGES.len()],
            1 | 2 => {
                let e = 64 + self.next() % 128;
                (self.next() & 0x807f_ffff) | e << 23
            }
            3 => {
                // Small mantissas: exact sums, products and roots.
                let e = 120 + self.next() % 16;
                (self.next() & 0x8000_0000) | e << 23 | (self.next() & 0x7) << 20
            }
            4 => (self.next() as i32 >> (self.next() % 32)) as u32,
            _ => self.next(),
        }
    }

    fn reg(&mut self) -> u128 {
        (0..4).fold(0, |v, i| v | u128::from(self.lane()) << (32 * i))
    }

    /// A lane the arithmetic recipes take (or, rarely, a signed zero),
    /// small mantissas a third of the time.
    fn native(&mut self) -> u32 {
        let r = self.next();
        match r % 12 {
            0 => r & 0x8000_0000,
            1..=4 => {
                let e = 120 + self.next() % 16;
                (self.next() & 0x8000_0000) | e << 23 | (self.next() & 0x7) << 20
            }
            _ => {
                let e = 67 + self.next() % 121;
                (self.next() & 0x807f_ffff) | e << 23
            }
        }
    }

    fn native_reg(&mut self) -> u128 {
        (0..4).fold(0, |v, i| v | u128::from(self.native()) << (32 * i))
    }
}

const EDGES: [u32; 30] = [
    0,
    0x8000_0000,
    1,
    0x8000_0001,
    0x007f_ffff,
    0x0080_0000,
    0x8080_0000,
    0x2100_0000, // exponent 66
    0x2180_0000, // 67
    0xa1ff_ffff,
    0x2200_0001, // 68
    0x5d7f_ffff, // 186
    0x5d80_0000, // 187
    0xdd80_0001,
    0x5e00_0000, // 188
    0x7f7f_ffff,
    0x7f80_0000,
    0xff80_0000,
    0x7fc0_0000,
    0xffc0_0000,
    0x7f80_0001,
    0xffa0_0000,
    0x3f80_0000,
    0xbf80_0000,
    0x4b80_0000, // 2^24
    0xcb80_0000,
    0x4b80_0001, // 2^24 + 2
    0x4f00_0000,
    0x3dcc_cccd, // 0.1
    0x4040_0000,
];

const MODES: [u32; 12] = [
    0x1f80, 0x1fa0, 0x1fbf, 0x9f80, 0x3f80, 0x5f80, 0x7f80, 0x1f00, 0x0f80, 0x1e80, 0x1f81, 0x17a0,
];

/// The integer edges `cvtsi2ss` is guarded at.
const INTS: [u32; 10] =
    [0, 1, u32::MAX, 0x0100_0000, 0xff00_0000, 0x0100_0001, 0xfeff_ffff, 0x8000_0000, 0x7fff_ffff, 0x00ff_ffff];

fn op(f: Form) -> SseOp {
    use Form::*;
    match f {
        AddSs => SseOp::AddSs,
        AddPs => SseOp::AddPs,
        SubSs => SseOp::SubSs,
        SubPs => SseOp::SubPs,
        MulSs => SseOp::MulSs,
        MulPs => SseOp::MulPs,
        DivSs => SseOp::DivSs,
        DivPs => SseOp::DivPs,
        SqrtSs => SseOp::SqrtSs,
        SqrtPs => SseOp::SqrtPs,
        Comiss => SseOp::Comiss,
        Ucomiss => SseOp::Ucomiss,
        Cvtsi2ss => SseOp::Cvtsi2ss,
    }
}

const OUT_FILL: u128 = 0xeeee_eeee_eeee_eeee_eeee_eeee_eeee_eeee;

/// One record: `form` on `args` under `mxcsr`, recipe against helper.
/// Answers whether the recipe took it.
fn check(form: Form, mxcsr: u32, args: [u128; 2]) -> bool {
    let o = op(form);
    let (ins, outs) = o.signature();
    thread_local! {
        static ALL: Vec<lowering::steps::Recipe> = sse::all(Ty::I64);
    }
    let mut mem = Memory::default();
    mem.set_u32(MX, mxcsr);
    for (k, a) in args.iter().enumerate() {
        mem.set_u64(ARGS + 16 * k as u64, *a as u64);
        mem.set_u64(ARGS + 16 * k as u64 + 8, (*a >> 64) as u64);
    }
    mem.set_u64(OUT, OUT_FILL as u64);
    mem.set_u64(OUT + 8, OUT_FILL as u64);
    let before = mem.snapshot();
    let ran = ALL.with(|all| run(&all[form.index()], &mut mem, &[MX, ARGS, OUT]));

    let operands: Vec<u128> = ins.iter().zip(args).map(|(w, a)| a & w.mask()).collect();
    let mut m = mxcsr;
    let want = ir::interp::sse_op(&mut m, o, &operands);
    match ran {
        Ran::Fallback => {
            assert_eq!(mem.snapshot(), before, "{form:?} {mxcsr:#x} {args:x?}: fell back having written");
            false
        }
        Ran::Done(_) => {
            let n = outs[0].bytes();
            let got = u128::from(mem.u64(OUT)) | u128::from(mem.u64(OUT + 8)) << 64;
            let got_mx = mem.u32(MX);
            let Ok(want) = want else {
                panic!("{form:?} {mxcsr:#x} {args:x?}: done, but the helper raises #XM");
            };
            let mask = if n == 16 { u128::MAX } else { (1u128 << (8 * n)) - 1 };
            assert_eq!(
                (got & mask, got_mx),
                (want, m),
                "{form:?} {mxcsr:#x} {args:x?}: (result, mxcsr) recipe vs helper"
            );
            assert_eq!(got & !mask, OUT_FILL & !mask, "{form:?}: wrote past the result");
            true
        }
    }
}

#[test]
fn every_form_matches_the_helper_or_leaves_it_everything() {
    let mut rng = Rng(0x5353_4520_7265_6369);
    for form in Form::ALL {
        let mut taken = 0u32;
        let mut total = 0u32;
        let mut go = |mx: u32, args: [u128; 2]| {
            total += 1;
            taken += check(form, mx, args) as u32;
        };
        // Every pair of edges in lane 0 (and spread over the packed lanes).
        for (i, &x) in EDGES.iter().enumerate() {
            for (j, &y) in EDGES.iter().enumerate() {
                // Lane 0 the pair; lanes 1-3 other edges.
                let spread = |v: u32, k: usize| {
                    (1..4).fold(u128::from(v), |acc, l| acc | u128::from(EDGES[(k + l * 7) % EDGES.len()]) << (32 * l))
                };
                let (a, b) = (spread(x, i), spread(y, j));
                for mx in [0x1f80, 0x1fa0, 0x9f80, 0x3f80] {
                    go(mx, [a, b]);
                }
            }
        }
        if form == Form::Cvtsi2ss {
            for i in INTS {
                for mx in MODES {
                    go(mx, [rng.reg(), u128::from(i)]);
                }
            }
        }
        for _ in 0..20_000 {
            let mx = MODES[rng.next() as usize % MODES.len()];
            go(mx, [rng.reg(), rng.reg()]);
        }
        // The native range, under the modes the recipes take and not.
        for _ in 0..20_000 {
            let mx = MODES[rng.next() as usize % 4];
            let mut a = rng.native_reg();
            if form == Form::SqrtPs {
                // Non-negative lanes; a -0 stays.
                for l in 0..4 {
                    if (a >> (32 * l)) as u32 & 0x7fff_ffff != 0 {
                        a &= !(1u128 << (32 * l + 31));
                    }
                }
            }
            go(mx, [a, rng.native_reg()]);
        }
        eprintln!("{form:?}: {taken} of {total} records took the recipe");
        assert!(taken * 20 > total, "{form:?}: only {taken} of {total} records took the recipe");
        assert!(taken < total, "{form:?}: every record took the recipe");
    }
}

#[test]
fn directed_rounding_ftz_and_unmasked_exceptions_fall_back_for_arithmetic() {
    let one_third = [0x3eaa_aaab_u128 | 0x3eaa_aaab << 32 | 0x3eaa_aaab << 64 | 0x3eaa_aaab << 96, 0x3f80_0000];
    // In range and the mode right: taken, PE set.
    assert!(check(Form::AddSs, 0x1f80, one_third));
    // Directed rounding or any unmasked exception: the helper's.
    for mx in [0x3f80, 0x5f80, 0x7f80, 0x1f00, 0x1e80, 0x1d80, 0x1b80, 0x1780, 0x0f80] {
        assert!(!check(Form::AddSs, mx, one_third), "{mx:#x}");
        assert!(!check(Form::MulPs, mx, one_third), "{mx:#x}");
    }
    // FTZ cannot matter in the range: taken.
    assert!(check(Form::AddPs, 0x9f80, one_third));
    // Compares and exact conversions need no mode at all.
    assert!(check(Form::Comiss, 0x0000, [0x3f80_0000, 0x4000_0000]));
    assert!(check(Form::Ucomiss, 0x6000, [0x8000_0000, 0]));
    assert!(check(Form::Cvtsi2ss, 0x6000, [0, 0x00ff_ffff]));
    assert!(!check(Form::Cvtsi2ss, 0x1f80, [0, 0x0100_0001]));
}
