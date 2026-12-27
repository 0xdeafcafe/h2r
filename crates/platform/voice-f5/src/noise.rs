//! Seeded float32 noise for the full F5 flow state, compatible with MLX.
//! The reference uses an explicit MLXRandom key, with no key splitting.

/// Generate the whole `[1, frames, mel_channels]` tensor in one call.
/// MLX pairs counters across the two halves, so changing the length
/// changes the samples even at the beginning of the buffer.
pub fn normal(seed: u64, n: usize) -> Vec<f32> {
    let mut out = vec![0.0; n];
    let (front, back) = out.split_at_mut(n.div_ceil(2));
    let stride = front.len();
    for (i, slot) in front.iter_mut().enumerate() {
        // An odd-length array has an unpaired counter padded with zero.
        let other = if i < back.len() { stride + i } else { 0 };
        let (a, b) = threefry(seed, i as u32, other as u32);
        *slot = gaussian(a);
        if let Some(second) = back.get_mut(i) {
            *second = gaussian(b);
        }
    }
    out
}

// Threefry2x32-20. MLX stores the high half of the seed first.
// See ml-explore/mlx: mlx/random.cpp and backend/metal/kernels/random.metal.
fn threefry(seed: u64, mut x: u32, mut y: u32) -> (u32, u32) {
    const ROTATIONS: [u32; 8] = [13, 15, 26, 6, 17, 29, 16, 24];
    let high = (seed >> 32) as u32;
    let low = seed as u32;
    let keys = [high, low, 0x1bd1_1bda ^ high ^ low];
    for round in 0..=20 {
        if round % 4 == 0 {
            let k = round / 4;
            x = x.wrapping_add(keys[k % 3]);
            y = y.wrapping_add(keys[(k + 1) % 3]).wrapping_add(k as u32);
        }
        if round != 20 {
            x = x.wrapping_add(y);
            y = y.rotate_left(ROTATIONS[round % 8]) ^ x;
        }
    }
    (x, y)
}

// MLX's uniform transform is performed in float32. The range from
// nextafter(-1, 0) to 1 rounds to 2. Clamp *before* scaling so even
// the largest u32, which rounds to 2^32, produces a finite quantile.
fn gaussian(bits: u32) -> f32 {
    let bound = 1.0_f32.next_down();
    let u = (bits as f32 / u32::MAX as f32).min(bound);
    let a = 2.0 * u - bound;
    std::f32::consts::SQRT_2 * inverse_erf(a)
}

// Polynomial coefficients for the single-precision inverse error function
// used by MLX's Metal backend (mlx/backend/metal/kernels/erf.h). Keep
// Horner's fused rounding. Device log implementations can differ by ulps.
#[allow(clippy::excessive_precision)]
fn inverse_erf(x: f32) -> f32 {
    const CENTRAL: [f32; 10] = [
        5.43877832e-9,
        1.43285448e-7,
        1.22774793e-6,
        1.12963626e-7,
        -5.61530760e-5,
        -1.47697632e-4,
        2.31468678e-3,
        1.15392581e-2,
        -2.32015476e-1,
        8.86226892e-1,
    ];
    const TAIL: [f32; 9] = [
        3.03697567e-10,
        2.93243101e-8,
        1.22150334e-6,
        2.84108955e-5,
        3.93552968e-4,
        3.02698812e-3,
        4.83185798e-3,
        -2.64646143e-1,
        8.40016484e-1,
    ];
    let t = libm::logf(x.mul_add(-x, 1.0));
    let coeffs: &[f32] = if t < -6.125 { &TAIL } else { &CENTRAL };
    x * coeffs.iter().fold(0.0_f32, |p, &c| p.mul_add(t, c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_and_odd_padding() {
        // MLX tests/random_tests.cpp, uint32 random bits for shape [3, 1].
        assert_eq!(threefry(0, 0, 2), (4146024105, 2718843009));
        assert_eq!(threefry(1, 0, 0).0, 507451445);
        assert_eq!(
            normal(0, 3),
            [4146024105, 1351547692, 2718843009].map(gaussian)
        );
        assert!(normal(0, 0).is_empty());
        assert_eq!(normal(0, 1), [gaussian(1797259609)]);
        assert_ne!(normal(1 << 32, 4), normal(0, 4));
    }

    #[test]
    fn finite_extremes() {
        for word in [0, u32::MAX] {
            assert!((gaussian(word).abs() - 5.419983).abs() < 3e-6);
        }
    }

    #[test]
    fn matches_seed_zero_mlx_f5_noise() {
        // MLX C++ random::normal({1,frames,100}, float32, 0.f, 1.f, random::key(0)).
        for (frames, expected) in [
            (722, [-0.58076525, 0.7705207, 1.2098346, 0.5531664]),
            (723, [-0.059754737, -0.57942116, -1.1869694, -0.6304596]),
        ] {
            let noise = normal(0, frames * 100);
            let mid = noise.len() / 2;
            for (index, want) in [0, mid - 1, mid, noise.len() - 1].into_iter().zip(expected) {
                assert!(
                    (noise[index] - want).abs() < 1e-6,
                    "frames {frames} at {index}"
                );
            }
        }
    }
}
