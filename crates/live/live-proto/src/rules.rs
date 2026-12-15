//! Game types (docs/live/live-server/api/live-api-rules.md "Game types",
//! docs/formats/rules/rules-presets.md): a game type is one `.rules` file,
//! its `use` modules and its presets, kept by its IR's SHA-256 as a
//! server-signed [`RULES_SAVED`] event on the game type's [`stream`]. The
//! IR leaves the presets out, so its author publishing the file again with
//! other presets appends a newer event to the same stream; the newest is
//! the game type. The server compiles the source again on read, so the
//! event holds the source and its modules alone.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Xuid;

/// `RulesSaved`: an account published a game type that verifies
/// (server-signed). Data: [`Saved`].
pub const RULES_SAVED: &str = "RulesSaved";

/// Every event type of this module; only the server's own endpoints write
/// them.
pub const KINDS: [&str; 1] = [RULES_SAVED];

/// The prefix of every game type's stream.
pub const STREAM_PREFIX: &str = "rules-";

/// The stream a game type is published on: `rules-<hash>`.
pub fn stream(hash: &str) -> String {
    format!("{STREAM_PREFIX}{hash}")
}

/// The most source bytes a script holds (the compiler's own cap).
pub const MAX_SOURCE: usize = 256 * 1024;

/// The most game types one account publishes.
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
}

/// `GET /v1/game-types/{hash}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Script {
    #[serde(flatten)]
    pub summary: ScriptSummary,
    pub source: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub modules: BTreeMap<String, String>,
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
            },
            source: "rules \"Slayer\" 1".into(),
            modules: BTreeMap::new(),
        };
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["name"], "Slayer");
        assert_eq!(v["source"], "rules \"Slayer\" 1");
        assert_eq!(v["author"], "0009000000000001");
        let back: Script = serde_json::from_value(v).unwrap();
        assert_eq!(back, s);
    }
}
