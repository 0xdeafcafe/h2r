//! What a tick row reads and writes (docs/rewrites/sim-world/sim-world-design.md, "The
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

    /// The stores of `self` not in `other`.
    pub const fn without(self, other: StoreSet) -> StoreSet {
        StoreSet(self.0 & !other.0)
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
/// driver's seam imports before a `World` row (docs/rewrites/sim-world/sim-world-design.md,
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
    /// `R+0`: the update's number (the game's update counter when the
    /// record was built); the close sets the counter to it plus one.
    pub update: u32,
    /// What the apply `0x683a0` reads of the record
    /// (`sim_players::apply::apply_input`).
    pub apply: ApplyInput,
}

/// Bytes of one record entry.
pub const ENTRY_BYTES: usize = 0x5c;
/// Entries in the record, one per player slot.
pub const ENTRIES: usize = 16;
/// Bytes of one unit control packet (`R+0x610 + 0x7c * i`).
pub const CONTROL_BYTES: usize = 0x7c;
/// Bytes of one queued event (`R+0xe3c + 0xc8 * i`).
pub const EVENT_BYTES: usize = 0xc8;
/// Events a record holds: the room between `R+0xe3c` and the save flag at `R+0x403c`.
pub const EVENTS: usize = 64;
/// Bytes of a player-set change's data (`R+0xdd8`, `0x18` words).
pub const PROFILE_BYTES: usize = 0x60;

/// A player-set change the update carries (`R+0xdd0` flag, `R+0xdd4` id,
/// `R+0xdd8` data), applied by `0x14c630`.
#[derive(Clone, Debug, PartialEq)]
pub struct SetChange {
    pub id: u32,
    pub data: [u8; PROFILE_BYTES],
}

/// The apply's part of the tick input: the unit controls, the player-set
/// change, the queued events and the save flag. Retail's record keeps them
/// at `R+0x5cc`, `R+0xdd0`, `R+0xe38` and `R+0x403c`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ApplyInput {
    /// `R+0x5cc`: the slots that carry a unit control, bit `i` for slot `i`.
    pub set: u32,
    /// `R+0x5d0`: each slot's unit handle ([`ENTRIES`] once built).
    pub units: Vec<u32>,
    /// `R+0x610`: each slot's control packet ([`ENTRIES`] once built).
    pub controls: Vec<[u8; CONTROL_BYTES]>,
    /// `R+0xdd0`: the player-set change, if the flag byte is set.
    pub change: Option<SetChange>,
    /// `R+0xe38` events of `R+0xe3c`, in order (at most [`EVENTS`]).
    pub events: Vec<[u8; EVENT_BYTES]>,
    /// `R+0x403c`: the update asks for a save.
    pub save: bool,
}

/// Why a tick input's bytes did not decode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodeError(pub &'static str);

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "tick input: {}", self.0)
    }
}

impl std::error::Error for DecodeError {}

/// A reader over a tick input's bytes.
struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], DecodeError> {
        if self.0.len() < n {
            return Err(DecodeError("short"));
        }
        let (head, tail) = self.0.split_at(n);
        self.0 = tail;
        Ok(head)
    }
    fn u32(&mut self) -> Result<u32, DecodeError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().expect("four bytes")))
    }
    fn count(&mut self, most: usize) -> Result<usize, DecodeError> {
        let n = self.u32()? as usize;
        if n > most { Err(DecodeError("count above the record's room")) } else { Ok(n) }
    }
}

fn word(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

impl ApplyInput {
    /// The most bytes [`encode`](Self::encode) writes: the film's body column
    /// is this long, zero-padded (`film::columns::BODY_BYTES`).
    pub const ENCODED_MAX: usize = 4
        + (4 + 4 * ENTRIES)
        + (4 + CONTROL_BYTES * ENTRIES)
        + (1 + 4 + PROFILE_BYTES)
        + (4 + EVENT_BYTES * EVENTS)
        + 1;

    /// The apply's own bytes: the set, the units, the controls, the change,
    /// the events and the save flag. Every count is a `u32`.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        word(&mut out, self.set);
        word(&mut out, self.units.len() as u32);
        self.units.iter().for_each(|&u| word(&mut out, u));
        word(&mut out, self.controls.len() as u32);
        self.controls.iter().for_each(|c| out.extend_from_slice(c));
        match &self.change {
            Some(c) => {
                out.push(1);
                word(&mut out, c.id);
                out.extend_from_slice(&c.data);
            }
            None => out.push(0),
        }
        word(&mut out, self.events.len() as u32);
        self.events.iter().for_each(|e| out.extend_from_slice(e));
        out.push(u8::from(self.save));
        out
    }

    /// The input [`encode`](Self::encode) wrote, read from the front of
    /// `bytes` with the length it used; the rest is the caller's (a
    /// zero-padded column).
    pub fn decode_prefix(bytes: &[u8]) -> Result<(ApplyInput, usize), DecodeError> {
        let mut c = Cursor(bytes);
        let apply = Self::read(&mut c)?;
        Ok((apply, bytes.len() - c.0.len()))
    }

    fn read(c: &mut Cursor<'_>) -> Result<ApplyInput, DecodeError> {
        let set = c.u32()?;
        let mut units = Vec::new();
        for _ in 0..c.count(ENTRIES)? {
            units.push(c.u32()?);
        }
        let mut controls = Vec::new();
        for _ in 0..c.count(ENTRIES)? {
            controls.push(c.take(CONTROL_BYTES)?.try_into().expect("a control"));
        }
        let change = match c.take(1)?[0] {
            0 => None,
            1 => Some(SetChange { id: c.u32()?, data: c.take(PROFILE_BYTES)?.try_into().expect("the data") }),
            _ => return Err(DecodeError("change flag")),
        };
        let mut events = Vec::new();
        for _ in 0..c.count(EVENTS)? {
            events.push(c.take(EVENT_BYTES)?.try_into().expect("an event"));
        }
        let save = match c.take(1)?[0] {
            0 => false,
            1 => true,
            _ => return Err(DecodeError("save flag")),
        };
        Ok(ApplyInput { set, units, controls, change, events, save })
    }
}

impl TickInput {
    /// The input's own bytes, the encoding films and co-op peers carry: the
    /// update number, the mask, the entries, then the apply's part
    /// ([`ApplyInput::encode`]). `random` is derived and not carried. Every
    /// count is a `u32`.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        word(&mut out, self.update);
        word(&mut out, self.mask);
        word(&mut out, self.entries.len() as u32);
        self.entries.iter().for_each(|e| out.extend_from_slice(e));
        out.extend_from_slice(&self.apply.encode());
        out
    }

    /// The input [`encode`](Self::encode) wrote. Counts above the record's
    /// room, short bytes and trailing bytes are refused.
    pub fn decode(bytes: &[u8]) -> Result<TickInput, DecodeError> {
        let mut c = Cursor(bytes);
        let (update, mask) = (c.u32()?, c.u32()?);
        let mut entries = Vec::new();
        for _ in 0..c.count(ENTRIES)? {
            entries.push(c.take(ENTRY_BYTES)?.try_into().expect("an entry"));
        }
        let apply = ApplyInput::read(&mut c)?;
        if !c.0.is_empty() {
            return Err(DecodeError("trailing bytes"));
        }
        Ok(TickInput { mask, entries, random: None, update, apply })
    }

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

    fn sample() -> TickInput {
        let mut input = TickInput { mask: 5, update: 77, ..TickInput::default() };
        input.entries = (0..ENTRIES).map(|i| [i as u8; ENTRY_BYTES]).collect();
        input.apply = ApplyInput {
            set: 0b101,
            units: (0..ENTRIES as u32).map(|i| 0x8000_0000 | i).collect(),
            controls: (0..ENTRIES).map(|i| [0x40 + i as u8; CONTROL_BYTES]).collect(),
            change: Some(SetChange { id: 9, data: [3; PROFILE_BYTES] }),
            events: vec![[1; EVENT_BYTES], [2; EVENT_BYTES]],
            save: true,
        };
        input
    }

    #[test]
    fn an_input_round_trips_through_its_bytes() {
        let input = sample();
        assert_eq!(TickInput::decode(&input.encode()), Ok(input));
        assert_eq!(TickInput::decode(&TickInput::default().encode()), Ok(TickInput::default()));
    }

    #[test]
    fn the_apply_part_fits_its_maximum_and_reads_from_a_padded_column() {
        let mut full = ApplyInput {
            units: vec![1; ENTRIES],
            controls: vec![[7; CONTROL_BYTES]; ENTRIES],
            change: Some(SetChange { id: 1, data: [1; PROFILE_BYTES] }),
            events: vec![[9; EVENT_BYTES]; EVENTS],
            ..ApplyInput::default()
        };
        assert_eq!(full.encode().len(), ApplyInput::ENCODED_MAX);
        let mut padded = full.encode();
        padded.resize(ApplyInput::ENCODED_MAX + 5, 0);
        let (read, used) = ApplyInput::decode_prefix(&padded).unwrap();
        assert_eq!((read, used), (full.clone(), ApplyInput::ENCODED_MAX));
        full.save = true;
        assert!(ApplyInput::decode_prefix(&full.encode()).unwrap().0.save);
        assert!(ApplyInput::decode_prefix(&[0; 3]).is_err());
    }

    #[test]
    fn short_long_and_oversized_bytes_are_refused() {
        let bytes = sample().encode();
        assert!(TickInput::decode(&bytes[..bytes.len() - 1]).is_err());
        let mut long = bytes.clone();
        long.push(0);
        assert_eq!(TickInput::decode(&long), Err(DecodeError("trailing bytes")));
        let mut big = bytes;
        big[8..12].copy_from_slice(&17u32.to_le_bytes());
        assert_eq!(TickInput::decode(&big), Err(DecodeError("count above the record's room")));
    }

    #[test]
    fn sets_hold_the_stores_they_name() {
        let s = StoreSet::of(&[StoreId::Objects, StoreId::Game]);
        assert!(s.contains(StoreId::Objects) && s.contains(StoreId::Game));
        assert!(!s.contains(StoreId::Players));
        assert_eq!(s.iter().collect::<Vec<_>>(), [StoreId::Objects, StoreId::Game]);
        assert!(StoreSet::EMPTY.is_empty());
        assert!(StoreId::ALL.iter().all(|id| StoreSet::EVERY.contains(*id)));
        assert_eq!(s.union(StoreSet::of(&[StoreId::Rng])).iter().count(), 3);
        let rest = StoreSet::EVERY.without(StoreSet::of(&[StoreId::Anim, StoreId::Input]));
        assert!(!rest.contains(StoreId::Anim) && !rest.contains(StoreId::Input) && rest.contains(StoreId::Objects));
        assert_eq!(rest.iter().count(), StoreId::ALL.len() - 2);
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
