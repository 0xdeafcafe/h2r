//! The players' tick phases on the guest (docs/engine/sim-world.md,
//! "Systems"): the adapter that runs `sim_players::system::before` and
//! `sim_players::system::after` for phases 1 (`players_before` `0x14d3a0`)
//! and 18 (`players_after` `0x14d8b0`) of the tick.
//!
//! A phase starts by reading the stores from the guest (the guest's phases
//! before it wrote the arena, so the World's copy is stale), the globals the
//! system reads as an [`Env`] and the World's [`Rng`] from the seed word
//! `[[0x4e7408]]`. The system runs over them. Each seam is one guest call:
//! before it the adapter scatters the players, the bodies of the objects the
//! system touched and the Rng's state to the guest; after it the adapter
//! reads the players, the objects when the callee can change them
//! ([`Reread::All`]) and the seed back. At the end of the phase the stores
//! are scattered once more, so the guest phases after it see what the
//! system did, and the World's Rng takes the stream's state.
//!
//! The guest frames of the calls sit below the phase's scratch, which holds
//! the entry copy the unit path hands the guest (`ENTRY_AT`), and the event
//! and the reply the death reply builds (`EVENT_AT`, `REPLY_AT`).

use engine::sim_tick;
use guest_layout::entry::{Cx, EntryError, EntryFuture, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_objects::{ImportError as ObjectImportError, ObjectTable};
use sim_players::system::after::{self, AfterSeams};
use sim_players::system::before::{self, BeforeSeams};
use sim_players::system::entry::{ENTRIES, ENTRY_BASE, ENTRY_SIZE};
use sim_players::system::{Entry, Env, NONE, Stores, SwitchRecord};
use sim_players::{ImportError as PlayersImportError, PlayersState};
use sim_world::{Handle, Rng};

const ENGINE: u32 = 0x004e_6948;
const CONFIG: u32 = 0x0051_0c54;
const DISPLAY: u32 = 0x0051_0c50;
const RNG: u32 = 0x004e_7408;
const SESSION: u32 = 0x004e_034c;
const GAME: u32 = 0x004e_9ae8;
const ENGINE_TABLE: u32 = 0x0055_e4d0;
const SLOT_RECORDS: u32 = 0x0050_2120;
const RECORDS: u32 = 0x004e_0350;
const RECORD_KIND: u32 = 0x0046_86c4;
const NO_COOP_RESPAWN: u32 = 0x004f_55e7;
/// `[0x45dbc0]`, `[0x45dbcc]` and `[0x45dbd4]` (`.rdata`): the entry's float
/// range and the co-op respawn delay.
const RANGE_MAX: u32 = 0x0045_dbc0;
const RANGE_MIN: u32 = 0x0045_dbcc;
const COOP_DELAY: u32 = 0x0045_dbd4;
/// The three HUD bytes `[0x547f70..0x547f73]` the unit path clears.
const HUD_FLAGS: u32 = 0x0054_7f70;

pub const PROLOGUE: u32 = 0x0014_d2a0;
pub const SPAWN_OK: u32 = 0x0015_dd40;
pub const RESPAWN_A: u32 = 0x0014_f0f0;
pub const SPAWN_AT: u32 = 0x0014_f2e0;
pub const SPAWN_DONE: u32 = 0x0015_ed60;
pub const COOP_WALK: u32 = 0x0014_cdd0;
pub const DISPLAY_TEST: u32 = 0x0016_3b60;
pub const NO_BODY: u32 = 0x0015_0790;
pub const USER_ENTRY: u32 = 0x001e_6b00;
pub const REPLY_C: u32 = 0x0014_f820;
pub const REPLY_D: u32 = 0x0015_05f0;
pub const MAY_MARK: u32 = 0x0022_59f0;
pub const MARK: u32 = 0x0022_59a0;
pub const CLIENT_MARK: u32 = 0x000a_9400;
pub const LOCAL_MARK: u32 = 0x0016_2d00;
pub const CONTROLS: u32 = 0x0017_6780;
pub const HOLDS: u32 = 0x000c_c460;
pub const FLAG_UNIT: u32 = 0x000b_7360;
pub const EVENT_SEND: u32 = 0x000a_7c50;
pub const EVENT_QUEUE: u32 = 0x0019_eb30;
pub const REPLY_BUILD: u32 = 0x000d_6660;
pub const REPLY_UNIT: u32 = 0x000d_66d0;
pub const REPLY_SEND: u32 = 0x000d_7b80;
pub const FADE_CLEAR: u32 = 0x0015_3cd0;
pub const FADE: u32 = 0x0015_3bd0;
pub const ENTITY_FLAGS: u32 = 0x000b_58c0;
pub const TIMERS: u32 = 0x0015_21d0;
pub const INSIDE: u32 = 0x0011_c470;
pub const SWITCH: u32 = 0x0012_b850;
pub const STEP: u32 = 0x0015_08e0;
pub const SLOT_STEP: u32 = 0x001e_6bd0;

/// Every guest function the seams call.
pub const GUEST_CALLS: &[u32] = &[
    PROLOGUE,
    SPAWN_OK,
    RESPAWN_A,
    SPAWN_AT,
    SPAWN_DONE,
    COOP_WALK,
    DISPLAY_TEST,
    NO_BODY,
    USER_ENTRY,
    REPLY_C,
    REPLY_D,
    MAY_MARK,
    MARK,
    CLIENT_MARK,
    LOCAL_MARK,
    CONTROLS,
    HOLDS,
    FLAG_UNIT,
    EVENT_SEND,
    EVENT_QUEUE,
    REPLY_BUILD,
    REPLY_UNIT,
    REPLY_SEND,
    FADE_CLEAR,
    FADE,
    ENTITY_FLAGS,
    TIMERS,
    INSIDE,
    SWITCH,
    STEP,
    SLOT_STEP,
];

pub const GUEST_CALL_LISTS: &[(&str, &[u32])] = &[("sim_bridge::sim_players", GUEST_CALLS)];

/// The scratch room under the phase's stack: the entry copy, the event
/// and the reply.
const LOCALS: u32 = 0x200;
const ENTRY_AT: u32 = 0;
const EVENT_AT: u32 = 0x60;
const REPLY_AT: u32 = 0x90;

/// What the adapter reads back after a seam.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reread {
    /// The players only: the callee reads the objects.
    Players,
    /// The players and the whole object table: the callee can create,
    /// delete or change objects.
    All,
}

/// The phases' entry (`sim_tick::Rows::players`): the phase entry and the
/// tick record.
pub fn hook(cx: Cx, entry: u32, record: u32) -> EntryFuture {
    Box::pin(async move {
        if entry == sim_tick::PLAYERS_BEFORE {
            before_phase(&cx, record).await?;
        } else {
            after_phase(&cx).await?;
        }
        Ok(Ret::new(0, 0))
    })
}

async fn before_phase(cx: &Cx, record: u32) -> Result<(), EntryError> {
    let (mut players, mut objects, mut rng, env) = cx.read(|m| load(m, Some(record)))?;
    let mut guest = Guest::new(cx, record);
    {
        let mut st = Stores::new(&mut players, &mut objects, &mut rng);
        before::run(&mut st, &env, &mut guest).await?;
        guest.out(&mut st)?;
    }
    publish(&rng);
    Ok(())
}

async fn after_phase(cx: &Cx) -> Result<(), EntryError> {
    let (mut players, mut objects, mut rng, env) = cx.read(|m| load(m, None))?;
    let mut guest = Guest::new(cx, 0);
    {
        let mut st = Stores::new(&mut players, &mut objects, &mut rng);
        after::run(&mut st, &env, &mut guest).await?;
        guest.out(&mut st)?;
    }
    publish(&rng);
    Ok(())
}

/// The World's stream takes the state the phase left it in.
fn publish(rng: &Rng) {
    crate::world::lock(&crate::world::WORLD).rng = rng.clone();
}

/// `[[0x4e7408]]`, the shared random seed.
fn seed(m: &dyn GuestMemory) -> Result<u32, MemFault> {
    m.u32(m.u32(RNG)?)
}

fn import_players(m: &dyn GuestMemory) -> Result<Option<PlayersState>, MemFault> {
    match PlayersState::import(m) {
        Ok(s) => Ok(s),
        Err(PlayersImportError::Fault(f)) => Err(f),
        Err(e) => panic!("players: the guest's players array is corrupt: {e:?}"),
    }
}

fn import_objects(m: &dyn GuestMemory) -> Result<Option<ObjectTable>, MemFault> {
    match ObjectTable::import(m) {
        Ok(t) => Ok(t),
        Err(ObjectImportError::Fault(f)) => Err(f),
        Err(e) => panic!("objects: the guest's objects array is corrupt: {e:?}"),
    }
}

/// The stores, the Rng and the env as the guest holds them now. `record` is
/// the tick record (`players_before`'s argument).
fn load(
    m: &dyn GuestMemory,
    record: Option<u32>,
) -> Result<(PlayersState, ObjectTable, Rng, Env), MemFault> {
    let players = import_players(m)?.unwrap_or_default();
    let objects = import_objects(m)?.unwrap_or_default();
    let rng = Rng::new(seed(m)?);
    let env = env(m, record)?;
    Ok((players, objects, rng, env))
}

/// The globals the systems read that no store holds.
fn env(m: &dyn GuestMemory, record: Option<u32>) -> Result<Env, MemFault> {
    let e = m.u32(ENGINE)?;
    let c = m.u32(CONFIG)?;
    let d = m.u32(DISPLAY)?;
    let mut env = Env {
        mode: m.u32(e.wrapping_add(8))?,
        machine: m.u8(e.wrapping_add(0xc))?,
        coop: m.u8(e.wrapping_add(0x134))? != 0,
        difficulty: m.u16(e.wrapping_add(0x132))? as i16,
        no_coop_respawn: m.u8(NO_COOP_RESPAWN)? != 0,
        respawn_delay: m.u32(e.wrapping_add(0x1bc))? as i32,
        rate: m.u16(c.wrapping_add(2))? as i16,
        tick_seconds: m.f32(c.wrapping_add(4))?,
        tick: m.u32(c.wrapping_add(8))?,
        display_shown: m.u8(d.wrapping_add(6))? != 0,
        display_held: m.u8(d.wrapping_add(0x22))? != 0,
        range_max: m.f32(RANGE_MAX)?,
        range_min: m.f32(RANGE_MIN)?,
        coop_delay: m.f32(COOP_DELAY)?,
        ..Env::default()
    };
    // The session's control and the scenario's switch volumes exist only
    // while a game is loaded; a phase that never asks for them does not
    // fault on their absence.
    env.session_control = (|| -> Result<u32, MemFault> {
        let s = m.u32(SESSION)?;
        m.u32(m.u32(s.wrapping_add(0x134))?.wrapping_add(0xb4))
    })()
    .unwrap_or(NONE);
    env.record_kind = m.u16(RECORD_KIND).unwrap_or(0);
    env.switch_records = (|| -> Result<Vec<SwitchRecord>, MemFault> {
        let r = m.u32(RECORDS)?;
        let count = (m.u32(r.wrapping_add(0x130))? as i32).clamp(0, 0x7fff) as u32;
        let array = m.u32(r.wrapping_add(0x134))?;
        let mut out = Vec::with_capacity(count as usize);
        for k in 0..count {
            let at = array.wrapping_add(k.wrapping_mul(0xe));
            out.push(SwitchRecord {
                id: m.u16(at)?,
                kind: m.u16(at.wrapping_add(2))?,
                word: m.u16(at.wrapping_add(4))?,
            });
        }
        Ok(out)
    })()
    .unwrap_or_default();
    if let Some(r) = record {
        env.mask = m.u32(r.wrapping_add(8))?;
        env.entries.clear();
        for i in 0..ENTRIES as u32 {
            let at = r
                .wrapping_add(ENTRY_BASE)
                .wrapping_add(ENTRY_SIZE as u32 * i);
            env.entries.push(read_entry(m, at)?);
        }
    }
    Ok(env)
}

fn read_entry(m: &dyn GuestMemory, at: u32) -> Result<Entry, MemFault> {
    let mut e = Entry::default();
    for w in 0..(ENTRY_SIZE / 4) {
        let v = m.u32(at.wrapping_add(4 * w as u32))?;
        e.0[4 * w..4 * w + 4].copy_from_slice(&v.to_le_bytes());
    }
    Ok(e)
}

fn write_entry(m: &mut dyn GuestMemory, at: u32, e: &Entry) -> Result<(), MemFault> {
    for w in 0..(ENTRY_SIZE / 4) {
        let v = u32::from_le_bytes([e.0[4 * w], e.0[4 * w + 1], e.0[4 * w + 2], e.0[4 * w + 3]]);
        m.set_u32(at.wrapping_add(4 * w as u32), v)?;
    }
    Ok(())
}

/// The seams of both systems over one phase's guest.
struct Guest<'a> {
    cx: &'a Cx,
    /// The tick record (`players_before`'s argument).
    record: u32,
    /// The room the phase keeps: [`LOCALS`] bytes from here up.
    scratch: u32,
    /// The stack the calls keep below the phase's: the driver's reserve and
    /// the scratch.
    below: u32,
}

impl<'a> Guest<'a> {
    fn new(cx: &'a Cx, record: u32) -> Self {
        let reserve = sim_tick::RECORD_SIZE;
        let below = reserve.wrapping_add(LOCALS);
        Self {
            cx,
            record,
            scratch: cx.entry().esp.wrapping_sub(below),
            below,
        }
    }

    fn call(&self, target: u32) -> GuestCall {
        GuestCall::new(target).reserve(self.below)
    }

    /// The stores to the guest: the players, the bodies of the objects the
    /// system touched since the last time, and the stream's state.
    fn out(&self, st: &mut Stores<'_>) -> Result<(), EntryError> {
        self.cx.write(|m| -> Result<(), MemFault> {
            st.players.scatter(&mut *m)?;
            for h in st.touched.drain(..) {
                st.objects.scatter_body(&mut *m, h)?;
            }
            let at = m.u32(RNG)?;
            m.set_u32(at, st.rng.state())
        })?;
        Ok(())
    }

    /// What the guest wrote back into the stores.
    fn back(&self, st: &mut Stores<'_>, reread: Reread) -> Result<(), EntryError> {
        self.cx.read(|m| -> Result<(), MemFault> {
            if let Some(s) = import_players(m)? {
                *st.players = s;
            }
            if reread == Reread::All {
                if let Some(t) = import_objects(m)? {
                    *st.objects = t;
                }
            }
            *st.rng = Rng::new(seed(m)?);
            Ok(())
        })?;
        Ok(())
    }

    /// One seam: scatter, call, read back. The answer is `eax`.
    async fn seam(
        &mut self,
        st: &mut Stores<'_>,
        call: GuestCall,
        reread: Reread,
    ) -> Result<u32, EntryError> {
        self.out(st)?;
        let r = self.cx.call(call).await?;
        self.back(st, reread)?;
        Ok(r.eax)
    }

    /// A seam that takes the entry copy by pointer and may change it.
    async fn seam_entry(
        &mut self,
        st: &mut Stores<'_>,
        entry: &mut Entry,
        call: impl FnOnce(&Guest<'_>, u32) -> GuestCall,
        reread: Reread,
    ) -> Result<(), EntryError> {
        let at = self.scratch.wrapping_add(ENTRY_AT);
        self.cx.write(|m| write_entry(m, at, entry))?;
        let c = call(self, at);
        self.seam(st, c, reread).await?;
        *entry = self.cx.read(|m| read_entry(m, at))?;
        Ok(())
    }

    /// The body address of the object `raw` names, by its slot.
    fn body_addr(st: &Stores<'_>, raw: u32) -> u32 {
        st.object(raw).map_or(0, |o| o.body_addr)
    }
}

impl BeforeSeams for Guest<'_> {
    type Error = EntryError;

    async fn prologue(&mut self, st: &mut Stores<'_>) -> Result<(), EntryError> {
        let c = self.call(PROLOGUE).ecx(self.record);
        self.seam(st, c, Reread::All).await?;
        Ok(())
    }

    async fn spawn_ok(&mut self, st: &mut Stores<'_>, player: Handle) -> Result<bool, EntryError> {
        let c = self.call(SPAWN_OK).eax(player.raw());
        Ok(self.seam(st, c, Reread::Players).await? & 0xff != 0)
    }

    async fn respawn_a(&mut self, st: &mut Stores<'_>, player: Handle) -> Result<(), EntryError> {
        let c = self.call(RESPAWN_A).eax(player.raw());
        self.seam(st, c, Reread::All).await?;
        Ok(())
    }

    async fn spawn_at(&mut self, st: &mut Stores<'_>, player: Handle) -> Result<(), EntryError> {
        let c = self.call(SPAWN_AT).args([player.raw()]);
        self.seam(st, c, Reread::All).await?;
        Ok(())
    }

    async fn spawn_done(&mut self, st: &mut Stores<'_>) -> Result<(), EntryError> {
        let c = self.call(SPAWN_DONE);
        self.seam(st, c, Reread::All).await?;
        Ok(())
    }

    async fn coop_walk(&mut self, st: &mut Stores<'_>) -> Result<(), EntryError> {
        let c = self.call(COOP_WALK);
        self.seam(st, c, Reread::All).await?;
        Ok(())
    }

    async fn display_test(&mut self, st: &mut Stores<'_>) -> Result<bool, EntryError> {
        let c = self.call(DISPLAY_TEST);
        Ok(self.seam(st, c, Reread::Players).await? & 0xff != 0)
    }

    async fn hud_flags(&mut self, _st: &mut Stores<'_>) -> Result<(), EntryError> {
        self.cx.write(|m| -> Result<(), MemFault> {
            m.set_u8(HUD_FLAGS + 3, 0)?;
            m.set_u8(HUD_FLAGS, 0)?;
            m.set_u8(HUD_FLAGS + 2, 1)
        })?;
        Ok(())
    }

    async fn no_body(&mut self, st: &mut Stores<'_>, unit: u32) -> Result<(), EntryError> {
        let c = self.call(NO_BODY).edi(unit);
        self.seam(st, c, Reread::All).await?;
        Ok(())
    }

    async fn user_entry(
        &mut self,
        st: &mut Stores<'_>,
        player: Handle,
        entry: &mut Entry,
    ) -> Result<(), EntryError> {
        let h = player.raw();
        self.seam_entry(
            st,
            entry,
            move |g, e| g.call(USER_ENTRY).eax(h).args([e]),
            Reread::Players,
        )
        .await
    }

    async fn reply_c(
        &mut self,
        st: &mut Stores<'_>,
        player: Handle,
        unit: u32,
        entry: &mut Entry,
    ) -> Result<(), EntryError> {
        let h = player.raw();
        self.seam_entry(
            st,
            entry,
            move |g, e| g.call(REPLY_C).args([h, unit, e]),
            Reread::All,
        )
        .await
    }

    async fn reply_d(
        &mut self,
        st: &mut Stores<'_>,
        player: Handle,
        unit: u32,
        entry: &mut Entry,
    ) -> Result<(), EntryError> {
        let h = player.raw();
        self.seam_entry(
            st,
            entry,
            move |g, e| g.call(REPLY_D).eax(h).args([unit, e]),
            Reread::All,
        )
        .await
    }

    async fn may_mark(&mut self, st: &mut Stores<'_>, player: Handle) -> Result<bool, EntryError> {
        let c = self.call(MAY_MARK).eax(player.raw());
        Ok(self.seam(st, c, Reread::Players).await? & 0xff != 0)
    }

    async fn mark(&mut self, st: &mut Stores<'_>, player: Handle) -> Result<(), EntryError> {
        let c = self.call(MARK).eax(player.raw());
        self.seam(st, c, Reread::Players).await?;
        Ok(())
    }

    async fn client_mark(
        &mut self,
        st: &mut Stores<'_>,
        player: Handle,
        found: u32,
    ) -> Result<(), EntryError> {
        let c = self.call(CLIENT_MARK).eax(player.raw()).ecx(found);
        self.seam(st, c, Reread::Players).await?;
        Ok(())
    }

    async fn local_mark(&mut self, st: &mut Stores<'_>, found: u32) -> Result<(), EntryError> {
        let c = self.call(LOCAL_MARK).eax(found);
        self.seam(st, c, Reread::Players).await?;
        Ok(())
    }
}

impl AfterSeams for Guest<'_> {
    type Error = EntryError;

    async fn controls(
        &mut self,
        st: &mut Stores<'_>,
        unit: u32,
        control: u32,
    ) -> Result<(), EntryError> {
        let c = self
            .call(CONTROLS)
            .ebx(0)
            .edx(unit)
            .xmm0(0)
            .args([control, 0, 0, 0]);
        self.seam(st, c, Reread::All).await?;
        Ok(())
    }

    async fn holds(&mut self, st: &mut Stores<'_>, unit: u32) -> Result<bool, EntryError> {
        let c = self.call(HOLDS).args([unit]);
        Ok(self.seam(st, c, Reread::Players).await? & 0xff != 0)
    }

    async fn flag_unit(&mut self, st: &mut Stores<'_>, unit: u32) -> Result<(), EntryError> {
        let flags = Self::body_addr(st, unit).wrapping_add(0x10a);
        let c = self.call(FLAG_UNIT).eax(unit).ecx(flags);
        self.seam(st, c, Reread::All).await?;
        Ok(())
    }

    async fn death_reply(&mut self, st: &mut Stores<'_>, player: Handle) -> Result<(), EntryError> {
        let handle = player.raw();
        let unit = st.player(player).map_or(NONE, |p| p.u32_at(0x2c));
        let (event, reply) = (
            self.scratch.wrapping_add(EVENT_AT),
            self.scratch.wrapping_add(REPLY_AT),
        );
        self.out(st)?;
        // The event record `a7c50` and `19eb30` take: `0x24` bytes.
        self.cx.write(|m| -> Result<(), MemFault> {
            m.set_u32(event, 0)?;
            m.set_u32(event.wrapping_add(4), 0x2e)?;
            for off in [8, 0xc, 0x10, 0x18] {
                m.set_u32(event.wrapping_add(off), NONE)?;
            }
            m.set_u32(event.wrapping_add(0x14), handle)?;
            m.set_u32(event.wrapping_add(0x1c), 0)?;
            m.set_u16(event.wrapping_add(0x20), 0xffff)
        })?;
        self.cx.call(self.call(EVENT_SEND).edx(event)).await?;
        self.cx.call(self.call(EVENT_QUEUE).edi(event)).await?;
        let arg = self.cx.read(|m| -> Result<u32, MemFault> {
            let s = m.u32(SESSION)?;
            m.u32(m.u32(s.wrapping_add(0x144))?.wrapping_add(0x28))
        })?;
        self.cx
            .write(|m| m.set_u16(reply.wrapping_add(0x7c), 0xffff))?;
        self.cx
            .call(self.call(REPLY_BUILD).edx(reply).args([arg]))
            .await?;
        self.cx.write(|m| -> Result<(), MemFault> {
            m.set_u8(reply.wrapping_add(0x84), 0x29)?;
            let word = m.u32(reply.wrapping_add(4))?;
            m.set_u32(reply.wrapping_add(4), word | 4)
        })?;
        self.cx
            .call(self.call(REPLY_UNIT).args([unit, reply.wrapping_add(8)]))
            .await?;
        self.cx
            .call(
                self.call(REPLY_SEND)
                    .args([reply, unit, NONE, NONE, NONE, 0]),
            )
            .await?;
        self.back(st, Reread::All)
    }

    async fn fade(
        &mut self,
        st: &mut Stores<'_>,
        slot: u32,
        amount: f32,
    ) -> Result<(), EntryError> {
        let c = self.call(FADE).ecx(slot).args([amount.to_bits()]);
        self.seam(st, c, Reread::Players).await?;
        Ok(())
    }

    async fn fade_clear(&mut self, st: &mut Stores<'_>, player: Handle) -> Result<(), EntryError> {
        let c = self.call(FADE_CLEAR).eax(player.raw());
        self.seam(st, c, Reread::Players).await?;
        Ok(())
    }

    async fn entity_flags(
        &mut self,
        st: &mut Stores<'_>,
        index: u32,
        flags: u32,
    ) -> Result<(), EntryError> {
        // `a7840` inlined: the player's entity, when the engine table has one.
        let entity = self.cx.read(|m| -> Result<Option<u32>, MemFault> {
            let game = m.u32(GAME)?;
            let engine = m.u32(game.wrapping_add(0xc14))?;
            if m.u32(ENGINE_TABLE.wrapping_add(engine.wrapping_mul(4)))? == 0 {
                return Ok(None);
            }
            let s = m.u32(
                game.wrapping_add((index as i16 as i32 as u32).wrapping_mul(4))
                    .wrapping_add(0x2c),
            )?;
            Ok((s != NONE).then_some(s))
        })?;
        if let Some(entity) = entity {
            let c = self.call(ENTITY_FLAGS).args([entity, flags]);
            self.seam(st, c, Reread::Players).await?;
        }
        Ok(())
    }

    async fn clear_slot_record(
        &mut self,
        _st: &mut Stores<'_>,
        slot: u32,
    ) -> Result<(), EntryError> {
        self.cx.write(|m| -> Result<(), MemFault> {
            let record = m.u32(SLOT_RECORDS)?.wrapping_add(slot.wrapping_mul(0x88));
            m.set_u32(record.wrapping_add(0x80), 0)?;
            m.set_u32(record.wrapping_add(0x84), 0)
        })?;
        Ok(())
    }

    async fn timers(&mut self, st: &mut Stores<'_>, player: Handle) -> Result<(), EntryError> {
        let c = self.call(TIMERS).eax(player.raw());
        self.seam(st, c, Reread::All).await?;
        Ok(())
    }

    async fn inside(
        &mut self,
        st: &mut Stores<'_>,
        id: u32,
        unit: u32,
    ) -> Result<bool, EntryError> {
        let body = Self::body_addr(st, unit).wrapping_add(0x30);
        let c = self.call(INSIDE).eax(id).edi(body);
        Ok(self.seam(st, c, Reread::Players).await? & 0xff != 0)
    }

    async fn switch(&mut self, st: &mut Stores<'_>, word: u16) -> Result<(), EntryError> {
        // `eax` keeps the globals pointer's high half, as the guest leaves it.
        let g = st.players.globals.addr;
        let c = self.call(SWITCH).eax((g & 0xffff_0000) | u32::from(word));
        self.seam(st, c, Reread::All).await?;
        Ok(())
    }

    async fn step(&mut self, st: &mut Stores<'_>, player: Handle) -> Result<(), EntryError> {
        let c = self.call(STEP).args([player.raw()]);
        self.seam(st, c, Reread::All).await?;
        Ok(())
    }

    async fn slot_step(&mut self, st: &mut Stores<'_>, player: Handle) -> Result<(), EntryError> {
        let c = self.call(SLOT_STEP).eax(player.raw());
        self.seam(st, c, Reread::All).await?;
        Ok(())
    }
}
