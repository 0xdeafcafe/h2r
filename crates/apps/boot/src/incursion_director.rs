//! The game's own Incursion Director (docs/apps/studio/incursion-neural.md,
//! "Choose how to start"): `incursion_live`'s direct-play run, reaching this
//! game through its agent in-process. Requests go on the agent's own queue
//! and are answered at the game's tick boundaries, as a socket client's are
//! (`agent::Agent::submit`); no socket and no second process.

use std::io;
use std::sync::mpsc::{Receiver, sync_channel};
use std::sync::{Arc, Mutex};

use incursion_live::director::live::ActionSink;
use incursion_live::director::obs::{Game, LineRpc, Rpc};

pub use incursion_live::companion::{Launch, Shutdown};

/// Lines a connection may have waiting before the agent drops it (the
/// socket server's own bound).
const QUEUE: usize = 4096;

static AGENT: Mutex<Option<agent::Agent>> = Mutex::new(None);

/// Clears the agent when the run that set it ends.
pub(crate) struct Serving(bool);

/// The running game's agent, for [`game`], while the returned guard lives.
pub(crate) fn serve(agent: Option<agent::Agent>) -> Serving {
    let set = agent.is_some();
    if set {
        *AGENT.lock().unwrap_or_else(|e| e.into_inner()) = agent;
    }
    Serving(set)
}

impl Drop for Serving {
    fn drop(&mut self) {
        if self.0 {
            AGENT.lock().unwrap_or_else(|e| e.into_inner()).take();
        }
    }
}

/// This game, reached through its agent. Before the game has started (or
/// with the agent off) a connection is refused with `NotFound`, which the
/// Director's startup waits out.
pub fn game() -> Game {
    Game::Local(Arc::new(|| {
        let agent = AGENT
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "the game's agent is not running"))?;
        let (tx, rx) = sync_channel(QUEUE);
        let conn = agent.connect(tx);
        let close = agent.clone();
        let rpc = LineRpc::new(
            move |line: &str| agent.submit(conn, line),
            rx,
            move || close.disconnect(conn),
        );
        Ok(Box::new(rpc) as Box<dyn Rpc>)
    }))
}

/// Runs one direct-play Director on this game until it completes, or until
/// `stop` says the game returned or the player left the round.
pub fn run(launch: Launch, stop: Receiver<Shutdown>, on_action: ActionSink) -> anyhow::Result<()> {
    incursion_live::companion::run(game(), launch, stop, on_action)
}
