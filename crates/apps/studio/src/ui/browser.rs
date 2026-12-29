//! The browser build's `ui`: the kit, the shell and its screens, and what
//! they use of the rest, all from the native build's own files
//! (docs/apps/studio-web/viewport-desk.md, "The shell"). [`Studio`] is the
//! window's state here: what a screen asks of it that is not a field below
//! does not build in the browser.

use dear_imgui_rs::{MouseButton, PopupQueryFlags, Ui};

use crate::app::creatures::Pick;
use crate::app::environment::level_docs;
use crate::app::frame::LibraryScope;
use crate::app::interact::{ClipAction, PasteTo, Source};
use crate::app::shell::{CloseBatch, Doc, LinkPage, Page};
use crate::app::shortcuts::{self, Command, Context, Run};
use crate::app::sky_list::SkyAction;
use crate::app::world_tool::WorldTool;
use crate::app::{Action, App, CreatureAction, EncounterAction, NavAction};
use crate::theme;
use crate::viewport::edit_picture::EditPicture;
use crate::viewport::modal::{Axis, Kind};
use crate::viewport::{Gpu, ViewportView};
use screens::world::arrange;

/// The cells of a level's parts.
mod areas {
    mod cells;
    pub(super) use cells::{BSP_WIDTH, bsp_menu, bsp_tip, picker};
}
/// The kinds of game a placed thing is there for.
mod appears_in;
pub mod kit;
/// New from this.
pub(crate) mod bring;
pub mod forge_variant;
pub(crate) mod forge_palette;
#[path = "browser/forge_thumbnails.rs"]
mod forge_thumbnails;
/// The commands of the game that plays: the native Console's first tab.
pub(crate) mod console {
    mod game;
    pub(in crate::ui) use game::Game;

    /// No bar over it names the game, so the view always does.
    const NAMES_GAME: f32 = f32::INFINITY;
}
/// A cinematic written as a script by hand.
mod cinematic_drafts;
/// What can be made and the first steps, for Home.
mod guide;
pub(crate) mod interact;
mod inspect {
    use crate::app::world_tool::WorldTool;
    use crate::ui::kit::icon::Icon;
    use crate::ui::shell::Status;

    #[derive(Default)]
    pub(crate) struct Tool;
    impl super::screens::world::Hand for Tool {
        fn tool(&self) -> WorldTool { WorldTool::Inspect }
        fn name(&self) -> &'static str { "Inspect" }
        fn icon(&self) -> Icon { Icon::Search }
        fn does(&self) -> &'static str { "Pick a face or object in a paired game" }
        fn status(&self, _: &crate::app::App) -> Status { Status::default() }
    }
}
pub mod library;
pub mod map_list;
/// The tools of one part of a level, or of a mesh.
mod modeling;
mod new_map_dialog;
mod destination;
mod browser_open;
mod open_parts;
mod package_dialogs;
#[path = "browser/part_tools.rs"]
mod part_tools;
mod pose;
/// How a level's rows are named, found and picked.
pub mod outliner {
    mod rows;
    pub(in crate::ui) use rows::{instance_columns, matches};
    pub(crate) use rows::placement_matches;
    pub use rows::{Click, click, folds};
}
pub(crate) mod screens;
#[path = "sandbox/browser.rs"]
pub(crate) mod sandbox;
pub(crate) mod picture_actions;
/// The menu over a camera point or a mark of a cinematic in the picture.
pub(crate) use screens::cinematic::world_menu as cinematic_menu;
pub(crate) mod shell;
pub mod sky;
pub(crate) mod sound;
/// What the sound's page says while it reads and of what went wrong.
#[path = "browser/states.rs"]
pub(crate) mod states;
mod string_ids;
mod tag_explorer;
pub mod tag_tree;
pub mod tags;
mod restart_scroll;
pub mod toast;
/// Where the faces picked take their part of the picture from.
pub(crate) mod uv;
mod xbox_dialog;
#[path = "browser/export_host.rs"]
mod export_host;

/// A part of the window.
pub(crate) mod frame {
    pub(crate) mod rect;
    pub(crate) use rect::{PANE, pinned};
}

/// The window's state that outlives a level.
pub(crate) struct Studio {
    pub(crate) viewport: ViewportView,
    /// The level's picture. The native build's is the game's.
    pub(crate) picture: EditPicture,
    map_list: map_list::MapListUi,
    /// The Library's list of pieces (`screens::world::pieces`).
    pieces: screens::world::pieces::Pieces,
    level_export: xbox_dialog::ExportUi,
    /// The Forge map variant document (`Doc::Forge`).
    forge_variant: forge_variant::ForgeVariantUi,
    forge_palette: forge_palette::Palette,
    /// The tools of the part of a level opened by itself.
    modeling: modeling::ModelingPanel,
    /// The Library pane's search, its folders and the tag picked.
    library: library::LibraryUi,
    shell: shell::Shell,
    /// What the shell leaves for its status bar.
    chrome: shell::chrome::Chrome,
    /// The tags' form and its panes.
    pub(crate) tags: tags::TagsUi,
    /// The character of the Clip page.
    pub(crate) pose: pose::PoseUi,
    /// The face of who says the line on the Lips screen.
    pub(crate) lips_face: screens::lips::Portrait,
    /// The names of the level, and what uses each.
    string_ids: string_ids::StringIds,
    /// The page has pickers of its own, so a button that opens one is live.
    pub(crate) dialogs: bool,
    pub(crate) open_picker: browser_open::Open,
    /// The card of the tag under the pointer.
    card: tags::preview::Card,
    /// A menu or a dialog was open in the frame before.
    popup: bool,
    restart_scroll: restart_scroll::Scrolls,
}

impl Studio {
    pub(crate) fn hud_paired(&self) -> bool {
        false
    }

    pub(crate) fn hud_sender(&self) -> Result<fn(Option<serde_json::Value>), String> {
        Err("Pair a game in the desktop editor".into())
    }

    fn script_picture(&mut self, _app: &mut App, _gpu: &mut Gpu<'_>) -> Option<(dear_imgui_rs::TextureId, [u32; 2])> {
        None
    }

    pub(crate) fn new() -> Self {
        Self {
            viewport: ViewportView::new(),
            picture: EditPicture::default(),
            map_list: Default::default(),
            pieces: Default::default(),
            level_export: Default::default(),
            forge_variant: Default::default(),
            forge_palette: Default::default(),
            modeling: Default::default(),
            library: Default::default(),
            shell: shell::Shell::new(),
            chrome: Default::default(),
            tags: Default::default(),
            pose: Default::default(),
            lips_face: Default::default(),
            string_ids: Default::default(),
            dialogs: true,
            open_picker: Default::default(),
            card: Default::default(),
            popup: false,
            restart_scroll: Default::default(),
        }
    }

    /// One frame of the page in front, over `r`. The commands it asked for
    /// run after it.
    pub(crate) fn frame(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, r: kit::layout::Area) {
        gpu.free_retired();
        // The system's Reduce Motion snaps every transition.
        crate::theme::motion::set_reduced(host_shell::look().reduced_motion);
        kit::icon::upload(gpu, &mut self.map_list);
        kit::game_art::upload(gpu, &mut self.map_list, app);
        kit::weapon_mark::upload(gpu, &mut self.map_list, app);
        app.send_picture_asks();
        self.map_list.bsp_pictures(gpu, app);
        app.pixels.begin_frame();
        app.sync_chain();
        let shaped = app.sync_shape();
        app.desk_mut().terrain_tick();
        app.terrain_along();
        app.water_keep_up();
        let now = timeline::host_clock::Instant::now();
        level_docs::tick(app, now);
        crate::app::colours::serve(app);
        if app.creatures_go(now) {
            crate::perf::keep_animating("creatures");
        }
        app.keep_time_of_day(ui.is_mouse_down(MouseButton::Left));
        let popup = ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP);
        if let Some(text) = app.take_clipboard_text() {
            interact::set_system_text(ui, &text);
        }
        interact::begin_frame(popup);
        interact::enter_page(app.front_page(), app.level);
        // A popup can have closed on Escape before the frame starts.
        self.tags.panel.block_keys = std::mem::replace(&mut self.popup, popup) || self.viewport.has_keys(ui);
        let mut actions = Vec::from_iter(shaped);
        self.keys(ui, app, &mut actions);
        self.turn_to_half(ui, app);
        let page = app.front_page();
        if page != Page::World {
            app.cancel_picture_frame();
        }
        // The Skybox stands in the level to look at its sky.
        if page != Page::Sky {
            screens::skybox::rest(app, &mut self.viewport.camera);
        }
        if page != Page::Cinematics {
            screens::cinematic::away(app, &mut self.viewport.camera);
        }
        let scroll_key = serde_json::to_string(&(app.loaded_map(), app.page_key(page))).unwrap_or_default();
        restart_scroll::begin(scroll_key, std::mem::take(&mut self.restart_scroll));
        app.pages_tick(ui.io().delta_time(), gpu.ctx);
        app.film_reads_level(self, gpu);
        self.page_frame(ui, app, gpu, page, r, &mut actions);
        string_ids::draw(ui, app, &mut self.string_ids, &mut actions);
        bring::draw(ui, app);
        self.open_picker.draw(ui, app, &mut self.map_list, gpu, &mut actions);
        new_map_dialog::modal(ui, app, &mut actions, &mut self.map_list, gpu);
        self.level_export.modal(ui, app, gpu, &mut self.map_list);
        package_dialogs::import_dialog(ui, app);
        package_dialogs::picker_dialog(ui, app, &mut actions);
        tags::keep::draw(ui, app);
        self.card.draw(ui, app, gpu, &mut self.map_list);
        toast::draw(ui);
        shell::doc_tabs::answer(&mut self.shell, app, &mut actions);
        if let Some(address) = shell::tab_menu::take_reveal() {
            self.library.select(&address);
            app.set_library_scope(LibraryScope::Scenario);
            app.frame.library.focus = true;
        }
        self.lips_face.end_frame(gpu);
        if let Some(mut scroll) = restart_scroll::end() {
            for key in scroll.take_dropped() {
                app.error(format!("Workspace: scroll position for {key} no longer fits"));
            }
            self.restart_scroll = scroll;
        }
        self.tags.remember_restart(app);
        for action in actions {
            app.dispatch(action);
        }
        app.live_tick();
    }

    pub(crate) fn world_camera_for_restart(&self, app: &App) -> scenario_edit::geometry::Camera {
        screens::cinematic::borrowed_world_camera(app)
            .or_else(|| screens::skybox::borrowed_world_camera(app))
            .unwrap_or(*app.session.camera())
    }

    pub(crate) fn restart_view(&self, app: &App) -> serde_json::Value {
        serde_json::json!({
            "library": self.library.restart(),
            "tags": self.tags.restart_snapshot(app),
            "scroll": self.restart_scroll.snapshot(),
        })
    }

    pub(crate) fn restore_restart_view(&mut self, app: &mut App, record: &serde_json::Value) {
        if let Ok(library) = serde_json::from_value(record["library"].clone()) {
            self.library.restore_restart(library, app);
        }
        if let Ok(tags) = serde_json::from_value(record["tags"].clone()) {
            self.tags.restore_restart(tags);
        }
        if let Ok(scroll) = serde_json::from_value(record["scroll"].clone()) {
            self.restart_scroll = restart_scroll::Scrolls::restore(scroll);
        }
    }

    pub(crate) fn cancel_restore_focus(&mut self) {
        self.tags.cancel_restart_focus();
        self.restart_scroll.cancel();
    }

    /// The fonts the page's context was made with.
    pub(crate) fn fonts(&self) -> theme::Fonts {
        theme::fonts().expect("the context loads the fonts before a frame")
    }

    /// The panes round the page in front for the page's own Window menu
    /// (`web/shell.rs`): the key of each, its name and whether it shows.
    pub(crate) fn panes(&self, app: &App) -> Vec<(&'static str, &'static str, bool)> {
        app.frame.panes.seen.iter().map(|p| (p.id, p.words, p.rect.is_some())).collect()
    }

    /// Show the pane `id`, or close it while it shows.
    pub(crate) fn pick_pane(&mut self, id: &'static str) {
        self.shell.pick(id);
    }

    /// Bring the list of what the browser leaves out to the foot of the page.
    pub(crate) fn show_missing(&mut self, app: &mut App) {
        self.open_missing(app);
        self.shell.go_foot();
    }

    /// The window's keys and the level's, from the one table (`app::shortcuts`), as the
    /// native window's `Studio::shortcuts` runs them. Undo and Redo are the
    /// page's (`web/shell.rs`), which has the tags' too.
    /// Edit's clipboard rows use the same focused destination as the keys.
    pub(crate) fn edit_clipboard(&self, ui: &Ui, app: &mut App, command: Command) {
        if interact::text_active(ui) || interact::model_edit(command, true) {
            return;
        }
        let context = interact::context();
        let action = interact::editor_clip(ui, app, command)
            .or_else(|| match context {
                Context::Browser if command == Command::Copy => self.library.copy_tag(),
                Context::TagData => interact::tag_clip(ui, app, command),
                _ if app.front_page() == Page::World => {
                    let system = || interact::system_text(ui);
                    let fog = (context != Context::Outliner).then(|| app.fog_key(command, system)).flatten();
                    let sky = (context != Context::Outliner).then(|| app.sky_key(command, system)).flatten();
                    fog.map(Action::Fog).or_else(|| sky.map(Action::Sky)).or_else(|| {
                        let clip = match command {
                            Command::Copy if !app.session.selection().is_empty() => ClipAction::Copy(Source::Selection),
                            Command::Cut if !app.session.selection().is_empty() => ClipAction::Cut(Source::Selection),
                            Command::Paste => ClipAction::Paste { to: PasteTo::Cursor(None), system: system() },
                            _ => return None,
                        };
                        Some(Action::Clipboard(clip))
                    })
                }
                _ => None,
            });
        if let Some(action) = action {
            app.dispatch(action);
        }
    }

    fn keys(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        // A tool's key held for long only lent the tool.
        if let Some(key) = app.world_tool_pressed().and_then(WorldTool::chord).and_then(|c| interact::key_of(c.key))
            && !ui.is_key_down(key)
        {
            app.release_world_tool(ui.time());
        }
        let popup = ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP);
        if self.viewport.has_keys(ui) || popup {
            return;
        }
        let typing = interact::text_active(ui);
        let world = app.front_page() == Page::World;
        // The Forge page's level answers the arranging keys. What they
        // would change of the level itself, the mode refuses with why.
        let forge = app.front_page() == Page::Doc(Doc::Forge) && app.forge_mode_on() && self.viewport.hovered();
        let geometry = world && app.world_tool() == WorldTool::Geometry;
        if geometry && self.geometry_running(ui) {
            return;
        }
        let in_fog = world && app.world_tool() == WorldTool::Fog;
        let day = world && app.fog.placing.day_has_keys(ui.frame_count());
        let mist = in_fog && (day || self.viewport.hovered() && app.mist_off().is_none());
        let film = screens::film::keys(app);
        let context = film.or_else(|| interact::pane_context(app.front_page(), interact::focused())).unwrap_or_else(|| match app.front_page() {
            Page::World if geometry => Context::MeshEdit,
            Page::World if mist => Context::Fog,
            // The day of the Sky tool answers its own, as on its page.
            Page::World if day => Context::Skybox,
            Page::World => Context::Viewport,
            _ if forge => Context::Viewport,
            // The Skybox and the Sound screen answer their own keys.
            Page::Sky => Context::Skybox,
            Page::Doc(Doc::Sound(_)) => Context::Sound,
            // And the Package screen its own.
            Page::Doc(Doc::Package) => Context::Package,
            _ if screens::picture::has_keys(app) => Context::Picture,
            _ if screens::clip::has_keys(app) => Context::Clip,
            _ if screens::lips::has_keys(app) => Context::Lips,
            _ if screens::mocap::has_keys(app) => Context::Mocap,
            _ if screens::cinematic::has_keys(app) => Context::Cinematic,
            _ if screens::playlists::has_keys(app) => Context::Playlists,
            Page::Scripts => Context::LevelScripts,
            Page::Doc(Doc::Skulls) => Context::Skulls,
            Page::Doc(Doc::Campaigns) => Context::Campaigns,
            Page::Doc(Doc::GameContent) => Context::GameContent,
            Page::Doc(Doc::Rules) => Context::Script,
            _ if screens::fonts::has_keys(app) => Context::Fonts,
            Page::Link(LinkPage::Controls) => Context::Controls,
            Page::Tag | Page::Doc(Doc::Tag(_)) if self.tags.data_active => Context::TagData,
            // History answers its own keys.
            Page::Link(LinkPage::History) => Context::History,
            _ => Context::Global,
        });
        interact::set_context(context);
        interact::note_clip(app.clip());
        interact::offer_keys(ui, context, answers);
        let editor = (!typing).then(|| interact::editor_key(ui, app)).flatten();
        let handled = editor.as_ref().and_then(|_| interact::clipboard_key(ui));
        actions.extend(editor);
        for chord in interact::pressed(ui) {
            let go = shortcuts::resolve(Context::Global, chord).and_then(shell::Go::of);
            if let Some(go) = go {
                self.shell.go(go);
                continue;
            }
            if typing {
                continue;
            }
            if world && app.map_picture.framing() {
                if chord.key == "Escape" {
                    app.cancel_picture_frame();
                }
                continue;
            }
            // A pane gives the keyboard back before the level's own Escape.
            if chord.key == "Escape" && self.tags.panel.block_keys {
                continue;
            }
            if chord.key == "Escape" && !app.shape_has_keys() && interact::page_escape(ui) && self.shell.step_out() {
                interact::pane_escape(ui);
                if !(forge || world && self.viewport.hovered()) {
                    continue;
                }
            }
            // The right button is held: W, A, S, D, Q and E fly the camera.
            if self.viewport.looking() && shortcuts::flies(chord) {
                continue;
            }
            // The Library's search, on a page it stands beside.
            if (chord.key, chord.cmd, chord.shift, chord.alt) == ("L", true, false, false) {
                app.frame.library.focus = !matches!(app.front_page(), Page::Link(_));
                continue;
            }
            let Some(command) = shortcuts::resolve(context, chord) else { continue };
            if handled == Some(command) {
                continue;
            }
            // A part's shape has the plain keys while the pointer is over its
            // picture or something of it is dragged, as in the native window.
            if app.shape_has_keys() && !matches!(command, Command::CheatSheet | Command::Home | Command::Row("guide") | Command::Find) {
                continue;
            }
            match command {
                Command::Tool("bsps") if world => app.areas.rendered.open_menu = Some(true),
                Command::CheatSheet => interact::toggle_sheet(app),
                Command::Home => app.open_tool_page(LinkPage::Home),
                Command::Row("guide") => app.open_tool_page(LinkPage::Guide),
                Command::Row("settings") => app.open_tool_page(LinkPage::Settings),
                Command::Row(page @ ("scripts" | "cinematics")) => {
                    if let Err(why) = app.open_page(page) {
                        app.error(why);
                    }
                }
                Command::Find => {
                    let first = match app.front_page() {
                        Page::World => interact::Panel::Outliner,
                        Page::Scripts => interact::Panel::Scripts,
                        Page::Sky | Page::Cinematics => interact::Panel::Page,
                        _ if app.strings_in_front() => interact::Panel::Page,
                        _ => interact::Panel::TagData,
                    };
                    interact::find(interact::find_target(first));
                }
                Command::NextPage => app.step_page(true),
                Command::PreviousPage => app.step_page(false),
                Command::ClosePage => match app.front_page() {
                    Page::Doc(doc) => actions.push(Action::CloseDoc(doc)),
                    Page::Link(page) => app.close_link_page(page),
                    page @ (Page::Sky | Page::Scripts | Page::Cinematics) => app.close_level_page(page),
                    _ => app.info("The level stays: File > Close map closes it"),
                },
                Command::CloseOthers => actions.push(Action::CloseBatch(None, CloseBatch::Others)),
                Command::ReopenClosed => actions.push(Action::ReopenClosed),
                Command::ToggleAside => app.frame.aside_folded = !app.frame.aside_folded,
                Command::ChainBack | Command::ChainForward => step(app, command == Command::ChainForward, actions),
                Command::Row("skybox") => actions.push(Action::Sky(SkyAction::Open)),
                Command::Copy if context == Context::Browser => actions.extend(self.library.copy_tag()),
                // The form already duplicates its cursor row, including a picked range.
                Command::Duplicate if context == Context::TagData && self.tags.data_active => {}
                Command::Copy | Command::Cut | Command::Paste | Command::Duplicate if context == Context::TagData => {
                    actions.extend(interact::tag_clip(ui, app, command));
                }
                Command::AddMenu | Command::DuplicateGrab | Command::Duplicate if forge => app.info(crate::app::forge_mode::USE_PANEL),
                Command::Take(tool) if forge && !tool.arranges() => {}
                _ if !world && !forge => {}
                // The Fog tool's keys, on the picked mist.
                Command::Copy | Command::Cut | Command::Paste | Command::Duplicate | Command::Delete
                    if context != Context::Outliner && let Some(fog) = app.fog_key(command, || interact::system_text(ui)) =>
                {
                    actions.push(Action::Fog(fog));
                }
                // The Sky tool's keys, on what is picked in the sky.
                Command::Copy | Command::Cut | Command::Paste | Command::Duplicate | Command::Delete
                    if context != Context::Outliner && let Some(sky) = app.sky_key(command, || interact::system_text(ui)) =>
                {
                    actions.push(Action::Sky(sky));
                }
                Command::NavBack => actions.push(Action::Navigate(NavAction::Back)),
                Command::NavForward => actions.push(Action::Navigate(NavAction::Forward)),
                Command::Copy | Command::Cut if !app.session.selection().is_empty() => {
                    let what = Source::Selection;
                    actions.push(Action::Clipboard(if command == Command::Copy { ClipAction::Copy(what) } else { ClipAction::Cut(what) }));
                }
                Command::Paste => actions.push(Action::Clipboard(ClipAction::Paste { to: PasteTo::Cursor(None), system: interact::system_text(ui) })),
                Command::Take(tool) => arrange::key(ui, app, &mut self.viewport, tool, ui.time()),
                // X, Y and Z keep a move or a try to an axis (viewport/bsp_whole.rs).
                Command::Along(_) if self.viewport.tools.under_way() || app.desk().whole_trying().is_some() => {}
                Command::Along(axis @ (0 | 1)) if app.world_tool() == WorldTool::Slice => self.viewport.tools.slice.stand_across(usize::from(axis)),
                Command::Along(axis) => {
                    match arrange::run_of(app.world_tool()).filter(|_| app.session.selected_transform().is_some()) {
                        Some(kind) => self.viewport.begin_modal(ui, app, kind, Some(Axis::ALL[usize::from(axis)])),
                        None if axis == 2 && app.level_art_off().is_none() => actions.push(app.other_light()),
                        None => {}
                    }
                }
                Command::DuplicateGrab if app.session.selected().is_some() => {
                    app.dispatch(Action::Duplicate);
                    self.viewport.begin_modal(ui, app, Kind::Grab, None);
                    if let Some(run) = self.viewport.modal.as_mut() {
                        run.duplicated = true;
                    }
                }
                Command::StepOut => {
                    // The picture puts back what is being dragged, or clears
                    // what is measured.
                    if self.viewport.tools.takes_escape() {
                        continue;
                    }
                    if app.camera_step_out() {
                        continue;
                    }
                    if app.path_tool.on {
                        app.desk_mut().path_step_out();
                        continue;
                    }
                    if app.water.on {
                        app.water_step_out();
                        continue;
                    }
                    // Ground and Paint: the stroke, then the weather that runs,
                    // then the tool.
                    let ended = {
                        let mut desk = app.desk_mut();
                        desk.terrain_drop() || desk.terrain_stop()
                    };
                    if ended {
                        continue;
                    }
                    if app.world_tool() == WorldTool::Fog && app.mist_step_out() {
                        continue;
                    }
                    // Building: an opening being added first, then the work that runs.
                    if app.world_tool() == WorldTool::Building {
                        if app.building.adding().is_some() {
                            app.building.add_next(None);
                            continue;
                        }
                        if app.building_stop() {
                            continue;
                        }
                    }
                    if app.desk().encounter_in_hand().is_some() {
                        actions.push(Action::Encounter(EncounterAction::Select(None)));
                    } else if app.desk().creature_in_hand().is_some() {
                        actions.push(Action::Creature(CreatureAction::Select(None)));
                    } else if !app.world_tool().arranges() {
                        let _ = app.take_world_tool(WorldTool::Select);
                    } else if app.session.selection().is_empty() && app.session.selected_volume().is_none() && app.stop_outlines() {
                        // Nothing was picked: the outlines of a tag's uses went.
                    } else {
                        actions.push(Action::Select(None));
                    }
                }
                Command::LocalAxes => self.viewport.local = !self.viewport.local,
                Command::Frame => actions.push(Action::FocusSelected),
                Command::FrameAll => actions.push(Action::FrameAll),
                Command::Duplicate | Command::Delete if app.desk().creature_in_hand().is_some() => {
                    let pick = app.desk().creature_in_hand();
                    let done = |pick: Pick| if command == Command::Delete { CreatureAction::Remove(pick) } else { CreatureAction::Copy(pick.flock()) };
                    actions.extend(pick.map(done).map(Action::Creature));
                }
                Command::Duplicate if app.session.selected().is_some() || app.session.selected_stood().is_some() => actions.push(Action::Duplicate),
                Command::Delete => match app.desk().encounter_in_hand() {
                    Some(target) => actions.push(Action::Encounter(EncounterAction::Remove(target))),
                    None if app.session.selected().is_some() || app.session.selected_volume().is_some() || app.session.selected_stood().is_some() => {
                        actions.push(Action::Delete);
                    }
                    // Path and Water take the key over the picture.
                    None => {}
                },
                Command::SnapToGround => actions.push(snap_to_ground_action(app)),
                _ => {}
            }
        }
        if geometry && !typing && context == Context::MeshEdit {
            self.geometry_keys(ui, app, actions);
        }
    }
}

/// What End and the bar's Drop do: the picked member or firing point of the
/// Squad tool rests on the ground, else the selected placements do.
pub(crate) fn snap_to_ground_action(app: &App) -> Action {
    use scenario_edit::encounters::Target;
    match app.desk().encounter_in_hand() {
        Some(target @ (Target::Start(..) | Target::Position(..))) => Action::Encounter(EncounterAction::Ground(target)),
        _ => Action::SnapToGround { align: None },
    }
}

/// Whether the browser has an answer to a row of the shortcut table: what
/// [`Studio::keys`] runs, and what the page (`web/shell.rs`), the form and
/// the level's tools read themselves. The rest are the game's, the Mac's or
/// screens' the browser does not have.
fn answers(place: Context, run: Run) -> bool {
    use Command as C;
    match run {
        Run::Panel => !matches!(place, Context::Global | Context::Viewport),
        Run::Shell(command) => matches!(
            command,
            C::OpenSource
                | C::Tool("bsps")
                | C::Save
                | C::Undo
                | C::Redo
                | C::CheatSheet
                | C::Home
                | C::Row("guide" | "scripts" | "cinematics")
                | C::Find
                | C::Document
                | C::Pane(_)
                | C::NextPart
                | C::PreviousPart
                | C::FoldPanes
                | C::SearchLeft
                | C::NextPage
                | C::PreviousPage
                | C::ClosePage
                | C::CloseOthers
                | C::ReopenClosed
                | C::ToggleAside
                | C::ChainBack
                | C::ChainForward
                | C::NavBack
                | C::NavForward
                | C::Copy
                | C::Cut
                | C::Paste
                | C::Duplicate
                | C::Delete
                | C::Take(_)
                | C::Along(_)
                | C::DuplicateGrab
                | C::StepOut
                | C::LocalAxes
                | C::Frame
                | C::FrameAll
                | C::SnapToGround
                | C::Row("skybox")
        ),
    }
}

/// Back or forward along the chain: its links, else the tags walked.
fn step(app: &mut App, forward: bool, actions: &mut Vec<Action>) {
    let chain = &mut app.frame.chain;
    let hop = if forward { chain.can_forward() } else { chain.cursor.is_some_and(|c| c > 0) };
    if hop {
        // It was asked whether there is a link there.
        let _ = if forward { chain.forward() } else { chain.back(None) };
    } else if app.can_navigate(forward) {
        actions.push(Action::Navigate(if forward { NavAction::Forward } else { NavAction::Back }));
    }
}
