//! Band-limited signals for test tones and authored sound effects.
use std::f64::consts::TAU;

#[derive(Clone, Copy)]
pub enum Signal {
    Sine { hz: f64 },
    White { seed: u64 },
    Sweep { start_hz: f64, end_hz: f64 },
}

/// An exact-length mono signal with up to 5 ms fades at the edges.
pub fn samples(
    signal: Signal,
    amplitude: f64,
    frames: usize,
    rate: u32,
) -> impl ExactSizeIterator<Item = f32> {
    let edge = (rate as usize / 200).min(frames / 2);
    let mut random = match signal {
        Signal::White { seed } => seed,
        _ => 0,
    };
    let mut phase: f64 = 0.0;
    (0..frames).map(move |i| {
        let value = match signal {
            Signal::White { .. } => {
                // SplitMix64 produces repeatable noise, including seed 0.
                random = random.wrapping_add(0x9e3779b97f4a7c15);
                let mut bits = (random ^ (random >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
                bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d049bb133111eb);
                ((bits ^ (bits >> 31)) >> 40) as f64 / 8_388_608.0 - 1.0
            }
            _ => {
                let hz = match signal {
                    Signal::Sine { hz } => hz,
                    Signal::Sweep { start_hz, end_hz } => {
                        let fraction = i as f64 / (frames - 1).max(1) as f64;
                        start_hz * (end_hz / start_hz).powf(fraction)
                    }
                    Signal::White { .. } => unreachable!(),
                };
                let out = phase.sin();
                phase = (phase + TAU * hz / f64::from(rate)) % TAU;
                out
            }
        };
        let fade = if edge == 0 {
            1.0
        } else {
            i.min(frames - 1 - i).min(edge) as f64 / edge as f64
        };
        (value * amplitude * fade) as f32
    })
}
