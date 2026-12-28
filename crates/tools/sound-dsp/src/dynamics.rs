use std::f64::consts::TAU;

use crate::coefficient;

/// A single-frame impulse repair. A large deviation is replaced only if the
/// two adjacent frames agree. The output is delayed by one frame.
#[derive(Clone, Default)]
pub struct Declick {
    threshold: f64,
    previous: [f32; 2],
    pending: [f32; 2],
    seen: u8,
}

impl Declick {
    pub fn new(threshold: f64) -> Self {
        Self {
            threshold,
            ..Self::default()
        }
    }

    pub fn tick(&mut self, next: [f32; 2]) -> [f32; 2] {
        let mut out = self.pending;
        if self.seen >= 2 {
            for side in 0..2 {
                let left = f64::from(self.previous[side]);
                let right = f64::from(next[side]);
                let middle = (left + right) * 0.5;
                if (f64::from(out[side]) - middle).abs() > self.threshold
                    && (left - right).abs() < self.threshold * 0.5
                {
                    out[side] = middle as f32;
                }
            }
        }
        self.seen = (self.seen + 1).min(2);
        self.previous = self.pending;
        self.pending = next;
        out
    }
}

/// A stereo-linked gate with hysteresis and smooth gain.
#[derive(Clone)]
pub struct Gate {
    threshold: f64,
    open: bool,
    level: f64,
    gain: f64,
    attack: f64,
    release: f64,
    hold: usize,
    left: usize,
}

impl Gate {
    pub fn new(threshold_db: f64, attack_ms: f64, release_ms: f64, rate: u32) -> Self {
        Self {
            threshold: 10.0_f64.powf(threshold_db / 20.0),
            open: false,
            level: 0.0,
            gain: 0.0,
            attack: coefficient(attack_ms, rate),
            release: coefficient(release_ms, rate),
            hold: rate as usize / 50,
            left: 0,
        }
    }

    pub fn tick(&mut self, frame: [f32; 2]) -> [f32; 2] {
        self.level = (self.level * 0.995).max(f64::from(frame[0].abs().max(frame[1].abs())));
        if self.level >= self.threshold * if self.open { 0.7 } else { 1.0 } {
            self.left = self.hold;
            self.open = true;
        } else {
            self.left = self.left.saturating_sub(1);
            self.open = self.left > 0;
        }
        let target = f64::from(self.open);
        let k = if self.open { self.attack } else { self.release };
        self.gain = target + k * (self.gain - target);
        frame.map(|sample| (self.gain * f64::from(sample)) as f32)
    }
}

/// A split-band de-esser. The low part of the voice is kept intact.
#[derive(Clone)]
pub struct Deesser {
    low: [[f64; 2]; 2],
    crossover: f64,
    threshold: f64,
    floor: f64,
    gain: f64,
    attack: f64,
    release: f64,
}

impl Deesser {
    pub fn new(hz: f64, threshold_db: f64, reduction_db: f64, rate: u32) -> Self {
        Self {
            low: [[0.0; 2]; 2],
            crossover: 1.0 - (-TAU * hz.min(0.45 * f64::from(rate)) / f64::from(rate)).exp(),
            threshold: 10.0_f64.powf(threshold_db / 20.0),
            floor: 10.0_f64.powf(-reduction_db / 20.0),
            gain: 1.0,
            attack: coefficient(1.0, rate),
            release: coefficient(45.0, rate),
        }
    }

    pub fn tick(&mut self, frame: [f32; 2]) -> [f32; 2] {
        let mut highs = [0.0_f64; 2];
        for (side, high) in highs.iter_mut().enumerate() {
            let input = f64::from(frame[side]);
            let [first, second] = &mut self.low[side];
            *first += self.crossover * (input - *first);
            *second += self.crossover * (*first - *second);
            *high = input - *second;
        }
        let level = highs[0].abs().max(highs[1].abs());
        let target = (self.threshold / level.max(self.threshold)).max(self.floor);
        let k = if target < self.gain {
            self.attack
        } else {
            self.release
        };
        self.gain = target + k * (self.gain - target);
        std::array::from_fn(|side| {
            (f64::from(frame[side]) + (self.gain - 1.0) * highs[side]) as f32
        })
    }
}
