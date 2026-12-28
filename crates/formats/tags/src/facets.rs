//! Facet readers and makers a game registers, in neutral terms
//! (docs/dev/cross-game-data.md, "`vehicle.drive`").
//!
//! The level build (`workspace::sandbox_source`) fills `vehicle.drive` in
//! either direction between Halo 2's drive fields and a model that keeps
//! its own drive record:
//!
//! | Registered | Answers | For |
//! |---|---|---|
//! | [`DriveReader`] | a vehicle's own drive points and mass, from its model's own record | a vehicle of that model under another gameplay: Halo 2's drive refitted onto its points |
//! | [`DriveMaker`] | the model's own record for a vehicle that has none, from its Halo 2 ground points and a donor of the model | a Halo 2-form vehicle under that model's gameplay |
//!
//! Each is keyed by a movement model word (the sandbox files' `movement`),
//! so nothing here or in the build names a game. A game registers both at
//! start ([`register_drive`], [`register_drive_maker`]).

use std::sync::RwLock;

use crate::repo::{LooseTag, Result, TagKey};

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

/// One point a vehicle touches the ground or lifts at, in the object's space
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
    /// It holds the vehicle up (a hover or lift point) rather than
    /// touching the ground.
    pub lifts: bool,
}

/// One suspension animation of a vehicle's own animation graph, in the
/// graph's order (the order its suspension weights are kept in): the
/// point whose distance to the ground drives it, and that distance at full
/// extension and at full compression (world units below the point,
/// positive).
#[derive(Clone, Debug, PartialEq)]
pub struct DriveSuspension {
    /// An index into [`OwnDrive::points`].
    pub point: usize,
    pub extension: f32,
    pub compression: f32,
}

/// What a vehicle carries of its own drive.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnDrive {
    pub kind: DriveKind,
    /// Its total mass.
    pub mass: f32,
    /// Its ground points, in its own order.
    pub points: Vec<DrivePoint>,
    /// The name of its model's node 0, which the points are placed against
    /// (empty when not known).
    pub root_node: String,
    /// Its graph's suspension animations (empty when it has none).
    pub suspension: Vec<DriveSuspension>,
    /// Its wheels' circumference, the length a wheel's spin turns over
    /// once (0 when it has none).
    pub wheel_circumference: f32,
    /// Its points are its physics bodies' spheres, not contact points (a
    /// flier with none of its own): a maker lays the donor's points out in
    /// them instead.
    pub bodies: bool,
}

/// Reads a tag through the build's source.
pub type ReadTag<'a> = dyn FnMut(&TagKey) -> Result<Option<LooseTag>> + 'a;

/// A model's reader of its vehicles' own drive.
pub trait DriveReader: Send + Sync {
    /// The movement model word whose vehicles it reads (`halo1`).
    fn model(&self) -> &'static str;
    /// The own drive of `vehicle`, reading any tag it names through
    /// `read`; `None` when the vehicle carries none (no physics of its own).
    fn read(&self, vehicle: &LooseTag, read: &mut ReadTag<'_>) -> std::result::Result<Option<OwnDrive>, String>;
}

/// A model's maker of its own drive record for a vehicle that has none.
pub trait DriveMaker: Send + Sync {
    /// The movement model word it makes records for (`halo1`).
    fn model(&self) -> &'static str;
    /// Also prepare this model for a rules override, on every reachable
    /// unit. Models which use only the selected sandbox need no extra data.
    fn prepare_for_override(&self) -> bool { false }

    /// The donor type for a vehicle with no shipped counterpart.
    fn tuning(&self, kind: DriveKind) -> DriveKind { kind }

    /// Secondary tuning if the primary donor was not imported.
    fn alternative(&self, _kind: DriveKind) -> Option<DriveKind> { None }

    /// Whether this definition already names a usable movement record.
    fn ready(&self, _unit: &LooseTag, _read: &mut ReadTag<'_>) -> std::result::Result<bool, String> {
        Ok(false)
    }

    /// A mark in an already assembled root. A built root can still have
    /// its datum in a fixup, so inspect the mark independently of the ID.
    fn marked(&self, _root: &[u8]) -> bool { false }

    /// The two-word link (mark offset and target tag) a package build
    /// installs in an already compiled unit, preserving its other fixups.
    fn binding(&self, _unit: &LooseTag) -> Option<(u32, TagKey)> { None }

    /// Share a donor's complete movement record when the object has no
    /// points to refit, or the match needs a player record on another body.
    fn share(&self, _unit: &mut LooseTag, _donor: &LooseTag, _read: &mut ReadTag<'_>) -> std::result::Result<(), String> {
        Err("the movement maker cannot share a record".into())
    }

    /// The record for `vehicle` (whose own ground points and mass are
    /// `own`), its tuning from `donor`, a vehicle of the model: the tags
    /// to add to the build. It marks `vehicle` as naming them.
    fn make(
        &self,
        vehicle: &mut LooseTag,
        own: &OwnDrive,
        donor: &LooseTag,
        read: &mut ReadTag<'_>,
    ) -> std::result::Result<Vec<LooseTag>, String>;
}

static DRIVES: RwLock<Vec<&'static dyn DriveReader>> = RwLock::new(Vec::new());
static MAKERS: RwLock<Vec<&'static dyn DriveMaker>> = RwLock::new(Vec::new());

/// Adds `reader` to the registry; one already registered for its model is
/// kept.
pub fn register_drive(reader: &'static dyn DriveReader) {
    let mut all = DRIVES.write().unwrap_or_else(|e| e.into_inner());
    if !all.iter().any(|r| r.model() == reader.model()) {
        all.push(reader);
    }
}

/// Adds `maker` to the registry; one already registered for its model is
/// kept.
pub fn register_drive_maker(maker: &'static dyn DriveMaker) {
    let mut all = MAKERS.write().unwrap_or_else(|e| e.into_inner());
    if !all.iter().any(|m| m.model() == maker.model()) {
        all.push(maker);
    }
}

/// The registered readers and makers.
#[derive(Clone, Default)]
pub struct Drives {
    pub readers: Vec<&'static dyn DriveReader>,
    pub makers: Vec<&'static dyn DriveMaker>,
}

impl Drives {
    /// The reader for model `word`.
    pub fn reader(&self, word: &str) -> Option<&'static dyn DriveReader> {
        self.readers.iter().copied().find(|r| r.model() == word)
    }

    /// The maker for model `word`.
    pub fn maker(&self, word: &str) -> Option<&'static dyn DriveMaker> {
        self.makers.iter().copied().find(|m| m.model() == word)
    }
}

/// What the process has registered.
pub fn drives() -> Drives {
    Drives {
        readers: DRIVES.read().unwrap_or_else(|e| e.into_inner()).clone(),
        makers: MAKERS.read().unwrap_or_else(|e| e.into_inner()).clone(),
    }
}
