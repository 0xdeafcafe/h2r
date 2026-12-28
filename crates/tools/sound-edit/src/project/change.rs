//! What an editor does to a stretch of time or to some clips: volume, fades,
//! level, pitch, length, reverse and crossfade. A clip partly in a stretch is
//! split at its edges first, so the rest of it stays as it was; a fade at its
//! own start or end leaves it whole.
use super::ops::{Clipboard, Ripple, Selection};
use super::{Clip, Project};
use crate::edit::MAX_GAIN_DB;
use crate::envelope::{Envelope, Fade, SILENT_DB, Shape};
use crate::fx::{Chain, Effect};

/// Points a fade over several clips is drawn with on each of them.
const FADE_POINTS: u64 = 16;

/// What an edit is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum On {
    Range(Selection),
    Clips(Vec<u64>),
}

/// An edit of what it is on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change {
    /// Louder or quieter.
    Volume { db: f64 },
    FadeIn { shape: Shape },
    FadeOut { shape: Shape },
    /// Each clip's loudest sample at `dbfs`.
    Level { dbfs: f64 },
    /// Higher or lower, the same length.
    Pitch { semitones: f64 },
    /// `percent` of its length, the same pitch. What is later on the track
    /// goes with its end.
    Stretch { percent: f64 },
    Reverse,
}

/// The last effect of `chain` when it is on and `same`, changed by `with`;
/// a new one at the end when it is not. `None` takes it away.
fn last_or_new(chain: &mut Chain, same: impl Fn(&Effect) -> bool, with: impl Fn(Option<&Effect>) -> Option<Effect>) {
    let had = chain.slots.last().filter(|s| s.on && same(&s.effect)).map(|s| s.effect.clone());
    if had.is_some() {
        chain.slots.pop();
    }
    if let Some(effect) = with(had.as_ref()) {
        chain.slots.push(crate::fx::Slot { on: true, effect });
    }
}

fn db(gain: f64) -> f64 {
    if gain <= 0.0 { SILENT_DB } else { (20.0 * gain.log10()).max(SILENT_DB) }
}

impl Clip {
    fn change(&mut self, change: Change) {
        match change {
            Change::Volume { db } => self.gain_db += db,
            Change::Level { dbfs } => {
                self.gain_db = 0.0;
                last_or_new(&mut self.effects, |e| matches!(e, Effect::NormalisePeak { .. }), |_| Some(Effect::NormalisePeak { dbfs }));
            }
            Change::Pitch { semitones } => last_or_new(
                &mut self.effects,
                |e| matches!(e, Effect::Pitch { .. }),
                |had| {
                    let was = if let Some(Effect::Pitch { semitones }) = had { *semitones } else { 0.0 };
                    let semitones = was + semitones;
                    (semitones != 0.0).then_some(Effect::Pitch { semitones })
                },
            ),
            Change::Stretch { percent } => {
                let was = self.frames();
                last_or_new(
                    &mut self.effects,
                    |e| matches!(e, Effect::Speed { .. }),
                    |had| {
                        let was = if let Some(Effect::Speed { factor }) = had { *factor } else { 1.0 };
                        let factor = was * 100.0 / percent;
                        ((factor - 1.0).abs() > 1e-9).then_some(Effect::Speed { factor })
                    },
                );
                // Its fades and its volume line stretch with it.
                let now = self.frames();
                let along = |v: u64| super::scale(v, now, was);
                self.fade_in.len = along(self.fade_in.len);
                self.fade_out.len = along(self.fade_out.len);
                self.volume = redrawn(&self.volume, along);
            }
            Change::Reverse => {
                last_or_new(&mut self.effects, |e| *e == Effect::Reverse, |had| had.is_none().then_some(Effect::Reverse));
                std::mem::swap(&mut self.fade_in, &mut self.fade_out);
                let frames = self.frames();
                self.volume = redrawn(&self.volume, |at| frames.saturating_sub(at));
            }
            Change::FadeIn { shape } => self.fade_in = Fade::new(self.frames(), shape),
            Change::FadeOut { shape } => self.fade_out = Fade::new(self.frames(), shape),
        }
    }

    /// The part from `a` to `b` of a fade `long` frames long, on its volume
    /// line.
    fn fade_part(&mut self, a: u64, long: u64, shape: Shape, out: bool) {
        let frames = self.frames();
        let was = std::mem::take(&mut self.volume);
        let even = (0..=FADE_POINTS).map(|n| frames * n / FADE_POINTS);
        for at in even.chain(was.points().iter().map(|p| p.at.min(frames))) {
            let t = (a + at) as f64 / long.max(1) as f64;
            let gain = shape.at(if out { 1.0 - t } else { t });
            self.volume.set(at, (was.db_at(at) + db(gain)).max(SILENT_DB));
        }
    }
}

fn redrawn(line: &Envelope, to: impl Fn(u64) -> u64) -> Envelope {
    let mut out = Envelope::default();
    for p in line.points() {
        out.set(to(p.at), p.db);
    }
    out
}

impl Project {
    /// The clips of each row of `sel` that are inside it, once those across
    /// an edge of it are split there.
    fn apart(&mut self, sel: &Selection) -> Result<Vec<Vec<u64>>, String> {
        let rows = self.rows_of(sel)?;
        self.split_tracks(&sel.tracks, sel.from)?;
        self.split_tracks(&sel.tracks, sel.to)?;
        let inside = |c: &&Clip| c.at >= sel.from && c.end() <= sel.to;
        Ok(rows.iter().map(|&r| self.tracks[r].clips.iter().filter(inside).map(|c| c.id).collect()).collect())
    }

    /// A fade in from where a clip starts, or out to where it ends, is that
    /// clip's own fade: it stays one clip. The clips it is on now, or `None`
    /// when a row of `sel` has more there or the fade is further in.
    fn fade_at_end(&mut self, sel: &Selection, change: Change) -> Result<Option<Vec<u64>>, String> {
        let long = sel.to.saturating_sub(sel.from);
        let mut on = Vec::new();
        for row in self.rows_of(sel)? {
            let mut there = self.tracks[row].clips.iter().filter(|c| c.at < sel.to && c.end() > sel.from);
            let Some(clip) = there.next() else { continue };
            let room = clip.frames().saturating_sub(long);
            let own = match change {
                Change::FadeIn { .. } => clip.at == sel.from && clip.end() > sel.to && clip.fade_out.len <= room,
                Change::FadeOut { .. } => clip.end() == sel.to && clip.at < sel.from && clip.fade_in.len <= room,
                _ => false,
            };
            if !own || there.next().is_some() {
                return Ok(None);
            }
            on.push(clip.id);
        }
        for &id in &on {
            let clip = self.clip_mut(id)?;
            match change {
                Change::FadeIn { shape } => clip.fade_in = Fade::new(long, shape),
                Change::FadeOut { shape } => clip.fade_out = Fade::new(long, shape),
                _ => {}
            }
        }
        Ok((!on.is_empty()).then_some(on))
    }

    /// Does `change` to what it is `on`. The clips it changed.
    pub fn change(&mut self, on: &On, change: Change) -> Result<Vec<u64>, String> {
        change.check()?;
        if let On::Range(sel) = on
            && let Some(ids) = self.fade_at_end(sel, change)?
        {
            return Ok(ids);
        }
        let (rows, sel) = match on {
            On::Range(sel) => (self.apart(sel)?, Some(sel)),
            // Each by itself, on its own row.
            On::Clips(ids) => {
                for &id in ids {
                    self.clip(id)?;
                }
                let ids: std::collections::BTreeSet<u64> = ids.iter().copied().collect();
                (ids.into_iter().map(|id| vec![id]).collect(), None)
            }
        };
        let all: Vec<u64> = rows.iter().flatten().copied().collect();
        if all.is_empty() {
            return Err("there is no sound there".into());
        }
        for row in &rows {
            // A fade is one line over every clip of the stretch.
            let fade = match change {
                Change::FadeIn { shape } => Some((shape, false)),
                Change::FadeOut { shape } => Some((shape, true)),
                _ => None,
            };
            if let (Some((shape, out)), Some(sel)) = (fade, sel)
                && !self.fills(row, sel)
            {
                for &id in row {
                    let clip = self.clip_mut(id)?;
                    let a = clip.at - sel.from;
                    clip.fade_part(a, sel.to - sel.from, shape, out);
                }
                continue;
            }
            for &id in row {
                self.change_one(id, change)?;
                if let (Change::Reverse, Some(sel)) = (change, sel) {
                    let clip = self.clip_mut(id)?;
                    clip.at = sel.from + (sel.to - clip.end());
                }
            }
        }
        self.tidy();
        Ok(all)
    }

    /// Whether one clip is all of `sel` on its row.
    fn fills(&self, row: &[u64], sel: &Selection) -> bool {
        matches!(row, [one] if self.clip(*one).is_ok_and(|c| c.at == sel.from && c.end() == sel.to))
    }

    fn change_one(&mut self, id: u64, change: Change) -> Result<(), String> {
        let (t, c) = self.place(id)?;
        let track = &mut self.tracks[t];
        let start = track.clips[c].at;
        let was = track.clips[c].end();
        track.clips[c].change(change);
        track.clips[c].check(&self.sources)?;
        let now = track.clips[c].end();
        if now != was {
            for later in track.clips.iter_mut().filter(|l| l.id != id && l.at >= was) {
                later.at = later.at - was + now;
            }
            if now > was {
                track.volume.open(was, now - was);
            } else {
                track.volume.close(now, was);
            }
            self.stretch_labels(t, start, was, now);
        }
        Ok(())
    }

    /// Takes `on` off its tracks, and closes up what is after it as
    /// `ripple` says.
    pub fn take_out(&mut self, on: &On, ripple: Ripple) -> Result<(), String> {
        let ids = match on {
            On::Range(sel) => return self.delete(sel, ripple),
            On::Clips(ids) => ids,
        };
        if ids.is_empty() {
            return Err("no clip is selected".into());
        }
        for &id in ids {
            let (t, _) = self.place(id)?;
            let clip = self.remove_clip(id)?;
            self.close(&[t], clip.at, clip.end(), ripple);
        }
        self.tidy();
        Ok(())
    }

    /// A copy of what is `on`, left where it is.
    pub fn copy_on(&self, on: &On) -> Result<Clipboard, String> {
        match on {
            On::Range(sel) => self.copy(sel),
            On::Clips(ids) => {
                let sel = self.span_of(ids)?;
                // The others on those tracks are not copied.
                let mut only = self.clone();
                for track in &mut only.tracks {
                    track.clips.retain(|c| ids.contains(&c.id));
                }
                only.copy(&sel)
            }
        }
    }

    /// From the first of `clips` to the end of the last, on their tracks.
    pub fn span_of(&self, clips: &[u64]) -> Result<Selection, String> {
        let mut sel = Selection { from: u64::MAX, to: 0, tracks: Vec::new() };
        for &id in clips {
            let (t, c) = self.place(id)?;
            let clip = &self.tracks[t].clips[c];
            sel = Selection { from: sel.from.min(clip.at), to: sel.to.max(clip.end()), ..sel };
            if !sel.tracks.contains(&self.tracks[t].id) {
                sel.tracks.push(self.tracks[t].id);
            }
        }
        if sel.tracks.is_empty() { Err("no clip is selected".into()) } else { Ok(sel) }
    }

    /// Turns the clips that meet or overlap in `on` into one another, over
    /// `frames` for those that only meet. Two that have no more sound than
    /// is heard are drawn together until they overlap. How many joins.
    pub fn fade_across(&mut self, on: &On, frames: u64, shape: Shape) -> Result<usize, String> {
        let pairs: Vec<(u64, u64)> = self
            .tracks
            .iter()
            .flat_map(|t| {
                t.clips.windows(2).filter(|w| {
                    let meet = w[1].at <= w[0].end();
                    meet && match on {
                        On::Clips(ids) => ids.contains(&w[0].id) && ids.contains(&w[1].id),
                        On::Range(s) => s.tracks.contains(&t.id) && w[0].end() >= s.from && w[1].at <= s.to,
                    }
                })
            })
            .map(|w| (w[0].id, w[1].id))
            .collect();
        if pairs.is_empty() {
            return Err("no two clips meet there".into());
        }
        for &(left, right) in &pairs {
            if self.crossfade(left, right, frames, shape).is_ok() {
                continue;
            }
            let (l, r) = (self.clip(left)?, self.clip(right)?);
            let over = frames.min(l.frames() / 2).min(r.frames() / 2);
            let (t, _) = self.place(right)?;
            if over > 0 && l.end() == r.at {
                let from = r.at;
                for later in self.tracks[t].clips.iter_mut().filter(|c| c.at >= from) {
                    later.at -= over;
                }
            }
            self.crossfade(left, right, frames, shape)?;
        }
        Ok(pairs.len())
    }
}

impl Change {
    /// A short name, for a step of undo.
    pub fn name(self) -> &'static str {
        match self {
            Change::Volume { .. } => "Volume",
            Change::FadeIn { .. } => "Fade in",
            Change::FadeOut { .. } => "Fade out",
            Change::Level { .. } => "Even out",
            Change::Pitch { .. } => "Pitch",
            Change::Stretch { .. } => "Stretch",
            Change::Reverse => "Reverse",
        }
    }

    fn check(self) -> Result<(), String> {
        let within = |name: &str, v: f64, lo: f64, hi: f64| {
            if (lo..=hi).contains(&v) { Ok(()) } else { Err(format!("{name} {v}: from {lo} to {hi}")) }
        };
        match self {
            Change::Volume { db } => within("db", db, -MAX_GAIN_DB, MAX_GAIN_DB),
            Change::Level { dbfs } => within("dbfs", dbfs, -MAX_GAIN_DB, 0.0),
            Change::Pitch { semitones } => within("semitones", semitones, -24.0, 24.0),
            Change::Stretch { percent } => within("percent", percent, 25.0, 400.0),
            Change::FadeIn { .. } | Change::FadeOut { .. } | Change::Reverse => Ok(()),
        }
    }
}

#[cfg(test)]
#[path = "change_tests.rs"]
mod tests;
