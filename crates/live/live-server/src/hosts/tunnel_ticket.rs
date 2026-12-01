//! Who may open a dedicated host's tunnel (`GET /v1/hosts/{lease}/tunnel`),
//! and the tunnel ticket a browser opens it with
//! (docs/live/live-server/dedicated-host/dedicated-host-ops.md, "Tunnel tickets").
//!
//! A native client upgrades with a `sessions.relay` bearer. A browser's
//! WebSocket cannot send `Authorization`, so it spends that bearer at
//! `POST /v1/hosts/{lease}/tunnel/ticket` and upgrades with the ticket as
//! `?ticket=`. A tunnel ticket is a type of its own
//! ([`TYP_TUNNEL_TICKET`]): a co-op relay ticket never opens a tunnel, nor a
//! tunnel ticket a relay. It names one lease and one account, lasts
//! [`TUNNEL_TICKET_S`] and admits one upgrade.

use live_proto::hosts::{HostState, Transport};
use live_proto::{Author, Xuid, lxm};

use super::{ApiResult, HostView};
use crate::app::{Live, conflict, forbidden, now, unauthorized};
use crate::relay::{TicketReply, query_ticket};

/// The type of a tunnel ticket's JWS.
pub const TYP_TUNNEL_TICKET: &str = "h2live-tunnel-ticket";
/// How long a tunnel ticket lasts: long enough for the browser to open the
/// WebSocket it bought it for, and no longer.
pub const TUNNEL_TICKET_S: i64 = 15;

/// What the server signs when an account may open a lease's tunnel.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TunnelTicket {
    pub lease: String,
    pub xuid: Xuid,
    /// When this ticket runs out (unix seconds).
    pub exp: i64,
}

impl Live {
    /// The account behind a `sessions.relay` bearer (its `jti` is spent).
    fn tunnel_account(&self, bearer: Option<&str>) -> ApiResult<Xuid> {
        match self.authenticate(bearer, lxm::SESSIONS_RELAY)? {
            Author::Account { xuid, .. } => Ok(xuid),
            Author::Server(_) => Err(forbidden("the host tunnel is for accounts")),
        }
    }

    /// The lease, when `xuid` has a seat on it and its tunnel is open.
    /// The provider's own checks (which home routes it) stay with the
    /// upgrade.
    pub fn tunnel_seat(&self, lease: &str, xuid: Xuid) -> ApiResult<HostView> {
        let row = self.require_host(lease)?;
        if !row.lease.roster.contains(&xuid) {
            return Err(forbidden("the account has no seat on this host"));
        }
        if row.lease.transport != Transport::Tunnel
            || !matches!(row.state, HostState::Joinable | HostState::Playing)
        {
            return Err(conflict("the host tunnel is not available"));
        }
        Ok(row)
    }

    /// `POST /v1/hosts/{lease}/tunnel/ticket`: a ticket for the account
    /// behind a `sessions.relay` bearer, when it has a seat on `lease`.
    pub fn tunnel_ticket(&self, bearer: Option<&str>, lease: &str) -> ApiResult<TicketReply> {
        let xuid = self.tunnel_account(bearer)?;
        self.tunnel_seat(lease, xuid)?;
        let ticket = TunnelTicket {
            lease: lease.to_owned(),
            xuid,
            exp: now() + TUNNEL_TICKET_S,
        };
        Ok(TicketReply {
            ticket: self.identity.key.sign_json(TYP_TUNNEL_TICKET, &ticket),
            exp: ticket.exp,
        })
    }

    /// The account a tunnel upgrade is for: its bearer's, or, with no
    /// bearer, its `?ticket=`'s. Seat and state are the caller's
    /// ([`Self::tunnel_seat`]).
    pub fn tunnel_admission(
        &self,
        bearer: Option<&str>,
        query: Option<&str>,
        lease: &str,
    ) -> ApiResult<Xuid> {
        match (bearer, query_ticket(query)) {
            (None, Some(ticket)) => self.tunnel_ticket_admission(ticket, lease, now()),
            (bearer, _) => self.tunnel_account(bearer),
        }
    }

    /// Opens a ticket: this server's, a tunnel ticket, for `lease`, not run
    /// out at `now`, and not used before.
    fn tunnel_ticket_admission(&self, compact: &str, lease: &str, now: i64) -> ApiResult<Xuid> {
        let bad = |m: &str| unauthorized(format!("tunnel ticket: {m}"));
        let jws = live_proto::sign::Jws::parse(compact).map_err(|e| bad(&e.to_string()))?;
        jws.verify(self.identity.key.public())
            .map_err(|e| bad(&e.to_string()))?;
        let payload = jws
            .json_payload(TYP_TUNNEL_TICKET)
            .map_err(|e| bad(&e.to_string()))?;
        let ticket: TunnelTicket =
            serde_json::from_value(payload).map_err(|e| bad(&e.to_string()))?;
        if ticket.lease != lease {
            return Err(forbidden("tunnel ticket: for another host"));
        }
        if ticket.exp < now {
            return Err(bad("run out"));
        }
        // A ticket in a URL may be seen: it admits once.
        let signature = compact.rsplit('.').next().unwrap_or(compact);
        if !self.spend_once(format!("tunnel-ticket {signature}"), ticket.exp + 60, now) {
            return Err(bad("already used"));
        }
        Ok(ticket.xuid)
    }
}
