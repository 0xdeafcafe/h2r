//! Block-out edits into the paired game (docs/apps/studio/blockout.md,
//! "Into the running game"): once a frame, the edit the mode noted
//! (`app::blockout_live::Live::pending`) goes to the game as the calls
//! `app::blockout_live::run` plans, over a socket of its own so each
//! answer can steer the next. A game that cannot take it, or an edit the
//! live path does not cover, leaves a named row in Problems and the map
//! as it was: the rebuild and the reload are the user's.

use agent_proto::{CallError, Client, code};
use serde_json::Value;

use super::{Play, stage};
use crate::App;
use crate::app::blockout_live::{self, Done, GameError, GameLink, StructureEncoder};

/// The game's socket as [`GameLink`] takes it.
pub(super) struct Socket(pub(super) Client);

impl GameLink for Socket {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, GameError> {
        self.0.call(method, params).map_err(|e| match e {
            CallError::Rpc(e) => GameError { mismatch: e.code == code::MISMATCH, message: e.message },
            e => GameError { mismatch: false, message: e.to_string() },
        })
    }
}

impl Play {
    /// Sends the edit the block-out mode noted, if there is one.
    pub(super) fn drive_blockout(&mut self, app: &mut App) {
        if app.blockout.live.pending.is_none() && !app.blockout.live.bake_pending {
            return;
        }
        // The ground is being taken out of the game's collision: the edit
        // goes after it, or the two would write over each other.
        if self.terrain.telling() {
            return;
        }
        if !self.is_paired() {
            // No game holds the document: the instances measure the edits
            // against the structure built, whoever is paired next.
            app.blockout.live.bake_pending = false;
            return;
        }
        let done = match (self.edits_blocked(app), self.endpoint()) {
            (Some(why), _) => Done::Reload(why),
            (None, None) => Done::Reload("the game link has no socket to send on".to_owned()),
            (None, Some(endpoint)) => match stage::connect(endpoint) {
                Ok(client) => {
                    let mut game = Socket(client);
                    let live = &mut app.blockout.live;
                    if live.bake_pending {
                        // The structure was built again: the instances went with the map.
                        let _ = blockout_live::run_bake(&mut game, live);
                    }
                    blockout_live::run(&mut game, &StructureEncoder, live)
                }
                Err(why) => Done::Reload(why),
            },
        };
        app.blockout.live.finish(done);
        app.refresh_problems(Some("build"));
    }
}
