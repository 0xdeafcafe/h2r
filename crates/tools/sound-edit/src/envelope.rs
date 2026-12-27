//! Volume lines and fades: how loud a clip, a track or the mix is at each
//! frame.
use std::f64::consts::{FRAC_PI_2, PI};

use serde::{Deserialize, Serialize};

use crate::edit::MAX_GAIN_DB;

/// A level at or below this is silence, not a quiet sound.
pub const SILENT_DB: f64 = -96.0;

/// The factor `db` stands for; 0 from [`SILENT_DB`] down.
pub fn gain_of(db: f64) -> f64 {
    if db <= SILENT_DB {
        0.0
    } else {
        10f64.powf(db / 20.0)
    }
}

/// How a fade climbs from silence (0) to full (1).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    #[default]
    Linear,
    /// Constant power across a crossfade of two unlike sounds.
    EqualPower,
    /// Flat at both ends.
    Smooth,
    /// Slow to leave silence.
    Slow,
    /// Quick to leave silence.
    Fast,
}

impl Shape {
    pub const ALL: [Shape; 5] = [
        Shape::Linear,
        Shape::EqualPower,
        Shape::Smooth,
        Shape::Slow,
        Shape::Fast,
    ];

    /// The factor `t` of the way up, `t` from 0 to 1.
    pub fn at(self, t: f64) -> f64 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Shape::Linear => t,
            Shape::EqualPower => (t * FRAC_PI_2).sin(),
            Shape::Smooth => 0.5 - 0.5 * (PI * t).cos(),
            Shape::Slow => t * t,
            Shape::Fast => t * (2.0 - t),
        }
    }

    /// The shape of the other side of a crossfade: with it the two factors
    /// add to 1 throughout (their squares do, for `EqualPower`).
    pub fn partner(self) -> Shape {
        match self {
            Shape::Slow => Shape::Fast,
            Shape::Fast => Shape::Slow,
            other => other,
        }
    }
}

/// A fade over `len` frames at one end of a clip. One longer than the clip
/// covers the clip.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fade {
    pub len: u64,
    #[serde(default)]
    pub shape: Shape,
}

impl Fade {
    pub fn new(len: u64, shape: Shape) -> Self {
        Fade { len, shape }
    }

    pub fn is_none(&self) -> bool {
        self.len == 0
    }

    /// The factor `i` frames in from the silent end of a clip of `frames`.
    /// Taken mid frame, so the two sides of a crossfade mirror each other.
    pub fn gain(&self, i: u64, frames: u64) -> f64 {
        let n = self.len.min(frames);
        if i >= n {
            1.0
        } else {
            self.shape.at((i as f64 + 0.5) / n as f64)
        }
    }
}

/// A point of a volume line.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point {
    pub at: u64,
    pub db: f64,
}

/// A volume line: straight in decibels between its points, level before the
/// first and after the last, 0 dB with none.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Envelope {
    points: Vec<Point>,
}

impl Envelope {
    pub fn points(&self) -> &[Point] {
        &self.points
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// Put a point at `at`, in place of the one there.
    pub fn set(&mut self, at: u64, db: f64) {
        match self.points.binary_search_by_key(&at, |p| p.at) {
            Ok(i) => self.points[i].db = db,
            Err(i) => self.points.insert(i, Point { at, db }),
        }
    }

    pub fn remove(&mut self, at: u64) -> Result<(), String> {
        let i = self
            .points
            .binary_search_by_key(&at, |p| p.at)
            .map_err(|_| format!("no point at {at}"))?;
        self.points.remove(i);
        Ok(())
    }

    /// Drag the point at `from` to `to`, `db`.
    pub fn shift(&mut self, from: u64, to: u64, db: f64) -> Result<(), String> {
        self.remove(from)?;
        self.set(to, db);
        Ok(())
    }

    /// Drag points, by their place in the line, to where `to` has them, none
    /// past frame `end`. One stops short of the next that stays, so no
    /// point passes another and each keeps its place.
    pub fn drag(&mut self, to: &[(usize, Point)], end: u64) -> Result<(), String> {
        let mut points = self.points.clone();
        let mut moved = vec![false; points.len()];
        for (i, p) in to {
            let point = points.get_mut(*i).ok_or_else(|| format!("no point {i}"))?;
            let db = p.db.clamp(SILENT_DB, MAX_GAIN_DB);
            *point = Point {
                at: p.at.min(end),
                db,
            };
            moved[*i] = true;
        }
        for i in (0..points.len()).filter(|i| moved[*i]) {
            let least = i.checked_sub(1).map_or(0, |j| points[j].at + 1);
            points[i].at = points[i].at.max(least);
        }
        for i in (0..points.len()).rev().filter(|i| moved[*i]) {
            let most = points.get(i + 1).map_or(end, |p| p.at.saturating_sub(1));
            points[i].at = points[i].at.min(most);
        }
        self.points = points;
        Ok(())
    }

    /// Take points away, by their place in the line.
    pub fn remove_all(&mut self, places: &[usize]) -> Result<(), String> {
        if let Some(i) = places.iter().find(|i| **i >= self.points.len()) {
            return Err(format!("no point {i}"));
        }
        let mut i = 0;
        self.points.retain(|_| {
            i += 1;
            !places.contains(&(i - 1))
        });
        Ok(())
    }

    pub fn clear(&mut self) {
        self.points.clear();
    }

    /// The level at frame `at`.
    pub fn db_at(&self, at: u64) -> f64 {
        let i = self.points.partition_point(|p| p.at <= at);
        match (i.checked_sub(1).map(|j| self.points[j]), self.points.get(i)) {
            (None, None) => 0.0,
            (Some(a), None) => a.db,
            (None, Some(b)) => b.db,
            (Some(a), Some(b)) => {
                let t = (at - a.at) as f64 / (b.at - a.at) as f64;
                a.db + (b.db - a.db) * t
            }
        }
    }

    /// Multiply `gains` by the line, `gains[0]` being frame `from`.
    pub fn apply(&self, from: u64, gains: &mut [f64]) {
        let mut i = 0;
        while i < gains.len() {
            let at = from + i as u64;
            let next = self.points.partition_point(|p| p.at <= at);
            // Up to the next point the line is one straight piece.
            let left = gains.len() - i;
            let run = match self.points.get(next) {
                Some(p) => usize::try_from(p.at - at).unwrap_or(usize::MAX).min(left),
                None => left,
            };
            let level = next == 0
                || next == self.points.len()
                || self.points[next - 1].db == self.points[next].db;
            if level {
                let k = gain_of(self.db_at(at));
                gains[i..i + run].iter_mut().for_each(|g| *g *= k);
            } else {
                let (a, b) = (self.points[next - 1], self.points[next]);
                let step = (b.db - a.db) / (b.at - a.at) as f64;
                for (j, g) in gains[i..i + run].iter_mut().enumerate() {
                    *g *= gain_of(a.db + step * (at + j as u64 - a.at) as f64);
                }
            }
            i += run;
        }
    }

    /// The line from `a` up to `b`, `a` becoming frame 0.
    pub fn part(&self, a: u64, b: u64) -> Envelope {
        if self.points.is_empty() {
            return Envelope::default();
        }
        let mut out = Envelope::default();
        out.set(0, self.db_at(a));
        for p in self.points.iter().filter(|p| p.at > a && p.at < b) {
            out.set(p.at - a, p.db);
        }
        out.set(b.saturating_sub(a), self.db_at(b));
        out
    }

    /// Time from `from` up to `to` is gone.
    pub fn close(&mut self, from: u64, to: u64) {
        for p in std::mem::take(&mut self.points) {
            if p.at <= from {
                self.set(p.at, p.db);
            } else if p.at >= to {
                self.set(p.at - (to - from), p.db);
            }
        }
    }

    /// `len` frames of new time at `at`.
    pub fn open(&mut self, at: u64, len: u64) {
        for p in self.points.iter_mut().filter(|p| p.at >= at) {
            p.at += len;
        }
    }

    pub fn check(&self) -> Result<(), String> {
        if self.points.windows(2).any(|w| w[0].at >= w[1].at) {
            return Err("volume points are out of order".into());
        }
        match self
            .points
            .iter()
            .find(|p| !(p.db.is_finite() && p.db <= MAX_GAIN_DB))
        {
            Some(p) => Err(format!(
                "volume point {} dB: at most {MAX_GAIN_DB} dB",
                p.db
            )),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
#[path = "envelope_tests.rs"]
mod tests;
