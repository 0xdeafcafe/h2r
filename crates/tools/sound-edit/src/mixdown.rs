//! A project as the game's files: one sound, or the three parts of a
//! looping one, at a rate and in a form the game's sounds have.
use std::f64::consts::FRAC_PI_2;

use audio::resample::resample_sinc;

use crate::Wave;
use crate::mix::Mixer;
use crate::pool::{BUS, Pool};
use crate::project::Project;

/// The rates a `snd!` names. The package build keeps a sound at one of them
/// as it is (`workspace::import::target_rate`).
pub const GAME_RATES: [u32; 3] = [22_050, 32_000, 44_100];

/// What to make.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Output {
    /// One of [`GAME_RATES`].
    pub rate: u32,
    /// 1 or 2.
    pub channels: u16,
    /// Trade the grit of rounding to 16 bits for a hiss below it. A mix
    /// that is in 16-bit steps already is left as it is.
    pub dither: bool,
}

impl Default for Output {
    fn default() -> Self {
        Output {
            rate: 44_100,
            channels: 2,
            dither: true,
        }
    }
}

impl Output {
    fn check(&self) -> Result<(), String> {
        if !GAME_RATES.contains(&self.rate) {
            return Err(format!(
                "{} Hz: the game's sounds are at 22,050, 32,000 or 44,100 Hz",
                self.rate
            ));
        }
        if !(1..=BUS as u16).contains(&self.channels) {
            return Err(format!("{} channels: mono or stereo", self.channels));
        }
        Ok(())
    }

    /// Interleaved left and right at `rate` Hz, brought to this rate and
    /// number of channels.
    fn conform(&self, mix: Vec<f32>, rate: u32) -> Vec<f32> {
        let mix = if self.channels == 1 {
            mix.as_chunks::<BUS>()
                .0
                .iter()
                .map(|[l, r]| 0.5 * (l + r))
                .collect()
        } else {
            mix
        };
        resample_sinc(&mix, usize::from(self.channels), rate, self.rate)
    }

    /// 16-bit samples, and how many were too loud for them.
    fn round(&self, samples: &[f32]) -> (Wave, usize) {
        let steps = |s: f32| f64::from(s) * 32768.0;
        let exact = samples.iter().all(|&s| steps(s).fract() == 0.0);
        let mut noise = Noise(0x9E37_79B9);
        let mut over = 0;
        let pcm = samples
            .iter()
            .map(|&s| {
                let v = steps(s);
                if !(-32768.5..32767.5).contains(&v) {
                    over += 1;
                }
                let v = if self.dither && !exact {
                    v + noise.draw() - noise.draw()
                } else {
                    v
                };
                v.round().clamp(-32768.0, 32767.0) as i16
            })
            .collect();
        let wave = Wave {
            channels: self.channels,
            rate: self.rate,
            pcm,
        };
        (wave, over)
    }
}

/// The dither's own noise, the same every time.
struct Noise(u32);

impl Noise {
    /// From 0 up to 1.
    fn draw(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        f64::from(self.0) / (f64::from(u32::MAX) + 1.0)
    }
}

/// A finished mix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mixdown {
    pub wave: Wave,
    /// Samples that were louder than 16 bits hold and were cut to fit: turn
    /// the mix down, or put a limiter on it.
    pub clipped: usize,
}

/// The mix of a fresh `mixer` from its start up to `to`, silence where it
/// has ended.
fn play(mut mixer: Mixer, to: impl FnOnce(&Mixer) -> u64) -> Vec<f32> {
    let mut mix = vec![0.0; to(&mixer) as usize * BUS];
    mixer.render(&mut mix);
    mix
}

/// All of `project`, tails and all, or the part of it from `range.0` up to
/// `range.1`.
pub fn mixdown(
    project: &Project,
    pool: &Pool,
    range: Option<(u64, u64)>,
    output: &Output,
) -> Result<Mixdown, String> {
    output.check()?;
    mixed(Mixer::new(project, pool)?, range, output)
}

/// [`mixdown`] of the project `mixer` plays, which goes on as it was. What
/// it has worked out already is not worked out again.
pub fn mixdown_of(mixer: &Mixer, range: Option<(u64, u64)>, output: &Output) -> Result<Mixdown, String> {
    output.check()?;
    let mut fresh = mixer.clone();
    fresh.work(|| true)?;
    fresh.seek(0)?;
    mixed(fresh, range, output)
}

fn mixed(mixer: Mixer, range: Option<(u64, u64)>, output: &Output) -> Result<Mixdown, String> {
    let rate = mixer.project().rate;
    // Played from the start whatever the range, so a part of a mix is the
    // same as that part of the whole.
    let mut mix = play(mixer, |m| range.map_or(m.frames(), |(_, to)| to));
    if let Some((from, _)) = range {
        mix.drain(..(from as usize * BUS).min(mix.len()));
    }
    let samples = output.conform(mix, rate);
    if samples.is_empty() {
        return Err("there is nothing to mix down".into());
    }
    let (wave, clipped) = output.round(&samples);
    Ok(Mixdown { wave, clipped })
}

/// `wave` as the game's own Xbox ADPCM, whole blocks.
pub fn adpcm(wave: &Wave) -> Result<Vec<u8>, String> {
    audio::adpcm::encode(&wave.pcm, usize::from(wave.channels)).map_err(|e| e.to_string())
}

/// A looping sound's files: a start played once, a body that repeats, and
/// an end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoopParts {
    pub start: Option<Wave>,
    pub body: Wave,
    pub end: Option<Wave>,
    /// As [`Mixdown::clipped`], over all three.
    pub clipped: usize,
}

/// `project` cut at its loop points. `seam_ms` of crossfade hides the jump
/// back: the end of the body turns into the sound before the loop, or, for a
/// loop from the very start, the start of the body out of the sound after
/// it. The body is brought to the nearest whole number of ADPCM blocks, and
/// the start filled out to one with silence in front, so the codec puts no
/// gap at a join.
pub fn loop_parts(
    project: &Project,
    pool: &Pool,
    output: &Output,
    seam_ms: f64,
) -> Result<LoopParts, String> {
    output.check()?;
    let points = project
        .loop_points
        .ok_or("the project has no loop points")?;
    if !(0.0..=10_000.0).contains(&seam_ms) {
        return Err(format!("seam_ms: {seam_ms} is not from 0 to 10000"));
    }
    let mix = play(Mixer::new(project, pool)?, |m| m.frames().max(points.to));
    let ch = usize::from(output.channels);
    let mut all = output.conform(mix, project.rate);

    let block = audio::adpcm::SAMPLES_PER_BLOCK;
    let place =
        |at: u64| (at as f64 * f64::from(output.rate) / f64::from(project.rate)).round() as usize;
    let from = place(points.from);
    let blocks = (place(points.to) - from + block / 2) / block;
    let to = from + blocks.max(1) * block;
    if all.len() < to * ch {
        all.resize(to * ch, 0.0);
    }
    let frames = all.len() / ch;

    // From the sound at `out` to the one at `into`, over `n` frames.
    let cross = |out: usize, into: usize, n: usize| -> Vec<f32> {
        let blend = |i: usize| {
            let t = (i / ch) as f64 + 0.5;
            let t = t / n as f64 * FRAC_PI_2;
            (f64::from(all[out * ch + i]) * t.cos() + f64::from(all[into * ch + i]) * t.sin())
                as f32
        };
        (0..n * ch).map(blend).collect()
    };
    let seam = (seam_ms * f64::from(output.rate) / 1000.0).round() as usize;
    let mut body = all[from * ch..to * ch].to_vec();
    let mut end = all[to * ch..].to_vec();
    if from > 0 {
        let n = seam.min(from).min(to - from);
        let at = body.len() - n * ch;
        body[at..].copy_from_slice(&cross(to - n, from - n, n));
        // The body ends where the loop starts, so the end is led into from
        // there.
        let n = n.min(frames - to);
        end[..n * ch].copy_from_slice(&cross(from, to, n));
    } else {
        let n = seam.min(to).min(frames - to);
        body[..n * ch].copy_from_slice(&cross(to, 0, n));
    }

    let mut start = vec![0.0; (from.next_multiple_of(block) - from) * ch];
    start.extend_from_slice(&all[..from * ch]);
    let mut clipped = 0;
    let mut part = |samples: &[f32]| {
        let (wave, over) = output.round(samples);
        clipped += over;
        (!samples.is_empty()).then_some(wave)
    };
    let (start, body, end) = (part(&start), part(&body), part(&end));
    Ok(LoopParts {
        start,
        body: body.ok_or("the loop is empty")?,
        end,
        clipped,
    })
}

#[cfg(test)]
#[path = "mixdown_tests.rs"]
mod tests;
