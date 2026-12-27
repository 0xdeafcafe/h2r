//! Whether an object has a place on the pathfinding surface right now.

use crate::l2::NONE;

pub const BIPED: i8 = 0;
pub const VEHICLE: i8 = 0xc;
/// The vehicle state in which its flag can rule it out.
pub const FLAGGED_VEHICLE_STATE: u8 = 1;
/// The vehicle flag that rules it out in that state.
pub const VEHICLE_RULED_OUT: u8 = 0x80;

/// The object facts the question needs, each read only when it is needed.
/// Every fact but `carrier` is asked of the root of the carrier chain.
pub trait PathfindingObjects {
    type Error;

    /// What carries the object, [`NONE`] at the root.
    fn carrier(&mut self, object: u32) -> Result<u32, Self::Error>;
    fn kind(&mut self, root: u32) -> Result<i8, Self::Error>;
    /// The pathfinding location the biped keeps, [`NONE`] without one.
    fn biped_location(&mut self, root: u32) -> Result<u32, Self::Error>;
    /// The tick the biped was last placed on.
    fn biped_stamp(&mut self, root: u32) -> Result<u32, Self::Error>;
    /// The tick now, asked after the stamp.
    fn tick(&mut self) -> Result<u32, Self::Error>;
    fn vehicle_state(&mut self, root: u32) -> Result<u8, Self::Error>;
    fn vehicle_flags(&mut self, root: u32) -> Result<u8, Self::Error>;
}

/// A carried object answers as the object at the root of its carriers.
/// Kinds other than bipeds and vehicles have no immediate place.
pub fn has_immediate_place<O: PathfindingObjects>(
    objects: &mut O,
    object: u32,
) -> Result<bool, O::Error> {
    let mut root = NONE;
    let mut next = object;
    while next != NONE {
        root = next;
        next = objects.carrier(next)?;
    }
    match objects.kind(root)? {
        BIPED => Ok(objects.biped_location(root)? != NONE
            || objects.biped_stamp(root)? == objects.tick()?),
        VEHICLE => Ok(objects.vehicle_state(root)? != FLAGGED_VEHICLE_STATE
            || objects.vehicle_flags(root)? & VEHICLE_RULED_OUT == 0),
        _ => Ok(false),
    }
}
