//! `probe.*`: tick-boundary behaviour measurements (docs/extensions/agent/agent-api.md,
//! "probe"; docs/games/h1-runtime/parity.md).
//! Wire types only. Game methods: `session.methods` lists them where the
//! game registered them (`game::agent_methods`).

use serde::{Deserialize, Serialize};

/// Method names.
pub mod method {
    /// Capture a held weapon's barrel fires over a scripted pad
    /// ([`super::Weapon`]).
    pub const WEAPON: &str = "probe.weapon";

    /// Ask the retail animation selector for a biped's graph
    /// ([`super::Animation`]).
    pub const ANIMATION: &str = "probe.animation";

    /// Launch a projectile at a live target and capture its impact and
    /// damage ([`super::Hit`]).
    pub const HIT: &str = "probe.hit";

    /// Who has had control and who has acted since the round began
    /// (no params).
    pub const ROUND: &str = "probe.round";

    /// Drive a player's biped with a scripted pad and capture its
    /// trajectory and ground state per tick ([`super::Move`]).
    pub const MOVE: &str = "probe.move";

    /// Sample floor and clearance at the loaded level's player starts.
    pub const SPAWNS: &str = "probe.spawns";

    pub const ALL: &[&str] = &[WEAPON, ANIMATION, HIT, ROUND, MOVE, SPAWNS];
}

/// `probe.weapon`'s params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Weapon {
    /// The player's index.
    pub player: u32,
    /// The held weapon's object datum, eight hex digits.
    pub object: String,
    /// Ticks to capture, 1 to 290.
    pub ticks: u64,
    /// The pad script, in whole ticks, no longer than `ticks`.
    pub steps: Vec<crate::PadStep>,
}

/// `probe.move`'s params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Move {
    /// Optionally follow this salted vehicle handle, even while unoccupied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vehicle: Option<String>,
    /// The player's index; the player needs a local controller and a
    /// biped.
    pub player: u32,
    /// Ticks to capture, 1 to 290.
    pub ticks: u64,
    /// The pad script (left stick for movement, `a` for a jump, `b` for
    /// a crouch under the default layout), in whole ticks, no longer than
    /// `ticks`. Ticks past the script's end read a neutral pad.
    pub steps: Vec<crate::PadStep>,
}

/// `probe.hit`'s params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hit {
    /// The projectile tag, a datum or name.
    pub projectile: String,
    /// The target biped or vehicle's object datum, eight hex digits.
    pub target: String,
    /// A node of the target the two points are relative to; world space
    /// when absent.
    #[serde(default)]
    pub node: Option<u16>,
    /// Sets the target's shield, 0 to 1, before the launch.
    #[serde(default)]
    pub shield: Option<f32>,
    pub from: [f32; 3],
    pub to: [f32; 3],
    /// Ticks to wait for the impact, 1 to 290.
    pub ticks: u64,
}

/// `probe.animation`'s params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Animation {
    /// The biped's object datum, eight hex digits.
    pub unit: String,
    /// The mode, class, type and action string names.
    pub path: [String; 4],
    /// Use the overlay lookup rather than the base one.
    #[serde(default)]
    pub overlay: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn move_params_round_trip() {
        let v = json!({"player":0,"ticks":90,"steps":[{"left":[0.0,1.0],"ticks":60},{"buttons":["a"],"ticks":1}]});
        let p: Move = serde_json::from_value(v).unwrap();
        assert_eq!((p.player, p.ticks, p.steps.len()), (0, 90, 2));
        assert_eq!(p.steps[0].left, [0.0, 1.0]);
        assert_eq!(p.steps[1].buttons, ["a"]);
    }

    #[test]
    fn move_params_reject_unknown_fields_and_missing_ones() {
        assert!(serde_json::from_value::<Move>(json!({"player":0,"ticks":1,"steps":[],"x":1})).is_err());
        assert!(serde_json::from_value::<Move>(json!({"player":0,"steps":[]})).is_err());
    }

    #[test]
    fn move_is_listed_once() {
        assert_eq!(method::MOVE, "probe.move");
        assert_eq!(method::ALL.iter().filter(|m| **m == method::MOVE).count(), 1);
    }
}
