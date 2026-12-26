//! WebRTC signalling routes: who may signal whom in a session, what each
//! reader sees, and the caps (docs/live/live-server/api/live-api-social.md, "WebRTC signalling").
use crate::common::*;

use std::collections::BTreeMap;

use axum::http::{Method, StatusCode};
use live_proto::rtc::{INBOX_MAX, Inbox, Sent};
use live_proto::session::{NewSession, Slots, Visibility};
use live_proto::{lxm, mailbox};
use serde_json::{Value, json};

async fn session(h: &Harness, host: &User, visibility: Visibility) -> String {
    assert_eq!(h.sign_in(host).await.status, StatusCode::CREATED);
    let new = NewSession {
        addr: Some("127.0.0.1".parse().unwrap()),
        port: 31000,
        host_address: vec![0; 36],
        slots: Slots {
            public_filled: 1,
            public_open: 1,
            ..Default::default()
        },
        attributes: BTreeMap::new(),
        flags: "custom".into(),
        hopper_id: None,
        map: None,
        name: None,
        language: None,
        visibility,
        map_id: None,
        skulls: None,
        campaign: None,
        ping_ms: None,
        variant_ext: None,
        rules: None,
        firefight: None,
        browser: None,
    };
    let r = h
        .call(
            Method::POST,
            "/v1/sessions",
            &[
                h.bearer(host, lxm::SESSIONS_WRITE),
                ("content-type", "application/json".into()),
            ],
            serde_json::to_vec(&new).unwrap(),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.error());
    r.json()["session_id"].as_str().unwrap().into()
}

async fn invite_accepted(h: &Harness, host: &User, guest: &User, id: &str) {
    let r = h
        .post_event(
            host,
            h.event(
                host,
                &mailbox::stream(guest.xuid),
                mailbox::SENT,
                json!({"from": host.xuid, "session_id": id}),
            ),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.error());
    let n = r.json()["position"].as_u64().unwrap();
    let r = h
        .post_event(
            guest,
            h.event(
                guest,
                &mailbox::stream(guest.xuid),
                mailbox::ANSWERED,
                json!({"by": guest.xuid, "session_id": id, "invite_id": n, "answer": "accept"}),
            ),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.error());
}

async fn post(h: &Harness, who: &User, id: &str, body: Value) -> Resp {
    post_with(h, h.bearer(who, lxm::SESSIONS_RTC), id, body).await
}

async fn post_with(h: &Harness, auth: (&'static str, String), id: &str, body: Value) -> Resp {
    h.call(
        Method::POST,
        &format!("/v1/sessions/{id}/rtc"),
        &[auth, ("content-type", "application/json".into())],
        serde_json::to_vec(&body).unwrap(),
    )
    .await
}

async fn read(h: &Harness, who: &User, id: &str, after: u64) -> Resp {
    h.call(
        Method::GET,
        &format!("/v1/sessions/{id}/rtc?after={after}"),
        &[h.bearer(who, lxm::SESSIONS_RTC)],
        axum::body::Body::empty(),
    )
    .await
}

fn inbox(r: &Resp) -> Inbox {
    assert_eq!(r.status, StatusCode::OK, "{}", r.error());
    serde_json::from_slice(&r.body).unwrap()
}

fn offer(link: &str) -> Value {
    json!({"link": link, "signal": {"kind": "offer", "sdp": "v=0"}})
}

async fn accounts(h: &Harness) -> (User, User, User) {
    let host = h.create("Host").await;
    let joiner = h.create("Joiner").await;
    let other = h.create("Other").await;
    for u in [&joiner, &other] {
        assert_eq!(h.sign_in(u).await.status, StatusCode::CREATED);
    }
    (host, joiner, other)
}

#[tokio::test]
async fn a_joiner_and_the_host_trade_an_offer_and_an_answer() {
    let h = harness().await;
    let (host, joiner, other) = accounts(&h).await;
    let id = session(&h, &host, Visibility::Public).await;

    let r = post(&h, &joiner, &id, offer("a1")).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.error());
    let first: Sent = serde_json::from_slice(&r.body).unwrap();

    let r = read(&h, &host, &id, 0).await;
    assert_eq!(r.headers["cache-control"], "private, no-store");
    let got = inbox(&r);
    assert_eq!(got.signals.len(), 1);
    let s = &got.signals[0];
    assert_eq!((s.seq, s.from, s.link.as_str()), (first.seq, joiner.xuid, "a1"));
    // A second read still holds it.
    assert_eq!(inbox(&read(&h, &host, &id, 0).await).signals.len(), 1);

    // The host answers the account that offered.
    let answer = json!({
        "to": joiner.xuid, "link": "a1",
        "signal": {"kind": "answer", "sdp": "v=0 answer"}
    });
    let r = post(&h, &host, &id, answer).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.error());
    let back = inbox(&read(&h, &joiner, &id, 0).await);
    assert_eq!(back.signals.len(), 1);
    assert_eq!(back.signals[0].from, host.xuid);
    assert!(back.signals[0].seq > first.seq);

    // `after` filters, in order.
    for n in 0..2 {
        let c = json!({"link": "a1", "signal": {"kind": "candidate", "candidate": format!("candidate:{n}")}});
        assert_eq!(post(&h, &joiner, &id, c).await.status, StatusCode::OK);
    }
    let all = inbox(&read(&h, &host, &id, 0).await).signals;
    assert_eq!(all.len(), 3);
    assert!(all.windows(2).all(|w| w[0].seq < w[1].seq));
    let after = inbox(&read(&h, &host, &id, all[0].seq).await).signals;
    assert_eq!(after.len(), 2);
    assert!(inbox(&read(&h, &host, &id, all[2].seq).await).signals.is_empty());

    // A third account in the (public) session reads only its own inbox.
    assert!(inbox(&read(&h, &other, &id, 0).await).signals.is_empty());
}

#[tokio::test]
async fn the_host_signals_only_accounts_that_signalled_it_or_are_members() {
    let h = harness().await;
    let (host, joiner, other) = accounts(&h).await;
    let id = session(&h, &host, Visibility::Public).await;
    let bye = |to: &User| json!({"to": to.xuid, "link": "a1", "signal": {"kind": "bye"}});

    let r = post(&h, &host, &id, bye(&other)).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.error());
    // No recipient named.
    let r = post(&h, &host, &id, json!({"link": "a1", "signal": {"kind": "bye"}})).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);

    assert_eq!(post(&h, &joiner, &id, offer("a1")).await.status, StatusCode::OK);
    assert_eq!(post(&h, &host, &id, bye(&joiner)).await.status, StatusCode::OK);
    // `other` still never signalled.
    assert_eq!(post(&h, &host, &id, bye(&other)).await.status, StatusCode::FORBIDDEN);
    // A guest can signal no one but the host.
    let to_other = json!({"to": other.xuid, "link": "a1", "signal": {"kind": "bye"}});
    assert_eq!(post(&h, &joiner, &id, to_other).await.status, StatusCode::FORBIDDEN);
    // Nor oneself.
    let to_self = json!({"to": joiner.xuid, "link": "a1", "signal": {"kind": "bye"}});
    assert_eq!(post(&h, &joiner, &id, to_self).await.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn an_invite_only_session_admits_only_invited_accounts() {
    let h = harness().await;
    let (host, joiner, other) = accounts(&h).await;
    let id = session(&h, &host, Visibility::Invite).await;

    let r = post(&h, &other, &id, offer("a1")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.error());
    assert_eq!(read(&h, &other, &id, 0).await.status, StatusCode::FORBIDDEN);

    invite_accepted(&h, &host, &joiner, &id).await;
    assert_eq!(post(&h, &joiner, &id, offer("a1")).await.status, StatusCode::OK);
    assert_eq!(inbox(&read(&h, &host, &id, 0).await).signals.len(), 1);
    // The invited guest's inbox is its own: the host's offer-less inbox is
    // not readable by the uninvited.
    assert_eq!(read(&h, &other, &id, 0).await.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_player_who_cannot_have_the_map_tells_the_host() {
    let h = harness().await;
    let (host, joiner, _) = accounts(&h).await;
    let id = session(&h, &host, Visibility::Public).await;
    let signal = json!({"kind": "refused", "map_id": "ab".repeat(32), "code": "variant_base_missing"});
    let r = post(&h, &joiner, &id, json!({"link": "r1", "signal": signal})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.error());
    let got = inbox(&read(&h, &host, &id, 0).await).signals;
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].from, joiner.xuid);
    assert_eq!(serde_json::to_value(&got[0].signal).unwrap(), signal);
}

#[tokio::test]
async fn a_missing_session_and_a_bad_body_are_refused() {
    let h = harness().await;
    let (host, joiner, _) = accounts(&h).await;
    let id = session(&h, &host, Visibility::Public).await;

    let r = post(&h, &joiner, "nope", offer("a1")).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(read(&h, &joiner, "nope", 0).await.status, StatusCode::NOT_FOUND);
    for bad in [
        offer("has space"),
        offer(""),
        json!({"link": "a1", "signal": {"kind": "offer", "sdp": "x".repeat(16 * 1024 + 1)}}),
        json!({"link": "a1", "signal": {"kind": "nonsense"}}),
        json!({"link": "a1", "signal": {"kind": "refused", "map_id": "ab".repeat(32), "code": "Words for the host."}}),
        json!({"link": "a1", "signal": {"kind": "refused", "map_id": "ab", "code": "variant_missing"}}),
    ] {
        let r = post(&h, &joiner, &id, bad).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.error());
    }
    let r = h
        .call(
            Method::GET,
            &format!("/v1/sessions/{id}/rtc?after=x"),
            &[h.bearer(&joiner, lxm::SESSIONS_RTC)],
            axum::body::Body::empty(),
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn tokens_must_be_for_rtc_and_are_used_once() {
    let h = harness().await;
    let (host, joiner, _) = accounts(&h).await;
    let id = session(&h, &host, Visibility::Public).await;

    let r = post_with(&h, h.bearer(&joiner, lxm::SESSIONS_RELAY), &id, offer("a1")).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.error());
    let r = h
        .call(
            Method::POST,
            &format!("/v1/sessions/{id}/rtc"),
            &[("content-type", "application/json".into())],
            serde_json::to_vec(&offer("a1")).unwrap(),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);

    let auth = h.bearer(&joiner, lxm::SESSIONS_RTC);
    let r = post_with(&h, auth.clone(), &id, offer("a1")).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.error());
    let r = post_with(&h, auth, &id, offer("a1")).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.error());
}

#[tokio::test]
async fn an_inbox_keeps_inbox_max_and_a_sender_is_rate_limited() {
    let h = harness().await;
    let host = h.create("Host").await;
    let id = session(&h, &host, Visibility::Public).await;
    // Each sender stays under its own cap, and together they overflow the
    // host's inbox.
    let mut last = 0;
    let senders = INBOX_MAX / 40 + 2;
    let mut users = Vec::new();
    for n in 0..senders {
        let u = h.create(&format!("Guest{n}")).await;
        assert_eq!(h.sign_in(&u).await.status, StatusCode::CREATED);
        users.push(u);
    }
    let mut sent = 0;
    'fill: for u in users.iter().cycle() {
        for _ in 0..40 {
            let r = post(&h, u, &id, offer("a1")).await;
            assert_eq!(r.status, StatusCode::OK, "{}", r.error());
            last = serde_json::from_slice::<Sent>(&r.body).unwrap().seq;
            sent += 1;
            if sent == INBOX_MAX + 10 {
                break 'fill;
            }
        }
    }
    let got = inbox(&read(&h, &host, &id, 0).await).signals;
    assert_eq!(got.len(), INBOX_MAX);
    assert_eq!(got.last().unwrap().seq, last);
    assert_eq!(got[0].seq, last - INBOX_MAX as u64 + 1);

    // One account past its window cap is refused.
    let flood = &users[0];
    let mut refused = None;
    for _ in 0..live_server::rtc::SEND_MAX + 1 {
        let r = post(&h, flood, &id, offer("a1")).await;
        if r.status != StatusCode::OK {
            refused = Some(r.status);
            break;
        }
    }
    assert_eq!(refused, Some(StatusCode::TOO_MANY_REQUESTS));
}

/// A notice-only `/v1/stream` socket (`?only=rtc`) for `who`, past its
/// `caught_up`.
async fn notices(
    addr: std::net::SocketAddr,
    h: &Harness,
    who: &User,
) -> tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>> {
    use futures_util::SinkExt;
    use tokio_tungstenite::tungstenite::Message;
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/v1/stream?only=rtc"))
        .await
        .unwrap();
    let token = h.token(&who.key, &who.author, lxm::READ);
    ws.send(Message::Text(json!({"kind": "auth", "token": token}).to_string().into()))
        .await
        .unwrap();
    let first = next_text(&mut ws).await.expect("caught_up");
    assert_eq!(first["kind"], "caught_up", "{first}");
    ws
}

/// The next text message, or None after half a second of silence.
async fn next_text<S>(ws: &mut S) -> Option<Value>
where
    S: futures_util::Stream<Item = Result<tokio_tungstenite::tungstenite::Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    use futures_util::StreamExt;
    loop {
        let msg = tokio::time::timeout(std::time::Duration::from_millis(500), ws.next())
            .await
            .ok()??
            .unwrap();
        if let tokio_tungstenite::tungstenite::Message::Text(t) = msg {
            return Some(serde_json::from_str(&t).unwrap());
        }
    }
}

#[tokio::test]
async fn a_signal_is_a_notice_on_its_recipients_stream_and_no_one_elses() {
    let h = harness().await;
    let (host, joiner, other) = accounts(&h).await;
    let id = session(&h, &host, Visibility::Public).await;
    use std::future::IntoFuture;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(axum::serve(listener, h.app.clone()).into_future());

    let mut host_ws = notices(addr, &h, &host).await;
    let mut joiner_ws = notices(addr, &h, &joiner).await;
    let mut other_ws = notices(addr, &h, &other).await;

    // The joiner's offer lands in the host's inbox: the host is told.
    let r = post(&h, &joiner, &id, offer("a1")).await;
    let sent: Sent = serde_json::from_slice(&r.body).unwrap();
    let n = next_text(&mut host_ws).await.expect("the host's notice");
    assert_eq!(n, json!({"kind": "rtc", "session": id, "seq": sent.seq}));
    assert_eq!(next_text(&mut joiner_ws).await, None, "the sender is not told");

    // The host's answer lands in the joiner's: the joiner is told.
    let answer = json!({"to": joiner.xuid, "link": "a1", "signal": {"kind": "answer", "sdp": "v=0"}});
    let r = post(&h, &host, &id, answer).await;
    let sent: Sent = serde_json::from_slice(&r.body).unwrap();
    let n = next_text(&mut joiner_ws).await.expect("the joiner's notice");
    assert_eq!(n, json!({"kind": "rtc", "session": id, "seq": sent.seq}));
    assert_eq!(next_text(&mut host_ws).await, None);
    // A third account in the session hears neither.
    assert_eq!(next_text(&mut other_ws).await, None);

    // An anonymous notice reader is refused: it must authenticate.
    let (mut anon, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/v1/stream?only=rtc"))
        .await
        .unwrap();
    let r = post(&h, &joiner, &id, offer("a2")).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(next_text(&mut anon).await.is_none_or(|v| v["kind"] != "rtc"));
}

/// A notice socket that does not read while signals land is not skipped:
/// each notice waits for it, in order (past the server's backlog it would
/// be closed with 1013 instead, `notices_lost`).
#[tokio::test]
async fn a_slow_notice_socket_still_hears_every_notice() {
    let h = harness().await;
    let (host, joiner, _) = accounts(&h).await;
    let id = session(&h, &host, Visibility::Public).await;
    use std::future::IntoFuture;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(axum::serve(listener, h.app.clone()).into_future());

    let mut host_ws = notices(addr, &h, &host).await;
    let mut seqs = Vec::new();
    for i in 0..8 {
        let r = post(&h, &joiner, &id, offer(&format!("a{i}"))).await;
        seqs.push(serde_json::from_slice::<Sent>(&r.body).unwrap().seq);
    }
    // The host reads only now.
    let mut heard = Vec::new();
    while let Some(n) = next_text(&mut host_ws).await {
        assert_eq!(n["kind"], "rtc");
        heard.push(n["seq"].as_u64().unwrap());
    }
    assert_eq!(heard, seqs);
}
