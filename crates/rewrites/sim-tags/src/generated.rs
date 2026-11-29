//! STAND-IN for the generated module. The lane that wrote it could not run
//! `cargo xtask tags-gen`, so this file holds, by hand and in the
//! generator's shape and names (`tags::rustgen`), only the groups and fields
//! the first read sites use: `weap` and `vehi`, with the object header, the
//! item and unit layers, the seat block and the powered-seat block. Run
//! `cargo xtask tags-gen` to replace it with the full output (`bipd`,
//! `eqip`, `proj` and every field of each); the names below do not change.
//! `generated_file_is_current` fails until then.

#![allow(non_camel_case_types, unused_imports, clippy::all)]

use crate::read::{block, bytes, f32_at, i16_at, i32_at, i8_at, u16_at, u32_at, u8_at};
use crate::{AnyGroup, Decode, Fault, Group, Record, StringId, TagBytes, TagRef};
use std::any::{Any, TypeId};
use std::sync::Arc;

/// The `vehi` group.
#[derive(Clone, Copy, Debug)]
pub struct VehiGroup;
impl Group for VehiGroup {
    const FOURCC: [u8; 4] = [0x76, 0x65, 0x68, 0x69];
}

/// The `weap` group.
#[derive(Clone, Copy, Debug)]
pub struct WeapGroup;
impl Group for WeapGroup {
    const FOURCC: [u8; 4] = [0x77, 0x65, 0x61, 0x70];
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// `+0x0`
    pub obje: Obje,
    /// `+0xbc`
    pub flags: u32,
}

impl Decode for Item {
    const SIZE: u32 = 0x12c;

    #[allow(unused_variables)]
    fn decode(r: &dyn TagBytes, at: u32) -> Result<Self, Fault> {
        let b = bytes(r, at, Self::SIZE)?;
        Ok(Self {
            obje: Obje::decode(r, at + 0x0)?,
            flags: u32_at(&b, 0xbc),
        })
    }
}

impl Record for Item {
    type G = AnyGroup;
}

#[derive(Clone, Debug, PartialEq)]
pub struct Obje {
    /// `+0x2`
    pub flags: u16,
    /// `+0x4`: Sets the bounding sphere radius before object scale is applied.
    pub bounding_radius: f32,
    /// `+0x8`: Locates the centre of the bounding sphere relative to the root node.
    pub bounding_offset: [f32; 3],
    /// `+0x20`: Sets the radius of the object's dynamic lighting volume.
    pub light_volume_radius: f32,
    /// `+0x24`
    pub dynamic_light_sphere_offset: [f32; 3],
}

impl Decode for Obje {
    const SIZE: u32 = 0xbc;

    #[allow(unused_variables)]
    fn decode(r: &dyn TagBytes, at: u32) -> Result<Self, Fault> {
        let b = bytes(r, at, Self::SIZE)?;
        Ok(Self {
            flags: u16_at(&b, 0x2),
            bounding_radius: f32_at(&b, 0x4),
            bounding_offset: std::array::from_fn(|k| f32_at(&b, 0x8 + 4 * k)),
            light_volume_radius: f32_at(&b, 0x20),
            dynamic_light_sphere_offset: std::array::from_fn(|k| f32_at(&b, 0x24 + 4 * k)),
        })
    }
}

impl Record for Obje {
    type G = AnyGroup;
}

#[derive(Clone, Debug, PartialEq)]
pub struct Unit {
    /// `+0x0`
    pub obje: Obje,
    /// `+0xbc`
    pub flags: u32,
    /// `+0xf0`
    pub acceleration_range: [f32; 3],
    /// `+0xfc`: Scales the unit's acceleration for actions.
    pub action_acceleration_scale: f32,
    /// `+0x100`: Scales acceleration when the unit is attached.
    pub attachment_acceleration_scale: f32,
    /// `+0x144`
    pub aiming_velocity_maximum: f32,
    /// `+0x148`
    pub aiming_acceleration_maximum: f32,
    /// `+0x14c`
    pub casual_aiming_modifier: f32,
    /// `+0x150`: Limits the angular speed of the unit's gaze.
    pub look_speed_limit: f32,
    /// `+0x154`: Limits how quickly the unit's gaze can change speed.
    pub look_acceleration_limit: f32,
    /// `+0x1b8`: Lists the power transitions available to the driver.
    pub powered_seats: Vec<UnitPoweredSeats>,
}

impl Decode for Unit {
    const SIZE: u32 = 0x1c8;

    #[allow(unused_variables)]
    fn decode(r: &dyn TagBytes, at: u32) -> Result<Self, Fault> {
        let b = bytes(r, at, Self::SIZE)?;
        Ok(Self {
            obje: Obje::decode(r, at + 0x0)?,
            flags: u32_at(&b, 0xbc),
            acceleration_range: std::array::from_fn(|k| f32_at(&b, 0xf0 + 4 * k)),
            action_acceleration_scale: f32_at(&b, 0xfc),
            attachment_acceleration_scale: f32_at(&b, 0x100),
            aiming_velocity_maximum: f32_at(&b, 0x144),
            aiming_acceleration_maximum: f32_at(&b, 0x148),
            casual_aiming_modifier: f32_at(&b, 0x14c),
            look_speed_limit: f32_at(&b, 0x150),
            look_acceleration_limit: f32_at(&b, 0x154),
            powered_seats: block::<UnitPoweredSeats>(r, &b, 0x1b8)?,
        })
    }
}

impl Record for Unit {
    type G = AnyGroup;
}

#[derive(Clone, Debug, PartialEq)]
pub struct UnitPoweredSeats {
    /// `+0x0`: Sets how long driver power takes to rise.
    pub driver_power_rise_time: f32,
    /// `+0x4`: Sets how long driver power takes to fall.
    pub driver_power_fall_time: f32,
}

impl Decode for UnitPoweredSeats {
    const SIZE: u32 = 0x8;

    #[allow(unused_variables)]
    fn decode(r: &dyn TagBytes, at: u32) -> Result<Self, Fault> {
        let b = bytes(r, at, Self::SIZE)?;
        Ok(Self {
            driver_power_rise_time: f32_at(&b, 0x0),
            driver_power_fall_time: f32_at(&b, 0x4),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Vehi {
    /// `+0x0`
    pub unit: Unit,
    /// `+0x1c8`: Describes the seats available to riders.
    pub seats: Vec<VehiSeats>,
}

impl Decode for Vehi {
    const SIZE: u32 = 0x300;

    #[allow(unused_variables)]
    fn decode(r: &dyn TagBytes, at: u32) -> Result<Self, Fault> {
        let b = bytes(r, at, Self::SIZE)?;
        Ok(Self {
            unit: Unit::decode(r, at + 0x0)?,
            seats: block::<VehiSeats>(r, &b, 0x1c8)?,
        })
    }
}

impl Record for Vehi {
    type G = VehiGroup;
}

#[derive(Clone, Debug, PartialEq)]
pub struct VehiSeats {
    /// `+0x0`
    pub flags: u32,
    /// `+0x8`: Names the model marker occupied by the rider.
    pub seat_marker_name: StringId,
    /// `+0x24`
    pub acceleration_range: [f32; 3],
    /// `+0x30`: Scales acceleration for actions performed from this seat.
    pub seat_action_acceleration_scale: f32,
    /// `+0x34`: Scales acceleration applied to the attached rider.
    pub seat_attachment_acceleration_scale: f32,
}

impl Decode for VehiSeats {
    const SIZE: u32 = 0xb0;

    #[allow(unused_variables)]
    fn decode(r: &dyn TagBytes, at: u32) -> Result<Self, Fault> {
        let b = bytes(r, at, Self::SIZE)?;
        Ok(Self {
            flags: u32_at(&b, 0x0),
            seat_marker_name: StringId(u32_at(&b, 0x8)),
            acceleration_range: std::array::from_fn(|k| f32_at(&b, 0x24 + 4 * k)),
            seat_action_acceleration_scale: f32_at(&b, 0x30),
            seat_attachment_acceleration_scale: f32_at(&b, 0x34),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Weap {
    /// `+0x0`
    pub item: Item,
    /// `+0x12c`
    pub weapon_flags: u32,
}

impl Decode for Weap {
    const SIZE: u32 = 0x31c;

    #[allow(unused_variables)]
    fn decode(r: &dyn TagBytes, at: u32) -> Result<Self, Fault> {
        let b = bytes(r, at, Self::SIZE)?;
        Ok(Self {
            item: Item::decode(r, at + 0x0)?,
            weapon_flags: u32_at(&b, 0x12c),
        })
    }
}

impl Record for Weap {
    type G = WeapGroup;
}

/// The groups a store decodes: 2 of them.
pub const SIM_GROUPS: &[[u8; 4]] = &[[0x76, 0x65, 0x68, 0x69], [0x77, 0x65, 0x61, 0x70]];

/// Decode the tag of `group` at `at`; `None` for a group not generated.
pub fn decode_any(
    group: [u8; 4],
    r: &dyn TagBytes,
    at: u32,
) -> Option<Result<(TypeId, Arc<dyn Any + Send + Sync>), Fault>> {
    if group == <<Vehi as Record>::G as Group>::FOURCC {
        return Some(Vehi::decode(r, at).map(|x| (TypeId::of::<Vehi>(), Arc::new(x) as Arc<dyn Any + Send + Sync>)));
    }
    if group == <<Weap as Record>::G as Group>::FOURCC {
        return Some(Weap::decode(r, at).map(|x| (TypeId::of::<Weap>(), Arc::new(x) as Arc<dyn Any + Send + Sync>)));
    }
    None
}
