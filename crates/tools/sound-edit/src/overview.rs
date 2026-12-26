//! Waveforms at any zoom. A sound is summed up once, in buckets of buckets,
//! and a drawing reads a few of those whatever its width stands for.
//!
//! The summing up is done a piece at a time: the caller says when to stop,
//! so a long sound never holds up a frame, and it needs no thread.
use crate::pool::Audio;

/// Frames in the smallest bucket.
const BASE: usize = 256;
/// Buckets in one of the next size.
const FAN: usize = 4;
/// Frames summed up between two looks at the clock.
const PIECE: usize = 16_384;
/// A column of no more frames than this is read from the samples, so a close
/// view needs no summary.
const DIRECT: usize = 2 * BASE;

#[derive(Debug, Clone, Copy)]
struct Bucket {
    min: f32,
    max: f32,
    /// The sum of the squares.
    power: f64,
}

impl Bucket {
    const EMPTY: Bucket = Bucket {
        min: f32::INFINITY,
        max: f32::NEG_INFINITY,
        power: 0.0,
    };

    fn sample(&mut self, s: f32) {
        self.min = self.min.min(s);
        self.max = self.max.max(s);
        self.power += f64::from(s) * f64::from(s);
    }

    fn join(&mut self, other: &Bucket) {
        self.min = self.min.min(other.min);
        self.max = self.max.max(other.max);
        self.power += other.power;
    }
}

/// What one column of a waveform shows.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Column {
    pub min: f32,
    pub max: f32,
    /// How loud it is on the whole: the darker middle of the drawing.
    pub rms: f32,
}

/// The summary of one sound, or of as much of it as there has been time for.
#[derive(Debug, Clone)]
pub struct Overview {
    channels: usize,
    frames: usize,
    /// Buckets of `BASE` frames, of `BASE * FAN`, and so on, the channels
    /// side by side.
    levels: Vec<Vec<Bucket>>,
}

impl Overview {
    /// A summary of nothing yet, for a sound of `channels`.
    pub fn new(channels: usize) -> Self {
        Overview {
            channels: channels.max(1),
            frames: 0,
            levels: Vec::new(),
        }
    }

    /// Frames summed up so far.
    pub fn frames(&self) -> usize {
        self.frames
    }

    /// Sum up more of `samples`, the whole sound interleaved, for as long as
    /// `more` says to; at least one piece of it. Whether it is all done. A
    /// take that grows is handed over again as it does
    /// ([`crate::take::Take::samples`]).
    pub fn work(&mut self, samples: &[f32], mut more: impl FnMut() -> bool) -> bool {
        let all = samples.len() / self.channels;
        while self.frames < all {
            let to = all.min(self.frames + PIECE);
            self.add(&samples[self.frames * self.channels..to * self.channels]);
            if !more() {
                break;
            }
        }
        self.frames >= all
    }

    fn add(&mut self, samples: &[f32]) {
        let ch = self.channels;
        let mut first = self.frames / BASE;
        if self.levels.is_empty() {
            self.levels.push(Vec::new());
        }
        for frame in samples.chunks_exact(ch) {
            let at = self.frames / BASE * ch;
            if at == self.levels[0].len() {
                self.levels[0].resize(at + ch, Bucket::EMPTY);
            }
            for (bucket, s) in self.levels[0][at..].iter_mut().zip(frame) {
                bucket.sample(*s);
            }
            self.frames += 1;
        }
        // The larger buckets from the first that changed.
        let mut level = 1;
        while self.levels[level - 1].len() > ch {
            first /= FAN;
            if level == self.levels.len() {
                self.levels.push(Vec::new());
            }
            let (below, above) = self.levels.split_at_mut(level);
            let (from, to) = (&below[level - 1], &mut above[0]);
            to.truncate(first * ch);
            for part in from[first * FAN * ch..].chunks(FAN * ch) {
                let at = to.len();
                to.resize(at + ch, Bucket::EMPTY);
                for frame in part.chunks_exact(ch) {
                    for (bucket, b) in to[at..].iter_mut().zip(frame) {
                        bucket.join(b);
                    }
                }
            }
            level += 1;
        }
    }

    /// Frames `a` up to `b` of one side; `None` if they are not summed up
    /// yet.
    fn range(&self, samples: &[f32], side: usize, a: usize, b: usize) -> Option<Bucket> {
        let mut sum = Bucket::EMPTY;
        let direct = b - a <= DIRECT;
        let mut at = a;
        while at < b {
            if !direct && at % BASE == 0 && b - at >= BASE {
                let (mut level, mut span) = (0, BASE);
                while level + 1 < self.levels.len()
                    && at % (span * FAN) == 0
                    && b - at >= span * FAN
                {
                    level += 1;
                    span *= FAN;
                }
                if at + span > self.frames {
                    return None;
                }
                sum.join(&self.levels[level][at / span * self.channels + side]);
                at += span;
            } else {
                let to = if direct {
                    b
                } else {
                    b.min((at / BASE + 1) * BASE)
                };
                for i in at..to {
                    sum.sample(samples[i * self.channels + side]);
                }
                at = to;
            }
        }
        Some(sum)
    }

    /// Frames `from` up to `to` of channel `side`, over `width` columns.
    /// `samples` is the whole sound. A column is exact, not a rough guess
    /// from the nearest buckets; it is `None` until there has been time for
    /// it. Outside the sound it is silence. Closer in than a column a frame,
    /// the columns are of the straight lines between the samples, and join
    /// up.
    pub fn columns(
        &self,
        samples: &[f32],
        side: usize,
        from: f64,
        to: f64,
        width: usize,
    ) -> Vec<Option<Column>> {
        let all = samples.len() / self.channels;
        let side = side.min(self.channels - 1);
        let step = (to - from) / width as f64;
        if !(step.is_finite() && step > 0.0) {
            return vec![Some(Column::default()); width];
        }
        let value = |at: f64| {
            let sample = |i: f64| {
                if i < 0.0 || i >= all as f64 {
                    0.0
                } else {
                    samples[i as usize * self.channels + side]
                }
            };
            let i = at.floor();
            let (a, b) = (sample(i), sample(i + 1.0));
            a + (b - a) * (at - i) as f32
        };
        (0..width)
            .map(|x| {
                let (a, b) = (from + x as f64 * step, from + (x + 1) as f64 * step);
                if step < 1.0 {
                    let (a, b) = (value(a), value(b));
                    let rms = ((a * a + b * b) / 2.0).sqrt();
                    return Some(Column {
                        min: a.min(b),
                        max: a.max(b),
                        rms,
                    });
                }
                // A cast takes what is before the start to 0.
                let (a, b) = ((a.floor() as usize).min(all), (b.floor() as usize).min(all));
                if a >= b {
                    return Some(Column::default());
                }
                self.range(samples, side, a, b).map(|s| Column {
                    min: s.min,
                    max: s.max,
                    rms: (s.power / (b - a) as f64).sqrt() as f32,
                })
            })
            .collect()
    }
}

/// The summaries of every sound on show, worked out in turn from one budget.
#[derive(Debug, Clone, Default)]
pub struct Overviews {
    kept: Vec<Kept>,
}

#[derive(Debug, Clone)]
struct Kept {
    audio: Audio,
    overview: Overview,
    wanted: bool,
}

impl Overviews {
    pub fn new() -> Self {
        Self::default()
    }

    /// The summary of `audio` as far as it has got. Asking is what has it
    /// worked out, and kept past the next [`Overviews::tidy`].
    pub fn get(&mut self, audio: &Audio) -> &Overview {
        let i = match self.kept.iter().position(|k| k.audio.same(audio)) {
            Some(i) => i,
            None => {
                self.kept.push(Kept {
                    audio: audio.clone(),
                    overview: Overview::new(audio.channels()),
                    wanted: true,
                });
                self.kept.len() - 1
            }
        };
        self.kept[i].wanted = true;
        &self.kept[i].overview
    }

    /// Work on those that are not done, in the order they were first asked
    /// for, for as long as `more` says to; at least one piece. Whether all
    /// are done.
    pub fn work(&mut self, mut more: impl FnMut() -> bool) -> bool {
        let mut going = true;
        for k in &mut self.kept {
            if k.overview.frames() >= k.audio.frames() {
                continue;
            }
            if !going {
                return false;
            }
            let done = k.overview.work(k.audio.samples(), || {
                going = more();
                going
            });
            if !done {
                return false;
            }
        }
        true
    }

    /// Forget the sounds not asked for since the last time, which lets go of
    /// their samples: once a frame, after drawing.
    pub fn tidy(&mut self) {
        self.kept.retain(|k| k.wanted);
        self.kept.iter_mut().for_each(|k| k.wanted = false);
    }
}

#[cfg(test)]
#[path = "overview_tests.rs"]
mod tests;
