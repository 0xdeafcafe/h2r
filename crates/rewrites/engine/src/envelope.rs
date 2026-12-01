//! The update record's envelope, the driver's first and last steps
//! (docs/rewrites/sim-world/sim-world-design.md, P3a to P3d). `h2 disasm` of the three
//! retail functions it replaces: the build `0x682e0` (with the gather
//! `0x69260`), the apply `0x683a0` and the close `0x684e0`.
//!
//! The open, before row 1:
//!
//! | Step | Retail | Here |
//! |---|---|---|
//! | 1 | `682e0`: the record's `0x4048` bytes cleared | the driver fills the stack block |
//! | 2 | `69260`, the gather: engine type 3 (a recorded update) takes the queued record `6ac30`; otherwise the update number, the game tick and the random seed word go into the record, then `68350` (the player-set change), `83610` (the events), [`run_gate`] `68250` (whether the tick runs, into `R+4`) and, when it does, `69110` (the local controls); a mode other than 3 or 5 with `[net+0x2e]` set asks for a save (`R+0x403c`, and the flag clears) | [`gather`]; three callees are guest calls |
//! | 3 | `682e0`'s end: modes 3 and 5 with `[net+0x2c]` clear compare the record's update, tick and seed with the engine's, and a difference sets `[net+0x2c]` | [`mismatch`] |
//! | 4 | the edit point `0x683a0`: the film and co-op hooks read and write the update as a `TickInput` (`tick_input::{import_full, export}`) | [`EDIT`], the hooks' point; its body is a return (`sim_bridge::tick`) |
//! | 5 | the apply `0x683a0` | `sim_players::apply_input` over [`sim_world::TickInput`]'s [`sim_world::ApplyInput`], whose seams are [`Seams`] |
//!
//! The close, after the last row (`0x684e0`): engine type 2 walks the peers of
//! kind 2 (`69880`, [`PeerWalk`]) and sends the record to each (`860b0`, a
//! guest call), type 4 forwards the record's entries (`69a00`) and controls
//! (`69b50`) to the clients (`record_close::{close_entries, close_controls}`),
//! types 3 and 5 and any other do neither; every type then sets `[net+0x28]`
//! to the record's update number plus one ([`close`]).
//!
//! The frame's own run of the record (`0x681e0`, after sound) calls the same
//! build, apply and close with no phases between: it is a Rust entry
//! (`sim_bridge::tick::run_record_idle`, point `RECORD_UPDATE_IDLE`) that runs
//! this open and close over a record on its own stack, so no guest caller
//! reaches the pruned `0x682e0` or `0x684e0`.
//!
//! The record stays guest bytes on the stack: the hooks edit it, the callees
//! of the apply and of the gather take pointers into it, and the phases read
//! its run flag. [`TickInput`](sim_world::TickInput) is what the driver reads
//! of it; the record leaves guest memory when the last of those callees is
//! Rust.

use guest_layout::entry::{EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_objects::store::{ObjectStore, lock_objects};
use sim_players::apply::{self, ApplySeams, PRE_SAVE};
use sim_players::{PlayersState, leaving, membership};
use sim_world::{Access, CONTROL_BYTES, EVENT_BYTES, StoreId as S, StoreSet, Tick};

use crate::game_seam::event_walk::{self, World};
use crate::game_seam::leaves;
use crate::record_callees;
use crate::record_close::{self, PeerWalk};
use crate::players_seam::tick_input::{self, CHANGE, EVENT_COUNT, EVENT_FIRST};
use crate::sim_tick::{Callee, Callouts, RECORD_BEFORE, RECORD_SIZE, RowFuture, WorldRow};

/// `[0x4cf77c]`: the network block. `+8` its mode (the engine type), `+0x28`
/// the update counter, `+0x2c` the mismatch flag, `+0x2e` the save request.
pub const NETWORK: u32 = 0x004c_f77c;
/// `[0x4cf780]`: the session's block, which the change and event gathers read.
pub const SESSION: u32 = 0x004c_f780;
/// `[0x510c54]`: the game-time record (`+8` the tick).
pub const TIME: u32 = 0x0051_0c54;
/// `[0x4e7408]`: a pointer to the random seed word.
pub const SEED: u32 = 0x004e_7408;
/// `[0x4cf771]`: the byte a failed apply sets.
pub const FAILED: u32 = 0x004c_f771;
/// The pre-save list (four entries) and the save callback after it.
pub const PRE_SAVE_TABLE: u32 = 0x0046_e320;
pub const SAVE_CALLBACK_AT: u32 = 0x0046_e330;

const MODE: u32 = 8;
const UPDATE: u32 = 0x28;
const MISMATCH: u32 = 0x2c;
const SAVE_ASKED: u32 = 0x2e;
const RUN: u32 = 4;
/// `R+0x4040`: the tick the update was built for (the engine's own).
pub const TICK_AT: u32 = 0x4040;
const SEED_AT: u32 = 0x4044;
const SAVE: u32 = 0x403c;
const CHANGE_DATA: u32 = CHANGE + 8;
const SET: u32 = 0x5cc;
const CONTROLS: u32 = 0x610;
const MASK: u32 = 8;
const ENTRIES_AT: u32 = 0xc;
/// `69880` sends to the peers of kind 2: the mask `1 << 2`.
const SYNC_PEERS: u32 = 4;

const NONE: StoreSet = StoreSet::EMPTY;
/// The user control table and the first-person block, which the players store holds.
const PLAYERS: StoreSet = StoreSet::of(&[S::Players]);
/// What the apply's callees may read and write: the players, the objects
/// and the game (the join and leave events change all three).
const APPLY_READS: StoreSet = StoreSet::of(&[S::Players, S::Objects]);
const APPLY_WRITES: StoreSet = StoreSet::of(&[S::Players, S::Objects, S::Game]);
/// The save table: it reads the game and the Havok state it saves around.
const SAVE_READS: StoreSet = StoreSet::of(&[S::Physics, S::Game]);
const SAVE_WRITES: StoreSet = StoreSet::of(&[S::Game]);

const fn callee(entry: u32, name: &'static str, reads: StoreSet, writes: StoreSet) -> Callee {
    Callee { entry, name, reads, writes }
}

/// `6ac30` (`eax` the record, `ebx` the network block): the recorded update
/// replaces the record.
pub const GATHER_QUEUED: Callee = callee(0x0006_ac30, "record_gather_queued", NONE, NONE);
/// `83610(session, R+0xe38, R+0xe3c)`: the events.
pub const GATHER_EVENTS: Callee = callee(0x0008_3610, "record_gather_events", NONE, NONE);
/// `69110(network, record)`: the local controls.
pub const GATHER_LOCAL: Callee = callee(0x0006_9110, "record_gather_local", NONE, NONE);
/// The edit point, `0x683a0(record)`: film and co-op hooks wrap its body.
pub const EDIT: Callee = callee(RECORD_BEFORE, "record_edit", NONE, NONE);
/// `14c630(mask, R+0xdd8)`: the player-set change is
/// `sim_players::membership::set_change` over the players store; these are
/// the callees it calls on the guest: the user control bind `1872d0`
/// (`eax` user, `ecx` unit), the first-person block refresh `1682bf`
/// (`eax` unit; user and mode on the stack). The player removal `152df0` is
/// `sim_players::leaving::leave`, not a callee.
pub const SET_BIND: Callee = callee(0x0018_72d0, "set_change_bind", PLAYERS, PLAYERS);
pub const SET_REFRESH: Callee = callee(0x0016_82bf, "set_change_refresh", PLAYERS, PLAYERS);
/// `[0x4e6948]`: the game engine's block, whose `+8` is its mode.
const GAME_ENGINE: u32 = 0x004e_6948;
/// `[0x510c54]`: the game time block, whose `+8` is the tick.
const GAME_TIME: u32 = 0x0051_0c54;
/// `[0x4e9ae8]`: the game engine's globals, whose `+0xc14` indexes the
/// engines table at `0x55e4d0` and whose `+0x2c` holds each player's entity.
const GAME_ENGINE_GLOBALS: u32 = 0x004e_9ae8;
const ENGINES: u32 = 0x0055_e4d0;
/// Juggernaut's globals pointer (`[0x510c9c]`: roles word, teams word) and
/// its engine's slot `+0x1c`.
const JUGGERNAUT_GLOBALS: u32 = 0x0051_0c9c;
const JUGGERNAUT_LEAVE: u32 = 0x0019_21f0;
/// Slot `+0x1c` of every other engine (CTF, Assault, Slayer, Oddball, King
/// of the Hill, Territories, and the host-owned Slayer): `ret 4`.
const NO_LEAVE: u32 = 0x0007_2c70;
/// The event applies by kind: `84f30(eax)`, `84fb0(event)`, `850c0(eax)`,
/// `85140(event)`, `854c0(event)`.
pub const EVENT: [Callee; 5] = [
    callee(0x0008_4f30, "record_event_0", APPLY_READS, APPLY_WRITES),
    callee(0x0008_4fb0, "record_event_1", APPLY_READS, APPLY_WRITES),
    callee(0x0008_50c0, "record_event_2", APPLY_READS, APPLY_WRITES),
    callee(0x0008_5140, "record_event_3", APPLY_READS, APPLY_WRITES),
    callee(0x0008_54c0, "record_event_4", APPLY_READS, APPLY_WRITES),
];
/// The pre-save list's entries (`[0x46e320 + 4i]`), each called with 0.
pub const PRE_SAVE_ENTRIES: [Callee; PRE_SAVE] = [
    callee(0x001c_3540, "record_pre_save_0", SAVE_READS, SAVE_WRITES),
    callee(0x0006_8090, "record_pre_save_1", SAVE_READS, SAVE_WRITES),
    callee(0x0016_eff0, "record_pre_save_2", SAVE_READS, SAVE_WRITES),
    callee(0x001e_6af0, "record_pre_save_3", SAVE_READS, SAVE_WRITES),
];
/// `[0x46e330]`, the save callback, called with 0.
pub const SAVE_CALLBACK: Callee = callee(0x001c_3590, "record_save_callback", SAVE_READS, SAVE_WRITES);
/// The close's callee: `860b0` with `ebx` a peer view and `ecx` the record,
/// the send of the update to one peer of kind 2 (the peer walk `69880` is
/// [`PeerWalk`]; the network send stack below `860b0` is guest code).
/// `69a00` and `69b50`, the forwarding of the entries and the controls to
/// the clients, are `record_close::{close_entries, close_controls}`.
pub const CLOSE_SEND: Callee = callee(0x0008_60b0, "record_close_send", NONE, NONE);

/// The open's callees.
pub const OPEN_CALLEES: &[Callee] = &[
    GATHER_QUEUED,
    GATHER_EVENTS,
    GATHER_LOCAL,
    EDIT,
    SET_BIND,
    SET_REFRESH,
    EVENT[0],
    EVENT[1],
    EVENT[2],
    EVENT[3],
    EVENT[4],
    PRE_SAVE_ENTRIES[0],
    PRE_SAVE_ENTRIES[3],
    SAVE_CALLBACK,
];
/// The close's callees.
pub const CLOSE_CALLEES: &[Callee] = &[CLOSE_SEND];

/// The open as the envelope's `World` row body.
pub const OPEN: WorldRow = WorldRow { body: open, callees: OPEN_CALLEES };
/// The close as the envelope's `World` row body.
pub const CLOSE: WorldRow = WorldRow { body: close, callees: CLOSE_CALLEES };

/// Every guest function the envelope calls, the edit point excepted: it is
/// an implementation (`sim_bridge::tick`), not a lifted body.
pub const GUEST_CALLS: &[u32] = &[
    GATHER_QUEUED.entry,
    GATHER_EVENTS.entry,
    GATHER_LOCAL.entry,
    SET_BIND.entry,
    SET_REFRESH.entry,
    EVENT[0].entry,
    EVENT[1].entry,
    EVENT[2].entry,
    EVENT[3].entry,
    EVENT[4].entry,
    PRE_SAVE_ENTRIES[0].entry,
    PRE_SAVE_ENTRIES[3].entry,
    SAVE_CALLBACK.entry,
    CLOSE_SEND.entry,
];

fn open<'a>(a: &'a mut Access<'_>, _: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        let record = c.record();
        // The build.
        c.frame(|m| m.fill(record, RECORD_SIZE, 0))?;
        gather(a, c, record).await?;
        c.frame(|m| mismatch(m, record))?;
        // The edit point: the film and co-op hooks wrap it.
        c.call(a, &EDIT, c.guest_call(&EDIT).args([record])).await?;
        // The input the apply reads, then the phases' view of it once the
        // apply has run (an event may change an entry).
        let input = c.read(|m| tick_input::import_full(m, record))?;
        let mut seams = Seams { a: &mut *a, c, record };
        apply::apply_input(&input.apply, &mut seams).await?;
        let input = c.read(|m| tick_input::import(m, record))?;
        a.write(S::Input).input = input;
        Ok(())
    })
}

/// The gather `0x69260` over the cleared record.
async fn gather(a: &mut Access<'_>, c: &Callouts<'_>, record: u32) -> Result<(), EntryError> {
    let network = c.read(|m| m.u32(NETWORK))?;
    let call = |callee: &Callee| c.guest_call(callee).ebx(network);
    if c.read(|m| m.u32(network.wrapping_add(MODE)))? == 3 {
        c.call(a, &GATHER_QUEUED, call(&GATHER_QUEUED).eax(record)).await?;
        return Ok(());
    }
    c.frame(|m| {
        let update = m.u32(network.wrapping_add(UPDATE))?;
        m.set_u32(record, update)?;
        let time = m.u32(TIME)?;
        let tick = m.u32(time.wrapping_add(8))?;
        m.set_u32(record.wrapping_add(TICK_AT), tick)?;
        let seed = m.u32(m.u32(SEED)?)?;
        m.set_u32(record.wrapping_add(SEED_AT), seed)
    })?;
    let session = c.read(|m| m.u32(SESSION))?;
    c.write(|m| record_callees::gather_change(m, record.wrapping_add(CHANGE)))?;
    let events = call(&GATHER_EVENTS).args([session, record.wrapping_add(EVENT_COUNT), record.wrapping_add(EVENT_FIRST)]);
    c.call(a, &GATHER_EVENTS, events).await?;
    let runs = u8::from(c.read(run_gate)?);
    c.frame(|m| m.set_u8(record.wrapping_add(RUN), runs))?;
    if runs == 0 {
        return Ok(());
    }
    c.call(a, &GATHER_LOCAL, call(&GATHER_LOCAL).args([network, record])).await?;
    c.frame(|m| {
        let mode = m.u32(network.wrapping_add(MODE))?;
        if mode != 3 && mode != 5 && m.u8(network.wrapping_add(SAVE_ASKED))? != 0 {
            m.set_u8(record.wrapping_add(SAVE), 1)?;
            m.set_u8(network.wrapping_add(SAVE_ASKED), 0)?;
        }
        Ok(())
    })?;
    Ok(())
}

/// `[0x4cf770]`, `[0x4cf772]`: the two flags the run gate reads.
pub const RUN_ENABLED: u32 = 0x004c_f770;
pub const RUN_HELD: u32 = 0x004c_f772;
/// `[0x4e6948]`: the block whose `+2` word and `+0x1120` byte the run gate reads.
pub const RUN_BLOCK: u32 = 0x004e_6948;

/// The gather's run gate `0x68250` (`h2 disasm`): the tick runs when
/// `[0x4cf770]` is set, `[0x4e6948]` is non-null with its `+0x1120` byte set
/// and its word at `+2` not `0xffff`, `[0x4cf772]` is clear, and the network
/// block's mode (`+0x18`) is 4. Anything else leaves `al` zero. Only `al`
/// is the answer, as the caller reads it.
pub fn run_gate(m: &dyn GuestMemory) -> Result<bool, MemFault> {
    if m.u8(RUN_ENABLED)? == 0 {
        return Ok(false);
    }
    let block = m.u32(RUN_BLOCK)?;
    if block == 0 || m.u8(block.wrapping_add(0x1120))? == 0 || m.u16(block.wrapping_add(2))? == 0xffff {
        return Ok(false);
    }
    if m.u8(RUN_HELD)? != 0 {
        return Ok(false);
    }
    let network = m.u32(NETWORK)?;
    Ok(m.u32(network.wrapping_add(0x18))? == 4)
}

/// The end of the build `0x682e0`: engine types 3 and 5 compare the record's
/// update number, tick and seed word with the engine's and flag a
/// difference at `[net+0x2c]`, once.
pub fn mismatch(m: &mut dyn GuestMemory, record: u32) -> Result<(), MemFault> {
    let network = m.u32(NETWORK)?;
    let mode = m.u32(network.wrapping_add(MODE))?;
    if (mode != 3 && mode != 5) || m.u8(network.wrapping_add(MISMATCH))? != 0 {
        return Ok(());
    }
    let time = m.u32(TIME)?;
    let differs = m.u32(record)? != m.u32(network.wrapping_add(UPDATE))?
        || m.u32(record.wrapping_add(TICK_AT))? != m.u32(time.wrapping_add(8))?
        || m.u32(record.wrapping_add(SEED_AT))? != m.u32(m.u32(SEED)?)?;
    if differs {
        m.set_u8(network.wrapping_add(MISMATCH), 1)?;
    }
    Ok(())
}

/// The apply's seams over the envelope row: the objects through the shared
/// table, the rest as callouts.
struct Seams<'x, 'y, 'z> {
    a: &'x mut Access<'y>,
    c: &'x Callouts<'z>,
    record: u32,
}

impl ApplySeams for Seams<'_, '_, '_> {
    type Error = EntryError;

    fn unit_control(&mut self, handle: u32, packet: &[u8; CONTROL_BYTES]) -> Result<(), EntryError> {
        let world = self.a.write(S::Objects);
        let mut objects = lock_objects(&world.get::<ObjectStore>().0);
        apply::unit_control(&mut objects, handle, packet);
        Ok(())
    }

    fn controls_landed(&mut self) -> Result<(), EntryError> {
        // The controls are in the shared table, dirty. Retail's apply wrote
        // the guest's array; the guest rows after this read it, and an import
        // of the array before the next row seam would replace the controls
        // with the unit bodies the guest holds (a unit that takes no input,
        // or integrates from a stale body).
        let world = self.a.write(S::Objects);
        let objects = &world.get::<ObjectStore>().0;
        Ok(self.c.write(|m| sim_objects::store::scatter_objects_at(m, objects, "envelope controls_landed"))?)
    }

    async fn set_change(&mut self, id: u32) -> Result<(), EntryError> {
        let at = self.record.wrapping_add(CHANGE_DATA);
        let machines = self.c.read(|m| {
            let mut bytes = [0u8; 0x60];
            m.read(at, &mut bytes)?;
            Ok::<_, MemFault>(bytes)
        })?;
        // The store leaves the world for the port and goes back in around
        // each guest call, which the seam scatters and imports.
        let mut players = std::mem::take(self.a.write(S::Players).get_mut::<PlayersState>());
        let mut set = SetSeams { a: &mut *self.a, c: self.c };
        let done = membership::set_change(&mut players, &mut set, id, &machines).await;
        *self.a.write(S::Players).get_mut::<PlayersState>() = players;
        done
    }

    async fn event(&mut self, index: usize, kind: u32) -> Result<bool, EntryError> {
        let callee = EVENT[kind as usize];
        let event = self.record.wrapping_add(EVENT_FIRST + EVENT_BYTES as u32 * index as u32);
        // Kinds 0 and 2 take the event in `eax`, the others on the stack.
        let call = self.c.guest_call(&callee);
        let call = if kind % 2 == 0 { call.eax(event) } else { call.args([event]) };
        Ok(self.c.call(&mut *self.a, &callee, call).await?.eax & 0xff != 0)
    }

    fn mark_failed(&mut self) -> Result<(), EntryError> {
        Ok(self.c.write(|m| m.set_u8(FAILED, 1))?)
    }

    fn engine_type(&mut self) -> Result<u32, EntryError> {
        Ok(self.c.read(|m| m.u32(m.u32(NETWORK)?.wrapping_add(MODE)))?)
    }

    async fn pre_save(&mut self, index: usize) -> Result<(), EntryError> {
        let callee = PRE_SAVE_ENTRIES[index];
        self.expect(PRE_SAVE_TABLE + 4 * index as u32, &callee)?;
        // Entries 1 and 2 are Rust (`record_callees`), each called with 0.
        match index {
            1 => self.c.write(|m| record_callees::pre_save_net(m, 0))?,
            2 => self.c.write(|m| record_callees::pre_save_leaves(m, 0))?,
            _ => {
                self.c.call(&mut *self.a, &callee, self.c.guest_call(&callee).args([0])).await?;
            }
        }
        Ok(())
    }

    async fn save_callback(&mut self) -> Result<(), EntryError> {
        self.expect(SAVE_CALLBACK_AT, &SAVE_CALLBACK)?;
        self.c.call(&mut *self.a, &SAVE_CALLBACK, self.c.guest_call(&SAVE_CALLBACK).args([0])).await?;
        Ok(())
    }
}

/// The player set's callees below the store ([`membership::Seams`]): the
/// guest runs each over the store put back in the world.
struct SetSeams<'x, 'y, 'z> {
    a: &'x mut Access<'y>,
    c: &'x Callouts<'z>,
}

impl SetSeams<'_, '_, '_> {
    /// One guest call with the players store back in the world.
    async fn call(&mut self, players: &mut PlayersState, callee: &Callee, call: GuestCall) -> Result<(), EntryError> {
        std::mem::swap(players, self.a.write(S::Players).get_mut::<PlayersState>());
        let done = self.c.call(&mut *self.a, callee, call).await;
        std::mem::swap(players, self.a.write(S::Players).get_mut::<PlayersState>());
        done.map(|_| ())
    }
}

impl membership::Seams for SetSeams<'_, '_, '_> {
    type Error = EntryError;

    async fn bind(&mut self, players: &mut PlayersState, user: i32, unit: u32) -> Result<(), EntryError> {
        let call = self.c.guest_call(&SET_BIND).eax(user as u32).ecx(unit);
        self.call(players, &SET_BIND, call).await
    }

    async fn refresh(&mut self, players: &mut PlayersState, unit: u32, user: i32, mode: u32) -> Result<(), EntryError> {
        let call = self.c.guest_call(&SET_REFRESH).eax(unit).args([user as u32, mode]);
        self.call(players, &SET_REFRESH, call).await
    }

    fn engine_mode(&mut self) -> Result<u32, EntryError> {
        Ok(self.c.read(|m| m.u32(m.u32(GAME_ENGINE)?.wrapping_add(8)))?)
    }

    async fn remove_player(&mut self, players: &mut PlayersState, player: u32) -> Result<(), EntryError> {
        // `152df0` with `14cad0` and the engine's notice `157de0` below it.
        leaving::leave(players, self, player).await
    }
}

/// The callees below the player's leaving ([`leaving::Seams`]). The objects
/// are the world's store; the entity update, the user view, the peer list
/// and Juggernaut's slot are Rust over guest memory, as are the target walk,
/// the engine hook, the event post's announcements and the unit release
/// `cbf60` (with `10ccc0` and the seat walk `cc810` over the objects store,
/// the tag definitions and the engine's globals). The release's seat-claim
/// notice `1bbdf0`, the quit announcement's HUD text, the event flush, and
/// the engines' slots other than Juggernaut's and the empty `72c70` are not
/// ported: each is a named gap that logs once and is skipped (no lifted
/// fallback).
impl leaving::Seams for SetSeams<'_, '_, '_> {
    fn tick(&mut self) -> Result<u32, EntryError> {
        Ok(self.c.read(|m| m.u32(m.u32(GAME_TIME)?.wrapping_add(8)))?)
    }

    fn engine_type(&mut self) -> Result<u8, EntryError> {
        Ok(self.c.read(|m| m.u8(m.u32(GAME_ENGINE)?.wrapping_add(0xc)))?)
    }

    fn delete_unit(&mut self, unit: u32) -> Result<(), EntryError> {
        let world = self.a.write(S::Objects);
        leaving::mark_unit_deleted(&mut lock_objects(&world.get::<ObjectStore>().0), unit);
        Ok(())
    }

    fn clear_targets(&mut self, player: u32) -> Result<(), EntryError> {
        let world = self.a.write(S::Objects);
        leaving::clear_targets(&mut lock_objects(&world.get::<ObjectStore>().0), player);
        Ok(())
    }

    fn detach_fields(&mut self, unit: u32, player: u32) -> Result<u32, EntryError> {
        let world = self.a.write(S::Objects);
        Ok(leaving::unit_detach_fields(&mut lock_objects(&world.get::<ObjectStore>().0), unit, player))
    }

    fn entity_event(&mut self, entity: u32, flags: u32) -> Result<(), EntryError> {
        Ok(self.c.write(|m| leaves::entity_queue(m, entity, flags))?)
    }

    fn release_unit(&mut self, unit: u32, flag: u32) -> Result<(), EntryError> {
        let world = self.a.write(S::Objects);
        let mut objects = lock_objects(&world.get::<ObjectStore>().0);
        // `cbf60`, with `10ccc0` and the seat walk `cc810`, over the objects
        // store and the guest's tags and engine globals.
        Ok(self.c.write(|m| {
            leaving::release_unit(&mut objects, m, unit, flag, &mut |unit, old| {
                logging::gap!((), "players.leave: the seat-claim notice 0x1bbdf0({unit:#x}, {old:#x}) below the unit release 0xcbf60 is not ported; no lifted fallback; skipped");
                Ok(())
            })
        })?)
    }

    fn user_released(&mut self, user: i32) -> Result<(), EntryError> {
        Ok(self.c.write(|m| leaves::user_view_clear(m, user))?)
    }

    fn peer_cookie(&mut self) -> Result<Option<u32>, EntryError> {
        Ok(self.c.read(|m| {
            if m.u8(0x004c_f770)? != 0 && m.u8(0x004c_f77b)? == 0 {
                Ok::<_, MemFault>(Some(m.u32(0x004c_f77c)?))
            } else {
                Ok(None)
            }
        })?)
    }

    fn forget_peer(&mut self, player: u32, cookie: u32) -> Result<(), EntryError> {
        Ok(self.c.write(|m| leaves::forget_peer(m, player, cookie))?)
    }

    fn engine_loaded(&mut self) -> Result<bool, EntryError> {
        Ok(self.c.read(|m| {
            let e = m.u32(GAME_ENGINE_GLOBALS)?;
            let index = m.u32(e.wrapping_add(0xc14))?;
            Ok::<_, MemFault>(m.u32(ENGINES.wrapping_add(index.wrapping_mul(4)))? != 0)
        })?)
    }

    fn engine_net_flag(&mut self) -> Result<bool, EntryError> {
        Ok(self.c.read(|m| Ok::<_, MemFault>(m.u8(m.u32(GAME_ENGINE)?.wrapping_add(0x184))? & 1 != 0))?)
    }

    fn notice_hook(&mut self, players: &PlayersState) -> Result<(), EntryError> {
        let teams: Vec<(i8, bool)> =
            players.players.iter().map(|(_, p)| (p.team(), p.flags() & sim_players::LEAVING != 0)).collect();
        Ok(self.c.write(|m| leaves::engine_hook(m, &teams))?)
    }

    fn engine_slot_leave(&mut self, players: &PlayersState, player: u32) -> Result<(), EntryError> {
        let slot = self.c.read(|m| {
            let globals = m.u32(GAME_ENGINE_GLOBALS)?;
            let index = m.u32(globals.wrapping_add(0xc14))?;
            let engine = m.u32(ENGINES.wrapping_add(index.wrapping_mul(4)))?;
            m.u32(m.u32(engine)?.wrapping_add(0x1c))
        })?;
        // Every other engine's slot is `ret 4` (`72c70`): nothing to do.
        if slot == NO_LEAVE {
            return Ok(());
        }
        if slot != JUGGERNAUT_LEAVE {
            logging::gap!((), "players.leave: the engine's slot +0x1c {slot:#x} (neither Juggernaut's {JUGGERNAUT_LEAVE:#x} nor the empty {NO_LEAVE:#x}) for player {player:#x} is a guest virtual; no lifted fallback; skipped");
            return Ok(());
        }
        // `1921f0`: nothing on a distributed client (engine type 4).
        if leaving::Seams::engine_type(self)? == 4 {
            return Ok(());
        }
        let (block, roles, entity, loaded) = self.c.read(|m| {
            let block = m.u32(JUGGERNAUT_GLOBALS)?;
            let globals = m.u32(GAME_ENGINE_GLOBALS)?;
            let index = m.u32(globals.wrapping_add(0xc14))?;
            let loaded = m.u32(ENGINES.wrapping_add(index.wrapping_mul(4)))? != 0;
            Ok::<_, MemFault>((block, m.u16(block)?, m.u32(globals.wrapping_add(0x24))?, loaded))
        })?;
        let (roles, teams) = leaving::juggernaut_leave(players, roles, player);
        self.c.write(|m| {
            m.set_u16(block, roles)?;
            if loaded && entity != u32::MAX {
                leaves::entity_queue(m, entity, 0x20)?;
            }
            m.set_u16(block.wrapping_add(2), teams)
        })?;
        Ok(())
    }

    fn post_event(&mut self, players: &PlayersState, kind: u32, player: u32, team: i32) -> Result<(), EntryError> {
        // `19eb30` over the event `157de0` builds: the announcements it makes
        // are decided in Rust; each that draws (`19e890` past its early exits:
        // the HUD text and the announcer) is a named gap.
        let event = event_walk::quit_event(kind, player, team);
        let drawn = self.c.read(|m| {
            let world = event_walk::PlayersWorld { m, players };
            let mut drawn = Vec::new();
            for a in event_walk::plan(&world, &event)? {
                let Some(seat) = world.seat(a.player)? else { continue };
                if event_walk::draws(&world, &event, &seat)? {
                    drawn.push(a.player);
                }
            }
            Ok::<_, MemFault>(drawn)
        })?;
        for target in drawn {
            logging::gap!((), "players.leave: the quit announcement 19e890 (kind {kind}, player {player:#x}) for player {target:#x} (HUD text and announcer) is not ported; no lifted fallback; skipped");
        }
        Ok(())
    }

    fn flush_events(&mut self) -> Result<(), EntryError> {
        logging::gap!((), "players.leave: the event flush 0x196470 is not ported; no lifted fallback; skipped");
        Ok(())
    }

    fn entity_of(&mut self, index: i32) -> Result<u32, EntryError> {
        Ok(self.c.read(|m| {
            let e = m.u32(GAME_ENGINE_GLOBALS)?;
            m.u32(e.wrapping_add((index as u32).wrapping_mul(4)).wrapping_add(0x2c))
        })?)
    }
}

impl Seams<'_, '_, '_> {
    /// The save table holds the function the driver calls at `at`: a named
    /// gap if a build changes the table.
    fn expect(&self, at: u32, callee: &Callee) -> Result<(), EntryError> {
        let held = self.c.read(|m| m.u32(at))?;
        assert_eq!(held, callee.entry, "the save table at {at:#x} holds {held:#x}; the driver calls {} ({:#x})", callee.name, callee.entry);
        Ok(())
    }
}

/// The close `0x684e0`.
fn close<'a>(a: &'a mut Access<'_>, _: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        let record = c.record();
        let network = c.read(|m| m.u32(NETWORK))?;
        match c.read(|m| m.u32(network.wrapping_add(MODE)))? {
            2 => {
                // `69880`: the walk is Rust, the send a guest call a peer.
                let mut walk = PeerWalk::new(SYNC_PEERS);
                while let Some(view) = c.read(|m| walk.next(m, network))? {
                    c.call(a, &CLOSE_SEND, c.guest_call(&CLOSE_SEND).ebx(view).ecx(record)).await?;
                }
            }
            4 => {
                let mask = c.read(|m| m.u32(record.wrapping_add(MASK)))?;
                c.write(|m| record_close::close_entries(m, network, record.wrapping_add(ENTRIES_AT), mask))?;
                let set = c.read(|m| m.u32(record.wrapping_add(SET)))?;
                c.write(|m| record_close::close_controls(m, network, record.wrapping_add(CONTROLS), set))?;
            }
            _ => {}
        }
        c.write(|m| {
            let network = m.u32(NETWORK)?;
            let update = m.u32(record)?;
            m.set_u32(network.wrapping_add(UPDATE), update.wrapping_add(1))
        })?;
        Ok(())
    })
}

/// The globals the open and the close read, for a test that runs the driver
/// over a fake guest: a network block of engine type 1 (no peers, no mismatch
/// check, no save), the seed word and a mapped page for `[0x4cf771]` and
/// `[0x4cf780]`. The game-time record (`GAME_TIME`) is the test's own.
pub fn test_globals(g: &mut guest_layout::testing::FakeGuest) {
    g.map(NETWORK & !0xfff, 0x1000).map(SEED & !0xfff, 0x1000).map(TEST_NETWORK, 0x1000);
    g.put_u32(NETWORK, TEST_NETWORK).put_u32(SEED, TEST_NETWORK + 0x800).put_u32(TEST_NETWORK + MODE, 1);
    // The session block: no player-set change waiting.
    g.map(TEST_SESSION, 0x1000).put_u32(SESSION, TEST_SESSION);
}

/// Where [`test_globals`] puts the session block `[0x4cf780]`.
pub const TEST_SESSION: u32 = 0x0059_5000;

/// Makes the run gate `0x68250` say `runs` over [`test_globals`]' guest: the
/// gate's flags, block and the network block's `+0x18` word.
pub fn test_run(g: &mut guest_layout::testing::FakeGuest, runs: bool) {
    const BLOCK: u32 = 0x0059_2000;
    g.map(RUN_BLOCK & !0xfff, 0x1000).map(BLOCK, 0x2000);
    g.put_u8(RUN_ENABLED, u8::from(runs)).put_u8(RUN_HELD, 0).put_u32(RUN_BLOCK, BLOCK);
    g.put_u8(BLOCK + 0x1120, 1).put_u16(BLOCK + 2, 0).put_u32(TEST_NETWORK + 0x18, 4);
}

/// Where [`test_globals`] puts the network block.
pub const TEST_NETWORK: u32 = 0x0059_0000;

#[cfg(test)]
mod tests {
    use guest_layout::testing::FakeGuest;

    use super::*;

    const R: u32 = 0x0065_0000;
    const NET: u32 = 0x0066_0000;
    const CLOCK: u32 = 0x0066_1000;
    const WORD: u32 = 0x0066_1100;
    const GLOBALS: u32 = 0x0067_0000;

    /// An engine of `mode` whose counter is 7, the tick 100 and the seed 55,
    /// and a record that says the same.
    fn guest(mode: u32) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(R, 0x5000).map(NET, 0x2000).map(GLOBALS, 0x1000);
        g.put_u32(NETWORK, NET).put_u32(TIME, CLOCK).put_u32(SEED, WORD);
        g.put_u32(NET + MODE, mode).put_u32(NET + UPDATE, 7).put_u32(CLOCK + 8, 100).put_u32(WORD, 55);
        g.put_u32(R, 7).put_u32(R + TICK_AT, 100).put_u32(R + SEED_AT, 55);
        g
    }

    #[test]
    fn a_record_that_agrees_does_not_flag() {
        for mode in [3, 5] {
            let mut g = guest(mode);
            mismatch(&mut g, R).unwrap();
            assert_eq!(g.u8(NET + MISMATCH), Ok(0));
        }
    }

    #[test]
    fn each_difference_flags_once() {
        for field in [0, TICK_AT, SEED_AT] {
            let mut g = guest(5);
            g.put_u32(R + field, 9999);
            mismatch(&mut g, R).unwrap();
            assert_eq!(g.u8(NET + MISMATCH), Ok(1), "field {field:#x}");
        }
    }

    #[test]
    fn the_other_modes_and_a_flag_already_set_are_left_alone() {
        let mut g = guest(2);
        g.put_u32(R, 1);
        mismatch(&mut g, R).unwrap();
        assert_eq!(g.u8(NET + MISMATCH), Ok(0));
        let mut g = guest(3);
        g.put_u32(R, 1).put_u8(NET + MISMATCH, 1);
        mismatch(&mut g, R).unwrap();
        assert_eq!(g.u8(NET + MISMATCH), Ok(1));
    }

    /// The run gate takes the first failing test, in the lifted order.
    #[test]
    fn the_run_gate_needs_every_condition() {
        const BLOCK: u32 = 0x0066_2000;
        let open = || {
            let mut g = guest(4);
            g.map(RUN_ENABLED & !0xfff, 0x1000).map(RUN_BLOCK & !0xfff, 0x1000).map(BLOCK, 0x2000);
            g.put_u32(NETWORK, NET).put_u32(NET + 0x18, 4).put_u8(RUN_ENABLED, 1).put_u8(RUN_HELD, 0);
            g.put_u32(RUN_BLOCK, BLOCK).put_u8(BLOCK + 0x1120, 1).put_u16(BLOCK + 2, 0);
            g
        };
        assert_eq!(run_gate(&open()), Ok(true));
        let mut g = open();
        g.put_u8(RUN_ENABLED, 0);
        assert_eq!(run_gate(&g), Ok(false));
        let mut g = open();
        g.put_u32(RUN_BLOCK, 0);
        assert_eq!(run_gate(&g), Ok(false));
        let mut g = open();
        g.put_u8(BLOCK + 0x1120, 0);
        assert_eq!(run_gate(&g), Ok(false));
        let mut g = open();
        g.put_u16(BLOCK + 2, 0xffff);
        assert_eq!(run_gate(&g), Ok(false));
        let mut g = open();
        g.put_u16(BLOCK + 2, 0xfffe);
        assert_eq!(run_gate(&g), Ok(true), "only a word of 0xffff stops it");
        let mut g = open();
        g.put_u8(RUN_HELD, 1);
        assert_eq!(run_gate(&g), Ok(false));
        let mut g = open();
        g.put_u32(NET + 0x18, 3);
        assert_eq!(run_gate(&g), Ok(false));
    }

    /// The edit point is the apply's own entry, so the hooks keep their point.
    #[test]
    fn the_edit_point_is_the_retail_apply() {
        assert_eq!(EDIT.entry, 0x0006_83a0);
    }

    /// Every guest function is called by one callee, and the callees of the
    /// open and the close are distinct.
    #[test]
    fn the_callees_are_distinct() {
        let mut entries: Vec<u32> = OPEN_CALLEES.iter().chain(CLOSE_CALLEES).map(|c| c.entry).collect();
        let n = entries.len();
        entries.sort_unstable();
        entries.dedup();
        assert_eq!(entries.len(), n);
        assert_eq!(GUEST_CALLS.len(), n - 1, "the edit point is implemented, not lifted");
        assert!(!GUEST_CALLS.contains(&EDIT.entry));
    }
}
