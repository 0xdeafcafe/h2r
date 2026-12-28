//! Which of a map's tags a conversion read, noted as it reads them.
//!
//! A conversion remembered from one map serves another only when both hold
//! the same of everything it read. Its own tag's closure is known before it
//! runs; what it looks up in the globals (`matg`) is not, so the reader
//! notes it: [`H1Map::reads_begin`], the conversion, [`H1Map::reads_end`].
//!
//! A converter that wants one reference of the globals asks for it with
//! [`H1Map::globals_refs`] and only that is noted. One that takes the
//! globals' bytes ([`H1Map::tag_data`]) is noted as reading the tag, and so
//! all of it. One that goes through the map's tags ([`H1Map::tags`]), or looks
//! for one that is not there, depends on more than any tag, and that is
//! noted too. A new reader is safe without knowing any of this.

use std::collections::BTreeSet;
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::format::{Block, Group, Tag, TagId};
use crate::reader::H1Map;
use crate::{Error, Result};

/// The length of a tag reference.
const REFERENCE: usize = 16;

/// A tag reference each row of one of the globals' blocks holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GlobalsRefs {
    /// Where the block field is in the globals.
    pub block: u16,
    /// The length of a row.
    pub row: u16,
    /// Where the reference is in a row.
    pub at: u16,
    /// Only the first row's is read.
    pub first: bool,
}

impl GlobalsRefs {
    /// As one word: `134/13c+60`, `140/c0+b0!` for the first row's alone.
    pub fn word(&self) -> String {
        format!("{:x}/{:x}+{:x}{}", self.block, self.row, self.at, if self.first { "!" } else { "" })
    }

    /// Reads [`GlobalsRefs::word`].
    pub fn parse(word: &str) -> Option<Self> {
        let first = word.ends_with('!');
        let (block, rest) = word.trim_end_matches('!').split_once('/')?;
        let (row, at) = rest.split_once('+')?;
        let hex = |s: &str| u16::from_str_radix(s, 16).ok();
        let read = Self { block: hex(block)?, row: hex(row)?, at: hex(at)?, first };
        (read.word() == word).then_some(read)
    }
}

/// What [`H1Map::globals_refs`] found.
#[derive(Debug, Clone)]
pub struct GlobalsRows<'a> {
    /// How many globals tags the map has; the rows are the first one's.
    pub tags: usize,
    /// The globals' path.
    pub name: &'a str,
    /// How many rows the block has.
    pub count: u32,
    /// The bytes of each row's reference, or of the first's alone.
    pub refs: Vec<&'a [u8]>,
}

/// What was read between [`H1Map::reads_begin`] and [`H1Map::reads_end`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Reads {
    /// The tags whose bytes were read.
    pub tags: BTreeSet<TagId>,
    /// The references read out of the globals on their own.
    pub globals: BTreeSet<GlobalsRefs>,
    /// The map's list of tags was gone through, or a tag looked for that it
    /// does not have: what was found depends on every tag of the map.
    pub listed: bool,
}

/// A map's notes; a copy of the map starts with none.
#[derive(Debug, Default)]
pub(crate) struct Notes(Mutex<Option<Reads>>);

impl Clone for Notes {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl Notes {
    fn open(&self) -> MutexGuard<'_, Option<Reads>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The bytes of `tag` were asked for.
    pub(crate) fn tag(&self, tag: &Tag) {
        if let Some(reads) = self.open().as_mut() {
            reads.tags.insert(tag.id);
        }
    }

    /// The whole list was.
    pub(crate) fn listed(&self) {
        if let Some(reads) = self.open().as_mut() {
            reads.listed = true;
        }
    }
}

impl H1Map {
    /// Starts noting what is read, from nothing.
    pub fn reads_begin(&self) {
        *self.notes().open() = Some(Reads::default());
    }

    /// What was read since [`H1Map::reads_begin`]; noting stops.
    pub fn reads_end(&self) -> Reads {
        self.notes().open().take().unwrap_or_default()
    }

    /// The reference `want` names in the globals (`matg`), and no other part
    /// of them. `None` for a map with no globals or no such block field.
    pub fn globals_refs(&self, want: GlobalsRefs) -> Result<Option<GlobalsRows<'_>>> {
        if let Some(reads) = self.notes().open().as_mut() {
            reads.globals.insert(want);
        }
        let mut all = self.every_tag().iter().filter(|t| t.group == Group::new(b"matg"));
        let Some(globals) = all.next() else {
            return Ok(None);
        };
        let Some(block) = Block::read(self.tag_bytes(globals)?, want.block.into()) else {
            return Ok(None);
        };
        let (row, at) = (usize::from(want.row), usize::from(want.at));
        if at + REFERENCE > row {
            return Err(Error::Invalid(format!("no reference at {at:#x} of a {row:#x}-byte row")));
        }
        let rows = Block { count: if want.first { block.count.min(1) } else { block.count }, ..block };
        let refs = self.block(rows, row)?.chunks_exact(row).map(|r| &r[at..at + REFERENCE]).collect();
        Ok(Some(GlobalsRows { tags: 1 + all.count(), name: &globals.name, count: block.count, refs }))
    }
}

#[cfg(test)]
#[path = "reads_tests.rs"]
mod tests;
