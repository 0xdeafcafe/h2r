//! Signalling over Live: `POST` and `GET /v1/sessions/{id}/rtc`, each with
//! a fresh `sessions.rtc` token (a token is good once), and the notice
//! socket's address and auth message (`/v1/stream?only=rtc`, notices.rs);
//! and the gamertag of an account that signalled.

use std::{sync::Arc, time::Duration};

use live_proto::{
    Author, Xuid, lxm,
    rtc::{Incoming, Outgoing},
    sign::{KeyPair, issue_token},
    team::Identity,
};

/// How long one signalling request may take.
const TIMEOUT: Duration = Duration::from_secs(5);

/// The signed-in account that signals: the API base, the server's id (the
/// tokens' audience), the account and its key.
#[derive(Clone)]
pub struct Signer {
    api: String,
    server: String,
    xuid: Xuid,
    key: Arc<KeyPair>,
}

impl std::fmt::Debug for Signer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Signer")
            .field("api", &self.api)
            .field("xuid", &self.xuid)
            .finish_non_exhaustive()
    }
}

impl Signer {
    /// `api` is the discovery's API base (`https://live.example/v1`).
    pub fn new(api: &str, server: &str, xuid: Xuid, key: Arc<KeyPair>) -> Self {
        Self {
            api: api.trim_end_matches('/').to_owned(),
            server: server.to_owned(),
            xuid,
            key,
        }
    }

    pub fn xuid(&self) -> Xuid {
        self.xuid
    }

    fn token(&self, method: &str) -> String {
        let author = Author::Account {
            xuid: self.xuid,
            server: self.server.clone(),
        }
        .to_string();
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        issue_token(&self.key, &author, &self.server, method, now)
    }

    fn bearer(&self) -> String {
        format!("Bearer {}", self.token(lxm::SESSIONS_RTC))
    }

    /// The notice socket's auth message: a fresh `read` token.
    pub(crate) fn stream_auth(&self) -> String {
        serde_json::json!({"kind": "auth", "token": self.token(lxm::READ)}).to_string()
    }

    /// The notice socket: `/v1/stream?only=rtc` on the API's host, `ws`
    /// for `http` and `wss` for `https`.
    pub(crate) fn stream_url(&self) -> String {
        let base = if let Some(rest) = self.api.strip_prefix("https://") {
            format!("wss://{rest}")
        } else if let Some(rest) = self.api.strip_prefix("http://") {
            format!("ws://{rest}")
        } else {
            self.api.clone()
        };
        format!("{base}/stream?only=rtc")
    }

    fn url(&self, session: &str) -> String {
        format!("{}/sessions/{session}/rtc", self.api)
    }

    fn agent() -> live_net::http::Agent {
        live_net::http::AgentBuilder::new().timeout(TIMEOUT).build()
    }

    /// Sends one signal.
    pub(crate) fn send(&self, session: &str, out: &Outgoing) -> Result<(), String> {
        let body = serde_json::to_string(out).map_err(|e| e.to_string())?;
        Self::agent()
            .post(&self.url(session))
            .set("authorization", &self.bearer())
            .set("content-type", "application/json")
            .send_string(&body)
            .map(drop)
            .map_err(|e| e.to_string())
    }

    /// The gamertag of `xuid`, a player who signalled this account.
    pub(crate) fn gamertag(&self, xuid: Xuid) -> Result<String, String> {
        Self::agent()
            .get(&format!("{}/accounts/by-xuid/{xuid}", self.api))
            .set("authorization", &format!("Bearer {}", self.token(lxm::READ)))
            .call()
            .map_err(|e| e.to_string())?
            .into_json::<Identity>()
            .map(|who| who.gamertag)
            .map_err(|e| e.to_string())
    }

    /// The signals to this account in `session` after `after`.
    pub(crate) fn read(&self, session: &str, after: u64) -> Result<Read, String> {
        let inbox: Rows = Self::agent()
            .get(&format!("{}?after={after}", self.url(session)))
            .set("authorization", &self.bearer())
            .call()
            .map_err(|e| e.to_string())?
            .into_json()
            .map_err(|e| e.to_string())?;
        Ok(Read::of(inbox.signals))
    }
}

/// The inbox (`live_proto::rtc::Inbox`) with its signals not read yet.
#[derive(serde::Deserialize)]
struct Rows {
    signals: Vec<serde_json::Value>,
}

/// An inbox read signal by signal.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Read {
    pub signals: Vec<Incoming>,
    /// The last signal's `seq`, one that was skipped included: the next
    /// read starts after it.
    pub last: u64,
}

impl Read {
    /// A signal this build does not know, or cannot read, is skipped with a
    /// line in the log: another player's console sent it, and it must not
    /// keep the others' offers and answers from being read.
    fn of(rows: Vec<serde_json::Value>) -> Read {
        let mut read = Read::default();
        for row in rows {
            read.last = read.last.max(row["seq"].as_u64().unwrap_or(0));
            let kind = row["signal"]["kind"].to_string();
            match serde_json::from_value(row) {
                Ok(incoming) => read.signals.push(incoming),
                Err(e) => eprintln!("live: rtc: a signal of kind {kind} was skipped: {e}"),
            }
        }
        read
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use live_proto::rtc::Signal;
    use serde_json::json;

    #[test]
    fn a_signal_this_build_does_not_know_is_skipped_and_not_read_again() {
        let row = |seq: u64, signal: serde_json::Value| {
            json!({"seq": seq, "from": Xuid(0x9000_0000_0000_0001), "link": "abc", "signal": signal})
        };
        let read = Read::of(vec![
            row(4, json!({"kind": "offer", "sdp": "v=0"})),
            row(5, json!({"kind": "wave", "at": "everyone"})),
            json!("not a signal"),
            row(6, json!({"kind": "bye"})),
            row(7, json!({"kind": "refused", "map_id": "short", "code": "x"})),
        ]);
        let got: Vec<_> = read.signals.iter().map(|i| (i.seq, i.signal.clone())).collect();
        assert_eq!(got, [(4, Signal::Offer { sdp: "v=0".into() }), (6, Signal::Bye)]);
        assert_eq!(read.last, 7);
        assert_eq!(Read::of(Vec::new()), Read::default());
    }
}
