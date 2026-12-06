//! The state a Halo 3 weapon carries from tick to tick
//! (docs/games/h3/weapon-sim.md, "The trigger arms"), and its fixed
//! little-endian layout in the world's `H3` section.
//!
//! Halo 3's trigger record is its own: a state byte at `+0`, a hold counter
//! at `+1`, a minimum-hold byte at `+2`, the countdown halfword at `+4`
//! (Halo 2's is a word at `+2`) and the flag halfword at `+6` (Halo 2's is
//! a word at `+4`); the effect handle at `+8` stays in the Halo 2 body the
//! step's host holds ([`sim_objects::weapon_steps::Cmd`]). The weapon-wide
//! bytes are the weapon body's `+0x178..+0x17c` and the charge amount at
//! `+0x190`. All read from `0x820fe428` and its callees
//! ([the note](../../../../docs/games/h3/notes/2026-12-06-h3-weapons-slice-4.md)).

use sim_world::{Reader, RestoreError, Writer};

/// The most triggers a weapon's record keeps (Halo 3's weapons have one or
/// two).
pub const MAX_TRIGGERS: usize = 8;

/// The trigger flag bits (the halfword at `+6`).
pub mod bits {
    /// A fresh press is needed: set on release, cleared when the barrel or
    /// the charge starts.
    pub const REARM: u16 = 0x0001;
    /// A lock-on press is armed (arm 5): the grace countdown is running.
    pub const LOCK_PRESSED: u16 = 0x0100;
    /// The lock-on grace countdown was started on this press (arm 5).
    pub const LOCK_GRACE: u16 = 0x0200;
    /// The first and second owner shots of a latch-autofire trigger.
    pub const FIRST_SHOT: u16 = 0x0008;
    pub const SECOND_SHOT: u16 = 0x0010;
    /// The barrel is spewing under held input.
    pub const SPEWING: u16 = 0x0020;
    /// Set when a charge began on a held input (name S): the ramp does not
    /// discharge it at a full charge, and a release resets it without a shot.
    pub const HELD_CHARGE: u16 = 0x0040;
    /// The input reads as pressed whatever the weapon's inputs say.
    pub const FORCE_DOWN: u16 = 0x0080;
}

/// The trigger states (the byte at `+0`).
pub mod states {
    pub const IDLE: u8 = 0;
    pub const CHARGING: u8 = 1;
    pub const CHARGED: u8 = 2;
    /// The post-discharge spew: nothing in the loop leaves it (the switch
    /// has no case 4).
    pub const SPEW: u8 = 4;
    /// Lock-on: the trigger tracks (set by the `track` action, `0x8234e498`),
    /// until a lock is held.
    pub const TRACKING: u8 = 3;
    /// Lock-on: a target is being acquired, the countdown the acquire time
    /// (`0x8234e608`).
    pub const ACQUIRING: u8 = 5;
    /// Lock-on: the target is locked, the countdown the hold time
    /// (`0x8234e510`).
    pub const LOCKED: u8 = 6;
    /// Shares state 3's code; nothing in the weapon update sets it.
    pub const SEVEN: u8 = 7;
}

/// One trigger's record.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TriggerRec {
    /// `+0`.
    pub state: u8,
    /// `+1`: the lock-on hold counter, counted down by the lock states.
    pub hold: u8,
    /// `+2`: the minimum hold of a spewing trigger, counted down.
    pub min_hold: u8,
    /// `+4`: the countdown, in ticks.
    pub countdown: i16,
    /// `+6`: the flag bits ([`bits`]).
    pub flags: u16,
}

/// One Halo 3 weapon's state: its triggers and the weapon-wide bytes the
/// trigger loop reads and writes.
#[derive(Clone, Debug, PartialEq)]
pub struct WeaponState {
    /// The object's salted handle.
    pub handle: u32,
    /// The charge amount, 0 to 1 (body `+0x190`).
    pub charge: f32,
    /// The owner's press count this tick (`+0x178`), read and then cleared
    /// by the autofire input.
    pub shots: u8,
    /// The count the last tick ended with (`+0x179`).
    pub prev: u8,
    /// The count at the last edge (`+0x17a`).
    pub edge: u8,
    /// The autofire phase (`+0x17b`): 0 none, 1 rising, -1 (`0xff`) falling.
    pub phase: i8,
    /// The autofire's idle counter (`+0x17c`), a signed byte.
    pub idle: i8,
    /// The locked target's handle (`+0x1a4`), [`NO_LOCK`] for none.
    pub lock: u32,
    /// The model marker the lock sits on (`+0x17e`).
    pub marker: u8,
    pub triggers: Vec<TriggerRec>,
}

/// No locked target (a handle of -1).
pub const NO_LOCK: u32 = 0xffff_ffff;

impl Default for WeaponState {
    fn default() -> Self {
        WeaponState {
            handle: 0,
            charge: 0.0,
            shots: 0,
            prev: 0,
            edge: 0,
            phase: 0,
            idle: 0,
            lock: NO_LOCK,
            marker: 0,
            triggers: Vec::new(),
        }
    }
}

impl WeaponState {
    /// A weapon at rest with `triggers` triggers.
    pub fn new(handle: u32, triggers: usize) -> Self {
        WeaponState { handle, triggers: vec![TriggerRec::default(); triggers.min(MAX_TRIGGERS)], ..Self::default() }
    }

    pub(crate) fn write(&self, w: &mut Writer) {
        w.u32(self.handle);
        w.u32(self.charge.to_bits());
        w.u8(self.shots);
        w.u8(self.prev);
        w.u8(self.edge);
        w.u8(self.phase as u8);
        w.u8(self.idle as u8);
        w.u32(self.lock);
        w.u8(self.marker);
        w.u8(self.triggers.len() as u8);
        for t in &self.triggers {
            w.u8(t.state);
            w.u8(t.hold);
            w.u8(t.min_hold);
            w.u16(t.countdown as u16);
            w.u16(t.flags);
        }
    }

    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        let corrupt = |what| RestoreError::Corrupt { kind: crate::store::KIND, what };
        let handle = r.u32()?;
        let charge = f32::from_bits(r.u32()?);
        let (shots, prev, edge) = (r.u8()?, r.u8()?, r.u8()?);
        let (phase, idle) = (r.u8()? as i8, r.u8()? as i8);
        let (lock, marker) = (r.u32()?, r.u8()?);
        let n = usize::from(r.u8()?);
        if n > MAX_TRIGGERS {
            return Err(corrupt("a weapon with too many triggers"));
        }
        if !(0.0..=1.0).contains(&charge) {
            return Err(corrupt("a charge outside 0 to 1"));
        }
        let mut triggers = Vec::with_capacity(n);
        for _ in 0..n {
            triggers.push(TriggerRec {
                state: r.u8()?,
                hold: r.u8()?,
                min_hold: r.u8()?,
                countdown: r.u16()? as i16,
                flags: r.u16()?,
            });
        }
        Ok(WeaponState { handle, charge, shots, prev, edge, phase, idle, lock, marker, triggers })
    }
}
