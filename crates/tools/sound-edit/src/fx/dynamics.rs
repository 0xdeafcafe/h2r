//! Compressor, limiter and drive. Both sides are turned down together, so
//! the picture between them stays put.
use std::collections::VecDeque;

use super::run::Processor;
use crate::envelope::gain_of;

/// What is left after one frame of something that dies away in `ms`.
fn left(ms: f64, rate: u32) -> f64 {
    if ms <= 0.0 {
        0.0
    } else {
        (-1000.0 / (ms * f64::from(rate))).exp()
    }
}

fn peak(frame: &[f32; 2]) -> f64 {
    f64::from(frame[0].abs().max(frame[1].abs()))
}

fn scale(frame: &mut [f32; 2], k: f64) {
    for s in frame {
        *s = (f64::from(*s) * k) as f32;
    }
}

#[derive(Clone)]
pub(crate) struct Compressor {
    threshold: f64,
    /// dB out for each dB over, less one.
    slope: f64,
    knee: f64,
    makeup: f64,
    attack: f64,
    release: f64,
    /// How far down it is (dB, 0 or under).
    down: f64,
}

impl Compressor {
    pub fn new(
        threshold: f64,
        ratio: f64,
        attack_ms: f64,
        release_ms: f64,
        knee: f64,
        makeup: f64,
        rate: u32,
    ) -> Self {
        Compressor {
            threshold,
            slope: 1.0 / ratio - 1.0,
            knee,
            makeup,
            attack: left(attack_ms, rate),
            release: left(release_ms, rate),
            down: 0.0,
        }
    }
}

impl Processor for Compressor {
    fn process(&mut self, buf: &mut [f32]) {
        for frame in buf.as_chunks_mut::<2>().0 {
            let over = 20.0 * peak(frame).max(1e-6).log10() - self.threshold;
            let want = if 2.0 * over <= -self.knee {
                0.0
            } else if 2.0 * over < self.knee {
                self.slope * (over + self.knee / 2.0).powi(2) / (2.0 * self.knee)
            } else {
                self.slope * over
            };
            let k = if want < self.down {
                self.attack
            } else {
                self.release
            };
            self.down = want + (self.down - want) * k;
            scale(frame, 10f64.powf((self.down + self.makeup) / 20.0));
        }
    }
}

/// How far ahead the limiter looks (ms), and so how gently it turns down.
const LOOK_MS: f64 = 5.0;

/// Holds the sound back a moment, so it is down by the time a peak comes.
#[derive(Clone)]
pub(crate) struct Limiter {
    ceiling: f64,
    release: f64,
    /// Frames it sees at once.
    look: usize,
    /// The frames held back, and the gain wanted at each of the last
    /// `look`: the mean of those is the gain of the oldest frame.
    held: Vec<[f32; 2]>,
    gains: Vec<f64>,
    sum: f64,
    at: usize,
    /// The least gain of the last `look` frames is at the front.
    least: VecDeque<(u64, f64)>,
    now: u64,
    gain: f64,
}

impl Limiter {
    pub fn new(ceiling_dbfs: f64, release_ms: f64, rate: u32) -> Self {
        let look = ((LOOK_MS * f64::from(rate) / 1000.0).round() as usize).max(1);
        Limiter {
            ceiling: gain_of(ceiling_dbfs),
            release: left(release_ms, rate),
            look,
            held: vec![[0.0; 2]; look],
            gains: vec![1.0; look],
            sum: look as f64,
            at: 0,
            least: VecDeque::new(),
            now: 0,
            gain: 1.0,
        }
    }
}

impl Processor for Limiter {
    fn process(&mut self, buf: &mut [f32]) {
        for frame in buf.as_chunks_mut::<2>().0 {
            let p = peak(frame);
            let want = if p > self.ceiling {
                self.ceiling / p
            } else {
                1.0
            };
            while self.least.back().is_some_and(|&(_, g)| g >= want) {
                self.least.pop_back();
            }
            self.least.push_back((self.now, want));
            while self
                .least
                .front()
                .is_some_and(|&(t, _)| t + self.look as u64 <= self.now)
            {
                self.least.pop_front();
            }
            let least = self.least.front().map_or(1.0, |&(_, g)| g);
            self.gain = least.min(1.0 - (1.0 - self.gain) * self.release);

            self.held[self.at] = *frame;
            self.sum += self.gain - self.gains[self.at];
            self.gains[self.at] = self.gain;
            self.at += 1;
            if self.at == self.look {
                self.at = 0;
                // The running sum starts afresh: its rounding does not grow.
                self.sum = self.gains.iter().sum();
            }
            self.now += 1;

            // The oldest frame held is the one that goes over next.
            *frame = self.held[self.at];
            scale(frame, self.sum / self.look as f64);
            let top = self.ceiling as f32;
            *frame = frame.map(|s| s.clamp(-top, top));
        }
    }

    fn latency(&self) -> usize {
        self.look - 1
    }
}

/// A soft overload that keeps full scale at full scale.
#[derive(Clone)]
pub(crate) struct Drive {
    k: f64,
    mix: f64,
}

impl Drive {
    pub fn new(db: f64, mix: f64) -> Self {
        Drive {
            k: gain_of(db),
            mix,
        }
    }
}

impl Processor for Drive {
    fn process(&mut self, buf: &mut [f32]) {
        let top = self.k.tanh();
        for s in buf {
            let x = f64::from(*s);
            let y = (self.k * x).tanh() / top;
            *s = (x + self.mix * (y - x)) as f32;
        }
    }
}
