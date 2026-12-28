//! Long journals read on a thread of their own, the newest changes of each
//! first. What is read so far is listed while the rest is on its way.

use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use super::kept::{Kept, Of, Reader};

/// The changes read first of each journal. Each time after that it is twice
/// as many, so the list is made again only a few times.
pub(super) const FIRST: usize = 200;

/// What a package's journal says so far, or why it does not read.
pub(super) type Page = (String, Result<Kept, String>);

/// Journals being read. Let go, the thread stops at its next page.
#[derive(Debug, Default)]
pub(super) struct Coming(Option<Receiver<Page>>);

// What is on its way comes to the one that asked for it.
impl Clone for Coming {
    fn clone(&self) -> Self {
        Self(None)
    }
}

impl Coming {
    /// Reads `list` on a thread, in place of what was on its way.
    pub fn read(&mut self, list: Vec<Of>) -> Result<(), String> {
        let (tx, rx) = channel();
        let being_read = crate::app::being_read::BeingRead::begin();
        let work = move || {
            let _being_read = being_read;
            read(list, &tx);
            // The last word is that there is no more.
            drop(tx);
            crate::app::new_map::wake();
        };
        std::thread::Builder::new().name("studio-history".into()).spawn(work).map_err(|e| format!("The history was not read: {e}"))?;
        self.0 = Some(rx);
        Ok(())
    }

    /// What came since it was asked last.
    pub fn take(&mut self) -> Vec<Page> {
        let mut out = Vec::new();
        while let Some(rx) = &self.0 {
            match rx.try_recv() {
                Ok(page) => out.push(page),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => self.0 = None,
            }
        }
        out
    }

    /// The next page, waited for. None when there is no more.
    pub fn wait(&mut self) -> Option<Page> {
        let page = self.0.as_ref()?.recv().ok();
        if page.is_none() {
            self.0 = None;
        }
        page
    }
}

/// Reads `list` a page of each at a time, until all is read or nobody
/// listens.
fn read(list: Vec<Of>, tx: &Sender<Page>) {
    let mut left: Vec<Reader> = list.into_iter().map(Reader::new).collect();
    let mut most = FIRST;
    while !left.is_empty() {
        let mut heard = true;
        left.retain_mut(|reader| {
            if !heard {
                return false;
            }
            // What was read before is known, so that journal is there whole
            // at once and the list never gets shorter.
            let page = reader.step(if reader.of.known.is_empty() { most } else { usize::MAX });
            let more = page.as_ref().is_ok_and(|kept| !kept.whole);
            heard = tx.send((reader.of.package.clone(), page)).is_ok();
            crate::app::new_map::wake();
            more
        });
        if !heard {
            return;
        }
        most *= 2;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use ::workspace::journal::{self, Change, FieldRow, Journal, Row};

    use super::super::kept::stamp_of;
    use super::*;

    const MANY: usize = 20_000;

    fn change(n: usize) -> Change {
        let row = FieldRow {
            patch: "p-0001".into(),
            key: "weap:objects\\rifle".into(),
            field: "damage".into(),
            maps: Default::default(),
            disc: Some(1.0.into()),
            before: None,
            after: Some((n as f64).into()),
        };
        let rows = vec![Row::Field(row)];
        // Ten minutes apart, so each is an entry of its own.
        let (day, minute) = (n / 144, n % 144 * 10);
        let (y, m, d) = crate::app::dates::civil(20_000 + day as i64);
        let at = format!("{y}-{m:02}-{d:02}T{:02}:{:02}:00Z", minute / 60, minute % 60);
        Change { id: format!("c-{n:04}"), name: journal::name_of(&rows), at, by: "owner".into(), reverts: None, moved_from: None, moved_to: None, rows }
    }

    #[test]
    fn the_newest_of_twenty_thousand_are_there_before_the_rest_is_read() {
        let temp = crate::app::graph::tests::Temp::new("past-many");
        let dir = temp.path("");
        std::fs::create_dir_all(&dir).unwrap();
        journal::write(&dir, &Journal { format: journal::FORMAT, changes: (1..=MANY).map(change).collect() }).unwrap();
        let of = |known| Of { package: "br".into(), name: "BR".into(), dir: Some(dir.clone()), stamp: stamp_of(Some(&dir)), turn: 1, known };

        let (tx, rx) = channel();
        read(vec![of(HashMap::new())], &tx);
        drop(tx);
        let pages: Vec<Kept> = rx.iter().map(|(_, page)| page.unwrap()).collect();
        let first = &pages[0];
        assert_eq!((first.parsed, first.listed.len(), first.whole), (FIRST, FIRST, false));
        assert_eq!(first.changes().next_back().unwrap().id, "c-20000");
        assert!(pages.len() <= 8, "the list is made again {} times", pages.len());
        let last = pages.last().unwrap();
        assert_eq!((last.parsed, last.listed.len(), last.whole), (MANY, MANY, true), "each is read once");

        // One more: it alone is read, and the first page has it.
        journal::record(&dir, "owner", "2026-12-27T10:00:00Z", Default::default(), change(1).rows).unwrap();
        let mut again = Reader::new(of(last.known()));
        let kept = again.step(usize::MAX).unwrap();
        assert_eq!((kept.parsed, kept.changes().len()), (1, MANY + 1));
    }
}
