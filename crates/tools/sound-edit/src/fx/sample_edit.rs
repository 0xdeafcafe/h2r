//! Pencil strokes and changes within a spectrogram selection.
use serde::{Deserialize, Serialize};

use super::run::Processor;
use crate::fft::{Fft, hann};

/// Spectrum windows are about a tenth of a second at 44.1 kHz.
const SIZE: usize = 4096;
const HOP: usize = SIZE / 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SampleChannel {
    #[default]
    Both,
    Left,
    Right,
}

/// A point in a pencil stroke, from the start of the clip.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SamplePoint {
    pub frame: u64,
    pub value: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum SampleEdit {
    /// Gain in a rectangle of time and frequency. The time end is exclusive.
    SpectralGain {
        from: u64,
        to: u64,
        low_hz: f64,
        high_hz: f64,
        db: f64,
    },
    /// A pencil stroke. Samples between successive points are interpolated.
    Draw {
        #[serde(default)]
        channel: SampleChannel,
        points: Vec<SamplePoint>,
    },
}

impl SampleEdit {
    pub fn check(&self) -> Result<(), String> {
        match self {
            Self::SpectralGain {
                from,
                to,
                low_hz,
                high_hz,
                db,
            } => {
                if to.saturating_sub(*from) < 3 {
                    return Err("select at least three frames on the spectrogram".into());
                }
                if !low_hz.is_finite() || !high_hz.is_finite() || *low_hz < 0.0 || low_hz >= high_hz
                {
                    return Err("pick a frequency range from zero upwards".into());
                }
                if !(-120.0..=24.0).contains(db) {
                    return Err("spectral gain is from -120 to 24 dB".into());
                }
            }
            Self::Draw { points, .. } => {
                if points.is_empty() || points.len() > 16_384 {
                    return Err("a stroke needs 1 to 16,384 points".into());
                }
                if !points.iter().all(|p| (-1.0..=1.0).contains(&p.value)) {
                    return Err("draw samples between -1 and 1".into());
                }
                if points.windows(2).any(|p| p[0].frame >= p[1].frame) {
                    return Err("stroke points must be in time order".into());
                }
            }
        }
        Ok(())
    }

    /// The last frame changed, not included.
    pub fn end(&self) -> u64 {
        match self {
            Self::SpectralGain { to, .. } => *to,
            Self::Draw { points, .. } => points.last().map_or(0, |p| p.frame.saturating_add(1)),
        }
    }

    fn bins(rate: u32, low: f64, high: f64) -> Result<(usize, usize), String> {
        let step = f64::from(rate) / SIZE as f64;
        if high > f64::from(rate) * 0.5 {
            return Err("the frequency range goes above half the sample rate".into());
        }
        let first = (low / step).ceil() as usize;
        let last = (high / step).floor() as usize;
        if first > last {
            return Err(format!(
                "the frequency range contains no spectrum bin ({step:.1} Hz apart)"
            ));
        }
        Ok((first, last))
    }

    pub fn check_at_rate(&self, rate: u32) -> Result<(), String> {
        self.check()?;
        if let Self::SpectralGain {
            low_hz, high_hz, ..
        } = self
        {
            Self::bins(rate, *low_hz, *high_hz)?;
        }
        Ok(())
    }

    pub(crate) fn processor(&self, rate: u32) -> Result<SampleProcessor, String> {
        self.check_at_rate(rate)?;
        let stage = match self {
            Self::SpectralGain { db, .. } if *db == 0.0 => Stage::Bypass,
            Self::SpectralGain {
                from,
                to,
                low_hz,
                high_hz,
                db,
            } => {
                let bins = Self::bins(rate, *low_hz, *high_hz)?;
                let edge = (u64::from(rate) / 200).min((to - from) / 2).max(1);
                Stage::Band(Box::new(Band::new(
                    *from,
                    *to,
                    bins,
                    10.0f64.powf(db / 20.0) - 1.0,
                    edge,
                )))
            }
            Self::Draw { channel, points } => Stage::Pencil(Pencil {
                channel: *channel,
                points: points.clone(),
                head: 0,
                index: 0,
            }),
        };
        Ok(SampleProcessor(stage))
    }

    /// Crop to `from..to` and rebase on its first frame, as when a clip
    /// is split or cut.
    pub(crate) fn part(&self, from: u64, to: u64) -> Option<Self> {
        match self {
            Self::SpectralGain {
                from: start,
                to: end,
                low_hz,
                high_hz,
                db,
            } => {
                let a = (*start).max(from);
                let b = (*end).min(to);
                (b.saturating_sub(a) >= 3).then(|| Self::SpectralGain {
                    from: a - from,
                    to: b - from,
                    low_hz: *low_hz,
                    high_hz: *high_hz,
                    db: *db,
                })
            }
            Self::Draw { channel, points } => {
                let a = from.max(points.first()?.frame);
                let b = to.saturating_sub(1).min(points.last()?.frame);
                if a > b {
                    return None;
                }
                let index = points.partition_point(|p| p.frame < a).saturating_sub(1);
                let first = stroke_value(points, index, a);
                let mut out = vec![SamplePoint {
                    frame: a - from,
                    value: first,
                }];
                out.extend(
                    points
                        .iter()
                        .filter(|p| a < p.frame && p.frame < b)
                        .map(|p| SamplePoint {
                            frame: p.frame - from,
                            value: p.value,
                        }),
                );
                if a < b {
                    let index = points.partition_point(|p| p.frame < b).saturating_sub(1);
                    out.push(SamplePoint {
                        frame: b - from,
                        value: stroke_value(points, index, b),
                    });
                }
                Some(Self::Draw {
                    channel: *channel,
                    points: out,
                })
            }
        }
    }
}

fn stroke_value(points: &[SamplePoint], index: usize, at: u64) -> f32 {
    let a = points[index];
    let Some(b) = points.get(index + 1) else {
        return a.value;
    };
    let t = (at - a.frame) as f64 / (b.frame - a.frame) as f64;
    (f64::from(a.value) * (1.0 - t) + f64::from(b.value) * t) as f32
}

#[derive(Clone)]
struct Pencil {
    channel: SampleChannel,
    points: Vec<SamplePoint>,
    head: u64,
    index: usize,
}

impl Pencil {
    fn process(&mut self, frames: &mut [[f32; 2]]) {
        for frame in frames {
            if self.points[0].frame <= self.head && self.head <= self.points.last().unwrap().frame {
                while self
                    .points
                    .get(self.index + 1)
                    .is_some_and(|p| p.frame <= self.head)
                {
                    self.index += 1;
                }
                let value = stroke_value(&self.points, self.index, self.head);
                match self.channel {
                    SampleChannel::Both => *frame = [value; 2],
                    SampleChannel::Left => frame[0] = value,
                    SampleChannel::Right => frame[1] = value,
                }
            }
            self.head += 1;
        }
    }
}

#[derive(Clone)]
struct Band {
    from: u64,
    to: u64,
    bins: (usize, usize),
    gain: f64,
    edge: u64,
    fft: Fft,
    window: Vec<f64>,
    input: Vec<[f32; 2]>,
    delta: Vec<[f64; 2]>,
    re: Vec<f64>,
    im: Vec<f64>,
    head: u64,
}

impl Band {
    fn new(from: u64, to: u64, bins: (usize, usize), gain: f64, edge: u64) -> Self {
        Self {
            from,
            to,
            bins,
            gain,
            edge,
            fft: Fft::new(SIZE),
            window: hann(SIZE),
            input: vec![[0.0; 2]; SIZE],
            delta: vec![[0.0; 2]; SIZE],
            re: vec![0.0; SIZE],
            im: vec![0.0; SIZE],
            head: 0,
        }
    }

    fn transform(&mut self, end: u64) {
        let before_zero = (SIZE as u64).saturating_sub(end) as usize;
        let start = end.saturating_sub(SIZE as u64);
        if end <= self.from || start >= self.to {
            return;
        }
        self.re[..before_zero].fill(0.0);
        self.im[..before_zero].fill(0.0);
        for i in before_zero..SIZE {
            let at = start + (i - before_zero) as u64;
            let [l, r] = self.input[at as usize % SIZE];
            self.re[i] = f64::from(l) * self.window[i];
            self.im[i] = f64::from(r) * self.window[i];
        }
        self.fft.forward(&mut self.re, &mut self.im);
        for k in 0..SIZE {
            let bin = k.min(SIZE - k);
            let gain = if (self.bins.0..=self.bins.1).contains(&bin) {
                self.gain
            } else {
                0.0
            };
            self.re[k] *= gain;
            self.im[k] *= gain;
        }
        self.fft.inverse(&mut self.re, &mut self.im);
        for at in start.max(self.from)..end.min(self.to) {
            let i = (at - start) as usize + before_zero;
            // Four Hann windows squared sum to 3/2 at this hop.
            let weight = self.window[i] * (2.0 / 3.0);
            let delta = &mut self.delta[at as usize % SIZE];
            delta[0] += self.re[i] * weight;
            delta[1] += self.im[i] * weight;
        }
    }

    fn process(&mut self, frames: &mut [[f32; 2]]) {
        for frame in frames {
            let slot = self.head as usize % SIZE;
            let mut out = std::mem::replace(&mut self.input[slot], *frame);
            let delta = std::mem::replace(&mut self.delta[slot], [0.0; 2]);
            if let Some(at) = self.head.checked_sub(SIZE as u64)
                && (self.from..self.to).contains(&at)
            {
                let depth = (at - self.from).min(self.to - 1 - at).min(self.edge);
                let t = depth as f64 / self.edge as f64;
                let blend = t * t * (3.0 - 2.0 * t);
                for side in 0..2 {
                    out[side] = (f64::from(out[side]) + delta[side] * blend) as f32;
                }
            }
            self.head += 1;
            if self.head.is_multiple_of(HOP as u64) {
                self.transform(self.head);
            }
            *frame = out;
        }
    }
}

#[derive(Clone)]
enum Stage {
    Band(Box<Band>),
    Pencil(Pencil),
    Bypass,
}

#[derive(Clone)]
pub(crate) struct SampleProcessor(Stage);

impl Processor for SampleProcessor {
    fn process(&mut self, buf: &mut [f32]) {
        let frames = buf.as_chunks_mut::<2>().0;
        match &mut self.0 {
            Stage::Band(band) => band.process(frames),
            Stage::Pencil(pencil) => pencil.process(frames),
            Stage::Bypass => (),
        }
    }

    fn position(&mut self, at: u64) {
        match &mut self.0 {
            Stage::Band(band) => {
                band.head = at;
                band.input.fill([0.0; 2]);
                band.delta.fill([0.0; 2]);
            }
            Stage::Pencil(pencil) => {
                pencil.head = at;
                pencil.index = pencil
                    .points
                    .partition_point(|p| p.frame <= at)
                    .saturating_sub(1);
            }
            Stage::Bypass => (),
        }
    }

    fn latency(&self) -> usize {
        if matches!(self.0, Stage::Band(_)) {
            SIZE
        } else {
            0
        }
    }
}

#[cfg(test)]
#[path = "sample_edit_tests.rs"]
mod tests;
