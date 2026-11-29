//! Controls for the in-game debug world-line source.
use serde::{Deserialize, Serialize};

pub mod method {
    pub const VIEWS: &str = "debug.views";
    pub const VIEW: &str = "debug.view";
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum View {
    GeometryEdges,
    TriggerVolumes,
    KillVolumes,
    InvisibleBarriers,
    CollisionGeometry,
    Hitboxes,
    Traces,
    /// Player starting locations: a post, a base and the facing arrow.
    SpawnPoints,
    /// Netgame flags: a pole and a pennant towards the facing.
    NetgameFlags,
    /// The active BSP's AI pathfinding sectors, as their links.
    Nav,
}

impl View {
    pub const COUNT: usize = 10;
    pub const ALL: [Self; Self::COUNT] = [
        Self::GeometryEdges,
        Self::TriggerVolumes,
        Self::KillVolumes,
        Self::InvisibleBarriers,
        Self::CollisionGeometry,
        Self::Hitboxes,
        Self::Traces,
        Self::SpawnPoints,
        Self::NetgameFlags,
        Self::Nav,
    ];

    /// The `debug.view` name (its serde name).
    pub fn name(self) -> &'static str {
        match self {
            Self::GeometryEdges => "geometry_edges",
            Self::TriggerVolumes => "trigger_volumes",
            Self::KillVolumes => "kill_volumes",
            Self::InvisibleBarriers => "invisible_barriers",
            Self::CollisionGeometry => "collision_geometry",
            Self::Hitboxes => "hitboxes",
            Self::Traces => "traces",
            Self::SpawnPoints => "spawn_points",
            Self::NetgameFlags => "netgame_flags",
            Self::Nav => "nav",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::GeometryEdges => "Geometry edges",
            Self::TriggerVolumes => "Trigger volumes",
            Self::KillVolumes => "Kill / death volumes",
            Self::InvisibleBarriers => "Invisible barriers",
            Self::CollisionGeometry => "Collision geometry",
            Self::Hitboxes => "Hitboxes",
            Self::Traces => "Traces",
            Self::SpawnPoints => "Spawn points",
            Self::NetgameFlags => "Netgame flags",
            Self::Nav => "Nav (AI pathfinding)",
        }
    }

    pub fn color(self) -> [f32; 3] {
        match self {
            Self::GeometryEdges => [0.32, 0.76, 1.0],
            Self::TriggerVolumes => [0.38, 1.0, 0.48],
            Self::KillVolumes => [1.0, 0.22, 0.22],
            Self::InvisibleBarriers => [1.0, 0.42, 0.85],
            Self::CollisionGeometry => [1.0, 0.7, 0.18],
            Self::Hitboxes => [0.74, 0.48, 1.0],
            Self::Traces => [1.0, 1.0, 0.56],
            Self::SpawnPoints => [0.3, 0.9, 1.0],
            Self::NetgameFlags => [1.0, 0.86, 0.2],
            Self::Nav => [0.55, 0.95, 0.75],
        }
    }
}

#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewsParams {}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum ViewParams {
    Toggle { name: View, on: bool },
    Range { range: u16 },
    TraceTicks { trace_ticks: u16 },
}

pub const RANGE: std::ops::RangeInclusive<u16> = 1..=512;
pub const TRACE_TICKS: std::ops::RangeInclusive<u16> = 1..=300;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewState {
    pub name: View,
    pub label: String,
    pub on: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewsResult {
    pub views: Vec<ViewState>,
    pub range: u16,
    pub trace_ticks: u16,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json, to_value};

    #[test]
    fn view_requests_round_trip_and_set_one_control() {
        for p in [
            json!({"name":"kill_volumes","on":true}),
            json!({"range":20}),
            json!({"trace_ticks":42}),
            json!({"name":"spawn_points","on":true}),
            json!({"name":"netgame_flags","on":false}),
            json!({"name":"nav","on":true}),
        ] {
            assert_eq!(
                to_value(from_value::<ViewParams>(p.clone()).unwrap()).unwrap(),
                p
            );
        }
        for p in [
            json!({}),
            json!({"on":true}),
            json!({"name":"unknown","on":true}),
            json!({"range":5,"trace_ticks":10}),
            json!({"through_walls":true}),
        ] {
            assert!(from_value::<ViewParams>(p).is_err());
        }
    }

    #[test]
    fn every_view_is_listed_once_under_its_serde_name() {
        for (i, view) in View::ALL.into_iter().enumerate() {
            assert_eq!(view as usize, i);
            assert_eq!(to_value(view).unwrap(), json!(view.name()));
        }
    }
}
