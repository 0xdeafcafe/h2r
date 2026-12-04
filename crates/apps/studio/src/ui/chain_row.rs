//! The chain row of the bar (docs/apps/studio/frame.md, "Chain"): Here, then
//! one chip per hop, the one whose bench shows in its type's colour. A click
//! on a link restores it (nothing closes); hovering a link is the peek; the
//! bench's edit strip ends the row. The row only reads the chain: hops come
//! from `chain.open` and the references' own clicks.

use dear_imgui_rs::{StyleColor, Ui};

use crate::app::App;
use crate::app::frame::{self, NodeType};
use crate::theme;

/// Draw the row from the cursor, `avail` points wide.
pub(super) fn draw(ui: &Ui, app: &mut App, avail: f32) {
    let index = app.index().ok();
    let ix = index.as_deref();
    let here = app.loaded_map().map(str::to_owned);
    let at_here = app.frame.chain.cursor.is_none();

    // Here: the open level, or the repository when none is open.
    let label = format!("Here: {}###chain-here", here.as_deref().unwrap_or("Repository"));
    let tone = at_here.then(|| ui.push_style_color(StyleColor::Button, theme::ACCENT));
    if ui.button(&label) {
        app.frame.chain.restore(None);
    }
    drop(tone);
    ui.set_item_tooltip("Here: the level you stand in, or the repository when none is open");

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
