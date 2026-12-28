//! The Dear ImGui shell (docs/apps/studio/frame.md): the rows over every
//! page and the foot under it (`shell`), the page between them (`frame`,
//! or a screen of `screens`), then the modals. Document edits go back to
//! [`App`] as [`Action`]s.

mod about;
mod appears_in;
mod bsp_summary;
pub(crate) mod kit;
/// What can be made, the first steps and what is new, for Home and the
/// guide.
mod guide;
pub(crate) mod sandbox;
mod screens;
pub(crate) mod picture_actions;
/// An invented history, for the tests that draw it.
#[cfg(test)]
pub(crate) use screens::history::sample as past_sample;
#[cfg(feature = "native")]
pub(crate) use screens::world_tools;
// What the first screen does not use yet, the next ones do.
#[allow(dead_code)]
pub(crate) mod shell;
mod chain_row;
mod open_parts;
pub(crate) mod console;
pub mod interact;
pub mod forge_variant;
pub(crate) mod forge_palette;
mod forge_thumbnails;
mod game_view;
pub mod game_window;
pub mod splash;
pub(crate) mod frame;
pub(crate) mod content_rows;
mod level_assets;
mod level_editors;
mod inspect;
mod mesh_ask;
mod playlist_table;
mod string_ids;
mod tool_pages;

mod light_dialog;
mod rebuild;
mod restart_views;
mod restart_scroll;
mod pose;
pub mod library;
pub mod tag_tree;
mod source_view;
mod campaign_evolved_scan;
#[cfg(feature = "native")]
pub(crate) use screens::camera_track;
mod new_tag;
mod new_asset_dialog;
mod new_map_dialog;
mod xbox_dialog;
mod export_host;
pub mod file_dialog;
mod dialog_sync;
pub(crate) mod reference;
mod toolbar;
mod viewport_menus;
mod blockout;
pub(crate) mod tool_options;
mod place_tools;
pub(crate) mod issue_marks;
mod props;
mod areas;
mod layers;
pub mod map_list;
mod modeling;
mod uv;
pub(crate) mod outliner;
mod tag_explorer;
mod palette;
mod menu_commands;
pub(crate) mod native_menu;
mod package_bar;
mod package_dialogs;
mod bring;
mod pending_edits;
mod play;
pub(crate) use play::changes::states as play_states;
mod play_as;
#[cfg(feature = "native")]
mod play_on;
mod play_setup;

mod cinematic_drafts;
/// The menu over a camera point or a mark of a cinematic in the picture.
pub(crate) use screens::cinematic::world_menu as cinematic_menu;

pub(crate) mod toast;
/// The browser build has no assistant to ask through him, and no Guilty Spark.
#[cfg(feature = "native")]
pub(crate) mod spark;

/// Shows `note` to somebody who is back at the window (`app::notices`).
pub fn tell_back(note: &str) {
    toast::stay(note);
}
pub mod problems;
pub mod review;
mod change_set;
mod concepts;
mod look;
mod preview_switch;
pub(crate) mod sound;
mod music;
pub(crate) mod sky;
/// The shared loading, empty, error and stale widgets.
pub(crate) mod states;
pub mod tags;
mod small_picture;
mod destination;
mod vr_grip;
/// Home's content sections: the disc folder's sources and their maps.
/// What the Games page keeps.
#[cfg(all(target_os = "macos", feature = "rules-web"))]
pub mod rules_slot;

use crate::ui::kit::words;
use std::path::PathBuf;

use dear_imgui_rs::{
    Key, MouseButton, Ui, WindowHoveredFlags,
};

use crate::app::panel_state::{Fix, Panel};
use crate::app::playlist_live::PlaylistLiveAction;
use crate::app::shell::{Dest, Scope};
use crate::app::shortcuts::{self, Context};
use crate::app::world_tool::WorldTool;
use crate::ui::kit::tips::Bound;
use crate::viewport::menus::Ask;
use crate::viewport::modal::{Axis as ModalAxis, Kind as ModalKind};
use crate::app::{Action, Answer, App, Doc, NavAction, SaveTarget, Surface};
use crate::theme::{self, Fonts, icon};
use crate::viewport::{Gpu, ViewportView};
use screens::world::arrange;

const UNSAVED: &str = "Unsaved changes###unsaved";
const OPEN_DIALOG: &str = kit::dialog::OPEN;

fn open_panel(app: &mut App, id: &str) {
    if let Some(panel) = crate::app::commands::panels::PANELS.iter().find(|p| p.id == id) {
        panel.open(app);
    }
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
/// The footer handles background reads without a preceding notice.
fn slow_step(action: &Action, background: bool) -> Option<String> {
    match action {
        Action::OpenSource(_) | Action::SelectMap(_) | Action::SelectHalo1Map(_) | Action::SelectEvolvedMap { .. } | Action::OpenMapPack(_) if background => None,
        Action::OpenSource(path) => {
            let name = path
                .file_name()
                .map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
            Some(format!("Opening {name}"))
        }
        Action::SelectMap(name) | Action::SelectHalo1Map(name) | Action::OpenMapPack(name) => {
            Some(format!("Opening {name}"))
        }
        Action::SelectEvolvedMap { map, .. } => Some(format!("Opening {map}")),
        Action::RefreshProblems(_) => Some("Checking every source".to_owned()),
        Action::PlaylistLive(PlaylistLiveAction::Open | PlaylistLiveAction::Compare) => {
            Some("Reading the playlists on Live".to_owned())
        }
        Action::PlaylistLive(PlaylistLiveAction::Publish | PlaylistLiveAction::PutBack) => {
            Some("Sending the playlists to Live".to_owned())
        }
        _ => None,
    }
}

/// The studio UI.
pub struct Studio {
    console: console::ConsoleUi,
    #[cfg(feature = "native")]
    spark: spark::SparkUi,
    /// The scope this frame draws: [`App::scope`] when the frame began.
    scope: Scope,
    /// The scope the frame before drew.
    previous_scope: Option<Scope>,
    popup_was_open: bool,
    restart_scroll: restart_scroll::Scrolls,
    light_view: light_dialog::View,
    /// What the narrow strip's More list asked to open (drawn next frame).
    more_asked: toolbar::Asked,
    /// The Library's list of pieces (`screens::world::pieces`).
    pieces: screens::world::pieces::Pieces,
    /// The menus are the system menu bar's, not the window's (macOS).
    native_menu: bool,
    /// What each item of the system menu runs, by tag (`native_menu`).
    native_entries: Vec<native_menu::Entry>,
    /// The rows of Play on and Bots that menu has.
    native_live: native_menu::choice::Live,
    /// The system menu's picks for the frame under way.
    native_picks: Vec<native_menu::Pick>,
    /// When the system's menu bar last heard every command's state.
    native_synced: f64,
    fonts: Fonts,
    pub viewport: ViewportView,
    /// The pointer is over the World's picture, whether or not there is one
    /// to draw.
    over_level: bool,
    palette: palette::PaletteUi,
    /// The menu a serve capture asked to see open, by its title.
    pub(crate) want_menu: Option<&'static str>,
    capture_move: Option<screens::changes::moving::Move>,
    /// A drawer tab asked for from outside the frame (a state's fix).
    show_drawer: Option<crate::app::frame::Drawer>,
    /// A new pick opens Inspect once. Closing it leaves the pick intact.
    inspected: Option<String>,
    hint: Option<String>,
    /// A camera or layer shortcut for the reference toolbar.
    reference_menu: Option<&'static str>,
    /// The reference level's open groups and the placement last revealed.
    outline: [outliner::tree::TreeState; 2],
    reference_seen: Option<(scenario_edit::BlockKind, usize)>,
    /// Native file dialogs. Off in headless renders and tests.
    pub dialogs: bool,
    /// Hold a slow command back a frame behind a notice ([`Held`]). Off
    /// in headless renders and tests, where a command runs in its frame.
    pub defer_slow: bool,
    held: Option<Held>,
    /// Log Dear ImGui's recoverable errors to the Console, each once a
    /// session ([`crate::imgui_errors`]). Off in headless renders, whose
    /// frames fail on one instead.
    pub log_imgui_errors: bool,
    imgui_errors_seen: std::collections::HashSet<crate::imgui_errors::ImguiError>,
    /// The state widgets the last frame drew, by window (`ui::states`).
    pub states: Vec<states::Shown>,
    reference: reference::CardUi,
    article: reference::ArticleUi,
    modeling: modeling::ModelingPanel,
    /// Play and pair (the Game panel; `crate::play`).
    pub play: play::PlayUi,
    /// The VR grip tool's stage picture (`vr_grip::GripView`).
    grip_view: vr_grip::GripView,
    /// The Tags tab's UI state, including its field panel.
    pub tags: tags::TagsUi,
    /// The Library's query and rows (the drawer's and the Repository's).
    pub library: library::LibraryUi,
    /// The Outline lists kinds with no placement too.
    pub(crate) outline_empty: bool,
    /// The Problems panel's state.
    pub problems: problems::ProblemsUi,
    /// The map grid's pictures.
    pub map_list: map_list::MapListUi,
    level_export: xbox_dialog::ExportUi,
    /// Rebuild game's Compare (`ui::rebuild`).
    rebuild: rebuild::RebuildUi,
    /// The Open level picker's search and group.
    level_picker: chain_row::LevelPicker,
    /// The face on the Lips screen.
    lips_face: screens::lips::Portrait,
    music: music::MusicUi,
    /// The Rig screen's picture of its character, and its dialogs.
    pose: pose::PoseUi,
    /// The Forge map variant document (`Doc::Forge`).
    forge_variant: forge_variant::ForgeVariantUi,
    forge_palette: forge_palette::Palette,
    /// The names of the level, and what uses each (`ui::string_ids`).
    string_ids: string_ids::StringIds,
    /// The frame round the screens, and the screens (`ui::screens`).
    shell: shell::Shell,
    /// The rows over and under them (`shell::chrome`, `shell::foot`).
    chrome: shell::chrome::Chrome,
    /// What moved in the last frame, so the next is drawn at full rate
    /// (`crate::perf::Redraw`).
    busy: Option<&'static str>,
    /// What still needs to load or draw after the last frame of the shell.
    pub(crate) settling: Option<&'static str>,
}

impl Studio {
    pub(crate) fn hud_paired(&self) -> bool {
        self.play.play.is_paired()
    }

    pub(crate) fn hud_sender(&self) -> Result<impl Fn(Option<serde_json::Value>) + '_, String> {
        if let Some(why) = self.play.play.hud_hold_off() {
            return Err(why);
        }
        Ok(move |inputs| self.play.play.hold_hud(inputs))
    }

    /// Share the running test's picture. The scripts pane never takes
    /// control of the game or changes the size of its viewport.
    fn script_picture(&mut self, app: &mut App, gpu: &mut Gpu<'_>) -> Option<(dear_imgui_rs::TextureId, [u32; 2])> {
        let now = std::time::Instant::now();
        let picture = app.pairing.picture.as_mut()?;
        picture.show(now);
        picture.poll(now);
        if !matches!(picture.state(now), crate::play::picture::State::Open) {
            return None;
        }
        let frame = picture.frame()?;
        let size = [frame.width, frame.height];
        Some((self.play.game_view.upload(picture, gpu)?, size))
    }

    /// Whether Game is the content of Here's World.
    #[cfg(test)]
    pub(crate) fn level_shows_game(&self) -> bool {
        self.play.level_game_visible()
    }

    /// Whether the page in front is a screen, drawn from the kit
    /// (`ui::screens`).
    #[cfg(test)]
    pub(crate) fn has_screen(&self, app: &App) -> bool {
        self.shell.has(app, app.front_page())
    }

    /// The Pose stage's last picture by the game's renderer, read back.
    #[cfg(test)]
    pub(crate) fn pose_game_picture(&self, ctx: &gfx::GfxContext) -> Result<(Vec<u8>, u32, u32), String> {
        self.pose.game_picture(ctx)
    }

    /// The Pose stage's Sky line: its sky loading or why it did not.
    #[cfg(test)]
    pub(crate) fn pose_sky_line(&self) -> Option<&str> {
        self.pose.sky_line()
    }

    /// The Pose page's Level card line, when there is one.
    #[cfg(test)]
    pub(crate) fn pose_level_line(&self) -> Option<&str> {
        self.pose.level_line()
    }

    /// The fonts the shell pushes.
    pub(crate) fn fonts(&self) -> Fonts {
        self.fonts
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
            && let Some(at) = actions.iter().position(|a| slow_step(a, app.loads.background).is_some())
        {
            let held = actions.split_off(at);
            let step = slow_step(&held[0], app.loads.background).unwrap_or_default();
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

    /// Run a state's button (`app::panel_state::Fix`).
    fn run_fix(&mut self, ui: &Ui, app: &App, fix: Fix, actions: &mut Vec<Action>) {
        use crate::play::need::{self, Need};
        use crate::play::pair::Request;
        match fix {
            Fix::OpenSource | Fix::OpenFolder => self.level_picker.ask(4),
            Fix::ShowLevels => actions.push(Action::ShowHome),
            Fix::CheckProblems => actions.push(Action::RefreshProblems(None)),
            Fix::NewPlaylist => actions.push(Action::NewHopper),
            // Read where it rests, and played only when somebody plays it.
            Fix::StartGame => match need::can_wait(app, Need::Values) {
                true => self.play.play.request(Request::Need(Need::Values)),
                false => self.play.play.request(Request::StartOwn),
            },
            Fix::PairGame => self.play.open_link_menu = true,
            Fix::ShowLog => {
                let _ = ui;
                self.console.open_log();
                self.show_drawer = Some(crate::app::frame::Drawer::Console);
            }
        }
    }

    pub fn new(fonts: Fonts) -> Self {
        Self {
            console: Default::default(),
            #[cfg(feature = "native")]
            spark: Default::default(),
            scope: Scope::Project,
            previous_scope: None,
            popup_was_open: false,
            restart_scroll: Default::default(),
            light_view: Default::default(),
            more_asked: toolbar::Asked::default(),
            pieces: Default::default(),
            native_menu: false,
            native_entries: Vec::new(),
            native_live: Default::default(),
            native_picks: Vec::new(),
            native_synced: f64::NEG_INFINITY,
            fonts,
            viewport: ViewportView::new(),
            over_level: false,
            palette: Default::default(),
            want_menu: None,
            capture_move: None,
            show_drawer: None,
            inspected: None,
            hint: None,
            reference_menu: None,
            reference_seen: None,
            outline: Default::default(),
            string_ids: Default::default(),
            dialogs: true,
            defer_slow: true,
            held: None,
            log_imgui_errors: true,
            imgui_errors_seen: std::collections::HashSet::new(),
            states: Vec::new(),
            reference: reference::CardUi::default(),
            article: reference::ArticleUi::default(),
            modeling: modeling::ModelingPanel::default(),
            play: play::PlayUi::default(),
            grip_view: Default::default(),
            tags: tags::TagsUi::default(),
            library: library::LibraryUi::default(),
            outline_empty: false,
            problems: problems::ProblemsUi::default(),
            map_list: map_list::MapListUi::default(),
            level_export: Default::default(),
            rebuild: Default::default(),
            level_picker: Default::default(),
            lips_face: screens::lips::Portrait::default(),
            music: music::MusicUi::default(),
            pose: pose::PoseUi::default(),
            forge_variant: Default::default(),
            forge_palette: Default::default(),
            shell: shell::Shell::new(),
            chrome: Default::default(),
            busy: None,
            settling: None,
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
        if own_game || self.play.play.is_paired() {
            // With the game's picture on show, a frame is drawn for each new
            // game frame (`Picture::pump` wakes the loop) and the window idles
            // only while none comes in. Until its first frame, full rate.
            let now = std::time::Instant::now();
            // Background tools still service the link on ordinary idle
            // turns. Hiding World must not request continuous redraws.
            if app.pairing.picture.as_ref().is_some_and(|p| {
                p.is_shown(now) && p.frame().is_none()
                    && matches!(p.state(now), crate::play::picture::State::Connecting | crate::play::picture::State::Open)
            }) {
                return Some("game");
            }
        }
        // The renderer's first picture of the level, until it comes: the
        // World polls for it each frame it draws.
        if app.pairing.level_view.coming(app.session.world_rev())
            && app.pairing.level_view.picture().is_none_or(|p| p.is_shown(std::time::Instant::now()))
        {
            return Some("level");
        }
        if app.audition.is_reading() {
            return Some("sound-read");
        }
        if app.workspace.progress().is_some() || app.reading().is_some() {
            return Some("workspace");
        }
        if app.loads.busy() {
            return Some("loading");
        }
        if app.reads.busy() {
            return Some("reading");
        }
        if app.saves.busy() {
            return Some("saving");
        }
        None
    }

    /// The turn of a frame that is not drawn (the window is covered,
    /// minimised or on another Space): what runs before the UI is built,
    /// so the game link, the loads and the document tabs go on and an
    /// agent's call (`view.camera`, a level open) takes effect with the
    /// window behind another. Nothing here needs a Dear ImGui frame.
    pub fn service_hidden(&mut self, app: &mut App) {
        app.pairing.level_view.seen(false, std::time::Instant::now());
        app.poll_loads();
        app.poll_new_map();
        app.poll_sharing();
        app.poll_xbox();
        app.poll_limits();
        app.poll_structures();
        app.poll_cards();
        app.poll_live();
        app.poll_voice_batch();
        app.poll_mixes();
        app.poll_assets();
        app.poll_new_lines();
        app.poll_assistant();
        app.poll_bot_nav();
        app.poll_light_probe();
        app.poll_ground();
        app.poll_disc_values();
        app.poll_workspace();
        app.tick_getting_ready();
        app.tick_ready_work();
        app.poll_game_says();
        app.poll_jobs();
        app.training_tick();
        app.light_queue_tick();
        app.films_tick();
        app.poll_content();
        app.extract_tick();
        screens::game_type::poll(app);
        self.play.update(app);
        app.sync_tabs();
    }

    /// Dear ImGui's recoverable errors since the last frame, each an error
    /// line in the Console naming its window, once a session: one raised
    /// every frame is one line (docs/apps/studio/ui-quality-gate.md,
    /// "Dear ImGui errors").
    fn log_imgui_errors(&mut self, app: &mut App) {
        if !self.log_imgui_errors {
            return;
        }
        for e in crate::imgui_errors::take() {
            if self.imgui_errors_seen.len() < 256 && self.imgui_errors_seen.insert(e.clone()) {
                app.error(e.line());
            }
        }
    }

    /// The frame just laid out is to be drawn into a picture that can be
    /// read, and handed to [`Self::read_picture`]: the eyedropper reads the
    /// window (`kit::colour::dropper`).
    pub fn wants_picture(&self) -> bool {
        kit::colour::dropper::wants()
    }

    /// The picture [`Self::wants_picture`] asked for, as red, green, blue
    /// and alpha bytes, or why there is none.
    pub fn read_picture(&self, read: Result<(Vec<u8>, [u32; 2]), String>) {
        match read {
            Ok((rgba, size)) => kit::colour::dropper::give(rgba, size),
            Err(why) => kit::colour::dropper::give_up(&why),
        }
    }

    /// The frame loop reads the window back when it is asked to.
    pub fn can_read_picture(&self) {
        kit::colour::dropper::can_read();
    }

    /// Build one frame of UI and run the actions it produced.
    pub fn frame(&mut self, ui: &Ui, app: &mut App, api: &mut crate::api::Api, gpu: &mut Gpu<'_>) {
        use crate::perf::span;
        self.log_imgui_errors(app);
        states::begin(self.fonts);
        // The system's Reduce Motion snaps every transition (theme::motion).
        theme::motion::set_reduced(host_shell::look().reduced_motion);
        app.tool_options.shown = None;
        app.pixels.begin_frame();
        note_hand(ui, app);
        app.ready_work.flying = self.viewport.looking();
        // What the frame before held back behind its notice.
        self.run_held(app);
        // A level read on its worker, made the open level once it is in.
        app.poll_loads();
        app.poll_new_map();
        app.poll_sharing();
        app.poll_xbox();
        app.poll_limits();
        app.poll_structures();
        app.poll_cards();
        app.poll_live();
        app.poll_voice_batch();
        app.poll_mixes();
        app.poll_assets();
        app.poll_new_lines();
        app.poll_assistant();
        app.poll_bot_nav();
        app.poll_light_probe();
        app.poll_ground();
        app.poll_disc_values();
        // The workspace's background extraction, before the status bar
        // reads its progress.
        app.poll_workspace();
        app.tick_getting_ready();
        app.tick_ready_work();
        app.poll_game_says();
        app.poll_jobs();
        app.training_tick();
        app.light_queue_tick();
        // Films & Screenshots: a finished scan, and a camera waiting for
        // the level a screenshot opened.
        app.films_tick();
        // The disc folder's sources and an install's end, for Home.
        app.poll_content();
        // The Extract tool's run: one tag a frame, a structure on a thread.
        app.extract_tick();
        // An outside editor's saves of the game type script, before the
        // game link sends the reload they queue.
        screens::game_type::poll(app);
        // The level is drawn on the window's own device.
        app.pairing.level_view.lend(gpu.ctx);
        self.play.update(app);
        crate::app::playtest_ask::serve(app, |app, method, params| api.call(app, method, params).map_err(|e| e.message));
        self.play.game_view.retain_feed(app.pairing.picture.as_ref(), gpu);
        self.play.level_view.retain_feed(app.pairing.level_view.picture(), gpu);
        let paired = self.play.play.is_paired();
        self.grip_view.service(app, api, gpu, paired);
        if paired {
            app.board_service(api);
        } else if app.board.show.of_game() {
            app.board.show = crate::app::pieces::Show::Now;
        }
        sandbox::game_picture::service(app, api);
        // The About photo, uploaded once a widget shows it (`ui::about`).
        about::upload(gpu, &mut self.map_list);
        // The kit's icons, once.
        kit::icon::upload(gpu, &mut self.map_list);
        app.refresh_bsp_pictures();
        self.map_list.bsp_pictures(gpu, app);
        kit::art::upload(gpu, &mut self.map_list);
        kit::game_art::upload(gpu, &mut self.map_list, app);
        kit::device::upload(gpu, &mut self.map_list);
        kit::begin_frame(ui);
        // What the agent API opened or closed since the last frame. The
        // scope names the editor a document with no address opens in; the
        // frame itself never changes shape with it.
        app.sync_tabs();
        self.restart_scroll_begin(app);
        app.sync_tool_pages();
        let shaped = app.sync_shape();
        self.scope = app.scope();
        let scope = self.scope;
        let scope_changed = self.previous_scope != Some(scope);
        if scope_changed && self.previous_scope == Some(Scope::Level) {
            app.pairing.input.request_release();
        }
        let mut actions: Vec<Action> = shaped.into_iter().collect();
        self.service_window_menu(app, &mut actions);
        // Save left edits a package cannot hold (placements): Export map...
        // for them, once (`App::save_to_edit_target`).
        if app.take_export_offer() {
            app.ask_game_export();
        }
        // A copy's text goes to the system clipboard; the drag and focus
        // of the frame before are whole (`ui::interact`).
        if let Some(text) = app.take_clipboard_text() {
            interact::set_system_text(ui, &text);
        }
        if let Some(words) = kit::colour::dropper::said() {
            app.info(words);
        }
        crate::app::colours::serve(app);
        interact::begin_frame(
            ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP),
        );
        interact::enter_page(app.front_page(), app.session.world_rev());
        let docked = matches!(app.frame.drawer, Some(crate::app::frame::Drawer::Console | crate::app::frame::Drawer::Jobs));
        if !docked && !["console", "jobs"].iter().any(|id| self.shell.slid_out(id)) {
            self.console.hidden();
        }
        // A popup can have closed on Escape before the frame starts.
        self.tags.panel.block_keys = self.popup_was_open
            || app.pairing.input.captured() || app.rules_view.focus_owner == "editor"
            || self.palette.is_open(ui) || self.console.keyboard_active() || self.viewport.has_keys(ui);
        self.shortcuts(ui, app, &mut actions);
        // The add and pie menus and the More lists a key opened, at the cursor.
        viewport_menus::draw(ui, app, &mut self.viewport, &mut self.library.show_uses, &mut actions);
        if app.rules_view.focus_owner != "editor" && !self.palette.is_open(ui) && !self.console.keyboard_active() {
            self.play.shortcuts(ui, app);
        }
        if self.native_menu {
            let _t = span("ui.menu");
            self.native_menu_frame(ui, app, &mut actions);
        }
        interact::files_overlay(ui, app, app.frame.assistant.keys, screens::maker::takes_references(app));
        // The game asked to the front: Here shows the game's picture.
        if std::mem::take(&mut app.preview.focus_game) {
            self.play.focus_level_game(app);
        }
        // What the pointer was on last frame, before the bar and the strip
        // clear it: an open peek closes when it moves to another row.
        app.frame.hovered_before = app.frame.hovered.clone();
        let bar_span = span("ui.bar");
        let body = self.chrome(ui, app, &mut actions);
        // The page picks the device when it is drawn.
        if app.device_build.open_target.is_some() {
            screens::devices::open(app);
        }
        if !app.home_front() {
            chain_row::peek_card(ui, app);
        }
        drop(bar_span);
        self.hint = None;
        let link = self.play.play.displayed_link(app);
        let own = link.own.is_some();
        if let Some(job) = app.light_bake.show_log.take() {
            self.console.select_job(job, None);
            self.show_drawer = Some(crate::app::frame::Drawer::Jobs);
        }
        if app.jobs.reveal.is_some() {
            self.show_drawer = Some(crate::app::frame::Drawer::Jobs);
        }
        if std::mem::take(&mut self.play.director_requested) {
            self.console.open_director();
            self.show_drawer = Some(crate::app::frame::Drawer::Console);
        }
        if let Some(d) = self.show_drawer.take() {
            app.leave_home();
            app.frame.drawer = Some(d);
            self.shell.go_foot();
        }
        if let Some(asset) = app.problems.reveal.take() {
            app.info(format!("{asset}: open it from the Library"));
        }
        self.command_panel(app);
        self.frame_body(ui, app, gpu, body, &mut actions);
        self.previous_scope = Some(scope);
        // Make's script runs tick with its page shut; the tools draw on
        // their pages (`tool_pages`).
        screens::maker::tick(app);
        app.mocap_tick(ui.io().delta_time());
        // "Try it in the game" starts the level as F5 does.
        if app.mocap_plays_level() {
            self.play.play_shortcut(app);
        }
        app.faces_tick(ui.io().delta_time());
        #[cfg(feature = "native")]
        screens::film::tick(ui, app, gpu);
        self.modals(ui, app, &mut actions, gpu);
        about::window(ui, app, &self.fonts);
        rebuild::compare(ui, app, &mut self.rebuild, gpu);
        self.popup_was_open = ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP);
        self.palette.draw(ui, app, api, gpu, &mut self.map_list);
        if let Some(address) = self.palette.take_reveal().or_else(shell::tab_menu::take_reveal) {
            frame::open_in_tags(app, &mut self.library, &address);
        }
        if let Some(by_keys) = self.palette.take_field() {
            self.tags.arrive(by_keys);
        }
        toast::draw(ui);
        #[cfg(feature = "native")]
        self.spark_frame(ui, app, gpu, &mut actions);
        // The status bar has shown the step for one frame.
        if let Some(held) = &mut self.held {
            held.shown = true;
        }
        kit::end_frame(ui);
        // Finish the square edges of popups and tooltips.
        crate::ui::kit::popup_anchor::paint_edges();
        // The text field being typed in keeps one steady outline.
        crate::ui::kit::focus::active_field_ring();
        // While any transition is under way the next frame is drawn at
        // full rate, and a settled window idles
        // (docs/apps/studio/design-interaction.md, "Motion").
        if theme::motion::settle(ui) {
            crate::perf::keep_drawing("motion");
        }
        // The states drawn, and the buttons pressed on them.
        let (shown, fixes) = states::end();
        self.states = shown;
        for fix in fixes {
            self.run_fix(ui, app, fix, &mut actions);
        }
        let actions_span = span("actions");
        if !actions.is_empty() {
            self.tags.remember_restart(app);
        }
        self.finish_actions(app, actions);
        self.open_find();
        drop(actions_span);
        self.lips_face.end_frame(gpu);
        self.restart_scroll_end(app);
        let drawing = crate::perf::take_drawing();
        crate::perf::float(drawing.floats);
        let loading = self.moving(app, own);
        self.settling = drawing.settling.or(loading);
        self.busy = drawing.redraw.or(loading).or_else(|| app.audition.is_playing().then_some("sound"));
    }

    /// Follow a shell.panel request to its document, pane or drawer.
    /// Panel IDs are also used by saved commands.
    fn command_panel(&mut self, app: &mut App) {
        use crate::app::frame::Drawer;
        let Some(id) = app.command_panel.take() else {
            return;
        };
        let bare = id.rsplit_once('-').map_or(id.as_str(), |(_, b)| b).to_owned();
        if let Some(d) = Drawer::parse(&bare) {
            app.frame.panes.edit(crate::app::panes::WINDOW).shut.remove(d.id());
            app.frame.drawer = Some(d);
            self.shell.go_foot();
            return;
        }
        let page = match id.as_str() {
            "bench" => Some("session"),
            "render-passes" => Some("rendering"),
            "project-home" => Some("home"),
            "package" => Some("packages"),
            _ if id.ends_with("vr-poses") => Some("vr"),
            _ => None,
        };
        if let Some(page) = page {
            if let Err(why) = app.open_page(page) {
                app.info(why);
            }
            self.shell.go(shell::Go::Document);
            return;
        }
        match id.as_str() {
            "forge-variant" if map_is_visible(app) => return self.shell.focus_pane(app, "variant"),
            "playlists-list" => return self.shell.focus_pane(app, "list"),
            "playlists-inspector" => return self.shell.focus_pane(app, "about"),
            "screens-list" => return self.shell.focus_pane(app, "screens"),
            _ => {}
        }
        match bare.as_str() {
            "generate" => app.new_asset.form.open = true,
            "browser" | "library" => frame::show_repository(app),
            // The conversions are on the Games page, not in a drawer tab.
            "imports" => app.imports_show(true, None),
            "assistant" => app.frame.assistant.front = true,
            "game" | "viewport" => {
                if bare == "game" {
                    self.play.focus_level_game(app);
                }
                let _ = app.open_world();
                self.shell.go(shell::Go::Document);
            }
            "inspector" => {
                let pane = if frame::level_panel::face(app).is_some() {
                    "inspect"
                } else {
                    "properties"
                };
                self.shell.focus_pane(app, pane);
            }
            "packages" => app.open_working_package(),
            "patches" => app.open_game_edits(),
            "review" => app.open_review_history(),
            _ => self.shell.go(shell::Go::Document),
        }
    }

    /// The context the keys go to (`app::shortcuts::Context`): edit mode
    /// while a mesh is open, the viewport under the mouse or holding the
    /// focus, else the focused panel's, else the level's. The level's keys
    /// stand down while another page is in front of it (a link page, a
    /// document, Home or the Tags home): its selection waits there for the
    /// return to World.
    fn key_context(&self, app: &App, frame: usize) -> Context {
        use crate::app::shell::{LinkPage, Page};
        let level_shown = app.surface() != Surface::Scene
            || matches!(app.front_page(), Page::World | Page::Scripts | Page::Cinematics | Page::Sky);
        let map = app.surface().is_map() && level_shown;
        if app.frame.assistant.keys {
            return Context::Assistant;
        }
        if let Some(context) = interact::pane_context(app.front_page(), interact::focused()) {
            return context;
        }
        if screens::home::has_keys(app) {
            return Context::Home;
        }
        if app.front_page() == Page::Link(LinkPage::Guide) {
            return Context::Guide;
        }
        if app.front_page() == Page::Link(LinkPage::Devices) {
            return Context::Devices;
        }
        if app.front_page() == Page::Link(LinkPage::Profiler) {
            return Context::Profiler;
        }
        if matches!(app.front_page(), Page::Link(LinkPage::Session | LinkPage::Rendering | LinkPage::Objects)) {
            return Context::Running;
        }
        if app.front_page() == Page::Link(LinkPage::Vr) {
            use crate::app::vr_desk::View;
            return match app.vr_desk.view {
                View::Look => Context::VrLook,
                View::Weapons => Context::VrWeapons,
                View::Controls => Context::VrControls,
                View::Speed => Context::VrSpeed,
            };
        }
        if app.front_page() == Page::Link(LinkPage::Training) {
            use crate::app::training::View;
            return match app.training.view {
                View::Train => Context::Training,
                View::Playtest => Context::Playtest,
                View::Superbounce => Context::Superbounce,
            };
        }
        if screens::games::has_keys(app) {
            return Context::Games;
        }
        if screens::cinematic::has_keys(app) {
            return Context::Cinematic;
        }
        if screens::skybox::has_keys(app) {
            return Context::Skybox;
        }
        if screens::voice::has_keys(app) {
            return Context::Voice;
        }
        if screens::sound::has_keys(app) {
            return Context::Sound;
        }
        if screens::package::has_keys(app) {
            return Context::Package;
        }
        if app.front_page() == crate::app::shell::Page::Link(crate::app::shell::LinkPage::Extract) {
            return Context::Extract;
        }
        if let Some(context) = screens::captures::context(app) {
            return context;
        }
        if screens::maker::has_keys(app) {
            return Context::Maker;
        }
        if screens::history::has_keys(app) {
            return Context::History;
        }
        if screens::playlists::has_keys(app) {
            return Context::Playlists;
        }
        match app.front_page() {
            Page::Scripts => return Context::LevelScripts,
            Page::Doc(crate::app::Doc::Skulls) => return Context::Skulls,
            Page::Doc(crate::app::Doc::GameContent) => return Context::GameContent,
            _ => {}
        }
        if screens::setup::has_campaign_keys(app) {
            return Context::Campaigns;
        }
        if screens::clip::has_keys(app) {
            return Context::Clip;
        }
        if screens::lips::has_keys(app) {
            return Context::Lips;
        }
        if screens::face::has_keys(app) {
            return Context::Face;
        }
        if screens::mocap::has_keys(app) {
            return Context::Mocap;
        }
        #[cfg(feature = "native")]
        if let Some(context) = screens::film::keys(app) {
            return context;
        }
        if screens::picture::has_keys(app) {
            return Context::Picture;
        }
        if app.front_page() == Page::Link(LinkPage::Controls) {
            return Context::Controls;
        }
        if screens::fonts::has_keys(app) {
            return Context::Fonts;
        }
        if app.front_page() == Page::Doc(crate::app::Doc::Forge) && app.forge_mode_on() && self.viewport.hovered() {
            return Context::Viewport;
        }
        if map && (crate::viewport::mesh_tool::mesh_target(&app.modeling).is_some() || app.bsp.whole.is_some()) {
            return Context::MeshEdit;
        }
        let in_fog = map && app.world_tool() == WorldTool::Fog;
        if map && app.fog.placing.day_has_keys(frame) {
            // Delete there is of its keys, and not of what is picked.
            return if in_fog { Context::Fog } else { Context::Skybox };
        }
        if map && self.viewport.hovered() {
            let fog = in_fog && app.mist_off().is_none();
            return if fog { Context::Fog } else { Context::Viewport };
        }
        match interact::focused() {
            Some(interact::Panel::Viewport) if map => Context::Viewport,
            // The web editor under trial has its own keys (`rules_web`).
            Some(interact::Panel::GameType) if !app.rules_view.enabled => Context::Script,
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
        if let Some(action) = interact::editor_clip(ui, app, command) {
            return Some(action);
        }
        // The Fog tool's keys go by what is under them but for its own.
        let context = if context == Context::Fog { Context::Viewport } else { context };
        // The picture and the Fog pane alike.
        if matches!(context, Context::Scene | Context::Viewport)
            && let Some(fog) = app.fog_key(command, || interact::system_text(ui))
        {
            return Some(Action::Fog(fog));
        }
        // The picture and the Sky pane alike.
        if matches!(context, Context::Scene | Context::Viewport | Context::Skybox)
            && let Some(sky) = app.sky_key(command, || interact::system_text(ui))
        {
            return Some(Action::Sky(sky));
        }
        match context {
            Context::Browser if command == C::Copy => self.library.copy_tag(),
            Context::TagData => interact::tag_clip(ui, app, command),
            Context::Scene | Context::Viewport | Context::Outliner
                if app.surface() == Surface::Scene && app.session.is_open() =>
            {
                // The Edit menu's check: World in front with its viewport
                // or Outliner holding the keys. Elsewhere the selection
                // waits for the return to World.
                if app.placement_edit_refusal(false).is_some() {
                    return None;
                }
                // The Building tool takes its picked piece out itself.
                if command == C::Delete && app.rooms_have_delete() {
                    return None;
                }
                if command == C::Delete
                    && let Some(target) = app.desk().encounter_in_hand()
                {
                    return Some(Action::Encounter(crate::app::EncounterAction::Remove(target)));
                }
                if let Some(pick) = app.desk().creature_in_hand() {
                    match command {
                        C::Delete => return Some(Action::Creature(crate::app::CreatureAction::Remove(pick))),
                        C::Duplicate => return Some(Action::Creature(crate::app::CreatureAction::Copy(pick.flock()))),
                        _ => {}
                    }
                }
                let some = !app.session.selection().is_empty();
                match command {
                    C::Copy if some => clip(ClipAction::Copy(Source::Selection)),
                    C::Cut if some => clip(ClipAction::Cut(Source::Selection)),
                    C::Paste => clip(ClipAction::Paste {
                        to: PasteTo::Cursor(None),
                        system: interact::system_text(ui),
                    }),
                    C::Duplicate => Some(Action::Duplicate),
                    C::Delete if app.session.selected().is_some() || app.session.selected_stood().is_some()
                        || app.session.selected_volume().is_some() => Some(Action::Delete),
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
        if app.pairing.input.captured() || app.rules_view.focus_owner == "editor" {
            app.frame.placement_keys = false;
            return;
        }
        if kit::colour::dropper::key(ui) {
            kit::colour::dropper::start();
            return;
        }
        // A tool's key held for long only lent the tool.
        if let Some(key) = app.world_tool_pressed().and_then(WorldTool::chord).and_then(|c| interact::key_of(c.key))
            && !ui.is_key_down(key)
        {
            app.release_world_tool(ui.time());
        }
        if app.front_page() == crate::app::shell::Page::World && app.world_tool() == WorldTool::Geometry && self.geometry_running(ui) {
            return;
        }
        let mut context = self.key_context(app, ui.frame_count());
        interact::set_context(context);
        // The Edit menu's placement edits read this too
        // (`App::placement_edit_refusal`).
        app.frame.placement_keys = context.within(Context::Viewport) || context == Context::Outliner;
        // A grab, rotate or scale has every key until it is kept or
        // cancelled (`viewport::modal`).
        if self.viewport.has_keys(ui) {
            return arrange::follow(app, &self.viewport);
        }
        // A tag's form has its keys before anything on it is clicked.
        let form = self.tags.data_active && app.surface() == Surface::Tags && context == Context::Global;
        interact::offer_keys(ui, if form { Context::TagData } else { context }, |_, _| true);
        interact::note_clip(app.clip());
        // The keys that move between the page's panes, from a terminal and
        // a text field too.
        let popup = ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP);
        if !popup && !self.palette.is_open(ui) {
            let go = interact::pressed(ui).into_iter().find_map(|chord| shortcuts::resolve(Context::Global, chord).and_then(shell::Go::of));
            if let Some(go) = go {
                self.shell.go(go);
                return;
            }
            // A focused pane gives the keyboard back to the document,
            // and the page still has the press: what is in hand or picked
            // there is let go of. Over the level it is the tool's too.
            if interact::page_escape(ui)
                && !self.popup_was_open
                && !self.console.keyboard_active()
                && !context.within(Context::Viewport)
                && self.shell.step_out()
            {
                interact::pane_escape(ui);
                if !(self.over_level && app.front_page() == crate::app::shell::Page::World) {
                    return;
                }
                context = Context::Viewport;
            }
        }
        // Edit mode has Cmd+R (loop cut): the console's command form
        // stands down while a mesh is open.
        let console = if context == Context::MeshEdit {
            self.console.keyboard_active()
        } else {
            self.console.shortcut(ui, app)
        };
        if self.palette.is_open(ui) || console {
            return;
        }
        let io = ui.io();
        let typing = interact::text_active(ui);
        let map = app.surface().is_map();
        let forge_world = app.front_page() == crate::app::shell::Page::Doc(crate::app::Doc::Forge)
            && app.forge_mode_on()
            && self.viewport.hovered();
        // Mouse buttons 4 and 5 follow the same history as the toolbar.
        // Leave them alone under
        // a menu or a dialog, as Cmd+[ and Cmd+] below.
        if !typing && !popup {
            if ui.is_mouse_clicked(MouseButton::Extra1) {
                frame::step(app, false);
            }
            if ui.is_mouse_clicked(MouseButton::Extra2) {
                frame::step(app, true);
            }
        }
        let editor = (!popup && !typing).then(|| interact::editor_key(ui, app)).flatten();
        let handled = editor.as_ref().and_then(|_| interact::clipboard_key(ui));
        actions.extend(editor);
        for chord in interact::pressed(ui) {
            let Some(command) = shortcuts::resolve(context, chord) else {
                continue;
            };
            if handled == Some(command) {
                continue;
            }
            // The form dispatches these against its cursor, even when it
            // opened without a pointer click to focus the panel.
            if self.tags.data_active && app.surface() == Surface::Tags
                && (matches!(command, C::Duplicate | C::Peek | C::StepOut)
                    || (command == C::PreviewInGame && self.tags.panel.opens_by_keys()))
            {
                continue;
            }
            // The Assistant's own shortcut can put it away from its message box.
            let leaves_assistant = command == C::Row("assistant") && app.frame.assistant.keys;
            if typing && command != C::CommandBar && !leaves_assistant {
                continue;
            }
            // The right button is held: W, A, S, D, Q and E fly the camera.
            if self.viewport.looking() && shortcuts::flies(chord) {
                continue;
            }
            // A menu or a dialog is open: the rows that are live
            // everywhere still run; the level's and the panels' do not
            // (Esc closes the dialog, not the selection).
            let everywhere = matches!(
                command,
                C::CommandBar
                    | C::CheatSheet
                    | C::OpenSource
                    | C::Save
                    | C::Quit
                    | C::Undo
                    | C::Redo
                    | C::Home
                    | C::PreviewInGame
            );
            // A part's shape has the plain keys while the pointer is over
            // its picture or something of it is dragged (Esc takes that
            // back, Backspace edits its number): only the rows live
            // everywhere run.
            if (popup || app.shape_has_keys()) && !everywhere {
                continue;
            }
            match command {
                C::CommandBar => {
                    if app.pending().is_none()
                        && app.edits.picker.is_none()
                        && !ui.is_popup_open(OPEN_DIALOG)
                    {
                        self.palette.open();
                        return;
                    }
                }
                C::CheatSheet => interact::toggle_sheet(app),
                C::OpenSource => self.level_picker.ask(0),
                C::Save => {
                    // The page in front's save, as File > Save runs it
                    // (`App::save_action`): never a document behind it.
                    // AppKit owns Cmd+S for the disposable model, including
                    // while a native Inspector control has the keyboard.
                    let rules_menu = app.rules_view.enabled
                        && self.native_menu
                        && app.visible_doc() == Some(crate::app::Doc::Rules);
                    if !rules_menu {
                        match app.save_action() {
                            Ok(action) => actions.push(action),
                            Err(why) => app.info(why),
                        }
                    }
                }
                C::ExportMap => app.ask_game_export(),
                C::Quit => actions.push(Action::Quit),
                C::Undo => actions.push(Action::Undo),
                C::Redo => actions.push(Action::Redo),
                // Home (Go > Home), as the menu row does.
                C::Home => actions.push(Action::ShowHome),
                C::PreviewInGame => actions.push(Action::PreviewInGame(None)),
                C::LightLens => {
                    if app.loaded_halo1().is_some() {
                        app.info("Open a Halo 2 level to change its sky");
                    } else if map {
                        app.dispatch(Action::OpenSky);
                    }
                }
                C::GameText => app.toggle_game_text(),
                // The tag page's side panel, the user's setting on every tag.
                C::ToggleAside => app.frame.aside_folded = !app.frame.aside_folded,
                C::TagTab(n) => frame::pick_tag_tab(app, usize::from(n)),
                C::Peek => {
                    let (hovered, current) =
                        (app.frame.hovered.clone(), app.frame.chain.current().map(|l| l.address.clone()));
                    crate::app::frame::peek_toggle(&mut app.frame, hovered, current, ui.io().mouse_pos());
                }
                // The chain's own hops; a refusal (nothing behind, nothing
                // ahead) leaves it where it is.
                C::ChainBack => frame::step(app, false),
                C::ChainForward => frame::step(app, true),
                // The strip from the keyboard runs the catalogue's Go >
                // Tabs commands (Next tab, Previous tab, Close page), so
                // the key and the menu row are one command.
                C::NextPage | C::PreviousPage | C::ClosePage | C::CloseOthers | C::ReopenClosed | C::Row(_) => {
                    let go = crate::app::commands::catalogue::keyed(command);
                    match go.and_then(|d| crate::app::commands::catalogue::off(app, d)) {
                        Some(why) => app.info(why),
                        None => {
                            if let Some(d) = go {
                                self.run_command(ui, app, d.id, actions);
                            }
                        }
                    }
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
                C::SnapToGround => {
                    if app.surface() == Surface::Scene
                        && app.session.is_open()
                        && app.placement_edit_refusal(false).is_none()
                    {
                        actions.push(snap_to_ground_action(app));
                    }
                }
                C::Find => {
                    use interact::Panel;
                    // A search box on screen takes it (`interact::find_target`);
                    // with none focused or drawn, the surface's panel.
                    let target = interact::find_target(match app.surface() {
                        Surface::Tags => Panel::TagData,
                        Surface::Scripts => Panel::Scripts,
                        _ if map => Panel::Outliner,
                        _ => Panel::Page,
                    });
                    if target == Panel::Outliner {
                        self.shell.reveal(app, "level");
                    }
                    interact::find(target);
                }
                C::StepOut => {
                    // ImGui may already have dismissed a popup on this keypress.
                    if self.popup_was_open {
                        continue;
                    }
                    // A peek is the innermost thing: Esc closes it first.
                    if app.frame.peek.take().is_some() {
                        continue;
                    }
                    // Rows picked for a group copy go first.
                    if context == Context::TagData && interact::picked_rows().is_some() {
                        interact::clear_rows();
                        continue;
                    }
                    if context == Context::TagData && app.surface() == Surface::Tags {
                        if app.session.is_open() {
                            actions.push(Action::Navigate(NavAction::Back));
                        }
                    } else if self.viewport.tools.takes_escape() {
                        // The picture puts back what is being dragged, or
                        // clears what is measured.
                        continue;
                    } else if self.viewport.tool_armed() {
                        self.viewport.disarm();
                        let _ = app.take_world_tool(WorldTool::Select);
                    } else if app.surface() == Surface::Scene {
                        actions.push(Action::StepOut);
                    }
                }
                // Tool and camera keys, when the camera is not flying
                // with them.
                C::Take(_) | C::Along(_) | C::LocalAxes | C::Frame | C::FrameAll if self.viewport.looking() => {}
                C::Take(tool) if app.front_page() != crate::app::shell::Page::World && !(forge_world && tool.arranges()) => {}
                C::Take(tool) if app.loaded_halo1().is_some() && tool != WorldTool::Select => {
                    use crate::app::commands::catalogue;
                    if let Some(d) = catalogue::keyed(command) {
                        if let Some(why) = catalogue::off(app, d) {
                            app.info(why);
                        } else {
                            self.run_command(ui, app, d.id, actions);
                        }
                    } else {
                        app.info("This Halo 1 level is read-only");
                    }
                }
                C::Take(tool) => arrange::key(ui, app, &mut self.viewport, tool, ui.time()),
                C::Along(_) if app.front_page() != crate::app::shell::Page::World => {}
                // X, Y and Z keep a move or a try to an axis (viewport/bsp_whole.rs).
                C::Along(_) if self.viewport.tools.under_way() || app.desk().whole_trying().is_some() => {}
                C::Along(axis) => {
                    // On a handle of the gizmo they begin its run, whatever the tool.
                    let run = arrange::run_of(app.world_tool()).or_else(|| self.viewport.handle_run());
                    match run.filter(|_| app.session.selected_transform().is_some()) {
                        Some(kind) => self.viewport.begin_modal(ui, app, kind, Some(ModalAxis::ALL[usize::from(axis)])),
                        None if axis == 2 => actions.push(app.other_light()),
                        None => {}
                    }
                }
                C::LocalAxes => self.viewport.local = !self.viewport.local,
                C::Frame => actions.push(Action::FocusSelected),
                C::FrameAll => actions.push(Action::FrameAll),
                C::AddMenu if forge_world => app.info(crate::app::forge_mode::USE_PANEL),
                C::AddMenu => {
                    if map && app.session.is_open() {
                        self.viewport.ask_menu(app, Ask::Add, io.mouse_pos());
                    }
                }
                // Shift+D: the copies are made at once (their own undo
                // step) and grabbed; a cancel takes them away.
                C::DuplicateGrab if forge_world => app.info(crate::app::forge_mode::USE_PANEL),
                C::DuplicateGrab => {
                    if map && app.session.is_open() {
                        if app.session.selection().is_empty() && app.session.selected_stood().is_none() {
                            app.info("select a placement to duplicate");
                        } else {
                            app.dispatch(Action::Duplicate);
                            self.viewport.begin_modal(ui, app, ModalKind::Grab, None);
                            if let Some(run) = self.viewport.modal.as_mut() {
                                run.duplicated = true;
                            }
                        }
                    }
                }
                // Run above, before a terminal's and a text field's keys.
                C::Pane(_) | C::Document | C::NextPart | C::PreviousPart | C::FoldPanes | C::SearchLeft => {}
                C::Tool("geometry" | "bsps") if app.loaded_halo1().is_some() => {
                    self.run_command(ui, app, "geometry-tool", actions);
                }
                C::Tool(id @ ("camera" | "view")) if app.loaded_halo1().is_some() => {
                    self.reference_menu = Some(id);
                }
                C::Tool(id) if app.loaded_halo1().is_some() && !matches!(id, "objects" | "inspect") => {
                    app.info("This Halo 1 level is read-only");
                }
                C::Tool(id) => {
                    if map || (forge_world && id == "forge") {
                        let keyed = toolbar::keyed(app, &mut self.viewport, actions, &mut self.more_asked, id);
                        if let toolbar::Keyed::List = keyed {
                            self.viewport.ask_menu(app, Ask::Tool(id), io.mouse_pos());
                        }
                    }
                }
                // Both placement trees step in the order they draw. A
                // second step by block index would pick a hidden row.
                C::RowUp | C::RowDown => {}
            }
        }
        if typing || !map {
            return;
        }
        // The Model screen has them while a part's shape is worked on
        // (docs/apps/studio/design/model.md, "Shape").
        if app.shape_has_keys() {
            return;
        }
        if !popup && self.geometry_keys(ui, app, actions) {
            return;
        }
        // The nudge keys, under the mouse.
        let cmd = io.key_ctrl() || io.key_super();
        if !cmd
            && !popup
            && !self.viewport.looking()
            && !io.key_alt()
            && app.surface() == Surface::Scene
            && !matches!(
                context,
                Context::Cinematic | Context::Skybox | Context::Sound | Context::Voice | Context::Clip | Context::Lips | Context::Face | Context::Mocap | Context::ShortFilm | Context::ShortFilmCameras | Context::Picture | Context::Fonts | Context::Controls | Context::Fog
            )
            && self.viewport.hovered()
        {
            tool_options::nudge_keys(ui, app, self.viewport.local, actions);
        }
    }

    fn save_path_dialog(&self, app: &App) -> Option<PathBuf> {
        if !self.dialogs {
            return None;
        }
        crate::ui::file_dialog::FileDialog::new()
            .set_title("Export map")
            .add_filter("Map", &["map"])
            .set_file_name(app.suggested_save_name())
            .save_file()
    }

    /// One search and tree in the Level dock, including for a raw map.
    fn reference_level(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>, focused: bool) {
        interact::panel(ui, interact::Panel::Outliner);
        placement_filter(ui, app);
        kit::pane::window::body(ui, "##level-rows", || {
            self.placement_picker(ui, app, actions, focused);
        });
    }

    fn placement_picker(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>, focused: bool) {
        let Some(view) = app.halo1_view() else { return };
        let selected = app.session.selected();
        let reveal = selected.is_some() && self.reference_seen != selected;
        self.reference_seen = selected;
        let state = &mut self.outline[1];
        let query = app.filter.trim();
        state.set_filter(query);
        let mut any = false;
        for kind in h1_view::view::H1Kind::ALL {
            use h1_view::view::H1Kind;
            use kit::icon::Icon;
            use kit::row::Row;
            let block = crate::app::block_of(kind);
            let matches = |p: &&h1_view::view::H1Placement| outliner::matches(query, kind.label(), &p.label, p.index);
            let count = view.of(kind).filter(matches).count();
            if count == 0 { continue }
            any = true;
            let icon = match kind {
                H1Kind::StartingLocation => Icon::Players,
                H1Kind::NetgameFlag => Icon::Flag,
                H1Kind::NetgameEquipment => Icon::Crate,
                H1Kind::Vehicle => Icon::Vehicle,
            };
            let key = format!("h1-{kind:?}");
            state.seed(&key);
            if reveal && selected.is_some_and(|(k, _)| k == block) {
                state.reveal(&key);
            }
            let open = state.is_open(&key);
            let group = Row::new(&key, kind.label()).tree(0, Some(open)).icon(icon).note(&count.to_string())
                .does("Show or hide these placements").show(ui);
            if let Some(to) = group.fold.or(group.clicked.then_some(!open)) {
                state.set_open(&key, to);
            }
            if !open { continue }
            for p in view.of(kind).filter(matches) {
                let entry = Some((block, p.index));
                let hit = Row::new(&format!("{key}-{}", p.index), &p.label).tree(1, None).icon(icon)
                    .note(&format!("#{}", p.index)).selected(selected == entry, focused)
                    .does("Selects this placement and centres it in the picture").show(ui);
                if reveal && selected == entry {
                    ui.set_scroll_here_y(0.5);
                }
                if hit.clicked || hit.opened {
                    actions.push(Action::Select(entry));
                    actions.push(Action::FocusSelected);
                }
            }
        }
        if !any {
            words::muted(ui, if query.is_empty() { "No placements in this level" } else { "No matching placements" });
        }
    }

    /// Take the newest frame of the World's picture. The canvas shows the
    /// game only once it has one, and nothing else reads the ring before the
    /// Game panel draws.
    pub(super) fn take_world_picture(&mut self, app: &mut App) -> WorldPicture {
        let map_visible = map_is_visible(app);
        // A game at rest behind ick's own picture is looked at only for its
        // first frame, which says the level is up in it.
        let looks = !self.play.play.picture_shown(app) || self.play.play.game_has_the_world(app);
        if let Some(picture) = app.pairing.picture.as_mut().filter(|_| looks) {
            let now = std::time::Instant::now();
            if map_visible {
                picture.show(now);
            }
            picture.poll(now);
        }
        let engine = self.play.show_engine_picture(app);
        WorldPicture { engine, level: map_visible && self.play.take_level_picture(app, engine) }
    }

    /// The level's picture over the room left in the window, with the
    /// World's tools on it: ick's own, or the running game's while somebody
    /// plays (docs/apps/studio/level-view.md, "Who draws"); with neither, how
    /// the launch stands or why there is no picture (`PlayUi::overlay`).
    pub(super) fn draw_world_picture(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, shown: WorldPicture, actions: &mut Vec<Action>) {
        self.over_level = ui.is_window_hovered_with_flags(WindowHoveredFlags::CHILD_WINDOWS);
        let play = &mut self.play;
        play.size_world(ui, app);
        let cancel = !self.popup_was_open
            && !ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP)
            && !app.pairing.input.captured()
            && ui.is_key_pressed(Key::Escape);
        let picture = kit::layout::Area::here(ui, game_view::pane(ui).0);
        if shown.engine {
            play.level_game(ui, app, gpu, &mut self.viewport, &mut self.hint, cancel, actions);
            areas::rendered_note(ui, app, picture);
        } else if shown.level {
            play.level_drawn(ui, app, gpu, &mut self.viewport, &mut self.hint, cancel, actions);
            areas::rendered_note(ui, app, picture);
        } else {
            // The footer owns the cancellable read.
            self.viewport.hide_surface();
            if map_is_visible(app) {
                picture.draw(ui, |area| {
                    let [x, y] = area.corners().0;
                    play.overlay(ui, app, Some([x, y, area.width(), area.height()]));
                });
                areas::rendered_note(ui, app, picture);
            } else {
                // A ready panel with no level on show (a source open, no
                // level picked) draws nothing.
                states::panel(ui, app, Panel::Viewport);
            }
        }
    }

    /// View > Assistant: bring it out with the keyboard in its box, or put
    /// it away when the keyboard is there. What it is doing goes on.
    fn toggle_assistant(app: &mut App) {
        let pane = &mut app.frame.assistant;
        match pane.out && pane.keys {
            true => pane.out = false,
            false => pane.front = true,
        }
    }

    pub(crate) fn prepare_dialog_capture(&mut self, app: &mut App, pose: &crate::probe::pose::Pose) -> Result<(), String> {
        if let Some(request) = &pose.package_move {
            self.capture_move = Some(screens::changes::moving::Move::for_capture(app, request)?);
        }
        if pose.close_level {
            let close = Action::CloseDoc(Doc::Map);
            if app.pending().is_some() || !app.doc_dirty(Doc::Map) {
                return Err("pose close_level needs an unsaved level with no held action".into());
            }
            app.dispatch(close);
            if !matches!(app.pending(), Some(Action::CloseDoc(Doc::Map))) {
                return Err("the level did not ask before closing".into());
            }
        }
        Ok(())
    }

    fn modals(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>, gpu: &mut Gpu<'_>) {
        mesh_ask::draw(ui, app);
        playlist_table::draw(ui, app);
        string_ids::draw(ui, app, &mut self.string_ids, actions);
        // Unsaved changes. Its Save can ask about the playlists first.
        let mut pending = app.pending().is_some() && app.edits.picker.is_none() && app.playlist_table.ask.is_none();
        let unsaved = crate::ui::kit::dialog::Dialog::new(UNSAVED);
        let title = match app.pending() {
            Some(Action::CloseDoc(Doc::Ui)) => Some("Close UI Screens?".to_owned()),
            Some(Action::CloseDoc(doc)) => Some(format!("Close {}?", app.doc_title(*doc))),
            Some(Action::Quit) => Some("Quit ick?".to_owned()),
            Some(Action::RestartStudio) => Some("Restart ick?".to_owned()),
            _ => None,
        };
        let unsaved = if let Some(title) = &title { unsaved.title(title) } else { unsaved };
        unsaved.show(ui, &mut pending, |d| {
            // An exit or a map change: every unsaved edit, one list.
            if app.pending_list().is_some() {
                pending_edits::draw(ui, d, app);
                return app.pending().is_none() || app.playlist_table.ask.is_some();
            }
            // What the held action does, when it is one this prompt can
            // name; any other asks plainly, never naming the wrong thing.
            let what = match app.pending() {
                Some(Action::Quit) => Some("quitting"),
                Some(Action::RestartStudio) => Some("restarting"),
                Some(
                    Action::SelectMap(_)
                    | Action::OpenMapPack(_)
                    | Action::OpenOwnShape
                    | Action::SelectHalo1Map(_)
                    | Action::SelectEvolvedMap { .. }
                    | Action::OpenAsset { .. }
                    | Action::OpenFields { .. },
                ) => {
                    Some("opening another level")
                }
                Some(Action::OpenPackageEntry(_)) => Some("opening another package"),
                Some(Action::OpenSource(_) | Action::DropFile { .. } | Action::Drop { .. }) => {
                    Some("opening another source")
                }
                Some(Action::OpenHopper(_)) => Some("opening another playlist file"),
                Some(Action::PlaylistLive(_)) => Some("opening the playlists Live serves"),
                Some(Action::NewHopper | Action::NewDefaultHopper) => {
                    Some("starting a new playlist file")
                }
                Some(Action::CloseDoc(_)) => Some("closing the tab"),
                _ => None,
            };
            let tool = app.pending_surface().unwrap_or(Surface::Scene);
            let who = match app.pending() {
                Some(Action::CloseDoc(doc)) => app.doc_title(*doc),
                _ => match tool {
                    Surface::Scene => app.loaded_map().unwrap_or("The level").to_owned(),
                    Surface::Playlists => "The playlist file".to_owned(),
                    Surface::UiScreens => "The UI screen".to_owned(),
                    Surface::Hud => "The HUD map".to_owned(),
                    Surface::Tags => "The level's tags".to_owned(),
                    Surface::Scripts => "The level's scripts".to_owned(),
                    Surface::Package => "The package".to_owned(),
                },
            };
            use crate::ui::kit::button::{Button, ButtonKind};
            use crate::ui::kit::dialog::Foot;
            let closing_level = matches!(app.pending(), Some(Action::CloseDoc(Doc::Map)));
            let beyond = d.body(|| crate::ui::kit::layout::column(ui, |column| {
                let (question, detail) = if closing_level {
                    (format!("{who} has changes that aren’t saved."), "Save them before closing the level?".to_owned())
                } else {
                    let detail = what.map_or_else(|| "Save them first?".to_owned(), |what| format!("Save them before {what}?"));
                    (format!("{who} has unsaved edits."), detail)
                };
                column.put(|_| d.ask(&question, &detail));
                // The other editors that hold unsaved changes: Discard here
                // leaves them, and the prompt comes back for each.
                let others = app.pending_tool().map(|t| app.other_dirty_names(t)).unwrap_or_default();
                if !others.is_empty() {
                    column.put(|width| words::paragraph(ui, &format!("Also unsaved: {}.", others.join(", ")), theme::DIM, width));
                }
                // Edits a package cannot hold: Save would leave them, so the
                // prompt offers Export map... for them (`App::save_to_edit_target`).
                let beyond = match (tool, app.save_target()) {
                    (Surface::Scene, SaveTarget::EditTarget(id)) => {
                        Some((id, app.edits_beyond_lines())).filter(|(_, b)| !b.is_empty())
                    }
                    _ => None,
                };
                if let Some((id, kinds)) = &beyond {
                    let why = format!(
                        "Its {} cannot be saved in {id}, which holds {}. Export map... writes the whole map with them.",
                        kinds.join(", "),
                        app.package_holds()
                    );
                    column.put(|width| words::paragraph(ui, &why, theme::DIM, width));
                }
                beyond
            }));
            let direct_save = matches!(tool, Surface::Playlists)
                || (matches!(tool, Surface::Scene) && beyond.is_none()
                    && matches!(app.save_target(), SaveTarget::File(_) | SaveTarget::Package(_) | SaveTarget::EditTarget(_)));
            let save = match tool {
                Surface::Scene | Surface::Playlists => Some(if direct_save {
                    let label = if closing_level { "Save and close".to_owned() } else { format!("{} Save", icon::SAVE) };
                    (label, "Saves the changes, then carries on")
                } else {
                    (format!("{} Export map...", icon::SAVE), "Writes the whole map to a file you pick, then carries on")
                }),
                Surface::Hud => Some((format!("{} Save as...", icon::SAVE), "Writes the HUD to a file you pick, then carries on")),
                Surface::UiScreens | Surface::Tags | Surface::Scripts | Surface::Package => None,
            };
            let cancel = Button::from_label("Cancel", ButtonKind::Ghost)
                .does("Goes back to your work. Nothing is saved or lost");
            let discard = Button::from_label(if closing_level { "Don’t save" } else { "Discard" }, ButtonKind::Danger)
                .does("Carries on without these changes, which are lost");
            let picked = if let Some((label, tip)) = &save {
                let save = Button::from_label(label, ButtonKind::Primary).does(tip);
                d.buttons(&[(Foot::Does, save), (Foot::Other, discard), (Foot::Leaves, cancel)])
            } else {
                d.buttons(&[(Foot::Other, discard), (Foot::Leaves, cancel)])
            };
            let answer = match picked {
                Some(Foot::Leaves) => Some(Answer::Cancel),
                Some(Foot::Other) => Some(Answer::Discard),
                Some(Foot::Does) if direct_save => Some(Answer::Save),
                Some(Foot::Does) if matches!(tool, Surface::Hud) => file_dialog::hud_map(app).map(Answer::SaveAs),
                Some(Foot::Does) => self.save_path_dialog(app).map(Answer::SaveAs),
                None => None,
            };
            if let Some(a) = answer {
                app.resolve(a);
            }
            app.pending().is_none() || app.playlist_table.ask.is_some()
        });

        screens::changes::moving::Move::ask(&mut self.capture_move, ui, app);
        package_dialogs::picker_dialog(ui, app, actions);
        new_tag::modal(ui, app, actions);
        new_map_dialog::modal(ui, app, actions, &mut self.map_list, gpu);
        new_asset_dialog::modal(ui, app, actions);
        self.level_export.modal(ui, app, gpu, &mut self.map_list, &mut self.problems, actions, self.dialogs);
        bring::draw(ui, app);
        self.tag_action_dialogs(ui, app, actions);
        dialog_sync::close_stale(ui, app);

        chain_row::maps_popup(ui, app, &mut self.level_picker, &mut self.map_list, gpu);
    }
}

/// Dispatch the window's frame queue in order, including the placement
/// inspector switch: a pick in the viewport goes through the one resolver
/// ([`App::go`]), World in front on the placement tool.
pub(crate) fn dispatch_actions<A: Into<Action>>(app: &mut App, actions: Vec<A>) {
    for a in actions {
        let a = a.into();
        if app.surface() == Surface::Tags
            && matches!(
                a,
                Action::Select(_)
                    | Action::SelectMany(_)
                    | Action::ToggleSelect(_)
                    | Action::SelectVolume(_)
                    | Action::SelectSurface(_)
                    | Action::SelectNav(_)
                    | Action::SelectStructure(_)
            )
        {
            if let Err(e) = app.go(Dest::Tool(Surface::Scene.tool())) {
                app.error(e);
            }
        }
        app.dispatch(a);
    }
}

/// Which picture the World shows this frame: the game's, the renderer's of
/// the level, or neither.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WorldPicture {
    pub engine: bool,
    pub level: bool,
}

/// Says what the hand does this frame, and that the renderer's picture can
/// be seen: another game is only started early beside a still hand
/// (`play::room`), and a hidden window lets go of what it can (`service_hidden`).
fn note_hand(ui: &Ui, app: &mut App) {
    let now = std::time::Instant::now();
    app.pairing.level_view.seen(true, now);
    let io = ui.io();
    let held = [MouseButton::Left, MouseButton::Right, MouseButton::Middle].into_iter().any(|b| ui.is_mouse_down(b));
    let touched = io.mouse_delta() != [0.0, 0.0] || io.mouse_wheel() != 0.0;
    let busy = held || io.want_text_input() || app.session.in_gesture() || app.session.dragging() || app.terrain.dragging();
    app.pairing.hand.note(now, touched, busy);
}

fn map_is_visible(app: &App) -> bool {
    app.session.is_open() || app.session.reference().is_some()
}

fn placement_filter(ui: &Ui, app: &mut App) {
    interact::find_here(ui, interact::Panel::Outliner);
    let tip = kit::tips::Tip::new("Search", "Finds placements by name, kind or number")
        .key(Bound::Shell(shortcuts::Command::Find));
    kit::field::search(ui, "find-in-level", tip, "Search this level", &mut app.filter, ui.content_region_avail()[0]);
}

impl Studio {
    fn halo1_inspector(
        &self,
        ui: &Ui,
        app: &App,
        view: &h1_view::view::H1View,
    ) {
        words::coloured(ui,
            theme::WARN,
            format!("{} Halo 1 map {}: read only", icon::EYE, view.name),
        );
        words::wrapped(ui, "Halo 1 maps are shown as they are on the disc.");
        for n in &view.notes {
            states::failed(ui, "Part of this Halo 1 map did not read", n);
        }
        ui.separator();
        let Some((block, index)) = app.session.selected() else {
            states::empty(ui, "Pick a placement in Level or in the picture to see its fields");
            return;
        };
        let Some(p) = crate::app::kind_of(block).and_then(|k| view.get(k, index)) else {
            return;
        };
        let f = ui.push_font(self.fonts.bold);
        crate::ui::kit::icon::lead(ui, theme::type_glyph::placement(block));
        words::body(ui, &p.label);
        f.pop();
        words::muted(ui, format!("{} #{}", p.kind.label(), p.index));
        ui.separator();
        for (name, value) in &p.fields {
            kit::row::facts::kv(ui, name, value);
        }
    }
}


/// What the End key and the toolbar's To ground button do: the open
/// Squad tool's selected member or firing position rests on the
/// ground (the gizmo it draws is the one on screen), else the selected
/// placements do.
pub(crate) fn snap_to_ground_action(app: &App) -> Action {
    use scenario_edit::encounters::Target;
    if let Some(target @ (Target::Start(..) | Target::Position(..))) = app.desk().encounter_in_hand() {
        return Action::Encounter(crate::app::EncounterAction::Ground(target));
    }
    Action::SnapToGround { align: None }
}

#[cfg(test)]
mod slow_step_tests {
    use super::*;

    #[test]
    fn a_level_read_on_a_worker_gets_no_notice_before_it() {
        let open = Action::SelectMap("alpha".into());
        assert_eq!(slow_step(&open, true), None);
        assert_eq!(slow_step(&open, false).as_deref(), Some("Opening alpha"));
        let source = Action::OpenSource("discs/invented.map".into());
        assert_eq!(slow_step(&source, true), None);
        assert_eq!(slow_step(&source, false).as_deref(), Some("Opening invented.map"));
    }
}

#[cfg(test)]
mod package_dialog_tests {
    use crate::headless::Headless;
    use crate::script::Step;

    #[test]
    fn package_name_errors_wait_for_submit_and_search_never_creates_a_package() {
        use crate::script::Button;
        use crate::ui::kit::audit;
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1000.0, 800.0], 1.0) else { return };
        let t = crate::app::map_cards_tests::Temp::new("new-package-duplicate");
        let mut app = crate::App::new();
        app.set_data_root(t.0.join("data"));
        crate::app::package_doc::new(&app.data_root(), "review", "Review").unwrap();
        app.packages_changed();
        app.edits.open_picker();
        h.capture(&mut app, 3).unwrap();
        h.step(&mut app, &Step::Type("Review".into())).unwrap();
        h.step(&mut app, &Step::Wait(2)).unwrap();
        assert_eq!(app.edits.picker.as_ref().unwrap().new_name, "Review");
        assert!(audit::forms().errors.is_empty());
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Enter, 1)).unwrap();
        h.step(&mut app, &Step::Wait(2)).unwrap();
        assert!(audit::forms().errors.iter().any(|why| why == "There is a package called that already"));
        h.step(&mut app, &Step::Click("##edit-target-find".into(), Button::Left)).unwrap();
        h.step(&mut app, &Step::Type("missing".into())).unwrap();
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Enter, 1)).unwrap();
        let picker = app.edits.picker.as_ref().unwrap();
        assert_eq!(picker.new_name, "Review");
        assert!(!picker.creating && picker.selected.is_none());
        assert!(picker.refusal(&app).is_some());
        assert!(audit::forms().errors.is_empty());
    }

    #[test]
    fn bring_and_package_picker_fit_both_themes_without_initial_errors() {
        use crate::theme::{self, Theme};
        use crate::ui::kit::audit;
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let t = crate::app::map_cards_tests::Temp::new("bring-layout");
        for palette in [Theme::Dark, Theme::Light] {
            let _shot = theme::photograph(palette);
            for width in [1000.0, 1440.0] {
                let size = [width, 800.0];
                let Ok(mut h) = Headless::new(size, 1.0) else { return };
                let mut app = crate::App::new();
                app.set_data_root(t.0.join("data"));
                let mut draw = |app: &mut crate::App, popup: &str| {
                    for _ in 0..4 {
                        h.frame(app, 1.0 / 60.0).unwrap();
                    }
                    let audit = audit::forms();
                    audit.assert_aligned();
                    let issues: Vec<_> = crate::layout_check::check(&h.scene.items, &h.scene.windows, size)
                        .into_iter().chain(crate::layout_check::check_items(&h.scene.items, &h.scene.windows))
                        .filter(|f| f.window.contains(popup))
                        .collect();
                    assert!(issues.is_empty(), "{palette:?} {width} {issues:?}");
                    audit
                };
                for copy in [false, true] {
                    app.patch_state.ask_bring(r"jpt!:invented\test", copy, None);
                    let audit = draw(&mut app, "###bring-dialog");
                    let field = if copy { "New tag path" } else { "Take it from" };
                    for label in ["Tag", field, "Saves to", "Count"] {
                        let (_, _, _, expected, actual) = audit.rows.iter().find(|r| r.1 == label).unwrap();
                        assert!((actual[1] - expected[1]).abs() <= 1.0, "{label}: {audit:?}");
                    }
                }
                app.patch_state.bring = None;
                app.edits.open_picker();
                draw(&mut app, "###edit-target");
                assert!(h.scene.find("##edit-target-find").is_ok());
                assert!(h.scene.find("##edit-target-name").is_ok());
            }
        }
    }

    /// New package's name takes the keyboard as the picker opens, and
    /// Enter creates the package and sends edits there.
    #[test]
    fn new_package_takes_typing_at_once_and_creates_on_enter() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1280.0, 900.0], 1.0) else {
            return;
        };
        let t = crate::app::map_cards_tests::Temp::new("new-package-enter");
        let mut app = crate::App::new();
        app.set_data_root(t.0.join("data"));
        app.edits.open_picker();
        h.capture(&mut app, 3).unwrap();
        h.step(&mut app, &Step::Type("My day".into())).unwrap();
        assert_eq!(app.edits.picker.as_ref().map(|p| p.new_name.as_str()), Some("My day"));
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Enter, 1)).unwrap();
        h.capture(&mut app, 2).unwrap();
        assert!(app.edits.picker.is_none(), "Enter made the package");
        assert_eq!(app.edit_target().as_deref(), Some("my-day"));
    }

    /// File > Open package lists the local packages with no scenario open,
    /// and Open opens the selected package's document, as search does.
    #[test]
    fn open_package_lists_local_packages_without_a_scenario() {
        use crate::script::Button;
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1280.0, 900.0], 1.0) else {
            return;
        };
        let t = crate::app::map_cards_tests::Temp::new("open-local-package");
        let mut app = crate::App::new();
        app.set_data_root(t.0.join("data"));
        crate::app::package_doc::new(&app.data_root(), "review", "Review").unwrap();
        app.packages_changed();
        let _ = app.dialog_set("open-package", true, &serde_json::Value::Null, true);
        h.capture(&mut app, 3).unwrap();
        h.step(&mut app, &Step::Click("Review###open-local-package-review".into(), Button::Left)).unwrap();
        assert_eq!(app.package_document.id(), None, "a click only selects the row");
        h.step(&mut app, &Step::Click("###open-selection-ok".into(), Button::Left)).unwrap();
        h.capture(&mut app, 2).unwrap();
        assert_eq!(app.package_document.id(), Some("review"));
    }
}
