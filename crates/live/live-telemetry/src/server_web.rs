//! The Live sink in the browser: not connected.
//!
//! The native sink (server.rs) creates games over HTTP and sends frames and
//! signed event batches over the `/v1/ingest` WebSocket, on TCP and rustls,
//! with its own reconnect clocks. The browser's transport is the page's
//! (`live_net::page`): a fetch for the HTTP calls and a WebSocket that
//! delivers whole messages between steps. Until the sink runs over that
//! seam, making one reports [`live_net::NOT_CONNECTED`]; the rest of
//! telemetry (the hooks, the session, the JSONL file sink) is the same as
//! natively (docs/runtime/web-runtime/wasm32-port.md, "Host services").

use std::path::PathBuf;

use live_proto::game::{self, Frame};

use crate::config::{HostToken, TelemetryAccount};
use crate::event::GameEvent;
use crate::sink::Sink;

fn not_connected() -> String {
    format!("telemetry server: {}", live_net::NOT_CONNECTED)
}

/// The Live sink: never made in the browser yet.
pub struct ServerSink {
    never: std::convert::Infallible,
}

impl ServerSink {
    pub fn new(_base_url: String, _account: TelemetryAccount) -> Result<Self, String> {
        Err(not_connected())
    }

    pub(crate) fn for_host(_base_url: String, _token: HostToken) -> Result<Self, String> {
        Err(not_connected())
    }

    pub(crate) fn with_sim(
        self, _sim: &game::SimGame, _deferred_lock: Option<PathBuf>, _combat: crate::hooks::CombatFeed,
    ) -> Self {
        match self.never {}
    }

    pub(crate) fn report_after_film(self, _id: &str, _report: serde_json::Value) -> Result<(), String> {
        match self.never {}
    }
}

impl Sink for ServerSink {
    fn event(&mut self, _event: GameEvent) -> Result<(), String> {
        match self.never {}
    }

    fn frame(&mut self, _frame: Frame) -> Result<(), String> {
        match self.never {}
    }
}
