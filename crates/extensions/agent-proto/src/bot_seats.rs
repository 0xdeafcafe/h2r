//! `bots.add`, `bots.remove`: seat Clankers in a multiplayer game this
//! console hosts, and take them off again (docs/extensions/agent/agent-api-sim.md,
//! "Seating bots"; the glue is `game::editor_bots`). Every bot is a phantom
//! peer (docs/live/bots/bots.md, "1. Decision"). Wire types only.

use serde::{Deserialize, Serialize};

/// `bots.add`: seat `count` Clankers. An act.
pub const ADD: &str = "bots.add";
/// `bots.remove`: take off Clankers `bots.add` seated. An act.
pub const REMOVE: &str = "bots.remove";

/// The methods above.
pub const ALL: &[&str] = &[ADD, REMOVE];

/// `bots.add`'s params.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddParams {
    /// How many, 1 to 15, up to the room the session has.
    pub count: u8,
    /// `easy`, `normal` (default), `heroic`, `legendary` or `mixed`
    /// (Normal, Heroic and Easy in turn, as the Clankers page's Mixed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub difficulty: Option<String>,
    /// The team index (0 red, 1 blue, ... 7) in a team game; none: the
    /// host balances them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<u8>,
    /// The numbers they play by, over their skill's: a sim's bot tuning
    /// (docs/live/sim-bench/sim.md, "Bot parameters from a file"). Its
    /// `skill` is theirs when `difficulty` is left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tuning: Option<serde_json::Value>,
    /// The first's gamertag, 1 to 12 characters; the others have it with a
    /// number after it. None: drawn from the host's roster.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// One seated bot.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Seated {
    /// The phantom's handle, as `bots.stats` lists it.
    pub handle: u32,
    /// Its gamertag.
    pub name: String,
    /// `easy`, `normal`, `heroic` or `legendary`.
    pub skill: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<u8>,
}

/// The reply to `bots.add` and `bots.remove`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SeatsResult {
    /// The bots this call seated (`bots.add`) or took off (`bots.remove`).
    pub changed: Vec<Seated>,
    /// Every bot `bots.add` has seated and not yet taken off.
    pub seated: Vec<Seated>,
}

/// `bots.remove`'s params: one of them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoveParams {
    /// Every bot `bots.add` seated.
    #[serde(default)]
    pub all: bool,
    /// The last `count` seated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u8>,
    /// These, by gamertag or handle (as text).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bots: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn add_params_take_a_count_and_refuse_unknown_fields() {
        let p: AddParams = serde_json::from_value(json!({"count": 3})).unwrap();
        assert_eq!(p, AddParams { count: 3, ..AddParams::default() });
        let p: AddParams =
            serde_json::from_value(json!({"count": 2, "difficulty": "heroic", "team": 1})).unwrap();
        assert_eq!(p.difficulty.as_deref(), Some("heroic"));
        assert_eq!(p.team, Some(1));
        assert!(serde_json::from_value::<AddParams>(json!({})).is_err());
        assert!(serde_json::from_value::<AddParams>(json!({"count": 1, "skill": "x"})).is_err());
    }

    #[test]
    fn remove_params_default_to_nothing_named() {
        let p: RemoveParams = serde_json::from_value(json!({})).unwrap();
        assert_eq!(p, RemoveParams::default());
        let p: RemoveParams = serde_json::from_value(json!({"bots": ["Rivet Shim", "7"]})).unwrap();
        assert_eq!(p.bots, ["Rivet Shim", "7"]);
    }
}
