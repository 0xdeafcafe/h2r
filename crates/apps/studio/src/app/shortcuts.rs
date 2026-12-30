//! The one shortcut table (docs/apps/studio/studio-redesign.md, "Interaction").
//!
//! Every key Studio answers is a row of [`TABLE`] (the mesh keymap's rows
//! come from [`mesh_tool::KEYMAP`], its own list): the chord, the context
//! it is live in, and what it runs. The shell runs its rows from the table
//! (`ui::Studio::shortcuts`); a row with [`Run::Panel`] is run by the panel
//! that owns its widget (the script editor, the terminal, a text field) and
//! is listed here so the cheat sheet, the menus and the uniqueness check
//! see it.
//!
//! Contexts form a tree ([`Context::parent`]). The keys go to the focused
//! panel's context and its ancestors, the nearest first, so a row can hide
//! an outer one. It must say so ([`Shortcut::over`]): the check in this
//! file's tests fails on a chord bound twice in one context, and on one
//! that hides an outer row without saying so.
pub(crate) mod bindings;

use super::mesh_tool;
use super::world_tool::WorldTool as T;
use super::world_tool::WorldTool;

/// Where a shortcut is live.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Context {
    /// Everywhere, unless the game or a terminal has the keyboard.
    Global,
    /// A level shows (the Scene surface), whichever of its panels is
    /// focused, the field panels excepted.
    Scene,
    /// The mouse is over the viewport, or its window has the focus.
    Viewport,
    /// The mouse is over the viewport with the Fog tool in hand, where mist
    /// can stand somewhere.
    Fog,
    /// The Scene tab has the focus and the mouse is off the viewport.
    Outliner,
    /// A BSP area or model section is in edit mode.
    MeshEdit,
    /// A field panel (the Inspector, the Tags form) has the focus.
    TagData,
    /// The Browser has the focus.
    Browser,
    /// Home: where somebody was, and the ways in.
    Home,
    /// The guide: its list of pages and the cards of what can be made.
    Guide,
    /// Games: the discs and folders of maps, and the levels of one.
    Games,
    /// Devices and the game on the selected device.
    Devices,
    /// Keys shared by the four views of the VR page.
    Vr,
    VrLook,
    VrWeapons,
    VrControls,
    VrSpeed,
    /// The three views of Bots and training.
    Training,
    Playtest,
    Superbounce,
    /// Profiling a running game or a saved recording.
    Profiler,
    /// The running game's objects, drawing passes and session.
    Running,
    Settings,
    Shortcuts,
    /// The Cinematic screen, its timeline and its picture.
    Cinematic,
    /// The Skybox screen: the sky's pieces, its paint and its day.
    Skybox,
    /// The Sound screen: a sound's tracks.
    Sound,
    /// The Package screen: what is in a package, and its words.
    Package,
    /// The package's repository dialog.
    Versions,
    ExportLevel,
    /// The History screen: everything that was done.
    History,
    /// The Make page: pictures like another, and from code.
    Maker,
    Extract,
    /// The Captures screen: its library, and a screenshot of it.
    Captures,
    /// A film of the Captures screen: its picture and its timeline.
    Film,
    /// The Playlists screen: what Xbox Live's playlists play.
    Playlists,
    /// The Campaigns page: the missions of the open campaign.
    Campaigns,
    Skulls,
    GameContent,
    LevelScripts,
    /// The Voice screen: its lines and its steps.
    Voice,
    /// The Clip screen: a clip's bones and its timeline.
    Clip,
    /// The Lips screen: a line, its words and the mouth that says them.
    Lips,
    /// My face: a person's own lips on a line.
    Face,
    /// Motion capture: the camera, the takes and what is made of them.
    Mocap,
    /// A short film: who is in it and what they do.
    ShortFilm,
    /// The cameras of a short film, where the number keys add a shot.
    ShortFilmCameras,
    /// A picture.
    Picture,
    /// The Fonts page: a font's sheet, a character of it and a line in it.
    Fonts,
    /// The cursor, headset pointer and button pictures of a package.
    Controls,
    /// The UI Screens canvas.
    UiScreens,
    /// The game type script's text.
    Script,
    /// Lists in the foot of the window.
    Feedback,
    /// The console's terminal.
    Console,
    /// The assistant: what was said, and the box that is typed in.
    Assistant,
    /// The Game panel with the game's input captured.
    Game,
    /// A text or number field being typed in.
    Form,
}

impl Context {
    /// The cheat sheet's order.
    pub const ALL: [Context; 57] = [
        Context::Global,
        Context::Home,
        Context::Guide,
        Context::Games,
        Context::Devices,
        Context::Vr,
        Context::VrLook,
        Context::VrWeapons,
        Context::VrControls,
        Context::VrSpeed,
        Context::Training,
        Context::Playtest,
        Context::Superbounce,
        Context::Profiler,
        Context::Running,
        Context::Settings,
        Context::Shortcuts,
        Context::Scene,
        Context::Viewport,
        Context::Fog,
        Context::Outliner,
        Context::MeshEdit,
        Context::TagData,
        Context::Browser,
        Context::Form,
        Context::Cinematic,
        Context::Skybox,
        Context::Sound,
        Context::Package,
        Context::Versions,
        Context::ExportLevel,
        Context::History,
        Context::Maker,
        Context::Extract,
        Context::Captures,
        Context::Film,
        Context::Playlists,
        Context::Campaigns,
        Context::Skulls,
        Context::GameContent,
        Context::LevelScripts,
        Context::Voice,
        Context::Clip,
        Context::Lips,
        Context::Face,
        Context::Mocap,
        Context::ShortFilm,
        Context::ShortFilmCameras,
        Context::Picture,
        Context::Fonts,
        Context::Controls,
        Context::UiScreens,
        Context::Script,
        Context::Feedback,
        Context::Console,
        Context::Assistant,
        Context::Game,
    ];

    /// The context whose rows are live too, behind this one's.
    pub const fn parent(self) -> Option<Context> {
        match self {
            Context::Global => None,
            Context::Viewport | Context::Outliner | Context::MeshEdit => Some(Context::Scene),
            Context::Fog => Some(Context::Viewport),
            Context::VrLook | Context::VrWeapons | Context::VrControls | Context::VrSpeed => Some(Context::Vr),
            Context::Scene
            | Context::TagData
            | Context::Browser
            | Context::Home
            | Context::Guide
            | Context::Games
            | Context::Devices
            | Context::Vr
            | Context::Training
            | Context::Playtest
            | Context::Superbounce
            | Context::Profiler
            | Context::Running
            | Context::Settings
            | Context::Shortcuts
            | Context::Cinematic
            | Context::Skybox
            | Context::Sound
            | Context::Package
            | Context::Versions
            | Context::ExportLevel
            | Context::History
            | Context::Maker
            | Context::Extract
            | Context::Captures
            | Context::Film
            | Context::Playlists
            | Context::Campaigns
            | Context::Skulls
            | Context::GameContent
            | Context::LevelScripts
            | Context::Voice
            | Context::Clip
            | Context::Lips
            | Context::Face
            | Context::Mocap
            | Context::ShortFilm
            | Context::ShortFilmCameras
            | Context::Picture
            | Context::Fonts
            | Context::Controls
            | Context::UiScreens
            | Context::Script
            | Context::Feedback
            | Context::Console
            | Context::Assistant
            | Context::Game
            | Context::Form => Some(Context::Global),
        }
    }

    /// Whether `self` is `outer` or inside it.
    pub fn within(self, outer: Context) -> bool {
        let mut at = Some(self);
        while let Some(c) = at {
            if c == outer {
                return true;
            }
            at = c.parent();
        }
        false
    }

    /// This context and its ancestors, the nearest first.
    pub fn chain(self) -> Vec<Context> {
        let mut out = vec![self];
        while let Some(p) = out.last().and_then(|c| c.parent()) {
            out.push(p);
        }
        out
    }

    pub const fn id(self) -> &'static str {
        match self {
            Context::Global => "global",
            Context::Scene => "scene",
            Context::Viewport => "viewport",
            Context::Fog => "fog",
            Context::Outliner => "outliner",
            Context::MeshEdit => "mesh-edit",
            Context::TagData => "data",
            Context::Browser => "browser",
            Context::Home => "home",
            Context::Guide => "guide",
            Context::Games => "games",
            Context::Devices => "devices",
            Context::Vr => "vr",
            Context::VrLook => "vr-look",
            Context::VrWeapons => "vr-weapons",
            Context::VrControls => "vr-controls",
            Context::VrSpeed => "vr-speed",
            Context::Training => "training",
            Context::Playtest => "playtest",
            Context::Superbounce => "superbounce",
            Context::Profiler => "profiler",
            Context::Running => "running",
            Context::Settings => "settings",
            Context::Shortcuts => "shortcuts",
            Context::Cinematic => "cinematic",
            Context::Skybox => "skybox",
            Context::Sound => "sound",
            Context::Package => "package",
            Context::Versions => "versions",
            Context::ExportLevel => "export-level",
            Context::History => "history",
            Context::Maker => "make",
            Context::Extract => "extract",
            Context::Captures => "captures",
            Context::Film => "film",
            Context::Playlists => "playlists",
            Context::Campaigns => "campaigns",
            Context::Skulls => "skulls",
            Context::GameContent => "game-content",
            Context::LevelScripts => "scripts",
            Context::Voice => "voice",
            Context::Clip => "clip",
            Context::Lips => "lips",
            Context::Face => "face",
            Context::Mocap => "mocap",
            Context::ShortFilm => "short-film",
            Context::ShortFilmCameras => "short-film-cameras",
            Context::Picture => "picture",
            Context::Fonts => "fonts",
            Context::Controls => "controls",
            Context::UiScreens => "ui-screens",
            Context::Script => "script",
            Context::Feedback => "feedback",
            Context::Console => "console",
            Context::Assistant => "assistant",
            Context::Game => "game",
            Context::Form => "form",
        }
    }

    /// The cheat sheet's heading.
    pub const fn title(self) -> &'static str {
        match self {
            Context::Global => "Everywhere",
            Context::Scene => "Level",
            Context::Viewport => "Viewport (under the mouse or focused)",
            Context::Fog => "Fog tool (over the viewport)",
            Context::Outliner => "Scene list",
            Context::MeshEdit => "Edit mode",
            Context::TagData => "Tag data",
            Context::Browser => "Browser",
            Context::Home => "Home",
            Context::Guide => "Guide",
            Context::Games => "Games",
            Context::Devices => "Devices",
            Context::Vr => "VR",
            Context::VrLook => "VR · Look",
            Context::VrWeapons => "VR · Weapons",
            Context::VrControls => "VR · Controls",
            Context::VrSpeed => "VR · Speed",
            Context::Training => "Training",
            Context::Playtest => "Playtest",
            Context::Superbounce => "Superbounce",
            Context::Profiler => "Profiler",
            Context::Running => "Running game",
            Context::Settings => "Settings",
            Context::Shortcuts => "Keyboard shortcuts",
            Context::Cinematic => "Cinematic",
            Context::Skybox => "Skybox",
            Context::Sound => "Sound",
            Context::Package => "Package",
            Context::Versions => "Keep in Git",
            Context::ExportLevel => "Export level",
            Context::History => "History",
            Context::Maker => "Make",
            Context::Extract => "Extract",
            Context::Captures => "Captures",
            Context::Film => "Film",
            Context::Playlists => "Playlists",
            Context::Campaigns => "Campaigns",
            Context::Skulls => "Skulls",
            Context::GameContent => "Game content",
            Context::LevelScripts => "Level scripts",
            Context::Voice => "Voice",
            Context::Clip => "Clip",
            Context::Lips => "Lips",
            Context::Face => "My face",
            Context::Mocap => "Motion capture",
            Context::ShortFilm => "Short film",
            Context::ShortFilmCameras => "Short film's cameras",
            Context::Picture => "Picture",
            Context::Fonts => "Fonts",
            Context::Controls => "Cursors and buttons",
            Context::UiScreens => "Menus and HUD",
            Context::Script => "Script editor",
            Context::Feedback => "Problems, Output and Lightmaps",
            Context::Console => "Console",
            Context::Assistant => "Assistant",
            Context::Game => "Game panel",
            Context::Form => "A field being typed in",
        }
    }
}

/// A key with exactly these modifiers. `cmd` is Cmd on a Mac and Ctrl
/// elsewhere; `ctrl` is the Control key itself, where a row needs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    /// The key's name: a letter, a digit, `Enter`, `Delete`, `Backspace`,
    /// `Escape`, `Tab`, `Space`, `Home`, `End`, `Left`, `Right`, `Up`, `Down`,
    /// `PageUp`, `PageDown`, `F1`, `F2`, `F5` to `F9`, `F11`, `F12`, or one of
    /// `/ . ; [ ] = -`.
    pub key: &'static str,
    pub cmd: bool,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Chord {
    /// As the menus and tooltips write it: `Shift+Cmd+Z`.
    pub fn label(&self) -> String {
        let mut s = String::new();
        for (on, name) in [
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
            (self.cmd, "Cmd+"),
        ] {
            if on {
                s.push_str(name);
            }
        }
        s.push_str(match self.key {
            "Delete" => "Del",
            "Escape" => "Esc",
            key => key,
        });
        s
    }
}

const fn key(key: &'static str) -> Chord {
    Chord { key, cmd: false, ctrl: false, shift: false, alt: false }
}
const COMMAND_MODIFIER: &str = "Cmd";
const fn cmd(key: &'static str) -> Chord {
    Chord { key, cmd: true, ctrl: false, shift: false, alt: false }
}
const fn shift(key: &'static str) -> Chord {
    Chord { key, cmd: false, ctrl: false, shift: true, alt: false }
}
const fn shift_cmd(key: &'static str) -> Chord {
    Chord { key, cmd: true, ctrl: false, shift: true, alt: false }
}
const fn alt(key: &'static str) -> Chord {
    Chord { key, cmd: false, ctrl: false, shift: false, alt: true }
}
const fn shift_alt(key: &'static str) -> Chord {
    Chord { key, cmd: false, ctrl: false, shift: true, alt: true }
}
const fn alt_cmd(key: &'static str) -> Chord {
    Chord { key, cmd: true, ctrl: false, shift: false, alt: true }
}
const fn ctrl(key: &'static str) -> Chord {
    Chord { key, cmd: false, ctrl: true, shift: false, alt: false }
}
const fn shift_ctrl(key: &'static str) -> Chord {
    Chord { key, cmd: false, ctrl: true, shift: true, alt: false }
}

/// What the shell runs for a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Command {
    /// The command pane. Cmd+P opens the same one.
    CommandBar,
    CheatSheet,
    OpenSource,
    Save,
    ExportMap,
    Quit,
    Undo,
    Redo,
    Copy,
    Cut,
    Paste,
    Duplicate,
    Delete,
    /// Put every selected placement (or the encounter's spawn or firing
    /// position) on the surface below it.
    SnapToGround,
    /// Put the keyboard in the focused panel's search box.
    Find,
    /// Leave the innermost thing: a placing tool, edit mode, the
    /// selection, a followed tag.
    StepOut,
    /// Frame the selection.
    Frame,
    FrameAll,
    /// Take a tool of the World's strip (`App::press_world_tool`). Held, the
    /// key only lends it.
    Take(WorldTool),
    /// With Move, Rotate or Scale in hand: work along this axis of the
    /// selection from the keys (`viewport::modal`), 0 for X to 2 for Z.
    /// Z with any other tool turns the game's lighting off and on.
    Along(u8),
    LocalAxes,
    /// The pane docked nth, 1 the first (`ui::shell`, `app::panes::Place`).
    Pane(u8),
    /// Back to the page's document from any pane.
    Document,
    /// The next part of the page, or the one before: the document, then
    /// its panes.
    NextPart,
    PreviousPart,
    /// Every pane goes to the window's edge, or comes back.
    FoldPanes,
    /// The search of the pane at the left.
    SearchLeft,
    /// A menu row with no key of its own kind, by its id
    /// (`app::commands::catalogue`).
    Row(&'static str),
    /// The Home tab.
    Home,
    NavBack,
    NavForward,
    /// Peek the chip under the mouse (the bench in front's when none is):
    /// a card, the chain does not move.
    Peek,
    /// Back and forward along the chain (docs/apps/studio/frame.md, "Keys").
    ChainBack,
    ChainForward,
    /// The next or the previous page of the strip, wrapping, and Close
    /// page on the one in front: the catalogue's Go > Tabs commands.
    NextPage,
    PreviousPage,
    ClosePage,
    /// Close every other saved document (Go > Close others), and bring
    /// back the latest closed tag tab (Go > Reopen closed tab).
    CloseOthers,
    ReopenClosed,
    PreviewInGame,
    /// The World's Sky tool (View > Sky and weather).
    LightLens,
    /// What the running game says, over the level or not (View > Game text).
    GameText,
    /// Put the panes beside a tag away, or show them again
    /// (`App::frame.aside_folded`, the user's setting).
    ToggleAside,
    /// The tag page's tab by its place, 1 the first (its kind tab or Tag
    /// data, `frame::tag_tabs`).
    TagTab(u8),
    /// The previous or next row of the Scene list.
    RowUp,
    RowDown,
    /// The add menu at the cursor (Shift+A): a searchable list of what the
    /// level can hold, placed on the ground under the cursor.
    AddMenu,
    /// Duplicate the selection and grab the copies.
    DuplicateGrab,
    /// A tool of the World toolbar's More menu, by its id
    /// (`ui::toolbar::tool_id`): the keys More's rows show.
    Tool(&'static str),
}

/// Who answers the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Run {
    /// The shell, from the table.
    Shell(Command),
    /// The panel that owns the widget; the table lists it.
    Panel,
}

/// One row of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub chord: Chord,
    pub context: Context,
    pub run: Run,
    /// What it does, as the cheat sheet says it.
    pub label: &'static str,
    /// It hides a row of an outer context on purpose.
    pub over: bool,
    /// It works while the page's own text is typed in too ([`Typing::Document`]).
    pub typed: bool,
}

/// What has the keyboard's letters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typing {
    /// Nothing is typed in.
    No,
    /// A text field: a name, a search, a value. The keys are its own.
    Field,
    /// The text the page in front is there for: a script. The page's rows
    /// that say so work in it.
    Document,
}

const fn shell(chord: Chord, context: Context, command: Command, label: &'static str) -> Shortcut {
    Shortcut { chord, context, run: Run::Shell(command), label, over: false, typed: false }
}
const fn panel(chord: Chord, context: Context, label: &'static str) -> Shortcut {
    Shortcut { chord, context, run: Run::Panel, label, over: false, typed: false }
}
const fn over(row: Shortcut) -> Shortcut {
    Shortcut { over: true, ..row }
}
const fn typed(row: Shortcut) -> Shortcut {
    Shortcut { typed: true, ..row }
}

use Command as C;
use Context as X;

/// Every shortcut but the mesh keymap's ([`all`] adds those).
pub const TABLE: &[Shortcut] = &[
    // Everywhere.
    shell(cmd("K"), X::Global, C::CommandBar, "Command pane: go to anything, run any command"),
    shell(cmd("P"), X::Global, C::CommandBar, "Command pane"),
    shell(cmd("/"), X::Global, C::CheatSheet, "Keyboard shortcuts"),
    shell(key("F1"), X::Global, C::Row("guide"), "The guide"),
    shell(shift("F1"), X::Global, C::Row("ask-spark"), "Guilty Spark"),
    shell(cmd(","), X::Global, C::Row("settings"), "Settings"),
    shell(cmd("O"), X::Global, C::OpenSource, "Open a level, tag, package or recent level"),
    shell(cmd("N"), X::Global, C::Row("new-map"), "Choose what to create"),
    shell(cmd("S"), X::Global, C::Save, "Save the document in front"),
    shell(shift_cmd("S"), X::Global, C::Row("save-all"), "Save every document with unsaved work"),
    shell(shift_cmd("J"), X::Global, C::Row("assistant"), "The assistant, with the keyboard in its box"),
    shell(cmd("Q"), X::Global, C::Quit, "Quit"),
    shell(cmd("Z"), X::Global, C::Undo, "Undo"),
    shell(shift_cmd("Z"), X::Global, C::Redo, "Redo"),
    shell(cmd("Y"), X::Global, C::Redo, "Redo"),
    shell(cmd("F"), X::Global, C::Find, "Search the focused panel, else the page"),
    shell(cmd(";"), X::Global, C::SearchLeft, "Search the pane at the left"),
    panel(cmd("L"), X::Global, "Open the Library or return to the document"),
    shell(cmd("1"), X::Global, C::Home, "Home"),
    shell(cmd("Enter"), X::Global, C::PreviewInGame, "Preview in game"),
    shell(key("Space"), X::Global, C::Peek, "Peek the chip under the mouse"),
    shell(cmd("["), X::Global, C::ChainBack, "Back to what the editor showed before"),
    shell(cmd("]"), X::Global, C::ChainForward, "Forward again"),
    shell(shift_cmd("]"), X::Global, C::NextPage, "The next page of the strip"),
    shell(shift_cmd("["), X::Global, C::PreviousPage, "The page before"),
    shell(ctrl("Tab"), X::Global, C::NextPage, "The next page of the strip"),
    shell(shift_ctrl("Tab"), X::Global, C::PreviousPage, "The page before"),
    shell(alt("0"), X::Global, C::Document, "The document, from a pane"),
    shell(alt("1"), X::Global, C::Pane(1), "The first pane docked: the left, the right, below it, the bottom"),
    shell(alt("2"), X::Global, C::Pane(2), "The second pane docked"),
    shell(alt("3"), X::Global, C::Pane(3), "The third pane docked"),
    shell(alt("4"), X::Global, C::Pane(4), "The fourth pane docked"),
    shell(alt("F6"), X::Global, C::NextPart, "The next pane, then the document"),
    shell(shift_alt("F6"), X::Global, C::PreviousPart, "The pane before"),
    shell(key("F11"), X::Global, C::FoldPanes, "Fold every pane away, or bring them back"),
    panel(shift("I"), X::Global, crate::ui::kit::colour::dropper::KEYS),
    shell(shift_cmd("O"), X::Global, C::Row("maps"), "Open a level"),
    shell(alt_cmd("S"), X::Global, C::Row("scripts"), "The level's scripts"),
    shell(alt_cmd("C"), X::Global, C::Row("cinematics"), "The level's cinematics"),
    shell(alt_cmd("L"), X::Global, C::Row("lightmaps"), "The level's lightmaps"),
    shell(alt_cmd("R"), X::Global, C::Row("level-colours"), "Change the level's colours together"),
    shell(alt_cmd("I"), X::Global, C::Row("level-picture"), "The picture the game lists the level by"),
    shell(alt_cmd("K"), X::Global, C::Row("skybox"), "What is in the level's sky"),
    shell(alt_cmd("P"), X::Global, C::Row("profiler"), "The running game's frame times"),
    shell(cmd("B"), X::Global, C::Row("rebuild-game"), "Build the game from your source"),
    shell(cmd("F5"), X::Global, C::Row("play-from-here"), "Play from where the camera is"),
    shell(cmd("F12"), X::Global, C::Row("take-picture"), "Keep the running game's picture"),
    shell(cmd("W"), X::Global, C::ClosePage, "Close the page in front"),
    shell(alt_cmd("W"), X::Global, C::CloseOthers, "Close the other saved documents"),
    shell(shift_cmd("T"), X::Global, C::ReopenClosed, "Reopen the tag tab closed last"),
    shell(alt_cmd("0"), X::Global, C::ToggleAside, "Fold the tag page's side panel to its rail, or show it"),
    shell(alt_cmd("1"), X::Global, C::TagTab(1), "The tag page's first tab (its kind tab, else Tag data)"),
    shell(alt_cmd("2"), X::Global, C::TagTab(2), "The tag page's second tab"),
    shell(alt_cmd("3"), X::Global, C::TagTab(3), "The tag page's third tab"),
    shell(alt_cmd("4"), X::Global, C::TagTab(4), "The tag page's fourth tab"),
    shell(alt_cmd("5"), X::Global, C::TagTab(5), "The tag page's fifth tab"),
    panel(key("F5"), X::Global, "Play"),
    panel(shift("F5"), X::Global, "Stop the game"),
    panel(key("F6"), X::Global, "Pause or resume the game"),
    panel(shift("F6"), X::Global, "Resume the game with your character at the camera"),
    panel(cmd("R"), X::Global, "Open Run a job in Output"),
    // A level.
    shell(alt("Left"), X::Scene, C::NavBack, "Back"),
    shell(alt("Right"), X::Scene, C::NavForward, "Forward"),
    shell(cmd("C"), X::Scene, C::Copy, "Copy the selected placements"),
    shell(cmd("X"), X::Scene, C::Cut, "Cut the selected placements"),
    shell(cmd("V"), X::Scene, C::Paste, "Paste at the cursor"),
    shell(cmd("D"), X::Scene, C::Duplicate, "Duplicate the selection"),
    shell(key("Delete"), X::Scene, C::Delete, "Delete the selection"),
    shell(key("Backspace"), X::Scene, C::Delete, "Delete the selection"),
    shell(key("End"), X::Scene, C::SnapToGround, "Snap the selection to the ground"),
    shell(key("Escape"), X::Scene, C::StepOut, "Step out: the tool, edit mode, then the selection"),
    // The World's tools (docs/apps/studio/design/world.md, "Tools").
    shell(key("Q"), X::Scene, C::Take(T::Select), "Select"),
    shell(key("G"), X::Scene, C::Take(T::Move), "Move with the pointer: X, Y or Z, a number, Return keeps"),
    shell(key("R"), X::Scene, C::Take(T::Rotate), "Rotate with the pointer: X, Y or Z, degrees, Return keeps"),
    shell(key("S"), X::Scene, C::Take(T::Scale), "Scale with the pointer: X, Y or Z, a factor, Return keeps"),
    shell(shift("S"), X::Scene, C::Take(T::Slice), "Slice: a flat cut through what is selected, Return slices"),
    shell(shift("J"), X::Scene, C::Take(T::Join), "Join: what goes between two areas you drag over"),
    shell(key("A"), X::Scene, C::Take(T::Place), "Place"),
    shell(key("P"), X::Scene, C::Take(T::Path), "Path"),
    shell(key("V"), X::Scene, C::Take(T::Volume), "Volume"),
    shell(key("T"), X::Scene, C::Take(T::Ground), "Ground: raise, dig, smooth and cut the land"),
    shell(key("B"), X::Scene, C::Take(T::Paint), "Paint: rocks, plants, animals and what the ground is made of"),
    panel(key("["), X::Scene, "A smaller brush"),
    panel(key("]"), X::Scene, "A larger brush"),
    panel(shift("["), X::Scene, "A weaker brush"),
    panel(shift("]"), X::Scene, "A stronger brush"),
    panel(key("."), X::Scene, "Ground: another one of what you just made, from the next seed"),
    shell(key("W"), X::Scene, C::Take(T::Water), "Water"),
    shell(key("K"), X::Scene, C::Take(T::Sky), "Sky"),
    shell(key("M"), X::Scene, C::Take(T::Fog), "Fog and mist"),
    shell(key("L"), X::Scene, C::Take(T::Light), "Light"),
    shell(key("Tab"), X::Scene, C::Take(T::Geometry), "Geometry: the level's own surface"),
    shell(key("H"), X::Scene, C::Take(T::Building), "Building: whole buildings, made and pulled into shape"),
    shell(key("N"), X::Scene, C::Take(T::Squad), "Squad"),
    shell(key("E"), X::Scene, C::Take(T::Creature), "Creature: flocks and herds, and how they go about"),
    shell(key("J"), X::Scene, C::Take(T::Event), "Event"),
    shell(key("U"), X::Scene, C::Take(T::Sound), "Sound: one with a place of its own"),
    shell(key("D"), X::Scene, C::Take(T::Decal), "Decal: a mark on a wall or the ground"),
    shell(key("C"), X::Scene, C::Take(T::Camera), "Camera: the cameras the level has of its own"),
    shell(shift("R"), X::Scene, C::Take(T::Measure), "Measure: a ruler between two places"),
    shell(key("X"), X::Scene, C::Along(0), "After G, R or S: along X"),
    shell(key("Y"), X::Scene, C::Along(1), "After G, R or S: along Y"),
    shell(key("Z"), X::Scene, C::Along(2), "The game's lighting off and on. After G, R or S: along Z"),
    shell(alt("X"), X::Scene, C::LocalAxes, "Gizmo in local or world axes"),
    shell(key("F"), X::Scene, C::Frame, "Frame the selection"),
    shell(key("Home"), X::Scene, C::FrameAll, "Frame the level"),
    // The World toolbar's More menu: every row has its key, shown in it.
    shell(shift("F"), X::Scene, C::Tool("forge"), "Forge: edit the map as a variant"),
    shell(shift("B"), X::Scene, C::Tool("blockout"), "Block-out mode"),
    shell(alt("B"), X::Scene, C::Tool("brush"), "Block-out brush list"),
    shell(shift("C"), X::Scene, C::Tool("cut"), "Block-out cut brush"),
    shell(alt("P"), X::Scene, C::Tool("plan"), "Block-out plan tool"),
    shell(key("O"), X::Scene, C::Tool("objects"), "Select objects mode"),
    shell(shift("G"), X::Scene, C::Tool("geometry"), "Edit area geometry mode"),
    shell(shift("N"), X::Scene, C::Tool("snap"), "Snap and nudge settings"),
    shell(shift("O"), X::Scene, C::Tool("options"), "Precision settings"),
    shell(shift("P"), X::Scene, C::Tool("place"), "Place: show the pieces"),
    shell(shift("V"), X::Scene, C::Tool("volume"), "Draw a trigger volume"),
    shell(alt("V"), X::Scene, C::Tool("view"), "World: Show"),
    shell(alt("C"), X::Scene, C::Tool("camera"), "World: Perspective"),
    shell(alt("T"), X::Scene, C::GameText, "World: what the running game says is wrong"),
    shell(key("I"), X::Scene, C::Take(T::Inspect), "Inspect a face or object in the game"),
    shell(alt("G"), X::Scene, C::Tool("ground"), "Build AI ground"),
    shell(alt("L"), X::Scene, C::Tool("path"), "Path tool: repeat pieces along a curve"),
    shell(shift("L"), X::Scene, C::Tool("bsps"), "Choose a BSP or turn Follow me on or off"),
    shell(shift("M"), X::Scene, C::Tool("map-text"), "Add map text"),
    shell(shift_cmd("N"), X::Scene, C::Tool("new-tag"), "New level tag"),
    shell(shift_cmd("E"), X::Scene, C::ExportMap, "Export the map"),
    shell(shift_cmd("L"), X::Scene, C::LightLens, "The Sky tool"),
    // Under the mouse in the viewport (`ui::tool_options::nudge_keys`,
    // `ui::play`).
    panel(key("Left"), X::Viewport, "Nudge left"),
    panel(key("Right"), X::Viewport, "Nudge right"),
    panel(key("Up"), X::Viewport, "Nudge forward"),
    panel(key("Down"), X::Viewport, "Nudge back"),
    panel(key("PageUp"), X::Viewport, "Nudge up"),
    panel(key("PageDown"), X::Viewport, "Nudge down"),
    panel(shift("Left"), X::Viewport, "Turn left"),
    panel(shift("Right"), X::Viewport, "Turn right"),
    panel(shift("Up"), X::Viewport, "Pitch up"),
    panel(shift("Down"), X::Viewport, "Pitch down"),
    panel(shift("PageUp"), X::Viewport, "Roll right"),
    panel(shift("PageDown"), X::Viewport, "Roll left"),
    panel(shift("T"), X::Viewport, "Put the player under the cursor (a game running)"),
    // Blender-like editing (`viewport::modal`, `viewport::add_menu`).
    shell(shift("A"), X::Viewport, C::AddMenu, "Add menu at the cursor"),
    shell(shift("D"), X::Viewport, C::DuplicateGrab, "Duplicate the selection and grab it"),
    // Paint's and Water's tools, in the order of their bar
    // (`viewport::terrain_tool`, `viewport::pool_tool`).
    panel(key("1"), X::Viewport, "Paint: the bar's first tool, and Water's"),
    panel(key("2"), X::Viewport, "Paint: the bar's second tool, and Water's"),
    panel(key("3"), X::Viewport, "Paint: the bar's third tool, and Water's"),
    panel(key("4"), X::Viewport, "Paint: the bar's fourth tool, and Water's"),
    panel(key("5"), X::Viewport, "Paint: the bar's fifth tool, and Water's"),
    panel(key("6"), X::Viewport, "Paint: the bar's sixth tool"),
    // The Fog tool (`viewport::mist_tool`).
    over(panel(key("1"), X::Fog, "The level's air and mist")),
    over(panel(key("2"), X::Fog, "Mist in a box")),
    over(panel(key("3"), X::Fog, "Mist in a round")),
    over(panel(key("4"), X::Fog, "Mist in an outline")),
    over(panel(key("5"), X::Fog, "Fill a hollow with mist")),
    over(panel(key("B"), X::Fog, "Thicken mist with the brush")),
    over(panel(shift("B"), X::Fog, "Thin mist with the brush")),
    over(panel(key("["), X::Fog, "A smaller brush")),
    over(panel(key("]"), X::Fog, "A larger brush")),
    over(panel(key("Up"), X::Fog, "Raise the mist's ceiling")),
    over(panel(key("Down"), X::Fog, "Lower the mist's ceiling")),
    over(panel(shift("Up"), X::Fog, "Raise it ten times as far")),
    over(panel(shift("Down"), X::Fog, "Lower it ten times as far")),
    over(panel(key("K"), X::Fog, "Key what changed in the mist")),
    panel(key(","), X::Fog, "A quarter of an hour back"),
    over(panel(key("."), X::Fog, "A quarter of an hour on")),
    over(panel(key("H"), X::Fog, "Show only this mist, or all")),
    over(panel(key("G"), X::Fog, "The mist as the game has it, or all of it")),
    over(panel(shift("G"), X::Fog, "The level without fog, or with it")),
    panel(key("Enter"), X::Fog, "Close the outline"),
    // The Scene list.
    shell(key("Up"), X::Outliner, C::RowUp, "The placement above"),
    shell(key("Down"), X::Outliner, C::RowDown, "The placement below"),
    over(panel(key("Home"), X::Outliner, "First visible placement")),
    over(panel(key("End"), X::Outliner, "Last visible placement")),
    panel(key("PageUp"), X::Outliner, "A page of placements up"),
    panel(key("PageDown"), X::Outliner, "A page of placements down"),
    panel(shift("Up"), X::Outliner, "Extend to the placement above"),
    panel(shift("Down"), X::Outliner, "Extend to the placement below"),
    panel(cmd("A"), X::Outliner, "Select all visible placements"),
    shell(key("Enter"), X::Outliner, C::Frame, "Frame the selection"),
    // Edit mode: the keymap's own rows follow in `all`.
    over(panel(key("Tab"), X::MeshEdit, "Leave edit mode")),
    // The Geometry tool's (`viewport::bsp_whole`), in place of the level's.
    panel(key("4"), X::MeshEdit, "Select whole pieces"),
    over(panel(key("O"), X::MeshEdit, "Soft edit: a move draws along what is near")),
    over(panel(key("B"), X::MeshEdit, "Select with a box")),
    over(panel(key("C"), X::MeshEdit, "Select by painting over it")),
    over(panel(key("P"), X::MeshEdit, "Paint the texture under the pointer")),
    // A field panel.
    shell(cmd("C"), X::TagData, C::Copy, "Copy the selected field's value (a list: its elements), or the fields picked with Cmd-click and Shift-click"),
    shell(cmd("X"), X::TagData, C::Cut, "Cut the shown element of the selected list"),
    shell(cmd("V"), X::TagData, C::Paste, "Paste onto the selected field, or review pasting copied fields onto its element"),
    shell(cmd("D"), X::TagData, C::Duplicate, "Duplicate the shown element of the selected list"),
    panel(key("Escape"), X::TagData, "Cancel an edit or clear the row cursor"),
    panel(key("Up"), X::TagData, "Previous row or step up"),
    panel(key("Down"), X::TagData, "Next row or step down"),
    panel(key("Left"), X::TagData, "Fold, or go back along the row"),
    panel(key("Right"), X::TagData, "Unfold, or go along the row"),
    panel(key("Enter"), X::TagData, "Edit, commit or toggle a head"),
    over(panel(key("Space"), X::TagData, "Toggle a switch or play a sound")),
    panel(key("Tab"), X::TagData, "Edit the next row"),
    panel(shift("Tab"), X::TagData, "Edit the previous row"),
    panel(alt("Enter"), X::TagData, "Open the row menu"),
    panel(cmd("Backspace"), X::TagData, "Reset to saved"),
    panel(alt_cmd("Backspace"), X::TagData, "Reset to disc"),
    panel(alt_cmd("Up"), X::TagData, "Previous section"),
    panel(alt_cmd("Down"), X::TagData, "Next section"),
    panel(shift_cmd("B"), X::TagData, "Show the form or the bytes"),
    panel(cmd("J"), X::TagData, "Jump to a section or field"),
    panel(alt_cmd("E"), X::TagData, "What edits apply to: only here, this map or every map"),
    panel(cmd("G"), X::TagData, "Next hit"),
    panel(shift_cmd("G"), X::TagData, "Previous hit"),
    panel(shift("="), X::TagData, "Add an element"),
    panel(key("Backspace"), X::TagData, "Delete the element, or clear the reference"),
    panel(alt("Up"), X::TagData, "Move the element up"),
    panel(alt("Down"), X::TagData, "Open the list of entries"),
    panel(shift_alt("Down"), X::TagData, "Move the picked entries down"),
    panel(shift_alt("T"), X::TagData, "Show or hide the entry table"),
    panel(shift_alt("S"), X::TagData, "Sort the table by name"),
    panel(shift_alt("C"), X::TagData, "Copy every entry"),
    panel(shift_alt("V"), X::TagData, "Paste at the end"),
    panel(shift_alt("P"), X::TagData, "Paste over the current entry"),
    panel(shift_alt("O"), X::TagData, "Open the entry alone"),
    panel(shift_alt("B"), X::TagData, "Show the entry in Bytes"),
    panel(shift_alt("Delete"), X::TagData, "Delete all entries"),
    panel(shift("/"), X::TagData, "Every key"),
    // The Browser.
    shell(cmd("C"), X::Browser, C::Copy, "Copy the selected tag's path"),
    panel(key("Up"), X::Browser, "Previous Library row"),
    panel(key("Down"), X::Browser, "Next Library row"),
    panel(key("Right"), X::Browser, "Expand the row or go to its first part"),
    panel(key("Left"), X::Browser, "Fold the row or go to its parent"),
    panel(key("Enter"), X::Browser, "Open the selected object or tag"),
    panel(key("Escape"), X::Browser, "Clear the Library search"),
    panel(shift("F10"), X::Browser, "Open the Objects menu for this row"),
    // A field being typed in (Dear ImGui's own).
    panel(key("Tab"), X::Form, "The next field"),
    panel(shift("Tab"), X::Form, "The field before"),
    panel(key("Enter"), X::Form, "Keep what was typed"),
    panel(key("Escape"), X::Form, "Put the old value back"),
    panel(cmd("C"), X::Form, "Copy the text"),
    panel(cmd("X"), X::Form, "Cut the text"),
    panel(cmd("V"), X::Form, "Paste text"),
    panel(cmd("A"), X::Form, "Select all the text"),
    over(panel(cmd("Z"), X::Form, "Undo the typing")),
    // The Cinematic screen (`ui::screens::cinematic`). The kit's timeline
    // answers its own while it has the focus.
    over(panel(key("Space"), X::Cinematic, "Play it here, or stop")),
    over(panel(cmd("Enter"), X::Cinematic, "Play it in the game from here")),
    panel(key("C"), X::Cinematic, "A shot from here"),
    panel(key("T"), X::Cinematic, "A title here"),
    panel(key("1"), X::Cinematic, "See the shot"),
    panel(key("2"), X::Cinematic, "See the level"),
    panel(key("3"), X::Cinematic, "See both"),
    panel(key("PageUp"), X::Cinematic, "The shot before"),
    panel(key("PageDown"), X::Cinematic, "The shot after"),
    panel(key("Home"), X::Cinematic, "To the start"),
    panel(key("End"), X::Cinematic, "To the end"),
    panel(key("J"), X::Cinematic, "The key or edge before"),
    panel(key("L"), X::Cinematic, "The key or edge after"),
    panel(key("K"), X::Cinematic, "A key here on the picked track"),
    over(panel(cmd("B"), X::Cinematic, "Split what is picked here")),
    panel(key("M"), X::Cinematic, "Turn the picked track off or on"),
    panel(shift("M"), X::Cinematic, "A mark here"),
    panel(shift("L"), X::Cinematic, "Shape the mouth of the picked line or face"),
    panel(key("I"), X::Cinematic, "The part that repeats starts here"),
    panel(key("O"), X::Cinematic, "The part that repeats ends here"),
    panel(key("F"), X::Cinematic, "Show what is picked, or all of it"),
    panel(key("G"), X::Cinematic, "Draw the thirds and the safe areas, or not"),
    panel(cmd("D"), X::Cinematic, "Duplicate what is picked"),
    panel(key("Delete"), X::Cinematic, "Delete what is picked"),
    panel(key("Escape"), X::Cinematic, "Stop it in the game, or playing somebody there"),
    // The Skybox screen (`ui::screens::skybox`).
    panel(key("W"), X::Skybox, "Move"),
    panel(key("E"), X::Skybox, "Turn"),
    panel(key("R"), X::Skybox, "Size"),
    panel(key("Q"), X::Skybox, "Pick"),
    panel(key("Tab"), X::Skybox, "From the level, or from outside"),
    panel(key("F"), X::Skybox, "Look at what is picked"),
    panel(key("K"), X::Skybox, "A key at this hour on what is picked"),
    panel(key("H"), X::Skybox, "Hide what is picked, or show it"),
    panel(shift("H"), X::Skybox, "Show nothing else, or all again"),
    panel(key("["), X::Skybox, "Nearer"),
    panel(key("]"), X::Skybox, "Further"),
    panel(key(","), X::Skybox, "Back a quarter of an hour"),
    panel(key("."), X::Skybox, "On a quarter of an hour"),
    panel(key("Left"), X::Skybox, "What is picked half a degree left"),
    panel(key("Right"), X::Skybox, "What is picked half a degree right"),
    panel(key("Up"), X::Skybox, "What is picked half a degree up"),
    panel(key("Down"), X::Skybox, "What is picked half a degree down"),
    panel(shift("Left"), X::Skybox, "Five degrees left"),
    panel(shift("Right"), X::Skybox, "Five degrees right"),
    panel(shift("Up"), X::Skybox, "Five degrees up"),
    panel(shift("Down"), X::Skybox, "Five degrees down"),
    panel(key("A"), X::Skybox, "Add a piece from the Library"),
    over(panel(cmd("O"), X::Skybox, "Open one of the game's skies")),
    panel(cmd("C"), X::Skybox, "Copy what is picked"),
    panel(cmd("X"), X::Skybox, "Cut what is picked"),
    panel(cmd("V"), X::Skybox, "Paste before what is picked"),
    panel(cmd("D"), X::Skybox, "Duplicate what is picked"),
    panel(cmd("M"), X::Skybox, "To the other side of the sky"),
    panel(key("Delete"), X::Skybox, "Take what is picked out of the sky"),
    panel(key("Backspace"), X::Skybox, "Take what is picked out of the sky"),
    panel(key("Escape"), X::Skybox, "Put a drag back, or let go of what is picked"),
    // The Sound screen (`ui::screens::sound`). The kit's timeline answers
    // some of these while it has the keyboard, and the page the rest.
    over(panel(key("Space"), X::Sound, "Play it, or stop")),
    panel(shift("Space"), X::Sound, "Stop, and leave the playhead there"),
    panel(key("L"), X::Sound, "Repeat, or not"),
    panel(key("J"), X::Sound, "Hear the loop join, or stop"),
    panel(key("Left"), X::Sound, "The playhead or the picked clips earlier"),
    panel(key("Right"), X::Sound, "The playhead or the picked clips later"),
    panel(shift("Left"), X::Sound, "The end of the stretch earlier"),
    panel(shift("Right"), X::Sound, "The end of the stretch later"),
    panel(key("Home"), X::Sound, "To the start"),
    panel(key("End"), X::Sound, "To the end"),
    panel(key("I"), X::Sound, "The part that repeats starts here"),
    panel(key("O"), X::Sound, "The part that repeats ends here"),
    panel(cmd("A"), X::Sound, "Pick all of it"),
    panel(cmd("X"), X::Sound, "Cut what is picked"),
    panel(cmd("C"), X::Sound, "Copy what is picked"),
    panel(cmd("V"), X::Sound, "Paste at the playhead"),
    panel(cmd("D"), X::Sound, "Copy it after itself"),
    over(panel(cmd("B"), X::Sound, "Cut the clips at the playhead")),
    panel(key("Delete"), X::Sound, "Delete what is picked"),
    panel(shift("Delete"), X::Sound, "Leave silence there"),
    panel(key("K"), X::Sound, "Keep only the stretch"),
    panel(key("["), X::Sound, "Fade in"),
    panel(key("]"), X::Sound, "Fade out"),
    panel(key("X"), X::Sound, "Fade across"),
    panel(key("R"), X::Sound, "Reverse"),
    panel(shift("R"), X::Sound, "The microphone, then a take, then its end"),
    panel(key("N"), X::Sound, "Even out"),
    panel(key("V"), X::Sound, "Volume lines of clips, of tracks or none"),
    panel(key("P"), X::Sound, "A volume point at the playhead"),
    panel(key("G"), X::Sound, "The picked track's spectrogram, or its waveform"),
    panel(key("Up"), X::Sound, "One dB louder"),
    panel(key("Down"), X::Sound, "One dB quieter"),
    panel(alt("Up"), X::Sound, "The picked clips to the track above"),
    panel(alt("Down"), X::Sound, "The picked clips to the track below"),
    panel(key("M"), X::Sound, "Turn the picked track off or on"),
    panel(key("S"), X::Sound, "Play the picked track alone"),
    panel(key("T"), X::Sound, "A new track"),
    panel(cmd("I"), X::Sound, "Import a sound"),
    panel(key("F"), X::Sound, "Fit what is picked, or all of it"),
    panel(key("Escape"), X::Sound, "Stop, or pick nothing"),
    // Home (`ui::screens::home`).
    over(panel(cmd("N"), X::Home, "Make something new")),
    over(panel(cmd("O"), X::Home, "Open a level")),
    panel(key("Up"), X::Home, "The row above"),
    panel(key("Down"), X::Home, "The row below"),
    panel(key("Enter"), X::Home, "Open it where you left it"),
    panel(key("Delete"), X::Home, "Take it off the list"),
    panel(key("1"), X::Home, "Open the first of the list"),
    panel(key("2"), X::Home, "Open the second"),
    panel(key("3"), X::Home, "Open the third"),
    panel(key("4"), X::Home, "Open the fourth"),
    panel(key("5"), X::Home, "Open the fifth"),
    // The guide (`ui::screens::guide`).
    panel(shift("F10"), X::Settings, "Open the menu for the selected skill or server"),
    panel(key("Up"), X::Settings, "Previous section"),
    panel(key("Down"), X::Settings, "Next section"),
    panel(key("Left"), X::Settings, "Fold a section or move the picture divider left"),
    panel(key("Right"), X::Settings, "Expand a section or move the picture divider right"),
    panel(key("Enter"), X::Settings, "Open the section"),
    over(panel(key("Space"), X::Settings, "Toggle the selected option")),
    panel(key("Tab"), X::Shortcuts, "Reach Copy list, Reset all and the actions beside a key. Return uses the focused action"),
    panel(key("Enter"), X::Shortcuts, "Change the selected key, or take it from another command"),
    panel(key("Escape"), X::Shortcuts, "Cancel recording, or close the page"),
    panel(shift("F10"), X::Shortcuts, "Change, reset or copy shortcuts"),
    over(panel(cmd("Z"), X::Shortcuts, "Undo a shortcut change")),
    over(panel(shift_cmd("Z"), X::Shortcuts, "Redo a shortcut change")),
    over(panel(cmd("Y"), X::Shortcuts, "Redo a shortcut change")),
    panel(key("C"), X::Guide, "Copy the page"),
    panel(key("F"), X::Guide, "Fit the page"),
    panel(key("Left"), X::Guide, "The card before"),
    panel(key("Right"), X::Guide, "The card after"),
    panel(key("Up"), X::Guide, "The card over it"),
    panel(key("Down"), X::Guide, "The card under it"),
    panel(key("Enter"), X::Guide, "Try it"),
    over(panel(key("Space"), X::Guide, "Read its page")),
    panel(key("Escape"), X::Guide, "Back to Home"),
    // Games (`ui::screens::games`). The arrows are the levels' while one of
    // those is picked.
    over(panel(cmd("O"), X::Games, "Add a game")),
    panel(key("Up"), X::Games, "The game before, or the row of levels above"),
    panel(key("Down"), X::Games, "The game after, or the row of levels below"),
    panel(key("Right"), X::Games, "Go to its levels, or the next one"),
    panel(key("Left"), X::Games, "The level before, or back to the games"),
    panel(key("Enter"), X::Games, "The one thing the game needs next, or open the level"),
    panel(key("U"), X::Games, "Convert the game, or update it"),
    panel(key("S"), X::Games, "Start a level of your own from the one that is picked"),
    panel(key("R"), X::Games, "Try again what failed"),
    panel(key("N"), X::Games, "The next one that needs you"),
    panel(key("L"), X::Games, "The conversion's log"),
    panel(key("E"), X::Games, "Only what went wrong, in the log"),
    panel(key("D"), X::Games, "Delete converted levels of the game"),
    panel(key("Z"), X::Games, "Have deleted levels back"),
    panel(key("Delete"), X::Games, "Take the game off the list, or delete the level that is picked"),
    panel(key("Escape"), X::Games, "Back to the games, or show every one"),
    // The Devices screen (`ui::screens::devices`).
    panel(key("1"), X::Devices, "Select the first device"),
    panel(key("2"), X::Devices, "Select the second device"),
    panel(key("3"), X::Devices, "Select the third device"),
    panel(key("4"), X::Devices, "Select the fourth device"),
    panel(key("5"), X::Devices, "Select the fifth device"),
    panel(key("6"), X::Devices, "Select the sixth device"),
    panel(key("7"), X::Devices, "Select the seventh device"),
    panel(key("8"), X::Devices, "Select the eighth device"),
    panel(key("9"), X::Devices, "Select the ninth device"),
    panel(key("A"), X::Devices, "Add a device or go back to the selected device"),
    panel(key("R"), X::Devices, "Look for devices again"),
    panel(key("D"), X::Devices, "Show or hide device details"),
    panel(key("P"), X::Devices, "Play on the selected device"),
    panel(key("S"), X::Devices, "Stop the game or cancel the build on this device"),
    panel(key("K"), X::Devices, "Pause or resume the game on this device"),
    panel(key("."), X::Devices, "Advance the paused game on this device by one tick"),
    typed(panel(key("Enter"), X::Devices, "Use a valid team ID or submit a pairing code")),
    panel(cmd("C"), X::Devices, "Copy log lines, setup history or the current crash report"),
    panel(key("V"), X::Devices, "Switch between Game and Performance"),
    panel(key("Left"), X::Devices, "Previous sample on the focused chart"),
    panel(key("Right"), X::Devices, "Next sample on the focused chart"),
    panel(key("Escape"), X::Devices, "Follow the latest reading"),
    panel(shift("F10"), X::Devices, "Open the actions for a device, file, log line or crash report"),
    // The VR page and its active view (`ui::screens::vr`).
    panel(key("1"), X::Vr, "Look through the headset or the stand-in"),
    panel(key("2"), X::Vr, "Edit weapon holds"),
    panel(key("3"), X::Vr, "Edit controller buttons"),
    panel(key("4"), X::Vr, "Inspect frame times and comfort settings"),
    panel(key("D"), X::Vr, "Open the headset in Devices"),
    panel(key("Z"), X::Vr, "Open Headset in Controls to set the cursor size"),
    panel(key("S"), X::Vr, "Start a VR test"),
    panel(key("V"), X::Vr, "Start or stop streaming to the headset"),
    panel(key("L"), X::Vr, "Start or stop listening for a controller button"),
    panel(key("M"), X::Vr, "Start or stop measuring with a stand-in"),
    panel(key("F12"), X::Vr, "Save a wide shot"),
    panel(key("Escape"), X::Vr, "Cancel assignment, stop movement or clear selection"),
    panel(key("E"), X::VrLook, "Next picture source"),
    panel(key("N"), X::VrLook, "Cycle through play, menu and cutscene"),
    panel(key("O"), X::VrLook, "Show one eye or both"),
    panel(key("H"), X::VrLook, "Show or hide the HUD"),
    panel(key("J"), X::VrLook, "Sit or stand"),
    panel(key("C"), X::VrLook, "Centre the stand-in"),
    panel(key("R"), X::VrLook, "Reset both hands"),
    panel(key("U"), X::VrLook, "Stand where the World looks"),
    panel(key("Up"), X::VrLook, "Walk forwards"),
    panel(key("Down"), X::VrLook, "Walk backwards"),
    panel(key("Left"), X::VrLook, "Turn left"),
    panel(key("Right"), X::VrLook, "Turn right"),
    panel(shift("Left"), X::VrLook, "Step left"),
    panel(shift("Right"), X::VrLook, "Step right"),
    panel(key("W"), X::VrWeapons, "Next weapon"),
    typed(panel(key("Enter"), X::VrWeapons, "Open a weapon or choose the first search result")),
    panel(shift("F10"), X::VrWeapons, "Open the actions for a weapon without a hold"),
    panel(key("P"), X::VrWeapons, "Next point"),
    panel(key("T"), X::VrWeapons, "Next hold"),
    panel(key("O"), X::VrWeapons, "Next viewpoint"),
    panel(key("R"), X::VrWeapons, "Next movement"),
    panel(key("G"), X::VrWeapons, "Give the weapon to the player"),
    panel(key("B"), X::VrWeapons, "Switch between reach settings A and B"),
    panel(key("H"), X::VrWeapons, "Start or stop fitting in the headset"),
    panel(key("F"), X::VrWeapons, "Fit the whole weapon in view"),
    panel(key("K"), X::VrWeapons, "Show or hide the stand-in’s hands"),
    panel(key("Y"), X::VrWeapons, "In Grip, cycle through side, top and orbit"),
    panel(key("X"), X::VrWeapons, "In Grip, switch between moving and rotating"),
    panel(key("Q"), X::VrWeapons, "Reset the stand-in’s hands"),
    panel(key("I"), X::VrWeapons, "Show or hide the stand-in’s HUD"),
    panel(key("J"), X::VrWeapons, "Sit or stand"),
    panel(key("N"), X::VrWeapons, "Cycle through play, menu and cutscene"),
    panel(key("U"), X::VrWeapons, "Stand where the World looks"),
    panel(key("C"), X::VrWeapons, "Centre the stand-in or copy the focused grip to similar weapons"),
    panel(key("Left"), X::VrWeapons, "Move the point back 0.5 cm or turn left in the stand-in"),
    panel(key("Right"), X::VrWeapons, "Move the point forwards 0.5 cm or turn right in the stand-in"),
    panel(key("Up"), X::VrWeapons, "Raise the point 0.5 cm or walk forwards in the stand-in"),
    panel(key("Down"), X::VrWeapons, "Lower the point 0.5 cm or walk backwards in the stand-in"),
    panel(key("PageUp"), X::VrWeapons, "Move the point left 0.5 cm"),
    panel(key("PageDown"), X::VrWeapons, "Move the point right 0.5 cm"),
    panel(shift("Left"), X::VrWeapons, "Move the point back 0.1 cm or step left in the stand-in"),
    panel(shift("Right"), X::VrWeapons, "Move the point forwards 0.1 cm or step right in the stand-in"),
    panel(shift("Up"), X::VrWeapons, "Raise the point 0.1 cm"),
    panel(shift("Down"), X::VrWeapons, "Lower the point 0.1 cm"),
    panel(shift("PageUp"), X::VrWeapons, "Move the point left 0.1 cm"),
    panel(shift("PageDown"), X::VrWeapons, "Move the point right 0.1 cm"),
    panel(key("X"), X::VrControls, "Cycle through on foot, in a vehicle and dual wielding"),
    panel(key("Enter"), X::VrControls, "Listen for a button for the focused action"),
    panel(shift("F10"), X::VrControls, "Open the menu for the focused action"),
    panel(key("Delete"), X::VrControls, "Restore the focused action’s button"),
    panel(key("Backspace"), X::VrControls, "Restore the focused action’s button"),
    panel(key("H"), X::VrSpeed, "Hold or resume live readings"),
    panel(key("Y"), X::VrSpeed, "Undo keeping, renaming or deleting a measurement"),
    panel(key("K"), X::VrSpeed, "Keep the live frames as a measurement"),
    panel(key("A"), X::VrSpeed, "Compare with the latest other measurement or stop comparing"),
    panel(key("T"), X::VrSpeed, "Start or stop comparing current and saved settings"),
    panel(key("Left"), X::VrSpeed, "Previous frame"),
    panel(key("Right"), X::VrSpeed, "Next frame"),
    panel(key("Home"), X::VrSpeed, "First frame"),
    panel(key("End"), X::VrSpeed, "Last frame"),
    panel(key(","), X::VrSpeed, "Previous late picture"),
    panel(key("."), X::VrSpeed, "Next late picture"),
    panel(shift("F10"), X::VrSpeed, "Open the menu for the focused measurement or late frame"),
    panel(key("F2"), X::VrSpeed, "Rename the focused measurement"),
    panel(key("Delete"), X::VrSpeed, "Delete the focused measurement"),
    panel(key("Backspace"), X::VrSpeed, "Delete the focused measurement"),
    // Bots and training (`ui::screens::training`).
    panel(key("P"), X::Training, "Start, pause or resume training"),
    panel(key("X"), X::Training, "Stop training at the last finished step"),
    panel(key("N"), X::Training, "Start a new run with the settings in Setup"),
    panel(key("C"), X::Training, "Put the selected step in a test slot"),
    panel(key("B"), X::Training, "Play or stop the test match"),
    panel(key("W"), X::Training, "Watch a round from the selected step’s best try"),
    panel(key("G"), X::Training, "Put the selected bot in the running game"),
    panel(key("K"), X::Training, "Focus Name in Numbers"),
    typed(panel(key("Enter"), X::Training, "Keep the selected step’s bot when editing Name")),
    panel(key("Y"), X::Training, "Undo the last Keep or Setup change"),
    panel(key("Left"), X::Training, "Previous step on the graph"),
    panel(key("Right"), X::Training, "Next step on the graph"),
    panel(key("Up"), X::Training, "Select the step above in the table"),
    panel(key("Down"), X::Training, "Select the step below in the table"),
    panel(key("Home"), X::Training, "First step"),
    panel(key("End"), X::Training, "Latest finished step"),
    panel(key("Escape"), X::Training, "Follow the latest step"),
    panel(shift("F10"), X::Training, "Open the menu for the focused run, step or kept bot"),
    panel(key("P"), X::Playtest, "Play test matches on the open level"),
    panel(key("X"), X::Playtest, "Stop the test matches"),
    panel(key("W"), X::Playtest, "Show match results in the World"),
    panel(key("P"), X::Superbounce, "Try the level’s superbounce spots"),
    panel(key("X"), X::Superbounce, "Stop trying spots"),
    panel(key("K"), X::Superbounce, "Save which spots worked and which failed"),
    over(panel(key("Space"), X::Superbounce, "Play or pause the best flight")),
    // The Running game screen (`ui::screens::running`).
    panel(key("1"), X::Running, "Show objects"),
    panel(key("2"), X::Running, "Show drawing passes"),
    panel(key("3"), X::Running, "Open the Session pane"),
    panel(key("H"), X::Running, "Hold or resume live readings"),
    panel(key("F"), X::Running, "Find objects by kind or tag name"),
    panel(key(","), X::Running, "Previous page of objects"),
    panel(key("."), X::Running, "Next page of objects"),
    panel(key("Up"), X::Running, "Previous object or drawing pass"),
    panel(key("Down"), X::Running, "Next object or drawing pass"),
    panel(key("J"), X::Running, "Show the selected object in the World"),
    panel(key("T"), X::Running, "Open the selected object’s tag"),
    panel(key("C"), X::Running, "Copy the selected object or pass ID"),
    panel(key("O"), X::Running, "Leave out the selected pass or draw it again"),
    panel(key("S"), X::Running, "Draw the selected pass alone or draw all passes"),
    panel(key("R"), X::Running, "Draw all passes again"),
    panel(key("Y"), X::Running, "Undo the last change to drawing passes"),
    panel(key("Enter"), X::Running, "Show the focused object in the World or switch the focused pass on or off"),
    panel(shift("F10"), X::Running, "Open the actions for an object or drawing pass"),
    panel(key("Escape"), X::Running, "Clear the selection"),
    // The Profiler screen (`ui::screens::profiler`).
    panel(key("Y"), X::Profiler, "Undo the last recording edit while Recordings has focus"),
    panel(key("Enter"), X::Profiler, "Open the focused recording or a cost’s longest frame"),
    panel(key("R"), X::Profiler, "Start recording or stop and keep the recording"),
    panel(key("S"), X::Profiler, "Turn function sampling on or off for the next recording"),
    panel(key("H"), X::Profiler, "Hold or resume live readings"),
    panel(key("K"), X::Profiler, "Keep the last 30 seconds"),
    panel(key("O"), X::Profiler, "Open a recording, frame table or trace"),
    panel(key("G"), X::Profiler, "Mark or unmark the last good recording for this level"),
    panel(key("A"), X::Profiler, "Compare with the last good recording or stop comparing"),
    panel(key("L"), X::Profiler, "Change the frame time budget"),
    panel(key("1"), X::Profiler, "Show frame times"),
    panel(key("2"), X::Profiler, "Show drawing passes"),
    panel(key("3"), X::Profiler, "Show memory use"),
    panel(key("D"), X::Profiler, "Ask the game for the next frame’s drawing passes"),
    panel(key("C"), X::Profiler, "Change how costs are grouped"),
    panel(key("J"), X::Profiler, "Go to the first object listed in this frame’s calls"),
    panel(key("Left"), X::Profiler, "Previous frame"),
    panel(key("Right"), X::Profiler, "Next frame"),
    panel(key("Home"), X::Profiler, "First frame"),
    panel(key("End"), X::Profiler, "Last frame"),
    panel(key(","), X::Profiler, "Previous hitch"),
    panel(key("."), X::Profiler, "Next hitch"),
    panel(key("Escape"), X::Profiler, "Clear the frame selection, then return to the live game"),
    panel(shift("F10"), X::Profiler, "Open the actions for a recording or cost"),
    panel(key("F2"), X::Profiler, "Rename the focused recording"),
    panel(key("Delete"), X::Profiler, "Delete the focused recording or remove an external file from the list"),
    panel(key("Backspace"), X::Profiler, "Delete the focused recording or remove an external file from the list"),
    // The Package screen (`ui::screens::package`).
    over(panel(cmd("Enter"), X::Package, "Send the package to a game")),
    panel(key("5"), X::Package, "Review sharing on Live"),
    panel(key("U"), X::Package, "Undo an edit in AI notes"),
    panel(key("G"), X::Package, "Next kind of change"),
    panel(key("T"), X::Package, "Switch between the model and the texture"),
    panel(key("="), X::Package, "Zoom in on the comparison"),
    panel(key("-"), X::Package, "Zoom out of the comparison"),
    panel(key("0"), X::Package, "Fit both pictures"),
    panel(key("B"), X::Package, "Cycle between line, side by side and blink"),
    panel(key("L"), X::Package, "Switch between pictures and a list"),
    panel(key("4"), X::Package, "What the package is made of"),
    panel(key("Up"), X::Package, "The change above"),
    panel(key("Down"), X::Package, "The change below"),
    panel(key("Left"), X::Package, "The card before, or the line between before and after"),
    panel(key("Right"), X::Package, "The card after, or the line between before and after"),
    panel(shift("Up"), X::Package, "Pick up to the change above"),
    panel(shift("Down"), X::Package, "Pick down to the change below"),
    panel(cmd("A"), X::Package, "Pick every change shown"),
    panel(key("Enter"), X::Package, "Open the change or move the dropped selection"),
    panel(key("M"), X::Package, "Move the changes picked to another package"),
    panel(key("O"), X::Package, "Turn the changes picked on or off"),
    over(panel(key("Delete"), X::Package, "Take the changes or the item picked out")),
    panel(key("Escape"), X::Package, "Pick no change or cancel a drop"),
    panel(key("1"), X::Package, "What the package changes"),
    panel(key("2"), X::Package, "The package's history"),
    panel(key("3"), X::Package, "The levels the package reaches"),
    panel(alt("Up"), X::Package, "Load the package earlier"),
    panel(alt("Down"), X::Package, "Load the package later"),
    // Both targets use the same dialog.
    panel(key("Tab"), X::ExportLevel, "The next export control"),
    panel(shift("Tab"), X::ExportLevel, "The previous export control"),
    panel(key("Left"), X::ExportLevel, "Choose this game or fold a checklist group"),
    panel(key("Right"), X::ExportLevel, "Choose Original Xbox or open a checklist group"),
    over(panel(key("Space"), X::ExportLevel, "Switch target, toggle a group or press the focused button")),
    panel(key("Enter"), X::ExportLevel, "Choose where to save or show what has to change"),
    panel(key("Escape"), X::ExportLevel, "Leave Export without saving"),
    // The package's repository dialog.
    panel(key("Up"), X::Versions, "The file above"),
    panel(key("Down"), X::Versions, "The file below"),
    panel(key("S"), X::Versions, "Put the file in the next commit, or take it out"),
    panel(key("A"), X::Versions, "Put every file in the next commit"),
    panel(key("C"), X::Versions, "Write the message"),
    over(panel(cmd("Enter"), X::Versions, "Commit")),
    panel(key("Delete"), X::Versions, "Put the file back as it was"),
    panel(key("B"), X::Versions, "Make a branch"),
    panel(key("R"), X::Versions, "Read the project's folder again"),
    // The History screen (`ui::screens::history`).
    panel(key("Up"), X::History, "The entry above"),
    panel(key("Down"), X::History, "The entry below"),
    panel(key("Left"), X::History, "See more of how it is"),
    panel(key("Right"), X::History, "See more of how it was"),
    panel(key("="), X::History, "Zoom in on the picture"),
    panel(key("-"), X::History, "Zoom out of the picture"),
    panel(key("0"), X::History, "Fit the picture"),
    panel(key("1"), X::History, "Before and after, with a line to drag"),
    panel(key("2"), X::History, "Before and after, side by side"),
    panel(key("3"), X::History, "Before and after, one after the other"),
    panel(key("K"), X::History, "Keep what waits, or save what is not saved"),
    panel(key("Delete"), X::History, "Undo the entry, or discard what waits or a save point"),
    panel(key("T"), X::History, "Look at everything as it was then, or as it is"),
    panel(key("Escape"), X::History, "Back to now"),
    panel(key("S"), X::History, "Make a save point"),
    panel(key("F2"), X::History, "Give the entry other words"),
    panel(key("/"), X::History, "Find in History"),
    panel(key("O"), X::History, "Open what the entry changed"),
    // The Make page (`ui::screens::maker`).
    panel(key("1"), X::Maker, "Like another or From references"),
    panel(key("2"), X::Maker, "A picture or a sound from code"),
    panel(key("3"), X::Maker, "Preview a picture from a file"),
    over(panel(cmd("Enter"), X::Maker, "Make them, or run the script")),
    panel(cmd("V"), X::Maker, "Paste a reference picture"),
    panel(key("Enter"), X::Maker, "Choose a kind or use the focused picture or control"),
    panel(key("Delete"), X::Maker, "Remove the focused reference picture"),
    panel(shift("F10"), X::Maker, "Open a reference picture's menu"),
    over(panel(key("Space"), X::Maker, "Hold to see the picture before the change")),
    panel(key("Escape"), X::Maker, "Return to the whole picture"),
    panel(key("F"), X::Maker, "Switch between the model and the flat picture"),
    panel(key("M"), X::Maker, "Use the picked result as a reference"),
    panel(key("X"), X::Maker, "Stop making pictures"),
    panel(key("Tab"), X::Maker, "Reach picture parts, references, destination and program"),
    panel(key("Up"), X::Maker, "Previous kind or turn the model up"),
    panel(key("Down"), X::Maker, "Next kind or turn the model down"),
    panel(key("="), X::Maker, "Zoom in"),
    panel(key("-"), X::Maker, "Zoom out"),
    panel(key("Left"), X::Maker, "The picture before"),
    panel(key("Right"), X::Maker, "The picture after"),
    panel(key("K"), X::Maker, "Keep what was made"),
    panel(key("O"), X::Maker, "Open what was made"),
    panel(key("R"), X::Maker, "Compare again, or have the assistant write it"),
    panel(key("1"), X::Extract, "See the picked tags"),
    panel(key("2"), X::Extract, "See the files written"),
    panel(key("F"), X::Extract, "Find a tag to extract"),
    panel(key("K"), X::Extract, "Next kind of tag"),
    panel(key("A"), X::Extract, "Pick the tags shown"),
    panel(key("X"), X::Extract, "Clear the picked tags"),
    over(panel(key("Space"), X::Extract, "Pick or release this tag")),
    panel(key("Up"), X::Extract, "Previous tag"),
    panel(key("Down"), X::Extract, "Next tag"),
    panel(shift("Space"), X::Extract, "Pick the range to this tag"),
    panel(key("Home"), X::Extract, "First visible tag"),
    panel(key("End"), X::Extract, "Last visible tag"),
    panel(key("PageUp"), X::Extract, "A page of tags up"),
    panel(key("PageDown"), X::Extract, "A page of tags down"),
    panel(key("Delete"), X::Extract, "Remove this tag from Picked"),
    panel(key("E"), X::Extract, "Extract the picked tags"),
    panel(key("O"), X::Extract, "Choose the destination"),
    panel(key("R"), X::Extract, "Show the folder for this view"),
    // The Captures screen (`ui::screens::captures`): the library, and a
    // screenshot that is open.
    panel(key("B"), X::Captures, "Back to all captures"),
    panel(key("B"), X::Film, "Back to all captures"),
    panel(key("Left"), X::Captures, "The capture before"),
    panel(key("Right"), X::Captures, "The capture after"),
    panel(key("Up"), X::Captures, "The row of captures above"),
    panel(key("Down"), X::Captures, "The row of captures below"),
    panel(key("Enter"), X::Captures, "Open the capture picked"),
    panel(cmd("A"), X::Captures, "Pick every capture shown"),
    panel(key("Delete"), X::Captures, "Delete the captures picked"),
    panel(key("Escape"), X::Captures, "Pick nothing"),
    panel(key("F"), X::Captures, "The whole picture in sight"),
    panel(key("0"), X::Captures, "The picture at its own size"),
    panel(key("="), X::Captures, "Nearer the picture"),
    panel(key("-"), X::Captures, "Farther from the picture"),
    // A film that is open. The kit's timeline answers some of them itself
    // while it has the focus.
    over(panel(key("Space"), X::Film, "Play the film, or pause it")),
    panel(key("Left"), X::Film, "Back 10 seconds"),
    panel(key("Right"), X::Film, "On 10 seconds"),
    panel(key(","), X::Film, "A tick back"),
    panel(key("."), X::Film, "A tick on"),
    panel(key("Home"), X::Film, "To the start of the film"),
    panel(key("End"), X::Film, "To the end of the film"),
    panel(key("-"), X::Film, "Play it slower"),
    panel(key("="), X::Film, "Play it faster"),
    panel(key("I"), X::Film, "A clip starts here"),
    panel(key("O"), X::Film, "The clip ends here"),
    panel(key("T"), X::Film, "Stop the film"),
    panel(key("X"), X::Film, "Clear the clip marks"),
    panel(key("C"), X::Film, "Save the clip that is marked"),
    panel(key("P"), X::Film, "Take a picture of the film"),
    panel(key("1"), X::Film, "Go where you like in the film"),
    panel(key("2"), X::Film, "Follow a player"),
    panel(key("3"), X::Film, "See what a player sees"),
    panel(key("F"), X::Film, "Show the clip picked, or the whole film"),
    panel(key("Delete"), X::Film, "Delete the clip picked"),
    panel(key("F"), X::GameContent, "Fit the preview"),
    panel(key("Left"), X::GameContent, "Turn the preview left"),
    panel(key("Right"), X::GameContent, "Turn the preview right"),
    panel(key("Up"), X::GameContent, "Tilt the preview up or pick the previous object"),
    panel(key("Down"), X::GameContent, "Tilt the preview down or pick the next object"),
    panel(key("="), X::GameContent, "Zoom in"),
    panel(key("-"), X::GameContent, "Zoom out"),
    panel(key("Enter"), X::GameContent, "Open the focused item or cycle placements in the preview"),
    panel(key("L"), X::GameContent, "Toggle model lighting"),
    panel(shift("L"), X::GameContent, "Cycle model lights"),
    // The Playlists screen (`ui::screens::playlists`).
    panel(key("Enter"), X::Playlists, "Open the selected change or use the focused command"),
    panel(key("Left"), X::Playlists, "Reduce the weight by one"),
    panel(key("Right"), X::Playlists, "Increase the weight by one"),
    panel(shift("Left"), X::Playlists, "Reduce the weight by ten"),
    panel(shift("Right"), X::Playlists, "Increase the weight by ten"),
    panel(key("F2"), X::Playlists, "Rename the playlist"),
    panel(key("N"), X::Playlists, "Add a map"),
    panel(key("L"), X::Playlists, "Another level for the map picked"),
    panel(key("G"), X::Playlists, "Another game type for the map picked"),
    panel(cmd("D"), X::Playlists, "Copy the map after itself"),
    panel(alt("Up"), X::Playlists, "Move the map up"),
    panel(alt("Down"), X::Playlists, "Move the map down"),
    panel(key("Delete"), X::Playlists, "Take the map out"),
    // The assistant (`ui::screens::assistant`).
    panel(key("Tab"), X::Assistant, "Reach attachments, scope, changes, pictures, connections and settings. Return opens the focused control"),
    typed(panel(key("Enter"), X::Assistant, "Send what is written")),
    typed(panel(shift("Enter"), X::Assistant, "A new line in the box")),
    typed(panel(cmd("."), X::Assistant, "Stop the answer")),
    over(panel(key("Space"), X::Skulls, "Add or remove the picked skull")),
    panel(key("Enter"), X::Skulls, "Pick a skull or open a saved set"),
    panel(cmd("D"), X::Skulls, "Duplicate the skull set"),
    panel(key("N"), X::Skulls, "Start an empty skull set"),
    panel(key("Left"), X::Skulls, "Previous skull"),
    panel(key("Right"), X::Skulls, "Next skull"),
    panel(key("Up"), X::Skulls, "Skull above"),
    panel(key("Down"), X::Skulls, "Skull below"),
    // The Campaigns page (`ui::screens::setup::campaign`).
    panel(key("N"), X::Campaigns, "Add a mission"),
    panel(key("Enter"), X::Campaigns, "Add the first available level in the search"),
    panel(key("Escape"), X::Campaigns, "Clear the level search"),
    panel(alt("Up"), X::Campaigns, "Move the mission up"),
    panel(alt("Down"), X::Campaigns, "Move the mission down"),
    panel(key("Delete"), X::Campaigns, "Take the mission out"),
    over(panel(key("Space"), X::Voice, "Play what is picked, or stop")),
    panel(key("Enter"), X::Voice, "Keep the take, open the line, or tick it"),
    over(panel(cmd("Enter"), X::Voice, "Say the line")),
    panel(key("Left"), X::Voice, "The take before"),
    panel(key("Right"), X::Voice, "The take after"),
    panel(key("Up"), X::Voice, "The line above"),
    panel(key("Down"), X::Voice, "The line below"),
    panel(key("A"), X::Voice, "Say the take again"),
    panel(key("C"), X::Voice, "Hear it beside a real line"),
    panel(key("N"), X::Voice, "Start another line"),
    panel(key("1"), X::Voice, "Show the lines"),
    panel(key("2"), X::Voice, "Show the steps that set it up"),
    panel(key("3"), X::Voice, "Show how it is taught"),
    panel(key("Delete"), X::Voice, "Remove the picked line"),
    panel(key("Escape"), X::Voice, "Stop the takes, or what plays"),
    // The Clip screen (`ui::screens::clip`). The kit's timeline answers
    // some of these while it has the keyboard, and the page the rest.
    over(panel(key("Space"), X::Clip, "Play it here, or stop")),
    panel(key("Home"), X::Clip, "To the start"),
    panel(key("End"), X::Clip, "To the end"),
    panel(key(","), X::Clip, "A frame back"),
    panel(key("."), X::Clip, "A frame on"),
    panel(key("J"), X::Clip, "The frame with a key before"),
    panel(key("L"), X::Clip, "The frame with a key after"),
    panel(key("I"), X::Clip, "The part that repeats starts here"),
    panel(key("O"), X::Clip, "The part that repeats ends here"),
    panel(key("K"), X::Clip, "Key what is picked here, or the whole body"),
    panel(key("A"), X::Clip, "Key as I go, or not"),
    panel(shift("K"), X::Clip, "What the game does at this frame"),
    panel(key("Q"), X::Clip, "Pick bones and change nothing"),
    panel(key("G"), X::Clip, "Move the bone picked with the pointer: X, Y or Z, a number, Return keeps"),
    panel(key("R"), X::Clip, "Turn the bone picked with the pointer: X, Y or Z, degrees, Return keeps"),
    panel(key("S"), X::Clip, "Size the bone picked with the pointer: a factor, Return keeps"),
    panel(key("X"), X::Clip, "After G or R: along X"),
    panel(key("Y"), X::Clip, "After G or R: along Y"),
    panel(key("C"), X::Clip, "Move a hand or a foot with its limb, or alone"),
    panel(key("H"), X::Clip, "Show his bones, or not"),
    panel(key("Z"), X::Clip, "The light on, or his plain colours. After G or R: along Z"),
    panel(shift("Z"), X::Clip, "The next light"),
    panel(key("T"), X::Clip, "What moves in his materials runs, or stops"),
    panel(shift("T"), X::Clip, "An eighth further through what moves in his materials"),
    panel(key("M"), X::Clip, "Mirror what is picked, or the whole clip"),
    panel(cmd("C"), X::Clip, "Copy the keys picked, or those here"),
    panel(cmd("V"), X::Clip, "Put the copied keys here"),
    panel(shift_cmd("V"), X::Clip, "Put the copied keys on the other side"),
    panel(cmd("D"), X::Clip, "Duplicate what is picked"),
    panel(key("Delete"), X::Clip, "Delete what is picked"),
    panel(cmd("Down"), X::Clip, "His bones"),
    panel(cmd("Up"), X::Clip, "His clips"),
    panel(key("1"), X::Clip, "Seen from the front"),
    panel(key("2"), X::Clip, "Seen from the side"),
    panel(key("3"), X::Clip, "Seen from between the two"),
    panel(key("4"), X::Clip, "Seen from the back"),
    panel(key("0"), X::Clip, "Seen as it was at first"),
    panel(key("F"), X::Clip, "Show what is picked, or all of it"),
    panel(key("Up"), X::Clip, "The bone it hangs from, or the picked keys higher"),
    panel(key("Down"), X::Clip, "A bone that hangs from it, or the picked keys lower"),
    panel(key("Left"), X::Clip, "The bone beside it, or the picked keys earlier"),
    panel(key("Right"), X::Clip, "The bone on its other side, or the picked keys later"),
    panel(key("Escape"), X::Clip, "Let go of the keys picked, then the bones"),
    // The Lips screen (`ui::screens::lips`). The kit's timeline answers
    // some of these while it has the keyboard, and the page the rest.
    panel(key("1"), X::Lips, "The sound itself"),
    panel(key("2"), X::Lips, "The mouth that says it, from its wave"),
    over(panel(key("Space"), X::Lips, "Play it here, or stop")),
    panel(key("Home"), X::Lips, "To the start"),
    panel(key("End"), X::Lips, "To the end"),
    panel(key(","), X::Lips, "A tick back"),
    panel(key("."), X::Lips, "A tick on"),
    panel(key("J"), X::Lips, "The key before"),
    panel(key("L"), X::Lips, "The key after"),
    panel(key("K"), X::Lips, "Key how open it is here"),
    panel(key("I"), X::Lips, "The part that repeats starts here"),
    panel(key("O"), X::Lips, "The part that repeats ends here"),
    panel(key("F"), X::Lips, "Show all of it"),
    panel(key("Delete"), X::Lips, "Take away the keys picked"),
    panel(key("Escape"), X::Lips, "Let go of the keys, the shape, then the word"),
    panel(key("3"), X::Lips, "Your own lips on the line"),
    // My face (`ui::screens::face`).
    panel(key("1"), X::Face, "You and the character side by side"),
    panel(key("2"), X::Face, "The character over you"),
    panel(key("3"), X::Face, "You large, the character small"),
    panel(key("4"), X::Face, "The character large, you small"),
    over(panel(key("Space"), X::Face, "Record, stop, or play the take")),
    panel(key("Escape"), X::Face, "Throw the recording away"),
    panel(key("Home"), X::Face, "To the start of the take"),
    panel(key("End"), X::Face, "To the end of the take"),
    panel(key(","), X::Face, "A tick back"),
    panel(key("."), X::Face, "A tick on"),
    panel(key("G"), X::Face, "The next guess"),
    panel(key("K"), X::Face, "Cut the stretch here"),
    panel(key("P"), X::Face, "Show the points of your face"),
    panel(key("M"), X::Face, "Left is right, as in a mirror"),
    panel(key("T"), X::Face, "Show the line over the picture"),
    panel(key("Enter"), X::Face, "This guess looks right"),
    // Motion capture (`ui::screens::mocap`).
    panel(key("1"), X::Mocap, "You and the character side by side"),
    panel(key("2"), X::Mocap, "The character over you"),
    panel(key("3"), X::Mocap, "You large, the character small"),
    panel(key("4"), X::Mocap, "The character large, you small"),
    over(panel(key("Space"), X::Mocap, "Record, stop, or play the take")),
    panel(key("Escape"), X::Mocap, "Throw the recording away"),
    panel(key("Home"), X::Mocap, "To the start of the take"),
    panel(key("End"), X::Mocap, "To the end of the take"),
    panel(key(","), X::Mocap, "A frame back"),
    panel(key("."), X::Mocap, "A frame on"),
    panel(key("G"), X::Mocap, "The next part the camera guessed"),
    panel(key("L"), X::Mocap, "The guess looks right"),
    panel(key("F"), X::Mocap, "Fix a joint by hand"),
    panel(key("N"), X::Mocap, "The next joint, while one is fixed by hand"),
    panel(key("T"), X::Mocap, "Trim to the action"),
    panel(key("O"), X::Mocap, "Yours, or the one it takes the place of"),
    panel(key("B"), X::Mocap, "Show the bones"),
    panel(key("M"), X::Mocap, "Left is right, as in a mirror"),
    panel(key("1"), X::ShortFilm, "Act out what he does, or the first way to start"),
    panel(key("2"), X::ShortFilm, "Give him an animation, or the second way to start"),
    panel(key("3"), X::ShortFilm, "Pose him by hand, or the third way to start"),
    panel(key("4"), X::ShortFilm, "Have him walk to a mark, or start with nothing"),
    over(panel(key("Space"), X::ShortFilm, "Play the film, or stop")),
    panel(key("Home"), X::ShortFilm, "To the start of the film"),
    panel(key("End"), X::ShortFilm, "To the end of the film"),
    panel(key("Delete"), X::ShortFilm, "Take what is picked out of the film"),
    panel(key("Escape"), X::ShortFilm, "Stop the recording, the walk or the video"),
    panel(key("1"), X::ShortFilmCameras, "Add a wide shot"),
    panel(key("2"), X::ShortFilmCameras, "Add a shot of both of them"),
    panel(key("3"), X::ShortFilmCameras, "Add a shot over the first one's shoulder"),
    panel(key("4"), X::ShortFilmCameras, "Add a shot over the other's shoulder"),
    panel(key("5"), X::ShortFilmCameras, "Add a close up"),
    panel(key("6"), X::ShortFilmCameras, "Add a shot that pushes in"),
    panel(key("7"), X::ShortFilmCameras, "Add a shot from below"),
    panel(key("8"), X::ShortFilmCameras, "Add a shot that follows"),
    over(panel(key("Space"), X::ShortFilmCameras, "Play the film, or stop")),
    panel(key("Home"), X::ShortFilmCameras, "To the start of the film"),
    panel(key("End"), X::ShortFilmCameras, "To the end of the film"),
    panel(key("Delete"), X::ShortFilmCameras, "Take what is picked out of the film"),
    // A picture (`ui::screens::picture`).
    panel(key("Tab"), X::Picture, "Upscale: focus a divider, queue item or pack control"),
    panel(key("Left"), X::Picture, "Upscale: move the sample or divider left"),
    panel(key("Right"), X::Picture, "Upscale: move the sample or divider right"),
    panel(key("Up"), X::Picture, "Upscale: move the sample up"),
    panel(key("Down"), X::Picture, "Upscale: move the sample down"),
    panel(key("="), X::Picture, "Upscale: zoom in"),
    panel(key("-"), X::Picture, "Upscale: zoom out"),
    panel(key("0"), X::Picture, "Upscale: fit the picture"),
    panel(shift("F10"), X::Picture, "Upscale: open the queue row menu"),
    panel(key("V"), X::Picture, "Move the layer, or what is selected"),
    panel(key("M"), X::Picture, "Select a box"),
    panel(key("L"), X::Picture, "Select what you draw round"),
    panel(key("I"), X::Picture, "Pick a colour"),
    panel(key("B"), X::Picture, "Brush"),
    panel(key("E"), X::Picture, "Eraser"),
    panel(key("S"), X::Picture, "Copy brush"),
    panel(key("G"), X::Picture, "Fill"),
    panel(key("R"), X::Picture, "Smooth"),
    panel(key("D"), X::Picture, "Put a mark on"),
    panel(key("T"), X::Picture, "Write"),
    panel(key("P"), X::Picture, "A straight line"),
    panel(key("X"), X::Picture, "Swap the two colours"),
    panel(key("["), X::Picture, "A smaller brush"),
    panel(key("]"), X::Picture, "A larger brush"),
    panel(shift("["), X::Picture, "A harder edge"),
    panel(shift("]"), X::Picture, "A softer edge"),
    panel(cmd("A"), X::Picture, "Select everything"),
    panel(cmd("C"), X::Picture, "Copy what is selected of the layer"),
    panel(cmd("X"), X::Picture, "Cut what is selected of the layer"),
    panel(cmd("V"), X::Picture, "Put what was copied on as a layer"),
    panel(key("Enter"), X::Picture, "Put down what was put on, or open the selected Upscale job"),
    panel(key("Delete"), X::Picture, "Clear what is selected of the layer"),
    panel(key("Escape"), X::Picture, "Take off what was put on, or select nothing"),
    // The cursor canvas, headset and button grid share one page.
    panel(key("1"), X::Controls, "Edit the cursor"),
    panel(key("2"), X::Controls, "Try it in the headset"),
    panel(key("3"), X::Controls, "Edit the button pictures"),
    panel(key("N"), X::Controls, "Copy the picked set and name it"),
    panel(key("F2"), X::Controls, "Rename your set"),
    panel(key("Delete"), X::Controls, "Delete your set"),
    panel(key("Tab"), X::Controls, "Move to the next control"),
    panel(key("Left"), X::Controls, "Move the hot spot or selection left, or adjust the menu"),
    panel(key("Right"), X::Controls, "Move the hot spot or selection right, or adjust the menu"),
    panel(key("Up"), X::Controls, "Move the hot spot up, or pick the set, button or menu row above"),
    panel(key("Down"), X::Controls, "Move the hot spot down, or pick the set, button or menu row below"),
    panel(key("Enter"), X::Controls, "Replace the picture, keep a name or choose a menu item"),
    over(panel(key("Space"), X::Controls, "Hold the cursor down on the menu")),
    panel(key("B"), X::Controls, "Show both eyes or one"),
    panel(key("C"), X::Controls, "Compare all button sets or see one"),
    panel(key("P"), X::Controls, "Listen for the button that presses the picked control"),
    panel(key("Escape"), X::Controls, "Stop listening, cancel a name or close menu choices"),
    panel(shift("F10"), X::Controls, "Open the actions for a set, cursor or button"),
    // The Fonts page (`ui::screens::fonts`): the sheet, a character and the
    // game's screen each answer the ones that are theirs.
    panel(key("1"), X::Fonts, "The sheet of characters"),
    panel(key("2"), X::Fonts, "The character picked, large"),
    panel(key("3"), X::Fonts, "Your line on the game's screen"),
    panel(key("S"), X::Fonts, "Show or hide the sheet"),
    panel(key("Left"), X::Fonts, "The character on the left, or the mark a pixel left"),
    panel(key("Right"), X::Fonts, "The character on the right, or the mark a pixel right"),
    panel(key("Up"), X::Fonts, "The character or the font above, or the mark a pixel up"),
    panel(key("Down"), X::Fonts, "The character or the font below, or the mark a pixel down"),
    panel(key("PageUp"), X::Fonts, "The characters a page up"),
    panel(key("PageDown"), X::Fonts, "The characters a page down"),
    panel(key("Home"), X::Fonts, "The first character"),
    panel(key("End"), X::Fonts, "The last character"),
    panel(key(","), X::Fonts, "The character before"),
    panel(key("."), X::Fonts, "The character after"),
    panel(key("Enter"), X::Fonts, "Paint the character picked, or the pixel under the mark"),
    panel(key("Delete"), X::Fonts, "Clear the pixel under the mark"),
    panel(key("Escape"), X::Fonts, "Back to the sheet"),
    panel(key("B"), X::Fonts, "Paint with the brush"),
    panel(key("E"), X::Fonts, "Rub out"),
    panel(key("["), X::Fonts, "A smaller brush"),
    panel(key("]"), X::Fonts, "A larger brush"),
    panel(key("F"), X::Fonts, "All of it in sight"),
    panel(key("0"), X::Fonts, "The screen at its own size"),
    panel(key("="), X::Fonts, "Nearer"),
    panel(key("-"), X::Fonts, "Farther"),
    // The HUD and menu screen, on a menu (`ui::screens::hud`).
    panel(key("Enter"), X::UiScreens, "Open a screen, try a view, use a Kit item, choose a placement or edit words"),
    panel(key("Left"), X::UiScreens, "Follow a link back, choose the previous placement or move left"),
    panel(key("Right"), X::UiScreens, "Follow a link, choose the next placement or move right"),
    panel(key("Up"), X::UiScreens, "Previous button, Kit item or string, or move a piece up"),
    panel(key("Down"), X::UiScreens, "Next button, Kit item or string, or move a piece down"),
    panel(key("Escape"), X::UiScreens, "Cancel a drag or icon preview, clear the selection or finish playing"),
    panel(key("G"), X::UiScreens, "Show or hide the safe area"),
    panel(key("A"), X::UiScreens, "Compare all sizes"),
    panel(key("I"), X::UiScreens, "Switch between words and string IDs"),
    panel(key("1"), X::UiScreens, "Show the HUD for one player"),
    panel(key("2"), X::UiScreens, "Show the HUD for two players"),
    panel(key("3"), X::UiScreens, "Show the HUD for three players"),
    panel(key("4"), X::UiScreens, "Show the HUD for four players"),
    panel(key("F"), X::UiScreens, "Fit the picture or map"),
    panel(key("0"), X::UiScreens, "Show the picture at its own size"),
    panel(key("P"), X::UiScreens, "Play the menu locally"),
    panel(key("Backspace"), X::UiScreens, "Go back while playing"),
    over(panel(key("Space"), X::UiScreens, "Play or pause the animation")),
    panel(key("PageUp"), X::UiScreens, "Preview the previous screen"),
    panel(key("PageDown"), X::UiScreens, "Preview the next screen"),
    panel(key("S"), X::UiScreens, "Snap pieces into line"),
    panel(key("O"), X::UiScreens, "Show piece outlines"),
    panel(key("M"), X::UiScreens, "Measure gaps and distances"),
    panel(key("L"), X::UiScreens, "Show layers apart"),
    panel(key("B"), X::UiScreens, "Hold to see the picture before edits"),
    panel(key("H"), X::UiScreens, "Take a clean game picture for the HUD or return to the plain background"),
    panel(key("Tab"), X::UiScreens, "Next piece or field. In Strings choose a language, a use or a button to insert"),
    panel(shift("F10"), X::UiScreens, "Open the focused row's menu"),
    typed(over(panel(cmd("Enter"), X::LevelScripts, "Check the selected script"))),
    typed(panel(ctrl("Space"), X::LevelScripts, "Complete a name")),
    typed(panel(cmd("."), X::LevelScripts, "Use the fix offered for a mistake")),
    typed(panel(key("F2"), X::LevelScripts, "Rename the thing named, everywhere")),
    typed(panel(key("F12"), X::LevelScripts, "Go to the definition")),
    typed(panel(shift_alt("F"), X::LevelScripts, "Format")),
    typed(panel(key("F9"), X::LevelScripts, "Set a stop on the line, or take it off")),
    typed(over(panel(key("F5"), X::LevelScripts, "Let the held script carry on, or play"))),
    typed(panel(key("F10"), X::LevelScripts, "Step to the next call")),
    typed(over(panel(key("F11"), X::LevelScripts, "Step into the script it calls"))),
    typed(panel(shift("F11"), X::LevelScripts, "Step out to the script that called it")),
    panel(key("Left"), X::LevelScripts, "Fold a group or move left in Calls"),
    panel(key("Right"), X::LevelScripts, "Unfold a group or move right in Calls"),
    panel(key("Up"), X::LevelScripts, "Previous result or call"),
    panel(key("Down"), X::LevelScripts, "Next result or call"),
    panel(key("PageUp"), X::LevelScripts, "Previous page of results"),
    panel(key("PageDown"), X::LevelScripts, "Next page of results"),
    panel(key("Enter"), X::LevelScripts, "Open a definition or follow the selected call"),
    panel(key("H"), X::LevelScripts, "Hold or resume the sampled values"),
    // The game type script (`ui::screens::game_type`).
    typed(over(panel(cmd("S"), X::Script, "Save the script"))),
    typed(panel(ctrl("Space"), X::Script, "Completions")),
    typed(panel(cmd("."), X::Script, "Quick fixes")),
    typed(panel(key("F2"), X::Script, "Rename")),
    typed(panel(key("F12"), X::Script, "Go to the definition")),
    typed(panel(shift_alt("F"), X::Script, "Format")),
    typed(over(panel(shift_cmd("O"), X::Script, "Find a name the script declares"))),
    typed(over(panel(cmd("Enter"), X::Script, "Reload the script into the game"))),
    typed(panel(key("F8"), X::Script, "The next problem")),
    typed(panel(shift("F8"), X::Script, "The problem before")),
    panel(key("F"), X::Script, "Show the whole level in the match preview"),
    panel(key("Enter"), X::Script, "Open a declaration, run a scenario, follow an event or frame an objective"),
    panel(key("Up"), X::Script, "Turn up in the match preview"),
    panel(key("Down"), X::Script, "Turn down in the match preview"),
    panel(key("="), X::Script, "Zoom in on the level"),
    panel(key("-"), X::Script, "Zoom out from the level"),
    panel(key("F7"), X::Script, "Play this preset"),
    panel(key("Delete"), X::Script, "Remove the focused preset"),
    panel(key("Left"), X::Script, "Fold a declaration, turn left or move the clock back an hour"),
    panel(key("Right"), X::Script, "Unfold a declaration, turn right or move the clock on an hour"),
    typed(panel(alt("Enter"), X::Script, "Use the option and rerun the scenario")),
    panel(cmd("C"), X::Script, "Copy selected trace text or the whole run"),
    typed(panel(key("F9"), X::Script, "Run the script's scenarios")),
    typed(panel(key("Escape"), X::Script, "Close the menu")),
    // The terminal (`ui::console::terminal`).
    panel(key("Left"), X::Feedback, "Previous room in Lightmaps"),
    panel(key("Right"), X::Feedback, "Next room in Lightmaps"),
    panel(key("Escape"), X::Feedback, "Close Lightmaps and leave the bake running"),
    over(panel(key("Space"), X::Feedback, "Enlarge the selected bake picture")),
    panel(key("Up"), X::Feedback, "The previous finding or job"),
    panel(key("Down"), X::Feedback, "The next finding or job"),
    panel(key("Enter"), X::Feedback, "Show the source or open the step in its log"),
    panel(key("Tab"), X::Feedback, "Move to the repair or the next control"),
    panel(shift("F10"), X::Feedback, "Open the row menu"),
    typed(panel(key("Tab"), X::Console, "Complete the game command or shell argument")),
    typed(panel(key("Up"), X::Console, "Previous match or earlier command")),
    typed(panel(key("Down"), X::Console, "Next match or later command")),
    typed(panel(key("Enter"), X::Console, "Send the command")),
    typed(panel(key("Escape"), X::Console, "Close the suggestions")),
    panel(cmd("C"), X::Console, "Copy the selection"),
    panel(cmd("V"), X::Console, "Paste"),
    // The Game panel.
    panel(key("Escape"), X::Game, "Give back what you got into or took over, then the keyboard and mouse"),
    panel(key("F7"), X::Game, "What who you took over can do: the first thing"),
    panel(key("F8"), X::Game, "What who you took over can do: the second"),
    panel(key("F9"), X::Game, "What who you took over can do: the third"),
];

/// A row of [`all`]: the table's, or one of the mesh keymap's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub chord: Chord,
    pub context: Context,
    pub run: Run,
    pub label: String,
    pub over: bool,
    pub typed: bool,
}

/// `ExtrudeFaces` as `Extrude faces`.
fn words(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            out.push(' ');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// The mesh keymap's chord as the table's: its Ctrl is Cmd on a Mac.
fn mesh_chord(c: mesh_tool::Chord) -> Chord {
    Chord { key: c.key, cmd: c.ctrl, ctrl: false, shift: c.shift, alt: c.alt }
}

/// Every shortcut: [`TABLE`], then edit mode's keymap. Edit mode has the
/// keys while a mesh is open (docs/tools/mesh-edit/modeling.md, "Keys"), so its
/// rows hide the level's on purpose.
pub fn all() -> Vec<Row> {
    bindings::rows()
}

pub(crate) fn defaults() -> Vec<Row> {
    rows(TABLE.iter().copied())
}

fn rows(table: impl Iterator<Item = Shortcut>) -> Vec<Row> {
    let table = table.map(|s| Row {
        chord: s.chord,
        context: s.context,
        run: s.run,
        label: s.label.to_owned(),
        over: s.over,
        typed: s.typed,
    });
    let mesh = mesh_tool::KEYMAP.iter().map(|(chord, key)| Row {
        chord: mesh_chord(*chord),
        context: Context::MeshEdit,
        run: Run::Panel,
        label: words(&format!("{key:?}")),
        over: true,
        typed: false,
    });
    table.chain(mesh).collect()
}

/// The first chord bound to a shell command, as the menus and tooltips
/// write it; empty for a command with no key.
pub fn text(command: Command) -> String {
    shell_row(command).map(|s| s.chord.label()).unwrap_or_default()
}

/// The row [`text`] writes the chord of.
pub fn shell_row(command: Command) -> Option<Shortcut> {
    bindings::find(|s| s.run == Run::Shell(command))
}

/// The chord of the row a panel runs itself, found by its label (`Play`,
/// `Stop the game`), as the menus write it; empty when no row has the
/// label. The command catalogue names such a row this way
/// (`app::commands::catalogue::Bind::Panel`).
pub fn panel_text(label: &str) -> String {
    panel_row(label).map(|s| s.chord.label()).unwrap_or_default()
}

/// The row [`panel_text`] writes the chord of.
pub fn panel_row(label: &str) -> Option<Shortcut> {
    bindings::find(|s| s.run == Run::Panel && s.label == label)
}

/// What `command` does with `leaf` focused, as the nearest row that runs
/// it says it: the Edit menu's rows follow the keyboard's focus (Copy in
/// the fields copies a value, in the level the placements).
pub fn label_in(leaf: Context, command: Command) -> Option<&'static str> {
    leaf.chain().into_iter().find_map(|context| {
        TABLE
            .iter()
            .find(|s| s.context == context && s.run == Run::Shell(command))
            .map(|s| s.label)
    })
}

/// ` (Cmd+D)` for a tooltip or a button's hint; empty with no key.
pub fn hint(command: Command) -> String {
    match text(command) {
        t if t.is_empty() => t,
        t => format!(" ({t})"),
    }
}

/// Whether a chord is one the camera flies with while the right button is
/// held: W, A, S, D, Q and E, with Shift (faster) or without. The shell
/// leaves such a chord to the camera then, so a row on one never fires
/// mid-flight.
pub fn flies(chord: Chord) -> bool {
    !chord.cmd && !chord.ctrl && !chord.alt && matches!(chord.key, "W" | "A" | "S" | "D" | "Q" | "E")
}

/// The shell command a chord runs with `leaf` as the focused context:
/// the nearest context's row wins. `None` when no row has the chord, or
/// the nearest one is a panel's own.
pub fn resolve(leaf: Context, chord: Chord) -> Option<Command> {
    match nearest(leaf, chord)? {
        Nearest::Row(Shortcut { run: Run::Shell(command), .. }) => Some(command),
        Nearest::Row(_) | Nearest::Mesh => None,
    }
}

/// A flag list may start a search on an unbound letter.
pub(crate) fn tag_letter_bound(letter: char, shift: bool) -> bool {
    bindings::find(|row| {
        Context::TagData.within(row.context)
            && !row.chord.cmd && !row.chord.ctrl && !row.chord.alt
            && row.chord.shift == shift
            && row.chord.key.len() == 1
            && row.chord.key.starts_with(letter.to_ascii_uppercase())
    }).is_some()
}

/// What answers a chord.
enum Nearest {
    Row(Shortcut),
    /// Edit mode's keymap.
    Mesh,
}

/// A row can supply text only where neither a panel nor the shell owns
/// Copy. A panel command also returns None from resolve().
pub(crate) fn row_can_copy(leaf: Context) -> bool {
    nearest(leaf, cmd("C")).is_none()
}

fn nearest(leaf: Context, chord: Chord) -> Option<Nearest> {
    leaf.chain().into_iter().find_map(|context| {
        if context == Context::MeshEdit && mesh_tool::KEYMAP.iter().any(|(c, _)| mesh_chord(*c) == chord) {
            return Some(Nearest::Mesh);
        }
        bindings::find(|s| s.context == context && s.chord == chord).map(Nearest::Row)
    })
}

/// Whether the page in front, with `leaf` as the focused context, has a row
/// of its own for the chord of `item`, the row a menu item writes its key
/// from: another command, or the page's own. A row everywhere is no page's.
/// A text field that is typed in leaves the page none, and the page's own
/// text leaves it the rows that say they work there.
pub fn claims(leaf: Context, typing: Typing, item: &Shortcut) -> bool {
    match nearest(leaf, item.chord) {
        Some(Nearest::Row(row)) => {
            let same = row.run == item.run && (row.run != Run::Panel || row.label == item.label);
            let works = match typing {
                Typing::No => true,
                Typing::Field => false,
                Typing::Document => row.typed,
            };
            row.context != Context::Global && !same && works
        }
        Some(Nearest::Mesh) => typing == Typing::No,
        None => false,
    }
}

/// Why the table is not sound, one line per fault: a chord bound twice in
/// one context, or a row that hides an outer context's without `over`.
/// Two rows of one context may share a chord only when they are the same
/// thing (the mesh keymap binds X and Delete to Delete).
pub fn clashes(rows: &[Row]) -> Vec<String> {
    let mut out = Vec::new();
    for (i, a) in rows.iter().enumerate() {
        for b in &rows[i + 1..] {
            if a.chord != b.chord {
                continue;
            }
            if a.context == b.context {
                out.push(format!(
                    "{} is bound twice in {}: {:?} and {:?}",
                    a.chord.label(),
                    a.context.id(),
                    a.label,
                    b.label
                ));
                continue;
            }
            let (inner, outer) = if a.context.within(b.context) {
                (a, b)
            } else if b.context.within(a.context) {
                (b, a)
            } else {
                continue;
            };
            if !inner.over {
                out.push(format!(
                    "{} in {} ({:?}) hides {} ({:?}) without saying so",
                    inner.chord.label(),
                    inner.context.id(),
                    inner.label,
                    outer.context.id(),
                    outer.label
                ));
            }
        }
    }
    out
}

/// How controls use their local navigation keys after they take focus.
const FOCUSED_HINTS: &[(Context, &str, &str)] = &[
    (Context::Scene, "Tab, Enter", "Show only this BSP in Level, retry a switch, fix a problem or fix all BSP problems"),
    (Context::Scene, "Tab, Enter", "Structures: filter style, inspect a cut, follow matching ends or place at view centre"),
    (Context::Skybox, "Arrows", "Adjust the focused sun, wind or hour on the arc"),
    (Context::Skybox, "Enter", "Visit a ground sample"),
    (Context::Skybox, "Shift+F10", "Pin or reset a ground sample"),
    (Context::TagData, "Up, Down, Tab", "Show the previous or next entry, then edit its first field"),
    (Context::TagData, "Insert, Shift+Insert", "Insert an entry below or above"),
    (Context::TagData, "Home, End, Page Up, Page Down", "Move through the matching entries"),
    (Context::TagData, "Enter, Escape", "Pick the highlighted entry or close the list"),
    (Context::TagData, "Tab, Enter", "Material: frame a node or picture, choose a model, part or light"),
    (Context::TagData, "F", "Fit the focused material preview"),
    (Context::TagData, "Shift+F10", "Material preview: fit, show all parts or change model"),
    (Context::TagData, "Arrows", "Inspect a Pulse sample and stop the previews at its time"),
    (Context::TagData, "Tab, Enter", "Vehicle: expand the trial, switch Drive, Damage or Fire, choose a weapon or course and start"),
    (Context::TagData, "Enter", "Take control of the focused trial picture"),
    (Context::TagData, "Arrows", "Inspect a speed sample. Tab to Freeze, Resume or Clear"),
    (Context::TagData, "Escape", "End the trial and release the controls"),
    (Context::TagData, "Tab, Enter", "Effect: switch Preview or In the game, inspect missing tags, play the level or choose a marker"),
    (Context::TagData, "Enter", "Pick the centre of the focused game picture on the level"),
    (Context::Scene, "Tab, Enter", "Geometry: choose Piece, move or copy, choose caps to join, frame a check or find a flat face"),
    (Context::TagData, "Tab, Enter", "Model: choose a starting point or fill a missing part"),
];

/// The cheat sheet: each context's bindings and focused-control hints under
/// its title. Bindings with the same chord and label share a line.
pub fn cheat_sheet() -> Vec<(Context, Vec<(String, String)>)> {
    let rows = all();
    Context::ALL
        .into_iter()
        .filter_map(|context| {
            let mut lines: Vec<(String, String)> = Vec::new();
            for r in rows.iter().filter(|r| r.context == context) {
                let line = (r.chord.label(), r.label.clone());
                if !lines.contains(&line) {
                    lines.push(line);
                }
            }
            lines.extend(FOCUSED_HINTS.iter().filter(|(place, ..)| *place == context)
                .map(|&(_, chord, label)| (chord.to_owned(), label.to_owned())));
            (!lines.is_empty()).then_some((context, lines))
        })
        .collect()
}

/// The keys that work with the keyboard at `leaf`, the nearest place first:
/// a row another hides is left out, and so is one the window has no answer
/// for (`answers`: the browser runs fewer). In a text field (`typing`) they
/// are the field's, and those the shell still answers there: the command pane
/// and the keys that go between the panes (`ui::Studio::shortcuts`). In the
/// page's own text the page's rows that work there come first, and of the
/// field's only its Cmd keys: Tab and Return are typed.
pub fn here(leaf: Context, typing: Typing, answers: fn(Context, Run) -> bool) -> Vec<(Context, Vec<(String, String)>)> {
    let rows = all();
    let mut taken: Vec<Chord> = Vec::new();
    let mut out = Vec::new();
    let places = match typing {
        Typing::No => leaf.chain(),
        Typing::Field => Context::Form.chain(),
        Typing::Document => {
            let mut places = leaf.chain();
            places.retain(|place| *place != Context::Global);
            places.extend(Context::Form.chain());
            places
        }
    };
    for place in places {
        let works = |r: &Row| match (typing, place) {
            (Typing::No, _) | (Typing::Field, Context::Form) => true,
            (Typing::Document, Context::Form) => r.chord.cmd,
            (_, Context::Global) => matches!(
                r.run,
                Run::Shell(
                    Command::CommandBar
                        | Command::Document
                        | Command::Pane(_)
                        | Command::NextPart
                        | Command::PreviousPart
                        | Command::FoldPanes
                        | Command::SearchLeft
                )
            ),
            _ => r.typed,
        };
        let live: Vec<&Row> = rows.iter().filter(|r| r.context == place && works(r) && !taken.contains(&r.chord)).collect();
        taken.extend(live.iter().map(|r| r.chord));
        let mut lines: Vec<(String, String)> = Vec::new();
        for r in live.into_iter().filter(|r| answers(r.context, r.run)) {
            let line = (r.chord.label(), r.label.clone());
            if !lines.contains(&line) {
                lines.push(line);
            }
        }
        if !lines.is_empty() {
            out.push((place, lines));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_that_work_here_are_the_nearest_ones() {
        let has = |sheet: &[(Context, Vec<(String, String)>)], place, keys: &str| {
            sheet.iter().any(|(c, rows)| *c == place && rows.iter().any(|(k, _)| k == keys))
        };
        let level = here(X::Viewport, Typing::No, |_, _| true);
        assert_eq!(level.iter().map(|(c, _)| *c).collect::<Vec<_>>(), [X::Viewport, X::Scene, X::Global]);
        assert!(has(&level, X::Scene, "Cmd+D") && has(&level, X::Global, "Cmd+S"));
        let devices = here(X::Devices, Typing::No, |_, _| true);
        for key in ["1", "2", "3", "4", "5", "6", "7", "8", "9", "A", "R", "D", "P", "S", "K", "."] {
            assert!(has(&devices, X::Devices, key), "{key} is missing from Devices");
        }
        let field = here(X::Devices, Typing::Field, |_, _| true);
        assert!(!has(&field, X::Devices, "A") && !has(&field, X::Devices, "P"));
        let running = here(X::Running, Typing::No, |_, _| true);
        for key in ["1", "2", "3", "H", "F", ",", ".", "Up", "Down", "J", "T", "C", "O", "S", "R", "Y", "Enter", "Shift+F10", "Esc"] {
            assert!(has(&running, X::Running, key), "{key} is missing from Running game");
        }
        let search = here(X::Running, Typing::Field, |_, _| true);
        assert!(!search.iter().any(|(place, _)| *place == X::Running));
        let profiler = here(X::Profiler, Typing::No, |_, _| true);
        for key in ["R", "H", "K", "G", "A", "L", "S", "D", "O", "J", "C", "1", "2", "3", ",", ".", "Esc", "Left", "Right", "Home", "End", "Shift+F10", "F2", "Del", "Backspace"] {
            assert!(has(&profiler, X::Profiler, key), "{key} is missing from Profiler");
        }
        let naming = here(X::Profiler, Typing::Field, |_, _| true);
        assert!(!naming.iter().any(|(place, _)| *place == X::Profiler));
        // The script's own Save hides the window's.
        let script = here(X::Script, Typing::No, |_, _| true);
        assert!(has(&script, X::Script, "Cmd+S") && !has(&script, X::Global, "Cmd+S"));
        // Typed in, it keeps its own keys, the text's and the window's few.
        let written = here(X::Script, Typing::Document, |_, _| true);
        assert_eq!(written.iter().map(|(c, _)| *c).collect::<Vec<_>>(), [X::Script, X::Form, X::Global]);
        assert!(has(&written, X::Script, "Cmd+S") && has(&written, X::Script, "Shift+Cmd+O") && has(&written, X::Script, "Esc"));
        assert!(has(&written, X::Form, "Cmd+A") && !has(&written, X::Form, "Tab") && !has(&written, X::Form, "Enter"));
        assert!(has(&written, X::Global, "Cmd+K") && !has(&written, X::Global, "Cmd+N"));
        // A field that is typed in leaves the window few of its keys.
        let typing = here(X::TagData, Typing::Field, |_, _| true);
        assert!(has(&typing, X::Form, "Cmd+A") && has(&typing, X::Global, "Cmd+K") && has(&typing, X::Global, "Alt+0"));
        assert!(!has(&typing, X::Global, "Cmd+S") && !typing.iter().any(|(c, _)| *c == X::TagData));
        // A window that runs fewer commands lists fewer.
        let fewer = here(X::Global, Typing::No, |_, run| run == Run::Shell(C::FoldPanes));
        assert_eq!(fewer, [(X::Global, vec![("F11".to_owned(), "Fold every pane away, or bring them back".to_owned())])]);
    }

    #[test]
    fn vr_keys_follow_the_view_and_leave_text_fields_alone() {
        for (view, keys) in [
            (X::VrLook, &["E", "H", "O", "Shift+Left"][..]),
            (X::VrWeapons, &["W", "P", "H", "K", "J", "C", "N", "U", "PageUp", "Shift+Down"][..]),
            (X::VrControls, &["X", "Enter", "Shift+F10"][..]),
            (X::VrSpeed, &["H", "K", "A", "T", "Home", "End", ",", "."][..]),
        ] {
            let sheet = here(view, Typing::No, |_, _| true);
            assert_eq!(sheet.iter().map(|(place, _)| *place).collect::<Vec<_>>(), [view, X::Vr, X::Global]);
            for &key in keys {
                assert!(sheet[0].1.iter().any(|(chord, _)| chord == key), "{view:?} lacks {key}");
            }
            for key in ["1", "2", "3", "4", "D", "M", "Z", "Esc"] {
                assert!(sheet[1].1.iter().any(|(chord, _)| chord == key), "VR lacks {key}");
            }
            let typing = here(view, Typing::Field, |_, _| true);
            assert!(!typing.iter().any(|(place, _)| place.within(X::Vr)));
        }
    }

    #[test]
    fn training_keys_follow_the_view_and_leave_text_fields_alone() {
        for (view, keys) in [
            (X::Training, &["P", "X", "N", "C", "B", "W", "G", "K", "Enter", "Y", "Left", "Right", "Up", "Down", "Home", "End", "Esc", "Shift+F10"][..]),
            (X::Playtest, &["P", "X", "W"][..]),
            (X::Superbounce, &["P", "X", "K", "Space"][..]),
        ] {
            let sheet = here(view, Typing::No, |_, _| true);
            assert_eq!(sheet.iter().map(|(place, _)| *place).collect::<Vec<_>>(), [view, X::Global]);
            for &key in keys {
                assert!(sheet[0].1.iter().any(|(chord, _)| chord == key), "{view:?} lacks {key}");
            }
            let typing = here(view, Typing::Field, |_, _| true);
            assert!(!typing.iter().any(|(place, _)| *place == view));
        }
        assert_eq!(resolve(X::Superbounce, key("Space")), None);
        assert_eq!(resolve(X::Playtest, key("Space")), Some(C::Peek));
    }

    #[test]
    fn no_chord_is_bound_twice_and_every_shadow_says_so() {
        let faults = clashes(&all());
        assert!(faults.is_empty(), "{}", faults.join("\n"));
    }

    #[test]
    fn the_check_finds_a_double_binding_and_a_silent_shadow() {
        let row = |context, label: &str, over| Row {
            chord: cmd("K"),
            context,
            run: Run::Panel,
            label: label.to_owned(),
            over,
            typed: false,
        };
        let twice = clashes(&[row(X::Scene, "a", false), row(X::Scene, "b", false)]);
        assert_eq!(twice.len(), 1, "{twice:?}");
        assert!(twice[0].contains("bound twice in scene"), "{twice:?}");
        let silent = clashes(&[row(X::Global, "a", false), row(X::Viewport, "b", false)]);
        assert_eq!(silent.len(), 1, "{silent:?}");
        assert!(silent[0].contains("hides global"), "{silent:?}");
        // Said, it stands; and two contexts neither inside the other never clash.
        assert!(clashes(&[row(X::Global, "a", false), row(X::Viewport, "b", true)]).is_empty());
        assert!(clashes(&[row(X::TagData, "a", false), row(X::Scene, "b", false)]).is_empty());
    }

    /// The camera flies with W, A, S, D, Q and E while the right button is
    /// held. A row on one of them must be the shell's (it gates it,
    /// `ui::Studio::shortcuts`); a panel's own row on one would fire
    /// mid-flight.
    #[test]
    fn a_row_on_a_flying_key_is_one_the_shell_can_gate() {
        for row in all().iter().filter(|r| flies(r.chord) && r.context.within(X::Scene)) {
            if row.context == X::MeshEdit {
                continue;
            }
            assert!(matches!(row.run, Run::Shell(_)), "{} ({}) is a panel's row on a flying key", row.chord.label(), row.label);
        }
        assert!(flies(key("W")) && flies(shift("Q")) && !flies(cmd("S")) && !flies(alt("D")) && !flies(key("G")));
    }

    #[test]
    fn the_blender_keys_are_the_viewports() {
        for (chord, want) in [
            (shift("A"), C::AddMenu),
            (shift("D"), C::DuplicateGrab),
        ] {
            assert_eq!(resolve(X::Viewport, chord), Some(want), "{}", chord.label());
        }
        assert_eq!(resolve(X::Scene, alt("X")), Some(C::LocalAxes));
    }

    #[test]
    fn every_more_tool_has_one_distinct_key() {
        let tools: Vec<(&str, Chord)> = TABLE
            .iter()
            .filter_map(|s| match s.run {
                Run::Shell(C::Tool(id)) => Some((id, s.chord)),
                _ => None,
            })
            .collect();
        assert!(tools.len() >= 18, "{}", tools.len());
        for (i, (id, chord)) in tools.iter().enumerate() {
            assert!(!tools[i + 1..].iter().any(|(other, _)| other == id), "{id} is bound twice");
            assert!(!flies(*chord), "{id} is on a flying key");
            assert!(!text(C::Tool(id)).is_empty());
        }
    }

    #[test]
    fn the_nearest_context_answers_a_chord() {
        // The level's copy, the field panel's copy, and the same key in a
        // context with no row of its own falls to no one.
        assert_eq!(resolve(X::Viewport, cmd("C")), Some(C::Copy));
        assert_eq!(resolve(X::TagData, cmd("C")), Some(C::Copy));
        assert_eq!(resolve(X::Picture, cmd("C")), None);
        // Global rows reach every context.
        assert_eq!(resolve(X::Outliner, cmd("Z")), Some(C::Undo));
        assert_eq!(resolve(X::Browser, shift_cmd("Z")), Some(C::Redo));
        assert_eq!(resolve(X::Extract, key("Space")), None);
        assert_eq!(resolve(X::Global, key("Space")), Some(C::Peek));
        // The Scene list's arrows are its own; the viewport's are the
        // nudge keys' (a panel row), not the list's.
        assert_eq!(resolve(X::Outliner, key("Up")), Some(C::RowUp));
        assert_eq!(resolve(X::Viewport, key("Up")), None);
        // Edit mode has the keys: its X deletes faces, Cmd+X dissolves,
        // Cmd+R cuts a loop, and the level's rows behind them stand down.
        assert_eq!(resolve(X::MeshEdit, key("X")), None);
        assert_eq!(resolve(X::MeshEdit, cmd("X")), None);
        assert_eq!(resolve(X::MeshEdit, key("F")), None);
        assert_eq!(resolve(X::Scene, key("F")), Some(C::Frame));
        // What edit mode does not bind still reaches the level and the shell.
        assert_eq!(resolve(X::MeshEdit, cmd("Z")), Some(C::Undo));
        assert_eq!(resolve(X::MeshEdit, key("Home")), Some(C::FrameAll));
    }

    #[test]
    fn a_page_claims_the_menu_keys_it_has_its_own_rows_for() {
        let new = shell_row(C::Row("new-map")).unwrap();
        let open = shell_row(C::OpenSource).unwrap();
        let on = |leaf, item| claims(leaf, Typing::No, &item);
        assert!(on(X::Home, new) && on(X::Home, open));
        assert!(on(X::Games, open) && !on(X::Games, new));
        for leaf in [X::Global, X::Viewport, X::Browser, X::Guide] {
            assert!(!on(leaf, new) && !on(leaf, open), "{}", leaf.id());
        }
        // The page's row is the item's own: the menu does the same thing.
        assert!(!on(X::Viewport, shell_row(C::LightLens).unwrap()));
        assert!(!on(X::Global, panel_row("Stop the game").unwrap()));
    }

    /// A script keeps its own keys with the caret in it; a search box or a
    /// name beside it does not lend them.
    #[test]
    fn the_pages_own_text_keeps_the_rows_that_say_so() {
        for item in [shell_row(C::Save).unwrap(), shell_row(C::Row("maps")).unwrap()] {
            for (typing, want) in [(Typing::No, true), (Typing::Document, true), (Typing::Field, false)] {
                assert_eq!(claims(X::Script, typing, &item), want, "{} {typing:?}", item.label);
            }
        }
        // Home has no text of its own: its rows stand down.
        assert!(!claims(X::Home, Typing::Document, &shell_row(C::Row("new-map")).unwrap()));
        // What editing text needs stays the text's.
        let edits = [cmd("C"), cmd("X"), cmd("V"), cmd("A"), cmd("Z"), shift_cmd("Z")];
        for row in TABLE.iter().filter(|r| r.typed) {
            assert!(!edits.contains(&row.chord), "{} ({}) is the text's", row.chord.label(), row.label);
        }
    }

    #[test]
    fn the_standard_set_is_bound() {
        for (command, want) in [
            (C::Undo, "Cmd+Z"),
            (C::Redo, "Shift+Cmd+Z"),
            (C::Copy, "Cmd+C"),
            (C::Cut, "Cmd+X"),
            (C::Paste, "Cmd+V"),
            (C::Duplicate, "Cmd+D"),
            (C::Find, "Cmd+F"),
            (C::Delete, "Del"),
            (C::SnapToGround, "End"),
            (C::StepOut, "Esc"),
            (C::Frame, "F"),
            (C::CheatSheet, "Cmd+/"),
            (C::Save, "Cmd+S"),
            (C::Row("new-map"), "Cmd+N"),
            (C::Row("save-all"), "Shift+Cmd+S"),
            (C::SearchLeft, "Cmd+;"),
            (C::FoldPanes, "F11"),
        ] {
            assert_eq!(text(command), want, "{command:?}");
        }
        assert_eq!(hint(C::Duplicate), " (Cmd+D)");
        // Tab and Enter in forms, and the arrows.
        let rows = all();
        let has = |context, chord: Chord| rows.iter().any(|r| r.context == context && r.chord == chord);
        assert!(has(X::Form, key("Tab")) && has(X::Form, shift("Tab")) && has(X::Form, key("Enter")));
        for arrow in ["Left", "Right", "Up", "Down"] {
            assert!(has(X::Viewport, key(arrow)), "{arrow}");
        }
    }

    #[test]
    fn the_cheat_sheet_is_the_table() {
        use std::collections::HashSet;

        let sheet = cheat_sheet();
        let expected: HashSet<_> = all()
            .into_iter()
            .map(|r| (r.context, r.chord.label(), r.label))
            .chain(FOCUSED_HINTS.iter().map(|&(place, chord, label)| (place, chord.to_owned(), label.to_owned())))
            .collect();
        let lines: Vec<_> = sheet.iter()
            .flat_map(|(place, lines)| lines.iter().map(|(chord, label)| (*place, chord.clone(), label.clone())))
            .collect();
        assert_eq!(lines.len(), expected.len(), "one line for each binding and focused-control hint");
        assert_eq!(lines.into_iter().collect::<HashSet<_>>(), expected);
        // Every context with a row has a section, in the sheet's order.
        let titles: Vec<&str> = sheet.iter().map(|(c, _)| c.title()).collect();
        assert_eq!(titles.first(), Some(&"Everywhere"));
        assert!(titles.contains(&"Edit mode") && titles.contains(&"Tag data"));
        let edit = &sheet.iter().find(|(c, _)| *c == X::MeshEdit).unwrap().1;
        assert!(edit.contains(&("Cmd+B".to_owned(), "Bevel".to_owned())), "{edit:?}");
        assert!(edit.contains(&("Tab".to_owned(), "Leave edit mode".to_owned())));
    }

    #[test]
    fn every_context_reaches_global() {
        for c in Context::ALL {
            assert!(c.within(X::Global), "{c:?}");
            assert_eq!(c.chain().last(), Some(&X::Global));
        }
        assert!(X::Viewport.within(X::Scene) && !X::Scene.within(X::Viewport));
        assert!(!X::TagData.within(X::Scene));
    }

    /// The strip's keys are the table's, so a tooltip that shows one never
    /// sends it to another task. Edit mode keeps its own X, Y and Z.
    #[test]
    fn the_strips_keys_take_its_tools() {
        for (command, want) in [
            (C::Take(T::Move), "G"),
            (C::Take(T::Rotate), "R"),
            (C::Take(T::Scale), "S"),
            (C::LocalAxes, "Alt+X"),
            (C::ExportMap, "Shift+Cmd+E"),
            (C::LightLens, "Shift+Cmd+L"),
            (C::GameText, "Alt+T"),
            (C::Home, "Cmd+1"),
            (C::ToggleAside, "Alt+Cmd+0"),
        ] {
            assert_eq!(text(command), want, "{command:?}");
        }
        for tool in WorldTool::ALL {
            let Some(keys) = tool.chord() else { continue };
            assert_eq!(resolve(X::Viewport, keys), Some(C::Take(tool)), "{tool:?}");
            assert_eq!(resolve(X::Outliner, keys), Some(C::Take(tool)), "{tool:?}");
        }
        assert_eq!(resolve(X::Viewport, key("X")), Some(C::Along(0)));
        assert_eq!(resolve(X::MeshEdit, key("X")), None);
        assert_eq!(panel_text("Play"), "F5");
        assert_eq!(panel_text("Stop the game"), "Shift+F5");
        assert_eq!(panel_text("No such row"), "");
        assert_eq!(label_in(X::TagData, C::Copy).map(|l| l.starts_with("Copy the selected field")), Some(true));
        assert_eq!(label_in(X::Viewport, C::Copy), Some("Copy the selected placements"));
        assert_eq!(label_in(X::Picture, C::Copy), None);
    }

    /// Pause is the key F6 in every context, with no other row on it.
    #[test]
    fn pause_has_its_key_and_no_other_row_shares_it() {
        let rows = all();
        let pause: Vec<_> = rows.iter().filter(|r| r.chord == key("F6")).collect();
        assert_eq!(pause.len(), 1, "{pause:?}");
        assert_eq!(pause[0].label, "Pause or resume the game");
        assert_eq!(pause[0].context, X::Global);
        assert!(clashes(&rows).is_empty());
    }
}
