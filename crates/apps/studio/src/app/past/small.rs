//! The small picture of an entry in the list, made on a thread when it is
//! first in sight, one at a time.

use std::path::PathBuf;
use std::sync::Arc;

use ::workspace::journal::{self, Row};

use super::read::Source;
use super::{Art, Thing, detail, says};
use crate::App;
use crate::app::flat_picture::shrink;
use crate::app::package_journal::dir_of;

/// Its longest side.
const SIDE: u32 = 192;
/// The most that are held: older ones are made again when they are in sight.
const MOST: usize = 600;

/// `art` as the list has it.
pub(super) fn small(art: &Art) -> Art {
    if art.width.max(art.height) > SIDE { Arc::new(shrink(art, SIDE)) } else { art.clone() }
}

/// What an entry's small picture is made of.
enum Of {
    /// A picture file of its own, among what a journal kept: the last of
    /// these that opens. Else what it did to things that can be drawn.
    Kept { dir: Option<PathBuf>, pictures: Vec<String>, things: Vec<Thing> },
    /// A picture that waits for a verdict.
    Waits(PathBuf),
}

/// What came of [`Of`].
#[derive(Debug)]
pub(super) enum Made {
    Picture(Option<Art>),
    /// It has none of its own: another Studio draws the first of these it can.
    Draws(Vec<Thing>),
}

impl Of {
    fn make(self) -> Made {
        crate::perf::reads_files("the picture of an entry of the history");
        let art = |bytes: Vec<u8>| detail::art(&bytes).map(|art| small(&art));
        match self {
            Of::Waits(file) => Made::Picture(hostfs::read(file).ok().and_then(art)),
            Of::Kept { dir, pictures, mut things } => {
                let Some(dir) = dir else { return Made::Draws(things) };
                if let Some(art) = pictures.iter().filter_map(|sha| journal::blob(&dir, sha).ok()).find_map(art) {
                    return Made::Picture(Some(art));
                }
                for thing in &mut things {
                    detail::read_level(&dir, thing);
                }
                Made::Draws(things)
            }
        }
    }
}

impl App {
    /// Makes the small picture of the first of `keys` that was not tried
    /// yet, beside the window where that is drawn.
    pub fn past_small(&mut self, keys: &[String]) {
        if self.past.fixed {
            return;
        }
        let tried = &self.past.reading.tried;
        let Some(key) = keys.iter().find(|key| !tried.contains(*key)).cloned() else { return };
        if self.past.small.len() >= MOST {
            self.past.small.clear();
            self.past.reading.tried.clear();
        }
        let of = match self.past.reading.source(&key) {
            Some(Source::Changes { package, ids }) => Some(self.past_kept_of(&package, &ids)),
            Some(Source::Review(id)) => self.past_review_file(id).map(Of::Waits),
            Some(Source::Unsaved(_) | Source::Point(_) | Source::Commit { .. } | Source::Map(_)) | None => None,
        };
        let Some(of) = of else {
            self.past.reading.tried.insert(key);
            return;
        };
        let aside = self.reads_kept_aside();
        let slot = &mut self.past.reading.picture;
        let got = slot.get(&key, aside, || move || of.make()).map(|(of, made)| (of.clone(), Arc::clone(made)));
        if slot.stopped(&key) {
            self.past.reading.tried.insert(key);
            return;
        }
        // What is in may be of the entry that was in sight before.
        let Some((whose, made)) = got else { return };
        if !self.past.reading.tried.insert(whose.clone()) {
            return;
        }
        match &*made {
            Made::Picture(Some(art)) => {
                self.past.small.insert(whose, art.clone());
            }
            Made::Picture(None) => {}
            // It comes when it is done.
            Made::Draws(things) => self.past_ask_small(&whose, things),
        }
    }

    /// What the small picture of changes `ids` is made of: the picture files
    /// they wrote or took out, the last first, and the things they changed.
    fn past_kept_of(&mut self, package: &str, ids: &[String]) -> Of {
        let dir = dir_of(&self.data_root(), package).ok().flatten();
        let changes = self.past_picked(package, ids);
        let files = changes.iter().rev().flat_map(|c| c.rows.iter().rev()).filter_map(|row| match row {
            Row::File(f) if matches!(says::extension(&f.file).as_str(), "png" | "jpg" | "jpeg") => f.after.clone().or_else(|| f.before.clone()),
            _ => None,
        });
        let pictures = files.collect();
        Of::Kept { dir, pictures, things: detail::things(package, &changes, None, &|_| None) }
    }
}
