//! The game store's guest seam: retail's layout for the records the `World`
//! rows 6, 7, 17, 19, 20, 21, 22 and 23 step (docs/engine/sim-world/sim-world.md, "The
//! game store"; docs/engine/sim-world/sim-world-design.md, "Guest memory and the
//! seams"). The rows are `sim_game::rows` and `sim_game::rounds`, pure over
//! the store; this module moves bytes:
//!
//! - [`import`] reads the records and the rows' [`Env`] from the guest into
//!   a store. The bridge calls it at a tick's first seam and after a guest
//!   or `Port` row whose `writes` hold the game store.
//! - [`scatter`] writes the records a row changed ([`Dirty`]) back, for the
//!   guest readers that remain. The bridge calls it before every `Port` or
//!   `Guest` row.
//! - [`rows`], [`rounds`] and [`policy`] are the rows' bodies as the driver's
//!   `World` rows, with the guest calls they make as declared callees. A
//!   callout's seam is the bridge's, so the records go out before the call
//!   as they go out before any row, and the callee's writes come back.
//! - [`run_row`] is one row with its seam, the way the differential tests
//!   run it without the bridge.
//!
//! [`Env`]: sim_game::rows::Env
//! [`Dirty`]: sim_game::rows::Dirty

use std::sync::Mutex;

use guest_layout::entry::{Cx, EntryError};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_game::GameState;
use sim_world::{StoreId, StoreSet, Tick, World};

use crate::sim_tick::{Ledger, Rows, Run, SYSTEMS, Seam, System, WorldLend};

pub mod check;
pub mod clock;
pub mod engine;
pub mod event_walk;
pub mod fade;
pub mod leaves;
pub mod policy;
pub mod queries;
pub mod results;
pub mod rounds;
pub mod rows;
pub mod save;
pub mod timers;

/// The guest functions the rows call that are not another module's list
/// ([`rounds::GUEST_CALLS`], [`policy::GUEST_CALLS`]): the AI's notice and
/// the results' two calls.
pub const GUEST_CALLS: &[u32] = &[timers::AI_NOTICE, results::TIME, results::STANDINGS];

/// Every row entry this module serves.
pub const ENTRIES: &[u32] =
    &[timers::ENTRY, check::ENTRY, fade::ENTRY, clock::ENTRY, results::ENTRY, rounds::ENTRY, save::ENTRY];

/// The `SYSTEMS` row at `entry`, when it is one of [`ENTRIES`].
pub fn row(entry: u32) -> Option<&'static System> {
    SYSTEMS.iter().find(|r| r.entry == entry && ENTRIES.contains(&entry))
}

/// The records and inputs from the guest into `g`. Every part is tried; the
/// first fault (no map loaded) is returned and leaves that part as it was.
pub fn import(m: &dyn GuestMemory, g: &Mutex<GameState>) -> Result<(), MemFault> {
    [clock::import(m, g), timers::import(m, g), check::import(m, g), engine::import(m, g), results::import(m, g), save::import(m, g)]
        .into_iter()
        .collect()
}

/// The game store as the AI reads it (`sim_ai::AiCx::game`), live from the guest: the engine's
/// globals and, in the campaign (mode 1), the pair timers' table with its two 16x16 matrices,
/// which the team tests `1df560`, `1df5d0` and `20f040` read. The AI row and every Rust AI
/// entry take it at their start, so a script's `ai_allegiance` (`2742f0` to `1df6c0`, whose
/// fire `1df9c0` sets the pair's bits) holds from the next AI call on. Outside the campaign the
/// tests do not read the matrices and the table may not be there, so they stay clear. The cheats
/// are the running tick's (`sim_game::cheats::active`), off outside a cheating tick.
pub fn ai_view(m: &dyn GuestMemory) -> Result<GameState, MemFault> {
    let env = engine::env(m)?;
    let mut game = GameState::default();
    game.inputs.cheats = sim_game::cheats::active();
    if env.mode == 1 {
        game.timers = timers::read(m)?;
    }
    game.inputs.engine = Some(env);
    Ok(game)
}

/// What the row at `entry` reads: only its own record and inputs.
pub fn import_for(entry: u32, m: &dyn GuestMemory, g: &Mutex<GameState>) -> Result<(), MemFault> {
    match entry {
        clock::ENTRY => clock::import(m, g),
        timers::ENTRY => timers::import(m, g),
        check::ENTRY | fade::ENTRY => check::import(m, g),
        results::ENTRY | rounds::ENTRY | save::ENTRY => import(m, g),
        _ => panic!("game_seam: {entry:#x} is not one of ENTRIES"),
    }
}

/// The records a row changed back into the guest, and them clean. A fault
/// leaves that record dirty.
pub fn scatter(m: &mut dyn GuestMemory, g: &Mutex<GameState>) -> Result<(), MemFault> {
    let dirty = sim_game::lock(g).dirty;
    if !dirty.any() {
        return Ok(());
    }
    let mut first = Ok(());
    let mut keep = |ok: Result<(), MemFault>, undo: &mut dyn FnMut(&mut GameState)| {
        if let Err(e) = ok {
            undo(&mut sim_game::lock(g));
            if first.is_ok() {
                first = Err(e);
            }
        }
    };
    {
        sim_game::lock(g).dirty = Default::default();
    }
    if dirty.timers {
        let s = sim_game::lock(g).timers.clone();
        keep(timers::scatter(m, &s), &mut |g| g.dirty.timers = true);
    }
    if dirty.over {
        let s = sim_game::lock(g).over.clone();
        keep(check::scatter(m, &s), &mut |g| g.dirty.over = true);
    }
    if dirty.clock {
        let s = sim_game::lock(g).clock.clone();
        keep(clock::scatter(m, &s), &mut |g| g.dirty.clock = true);
    }
    if dirty.engine {
        let s = sim_game::lock(g).engine.clone();
        keep(engine::scatter(m, &s), &mut |g| g.dirty.engine = true);
    }
    if dirty.results {
        let s = sim_game::lock(g).results.clone();
        keep(results::scatter(m, &s), &mut |g| g.dirty.results = true);
    }
    if dirty.save {
        let s = sim_game::lock(g).save_policy;
        keep(save::scatter(m, &s), &mut |g| g.dirty.save = true);
    }
    first
}

/// A `World` row's leave, for the game store: the records a row changed go
/// out first, then, when the row wrote the players, the records and the
/// rows' inputs (the players' globals among them) are read again. The
/// import replaces every record, so without the scatter it put back the
/// guest's stale copy of whatever a `World` row had changed since the last
/// seam: row 20's game-over flag and countdown (`E+0x1121`, `E+0x1124`) were
/// set again from zero every tick by `first_person`'s leave, the countdown
/// never ran out, and `0x547f6f` never asked for the revert after a death.
pub fn leave(writes: StoreSet, m: &mut dyn GuestMemory, g: &Mutex<GameState>) -> Result<(), MemFault> {
    scatter(m, g)?;
    if writes.contains(StoreId::Players) {
        import(&*m, g)?;
    }
    Ok(())
}

/// The seam of a game-store row run on its own: the records go out before
/// each callout, and a callout that writes the game store is followed by its
/// import, as the bridge's seam does.
struct RowSeam<'a>(&'a Mutex<GameState>);

impl Seam for RowSeam<'_> {
    fn before(&self, _: &System, m: &mut dyn GuestMemory) -> Result<(), MemFault> {
        scatter(m, self.0)
    }
    fn after(&self, callee: &System, m: &mut dyn GuestMemory) -> Result<(), MemFault> {
        if callee.writes.contains(StoreId::Game) { import(&*m, self.0) } else { Ok(()) }
    }
}

/// The world, lent to the one row.
struct Lend(Mutex<Option<World>>);

impl WorldLend for Lend {
    fn take(&self) -> World {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take().expect("the world is lent once at a time")
    }
    fn put(&self, world: World) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(world);
    }
}

/// One `World` row of [`ENTRIES`] with its seam: the guest's records in,
/// the row run by the driver's [`crate::sim_tick::run_world_row`] (each
/// callout a guest call, the records scattered before it), and the changed
/// records out. `world` holds the game store over `game`.
pub async fn run_row(
    cx: &Cx,
    world: &mut World,
    game: &Mutex<GameState>,
    row: &System,
    tick: &Tick,
) -> Result<(), EntryError> {
    let Run::World(step) = row.run else {
        panic!("game_seam: row {} is not a World row", row.name);
    };
    let index = SYSTEMS.iter().position(|r| r.entry == row.entry).expect("a row of the table");
    cx.read(|m| import_for(row.entry, m, game))?;
    let lend = Lend(Mutex::new(Some(std::mem::replace(world, World::new(1)))));
    let seam = RowSeam(game);
    let rows = Rows { rate_hz: tick.rate_hz, after: &|_| None, seam: &seam, world: Some(&lend) };
    let ledger = Mutex::new(Ledger::new());
    let done = crate::sim_tick::run_world_row(cx, &rows, &ledger, index, row, step, tick).await;
    *world = lend.take();
    done?;
    cx.write(|m| scatter(m, game))?;
    Ok(())
}

#[cfg(test)]
mod tests;
