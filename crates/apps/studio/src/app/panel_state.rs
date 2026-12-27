//! What each panel shows before its own content
//! (docs/apps/studio/studio-redesign.md, "States"): loading, empty, an error,
//! or stale. A state is read from [`App`] alone, so the window draws it
//! (`ui::states`) and `shell.state` answers it without a frame.
//!
//! A panel is never blank: with nothing to show it says what goes there
//! and names the one command that fills it ([`Fix`]). Panels side by side
//! that wait on the same missing thing ask once: the central one says it,
//! the others are quiet ([`State::quiet`]). An error says what
//! failed, why, and what to do, in one plain line each ([`plain`]).

use serde_json::{Value, json};

use super::shell::Scope;
use super::shortcuts::Command;
use super::{App, Doc, Surface};

/// The kind of a state, as `shell.state` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The panel shows its content.
    Ready,
    Loading,
    Empty,
    Error,
    /// What is shown is out of date, or its source is away (no game
    /// paired, a build older than the map).
    Stale,
}

impl Kind {
    pub fn id(self) -> &'static str {
        match self {
            Kind::Ready => "ready",
            Kind::Loading => "loading",
            Kind::Empty => "empty",
            Kind::Error => "error",
            Kind::Stale => "stale",
        }
    }
}

/// The one command a state offers: what fills an empty panel, or what
/// fixes an error. The window runs it (`ui::Studio::run_fix`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fix {
    /// File > Open disc or map.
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
            Fix::OpenSource => "Picks a disc image or a map file on this Mac and opens it",
            Fix::OpenFolder => "Picks a folder on this Mac and lists the maps in it",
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

/// Work in progress: the step it is on, how far along when that is known,
/// and whether it can be cancelled.
#[derive(Clone, Debug, PartialEq)]
pub struct Loading {
    pub step: String,
    /// 0 to 1; `None` draws a spinner.
    pub fraction: Option<f32>,
    pub cancel: bool,
    /// The panel draws nothing: another surface already says the work is
    /// under way. `shell.state` answers it all the same.
    pub quiet: bool,
}

impl Loading {
    pub fn step(step: impl Into<String>) -> Self {
        Self { step: line(&step.into()), fraction: None, cancel: false, quiet: false }
    }

    pub fn fraction(mut self, fraction: f32) -> Self {
        self.fraction = Some(if fraction.is_finite() { fraction.clamp(0.0, 1.0) } else { 0.0 });
        self
    }

    pub fn cancellable(mut self) -> Self {
        self.cancel = true;
        self
    }

    pub fn quiet(mut self) -> Self {
        self.quiet = true;
        self
    }
}

/// Nothing to show: one line saying what goes here, and the command that
/// fills it.
#[derive(Clone, Debug, PartialEq)]
pub struct Empty {
    pub what: String,
    pub fix: Option<Fix>,
    /// The panel draws nothing: a panel beside it waits on the same
    /// missing thing and says so with the one prompt and action, so the
    /// window never asks twice. `shell.state` answers it all the same.
    pub quiet: bool,
}

/// Something failed: what, why and the command that fixes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    pub what: String,
    pub why: String,
    pub fix: Option<Fix>,
}

impl Failure {
    /// `what` failed for the reason in `raw`, an error's text as it came:
    /// [`plain`] makes one line of it.
    pub fn new(what: impl Into<String>, raw: impl AsRef<str>) -> Self {
        Self { what: line(&what.into()), why: plain(raw.as_ref()), fix: None }
    }

    pub fn fix(mut self, fix: Fix) -> Self {
        self.fix = Some(fix);
        self
    }
}

/// Out of date or away: what is, and the command that brings it back.
#[derive(Clone, Debug, PartialEq)]
pub struct Stale {
    pub what: String,
    pub fix: Option<Fix>,
}

/// A panel's state.
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Ready,
    Loading(Loading),
    Empty(Empty),
    Error(Failure),
    Stale(Stale),
}

impl State {
    pub fn empty(what: impl Into<String>) -> Self {
        State::Empty(Empty { what: line(&what.into()), fix: None, quiet: false })
    }

    pub fn empty_with(what: impl Into<String>, fix: Fix) -> Self {
        State::Empty(Empty { what: line(&what.into()), fix: Some(fix), quiet: false })
    }

    /// This state, drawn as nothing when it is empty ([`Empty::quiet`]).
    pub fn quiet(self) -> Self {
        match self {
            State::Empty(e) => State::Empty(Empty { quiet: true, ..e }),
            other => other,
        }
    }

    pub fn stale(what: impl Into<String>) -> Self {
        State::Stale(Stale { what: line(&what.into()), fix: None })
    }

    pub fn stale_with(what: impl Into<String>, fix: Fix) -> Self {
        State::Stale(Stale { what: line(&what.into()), fix: Some(fix) })
    }

    pub fn kind(&self) -> Kind {
        match self {
            State::Ready => Kind::Ready,
            State::Loading(_) => Kind::Loading,
            State::Empty(_) => Kind::Empty,
            State::Error(_) => Kind::Error,
            State::Stale(_) => Kind::Stale,
        }
    }

    /// The state's one line; empty for [`State::Ready`].
    pub fn text(&self) -> &str {
        match self {
            State::Ready => "",
            State::Loading(l) => &l.step,
            State::Empty(e) => &e.what,
            State::Error(f) => &f.what,
            State::Stale(s) => &s.what,
        }
    }

    pub fn fix(&self) -> Option<Fix> {
        match self {
            State::Ready | State::Loading(_) => None,
            State::Empty(e) => e.fix,
            State::Error(f) => f.fix,
            State::Stale(s) => s.fix,
        }
    }

    /// As `shell.state` answers it.
    pub fn json(&self) -> Value {
        let mut o = json!({ "state": self.kind().id() });
        if !self.text().is_empty() {
            o["text"] = json!(self.text());
        }
        match self {
            State::Loading(l) => {
                o["fraction"] = json!(l.fraction);
                o["cancel"] = json!(l.cancel);
            }
            State::Error(f) => o["why"] = json!(f.why),
            State::Empty(e) if e.quiet => o["quiet"] = json!(true),
            State::Ready | State::Empty(_) | State::Stale(_) => {}
        }
        if let Some(fix) = self.fix() {
            o["action"] = json!({ "id": fix.id(), "label": fix.label() });
        }
        o
    }
}

/// The longest line a state shows; a longer one ends in an ellipsis.
pub const LINE_LIMIT: usize = 160;

/// One line of plain text: the first line that says something, its
/// whitespace collapsed, no full stop at its end, at most [`LINE_LIMIT`]
/// characters.
pub fn line(text: &str) -> String {
    let first = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let mut out = first.split_whitespace().collect::<Vec<_>>().join(" ");
    while out.ends_with('.') && !out.ends_with("...") {
        out.pop();
    }
    if out.chars().count() > LINE_LIMIT {
        out = out.chars().take(LINE_LIMIT - 1).collect::<String>().trim_end().to_owned();
        out.push('\u{2026}');
    }
    out
}

/// An error's text as a person reads it: never a debug dump. The first
/// line, without an `Error:` lead, with a Rust I/O error's `Os { ... }`
/// form cut down to its message, and a struct or backtrace tail dropped.
pub fn plain(raw: &str) -> String {
    let mut text = raw.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_owned();
    for lead in ["Error: ", "error: ", "ERROR: "] {
        if let Some(rest) = text.strip_prefix(lead) {
            text = rest.to_owned();
        }
    }
    // `Os { code: 2, kind: NotFound, message: "No such file or directory" }`.
    if let Some(at) = text.find("Os {")
        && let Some(message) = text[at..].split("message: \"").nth(1)
        && let Some(message) = message.split('"').next()
    {
        text = format!("{}{message}", &text[..at]);
    }
    // A debug-printed struct that follows the sentence: `Foo { a: 1 }`.
    if let Some(at) = text.find(" { ")
        && text.ends_with('}')
        && at > 0
    {
        let head = text[..at].trim_end();
        // Keep the words before the type's name.
        text = match head.rsplit_once(' ') {
            Some((words, name)) if name.chars().next().is_some_and(char::is_uppercase) => {
                words.trim_end_matches(':').to_owned()
            }
            _ => head.to_owned(),
        };
    }
    let text = line(text.trim_end_matches(':'));
    if text.is_empty() { "No reason was given".to_owned() } else { text }
}

/// A docked panel of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Panel {
    Browser,
    Levels,
    Scene,
    Scripts,
    Viewport,
    Inspector,
    Game,
    RenderPasses,
    Bench,
    Patches,
    Log,
    Problems,
    Playtest,
    Cinematics,
    GameScript,
    Package,
    PlaylistList,
    PlaylistEntries,
    PlaylistInspector,
    ScreenList,
    ScreenPreview,
    ScreenInspector,
    HudList,
    HudPreview,
    HudInspector,
}

impl Panel {
    pub const ALL: [Panel; 25] = [
        Panel::Browser,
        Panel::Levels,
        Panel::Scene,
        Panel::Scripts,
        Panel::Viewport,
        Panel::Inspector,
        Panel::Game,
        Panel::RenderPasses,
        Panel::Bench,
        Panel::Patches,
        Panel::Log,
        Panel::Problems,
        Panel::Playtest,
        Panel::Cinematics,
        Panel::GameScript,
        Panel::Package,
        Panel::PlaylistList,
        Panel::PlaylistEntries,
        Panel::PlaylistInspector,
        Panel::ScreenList,
        Panel::ScreenPreview,
        Panel::ScreenInspector,
        Panel::HudList,
        Panel::HudPreview,
        Panel::HudInspector,
    ];

    /// The panel's window id in the scope that is its home
    /// (`ui::layout`): what `shell.state` names it by.
    pub fn id(self) -> &'static str {
        match self {
            Panel::Browser => "browser",
            Panel::Levels => "project-home",
            Panel::Scene => "outliner",
            Panel::Scripts => "scripts",
            Panel::Viewport => "viewport",
            Panel::Inspector => "inspector",
            Panel::Game => "game",
            Panel::RenderPasses => "render-passes",
            Panel::Bench => "bench",
            Panel::Patches => "patches",
            Panel::Log => "log",
            Panel::Problems => "problems",
            Panel::Playtest => "playtest",
            Panel::Cinematics => "cinematics",
            Panel::GameScript => "rules-script",
            Panel::Package => "package",
            Panel::PlaylistList => "playlists-list",
            Panel::PlaylistEntries => "playlists-entries",
            Panel::PlaylistInspector => "playlists-inspector",
            Panel::ScreenList => "screens-list",
            Panel::ScreenPreview => "screens-preview",
            Panel::ScreenInspector => "screens-inspector",
            Panel::HudList => "hud-list",
            Panel::HudPreview => "hud-preview",
            Panel::HudInspector => "hud-inspector",
        }
    }

    /// The panel's tab title.
    pub fn title(self) -> &'static str {
        match self {
            Panel::Browser => "Browser",
            Panel::Levels => "Levels",
            Panel::Scene => "Scene",
            Panel::Scripts => "Scripts",
            Panel::Viewport => "Viewport",
            Panel::Inspector
            | Panel::PlaylistInspector
            | Panel::ScreenInspector
            | Panel::HudInspector => "Inspector",
            Panel::Game => "Game",
            Panel::RenderPasses => "Render passes",
            Panel::Bench => "Bench",
            Panel::Patches => "Patches",
            Panel::Log => "Log",
            Panel::Problems => "Problems",
            Panel::Playtest => "Playtest",
            Panel::Cinematics => "Cinematics",
            Panel::GameScript => "Game type script",
            Panel::Package => "Package",
            Panel::PlaylistList => "Playlists",
            Panel::PlaylistEntries => "Entries",
            Panel::ScreenList => "Screens",
            Panel::ScreenPreview => "Preview",
            Panel::HudList => "HUDs",
            Panel::HudPreview => "HUD",
        }
    }

    /// Whether more than one scope draws the panel, each as a window of
    /// its own (`ui::layout::Panels`).
    fn shared(self) -> bool {
        matches!(
            self,
            Panel::Browser
                | Panel::Viewport
                | Panel::Inspector
                | Panel::Game
        )
    }

    /// The panel's window id in `scope`: a shared panel's carries the
    /// scope's name outside its home scope (`ui::layout::panel_id`), and a
    /// pane of the window's foot is `pane-window-` and its drawer.
    pub fn window_id(self, scope: Scope) -> String {
        match self {
            Panel::Patches => return "pane-window-patches".to_owned(),
            Panel::Log => return "pane-window-console".to_owned(),
            Panel::Problems => return "pane-window-problems".to_owned(),
            _ if !self.shared() => return self.id().to_owned(),
            _ => {}
        }
        let home = if self == Panel::Browser { Scope::Project } else { Scope::Level };
        if scope == home {
            self.id().to_owned()
        } else {
            format!("{}-{}", scope.id(), self.id())
        }
    }

    /// Whether a state of `kind` takes the place of the panel's content.
    /// An empty state does, but for Patches, whose commands stay; so does
    /// loading what the variant panels read. A banner (an error, a stale
    /// source, work beside the content) sits above the content.
    pub fn blocked_by(self, kind: Kind) -> bool {
        match kind {
            Kind::Empty => self != Panel::Patches,
            Kind::Loading => false,
            Kind::Ready | Kind::Error | Kind::Stale => false,
        }
    }

    /// A panel of the centre or a side column: its empty state is a card
    /// in its middle. The narrow strips under them get a line.
    pub fn roomy(self) -> bool {
        !matches!(
            self,
            Panel::Game
                | Panel::RenderPasses
                | Panel::Bench
                | Panel::Patches
                | Panel::Log
                | Panel::Problems
                | Panel::Playtest
                | Panel::Cinematics
        )
    }
}

impl App {
    /// The panels the window draws for the scope and surface shown, in
    /// the order `ui::Studio::frame` builds them.
    pub fn panels_shown(&self) -> Vec<Panel> {
        use Panel as P;
        let surface = self.surface();
        let mut out = match self.scope() {
            Scope::Project => vec![P::Browser, P::Levels],
            Scope::Level => {
                vec![
                    P::Browser,
                    P::Scripts,
                    P::Scene,
                    P::Viewport,
                    P::Inspector,
                    P::Playtest,
                    P::Cinematics,
                    P::Patches,
                    P::Game,
                    P::RenderPasses,
                    P::Bench,
                ]
            }
            Scope::Engine => {
                let mut v = match surface {
                    _ if self.front_doc() == Some(Doc::Rules) => vec![P::GameScript],
                    Surface::Playlists => {
                        vec![P::PlaylistList, P::PlaylistEntries, P::PlaylistInspector]
                    }
                    Surface::UiScreens => {
                        vec![P::ScreenList, P::ScreenPreview, P::ScreenInspector]
                    }
                    Surface::Hud => vec![P::HudList, P::HudPreview, P::HudInspector],
                    _ => Vec::new(),
                };
                v.extend([P::Patches, P::Game]);
                v
            }
            Scope::Disc => vec![
                P::Browser,
                P::Viewport,
                P::Inspector,
                P::Patches,
                P::Game,
            ],
            Scope::Package => vec![P::Browser, P::Package],
        };
        out.extend([P::Log, P::Problems]);
        out
    }

    fn has_source(&self) -> bool {
        self.source().is_some() || self.halo1_source().is_some()
    }

    fn map_shows(&self) -> bool {
        self.session.is_open() || self.session.reference().is_some()
    }

    /// The game link is up: the bar's pill says so.
    fn link_paired(&self) -> bool {
        self.pairing.link.as_ref().is_some_and(|l| l.paired)
    }

    /// What `panel` shows before its own content. [`State::Ready`] when
    /// the content is all there is to show.
    pub fn panel_state(&self, panel: Panel) -> State {
        use Panel as P;
        // Why a level is not on show, for the panels that need one.
        let no_level = |what: &str| {
            if self.has_source() {
                State::empty_with(format!("Pick a level to {what}"), Fix::ShowLevels)
            } else {
                State::empty_with(format!("Open a scenario to {what}"), Fix::OpenSource)
            }
        };
        // A level loading on its worker (`app::loading`): the panels that
        // show it wait quietly, the World's line being the one indication.
        if let Some(p) = self.loading()
            && matches!(panel, P::Scene | P::Scripts | P::Viewport | P::Inspector)
        {
            return State::Loading(
                Loading::step(p.step_text()).fraction(p.step as f32 / p.of.max(1) as f32).quiet(),
            );
        }
        match panel {
            // The disc read's progress is the status bar's alone.
            P::Browser => State::Ready,
            P::Levels => {
                if let Some(r) = self.new_map_running() {
                    State::Loading(Loading::step(format!("Building {}", r.title)))
                } else if self.has_source() {
                    State::Ready
                } else {
                    State::empty_with("Open a disc or map to list its levels", Fix::OpenSource)
                }
            }
            P::Scene => {
                if self.halo1_view().is_some() || self.session.is_open() {
                    State::Ready
                } else {
                    no_level("see its scene")
                }
            }
            P::Scripts => {
                if !self.session.is_open() {
                    return no_level("see its scripts");
                }
                match self.scripts_loaded() {
                    Ok(_) => State::Ready,
                    Err(why) => State::Error(Failure::new("The map's scripts could not be read", why)),
                }
            }
            // A conversion's progress and failure are the inspector's,
            // beside the button that starts it.
            P::Viewport => {
                if self.map_shows() || self.has_source() {
                    State::Ready
                } else {
                    State::empty_with("Open a scenario to get started", Fix::OpenSource)
                }
            }
            P::Inspector => self.inspector_state(),
            P::Game => {
                // The own game starting for the World's Live: its level
                // while it boots, or why it did not come up.
                if !self.link_paired()
                    && let Some(why) = self.pairing.start_failure.as_deref()
                {
                    return State::Error(Failure::new("The live view did not start", why).fix(Fix::StartGame));
                }
                if let Some(own) = self.pairing.link.as_deref().and_then(|l| l.own.as_ref())
                    && !own.running
                {
                    return State::Loading(Loading::step(crate::play::preparing(&own.level)));
                }
                match self.pairing.link.as_deref().map(|l| &l.state) {
                    Some(crate::play::LinkState::Connecting) => {
                        State::Loading(Loading::step("Connecting to the game"))
                    }
                    Some(crate::play::LinkState::Reconnecting { .. }) => {
                        State::Loading(Loading::step("The game stopped answering: connecting again"))
                    }
                    Some(crate::play::LinkState::Waiting { .. }) => {
                        State::Loading(Loading::step("The game is busy: waiting for it"))
                    }
                    // A game still starting is one quiet line, not a failure.
                    Some(crate::play::LinkState::Blocked { why }) if is_waiting(why) => {
                        State::Loading(Loading::step(sentence(why)))
                    }
                    Some(crate::play::LinkState::Blocked { why }) => {
                        State::Error(Failure::new("Edits are not reaching the game", why))
                    }
                    _ if self.link_paired() => State::Ready,
                    _ if self.session.is_open() => State::stale_with("No game paired", Fix::StartGame),
                    _ => State::stale("No game paired: open a scenario, then start or pair a game"),
                }
            }
            // The running game's frame graph: the Game panel's link; the
            // panel's own lines cover a game with no tree yet.
            P::RenderPasses | P::Bench => self.panel_state(P::Game),
            P::Patches => {
                if !self.pairing.pending.is_empty()
                    || !self.pairing.journal.is_empty()
                    || self.patch_state.shown > 0
                    || !self.pending_edits(super::pending_edits::Scope::Exit).is_empty()
                {
                    State::Ready
                } else {
                    State::empty("Nothing waits for the game. An edit is listed here until the game has it")
                }
            }
            P::Log => {
                if self.log().is_empty() {
                    State::empty("Nothing logged yet: what ick does is listed here")
                } else {
                    State::Ready
                }
            }
            P::Problems => {
                if !self.problems.checked {
                    State::empty_with("Not checked yet: Check every package and map for problems.", Fix::CheckProblems)
                } else if self.problems.rows.is_empty() {
                    State::empty("No problems found")
                } else {
                    State::Ready
                }
            }
            P::Playtest => {
                if self.playtest.is_shown() {
                    State::Ready
                } else if self.session.is_open() {
                    State::empty("No playtest yet: a bot match's heat, spawns and flow are listed here")
                } else {
                    no_level("playtest it")
                }
            }
            P::Cinematics => match &self.cinematics.rows {
                None => no_level("see its cutscenes"),
                Some(Err(why)) => State::Error(Failure::new("The cutscenes could not be read", why)),
                Some(Ok(_)) => State::Ready,
            },
            P::GameScript => State::Ready,
            P::Package => {
                if self.package_document.read.is_some() {
                    State::Ready
                } else {
                    State::empty("Open a package in the Browser to see its items")
                }
            }
            // The entries in the middle ask for the file, once; the list
            // (whose strip opens one) and the inspector wait quietly.
            P::PlaylistList | P::PlaylistEntries | P::PlaylistInspector => {
                if self.hoppers.is_open() {
                    State::Ready
                } else {
                    let state = State::empty_with("Open a playlist file, or start a blank one", Fix::NewPlaylist);
                    if panel == P::PlaylistEntries { state } else { state.quiet() }
                }
            }
            P::ScreenList | P::HudList => State::Ready,
            P::ScreenPreview => {
                if self.ui_screens.pick.is_some() || self.ui_screens.gallery.at.is_some() {
                    State::Ready
                } else {
                    State::empty("Pick a screen in the list to see it")
                }
            }
            // The preview asks for the pick; the inspector waits quietly.
            P::ScreenInspector => {
                if self.ui_screens.pick.is_some() {
                    State::Ready
                } else {
                    State::empty("Pick a screen to see its checks").quiet()
                }
            }
            P::HudPreview | P::HudInspector => {
                if self.hud.session.is_some() {
                    State::Ready
                } else {
                    // With no map to choose, the one way to get some.
                    let state = if self.maps().is_empty() && self.packages().is_empty() {
                        State::empty_with("No maps to choose from. Open a disc, a map or a folder of maps", Fix::OpenSource)
                    } else {
                        State::empty("Choose a map on the left to see its HUDs")
                    };
                    if panel == P::HudInspector { state.quiet() } else { state }
                }
            }
        }
    }

    /// The inspector's state: it follows the surface in front.
    fn inspector_state(&self) -> State {
        match self.surface() {
            Surface::Tags => {
                if self.shown_tags().selected.is_some() {
                    State::Ready
                } else {
                    State::empty("Select a tag to see its fields")
                }
            }
            Surface::Scripts => match self.scripts_loaded() {
                Ok(l) if self.scripts.selected.and_then(|i| l.entry(i)).is_some() => State::Ready,
                Ok(_) => State::empty("Pick a script or a global in the list"),
                // The Scripts page says why.
                Err(_) => State::empty("No script to show"),
            },
            _ => {
                let s = &self.session;
                if self.halo1_view().is_some()
                    || s.selected_volume().is_some()
                    || s.selected_surface().is_some()
                    || s.selected_nav().is_some()
                    || s.selected_stood().is_some()
                    || self.nav_location().selection().is_some()
                {
                    State::Ready
                } else if s.is_open() {
                    State::empty("Click something in the level to inspect it")
                } else if self.has_source() {
                    State::empty_with("Pick a level to inspect it", Fix::ShowLevels)
                } else {
                    State::empty_with("Open a scenario to inspect it", Fix::OpenSource)
                }
            }
        }
    }

    /// `shell.state`: each panel the window draws, with its state.
    pub fn panel_states(&self) -> Value {
        let scope = self.scope();
        let panels: Vec<Value> = self
            .panels_shown()
            .into_iter()
            .map(|p| {
                let mut o = self.panel_state(p).json();
                o["panel"] = json!(p.window_id(scope));
                o["title"] = json!(p.title());
                o
            })
            .collect();
        json!({ "scope": scope.id(), "tool": crate::api::tool_name(self.tool), "panels": panels })
    }
}

/// Whether a link's reason is the game still coming up: its map name, its
/// editable tag index or its loaded map are not there yet.
fn is_waiting(why: &str) -> bool {
    why.starts_with("waiting for") || why.starts_with("the game is loading")
}

/// `text` as a sentence: its first letter in capitals.
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_reads_as_one_plain_line() {
        assert_eq!(plain("Error: the map is truncated.\n   at src/map.rs:12"), "the map is truncated");
        assert_eq!(
            plain("open maps/a.map: Os { code: 2, kind: NotFound, message: \"No such file or directory\" }"),
            "open maps/a.map: No such file or directory"
        );
        assert_eq!(plain("the tag did not read: Bad { at: 12, want: 4 }"), "the tag did not read");
        assert_eq!(plain("  \n\n"), "No reason was given");
        let long = "x".repeat(400);
        let cut = plain(&long);
        assert_eq!(cut.chars().count(), LINE_LIMIT);
        assert!(cut.ends_with('\u{2026}'));
    }

    #[test]
    fn a_line_is_one_line_without_a_full_stop() {
        assert_eq!(line("Open a scenario.\nThen pick a tag."), "Open a scenario");
        assert_eq!(line("  two   spaces  "), "two spaces");
        assert_eq!(line("Loading..."), "Loading...");
        assert_eq!(line(""), "");
    }

    #[test]
    fn a_failure_keeps_what_why_and_the_fix() {
        let f = Failure::new("The disc did not open.", "Error: not an Xbox image\nbacktrace").fix(Fix::ShowLog);
        assert_eq!((f.what.as_str(), f.why.as_str()), ("The disc did not open", "not an Xbox image"));
        let j = State::Error(f).json();
        assert_eq!(j["state"], "error");
        assert_eq!(j["text"], "The disc did not open");
        assert_eq!(j["why"], "not an Xbox image");
        assert_eq!(j["action"]["id"], "show_log");
        assert_eq!(j["action"]["label"], "Show the log");
    }

    /// While a scenario reads, the panels that show it report the read
    /// and draw nothing for it; Cancel ends it.
    #[test]
    fn a_scenario_read_is_quiet_in_the_panels_that_wait_on_it() {
        let t = crate::play::testing::Temp::new("panel-quiet-read");
        t.map("alpha");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.loads.background = true;
        app.dispatch(crate::app::Action::OpenSource(t.0.clone()));
        app.dispatch(crate::app::Action::SelectMap("alpha".into()));
        assert!(app.loading().is_some(), "not taken until polled");
        for panel in [Panel::Scene, Panel::Scripts, Panel::Viewport, Panel::Inspector] {
            let State::Loading(l) = app.panel_state(panel) else {
                panic!("{panel:?} is not waiting on the read");
            };
            assert!(l.quiet, "{panel:?} would draw its own progress");
        }
        app.cancel_load();
        assert!(app.loading().is_none());
        assert_ne!(app.panel_state(Panel::Scene).kind(), Kind::Loading);
    }

    #[test]
    fn a_loading_state_clamps_its_fraction() {
        let l = Loading::step("Reading the disc.").fraction(7.0).cancellable();
        assert_eq!((l.step.as_str(), l.fraction, l.cancel), ("Reading the disc", Some(1.0), true));
        assert_eq!(Loading::step("x").fraction(f32::NAN).fraction, Some(0.0));
        let j = State::Loading(l).json();
        assert_eq!((j["state"].as_str(), j["cancel"].as_bool()), (Some("loading"), Some(true)));
    }

    #[test]
    fn every_fix_and_panel_has_its_own_id_and_a_sentence_case_label() {
        let fixes = [
            Fix::OpenSource,
            Fix::OpenFolder,
            Fix::ShowLevels,
            Fix::CheckProblems,
            Fix::NewPlaylist,
            Fix::StartGame,
            Fix::ShowLog,
        ];
        let mut ids = std::collections::HashSet::new();
        for fix in fixes {
            assert!(ids.insert(fix.id()), "{}", fix.id());
            let label = fix.label();
            assert!(label.chars().next().is_some_and(char::is_uppercase), "{label}");
            assert!(!label.ends_with('.') || label.ends_with("..."), "{label}");
        }
        let mut ids = std::collections::HashSet::new();
        for panel in Panel::ALL {
            assert!(ids.insert(panel.id()), "{}", panel.id());
            assert!(!panel.title().is_empty());
        }
        assert_eq!(Panel::Viewport.window_id(Scope::Disc), "disc-viewport");
        assert_eq!(Panel::Viewport.window_id(Scope::Level), "viewport");
        assert_eq!(Panel::Browser.window_id(Scope::Project), "browser");
        assert_eq!(Panel::Browser.window_id(Scope::Level), "level-browser");
        assert_eq!(Panel::Scene.window_id(Scope::Disc), "outliner");
    }

    /// With nothing open no panel of any scope is blank: each is ready
    /// with content of its own, or says what goes there in one line.
    #[test]
    fn with_nothing_open_every_panel_of_every_scope_has_a_state() {
        let dir = std::env::temp_dir().join(format!("h2studio-states-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = App::new();
        app.set_data_root(dir.join("data"));
        // Ready with nothing open: a list, a tree or an editor of its own.
        let ready = [
            Panel::Browser,
            Panel::GameScript,
            Panel::ScreenList,
            Panel::HudList,
            Panel::Log,
        ];
        for scope in Scope::ALL {
            app.set_scope(scope);
            for panel in app.panels_shown() {
                let state = app.panel_state(panel);
                if state == State::Ready {
                    assert!(ready.contains(&panel), "{panel:?} is blank in {}", scope.id());
                    continue;
                }
                let text = state.text();
                assert!(!text.is_empty() && !text.contains('\n'), "{panel:?}: {text:?}");
                assert!(text.chars().count() <= LINE_LIMIT, "{panel:?}: {text}");
                assert!(text.chars().next().is_some_and(char::is_uppercase), "{panel:?}: {text}");
                assert!(!text.ends_with('.'), "{panel:?}: {text}");
            }
        }
        let listed = app.panel_states();
        assert_eq!(listed["scope"], app.scope().id());
        let panels = listed["panels"].as_array().unwrap();
        assert_eq!(panels.len(), app.panels_shown().len());
        assert!(panels.iter().all(|p| p["panel"].is_string() && p["state"].is_string()));
        // The viewport offers the one command that fills it.
        app.set_scope(Scope::Level);
        let viewport = app.panel_state(Panel::Viewport);
        assert_eq!((viewport.kind(), viewport.fix()), (Kind::Empty, Some(Fix::OpenSource)));
        assert_eq!(app.panel_state(Panel::Game).kind(), Kind::Stale);
        assert_eq!(app.panel_state(Panel::Problems).fix(), Some(Fix::CheckProblems));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A missing level is asked for once: the preview says it with its
    /// action, and the inspector beside it stays quiet.
    #[test]
    fn a_missing_prerequisite_is_asked_for_in_one_panel() {
        let app = App::new();
        let quiet = |p: Panel| matches!(app.panel_state(p), State::Empty(Empty { quiet: true, .. }));
        assert!(!quiet(Panel::ScreenPreview) && quiet(Panel::ScreenInspector));
        assert!(!quiet(Panel::HudPreview) && quiet(Panel::HudInspector));
        // Quiet in the window, answered all the same.
        assert_eq!(app.panel_state(Panel::HudInspector).kind(), Kind::Empty);
    }
}
