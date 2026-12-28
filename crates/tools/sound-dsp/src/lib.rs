//! Stateful processors for interleaved stereo frames.
mod analyse;
mod dynamics;
mod filter;
pub mod generate;
mod modulation;

pub use analyse::{NoiseProfile, noise_profile};
pub use dynamics::{Declick, Deesser, Gate};
pub use filter::{DcRemoval, HumRemoval, Vocoder};
pub use modulation::{Delay, Motion, Sweep, SweepKind, Tremolo};

fn coefficient(ms: f64, rate: u32) -> f64 {
    if ms == 0.0 {
        0.0
    } else {
        (-1000.0 / (ms * f64::from(rate))).exp()
    }
}

pub fn width([left, right]: [f32; 2], amount: f64) -> [f32; 2] {
    if amount == 1.0 {
        return [left, right];
    }
    let (left, right) = (f64::from(left), f64::from(right));
    let mid = (left + right) * 0.5;
    let side = (left - right) * (0.5 * amount);
    [(mid + side) as f32, (mid - side) as f32]
}
