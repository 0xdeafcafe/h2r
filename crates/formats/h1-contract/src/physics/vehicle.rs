//! The `vehicle` part: `vehi +0x2f0..+0x3b0`, the type and movement words
//! of Halo 1's vehicle block. The four references after them (suspension
//! and crash sounds, material effects, effect) are converted, not kept.
//!
//! Offsets below count from the part's start; each names its `vehi`
//! offset. The type word picks the type control through the jump table at
//! `0x39cf8` in the vehicle update `0x39450` (**E**).

use super::{Error, Result, Words};

/// The part's name in errors.
pub const PART: &str = "vehicle";
/// Where the part starts in `vehi`.
pub const START: usize = 0x2f0;
/// Where it ends.
pub const END: usize = 0x3b0;
/// Its bytes.
pub const LEN: usize = END - START;

/// `vehi +0x2f0`, `u32`.
pub const FLAGS: usize = 0x00;
/// `vehi +0x2f4`, `u16`: [`Type`].
pub const TYPE: usize = 0x04;
/// `vehi +0x2f8`, `f32`.
pub const MAXIMUM_FORWARD_SPEED: usize = 0x08;
/// `vehi +0x2fc`, `f32`.
pub const MAXIMUM_REVERSE_SPEED: usize = 0x0c;
/// `vehi +0x300`, `f32`.
pub const SPEED_ACCELERATION: usize = 0x10;
/// `vehi +0x304`, `f32`.
pub const SPEED_DECELERATION: usize = 0x14;
/// `vehi +0x308`, `f32`.
pub const MAXIMUM_LEFT_TURN: usize = 0x18;
/// `vehi +0x30c`, `f32`.
pub const MAXIMUM_RIGHT_TURN: usize = 0x1c;
/// `vehi +0x310`, `f32`.
pub const WHEEL_CIRCUMFERENCE: usize = 0x20;
/// `vehi +0x314`, `f32`.
pub const TURN_RATE: usize = 0x24;
/// `vehi +0x318`, `f32`.
pub const BLUR_SPEED: usize = 0x28;
/// `vehi +0x31c`, `u16[4]`: the A to D function inputs.
pub const FUNCTION_INPUTS: usize = 0x2c;
/// `vehi +0x330`, `f32`.
pub const MAXIMUM_LEFT_SLIDE: usize = 0x40;
/// `vehi +0x334`, `f32`.
pub const MAXIMUM_RIGHT_SLIDE: usize = 0x44;
/// `vehi +0x338`, `f32`.
pub const SLIDE_ACCELERATION: usize = 0x48;
/// `vehi +0x33c`, `f32`.
pub const SLIDE_DECELERATION: usize = 0x4c;
/// `vehi +0x340`, `f32`.
pub const MINIMUM_FLIPPING_ANGULAR_VELOCITY: usize = 0x50;
/// `vehi +0x344`, `f32`.
pub const MAXIMUM_FLIPPING_ANGULAR_VELOCITY: usize = 0x54;
/// `vehi +0x360`, `f32`.
pub const FIXED_GUN_YAW: usize = 0x70;
/// `vehi +0x364`, `f32`.
pub const FIXED_GUN_PITCH: usize = 0x74;
/// `vehi +0x380`: ten AI words (sideslip distance, destination radius,
/// avoidance distance, pathfinding radius, charge repeat timeout, strafing
/// abort range, oversteering bounds, steering maximum, throttle maximum,
/// move position time), to `+0x3ac`.
pub const AI: usize = 0x90;

/// Halo 1's vehicle types: the targets of the jump table at `0x39cf8`
/// (**E**), in the tag definition's order. The names are the tag
/// definition's (**S** until the census note confirms them).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Type {
    /// 0, tread (human tank): `0x392e0`.
    Tread,
    /// 1, wheeled (human jeep): `0x391c0`.
    Wheeled,
    /// 2, boat: `0x38e90`.
    Boat,
    /// 3, plane: `0x38ac0`.
    Plane,
    /// 4, hover (alien scout): `0x37ff0`.
    Hover,
    /// 5, flying (alien fighter): `0x37f80`.
    Flying,
    /// 6, turret: no type control, `0x84d40` with no powered points.
    Turret,
}

impl Type {
    /// The type of a word, `None` past 6.
    pub fn from_word(w: u16) -> Option<Type> {
        Some(match w {
            0 => Type::Tread,
            1 => Type::Wheeled,
            2 => Type::Boat,
            3 => Type::Plane,
            4 => Type::Hover,
            5 => Type::Flying,
            6 => Type::Turret,
            _ => return None,
        })
    }

    /// The word.
    pub fn word(self) -> u16 {
        self as u16
    }
}

/// The `vehicle` part, read.
#[derive(Clone, Debug, PartialEq)]
pub struct Vehicle {
    pub flags: u32,
    pub kind: Type,
    pub maximum_forward_speed: f32,
    pub maximum_reverse_speed: f32,
    pub speed_acceleration: f32,
    pub speed_deceleration: f32,
    pub maximum_left_turn: f32,
    pub maximum_right_turn: f32,
    pub wheel_circumference: f32,
    pub turn_rate: f32,
    pub blur_speed: f32,
    pub function_inputs: [u16; 4],
    pub maximum_left_slide: f32,
    pub maximum_right_slide: f32,
    pub slide_acceleration: f32,
    pub slide_deceleration: f32,
    pub minimum_flipping_angular_velocity: f32,
    pub maximum_flipping_angular_velocity: f32,
    pub fixed_gun_yaw: f32,
    pub fixed_gun_pitch: f32,
}

impl Vehicle {
    /// Reads the part. A type word past 6 is [`Error::UnknownType`].
    pub fn read(d: &[u8]) -> Result<Self> {
        if d.len() != LEN {
            return Err(if d.len() < LEN {
                Error::TooShort { part: PART, len: d.len(), need: LEN }
            } else {
                Error::TooLong { part: PART, len: d.len(), need: LEN }
            });
        }
        let w = Words(d);
        let word = w.u16(TYPE);
        let kind = Type::from_word(word).ok_or(Error::UnknownType { word })?;
        Ok(Vehicle {
            flags: w.u32(FLAGS),
            kind,
            maximum_forward_speed: w.f32(MAXIMUM_FORWARD_SPEED),
            maximum_reverse_speed: w.f32(MAXIMUM_REVERSE_SPEED),
            speed_acceleration: w.f32(SPEED_ACCELERATION),
            speed_deceleration: w.f32(SPEED_DECELERATION),
            maximum_left_turn: w.f32(MAXIMUM_LEFT_TURN),
            maximum_right_turn: w.f32(MAXIMUM_RIGHT_TURN),
            wheel_circumference: w.f32(WHEEL_CIRCUMFERENCE),
            turn_rate: w.f32(TURN_RATE),
            blur_speed: w.f32(BLUR_SPEED),
            function_inputs: std::array::from_fn(|i| w.u16(FUNCTION_INPUTS + 2 * i)),
            maximum_left_slide: w.f32(MAXIMUM_LEFT_SLIDE),
            maximum_right_slide: w.f32(MAXIMUM_RIGHT_SLIDE),
            slide_acceleration: w.f32(SLIDE_ACCELERATION),
            slide_deceleration: w.f32(SLIDE_DECELERATION),
            minimum_flipping_angular_velocity: w.f32(MINIMUM_FLIPPING_ANGULAR_VELOCITY),
            maximum_flipping_angular_velocity: w.f32(MAXIMUM_FLIPPING_ANGULAR_VELOCITY),
            fixed_gun_yaw: w.f32(FIXED_GUN_YAW),
            fixed_gun_pitch: w.f32(FIXED_GUN_PITCH),
        })
    }
}

/// The part from a `vehi` tag's data.
pub fn part(tag: &[u8]) -> Result<Vec<u8>> {
    tag.get(START..END)
        .map(<[u8]>::to_vec)
        .ok_or(Error::TooShort { part: PART, len: tag.len(), need: END })
}
