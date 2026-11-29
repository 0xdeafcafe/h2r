//! Phase 26, `first_person` `0x00165dc1`, as a `World` row
//! (docs/engine/sim-world-design.md, slice S1b): the phase's Rust
//! ([`super::first_person`]) over the row's [`Gx`], whose guest calls are the
//! row's declared callouts ([`CALLEES`]), each counted in the ledger under
//! the row and bracketed by the seam.
//!
//! The row reads the players and the objects and writes the seats' state
//! (`StoreId::Seats`, which the World does not hold yet), and the players
//! through the callees' seam, as the `Port` row's seam did. Until the seats'
//! store holds the first-person block, the row reaches it in guest memory
//! through the callout handle ([`Host::read`], [`Host::write`]).
//!
//! **Registers.** Each call sets what its callee reads, as the lifted body
//! does (the tables of [`super::finish`] and [`super::slot`] list them). The
//! manager's own guest calls are made by [`crate::animation_manager`], which
//! sets their registers.

use std::sync::Mutex;

use guest_layout::entry::{EntryError, GuestCall, Regs};
use guest_layout::entry::Cx;
use guest_layout::memory::{GuestMemory, MemFault};
use sim_players::{PlayersState, seats::first_person::LocalPlayer};
use sim_world::{Access, StoreId, StoreSet, Tick};

use super::{FIRST_PERSON, Host, finish, slot};
use crate::animation_manager::{
    BEGIN_BLEND, DISPATCH_EVENTS, INSTALL_TRANSITION, LOOKUP_GRAPH_CLIP, REMAP_CLIP,
    RESOLVE_ELEMENT,
};
use crate::sim_tick::{Callee, Callouts, GUEST_RESERVE, RowFuture, WorldRow};

/// What the callees read: the players and the objects the first-person
/// block is refreshed from.
const READS: StoreSet = StoreSet::of(&[StoreId::Objects, StoreId::Players]);
/// What they write: the seats' state, and the players (imported after each
/// call).
const WRITES: StoreSet = StoreSet::of(&[StoreId::Players, StoreId::Seats]);

const fn callee(entry: u32, name: &'static str) -> Callee {
    Callee { entry, name, reads: READS, writes: WRITES }
}

/// Every guest function the row calls, in the order the phase first calls
/// them. The CRT `fmod` reads and writes no store. The two callbacks of
/// [`finish::CALLBACKS`] are handed to the guest, not called, and stay in
/// [`super::GUEST_CALLS`].
pub const CALLEES: &[Callee] = &[
    callee(slot::STATE_EVENT, "fp_state_event"),
    callee(INSTALL_TRANSITION, "fp_install_transition"),
    callee(LOOKUP_GRAPH_CLIP, "fp_graph_clip_lookup"),
    callee(REMAP_CLIP, "fp_remap_clip"),
    callee(RESOLVE_ELEMENT, "fp_resolve_element"),
    callee(slot::CHANNEL_EVENT, "fp_channel_event"),
    callee(slot::TAG_EVENT, "fp_tag_event"),
    callee(DISPATCH_EVENTS, "fp_dispatch_events"),
    callee(BEGIN_BLEND, "fp_begin_blend"),
    callee(finish::SLOT_EVENT, "fp_slot_event"),
    Callee { entry: finish::FMOD, name: "fp_fmod", reads: StoreSet::EMPTY, writes: StoreSet::EMPTY },
    callee(finish::POSE, "fp_pose"),
];

/// The row: its callees and its body.
pub const ROW: WorldRow = WorldRow { body: first_person_body, callees: CALLEES };

/// The World row over a guest-backed fixture, without the production scatter seam.
pub async fn run_alone(cx: &Cx) -> Result<(), EntryError> {
    crate::sim_tick::run_row_alone(cx, FIRST_PERSON, &Tick::new(0, 30)).await
}

/// The host of the row's body: the callout handle and the row's own borrow,
/// which each callout lends to the seam (`Callouts::call` reaches the
/// world through it). The borrow is taken out for a call and put back after,
/// so the lock is never held across the await.
pub struct Gx<'a, 'b> {
    c: &'a Callouts<'a>,
    a: Mutex<Option<&'a mut Access<'b>>>,
}

impl Host for Gx<'_, '_> {
    fn local_player(&self, user: u32) -> Result<Option<LocalPlayer>, MemFault> {
        let access = self.a.lock().unwrap_or_else(|e| e.into_inner());
        let access = access.as_ref().expect("the row holds its access between callouts");
        let players = access.read(StoreId::Players).get::<PlayersState>();
        Ok(LocalPlayer::from_store(players, user as usize))
    }

    fn read<T>(&self, f: impl FnOnce(&dyn GuestMemory) -> T) -> T {
        self.c.read(f)
    }

    fn write<T>(&self, f: impl FnOnce(&mut dyn GuestMemory) -> T) -> T {
        self.c.write(f)
    }

    fn esp(&self) -> u32 {
        self.c.entry_esp()
    }

    fn call(&self, call: GuestCall) -> impl std::future::Future<Output = Result<Regs, EntryError>> + Send {
        async move {
            let callee = CALLEES
                .iter()
                .find(|c| c.entry == call.target)
                .unwrap_or_else(|| panic!("first_person calls {:#x}, which it did not declare", call.target));
            let mut a = self
                .a
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
                .expect("a callout is made with the row's borrow");
            let regs = self.c.call(&mut *a, callee, call).await;
            *self.a.lock().unwrap_or_else(|e| e.into_inner()) = Some(a);
            regs
        }
    }
}

fn first_person_body<'a>(a: &'a mut Access<'_>, _: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        // The standalone tick lender starts with an empty player store.
        // Import its arena snapshot before reading local-player inputs.
        if a.read(StoreId::Players).get::<PlayersState>().globals.addr == 0 {
            c.read(|m| crate::players_seam::refresh_players(a.write(StoreId::Players), m));
        }
        let gx = Gx { c, a: Mutex::new(Some(a)) };
        super::first_person(&gx, GUEST_RESERVE).await
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim_tick::{Run, SYSTEMS};

    /// Every guest function the phase calls is declared, once, inside the
    /// row's own sets.
    #[test]
    fn the_row_declares_its_callouts() {
        let row = SYSTEMS.iter().find(|r| r.entry == FIRST_PERSON).unwrap();
        assert!(matches!(row.run, Run::World(_)));
        let mut declared: Vec<u32> = row.callees().iter().map(|c| c.entry).collect();
        let mut called: Vec<u32> = super::super::GUEST_CALLS
            .iter()
            .chain(slot::GUEST_CALLS)
            .chain(crate::animation_manager::GUEST_CALLS)
            .copied()
            .filter(|t| !finish::CALLBACKS.contains(t))
            .collect();
        declared.sort_unstable();
        called.sort_unstable();
        assert_eq!(declared, called);
        declared.dedup();
        assert_eq!(declared.len(), CALLEES.len(), "no callee is declared twice");
        for c in row.callees() {
            for store in c.reads.union(c.writes).iter() {
                assert!(row.reads.union(row.writes).contains(store), "{} touches {}", c.name, store.name());
            }
        }
    }
}
