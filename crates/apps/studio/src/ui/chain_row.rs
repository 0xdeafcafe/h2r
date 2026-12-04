//! The chain row of the bar (docs/apps/studio/frame.md, "Chain"): Here and
//! its Levels menu, then one tab per hop, the one whose bench shows filled
//! and underlined in its type's colour. A click on a link restores it
//! (nothing closes); hovering a link is the peek. The row is navigation
//! only ("Controls"): no actions and no read-outs; the edit strip is the
//! Bench header's. The row only reads the chain: hops come from
//! `chain.open` and the references' own clicks.

use dear_imgui_rs::{Condition, Ui, WindowFlags};

use crate::app::App;
use crate::app::frame::{self, NodeType};
use super::controls;
use crate::theme;

/// Draw the row from the cursor, `avail` points wide.
pub(super) fn draw(ui: &Ui, app: &mut App) {
    let index = app.index().ok();
    let ix = index.as_deref();
    let here = app.loaded_map().map(str::to_owned);
    let at_here = app.frame.chain.cursor.is_none();
    // What Space peeks is the chip the mouse is over, as this frame draws it.
    app.frame.hovered = None;

    // Here: the open level, or the repository when none is open. Its menu
    // changes level or picks the Repository.
    let label = format!("Here: {}", here.as_deref().unwrap_or("Repository"));
    if controls::tab(ui, &label, "chain-here", at_here) {
        app.frame.chain.restore(None);
    }
    ui.set_item_tooltip("Here: the level you stand in, or the repository when none is open");
    ui.same_line_with_spacing(0.0, 2.0);
    if let Some(_p) = controls::menu(ui, "Levels", "chain-here-menu", "Change level, or stand in the Repository") {
        here_menu(ui, app, here.as_deref());
    }

    let links: Vec<_> = app.frame.chain.links.clone();
    let cursor = app.frame.chain.cursor;
    let package = app.edit_target();
    let style = ui.clone_style();
    let pad = style.frame_padding()[0] * 2.0;
    let spacing = style.item_spacing()[0];
    let edge = ui.window_size()[0] - super::bar::EDGE;
    let separator = ui.calc_text_size(">")[0] + 2.0 * spacing;
    // A link that follows keeps at least a short stub of room.
    let stub = ui.calc_text_size(format!("[M] {}", controls::ELLIPSIS))[0] + pad + separator;
    for (i, link) in links.iter().enumerate() {
        ui.same_line();
        ui.text_disabled(">");
        ui.same_line();
        let t = NodeType::of(&link.address);
        let full = format!("[{}] {}", t.mark, frame::display_name(&link.address, here.as_deref()));
        let behind = (links.len() - 1 - i) as f32;
        let room = edge - ui.cursor_pos()[0] - behind * stub - pad;
        let text = controls::fit_text(ui, &full, room.max(0.0));
        // The link whose bench shows keeps its colour; those behind it
        // (and those ahead, after a back) are drawn in grey.
        if controls::tab_coloured(ui, &text, &format!("chain-link-{i}"), cursor == Some(i), t.colour()) {
            app.frame.chain.restore(Some(i));
        }
        if ui.is_item_hovered() {
            app.frame.hovered = Some(link.address.clone());
            let p = frame::peek(&link.address, ix, &link.scope, package.as_deref(), here.as_deref());
            let peek = frame::peek_text(&p);
            ui.set_item_tooltip(if text == full { peek } else { format!("{full} · {peek}") });
        }
    }
}

/// The Here menu: the Repository, then every level of the source.
fn here_menu(ui: &Ui, app: &mut App, here: Option<&str>) {
    if ui.menu_item_enabled_selected_no_shortcut("Repository###here-repository", here.is_none(), true)
        && here.is_some()
    {
        app.dispatch(crate::app::Action::CloseDoc(crate::app::Doc::Map));
        app.frame.chain.restore(None);
    }
    ui.separator();
    let mut pick = None;
    {
        let mut maps = app.halo2_map_entries();
        maps.extend(app.halo1_map_entries());
        if maps.is_empty() {
            ui.text_disabled("Open a disc or a map to stand in a level");
        }
        for m in &maps {
            let on = here.is_some_and(|h| h.eq_ignore_ascii_case(m.stem));
            if ui.menu_item_enabled_selected_no_shortcut(format!("{}  {}###here-{}", m.stem, m.label, m.stem), on, true)
                && !on
            {
                pick = Some((m.stem.to_owned(), m.halo1));
            }
        }
    }
    if let Some((stem, halo1)) = pick {
        app.frame.chain.restore(None);
        app.dispatch(if halo1 {
            crate::app::Action::SelectHalo1Map(stem)
        } else {
            crate::app::Action::SelectMap(stem)
        });
    }
}

/// The card of Space on a chip (`frame::peek_text`), under the bar. It
/// reads the node and moves nothing; Space or Esc closes it.
pub(super) fn peek_card(ui: &Ui, app: &mut App) {
    let Some(address) = app.frame.peek.clone() else {
        return;
    };
    let index = app.index().ok();
    let here = app.loaded_map().map(str::to_owned);
    let package = app.edit_target();
    let scope = frame::scope_for(&app.frame.chain, here.as_deref(), None);
    let peek = frame::peek(&address, index.as_deref(), &scope, package.as_deref(), here.as_deref());
    let pos = ui.main_viewport().work_pos();
    let flags = WindowFlags::NO_DECORATION
        | WindowFlags::ALWAYS_AUTO_RESIZE
        | WindowFlags::NO_SAVED_SETTINGS
        | WindowFlags::NO_FOCUS_ON_APPEARING
        | WindowFlags::NO_NAV_FOCUS;
    ui.window("##studio-peek")
        .flags(flags)
        .position([pos[0] + 10.0, pos[1] + 3.0 * theme::BAR], Condition::Always)
        .build(|| {
            ui.text(frame::peek_text(&peek));
            ui.separator();
            ui.text_disabled("Space or Esc: close");
        });
}
