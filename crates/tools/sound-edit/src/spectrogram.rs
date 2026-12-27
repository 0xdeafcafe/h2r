//! Spectrograms at any zoom. The columns are worked out in tiles as they come
//! into view and kept, one at a time for as long as the caller says, so a
//! long sound never holds up a frame and no thread is needed.
//!
//! A tile is of one zoom: at each the columns are twice as far apart as at
//! the one before. Far out a column is the mean of a few spectra spread over
//! its stretch, so it costs no more than one close in.
//!
//! A steady tone reads its own level at every zoom, whichever side it is on
//! and wherever it falls between two bins: a bin holds the louder side.
use std::collections::BTreeMap;

use crate::fft::{Fft, hann, louder};
use crate::pool::Audio;

/// Columns in a tile.
const COLUMNS: u64 = 64;
/// Spectra overlap this many times at the closest zoom.
const OVERLAP: usize = 4;
/// Spectra a column is the mean of, at most.
const SPREAD: usize = 4;
/// The furthest zoom.
const FURTHEST: u32 = 24;
/// What the kept tiles take up, at most (bytes), beyond those in view.
const ROOM: usize = 48 << 20;
/// The level a picture's 0 stands for (dB). Each step up is half a dB, and a
/// sine at full scale is 240.
pub const FLOOR_DB: f64 = -120.0;

/// The level in dB of a value of a [`Picture`].
pub fn level_db(value: u8) -> f64 {
    FLOOR_DB + f64::from(value) / 2.0
}

/// How frequencies are spread up a picture.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Scale {
    Linear,
    /// The same height for each octave.
    Log,
    /// As far apart as they sound.
    #[default]
    Mel,
}

impl Scale {
    pub const ALL: [Scale; 3] = [Scale::Mel, Scale::Log, Scale::Linear];

    /// How far up a picture of `low` to `high` a frequency is, 0 at its foot
    /// and 1 at its top, all of them in Hz.
    pub fn up(self, hz: f64, low: f64, high: f64) -> f64 {
        let [at, low, high] = [hz, low, high].map(|v| self.forward(v));
        (at - low) / (high - low)
    }

    fn forward(self, hz: f64) -> f64 {
        match self {
            Scale::Linear => hz,
            Scale::Log => hz.max(1.0).ln(),
            Scale::Mel => (1.0 + hz / 700.0).ln(),
        }
    }

    fn back(self, v: f64) -> f64 {
        match self {
            Scale::Linear => v,
            Scale::Log => v.exp(),
            Scale::Mel => 700.0 * (v.exp() - 1.0),
        }
    }
}

/// What is drawn: frames `from` up to `to` across, `low_hz` to `high_hz` up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub from: f64,
    pub to: f64,
    pub width: usize,
    pub height: usize,
    pub low_hz: f64,
    pub high_hz: f64,
    pub scale: Scale,
}

impl View {
    /// Frames a column stands for, if the view shows anything.
    fn step(&self) -> Option<f64> {
        let step = (self.to - self.from) / self.width as f64;
        let shows = self.height > 0 && step.is_finite() && step > 0.0;
        (shows && self.low_hz >= 0.0 && self.high_hz > self.low_hz).then_some(step)
    }
}

/// A drawn view: [`level_db`] of each value, in rows from the top.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub levels: Vec<u8>,
    /// Columns there has not been time for: drawn from a further zoom if one
    /// is kept, or left at 0.
    pub missing: usize,
}

#[derive(Debug, Clone, Default)]
struct Tile {
    /// Whole columns, each from the lowest bin up.
    levels: Vec<u8>,
    /// When it was last in view.
    seen: u64,
}

/// The spectrogram of one sound.
#[derive(Debug, Clone)]
pub struct Spectrogram {
    audio: Audio,
    size: usize,
    fft: Fft,
    window: Vec<f64>,
    /// Turns a bin's power into that of the sine that made it, a full scale
    /// one being 1.
    scale: f64,
    /// By zoom and place.
    tiles: BTreeMap<(u32, u64), Tile>,
    /// Those in view that are not done, the last to be done first.
    wanted: Vec<(u32, u64)>,
    clock: u64,
    re: Vec<f64>,
    im: Vec<f64>,
    power: Vec<f64>,
}

/// The power of the tone each bin stands for, from the bins' own and the
/// `scale` of one in the middle of a bin.
///
/// Away from the middle a Hann window gives `sinc(d) / (1 - d^2)` of a tone
/// `d` bins off, 1.42 dB down at half way. The bin next to it then has
/// `(1 + d) / (2 - d)` as much, which tells `d`. Only a bin louder than both
/// its neighbours is put right, so a line gets no wider.
fn tones(power: &[f64], scale: f64) -> impl Iterator<Item = f64> + '_ {
    let top = power.len() - 1;
    power.iter().enumerate().map(move |(k, &p)| {
        if k == 0 || k == top {
            // No mirror image has the other half of these.
            return p * scale / 4.0;
        }
        let next = power[k - 1].max(power[k + 1]);
        if p <= 0.0 || next > p {
            return p * scale;
        }
        let ratio = (next / p).sqrt();
        let off = (2.0 * ratio - 1.0) / (1.0 + ratio);
        if off <= 1e-6 {
            return p * scale;
        }
        let turn = std::f64::consts::PI * off;
        p * scale * ((1.0 - off * off) * turn / turn.sin()).powi(2)
    })
}

/// Where a row of a picture lies among the bins.
enum Row {
    /// These lie in it, and it shows the loudest.
    Over(usize, usize),
    /// None does: its middle is past this one by this much of the way to the
    /// next.
    Between(usize, f64),
    /// The sound has nothing as high as this.
    Above,
}

impl Spectrogram {
    /// `size` samples to a spectrum, a power of two from 256 to 16,384: more
    /// tells notes apart better and moments worse.
    pub fn new(audio: &Audio, size: usize) -> Result<Self, String> {
        if !size.is_power_of_two() || !(256..=16_384).contains(&size) {
            return Err(format!("{size} samples: a power of two from 256 to 16384"));
        }
        let window = hann(size);
        let sum: f64 = window.iter().sum();
        Ok(Spectrogram {
            audio: audio.clone(),
            size,
            fft: Fft::new(size),
            window,
            scale: (2.0 / sum).powi(2),
            tiles: BTreeMap::new(),
            wanted: Vec::new(),
            clock: 0,
            re: vec![0.0; size],
            im: vec![0.0; size],
            power: vec![0.0; size / 2 + 1],
        })
    }

    /// The sound it is of.
    pub fn audio(&self) -> &Audio {
        &self.audio
    }

    /// Frames from one column to the next at `zoom`.
    fn hop(&self, zoom: u32) -> u64 {
        ((self.size / OVERLAP) as u64) << zoom
    }

    /// The furthest zoom whose columns are no wider than `step` frames.
    fn zoom(&self, step: f64) -> u32 {
        (1..=FURTHEST)
            .take_while(|&z| self.hop(z) as f64 <= step)
            .last()
            .unwrap_or(0)
    }

    /// Have what `view` shows worked out next.
    pub fn want(&mut self, view: &View) {
        self.clock += 1;
        self.wanted.clear();
        let Some(step) = view.step() else {
            return;
        };
        let zoom = self.zoom(step);
        let across = (self.hop(zoom) * COLUMNS) as f64;
        let end = view.to.min(self.audio.frames() as f64);
        let first = (view.from.max(0.0) / across).floor() as u64;
        let last = (end / across).ceil().max(0.0) as u64;
        for place in (first..last).rev() {
            let tile = self.tiles.entry((zoom, place)).or_default();
            tile.seen = self.clock;
            if tile.levels.len() < COLUMNS as usize * self.power.len() {
                self.wanted.push((zoom, place));
            }
        }
        let most = ROOM / (COLUMNS as usize * self.power.len());
        while self.tiles.len() > most {
            let oldest = self.tiles.iter().min_by_key(|(_, t)| t.seen);
            match oldest.map(|(key, t)| (*key, t.seen)) {
                Some((key, seen)) if seen < self.clock => self.tiles.remove(&key),
                _ => break,
            };
        }
    }

    /// Work out more of the last view wanted, from its left, for as long as
    /// `more` says to; at least one column. Whether it is all done.
    pub fn work(&mut self, mut more: impl FnMut() -> bool) -> bool {
        while let Some(&(zoom, place)) = self.wanted.last() {
            let bins = self.power.len();
            let done = self
                .tiles
                .get(&(zoom, place))
                .map_or(0, |t| t.levels.len() / bins);
            self.spectrum(zoom, place * COLUMNS + done as u64);
            let tile = self.tiles.entry((zoom, place)).or_default();
            let levels = tones(&self.power, self.scale);
            tile.levels.extend(levels.map(|p| {
                let db = 10.0 * p.max(1e-30).log10();
                // Kept between 0 and 240 by the clamp.
                ((db - FLOOR_DB) * 2.0).round().clamp(0.0, 240.0) as u8
            }));
            if done + 1 == COLUMNS as usize {
                self.wanted.pop();
            }
            if !more() {
                break;
            }
        }
        self.wanted.is_empty()
    }

    /// The power of each bin in a column, left in `self.power`.
    fn spectrum(&mut self, zoom: u32, column: u64) {
        let hop = self.hop(zoom);
        let count = SPREAD.min(1 << zoom.min(8));
        let mut total = vec![0.0; self.power.len()];
        for part in 0..count {
            let middle = column * hop + hop * (2 * part as u64 + 1) / (2 * count as u64);
            for (i, w) in self.window.iter().enumerate() {
                // Before the start and past the end is silence.
                let at = (middle + i as u64).checked_sub(self.size as u64 / 2);
                let [l, r] = at.map_or([0.0; 2], |at| self.audio.frame(at as usize));
                self.re[i] = f64::from(l) * w;
                self.im[i] = f64::from(r) * w;
            }
            self.fft.forward(&mut self.re, &mut self.im);
            louder(&self.re, &self.im, &mut self.power);
            total.iter_mut().zip(&self.power).for_each(|(t, p)| *t += p);
        }
        for (p, t) in self.power.iter_mut().zip(&total) {
            *p = t / count as f64;
        }
    }

    /// The column over frame `at`, from `zoom` or the nearest further one
    /// kept, and whether it is the one asked for.
    fn column(&self, zoom: u32, at: u64) -> Option<(&[u8], bool)> {
        let bins = self.power.len();
        (zoom..=FURTHEST).find_map(|z| {
            let column = at / self.hop(z);
            let tile = self.tiles.get(&(z, column / COLUMNS))?;
            let from = (column % COLUMNS) as usize * bins;
            Some((tile.levels.get(from..from + bins)?, z == zoom))
        })
    }

    fn row(&self, view: &View, y: usize) -> Row {
        let (low, high) = (
            view.scale.forward(view.low_hz),
            view.scale.forward(view.high_hz),
        );
        let bin = |up: f64| {
            let hz = view
                .scale
                .back(low + (high - low) * up / view.height as f64);
            hz * self.size as f64 / f64::from(self.audio.rate())
        };
        let up = (view.height - 1 - y) as f64;
        let (a, b, top) = (bin(up), bin(up + 1.0), self.size / 2);
        if a > top as f64 {
            Row::Above
        } else if a.ceil() <= b.floor() {
            // Every bin is in some row, so none is only ever drawn between.
            Row::Over(a.ceil() as usize, (b.floor() as usize).min(top))
        } else {
            let middle = ((a + b) / 2.0).min(top as f64);
            Row::Between(middle as usize, middle.fract())
        }
    }

    /// `view` as far as it has been worked out.
    pub fn picture(&self, view: &View) -> Picture {
        let mut picture = Picture {
            width: view.width,
            height: view.height,
            levels: vec![0; view.width * view.height],
            missing: 0,
        };
        let Some(step) = view.step() else {
            return picture;
        };
        let zoom = self.zoom(step);
        let rows: Vec<Row> = (0..view.height).map(|y| self.row(view, y)).collect();
        for x in 0..view.width {
            let at = view.from + (x as f64 + 0.5) * step;
            if at < 0.0 || at >= self.audio.frames() as f64 {
                continue;
            }
            let found = self.column(zoom, at as u64);
            if !matches!(found, Some((_, true))) {
                picture.missing += 1;
            }
            let Some((bins, _)) = found else {
                continue;
            };
            for (y, row) in rows.iter().enumerate() {
                picture.levels[y * view.width + x] = match *row {
                    Row::Over(a, b) => bins[a.min(b)..=b].iter().copied().max().unwrap_or(0),
                    Row::Between(a, t) => {
                        let next = bins[(a + 1).min(bins.len() - 1)];
                        let (low, high) = (f64::from(bins[a]), f64::from(next));
                        (low + (high - low) * t).round() as u8
                    }
                    Row::Above => 0,
                };
            }
        }
        picture
    }
}

#[cfg(test)]
#[path = "spectrogram_tests.rs"]
mod tests;
