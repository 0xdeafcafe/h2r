//! The Imports tab of the bottom drawer (docs/apps/studio/imports.md): Halo 1
//! and Halo 3 maps by game and group with their conversion state, a running
//! conversion's progress, the gaps of the picked map by tag kind, and the
//! actions to convert, convert again, open a map and open the log. It is
//! not a dialog, so a conversion can be watched while work goes on above it;
//! the drawer's tab shows the share done. Opened from the Content menu's
//! **Imports...** and `imports.view`; the state is the app's
//! (`app::imports`), read from the store's files, shared with the `imports.*`
//! methods.
//!
//! Every line is fitted or wrapped to its pane: nothing here grows the
//! window.
use dear_imgui_rs::{StyleColor, Ui, WindowFlags};
use h1_store::key::Game;

use super::frame::{Rect, pinned};
use super::{controls, states};
use crate::app::App;
use crate::app::imports::{self, MapRow, SourceRow, Summary, kind_name};
use crate::app::imports_titles::Group;
use crate::app::panel_state::Loading;
use crate::play::LinkTone;
use crate::theme;

/// Gaps listed under one tag kind before the rest are counted.
const ITEMS_SHOWN: usize = 200;

/// `1234567` as `1,234,567`.
pub(crate) fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A read-out fitted to the room left in the pane; the whole text is its
/// tooltip when it was cut.
fn line(ui: &Ui, text: &str, colour: Option<[f32; 4]>) {
    let fitted = controls::fit_text(ui, text, ui.content_region_avail()[0].max(40.0));
    controls::readout(ui, &fitted, colour);
    if fitted != text {
        ui.set_item_tooltip(text);
    }
}

/// Wrapped text in `colour`.
fn wrapped(ui: &Ui, text: &str, colour: [f32; 4]) {
    let _c = ui.push_style_color(StyleColor::Text, colour);
    ui.text_wrapped(text);
}

/// The game the tab shows.
fn current_game(app: &App) -> Game {
    Game::ALL[app.imports.tab.min(Game::ALL.len() - 1)]
}

/// The left pane: tabs, search, the summary, the sources and the maps.
pub(super) fn list_pane(ui: &Ui, app: &mut App, r: Rect) {
    app.poll_content();
    let window = pinned(ui.window("Imports###drawer-imports"), r, WindowFlags::empty());
    window.build(|| list_body(ui, app));
}

/// The right pane: the picked map's gaps and actions.
pub(super) fn detail_pane(ui: &Ui, app: &mut App, r: Rect) {
    let window = pinned(ui.window("Imports map###drawer-imports-map"), r, WindowFlags::empty());
    window.build(|| detail_body(ui, app));
}

fn list_body(ui: &Ui, app: &mut App) {
    let width = ui.content_region_avail()[0];
    let labels: Vec<&str> = Game::ALL.iter().map(|g| crate::app::store_levels::label(*g)).collect();
    if let Some(i) = controls::segmented(ui, &labels, "imports-game", app.imports.tab.min(Game::ALL.len() - 1)) {
        app.imports.tab = i;
        app.imports.picked = None;
    }
    let game = current_game(app);
    let wide = width > 520.0;
    if wide {
        ui.same_line();
    }
    theme::search(ui, "imports-search", "Search maps", &mut app.imports.query, (width * 0.34).clamp(120.0, 240.0));
    ui.same_line();
    let mut only = app.imports.only_problems;
    if controls::toggle(ui, "Problems only", "imports-problems", &mut only) {
        app.imports.only_problems = only;
    }
    ui.set_item_tooltip("Maps that are not converted, failed, out of date or have errors");
    let rows = app.imports_rows(game, false);
    progress(ui, app, game, &rows);
    summary(ui, app, game, &rows);
    sources(ui, app, game, &rows);
    ui.spacing();
    maps(ui, app, game, &rows, width);
}

/// The running conversion's bar, at the top of the list so it is seen the
/// moment the tab is.
fn progress(ui: &Ui, app: &App, game: Game, rows: &[MapRow]) {
    let Some(p) = app.content_progress().filter(|p| p.finished.is_none()) else {
        return;
    };
    let of = app.imports_source_rows(game, rows).into_iter().find(|s| s.id == p.source).map(|s| s.kind.label().to_owned());
    let what = of.unwrap_or_else(|| p.source.clone());
    let share = if p.total > 0 { format!(" {} %", (p.done * 100 / p.total).min(100)) } else { String::new() };
    let step = if p.line.is_empty() { format!("Converting {what}{share}") } else { format!("{what}{share}: {}", p.line) };
    let room = (ui.content_region_avail()[0] - 190.0).max(60.0);
    let mut loading = Loading::step(controls::fit_text(ui, &step, room));
    if p.total > 0 {
        loading = loading.fraction(p.done as f32 / p.total as f32);
    }
    states::loading(ui, &loading);
}

/// The converter, when the last import ended, the states and the gaps.
fn summary(ui: &Ui, app: &App, game: Game, rows: &[MapRow]) {
    let read = app.imports_header(game);
    let converter = read.0.as_deref().unwrap_or("not run");
    let last = read.1.map_or_else(|| "never".to_owned(), imports::stamp);
    line(ui, &format!("Converter {converter} \u{b7} last import {last}"), None);
    let s = Summary::of(rows);
    let mut parts = vec![format!("{} converted", s.converted)];
    for (n, what) in [(s.converting, "converting"), (s.stale, "out of date"), (s.failed, "failed"), (s.not_converted, "not converted")] {
        if n > 0 {
            parts.push(format!("{n} {what}"));
        }
    }
    line(ui, &parts.join(" \u{b7} "), Some(if s.failed > 0 { theme::WARN } else { theme::DIM }));
    if let Some(text) = gap_text(s.errors, s.refused, s.left_out) {
        let across = format!("{text} across {}", crate::app::frame::plural(s.with_gaps, "map", "maps"));
        line(ui, &across, Some(if s.errors + s.refused > 0 { theme::WARN } else { theme::DIM }));
    }
}

/// `3 errors · 2 refused · 2,506 left out`, or `None` for no gaps.
fn gap_text(errors: usize, refused: usize, left_out: usize) -> Option<String> {
    let mut parts = Vec::new();
    if errors > 0 {
        parts.push(format!("{} {}", thousands(errors), if errors == 1 { "error" } else { "errors" }));
    }
    if refused > 0 {
        parts.push(format!("{} refused", thousands(refused)));
    }
    if left_out > 0 {
        parts.push(format!("{} left out", thousands(left_out)));
    }
    (!parts.is_empty()).then(|| parts.join(" \u{b7} "))
}

/// One row per source of the disc folder with the state the store shows.
fn sources(ui: &Ui, app: &mut App, game: Game, rows: &[MapRow]) {
    let list = app.imports_source_rows(game, rows);
    if list.is_empty() {
        line(ui, "The disc folder holds no source of this game", Some(theme::FAINT));
        return;
    }
    let busy = app.content_progress().filter(|p| p.finished.is_none()).map(|p| format!("{} is converting", p.source));
    let mut ask: Option<(String, bool)> = None;
    for s in &list {
        ui.text(s.kind.label());
        if ui.is_item_hovered() {
            ui.set_item_tooltip(s.id.split_once(':').map_or(s.id.as_str(), |(_, path)| path));
        }
        ui.same_line();
        source_state(ui, s);
        ui.same_line();
        let verb = match s.state {
            "converted" => "Convert again",
            "stale" => "Update",
            _ => "Convert",
        };
        if controls::action_off(ui, verb, &format!("imports-convert-{}", s.id), busy.as_deref()) {
            ask = Some((s.id.clone(), s.state == "converted"));
        }
        ui.set_item_tooltip("Converts this source's new or out-of-date maps; again redoes them all");
        if let Some((source, Err(e))) = app.content_last_install()
            && *source == s.id
        {
            states::failed(ui, "The conversion did not finish", e);
        }
    }
    if let Some((id, force)) = ask {
        app.imports.note = app.imports_convert(game, Some(&id), None, force).err();
    }
    if let Some(note) = app.imports.note.clone() {
        wrapped(ui, &note, theme::WARN);
    }
}

/// A source's state: quiet when it is all converted, a badge when it needs
/// a look.
fn source_state(ui: &Ui, s: &SourceRow) {
    match s.state {
        "converted" => controls::readout(ui, &format!("{} maps", s.maps), Some(theme::FAINT)),
        "partial" => theme::badge(ui, theme::TEXT, &format!("{} of {} converted", s.converted, s.maps)),
        "converting" => theme::badge(ui, theme::TEXT, "Converting"),
        "stale" => theme::badge(ui, theme::WARN, "Out of date"),
        _ => theme::badge(ui, theme::TEXT, "Not converted"),
    }
}

/// The search, the problems switch and the maps by group.
fn maps(ui: &Ui, app: &mut App, game: Game, rows: &[MapRow], width: f32) {
    let query = app.imports.query.trim().to_lowercase();
    let shown: Vec<&MapRow> = rows
        .iter()
        .filter(|r| query.is_empty() || r.stem.contains(&query) || r.title.to_lowercase().contains(&query))
        .filter(|r| !app.imports.only_problems || r.is_problem())
        .collect();
    if shown.is_empty() {
        line(ui, if rows.is_empty() { "No maps: the disc folder and the store hold none" } else { "No map matches" }, Some(theme::FAINT));
        return;
    }
    for group in Group::ALL {
        let of: Vec<&&MapRow> = shown.iter().filter(|r| r.group == group).collect();
        if of.is_empty() {
            continue;
        }
        let label = format!("{}##imp-group-{}-{}", group.label(), game.dir(), group.id());
        if theme::fold_count(ui, &label, of.len(), group != Group::Other) {
            for r in of {
                map_row(ui, app, game, r, width);
            }
        }
    }
}

fn state_chip(state: &str) -> (&'static str, LinkTone) {
    match state {
        "converting" => ("Converting", LinkTone::Live),
        "failed" => ("Failed", LinkTone::Error),
        "stale" => ("Out of date", LinkTone::Warn),
        _ => ("Not converted", LinkTone::Notice),
    }
}

/// One map: its title, its stem, and what needs attention. A converted map
/// with no gaps says nothing more.
fn map_row(ui: &Ui, app: &mut App, game: Game, r: &MapRow, width: f32) {
    let picked = app.imports.picked.as_deref() == Some(r.stem.as_str());
    if ui.selectable_config(format!("{}###imp-{}-{}", r.title, game.dir(), r.stem)).selected(picked).build() {
        app.imports.picked = (!picked).then(|| r.stem.clone());
    }
    ui.same_line_with_pos(width * 0.44);
    ui.text_colored(theme::FAINT, controls::fit_text(ui, &r.stem, width * 0.17));
    ui.same_line_with_pos(width * 0.62);
    let mut room = width * 0.36;
    let gaps = gap_text(r.errors.len(), r.refused, r.losses.len());
    if r.state != "converted" {
        let (text, tone) = state_chip(r.state);
        theme::link_badge(ui, tone, text);
        room -= 96.0;
        // Only when gap text follows: a same_line with nothing after it
        // put the next row on this one.
        if gaps.is_some() {
            ui.same_line();
        }
    }
    if let Some(text) = gaps {
        // Errors or refused tags warn; tags only left out stay quiet.
        let colour = if r.is_problem() { theme::WARN } else { theme::FAINT };
        ui.text_colored(colour, controls::fit_text(ui, &text, room.max(40.0)));
    }
}

/// The picked map: what it is, its actions, and its gaps by tag kind.
fn detail_body(ui: &Ui, app: &mut App) {
    let game = current_game(app);
    let Some(stem) = app.imports.picked.clone() else {
        line(ui, "Pick a map to see what its conversion left out", Some(theme::FAINT));
        return;
    };
    let rows = app.imports_rows(game, false);
    let Some(row) = rows.iter().find(|r| r.stem == stem) else {
        line(ui, "That map is not in the list", Some(theme::FAINT));
        return;
    };
    theme::section(ui, &row.title);
    let from = row.from.map_or(String::new(), |f| format!(" \u{b7} from {}", f.replace('_', " ")));
    line(ui, &format!("{} \u{b7} {}{from}", row.stem, row.group.label().to_lowercase()), Some(theme::FAINT));
    let ok = matches!(row.state, "converted" | "stale");
    if controls::action_off(ui, "Open", "imports-open", (!ok).then_some("Convert the map first")) {
        app.imports.note = app.imports_open(game, &row.stem).err();
    }
    ui.same_line();
    let busy = app.content_progress().filter(|p| p.finished.is_none()).map(|p| format!("{} is converting", p.source));
    let off = busy.or_else(|| row.source.is_none().then(|| "The disc folder holds no source of this map".to_owned()));
    let verb = if row.state == "converted" { "Convert again" } else { "Convert" };
    if controls::action_off(ui, verb, "imports-convert-map", off.as_deref()) {
        app.imports.note = app.imports_convert(game, None, Some(&row.stem), row.state == "converted").err();
    }
    ui.set_item_tooltip("Converts the map's source: every map of it that is new or out of date");
    ui.same_line();
    if controls::ghost(ui, "Open the log", "imports-log") {
        app.imports.show_console = true;
    }
    ui.set_item_tooltip("The Console's log of the last conversion Studio ran");
    if row.refused > 0 {
        wrapped(ui, &format!("{} refused: its tags reach an errored tag", thousands(row.refused)), theme::WARN);
    }
    if row.gaps() == 0 {
        line(ui, "No gaps: nothing was left out", Some(theme::FAINT));
        return;
    }
    gaps(ui, row);
}

/// The gaps grouped by tag kind: the errors, then what was left out; each
/// kind folds.
fn gaps(ui: &Ui, row: &MapRow) {
    let groups = row.gap_groups();
    for (severity, heading, colour) in [("error", "Errors", theme::ERROR), ("left_out", "Left out", theme::DIM)] {
        let of: Vec<_> = groups.iter().filter(|g| g.severity == severity).collect();
        if of.is_empty() {
            continue;
        }
        let total: usize = of.iter().map(|g| g.items.len()).sum();
        theme::section(ui, format!("{heading} ({})", thousands(total)));
        for g in of {
            let label = format!("{}##gap-{}-{}-{}", kind_name(&g.kind), row.stem, severity, g.kind);
            if theme::fold_count(ui, &label, g.items.len(), false) {
                for item in g.items.iter().take(ITEMS_SHOWN) {
                    wrapped(ui, item, colour);
                }
                if g.items.len() > ITEMS_SHOWN {
                    line(ui, &format!("and {} more", thousands(g.items.len() - ITEMS_SHOWN)), Some(theme::FAINT));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::thousands;

    #[test]
    fn numbers_group_in_thousands() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1000), "1,000");
        assert_eq!(thousands(3032), "3,032");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }
}
