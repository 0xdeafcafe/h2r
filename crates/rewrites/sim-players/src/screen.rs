//! The screen records and the recording playbacks, as the native
//! simulation holds them (docs/rewrites/sim-world/sim-world.md, "The phase stores"):
//! the per-user screen-shake state of phase 27 (`screen_shake_players`
//! `0x153950`) and the unit recording playbacks of phase 4
//! (`pool_walk_4f5724` `0x1fb510`), each a typed record with `Record`
//! write and read and a pure system over it. Retail's layout appears only
//! in `engine::tick_phases` (import and scatter); this module reads no
//! guest memory.
//!
//! [`ScreenState`] is the world's `kind::SCREEN` section.

use std::any::Any;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use sim_core::fpu::fistp_f32;
use sim_world::{Handle, Pool, Reader, Record, RestoreError, Store, Writer, kind};

/// The section kind.
pub const KIND: u16 = kind::SCREEN;
/// The section's layout version.
pub const VERSION: u16 = 1;
/// Local users with a screen record.
pub const USERS: usize = 4;

/// One local user's screen record (`0xa0` bytes at `A + 0x30 + 0xa0 i`):
/// the fields phase 27 owns. The rest of the record is the screen
/// effects' and stays in the guest.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShakeUser {
    /// `+0x6c..+0x7c`: four words that clear when the hold runs out.
    pub block: [u32; 4],
    /// `+0x7c`: the hold, falling to 0.
    pub hold: i16,
    /// `+0x7e`, `+0x80`, `+0x82`: three timers, each falling to 0.
    pub timers: [i16; 3],
    /// `+0x84..+0x88`: four fading bytes.
    pub fade: [u8; 4],
    /// `+0x88`: flag bits; the phase drops bits 0, 1 and 2.
    pub bits: u8,
    /// `+0x89`: a byte that loses the fade step.
    pub byte89: u8,
}

impl Record for ShakeUser {
    fn write(&self, w: &mut Writer) {
        for v in self.block {
            w.u32(v);
        }
        w.u16(self.hold as u16);
        for t in self.timers {
            w.u16(t as u16);
        }
        w.bytes(&self.fade);
        w.u8(self.bits);
        w.u8(self.byte89);
    }
    fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        let mut block = [0; 4];
        for v in &mut block {
            *v = r.u32()?;
        }
        let hold = r.u16()? as i16;
        let mut timers = [0; 3];
        for t in &mut timers {
            *t = r.u16()? as i16;
        }
        let mut fade = [0; 4];
        fade.copy_from_slice(r.take(4)?);
        Ok(Self {
            block,
            hold,
            timers,
            fade,
            bits: r.u8()?,
            byte89: r.u8()?,
        })
    }
}

/// Phase 27's state: the screen block `A` (`[0x510c5c]`) and the users'
/// records.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shake {
    /// `A+0`: the game tick the hold started.
    pub start: u32,
    /// `A+4`: the hold in ticks, -1 for none.
    pub hold: i16,
    /// `A+6`: set while the hold is kept.
    pub held: u8,
    /// `A+0x24`: the countdown.
    pub count: i16,
    /// `A+0x28`: flags; bit 0 runs the countdown, bit 1 clears bit 0 at 0.
    pub flags: u32,
    pub users: [ShakeUser; USERS],
}

impl Record for Shake {
    fn write(&self, w: &mut Writer) {
        w.u32(self.start);
        w.u16(self.hold as u16);
        w.u8(self.held);
        w.u16(self.count as u16);
        w.u32(self.flags);
        for u in &self.users {
            u.write(w);
        }
    }
    fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        let (start, hold, held, count, flags) = (
            r.u32()?,
            r.u16()? as i16,
            r.u8()?,
            r.u16()? as i16,
            r.u32()?,
        );
        let mut users: [ShakeUser; USERS] = Default::default();
        for u in &mut users {
            *u = ShakeUser::read(r)?;
        }
        Ok(Self {
            start,
            hold,
            held,
            count,
            flags,
            users,
        })
    }
}

/// What phase 27 reads from other subsystems.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShakeInputs {
    /// The local-user map has a player for user `i`.
    pub mapped: [bool; USERS],
    /// The game time's tick count (`[time + 8]`).
    pub now: u32,
    /// The game time's tick length in ticks (`(i16) [time + 2]`).
    pub ticks: i16,
    /// The fade's scale (`[0x45dc20]`).
    pub scale: f32,
}

/// What phase 27 writes into other subsystems' memory (the screen
/// effects' rows `D`): named seams the driver applies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShakeOutputs {
    /// `D+0x228`, `+0x220`, `+0x224` become 0.
    pub clear_floats: bool,
    /// User `i`'s record and row are reset: the record's `0xa0` bytes and
    /// the row's `0x88` zeroed, then eight `(-1, -1, 1.0)` triples.
    pub reset_users: [bool; USERS],
    /// User `i`'s row words `+0x80` and `+0x84` become 0.
    pub clear_rows: [bool; USERS],
}

/// The guest's divide error: the fade's divisor rounded to 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZeroDivisor;

impl Shake {
    /// Phase 27 (`0x153950`) over the typed records.
    pub fn step(&mut self, inp: &ShakeInputs) -> Result<ShakeOutputs, ZeroDivisor> {
        let mut out = ShakeOutputs::default();
        if self.hold != -1 {
            let since = inp.now.wrapping_sub(self.start) as i32;
            if since > i32::from(self.hold) && self.held == 0 {
                self.hold = -1;
            }
        }
        if self.flags & 1 != 0 {
            if self.count > 0 {
                self.count -= 1;
            } else if self.flags & 2 != 0 {
                self.flags &= !1;
                out.clear_floats = true;
            }
        }
        for i in 0..USERS {
            if !inp.mapped[i] {
                self.users[i] = ShakeUser::default();
                out.reset_users[i] = true;
                continue;
            }
            let n = fistp_f32(f32::from(inp.ticks) * inp.scale);
            if n == 0 {
                return Err(ZeroDivisor);
            }
            let fall = 255 / n;
            let u = &mut self.users[i];
            for b in &mut u.fade {
                if *b != 0 {
                    let left = i32::from(*b).wrapping_sub(fall);
                    *b = if left < 0 { 0 } else { left as u8 };
                }
            }
            if u.byte89 != 0 {
                u.byte89 = u.byte89.wrapping_sub(fall as u8);
            }
            u.bits &= 0xf8;
            for t in &mut u.timers {
                if *t > 0 {
                    *t -= 1;
                }
            }
            if u.hold > 0 {
                u.hold -= 1;
                if u.hold == 0 {
                    u.block = [0; 4];
                    out.clear_rows[i] = true;
                }
            }
        }
        Ok(out)
    }
}

/// One unit recording playback (`0xa0` bytes after its salt at
/// `[0x4f5724]`). The control frame and the decoder's state are the
/// recording version reader's: opaque to the phase and kept whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Playback {
    /// `+2`: two bytes the phase does not use.
    pub head: [u8; 2],
    /// `+4`: the unit's object handle.
    pub unit: u32,
    /// `+8`: frames left; falls by one a frame.
    pub frames: u16,
    /// `+0xa`: bit 0 done, bit 2 the unit's flag to restore, bit 3 delete
    /// the unit, bit 4 hover the vehicle.
    pub flags: u16,
    /// `+0xc`: frames read.
    pub read: u32,
    /// `+0x10`: decoder state.
    pub state_b: u32,
    /// `+0x14`: the decoded control frame (`0x7c` bytes).
    pub control: Box<[u8; 0x7c]>,
    /// `+0x90`: decoder state.
    pub state_a: [u8; 12],
    /// `+0x9c`: the recording version (the reader's index).
    pub version: i16,
    /// `+0x9e`: two bytes the phase does not use.
    pub tail: [u8; 2],
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            head: [0; 2],
            unit: 0,
            frames: 0,
            flags: 0,
            read: 0,
            state_b: 0,
            control: Box::new([0; 0x7c]),
            state_a: [0; 12],
            version: 0,
            tail: [0; 2],
        }
    }
}

impl Record for Playback {
    fn write(&self, w: &mut Writer) {
        w.bytes(&self.head);
        w.u32(self.unit);
        w.u16(self.frames);
        w.u16(self.flags);
        w.u32(self.read);
        w.u32(self.state_b);
        w.bytes(&self.control[..]);
        w.bytes(&self.state_a);
        w.u16(self.version as u16);
        w.bytes(&self.tail);
    }
    fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        let mut head = [0; 2];
        head.copy_from_slice(r.take(2)?);
        let (unit, frames, flags, read, state_b) =
            (r.u32()?, r.u16()?, r.u16()?, r.u32()?, r.u32()?);
        let mut control = Box::new([0; 0x7c]);
        control.copy_from_slice(r.take(0x7c)?);
        let mut state_a = [0; 12];
        state_a.copy_from_slice(r.take(12)?);
        let version = r.u16()? as i16;
        let mut tail = [0; 2];
        tail.copy_from_slice(r.take(2)?);
        Ok(Self {
            head,
            unit,
            frames,
            flags,
            read,
            state_b,
            control,
            state_a,
            version,
            tail,
        })
    }
}

/// What the walk does with an entry (step 2 of the guest body).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    /// The unit is gone: free the entry.
    Gone,
    /// Playing: decode a frame.
    Playing,
    /// Done: the end steps, then free.
    Done,
}

/// The playbacks' pool, its allocation state kept (a handle is state).
pub struct Playbacks {
    pub pool: Pool<Playback>,
}

impl Default for Playbacks {
    fn default() -> Self {
        Self {
            pool: Pool::new(0, 0),
        }
    }
}

impl Playbacks {
    /// The next live entry after slot `after` (-1 to start), in slot
    /// order, against the high water as it is now.
    pub fn next_live(&self, after: i32) -> Option<Handle> {
        let from = u16::try_from(after.wrapping_add(1)).ok()?;
        (u32::from(from)..self.pool.high_water()).find_map(|i| self.pool.handle_at(i as u16))
    }

    /// Step 2: what `h` does, given whether its unit is a live object of
    /// type 0 or 1 with an address (`unit_present`, read at the seam).
    pub fn plan(&self, h: Handle, unit_present: bool) -> Option<Plan> {
        let e = self.pool.get(h)?;
        Some(if !unit_present {
            Plan::Gone
        } else if e.flags & 1 == 0 {
            Plan::Playing
        } else {
            Plan::Done
        })
    }

    /// Step 3, before the reader: one frame less. Returns the reader's
    /// version.
    pub fn begin_frame(&mut self, h: Handle) -> Option<i16> {
        let e = self.pool.get_mut(h)?;
        e.frames = e.frames.wrapping_sub(1);
        Some(e.version)
    }

    /// Step 3, after the reader: one more frame read.
    pub fn count_read(&mut self, h: Handle) {
        if let Some(e) = self.pool.get_mut(h) {
            e.read = e.read.wrapping_add(1);
        }
    }

    /// Step 3, after the control is applied: the reader's answer `decoded`
    /// (`al`) done when 0, playing otherwise.
    pub fn end_frame(&mut self, h: Handle, decoded: u8) {
        if let Some(e) = self.pool.get_mut(h) {
            e.flags = (e.flags & 0xff00)
                | u16::from(if decoded == 0 {
                    (e.flags as u8) | 1
                } else {
                    (e.flags as u8) & 0xfe
                });
        }
    }

    /// Step 4: the unit's bit 0 takes the entry's flag bit 2.
    pub fn unit_flag(&self, h: Handle) -> bool {
        self.pool.get(h).is_some_and(|e| (e.flags >> 2) & 1 != 0)
    }

    /// Step 4: flag bit 3, delete the unit.
    pub fn deletes_unit(&self, h: Handle) -> bool {
        self.pool.get(h).is_some_and(|e| e.flags as u8 & 8 != 0)
    }

    /// Step 4: flag bit 4, hover the vehicle.
    pub fn hovers_unit(&self, h: Handle) -> bool {
        self.pool.get(h).is_some_and(|e| e.flags as u8 & 0x10 != 0)
    }

    /// Step 5: `datum_delete`.
    pub fn free(&mut self, h: Handle) {
        let _ = self.pool.free(h);
    }

    fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.u32(self.pool.capacity());
        let pool = self.pool.encode();
        w.u32(pool.len() as u32);
        w.bytes(&pool);
        w.finish()
    }

    fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        let capacity = r.u32()?;
        let len = r.u32()? as usize;
        let pool = Pool::decode(KIND, capacity, 0, 1, r.take(len)?)?;
        Ok(Self { pool })
    }
}

/// The section: phase 27's records and phase 4's pool.
#[derive(Default)]
pub struct ScreenState {
    pub shake: Shake,
    pub playbacks: Playbacks,
}

impl ScreenState {
    pub const VERSION: u16 = VERSION;

    /// The section's canonical bytes.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        self.shake.write(&mut w);
        w.bytes(&self.playbacks.encode());
        w.finish()
    }

    /// A saved section, checked.
    pub fn decode(version: u16, body: &[u8]) -> Result<Self, RestoreError> {
        if version != VERSION {
            return Err(RestoreError::SectionVersion {
                kind: KIND,
                version,
            });
        }
        let mut r = Reader::new(body);
        let shake = Shake::read(&mut r)?;
        let playbacks = Playbacks::read(&mut r)?;
        r.end(KIND)?;
        Ok(Self { shake, playbacks })
    }
}

/// The state shared between the world (which saves it) and the tick.
pub type Shared = Arc<Mutex<ScreenState>>;

/// The process's screen state.
pub static SCREEN: LazyLock<Shared> = LazyLock::new(Shared::default);

/// The state, whatever a panicked holder left.
pub fn lock(s: &Mutex<ScreenState>) -> MutexGuard<'_, ScreenState> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

/// The world's screen store (`World::attach`).
pub struct ScreenStore(pub Shared);

impl Store for ScreenStore {
    fn kind(&self) -> u16 {
        KIND
    }
    fn version(&self) -> u16 {
        VERSION
    }
    fn encode(&self) -> Vec<u8> {
        lock(&self.0).encode()
    }
    fn decode(&self, version: u16, body: &[u8]) -> Result<Box<dyn Any + Send>, RestoreError> {
        Ok(Box::new(ScreenState::decode(version, body)?))
    }
    fn install(&mut self, state: Box<dyn Any + Send>) {
        if let Ok(s) = state.downcast::<ScreenState>() {
            *lock(&self.0) = *s;
        }
    }
}

#[cfg(test)]
mod tests;
