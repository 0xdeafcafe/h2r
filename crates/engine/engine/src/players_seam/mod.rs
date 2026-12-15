//! The players' guest seam: retail's layout for what the `World` rows 2, 1
//! and 18 read and write outside the stores (docs/engine/sim-world/sim-world.md, "The
//! players store"; docs/engine/sim-world/sim-world-design.md, "Guest memory and the
//! seams"). The rows are `sim_players` systems over the world's stores; this
//! module moves bytes:
//!
//! - [`enter`] imports what a row reads from the guest into the world as
//!   typed, derived state (`World::input`, `PlayersState::env`) and the
//!   stream from the seed word. The bridge's seam calls it before a row.
//! - [`leave`] writes what the guest's remaining readers take from the row:
//!   the stream, and the stores' dirty slots.
//! - [`rows`] are the rows' bodies as the driver's `World` rows.
//! - [`run_row`] is one row with its seam, the way the differential tests
//!   run it without the bridge.

use std::sync::Mutex;

use guest_layout::entry::{Cx, EntryError};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_players::PlayersState;
use sim_world::{Rng, Tick, World};

use crate::sim_tick::{Ledger, Rows, Run, SYSTEMS, Seam, System, WorldLend};

pub mod calls;
pub mod env;
pub mod fade;
pub mod random;
pub mod rows;
pub mod seams;
pub mod spawn;
pub mod system;
pub mod tick_input;
pub mod user_input;
pub mod volumes;

/// The guest functions the rows call.
pub const GUEST_CALLS: &[u32] = calls::GUEST_CALLS;

/// Every row entry this module serves.
pub const ENTRIES: &[u32] = &[system::BEFORE_ENTRY, random::ENTRY, system::AFTER_ENTRY];

/// The `SYSTEMS` row at `entry`, when it is one of [`ENTRIES`].
pub fn row(entry: u32) -> Option<&'static System> {
    SYSTEMS.iter().find(|r| r.entry == entry && ENTRIES.contains(&entry))
}

/// The players array, globals and first-person block from the guest into
/// the world's players state (docs/engine/sim-world/sim-world.md, "The players
/// store"). No game initialised, or the globals unreadable, leaves an empty
/// state; the state's derived [`PlayersState::env`] is kept. An array that
/// disagrees with itself is a bug in the writer that left it so.
pub fn refresh_players(world: &mut World, m: &(impl guest_layout::Mem + ?Sized)) {
    let state = world.get_mut::<PlayersState>();
    match state.reread(m) {
        Ok(()) => {}
        Err(sim_players::ImportError::Fault(_)) => {
            let env = std::mem::take(&mut state.env);
            *state = PlayersState::default();
            state.env = env;
        }
        Err(e) => panic!("players: the guest's players array is corrupt: {e:?}"),
    }
}

/// The shared random stream as the guest holds it: `[[0x4e7408]]`.
pub fn read_seed(m: &dyn GuestMemory) -> Result<Rng, MemFault> {
    Ok(Rng::new(m.u32(m.u32(random::SEEDS)?)?))
}

/// `rng` into the guest's seed word.
pub fn scatter_seed(rng: &Rng, m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let at = m.u32(random::SEEDS)?;
    m.set_u32(at, rng.state())
}

/// Before the `World` row `row`, with the tick record at `record`: import
/// what it reads from the guest. A row this module does not serve has
/// nothing to import.
pub fn enter(row: &System, record: u32, world: &mut World, m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    enter_with(row, record, world, m, system::import_objects)
}

/// [`enter`], rows 1 and 18 reading the object table by `objects`
/// ([`system::ImportObjects`]): the bridge's seam passes its watched read.
pub fn enter_with(
    row: &System,
    _record: u32,
    world: &mut World,
    m: &mut dyn GuestMemory,
    objects: system::ImportObjects,
) -> Result<(), MemFault> {
    match row.entry {
        random::ENTRY => random::enter(&*m, world),
        system::BEFORE_ENTRY => system::enter_with(world, m, true, objects),
        system::AFTER_ENTRY => system::enter_with(world, m, false, objects),
        _ => Ok(()),
    }
}

/// After the `World` row `row`: write what the guest's readers take from
/// it.
pub fn leave(row: &System, world: &mut World, m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    match row.entry {
        random::ENTRY => random::leave(world, m),
        system::BEFORE_ENTRY | system::AFTER_ENTRY => system::leave(world, m),
        _ => Ok(()),
    }
}

/// The seam of a row run on its own: the guest's inputs in before the
/// body, its writes out after it, and no store scatter around a callout.
struct RowSeam;

impl Seam for RowSeam {
    fn before(&self, _: &System, _: &mut dyn GuestMemory) -> Result<(), MemFault> {
        Ok(())
    }
    fn after(&self, _: &System, _: &mut dyn GuestMemory) -> Result<(), MemFault> {
        Ok(())
    }
    fn enter(&self, row: &System, record: u32, world: &mut World, m: &mut dyn GuestMemory) -> Result<(), MemFault> {
        enter(row, record, world, m)
    }
    fn leave(&self, row: &System, world: &mut World, m: &mut dyn GuestMemory) -> Result<(), MemFault> {
        leave(row, world, m)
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

/// One `World` row of [`ENTRIES`] with its seam, run by the driver's
/// [`crate::sim_tick::run_world_row`]: the guest's inputs in, the body, the
/// row's writes out. `world` holds the stores the row names.
pub async fn run_row(cx: &Cx, world: &mut World, row: &System, tick: &Tick) -> Result<(), EntryError> {
    let Run::World(step) = row.run else {
        panic!("players_seam: row {} is not a World row", row.name);
    };
    let index = SYSTEMS.iter().position(|r| r.entry == row.entry).expect("a row of the table");
    // Alone, no envelope has built the tick's input: it is the record's.
    let record = cx.entry().esp.wrapping_sub(crate::sim_tick::RECORD_SIZE);
    world.input = cx.read(|m| tick_input::import(m, record)).map_err(EntryError::Fault)?;
    let lend = Lend(Mutex::new(Some(std::mem::replace(world, World::new(1)))));
    let rows = Rows { rate_hz: tick.rate_hz, after: &|_| None, seam: &RowSeam, world: Some(&lend) };
    let ledger = Mutex::new(Ledger::new());
    let done = crate::sim_tick::run_world_row(cx, &rows, &ledger, index, row, step, tick).await;
    *world = lend.take();
    done
}
