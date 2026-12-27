//! A weapon's scope as a sight, as its file has it
//! (`content/vr/sights/*.sight.yaml`; docs/extensions/game/vr-head-look.md,
//! "The scope as a sight"). The renderer reads the same file as
//! `native_render::sight::SightSpec`; the fields and the checks are the same.

use serde::{Deserialize, Serialize};

use crate::VrGripFrame;

/// The first and only format.
pub const VR_SIGHT_FORMAT: u32 = 1;

/// The eyepiece: the lens's rear end, where an eye looks in.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VrEyepiece {
    pub from: VrGripFrame,
    /// Its centre, world units in the weapon root's frame.
    pub p: [f32; 3],
    /// The way it looks, from the eye through it to the target.
    pub axis: [f32; 3],
    /// The lens's radius, metres.
    pub radius_m: f32,
}

/// One weapon's sight.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VrSightDoc {
    pub format: u32,
    /// The weapon's tag path, as its grip's.
    pub weapon: String,
    pub eyepiece: VrEyepiece,
    /// How much nearer things look through it.
    pub zoom: f32,
    /// The lens is open with an eye this near, metres.
    pub engage_m: f32,
    /// It is shut with the eye this far, metres.
    pub release_m: f32,
}

impl VrSightDoc {
    /// Why the document cannot be a sight, if it cannot.
    pub fn check(&self) -> Result<(), String> {
        if self.format != VR_SIGHT_FORMAT {
            return Err(format!("format {} is not {VR_SIGHT_FORMAT}", self.format));
        }
        let e = &self.eyepiece;
        if !e.p.iter().chain(&e.axis).all(|v| v.is_finite()) || e.axis.iter().all(|v| v.abs() < 1e-6) {
            return Err("eyepiece.p and eyepiece.axis must be finite, the axis not zero".into());
        }
        for (name, v) in [("eyepiece.radius_m", e.radius_m), ("engage_m", self.engage_m), ("release_m", self.release_m)] {
            if !(v.is_finite() && v > 0.0) {
                return Err(format!("{name} must be a number above 0, not {v}"));
            }
        }
        if self.engage_m >= self.release_m {
            return Err("engage_m is not below release_m".into());
        }
        if !(self.zoom.is_finite() && self.zoom > 1.0) {
            return Err(format!("zoom must be above 1, not {}", self.zoom));
        }
        Ok(())
    }
}
