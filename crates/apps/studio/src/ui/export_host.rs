//! Desktop destinations and the link from the file check to Problems.
use std::sync::Arc;
use dear_imgui_rs::Ui;

use super::file_dialog::FileDialog;
use super::kit::button::{Button, Tone};
use super::kit::dialog::{Body, Dialog, Foot};
use super::kit::words;
use super::map_list::MapListUi;
use super::problems::ProblemsUi;
use super::states;
use super::xbox_dialog::{ExportUi, POPUP};
use crate::app::frame::Drawer;
use crate::app::map_cards::Kind;
use crate::app::map_pack::Picture;
use crate::app::xbox::{AREA, State};
use crate::app::{Action, App};
use crate::viewport::Gpu;

pub(super) fn level(app: &App) -> (&str, Option<Arc<Picture>>, String) {
    let card = app.level_card();
    let kind = match card.map(|c| c.kind) {
        Some(Kind::Campaign) => "Campaign",
        Some(Kind::Multiplayer) => "Multiplayer",
        _ => "Package",
    };
    let package = app.working_summary().name;
    (app.session.map_name().unwrap_or_default(), card.and_then(|c| c.picture.clone()), format!("{kind} · {package}"))
}

pub(super) fn game_copy(app: &App) -> (String, Option<String>) {
    (app.suggested_save_name(), app.open_map_stays(::content::disc_mark::Way::Export))
}

impl ExportUi {
    pub(super) fn xbox_rows(&mut self, ui: &Ui, d: &Body<'_>, app: &App, file: &str) -> Option<&'static str> {
        match app.xbox_state() {
            State::Working => {
                words::body(ui, "Checking the level for the original Xbox");
                d.working(None, app.xbox.elapsed(), "Open Export again to save the file.");
                Some("The level is being made")
            }
            State::Failed(why) => {
                states::failed(ui, "The level was not made", why);
                Some("The level was not made")
            }
            State::Done(made) => self.checklist(ui, made, file, d.width()),
        }
    }

    pub(super) fn modal(
        &mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi,
        problems: &mut ProblemsUi, actions: &mut Vec<Action>, dialogs: bool,
    ) {
        if !app.xbox.asks {
            return;
        }
        let mut shown = true;
        let mut working = false;
        Dialog::new(POPUP).preview().show(ui, &mut shown, |d| {
            let previous = app.xbox.this_game;
            let off = d.body_named("##xbox-rows", || self.body(ui, d, app, gpu, pictures));
            let this = app.xbox.this_game;
            // A key used to change target must never save or dismiss the new one.
            let switched = this != previous;
            working = !this && matches!(app.xbox_state(), State::Working);
            if working {
                self.refused = false;
                return d.background(None).is_some() && !switched;
            }
            let blocked = !this && matches!(app.xbox_state(), State::Done(made) if !made.check.fits());
            if blocked && !self.refused {
                ui.set_keyboard_focus_here();
            }
            self.refused = blocked;
            let save = Button::new("xbox-export-ok", "Choose where to save…", "Choose the destination of the map copy")
                .off(off.as_deref().or((!dialogs).then_some("Choose a destination in the desktop app")));
            let cancel = Button::new("xbox-export-cancel", "Cancel", "Close without writing a file");
            let show = Button::new("xbox-problems", "Show in Problems", "List the checks in Problems and watch for changes");
            let mut buttons = Vec::new();
            if !this {
                buttons.push(if blocked { (Foot::Does, show.tone(Tone::Primary)) } else { (Foot::Other, show) });
            }
            buttons.push(if blocked { (Foot::Other, save) } else { (Foot::Does, save.tone(Tone::Primary)) });
            buttons.push((Foot::Leaves, cancel));
            let picked = if this { d.buttons(&buttons) } else { d.split_buttons(&buttons) };
            if switched { return false; }
            match picked {
                Some(Foot::Leaves) => true,
                Some(Foot::Does) if !blocked => self.save(app, actions),
                Some(_) => {
                    app.watch_xbox(true);
                    app.frame.drawer = Some(Drawer::Problems);
                    problems.source = Some(AREA);
                    true
                }
                None => false,
            }
        });
        if !shown {
            *self = Self::default();
            if working {
                app.xbox.asks = false;
            } else {
                app.leave_xbox_export();
            }
        }
    }

    fn save(&mut self, app: &mut App, actions: &mut Vec<Action>) -> bool {
        let this = app.xbox.this_game;
        let name = if this { app.suggested_save_name() } else { app.xbox_save_name() };
        let picker = FileDialog::new().set_title("Export level").add_filter("Map", &["map"]).set_file_name(name);
        let Some(path) = picker.save_file() else { return false };
        if this {
            actions.push(Action::ExportMap(path));
            return true;
        }
        match app.write_xbox(&path) {
            Ok(_) => true,
            Err(why) => {
                self.failed = Some(why);
                false
            }
        }
    }
}
