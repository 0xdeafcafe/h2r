//! `game.wait_frame`: wait, with no polling by the caller, for the game
//! picture's first frame or a new one (docs/apps/studio/agent-api/agent-api-pairing.md,
//! the **Game picture** entry).
//!
//! It is held as `review.wait` is ([`super::review::Parked`]): a call from
//! the socket that no frame answers yet is parked and settled between
//! frames by [`super::Api::settle_waits`], in the window and each turn of
//! `h2-editor --serve`. While it is parked each settle marks the picture
//! shown and polls it ([`Picture::show`], [`Picture::poll`]), so the frame
//! is the one the game actually published, whether or not the panel is on
//! screen. [`super::Api::call`] never waits: it answers the picture as it
//! is now, after one poll.
//!
//! [`Picture::show`]: crate::play::picture::Picture::show
//! [`Picture::poll`]: crate::play::picture::Picture::poll

use std::time::{Duration, Instant};

use agent_proto::{Response, RpcError};
use serde_json::{Value, json};

use super::P;
use super::server::Incoming;
use crate::App;

/// The longest `game.wait_frame` parks for: a longer wait calls again.
pub const MAX_WAIT_MS: u64 = 120_000;

/// What a `game.wait_frame` waits for.
pub(super) struct Ask {
    /// A frame taken after this many (`frames` of an earlier answer);
    /// none for the first frame.
    after: u64,
    /// A frame drawn at this game tick or later.
    min_tick: Option<u64>,
    /// Require a frame that the World can show for the open scenario.
    level: bool,
    timeout: Duration,
}

/// A `game.wait_frame`'s params.
pub(super) fn ask(p: &P) -> Result<Ask, RpcError> {
    Ok(Ask {
        after: p.opt_u64("after_frames")?.unwrap_or(0),
        min_tick: p.opt_u64("min_tick")?,
        level: p.bool("level")?,
        timeout: Duration::from_millis(p.u64("timeout_ms")?.min(MAX_WAIT_MS)),
    })
}

impl Ask {
    /// Polls the picture once and answers what it holds, `waited` in.
    pub(super) fn answer(&self, app: &mut App, waited: Duration) -> Value {
        let now = Instant::now();
        let (frames, tick, state) = match app.pairing.picture.as_mut() {
            Some(picture) => {
                picture.show(now);
                picture.poll(now);
                let frames = if picture.frame().is_some() { picture.stats(now).frames } else { 0 };
                (frames, picture.frame().and_then(|f| f.tick), picture.state(now).name())
            }
            None => (0, None, "none"),
        };
        let frame = app.pairing.picture.as_ref().and_then(|p| p.frame());
        let ready = frames > self.after
            && matches!(state, "open" | "stalled")
            && self.min_tick.is_none_or(|min| tick.is_some_and(|t| t >= min))
            && (!self.level || (matches!(app.game_at(), crate::app::world::GameAt::Here)
                && app.pairing.link.as_ref().is_some_and(|link| link.paired)
                && frame.is_some_and(|f| app.pairing.cut.shows(f.present))));
        json!({
            "ready": ready,
            "frames": frames,
            "frame": frame.map(|f| f.number),
            "present": frame.map(|f| f.present),
            "tick": tick,
            "state": state,
            "elapsed_ms": waited.as_millis() as u64,
        })
    }
}

/// A `game.wait_frame` from the socket that no frame answered when it
/// came: kept until one does or its time is up.
pub(super) struct Parked {
    incoming: Incoming,
    ask: Ask,
    since: Instant,
}

impl Parked {
    /// Parks `incoming` (a `game.wait_frame` request with an id) when it
    /// has to wait; else gives it back with its answer: a frame already
    /// there, a `timeout_ms` of 0, or params that do not check.
    #[allow(clippy::result_large_err)]
    pub(super) fn take(app: &mut App, incoming: Incoming) -> Result<Parked, (Incoming, Result<Value, RpcError>)> {
        let params = match &incoming.request.params {
            Value::Null => json!({}),
            other => other.clone(),
        };
        let ask = match ask(&P(&params)) {
            Ok(ask) => ask,
            Err(e) => return Err((incoming, Err(e))),
        };
        let now = ask.answer(app, Duration::ZERO);
        if now["ready"] == true || ask.timeout.is_zero() {
            return Err((incoming, Ok(now)));
        }
        Ok(Parked {
            incoming,
            ask,
            since: Instant::now(),
        })
    }

    /// Answers the request when its frame is in or its time is up. False
    /// while it still waits.
    pub(super) fn settle(&self, app: &mut App) -> bool {
        let waited = self.since.elapsed();
        let answer = self.ask.answer(app, waited);
        if answer["ready"] != true && waited < self.ask.timeout {
            return false;
        }
        if let Some(id) = self.incoming.request.id.clone() {
            self.incoming.answer(Some(Response::ok(id, answer)));
        }
        true
    }
}
