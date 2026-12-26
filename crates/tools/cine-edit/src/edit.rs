//! Edits of a sequence: clips moved, trimmed, split, cut and pasted, with
//! what is later moving up when asked, and tracks and groups.
//!
//! An edit names clips and tracks by their ids. A locked track refuses a
//! change and doesn't move when others do. Picking a clip of a group picks
//! the group.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::timeline::{Clip, Fade, Kind, Mark, Sequence, Timeline, Track, What};

/// What moves up when time is taken out or put in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ripple {
    /// Nothing: a cut leaves a gap, and a paste lies over what is there.
    #[default]
    Off,
    /// What is later on the edited tracks.
    Tracks,
    /// Every unlocked track, the marks, the work area and a set length. On a
    /// track that isn't edited whole clips move and none is cut.
    All,
}

/// One end of a clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    Start,
    End,
}

/// A range of time on some tracks. A folder stands for all that is in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub from: u32,
    pub to: u32,
    pub tracks: Vec<u64>,
}

/// Clips taken by a cut or a copy.
#[derive(Clone, Debug, PartialEq)]
pub struct Clipboard {
    /// The length of the selection, gaps at its ends included.
    ticks: u32,
    rows: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq)]
struct Row {
    /// The track they came from.
    track: u64,
    kind: Kind,
    /// Timed from the start of the selection.
    clips: Vec<Clip>,
}

impl Clipboard {
    pub fn ticks(&self) -> u32 {
        self.ticks
    }

    pub fn clips(&self) -> impl Iterator<Item = &Clip> {
        self.rows.iter().flat_map(|r| &r.clips)
    }
}

/// A sequence open for edits ([`Timeline::edit`]).
pub struct Edit<'a> {
    s: &'a mut Sequence,
    ids: &'a mut u64,
    /// Every title name in the timeline, in lower case. The map has one
    /// list of them, so a pasted title gets a name of its own.
    titles: BTreeSet<String>,
}

impl Timeline {
    /// Opens a sequence for edits: [`MAIN`](crate::MAIN), or one by name.
    pub fn edit(&mut self, sequence: &str) -> Result<Edit<'_>, String> {
        let mut titles = BTreeSet::new();
        for (_, s) in self.all_sequences() {
            for clip in s.tracks.iter().flat_map(|t| &t.clips) {
                if let What::Title(t) = &clip.what {
                    titles.insert(t.title.to_ascii_lowercase());
                }
            }
        }
        let s = if sequence == crate::MAIN {
            &mut self.main
        } else {
            self.sequences
                .get_mut(sequence)
                .ok_or_else(|| format!("no sequence {sequence:?}"))?
        };
        Ok(Edit {
            s,
            ids: &mut self.next_id,
            titles,
        })
    }
}

/// Where `at` is once the time from `from` up to `to` is gone.
fn closed(at: u32, from: u32, to: u32) -> u32 {
    if at >= to {
        at - (to - from)
    } else {
        at.min(from)
    }
}

/// The ticks of `clip` from `a` up to `b`, counted from its start. An end
/// that is cut has no fade.
fn part(clip: &Clip, a: u32, b: u32) -> Clip {
    let mut piece = clip.clone();
    piece.at += a;
    piece.from += f64::from(a) * clip.speed;
    piece.len = b - a;
    if a > 0 {
        piece.fade_in = Fade::default();
    }
    if b < clip.len {
        piece.fade_out = Fade::default();
    }
    fit_fades(&mut piece);
    piece
}

/// Shortens fades to the clip. A camera's move in may outlast it: the next
/// shot cuts away on the way.
fn fit_fades(clip: &mut Clip) {
    if clip.what.kind() != Kind::Camera {
        clip.fade_in.ticks = clip.fade_in.ticks.min(clip.len);
    }
    clip.fade_out.ticks = clip.fade_out.ticks.min(clip.len);
}

fn moved(at: u32, by: i64) -> u32 {
    (i64::from(at) + by).clamp(0, i64::from(u32::MAX)) as u32
}

impl Edit<'_> {
    /// The sequence as it is now.
    pub fn sequence(&self) -> &Sequence {
        self.s
    }

    fn id(&mut self) -> u64 {
        let id = *self.ids;
        *self.ids += 1;
        id
    }

    /// Everything back in time order.
    fn tidy(&mut self) {
        for t in &mut self.s.tracks {
            t.clips.sort_by_key(|c| (c.at, c.id));
        }
        self.s.marks.sort_by_key(|m| (m.from, m.id));
    }

    /// A track's row, if it may be changed.
    fn row(&self, track: u64) -> Result<usize, String> {
        let row = self.s.tracks.iter().position(|t| t.id == track);
        let row = row.ok_or_else(|| format!("no track {track}"))?;
        if self.s.is_locked(track) {
            return Err(format!("track {:?} is locked", self.s.tracks[row].name));
        }
        Ok(row)
    }

    /// Where a clip is, if it may be changed.
    fn place(&self, clip: u64) -> Result<(usize, usize), String> {
        let row = self.row(self.s.track_of(clip)?.id)?;
        let i = self.s.tracks[row].clips.iter().position(|c| c.id == clip);
        i.map(|i| (row, i)).ok_or_else(|| format!("no clip {clip}"))
    }

    fn clip_mut(&mut self, clip: u64) -> Result<&mut Clip, String> {
        let (row, i) = self.place(clip)?;
        Ok(&mut self.s.tracks[row].clips[i])
    }

    /// The clips and the rest of their groups, each with its row, all free
    /// to change.
    fn picked(&self, clips: &[u64]) -> Result<BTreeMap<u64, usize>, String> {
        let mut groups = BTreeSet::new();
        let mut picked = BTreeMap::new();
        for &id in clips {
            let (row, i) = self.place(id)?;
            picked.insert(id, row);
            groups.extend(self.s.tracks[row].clips[i].group);
        }
        for track in &self.s.tracks {
            for clip in &track.clips {
                if clip.group.is_some_and(|g| groups.contains(&g)) && !picked.contains_key(&clip.id)
                {
                    picked.insert(clip.id, self.place(clip.id)?.0);
                }
            }
        }
        if picked.is_empty() {
            return Err("no clip is selected".into());
        }
        Ok(picked)
    }

    /// The rows of a selection, from the top, folders opened up.
    fn rows(&self, sel: &Selection) -> Result<Vec<usize>, String> {
        if sel.from >= sel.to {
            return Err("the selection is empty".into());
        }
        let mut rows = BTreeSet::new();
        for &id in &sel.tracks {
            self.row(id)?;
            for t in &self.s.tracks {
                if t.kind != Kind::Folder && self.s.line(t.id).any(|t| t.id == id) {
                    rows.insert(self.row(t.id)?);
                }
            }
        }
        if rows.is_empty() {
            return Err("no track is selected".into());
        }
        Ok(rows.into_iter().collect())
    }

    /// Whether a ripple moves a row.
    fn moves(&self, ripple: Ripple, edited: &[usize], row: usize) -> bool {
        match ripple {
            Ripple::Off => false,
            Ripple::Tracks => edited.contains(&row),
            Ripple::All => !self.s.is_locked(self.s.tracks[row].id),
        }
    }

    /// Moves the times of what a ripple moves.
    fn shift(&mut self, edited: &[usize], ripple: Ripple, to: impl Fn(u32) -> u32) {
        for row in 0..self.s.tracks.len() {
            if self.moves(ripple, edited, row) {
                for clip in &mut self.s.tracks[row].clips {
                    clip.at = to(clip.at);
                }
            }
        }
        if ripple == Ripple::All {
            for m in &mut self.s.marks {
                (m.from, m.to) = (to(m.from), to(m.to));
            }
            if let Some(w) = &mut self.s.work {
                (w.from, w.to) = (to(w.from), to(w.to));
            }
            self.s.work = self.s.work.filter(|w| w.from < w.to);
            self.s.length = self.s.length.map(&to);
        }
    }

    /// The time from `from` up to `to` is gone, and what is later moves up.
    fn close(&mut self, edited: &[usize], from: u32, to: u32, ripple: Ripple) {
        self.shift(edited, ripple, |at| closed(at, from, to));
    }

    /// `ticks` go in at `at`, and what is there or later moves down.
    fn open(&mut self, edited: &[usize], at: u32, ticks: u32, ripple: Ripple) {
        self.shift(edited, ripple, |t| {
            if t >= at { t.saturating_add(ticks) } else { t }
        });
    }

    /// Takes the time from `from` up to `to` off a row, and gives back the
    /// pieces, timed from `from`.
    fn lift(&mut self, row: usize, from: u32, to: u32) -> Vec<Clip> {
        let (mut kept, mut lifted) = (Vec::new(), Vec::new());
        for clip in std::mem::take(&mut self.s.tracks[row].clips) {
            let (at, end) = (clip.at, clip.end());
            let (a, b) = (at.max(from), end.min(to));
            if a >= b {
                kept.push(clip);
                continue;
            }
            let mut piece = part(&clip, a - at, b - at);
            piece.at = a - from;
            lifted.push(piece);
            if end > to {
                let mut rest = part(&clip, to - at, clip.len);
                if at < from {
                    rest.id = self.id();
                }
                kept.push(rest);
            }
            if at < from {
                kept.push(part(&clip, 0, from - at));
            }
        }
        self.s.tracks[row].clips = kept;
        lifted
    }

    /// Puts `ticks` in at `at` on a track, or on all for [`Ripple::All`].
    pub(crate) fn open_at(
        &mut self,
        track: u64,
        at: u32,
        ticks: u32,
        ripple: Ripple,
    ) -> Result<(), String> {
        let row = self.row(track)?;
        self.open(&[row], at, ticks, ripple);
        self.tidy();
        Ok(())
    }

    // Tracks.

    /// Adds a track under everything else, or at the foot of a folder.
    pub fn add_track(
        &mut self,
        name: &str,
        kind: Kind,
        within: Option<u64>,
    ) -> Result<u64, String> {
        let row = self.foot(within)?;
        let track = Track {
            within,
            ..Track::new(self.id(), name, kind)
        };
        let id = track.id;
        self.s.tracks.insert(row, track);
        Ok(id)
    }

    /// The row after the last of a folder's, or of all.
    fn foot(&self, folder: Option<u64>) -> Result<usize, String> {
        let Some(folder) = folder else {
            return Ok(self.s.tracks.len());
        };
        let row = self.row(folder)?;
        if self.s.tracks[row].kind != Kind::Folder {
            return Err(format!(
                "track {:?} is not a folder",
                self.s.tracks[row].name
            ));
        }
        let inside = |t: &Track| self.s.line(t.id).any(|t| t.id == folder);
        Ok(self.s.tracks.iter().rposition(inside).unwrap_or(row) + 1)
    }

    /// Takes a track out, and what a folder holds with it.
    pub fn remove_track(&mut self, track: u64) -> Result<Vec<Track>, String> {
        self.row(track)?;
        let block = self.block(track)?;
        let (gone, kept) = std::mem::take(&mut self.s.tracks)
            .into_iter()
            .partition(|t| block.contains(&t.id));
        self.s.tracks = kept;
        Ok(gone)
    }

    /// A track with all that is in it, none of it locked.
    fn block(&self, track: u64) -> Result<BTreeSet<u64>, String> {
        let mut block = BTreeSet::new();
        for t in &self.s.tracks {
            if self.s.line(t.id).any(|t| t.id == track) {
                self.row(t.id)?;
                block.insert(t.id);
            }
        }
        Ok(block)
    }

    /// Moves a track, with what is in it, into a folder or out of all. It
    /// goes above `above`, or to the foot.
    pub fn move_track(
        &mut self,
        track: u64,
        within: Option<u64>,
        above: Option<u64>,
    ) -> Result<(), String> {
        self.row(track)?;
        let block = self.block(track)?;
        if within.is_some_and(|f| block.contains(&f)) {
            return Err("a folder can't go inside itself".into());
        }
        if let Some(a) = above
            && (block.contains(&a) || self.s.track(a)?.within != within)
        {
            return Err("it can only go above a track of the same folder".into());
        }
        self.foot(within)?;
        let (mut moving, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.s.tracks)
            .into_iter()
            .partition(|t| block.contains(&t.id));
        self.s.tracks = kept;
        moving[0].within = within;
        let row = match above {
            Some(a) => self.s.tracks.iter().position(|t| t.id == a),
            None => self.foot(within).ok(),
        };
        let row = row.unwrap_or(self.s.tracks.len());
        self.s.tracks.splice(row..row, moving);
        Ok(())
    }

    // Clips.

    /// Puts a clip on a track of its kind.
    pub fn insert(
        &mut self,
        track: u64,
        name: &str,
        at: u32,
        len: u32,
        what: What,
    ) -> Result<u64, String> {
        let row = self.row(track)?;
        let t = &self.s.tracks[row];
        if t.kind != what.kind() {
            return Err(format!(
                "a {} clip can't go on track {:?}",
                what.kind().name(),
                t.name
            ));
        }
        let id = self.id();
        self.s.tracks[row]
            .clips
            .push(Clip::new(id, name, at, len, what));
        self.tidy();
        Ok(id)
    }

    /// Changes a clip through `f`. Its id and its place in time order are
    /// kept.
    pub fn change<T>(
        &mut self,
        clip: u64,
        f: impl FnOnce(&mut Clip) -> Result<T, String>,
    ) -> Result<T, String> {
        let c = self.clip_mut(clip)?;
        let out = f(c)?;
        c.id = clip;
        self.tidy();
        Ok(out)
    }

    /// Takes clips out, with their groups. With a ripple, the time each one
    /// took closes up, unless something else on its track still plays then.
    pub fn remove(&mut self, clips: &[u64], ripple: Ripple) -> Result<Vec<Clip>, String> {
        let picked = self.picked(clips)?;
        let mut gone = Vec::new();
        for t in &mut self.s.tracks {
            let (out, kept) = std::mem::take(&mut t.clips)
                .into_iter()
                .partition(|c| picked.contains_key(&c.id));
            t.clips = kept;
            let out: Vec<Clip> = out;
            gone.extend(out);
        }
        if ripple != Ripple::Off {
            // The last first, so closing one leaves the times of the rest.
            let mut spans: Vec<_> = gone
                .iter()
                .map(|c| (c.at, c.end(), picked[&c.id]))
                .collect();
            spans.sort_unstable_by(|a, b| b.cmp(a));
            // Two clips over the same time close it once: on a track, or for
            // `All` anywhere.
            let mut closed = BTreeMap::new();
            for (from, to, row) in spans {
                let until = closed
                    .entry(if ripple == Ripple::All { 0 } else { row })
                    .or_insert(u32::MAX);
                let to = to.min(*until);
                let busy = self.s.tracks[row]
                    .clips
                    .iter()
                    .any(|c| c.at < to && c.end() > from);
                if from < to && !busy {
                    *until = from;
                    self.close(&[row], from, to, ripple);
                }
            }
        }
        self.tidy();
        Ok(gone)
    }

    /// Moves clips and their groups by `by` ticks, never before the start,
    /// and onto another track of the same kind when `to` names one. With a
    /// ripple, everything later than the first of them goes too, and they
    /// stay on their tracks. Returns how far they went.
    pub fn move_clips(
        &mut self,
        clips: &[u64],
        by: i64,
        to: Option<u64>,
        ripple: Ripple,
    ) -> Result<i64, String> {
        let picked = self.picked(clips)?;
        let ats = self
            .s
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .filter(|c| picked.contains_key(&c.id))
            .map(|c| c.at);
        let first = ats.min().unwrap_or(0);
        let by = by.max(-i64::from(first));
        if ripple != Ripple::Off {
            if to.is_some() {
                return Err("a move that ripples stays on its tracks".into());
            }
            let edited: Vec<usize> = picked.values().copied().collect();
            let ticks = u32::try_from(by.unsigned_abs()).unwrap_or(u32::MAX);
            if by >= 0 {
                self.open(&edited, first, ticks, ripple);
            } else {
                self.shift(&edited, ripple, |t| if t >= first { t - ticks } else { t });
            }
            self.tidy();
            return Ok(by);
        }
        let to = to.map(|to| self.row(to)).transpose()?;
        if let Some(to) = to {
            let from: BTreeSet<usize> = picked.values().copied().collect();
            if from.len() > 1 {
                return Err("clips of several tracks can't go onto one".into());
            }
            let kind = self.s.tracks[to].kind;
            if from.iter().any(|&f| self.s.tracks[f].kind != kind) {
                return Err(format!(
                    "only {} clips go on track {:?}",
                    kind.name(),
                    self.s.tracks[to].name
                ));
            }
        }
        for (&id, &row) in &picked {
            let clips = &mut self.s.tracks[row].clips;
            if let Some(i) = clips.iter().position(|c| c.id == id) {
                let mut clip = clips.remove(i);
                clip.at = moved(clip.at, by);
                self.s.tracks[to.unwrap_or(row)].clips.push(clip);
            }
        }
        self.tidy();
        Ok(by)
    }

    /// Drags one end of a clip to `to`. What the clip shows at each time it
    /// still has stays the same. With a ripple, what is later follows, and a
    /// clip trimmed at its start stays where it was.
    pub fn trim(&mut self, clip: u64, edge: Edge, to: u32, ripple: Ripple) -> Result<(), String> {
        let (row, i) = self.place(clip)?;
        let old = self.s.tracks[row].clips[i].clone();
        let (at, end) = (old.at, old.end());
        let (new_at, new_end) = match edge {
            Edge::Start => (to, end),
            Edge::End => (at, to),
        };
        if new_at >= new_end {
            return Err("the clip would be empty".into());
        }
        let mut new = old;
        new.from += (f64::from(new_at) - f64::from(at)) * new.speed;
        new.at = new_at;
        new.len = new_end - new_at;
        fit_fades(&mut new);
        let (was, longer) = match edge {
            Edge::Start => (at, i64::from(at) - i64::from(to)),
            Edge::End => (end, i64::from(to) - i64::from(end)),
        };
        if ripple != Ripple::Off && longer != 0 {
            new.at = at;
            // Out of the way while the others move.
            self.s.tracks[row].clips.remove(i);
            let ticks = longer.unsigned_abs() as u32;
            match (longer > 0, edge) {
                (true, _) => self.open(&[row], was, ticks, ripple),
                (false, Edge::Start) => self.close(&[row], at, at + ticks, ripple),
                (false, Edge::End) => self.close(&[row], end - ticks, end, ripple),
            }
            self.s.tracks[row].clips.push(new);
        } else {
            self.s.tracks[row].clips[i] = new;
        }
        self.tidy();
        Ok(())
    }

    /// Cuts a clip in two at `at` and returns the second one. Together they
    /// show what the one did.
    pub fn split(&mut self, clip: u64, at: u32) -> Result<u64, String> {
        let (row, i) = self.place(clip)?;
        let old = self.s.tracks[row].clips[i].clone();
        if at <= old.at || at >= old.end() {
            return Err(format!("clip {:?} is not at tick {at}", old.name));
        }
        let cut = at - old.at;
        if cut < old.fade_in.ticks || old.len - cut < old.fade_out.ticks {
            return Err("it is still coming in or going there: split it outside its fades".into());
        }
        if matches!(old.what, What::Event(_)) {
            return Err("a call runs once and has no second half".into());
        }
        if matches!(old.what, What::Title(_)) {
            return Err("a title is one thing on the screen: trim it, or add another".into());
        }
        let mut second = part(&old, cut, old.len);
        second.id = self.id();
        let id = second.id;
        let clips = &mut self.s.tracks[row].clips;
        clips[i] = part(&old, 0, cut);
        clips.push(second);
        self.tidy();
        Ok(id)
    }

    /// Copies clips, and their groups, to after the last of them. What is
    /// later on their tracks moves along, unless something there plays
    /// across that moment. Returns the copies.
    pub fn duplicate(&mut self, clips: &[u64]) -> Result<Vec<u64>, String> {
        let picked = self.picked(clips)?;
        let mut rows: BTreeMap<usize, Vec<Clip>> = BTreeMap::new();
        for (&id, &row) in &picked {
            let found = self.s.tracks[row].clips.iter().find(|c| c.id == id);
            rows.entry(row).or_default().extend(found.cloned());
        }
        let all = || rows.values().flatten();
        let from = all().map(|c| c.at).min().unwrap_or(0);
        let to = all().map(Clip::end).max().unwrap_or(0);
        let across = |row: &usize| {
            let clips = &self.s.tracks[*row].clips;
            clips.iter().any(|c| c.at < to && c.end() > to)
        };
        let ripple = if rows.keys().any(across) {
            Ripple::Off
        } else {
            Ripple::Tracks
        };
        let rows = rows.into_iter().map(|(row, mut clips)| {
            for c in &mut clips {
                c.at -= from;
            }
            let t = &self.s.tracks[row];
            Row {
                track: t.id,
                kind: t.kind,
                clips,
            }
        });
        let board = Clipboard {
            ticks: to - from,
            rows: rows.collect(),
        };
        self.paste(&board, to, None, ripple)
    }

    /// Shows a later part of the content, by `by` content ticks, in the same
    /// place on the track.
    pub fn slip(&mut self, clip: u64, by: f64) -> Result<(), String> {
        self.clip_mut(clip)?.from += by;
        Ok(())
    }

    /// Plays a clip at another speed, and makes it as long as it takes to
    /// show the same content. With a ripple, what is later follows.
    pub fn set_speed(&mut self, clip: u64, speed: f64, ripple: Ripple) -> Result<(), String> {
        if !speed.is_finite() || speed <= 0.0 {
            return Err(format!("speed {speed}: more than nothing"));
        }
        let c = self.clip_mut(clip)?;
        let len = (f64::from(c.len) * c.speed / speed)
            .round()
            .clamp(1.0, f64::from(u32::MAX - c.at));
        let end = c.at + len as u32;
        c.speed = speed;
        self.trim(clip, Edge::End, end, ripple)
    }

    /// Fades one clip into the next where they overlap. For two shots, the
    /// camera moves from the first to the second over that time.
    pub fn crossfade(&mut self, left: u64, right: u64) -> Result<u32, String> {
        let ((row, l), (other, r)) = (self.place(left)?, self.place(right)?);
        let clips = &mut self.s.tracks[row].clips;
        if left == right
            || row != other
            || clips[l].at > clips[r].at
            || clips[l].end() > clips[r].end()
        {
            return Err("a crossfade is between a clip and a later one of the same track".into());
        }
        let over = clips[l].end().saturating_sub(clips[r].at);
        if over == 0 {
            return Err("the two clips don't overlap".into());
        }
        let (_, goes) = clips[l].what.kind().fades();
        if goes {
            clips[l].fade_out.ticks = over;
        }
        clips[r].fade_in.ticks = over;
        Ok(over)
    }

    /// Makes clips move together from now on. They leave the groups they
    /// were in.
    pub fn group(&mut self, clips: &[u64]) -> Result<u64, String> {
        let picked = self.picked(clips)?;
        let group = self.id();
        self.regroup(&picked, Some(group));
        Ok(group)
    }

    /// Lets the clips of a group move by themselves.
    pub fn ungroup(&mut self, clips: &[u64]) -> Result<(), String> {
        let picked = self.picked(clips)?;
        self.regroup(&picked, None);
        Ok(())
    }

    fn regroup(&mut self, picked: &BTreeMap<u64, usize>, group: Option<u64>) {
        for c in self.s.tracks.iter_mut().flat_map(|t| &mut t.clips) {
            if picked.contains_key(&c.id) {
                c.group = group;
            }
        }
    }

    // Time.

    /// What a selection holds, cut at its ends.
    pub fn copy(&self, sel: &Selection) -> Result<Clipboard, String> {
        let rows = self.rows(sel)?;
        let rows = rows
            .into_iter()
            .map(|row| {
                let t = &self.s.tracks[row];
                let clips = t.clips.iter().filter_map(|c| {
                    let (a, b) = (c.at.max(sel.from), c.end().min(sel.to));
                    (a < b).then(|| {
                        let mut piece = part(c, a - c.at, b - c.at);
                        piece.at = a - sel.from;
                        piece
                    })
                });
                Row {
                    track: t.id,
                    kind: t.kind,
                    clips: clips.collect(),
                }
            })
            .collect();
        Ok(Clipboard {
            ticks: sel.to - sel.from,
            rows,
        })
    }

    /// Takes a selection out and returns it.
    pub fn cut(&mut self, sel: &Selection, ripple: Ripple) -> Result<Clipboard, String> {
        let rows = self.rows(sel)?;
        let mut taken = Vec::new();
        for &row in &rows {
            let clips = self.lift(row, sel.from, sel.to);
            let t = &self.s.tracks[row];
            taken.push(Row {
                track: t.id,
                kind: t.kind,
                clips,
            });
        }
        self.close(&rows, sel.from, sel.to, ripple);
        self.tidy();
        Ok(Clipboard {
            ticks: sel.to - sel.from,
            rows: taken,
        })
    }

    /// Puts copied clips in at `at` and returns them. Each row goes back on
    /// the track it came from, or `onto` when there is one row, or else on
    /// a track of its kind. With a ripple, what is at `at` or later makes
    /// room, and a clip there is cut in two.
    pub fn paste(
        &mut self,
        board: &Clipboard,
        at: u32,
        onto: Option<u64>,
        ripple: Ripple,
    ) -> Result<Vec<u64>, String> {
        let mut rows: Vec<usize> = Vec::new();
        for from in &board.rows {
            let fits = |t: &Track| t.kind == from.kind && !self.s.is_locked(t.id);
            let named = onto.filter(|_| board.rows.len() == 1);
            let row = if let Some(id) = named {
                Some(self.row(id)?).filter(|&r| fits(&self.s.tracks[r]))
            } else {
                let free = |r: &usize| fits(&self.s.tracks[*r]) && !rows.contains(r);
                let own = self
                    .s
                    .tracks
                    .iter()
                    .position(|t| t.id == from.track)
                    .filter(free);
                own.or_else(|| (0..self.s.tracks.len()).find(free))
            };
            rows.push(
                row.ok_or_else(|| format!("there is no {} track to paste on", from.kind.name()))?,
            );
        }
        if ripple != Ripple::Off {
            for &row in &rows {
                // Cut what lies across the place, and leave both halves.
                let over = self.s.tracks[row]
                    .clips
                    .iter()
                    .position(|c| c.at < at && c.end() > at);
                if let Some(i) = over {
                    let old = self.s.tracks[row].clips[i].clone();
                    let mut rest = part(&old, at - old.at, old.len);
                    rest.id = self.id();
                    let clips = &mut self.s.tracks[row].clips;
                    clips[i] = part(&old, 0, at - old.at);
                    clips.push(rest);
                }
            }
            self.open(&rows, at, board.ticks, ripple);
        }
        let mut groups: BTreeMap<u64, u64> = BTreeMap::new();
        let mut pasted = Vec::new();
        for (from, &row) in board.rows.iter().zip(&rows) {
            for clip in &from.clips {
                let mut clip = clip.clone();
                clip.id = self.id();
                clip.at = clip.at.saturating_add(at);
                if let Some(old) = clip.group {
                    let new = match groups.get(&old) {
                        Some(new) => *new,
                        None => self.id(),
                    };
                    groups.insert(old, new);
                    clip.group = Some(new);
                }
                if let What::Title(t) = &mut clip.what {
                    t.title = self.free_title(&t.title);
                }
                pasted.push(clip.id);
                self.s.tracks[row].clips.push(clip);
            }
        }
        self.tidy();
        Ok(pasted)
    }

    /// `name`, or that with a number no title has, and takes it.
    fn free_title(&mut self, name: &str) -> String {
        let mut free = name.to_owned();
        let mut n = 2;
        while !self.titles.insert(free.to_ascii_lowercase()) {
            let end = format!("_{n}");
            let stem: String = name
                .chars()
                .take(crate::doc::NAME_MAX - end.len())
                .collect();
            free = stem + &end;
            n += 1;
        }
        free
    }

    /// Closes the gap at `at` on a track, and says how long it was. With
    /// [`Ripple::Off`] it closes on that track alone.
    pub fn close_gap(&mut self, track: u64, at: u32, ripple: Ripple) -> Result<u32, String> {
        let row = self.row(track)?;
        let clips = &self.s.tracks[row].clips;
        if clips.iter().any(|c| c.at <= at && c.end() > at) {
            return Err(format!("there is a clip at tick {at}"));
        }
        let from = clips
            .iter()
            .map(Clip::end)
            .filter(|e| *e <= at)
            .max()
            .unwrap_or(0);
        let to = clips.iter().map(|c| c.at).filter(|s| *s > at).min();
        let to = to.ok_or("nothing comes after it")?;
        let ripple = if ripple == Ripple::Off {
            Ripple::Tracks
        } else {
            ripple
        };
        self.close(&[row], from, to, ripple);
        self.tidy();
        Ok(to - from)
    }

    // Marks.

    /// Adds a marker, or a label over a range.
    pub fn add_mark(&mut self, from: u32, to: u32, text: &str) -> u64 {
        let id = self.id();
        self.s.marks.push(Mark {
            id,
            from: from.min(to),
            to: from.max(to),
            text: text.to_owned(),
        });
        self.tidy();
        id
    }

    pub fn remove_mark(&mut self, mark: u64) -> Result<Mark, String> {
        let i = self
            .s
            .marks
            .iter()
            .position(|m| m.id == mark)
            .ok_or_else(|| format!("no mark {mark}"))?;
        Ok(self.s.marks.remove(i))
    }
}
