//! The one command a state of `app::panel_state` offers, and what its
//! button does.

use host_shell::words;

use crate::app::shortcuts::Command;

/// The one command a state offers: what fills an empty panel, or what
/// fixes an error. The window runs it (`ui::Studio::run_fix`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fix {
    /// The page that opens a disc image, a map or a folder of maps.
    OpenSource,
    /// File > Open maps folder: offered beside [`Fix::OpenSource`] where a
    /// folder of maps fills the page as well.
    OpenFolder,
    /// Show Project, where the levels are picked.
    ShowLevels,
    /// The Problems panel's Check.
    CheckProblems,
    /// A blank playlist file.
    NewPlaylist,
    /// Start Studio's own game on the open map.
    StartGame,
    /// Open the bar's game link menu, where a running game is paired.
    PairGame,
    /// Bring the Log forward.
    ShowLog,
}

impl Fix {
    pub fn id(self) -> &'static str {
        match self {
            Fix::OpenSource => "open_source",
            Fix::OpenFolder => "open_folder",
            Fix::ShowLevels => "show_levels",
            Fix::CheckProblems => "check_problems",
            Fix::NewPlaylist => "new_playlist",
            Fix::StartGame => "start_game",
            Fix::PairGame => "pair_game",
            Fix::ShowLog => "show_log",
        }
    }

    /// The button's label: sentence case, no full stop.
    pub fn label(self) -> &'static str {
        match self {
            Fix::OpenSource => "Open disc or map...",
            Fix::OpenFolder => "Open maps folder...",
            Fix::ShowLevels => "Show the levels",
            Fix::CheckProblems => "Check",
            Fix::NewPlaylist => "New playlist file",
            Fix::StartGame => "Start the game",
            Fix::PairGame => "Pair a game...",
            Fix::ShowLog => "Show the log",
        }
    }

    const ALL: [Fix; 8] = [
        Fix::OpenSource,
        Fix::OpenFolder,
        Fix::ShowLevels,
        Fix::CheckProblems,
        Fix::NewPlaylist,
        Fix::StartGame,
        Fix::PairGame,
        Fix::ShowLog,
    ];

    /// What the button does, its tooltip.
    pub fn does(self) -> &'static str {
        match self {
            Fix::OpenSource => words::fixed("Picks a disc image or a map file on this Mac and opens it"),
            Fix::OpenFolder => words::fixed("Picks a folder on this Mac and lists the maps in it"),
            Fix::ShowLevels => "Goes to the list of levels, to open one",
            Fix::CheckProblems => "Looks through what is open for things the game would trip over",
            Fix::NewPlaylist => "Starts an empty playlist, to save where you choose",
            Fix::StartGame => "Runs the game on the level that is open",
            Fix::PairGame => "Lists the games that are running, to connect to one",
            Fix::ShowLog => "Opens the log, with what went wrong in full",
        }
    }

    /// The command of the shortcut table that does the same.
    pub fn command(self) -> Option<Command> {
        match self {
            Fix::OpenSource => Some(Command::OpenSource),
            Fix::ShowLevels => Some(Command::Home),
            _ => None,
        }
    }
}

/// What the button `label` of an empty or failed state does and the command
/// that does the same: its fix's, or `otherwise`, the state's own words.
pub fn action_does<'a>(label: &str, otherwise: &'a str) -> (&'a str, Option<Command>) {
    let words = label.split("##").next().unwrap_or(label);
    Fix::ALL.into_iter().find(|f| f.label() == words).map_or((otherwise, None), |f| (f.does(), f.command()))
}
