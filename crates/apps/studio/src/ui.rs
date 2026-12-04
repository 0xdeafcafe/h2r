//! The Dear ImGui shell (docs/apps/studio/studio-redesign.md, "The shell"):
//! the menu with the project chip, the bar (the global row over the chain
//! row), the dockspace, the status line and the modals. The tab
//! in front picks the layout (`layout`, [`App::scope`]), which has its own
//! dock tree and windows; a frame draws the panels of one. Document edits go
//! back to [`App`] as [`Action`]s.

mod bar;
mod chain_row;
mod console;
pub mod interact;
pub mod browser;
pub mod forge_variant;
pub(crate) mod forge_palette;
mod forge_thumbnails;
mod doc_header;
#[cfg(test)]
pub(crate) use doc_header::crumbs as doc_header_crumbs;
mod game_view;
mod home;
mod layout;
mod toolbar;
pub(crate) mod tool_options;
pub(crate) mod inspector;
mod areas;
mod layers;
pub mod map_list;
mod modeling;
mod uv;
mod outliner;
mod palette;
mod menu_commands;
mod native_menu;
mod history;
mod package;
mod package_bar;
mod patches;
mod perf_overlay;
mod play;
mod playlists;
pub mod cinematics;
pub mod playtest;
pub mod render_passes;
pub mod bench;
pub mod engine;
pub mod problems;
pub mod review;
pub mod chat;
mod preview_switch;
mod sound;
pub(crate) mod sky;
pub(crate) mod anim;
mod voices;
pub mod scripts;
/// The shared loading, empty, error and stale widgets.
pub(crate) mod states;
pub mod tags;
mod ui_screens;
mod hud;
mod image_gen;
mod textures;
mod variants;
mod vr_grip;
/// The tag workspace's start page and status-line bar.
mod workspace;
/// The game type script window (`app::rules_edit`).
mod game_script;

use std::path::PathBuf;

use dear_imgui_rs::{
    Condition, DockLayout, DockLayoutApply, DockNodeFlags, Key, ListClipper, MouseButton,
    StyleColor, StyleVar, Ui, WindowFlags, WindowHoveredFlags,
};
use editor_core::Status;
use scenario_edit::BlockKind;

use crate::app::commands::MenuCommand;
use crate::app::commands::menu_bar::WindowItem;
use crate::app::panel_state::{Fix, Panel};
use crate::app::shell::Scope;
use crate::app::shortcuts::{self, Context};
use crate::app::{Action, Answer, App, Doc, EditChoice, NavAction, SaveTarget, Surface};
use crate::play::pair::Request;
use crate::theme::{self, Fonts, icon};
use crate::viewport::{GizmoOp, Gpu, ViewportView};
use layout::Keys;

const UNSAVED: &str = "Unsaved changes###unsaved";
const EDIT_TARGET: &str = "Edit target###edit-target";
const OPEN_PACKAGE: &str = "Open package###open-package";
const NEW_MAP: &str = "New map###new-map";

fn open_panel(app: &mut App, id: &str) {
    if let Some(panel) = crate::app::commands::panels::PANELS.iter().find(|p| p.id == id) {
        panel.open(app);
    }
}

/// A tab of the Map workspace's left dock node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MapTab {
    Scene,
    Tags,
    Scripts,
}

impl MapTab {
    /// Frames a tab is asked for before giving up (a collapsed or hidden
    /// floating window never draws; asking forever would take focus from
    /// every other window).
    const TRIES: u8 = 6;
}

/// Commands held back a frame, so the window says what it is about to do
/// before it stops to do it (docs/apps/studio/studio-redesign.md, "States").
struct Held {
    actions: Vec<Action>,
    /// The notice's step: `Opening coagulation`.
    step: String,
    /// The notice has been drawn: the next frame runs the commands.
    shown: bool,
}

/// The notice's step for a command that stops the window while it runs
/// (a source or a map read from disk, every check run), else nothing.
fn slow_step(action: &Action) -> Option<String> {
    match action {
        Action::OpenSource(path) => {
            let name = path
                .file_name()
                .map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
            Some(format!("Opening {name}"))
        }
        Action::SelectMap(name) | Action::SelectHalo1Map(name) | Action::OpenMapPack(name) => {
            Some(format!("Opening {name}"))
        }
        Action::RefreshProblems(_) => Some("Checking every source".to_owned()),
        _ => None,
    }
}

/// The studio UI.
pub struct Studio {
    keys: Keys,
    console: console::ConsoleUi,
    /// Each scope's default dock layout, in [`Scope::ALL`]'s order.
    layouts: [DockLayout; 5],
    /// The scope this frame draws: [`App::scope`] when the frame began.
    scope: Scope,
    /// The scope the frame before drew.
    previous_scope: Option<Scope>,
    /// The project chip's name, and the frames left before it is read.
    project_name: (u32, Option<String>),
    /// The Review and Chat panels float over the layout when View shows
    /// them; the bottom drawer holds the Log, Problems and Console.
    show_review: bool,
    show_chat: bool,
    /// The menus are the system menu bar's, not the window's (macOS).
    native_menu: bool,
    /// What each item of the system menu runs, by tag (`native_menu`).
    native_entries: Vec<native_menu::Entry>,
    fonts: Fonts,
    pub viewport: ViewportView,
    show_open_package: bool,
    /// File > New map's dialog: the name typed and the kind picked.
    new_map: Option<(String, starter_map::Kind)>,
    /// Build was pressed in the dialog: it closes when that build is done.
    new_map_built: bool,
    palette: palette::PaletteUi,
    reset_layout: bool,
    focus_game: bool,
    /// Docks the Game panel beside the viewport when the own game starts.
    game_dock: layout::GameDock,
    /// The Map tab asked to the front, with the frames left to ask.
    want_tab: Option<(MapTab, u8)>,
    /// A shell.panel destination, retried while Dear ImGui settles its dock.
    want_panel: Option<(String, u8)>,
    previous_surface: Option<Surface>,
    previous_map: Option<String>,
    hint: Option<String>,
    /// Log lines already seen (to scroll to new ones).
    log_seen: usize,
    /// The trigger volume the Scene tab last brought into view.
    volume_shown: Option<usize>,
    /// Native file dialogs. Off in headless renders and tests.
    pub dialogs: bool,
    /// Hold a slow command back a frame behind a notice ([`Held`]). Off
    /// in headless renders and tests, where a command runs in its frame.
    pub defer_slow: bool,
    held: Option<Held>,
    /// The state widgets the last frame drew, by window (`ui::states`).
    pub states: Vec<states::Shown>,
    pub variants: variants::VariantsUi,
    playlists: playlists::PlaylistsUi,
    pub ui_screens: ui_screens::UiScreensUi,
    pub hud: hud::HudUi,
    pub textures: textures::TexturesUi,
    inspector: inspector::InspectorState,
    modeling: modeling::ModelingPanel,
    /// Play and pair (the Game panel; `crate::play`).
    pub play: play::PlayUi,
    /// The Tags tab's UI state, including its field panel.
    pub tags: tags::TagsUi,
    /// The Scripts tab's searches.
    pub scripts: scripts::ScriptsUi,
    /// The browser panel's state.
    pub browser: browser::BrowserUi,
    package: package::PackageUi,
    history: history::HistoryUi,
    /// The Problems panel's state.
    pub problems: problems::ProblemsUi,
    /// The Review panel's state.
    pub review: review::ReviewUi,
    /// The Chat panel's state.
    pub chat: chat::ChatUi,
    /// The map grid's pictures.
    pub map_list: map_list::MapListUi,
    image_editor: image_gen::Editor,
    /// The Sound window over the Tags tool's selected `snd!`.
    sound: sound::SoundUi,
    /// The Animation window over the Tags tool's selected `jmad`.
    anim: anim::AnimUi,
    /// The voice document (`Doc::Voice`): the announcer and the clones.
    voices: voices::VoicesUi,
    playtest_ui: playtest::PlaytestUi,
    /// The Forge map variant document (`Doc::Forge`).
    forge_variant: forge_variant::ForgeVariantUi,
    forge_palette: forge_palette::Palette,
    /// The tag workspace's start page and status-line bar
    /// (`app::workspace`).
    workspace: workspace::WorkspaceUi,
    home: home::HomeUi,
    /// View > Performance (`crate::perf`).
    perf: perf_overlay::PerfOverlay,
    /// What moved in the last frame, so the next is drawn at full rate
    /// (`crate::perf::Redraw`).
    busy: Option<&'static str>,
}

impl Studio {
    /// Ask the level viewport to show its game view on the next frame.
    #[cfg(test)]
    pub(crate) fn request_game_dock(&mut self) {
        self.game_dock.request();
    }

    /// Whether Game is the content of the level's visible viewport.
    #[cfg(test)]
    pub(crate) fn level_shows_game(&self) -> bool {
        let panels = self.keys.panels(self.scope);
        self.scope == Scope::Level
            && self.play.level_game_visible()
            && layout::shows(&panels.viewport)
    }

    /// The fonts the shell pushes.
    pub(crate) fn fonts(&self) -> Fonts {
        self.fonts
    }

    /// Bring the Tags tab in front of the Content browser, as a tag in
    /// front does (tests reach the disc's tag list through it).
    #[cfg(test)]
    pub(crate) fn bring_tags_forward(&mut self) {
        self.want_tab = Some((MapTab::Tags, MapTab::TRIES));
    }

    /// The step of the notice on show, while a slow command is held.
    pub(crate) fn held_step(&self) -> Option<&str> {
        self.held.as_ref().map(|h| h.step.as_str())
    }

    /// Run the frame's commands. A slow one, and those after it, are held
    /// a frame behind a notice when [`Self::defer_slow`] is set.
    pub(crate) fn finish_actions(&mut self, app: &mut App, mut actions: Vec<Action>) {
        if let Some(held) = &mut self.held {
            // In order, after what is already held.
            held.actions.extend(actions);
            return;
        }
        if self.defer_slow
            && let Some(at) = actions.iter().position(|a| slow_step(a).is_some())
        {
            let held = actions.split_off(at);
            let step = slow_step(&held[0]).unwrap_or_default();
            self.held = Some(Held { actions: held, step, shown: false });
        }
        dispatch_actions(app, actions);
    }

    /// Run the held commands once their notice has been on screen.
    fn run_held(&mut self, app: &mut App) {
        if self.held.as_ref().is_some_and(|h| h.shown)
            && let Some(held) = self.held.take()
        {
            dispatch_actions(app, held.actions);
        }
    }

    /// The notice of the held commands: a small window over the middle of
    /// the work area with the step they are on.
    fn busy_notice(&mut self, ui: &Ui) {
        let Some(held) = &mut self.held else {
            return;
        };
        held.shown = true;
        let step = held.step.clone();
        let vp = ui.main_viewport();
        let (pos, size) = (vp.work_pos(), vp.work_size());
        let width = ui.calc_text_size(&step)[0] + 80.0;
        let flags = WindowFlags::NO_DECORATION
            | WindowFlags::NO_MOVE
            | WindowFlags::NO_DOCKING
            | WindowFlags::NO_SAVED_SETTINGS
            | WindowFlags::NO_NAV_FOCUS
            | WindowFlags::ALWAYS_AUTO_RESIZE;
        ui.window("##studio-busy")
            .flags(flags)
            .position(
                [pos[0] + (size[0] - width).max(0.0) * 0.5, pos[1] + size[1] * 0.4],
                Condition::Always,
            )
            .build(|| states::loading_step(ui, &step));
    }

    /// Run a state's button (`app::panel_state::Fix`).
    fn run_fix(&mut self, ui: &Ui, fix: Fix, actions: &mut Vec<Action>) {
        match fix {
            Fix::OpenSource => self.open_source_dialog(actions),
            Fix::ShowLevels => actions.push(Action::ShowHome),
            Fix::CheckProblems => actions.push(Action::RefreshProblems(None)),
            Fix::NewPlaylist => actions.push(Action::NewHopper),
            Fix::StartGame => {
                self.play.play.request(crate::play::pair::Request::StartOwn);
            }
            Fix::ShowLog => {
                let log = layout::focus_name(&self.keys.panels(self.scope).log);
                ui.set_window_focus(Some(log.as_str()));
            }
        }
    }

    pub fn new(fonts: Fonts) -> Self {
        let keys = Keys::new();
        let layouts = Scope::ALL.map(|scope| keys.layout(scope));
        Self {
            keys,
            console: Default::default(),
            layouts,
            scope: Scope::Project,
            previous_scope: None,
            project_name: (0, None),
            show_review: false,
            show_chat: false,
            native_menu: false,
            native_entries: Vec::new(),
            fonts,
            viewport: ViewportView::new(),
            show_open_package: false,
            new_map: None,
            new_map_built: false,
            palette: Default::default(),
            reset_layout: false,
            focus_game: false,
            game_dock: Default::default(),
            want_tab: None,
            want_panel: None,
            previous_surface: None,
            previous_map: None,
            hint: None,
            log_seen: 0,
            volume_shown: None,
            dialogs: true,
            defer_slow: true,
            held: None,
            states: Vec::new(),
            variants: variants::VariantsUi::default(),
            playlists: playlists::PlaylistsUi::default(),
            ui_screens: ui_screens::UiScreensUi::default(),
            hud: hud::HudUi::default(),
            textures: textures::TexturesUi::default(),
            inspector: inspector::InspectorState::default(),
            modeling: modeling::ModelingPanel::default(),
            play: play::PlayUi::default(),
            tags: tags::TagsUi::default(),
            scripts: scripts::ScriptsUi::default(),
            browser: browser::BrowserUi::default(),
            package: package::PackageUi::default(),
            history: history::HistoryUi::default(),
            problems: problems::ProblemsUi::default(),
            review: review::ReviewUi::default(),
            chat: chat::ChatUi::default(),
            map_list: map_list::MapListUi::default(),
            image_editor: Default::default(),
            sound: sound::SoundUi::new(),
            anim: anim::AnimUi::default(),
            voices: voices::VoicesUi::default(),
            playtest_ui: playtest::PlaytestUi::default(),
            forge_variant: Default::default(),
            forge_palette: Default::default(),
            workspace: workspace::WorkspaceUi::default(),
            home: home::HomeUi::default(),
            perf: Default::default(),
            busy: None,
        }
    }

    /// What moved in the last frame and wants the next one now: a game
    /// on the link, a sound playing, the camera gliding, an extraction's
    /// progress. `None`: the window may idle (`crate::perf::Redraw`).
    pub fn busy(&self) -> Option<&'static str> {
        self.busy
    }

    /// [`Self::busy`] for the frame just built.
    fn moving(&self, app: &App, own_game: bool) -> Option<&'static str> {
        if let Some(why) = crate::perf::take_keep_drawing() {
            return Some(why);
        }
        if own_game || self.play.play.is_paired() {
            return Some("game");
        }
        if app.audition.is_playing() {
            return Some("sound");
        }
        if app.workspace.progress().is_some() {
            return Some("workspace");
        }
        None
    }

    /// Build one frame of UI and run the actions it produced.
    pub fn frame(&mut self, ui: &Ui, app: &mut App, api: &mut crate::api::Api, gpu: &mut Gpu<'_>) {
        use crate::perf::span;
        states::begin(self.fonts);
        // What the frame before held back behind its notice.
        self.run_held(app);
        app.poll_convert();
        app.poll_new_map();
        app.poll_cards();
        app.poll_voice_batch();
        app.poll_bot_nav();
        app.poll_ground();
        app.poll_disc_values();
        // The workspace's background extraction, before the status bar
        // reads its progress.
        app.poll_workspace();
        app.poll_jobs();
        // An outside editor's saves of the game type script, before the
        // game link sends the reload they queue.
        game_script::poll(app);
        self.play.update(app);
        // What the agent API opened or closed since the last frame, and
        // the scope those commands left in front. The frame draws that
        // scope to its end: a scope asked for while it draws is shown by
        // the next one.
        app.sync_tabs();
        self.scope = app.scope();
        let scope = self.scope;
        let scope_changed = self.previous_scope != Some(scope);
        if scope_changed && self.previous_scope == Some(Scope::Level) {
            app.pairing.input.request_release();
        }
        let mut actions = Vec::new();
        self.service_window_menu(app, &mut actions);
        // A copy's text goes to the system clipboard; the drag and focus
        // of the frame before are whole (`ui::interact`).
        if let Some(text) = app.take_clipboard_text() {
            interact::set_system_text(ui, &text);
        }
        interact::begin_frame(
            ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP),
        );
        self.shortcuts(ui, app, &mut actions);
        if !self.palette.is_open(ui) && !self.console.keyboard_active() {
            self.play.shortcuts(ui);
        }
        {
            let _t = span("ui.menu");
            self.menu_bar(ui, app, &mut actions);
        }
        interact::sheet(ui);
        interact::files_overlay(ui);
        // Asked for by the frame before (once its tabs exist).
        self.focus_game |= std::mem::take(&mut app.preview.focus_game);
        let focus_game = self.focus_game;
        let bar_span = span("ui.bar");
        let bar_command = bar::draw(ui, app, &mut self.play, &self.fonts, self.dialogs, &mut actions);
        bar::chain(ui, app, &self.fonts);
        drop(bar_span);
        let reset = self.dockspace(ui, bar::height());
        self.hint = None;
        let surface = app.surface();
        let panels = self.keys.panels(scope);
        // Bring the game into the shared view when a session first arrives.
        let link = self.play.play.displayed_link(app);
        let own = link.own.is_some();
        if self.game_dock.update(own || link.paired)
            && scope == Scope::Level
        {
            self.game_dock.done();
            self.play.focus_level_game(app);
        }
        // The left node's tab to bring forward: the scene of a level that
        // opened, the scripts or the tags when their surface is asked for,
        // the browser while no level shows.
        let map_tabs = match scope {
            Scope::Level => surface.is_map(),
            Scope::Disc => true,
            Scope::Project | Scope::Engine | Scope::Package => false,
        };
        if scope_changed || !map_tabs {
            self.want_tab = None;
        }
        if map_tabs {
            let changed = scope_changed || self.previous_surface != Some(surface);
            let map = app.loaded_map().or_else(|| app.loaded_halo1());
            let opened = self.previous_surface.is_some() && self.previous_map.as_deref() != map;
            let asked = match scope {
                Scope::Disc if matches!(app.front_doc(), Some(Doc::Tag(_))) || app.browsing().is_some() => {
                    (changed || reset).then_some(MapTab::Tags)
                }
                Scope::Disc => None,
                _ if surface == Surface::Scripts => (changed || reset).then_some(MapTab::Scripts),
                // A Forge variant in front: the outliner taking the focus
                // would bring the map's tab forward in its place.
                _ if surface == Surface::Tags => None,
                _ if map_is_visible(app) => (changed || reset || opened).then_some(MapTab::Scene),
                _ => None,
            };
            if let Some(tab) = asked {
                self.want_tab = Some((tab, MapTab::TRIES));
            }
        }
        // A focus request only reaches the dock's tab bar on the next
        // frame, and only while nothing else takes focus after it: the
        // windows that appear with a new layout take it, and Dear ImGui
        // selects the last new tab of a node when its windows first dock.
        // So the wanted tab is asked for every frame until it shows in a
        // frame that did not apply a layout. A docked window built in the
        // frame it is focused runs its contents even behind another tab,
        // hidden, so "shows" is the window's own Hidden flag, not whether
        // its contents ran.
        let want = self.want_tab.map(|(tab, _)| tab);
        let pending = (scope == Scope::Level).then(|| panels.patches.clone());
        match scope {
            Scope::Project => {
                let _t = span("ui.home");
                self.home_window(ui, app, gpu, &mut actions);
            }
            Scope::Level => {
                if surface == Surface::Textures {
                    let _t = span("ui.textures");
                    self.textures_windows(ui, app, gpu, &mut actions);
                } else {
                    {
                        let _t = span("ui.scripts");
                        self.scripts_window(ui, app, want == Some(MapTab::Scripts), &mut actions);
                    }
                    {
                        let _t = span("ui.outliner");
                        self.outliner_window(ui, app, want == Some(MapTab::Scene), &mut actions);
                    }
                    {
                        let _t = span("ui.viewport");
                        self.viewport_window(ui, app, gpu, &mut actions);
                    }
                    let _t = span("ui.inspector");
                    self.inspector_window(ui, app, gpu, &mut actions);
                }
                {
                    let _t = span("ui.playtest");
                    ui.window(&self.keys.playtest).build(|| {
                        playtest::draw(ui, app, &mut self.playtest_ui, &mut actions);
                    });
                }
                {
                    let _t = span("ui.render_passes");
                    ui.window(&self.keys.render_passes).build(|| render_passes::draw(ui, app, &mut self.play.play));
                }
                {
                    let _t = span("ui.bench");
                    ui.window(&self.keys.bench).build(|| bench::draw(ui, app));
                }
                {
                    let _t = span("ui.cinematics");
                    app.sync_cinematics();
                    let request = ui.window(&self.keys.cinematics)
                        .build(|| cinematics::draw(ui, app, &mut actions))
                        .flatten();
                    match request {
                        Some(cinematics::GameRequest::Start) => self.play.play.request(Request::Play),
                        Some(cinematics::GameRequest::Pair) => self.play.pair_with_game(app),
                        None => {}
                    }
                }
                // A Forge variant is a centre tab of its level, with its
                // palette's window.
                let _t = span("ui.forge");
                self.forge_palette.draw(ui, app, gpu, &mut self.map_list);
                forge_variant::window(ui, app, &mut self.forge_variant, &mut actions);
            }
            Scope::Engine => {
                {
                    let _t = span("ui.engine");
                    match surface {
                        Surface::Variants => self.variant_windows(ui, app, &mut actions),
                        Surface::Playlists => self.playlist_windows(ui, app, &mut actions),
                        Surface::UiScreens => self.ui_screen_windows(ui, app, gpu, &mut actions),
                        Surface::Hud => self.hud_windows(ui, app, gpu, &mut actions),
                        // A voice in front has no panels but its own.
                        _ => {}
                    }
                }
                let _t = span("ui.voices");
                voices::window(ui, app, &mut self.voices, self.dialogs);
            }
            Scope::Disc => {
                {
                    let _t = span("ui.browser");
                    self.browser_window(ui, app, gpu, false, &mut actions);
                }
                {
                    let _t = span("ui.tags");
                    self.tags_window(ui, app, want == Some(MapTab::Tags), &mut actions);
                }
                {
                    let _t = span("ui.viewport");
                    self.viewport_window(ui, app, gpu, &mut actions);
                }
                if matches!(app.front_doc(), Some(Doc::Tag(_))) || app.browsing().is_some() {
                    let _t = span("ui.inspector");
                    self.inspector_window(ui, app, gpu, &mut actions);
                    let _t = span("ui.bytes");
                    ui.window(&self.keys.bytes).build(|| {
                        tags::hex(ui, app, &self.tags, &self.fonts, gpu, &mut self.map_list, &mut actions);
                    });
                }
                // The seam for sound audition until the tag view tabs exist
                // (docs/apps/studio/rich-editors.md, "One seam for every rich
                // view"), and the same seam for model poses (that page's
                // slice M1): centre tabs beside the viewport.
                {
                    let _t = span("ui.sound");
                    sound::window(ui, app, gpu, &mut self.sound);
                }
                let _t = span("ui.anim");
                anim::window(ui, app, gpu, &mut self.anim);
            }
            Scope::Package => {
                {
                    let _t = span("ui.browser");
                    self.browser_window(ui, app, gpu, false, &mut actions);
                }
                let _t = span("ui.package");
                package::window(ui, app, &self.keys.package, &mut self.package, &mut self.browser, self.dialogs, &mut actions);
            }
        }
        if let Some((tab, tries)) = self.want_tab {
            let key = match tab {
                MapTab::Scene => &self.keys.outliner,
                MapTab::Tags => &self.keys.tags,
                MapTab::Scripts => &self.keys.scripts,
            };
            let done = layout::shows(key) && !reset;
            self.want_tab = (!done && tries > 1).then_some((tab, tries - 1));
        }
        if let Some(pending) = &pending {
            self.play.patches_window(ui, app, pending);
        }
        self.previous_surface = Some(surface);
        self.previous_scope = Some(scope);
        self.previous_map = app.loaded_map().or_else(|| app.loaded_halo1()).map(str::to_owned);
        {
            let _t = span("ui.log");
            self.log_window(ui, app);
        }
        {
            let _t = span("ui.problems");
            self.problems_window(ui, app, &mut actions);
        }
        {
            let _t = span("ui.review");
            self.review_window(ui, app, &mut actions, gpu);
        self.chat_window(ui, app);
        }
        {
            let _t = span("ui.console");
            self.console.window(ui, app, scope, &self.keys.panels(scope).log, &self.fonts);
        }
        {
            let _t = span("ui.image_gen");
            // Image generation: the Generate window over any tool, opened from
            // a bitmap's slot (app::image_gen).
            image_gen::window(ui, app, self.dialogs, &mut actions, &mut self.image_editor, gpu);
            history::window(ui, app, &mut self.history, &mut actions);
        }
        // After the Map tab: Game in the same frame would take its focus.
        if focus_game && self.want_tab.is_none() {
            self.focus_game = false;
            if scope == Scope::Level {
                self.play.focus_level_game(app);
                ui.set_window_focus(Some(layout::focus_name(&self.keys.panels(scope).viewport).as_str()));
            } else {
                open_panel(app, "game");
            }
        }
        self.status_bar(ui, app);
        self.browser.create_modal(ui, &mut actions);
        self.modals(ui, app, &mut actions);
        if scope_changed || !actions.is_empty()
            || ui.is_mouse_clicked(MouseButton::Left) || self.palette.is_open(ui)
        {
            self.want_panel = None;
        }
        if let Some(mut id) = app.command_panel.take() {
            // Review and Chat float: asking for one shows it.
            // The id is the scope's: `review`, `disc-review`, ...
            if id == "review" || id.ends_with("-review") {
                self.show_review = true;
            } else if id == "chat" || id.ends_with("-chat") {
                self.show_chat = true;
            } else if id == "disc-browser" {
                self.browser.show_library();
            } else if id == "package-browser" {
                self.browser.keep_package_scope();
            } else if id == "disc-vr-poses" {
                self.browser.show_vr_poses();
                id = "disc-browser".into();
            } else if id == "live-vr-poses" {
                self.play.open_vr_poses(app);
                id = self.keys.panels(Scope::Level).viewport.stable_id().to_owned();
            } else if id == "game" {
                self.play.focus_level_game(app);
                id = self.keys.panels(Scope::Level).viewport.stable_id().to_owned();
            }
            self.want_tab = None;
            self.focus_game = false;
            self.want_panel = Some((format!("###{id}"), MapTab::TRIES));
        }
        if let Some((name, tries)) = self.want_panel.take() {
            ui.set_window_focus(Some(&name));
            if tries > 1 && (reset || !layout::shows_named(&name)) {
                self.want_panel = Some((name, tries - 1));
            }
        }
        self.palette.draw(ui, app, api);
        self.perf.draw(ui);
        self.busy_notice(ui);
        // The states drawn, and the buttons pressed on them.
        let (shown, fixes) = states::end();
        self.states = shown;
        for fix in fixes {
            self.run_fix(ui, fix, &mut actions);
        }
        let actions_span = span("actions");
        self.finish_actions(app, actions);
        match bar_command {
            Some(bar::Command::Find) => self.palette.open(palette::Mode::Open),
            Some(bar::Command::NewLevel) => {
                self.run_window_item(WindowItem::NewMap, app, &mut Vec::new());
            }
            Some(bar::Command::Content) => open_panel(app, "browser"),
            Some(bar::Command::Packages) => open_panel(app, "packages"),
            Some(bar::Command::Game) => open_panel(app, "game"),
            Some(bar::Command::VrPoses) => open_panel(app, "vr-poses"),
            None => {}
        }
        drop(actions_span);
        self.busy = self.moving(app, own);
    }

    /// Project's landing workspace, independent of any open document.
    fn home_window(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        actions: &mut Vec<Action>,
    ) {
        ui.window(&self.keys.home).build(|| {
            home::draw(
                ui, app, &mut self.home, &mut self.workspace, &mut self.map_list, gpu,
                &self.fonts, self.dialogs, actions,
            );
        });
    }

    /// The context the keys go to (`app::shortcuts::Context`): edit mode
    /// while a mesh is open, the viewport under the mouse, else the
    /// focused panel's, else the level's.
    fn key_context(&self, app: &App) -> Context {
        let map = app.surface().is_map();
        if map && crate::viewport::mesh_tool::mesh_target(app).is_some() {
            return Context::MeshEdit;
        }
        if map && self.viewport.hovered() {
            return Context::Viewport;
        }
        match interact::focused() {
            Some(interact::Panel::Fields) => Context::Fields,
            Some(interact::Panel::Browser) => Context::Browser,
            Some(interact::Panel::Outliner) if map => Context::Outliner,
            _ if map => Context::Scene,
            _ => Context::Global,
        }
    }

    /// Copy, cut, paste, duplicate and delete for the keys' context: a
    /// field panel's act on the field last clicked (a list: the element
    /// its bar shows), the Browser's on the selected tag, the level's on
    /// the selected placements. None where the context has nothing for
    /// the command.
    fn clip_command(
        &self,
        ui: &Ui,
        app: &App,
        command: shortcuts::Command,
        context: Context,
    ) -> Option<Action> {
        use crate::app::interact::{ClipAction, PasteTo, Source};
        use shortcuts::Command as C;
        let clip = |a: ClipAction| Some(Action::Clipboard(a));
        match context {
            Context::Fields => {
                let f = interact::picked_field()?;
                let field = || Source::Field { tag: f.tag, path: f.path.clone() };
                // A list's cut and duplicate are of the element its bar
                // shows; a value's are refused with the reason.
                let element = || {
                    if f.list {
                        let shown = app.tag_fields.form.element(f.tag, &f.path);
                        Source::Element { tag: f.tag, path: format!("{}[{shown}]", f.path) }
                    } else {
                        field()
                    }
                };
                match command {
                    C::Copy => clip(ClipAction::Copy(field())),
                    C::Cut => clip(ClipAction::Cut(element())),
                    C::Duplicate => clip(ClipAction::Duplicate(element())),
                    C::Paste => clip(ClipAction::Paste {
                        to: PasteTo::Field { tag: f.tag, path: f.path.clone() },
                        system: interact::system_text(ui),
                    }),
                    _ => None,
                }
            }
            Context::Browser => match command {
                C::Copy => self
                    .browser
                    .selected_asset()
                    .filter(|a| a.starts_with("tag:"))
                    .and_then(|a| clip(ClipAction::Copy(Source::Tag(a.to_owned())))),
                _ => None,
            },
            Context::Scene | Context::Viewport | Context::Outliner
                if app.surface() == Surface::Scene && app.session.is_open() =>
            {
                let some = !app.session.selection().is_empty();
                match command {
                    C::Copy if some => clip(ClipAction::Copy(Source::Selection)),
                    C::Cut if some => clip(ClipAction::Cut(Source::Selection)),
                    C::Paste => clip(ClipAction::Paste {
                        to: PasteTo::Cursor(None),
                        system: interact::system_text(ui),
                    }),
                    C::Duplicate => Some(Action::Duplicate),
                    C::Delete if app.session.selected().is_some() => Some(Action::Delete),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The keys, from the one table (`app::shortcuts`): each chord
    /// pressed runs the row of the nearest context that has it. A row a
    /// panel runs itself (the nudge keys, edit mode's keymap, a text
    /// field's) is not run here.
    fn shortcuts(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        use shortcuts::Command as C;
        // The game has the keyboard: only the release (the Game panel's
        // Escape) is Studio's (docs/apps/studio/game-view.md, "Input").
        if app.pairing.input.captured() {
            return;
        }
        let context = self.key_context(app);
        interact::set_context(context);
        // Edit mode has Cmd+R (loop cut): the console's command form
        // stands down while a mesh is open.
        let console = if context == Context::MeshEdit {
            self.console.keyboard_active()
        } else {
            self.console.shortcut(ui)
        };
        if self.palette.is_open(ui) || console {
            return;
        }
        let io = ui.io();
        let typing = io.want_text_input();
        let popup = ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP);
        let map = app.surface().is_map();
        if !typing && map && app.session.is_open() {
            if ui.is_mouse_clicked(MouseButton::Extra1) {
                actions.push(Action::Navigate(NavAction::Back));
            }
            if ui.is_mouse_clicked(MouseButton::Extra2) {
                actions.push(Action::Navigate(NavAction::Forward));
            }
        }
        for chord in interact::pressed(ui) {
            let Some(command) = shortcuts::resolve(context, chord) else {
                continue;
            };
            // A text field has the keys but Cmd+P.
            if typing && !matches!(command, C::Palette | C::CommandBar) {
                continue;
            }
            // A menu or a dialog is open: the rows that are live
            // everywhere still run; the level's and the panels' do not
            // (Esc closes the dialog, not the selection).
            let everywhere = matches!(
                command,
                C::Palette
                    | C::CommandBar
                    | C::CheatSheet
                    | C::OpenSource
                    | C::Save
                    | C::Quit
                    | C::Undo
                    | C::Redo
                    | C::Home
                    | C::PreviewInGame
            );
            if popup && !everywhere {
                continue;
            }
            match command {
                C::Palette | C::CommandBar => {
                    if app.pending().is_none()
                        && app.edits.picker.is_none()
                        && !ui.is_popup_open(OPEN_PACKAGE)
                    {
                        self.palette.open(if command == C::Palette {
                            palette::Mode::Open
                        } else {
                            palette::Mode::All
                        });
                        return;
                    }
                }
                C::CheatSheet => interact::toggle_sheet(),
                C::OpenSource => self.open_source_dialog(actions),
                C::Save => {
                    actions.extend(app.front_doc().and_then(|doc| app.doc_save_action(doc)));
                }
                C::ExportMap => self.save_map_dialog(app, actions),
                C::Quit => actions.push(Action::Quit),
                C::Undo => actions.push(Action::Undo),
                C::Redo => actions.push(Action::Redo),
                C::Home => actions.push(Action::ShowHome),
                C::PreviewInGame => actions.push(Action::PreviewInGame(None)),
                C::Peek => {
                    app.frame.peek = match app.frame.peek {
                        Some(_) => None,
                        None => app
                            .frame
                            .hovered
                            .clone()
                            .or_else(|| app.frame.chain.current().map(|l| l.address.clone())),
                    };
                }
                // The chain's own hops; a refusal (nothing behind, nothing
                // ahead) leaves it where it is.
                C::ChainBack => {
                    let _ = app.frame.chain.back(None);
                }
                C::ChainForward => {
                    let _ = app.frame.chain.forward();
                }
                C::NavBack | C::NavForward => {
                    if app.session.is_open() {
                        actions.push(Action::Navigate(if command == C::NavBack {
                            NavAction::Back
                        } else {
                            NavAction::Forward
                        }));
                    }
                }
                C::Copy | C::Cut | C::Paste | C::Duplicate | C::Delete => {
                    // Edit mode's own keys edit the mesh; the level's
                    // clipboard and delete stand down behind them.
                    if context != Context::MeshEdit {
                        actions.extend(self.clip_command(ui, app, command, context));
                    }
                }
                C::Find => {
                    use interact::Panel;
                    interact::find(match (interact::focused(), app.surface()) {
                        (Some(Panel::Tags), _) => Panel::Fields,
                        (Some(panel), _) => panel,
                        (None, Surface::Tags) => Panel::Fields,
                        (None, Surface::Scripts) => Panel::Scripts,
                        (None, _) if map => Panel::Outliner,
                        (None, _) => Panel::Browser,
                    });
                }
                C::StepOut => {
                    // A peek is the innermost thing: Esc closes it first.
                    if app.frame.peek.take().is_some() {
                        continue;
                    }
                    if context == Context::Fields && app.surface() == Surface::Tags {
                        if app.session.is_open() {
                            actions.push(Action::Navigate(NavAction::Back));
                        }
                    } else if self.viewport.tool_armed() {
                        self.viewport.disarm();
                    } else if app.surface() == Surface::Scene {
                        actions.push(Action::StepOut);
                    }
                }
                // Gizmo and camera keys, when the camera is not flying
                // with them.
                C::GizmoMove | C::GizmoRotate | C::GizmoScale | C::LocalAxes | C::Frame | C::FrameAll
                    if self.viewport.looking() => {}
                C::GizmoMove => self.viewport.op = GizmoOp::Translate,
                C::GizmoRotate => self.viewport.op = GizmoOp::Rotate,
                C::GizmoScale => self.viewport.op = GizmoOp::Scale,
                C::LocalAxes => self.viewport.local = !self.viewport.local,
                C::Frame => actions.push(Action::FocusSelected),
                C::FrameAll => actions.push(Action::FrameAll),
                C::RowUp | C::RowDown => {
                    let step = if command == C::RowUp { -1 } else { 1 };
                    if app.surface() == Surface::Scene
                        && let Some(row) = app.row_step(step)
                    {
                        actions.push(Action::Select(Some(row)));
                    }
                }
            }
        }
        if typing || !map {
            return;
        }
        // Edit mode has the keys: the Blender preset on the open mesh
        // (docs/tools/mesh-edit/modeling.md, "Keys").
        if self.viewport.mesh_keys(ui, app, actions) {
            return;
        }
        // The nudge keys, under the mouse.
        let cmd = io.key_ctrl() || io.key_super();
        if !cmd
            && !popup
            && !self.viewport.looking()
            && !io.key_alt()
            && app.surface() == Surface::Scene
            && self.viewport.hovered()
        {
            tool_options::nudge_keys(ui, app, self.viewport.local, actions);
        }
    }

    fn open_source_dialog(&self, actions: &mut Vec<Action>) {
        if self.dialogs {
            open_source_dialog(actions);
        }
    }

    fn open_folder_dialog(&self, actions: &mut Vec<Action>) {
        if !self.dialogs {
            return;
        }
        if let Some(p) = rfd::FileDialog::new()
            .set_title("Open a folder of maps")
            .pick_folder()
        {
            actions.push(Action::OpenSource(p));
        }
    }

    fn save_path_dialog(&self, app: &App) -> Option<PathBuf> {
        if !self.dialogs {
            return None;
        }
        rfd::FileDialog::new()
            .set_title("Export map")
            .add_filter("Map", &["map"])
            .set_file_name(app.suggested_save_name())
            .save_file()
    }

    fn save_map_dialog(&self, app: &App, actions: &mut Vec<Action>) {
        if !app.session.is_open() {
            return;
        }
        if let Some(p) = self.save_path_dialog(app) {
            actions.push(Action::SaveMapAs(p));
        }
    }

    fn menu_bar(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        use WindowItem::*;
        // macOS: the system menu bar holds the menus (`native_menu`).
        if self.native_menu {
            self.native_menu_frame(ui, app, actions);
            return;
        }
        let Some(_bar) = ui.begin_main_menu_bar() else {
            return;
        };
        if let Some(_m) = ui.begin_menu("File") {
            for item in [NewMap, OpenSource, OpenFolder] {
                self.window_menu_item(ui, app, item, actions);
            }
            ui.separator();
            self.tool_file_menu(ui, app, actions);
            ui.separator();
            let save = app.front_doc().and_then(|doc| app.doc_save_action(doc));
            if ui.menu_item_enabled_selected_with_shortcut(
                "Save",
                shortcuts::text(shortcuts::Command::Save),
                false,
                save.is_some(),
            ) {
                actions.extend(save);
            }
            self.window_menu_item(ui, app, OpenPackage, actions);
            ui.separator();
            menu_action(ui, app, MenuCommand::Quit, None, false, actions);
        }
        if let Some(_m) = ui.begin_menu("Edit") {
            self.window_menu_item(ui, app, CommandBar, actions);
            self.window_menu_item(ui, app, QuickOpen, actions);
            ui.separator();
            menu_action(ui, app, MenuCommand::Undo, Some(icon::UNDO), false, actions);
            menu_action(ui, app, MenuCommand::Redo, Some(icon::REDO), false, actions);
            ui.separator();
            // The clipboard, for the panel that had the keys when the
            // menu opened (`Self::clip_command`).
            let context = interact::context();
            for (label, command) in [
                ("Cut", shortcuts::Command::Cut),
                ("Copy", shortcuts::Command::Copy),
                ("Paste", shortcuts::Command::Paste),
            ] {
                let action = self.clip_command(ui, app, command, context);
                if ui.menu_item_enabled_selected_with_shortcut(
                    label,
                    shortcuts::text(command),
                    false,
                    action.is_some(),
                ) {
                    actions.extend(action);
                }
            }
            // The front document's commands: what its strip does not hold.
            doc_header::edit_menu(ui, app, actions, &mut self.browser);
            ui.separator();
            menu_action(ui, app, MenuCommand::Duplicate, Some(icon::COPY), false, actions);
            menu_action(ui, app, MenuCommand::Delete, Some(icon::TRASH), false, actions);
            ui.separator();
            menu_action(
                ui,
                app,
                MenuCommand::AllowGrowth,
                None,
                app.session.allow_growth(),
                actions,
            );
            if ui.is_item_hovered() {
                ui.tooltip_text(scenario_edit::GROWTH_REFUSAL);
            }
            menu_action(
                ui,
                app,
                MenuCommand::AllowUnverifiedGeometry,
                None,
                app.modeling.allow_unverified,
                actions,
            );
            if ui.is_item_hovered() {
                ui.tooltip_text(crate::app::modeling::UNVERIFIED_REFUSAL);
            }
        }
        if let Some(_m) = ui.begin_menu("View") {
            menu_action(ui, app, MenuCommand::FrameAll, Some(icon::MAXIMIZE), false, actions);
            menu_action(ui, app, MenuCommand::FocusSelected, Some(icon::FOCUS), false, actions);
            ui.separator();
            for item in [Move, Rotate, Scale, Local, SnapGrid, SnapAngles] {
                self.window_menu_item(ui, app, item, actions);
            }
            menu_action(ui, app, MenuCommand::Overlay, None, app.overlay_shown(), actions);
            ui.separator();
            // The Home tab, and the panels the bottom drawer does not hold.
            if ui.menu_item_enabled_selected_with_shortcut(
                "Home",
                shortcuts::text(shortcuts::Command::Home),
                app.home_front(),
                true,
            ) && !app.home_front()
            {
                actions.push(Action::ShowHome);
            }
            if ui.menu_item_enabled_selected_no_shortcut("Review", self.show_review, true) {
                self.show_review = !self.show_review;
            }
            if ui.menu_item_enabled_selected_no_shortcut("Chat", self.show_chat, true) {
                self.show_chat = !self.show_chat;
            }
            ui.separator();
            // What the Preview and Game menus held: submenus here, so the
            // menu bar is File, Edit, View and Help.
            if let Some(_m) = ui.begin_menu("Preview") {
                preview_switch::menu(ui, app, actions);
            }
            self.game_menu(ui, app, actions);
            ui.separator();
            self.window_menu_item(ui, app, ResetLayout, actions);
            ui.set_item_tooltip("Put this layout's panels back where they start");
        }
        if let Some(_m) = ui.begin_menu("Help") {
            self.window_menu_item(ui, app, CommandBar, actions);
            self.window_menu_item(ui, app, QuickOpen, actions);
            // Every key, from the one table (`app::shortcuts`).
            if ui.menu_item_with_shortcut(
                "Keyboard shortcuts",
                shortcuts::text(shortcuts::Command::CheatSheet),
            ) {
                interact::toggle_sheet();
            }
            ui.separator();
            ui.text_disabled("Tabs");
            ui.text_disabled(format!("  {}  Home", shortcuts::text(shortcuts::Command::Home)));
            ui.separator();
            ui.text_disabled("Viewport");
            for line in [
                "  W E R  move, rotate, scale",
                "  X  local or world axes",
                "  F  focus the selection",
                "  Home  frame the level",
            ] {
                ui.text_disabled(line);
            }
            ui.separator();
            ui.text_disabled("Game");
            for line in ["  F5  play", "  Shift+F5  stop", "  Cmd+Enter  preview in game"] {
                ui.text_disabled(line);
            }
        }
        self.project_chip(ui, app, actions);
    }

    /// How many frames the project's name is kept before it is read again:
    /// the edit target is a file under the data root.
    const PROJECT_NAME_FRAMES: u32 = 120;

    /// The project chip at the end of the menu bar (docs/apps/studio/studio-redesign.md,
    /// "The shell"): the package edits land in, with a menu to switch it,
    /// start a new one and reach Manage packages.
    fn project_chip(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        if self.project_name.0 == 0 {
            let target = app.edit_target();
            let name = target.as_ref().map(|id| {
                app.local_packages()
                    .into_iter()
                    .find(|(p, _)| p == id)
                    .map_or_else(|| id.clone(), |(_, name)| name)
            });
            self.project_name.1 = name;
        }
        self.project_name.0 = (self.project_name.0 + 1) % Self::PROJECT_NAME_FRAMES;
        let label = format!(
            "{}###project-chip",
            self.project_name.1.as_deref().unwrap_or("No project")
        );
        let Some(_m) = ui.begin_menu(label) else {
            return;
        };
        ui.text_disabled("Edits go to");
        let target = app.edit_target();
        for (id, name) in app.local_packages() {
            let on = target.as_deref() == Some(id.as_str());
            if ui.menu_item_enabled_selected_no_shortcut(format!("{name}###project-{id}"), on, true)
                && !on
            {
                actions.push(Action::ChooseEditTarget(crate::app::EditChoice::Existing(id)));
                // Read again on the next frame.
                self.project_name.0 = 0;
            }
        }
        ui.separator();
        if ui.menu_item("New project...") {
            app.edits.open_picker();
            self.project_name.0 = 0;
        }
        // Packages and Live become one window in a later slice.
        ui.menu_item_enabled_selected_no_shortcut("Manage packages...", false, false);
    }

    /// The dockspace host between the bar and the status bar: the dock
    /// tree of the scope shown, laid out as its default the first time it
    /// shows. Returns whether that layout was applied this frame.
    fn dockspace(&mut self, ui: &Ui, bar_height: f32) -> bool {
        let vp = ui.main_viewport();
        let (pos, size) = (vp.work_pos(), vp.work_size());
        ui.set_next_window_viewport(vp.id());
        let flags = WindowFlags::NO_DOCKING
            | WindowFlags::NO_TITLE_BAR
            | WindowFlags::NO_COLLAPSE
            | WindowFlags::NO_RESIZE
            | WindowFlags::NO_MOVE
            | WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS
            | WindowFlags::NO_NAV_FOCUS
            | WindowFlags::NO_SAVED_SETTINGS;
        let rounding = ui.push_style_var(StyleVar::WindowRounding(0.0));
        let border = ui.push_style_var(StyleVar::WindowBorderSize(0.0));
        let padding = ui.push_style_var(StyleVar::WindowPadding([4.0, 4.0]));
        let scope = self.scope;
        let root = ui.get_id(layout::dock_name(scope));
        // The other scopes' dock trees that exist: kept alive, hidden,
        // with their windows docked where they were left.
        let others: Vec<_> = Scope::ALL
            .into_iter()
            .filter(|&other| other != scope)
            .map(|other| ui.get_id(layout::dock_name(other)))
            .filter(|id| layout::has_dock_node(id.raw()))
            .collect();
        let reset = std::mem::take(&mut self.reset_layout);
        let apply = if reset {
            DockLayoutApply::Replace
        } else {
            DockLayoutApply::IfMissing
        };
        let fresh = !layout::has_dock_node(root.raw());
        if self.previous_scope != Some(scope) && !fresh && apply == DockLayoutApply::IfMissing {
            self.keys.seed_saved_layout(scope);
        }
        let layout = &self.layouts[scope.index()];
        let mut result = Ok(root);
        ui.window("##dock-host")
            .flags(flags)
            .position([pos[0], pos[1] + bar_height], Condition::Always)
            .size(
                [size[0], (size[1] - bar_height - theme::STATUS_BAR).max(1.0)],
                Condition::Always,
            )
            .build(|| {
                for other in others.iter().copied() {
                    if let Err(e) = ui
                        .dockspace()
                        .root_id(other)
                        .current_window(ui.content_region_avail())
                        .flags(DockNodeFlags::KEEP_ALIVE_ONLY)
                        .build()
                    {
                        eprintln!("dockspace: {e}");
                    }
                }
                result = ui
                    .dockspace()
                    .root_id(root)
                    .current_window(ui.content_region_avail())
                    .layout(layout, apply)
                    .build();
            });
        padding.pop();
        border.pop();
        rounding.pop();
        if let Err(e) = result {
            eprintln!("dockspace: {e}");
        }
        fresh || apply == DockLayoutApply::Replace
    }

    /// The File menu's items for the editor in front.
    fn tool_file_menu(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        use WindowItem::*;
        let items: &[WindowItem] = match app.surface() {
            Surface::Hud => &[],
            Surface::Textures => &[ImportPng, ExportPng],
            Surface::Variants => &[ImportVariant],
            Surface::Playlists => {
                menu_action(ui, app, MenuCommand::NewPlaylist, Some(icon::PLUS), false, actions);
                menu_action(ui, app, MenuCommand::DefaultPlaylist, None, false, actions);
                &[OpenPlaylist, ExportPlaylist]
            }
            Surface::Scene | Surface::UiScreens | Surface::Tags | Surface::Scripts | Surface::Package => &[],
        };
        for &item in items {
            self.window_menu_item(ui, app, item, actions);
        }
    }

    fn variant_windows(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        let fonts = &self.fonts;
        let st = &mut self.variants;
        let keys = &self.keys.variants;
        ui.window(&keys.list)
            .build(|| variants::list(ui, app, st, fonts, actions));
        ui.window(&keys.center)
            .build(|| {
                if app.front_doc() != Some(crate::app::Doc::Rules) {
                    doc_header::draw(ui, app, actions, &mut self.browser);
                }
                variants::settings(ui, app, st, fonts, actions);
            });
        ui.window(&keys.inspector)
            .build(|| variants::inspector(ui, app, st, fonts, self.dialogs, actions));
        // Docked beside the settings, but never takes the tab from them
        // when it first appears; it is opened by picking its tab.
        ui.window(&self.keys.rules)
            .flags(dear_imgui_rs::WindowFlags::NO_FOCUS_ON_APPEARING)
            .build(|| {
                if app.front_doc() == Some(crate::app::Doc::Rules) {
                    doc_header::draw(ui, app, actions, &mut self.browser);
                }
                game_script::window(ui, app, fonts, self.dialogs);
            });
        // Opening a script (from its toolbar or `rules.open`) picks its tab,
        // asked each frame until the window's body has drawn: a request
        // made before the dock layout exists is lost.
        if app.rules.show {
            let name = format!("###{}", self.keys.rules.stable_id());
            ui.set_window_focus(Some(name.as_str()));
        }
    }

    fn playlist_windows(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        let fonts = &self.fonts;
        let dialogs = self.dialogs;
        let keys = &self.keys.playlists;
        ui.window(&keys.list)
            .build(|| playlists::list(ui, app, fonts, dialogs, actions));
        ui.window(&keys.center)
            .build(|| {
                doc_header::draw(ui, app, actions, &mut self.browser);
                playlists::entries(ui, app, fonts, actions);
            });
        let st = &mut self.playlists;
        ui.window(&keys.inspector)
            .build(|| playlists::inspector(ui, app, st, fonts, dialogs, actions));
    }

    fn ui_screen_windows(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        actions: &mut Vec<Action>,
    ) {
        let fonts = &self.fonts;
        let st = &mut self.ui_screens;
        let keys = &self.keys.screens;
        ui.window(&keys.list)
            .build(|| ui_screens::tree(ui, app, st, fonts, actions));
        ui.window(&keys.center)
            .flags(WindowFlags::HORIZONTAL_SCROLLBAR)
            .build(|| {
                doc_header::draw(ui, app, actions, &mut self.browser);
                ui_screens::preview(ui, app, st, gpu, actions);
            });
        ui.window(&keys.inspector)
            .build(|| ui_screens::inspector(ui, app, st, fonts, self.dialogs, actions));
    }

    fn hud_windows(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, actions: &mut Vec<Action>) {
        let fonts = &self.fonts;
        let st = &mut self.hud;
        let keys = &self.keys.hud;
        ui.window(&keys.list)
            .build(|| hud::tree(ui, app, st, fonts, actions));
        ui.window(&keys.center)
            .flags(WindowFlags::HORIZONTAL_SCROLLBAR)
            .build(|| {
                doc_header::draw(ui, app, actions, &mut self.browser);
                hud::preview(ui, app, st, fonts, gpu, actions);
            });
        ui.window(&keys.inspector)
            .build(|| hud::inspector(ui, app, st, fonts, self.dialogs, actions));
    }

    fn textures_windows(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, actions: &mut Vec<Action>) {
        let fonts = &self.fonts;
        let st = &mut self.textures;
        let keys = &self.keys.textures;
        ui.window(&keys.list)
            .build(|| textures::list(ui, app, st, actions));
        ui.window(&keys.center)
            .flags(WindowFlags::HORIZONTAL_SCROLLBAR)
            .build(|| {
                doc_header::draw(ui, app, actions, &mut self.browser);
                textures::canvas(ui, app, st, fonts, gpu, actions);
            });
        ui.window(&keys.inspector)
            .build(|| textures::inspector(ui, app, st, self.dialogs, actions));
    }

    fn tags_window(
        &mut self,
        ui: &Ui,
        app: &mut App,
        focus: bool,
        actions: &mut Vec<Action>,
    ) {
        app.sync_tags();
        let fonts = &self.fonts;
        let st = &mut self.tags;
        let window = ui.window(&self.keys.tags)
            .flags(WindowFlags::NO_FOCUS_ON_APPEARING)
            .focused(focus);
        window.build(|| {
            interact::panel(ui, interact::Panel::Tags);
            if ui.is_window_focused()
                && app.surface() != Surface::Tags
                && self.previous_surface == Some(app.surface())
            {
                actions.push(Action::Show(Surface::Tags));
            }
            tags::tree(ui, app, st, fonts, actions);
        });
    }

    fn scripts_window(
        &mut self,
        ui: &Ui,
        app: &mut App,
        focus: bool,
        actions: &mut Vec<Action>,
    ) {
        let fonts = &self.fonts;
        let st = &mut self.scripts;
        let dialogs = self.dialogs;
        let previous = self.previous_surface;
        let window = ui.window(&self.keys.scripts)
            .flags(WindowFlags::NO_FOCUS_ON_APPEARING)
            .focused(focus);
        window.build(|| {
            interact::panel(ui, interact::Panel::Scripts);
            if ui.is_window_focused()
                && app.surface() != Surface::Scripts
                && previous == Some(app.surface())
            {
                actions.push(Action::Show(Surface::Scripts));
            }
            // Read only while the tab shows: the tables are read when a
            // map opens and this tab is first drawn for it.
            app.sync_scripts();
            scripts::list(ui, app, st, fonts, dialogs, actions);
        });
    }

    /// The browser: every tag of the tree by path, the packages and Live
    /// (`ui/browser.rs`); its "..." menu chooses the source the tree's
    /// maps are read from.
    fn browser_window(
        &mut self,
        ui: &Ui,
        app: &App,
        gpu: &mut Gpu<'_>,
        focus: bool,
        actions: &mut Vec<Action>,
    ) {
        let mut st = std::mem::take(&mut self.browser);
        if self.scope == Scope::Package {
            st.keep_package_scope();
        } else {
            st.show_library();
        }
        // The rows' thumbnails are pictures on the GPU beside the map
        // grid's (`MapListUi::picture`).
        let mut pictures = std::mem::take(&mut self.map_list);
        // A new link view (Where used, Show edits) brings the panel forward.
        let focus = st.take_browse(app.browse.serial) || focus;
        let key = self.keys.panels(self.scope).browser.clone();
        ui.window(&key).focused(focus).build(|| {
            states::panel(ui, app, Panel::Browser);
            interact::panel(ui, interact::Panel::Browser);
            browser::draw(ui, app, &mut st, gpu, &mut pictures, self.dialogs, actions);
            match st.take_source_request() {
                Some(browser::SourceRequest::Open) => self.open_source_dialog(actions),
                Some(browser::SourceRequest::Folder) => self.open_folder_dialog(actions),
                None => {}
            }
        });
        self.map_list = pictures;
        self.browser = st;
    }

    fn outliner_window(
        &mut self,
        ui: &Ui,
        app: &mut App,
        focus: bool,
        actions: &mut Vec<Action>,
    ) {
        let window = ui.window(&self.keys.outliner)
            .flags(WindowFlags::NO_FOCUS_ON_APPEARING)
            .focused(focus);
        window.build(|| {
            interact::panel(ui, interact::Panel::Outliner);
            if ui.is_window_focused()
                && matches!(app.surface(), Surface::Tags | Surface::Scripts)
                && self.previous_surface == Some(app.surface())
            {
                actions.push(Action::Show(Surface::Scene));
            }
            if ui.is_window_hovered_with_flags(WindowHoveredFlags::CHILD_WINDOWS) && map_is_visible(app) {
                self.hint = Some("Click to select · Cmd/Ctrl toggles · Shift selects a range".into());
            }
            if let Some(view) = app.halo1_view() {
                halo1_outliner(ui, app, view, actions);
                return;
            }
            if !states::panel(ui, app, Panel::Scene) {
                return;
            }
            ui.set_next_item_width(-1.0);
            interact::find_here(ui, interact::Panel::Outliner);
            ui.input_text("##outliner-filter", &mut app.filter)
                .hint(format!("{} Filter placements", icon::SEARCH))
                .build();
            let sel = app.session.selected();
            let many = app.session.selection().len() > 1;
            let (remove, add) = match sel {
                _ if many => (
                    app.session.remove_selection_refusal(),
                    app.session.duplicate_selection_refusal(),
                ),
                Some((kind, _)) => (
                    app.session.remove_refusal(kind),
                    app.session.add_refusal(kind),
                ),
                None => (Some("Select a placement"), Some("Select a placement")),
            };
            let d = ui.begin_disabled_with_cond(add.is_some());
            if ui.button(format!("{} Duplicate", icon::COPY)) {
                actions.push(Action::Duplicate);
            }
            d.end();
            if let Some(why) = add {
                ui.set_item_tooltip(why);
            }
            ui.same_line();
            let d = ui.begin_disabled_with_cond(remove.is_some());
            if ui.button(format!("{} Delete", icon::TRASH)) {
                actions.push(Action::Delete);
            }
            d.end();
            if let Some(why) = remove {
                ui.set_item_tooltip(why);
            }
            if many {
                ui.same_line();
                ui.text_disabled(format!("{} selected", app.session.selection().len()));
            }
            ui.separator();
            areas::picker(ui, app, "outliner", actions);
            let filter = app.filter.trim().to_owned();
            let ground_state = app.ground_state();
            let session = &app.session;
            let Some(scenario) = session.scenario() else {
                return;
            };
            let io = ui.io();
            let (toggle, range) = (io.key_ctrl() || io.key_super(), io.key_shift());
            let mut place = None;
            let mut label_place = None;
            theme::panel_body(ui, "##outliner-body", || {
                for b in &scenario.blocks {
                    let kind = b.def.kind;
                    let shown: Vec<usize> = (0..b.len())
                        .filter(|&i| outliner::placement_matches(&filter, scenario, kind, i))
                        .collect();
                    if !filter.is_empty() && shown.is_empty() {
                        continue;
                    }
                    let count = if filter.is_empty() {
                        format!("{}", b.len())
                    } else {
                        format!("{} of {}", shown.len(), b.len())
                    };
                    let header = format!("{}  {}  ({count})", theme::block_icon(kind), b.def.label);
                    let mut node = ui
                        .tree_node_config(format!("block-{kind:?}"))
                        .label(header)
                        .span_avail_width(true);
                    if !filter.is_empty() {
                        // A search opens every block with a match.
                        node = node.opened(true, Condition::Always);
                    }
                    let node = node.push();
                    if let Some(_p) = ui.begin_popup_context_item() {
                        place = entry_menu(ui, session, kind, None, actions).or(place);
                    }
                    let Some(_node) = node else { continue };
                    // Only the rows in view are built: a block can hold
                    // hundreds of placements.
                    for row in ListClipper::new(shown.len()).begin(ui).iter() {
                        let i = shown[row];
                        let label = outliner::label(scenario, kind, i);
                        if let Some(reference) = scenario.object_tag(kind, i).filter(|r| !r.is_none()) {
                            theme::link_badge(ui, crate::play::LinkTone::View, &crate::app::kinds::group_id(reference.group));
                            ui.same_line();
                        }
                        let issue = inspector::issues(app).placement_row(kind, i);
                        // A row drags (the whole selection when it is part
                        // of it) and takes a row of its block, which moves
                        // there, with the reason when it cannot.
                        let mut dropped = None;
                        if inspector::marked_row(ui, label, issue, |label| {
                            let clicked = ui
                                .selectable_config(format!("{label}###{kind:?}-{i}"))
                                .selected(session.is_selected((kind, i)))
                                .allow_double_click(true)
                                .build();
                            interact::drag_source(ui, &label, || {
                                let all = session.selection();
                                crate::app::interact::Payload::Placements(
                                    if all.len() > 1 && all.contains(&(kind, i)) {
                                        all
                                    } else {
                                        vec![(kind, i)]
                                    },
                                )
                            });
                            dropped = interact::drop_target(
                                ui,
                                |p| {
                                    matches!(p, crate::app::interact::Payload::Placements(_))
                                        .then_some(crate::app::interact::Target::Placement(kind, i))
                                },
                                |p, t| app.drop_check(p, t),
                            );
                            clicked
                        }) {
                            actions.push(
                                match outliner::click((kind, i), toggle, range, sel, &shown) {
                                    outliner::Click::One(e) => Action::Select(Some(e)),
                                    outliner::Click::Toggle(e) => Action::ToggleSelect(e),
                                    outliner::Click::Many(all) => Action::SelectMany(all),
                                },
                            );
                            if ui.is_mouse_double_clicked(dear_imgui_rs::MouseButton::Left) {
                                actions.push(Action::FocusSelected);
                            }
                        }
                        actions.extend(dropped);
                        if let Some(_p) = ui.begin_popup_context_item() {
                            place = entry_menu(ui, session, kind, Some(i), actions).or(place);
                        }
                    }
                }
                volume_outliner(ui, session, &filter, &mut self.volume_shown, actions);
                label_place = ground_outliner(ui, session, &filter, ground_state, actions);
        });
                if let Some((kind, like)) = place {
                    self.viewport.arm_place(kind, like);
                }
                if label_place.is_some() {
                    self.viewport.disarm();
                    self.viewport.placing_label = label_place;
                }
            });
    }

    fn viewport_window(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        actions: &mut Vec<Action>,
    ) {
        let padding = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
        let viewport = &mut self.viewport;
        let play = &mut self.play;
        let key = self.keys.panels(self.scope).viewport.clone();
        ui.window(&key)
            .flags(WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE)
            .build(|| {
                // One row over the picture: the document's chip, the tools
                // and the preview switch (docs/apps/studio/studio-redesign.md,
                // "The shell").
                let source = app.front_doc().filter(|&doc| app.source_asset(doc).is_some());
                if self.scope == Scope::Disc {
                    if browser::selection(
                        ui, app, &mut self.browser, gpu, &mut self.map_list, actions, source.is_none(),
                    ) {
                        return;
                    }
                    if source.is_none() && !matches!(app.front_doc(), Some(Doc::Tag(_))) {
                        theme::empty_card(ui, &self.fonts, "Choose an asset in Content", || {});
                        return;
                    }
                }
                if source.is_none() {
                    if self.scope == Scope::Level {
                        play.level_view_switch(ui, app);
                        ui.same_line();
                        ui.set_next_item_width(140.0);
                        if let Some(_tools) = ui.begin_combo("##level-workspaces", "Level tools") {
                            for (label, panel) in [
                                ("Cinematics", "cinematics"),
                                ("Playtest", "playtest"),
                                ("Patches", "patches"),
                                ("Render passes", "render-passes"),
                                ("Bench", "bench"),
                            ] {
                                if ui.menu_item(label) {
                                    open_panel(app, panel);
                                }
                            }
                        }
                    }
                    if self.scope == Scope::Level && play.level_game_visible() {
                        play.level_game(ui, app, gpu, viewport, &mut self.hint);
                        return;
                    }
                }
                ui.dummy([0.0, 1.0]);
                ui.dummy([0.0, 0.0]);
                ui.same_line_with_spacing(0.0, theme::STRIP_EDGE);
                let strip = doc_header::lead(ui, app, actions, &mut self.browser);
                if source.is_none() && map_is_visible(app) {
                    if app.front_doc().is_some() {
                        ui.same_line_with_spacing(0.0, theme::STRIP_GAP);
                    }
                    toolbar::draw(ui, app, viewport, actions, &mut self.hint, strip.tools_right);
                }
                doc_header::tail(ui, app, actions, strip);
                if let Some(doc) = source {
                    browser::source_view(ui, app, doc, actions, &mut play.play);
                    return;
                }
                if map_is_visible(app) {
                    viewport.draw(ui, app, gpu, actions);
                    play.overlay(ui, app, viewport.shown().map(|(r, _)| r));
                    tool_options::footer(ui, app, viewport.shown().map(|(r, _)| r));
                    if viewport.hovered() || viewport.looking() {
                        self.hint = Some(viewport.tool_hint().unwrap_or_else(|| {
                            "RMB look and fly · Alt+LMB orbit · MMB pan · Wheel dolly".into()
                        }));
                    }
                } else {
                    states::panel(ui, app, Panel::Viewport);
                }
            });
        padding.pop();
    }

    fn inspector_window(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        actions: &mut Vec<Action>,
    ) {
        let mut state = std::mem::take(&mut self.inspector);
        // The closure borrows the whole shell, so the key is its own value.
        let key = self.keys.panels(self.scope).inspector.clone();
        ui.window(&key).build(|| {
            interact::panel(ui, interact::Panel::Fields);
            let link = self.play.play.displayed_link(app);
            if matches!(
                link.state,
                crate::play::LinkState::Editing { .. } | crate::play::LinkState::Blocked { .. }
            ) {
                theme::link_badge(ui, link.tone, "Live");
                if let Some(why) = &link.why {
                    ui.set_item_tooltip(why);
                }
            }
            if app.surface() == Surface::Tags {
                tags::fields(
                    ui,
                    app,
                    &mut self.tags,
                    &self.fonts,
                    self.dialogs,
                    gpu,
                    &mut self.map_list,
                    actions,
                );
                return;
            }
            if app.surface() == Surface::Scripts {
                scripts::source(ui, app, &mut self.scripts, &self.fonts, actions);
                return;
            }
            if let Some(view) = app.halo1_view() {
                self.halo1_inspector(ui, app, view, actions);
                return;
            }
            if let Some(c) = app.compare() {
                compare_banner(ui, c);
            }
            inspector::draw(ui, &self.fonts, app, &mut state);
            modeling::section(ui, app, &mut self.modeling, gpu, &mut self.map_list, actions);
        });
        self.inspector = state;
    }

    fn log_window(&mut self, ui: &Ui, app: &App) {
        let key = self.keys.panels(self.scope).log.clone();
        ui.window(&key).build(|| {
            if !states::panel(ui, app, Panel::Log) {
                return;
            }
            theme::panel_body(ui, "##log-lines", || {
                // Only the rows in view are built: the log only grows.
                let log = app.log();
                for i in ListClipper::new(log.len()).begin(ui).iter() {
                    let line = &log[i];
                    let (color, mark) = match &line.status {
                        Status::Info(_) => (theme::DIM, icon::INFO),
                        Status::Error(_) => (theme::ERROR, icon::ALERT),
                    };
                    ui.text_colored(theme::DIM, format!("{:>8.2}", line.at));
                    ui.same_line();
                    ui.text_colored(color, mark);
                    ui.same_line();
                    ui.text(line.status.text());
                }
                if app.log().len() != self.log_seen {
                    self.log_seen = app.log().len();
                    ui.set_scroll_here_y(1.0);
                }
            });
        });
    }

    /// The Problems panel (`ui/problems.rs`). A row that opens a package
    /// shows it in the browser.
    fn problems_window(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        if let Some(asset) = app.problems.reveal.take() {
            let package = asset.starts_with("package:") || asset.starts_with("item:");
            open_panel(app, if package { "packages" } else { "browser" });
            self.browser.reveal(&asset);
        }
        let mut st = std::mem::take(&mut self.problems);
        let focus = st.focus > 0;
        st.focus = st.focus.saturating_sub(1);
        let key = self.keys.panels(self.scope).problems.clone();
        ui.window(&key).focused(focus).build(|| {
            problems::draw(ui, app, &mut st, actions);
        });
        self.problems = st;
    }

    /// The Review panel (`ui/review.rs`): a floating window View shows. An
    /// item opened from elsewhere, or `shell.panel review`, shows it and
    /// brings it forward.
    fn review_window(
        &mut self,
        ui: &Ui,
        app: &mut App,
        actions: &mut Vec<Action>,
        gpu: &mut Gpu<'_>,
    ) {
        let mut st = std::mem::take(&mut self.review);
        if std::mem::take(&mut app.reviews.focus) {
            st.focus = 3;
            self.show_review = true;
        }
        if !self.show_review {
            self.review = st;
            return;
        }
        let focus = st.focus > 0;
        st.focus = st.focus.saturating_sub(1);
        let key = self.keys.panels(self.scope).review.clone();
        let mut open = true;
        ui.window(&key)
            .opened(&mut open)
            .size([520.0, 360.0], Condition::FirstUseEver)
            .focused(focus)
            .build(|| {
                review::draw(ui, app, &mut st, actions, gpu);
            });
        self.show_review = open;
        self.review = st;
    }

    /// The Chat panel (`ui/chat.rs`): a floating window View shows.
    fn chat_window(&mut self, ui: &Ui, app: &mut App) {
        if !self.show_chat {
            return;
        }
        let key = self.keys.panels(self.scope).chat.clone();
        let mut st = std::mem::take(&mut self.chat);
        let mut open = true;
        ui.window(&key)
            .opened(&mut open)
            .size([480.0, 420.0], Condition::FirstUseEver)
            .build(|| chat::draw(ui, app, &mut st));
        self.show_chat = open;
        self.chat = st;
    }

    fn status_bar(&mut self, ui: &Ui, app: &App) {
        let vp = ui.main_viewport();
        let (pos, size) = (vp.work_pos(), vp.work_size());
        let flags = WindowFlags::NO_DECORATION
            | WindowFlags::NO_MOVE
            | WindowFlags::NO_DOCKING
            | WindowFlags::NO_SAVED_SETTINGS
            | WindowFlags::NO_FOCUS_ON_APPEARING
            | WindowFlags::NO_NAV_FOCUS
            | WindowFlags::NO_SCROLLBAR;
        let _rounding = ui.push_style_var(StyleVar::WindowRounding(0.0));
        let _border = ui.push_style_var(StyleVar::WindowBorderSize(0.0));
        let _padding = ui.push_style_var(StyleVar::WindowPadding([10.0, 6.0]));
        let _bg = ui.push_style_color(StyleColor::WindowBg, theme::STATUS_BG);
        ui.window("##status-bar")
            .flags(flags)
            .position(
                [pos[0], pos[1] + size[1] - theme::STATUS_BAR],
                Condition::Always,
            )
            .size([size[0], theme::STATUS_BAR], Condition::Always)
            .build(|| {
                let _font = ui.push_font(self.fonts.caption);
                let [x, y] = ui.cursor_screen_pos();
                let width = ui.content_region_avail()[0];
                let fps = format!("{:.0} fps", ui.io().framerate());
                let fps_start = (width - ui.calc_text_size(&fps)[0]).max(0.0);
                let message_end = (fps_start * 0.35).min(560.0);
                let (message, tone) = match app.status() {
                    Some(Status::Error(m)) => (format!("{} {m}", icon::ALERT), theme::ERROR),
                    Some(Status::Info(m)) => (format!("{} {m}", icon::CHECK), theme::TEXT),
                    None => ("Ready".into(), theme::DIM),
                };
                theme::clipped_text(ui, &message, tone, message_end - 8.0);
                // The agent API is one icon before the frame rate, with
                // its socket in the tooltip.
                let api_width = if app.agent_socket().is_some() {
                    ui.calc_text_size(icon::ZAP)[0] + 16.0
                } else {
                    0.0
                };
                let hint_end = fps_start - api_width;
                if let Some(socket) = app.agent_socket() {
                    ui.set_cursor_screen_pos([x + hint_end + 8.0, y]);
                    ui.text_colored(theme::DIM, icon::ZAP);
                    ui.set_item_tooltip(format!("Agent API on {}", socket.display()));
                }
                let hint_start = message_end + 8.0;
                // The workspace's extraction bar takes the hint's slot
                // while it runs; the hint waits.
                let line = ui.text_line_height();
                if app.workspace.progress().is_some() {
                    workspace::status_progress(
                        ui,
                        app,
                        x + hint_start,
                        y,
                        hint_end - hint_start - 8.0,
                        line,
                    );
                } else if let Some(hint) = &self.hint
                    && hint_end - hint_start > 16.0
                {
                    ui.set_cursor_screen_pos([x + hint_start, y]);
                    theme::clipped_text(ui, hint, theme::DIM, hint_end - hint_start - 8.0);
                }
                ui.set_cursor_screen_pos([x + fps_start, y]);
                ui.text_colored(theme::DIM, fps);
                let draw = ui.get_window_draw_list();
                for rule in [message_end, hint_end - 8.0] {
                    let at = x + rule;
                    draw.add_line([at, y], [at, y + ui.text_line_height()], theme::RULE)
                        .build();
                }
            });
    }

    fn modals(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        // Unsaved changes.
        if app.pending().is_some() && app.edits.picker.is_none() && !ui.is_popup_open(UNSAVED) {
            ui.open_popup(UNSAVED);
        }
        if let Some(_m) = ui
            .begin_modal_popup_config(UNSAVED)
            .flags(WindowFlags::ALWAYS_AUTO_RESIZE)
            .begin()
        {
            let what = match app.pending() {
                Some(Action::Quit) => "quitting",
                Some(Action::RestartStudio) => "restarting",
                Some(
                    Action::SelectMap(_)
                    | Action::OpenMapPack(_)
                    | Action::SelectHalo1Map(_)
                    | Action::OpenAsset { .. }
                    | Action::OpenFields { .. },
                ) => {
                    "opening another map"
                }
                Some(Action::OpenPackageEntry(_)) => "opening another package",
                Some(Action::OpenSource(_) | Action::DropFile { .. } | Action::Drop { .. }) => {
                    "opening another source"
                }
                Some(Action::OpenHopper(_)) => "opening another playlist file",
                Some(Action::NewHopper | Action::NewDefaultHopper) => {
                    "starting a new playlist file"
                }
                Some(Action::EditEntryVariant(..)) => "opening the entry's variant",
                _ => "opening another variant",
            };
            let tool = app.pending_surface().unwrap_or(Surface::Scene);
            let who = match tool {
                Surface::Scene => app.loaded_map().unwrap_or("The map").to_owned(),
                Surface::Variants => "The open game variant".to_owned(),
                Surface::Playlists => "The playlist file".to_owned(),
                Surface::UiScreens => "The UI screen".to_owned(),
                Surface::Hud => "The HUD map".to_owned(),
                Surface::Tags => "The map's tags".to_owned(),
                Surface::Scripts => "The map's scripts".to_owned(),
                Surface::Textures => "The map's bitmaps".to_owned(),
                Surface::Package => "The package".to_owned(),
            };
            ui.text(format!("{} {who} has unsaved edits.", icon::ALERT));
            ui.text_disabled(format!("Save them before {what}?"));
            ui.spacing();
            let mut answer = None;
            // Cancel and Discard, then the save: the primary on the right.
            if ui.button("Cancel") || ui.is_key_pressed(Key::Escape) {
                answer = Some(Answer::Cancel);
            }
            ui.same_line();
            if ui.button("Discard") {
                answer = Some(Answer::Discard);
            }
            match tool {
                Surface::Scene => {
                    ui.same_line();
                    if matches!(app.save_target(), SaveTarget::File(_) | SaveTarget::Package(_) | SaveTarget::EditTarget(Some(_))) {
                        if ui.button(format!("{} Save", icon::SAVE)) {
                            answer = Some(Answer::Save);
                        }
                    } else if ui.button(format!("{} Export map...", icon::SAVE))
                        && let Some(p) = self.save_path_dialog(app)
                    {
                        answer = Some(Answer::SaveAs(p));
                    }
                }
                Surface::Variants => {
                    ui.same_line();
                    let can = app.variants.as_ref().is_some_and(|e| !e.is_read_only());
                    let d = ui.begin_disabled_with_cond(!can);
                    if ui.button(format!("{} Save", icon::SAVE)) {
                        answer = Some(Answer::Save);
                    }
                    d.end();
                }
                Surface::Playlists => {
                    ui.same_line();
                    if ui.button(format!("{} Save", icon::SAVE)) {
                        answer = Some(Answer::Save);
                    }
                }
                Surface::Hud => {
                    ui.same_line();
                    if ui.button(format!("{} Save as...", icon::SAVE))
                        && let Some(p) = hud::save_dialog(self.dialogs, app)
                    {
                        answer = Some(Answer::SaveAs(p));
                    }
                }
                Surface::UiScreens | Surface::Tags | Surface::Scripts | Surface::Textures | Surface::Package => {}
            }
            if let Some(a) = answer {
                app.resolve(a);
                if app.pending().is_none() || app.edits.picker.is_some() {
                    ui.close_current_popup();
                }
            }
        }

        // The first edit's target: a local package, or a new one.
        if app.edits.picker.is_some() && !ui.is_popup_open(EDIT_TARGET) {
            ui.open_popup(EDIT_TARGET);
        }
        if let Some(_m) = ui
            .begin_modal_popup_config(EDIT_TARGET)
            .flags(WindowFlags::ALWAYS_AUTO_RESIZE)
            .begin()
        {
            match app.edits.picker.take() {
                None => ui.close_current_popup(),
                Some(mut picker) => {
                    ui.text("Which package gets your edits?");
                    ui.spacing();
                    let mut answer = None;
                    for (id, name) in app.local_packages() {
                        if ui.button(format!("{id}##edit-target-{id}")) {
                            answer = Some(EditChoice::Existing(id.clone()));
                        }
                        ui.same_line();
                        ui.text_disabled(name);
                    }
                    ui.spacing();
                    ui.set_next_item_width(240.0);
                    ui.input_text("##new-package-name", &mut picker.new_name)
                        .hint("New package name")
                        .build();
                    ui.same_line();
                    let d = ui.begin_disabled_with_cond(picker.new_name.trim().is_empty());
                    if ui.button(format!("{} New package...", icon::PACKAGE)) {
                        answer = Some(EditChoice::New(picker.new_name.clone()));
                    }
                    d.end();
                    ui.spacing();
                    if ui.button("Cancel") || ui.is_key_pressed(Key::Escape) {
                        answer = Some(EditChoice::Cancel);
                    }
                    match answer {
                        Some(choice) => {
                            ui.close_current_popup();
                            actions.push(Action::ChooseEditTarget(choice));
                        }
                        None => app.edits.picker = Some(picker),
                    }
                }
            }
        }

        self.new_map_modal(ui, app, actions);

        // Open package.
        if std::mem::take(&mut self.show_open_package) {
            ui.open_popup(OPEN_PACKAGE);
        }
        if let Some(_m) = ui
            .begin_modal_popup_config(OPEN_PACKAGE)
            .flags(WindowFlags::ALWAYS_AUTO_RESIZE)
            .begin()
        {
            let list = app.session.packages();
            if list.is_empty() {
                states::empty(
                    ui,
                    &format!(
                        "No packages for {} in {}",
                        app.session.map_name().unwrap_or("this map"),
                        app.session.maps_dir().display()
                    ),
                );
            }
            for p in &list {
                if ui.button(format!("Open##{}", p.dir_name())) {
                    actions.push(Action::OpenPackage(p.dir_name().to_owned()));
                    ui.close_current_popup();
                }
                ui.same_line();
                ui.text(&p.manifest.package.name);
                ui.same_line();
                ui.text_disabled(p.dir_name());
            }
            ui.spacing();
            if ui.button("Close") || ui.is_key_pressed(Key::Escape) {
                ui.close_current_popup();
            }
        }
    }
    /// File > New map: a name, a kind, and Build. The build runs in the
    /// background (`App::start_new_map`); the dialog shows its progress
    /// and closes on the new map opening, or shows why it failed.
    fn new_map_modal(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        use starter_map::Kind;
        if self.new_map.is_some() && !ui.is_popup_open(NEW_MAP) {
            ui.open_popup(NEW_MAP);
        }
        let Some(_m) = ui
            .begin_modal_popup_config(NEW_MAP)
            .flags(WindowFlags::ALWAYS_AUTO_RESIZE)
            .begin()
        else {
            return;
        };
        let Some((mut title, mut kind)) = self.new_map.take() else {
            ui.close_current_popup();
            return;
        };
        let running = app.new_map_running().map(|r| r.started.elapsed().as_secs());
        ui.text("A small lit courtyard of block-out pieces, ready to play.");
        ui.spacing();
        ui.set_next_item_width(240.0);
        ui.input_text("##new-map-name", &mut title)
            .hint("Map name")
            .build();
        for k in Kind::ALL {
            let label = match k {
                Kind::Multiplayer => "Multiplayer: 16 spawns, every mode, a weapon and a vehicle",
                Kind::Campaign => "Campaign: a start, one squad and its firing positions",
            };
            if ui.radio_button_bool(label, kind == k) {
                kind = k;
            }
        }
        let name = starter_map::template::map_name(&title);
        let refusal = app.new_map_refusal(kind);
        ui.spacing();
        match (&name, &refusal) {
            (_, Some(why)) => ui.text_disabled(why),
            (Err(e), None) if !title.trim().is_empty() => ui.text_disabled(e.to_string()),
            (Ok(n), None) => ui.text_disabled(format!("maps/{n}/")),
            _ => {}
        }
        if let Some(secs) = running {
            states::loading_step(ui, &format!("Building the map, {secs} s so far"));
        } else if let Some(e) = app.new_map_error() {
            states::failed(ui, "The map was not built", e);
        }
        ui.spacing();
        // Cancel, then Build: the primary on the right. The build cannot
        // stop once it runs, so Cancel is off until it ends.
        let d = ui.begin_disabled_with_cond(running.is_some());
        let cancel = (ui.button("Cancel") || ui.is_key_pressed(Key::Escape)) && running.is_none();
        d.end();
        ui.same_line();
        let d = ui.begin_disabled_with_cond(running.is_some() || name.is_err() || refusal.is_some());
        let build = ui.button(format!("{} Build", icon::PLUS));
        d.end();
        if build {
            actions.push(Action::NewMap {
                title: title.clone(),
                kind,
            });
        }
        // Built: the build asked for has finished without an error (the
        // new map is open behind the dialog).
        let built = self.new_map_built && running.is_none() && app.new_map_error().is_none();
        if cancel || built {
            self.new_map_built = false;
            ui.close_current_popup();
        } else {
            self.new_map_built |= build;
            self.new_map = Some((title, kind));
        }
    }
}

/// Dispatch the window's frame queue in order, including the placement inspector switch.
pub(crate) fn dispatch_actions(app: &mut App, actions: Vec<Action>) {
    for a in actions {
        if app.surface() == Surface::Tags
            && matches!(
                a,
                Action::Select(_)
                    | Action::SelectMany(_)
                    | Action::ToggleSelect(_)
                    | Action::SelectVolume(_)
                    | Action::SelectSurface(_)
                    | Action::SelectNav(_)
            )
        {
            app.dispatch(Action::Show(Surface::Scene));
        }
        app.dispatch(a);
    }
}

fn menu_action(
    ui: &Ui,
    app: &App,
    command: MenuCommand,
    icon: Option<&str>,
    selected: bool,
    actions: &mut Vec<Action>,
) {
    let item = command.item(app);
    let label = match icon {
        Some(icon) => format!("{icon} {}", item.label),
        None => item.label.to_owned(),
    };
    if ui.menu_item_enabled_selected_with_shortcut(
        label,
        item.shortcut,
        selected,
        item.action.is_some(),
    ) {
        actions.extend(item.action);
    }
}

fn map_is_visible(app: &App) -> bool {
    app.session.is_open() || app.session.reference().is_some()
}

fn open_source_dialog(actions: &mut Vec<Action>) {
    if let Some(path) = rfd::FileDialog::new()
        .set_title("Open a disc image or map")
        .add_filter("Disc image or map", &["iso", "xiso", "map"])
        .pick_file()
    {
        actions.push(Action::OpenSource(path));
    }
}

/// The outliner's context menu for an entry (`index`) or a block header.
/// Returns what to place with the mouse when that was picked.
fn entry_menu(
    ui: &Ui,
    session: &scenario_edit::Session,
    kind: BlockKind,
    index: Option<usize>,
    actions: &mut Vec<Action>,
) -> Option<(BlockKind, Option<usize>)> {
    let add = session.add_refusal(kind);
    let remove = session.remove_refusal(kind);
    let item = |label: String, refusal: Option<&'static str>| -> bool {
        let clicked = ui.menu_item_enabled_selected_no_shortcut(label, false, refusal.is_none());
        if let Some(why) = refusal {
            ui.set_item_tooltip(why);
        }
        clicked
    };
    if let Some(i) = index {
        if item(format!("{} Duplicate", icon::COPY), add) {
            actions.push(Action::DuplicateEntry(kind, i));
        }
        if item(format!("{} Delete", icon::TRASH), remove) {
            actions.push(Action::DeleteEntry(kind, i));
        }
        ui.separator();
    }
    if item(format!("{} Add new at the camera focus", icon::PLUS), add) {
        actions.push(Action::Add(kind));
    }
    let what = if index.is_some() { "a copy" } else { "new" };
    item(format!("{} Place {what} with the mouse", icon::PLUS), add).then_some((kind, index))
}

/// The Volumes group's menu: add a trigger volume, or make a kill volume,
/// at the camera focus.
fn volume_menu(ui: &Ui, session: &scenario_edit::Session, actions: &mut Vec<Action>) {
    use scenario_edit::volumes::VolumeKind;
    let trigger = session.volume_add_refusal(VolumeKind::Trigger);
    let kill = trigger
        .clone()
        .or_else(|| session.volume_add_refusal(VolumeKind::Kill));
    for (label, refusal, kill) in [
        (
            format!("{} Add trigger volume at the camera focus", icon::PLUS),
            trigger,
            false,
        ),
        (
            format!("{} Make kill volume at the camera focus", icon::PLUS),
            kill,
            true,
        ),
    ] {
        if ui.menu_item_enabled_selected_no_shortcut(label, false, refusal.is_none()) {
            actions.push(Action::AddVolume { frame: None, kill });
        }
        if let Some(why) = refusal {
            ui.set_item_tooltip(why);
        }
    }
}

/// The Scene tab's Volumes group: every trigger volume, with what names
/// it. A newly selected volume (a viewport
/// click, say) opens the group and scrolls its row into view;
/// `shown_volume` keeps which one last did.
fn volume_outliner(
    ui: &Ui,
    session: &scenario_edit::Session,
    filter: &str,
    shown_volume: &mut Option<usize>,
    actions: &mut Vec<Action>,
) {
    let selected = session.selected_volume();
    let reveal = selected.is_some() && selected != *shown_volume;
    *shown_volume = selected;
    let Some(volumes) = session.volumes() else {
        return;
    };
    let total = volumes.triggers.len();
    let shown: Vec<usize> = (0..total)
        .filter(|&i| outliner::matches(filter, "Volumes", &volumes.caption(i), i))
        .collect();
    if !filter.is_empty() && shown.is_empty() {
        return;
    }
    let count = if filter.is_empty() {
        total.to_string()
    } else {
        format!("{} of {total}", shown.len())
    };
    let mut node = ui
        .tree_node_config("block-volumes")
        .label(format!("{}  Volumes  ({count})", icon::BOX))
        .span_avail_width(true);
    if !filter.is_empty() || reveal {
        node = node.opened(true, Condition::Always);
    }
    let node = node.push();
    if let Some(_p) = ui.begin_popup_context_item() {
        volume_menu(ui, session, actions);
    }
    let Some(_node) = node else {
        return;
    };
    for i in shown {
        let clicked = ui
            .selectable_config(format!("{}###volume-{i}", volumes.caption(i)))
            .selected(selected == Some(i))
            .allow_double_click(true)
            .build();
        if reveal && selected == Some(i) {
            ui.set_scroll_here_y(0.5);
        }
        if clicked {
            actions.push(Action::SelectVolume(Some(i)));
            if ui.is_mouse_double_clicked(dear_imgui_rs::MouseButton::Left) {
                actions.push(Action::FocusSelected);
            }
        }
    }
}

/// The Scene tab's AI and objectives group
/// (docs/formats/rules/game-types-without-carriers.md, "In Studio"): each ground
/// label with how many are placed, a **Place new with the mouse** row for
/// it, and the placed ones as rows that select their flag. **Build AI
/// ground** and where the ground stands are at its head. Answers the label
/// the next click is to place.
fn ground_outliner(
    ui: &Ui,
    session: &scenario_edit::Session,
    filter: &str,
    state: crate::app::ground::GroundState,
    actions: &mut Vec<Action>,
) -> Option<scenario_edit::LabelKind> {
    use scenario_edit::{BlockKind, LabelKind};
    let scenario = session.scenario()?;
    let labels = scenario.flag_labels();
    let shown: Vec<LabelKind> = LabelKind::ALL
        .into_iter()
        .filter(|k| outliner::matches(filter, "AI and objectives", k.title(), 0))
        .collect();
    if !filter.is_empty() && shown.is_empty() {
        return None;
    }
    let mut node = ui
        .tree_node_config("block-ground")
        .label(format!("{}  AI and objectives  ({})", icon::FLAG, labels.len()))
        .span_avail_width(true);
    if !filter.is_empty() {
        node = node.opened(true, Condition::Always);
    }
    let _node = node.push()?;
    let mut place = None;
    let building = state == crate::app::ground::GroundState::Building;
    let d = ui.begin_disabled_with_cond(building);
    if ui.button(format!("{} Build AI ground##build-ground", icon::FLAG)) {
        actions.push(Action::BuildGround);
    }
    d.end();
    ui.same_line();
    ui.text_disabled(match state {
        crate::app::ground::GroundState::NoMap => "No map",
        crate::app::ground::GroundState::Never => "Not built",
        crate::app::ground::GroundState::Building => "Building...",
        crate::app::ground::GroundState::Current => "Built",
        crate::app::ground::GroundState::Stale(_) => "Stale: build again",
        crate::app::ground::GroundState::Failed => "The build failed: see the log",
    });
    let flags = BlockKind::NetgameFlags;
    for kind in shown {
        let mine: Vec<usize> = labels
            .iter()
            .filter(|(_, l)| l.kind == kind)
            .map(|(i, _)| *i)
            .collect();
        let Some(_row) = ui
            .tree_node_config(format!("ground-{}", kind.text()))
            .label(format!("{}  ({})", kind.title(), mine.len()))
            .span_avail_width(true)
            .push()
        else {
            continue;
        };
        if ui
            .selectable_config(format!("Place new with the mouse##place-{}", kind.text()))
            .build()
        {
            place = Some(kind);
        }
        for i in mine {
            let name = match scenario.flag_label(i) {
                Some(l) if l.kind.has_phase() => format!("{} {i}, phase {}", kind.text(), l.phase),
                _ => format!("{} {i}", kind.text()),
            };
            if ui
                .selectable_config(format!("{name}###label-{i}"))
                .selected(session.is_selected((flags, i)))
                .allow_double_click(true)
                .build()
            {
                actions.push(Action::Select(Some((flags, i))));
                if ui.is_mouse_double_clicked(dear_imgui_rs::MouseButton::Left) {
                    actions.push(Action::FocusSelected);
                }
            }
        }
    }
    place
}

/// The outliner of a Halo 1 map shown read-only: its placements by kind.
fn halo1_outliner(
    ui: &Ui,
    app: &App,
    view: &editor_core::halo1::H1View,
    actions: &mut Vec<Action>,
) {
    use crate::app::block_of;
    ui.text_colored(theme::WARN, format!("{} Halo 1: read only", icon::EYE));
    ui.separator();
    let sel = app.session.selected();
    theme::panel_body(ui, "##h1-outliner-body", || {
        for kind in editor_core::halo1::H1Kind::ALL {
            let block = block_of(kind);
            let n = view.of(kind).count();
            let header = format!("{}  {}  ({n})", theme::block_icon(block), kind.label());
            let Some(_node) = ui
                .tree_node_config(format!("h1-{kind:?}"))
                .label(header)
                .span_avail_width(true)
                .push()
            else {
                continue;
            };
            for p in view.of(kind) {
                let on = sel == Some((block, p.index));
                if ui
                    .selectable_config(format!("{}##h1-{kind:?}-{}", p.label, p.index))
                    .selected(on)
                    .allow_double_click(true)
                    .build()
                {
                    actions.push(Action::Select(Some((block, p.index))));
                    if ui.is_mouse_double_clicked(dear_imgui_rs::MouseButton::Left) {
                        actions.push(Action::FocusSelected);
                    }
                }
            }
        }
    });
}

/// Above a converted map's inspector: where it came from, and whether its
/// Halo 1 source is at hand for the overlay.
fn compare_banner(ui: &Ui, c: &crate::app::Compare) {
    let sandbox = c
        .origin
        .sandbox
        .map(|s| format!(", {} sandbox", s.short()))
        .unwrap_or_default();
    ui.text_colored(
        theme::ACCENT,
        format!(
            "{} Converted from Halo 1's {}{sandbox}",
            icon::LAYERS,
            c.origin.map
        ),
    );
    match &c.view {
        Ok(_) => ui.text_disabled("Halo 1 overlay: View > Halo 1 overlay"),
        Err(why) => states::stale_line(ui, &format!("No Halo 1 overlay: {why}")),
    }
    ui.separator();
}

impl Studio {
    fn halo1_inspector(
        &self,
        ui: &Ui,
        app: &App,
        view: &editor_core::halo1::H1View,
        actions: &mut Vec<Action>,
    ) {
        ui.text_colored(
            theme::WARN,
            format!("{} Halo 1 map {}: read only", icon::EYE, view.name),
        );
        ui.text_wrapped(
            "Halo 1 maps are shown as they are on the disc. Edit a converted copy \
             instead.",
        );
        convert_controls(ui, app, view, actions);
        for n in &view.notes {
            states::failed(ui, "Part of this Halo 1 map did not read", n);
        }
        ui.separator();
        let Some((block, index)) = app.session.selected() else {
            states::empty(ui, "Select a placement in the Scene tab or the viewport to see its fields");
            return;
        };
        let Some(p) = crate::app::kind_of(block).and_then(|k| view.get(k, index)) else {
            return;
        };
        let f = ui.push_font(self.fonts.bold);
        ui.text(format!("{}  {}", theme::block_icon(block), p.label));
        f.pop();
        ui.text_disabled(format!("{} #{}", p.kind.label(), p.index));
        ui.separator();
        for (name, value) in &p.fields {
            ui.text_disabled(*name);
            ui.same_line_with_pos(130.0);
            ui.text(value);
        }
    }
}

/// "Convert to Halo 2" for the Halo 1 map on show: the sandbox, the
/// button (a whole new map, built from scratch), and the running
/// conversion or why the last one wrote nothing.
fn convert_controls(
    ui: &Ui,
    app: &App,
    view: &editor_core::halo1::H1View,
    actions: &mut Vec<Action>,
) {
    use crate::app::ConvertSandbox;
    ui.separator_with_text("Convert to Halo 2");
    ui.text_disabled("Sandbox");
    for (s, label) in [
        (
            ConvertSandbox::Halo2,
            "Halo 2 (nearest weapons and vehicles)",
        ),
        (
            ConvertSandbox::Halo1,
            "Halo 1 (its own weapons and vehicles)",
        ),
    ] {
        if ui.radio_button_bool(label, app.convert_sandbox == s) && app.convert_sandbox != s {
            actions.push(Action::SetConvertSandbox(s));
        }
    }
    let name = view.name.to_ascii_lowercase();
    ui.text_disabled(format!("Builds a new map, h1_{name}"));
    let running = app.converting();
    let refusal = app.convert_refusal();
    let d = ui.begin_disabled_with_cond(running.is_some() || refusal.is_some());
    if ui.button(format!("{} Convert to Halo 2", icon::PACKAGE)) {
        actions.push(Action::ConvertHalo1(app.convert_sandbox));
    }
    d.end();
    match refusal {
        Some(why) => {
            ui.set_item_tooltip(why);
            ui.text_wrapped(why);
        }
        None => ui.set_item_tooltip(format!("Build h1_{name} as a new map and open it")),
    }
    if let Some(r) = running {
        states::loading_step(
            ui,
            &format!(
                "Building h1_{} with the {} sandbox, {:.0} s so far",
                r.h1_map,
                r.sandbox.name(),
                r.started.elapsed().as_secs_f32()
            ),
        );
    } else if let Some(e) = app.convert_error() {
        states::failed(ui, "The map was not converted", e);
    }
}
