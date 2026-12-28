//! The rows of the History list: what waits, what is not saved, then the
//! days, and in a day the times somebody sat down to work.

use super::{Book, Filter, Stands};
use crate::app::dates;

/// Longer than this with nothing done is a new sitting.
const APART_MS: u64 = 90 * 60 * 1000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// Over a group: its words, and how many entries it has.
    Head { words: String, count: usize },
    /// Over a sitting, where its day has more than one.
    Sitting(String),
    /// An entry, by its place in the book.
    Entry(usize),
    /// A save point.
    Point(usize),
}

impl Row {
    /// Its place in the book, for a row that can be picked.
    pub fn entry(&self) -> Option<usize> {
        match self {
            Row::Entry(n) | Row::Point(n) => Some(*n),
            Row::Head { .. } | Row::Sitting(_) => None,
        }
    }
}

/// The rows of `book` that `filter` takes, when it is `now` (Unix
/// milliseconds).
pub fn of(book: &Book, filter: &Filter, now: u64) -> Vec<Row> {
    let all = book.entries();
    let taken: Vec<usize> = (0..all.len()).filter(|n| filter.takes(&all[*n])).collect();
    let mut out = Vec::new();
    for (stands, words) in [(Stands::Waiting, "Waiting for you"), (Stands::Unsaved, "Now, not saved")] {
        let of: Vec<usize> = taken.iter().copied().filter(|n| all[*n].stands == stands).collect();
        if !of.is_empty() {
            out.push(Row::Head { words: words.to_owned(), count: of.len() });
            out.extend(of.into_iter().map(Row::Entry));
        }
    }
    let kept: Vec<usize> = taken.into_iter().filter(|n| !matches!(all[*n].stands, Stands::Waiting | Stands::Unsaved)).collect();
    let mut left = kept.as_slice();
    while !left.is_empty() {
        let (heading, end) = day_of(book, left, now);
        let (day, rest) = left.split_at(end);
        left = rest;
        out.push(Row::Head { words: heading, count: day.iter().filter(|n| !all[**n].is_point()).count() });
        let sittings = sittings(book, day);
        for sitting in &sittings {
            if sittings.len() > 1 {
                out.push(Row::Sitting(hours(book, sitting)));
            }
            out.extend(sitting.iter().map(|n| if all[*n].is_point() { Row::Point(*n) } else { Row::Entry(*n) }));
        }
    }
    out
}

/// The name of the day that `list` begins in, and how many of `list` are of
/// it. `list` goes one way through time, so its day is felt for and not gone
/// through.
pub fn day_of(book: &Book, list: &[usize], now: u64) -> (String, usize) {
    let heading = |n: usize| list.get(n).map(|n| dates::day_heading(book.entries()[*n].at, now));
    let Some(first) = heading(0) else { return (String::new(), 0) };
    let same = |n: usize| heading(n).as_ref() == Some(&first);
    let mut reach = 1;
    while same(reach) {
        reach *= 2;
    }
    // It ends between the last that was of the day and the first that was not.
    let (mut within, mut past) = (reach / 2, reach.min(list.len()));
    while past - within > 1 {
        let half = within + (past - within) / 2;
        if same(half) { within = half } else { past = half }
    }
    (first, past.max(1))
}

/// A day's entries, the newest first, split where nothing was done for long.
fn sittings<'a>(book: &Book, day: &'a [usize]) -> Vec<&'a [usize]> {
    let mut out = Vec::new();
    let mut from = 0;
    for n in 1..day.len() {
        if book.entries()[day[n - 1]].at.saturating_sub(book.entries()[day[n]].at) > APART_MS {
            out.push(&day[from..n]);
            from = n;
        }
    }
    out.push(&day[from..]);
    out
}

/// "09:12 to 11:40", or the one time.
fn hours(book: &Book, sitting: &[usize]) -> String {
    let at = |n: Option<&usize>| {
        let (_, _, _, h, m) = dates::local_time(n.map_or(0, |n| book.entries()[*n].at));
        format!("{h:02}:{m:02}")
    };
    let (from, to) = (at(sitting.last()), at(sitting.first()));
    if from == to { from } else { format!("{from} to {to}") }
}

#[cfg(test)]
mod tests {
    use super::super::Entry;
    use super::*;

    const HOUR: u64 = 3_600_000;
    /// Noon at Greenwich, 27 December 2026.
    const NOON: u64 = 1_798_372_800_000;

    fn entry(hours_ago: u64, stands: Stands) -> Entry {
        Entry { key: format!("{hours_ago}"), words: "Hill raised".into(), at: NOON - hours_ago * HOUR, stands, ..Entry::default() }
    }

    fn book(entries: Vec<Entry>) -> Book {
        Book::new(entries.into_iter().map(Into::into).collect())
    }

    #[test]
    fn a_day_ends_where_going_through_it_says_it_does() {
        for count in [1, 2, 3, 7, 24, 40, 100] {
            let book = book((0..count).map(|n| entry(n, Stands::Kept)).collect());
            let list: Vec<usize> = (0..count as usize).collect();
            let mut from = 0;
            while from < list.len() {
                let (heading, much) = day_of(&book, &list[from..], NOON);
                let through = list[from..].iter().take_while(|n| dates::day_heading(book.entries()[**n].at, NOON) == heading).count();
                assert_eq!(much, through, "{count} entries, from {from}");
                from += much;
            }
        }
    }

    fn heads(rows: &[Row]) -> Vec<usize> {
        rows.iter().filter_map(|r| if let Row::Head { count, .. } = r { Some(*count) } else { None }).collect()
    }

    #[test]
    fn what_waits_and_what_is_not_saved_come_before_the_days() {
        let book = book(vec![
            entry(0, Stands::Unsaved),
            entry(1, Stands::Waiting),
            entry(1, Stands::Kept),
            entry(1, Stands::Point { by_itself: false }),
            entry(48, Stands::Undone),
        ]);
        let rows = of(&book, &Filter::default(), NOON);
        assert!(matches!(&rows[0], Row::Head { words, count: 1 } if words == "Waiting for you"));
        assert_eq!(rows[1], Row::Entry(1));
        assert!(matches!(&rows[2], Row::Head { words, .. } if words == "Now, not saved"));
        assert_eq!(rows[3], Row::Entry(0));
        assert_eq!(&rows[5..7], &[Row::Entry(2), Row::Point(3)]);
        assert_eq!(rows.last(), Some(&Row::Entry(4)));
        assert_eq!(heads(&rows), [1, 1, 1, 1], "a save point is no entry of its day");
    }

    #[test]
    fn a_day_with_a_long_break_has_two_sittings() {
        // Close together in time, so in one day wherever this runs but for
        // the few zones where it is midnight between them.
        let two = book(vec![entry(0, Stands::Kept), entry(2, Stands::Kept), entry(2, Stands::Kept)]);
        assert_eq!(sittings(&two, &[0, 1, 2]), [&[0][..], &[1, 2][..]]);
        let one = book(vec![entry(1, Stands::Kept), entry(1, Stands::Kept)]);
        assert_eq!(sittings(&one, &[0, 1]).len(), 1);
    }

    #[test]
    fn a_search_that_finds_nothing_leaves_no_heading() {
        let book = book(vec![entry(0, Stands::Kept)]);
        assert!(of(&book, &Filter { find: "rifle".into(), ..Filter::default() }, NOON).is_empty());
    }
}
