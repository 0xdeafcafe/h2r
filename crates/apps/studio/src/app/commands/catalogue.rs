//! The command catalogue (docs/apps/studio/frame.md, "Menus"): every
//! command a menu, the command bar or a key runs, once, with its id, its
//! one label, its one-line explanation, its key, when it applies (and why
//! not, in the editor's words) and its one place.
//!
//! Everything that shows a command reads this table: the bar's Maps, Modes
//! and Assets ribbons (`ui::bar`), the menu bar (`ui::native_menu`, the
//! system's on macOS, drawn in the window elsewhere), the command bar
//! (`menu_bar::entries`) and `shell.menus` (`menu_bar::listing`). A key
//! is never written here: [`Bind`] names a row of the one shortcut table
//! (`app::shortcuts`), so the hint a menu shows is the chord the keyboard
//! runs.
use super::MenuCommand;
use super::menu_bar::WindowItem;
use crate::app::game_setup::{MapMode, SetupAction};
use crate::app::shell::Page;
use crate::app::shortcuts::{self, Command as K};
use crate::app::world_tool::WorldTool;
use crate::app::{Action, App, Doc};
use crate::theme::icon as i;
use crate::ui::content_rows::Row;

/// The menus, in the order the bar and the system draw them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Menu {
    Studio,
    File,
    Edit,
    View,
    Go,
    Game,
    /// What ick is made of and made with.
    Tools,
    Window,
    Help,
    /// The bar's levels: scenarios, Forge and lightmaps.
    Maps,
    /// The bar's game modes: game types, skulls, campaigns, map modes.
    Modes,
    /// The bar's assets: the library, the interface and the tools.
    Assets,
    /// The bar's Devices button: one tab.
    Devices,
    /// The bar's Live account chip.
    Account,
    /// No menu: the command bar (Cmd+K) finds it.
    CommandBar,
}

impl Menu {
    pub const ALL: [Menu; 15] = [
        Menu::Studio,
        Menu::File,
        Menu::Edit,
        Menu::View,
        Menu::Go,
        Menu::Game,
        Menu::Tools,
        Menu::Window,
        Menu::Help,
        Menu::Maps,
        Menu::Modes,
        Menu::Assets,
        Menu::Devices,
        Menu::Account,
        Menu::CommandBar,
    ];

    pub const fn title(self) -> &'static str {
        match self {
            Menu::Studio => crate::brand::PRODUCT,
            Menu::File => "File",
            Menu::Edit => "Edit",
            Menu::View => "View",
            Menu::Go => "Go",
            Menu::Game => "Game",
            Menu::Tools => "Tools",
            Menu::Window => "Window",
            Menu::Help => "Help",
            Menu::Maps => "Maps",
            Menu::Modes => "Modes",
            Menu::Assets => "Assets",
            Menu::Devices => "Devices",
            Menu::Account => "Account",
            Menu::CommandBar => "Command bar",
        }
    }

    /// A menu of the menu bar (the system's on macOS), not of the bar.
    pub const fn native(self) -> bool {
        matches!(
            self,
            Menu::Studio | Menu::File | Menu::Edit | Menu::View | Menu::Go | Menu::Game | Menu::Tools | Menu::Window | Menu::Help
        )
    }

    /// One of the bar's ribbons (`ui::bar::catalogue_menu`).
    pub const fn ribbon(self) -> bool {
        matches!(self, Menu::Maps | Menu::Modes | Menu::Assets)
    }

    /// Where the menu sits in [`Menu::ALL`].
    pub fn rank(self) -> usize {
        Self::ALL.iter().position(|m| *m == self).unwrap_or(Self::ALL.len())
    }
}

/// The groups of a menu bar menu that are submenus; every other group is
/// a section between rules.
pub(crate) const SUBMENUS: &[(Menu, &str)] = &[
    (Menu::File, "New"),
    (Menu::File, "Open"),
    (Menu::File, "Import"),
    (Menu::File, "Export"),
    (Menu::View, "Gizmo"),
    (Menu::View, "Snapping"),
    (Menu::View, "Layout"),
];

/// The system's own items, which AppKit runs down the responder chain.
/// About is ick's own window ([`WindowItem::About`]), not AppKit's panel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum System {
    Hide,
    HideOthers,
    ShowAll,
    Minimize,
    Zoom,
    BringAllToFront,
}

/// The key a command shows: a row of the shortcut table the shell runs,
/// or one a panel runs itself, named by its label. Never a chord.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bind {
    None,
    Shell(K),
    Panel(&'static str),
}

/// What a command runs.
#[derive(Clone, Copy)]
pub(crate) enum Run {
    /// The window runs it (a file dialog, the viewport, the game link, a
    /// panel of the window): `shell.menu` queues it for the next frame.
    Window(WindowItem),
    /// One of [`MenuCommand`]'s actions.
    Command(MenuCommand),
    /// Opens the page with this key (`shell.open {page}`).
    Page(&'static str),
    /// A Content row (`ui::content_rows`).
    Row(Row),
    /// An action of the app.
    Act(fn(&App) -> Action),
    /// Cut, Copy and Paste: for the panel that has the keyboard, so only
    /// the menus run them.
    Clip(K),
    /// AppKit's own.
    System(System),
    /// Agent methods (`shell.menu` answers with the first).
    Methods(&'static [&'static str]),
}

/// One command.
#[derive(Clone, Copy)]
pub(crate) struct Def {
    pub id: &'static str,
    /// Its one label, in every menu, the command bar and `shell.menus`.
    pub label: &'static str,
    /// What it does, in one line of 60 characters or fewer.
    pub explain: &'static str,
    pub icon: &'static str,
    pub menu: Menu,
    /// A ribbon's group, a menu bar menu's submenu or section; "" for
    /// none.
    pub group: &'static str,
    pub key: Bind,
    pub run: Run,
    /// Why it is off now, beyond what [`Run`] says; `None` when it applies.
    pub when: fn(&App) -> Option<String>,
    /// Whether the ribbons and the command bar show it to this editor
    /// (Playlists: a Live admin's alone); `shell.menus` lists it either
    /// way, off with [`Def::when`]'s reason.
    pub shown: fn(&App) -> bool,
}

impl Def {
    const fn key(self, key: K) -> Def {
        Def { key: Bind::Shell(key), ..self }
    }

    const fn panel_key(self, label: &'static str) -> Def {
        Def { key: Bind::Panel(label), ..self }
    }

    const fn when(self, when: fn(&App) -> Option<String>) -> Def {
        Def { when, ..self }
    }

    /// A Live admin's alone: hidden from anyone else, and off with why.
    const fn admin(self) -> Def {
        Def { when: live_admin_off, shown: live_admin, ..self }
    }

    /// The key as the menus write it (`Shift+Cmd+S`); empty for none.
    pub fn shortcut(&self) -> String {
        match self.key {
            Bind::None => String::new(),
            Bind::Shell(k) => shortcuts::text(k),
            Bind::Panel(label) => shortcuts::panel_text(label),
        }
    }

    /// Its place in words: `Maps`, `File › Export`, `Game › Inspect`.
    pub fn place(&self) -> String {
        if self.group.is_empty() {
            self.menu.title().to_owned()
        } else {
            format!("{} \u{203a} {}", self.menu.title(), self.group)
        }
    }

    /// Shown in menus and found by the command bar and `shell.menus`.
    /// Cut, Copy, Paste and the system's items are the menu bar's only.
    pub fn listed(&self) -> bool {
        !matches!(self.run, Run::Clip(_) | Run::System(_))
    }
}

const fn def(id: &'static str, menu: Menu, group: &'static str, icon: &'static str, label: &'static str, explain: &'static str, run: Run) -> Def {
    Def { id, label, explain, icon, menu, group, key: Bind::None, run, when: always, shown: everyone }
}

fn always(_: &App) -> Option<String> {
    None
}

fn everyone(_: &App) -> bool {
    true
}

fn live_admin(app: &App) -> bool {
    app.live_account.is_admin()
}

fn live_admin_off(app: &App) -> Option<String> {
    (!live_admin(app)).then(|| "Sign in to Live as an admin first".to_owned())
}

fn scenario(app: &App) -> Option<String> {
    (!app.session.is_open()).then(|| "Open a scenario first".to_owned())
}

fn water(app: &App) -> Option<String> {
    (!app.session.is_open()).then(|| "Open a scenario first: the water is the level's".to_owned())
}

fn world_open(app: &App) -> Option<String> {
    (!app.tabs().iter().any(|t| t.doc == Doc::Map)).then(|| "Open a scenario first".to_owned())
}

fn tabs(app: &App) -> Option<String> {
    (app.strip_pages().len() < 2).then(|| "Only one tab is open".to_owned())
}

/// The same pinned pages stay open from the menu, keyboard and strip.
fn closable(app: &App) -> Option<String> {
    match app.front_page() {
        Page::Doc(Doc::Map) | Page::World => Some("World is pinned: File > Close scenario closes it".to_owned()),
        Page::Link(link) => link.close_off().map(str::to_owned),
        Page::Doc(_) => None,
        page => Some(format!("{} stays open", app.page_title(page))),
    }
}

fn preview(app: &App) -> Option<String> {
    match app.front_doc() {
        None => Some("Open a document to preview first".to_owned()),
        Some(doc) => app.in_game_off(doc),
    }
}

fn forge(_: &App) -> Action {
    Action::OpenForge
}

fn lightmaps(_: &App) -> Action {
    Action::OpenLightmaps
}

fn game_content(_: &App) -> Action {
    Action::GameSetup(SetupAction::Hub(true))
}

fn close_page(_: &App) -> Action {
    Action::ClosePage
}

fn close_others(_: &App) -> Action {
    Action::CloseBatch(None, crate::app::shell::CloseBatch::Others)
}

fn others_saved(app: &App) -> Option<String> {
    let Some(doc) = app.front_doc() else {
        return Some("Bring a document to the front first".to_owned());
    };
    app.batch_close_off(doc, crate::app::shell::CloseBatch::Others).map(str::to_owned)
}

fn reopen_closed(_: &App) -> Action {
    Action::ReopenClosed
}

fn reopenable(app: &App) -> Option<String> {
    app.reopen_off().map(str::to_owned)
}

fn firefight(_: &App) -> Action {
    Action::GameSetup(SetupAction::OpenMode(MapMode::Firefight))
}

fn siege(_: &App) -> Action {
    Action::GameSetup(SetupAction::OpenMode(MapMode::Siege))
}

fn new_cinematic(_: &App) -> Action {
    Action::OpenCinematicDrafts { create: true }
}

fn cinematic_drafts(_: &App) -> Action {
    Action::OpenCinematicDrafts { create: false }
}

fn preview_in_game(app: &App) -> Action {
    Action::PreviewInGame(app.front_doc())
}

fn place_water(_: &App) -> Action {
    Action::PlaceWater
}

fn path_tool(_: &App) -> Action {
    Action::PathTool(true)
}

/// The page `by` tabs along the strip from the one in front, wrapping.
fn step_tab(app: &App, by: isize) -> Action {
    let pages = app.strip_pages();
    let front = app.front_page();
    let at = pages.iter().position(|p| *p == front).unwrap_or(0) as isize;
    let n = pages.len().max(1) as isize;
    let page = pages.get((at + by).rem_euclid(n) as usize).copied().unwrap_or(Page::World);
    Action::OpenPage(app.page_key(page))
}

fn next_tab(app: &App) -> Action {
    step_tab(app, 1)
}

fn previous_tab(app: &App) -> Action {
    step_tab(app, -1)
}

use Menu as M;
use Run as R;
use WindowItem as W;

/// Every command, menu by menu in the bar's order, each group's rows in
/// their order.
pub(crate) const CATALOGUE: &[Def] = &[
    // Studio.
    def("about", M::Studio, "", i::INFO, concat!("About ", crate::product!()), "The version and the credits", R::Window(W::About)),
    def("hide", M::Studio, "Hide", i::EYE, concat!("Hide ", crate::product!()), "Hide ick's windows", R::System(System::Hide)),
    def("hide-others", M::Studio, "Hide", i::EYE, "Hide Others", "Hide the other apps' windows", R::System(System::HideOthers)),
    def("show-all", M::Studio, "Hide", i::EYE, "Show All", "Show every app's windows", R::System(System::ShowAll)),
    def("quit", M::Studio, "Quit", i::CLOSE, concat!("Quit ", crate::product!()), "Close ick, asking about unsaved edits", R::Command(MenuCommand::Quit)).key(K::Quit),
    // File: open, save, export, Close scenario.
    def("new-asset", M::File, "New", i::IMAGE, "New picture...", "Create a texture, icon, decal or sprite", R::Window(W::NewAsset)),
    def("import-mesh", M::File, "New", i::FOLDER_OPEN, "New scenario from mesh...", "Build a scenario around a GLB, glTF or OBJ mesh", R::Window(W::ImportMesh)),
    def("open-source", M::File, "Open", i::FOLDER_OPEN, "Open disc or map...", "Open a disc image or a .map file", R::Window(W::OpenSource)).key(K::OpenSource),
    def("open-folder", M::File, "Open", i::FOLDER, "Open maps folder...", "Open a folder of .map files", R::Window(W::OpenFolder)),
    def("open-package", M::File, "Open", i::PACKAGE_OPEN, "Open package...", "A local package, or one made for the open scenario", R::Window(W::OpenPackage)),
    def("games", M::File, "Sources", i::DISC, "Games", "The discs and games in your disc folder", R::Row(Row::Games)),
    def("imports", M::File, "Sources", i::DRIVE, "Imports...", "Halo 1, 3 and Evolved conversions and gaps", R::Page("imports")),
    def("save", M::File, "Save", i::SAVE, "Save", "Save the document in front", R::Command(MenuCommand::Save)).key(K::Save),
    def("close-scenario", M::File, "Save", i::CLOSE, "Close scenario", "Close the open scenario, asking about its edits", R::Window(W::CloseScenario)),
    def("replace-structure", M::File, "Import", i::FOLDER_OPEN, "Replace structure from mesh...", "Swap the level's structure for a mesh", R::Window(W::ReplaceStructure)),
    def("import-png", M::File, "Import", i::FOLDER_OPEN, "Import PNG...", "Put a PNG into the selected bitmap layer", R::Window(W::ImportPng)),
    def("export-map", M::File, "Export", i::SAVE, "Export map...", "Write the open scenario as a .map file", R::Window(W::ExportMap)).key(K::ExportMap),
    def("export-hud", M::File, "Export", i::SAVE, "Export map with HUD edits...", "Write a .map file with the HUD's edits in it", R::Window(W::ExportHud)),
    def("export-structure", M::File, "Export", i::SAVE, "Export structure as GLB...", "Write the level's structure as a GLB mesh", R::Window(W::ExportStructure)),
    def("export-png", M::File, "Export", i::SAVE, "Export PNG...", "Write the selected bitmap layer as a PNG", R::Window(W::ExportPng)),
    // The New picture dialog's Codex rows: agent methods.
    def("codex-status", M::File, "New picture", i::SPARKLES, "Codex status", "Whether Codex is signed in and ready", R::Methods(&["codex.status"])),
    def("codex-sign-in", M::File, "New picture", i::SPARKLES, "Codex: Sign in", "Sign Codex in for picture generation", R::Methods(&["codex.sign_in"])),
    def("codex-sign-out", M::File, "New picture", i::SPARKLES, "Codex: Sign out", "Sign Codex out on this Mac", R::Methods(&["codex.sign_out"])),
    def("codex-test", M::File, "New picture", i::SPARKLES, "Codex: Test", "Make one small picture to test Codex", R::Methods(&["codex.test"])),
    def("codex", M::File, "New picture", i::SPARKLES, "Codex", "The New picture dialog's Codex settings", R::Methods(&["codex.status", "codex.model", "codex.sign_in", "codex.sign_out", "codex.test", "asset.new.open"])),
    // Edit: follows the keyboard's focus.
    def("undo", M::Edit, "", i::UNDO, "Undo", "Undo the last edit of the focused document", R::Command(MenuCommand::Undo)).key(K::Undo),
    def("redo", M::Edit, "", i::REDO, "Redo", "Redo the edit undone last", R::Command(MenuCommand::Redo)).key(K::Redo),
    def("cut", M::Edit, "Clipboard", i::COPY, "Cut", "Cut from the focused panel", R::Clip(K::Cut)).key(K::Cut),
    def("copy", M::Edit, "Clipboard", i::COPY, "Copy", "Copy from the focused panel", R::Clip(K::Copy)).key(K::Copy),
    def("paste", M::Edit, "Clipboard", i::COPY, "Paste", "Paste into the focused panel", R::Clip(K::Paste)).key(K::Paste),
    def("duplicate", M::Edit, "Selection", i::COPY, "Duplicate", "Copy the selected placements in place", R::Command(MenuCommand::Duplicate)).key(K::Duplicate),
    def("delete", M::Edit, "Selection", i::TRASH, "Delete", "Delete the selected placements", R::Command(MenuCommand::Delete)).key(K::Delete),
    def("snap-to-ground", M::Edit, "Selection", i::MOVE, "Snap to ground", "Put the selection on the surface below it", R::Command(MenuCommand::SnapToGround)).key(K::SnapToGround),
    def("allow-growth", M::Edit, "Write rules", i::SHIELD, "Allow growing full blocks", "Let a full block grow past what the map had", R::Command(MenuCommand::AllowGrowth)),
    def("allow-unverified-geometry", M::Edit, "Write rules", i::SHIELD, "Allow unverified geometry writes", "Write geometry no check has passed yet", R::Command(MenuCommand::AllowUnverifiedGeometry)),
    // View.
    def("frame-all", M::View, "Frame", i::MAXIMIZE, "Frame scenario", "Fit the whole level in the viewport", R::Command(MenuCommand::FrameAll)).key(K::FrameAll),
    def("focus-selected", M::View, "Frame", i::FOCUS, "Frame selection", "Fit the selection in the viewport", R::Command(MenuCommand::FocusSelected)).key(K::Frame),
    def("move-gizmo", M::View, "Gizmo", i::MOVE, "Move gizmo", "The gizmo moves the selection", R::Window(W::Move)).key(K::Take(WorldTool::Move)),
    def("rotate-gizmo", M::View, "Gizmo", i::ROTATE, "Rotate gizmo", "The gizmo turns the selection", R::Window(W::Rotate)).key(K::Take(WorldTool::Rotate)),
    def("scale-gizmo", M::View, "Gizmo", i::MAXIMIZE, "Scale gizmo", "The gizmo sizes the selection", R::Window(W::Scale)).key(K::Take(WorldTool::Scale)),
    def("local-axes", M::View, "Gizmo", i::CROSSHAIR, "Gizmo in local axes", "The gizmo follows the selection's own axes", R::Window(W::Local)).key(K::LocalAxes),
    def("snap-grid", M::View, "Snapping", i::CROSSHAIR, "Snap to grid", "Moves land on the grid's steps", R::Window(W::SnapGrid)),
    def("snap-angles", M::View, "Snapping", i::ROTATE, "Snap angles", "Turns land on the angle steps", R::Window(W::SnapAngles)),
    def("slide-ground", M::View, "Snapping", i::MOUNTAIN, "Slide along the ground", "Moved placements keep to the ground", R::Window(W::SlideGround)),
    def("overlay", M::View, "Show", i::LAYERS, "Halo 1 overlay", "Show the Halo 1 level over this one", R::Command(MenuCommand::Overlay)),
    def("light-lens", M::View, "Show", i::SPARKLES, "Environment", "The level's sky, water, lighting and Bake", R::Window(W::LightLens)).key(K::LightLens),
    def("review", M::View, "Show", i::CHECK, "Review", "The review queue in the drawer", R::Window(W::Review)),
    def("chat", M::View, "Show", i::TERMINAL, "Chat", "The Chat in the Console", R::Window(W::Chat)),
    // The three fixed regions (`app::dock::Dock`): `layout.set` sets the same.
    def("lock-layout", M::View, "Layout", i::SHIELD, "Lock layout", "Keep the side panel and the drawer as they are", R::Window(W::LockLayout)),
    def("side-panel", M::View, "Layout", i::SLIDERS, "Side panel", "Show the Inspector and the World's tools", R::Window(W::SidePanel)),
    def("dock-side", M::View, "Layout", i::MOVE, "Side panel on the other edge", "Move the side panel to the other edge", R::Window(W::DockSide)),
    def("reset-layout", M::View, "Layout", i::UNDO, "Reset layout", "Put the side panel and the drawer back as they start", R::Window(W::ResetLayout)),
    // Go: Home, the history and the tabs.
    def("command-bar", M::Go, "Find", i::COMMAND, "Command bar...", "Go to anything, run any command", R::Window(W::CommandBar)).key(K::CommandBar),
    def("quick-open", M::Go, "Find", i::SEARCH, "Quick open...", "Open a level, tag, package or voice by name", R::Window(W::QuickOpen)).key(K::Palette),
    def("home", M::Go, "Pages", i::FOLDER_OPEN, "Home", "Your maps, packages and the disc's levels", R::Page("home")).key(K::Home),
    def("world", M::Go, "Pages", i::MAP, "World", "The open level's viewport and tools", R::Page("world")).when(world_open),
    def("back", M::Go, "History", i::SKIP_BACK, "Back", "What the editor showed before", R::Window(W::Back)).key(K::ChainBack),
    def("forward", M::Go, "History", i::SKIP_FORWARD, "Forward", "Forward again along the history", R::Window(W::Forward)).key(K::ChainForward),
    def("next-tab", M::Go, "Tabs", i::SKIP_FORWARD, "Next tab", "The tab to the right of the one in front", R::Act(next_tab)).key(K::NextPage).when(tabs),
    def("previous-tab", M::Go, "Tabs", i::SKIP_BACK, "Previous tab", "The tab to the left of the one in front", R::Act(previous_tab)).key(K::PreviousPage).when(tabs),
    def("close-page", M::Go, "Tabs", i::CLOSE, "Close page", "Close the page in front, asking about its edits", R::Act(close_page)).key(K::ClosePage).when(closable),
    def("close-others", M::Go, "Tabs", i::CLOSE, "Close others", "Close other saved documents; edits stay", R::Act(close_others)).key(K::CloseOthers).when(others_saved),
    def("reopen-closed", M::Go, "Tabs", i::UNDO, "Reopen closed tab", "Bring back the tag tab closed last", R::Act(reopen_closed)).key(K::ReopenClosed).when(reopenable),
    // Game.
    def("play", M::Game, "Run", i::PLAY, "Play", "Play the open level in the game", R::Window(W::Play)).panel_key("Play"),
    def("stop", M::Game, "Run", i::STOP, "Stop", "Stop the game and return to the editor", R::Window(W::Stop)).panel_key("Stop the game"),
    def("pause", M::Game, "Run", i::STOP, "Pause", "Hold the game where it is", R::Window(W::Pause)).panel_key("Pause or resume the game"),
    def("resume", M::Game, "Run", i::PLAY, "Resume", "Let the paused game run again", R::Window(W::Resume)),
    def("step", M::Game, "Run", i::SKIP_FORWARD, "Step", "Run the paused game a few ticks", R::Window(W::Step)),
    def("game-edit", M::Game, "Run", i::PENCIL_RULER, "Edit", "Send edits to the running game as they are made", R::Window(W::Edit)),
    def("preview-in-game", M::Game, "Run", i::SEND, "Preview in game", "Show the document in front in the running game", R::Act(preview_in_game)).key(K::PreviewInGame).when(preview),
    def("pause-while-editing", M::Game, "Switches", i::STOP, "Pause the game while I edit", "Hold the game while an edit is in hand", R::Window(W::PauseEditing)),
    def("game-audio", M::Game, "Switches", i::SOUND, "Game audio", "Hear the running game in ick", R::Window(W::GameAudio)),
    def("aim-select", M::Game, "Switches", i::CROSSHAIR, "Aim select", "Select what the player aims at in the game", R::Window(W::AimSelect)),
    def("game-start-background", M::Game, "Start the game", i::PLAY, "Start the game in the background", "At rest behind the level, ready for Play", R::Window(W::GameInBackground)),
    def("game-start-play", M::Game, "Start the game", i::PLAY, "Start the game on Play", "Opening a level draws it with no game", R::Window(W::GameOnPlay)),
    def("game-start-never", M::Game, "Start the game", i::STOP, "Never start the game", "Levels are drawn and edited with no game", R::Window(W::GameNever)),
    def("engine-patches", M::Game, "Engine", i::DIFF, "Pending edits", "The edits the running engine has not taken yet", R::Row(Row::EnginePatches)),
    def("engine-session", M::Game, "Inspect", i::GAMEPAD, "Session", "The running game: its link, state and timing", R::Page("session")),
    def("engine-rendering", M::Game, "Inspect", i::GAUGE, "Rendering", "Render passes, each with Off and Solo", R::Page("rendering")),
    def("engine-objects", M::Game, "Inspect", i::BOXES, "Objects", "The objects alive in the running game", R::Page("objects")),
    def("engine-vr", M::Game, "Inspect", i::GLASSES, "VR", "Hands, grips and test scenes in a headset", R::Page("vr")),
    // Tools.
    def("kit", M::Tools, "", i::PALETTE, "Component kit", "Every part of the window in every state", R::Page("kit")),
    // Window.
    def("minimize", M::Window, "", i::MAXIMIZE, "Minimize", "Put the window in the Dock", R::System(System::Minimize)),
    def("zoom", M::Window, "", i::MAXIMIZE, "Zoom", "Fill the screen with the window", R::System(System::Zoom)),
    def("bring-all-to-front", M::Window, "Front", i::LAYERS, "Bring All to Front", "Every ick window in front", R::System(System::BringAllToFront)),
    // Help.
    def("cheat-sheet", M::Help, "", i::COMMAND, "Keyboard shortcuts", "Every key, from the one shortcut table", R::Window(W::CheatSheet)).key(K::CheatSheet),
    // Maps: the levels.
    def("maps", M::Maps, "", i::MAP, "Scenarios", "Open a scenario, or close the open one", R::Row(Row::Maps)),
    def("new-map", M::Maps, "", i::MAP_PLUS, "New scenario...", "Name a scenario, pick a starter and build it", R::Window(W::NewMap)),
    def("forge", M::Maps, "", i::PENCIL_RULER, "Forge", "Edit the open level as a map variant", R::Act(forge)).when(scenario),
    def("lightmaps", M::Maps, "", i::SPARKLES, "Lightmaps", "Each BSP's lightmap, its shading, and Bake", R::Act(lightmaps)).when(scenario),
    // Modes: what a game is played as.
    def("game-content", M::Modes, "", i::SWORDS, "Game types", "Every game type, its presets and its script", R::Act(game_content)),
    def("skulls", M::Modes, "", i::SHIELD, "Skulls", "Skull sets: which are on and what they do", R::Page("skulls")),
    def("campaigns", M::Modes, "", i::FLAG, "Campaigns", "Ordered missions of Halo 1, 2 and 3 levels", R::Page("campaigns")),
    def("firefight", M::Modes, "", i::USERS, "Firefight", "Waves, drops and crates on a multiplayer map", R::Act(firefight)),
    def("siege", M::Modes, "", i::FLAG, "Siege", "Phases, sites and gates on a multiplayer map", R::Act(siege)),
    def("rules-script", M::Modes, "", i::TERMINAL, "Rules script", "Write and check a .rules game type script", R::Page("rules")),
    def("playlists", M::Modes, "", i::LOG, "Playlists", "The playlists Live serves: maps and variants", R::Page("playlists")).admin(),
    // Assets: the library, the interface and the workbenches.
    def("tags", M::Assets, "", i::TREE, "Tag library", "Every tag in the store, across all maps", R::Page("tags")),
    def("text", M::Assets, "", i::LANGUAGES, "Strings", "Search and edit the maps' strings and labels", R::Page("strings")),
    def("fonts", M::Assets, "", i::TYPE, "Fonts", "Edit the game's fonts, glyph by glyph", R::Page("fonts")),
    def("engine-ui", M::Assets, "", i::MAXIMIZE, "UI screens", "Lay out and check the game's screens", R::Page("ui")),
    def("engine-hud", M::Assets, "", i::SLIDERS, "HUD", "The in-game HUD: meters, reticles and text", R::Page("hud")),
    def("pose", M::Assets, "", i::RUN, "Pose", "Pose a character and its face, drawn live", R::Page("pose")),
    def("extract", M::Assets, "", i::PACKAGE_OPEN, "Extract", "Write tags out as glb, wav, png and json", R::Page("extract")),
    def("films", M::Assets, "", i::FILM, "Captures", "Films, screenshots and Theater's clips", R::Page("films")),
    // Devices: one tab.
    def("device-builds", M::Devices, "", i::MONITOR_SMARTPHONE, "Devices", "Build, install and debug for Apple devices, Quest and Xbox", R::Window(W::DeviceBuilds)),
    // Account.
    def("account", M::Account, "", i::USERS, "Live account", "Your h2 Live account: sign in to put things in it", R::Methods(&["live.status", "live.sign_in", "live.sign_out"])),
    // The command bar's own.
    def("all", M::CommandBar, "", i::FOLDER_OPEN, "Clear tag filters", "Show all tags in the library", R::Row(Row::All)),
    def("check", M::CommandBar, "", i::SHIELD_CHECK, "Check", "Check the open documents for problems", R::Command(MenuCommand::Check)),
    def("save-playlist", M::CommandBar, "", i::SAVE, "Save playlist file", "Save the playlist file in the edit target package", R::Command(MenuCommand::SavePlaylist)),
    def("export-playlist", M::CommandBar, "", i::SAVE, "Export playlist file...", "Write the open playlists to a file", R::Window(W::ExportPlaylist)),
    def("new-cinematic", M::CommandBar, "", i::CLAPPERBOARD, "New cinematic", "Start a cinematic draft in the open level", R::Act(new_cinematic)),
    def("cinematic-drafts", M::CommandBar, "", i::CLAPPERBOARD, "Cinematic drafts", "The open level's cinematic drafts", R::Act(cinematic_drafts)),
    def("place-water", M::CommandBar, "", i::MOUNTAIN, "Place water", "The Environment tool's water: draw a lake or sea", R::Act(place_water)).when(water),
    def("path-tool", M::CommandBar, "", i::BOXES, "Draw a path", "Repeat pieces along a curve you draw on the level", R::Act(path_tool)).when(scenario),
];

/// Ids the menus had before, and the command each is now.
pub(crate) const RENAMED: &[(&str, &str)] = &[
    // The cut Rules menu's Game content (the Browse rules dialog before it).
    ("game-modes", "game-content"),
    // Game variants and Clips only led into Game types and Captures.
    ("game-variants", "game-content"),
    ("clips", "films"),
];

/// The command `id` names: its id or an id it had before.
pub(crate) fn find(id: &str) -> Option<&'static Def> {
    let id = RENAMED.iter().find(|(old, _)| *old == id).map_or(id, |(_, new)| *new);
    CATALOGUE.iter().find(|d| d.id == id)
}

/// The command `id`; a missing one is a bug of the caller.
pub(crate) fn get(id: &str) -> &'static Def {
    find(id).unwrap_or_else(|| panic!("no command {id:?}"))
}

/// The command a window item is.
pub(crate) fn window(item: WindowItem) -> &'static Def {
    CATALOGUE
        .iter()
        .find(|d| matches!(d.run, Run::Window(w) if w == item))
        .unwrap_or_else(|| panic!("{item:?} has no command"))
}

/// The command a shell key runs: its row of the shortcut table names it
/// ([`Bind::Shell`]).
pub(crate) fn keyed(k: K) -> Option<&'static Def> {
    CATALOGUE.iter().find(|d| d.key == Bind::Shell(k))
}

/// The command a [`MenuCommand`] is.
pub(crate) fn command(c: MenuCommand) -> &'static Def {
    CATALOGUE
        .iter()
        .find(|d| matches!(d.run, Run::Command(m) if m == c))
        .unwrap_or_else(|| panic!("{c:?} has no command"))
}

/// A menu's groups in order, each with its ids in order.
pub(crate) fn groups(menu: Menu) -> Vec<(&'static str, Vec<&'static str>)> {
    let mut out: Vec<(&'static str, Vec<&'static str>)> = Vec::new();
    for d in CATALOGUE.iter().filter(|d| d.menu == menu) {
        match out.iter_mut().find(|(g, _)| *g == d.group) {
            Some((_, ids)) => ids.push(d.id),
            None => out.push((d.group, vec![d.id])),
        }
    }
    out
}

/// A ribbon's groups as this editor sees them: [`groups`] without the
/// rows it is not shown ([`Def::shown`]), and without a group left empty.
pub(crate) fn shown_groups(app: &App, menu: Menu) -> Vec<(&'static str, Vec<&'static str>)> {
    let mut out = groups(menu);
    for (_, ids) in &mut out {
        ids.retain(|id| (get(id).shown)(app));
    }
    out.retain(|(_, ids)| !ids.is_empty());
    out
}

/// Why `d` cannot run now, in the editor's words; `None` when it can.
/// A window item's reason is the one the window published last frame
/// (`Studio::service_window_menu`).
pub(crate) fn off(app: &App, d: &Def) -> Option<String> {
    if let Some(why) = (d.when)(app) {
        return Some(why);
    }
    match d.run {
        Run::Window(item) => (!app.window_menus.enabled.contains(&item))
            .then(|| app.window_menus.reason(item).unwrap_or("Open the ick window first").to_owned()),
        Run::Command(c) => {
            let item = c.item(app);
            match item.action {
                Some(_) => None,
                None => Some(item.off.unwrap_or("Not available now").to_owned()),
            }
        }
        Run::Row(row) => row.needs_scenario().filter(|_| !app.session.is_open()).map(str::to_owned),
        Run::Page(_) | Run::Act(_) | Run::Clip(_) | Run::System(_) | Run::Methods(_) => None,
    }
}

/// The action `d` runs now, when it is one and applies. A window item,
/// Cut, Copy, Paste and the system's items are the window's to run.
pub(crate) fn action(app: &App, d: &Def) -> Option<Action> {
    if off(app, d).is_some() {
        return None;
    }
    match d.run {
        Run::Command(c) => c.item(app).action,
        Run::Page(key) => Some(Action::OpenPage(key.to_owned())),
        Run::Row(row) => Some(Action::Row(row)),
        Run::Act(f) => Some(f(app)),
        Run::Window(_) | Run::Clip(_) | Run::System(_) | Run::Methods(_) => None,
    }
}

/// Whether `d` opens the page in front: a menu marks it current. Every
/// Rules tab is a page of its own, so its key in front says so
/// (docs/apps/studio/frame.md, "Pages and focus").
pub(crate) fn current(app: &App, d: &Def) -> bool {
    use crate::app::game_setup::game_content::KIND;
    let front = app.page_key(app.front_page());
    match (d.run, d.id) {
        (_, "game-content") => front == KIND,
        // The game type page is keyed by its game type while one is open.
        (_, "rules-script") => front == "rules" || front.starts_with("game-type:"),
        (Run::Page(key), _) => front == key,
        (_, "games") => front == "games",
        (_, "maps") => front == "world",
        (_, "forge") => front == d.id,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    /// Every id `shell.menus` listed before the menus were redone.
    const OLD_IDS: &[&str] = &[
        "new-map", "new-asset", "open-source", "open-folder", "export-map", "close-scenario", "open-package",
        "device-builds", "export-hud", "import-mesh", "replace-structure", "export-structure", "import-png",
        "export-png", "export-playlist", "command-bar", "quick-open", "move-gizmo",
        "rotate-gizmo", "scale-gizmo", "local-axes", "snap-grid", "snap-angles", "slide-ground", "light-lens",
        "play", "stop", "pause-while-editing", "game-audio", "aim-select", "pause", "resume", "step",
        "game-edit", "maps", "game-modes", "firefight", "siege", "rules-script", "game-variants", "forge",
        "skulls", "campaigns", "text", "games", "films", "all", "tags", "lightmaps", "imports",
        "fonts", "engine-vr", "engine-ui", "engine-hud", "engine-session", "engine-rendering",
        "engine-objects", "engine-patches", "new-cinematic", "cinematic-drafts", "preview-in-game",
        "codex-status", "codex-sign-in", "codex-sign-out", "codex-test", "codex", "account",
    ];

    /// Every old id resolves to one command in one place, and the cut
    /// menus (Workspace, Rules) hold nothing.
    #[test]
    fn every_old_menu_id_resolves_to_one_new_place() {
        for old in OLD_IDS {
            let found: Vec<&Def> = CATALOGUE.iter().filter(|d| Some(d.id) == find(old).map(|f| f.id)).collect();
            assert_eq!(found.len(), 1, "{old}");
        }
        assert_eq!(find("game-modes").map(|d| d.id), Some("game-content"));
        for (old, new) in RENAMED {
            assert!(CATALOGUE.iter().all(|d| d.id != *old), "{old} is renamed, not kept");
            assert!(find(new).is_some(), "{old} names {new}");
        }
    }

    /// An id is in one menu and one group: ids, and labels in any case,
    /// are unique, so a label names one command everywhere.
    #[test]
    fn no_id_sits_in_two_menus_and_each_label_is_one_command() {
        let mut ids = HashSet::new();
        let mut labels = HashSet::new();
        for d in CATALOGUE {
            assert!(ids.insert(d.id), "{} is listed twice", d.id);
            assert!(labels.insert(d.label.to_lowercase()), "{:?} names two commands", d.label);
            assert!(!d.icon.is_empty() && !d.label.is_empty(), "{}", d.id);
            let n = d.explain.chars().count();
            assert!((1..=60).contains(&n) && !d.explain.contains('\n'), "{}: {n} characters", d.id);
            // The ribbon's 300 pt column shows about 44 characters of a
            // caption before it cuts one (`controls::ribbon::COLUMN`).
            if d.menu.ribbon() {
                assert!(n <= 44, "{}: {n} characters cut in the ribbon's column", d.id);
            }
        }
        // A menu's groups are contiguous: a group never comes back later.
        for menu in Menu::ALL {
            let mut seen: Vec<&str> = Vec::new();
            for d in CATALOGUE.iter().filter(|d| d.menu == menu) {
                if seen.last() != Some(&d.group) {
                    assert!(!seen.contains(&d.group), "{} {} comes back at {}", menu.title(), d.group, d.id);
                    seen.push(d.group);
                }
            }
        }
        // The menus come in the bar's order.
        let ranks: Vec<usize> = CATALOGUE.iter().map(|d| d.menu.rank()).collect();
        assert!(ranks.windows(2).all(|w| w[0] <= w[1]));
    }

    /// No key is shown on two commands, every key a command shows is a
    /// row of the one table that runs that command, and the table itself
    /// refuses a chord bound twice (`shortcuts::clashes`).
    #[test]
    fn no_shortcut_is_bound_twice() {
        let mut keys: HashMap<String, &str> = HashMap::new();
        for d in CATALOGUE {
            let text = d.shortcut();
            match d.key {
                Bind::None => assert!(text.is_empty()),
                Bind::Shell(k) => {
                    let row = shortcuts::TABLE.iter().find(|s| s.run == shortcuts::Run::Shell(k));
                    let row = row.unwrap_or_else(|| panic!("{}: {k:?} has no row", d.id));
                    assert_eq!(shortcuts::resolve(row.context, row.chord), Some(k), "{}", d.id);
                }
                Bind::Panel(label) => assert!(!text.is_empty(), "{}: no panel row {label:?}", d.id),
            }
            if !text.is_empty() {
                assert!(keys.insert(text.clone(), d.id).is_none(), "{text} is on {} and {}", keys[&text], d.id);
            }
        }
        assert!(shortcuts::clashes(&shortcuts::all()).is_empty());
        // The gizmo's hints are the keys that run it.
        assert_eq!(get("scale-gizmo").shortcut(), "Shift+S");
        assert_eq!(get("local-axes").shortcut(), "Alt+X");
        assert_eq!(get("export-map").shortcut(), "Shift+Cmd+S");
        assert_eq!(get("play").shortcut(), "F5");
        assert_eq!(get("home").label, "Home");
        assert_eq!(get("home").shortcut(), "Cmd+1");
        // The strip's keys are Go > Tabs rows.
        assert_eq!(get("close-page").shortcut(), "Cmd+W");
        assert_eq!(keyed(K::NextPage).map(|d| d.id), Some("next-tab"));
    }

    /// The owner's tree: Maps, Modes and Assets, each one list with no
    /// group headings; the Game menu's Inspect and the File menu's
    /// Sources. Only Forge and Lightmaps need a scenario.
    #[test]
    fn the_ribbons_hold_the_owners_tree() {
        let app = App::new();
        let labels = |menu: Menu| -> Vec<(&str, Vec<&str>)> {
            groups(menu).into_iter().map(|(g, ids)| (g, ids.iter().map(|id| get(id).label).collect())).collect()
        };
        assert_eq!(labels(Menu::Maps), [("", vec!["Scenarios", "New scenario...", "Forge", "Lightmaps"])]);
        assert_eq!(
            labels(Menu::Modes),
            [("", vec!["Game types", "Skulls", "Campaigns", "Firefight", "Siege", "Rules script", "Playlists"])]
        );
        assert_eq!(
            labels(Menu::Assets),
            [("", vec!["Tag library", "Strings", "Fonts", "UI screens", "HUD", "Pose", "Extract", "Captures"])]
        );
        let group = |menu: Menu, name: &str| groups(menu).into_iter().find(|g| g.0 == name).map(|g| g.1);
        assert_eq!(group(Menu::Game, "Inspect").unwrap(), ["engine-session", "engine-rendering", "engine-objects", "engine-vr"]);
        assert_eq!(group(Menu::File, "Sources").unwrap(), ["games", "imports"]);
        // Playlists are a Live admin's: no row for anyone else.
        let modes = shown_groups(&app, Menu::Modes);
        assert!(!modes[0].1.contains(&"playlists"));
        assert_eq!(modes[0].1.len(), 6);
        assert!(crate::app::commands::menu_bar::entries(&app).iter().all(|r| r.id != "menu:playlists"));
        // Only Forge and Lightmaps wait on a scenario.
        for menu in [Menu::Maps, Menu::Modes, Menu::Assets] {
            for d in CATALOGUE.iter().filter(|d| d.menu == menu && d.id != "playlists") {
                let needs = matches!(d.id, "forge" | "lightmaps");
                assert_eq!((d.when)(&app).is_some(), needs, "{}", d.id);
            }
        }
        assert_eq!(action(&app, get("pose")), Some(Action::OpenPage("pose".into())));
        assert_eq!(groups(Menu::Devices)[0].1, ["device-builds"]);
        // Every group a menu bar menu names as a submenu has rows.
        for (menu, group) in SUBMENUS {
            assert!(CATALOGUE.iter().any(|d| d.menu == *menu && d.group == *group), "{group}");
        }
    }

    /// Water is found by its word and opens the Environment tool's Place
    /// water; without a level it says why.
    #[test]
    fn the_command_bar_finds_water() {
        let app = App::new();
        let water = CATALOGUE
            .iter()
            .find(|d| d.label.to_lowercase().contains("water"))
            .expect("a water command");
        assert_eq!(water.id, "place-water");
        assert!(off(&app, water).unwrap().starts_with("Open a scenario first"));
        assert!(matches!(water.run, Run::Act(f) if f(&app) == Action::PlaceWater));
    }

    #[test]
    fn close_page_is_off_on_home_even_with_other_pages_open() {
        let mut app = App::new();
        let close = keyed(K::ClosePage).unwrap();
        assert_eq!(off(&app, close).as_deref(), Some("Home is pinned and cannot be closed"));
        app.open_page("games").unwrap();
        assert!(matches!(action(&app, close), Some(Action::ClosePage)));
        app.open_page("home").unwrap();
        assert!(action(&app, close).is_none());
        assert_eq!(off(&app, close).as_deref(), Some("Home is pinned and cannot be closed"));
    }

    /// The rows of the open scenario are off with none open and say why;
    /// pages open by their key.
    #[test]
    fn off_rows_say_why_and_pages_open_by_key() {
        let app = App::new();
        assert_eq!(off(&app, get("engine-patches")).as_deref(), Some("Open a scenario first: it is tested in one"));
        assert_eq!(off(&app, get("forge")).as_deref(), Some("Open a scenario first"));
        assert_eq!(off(&app, get("games")), None);
        // The ribbons' global pages need no scenario: only Forge and
        // Lightmaps are the open level's. The renamed ids name the same
        // commands (`RENAMED`: Game variants, Clips).
        for id in ["tags", "text", "fonts", "films", "skulls", "campaigns", "game-content"] {
            assert_eq!(off(&app, get(id)), None, "{id}");
        }
        for (old, new) in RENAMED {
            assert_eq!(get(old).id, *new, "{old}");
            assert_eq!(off(&app, get(old)), None, "{old}");
        }
        assert_eq!(off(&app, get("lightmaps")).as_deref(), Some("Open a scenario first"));
        assert_eq!(action(&app, get("text")), Some(Action::OpenPage("strings".into())));
        assert_eq!(action(&app, get("game-content")), Some(Action::GameSetup(SetupAction::Hub(true))));
        assert_eq!(action(&app, get("clips")), Some(Action::OpenPage("films".into())));
        // A window item with no window is off and says so.
        assert!(off(&app, get("open-source")).is_some());
    }

    /// Every menu row whose command has a binding shows it: a row's key
    /// is the shortcut table's chord (`Def::shortcut`), never empty for a
    /// bound row, and each shell command the table binds globally that a
    /// row runs is that row's key, so the menus teach every key.
    #[test]
    fn every_bound_row_shows_its_key() {
        for d in CATALOGUE.iter() {
            if !matches!(d.key, Bind::None) {
                assert!(!d.shortcut().is_empty(), "{} is bound but shows no key", d.id);
            }
        }
        for (id, k) in [
            ("close-page", K::ClosePage),
            ("close-others", K::CloseOthers),
            ("reopen-closed", K::ReopenClosed),
            ("next-tab", K::NextPage),
            ("previous-tab", K::PreviousPage),
        ] {
            assert_eq!(get(id).shortcut(), shortcuts::text(k), "{id}");
            assert!(!shortcuts::text(k).is_empty(), "{id} has a key");
        }
    }
}
