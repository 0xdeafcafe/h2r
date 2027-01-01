//! `player.bot`: hand a local human seat (`player.0` by default), to a Clanker brain
//! and back (docs/extensions/agent/agent-api-sim.md, "`player.bot`: a Clanker plays
//! the player's seat"; the glue is `game::player_bot`). Wire types only.

use serde::{Deserialize, Serialize};

/// `player.bot`: turn the brain on or off for a local seat. An act.
pub const BOT: &str = "player.bot";

/// `player.bot_status`: the same answer, read by who doesn't hold control.
pub const BOT_STATUS: &str = "player.bot_status";

/// `player.bot_status`'s params.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BotStatusParams {
    /// The local seat, 0 to 3 (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<u32>,
}

/// The methods above.
pub const ALL: &[&str] = &[BOT, BOT_STATUS];

/// `player.bot`'s params. With no params it only reads the state.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BotParams {
    /// The local seat (controller port) to drive, 0 to 3 (default 0):
    /// any seat of a split-screen game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<bool>,
    /// One destination. Implies on, releases the controller on completion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<Waypoint>,
    /// What to play for: [`CAMPAIGN`], the level from here to its end, worked
    /// out by the brain itself. Implies on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    /// With `goal`: whether the brain may weigh where the running scripts
    /// wait for the player (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hints: Option<bool>,
    /// Allow the route driver to engage enemies (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engage: Option<bool>,
    /// Wait up to this many ticks for route completion or handback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_ticks: Option<u64>,
    /// `easy`, `normal` (default), `heroic` or `legendary`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub difficulty: Option<String>,
    /// The Clankers page's Aggression: `calm`, `normal` (default) or
    /// `wild`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    /// In a campaign level: the waypoints the brain walks between fights,
    /// in order (with `on: true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<Vec<Waypoint>>,
    /// Start the route again after its last waypoint (default false).
    #[serde(default, rename = "loop", skip_serializing_if = "Option::is_none")]
    pub looped: Option<bool>,
    /// How near a point waypoint counts as reached, in world units
    /// (default [`WITHIN`]); a trigger volume is reached inside it too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<f32>,
    /// Seconds without getting nearer before the brain replans, and as
    /// many again before it skips the waypoint (default [`STUCK_SECONDS`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stuck_seconds: Option<u32>,
}

/// [`BotParams::goal`]: play the campaign level.
pub const CAMPAIGN: &str = "campaign";
/// The default reach tolerance, world units.
pub const WITHIN: f32 = 1.5;
/// The default stuck window, seconds.
pub const STUCK_SECONDS: u32 = 20;

/// A waypoint: a point `[x, y, z]`, a trigger volume `{"trigger": name}`
/// (its centre; `{"trigger": index}` by block index) or a cutscene flag
/// `{"flag": name}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Waypoint {
    Point([f32; 3]),
    Trigger(TriggerWaypoint),
    Flag(FlagWaypoint),
}

/// `{"trigger": name}` or `{"trigger": index}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TriggerWaypoint {
    pub trigger: NameOrIndex,
}

/// `{"flag": name}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlagWaypoint {
    pub flag: String,
}

/// A scenario block entry by name or index.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum NameOrIndex {
    Index(u16),
    Name(String),
}

/// How the route stands, in every reply while one is set.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RouteStatus {
    /// The waypoint the brain heads for (`total` once done).
    pub index: u32,
    /// Waypoints reached, over all laps.
    pub reached: u32,
    pub total: u32,
    /// Ticks without getting nearer the current waypoint.
    pub stuck_ticks: u32,
    /// The game tick the last waypoint was reached at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_reached_tick: Option<u32>,
    /// Waypoints given up on.
    #[serde(default)]
    pub skipped: u32,
    /// Replans asked for.
    #[serde(default)]
    pub replans: u32,
    /// Laps finished (with `loop`).
    #[serde(default)]
    pub laps: u32,
    /// Times `player.0` lost its unit while the route ran.
    #[serde(default)]
    pub deaths: u32,
    /// The last waypoint was reached or skipped and `loop` is off.
    #[serde(default)]
    pub done: bool,
    /// What the current waypoint is (`trigger tv_x`, `flag f`, `point`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// Where it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<[f32; 3]>,
    /// Its distance from `player.0`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance: Option<f32>,
    /// The latest skips and replans, oldest first (at most 16).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// Where the seat stands, the reply to every call.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BotStatus {
    /// The local seat (controller port) this is.
    #[serde(default)]
    pub player: u32,
    /// The brain has the seat (it may still wait for a game).
    pub on: bool,
    /// The brain's pad went to the game at the last pad read: a
    /// multiplayer or campaign game with `player.0` in it.
    #[serde(default)]
    pub driving: bool,
    /// Whether combat is enabled on the active or most recent route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engage: Option<bool>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub difficulty: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub style: String,
    /// The name the personality is hashed from: the player's own, once
    /// the brain has seen the seat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Ticks the brain has played since it was turned on.
    #[serde(default)]
    pub ticks: u64,
    /// Why it is off, once it was on: `agent` (`on: false`), `pad` (a
    /// real press), `setting` (`player.bot` turned off) or the reason
    /// the seat could not be played.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off: Option<String>,
    /// With `off: "pad"`: the press that handed the seat back (`a`,
    /// `right_trigger`, `left_stick`, ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub press: Option<String>,
    /// The game at the last pad read: `multiplayer` or `campaign`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    /// The route, when one was given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<RouteStatus>,
    /// With `goal`, how the level goes (`bot_journey::Report`, with `map`
    /// and `fault`): `aim`, `steps`, `stuck`, `by_itself`, `by_hint`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub campaign: Option<serde_json::Value>,
    /// The map's nav mesh as the brain has it, once a game was read.
    /// Without one the brain has no way to walk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nav: Option<NavStatus>,
    /// The brain's own diagnostics at its last decision
    /// (`bots::stats::CombatStats`, the `combat` object of a sim report):
    /// `sight`, `goal`, `target`, `range`, `last_decisions`,
    /// `goal_decisions`, `standing_decisions` and its counters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brain: Option<serde_json::Value>,
    /// In a Firefight match, what the Firefight plan last asked of the
    /// brain (`bots::firefight::PlanView`): `goal` (`hunt`, `hold` or
    /// `free`), `at`, `radius`, `actor`, `hunting_since`, `quiet_since`
    /// and `returning`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firefight: Option<serde_json::Value>,
}

/// The nav mesh the seat's brain walks on.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NavStatus {
    /// The name the mesh is kept under: the loaded map's, or for a
    /// Firefight kit its base map's.
    pub map: String,
    /// `ready`, `loading` (being read or built) or `failed`.
    pub state: String,
    /// Why it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn params_are_optional_and_strict() {
        let p: BotParams = serde_json::from_value(json!({})).unwrap();
        assert_eq!(p, BotParams::default());
        let p: BotParams =
            serde_json::from_value(json!({"on": true, "difficulty": "heroic", "style": "wild"}))
                .unwrap();
        assert_eq!(p.on, Some(true));
        assert_eq!(p.difficulty.as_deref(), Some("heroic"));
        assert_eq!(p.style.as_deref(), Some("wild"));
        assert!(serde_json::from_value::<BotParams>(json!({"on": 1})).is_err());
        assert!(serde_json::from_value::<BotParams>(json!({"seat": 1})).is_err());
        assert_eq!(ALL, [BOT, BOT_STATUS]);
    }

    #[test]
    fn a_route_takes_points_triggers_and_flags() {
        let p: BotParams = serde_json::from_value(json!({
            "on": true,
            "route": [[1.0, 2.0, 3.0], {"trigger": "tv_bridge"}, {"trigger": 4}, {"flag": "f_end"}],
            "loop": true,
            "within": 2.0,
        }))
        .unwrap();
        assert_eq!(
            p.route.unwrap(),
            [
                Waypoint::Point([1.0, 2.0, 3.0]),
                Waypoint::Trigger(TriggerWaypoint {
                    trigger: NameOrIndex::Name("tv_bridge".into())
                }),
                Waypoint::Trigger(TriggerWaypoint {
                    trigger: NameOrIndex::Index(4)
                }),
                Waypoint::Flag(FlagWaypoint {
                    flag: "f_end".into()
                }),
            ]
        );
        assert_eq!((p.looped, p.within), (Some(true), Some(2.0)));
        for bad in [
            json!([1.0, 2.0]),
            json!({"volume": "x"}),
            json!({"flag": "a", "x": 1}),
        ] {
            assert!(
                serde_json::from_value::<BotParams>(json!({"on": true, "route": [bad]})).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn an_off_status_is_small() {
        let v = serde_json::to_value(BotStatus::default()).unwrap();
        assert_eq!(v, json!({"player": 0, "on": false, "driving": false, "ticks": 0}));
        let s = BotStatus {
            on: true,
            difficulty: "normal".into(),
            name: Some("Chief".into()),
            ..BotStatus::default()
        };
        let back: BotStatus = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }
}
