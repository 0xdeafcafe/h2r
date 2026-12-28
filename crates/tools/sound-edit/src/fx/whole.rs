//! All of a sound through a chain, worked out a piece at a time, so that a
//! long one never holds up the thread it is on. The sound that comes out is
//! the same however the work was cut up.
use audio::meter::{Meter, SILENCE_DB};

use super::long::Stretch;
use super::run::{Stream, settled, tail};
use super::stretch::{Pitching, Speeding};
use super::{Chain, Effect};
use crate::envelope::gain_of;
use crate::pool::{BUS, Pool};

/// Frames measured, scaled or turned round at once.
const PIECE: usize = 16_384;
/// Frames through an effect that runs as the sound plays at once.
const PLAYED: usize = 4096;

/// Where the effect being worked on has got to.
enum Stage {
    /// The next one is to be started.
    Next,
    Play {
        stream: Stream,
        /// Frames fed to it, silence at the end counted.
        fed: usize,
        piece: Vec<f32>,
    },
    /// Finding the largest sample, to bring it to `dbfs`.
    Peak {
        dbfs: f64,
        peak: f32,
        at: usize,
    },
    /// Finding whether both sides are the same: that reads as the mono sound
    /// it is, as its own file would.
    Sides {
        want: Loudness,
        at: usize,
    },
    Measure {
        want: Loudness,
        channels: u16,
        meter: Box<Meter>,
        at: usize,
    },
    Scale {
        k: f64,
        at: usize,
    },
    Reverse {
        at: usize,
    },
    Speed(Box<Speeding>),
    Pitch(Box<Pitching>),
    Stretch(Box<Stretch>),
}

#[derive(Clone, Copy)]
struct Loudness {
    lufs: f64,
    ceiling_dbfs: f64,
}

/// A whole signal going through effects one after another, with the tail they
/// leave after it.
pub(crate) struct Whole {
    effects: Vec<Effect>,
    rate: u32,
    pool: Pool,
    /// Interleaved left and right.
    buf: Vec<f32>,
    /// The effect after the one being worked on.
    next: usize,
    stage: Stage,
}

/// Silence of `frames`, with room after it for the tail `effects` leave.
pub(crate) fn silence(frames: usize, effects: &[Effect], rate: u32) -> Vec<f32> {
    let mut buf = vec![0.0; (frames + tail(effects, rate)) * BUS];
    buf.truncate(frames * BUS);
    buf
}

impl Whole {
    pub fn new(effects: Vec<Effect>, buf: Vec<f32>, rate: u32, pool: Pool) -> Self {
        Whole {
            effects,
            rate,
            pool,
            buf,
            next: 0,
            stage: Stage::Next,
        }
    }

    fn start(&mut self) -> Result<Stage, String> {
        let Some(effect) = self.effects.get(self.next) else {
            return Ok(Stage::Next);
        };
        if self.next == settled(&self.effects) {
            let ring = tail(&self.effects, self.rate);
            self.buf.resize(self.buf.len() + ring * BUS, 0.0);
        }
        self.next += 1;
        Ok(match effect {
            Effect::NormalisePeak { dbfs } => Stage::Peak {
                dbfs: *dbfs,
                peak: 0.0,
                at: 0,
            },
            Effect::NormaliseLoudness { lufs, ceiling_dbfs } => Stage::Sides {
                want: Loudness {
                    lufs: *lufs,
                    ceiling_dbfs: *ceiling_dbfs,
                },
                at: 0,
            },
            Effect::Reverse => Stage::Reverse { at: 0 },
            Effect::Speed { factor } => {
                let buf = std::mem::take(&mut self.buf);
                Stage::Speed(Box::new(Speeding::new(buf, *factor, self.rate)))
            }
            Effect::Pitch { semitones } => {
                let buf = std::mem::take(&mut self.buf);
                Stage::Pitch(Box::new(Pitching::new(buf, *semitones, self.rate)))
            }
            Effect::Paulstretch {
                ratio,
                window_ms,
                seed,
            } => {
                let buf = std::mem::take(&mut self.buf);
                Stage::Stretch(Box::new(Stretch::paul(
                    buf, *ratio, *window_ms, *seed, self.rate,
                )?))
            }
            Effect::SlidingStretch {
                start_speed,
                end_speed,
                start_semitones,
                end_semitones,
            } => {
                let buf = std::mem::take(&mut self.buf);
                Stage::Stretch(Box::new(Stretch::slide(
                    buf,
                    [*start_speed, *end_speed],
                    [*start_semitones, *end_semitones],
                    self.rate,
                )?))
            }
            _ => Stage::Play {
                stream: Stream::new(std::slice::from_ref(effect), self.rate, &self.pool)?,
                fed: 0,
                piece: Vec::new(),
            },
        })
    }

    /// Do one more piece; whether that was the last.
    pub fn step(&mut self) -> Result<bool, String> {
        let frames = self.buf.len() / BUS;
        self.stage = match std::mem::replace(&mut self.stage, Stage::Next) {
            Stage::Next => self.start()?,
            Stage::Play {
                mut stream,
                fed,
                mut piece,
            } => {
                // It holds `late` frames back, so it is run on that much and
                // what it gives is put that much earlier: nothing moves.
                let late = stream.latency();
                let to = (fed + PLAYED).min(frames + late);
                piece.clear();
                piece.extend_from_slice(&self.buf[fed.min(frames) * BUS..to.min(frames) * BUS]);
                piece.resize((to - fed) * BUS, 0.0);
                stream.process(&mut piece);
                if to > late {
                    let early = late.saturating_sub(fed);
                    let at = (fed + early - late) * BUS;
                    self.buf[at..(to - late) * BUS].copy_from_slice(&piece[early * BUS..]);
                }
                if to == frames + late {
                    Stage::Next
                } else {
                    let fed = to;
                    Stage::Play { stream, fed, piece }
                }
            }
            Stage::Peak { dbfs, peak, at } => {
                let to = (at + PIECE).min(frames);
                let part = &self.buf[at * BUS..to * BUS];
                let peak = part.iter().fold(peak, |m, s| m.max(s.abs()));
                if to < frames {
                    Stage::Peak { dbfs, peak, at: to }
                } else if peak > 0.0 {
                    let k = gain_of(dbfs) / f64::from(peak);
                    Stage::Scale { k, at: 0 }
                } else {
                    Stage::Next
                }
            }
            Stage::Sides { want, at } => {
                let to = (at + PIECE).min(frames);
                let (part, _) = self.buf[at * BUS..to * BUS].as_chunks::<BUS>();
                let same = part.iter().all(|[l, r]| l == r);
                if same && to < frames {
                    Stage::Sides { want, at: to }
                } else {
                    let channels = if same { 1 } else { BUS as u16 };
                    Stage::Measure {
                        want,
                        channels,
                        meter: Box::new(Meter::new(channels, self.rate)),
                        at: 0,
                    }
                }
            }
            Stage::Measure {
                want,
                channels,
                mut meter,
                at,
            } => {
                let to = (at + PIECE).min(frames);
                let part = &self.buf[at * BUS..to * BUS];
                if channels == 1 {
                    let left: Vec<f32> = part.iter().step_by(BUS).copied().collect();
                    meter.add_f32(&left);
                } else {
                    meter.add_f32(part);
                }
                let silent = SILENCE_DB + 1.0;
                if to < frames {
                    let at = to;
                    Stage::Measure {
                        want,
                        channels,
                        meter,
                        at,
                    }
                } else {
                    let l = meter.levels();
                    if l.lufs > silent && l.peak_dbfs > silent {
                        let db = (want.lufs - l.lufs).min(want.ceiling_dbfs - l.peak_dbfs);
                        let k = 10f64.powf(db / 20.0);
                        Stage::Scale { k, at: 0 }
                    } else {
                        Stage::Next
                    }
                }
            }
            Stage::Scale { k, at } => {
                let to = (at + PIECE).min(frames);
                for s in &mut self.buf[at * BUS..to * BUS] {
                    *s = (f64::from(*s) * k) as f32;
                }
                if to < frames {
                    Stage::Scale { k, at: to }
                } else {
                    Stage::Next
                }
            }
            Stage::Reverse { at } => {
                let to = (at + PIECE).min(frames / 2);
                let (all, _) = self.buf.as_chunks_mut::<BUS>();
                (at..to).for_each(|i| all.swap(i, frames - 1 - i));
                if to < frames / 2 {
                    Stage::Reverse { at: to }
                } else {
                    Stage::Next
                }
            }
            Stage::Speed(mut speeding) => {
                if speeding.step() {
                    self.buf = speeding.finish();
                    Stage::Next
                } else {
                    Stage::Speed(speeding)
                }
            }
            Stage::Stretch(mut stretch) => {
                if stretch.step() {
                    self.buf = stretch.finish();
                    Stage::Next
                } else {
                    Stage::Stretch(stretch)
                }
            }
            Stage::Pitch(mut pitching) => {
                if pitching.step() {
                    self.buf = pitching.finish();
                    Stage::Next
                } else {
                    Stage::Pitch(pitching)
                }
            }
        };
        Ok(matches!(self.stage, Stage::Next) && self.next == self.effects.len())
    }

    /// What came out, once [`Whole::step`] has said it is done.
    pub fn finish(self) -> Vec<f32> {
        self.buf
    }
}

/// All of `buf` through `effects` at once.
pub(crate) fn run(
    effects: &[Effect],
    buf: Vec<f32>,
    rate: u32,
    pool: &Pool,
) -> Result<Vec<f32>, String> {
    let mut whole = Whole::new(effects.to_vec(), buf, rate, pool.clone());
    while !whole.step()? {}
    Ok(whole.finish())
}

impl Chain {
    /// Interleaved left and right `samples` at `rate` Hz through the
    /// effects that are on, with the tail they leave.
    pub fn render(&self, samples: Vec<f32>, rate: u32, pool: &Pool) -> Result<Vec<f32>, String> {
        let effects: Vec<Effect> = self.active().cloned().collect();
        run(&effects, samples, rate, pool)
    }
}

#[cfg(test)]
#[path = "whole_tests.rs"]
mod tests;
