//! The Tag Explorer's frame (docs/apps/studio/frame.md, "The tag library
//! sidebar"): what stands over its list whichever tags it lists. A row of
//! tools, the search, and what the list is narrowed to: every tag, the open
//! level's, or the changed ones. The lists are [`super::library`] and
//! [`super::sidebar_tags`].

use dear_imgui_rs::Ui;

use super::kit::button::{Button, Tone, Tool};
use super::kit::field;
use super::kit::icon::Icon;
use super::kit::menu;
use super::kit::tabs;
use super::kit::tips::{Bound, Tip};
use super::kit::tokens::{self as t, size, space};
use super::kit::touch::{end_at, text};
use crate::app::App;
use crate::app::frame::LibraryScope;
use crate::theme;

/// What a tool over the list asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ask {
    /// Every tag again: the words and what narrows the list go.
    All,
    /// Read the tags again.
    Refresh,
    /// Open the folders of the tag in front and go to it.
    Reveal,
    New,
}

const FILTERS: &str = "##tag-explorer-filters";

/// The room at each side of what is not a row.
const SIDE: f32 = space::ICON;

/// The row of tools. `narrowed` lights the filter, whose menu's rows are
/// `filters`; `reveal` is why there is no tag to go to.
pub(super) fn tools(ui: &Ui, narrowed: bool, reveal: Option<&str>, filters: impl FnOnce(&Ui)) -> Option<Ask> {
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + SIDE, y + 2.0]);
    let mut ask = None;
    if Tool::new("tag-explorer-all", Icon::Home, "Show every tag", "Clears the search and the filters").show(ui) {
        ask = Some(Ask::All);
    }
    ui.same_line_with_spacing(0.0, 0.0);
    if Tool::new("tag-explorer-refresh", Icon::Refresh, "Refresh", "Reads the tags again").show(ui) {
        ask = Some(Ask::Refresh);
    }
    ui.same_line_with_spacing(0.0, 0.0);
    if Tool::new("tag-explorer-filter", Icon::Filter, "What the list shows", "Classes, and how the tags are arranged").on(narrowed).more().show(ui) {
        menu::open_below(ui, FILTERS, false);
    }
    if let Some(_list) = menu::popup(ui, FILTERS) {
        filters(ui);
    }
    ui.same_line_with_spacing(0.0, 0.0);
    if Tool::new("tag-explorer-reveal", Icon::FolderOpen, "Go to the open tag", "Opens its folders and shows it in the tree").off(reveal).show(ui) {
        ask = Some(Ask::Reveal);
    }
    ui.same_line_with_spacing(0.0, 0.0);
    if Tool::new("tag-explorer-new", Icon::New, "New tag", "Makes a tag, beside the one picked").show(ui) {
        ask = Some(Ask::New);
    }
    end_at(ui, [x, y + size::TOOL + space::ICON]);
    ask
}

/// The search `id`, across the pane. `focus` gives it the keyboard.
pub(super) fn search(ui: &Ui, id: &str, words: &mut String, focus: bool) {
    let [x, y] = ui.cursor_screen_pos();
    let width = ui.content_region_avail()[0] - 2.0 * SIDE;
    ui.set_cursor_screen_pos([x + SIDE, y]);
    if focus {
        ui.set_keyboard_focus_here();
    }
    let does = "Words of the name, the path or the class. map:name keeps one level's tags, h1 and h3 the converted ones";
    let tip = Tip::new("Search the tags", does).key(Bound::Own("Cmd+F"));
    field::search(ui, id, tip, "Search Tag Explorer", words, width.max(size::SEARCH));
    end_at(ui, [x, y + size::SEARCH + space::ICON]);
}

/// What the list is narrowed to, `changed` being how many tags are changed.
pub(super) fn scopes(ui: &Ui, app: &mut App, changed: usize) {
    const ORDER: [LibraryScope; 3] = [LibraryScope::Everything, LibraryScope::Scenario, LibraryScope::Changed];
    let level = app.session.is_open().then(|| crate::app::places::here_map(app)).flatten();
    let off = level.is_none().then_some("Open a level first");
    let level = level.unwrap_or_else(|| "Level".to_owned());
    let changed = if changed == 0 { "Changed".to_owned() } else { format!("Changed {}", super::library::grouped(changed)) };
    let words = [("All tags", None), (level.as_str(), off), (changed.as_str(), None)];
    let on = ORDER.iter().position(|s| *s == app.library_scope()).unwrap_or(ORDER.len());
    let width = ui.content_region_avail()[0];
    if let Some(n) = tabs::scope_tabs(ui, "tag-library-scope", &words, on, Some(1), width) {
        app.set_library_scope(ORDER[n]);
    }
}

/// A line over the list that says what it is narrowed to, and the link
/// that shows every tag again. Whether it was pressed.
pub(super) fn narrowed(ui: &Ui, words: &str) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let width = ui.content_region_avail()[0];
    let all = Button::new("tag-explorer-every", "Show all", "Clears the search and the filters").tone(Tone::Link).beside_field();
    let link = all.natural(ui);
    text(ui, &theme::paint(), x + space::EDGE, y, size::FORM_ROW, (width - link - 2.0 * space::EDGE).max(0.0), t::DIM, words);
    ui.set_cursor_screen_pos([x + width - link - SIDE, y + 1.0]);
    let hit = all.show(ui);
    end_at(ui, [x, y + size::FORM_ROW]);
    hit
}

/// A heading among the rows, as high as one.
pub(super) fn heading(ui: &Ui, words: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let room = ui.content_region_avail()[0] - space::EDGE;
    text(ui, &theme::paint(), x + space::EDGE, y, size::ROW, room, t::DIM, words);
    end_at(ui, [x, y + size::ROW]);
}

/// The height a list has, `foot` left under it.
pub(super) fn list_height(ui: &Ui, foot: f32) -> f32 {
    (ui.content_region_avail()[1] - foot).floor().max(size::ROW)
}

/// Scroll the list so that row `at` is in view, a little above its middle.
pub(super) fn scroll_to(ui: &Ui, at: usize) {
    ui.set_scroll_y((at as f32 * size::ROW - ui.window_size()[1] * 0.4).max(0.0));
}
