//! The complaints of one run of a level, the same ones joined.

use crate::{Level, Report, Said};

/// The time a complaint is read at.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Now {
    /// Seconds the level has run, when the game says.
    pub level: Option<f32>,
    /// Seconds on a clock of the reader's that never goes back.
    pub reader: f64,
}

/// Seconds until a line over the level fades, and until it has gone.
pub const FADES: f64 = 12.0;
pub const GONE: f64 = 20.0;
/// How strong a line is once it has faded.
const FAINT: f32 = 0.42;
/// Seconds the change to faint takes.
const EASE: f64 = 1.0;

/// How strong a line last heard `age` seconds ago is drawn. None when it has
/// gone from the picture.
pub fn strength(age: f64) -> Option<f32> {
    if age >= GONE {
        return None;
    }
    let faded = ((age - FADES) / EASE).clamp(0.0, 1.0) as f32;
    Some(1.0 - faded + FAINT * faded)
}

/// The most kept: a game that says a new thing each time must not fill the
/// list. The oldest goes first.
const MOST: usize = 512;

/// What one run of a level has said, in the order it was first said.
#[derive(Clone, Debug, Default)]
pub struct Reports {
    rows: Vec<Report>,
    next: u64,
    /// Goes up with each change of [`Self::rows`].
    changes: u64,
}

impl Reports {
    /// Takes `said`, joined to the complaint that is the same.
    pub fn add(&mut self, said: Said, now: Now) {
        self.changes += 1;
        if let Some(row) = self.rows.iter_mut().find(|r| {
            r.kind == said.kind && r.subject == said.subject && r.said == said.said && r.at == said.at
        }) {
            row.times += 1;
            row.last = now.level;
            row.heard = now.reader;
            row.level = row.level.max(said.level);
            return;
        }
        if self.rows.len() == MOST {
            self.rows.remove(0);
        }
        self.next += 1;
        self.rows.push(Report {
            id: self.next,
            level: said.level,
            kind: said.kind,
            subject: said.subject,
            said: said.said,
            sentence: said.sentence,
            field: said.field,
            at: said.at,
            position: None,
            times: 1,
            first: now.level,
            last: now.level,
            raw: said.raw,
            came: now.reader,
            heard: now.reader,
        });
    }

    /// Another run of the level, or another level: nothing said before
    /// stands. The numbers go on, so an old one names nothing new.
    pub fn clear(&mut self) {
        if !self.rows.is_empty() {
            self.rows.clear();
            self.changes += 1;
        }
    }

    /// Leaves out what `stands` says no more, as the same level begins again.
    pub fn keep(&mut self, stands: impl Fn(&Report) -> bool) {
        let had = self.rows.len();
        self.rows.retain(stands);
        self.changes += u64::from(self.rows.len() != had);
    }

    pub fn rows(&self) -> &[Report] {
        &self.rows
    }

    pub fn get(&self, id: u64) -> Option<&Report> {
        self.rows.iter().find(|r| r.id == id)
    }

    /// Puts the place found for each row's subject beside it.
    pub fn place(&mut self, find: impl Fn(&Report) -> Option<[f32; 3]>) {
        for i in 0..self.rows.len() {
            let position = find(&self.rows[i]);
            if self.rows[i].position != position {
                self.rows[i].position = position;
                self.changes += 1;
            }
        }
    }

    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// The lines over the level at `now`, the newest last, at most `most`,
    /// with how strong each is. `held` is under the pointer and stays.
    pub fn lines(&self, now: f64, everything: bool, most: usize, held: Option<u64>) -> Vec<(&Report, f32)> {
        let mut lines: Vec<_> = self
            .rows
            .iter()
            .filter(|r| everything || r.kind.of_level())
            .filter_map(|r| {
                let strong = if held == Some(r.id) { Some(1.0) } else { strength(now - r.heard) };
                strong.map(|s| (r, s))
            })
            .collect();
        lines.drain(..lines.len().saturating_sub(most));
        lines
    }

    /// How many errors and warnings, those of the program itself only with
    /// `everything`.
    pub fn count(&self, everything: bool) -> (usize, usize) {
        let of = |level| self.rows.iter().filter(|r| r.level == level && (everything || r.kind.of_level())).count();
        (of(Level::Error), of(Level::Warning))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Kind, Subject};

    fn said(name: &str, words: &str) -> Said {
        Said {
            level: Level::Warning,
            kind: Kind::Model,
            subject: Subject::Name(name.into()),
            said: words.into(),
            sentence: format!("It {words}"),
            field: None,
            at: None,
            raw: words.into(),
        }
    }

    fn at(level: f32) -> Now {
        Now { level: Some(level), reader: 100.0 + f64::from(level) }
    }

    #[test]
    fn the_same_complaint_is_one_line_with_a_count() {
        let mut all = Reports::default();
        all.add(said("warthog", "has no sound"), at(3.0));
        all.add(said("ghost", "has no sound"), at(4.0));
        all.add(said("warthog", "has no sound"), at(42.0));
        let rows: Vec<_> = all.rows().iter().map(|r| (r.id, r.times, r.first_words(), r.last)).collect();
        assert_eq!(rows, [(1, 2, "0:03".to_owned(), Some(42.0)), (2, 1, "0:04".to_owned(), Some(4.0))]);
        assert_eq!(all.count(false), (0, 2));
    }

    #[test]
    fn a_complaint_that_gets_worse_is_the_worse_one() {
        let mut all = Reports::default();
        all.add(said("warthog", "x"), at(0.0));
        all.add(Said { level: Level::Error, ..said("warthog", "x") }, at(1.0));
        assert_eq!(all.count(false), (1, 0));
    }

    #[test]
    fn a_line_fades_and_goes_and_the_one_under_the_pointer_stays() {
        let mut all = Reports::default();
        all.add(said("warthog", "x"), at(0.0));
        all.add(said("ghost", "y"), at(15.0));
        let shown = |now: f64, held| all.lines(now, false, 9, held).iter().map(|(r, s)| (r.id, *s)).collect::<Vec<_>>();
        assert_eq!(shown(116.0, None), [(1, FAINT), (2, 1.0)]);
        assert_eq!(shown(121.0, None), [(2, 1.0)]);
        assert_eq!(shown(121.0, Some(1)), [(1, 1.0), (2, 1.0)]);
        assert!(shown(200.0, None).is_empty());
    }

    #[test]
    fn the_newest_lines_are_kept_and_the_programs_own_are_left_out() {
        let mut all = Reports::default();
        for n in 0..5 {
            all.add(said("warthog", &n.to_string()), at(n as f32));
        }
        all.add(Said { kind: Kind::Program, ..said("a", "b") }, at(5.0));
        let ids = |everything| all.lines(105.0, everything, 2, None).iter().map(|(r, _)| r.id).collect::<Vec<_>>();
        assert_eq!(ids(false), [4, 5]);
        assert_eq!(ids(true), [5, 6]);
        assert_eq!((all.count(false), all.count(true)), ((0, 5), (0, 6)));
    }

    #[test]
    fn another_run_starts_empty_and_takes_new_numbers() {
        let mut all = Reports::default();
        all.add(said("a", "b"), at(0.0));
        all.clear();
        all.add(said("a", "b"), at(0.0));
        assert_eq!((all.rows().len(), all.rows()[0].id, all.rows()[0].times), (1, 2, 1));
        assert!(all.get(1).is_none());
    }

    #[test]
    fn what_no_longer_stands_is_left_out_and_only_that_is_a_change() {
        let mut all = Reports::default();
        all.add(said("a", "b"), at(0.0));
        all.add(said("c", "d"), at(0.0));
        let changes = all.changes();
        all.keep(|_| true);
        assert_eq!(all.changes(), changes);
        all.keep(|r| r.id == 2);
        assert_eq!((all.rows().len(), all.changes()), (1, changes + 1));
    }

    #[test]
    fn a_place_is_kept_and_only_a_new_one_is_a_change() {
        let mut all = Reports::default();
        all.add(said("a", "b"), at(0.0));
        all.place(|_| Some([1.0, 2.0, 3.0]));
        let changes = all.changes();
        all.place(|_| Some([1.0, 2.0, 3.0]));
        assert_eq!((all.changes(), all.rows()[0].position), (changes, Some([1.0, 2.0, 3.0])));
    }

    #[test]
    fn a_game_that_never_repeats_itself_does_not_fill_the_list() {
        let mut all = Reports::default();
        for n in 0..MOST + 3 {
            all.add(said("a", &n.to_string()), at(0.0));
        }
        assert_eq!((all.rows().len(), all.rows()[0].id), (MOST, 4));
    }
}
