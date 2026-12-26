//! Published Forge map variants (docs/live/live-server/api/live-api-rules.md "Map variants"):
//! an account publishes a document, anyone reads it by id, by base map and
//! in the author's list, and a preview picture is a content blob the
//! variant names. Run on the native server; the parity suite runs the same
//! requests on the Worker's SQL store (`live-worker`, `worker_map_variants`).
use crate::common::*;
#[path = "support/map_variants.rs"]
pub(crate) mod parity;
use axum::{body::Body, http::Method, http::StatusCode};
use content_hash::Sha256;
use live_proto::lxm;
use live_server::store::{MemoryStore, Store};
use serde_json::{Value, json};
use std::sync::Arc;

/// The parity suite's map variant cases on the native server.
#[tokio::test]
async fn native_map_variants() {
    let h = harness().await;
    parity::exercise(h.live.clone()).await;
}

#[tokio::test]
async fn native_unlisted_map_variants() {
    let h = harness().await;
    parity::unlisted(h.live.clone()).await;
}

#[tokio::test]
async fn native_taken_down_map_variants() {
    let h = harness().await;
    parity::taken_down(h.live.clone()).await;
}

#[tokio::test]
async fn native_saved_map_variants() {
    let h = harness().await;
    parity::saved(h.live.clone()).await;
}

/// Two servers on one log publish a document at once: one publishes it, and
/// the other answers with that variant as one it did not publish (200), or
/// asks for another try when it is not what it was asked for.
#[tokio::test]
async fn of_two_servers_publishing_one_document_one_publishes_it() {
    let dir = temp_dir();
    let store: Arc<dyn Store> = Arc::new(MemoryStore::new());
    let open = async || {
        let identity = live_server::ServerIdentity::open(&dir, Some("live.test")).unwrap();
        live_server::Live::start(store.clone(), identity, live_server::Policy::default()).await.unwrap()
    };
    let (a, b) = (open().await, open().await);
    let (one, two) = (live_proto::Xuid(0x0009_0000_0000_0001), live_proto::Xuid(0x0009_0000_0000_0002));
    let castle = parity::document("Castle", "").to_string();
    let (first, second) = tokio::join!(
        a.publish_map_variant(one, castle.as_bytes(), None, false),
        b.publish_map_variant(two, castle.as_bytes(), None, false),
    );
    let ((first, new), (second, again)) = (first.unwrap(), second.unwrap());
    assert_eq!((new, again), (true, false));
    assert_eq!((second.id, second.author.xuid), (first.id, one));

    let keep = parity::document("Keep", "").to_string();
    let (first, second) = tokio::join!(
        a.publish_map_variant(one, keep.as_bytes(), None, true),
        b.publish_map_variant(two, keep.as_bytes(), None, false),
    );
    assert!(first.unwrap().1);
    assert_eq!(second.unwrap_err().code, live_proto::ErrorCode::Conflict);
    let _ = std::fs::remove_dir_all(&dir);
}

fn message(r: &Resp) -> String {
    r.json()["message"].as_str().unwrap_or("").to_string()
}

async fn publish(h: &Harness, me: &User, body: Value) -> Resp {
    h.call(
        Method::POST,
        "/v1/map-variants",
        &[
            ("content-type", "application/json".to_string()),
            h.bearer(me, lxm::CONTENT_WRITE),
        ],
        body.to_string(),
    )
    .await
}

async fn put(h: &Harness, me: &User, bytes: &[u8]) -> Sha256 {
    let hash = Sha256::of(bytes);
    let r = h
        .call(
            Method::PUT,
            &format!("/v1/content/{hash}"),
            &[h.bearer(me, lxm::CONTENT_WRITE)],
            Body::from(bytes.to_vec()),
        )
        .await;
    assert!(
        r.status == StatusCode::CREATED || r.status == StatusCode::OK,
        "{}",
        message(&r)
    );
    hash
}

#[tokio::test]
async fn a_preview_is_a_stored_png_or_jpeg_under_512_kb() {
    let store: Arc<dyn Store> = Arc::new(MemoryStore::new());
    let h = start(store, live_server::Policy::default()).await;
    h.live.set_data_dir(&h.dir);
    let me = h.create("Maker").await;
    let doc = parity::document("Castle", "Hold the keep");

    // Not uploaded yet.
    let unknown = Sha256::of(b"\x89PNG\r\n\x1a\nnever uploaded");
    let r = publish(&h, &me, json!({"document": doc, "preview": unknown.to_string()})).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", message(&r));
    assert!(message(&r).contains("PUT it to /v1/content first"), "{}", message(&r));

    // Not a picture.
    let text = put(&h, &me, b"just words").await;
    let r = publish(&h, &me, json!({"document": doc, "preview": text.to_string()})).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", message(&r));
    assert!(message(&r).contains("PNG or JPEG"), "{}", message(&r));

    // Over 512 KB.
    let mut big = b"\x89PNG\r\n\x1a\n".to_vec();
    big.resize(512 * 1024 + 1, 7);
    let hash = put(&h, &me, &big).await;
    let r = publish(&h, &me, json!({"document": doc, "preview": hash.to_string()})).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE, "{}", message(&r));
    assert!(message(&r).contains("512 KB"), "{}", message(&r));

    // A real one.
    let png = put(&h, &me, b"\x89PNG\r\n\x1a\nthe keep from the gate").await;
    let r = publish(&h, &me, json!({"document": doc, "preview": png.to_string()})).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", message(&r));
    assert_eq!(r.json()["preview_url"], format!("/v1/content/{png}"));
}

#[tokio::test]
async fn a_document_that_is_a_map_not_a_variant_is_refused() {
    let h = harness().await;
    let me = h.create("Maker").await;
    let mut doc = parity::document("Castle", "x");
    // A source map makes it a Forge map, which is not shared as a variant.
    doc["sources"] = json!([{"map": "other", "sha256": "2".repeat(64)}]);
    let r = publish(&h, &me, json!({"document": doc})).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", message(&r));
    assert!(message(&r).contains("not a map variant"), "{}", message(&r));
}
