//! The match seed the rules VMs start with (docs/formats/rules/rules-engine-host.md,
//! "The match seed"): `film::start::match_seed` of the game's two shared
//! random words, which the VM mixes with its script's hash
//! (`rules::vm::seed`).
//!
//! The words are the game's own: the host and its peers share them
//! through the game's sync, and a film stores them in its game start
//! (`film::start::GameStart::random`). A run that plays a film back takes
//! the film's words, since the playback writes them into the guest only at
//! the game's first update (`theater::film_play`), after the runtimes
//! start. A live run reads them from the guest at the start.

use guest_layout::GuestMemory;

/// Where a runtime takes the match's random words from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MatchSeed {
    /// The guest's shared random words, read at the start.
    #[default]
    Guest,
    /// The film this run plays back: its game start's words.
    Film([u32; 2]),
}

impl MatchSeed {
    /// The match's random words.
    pub fn words(self, m: &dyn GuestMemory) -> Result<[u32; 2], String> {
        match self {
            Self::Film(words) => Ok(words),
            Self::Guest => guest_words(m),
        }
    }

    /// The match seed: [`film::start::match_seed`] of [`Self::words`].
    pub fn seed(self, m: &dyn GuestMemory) -> Result<u64, String> {
        self.words(m).map(film::start::match_seed)
    }
}

/// The shared random words (`sim_glue::RANDOM_SEED_PTR` points at them),
/// as the film recorder reads them (`theater::game_start::random_words`).
pub fn guest_words(m: &dyn GuestMemory) -> Result<[u32; 2], String> {
    let at = m
        .u32(crate::sim_glue::RANDOM_SEED_PTR)
        .ok()
        .filter(|&p| p != 0)
        .ok_or("the shared random words are not set")?;
    let word = |a: u32| m.u32(a).map_err(|e| format!("reading the shared random words at {a:#x}: {e:?}"));
    Ok([word(at)?, word(at.wrapping_add(4))?])
}

/// Shared random words for the invented games of tests.
#[cfg(any(test, feature = "testing"))]
pub mod testing {
    use guest_layout::testing::FakeGuest;

    /// Where an invented game keeps its shared random words.
    pub const WORDS_AT: u32 = 0x1009_0000;

    /// Puts `words` where the guest keeps its shared random words.
    pub fn put_words(m: &mut FakeGuest, words: [u32; 2]) {
        m.put_u32(crate::sim_glue::RANDOM_SEED_PTR, WORDS_AT)
            .put_u32(WORDS_AT, words[0])
            .put_u32(WORDS_AT + 4, words[1]);
    }
}

#[cfg(test)]
mod tests {
    use super::testing::put_words;
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn a_live_run_reads_the_guest_words_and_a_film_its_own() {
        let mut m = FakeGuest::new();
        put_words(&mut m, [3, 4]);
        assert_eq!(MatchSeed::Guest.words(&m), Ok([3, 4]));
        assert_eq!(MatchSeed::Guest.seed(&m), Ok(film::start::match_seed([3, 4])));
        // A film's words win over whatever the guest holds before the
        // playback's first update writes them.
        assert_eq!(MatchSeed::Film([5, 6]).words(&m), Ok([5, 6]));
    }

    #[test]
    fn a_game_with_no_shared_words_is_named() {
        let err = MatchSeed::Guest.seed(&FakeGuest::new()).unwrap_err();
        assert!(err.contains("shared random words"), "{err}");
    }
}
