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

pub async fn call(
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

pub async fn account(live: &Arc<Live>, gamertag: &str) -> (KeyPair, String) {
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

/// The `MapId` of the map the document `id` builds.
pub fn map_id(id: &str) -> String {
    live_proto::map_variants::map_id(BASE, id).unwrap().to_string()
}

/// The names in a list, in its order.
fn names(list: &Value) -> Vec<&str> {
    let items = list["items"].as_array().unwrap();
    items.iter().map(|i| i["name"].as_str().unwrap()).collect()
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
    assert_eq!(v["map_id"], map_id(&id), "the map a client builds from it");
    assert!(v.get("unlisted").is_none());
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

    // A document that takes another map's blocks is a map, not a variant:
    // refused, so no list has it.
    let mut map = document("A map", "");
    map["sources"] = json!([{"map": "other", "sha256": "2".repeat(64)}]);
    let (status, e) = publish(json!({"document": map}), Some(bearer(lxm::CONTENT_WRITE))).await;
    assert_eq!(status, 400, "{e}");
    assert!(e["message"].as_str().unwrap().contains("not a map variant"), "{e}");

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
    assert_eq!(names(&list), ["Keep", "Castle"], "newest first");
    for (query, want) in [("", 2), ("?map=Fixture", 2), ("?map=lockout", 0)] {
        let (status, list) = call(&live, "GET", &format!("/v1/map-variants{query}"), None, vec![]).await;
        assert_eq!(status, 200, "{list}");
        assert_eq!(names(&list).len(), want, "{query}");
    }
    let (status, _) = call(&live, "GET", "/v1/map-variants?base=fixture", None, vec![]).await;
    assert_eq!(status, 400, "?base= is a hash");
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

    // By the map it builds, which is all a session names.
    let by_map = |map: String| {
        let live = live.clone();
        async move { call(&live, "GET", &format!("/v1/map-variants/by-map/{map}"), None, vec![]).await }
    };
    let (status, read) = by_map(map_id(&id)).await;
    assert_eq!(status, 200, "{read}");
    assert_eq!(read, v);
    assert_eq!(by_map("4".repeat(64)).await.0, 404);
    assert_eq!(by_map("castle".into()).await.0, 404);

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
    // A session still on it is told so by name.
    let (status, e) = by_map(map_id(&id)).await;
    assert_eq!(status, 410, "{e}");
    assert_eq!(e["message"], "Castle is not available.");
    let (_, list) = call(&live, "GET", "/v1/accounts/Maker/map-variants", None, vec![]).await;
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
}

/// A lobby's variant: uploaded unlisted by its host, answered by id and by
/// the map it builds, and in no list until somebody lists it.
pub async fn unlisted(live: Arc<Live>) {
    let (host, host_id) = account(&live, "Host").await;
    let (player, player_id) = account(&live, "Player").await;
    let publish = |body: Value, key: &KeyPair, issuer: &str| {
        let live = live.clone();
        let bearer = issue_token(key, issuer, "live.test", lxm::CONTENT_WRITE, now());
        async move {
            let body = body.to_string().into_bytes();
            call(&live, "POST", "/v1/map-variants", Some(bearer), body).await
        }
    };
    let get = |url: String| {
        let live = live.clone();
        async move { call(&live, "GET", &url, None, vec![]).await }
    };
    let doc = document("Draft", "");
    let (status, v) = publish(json!({"document": doc, "unlisted": true}), &host, &host_id).await;
    assert_eq!(status, 201, "{v}");
    assert_eq!(v["unlisted"], true);
    let id = v["id"].as_str().unwrap().to_string();

    // Its members get it.
    assert_eq!(get(format!("/v1/map-variants/{id}")).await, (200, v.clone()));
    assert_eq!(get(format!("/v1/map-variants/by-map/{}", map_id(&id))).await, (200, v));
    let (status, back) = get(format!("/v1/map-variants/{id}/document")).await;
    assert_eq!((status, back["title"].as_str()), (200, Some("Draft")));

    // No list has it but its author's own, and nobody can keep it.
    let (_, list) = get(format!("/v1/map-variants?base={BASE}")).await;
    assert!(names(&list).is_empty(), "{list}");
    let (_, list) = get("/v1/accounts/Host/map-variants".into()).await;
    assert!(names(&list).is_empty(), "{list}");
    let host_list = |key: &KeyPair, issuer: &str| {
        let live = live.clone();
        let token = issue_token(key, issuer, "live.test", lxm::READ, now());
        async move { call(&live, "GET", "/v1/accounts/Host/map-variants", Some(token), vec![]).await }
    };
    let (status, list) = host_list(&host, &host_id).await;
    assert_eq!((status, names(&list)), (200, vec!["Draft"]));
    assert_eq!(list["items"][0]["unlisted"], true, "{list}");
    let (_, list) = host_list(&player, &player_id).await;
    assert!(names(&list).is_empty(), "{list}");
    let token = issue_token(&player, &player_id, "live.test", lxm::CONTENT_WRITE, now());
    let (status, _) = call(&live, "PUT", &format!("/v1/map-variants/{id}/saved"), Some(token), vec![]).await;
    assert_eq!(status, 404);

    // Uploading it for another lobby changes nothing.
    let (status, _) = publish(json!({"document": doc, "unlisted": true}), &player, &player_id).await;
    assert_eq!(status, 200);

    // Shared, it is listed as the account's that shared it, and a lobby's
    // upload does not hide it again.
    let (status, v) = publish(json!({"document": doc}), &player, &player_id).await;
    assert_eq!(status, 201, "{v}");
    assert!(v.get("unlisted").is_none());
    assert_eq!(v["author"]["gamertag"], "Player");
    let (status, _) = publish(json!({"document": doc, "unlisted": true}), &host, &host_id).await;
    assert_eq!(status, 200);
    let (_, list) = get(format!("/v1/map-variants?base={BASE}")).await;
    assert_eq!(names(&list), ["Draft"]);
    let (_, list) = get("/v1/accounts/Player/map-variants".into()).await;
    assert_eq!(names(&list), ["Draft"]);
    let (_, list) = get("/v1/accounts/Host/map-variants".into()).await;
    assert!(names(&list).is_empty(), "{list}");

    // Its author deletes an unlisted one from that list.
    let (status, v) = publish(json!({"document": document("Sketch", ""), "unlisted": true}), &host, &host_id).await;
    assert_eq!(status, 201, "{v}");
    let one = format!("/v1/map-variants/{}", v["id"].as_str().unwrap());
    let token = issue_token(&host, &host_id, "live.test", lxm::CONTENT_WRITE, now());
    assert_eq!(call(&live, "DELETE", &one, Some(token), vec![]).await.0, 200);
    let (_, list) = host_list(&host, &host_id).await;
    assert!(names(&list).is_empty(), "{list}");
}

/// A variant an admin took down stays down: its author cannot publish it
/// again and no lobby's upload brings it back. One its author deleted can.
pub async fn taken_down(live: Arc<Live>) {
    let (maker, maker_id) = account(&live, "Author").await;
    let (host, host_id) = account(&live, "Lobby").await;
    let (admin, admin_id) = account(&live, "Moderator").await;
    let xuid = |id: &str| live_proto::Xuid::parse(&id["acct:".len()..][..16]).unwrap();
    live.grant_admin_runtime(xuid(&admin_id), "Moderator");
    let send = |method: &'static str, url: String, body: Value, key: &KeyPair, issuer: &str| {
        let live = live.clone();
        let bearer = issue_token(key, issuer, "live.test", lxm::CONTENT_WRITE, now());
        async move {
            let body = body.to_string().into_bytes();
            call(&live, method, &url, Some(bearer), body).await
        }
    };
    let posts = || "/v1/map-variants".to_string();
    let listed = json!({"document": document("Rude", "")});
    let unlisted = json!({"document": document("Rude", ""), "unlisted": true});
    let (status, v) = send("POST", posts(), listed.clone(), &maker, &maker_id).await;
    assert_eq!(status, 201, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    let one = || format!("/v1/map-variants/{id}");

    // The author's own delete leaves it free to come back.
    assert_eq!(send("DELETE", one(), Value::Null, &maker, &maker_id).await.0, 200);
    assert_eq!(send("POST", posts(), unlisted.clone(), &maker, &maker_id).await.0, 201);
    assert_eq!(send("POST", posts(), listed.clone(), &maker, &maker_id).await.0, 201);

    // An admin's does not.
    assert_eq!(send("DELETE", one(), Value::Null, &admin, &admin_id).await.0, 200);
    for (body, key, issuer) in [(&unlisted, &host, &host_id), (&unlisted, &maker, &maker_id), (&listed, &maker, &maker_id)] {
        let (status, e) = send("POST", posts(), body.clone(), key, issuer).await;
        assert_eq!(status, 410, "{e}");
        assert_eq!(e["message"], "Rude was taken down by an admin");
    }
    let by_map = format!("/v1/map-variants/by-map/{}", map_id(&id));
    assert_eq!(call(&live, "GET", &by_map, None, vec![]).await.0, 410);

    // An admin puts it back.
    assert_eq!(send("POST", posts(), listed, &admin, &admin_id).await.0, 201);
    assert_eq!(call(&live, "GET", &by_map, None, vec![]).await.0, 200);
}

/// Download: another's variant joins the account's own list until it is
/// taken out, or its author takes it down.
pub async fn saved(live: Arc<Live>) {
    let (maker, maker_id) = account(&live, "Builder").await;
    let (player, player_id) = account(&live, "Guest").await;
    let mut ids = Vec::new();
    for (title, key, issuer) in [
        ("Castle", &maker, &maker_id),
        ("Keep", &maker, &maker_id),
        ("Mine", &player, &player_id),
    ] {
        let bearer = issue_token(key, issuer, "live.test", lxm::CONTENT_WRITE, now());
        let body = json!({"document": document(title, "saved")}).to_string().into_bytes();
        let (status, v) = call(&live, "POST", "/v1/map-variants", Some(bearer), body).await;
        assert_eq!(status, 201, "{v}");
        ids.push(v["id"].as_str().unwrap().to_string());
    }
    let keep = |method: &'static str, id: &str| {
        let live = live.clone();
        let url = format!("/v1/map-variants/{id}/saved");
        let bearer = issue_token(&player, &player_id, "live.test", lxm::CONTENT_WRITE, now());
        async move { call(&live, method, &url, Some(bearer), vec![]).await.0 }
    };
    let list = || {
        let live = live.clone();
        async move {
            let (status, list) = call(&live, "GET", "/v1/accounts/Guest/map-variants", None, vec![]).await;
            assert_eq!(status, 200, "{list}");
            names(&list).into_iter().map(str::to_owned).collect::<Vec<_>>()
        }
    };
    let (status, _) = call(&live, "PUT", &format!("/v1/map-variants/{}/saved", ids[0]), None, vec![]).await;
    assert_eq!(status, 401, "signed out");
    assert_eq!(keep("PUT", &"3".repeat(64)).await, 404);

    // Its own first, then the last saved. Twice is once, and its own is
    // already there.
    for id in [&ids[0], &ids[1], &ids[0], &ids[2]] {
        assert_eq!(keep("PUT", id).await, 200);
    }
    assert_eq!(list().await, ["Mine", "Keep", "Castle"]);
    // The author's list is as it was.
    let (_, theirs) = call(&live, "GET", "/v1/accounts/Builder/map-variants", None, vec![]).await;
    assert_eq!(names(&theirs), ["Keep", "Castle"]);

    assert_eq!(keep("DELETE", &ids[1]).await, 200);
    assert_eq!(keep("DELETE", &ids[1]).await, 200, "already out");
    assert_eq!(list().await, ["Mine", "Castle"]);
    let bearer = issue_token(&maker, &maker_id, "live.test", lxm::CONTENT_WRITE, now());
    let (status, _) = call(&live, "DELETE", &format!("/v1/map-variants/{}", ids[0]), Some(bearer), vec![]).await;
    assert_eq!(status, 200);
    assert_eq!(list().await, ["Mine"]);
}
