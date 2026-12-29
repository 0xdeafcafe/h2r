//! What clanker training has of the game link (`app::training`): whether a
//! game is being played, which stops its rounds, and the saved clanker that
//! is seated in the game.

use agent_proto::RpcError;
use agent_proto::bot_seats::{self, AddParams, SeatsResult};
use serde_json::Value;

use super::link::Purpose;
use super::warm::PlayState;
use super::Play;
use crate::App;
use crate::app::training::Gate;

impl Play {
    /// Whether a game is being played on this machine. Studio's own game at
    /// rest is not: nobody is at it, and it gives way to the rounds.
    pub(super) fn training_gate(&self, app: &App) -> Gate {
        let state = app.pairing.play_state;
        if matches!(state, PlayState::Booting | PlayState::Playing) && !app.pairing.at_rest() {
            return Gate::Game("The level is being played");
        }
        if !self.finder.scanned {
            return Gate::Unknown;
        }
        let own = self.child_endpoint.as_ref();
        if self.finder.games.iter().any(|g| Some(&g.endpoint()) != own) {
            return Gate::Game("A game is running on this machine");
        }
        Gate::Free
    }

    pub(super) fn seat_clankers(&mut self, params: &AddParams) {
        let params = serde_json::to_value(params).unwrap_or(Value::Null);
        self.call(bot_seats::ADD, params, Purpose::Seat);
    }

    pub(super) fn seat_answer(&mut self, app: &mut App, result: Result<Value, RpcError>) {
        match result.map(serde_json::from_value::<SeatsResult>) {
            Ok(Ok(seats)) if !seats.changed.is_empty() => {
                let names: Vec<&str> = seats.changed.iter().map(|s| s.name.as_str()).collect();
                app.info(format!("In the game: {}", names.join(", ")));
            }
            Ok(_) => app.info("The game seated no one"),
            Err(why) => app.error(format!("The clanker was not seated: {why}")),
        }
    }
}
