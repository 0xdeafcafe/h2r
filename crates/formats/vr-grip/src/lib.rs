//! `vr.grip`, `vr.grip.set` and `vr.grip.reset`: the live edit of the grip the
//! right hand holds the equipped weapon by, and the `vr-grip` content item
//! the edit saves to (docs/extensions/game/vr-head-look.md, "Editing the grip
//! live"; docs/extensions/agent/agent-api-input.md, "vr.grip").
//!
//! Lengths are world units (10 ft), in the frame of the weapon's root node,
//! the same unit and frame as the item's `grip.p`. The edit is presentation
//! only: the shot's ray comes from the controller's aim, not from the grip.

use serde::{Deserialize, Serialize};

pub mod sight;

/// The first and only `vr-grip` format.
pub const VR_GRIP_FORMAT: u32 = 1;

/// Why a grip call was refused, as `data.reason` of the error.
pub mod reason {
    /// The session is not a solo game that takes edits.
    pub const LEASE: &str = "lease";
    /// The loaded map is not the one the call names, or none is loaded.
    pub const MAP: &str = "map";
    /// The map has no weapon of that path, .
    pub const WEAPON: &str = "weapon";
    /// The datum the call names is not the one the map resolves the weapon to.
    pub const DATUM: &str = "datum";
    /// The weapon is not the one in the right hand; the call never equips.
    pub const NOT_EQUIPPED: &str = "not_equipped";
    /// The call's `base` is not the generation in force.
    pub const STALE: &str = "stale_generation";
    /// A coordinate is not a finite number.
    pub const VALUE: &str = "value";
}

/// `vr.grip.set`: pin `contact` as the equipped right weapon's grip contact.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VrGripSetParams {
    /// The loaded map's name, as `session.status` gives it.
    pub map: String,
    /// The full `weap` tag path, as the `vr-grip` item names it.
    pub weapon: String,
    /// The weapon's tag datum in this map, when the caller knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub datum: Option<u32>,
    /// The generation the caller last saw; any other is refused as stale.
    /// Omitted: unconditional.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<u64>,
    /// The contact point, root-local, world units.
    pub contact: [f32; 3],
}

/// `vr.grip.reset`: drop the pinned grip; the measured one draws again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VrGripResetParams {
    pub map: String,
    pub weapon: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub datum: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<u64>,
}

/// The reply of `vr.grip.set` and `vr.grip.reset`, and the edit part of
/// `vr.grip`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VrGripReply {
    /// The generation in force after the call. Each accepted change makes a
    /// new one; 0 is the stock table.
    pub generation: u64,
    pub map: String,
    pub weapon: String,
    pub datum: u32,
    /// The contact in force, root-local world units.
    pub contact: [f32; 3],
    /// Whether that is the measured stock grip.
    pub stock: bool,
}

/// `vr.grip`: what the grip table holds and what the newest extract drew.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrGripState {
    /// The generation in force.
    pub generation: u64,
    /// The generation the newest first-person extract drew with.
    pub applied: u64,
    /// The map the table was resolved for; null before the loader's first pass.
    pub map: Option<String>,
    /// The right weapon's datum the newest extract saw.
    pub equipped: Option<u32>,
    /// The right weapon's path, when the map names it.
    pub equipped_weapon: Option<String>,
    /// The pinned edit, if any.
    pub edit: Option<VrGripReply>,
}

/// A `vr-grip` item's source file (`content/vr/grips/*.grip.yaml`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VrGripDoc {
    pub format: u32,
    /// The full `weap` tag path.
    pub weapon: String,
    /// The character the grip is for; `all`.
    pub character: String,
    pub grip: VrGripContact,
    pub barrel: VrGripBarrel,
    pub arms: VrGripArms,
    pub animation: VrGripAnimation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VrGripFrame {
    /// The weapon's root node.
    Root,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VrGripContact {
    pub from: VrGripFrame,
    /// The contact point, world units.
    pub p: [f32; 3],
    /// The off-hand palm and optional shoulder contact in the same root frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub support: Option<VrGripSupport>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VrGripSupport {
    /// Idle left palm relative to the weapon root, in world units.
    pub retail_palm: [f32; 3],
    /// The artist's displacement from the animated retail palm.
    #[serde(default, skip_serializing_if = "zero_offset")]
    pub offset: [f32; 3],
    /// Time constant of the supported direction filter, seconds.
    pub settle_s: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shoulder: Option<[f32; 3]>,
}

fn zero_offset(offset: &[f32; 3]) -> bool {
    *offset == [0.0; 3]
}

impl VrGripSupport {
    pub fn palm(&self) -> [f32; 3] {
        std::array::from_fn(|i| self.retail_palm[i] + self.offset[i])
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VrGripBarrel {
    pub from: VrGripFrame,
    pub axis: [f32; 3],
    pub roll_deg: f32,
    /// The physical muzzle, world units; absent for a weapon without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tip: Option<[f32; 3]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VrGripArm {
    Rigid,
    Hide,
    HideUntracked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VrGripArms {
    pub right: VrGripArm,
    pub left: VrGripArm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VrGripAnimation {
    /// The pose the weapon holds in the first-person rig.
    Locked,
}

impl VrGripDoc {
    /// Why the document cannot be a grip, if it cannot.
    pub fn check(&self) -> Result<(), String> {
        if self.format != VR_GRIP_FORMAT {
            return Err(format!("format {} is not {VR_GRIP_FORMAT}", self.format));
        }
        if self.weapon.trim().is_empty() {
            return Err("weapon is empty".into());
        }
        if self.character != "all" {
            return Err(format!("character {:?} is not `all`", self.character));
        }
        let finite = |what: &str, v: &[f32]| {
            if v.iter().all(|c| c.is_finite()) {
                Ok(())
            } else {
                Err(format!("{what} is not finite"))
            }
        };
        finite("grip.p", &self.grip.p)?;
        if let Some(support) = self.grip.support {
            finite("grip.support.retail_palm", &support.retail_palm)?;
            finite("grip.support palm with offset", &support.palm())?;
            if self.barrel.tip.is_none() || !(support.settle_s.is_finite() && support.settle_s >= 0.0) {
                return Err("a supported gun needs a muzzle and a finite, nonnegative settle_s".into());
            }
            if let Some(shoulder) = &support.shoulder {
                finite("grip.support.shoulder", shoulder)?;
            }
        }
        finite("barrel.axis", &self.barrel.axis)?;
        finite("barrel.roll_deg", &[self.barrel.roll_deg])?;
        if let Some(tip) = &self.barrel.tip {
            finite("barrel.tip", tip)?;
        }
        if self.barrel.axis.iter().map(|c| c * c).sum::<f32>() < 1e-12 {
            return Err("barrel.axis has no direction".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_refuse_unknown_fields_and_need_a_contact() {
        let ok = serde_json::json!({"map": "m", "weapon": "w", "contact": [0.1, 0.0, 0.2]});
        let p: VrGripSetParams = serde_json::from_value(ok.clone()).unwrap();
        assert_eq!((p.base, p.datum), (None, None));
        let mut extra = ok.clone();
        extra["x"] = 1.into();
        assert!(serde_json::from_value::<VrGripSetParams>(extra).is_err());
        assert!(
            serde_json::from_value::<VrGripSetParams>(
                serde_json::json!({"map": "m", "weapon": "w"})
            )
            .is_err()
        );
        assert!(
            serde_json::from_value::<VrGripResetParams>(
                serde_json::json!({"map": "m", "weapon": "w"})
            )
            .is_ok()
        );
    }
}
