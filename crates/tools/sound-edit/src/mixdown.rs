//! A project as the game's files: one sound, or the three parts of a
//! looping one, at a rate and in a form the game's sounds have.
use std::f64::consts::FRAC_PI_2;

use audio::resample::resample_sinc;

use crate::Wave;
use crate::mix::Mixer;
use crate::pool::{BUS, Pool};
use crate::project::{Loop, Mark, Project};

/// The rates a `snd!` names. The package build keeps a sound at one of them
/// as it is (`workspace::import::target_rate`).
pub const GAME_RATES: [u32; 3] = [22_050, 32_000, 44_100];

/// Frames in a block of the game's codec, which a part of a looping sound is
/// whole ones of.
pub const BLOCK: usize = audio::adpcm::SAMPLES_PER_BLOCK;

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
pub fn mixdown_of(
    mixer: &Mixer,
    range: Option<(u64, u64)>,
    output: &Output,
) -> Result<Mixdown, String> {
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

/// Renders consecutive takes from the labels at one of the game's rates.
pub fn label_mixdowns_of(
    mixer: &Mixer,
    ids: &[u64],
    output: &Output,
) -> Result<Vec<(Mark, Mixdown)>, String> {
    output.check()?;
    label_waves_of(mixer, ids, output)
}

/// Renders labels to WAV at 8,000 to 192,000 Hz. Processes the timeline
/// once so stateful effects sound the same in each take as in a full mix.
/// Keeps only the samples inside the labels.
pub fn label_waves_of(
    mixer: &Mixer,
    ids: &[u64],
    output: &Output,
) -> Result<Vec<(Mark, Mixdown)>, String> {
    if !(8000..=192_000).contains(&output.rate) || !(1..=BUS as u16).contains(&output.channels) {
        return Err("Choose a WAV rate from 8,000 to 192,000 Hz and mono or stereo".into());
    }
    let rate = mixer.project().rate;
    let labels = mixer.project().label_spans(ids)?;
    let mut order: Vec<_> = (0..labels.len()).collect();
    order.sort_by_key(|&index| labels[index].1.start);
    let mut samples = vec![Vec::new(); labels.len()];
    let mut fresh = mixer.clone();
    fresh.work(|| true)?;
    fresh.seek(0)?;
    let mut buf = [0.0; 4096 * BUS];
    let mut next = 0;
    let mut active = Vec::new();
    let end = labels.iter().map(|(_, span)| span.end).max().unwrap_or(0);
    let mut frame = 0;
    while frame < end {
        let to = end.min(frame + 4096);
        fresh.render(&mut buf[..(to - frame) as usize * BUS]);
        active.retain(|&index: &usize| labels[index].1.end > frame);
        while let Some(&index) = order.get(next).filter(|&&index| labels[index].1.start < to) {
            active.push(index);
            next += 1;
        }
        for &index in &active {
            let span = &labels[index].1;
            let from = (span.start.max(frame) - frame) as usize * BUS;
            let to = (span.end.min(to) - frame) as usize * BUS;
            samples[index].extend_from_slice(&buf[from..to]);
        }
        frame = to;
    }
    labels.into_iter().zip(samples).map(|((mark, _), pcm)| {
        let samples = output.conform(pcm, rate);
        if samples.is_empty() {
            return Err(format!("Label {:?} is shorter than one output frame", mark.text));
        }
        let (wave, clipped) = output.round(&samples);
        Ok((mark, Mixdown { wave, clipped }))
    }).collect()
}

/// `wave` as the game's own Xbox ADPCM, whole blocks.
pub fn adpcm(wave: &Wave) -> Result<Vec<u8>, String> {
    audio::adpcm::encode(&wave.pcm, usize::from(wave.channels)).map_err(|e| e.to_string())
}

/// The longest a seam may be, ms.
const LONGEST_SEAM: f64 = 10_000.0;

pub(crate) fn check_seam(ms: f64) -> Result<(), String> {
    if (0.0..=LONGEST_SEAM).contains(&ms) {
        Ok(())
    } else {
        Err(format!("seam_ms: {ms} is not from 0 to {LONGEST_SEAM}"))
    }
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

/// How a loop's end meets its start.
#[derive(Debug, Clone, PartialEq)]
pub struct Join {
    /// The last of the body and then the first of it, both sides added up:
    /// it joins in the middle. 1 is as loud as a file can be.
    pub samples: Vec<f32>,
    /// The step from the last sample to the first, on the side it is larger.
    pub jump: f32,
    /// The largest step from one sample to the next, either side of it.
    pub usual: f32,
}

impl Join {
    /// Whether the jump back is heard as a click: it stands out from the
    /// sound around it, and is no smaller than a click that can be heard.
    pub fn clicks(&self) -> bool {
        /// About -46 dB.
        const QUIET: f32 = 0.005;
        self.jump > QUIET && self.jump > 1.5 * self.usual
    }
}

impl LoopParts {
    /// The join, with `ms` of the body on each side of it.
    pub fn join(&self, ms: f64) -> Join {
        let ch = usize::from(self.body.channels);
        let frames = self.body.frames();
        let n = ((ms * f64::from(self.body.rate) / 1000.0) as usize)
            .clamp(1, frames.max(1))
            .min(frames);
        let at = |frame: usize, side: usize| f32::from(self.body.pcm[frame * ch + side]) / 32768.0;
        let step = |a: usize, b: usize| {
            (0..ch)
                .map(|side| (at(a, side) - at(b, side)).abs())
                .fold(0.0f32, f32::max)
        };
        let places = || (frames - n..frames).chain(0..n);
        let samples = places()
            .map(|f| (0..ch).map(|side| at(f, side)).sum::<f32>() / ch as f32)
            .collect();
        let inside = (frames - n + 1..frames).chain(1..n);
        Join {
            samples,
            jump: if frames == 0 {
                0.0
            } else {
                step(frames - 1, 0)
            },
            usual: inside.map(|f| step(f - 1, f)).fold(0.0, f32::max),
        }
    }
}

/// `project` cut at its loop points, with a seam of `seam_ms`:
/// [`LoopMix::cut`] of all of it, worked out at once.
pub fn loop_parts(
    project: &Project,
    pool: &Pool,
    output: &Output,
    seam_ms: f64,
) -> Result<LoopParts, String> {
    let points = project
        .loop_points
        .ok_or("the project has no loop points")?;
    let mix = play(Mixer::new(project, pool)?, Mixer::frames);
    LoopMix::new(mix, project.rate, output)?.cut(points, seam_ms)
}

/// All of a mix, to be cut into the parts of a looping sound again and again
/// as its loop is moved.
#[derive(Debug, Clone)]
pub struct LoopMix {
    samples: Vec<f32>,
    /// The project's, which its times are in.
    rate: u32,
    output: Output,
}

impl LoopMix {
    /// Of `mix`, interleaved left and right from the start of a project at
    /// `rate`.
    pub fn new(mix: Vec<f32>, rate: u32, output: &Output) -> Result<Self, String> {
        output.check()?;
        Ok(LoopMix {
            samples: output.conform(mix, rate),
            rate,
            output: *output,
        })
    }

    /// Cut at `points`. `seam_ms` of crossfade hides the jump back: the end
    /// of the body turns into the sound before the loop, or, for a loop from
    /// the very start, the start of the body out of the sound after it. The
    /// body is brought to the nearest whole number of ADPCM blocks, and the
    /// start filled out to one with silence in front, so the codec puts no
    /// gap at a join.
    pub fn cut(&self, points: Loop, seam_ms: f64) -> Result<LoopParts, String> {
        check_seam(seam_ms)?;
        let output = &self.output;
        let ch = usize::from(output.channels);
        let block = BLOCK;
        let place =
            |at: u64| (at as f64 * f64::from(output.rate) / f64::from(self.rate)).round() as usize;
        let from = place(points.from);
        let blocks = (place(points.to).saturating_sub(from) + block / 2) / block;
        let to = from + blocks.max(1) * block;
        // Silence where the mix has ended.
        let all = |i: usize| self.samples.get(i).copied().unwrap_or(0.0);
        let frames = (self.samples.len() / ch).max(to);

        // From the sound at `out` to the one at `into`, over `n` frames.
        let cross = |out: usize, into: usize, n: usize| -> Vec<f32> {
            let blend = |i: usize| {
                let t = (i / ch) as f64 + 0.5;
                let t = t / n as f64 * FRAC_PI_2;
                (f64::from(all(out * ch + i)) * t.cos() + f64::from(all(into * ch + i)) * t.sin())
                    as f32
            };
            (0..n * ch).map(blend).collect()
        };
        let seam = (seam_ms * f64::from(output.rate) / 1000.0).round() as usize;
        let mut body: Vec<f32> = (from * ch..to * ch).map(all).collect();
        let mut end: Vec<f32> = (to * ch..frames * ch).map(all).collect();
        if from > 0 {
            let n = seam.min(from).min(to - from);
            let at = body.len() - n * ch;
            body[at..].copy_from_slice(&cross(to - n, from - n, n));
            // The body ends where the loop starts, so the end is led into
            // from there.
            let n = n.min(frames - to);
            end[..n * ch].copy_from_slice(&cross(from, to, n));
        } else {
            let n = seam.min(to).min(frames - to);
            body[..n * ch].copy_from_slice(&cross(to, 0, n));
        }

        let mut start = vec![0.0; (from.next_multiple_of(block) - from) * ch];
        start.extend((0..from * ch).map(all));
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
}

#[cfg(test)]
#[path = "mixdown_tests.rs"]
mod tests;
