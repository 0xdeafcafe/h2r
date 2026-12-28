//! The `h1mv` lookup at object creation (docs/games/h1/physics.md,
//! "Which objects"): a definition carrying the mark names its entry; the
//! entry is read and checked through `h1_contract::physics`. A mark whose
//! entry does not resolve is a named error, never an object left to the
//! Halo 2 update.

use std::fmt;

use h1_contract::physics::entry::{self, Entry, Read};
use sim_tags::{Fault, TagBytes};

/// The mark (`H1MV`), and where a definition holds it and the entry's datum.
pub use h1_contract::physics::entry::{ID_AT, MARK, MARK_AT};

/// The entry datum a definition names, from its words at [`MARK_AT`] and
/// [`ID_AT`]: `None` without the mark (a Halo 2 object).
pub fn named(mark: u32, datum: u32) -> Option<u32> {
    (mark == MARK).then_some(datum)
}

/// Why a marked definition's entry could not be had.
#[derive(Clone, Debug, PartialEq)]
pub enum LookupError {
    /// The source could not be read.
    Read(Fault),
    /// The datum names no tag.
    NoTag { datum: u32 },
    /// The datum names a tag of another group.
    NotAnEntry { datum: u32, group: [u8; 4] },
    /// The entry's bytes are not an entry the step can run.
    Entry { datum: u32, why: h1_contract::physics::Error },
}

impl fmt::Display for LookupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LookupError::Read(fault) => write!(f, "h1mv lookup: {fault:?}"),
            LookupError::NoTag { datum } => write!(f, "h1mv lookup: the mark names {datum:#010x}, no tag"),
            LookupError::NotAnEntry { datum, group } => write!(
                f,
                "h1mv lookup: the mark names {datum:#010x}, a `{}`",
                String::from_utf8_lossy(group)
            ),
            LookupError::Entry { datum, why } => write!(f, "h1mv lookup: the entry {datum:#010x}: {why}"),
        }
    }
}

impl std::error::Error for LookupError {}

impl From<Fault> for LookupError {
    fn from(f: Fault) -> Self {
        LookupError::Read(f)
    }
}

/// The entry datum the definition at `definition` (its data address)
/// names, when it carries the mark.
pub fn marked(tags: &(impl TagBytes + ?Sized), definition: u32) -> Result<Option<u32>, Fault> {
    let mut b = [0u8; 8];
    tags.read(definition.wrapping_add(entry::MARK_AT as u32), &mut b)?;
    let [mark, datum] = [0, 4].map(|at| u32::from_le_bytes(b[at..at + 4].try_into().expect("4 bytes")));
    Ok(named(mark, datum))
}

/// The entry `datum` names, read and checked.
pub fn entry(tags: &(impl TagBytes + ?Sized), datum: u32) -> Result<(Entry, Read), LookupError> {
    let loc = tags
        .locate(datum as u16)?
        .filter(|l| l.datum == datum)
        .ok_or(LookupError::NoTag { datum })?;
    if loc.group != entry::GROUP {
        return Err(LookupError::NotAnEntry { datum, group: loc.group });
    }
    let mut root = vec![0u8; entry::ROOT_LEN];
    tags.read(loc.address, &mut root)?;
    let e = Entry::from_root(&root, &|len, address| {
        let mut d = vec![0u8; len as usize];
        tags.read(address, &mut d).ok().map(|_| d)
    })
    .map_err(|why| LookupError::Entry { datum, why })?;
    let read = e.read().map_err(|why| LookupError::Entry { datum, why })?;
    Ok((e, read))
}

/// A foreign player's definition names the match's cyborg record. Check
/// its header without allocating or decoding seven blocks every tick.
/// Binding the object still reads and validates the whole entry once.
pub fn player_record(tags: &dyn TagBytes, definition: u32) -> bool {
    let Ok(Some(unit)) = tags.locate(definition as u16) else { return false };
    if unit.datum != definition || unit.group != *b"bipd" { return false; }
    let Ok(Some(id)) = marked(tags, unit.address) else { return false };
    let Ok(Some(record)) = tags.locate(id as u16) else { return false };
    if record.datum != id || record.group != entry::GROUP { return false; }
    let mut root = [0; entry::ROOT_LEN];
    if tags.read(record.address, &mut root).is_err() { return false; }
    let word = |at| u32::from_le_bytes(root[at..at + 4].try_into().expect("entry word"));
    word(entry::KIND) == (u32::from(entry::VERSION) << 16 | 1)
        && word(entry::PARTS[5]) == h1_contract::physics::player::FULL as u32
        && word(entry::PARTS[5] + 4) != 0
}
