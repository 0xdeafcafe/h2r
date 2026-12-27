//! What stands over the Library's list (docs/apps/studio/frame.md, "The
//! Library"): its search, and what the list is narrowed to. The list is
//! [`super::library`]'s.

use dear_imgui_rs::Ui;

use super::kit::button::{Button, Tone};
use super::kit::field;
use super::kit::tips::{Bound, Tip};
use super::kit::tokens::{self as t, size, space};
use super::kit::touch::{end_at, text};
use crate::theme;

/// The room at each side of what is not a row.
const SIDE: f32 = space::ICON;

/// The search `id`, across the pane but for `right` at its end. `focus`
/// gives it the keyboard.
pub(super) fn search(ui: &Ui, id: &str, words: &mut String, focus: bool, right: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let width = ui.content_region_avail()[0] - 2.0 * SIDE - right;
    ui.set_cursor_screen_pos([x + SIDE, y]);
    if focus {
        ui.set_keyboard_focus_here();
    }
    let does = if cfg!(feature = "native") {
        "Words of the name, the path or the class. map:name keeps one level's tags, h1 and h3 the converted ones"
    } else {
        "Words of the name, the path or the class. bipd: keeps one class, and in All levels map:name keeps one level's tags"
    };
    let tip = Tip::new("Search the tags", does).key(Bound::Own("Cmd+F"));
    field::search(ui, id, tip, "Search the Library", words, width.max(size::SEARCH));
    end_at(ui, [x, y + size::SEARCH + space::ICON]);
}

/// A line over the list that says what it is narrowed to, and the link
/// that shows every tag again. Whether it was pressed.
pub(super) fn narrowed(ui: &Ui, words: &str) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let width = ui.content_region_avail()[0];
    let all = Button::new("library-every", "Show all", "Clears the search and the filters").tone(Tone::Link).beside_field();
    let link = all.natural(ui);
    text(ui, &theme::paint(), x + space::EDGE, y, size::FORM_ROW, (width - link - 2.0 * space::EDGE).max(0.0), t::DIM, words);
    ui.set_cursor_screen_pos([x + width - link - SIDE, y + 1.0]);
    let hit = all.show(ui);
    end_at(ui, [x, y + size::FORM_ROW]);
    hit
}

/// The height a list has.
pub(super) fn list_height(ui: &Ui) -> f32 {
    ui.content_region_avail()[1].floor().max(size::ROW)
}

/// Scroll the list so that row `at` is in view, a little above its middle.
pub(super) fn scroll_to(ui: &Ui, at: usize) {
    ui.set_scroll_y((at as f32 * size::ROW - ui.window_size()[1] * 0.4).max(0.0));
}
