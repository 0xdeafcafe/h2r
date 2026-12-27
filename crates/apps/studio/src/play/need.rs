//! What each part of Studio runs, in one list
//! (docs/apps/studio/level-view.md, "What needs the game").
//!
//! The renderer and the simulation are two programs, each used alone or
//! with the other ([`Runs`]). A level at rest is the renderer's alone. What
//! needs the simulation is a [`Need`]: it starts the game where none runs,
//! says why while it starts, and is done once the game shows the level
//! (`Play::play_when_ready`).

use std::time::Duration;

use serde_json::{Value, json};

use super::LinkView;
use super::pair::{GAME_NEVER, GameStart, Request};
use super::try_it::{Kind, Op};
use crate::App;

/// Which of the two run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runs {
    /// `level-view`: the level's picture, with no simulation.
    Picture,
    /// `h2 sim`: no window, no renderer and no sound output.
    Simulation,
    /// `h2`: the simulation, drawn.
    Both,
}

impl Runs {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Picture => "picture",
            Self::Simulation => "simulation",
            Self::Both => "both",
        }
    }
}

/// One thing Studio does with a level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// Looking at the level and editing it.
    Level,
    Play,
    Walk,
    Simulate,
    Drive,
    Fire,
    Damage,
    GetIn,
    Rules,
    Script,
    Values,
    /// The game at rest, before anything needs it (`play::room`).
    WarmUp,
    /// Matches played with no picture: the Simulation page and Playtest.
    Matches,
}

impl Need {
    pub const ALL: [Self; 13] = [
        Self::Level,
        Self::Play,
        Self::Walk,
        Self::Simulate,
        Self::Drive,
        Self::Fire,
        Self::Damage,
        Self::GetIn,
        Self::Rules,
        Self::Script,
        Self::Values,
        Self::WarmUp,
        Self::Matches,
    ];

    /// The id `game.need` takes.
    pub const fn id(self) -> &'static str {
        self.row().0
    }

    pub const fn runs(self) -> Runs {
        self.row().1
    }

    /// What is said while the game starts for it.
    pub const fn reason(self) -> &'static str {
        self.row().2
    }

    const fn row(self) -> (&'static str, Runs, &'static str) {
        match self {
            Self::Level => ("level", Runs::Picture, "Drawing the level"),
            Self::Play => ("play", Runs::Both, "Starting the game to play this level"),
            Self::Walk => ("walk", Runs::Both, "Starting the game to walk here"),
            Self::Simulate => ("simulate", Runs::Both, "Starting the game to run this level"),
            Self::Drive => ("drive", Runs::Both, "Starting the game to drive this"),
            Self::Fire => ("fire", Runs::Both, "Starting the game to fire this"),
            Self::Damage => ("damage", Runs::Both, "Starting the game to shoot at this"),
            Self::GetIn => ("get_in", Runs::Both, "Starting the game to get in"),
            Self::Rules => ("rules", Runs::Both, "Starting the game to run these rules"),
            Self::Script => ("script", Runs::Both, "Starting the game to ask its scripts"),
            Self::Values => ("values", Runs::Both, "Starting the game to read its live values"),
            Self::WarmUp => ("warm_up", Runs::Both, "Getting the game ready behind the picture"),
            Self::Matches => ("matches", Runs::Simulation, "Playing matches with no picture"),
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|n| n.id() == id)
    }

    /// A way of playing the level itself, which starts the game under
    /// `GameStart::Play` too.
    pub const fn is_play(self) -> bool {
        matches!(self, Self::Play | Self::Walk | Self::Simulate)
    }

    /// Needs the game at rest on the open level and can be asked for by
    /// name (`game.need`).
    pub const fn is_asked(self) -> bool {
        matches!(self.runs(), Runs::Both) && !matches!(self, Self::Rules)
    }

    /// What `request` needs of the game at rest, when it can wait for it.
    /// A script preview starts a game of its own.
    pub fn of(request: &Request) -> Option<Self> {
        Some(match request {
            Request::Play | Request::Mode { play: true, .. } => Self::Play,
            Request::WalkHere(_) => Self::Walk,
            Request::Simulate => Self::Simulate,
            Request::GetIn(_) => Self::GetIn,
            Request::Need(need) => *need,
            Request::Try(Op::Try { kind, .. }) => match kind {
                Kind::Drive => Self::Drive,
                Kind::Fire => Self::Fire,
                Kind::Damage => Self::Damage,
            },
            _ => return None,
        })
    }

    /// As `game.status` and `game.need` give it.
    pub fn json(self) -> Value {
        json!({"id": self.id(), "runs": self.runs().id(), "why": self.reason()})
    }
}

impl LinkView {
    /// `request` is kept until the game at rest shows the level, and starts
    /// it where none runs.
    pub fn waits(&self, request: &Request) -> bool {
        Need::of(request).is_some_and(|need| if need.is_play() { self.play_waits } else { self.need_waits })
    }
}

/// What the game is starting for, while something waits for it.
pub fn waiting(app: &App) -> Option<Need> {
    if let Some((_, request)) = &app.pairing.play_due {
        return Need::of(request);
    }
    let starts = app.pairing.play_state == super::warm::PlayState::Booting;
    let rules = matches!(app.rules.reload, crate::app::rules_edit::ReloadState::Sending(_));
    (starts && rules).then_some(Need::Rules)
}

/// Whether `need` can be asked for now though no game is ready: the game is
/// started for it, or is on its way.
pub fn can_wait(app: &App, need: Need) -> bool {
    app.pairing.link.as_deref().is_some_and(|link| link.waits(&Request::Need(need)))
}

/// Asks for the game at rest, for `need`.
pub fn ask(app: &mut App, need: Need) -> Result<(), String> {
    let up = app.pairing.published.as_ref().is_some_and(|p| p["state"] == "connected");
    if !up && !can_wait(app, need) {
        return Err(off(app).to_owned());
    }
    app.pairing.requests.push(Request::Need(need));
    Ok(())
}

/// Why nothing starts the game now.
pub fn off(app: &App) -> &'static str {
    match app.pairing.game_start() {
        GameStart::Never => GAME_NEVER,
        GameStart::Play => "Play the level first (F5)",
        _ if !app.session.is_open() => "Open a level first",
        _ => "Wait until the level's picture is there",
    }
}

/// The game Studio starts and ends on its own, as `Play` last saw it
/// (`play::upkeep`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Told {
    /// Why it does not warm up now; none while it does.
    pub warm_off: Option<&'static str>,
    /// It was started unasked, and nothing has needed it.
    pub warmed: bool,
    /// How long nothing has needed it.
    pub unused: Option<Duration>,
    /// Why it stays whatever that is.
    pub kept: Option<&'static str>,
    /// The World goes back to the renderer's picture before it ends.
    pub going: bool,
}

impl Told {
    pub fn json(&self) -> Value {
        json!({
            "warm_up": self.warm_off.is_none(),
            "warm_up_why": self.warm_off,
            "warmed": self.warmed,
            "unused_s": self.unused.map(|t| t.as_secs()),
            "kept": self.kept,
            "going": self.going,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::TagId;

    #[test]
    fn every_need_has_an_id_and_a_line_of_its_own() {
        for (n, need) in Need::ALL.into_iter().enumerate() {
            assert_eq!(Need::from_id(need.id()), Some(need));
            assert!(!need.reason().ends_with('.') && need.reason().len() <= 60, "{}", need.reason());
            assert!(Need::ALL[..n].iter().all(|o| o.id() != need.id() && o.reason() != need.reason()), "{}", need.id());
        }
        assert_eq!(Need::from_id("later"), None);
    }

    /// A level at rest is the renderer's alone, and matches are the
    /// simulation's.
    #[test]
    fn the_two_programs_are_used_alone_and_together() {
        assert_eq!(Need::Level.runs(), Runs::Picture);
        assert_eq!(Need::Matches.runs(), Runs::Simulation);
        assert!(Need::ALL.into_iter().filter(|n| n.is_play() || n.is_asked()).all(|n| n.runs() == Runs::Both));
    }

    #[test]
    fn a_request_says_what_it_needs_the_game_for() {
        let tag = TagId(1);
        for (request, need) in [
            (Request::Play, Some(Need::Play)),
            (Request::Mode { play: true, here: true }, Some(Need::Play)),
            (Request::Mode { play: false, here: false }, None),
            (Request::WalkHere(None), Some(Need::Walk)),
            (Request::Try(Op::Try { kind: Kind::Drive, tag, seat: None }), Some(Need::Drive)),
            (Request::Try(Op::Try { kind: Kind::Damage, tag, seat: None }), Some(Need::Damage)),
            (Request::Try(Op::Stop), None),
            (Request::Need(Need::Values), Some(Need::Values)),
            (Request::Stop, None),
        ] {
            assert_eq!(Need::of(&request), need, "{request:?}");
        }
    }
}
