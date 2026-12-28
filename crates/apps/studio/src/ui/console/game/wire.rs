//! The Game view's line to the game Studio is paired with: its agent API,
//! over its socket.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use agent_proto::{CallError, Client, Endpoint};
use serde_json::Value;

use super::There;
use crate::app::App;

pub(super) const NONE: &str = "No game is running. Start a game or connect to one to use Game commands.";

/// The made-up game of the interface's own tests is shown.
pub(super) fn stand_in(app: &App) -> bool {
    app.dialogs.game_stand_in
}

pub(super) fn there(app: &App) -> Option<There> {
    let (endpoint, paused) = crate::api::preview::paired(app).ok()?;
    let state = app.pairing.published.as_ref()?;
    let level = state["map"].as_str().unwrap_or("Local game").to_owned();
    let session = format!("{}:{}:{level}", endpoint, state["session"]["instance"]);
    Some(There { session, level, local: matches!(&endpoint, Endpoint::Unix(_)), paused })
}

/// An answer on its way.
pub(super) struct Reply(Receiver<Result<Value, String>>);

impl Reply {
    pub(super) fn take(&self, _: &mut App) -> Option<Result<Value, String>> {
        match self.0.try_recv() {
            Ok(value) => Some(value),
            Err(TryRecvError::Disconnected) => Some(Err("The connection closed".into())),
            Err(TryRecvError::Empty) => None,
        }
    }
}

pub(super) fn ask(app: &mut App, method: &'static str, params: Value) -> Option<Reply> {
    let (endpoint, _) = crate::api::preview::paired(app).ok()?;
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let call = || {
            let timeout = Some(Duration::from_secs(5));
            let mut client = Client::connect_with_timeout(&endpoint, timeout).map_err(|e| e.to_string())?;
            client.set_timeout(timeout).map_err(|e| e.to_string())?;
            client.call(method, params).map_err(|e| match e {
                CallError::Rpc(e) => e.message,
                other => other.to_string(),
            })
        };
        let _ = send.send(call());
        crate::api::server::wake();
    });
    Some(Reply(receive))
}
