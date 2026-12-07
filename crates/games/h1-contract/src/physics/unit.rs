//! The `unit` part: `+0x17c..+0x2f0`, the unit block of a `vehi` or
//! `bipd`. Its three references are cleared to null and its six blocks
//! keep their counts only: the converter converts what they hold, and the
//! seats keep Halo 1's order in the converted tag, so the seat count here
//! pairs a rider with its seat.
//!
//! Offsets below count from the part's start; each names its tag offset.

use super::{Error, Result, Words, clear_blocks, clear_refs, count};

/// The part's name in errors.
pub const PART: &str = "unit";
/// Where the part starts in the tag.
pub const START: usize = 0x17c;
/// Where it ends.
pub const END: usize = 0x2f0;
/// Its bytes.
pub const LEN: usize = END - START;

/// `+0x17c`, `u32`.
pub const FLAGS: usize = 0x00;
/// `+0x188`, the integrated light toggle reference.
pub const LIGHT_TOGGLE: usize = 0x0c;
/// `+0x1e8`, `f32`.
pub const PITCH_AUTO_LEVEL: usize = 0x6c;
/// `+0x1ec`, `f32[2]`.
pub const PITCH_RANGE: usize = 0x70;
/// `+0x1f4`, the camera tracks block.
pub const CAMERA_TRACKS: usize = 0x78;
/// `+0x200`, `f32[3]`: the seat acceleration scale.
pub const ACCELERATION_SCALE: usize = 0x84;
/// `+0x24c`, the spawned actor reference.
pub const SPAWNED_ACTOR: usize = 0xd0;
/// `+0x264`, `f32`.
pub const AIMING_VELOCITY_MAXIMUM: usize = 0xe8;
/// `+0x268`, `f32`.
pub const AIMING_ACCELERATION_MAXIMUM: usize = 0xec;
/// `+0x26c`, `f32`.
pub const CASUAL_AIMING_MODIFIER: usize = 0xf0;
/// `+0x270`, `f32`.
pub const LOOKING_VELOCITY_MAXIMUM: usize = 0xf4;
/// `+0x274`, `f32`.
pub const LOOKING_ACCELERATION_MAXIMUM: usize = 0xf8;
/// `+0x288`, the melee damage reference.
pub const MELEE_DAMAGE: usize = 0x10c;
/// `+0x2a8`, the HUD interfaces block.
pub const HUD_INTERFACES: usize = 0x12c;
/// `+0x2b4`, the dialogue variants block.
pub const DIALOGUE_VARIANTS: usize = 0x138;
/// `+0x2c0`, `f32`: the grenade's launch speed, world units a second
/// (`0x40513`: times a tick, along the aim).
pub const GRENADE_VELOCITY: usize = 0x144;
/// `+0x2cc`, the powered seats block.
pub const POWERED_SEATS: usize = 0x150;
/// `+0x2d8`, the weapons block.
pub const WEAPONS: usize = 0x15c;
/// `+0x2e4`, the seats block.
pub const SEATS: usize = 0x168;

/// The references the part clears.
pub const REFS: [usize; 3] = [LIGHT_TOGGLE, SPAWNED_ACTOR, MELEE_DAMAGE];
/// The blocks whose counts the part keeps.
pub const BLOCKS: [usize; 6] = [CAMERA_TRACKS, HUD_INTERFACES, DIALOGUE_VARIANTS, POWERED_SEATS, WEAPONS, SEATS];

/// The `unit` part, read.
#[derive(Clone, Debug, PartialEq)]
pub struct Unit {
    pub flags: u32,
    pub pitch_auto_level: f32,
    pub pitch_range: [f32; 2],
    pub acceleration_scale: [f32; 3],
    pub aiming_velocity_maximum: f32,
    pub aiming_acceleration_maximum: f32,
    pub casual_aiming_modifier: f32,
    pub looking_velocity_maximum: f32,
    pub looking_acceleration_maximum: f32,
    pub powered_seats: usize,
    pub seats: usize,
    root: Vec<u8>,
}

impl Unit {
    /// Reads the part.
    pub fn read(d: &[u8]) -> Result<Self> {
        if d.len() != LEN {
            return Err(if d.len() < LEN {
                Error::TooShort { part: PART, len: d.len(), need: LEN }
            } else {
                Error::TooLong { part: PART, len: d.len(), need: LEN }
            });
        }
        let w = Words(d);
        Ok(Unit {
            flags: w.u32(FLAGS),
            pitch_auto_level: w.f32(PITCH_AUTO_LEVEL),
            pitch_range: [w.f32(PITCH_RANGE), w.f32(PITCH_RANGE + 4)],
            acceleration_scale: w.vec3(ACCELERATION_SCALE),
            aiming_velocity_maximum: w.f32(AIMING_VELOCITY_MAXIMUM),
            aiming_acceleration_maximum: w.f32(AIMING_ACCELERATION_MAXIMUM),
            casual_aiming_modifier: w.f32(CASUAL_AIMING_MODIFIER),
            looking_velocity_maximum: w.f32(LOOKING_VELOCITY_MAXIMUM),
            looking_acceleration_maximum: w.f32(LOOKING_ACCELERATION_MAXIMUM),
            powered_seats: count(d, POWERED_SEATS),
            seats: count(d, SEATS),
            root: d.to_vec(),
        })
    }

    /// The `f32` at part offset `at`.
    pub fn word(&self, at: usize) -> Option<f32> {
        self.root.get(at..at + 4).map(|b| f32::from_le_bytes(b.try_into().expect("4 bytes")))
    }
}

/// The part from a `vehi` or `bipd` tag's data.
pub fn part(tag: &[u8]) -> Result<Vec<u8>> {
    let mut d = tag.get(START..END).ok_or(Error::TooShort { part: PART, len: tag.len(), need: END })?.to_vec();
    clear_refs(&mut d, &REFS);
    clear_blocks(&mut d, &BLOCKS);
    Ok(d)
}
