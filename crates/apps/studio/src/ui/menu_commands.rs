//! The window's own commands ([`WindowItem`]): what each needs to run
//! now, whether it is checked, and running it. The menu bar
//! (`native_menu`), the bar's popovers and `shell.menu` reach them through
//! the command catalogue (`app::commands::catalogue`); requests from the
//! socket are serviced on the window thread.
use super::screens::playlists;
use super::{Studio, file_dialog, frame, interact, screens};
use crate::app::asset_maker::MakeKind;
use crate::app::commands::menu_bar::WindowItem;
use crate::app::commands::menu_bar::WindowItem::*;
use crate::app::device_hub::Walk;
use crate::app::play_way::Way;
use crate::app::world::GameAt;
use crate::app::{Action, App, Doc, Surface};
use crate::devices::{self, Ask};
use crate::play::pair::{self, GameStart, Request};
use crate::play::warm::PlayState;

/// Why `item` is off, or that it is not, where it is the device's that Play
/// goes to. `None` for one that is this computer's.
fn device_off(item: WindowItem, app: &App) -> Option<Option<&'static str>> {
    let hub = &app.devices;
    hub.goes().device.as_ref()?;
    match item {
        Play => Some(device_play_off(app)),
        Stop => hub.target_busy().then_some(None),
        Pause | Resume => {
            let live = hub.target_live()?;
            Some(match (item == Pause, live.paused) {
                (true, true) => Some("The game is already paused"),
                (false, false) => Some("The game is not paused"),
                _ => live.steps_off.is_some().then_some("The game on that device can't be paused from here"),
            })
        }
        _ => None,
    }
}

/// Why a press of Play can't be for the device it goes to. What is on its way
/// there already is no reason: the press was taken.
fn device_play_off(app: &App) -> Option<&'static str> {
    let device = app.devices.goes().device.as_deref()?;
    let only = app.play_way().here_only().filter(|_| app.what_plays(device) == devices::Play::Front);
    only.or_else(|| device_off_now(app, device))
}

/// Why nothing can be sent to `device` now.
fn device_off_now(app: &App, device: &str) -> Option<&'static str> {
    if app.devices.under_way(device).is_some() { None } else { app.devices.goes_off() }
}

/// The game that runs where Play goes is paused, and goes on from here.
fn device_paused(app: &App) -> bool {
    app.devices.target_live().is_some_and(|live| live.paused && live.steps_off.is_none())
}

/// A press of Play for `device`. Linking is a person's to do, so one that is
/// not linked is shown on its page and nothing is sent.
fn play_on_device(app: &mut App, device: String) {
    if let Some(coming) = app.play_bar().coming {
        return app.info(coming.line);
    }
    if app.devices.unlinked(&device) {
        app.info(format!("Link {} first. Then Play plays on it", app.play_place()));
        app.devices.picked = Some(device);
        return screens::devices::open(app);
    }
    if device_paused(app) {
        if let Err(why) = app.ask_device(&Ask::Resume { device }) {
            app.error(why);
        }
        return;
    }
    let play = app.what_plays(&device);
    let walks = play == devices::Play::Front && app.play_way() == Way::Walk;
    match app.play_there(play) {
        None => {}
        Some(Err(why)) => app.error(why),
        Some(Ok(_)) if walks => {
            // The edits, and the walk, go to one game: the one that rests
            // here behind the level lets go.
            if app.pairing.held && app.pairing.play_state == PlayState::Idle {
                app.pairing.requests.push(Request::EndGame);
            }
            let at = app.session.camera().eye();
            app.devices.walk = Some(Walk { device, at, begun: false, since: std::time::Instant::now() });
        }
        Some(Ok(_)) => app.devices.walk = None,
    }
}

/// Does `item` on the device Play goes to. Whether it was the device's.
fn device_run(item: WindowItem, app: &mut App) -> bool {
    if device_off(item, app).is_none() {
        return false;
    }
    let Some(device) = app.devices.goes().device.clone() else { return false };
    let ask = match item {
        Play => {
            play_on_device(app, device);
            return true;
        }
        Stop => {
            app.devices.walk = None;
            Ask::Stop { device }
        }
        Pause => Ask::Pause { device },
        _ => Ask::Resume { device },
    };
    if let Err(why) = app.ask_device(&ask) {
        app.error(why);
    }
    true
}

impl Studio {
    /// The game here is paused, so a press of Play lets it go on.
    pub(super) fn paused_here(&self, app: &App) -> bool {
        let view = self.play.play.displayed_link(app);
        view.paired && view.session_paused(self.play.play.rest(app))
    }

    /// A press of Play goes on with a game that is paused where Play goes.
    pub(super) fn play_resumes(&self, app: &App) -> bool {
        if app.devices.goes().device.is_some() { device_paused(app) } else { self.paused_here(app) }
    }

    /// Why Play is off here.
    fn play_off(&self, app: &App) -> Option<&'static str> {
        if self.paused_here(app) {
            return Request::Play.refusal(&self.play.play.displayed_link(app));
        }
        self.start_off(app, app.play_way())
    }

    /// Why the level can't be started `way` on this computer.
    fn start_off(&self, app: &App, way: Way) -> Option<&'static str> {
        let view = self.play.play.displayed_link(app);
        if way == Way::Walk {
            return Request::Play.refusal(&view);
        }
        if app.session.map_name().is_none() {
            return Some("Open a level first");
        }
        if view.game_never {
            return Some(pair::GAME_NEVER);
        }
        if way != Way::Round && app.on_a_mission() {
            return Some("It needs a multiplayer level");
        }
        let held = app.pairing.held && view.paired && matches!(app.game_at(), GameAt::Here);
        (!view.can_play && !held).then_some("Wait until the live view of the level is ready")
    }

    /// Why the level can't be played `way` where Play goes, for its row.
    pub(super) fn way_off(&self, app: &App, way: Way) -> Option<&'static str> {
        if app.session.map_name().is_none() {
            return Some("Open a level first");
        }
        let Some(device) = app.devices.goes().device.as_deref() else { return self.start_off(app, way) };
        if !app.takes_levels() {
            return Some("An Xbox takes the game as a whole, not one level");
        }
        way.here_only().or_else(|| device_off_now(app, device))
    }

    /// Plays the level the way that was picked for it, or goes on with the
    /// game that is paused.
    fn play_as_picked(&mut self, app: &mut App) {
        if self.paused_here(app) {
            return self.play.play.request(Request::Play);
        }
        self.start_as_picked(app);
    }

    /// Starts the level the way that was picked for it.
    pub(super) fn start_as_picked(&mut self, app: &mut App) {
        match app.play_way() {
            Way::Walk => self.play.play_shortcut(app),
            Way::Round => {
                self.play.launch_chosen(app);
            }
            Way::Watch => self.play.launch_watched(app),
            Way::Forge => self.play.launch_forge(app),
        }
    }

    /// The same preconditions drive drawing, socket requests and the
    /// second check when a queued command reaches the window thread.
    pub(super) fn item_off(&self, item: WindowItem, app: &App) -> Option<&'static str> {
        if let Some(off) = device_off(item, app) {
            return off;
        }
        match item {
            ExportHud | ImportPng | ExportPng | ExportPlaylist
            | ImportMesh | ImportWav | ImportModel | ReplaceStructure | ExportStructure
                if !self.dialogs => Some("Open an ick window to choose files"),
            OpenSource | OpenFolder | ImportWav | ImportModel => None,
            ExportMap => (!app.session.is_open()).then_some("Open a level first"),
            ExportXbox => app.xbox_export_off(),
            ShareMap => app.share_map_off(),
            BringBackMap => app.bring_back_off(),
            // Local packages open with no scenario; its own are listed when one is.
            OpenPackage => None,
            CloseScenario => (!app.tabs().iter().any(|t| t.doc == Doc::Map)).then_some("Open a level first"),
            ImportMesh => app.import_mesh_off(),
            ReplaceStructure => app.replace_structure_off(),
            ExportStructure => app.export_structure_off(),
            ExportHud => (!app.hud.own().is_some_and(|s| !s.edited().is_empty()))
                .then_some("Change a HUD of a map picked on the HUD page first"),
            ImportPng => (!screens::picture::is_open(app, true)).then_some("Open a picture you can paint on"),
            ExportPng => (!screens::picture::is_open(app, false)).then_some("Open a picture"),
            ExportPlaylist if app.surface() != Surface::Playlists => Some("Switch to Playlists"),
            ExportPlaylist => (!app.hoppers.is_open()).then_some("Open a playlist first"),
            AimSelect => (!crate::play::Play::can_aim_select(app)).then_some("Wait for a live view of the open level"),
            Play => self.play_off(app),
            PlayHere => self.play.walk_off(app),
            PlaySetup => app.session.map_name().is_none().then_some("Open a level first"),
            PlayHeadset => {
                if self.play.play.vr.busy() {
                    return Some("Waiting for the game");
                }
                let view = self.play.play.displayed_link(app);
                (!view.paired).then_some("Play the level first: its running game draws the two eyes")
                    .or_else(|| self.headset_ask().refusal(&view))
            }
            TakePicture => crate::play::still::off(app),
            Back => (!frame::can_step(app, false)).then_some("There is nothing to go back to"),
            Forward => (!frame::can_step(app, true)).then_some("There is nothing to go forward to"),
            Stop => Request::Stop.refusal(&self.play.play.displayed_link(app)),
            Edit => Request::Edit(!self.play.play.live_edits).refusal(&self.play.play.displayed_link(app)),
            Pause | Resume => {
                let view = self.play.play.displayed_link(app);
                // The two ask for what F6 does: one of them is on.
                match (item == Pause, self.play.pause_ask(app, &view, false)) {
                    (true, Some(Request::Resume | Request::Mode { play: true, .. })) => Some("The game is already paused"),
                    (false, Some(Request::Pause | Request::Mode { play: false, .. })) => Some("The game is not paused"),
                    (_, Some(ask)) => ask.refusal(&view),
                    (true, None) => view.controls.pause,
                    (false, None) => view.controls.resume,
                }
            }
            // The held editor game can step without a session pause.
            Step => self.play.play.step_route(app, app.pairing.inspect.step_ticks()).refusal(),
            Blockout => (!app.session.is_open()).then_some("Open a level first"),
            LightLens | GameText => (!app.surface().is_map()).then_some("Switch to World"),
            FoldPanes | LockLayout | ColourTheme(_) => None,
            ResetLayout => app.frame.panel.locked
            .then_some("The layout is locked: unlock it first"),
            About => None,
            GameWarmsUp => (app.pairing.game_start() != GameStart::Auto).then_some("Only when the game starts when needed"),
            NewMap | NewAsset | NewMade | DeviceBuilds | CommandBar | Local | SnapGrid
            | SnapAngles | SlideGround | PauseEditing | GameAudio | GameWhenNeeded | GameInBackground | GameOnPlay | GameNever | Review | Assistant | AskSpark | CheatSheet | Back | Forward => None,
        }
    }

    /// What the headset's row asks for: the two eyes, or an end to them.
    fn headset_ask(&self) -> Request {
        use crate::play::vr::VrOp;
        Request::Vr(if self.play.play.vr.on() { VrOp::Disable } else { VrOp::Enable { lan: false } })
    }

    pub(super) fn item_checked(&self, item: WindowItem, app: &App) -> bool {
        match item {
            Local => self.viewport.local,
            SnapGrid => self.viewport.snap.grid,
            SnapAngles => self.viewport.snap.angle,
            SlideGround => app.tool_options.slide,
            Blockout => app.blockout.on,
            PauseEditing => app.pairing.pause_while_editing,
            GameAudio => app.pairing.game_audio,
            GameWhenNeeded => app.pairing.game_start() == GameStart::Auto,
            GameWarmsUp => app.pairing.game_warms,
            GameInBackground => app.pairing.game_start() == GameStart::Background,
            GameOnPlay => app.pairing.game_start() == GameStart::Play,
            GameNever => app.pairing.game_start() == GameStart::Never,
            GameText => app.game_text() != crate::app::game_says::Show::Off,
            AimSelect => app.pairing.selection.enabled,
            PlayHeadset => self.play.play.vr.on(),
            Edit => self.play.play.live_edits,
            Review => app.front_page() == crate::app::shell::Page::Link(crate::app::shell::LinkPage::History)
                && app.past.page.filter.reviews_only,
            Assistant => app.frame.assistant.out,
            FoldPanes => self.shell.folded(),
            LockLayout => app.frame.panel.locked,
            ColourTheme(theme) => crate::theme::shown_choice() == theme,
            _ => false,
        }
    }

    pub(super) fn run_window_item(&mut self, item: WindowItem, app: &mut App, actions: &mut Vec<Action>) {
        match item {
            // ick's own About window (`ui::about`), on every host.
            About => {
                let _ = app.dialog_set("about", true, &serde_json::Value::Null, true);
            }
            NewMap => {
                app.dialogs.new_map.get_or_insert_default();
            }
            NewAsset => app.dialogs.new_map.get_or_insert_default().route = 2,
            NewMade => app.ask_new_asset(),
            OpenSource | OpenFolder => self.level_picker.ask(4),
            ExportMap => app.ask_game_export(),
            ExportXbox => app.ask_xbox_export(),
            ShareMap => app.run_share_map(),
            BringBackMap => app.run_bring_back(),
            // The scenario closes here, not from the strip: World is pinned
            // (docs/apps/studio/frame.md, "Pages and focus"). Its edits are
            // asked about first.
            CloseScenario => actions.push(Action::CloseDoc(Doc::Map)),
            OpenPackage => self.level_picker.ask(2),
            DeviceBuilds => screens::devices::open(app),
            ExportHud => actions.extend(file_dialog::hud_map(app).map(Action::HudSaveAs)),
            ImportMesh | ReplaceStructure | ExportStructure => structure_command(app, self.dialogs, item),
            ImportWav => made_from_file(app, self.dialogs, MakeKind::Sound),
            ImportModel => made_from_file(app, self.dialogs, MakeKind::Model),
            ImportPng => screens::picture::bring_in(app),
            ExportPng => actions.extend(screens::picture::write_out(app).map(Action::Bitmap)),
            ExportPlaylist => actions
                .extend(playlists::save_dialog(self.dialogs, app).map(Action::ExportPlaylist)),
            LightLens => {
                app.dispatch(Action::OpenSky);
            }
            GameText => app.toggle_game_text(),
            CommandBar => self.palette.open(),
            Local => self.viewport.local = !self.viewport.local,
            SnapGrid => self.viewport.snap.grid = !self.viewport.snap.grid,
            SnapAngles => self.viewport.snap.angle = !self.viewport.snap.angle,
            SlideGround => app.tool_options.slide = !app.tool_options.slide,
            Blockout => {
                app.blockout_toggle(!app.blockout.on);
            }
            Play | Stop | Pause | Resume if device_run(item, app) => {}
            Play => self.play_as_picked(app),
            PlayHere => self.play.walk_here(app, None),
            PlaySetup => {
                let _ = app.dialog_set("play-setup", true, &serde_json::Value::Null, true);
            }
            PlayHeadset => {
                let ask = self.headset_ask();
                self.play.play.request(ask);
            }
            TakePicture => match crate::play::still::take(app) {
                Ok(file) => app.info(format!("Kept in Captures as {}", file.file_name().unwrap_or_default().to_string_lossy())),
                Err(why) => app.error(format!("No picture was kept: {why}")),
            },
            Stop => self.play.play.request(Request::Stop),
            PauseEditing => app.pairing.pause_while_editing = !app.pairing.pause_while_editing,
            GameAudio => self.play.play.set_game_audio(app, !app.pairing.game_audio),
            GameWhenNeeded => app.pairing.set_game_start(GameStart::Auto),
            GameWarmsUp => app.pairing.game_warms = !app.pairing.game_warms,
            GameInBackground => app.pairing.set_game_start(GameStart::Background),
            GameOnPlay => app.pairing.set_game_start(GameStart::Play),
            GameNever => app.pairing.set_game_start(GameStart::Never),
            AimSelect => {
                let aim = app.pairing.selection.enabled;
                if let Err(why) = crate::play::Play::set_aim_select(app, !aim) {
                    app.error(why);
                }
            }
            Pause | Resume => self.play.pause_or_resume(app, false),
            Step => self.play.step_by(app.pairing.inspect.step_ticks()),
            Edit => self
                .play
                .play
                .request(Request::Edit(!self.play.play.live_edits)),
            Review => {
                if app.front_page() == crate::app::shell::Page::Link(crate::app::shell::LinkPage::History) && app.past.page.filter.reviews_only {
                    app.past.page.filter = Default::default();
                } else {
                    app.open_review_history();
                }
            }
            Assistant => Self::toggle_assistant(app),
            AskSpark => {
                #[cfg(feature = "native")]
                app.spark.call();
            }
            CheatSheet => interact::toggle_sheet(app),
            // The chain's own hops (Cmd+[ and Cmd+]); nothing behind or
            // ahead leaves it where it is.
            Back => frame::step(app, false),
            Forward => frame::step(app, true),
            FoldPanes => self.shell.go(super::shell::Go::Fold),
            LockLayout => {
                app.frame.panel.locked = !app.frame.panel.locked;
            }
            ResetLayout => app.reset_layout(),
            ColourTheme(theme) => {
                if let Err(why) = crate::theme::choose(theme) {
                    app.error(format!("The theme was not kept: {why}"));
                }
            }
        }
    }

    pub(super) fn service_window_menu(&mut self, app: &mut App, actions: &mut Vec<Action>) {
        for item in std::mem::take(&mut app.window_menus.queued) {
            if let Some(why) = self.item_off(item, app) {
                app.error(format!("{} — {why}", item.label()));
            } else {
                self.run_window_item(item, app, actions);
            }
        }
        let mut enabled = std::mem::take(&mut app.window_menus.enabled);
        let mut disabled = std::mem::take(&mut app.window_menus.disabled);
        let mut checked = std::mem::take(&mut app.window_menus.checked);
        enabled.clear();
        disabled.clear();
        checked.clear();
        for &item in WindowItem::ALL {
            if self.item_checked(item, app) {
                checked.push(item);
            }
            if let Some(why) = self.item_off(item, app) {
                disabled.push((item, why));
            } else {
                enabled.push(item);
            }
        }
        app.window_menus.disabled = disabled;
        app.window_menus.enabled = enabled;
        app.window_menus.checked = checked;
    }
}

/// File > New, Sound from a file and Model from a file: a file dialog, then
/// `App::make_import` into the package saves go to, under the file's name.
/// It opens where it is edited.
fn made_from_file(app: &mut App, dialogs: bool, kind: MakeKind) {
    if !dialogs {
        return;
    }
    let (title, name, ends): (&str, &str, &[&str]) = match kind {
        MakeKind::Model => ("Choose a model", "Model source", &["yaml", "yml"]),
        _ => ("Choose a sound", "WAV", &["wav"]),
    };
    let Some(file) = crate::ui::file_dialog::FileDialog::new().set_title(title).add_filter(name, ends).pick_file() else { return };
    let made = app.save_package(None).and_then(|package| app.make_import(kind, &file, &package, ""));
    match made {
        Ok(said) => app.info(said),
        Err(why) => app.error(why),
    }
}

/// File > New map from mesh, Replace structure from mesh and Export
/// structure as GLB (docs/apps/studio/structure-import.md, "In the
/// window"): a file dialog, then the same `App` method the `structure.*`
/// call runs. The build does not block the window; `poll_new_map` finishes
/// it. Results and errors go to the status line.
fn structure_command(app: &mut App, dialogs: bool, item: WindowItem) {
    if !dialogs {
        return;
    }
    match item {
        ImportMesh | ReplaceStructure => {
            let Some(file) = crate::ui::file_dialog::FileDialog::new()
                .set_title("Choose a mesh")
                .add_filter("Mesh", &["glb", "gltf", "obj"])
                .pick_file()
            else {
                return;
            };
            if item == ImportMesh {
                app.run_import_mesh(&file);
            } else {
                // Replace overwrites the level's edits: ask first
                // (ui/mesh_ask.rs).
                app.mesh_ask = Some(crate::app::structure::MeshAsk { file, new_map: false });
            }
        }
        ExportStructure => {
            let name = app
                .opened_package()
                .map(str::to_owned)
                .unwrap_or_else(|| "structure".to_owned());
            let Some(mut file) = crate::ui::file_dialog::FileDialog::new()
                .set_title("Export the structure as GLB")
                .set_file_name(format!("{name}.glb"))
                .add_filter("GLB", &["glb"])
                .save_file()
            else {
                return;
            };
            if file.extension().is_none() {
                file.set_extension("glb");
            }
            match app.export_structure(&file, 0, &structure_import::level::ExportOptions::default()) {
                Ok(out) => app.info(format!(
                    "wrote {}: {} meshes, {} triangles, {} materials",
                    out.file.display(),
                    out.meshes,
                    out.triangles,
                    out.materials
                )),
                Err(why) => app.error(why.to_string()),
            }
        }
        _ => {}
    }
}
