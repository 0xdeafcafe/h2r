//! The cubic between two keys, with its first control point at nought.

/// The cubic through 0, `c[0]`, `c[1]` and `c[2]`, `s` of the way along.
pub fn cubic(c: [f64; 3], s: f64) -> f64 {
    let r = 1.0 - s;
    3.0 * r * r * s * c[0] + 3.0 * r * s * s * c[1] + s * s * s * c[2]
}

/// How fast [`cubic`] changes with `s`.
pub fn cubic_slope(c: [f64; 3], s: f64) -> f64 {
    let r = 1.0 - s;
    3.0 * (r * r * c[0] + 2.0 * r * s * (c[1] - c[0]) + s * s * (c[2] - c[1]))
}

/// The `s` where the time cubic (0, `x1`, `x2`, 1) reaches `x`. Both
/// handles lie in `0..=1`, so time never runs backwards and there is one
/// answer. Newton's method, kept inside a bracket that halves when a step
/// would leave it.
pub fn solve(x1: f64, x2: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let c = [x1, x2, 1.0];
    let (mut low, mut high, mut s) = (0.0, 1.0, x);
    for _ in 0..64 {
        let miss = cubic(c, s) - x;
        if miss == 0.0 {
            break;
        }
        if miss > 0.0 {
            high = s
        } else {
            low = s
        }
        let step = s - miss / cubic_slope(c, s);
        // A flat spot gives an infinity or a NaN, which fails this test.
        let next = if step > low && step < high {
            step
        } else {
            (low + high) / 2.0
        };
        let moved = (next - s).abs();
        s = next;
        if moved <= 1e-15 {
            break;
        }
    }
    s
}

/// Where between the ends [`cubic`] turns round, at most twice.
pub fn turns(c: [f64; 3]) -> [Option<f64>; 2] {
    let a = 3.0 * (c[0] - c[1]) + c[2];
    let b = 2.0 * (c[1] - 2.0 * c[0]);
    let k = c[0];
    let inside = |s: f64| (s > 0.0 && s < 1.0).then_some(s);
    let root = b * b - 4.0 * a * k;
    if root < 0.0 {
        return [None, None];
    }
    // The form that doesn't subtract two near-equal numbers. A zero
    // divisor gives an infinity or a NaN, which `inside` drops.
    let q = -0.5 * (b + if b < 0.0 { -root.sqrt() } else { root.sqrt() });
    [inside(q / a), inside(k / q)]
}
