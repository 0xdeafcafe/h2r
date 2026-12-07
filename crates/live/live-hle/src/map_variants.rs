//! Live Forge map variants, read by the game
//! (docs/extensions/forge/forge-map-variants-files.md, "Live"):
//!
//! - `GET /v1/accounts/{xuid}/map-variants`: the signed-in player's
//!   variants ([`LiveMapVariant`]), fetched into `live/` at sign-in;
//! - `GET /v1/map-variants/{id}/document`: one variant's document.
//!
//! Both go through the Live worker as the first account signed in on this
//! console, with a `read` token, as the game variants do
//! ([`crate::game_variants`], whose [`FetchError`](crate::game_variants::FetchError)
//! says why a fetch has no answer). Neither touches guest memory.

use serde::Deserialize;

/// The largest list read.
pub const MAX_LIST: usize = 1 << 20;
/// The largest document read: a map variant is at most 1 MiB.
pub const MAX_DOCUMENT: usize = 1 << 20;

/// One row of the list, as `GET /v1/accounts/{who}/map-variants` gives it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct LiveMapVariant {
    /// The document's SHA-256 id.
    pub id: String,
    pub name: String,
    /// The base map's name.
    pub base_map: String,
}

/// The list's answer.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct MapVariantList {
    pub items: Vec<LiveMapVariant>,
}

/// `/accounts/{xuid}/map-variants` under the API base.
pub fn list_path(xuid: live_proto::Xuid) -> String {
    format!("/accounts/{xuid}/map-variants")
}

/// `/map-variants/{id}/document` under the API base.
pub fn document_path(id: &str) -> String {
    format!("/map-variants/{id}/document")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_the_list_as_the_server_sends_it() {
        let id = "ab".repeat(32);
        assert_eq!(document_path(&id), format!("/map-variants/{id}/document"));
        assert_eq!(
            list_path(live_proto::Xuid(0x9000_0000_0000_0001)),
            "/accounts/9000000000000001/map-variants"
        );
        let l: MapVariantList = serde_json::from_str(&format!(
            r#"{{"items":[{{"id":"{id}","name":"Castle","author":{{"xuid":"9000000000000001","gamertag":"Alex"}},
            "base_map":"fixture","base":"{id}","tier":"variant","counts":{{}},"created":"2026-12-07T00:00:00Z",
            "document_url":"/v1/map-variants/{id}/document"}}]}}"#
        ))
        .unwrap();
        assert_eq!(l.items[0].base_map, "fixture");
    }
}
