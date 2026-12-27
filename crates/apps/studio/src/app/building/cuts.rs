//! The levels of a style, cut one at a time (docs/apps/studio/building-tool.md,
//! "In the browser"). A worker of the page cuts a level; this says which is
//! next, takes in what came, measures it a structure at a time, and hands the
//! style on twice: as it is with the first level that has structures, and
//! again with all of them.
//!
//! The levels a saved building names are cut before the others, and it is
//! handed on its own structures alone. The style still takes its levels in
//! its order: of two structures that are alike it keeps the first, so another
//! order would keep others, and a file that names them would not open in
//! `h2studio`.
//!
//! It asks nobody and knows no clock, so a test runs it as the page does.

use std::path::PathBuf;

use building_chunks::{Form, Stock};
use building_kit::Style;
use level_read::chunks::{Filling, Ready};

use super::job::Progress;

#[derive(Default)]
pub(crate) struct Cuts {
    /// What is in, and the disc it is from.
    filling: Option<Filling>,
    sources: Vec<PathBuf>,
    /// Levels that were cut before their turn.
    early: Vec<(String, Stock)>,
    /// The building that is waited for.
    own: Option<Own>,
    /// The level the worker has, and how far that is.
    asked: Option<String>,
    at: Progress,
    /// The worker is to stop.
    stop: bool,
    /// No level is asked for until the visitor goes on.
    held: bool,
    problem: Option<String>,
    /// There may be structures that were not measured yet.
    fresh: bool,
    /// It was handed on with its first levels.
    shown: bool,
    /// The style handed on last, which may be another, is not whole.
    part: bool,
}

/// A saved building's own structures.
struct Own {
    keys: Vec<String>,
    /// The levels they are of.
    levels: Vec<String>,
    /// They are being measured.
    filling: Option<Filling>,
}

/// What the worker is asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Wants {
    Cut(String),
    Stop,
}

/// What is handed on: the style, or a saved building's own structures.
pub(super) enum News {
    Own(Ready),
    First(Ready),
    All(Ready),
}

/// Where the cutting is, for the pane.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Cutting {
    Runs(Progress),
    /// So many levels are in, of so many, and why it is no more.
    Held([usize; 2], Option<String>),
}

impl Cuts {
    /// Goes on with `style` where it was left, or begins it in the place of
    /// another.
    pub(super) fn go_on(&mut self, sources: &[PathBuf], style: &Style) {
        if !self.is_of(sources, style) {
            self.forget();
            self.filling = Some(Filling::new(style.clone()));
            self.sources = sources.to_vec();
        }
        self.resume();
    }

    pub(super) fn resume(&mut self) {
        (self.held, self.problem) = (false, None);
    }

    /// Cuts the levels that `form` takes from before the others. A level of
    /// another that is being cut makes way.
    pub(super) fn put_first(&mut self, form: &Form) {
        let Some(filling) = &self.filling else { return };
        let is_named = |level: &&String| form.sources.iter().any(|r| r.level.eq_ignore_ascii_case(level));
        let levels: Vec<String> = filling.style().levels.iter().filter(is_named).cloned().collect();
        if levels.is_empty() {
            return;
        }
        if self.asked.as_ref().is_some_and(|asked| !levels.contains(asked)) && levels.iter().any(|l| !self.has(l)) {
            (self.stop, self.asked) = (true, None);
        }
        // The style with its first level, or whole, is handed on anyway.
        let of = &filling.style().levels;
        let is_style = levels.len() == of.len() || levels[..] == of[..1];
        let own = || Own { keys: keys_of(form).map(str::to_owned).collect(), levels, filling: None };
        self.own = (!is_style).then(own);
    }

    /// Whether `level` is cut.
    fn has(&self, level: &str) -> bool {
        self.filling.as_ref().is_some_and(|f| f.has(level)) || self.early.iter().any(|(had, _)| had == level)
    }

    /// How many levels are cut, of how many.
    fn levels(&self) -> [usize; 2] {
        let [done, of] = self.filling.as_ref().map_or([0; 2], Filling::levels);
        [done + self.early.len(), of]
    }

    /// Stops after what is in.
    pub(super) fn stop(&mut self) {
        (self.held, self.own) = (true, None);
        self.stop |= self.asked.take().is_some();
    }

    /// Lets go of a style that is not whole. What was handed on stays.
    pub(super) fn forget(&mut self) {
        self.stop();
        *self = Cuts { stop: self.stop, part: self.part, ..Cuts::default() };
    }

    pub(super) fn is_of(&self, sources: &[PathBuf], style: &Style) -> bool {
        self.is_from(sources) && self.filling.as_ref().is_some_and(|f| f.style().key == style.key)
    }

    /// Whether what is being cut is of this disc; so is nothing at all.
    pub(super) fn is_from(&self, sources: &[PathBuf]) -> bool {
        self.filling.is_none() || self.sources == sources
    }

    /// Whether the style handed on last lacks levels.
    pub(super) fn is_part(&self) -> bool {
        self.part
    }

    /// Why no more comes.
    pub(super) fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// What to ask the worker for next.
    pub(super) fn wants(&mut self) -> Option<Wants> {
        if std::mem::take(&mut self.stop) {
            return Some(Wants::Stop);
        }
        if self.held || self.asked.is_some() {
            return None;
        }
        let own = self.own.iter().flat_map(|own| &own.levels).find(|level| !self.has(level));
        let next = || self.filling.as_ref()?.next_level().map(str::to_owned);
        let level = own.cloned().or_else(next)?;
        self.asked = Some(level.clone());
        self.at = Progress { doing: self.level_is("Reading the level"), ..Progress::default() };
        Some(Wants::Cut(level))
    }

    /// `doing`, with which level it is of a style of several.
    fn level_is(&self, doing: &str) -> String {
        match self.levels() {
            [done, of] if of > 1 => {
                let mut doing = doing.to_owned();
                if let Some(first) = doing.get_mut(..1) {
                    first.make_ascii_lowercase();
                }
                format!("Level {} of {of}: {doing}", done + 1)
            }
            _ => doing.to_owned(),
        }
    }

    /// How far the worker is with `level`.
    pub(super) fn heard(&mut self, level: &str, doing: &str, done: usize, of: usize) {
        if self.asked.as_deref() == Some(level) {
            self.at = Progress { doing: self.level_is(doing), done, of };
        }
    }

    /// What was cut of `level`, or why it could not be. One that was not
    /// asked for, or not any more, is left alone.
    pub(super) fn cut(&mut self, level: &str, got: Result<&[u8], String>) {
        if self.asked.as_deref() != Some(level) {
            return;
        }
        self.asked = None;
        let Some(filling) = &mut self.filling else { return };
        let read = |bytes: &[u8]| Stock::from_bytes(bytes).ok_or_else(|| "what was cut does not read".to_owned());
        match got.and_then(read) {
            Ok(stock) => {
                self.early.push((level.to_owned(), stock));
                while let Some(next) = filling.next_level()
                    && let Some(n) = self.early.iter().position(|(had, _)| had == next)
                {
                    filling.add(self.early.swap_remove(n).1);
                    self.fresh = true;
                }
            }
            Err(why) => {
                self.held = true;
                self.problem = Some(format!("{level}: {why}"));
            }
        }
    }

    /// Measures the structures of the building that is waited for, once its
    /// levels are cut, and hands them on. One whose structures are not there
    /// waits for the whole style, which says what is missing.
    fn own_turn(&mut self, on: &dyn Fn() -> bool) -> Option<Ready> {
        let own = self.own.as_ref()?;
        if own.filling.is_none() {
            if !own.levels.iter().all(|level| self.has(level)) {
                return None;
            }
            let all = self.filling.as_ref()?;
            let mut stock = all.pick(&own.keys);
            for (_, cut) in &self.early {
                stock.add(cut.pick(&own.keys));
            }
            let mut filling = Filling::new(all.style().clone());
            filling.add(stock);
            self.own.as_mut()?.filling = Some(filling);
        }
        let filling = self.own.as_mut()?.filling.as_mut()?;
        while on() {
            if !filling.step() {
                return self.own.take()?.filling?.ready().ok();
            }
        }
        None
    }

    /// Measures what is new, a structure at a time while `on` says so, and
    /// hands it on.
    pub(super) fn turn(&mut self, on: &dyn Fn() -> bool) -> Option<News> {
        if let Some(own) = self.own_turn(on) {
            return Some(News::Own(own));
        }
        let filling = self.filling.as_mut().filter(|_| self.fresh)?;
        while on() {
            if filling.step() {
                continue;
            }
            self.fresh = false;
            if filling.next_level().is_none() {
                return self.whole();
            }
            // It is a copy, so it is made once.
            let first = if self.shown { None } else { filling.so_far() }?;
            (self.shown, self.part) = (true, true);
            return Some(News::First(first));
        }
        None
    }

    fn whole(&mut self) -> Option<News> {
        let ready = self.filling.take()?.ready();
        *self = Cuts::default();
        match ready {
            Ok(ready) => Some(News::All(ready)),
            Err(why) => {
                self.problem = Some(format!("{why:#}"));
                None
            }
        }
    }

    /// How far the cutting is.
    pub(super) fn progress(&self) -> Progress {
        if self.asked.is_some() {
            return self.at.clone();
        }
        Progress { doing: "Measuring the structures".into(), ..Progress::default() }
    }

    pub(super) fn state(&self) -> Option<Cutting> {
        self.filling.as_ref()?;
        Some(if self.held { Cutting::Held(self.levels(), self.problem.clone()) } else { Cutting::Runs(self.progress()) })
    }
}

/// The structures a building's file names.
fn keys_of(form: &Form) -> impl Iterator<Item = &str> {
    std::iter::once(form.base.as_str()).chain(form.sources.iter().map(|r| r.key.as_str()))
}

/// Whether `ready` has all the structures of `form`.
pub(super) fn has_all(ready: &Ready, form: &Form) -> bool {
    ready.style.key == form.style && keys_of(form).all(|key| ready.styled.sources.iter().any(|s| s.key == key))
}

/// Whether `all` is `part` with more levels in: what was made of the one is
/// the same of the other.
pub(super) fn goes_on(part: &Ready, all: &Ready) -> bool {
    let (part_of, all_of) = (&part.styled, &all.styled);
    part.style.key == all.style.key
        && part_of.sources.len() <= all_of.sources.len()
        && part_of.materials.len() <= all_of.materials.len()
        && part_of.sources.iter().zip(&all_of.sources).all(|(a, b)| a.key == b.key)
        && part_of.materials.iter().zip(&all_of.materials).all(|(a, b)| a.name == b.name)
}
