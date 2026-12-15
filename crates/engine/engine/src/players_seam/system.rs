//! Rows 1 and 18 (`players_before` `0x14d3a0`, `players_after` `0x14d8b0`):
//! the guest side of the `World` rows. The systems are
//! `sim_players::system::{before, after}` over the world's players, the
//! object table and the stream (docs/engine/sim-world/sim-world.md, "Systems").
//!
//! - [`enter`] puts the world's dirty slots out to the guest, then reads
//!   the stores, the stream and the [`Env`](sim_players::system::Env) from it.
//!   The rows between the guest's and the world's copies are the guest's
//!   phases, which write the arena beyond the sets they declare, so the row
//!   starts from what the arena holds. The object table is read by the
//!   seam's [`ImportObjects`] ([`enter_with`]): the bridge's reads only
//!   what its write watch saw written (`sim_bridge::world::import_world_objects_watched`),
//!   [`import_objects`] compares every body.
//! - [`leave`] writes what the guest's later phases read: the players whole
//!   (their globals and first-person block are not slot-tracked), the
//!   object table's dirty slots and the stream.

use guest_layout::Mem;
use guest_layout::memory::{GuestMemory, MemFault};
use sim_objects::store::{ObjectStore, lock_objects};
use sim_objects::{ImportError, ObjectTable};
use sim_players::PlayersState;
use sim_world::World;

use super::{env, read_seed, refresh_players, scatter_seed};

/// Row 1's guest entry.
pub const BEFORE_ENTRY: u32 = 0x0014_d3a0;
/// Row 18's guest entry.
pub const AFTER_ENTRY: u32 = 0x0014_d8b0;

/// How a seam brings the world's object table up to the guest before a
/// players row: the table after it is what [`ObjectTable::import`] of the
/// guest gives, bit for bit, whichever way it reads.
pub type ImportObjects = fn(&World, &mut dyn GuestMemory);

/// The guest's objects array into the world's object table, every body
/// compared ([`ImportObjects`] for a seam with no write watch). No map
/// loaded, or the global unreadable, leaves an empty table; an array that
/// disagrees with itself is a bug in the writer that left it so.
pub fn import_objects(world: &World, m: &mut dyn GuestMemory) {
    import_objects_from(world, &*m)
}

fn import_objects_from(world: &World, m: &(impl Mem + ?Sized)) {
    // The table the world holds is read in place (bulk header reads, allocations and frees
    // followed, no change to a slot that agrees), and replaced by a whole import only for
    // another array or none yet, as `sim_bridge::world::import_object_table` does.
    {
        let mut held = lock_objects(&world.get::<ObjectStore>().0);
        if matches!(held.resync_with(m, &sim_objects::AnyWritten), Ok(true)) {
            return;
        }
    }
    let table = match ObjectTable::import(m) {
        Ok(Some(t)) => t,
        Ok(None) | Err(ImportError::Fault(_)) => ObjectTable::default(),
        Err(e) => panic!("objects: the guest's objects array is corrupt: {e:?}"),
    };
    *lock_objects(&world.get::<ObjectStore>().0) = table;
}

/// The world's players to the guest: whole when `force`, else when a slot
/// is dirty.
pub fn scatter_players(world: &World, m: &mut dyn GuestMemory, force: bool) -> Result<(), MemFault> {
    let state = world.get::<PlayersState>();
    if force || state.players.is_dirty() {
        state.scatter(&mut *m)?;
        state.players.clear_dirty();
    }
    Ok(())
}

/// The world's object table's dirty slots to the guest.
pub fn scatter_objects(world: &World, m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let table = lock_objects(&world.get::<ObjectStore>().0);
    table.scatter_dirty_at(&mut *m, "players_seam scatter_objects")?;
    Ok(())
}

/// Before the row. Row 1 takes the tick's mask and entries from
/// `world.input` (`takes_input`); row 18 takes none. The objects are read
/// by [`import_objects`].
pub fn enter(world: &mut World, m: &mut dyn GuestMemory, takes_input: bool) -> Result<(), MemFault> {
    enter_with(world, m, takes_input, import_objects)
}

/// [`enter`], the object table read by `objects`.
pub fn enter_with(world: &mut World, m: &mut dyn GuestMemory, takes_input: bool, objects: ImportObjects) -> Result<(), MemFault> {
    scatter_players(world, m, false)?;
    scatter_objects(world, m)?;
    refresh_players(world, &*m);
    objects(world, &mut *m);
    world.rng = read_seed(&*m)?;
    let mut env = env::import(&*m)?;
    if takes_input {
        env.mask = world.input.mask;
        for (slot, entry) in env.entries.iter_mut().zip(&world.input.entries) {
            slot.0 = *entry;
        }
    }
    world.get_mut::<PlayersState>().env = env;
    Ok(())
}

/// After the row: the stores and the stream to the guest.
pub fn leave(world: &mut World, m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    scatter_players(world, m, true)?;
    scatter_objects(world, m)?;
    scatter_seed(&world.rng, m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;
    use sim_players::system::entry::ENTRIES;

    const E: u32 = 0x0064_0000;
    const C: u32 = 0x0064_2000;
    const D: u32 = 0x0064_3000;
    const SEED: u32 = 0x0064_4000;
    const R: u32 = 0x0065_0000;

    /// A world holding the two stores the rows take.
    fn world() -> World {
        let mut w = World::new(1);
        w.attach(Box::new(PlayersState::default())).unwrap();
        w.attach(Box::new(ObjectStore(Default::default()))).unwrap();
        w
    }

    /// A guest holding the globals `env::import` reads and the seed, no game.
    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(env::ENGINE & !0xfff, 0x1000).map(0x0051_0000, 0x1000).map(0x0045_d000, 0x1000).map(0x004f_5000, 0x1000);
        g.map(super::super::random::SEEDS & !0xfff, 0x1000);
        g.map(E, 0x1000).map(C, 0x1000).map(D, 0x1000).map(SEED, 0x1000).map(R, 0x10000);
        g.put_u32(env::ENGINE, E).put_u32(0x0051_0c54, C).put_u32(0x0051_0c50, D);
        g.put_u32(super::super::random::SEEDS, SEED).put_u32(SEED, 0x5eed);
        g.put_u32(E + 8, 2).put_u8(E + 0xc, 4).put_u16(C + 2, 30).put_u32(C + 8, 77).put_u32(R + 8, 0b101);
        g
    }

    /// The row starts from the guest: the env and the record's mask and
    /// entries become the players state's, the stream the seed word's.
    #[test]
    fn enter_reads_the_env_the_record_and_the_stream() {
        let (mut w, mut g) = (world(), guest());
        w.input = super::super::tick_input::import(&g, R).unwrap();
        enter(&mut w, &mut g, true).unwrap();
        let env = &w.get::<PlayersState>().env;
        assert_eq!((env.mode, env.machine, env.rate, env.tick, env.mask), (2, 4, 30, 77, 0b101));
        assert_eq!(env.entries.len(), ENTRIES);
        assert_eq!(w.rng.state(), 0x5eed);
    }

    /// Row 18 takes no record: no mask, and the entries stay the env's zeroed defaults.
    #[test]
    fn enter_without_a_record_reads_no_entries() {
        let (mut w, mut g) = (world(), guest());
        enter(&mut w, &mut g, false).unwrap();
        let env = &w.get::<PlayersState>().env;
        assert_eq!(env.mask, 0);
        assert_eq!(env.entries.len(), ENTRIES);
        assert!(env.entries.iter().all(|e| *e == sim_players::system::entry::Entry::default()));
    }

    /// No game loaded: the players and the objects are empty, not a fault.
    #[test]
    fn enter_without_a_game_leaves_the_stores_empty() {
        let (mut w, mut g) = (world(), guest());
        enter(&mut w, &mut g, false).unwrap();
        assert!(lock_objects(&w.get::<ObjectStore>().0).iter().next().is_none());
    }

    /// A second row over the same (absent) game resyncs or reimports to the same empty table.
    #[test]
    fn enter_twice_keeps_the_objects_empty() {
        let (mut w, mut g) = (world(), guest());
        enter(&mut w, &mut g, false).unwrap();
        enter(&mut w, &mut g, false).unwrap();
        assert!(lock_objects(&w.get::<ObjectStore>().0).iter().next().is_none());
    }
}
