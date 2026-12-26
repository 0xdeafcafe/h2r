//! Noise removal: the spectrum of a stretch of noise alone is learned, and
//! wherever the sound's own is no louder than that it is turned down. Ours.
use super::run::Processor;
use crate::fft::{Fft, hann, powers};

/// Spectra are of about this long (s).
const WINDOW_S: f64 = 0.04;
/// Windows over each sample.
const OVERLAP: usize = 4;
/// Bins each side a level is averaged over before it is judged: one bin of
/// noise jumps about too much on its own.
const JUDGED: usize = 2;
/// How long a bin takes to close after a sound (s).
const CLOSE_S: f64 = 0.05;

#[derive(Clone)]
pub(crate) struct Denoise {
    size: usize,
    hop: usize,
    fft: Fft,
    window: Vec<f64>,
    /// The power each bin must pass to be kept.
    keep: Vec<f64>,
    floor: f64,
    smooth: usize,
    close: f64,
    /// Each bin's gain, before they are smoothed.
    open: Vec<f64>,
    /// The last `size` frames in, and the output still being added to.
    input: [Vec<f64>; 2],
    output: [Vec<f64>; 2],
    re: Vec<f64>,
    im: Vec<f64>,
    power: Vec<f64>,
    /// Frames into the hop.
    at: usize,
}

/// The mean of `v` within `by` of each place.
fn spread(v: &[f64], by: usize, i: usize) -> f64 {
    let part = &v[i.saturating_sub(by)..(i + by + 1).min(v.len())];
    part.iter().sum::<f64>() / part.len() as f64
}

impl Denoise {
    fn size(rate: u32) -> usize {
        ((WINDOW_S * f64::from(rate)) as usize)
            .next_power_of_two()
            .max(64)
    }

    /// Whether `frames` of noise are enough to learn from.
    pub fn enough(frames: u64, rate: u32) -> Result<(), String> {
        let size = Self::size(rate);
        if frames < size as u64 {
            return Err(format!(
                "the noise sample is {frames} frames, it takes {size} to learn from"
            ));
        }
        Ok(())
    }

    /// `noise` is interleaved left and right.
    pub fn new(
        noise: &[f32],
        reduce_db: f64,
        sensitivity_db: f64,
        smooth: usize,
        rate: u32,
    ) -> Result<Self, String> {
        let (frames, _) = noise.as_chunks::<2>();
        Self::enough(frames.len() as u64, rate)?;
        let size = Self::size(rate);
        let hop = size / OVERLAP;
        let fft = Fft::new(size);
        // Used on the way in and on the way out, so each is a root.
        let window: Vec<f64> = hann(size).into_iter().map(f64::sqrt).collect();
        let bins = size / 2 + 1;
        let (mut re, mut im) = (vec![0.0; size], vec![0.0; size]);
        let (mut power, mut total) = (vec![0.0; bins], vec![0.0; bins]);
        let count = (frames.len() - size) / hop + 1;
        for part in 0..count {
            for (i, w) in window.iter().enumerate() {
                let [l, r] = frames[part * hop + i];
                re[i] = f64::from(l) * w;
                im[i] = f64::from(r) * w;
            }
            fft.forward(&mut re, &mut im);
            powers(&re, &im, &mut power);
            total.iter_mut().zip(&power).for_each(|(t, p)| *t += p);
        }
        let over = 10f64.powf(sensitivity_db / 10.0) / count as f64;
        Ok(Denoise {
            keep: (0..bins)
                .map(|k| over * spread(&total, JUDGED, k))
                .collect(),
            floor: 10f64.powf(-reduce_db / 20.0),
            smooth,
            close: (-(hop as f64) / (CLOSE_S * f64::from(rate))).exp(),
            open: vec![0.0; bins],
            input: [vec![0.0; size], vec![0.0; size]],
            output: [vec![0.0; size], vec![0.0; size]],
            re,
            im,
            power,
            at: 0,
            size,
            hop,
            fft,
            window,
        })
    }

    /// A hop has come in: the next one can go out.
    fn turn(&mut self) {
        for (i, w) in self.window.iter().enumerate() {
            self.re[i] = self.input[0][i] * w;
            self.im[i] = self.input[1][i] * w;
        }
        self.fft.forward(&mut self.re, &mut self.im);
        powers(&self.re, &self.im, &mut self.power);
        for k in 0..self.open.len() {
            let kept = spread(&self.power, JUDGED, k) > self.keep[k];
            let want = if kept { 1.0 } else { self.floor };
            self.open[k] = want.max(self.open[k] * self.close);
        }
        for k in 0..self.open.len() {
            let gain = spread(&self.open, self.smooth, k);
            let m = (self.size - k) % self.size;
            self.re[k] *= gain;
            self.im[k] *= gain;
            if m != k {
                self.re[m] *= gain;
                self.im[m] *= gain;
            }
        }
        self.fft.inverse(&mut self.re, &mut self.im);
        // The windows' squares add up to half the overlap.
        let scale = 2.0 / OVERLAP as f64;
        for (side, part) in [&self.re, &self.im].into_iter().enumerate() {
            let out = &mut self.output[side];
            out.copy_within(self.hop.., 0);
            out[self.size - self.hop..].fill(0.0);
            for ((o, p), w) in out.iter_mut().zip(part).zip(&self.window) {
                *o += p * w * scale;
            }
            self.input[side].copy_within(self.hop.., 0);
        }
    }
}

impl Processor for Denoise {
    fn process(&mut self, buf: &mut [f32]) {
        for frame in buf.as_chunks_mut::<2>().0 {
            for (side, s) in frame.iter_mut().enumerate() {
                self.input[side][self.size - self.hop + self.at] = f64::from(*s);
                *s = self.output[side][self.at] as f32;
            }
            self.at += 1;
            if self.at == self.hop {
                self.at = 0;
                self.turn();
            }
        }
    }

    fn latency(&self) -> usize {
        self.size
    }
}
