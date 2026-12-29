//! The game's state as the status bar says it
//! (docs/apps/studio/design/shell.md, "Status bar"): a few words a person
//! would use. The reason is the cell's tooltip, and `game.status` keeps the
//! link's own words.

use super::mode_switch::Rest;
use super::{LinkState, LinkTone, LinkView};
use agent_proto::Phase;

pub(super) const STARTING: &str = "Starting the game";
const CONNECTING: &str = "Connecting to the game";
/// The link's words with no game and none on its way.
pub(super) const NO_GAME: &str = "No live view";

/// Why the game takes no edits yet, when it is only that the link is not
/// done asking: it passes by itself, and is no fault to tell.
pub(super) fn passes(why: &str) -> bool {
    ["waiting for ", "checking the game journal", "finishing the pairing", "the game is loading "].iter().any(|w| why.starts_with(w))
}

impl LinkView {
    /// Held editor copies have no active round to resume.
    pub(crate) fn session_paused(&self, rest: Rest) -> bool {
        match rest {
            Rest::SessionPaused => true,
            Rest::Unmounted => false,
            Rest::Playing | Rest::Gone => self.paused,
        }
    }

    /// The state in short. `rest` is what the own game's simulation does,
    /// `name` a map's name.
    pub(crate) fn in_short(&self, rest: Rest, name: impl Fn(&str) -> String) -> String {
        let coming = if self.own.is_some() { STARTING } else { CONNECTING };
        let paused = self.session_paused(rest);
        let running = |phase: Phase| match phase {
            _ if paused => "Game paused",
            Phase::Loading => "Loading the level",
            _ => "Game running",
        };
        match &self.state {
            LinkState::NoGame if self.tone == LinkTone::Error => "The game did not start".into(),
            LinkState::NoGame if self.text.starts_with(NO_GAME) => "Game not running".into(),
            LinkState::NoGame => STARTING.into(),
            LinkState::Found { map: Some(map), .. } => format!("A game is running {}", name(map)),
            LinkState::Found { map: None, .. } => "A game is running".into(),
            LinkState::Connecting => coming.into(),
            LinkState::Reconnecting { .. } => "Looking for the game".into(),
            LinkState::Waiting { .. } => "The game is busy".into(),
            LinkState::Viewing { phase: None, .. } => coming.into(),
            LinkState::Viewing { phase: Some(phase), .. } | LinkState::Editing { phase, .. } => running(*phase).into(),
            LinkState::Blocked { why } if passes(why) => coming.into(),
            LinkState::Blocked { .. } => "The game takes no edits".into(),
            LinkState::OtherMap { game, .. } => format!("The game is on {}", name(game)),
            LinkState::Lost { .. } => "The game stopped answering".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::play::{MapMatch, OwnGame, Play};

    fn said(state: LinkState, own: bool, rest: Rest) -> String {
        let own = own.then(|| OwnGame { level: "example".into(), socket: String::new(), editor: true, forge: false, running: true });
        let link = LinkView { state, own, ..Play::new().link_view(&App::new()) };
        link.in_short(rest, |map| map.to_uppercase())
    }

    #[test]
    fn a_game_that_is_well_only_runs() {
        let editing = LinkState::Editing { map: "example".into(), phase: Phase::Gameplay, tick: 9 };
        assert_eq!(said(editing.clone(), true, Rest::Playing), "Game running");
        assert_eq!(said(editing.clone(), true, Rest::Unmounted), "Game running", "it holds still while you edit");
        assert_eq!(said(editing, true, Rest::SessionPaused), "Game paused");
        assert_eq!(said(LinkState::NoGame, false, Rest::Gone), "Game not running");
        assert_eq!(said(LinkState::Found { map: Some("example".into()), matches: MapMatch::Same }, false, Rest::Gone), "A game is running EXAMPLE");
    }

    /// The link's own questions are no news: only what stays wrong is told.
    #[test]
    fn a_link_that_is_not_done_asking_is_the_game_starting() {
        for why in ["waiting for the game's method list", "waiting for the session", "checking the game journal", "the game is loading example (62%)"] {
            assert_eq!(said(LinkState::Blocked { why: why.into() }, true, Rest::Playing), STARTING, "{why}");
        }
        assert_eq!(said(LinkState::Blocked { why: "waiting for the session".into() }, false, Rest::Gone), CONNECTING);
        for why in ["co-op guest", "the game runs this level with other changes than the ones open here: press Play to start it from ick", "no level is open"] {
            assert_eq!(said(LinkState::Blocked { why: why.into() }, true, Rest::Playing), "The game takes no edits", "{why}");
        }
    }
}
