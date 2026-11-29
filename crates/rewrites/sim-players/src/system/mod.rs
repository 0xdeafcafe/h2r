//! The players' tick phases as systems over the World's pools
//! (docs/engine/sim-world.md, "Systems"): phase 1 `players_before`
//! `0x0014d3a0` ([`before`]) and phase 18 `players_after` `0x0014d8b0`
//! ([`after`]).
//!
//! A system reads and writes [`Stores`] (the players state, the object table
//! and the World's [`Rng`]) and reads an [`Env`], the globals retail keeps
//! outside the stores, taken once when the phase starts. What is still guest
//! code is a seam: a trait ([`before::BeforeSeams`], [`after::AfterSeams`])
//! whose methods take the stores. The adapter that implements it
//! (`sim_bridge::sim_players`) writes the stores to the guest before the
//! call and reads them back after it, so a seam sees the arena as the
//! system left it and the system sees what the seam wrote.
//!
//! Handles are retail's `salt << 16 | index`. Where the guest indexes a
//! datum without checking its salt (`and 0xffff; imul 0x21c`), the system
//! looks the slot up by index ([`Stores::slot`]); where the guest checks
//! the salt, the pool does.

pub mod after;
pub mod before;
pub mod entry;
pub mod leaves;

#[cfg(test)]
mod tests;

use sim_objects::{ObjectRecord, ObjectTable};
use sim_world::{Handle, Rng};

use crate::{PlayerRecord, PlayersState};

pub use entry::{ENTRIES, ENTRY_SIZE, Entry};
pub use leaves::fistp;

/// `0xffffffff`, retail's "none".
pub const NONE: u32 = u32::MAX;
/// `[E+0xc]` of a client's machine.
pub const MACHINE_CLIENT: u8 = 4;

/// What a system reads and writes.
pub struct Stores<'a> {
    pub players: &'a mut PlayersState,
    pub objects: &'a mut ObjectTable,
    /// The World's stream, which the adapter keeps equal to `[[0x4e7408]]`
    /// around every seam.
    pub rng: &'a mut Rng,
    /// Objects whose body or header the system changed since the adapter
    /// last took this list: it writes their bodies to the guest before the
    /// next seam.
    pub touched: Vec<Handle>,
}

impl<'a> Stores<'a> {
    pub fn new(
        players: &'a mut PlayersState,
        objects: &'a mut ObjectTable,
        rng: &'a mut Rng,
    ) -> Self {
        Self {
            players,
            objects,
            rng,
            touched: Vec::new(),
        }
    }

    /// The live player at or after slot `from`, in slot order (the guest's
    /// bit scan). `None` past the high water.
    pub fn next_player(&self, from: i32) -> Option<Handle> {
        if from < 0 {
            return None;
        }
        (from as u32..self.players.players.high_water())
            .find_map(|i| self.players.players.handle_at(i as u16))
    }

    /// The player in `raw`'s slot, whatever its salt.
    pub fn slot(&self, raw: u32) -> Option<Handle> {
        self.players.players.handle_at(raw as u16)
    }

    pub fn player(&self, h: Handle) -> Option<&PlayerRecord> {
        self.players.players.get(h)
    }

    pub fn player_mut(&mut self, h: Handle) -> Option<&mut PlayerRecord> {
        self.players.players.get_mut(h)
    }

    /// The object in `raw`'s slot, whatever its salt (`object_of`).
    pub fn object(&self, raw: u32) -> Option<&ObjectRecord> {
        let h = self.objects.handle_at(raw as u16)?;
        self.objects.get(h)
    }

    /// The same, to change; the object is listed as touched.
    pub fn object_mut(&mut self, raw: u32) -> Option<&mut ObjectRecord> {
        let h = self.objects.handle_at(raw as u16)?;
        self.touched.push(h);
        self.objects.get_mut(h)
    }

    /// The topmost parent of an object handle: follows the body's `+0x14`
    /// while it is not -1 (a cycle ends the walk after the table's size).
    pub fn top_parent(&self, raw: u32) -> u32 {
        let (mut at, mut steps) = (raw, 0u32);
        while let Some(o) = self.object(at) {
            let up = u32_at(&o.body, 0x14).unwrap_or(NONE);
            steps += 1;
            if up == NONE || steps > self.objects.capacity() {
                break;
            }
            at = up;
        }
        at
    }

    /// The players' globals block.
    pub fn globals(&self) -> &[u8] {
        &self.players.globals.bytes
    }

    pub fn globals_mut(&mut self) -> &mut [u8] {
        &mut self.players.globals.bytes
    }
}

/// A switch volume record of the scenario (`[0x4e0350]+0x134`, `0xe`
/// bytes): the fields the phase reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SwitchRecord {
    /// `+0`, the volume id (sign-extended by the callee).
    pub id: u16,
    /// `+2`, compared with the scenario's kind word.
    pub kind: u16,
    /// `+4`, the word the switch is given.
    pub word: u16,
}

/// The globals the phases read that no store holds, taken when a phase
/// starts. A seam may not change them within a phase.
#[derive(Clone, Debug)]
pub struct Env {
    /// `[E+8]`, the game mode: 1 campaign, 2 multiplayer.
    pub mode: u32,
    /// `[E+0xc]`, the machine: [`MACHINE_CLIENT`] is a client.
    pub machine: u8,
    /// `[E+0x134] != 0`, the campaign is co-op.
    pub coop: bool,
    /// `(i16) [E+0x132]`, the campaign difficulty.
    pub difficulty: i16,
    /// `[0x4f55e7] != 0`.
    pub no_coop_respawn: bool,
    /// `[E+0x1bc]`, the respawn delay in seconds.
    pub respawn_delay: i32,
    /// `(i16) [[0x510c54]+2]`, ticks per second.
    pub rate: i16,
    /// `[[0x510c54]+4]`, seconds per tick.
    pub tick_seconds: f32,
    /// `[[0x510c54]+8]`, the tick number.
    pub tick: u32,
    /// `[[0x510c50]+6] != 0`.
    pub display_shown: bool,
    /// `[[0x510c50]+0x22] != 0`.
    pub display_held: bool,
    /// `[0x45dbc0]` and `[0x45dbcc]`: the entry's float range.
    pub range_max: f32,
    pub range_min: f32,
    /// `[0x45dbd4]`: the co-op respawn delay in seconds (3.0).
    pub coop_delay: f32,
    /// `[[S+0x134]+0xb4]`, the session's control object.
    pub session_control: u32,
    /// `(u16) [0x4686c4]`, the kind of record the switch walk takes.
    pub record_kind: u16,
    /// The scenario's switch volumes.
    pub switch_records: Vec<SwitchRecord>,
    /// `R+8`: the players whose record entry is applied.
    pub mask: u32,
    /// `R+0xc`, [`ENTRIES`] entries of [`ENTRY_SIZE`] bytes.
    pub entries: Vec<Entry>,
}

impl Default for Env {
    fn default() -> Self {
        Self {
            mode: 0,
            machine: 0,
            coop: false,
            difficulty: 0,
            no_coop_respawn: false,
            respawn_delay: 0,
            rate: 30,
            tick_seconds: 1.0 / 30.0,
            tick: 0,
            display_shown: false,
            display_held: false,
            range_max: 1.0,
            range_min: -1.0,
            coop_delay: 3.0,
            session_control: NONE,
            record_kind: 0,
            switch_records: Vec::new(),
            mask: 0,
            entries: vec![Entry::default(); ENTRIES],
        }
    }
}

/// `u16` at `off` of `b`, little-endian; `None` out of range.
pub fn u16_at(b: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        b.get(off..off.checked_add(2)?)?.try_into().ok()?,
    ))
}

/// `u32` at `off` of `b`, little-endian; `None` out of range.
pub fn u32_at(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        b.get(off..off.checked_add(4)?)?.try_into().ok()?,
    ))
}

/// Store `v` at `off` of `b`; false out of range.
pub fn put(b: &mut [u8], off: usize, v: &[u8]) -> bool {
    match off.checked_add(v.len()).and_then(|end| b.get_mut(off..end)) {
        Some(d) => {
            d.copy_from_slice(v);
            true
        }
        None => false,
    }
}

/// The fields of a player datum by the datum's own offsets: offset `d` is
/// byte `d - 2` of the record, whose salt is not in it. Every offset the
/// phases use is at least 2.
impl PlayerRecord {
    pub fn u8_at(&self, d: usize) -> u8 {
        self.bytes[d - 2]
    }
    pub fn u16_at(&self, d: usize) -> u16 {
        u16::from_le_bytes([self.bytes[d - 2], self.bytes[d - 1]])
    }
    pub fn u32_at(&self, d: usize) -> u32 {
        u32::from_le_bytes([
            self.bytes[d - 2],
            self.bytes[d - 1],
            self.bytes[d],
            self.bytes[d + 1],
        ])
    }
    pub fn set_u8(&mut self, d: usize, v: u8) {
        self.bytes[d - 2] = v;
    }
    pub fn set_u16(&mut self, d: usize, v: u16) {
        self.bytes[d - 2..d].copy_from_slice(&v.to_le_bytes());
    }
    pub fn set_u32(&mut self, d: usize, v: u32) {
        self.bytes[d - 2..d + 2].copy_from_slice(&v.to_le_bytes());
    }
}

/// An object body's byte at `off`.
pub fn body_u8(o: &ObjectRecord, off: usize) -> Option<u8> {
    o.body.get(off).copied()
}
