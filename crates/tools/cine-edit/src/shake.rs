//! A shake that is the same every time: smooth noise made from the time.

/// From -1 to 1, for one whole step of one axis.
fn step(seed: u32, axis: u32, n: i64) -> f64 {
    // SplitMix64's mixer, over the three numbers.
    let mut x = (n as u64)
        .wrapping_add(u64::from(seed) << 32 | u64::from(axis))
        .wrapping_mul(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 31;
    // The top 53 bits are a whole number an `f64` holds.
    (x >> 11) as f64 / (1_u64 << 52) as f64 - 1.0
}

/// How far one axis is off at `x` steps, from -1 to 1. It passes smoothly
/// through a random value at each whole step.
pub fn noise(seed: u32, axis: u32, x: f64) -> f64 {
    let whole = x.floor();
    let u = x - whole;
    let n = whole as i64;
    let (a, b) = (step(seed, axis, n), step(seed, axis, n.wrapping_add(1)));
    a + (b - a) * u * u * (3.0 - 2.0 * u)
}
