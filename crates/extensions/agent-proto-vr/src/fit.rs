//! `vr.fit`: a hold moved by the player's own hands, with the headset on
//! (docs/extensions/game/vr-head-look.md, "Editing the grip live").
//!
//! While it is on, the left controller's trigger takes the gun and moves it
//! in the right hand, X puts the left hand's place on the gun where the left
//! hand is, and Y takes the last step back. The game moves the right hand's
//! contact itself, as `vr.grip.set` does; it keeps no steps, so all three are
//! told to the client, which has the history and the files.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VrFitParams {
    /// Whether the left hand fits. It ends by itself
    /// [`VrFitParams::LAPSES_S`] after the last call that has it on, so a
    /// client that goes away leaves the player the buttons.
    pub on: bool,
    /// The `at` of the last answer: only what was done after it is told.
    /// Without it nothing is, and `at` is where to begin.
    pub since: Option<u64>,
}

impl VrFitParams {
    pub const LAPSES_S: u64 = 3;
}

/// What the player did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VrFitDid {
    /// The gun was moved in the right hand: `at` is its new contact, which
    /// the game draws already.
    Right,
    /// The left hand's place was put at `at`. The game takes it from the
    /// package at a level load, so nothing moves yet.
    Left,
    /// The last step is to be taken back.
    Undo,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VrFitEdit {
    pub n: u64,
    pub did: VrFitDid,
    /// The weapon's tag path, empty for an undo.
    pub weapon: String,
    /// In the frame of the weapon's root, world units, as `vr.grip` has it.
    pub at: [f32; 3],
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrFitReply {
    pub on: bool,
    /// The left hand has the gun at this moment.
    pub moving: bool,
    /// The number of the last edit.
    pub at: u64,
    pub edits: Vec<VrFitEdit>,
    /// Why the last move was not taken.
    pub trouble: Option<String>,
}
