//! The players, as the native simulation holds them (docs/engine/sim-world/sim-world.md,
//! "The players store"): retail's players datum array (`players_initialize`
//! `0x0014b4b0`: 16 slots of `0x21c` bytes, `datum_new` `0x0016b840` and
//! `datum_delete` `0x0016ba40` over it), the players' globals block (`0x130`
//! bytes, the local-user map at `+0xc`) and the four local users' first-person
//! state (`0x20cc` bytes each, the `first_person` phase `0x00165dc1`), as
//! one [`PlayersState`]. The pool is the truth; [`PlayersState::scatter`]
//! writes it to the arena for the guest readers that remain and
//! [`PlayersMem`] shows it to the typed views (`guest_layout::player`,
//! `sim-state`) as guest memory.
//!
//! A player and the globals are `guest_layout::record!` records
//! ([`Player`], [`PlayerGlobals`]) over retail-layout bytes: a record never
//! disagrees with the guest's, and the accessors name the offsets.
#![deny(clippy::disallowed_methods)]

mod records;
pub mod scripted_hud_messages;
pub mod aircraft_controls;
pub mod gamepad;
pub mod gamepad_preferences;
pub mod list_item_storage;
pub mod message_summaries;
pub mod motion_sensor_tracking;
pub mod hud_message_order;
pub mod apply;
pub mod input_random;
pub mod jetpack;
pub mod leaving;
pub mod membership;
pub mod screen;
pub mod seats;
mod store;
pub mod system;

pub use apply::{ApplySeams, apply_input};
pub use records::{LEAVING, Player, PlayerGlobals};

use guest_layout::datum_array::DatumArray;
use guest_layout::RecordImage;
use guest_layout::{Fault, Mem, MemMut, Off, Span};
use sim_world::{Fnv64, Handle, Pool, Reader, RestoreError, StaleHandle, Writer, kind};

/// Slots in retail's players array (`players_initialize` passes `0x10`).
pub const PLAYER_CAPACITY: u32 = 16;
/// The array's name seed: the first two bytes of the name `0x453984`
/// ("pl"), as the little-endian word `data_initialize` ORs with `0x8000`
/// into `next_salt`.
pub const PLAYER_NAME: u16 = 0x6c70;
/// Bytes per player datum, salt included.
pub const PLAYER_SIZE: u32 = 0x21c;
/// Bytes of a record: the datum after its salt.
pub const RECORD_SIZE: usize = PLAYER_SIZE as usize - 2;
/// Bytes of the players' globals block.
pub const GLOBALS_SIZE: usize = 0x130;
/// Local users with first-person state.
pub const FIRST_PERSON_USERS: usize = 4;
/// Bytes of one user's first-person block.
pub const FIRST_PERSON_USER_SIZE: usize = 0x20cc;
/// Bytes of the first-person block.
pub const FIRST_PERSON_SIZE: usize = FIRST_PERSON_USERS * FIRST_PERSON_USER_SIZE;
/// The section kind the state is saved under.
pub const KIND: u16 = kind::PLAYERS;

/// A block of guest memory the simulation owns: where it is, and its bytes.
/// The address is state: the guest's allocator placed it and readers that
/// remain find it there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blob {
    pub addr: u32,
    pub bytes: Vec<u8>,
}

impl Blob {
    fn zeroed(len: usize) -> Self {
        Self { addr: 0, bytes: vec![0; len] }
    }

    fn write(&self, w: &mut Writer) {
        w.u32(self.addr);
        w.bytes(&self.bytes);
    }

    fn read(r: &mut Reader<'_>, len: usize) -> Result<Self, RestoreError> {
        Ok(Self { addr: r.u32()?, bytes: r.take(len)?.to_vec() })
    }
}

/// The players' globals: where the guest keeps the block, and the record.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Globals {
    pub addr: u32,
    pub record: PlayerGlobals,
}

impl Globals {
    fn write(&self, w: &mut Writer) {
        w.u32(self.addr);
        w.bytes(&self.record.bytes);
    }

    fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        let addr = r.u32()?;
        Ok(Self { addr, record: PlayerGlobals::from_retail(r.take(GLOBALS_SIZE)?) })
    }
}

/// Why a guest array could not be read in.
#[derive(Debug, PartialEq, Eq)]
pub enum ImportError {
    Fault(Fault),
    /// The array's own state disagrees with itself.
    Corrupt(&'static str),
}

impl From<Fault> for ImportError {
    fn from(f: Fault) -> Self {
        ImportError::Fault(f)
    }
}

/// The players, their globals and the first-person state.
pub struct PlayersState {
    pub players: Pool<Player>,
    /// `0x130` bytes at `[4e8c20]`; `addr` 0 while no game is running.
    pub globals: Globals,
    /// `0x8330` bytes at `[4e9bc8]`.
    pub first_person: Blob,
    /// What rows 1 and 18 read from outside the stores, taken when the row
    /// starts (`engine::players_seam`). Derived: neither saved nor hashed,
    /// and an import of the arrays leaves it as it was ([`Self::reread`]).
    pub env: system::Env,
    /// The players freed through [`Self::delete`] since the last scatter, as
    /// they stood: `datum_delete` clears only the salt word, so the body
    /// stays in the guest's array. Not state.
    graves: std::sync::Mutex<Vec<(u16, Vec<u8>)>>,
}

impl Default for PlayersState {
    fn default() -> Self {
        Self {
            players: Pool::new(PLAYER_CAPACITY, PLAYER_NAME),
            globals: Globals::default(),
            first_person: Blob::zeroed(FIRST_PERSON_SIZE),
            env: system::Env::default(),
            graves: Default::default(),
        }
    }
}

impl PlayersState {
    /// The section version.
    pub const VERSION: u16 = 1;

    /// `datum_new`: the first free slot at or after the scan start, else
    /// the high water. `None` when the array is full.
    pub fn alloc(&mut self, record: Player) -> Option<Handle> {
        let h = self.players.alloc(record)?;
        self.graves.get_mut().unwrap().retain(|(slot, _)| *slot != h.index());
        Some(h)
    }

    /// `datum_delete`, refusing a handle whose salt is not the slot's.
    pub fn delete(&mut self, h: Handle) -> Result<Player, StaleHandle> {
        let p = self.players.free(h)?;
        let mut graves = self.graves.lock().unwrap();
        graves.retain(|(slot, _)| *slot != h.index());
        graves.push((h.index(), p.bytes.to_vec()));
        drop(graves);
        Ok(p)
    }

    /// Live players in slot order.
    pub fn iter(&self) -> impl Iterator<Item = (Handle, &Player)> {
        self.players.iter()
    }

    /// The player in `raw`'s slot as retail's unchecked read (`handle & 0xffff`) finds it when
    /// the slot is free: `datum_delete` (`16ba40`) clears only the salt word, so the bytes stay
    /// (the player as freed, for a slot freed since the last scatter; else the guest's element in
    /// the array `[PLAYERS]` names). A read that faults, or no array, gives zero bytes, as an
    /// unmapped guest read does.
    pub fn stale_at<M: Mem + ?Sized>(&self, m: &M, raw: u32) -> Player {
        let slot = raw as u16;
        let stride = PLAYER_SIZE as usize;
        if let Some((_, b)) = self.graves.lock().unwrap().iter().find(|(g, _)| *g == slot) {
            if b.len() == stride {
                return Player::from_retail(b);
            }
        }
        let mut bytes = vec![0u8; stride];
        let read = |bytes: &mut [u8]| -> Result<bool, Fault> {
            let Some(addr) = guest_layout::global::PLAYERS.pointer(m)? else {
                return Ok(false);
            };
            let data = Span::<M, { DatumArray::SIZE as usize }>::read(m, addr).get(DatumArray::DATA)?;
            m.read_bytes(data.wrapping_add(u32::from(slot) * PLAYER_SIZE), bytes)?;
            Ok(true)
        };
        if !matches!(read(&mut bytes), Ok(true)) {
            bytes.fill(0);
        }
        Player::from_retail(&bytes)
    }

    /// The canonical section bytes: the pool's (free slots keep their
    /// place), then the globals and the first-person blocks, each with its
    /// address.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        let pool = self.players.encode();
        w.u32(pool.len() as u32);
        w.bytes(&pool);
        self.globals.write(&mut w);
        self.first_person.write(&mut w);
        w.finish()
    }

    /// A state of its own holding this one's: what a frame reads while the
    /// tick goes on changing this one (`sim_bridge::frame_world`). The save's
    /// state, with [`Self::env`] carried over and transient grave data fresh.
    pub fn frame_copy(&self) -> Self {
        Self {
            players: self.players.frame_copy(),
            globals: self.globals.clone(),
            first_person: self.first_person.clone(),
            env: self.env.clone(),
            graves: Default::default(),
        }
    }

    pub fn section_hash(&self) -> u64 {
        Fnv64::of(&self.encode())
    }

    /// A saved section checked and decoded.
    pub fn decode(version: u16, body: &[u8]) -> Result<Self, RestoreError> {
        if version != Self::VERSION {
            return Err(RestoreError::SectionVersion { kind: KIND, version });
        }
        let mut r = Reader::new(body);
        let len = r.u32()? as usize;
        let pool = r.take(len)?;
        let players = Pool::decode(KIND, PLAYER_CAPACITY, PLAYER_NAME, 1, pool)?;
        let globals = Globals::read(&mut r)?;
        let first_person = Blob::read(&mut r, FIRST_PERSON_SIZE)?;
        r.end(KIND)?;
        Ok(Self { players, globals, first_person, env: system::Env::default(), graves: Default::default() })
    }

    /// Replace the arrays with the guest's now ([`Self::import`]; no game
    /// initialised is the empty state), keeping [`Self::env`].
    pub fn reread<M: Mem + ?Sized>(&mut self, m: &M) -> Result<(), ImportError> {
        let fresh = Self::import(m)?.unwrap_or_default();
        let env = std::mem::take(&mut self.env);
        *self = fresh;
        self.env = env;
        Ok(())
    }

    /// The state the guest's arrays hold now: the players array with its
    /// allocation state (`next_salt`, `free_scan_start`), the globals block
    /// and the first-person block, each at the address its global names. A
    /// slot is live when its bitmap bit and its salt agree. `None` while
    /// no game has initialised the players.
    pub fn import<M: Mem + ?Sized>(m: &M) -> Result<Option<Self>, ImportError> {
        let Some(addr) = guest_layout::global::PLAYERS.pointer(m)? else {
            return Ok(None);
        };
        // The header, the bitmap and each datum in one read apiece when the memory allows it,
        // else the reads one field at a time, in this order (`guest_layout::Span`).
        let head = Span::<M, { DatumArray::SIZE as usize }>::read(m, addr);
        let capacity = head.get(DatumArray::MAXIMUM_COUNT)?.max(0) as u32;
        let high = head.get(DatumArray::HIGH_WATER)?.max(0) as u32;
        let scan = head.get(Off::<i32>::new(0x34))?.max(0) as u32;
        let next_salt = head.get(Off::<u16>::new(0x40))?;
        let (data, bitmap) = (head.get(DatumArray::DATA)?, head.get(DatumArray::BITMAP)?);
        if head.get(DatumArray::ELEMENT_SIZE)? as u32 != PLAYER_SIZE {
            return Err(ImportError::Corrupt("element size is not a player's"));
        }
        if capacity != PLAYER_CAPACITY {
            return Err(ImportError::Corrupt("capacity is not the players'"));
        }
        let mut parts = Vec::with_capacity(high as usize);
        guest_layout::datum_array::each_slot::<M, { PLAYER_SIZE as usize }>(m, data, bitmap, high, |_, salt, element| {
            parts.push(match element {
                Some(bytes) => (salt, Some(Player::from_retail(bytes))),
                None => (0, None),
            });
        })?;
        let players = Pool::from_parts(capacity, next_salt, scan, parts).map_err(ImportError::Corrupt)?;
        let globals = import_globals(m, guest_layout::global::PLAYER_GLOBALS.pointer(m)?)?;
        let first_person = import_blob(m, guest_layout::global::FIRST_PERSON.pointer(m)?, FIRST_PERSON_SIZE)?;
        Ok(Some(Self { players, globals, first_person, env: system::Env::default(), graves: Default::default() }))
    }

    /// The array's header fields as retail stores them, for the allocation
    /// state a scatter writes.
    fn array_fields(&self) -> [(u32, [u8; 4]); 4] {
        [
            (0x34, (self.players.free_scan_start() as i32).to_le_bytes()),
            (0x38, (self.players.high_water() as i32).to_le_bytes()),
            (0x3c, (self.players.len() as i32).to_le_bytes()),
            (0x40, [self.players.next_salt().to_le_bytes()[0], self.players.next_salt().to_le_bytes()[1], 0, 0]),
        ]
    }

    /// `slots` datums, free slots zero.
    fn data_image(&self, slots: u32) -> Vec<u8> {
        let mut out = vec![0u8; (slots * PLAYER_SIZE) as usize];
        for (h, r) in self.players.iter() {
            let at = (u32::from(h.index()) * PLAYER_SIZE) as usize;
            if at + PLAYER_SIZE as usize > out.len() {
                continue;
            }
            out[at..at + 2].copy_from_slice(&h.salt().to_le_bytes());
            out[at + 2..at + PLAYER_SIZE as usize].copy_from_slice(&r.bytes[2..]);
        }
        out
    }

    /// The occupancy bitmap over `slots` slots, in 32-bit words.
    fn bitmap_image(&self, slots: u32) -> Vec<u8> {
        let mut words = vec![0u32; slots.div_ceil(32) as usize];
        for (h, _) in self.players.iter() {
            if let Some(w) = words.get_mut(usize::from(h.index()) >> 5) {
                *w |= 1 << (h.index() & 31);
            }
        }
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    /// Write the state to the guest: the array's allocation state, every
    /// datum and bitmap word up to the larger of the old and new high water
    /// (so a freed slot's salt and bit clear), and the two blocks at their
    /// addresses. The array's own storage (`data`, `bitmap`,
    /// `maximum_count`) is the guest's and stays. Each datum, the bitmap,
    /// each header field and each block is stored only when the guest's
    /// bytes differ ([`store_changed`]), so a scatter of a store the guest
    /// already holds leaves its pages unwritten for the write watches
    /// (`sim_bridge::player_reads`).
    pub fn scatter<M: MemMut + ?Sized>(&self, m: &mut M) -> Result<(), Fault> {
        self.scatter_records(m)?;
        if self.first_person.addr != 0 {
            store_changed(m, self.first_person.addr, &self.first_person.bytes)?;
        }
        Ok(())
    }

    /// Scatter the player datums and globals. A seat callout keeps the
    /// first-person block that the row has already updated in the arena.
    pub fn scatter_records<M: MemMut + ?Sized>(&self, m: &mut M) -> Result<(), Fault> {
        if let Some(addr) = guest_layout::global::PLAYERS.pointer(&*m)? {
            let array = DatumArray::at(addr);
            let (data, bitmap) = (array.data(&*m)?, array.bitmap(&*m)?);
            let span = (array.high_water(&*m)?.max(0) as u32).max(self.players.high_water());
            // A freed slot keeps its body (`datum_delete` clears the salt
            // word only): the guest's bytes, or the player as it was freed.
            let mut image = self.data_image(span);
            let mut guest = vec![0u8; image.len()];
            m.read_bytes(data, &mut guest)?;
            let stride = PLAYER_SIZE as usize;
            for slot in 0..span as usize {
                if self.players.handle_at(slot as u16).is_none() {
                    image[slot * stride + 2..][..stride - 2].copy_from_slice(&guest[slot * stride + 2..][..stride - 2]);
                }
            }
            for (slot, bytes) in self.graves.lock().unwrap().drain(..) {
                let at = usize::from(slot) * stride;
                if at + stride <= image.len() && bytes.len() == stride && self.players.handle_at(slot).is_none() {
                    image[at + 2..at + stride].copy_from_slice(&bytes[2..]);
                }
            }
            for (slot, (new, held)) in image.chunks(stride).zip(guest.chunks(stride)).enumerate() {
                if new != held {
                    m.write_bytes(data.wrapping_add((slot * stride) as u32), new)?;
                }
            }
            store_changed(m, bitmap, &self.bitmap_image(span))?;
            for (at, v) in self.array_fields() {
                let len = if at == 0x40 { 2 } else { 4 };
                store_changed(m, addr.wrapping_add(at), &v[..len])?;
            }
        }
        if self.globals.addr != 0 {
            store_changed(m, self.globals.addr, &self.globals.record.bytes)?;
        }
        Ok(())
    }

    /// User `user`'s first-person block as the typed store, `None` while no
    /// game holds the block or for a user past the four.
    pub fn block(&self, user: usize) -> Option<seats::first_person::block::Block> {
        if self.first_person.addr == 0 || user >= FIRST_PERSON_USERS {
            return None;
        }
        let at = user * FIRST_PERSON_USER_SIZE;
        seats::first_person::block::Block::from_bytes(&self.first_person.bytes[at..at + FIRST_PERSON_USER_SIZE])
    }

    /// Store `block` as user `user`'s, the inverse of [`Self::block`].
    /// Returns whether a block was held to store it in.
    pub fn set_block(&mut self, user: usize, block: &seats::first_person::block::Block) -> bool {
        if self.first_person.addr == 0 || user >= FIRST_PERSON_USERS {
            return false;
        }
        let at = user * FIRST_PERSON_USER_SIZE;
        self.first_person.bytes[at..at + FIRST_PERSON_USER_SIZE].copy_from_slice(block.as_bytes());
        true
    }

    /// Write the first-person block to the guest, where the guest callees
    /// and the readers that remain find it. The block is the store's; the
    /// row moves it out before each guest call and at its end.
    pub fn scatter_first_person<M: MemMut + ?Sized>(&self, m: &mut M) -> Result<(), Fault> {
        if self.first_person.addr != 0 {
            m.write_bytes(self.first_person.addr, &self.first_person.bytes)?;
        }
        Ok(())
    }

    /// Capture the first-person block at the end of the row, including
    /// writes made after its final callout.
    pub fn capture_first_person<M: Mem + ?Sized>(&mut self, m: &M) -> Result<(), Fault> {
        let addr = guest_layout::global::FIRST_PERSON.pointer(m)?;
        if let Some(addr) = addr {
            m.read_bytes(addr, &mut self.first_person.bytes)?;
            self.first_person.addr = addr;
        } else {
            self.first_person.addr = 0;
            self.first_person.bytes.fill(0);
        }
        Ok(())
    }
}

fn import_globals<M: Mem + ?Sized>(m: &M, addr: Option<u32>) -> Result<Globals, ImportError> {
    let Some(addr) = addr else { return Ok(Globals::default()) };
    let mut bytes = [0u8; GLOBALS_SIZE];
    m.read_bytes(addr, &mut bytes)?;
    Ok(Globals { addr, record: PlayerGlobals::from_retail(&bytes) })
}

fn import_blob<M: Mem + ?Sized>(m: &M, addr: Option<u32>, len: usize) -> Result<Blob, ImportError> {
    let Some(addr) = addr else { return Ok(Blob::zeroed(len)) };
    let mut bytes = vec![0u8; len];
    m.read_bytes(addr, &mut bytes)?;
    Ok(Blob { addr, bytes })
}

/// Where the array header appears in [`PlayersMem`]: addresses past the
/// guest's 64 MB, so they never collide with a block.
pub const VIRT_ARRAY: u32 = 0x7f20_0000;
const VIRT_BITMAP: u32 = 0x7f21_0000;
const VIRT_DATA: u32 = 0x7f22_0000;
/// The globals block and the first-person block in [`PlayersMem`].
pub const VIRT_GLOBALS: u32 = 0x7f23_0000;
pub const VIRT_FIRST_PERSON: u32 = 0x7f24_0000;

/// The state seen as guest memory: the three globals (`PLAYERS`,
/// `PLAYER_GLOBALS`, `FIRST_PERSON`) pointing at a virtual array header,
/// datums and bitmap, and the two blocks, and nothing else. A snapshot of
/// the shape taken when built: build one per read burst and keep none across
/// a tick.
pub struct PlayersMem<'a> {
    state: &'a PlayersState,
    array: [u8; 0x4c],
    data: Vec<u8>,
    bitmap: Vec<u8>,
}

impl<'a> PlayersMem<'a> {
    pub fn new(state: &'a PlayersState) -> Self {
        let high = state.players.high_water();
        let mut array = [0u8; 0x4c];
        let put = |a: &mut [u8; 0x4c], at: usize, v: &[u8]| a[at..at + v.len()].copy_from_slice(v);
        put(&mut array, 0x20, &(state.players.capacity() as i32).to_le_bytes());
        put(&mut array, 0x24, &(PLAYER_SIZE as i32).to_le_bytes());
        array[0x29] = 1;
        for (at, v) in state.array_fields() {
            let len = if at == 0x40 { 2 } else { 4 };
            put(&mut array, at as usize, &v[..len]);
        }
        put(&mut array, 0x44, &VIRT_DATA.to_le_bytes());
        put(&mut array, 0x48, &VIRT_BITMAP.to_le_bytes());
        Self { state, array, data: state.data_image(high), bitmap: state.bitmap_image(high) }
    }
}

impl Mem for PlayersMem<'_> {
    fn read_bytes(&self, addr: u32, buf: &mut [u8]) -> Result<(), Fault> {
        use guest_layout::global::{FIRST_PERSON, PLAYERS, PLAYER_GLOBALS};
        fn within(addr: u32, len: usize, base: u32, bytes: &[u8]) -> Option<&[u8]> {
            let at = addr.checked_sub(base)? as usize;
            bytes.get(at..at.checked_add(len)?)
        }
        let fault = Fault { addr, len: buf.len() as u32, write: false };
        if buf.len() == 4 {
            let pointer = if addr == PLAYERS.base {
                Some(VIRT_ARRAY)
            } else if addr == PLAYER_GLOBALS.base {
                // A block no game has imported is null, as the guest's
                // pointer is before the first game: its zeroed local
                // users would read as player 0.
                Some(if self.state.globals.addr == 0 { 0 } else { VIRT_GLOBALS })
            } else if addr == FIRST_PERSON.base {
                Some(if self.state.first_person.addr == 0 { 0 } else { VIRT_FIRST_PERSON })
            } else {
                None
            };
            if let Some(p) = pointer {
                buf.copy_from_slice(&p.to_le_bytes());
                return Ok(());
            }
        }
        let bytes = within(addr, buf.len(), VIRT_ARRAY, &self.array)
            .or_else(|| within(addr, buf.len(), VIRT_BITMAP, &self.bitmap))
            .or_else(|| within(addr, buf.len(), VIRT_DATA, &self.data))
            .or_else(|| within(addr, buf.len(), VIRT_GLOBALS, &self.state.globals.record.bytes))
            .or_else(|| within(addr, buf.len(), VIRT_FIRST_PERSON, &self.state.first_person.bytes))
            .ok_or(fault)?;
        buf.copy_from_slice(bytes);
        Ok(())
    }
}

/// `bytes` stored at `at` when the guest's differ, else nothing written: a
/// scatter of what the guest holds leaves its pages unwritten.
fn store_changed<M: MemMut + ?Sized>(m: &mut M, at: u32, bytes: &[u8]) -> Result<(), Fault> {
    let same = if REUSE_VIEW_INPUTS.load(std::sync::atomic::Ordering::Relaxed) {
        matches_guest(m, at, bytes)?
    } else {
        let mut held = vec![0u8; bytes.len()];
        m.read_bytes(at, &mut held)?;
        held == bytes
    };
    if !same {
        m.write_bytes(at, bytes)?;
    }
    Ok(())
}

/// Reuse scratch storage and check the view block before resending it during
/// the effects walk. The bridge sets this at plan construction.
pub static REUSE_VIEW_INPUTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn matches_guest<M: Mem + ?Sized>(m: &M, at: u32, bytes: &[u8]) -> Result<bool, Fault> {
    if bytes.len() <= GLOBALS_SIZE {
        let mut small = [0; GLOBALS_SIZE];
        let held = &mut small[..bytes.len()];
        m.read_bytes(at, held)?;
        return Ok(&*held == bytes);
    }
    thread_local! {
        static SCRATCH: std::cell::Cell<Vec<u8>> = const { std::cell::Cell::new(Vec::new()) };
    }
    // Keep the comparison a single guest read, even across page boundaries.
    // Taking the buffer also allows a nested guest access on this thread.
    SCRATCH.with(|scratch| {
        let mut held = scratch.take();
        held.resize(bytes.len(), 0);
        let result = m.read_bytes(at, &mut held).map(|()| held == bytes);
        scratch.set(held);
        result
    })
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod frame_copy_tests {
    use super::*;

    #[test]
    fn frame_copy_preserves_saved_state_and_resets_graves_independently() {
        let mut state = PlayersState::default();
        let live = state.alloc(Player::default()).unwrap();
        let removed = state.alloc(Player::default()).unwrap();
        let last = state.alloc(Player::default()).unwrap();
        state.players.get_mut(live).unwrap().bytes[8] = 0x31;
        state.delete(removed).unwrap();
        state.players.clear_dirty();
        state.globals.addr = 0x1234;
        state.globals.record.bytes[0] = 0x42;
        state.first_person.addr = 0x5678;
        state.first_person.bytes[0] = 0x53;
        state.env.tick = 17;
        assert_eq!(state.graves.lock().unwrap().len(), 1);

        let mut copy = state.frame_copy();
        assert_eq!(copy.encode(), state.encode());
        assert_eq!(copy.players.dirty_slots(), vec![0, 1, 2]);
        assert!(copy.graves.lock().unwrap().is_empty());
        assert_eq!(copy.env.tick, 17);
        assert_eq!(copy.players.handle_at(1), None);
        assert_eq!(copy.players.handle_at(2), Some(last));

        copy.players.get_mut(live).unwrap().bytes[8] = 0x64;
        copy.globals.record.bytes[0] = 0x75;
        copy.first_person.bytes[0] = 0x86;
        assert_eq!(state.players.get(live).unwrap().bytes[8], 0x31);
        assert_eq!(state.globals.record.bytes[0], 0x42);
        assert_eq!(state.first_person.bytes[0], 0x53);
        assert_eq!(copy.alloc(Player::default()).unwrap(), state.alloc(Player::default()).unwrap());
    }
}
