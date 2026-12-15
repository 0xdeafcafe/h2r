//! Game content (docs/apps/studio/game-setup.md, "Game content"): every
//! game type, one row per `.rules` file, over the whole bench.
//!
//! ```text
//! ⚔ Game content  Game types     [All|Built in|Examples|Packages]  [Search]  [Refresh]
//! ───────────────────────────────────────────────────────────────────────────────────────
//! 9 game types · 14 presets · 1 does not build
//! Name            Source       Presets     Handlers    Checks     Used by
//! Slayer          Built in     3 presets   4 handlers  Builds     Rumble Pit entry 2   ▶ ⋯
//! ```
//!
//! A click on a row opens its game type page; Open, Playtest and the row's
//! menu (Map setup, Reveal file) show on the row under the mouse.
use dear_imgui_rs::{SelectableFlags, StyleColor, TableColumnFlags, TableColumnWidth, TableRowFlags, Ui};

use crate::app::game_setup::SetupAction;
use crate::app::game_setup::game_content::{Origin, Row, RowAction};
use crate::app::{Action, App};
use crate::theme::{self, icon};
use crate::ui::controls::{self, drawer};
use crate::ui::states;

const SEARCH_W: f32 = 220.0;
/// The gap between the row's commands.
const ACT_GAP: f32 = 2.0;

fn send(actions: &mut Vec<Action>, a: SetupAction) {
    actions.push(Action::GameSetup(a));
}

/// The page: its head, the stat line, then the table or why it is empty.
pub fn page(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    head(ui, app, actions);
    let rows = app.game_content_shown();
    let all = app.game_content_cached().len();
    let query = app.game_setup.content_query.trim().to_owned();
    if rows.is_empty() {
        ui.spacing();
        if !query.is_empty() {
            if states::empty_action(ui, &format!("Nothing matches \u{201c}{query}\u{201d}"), "Clear search") {
                app.game_setup.content_query.clear();
            }
        } else if all > 0 {
            if states::empty_action(ui, "None of this kind: no local package has a game type of its own", "Show all") {
                send(actions, SetupAction::ContentOrigin(None));
            }
        } else {
            states::empty(ui, "No game types: the game's built-in scripts are missing from this build");
        }
        return;
    }
    table(ui, app, &rows, actions);
}

/// The head: the mark and the title, then the origin filter with its
/// counts, the search and Refresh; the counts of what is shown under it.
fn head(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let cached = app.game_content_cached();
    let count = |o: Option<Origin>| cached.iter().filter(|r| o.is_none_or(|k| r.origin == k)).count();
    let counts: Vec<usize> = std::iter::once(None).chain(Origin::ALL.map(Some)).map(count).collect();
    let presets: usize = cached.iter().map(|r| r.presets.len()).sum();
    let broken = cached.iter().filter(|r| !r.ok).count();
    let used = cached.iter().filter(|r| !r.used_by.is_empty()).count();
    let total = cached.len();
    let labels = ["All", Origin::BuiltIn.plural(), Origin::Example.plural(), Origin::Package.plural()];
    let options: Vec<drawer::Segment<'_>> = labels.iter().zip(&counts).map(|(l, n)| (*l, Some(*n))).collect();
    let selected = app.game_setup.content_origin.map_or(0, |o| 1 + Origin::ALL.iter().position(|k| *k == o).unwrap_or(0));
    let acts = [drawer::Act::button("Refresh", "content-refresh", theme::ButtonKind::Ghost)
        .tip("Read the built-in scripts and the packages' game types again")];
    use controls::page_head::{GAP, acts_width, filter_width};
    let right = filter_width(ui, &options) + SEARCH_W + acts_width(ui, &acts) + 2.0 * GAP;
    let mut band = controls::page_head(ui, (icon::SWORDS, theme::DIM), "Game content", "Game types", right);
    if let Some(i) = band.filter("content-origin", &options, selected) {
        send(actions, SetupAction::ContentOrigin(i.checked_sub(1).map(|i| Origin::ALL[i])));
    }
    band.search("content-search", "Search game types", &mut app.game_setup.content_query, SEARCH_W);
    let pressed = band.acts(&acts);
    band.end();
    if pressed == Some(0) {
        send(actions, SetupAction::ContentRefresh);
    }
    let shown = app.game_content_shown().len();
    let mut parts = Vec::new();
    if shown != total {
        parts.push((format!("{shown} of {total} shown"), theme::TEXT));
    }
    parts.push((if total == 1 { "1 game type".to_owned() } else { format!("{total} game types") }, theme::DIM));
    parts.push((if presets == 1 { "1 preset".to_owned() } else { format!("{presets} presets") }, theme::DIM));
    if used > 0 {
        parts.push((format!("{used} in playlists"), theme::DIM));
    }
    if broken > 0 {
        parts.push((if broken == 1 { "1 does not build".to_owned() } else { format!("{broken} do not build") }, theme::ERROR));
    }
    controls::stat_line(ui, &parts);
}

/// `text` fitted to the room left in its cell, in `ink`; the whole text is
/// its tooltip when it was cut.
fn cell(ui: &Ui, text: &str, ink: [f32; 4], room: f32) {
    let shown = controls::fit_text(ui, text, room.max(8.0));
    ui.text_colored(ink, &shown);
    if shown != text && ui.is_item_hovered() {
        ui.set_item_tooltip(controls::tooltip(text));
    }
}

/// The width the row's commands take at the end of its last cell.
fn acts_w(size: f32) -> f32 {
    3.0 * size + 2.0 * ACT_GAP
}

/// The table: a row per game type, its facts in columns; the commands of
/// the row under the mouse at the end of it.
fn table(ui: &Ui, app: &mut App, rows: &[Row], actions: &mut Vec<Action>) {
    let row_h = theme::control_h();
    let size = row_h - 4.0;
    let Some(_t) = ui.begin_table_with_flags("##game-content-table", 6, theme::table_flags()) else { return };
    ui.table_setup_column("Name", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(2.4)));
    ui.table_setup_column("Source", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.3)));
    ui.table_setup_column("Presets", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(0.9)));
    ui.table_setup_column("Handlers", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(0.9)));
    ui.table_setup_column("Checks", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(0.9)));
    ui.table_setup_column("Used by", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.9)));
    theme::table_head(ui, &[]);
    for r in rows {
        ui.table_next_row_with_flags(TableRowFlags::NONE, row_h);
        ui.table_next_column();
        let menu = format!("##content-more-{}-menu", r.id);
        let name_room = ui.content_region_avail()[0].max(8.0);
        let open = {
            // The name is painted over it, cut to its column.
            let _hidden = ui.push_style_color(StyleColor::Text, theme::HIDDEN_TEXT);
            ui.selectable_config(format!("{}###content-row-{}", r.title, r.id))
                .flags(SelectableFlags::SPAN_ALL_COLUMNS | SelectableFlags::ALLOW_OVERLAP)
                .size([0.0, row_h])
                .build()
        };
        let (lo, hi) = (ui.item_rect_min(), ui.item_rect_max());
        let hot = (ui.is_window_hovered() && ui.is_mouse_hovering_rect(lo, hi)) || ui.is_popup_open(&menu);
        if ui.is_item_hovered() && app.game_content_replaces(r, RowAction::Open).is_some() {
            ui.set_item_tooltip("The open script has unsaved edits: you will be asked to save or discard them first");
        }
        if open {
            send(actions, SetupAction::ContentOpen { id: r.id.clone(), act: RowAction::Open });
        }
        let text_y = lo[1] + ((row_h - ui.text_line_height()) * 0.5).round();
        let place = |ui: &Ui| {
            let x = ui.cursor_screen_pos()[0];
            ui.set_cursor_screen_pos([x, text_y]);
        };
        // Name: drawn over the row's selectable, which takes the cell.
        {
            let shown = controls::fit_text(ui, &r.title, name_room);
            ui.get_window_draw_list().add_text([lo[0], text_y], theme::TEXT, &shown);
            if shown != r.title && ui.is_item_hovered() {
                ui.set_item_tooltip(controls::tooltip(&r.title));
            }
        }
        ui.table_next_column();
        place(ui);
        cell(ui, &r.source, theme::DIM, ui.content_region_avail()[0]);
        ui.table_next_column();
        place(ui);
        let ink = if r.presets.is_empty() { theme::FAINT } else { theme::TEXT };
        cell(ui, &r.presets_text(), ink, ui.content_region_avail()[0]);
        if !r.presets.is_empty() && ui.is_item_hovered() {
            ui.set_item_tooltip(controls::tooltip(&r.presets.join(", ")));
        }
        ui.table_next_column();
        place(ui);
        cell(ui, &r.handlers_text(), if r.handlers == 0 { theme::FAINT } else { theme::DIM }, ui.content_region_avail()[0]);
        ui.table_next_column();
        {
            let x = ui.cursor_screen_pos()[0];
            ui.set_cursor_screen_pos([x, lo[1] + ((row_h - 18.0) * 0.5).round()]);
            let (ink, word) = if r.ok { (theme::OK, "Builds") } else { (theme::ERROR, "Problems") };
            theme::badge(ui, ink, word);
            if ui.is_item_hovered() {
                ui.set_item_tooltip(controls::tooltip(&r.checks));
            }
        }
        ui.table_next_column();
        let [x, _] = ui.cursor_screen_pos();
        let room = ui.content_region_avail()[0];
        ui.set_cursor_screen_pos([x, text_y]);
        let text_room = if hot { room - acts_w(size) - 8.0 } else { room };
        let used = r.used_text();
        cell(ui, &used, if r.used_by.is_empty() { theme::FAINT } else { theme::DIM }, text_room);
        if r.used_by.len() > 1 && ui.is_item_hovered() {
            ui.set_item_tooltip(controls::tooltip(&r.used_by.join("\n")));
        }
        if hot {
            row_acts(ui, app, r, [x + room - acts_w(size), lo[1] + ((row_h - size) * 0.5).round()], size, &menu, actions);
        }
    }
}

/// The row's commands at `at`: Open, Playtest, and the menu of the rest.
fn row_acts(ui: &Ui, app: &mut App, r: &Row, at: [f32; 2], size: f32, menu: &str, actions: &mut Vec<Action>) {
    let mut x = at[0];
    for (act, glyph) in [(RowAction::Open, icon::FOLDER_OPEN), (RowAction::Playtest, icon::PLAY)] {
        ui.set_cursor_screen_pos([x, at[1]]);
        let why = app.game_content_refusal(r, act);
        let tip = why.clone().unwrap_or_else(|| act.label().to_owned());
        let clicked = {
            let _off = ui.begin_disabled_with_cond(why.is_some());
            theme::icon_button_sized(ui, glyph, &format!("content-{}-{}", act.word(), r.id), "", false, size)
        };
        if ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
            ui.set_item_tooltip(controls::tooltip(&tip));
        }
        if clicked && why.is_none() {
            send(actions, SetupAction::ContentOpen { id: r.id.clone(), act });
        }
        x += size + ACT_GAP;
    }
    ui.set_cursor_screen_pos([x, at[1]]);
    let id = format!("content-more-{}", r.id);
    if theme::more_button(ui, &id, "More", size) {
        controls::open_popup_below(ui, menu);
    }
    if let Some(_list) = controls::begin_popup_below(ui, menu) {
        let rest: Vec<RowAction> = r.actions.iter().copied().filter(|a| matches!(a, RowAction::MapSetup | RowAction::Reveal)).collect();
        if rest.is_empty() {
            ui.text_disabled("Nothing else for this game type");
        }
        for act in rest {
            let why = app.game_content_refusal(r, act);
            let picked = {
                let _off = ui.begin_disabled_with_cond(why.is_some());
                ui.selectable(format!("{}##{id}-{}", act.label(), act.word()))
            };
            if let Some(why) = &why
                && ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED)
            {
                ui.set_item_tooltip(controls::tooltip(why));
            }
            if picked && why.is_none() {
                send(actions, SetupAction::ContentOpen { id: r.id.clone(), act });
            }
        }
    }
}
