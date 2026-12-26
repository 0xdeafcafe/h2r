//! A power-of-two Fourier transform and the window it is fed through.
use std::f64::consts::TAU;

/// The transform of one size, its twiddles worked out once.
#[derive(Debug, Clone)]
pub(crate) struct Fft {
    cos: Vec<f64>,
    sin: Vec<f64>,
    size: usize,
}

impl Fft {
    /// `size` is a power of two, 2 or more.
    pub fn new(size: usize) -> Self {
        assert!(size.is_power_of_two() && size >= 2, "{size}");
        let angle = |i: usize| TAU * i as f64 / size as f64;
        Fft {
            cos: (0..size / 2).map(|i| angle(i).cos()).collect(),
            sin: (0..size / 2).map(|i| angle(i).sin()).collect(),
            size,
        }
    }

    /// In place, unscaled.
    pub fn forward(&self, re: &mut [f64], im: &mut [f64]) {
        let n = self.size;
        let shift = usize::BITS - n.trailing_zeros();
        for i in 0..n {
            let j = i.reverse_bits() >> shift;
            if j > i {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut half = 1;
        while half < n {
            let stride = n / (2 * half);
            for start in (0..n).step_by(2 * half) {
                for k in 0..half {
                    let (c, s) = (self.cos[k * stride], self.sin[k * stride]);
                    let (a, b) = (start + k, start + k + half);
                    let (tr, ti) = (re[b] * c + im[b] * s, im[b] * c - re[b] * s);
                    (re[b], im[b]) = (re[a] - tr, im[a] - ti);
                    re[a] += tr;
                    im[a] += ti;
                }
            }
            half *= 2;
        }
    }

    /// The inverse of [`Fft::forward`], scaled so the two make no change.
    pub fn inverse(&self, re: &mut [f64], im: &mut [f64]) {
        // Real and imaginary swapped, the forward transform is the inverse.
        self.forward(im, re);
        let k = 1.0 / self.size as f64;
        re.iter_mut().chain(im.iter_mut()).for_each(|v| *v *= k);
    }
}

/// A Hann window of `size` that repeats: copies half a window apart add to 1.
pub(crate) fn hann(size: usize) -> Vec<f64> {
    (0..size)
        .map(|i| 0.5 - 0.5 * (TAU * i as f64 / size as f64).cos())
        .collect()
}

/// The power of both sides in each bin, from the transform of left as the
/// real part and right as the imaginary one.
pub(crate) fn powers(re: &[f64], im: &[f64], power: &mut [f64]) {
    let n = re.len();
    for (k, p) in power.iter_mut().enumerate() {
        let m = (n - k) % n;
        *p = 0.5 * (re[k] * re[k] + im[k] * im[k] + re[m] * re[m] + im[m] * im[m]);
    }
}

/// The power of the louder side in each bin, from the same transform. Real
/// signals mirror their bins, which is what tells the two sides apart.
pub(crate) fn louder(re: &[f64], im: &[f64], power: &mut [f64]) {
    let n = re.len();
    for (k, p) in power.iter_mut().enumerate() {
        let m = (n - k) % n;
        let left = (re[k] + re[m]).powi(2) + (im[k] - im[m]).powi(2);
        let right = (re[k] - re[m]).powi(2) + (im[k] + im[m]).powi(2);
        *p = 0.25 * left.max(right);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_is_one_bin_and_comes_back() {
        let n = 64;
        let fft = Fft::new(n);
        let tone: Vec<f64> = (0..n)
            .map(|i| (TAU * 5.0 * i as f64 / n as f64).cos())
            .collect();
        let (mut re, mut im) = (tone.clone(), vec![0.0; n]);
        fft.forward(&mut re, &mut im);
        for k in 0..n {
            let want = if k == 5 || k == n - 5 {
                n as f64 / 2.0
            } else {
                0.0
            };
            assert!((re[k] - want).abs() < 1e-9 && im[k].abs() < 1e-9, "bin {k}");
        }
        fft.inverse(&mut re, &mut im);
        assert!(re.iter().zip(&tone).all(|(a, b)| (a - b).abs() < 1e-12));
    }

    #[test]
    fn the_forward_transform_turns_the_usual_way() {
        // exp(+i 2 pi 3 n / 16) is bin 3, not bin 13.
        let fft = Fft::new(16);
        let angle = |i: usize| TAU * 3.0 * i as f64 / 16.0;
        let mut re: Vec<f64> = (0..16).map(|i| angle(i).cos()).collect();
        let mut im: Vec<f64> = (0..16).map(|i| angle(i).sin()).collect();
        fft.forward(&mut re, &mut im);
        assert!((re[3] - 16.0).abs() < 1e-9 && re[13].abs() < 1e-9);
    }

    #[test]
    fn the_louder_side_is_told_from_the_other() {
        let n = 64;
        let fft = Fft::new(n);
        let wave = |bin: f64, amp: f64| -> Vec<f64> {
            (0..n)
                .map(|i| amp * (TAU * bin * i as f64 / n as f64).sin())
                .collect()
        };
        let (mut re, mut im) = (wave(5.0, 1.0), wave(9.0, 0.5));
        im.iter_mut()
            .zip(wave(5.0, 0.25))
            .for_each(|(v, w)| *v += w);
        fft.forward(&mut re, &mut im);
        let mut power = vec![0.0; n / 2 + 1];
        louder(&re, &im, &mut power);
        // A sine of amplitude a is a n / 2 in its bin: 32 and 16.
        for (bin, want) in [(5, 32.0f64), (9, 16.0), (7, 0.0)] {
            let got = power[bin].sqrt();
            assert!((got - want).abs() < 1e-9, "bin {bin}: {got}, not {want}");
        }
    }

    #[test]
    fn windows_half_apart_add_to_one() {
        let w = hann(32);
        assert!((0..16).all(|i| (w[i] + w[i + 16] - 1.0).abs() < 1e-12));
    }
}
