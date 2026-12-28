//! The parity suite's package cases (docs/live/live-server/api/live-api.md, "Packages"):
//! both homes run these requests against their own event and blob stores.
//! The native server runs it from `tests/packages.rs`, the Worker on its
//! SQL store (`live-worker`, `worker_packages`); both must refuse and
//! answer the same.
//!
//! A good package publishes; a bad signature, a lock hash that is not
//! stored, a lock that does not give the stream's `PackageId`, a retail
//! hash and a model item without the flag are each refused; an admin's
//! credit outranks the publisher's, which outranks the manifest's. What is
//! built from a player's own disc is refused as a file and as a package.
//! A package's publisher changes its words and picture, nobody else does,
//! and what is in it stays as it was published.
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use live_proto::{
    Xuid, lxm,
    maps::Sha256,
    packages::{self, Lock, Manifest, PackageAnswer, PackageDocument, Picture, Words},
    sign::{AccountRequest, EventBody, KeyPair, issue_token},
};
use live_server::{
    Live,
    app::now,
    blobs::{BlobStore, Blobs, Meta},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;
use tower::ServiceExt;

const HOST: &str = "live.test";

async fn call(
    live: &Arc<Live>,
    method: &str,
    url: &str,
    bearer: Option<String>,
    body: Vec<u8>,
) -> (u16, Value) {
    let mut req = Request::builder().method(method).uri(url);
    if let Some(b) = bearer {
        req = req.header("authorization", format!("Bearer {b}"));
    }
    let res = live_server::http::router(live.clone())
        .oneshot(req.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    let status = res.status().as_u16();
    let bytes = to_bytes(res.into_body(), 4 << 20).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

struct Who {
    key: KeyPair,
    id: String,
    xuid: Xuid,
}

impl Who {
    fn token(&self, method: &str) -> Option<String> {
        Some(issue_token(&self.key, &self.id, HOST, method, now()))
    }
}

async fn account(live: &Arc<Live>, tag: &str) -> Who {
    let key = KeyPair::generate();
    let (status, row) = call(
        live,
        "POST",
        "/v1/accounts",
        None,
        AccountRequest::sign(&key, tag, None, HOST, now()).into_bytes(),
    )
    .await;
    assert_eq!(status, 201, "{row}");
    Who {
        key,
        id: row["id"].as_str().unwrap().to_string(),
        xuid: Xuid::parse(row["xuid"].as_str().unwrap()).unwrap(),
    }
}

async fn upload(live: &Arc<Live>, who: &Who, bytes: &[u8]) -> Sha256 {
    let h = Sha256::of(bytes);
    let (status, v) = call(
        live,
        "PUT",
        &format!("/v1/content/{h}"),
        who.token(lxm::CONTENT_WRITE),
        bytes.to_vec(),
    )
    .await;
    assert!(status == 201 || status == 200, "{status} {v}");
    h
}

/// A one-item package: `kind` from `a.yaml` with hash `h`.
fn document(slug: &str, kind: &str, h: Sha256) -> PackageDocument {
    let manifest = Manifest::from_toml(&format!(
        "[package]\nformat = 1\nid = \"{slug}\"\nname = \"Test {slug}\"\nrequires = [\"core\"]\n\n\
         [credit]\nauthors = [\"Manifest Author\"]\n\n\
         [[item]]\nkind = \"{kind}\"\nsource = \"a.yaml\"\nmaps = \"multiplayer\"\n"
    ))
    .unwrap();
    PackageDocument {
        manifest,
        lock: Lock::new(BTreeMap::from([("a.yaml".to_string(), h)])),
        credit: None,
    }
}

fn signed(who: &Who, stream: &str, doc: &PackageDocument) -> String {
    EventBody::at_unix(
        &who.key,
        &who.id,
        stream,
        packages::PACKAGE_PUBLISHED,
        serde_json::to_value(doc).unwrap(),
        now(),
    )
    .sign(&who.key)
}

async fn publish(live: &Arc<Live>, who: &Who, jws: String) -> (u16, Value) {
    call(
        live,
        "PUT",
        "/v1/packages",
        who.token(lxm::CONTENT_WRITE),
        jws.into_bytes(),
    )
    .await
}

fn stream_of(doc: &PackageDocument) -> String {
    packages::stream(&doc.id().unwrap())
}

/// `who` sets `data` as the words of the package `doc`.
async fn set_words(live: &Arc<Live>, who: &Who, doc: &PackageDocument, data: Value) -> (u16, Value) {
    let kind = packages::PACKAGE_WORDS_SET;
    let jws = EventBody::at_unix(&who.key, &who.id, &stream_of(doc), kind, data, now()).sign(&who.key);
    put_words(live, who, doc, jws).await
}

async fn put_words(live: &Arc<Live>, who: &Who, doc: &PackageDocument, jws: String) -> (u16, Value) {
    let url = format!("/v1/packages/{}/words", doc.id().unwrap());
    call(live, "PUT", &url, who.token(lxm::CONTENT_WRITE), jws.into_bytes()).await
}

fn words(name: &str, description: &str, picture: Option<(&str, Sha256)>) -> Value {
    serde_json::to_value(Words {
        name: name.into(),
        description: Some(description.into()),
        picture: picture.map(|(file, sha256)| Picture { file: file.into(), sha256 }),
    })
    .unwrap()
}

/// The words and picture of a published package.
async fn exercise_words(live: &Arc<Live>, admin: &Who, file: Sha256, retail: Sha256) {
    // An account of its own: uploads slow down past the first twenty.
    let maker = &account(live, "Writer").await;
    let stranger = account(live, "Stranger").await;
    let shared = document("worded", "tag", file);
    let id = shared.id().unwrap();
    let url = format!("/v1/packages/{id}");
    let picture = upload(live, maker, b"a picture").await;
    let better = words("Better", "What it does", Some(("picture.png", picture)));

    let (status, v) = set_words(live, maker, &shared, better.clone()).await;
    assert_eq!(status, 404, "it is not published yet: {v}");
    let (status, first) = publish(live, maker, signed(maker, &stream_of(&shared), &shared)).await;
    assert_eq!(status, 201, "{first}");
    assert!(first["package"]["words_at"].is_null(), "{first}");

    // Nobody but its publisher, an admin included.
    for other in [&stranger, admin] {
        let (status, v) = set_words(live, other, &shared, better.clone()).await;
        assert_eq!(status, 403, "{v}");
        assert!(v["message"].as_str().unwrap().contains("only its publisher"), "{v}");
    }
    // Nor the publisher's token on words somebody else signed.
    let data = better.clone();
    let kind = packages::PACKAGE_WORDS_SET;
    let forged = EventBody::at_unix(&stranger.key, &stranger.id, &stream_of(&shared), kind, data, now());
    let (status, v) = put_words(live, maker, &shared, forged.sign(&stranger.key)).await;
    assert_eq!(status, 403, "{v}");
    let (_, read) = call(live, "GET", &url, None, vec![]).await;
    assert_eq!(read["package"], first["package"]);

    // Its publisher, and only the words and the picture move.
    let (status, v) = set_words(live, maker, &shared, better.clone()).await;
    assert_eq!(status, 200, "{v}");
    let (_, read) = call(live, "GET", &url, None, vec![]).await;
    assert_eq!(read["package"], v["package"]);
    assert_eq!(read["package"]["name"], "Better");
    assert_eq!(read["package"]["description"], "What it does");
    assert_eq!(read["manifest"]["package"]["image"], "picture.png");
    assert_eq!(read["lock"]["files"]["picture.png"], picture.to_string());
    assert!(read["package"]["words_at"].is_string(), "{read}");
    for same in ["id", "slug", "publisher", "credit", "kinds", "items", "sim", "requires", "published_at", "position"] {
        assert_eq!(read["package"][same], first["package"][same], "{same}");
    }
    assert_eq!(read["manifest"]["item"], first["manifest"]["item"]);
    assert_eq!(read["manifest"]["credit"], first["manifest"]["credit"]);
    assert_eq!(read["lock"]["files"]["a.yaml"], first["lock"]["files"]["a.yaml"]);
    assert_eq!(read["jws"], first["jws"]);
    // A client takes the two signatures together.
    let answer: PackageAnswer = serde_json::from_value(read.clone()).unwrap();
    let doc = packages::verify_answer(&answer, &[maker.key.public().clone()]).unwrap();
    assert_eq!(doc.id().unwrap(), id);
    let (_, list) = call(live, "GET", "/v1/packages", None, vec![]).await;
    let row = list["items"].as_array().unwrap().iter().find(|p| p["id"] == id.to_string()).unwrap();
    assert_eq!(row, &read["package"]);

    // The same words again, and the package published again, change nothing.
    let (status, v) = set_words(live, maker, &shared, better.clone()).await;
    assert_eq!((status, &v["words_jws"]), (200, &read["words_jws"]));
    let (status, v) = publish(live, maker, signed(maker, &stream_of(&shared), &shared)).await;
    assert_eq!((status, &v["package"]), (200, &read["package"]));

    // Words that do not fit, and anything that is not words.
    let long = "x".repeat(packages::MAX_NAME + 1);
    let longer = "x".repeat(packages::MAX_DESCRIPTION + 1);
    let mut items = better.clone();
    items["item"] = first["manifest"]["item"].clone();
    let marked = Sha256::of(&live_proto::disc_mark::seal(b"a wall"));
    for (data, want, why) in [
        (words(&long, "", None), 400, "over 80 characters"),
        (words("Fine", &longer, None), 400, "over 2000 characters"),
        (words(" ", "", None), 400, "name"),
        (items, 400, "item"),
        (words("Fine", "", Some(("a.yaml", picture))), 400, "one of its other files"),
        (words("Fine", "", Some(("../up.png", picture))), 400, "up.png"),
        // The mark keeps such a file out of the store, so it can't be named.
        (words("Fine", "", Some(("wall.png", marked))), 409, "wall.png"),
        (words("Fine", "", Some(("retail.png", retail))), 403, "retail"),
    ] {
        let (status, v) = set_words(live, maker, &shared, data).await;
        assert_eq!(status, want, "{v}");
        assert!(v["message"].as_str().unwrap().contains(why), "{why}: {v}");
    }
    // Words signed for another package, and an event of another kind.
    let other = document("mine", "tag", file);
    let elsewhere = EventBody::at_unix(&maker.key, &maker.id, &stream_of(&other), kind, better, now());
    let (status, v) = put_words(live, maker, &shared, elsewhere.sign(&maker.key)).await;
    assert_eq!(status, 400, "{v}");
    let (status, v) = put_words(live, maker, &shared, signed(maker, &stream_of(&shared), &shared)).await;
    assert_eq!(status, 400, "{v}");
    let (_, after) = call(live, "GET", &url, None, vec![]).await;
    assert_eq!(after["package"], read["package"]);

    // Without a picture again.
    let (status, v) = set_words(live, maker, &shared, words("Better", "What it does", None)).await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["lock"], first["lock"]);
}

pub async fn exercise(live: Arc<Live>) {
    if live.blobs().is_none() {
        live.set_blobs(Blobs {
            private: BlobStore::memory(),
            public: None,
        });
    }
    let maker = account(&live, "Maker").await;
    let admin = account(&live, "Moderator").await;
    live.grant_admin_runtime(admin.xuid, "Moderator");

    // The operator's retail list, read from the blob store as the Worker
    // reads it from R2.
    let retail_bytes = b"retail map bytes".to_vec();
    let retail = Sha256::of(&retail_bytes);
    live.blobs()
        .unwrap()
        .private
        .put(
            live_server::content::RETAIL_FILE,
            format!("{retail}  lockout.map\n").into_bytes().into(),
            &Meta::default(),
        )
        .await
        .unwrap();
    live.load_retail().await;

    let file = upload(&live, &maker, b"like: objects\\weapons\\rifle\n").await;

    // A good package.
    let good = document("mine", "tag", file);
    let (status, v) = publish(&live, &maker, signed(&maker, &stream_of(&good), &good)).await;
    assert_eq!(status, 201, "{v}");
    let id = good.id().unwrap().to_string();
    assert_eq!(v["package"]["id"], id);
    assert_eq!(v["package"]["slug"], "mine");
    assert_eq!(v["package"]["publisher"]["gamertag"], "Maker");
    assert_eq!(v["package"]["sim"], true);
    assert_eq!(v["package"]["kinds"], json!(["tag"]));
    assert_eq!(v["lock"]["files"]["a.yaml"], file.to_string());
    assert_eq!(v["author"], maker.id);
    assert!(v["jws"].as_str().unwrap().split('.').count() == 3);
    let (status, list) = call(&live, "GET", "/v1/packages", None, vec![]).await;
    assert_eq!(status, 200, "{list}");
    assert_eq!(list["items"][0]["id"], id);
    let (status, read) = call(&live, "GET", &format!("/v1/packages/{id}"), None, vec![]).await;
    assert_eq!(status, 200, "{read}");
    assert_eq!(read["jws"], v["jws"]);
    // The manifest's credit, until the publisher or an admin says more.
    assert_eq!(read["package"]["credit"]["authors"], json!(["Manifest Author"]));

    // A bad signature: another document's signature on this one.
    let other = document("other", "tag", file);
    let jws = signed(&maker, &stream_of(&other), &other);
    let decoy = signed(&maker, &stream_of(&good), &good);
    let mut parts: Vec<&str> = jws.split('.').collect();
    parts[2] = decoy.rsplit('.').next().unwrap();
    let (status, v) = publish(&live, &maker, parts.join(".")).await;
    assert_eq!(status, 401, "{v}");

    // A lock hash the store does not hold.
    let unstored = document("unstored", "tag", Sha256([0x5a; 32]));
    let (status, v) = publish(&live, &maker, signed(&maker, &stream_of(&unstored), &unstored)).await;
    assert_eq!(status, 409, "{v}");
    assert!(v["message"].as_str().unwrap().contains("a.yaml"), "{v}");

    // A lock whose hashes do not give the stream's PackageId.
    let mut swapped = document("swapped", "tag", file);
    let claimed = stream_of(&swapped);
    swapped
        .lock
        .files
        .insert("a.yaml".into(), upload(&live, &maker, b"other bytes").await);
    let (status, v) = publish(&live, &maker, signed(&maker, &claimed, &swapped)).await;
    assert_eq!(status, 400, "{v}");

    // A retail hash in the lock.
    let ripped = document("ripped", "tag", retail);
    let (status, v) = publish(&live, &maker, signed(&maker, &stream_of(&ripped), &ripped)).await;
    assert_eq!(status, 403, "{v}");
    assert!(v["message"].as_str().unwrap().contains("retail"), "{v}");

    // A model item without the flag, then with it.
    let model = document("model", "model", file);
    let (status, v) = publish(&live, &maker, signed(&maker, &stream_of(&model), &model)).await;
    assert_eq!(status, 403, "{v}");
    assert!(
        v["message"].as_str().unwrap().contains("model_uploads_not_approved"),
        "{v}"
    );
    let (status, v) = call(
        &live,
        "PUT",
        "/v1/admin/model-uploads/Maker",
        maker.token(lxm::CONTENT_MODERATE),
        json!({"approved": true}).to_string().into_bytes(),
    )
    .await;
    assert_eq!(status, 403, "only an admin sets the flag: {v}");
    let (status, v) = call(
        &live,
        "PUT",
        "/v1/admin/model-uploads/Maker",
        admin.token(lxm::CONTENT_MODERATE),
        json!({"approved": true, "note": "their own work"}).to_string().into_bytes(),
    )
    .await;
    assert_eq!(status, 200, "{v}");
    let (status, v) = publish(&live, &maker, signed(&maker, &stream_of(&model), &model)).await;
    assert_eq!(status, 201, "{v}");

    // Credit: the publisher's signed credit over the manifest's, an
    // admin's over both; clearing the admin's shows the publisher's again.
    let mut credited = document("credited", "tag", file);
    credited.credit = Some(live_proto::maps::Credit::authors(["Original Team"]));
    let (status, v) =
        publish(&live, &maker, signed(&maker, &stream_of(&credited), &credited)).await;
    assert_eq!(status, 201, "{v}");
    assert_eq!(v["package"]["credit"]["authors"], json!(["Original Team"]));
    let cid = credited.id().unwrap().to_string();
    let url = format!("/v1/packages/{cid}/credit");
    let body = json!({"authors": ["The Real Author"]}).to_string().into_bytes();
    let (status, v) = call(&live, "PUT", &url, maker.token(lxm::CONTENT_MODERATE), body.clone()).await;
    assert_eq!(status, 403, "{v}");
    let (status, v) = call(&live, "PUT", &url, admin.token(lxm::CONTENT_MODERATE), body).await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["package"]["credit"]["authors"], json!(["The Real Author"]));
    let (_, read) = call(&live, "GET", &format!("/v1/packages/{cid}"), None, vec![]).await;
    assert_eq!(read["package"]["credit"]["authors"], json!(["The Real Author"]));
    let (status, v) = call(
        &live,
        "PUT",
        &url,
        admin.token(lxm::CONTENT_MODERATE),
        b"{}".to_vec(),
    )
    .await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["package"]["credit"]["authors"], json!(["Original Team"]));

    exercise_words(&live, &admin, file, retail).await;

    // Built from the maker's own disc: its file is not stored, under any name,
    // and the package is not published.
    let walls = live_proto::disc_mark::seal(b"walls");
    let h = Sha256::of(&walls);
    let token = maker.token(lxm::CONTENT_WRITE);
    let (status, v) = call(&live, "PUT", &format!("/v1/content/{h}"), token, walls).await;
    assert_eq!(status, 403, "{v}");
    let says = v["message"].as_str().unwrap();
    assert!(says.contains("built from your own disc"), "{v}");
    let copied = document("copied", "tag", h);
    let (status, v) = publish(&live, &maker, signed(&maker, &stream_of(&copied), &copied)).await;
    assert_eq!(status, 409, "{v}");
    let mut pack = document("structures", "tag", file);
    pack.manifest.package.built_from_disc = true;
    let (status, v) = publish(&live, &maker, signed(&maker, &stream_of(&pack), &pack)).await;
    assert_eq!(status, 403, "{v}");
    let says = v["message"].as_str().unwrap();
    assert!(says.contains("built from your own disc"), "{v}");
}
