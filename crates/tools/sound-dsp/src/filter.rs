use std::f64::consts::TAU;

use crate::coefficient;

/// A DC blocker. Its initial value follows the first frame so steady input
/// becomes silence immediately.
#[derive(Clone)]
pub struct DcRemoval {
    k: f64,
    low: Option<[f64; 2]>,
}

impl DcRemoval {
    pub fn new(rate: u32) -> Self {
        Self {
            k: 1.0 - (-TAU * 8.0 / f64::from(rate)).exp(),
            low: None,
        }
    }

    pub fn tick(&mut self, frame: [f32; 2]) -> [f32; 2] {
        let frame = frame.map(f64::from);
        let low = self.low.get_or_insert(frame);
        std::array::from_fn(|side| {
            low[side] += self.k * (frame[side] - low[side]);
            (frame[side] - low[side]) as f32
        })
    }
}

#[derive(Clone)]
pub(crate) struct Section {
    b: [f64; 3],
    a: [f64; 2],
    state: [[f64; 2]; 2],
}

impl Section {
    fn new(hz: f64, q: f64, rate: u32, band_pass: bool) -> Self {
        let angle = TAU * hz / f64::from(rate);
        let cos = angle.cos();
        let alpha = angle.sin() / (2.0 * q);
        let norm = (1.0 + alpha).recip();
        let b = if band_pass {
            [alpha, 0.0, -alpha]
        } else {
            [1.0, -2.0 * cos, 1.0]
        };
        Self {
            b: b.map(|x| x * norm),
            a: [-2.0 * cos * norm, (1.0 - alpha) * norm],
            state: [[0.0; 2]; 2],
        }
    }

    pub(crate) fn low_pass(hz: f64, rate: u32) -> Self {
        let rate = f64::from(rate);
        let angle = TAU * hz.min(rate * 0.45) / rate;
        let (sin, cos) = angle.sin_cos();
        let alpha = sin * std::f64::consts::FRAC_1_SQRT_2;
        let norm = (1.0 + alpha).recip();
        let b = (1.0 - cos) * 0.5 * norm;
        Self {
            b: [b, 2.0 * b, b],
            a: [-2.0 * cos * norm, (1.0 - alpha) * norm],
            state: [[0.0; 2]; 2],
        }
    }

    pub(crate) fn tick(&mut self, input: [f64; 2]) -> [f64; 2] {
        std::array::from_fn(|side| {
            let x = input[side];
            let z = &mut self.state[side];
            let y = self.b[0] * x + z[0];
            z[0] = self.b[1] * x - self.a[0] * y + z[1];
            z[1] = self.b[2] * x - self.a[1] * y;
            y
        })
    }
}

/// Narrow notches at the mains frequency and its harmonics.
#[derive(Clone)]
pub struct HumRemoval(Vec<Section>);

impl HumRemoval {
    pub fn new(hz: u32, harmonics: u32, rate: u32) -> Self {
        Self(
            (1..=harmonics)
                .map(|n| f64::from(hz) * f64::from(n))
                .take_while(|hz| *hz < f64::from(rate) * 0.48)
                .map(|hz| Section::new(hz, (hz / 7.0).clamp(7.0, 60.0), rate, false))
                .collect(),
        )
    }

    pub fn tick(&mut self, frame: [f32; 2]) -> [f32; 2] {
        self.0
            .iter_mut()
            .fold(frame.map(f64::from), |x, notch| notch.tick(x))
            .map(|x| x as f32)
    }
}

#[derive(Clone)]
struct Band {
    voice: Section,
    carrier: Section,
    level: [f64; 2],
}

/// A channel vocoder with a built-in band-limited saw carrier. Each channel's
/// voice envelope shapes the corresponding carrier bands.
#[derive(Clone)]
pub struct Vocoder {
    bands: Vec<Band>,
    partials: usize,
    phase: f64,
    step: f64,
    attack: f64,
    release: f64,
    mix: f64,
    wave: Vec<f64>,
}

impl Vocoder {
    pub fn new(carrier_hz: f64, mix: f64, rate: u32) -> Self {
        let nyquist = f64::from(rate) * 0.48;
        let bands = (0..18)
            .map(|n| 100.0 * 2.0_f64.powf(f64::from(n) * 0.4))
            .take_while(|hz| *hz < nyquist)
            .map(|hz| Band {
                voice: Section::new(hz, 3.2, rate, true),
                carrier: Section::new(hz, 3.2, rate, true),
                level: [0.0; 2],
            })
            .collect();
        let partials = ((nyquist / carrier_hz) as usize).min(64);
        const TABLE: usize = 2048;
        let wave = (0..TABLE)
            .map(|i| {
                let radians = TAU * i as f64 / TABLE as f64;
                (1..=partials)
                    .map(|n| (radians * n as f64).sin() / n as f64)
                    .sum()
            })
            .collect();
        Self {
            bands,
            partials,
            phase: 0.0,
            step: carrier_hz / f64::from(rate),
            attack: coefficient(4.0, rate),
            release: coefficient(45.0, rate),
            mix,
            wave,
        }
    }

    pub fn tick(&mut self, frame: [f32; 2]) -> [f32; 2] {
        if self.mix == 0.0 || self.partials == 0 {
            return frame;
        }
        let at = self.phase * self.wave.len() as f64;
        let i = at as usize;
        let a = self.wave[i];
        let b = self.wave[(i + 1) % self.wave.len()];
        let carrier = [a + (b - a) * at.fract(); 2];
        self.phase = (self.phase + self.step).fract();
        let mut wet = [0.0; 2];
        for band in &mut self.bands {
            let voice = band.voice.tick(frame.map(f64::from));
            let carrier = band.carrier.tick(carrier);
            for side in 0..2 {
                let target = voice[side].abs();
                let value = &mut band.level[side];
                let k = if target > *value {
                    self.attack
                } else {
                    self.release
                };
                *value = target + k * (*value - target);
                wet[side] += carrier[side] * *value;
            }
        }
        std::array::from_fn(|s| {
            (f64::from(frame[s]) * (1.0 - self.mix) + wet[s] * self.mix * 2.5) as f32
        })
    }
}
