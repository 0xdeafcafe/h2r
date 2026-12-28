//! Cut, copy, paste, split, trim, move, crossfade and ripple.
use std::collections::{BTreeMap, BTreeSet};

use super::{Clip, Project, Source, Track, scale};
use crate::envelope::{Fade, Shape};

/// What moves up when time is taken out or put in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Ripple {
    /// Nothing: a cut leaves a gap, a paste plays with what is there.
    #[default]
    Off,
    /// What is later on the edited tracks, their volume lines included. When
    /// no other track has a clip that is all there is, and it goes as
    /// [`Self::All`].
    Tracks,
    /// Every track, the markers, the loop points and the mix's volume line.
    /// On a track that is not edited whole clips move and none is cut.
    All,
}

/// One end of a clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Start,
    End,
}

/// A range of time on some tracks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub from: u64,
    pub to: u64,
    /// Track ids.
    pub tracks: Vec<u64>,
}

/// Clips taken by a cut or a copy, with what they need to be pasted into
/// another project.
#[derive(Debug, Clone, PartialEq)]
pub struct Clipboard {
    rate: u32,
    /// The length of the selection, gaps at its ends included.
    len: u64,
    /// One row for each selected track, from the top.
    rows: Vec<Vec<Clip>>,
    sources: BTreeMap<String, Source>,
}

impl Clipboard {
    pub fn frames(&self) -> u64 {
        self.len
    }

    pub fn rows(&self) -> &[Vec<Clip>] {
        &self.rows
    }

    /// The sources its clips play: another project's pool needs them.
    pub fn sources(&self) -> impl Iterator<Item = &str> {
        self.sources.keys().map(String::as_str)
    }
}

/// Where `at` is once the time from `from` up to `to` is gone.
fn closed(at: u64, from: u64, to: u64) -> u64 {
    if at >= to {
        at - (to - from)
    } else {
        at.min(from)
    }
}

impl Project {
    /// The rows of `sel`, from the top.
    pub(super) fn rows_of(&self, sel: &Selection) -> Result<Vec<usize>, String> {
        if sel.from >= sel.to {
            return Err("the selection is empty".into());
        }
        let mut rows = sel
            .tracks
            .iter()
            .map(|&id| self.row(id))
            .collect::<Result<Vec<_>, _>>()?;
        rows.sort_unstable();
        rows.dedup();
        if rows.is_empty() {
            return Err("no track is selected".into());
        }
        Ok(rows)
    }

    /// Take the time from `from` up to `to` off a row: the pieces that were
    /// there, placed from the start of the range.
    fn lift(&mut self, row: usize, from: u64, to: u64) -> Vec<Clip> {
        let (mut kept, mut lifted) = (Vec::new(), Vec::new());
        for clip in std::mem::take(&mut self.tracks[row].clips) {
            let (at, end) = (clip.at, clip.end());
            let (a, b) = (at.max(from), end.min(to));
            if a >= b {
                kept.push(clip);
                continue;
            }
            let mut piece = clip.part(a - at, b - at);
            piece.at = a - from;
            lifted.push(piece);
            if at < from {
                kept.push(clip.part(0, from - at));
            }
            if end > to {
                let mut rest = clip.part(to - at, end - at);
                if at < from {
                    rest.id = self.id();
                }
                kept.push(rest);
            }
        }
        self.tracks[row].clips = kept;
        lifted
    }

    /// Whether `ripple` moves row `row` when `edited` are edited.
    fn moves(ripple: Ripple, edited: &[usize], row: usize) -> bool {
        match ripple {
            Ripple::Off => false,
            Ripple::Tracks => edited.contains(&row),
            Ripple::All => true,
        }
    }

    /// Whether all there is moves, and what is marked in it with it.
    fn moves_all(&self, ripple: Ripple, edited: &[usize]) -> bool {
        let moves = |(row, track): (usize, &Track)| {
            track.clips.is_empty() || Self::moves(ripple, edited, row)
        };
        ripple != Ripple::Off && self.tracks.iter().enumerate().all(moves)
    }

    /// The time from `from` up to `to` is gone: what is later moves up.
    pub(super) fn close(&mut self, edited: &[usize], from: u64, to: u64, ripple: Ripple) {
        let all = self.moves_all(ripple, edited);
        for (row, track) in self.tracks.iter_mut().enumerate() {
            if Self::moves(ripple, edited, row) {
                for clip in track.clips.iter_mut().filter(|c| c.at >= to) {
                    clip.at -= to - from;
                }
                track.volume.close(from, to);
            }
        }
        if all {
            for mark in &mut self.marks {
                mark.from = closed(mark.from, from, to);
                mark.to = closed(mark.to, from, to);
            }
            self.loop_points = self.loop_points.and_then(|mut l| {
                l.from = closed(l.from, from, to);
                l.to = closed(l.to, from, to);
                (l.from < l.to).then_some(l)
            });
            self.volume.close(from, to);
        }
    }

    /// `len` frames of new time at `at`: what starts there or later moves
    /// down.
    pub(super) fn open(&mut self, edited: &[usize], at: u64, len: u64, ripple: Ripple) {
        let all = self.moves_all(ripple, edited);
        for (row, track) in self.tracks.iter_mut().enumerate() {
            if Self::moves(ripple, edited, row) {
                for clip in track.clips.iter_mut().filter(|c| c.at >= at) {
                    clip.at += len;
                }
                track.volume.open(at, len);
            }
        }
        if all {
            let later = |v: u64| if v >= at { v + len } else { v };
            for mark in &mut self.marks {
                if mark.from >= at || mark.to != at {
                    mark.to = later(mark.to);
                }
                mark.from = later(mark.from);
            }
            if let Some(l) = &mut self.loop_points {
                l.from = later(l.from);
                l.to = later(l.to);
            }
            self.volume.open(at, len);
        }
    }

    /// The selection, left where it is.
    pub fn copy(&self, sel: &Selection) -> Result<Clipboard, String> {
        self.clone().cut(sel, Ripple::Off)
    }

    /// The selection, taken off its tracks.
    pub fn cut(&mut self, sel: &Selection, ripple: Ripple) -> Result<Clipboard, String> {
        let rows = self.rows_of(sel)?;
        let taken: Vec<Vec<Clip>> = rows
            .iter()
            .map(|&r| self.lift(r, sel.from, sel.to))
            .collect();
        self.close(&rows, sel.from, sel.to, ripple);
        self.tidy();
        // What a noise removal learned from goes along with the clip.
        let mut sources = BTreeMap::new();
        for clip in taken.iter().flatten() {
            let learned = clip.effects.samples().map(|r| &r.source);
            for key in std::iter::once(&clip.source).chain(learned) {
                if let Some(s) = self.sources.get(key) {
                    sources.insert(key.clone(), s.clone());
                }
            }
        }
        Ok(Clipboard {
            rate: self.rate,
            len: sel.to - sel.from,
            rows: taken,
            sources,
        })
    }

    /// Take the selection off its tracks and forget it.
    pub fn delete(&mut self, sel: &Selection, ripple: Ripple) -> Result<(), String> {
        self.cut(sel, ripple).map(|_| ())
    }

    /// Keep only the selection of its tracks.
    pub fn trim_to(&mut self, sel: &Selection) -> Result<(), String> {
        for row in self.rows_of(sel)? {
            let mut kept = self.lift(row, sel.from, sel.to);
            kept.iter_mut().for_each(|c| c.at += sel.from);
            self.tracks[row].clips = kept;
        }
        self.tidy();
        Ok(())
    }

    /// Put `clips` at `at`, its first row on `track` (the first by
    /// default) and the others on the tracks under it, made if there are
    /// too few. With a ripple the tracks are split at `at` and make room;
    /// without, what is there plays too. The new clips' ids.
    pub fn paste(
        &mut self,
        clips: &Clipboard,
        at: u64,
        track: Option<u64>,
        ripple: Ripple,
    ) -> Result<Vec<u64>, String> {
        if clips.rate != self.rate {
            return Err(format!(
                "copied at {} Hz, this project is at {}",
                clips.rate, self.rate
            ));
        }
        if let Some((key, _)) = clips
            .sources
            .iter()
            .find(|(key, s)| self.sources.get(*key).is_some_and(|have| have != *s))
        {
            return Err(format!("{key} is another sound in this project"));
        }
        let first = match track {
            Some(id) => self.row(id)?,
            None => 0,
        };
        for (key, source) in &clips.sources {
            self.sources
                .entry(key.clone())
                .or_insert_with(|| source.clone());
        }
        while self.tracks.len() < first + clips.rows.len() {
            let name = format!("Track {}", self.tracks.len() + 1);
            self.add_track(&name);
        }
        let rows: Vec<usize> = (first..first + clips.rows.len()).collect();
        if ripple != Ripple::Off {
            for &row in &rows {
                self.split_row(row, at);
            }
            self.open(&rows, at, clips.len, ripple);
        }
        let mut ids = Vec::new();
        for (&row, clips) in rows.iter().zip(&clips.rows) {
            for clip in clips {
                let id = self.id();
                self.tracks[row].clips.push(Clip {
                    id,
                    at: clip.at + at,
                    ..clip.clone()
                });
                ids.push(id);
            }
        }
        self.tidy();
        Ok(ids)
    }

    /// Cut the clip in two at `at`: the id of the second part, which plays
    /// on from the first. A fade that `at` falls in ends there.
    pub fn split(&mut self, clip: u64, at: u64) -> Result<u64, String> {
        let (t, c) = self.place(clip)?;
        let whole = self.tracks[t].clips[c].clone();
        if at <= whole.at || at >= whole.end() {
            return Err(format!("{at} is not inside clip {clip}"));
        }
        let cut = at - whole.at;
        let id = self.id();
        self.tracks[t].clips[c] = whole.part(0, cut);
        self.tracks[t].clips.push(Clip {
            id,
            ..whole.part(cut, whole.frames())
        });
        self.tidy();
        Ok(id)
    }

    fn split_row(&mut self, row: usize, at: u64) {
        let across: Vec<u64> = self.tracks[row]
            .clips
            .iter()
            .filter(|c| c.at < at && at < c.end())
            .map(|c| c.id)
            .collect();
        for id in across {
            // Each is across `at`, so each splits.
            let _ = self.split(id, at);
        }
    }

    /// Split every clip of `tracks` that is across `at`.
    pub fn split_tracks(&mut self, tracks: &[u64], at: u64) -> Result<(), String> {
        for &id in tracks {
            let row = self.row(id)?;
            self.split_row(row, at);
        }
        Ok(())
    }

    /// Drag one end of a clip to `to`, inwards or out as far as its source
    /// has sound. Where the end is now. With a ripple the clip's start stays
    /// put and what is later follows its end.
    pub fn trim(&mut self, clip: u64, edge: Edge, to: u64, ripple: Ripple) -> Result<u64, String> {
        let (t, c) = self.place(clip)?;
        let old = self.tracks[t].clips[c].clone();
        let (at, end, frames) = (old.at, old.end(), old.frames());
        let source = self.sources.get(&old.source).map_or(0, |s| s.frames);
        // The sound the source has past each end of the clip, on the track.
        let (mut before, mut after) = (old.from, source.saturating_sub(old.from + old.len));
        if old.effects.reversed() {
            std::mem::swap(&mut before, &mut after);
        }
        let mut new = match edge {
            Edge::Start if to >= end => return Err("the clip would be empty".into()),
            Edge::End if to <= at => return Err("the clip would be empty".into()),
            Edge::Start if to >= at => old.part(to - at, frames),
            Edge::End if to <= end => old.part(0, to - at),
            Edge::Start => {
                let room = scale(before, frames, old.len);
                let by = (at - to).min(room);
                let more = scale(by, old.len, frames).min(before);
                let mut new = old.clone();
                new.at = at - by;
                new.len += more;
                if !old.effects.reversed() {
                    new.from -= more;
                }
                new.volume.open(0, by);
                new
            }
            Edge::End => {
                let more = scale(to - end, old.len, frames).min(after);
                let mut new = old.clone();
                new.len += more;
                if old.effects.reversed() {
                    new.from -= more;
                }
                new
            }
        };
        // A handle keeps its fade.
        new.fade_in = old.fade_in;
        new.fade_out = old.fade_out;
        let row = [t];
        let place = match edge {
            Edge::Start => new.at,
            Edge::End => new.end(),
        };
        let was = match edge {
            Edge::Start => at,
            Edge::End => end,
        };
        if ripple == Ripple::Off || place == was {
            self.tracks[t].clips[c] = new;
        } else {
            let now = new.frames();
            if edge == Edge::Start {
                new.at = at;
            }
            // The clip is out of the way while the others move.
            self.tracks[t].clips.remove(c);
            // The time goes in or out at the end that was dragged.
            if now >= frames {
                self.open(&row, was, now - frames, ripple);
            } else if edge == Edge::Start {
                self.close(&row, at, at + (frames - now), ripple);
            } else {
                self.close(&row, end - (frames - now), end, ripple);
            }
            self.tracks[t].clips.push(new);
        }
        self.tidy();
        Ok(if ripple != Ripple::Off && edge == Edge::Start {
            at
        } else {
            place
        })
    }

    /// Move `clips` together by `by` frames (never before the start) and
    /// `rows` tracks down. With a ripple, everything later than the first of
    /// them on their tracks (or on every track) goes too, and they stay on
    /// their tracks. How far they went.
    pub fn move_clips(
        &mut self,
        clips: &[u64],
        by: i64,
        rows: i64,
        ripple: Ripple,
    ) -> Result<i64, String> {
        let clips: BTreeSet<u64> = clips.iter().copied().collect();
        let mut placed = Vec::new();
        for &id in &clips {
            placed.push(self.place(id)?);
        }
        let Some(first) = placed
            .iter()
            .map(|&(t, c)| self.tracks[t].clips[c].at)
            .min()
        else {
            return Err("no clip is selected".into());
        };
        if ripple != Ripple::Off {
            if rows != 0 {
                return Err("a move that ripples stays on its tracks".into());
            }
            let edited: Vec<usize> = placed.iter().map(|&(t, _)| t).collect();
            let by = by.max(-i64::try_from(first).unwrap_or(i64::MAX));
            if by >= 0 {
                self.open(&edited, first, by.unsigned_abs(), ripple);
            } else {
                self.close(&edited, first - by.unsigned_abs(), first, ripple);
            }
            self.tidy();
            return Ok(by);
        }
        let by = by.max(-i64::try_from(first).unwrap_or(i64::MAX));
        let mut targets = Vec::new();
        for &(t, _) in &placed {
            let to = t as i64 + rows;
            if to < 0 || to >= self.tracks.len() as i64 {
                return Err(format!("track {} has no track {rows} away", t + 1));
            }
            targets.push(to as usize);
        }
        for &id in &clips {
            let clip = self.clip(id)?;
            if clip.at.saturating_add_signed(by).checked_add(clip.frames()).is_none() {
                return Err("a clip would end outside the timeline".into());
            }
        }
        self.move_labels_with_clips(|id, _| if clips.contains(&id) { i128::from(by) } else { 0 });
        for (&id, to) in clips.iter().zip(targets) {
            let mut clip = self.remove_clip(id)?;
            clip.at = clip.at.saturating_add_signed(by);
            self.tracks[to].clips.push(clip);
        }
        self.tidy();
        Ok(by)
    }

    /// Fade `left` into `right`, two clips of one track that overlap or
    /// meet. Where they overlap is the crossfade; where they only meet, each
    /// is drawn out over the join to make one of `frames`, as far as their
    /// sources go. Its length.
    pub fn crossfade(
        &mut self,
        left: u64,
        right: u64,
        frames: u64,
        shape: Shape,
    ) -> Result<u64, String> {
        let mut next = self.clone();
        let ((t, _), (u, _)) = (next.place(left)?, next.place(right)?);
        if t != u || left == right {
            return Err("a crossfade is between two clips of one track".into());
        }
        let ends = |p: &Project| -> Result<(u64, u64, u64, u64), String> {
            let (l, r) = (p.clip(left)?, p.clip(right)?);
            Ok((l.at, l.end(), r.at, r.end()))
        };
        let (l_at, l_end, r_at, r_end) = ends(&next)?;
        if l_at > r_at || l_end >= r_end {
            return Err("the first clip must start and end before the second does".into());
        }
        if l_end < r_at {
            return Err("there is a gap between the clips".into());
        }
        if l_end == r_at {
            let half = frames / 2;
            next.trim(left, Edge::End, l_end + half, Ripple::Off)?;
            next.trim(
                right,
                Edge::Start,
                r_at.saturating_sub(frames - half),
                Ripple::Off,
            )?;
        }
        let (l_at, l_end, r_at, r_end) = ends(&next)?;
        let over = l_end.saturating_sub(r_at);
        if over == 0 {
            return Err("neither clip has sound past the join".into());
        }
        if l_at > r_at || l_end >= r_end {
            return Err(format!(
                "a crossfade of {frames} frames is longer than the clips"
            ));
        }
        next.clip_mut(left)?.fade_out = Fade::new(over, shape.partner());
        next.clip_mut(right)?.fade_in = Fade::new(over, shape);
        *self = next;
        Ok(over)
    }
}
