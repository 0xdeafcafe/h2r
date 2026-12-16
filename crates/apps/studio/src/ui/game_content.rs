//! Game content (docs/apps/studio/game-setup.md, "Game content"): every
//! game type, one row per `.rules` file, over the whole bench.
//!
//! ```text
//! ⚔ Game content  Game types       [All 33|Built in 28|Examples 2|Packages 3]  [Search]  [Refresh]
//! ─────────────────────────────────────────────────────────────────────────────────────────
//! 33 game types · 34 presets · 1 does not build
//! Name                     Presets                                   In playlists (while one is)
//! In your packages 3 ───────────────────────────────────────────────────────────
//! Broken rush [Doesn't build]  rules-example   —                     —
//! Team Rush  rules-example     Rush, Long rush, Practice             Rumble Pit entry 2   ▢ ▶ ⋯
//! Built in 28 ──────────────────────────────────────────────────────────────────
//! Slayer                       SWAT, Duel, Tower of Power +5         —
//! ```
//!
//! The rows are grouped by where they come from (the author's packages
//! first) while the filter shows them all, in one column at most
//! [`COLUMN_W`] wide. A click on a row opens its game type page; Open,
//! Playtest and the row's menu (Map setup, Reveal file) show on the row
//! under the mouse.
use dear_imgui_rs::{SelectableFlags, StyleColor, TableColumnFlags, TableColumnWidth, TableRowFlags, Ui};

use crate::app::game_setup::SetupAction;
use crate::app::game_setup::game_content::{Origin, Row, RowAction};
use crate::app::{Action, App};
use crate::theme::{self, icon};
use crate::ui::controls::{self, drawer};
use crate::ui::states;

/// The search's width on a wide page, and on one under [`NARROW`].
const SEARCH_W: f32 = 220.0;
const SEARCH_NARROW_W: f32 = 170.0;
const NARROW: f32 = 1000.0;
/// The widest the list runs: past it the columns only add empty room.
const COLUMN_W: f32 = 1120.0;
/// The gap between the row's commands.
const ACT_GAP: f32 = 2.0;

/// The order the groups are listed in: the author's own first.
const GROUPS: [Origin; 3] = [Origin::Package, Origin::BuiltIn, Origin::Example];

fn send(actions: &mut Vec<Action>, a: SetupAction) {
    actions.push(Action::GameSetup(a));
}

/// A group's heading.
fn group_title(o: Origin) -> &'static str {
    match o {
        Origin::Package => "In your packages",
        Origin::BuiltIn => "Built in",
        Origin::Example => "Examples",
    }
}

/// The page: its head, the stat line, then the list or why it is empty.
pub fn page(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    // The head in the list's column, so its commands end where the data does.
    controls::page_column(ui, "##game-content-head", COLUMN_W, || head(ui, app, actions));
    let rows = app.game_content_shown();
    let all = app.game_content_cached().len();
    let query = app.game_setup.content_query.trim().to_owned();
    if rows.is_empty() {
        if !query.is_empty() {
            if states::empty_action(ui, &format!("Nothing matches \u{201c}{query}\u{201d}. Search looks at names, packages and presets"), "Clear search") {
                app.game_setup.content_query.clear();
            }
        } else if all > 0 && app.game_setup.content_origin == Some(Origin::Package) {
            if states::empty_action(
                ui,
                "No game types in your packages yet. Open a built-in one and save a copy, or start one in Rules",
                "Show all",
            ) {
                send(actions, SetupAction::ContentOrigin(None));
            }
        } else if all > 0 {
            if states::empty_action(ui, "None of this kind", "Show all") {
                send(actions, SetupAction::ContentOrigin(None));
            }
        } else {
            states::empty(ui, "No game types. This build has none of the game's built-in scripts");
        }
        return;
    }
    let grouped = app.game_setup.content_origin.is_none();
    // In playlists only while a playlist names one of them.
    let used = app.game_content_cached().iter().any(|r| !r.used_by.is_empty());
    controls::page_column(ui, "##game-content-column", COLUMN_W, || {
        if !grouped {
            table(ui, app, "all", &rows, true, used, actions);
            return;
        }
        let mut first = true;
        for o in GROUPS {
            let of: Vec<Row> = rows.iter().filter(|r| r.origin == o).cloned().collect();
            if of.is_empty() {
                continue;
            }
            if first {
                head_row(ui, used);
            }
            drawer::section(ui, group_title(o), Some(of.len()));
            table(ui, app, o.word(), &of, false, used, actions);
            first = false;
        }
    });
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
        .tip("Read the built-in game types and your packages' again")];
    use controls::page_head::{GAP, acts_width, filter_width};
    let search_w = if ui.content_region_avail()[0] < NARROW { SEARCH_NARROW_W } else { SEARCH_W };
    let right = filter_width(ui, &options) + search_w + acts_width(ui, &acts) + 2.0 * GAP;
    let mut band = controls::page_head(ui, (icon::SWORDS, theme::DIM), "Game content", "Game types", right);
    if let Some(i) = band.filter("content-origin", &options, selected) {
        send(actions, SetupAction::ContentOrigin(i.checked_sub(1).map(|i| Origin::ALL[i])));
    }
    band.search("content-search", "Search game types", &mut app.game_setup.content_query, search_w);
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
        parts.push((if broken == 1 { "1 doesn't build".to_owned() } else { format!("{broken} don't build") }, theme::ERROR));
    }
    controls::stat_line(ui, &parts);
}

/// The columns, the same in every group's table: the same weights over
/// the same width give the same edges. In playlists only while a playlist
/// names one of the game types.
fn columns(ui: &Ui, playlists: bool) {
    ui.table_setup_column("Name", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(2.2)));
    ui.table_setup_column("Presets", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(2.6)));
    if playlists {
        ui.table_setup_column("In playlists", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.6)));
    }
}

fn column_count(playlists: bool) -> usize {
    if playlists { 3 } else { 2 }
}

/// The columns' names once, over the first group.
fn head_row(ui: &Ui, playlists: bool) {
    let Some(_t) = ui.begin_table_with_flags("##game-content-head", column_count(playlists), theme::table_flags()) else { return };
    columns(ui, playlists);
    theme::table_head(ui, &[]);
}

/// `text` fitted to `room` at `at`, in `ink`. The width drawn.
fn paint_cut(ui: &Ui, at: [f32; 2], text: &str, ink: [f32; 4], room: f32) -> f32 {
    let shown = controls::fit_text(ui, text, room.max(8.0));
    theme::paint().add_text(at, ink, &shown);
    ui.calc_text_size(&shown)[0]
}

/// A row's presets in `room`: as many names as fit, then how many more
/// (`SWAT, Duel, Tower of Power +5`); a dash for none.
pub(crate) fn presets_fit(ui: &Ui, names: &[String], room: f32) -> String {
    if names.is_empty() {
        return "\u{2014}".into();
    }
    let mut shown = String::new();
    for (i, name) in names.iter().enumerate() {
        let next = if shown.is_empty() { name.clone() } else { format!("{shown}, {name}") };
        let left = names.len() - i - 1;
        let tail = if left > 0 { format!(" +{left}") } else { String::new() };
        if ui.calc_text_size(&format!("{next}{tail}"))[0] > room {
            let more = names.len() - i;
            return if shown.is_empty() { controls::fit_text(ui, &format!("{name} +{}", more - 1), room) } else { format!("{shown} +{more}") };
        }
        shown = next;
    }
    shown
}

/// The width the row's commands take at the end of its last cell.
fn acts_w(size: f32) -> f32 {
    3.0 * size + 2.0 * ACT_GAP
}

/// One group's table: a row per game type; the commands of the row under
/// the mouse at the end of it. `header` draws the columns' names first.
fn table(ui: &Ui, app: &mut App, id: &str, rows: &[Row], header: bool, playlists: bool, actions: &mut Vec<Action>) {
    let row_h = theme::control_h();
    let size = row_h - 4.0;
    let Some(_t) = ui.begin_table_with_flags(format!("##game-content-{id}"), column_count(playlists), theme::table_flags()) else { return };
    columns(ui, playlists);
    if header {
        theme::table_head(ui, &[]);
    }
    for r in rows {
        ui.table_next_row_with_flags(TableRowFlags::NONE, row_h);
        ui.table_next_column();
        let menu = format!("##content-more-{}-menu", r.id);
        let name_room = ui.content_region_avail()[0].max(8.0);
        let open = {
            // The cells are painted over it.
            let _hidden = ui.push_style_color(StyleColor::Text, theme::HIDDEN_TEXT);
            ui.selectable_config(format!("{}###content-row-{}", r.title, r.id))
                .flags(SelectableFlags::SPAN_ALL_COLUMNS | SelectableFlags::ALLOW_OVERLAP)
                .size([0.0, row_h])
                .build()
        };
        let (lo, hi) = (ui.item_rect_min(), ui.item_rect_max());
        let hot = (ui.is_window_hovered() && ui.is_mouse_hovering_rect(lo, hi)) || ui.is_popup_open(&menu);
        let row_hovered = ui.is_item_hovered();
        if row_hovered && app.game_content_replaces(r, RowAction::Open).is_some() {
            ui.set_item_tooltip("The open game type has unsaved changes: you'll be asked to save or discard them first");
        }
        if open {
            send(actions, SetupAction::ContentOpen { id: r.id.clone(), act: RowAction::Open });
        }
        let text_y = lo[1] + ((row_h - ui.text_line_height()) * 0.5).round();
        // Name: the title, a Doesn't build mark, a package's id faint.
        {
            let x = lo[0];
            let mark = (!r.ok).then_some("Doesn't build");
            let mark_w = mark.map_or(0.0, |m| theme::caption_width(ui, m) + 2.0 * theme::BADGE_PAD + 8.0);
            let meta = (r.origin == Origin::Package).then(|| r.source.trim_start_matches("Package ").to_owned());
            let meta_w = meta.as_deref().map_or(0.0, |m| ui.calc_text_size(m)[0].min(name_room * 0.4) + 10.0);
            let title_w = paint_cut(ui, [x, text_y], &r.title, theme::TEXT, name_room - mark_w - meta_w);
            let mut at = x + title_w + 8.0;
            if let Some(m) = mark {
                let pill_y = lo[1] + ((row_h - 18.0) * 0.5).round();
                at += theme::pill_at(ui, [at, pill_y], theme::ERROR, m) + 10.0;
                if row_hovered && ui.is_mouse_hovering_rect([x, lo[1]], [at, hi[1]]) {
                    ui.set_item_tooltip(controls::tooltip(&r.checks));
                }
            } else {
                at += 2.0;
            }
            if let Some(m) = &meta {
                paint_cut(ui, [at, text_y], m, theme::FAINT, (x + name_room - at).max(8.0));
            }
            if row_hovered && mark.is_none() && ui.is_mouse_hovering_rect([x, lo[1]], [x + title_w, hi[1]]) && title_w + 1.0 < ui.calc_text_size(&r.title)[0] {
                ui.set_item_tooltip(controls::tooltip(&r.title));
            }
        }
        // The last column leaves the row's commands their room while hot.
        let room_in = |ui: &Ui, last: bool| {
            let room = ui.content_region_avail()[0];
            if hot && last { room - acts_w(size) - 8.0 } else { room }
        };
        ui.table_next_column();
        let [mut x, _] = ui.cursor_screen_pos();
        let mut room = ui.content_region_avail()[0];
        {
            let text_room = room_in(ui, !playlists);
            let text = presets_fit(ui, &r.presets, text_room);
            let ink = if r.presets.is_empty() { theme::FAINT } else { theme::TEXT };
            theme::paint().add_text([x, text_y], ink, &text);
            if row_hovered && !r.presets.is_empty() && ui.is_mouse_hovering_rect([x, lo[1]], [x + text_room, hi[1]]) {
                ui.set_item_tooltip(controls::tooltip(&r.presets.join(", ")));
            }
        }
        if playlists {
            ui.table_next_column();
            [x, _] = ui.cursor_screen_pos();
            room = ui.content_region_avail()[0];
            let text_room = room_in(ui, true);
            let used = r.used_text();
            paint_cut(ui, [x, text_y], &used, if r.used_by.is_empty() { theme::FAINT } else { theme::DIM }, text_room);
            if row_hovered && r.used_by.len() > 1 && ui.is_mouse_hovering_rect([x, lo[1]], [x + text_room, hi[1]]) {
                ui.set_item_tooltip(controls::tooltip(&r.used_by.join(", ")));
            }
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
        let clicked = {
            let _off = theme::off(ui, why.as_deref());
            theme::icon_button_sized(ui, glyph, &format!("content-{}-{}", act.word(), r.id), "", false, size)
        };
        // Off, `theme::off` says why on hover; on, the tip is the label.
        if why.is_none() && ui.is_item_hovered() {
            ui.set_item_tooltip(controls::tooltip(act.label()));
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
                let _off = theme::off(ui, why.as_deref());
                ui.selectable(format!("{}##{id}-{}", act.label(), act.word()))
            };
            if picked && why.is_none() {
                send(actions, SetupAction::ContentOpen { id: r.id.clone(), act });
            }
        }
    }
}
