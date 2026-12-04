//! Phase 26, `first_person` `0x00165dc1`, as a `World` row
//! (docs/rewrites/sim-world/sim-world-design.md, slice S1b): the phase's Rust
//! ([`super::first_person`]) over the row's [`Gx`], whose guest calls are the
//! row's declared callouts ([`CALLEES`]), each counted in the ledger under
//! the row and bracketed by the seam.
//!
//! The row reads the players and the objects and writes the seats' state
//! (`StoreId::Seats`, which the World does not hold yet), and the players
//! through the callees' seam, as the `Port` row's seam did.
//!
//! **The block.** The first-person block is the players store's
//! (`PlayersState::first_person`, typed by
//! `sim_players::seats::first_person::block`). The phase's [`Host::block`] and
//! [`Host::put_block`] are the typed access, and [`Host::read`] and
//! [`Host::write`] lend guest memory with the block's span served from the
//! store ([`super::store`]), so no phase access reaches the guest's copy. The
//! guest's copy is written before each callout ([`Gx::flush`]), read back
//! after it ([`Gx::capture`]), and written at the end of the row for the
//! readers that remain.
//!
//! **Registers.** Each call sets what its callee reads, as the lifted body
//! does (the tables of [`super::finish`] and [`super::slot`] list them). The
//! manager's own guest calls are made by [`crate::animation_manager`], which
//! sets their registers.

use std::sync::Mutex;

use guest_layout::entry::{EntryError, GuestCall, Regs};
use guest_layout::entry::Cx;
use guest_layout::memory::{GuestMemory, MemFault};
use sim_players::{PlayersState, seats::first_person::LocalPlayer, seats::first_person::block::Block};
use sim_world::{Access, StoreId, StoreSet, Tick};

use super::store::{View, ViewMut};
use super::{BLOCK, FIRST_PERSON, Host, USER_SIZE, events, finish, pose, slot};
use crate::animation_manager::{
    FIND_OVERLAY, FIND_TRANSITION, PRELOAD, REARM_OVERLAY, REQUEST_RESOURCE, SELECT_ACTION, STATE_PREDICT,
};
use crate::sim_tick::{Callee, Callouts, GUEST_RESERVE, RowFuture, WorldRow};

/// What the callees read: the players and the objects the first-person
/// block is refreshed from.
const READS: StoreSet = StoreSet::of(&[StoreId::Objects, StoreId::Players]);
/// What they write: the seats' state, and the players (imported after each
/// call).
const WRITES: StoreSet = StoreSet::of(&[StoreId::Players, StoreId::Seats]);

/// The pose's callees read and write the first-person block (the players
/// store's) and guest memory outside any store.
const POSE_STORES: StoreSet = StoreSet::of(&[StoreId::Players]);

const fn pose_callee(entry: u32, name: &'static str) -> Callee {
    Callee { entry, name, reads: POSE_STORES, writes: POSE_STORES }
}

const fn callee(entry: u32, name: &'static str) -> Callee {
    Callee { entry, name, reads: READS, writes: WRITES }
}

/// The resource cache's callees (the nine tag predictions and the resource
/// request, `0x12cc10`, `0x12dcb0` and `0x1236f0` under their wrappers) write
/// the cache's request lists and the flag byte of the resource they are
/// given (`[esi+0x1e]`, `[esi+0x1f]` or `[esi+0xf]`): guest memory no store
/// holds, and no seat's state. They name the players only, as the seam
/// imports them after each call.
const CACHE_WRITES: StoreSet = StoreSet::of(&[StoreId::Players]);

const fn cache_callee(entry: u32, name: &'static str) -> Callee {
    Callee { entry, name, reads: READS, writes: CACHE_WRITES }
}

/// Whether a callout's scatter keeps the live first-person block in the arena
/// (`sim_bridge::world::scatter_callout`) though the callee no longer names
/// the seats: the cache's callees run in the middle of the same walk and
/// scattered this way when they did.
pub fn keeps_live_block(entry: u32) -> bool {
    [
        REQUEST_RESOURCE,
        events::PREDICT_BITMAP,
        events::PREDICT_MODEL,
        events::PREDICT_TAG,
        events::PREDICT_BLOCK,
        events::PREDICT_INSTANCE,
        events::PREDICT_GEOMETRY_A,
        events::PREDICT_GEOMETRY_B,
        events::PREDICT_LIGHTMAP_A,
        events::PREDICT_LIGHTMAP_B,
    ]
    .contains(&entry)
}

/// Every guest function the row calls, in the order the phase first calls
/// them. The CRT `fmod` is Rust ([`sim_players::seats::crt::fmod`]), as are the event dispatcher and its two callbacks of
/// [`finish::CALLBACKS`] ([`slot::event_callback`]); the sound start they call is declared.
pub const CALLEES: &[Callee] = &[
    callee(events::STATE_START, "fp_state_entry_start"),
    callee(events::DATUM_DELETE, "fp_state_link_delete"),
    callee(SELECT_ACTION, "fp_select_action"),
    callee(FIND_TRANSITION, "fp_find_transition"),
    callee(FIND_OVERLAY, "fp_find_overlay"),
    callee(REARM_OVERLAY, "fp_rearm_overlay"),
    callee(STATE_PREDICT, "fp_state_predict"),
    cache_callee(REQUEST_RESOURCE, "fp_request_resource"),
    callee(PRELOAD, "fp_preload_clip"),
    callee(slot::SOUND_START, "fp_sound_start"),
    callee(events::SOUND_STOP, "fp_sound_stop"),
    cache_callee(events::PREDICT_BITMAP, "fp_predict_bitmap"),
    cache_callee(events::PREDICT_MODEL, "fp_predict_model"),
    cache_callee(events::PREDICT_TAG, "fp_predict_tag"),
    cache_callee(events::PREDICT_BLOCK, "fp_predict_block"),
    cache_callee(events::PREDICT_INSTANCE, "fp_predict_instance"),
    cache_callee(events::PREDICT_GEOMETRY_A, "fp_predict_geometry_a"),
    cache_callee(events::PREDICT_GEOMETRY_B, "fp_predict_geometry_b"),
    cache_callee(events::PREDICT_LIGHTMAP_A, "fp_predict_lightmap_a"),
    cache_callee(events::PREDICT_LIGHTMAP_B, "fp_predict_lightmap_b"),
    callee(finish::SLOT_EVENT, "fp_slot_event"),
    pose_callee(pose::FIND_TRACK, "fp_find_track"),
    pose_callee(pose::BASE_POSE, "fp_base_pose"),
    pose_callee(pose::WEAPON_LAYERS, "fp_weapon_layers"),
    pose_callee(pose::TIMER_WEIGHT, "fp_timer_weight"),
    pose_callee(pose::EVALUATE, "fp_evaluate_channel"),
    pose_callee(pose::EVALUATE_AIM, "fp_evaluate_aim"),
    Callee { entry: pose::RELOAD_FRAME, name: "fp_reload_frame", reads: READS, writes: StoreSet::of(&[]) },
    pose_callee(pose::BLEND_POSE, "fp_blend_pose"),
    pose_callee(pose::NODE_MATRICES, "fp_node_matrices"),
    pose_callee(pose::MATRICES, "fp_matrices"),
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

    fn block(&self, user: u32) -> Result<Block, MemFault> {
        let access = self.a.lock().unwrap_or_else(|e| e.into_inner());
        let access = access.as_ref().expect("the row holds its access between callouts");
        let players = access.read(StoreId::Players).get::<PlayersState>();
        players.block(user as usize).ok_or(MemFault { addr: BLOCK, len: USER_SIZE, write: false })
    }

    fn put_block(&self, user: u32, block: &Block) -> Result<(), MemFault> {
        let mut access = self.a.lock().unwrap_or_else(|e| e.into_inner());
        let access = access.as_mut().expect("the row holds its access between callouts");
        let players = access.write(StoreId::Players).get_mut::<PlayersState>();
        if players.set_block(user as usize, block) {
            Ok(())
        } else {
            Err(MemFault { addr: BLOCK, len: USER_SIZE, write: true })
        }
    }

    /// Guest memory with the block served from the players store.
    fn read<T>(&self, f: impl FnOnce(&dyn GuestMemory) -> T) -> T {
        let access = self.a.lock().unwrap_or_else(|e| e.into_inner());
        let access = access.as_ref().expect("the row holds its access between callouts");
        let first = &access.read(StoreId::Players).get::<PlayersState>().first_person;
        let span: &[u8] = if first.addr == 0 { &[] } else { &first.bytes };
        self.c.read(|m| f(&View { inner: m, base: first.addr, bytes: span }))
    }

    fn write<T>(&self, f: impl FnOnce(&mut dyn GuestMemory) -> T) -> T {
        let mut access = self.a.lock().unwrap_or_else(|e| e.into_inner());
        let access = access.as_mut().expect("the row holds its access between callouts");
        let first = &mut access.write(StoreId::Players).get_mut::<PlayersState>().first_person;
        let base = first.addr;
        let span: &mut [u8] = if base == 0 { &mut [] } else { &mut first.bytes };
        self.c.write(|m| f(&mut ViewMut { inner: m, base, bytes: span }))
    }

    fn esp(&self) -> u32 {
        self.c.entry_esp()
    }

    // Written out so the future's `Send` is stated where the trait asks it.
    #[allow(clippy::manual_async_fn)]
    fn call(&self, call: GuestCall) -> impl std::future::Future<Output = Result<Regs, EntryError>> + Send {
        async move {
            // The store is the truth: the guest callee reads the block as
            // the phase left it, and what it writes comes back.
            self.flush()?;
            let regs = self.call_declared(call).await;
            self.capture()?;
            regs
        }
    }
}

impl Gx<'_, '_> {
    /// The row's body: the phase over this host, and the block moved out to
    /// the guest at the end, where the readers that remain find it.
    async fn run(&self) -> Result<(), EntryError> {
        super::first_person(self, GUEST_RESERVE).await?;
        Ok(self.flush()?)
    }

    /// The block, written to the guest.
    fn flush(&self) -> Result<(), MemFault> {
        let access = self.a.lock().unwrap_or_else(|e| e.into_inner());
        let access = access.as_ref().expect("the row holds its access between callouts");
        let players = access.read(StoreId::Players).get::<PlayersState>();
        self.c.write(|m| players.scatter_first_person(m))
    }

    /// The block, read back from the guest after a callee wrote it.
    fn capture(&self) -> Result<(), MemFault> {
        let mut access = self.a.lock().unwrap_or_else(|e| e.into_inner());
        let access = access.as_mut().expect("the row holds its access between callouts");
        let players = access.write(StoreId::Players).get_mut::<PlayersState>();
        self.c.read(|m| players.capture_first_person(m))
    }

    async fn call_declared(&self, call: GuestCall) -> Result<Regs, EntryError> {
        {
            let callee = CALLEES
                .iter()
                .find(|c| c.entry == call.target)
                .unwrap_or_else(|| panic!("first_person calls {:#x}, which it did not declare", call.target));
            let a = self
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
        gx.run().await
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
            .chain(events::GUEST_CALLS)
            .chain(pose::GUEST_CALLS)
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
