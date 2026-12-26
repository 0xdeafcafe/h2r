//! The edits, applied one after another to decoded samples.
use std::fmt;

use audio::meter::{Levels, Meter, SILENCE_DB};
use serde::{Deserialize, Serialize};

use crate::Wave;

/// The peak ceiling `normalise` keeps (dBFS) when the edit names none: a
/// sample peak at -1 dBFS leaves room for the codec.
pub const DEFAULT_CEILING_DBFS: f64 = -1.0;

/// Gains past this many dB either way are refused.
pub const MAX_GAIN_DB: f64 = 60.0;

fn ceiling() -> f64 {
    DEFAULT_CEILING_DBFS
}

/// One edit. Times are milliseconds from the start of what the edits
/// before it left.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    /// Keep `start_ms` up to `end_ms` (the end of the clip when absent).
    Trim {
        start_ms: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_ms: Option<f64>,
    },
    /// A linear ramp from silence over the first `ms`.
    FadeIn { ms: f64 },
    /// A linear ramp to silence over the last `ms`.
    FadeOut { ms: f64 },
    /// `db` more (or less) level.
    Gain { db: f64 },
    /// One gain so the integrated loudness is `lufs`, or as near as keeps
    /// the sample peak under `ceiling_dbfs`.
    Normalise {
        lufs: f64,
        #[serde(default = "ceiling")]
        ceiling_dbfs: f64,
    },
    /// Zero the samples from `start_ms` up to `end_ms`.
    Silence { start_ms: f64, end_ms: f64 },
    /// Make the clip loop without a seam: its last `ms` crossfaded over
    /// its first `ms` and dropped ([`crate::loops::loop_crossfade`]).
    LoopCrossfade { ms: f64 },
}

impl Edit {
    pub fn name(&self) -> &'static str {
        match self {
            Edit::Trim { .. } => "trim",
            Edit::FadeIn { .. } => "fade_in",
            Edit::FadeOut { .. } => "fade_out",
            Edit::Gain { .. } => "gain",
            Edit::Normalise { .. } => "normalise",
            Edit::Silence { .. } => "silence",
            Edit::LoopCrossfade { .. } => "loop_crossfade",
        }
    }
}

/// An edit that did not apply: its place in the list and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderError {
    pub index: usize,
    pub message: String,
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "edit {}: {}", self.index, self.message)
    }
}

impl std::error::Error for RenderError {}

fn frame_at(ms: f64, rate: u32) -> usize {
    (ms * f64::from(rate) / 1000.0).round() as usize
}

fn time(name: &str, ms: f64) -> Result<f64, String> {
    if ms.is_finite() && ms >= 0.0 {
        Ok(ms)
    } else {
        Err(format!("{name}: {ms} is not a time of zero or more"))
    }
}

/// An edit that turns each sample up or down by itself, so any part of it can
/// be done alone.
struct Level {
    /// The samples it changes.
    from: usize,
    to: usize,
    turn: Turn,
}

/// What it does to them.
enum Turn {
    By(f64),
    /// A ramp over this many frames from the start.
    In(usize),
    /// A ramp over this many frames that ends at the last one, which is this.
    Out(usize, usize),
    Off,
}

impl Level {
    /// `None` when `edit` is of the other kind.
    fn new(wave: &Wave, edit: &Edit) -> Result<Option<Self>, String> {
        let ch = usize::from(wave.channels.max(1));
        let frames = wave.frames();
        let level = match *edit {
            Edit::FadeIn { ms } => {
                let n = frame_at(time("ms", ms)?, wave.rate).min(frames);
                Level {
                    from: 0,
                    to: n * ch,
                    turn: Turn::In(n),
                }
            }
            Edit::FadeOut { ms } => {
                let n = frame_at(time("ms", ms)?, wave.rate).min(frames);
                Level {
                    from: (frames - n) * ch,
                    to: frames * ch,
                    turn: Turn::Out(n, frames.saturating_sub(1)),
                }
            }
            Edit::Gain { db } => {
                if !db.is_finite() || db.abs() > MAX_GAIN_DB {
                    return Err(format!("db: {db} is not within {MAX_GAIN_DB} dB"));
                }
                Self::gain(wave, db)
            }
            Edit::Silence { start_ms, end_ms } => {
                let start = frame_at(time("start_ms", start_ms)?, wave.rate);
                let end = frame_at(time("end_ms", end_ms)?, wave.rate).min(frames);
                if start >= end {
                    return Err(format!("silence: {start_ms} to {end_ms} ms holds no frame"));
                }
                Level {
                    from: start * ch,
                    to: end * ch,
                    turn: Turn::Off,
                }
            }
            Edit::Trim { .. } | Edit::Normalise { .. } | Edit::LoopCrossfade { .. } => {
                return Ok(None);
            }
        };
        Ok(Some(level))
    }

    fn gain(wave: &Wave, db: f64) -> Self {
        Level {
            from: 0,
            to: wave.pcm.len(),
            turn: Turn::By(10f64.powf(db / 20.0)),
        }
    }

    /// Change up to `most` samples of `pcm`; whether it has done them all.
    fn step(&mut self, pcm: &mut [i16], ch: usize, most: usize) -> bool {
        let to = self.from.saturating_add(most).min(self.to);
        for (i, s) in pcm[self.from..to].iter_mut().enumerate() {
            let f = (self.from + i) / ch;
            let k = match self.turn {
                Turn::By(k) => k,
                Turn::In(n) => f as f64 / n as f64,
                Turn::Out(n, last) => (last - f) as f64 / n as f64,
                Turn::Off => 0.0,
            };
            *s = (f64::from(*s) * k).round().clamp(-32768.0, 32767.0) as i16;
        }
        self.from = to;
        to == self.to
    }
}

/// The gain in dB of [`Edit::Normalise`] over a sound with `levels`.
fn normalising(levels: &Levels, lufs: f64, ceiling_dbfs: f64) -> Result<f64, String> {
    let silent = SILENCE_DB + 1.0;
    if levels.lufs <= silent || levels.peak_dbfs <= silent {
        return Err("the clip is silent".into());
    }
    let mut db = lufs - levels.lufs;
    if levels.peak_dbfs + db > ceiling_dbfs {
        db = ceiling_dbfs - levels.peak_dbfs;
    }
    Ok(db)
}

/// Samples of `wave` changed or measured at once.
const PIECE: usize = 32_768;

/// Where the edit being made has got to.
enum Stage {
    Next,
    Level(Level),
    Measure {
        lufs: f64,
        ceiling_dbfs: f64,
        meter: Box<Meter>,
        at: usize,
    },
}

/// A sound going through its edits a piece at a time. A trim and a loop
/// crossfade are a copy each, and one piece.
pub(crate) struct Editing {
    wave: Wave,
    edits: Vec<Edit>,
    /// The edit after the one being made.
    next: usize,
    stage: Stage,
}

impl Editing {
    pub fn new(wave: Wave, edits: Vec<Edit>) -> Self {
        Editing {
            wave,
            edits,
            next: 0,
            stage: Stage::Next,
        }
    }

    /// Do one more piece; whether that was the last.
    pub fn step(&mut self) -> Result<bool, RenderError> {
        self.advance().map_err(|message| RenderError {
            index: self.next.saturating_sub(1),
            message,
        })?;
        Ok(matches!(self.stage, Stage::Next) && self.next == self.edits.len())
    }

    fn advance(&mut self) -> Result<(), String> {
        let ch = usize::from(self.wave.channels.max(1));
        self.stage = match std::mem::replace(&mut self.stage, Stage::Next) {
            Stage::Next => {
                let Some(edit) = self.edits.get(self.next) else {
                    return Ok(());
                };
                self.next += 1;
                Self::start(&mut self.wave, edit)?
            }
            Stage::Level(mut level) => {
                if level.step(&mut self.wave.pcm, ch, PIECE) {
                    Stage::Next
                } else {
                    Stage::Level(level)
                }
            }
            Stage::Measure {
                lufs,
                ceiling_dbfs,
                mut meter,
                at,
            } => {
                let to = (at + PIECE).min(self.wave.pcm.len());
                meter.add(&self.wave.pcm[at..to]);
                if to < self.wave.pcm.len() {
                    Stage::Measure {
                        lufs,
                        ceiling_dbfs,
                        meter,
                        at: to,
                    }
                } else {
                    let db = normalising(&meter.levels(), lufs, ceiling_dbfs)?;
                    Stage::Level(Level::gain(&self.wave, db))
                }
            }
        };
        Ok(())
    }

    fn start(wave: &mut Wave, edit: &Edit) -> Result<Stage, String> {
        if let Some(level) = Level::new(wave, edit)? {
            return Ok(Stage::Level(level));
        }
        match *edit {
            Edit::Trim { start_ms, end_ms } => {
                let ch = usize::from(wave.channels.max(1));
                let frames = wave.frames();
                let start = frame_at(time("start_ms", start_ms)?, wave.rate);
                let end = match end_ms {
                    Some(e) => frame_at(time("end_ms", e)?, wave.rate).min(frames),
                    None => frames,
                };
                if start >= end {
                    return Err(format!("trim leaves nothing of {frames} frames"));
                }
                wave.pcm.truncate(end * ch);
                wave.pcm.drain(..start * ch);
            }
            Edit::Normalise { lufs, ceiling_dbfs } => {
                if !lufs.is_finite() || !ceiling_dbfs.is_finite() || ceiling_dbfs > 0.0 {
                    return Err(
                        "lufs and ceiling_dbfs: finite, the ceiling at 0 dBFS or under".into(),
                    );
                }
                return Ok(Stage::Measure {
                    lufs,
                    ceiling_dbfs,
                    meter: Box::new(Meter::new(wave.channels, wave.rate)),
                    at: 0,
                });
            }
            Edit::LoopCrossfade { ms } => *wave = crate::loops::loop_crossfade(wave, ms)?,
            Edit::FadeIn { .. }
            | Edit::FadeOut { .. }
            | Edit::Gain { .. }
            | Edit::Silence { .. } => {}
        }
        Ok(Stage::Next)
    }

    /// What the edits made, once [`Editing::step`] has said it is done.
    pub fn finish(self) -> Wave {
        self.wave
    }
}

/// `wave` with one edit applied.
pub fn apply(wave: &Wave, edit: &Edit) -> Result<Wave, String> {
    render(wave, std::slice::from_ref(edit)).map_err(|e| e.message)
}

/// `source` through every edit in order. The source is not changed.
pub fn render(source: &Wave, edits: &[Edit]) -> Result<Wave, RenderError> {
    let mut editing = Editing::new(source.clone(), edits.to_vec());
    while !editing.step()? {}
    Ok(editing.finish())
}

/// Put `edit` at `at` (the end by default); its place.
pub fn insert(list: &mut Vec<Edit>, edit: Edit, at: Option<usize>) -> Result<usize, String> {
    let at = at.unwrap_or(list.len());
    if at > list.len() {
        return Err(format!("at {at}: the list has {}", list.len()));
    }
    list.insert(at, edit);
    Ok(at)
}

/// Take the edit at `index` out.
pub fn remove(list: &mut Vec<Edit>, index: usize) -> Result<Edit, String> {
    if index >= list.len() {
        return Err(format!("index {index}: the list has {}", list.len()));
    }
    Ok(list.remove(index))
}

/// Move the edit at `from` so it is at `to`.
pub fn reorder<T>(list: &mut [T], from: usize, to: usize) -> Result<(), String> {
    let n = list.len();
    if from >= n || to >= n {
        return Err(format!("from {from}, to {to}: the list has {n}"));
    }
    if from < to {
        list[from..=to].rotate_left(1);
    } else {
        list[to..=from].rotate_right(1);
    }
    Ok(())
}

/// Drop the last edit; it, or `None` for an empty list.
pub fn undo(list: &mut Vec<Edit>) -> Option<Edit> {
    list.pop()
}

#[cfg(test)]
#[path = "edit_tests.rs"]
mod tests;
