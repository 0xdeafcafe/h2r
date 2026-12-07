//! `campaign.route`: the default waypoints of the loaded campaign level,
//! from its scripts (docs/extensions/agent/agent-api-sim.md,
//! "`campaign.route`: the level's waypoints"; the reader is
//! `agent::campaign_route`). Wire types only.

use serde::{Deserialize, Serialize};

/// `campaign.route`: the trigger volumes the level's scripts wait on, in
/// script order. A read.
pub const ROUTE: &str = "campaign.route";

/// The methods above.
pub const ALL: &[&str] = &[ROUTE];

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

/// `campaign.route`'s reply.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RouteReply {
    pub route: Vec<RouteEntry>,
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
        assert_eq!(ALL, [ROUTE]);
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
            scripts: 4,
            left_out: Vec::new(),
        };
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["route"][0]["trigger"], "tv_bridge");
        assert!(v.get("left_out").is_none());
        assert_eq!(serde_json::from_value::<RouteReply>(v).unwrap(), r);
    }
}
