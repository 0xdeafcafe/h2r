//! Published Forge map variants (docs/extensions/forge/forge-map-variants-files.md,
//! "Live"; docs/live/live-server/api/live-api-rules.md, "Map variants"): a
//! variant is a whole Forge document (`forge_doc::ForgeDoc`, the variant
//! tier), kept by the document's own SHA-256 id as a server-signed
//! [`PUBLISHED`] event on the variant's [`stream`], and taken down by its
//! author or an admin with a [`DELETED`] tombstone on the same stream.
//! A preview picture, when there is one, is a content-store blob the event
//! names by hash.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Xuid;

/// `ForgePublished`: an account published a map variant (server-signed).
/// Data: [`Published`].
pub const PUBLISHED: &str = "ForgePublished";
/// `ForgeDeleted`: its author (or an admin) took it down. Data:
/// [`Deleted`].
pub const DELETED: &str = "ForgeDeleted";

/// Every event type of this module; only the server's own endpoints write
/// them.
pub const KINDS: [&str; 2] = [PUBLISHED, DELETED];

/// The prefix of every map variant's stream.
pub const STREAM_PREFIX: &str = "forge-";

/// The stream a map variant is kept on: `forge-<id>`.
pub fn stream(id: &str) -> String {
    format!("{STREAM_PREFIX}{id}")
}

/// The most a document is, as it travels: 1 MiB.
pub const MAX_DOCUMENT: usize = 1 << 20;
/// The most a preview picture is (the map packages' rule).
pub const MAX_PREVIEW: usize = 512 * 1024;
/// The most published map variants one account keeps (deleted ones do
/// not count).
pub const MAX_PER_AUTHOR: usize = 200;

/// `ForgePublished` data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Published {
    /// The document's SHA-256 id, lowercase hex.
    pub id: String,
    pub author: Xuid,
    /// The base map's name and the SHA-256 of its retail file.
    pub base_map: String,
    pub base: String,
    pub name: String,
    pub description: String,
    /// The document's tier name (`variant`).
    pub tier: String,
    /// What the document places and edits, by kind: `{"weapons": 3}`.
    pub counts: BTreeMap<String, u32>,
    /// The document, canonical JSON.
    pub document: String,
    /// The preview picture's content hash, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

/// `ForgeDeleted` data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deleted {
    pub id: String,
    pub by: Xuid,
}

/// A map variant's author.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Author {
    pub xuid: Xuid,
    #[serde(default)]
    pub gamertag: String,
}

/// A published map variant, as `GET /v1/map-variants/{id}` and the lists
/// give it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapVariant {
    pub id: String,
    pub name: String,
    pub description: String,
    pub author: Author,
    pub base_map: String,
    pub base: String,
    pub tier: String,
    pub counts: BTreeMap<String, u32>,
    /// When it was published (RFC 3339).
    pub created: String,
    /// `GET` this for the document.
    pub document_url: String,
    /// `GET` this for the preview picture, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_url: Option<String>,
}

/// The lists: newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapVariantList {
    pub items: Vec<MapVariant>,
}

/// Whether `s` is a map variant id: 64 lowercase hex digits.
pub fn valid_id(s: &str) -> bool {
    crate::rules::valid_hash(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streams_and_ids() {
        let id = "ab".repeat(32);
        assert!(valid_id(&id));
        assert!(!valid_id("ab"));
        assert_eq!(stream(&id), format!("forge-{id}"));
        assert!(KINDS.contains(&PUBLISHED));
    }
}
