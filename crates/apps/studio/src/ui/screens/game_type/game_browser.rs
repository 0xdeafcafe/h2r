//! What stands for `game.rs` in the browser. No game is on the line there, so
//! the page has no pane of one and nothing that puts the script in it.

use dear_imgui_rs::Ui;

use super::options;
use crate::app::rules_edit::RulesEditor;
use crate::app::{App, Doc};
use crate::ui::kit::layout::Dock;
use crate::ui::shell::{Cx, Pane};

/// The key and the text's own link still ask for it: they are told why not.
pub(super) fn reload(app: &mut App) {
    if let Some(why) = app.in_game_off(Doc::Rules) {
        app.info(why);
    }
}

pub(super) fn steps(_: &Ui, _: &App) {}

pub(super) fn restart(_: &Ui, _: &mut App) {}

pub(super) fn restart_width(_: &Ui, _: &App) -> f32 {
    0.0
}

pub(super) fn rows(_: &Ui, _: &mut App) {}

pub(super) fn strip(_: &mut Cx<'_, '_>, _: &mut Dock<'_>) {}

pub(super) fn restarted(_: &RulesEditor) -> Option<String> {
    None
}

pub(super) fn pane() -> Option<Pane> {
    None
}

pub(super) fn draw(_: &mut Cx<'_, '_>, _: &mut options::Side) {}
