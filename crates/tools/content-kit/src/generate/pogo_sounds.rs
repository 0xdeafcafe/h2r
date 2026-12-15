//! Writes the Pogo Stick's sounds (content/pogo/README.md, "Sounds").
//!
//! ```text
//! cargo run -p content-kit --bin content-gen -- pogo-sounds [OUT_DIR] [--check]
//! ```
//!
//! Three clips, synthesised here from nothing but arithmetic: no recording,
//! no sample and nothing from any game goes in. Each is 44.1 kHz mono 16-bit
//! PCM. The output is the same on every run (a fixed seed and no clock), so
//! `--check` can compare OUT_DIR's files with what the generator would write
//! and exit 1 on a difference.
//!
//! - `compress.wav`: the piston going in on a touchdown: a metal clank and
//!   the air being pushed out of the cylinder
//! - `spring.wav`: the piston springing out on a bounce: a low thump, a coil
//!   twang falling in pitch, and a short breath of air
//! - `settle.wav`: the piston easing back out after a landing with no
//!   bounce: a soft hiss and a tick as it seats
//!
//! OUT_DIR defaults to `content/pogo/sounds`. The arithmetic follows the
//! Python this was ported from, operation for operation.

use std::f64::consts::PI;
use std::path::PathBuf;

use anyhow::Result;

use super::paint::{repo_root, sq};

const RATE: usize = 44100;
const RATE_F: f64 = RATE as f64;
/// Each clip's peak, as a share of full scale. `pogo_sound::PEAK` holds the
/// same number, and the game plays each clip at `pogo_sound::level_mb` below
/// it.
const PEAK: f64 = 0.7;

/// A small fixed generator (xorshift32), so the hiss is the same on every
/// machine.
struct Noise {
    state: u32,
}

impl Noise {
    fn new(seed: u32) -> Self {
        Self { state: seed }
    }

    fn next(&mut self) -> f64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = x;
        f64::from(x) / 2_147_483_647.0 - 1.0
    }
}

fn seconds(n: f64) -> usize {
    (n * RATE_F) as usize
}

/// 0 to 1 over `attack`, then an exponential fall with time constant `decay`.
fn envelope(t: f64, attack: f64, decay: f64) -> f64 {
    if t < 0.0 {
        return 0.0;
    }
    let rise = if attack > 0.0 { (t / attack).min(1.0) } else { 1.0 };
    rise * (-(t - attack).max(0.0) / decay).exp()
}

/// A one-pole low-pass (or its complement, a high-pass).
fn one_pole(samples: &[f64], cutoff: f64, high: bool) -> Vec<f64> {
    let a = (-2.0 * PI * cutoff / RATE_F).exp();
    let mut y = 0.0;
    samples
        .iter()
        .map(|&x| {
            y = (1.0 - a) * x + a * y;
            if high { x - y } else { y }
        })
        .collect()
}

fn band(samples: &[f64], low: f64, high: f64) -> Vec<f64> {
    one_pole(&one_pole(samples, low, true), high, false)
}

fn hiss(noise: &mut Noise, length: usize, low: f64, high: f64, attack: f64, decay: f64, start: f64) -> Vec<f64> {
    let raw: Vec<f64> = (0..length).map(|_| noise.next()).collect();
    band(&raw, low, high)
        .iter()
        .enumerate()
        .map(|(i, s)| s * envelope(i as f64 / RATE_F - start, attack, decay))
        .collect()
}

/// Decaying sine partials: (frequency, level, decay) each, struck at `start`.
fn partials(length: usize, tones: &[(f64, f64, f64)], start: f64) -> Vec<f64> {
    let mut out = vec![0.0; length];
    for &(freq, level, decay) in tones {
        for (i, o) in out.iter_mut().enumerate() {
            let t = i as f64 / RATE_F - start;
            if t >= 0.0 {
                *o += level * (2.0 * PI * freq * t).sin() * envelope(t, 0.0005, decay);
            }
        }
    }
    out
}

/// A tone gliding from f0 to f1 over `glide` seconds, with a pitch wobble.
#[allow(clippy::too_many_arguments)]
fn sweep(length: usize, f0: f64, f1: f64, glide: f64, level: f64, decay: f64, wobble: f64, wobble_hz: f64) -> Vec<f64> {
    let mut out = Vec::with_capacity(length);
    let mut phase = 0.0;
    for i in 0..length {
        let t = i as f64 / RATE_F;
        let k = (t / glide).min(1.0);
        let mut f = f0 + (f1 - f0) * (1.0 - sq(1.0 - k));
        f *= 1.0 + wobble * (2.0 * PI * wobble_hz * t).sin() * (-t / 0.12).exp();
        phase += 2.0 * PI * f / RATE_F;
        // A little second harmonic for the coil's ring.
        let s = phase.sin() + 0.35 * (2.0 * phase + 0.6).sin();
        out.push(level * s * envelope(t, 0.002, decay));
    }
    out
}

fn mix(tracks: &[Vec<f64>]) -> Vec<f64> {
    let length = tracks.iter().map(Vec::len).max().unwrap_or(0);
    let mut out = vec![0.0; length];
    for t in tracks {
        for (i, s) in t.iter().enumerate() {
            out[i] += s;
        }
    }
    out
}

fn gain(k: f64, track: Vec<f64>) -> Vec<f64> {
    track.into_iter().map(|s| k * s).collect()
}

/// Fades the last 10 ms to silence and scales the peak to PEAK.
fn finish(mut samples: Vec<f64>) -> Vec<f64> {
    let fade = seconds(0.010);
    let n = samples.len();
    for i in n.saturating_sub(fade)..n {
        samples[i] *= (n - i) as f64 / fade as f64;
    }
    let top = samples.iter().fold(0.0f64, |m, s| m.max(s.abs()));
    let top = if top == 0.0 { 1.0 } else { top };
    samples.into_iter().map(|s| s * PEAK / top).collect()
}

fn compress() -> Vec<f64> {
    let mut noise = Noise::new(0x504F_474F);
    let n = seconds(0.28);
    let clank = partials(n, &[(412.0, 0.9, 0.030), (1130.0, 0.5, 0.022), (2710.0, 0.3, 0.012), (148.0, 0.8, 0.045)], 0.0);
    let air = hiss(&mut noise, n, 900.0, 5200.0, 0.012, 0.070, 0.008);
    let click = hiss(&mut noise, n, 2500.0, 9000.0, 0.0004, 0.004, 0.0);
    finish(mix(&[clank, gain(0.55, air), gain(0.6, click)]))
}

fn spring() -> Vec<f64> {
    let mut noise = Noise::new(0x424F_494E);
    let n = seconds(0.42);
    let thump = sweep(n, 190.0, 70.0, 0.06, 0.9, 0.050, 0.0, 0.0);
    let twang = sweep(n, 520.0, 260.0, 0.22, 0.55, 0.110, 0.06, 31.0);
    let ring = partials(n, &[(1870.0, 0.16, 0.060), (3140.0, 0.09, 0.035)], 0.0);
    let air = hiss(&mut noise, n, 1200.0, 7000.0, 0.004, 0.045, 0.004);
    finish(mix(&[thump, twang, ring, gain(0.45, air)]))
}

fn settle() -> Vec<f64> {
    let mut noise = Noise::new(0x5345_5454);
    let n = seconds(0.36);
    let air = hiss(&mut noise, n, 700.0, 3800.0, 0.060, 0.090, 0.0);
    let tick = partials(n, &[(980.0, 0.35, 0.010), (2300.0, 0.2, 0.006)], 0.24);
    finish(mix(&[gain(0.8, air), tick]))
}

const CLIPS: [(&str, fn() -> Vec<f64>); 3] = [("compress", compress), ("spring", spring), ("settle", settle)];

fn wav(samples: &[f64]) -> Vec<u8> {
    let mut data = Vec::with_capacity(samples.len() * 2);
    for s in samples {
        // Python's round(): halves to even.
        let v = (s.clamp(-1.0, 1.0) * 32767.0).round_ties_even() as i16;
        data.extend_from_slice(&v.to_le_bytes());
    }
    let mut fmt = Vec::new();
    fmt.extend_from_slice(&1u16.to_le_bytes());
    fmt.extend_from_slice(&1u16.to_le_bytes());
    fmt.extend_from_slice(&(RATE as u32).to_le_bytes());
    fmt.extend_from_slice(&(RATE as u32 * 2).to_le_bytes());
    fmt.extend_from_slice(&2u16.to_le_bytes());
    fmt.extend_from_slice(&16u16.to_le_bytes());
    let mut body = Vec::new();
    body.extend_from_slice(b"WAVEfmt ");
    body.extend_from_slice(&(fmt.len() as u32).to_le_bytes());
    body.extend_from_slice(&fmt);
    body.extend_from_slice(b"data");
    body.extend_from_slice(&(data.len() as u32).to_le_bytes());
    body.extend_from_slice(&data);
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

pub fn run(args: &[String]) -> Result<bool> {
    let check = args.iter().any(|a| a == "--check");
    let dir = args
        .iter()
        .find(|a| *a != "--check")
        .map(PathBuf::from)
        .unwrap_or_else(|| repo_root().join("content/pogo/sounds"));
    let mut same = true;
    for (name, make) in CLIPS {
        let path = dir.join(format!("{name}.wav"));
        let bytes = wav(&make());
        if check {
            match std::fs::read(&path) {
                Ok(have) if have == bytes => {}
                Ok(_) => {
                    println!("{}: differs", path.display());
                    same = false;
                }
                Err(e) => {
                    println!("{}: {e}", path.display());
                    same = false;
                }
            }
        } else {
            std::fs::create_dir_all(&dir)?;
            std::fs::write(&path, &bytes)?;
            println!("{}: {} bytes", path.display(), bytes.len());
        }
    }
    if check {
        println!("{}", if same { "same" } else { "different" });
    }
    Ok(same)
}
