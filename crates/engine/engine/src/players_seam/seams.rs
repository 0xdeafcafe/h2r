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
use sim_players::system::{Entry, MACHINE_CLIENT, NONE, Stores, damage_reply, leaves, messages};
use sim_world::{Access, Handle, Rng, World};

use super::calls as c;
use super::spawn;
use super::env::{self, HUD_FLAGS, SESSION, SLOT_RECORDS, read_entry, write_entry};
use crate::sim_tick::{Callee, Callouts};

/// The scratch room under the tick record: the entry copy, the event and
/// the reply.
const LOCALS: u32 = 0x200;
const ENTRY_AT: u32 = 0;
const EVENT_AT: u32 = 0x60;
const REPLY_AT: u32 = 0x90;
const NETWORK_AT: u32 = 0x120;
const EVENT_CHANNEL: u32 = 0x004c_edf0;
const SPECTATE_CHANNEL: u32 = 0x004c_ef58;
/// The entry's action byte (`+0x1c`) and the bits `14f820` reads as the
/// unit's exit request (`& 6`).
const ACTION_BITS_AT: usize = 0x1c;
const EXIT_BITS: u8 = 6;
/// `[0x510c54]`, the game's time record.
const TIME: u32 = 0x0051_0c54;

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
        self.callouts.guest_call(callee).reserve(crate::sim_tick::below(LOCALS))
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

    async fn send_message<const WORDS: usize>(
        &mut self,
        kind: u32,
        channel: u32,
        payload: [u32; WORDS],
    ) -> Result<(), EntryError> {
        let at = self.scratch().wrapping_add(NETWORK_AT);
        let channel = self.callouts.write(|m| -> Result<u32, MemFault> {
            for (i, word) in payload.into_iter().enumerate() {
                m.set_u32(at.wrapping_add(i as u32 * 4), word)?;
            }
            m.u32(channel)
        })?;
        let call = self.builder(&c::NETWORK_MESSAGE)
            .eax(NONE)
            .args([kind, 0, 0, WORDS as u32 * 4, at, channel]);
        self.callouts.call(&mut *self.a, &c::NETWORK_MESSAGE, call).await?;
        Ok(())
    }
}

impl Seams<'_, '_, '_> {
    /// `19eb90`: a game event this machine posts: nothing on a client; the
    /// message to the peers on the host (`a7c50`); then the show (`19eb30`).
    async fn post_event(&mut self, st: &mut Stores<'_>, words: [u32; 9]) -> Result<(), EntryError> {
        if st.players.env.machine == MACHINE_CLIENT {
            return Ok(());
        }
        let event = self.scratch().wrapping_add(EVENT_AT);
        self.callouts.write(|m| -> Result<(), MemFault> {
            for (i, word) in words.into_iter().enumerate() {
                m.set_u32(event.wrapping_add(i as u32 * 4), word)?;
            }
            Ok(())
        })?;
        if messages::announces_over_network(st.players.env.machine) {
            self.send_message(7, EVENT_CHANNEL, messages::announcement_payload(words)).await?;
        }
        let call = self.builder(&c::EVENT_QUEUE).edi(event);
        self.call(st, &c::EVENT_QUEUE, call).await?;
        Ok(())
    }
}

impl BeforeSeams for Seams<'_, '_, '_> {
    type Error = EntryError;

    /// Row 1 runs inside the game tick, so the tick's cheats are in force.
    fn jetpack(&self) -> bool {
        sim_game::cheats::active().jetpack
    }

    async fn prologue(&mut self, st: &mut Stores<'_>) -> Result<(), EntryError> {
        let call = self.builder(&c::PROLOGUE).ecx(self.callouts.record());
        self.call(st, &c::PROLOGUE, call).await?;
        Ok(())
    }

    async fn spawn_ok(&mut self, st: &mut Stores<'_>, player: Handle) -> Result<bool, EntryError> {
        // `15dd40` in Rust (`super::spawn`); the death event is the one call out.
        let raw = player.raw();
        let globals = self.callouts.read(|m| -> Result<Option<spawn::Globals>, MemFault> {
            let game = m.u32(env::GAME)?;
            let users = m.u32(game.wrapping_add(0xc14))?;
            if m.u32(env::ENGINE_TABLE.wrapping_add(users.wrapping_mul(4)))? == 0 {
                return Ok(None);
            }
            let engine = m.u32(env::ENGINE)?;
            let time = m.u32(TIME)?;
            Ok(Some(spawn::Globals {
                machine: m.u8(engine.wrapping_add(0xc))?,
                mapped: m.u16(game.wrapping_add(0x6c))?,
                flag: m.u32(game.wrapping_add(0xc04))?,
                since: m.u32(game.wrapping_add(0x70))?,
                lives: m.u32(engine.wrapping_add(0x1b8))? as i32,
                rate: m.u16(time.wrapping_add(2))? as i16 as i32,
                tick: m.u32(time.wrapping_add(8))?,
            }))
        })?;
        let Some(g) = globals else { return Ok(true) };
        let Some(p) = st.slot(raw).and_then(|h| st.player(h)) else { return Ok(false) };
        let verdict = spawn::judge(p, &g, raw & 0xffff)
            .unwrap_or_else(|| panic!("the spawn gate divides by zero ticks per second (idiv at 0x15de24)"));
        if let Some(kind) = verdict.event {
            self.post_event(st, spawn::death_event(raw, kind)).await?;
        }
        if let Some((left, fade)) = verdict.counted {
            if let Some(p) = st.slot(raw).and_then(|h| st.player_mut(h)) {
                p.set_u32(0x164, left as u32);
                p.set_u32(0x170, fade);
            }
            AfterSeams::entity_flags(self, st, raw, 0x80).await?;
        }
        Ok(verdict.ready)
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
        self.callouts.write(|m| env::refresh_respawn_status(m, st))?;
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
        leaves::neutral_unit(st, unit);
        Ok(())
    }

    async fn user_entry(&mut self, st: &mut Stores<'_>, player: Handle, entry: &mut Entry) -> Result<(), EntryError> {
        self.callouts.write(|m| super::user_input::apply(m, st, player, *entry))?;
        Ok(())
    }

    async fn reply_c(
        &mut self,
        st: &mut Stores<'_>,
        player: Handle,
        unit: u32,
        entry: &mut Entry,
    ) -> Result<(), EntryError> {
        let h = player.raw();
        // `14f820` takes the entry's action bits 1 and 2 (`+0x1c`, X) as the
        // unit's exit from its seat, on the press. A seat a game's detach
        // rule serves waits for the release instead
        // (`sim_objects::unit_update::detach`).
        if entry.u8_at(ACTION_BITS_AT) & EXIT_BITS != 0
            && sim_objects::unit_update::detach::suppress_exit(st.objects, guest_layout::Datum(unit))
        {
            entry.set_u8(ACTION_BITS_AT, entry.u8_at(ACTION_BITS_AT) & !EXIT_BITS);
        }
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

    async fn client_mark(&mut self, _st: &mut Stores<'_>, player: Handle, found: u32) -> Result<(), EntryError> {
        self.send_message(0x19, SPECTATE_CHANNEL, messages::spectate_payload(player, found)).await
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
        if messages::announces_over_network(st.players.env.machine) {
            let words = self.callouts.read(|m| -> Result<[u32; 9], MemFault> {
                let mut words = [0; 9];
                for (i, word) in words.iter_mut().enumerate() {
                    *word = m.u32(event.wrapping_add(i as u32 * 4))?;
                }
                Ok(words)
            })?;
            self.send_message(7, EVENT_CHANNEL, messages::announcement_payload(words)).await?;
        }
        let call = self.builder(&c::EVENT_QUEUE).edi(event);
        self.call(st, &c::EVENT_QUEUE, call).await?;
        let arg = self.callouts.read(|m| -> Result<u32, MemFault> {
            let s = m.u32(SESSION)?;
            m.u32(m.u32(s.wrapping_add(0x144))?.wrapping_add(0x28))
        })?;
        self.callouts.write(|m| env::write_damage_reply(m, reply, arg))?;
        self.callouts.write(|m| -> Result<(), MemFault> {
            m.set_u8(reply.wrapping_add(0x84), 0x29)?;
            let word = m.u32(reply.wrapping_add(4))?;
            m.set_u32(reply.wrapping_add(4), word | 4)
        })?;
        let owner = damage_reply::owner(st, unit);
        self.callouts.write(|m| env::write_damage_owner(m, reply.wrapping_add(8), owner))?;
        let call = self.builder(&c::REPLY_SEND).args([reply, unit, NONE, NONE, NONE, 0]);
        self.call(st, &c::REPLY_SEND, call).await?;
        Ok(())
    }

    async fn fade(&mut self, _st: &mut Stores<'_>, slot: u32, amount: f32) -> Result<(), EntryError> {
        self.callouts.write(|m| super::fade::apply(m, slot, amount))?;
        Ok(())
    }

    async fn entity_flags(&mut self, _st: &mut Stores<'_>, index: u32, flags: u32) -> Result<(), EntryError> {
        let entity = self.callouts.read(|m| env::player_entity(m, index as u16))?;
        if let Some(entity) = entity {
            // `b58c0` in Rust: guest memory no store holds.
            self.callouts.write(|m| env::entity_flags(m, entity, flags))?;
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
        if let Some(unit) = leaves::advance_camo_timer(st, player) {
            let rate = self.callouts.read(env::camouflage_fade_rate)?;
            if let Some(entity) = leaves::expire_camouflage(st, unit, rate) {
                self.callouts.write(|m| env::entity_flags(m, entity, 0x80_0000))?;
            }
        }
        leaves::advance_secondary_timer(st, player);
        Ok(())
    }

    async fn inside(&mut self, st: &mut Stores<'_>, id: u32, unit: u32) -> Result<bool, EntryError> {
        Ok(self.callouts.read(|m| super::volumes::inside(m, st, id, unit))?)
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
