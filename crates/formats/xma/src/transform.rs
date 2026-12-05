//! The inverse transform and overlap: a DCT-IV through an N/2-point complex
//! FFT, the half inverse MDCT built on it, and the sine-window TDAC overlap.

use std::f64::consts::PI;

#[derive(Clone, Copy, Default, Debug)]
struct Complex {
    re: f64,
    im: f64,
}

impl Complex {
    fn mul(self, o: Complex) -> Complex {
        Complex { re: self.re * o.re - self.im * o.im, im: self.re * o.im + self.im * o.re }
    }
    fn expi(theta: f64) -> Complex {
        Complex { re: theta.cos(), im: theta.sin() }
    }
}

/// DCT-IV of a fixed power-of-two size `n`:
/// `X[k] = sum x[i] cos(pi/n (i + 1/2)(k + 1/2))`.
pub(crate) struct DctIv {
    n: usize,
    pre: Vec<Complex>,
    post: Vec<Complex>,
    fft_twiddle: Vec<Complex>,
    bitrev: Vec<usize>,
    work: Vec<Complex>,
}

impl DctIv {
    pub fn new(n: usize) -> Self {
        assert!(n.is_power_of_two() && n >= 4);
        let m = n / 2;
        let nf = n as f64;
        let pre = (0..m).map(|i| Complex::expi(-PI * i as f64 / nf)).collect();
        let post = (0..m).map(|k| Complex::expi(-PI * (k as f64 + 0.25) / nf)).collect();
        let fft_twiddle =
            (0..m / 2).map(|k| Complex::expi(-2.0 * PI * k as f64 / m as f64)).collect();
        let bits = m.trailing_zeros();
        let bitrev = (0..m)
            .map(|i| if bits == 0 { 0 } else { i.reverse_bits() >> (usize::BITS - bits) })
            .collect();
        Self { n, pre, post, fft_twiddle, bitrev, work: vec![Complex::default(); m] }
    }

    pub fn len(&self) -> usize {
        self.n
    }

    /// `out = DCT-IV(input)`, both of length `n`.
    pub fn run(&mut self, input: &[f32], out: &mut [f32]) {
        let n = self.n;
        let m = n / 2;
        // Fold even samples and reversed odd samples into one complex
        // sequence, rotate, transform, rotate back.
        for i in 0..m {
            let z = Complex { re: f64::from(input[2 * i]), im: f64::from(input[n - 1 - 2 * i]) };
            self.work[self.bitrev[i]] = z.mul(self.pre[i]);
        }
        self.fft_in_place();
        for k in 0..m {
            let y = self.work[k].mul(self.post[k]);
            out[2 * k] = y.re as f32;
            out[n - 1 - 2 * k] = -y.im as f32;
        }
    }

    /// Radix-2 decimation-in-time FFT over bit-reversed `work`.
    fn fft_in_place(&mut self) {
        let m = self.work.len();
        let mut size = 2;
        while size <= m {
            let half = size / 2;
            let stride = m / size;
            for start in (0..m).step_by(size) {
                for j in 0..half {
                    let t = self.work[start + j + half].mul(self.fft_twiddle[j * stride]);
                    let u = self.work[start + j];
                    self.work[start + j] = Complex { re: u.re + t.re, im: u.im + t.im };
                    self.work[start + j + half] = Complex { re: u.re - t.re, im: u.im - t.im };
                }
            }
            size *= 2;
        }
    }
}

/// The middle half of the inverse MDCT of `n` coefficients: `n` output
/// samples, which hold the aliased overlap regions on both sides of the
/// block: samples `[n/2, 3n/2)` of
/// `y[i] = scale * sum X[k] cos(pi/n (i + 1/2 + n/2)(k + 1/2))`. With
/// `u = DCT-IV(X)`, sample `j` is `-scale * u[n - 1 - j]`.
pub(crate) struct HalfImdct {
    dct: DctIv,
    scale: f32,
    tmp: Vec<f32>,
}

impl HalfImdct {
    pub fn new(n: usize, scale: f32) -> Self {
        Self { dct: DctIv::new(n), scale, tmp: vec![0.0; n] }
    }

    pub fn run(&mut self, coeffs: &[f32], out: &mut [f32]) {
        let n = self.dct.len();
        self.dct.run(&coeffs[..n], &mut self.tmp);
        for j in 0..n {
            out[j] = -self.scale * self.tmp[n - 1 - j];
        }
    }
}

/// Rising quarter-sine window of length `n`: `sin((i + 1/2) pi / 2n)`.
pub(crate) fn sine_window(n: usize) -> Vec<f32> {
    (0..n).map(|i| ((i as f64 + 0.5) * PI / (2.0 * n as f64)).sin() as f32).collect()
}

/// Time-domain alias cancellation over `region` (length `window.len()`):
/// the first half holds the previous block's tail, the second half the new
/// block's head. Each mirrored pair `(a, c)` at `(k, len - 1 - k)` becomes
/// `(a w[len-1-k] - c w[k], a w[k] + c w[len-1-k])`.
pub(crate) fn overlap(region: &mut [f32], window: &[f32]) {
    let len = window.len();
    debug_assert_eq!(region.len(), len);
    for k in 0..len / 2 {
        let a = region[k];
        let c = region[len - 1 - k];
        let wk = window[k];
        let wm = window[len - 1 - k];
        region[k] = a * wm - c * wk;
        region[len - 1 - k] = a * wk + c * wm;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn naive_dct_iv(x: &[f32]) -> Vec<f64> {
        let n = x.len();
        (0..n)
            .map(|k| {
                (0..n)
                    .map(|i| {
                        f64::from(x[i])
                            * (PI / n as f64 * (i as f64 + 0.5) * (k as f64 + 0.5)).cos()
                    })
                    .sum()
            })
            .collect()
    }

    fn signal(n: usize, seed: u32) -> Vec<f32> {
        let mut s = seed;
        (0..n)
            .map(|_| {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (s >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
            })
            .collect()
    }

    #[test]
    fn dct_iv_matches_the_definition() {
        for n in [8, 128, 256, 512] {
            let x = signal(n, n as u32);
            let mut got = vec![0.0; n];
            DctIv::new(n).run(&x, &mut got);
            let want = naive_dct_iv(&x);
            for k in 0..n {
                assert!((f64::from(got[k]) - want[k]).abs() < 1e-3, "n {n} k {k}");
            }
        }
    }

    /// The half IMDCT is the window [n/2, 3n/2) of the full inverse MDCT
    /// `y[i] = sum X[k] cos(pi/n (i + 1/2 + n/2)(k + 1/2))`.
    #[test]
    fn half_imdct_is_the_middle_of_the_full_transform() {
        let n = 128;
        let x = signal(n, 7);
        let mut got = vec![0.0; n];
        HalfImdct::new(n, 1.0).run(&x, &mut got);
        for j in 0..n {
            let i = (j + n / 2) as f64;
            let want: f64 = (0..n)
                .map(|k| {
                    f64::from(x[k])
                        * (PI / n as f64 * (i + 0.5 + n as f64 / 2.0) * (k as f64 + 0.5)).cos()
                })
                .sum();
            assert!((f64::from(got[j]) - want).abs() < 1e-3, "j {j}");
        }
    }

    /// Forward MDCT with a sine window, then half IMDCT and overlap of two
    /// consecutive blocks, gives back the input of the overlapped region.
    #[test]
    fn overlap_reconstructs_the_signal() {
        let n = 64;
        let input = signal(4 * n, 3);
        let win_full: Vec<f64> =
            (0..2 * n).map(|i| ((i as f64 + 0.5) * PI / (2.0 * n as f64)).sin()).collect();
        let mdct = |block: &[f32]| -> Vec<f32> {
            (0..n)
                .map(|k| {
                    (0..2 * n)
                        .map(|i| {
                            f64::from(block[i])
                                * win_full[i]
                                * (PI / n as f64
                                    * (i as f64 + 0.5 + n as f64 / 2.0)
                                    * (k as f64 + 0.5))
                                    .cos()
                        })
                        .sum::<f64>() as f32
                })
                .collect()
        };
        // Blocks hop by n; block b covers input[b n .. b n + 2n].
        let mut imdct = HalfImdct::new(n, 2.0 / n as f32);
        let mut out = vec![0.0f32; 5 * n];
        for b in 0..3 {
            let coeffs = mdct(&input[b * n..b * n + 2 * n]);
            let mut half = vec![0.0; n];
            imdct.run(&coeffs, &mut half);
            // The half output of block b starts n/2 into the block.
            out[b * n + n / 2..b * n + n / 2 + n].copy_from_slice(&half);
            if b > 0 {
                let window = sine_window(n);
                overlap(&mut out[b * n..b * n + n], &window);
            }
        }
        // Samples covered by two blocks: input[n .. 3n].
        for i in n..3 * n {
            assert!((out[i] - input[i]).abs() < 1e-4, "i {i}: {} vs {}", out[i], input[i]);
        }
    }
}
