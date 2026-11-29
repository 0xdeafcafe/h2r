//! What a tick row reads and writes (docs/engine/sim-world-design.md, "The
//! schedule"): the stores as a [`StoreId`], a row's sets as a [`StoreSet`],
//! the borrow a `World` row gets as an [`Access`], and the tick's clock as a
//! [`Tick`]. `engine::sim_tick::SYSTEMS` holds the sets; the bridge reads
//! them to decide which stores a seam scatters and imports.

use crate::World;

/// One store of the world, or the state a row touches that the world does
/// not hold yet. The numbering is the bit in a [`StoreSet`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum StoreId {
    Rng,
    Objects,
    Physics,
    Anim,
    Players,
    Sound,
    Effects,
    Ai,
    Scripts,
    Ext,
    Lights,
    /// The game's globals, clock, timers and scores.
    Game,
    /// The tick's input.
    Input,
    /// The local seats' presentation state; derived, never hashed.
    Seats,
}

impl StoreId {
    /// Every store, in bit order.
    pub const ALL: [StoreId; 14] = [
        StoreId::Rng,
        StoreId::Objects,
        StoreId::Physics,
        StoreId::Anim,
        StoreId::Players,
        StoreId::Sound,
        StoreId::Effects,
        StoreId::Ai,
        StoreId::Scripts,
        StoreId::Ext,
        StoreId::Lights,
        StoreId::Game,
        StoreId::Input,
        StoreId::Seats,
    ];

    pub const fn bit(self) -> u32 {
        1 << self as u32
    }

    pub const fn name(self) -> &'static str {
        match self {
            StoreId::Rng => "rng",
            StoreId::Objects => "objects",
            StoreId::Physics => "physics",
            StoreId::Anim => "anim",
            StoreId::Players => "players",
            StoreId::Sound => "sound",
            StoreId::Effects => "effects",
            StoreId::Ai => "ai",
            StoreId::Scripts => "scripts",
            StoreId::Ext => "ext",
            StoreId::Lights => "lights",
            StoreId::Game => "game",
            StoreId::Input => "input",
            StoreId::Seats => "seats",
        }
    }
}

/// A set of stores, a bit each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StoreSet(u32);

impl StoreSet {
    pub const EMPTY: StoreSet = StoreSet(0);
    /// Every store: a row whose sets are not mapped yet declares this.
    pub const EVERY: StoreSet = StoreSet((1 << StoreId::ALL.len() as u32) - 1);

    pub const fn of(ids: &[StoreId]) -> StoreSet {
        let mut bits = 0;
        let mut i = 0;
        while i < ids.len() {
            bits |= ids[i].bit();
            i += 1;
        }
        StoreSet(bits)
    }

    pub const fn union(self, other: StoreSet) -> StoreSet {
        StoreSet(self.0 | other.0)
    }

    pub const fn contains(self, id: StoreId) -> bool {
        self.0 & id.bit() != 0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The stores in the set, in bit order.
    pub fn iter(self) -> impl Iterator<Item = StoreId> {
        StoreId::ALL.into_iter().filter(move |id| self.contains(*id))
    }
}

/// A `World` row's borrow of the world. The row's declared sets gate it: a
/// store outside them panics with the row's and the store's names, so a set
/// that is wrong fails in the row's own test.
pub struct Access<'a> {
    world: &'a mut World,
    row: &'static str,
    reads: StoreSet,
    writes: StoreSet,
}

impl<'a> Access<'a> {
    pub fn new(world: &'a mut World, row: &'static str, reads: StoreSet, writes: StoreSet) -> Self {
        Access { world, row, reads, writes }
    }

    /// The row's name.
    pub fn row(&self) -> &'static str {
        self.row
    }

    /// The world, to read `store`: the row declares it in `reads` or `writes`.
    pub fn read(&self, store: StoreId) -> &World {
        if !self.reads.contains(store) && !self.writes.contains(store) {
            panic!("row {} reads store {} it did not declare", self.row, store.name());
        }
        self.world
    }

    /// The whole world, for the driver's seam around a callout
    /// (`engine::sim_tick::Callouts::call`): the seam scatters and imports
    /// the stores the callee names. A row's body does not call this.
    pub fn lend(&mut self) -> &mut World {
        self.world
    }

    /// The world, to write `store`: the row declares it in `writes`.
    pub fn write(&mut self, store: StoreId) -> &mut World {
        if !self.writes.contains(store) {
            panic!("row {} writes store {} it did not declare", self.row, store.name());
        }
        self.world
    }
}

/// What the tick's rows read of the update record, as typed values the
/// driver's seam imports before a `World` row (docs/engine/sim-world-design.md,
/// "Outside the World": `TickInput`). Derived from the guest's record: never
/// saved and never hashed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TickInput {
    /// `R+8`: the slots whose entry the tick carries, bit `i` for player
    /// index `i`. Zero is a tick with no input (and the default).
    pub mask: u32,
    /// `R+0xc`: one entry per player slot ([`ENTRIES`] once built, empty
    /// before), each [`ENTRY_BYTES`] of the retail layout: the aim, the
    /// sticks, the buttons and the action kind. The players' rows decode
    /// them (`sim_players::system::entry::Entry`).
    pub entries: Vec<[u8; ENTRY_BYTES]>,
    /// Row 2 (`input_random`): the sticks `(x, y)` of the record's set action
    /// slots in slot order ([`TickInput::sticks`]). `None` while a gate is
    /// closed (no game engine, the game not running, or a mode other than 1).
    pub random: Option<Vec<(f32, f32)>>,
}

/// Bytes of one record entry.
pub const ENTRY_BYTES: usize = 0x5c;
/// Entries in the record, one per player slot.
pub const ENTRIES: usize = 16;

impl TickInput {
    /// The sticks `(x, y)` (entry `+4`, `+8`) of the slots `mask` sets, in
    /// slot order. A set slot with no entry is skipped.
    pub fn sticks(&self) -> Vec<(f32, f32)> {
        let word = |e: &[u8; ENTRY_BYTES], at: usize| f32::from_le_bytes([e[at], e[at + 1], e[at + 2], e[at + 3]]);
        (0..ENTRIES)
            .filter(|i| self.mask & (1 << i) != 0)
            .filter_map(|i| self.entries.get(i))
            .map(|e| (word(e, 4), word(e, 8)))
            .collect()
    }
}

/// The tick a row runs in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tick {
    pub tick: u32,
    pub rate_hz: u32,
    /// One tick in seconds: `1 / rate_hz`.
    pub dt: f32,
}

impl Tick {
    pub fn new(tick: u32, rate_hz: u32) -> Self {
        Tick { tick, rate_hz, dt: 1.0 / rate_hz as f32 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets_hold_the_stores_they_name() {
        let s = StoreSet::of(&[StoreId::Objects, StoreId::Game]);
        assert!(s.contains(StoreId::Objects) && s.contains(StoreId::Game));
        assert!(!s.contains(StoreId::Players));
        assert_eq!(s.iter().collect::<Vec<_>>(), [StoreId::Objects, StoreId::Game]);
        assert!(StoreSet::EMPTY.is_empty());
        assert!(StoreId::ALL.iter().all(|id| StoreSet::EVERY.contains(*id)));
        assert_eq!(s.union(StoreSet::of(&[StoreId::Rng])).iter().count(), 3);
    }

    #[test]
    fn access_hands_out_declared_stores() {
        let mut w = World::new(1);
        let mut a = Access::new(&mut w, "row", StoreSet::of(&[StoreId::Objects]), StoreSet::of(&[StoreId::Rng]));
        a.read(StoreId::Objects);
        a.read(StoreId::Rng);
        a.write(StoreId::Rng).rng.next_u32();
    }

    #[test]
    #[should_panic(expected = "row row_a writes store objects it did not declare")]
    fn a_write_outside_the_set_panics_by_name() {
        let mut w = World::new(1);
        let mut a = Access::new(&mut w, "row_a", StoreSet::of(&[StoreId::Objects]), StoreSet::EMPTY);
        a.write(StoreId::Objects);
    }

    #[test]
    #[should_panic(expected = "row row_b reads store players it did not declare")]
    fn a_read_outside_the_set_panics_by_name() {
        let mut w = World::new(1);
        let a = Access::new(&mut w, "row_b", StoreSet::EMPTY, StoreSet::of(&[StoreId::Objects]));
        a.read(StoreId::Players);
    }

    #[test]
    fn a_tick_steps_by_the_rate() {
        let t = Tick::new(3, 30);
        assert_eq!((t.tick, t.rate_hz), (3, 30));
        assert_eq!(t.dt, 1.0 / 30.0);
    }
}
