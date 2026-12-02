//! The players store the AI's entries read, held between calls
//! (docs/rewrites/sim-objects/sim-rewrite-objects.md, "Reading the guest
//! again"): an entry reads the players and never writes them, so the store
//! the last entry read stands while the guest has written none of its
//! bytes since. What the guest wrote comes from a write watch over the
//! array (its header, data and bitmap), the globals block and the
//! first-person block, as for the objects (`crate::object_writes`). The
//! three globals that name them are read every time, so a map's new arrays
//! are always seen.
//!
//! A table is vouched for only when it was read at the watch's previous
//! drain; a nested entry drains in between, and the outer entry's store is
//! then read again. A memory that is not the runtime's (a test's) has no
//! watch, and the store is read every time.

use std::sync::atomic::Ordering;
use std::sync::{LazyLock, Mutex, MutexGuard};

use guest_layout::memory::GuestMemory;
use guest_layout::DatumArray;
use runtime::Guest;
use sim_objects::Unwritten;
use sim_players::{FIRST_PERSON_SIZE, GLOBALS_SIZE, ImportError, PLAYER_CAPACITY, PLAYER_SIZE, PlayersState};

use crate::object_writes::{NEXT_READER, ObjectWrites, Pages};

/// The guest's players arrays' addresses: the array header, its data and
/// bitmap, the globals block and the first-person block (0 for none).
type Places = [u32; 5];

/// A store read at a drain: the store, the places it was read from, and
/// the drain (`(reader, drain)`) it agrees with the guest at.
pub struct HeldPlayers {
    pub state: PlayersState,
    places: Places,
    read_at: Option<(u32, u64)>,
}

impl HeldPlayers {
    /// No players (no game made the arrays, or they cannot be read): held
    /// for no drain, so the next take reads the guest again.
    pub fn empty() -> Self {
        Self { state: PlayersState::default(), places: [0; 5], read_at: None }
    }
}

/// The entries' held store and the watch over its bytes.
pub struct PlayerReads {
    id: u32,
    writes: ObjectWrites,
    held: Option<HeldPlayers>,
    /// Whole reads made, for the tests.
    reads: u64,
    /// The agent's counters for this reader (`profile.stores`), by `owner`.
    seam: &'static engine::store_stats::Seam,
}

impl PlayerReads {
    pub fn new(owner: &'static str) -> Self {
        Self {
            id: NEXT_READER.fetch_add(1, Ordering::Relaxed),
            writes: ObjectWrites::new(owner),
            held: None,
            reads: 0,
            seam: engine::store_stats::seam(owner, "watched", ""),
        }
    }

    /// The players as the guest has them now: the held store when the
    /// watch vouches that the guest wrote none of its bytes since it was
    /// read, else a whole read. `Err` for a corrupt array.
    pub fn take(&mut self, m: &mut dyn GuestMemory) -> Result<HeldPlayers, ImportError> {
        let _t = self.seam.time();
        let held = self.held.take();
        let places = places(&*m)?;
        let Some(g) = m.machine_mut() else {
            self.seam.watched(false, 0);
            self.reads += 1;
            return Ok(HeldPlayers { state: read(&*m)?, places, read_at: None });
        };
        let since = self.writes.drain(g);
        let pages_written = self.writes.pages_written();
        let state = {
            let guest: &Guest = g;
            let pages = Pages::new(&self.writes, guest);
            let kept = held.filter(|h| {
                since.is_some()
                    && h.read_at == since.map(|n| (self.id, n))
                    && h.places == places
                    && ranges(places).all(|(a, len)| pages.unwritten(a, len))
            });
            self.seam.watched(kept.is_some(), pages_written);
            match kept {
                Some(h) => h.state,
                None => {
                    self.reads += 1;
                    read(guest)?
                }
            }
        };
        let at = self.writes.watch_span(g, span(places));
        Ok(HeldPlayers { state, places, read_at: at.map(|n| (self.id, n)) })
    }

    /// The store back after the entry, for the next one.
    pub fn put(&mut self, held: HeldPlayers) {
        self.held = Some(held);
    }

    /// Whole reads made so far.
    pub fn reads(&self) -> u64 {
        self.reads
    }
}

fn read(m: &dyn GuestMemory) -> Result<PlayersState, ImportError> {
    Ok(PlayersState::import(m)?.unwrap_or_default())
}

fn places(m: &dyn GuestMemory) -> Result<Places, ImportError> {
    let array = guest_layout::global::PLAYERS.pointer(m)?.unwrap_or(0);
    let (data, bitmap) = if array == 0 {
        (0, 0)
    } else {
        let a = DatumArray::at(array);
        (a.data(m)?, a.bitmap(m)?)
    };
    let globals = guest_layout::global::PLAYER_GLOBALS.pointer(m)?.unwrap_or(0);
    let first_person = guest_layout::global::FIRST_PERSON.pointer(m)?.unwrap_or(0);
    Ok([array, data, bitmap, globals, first_person])
}

/// The bytes a store read from `places` stands for.
fn ranges([array, data, bitmap, globals, first_person]: Places) -> impl Iterator<Item = (u32, u32)> {
    [
        (array, DatumArray::SIZE),
        (data, PLAYER_CAPACITY * PLAYER_SIZE),
        (bitmap, PLAYER_CAPACITY.div_ceil(32) * 4),
        (globals, GLOBALS_SIZE as u32),
        (first_person, FIRST_PERSON_SIZE as u32),
    ]
    .into_iter()
    .filter(|&(a, _)| a != 0)
}

fn span(places: Places) -> Option<(u32, u32)> {
    ranges(places).map(|(a, len)| (a, a.saturating_add(len))).reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
}

/// The entries' reads ([`crate::sim_ai_entries`]).
static ENTRY_PLAYERS: LazyLock<Mutex<PlayerReads>> = LazyLock::new(|| Mutex::new(PlayerReads::new("sim-ai entry players")));

fn lock() -> MutexGuard<'static, PlayerReads> {
    ENTRY_PLAYERS.lock().unwrap_or_else(|e| e.into_inner())
}

/// [`PlayerReads::take`] over the entries' watch.
pub fn take(m: &mut dyn GuestMemory) -> Result<HeldPlayers, ImportError> {
    lock().take(m)
}

/// [`PlayerReads::put`] over the entries' watch.
pub fn put(held: HeldPlayers) {
    lock().put(held)
}

#[cfg(test)]
#[path = "player_reads_tests.rs"]
mod tests;
