//! The sim's players and objects as the guest memory a render reader
//! sees.
//!
//! The sim owns the object pool and the players (`sim_bridge::world`):
//! guest memory's copies (`[0x4e0300]`, `[0x4e8c20]`, `[0x4e8c24]`,
//! `[0x4e9bc8]` and the object bodies) are not kept. A render reader that
//! takes a `&dyn GuestMemory` and follows those globals reads the sim's
//! state when its caller runs it inside [`with_sim_owned`]: the pool, the
//! players' array, their globals and the first-person block answer from
//! the sim's tables, and every other address from the guest.
//!
//! A reader that takes a [`scene_extract::GuestRead`] reaches the same
//! tables through [`with_objects_of`] and [`with_players_of`], which
//! reuse the view the memory already shows, so a reader never takes a
//! table's lock twice (the lock is not reentrant).
//!
//! Every read the tables do not answer falls back to guest memory, and
//! is counted by `engine::read_census` under the frame-ledger step open
//! at the read (`render.census`; docs/rewrites/sim-bridge/sim-render-split.md,
//! "The read census").

use guest_layout::Mem;
use guest_layout::global::{FIRST_PERSON, OBJECTS, PLAYERS, PLAYER_GLOBALS};
use guest_layout::memory::{GuestMemory, MemFault};

/// Where `sim_objects::PoolMem` puts the array header, the bitmap and the
/// headers (`0x7f00_0000`..`0x7f20_0000`).
const OBJECT_VIRTUAL: std::ops::Range<u32> = 0x7f00_0000..0x7f20_0000;
/// Where `sim_players::PlayersMem` puts the array, its data, the globals
/// and the first-person block (`0x7f20_0000`..`0x7f30_0000`).
const PLAYER_VIRTUAL: std::ops::Range<u32> = 0x7f20_0000..0x7f30_0000;

/// Guest memory with the sim's objects and players in place of the
/// guest's copies. Read only: a write faults.
pub struct SimOwned<'a> {
    guest: &'a dyn GuestMemory,
    objects: &'a dyn Mem,
    players: &'a dyn Mem,
    /// The game-state arena's base word, read once for the census.
    arena: std::cell::OnceCell<Option<u32>>,
}

impl<'a> SimOwned<'a> {
    /// `guest` under the views `objects` (`sim_objects::PoolMem`) and
    /// `players` (`sim_players::PlayersMem`).
    pub fn over(guest: &'a dyn GuestMemory, objects: &'a dyn Mem, players: &'a dyn Mem) -> Self {
        Self { guest, objects, players, arena: std::cell::OnceCell::new() }
    }
}

impl GuestMemory for SimOwned<'_> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        let pointer = buf.len() == 4;
        if (pointer && addr == OBJECTS.base) || OBJECT_VIRTUAL.contains(&addr) {
            return self.objects.read_bytes(addr, buf);
        }
        let player_global = [PLAYERS.base, PLAYER_GLOBALS.base, FIRST_PERSON.base].contains(&addr);
        if (pointer && player_global) || PLAYER_VIRTUAL.contains(&addr) {
            return self.players.read_bytes(addr, buf);
        }
        // An object's body lives at its guest address in the sim's table.
        if self.objects.read_bytes(addr, buf).is_ok() {
            return Ok(());
        }
        // Not the frame's snapshot: a live guest read, counted.
        let arena = *self.arena.get_or_init(|| self.guest.u32(engine::read_census::ARENA_POINTER).ok());
        engine::read_census::note(addr, buf.len(), arena);
        self.guest.read(addr, buf)
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        Err(MemFault { addr, len: data.len() as u32, write: true })
    }

    fn sim_objects(&self) -> Option<&dyn Mem> {
        Some(self.objects)
    }

    fn sim_players(&self) -> Option<&dyn Mem> {
        Some(self.players)
    }
}

/// Runs `f` over `guest` with the sim's objects and players showing, or
/// over `guest` itself when it already shows them. Holds both tables'
/// locks while `f` runs: `f` reaches them through the memory it is given
/// ([`with_objects_of`], [`with_players_of`]), never by locking them.
pub fn with_sim_owned<R>(guest: &dyn GuestMemory, f: impl FnOnce(&dyn GuestMemory) -> R) -> R {
    if guest.sim_objects().is_some() {
        return f(guest);
    }
    sim_bridge::frame_world::with_tables(|objects, players| {
        let pool = sim_objects::PoolMem::new(objects);
        let seats = sim_players::PlayersMem::new(players);
        f(&SimOwned::over(guest, &pool, &seats))
    })
}

/// Runs `f` over the sim's object pool: the view `guest` shows, else one
/// taken from the table. Always answers true (the shape of
/// `scene_extract::GuestRead::with_sim_objects`).
pub fn with_objects_of(guest: &dyn GuestMemory, f: &mut dyn FnMut(&dyn Mem)) -> bool {
    if let Some(pool) = guest.sim_objects() {
        f(pool);
        return true;
    }
    sim_bridge::frame_world::with_objects(|table| f(&sim_objects::PoolMem::new(table)));
    true
}

/// [`with_objects_of`] for the players.
pub fn with_players_of(guest: &dyn GuestMemory, f: &mut dyn FnMut(&dyn Mem)) -> bool {
    if let Some(players) = guest.sim_players() {
        f(players);
        return true;
    }
    sim_bridge::frame_world::with_players(|state| f(&sim_players::PlayersMem::new(state)));
    true
}

#[cfg(test)]
pub(crate) mod testing {
    use sim_objects::{ObjectRecord, ObjectTable};
    use sim_players::{Player, PlayersState};

    /// One object whose body is at `body` (guest address), and its handle.
    pub fn one_object(body: u32) -> (ObjectTable, u32) {
        let mut table = ObjectTable::default();
        let record = ObjectRecord { flags: 0, kind: 1, cluster: 0, body_size: 2, body_addr: body, body: vec![9, 8] };
        let handle = table.alloc(record).expect("a free slot").raw();
        (table, handle)
    }

    /// Players, one a record, whose `edit` runs on the record's bytes
    /// (offset `k` of the player is byte `k - 2`: the salt is not in it),
    /// and local user 0 playing it; the other users have no player.
    pub fn one_player(edit: impl FnOnce(&mut [u8])) -> PlayersState {
        let mut state = PlayersState::default();
        let mut record = Player::default();
        edit(&mut record.bytes[2..]);
        state.alloc(record).expect("a free slot");
        // A game imported the globals: an address of 0 is "no game".
        state.globals.addr = 0x0050_0000;
        state.globals.record.set_local_users([0, u32::MAX, u32::MAX, u32::MAX]);
        state
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{one_object, one_player};
    use super::*;
    use guest_layout::testing::FakeGuest;
    use scene_extract::{GuestRead, hud};
    use sim_objects::PoolMem;
    use sim_players::PlayersMem;

    /// A `GuestRead` over guest memory that reaches the sim's tables the
    /// way the frame step's does.
    struct Reads<'a>(&'a dyn GuestMemory);

    impl GuestRead for Reads<'_> {
        fn read_u32(&self, addr: u32) -> Option<u32> {
            self.0.u32(addr).ok()
        }

        fn with_sim_objects(&self, f: &mut dyn FnMut(&dyn Mem)) -> bool {
            with_objects_of(self.0, f)
        }
    }

    /// The guest's copy of the players: user 0 has none.
    fn stale_players() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.put_u32(PLAYER_GLOBALS.base, 0x5000).put_u32(0x5000 + 0xc, u32::MAX);
        g
    }

    #[test]
    fn a_player_view_reads_the_sims_player_not_the_guests() {
        let guest = stale_players();
        assert_eq!(hud::user_state(&guest, 0), Some(false), "the stale copy has no player");
        let (table, _) = one_object(0x1234);
        let state = one_player(|bytes| bytes[0x88 - 2] = 3);
        let (pool, seats) = (PoolMem::new(&table), PlayersMem::new(&state));
        let sim = SimOwned::over(&guest, &pool, &seats);
        assert_eq!(hud::user_state(&sim, 0), Some(true), "the sim's player is in state 3");
        assert_eq!(hud::user_state(&sim, 1), Some(false), "user 1 has none");
    }

    #[test]
    fn a_player_found_by_datum_is_the_sims() {
        let guest = FakeGuest::new();
        let (table, _) = one_object(0x1234);
        let state = one_player(|_| {});
        let (pool, seats) = (PoolMem::new(&table), PlayersMem::new(&state));
        let sim = SimOwned::over(&guest, &pool, &seats);
        let datum = state.players.handle_at(0).expect("the player").raw();
        assert_eq!(hud::player_by_datum(&guest, datum), None, "the guest has no players table");
        assert!(matches!(hud::player_by_datum(&sim, datum), Some(Some(_))));
    }

    #[test]
    fn an_object_reader_finds_the_sims_body_not_the_guests() {
        let (table, handle) = one_object(0x1234);
        let state = one_player(|_| {});
        let (pool, seats) = (PoolMem::new(&table), PlayersMem::new(&state));
        // The guest's copy: no pool.
        let mut guest = FakeGuest::new();
        guest.put_u32(OBJECTS.base, 0);
        let objects = scene_extract::layout::objects::body;
        assert_eq!(objects(&Reads(&guest), handle), None);
        let sim = SimOwned::over(&guest, &pool, &seats);
        assert_eq!(objects(&Reads(&sim), handle), Some(0x1234));
    }

    #[test]
    fn a_body_reads_the_sims_bytes_and_other_addresses_the_guests() {
        let (table, _) = one_object(0x1234);
        let state = one_player(|_| {});
        let (pool, seats) = (PoolMem::new(&table), PlayersMem::new(&state));
        let mut guest = FakeGuest::new();
        guest.put(0x1234, &[1, 1]).put_u32(0x4000, 7);
        let sim = SimOwned::over(&guest, &pool, &seats);
        assert_eq!(sim.u8(0x1234).unwrap(), 9, "the sim's body");
        assert_eq!(sim.u32(0x4000).unwrap(), 7, "the guest's word");
        let mut sim = sim;
        assert!(sim.set_u32(0x4000, 1).is_err(), "read only");
    }

    #[test]
    fn a_read_the_tables_do_not_answer_is_counted_by_step_and_region() {
        use engine::frame_ledger::{Step, time};
        use engine::read_census::{Region, snapshot};
        let (table, _) = one_object(0x1234);
        let state = one_player(|_| {});
        let (pool, seats) = (PoolMem::new(&table), PlayersMem::new(&state));
        let mut guest = FakeGuest::new();
        guest.put(0x1234, &[1, 1]).put_u32(0x0040_0000, 7);
        let sim = SimOwned::over(&guest, &pool, &seats);
        // The census is the process's: read this test's step by difference.
        let reads = || {
            snapshot(0)
                .rows
                .iter()
                .find(|r| r.step == "attachments" && r.region == Region::Image)
                .map_or(0, |r| r.reads)
        };
        let before = reads();
        {
            let _t = time(Step::Attachments);
            assert_eq!(sim.u8(0x1234).unwrap(), 9, "the sim's body: no guest read");
            assert_eq!(reads(), before);
            assert_eq!(sim.u32(0x0040_0000).unwrap(), 7);
        }
        assert_eq!(reads(), before + 1, "one fallback read, in the image, under the open step");
    }

    use sim_bridge::frame_world::put_live_for_test as put_live;

    #[test]
    fn the_frame_reads_its_own_tables_while_the_ticks_change() {
        let (table, handle) = one_object(0x1234);
        put_live(table, one_player(|bytes| bytes[0x88 - 2] = 3));
        let frame = std::sync::Arc::new(sim_bridge::frame_world::FrameWorld::copy_of_live());
        let installed = frame.install();
        let guest = stale_players();
        let seen = || {
            with_sim_owned(&guest, |m| (scene_extract::layout::objects::body(&Reads(m), handle), hud::user_state(m, 0)))
        };
        assert_eq!(seen(), (Some(0x1234), Some(true)), "the frame's entry");
        let reads = sim_bridge::frame_world::live_reads();

        // The tick goes on: the object moves its body, the player leaves state 3.
        let (moved, moved_handle) = one_object(0x5678);
        assert_eq!(moved_handle, handle, "the same slot, so only the table tells them apart");
        put_live(moved, one_player(|_| {}));

        assert_eq!(seen(), (Some(0x1234), Some(true)), "the frame still reads its own tables");
        assert_eq!(sim_bridge::frame_world::live_reads(), reads, "and none of it was a read of the sim's");
        drop(installed);
        assert_eq!(seen(), (Some(0x5678), Some(false)), "outside a frame the sim's tables answer");
    }
}
