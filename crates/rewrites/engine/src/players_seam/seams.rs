//! The seams of rows 1 and 18 (`sim_players::system::{before, after}`): each
//! is one callout to a guest function of [`super::calls`]. The system
//! holds the row's stores outside the world while it runs; around a
//! callout the seam puts them in the world (the driver's seam scatters
//! them to the guest from there), and takes back what the callout's import
//! left, so the system resolves its handles again over the guest's writes.
//!
//! The guest frames of the callees sit below the row's scratch, which holds
//! the entry copy the unit path hands the guest ([`ENTRY_AT`]) and the
//! event and reply the death reply builds ([`EVENT_AT`], [`REPLY_AT`]).

use guest_layout::entry::{EntryError, GuestCall, Regs};
use guest_layout::memory::MemFault;
use sim_objects::ObjectTable;
use sim_objects::store::{ObjectStore, lock_objects};
use sim_players::PlayersState;
use sim_players::system::after::AfterSeams;
use sim_players::system::before::BeforeSeams;
use sim_players::system::{Entry, NONE, Stores};
use sim_world::{Access, Handle, Rng, World};

use super::calls as c;
use super::env::{ENGINE_TABLE, GAME, HUD_FLAGS, SESSION, SLOT_RECORDS, read_entry, write_entry};
use crate::sim_tick::{Callee, Callouts, GUEST_RESERVE};

/// The scratch room under the tick record: the entry copy, the event and
/// the reply.
const LOCALS: u32 = 0x200;
const ENTRY_AT: u32 = 0;
const EVENT_AT: u32 = 0x60;
const REPLY_AT: u32 = 0x90;

/// `[0x510a10]`, the marks taken so far, and `[0x4cf758]`, the most a tick
/// may take. Neither is a store: the guest keeps them as globals.
const MARK_COUNT: u32 = 0x0051_0a10;
const MARK_LIMIT: u32 = 0x004c_f758;
/// `[0x502128]`, the tick count of the last mark, and `[0x510819]`, the
/// byte it sets. `[0x411690]` points at the kernel's tick count, which
/// `3314b0` reads.
const MARK_TICK: u32 = 0x0050_2128;
const MARK_DIRTY: u32 = 0x0051_0819;
const KE_TICK_COUNT: u32 = 0x0041_1690;

/// `2259f0`: the player holds a spectate slot (`+0x24` is not -1) and the
/// marks taken have not passed the limit (signed).
pub(super) fn may_mark(held: bool, count: i32, limit: i32) -> bool {
    held && count <= limit
}

/// Swaps the row's stores between the world and the system's hands.
pub fn exchange(world: &mut World, players: &mut PlayersState, objects: &mut ObjectTable, rng: &mut Rng) {
    std::mem::swap(players, world.get_mut::<PlayersState>());
    std::mem::swap(objects, &mut *lock_objects(&world.get::<ObjectStore>().0));
    std::mem::swap(rng, &mut world.rng);
}

/// The seams of one row over its `Access` and callouts.
pub struct Seams<'x, 'y, 'z> {
    a: &'x mut Access<'y>,
    callouts: &'x Callouts<'z>,
}

impl<'x, 'y, 'z> Seams<'x, 'y, 'z> {
    pub fn new(a: &'x mut Access<'y>, callouts: &'x Callouts<'z>) -> Self {
        Self { a, callouts }
    }

    /// The row's scratch: [`LOCALS`] bytes from here up, below the record.
    fn scratch(&self) -> u32 {
        self.callouts.record().wrapping_sub(LOCALS)
    }

    /// A call to `callee` with the record's room and the scratch reserved.
    fn builder(&self, callee: &Callee) -> GuestCall {
        self.callouts.guest_call(callee).reserve(GUEST_RESERVE.wrapping_add(LOCALS))
    }

    /// One callout: the stores into the world, the call, the stores back.
    /// The stores come back whether or not the call returns.
    async fn call(&mut self, st: &mut Stores<'_>, callee: &Callee, call: GuestCall) -> Result<Regs, EntryError> {
        st.touched.clear();
        exchange(self.a.lend(), st.players, st.objects, st.rng);
        let done = self.callouts.call(&mut *self.a, callee, call).await;
        exchange(self.a.lend(), st.players, st.objects, st.rng);
        done
    }

    /// A callout that takes the entry copy by pointer and may change it.
    async fn call_entry(
        &mut self,
        st: &mut Stores<'_>,
        entry: &mut Entry,
        callee: &Callee,
        build: impl FnOnce(GuestCall, u32) -> GuestCall,
    ) -> Result<(), EntryError> {
        let at = self.scratch().wrapping_add(ENTRY_AT);
        self.callouts.write(|m| write_entry(m, at, entry))?;
        let call = build(self.builder(callee), at);
        self.call(st, callee, call).await?;
        *entry = self.callouts.read(|m| read_entry(m, at))?;
        Ok(())
    }

    /// The body address of the object `raw` names, by its slot.
    fn body_addr(st: &Stores<'_>, raw: u32) -> u32 {
        st.object(raw).map_or(0, |o| o.body_addr)
    }
}

impl BeforeSeams for Seams<'_, '_, '_> {
    type Error = EntryError;

    async fn prologue(&mut self, st: &mut Stores<'_>) -> Result<(), EntryError> {
        let call = self.builder(&c::PROLOGUE).ecx(self.callouts.record());
        self.call(st, &c::PROLOGUE, call).await?;
        Ok(())
    }

    async fn spawn_ok(&mut self, st: &mut Stores<'_>, player: Handle) -> Result<bool, EntryError> {
        let call = self.builder(&c::SPAWN_OK).eax(player.raw());
        Ok(self.call(st, &c::SPAWN_OK, call).await?.eax & 0xff != 0)
    }

    async fn respawn_a(&mut self, st: &mut Stores<'_>, player: Handle) -> Result<(), EntryError> {
        let call = self.builder(&c::RESPAWN_A).eax(player.raw());
        self.call(st, &c::RESPAWN_A, call).await?;
        Ok(())
    }

    async fn spawn_at(&mut self, st: &mut Stores<'_>, player: Handle) -> Result<(), EntryError> {
        let call = self.builder(&c::SPAWN_AT).args([player.raw()]);
        self.call(st, &c::SPAWN_AT, call).await?;
        Ok(())
    }

    async fn spawn_done(&mut self, st: &mut Stores<'_>) -> Result<(), EntryError> {
        let call = self.builder(&c::SPAWN_DONE);
        self.call(st, &c::SPAWN_DONE, call).await?;
        Ok(())
    }

    async fn coop_walk(&mut self, st: &mut Stores<'_>) -> Result<(), EntryError> {
        let call = self.builder(&c::COOP_WALK);
        self.call(st, &c::COOP_WALK, call).await?;
        Ok(())
    }

    async fn display_test(&mut self, st: &mut Stores<'_>) -> Result<bool, EntryError> {
        let call = self.builder(&c::DISPLAY_TEST);
        Ok(self.call(st, &c::DISPLAY_TEST, call).await?.eax & 0xff != 0)
    }

    async fn hud_flags(&mut self, _st: &mut Stores<'_>) -> Result<(), EntryError> {
        self.callouts.write(|m| -> Result<(), MemFault> {
            m.set_u8(HUD_FLAGS + 3, 0)?;
            m.set_u8(HUD_FLAGS, 0)?;
            m.set_u8(HUD_FLAGS + 2, 1)
        })?;
        Ok(())
    }

    async fn no_body(&mut self, st: &mut Stores<'_>, unit: u32) -> Result<(), EntryError> {
        let call = self.builder(&c::NO_BODY).edi(unit);
        self.call(st, &c::NO_BODY, call).await?;
        Ok(())
    }

    async fn user_entry(&mut self, st: &mut Stores<'_>, player: Handle, entry: &mut Entry) -> Result<(), EntryError> {
        let h = player.raw();
        self.call_entry(st, entry, &c::USER_ENTRY, move |call, e| call.eax(h).args([e])).await
    }

    async fn reply_c(
        &mut self,
        st: &mut Stores<'_>,
        player: Handle,
        unit: u32,
        entry: &mut Entry,
    ) -> Result<(), EntryError> {
        let h = player.raw();
        self.call_entry(st, entry, &c::REPLY_C, move |call, e| call.args([h, unit, e])).await
    }

    async fn reply_d(
        &mut self,
        st: &mut Stores<'_>,
        player: Handle,
        unit: u32,
        entry: &mut Entry,
    ) -> Result<(), EntryError> {
        let h = player.raw();
        self.call_entry(st, entry, &c::REPLY_D, move |call, e| call.eax(h).args([unit, e])).await
    }

    async fn may_mark(&mut self, st: &mut Stores<'_>, player: Handle) -> Result<bool, EntryError> {
        let held = st.player(player).is_some_and(|p| p.u32_at(0x24) != NONE);
        let (count, limit) = self.callouts.read(|m| -> Result<(i32, i32), MemFault> {
            Ok((m.u32(MARK_COUNT)? as i32, m.u32(MARK_LIMIT)? as i32))
        })?;
        Ok(may_mark(held, count, limit))
    }

    async fn mark(&mut self, st: &mut Stores<'_>, player: Handle) -> Result<(), EntryError> {
        if !st.player(player).is_some_and(|p| p.u32_at(0x24) != NONE) {
            return Ok(());
        }
        self.callouts.write(|m| -> Result<(), MemFault> {
            let tick = m.u32(m.u32(KE_TICK_COUNT)?)?;
            let count = m.u32(MARK_COUNT)?.wrapping_add(1);
            m.set_u32(MARK_COUNT, count)?;
            m.set_u32(MARK_TICK, tick)?;
            m.set_u8(MARK_DIRTY, 1)
        })?;
        Ok(())
    }

    async fn client_mark(&mut self, st: &mut Stores<'_>, player: Handle, found: u32) -> Result<(), EntryError> {
        let call = self.builder(&c::CLIENT_MARK).eax(player.raw()).ecx(found);
        self.call(st, &c::CLIENT_MARK, call).await?;
        Ok(())
    }

    async fn local_mark(&mut self, st: &mut Stores<'_>, found: u32) -> Result<(), EntryError> {
        let call = self.builder(&c::LOCAL_MARK).eax(found);
        self.call(st, &c::LOCAL_MARK, call).await?;
        Ok(())
    }
}

impl AfterSeams for Seams<'_, '_, '_> {
    type Error = EntryError;

    async fn controls(&mut self, st: &mut Stores<'_>, unit: u32, control: u32) -> Result<(), EntryError> {
        let call = self.builder(&c::CONTROLS).ebx(0).edx(unit).xmm0(0).args([control, 0, 0, 0]);
        self.call(st, &c::CONTROLS, call).await?;
        Ok(())
    }

    async fn holds(&mut self, st: &mut Stores<'_>, unit: u32) -> Result<bool, EntryError> {
        let call = self.builder(&c::HOLDS).args([unit]);
        Ok(self.call(st, &c::HOLDS, call).await?.eax & 0xff != 0)
    }

    async fn flag_unit(&mut self, st: &mut Stores<'_>, unit: u32) -> Result<(), EntryError> {
        let flags = Self::body_addr(st, unit).wrapping_add(0x10a);
        let call = self.builder(&c::FLAG_UNIT).eax(unit).ecx(flags);
        self.call(st, &c::FLAG_UNIT, call).await?;
        Ok(())
    }

    async fn death_reply(&mut self, st: &mut Stores<'_>, player: Handle) -> Result<(), EntryError> {
        let handle = player.raw();
        let unit = st.player(player).map_or(NONE, |p| p.u32_at(0x2c));
        let (event, reply) = (self.scratch().wrapping_add(EVENT_AT), self.scratch().wrapping_add(REPLY_AT));
        // The event record `a7c50` and `19eb30` take: `0x24` bytes.
        self.callouts.write(|m| -> Result<(), MemFault> {
            m.set_u32(event, 0)?;
            m.set_u32(event.wrapping_add(4), 0x2e)?;
            for off in [8, 0xc, 0x10, 0x18] {
                m.set_u32(event.wrapping_add(off), NONE)?;
            }
            m.set_u32(event.wrapping_add(0x14), handle)?;
            m.set_u32(event.wrapping_add(0x1c), 0)?;
            m.set_u16(event.wrapping_add(0x20), 0xffff)
        })?;
        let call = self.builder(&c::EVENT_SEND).edx(event);
        self.call(st, &c::EVENT_SEND, call).await?;
        let call = self.builder(&c::EVENT_QUEUE).edi(event);
        self.call(st, &c::EVENT_QUEUE, call).await?;
        let arg = self.callouts.read(|m| -> Result<u32, MemFault> {
            let s = m.u32(SESSION)?;
            m.u32(m.u32(s.wrapping_add(0x144))?.wrapping_add(0x28))
        })?;
        self.callouts.write(|m| m.set_u16(reply.wrapping_add(0x7c), 0xffff))?;
        let call = self.builder(&c::REPLY_BUILD).edx(reply).args([arg]);
        self.call(st, &c::REPLY_BUILD, call).await?;
        self.callouts.write(|m| -> Result<(), MemFault> {
            m.set_u8(reply.wrapping_add(0x84), 0x29)?;
            let word = m.u32(reply.wrapping_add(4))?;
            m.set_u32(reply.wrapping_add(4), word | 4)
        })?;
        let call = self.builder(&c::REPLY_UNIT).args([unit, reply.wrapping_add(8)]);
        self.call(st, &c::REPLY_UNIT, call).await?;
        let call = self.builder(&c::REPLY_SEND).args([reply, unit, NONE, NONE, NONE, 0]);
        self.call(st, &c::REPLY_SEND, call).await?;
        Ok(())
    }

    async fn fade(&mut self, st: &mut Stores<'_>, slot: u32, amount: f32) -> Result<(), EntryError> {
        let call = self.builder(&c::FADE).ecx(slot).args([amount.to_bits()]);
        self.call(st, &c::FADE, call).await?;
        Ok(())
    }

    async fn fade_clear(&mut self, st: &mut Stores<'_>, player: Handle) -> Result<(), EntryError> {
        let call = self.builder(&c::FADE_CLEAR).eax(player.raw());
        self.call(st, &c::FADE_CLEAR, call).await?;
        Ok(())
    }

    async fn entity_flags(&mut self, st: &mut Stores<'_>, index: u32, flags: u32) -> Result<(), EntryError> {
        // `a7840` inlined: the player's entity, when the engine table has one.
        let entity = self.callouts.read(|m| -> Result<Option<u32>, MemFault> {
            let game = m.u32(GAME)?;
            let engine = m.u32(game.wrapping_add(0xc14))?;
            if m.u32(ENGINE_TABLE.wrapping_add(engine.wrapping_mul(4)))? == 0 {
                return Ok(None);
            }
            let s = m.u32(game.wrapping_add((index as i16 as i32 as u32).wrapping_mul(4)).wrapping_add(0x2c))?;
            Ok((s != NONE).then_some(s))
        })?;
        if let Some(entity) = entity {
            let call = self.builder(&c::ENTITY_FLAGS).args([entity, flags]);
            self.call(st, &c::ENTITY_FLAGS, call).await?;
        }
        Ok(())
    }

    async fn clear_slot_record(&mut self, _st: &mut Stores<'_>, slot: u32) -> Result<(), EntryError> {
        self.callouts.write(|m| -> Result<(), MemFault> {
            let record = m.u32(SLOT_RECORDS)?.wrapping_add(slot.wrapping_mul(0x88));
            m.set_u32(record.wrapping_add(0x80), 0)?;
            m.set_u32(record.wrapping_add(0x84), 0)
        })?;
        Ok(())
    }

    async fn timers(&mut self, st: &mut Stores<'_>, player: Handle) -> Result<(), EntryError> {
        let call = self.builder(&c::TIMERS).eax(player.raw());
        self.call(st, &c::TIMERS, call).await?;
        Ok(())
    }

    async fn inside(&mut self, st: &mut Stores<'_>, id: u32, unit: u32) -> Result<bool, EntryError> {
        let body = Self::body_addr(st, unit).wrapping_add(0x30);
        let call = self.builder(&c::INSIDE).eax(id).edi(body);
        Ok(self.call(st, &c::INSIDE, call).await?.eax & 0xff != 0)
    }

    async fn switch(&mut self, st: &mut Stores<'_>, word: u16) -> Result<(), EntryError> {
        // `eax` keeps the globals pointer's high half, as the guest leaves it.
        let g = st.players.globals.addr;
        let call = self.builder(&c::SWITCH).eax((g & 0xffff_0000) | u32::from(word));
        self.call(st, &c::SWITCH, call).await?;
        Ok(())
    }

    async fn step(&mut self, st: &mut Stores<'_>, player: Handle) -> Result<(), EntryError> {
        let call = self.builder(&c::STEP).args([player.raw()]);
        self.call(st, &c::STEP, call).await?;
        Ok(())
    }

    async fn slot_step(&mut self, st: &mut Stores<'_>, player: Handle) -> Result<(), EntryError> {
        let call = self.builder(&c::SLOT_STEP).eax(player.raw());
        self.call(st, &c::SLOT_STEP, call).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn may_mark_needs_a_held_slot_and_a_count_within_the_limit() {
        assert!(may_mark(true, 0, 0), "equal passes: the guest's jg falls through");
        assert!(may_mark(true, -3, 2));
        assert!(!may_mark(true, 3, 2));
        assert!(!may_mark(true, 1, -1), "the compare is signed");
        assert!(!may_mark(false, 0, 10), "a player holding no slot never may");
    }

    #[test]
    fn the_marks_are_no_longer_callouts() {
        for callee in c::BEFORE.iter().chain(c::AFTER) {
            assert!(![0x0022_59f0, 0x0022_59a0].contains(&callee.entry), "{} is Rust now", callee.name);
        }
    }

    /// The swap is its own inverse: the stores the system holds and the
    /// ones the world holds change places, and change back.
    #[test]
    fn the_exchange_swaps_the_stores_and_swaps_them_back() {
        let mut world = World::new(5);
        world.attach(Box::new(PlayersState::default())).unwrap();
        world.attach(Box::new(ObjectStore(Default::default()))).unwrap();
        let (mut players, mut objects, mut rng) = (PlayersState::default(), ObjectTable::default(), Rng::new(9));
        players.env.tick = 3;
        exchange(&mut world, &mut players, &mut objects, &mut rng);
        assert_eq!((world.get::<PlayersState>().env.tick, world.rng.state()), (3, 9));
        assert_eq!((players.env.tick, rng.state()), (0, 5));
        exchange(&mut world, &mut players, &mut objects, &mut rng);
        assert_eq!((players.env.tick, rng.state()), (3, 9));
        assert_eq!((world.get::<PlayersState>().env.tick, world.rng.state()), (0, 5));
    }

    /// A world without the players store is a named gap.
    #[test]
    #[should_panic(expected = "the world holds no store of type")]
    fn a_world_without_the_players_store_panics_by_name() {
        let mut world = World::new(1);
        let (mut players, mut objects, mut rng) = (PlayersState::default(), ObjectTable::default(), Rng::new(1));
        exchange(&mut world, &mut players, &mut objects, &mut rng);
    }
}
