//! The **Preview** menu: **In game**, the front document's preview in the
//! one session. The item is [`Action::PreviewInGame`], the command
//! `game.preview` runs (docs/apps/studio/game-view.md).

use dear_imgui_rs::Ui;

use crate::app::{Action, App, Doc};

/// The menu's body.
pub(super) fn menu(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    let front = app.front_doc();
    let ready = in_game(app, front);
    if ui.menu_item_enabled_selected_with_shortcut("In game", "Cmd+Enter", false, ready.is_ok()) {
        if let Ok(action) = ready {
            actions.push(action);
        }
    } else {
        explain(ui, &ready);
    }
}

pub(super) fn in_game(app: &App, doc: Option<Doc>) -> Result<Action, String> {
    let doc = doc.ok_or("no document is open")?;
    app.in_game_available(doc)?;
    Ok(Action::PreviewInGame(Some(doc)))
}

pub(super) fn explain<T>(ui: &Ui, ready: &Result<T, String>) {
    if let Err(why) = ready
        && ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED)
    {
        ui.tooltip_text(why);
    }
}
