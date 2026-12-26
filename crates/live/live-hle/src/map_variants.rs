//! Live Forge map variants, read by the game
//! (docs/extensions/forge/forge-map-variants-files.md, "Live"):
//!
//! - `GET /v1/accounts/{xuid}/map-variants`: the signed-in player's
//!   variants ([`LiveMapVariant`]), fetched into `live/` at sign-in;
//! - `GET /v1/map-variants/{id}/document`: one variant's document;
//! - `POST /v1/map-variants`: publishes one from this machine
//!   ([`upload_body`]), for the player's list or, `unlisted`, for the
//!   members of the lobby whose leader picked it (`share`, which deletes
//!   it again when the server listed it all the same).
//!
//! All go through the Live worker as the first account signed in on this
//! console, with a `read` token (`content.write` to publish), as the game variants do
//! ([`crate::game_variants`], whose [`FetchError`](crate::game_variants::FetchError)
//! says why a fetch has no answer). None touches guest memory.

use live_proto::Xuid;
use live_proto::map_variants::MapVariant;
use serde::Deserialize;

use crate::game_variants::FetchError;

/// The largest list read.
pub const MAX_LIST: usize = 1 << 20;
/// The largest document read: a map variant is at most 1 MiB.
pub const MAX_DOCUMENT: usize = 1 << 20;

/// Where a variant is published, under the API base.
pub const UPLOAD_PATH: &str = "/map-variants";

/// One row of the list, as `GET /v1/accounts/{who}/map-variants` gives it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct LiveMapVariant {
    /// The document's SHA-256 id.
    pub id: String,
    pub name: String,
    /// The base map's name.
    pub base_map: String,
    /// The player's own, kept for a lobby's members and in nobody else's
    /// list.
    #[serde(default)]
    pub unlisted: bool,
}

impl From<MapVariant> for LiveMapVariant {
    fn from(v: MapVariant) -> LiveMapVariant {
        LiveMapVariant { id: v.id, name: v.name, base_map: v.base_map, unlisted: v.unlisted }
    }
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

/// `/map-variants/{id}` under the API base.
pub fn variant_path(id: &str) -> String {
    format!("/map-variants/{id}")
}

/// `/map-variants/{id}/document` under the API base.
pub fn document_path(id: &str) -> String {
    format!("/map-variants/{id}/document")
}

/// The body that publishes `document` (canonical JSON, sent as the string
/// it is so its bytes keep their spelling).
pub fn upload_body(document: &str, unlisted: bool) -> String {
    serde_json::json!({"document": document, "unlisted": unlisted}).to_string()
}

/// Publishes the document `id` for a lobby's members alone, as `me`. `body`
/// is its unlisted [`upload_body`], and `ask` makes a request (method, path,
/// body). One Live has already is left as it is, whoever put it there. One
/// this upload put in the lists, on a server that does not keep it out of
/// them, is deleted again: the player shared it with a lobby, not everyone.
pub(crate) fn share(
    id: &str,
    body: &str,
    me: Xuid,
    ask: impl Fn(&str, &str, Option<&str>) -> Result<Vec<u8>, FetchError>,
) -> Result<LiveMapVariant, FetchError> {
    let read = |bytes: Vec<u8>| {
        serde_json::from_slice::<MapVariant>(&bytes)
            .map_err(|_| FetchError::Server("the server's answer did not parse".into()))
    };
    let one = variant_path(id);
    match ask("GET", &one, None) {
        Ok(bytes) => return read(bytes).map(LiveMapVariant::from),
        Err(FetchError::NotFound) => {}
        Err(e) => return Err(e),
    }
    let v = read(ask("POST", UPLOAD_PATH, Some(body))?)?;
    // Listed by another account in the meantime: not this upload's doing.
    if v.unlisted || v.author.xuid != me {
        return Ok(v.into());
    }
    match ask("DELETE", &one, None) {
        Ok(_) | Err(FetchError::NotFound) => Err(FetchError::Listed(None)),
        Err(e) => Err(FetchError::Listed(Some(e.to_string()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// A private upload the server lists is deleted again and says so; one
    /// that was on Live before it, or that another account put there, stays.
    #[test]
    fn a_private_upload_the_server_listed_is_deleted() {
        const ME: Xuid = Xuid(0x9000_0000_0000_0001);
        let id = "ab".repeat(32);
        let row = |author: Xuid, unlisted: bool| {
            serde_json::to_vec(&serde_json::json!({
                "id": id, "map_id": "cd".repeat(32), "name": "Castle", "description": "",
                "author": {"xuid": author, "gamertag": "Maker"}, "base_map": "fixture", "base": "11".repeat(32),
                "tier": "variant", "counts": {}, "created": "2026-12-20T10:00:00Z",
                "document_url": format!("/v1/map-variants/{id}/document"), "unlisted": unlisted,
            }))
            .unwrap()
        };
        let run = |held: Option<Vec<u8>>, posted: Vec<u8>, delete: Result<Vec<u8>, FetchError>| {
            let asked = RefCell::new(Vec::new());
            let got = share(&id, "{}", ME, |method, path, body| {
                asked.borrow_mut().push(method.to_owned());
                assert_eq!(body.is_some(), method == "POST");
                match method {
                    "POST" => assert_eq!(path, UPLOAD_PATH),
                    _ => assert_eq!(path, variant_path(&id)),
                }
                match method {
                    "GET" => held.clone().ok_or(FetchError::NotFound),
                    "POST" => Ok(posted.clone()),
                    _ => delete.clone(),
                }
            });
            (got.map(|v| v.unlisted), asked.into_inner().join(" "))
        };
        let ok = || Ok(Vec::new());
        assert_eq!(run(None, row(ME, true), ok()), (Ok(true), "GET POST".into()));
        assert_eq!(run(None, row(ME, false), ok()), (Err(FetchError::Listed(None)), "GET POST DELETE".into()));
        let (still_up, _) = run(None, row(ME, false), Err(FetchError::Offline));
        let why = still_up.unwrap_err().to_string();
        assert!(why.contains("could not be deleted: this machine is not connected"), "{why}");
        assert_eq!(run(None, row(Xuid(2), false), ok()), (Ok(false), "GET POST".into()));
        assert_eq!(run(Some(row(ME, false)), row(ME, false), ok()), (Ok(false), "GET".into()));
    }

    #[test]
    fn an_upload_sends_the_document_as_it_is_spelled() {
        let document = r#"{"title":"Castle","x":1}"#;
        let body: serde_json::Value = serde_json::from_str(&upload_body(document, true)).unwrap();
        assert_eq!(body["document"], document);
        assert_eq!(body["unlisted"], true);
    }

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
