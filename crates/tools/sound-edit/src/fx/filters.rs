//! Gain, equaliser, high pass and low pass: second-order sections after the
//! usual bilinear designs (R. Bristow-Johnson's cookbook), passes as
//! Butterworth cascades.
use std::f64::consts::{PI, TAU};

use super::run::Processor;
use super::{Band, BandShape};

#[derive(Clone)]
pub(crate) struct Gain(pub f64);

impl Processor for Gain {
    fn process(&mut self, buf: &mut [f32]) {
        for s in buf {
            *s = (f64::from(*s) * self.0) as f32;
        }
    }
}

#[derive(Clone)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    /// Each side's state.
    z: [[f64; 2]; 2],
}

impl Biquad {
    fn new(b: [f64; 3], a0: f64, a: [f64; 2]) -> Self {
        Biquad {
            b: b.map(|v| v / a0),
            a: a.map(|v| v / a0),
            z: [[0.0; 2]; 2],
        }
    }

    fn tick(&mut self, side: usize, x: f64) -> f64 {
        let z = &mut self.z[side];
        let y = self.b[0] * x + z[0];
        z[0] = flush(self.b[1] * x - self.a[0] * y + z[1]);
        z[1] = flush(self.b[2] * x - self.a[1] * y);
        y
    }

    fn response_db(&self, hz: f64, rate: u32) -> f64 {
        let w = TAU * hz / f64::from(rate);
        let (s1, c1) = w.sin_cos();
        let (s2, c2) = (2.0 * w).sin_cos();
        let power = |[b0, b1, b2]: [f64; 3]| {
            (b0 + b1 * c1 + b2 * c2).powi(2) + (b1 * s1 + b2 * s2).powi(2)
        };
        10.0 * (power(self.b) / power([1.0, self.a[0], self.a[1]])).max(1.0e-24).log10()
    }
}

/// A dying filter stops, rather than running on tiny numbers.
fn flush(v: f64) -> f64 {
    if v.abs() < 1e-24 { 0.0 } else { v }
}

/// Sections one after another.
#[derive(Clone)]
pub(crate) struct Biquads(Vec<Biquad>);

/// The angle of `hz`, kept under half the rate, and `sin / 2q` of it.
fn angle(hz: f64, q: f64, rate: u32) -> (f64, f64) {
    let rate = f64::from(rate);
    let w = TAU * hz.min(rate * 0.49) / rate;
    (w.cos(), w.sin() / (2.0 * q))
}

/// The widths that make `slope / 12` sections one Butterworth filter.
fn widths(slope: u32) -> impl Iterator<Item = f64> {
    let poles = slope / 6;
    (0..poles / 2).map(move |k| 0.5 / (PI * f64::from(2 * k + 1) / f64::from(2 * poles)).cos())
}

impl Biquads {
    pub fn eq(bands: &[Band], rate: u32) -> Self {
        Biquads(bands.iter().map(|b| band(b, rate)).collect())
    }

    pub fn high_pass(hz: f64, slope: u32, rate: u32) -> Self {
        let section = |q| {
            let (c, alpha) = angle(hz, q, rate);
            let k = (1.0 + c) / 2.0;
            Biquad::new([k, -2.0 * k, k], 1.0 + alpha, [-2.0 * c, 1.0 - alpha])
        };
        Biquads(widths(slope).map(section).collect())
    }

    pub fn low_pass(hz: f64, slope: u32, rate: u32) -> Self {
        let section = |q| {
            let (c, alpha) = angle(hz, q, rate);
            let k = (1.0 - c) / 2.0;
            Biquad::new([k, 2.0 * k, k], 1.0 + alpha, [-2.0 * c, 1.0 - alpha])
        };
        Biquads(widths(slope).map(section).collect())
    }
}

fn band(band: &Band, rate: u32) -> Biquad {
    let (c, alpha) = angle(band.hz, band.q, rate);
    let a = 10f64.powf(band.gain_db / 40.0);
    let s = 2.0 * a.sqrt() * alpha;
    let (up, down) = (a + 1.0, a - 1.0);
    match band.shape {
        BandShape::Peak => Biquad::new(
            [1.0 + alpha * a, -2.0 * c, 1.0 - alpha * a],
            1.0 + alpha / a,
            [-2.0 * c, 1.0 - alpha / a],
        ),
        BandShape::LowShelf => Biquad::new(
            [
                a * (up - down * c + s),
                2.0 * a * (down - up * c),
                a * (up - down * c - s),
            ],
            up + down * c + s,
            [-2.0 * (down + up * c), up + down * c - s],
        ),
        BandShape::HighShelf => Biquad::new(
            [
                a * (up + down * c + s),
                -2.0 * a * (down + up * c),
                a * (up + down * c - s),
            ],
            up - down * c + s,
            [2.0 * (down - up * c), up - down * c - s],
        ),
    }
}

/// The transfer function of the same bands the live mixer applies.
pub fn eq_response_db(bands: &[Band], rate: u32, frequencies_hz: &[f64]) -> Vec<f64> {
    let sections = Biquads::eq(bands, rate);
    frequencies_hz
        .iter()
        .map(|&hz| sections.0.iter().map(|section| section.response_db(hz, rate)).sum())
        .collect()
}

impl Processor for Biquads {
    fn process(&mut self, buf: &mut [f32]) {
        for frame in buf.as_chunks_mut::<2>().0 {
            for (side, s) in frame.iter_mut().enumerate() {
                let x = f64::from(*s);
                *s = self
                    .0
                    .iter_mut()
                    .fold(x, |x, section| section.tick(side, x)) as f32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_response_uses_the_bell_gain_at_its_centre() {
        let band = Band { shape: BandShape::Peak, hz: 1000.0, gain_db: -9.0, q: 1.0 };
        let [near_dc, centre, above]: [f64; 3] = eq_response_db(&[band], 48_000, &[20.0, 1000.0, 16_000.0]).try_into().unwrap();
        assert!(near_dc.abs() < 0.1);
        assert!((centre + 9.0).abs() < 1.0e-8);
        assert!(above.abs() < 0.1);
    }
}
