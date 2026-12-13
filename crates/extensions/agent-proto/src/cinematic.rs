//! `cinematic.*`: the loaded map's cutscenes listed, played, stopped and
//! skipped, and a camera point moved (docs/extensions/agent/agent-api-input.md,
//! "`cinematic`: play a cutscene"; the methods are
//! `agent::cinematic`, the reading of a script as a cutscene
//! `hs::cinematic`). Wire types only.

use serde::{Deserialize, Serialize};

/// `cinematic.list`: the scripts that are cutscenes, each with its
/// timeline and whether it is running, and the map's camera points and
/// cutscene flags. A read; no params.
pub const LIST: &str = "cinematic.list";
/// `cinematic.play`: run one script from its top on a thread of its own
/// at the next tick ([`PlayParams`]). An act.
pub const PLAY: &str = "cinematic.play";
/// `cinematic.stop`: end a played script where it stands
/// ([`StopParams`]). An act.
pub const STOP: &str = "cinematic.stop";
/// `cinematic.skip`: skip the playing cutscene as a player's accept press
/// (A) skips it (`engine::cinematic_skip`). No params; answers
/// [`Skipped`]. An act.
pub const SKIP: &str = "cinematic.skip";
/// `cinematic.point.set`: move a camera point of the loaded scenario
/// ([`PointSetParams`]). An act.
pub const POINT_SET: &str = "cinematic.point.set";

/// `cinematic.seek`: run a cutscene to a tick, unpaced, and hold there
/// ([`SeekParams`]); `{}` reads where it is. An act.
pub const SEEK: &str = "cinematic.seek";
/// `cinematic.pause`: hold the simulation, or let it run in real time
/// again ([`PauseParams`]). An act.
pub const PAUSE: &str = "cinematic.pause";
/// `cinematic.step`: run a held simulation some ticks and hold again
/// ([`StepParams`]). An act.
pub const STEP: &str = "cinematic.step";
/// `cinematic.restore`: end the scrub: stop the cutscene's thread, drop
/// the game's scrub state and hold ([`RestoreParams`]). An act.
pub const RESTORE: &str = "cinematic.restore";

/// The methods above.
pub const ALL: &[&str] = &[LIST, PLAY, STOP, POINT_SET, SKIP, SEEK, PAUSE, STEP, RESTORE];

/// The most ticks one seek runs: 30 minutes.
pub const MAX_RUN: u32 = 54_000;
/// The most ticks `cinematic.step` runs in one call.
pub const MAX_STEP: u32 = 600;

/// `cinematic.play`'s params.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayParams {
    /// The script's name (without case). Any script of the map plays, not
    /// only the ones `cinematic.list` names.
    pub name: String,
}

/// `cinematic.stop`'s params.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StopParams {
    /// The script to stop; absent, every played static script.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// `cinematic.point.set`'s params: a camera point by its index or its
/// name, and what to give it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointSetParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<u32>,
    /// The point's name (without case), when `index` is absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// World units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f32; 3]>,
    /// Yaw, pitch and roll, radians.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<[f32; 3]>,
}

/// A camera point of the loaded scenario.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub index: u32,
    pub name: String,
    pub position: [f32; 3],
    /// Yaw, pitch and roll, radians.
    pub orientation: [f32; 3],
}

/// A cutscene flag of the loaded scenario.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Flag {
    pub index: u32,
    pub name: String,
    pub position: [f32; 3],
    /// Yaw and pitch, radians.
    pub facing: [f32; 2],
}

/// One call on a cutscene's timeline (`hs::cinematic::Event`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub tick: u32,
    /// `control`, `camera`, `title`, `fade`, `recording`, `script` or
    /// `wait`.
    pub track: String,
    pub call: String,
    pub args: Vec<String>,
    /// How long the call's effect takes, when an argument says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticks: Option<u32>,
    /// An untimed wait or a branch came before it: `tick` is a lower
    /// bound.
    #[serde(default)]
    pub after_open: bool,
}

/// One script that is a cutscene.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Cinematic {
    pub name: String,
    /// The script's index in the scenario's table.
    pub script: u32,
    /// `startup`, `dormant`, `continuous`, `static`, `stub` or `command`.
    pub kind: String,
    /// Ticks its literal sleeps and timed calls add up to.
    pub ticks: u32,
    /// Waits and branches the walk could not time (`ticks` is then a
    /// lower bound).
    pub open: u32,
    pub events: Vec<Event>,
    /// The camera points its `camera_set` calls name, in order.
    pub camera_points: Vec<String>,
    /// The titles its `cinematic_set_title` calls name, in order.
    pub titles: Vec<String>,
    /// `idle` (no thread, or a finished one), `running`, `sleeping`
    /// (until `wake`) or `dormant`.
    pub state: String,
    /// The thread's wake tick while `sleeping`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake: Option<i32>,
}

/// `cinematic.list`'s result.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct List {
    pub cinematics: Vec<Cinematic>,
    pub camera_points: Vec<Point>,
    pub flags: Vec<Flag>,
    /// Scripts of the map in all.
    pub scripts: u32,
    /// The game's tick, to place `wake` against.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tick: Option<u64>,
}

/// `cinematic.play`'s result.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Played {
    pub name: String,
    pub script: u32,
    pub kind: String,
    /// The thread slot it runs on.
    pub slot: u32,
    /// The game's tick when it was started; it runs from the next one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tick: Option<u64>,
}

/// `cinematic.stop`'s result.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Stopped {
    /// The scripts whose threads were ended.
    pub stopped: Vec<String>,
    /// What the game is left with: a stopped script never reaches its own
    /// `cinematic_stop` or `camera_control off`.
    pub note: String,
}

/// `cinematic.skip`'s params: none.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkipParams {}

/// `cinematic.skip`'s result.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Skipped {
    /// The skip was asked of the game as a press asks it: the main loop
    /// reverts to the cutscene's checkpoint and its script passes it over.
    pub skipped: bool,
    /// Why not (no skippable cutscene, its checkpoint still being written,
    /// a skip already asked), or what decides it.
    pub why: String,
    /// The game's tick when it was asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tick: Option<u64>,
}

/// `cinematic.seek`'s params. With `tick` the game holds its simulation
/// and runs the cutscene to that tick (a burst of ticks, unpaced), then
/// holds; with none it only reads.
///
/// The caller has put the machine where `from` says: `from` 0 (or absent)
/// is the cutscene's start, so the game plays `name` from its top; a
/// later `from` is a checkpoint (`state.load`) or the tick the machine is
/// already at, and the cutscene's thread is whatever that state holds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeekParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The cutscene tick to land on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tick: Option<u32>,
    /// The cutscene tick the machine is at now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<u32>,
}

/// `cinematic.pause`'s params: `on` holds, `on: false` runs in real time,
/// none reads.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PauseParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<bool>,
}

/// `cinematic.step`'s params.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepParams {
    /// Ticks to run, 1 to [`MAX_STEP`] (default 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticks: Option<u32>,
}

/// `cinematic.restore`'s params.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestoreParams {
    /// The caller has put the machine back from the checkpoint taken
    /// before the scrub (`state.load`): the game ends the scrub's own
    /// state and stops no script, so a script that played before that
    /// checkpoint goes on. Without it the game stops the scrubbed
    /// script's thread alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loaded: Option<bool>,
}

/// Where the scrubbed cutscene is: the answer of `cinematic.seek`,
/// `cinematic.pause` and `cinematic.step`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Scrub {
    /// The cutscene being scrubbed, once a seek began one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The cutscene tick the machine is at (the seek's `from` plus the
    /// ticks run since).
    pub tick: u32,
    /// The tick a seek or step is running to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<u32>,
    /// Ticks still to run.
    pub left: u32,
    /// A burst is running: poll `cinematic.seek {}` until it is not.
    pub running: bool,
    /// The simulation is held (not running in real time).
    pub held: bool,
}

/// `cinematic.restore`'s result.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Restored {
    /// Scripts whose threads were ended (none after a `state.load` of the
    /// checkpoint before the cutscene).
    pub stopped: Vec<String>,
    /// Whether a scrub was in progress.
    pub was_scrubbing: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_scrub_methods_read_and_leave_out_what_is_absent() {
        let s: SeekParams =
            serde_json::from_value(json!({"name": "intro", "tick": 90, "from": 60})).unwrap();
        assert_eq!((s.tick, s.from), (Some(90), Some(60)));
        assert_eq!(serde_json::from_value::<SeekParams>(json!({})).unwrap(), SeekParams::default());
        assert!(serde_json::from_value::<SeekParams>(json!({"ticks": 3})).is_err());
        assert!(serde_json::from_value::<PauseParams>(json!({"on": 1})).is_err());
        assert_eq!(serde_json::from_value::<StepParams>(json!({})).unwrap().ticks, None);
        assert!(serde_json::from_value::<RestoreParams>(json!({"x": 1})).is_err());
        assert_eq!(serde_json::from_value::<RestoreParams>(json!({"loaded": true})).unwrap().loaded, Some(true));
        let v = serde_json::to_value(Scrub { tick: 4, held: true, ..Default::default() }).unwrap();
        assert_eq!(v, json!({"tick": 4, "left": 0, "running": false, "held": true}));
    }

    #[test]
    fn params_read_and_refuse_unknown_fields() {
        let p: PlayParams = serde_json::from_value(json!({"name": "intro"})).unwrap();
        assert_eq!(p.name, "intro");
        assert!(serde_json::from_value::<PlayParams>(json!({})).is_err());
        assert!(serde_json::from_value::<PlayParams>(json!({"name": "a", "from": 3})).is_err());
        let s: StopParams = serde_json::from_value(json!({})).unwrap();
        assert_eq!(s.name, None);
        let p: PointSetParams =
            serde_json::from_value(json!({"name": "cam_a", "position": [1.0, 2.0, 3.0]})).unwrap();
        assert_eq!(
            (p.index, p.position, p.orientation),
            (None, Some([1.0, 2.0, 3.0]), None)
        );
        assert!(serde_json::from_value::<PointSetParams>(json!({"fov": 70})).is_err());
    }

    #[test]
    fn a_list_round_trips_and_leaves_out_what_is_absent() {
        let list = List {
            cinematics: vec![Cinematic {
                name: "intro".into(),
                script: 2,
                kind: "static".into(),
                ticks: 135,
                events: vec![Event {
                    tick: 30,
                    track: "camera".into(),
                    call: "camera_set".into(),
                    args: vec!["cam_b".into(), "60".into()],
                    ticks: Some(60),
                    after_open: false,
                }],
                camera_points: vec!["cam_b".into()],
                state: "idle".into(),
                ..Default::default()
            }],
            scripts: 3,
            ..Default::default()
        };
        let v = serde_json::to_value(&list).unwrap();
        assert_eq!(v["cinematics"][0]["events"][0]["ticks"], 60);
        assert!(v["cinematics"][0].get("wake").is_none());
        assert!(v.get("tick").is_none());
        assert_eq!(serde_json::from_value::<List>(v).unwrap(), list);
        assert_eq!(ALL.len(), 9);
        assert!(serde_json::from_value::<SkipParams>(json!({})).is_ok());
        assert!(serde_json::from_value::<SkipParams>(json!({"name": "intro"})).is_err());
        let s = Skipped {
            skipped: false,
            why: "no skippable cutscene is playing".into(),
            tick: None,
        };
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v, json!({"skipped": false, "why": "no skippable cutscene is playing"}));
        assert_eq!(serde_json::from_value::<Skipped>(v).unwrap(), s);
    }
}
