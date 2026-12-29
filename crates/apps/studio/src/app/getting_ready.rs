//! The disc being read for the tag library, level by level, and the page
//! that shows it (docs/apps/studio/home.md, "Getting ready").
//!
//! The first time there are two readings: the levels off the disc
//! (`app::workspace`), then what their tags use (`app::graph`). A later
//! start has only the second, and none at all when the library is kept.
//! [`App::reading`] is both as one; nothing here is guessed: a reader that
//! does not say how far it is into a level has no share for it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::App;
use super::ready_work::Kind;
use super::shell::{LinkPage, Page};

/// A reading over sooner than this opens no tab.
const MOMENT: Duration = Duration::from_millis(400);

/// Which of the two readings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    /// The levels, off the disc.
    Disc,
    /// What the tags of the levels read use.
    Tags,
}

/// Whether a level is read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Level {
    Read,
    /// Being read: how far, 0 to 1, when the reader says.
    Now(Option<f32>),
    Waiting,
}

/// How far the reading is.
#[derive(Clone, Debug)]
pub(crate) struct Reading {
    pub stage: Stage,
    /// The maps in the order they are read. Empty until that is known.
    pub order: Arc<[String]>,
    pub done: usize,
    /// How many there are, and 0 until they are counted.
    pub of: usize,
    /// How far into the one being read, when the reader says.
    pub part: Option<f32>,
    /// Nothing was kept before it, so it is the only time.
    pub first: bool,
    /// Both readings are in this run.
    pub both: bool,
}

impl Reading {
    /// How much of it is done, 0 to 1. None until the levels are counted.
    pub fn share(&self) -> Option<f32> {
        let of = Some(self.of).filter(|of| *of > 0)? as f32;
        let here = ((self.done as f32 + self.part.unwrap_or(0.0)) / of).min(1.0);
        Some(match (self.both, self.stage) {
            (false, _) => here,
            (true, Stage::Disc) => here * 0.5,
            (true, Stage::Tags) => 0.5 + here * 0.5,
        })
    }

    /// How much of it is done, in hundredths, for the tab.
    pub fn percent(&self) -> Option<u32> {
        // Not 100 until it is over.
        self.share().map(|share| ((share * 100.0) as u32).min(99))
    }

    /// How many levels are read: all of them once their tags are.
    pub fn levels_read(&self) -> usize {
        if self.both && self.stage == Stage::Tags { self.of } else { self.done }
    }

    /// Whether the level called `stem` is read. One that is not in the
    /// order needs no reading.
    pub fn level(&self, stem: &str) -> Level {
        if self.both && self.stage == Stage::Tags {
            return Level::Read;
        }
        if self.of == 0 {
            return Level::Waiting;
        }
        match self.order.iter().position(|s| s.eq_ignore_ascii_case(stem)) {
            Some(at) if at == self.done => Level::Now(self.part),
            Some(at) if at > self.done => Level::Waiting,
            _ => Level::Read,
        }
    }

    /// The map being read.
    pub fn next(&self) -> Option<&str> {
        self.order.get(self.done).map(String::as_str)
    }
}

/// Why the reading stopped, and which of the two did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Failure {
    pub stage: Stage,
    pub why: String,
}

/// The page's part of [`App`].
#[derive(Default)]
pub struct GettingReady {
    /// The run under way: when it was first seen, and as it last was.
    run: Option<(Instant, Reading)>,
    /// The run has had its tab.
    told: bool,
    /// The last run's, until it is tried again.
    failed: Option<Failure>,
    /// Its tab opens with no wait: a reading held for a test or a picture.
    at_once: bool,
}

impl App {
    /// The disc being read for the tag library. None when it is not.
    pub(crate) fn reading(&self) -> Option<Reading> {
        let last = self.getting_ready.run.as_ref().map(|(_, last)| last);
        let after_disc = last.is_some_and(|r| r.both);
        let first = last.is_some_and(|r| r.first);
        if let Some(disc) = self.workspace.disc_reading() {
            return Some(Reading {
                stage: Stage::Disc, order: disc.order, done: disc.done, of: disc.of, part: None, first: disc.first, both: true,
            });
        }
        if let Some(index) = self.index_reading() {
            return Some(Reading {
                stage: Stage::Tags, of: index.order.len(), order: index.order, done: index.done, part: Some(index.part),
                first: first || index.first, both: after_disc,
            });
        }
        // Between the two, or begun again, before the maps are counted.
        let last = last.filter(|_| self.index_status()["state"] == "building")?;
        Some(Reading { stage: Stage::Tags, done: 0, part: None, ..last.clone() })
    }

    /// Why the last reading stopped, while its page still says so.
    pub(crate) fn reading_failed(&self) -> Option<&Failure> {
        self.getting_ready.failed.as_ref()
    }

    /// Bring the Getting ready page forward, opening its tab.
    pub(crate) fn show_getting_ready(&mut self) {
        self.open_link_page(LinkPage::GettingReady);
    }

    /// Read again after a failure.
    pub(crate) fn read_again(&mut self) {
        let Some(failed) = self.getting_ready.failed.take() else { return };
        match failed.stage {
            Stage::Disc => {
                if let Err(why) = self.workspace_extract(None, None, false, None) {
                    self.getting_ready.failed = Some(Failure { stage: Stage::Disc, why: why.to_string() });
                }
            }
            Stage::Tags => {
                self.invalidate_index();
                self.start_index();
            }
        }
    }

    /// Hold the library as being built, `done` of `order` read, for a test
    /// or a picture of the page.
    pub(crate) fn hold_reading(&mut self, order: &[&str], done: usize) {
        *self.getting_ready = GettingReady { at_once: true, ..GettingReady::default() };
        self.hold_index_at(order, done);
        // The work under the levels tells of the same reading.
        let next = order.get(done).copied().unwrap_or_default();
        self.ready_work.hold(&[(Kind::Tags, done as u64, order.len() as u64, next)]);
    }

    /// Hold a reading that stopped, for a picture of the page.
    pub(crate) fn hold_reading_failed(&mut self, why: &str) {
        self.invalidate_index();
        *self.getting_ready = GettingReady {
            failed: Some(Failure { stage: Stage::Tags, why: why.to_owned() }),
            ..GettingReady::default()
        };
    }

    /// Let go of what [`Self::hold_reading`] or
    /// [`Self::hold_reading_failed`] held.
    pub(crate) fn let_reading_go(&mut self) {
        *self.getting_ready = GettingReady::default();
        self.close_getting_ready();
        self.ready_work.over(Kind::Tags, Ok(()));
        self.invalidate_index();
        self.start_index();
    }

    /// Bring Home forward at the start of ick when nothing else is open,
    /// in the place of the empty document area.
    pub fn start_on_home(&mut self) {
        let nothing = self.frame.chain.current().is_none() && self.front_tab_name().is_none();
        if nothing && self.home_front() {
            self.show_home();
        }
    }

    /// Open the page's tab when a reading begins that the library waits
    /// for, and close it when that is over. Once a frame, after the readers
    /// are polled.
    pub(crate) fn tick_getting_ready(&mut self) {
        let Some(reading) = self.reading() else {
            if let Some((_, last)) = self.getting_ready.run.take() {
                self.reading_over(last.stage);
            }
            return;
        };
        // Levels read again while the old library is still listed are the
        // status line's: the tab is for a library that is not there.
        let waited_for = reading.first || reading.stage == Stage::Tags;
        let ready = &mut *self.getting_ready;
        ready.failed = None;
        let run = ready.run.get_or_insert_with(|| (Instant::now(), reading.clone()));
        run.1 = reading;
        let due = ready.at_once || run.0.elapsed() >= MOMENT;
        if waited_for && due && !std::mem::replace(&mut ready.told, true) {
            // In front of Home, and behind anything the person has open.
            if self.home_front() {
                self.show_getting_ready();
            } else {
                self.add_link_page(LinkPage::GettingReady);
            }
        }
    }

    fn reading_over(&mut self, stage: Stage) {
        self.getting_ready.told = false;
        let why = match stage {
            Stage::Disc => self.workspace.extraction_error(),
            Stage::Tags => self.index_error(),
        };
        if let Some(why) = why {
            self.getting_ready.failed = Some(Failure { stage, why: why.to_owned() });
            return;
        }
        self.close_getting_ready();
    }

    /// The page has nothing more to say: its tab goes, and Home comes
    /// forward if it was in front.
    pub(crate) fn close_getting_ready(&mut self) {
        let front = self.front_page() == Page::Link(LinkPage::GettingReady);
        self.close_link_page(LinkPage::GettingReady);
        if front {
            self.show_home();
        }
    }
}

#[cfg(test)]
#[path = "getting_ready_tests.rs"]
mod tests;
