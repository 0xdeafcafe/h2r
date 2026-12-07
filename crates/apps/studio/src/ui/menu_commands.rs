//! Commands shared by the native menus and the command bar. Commands
//! submitted over the socket are serviced on the window thread.
use dear_imgui_rs::Ui;

use super::{Studio, hud, palette, playlists, textures, variants};
use crate::app::commands::menu_bar::WindowItem;
use crate::app::commands::menu_bar::WindowItem::*;
use crate::app::{Action, App, Surface};
use crate::play::pair::Request;
use crate::theme::icon;
use crate::viewport::GizmoOp;

impl Studio {
    pub(super) fn item_enabled(&self, item: WindowItem, app: &App) -> bool {
        match item {
            OpenSource | OpenFolder => self.dialogs,
            ExportMap => self.dialogs && app.session.is_open(),
            OpenPackage => app.session.is_open(),
            ExportHud => {
                self.dialogs
                    && app.surface() == Surface::Hud
                    && app
                        .hud
                        .session
                        .as_ref()
                        .is_some_and(|s| !s.edited().is_empty())
            }
            ImportPng | ExportPng => {
                self.dialogs && app.surface() == Surface::Textures && app.textures.layer().is_some()
            }
            ImportVariant => self.dialogs && app.surface() == Surface::Variants,
            OpenPlaylist => self.dialogs && app.surface() == Surface::Playlists,
            ExportPlaylist => {
                self.dialogs && app.surface() == Surface::Playlists && app.hoppers.is_open()
            }
            Play => self.play.play.displayed_link(app).can_play,
            Stop => self.play.play.displayed_link(app).can_stop,
            AimSelect => crate::play::Play::can_aim_select(app),
            Pause | Resume => {
                let view = self.play.play.displayed_link(app);
                (item == Resume) == view.paused && view.controls.can_toggle_pause(view.paused)
            }
            Step => {
                let view = self.play.play.displayed_link(app);
                view.paused && view.controls.step.is_none()
            }
            Edit => self.play.play.displayed_link(app).state.can_edit(),
            // Snapping back is always open; a pop-out needs the window.
            GameWindow => app.game_window.hosted() || app.game_window.popped(),
            // The level's Environment tool: time of day, sun, sky, atmosphere,
            // clouds, bake (docs/apps/studio/light-lens.md).
            LightLens => app.surface().is_map(),
            NewMap | CommandBar | QuickOpen | Move | Rotate | Scale | Local | SnapGrid
            | SnapAngles | PauseEditing => true,
        }
    }

    pub(super) fn item_checked(&self, item: WindowItem, app: &App) -> bool {
        match item {
            Move => self.viewport.op == GizmoOp::Translate,
            Rotate => self.viewport.op == GizmoOp::Rotate,
            Scale => self.viewport.op == GizmoOp::Scale,
            Local => self.viewport.local,
            SnapGrid => self.viewport.snap.grid,
            SnapAngles => self.viewport.snap.angle,
            PauseEditing => app.pairing.pause_while_editing,
            AimSelect => app.pairing.selection.enabled,
            Edit => self.play.play.live_edits,
            GameWindow => app.game_window.popped(),
            _ => false,
        }
    }

    pub(super) fn window_menu_item(
        &mut self,
        ui: &Ui,
        app: &mut App,
        item: WindowItem,
        actions: &mut Vec<Action>,
    ) {
        let (_, _, label, _) = item.info();
        let icon = match item {
            NewMap => Some(icon::PLUS),
            OpenFolder => Some(icon::FOLDER),
            OpenSource | OpenPlaylist | ImportPng => Some(icon::FOLDER_OPEN),
            OpenPackage | ImportVariant => Some(icon::PACKAGE_OPEN),
            ExportPng | ExportHud => Some(icon::SAVE),
            Move => Some(icon::MOVE),
            Rotate => Some(icon::ROTATE),
            Scale => Some(icon::MAXIMIZE),
            _ => None,
        };
        let label = icon.map_or_else(|| label.to_owned(), |icon| format!("{icon} {label}"));
        if ui.menu_item_enabled_selected_with_shortcut(
            label,
            item.shortcut(app),
            self.item_checked(item, app),
            self.item_enabled(item, app),
        ) {
            self.run_window_item(item, app, actions);
        }
    }

    pub(super) fn run_window_item(&mut self, item: WindowItem, app: &mut App, actions: &mut Vec<Action>) {
        match item {
            NewMap => {
                self.new_map = Some((String::new(), starter_map::Kind::Multiplayer, "courtyard"));
                self.new_map_built = false;
            }
            OpenSource => self.open_source_dialog(actions),
            OpenFolder => self.open_folder_dialog(actions),
            ExportMap => self.save_map_dialog(app, actions),
            OpenPackage => self.show_open_package = true,
            ExportHud => actions.extend(hud::save_dialog(self.dialogs, app).map(Action::HudSaveAs)),
            ImportPng | ExportPng => {
                textures::file_command(app, self.dialogs, item == ImportPng, actions)
            }
            ImportVariant => {
                actions.extend(variants::import_dialog(self.dialogs).map(Action::ImportVariantFile))
            }
            OpenPlaylist => {
                actions.extend(playlists::open_dialog(self.dialogs).map(Action::OpenHopper))
            }
            ExportPlaylist => actions
                .extend(playlists::save_dialog(self.dialogs, app).map(Action::ExportPlaylist)),
            LightLens => super::bsp_edit::open_light_lens(app),
            CommandBar => self.palette.open(palette::Mode::All),
            QuickOpen => self.palette.open(palette::Mode::Open),
            Move => self.viewport.op = GizmoOp::Translate,
            Rotate => self.viewport.op = GizmoOp::Rotate,
            Scale => self.viewport.op = GizmoOp::Scale,
            Local => self.viewport.local = !self.viewport.local,
            SnapGrid => self.viewport.snap.grid = !self.viewport.snap.grid,
            SnapAngles => self.viewport.snap.angle = !self.viewport.snap.angle,
            Play => self.play.play_shortcut(app),
            Stop => self.play.play.request(Request::Stop),
            PauseEditing => app.pairing.pause_while_editing = !app.pairing.pause_while_editing,
            AimSelect => {
                let aim = app.pairing.selection.enabled;
                if let Err(why) = crate::play::Play::set_aim_select(app, !aim) {
                    app.error(why);
                }
            }
            Pause => self.play.play.request(Request::Pause),
            Resume => self.play.play.request(Request::Resume),
            Step => self.play.step_by(app.pairing.inspect.step_ticks()),
            Edit => self
                .play
                .play
                .request(Request::Edit(!self.play.play.live_edits)),
            GameWindow => {
                if let Err(why) = app.game_window.toggle() {
                    app.error(why);
                }
            }
        }
    }

    pub(super) fn service_window_menu(&mut self, app: &mut App, actions: &mut Vec<Action>) {
        for item in std::mem::take(&mut app.window_menus.queued) {
            if self.item_enabled(item, app) {
                self.run_window_item(item, app, actions);
            } else {
                app.error(format!("{} is unavailable", item.info().2));
            }
        }
        let mut enabled = std::mem::take(&mut app.window_menus.enabled);
        enabled.clear();
        enabled.extend(
            WindowItem::ALL
                .iter()
                .copied()
                .filter(|item| self.item_enabled(*item, app)),
        );
        app.window_menus.enabled = enabled;
    }

    pub(super) fn game_menu(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        let Some(_menu) = ui.begin_menu("Game") else {
            return;
        };
        let pause = if self.play.play.displayed_link(app).paused {
            Resume
        } else {
            Pause
        };
        for group in [
            &[Play, Stop][..],
            &[PauseEditing, AimSelect, pause, Step, Edit],
        ] {
            if group[0] != Play {
                ui.separator();
            }
            for &item in group {
                self.window_menu_item(ui, app, item, actions);
            }
        }
    }
}
