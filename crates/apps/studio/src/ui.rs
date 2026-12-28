//! The Dear ImGui shell (docs/apps/studio/frame.md): the rows over every
//! page and the foot under it (`shell`), the page between them (`frame`,
//! or a screen of `screens`), then the modals. Document edits go back to
//! [`App`] as [`Action`]s.

mod about;
mod bsp_summary;
pub(crate) mod kit;
/// What can be made, the first steps and what is new, for Home and the
/// guide.
mod guide;
mod screens;
pub(crate) mod picture_actions;
/// An invented history, for the tests that draw it.
#[cfg(test)]
pub(crate) use screens::history::sample as past_sample;
#[cfg(feature = "native")]
pub(crate) use screens::world_tools;
// What the first screen does not use yet, the next ones do.
#[allow(dead_code)]
mod shell;
mod chain_row;
pub(crate) mod console;
pub mod interact;
pub mod forge_variant;
pub(crate) mod forge_palette;
mod forge_thumbnails;
mod game_view;
pub mod game_window;
pub mod splash;
pub(crate) mod frame;
mod campaign_evolved;
pub(crate) mod content_rows;
mod level_assets;
mod level_editors;
mod inspect;
mod layout;
mod mesh_ask;
mod playlist_table;
mod string_ids;
mod tool_pages;

mod light_dialog;
mod rebuild;
mod restart_views;
mod restart_scroll;
mod pose;
/// The Clouds tab of a `clds` tag; `fields::rich` names it.
pub(crate) mod clouds_tab;
pub mod library;
pub mod tag_tree;
mod source_view;
mod campaign_evolved_scan;
#[cfg(feature = "native")]
pub(crate) use screens::camera_track;
mod new_tag;
mod new_map_dialog;
mod xbox_dialog;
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
mod play_as;
#[cfg(feature = "native")]
mod play_on;
mod play_setup;

mod cinematic_drafts;
/// The menu over a camera point or a mark of a cinematic in the picture.
pub(crate) use screens::cinematic::world_menu as cinematic_menu;

pub(crate) mod toast;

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
    Key, MouseButton, StyleVar, Ui, WindowFlags, WindowHoveredFlags,
};
use scenario_edit::BlockKind;

use crate::app::panel_state::{Fix, Panel};
use crate::app::playlist_live::PlaylistLiveAction;
use crate::app::shell::{Dest, Scope};
use crate::app::shortcuts::{self, Context};
use crate::app::world_tool::WorldTool;
use crate::ui::kit::tips::{self, Bound};
use crate::viewport::menus::Ask;
use crate::viewport::modal::{Axis as ModalAxis, Kind as ModalKind};
use crate::app::{Action, Answer, App, Doc, NavAction, SaveTarget, Surface};
use crate::theme::{self, Fonts, icon};
use crate::viewport::{Gpu, ViewportView};
use layout::Keys;
use screens::world::arrange;

const UNSAVED: &str = "Unsaved changes###unsaved";
const OPEN_PACKAGE: &str = "Open package###open-package";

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
    keys: Keys,
    console: console::ConsoleUi,
    /// The scope this frame draws: [`App::scope`] when the frame began.
    scope: Scope,
    /// The scope the frame before drew.
    previous_scope: Option<Scope>,
    popup_was_open: bool,
    restart_scroll: restart_scroll::Scrolls,
    light_map_sweep: light_dialog::MapSweep,
    /// What the narrow strip's More list asked to open (drawn next frame).
    more_asked: toolbar::Asked,
    /// The Library's list of pieces (`screens::world::pieces`).
    pieces: screens::world::pieces::Pieces,
    /// The menus are the system menu bar's, not the window's (macOS).
    native_menu: bool,
    /// What each item of the system menu runs, by tag (`native_menu`).
    native_entries: Vec<native_menu::Entry>,
    /// The system menu's picks for the frame under way.
    native_picks: Vec<native_menu::Pick>,
    fonts: Fonts,
    pub viewport: ViewportView,
    /// The pointer is over the World's picture, whether or not there is one
    /// to draw.
    over_level: bool,
    show_open_package: bool,
    palette: palette::PaletteUi,
    /// A shell.panel destination: the window to focus, with the frames
    /// left to ask.
    want_panel: Option<(String, u8)>,
    /// The menu a serve capture asked to see open, by its title.
    pub(crate) want_menu: Option<&'static str>,
    /// A drawer tab asked for from outside the frame (a state's fix).
    show_drawer: Option<crate::app::frame::Drawer>,
    /// The dock's drag and what it last saw (`ui::frame::docking`).
    dock_ui: frame::docking::DockUi,
    hint: Option<String>,
    /// The Outliner header's map facts, by level and world revision.
    map_facts: Option<(String, u64, Option<crate::app::MapFacts>)>,
    /// The trigger volume the Scene tab last brought into view.
    volume_shown: [Option<usize>; 2],
    /// The placement the Hierarchy last brought into view.
    placement_shown: [Option<(scenario_edit::BlockKind, usize)>; 2],
    /// The Outliner's tree (`[1]`) and Find placements' (`[0]`): open
    /// groups, the arrow keys' row, the Properties split.
    outline: [outliner::tree::TreeState; 2],
    /// The Outliner's Level details fold is open.
    outline_details: bool,
    /// The block-out brush the Outline last opened its kind for.
    blockout_shown: [Option<String>; 2],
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
    /// The Review panel's state.
    pub review: review::ReviewUi,
    /// The map grid's pictures.
    pub map_list: map_list::MapListUi,
    /// Rebuild game's Compare (`ui::rebuild`).
    rebuild: rebuild::RebuildUi,
    /// The Open level picker's search and group.
    level_picker: chain_row::LevelPicker,
    /// The Sound window over the Tags tool's selected `snd!`.
    sound: sound::SoundUi,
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
}

impl Studio {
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
    #[cfg(test)]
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

    /// The notice of the held commands: a small window over the middle of
    /// the work area with the step they are on.
    /// Background reads leave the workspace alone. The footer owns Cancel.
    fn busy_notice(&mut self, ui: &Ui) {
        let Some(held) = &mut self.held else { return };
        held.shown = true;
        let step = &held.step;
        let vp = ui.main_viewport();
        let (pos, size) = (vp.work_pos(), vp.work_size());
        let flags = WindowFlags::NO_DECORATION
            | WindowFlags::NO_MOVE
            | WindowFlags::NO_DOCKING
            | WindowFlags::NO_SAVED_SETTINGS
            | WindowFlags::NO_NAV_FOCUS
            | WindowFlags::ALWAYS_AUTO_RESIZE;
        crate::ui::kit::anchored::anchored_window(ui, "##studio-busy", crate::ui::kit::anchored::Host { pos, size }, crate::ui::kit::anchored::Anchor::Centre, [0.0, 0.0], flags)
            .build(|| states::loading_step(ui, step));
    }

    /// Run a state's button (`app::panel_state::Fix`).
    fn run_fix(&mut self, ui: &Ui, app: &App, fix: Fix, actions: &mut Vec<Action>) {
        use crate::play::need::{self, Need};
        use crate::play::pair::Request;
        match fix {
            Fix::OpenSource => self.open_source_dialog(actions),
            Fix::OpenFolder => self.open_folder_dialog(actions),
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
        let keys = Keys::new();
        Self {
            keys,
            console: Default::default(),
            scope: Scope::Project,
            previous_scope: None,
            popup_was_open: false,
            restart_scroll: Default::default(),
            light_map_sweep: None,
            more_asked: toolbar::Asked::default(),
            pieces: Default::default(),
            native_menu: false,
            native_entries: Vec::new(),
            native_picks: Vec::new(),
            fonts,
            viewport: ViewportView::new(),
            over_level: false,
            show_open_package: false,
            palette: Default::default(),
            want_panel: None,
            want_menu: None,
            show_drawer: None,
            dock_ui: Default::default(),
            hint: None,
            map_facts: None,
            volume_shown: [None, None],
            placement_shown: [None, None],
            outline: Default::default(),
            string_ids: Default::default(),
            outline_details: false,
            blockout_shown: [None, None],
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
            review: review::ReviewUi::default(),
            map_list: map_list::MapListUi::default(),
            rebuild: Default::default(),
            level_picker: Default::default(),
            sound: sound::SoundUi::default(),
            lips_face: screens::lips::Portrait::default(),
            music: music::MusicUi::default(),
            pose: pose::PoseUi::default(),
            forge_variant: Default::default(),
            forge_palette: Default::default(),
            shell: shell::Shell::new(),
            chrome: Default::default(),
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
        if app.audition.is_playing() {
            return Some("sound");
        }
        if app.audition.is_reading() {
            return Some("sound-read");
        }
        if app.workspace.progress().is_some() {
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
        app.poll_structures();
        app.poll_cards();
        app.poll_live();
        app.poll_voice_batch();
        app.poll_mixes();
        app.poll_new_lines();
        app.poll_assistant();
        app.poll_bot_nav();
        app.poll_light_probe();
        app.poll_ground();
        app.poll_disc_values();
        app.poll_workspace();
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
        // What the frame before held back behind its notice.
        self.run_held(app);
        // A level read on its worker, made the open level once it is in.
        app.poll_loads();
        app.poll_new_map();
        app.poll_sharing();
        app.poll_xbox();
        app.poll_structures();
        app.poll_cards();
        app.poll_live();
        app.poll_voice_batch();
        app.poll_mixes();
        app.poll_new_lines();
        app.poll_assistant();
        app.poll_bot_nav();
        app.poll_light_probe();
        app.poll_ground();
        app.poll_disc_values();
        // The workspace's background extraction, before the status bar
        // reads its progress.
        app.poll_workspace();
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
        // The About photo, uploaded once a widget shows it (`ui::about`).
        about::upload(gpu, &mut self.map_list);
        // The kit's icons, once.
        kit::icon::upload(gpu, &mut self.map_list);
        kit::art::upload(gpu, &mut self.map_list);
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
            self.save_map_dialog(app, &mut actions);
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
            || self.palette.is_open(ui) || self.console.keyboard_active() || self.viewport.modal_active();
        self.shortcuts(ui, app, &mut actions);
        // The add and pie menus and the More lists a key opened, at the cursor.
        viewport_menus::draw(ui, app, &mut self.viewport, &mut actions);
        if app.rules_view.focus_owner != "editor" && !self.palette.is_open(ui) && !self.console.keyboard_active() {
            self.play.shortcuts(ui, app);
        }
        if self.native_menu {
            let _t = span("ui.menu");
            self.native_menu_frame(ui, app, &mut actions);
        }
        interact::files_overlay(ui, app.frame.assistant.keys, screens::maker::takes_references(app));
        // The game asked to the front: Here shows the game's picture.
        if std::mem::take(&mut app.preview.focus_game) {
            self.play.focus_level_game(app);
        }
        // What the pointer was on last frame, before the bar and the strip
        // clear it: an open peek closes when it moves to another row.
        app.frame.hovered_before = app.frame.hovered.clone();
        let bar_span = span("ui.bar");
        let top = self.chrome(ui, app, gpu, &mut actions);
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
        self.review_focus(app);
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
        self.frame_body(ui, app, gpu, top, &mut actions);
        self.previous_scope = Some(scope);
        // Make's script runs tick with its page shut; the tools draw on
        // their pages (`tool_pages`).
        screens::maker::tick(app);
        self.modals(ui, app, &mut actions);
        about::window(ui, app, &self.fonts);
        rebuild::compare(ui, app, &mut self.rebuild, gpu);
        self.popup_was_open = ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP);
        if scope_changed || !actions.is_empty()
            || ui.is_mouse_clicked(MouseButton::Left) || self.palette.is_open(ui)
        {
            self.want_panel = None;
        }
        if let Some((name, tries)) = self.want_panel.take() {
            ui.set_window_focus(Some(&name));
            if tries > 1 {
                self.want_panel = Some((name, tries - 1));
            }
        }
        self.palette.draw(ui, app, api, gpu, &mut self.map_list);
        if let Some(address) = self.palette.take_reveal().or_else(shell::tab_menu::take_reveal) {
            frame::open_in_tags(app, &mut self.library, &address);
        }
        toast::draw(ui);
        self.busy_notice(ui);
        kit::end_frame(ui);
        // Finish the square edges of popups and tooltips.
        crate::ui::kit::popup_anchor::paint_edges();
        // The text field being typed in keeps one steady outline.
        crate::ui::kit::focus::active_field_ring();
        // A popup or tooltip that opened fades in; then, while any
        // transition is still under way, the next frame is drawn at full
        // rate, and a settled window idles (docs/apps/studio/design-standards.md,
        // "Motion").
        crate::ui::kit::popup_anchor::fade();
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
        self.busy = self.moving(app, own);
        self.restart_scroll_end(app);
    }

    /// A `shell.panel` destination (or a command pane's): the drawer tab, the
    /// bench or the floating window that holds it.
    fn command_panel(&mut self, app: &mut App) {
        use crate::app::frame::Drawer;
        let Some(id) = app.command_panel.take() else {
            return;
        };
        let bare = id.rsplit_once('-').map_or(id.as_str(), |(_, b)| b).to_owned();
        let drawer = match bare.as_str() {
            "patches" => Some(Drawer::Patches),
            "jobs" => Some(Drawer::Jobs),
            "problems" => Some(Drawer::Problems),
            "review" => Some(Drawer::Review),
            "log" | "console" => Some(Drawer::Console),
            _ => None,
        };
        if let Some(d) = drawer {
            if bare == "log" {
                self.console.open_log();
            }
            app.frame.drawer = Some(d);
            return;
        }
        match bare.as_str() {
            "generate" => app.new_asset.form.open = true,
            "browser" | "library" => frame::show_repository(app),
            // The conversions are on the Games page, not in a drawer tab.
            "imports" => app.imports_show(true, None),
            "assistant" => app.frame.assistant.front = true,
            "game" | "viewport" => {
                self.play.focus_level_game(app);
                app.frame.chain.restore(None);
            }
            "packages" => {
                let target = app.write_target_name();
                frame::open(app, crate::app::graph::Address::Other { kind: "pkg".into(), rest: target });
            }
            _ => self.want_panel = Some((format!("###{id}"), 6)),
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
        if let Some(context) = screens::captures::context(app) {
            return context;
        }
        if let Some(context) = screens::changes::context(app) {
            return context;
        }
        if screens::maker::has_keys(app) {
            return Context::Maker;
        }
        if screens::history::has_keys(app) {
            return Context::History;
        }
        if screens::versions::has_keys(app) {
            return Context::Versions;
        }
        if screens::playlists::has_keys(app) {
            return Context::Playlists;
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
        if screens::picture::has_keys(app) {
            return Context::Picture;
        }
        if screens::fonts::has_keys(app) {
            return Context::Fonts;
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
                    C::Delete if app.session.selected().is_some() || app.session.selected_stood().is_some() => Some(Action::Delete),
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
        let mut context = self.key_context(app, ui.frame_count());
        interact::set_context(context);
        // The Edit menu's placement edits read this too
        // (`App::placement_edit_refusal`).
        app.frame.placement_keys = context.within(Context::Viewport) || context == Context::Outliner;
        // A grab, rotate or scale has every key until it is kept or
        // cancelled (`viewport::modal`).
        if self.viewport.modal_active() {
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
        // Mouse buttons 4 and 5: Back and Forward through what the Bench
        // showed (`frame::step`), as the tag head's two buttons. Not under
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
            // A text field has the keys but the command pane's.
            if typing && command != C::CommandBar {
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
                        && !ui.is_popup_open(OPEN_PACKAGE)
                    {
                        self.palette.open();
                        return;
                    }
                }
                C::CheatSheet => interact::toggle_sheet(app),
                C::OpenSource => self.open_source_dialog(actions),
                C::Save => {
                    // The page in front's save, as File > Save runs it
                    // (`App::save_action`): never a document behind it.
                    // AppKit owns Cmd+S for the disposable model, including
                    // while a native Inspector control has the keyboard.
                    let rules_menu = app.rules_view.enabled
                        && self.native_menu
                        && app.visible_doc() == Some(crate::app::Doc::Rules);
                    if app.pose_in_front() {
                        // The pose is kept: its name takes the keys.
                        app.pose.asked = Some(crate::app::pose::RigPane::Poses);
                        app.pose.save_asked = true;
                    } else if !rules_menu {
                        match app.save_action() {
                            Ok(action) => actions.push(action),
                            Err(why) => app.info(why),
                        }
                    }
                }
                C::ExportMap => self.save_map_dialog(app, actions),
                C::Quit => actions.push(Action::Quit),
                C::Undo => actions.push(Action::Undo),
                C::Redo => actions.push(Action::Redo),
                // Home (Go > Home), as the menu row does.
                C::Home => actions.push(Action::ShowHome),
                C::PreviewInGame => actions.push(Action::PreviewInGame(None)),
                C::LightLens => {
                    if map {
                        app.dispatch(Action::OpenSky);
                    }
                }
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
                    interact::find(interact::find_target(match app.surface() {
                        Surface::Tags => Panel::TagData,
                        Surface::Scripts => Panel::Scripts,
                        _ if map => Panel::Outliner,
                        _ => Panel::Page,
                    }));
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
                C::Take(_) if app.front_page() != crate::app::shell::Page::World => {}
                C::Take(tool) => arrange::key(ui, app, &mut self.viewport, tool, ui.time()),
                C::Along(_) if app.front_page() != crate::app::shell::Page::World => {}
                // X, Y and Z keep a move or a try to an axis (viewport/bsp_whole.rs).
                C::Along(_) if self.viewport.tools.under_way() || app.desk().whole_trying().is_some() => {}
                C::Along(axis) => {
                    match arrange::run_of(app.world_tool()).filter(|_| app.session.selected_transform().is_some()) {
                        Some(kind) => self.viewport.begin_modal(ui, app, kind, Some(ModalAxis::ALL[usize::from(axis)])),
                        None if axis == 2 => actions.push(app.other_light()),
                        None => {}
                    }
                }
                C::LocalAxes => self.viewport.local = !self.viewport.local,
                C::Frame => actions.push(Action::FocusSelected),
                C::FrameAll => actions.push(Action::FrameAll),
                C::AddMenu => {
                    if map && app.session.is_open() {
                        self.viewport.ask_menu(app, Ask::Add, io.mouse_pos());
                    }
                }
                // Shift+D: the copies are made at once (their own undo
                // step) and grabbed; a cancel takes them away.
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
                C::Tool(id) => {
                    if map {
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
        // Edit mode has the keys: the Blender preset on the open mesh
        // (docs/tools/mesh-edit/modeling.md, "Keys").
        let mut asked = Vec::new();
        let taken = self.viewport.mesh_keys(ui, &app.desk(), &mut asked);
        actions.extend(crate::viewport::action::queued(asked));
        if taken {
            return;
        }
        // The whole BSP has them while it is open (viewport/bsp_whole.rs).
        let hovered = self.viewport.hovered();
        let mut asked = Vec::new();
        let taken = !self.viewport.looking() && self.viewport.tools.whole.keys(ui, &app.desk(), hovered, &mut asked);
        actions.extend(crate::viewport::action::queued(asked));
        if taken {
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
                Context::Cinematic | Context::Skybox | Context::Sound | Context::Voice | Context::Clip | Context::Lips | Context::Picture | Context::Fonts | Context::Fog
            )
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
        if let Some(p) = crate::ui::file_dialog::FileDialog::new()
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
        crate::ui::file_dialog::FileDialog::new()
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
            actions.push(Action::ExportMap(p));
        }
    }

    /// The placement list: the Outliner's tree (`hierarchy`, drawn in the
    /// pane `scenario_panel` gives it) or the World's Find placements
    /// popup, with its filter, commands and pane of its own.
    fn placement_picker(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>, hierarchy: bool) {
        if !hierarchy {
            interact::panel(ui, interact::Panel::Outliner);
            crate::ui::kit::words::group_header(ui, "Find placements");
        }
        if ui.is_window_hovered_with_flags(WindowHoveredFlags::CHILD_WINDOWS) && map_is_visible(app) {
            self.hint = Some("Click to select · Cmd toggles · Shift selects a range · arrows move".into());
        }
        let slot = usize::from(hierarchy);
        if let Some(view) = app.halo1_view() {
            let state = &mut self.outline[slot];
            if hierarchy {
                halo1_outliner(ui, app, view, actions, state, true);
            } else {
                crate::ui::kit::pane::window::body(ui, "##h1-outliner-body", || halo1_outliner(ui, &*app, view, actions, state, false));
            }
            return;
        }
        if hierarchy {
            self.placement_tree(ui, app, actions, true);
            return;
        }
        if !states::panel(ui, app, Panel::Scene) {
            return;
        }
        placement_filter(ui, app);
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
        kit::bar::action_group(ui, |row| {
            let duplicate = row.action_off(&format!("{} Duplicate", icon::COPY), "outline-duplicate", add);
            if tips::told_key(ui, duplicate, "Adds a copy of each selected placement beside it", Bound::Shell(shortcuts::Command::Duplicate)) {
                actions.push(Action::Duplicate);
            }
            let delete = row.action_off(&format!("{} Delete", icon::TRASH), "outline-delete", remove);
            if tips::told_key(ui, delete, "Takes the selected placements out of the map", Bound::Shell(shortcuts::Command::Delete)) {
                actions.push(Action::Delete);
            }
            if many {
                let selected = format!("{} selected", app.session.selection().len());
                row.item(ui.calc_text_size(&selected)[0], |ui| words::muted(ui, selected));
            }
        });
        ui.separator();
        areas::picker(ui, app, "outliner", actions);
        tips::told(ui, crate::ui::kit::button::flip_setting(ui, "Show empty kinds", "outline-show-empty", &mut self.outline_empty), "Lists the kinds of placement that this map has none of");
        crate::ui::kit::pane::window::body(ui, "##outliner-body", || self.placement_tree(ui, app, actions, false));
    }

    /// The tree of the scenario's placements, volumes, block-out brushes
    /// and AI labels (docs/apps/studio/frame.md, "The Level pane"), drawn
    /// into the current pane: a group a kind, one tag placed many times
    /// folded under one row, each row the kind's glyph, the name and the
    /// tag faint at the right.
    fn placement_tree(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>, hierarchy: bool) {
        use crate::viewport::ListRow;
        use outliner::tree::{self, Eye, Hit};
        use scenario_edit::layers::LayerId;
        use scenario_edit::volumes::VolumeKind;
        let slot = usize::from(hierarchy);
        let show_empty = self.outline_empty;
        let filter = app.filter.trim().to_owned();
        let ground_state = app.ground_state();
        let sel = app.session.selected();
        let io = ui.io();
        let (toggle, range) = (io.key_ctrl() || io.key_super(), io.key_shift());
        // A selection made elsewhere (the World, a search) is brought into
        // view once: its group and fold open, its row scrolled to.
        let reveal = {
            let fresh = sel.is_some() && sel != self.placement_shown[slot];
            self.placement_shown[slot] = sel;
            sel.filter(|_| fresh)
        };
        let vsel = app.session.selected_volume();
        let vreveal = vsel.is_some() && vsel != self.volume_shown[slot];
        self.volume_shown[slot] = vsel;
        let bsel = app.blockout.selected.clone();
        let breveal = bsel.is_some() && bsel != self.blockout_shown[slot];
        self.blockout_shown[slot] = bsel.clone();
        let state = &mut self.outline[slot];
        state.set_filter(&filter);
        let session = &app.session;
        let Some(scenario) = session.scenario() else {
            return;
        };
        let tag_of = |kind: BlockKind, i: usize| scenario.object_tag(kind, i).filter(|r| !r.is_none());
        let named = |kind: BlockKind, i: usize| crate::app::tag_api::placement_name(scenario, kind, i).is_some();
        if let Some((kind, i)) = reveal {
            state.reveal(&format!("block-{kind:?}"));
            if let Some(r) = tag_of(kind, i) {
                state.reveal(&format!("fold-{kind:?}-{}", r.id.0));
            }
        }
        if vreveal {
            state.reveal("block-volumes");
        }
        if breveal {
            state.reveal("block-blockout");
            let group = app.blockout.doc().and_then(|doc| {
                doc.brushes.iter().find(|br| Some(br.id.as_str()) == bsel.as_deref()).and_then(|br| br.group.clone())
            });
            if let Some(g) = group {
                state.reveal(&format!("block-group-{g}"));
            }
        }
        if hierarchy && let Some(b) = scenario.blocks.iter().find(|b| !b.is_empty()) {
            state.seed(&format!("block-{:?}", b.def.kind));
        }
        let issues = issue_marks::issues(app);
        let mut b = tree::Build::new(state);
        for block in &scenario.blocks {
            let kind = block.def.kind;
            let shown: Vec<usize> = (0..block.len())
                .filter(|&i| outliner::placement_matches(&filter, scenario, kind, i))
                .collect();
            if !filter.is_empty() && shown.is_empty() {
                continue;
            }
            // A kind with nothing placed is listed only on ask.
            if block.is_empty() && !show_empty {
                continue;
            }
            let count = if filter.is_empty() {
                crate::ui::kit::words::thousands(block.len())
            } else {
                format!("{} of {}", shown.len(), block.len())
            };
            let glyph = theme::type_glyph::placement(kind);
            let eye = Some((Eye::Block(kind), app.layers.placement(kind)));
            if !b.group(format!("block-{kind:?}"), glyph, block.def.label, count, eye) {
                continue;
            }
            // A placement row: the script name, else its type dim with its
            // index; the tag faint at the right, the whole path on hover.
            // Under a fold, the rows are their indices.
            let item = |b: &mut tree::Build<'_>, i: usize, in_fold: bool| {
                let (ty, team) = outliner::instance_columns(scenario, kind, i);
                let ty = (ty != "—").then_some(ty);
                let name = crate::app::tag_api::placement_name(scenario, kind, i);
                let (mut title, meta, mut ink) = match (name, in_fold) {
                    (_, true) => (format!("#{i}"), String::new(), theme::DIM),
                    (Some(n), _) => (n.to_owned(), ty.clone().filter(|t| t.as_str() != n).unwrap_or_default(), theme::TEXT),
                    (None, _) => (ty.clone().unwrap_or_else(|| block.def.label.to_owned()), format!("#{i}"), theme::DIM),
                };
                if let Some((mark, tone)) = issue_marks::of_row(issues.placement_row(kind, i)) {
                    title = format!("{title}  [{mark}]");
                    ink = tone;
                }
                let mut tip = vec![match (name, &ty) {
                    (Some(n), _) => format!("{n} #{i}"),
                    (None, Some(t)) => format!("{t} #{i}"),
                    (None, None) => format!("{} #{i}", block.def.label),
                }];
                tip.extend(tag_of(kind, i).and_then(|r| scenario.tag_name(r.id)).map(str::to_owned));
                if team != "—" {
                    tip.push(format!("Team {team}"));
                }
                let glyph = (!in_fold).then_some(glyph);
                b.row(format!("{kind:?}-{i}"), glyph, title, meta, tip.join("\n"), if in_fold { 2 } else { 1 }, session.is_selected((kind, i)), ink, Hit::Placement(kind, i));
            };
            // Unnamed placements of one tag fold under one row
            // ("cooke_cutter_1x1 ×11"); a named one keeps its row.
            let folds = outliner::folds(&shown, |i| tag_of(kind, i).filter(|_| !named(kind, i)).map(|r| r.id));
            for (id, rows) in folds {
                let (Some(id), [_, _, ..]) = (id, rows.as_slice()) else {
                    for &i in &rows {
                        item(&mut b, i, false);
                    }
                    continue;
                };
                let all: Vec<_> = rows.iter().map(|&i| (kind, i)).collect();
                let path = scenario.tag_name(id).unwrap_or("?");
                let leaf = crate::app::tag_api::path_leaf(path).unwrap_or(path);
                let selected = all.iter().all(|e| session.is_selected(*e));
                let open = b.fold(format!("fold-{kind:?}-{}", id.0), glyph, leaf, format!("\u{d7}{}", rows.len()), 1, selected, Hit::Fold(all));
                if open {
                    for &i in &rows {
                        item(&mut b, i, true);
                    }
                }
            }
        }
        // Volumes.
        if let Some(volumes) = session.volumes() {
            let total = volumes.triggers.len();
            let shown: Vec<usize> = (0..total)
                .filter(|&i| outliner::matches(&filter, "Volumes", &volumes.caption(i), i))
                .collect();
            if (filter.is_empty() || !shown.is_empty()) && (total > 0 || show_empty || vreveal) {
                let count = if filter.is_empty() { total.to_string() } else { format!("{} of {total}", shown.len()) };
                let on = VolumeKind::ALL.into_iter().any(|k| app.layers.visible(LayerId::Volume(k)));
                if b.group("block-volumes".into(), (icon::BOX, theme::DIM), "Volumes", count, Some((Eye::Volumes, on))) {
                    for i in shown {
                        b.row(format!("volume-{i}"), Some((icon::BOX, theme::DIM)), volumes.caption(i), String::new(), String::new(), 1, vsel == Some(i), theme::TEXT, Hit::Volume(i));
                    }
                }
            }
        }
        // Block-out brushes, while the mode is on.
        if let Some(doc) = app.blockout.doc().filter(|_| app.blockout.on) {
            let rows = blockout::shown(&app.blockout, &filter);
            if filter.is_empty() || !rows.is_empty() {
                let total = doc.brushes.len();
                let count = if filter.is_empty() { total.to_string() } else { format!("{} of {total}", rows.len()) };
                let on = app.layers.visible(LayerId::Blockout);
                if b.group("block-blockout".into(), (icon::BOX, theme::DIM), "Block-out", count, Some((Eye::Blockout, on))) {
                    let brush = |b: &mut tree::Build<'_>, i: usize, depth: u8| {
                        let br = &doc.brushes[i];
                        let size = format!("{}\u{d7}{}\u{d7}{} u", br.size[0], br.size[1], br.size[2]);
                        b.row(format!("brush-{}", br.id), Some((icon::BOX, theme::DIM)), br.id.clone(), size, String::new(), depth, bsel.as_deref() == Some(br.id.as_str()), theme::TEXT, Hit::Brush(br.id.clone()));
                    };
                    let (alone, grouped) = blockout::split_groups(doc, &rows);
                    for i in alone {
                        brush(&mut b, i, 1);
                    }
                    for (name, members) in grouped {
                        let holds = bsel.as_deref().is_some_and(|s| members.iter().any(|&i| doc.brushes[i].id == s));
                        let first = doc.brushes[members[0]].id.clone();
                        if b.fold(format!("block-group-{name}"), (icon::BOXES, theme::DIM), &name, members.len().to_string(), 1, holds, Hit::BrushGroup(first)) {
                            for i in members {
                                brush(&mut b, i, 2);
                            }
                        }
                    }
                }
            }
        }
        // AI and objectives (docs/formats/rules/game-types-without-carriers.md,
        // "In Studio"): Build AI ground, then each label kind with a row to
        // place one and the placed ones.
        let labels = scenario.flag_labels();
        let kinds: Vec<scenario_edit::LabelKind> = scenario_edit::LabelKind::ALL
            .into_iter()
            .filter(|k| outliner::matches(&filter, "AI and objectives", k.title(), 0))
            .collect();
        let building = ground_state == crate::app::ground::GroundState::Building;
        if (filter.is_empty() || !kinds.is_empty()) && (!labels.is_empty() || show_empty)
            && b.group("block-ground".into(), (icon::FLAG, theme::DIM), "AI and objectives", labels.len().to_string(), None)
        {
            let ground = match ground_state {
                crate::app::ground::GroundState::NoMap => "No scenario",
                crate::app::ground::GroundState::Never => "Not built",
                crate::app::ground::GroundState::Building => "Building\u{2026}",
                crate::app::ground::GroundState::Current => "Built",
                crate::app::ground::GroundState::Stale(_) => "Stale: build again",
                crate::app::ground::GroundState::Failed => "The build failed: see the log",
            };
            let ink = if building { theme::FAINT } else { theme::TEXT };
            b.row("build-ground".into(), Some((icon::FLAG, theme::ACCENT)), "Build AI ground".into(), ground.into(), String::new(), 1, false, ink, Hit::BuildGround);
            let flags = BlockKind::NetgameFlags;
            for kind in kinds {
                let mine: Vec<usize> = labels.iter().filter(|(_, l)| l.kind == kind).map(|(i, _)| *i).collect();
                if !b.fold(format!("ground-{}", kind.text()), (icon::FLAG, theme::DIM), kind.title(), mine.len().to_string(), 1, false, Hit::Group) {
                    continue;
                }
                b.row(format!("place-{}", kind.text()), Some((icon::PLUS, theme::DIM)), "Place new with the mouse".into(), String::new(), String::new(), 2, false, theme::DIM, Hit::PlaceLabel(kind));
                for i in mine {
                    let name = match scenario.flag_label(i) {
                        Some(l) if l.kind.has_phase() => format!("{} {i}, phase {}", kind.text(), l.phase),
                        _ => format!("{} {i}", kind.text()),
                    };
                    b.row(format!("label-{i}"), None, name, String::new(), String::new(), 2, session.is_selected((flags, i)), theme::TEXT, Hit::Label(i));
                }
            }
        }
        let lines = b.lines;
        if lines.is_empty() {
            if filter.is_empty() {
                words::muted(ui, "No placements");
            } else {
                words::muted(ui, format!("Nothing is named or tagged \u{201c}{filter}\u{201d}"));
            }
            return;
        }
        let reveal_at = lines.iter().position(|l| match l.hit {
            Hit::Placement(k, i) => reveal == Some((k, i)),
            Hit::Volume(v) => vreveal && vsel == Some(v),
            Hit::Brush(ref id) => breveal && bsel.as_deref() == Some(id.as_str()),
            _ => false,
        });
        let mut place = None;
        let selection = session.selection();
        let out = tree::draw(ui, state, &lines, reveal_at, Some(&selection), |line, _hit| {
            match (&line.hit, line.eye) {
                (Hit::Group, Some((Eye::Block(kind), _))) => {
                    if let Some(_p) = crate::ui::kit::popup_anchor::context_menu(ui, &format!("outline-block-{kind:?}")) {
                        place = entry_menu(ui, session, kind, None, actions).or(place);
                    }
                }
                (Hit::Group, Some((Eye::Volumes, _))) => {
                    if let Some(_p) = crate::ui::kit::popup_anchor::context_menu(ui, "outline-volumes") {
                        volume_menu(ui, session, actions);
                    }
                }
                (&Hit::Placement(kind, i), _) => {
                    // A row drags (the whole selection when it is part of
                    // it) and takes a row of its block, which moves there,
                    // with the reason when it cannot.
                    interact::drag_source(ui, &line.title, || {
                        let all = session.selection();
                        crate::app::interact::Payload::Placements(
                            if all.len() > 1 && all.contains(&(kind, i)) { all } else { vec![(kind, i)] },
                        )
                    });
                    let dropped = interact::drop_target(
                        ui,
                        |p| {
                            matches!(p, crate::app::interact::Payload::Placements(_))
                                .then_some(crate::app::interact::Target::Placement(kind, i))
                        },
                        |p, t| app.drop_check(p, t),
                    );
                    actions.extend(dropped);
                    if let Some(_p) = crate::ui::kit::popup_anchor::context_menu(ui, &format!("outline-row-{kind:?}-{i}")) {
                        place = entry_menu(ui, session, kind, Some(i), actions).or(place);
                    }
                }
                _ => {}
            }
        });
        // The open kind whose row was picked last: its marks draw in the
        // World (`ViewportView::list`).
        let listed = lines.iter().find(|l| state.is_picked(&l.key)).and_then(|l| match l.eye {
            Some((Eye::Block(kind), _)) => Some(ListRow::Kind(kind)),
            Some((Eye::Volumes, _)) => Some(ListRow::Volumes),
            // AI and objectives' labels are netgame flags.
            _ => (l.key == "block-ground").then_some(ListRow::Kind(BlockKind::NetgameFlags)),
        });
        self.viewport.list(slot, listed, ui.frame_count());
        if let Some(picked) = out.swept.filter(|picked| *picked != selection) {
            self.placement_shown[slot] = picked.first().copied();
            actions.push(Action::SelectMany(picked));
        }
        let mut brush_pick = None;
        let mut label_place = None;
        let by_key = out.clicked.is_none();
        if let Some(at) = out.clicked.or(out.moved) {
            match &lines[at].hit {
                &Hit::Placement(kind, i) if by_key => actions.push(Action::Select(Some((kind, i)))),
                &Hit::Placement(kind, i) => {
                    let shown: Vec<usize> = lines
                        .iter()
                        .filter_map(|l| match l.hit {
                            Hit::Placement(k, j) if k == kind => Some(j),
                            _ => None,
                        })
                        .collect();
                    actions.push(match outliner::click((kind, i), toggle, range, sel, &shown) {
                        outliner::Click::One(e) => Action::Select(Some(e)),
                        outliner::Click::Toggle(e) => Action::ToggleSelect(e),
                        outliner::Click::Many(all) => Action::SelectMany(all),
                    });
                    if hierarchy || out.double {
                        actions.push(Action::FocusSelected);
                    }
                }
                Hit::Fold(all) if !by_key => actions.push(Action::SelectMany(all.clone())),
                &Hit::Volume(v) => {
                    actions.push(Action::SelectVolume(Some(v)));
                    if out.double {
                        actions.push(Action::FocusSelected);
                    }
                }
                Hit::Brush(id) => brush_pick = Some(id.clone()),
                Hit::BrushGroup(id) if !by_key => brush_pick = Some(id.clone()),
                &Hit::Label(i) => {
                    actions.push(Action::Select(Some((BlockKind::NetgameFlags, i))));
                    if out.double {
                        actions.push(Action::FocusSelected);
                    }
                }
                &Hit::PlaceLabel(kind) if !by_key => label_place = Some(kind),
                Hit::BuildGround if !by_key && !building => actions.push(Action::BuildGround),
                _ => {}
            }
        }
        match out.eye {
            Some(Eye::Block(kind)) => {
                let on = app.layers.placement(kind);
                if on {
                    app.layers.set(LayerId::Placement(kind), false);
                } else {
                    app.layers.unhide(kind);
                }
            }
            Some(Eye::Volumes) => {
                let on = VolumeKind::ALL.into_iter().any(|k| app.layers.visible(LayerId::Volume(k)));
                for k in VolumeKind::ALL {
                    app.layers.set(LayerId::Volume(k), !on);
                }
            }
            Some(Eye::Blockout) => {
                let on = app.layers.visible(LayerId::Blockout);
                app.layers.set(LayerId::Blockout, !on);
            }
            None => {}
        }
        if let Some(id) = brush_pick {
            app.blockout_pick(&id);
        }
        if let Some((kind, like)) = place {
            self.viewport.arm_place(kind, like);
            if !hierarchy { ui.close_current_popup(); }
        }
        if label_place.is_some() {
            self.viewport.disarm();
            self.viewport.placing_label = label_place;
            if !hierarchy { ui.close_current_popup(); }
        }
    }

    /// The Find placements list, once opened: in the rich menus' popup
    /// look, under a group label, the placement tree at a fixed size.
    fn placement_popup(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>, r: frame::Rect) {
        let popup = {
            let _style = crate::ui::kit::popup_anchor::style(ui);
            crate::ui::kit::popup_anchor::begin_popup_below(ui, "viewport-placements")
        };
        if let Some(_popup) = popup {
            if ui.is_key_pressed(Key::Escape) {
                ui.close_current_popup();
            } else {
                let size = [(r.size[0] - 24.0).clamp(240.0, 440.0), (r.size[1] * 0.65).max(130.0)];
                crate::ui::kit::menu::rich::menu_group(ui, "Find placements", size[0]);
                crate::ui::kit::pane::window::fixed(ui, "viewport-placement-picker", size, || {
                    self.placement_picker(ui, app, actions, false);
                });
            }
        }
    }

    /// Take the newest frame of the World's picture. The canvas shows the
    /// game only once it has one, and nothing else reads the ring before the
    /// Game panel draws.
    pub(super) fn take_world_picture(&mut self, app: &mut App) -> WorldPicture {
        let map_visible = map_is_visible(app);
        if let Some(picture) = app.pairing.picture.as_mut() {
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
    /// World's tools on it: the running game's; until its first frame here,
    /// and with no game, the renderer's own (docs/apps/studio/level-view.md,
    /// "Who draws"); with neither, how the launch stands or why there is no
    /// picture (`PlayUi::overlay`).
    pub(super) fn draw_world_picture(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, shown: WorldPicture, actions: &mut Vec<Action>) {
        self.over_level = ui.is_window_hovered_with_flags(WindowHoveredFlags::CHILD_WINDOWS);
        let play = &mut self.play;
        play.size_world(ui, app);
        let cancel = !self.popup_was_open
            && !ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP)
            && !app.pairing.input.captured()
            && ui.is_key_pressed(Key::Escape);
        if shown.engine {
            let [[x, y], [w, h]] = [ui.cursor_screen_pos(), ui.content_region_avail()];
            play.level_game(ui, app, gpu, &mut self.viewport, &mut self.hint, cancel, actions);
            areas::rendered_note(ui, app, [x, y, w, h]);
        } else if shown.level {
            play.level_drawn(ui, app, gpu, &mut self.viewport, &mut self.hint, cancel, actions);
        } else {
            // The footer owns the cancellable read.
            self.viewport.hide_surface();
            if map_is_visible(app) {
                let [x, y] = ui.cursor_screen_pos();
                let ([w, h], _) = game_view::pane(ui, app);
                ui.dummy([w, h]);
                play.overlay(ui, app, Some([x, y, w, h]));
                areas::rendered_note(ui, app, [x, y, w, h]);
            } else {
                // A ready panel with no level on show (a source open, no
                // level picked) draws nothing.
                states::panel(ui, app, Panel::Viewport);
            }
        }
    }

    /// The scenario's preview stays on the open map throughout a test launch.
    fn viewport_window(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        r: frame::Rect,
        actions: &mut Vec<Action>,
    ) {
        // No window padding: the picture runs to the pane's edges, and the
        // strip pads itself (12 pt in, 4 above and below its 26 pt row).
        let padding = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
        let key = self.keys.panels(Scope::Level).viewport.clone();
        frame::pinned(ui.window(&key), r, WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE)
            .build(|| {
                let _popups = crate::ui::kit::popup_anchor::padding(ui);
                ui.set_cursor_pos([theme::STRIP_INSET_X, theme::strip_inset_y()]);
                let map_visible = map_is_visible(app);
                self.play.prepare_world(app);
                let right = r.pos[0] + r.size[0] - theme::STRIP_INSET_X;
                let picker = toolbar::picker_budget(ui, right - ui.cursor_screen_pos()[0]);
                let narrow = picker.is_none();
                if narrow {
                    // What More asked for last frame: its lists open here.
                    let asked = std::mem::take(&mut self.more_asked);
                    if asked.find || app.session.is_open() && interact::find_requested(interact::Panel::Outliner) {
                        ui.open_popup("viewport-placements");
                    }
                    if asked.bsps {
                        ui.open_popup("viewport-bsps-narrow");
                    }
                    self.placement_popup(ui, app, actions, r);
                    let bsps = {
                        let _style = crate::ui::kit::popup_anchor::style(ui);
                        crate::ui::kit::popup_anchor::begin_popup_below(ui, "viewport-bsps-narrow")
                    };
                    if let Some(_popup) = bsps {
                        areas::bsp_list(ui, app, &mut self.viewport, actions);
                    }
                }
                let maps = app.session.is_open() || app.loaded_halo1().is_some();
                if let Some(label_width) = picker.filter(|_| maps) {
                    if tips::told_key(ui, crate::ui::kit::button::picker(ui, "Find placements", "find-placements"), "Searches this map's placements by name or tag and moves the view to one", Bound::Shell(shortcuts::Command::Find))
                        || app.session.is_open() && interact::find_requested(interact::Panel::Outliner)
                    {
                        crate::ui::kit::popup_anchor::open_popup_below(ui, "viewport-placements");
                    }
                    self.placement_popup(ui, app, actions, r);
                    areas::bsp_picker(ui, app, &mut self.viewport, actions, label_width);
                }
                let shown = self.take_world_picture(app);
                let viewport = &mut self.viewport;
                if map_visible {
                    let can_edit = game_view::editable(
                        app.pairing.input.captured(),
                        !shown.engine || app.pairing.view.drawn().is_some(),
                    );
                    let why = if app.pairing.input.captured() {
                        Some("Release the game's keyboard and mouse first")
                    } else if !can_edit {
                        Some("The game has no camera from ick yet: leave Player or wait for its picture")
                    } else {
                        None
                    };
                    let _off = crate::ui::kit::touch::disabled::off(ui, why);
                    // A very small manual split may need a second line.
                    // Keep its inset and the transform group intact.
                    if maps && !narrow {
                        if ui.item_rect_max()[0] + crate::ui::kit::menu::rich::menu_width(ui, "More") <= right {
                            ui.same_line();
                        } else {
                            ui.set_cursor_pos([theme::STRIP_INSET_X, ui.cursor_pos()[1]]);
                        }
                    }
                    self.more_asked = toolbar::draw(ui, app, viewport, actions, &mut self.hint, right, narrow);
                    if !app.blockout.on {
                        modeling::viewport_tools(ui, app, viewport, actions);
                    }
                }
                // The strip ends 4 pt under its row; the picture starts flush.
                let drawn = ui.cursor_pos()[1] > theme::strip_inset_y();
                let below = if drawn { ui.cursor_pos()[1] - ui.clone_style().item_spacing()[1] + theme::strip_inset_y() } else { 0.0 };
                ui.set_cursor_pos([0.0, below]);
                self.draw_world_picture(ui, app, gpu, shown, actions);
                if map_visible {
                    tool_options::footer(ui, app, &self.fonts, r);
                }
                // The cursor set under the strip must end on an item, or
                // Dear ImGui refuses the window at its end ("Code uses
                // SetCursorPos() to extend window/parent boundaries").
                crate::ui::kit::touch::settle_cursor(ui);
            });
        padding.pop();
    }

    /// An item opened from elsewhere (`review.get {open}`, the assistant's
    /// Open in Review) shows the Review tab of the drawer.
    fn review_focus(&mut self, app: &mut App) {
        if std::mem::take(&mut app.reviews.focus) {
            self.show_drawer = Some(crate::app::frame::Drawer::Review);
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

    fn modals(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        mesh_ask::draw(ui, app);
        playlist_table::draw(ui, app);
        string_ids::draw(ui, app, &mut self.string_ids, actions);
        // Unsaved changes. Its Save can ask about the playlists first.
        if app.pending().is_some()
            && app.edits.picker.is_none()
            && app.playlist_table.ask.is_none()
            && !ui.is_popup_open(UNSAVED)
        {
            ui.open_popup(UNSAVED);
        }
        if let Some(_m) = crate::ui::kit::dialog::auto_dialog(ui, UNSAVED, None) {
            // An exit or a map change: every unsaved edit, one list.
            if app.pending_list().is_some() {
                pending_edits::draw(ui, app);
                if app.pending().is_none() || app.playlist_table.ask.is_some() {
                    ui.close_current_popup();
                }
                return;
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
                    Some("opening another scenario")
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
            let who = match tool {
                Surface::Scene => app.loaded_map().unwrap_or("The scenario").to_owned(),
                Surface::Playlists => "The playlist file".to_owned(),
                Surface::UiScreens => "The UI screen".to_owned(),
                Surface::Hud => "The HUD map".to_owned(),
                Surface::Tags => "The scenario's tags".to_owned(),
                Surface::Scripts => "The scenario's scripts".to_owned(),
                Surface::Package => "The package".to_owned(),
            };
            use crate::ui::kit::button::{Button, ButtonKind};
            use crate::ui::kit::menu::{Foot, dialog_foot_buttons};
            let wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + crate::ui::kit::dialog::dialog_width(ui, 420.0));
            words::body(ui, format!("{} {who} has unsaved edits.", icon::ALERT));
            words::muted(ui, what.map_or_else(|| "Save them first?".to_owned(), |what| format!("Save them before {what}?")));
            // The other editors that hold unsaved changes: Discard here
            // leaves them, and the prompt comes back for each.
            let others = app.pending_tool().map(|t| app.other_dirty_names(t)).unwrap_or_default();
            if !others.is_empty() {
                words::muted(ui, format!("Also unsaved: {}.", others.join(", ")));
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
                words::muted(ui, format!(
                    "Its {} cannot be saved in {id}, which holds {}. Export map... writes the whole map with them.",
                    kinds.join(", "),
                    app.package_holds()
                ));
            }
            drop(wrap);
            ui.spacing();
            // Cancel, Discard, then the save, which Enter runs (ringed);
            // Escape is Cancel.
            let direct_save = matches!(tool, Surface::Playlists)
                || (matches!(tool, Surface::Scene) && beyond.is_none()
                    && matches!(app.save_target(), SaveTarget::File(_) | SaveTarget::Package(_) | SaveTarget::EditTarget(_)));
            let save = match tool {
                Surface::Scene | Surface::Playlists => Some(if direct_save {
                    (format!("{} Save", icon::SAVE), "Saves the changes, then carries on")
                } else {
                    (format!("{} Export map...", icon::SAVE), "Writes the whole map to a file you pick, then carries on")
                }),
                Surface::Hud => Some((format!("{} Save as...", icon::SAVE), "Writes the HUD to a file you pick, then carries on")),
                Surface::UiScreens | Surface::Tags | Surface::Scripts | Surface::Package => None,
            };
            let cancel = Button::from_label("Cancel", ButtonKind::Ghost)
                .does("Goes back to your work. Nothing is saved or lost");
            let discard = Button::from_label("Discard", ButtonKind::Danger)
                .does("Carries on without these changes, which are lost");
            let picked = if let Some((label, tip)) = &save {
                let save = Button::from_label(label, ButtonKind::Primary).does(tip);
                dialog_foot_buttons(ui, &[(Foot::Leaves, cancel), (Foot::Other, discard), (Foot::Does, save)], Some(Foot::Does), Some(Foot::Leaves))
            } else {
                dialog_foot_buttons(ui, &[(Foot::Leaves, cancel), (Foot::Other, discard)], None, Some(Foot::Leaves))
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
                if app.pending().is_none() || app.playlist_table.ask.is_some() {
                    ui.close_current_popup();
                }
            }
        }

        package_dialogs::picker_dialog(ui, app, actions);
        new_tag::modal(ui, app, actions);
        new_map_dialog::modal(ui, app, actions);
        xbox_dialog::modal(ui, app, &mut self.problems);
        bring::dialog(ui, app);
        self.tag_action_dialogs(ui, app, actions);
        dialog_sync::close_stale(ui, app);

        // Open package.
        let asked = app.dialogs.take_want("open-package");
        let requested = std::mem::take(&mut self.show_open_package);
        let mut want = asked.unwrap_or(requested || ui.is_popup_open(OPEN_PACKAGE));
        // Both kinds of package, each under its own heading: the local
        // packages search opens as documents (`package:<id>`), and the map
        // packages made for the open scenario, which need one open.
        crate::ui::kit::dialog::dialog(ui, OPEN_PACKAGE, &mut want, [400.0, 120.0], [560.0, 560.0], || {
            let width = ui.content_region_avail()[0];
            theme::section(ui, "Local packages");
            let locals = app.local_packages();
            if locals.is_empty() {
                states::empty(ui, "No local packages yet: New package on the Packages page makes one");
            }
            for (id, name) in &locals {
                if package_row(ui, "open-local-package", id, name, width) {
                    actions.push(Action::OpenAsset { asset: format!("package:{id}"), map: None });
                    return true;
                }
            }
            theme::section(ui, &format!("Packages made for {}", app.session.map_name().unwrap_or("the open scenario")));
            if !app.session.is_open() {
                states::empty(ui, "No scenario open: open one to list the packages made for it");
                return false;
            }
            let list = app.session.packages();
            if list.is_empty() {
                states::empty(
                    ui,
                    &format!(
                        "No packages for {} in {}",
                        app.session.map_name().unwrap_or("this scenario"),
                        app.session.maps_dir().display()
                    ),
                );
            }
            for p in &list {
                if package_row(ui, "open-package", p.dir_name(), &p.manifest.display_name(), width) {
                    actions.push(Action::OpenPackage(p.dir_name().to_owned()));
                    return true;
                }
            }
            false
        });
        app.dialogs.show("open-package", want);
    }
}

/// The package list uses the whole row as the target. Show the
/// directory only when it adds information to the display name.
fn package_row(ui: &Ui, prefix: &str, id: &str, name: &str, width: f32) -> bool {
    let title = if name.is_empty() { id } else { name };
    let detail = if title == id { "" } else { id };
    let row = crate::ui::kit::menu::rich::MenuItem::new((), format!("{prefix}-{id}"), icon::PACKAGE, title, detail);
    crate::ui::kit::menu::rich::rich_row(ui, &row, width)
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

fn open_source_dialog(actions: &mut Vec<Action>) {
    if let Some(path) = crate::ui::file_dialog::FileDialog::new()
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
        crate::ui::kit::menu::rich::menu_item(ui, label, None, false, refusal)
    };
    if let Some(i) = index {
        let (dup, del) = (shortcuts::text(shortcuts::Command::Duplicate), shortcuts::text(shortcuts::Command::Delete));
        if crate::ui::kit::menu::rich::MenuEntry::new("Duplicate").icon(icon::COPY).key(&dup).why(add).show(ui) {
            actions.push(Action::DuplicateEntry(kind, i));
        }
        if crate::ui::kit::menu::rich::MenuEntry::new("Delete").icon(icon::TRASH).key(&del).why(remove).danger().show(ui) {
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
        if crate::ui::kit::menu::rich::menu_item(ui, label, None, false, refusal.as_deref()) {
            actions.push(Action::AddVolume { frame: None, kill });
        }
    }
}

/// The Outliner's filter: it matches names and tags, marks the words in
/// the rows and opens every group with a hit.
fn placement_filter(ui: &Ui, app: &mut App) {
    interact::find_here(ui, interact::Panel::Outliner);
    let tip = kit::tips::Tip::new("Filter", "Shows only the placements whose name or tag has these words")
        .key(Bound::Shell(shortcuts::Command::Find));
    kit::field::TextField::new("outliner-filter", tip, &format!("{} Filter placements", icon::SEARCH), ui.content_region_avail()[0])
        .show(ui, &mut app.filter);
}

/// The tree of a Halo 1 map shown read-only: its placements by kind.
fn halo1_outliner(
    ui: &Ui,
    app: &App,
    view: &h1_view::view::H1View,
    actions: &mut Vec<Action>,
    state: &mut outliner::tree::TreeState,
    hierarchy: bool,
) {
    use crate::app::block_of;
    use outliner::tree::{self, Hit};
    words::warning(ui, format!("{} Halo 1: read only", icon::EYE));
    let sel = app.session.selected();
    let mut b = tree::Build::new(state);
    for kind in h1_view::view::H1Kind::ALL {
        let block = block_of(kind);
        let n = view.of(kind).count();
        if hierarchy && n == 0 {
            continue;
        }
        let glyph = theme::type_glyph::placement(block);
        if !b.group(format!("h1-{kind:?}"), glyph, kind.label(), n.to_string(), None) {
            continue;
        }
        for p in view.of(kind) {
            b.row(format!("h1-{kind:?}-{}", p.index), Some(glyph), p.label.clone(), format!("#{}", p.index), String::new(), 1, sel == Some((block, p.index)), theme::TEXT, Hit::Placement(block, p.index));
        }
    }
    let lines = b.lines;
    let out = tree::draw(ui, state, &lines, None, None, |_, _| {});
    if let Some(at) = out.clicked.or(out.moved)
        && let Hit::Placement(block, index) = lines[at].hit
    {
        actions.push(Action::Select(Some((block, index))));
        if out.clicked.is_some() && (hierarchy || out.double) {
            actions.push(Action::FocusSelected);
        }
    }
}

/// Above a converted map's inspector: where it came from, and whether its
/// Halo 1 source is at hand for the overlay.
fn compare_banner(ui: &Ui, c: &crate::app::Compare) {
    let sandbox = c
        .origin
        .sandbox
        .map(|s| format!(", {} sandbox", s.short()))
        .unwrap_or_default();
    words::coloured(ui,
        theme::ACCENT,
        format!(
            "{} Converted from Halo 1's {}{sandbox}",
            icon::LAYERS,
            c.origin.map
        ),
    );
    match &c.view {
        Ok(_) => words::muted(ui, "Halo 1 overlay: View > Halo 1 overlay"),
        Err(why) => states::stale_line(ui, &format!("No Halo 1 overlay: {why}")),
    }
    ui.separator();
}

impl Studio {
    /// The Campaign Evolved container inventory, read-only.
    fn campaign_evolved_inspector(
        &self,
        ui: &Ui,
        _app: &App,
        view: &campaign_evolved_view::EvolvedView,
    ) {
        campaign_evolved::inspector(ui, view);
    }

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
            states::empty(ui, "Select a placement in the Scene tab or the viewport to see its fields");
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
    /// and a row opens the package's document, as search does.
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
        h.capture(&mut app, 2).unwrap();
        assert_eq!(app.package_document.id(), Some("review"));
    }
}
