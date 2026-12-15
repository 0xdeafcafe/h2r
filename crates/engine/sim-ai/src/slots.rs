//! Reading a slot by a handle the guest holds (docs/engine/sim-ai/ai-boundary.md, "A handle
//! to a free slot").
//!
//! Retail reads a record by the low word of a handle with no salt check and no free check
//! (`DATUM_GET`): a free slot's element still holds what it held when it was deleted, since
//! `datum_delete` zeroes only the salt word. [`at`] and [`at_mut`] do the same. A live slot's
//! record comes from the pool. A free one is a gap, logged once per call site, and the caller
//! carries on with the record as the guest's array holds it ([`sim_world::Pool::load_slot`]),
//! kept in a [`Stale`] table for the rest of the crossing so reads and writes agree. A write to
//! it stays in that copy: the scatter writes live slots only, and the next `datum_new` of the
//! slot clears the element anyway. A pool with no guest array (a harness's whole import, or an
//! array the guest has not made) reads zero bytes, as an unmapped guest read does.

use std::sync::OnceLock;

use guest_layout::RecordImage;
use sim_world::Pool;

use crate::records::*;

/// The free slots read during one crossing, by slot index: made on the first free read and
/// emptied by every crossing's read-in.
pub struct Stale<T> {
    slots: OnceLock<Box<[OnceLock<Box<T>>]>>,
}

impl<T> Default for Stale<T> {
    fn default() -> Self {
        Self { slots: OnceLock::new() }
    }
}

impl<T> Stale<T> {
    fn table(&self) -> &[OnceLock<Box<T>>] {
        self.slots.get_or_init(|| (0..=u16::MAX).map(|_| OnceLock::new()).collect())
    }

    /// How many free slots have been read since the last [`Stale::clear`].
    pub fn len(&self) -> usize {
        self.slots.get().map_or(0, |t| t.iter().filter(|s| s.get().is_some()).count())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Forgets every slot read: the guest's arrays may have changed.
    pub fn clear(&mut self) {
        self.slots = OnceLock::new();
    }
}

/// The free-slot tables of the pools the AI reads by a guest handle ([`crate::Ai::stale`]).
/// Not state: never saved or hashed.
#[derive(Default)]
pub struct StaleRecords {
    pub actors: Stale<Actor>,
    pub props: Stale<Prop>,
    pub prop_refs: Stale<PropRef>,
    pub tracks: Stale<Track>,
    pub clumps: Stale<Clump>,
    pub joints: Stale<Joint>,
    pub firing_sets: Stale<FiringSet>,
    pub squads: Stale<Squad>,
    pub flocks: Stale<Flock>,
    pub swarms: Stale<Swarm>,
    pub command_scripts: Stale<CommandScript>,
    pub vocalisations: Stale<Vocalisation>,
    /// Free object slots (`AiCx::obj`): `sim_objects::ObjectTable::stale_at`.
    pub objects: Stale<sim_objects::ObjectRecord>,
    /// Free player slots (`AiCx::player`): `sim_players::PlayersState::stale_at`.
    pub players: Stale<sim_players::Player>,
}

impl StaleRecords {
    /// Forgets every table, at the start of a crossing's read-in.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// The record of slot `index` as the guest's array holds it: zero bytes without one.
fn load<T: RecordImage>(pool: &Pool<T>, index: u16) -> T {
    pool.load_slot(index).unwrap_or_else(|| T::from_retail(&vec![0; T::SIZE]))
}

/// The crossing's copy of free slot `index`, made by `load` the first time it is read.
pub fn stale<'a, T>(stale: &'a Stale<T>, index: u16, load: impl FnOnce() -> T) -> &'a T {
    stale.table()[usize::from(index)].get_or_init(|| Box::new(load()))
}

/// As [`stale`], writable.
pub fn stale_mut<'a, T>(stale: &'a mut Stale<T>, index: u16, load: impl FnOnce() -> T) -> &'a mut T {
    stale.table();
    let table = stale.slots.get_mut().expect("made above");
    let cell = &mut table[usize::from(index)];
    if cell.get().is_none() {
        let _ = cell.set(Box::new(load()));
    }
    &mut **cell.get_mut().expect("set above")
}

/// Logs the free read at the caller's site, once a site.
#[track_caller]
pub(crate) fn free_read(what: &str) {
    let at = std::panic::Location::caller();
    logging::gap!((), "sim-ai gap: {what} slot read by a handle is free ({}:{}); read as the guest holds it", at.file(), at.line());
}

/// The record slot `raw & 0xffff` holds, with the salt unchecked as retail's `DATUM_GET`, and
/// whether the slot is free. A free slot is the guest's stale element ([`Stale`]); no gap.
pub fn read<'a, T: RecordImage>(pool: &'a Pool<T>, stale: &'a Stale<T>, raw: u32) -> (&'a T, bool) {
    let index = raw as u16;
    if let Some(r) = pool.handle_at(index).and_then(|h| pool.get(h)) {
        return (r, false);
    }
    (self::stale(stale, index, || load(pool, index)), true)
}

/// The record a guest handle `raw` names, read as retail reads it: a free slot is a gap at the
/// caller's site and the guest's stale element. `what` names the pool in the gap.
#[track_caller]
pub fn at<'a, T: RecordImage>(pool: &'a Pool<T>, stale: &'a Stale<T>, what: &str, raw: u32) -> &'a T {
    let (r, free) = read(pool, stale, raw);
    if free {
        free_read(what);
    }
    r
}

/// As [`at`], writable. A free slot's writes stay in the crossing's [`Stale`] copy.
#[track_caller]
pub fn at_mut<'a, T: RecordImage>(pool: &'a mut Pool<T>, stale: &'a mut Stale<T>, what: &str, raw: u32) -> &'a mut T {
    let index = raw as u16;
    match pool.handle_at(index) {
        Some(h) => pool.get_mut(h).expect("a handle just read is live"),
        None => {
            free_read(what);
            stale_mut(stale, index, || load(pool, index))
        }
    }
}

/// `datum_delete` (`16ba40`) of the slot a guest handle `raw` names, by the low word as retail
/// frees it (whatever salt the slot holds). A free slot is a gap at the caller's site and nothing
/// changes: retail clears its salt word again and drops the live count by one, a count a pool
/// (whose count is its live slots) does not hold. The record freed, `None` for a free slot.
#[track_caller]
pub fn delete<T>(pool: &mut Pool<T>, what: &str, raw: u32) -> Option<T> {
    match pool.handle_at(raw as u16) {
        Some(h) => Some(pool.free(h).expect("a handle just read is live")),
        None => {
            let at = std::panic::Location::caller();
            logging::gap!(None, "sim-ai gap: {what} slot deleted by a handle is free ({}:{}); the live count stays", at.file(), at.line())
        }
    }
}

/// The record a guest handle names in one of [`crate::Ai`]'s pools, as [`at`]:
/// `slot!(cx.ai, swarms, raw)`.
#[macro_export]
macro_rules! slot {
    ($ai:expr, $pool:ident, $raw:expr) => {
        $crate::slots::at(&$ai.$pool, &$ai.stale.$pool, stringify!($pool), $raw)
    };
}

/// As [`slot!`], writable: `slot_mut!(cx.ai, swarms, raw)`.
#[macro_export]
macro_rules! slot_mut {
    ($ai:expr, $pool:ident, $raw:expr) => {
        $crate::slots::at_mut(&mut $ai.$pool, &mut $ai.stale.$pool, stringify!($pool), $raw)
    };
}

#[cfg(test)]
mod tests;
