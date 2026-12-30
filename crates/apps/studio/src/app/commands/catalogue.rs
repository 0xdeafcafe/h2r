//! The command catalogue (docs/apps/studio/frame.md, "Menus"): every
//! command a menu, the command pane or a key runs, once, with its id, its
//! one label, its one-line explanation, its drawn icon, its key, when it applies (and why
//! not, in the editor's words) and its one place.
//!
//! Everything that shows a command reads this table: the menu bar
//! (`ui::native_menu`, in the window and, on macOS, the system's too), the
//! toolbar (`ui::shell::toolbar`), the command pane
//! (`menu_bar::entries`) and `shell.menus` (`menu_bar::listing`). A key
//! is never written here: [`Bind`] names a row of the one shortcut table
//! (`app::shortcuts`), so the hint a menu shows is the chord the keyboard
//! runs.
use map::TagId;

use super::MenuCommand;
use super::menu_bar::WindowItem;
use crate::app::asset_maker::New;
use crate::app::game_setup::{MapMode, SetupAction};
use crate::app::own_tags::{self, OwnAction};
use crate::app::picture_actions::Subject;
use crate::app::shell::Page;
use crate::app::shortcuts::{self, Command as K};
use crate::app::world_tool::WorldTool;
use crate::app::{Action, App, Doc};
use crate::theme::Theme;
use crate::ui::content_rows::{Reference, Row};
use crate::ui::kit::icon::Icon;
use crate::ui::picture_actions;

/// The menus, in the order the menu bar draws them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Menu {
    /// The system's menu named after the product. The window has none: it
    /// keeps About in Help and Quit in File.
    Studio,
    File,
    Edit,
    View,
    /// The open level: which one, its light, and what is made on it.
    Level,
    /// The Library, and the game's words, fonts and screens.
    Tag,
    /// Running the game, and what it is played as.
    Game,
    /// Poses, cinematics and films.
    Animate,
    /// Checks, devices, the Live account, and what ick is made of.
    Tools,
    Window,
    Help,
}

impl Menu {
    pub const ALL: [Menu; 11] = [
        Menu::Studio,
        Menu::File,
        Menu::Edit,
        Menu::View,
        Menu::Level,
        Menu::Tag,
        Menu::Game,
        Menu::Animate,
        Menu::Tools,
        Menu::Window,
        Menu::Help,
    ];

    pub const fn title(self) -> &'static str {
        match self {
            Menu::Studio => crate::brand::PRODUCT,
            Menu::File => "File",
            Menu::Edit => "Edit",
            Menu::View => "View",
            Menu::Level => "Level",
            Menu::Tag => "Tag",
            Menu::Game => "Game",
            Menu::Animate => "Animate",
            Menu::Tools => "Tools",
            Menu::Window => "Window",
            Menu::Help => "Help",
        }
    }

    /// Its title with the letter that opens it marked, each a letter of
    /// its own.
    pub const fn marked(self) -> &'static str {
        match self {
            Menu::Studio => crate::brand::PRODUCT,
            Menu::File => "&File",
            Menu::Edit => "&Edit",
            Menu::View => "&View",
            Menu::Level => "&Level",
            Menu::Tag => "&Tag",
            Menu::Game => "&Game",
            Menu::Animate => "&Animate",
            Menu::Tools => "T&ools",
            Menu::Window => "&Window",
            Menu::Help => "&Help",
        }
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
    (Menu::View, "Snapping"),
    (Menu::View, "Layout"),
    (Menu::View, "Theme"),
    (Menu::Level, "Land"),
    (Menu::Level, "People and events"),
    (Menu::Game, "Control"),
    (Menu::Game, "Live editing"),
    (Menu::Game, "Game types"),
    (Menu::Game, "Switches"),
    (Menu::Game, "Running game"),
    (Menu::Tools, "Write rules"),
    (Menu::Tools, "Materials"),
    (Menu::Game, "Start the game"),
    (Menu::Game, "Inspect"),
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
    /// Takes a tool of the World in hand.
    Tool(WorldTool),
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
    /// Its one label, in every menu, the command pane and `shell.menus`.
    pub label: &'static str,
    /// What it does, in one line of 60 characters or fewer.
    pub explain: &'static str,
    /// The drawn kit icon, when the item has one.
    pub icon: Option<Icon>,
    pub menu: Menu,
    /// The menu's submenu or section; "" for none.
    pub group: &'static str,
    pub key: Bind,
    pub run: Run,
    /// Why it is off now, beyond what [`Run`] says; `None` when it applies.
    pub when: fn(&App) -> Option<String>,
    /// Whether the window's menus and the command pane show it to this editor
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

    /// Its place in words: `Level`, `File › Export`, `Game › Inspect`.
    pub fn place(&self) -> String {
        if self.group.is_empty() {
            self.menu.title().to_owned()
        } else {
            format!("{} \u{203a} {}", self.menu.title(), self.group)
        }
    }

    /// Whether it turns something on and off, or picks one of a few: the
    /// command pane lists it as a setting, with which way it stands.
    pub fn switch(&self) -> bool {
        matches!(self.group, "Write rules" | "Snapping" | "Switches" | "Start the game" | "Theme")
            || matches!(self.id, "overlay" | "fold-panes" | "lock-layout" | "local-axes" | "play-headset" | "game-edit")
    }

    /// Shown in menus and found by the command pane and `shell.menus`.
    /// Cut, Copy, Paste and the system's items are the menu bar's only.
    pub fn listed(&self) -> bool {
        !matches!(self.run, Run::Clip(_) | Run::System(_))
    }
}

const fn def(id: &'static str, menu: Menu, group: &'static str, icon: Option<Icon>, label: &'static str, explain: &'static str, run: Run) -> Def {
    Def { id, label, explain, icon, menu, group, key: Bind::None, run, when: always, shown: everyone }
}

const fn theme_item(theme: Theme) -> Def {
    let (id, label, explain) = theme.command();
    def(id, Menu::View, "Theme", None, label, explain, Run::Window(WindowItem::ColourTheme(theme)))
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
    (!app.session.is_open()).then(|| "Open a level first".to_owned())
}

fn water(app: &App) -> Option<String> {
    (!app.session.is_open()).then(|| "Open a level first: the water is the level's".to_owned())
}

fn world_open(app: &App) -> Option<String> {
    (!app.tabs().iter().any(|t| t.doc == Doc::Map)).then(|| "Open a level first".to_owned())
}

fn tabs(app: &App) -> Option<String> {
    (app.strip_pages().len() < 2).then(|| "Only one tab is open".to_owned())
}

fn save_all(_: &App) -> Action {
    Action::SaveAll
}

fn unsaved(app: &App) -> Option<String> {
    (app.unsaved_count() == 0).then(|| "Nothing is unsaved".to_owned())
}

/// The same pinned pages stay open from the menu, keyboard and strip.
fn closable(app: &App) -> Option<String> {
    match app.front_page() {
        Page::Doc(Doc::Map) | Page::World => Some("World is pinned: File > Close level closes it".to_owned()),
        page @ Page::Link(_) => (!app.strip_pages().contains(&page)).then(|| "Nothing is open".to_owned()),
        Page::Doc(_) | Page::Scripts | Page::Cinematics | Page::Sky => None,
        page @ Page::Tag => Some(format!("{} stays open", app.page_title(page))),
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

fn level_colours(_: &App) -> Action {
    Action::LevelColours
}

fn skybox(_: &App) -> Action {
    Action::Sky(crate::app::sky_list::SkyAction::Open)
}

fn level_picture(_: &App) -> Action {
    Action::LevelPicture
}

fn level_picture_off(app: &App) -> Option<String> {
    app.picture_off().map(str::to_owned)
}

/// Runs the open level with no picture, or ends the one that runs.
fn apart(app: &App) -> Action {
    use crate::play::apart::Op;
    Action::Apart(if app.apart.runs() { Op::Stop } else { Op::Start(None) })
}

fn apart_off(app: &App) -> Option<String> {
    crate::play::apart::off(app).filter(|_| !app.apart.runs()).map(str::to_owned)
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

fn new_material(_: &App) -> Action {
    Action::Material(crate::app::material::MaterialAction::New(None))
}

fn new_sound(_: &App) -> Action {
    Action::New(New::Sound)
}

fn new_like(_: &App) -> Action {
    Action::New(New::Like)
}

fn new_picture_references(_: &App) -> Action {
    Action::OpenPictureMaker { subject: Subject::Blank, update: false }
}

fn picture_based_on(_: &App) -> Action {
    Action::OpenPictureMaker { subject: Subject::Picked, update: false }
}

fn update_picture(_: &App) -> Action {
    Action::OpenPictureMaker { subject: Subject::Picked, update: true }
}

fn new_from_code(_: &App) -> Action {
    Action::New(New::Code)
}

fn new_tag(_: &App) -> Action {
    Action::New(New::Tag(None))
}

fn only_here(app: &App) -> Action {
    Action::Own(OwnAction::Make { tag: app.own_target().unwrap_or(TagId::NULL), here: None })
}

fn back_to_shared(app: &App) -> Action {
    Action::Own(OwnAction::Share(app.own_target().unwrap_or(TagId::NULL)))
}

fn no_own_target(app: &App) -> Option<String> {
    app.own_refusal().or_else(|| app.own_target().is_none().then(|| "Open a tag or select something on the level first".to_owned()))
}

fn already_shared(app: &App) -> Option<String> {
    no_own_target(app).or_else(|| {
        let own = app.own_target().is_some_and(|tag| own_tags::shared_of(&app.tags, tag).is_some());
        (!own).then(|| "It has the shared tag already".to_owned())
    })
}

fn new_effect(_: &App) -> Action {
    Action::New(New::Tag(Some(map::FourCC(*b"effe"))))
}

fn blockout_materials(_: &App) -> Action {
    Action::New(New::BlockoutMaterials)
}

fn concept_look(_: &App) -> Action {
    Action::New(New::Look)
}

fn new_short_film(_: &App) -> Action {
    Action::NewShortFilm
}

fn new_cinematic(_: &App) -> Action {
    Action::OpenCinematicDrafts { create: true }
}

fn new_mocap(_: &App) -> Action {
    Action::NewMocap
}

fn cinematic_drafts(_: &App) -> Action {
    Action::OpenCinematicDrafts { create: false }
}

fn preview_in_game(app: &App) -> Action {
    Action::PreviewInGame(app.front_doc())
}

/// A Halo 2 level's own page, by its word.
fn level_page(app: &App) -> Option<String> {
    (!app.level_tools()).then(|| "Open a Halo 2 level first".to_owned())
}

fn hand_over_controller(_: &App) -> Action {
    Action::HandOverController
}

/// Why the controller cannot be handed over: nothing takes it in turns.
fn controller_stays(app: &App) -> Option<String> {
    crate::pads::shared(app).is_none().then(|| "Play the level in ick and choose the Free cam first".to_owned())
}

fn take_over(_: &App) -> Action {
    Action::TakeOver(None)
}

/// Why there is nobody to be and nothing to get into.
fn nobody(app: &App) -> Option<String> {
    use crate::play::possession::{off, picked};
    off(app).or_else(|| picked(app).is_none().then(|| "Pick a vehicle or a character, or look at one".to_owned()))
}

fn give_back(_: &App) -> Action {
    Action::GiveBack
}

/// Why there is no way back: the player is themselves, on foot or in what
/// they got into with the game's own key.
fn own_body(app: &App) -> Option<String> {
    let own = || app.pairing.possession.label().is_none().then(|| "You are in your own body".to_owned());
    crate::play::possession::off(app).or_else(own)
}

fn rebuild(_: &App) -> Action {
    Action::RebuildGame
}

/// Why the game cannot be built again: it is no build of a source here, or
/// one is under way.
fn rebuilds(app: &App) -> Option<String> {
    if app.rebuild.busy() {
        return Some("A build is running: the toolbar stops it".to_owned());
    }
    (!app.rebuild.offered()).then(|| "The game is not a build of your own source".to_owned())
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
    def("about", M::Studio, "", Some(Icon::Info), concat!("About ", crate::product!()), "The version and the credits", R::Window(W::About)),
    def("restart", M::Studio, "Restart", Some(Icon::Repeat), concat!("Restart ", crate::product!()), "Closes ick and opens it again where you were", R::Command(MenuCommand::Restart)),
    def("hide", M::Studio, "Hide", None, concat!("Hide ", crate::product!()), "Hide ick's windows", R::System(System::Hide)),
    def("hide-others", M::Studio, "Hide", None, "Hide Others", "Hide the other apps' windows", R::System(System::HideOthers)),
    def("show-all", M::Studio, "Hide", None, "Show All", "Show every app's windows", R::System(System::ShowAll)),
    def("quit", M::Studio, "Quit", None, concat!("Quit ", crate::product!()), "Close ick, asking about unsaved edits", R::Command(MenuCommand::Quit)).key(K::Quit),
    // File: new, open, save, export, Close level.
    def("new-map", M::File, "New", Some(Icon::New), "New...", "Choose what to create and where to save it", R::Window(W::NewMap)).key(K::Row("new-map")),
    def("import-mesh", M::File, "New", Some(Icon::Mesh), "New level from mesh...", "Build a level around a GLB, glTF or OBJ mesh", R::Window(W::ImportMesh)),
    def("new-made", M::File, "New", Some(Icon::Vehicle), "New asset...", "A new vehicle, weapon or skybox, one step at a time", R::Window(W::NewMade)),
    def("new-asset", M::File, "New", Some(Icon::Picture), "New picture...", "Create a texture, icon, decal or sprite", R::Window(W::NewAsset)),
    def("new-like", M::File, "New", Some(Icon::Clone), "New picture like another...", "Three to pick from, in the style of one of the game's", R::Act(new_like)),
    def("new-picture-references", M::File, "New", Some(Icon::Star), picture_actions::NEW, picture_actions::NEW_DOES, R::Act(new_picture_references)),
    def("new-code", M::File, "New", Some(Icon::Script), "New picture or sound from code...", "A script makes it, with a slider for each of its values", R::Act(new_from_code)),
    def("new-material", M::File, "New", Some(Icon::Material), "New material", "Build a material by joining parts", R::Act(new_material)),
    def("new-sound", M::File, "New", Some(Icon::Sound), "New sound...", "Start a sound mix in New", R::Act(new_sound)),
    def("new-sound-file", M::File, "New", Some(Icon::Wave), "New sound from a file...", "Put a WAV in the package saves go to", R::Window(W::ImportWav)),
    def("new-model-file", M::File, "New", Some(Icon::Crate), "New model from a file...", "A model.yaml with its PNG atlas beside it", R::Window(W::ImportModel)),
    def("new-effect", M::File, "New", Some(Icon::Effect), "New effect...", "A tag for sparks, smoke or a blast, with its usual values", R::Act(new_effect)),
    def("new-tag", M::File, "New", Some(Icon::Label), "New tag...", "A tag of any class, with its usual values", R::Act(new_tag)),
    def("maps", M::File, "Open", Some(Icon::Level), "Open a level...", "Pick a level from your games", R::Row(Row::Maps)).key(K::Row("maps")),
    def("open-source", M::File, "Open", Some(Icon::Disc), "Open...", "Open a level, tag or package, or a disc image or .map file", R::Window(W::OpenSource)).key(K::OpenSource),
    def("open-folder", M::File, "Open", Some(Icon::FolderOpen), "Open maps folder...", "Open a folder of .map files", R::Window(W::OpenFolder)),
    def("open-package", M::File, "Open", Some(Icon::Package), "Open package...", "A local package, or one made for the open level", R::Window(W::OpenPackage)),
    def("games", M::File, "Sources", Some(Icon::Disc), "Games", "Your discs and folders of maps, and what opens from them", R::Row(Row::Games)),
    def("save", M::File, "Save", Some(Icon::Save), "Save", "Save the document in front", R::Command(MenuCommand::Save)).key(K::Save),
    def("save-all", M::File, "Save", Some(Icon::SaveAll), "Save all", "Save every document with unsaved work", R::Act(save_all)).key(K::Row("save-all")).when(unsaved),
    def("close-scenario", M::File, "Save", Some(Icon::Close), "Close level", "Close the open level, asking about its edits", R::Window(W::CloseScenario)),
    def("bring-back-map", M::File, "Save", Some(Icon::Undo), "Bring back the replaced map", "The map the open one took the place of: the two swap", R::Window(W::BringBackMap)),
    def("replace-structure", M::File, "Import", Some(Icon::Mesh), "Replace structure from mesh...", "Swap the level's structure for a mesh", R::Window(W::ReplaceStructure)),
    def("import-png", M::File, "Import", Some(Icon::Picture), "Bring in a picture...", "Put a picture's file on the one in front", R::Window(W::ImportPng)),
    def("export-map", M::File, "Export", Some(Icon::Upload), "Export map for this game...", "Write the open level as a .map file", R::Window(W::ExportMap)).key(K::ExportMap),
    def("export-xbox", M::File, "Export", Some(Icon::Disc), "Export map for the original Xbox (2004)...", "Says what it leaves out, then writes the .map file", R::Window(W::ExportXbox)),
    def("share-map", M::File, "Export", Some(Icon::Package), "Share map", "Make a copy others build from their own disc", R::Window(W::ShareMap)),
    def("export-hud", M::File, "Export", None, "Export map with HUD edits...", "Write a .map file with the HUD's edits in it", R::Window(W::ExportHud)),
    def("export-structure", M::File, "Export", Some(Icon::Mesh), "Export structure as GLB...", "Write the level's structure as a GLB mesh", R::Window(W::ExportStructure)),
    def("export-png", M::File, "Export", Some(Icon::Picture), "Write out the picture...", "Write the picture in front as a PNG", R::Window(W::ExportPng)),
    // Codex's rows: agent methods.
    def("codex-status", M::File, "New picture", Some(Icon::Info), "Codex status", "Whether Codex is signed in and ready", R::Methods(&["codex.status"])),
    def("codex-sign-in", M::File, "New picture", None, "Codex: Sign in", "Sign Codex in for picture generation", R::Methods(&["codex.sign_in"])),
    def("codex-sign-out", M::File, "New picture", None, "Codex: Sign out", "Sign Codex out on this Mac", R::Methods(&["codex.sign_out"])),
    def("codex-test", M::File, "New picture", Some(Icon::Picture), "Codex: Test", "Make one small picture to test Codex", R::Methods(&["codex.test"])),
    def("codex", M::File, "New picture", Some(Icon::Settings), "Codex", "Codex's settings, for the pictures it makes", R::Methods(&["codex.status", "codex.model", "codex.sign_in", "codex.sign_out", "codex.test", "asset.new.open"])),
    // Edit: follows the keyboard's focus.
    def("undo", M::Edit, "", Some(Icon::Undo), "Undo", "Undo the last edit of the focused document", R::Command(MenuCommand::Undo)).key(K::Undo),
    def("redo", M::Edit, "", Some(Icon::Redo), "Redo", "Redo the edit undone last", R::Command(MenuCommand::Redo)).key(K::Redo),
    def("cut", M::Edit, "Clipboard", Some(Icon::Slice), "Cut", "Cut from the focused panel", R::Clip(K::Cut)).key(K::Cut),
    def("copy", M::Edit, "Clipboard", Some(Icon::Copy), "Copy", "Copy from the focused panel", R::Clip(K::Copy)).key(K::Copy),
    def("paste", M::Edit, "Clipboard", Some(Icon::Paste), "Paste", "Paste into the focused panel", R::Clip(K::Paste)).key(K::Paste),
    def("duplicate", M::Edit, "Selection", Some(Icon::Duplicate), "Duplicate", "Copy the selected placements in place", R::Command(MenuCommand::Duplicate)).key(K::Duplicate),
    def("delete", M::Edit, "Selection", Some(Icon::Delete), "Delete", "Delete the selected placements", R::Command(MenuCommand::Delete)).key(K::Delete),
    def("snap-to-ground", M::Edit, "Selection", Some(Icon::Drop), "Snap to ground", "Put the selection on the surface below it", R::Command(MenuCommand::SnapToGround)).key(K::SnapToGround),
    def("command-bar", M::Edit, "Find", Some(Icon::Search), "Command pane...", "Go to anything, run any command", R::Window(W::CommandBar)).key(K::CommandBar),
    def("picture-based-on", M::Edit, "Picture", Some(Icon::Star), picture_actions::BASED_ON, picture_actions::BASED_ON_DOES, R::Act(picture_based_on)).when(App::picture_maker_pick_off),
    def("update-picture", M::Edit, "Picture", Some(Icon::Picture), picture_actions::UPDATE, picture_actions::UPDATE_DOES, R::Act(update_picture)).when(App::picture_maker_pick_off),
    // View: where it looks, and what it shows.
    def("back", M::View, "History", Some(Icon::Back), "Back", "What the editor showed before", R::Window(W::Back)).key(K::ChainBack),
    def("forward", M::View, "History", Some(Icon::Forward), "Forward", "Forward again along the history", R::Window(W::Forward)).key(K::ChainForward),
    def("home", M::View, "Pages", Some(Icon::Home), "Home", "Where you were, the ways in and what needs you", R::Page("home")).key(K::Home),
    def("world", M::View, "Pages", Some(Icon::Level), "World", "The open level's viewport and tools", R::Page("world")).when(world_open),
    def("frame-all", M::View, "Frame", Some(Icon::Fit), "Frame level", "Fit the whole level in the viewport", R::Command(MenuCommand::FrameAll)).key(K::FrameAll),
    def("focus-selected", M::View, "Frame", Some(Icon::Target), "Frame selection", "Fit the selection in the viewport", R::Command(MenuCommand::FocusSelected)).key(K::Frame),
    def("snap-grid", M::View, "Snapping", Some(Icon::Snap), "Snap to grid", "Moves land on the grid's steps", R::Window(W::SnapGrid)),
    def("snap-angles", M::View, "Snapping", Some(Icon::Rotate), "Snap angles", "Turns land on the angle steps", R::Window(W::SnapAngles)),
    def("slide-ground", M::View, "Snapping", Some(Icon::Ground), "Slide along the ground", "Moved placements keep to the ground", R::Window(W::SlideGround)),
    def("overlay", M::View, "Show", Some(Icon::Layers), "Halo 1 overlay", "Show the Halo 1 level over this one", R::Command(MenuCommand::Overlay)),
    def("light-lens", M::View, "Show", Some(Icon::Sky), "Sky and weather", "The level's day, its sky, its clouds and its air", R::Window(W::LightLens)).key(K::LightLens),
    def("game-text", M::View, "Show", Some(Icon::Warning), "Game text", "What the running game says is wrong, over the picture", R::Window(W::GameText)).key(K::GameText),
    def("review", M::View, "Show", Some(Icon::Done), "Review", "Work that waits for you in History", R::Window(W::Review)),
    def("assistant", M::View, "Show", Some(Icon::Chat), "Assistant", "Ask Claude, Codex or Ollama about the open document", R::Window(W::Assistant)).key(K::Row("assistant")),
    def("fold-panes", M::View, "Layout", Some(Icon::Split), "Fold the panes away", "Leaves the document alone in the window", R::Window(W::FoldPanes)).key(K::FoldPanes),
    def("lock-layout", M::View, "Layout", Some(Icon::Lock), "Lock layout", "Keep every pane where it is, at the size it is", R::Window(W::LockLayout)),
    def("reset-layout", M::View, "Layout", Some(Icon::Refresh), "Reset layout", "Put every pane back where it starts", R::Window(W::ResetLayout)),
    // “Light” alone names the level tool, including in shell.menu.
    theme_item(Theme::Dark),
    theme_item(Theme::Light),
    theme_item(Theme::System),
    // Level: which one is open and its own pages, then the World's tools
    // in the strip's order and groups, under the strip's names.
    def("scripts", M::Level, "Level", Some(Icon::Script), "Scripts", "The open level's HaloScript, in a tab", R::Page("scripts")).key(K::Row("scripts")).when(level_page),
    def("cinematics", M::Level, "Level", Some(Icon::Film), "Cinematics", "The open level's shots and timeline, in a tab", R::Page("cinematics")).key(K::Row("cinematics")).when(level_page),
    def("lightmaps", M::Level, "Level", Some(Icon::Sun), "Lightmaps", "Each BSP's lightmap, its shading, and Bake", R::Act(lightmaps)).key(K::Row("lightmaps")).when(scenario),
    def("level-colours", M::Level, "Level", Some(Icon::Colour), "Change colours together", "Gives the sky, water, lights and pictures other colours", R::Act(level_colours)).key(K::Row("level-colours")).when(scenario),
    def("level-picture", M::Level, "Level", Some(Icon::Picture), "Level picture", "Frame the picture the game lists the level by", R::Act(level_picture)).key(K::Row("level-picture")).when(level_picture_off),
    def("forge", M::Level, "Level", Some(Icon::Rules), "Forge", "Edit the open level as a map variant", R::Act(forge)).key(K::Tool("forge")).when(scenario),
    def("block-out", M::Level, "Level", Some(Icon::Room), "Block-out", "Builds the level's rough shape out of plain brushes", R::Window(W::Blockout)).key(K::Tool("blockout")),
    def("select-tool", M::Level, "Arrange", Some(Icon::Select), "Select", "Picks things in the picture, one or several", R::Tool(WorldTool::Select)).key(K::Take(WorldTool::Select)).when(world_open),
    def("move-gizmo", M::Level, "Arrange", Some(Icon::Move), "Move", "Moves what is selected along an arrow", R::Tool(WorldTool::Move)).key(K::Take(WorldTool::Move)).when(world_open),
    def("rotate-gizmo", M::Level, "Arrange", Some(Icon::Rotate), "Rotate", "Turns what is selected round a ring", R::Tool(WorldTool::Rotate)).key(K::Take(WorldTool::Rotate)).when(world_open),
    def("scale-gizmo", M::Level, "Arrange", Some(Icon::Scale), "Size", "Makes what is selected larger or smaller", R::Tool(WorldTool::Scale)).key(K::Take(WorldTool::Scale)).when(world_open),
    def("slice-tool", M::Level, "Arrange", Some(Icon::Slice), "Slice", "Cuts what is selected in two with a flat plane", R::Tool(WorldTool::Slice)).key(K::Take(WorldTool::Slice)).when(world_open),
    def("join-tool", M::Level, "Arrange", Some(Icon::Join), "Join", "Makes what goes between two areas you drag over", R::Tool(WorldTool::Join)).key(K::Take(WorldTool::Join)).when(world_open),
    def("local-axes", M::Level, "Arrange", Some(Icon::Axes), "Along its own axes", "The arrows follow the selection's axes, not the level's", R::Window(W::Local)).key(K::LocalAxes),
    def("place-tool", M::Level, "Add", Some(Icon::Crate), "Place", "Puts the piece picked in the Library where you click", R::Tool(WorldTool::Place)).key(K::Take(WorldTool::Place)),
    def("path-tool", M::Level, "Add", Some(Icon::Path), "Path", "Lays things out along a line you draw on the ground", R::Tool(WorldTool::Path)).key(K::Take(WorldTool::Path)),
    def("volume-tool", M::Level, "Add", Some(Icon::Volume), "Volume", "Draws a box that knows when something is inside it", R::Tool(WorldTool::Volume)).key(K::Take(WorldTool::Volume)),
    def("sound-tool", M::Level, "Add", Some(Icon::Sound), "Sound", "Puts a sound where you click: a stream, a fire, the wind", R::Tool(WorldTool::Sound)).key(K::Take(WorldTool::Sound)),
    def("decal-tool", M::Level, "Add", Some(Icon::Decal), "Decal", "Puts a mark on the wall or the ground you click", R::Tool(WorldTool::Decal)).key(K::Take(WorldTool::Decal)),
    def("camera-tool", M::Level, "Add", Some(Icon::Camera), "Camera", "Looks through the level's own cameras, and moves them", R::Tool(WorldTool::Camera)).key(K::Take(WorldTool::Camera)),
    def("inspect-tool", M::Level, "Add", Some(Icon::Search), "Inspect", "Pick a face or object in the running level", R::Tool(WorldTool::Inspect)).key(K::Take(WorldTool::Inspect)),
    def("measure-tool", M::Level, "Add", Some(Icon::Measure), "Measure", "Click two places to see how far apart they are", R::Tool(WorldTool::Measure)).key(K::Take(WorldTool::Measure)),
    def("ground-tool", M::Level, "Land", Some(Icon::Ground), "Ground", "Shapes the land: hills, cliffs, ramps and water", R::Tool(WorldTool::Ground)).key(K::Take(WorldTool::Ground)),
    def("paint-tool", M::Level, "Land", Some(Icon::Paint), "Paint", "Paints the ground, and lays rocks, plants and animals", R::Tool(WorldTool::Paint)).key(K::Take(WorldTool::Paint)),
    def("place-water", M::Level, "Land", Some(Icon::Water), "Water", "Draws a sheet of water, a filled hollow or a stream", R::Tool(WorldTool::Water)).key(K::Take(WorldTool::Water)).when(water),
    def("sky-tool", M::Level, "Land", Some(Icon::Sky), "Sky", "Sets the time of day, the sky, the clouds and the air", R::Tool(WorldTool::Sky)).key(K::Take(WorldTool::Sky)),
    def("skybox", M::Level, "Land", Some(Icon::Moon), "Skybox", "Changes what is in the sky: hills, moons, ships and clouds", R::Act(skybox)).key(K::Row("skybox")).when(level_page),
    def("fog-tool", M::Level, "Land", Some(Icon::Fog), "Fog", "Sets how far one sees, and the mist that lies over the level", R::Tool(WorldTool::Fog)).key(K::Take(WorldTool::Fog)),
    def("light-tool", M::Level, "Land", Some(Icon::Light), "Light", "Picks the level's lights and changes how they shine", R::Tool(WorldTool::Light)).key(K::Take(WorldTool::Light)),
    def("geometry-tool", M::Level, "Land", Some(Icon::Mesh), "Geometry", "Changes the level's own walls, floors and openings", R::Tool(WorldTool::Geometry)).key(K::Take(WorldTool::Geometry)),
    def("building-tool", M::Level, "Land", Some(Icon::Building), "Building", "Makes whole buildings and stands them in the level", R::Tool(WorldTool::Building)).key(K::Take(WorldTool::Building)),
    def("squad-tool", M::Level, "People and events", Some(Icon::Squad), "Squad", "Puts characters in the level: where they stand and fight", R::Tool(WorldTool::Squad)).key(K::Take(WorldTool::Squad)),
    def("creature-tool", M::Level, "People and events", Some(Icon::Creature), "Creature", "Puts flocks and herds in the level: how they go about", R::Tool(WorldTool::Creature)).key(K::Take(WorldTool::Creature)),
    def("event-tool", M::Level, "People and events", Some(Icon::Event), "Event", "Makes something happen when a player enters an area, say", R::Tool(WorldTool::Event)).key(K::Take(WorldTool::Event)),
    // Tag: the library, and the game's words, fonts and screens.
    def("tags", M::Tag, "Library", Some(Icon::Folder), "Library", "Every tag of every level, beside the page in front", R::Page("tags")),
    def("all", M::Tag, "Library", Some(Icon::Filter), "Clear tag filters", "Show every tag in the Library", R::Row(Row::All)),
    def("extract", M::Tag, "Library", Some(Icon::Upload), "Extract", "Write tags out as glb, wav, png and json", R::Page("extract")),
    def("only-here", M::Tag, "Edits apply to", Some(Icon::Duplicate), "Only here", "Give one thing on the level a tag of its own", R::Act(only_here)).when(no_own_target),
    def("back-to-shared", M::Tag, "Edits apply to", Some(Icon::Undo), "Back to shared", "Give it the shared tag again and drop its copy", R::Act(back_to_shared)).when(already_shared),
    def("text", M::Tag, "Screens", Some(Icon::List), "Strings", "Search and edit the maps' strings and labels", R::Page("strings")),
    def("fonts", M::Tag, "Screens", Some(Icon::Text), "Fonts", "Edit the game's fonts, glyph by glyph", R::Page("fonts")),
    def("controls", M::Tag, "Screens", Some(Icon::Controller), "Cursors and buttons", "Edit menu cursors, headset pointers and controller prompts", R::Page("controls")),
    def("engine-ui", M::Tag, "Screens", Some(Icon::Picture), "Menus and HUD", "Every menu and HUD: where it leads and what it is made of", R::Page("ui")),
    def("engine-hud", M::Tag, "Screens", Some(Icon::Target), "HUD", "The in-game HUD: meters, reticles and text", R::Page("hud")),
    // Game: running it, and what it is played as.
    def("play", M::Game, "Run", Some(Icon::Play), "Play", "Play the open level in the game", R::Window(W::Play)).panel_key("Play"),
    def("play-from-here", M::Game, "Run", Some(Icon::Walk), "Play from here", "Puts you in the level where the camera is", R::Window(W::PlayHere)).key(K::Row("play-from-here")),
    def("play-setup", M::Game, "Run", Some(Icon::Players), "Play set-up\u{2026}", "The level's sandbox and what each player starts with", R::Window(W::PlaySetup)),
    def("pause", M::Game, "Hold", Some(Icon::Pause), "Pause", "Hold the game where it is", R::Window(W::Pause)).panel_key("Pause or resume the game"),
    def("resume", M::Game, "Hold", None, "Resume", "Let the paused game run again", R::Window(W::Resume)),
    def("step", M::Game, "Hold", Some(Icon::ToEnd), "Step", "Run the paused game a few ticks", R::Window(W::Step)),
    def("stop", M::Game, "Hold", Some(Icon::Stop), "Stop", "Stop the game and return to the editor", R::Window(W::Stop)).panel_key("Stop the game"),
    def("rebuild-game", M::Game, "Hold", Some(Icon::Refresh), "Rebuild the game", "Builds your source, then carries on right here", R::Act(rebuild)).key(K::Row("rebuild-game")).when(rebuilds),
    def("play-headset", M::Game, "Where", Some(Icon::Headset), "Play in the headset", "Sends the game's two eyes to a headset on USB, or stops", R::Window(W::PlayHeadset)),
    def("profiler", M::Game, "Look", Some(Icon::Profile), "Profiler", "Frame times, what took them, and recordings to compare", R::Page("profiler")).key(K::Row("profiler")),
    def("take-picture", M::Game, "Look", Some(Icon::Camera), "Take a picture", "Keeps the game's picture in Captures", R::Window(W::TakePicture)).key(K::Row("take-picture")),
    def("hand-controller", M::Game, "Control", Some(Icon::Controller), "Hand over the controller", "To the game you play, or back to the Free cam", R::Act(hand_over_controller)).when(controller_stays),
    def("take-over", M::Game, "Control", Some(Icon::Hand), "Get in or take over", "Drive or be what is picked, or what the player looks at", R::Act(take_over)).when(nobody),
    def("give-back", M::Game, "Control", Some(Icon::Undo), "Get out or give back", "Out of the vehicle, or back to your own body", R::Act(give_back)).when(own_body),
    def("run-apart", M::Game, "Control", Some(Icon::Play), "Run a mission with no picture", "Runs the open campaign level out of sight, or ends it", R::Act(apart)).when(apart_off),
    def("game-edit", M::Game, "Live editing", Some(Icon::Paint), "Send edits to the game", "Send edits to the running game as they are made", R::Window(W::Edit)),
    def("preview-in-game", M::Game, "Live editing", Some(Icon::Camera), "Preview in game", "Show the document in front in the running game", R::Act(preview_in_game)).key(K::PreviewInGame).when(preview),
    def("game-content", M::Game, "Game types", Some(Icon::Rules), "Game types", "Every game type, its presets and its script", R::Act(game_content)),
    def("skulls", M::Game, "Game types", Some(Icon::Skull), "Skulls", "Skull sets: which are on and what they do", R::Page("skulls")),
    def("campaigns", M::Game, "Game types", Some(Icon::Flag), "Campaigns", "Ordered missions of Halo 1, 2 and 3 levels", R::Page("campaigns")),
    def("firefight", M::Game, "Game types", Some(Icon::Encounter), "Firefight", "Waves, drops and crates on a multiplayer map", R::Act(firefight)),
    def("siege", M::Game, "Game types", Some(Icon::Door), "Siege", "Phases, sites and gates on a multiplayer map", R::Act(siege)),
    def("rules-script", M::Game, "Game types", Some(Icon::Script), "Rules script", "Write and check a .rules game type script", R::Page("rules")),
    def("playlists", M::Game, "Game types", Some(Icon::Playlist), "Playlists", "The playlists Live serves: maps and variants", R::Page("playlists")).admin(),
    def("save-playlist", M::Game, "Game types", Some(Icon::Save), "Save playlist file", "Save the playlist file in the edit target package", R::Command(MenuCommand::SavePlaylist)),
    def("export-playlist", M::Game, "Game types", Some(Icon::Download), "Export playlist file...", "Write the open playlists to a file", R::Window(W::ExportPlaylist)),
    def("pause-while-editing", M::Game, "Switches", Some(Icon::Pause), "Pause the game while I edit", "Hold the game while an edit is in hand", R::Window(W::PauseEditing)),
    def("game-audio", M::Game, "Switches", Some(Icon::Sound), "Game audio", "Hear the running game in ick", R::Window(W::GameAudio)),
    def("aim-select", M::Game, "Switches", Some(Icon::Target), "Aim select", "Select what the player aims at in the game", R::Window(W::AimSelect)),
    def("game-start-auto", M::Game, "Start the game", None, "Start the game when needed", "Levels are drawn alone until you play or drive one", R::Window(W::GameWhenNeeded)),
    def("game-warm-up", M::Game, "Start the game", None, "Get the game ready early", "Starts it quietly when this Mac is idle, so Play is quick", R::Window(W::GameWarmsUp)),
    def("game-start-background", M::Game, "Start the game", None, "Start the game with the level", "It always runs behind the level, ready for Play", R::Window(W::GameInBackground)),
    def("game-start-play", M::Game, "Start the game", None, "Start the game on Play", "Opening a level draws it with no game", R::Window(W::GameOnPlay)),
    def("game-start-never", M::Game, "Start the game", None, "Never start the game", "Levels are drawn and edited with no game", R::Window(W::GameNever)),
    def("engine-patches", M::Game, "Engine", Some(Icon::Clock), "Pending edits", "The edits the running engine has not taken yet", R::Row(Row::EnginePatches)),
    def("engine-session", M::Game, "Running game", Some(Icon::Controller), "Session", "The running game's level, process, code and players", R::Page("session")),
    def("engine-rendering", M::Game, "Running game", Some(Icon::Layers), "Rendering", "The passes of its picture, to leave out, see alone and time", R::Page("rendering")),
    def("engine-objects", M::Game, "Running game", Some(Icon::Crate), "Objects", "The objects alive in the running game, and its memory", R::Page("objects")),
    def("engine-physics", M::Game, "Inspect", Some(Icon::Collide), "Physics", "What moves in the running game, and what it is against", R::Row(Row::EnginePhysics)),
    def("engine-vr", M::Game, "Inspect", Some(Icon::Headset), "VR", "Hands, grips and test scenes in a headset", R::Page("vr")),
    // Animate: poses, cinematics and films.
    def("pose", M::Animate, "", Some(Icon::Players), "Pose", "Pose a character and its face, drawn live", R::Page("pose")),
    def("new-mocap", M::Animate, "", Some(Icon::Record), "New motion capture", "Act it out in front of a camera, and a character does it", R::Act(new_mocap)),
    def("new-short-film", M::Animate, "", None, "New short film", "Pick where, who and what happens, and make a video of it", R::Act(new_short_film)),
    def("new-cinematic", M::Animate, "Cinematics", Some(Icon::New), "New cinematic", "Asks how it starts, and makes it in the open level", R::Act(new_cinematic)),
    def("cinematic-drafts", M::Animate, "Cinematics", Some(Icon::Clip), "Cinematic drafts", "The open level's cinematic drafts", R::Act(cinematic_drafts)),
    def("films", M::Animate, "Films", Some(Icon::Film), "Captures", "Films, screenshots and Theater's clips", R::Page("films")),
    // Tools.
    def("check", M::Tools, "", Some(Icon::Done), "Check", "Check the open documents for problems", R::Command(MenuCommand::Check)),
    def("device-builds", M::Tools, "", Some(Icon::Device), "Devices", "Play on another device and follow the game there", R::Window(W::DeviceBuilds)),
    def("account", M::Tools, "", Some(Icon::Players), "Live account", "Your h2 Live account: sign in to put things in it", R::Methods(&["live.status", "live.sign_in", "live.sign_out"])),
    def("history", M::Tools, "", Some(Icon::Clock), "History", "See what changed and go back to an earlier step", R::Page("history")),
    def("training", M::Tools, "Bots", Some(Icon::Bot), "Bots and training", "Train bots, play test matches, search for superbounces", R::Page("training")),
    def("blockout-materials", M::Tools, "Materials", Some(Icon::Material), "Block-out materials", "One for each role a face has in the block-out", R::Act(blockout_materials)).when(scenario),
    def("concept-look", M::Tools, "Materials", Some(Icon::Picture), "Material look from a concept", "The look is made from the painting picked on its board", R::Act(concept_look)).when(scenario),
    def("allow-growth", M::Tools, "Write rules", None, "Allow growing full blocks", "Let a full block grow past what the map had", R::Command(MenuCommand::AllowGrowth)),
    def("allow-unverified-geometry", M::Tools, "Write rules", Some(Icon::Warning), "Allow unverified geometry writes", "Write geometry no check has passed yet", R::Command(MenuCommand::AllowUnverifiedGeometry)),
    def("settings", M::Tools, "Settings", Some(Icon::Settings), "Settings", "Choose a theme, notifications and assistant settings", R::Page("settings")).key(K::Row("settings")),
    def("kit", M::Tools, "Kit", Some(Icon::Tiles), "Component kit", "Every part of the window in every state", R::Page("kit")),
    // Window: the tabs, and the window itself.
    def("next-tab", M::Window, "Tabs", Some(Icon::Forward), "Next tab", "The tab to the right of the one in front", R::Act(next_tab)).key(K::NextPage).when(tabs),
    def("previous-tab", M::Window, "Tabs", Some(Icon::Back), "Previous tab", "The tab to the left of the one in front", R::Act(previous_tab)).key(K::PreviousPage).when(tabs),
    def("close-page", M::Window, "Tabs", Some(Icon::Close), "Close page", "Close the page in front, asking about its edits", R::Act(close_page)).key(K::ClosePage).when(closable),
    def("close-others", M::Window, "Tabs", None, "Close others", "Close other saved documents; edits stay", R::Act(close_others)).key(K::CloseOthers).when(others_saved),
    def("reopen-closed", M::Window, "Tabs", Some(Icon::Undo), "Reopen closed tab", "Bring back the tag tab closed last", R::Act(reopen_closed)).key(K::ReopenClosed).when(reopenable),
    def("minimize", M::Window, "", None, "Minimize", "Put the window in the Dock", R::System(System::Minimize)),
    def("zoom", M::Window, "", None, "Zoom", "Fill the screen with the window", R::System(System::Zoom)),
    def("bring-all-to-front", M::Window, "Front", None, "Bring All to Front", "Every ick window in front", R::System(System::BringAllToFront)),
    // Help.
    def("guide", M::Help, "", Some(Icon::Help), "The guide", "The first steps, what can be made, and how each editor works", R::Page("guide")).key(K::Row("guide")),
    def("ask-spark", M::Help, "", Some(Icon::Light), "Guilty Spark", "Say what you want to do, and he shows you where it is", R::Window(W::AskSpark)).key(K::Row("ask-spark")),
    def("cheat-sheet", M::Help, "", Some(Icon::Key), "Keyboard shortcuts", "Every key, from the one shortcut table", R::Window(W::CheatSheet)).key(K::CheatSheet),
];

/// Ids the menus had before, and the command each is now.
pub(crate) const RENAMED: &[(&str, &str)] = &[
    ("new scenario...", "new-map"),
    ("new level...", "new-map"),
    ("new sound", "new-sound"),
    ("open...", "open-source"),
    // The cut Rules menu's Game content (the Browse rules dialog before it).
    ("game-modes", "game-content"),
    // Game variants and Clips only led into Game types and Captures.
    ("game-variants", "game-content"),
    ("clips", "films"),
    // The conversions are on the page of the games they are of.
    ("imports", "games"),
    // One pane goes to things and runs commands.
    ("quick-open", "command-bar"),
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

/// The read-only equivalent of an editing command, if it has one.
pub(crate) fn reference_view(app: &App, d: &Def) -> Option<Reference> {
    app.loaded_halo1()?;
    match d.id {
        "geometry-tool" => Some(Reference::Geometry),
        "cinematics" => Some(Reference::CameraTracks),
        "squad-tool" => Some(Reference::Characters),
        _ => None,
    }
}

/// The read-only reference has its own Level, Geometry, Characters and
/// Camera tracks panes in Window. Editing tools require a Halo 2 level.
pub(crate) fn reference_off(app: &App, d: &Def) -> Option<&'static str> {
    app.loaded_halo1()?;
    match d.id {
        "select-tool" => None,
        _ if reference_view(app, d).is_some() => None,
        "firefight" | "siege" | "light-lens" | "blockout-materials" | "concept-look" => {
            Some("Open a Halo 2 level first")
        }
        _ if d.menu == Menu::Level => Some("This Halo 1 level is read-only"),
        _ => None,
    }
}

/// Why `d` cannot run now, in the editor's words; `None` when it can.
/// A window item's reason is the one the window published last frame
/// (`Studio::service_window_menu`).
pub(crate) fn off(app: &App, d: &Def) -> Option<String> {
    if reference_view(app, d).is_some() {
        return None;
    }
    if let Some(why) = reference_off(app, d).map(str::to_owned).or_else(|| (d.when)(app)) {
        return Some(why);
    }
    match d.run {
        Run::Window(item) => match app.own_item_off(item) {
            Some(why) => why.map(str::to_owned),
            None => (!app.window_menus.enabled.contains(&item)).then(|| app.window_menus.reason(item).unwrap_or("Open the ick window first").to_owned()),
        },
        Run::Command(c) => {
            let item = c.item(app);
            match item.action {
                Some(_) => None,
                None => Some(item.off.unwrap_or("Not available now").to_owned()),
            }
        }
        Run::Row(row) => row.needs_scenario().filter(|_| !app.session.is_open()).map(str::to_owned),
        Run::Tool(tool) => app.world_tool_off(tool),
        Run::Page(_) | Run::Act(_) | Run::Clip(_) | Run::System(_) | Run::Methods(_) => None,
    }
}

/// Whether the switch `d` flips is on; `None` for a command that is no
/// switch. A window item's mark is the one the window published last
/// frame (`Studio::service_window_menu`).
pub(crate) fn on(app: &App, d: &Def) -> Option<bool> {
    if !d.switch() {
        return None;
    }
    match d.run {
        Run::Command(MenuCommand::AllowGrowth) => Some(app.session.allow_growth()),
        Run::Command(MenuCommand::AllowUnverifiedGeometry) => Some(app.modeling.allow_unverified),
        Run::Command(MenuCommand::Overlay) => Some(app.overlay_shown()),
        Run::Window(item) => Some(app.own_item_on(item).unwrap_or_else(|| app.window_menus.checked.contains(&item))),
        _ => None,
    }
}

/// The action `d` runs now, when it is one and applies. A window item,
/// Cut, Copy, Paste and the system's items are the window's to run.
pub(crate) fn action(app: &App, d: &Def) -> Option<Action> {
    if let Some(view) = reference_view(app, d) {
        return Some(Action::Row(Row::Reference(view)));
    }
    if off(app, d).is_some() {
        return None;
    }
    match d.run {
        Run::Command(c) => c.item(app).action,
        Run::Page(key) => Some(Action::OpenPage(key.to_owned())),
        Run::Row(row) => Some(Action::Row(row)),
        Run::Act(f) => Some(f(app)),
        Run::Tool(tool) => Some(Action::TakeTool(tool)),
        Run::Window(_) | Run::Clip(_) | Run::System(_) | Run::Methods(_) => None,
    }
}

/// Whether `d` opens the page in front, or takes the tool in hand: a menu
/// marks it current. Every
/// Rules tab is a page of its own, so its key in front says so
/// (docs/apps/studio/frame.md, "Pages and focus").
pub(crate) fn current(app: &App, d: &Def) -> bool {
    use crate::app::game_setup::game_content::KIND;
    let front = app.page_key(app.front_page());
    match (d.run, d.id) {
        (Run::Window(WindowItem::ColourTheme(theme)), _) => crate::theme::shown_choice() == theme,
        (Run::Tool(tool), _) => app.front_page() == Page::World && app.world_tool() == tool,
        // The level's own pages are keyed by the level.
        (_, "scripts") => app.front_page() == Page::Scripts,
        (_, "cinematics") => app.front_page() == Page::Cinematics,
        (_, "skybox") => app.front_page() == Page::Sky,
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
            assert!(!d.label.is_empty(), "{}", d.id);
            let n = d.explain.chars().count();
            assert!((1..=60).contains(&n) && !d.explain.contains('\n'), "{}: {n} characters", d.id);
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

    #[test]
    fn file_menu_shares_command_art_and_distinguishes_save_all() {
        for (id, icon) in [
            ("games", Some(Icon::Disc)),
            ("save", Some(Icon::Save)),
            ("save-all", Some(Icon::SaveAll)),
            ("close-scenario", Some(Icon::Close)),
            ("bring-back-map", Some(Icon::Undo)),
            ("quit", None),
        ] {
            assert_eq!(get(id).icon, icon, "{id}");
        }
        assert!(off(&App::new(), get("save-all")).is_some());
    }

    #[test]
    fn commands_share_the_drawn_icons_of_their_tools_and_pages() {
        for (id, icon) in [
            ("new-map", Icon::New),
            ("copy", Icon::Copy),
            ("paste", Icon::Paste),
            ("duplicate", Icon::Duplicate),
            ("delete", Icon::Delete),
            ("snap-to-ground", Icon::Drop),
            ("focus-selected", Icon::Target),
            ("move-gizmo", Icon::Move),
            ("scale-gizmo", Icon::Scale),
            ("building-tool", Icon::Building),
            ("play", Icon::Play),
            ("pause", Icon::Pause),
            ("stop", Icon::Stop),
            ("rebuild-game", Icon::Refresh),
            ("profiler", Icon::Profile),
            ("training", Icon::Bot),
        ] {
            assert_eq!(get(id).icon, Some(icon), "{id}");
        }
    }

    #[test]
    fn alternate_ids_resolve_to_the_same_drawn_icons() {
        assert_eq!(get("quick-open").icon, Some(Icon::Search));
        assert_eq!(get("game-modes").icon, Some(Icon::Rules));
        assert_eq!(get("clips").icon, Some(Icon::Film));
        assert!(find("not-a-command").is_none());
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
        assert_eq!(get("scale-gizmo").shortcut(), "S");
        assert_eq!(get("local-axes").shortcut(), "Alt+X");
        assert_eq!(get("export-map").shortcut(), "Shift+Cmd+E");
        assert_eq!(get("save-all").shortcut(), "Shift+Cmd+S");
        assert_eq!(get("new-map").shortcut(), "Cmd+N");
        assert_eq!(get("fold-panes").shortcut(), "F11");
        assert_eq!(get("play").shortcut(), "F5");
        assert_eq!(get("home").label, "Home");
        assert_eq!(get("home").shortcut(), "Cmd+1");
        // The strip's keys are Window > Tabs rows.
        assert_eq!(get("close-page").shortcut(), "Cmd+W");
        assert_eq!(keyed(K::NextPage).map(|d| d.id), Some("next-tab"));
    }

    /// The picture's menus (docs/apps/studio/frame.md, "Menus"): the
    /// level's, the tags', what a game is played as, and what moves. Each
    /// menu has a letter of its own.
    #[test]
    fn each_menu_holds_its_subject() {
        let app = App::new();
        let ids = |menu: Menu| -> Vec<&str> { groups(menu).into_iter().flat_map(|(_, ids)| ids).collect() };
        let group = |menu: Menu, name: &str| groups(menu).into_iter().find(|g| g.0 == name).map(|g| g.1);
        let level: Vec<&str> = groups(Menu::Level).into_iter().map(|(name, _)| name).collect();
        assert_eq!(level, ["Level", "Arrange", "Add", "Land", "People and events"]);
        assert_eq!(group(Menu::Level, "Land").unwrap(), [
            "ground-tool", "paint-tool", "place-water", "sky-tool", "skybox",
            "fog-tool", "light-tool", "geometry-tool", "building-tool",
        ]);
        assert_eq!(group(Menu::Level, "People and events").unwrap(), ["squad-tool", "creature-tool", "event-tool"]);
        assert_eq!(ids(Menu::Tag), ["tags", "all", "extract", "only-here", "back-to-shared", "text", "fonts", "controls", "engine-ui", "engine-hud"]);
        assert_eq!(ids(Menu::Animate), ["pose", "new-mocap", "new-short-film", "new-cinematic", "cinematic-drafts", "films"]);
        assert_eq!(ids(Menu::Tools), ["check", "device-builds", "account", "history", "training", "blockout-materials", "concept-look", "allow-growth", "allow-unverified-geometry", "settings", "kit"]);
        assert_eq!(group(Menu::Game, "Running game").unwrap(), ["engine-session", "engine-rendering", "engine-objects"]);
        assert_eq!(group(Menu::Game, "Run").unwrap(), ["play", "play-from-here", "play-setup"]);
        assert_eq!(group(Menu::Game, "Look").unwrap(), ["profiler", "take-picture"]);
        assert_eq!(group(Menu::Game, "Inspect").unwrap(), ["engine-physics", "engine-vr"]);
        assert_eq!(group(Menu::File, "Open").unwrap(), ["maps", "open-source", "open-folder", "open-package"]);
        assert_eq!(group(Menu::View, "Layout").unwrap(), ["fold-panes", "lock-layout", "reset-layout"]);
        for id in ["side-panel", "dock-side"] {
            assert!(find(id).is_none());
            assert!(!ids(Menu::View).contains(&id));
        }
        assert_eq!(group(Menu::File, "Sources").unwrap(), ["games"]);
        assert!(group(Menu::File, "Materials").is_none());
        for menu in [Menu::File, Menu::Tools] {
            for id in ids(menu) {
                let d = get(id);
                if matches!(d.group, "New" | "Open" | "Materials") {
                    let reason = off(&app, d).unwrap_or_default();
                    for words in [d.label, d.explain, reason.as_str()] {
                        assert!(!words.to_lowercase().contains("scenario"), "{id}: {words}");
                    }
                }
            }
        }
        assert_eq!(group(Menu::Tools, "Materials").unwrap(), ["blockout-materials", "concept-look"]);
        // New creates documents. Existing level materials are tools.
        let new = group(Menu::File, "New").unwrap();
        for id in ["new-map", "new-asset", "new-sound", "new-like", "new-picture-references", "new-code", "new-sound-file", "new-model-file", "new-effect", "new-tag"] {
            assert!(new.contains(&id), "{id}");
        }
        assert_eq!(group(Menu::Level, "Level").unwrap(), ["scripts", "cinematics", "lightmaps", "level-colours", "level-picture", "forge", "block-out"]);
        // Every tool of the strip that has a key is a row with that key, and
        // every row of the menu has one.
        for tool in WorldTool::ALL.into_iter().filter(|t| t.key().is_some()) {
            let d = keyed(K::Take(tool)).unwrap_or_else(|| panic!("{tool:?} has no row"));
            assert_eq!(d.menu, Menu::Level, "{tool:?}");
        }
        for d in CATALOGUE.iter().filter(|d| d.menu == Menu::Level) {
            assert!(!d.shortcut().is_empty(), "{} has no key", d.id);
        }
        // Playlists are a Live admin's: no row for anyone else.
        assert!(!(get("playlists").shown)(&app));
        assert!(crate::app::commands::menu_bar::entries(&app).iter().all(|r| r.id != "menu:playlists"));
        assert_eq!(action(&app, get("pose")), Some(Action::OpenPage("pose".into())));
        // Every group a menu names as a submenu has rows.
        for (menu, group) in SUBMENUS {
            assert!(CATALOGUE.iter().any(|d| d.menu == *menu && d.group == *group), "{group}");
        }
        let mut letters = HashSet::new();
        for menu in Menu::ALL.into_iter().filter(|m| *m != Menu::Studio) {
            let marked = menu.marked();
            assert_eq!(marked.replace('&', ""), menu.title());
            let letter = marked.split_once('&').and_then(|(_, rest)| rest.chars().next()).unwrap().to_ascii_lowercase();
            assert!(letters.insert(letter), "{letter} opens two menus");
        }
    }

    #[test]
    fn a_reference_offers_browsing_instead_of_level_edits() {
        let mut app = App::new();
        app.h1_loaded = Some("reference".into());
        for id in ["scripts", "move-gizmo", "sky-tool", "light-tool", "firefight", "siege", "block-out"] {
            assert!(off(&app, get(id)).is_some(), "{id}");
            assert!(action(&app, get(id)).is_none(), "{id}");
        }
        for (id, pane) in [("geometry-tool", "Geometry"), ("cinematics", "Camera tracks"), ("squad-tool", "Characters")] {
            let Some(Action::Row(Row::Reference(view))) = action(&app, get(id)) else { panic!("{id}") };
            assert_eq!(view.words().0, pane);
            assert!(off(&app, get(id)).is_none());
        }
        assert!(off(&app, get("maps")).is_none());

        // Re-opening a moved pane keeps its position, including when
        // the same tool is already selected.
        use crate::app::panes::Place;
        app.frame.panes.edit("world").dock("geometry", Place::Left, Place::Right);
        for _ in 0..2 {
            app.frame.panes.edit("world").shut.insert("geometry".into());
            let command = action(&app, get("geometry-tool")).unwrap();
            app.dispatch(command);
            let layout = app.frame.panes.layout("world");
            assert!(layout.shows("geometry", Place::Right));
            assert_eq!(layout.front.get(&Place::Left).map(String::as_str), Some("geometry"));
        }
    }

    #[test]
    fn picture_commands_follow_the_pick() {
        let mut app = App::new();
        let new = get("new-picture-references");
        let based_on = get("picture-based-on");
        let update = get("update-picture");
        assert_eq!(action(&app, new), Some(Action::OpenPictureMaker { subject: Subject::Blank, update: false }));
        assert_eq!(off(&app, based_on).as_deref(), Some("Pick a picture or material first"));
        assert!(action(&app, update).is_none());
        app.dispatch(new_material(&app));
        assert_eq!(action(&app, based_on), Some(Action::OpenPictureMaker { subject: Subject::Picked, update: false }));
        assert_eq!(action(&app, update), Some(Action::OpenPictureMaker { subject: Subject::Picked, update: true }));
    }

    #[test]
    fn save_all_waits_for_unsaved_work() {
        assert_eq!(off(&App::new(), get("save-all")).as_deref(), Some("Nothing is unsaved"));
    }

    /// Water is found by its word and takes the tool that draws it; without
    /// a level it says why.
    #[test]
    fn the_command_bar_finds_water() {
        let app = App::new();
        let water = CATALOGUE
            .iter()
            .find(|d| d.label.to_lowercase().contains("water"))
            .expect("a water command");
        assert_eq!(water.id, "place-water");
        assert!(off(&app, water).unwrap().starts_with("Open a level first"));
        assert!(matches!(water.run, Run::Tool(WorldTool::Water)));
    }

    #[test]
    fn close_page_closes_home_and_is_off_with_nothing_open() {
        let mut app = App::new();
        let close = keyed(K::ClosePage).unwrap();
        app.open_page("home").unwrap();
        assert!(matches!(action(&app, close), Some(Action::ClosePage)));
        app.close_front_page().unwrap();
        assert!(action(&app, close).is_none());
        assert_eq!(off(&app, close).as_deref(), Some("Nothing is open"));
    }

    /// The rows of the open level are off with none open and say why;
    /// pages open by their key.
    #[test]
    fn off_rows_say_why_and_pages_open_by_key() {
        let app = App::new();
        assert_eq!(off(&app, get("engine-patches")).as_deref(), Some("Open a level first: it is tested in one"));
        assert_eq!(off(&app, get("forge")).as_deref(), Some("Open a level first"));
        assert!(off(&app, get("only-here")).unwrap().starts_with("Open a level"));
        assert_eq!(off(&app, get("games")), None);
        // The pages of every map need no scenario: only Forge and
        // Lightmaps are the open level's. The renamed ids name the same
        // commands (`RENAMED`: Game variants, Clips).
        for id in ["tags", "text", "fonts", "controls", "films", "skulls", "campaigns", "game-content"] {
            assert_eq!(off(&app, get(id)), None, "{id}");
        }
        for (old, new) in RENAMED {
            assert_eq!(get(old).id, *new, "{old}");
            // The window's own items are off with no window, as below.
            if !matches!(get(old).run, Run::Window(_)) {
                assert_eq!(off(&app, get(old)), None, "{old}");
            }
        }
        assert_eq!(off(&app, get("lightmaps")).as_deref(), Some("Open a level first"));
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
