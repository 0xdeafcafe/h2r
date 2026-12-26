//! Both homes execute these requests against their own event store: an
//! admin gives playlist entries Forge map variants, the checks refuse the
//! ones an entry cannot play, a reorder carries them, and a ranked session
//! may be on one (docs/live/live-server/admin/live-admin.md, "Map variants on
//! entries"). `admin` signs a token of the server's operator for a method.
use super::map_variants_parity::{account, call, document, map_id};
use live_proto::{
    lxm,
    maps::MapId,
    session::{NewSession, Slots},
    sign::issue_token,
};
use live_server::{Live, app::now};
use serde_json::{Value, json};
use std::sync::Arc;

const HOPPER: &str = "/v1/titles/4d530064/hopper";
/// Level ids of the hopper file: Lockout and Midship.
const LOCKOUT: u32 = 50;
const MIDSHIP: u32 = 20;

/// The first playlist's entries, as `(map, map variant)`.
fn entries(doc: &Value) -> Vec<(u64, Option<String>)> {
    doc["hoppers"][0]["records"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            let picked = r["map_variant"]["map_id"].as_str().map(str::to_owned);
            (r["id"].as_u64().unwrap(), picked)
        })
        .collect()
}

pub async fn exercise(live: Arc<Live>, admin: impl Fn(&str) -> String) {
    let (key, issuer) = account(&live, "Maker").await;
    let token = |method: &str| issue_token(&key, &issuer, "live.test", method, now());
    let mut made = Vec::new();
    for (title, map, unlisted) in [
        ("Castle", "lockout", false),
        ("Keep", "midship", false),
        ("Draft", "lockout", true),
    ] {
        let mut doc = document(title, "");
        doc["base"]["map"] = json!(map);
        let body = json!({"document": doc, "unlisted": unlisted}).to_string().into_bytes();
        let bearer = Some(token(lxm::CONTENT_WRITE));
        let (status, v) = call(&live, "POST", "/v1/map-variants", bearer, body).await;
        assert_eq!(status, 201, "{v}");
        let id = v["id"].as_str().unwrap().to_owned();
        made.push((map_id(&id), id));
    }
    let [castle, keep, draft] = [&made[0].0, &made[1].0, &made[2].0];

    let put = |records: Value| {
        let live = live.clone();
        let bearer = Some(admin(lxm::TITLES_WRITE));
        let body = json!({"hoppers": [{"index": 0, "records": records}]}).to_string().into_bytes();
        async move { call(&live, "PUT", HOPPER, bearer, body).await }
    };
    // An entry built afresh, and one kept from slot `from`.
    let fresh = |map: u32, game: &str, picked: Option<&String>| {
        let mut r = json!({
            "id": map, "string": "", "flags": 0, "dwords": [1, 0], "variant": game,
        });
        if let Some(id) = picked {
            r["map_variant"] = json!(id);
        }
        r
    };
    const RUMBLE: &str = "slayer/Rumble Slayer";

    // Three entries: two with a map variant, one on the plain map.
    let (status, doc) = put(json!([
        fresh(LOCKOUT, RUMBLE, Some(castle)),
        fresh(MIDSHIP, RUMBLE, Some(keep)),
        fresh(LOCKOUT, "territories", None),
    ]))
    .await;
    assert_eq!(status, 200, "{doc}");
    let want = [
        (u64::from(LOCKOUT), Some(castle.clone())),
        (u64::from(MIDSHIP), Some(keep.clone())),
        (u64::from(LOCKOUT), None),
    ];
    assert_eq!(entries(&doc), want);
    let first = &doc["hoppers"][0]["records"][0]["map_variant"];
    assert_eq!(first["name"], "Castle");
    assert_eq!(first["base_map"], "lockout");
    assert_eq!(first["available"], true);
    // The GET says the same.
    let (status, read) = call(&live, "GET", HOPPER, None, vec![]).await;
    assert_eq!(status, 200);
    assert_eq!(entries(&read), want);
    let records = read["hoppers"][0]["records"].as_array().unwrap().clone();
    let from = |j: usize| {
        let r = &records[j];
        json!({
            "id": r["id"], "string": r["string"], "flags": r["flags"], "dwords": r["dwords"],
            "from": j,
        })
    };

    // Refused, naming the entry and the variant.
    for (records, why) in [
        (
            json!([fresh(MIDSHIP, RUMBLE, Some(castle))]),
            "playlist 1 entry 1: Castle is a variant of lockout, and the entry's map is midship",
        ),
        (
            json!([fresh(LOCKOUT, RUMBLE, Some(draft))]),
            "Draft is not listed on Live",
        ),
        (
            json!([fresh(LOCKOUT, RUMBLE, Some(&"5".repeat(64)))]),
            "is published here",
        ),
        (
            json!([fresh(LOCKOUT, RUMBLE, Some(castle)), fresh(LOCKOUT, RUMBLE, None)]),
            "entries 1 and 2 have the same map and game variant",
        ),
    ] {
        let (status, e) = put(records).await;
        assert_eq!(status, 400, "{e}");
        assert!(e["message"].as_str().unwrap().contains(why), "{e}");
    }
    let (_, read) = call(&live, "GET", HOPPER, None, vec![]).await;
    assert_eq!(entries(&read), want, "a refused edit changes nothing");

    // Clients are served them beside the pins.
    let (status, pins) = call(&live, "GET", "/v1/hoppers/pins", None, vec![]).await;
    assert_eq!(status, 200, "{pins}");
    assert_eq!(pins["pins"], json!([]));
    let served = pins["variants"].as_array().unwrap();
    // Both play Rumble Slayer, so their records' game variants are one.
    assert_eq!(served[0]["record"].as_str().map(str::len), Some(64), "{pins}");
    assert_eq!(served[0]["record"], served[1]["record"]);
    let rows: Vec<_> = served
        .iter()
        .map(|v| (v["hopper_id"].clone(), v["entry"].clone(), v["map"].clone(), v["map_id"].clone()))
        .collect();
    assert_eq!(
        rows,
        [
            (json!(0), json!(0), json!(LOCKOUT), json!(castle)),
            (json!(0), json!(1), json!(MIDSHIP), json!(keep)),
        ]
    );

    // A ranked session of that playlist may be on one; another playlist's,
    // or a variant no entry has, may not.
    let advertise = |hopper: u32, map: &str| {
        let live = live.clone();
        let bearer = Some(token(lxm::SESSIONS_WRITE));
        let session = NewSession {
            addr: Some("192.168.2.4".parse().unwrap()),
            port: 3074,
            host_address: vec![0; 36],
            slots: Slots {
                public_filled: 1,
                public_open: 7,
                ..Default::default()
            },
            attributes: Default::default(),
            flags: "ranked".into(),
            hopper_id: Some(hopper),
            map: Some("lockout".into()),
            name: None,
            language: None,
            visibility: Default::default(),
            map_id: Some(map.parse::<MapId>().unwrap()),
            skulls: None,
            campaign: None,
            ping_ms: None,
            variant_ext: None,
            rules: None,
            firefight: None,
            browser: None,
        };
        let body = serde_json::to_vec(&session).unwrap();
        async move { call(&live, "POST", "/v1/sessions", bearer, body).await }
    };
    let (status, r) = advertise(0, castle).await;
    assert_eq!(status, 201, "{r}");
    assert_eq!(advertise(1, castle).await.0, 403, "another playlist's");
    assert_eq!(advertise(0, draft).await.0, 403, "no entry has it");

    // A reorder with `from` carries the variant, and `null` takes it off.
    let mut cleared = from(0);
    cleared["map_variant"] = Value::Null;
    let (status, doc) = put(json!([from(1), from(2), cleared])).await;
    assert_eq!(status, 200, "{doc}");
    assert_eq!(
        entries(&doc),
        [
            (u64::from(MIDSHIP), Some(keep.clone())),
            (u64::from(LOCKOUT), None),
            (u64::from(LOCKOUT), None),
        ]
    );
    assert_eq!(advertise(0, castle).await.0, 403, "taken off its entry");

    // One taken down is still named, as not available, and is not played.
    let bearer = Some(token(lxm::CONTENT_WRITE));
    let url = format!("/v1/map-variants/{}", made[1].1);
    assert_eq!(call(&live, "DELETE", &url, bearer, vec![]).await.0, 200);
    let (_, read) = call(&live, "GET", HOPPER, None, vec![]).await;
    let gone = &read["hoppers"][0]["records"][0]["map_variant"];
    assert_eq!(gone["map_id"], json!(keep));
    assert_eq!(gone["available"], false);
    let (_, pins) = call(&live, "GET", "/v1/hoppers/pins", None, vec![]).await;
    assert_eq!(pins["variants"], json!([]));
    assert_eq!(advertise(0, keep).await.0, 403);
}

/// A file published whole takes its map variants after it, by its hash.
pub async fn whole_file(live: Arc<Live>, admin: impl Fn(&str) -> String) {
    let (key, issuer) = account(&live, "Maker").await;
    let bearer = issue_token(&key, &issuer, "live.test", lxm::CONTENT_WRITE, now());
    let mut doc = document("Castle", "");
    doc["base"]["map"] = json!("lockout");
    let body = json!({"document": doc}).to_string().into_bytes();
    let (status, v) = call(&live, "POST", "/v1/map-variants", Some(bearer), body).await;
    assert_eq!(status, 201, "{v}");
    let castle = map_id(v["id"].as_str().unwrap());

    let record = json!({
        "id": LOCKOUT, "string": "", "flags": 0, "dwords": [1, 0],
        "variant": "slayer/Rumble Slayer",
    });
    let body = json!({"hoppers": [{"index": 0, "records": [record]}]}).to_string().into_bytes();
    let bearer = Some(admin(lxm::TITLES_WRITE));
    let (status, doc) = call(&live, "PUT", HOPPER, bearer, body).await;
    assert_eq!(status, 200, "{doc}");
    assert_eq!(entries(&doc), [(u64::from(LOCKOUT), None)]);
    let file = doc["published"]["sha256"].as_str().unwrap().to_owned();

    let put = |file: &str, entry: usize, bearer: Option<String>| {
        let live = live.clone();
        let body = json!({
            "file": file,
            "entries": [{"hopper": 0, "entry": entry, "map_variant": castle}],
        });
        async move {
            let url = format!("{HOPPER}/map-variants");
            call(&live, "PUT", &url, bearer, body.to_string().into_bytes()).await
        }
    };
    let bearer = || Some(admin(lxm::TITLES_WRITE));
    assert_eq!(put(&file, 0, None).await.0, 401);
    let player = issue_token(&key, &issuer, "live.test", lxm::TITLES_WRITE, now());
    assert_eq!(put(&file, 0, Some(player)).await.0, 403);
    let (status, e) = put(&"6".repeat(64), 0, bearer()).await;
    assert_eq!(status, 409, "{e}");
    let (status, e) = put(&file, 4, bearer()).await;
    assert_eq!(status, 400, "{e}");
    let (status, r) = put(&file, 0, bearer()).await;
    assert_eq!(status, 200, "{r}");
    let (_, read) = call(&live, "GET", HOPPER, None, vec![]).await;
    assert_eq!(entries(&read), [(u64::from(LOCKOUT), Some(castle.clone()))]);
}
