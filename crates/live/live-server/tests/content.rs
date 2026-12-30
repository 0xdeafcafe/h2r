//! The content store for custom maps (docs/formats/content/maps.md §5, docs/live/live-server/api/live-api.md
//! "Custom maps", docs/live/live-server/admin/live-admin.md "Custom content"), through the router.
//! Every byte here is invented: the "maps" are a `daeh` tag and filler.
use crate::common::*;

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, StatusCode};
use content::manifest::{Layer, ResultInfo};
use content::{Manifest, MapId};
use content_hash::Sha256;
use live_proto::lxm;
use live_proto::maps::{MAP_PUBLISHED, MapDocument, package_stream};
use live_proto::session::{NewSession, Slots};
use live_proto::sign::EventBody;
use live_server::content::{ContentLimits, RETAIL_FILE};
use live_server::store::{MemoryStore, Store};
use live_server::{Policy, filestore::FileStore};
use serde_json::{Value, json};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nnot really an image";

fn sha(bytes: &[u8]) -> Sha256 {
    Sha256::of(bytes)
}

fn small() -> Policy {
    Policy {
        content: ContentLimits {
            layer_bytes: 64,
            map_bytes: 256,
            quota_bytes: 400,
            upload_rate: (100.0, 100),
        },
        ..Policy::default()
    }
}

async fn content_harness(policy: Policy) -> Harness {
    let h = start(Arc::new(MemoryStore::new()), policy).await;
    h.live.set_data_dir(&h.dir);
    h
}

async fn put(h: &Harness, u: &User, hash: &Sha256, bytes: &[u8]) -> Resp {
    h.call(
        Method::PUT,
        &format!("/v1/content/{hash}"),
        &[h.bearer(u, lxm::CONTENT_WRITE)],
        Body::from(bytes.to_vec()),
    )
    .await
}

async fn upload(h: &Harness, u: &User, bytes: &[u8]) -> Sha256 {
    let hash = sha(bytes);
    let r = put(h, u, &hash, bytes).await;
    assert!(
        r.status == StatusCode::CREATED || r.status == StatusCode::OK,
        "{}: {}",
        r.status,
        String::from_utf8_lossy(&r.body)
    );
    hash
}

#[tokio::test]
async fn content_download_delivers_a_chunk_before_the_whole_object() {
    use axum::http::{Request, header};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    let h = content_harness(Policy::default()).await;
    let user = h.create("Publisher").await;
    let bytes = vec![7; 256 * 1024];
    let hash = upload(&h, &user, &bytes).await;
    let resp = h
        .app
        .clone()
        .oneshot(
            Request::get(format!("/v1/content/{hash}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers()[header::CONTENT_LENGTH],
        bytes.len().to_string()
    );
    assert_eq!(resp.headers()[header::ETAG], format!("\"{hash}\""));
    let mut body = resp.into_body();
    let first = body.frame().await.unwrap().unwrap().into_data().unwrap();
    assert!(
        !first.is_empty() && first.len() < bytes.len(),
        "one frame held the whole blob"
    );
    let rest = body.collect().await.unwrap().to_bytes();
    assert_eq!(first.as_ref(), &bytes[..first.len()]);
    assert_eq!(rest.as_ref(), &bytes[first.len()..]);
}

/// A Lockout mod: one invented patch over an invented base hash.
fn manifest(patch: &[u8]) -> Manifest {
    let mut m = Manifest::retail("lockout", Sha256([0x11; 32]));
    m.package.name = "Lockout Snipers".into();
    m.package.description = Some("snipers only".into());
    m.patches = vec![Layer {
        file: "snipers.ips".into(),
        sha256: sha(patch),
    }];
    m
}

fn signed(u: &User, doc: &MapDocument) -> String {
    let id = MapId::of(&doc.manifest);
    EventBody::at_unix(
        &u.key,
        &u.author,
        &package_stream(&id),
        MAP_PUBLISHED,
        serde_json::to_value(doc).unwrap(),
        now(),
    )
    .sign(&u.key)
}

async fn publish(h: &Harness, u: &User, doc: &MapDocument) -> Resp {
    h.call(
        Method::PUT,
        "/v1/maps",
        &[h.bearer(u, lxm::CONTENT_WRITE)],
        signed(u, doc),
    )
    .await
}

fn doc(m: Manifest) -> MapDocument {
    MapDocument::new(m, None)
}

fn moderator(h: &Harness) -> (&'static str, String) {
    (
        "authorization",
        format!(
            "Bearer {}",
            h.token(&h.operator, "server:live.test", lxm::CONTENT_MODERATE)
        ),
    )
}

async fn moderate(h: &Harness, what: &str, id: &str, action: &str) -> Resp {
    h.call(
        Method::POST,
        &format!("/v1/admin/{what}/{id}/{action}"),
        &[moderator(h)],
        Body::empty(),
    )
    .await
}

fn session(flags: &str, hopper: Option<u32>, map_id: Option<MapId>) -> NewSession {
    NewSession {
        addr: Some("192.168.2.4".parse().unwrap()),
        port: 3074,
        host_address: vec![0; 36],
        slots: Slots {
            public_filled: 1,
            public_open: 7,
            ..Default::default()
        },
        attributes: BTreeMap::new(),
        flags: flags.into(),
        hopper_id: hopper,
        map: Some("lockout".into()),
        name: None,
        language: None,
        visibility: Default::default(),
        map_id,
        skulls: None,
        campaign: None,
        ping_ms: None,
        variant_ext: None,
        rules: None,
        firefight: None,
        browser: None,
    }
}

async fn advertise(h: &Harness, u: &User, s: &NewSession) -> Resp {
    h.call(
        Method::POST,
        "/v1/sessions",
        &[
            h.bearer(u, lxm::SESSIONS_WRITE),
            ("content-type", "application/json".into()),
        ],
        Body::from(serde_json::to_vec(s).unwrap()),
    )
    .await
}

#[tokio::test]
async fn blobs_are_checked_stored_once_and_served() {
    let h = content_harness(small()).await;
    let u = h.create("Modder").await;
    let bytes = b"PATCH invented bytes".as_slice();
    let hash = sha(bytes);

    // Signed writes only, by an account.
    let anon = h
        .call(
            Method::PUT,
            &format!("/v1/content/{hash}"),
            &[],
            Body::from(bytes),
        )
        .await;
    assert_eq!(anon.status, StatusCode::UNAUTHORIZED);
    let wrong = h
        .call(
            Method::PUT,
            &format!("/v1/content/{hash}"),
            &[h.bearer(&u, lxm::EVENTS_WRITE)],
            Body::from(bytes),
        )
        .await;
    assert_eq!(
        wrong.status,
        StatusCode::UNAUTHORIZED,
        "token for another method"
    );

    // The body must hash to the path.
    let r = put(&h, &u, &sha(b"something else"), bytes).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.error());
    let r = put(&h, &u, &hash, bytes).await;
    assert_eq!(r.status, StatusCode::CREATED);
    assert_eq!(r.json()["size"], bytes.len());
    assert_eq!(r.json()["stored"], true);
    // Again: already there, nothing rewritten.
    let r = put(&h, &u, &hash, bytes).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json()["stored"], false);

    let path = h
        .dir
        .join("content")
        .join(&hash.to_string()[..2])
        .join(hash.to_string());
    assert_eq!(
        std::fs::read(&path).unwrap(),
        bytes,
        "<data>/content/<aa>/<hash>"
    );
    // Uploads stream to their key: no temporary files, then or now.
    assert!(
        std::fs::read_dir(h.dir.join("tmp")).map_or(true, |mut d| d.next().is_none()),
        "no temporary files left"
    );

    let got = h.get(&format!("/v1/content/{hash}")).await;
    assert_eq!(got.status, StatusCode::OK);
    assert_eq!(got.body, bytes);
    assert_eq!(got.headers["etag"].to_str().unwrap(), format!("\"{hash}\""));
    assert_eq!(
        h.get(&format!("/v1/content/{}", sha(b"never")))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        h.get("/v1/content/nothex").await.status,
        StatusCode::NOT_FOUND
    );
    // The metadata is a server-signed event on the blob's stream.
    let ev = h
        .get(&format!("/v1/events?stream=content-{hash}"))
        .await
        .json();
    assert_eq!(ev["items"][0]["type"], "ContentStored");
    assert_eq!(ev["items"][0]["data"]["uploader"], u.xuid.to_string());
    assert_eq!(ev["items"][0]["author"], "server:live.test");
}

#[tokio::test]
async fn caps_quota_and_upload_switch() {
    let h = content_harness(small()).await;
    let u = h.create("Modder").await;
    // A layer is at most 64 bytes here; a whole map ("daeh" first) 256.
    let layer = vec![b'p'; 65];
    let r = put(&h, &u, &sha(&layer), &layer).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE, "{}", r.error());
    let mut map = b"daeh".to_vec();
    map.resize(200, 7);
    upload(&h, &u, &map).await;
    let mut big = b"daeh".to_vec();
    big.resize(257, 8);
    let r = put(&h, &u, &sha(&big), &big).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
    // Quota: 400 bytes per account; 200 used.
    let mut map2 = b"daeh".to_vec();
    map2.resize(201, 9);
    let r = put(&h, &u, &sha(&map2), &map2).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(r.error().contains("quota") || r.json()["message"].as_str().unwrap().contains("quota"));
    // Another account has its own.
    let other = h.create("Other").await;
    upload(&h, &other, &map2).await;
    // Deleting frees the quota.
    let first = sha(&map);
    assert_eq!(
        moderate(&h, "content", &first.to_string(), "delete")
            .await
            .status,
        StatusCode::OK
    );
    let mut map3 = b"daeh".to_vec();
    map3.resize(150, 3);
    upload(&h, &u, &map3).await;

    // An admin switches an account's uploads off, and on again.
    let off = h
        .call(
            Method::PUT,
            "/v1/admin/uploads/Modder",
            &[moderator(&h)],
            json!({"allowed": false}).to_string(),
        )
        .await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.error());
    let r = put(&h, &u, &sha(b"PATCH x"), b"PATCH x").await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let not_admin = h
        .call(
            Method::PUT,
            "/v1/admin/uploads/Modder",
            &[h.bearer(&other, lxm::CONTENT_MODERATE)],
            json!({"allowed": true}).to_string(),
        )
        .await;
    assert_eq!(not_admin.status, StatusCode::FORBIDDEN);
    let on = h
        .call(
            Method::PUT,
            "/v1/admin/uploads/Modder",
            &[moderator(&h)],
            json!({"allowed": true}).to_string(),
        )
        .await;
    assert_eq!(on.status, StatusCode::OK);
    upload(&h, &u, b"PATCH x").await;
}

#[tokio::test]
async fn uploads_have_a_per_account_rate() {
    let mut p = small();
    p.content.upload_rate = (0.001, 2);
    let h = content_harness(p).await;
    let u = h.create("Modder").await;
    upload(&h, &u, b"PATCH 1").await;
    upload(&h, &u, b"PATCH 2").await;
    let r = put(&h, &u, &sha(b"PATCH 3"), b"PATCH 3").await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    let other = h.create("Other").await;
    upload(&h, &other, b"PATCH 3").await;
}

#[tokio::test]
async fn retail_bytes_are_never_kept() {
    let h = content_harness(small()).await;
    let u = h.create("Modder").await;
    // The operator's list: sha256sum output, invented here.
    let mut retail = b"daeh".to_vec();
    retail.resize(100, 0x5a);
    let retail_hash = sha(&retail);
    std::fs::write(
        h.dir.join(RETAIL_FILE),
        format!("# the disc\n{retail_hash}  lockout.map\n"),
    )
    .unwrap();
    let r = put(&h, &u, &retail_hash, &retail).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.error());
    assert!(
        !h.dir
            .join("content")
            .join(&retail_hash.to_string()[..2])
            .exists()
    );

    // A manifest that is only a retail base shares nothing.
    let bare = Manifest::retail("lockout", retail_hash);
    let r = publish(&h, &u, &doc(bare.clone())).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.error());
    // Nor one that names a retail map as its layer.
    let mut m = bare;
    m.base.derived = true;
    m.base.sha256 = None;
    m.patches = vec![Layer {
        file: "lockout.map".into(),
        sha256: retail_hash,
    }];
    let r = publish(&h, &u, &doc(m)).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn packages_are_signed_checked_and_listed() {
    let h = content_harness(small()).await;
    let u = h.create("Modder").await;
    let patch = b"PATCH snipers".as_slice();
    let mut m = manifest(patch);
    m.package.image = Some("preview.png".into());
    m.result = Some(ResultInfo {
        geometry: Some(Sha256([0x22; 32])),
    });
    let id = MapId::of(&m);
    let d = MapDocument::new(m.clone(), Some(sha(PNG)));

    // Layers first.
    let r = publish(&h, &u, &d).await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.error());
    assert!(
        r.json()["message"]
            .as_str()
            .unwrap()
            .contains("snipers.ips")
    );
    upload(&h, &u, patch).await;
    let r = publish(&h, &u, &d).await;
    assert_eq!(r.status, StatusCode::CONFLICT, "the image too");
    // An image must be a PNG or JPEG.
    let gif = b"GIF89a invented".as_slice();
    upload(&h, &u, gif).await;
    let bad = MapDocument::new(m.clone(), Some(sha(gif)));
    assert_eq!(publish(&h, &u, &bad).await.status, StatusCode::BAD_REQUEST);
    upload(&h, &u, PNG).await;
    // The manifest names an image exactly when the document gives one.
    let none = MapDocument::new(m.clone(), None);
    assert_eq!(publish(&h, &u, &none).await.status, StatusCode::BAD_REQUEST);
    // Signed by someone else, or on the wrong stream: refused.
    let other = h.create("Other").await;
    let forged = h
        .call(
            Method::PUT,
            "/v1/maps",
            &[h.bearer(&other, lxm::CONTENT_WRITE)],
            signed(&u, &d),
        )
        .await;
    assert_eq!(forged.status, StatusCode::FORBIDDEN);
    let wrong_stream = EventBody::at_unix(
        &u.key,
        &u.author,
        &package_stream(&MapId([9; 32])),
        MAP_PUBLISHED,
        serde_json::to_value(&d).unwrap(),
        now(),
    )
    .sign(&u.key);
    let r = h
        .call(
            Method::PUT,
            "/v1/maps",
            &[h.bearer(&u, lxm::CONTENT_WRITE)],
            wrong_stream,
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    // An invalid manifest.
    let mut broken = d.clone();
    broken.manifest.base.map = "../lockout".into();
    assert_eq!(
        publish(&h, &u, &broken).await.status,
        StatusCode::BAD_REQUEST
    );

    let r = publish(&h, &u, &d).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.json());
    let body = r.json();
    assert_eq!(body["map"]["map_id"], id.to_string());
    assert_eq!(body["missing"], json!([]));

    let got = h.get(&format!("/v1/maps/{id}")).await.json();
    let map = &got["map"];
    assert_eq!(map["name"], "Lockout Snipers");
    assert_eq!(map["description"], "snipers only");
    assert_eq!(map["author"]["gamertag"], "Modder");
    assert_eq!(map["author"]["xuid"], u.xuid.to_string());
    assert_eq!(map["base"]["map"], "lockout");
    assert_eq!(map["base"]["derived"], false);
    assert_eq!(map["layers"][0]["kind"], "patch");
    assert_eq!(map["layers"][0]["size"], patch.len());
    assert_eq!(map["size"], patch.len());
    assert!(map["image"].is_null(), "a signed manifest cannot publish an unchecked image");
    assert_eq!(map["manifest"]["package"]["image"], "preview.png");
    assert_eq!(map["geometry"], Sha256([0x22; 32]).to_string());
    assert_eq!(map["manifest"]["patch"][0]["file"], "snipers.ips");
    let img = h.get(&format!("/v1/maps/{id}/image")).await;
    assert_eq!(img.status, StatusCode::NOT_FOUND);
    assert_eq!(
        h.get(&format!("/v1/content/{}", sha(PNG))).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        h.get(&format!("/v1/maps/{}", MapId([1; 32]))).await.status,
        StatusCode::NOT_FOUND
    );

    // The author again: the same answer; someone else: taken.
    assert_eq!(publish(&h, &u, &d).await.status, StatusCode::OK);
    let theirs = publish(&h, &other, &d).await;
    assert_eq!(theirs.status, StatusCode::CONFLICT);

    // A second package, on Midship, by the other account.
    upload(&h, &other, b"PATCH midship").await;
    let mut m2 = manifest(b"PATCH midship");
    m2.base.map = "midship".into();
    m2.package.name = "Midship Night".into();
    assert_eq!(
        publish(&h, &other, &doc(m2.clone())).await.status,
        StatusCode::CREATED
    );
    let names = |v: &Value| -> Vec<String> {
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["name"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(
        names(&h.get("/v1/maps").await.json()),
        ["Midship Night", "Lockout Snipers"]
    );
    assert_eq!(
        names(&h.get("/v1/maps?base=LOCKOUT").await.json()),
        ["Lockout Snipers"]
    );
    assert_eq!(
        names(&h.get("/v1/maps?author=Other").await.json()),
        ["Midship Night"]
    );
    let page = h.get("/v1/maps?limit=1").await.json();
    assert_eq!(names(&page), ["Midship Night"]);
    let next = page["next"].as_str().unwrap();
    assert_eq!(
        names(
            &h.get(&format!("/v1/maps?limit=1&cursor={next}"))
                .await
                .json()
        ),
        ["Lockout Snipers"]
    );

    // Deleting a layer leaves the package listing it as missing.
    let patch_hash = sha(patch);
    moderate(&h, "content", &patch_hash.to_string(), "delete").await;
    let got = h.get(&format!("/v1/maps/{id}")).await.json();
    assert_eq!(got["missing"], json!([patch_hash.to_string()]));
}

#[tokio::test]
async fn moderation_hides_deletes_blocks_and_refuses_sessions() {
    let h = content_harness(small()).await;
    let u = h.create("Modder").await;
    let patch = b"PATCH moderated".as_slice();
    upload(&h, &u, patch).await;
    let m = manifest(patch);
    let id = MapId::of(&m);
    assert_eq!(
        publish(&h, &u, &doc(m.clone())).await.status,
        StatusCode::CREATED
    );
    assert_eq!(
        advertise(&h, &u, &session("custom", None, Some(id)))
            .await
            .status,
        StatusCode::CREATED
    );

    // Accounts that are not admins cannot moderate.
    let r = h
        .call(
            Method::POST,
            &format!("/v1/admin/maps/{id}/hide"),
            &[h.bearer(&u, lxm::CONTENT_MODERATE)],
            Body::empty(),
        )
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(
        h.get("/v1/admin/content").await.status,
        StatusCode::UNAUTHORIZED
    );

    // Hide: 410, out of the list, sessions refused; unhide undoes it.
    assert_eq!(
        moderate(&h, "maps", &id.to_string(), "hide").await.status,
        StatusCode::OK
    );
    assert_eq!(
        h.get(&format!("/v1/maps/{id}")).await.status,
        StatusCode::GONE
    );
    assert_eq!(h.get("/v1/maps").await.json()["items"], json!([]));
    let r = advertise(&h, &u, &session("custom", None, Some(id))).await;
    assert_eq!(r.status, StatusCode::GONE, "{}", r.error());
    assert_eq!(
        publish(&h, &u, &doc(m.clone())).await.status,
        StatusCode::GONE
    );
    assert_eq!(
        moderate(&h, "maps", &id.to_string(), "unhide").await.status,
        StatusCode::OK
    );
    assert_eq!(
        h.get(&format!("/v1/maps/{id}")).await.status,
        StatusCode::OK
    );

    // Block a layer by hash: the bytes go, the hash is refused, and every
    // package on it is gone too.
    let ph = sha(patch);
    assert_eq!(
        moderate(&h, "content", &ph.to_string(), "block")
            .await
            .status,
        StatusCode::OK
    );
    let path = h
        .dir
        .join("content")
        .join(&ph.to_string()[..2])
        .join(ph.to_string());
    assert!(!path.exists());
    assert_eq!(
        h.get(&format!("/v1/content/{ph}")).await.status,
        StatusCode::GONE
    );
    assert_eq!(put(&h, &u, &ph, patch).await.status, StatusCode::GONE);
    assert_eq!(
        h.get(&format!("/v1/maps/{id}")).await.status,
        StatusCode::GONE
    );
    assert_eq!(
        advertise(&h, &u, &session("custom", None, Some(id)))
            .await
            .status,
        StatusCode::GONE
    );
    // Unblocking leaves it deleted: a fresh upload brings it back.
    moderate(&h, "content", &ph.to_string(), "unblock").await;
    assert_eq!(
        h.get(&format!("/v1/content/{ph}")).await.status,
        StatusCode::GONE
    );
    upload(&h, &u, patch).await;
    assert_eq!(
        h.get(&format!("/v1/content/{ph}")).await.status,
        StatusCode::OK
    );

    // A hash can be blocked before anyone uploads it.
    let ahead = sha(b"PATCH known bad");
    assert_eq!(
        moderate(&h, "content", &ahead.to_string(), "block")
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        put(&h, &u, &ahead, b"PATCH known bad").await.status,
        StatusCode::GONE
    );
    // Other actions need something to act on.
    assert_eq!(
        moderate(&h, "content", &sha(b"nothing").to_string(), "hide")
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        moderate(&h, "maps", &id.to_string(), "purge").await.status,
        StatusCode::BAD_REQUEST
    );

    // Reports reach the admins.
    let reporter = h.create("Reporter").await;
    let r = h
        .call(
            Method::POST,
            &format!("/v1/maps/{id}/report"),
            &[h.bearer(&reporter, lxm::CONTENT_WRITE)],
            json!({"reason": "offensive name"}).to_string(),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.json());
    let view = h
        .call(
            Method::GET,
            "/v1/admin/content",
            &[moderator(&h)],
            Body::empty(),
        )
        .await;
    assert_eq!(view.status, StatusCode::OK, "{}", view.error());
    let view = view.json();
    assert_eq!(view["maps"][0]["map_id"], id.to_string());
    assert_eq!(view["maps"][0]["state"], "ok");
    assert_eq!(view["maps"][0]["reports"], 1);
    assert_eq!(view["reports"][0]["by"], "Reporter");
    assert_eq!(view["reports"][0]["reason"], "offensive name");
    assert_eq!(view["reports"][0]["target"], "map");
    let states: BTreeMap<String, String> = view["blobs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| {
            (
                b["sha256"].as_str().unwrap().to_string(),
                b["state"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(states[&ph.to_string()], "ok");
    assert_eq!(states.len(), 1, "a block ahead is not a stored blob");

    // Deleting the package: gone, and republishable.
    assert_eq!(
        moderate(&h, "maps", &id.to_string(), "delete").await.status,
        StatusCode::OK
    );
    assert_eq!(
        h.get(&format!("/v1/maps/{id}")).await.status,
        StatusCode::GONE
    );
    assert_eq!(publish(&h, &u, &doc(m)).await.status, StatusCode::CREATED);
    assert_eq!(
        h.get(&format!("/v1/maps/{id}")).await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn pack_takedown_covers_member_reads_sessions_and_exclusive_blobs() {
    let h = content_harness(small()).await;
    let u = h.create("Publisher").await;
    let reader = h.create("Reader").await;
    let shared = b"shared layer";
    let exclusive = b"exclusive layer";
    let shared_hash = upload(&h, &u, shared).await;
    let exclusive_hash = upload(&h, &u, exclusive).await;

    let mut first = manifest(shared);
    first.package.name = "Sky Pack: lockout".into();
    let mut second = manifest(exclusive);
    second.base.map = "zanzibar".into();
    second.package.name = "Sky Pack: zanzibar".into();
    let mut outside = manifest(shared);
    outside.base.map = "ascension".into();
    outside.package.name = "Hilltop".into();
    for map in [&first, &second, &outside] {
        assert_eq!(
            publish(&h, &u, &doc(map.clone())).await.status,
            StatusCode::CREATED
        );
    }
    let mut staged_map = manifest(exclusive);
    staged_map.base.map = "foundation".into();
    let staged_id = MapId::of(&staged_map);
    let mut staged = doc(staged_map);
    staged.staged_for = Some("tomorrow".into());
    assert_eq!(publish(&h, &u, &staged).await.status, StatusCode::CREATED);
    let first_id = MapId::of(&first);
    let second_id = MapId::of(&second);
    let outside_id = MapId::of(&outside);
    let view = h.get(&format!("/v1/maps/{first_id}")).await.json();
    let id = view["map"]["pack"].as_str().expect("migrated pack ID");
    let path = format!("/v1/mod-packs/{id}");
    let map_log = format!("/v1/events?stream=package-{first_id}");
    assert!(
        !h.get(&map_log).await.json()["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    let report = |reason: &str| json!({"reason": reason}).to_string();
    for report_path in [
        format!("{path}/report"),
        format!("/v1/maps/{first_id}/report"),
    ] {
        let response = h
            .call(
                Method::POST,
                &report_path,
                &[h.bearer(&reader, lxm::CONTENT_WRITE)],
                report("wrong credit"),
            )
            .await;
        assert_eq!(response.status, StatusCode::CREATED);
    }
    let forbidden = h
        .call(
            Method::POST,
            &format!("/v1/admin/mod-packs/{id}/hide"),
            &[h.bearer(&u, lxm::CONTENT_MODERATE)],
            Body::empty(),
        )
        .await;
    assert_eq!(forbidden.status, StatusCode::FORBIDDEN);
    assert_eq!(
        moderate(&h, "mod-packs", id, "hide").await.status,
        StatusCode::OK
    );
    let admin = h
        .call(
            Method::GET,
            "/v1/admin/content",
            &[moderator(&h)],
            Body::empty(),
        )
        .await
        .json();
    let row = admin["packs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == id)
        .unwrap();
    assert_eq!(row["state"], "hidden");
    assert_eq!(row["reports"], 2);
    assert_eq!(row["members"].as_array().unwrap().len(), 2);
    assert!(
        admin["reports"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["target"] == "pack" && r["id"] == id)
    );

    assert!(
        h.get(&map_log).await.json()["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let public_packs = h.get("/v1/mod-packs").await.json();
    assert!(
        public_packs["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["id"] != id)
    );
    for uri in [
        &path[..],
        &format!("/v1/maps/{first_id}"),
        &format!("/v1/maps/{second_id}"),
        &format!("/v1/content/{exclusive_hash}"),
    ] {
        assert_eq!(h.get(uri).await.status, StatusCode::GONE, "{uri}");
    }
    assert_eq!(
        advertise(&h, &u, &session("custom", None, Some(first_id)))
            .await
            .status,
        StatusCode::GONE
    );
    assert_eq!(
        publish(&h, &u, &doc(first.clone())).await.status,
        StatusCode::GONE
    );
    let mut relabeled = manifest(exclusive);
    relabeled.base.map = "midship".into();
    assert_eq!(
        publish(&h, &u, &doc(relabeled)).await.status,
        StatusCode::GONE
    );
    let new_pack = json!({"name": "Tomorrow", "authors": ["Painter"], "members": [staged_id]});
    let late = h
        .call(
            Method::PUT,
            "/v1/mod-packs/tomorrow",
            &[h.bearer(&u, lxm::CONTENT_WRITE)],
            new_pack.to_string(),
        )
        .await;
    assert_eq!(
        late.status,
        StatusCode::GONE,
        "moderation changed between staging and publication"
    );
    assert_eq!(
        put(&h, &u, &exclusive_hash, exclusive).await.status,
        StatusCode::GONE
    );

    assert_eq!(
        h.get(&format!("/v1/maps/{outside_id}")).await.status,
        StatusCode::OK
    );
    assert_eq!(
        h.get(&format!("/v1/content/{shared_hash}")).await.status,
        StatusCode::OK
    );

    assert_eq!(
        moderate(&h, "mod-packs", id, "unhide").await.status,
        StatusCode::OK
    );
    assert_eq!(h.get(&path).await.status, StatusCode::OK);
    assert_eq!(
        h.get(&format!("/v1/maps/{second_id}")).await.status,
        StatusCode::OK
    );
    assert_eq!(
        h.get(&format!("/v1/content/{exclusive_hash}")).await.status,
        StatusCode::OK
    );

    assert_eq!(
        moderate(&h, "mod-packs", id, "block").await.status,
        StatusCode::OK
    );
    assert_eq!(h.get(&path).await.status, StatusCode::GONE);
    assert_eq!(
        moderate(&h, "mod-packs", id, "unhide").await.status,
        StatusCode::OK
    );
    assert_eq!(
        h.get(&format!("/v1/maps/{first_id}")).await.status,
        StatusCode::GONE
    );
    assert_eq!(
        moderate(&h, "mod-packs", id, "unblock").await.status,
        StatusCode::OK
    );
    assert_eq!(
        h.get(&path).await.status,
        StatusCode::GONE,
        "unblock leaves the pack deleted"
    );
}

#[tokio::test]
async fn a_ranked_session_names_a_script_the_ranked_policy_takes() {
    let h = content_harness(small()).await;
    let u = h.create("Host").await;
    let with = |flags: &str, rules: &str| NewSession {
        rules: Some(rules.into()),
        ..session(flags, Some(3), None)
    };
    let slayer = rules::compile(rules::builtin::SLAYER).unwrap().id().to_string();
    let r = advertise(&h, &u, &with("ranked", &slayer)).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.json());
    // A script Live does not know cannot be checked, so a ranked game refuses it.
    let unknown = "ee".repeat(32);
    let r = advertise(&h, &u, &with("ranked", &unknown)).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.error());
    assert_eq!(advertise(&h, &u, &with("custom", &unknown)).await.status, StatusCode::CREATED);

    // A saved script that grants Forge edits plays custom games, never ranked.
    let builder = "rules \"Builder\" 1\ntype slayer\nrequires forge.move\n\non kill(victim, killer) { if killer != none { score(killer, 1) } }\n";
    let saved = h
        .call(
            Method::POST,
            "/v1/game-types",
            &[
                h.bearer(&u, lxm::CONTENT_WRITE),
                ("content-type", "application/json".into()),
            ],
            json!({"source": builder}).to_string(),
        )
        .await;
    assert_eq!(saved.status, StatusCode::CREATED, "{}", saved.error());
    let hash = rules::compile(builder).unwrap().id().to_string();
    let r = advertise(&h, &u, &with("ranked", &hash)).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.error());
    let message = r.json()["message"].as_str().unwrap_or("").to_string();
    assert!(message.contains("capability forge.move is not allowed in a ranked game"), "{message}");
    assert_eq!(advertise(&h, &u, &with("hopper", &hash)).await.status, StatusCode::CREATED);
}

#[tokio::test]
async fn ranked_sessions_take_retail_or_pinned_maps_only() {
    let h = content_harness(small()).await;
    let u = h.create("Host").await;
    let patch = b"PATCH ranked".as_slice();
    upload(&h, &u, patch).await;
    let m = manifest(patch);
    let modded = MapId::of(&m);
    publish(&h, &u, &doc(m)).await;
    let base = Sha256([0x11; 32]);
    std::fs::write(h.dir.join(RETAIL_FILE), format!("{base}  lockout.map\n")).unwrap();
    let retail = MapId::retail("lockout", base);

    // Custom games take any map that is not taken down.
    assert_eq!(
        advertise(&h, &u, &session("custom", None, Some(modded)))
            .await
            .status,
        StatusCode::CREATED
    );
    // A session that says nothing is as before.
    assert_eq!(
        advertise(&h, &u, &session("ranked", Some(3), None))
            .await
            .status,
        StatusCode::CREATED
    );
    assert_eq!(
        advertise(&h, &u, &session("ranked", Some(3), Some(retail)))
            .await
            .status,
        StatusCode::CREATED
    );
    let r = advertise(&h, &u, &session("hopper", Some(3), Some(modded))).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.error());

    // An admin pins it on hopper 3.
    async fn pin(h: &Harness, ids: Vec<String>) -> Resp {
        h.call(
            Method::PUT,
            "/v1/hoppers/3/pins",
            &[moderator(h)],
            json!({"map_ids": ids}).to_string(),
        )
        .await
    }
    assert_eq!(
        pin(&h, vec![modded.to_string()]).await.status,
        StatusCode::OK
    );
    assert_eq!(
        h.get("/v1/hoppers/pins").await.json()["pins"],
        json!([{"hopper_id": 3, "map_ids": [modded.to_string()]}])
    );
    let r = advertise(&h, &u, &session("hopper", Some(3), Some(modded))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.json());
    assert_eq!(
        r.json()["session"]["advertisement"]["map_id"],
        modded.to_string()
    );
    assert_eq!(
        advertise(&h, &u, &session("hopper", Some(4), Some(modded)))
            .await
            .status,
        StatusCode::FORBIDDEN,
        "pinned on another hopper"
    );
    // A host moving a ranked session onto an unpinned map is refused too.
    let created = advertise(&h, &u, &session("ranked", Some(4), Some(retail))).await;
    let sid = created.json()["session_id"].as_str().unwrap().to_string();
    let body = EventBody::at_unix(
        &u.key,
        &u.author,
        &live_proto::session::stream(&sid),
        live_proto::session::UPDATED,
        json!({"map_id": modded.to_string()}),
        now(),
    );
    let r = h
        .call(
            Method::POST,
            &format!("/v1/sessions/{sid}/events"),
            &[h.bearer(&u, lxm::SESSIONS_WRITE)],
            live_proto::sign::sign_batch(&u.key, &[body]),
        )
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.error());
    // Unpinning ends it.
    assert_eq!(pin(&h, vec![]).await.status, StatusCode::OK);
    assert_eq!(h.get("/v1/hoppers/pins").await.json()["pins"], json!([]));
    assert_eq!(
        advertise(&h, &u, &session("hopper", Some(3), Some(modded)))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn the_catalog_is_replayed_from_the_log() {
    let store_dir = temp_dir();
    let patch = b"PATCH durable".as_slice();
    let m = manifest(patch);
    let id = MapId::of(&m);
    let data_dir = temp_dir();
    std::fs::create_dir_all(&data_dir).unwrap();
    {
        let store: Arc<dyn Store> = Arc::new(FileStore::open(&store_dir).await.unwrap());
        let h = start(store, small()).await;
        h.live.set_data_dir(&data_dir);
        let u = h.create("Modder").await;
        upload(&h, &u, patch).await;
        assert_eq!(
            publish(&h, &u, &doc(m.clone())).await.status,
            StatusCode::CREATED
        );
        moderate(&h, "maps", &id.to_string(), "hide").await;
    }
    let store: Arc<dyn Store> = Arc::new(FileStore::open(&store_dir).await.unwrap());
    let h = start(store, small()).await;
    h.live.set_data_dir(&data_dir);
    assert_eq!(
        h.get(&format!("/v1/maps/{id}")).await.status,
        StatusCode::GONE
    );
    moderate(&h, "maps", &id.to_string(), "unhide").await;
    let got = h.get(&format!("/v1/maps/{id}")).await.json();
    assert_eq!(got["map"]["author"]["gamertag"], "Modder");
    assert_eq!(
        h.get(&format!("/v1/content/{}", sha(patch))).await.body,
        patch
    );
    drop(h);
    let _ = std::fs::remove_dir_all(&store_dir);
    let _ = std::fs::remove_dir_all(&data_dir);
}

#[tokio::test]
async fn no_data_directory_no_content() {
    let h = harness().await;
    let u = h.create("Modder").await;
    let r = put(&h, &u, &sha(b"PATCH"), b"PATCH").await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn legacy_optimatch_checks_the_published_base_for_map_id_only_ads() {
    let h = content_harness(small()).await;
    let host = h.create("Match Host").await;
    let guest = h.create("Match Guest").await;
    let patch = b"PATCH synthetic".as_slice();
    upload(&h, &host, patch).await;
    let mut ids = Vec::new();
    for base in ["lockout", "turf"] {
        let mut m = manifest(patch);
        m.base.map = base.into();
        let map_id = MapId::of(&m);
        assert_eq!(publish(&h, &host, &doc(m)).await.status, StatusCode::CREATED);
        let mut ad = session("custom", None, Some(map_id));
        ad.map = None;
        ad.attributes.insert(
            live_proto::optimatch::attr::HOPPER,
            live_proto::session::AttributeValue::Integer(2),
        );
        ad.attributes.insert(
            live_proto::optimatch::attr::ROOM,
            live_proto::session::AttributeValue::Integer(1),
        );
        let response = advertise(&h, &host, &ad).await;
        assert_eq!(response.status, StatusCode::CREATED, "{}", response.error());
        ids.push(response.json()["session_id"].clone());
    }

    for (pack, count) in [(false, 1), (true, 2)] {
        let wire = json!({"hopper": 2, "average": 0, "has_map_pack": pack, "party": 1}).to_string();
        let query = percent_encoding::utf8_percent_encode(&wire, percent_encoding::NON_ALPHANUMERIC);
        let response = h.call(
            Method::GET, &format!("/v1/sessions?optimatch={query}"),
            &[h.bearer(&guest, lxm::READ)], Body::empty(),
        ).await;
        assert_eq!(response.status, StatusCode::OK, "{}", response.error());
        let body = response.json();
        let items = body["items"].as_array().unwrap();
        assert_eq!(items.len(), count);
        assert!(items.iter().any(|item| item["session_id"] == ids[0]));
        assert_eq!(items.iter().any(|item| item["session_id"] == ids[1]), pack);
    }
    let public = h.get("/v1/sessions").await.json();
    assert_eq!(public["items"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn what_is_built_from_a_players_disc_is_not_stored() {
    use live_proto::disc_mark::{MARK, seal};
    let h = content_harness(Policy::default()).await;
    let u = h.create("Modder").await;
    // A structure's file, and a whole map that holds one.
    let map = [&b"daeh"[..], &vec![7; 300_000], &seal(b"walls"), b"rest"].concat();
    // A patch of a map, with the mark cut across two of its records.
    let base = vec![0; 2000];
    let mut edited = base.clone();
    edited[300..1500].fill(1);
    edited[530..530 + MARK.len()].copy_from_slice(&MARK);
    let patch = content::patch::diff(&base, &edited, "Ours").bytes;
    for bytes in [seal(b"walls"), map, patch] {
        let r = put(&h, &u, &sha(&bytes), &bytes).await;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.error());
        let said = r.json();
        let says = said["message"].as_str().unwrap();
        assert!(says.starts_with("This file is built from your own disc"), "{says}");
        let read = h.get(&format!("/v1/content/{}", sha(&bytes))).await;
        assert_eq!(read.status, StatusCode::NOT_FOUND);
    }
    // The same patch with our own walls is stored as any other.
    edited[530] ^= 1;
    upload(&h, &u, &content::patch::diff(&base, &edited, "Ours").bytes).await;
}

/// A map's recipe (docs/apps/studio/shared-recipes.md), of `map`.
fn recipe(map: &str) -> Vec<u8> {
    let r = content::map_recipe::MapRecipe {
        build: content::map_recipe::Builders { starter: 1, stage: 1 },
        name: map.into(),
        title: "Field".into(),
        kind: "multiplayer".into(),
        template: "ground".into(),
        discs: BTreeMap::from([("example".into(), Sha256([1; 32]))]),
        texts: BTreeMap::from([("terrain.json".into(), "{}".into())]),
        parts: BTreeMap::new(),
        level: None,
        space: None,
    };
    r.encode().unwrap()
}

/// The package that shares the map `built` as `recipe`.
fn shared(built: &[u8], recipe: &[u8]) -> Manifest {
    let mut m = Manifest::retail("field", sha(built));
    (m.base.sha256, m.base.derived) = (None, true);
    m.package.name = "Field".into();
    m.patches = vec![Layer { file: "field.map".into(), sha256: sha(built) }];
    m.recipe = Some(Layer { file: "field.h2recipe".into(), sha256: sha(recipe) });
    m
}

#[tokio::test]
async fn a_map_is_published_by_its_recipe_without_the_map() {
    let h = content_harness(Policy::default()).await;
    let u = h.create("Builder").await;
    // The built map holds what is on the maker's disc, so it is not stored.
    let built = [&b"daeh"[..], &live_proto::disc_mark::seal(b"walls")].concat();
    assert_eq!(put(&h, &u, &sha(&built), &built).await.status, StatusCode::FORBIDDEN);

    let file = recipe("field");
    let m = shared(&built, &file);
    let id = MapId::of(&m);
    // Only the recipe is asked for.
    let r = publish(&h, &u, &doc(m.clone())).await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.error());
    let said = r.json()["message"].as_str().unwrap().to_owned();
    assert!(said.contains("field.h2recipe") && !said.contains("field.map"), "{said}");
    upload(&h, &u, &file).await;
    let r = publish(&h, &u, &doc(m.clone())).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.error());

    let a = h.get(&format!("/v1/maps/{id}")).await.json();
    assert_eq!(a["missing"], json!([]), "the map is not missed");
    let layers = json!([{"sha256": sha(&file), "size": file.len(), "kind": "recipe"}]);
    assert_eq!(a["map"]["layers"], layers);
    assert_eq!(a["map"]["size"], file.len());
    assert_eq!(a["map"]["manifest"]["recipe"]["file"], "field.h2recipe");
    let read = h.get(&format!("/v1/content/{}", sha(&built))).await;
    assert_eq!(read.status, StatusCode::NOT_FOUND);

    // Taking the recipe down takes the map down.
    let r = moderate(&h, "content", &sha(&file).to_string(), "hide").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.error());
    assert_eq!(h.get(&format!("/v1/maps/{id}")).await.status, StatusCode::GONE);
}

#[tokio::test]
async fn a_recipe_is_read_before_it_is_published() {
    let h = content_harness(Policy::default()).await;
    let u = h.create("Builder").await;
    for (file, why) in [
        (b"PATCH not a recipe".to_vec(), "recipe"),
        (recipe("courtyard"), "courtyard"),
    ] {
        upload(&h, &u, &file).await;
        let r = publish(&h, &u, &doc(shared(b"daeh built", &file))).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.error());
        let said = r.json()["message"].as_str().unwrap().to_owned();
        assert!(said.contains(why), "{said}");
    }
}

#[tokio::test]
async fn an_unlisted_map_is_found_by_its_id_only() {
    let h = content_harness(Policy::default()).await;
    let u = h.create("Builder").await;
    let file = recipe("field");
    upload(&h, &u, &file).await;
    let m = shared(b"daeh built", &file);
    let id = MapId::of(&m);
    let mut d = doc(m);
    d.unlisted = true;
    // A member of a pack is listed with it.
    d.staged_for = Some("fields".into());
    assert_eq!(publish(&h, &u, &d).await.status, StatusCode::BAD_REQUEST);
    d.staged_for = None;
    let r = publish(&h, &u, &d).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.error());

    let maps = |list: Value| list["items"].as_array().unwrap().len();
    let events = format!("/v1/events?stream=package-{id}");
    assert_eq!(h.get(&format!("/v1/maps/{id}")).await.status, StatusCode::OK);
    for list in ["/v1/maps", "/v1/mod-packs", events.as_str()] {
        assert_eq!(maps(h.get(list).await.json()), 0, "{list}");
    }

    // Its author can list it. Nobody unlists a listed map by publishing it.
    d.unlisted = false;
    let r = publish(&h, &u, &d).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.error());
    d.unlisted = true;
    assert_eq!(publish(&h, &u, &d).await.status, StatusCode::OK);
    for list in ["/v1/maps", "/v1/mod-packs"] {
        assert_eq!(maps(h.get(list).await.json()), 1, "{list}");
    }
}
