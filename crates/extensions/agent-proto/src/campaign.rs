//! Campaign waypoints and live checkpoint state. Wire types only.
//! See docs/extensions/agent/agent-api-sim.md.

use serde::{Deserialize, Serialize};

/// `campaign.route`: the trigger volumes the level's scripts wait on, in
/// script order. A read.
pub const ROUTE: &str = "campaign.route";

/// `campaign.checkpoint`: read the save request, both slot markers and
/// the last revert stamp at a campaign tick.
pub const CHECKPOINT: &str = "campaign.checkpoint";

/// The methods above.
pub const ALL: &[&str] = &[ROUTE, CHECKPOINT];

/// `campaign.checkpoint` accepts no arguments.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckpointParams {}

/// One snapshot of the game's in-session checkpoint machinery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointReply {
    /// The script clock. It can move backwards on revert.
    pub tick: i32,
    /// 0 idle, 1 regular save, 2 no timeout, 3 immediate, 4 cinematic.
    pub save_level: i32,
    /// Tick recorded by the last request. It can outlive that request.
    pub save_tick: i32,
    /// Countdown until the next policy check and consecutive successful checks.
    pub check_wait: i32,
    pub safe_checks: u16,
    /// Datum reported by the policy, when a blocker named an object.
    pub blocker: Option<u32>,
    /// Last tick stamped by the save policy, independent of storage completion.
    pub last_save_tick: Option<u32>,
    /// The main loop's save-in-flight byte.
    pub saving: bool,
    /// Last slot selected for writing. None before the first save.
    pub slot: Option<u16>,
    /// Per-slot completion markers in slot order, independent of selection.
    pub valid: [bool; 2],
    /// The raw script-clock stamp used by game_reverted.
    pub reverted_tick: i32,
    /// The main loop has a request to revert now.
    pub revert_requested: bool,
    /// The engine's refusal flag when a revert cannot restore the slot.
    pub revert_refused: bool,
}

/// `campaign.route`'s params, all optional.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteParams {
    /// Take in the volumes tested beside a `game_save` call that are not
    /// tested against the player (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saves: Option<bool>,
}

/// One waypoint of the route.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RouteEntry {
    /// The trigger volume's name, as the scripts spell it.
    pub trigger: String,
    /// Its index in the scenario's trigger volume block.
    pub index: u16,
    /// The middle of its box, in world units.
    pub centre: [f32; 3],
    /// The script that tests it first.
    pub script: String,
    /// `player`: tested against the player(s); `save`: tested beside a
    /// `game_save` call.
    pub why: String,
}

/// An automatic BSP change in scenario order, separate from script waits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RouteSwitch {
    pub volume: u16,
    pub from: i16,
    pub to: i16,
    /// Only free-standing, unqualified boxes have a position-only target.
    pub centre: Option<[f32; 3]>,
    /// Half-open range of destination clusters when the trigger requires one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clusters: Option<[u16; 2]>,
}

/// `campaign.route`'s reply.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RouteReply {
    pub route: Vec<RouteEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub switches: Vec<RouteSwitch>,
    /// Trigger volumes in the scenario.
    pub volumes: u32,
    /// Scripts in the scenario.
    pub scripts: u32,
    /// Volumes the scripts test that have no usable box (parented to an
    /// object, or degenerate), left out of the route.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn params_are_optional_and_strict() {
        let p: RouteParams = serde_json::from_value(json!({})).unwrap();
        assert_eq!(p, RouteParams::default());
        let p: RouteParams = serde_json::from_value(json!({"saves": false})).unwrap();
        assert_eq!(p.saves, Some(false));
        assert!(serde_json::from_value::<RouteParams>(json!({"save": 1})).is_err());
        assert_eq!(ALL, [ROUTE, CHECKPOINT]);
        assert!(serde_json::from_value::<CheckpointParams>(json!({})).is_ok());
        assert!(serde_json::from_value::<CheckpointParams>(json!({"revert": true})).is_err());
    }

    #[test]
    fn checkpoint_keeps_both_markers_and_a_null_slot() {
        let v = json!({
            "tick": 7, "save_level": 0, "save_tick": -1, "saving": false,
            "check_wait": 0, "safe_checks": 0, "blocker": null, "last_save_tick": null,
            "slot": null, "valid": [false, false], "reverted_tick": -1,
            "revert_requested": false, "revert_refused": false,
        });
        let reply: CheckpointReply = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(serde_json::to_value(reply).unwrap(), v);
    }

    #[test]
    fn an_entry_reads_back() {
        let r = RouteReply {
            route: vec![RouteEntry {
                trigger: "tv_bridge".into(),
                index: 3,
                centre: [1.0, 2.0, 3.0],
                script: "mission".into(),
                why: "player".into(),
            }],
            volumes: 9,
            switches: vec![RouteSwitch {
                volume: 3, from: 0, to: 1, centre: None, clusters: Some([2, 5]),
            }],
            scripts: 4,
            left_out: Vec::new(),
        };
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["route"][0]["trigger"], "tv_bridge");
        assert_eq!(v["switches"][0]["clusters"], json!([2, 5]));
        assert!(v.get("left_out").is_none());
        assert_eq!(serde_json::from_value::<RouteReply>(v).unwrap(), r);
    }
}
