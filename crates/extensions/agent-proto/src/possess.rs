//! `unit.*`: possess a unit of the loaded map (the player's input drives
//! it), give the player's own unit back, and capture a unit's control
//! input tick by tick (docs/extensions/agent/agent-api-input.md, "`unit`:
//! possess and capture"; the methods are `agent::possess`). Studio's
//! Cinematics timeline records a possessed actor's take with them
//! (docs/apps/studio/cinematics.md, "Possess and record"). Wire types only.

use serde::{Deserialize, Serialize};

/// `unit.possess`: make a unit the player's ([`PossessParams`]). An act.
pub const POSSESS: &str = "unit.possess";
/// `unit.release`: give the player its own unit back ([`ReleaseParams`]).
/// An act.
pub const RELEASE: &str = "unit.release";
/// `unit.capture.start`: sample a unit's control each tick
/// ([`CaptureStartParams`]). An act.
pub const CAPTURE_START: &str = "unit.capture.start";
/// `unit.capture.stop`: end the capture and answer its samples
/// ([`Capture`]). An act.
pub const CAPTURE_STOP: &str = "unit.capture.stop";
/// `unit.capture.status`: who is possessed and what is being captured
/// ([`Status`]). A read.
pub const CAPTURE_STATUS: &str = "unit.capture.status";

/// Browse nearby actors, including ones without scenario names.
pub const TARGETS: &str = "unit.targets";
/// Perform one ability on the currently controlled actor.
pub const ABILITY: &str = "unit.ability";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ability {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AbilityParams {
    pub id: String,
    /// Reject an action issued against a stale selection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Target {
    pub unit: String,
    pub name: String,
    pub team: i16,
    /// World units from the active player.
    pub distance: f32,
    pub abilities: Vec<Ability>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Targets {
    pub targets: Vec<Target>,
    pub possessed: Option<Possessed>,
    pub abilities: Vec<Ability>,
}

/// The methods above.
pub const ALL: &[&str] = &[TARGETS, ABILITY, POSSESS, RELEASE, CAPTURE_START, CAPTURE_STOP, CAPTURE_STATUS];

/// The most samples one capture keeps (ten minutes at 30 a second); the
/// capture stops itself there.
pub const MAX_SAMPLES: usize = 30 * 60 * 10;

/// `unit.possess`'s params: the unit by its scenario object name or by its
/// object handle, and the player that takes it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PossessParams {
    /// A scenario object name (without case), as a cutscene names its
    /// actors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// An object handle, eight hex digits (`sim.objects`' `id`), when
    /// `name` is absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// `player.<n>`, default `player.0`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<String>,
}

/// `unit.release`'s params.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<String>,
}

/// `unit.capture.start`'s params: the unit captured, by default the one
/// the player possesses (else the player's own).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureStartParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<String>,
}

/// One tick of a unit's control, as the unit holds it after the tick:
/// the fields a recorded animation's events set
/// (`hs::recording_capture` encodes them).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    /// Forward and left throttle (body `+0x1b0`; the third, up, is not
    /// recorded).
    pub throttle: [f32; 2],
    /// The control flags word (body `+0x148`).
    pub flags: u32,
    /// Desired facing, aiming and looking vectors (body `+0x150`,
    /// `+0x15c`, `+0x180`).
    pub facing: [f32; 3],
    pub aiming: [f32; 3],
    pub looking: [f32; 3],
    /// Held and left-hand weapon slots (body `+0x212`, `+0x213`).
    pub weapon: i8,
    pub second_weapon: i8,
}

/// `unit.capture.stop`'s answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Capture {
    /// The unit captured, eight hex digits.
    pub unit: String,
    /// The game tick of the first sample.
    pub first_tick: u64,
    /// One sample a tick, in order; a tick the unit could not be read
    /// repeats the one before.
    pub samples: Vec<Sample>,
    /// Why the capture stopped before it was asked to (the unit died, the
    /// map changed, [`MAX_SAMPLES`]), if it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<String>,
}

/// `unit.capture.status`'s answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    /// The unit a player possesses, eight hex digits, with the player and
    /// its own unit kept for the release.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub possessed: Option<Possessed>,
    /// The unit being captured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capturing: Option<String>,
    /// Samples so far.
    pub samples: usize,
}

/// A possession: `unit.possess`'s answer and part of [`Status`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Possessed {
    pub player: String,
    pub unit: String,
    /// The player's own unit, given back by `unit.release`.
    pub own: String,
    /// The unit's actor (AI) handle, when it has one: it is not detached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
}
