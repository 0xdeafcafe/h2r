//! The paired host's live phantom seats. Launch settings live separately.

use std::time::{Duration, Instant};

use agent_proto::bot_seats::{self, SeatsResult};
use agent_proto::sim::method::BOT_STATS;
use agent_proto::{Phase, RpcError};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Play, link::Purpose};

const REFRESH_EVERY: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Refresh,
    Add,
    Remove(u32),
}

impl Action {
    fn method(self) -> &'static str {
        match self {
            Self::Refresh => BOT_STATS,
            Self::Add => bot_seats::ADD,
            Self::Remove(_) => bot_seats::REMOVE,
        }
    }

    pub(crate) fn failure(self) -> &'static str {
        match self {
            Self::Refresh => "Could not read the bots",
            Self::Add => "Could not add a bot",
            Self::Remove(_) => "Could not remove the bot",
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct Bot {
    pub handle: u32,
    pub name: String,
    pub skill: String,
    pub player: Option<String>,
}

#[derive(Deserialize)]
struct Stats {
    bots: Vec<Bot>,
}

#[derive(Default)]
pub(crate) struct Roster {
    pub bots: Option<Vec<Bot>>,
    pub read_error: Option<String>,
    pub change_error: Option<(Action, String)>,
    next_read: Option<Instant>,
    ticket: u64,
    pending: Option<(u64, Action)>,
}

impl Roster {
    pub(super) fn clear(&mut self) {
        // A reply from before a map transition can still arrive on this link.
        *self = Self { ticket: self.ticket, ..Self::default() };
    }

    /// The Players row: everybody, and how many of them are bots. The last
    /// list of bots stands through a read that failed, so the row does not
    /// change its words and back.
    pub(crate) fn counted(&self, total: usize) -> String {
        let bots = self.bots.iter().flatten().filter(|bot| bot.player.is_some()).count();
        match bots {
            1 if total >= 1 => format!("{total} including 1 bot"),
            n if n > 1 && n <= total => format!("{total} including {n} bots"),
            _ => total.to_string(),
        }
    }

    pub(crate) fn pending(&self) -> Option<Action> {
        self.pending.map(|(_, action)| action)
    }

    pub(crate) fn refresh_due(&self, now: Instant) -> bool {
        self.pending.is_none() && self.next_read.is_none_or(|next| now >= next)
    }

    pub(crate) fn remove_selector(&self, handle: u32) -> Option<String> {
        let bots = self.bots.as_deref()?;
        let bot = bots.iter().find(|bot| bot.handle == handle)?;
        let id = handle.to_string();
        // The host accepts a handle or a gamertag in the same string field.
        // Use the gamertag if another bot's name could match this handle.
        if bots.iter().any(|other| other.handle != handle && other.name == id) {
            bots.iter()
                .all(|other| other.handle == handle
                    || (!other.name.eq_ignore_ascii_case(&bot.name)
                        && other.handle.to_string() != bot.name))
                .then(|| bot.name.clone())
        } else {
            Some(id)
        }
    }

    pub(crate) fn request(&mut self, action: Action, now: Instant) -> Option<(u64, &'static str, Value)> {
        if self.pending.is_some() {
            return None;
        }
        let params = match action {
            Action::Refresh => Value::Null,
            Action::Add => json!({"count": 1}),
            Action::Remove(handle) => json!({"bots": [self.remove_selector(handle)?]}),
        };
        if action == Action::Refresh {
            self.next_read = Some(now + REFRESH_EVERY);
        } else {
            self.change_error = None;
        }
        self.ticket += 1;
        self.pending = Some((self.ticket, action));
        Some((self.ticket, action.method(), params))
    }

    /// Whether the caller should follow a change with a fresh host read.
    pub(crate) fn answer(&mut self, ticket: u64, result: Result<Value, RpcError>) -> bool {
        let Some((id, action)) = self.pending else { return false };
        if id != ticket {
            return false;
        }
        self.pending = None;
        let result = result.map_err(|error| error.message);
        if action == Action::Refresh {
            match result.and_then(parse::<Stats>) {
                Ok(stats) => {
                    self.bots = Some(stats.bots);
                    self.read_error = None;
                }
                Err(why) => self.read_error = Some(why),
            }
            return false;
        }
        let checked = result.and_then(parse::<SeatsResult>).and_then(|reply| match action {
            Action::Add if !reply.changed.is_empty() => Ok(()),
            Action::Remove(handle) if reply.changed.iter().any(|bot| bot.handle == handle) => Ok(()),
            _ => Err("The host did not confirm the requested change.".into()),
        });
        if let Err(why) = checked {
            self.change_error = Some((action, why));
        }
        // Even a refused or interrupted change can leave different seats.
        // Read all phantoms again, including bots seated outside the drawer.
        self.next_read = None;
        true
    }
}

fn parse<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|why| why.to_string())
}

impl Play {
    pub(crate) fn roster_read_off(&self) -> Option<&'static str> {
        if !self.is_paired() || self.link.is_none() {
            return Some("Connect to a running game to see its bots.");
        }
        if self.status.as_ref().is_none_or(|status| status.at.phase == Phase::Loading)
            || self.game_load().is_some()
        {
            return Some("Wait for the game to finish loading.");
        }
        if self.methods.is_none() {
            return Some("Checking which controls the game offers.");
        }
        (!self.has_method(BOT_STATS)).then_some("This game cannot report its live bots.")
    }

    pub(crate) fn roster_off(&self, action: Action) -> Option<&'static str> {
        self.roster_read_off()
            .or_else(|| self.roster.pending().map(|_| "The host is answering a roster request."))
            .or_else(|| match action {
                Action::Add if !self.has_method(bot_seats::ADD) => {
                    Some("This game cannot add live bots.")
                }
                Action::Remove(_) if !self.has_method(bot_seats::REMOVE) => {
                    Some("This game cannot remove live bots.")
                }
                Action::Remove(_) if self.roster.read_error.is_some() => {
                    Some("Refresh the roster before removing a bot.")
                }
                _ => None,
            })
    }

    pub(crate) fn request_roster(&mut self, action: Action, now: Instant) {
        if self.roster_off(action).is_none()
            && let Some((ticket, method, params)) = self.roster.request(action, now)
        {
            self.call(method, params, Purpose::Roster(ticket));
        }
    }

    pub(super) fn roster_answer(&mut self, ticket: u64, result: Result<Value, RpcError>) {
        if self.roster.answer(ticket, result) {
            self.request_roster(Action::Refresh, Instant::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bot(player: Option<&str>) -> Bot {
        Bot { handle: 1, name: "Lydia".into(), skill: "normal".into(), player: player.map(Into::into) }
    }

    #[test]
    fn the_players_row_counts_nobody_and_keeps_its_words_through_a_failed_read() {
        let mut roster = Roster::default();
        assert_eq!(roster.counted(0), "0");
        assert_eq!(roster.counted(1), "1");
        roster.bots = Some(vec![bot(Some("0xE0000001")), bot(None)]);
        assert_eq!(roster.counted(0), "0", "the bot is on its way in");
        assert_eq!(roster.counted(2), "2 including 1 bot");
        roster.read_error = Some("no answer".into());
        assert_eq!(roster.counted(2), "2 including 1 bot");
        roster.bots = Some(vec![bot(Some("0xE0000001")), bot(Some("0xE0000002"))]);
        assert_eq!(roster.counted(3), "3 including 2 bots");
    }
}
