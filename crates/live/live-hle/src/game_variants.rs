//! Live game types and their presets, read by the game
//! (docs/formats/rules/rules-engine.md, "Live game variants in the game"):
//!
//! - `GET /v1/game-types?author=<xuid>` ([`list_path`]): the signed-in
//!   player's game types, each with its presets' names
//!   (`live_proto::rules::ScriptSummary`), for the custom-game variant list;
//! - `GET /v1/game-types/{hash}/presets/{name}/h2variant` ([`preset_path`]):
//!   one preset as a whole `.h2variant` file (the record, the script's IR
//!   and source, its author), and `GET /v1/game-types/{hash}/h2variant`
//!   (the same with no name): a game type's own variant, for one with no
//!   presets.
//!
//! Each goes through the Live worker as the first account signed in on this
//! console, with a `read` token, and the caller waits a bounded time
//! ([`crate::Hle::my_game_types`], [`crate::Hle::fetch_preset_variant`]).
//! None touches guest memory. Files are returned as the server sent them;
//! the caller checks them.

/// The largest game type list read.
pub const MAX_LIST: usize = 1 << 20;
/// The largest preset file read: its source and modules (at most
/// [`live_proto::rules::MAX_SOURCE`] bytes), the IR as base64 and the
/// record, with room for JSON escapes.
pub const MAX_PRESET_FILE: usize = 2 * live_proto::rules::MAX_SOURCE + 128 * 1024;

/// Why a fetch has no answer, by name.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FetchError {
    #[error("this machine is not connected to a Live server")]
    Offline,
    #[error("no player is signed in to Live")]
    NotSignedIn,
    #[error("the Live client is busy")]
    Busy,
    #[error("the Live server did not answer within {0} ms")]
    Timeout(u128),
    #[error("the Live server has no such file")]
    NotFound,
    #[error("the Live server refused: {0}")]
    Server(String),
    #[error("{0:?} is not a 64-digit lowercase SHA-256")]
    BadHash(String),
    /// A private upload the server listed for everyone: deleted again, or
    /// why it could not be.
    #[error("the Live server listed it for everyone, and {}", .0.as_ref().map_or_else(|| "it was deleted again".to_owned(), |why| format!("it could not be deleted: {why}")))]
    Listed(Option<String>),
}

/// `/game-types?author={xuid}` under the API base.
pub fn list_path(xuid: live_proto::Xuid) -> String {
    format!("/game-types?author={xuid}")
}

/// `/game-types/{hash}/presets/{name}/h2variant` under the API base, the
/// name percent-encoded as one path segment (a name may hold spaces;
/// a dot is escaped too, so no name reads as `.` or `..`); with no name,
/// `/game-types/{hash}/h2variant`, the game type's own variant.
pub fn preset_path(hash: &str, name: Option<&str>) -> String {
    let Some(name) = name else {
        return format!("/game-types/{hash}/h2variant");
    };
    let mut segment = String::with_capacity(name.len());
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'~') {
            segment.push(b as char);
        } else {
            segment.push_str(&format!("%{b:02X}"));
        }
    }
    format!("/game-types/{hash}/presets/{segment}/h2variant")
}

/// Whether `hash` is 64 lowercase hex digits.
pub fn valid_hash(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_hashes() {
        let h = "ab".repeat(32);
        assert!(valid_hash(&h));
        assert!(!valid_hash(&h.to_uppercase()));
        assert!(!valid_hash("abc"));
        assert_eq!(
            list_path(live_proto::Xuid(0x9000_0000_0000_0001)),
            "/game-types?author=9000000000000001"
        );
        assert_eq!(
            preset_path(&h, Some("Team Slayer")),
            format!("/game-types/{h}/presets/Team%20Slayer/h2variant")
        );
        assert_eq!(
            preset_path(&h, Some("../a/b?c")),
            format!("/game-types/{h}/presets/%2E%2E%2Fa%2Fb%3Fc/h2variant")
        );
        assert_eq!(preset_path(&h, None), format!("/game-types/{h}/h2variant"));
    }

    #[test]
    fn a_game_type_list_parses_as_the_server_sends_it() {
        let l: live_proto::rules::ScriptList = serde_json::from_str(&format!(
            r#"{{"items":[{{"hash":"{}","name":"Juggernaut Tag","version":1,
            "author":"9000000000000001","gamertag":"Alex","saved_at":"2026-12-16T00:00:00Z",
            "position":7,"presets":["Pro","Team Slayer"],"visibility":"unlisted"}}]}}"#,
            "ab".repeat(32)
        ))
        .unwrap();
        assert_eq!(l.items.len(), 1);
        assert_eq!(l.items[0].gamertag, "Alex");
        assert_eq!(l.items[0].position, 7);
        assert_eq!(l.items[0].presets, ["Pro", "Team Slayer"]);
    }
}
