//! The game's table of 256 directions, which bumps kept as numbers point
//! into (`P8Bump`, `assets::encode`). It is in the game's program and in no
//! map, so a build has it only where the player's disc was read: whoever
//! opens the disc lends it ([`lend`]), once a process, and every build of a
//! package's pictures there asks for it.
//!
//! It is never written: not into a package, a map or a cache. A build with
//! none keeps bumps as whole directions, four bytes each, and says so
//! (`Report::notes`). A map built with it is another map than one built
//! without, so what names a build's output has its hash ([`mark`]).
use std::sync::{Arc, PoisonError, RwLock};

use content::package::{Item, Kind};
use content_hash::Sha256;

use crate::stored_picture::{SUFFIX, is_bumps};

/// What each number stands for, as `R,G,B,A`.
pub type Table = [[u8; 4]; 256];

/// The table of the disc this process reads.
static LENT: RwLock<Option<Arc<Table>>> = RwLock::new(None);

/// What a build says of bumps it had no table for.
pub const WHOLE: &str = "its bumps are kept whole, at four times the space: the game's list of directions is on its disc, and no disc was open";

/// The table as the game's program has it, words of `A8R8G8B8`.
pub fn table_of(words: &[u32; 256]) -> Table {
    std::array::from_fn(|n| tags::lighting::palette_rgba(words, n as u8))
}

/// Builds from here on have `table`, or none.
pub fn lend(table: Option<Table>) {
    *LENT.write().unwrap_or_else(PoisonError::into_inner) = table.map(Arc::new);
}

/// Builds from here on have the table of the game's program `exe`
/// (`default.xbe`). One that does not have it lends none and says why.
pub fn lend_from(exe: &[u8]) -> Result<(), String> {
    let words = xbe::Xbe::parse(exe)
        .map_err(|e| e.to_string())
        .and_then(|x| tags::lighting::scene_palette(|va, len| x.bytes_at(va, len).ok()));
    lend(words.as_ref().ok().map(table_of));
    words.map(drop)
}

/// The table, when there is one.
#[cfg(not(test))]
pub(crate) fn lent() -> Option<Arc<Table>> {
    LENT.read().unwrap_or_else(PoisonError::into_inner).clone()
}

/// The table of the test this thread runs: others run beside it.
#[cfg(test)]
pub(crate) fn lent() -> Option<Arc<Table>> {
    tests::HERE.with_borrow(Clone::clone)
}

/// Whether `item`'s picture may be kept as numbers: it is called bumps, it
/// is painted over a picture of the map, or a file says how it is kept.
fn may_have(item: &Item) -> bool {
    item.kind == Kind::Bitmap
        && (item.like.is_some()
            || item.tag.as_deref().is_some_and(is_bumps)
            || item.inputs.iter().any(|f| f.ends_with(SUFFIX)))
}

/// What a build of `items` is marked with beside its packages: the table's
/// hash, when there is one and a picture that may need it is among them.
pub(crate) fn mark<'a>(items: impl IntoIterator<Item = &'a Item>) -> Option<Sha256> {
    if !items.into_iter().any(may_have) {
        return None;
    }
    Some(Sha256::of(lent()?.as_flattened()))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::RefCell;

    use super::*;

    thread_local! {
        pub(super) static HERE: RefCell<Option<Arc<Table>>> = const { RefCell::new(None) };
    }

    /// Runs `f` with `table` lent to this test alone.
    pub(crate) fn with<T>(table: Table, f: impl FnOnce() -> T) -> T {
        HERE.set(Some(Arc::new(table)));
        let done = f();
        HERE.set(None);
        done
    }

    /// An invented table: flat, but for four that lean and one that is
    /// clear.
    pub(crate) fn invented() -> Table {
        let mut all = [[128, 128, 255, 255]; 256];
        all[20] = [218, 128, 218, 255];
        all[30] = [38, 128, 218, 255];
        all[40] = [128, 218, 218, 255];
        all[50] = [128, 38, 218, 255];
        all[60] = [128, 128, 255, 0];
        all
    }

    #[test]
    fn a_program_that_is_not_the_games_lends_nothing() {
        lend(Some(invented()));
        assert!(lend_from(b"not a program").is_err());
        assert!(LENT.read().unwrap().is_none());
    }

    #[test]
    fn a_table_is_read_from_the_words_the_game_has() {
        let mut words = [0u32; 256];
        words[7] = 0x8011_2233;
        assert_eq!(table_of(&words)[7], [0x11, 0x22, 0x33, 0x80]);
    }
}
