//! The page keeps the worker's result until the visitor chooses to download it.
use std::sync::Arc;
use dear_imgui_rs::Ui;

use super::kit::button::Button;
use super::kit::dialog::{Body, Dialog, Foot};
use super::kit::feedback::{self, Level};
use super::kit::{tokens, words};
use super::map_list::MapListUi;
use super::states;
use super::xbox_dialog::{ExportUi, POPUP};
use crate::app::App;
use crate::app::map_pack::Picture;
use crate::app::xbox::State;
use crate::viewport::Gpu;

pub(super) fn level(app: &App) -> (&str, Option<Arc<Picture>>, String) {
    let making = app.xbox.level().filter(|_| !app.xbox.this_game);
    let map = making.or_else(|| app.session.map_name()).unwrap_or_default();
    let package = if making.is_some() { app.xbox.package.clone() } else { app.working_summary().name };
    (map, app.campaign_level_picture("halo2", map), package)
}

pub(super) fn game_copy(app: &App) -> (String, Option<String>) {
    let file = app.start.file.as_deref().unwrap_or("level.map");
    (crate::web::shell::edited_name(file), app.game_copy_off().map(str::to_owned))
}

impl ExportUi {
    pub(super) fn xbox_rows(&mut self, ui: &Ui, d: &Body<'_>, app: &App, file: &str) -> Option<&'static str> {
        match app.xbox_state() {
            State::Offered(says) => {
                words::paragraph(ui, &says, tokens::LABEL, d.width());
                let waits = app.xbox_waits();
                if let Some(why) = waits {
                    feedback::explain(ui, Level::Warning, why, d.width());
                }
                waits
            }
            State::Step(doing, share) => {
                words::body(ui, doing);
                d.working(Some(share), app.xbox.elapsed(), "Open Export again to save the file.");
                Some("The level is being made")
            }
            State::Failed(why) => {
                states::failed(ui, "The level was not made", why);
                Some("The level was not made")
            }
            State::Done(made) => self.checklist(ui, made, file, d.width()),
        }
    }

    pub(super) fn modal(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
        if !app.xbox.asks {
            return;
        }
        let mut shown = true;
        let mut stop = false;
        Dialog::new(POPUP).preview().show(ui, &mut shown, |d| {
            let previous = app.xbox.this_game;
            let off = d.body_named("##xbox-rows", || self.body(ui, d, app, gpu, pictures));
            let this = app.xbox.this_game;
            // A key used to change target must never save or dismiss the new one.
            let switched = this != previous;
            if !this && matches!(app.xbox_state(), State::Step(..)) {
                let picked = d.background(Some(Button::new("xbox-export-cancel", "Stop", "Stop making the Xbox file")));
                stop = picked == Some(Foot::Other);
                return picked.is_some();
            }
            let offered = !this && matches!(app.xbox_state(), State::Offered(_));
            let verb = if offered { "Make the file" } else { "Save to downloads" };
            let picked = d.action("xbox-export", verb, false, off.as_deref());
            if switched { return false; }
            match picked {
                Some(true) if this => {
                    app.ask_export();
                    true
                }
                Some(true) if offered => {
                    app.begin_xbox();
                    false
                }
                Some(true) => {
                    app.save_xbox();
                    true
                }
                picked => picked.is_some(),
            }
        });
        if !shown {
            *self = Self::default();
            if !app.xbox.this_game && matches!(app.xbox_state(), State::Step(..)) && !stop {
                app.xbox.asks = false;
            } else {
                app.leave_xbox_export();
            }
        }
    }
}
