//! What stands over the Library's list (docs/apps/studio/frame.md, "The
//! Library"): its search, and what the list is narrowed to. The list is
//! [`super::library`]'s.

use dear_imgui_rs::Ui;

use super::kit::button::{Button, Tone};
use super::kit::{bar, field};
use super::kit::tips::{Bound, Tip};
use super::kit::tokens::{size, space};
use super::kit::touch::tight;
use crate::theme;

/// Search Left follows the user's shortcut settings, including an unbound command.
pub(super) fn hint(words: &str) -> String {
    let chord = Bound::Shell(crate::app::shortcuts::Command::SearchLeft).chord();
    if chord.is_empty() { words.to_owned() } else { format!("{words} ({chord})") }
}

/// The Library's search, `width` wide. `whose` says in the empty field
/// which tags it looks through. `focus` gives it the keyboard.
pub(super) fn search(ui: &Ui, whose: &str, words: &mut String, focus: bool, width: f32) {
    let does = if cfg!(feature = "native") {
        "Words of the name, the path or the class. map:name keeps one level's tags, h1 and h3 the converted ones"
    } else {
        "Words of the name, the path or the class. bipd: keeps one class, and in All levels map:name keeps one level's tags"
    };
    let tip = Tip::new("Search the tags", does).key(Bound::Own("Cmd+F"));
    tight(ui, || {
        if focus {
            ui.set_keyboard_focus_here();
        }
        field::search(ui, "library-text-here", tip, &hint(whose), words, width.max(size::SEARCH));
    });
}

/// A line over the list that says what it is narrowed to, and the link
/// that shows every tag again. Whether it was pressed.
pub(super) fn narrowed(ui: &Ui, words: &str) -> bool {
    let width = ui.content_region_avail()[0];
    let all = Button::new("library-every", "Show all", "Clears the search and the filters").tone(Tone::Link).beside_field();
    let link = all.natural(ui);
    let room = (width - link - 2.0 * space::ICON - space::WORD).max(0.0);
    let mut hit = false;
    bar::pane_tools(ui, width, link, |end| match end {
        bar::End::Left => bar::said(ui, &crate::ui::kit::words::fit(ui, words, room)),
        bar::End::Right => hit = bar::centred(ui, size::FIELD, || all.show(ui)),
    });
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
