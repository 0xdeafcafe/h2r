//! A journal read from its end, so many changes at a time: the newest are
//! there at once however long it is. A change whose text was read before is
//! not read again.

use std::collections::HashSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::Arc;

use super::{Change, FILE, FORMAT, path};

/// How every change begins, as [`super::write`] writes them.
const FIRST: &str = "- id: ";
/// The line over the first change.
const OVER: &str = "changes:";

/// A change, and the mark of its text.
pub type Marked = (u64, Arc<Change>);

/// A journal's text, cut into its changes.
#[derive(Debug, Default)]
pub struct Pages {
    text: String,
    /// Where each change begins, the oldest first.
    starts: Vec<usize>,
    /// How many of them were not taken yet.
    left: usize,
    /// How many were read from their text, and not known from before.
    pub parsed: usize,
}

impl Pages {
    /// The journal of package folder `dir`; an empty one where it has none.
    pub fn open(dir: &Path) -> Result<Self, String> {
        let file = path(dir);
        match hostfs::read_to_string(&file) {
            Ok(text) => Self::of(text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("{}: {e}", file.display())),
        }
    }

    /// `text` cut into its changes. One that somebody laid out in another
    /// way is refused: [`super::parse`] reads it whole.
    pub fn of(text: String) -> Result<Self, String> {
        let mut starts = Vec::new();
        let mut at = 0;
        for line in text.split_inclusive('\n') {
            if line.starts_with(FIRST) {
                starts.push(at);
            }
            at += line.len();
        }
        let head = &text[..starts.first().copied().unwrap_or(text.len())];
        let mut over = head.lines().map(str::trim_end).filter(|line| !line.trim().is_empty() && !line.starts_with('#'));
        let format = over.next();
        let fits = match (format, over.next(), over.next()) {
            (None, ..) => starts.is_empty(),
            (Some(format), changes, None) => {
                let said = format.strip_prefix("format:").and_then(|f| f.trim().parse::<u32>().ok());
                said == Some(FORMAT) && match changes {
                    Some(changes) => (changes == OVER && !starts.is_empty()) || changes == "changes: []",
                    None => starts.is_empty(),
                }
            }
            _ => false,
        };
        if !fits {
            return Err(format!("{FILE} is not laid out as Studio writes it"));
        }
        let left = starts.len();
        Ok(Self { text, starts, left, parsed: 0 })
    }

    /// How many changes the journal has.
    pub fn len(&self) -> usize {
        self.starts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.starts.is_empty()
    }

    /// How many of them were not taken yet, all older than those that were.
    pub fn left(&self) -> usize {
        self.left
    }

    /// The next `most` changes back, the oldest of them first. `known`
    /// answers a change by its mark, where it was read before.
    pub fn older(&mut self, most: usize, known: &dyn Fn(u64) -> Option<Arc<Change>>) -> Result<Vec<Marked>, String> {
        let from = self.left.saturating_sub(most);
        let mut out = Vec::with_capacity(self.left - from);
        for n in from..self.left {
            let end = self.starts.get(n + 1).copied().unwrap_or(self.text.len());
            let text = &self.text[self.starts[n]..end];
            let mut mark = DefaultHasher::new();
            text.hash(&mut mark);
            let mark = mark.finish();
            let change = match known(mark) {
                Some(change) => change,
                None => {
                    self.parsed += 1;
                    let mut one: Vec<Change> = serde_yaml_ng::from_str(text).map_err(|e| format!("{FILE}: {e}"))?;
                    match (one.pop(), one.is_empty()) {
                        (Some(change), true) => Arc::new(change),
                        _ => return Err(format!("{FILE} is not laid out as Studio writes it")),
                    }
                }
            };
            out.push((mark, change));
        }
        self.left = from;
        Ok(out)
    }
}

/// The id in the first line of a change's text.
fn id_of(text: &str) -> &str {
    let line = text.lines().next().unwrap_or_default();
    line.strip_prefix(FIRST).unwrap_or_default().trim().trim_matches(['\'', '"'])
}

/// The id of the last change of package folder `dir`, with none of them
/// read. None where it has none.
pub fn last_id(dir: &Path) -> Result<Option<String>, String> {
    match Pages::open(dir) {
        Ok(pages) => Ok(pages.starts.last().map(|at| id_of(&pages.text[*at..]).to_owned())),
        Err(_) => Ok(super::read(dir)?.changes.pop().map(|c| c.id)),
    }
}

impl Pages {
    /// The id the next change gets: one past the largest.
    pub(super) fn next_id(&self) -> String {
        let number = |at: &usize| id_of(&self.text[*at..]).strip_prefix("c-")?.parse::<u32>().ok();
        format!("c-{:04}", self.starts.iter().filter_map(number).max().unwrap_or(0) + 1)
    }

    /// The journal's text with `change` after the others.
    pub(super) fn with(mut self, change: &Change) -> Result<String, String> {
        if self.starts.is_empty() {
            self.text = format!("format: {FORMAT}\n{OVER}\n");
        } else if !self.text.ends_with('\n') {
            self.text.push('\n');
        }
        self.text.push_str(&one(change)?);
        Ok(self.text)
    }

    /// The journal's text with change `id` as `edit` leaves it, and that
    /// change. None where it is not there.
    pub(super) fn edited(self, id: &str, edit: impl FnOnce(&mut Change)) -> Result<Option<(String, Change)>, String> {
        let Some(n) = self.starts.iter().position(|at| id_of(&self.text[*at..]) == id) else { return Ok(None) };
        let (from, to) = (self.starts[n], self.starts.get(n + 1).copied().unwrap_or(self.text.len()));
        let mut all: Vec<Change> = serde_yaml_ng::from_str(&self.text[from..to]).map_err(|e| format!("{FILE}: {e}"))?;
        let Some(change) = all.first_mut() else { return Ok(None) };
        edit(change);
        let text = all.iter().map(one).collect::<Result<String, _>>()?;
        Ok(Some((format!("{}{text}{}", &self.text[..from], &self.text[to..]), all.swap_remove(0))))
    }
}

/// `change` as it stands in a journal.
fn one(change: &Change) -> Result<String, String> {
    serde_yaml_ng::to_string(std::slice::from_ref(change)).map_err(|e| e.to_string())
}

/// Whether every one of `changes` has an id of its own.
pub fn ids_differ(changes: &[Marked]) -> bool {
    let mut seen = HashSet::with_capacity(changes.len());
    changes.iter().all(|(_, change)| seen.insert(change.id.as_str()))
}

#[cfg(test)]
mod tests {
    use super::super::{FileRow, Journal, Op, Row, parse};
    use super::*;

    fn change(n: usize) -> Change {
        let row = FileRow { file: format!("data/{n}.yaml"), op: Op::Add, item: None, before: None, after: Some("ab".into()), size_before: None, size_after: Some(4) };
        Change {
            id: format!("c-{n:04}"),
            // Words that look like the start of a change stand indented.
            name: format!("Change {n}\n- id: not one"),
            at: "2026-12-26T10:00:00Z".into(),
            by: "owner".into(),
            reverts: None,
            moved_from: None,
            moved_to: None,
            rows: vec![Row::File(row)],
        }
    }

    fn text(count: usize) -> String {
        serde_yaml_ng::to_string(&Journal { format: FORMAT, changes: (1..=count).map(change).collect() }).unwrap()
    }

    #[test]
    fn it_is_read_from_its_end_and_is_the_same_as_read_whole() {
        let text = text(25);
        let mut pages = Pages::of(text.clone()).unwrap();
        let first = pages.older(10, &|_| None).unwrap();
        assert_eq!((first.len(), first[9].1.id.as_str(), pages.left(), pages.parsed), (10, "c-0025", 15, 10));
        let mut all = pages.older(100, &|_| None).unwrap();
        all.extend(first);
        assert_eq!((pages.left(), pages.parsed), (0, 25));
        assert!(ids_differ(&all));
        let whole = parse(&text).unwrap().changes;
        assert!(all.iter().map(|(_, c)| &**c).eq(whole.iter()));
    }

    #[test]
    fn a_change_that_was_read_before_is_not_read_again() {
        let had = Pages::of(text(20)).unwrap().older(20, &|_| None).unwrap();
        let mut pages = Pages::of(text(21)).unwrap();
        let all = pages.older(21, &|mark| had.iter().find(|(m, _)| *m == mark).map(|(_, c)| c.clone())).unwrap();
        assert_eq!((all.len(), pages.parsed), (21, 1));
        assert!(Arc::ptr_eq(&all[3].1, &had[3].1));
    }

    #[test]
    fn a_change_put_after_the_others_is_as_if_all_were_written_again() {
        let pages = || Pages::of(text(3)).unwrap();
        assert_eq!(pages().next_id(), "c-0004");
        assert_eq!(pages().with(&change(4)).unwrap(), text(4));
        assert_eq!(Pages::default().with(&change(1)).unwrap(), text(1));
        let (edited, now) = pages().edited("c-0002", |c| c.name = "Other words".into()).unwrap().unwrap();
        assert_eq!(now.name, "Other words");
        let whole = parse(&edited).unwrap().changes;
        assert_eq!((whole.len(), &whole[1], &whole[2]), (3, &now, &change(3)));
        assert!(pages().edited("c-0009", |_| ()).unwrap().is_none());
    }

    #[test]
    fn what_is_empty_has_none_and_another_layout_is_refused() {
        for none in ["", "format: 1\nchanges: []\n"] {
            assert_eq!(Pages::of(none.into()).unwrap().len(), 0, "{none:?}");
        }
        assert!(Pages::of(text(2).replace("format: 1", "format: 9")).is_err());
        assert!(Pages::of("format: 1\nchanges:\n  - id: c-0001\n    name: a\n".into()).is_err(), "it would be missed");
        let turned = "format: 1\nchanges:\n- id: c-0001\n  name: a\n- name: b\n  id: c-0002\n";
        assert!(Pages::of(turned.into()).unwrap().older(9, &|_| None).is_err());
    }
}
