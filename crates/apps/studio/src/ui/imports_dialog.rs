//! The Imports dialog (docs/apps/studio/imports.md): Halo 1 and Halo 3 maps
//! with their conversion state, a running conversion's progress, the last
//! error and each map's gaps, and the actions to convert, convert again,
//! open a map and open the log. Opened from the Content menu's **Imports...**
//! and `imports.view`; the state is the app's (`app::imports`), read from the
//! store's files, shared with the `imports.*` methods.
use dear_imgui_rs::{Key, StyleColor, Ui, WindowFlags};
use h1_store::key::Game;

use super::{controls, states};
use crate::app::App;
use crate::app::imports::{self, MapRow};
use crate::app::panel_state::Loading;
use crate::play::LinkTone;
use crate::theme;

const POPUP: &str = "Imports###imports-dialog";
/// The dialog's inner width, points.
const WIDTH: f32 = 640.0;
/// Rows of the map list shown before it scrolls.
const ROWS: usize = 14;

/// Draws the dialog while it is open.
pub(super) fn modal(ui: &Ui, app: &mut App) {
    if !app.imports.open {
        return;
    }
    if !ui.is_popup_open(POPUP) {
        ui.open_popup(POPUP);
    }
    let Some(_modal) = ui
        .begin_modal_popup_config(POPUP)
        .flags(WindowFlags::ALWAYS_AUTO_RESIZE | WindowFlags::NO_SAVED_SETTINGS)
        .begin()
    else {
        return;
    };
    app.poll_content();
    ui.text("Imports");
    ui.text_disabled("Halo 1 and Halo 3 maps converted into the tag store, read from what each conversion left there");
    ui.separator();
    let labels: Vec<&str> = Game::ALL.iter().map(|g| crate::app::store_levels::label(*g)).collect();
    if let Some(i) = controls::segmented(ui, &labels, "imports-game", app.imports.tab.min(Game::ALL.len() - 1)) {
        app.imports.tab = i;
        app.imports.picked = None;
    }
    let game = Game::ALL[app.imports.tab.min(Game::ALL.len() - 1)];
    let rows = app.imports_rows(game, false);
    head(ui, app, game, &rows);
    sources(ui, app, game);
    list(ui, app, game, &rows);
    if let Some(stem) = app.imports.picked.clone()
        && let Some(row) = rows.iter().find(|r| r.stem == stem)
    {
        detail(ui, app, game, row);
    }
    ui.separator();
    if let Some(note) = &app.imports.note {
        controls::readout(ui, note, Some(theme::WARN));
    }
    if controls::ghost(ui, "Open the log", "imports-log") {
        app.imports.show_console = true;
    }
    ui.set_item_tooltip("Opens the Console on the last conversion Studio ran; the store's own import.log is in imports.log");
    ui.same_line();
    if controls::ghost(ui, "Read again", "imports-reread") {
        app.imports_forget();
    }
    ui.same_line();
    if controls::action(ui, "Close", "imports-close") || ui.is_key_pressed(Key::Escape) {
        ui.close_current_popup();
        app.imports.open = false;
    }
}

/// The converter, when the last import ended and the counts.
fn head(ui: &Ui, app: &App, game: Game, rows: &[MapRow]) {
    let count = |s: &str| rows.iter().filter(|r| r.state == s).count();
    let read = app.imports_header(game);
    let converter = read.0.as_deref().unwrap_or("not run");
    let last = read.1.map_or_else(|| "never".to_owned(), imports::stamp);
    controls::readout(ui, &format!("Converter {converter} \u{b7} last import {last}"), None);
    controls::readout(
        ui,
        &format!(
            "{} converted \u{b7} {} stale \u{b7} {} failed \u{b7} {} not converted",
            count("converted"),
            count("stale"),
            count("failed"),
            count("not_converted")
        ),
        Some(if count("failed") > 0 { theme::WARN } else { theme::DIM }),
    );
}

/// The game's sources of the disc folder: their state, Convert and the
/// running conversion's bar.
fn sources(ui: &Ui, app: &mut App, game: Game) {
    let list = app.imports_sources(game);
    if list.is_empty() {
        controls::readout(ui, "The disc folder holds no source of this game", Some(theme::FAINT));
    }
    let busy = app.content_progress().map(|p| format!("{} is converting", p.source));
    let mut ask: Option<(String, bool)> = None;
    for s in &list {
        let id = crate::app::content_sources::source_id(s);
        let state = app.content_state(s);
        ui.text(s.kind.label());
        if ui.is_item_hovered() {
            ui.set_item_tooltip(s.path.display().to_string());
        }
        ui.same_line();
        let (text, tone) = match state {
            "installing" => ("Converting", LinkTone::Live),
            "installed" => ("Up to date", LinkTone::View),
            "stale" => ("Out of date", LinkTone::Warn),
            _ => ("Not converted", LinkTone::Notice),
        };
        theme::link_badge(ui, tone, text);
        ui.same_line();
        let verb = if state == "installed" { "Convert again" } else if state == "stale" { "Update" } else { "Convert" };
        if controls::action_off(ui, verb, &format!("imports-convert-{id}"), busy.as_deref()) {
            ask = Some((id.clone(), state == "installed"));
        }
        ui.set_item_tooltip("Converts every map of this source that is new or out of date; Convert again converts them all");
        if let Some(p) = app.content_progress().filter(|p| p.source == id) {
            let mut loading = Loading::step(if p.line.is_empty() { "Converting".to_owned() } else { p.line.clone() });
            if p.total > 0 {
                loading = loading.fraction(p.done as f32 / p.total as f32);
            }
            states::loading(ui, &loading);
        }
        if let Some((source, Err(e))) = app.content_last_install()
            && *source == id
        {
            states::failed(ui, "The conversion did not finish", e);
        }
    }
    if let Some((id, force)) = ask {
        app.imports.note = app.imports_convert(game, Some(&id), None, force).err();
    }
}

/// The search, the problems switch and the maps.
fn list(ui: &Ui, app: &mut App, game: Game, rows: &[MapRow]) {
    ui.spacing();
    theme::search(ui, "imports-search", "Search maps", &mut app.imports.query, 260.0);
    ui.same_line();
    let mut only = app.imports.only_problems;
    if controls::toggle(ui, "Problems only", "imports-problems", &mut only) {
        app.imports.only_problems = only;
    }
    ui.set_item_tooltip("Maps that are not converted, failed, out of date, or converted with gaps");
    let query = app.imports.query.trim().to_lowercase();
    let shown: Vec<&MapRow> = rows
        .iter()
        .filter(|r| query.is_empty() || r.stem.contains(&query))
        .filter(|r| !app.imports.only_problems || r.state != "converted" || r.gaps() > 0)
        .collect();
    if shown.is_empty() {
        controls::readout(ui, if rows.is_empty() { "No maps: the disc folder and the store hold none" } else { "No map matches" }, Some(theme::FAINT));
        return;
    }
    let spacing = ui.clone_style().item_spacing()[1];
    let row_h = theme::control_h() + spacing;
    theme::bounded_list(ui, "##imports-maps", WIDTH, row_h, shown.len(), ROWS, || {
        for r in &shown {
            let picked = app.imports.picked.as_deref() == Some(r.stem.as_str());
            if ui
                .selectable_config(format!("{}###imp-{}-{}", r.stem, game.dir(), r.stem))
                .selected(picked)
                .size([WIDTH - 260.0, 0.0])
                .build()
            {
                app.imports.picked = (!picked).then(|| r.stem.clone());
            }
            ui.same_line();
            let (text, tone) = state_chip(r.state);
            theme::link_badge(ui, tone, text);
            if r.gaps() > 0 {
                ui.same_line();
                let _dim = ui.push_style_color(StyleColor::Text, theme::DIM);
                ui.text(crate::app::frame::plural(r.gaps(), "gap", "gaps"));
            }
        }
    });
}

fn state_chip(state: &str) -> (&'static str, LinkTone) {
    match state {
        "converted" => ("Converted", LinkTone::View),
        "converting" => ("Converting", LinkTone::Live),
        "failed" => ("Failed", LinkTone::Error),
        "stale" => ("Out of date", LinkTone::Warn),
        _ => ("Not converted", LinkTone::Notice),
    }
}

/// The picked map: why it failed, what it left out, and its actions.
fn detail(ui: &Ui, app: &mut App, game: Game, row: &MapRow) {
    ui.separator();
    ui.text(&row.stem);
    if let Some(kind) = row.kind {
        ui.same_line();
        ui.text_disabled(kind);
    }
    let ok = matches!(row.state, "converted" | "stale");
    if controls::action_off(ui, "Open", "imports-open", (!ok).then_some("Convert the map first")) {
        app.imports.note = app.imports_open(game, &row.stem).err();
        if app.imports.note.is_none() {
            ui.close_current_popup();
            app.imports.open = false;
        }
    }
    ui.same_line();
    let busy = app.content_progress().map(|p| format!("{} is converting", p.source));
    let off = busy.or_else(|| row.source.is_none().then(|| "The disc folder holds no source of this map".to_owned()));
    let verb = if row.state == "converted" { "Convert again" } else { "Convert" };
    if controls::action_off(ui, verb, "imports-convert-map", off.as_deref()) {
        app.imports.note = app.imports_convert(game, None, Some(&row.stem), row.state == "converted").err();
    }
    ui.set_item_tooltip("Converts the map's source: every map of it that is new or out of date (again: all of them)");
    if let Some(e) = row.errors.first() {
        controls::readout(ui, &format!("Last error: {e}"), Some(theme::ERROR));
    }
    if row.refused > 0 {
        controls::readout(ui, &format!("{} refused: its tags reach an errored tag", row.refused), Some(theme::WARN));
    }
    if row.gaps() == 0 {
        controls::readout(ui, "No gaps: nothing was left out", Some(theme::FAINT));
        return;
    }
    let all: Vec<(&str, &String)> = row.errors.iter().map(|e| ("error", e)).chain(row.losses.iter().map(|l| ("left out", l))).collect();
    let spacing = ui.clone_style().item_spacing()[1];
    theme::bounded_list(ui, "##imports-gaps", WIDTH, ui.text_line_height() + spacing, all.len(), 8, || {
        for (what, text) in &all {
            let colour = if *what == "error" { theme::ERROR } else { theme::DIM };
            ui.text_colored(colour, controls::fit_text(ui, &format!("{what}: {text}"), WIDTH - 24.0));
            if ui.is_item_hovered() {
                ui.set_item_tooltip(text);
            }
        }
    });
}
