use super::*;
use x87::abi as fp;

/// `fld b; fld a; f<op> st, st(1); fsqrt?; fstp dword` on the `x87`
/// crate's model.
fn model(control: u16, a: u32, op: u32, b: u32, sqrt: bool) -> (u32, u16) {
    let mut s = fp::X87Abi {
        control,
        tag: 0xffff,
        ..Default::default()
    };
    fp::ld_f32(&mut s, b);
    fp::ld_f32(&mut s, a);
    fp::arith(&mut s, op, 0, fp::src_kind::ST, 1);
    if sqrt {
        fp::unary(&mut s, fp::unary_op::SQRT);
    }
    let (_, store) = fp::st_f32(&s, 0);
    fp::store_commit(&mut s, store.status, true);
    (store.value, s.status & 0x3f)
}

fn ours(control: u16, a: u32, op: u32, b: u32, sqrt: bool) -> (u32, u16) {
    let x = X87::new(control);
    let (a, b) = (x.load32(a), x.load32(b));
    let mut r = match op {
        fp::arith_op::ADD => x.add(a, b),
        fp::arith_op::SUB => x.sub(a, b),
        fp::arith_op::MUL => x.mul(a, b),
        _ => x.div(a, b),
    };
    if sqrt {
        r = x.sqrt(r);
    }
    (x.store32(r), x.flags())
}

const EDGES: [u32; 16] = [
    0,
    0x8000_0000,
    1,
    0x8000_0001,
    0x0080_0000,
    0x007f_ffff,
    0x3f80_0000,
    0xbf80_0000,
    0x7f7f_ffff,
    0xff7f_ffff,
    0x7f80_0000,
    0xff80_0000,
    0x7fc0_0000,
    0x7fa0_0000,
    0x0d80_0000,
    0x7280_0000,
];

#[test]
fn every_operation_matches_the_model_in_each_control() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let ops = [fp::arith_op::ADD, fp::arith_op::SUB, fp::arith_op::MUL, fp::arith_op::DIV];
    // Nearest in single, double and extended; then chop and up.
    let controls = [0x007f, 0x027f, 0x037f, 0x0e7f, 0x0a7f];
    for i in 0..40_000u32 {
        let r = next();
        let pick = |w: u64| {
            if w % 4 == 0 {
                EDGES[(w >> 8) as usize % EDGES.len()]
            } else {
                // Any exponent, any sign.
                (w >> 16) as u32
            }
        };
        let (a, b) = (pick(r), pick(r.rotate_left(29)));
        let op = ops[(r >> 60) as usize & 3];
        let sqrt = (r >> 59) & 1 == 1;
        let control = controls[i as usize % controls.len()];
        let want = model(control, a, op, b, sqrt);
        let got = ours(control, a, op, b, sqrt);
        // NaN payloads both come from the model; compare them exactly.
        assert_eq!(got, want, "{a:#x} op {op} {b:#x} sqrt {sqrt} control {control:#x}");
    }
}

#[test]
fn stores_conversions_and_compares_match_the_model() {
    for control in [0x007f, 0x027f, 0x037f] {
        for &a in &EDGES {
            for &b in &EDGES {
                let x = X87::new(control);
                let (sa, sb) = (x.load32(a), x.load32(b));
                let got = x.compare(sa, sb, false);
                let mut s = fp::X87Abi {
                    control,
                    tag: 0xffff,
                    ..Default::default()
                };
                fp::ld_f32(&mut s, b);
                fp::ld_f32(&mut s, a);
                let before = s.status & 0x3f;
                fp::cmp(&mut s, 0, fp::src_kind::ST, 1, 0, false);
                let c = s.status & 0x4500;
                let want = match c {
                    0x0000 => Some(Ordering::Greater),
                    0x0100 => Some(Ordering::Less),
                    0x4000 => Some(Ordering::Equal),
                    _ => None,
                };
                assert_eq!(got, want, "{a:#x} cmp {b:#x}");
                assert_eq!(x.flags(), (s.status & 0x3f) | before, "{a:#x} cmp {b:#x} flags");
            }
            // fistp of a and of a * 2^20.
            for scale in [0x3f80_0000u32, 0x4980_0000] {
                let x = X87::new(control);
                let v = x.mul(x.load32(a), x.load32(scale));
                let got = x.fist32(v);
                let mut s = fp::X87Abi {
                    control,
                    tag: 0xffff,
                    ..Default::default()
                };
                fp::ld_f32(&mut s, scale);
                fp::ld_f32(&mut s, a);
                fp::arith(&mut s, fp::arith_op::MUL, 0, fp::src_kind::ST, 1);
                let (_, store) = fp::st_i32(&s, 0);
                fp::store_commit(&mut s, store.status, true);
                assert_eq!(got, store.value, "fistp {a:#x} * {scale:#x}");
                assert_eq!(x.flags(), s.status & 0x3f, "fistp {a:#x} * {scale:#x} flags");
            }
        }
    }
}

#[test]
fn fast_path_values_stay_on_the_host() {
    let x = X87::new(0x027f);
    let v = x.mul(x.load32(1.5f32.to_bits()), x.load32(3.0f32.to_bits()));
    assert!(!v.is_wide());
    assert_eq!(x.store32(v), 4.5f32.to_bits());
    assert_eq!(x.flags(), 0);
    let third = x.div(x.load32(1.0f32.to_bits()), x.load32(3.0f32.to_bits()));
    assert!(!third.is_wide());
    assert_eq!(x.flags(), 0x20, "1/3 is inexact");
    // A NaN leaves the host and raises IE in the compare.
    let nan = x.load32(0x7fc0_0000);
    assert!(nan.is_wide());
    assert_eq!(x.compare(nan, third, false), None);
    assert_eq!(x.flags() & 1, 1);
}

/// The CRT's `acos` on the model, by hand: `fpatan(fsqrt((1 + x) * (1 - x)), x)` on the
/// `x87` crate's steps, one `fadd`, `fsub`, `fmul` and `fsqrt` at a time under the word.
fn acos_model(control: u16, a: u32) -> (u32, u16) {
    let mut s = fp::X87Abi {
        control,
        tag: 0xffff,
        ..Default::default()
    };
    fp::ld_f32(&mut s, a);
    fp::ld_const(&mut s, 0);
    fp::arith(&mut s, fp::arith_op::ADD, 0, fp::src_kind::ST, 1);
    fp::ld_const(&mut s, 0);
    fp::arith(&mut s, fp::arith_op::SUB, 0, fp::src_kind::ST, 2);
    fp::arith(
        &mut s,
        fp::arith_op::MUL | fp::ARITH_POP,
        1,
        fp::src_kind::ST,
        0,
    );
    fp::unary(&mut s, fp::unary_op::SQRT);
    fp::xch(&mut s, 1);
    fp::unary(&mut s, fp::unary_op::PATAN);
    let (_, store) = fp::st_f32(&s, 0);
    fp::store_commit(&mut s, store.status, true);
    (store.value, s.status & 0x3f)
}

#[test]
fn acos_under_the_games_word_matches_the_model_steps() {
    let mut seed = 0x1234_5678_9abc_def1u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for control in [0x007f, 0x027f, 0x037f] {
        for i in 0..4000u32 {
            // Every f32 in (-1, 1) by a random mantissa, plus the ends' neighbours.
            let r = next();
            let v = if i % 8 == 0 {
                [
                    0.0f32,
                    -0.0,
                    0.5,
                    -0.5,
                    1e-30,
                    -1e-30,
                    0.999_999_94,
                    -0.999_999_94,
                ][(r >> 20) as usize % 8]
            } else {
                ((r >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0) as f32
            };
            let a = v.to_bits();
            let x = X87::new(control);
            let got = x.store32(x.acos(x.load32(a)));
            let (want, _) = acos_model(control, a);
            assert_eq!(got, want, "acos({v}) under {control:#x}");
        }
    }
}

#[test]
fn acos_edges_are_the_crts() {
    let x = X87::new(0x027f);
    let at = |v: f32| x.store32(x.acos(x.load32(v.to_bits())));
    assert_eq!(at(1.0), 0.0f32.to_bits());
    assert_eq!(at(-1.0), std::f32::consts::PI.to_bits());
    assert_eq!(at(0.0), std::f32::consts::FRAC_PI_2.to_bits());
    // Out of the domain, and the infinities: the indefinite.
    for v in [1.5f32, -2.0, 1.000_000_1, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(at(v), 0xffc0_0000, "acos({v})");
    }
    // A quiet NaN stays a NaN.
    assert!(f32::from_bits(at(f32::from_bits(0x7fc0_1234))).is_nan());
    // Another control word is forced to nearest with every exception masked: the same bits.
    let y = X87::new(0x0e7f);
    let r = y.store32(y.acos(y.load32(0.25f32.to_bits())));
    let z = X87::new(0x027f);
    assert_eq!(r, z.store32(z.acos(z.load32(0.25f32.to_bits()))));
}
