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
use dear_imgui_rs::{StyleColor, StyleVar, Ui, WindowFlags};
use h1_store::key::Game;

use super::frame::{Rect, pinned};
use super::{controls, states};
use crate::app::App;
use crate::app::imports::{self, MapRow, SourceRow, Summary, kind_name};
use crate::app::imports_titles::Group;
use crate::app::panel_state::Loading;
use crate::play::LinkTone;
use crate::app::frame::Drawer;
use crate::theme::{self, ButtonKind, icon};
use crate::ui::controls::drawer;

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
    let games = Game::all();
    games[app.imports.tab.min(games.len() - 1)]
}

/// The Imports drawer in `r`: the maps under the drawer's head, or, once
/// a map is picked, that map's details in their place under a head of
/// their own whose **Maps** goes back (docs/apps/studio/design-standards.md,
/// "Drawer panels").
pub(super) fn pane(ui: &Ui, app: &mut App, r: Rect) {
    app.poll_content();
    let _pad = ui.push_style_var(StyleVar::WindowPadding(theme::space().window_padding));
    let window = pinned(ui.window("Imports###drawer-imports"), r, WindowFlags::empty());
    window.build(|| {
        if app.imports.picked.is_some() {
            detail_view(ui, app);
        } else {
            list_body(ui, app);
        }
    });
}

/// The maps list alone in `r`, for tests.
#[cfg(test)]
pub(super) fn list_pane(ui: &Ui, app: &mut App, r: Rect) {
    app.poll_content();
    let _pad = ui.push_style_var(StyleVar::WindowPadding(theme::space().window_padding));
    let window = pinned(ui.window("Imports###drawer-imports"), r, WindowFlags::empty());
    window.build(|| list_body(ui, app));
}

/// The picked map's view alone in `r`, for tests.
#[cfg(test)]
pub(super) fn detail_pane(ui: &Ui, app: &mut App, r: Rect) {
    let _pad = ui.push_style_var(StyleVar::WindowPadding(theme::space().window_padding));
    let window = pinned(ui.window("Imports map###drawer-imports-map"), r, WindowFlags::empty());
    window.build(|| detail_view(ui, app));
}

fn list_body(ui: &Ui, app: &mut App) {
    let mark = drawer::mark(app, Drawer::Imports);
    let game = current_game(app);
    let rows = app.imports_rows(game, false);
    let evolved = game == campaign_evolved_import::game();
    let mut head = drawer::head(ui, "Imports", Some(&mark));
    let s = Summary::of(&rows);
    let mut parts = vec![(format!("{} converted", s.converted), theme::DIM)];
    for (n, what, tone) in [
        (s.converting, "converting", theme::ACCENT),
        (s.stale, "out of date", theme::WARN),
        (s.failed, "failed", theme::ERROR),
        (s.not_converted, "not converted", theme::DIM),
    ] {
        if n > 0 {
            parts.push((format!("{n} {what}"), tone));
        }
    }
    if evolved && app.campaign_evolved_scan().is_some() {
        parts = vec![("Source browser".into(), theme::DIM)];
    }
    head.summary(&parts);
    let games = Game::all();
    let options: Vec<drawer::Segment<'_>> = games.iter().map(|g| (crate::app::store_levels::label(*g), None)).collect();
    let tab = app.imports.tab.min(games.len() - 1);
    if let Some(i) = head.filter("Game", "imports-game", &options, tab) {
        app.imports.tab = i;
        app.imports.picked = None;
        app.imports.log = None;
    }
    head.search("imports-search", if evolved { "Search maps and assets" } else { "Search maps" }, &mut app.imports.query, 220.0);
    let only = app.imports.only_problems;
    let mut acts = vec![drawer::Act::Switch {
        text: "Problems only",
        id: "imports-problems",
        on: only,
        tip: if evolved { "Show containers and assets with errors or deferred decoding" } else { "Show maps needing conversion or with errors or refused tags" },
    }];
    if evolved {
        acts.push(drawer::Act::button("Open pak…", "imports-pak", ButtonKind::Secondary));
        acts.push(drawer::Act::button("Open folder…", "imports-paks", ButtonKind::Secondary));
        acts.push(drawer::Act::button("Definitions…", "imports-definitions", ButtonKind::Ghost));
    }
    let clicked = head.actions(&acts);
    head.end();
    match clicked {
        Some(0) => app.imports.only_problems = !only,
        Some(1) => {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Campaign Evolved containers", &["utoc", "pak"])
                .pick_file()
                && let Some(map) = path.file_stem().and_then(|s| s.to_str()).map(str::to_owned)
            {
                app.dispatch(crate::app::Action::SelectEvolvedMap { path, map });
                return;
            }
        }
        Some(2) => {
            if let Some(path) = rfd::FileDialog::new().set_title("Choose the Paks folder").pick_folder() {
                app.dispatch(crate::app::Action::SelectEvolvedMap { path, map: String::new() });
                return;
            }
        }
        Some(3) => {
            if let Some(path) = rfd::FileDialog::new().set_title("Choose schema JSON folder (haloce_evolved)").pick_folder() {
                match app.campaign_evolved_remember_definitions(&path) {
                    Ok(()) => {
                        if let Some(source) = app.campaign_evolved_scan().map(|s| s.source().to_owned()) {
                            let map = if source.is_file() { source.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_owned() } else { String::new() };
                            app.dispatch(crate::app::Action::SelectEvolvedMap { path: source, map });
                        }
                    }
                    Err(error) => app.imports.note = Some(error),
                }
            }
        }
        _ => {}
    }
    progress(ui, app, game, &rows);
    if let Some(note) = &app.imports.note {
        wrapped(ui, note, theme::WARN);
    }
    // The outer window owns the inset. Keep progress above the scrolling
    // list, with a few rows even in a short drawer.
    let height = ui.content_region_avail()[1].max(4.0 * theme::row_h());
    theme::fixed_pane(ui, &format!("##imports-list-{}", game.dir()), [0.0, height], || {
        if evolved {
            if !rows.is_empty() && theme::fold_count(ui, "Importable levels##campaign-evolved-levels", rows.len(), false) {
                maps(ui, &mut app.imports, game, &rows);
            }
            let query = app.imports.query.clone();
            super::campaign_evolved_scan::draw(ui, app, &query, app.imports.only_problems);
            return;
        }
        // Short drawers should show maps immediately when there is something to open.
        let has_maps = rows.iter().any(|r| matches!(r.state, "converted" | "stale"));
        if game.dir() != "campaign-evolved" && theme::fold(ui, format!("Sources and conversion##sources-{}", game.dir()), !has_maps) {
            sources(ui, app, game, &rows);
            theme::section_gap(ui);
        }
        summary(ui, &rows);
        maps(ui, &mut app.imports, game, &rows);
    });
}

/// The running conversion's bar, at the top of the list so it is seen the
/// moment the tab is.
fn progress(ui: &Ui, app: &App, game: Game, rows: &[MapRow]) {
    if let Some(p) = app.campaign_evolved_import_latest() {
        let status = p["status"].as_str().unwrap_or("");
        if status == "running" {
            let stage = match p["stage"].as_str().unwrap_or("") {
                "read_scenario" => "Reading scenario",
                "write_tags" => "Writing tags",
                "sweep" => "Cleaning superseded tags",
                "index" => "Updating the store index",
                "store_scenario" => "Saving the source scenario",
                _ => "Importing",
            };
            let done = p["done"].as_u64().unwrap_or(0);
            let total = p["total"].as_u64().unwrap_or(0);
            let mut loading = Loading::step(format!("E10: {stage}"));
            if total > 0 { loading = loading.fraction(done as f32 / total as f32); }
            states::loading(ui, &loading);
            return;
        } else if game.dir() == "campaign-evolved" && status == "failed" {
            states::failed(ui, "The import did not finish", p["error"].as_str().unwrap_or("Unknown error"));
            return;
        } else if game.dir() == "campaign-evolved" && let Some(warning) = p["cleanup_warning"].as_str() {
            wrapped(ui, &format!("Superseded tags were not removed: {warning}"), theme::WARN);
        }
    }
    let Some(p) = app.content_progress().filter(|p| p.finished.is_none()) else {
        return;
    };
    let of = app.imports_source_rows(game, rows).into_iter().find(|s| s.id == p.source).map(|s| s.kind.label().to_owned());
    let what = of.unwrap_or_else(|| p.source.clone());
    let share = (p.done * 100).checked_div(p.total).map(|v| format!(" {} %", v.min(100))).unwrap_or_default();
    let step = if p.line.is_empty() { format!("Converting {what}{share}") } else { format!("{what}{share}: {}", p.line) };
    let width = ui.content_region_avail()[0];
    if width < 260.0 {
        if p.total > 0 {
            ui.progress_bar(p.done as f32 / p.total as f32)
                .size([width.max(1.0), ui.text_line_height()])
                .build();
        }
        line(ui, &step, None);
        return;
    }
    let room = width - 190.0;
    let mut loading = Loading::step(controls::fit_text(ui, &step, room));
    if p.total > 0 {
        loading = loading.fraction(p.done as f32 / p.total as f32);
    }
    states::loading(ui, &loading);
}

/// What the conversion left out, across the maps; how many converted is
/// the head's summary.
fn summary(ui: &Ui, rows: &[MapRow]) {
    let s = Summary::of(rows);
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
    let (converter, last) = app.imports_header(game);
    let converter = converter.as_deref().unwrap_or("not run");
    let last = last.map_or_else(|| "never".to_owned(), imports::stamp);
    line(ui, &format!("Converter {converter} · last import {last}"), None);
    let list = app.imports_source_rows(game, rows);
    if list.is_empty() {
        line(ui, "The disc folder holds no source of this game", Some(theme::FAINT));
        return;
    }
    let busy = app.content_progress().filter(|p| p.finished.is_none()).map(|p| format!("{} is converting", p.source));
    let mut ask: Option<(String, bool)> = None;
    // Shared column stops: the title column as wide as the longest title,
    // the state column as the widest state, so every row's state and
    // Convert start at the same x.
    let state_width = |s: &SourceRow| {
        let (state, _) = source_state(s);
        if s.state == "converted" { ui.calc_text_size(&state)[0] } else { theme::caption_width(ui, &state) + 2.0 * theme::BADGE_PAD }
    };
    let room = ui.content_region_avail()[0];
    let label_col = list.iter().map(|s| ui.calc_text_size(s.kind.label())[0]).fold(0.0, f32::max).min(room);
    let state_col = list.iter().map(state_width).fold(0.0, f32::max);
    for s in &list {
        let label = controls::fit_text(ui, s.kind.label(), room);
        let (state, colour) = source_state(s);
        let converted = s.state == "converted";
        controls::action_group(ui, |row| {
            row.item(label_col, |ui| {
                ui.align_text_to_frame_padding();
                ui.text(&label);
                let path = s.id.split_once(':').map_or(s.id.as_str(), |(_, path)| path);
                ui.set_item_tooltip(format!("{} · {path}", s.kind.label()));
                pad_to(ui, label_col);
            });
            row.item(state_col, |ui| {
                if converted {
                    controls::readout(ui, &state, Some(colour));
                } else {
                    theme::badge(ui, colour, &state);
                }
                pad_to(ui, state_col);
            });
            let id = format!("imports-convert-{}", s.id);
            if row.action_off(convert_label(s.state), &id, busy.as_deref()) {
                ask = Some((s.id.clone(), converted));
            }
            if busy.is_none() {
                ui.set_item_tooltip(convert_tip(converted));
            }
        });
        if let Some((source, Err(e))) = app.content_last_install()
            && *source == s.id
        {
            states::failed(ui, "The conversion did not finish", e);
        }
    }
    if let Some((id, force)) = ask {
        app.imports.note = app.imports_convert(game, Some(&id), None, force).err();
    }
}

/// Pad the item just drawn out to `width` from its left, so the next item
/// of the row starts at the column's stop.
fn pad_to(ui: &Ui, width: f32) {
    let w = ui.item_rect_size()[0];
    if w < width {
        ui.same_line_with_spacing(0.0, 0.0);
        ui.dummy([width - w, 1.0]);
    }
}

/// A source's state: quiet when it is all converted, a badge when it needs
/// a look.
fn source_state(s: &SourceRow) -> (String, [f32; 4]) {
    match s.state {
        "converted" => (crate::app::frame::plural(s.maps, "map", "maps"), theme::FAINT),
        "partial" => (format!("{}/{} converted", s.converted, s.maps), theme::TEXT),
        "converting" => ("Converting".into(), theme::TEXT),
        "stale" => ("Out of date".into(), theme::WARN),
        _ => ("Not converted".into(), theme::TEXT),
    }
}

fn convert_label(state: &str) -> &'static str {
    match state {
        "converted" => "Convert again",
        "stale" => "Update",
        _ => "Convert",
    }
}

fn convert_tip(force: bool) -> &'static str {
    if force {
        "Convert every map in this source again"
    } else {
        "Convert new and out-of-date maps in this source"
    }
}

/// The search, the problems switch and the maps by group.
fn maps(ui: &Ui, view: &mut imports::Imports, game: Game, rows: &[MapRow]) {
    let query = view.query.trim().to_lowercase();
    let shown: Vec<&MapRow> = rows
        .iter()
        .filter(|r| query.is_empty() || r.stem.contains(&query) || r.title.to_lowercase().contains(&query))
        .filter(|r| !view.only_problems || r.is_problem())
        .collect();
    if shown.is_empty() {
        line(ui, if rows.is_empty() { "No maps: the disc folder and the store hold none" } else { "No map matches" }, Some(theme::FAINT));
        return;
    }
    for group in Group::ALL {
        let of: Vec<_> = shown.iter().copied().filter(|r| r.group == group).collect();
        if of.is_empty() {
            continue;
        }
        let label = format!("{}##imp-group-{}-{}", group.label(), game.dir(), group.id());
        if theme::fold_count(ui, &label, of.len(), group != Group::Other) {
            for r in of {
                let picked = view.picked.as_deref() == Some(r.stem.as_str());
                if map_row(ui, r, picked) && !picked {
                    view.log = None;
                    view.picked = Some(r.stem.clone());
                }
            }
        }
    }
}

/// Only problems and active conversions need a label beside the counts.
fn map_status(r: &MapRow) -> (String, [f32; 4]) {
    let gaps = gap_text(r.errors.len(), r.refused, r.losses.len());
    let (state, tone) = match r.state {
        "converting" => ("Converting", LinkTone::Live),
        "failed" => ("Failed", LinkTone::Error),
        "stale" => ("Out of date", LinkTone::Warn),
        "converted" => {
            let colour = if r.is_problem() { theme::WARN } else { theme::FAINT };
            return (gaps.unwrap_or_default(), colour);
        }
        _ => ("Not converted", LinkTone::Notice),
    };
    let text = gaps.map_or_else(|| state.to_owned(), |g| format!("{state} · {g}"));
    (text, theme::link_colour(tone))
}

/// One selectable owns the entire row, including an empty status column.
/// Painting inside its bounds leaves the cursor at the next row's start.
fn map_row(ui: &Ui, r: &MapRow, picked: bool) -> bool {
    let width = ui.content_region_avail()[0].max(1.0);
    let line = ui.text_line_height();
    let stacked = width < 36.0 * line;
    let pitch = theme::row_h().max(line);
    let height = if stacked { pitch + line + 2.0 } else { pitch };
    let id = format!("{}###imp-{}-{}", r.title, r.game.dir(), r.stem);
    let clicked = {
        // Preserve the accessible name and navigation target.
        let _text = ui.push_style_color(StyleColor::Text, theme::HIDDEN_TEXT);
        controls::ListRow::new(&id, picked).height(height).draw(ui)
    };
    if !ui.is_item_visible() {
        return clicked;
    }
    let [x, y] = ui.item_rect_min();
    let top = y + ((pitch - line) * 0.5).round();
    let (status, colour) = map_status(r);
    let gap = theme::space().item_spacing[0];
    let mut cut = false;
    {
        let draw = ui.get_window_draw_list();
        let mut put = |text: &str, ink: [f32; 4], left: f32, y: f32, room: f32| {
            if text.is_empty() {
                return;
            }
            if room < line {
                cut = true;
                return;
            }
            let fitted = controls::fit_text(ui, text, room);
            cut |= fitted != text;
            draw.add_text([x + left, y], ink, &fitted);
        };
        if stacked {
            // Narrow: the title on its own line, the code and the state under it.
            let meta_y = top + line + 2.0;
            put(r.title.as_str(), theme::TEXT, 0.0, top, width);
            let status_x = (width * 0.38).floor();
            let stem_end = if status.is_empty() { width } else { status_x - gap };
            put(r.stem.as_str(), theme::FAINT, 0.0, meta_y, stem_end);
            put(status.as_str(), colour, status_x, meta_y, width - status_x);
        } else {
            // The drawer row's shape: the title at the left, the map's code in
            // the faint meta slot at the right edge, its state just before it.
            let right = width - controls::row_inset();
            let stem_w = ui.calc_text_size(&r.stem)[0].min(right * 0.3);
            let stem_x = right - stem_w;
            put(r.stem.as_str(), theme::FAINT, stem_x, top, stem_w + 1.0);
            let mut end = stem_x - 2.0 * gap;
            if !status.is_empty() {
                let status_w = ui.calc_text_size(&status)[0].min(end * 0.45);
                let status_x = end - status_w;
                put(status.as_str(), colour, status_x, top, status_w + 1.0);
                end = status_x - 2.0 * gap;
            }
            put(r.title.as_str(), theme::TEXT, 0.0, top, end);
        }
    }
    if cut && ui.is_item_hovered() {
        let mut tip = format!("{}\n{}", r.title, r.stem);
        if !status.is_empty() {
            tip.push('\n');
            tip.push_str(&status);
        }
        ui.set_item_tooltip(tip);
    }
    clicked
}

/// The picked map's view: the drawer's head with **Maps** (back to the
/// list), the map's name and its commands, then its log or its gaps.
fn detail_view(ui: &Ui, app: &mut App) {
    let mark = drawer::mark(app, Drawer::Imports);
    let game = current_game(app);
    let rows = app.imports_rows(game, false);
    let row = app.imports.picked.as_deref().and_then(|stem| rows.iter().find(|r| r.stem == stem));
    let mut head = drawer::head(ui, "Imports", Some(&mark));
    let back = "\u{2039} Maps";
    let back_w = theme::action_width(ui, &format!("{back}###imports-back"), ButtonKind::Ghost);
    if head.item(back_w, |ui| {
        let pressed = controls::ghost(ui, back, "imports-back");
        ui.set_item_tooltip("Back to the maps");
        pressed
    }) {
        app.imports.picked = None;
        app.imports.log = None;
        head.end();
        return;
    }
    let Some(row) = row else {
        head.end();
        drawer::empty(ui, icon::SEARCH, "That map is not in the list", "Go back to the maps and pick another.", None);
        return;
    };
    head.summary(&[(row.title.clone(), theme::TEXT), (row.stem.clone(), theme::FAINT)]);
    let ok = matches!(row.state, "converted" | "stale");
    let evolved = game.dir() == "campaign-evolved";
    let busy = app.content_progress().filter(|p| p.finished.is_none()).map(|p| format!("{} is converting", p.source))
        .or_else(|| app.campaign_evolved_import_latest().filter(|p| p["status"] == "running").map(|_| "Campaign Evolved is importing".to_owned()));
    let off = busy.or_else(|| (!evolved && row.source.is_none()).then(|| "No source found for this map".to_owned()));
    let force = row.state == "converted";
    let acts = [
        drawer::Act::button("Open", "imports-open", ButtonKind::Secondary).off((!ok).then_some("Convert the map first")),
        drawer::Act::button(if evolved { if ok { "Import again" } else { "Import" } } else { convert_label(row.state) }, "imports-convert-map", ButtonKind::Secondary)
            .off(off.as_deref())
            .tip(if evolved { "Import this level from its source container" } else { convert_tip(force) }),
        drawer::Act::button("Open log", "imports-log", ButtonKind::Ghost).off(evolved.then_some("Import details are shown here")).tip("Read this map\u{2019}s section of the last conversion log"),
    ];
    match head.actions(&acts) {
        Some(0) => app.imports.note = app.imports_open(game, &row.stem).err(),
        Some(1) if evolved => app.imports.note = start_evolved(app, &row.stem),
        Some(1) => app.imports.note = app.imports_convert(game, None, Some(&row.stem), force).err(),
        Some(2) => app.show_import_log(game),
        _ => {}
    }
    head.end();
    if evolved { progress(ui, app, game, &rows); }
    if let Some(note) = &app.imports.note {
        wrapped(ui, note, theme::WARN);
    }
    detail_body(ui, app, row);
}

/// Select the source for this map and ask for definitions only on first use.
fn start_evolved(app: &mut App, stem: &str) -> Option<String> {
    let container = app.campaign_evolved_import_source(stem).or_else(|| rfd::FileDialog::new().set_title("Choose the Campaign Evolved container").add_filter("IoStore container", &["utoc"]).pick_file())?;
    let path = container.to_string_lossy();
    match app.campaign_evolved_import_start(&path, stem, None, None) {
        Ok(_) => None,
        Err(e) if e == "definitions folder is not set" || e.starts_with("definitions folder does not exist:") || e.starts_with("invalid tag definitions:") => {
            let definitions = rfd::FileDialog::new().set_title("Choose schema JSON folder (haloce_evolved)").pick_folder()?;
            app.campaign_evolved_import_start(&path, stem, None, Some(&definitions.to_string_lossy())).err()
        }
        Err(e) => Some(e),
    }
}

/// The picked map under its head: where it came from, then the import
/// log when it is open, else its gaps by tag kind.
fn detail_body(ui: &Ui, app: &mut App, row: &MapRow) {
    let game = current_game(app);
    if game == campaign_evolved_import::game() {
        drawer::section(ui, "Import destination", None);
        ui.text_wrapped(app.data_root().join("tags/campaign-evolved/levels/e10.toml").display().to_string());
        if let Some(source) = app.campaign_evolved_import_source(&row.stem) {
            ui.text_wrapped(format!("Source · {}", source.display()));
        }
        ui.text_wrapped("E10 imports as an untextured grey box from collision geometry. Objects use Halo 1 counterparts and named stand-ins. Campaign scripting, authored lighting and Unreal visuals are not converted.");
        ui.text_wrapped("The imported level currently stalls during game startup. Import makes it available for inspection in Studio.");
    }
    if let Some(log) = &app.imports.log
        && log.game == game && log.map == app.imports.picked
    {
        drawer::section(ui, &format!("Import log \u{b7} {}", log.map.as_deref().unwrap_or(game.dir())), Some(log.lines.len()));
        let mut back = false;
        let mut refresh = false;
        let mut reveal = None;
        controls::action_group(ui, |actions| {
            back = actions.ghost("Back", "imports-log-back");
            refresh = actions.ghost("Refresh", "imports-log-refresh");
            if log.path.is_some() && actions.ghost("Reveal in Finder", "imports-log-file") {
                reveal = log.path.clone();
            }
        });
        if log.lines.is_empty() {
            controls::note(ui, "The last conversion has no entries for this map.", None);
        }
        for text in &log.lines {
            ui.text_wrapped(text);
        }
        if back {
            app.imports.log = None;
        } else if refresh {
            app.show_import_log(game);
        } else if let Some(path) = reveal {
            app.dispatch(crate::app::Action::RevealPath(path.to_string_lossy().into_owned()));
        }
        return;
    }
    let from = row.from.map_or(String::new(), |f| format!(" \u{b7} from {}", f.replace('_', " ")));
    line(ui, &format!("{} \u{b7} {}{from}", row.stem, row.group.label().to_lowercase()), Some(theme::FAINT));
    if row.refused > 0 {
        wrapped(ui, &format!("{} refused: its tags reach an errored tag", thousands(row.refused)), theme::WARN);
    }
    if row.gaps() == 0 {
        let (state, colour) = map_status(row);
        line(ui, if state.is_empty() { "No gaps" } else { &state }, Some(colour));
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
        theme::group_header(ui, &format!("{heading} ({})", thousands(total)));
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
    use super::*;

    fn map(stem: &str, state: &'static str) -> MapRow {
        use crate::app::imports_titles::{group_of, title_of};
        let game = Game::Halo1;
        MapRow {
            game,
            stem: stem.to_owned(),
            title: title_of(game, stem),
            group: group_of(game, stem, None),
            state,
            from: None,
            source: None,
            kind: None,
            errors: vec![],
            losses: vec![],
            refused: 0,
        }
    }

    #[test]
    fn a_clean_map_needs_no_status_and_a_failure_keeps_its_counts() {
        let mut row = map("b30", "converted");
        assert!(map_status(&row).0.is_empty());
        row.state = "failed";
        row.errors.push("missing tag".into());
        row.refused = 2;
        assert_eq!(map_status(&row).0, "Failed · 1 error · 2 refused");
    }

    #[test]
    fn clean_imports_and_group_headers_each_own_their_row() {
        use crate::probe;
        use dear_imgui_rs::Condition;
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut ctx, _fonts) = crate::context(None);
        ctx.font_atlas().try_claim_legacy_renderer().unwrap().build();
        ctx.io_mut().set_display_size([1000.0, 800.0]);
        ctx.io_mut().set_delta_time(1.0 / 60.0);
        let rows = [
            map("a10", "converted"),
            map("b30", "converted"),
            map("beavercreek", "converted"),
            map("bloodgulch", "not_converted"),
            map("carousel", "converted"),
            map("ui", "converted"),
        ];
        let mut view = imports::Imports::default();
        view.picked = Some("beavercreek".into());
        for width in [880.0, 240.0] {
            let ui = ctx.frame();
            probe::begin();
            ui.window("Imports list")
                .size([width, 680.0], Condition::Always)
                .build(|| maps(ui, &mut view, Game::Halo1, &rows));
            let items: Vec<_> = probe::items().into_iter()
                .filter(|item| item.label.contains("##imp-"))
                .collect();
            // Three headers and five visible maps, with Other folded.
            assert_eq!(items.len(), 8, "{items:?}");
            for pair in items.windows(2) {
                assert!(pair[0].rect[3] <= pair[1].rect[1], "overlap at {width}: {pair:?}");
            }
            for item in items.iter().filter(|item| item.label.contains("###imp-")) {
                let [x0, y0, x1, y1] = item.rect;
                assert!(x1 - x0 > width * 0.8, "row starts in another column: {item:?}");
                assert_eq!(y1 - y0 > theme::row_h(), width < 300.0);
            }
            let _ = ctx.render_legacy();
        }
    }

    #[test]
    fn populated_imports_drawer_keeps_maps_in_their_pane_and_on_distinct_rows() {
        use crate::play::testing::Temp;
        use crate::probe;
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let temp = Temp::new("imports-drawer");
        let levels = ::content::store::tags_root(&temp.0).join("halo1/levels");
        std::fs::create_dir_all(&levels).unwrap();
        for stem in [
            "a10", "a30", "a50", "b30", "b40", "c10", "c20", "c40", "d20", "d40",
            "beavercreek", "bloodgulch", "boardingaction", "carousel", "chillout", "damnation",
            "dangercanyon", "deathisland", "gephyrophobia", "hangemhigh", "icefields", "infinity",
            "longest", "prisoner", "putput", "ratrace", "sidewinder", "timberland", "wizard",
            "a_very_long_custom_multiplayer_level_name", "ui", "shared",
        ] {
            let kind = if stem.len() == 3 { "campaign" } else { "multiplayer" };
            let text = format!(
                "stem = '{stem}'\nkind = '{kind}'\nsource = 'ce'\nsandbox = 'halo1'\nscenario = 'scnr:halo1\\levels\\{stem}'\n"
            );
            std::fs::write(levels.join(format!("{stem}.toml")), text).unwrap();
        }
        let mut app = App::new();
        app.set_data_root(temp.0.clone());
        app.set_content_folder(temp.0.join("disc"));
        app.imports_show(true, Some(Game::Halo1));
        app.imports.picked = Some("beavercreek".into());
        assert_eq!(app.imports_rows(Game::Halo1, true).len(), 32);
        let (mut ctx, _fonts) = crate::context(None);
        ctx.font_atlas().try_claim_legacy_renderer().unwrap().build();
        ctx.io_mut().set_display_size([1600.0, 2200.0]);
        ctx.io_mut().set_delta_time(1.0 / 60.0);
        for width in [1000.0, 260.0] {
            let ui = ctx.frame();
            probe::begin();
            list_pane(ui, &mut app, Rect { pos: [0.0, 80.0], size: [width, 2100.0] });
            detail_pane(ui, &mut app, Rect { pos: [width + 2.0, 80.0], size: [400.0, 2100.0] });
            let items: Vec<_> = probe::items().into_iter().filter(|item| item.label.contains("##imp-")).collect();
            // Ten campaign maps, twenty multiplayer maps, three headers. Other starts folded.
            assert_eq!(items.len(), 33, "{items:?}");
            for pair in items.windows(2) {
                assert!(pair[0].rect[3] <= pair[1].rect[1], "overlap at {width}: {pair:?}");
            }
            for item in items.iter().filter(|item| item.label.contains("###imp-")) {
                let [left, _, right, _] = item.rect;
                assert!(left >= 0.0 && right <= width && right - left > 0.75 * width, "{item:?}");
            }
            let _ = ctx.render_legacy();
        }
    }

    #[test]
    fn numbers_group_in_thousands() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1000), "1,000");
        assert_eq!(thousands(3032), "3,032");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }
}
