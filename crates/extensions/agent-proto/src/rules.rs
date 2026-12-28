//! `rules.*`: the rules script of the game running now
//! (docs/extensions/agent/agent-api.md, "Rules scripts"; docs/formats/rules/rules-engine.md,
//! "The host runtime"). Wire types only. Game methods: `session.methods`
//! lists them where the game registered them (`game::agent_methods`).

use serde::{Deserialize, Serialize};

/// Method names.
pub mod method {
    /// The runtime: the script that runs and its hash, or why none does,
    /// and the tick's budget use ([`super::State`]; no params).
    pub const STATE: &str = "rules.state";
    /// Puts a new blob into the running game: in place when the state
    /// shape is the same, else by restarting the game on the same map and
    /// variant ([`super::ReloadParams`], [`super::ReloadResult`]).
    pub const RELOAD: &str = "rules.reload";
    /// The zones the host built for the running script: where each came
    /// from and its area ([`super::Zones`]; no params).
    pub const ZONES: &str = "rules.zones";
    /// What each line of the running script last did, and how the match
    /// stands ([`super::WatchParams`], [`super::Watched`]). The game keeps
    /// it for ten seconds after the last ask.
    pub const WATCH: &str = "rules.watch";

    pub const ALL: &[&str] = &[STATE, RELOAD, ZONES, WATCH];
}

// ---- rules.state ----

/// `rules.state`'s answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    /// A script runs on this machine.
    pub running: bool,
    /// Why none does: the feature is off, no multiplayer game, the record
    /// names no script, this machine is not the authority, or the
    /// script's refusal with its reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    /// The script's name, from its header.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    /// The script's own version number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u16>,
    /// The blob's SHA-256, 64 lowercase hex digits; the prefix the record
    /// carries (16 digits) when the blob was not found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    /// Where the blob came from: `builtin` or `live`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The physical engine index in the active variant record, including the script index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carrier: Option<u8>,
    /// Who scores the game the script runs in: `script` when its VM
    /// runs. A `uses` script's game runs the built-in it uses, which is a
    /// script too (docs/formats/variants/rules-variants.md, "A script that keeps its
    /// carrier's rules").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scoring: Option<Scoring>,
    /// The packed option bits from the record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<u32>,
    /// What `GAME_ENGINE_AUTHORITATIVE` answered at the first tick; none
    /// before it was asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authority: Option<bool>,
    /// The script error that stopped the VM.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<Budget>,
    /// Engine calls waiting for the next tick boundary.
    #[serde(default)]
    pub pending: usize,
    /// The latest calls the engine refused, oldest first.
    #[serde(default)]
    pub errors: Vec<Refusal>,
    /// The last `rules.reload` this run made or refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_reload: Option<LastReload>,
    /// Every problem the start gate found with the map: each label or tag
    /// the script needs that the map lacks or breaks, in the check's
    /// order (docs/formats/rules/rules-start-gate.md). Present while the host
    /// holds the block: the game was ended in its first tick, or in a
    /// Forge session the script does not run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked: Vec<String>,
    /// The map's labelled things as the host sees them, for a script with
    /// labels: what the gate counted and what the script's label reads
    /// answer from.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labelled: Vec<Labelled>,
    /// Where each of the script's handlers last left off, in the script's
    /// order; none for a handler that has not run since the script went in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ran: Vec<Ran>,
}

/// The last op a handler ran. `rules::lang::lines` over the same source
/// says which line that is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ran {
    /// The handler's place in the script.
    pub handler: u16,
    pub op: u16,
    pub tick: u32,
}

// ---- rules.watch ----

/// A place in a handler's ops whose value is read:
/// `rules::lang::traced` over the script's source has them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spot {
    /// The handler's place in the script.
    pub handler: u16,
    /// The first op of what makes the value; for a loop, its own op.
    pub from: u16,
    /// The op after it; for a loop, the first of its body.
    pub at: u16,
    pub reg: u8,
    /// Counts the turns of a loop rather than reading the register.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub counts: bool,
}

/// `rules.watch`'s params.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WatchParams {
    /// The places to read, at most 4,096.
    #[serde(default)]
    pub marks: Vec<Spot>,
}

/// `rules.watch`'s answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Watched {
    /// The script's tick.
    #[serde(default)]
    pub tick: u32,
    /// The blob's SHA-256; none when no script runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    /// The ops that ran in the last ten seconds, since the first ask.
    #[serde(default)]
    pub ran: Vec<Stretch>,
    /// What each place asked for last held, in their order.
    #[serde(default)]
    pub values: Vec<Option<Held>>,
    /// The last thing each op did in the game.
    #[serde(default)]
    pub acts: Vec<Did>,
    /// The teams, in a game with teams.
    #[serde(default)]
    pub sides: Vec<Side>,
    #[serde(default)]
    pub players: Vec<Seat>,
}

/// The ops `from..to` of a handler, which last ran at one tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stretch {
    pub handler: u16,
    pub from: u16,
    pub to: u16,
    pub tick: u32,
}

/// A place's value: the register, or a loop's turns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    pub tick: u32,
    pub value: i32,
}

/// A call that did something: the API entry and its arguments as registers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Did {
    pub handler: u16,
    pub op: u16,
    pub tick: u32,
    pub entry: u16,
    pub args: Vec<i32>,
}

/// A team and its score for the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Side {
    pub team: u8,
    pub score: i32,
}

/// A player of the match.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seat {
    pub slot: u8,
    pub name: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bot: bool,
    pub team: u8,
    pub score: i32,
}

/// Who scores a running script's game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scoring {
    /// The script's VM is the game's one scorer.
    Script,
    /// The record's engine scores; no VM runs.
    Carrier,
}

/// One labelled thing of the map, as the host's census holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Labelled {
    /// The label's text.
    pub label: String,
    /// `object`, `flag`, `volume` or `spawn`.
    pub class: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<i32>,
    /// The placement's team designator, 0 to 7.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<u8>,
    /// The placement id `zone.id` reads: the block's number times 65,536
    /// (255 for a trigger volume) plus the entry's index.
    pub id: u32,
    /// The script declares a label of this text.
    pub declared: bool,
}

// ---- rules.zones ----

/// One zone the host built (docs/formats/game-markers/gametype-markers.md, "In a
/// script"): a netgame flag's, with the shape a script's `inside` tests, or
/// a trigger volume's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Zone {
    /// The placement id `zone.id` reads.
    pub id: u32,
    /// The label's text.
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<i32>,
    /// Which step of the order made the shape: `area` (the flag's own),
    /// `corners` (a hill's corner flags) or `default` (the cylinder); or
    /// `volume`, whose area is the upright box round the volume.
    pub shape: String,
    /// The area, in plain numbers: `{"radius": r, "below": b, "above": a}`
    /// or `{"path": [[x, y], ...], "below": b, "above": a}`, the path in
    /// offsets from `at`.
    pub area: serde_json::Value,
    /// The area's centre marker in world units: the flag, a hill's corners'
    /// middle, or the middle of a volume's floor.
    pub at: [f32; 3],
    /// This zone reports its players' enters and leaves; the other
    /// corners of a hill name the same zone and report none.
    pub reports: bool,
}

/// `rules.zones`' answer: the running script's zones, in id order; empty
/// when no script runs or the map has no flags and no named volumes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Zones {
    #[serde(default)]
    pub zones: Vec<Zone>,
}

// ---- rules.reload ----

/// How `rules.reload` may put the new blob in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReloadMode {
    /// In place when the state shape is the same, else restart.
    #[default]
    Auto,
    /// In place only: refused when the state shape changed.
    InPlace,
    /// Restart the game even when in place would do.
    Restart,
}

/// `rules.reload`'s params: the blob as base64 (`ir_b64`) or the source
/// (`source`, compiled by the game), exactly one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReloadParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ir_b64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default)]
    pub mode: ReloadMode,
}

/// What `rules.reload` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reloaded {
    /// The program was swapped between ticks; every slot value is kept.
    InPlace,
    /// The game was queued again on the same map and variant, the
    /// variant's script reference naming the new blob.
    Restarted,
}

impl Reloaded {
    pub fn name(self) -> &'static str {
        match self {
            Reloaded::InPlace => "in_place",
            Reloaded::Restarted => "restarted",
        }
    }
}

/// `rules.reload`'s answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReloadResult {
    pub mode: Reloaded,
    /// The new blob's SHA-256, 64 lowercase hex digits.
    pub hash: String,
    /// Why it could not go in place (empty for `in_place`, and for a
    /// restart the caller asked for).
    #[serde(default)]
    pub reasons: Vec<String>,
    /// The game tick the reload was made at.
    pub tick: u32,
}

/// `rules.state`'s record of the last reload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastReload {
    /// `in_place`, `restarted`, or `refused`.
    pub mode: String,
    /// The blob's hash, when it compiled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    pub tick: u32,
    /// Why not in place, or why refused.
    #[serde(default)]
    pub reasons: Vec<String>,
}

impl LastReload {
    pub fn of(r: &ReloadResult) -> LastReload {
        LastReload {
            mode: r.mode.name().into(),
            hash: Some(r.hash.clone()),
            tick: r.tick,
            reasons: r.reasons.clone(),
        }
    }

    pub fn refused(hash: Option<String>, tick: u32, why: String) -> LastReload {
        LastReload {
            mode: "refused".into(),
            hash,
            tick,
            reasons: vec![why],
        }
    }
}

/// The VM's op budget.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Budget {
    /// The tick the VM last began.
    pub tick: u32,
    /// Ops used in that tick so far.
    pub ops: u32,
    /// Ops a tick may use.
    pub limit: u32,
    /// The verifier's worst-tick estimate.
    pub worst_tick: u64,
}

/// One engine call the engine refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    /// The tick boundary the call was made at.
    pub tick: u32,
    /// The API entry's name (`score`, `end_round`, ...).
    pub call: String,
    pub error: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json, to_value};

    #[test]
    fn an_idle_state_names_only_its_reason() {
        let s = State {
            refused: Some("off".into()),
            ..Default::default()
        };
        assert_eq!(
            to_value(&s).unwrap(),
            json!({"running": false, "refused": "off", "pending": 0, "errors": []})
        );
        let back: State = from_value(json!({"running": false})).unwrap();
        assert_eq!(back, State::default());
    }

    #[test]
    fn a_blocked_state_lists_every_problem_and_the_labelled_things() {
        let s = State {
            refused: Some("blocked".into()),
            blocked: vec!["the map has no zone labelled \"goal\"; Siege needs exactly 1".into()],
            labelled: vec![Labelled {
                label: "territory".into(),
                class: "flag".into(),
                number: None,
                team: Some(1),
                id: 0x8_0003,
                declared: true,
            }],
            ..Default::default()
        };
        let v = to_value(&s).unwrap();
        assert_eq!(v["blocked"][0], json!("the map has no zone labelled \"goal\"; Siege needs exactly 1"));
        assert_eq!(
            v["labelled"][0],
            json!({"label": "territory", "class": "flag", "team": 1, "id": 524291, "declared": true})
        );
        assert_eq!(from_value::<State>(v).unwrap(), s);
    }

    #[test]
    fn zones_name_their_shape_and_area_in_plain_numbers() {
        let z = Zone {
            id: 0x8_0001,
            label: "hill_corner".into(),
            number: Some(0),
            shape: "area".into(),
            area: json!({"path": [[-4.0, -4.0], [4.0, -4.0], [0.0, 4.0]], "below": 0.5, "above": 1.5}),
            at: [10.0, 0.0, 0.0],
            reports: true,
        };
        let v = to_value(Zones { zones: vec![z.clone()] }).unwrap();
        assert_eq!(v["zones"][0]["shape"], json!("area"));
        assert_eq!(v["zones"][0]["area"]["path"][2], json!([0.0, 4.0]));
        assert_eq!(from_value::<Zones>(v).unwrap().zones, vec![z]);
        assert_eq!(from_value::<Zones>(json!({})).unwrap(), Zones::default());
        assert!(method::ALL.contains(&method::ZONES));
    }

    #[test]
    fn a_carrier_scored_state_names_its_scoring() {
        let s = State {
            running: true,
            script: Some("SWAT".into()),
            carrier: Some(2),
            scoring: Some(Scoring::Carrier),
            ..Default::default()
        };
        let v = to_value(&s).unwrap();
        assert_eq!(v["scoring"], json!("carrier"));
        assert!(v.get("budget").is_none() && v.get("options").is_none(), "{v}");
        assert_eq!(from_value::<State>(v).unwrap(), s);
        assert_eq!(to_value(Scoring::Script).unwrap(), json!("script"));
    }

    #[test]
    fn reload_params_take_a_blob_or_source_and_a_mode() {
        let p: ReloadParams = from_value(json!({"ir_b64": "AAAA"})).unwrap();
        assert_eq!(p.mode, ReloadMode::Auto);
        let p: ReloadParams = from_value(json!({"source": "x", "mode": "in_place"})).unwrap();
        assert_eq!((p.source.as_deref(), p.mode), (Some("x"), ReloadMode::InPlace));
        assert!(from_value::<ReloadParams>(json!({"mode": "sideways"})).is_err());
        assert!(from_value::<ReloadParams>(json!({"ir": "x"})).is_err());
        let r = ReloadResult {
            mode: Reloaded::Restarted,
            hash: "ab".repeat(32),
            reasons: vec!["player variable best changed".into()],
            tick: 9,
        };
        assert_eq!(
            to_value(&r).unwrap(),
            json!({"mode": "restarted", "hash": "ab".repeat(32), "reasons": ["player variable best changed"], "tick": 9})
        );
        assert_eq!(LastReload::of(&r).mode, "restarted");
    }
}
