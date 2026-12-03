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

/// `vr.scale.set`: set the VR world scale. Values outside 0.5 to 2 are
/// clamped; the reply says what is in force.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VrScaleSetParams {
    pub scale: f32,
}

/// `vr.scale`'s and `vr.scale.set`'s reply.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct VrScaleReply {
    /// The scale in force: 1 is retail's 3.048 m a world unit; above 1
    /// the world looks bigger.
    pub scale: f32,
    /// Metres a world unit stands for at this scale.
    pub unit_m: f32,
    /// The smallest and largest scale `vr.scale.set` takes.
    pub min: f32,
    pub max: f32,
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

    #[test]
    fn scale_params_need_a_number_and_refuse_unknown_fields() {
        let p: VrScaleSetParams = serde_json::from_value(serde_json::json!({"scale": 1.5})).unwrap();
        assert_eq!(p.scale, 1.5);
        assert!(serde_json::from_value::<VrScaleSetParams>(serde_json::json!({})).is_err());
        assert!(serde_json::from_value::<VrScaleSetParams>(serde_json::json!({"scale": 1, "x": 1})).is_err());
        let r = VrScaleReply { scale: 2.0, unit_m: 6.096, min: 0.5, max: 2.0 };
        let back: VrScaleReply = serde_json::from_value(serde_json::to_value(r).unwrap()).unwrap();
        assert_eq!(back, r);
    }
}
