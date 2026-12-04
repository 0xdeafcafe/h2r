//! The chain row of the bar (docs/apps/studio/frame.md, "Chain"): Here, then
//! one chip per hop, the one whose bench shows in its type's colour. A click
//! on a link restores it (nothing closes); hovering a link is the peek; the
//! bench's edit strip ends the row. The row only reads the chain: hops come
//! from `chain.open` and the references' own clicks.

use dear_imgui_rs::{Condition, StyleColor, Ui, WindowFlags};

use crate::app::App;
use crate::app::frame::{self, NodeType};
use crate::theme;

/// Draw the row from the cursor, `avail` points wide.
pub(super) fn draw(ui: &Ui, app: &mut App, avail: f32) {
    let index = app.index().ok();
    let ix = index.as_deref();
    let here = app.loaded_map().map(str::to_owned);
    let at_here = app.frame.chain.cursor.is_none();
    // What Space peeks is the chip the mouse is over, as this frame draws it.
    app.frame.hovered = None;

    // Here: the open level, or the repository when none is open. Its menu
    // changes level or picks the Repository.
    let label = format!("HERE {}###chain-here", here.as_deref().unwrap_or("Repository"));
    let tone = at_here.then(|| ui.push_style_color(StyleColor::Button, theme::ACCENT));
    if ui.button(&label) {
        app.frame.chain.restore(None);
    }
    drop(tone);
    ui.set_item_tooltip("Here: the level you stand in, or the repository when none is open");
    ui.same_line_with_spacing(0.0, 1.0);
    if ui.arrow_button("##chain-here-menu", dear_imgui_rs::Direction::Down) {
        ui.open_popup("##chain-here-levels");
    }
    ui.set_item_tooltip("Change level, or stand in the Repository");
    if let Some(_p) = ui.begin_popup("##chain-here-levels") {
        here_menu(ui, app, here.as_deref());
    }

    let links: Vec<_> = app.frame.chain.links.clone();
    let cursor = app.frame.chain.cursor;
    let package = app.edit_target();
    for (i, link) in links.iter().enumerate() {
        ui.same_line();
        ui.text_disabled(">");
        ui.same_line();
        let t = NodeType::of(&link.address);
        let text = format!("[{}] {}", t.mark, frame::short_name(&link.address));
        // The link whose bench shows keeps its colour; those behind it
        // (and those ahead, after a back) are drawn in grey.
        let colour = if cursor == Some(i) { t.colour() } else { theme::DIM };
        if theme::chip(ui, colour, &text, &format!("chain-link-{i}")) {
            app.frame.chain.restore(Some(i));
        }
        if ui.is_item_hovered() {
            app.frame.hovered = Some(link.address.clone());
            let p = frame::peek(&link.address, ix, &link.scope, package.as_deref(), here.as_deref());
            ui.set_item_tooltip(frame::peek_text(&p));
        }
    }

    // The edit strip of the bench in front: where an edit would go.
    if let Some(link) = app.frame.chain.current() {
        if let Some(strip) = frame::edit_strip(&link.address, ix, &link.scope, package.as_deref()) {
            let text = strip["text"].as_str().unwrap_or("").to_owned();
            let width = ui.calc_text_size(&text)[0];
            ui.same_line();
            if ui.cursor_pos()[0] + width < avail {
                if strip["level_scoped"] == true {
                    ui.text_colored(theme::WARN, &text);
                } else {
                    ui.text_disabled(&text);
                }
            }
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
