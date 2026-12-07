//! The work attributable to native Vibey lighting on one completed draw.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VibeyPassName {
    #[serde(rename = "vibey.tiles")]
    Tiles,
    #[serde(rename = "vibey.sun_tiles")]
    SunTiles,
    #[serde(rename = "vibey.sun")]
    Sun,
    #[serde(rename = "vibey.marks")]
    Marks,
    #[serde(rename = "vibey.lights")]
    Lights,
}

/// A logical lighting pass. Empty passes do not allocate a timestamp
/// query or occupy a physical pass number for a snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VibeyPass {
    pub name: VibeyPassName,
    pub draws: u32,
    /// Measured GPU interval in nanoseconds, null when unmeasured.
    pub gpu_ns: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VibeyReport {
    pub passes: [VibeyPass; 5],
    pub lights_lit: u32,
    pub lights_shadowed: u32,
    pub lights_over_cap: u32,
    /// Lit game lights the guest did not draw: Vibey's own light passes.
    #[serde(default)]
    pub lights_beyond_guest: u32,
    pub sun_tiles: u32,
    /// Offscreen casters with a receiver draw in this view, summed across views.
    pub sun_tiles_offscreen: u32,
    pub sun_tiles_redrawn: u32,
    pub atlas_halved: u32,
    /// Shadow maps left at the guest's size with retail's comparison.
    #[serde(default)]
    pub tiles_refused: u32,
    /// Cones the renderer shadows itself, one shadow slot each.
    #[serde(default)]
    pub cones_shadowed: u32,
    /// Shadowed lights whose content flag was off.
    #[serde(default)]
    pub cones_flagged_off: u32,
    /// Views whose own flashlight holds a shadow slot.
    #[serde(default)]
    pub flashlight_shadowed: u32,
    /// Lit cones the four shadow slots left unshadowed.
    #[serde(default)]
    pub shadows_over_cap: u32,
    /// Lit lights whose frustum makes no projection.
    #[serde(default)]
    pub cones_refused: u32,
    /// Cone tiles drawn for the shadowed chosen lights in a game frame.
    #[serde(default)]
    pub cones_drawn: u32,
    /// Shadowed chosen lights left undrawn: their cone could not be drawn.
    #[serde(default)]
    pub cones_kept: u32,
}
