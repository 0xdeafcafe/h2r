//! The small picture of an entry in the list, made when it is first in
//! sight, one a frame.

use std::sync::Arc;

use ::workspace::journal::{self, Row};

use super::read::Source;
use super::{Art, detail, says};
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

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Makes the small picture of the first of `keys` that was not tried
    /// yet.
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
        self.past.reading.tried.insert(key.clone());
        let Some(source) = self.past.reading.source(&key) else { return };
        let art = match source {
            Source::Changes { package, ids } => match self.past_kept_picture(&package, &ids) {
                Some(art) => Some(art),
                None => {
                    self.past_small_drawn(&key, &package, &ids);
                    None
                }
            },
            Source::Review(id) => self.past_review_picture(id),
            Source::Unsaved(_) | Source::Point(_) | Source::Commit { .. } | Source::Map(_) => None,
        };
        if let Some(art) = art {
            self.past.small.insert(key, small(&art));
        }
    }

    /// Has one drawn of the first thing that changes `ids` did something to
    /// and that can be seen. It comes when it is done.
    fn past_small_drawn(&mut self, key: &str, package: &str, ids: &[String]) {
        let changes = self.past_picked(package, ids);
        let mut things = detail::things(package, &changes, None, &|_| None);
        if let Some(dir) = dir_of(&self.data_root(), package).ok().flatten() {
            for thing in &mut things {
                detail::read_level(&dir, thing);
            }
        }
        self.past_ask_small(key, &things);
    }

    /// The last picture file that changes `ids` wrote, or took out.
    fn past_kept_picture(&mut self, package: &str, ids: &[String]) -> Option<Art> {
        let dir = dir_of(&self.data_root(), package).ok().flatten()?;
        let changes = self.past_picked(package, ids);
        let files = changes.iter().rev().flat_map(|c| c.rows.iter().rev()).filter_map(|row| match row {
            Row::File(f) if matches!(says::extension(&f.file).as_str(), "png" | "jpg" | "jpeg") => f.after.as_ref().or(f.before.as_ref()),
            _ => None,
        });
        files.filter_map(|sha| journal::blob(&dir, sha).ok()).find_map(|bytes| detail::art(&bytes))
    }
}
