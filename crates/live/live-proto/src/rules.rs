//! Game types (docs/live/live-server/api/live-api-rules.md "Game types",
//! docs/formats/rules/rules-presets.md): a game type is one `.rules` file,
//! its `use` modules and its presets, kept by its IR's SHA-256 as a
//! server-signed [`RULES_SAVED`] event on the game type's [`stream`]. The
//! IR leaves the presets out, so its author publishing the file again with
//! other presets or another [`Visibility`] appends a newer event to the
//! same stream; the newest is the game type. Its author (or an admin)
//! takes it down with a [`RULES_DELETED`] tombstone on the same stream.
//! The server compiles the source again on read, so the event holds the
//! source and its modules alone.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Xuid;

/// `RulesSaved`: an account published a game type that verifies
/// (server-signed). Data: [`Saved`].
pub const RULES_SAVED: &str = "RulesSaved";
/// `RulesDeleted`: its author (or an admin) took a game type down
/// (server-signed). Data: [`Deleted`].
pub const RULES_DELETED: &str = "RulesDeleted";

/// Every event type of this module; only the server's own endpoints write
/// them.
pub const KINDS: [&str; 2] = [RULES_SAVED, RULES_DELETED];

/// The prefix of every game type's stream.
pub const STREAM_PREFIX: &str = "rules-";

/// The stream a game type is published on: `rules-<hash>`.
pub fn stream(hash: &str) -> String {
    format!("{STREAM_PREFIX}{hash}")
}

/// The most source bytes a script holds (the compiler's own cap).
pub const MAX_SOURCE: usize = 256 * 1024;

/// The most game types one account keeps published (deleted ones do not
/// count).
pub const MAX_PER_AUTHOR: usize = 200;

/// Whether `s` is 64 lowercase hex digits.
pub fn valid_hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `RulesSaved` data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    /// The IR's SHA-256, lowercase hex.
    pub hash: String,
    /// The script's `rules "<name>"`.
    pub name: String,
    pub version: u16,
    /// Who published it first: only they publish it again.
    pub author: Xuid,
    pub source: String,
    /// The files `source` names with `use`, by name; with the source at
    /// most [`MAX_SOURCE`] bytes in all.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub modules: BTreeMap<String, String>,
    #[serde(default)]
    pub visibility: Visibility,
}

/// `RulesDeleted` data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deleted {
    pub hash: String,
    pub by: Xuid,
}

/// Who may see a game type in lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
    /// Listed on the author's profile and in their lists.
    #[default]
    Public,
    /// Readable by hash; listed only to its author.
    Unlisted,
}

/// One game type in `GET /v1/game-types?author=`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptSummary {
    pub hash: String,
    pub name: String,
    pub version: u16,
    pub author: Xuid,
    #[serde(default)]
    pub gamertag: String,
    /// When it was last published (RFC 3339).
    pub saved_at: String,
    pub position: u64,
    /// Its presets' names, in the file's order: each is a variant at
    /// `/v1/game-types/{hash}/presets/{name}/h2variant`.
    #[serde(default)]
    pub presets: Vec<String>,
    #[serde(default)]
    pub visibility: Visibility,
}

/// `GET /v1/game-types/{hash}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Script {
    #[serde(flatten)]
    pub summary: ScriptSummary,
    pub source: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub modules: BTreeMap<String, String>,
    /// The kinds of game its variants may play in, by the script policy
    /// (docs/formats/rules/rules-engine.md, "Roles, powers and
    /// capabilities"): `custom`, `hopper` and `ranked`, in that order, those
    /// its capabilities allow.
    #[serde(default)]
    pub eligible: Vec<String>,
    /// Each preset as the variant it makes, in the file's order.
    #[serde(default)]
    pub variants: Vec<PresetVariant>,
}

/// A preset's variant, in words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetVariant {
    pub name: String,
    /// The preset's `about`, else the script's.
    pub description: String,
    /// The record's settings, in words.
    #[serde(default)]
    pub settings: Vec<Setting>,
    /// `GET` this for the `.h2variant` file.
    pub bundle_url: String,
}

/// One row of a variant's settings in words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setting {
    pub label: String,
    pub value: String,
}

/// The path of a preset's `.h2variant`, its name percent-encoded as one
/// segment (a dot too, so no name reads as `.` or `..`).
pub fn preset_path(hash: &str, name: &str) -> String {
    let mut enc = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'~') {
            enc.push(b as char);
        } else {
            enc.push_str(&format!("%{b:02X}"));
        }
    }
    format!("/v1/game-types/{hash}/presets/{enc}/h2variant")
}

/// `GET /v1/game-types?author=`: newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptList {
    pub items: Vec<ScriptSummary>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_and_streams() {
        let h = "ab".repeat(32);
        assert!(valid_hash(&h));
        assert!(!valid_hash(&"AB".repeat(32)));
        assert!(!valid_hash("ab"));
        assert_eq!(stream(&h), format!("rules-{h}"));
        assert_eq!(
            preset_path(&h, "Team Slayer/2"),
            format!("/v1/game-types/{h}/presets/Team%20Slayer%2F2/h2variant")
        );
        assert_eq!(serde_json::to_value(Visibility::Unlisted).unwrap(), "unlisted");
        let v: Visibility = serde_json::from_value("public".into()).unwrap();
        assert_eq!(v, Visibility::Public);
    }

    #[test]
    fn wire_shapes() {
        let s = Script {
            summary: ScriptSummary {
                hash: "00".repeat(32),
                name: "Slayer".into(),
                version: 1,
                author: Xuid(0x0009_0000_0000_0001),
                gamertag: "Pete".into(),
                saved_at: "2026-11-21T00:00:00Z".into(),
                position: 4,
                presets: vec!["Pro".into()],
                visibility: Visibility::Unlisted,
            },
            source: "rules \"Slayer\" 1".into(),
            modules: BTreeMap::new(),
            eligible: vec!["custom".into()],
            variants: vec![PresetVariant {
                name: "Pro".into(),
                description: String::new(),
                settings: vec![Setting { label: "Score to win".into(), value: "50".into() }],
                bundle_url: preset_path(&"00".repeat(32), "Pro"),
            }],
        };
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["name"], "Slayer");
        assert_eq!(v["source"], "rules \"Slayer\" 1");
        assert_eq!(v["author"], "0009000000000001");
        assert_eq!(v["visibility"], "unlisted");
        assert_eq!(v["variants"][0]["settings"][0]["value"], "50");
        let back: Script = serde_json::from_value(v).unwrap();
        assert_eq!(back, s);
    }
}
