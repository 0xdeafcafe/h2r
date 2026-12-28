//! What the Captures page shows and has picked
//! (docs/apps/studio/design/captures.md), which `films.page` reads and sets
//! too: the levels, players and folders it is narrowed to, the heads its
//! pictures stand under, and the pictures picked.
//!
//! An edit of a clip is a step here: Theater's list as it was before it and
//! after it. A step is taken back only while the list is still as the step
//! left it, for Theater writes the same file.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::{Clip, ClipRow, Films, Item, Kind, Phase, Sort, clips_file, day_heading, no_clip, range_problem, title_words};

/// A film, a screenshot or a clip, by what tells it from the others.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    File(PathBuf),
    /// The data root whose list it is in, its film's id and its range.
    Clip { root: PathBuf, film: String, from: u64, to: u64 },
}

impl Key {
    pub fn of_clip(row: &ClipRow) -> Self {
        Self::Clip { root: row.root.clone(), film: row.clip.film.clone(), from: row.clip.from_tick, to: row.clip.to_tick }
    }

    pub fn file(&self) -> Option<&Path> {
        match self {
            Self::File(path) => Some(path),
            Self::Clip { .. } => None,
        }
    }
}

impl From<PathBuf> for Key {
    fn from(path: PathBuf) -> Self {
        Self::File(path)
    }
}

/// What the page is narrowed to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Only {
    /// A level, by its map file.
    pub map: Option<String>,
    /// Films this player was in, and their clips.
    pub player: Option<String>,
    pub root: Option<PathBuf>,
}

impl Only {
    pub fn any(&self) -> bool {
        *self != Self::default()
    }

    pub(super) fn keeps(&self, item: &Item<'_>) -> bool {
        self.map.as_deref().is_none_or(|m| item.map() == m)
            && self.player.as_deref().is_none_or(|p| item.film().is_some_and(|f| f.players.iter().any(|q| q.name == p)))
            && self.root.as_deref().is_none_or(|r| item.root() == r)
    }
}

/// How many rows there are of each level, player and folder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facets {
    /// By the map's file, in the order of their names.
    pub maps: Vec<(String, usize)>,
    /// Those in the most films first.
    pub players: Vec<(String, usize)>,
    pub roots: Vec<(PathBuf, usize)>,
}

/// The list of clips of one data root, before an edit and after it.
#[derive(Clone, Debug, PartialEq)]
struct Step {
    root: PathBuf,
    name: String,
    was: Vec<Clip>,
    now: Vec<Clip>,
}

#[derive(Clone, Debug, Default)]
pub struct Steps {
    undo: Vec<Step>,
    redo: Vec<Step>,
}

fn saved(root: &Path) -> Result<Vec<Clip>, String> {
    boot::theater_ui::adapter::load_clips(&clips_file(root))
}

impl Films {
    /// The picture the page is about: the last one picked.
    pub fn selected(&self) -> Option<&Key> {
        self.lead.as_ref()
    }

    pub fn is_picked(&self, key: &Key) -> bool {
        self.picked.contains(key)
    }

    pub fn picked(&self) -> &BTreeSet<Key> {
        &self.picked
    }

    /// Pick `key` alone, or none.
    pub fn pick(&mut self, key: Option<Key>) {
        self.picked = key.iter().cloned().collect();
        self.lead = key;
        self.notice = None;
    }

    /// Set all picks at once, keeping the lead if it is still in the set.
    pub(crate) fn pick_set(&mut self, picked: BTreeSet<Key>, lead: Option<Key>) {
        let lead = lead.filter(|key| picked.contains(key)).or_else(|| picked.first().cloned());
        if self.picked != picked || self.lead != lead {
            self.picked = picked;
            self.lead = lead;
            self.notice = None;
        }
    }

    /// Pick `key` as well, or no longer.
    pub fn pick_also(&mut self, key: Key) {
        if self.picked.remove(&key) {
            if self.lead.as_ref() == Some(&key) {
                self.lead = self.picked.last().cloned();
            }
        } else {
            self.picked.insert(key.clone());
            self.lead = Some(key);
        }
        self.notice = None;
    }

    /// Pick all from the last one picked to `key`, as the page lists them.
    pub fn pick_to(&mut self, key: Key) {
        let all: Vec<Key> = self.items().iter().map(Item::key).collect();
        let at = |k: &Key| all.iter().position(|a| a == k);
        match (self.lead.as_ref().and_then(at), at(&key)) {
            (Some(from), Some(to)) => self.picked.extend(all[from.min(to)..=from.max(to)].iter().cloned()),
            _ => return self.pick(Some(key)),
        }
        self.notice = None;
    }

    /// Pick all the page shows.
    pub fn pick_all(&mut self) {
        self.picked = self.items().iter().map(Item::key).collect();
        if self.lead.as_ref().is_none_or(|l| !self.picked.contains(l)) {
            self.lead = self.picked.first().cloned();
        }
    }

    /// What was picked and is not there any more is not picked.
    pub(super) fn settle_picked(&mut self) {
        let there = |key: &Key| match key {
            Key::File(path) => super::listed(self, path),
            Key::Clip { .. } => self.clip_at(key).is_some(),
        };
        let picked: BTreeSet<Key> = self.picked.iter().filter(|k| there(*k)).cloned().collect();
        self.lead = self.lead.take().filter(|l| picked.contains(l)).or_else(|| picked.first().cloned());
        self.picked = picked;
    }

    pub fn clip_at(&self, key: &Key) -> Option<&ClipRow> {
        let Key::Clip { root, film, from, to } = key else { return None };
        self.clips.iter().find(|c| c.root == *root && c.clip.film == *film && (c.clip.from_tick, c.clip.to_tick) == (*from, *to))
    }

    /// The levels, players and folders of what the kind and the search
    /// leave, whatever the page is narrowed to.
    pub fn facets(&self) -> Facets {
        let mut maps: BTreeMap<String, usize> = BTreeMap::new();
        let mut players: BTreeMap<String, usize> = BTreeMap::new();
        let mut roots: Vec<(PathBuf, usize)> = self.roots.iter().map(|r| (r.clone(), 0)).collect();
        for item in self.rows(false) {
            if !item.map().is_empty() {
                *maps.entry(item.map().to_owned()).or_default() += 1;
            }
            for p in item.film().into_iter().flat_map(|f| &f.players) {
                *players.entry(p.name.clone()).or_default() += 1;
            }
            if let Some(root) = roots.iter_mut().find(|(r, _)| r == item.root()) {
                root.1 += 1;
            }
        }
        let mut players: Vec<(String, usize)> = players.into_iter().collect();
        players.sort_by_key(|p| std::cmp::Reverse(p.1));
        Facets { maps: maps.into_iter().collect(), players, roots }
    }

    /// The head `item` stands under in the page's order: its day, or its
    /// level. The others stand under one with no words.
    pub fn heading(&self, item: &Item<'_>, now_ms: u64) -> String {
        match self.sort {
            Sort::Newest | Sort::Oldest => day_heading(item.time_ms(), now_ms),
            Sort::Map if item.map().is_empty() => "No level".into(),
            Sort::Map => title_words(item.map()),
            Sort::Largest | Sort::Longest => String::new(),
        }
    }

    /// How many clips there are, which [`Films::counts`] leaves out of All.
    pub fn count(&self, kind: Kind) -> usize {
        match kind {
            Kind::Clips => self.clips.len(),
            kind => self.counts()[kind as usize],
        }
    }

    /// Do `edit` to the clips of `root`, as one step named `name`.
    pub(super) fn clip_edit<T>(&mut self, root: &Path, name: &str, edit: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        let was = saved(root)?;
        let done = edit()?;
        let now = saved(root)?;
        if was != now {
            self.steps.undo.push(Step { root: root.to_owned(), name: name.to_owned(), was, now });
            self.steps.redo.clear();
        }
        self.reload_clips(root);
        Ok(done)
    }

    /// Give a clip another range of its film.
    pub fn trim_clip(&mut self, root: &Path, clip: &Clip, from: u64, to: u64) -> Result<ClipRow, String> {
        let row = self.clip(root, clip).ok_or_else(|| no_clip(root, clip))?;
        let length = row.film_path.as_ref().and_then(|p| self.film(p)).map_or(0, |f| f.length_ticks);
        if let Some(why) = range_problem(from, to, length) {
            return Err(why);
        }
        let to_be = Clip { from_tick: from, to_tick: to, ..clip.clone() };
        if to_be.same_range(clip) {
            return Ok(row.clone());
        }
        if let Some(other) = self.clip(root, &to_be) {
            return Err(format!("That range is already a clip ({})", other.title()));
        }
        let (was, name) = (row.clip.clone(), format!("trim {}", row.title()));
        self.clip_edit(root, &name, || {
            let mut there = false;
            boot::theater_ui::adapter::update_clips(&clips_file(root), |clips| {
                if let Some(c) = clips.iter_mut().find(|c| c.same_range(&was)) {
                    (c.from_tick, c.to_tick, there) = (from, to, true);
                }
            })?;
            if there { Ok(()) } else { Err(no_clip(root, &was)) }
        })?;
        let new = self.clip(root, &to_be).cloned().ok_or_else(|| no_clip(root, &to_be))?;
        self.follow_range(root, &was, &new.clip);
        self.settle_picked();
        Ok(new)
    }

    /// The range is part of the key, even though trimming preserves the clip.
    fn follow_range(&mut self, root: &Path, was: &Clip, now: &Clip) {
        let key = |c: &Clip| Key::Clip { root: root.to_owned(), film: c.film.clone(), from: c.from_tick, to: c.to_tick };
        let old = key(was);
        if self.picked.remove(&old) {
            self.picked.insert(key(now));
        }
        if self.lead.as_ref() == Some(&old) {
            self.lead = Some(key(now));
        }
        if let Some(play) = self.player.clip.as_mut().filter(|p| p.root == root && p.clip.same_range(was)) {
            play.clip = now.clone();
        }
    }

    /// Whether an edit of a clip can be undone, and redone.
    pub fn can_step(&self) -> (bool, bool) {
        (!self.steps.undo.is_empty(), !self.steps.redo.is_empty())
    }

    /// The names of the steps Undo or Redo takes, the next one first.
    pub fn steps(&self, undo: bool) -> impl Iterator<Item = &str> {
        let steps = if undo { &self.steps.undo } else { &self.steps.redo };
        steps.iter().rev().map(|s| s.name.as_str())
    }

    /// Take the last edit of a clip back, or do it again.
    pub fn step(&mut self, undo: bool) -> Result<String, String> {
        let steps = if undo { &mut self.steps.undo } else { &mut self.steps.redo };
        let step = steps.last().ok_or_else(|| format!("nothing to {}", if undo { "undo" } else { "redo" }))?;
        let (from, to) = if undo { (&step.now, &step.was) } else { (&step.was, &step.now) };
        let mut same = false;
        boot::theater_ui::adapter::update_clips(&clips_file(&step.root), |clips| {
            same = *clips == *from;
            if same {
                *clips = to.clone();
            }
        })?;
        let step = steps.pop().expect("the list was written for this step");
        let (from, to) = if undo { (&step.now, &step.was) } else { (&step.was, &step.now) };
        // Trim edits one range in place. Adds and deletions change the length.
        if same && from.len() == to.len() {
            for (was, now) in from.iter().zip(to) {
                if was.film == now.film && !was.same_range(now) {
                    self.follow_range(&step.root, was, now);
                }
            }
        }
        self.reload_clips(&step.root);
        self.settle_picked();
        if !same {
            // What came before it does not fit the list either.
            self.steps = Steps::default();
            return Err("Theater has changed the clips since, so they stay as they are".into());
        }
        let name = step.name.clone();
        if undo { self.steps.redo.push(step) } else { self.steps.undo.push(step) }
        Ok(name)
    }

    /// Delete `keys`: how many went. The first that can't be stops it.
    pub fn delete_all(&mut self, keys: &BTreeSet<Key>) -> Result<usize, String> {
        let mut gone = 0;
        for key in keys {
            match key {
                Key::File(path) => self.delete(path)?,
                Key::Clip { root, film, from, to } => {
                    self.delete_clip(root, &Clip { film: film.clone(), from_tick: *from, to_tick: *to, title: String::new() })?;
                }
            }
            gone += 1;
        }
        Ok(gone)
    }

    /// The film at `path` is the one the session has.
    pub fn plays(&self, path: &Path) -> bool {
        self.player.film.as_ref().is_some_and(|f| f.path == path) && matches!(self.player.phase, Phase::Starting | Phase::Playing)
    }
}
