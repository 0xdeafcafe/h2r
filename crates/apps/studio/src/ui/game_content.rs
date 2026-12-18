//! Game content (docs/apps/studio/game-setup.md, "Game content"): every
//! game type, one row per `.rules` file, over the whole bench.
//!
//! ```text
//! ⚔ Game content  Game types         [All 30|Built in 25|Examples 2|Packages 3]  [Search]  [Refresh]
//! ──────────────────────────────────────────────────────────────────────────────────────────────
//! 30 game types · 13 presets · 1 doesn't build
//! Name                              Presets or description                   In playlists
//! In your packages 3 ───────────────────────────────────────────────────────────────────────────
//! Broken rush rules-example [Doesn't build]  —
//! ▌Team Rush rules-example          Rush, Long rush, Practice                —        ▢ ▶ ⋯
//! Built in 25 ──────────────────────────────────────────────────────────────────────────────────
//! Bumper Cars                       No weapons at all, only Warthogs and Ghosts.
//!                                   Splatter everyone else. Try Coagulation…
//! Race                              Rally, Team Race, Team Rally
//! ```
//!
//! The rows are grouped by where they come from (the author's packages
//! first) while the filter shows them all. The group's heading says where
//! a row is from, so a package's row names its package faint after its
//! name, and From is a column only while the filter shows your packages.
//! A name too long for its column is cut in the middle at word edges, and
//! a description takes a second line. A click selects a row,
//! a double click or Enter opens its game type page; Open, Playtest and the row's menu (Map
//! setup, Reveal file) stay shown on the selected row and show on the row
//! under the mouse, in a column of their own.
use dear_imgui_rs::{Key, MouseButton, SelectableFlags, StyleColor, TableColumnFlags, TableColumnWidth, TableRowFlags, Ui};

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
const COLUMN_W: f32 = 1600.0;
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

/// Where a filter's rows are, for "0 of 3 in your packages".
fn filter_place(o: Origin) -> &'static str {
    match o {
        Origin::Package => "in your packages",
        Origin::BuiltIn => "built in",
        Origin::Example => "among the examples",
    }
}

/// The From cell: the package's id, or Built in or Example.
fn from_text(r: &Row) -> String {
    match r.origin {
        Origin::Package => r.source.trim_start_matches("Package ").to_owned(),
        Origin::BuiltIn => "Built in".to_owned(),
        Origin::Example => "Example".to_owned(),
    }
}

/// The page: its head, the stat line, then the list or why it is empty.
pub fn page(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    // The head in the list's column, so its commands end where the data does.
    controls::page_column(ui, "##game-content-head", COLUMN_W, || head(ui, app, actions));
    let rows = app.game_content_shown();
    let all = app.game_content_cached().len();
    let origin = app.game_setup.content_origin;
    let query = app.game_setup.content_query.trim().to_owned();
    if rows.is_empty() {
        let elsewhere = !query.is_empty() && origin.is_some() && app.game_content_cached().iter().any(|r| r.matches(&query));
        if elsewhere {
            // The search finds some, under another filter: say so, and
            // offer them.
            let place = origin.map_or("", filter_place);
            if states::empty_action(ui, &format!("Nothing {place} matches \u{201c}{query}\u{201d}. Other game types do"), "Search all") {
                send(actions, SetupAction::ContentOrigin(None));
            }
        } else if !query.is_empty() {
            if states::empty_action(ui, &format!("Nothing matches \u{201c}{query}\u{201d}. Search looks at names, packages and presets"), "Clear search") {
                app.game_setup.content_query.clear();
            }
        } else if all > 0 && origin == Some(Origin::Package) {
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
    let grouped = origin.is_none();
    // From only while the filter shows packages: a group's heading, or the
    // filter, says Built in and Example.
    let from = origin == Some(Origin::Package);
    // In playlists only while a playlist names one of them.
    let used = app.game_content_cached().iter().any(|r| !r.used_by.is_empty());
    // One From width for every group, so the columns line up.
    let from_w = app.game_content_cached().iter().map(|r| ui.calc_text_size(&from_text(r))[0]).fold(0.0f32, f32::max).clamp(64.0, 180.0) + 16.0;
    let layout = Layout { playlists: used, from: from.then_some(from_w) };
    // The list scrolls in its own pane under the head, so the head and
    // the stat line stay in sight.
    let column_w = ui.content_region_avail()[0].min(COLUMN_W).max(1.0);
    theme::fixed_pane(ui, "##game-content-column", [column_w, 0.0], || {
        if !grouped {
            table(ui, app, "all", &rows, true, layout, actions);
            return;
        }
        let mut first = true;
        for o in GROUPS {
            let of: Vec<Row> = rows.iter().filter(|r| r.origin == o).cloned().collect();
            if of.is_empty() {
                continue;
            }
            if first {
                head_row(ui, layout);
            } else {
                theme::section_gap(ui);
            }
            drawer::section(ui, group_title(o), Some(of.len()));
            table(ui, app, o.word(), &of, false, layout, actions);
            first = false;
        }
    });
}

/// The head: the mark and the title, then the origin filter with its
/// counts, the search and Refresh; the counts of what is shown under it.
fn head(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let origin = app.game_setup.content_origin;
    let cached = app.game_content_cached();
    let count = |o: Option<Origin>| cached.iter().filter(|r| o.is_none_or(|k| r.origin == k)).count();
    let counts: Vec<usize> = std::iter::once(None).chain(Origin::ALL.map(Some)).map(count).collect();
    let presets: usize = cached.iter().map(|r| r.presets.len()).sum();
    let broken = cached.iter().filter(|r| !r.ok).count();
    let used = cached.iter().filter(|r| !r.used_by.is_empty()).count();
    let total = cached.len();
    let of_filter = count(origin);
    let labels = ["All", Origin::BuiltIn.plural(), Origin::Example.plural(), Origin::Package.plural()];
    let options: Vec<drawer::Segment<'_>> = labels.iter().zip(&counts).map(|(l, n)| (*l, Some(*n))).collect();
    let selected = origin.map_or(0, |o| 1 + Origin::ALL.iter().position(|k| *k == o).unwrap_or(0));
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
    let shown_rows = app.game_content_shown();
    let shown = shown_rows.len();
    // Under a search or a filter the counts are of what is shown, so a
    // search that finds nothing never reads as the whole bench.
    let filtered = origin.is_some() || shown != total;
    let (presets, broken, used) = if filtered {
        (
            shown_rows.iter().map(|r| r.presets.len()).sum(),
            shown_rows.iter().filter(|r| !r.ok).count(),
            shown_rows.iter().filter(|r| !r.used_by.is_empty()).count(),
        )
    } else {
        (presets, broken, used)
    };
    let mut parts = Vec::new();
    // What is shown out of what the filter holds, in its words.
    match origin {
        Some(o) => parts.push((format!("{shown} of {of_filter} {}", filter_place(o)), theme::TEXT)),
        None if shown != total => parts.push((format!("{shown} of {total} game types"), theme::TEXT)),
        None => parts.push((if total == 1 { "1 game type".to_owned() } else { format!("{total} game types") }, theme::DIM)),
    }
    if shown > 0 {
        parts.push((if presets == 1 { "1 preset".to_owned() } else { format!("{presets} presets") }, theme::DIM));
    }
    if used > 0 {
        parts.push((format!("{used} in playlists"), theme::DIM));
    }
    if broken > 0 {
        parts.push((if broken == 1 { "1 doesn't build".to_owned() } else { format!("{broken} don't build") }, theme::ERROR));
    }
    controls::stat_line(ui, &parts);
}

/// What every group's table shares, so their columns line up.
#[derive(Clone, Copy)]
struct Layout {
    /// In playlists is shown.
    playlists: bool,
    /// The From column's width, while it is shown.
    from: Option<f32>,
}

/// The columns, the same in every group's table: the same widths and
/// weights over the same width give the same edges. The last, unnamed,
/// holds the row's commands.
fn columns(ui: &Ui, l: Layout) {
    let size = theme::control_h() - 4.0;
    ui.table_setup_column("Name", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(2.0)));
    if let Some(w) = l.from {
        ui.table_setup_column("From", TableColumnFlags::NONE, Some(TableColumnWidth::Fixed(w)));
    }
    ui.table_setup_column("Presets or description", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(3.4)));
    if l.playlists {
        ui.table_setup_column("In playlists", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.4)));
    }
    ui.table_setup_column("##acts", TableColumnFlags::NONE, Some(TableColumnWidth::Fixed(acts_w(size))));
}

fn column_count(l: Layout) -> usize {
    3 + usize::from(l.playlists) + usize::from(l.from.is_some())
}

/// The description column's width in a table `avail` wide: what the fixed
/// columns and the cells' padding leave, at its stretch weight's share.
/// Known before the table is drawn, so the first frame and a resize
/// measure each row against the width it gets.
fn about_width(ui: &Ui, l: Layout, avail: f32) -> f32 {
    stretch_width(ui, l, avail, 3.4)
}

/// A stretch column's width (`weight`, as [`columns`] gives it) in a
/// table `avail` wide.
fn stretch_width(ui: &Ui, l: Layout, avail: f32, weight: f32) -> f32 {
    let style = ui.clone_style();
    let pad = 2.0 * style.cell_padding()[0];
    let fixed = l.from.unwrap_or(0.0) + acts_w(theme::control_h() - 4.0);
    let weights = 2.0 + 3.4 + if l.playlists { 1.4 } else { 0.0 };
    let room = avail - fixed - pad * column_count(l) as f32 - style.item_spacing()[0];
    (room * weight / weights - 2.0).max(8.0)
}

/// The columns' names once, over the first group.
fn head_row(ui: &Ui, l: Layout) {
    let Some(_t) = ui.begin_table_with_flags("##game-content-head", column_count(l), theme::table_flags()) else { return };
    columns(ui, l);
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

/// The width the row's commands take: their own column.
fn acts_w(size: f32) -> f32 {
    3.0 * size + 2.0 * ACT_GAP
}

/// `text` in two lines of `room`: the words that fit the first, then the
/// rest, cut to the second.
pub(crate) fn two_lines(ui: &Ui, text: &str, room: f32) -> (String, String) {
    let mut first = String::new();
    let mut rest = text;
    for (i, _) in text.match_indices(' ').chain(std::iter::once((text.len(), ""))) {
        if ui.calc_text_size(&text[..i])[0] > room {
            break;
        }
        first = text[..i].to_owned();
        rest = text[i..].trim_start();
    }
    if first.is_empty() {
        return (controls::fit_text(ui, text, room), String::new());
    }
    (first, controls::fit_text(ui, rest, room))
}

/// One group's table: a row per game type, the selected one's commands
/// and the hovered one's in the last column. `header` draws the columns'
/// names first.
fn table(ui: &Ui, app: &mut App, id: &str, rows: &[Row], header: bool, l: Layout, actions: &mut Vec<Action>) {
    let row_h = theme::control_h();
    let size = row_h - 4.0;
    let Some(_t) = ui.begin_table_with_flags(format!("##game-content-{id}"), column_count(l), theme::table_flags()) else { return };
    columns(ui, l);
    if header {
        theme::table_head(ui, &[]);
    }
    let line = ui.text_line_height();
    let about_w = about_width(ui, l, ui.content_region_avail()[0]);
    let name_w = stretch_width(ui, l, ui.content_region_avail()[0], 2.0);
    for r in rows {
        // A description wider than its column takes a second line.
        let two = r.presets.is_empty() && !r.about.is_empty() && ui.calc_text_size(&r.about)[0] > about_w;
        // A package's row names its package faint: after the name where
        // both fit, else on a line of its own under it.
        let package = (l.from.is_none() && r.origin == Origin::Package).then(|| from_text(r));
        let mark_w = if r.ok { 0.0 } else { theme::caption_width(ui, "Doesn't build") + 2.0 * theme::BADGE_PAD + 8.0 };
        let under = package.as_ref().is_some_and(|p| ui.calc_text_size(&r.title)[0] + 6.0 + ui.calc_text_size(p)[0] + mark_w > name_w);
        let row_h = if two || under { (line + ui.text_line_height_with_spacing() + 10.0).max(row_h) } else { row_h };
        ui.table_next_row_with_flags(TableRowFlags::NONE, row_h);
        ui.table_next_column();
        let menu = format!("##content-more-{}-menu", r.id);
        let name_room = ui.content_region_avail()[0].max(8.0);
        let selected = app.game_setup.content_selected.as_deref() == Some(r.id.as_str());
        let clicked = {
            // The cells are painted over it.
            let _hidden = ui.push_style_color(StyleColor::Text, theme::HIDDEN_TEXT);
            ui.selectable_config(format!("{}###content-row-{}", r.title, r.id))
                .flags(SelectableFlags::SPAN_ALL_COLUMNS | SelectableFlags::ALLOW_OVERLAP | SelectableFlags::ALLOW_DOUBLE_CLICK)
                .selected(selected)
                .size([0.0, row_h])
                .build()
        };
        let (lo, hi) = (ui.item_rect_min(), ui.item_rect_max());
        let hot = (ui.is_window_hovered() && ui.is_mouse_hovering_rect(lo, hi)) || ui.is_popup_open(&menu);
        let row_hovered = ui.is_item_hovered();
        if row_hovered && app.game_content_replaces(r, RowAction::Open).is_some() {
            ui.set_item_tooltip("The open game type has unsaved changes: you'll be asked to save or discard them first");
        }
        if clicked {
            app.game_setup.content_selected = Some(r.id.clone());
            if ui.is_mouse_double_clicked(MouseButton::Left) {
                send(actions, SetupAction::ContentOpen { id: r.id.clone(), act: RowAction::Open });
            }
        }
        // Enter opens the selected row, as a double click does, while no
        // field (the search) takes the keys.
        if selected && !clicked && ui.is_window_focused() && !ui.is_any_item_active() && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter)) {
            send(actions, SetupAction::ContentOpen { id: r.id.clone(), act: RowAction::Open });
        }
        let text_y = lo[1] + ((row_h - ui.text_line_height()) * 0.5).round();
        // Name: the title, its package faint under a group's heading, then
        // a Doesn't build mark.
        {
            let x = lo[0];
            let mark = (!r.ok).then_some("Doesn't build");
            let mark_w = mark.map_or(0.0, |m| theme::caption_width(ui, m) + 2.0 * theme::BADGE_PAD + 8.0);
            let room = (name_room - mark_w).max(8.0);
            // Two lines: the name on the first, the package under it.
            let top = lo[1] + ((row_h - line - ui.text_line_height_with_spacing()) * 0.5).round();
            let name_y = if under { top } else { text_y };
            // Cut in the middle at word edges, so names that share a start
            // keep the ends that tell them apart.
            let title = theme::fit_middle_words(ui, &r.title, room);
            theme::paint().add_text([x, name_y], theme::TEXT, &title);
            let mut title_w = ui.calc_text_size(&title)[0];
            match &package {
                Some(p) if under => {
                    let shown = controls::fit_text(ui, p, name_room.max(8.0));
                    theme::paint().add_text([x, top + ui.text_line_height_with_spacing()], theme::FAINT, &shown);
                }
                Some(p) => {
                    theme::paint().add_text([x + title_w + 6.0, text_y], theme::FAINT, p);
                    title_w += 6.0 + ui.calc_text_size(p)[0];
                }
                None => {}
            }
            if let Some(m) = mark {
                let at = x + title_w + 8.0;
                let pill_y = if under { name_y + ((line - 18.0) * 0.5).round() } else { lo[1] + ((row_h - 18.0) * 0.5).round() };
                let end = at + theme::pill_at(ui, [at, pill_y], theme::ERROR, m);
                if row_hovered && ui.is_mouse_hovering_rect([x, lo[1]], [end, hi[1]]) {
                    ui.set_item_tooltip(controls::tooltip(&r.checks));
                }
            } else if row_hovered && ui.is_mouse_hovering_rect([x, lo[1]], [x + title_w, hi[1]]) && title != r.title {
                ui.set_item_tooltip(controls::tooltip(&r.title));
            }
        }
        // From: the package, while the filter shows packages.
        if l.from.is_some() {
            ui.table_next_column();
            let [x, _] = ui.cursor_screen_pos();
            paint_cut(ui, [x, text_y], &from_text(r), theme::DIM, ui.content_region_avail()[0]);
        }
        // Its presets, else what it is.
        ui.table_next_column();
        {
            let [x, _] = ui.cursor_screen_pos();
            let room = ui.content_region_avail()[0];
            if two {
                let (first, second) = two_lines(ui, &r.about, room.max(8.0));
                let top = lo[1] + ((row_h - line - ui.text_line_height_with_spacing()) * 0.5).round();
                let dl = theme::paint();
                dl.add_text([x, top], theme::DIM, &first);
                dl.add_text([x, top + ui.text_line_height_with_spacing()], theme::DIM, &second);
                // Whole on hover wherever either line was cut, a first word
                // wider than the column too.
                let shown = if second.is_empty() { first.clone() } else { format!("{first} {second}") };
                if row_hovered && shown != r.about && ui.is_mouse_hovering_rect([x, lo[1]], [x + room, hi[1]]) {
                    ui.set_item_tooltip(controls::tooltip(&r.about));
                }
            }
            let (text, ink, tip) = if two {
                (String::new(), theme::DIM, String::new())
            } else if !r.presets.is_empty() {
                (presets_fit(ui, &r.presets, room), theme::TEXT, r.presets.join(", "))
            } else if !r.about.is_empty() {
                (controls::fit_text(ui, &r.about, room.max(8.0)), theme::DIM, r.about.clone())
            } else {
                ("\u{2014}".to_owned(), theme::FAINT, String::new())
            };
            theme::paint().add_text([x, text_y], ink, &text);
            if row_hovered && !tip.is_empty() && text != tip && ui.is_mouse_hovering_rect([x, lo[1]], [x + room, hi[1]]) {
                ui.set_item_tooltip(controls::tooltip(&tip));
            }
        }
        if l.playlists {
            ui.table_next_column();
            let [x, _] = ui.cursor_screen_pos();
            let room = ui.content_region_avail()[0];
            let used = r.used_text();
            paint_cut(ui, [x, text_y], &used, if r.used_by.is_empty() { theme::FAINT } else { theme::DIM }, room);
            if row_hovered && r.used_by.len() > 1 && ui.is_mouse_hovering_rect([x, lo[1]], [x + room, hi[1]]) {
                ui.set_item_tooltip(controls::tooltip(&r.used_by.join(", ")));
            }
        }
        ui.table_next_column();
        if hot || selected {
            let [x, _] = ui.cursor_screen_pos();
            row_acts(ui, app, r, [x, lo[1] + ((row_h - size) * 0.5).round()], size, &menu, actions);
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
