//! Which of a level's steps were made while a game ran, and the rows they
//! are shown as (docs/tools/play-changes/play-changes.md).
//!
//! An editor's documents number their steps on one counter. [`Rounds`]
//! remembers what the counter said as each round of play started and ended,
//! so a step was made during play when its number lies in one of those
//! spans. [`rows`] gives the steps as a person made them: those that go
//! together are one row, and a step that was put back is none, nor is the
//! step that put it back.

use std::collections::BTreeSet;

/// The steps of one round: those numbered past `after`, up to `to`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Span {
    after: u64,
    /// `None` while the round runs.
    to: Option<u64>,
}

/// The rounds played on the open level, and what of them is settled.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rounds {
    level: Option<u64>,
    spans: Vec<Span>,
    kept: BTreeSet<u64>,
}

impl Rounds {
    /// Says how things stand: which level is open, whether it is being
    /// played, and the number of the newest step. Another level has none of
    /// the rounds of the one before. `true` as a round starts: the step
    /// being made has to end there, or it would be of both.
    pub fn follow(&mut self, level: u64, plays: bool, newest: u64) -> bool {
        if self.level != Some(level) {
            *self = Self { level: Some(level), ..Self::default() };
        }
        let runs = self.spans.last().is_some_and(|span| span.to.is_none());
        if plays == runs {
            return false;
        }
        if plays {
            self.spans.push(Span { after: newest, to: None });
            return true;
        }
        if let Some(span) = self.spans.last_mut() {
            span.to = Some(newest);
        }
        self.spans.retain(|span| span.to != Some(span.after));
        false
    }

    /// Whether a round was played whose steps may be asked for.
    pub fn any(&self) -> bool {
        !self.spans.is_empty()
    }

    /// Whether step `serial` was made during play, and is not settled.
    pub fn has(&self, serial: u64) -> bool {
        self.spans.iter().any(|span| serial > span.after && span.to.is_none_or(|to| serial <= to)) && !self.kept.contains(&serial)
    }

    /// The steps `serials` are settled: a person keeps them.
    pub fn keep(&mut self, serials: impl IntoIterator<Item = u64>) {
        self.kept.extend(serials);
    }

    /// The level was saved with every step up to `newest`: all of them are
    /// kept.
    pub fn saved(&mut self, newest: u64) {
        for span in &mut self.spans {
            span.after = span.after.max(newest);
        }
        self.spans.retain(|span| span.to.is_none_or(|to| to > span.after));
        self.kept.retain(|serial| *serial > newest);
    }
}

/// A step of one of the documents `D`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step<D> {
    pub serial: u64,
    pub doc: D,
    pub label: String,
}

/// A change as a person made it: one step, or those that go together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row<D> {
    /// The number of its first step, which is the row's own.
    pub id: u64,
    pub label: String,
    /// Its steps, the newest first.
    pub steps: Vec<(D, u64)>,
}

/// The rows of those `steps` that `during` says were made during play, the
/// newest first. `goes_with` gives the numbers a step goes together with,
/// and what they are called; a row has all of them that still stand.
/// `put_back` are the steps that were put back, each with the step that did
/// it.
pub fn rows<D: Clone>(
    mut steps: Vec<Step<D>>, put_back: &[(u64, u64)], during: impl Fn(u64) -> bool, goes_with: impl Fn(u64) -> Option<(Vec<u64>, String)>,
) -> Vec<Row<D>> {
    let gone: BTreeSet<u64> = put_back.iter().flat_map(|(step, by)| [*step, *by]).collect();
    steps.retain(|step| !gone.contains(&step.serial));
    steps.sort_by_key(|step| std::cmp::Reverse(step.serial));
    let mut taken = BTreeSet::new();
    let mut out = Vec::new();
    for step in &steps {
        if taken.contains(&step.serial) || !during(step.serial) {
            continue;
        }
        let (with, label) = goes_with(step.serial).unwrap_or_else(|| (Vec::new(), step.label.clone()));
        let of: Vec<_> = steps.iter()
            .filter(|other| other.serial == step.serial || with.contains(&other.serial) && !taken.contains(&other.serial))
            .map(|other| (other.doc.clone(), other.serial))
            .collect();
        taken.extend(of.iter().map(|(_, serial)| *serial));
        out.push(Row { id: of.last().map_or(step.serial, |(_, serial)| *serial), label, steps: of });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(serials: &[u64]) -> Vec<Step<char>> {
        serials.iter().map(|serial| Step { serial: *serial, doc: 'a', label: format!("step {serial}") }).collect()
    }

    fn ids(rows: &[Row<char>]) -> Vec<u64> {
        rows.iter().map(|row| row.id).collect()
    }

    #[test]
    fn only_steps_made_while_a_round_ran_are_of_play() {
        let mut rounds = Rounds::default();
        assert!(!rounds.follow(1, false, 2));
        assert!(!rounds.any());
        assert!(rounds.follow(1, true, 2), "a round starts");
        assert!(!rounds.follow(1, true, 4), "and goes on");
        assert!(rounds.has(4) && rounds.has(5), "it still runs");
        rounds.follow(1, false, 4);
        assert_eq!((1..=6).filter(|n| rounds.has(*n)).collect::<Vec<_>>(), [3, 4]);
        // A second round of the same level adds its own.
        rounds.follow(1, true, 6);
        rounds.follow(1, false, 7);
        assert_eq!((1..=9).filter(|n| rounds.has(*n)).collect::<Vec<_>>(), [3, 4, 7]);
    }

    #[test]
    fn a_round_with_no_changes_leaves_nothing() {
        let mut rounds = Rounds::default();
        rounds.follow(1, true, 5);
        rounds.follow(1, false, 5);
        assert!(!rounds.any());
    }

    #[test]
    fn another_level_starts_afresh_and_a_round_on_it_is_its_own() {
        let mut rounds = Rounds::default();
        rounds.follow(1, true, 0);
        assert!(rounds.follow(2, true, 3), "the game took the next level with it");
        assert!(!rounds.has(3) && rounds.has(4));
        rounds.follow(3, false, 9);
        assert!(!rounds.any());
    }

    #[test]
    fn what_is_kept_or_saved_is_settled() {
        let mut rounds = Rounds::default();
        rounds.follow(1, true, 0);
        rounds.keep([2]);
        assert_eq!((1..=4).filter(|n| rounds.has(*n)).collect::<Vec<_>>(), [1, 3, 4]);
        rounds.saved(3);
        assert_eq!((1..=5).filter(|n| rounds.has(*n)).collect::<Vec<_>>(), [4, 5], "the round goes on past the save");
        rounds.follow(1, false, 5);
        rounds.saved(5);
        assert!(!rounds.any());
    }

    #[test]
    fn a_row_is_a_change_as_it_was_made() {
        let with = |serial| [3, 4].contains(&serial).then(|| (vec![3, 4], "warm the light".to_owned()));
        let rows = rows(steps(&[1, 2, 3, 4, 5]), &[], |serial| serial > 1, with);
        assert_eq!(ids(&rows), [5, 3, 2]);
        assert_eq!(rows[1].label, "warm the light");
        assert_eq!(rows[1].steps, [('a', 4), ('a', 3)], "the newest first");
        assert_eq!(rows[0].label, "step 5");
    }

    #[test]
    fn a_change_that_began_before_the_round_is_whole() {
        let with = |serial| [2, 3].contains(&serial).then(|| (vec![2, 3], "lay a road".to_owned()));
        let rows = rows(steps(&[1, 2, 3]), &[], |serial| serial > 2, with);
        assert_eq!((ids(&rows), rows[0].steps.len()), (vec![2], 2));
    }

    #[test]
    fn a_step_put_back_and_what_put_it_back_are_no_rows() {
        let made = steps(&[1, 2, 3]);
        assert_eq!(ids(&rows(made.clone(), &[(1, 3)], |_| true, |_| None)), [2]);
        assert_eq!(ids(&rows(made, &[], |_| true, |_| None)), [3, 2, 1], "Undo of the putting back shows it again");
    }
}
