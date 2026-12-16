//! The guest reads every bot of one tick would make alike, made once and
//! shared, as the object-table walk is (`arms::share_ground`).
//!
//! What a bot reads of the guest is mostly the same for every bot of a
//! tick: the listed players ([`crate::guest`]'s roster), the vehicles and
//! their riders ([`crate::vehicle::read`]), Firefight's or a campaign's
//! actors, and the objective. Only a few reads depend on the bot (its own
//! shield, health, arms and zoom; which seat is its own). Inside a
//! sampler's scope the first bot to ask makes each read and later bots of
//! the tick take a copy; outside one, each bot reads for itself as before.
//!
//! The bots of a tick see the memory of its first sample, as a batched
//! sample does (docs/live/bots/phantoms/bots-phantom-runtime.md §5.5). A
//! read that faults faults for every bot alike: each copy replays what
//! was read before the fault, then the fault.

use guest_layout::memory::MemFault;

use crate::brain::Seen;

/// One kind of shared read: this tick's, or the last tick's kept for its
/// buffers.
pub(crate) struct Slot<T> {
    value: Option<T>,
    fresh: bool,
    /// Reads made (not copied), for tests.
    pub(crate) makes: u32,
}

impl<T> Default for Slot<T> {
    fn default() -> Self {
        Slot {
            value: None,
            fresh: false,
            makes: 0,
        }
    }
}

impl<T> Slot<T> {
    fn stale(&mut self) {
        self.fresh = false;
    }

    /// This tick's value, made from the last one's (for its buffers) the
    /// first time it is asked for.
    fn get(&mut self, make: impl FnOnce(Option<T>) -> T) -> &T {
        if !self.fresh || self.value.is_none() {
            let old = self.value.take();
            self.value = Some(make(old));
            self.fresh = true;
            self.makes += 1;
        }
        self.value.as_ref().expect("made above")
    }
}

/// The actors one read found, and the fault that ended it.
pub(crate) struct Actors {
    pub(crate) found: Vec<Seen>,
    pub(crate) result: Result<(), MemFault>,
}

impl Default for Actors {
    fn default() -> Self {
        Actors {
            found: Vec::new(),
            result: Ok(()),
        }
    }
}

/// The reads one tick shares ([`crate::arms::SharedGround`] holds them).
#[derive(Default)]
pub(crate) struct TickReads {
    pub(crate) roster: Slot<crate::guest::Roster>,
    pub(crate) sight: Slot<crate::vehicle::read::SharedSight>,
    /// Firefight's actors (`firefight::read_actors`).
    pub(crate) actors: Slot<Actors>,
    /// A campaign's hostile actors (`coop::read_enemies`).
    pub(crate) enemies: Slot<Actors>,
    pub(crate) objective: Slot<Option<crate::objective::Objective>>,
}

impl TickReads {
    /// A new tick: every read is made again when first asked for.
    pub(crate) fn stale(&mut self) {
        self.roster.stale();
        self.sight.stale();
        self.actors.stale();
        self.enemies.stale();
        self.objective.stale();
    }
}

/// Runs `then` on this tick's shared read in `slot` of the scope open on
/// this thread (`arms::share_ground`), made by `make` (given the last
/// tick's, for its buffers) if no bot has asked yet. With no scope open,
/// `make` reads afresh. The read is taken out of the scope while `then`
/// runs, so `then` may open other shared reads.
pub(crate) fn with<T, R>(
    slot: fn(&mut TickReads) -> &mut Slot<T>,
    make: impl FnOnce(Option<T>) -> T,
    then: impl FnOnce(&T) -> R,
) -> R {
    let Some(mut taken) = crate::arms::take_tick_slot(slot) else {
        return then(&make(None));
    };
    let out = then(taken.get(make));
    crate::arms::put_tick_slot(slot, taken);
    out
}

/// [`Actors`] made by `read` into the last tick's list.
pub(crate) fn actors(
    old: Option<Actors>,
    read: impl FnOnce(&mut Vec<Seen>) -> Result<(), MemFault>,
) -> Actors {
    let mut a = old.unwrap_or_default();
    a.found.clear();
    a.result = read(&mut a.found);
    a
}
