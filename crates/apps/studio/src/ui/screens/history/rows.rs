//! Which of the book's grouped rows the History pane shows.

use std::collections::HashSet;

use crate::app::dates;
use crate::app::past::rows::{self, Row};
use crate::app::past::{Book, Entry, Filter, Stands};

/// What a heading stands over: what waits, what is not saved, or a local
/// calendar date whose identity survives changes to the heading.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum Day {
    Waiting,
    Unsaved,
    Date(i64, u32, u32),
    Unknown,
}

impl Day {
    pub(super) fn of(entry: &Entry) -> Self {
        match entry.stands {
            Stands::Waiting => Self::Waiting,
            Stands::Unsaved => Self::Unsaved,
            _ => Self::at(entry.at),
        }
    }

    pub(super) fn at(ms: u64) -> Self {
        if ms == 0 {
            return Self::Unknown;
        }
        let (year, month, day, ..) = dates::local_time(ms);
        Self::Date(year, month, day)
    }

    pub(super) fn id(self) -> String {
        match self {
            Self::Waiting => "history-day-waiting".into(),
            Self::Unsaved => "history-day-unsaved".into(),
            Self::Date(year, month, day) => format!("history-day-{year:04}-{month:02}-{day:02}"),
            Self::Unknown => "history-day-unknown".into(),
        }
    }
}

#[derive(Default)]
pub(super) struct Rows {
    all: Vec<(Row, Option<Day>)>,
    visible: Vec<usize>,
    folded: HashSet<Day>,
}

impl Rows {
    pub(super) fn read(&mut self, book: &Book, filter: &Filter, now: u64) {
        // The first entry after a heading identifies its day, even when a
        // sitting heading stands between them.
        let mut next_entry: Option<usize> = None;
        self.all = rows::of(book, filter, now)
            .into_iter()
            .rev()
            .map(|row| {
                let day = match &row {
                    Row::Head { .. } => next_entry.take().map(|n| Day::of(&book.entries()[n])),
                    Row::Entry(n) | Row::Point(n) => {
                        next_entry = Some(*n);
                        None
                    }
                    Row::Sitting(_) => None,
                };
                (row, day)
            })
            .collect();
        self.all.reverse();
        self.show_open_days();
    }

    pub(super) fn is_open(&self, day: Day) -> bool {
        !self.folded.contains(&day)
    }

    pub(super) fn toggle(&mut self, day: Day) {
        if !self.folded.remove(&day) {
            self.folded.insert(day);
        }
        self.show_open_days();
    }

    /// Open the day of a pick made outside the list.
    pub(super) fn reveal(&mut self, entry: usize) -> bool {
        if self.folded.is_empty() {
            return false;
        }
        let Some((at, _)) = self.all.iter().enumerate().find(|(_, (row, _))| row.entry() == Some(entry)) else {
            return false;
        };
        let day = self.all[..at].iter().rev().find(|(row, _)| matches!(row, Row::Head { .. })).and_then(|(_, day)| *day);
        if !day.is_some_and(|day| self.folded.remove(&day)) {
            return false;
        }
        self.show_open_days();
        true
    }

    fn show_open_days(&mut self) {
        self.visible.clear();
        let mut open = true;
        for (n, (row, day)) in self.all.iter().enumerate() {
            if matches!(row, Row::Head { .. }) {
                open = day.is_none_or(|day| !self.folded.contains(&day));
                self.visible.push(n);
            } else if open {
                self.visible.push(n);
            }
        }
    }

    pub(super) fn get(&self, n: usize) -> &(Row, Option<Day>) {
        &self.all[self.visible[n]]
    }

    pub(super) fn visible(&self) -> impl ExactSizeIterator<Item = &Row> {
        self.visible.iter().map(|&n| &self.all[n].0)
    }

    pub(super) fn entries(&self) -> impl Iterator<Item = usize> {
        self.visible().filter_map(Row::entry)
    }
}
