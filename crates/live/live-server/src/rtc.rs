//! WebRTC signalling: `POST` and `GET /v1/sessions/{id}/rtc`
//! (docs/live/live-server/api/live-api-social.md, "WebRTC signalling"). A browser player and a
//! native player in one session trade SDP offers, answers and ICE candidates
//! through Live, then talk over the data channel they open
//! (`live_proto::rtc`).
//!
//! - Both routes need a `sessions.rtc` bearer (one use per token) from an
//!   account.
//! - A signal waits in memory for its recipient, in one inbox per
//!   (session, account), for [`SIGNAL_TTL_S`] seconds. It is never written
//!   to the event log. A read does not take it: it stays until it runs out,
//!   so a lost answer can be read again, and the reader asks for what is
//!   after the last `seq` it saw.
//! - An inbox holds [`INBOX_MAX`] signals (the oldest go first) and the
//!   server [`RECIPIENTS_MAX`] inboxes (the one that runs out soonest goes
//!   first). An account may send [`SEND_MAX`] signals in [`SEND_WINDOW_S`]
//!   seconds: an offer and a burst of candidates fit, a flood does not.
//! - Who may signal whom ([`Live::rtc_send_check`]): the session must be
//!   open. A guest signals only the host, if the session is public, the
//!   guest's invitation was accepted, or the guest is in the session's
//!   roster. The host signals only an account that has signalled it and
//!   whose signal is still held, or that is in the roster, or whose
//!   invitation was accepted.
//! - Each signal held is a notice on the recipient's own `/v1/stream`
//!   sockets ([`Notice`], `StreamMessage::Rtc`), so a console reads its
//!   inbox when told to and never polls it.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use live_proto::mailbox::Answer;
use live_proto::rtc::{
    INBOX_MAX, Inbox, Incoming, MAX_SIGNAL_TEXT, Outgoing, SIGNAL_TTL_S, Sent, valid_link,
};
use live_proto::{Author, ErrorCode, Xuid, lxm};

use crate::app::{ApiError, Live, invalid, now};

/// The most inboxes the server holds at once.
pub const RECIPIENTS_MAX: usize = 4096;
/// The most signals one account sends in [`SEND_WINDOW_S`] seconds.
pub const SEND_MAX: u32 = 60;
pub const SEND_WINDOW_S: i64 = 10;

type Key = (String, Xuid);

#[derive(Default)]
struct Inner {
    next_seq: u64,
    inboxes: HashMap<Key, VecDeque<(Incoming, i64)>>,
    /// Per sender: when its window began and what it has sent since.
    sent: HashMap<Xuid, (i64, u32)>,
}

impl Inner {
    fn prune(&mut self, now: i64) {
        self.inboxes.retain(|_, q| {
            q.retain(|(_, exp)| *exp > now);
            !q.is_empty()
        });
        if self.sent.len() > RECIPIENTS_MAX {
            self.sent.retain(|_, (at, _)| now - *at < SEND_WINDOW_S);
        }
    }
}

/// A signal held for `to` in `session`: what a `/v1/stream` socket of
/// that account is told (`StreamMessage::Rtc`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub session: String,
    pub to: Xuid,
    pub seq: u64,
}

/// Notices not yet taken by a slow stream before it lags (and misses some:
/// a reader that lagged reads its inboxes again).
const NOTICE_BACKLOG: usize = 256;

/// The held signals.
pub struct Signals {
    inner: Mutex<Inner>,
    notices: tokio::sync::broadcast::Sender<Arc<Notice>>,
}

impl Default for Signals {
    fn default() -> Self {
        Self {
            inner: Mutex::default(),
            notices: tokio::sync::broadcast::channel(NOTICE_BACKLOG).0,
        }
    }
}

impl Signals {
    /// Every signal held from now on, as it is held.
    pub fn notices(&self) -> tokio::sync::broadcast::Receiver<Arc<Notice>> {
        self.notices.subscribe()
    }

    /// Holds a signal from `from` for `to` in `session` until `now` plus
    /// the TTL; its `seq`. Refused when `from` has sent too many lately.
    pub fn push(
        &self,
        session: &str,
        from: Xuid,
        to: Xuid,
        out: Outgoing,
        now: i64,
    ) -> Result<u64, ApiError> {
        let mut g = self.inner.lock().unwrap();
        g.prune(now);
        let window = g.sent.entry(from).or_insert((now, 0));
        if now - window.0 >= SEND_WINDOW_S {
            *window = (now, 0);
        }
        if window.1 >= SEND_MAX {
            return Err(ApiError::new(ErrorCode::RateLimited, "slow down"));
        }
        window.1 += 1;
        let key = (session.to_string(), to);
        if !g.inboxes.contains_key(&key) && g.inboxes.len() >= RECIPIENTS_MAX {
            // The inbox that runs out soonest goes.
            let soonest = g
                .inboxes
                .iter()
                .min_by_key(|(_, q)| q.back().map_or(0, |(_, exp)| *exp))
                .map(|(k, _)| k.clone());
            if let Some(k) = soonest {
                g.inboxes.remove(&k);
            }
        }
        g.next_seq += 1;
        let seq = g.next_seq;
        let q = g.inboxes.entry(key).or_default();
        q.push_back((
            Incoming {
                seq,
                from,
                link: out.link,
                signal: out.signal,
            },
            now + SIGNAL_TTL_S,
        ));
        while q.len() > INBOX_MAX {
            q.pop_front();
        }
        drop(g);
        // No stream listening is no error: the reader catches up on connect.
        let _ = self.notices.send(Arc::new(Notice {
            session: session.to_string(),
            to,
            seq,
        }));
        Ok(seq)
    }

    /// The signals held for `who` in `session` after `after`, oldest first.
    pub fn read(&self, session: &str, who: Xuid, after: u64, now: i64) -> Vec<Incoming> {
        let mut g = self.inner.lock().unwrap();
        g.prune(now);
        g.inboxes
            .get(&(session.to_string(), who))
            .map(|q| {
                q.iter()
                    .filter(|(i, _)| i.seq > after)
                    .map(|(i, _)| i.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Whether `who` holds a signal from `from` in `session`.
    pub fn holds_from(&self, session: &str, who: Xuid, from: Xuid, now: i64) -> bool {
        let mut g = self.inner.lock().unwrap();
        g.prune(now);
        g.inboxes
            .get(&(session.to_string(), who))
            .is_some_and(|q| q.iter().any(|(i, _)| i.from == from))
    }

    /// How many inboxes are held.
    pub fn inboxes(&self) -> usize {
        self.inner.lock().unwrap().inboxes.len()
    }
}

impl Live {
    /// Whether `xuid` may send `to` in `session`; the account the signal
    /// goes to. A guest's only recipient is the host (`to` None or the
    /// host); the host names its recipient.
    pub(crate) fn rtc_send_check(
        &self,
        session: &str,
        xuid: Xuid,
        to: Option<Xuid>,
        now: i64,
    ) -> Result<Xuid, ApiError> {
        let s = self.model.read();
        let Some(found) = s.sessions.get(session) else {
            return Err(ApiError::new(ErrorCode::NotFound, "no such session"));
        };
        if found.state != "open" {
            return Err(ApiError::new(
                ErrorCode::Forbidden,
                "the session is not open",
            ));
        }
        let host = found.host_xuid;
        let invited = |who: Xuid| {
            s.mailboxes.get(&who).is_some_and(|box_| {
                box_.values()
                    .any(|i| i.session_id == session && i.answer == Some(Answer::Accept))
            })
        };
        if xuid == host {
            let Some(to) = to else {
                return Err(invalid("the host names the account it signals"));
            };
            if to == host {
                return Err(invalid("a signal to yourself"));
            }
            if found.players.contains_key(&to)
                || invited(to)
                || self.rtc.holds_from(session, host, to, now)
            {
                return Ok(to);
            }
            return Err(ApiError::new(
                ErrorCode::Forbidden,
                "that account has not signalled this session's host",
            ));
        }
        if to.is_some_and(|t| t != host) {
            return Err(ApiError::new(
                ErrorCode::Forbidden,
                "a guest signals only the host",
            ));
        }
        if found.advertisement.visibility.is_public()
            || invited(xuid)
            || found.players.contains_key(&xuid)
        {
            Ok(host)
        } else {
            Err(ApiError::new(
                ErrorCode::Forbidden,
                "not a member of this session",
            ))
        }
    }

    /// Whether `xuid` may read its inbox in `session`: whoever may send.
    pub(crate) fn rtc_read_check(&self, session: &str, xuid: Xuid) -> Result<(), ApiError> {
        let s = self.model.read();
        let Some(found) = s.sessions.get(session) else {
            return Err(ApiError::new(ErrorCode::NotFound, "no such session"));
        };
        if found.state != "open" {
            return Err(ApiError::new(
                ErrorCode::Forbidden,
                "the session is not open",
            ));
        }
        let invited = s.mailboxes.get(&xuid).is_some_and(|box_| {
            box_.values()
                .any(|i| i.session_id == session && i.answer == Some(Answer::Accept))
        });
        if found.host_xuid == xuid
            || found.advertisement.visibility.is_public()
            || invited
            || found.players.contains_key(&xuid)
        {
            Ok(())
        } else {
            Err(ApiError::new(
                ErrorCode::Forbidden,
                "not a member of this session",
            ))
        }
    }

    fn rtc_account(&self, headers: &HeaderMap) -> Result<Xuid, ApiError> {
        match self.authenticate(crate::http::bearer(headers), lxm::SESSIONS_RTC)? {
            Author::Account { xuid, .. } => Ok(xuid),
            _ => Err(ApiError::new(
                ErrorCode::Forbidden,
                "signalling is for accounts",
            )),
        }
    }
}

/// `POST /v1/sessions/{id}/rtc`.
pub(crate) async fn send(
    State(live): State<Arc<Live>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, ApiError> {
    let me = live.rtc_account(&headers)?;
    let bytes = crate::http::body_bytes(body)?;
    let out: Outgoing =
        serde_json::from_slice(&bytes).map_err(|e| invalid(format!("body: {e}")))?;
    if !valid_link(&out.link) {
        return Err(invalid("link is 1 to 64 of A-Z a-z 0-9 - _"));
    }
    if out.signal.text_len() > MAX_SIGNAL_TEXT {
        return Err(invalid("the signal is too long"));
    }
    if !out.signal.valid() {
        return Err(invalid("a refusal's code is 1 to 32 of a-z _"));
    }
    if out.to == Some(me) {
        return Err(invalid("a signal to yourself"));
    }
    let now = now();
    let to = live.rtc_send_check(&id, me, out.to, now)?;
    let seq = live.rtc.push(&id, me, to, out, now)?;
    Ok(crate::http::json(StatusCode::OK, &Sent { seq }))
}

/// `GET /v1/sessions/{id}/rtc?after=<seq>`.
pub(crate) async fn inbox(
    State(live): State<Arc<Live>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    RawQuery(query): RawQuery,
) -> Result<Response, ApiError> {
    let me = live.rtc_account(&headers)?;
    let after = match query
        .as_deref()
        .unwrap_or("")
        .split('&')
        .find_map(|p| p.strip_prefix("after="))
    {
        None | Some("") => 0,
        Some(v) => v.parse().map_err(|_| invalid("after is a number"))?,
    };
    live.rtc_read_check(&id, me)?;
    let signals = live.rtc.read(&id, me, after, now());
    Ok(crate::http::json(StatusCode::OK, &Inbox { signals }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use live_proto::rtc::Signal;

    fn out(link: &str) -> Outgoing {
        Outgoing {
            to: None,
            link: link.into(),
            signal: Signal::Bye,
        }
    }

    #[test]
    fn signals_run_out_and_are_read_in_order() {
        let s = Signals::default();
        let (a, b) = (Xuid(1), Xuid(2));
        let one = s.push("s", a, b, out("l"), 100).unwrap();
        let two = s.push("s", a, b, out("l"), 110).unwrap();
        assert!(two > one);
        let all = s.read("s", b, 0, 120);
        assert_eq!(all.iter().map(|i| i.seq).collect::<Vec<_>>(), [one, two]);
        assert_eq!(s.read("s", b, one, 120).len(), 1);
        assert!(s.read("other", b, 0, 120).is_empty());
        assert!(s.holds_from("s", b, a, 120));
        // The first has run out at 100 + TTL; the second has not.
        let later = s.read("s", b, 0, 100 + SIGNAL_TTL_S);
        assert_eq!(later.len(), 1);
        assert_eq!(later[0].seq, two);
        assert!(s.read("s", b, 0, 110 + SIGNAL_TTL_S).is_empty());
        assert_eq!(s.inboxes(), 0);
        assert!(!s.holds_from("s", b, a, 110 + SIGNAL_TTL_S));
    }

    #[test]
    fn a_held_signal_is_a_notice_for_its_recipient() {
        let s = Signals::default();
        let mut notices = s.notices();
        let seq = s.push("s", Xuid(1), Xuid(2), out("l"), 0).unwrap();
        let n = notices.try_recv().unwrap();
        assert_eq!(*n, Notice { session: "s".into(), to: Xuid(2), seq });
        assert!(notices.try_recv().is_err());
        // A refused signal is no notice.
        for i in 1..SEND_MAX {
            s.push("s", Xuid(1), Xuid(2 + u64::from(i)), out("l"), 0).unwrap();
        }
        while notices.try_recv().is_ok() {}
        s.push("s", Xuid(1), Xuid(2), out("l"), 0).unwrap_err();
        assert!(notices.try_recv().is_err());
    }

    #[test]
    fn an_inbox_keeps_the_newest() {
        let s = Signals::default();
        let b = Xuid(2);
        for i in 0..INBOX_MAX + 5 {
            // Spread across senders so the send cap is not what limits.
            s.push("s", Xuid(100 + i as u64), b, out("l"), 0).unwrap();
        }
        let all = s.read("s", b, 0, 1);
        assert_eq!(all.len(), INBOX_MAX);
        assert_eq!(all[0].from, Xuid(105));
    }

    #[test]
    fn a_sender_is_capped_per_window() {
        let s = Signals::default();
        for i in 0..SEND_MAX {
            s.push("s", Xuid(1), Xuid(2 + u64::from(i)), out("l"), 0)
                .unwrap();
        }
        let e = s
            .push("s", Xuid(1), Xuid(2), out("l"), SEND_WINDOW_S - 1)
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::RateLimited);
        s.push("s", Xuid(1), Xuid(2), out("l"), SEND_WINDOW_S)
            .unwrap();
    }

    #[test]
    fn the_server_holds_a_bounded_number_of_inboxes() {
        let s = Signals::default();
        for i in 0..RECIPIENTS_MAX as u64 + 10 {
            s.push("s", Xuid(1_000_000 + i), Xuid(i), out("l"), i as i64 % 30)
                .unwrap();
        }
        assert_eq!(s.inboxes(), RECIPIENTS_MAX);
    }
}
