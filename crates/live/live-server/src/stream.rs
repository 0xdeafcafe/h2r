//! `GET /v1/stream` as a transport-neutral session (docs/live/live-server/api/live-api.md,
//! Streams): what to send a reader for each thing that happens, whatever
//! carries the messages. Two drivers carry them:
//! - axum's WebSocket on a machine (`http::run_stream`), one task a socket;
//! - the Worker's hibernatable WebSockets in the `LiveHub` Durable Object
//!   (crates/live/live-worker), which fans the hub's feeds out to every session.
//!
//! A session's lasting state ([`Resume`]: the filter, the reader's place,
//! who reads) is plain data, so a Durable Object can keep it on the socket
//! and rebuild the session after it wakes.

use std::collections::HashMap;
use std::sync::Arc;

use bytes::Bytes;
use live_proto::pack::LIVE_VERSION;
use live_proto::sign::TOKEN_LEEWAY_S;
use live_proto::{ClientMessage, ErrorCode, StreamMessage, Xuid};
use serde::{Deserialize, Serialize};

use crate::app::{ApiError, Live};
use crate::games::{LiveFrame, WsText};
use crate::packed::{Follow, GameBatch, Tick};
use crate::rtc::Notice;
use crate::sessions::Viewer;
use crate::store::{Query, RecordedEvent};

/// WebSocket close code for a missing, bad or expired token.
pub const CLOSE_UNAUTHORIZED: u16 = 4401;

/// WebSocket close code for a notice-only reader that missed notices
/// ([`StreamSession::notices_lost`]): try again (reconnect and re-read).
pub const CLOSE_NOTICES_LOST: u16 = 1013;

/// WebRTC notices held for a session that could not take them when they
/// came (the Worker's `LiveHub` socket busy with its own message), to be
/// sent when it is free. Notices coalesce per (signal session, recipient)
/// to the highest seq: a notice only says the inbox holds something past
/// a seq, and the reader reads everything after its own cursor anyway.
/// More recipients than [`NoticeQueue::MAX`] and the queue is dropped and
/// the session told it lost notices.
#[derive(Debug, Default)]
pub struct NoticeQueue {
    held: Vec<Notice>,
    lost: bool,
}

impl NoticeQueue {
    /// Distinct (session, recipient) pairs held before the queue gives up.
    pub const MAX: usize = 256;

    /// Holds `n`, or raises an older notice for the same inbox to its seq.
    pub fn push(&mut self, n: &Notice) {
        if self.lost {
            return;
        }
        if let Some(h) = self
            .held
            .iter_mut()
            .find(|h| h.to == n.to && h.session == n.session)
        {
            h.seq = h.seq.max(n.seq);
        } else if self.held.len() < Self::MAX {
            self.held.push(n.clone());
        } else {
            self.lost();
        }
    }

    /// Notices were missed before they could be held.
    pub fn lost(&mut self) {
        self.held = Vec::new();
        self.lost = true;
    }

    pub fn is_empty(&self) -> bool {
        self.held.is_empty() && !self.lost
    }

    /// What `session` is to be sent for the notices held, oldest seq
    /// first; empties the queue.
    pub fn drain(&mut self, session: &StreamSession) -> Vec<Out> {
        let mut held = std::mem::take(&mut self.held);
        if std::mem::take(&mut self.lost) {
            return session.notices_lost().into_iter().collect();
        }
        held.sort_by_key(|n| n.seq);
        held.iter().filter_map(|n| session.on_rtc(n)).collect()
    }
}

/// Events a catch-up reads at a time. A row can carry the whole signed batch.
const PAGE: usize = 8;

/// What the reader asked for in the query string.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamFilter {
    /// Replay from after this position (default: the head).
    pub from: Option<u64>,
    /// `?stream=`: events of one stream only.
    pub stream: Option<String>,
    pub types: Vec<String>,
    pub exclude: Vec<String>,
    /// `?games=`: live frames only for these games (default: all).
    pub games: Vec<String>,
    /// `?frames=packed`: live frames as packed binary messages
    /// (docs/live/live-telemetry/live-telemetry.md, Packed frames); JSON otherwise.
    pub packed: bool,
    /// `?frame_version=9`: packed in the live format
    /// ([`live_proto::pack::LIVE_VERSION`]) and not version 7.
    #[serde(default)]
    pub causal: bool,
    /// `?auth=1`: the first message is a `read` token, on a public server
    /// too, so the reader sees what that account may (a private server
    /// always asks for one).
    pub auth: bool,
    /// `?only=rtc`: no events or frames, only the reader's WebRTC signal
    /// notices (`StreamMessage::Rtc`) and `caught_up`; always authenticated.
    #[serde(default)]
    pub rtc_only: bool,
}

fn invalid(m: &str) -> ApiError {
    ApiError::new(ErrorCode::Invalid, m)
}

/// A comma-separated list from the first of `keys` present.
fn list(p: &HashMap<String, String>, keys: &[&str]) -> Vec<String> {
    keys.iter()
        .find_map(|k| p.get(*k))
        .map(|v| {
            v.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

impl StreamFilter {
    /// From the query string's parameters.
    pub fn from_params(p: &HashMap<String, String>) -> Result<Self, ApiError> {
        let from = p
            .get("from")
            .filter(|v| !v.is_empty())
            .map(|v| {
                v.parse::<u64>()
                    .map_err(|_| invalid("from must be a position"))
            })
            .transpose()?;
        let rtc_only = match p.get("only").map(String::as_str) {
            None | Some("") => false,
            Some("rtc") => true,
            Some(_) => return Err(invalid("only must be rtc")),
        };
        if rtc_only && matches!(p.get("frames").map(String::as_str), Some("packed")) {
            return Err(invalid("only=rtc carries no frames"));
        }
        Ok(StreamFilter {
            from,
            stream: p.get("stream").filter(|s| !s.is_empty()).cloned(),
            types: list(p, &["types", "type"]),
            exclude: list(p, &["exclude"]),
            games: list(p, &["games"]),
            packed: match p.get("frames").map(String::as_str) {
                None | Some("") | Some("json") => false,
                Some("packed") => true,
                Some(_) => return Err(invalid("frames must be json or packed")),
            },
            causal: match p.get("frame_version").map(String::as_str) {
                None | Some("7") => false,
                Some("9") => true,
                Some(_) => return Err(invalid("frame_version must be 7 or 9")),
            },
            auth: rtc_only || matches!(p.get("auth").map(String::as_str), Some("1" | "true")),
            rtc_only,
        })
    }

    /// Whether log events and live frames go to this reader.
    fn shows_log(&self) -> bool {
        !self.rtc_only
    }

    pub fn query(&self, after: u64, limit: usize) -> Query {
        Query {
            after,
            limit,
            stream: self.stream.clone(),
            types: self.types.clone(),
            exclude: self.exclude.clone(),
        }
    }

    fn shows_game(&self, game_id: &str) -> bool {
        if crate::sim_runs::is_sim_id(game_id) {
            return self.games.iter().any(|g| g == game_id);
        }
        self.games.is_empty() || self.games.iter().any(|g| g == game_id)
    }
}

/// A message for the reader.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    Text(WsText),
    Binary(Bytes),
    /// Close the socket with this code and reason; nothing follows.
    Close(u16, String),
}

impl Out {
    fn json(msg: &StreamMessage) -> Out {
        let text = serde_json::to_string(msg).expect("serializes");
        Out::Text(text.into())
    }
}

/// What a session keeps between messages, as plain data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Resume {
    pub filter: StreamFilter,
    /// The last position the reader has been brought past (`None`: still
    /// waiting for its auth message, so nothing replayed yet).
    pub last: Option<u64>,
    pub viewer: Viewer,
    /// An authenticated reader's token end (unix seconds): the socket closes then
    /// unless a fresh token comes.
    pub expires: Option<i64>,
    /// The account an authenticated reader signed its token as: the one
    /// whose WebRTC signal notices it hears.
    #[serde(default)]
    pub account: Option<Xuid>,
}

pub struct StreamSession {
    live: Arc<Live>,
    filter: StreamFilter,
    probe: Query,
    viewer: Viewer,
    expires: Option<i64>,
    account: Option<Xuid>,
    /// `None` until the reader is let in (after its auth message, when one
    /// is due) and caught up.
    last: Option<u64>,
    follow: Follow,
    registered: bool,
}

impl Drop for StreamSession {
    fn drop(&mut self) {
        if self.registered {
            self.live
                .packed()
                .reader(&self.filter.games, self.filter.causal, false);
        }
    }
}

impl StreamSession {
    pub fn new(live: Arc<Live>, filter: StreamFilter) -> Self {
        let probe = filter.query(0, 1);
        StreamSession {
            live,
            filter,
            probe,
            viewer: Viewer::Anonymous,
            expires: None,
            account: None,
            last: None,
            follow: Follow::default(),
            registered: false,
        }
    }

    /// A session as it was ([`StreamSession::resume`]). Packed readers
    /// pick their game streams up again from the last keyframes
    /// ([`StreamSession::rejoin`]).
    pub fn resumed(live: Arc<Live>, r: Resume) -> Self {
        let mut s = StreamSession::new(live, r.filter);
        s.viewer = r.viewer;
        // Older attachments kept the authenticated viewer without its deadline.
        s.expires = r
            .expires
            .or_else(|| (r.viewer != Viewer::Anonymous).then_some(0));
        s.last = r.last;
        s.account = r.account;
        s
    }

    pub fn resume(&self) -> Resume {
        Resume {
            filter: self.filter.clone(),
            last: self.last,
            viewer: self.viewer,
            expires: self.expires,
            account: self.account,
        }
    }

    pub fn filter(&self) -> &StreamFilter {
        &self.filter
    }

    /// Whether the first message must be a token before anything is sent.
    pub fn awaits_auth(&self) -> bool {
        self.last.is_none() && (self.live.policy().private || self.filter.auth)
    }

    /// Whether the reader is let in and caught up: it hears the feeds.
    pub fn is_open(&self) -> bool {
        self.last.is_some() && self.expired(crate::app::now()).is_none()
    }

    /// Whether the log has moved past where an open reader was brought
    /// (events appended while it was being caught up).
    pub fn behind(&self) -> bool {
        self.last.is_some_and(|last| last < self.live.position())
    }

    /// When the reader's token runs out, including leeway. Anonymous readers have no deadline.
    pub fn deadline(&self) -> Option<i64> {
        self.expires.map(|exp| exp.saturating_add(TOKEN_LEEWAY_S))
    }

    pub fn head(&self) -> u64 {
        self.live.position()
    }

    fn sees_event(&self, e: &RecordedEvent) -> bool {
        !crate::sim_runs::is_sim_stream(&e.body.stream)
            || self.filter.stream.as_deref() == Some(e.body.stream.as_str())
    }

    /// Replay one page up to a fixed log head. Send each page before reading
    /// the next. Only the final opening page announces catch-up.
    pub async fn replay_page(
        &mut self,
        head: u64,
        opening: bool,
    ) -> Result<(Vec<Out>, bool), String> {
        if self.awaits_auth() && self.expires.is_none() {
            return Ok((vec![Self::auth_timed_out()], true));
        }
        let mut cursor = self.last.or(self.filter.from).unwrap_or(head);
        let mut out = Vec::new();
        if !self.filter.shows_log() {
            cursor = head;
        }
        if cursor < head {
            let batch = self
                .live
                .store()
                .read(&self.filter.query(cursor, PAGE))
                .await
                .map_err(|e| e.to_string())?;
            for e in &batch {
                if e.position > head {
                    break;
                }
                if self.sees_event(e)
                    && let Some(w) = self.live.wire_for(e, self.viewer)
                {
                    out.push(Out::json(&StreamMessage::Event { event: Box::new(w) }));
                }
                cursor = e.position;
            }
            if batch.len() < PAGE || batch.last().is_some_and(|e| e.position >= head) {
                cursor = head;
            }
        }
        if let Some(close) = self.expired(crate::app::now()) {
            return Ok((vec![close], true));
        }
        self.last = Some(cursor);
        let done = cursor >= head;
        if done && opening {
            out.push(Out::json(&StreamMessage::CaughtUp { position: cursor }));
            if self.filter.packed {
                out.extend(self.rejoin());
            }
        }
        Ok((out, done))
    }

    /// A text message from the reader: its auth message or a fresh token. `Ok(true)`: the reader was just let in, so
    /// start replay with [`StreamSession::replay_page`]. `Err`: close with it.
    pub fn on_text(&mut self, text: &str) -> Result<bool, Out> {
        if text.len() > crate::http::MAX_WS_MESSAGE {
            return Err(Out::Close(1009, "message too large".into()));
        }
        let waiting = self.awaits_auth();
        if !waiting && self.expires.is_none() {
            // An anonymous stream stays anonymous.
            return Ok(false);
        }
        let parsed = match serde_json::from_str::<ClientMessage>(text) {
            Ok(ClientMessage::Auth { token }) => self.live.read_viewer_until(&token),
            _ => Err(ApiError::new(
                ErrorCode::Unauthorized,
                "expected {\"kind\":\"auth\",\"token\":...}",
            )),
        };
        match parsed {
            Ok((viewer, account, exp)) => {
                self.viewer = viewer;
                self.account = account;
                self.expires = Some(exp);
                Ok(waiting)
            }
            Err(e) => Err(Out::Close(CLOSE_UNAUTHORIZED, e.message)),
        }
    }

    /// The close for a reader that never sent its auth message in time.
    pub fn auth_timed_out() -> Out {
        Out::Close(CLOSE_UNAUTHORIZED, "send an auth message first".into())
    }

    /// The close to send when an authenticated reader's token has run out.
    pub fn expired(&self, now: i64) -> Option<Out> {
        self.deadline()
            .filter(|d| now >= *d)
            .map(|_| Out::Close(CLOSE_UNAUTHORIZED, "token expired".into()))
    }

    /// A new event from the feed.
    pub fn on_event(&mut self, e: &RecordedEvent) -> Option<Out> {
        if !self.is_open() {
            return None;
        }
        let last = self.last.as_mut()?;
        if e.position <= *last {
            return None;
        }
        *last = e.position;
        (self.filter.shows_log() && self.probe.matches(e) && self.sees_event(e))
            .then(|| self.live.wire_for(e, self.viewer))
            .flatten()
            .map(|w| Out::json(&StreamMessage::Event { event: Box::new(w) }))
    }

    /// A live frame, for a JSON reader.
    pub fn on_frame(&self, f: &LiveFrame) -> Option<Out> {
        (self.is_open()
            && self.filter.shows_log()
            && !self.filter.packed
            && self.filter.shows_game(&f.frame.game_id)
            && self.live.frame_shows(f, self.viewer))
        .then(|| Out::Text(f.json_message()))
    }

    /// A WebRTC signal held for an account: told to that account's own
    /// open readers (`StreamMessage::Rtc`), and to no one else.
    pub fn on_rtc(&self, n: &Notice) -> Option<Out> {
        (self.is_open() && self.account == Some(n.to)).then(|| {
            Out::json(&StreamMessage::Rtc {
                session: n.session.clone(),
                seq: n.seq,
            })
        })
    }

    /// The reader missed notices (it fell behind them, or a queue of them
    /// could not be kept): a notice-only reader is closed with 1013 to
    /// reconnect, and reads its inboxes again after `caught_up`. Any other
    /// reader goes on; it does not act on notices.
    pub fn notices_lost(&self) -> Option<Out> {
        self.filter
            .rtc_only
            .then(|| Out::Close(CLOSE_NOTICES_LOST, "rtc notices lagged".into()))
    }

    /// A tick of every game's packed frames, for a packed reader.
    pub fn on_tick(&mut self, tick: &Tick) -> Option<Out> {
        if !self.is_open() || !self.filter.packed {
            return None;
        }
        if tick
            .games
            .first()
            .is_none_or(|b| (b.version == LIVE_VERSION) != self.filter.causal)
        {
            return None;
        }
        let ids = tick.games.iter().map(|b| b.game_id.as_str());
        let shown: Vec<bool> = self
            .live
            .games_show(ids, self.viewer)
            .into_iter()
            .zip(&tick.games)
            .map(|(shows, b)| shows && self.filter.shows_game(&b.game_id))
            .collect();
        self.follow.take_tick(tick, &shown).map(Out::Binary)
    }

    /// One game's packed batch, for a packed reader of that game.
    pub fn on_game_batch(&mut self, b: &GameBatch) -> Option<Out> {
        if !self.is_open()
            || !self.filter.packed
            || (b.version == LIVE_VERSION) != self.filter.causal
            || !self.filter.shows_game(&b.game_id)
        {
            return None;
        }
        if self.live.games_show([b.game_id.as_str()], self.viewer)[0] {
            self.follow.take_batch(b).map(Out::Binary)
        } else {
            None
        }
    }

    /// A packed reader's games' frames since their last keyframes that it
    /// does not have yet, in one message: on opening, and after it fell
    /// behind (a slow reader skips some, and picks its streams up again).
    pub fn rejoin(&mut self) -> Option<Out> {
        if !self.is_open() || !self.filter.packed {
            return None;
        }
        if !self.registered {
            self.live
                .packed()
                .reader(&self.filter.games, self.filter.causal, true);
            self.registered = true;
        }
        let mut out = Vec::new();
        self.live.join_packed(
            &self.filter.games,
            self.filter.causal,
            self.viewer,
            &mut self.follow,
            &mut out,
        );
        (!out.is_empty()).then(|| Out::Binary(out.into()))
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use live_proto::sign::{AccountRequest, KeyPair};

    async fn live(private: bool) -> (Arc<Live>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "h2live-stream-{}-{}",
            std::process::id(),
            live_proto::sign::random_id()
        ));
        let identity = crate::ServerIdentity::open(&dir, Some("live.test")).unwrap();
        let policy = crate::Policy {
            private,
            ..crate::Policy::default()
        };
        let live = Live::start(Arc::new(crate::store::MemoryStore::new()), identity, policy)
            .await
            .unwrap();
        (live, dir)
    }

    async fn sign_up(live: &Live, name: &str) {
        let req = AccountRequest::sign(
            &KeyPair::generate(),
            name,
            None,
            "live.test",
            crate::app::now(),
        );
        live.create_account(&req).await.unwrap();
    }

    fn text(o: &Out) -> serde_json::Value {
        match o {
            Out::Text(t) => serde_json::from_str(t).unwrap(),
            other => panic!("not text: {other:?}"),
        }
    }

    fn params(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn filters_read_the_query_string() {
        let f = StreamFilter::from_params(&params(&[
            ("from", "12"),
            ("type", "a, b,"),
            ("exclude", "c"),
            ("games", "g1"),
            ("frames", "packed"),
            ("auth", "1"),
        ]))
        .unwrap();
        assert_eq!(f.from, Some(12));
        assert_eq!(f.types, ["a", "b"]);
        assert_eq!(f.exclude, ["c"]);
        assert_eq!(f.games, ["g1"]);
        assert!(f.packed && f.auth && !f.causal);
        let causal = StreamFilter::from_params(&params(&[("frames", "packed"), ("frame_version", "9")])).unwrap();
        assert!(causal.packed && causal.causal);
        let mut attachment = serde_json::to_value(&f).unwrap();
        attachment.as_object_mut().unwrap().remove("causal");
        assert_eq!(serde_json::from_value::<StreamFilter>(attachment).unwrap(), f);
        assert!(StreamFilter::from_params(&params(&[("frame_version", "8")])).is_err());
        assert_eq!(
            StreamFilter::from_params(&params(&[])).unwrap(),
            StreamFilter::default()
        );
        assert!(StreamFilter::from_params(&params(&[("from", "x")])).is_err());
        assert!(StreamFilter::from_params(&params(&[("frames", "xml")])).is_err());
        let rtc = StreamFilter::from_params(&params(&[("only", "rtc")])).unwrap();
        assert!(rtc.rtc_only && rtc.auth, "a notice reader always authenticates");
        assert!(StreamFilter::from_params(&params(&[("only", "rtc"), ("frames", "packed")])).is_err());
        assert!(StreamFilter::from_params(&params(&[("only", "events")])).is_err());
    }

    #[tokio::test]
    async fn a_session_replays_follows_and_resumes_where_it_was() {
        let (live, dir) = live(false).await;
        sign_up(&live, "Alpha").await;
        let head = live.position();
        assert!(head > 0);

        // From the start: the log so far, then caught_up at the head.
        let filter = StreamFilter {
            from: Some(0),
            ..StreamFilter::default()
        };
        let mut s = StreamSession::new(live.clone(), filter);
        assert!(!s.awaits_auth() && !s.is_open());
        let (out, done) = s.replay_page(head, true).await.unwrap();
        assert!(done);
        let last = text(out.last().unwrap());
        assert_eq!(last["kind"], "caught_up");
        assert_eq!(last["position"], head);
        assert!(out.len() > 1, "replayed the sign-up");
        assert!(!s.behind());

        // New events from the feed, each once.
        let mut feed = live.feed();
        sign_up(&live, "Bravo").await;
        assert!(s.behind());
        let e = feed.recv().await.unwrap();
        let sent = s.on_event(&e).expect("an event");
        assert_eq!(text(&sent)["kind"], "event");
        assert_eq!(s.on_event(&e), None, "not twice");

        // Its place survives as plain data (a socket attachment).
        let saved: Resume =
            serde_json::from_str(&serde_json::to_string(&s.resume()).unwrap()).unwrap();
        assert_eq!(saved, s.resume());
        assert_eq!(saved.last, Some(e.position));
        let mut back = StreamSession::resumed(live.clone(), saved);
        assert!(back.is_open());
        assert_eq!(back.on_event(&e), None, "already sent before the wake");
        // What it missed while it was not following comes from the store.
        while let Ok(e) = feed.try_recv() {
            let _ = s.on_event(&e);
        }
        let before = back.resume().last.unwrap();
        sign_up(&live, "Charlie").await;
        let (missed, _) = back.replay_page(back.head(), false).await.unwrap();
        assert!(!missed.is_empty());
        assert!(back.resume().last.unwrap() > before);
        assert!(!back.behind());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn replay_sends_bounded_pages_before_caught_up() {
        let (live, dir) = live(false).await;
        for name in ["One", "Two", "Three", "Four"] {
            sign_up(&live, name).await;
        }
        let head = live.position();
        assert!(head > PAGE as u64);
        let mut reader = StreamSession::new(
            live,
            StreamFilter {
                from: Some(0),
                ..Default::default()
            },
        );
        let mut prior = 0;
        loop {
            let (page, done) = reader.replay_page(head, true).await.unwrap();
            assert!(page.len() <= PAGE + usize::from(done));
            for msg in &page {
                let value = text(msg);
                if value["kind"] == "event" {
                    let position = value["event"]["position"].as_u64().unwrap();
                    assert!(position > prior);
                    prior = position;
                } else {
                    assert!(done);
                    assert_eq!(value["kind"], "caught_up");
                    assert_eq!(value["position"], head);
                }
            }
            if done {
                break;
            }
        }
        assert_eq!(reader.resume().last, Some(head));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn public_stream_expires_authenticated_viewers_including_older_attachments() {
        let (live, dir) = live(false).await;
        let token = live_proto::sign::issue_token(
            &live.identity.key,
            &live.identity.author(),
            live.id(),
            live_proto::lxm::READ,
            crate::app::now(),
        );
        let mut reader = StreamSession::new(
            live.clone(),
            StreamFilter {
                auth: true,
                ..Default::default()
            },
        );
        let auth = serde_json::json!({"kind": "auth", "token": token}).to_string();
        assert_eq!(reader.on_text(&auth), Ok(true));
        assert!(reader.deadline().is_some());
        reader.replay_page(reader.head(), true).await.unwrap();
        let mut legacy = reader.resume();
        legacy.expires = None;
        let stale = StreamSession::resumed(live, legacy);
        assert!(!stale.is_open());
        assert!(stale.expired(crate::app::now()).is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_private_session_waits_for_its_token() {
        let (live, dir) = live(true).await;
        sign_up(&live, "Alpha").await;
        let mut s = StreamSession::new(live.clone(), StreamFilter::default());
        assert!(s.awaits_auth());
        // Nothing reaches a reader before it is let in.
        let mut feed = live.feed();
        sign_up(&live, "Bravo").await;
        let e = feed.recv().await.unwrap();
        assert_eq!(s.on_event(&e), None);
        assert_eq!(s.rejoin(), None);
        assert_eq!(s.expired(i64::MAX), None, "no token yet");

        // Still waiting after a wake.
        let back = StreamSession::resumed(live.clone(), s.resume());
        assert!(back.awaits_auth());

        match s.on_text("{\"kind\":\"hello\"}") {
            Err(Out::Close(code, _)) => assert_eq!(code, CLOSE_UNAUTHORIZED),
            other => panic!("expected a close, got {other:?}"),
        }
        match s.on_text("{\"kind\":\"auth\",\"token\":\"not-a-token\"}") {
            Err(Out::Close(code, _)) => assert_eq!(code, CLOSE_UNAUTHORIZED),
            other => panic!("expected a close, got {other:?}"),
        }
        assert_eq!(
            StreamSession::auth_timed_out(),
            Out::Close(CLOSE_UNAUTHORIZED, "send an auth message first".into())
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_private_token_runs_out() {
        let (live, dir) = live(true).await;
        let s = StreamSession::resumed(
            live,
            Resume {
                filter: StreamFilter::default(),
                last: Some(0),
                viewer: Viewer::Anonymous,
                expires: Some(1_000),
                account: None,
            },
        );
        assert_eq!(s.deadline(), Some(1_000 + TOKEN_LEEWAY_S));
        assert_eq!(s.expired(1_000), None, "the leeway");
        assert!(matches!(
            s.expired(1_000 + TOKEN_LEEWAY_S),
            Some(Out::Close(CLOSE_UNAUTHORIZED, _))
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A busy session's notices coalesce per inbox to the highest seq and
    /// go to their recipient only; one that cannot be held closes a
    /// notice reader with 1013 (and only a notice reader).
    #[tokio::test]
    async fn held_notices_coalesce_and_a_lost_one_closes_a_notice_reader() {
        let (live, dir) = live(false).await;
        let me = Xuid(0x0009_0000_0000_0001);
        let reader = |rtc_only| {
            StreamSession::resumed(
                live.clone(),
                Resume {
                    filter: StreamFilter { rtc_only, auth: rtc_only, ..Default::default() },
                    last: Some(0),
                    viewer: Viewer::Anonymous,
                    expires: Some(i64::MAX / 2),
                    account: Some(me),
                },
            )
        };
        let (notices, other) = (reader(true), reader(false));
        assert!(notices.is_open());
        let n = |session: &str, to, seq| Notice { session: session.into(), to, seq };

        let mut q = NoticeQueue::default();
        assert!(q.is_empty());
        q.push(&n("s1", me, 4));
        q.push(&n("s1", me, 9));
        q.push(&n("s1", me, 6));
        q.push(&n("s2", me, 7));
        q.push(&n("s1", Xuid(2), 8));
        let sent: Vec<_> = q.drain(&notices).iter().map(|o| (text(o)["session"].clone(), text(o)["seq"].clone())).collect();
        assert_eq!(sent, [("s2".into(), 7.into()), ("s1".into(), 9.into())]);
        assert!(q.is_empty() && q.drain(&notices).is_empty());

        // More inboxes than it holds: the reader missed some.
        for i in 0..=NoticeQueue::MAX as u64 {
            q.push(&n(&format!("s{i}"), me, i + 1));
        }
        assert!(!q.is_empty());
        assert_eq!(
            q.drain(&notices),
            [Out::Close(CLOSE_NOTICES_LOST, "rtc notices lagged".into())]
        );
        assert!(q.is_empty());
        q.lost();
        assert!(q.drain(&other).is_empty(), "a full reader goes on");
        assert_eq!(other.notices_lost(), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
