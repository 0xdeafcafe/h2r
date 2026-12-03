//! `vr.hands` and `vr.hands.set`: the headset's controllers as the game
//! holds them (docs/extensions/game/vr-head-look.md, "Hands and pad";
//! docs/extensions/agent/agent-api-input.md).
//!
//! Poses are in the recentred frame the head is drawn in; quaternions
//! `[x, y, z, w]`, positions metres, hand 0 the left.

use serde::{Deserialize, Serialize};

/// A rigid pose.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VrPose {
    pub q: [f32; 4],
    pub p: [f32; 3],
}

fn both_valid() -> u8 {
    3
}

/// One hand: grip and aim, the grip's velocities (m/s, rad/s) and the
/// `ok` bits (1 position valid, 2 orientation valid).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VrHand {
    pub grip: VrPose,
    pub aim: VrPose,
    #[serde(default)]
    pub v: [f32; 3],
    #[serde(default)]
    pub w: [f32; 3],
    #[serde(default = "both_valid")]
    pub ok: u8,
}

/// The pad: `b` and `edge` are button bits (docs "Hands and pad", the
/// `input::backend::headset::bit` table), sticks +y up, triggers and
/// grips 0 to 1.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VrPad {
    pub b: u16,
    pub edge: u16,
    pub lx: f32,
    pub ly: f32,
    pub rx: f32,
    pub ry: f32,
    pub lt: f32,
    pub rt: f32,
    pub lg: f32,
    pub rg: f32,
}

/// `vr.hands.set`: inject hands and a pad as if the headset had posted
/// them, in the recentred frame, arriving now. Give `hands`, `pad` or
/// both; `clear` forgets both and takes nothing else.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VrHandsSetParams {
    pub hands: Option<[VrHand; 2]>,
    pub pad: Option<VrPad>,
    pub clear: bool,
}

/// `vr.hands`'s reply.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrHandsReply {
    /// Hands are live: a sample arrived within the last second.
    pub live: bool,
    /// Milliseconds since the newest hands sample; null before any.
    pub hands_age_ms: Option<f64>,
    /// The newest hands as latched (recentred); null when silent.
    pub hands: Option<[VrHand; 2]>,
    /// The same hands carried forward to now by their velocities, the age
    /// capped at 50 ms; null when silent.
    pub extrapolated: Option<[VrHand; 2]>,
    /// Milliseconds since the newest pad sample; null before any.
    pub pad_age_ms: Option<f64>,
    /// The newest pad sample, as posted; null before any.
    pub pad: Option<VrPad>,
    /// The pad is live: a sample arrived within the last second (silent,
    /// the game's pad reads neutral).
    pub pad_live: bool,
    /// The motors the game last set, `[left, right]`.
    pub rumble: [u16; 2],
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_params_default_ok_and_refuse_unknown_fields() {
        let p: VrHandsSetParams = serde_json::from_value(serde_json::json!({
            "hands": [
                {"grip": {"q": [0,0,0,1], "p": [0,1,0]}, "aim": {"q": [0,0,0,1], "p": [0,1,-0.1]}},
                {"grip": {"q": [0,0,0,1], "p": [0.2,1,0]}, "aim": {"q": [0,0,0,1], "p": [0.2,1,-0.1]}, "ok": 1}
            ],
            "pad": {"b": 1, "rt": 1.0}
        }))
        .unwrap();
        let hands = p.hands.unwrap();
        assert_eq!((hands[0].ok, hands[1].ok), (3, 1));
        assert_eq!(p.pad.unwrap().rt, 1.0);
        assert!(serde_json::from_value::<VrHandsSetParams>(serde_json::json!({"hand": []})).is_err());
        assert!(serde_json::from_value::<VrHandsSetParams>(serde_json::json!({"hands": [null]})).is_err());
    }
}

/// A change to the margin used by the next accepted immersive pose.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VrProjectionSetParams {
    pub overscan_degrees: Option<f32>,
    #[serde(default)]
    pub reset: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VrProjectionGeneration {
    pub generation: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VrProjectionReply {
    pub overscan_degrees: f32,
    /// Generation zero is the stock host policy.
    pub active_generation: u32,
    pub previous_generation: u32,
    pub applied_generation: Option<u32>,
    pub applied_overscan_degrees: Option<f32>,
    pub last_error: Option<String>,
    pub reload_enabled: bool,
}
