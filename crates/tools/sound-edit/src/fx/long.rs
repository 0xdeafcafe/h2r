//! Two time-angle editors. Each step adds one overlapped window, so they can
//! be prepared by the same budgeted work loop as pitch and reverse.
use std::f64::consts::TAU;

use crate::fft::{Fft, hann};

use super::stretched;

enum Mode {
    Paul {
        fft: Fft,
        real: [Vec<f64>; 2],
        imag: [Vec<f64>; 2],
        ratio: f64,
        random: u64,
    },
    Slide {
        start_speed: f64,
        end_speed: f64,
        start_pitch: f64,
        end_pitch: f64,
        search: usize,
        previous: Option<(f64, f64)>,
    },
}

pub(super) struct Stretch {
    input: Vec<f32>,
    output: Vec<f32>,
    window: Vec<f64>,
    centre: usize,
    mode: Mode,
}

fn sample(input: &[[f32; 2]], at: f64) -> [f64; 2] {
    if input.is_empty() {
        return [0.0; 2];
    }
    // Mirror beyond a source edge so the first and last half windows
    // synthesise the same energy as a window in the middle.
    let last = (input.len() - 1) as f64;
    let at = if last == 0.0 {
        0.0
    } else {
        let q = at.rem_euclid(last * 2.0);
        q.min(last * 2.0 - q)
    };
    let a = input[at as usize];
    let b = input[(at as usize + 1).min(input.len() - 1)];
    std::array::from_fn(|s| f64::from(a[s]) + f64::from(b[s] - a[s]) * at.fract())
}

impl Stretch {
    fn new(input: Vec<f32>, frames: u64, size: usize, mode: Mode) -> Result<Self, String> {
        let samples = usize::try_from(frames)
            .ok()
            .and_then(|n| n.checked_mul(2))
            .ok_or("The stretched sound is too long")?;
        let mut output = Vec::new();
        output
            .try_reserve_exact(samples)
            .map_err(|_| "The stretched sound is too long")?;
        output.resize(samples, 0.0);
        Ok(Self {
            input,
            output,
            window: hann(size),
            centre: 0,
            mode,
        })
    }

    pub fn paul(
        input: Vec<f32>,
        ratio: f64,
        window_ms: f64,
        seed: u64,
        rate: u32,
    ) -> Result<Self, String> {
        let size = ((window_ms * f64::from(rate) / 1000.0).ceil() as usize)
            .clamp(128, 131_072)
            .next_power_of_two();
        let frames = stretched((input.len() / 2) as u64, ratio.recip());
        let pair = || std::array::from_fn(|_| vec![0.0; size]);
        Self::new(
            input,
            frames,
            size,
            Mode::Paul {
                fft: Fft::new(size),
                real: pair(),
                imag: pair(),
                ratio,
                random: seed,
            },
        )
    }

    pub fn slide(
        input: Vec<f32>,
        speeds: [f64; 2],
        pitches: [f64; 2],
        rate: u32,
    ) -> Result<Self, String> {
        let [start_speed, end_speed] = speeds;
        let [start_pitch, end_pitch] = pitches;
        let size = (rate as usize / 25).max(32).next_power_of_two();
        let frames = stretched((input.len() / 2) as u64, (start_speed + end_speed) * 0.5);
        Self::new(
            input,
            frames,
            size,
            Mode::Slide {
                start_speed,
                end_speed,
                start_pitch,
                end_pitch,
                search: (rate as usize / 160).max(1),
                previous: None,
            },
        )
    }

    pub fn step(&mut self) -> bool {
        let input = self.input.as_chunks::<2>().0;
        let output = self.output.as_chunks_mut::<2>().0;
        if output.is_empty() {
            return true;
        }
        let size = self.window.len();
        let hop = size / 2;
        let centre = self.centre;
        let first = hop.saturating_sub(centre);
        let last = size.min(output.len().saturating_add(hop).saturating_sub(centre));
        let out_at = |i| centre + i - hop;
        match &mut self.mode {
            Mode::Paul {
                fft,
                real,
                imag,
                ratio,
                random,
            } => {
                let centre = centre as f64 / *ratio;
                for (i, &weight) in self.window.iter().enumerate() {
                    let frame = sample(input, centre + i as f64 - hop as f64);
                    for side in 0..2 {
                        real[side][i] = frame[side] * weight.sqrt();
                        imag[side][i] = 0.0;
                    }
                }
                for side in 0..2 {
                    fft.forward(&mut real[side], &mut imag[side]);
                }
                for bin in 1..hop {
                    // Apply the same phase rotation to both sides, preserving
                    // phase differences and keeping mono input mono.
                    *random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
                    let phase = (*random >> 32) as f64 * (TAU / 4_294_967_296.0);
                    let (sin, cos) = phase.sin_cos();
                    for side in 0..2 {
                        let re = real[side][bin];
                        let im = imag[side][bin];
                        let (x, y) = (re * cos - im * sin, re * sin + im * cos);
                        (real[side][bin], imag[side][bin]) = (x, y);
                        (real[side][size - bin], imag[side][size - bin]) = (x, -y);
                    }
                }
                for side in 0..2 {
                    fft.inverse(&mut real[side], &mut imag[side]);
                }
                for i in first..last {
                    let weight = self.window[i].sqrt();
                    let out = &mut output[out_at(i)];
                    for side in 0..2 {
                        out[side] += (real[side][i] * weight) as f32;
                    }
                }
            }
            Mode::Slide {
                start_speed,
                end_speed,
                start_pitch,
                end_pitch,
                search,
                previous,
            } => {
                let time = (centre as f64 / output.len() as f64).min(1.0);
                let wanted =
                    centre as f64 * (*start_speed + (*end_speed - *start_speed) * time * 0.5);
                let pitch =
                    2.0_f64.powf((*start_pitch + (*end_pitch - *start_pitch) * time) / 12.0);
                let mut grain = wanted;
                // Find the closest in-phase overlap to the nominal source
                // position. This keeps voiced and tonal material from
                // cancelling on every grain as the time scale changes.
                if let Some((was, was_pitch)) = *previous {
                    let mut best = f64::NEG_INFINITY;
                    let step = (*search / 42).max(1);
                    for delta in (-(*search as isize)..=*search as isize).step_by(step) {
                        let candidate = wanted + delta as f64;
                        let mut dot = 0.0;
                        let mut x2 = 1e-12;
                        let mut y2 = 1e-12;
                        for t in (0..hop).step_by((hop / 48).max(1)) {
                            let a = sample(input, was + t as f64 * was_pitch);
                            let b = sample(input, candidate + (t as f64 - hop as f64) * pitch);
                            for side in 0..2 {
                                dot += a[side] * b[side];
                                x2 += a[side] * a[side];
                                y2 += b[side] * b[side];
                            }
                        }
                        let score = dot / (x2 * y2).sqrt()
                            - delta.unsigned_abs() as f64 * 0.015 / *search as f64;
                        if score > best {
                            best = score;
                            grain = candidate;
                        }
                    }
                }
                for i in first..last {
                    let frame = sample(input, grain + (i as f64 - hop as f64) * pitch);
                    let weight = self.window[i];
                    for (dst, src) in output[out_at(i)].iter_mut().zip(frame) {
                        *dst += (src * weight) as f32;
                    }
                }
                *previous = Some((grain, pitch));
            }
        }
        self.centre += hop;
        self.centre.saturating_sub(hop) >= output.len()
    }

    pub fn finish(self) -> Vec<f32> {
        self.output
    }
}
