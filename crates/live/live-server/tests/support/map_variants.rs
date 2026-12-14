//! Both homes execute these requests against their own event store: a
//! signed-in account publishes a Forge map variant, anyone reads it by id,
//! by base map and in the author's list, and the author takes it down
//! (docs/live/live-server/api/live-api-rules.md, "Map variants"). The native
//! server runs it on SQLite, the Worker on its SQL store, and both must
//! answer the same fields.
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use live_proto::{
    lxm,
    sign::{AccountRequest, KeyPair, issue_token},
};
use live_server::{Live, app::now};
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt;

/// The base map every document here edits: an invented retail hash.
pub const BASE: &str = "1111111111111111111111111111111111111111111111111111111111111111";

/// A map variant with no edits, as the game saves one.
pub fn document(title: &str, description: &str) -> Value {
    json!({
        "author": "Maker",
        "base": {"map": "fixture", "sha256": BASE},
        "builder": {"bots": 3, "forge_build": 1, "pathfind": 2},
        "description": description,
        "format": 1,
        "imports": [],
        "ops": [],
        "recipes": [],
        "sources": [],
        "title": title,
    })
}

async fn call(
    live: &Arc<Live>,
    method: &str,
    url: &str,
    bearer: Option<String>,
    body: Vec<u8>,
) -> (u16, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(url)
        .header("content-type", "application/json");
    if let Some(b) = bearer {
        req = req.header("authorization", format!("Bearer {b}"));
    }
    let res = live_server::http::router(live.clone())
        .oneshot(req.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    let status = res.status().as_u16();
    let bytes = to_bytes(res.into_body(), 4 << 20).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn account(live: &Arc<Live>, gamertag: &str) -> (KeyPair, String) {
    let key = KeyPair::generate();
    let (status, row) = call(
        live,
        "POST",
        "/v1/accounts",
        None,
        AccountRequest::sign(&key, gamertag, None, "live.test", now()).into_bytes(),
    )
    .await;
    assert_eq!(status, 201, "{row}");
    let issuer = row["id"].as_str().unwrap().to_string();
    (key, issuer)
}

pub async fn exercise(live: Arc<Live>) {
    let (key, issuer) = account(&live, "Maker").await;
    let bearer = |lxm: &str| issue_token(&key, &issuer, "live.test", lxm, now());
    let publish = |body: Value, who: Option<String>| {
        let live = live.clone();
        async move { call(&live, "POST", "/v1/map-variants", who, body.to_string().into_bytes()).await }
    };

    // Signed out: refused.
    let doc = document("Castle", "Hold the keep");
    let (status, _) = publish(json!({"document": doc}), None).await;
    assert_eq!(status, 401);

    // Signed in: published, with the fields the lists give.
    let (status, v) = publish(json!({"document": doc}), Some(bearer(lxm::CONTENT_WRITE))).await;
    assert_eq!(status, 201, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    assert_eq!(id.len(), 64);
    assert_eq!(v["name"], "Castle");
    assert_eq!(v["description"], "Hold the keep");
    assert_eq!(v["author"]["gamertag"], "Maker");
    assert_eq!(v["base_map"], "fixture");
    assert_eq!(v["base"], BASE);
    assert_eq!(v["tier"], "variant");
    assert_eq!(v["document_url"], format!("/v1/map-variants/{id}/document"));
    assert!(v.get("preview_url").is_none());

    // The same document again is the same variant.
    let (status, again) = publish(json!({"document": doc}), Some(bearer(lxm::CONTENT_WRITE))).await;
    assert_eq!(status, 200, "{again}");
    assert_eq!(again["id"], v["id"]);

    // The document may also travel as a string of itself.
    let other = document("Keep", "");
    let (status, v2) = publish(
        json!({"document": other.to_string()}),
        Some(bearer(lxm::CONTENT_WRITE)),
    )
    .await;
    assert_eq!(status, 201, "{v2}");

    // Refusals say why.
    for (doc, want) in [
        (document("", "x"), "must have a name"),
        (document("A name over sixteen characters", "x"), "at most 16"),
        (document("Cas\u{200B}tle", "x"), "does not show"),
        (document("Castle 2", "see https://example.net"), "may not hold a link"),
    ] {
        let (status, e) = publish(json!({"document": doc}), Some(bearer(lxm::CONTENT_WRITE))).await;
        assert_eq!(status, 400, "{e}");
        assert!(e["message"].as_str().unwrap().contains(want), "{e}");
    }
    let (status, e) = publish(
        json!({"document": {"title": "no"}}),
        Some(bearer(lxm::CONTENT_WRITE)),
    )
    .await;
    assert_eq!(status, 400, "{e}");
    // A document over 1 MiB.
    let big = document("Big", &"x".repeat(1 << 20));
    let (status, e) = publish(json!({"document": big}), Some(bearer(lxm::CONTENT_WRITE))).await;
    assert!(status == 400 || status == 413, "{status} {e}");

    // Reads: by id, the document, by base map, the author's list.
    let (status, read) = call(&live, "GET", &format!("/v1/map-variants/{id}"), None, vec![]).await;
    assert_eq!(status, 200, "{read}");
    assert_eq!(read, v);
    let (status, doc_back) = call(
        &live,
        "GET",
        &format!("/v1/map-variants/{id}/document"),
        None,
        vec![],
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(doc_back["title"], "Castle");
    let (status, list) = call(&live, "GET", &format!("/v1/map-variants?base={BASE}"), None, vec![]).await;
    assert_eq!(status, 200, "{list}");
    let names: Vec<&str> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Keep", "Castle"], "newest first");
    let (status, _) = call(&live, "GET", "/v1/map-variants", None, vec![]).await;
    assert_eq!(status, 400, "?base= is required");
    let (status, none) = call(
        &live,
        "GET",
        &format!("/v1/map-variants?base={}", "2".repeat(64)),
        None,
        vec![],
    )
    .await;
    assert_eq!(status, 200);
    assert!(none["items"].as_array().unwrap().is_empty());
    let (status, mine) = call(&live, "GET", "/v1/accounts/Maker/map-variants", None, vec![]).await;
    assert_eq!(status, 200, "{mine}");
    assert_eq!(mine["items"].as_array().unwrap().len(), 2);
    let (status, _) = call(&live, "GET", "/v1/accounts/Nobody/map-variants", None, vec![]).await;
    assert_eq!(status, 404);
    let (status, _) = call(&live, "GET", &format!("/v1/map-variants/{}", "3".repeat(64)), None, vec![]).await;
    assert_eq!(status, 404);

    // Only its author (or an admin) takes one down.
    let (other_key, other_issuer) = account(&live, "Other").await;
    let theirs = issue_token(&other_key, &other_issuer, "live.test", lxm::CONTENT_WRITE, now());
    let (status, _) = call(&live, "DELETE", &format!("/v1/map-variants/{id}"), Some(theirs), vec![]).await;
    assert_eq!(status, 403);
    let (status, gone) = call(
        &live,
        "DELETE",
        &format!("/v1/map-variants/{id}"),
        Some(bearer(lxm::CONTENT_WRITE)),
        vec![],
    )
    .await;
    assert_eq!(status, 200, "{gone}");
    let (status, _) = call(&live, "GET", &format!("/v1/map-variants/{id}"), None, vec![]).await;
    assert_eq!(status, 404);
    let (_, list) = call(&live, "GET", "/v1/accounts/Maker/map-variants", None, vec![]).await;
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
}
