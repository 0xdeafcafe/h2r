//! Facet readers a game registers, in neutral terms
//! (docs/dev/cross-game-data.md, "How a converter fills it").
//!
//! The level build (`workspace::sandbox_source`) asks a registered reader
//! for what a converted object carries of its own: [`DriveReader`] gives a
//! vehicle's own drive points and mass for `vehicle.drive`, which the build
//! refits a donor's Halo 2 drive onto. A game registers its reader at start
//! ([`register_drive`]); a reader claims the tags of its source format, so
//! nothing here names a game.

use std::sync::RwLock;

use crate::repo::{LooseTag, Result, TagFormat, TagKey};

/// A vehicle's type of drive, in the order both Halo 1's type word and
/// Halo 2's `vehicle_type` (`vehi +0x1f0`) number them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DriveKind {
    /// 0: treads (a tank).
    Tread,
    /// 1: wheels (a jeep).
    Wheeled,
    /// 2: a boat.
    Boat,
    /// 3: a plane (a dropship).
    Plane,
    /// 4: hover points.
    Hover,
    /// 5: flight.
    Flying,
    /// 6: a turret.
    Turret,
}

impl DriveKind {
    /// The type word.
    pub fn word(self) -> u16 {
        self as u16
    }

    /// The kind of type word `w`; `None` past 6.
    pub fn from_word(w: u16) -> Option<DriveKind> {
        Some(match w {
            0 => DriveKind::Tread,
            1 => DriveKind::Wheeled,
            2 => DriveKind::Boat,
            3 => DriveKind::Plane,
            4 => DriveKind::Hover,
            5 => DriveKind::Flying,
            6 => DriveKind::Turret,
            _ => return None,
        })
    }
}

/// One point a vehicle touches the ground at, in the object's space
/// (world units, the object's forward `+x`, left `+y`, up `+z`).
#[derive(Clone, Debug, PartialEq)]
pub struct DrivePoint {
    /// The point's own name (for errors and reports).
    pub name: String,
    pub position: [f32; 3],
    /// The point's frame: forward and up (not necessarily unit length).
    pub forward: [f32; 3],
    pub up: [f32; 3],
    pub radius: f32,
    /// The engine drives it.
    pub powered: bool,
    /// The steering turns it.
    pub steers: bool,
}

/// What a vehicle carries of its own drive.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnDrive {
    pub kind: DriveKind,
    /// Its total mass.
    pub mass: f32,
    /// Its ground points, in its own order.
    pub points: Vec<DrivePoint>,
}

/// A game's reader of its converted vehicles' own drive.
pub trait DriveReader: Send + Sync {
    /// Whether it reads vehicles of `format`.
    fn claims(&self, format: TagFormat) -> bool;
    /// The own drive of `vehicle` (a `vehi` of a claimed format), reading
    /// any tag it names through `read`; `None` when the vehicle carries
    /// none (no physics of its own).
    fn read(
        &self,
        vehicle: &LooseTag,
        read: &mut dyn FnMut(&TagKey) -> Result<Option<LooseTag>>,
    ) -> std::result::Result<Option<OwnDrive>, String>;
}

static DRIVES: RwLock<Vec<&'static dyn DriveReader>> = RwLock::new(Vec::new());

/// Adds `reader` to the registry; registering the same reader twice
/// keeps one.
pub fn register_drive(reader: &'static dyn DriveReader) {
    let mut all = DRIVES.write().unwrap_or_else(|e| e.into_inner());
    if !all.iter().any(|r| std::ptr::addr_eq(*r, reader)) {
        all.push(reader);
    }
}

/// The registered drive readers, in registration order.
pub fn drive_readers() -> Vec<&'static dyn DriveReader> {
    DRIVES.read().unwrap_or_else(|e| e.into_inner()).clone()
}
