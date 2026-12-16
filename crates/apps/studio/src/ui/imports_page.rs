//! The Imports page (docs/apps/studio/imports.md), a page of the strip
//! (`LinkPage::Imports`): Halo 1, Halo 3 and Campaign Evolved maps by game
//! and group with their conversion state, a running conversion's progress,
//! and the picked map's details, gaps and actions beside the list.
//!
//! ```text
//! ▣ Imports                          [Halo 1|Halo 3|Evolved]  [Search maps]   Problems only ◯
//! ──────────────────────────────────────────────────────────────────────────────────────────
//! 31 converted · 1 failed
//! ┃ Converting Halo 3 (Xbox 360 disc)                                                 37%
//! ┃ ■■■■■■■■■■■□□□□□□□□□□□□□□□□□□  040_voi
//!  ▣ Overview                │ Halo 3                          converter h3.119 · 2026-12-11
//!  v Campaign           10   │ ┌ Sources ──────────────────────────────────────────────────┐
//!  ● Sierra 117  010_jungle  │ │ Halo 3 (Xbox 360 disc)  11 of 14 converted    [Convert]   │
//!  ○ The Storm   040_voi     │ │ ▓▓▓▓▓▓▓▓▓▓▓░░░                                            │
//!  > Multiplayer        20   │ └───────────────────────────────────────────────────────────┘
//! ```
//!
//! Opened from File > **Imports...**, `imports.view`, a Halo 1
//! map's Import card and the footer's activity element while a conversion
//! runs. The state is the app's (`app::imports`), read from the store's
//! files and shared with the `imports.*` methods.
//!
//! Every line is fitted or wrapped to its pane: nothing here grows the
//! window.
use dear_imgui_rs::{StyleColor, Ui, WindowFlags};
use h1_store::key::Game;

use super::{controls, states};
use crate::app::App;
use crate::app::imports::{self, MapRow, SourceRow, Summary, kind_name};
use crate::app::imports_titles::Group;
use crate::play::LinkTone;
use crate::theme::{self, ButtonKind, icon};
use crate::ui::controls::drawer;
use crate::ui::map_list::MapListUi;
use crate::viewport::Gpu;

/// Gaps listed under one tag kind before the rest are counted.
const ITEMS_SHOWN: usize = 200;

/// `1234567` as `1,234,567`.
fn thousands(n: usize) -> String {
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

/// The game the page shows.
fn current_game(app: &App) -> Game {
    let games = Game::all();
    games[app.imports.tab.min(games.len() - 1)]
}

/// The head's search field's width.
const SEARCH_W: f32 = 260.0;

/// The list column's width in a page `width` wide.
fn list_width(width: f32) -> f32 {
    if width < 640.0 { (width * 0.42).floor() } else { (width * 0.32).clamp(300.0, 480.0).floor() }
}

/// Whether `game` is Campaign Evolved, whose page is a source browser.
fn is_evolved(game: Game) -> bool {
    game == campaign_evolved_import::game()
}

/// What the page needs to draw a map's picture: the window's GPU and the
/// uploaded pictures (none in a test that draws without one).
pub(super) struct Preview<'a, 'g> {
    pub gpu: &'a mut Gpu<'g>,
    pub pictures: &'a mut MapListUi,
}

/// The whole page: its head across the width (the game, the search, the
/// problems switch), a running conversion's band under it, then the maps
/// by group on the left and, beside them, the picked map (its verdict, its
/// commands, its gaps or its log) or, with none picked, the game's
/// overview: its sources with their Convert, the maps that need a look and
/// the last conversion. A game with no source and no map is one empty
/// state across the page. `dialogs` lets the page open the system's file
/// pickers.
pub(super) fn draw(ui: &Ui, app: &mut App, mut preview: Option<Preview<'_, '_>>, dialogs: bool) {
    app.poll_content();
    let game = current_game(app);
    let rows = app.imports_rows(game, false);
    let bare = !is_evolved(game) && rows.is_empty() && app.imports_source_rows(game, &rows).is_empty();
    app.imports.running_map = running_map(app, &rows);
    head(ui, app, game, &rows, bare);
    progress(ui, app, game, &rows);
    if let Some(note) = app.imports.note.clone()
        && states::error_action(ui, &crate::app::panel_state::Failure::new("That did not start", note), "Dismiss###imports-note")
    {
        app.imports.note = None;
    }
    if bare {
        empty_page(ui, app, game, dialogs);
        return;
    }
    let width = list_width(ui.content_region_avail()[0]);
    theme::panel_pane(ui, &format!("##imports-maps-{}", game.dir()), width, WindowFlags::empty(), || {
        list(ui, app, game, &rows);
    });
    drawer::beside(ui);
    theme::panel_pane(ui, "##imports-detail", 0.0, WindowFlags::empty(), || {
        let row = app.imports.picked.as_deref().and_then(|stem| rows.iter().find(|r| r.stem == stem));
        match (app.imports.picked.is_some(), row) {
            (true, Some(row)) => detail(ui, app, game, row, &rows, preview.as_mut(), dialogs),
            (true, None) => {
                drawer::empty(ui, icon::SEARCH, "That map is not in the list", "Pick another on the left.", None);
            }
            (false, _) => overview(ui, app, game, &rows, dialogs),
        }
    });
}

/// The map the running conversion is on: the row whose stem the
/// installer's latest line names, the longest stem winning.
fn running_map(app: &App, rows: &[MapRow]) -> Option<String> {
    let p = app.content_progress().filter(|p| p.finished.is_none())?;
    let line = p.line.to_lowercase();
    rows.iter().filter(|r| r.state == "converting" && r.source.as_deref().is_none_or(|s| s == p.source) && line.contains(&r.stem)).max_by_key(|r| r.stem.len()).map(|r| r.stem.clone())
}

/// What a map's state was before the running conversion took it over.
fn last_state(r: &MapRow) -> &'static str {
    if r.state != "converting" {
        r.state
    } else if r.from.is_some() {
        "converted"
    } else if !r.errors.is_empty() || r.refused > 0 {
        "failed"
    } else {
        "not_converted"
    }
}

/// The page's head (`controls::page_head`): the mark and **Imports**, then
/// the game, the search and the problems switch at the right (only the game
/// where there is nothing to search); the game's counts are the body's stat
/// line under it, so the head never moves as they change. While a source
/// converts the line says how far it is and keeps the last run's results as
/// the last run's.
fn head(ui: &Ui, app: &mut App, game: Game, rows: &[MapRow], bare: bool) {
    let evolved = is_evolved(game);
    let s = Summary::of(rows);
    let mut parts: Vec<(String, [f32; 4])> = Vec::new();
    // The job is global: only the game whose maps it converts shows it.
    let running = app.content_progress().filter(|p| p.finished.is_none()).filter(|_| rows.iter().any(|r| r.state == "converting"));
    if bare {
    } else if evolved && app.campaign_evolved_scan().is_some() {
        parts.push(("Source browser".into(), theme::DIM));
    } else if rows.is_empty() {
        parts.push(("Nothing imported yet".into(), theme::FAINT));
    } else if running.is_some() {
        // The band under the head says how far; this keeps the earlier results apart.
        let was = |what: &str| rows.iter().filter(|r| last_state(r) == what).count();
        let mut last = format!("last run: {} converted", was("converted"));
        for (n, what) in [(was("stale"), "out of date"), (was("failed"), "failed")] {
            if n > 0 {
                last.push_str(&format!(" \u{b7} {n} {what}"));
            }
        }
        parts.push((last, theme::FAINT));
    } else {
        // Each map is counted once, so the parts add up to the maps listed.
        parts.push((format!("{} up to date", s.converted), if s.converted > 0 { theme::OK } else { theme::DIM }));
        for (n, what, tone) in [
            (s.stale, "out of date (they still open)", theme::WARN),
            (s.failed, "failed", theme::ERROR),
            (s.not_converted, "not converted", theme::DIM),
        ] {
            if n > 0 {
                parts.push((format!("{n} {what}"), tone));
            }
        }
    }
    let games = Game::all();
    let options: Vec<drawer::Segment<'_>> = games.iter().map(|g| (crate::app::store_levels::label(*g), None)).collect();
    let tab = app.imports.tab.min(games.len() - 1);
    let only = app.imports.only_problems;
    let acts = [drawer::Act::Switch {
        text: "Problems only",
        id: "imports-problems",
        on: only,
        tip: if evolved { "Show containers and assets with errors or deferred decoding" } else { "Show maps that are not converted, or have errors or skipped tags" },
    }];
    // The sources are the Games page's: one command there from every game.
    let games_act = [drawer::Act::button("Open Games", "imports-open-games", ButtonKind::Ghost).tip("The discs and maps in your disc folder")];
    use controls::page_head::{GAP, acts_width, filter_width};
    let right = filter_width(ui, &options) + GAP + acts_width(ui, &games_act) + if bare { 0.0 } else { SEARCH_W + acts_width(ui, &acts) + 2.0 * GAP };
    let mut head = controls::page_head(ui, (icon::PACKAGE, theme::DIM), "Imports", "", right);
    if let Some(i) = head.filter("imports-game", &options, tab) {
        app.imports.tab = i;
        app.imports.picked = None;
        app.imports.log = None;
    }
    let mut clicked = None;
    if !bare {
        head.search("imports-search", if evolved { "Search maps and assets" } else { "Search maps" }, &mut app.imports.query, SEARCH_W);
        clicked = head.acts(&acts);
    }
    let open_games = head.acts(&games_act).is_some();
    head.end();
    controls::stat_line(ui, &parts);
    if clicked == Some(0) {
        app.imports.only_problems = !only;
    }
    if open_games {
        app.dispatch(crate::app::Action::OpenPage(crate::app::shell::LinkPage::Games.key().into()));
    }
}

/// A game with no source and no map: one empty state across the page, the
/// folder Studio looked in and the command that adds a source.
fn empty_page(ui: &Ui, app: &mut App, game: Game, dialogs: bool) {
    let label = crate::app::store_levels::label(game);
    // The disc folder is shared by every game: choosing another would drop
    // the sources of the others, so a folder that holds any is not replaced.
    let others = app.content().map_or(0, |f| f.scan.sources.len());
    let searched = app.content_folder().map_or("No disc folder is set.".to_owned(), |f| format!("Studio looked in {}.", f.display()));
    let (hint, action) = if others > 0 {
        (format!("{searched} It holds sources for other games but none for {label}. Add a {label} disc image or its maps to that folder and they are listed here."), "Show disc folder".to_owned())
    } else {
        (format!("{searched} Add a {label} disc image or a folder of its maps and Studio lists the maps here, ready to convert."), format!("Add {label} source\u{2026}"))
    };
    if controls::view_state_marked(ui, controls::ViewState::Empty, icon::PACKAGE, &format!("No {label} source yet"), &hint, Some((&action, "imports-add-source"))) {
        if others > 0 {
            if let Some(folder) = app.content_folder() {
                app.reveal_path(&folder.display().to_string());
            }
        } else {
            match dialogs.then(|| rfd::FileDialog::new().set_title(format!("Choose the folder holding your {label} disc or maps")).pick_folder()).flatten() {
                Some(path) => app.set_content_folder(path),
                None if !dialogs => app.imports.note = Some("File pickers open in the window only".to_owned()),
                None => {}
            }
        }
    }
}
/// The list column: the game's **Overview** row first (the overview beside
/// it), then the maps by group.
fn list(ui: &Ui, app: &mut App, game: Game, rows: &[MapRow]) {
    let overview = if is_evolved(game) { "Source browser" } else { "Overview" };
    let id = format!("{overview}###imports-overview");
    let hit = drawer::Row::new(&id, overview)
        .glyph(icon::PACKAGE, theme::DIM)
        .selected(app.imports.picked.is_none())
        .tip("The game's sources, the maps that need a look and what the conversion left out")
        .draw(ui);
    if hit.clicked {
        app.imports.picked = None;
        app.imports.log = None;
    }
    theme::section_gap(ui);
    maps(ui, &mut app.imports, game, rows);
}

/// The game with no map picked: Campaign Evolved's source browser, or the
/// game's sources, the maps that need a look, worst first, and the last
/// conversion.
fn overview(ui: &Ui, app: &mut App, game: Game, rows: &[MapRow], dialogs: bool) {
    if is_evolved(game) {
        evolved_sources(ui, app, dialogs);
        let query = app.imports.query.clone();
        super::campaign_evolved_scan::draw(ui, app, &query, app.imports.only_problems);
        return;
    }
    let label = crate::app::store_levels::label(game);
    let list = app.imports_source_rows(game, rows);
    let s = Summary::of(rows);
    if s.converted + s.stale == 0 && s.converting == 0 && !list.is_empty() {
        controls::notice(ui, icon::INFO, "Nothing converted yet", &format!("Convert a {label} source below. Its maps then open in Studio and in the game."), None);
    }
    sources(ui, app, game, &list);
    needs_attention(ui, app, rows);
    last_conversion(ui, app, game, rows);
}

/// How bad a map's trouble is, 0 the worst: failed, then errors, skipped
/// tags, out of date, not converted. `Some` for exactly the maps
/// [`MapRow::is_problem`] says need a look: the Problems switch, the
/// counts and this list share that one test.
fn trouble(r: &MapRow) -> Option<u8> {
    if !r.is_problem() {
        return None;
    }
    match r.state {
        "failed" => Some(0),
        "converting" => None,
        "not_converted" => Some(4),
        _ if !r.errors.is_empty() => Some(1),
        _ if r.refused > 0 => Some(2),
        "stale" => Some(3),
        _ => None,
    }
}

/// The maps that need a look, worst first, each a row that picks its map.
fn needs_attention(ui: &Ui, app: &mut App, rows: &[MapRow]) {
    let query = app.imports.query.trim().to_lowercase();
    const SHOWN: usize = 8;
    let mut bad: Vec<(&MapRow, u8)> = rows.iter().filter_map(|r| Some((r, trouble(r)?))).collect();
    // The search filters this card with the list beside it.
    bad.retain(|(r, _)| query.is_empty() || r.stem.contains(&query) || r.title.to_lowercase().contains(&query));
    bad.sort_by(|(a, x), (b, y)| x.cmp(y).then(b.errors.len().cmp(&a.errors.len())).then(a.title.cmp(&b.title)));
    // Maps that are only waiting need no card: the notice above says so.
    // A failure, error or out-of-date map always does, converted or not.
    let converted = rows.iter().any(|r| matches!(r.state, "converted" | "stale"));
    if !query.is_empty() && bad.is_empty() {
        return;
    }
    if !converted && bad.iter().all(|(_, level)| *level == 4) {
        return;
    }
    let all = app.imports.attention_all;
    let mut pick = None;
    let mut toggle = false;
    controls::card(ui, "##imports-attention", controls::CardHead::new("Needs attention").count(bad.len()), || {
        if bad.is_empty() {
            controls::note(ui, "No problems: every converted map opens.", Some(theme::OK));
        }
        let shown = if all { bad.len() } else { SHOWN };
        for (r, level) in bad.iter().take(shown) {
            let (status, ink) = map_status(r);
            let tone = if *level == 0 { theme::ERROR } else { theme::WARN };
            let id = format!("{}###imports-problem-{}", r.title, r.stem);
            if drawer::Row::new(&id, &r.title).glyph(icon::ALERT, tone).meta(&status, ink).tip("Open this map's details").draw(ui).clicked {
                pick = Some(r.stem.clone());
            }
        }
        if bad.len() > SHOWN {
            let text = if all { "Show fewer".to_owned() } else { format!("Show all {}", bad.len()) };
            toggle = controls::action(ui, &text, "imports-attention-all");
        }
    });
    if let Some(stem) = pick {
        app.imports.log = None;
        app.imports.picked = Some(stem);
    }
    if toggle {
        app.imports.attention_all = !all;
    }
}

/// Campaign Evolved's source commands above its browser: the pickers and
/// the weapons and player import, which belong to the source, not to a map.
fn evolved_sources(ui: &Ui, app: &mut App, dialogs: bool) {
    let no_picker: Option<&str> = None;
    let content_off = if app.campaign_evolved_content_source().is_some() { None } else { no_picker };
    let mut clicked = None;
    controls::action_group(ui, |g| {
        let tips = [
            "Open one .utoc or .pak container",
            "Open an installation's Paks folder",
            "Choose the folder of tag definitions (haloce_evolved)",
            "Import the weapons, player and hands from the shared container",
        ];
        for (i, (text, id, kind, off)) in [
            ("Open pak\u{2026}", "imports-pak", ButtonKind::Secondary, no_picker),
            ("Open folder\u{2026}", "imports-paks", ButtonKind::Secondary, no_picker),
            ("Definitions\u{2026}", "imports-definitions", ButtonKind::Ghost, no_picker),
            ("Import weapons and player", "imports-evolved-content", ButtonKind::Secondary, content_off),
        ]
        .into_iter()
        .enumerate()
        {
            let label = format!("{text}###{id}");
            let width = theme::action_width(g.ui(), &label, kind);
            let hit = g.item(width, |ui| {
                let hit = {
                    let _off = theme::off(ui, off);
                    theme::button(ui, &label, kind)
                };
                if off.is_none() {
                    ui.set_item_tooltip(tips[i]);
                }
                hit
            });
            if hit {
                clicked = Some(i);
            }
        }
    });
    // A headless draw has no file pickers: pressing one says so.
    if clicked.is_some() && !dialogs && clicked != Some(3) {
        app.imports.note = Some("File pickers open in the window only".to_owned());
        return;
    }
    match clicked {
        Some(0) => {
            if let Some(path) = rfd::FileDialog::new().add_filter("Campaign Evolved containers", &["utoc", "pak"]).pick_file()
                && let Some(map) = path.file_stem().and_then(|s| s.to_str()).map(str::to_owned)
            {
                app.dispatch(crate::app::Action::SelectEvolvedMap { path, map });
            }
        }
        Some(1) => {
            if let Some(path) = rfd::FileDialog::new().set_title("Choose the Paks folder").pick_folder() {
                app.dispatch(crate::app::Action::SelectEvolvedMap { path, map: String::new() });
            }
        }
        Some(2) => {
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
        Some(3) => app.imports.note = start_evolved_content(app, dialogs),
        _ => {}
    }
}

/// The running conversion, under the head so it is seen the moment the
/// page is: a band with what converts, its share and the installer's
/// latest line. A finished or failed Campaign Evolved import says so here.
fn progress(ui: &Ui, app: &App, game: Game, rows: &[MapRow]) {
    if let Some(p) = app.campaign_evolved_import_latest() {
        let status = p["status"].as_str().unwrap_or("");
        if status == "running" {
            let stage = match p["stage"].as_str().unwrap_or("") {
                "read_scenario" => "Reading the scenario",
                "read_objects" => "Reading weapons and players",
                "write_tags" => "Writing tags",
                "sweep" => "Cleaning up superseded tags",
                "index" => "Updating the store index",
                "store_scenario" => "Saving the source scenario",
                _ => "Importing",
            };
            let done = p["done"].as_u64().unwrap_or(0);
            let total = p["total"].as_u64().unwrap_or(0);
            let subject = if p["level"] == "campaign-evolved/player-weapons" { "weapons and player" } else { "E10" };
            let share = (total > 0).then(|| done as f32 / total as f32);
            running_band(ui, &format!("Importing {subject}"), share, stage);
            return;
        } else if is_evolved(game) && status == "done" && p["content"].is_object() {
            controls::notice(
                ui,
                icon::CHECK,
                "Weapons, player and hands imported",
                "Choose Campaign Evolved for Weapons or Player in Sandbox Options. The report lists host features and remaining conversion gaps.",
                None,
            );
            return;
        } else if is_evolved(game) && status == "failed" {
            states::failed(ui, "The import did not finish", p["error"].as_str().unwrap_or("Unknown error"));
            return;
        } else if is_evolved(game)
            && let Some(warning) = p["cleanup_warning"].as_str()
        {
            controls::notice(ui, icon::ALERT, "Superseded tags were not removed", warning, None);
        }
    }
    let Some(p) = app.content_progress().filter(|p| p.finished.is_none()) else {
        return;
    };
    // The job is global, so its source is named from its own id, whatever game the page shows.
    let what = p.source.split_once(':').and_then(|(slug, _)| cmd_import::Kind::from_slug(slug)).map_or_else(|| p.source.clone(), |k| k.label().to_owned());
    let share = (p.total > 0).then(|| p.done as f32 / p.total as f32);
    let now = app.imports.running_map.as_deref().and_then(|stem| rows.iter().find(|r| r.stem == stem));
    // The gauge's unit is the installer's own, so only the share is shown.
    let detail = match now {
        Some(r) => format!("Now: {} ({})", r.title, r.stem),
        None => p.line.clone(),
    };
    running_band(ui, &format!("Converting {what}"), share, &detail);
}

/// A running job's band: the accent rail on the soft accent fill, what
/// runs and its share, a bar across the width (a sweep while the share is
/// unknown) and the latest line under it, cut at its end.
fn running_band(ui: &Ui, title: &str, share: Option<f32>, detail: &str) {
    let pad = 10.0;
    let line_h = ui.text_line_height();
    let w = ui.content_region_avail()[0].max(1.0);
    let h = pad * 2.0 + line_h + 6.0 + 4.0 + if detail.is_empty() { 0.0 } else { 6.0 + line_h };
    let [x, y] = ui.cursor_screen_pos();
    ui.dummy([w, h]);
    let dl = theme::paint();
    dl.add_rect([x, y], [x + w, y + h], theme::ACCENT_SOFT).filled(true).rounding(theme::CARD_R).build();
    dl.add_rect([x, y], [x + 3.0, y + h], theme::ACCENT).filled(true).build();
    let inner = x + 3.0 + pad;
    let room = w - 3.0 - 2.0 * pad;
    let percent = share.map(|s| format!("{}%", (s * 100.0).floor() as u32)).unwrap_or_default();
    let percent_w = ui.calc_text_size(&percent)[0];
    ui.set_cursor_screen_pos([inner, y + pad]);
    {
        let _medium = theme::push_medium(ui);
        let shown = controls::fit_text(ui, title, (room - percent_w - 12.0).max(40.0));
        controls::readout(ui, &shown, Some(theme::TEXT));
    }
    if !percent.is_empty() {
        ui.set_cursor_screen_pos([inner + room - percent_w, y + pad]);
        controls::readout(ui, &percent, Some(theme::TEXT));
    }
    let bar_y = y + pad + line_h + 6.0;
    drawer::bar(ui, [inner, bar_y], [inner + room, bar_y + 4.0], share);
    if !detail.is_empty() {
        ui.set_cursor_screen_pos([inner, bar_y + 4.0 + 6.0]);
        let shown = controls::fit_text(ui, detail, room.max(40.0));
        controls::readout(ui, &shown, Some(theme::DIM));
    }
    ui.set_cursor_screen_pos([x, y + h]);
    theme::section_gap(ui);
}

/// `3 errors · 2 skipped · 2,506 left out`, or `None` for no gaps.
fn gap_text(errors: usize, refused: usize, left_out: usize) -> Option<String> {
    let mut parts = Vec::new();
    if errors > 0 {
        parts.push(format!("{} {}", thousands(errors), if errors == 1 { "error" } else { "errors" }));
    }
    if refused > 0 {
        parts.push(format!("{} skipped", thousands(refused)));
    }
    if left_out > 0 {
        parts.push(format!("{} left out", thousands(left_out)));
    }
    (!parts.is_empty()).then(|| parts.join(" \u{b7} "))
}

/// The sources card: one block per source of the disc folder with how many
/// of its maps the store holds and the command that converts it.
fn sources(ui: &Ui, app: &mut App, game: Game, list: &[SourceRow]) {
    let busy = app.content_progress().filter(|p| p.finished.is_none()).map(|p| (p.source.clone(), (p.total > 0).then(|| p.done as f32 / p.total as f32)));
    let mut ask: Option<(String, bool)> = None;
    let mut reveal: Option<String> = None;
    let nothing_yet = list.iter().all(|s| s.converted == 0);
    let last = app.content_last_install().cloned();
    controls::card(ui, "##imports-sources", controls::CardHead::new("Sources").count(list.len()), || {
        if list.is_empty() {
            controls::note(ui, "Your disc folder holds no source of this game.", Some(theme::FAINT));
            return;
        }
        for (i, s) in list.iter().enumerate() {
            if i > 0 {
                ui.dummy([1.0, 6.0]);
            }
            if source_block(ui, s, busy.as_ref(), nothing_yet) {
                ask = Some((s.id.clone(), source_action(s).force));
            }
            if let Some((source, Err(e))) = &last
                && *source == s.id
            {
                states::failed(ui, "The conversion did not finish", e);
                if controls::action(ui, "Show source", &format!("imports-show-source-{}", s.id)) {
                    reveal = s.id.split_once(':').map(|(_, p)| p.to_owned());
                }
            }
        }
    });
    if let Some(path) = reveal {
        app.reveal_path(&path);
    }
    if let Some((id, force)) = ask {
        app.imports.note = app.imports_convert(game, Some(&id), None, force).err();
    }
}

/// One source: its name and how much of it is converted, a bar of that
/// share and, at the right, **Convert** (**Update**, **Convert again**).
/// Whether the command was pressed.
fn source_block(ui: &Ui, s: &SourceRow, busy: Option<&(String, Option<f32>)>, primary: bool) -> bool {
    let line_h = ui.text_line_height();
    let action = source_action(s);
    let label = action.label.as_str();
    let kind = if primary && !action.force { ButtonKind::Primary } else { ButtonKind::Secondary };
    let id = format!("imports-convert-{}", s.id);
    let button = format!("{label}###{id}");
    let button_w = theme::action_width(ui, &button, kind);
    let w = ui.content_region_avail()[0].max(1.0);
    let left = (w - button_w - 12.0).max(60.0);
    let running = busy.filter(|(source, _)| *source == s.id);
    let off = busy.map(|(source, _)| if *source == s.id { "Converting".to_owned() } else { format!("{source} is converting") });
    let [x, y] = ui.cursor_screen_pos();
    let block_h = line_h * 2.0 + 10.0;
    ui.dummy([w, block_h]);
    let (state, ink) = source_state(s);
    let share = if s.maps > 0 { Some(s.converted as f32 / s.maps as f32) } else { Some(0.0) };
    let path = s.id.split_once(':').map_or(s.id.as_str(), |(_, path)| path);
    ui.set_cursor_screen_pos([x, y]);
    {
        let _medium = theme::push_medium(ui);
        let shown = controls::fit_text(ui, s.kind.label(), left);
        controls::readout(ui, &shown, Some(theme::TEXT));
        ui.set_item_tooltip(format!("{} \u{b7} {path}", s.kind.label()));
    }
    ui.set_cursor_screen_pos([x, y + line_h + 2.0]);
    let summary = if running.is_some() { "Converting now".to_owned() } else { state };
    let shown = controls::fit_text(ui, &summary, left);
    controls::readout(ui, &shown, Some(ink));
    let bar_y = y + line_h * 2.0 + 6.0;
    let tone = if running.is_some() { theme::ACCENT } else if s.state == "stale" { theme::WARN } else { theme::OK };
    if running.is_none() {
        let track = [x, bar_y];
        let end = [x + left, bar_y + 4.0];
        theme::paint().add_rect(track, end, theme::RULE).filled(true).rounding(2.0).build();
        match share {
            Some(f) if f > 0.0 => {
                theme::paint().add_rect(track, [x + left * f.clamp(0.0, 1.0), bar_y + 4.0], tone).filled(true).rounding(2.0).build();
            }
            _ => {}
        }
    }
    let mut pressed = false;
    ui.set_cursor_screen_pos([x + w - button_w, y + (block_h - theme::control_h()) * 0.5]);
    controls::action_group(ui, |g| {
        pressed = if kind == ButtonKind::Primary {
            g.primary_action_off(label, &id, off.as_deref())
        } else {
            g.action_off(label, &id, off.as_deref())
        };
        if off.is_none() {
            g.ui().set_item_tooltip(&action.explain);
        }
    });
    ui.set_cursor_screen_pos([x, y + block_h]);
    ui.dummy([1.0, 1.0]);
    pressed
}

/// A source's state in words: quiet when it is all converted, a tone when it
/// needs a look.
fn source_state(s: &SourceRow) -> (String, [f32; 4]) {
    match s.state {
        "converted" => (format!("All {} converted", crate::app::frame::plural(s.maps, "map", "maps")), theme::OK),
        "partial" => (format!("{} of {} maps converted", s.converted, s.maps), theme::TEXT),
        "converting" => ("Converting".into(), theme::ACCENT),
        "stale" => (format!("{} of {} maps converted \u{b7} out of date", s.converted, s.maps), theme::WARN),
        _ => (format!("Not converted \u{b7} {}", crate::app::frame::plural(s.maps, "map", "maps")), theme::DIM),
    }
}

/// What converting a source does, from the installer's own state, so the
/// button's eligibility, its `force`, its label and its explanation never
/// disagree: a source the installer calls up to date refuses a plain
/// convert, so it converts again with `force`.
struct SourceAction {
    /// The button's words.
    label: String,
    /// Whether it converts every map again (`imports.convert`'s `force`).
    force: bool,
    /// One line under the button: what happens and to how many maps.
    explain: String,
}

fn source_action(s: &SourceRow) -> SourceAction {
    let noun = source_noun(s);
    let left = s.maps.saturating_sub(s.converted);
    let maps = |n: usize| crate::app::frame::plural(n, "map", "maps");
    match s.install {
        "probe_failed" => SourceAction {
            label: "Retry".to_owned(),
            force: false,
            explain: format!("Studio could not check this {noun} against the converter, so it cannot say how many maps are left. Retry checks it again and converts what needs it."),
        },
        "installed" => SourceAction {
            label: format!("Convert {noun} again ({})", maps(s.maps)),
            force: true,
            explain: format!("A map cannot convert alone: this converts all {} of this {noun} again, including those already converted.", maps(s.maps)),
        },
        "stale" => SourceAction {
            label: format!("Update {noun}"),
            force: false,
            explain: format!("A map cannot convert alone: this converts the {noun}'s maps that are out of date or not converted yet."),
        },
        _ => SourceAction {
            label: if s.converted == 0 { format!("Convert {noun} ({})", maps(s.maps)) } else { format!("Convert {noun} ({} left)", maps(left)) },
            force: false,
            explain: if s.converted == 0 {
                format!("A map cannot convert alone: this converts all {} of this {noun}.", maps(s.maps))
            } else {
                format!("A map cannot convert alone: this converts the {} of this {noun} not converted yet.", maps(left))
            },
        },
    }
}

/// The last conversion and what it left out: the converter, when it ran,
/// and the gaps across the maps by severity.
fn last_conversion(ui: &Ui, app: &App, game: Game, rows: &[MapRow]) {
    let (converter, last) = app.imports_header(game);
    let s = Summary::of(rows);
    controls::card(ui, "##imports-last", controls::CardHead::new("Last conversion"), || {
        let facts = [("Converter", ""), ("Last import", ""), ("Gaps", "")];
        let column = controls::section_column(ui, &facts);
        let converter = converter.unwrap_or_else(|| "Not run yet".to_owned());
        let when = last.map_or_else(|| "Never".to_owned(), imports::stamp);
        controls::fact_row(ui, "Converter", "", &converter, column, None);
        controls::fact_row(ui, "Last import", "", &when, column, None);
        match gap_text(s.errors, s.refused, s.left_out) {
            Some(text) => {
                let tone = if s.errors + s.refused > 0 { theme::WARN } else { theme::DIM };
                controls::fact_row(ui, "Gaps", "", &format!("{text} across {}", crate::app::frame::plural(s.with_gaps, "map", "maps")), column, Some(tone));
            }
            None if s.converted > 0 => controls::fact_row(ui, "Gaps", "", "None: nothing was left out", column, Some(theme::OK)),
            None => {}
        }
    });
}

/// The maps by group, filtered by the search and the problems switch. A
/// group folds; it opens when the filter changes, so a match is never
/// behind a closed group. The status and the code each have a column of
/// their own, as wide as the longest in the list, so they stay put as the
/// words change from row to row.
fn maps(ui: &Ui, view: &mut imports::Imports, game: Game, rows: &[MapRow]) {
    let query = view.query.trim().to_lowercase();
    let shown: Vec<&MapRow> = rows
        .iter()
        .filter(|r| query.is_empty() || r.stem.contains(&query) || r.title.to_lowercase().contains(&query))
        .filter(|r| !view.only_problems || r.is_problem())
        .collect();
    let filtering = !query.is_empty() || view.only_problems;
    let key = format!("{query}|{}", view.only_problems);
    let changed = view.filter_seen != key;
    view.filter_seen = key;
    if shown.is_empty() {
        if rows.is_empty() {
            controls::note(ui, "No maps in this game's sources.", Some(theme::FAINT));
        } else if controls::view_state(ui, controls::ViewState::NoMatches, "No map matches", match (query.is_empty(), view.only_problems) { (false, true) => "Clear the search or turn off Problems only.", (false, false) => "Clear the search.", _ => "Turn off Problems only." }, Some(("Clear filters", "imports-clear"))) {
            view.query.clear();
            view.only_problems = false;
        }
        return;
    }
    let room = ui.content_region_avail()[0];
    let active = view.running_map.clone();
    let wide = |text: &str| ui.calc_text_size(text)[0];
    let stem_col = shown.iter().map(|r| wide(&r.stem)).fold(0.0, f32::max).min(room * 0.3).ceil();
    let status_col = shown.iter().map(|r| wide(&row_status(r, active.as_deref()).0)).fold(0.0, f32::max).min(room * 0.45).ceil();
    for group in Group::ALL {
        let of: Vec<_> = shown.iter().copied().filter(|r| r.group == group).collect();
        if of.is_empty() {
            continue;
        }
        let label = format!("{}##imp-group-{}-{}", group.label(), game.dir(), group.id());
        if filtering && changed {
            ui.set_next_item_open(true);
        }
        if theme::fold_count(ui, &label, of.len(), group != Group::Other) {
            for r in of {
                let picked = view.picked.as_deref() == Some(r.stem.as_str());
                if map_row(ui, r, picked, active.as_deref(), [status_col, stem_col]) && !picked {
                    view.log = None;
                    view.picked = Some(r.stem.clone());
                }
            }
        }
    }
}

/// A map's conversion state as the list's dot: its tone and whether it is
/// solid (converted, in progress) or a ring (waiting).
fn state_dot(r: &MapRow, active: Option<&str>) -> ([f32; 4], bool) {
    match r.state {
        "converting" if active == Some(r.stem.as_str()) => (theme::ACCENT, true),
        "converting" => (theme::FAINT, false),
        "failed" => (theme::ERROR, true),
        "stale" => (theme::WARN, true),
        "converted" if r.is_problem() => (theme::WARN, true),
        "converted" => (theme::OK, true),
        _ => (theme::FAINT, false),
    }
}

/// The list's status for a map: what needs a look, short enough for a
/// narrow row. A converted map says its errors and skipped tags (what a
/// conversion left out is in the map's own view); a map waiting says so.
fn map_status(r: &MapRow) -> (String, [f32; 4]) {
    status(r, false)
}

/// [`map_status`] for the picked map's head, with what was left out and the
/// state in words.
fn map_status_full(r: &MapRow) -> (String, [f32; 4]) {
    status(r, true)
}

fn status(r: &MapRow, full: bool) -> (String, [f32; 4]) {
    let gaps = gap_text(r.errors.len(), r.refused, if full { r.losses.len() } else { 0 });
    let (state, tone) = match r.state {
        "converting" if !full => return ("In this run".to_owned(), theme::FAINT),
        "converting" => ("Converting", LinkTone::Live),
        "failed" => ("Failed", LinkTone::Error),
        // What differs, in amber; else quietly that it is out of date.
        "stale" if !full => return gaps.map_or(("Out of date".to_owned(), theme::FAINT), |g| (format!("Out of date \u{b7} {g}"), theme::WARN)),
        "stale" => ("Out of date", LinkTone::Warn),
        "converted" => {
            let colour = if r.is_problem() { theme::WARN } else { theme::FAINT };
            return (gaps.unwrap_or_default(), colour);
        }
        _ => ("Not converted", LinkTone::Notice),
    };
    let tone = if state == "Not converted" { theme::FAINT } else { theme::link_colour(tone) };
    let text = gaps.map_or_else(|| state.to_owned(), |g| format!("{state} \u{b7} {g}"));
    (text, tone)
}

/// A list row's status: [`map_status`], and **Converting** on the map the
/// running conversion is on.
fn row_status(r: &MapRow, active: Option<&str>) -> (String, [f32; 4]) {
    if r.state == "converting" && active == Some(r.stem.as_str()) {
        return ("Converting".to_owned(), theme::ACCENT);
    }
    map_status(r)
}

/// One selectable owns the entire row, including an empty status column.
/// Painting inside its bounds leaves the cursor at the next row's start.
/// The state is a dot at the left, the title after it, then the status and
/// the map's code in columns `cols` (status, code) wide.
fn map_row(ui: &Ui, r: &MapRow, picked: bool, active: Option<&str>, cols: [f32; 2]) -> bool {
    let width = ui.content_region_avail()[0].max(1.0);
    let line = ui.text_line_height();
    let stacked = width < 22.0 * line;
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
    let (status, colour) = row_status(r, active);
    let gap = theme::space().item_spacing[0];
    let inset = controls::row_inset();
    let lead = inset + DOT_COLUMN;
    let mut cut = false;
    {
        let draw = ui.get_window_draw_list();
        let (tone, solid) = state_dot(r, active);
        let centre = [(x + inset + DOT_COLUMN * 0.5 - 2.0).round(), (top + line * 0.5).round()];
        if solid {
            theme::paint().add_circle(centre, 3.5, tone).build();
        } else {
            theme::paint().add_circle(centre, 3.0, tone).filled(false).build();
        }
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
            put(r.title.as_str(), theme::TEXT, lead, top, width - lead - inset);
            let status_x = lead + ((width - lead) * 0.38).floor();
            let stem_end = if status.is_empty() { width - inset } else { status_x - gap };
            put(r.stem.as_str(), theme::FAINT, lead, meta_y, stem_end - lead);
            put(status.as_str(), colour, status_x, meta_y, width - status_x - inset);
        } else {
            // The list row's shape: the title at the left, then the status
            // and the code at the columns the whole list shares.
            let right = width - inset;
            let stem_x = right - cols[1];
            put(r.stem.as_str(), theme::FAINT, stem_x, top, cols[1] + 1.0);
            let status_x = stem_x - 2.0 * gap - cols[0];
            put(status.as_str(), colour, status_x, top, cols[0] + 1.0);
            let end = if cols[0] > 0.0 { status_x } else { stem_x } - 2.0 * gap;
            put(r.title.as_str(), theme::TEXT, lead, top, end - lead);
        }
    }
    if (cut || r.state != "converted") && ui.is_item_hovered() {
        let mut tip = format!("{}\n{}", r.title, r.stem);
        let (full, _) = map_status_full(r);
        if !full.is_empty() {
            tip.push('\n');
            tip.push_str(&full);
        }
        ui.set_item_tooltip(tip);
    }
    clicked
}

/// The room a map row's state dot takes before its title.
const DOT_COLUMN: f32 = 16.0;

/// The width of the picked map's picture.
const PREVIEW_W: f32 = 176.0;

/// The picked map beside the list: its picture and name, a verdict that
/// answers whether the map can be used, its commands, then what the
/// conversion made of it (what is missing, what looks different), or its
/// log.
fn detail(ui: &Ui, app: &mut App, game: Game, row: &MapRow, rows: &[MapRow], preview: Option<&mut Preview<'_, '_>>, dialogs: bool) {
    let evolved = is_evolved(game);
    let source = row.source.as_ref().and_then(|id| app.imports_source_rows(game, rows).into_iter().find(|s| s.id == *id));
    header(ui, app, game, row, source.as_ref(), preview);
    let ok = matches!(row.state, "converted" | "stale");
    let busy = app
        .content_progress()
        .filter(|p| p.finished.is_none())
        .map(|p| format!("{} is converting", p.source))
        .or_else(|| app.campaign_evolved_import_latest().filter(|p| p["status"] == "running").map(|_| "Campaign Evolved is importing".to_owned()));
    let off = busy.or_else(|| (!evolved && row.source.is_none()).then(|| "No source found for this map".to_owned()));
    // One map cannot convert alone (docs/apps/studio/imports.md, "Not
    // built"): the command is the source's, named as its state says.
    let action = source.as_ref().map(source_action);
    let force = action.as_ref().is_some_and(|a| a.force);
    let convert = match (&action, evolved) {
        (_, true) => (if ok { "Import again" } else { "Import" }).to_owned(),
        (Some(a), false) => a.label.clone(),
        (None, false) => "Convert".to_owned(),
    };
    let tip = match &action {
        Some(a) if !evolved => a.explain.as_str(),
        _ => "Import this level from its source container",
    };
    let (mut open, mut run, mut log, mut show) = (false, false, false, false);
    controls::action_group(ui, |g| {
        let open_off = (!ok).then_some("Convert the map first");
        let primary_open = ok;
        let mut put = |g: &mut controls::ActionGroup<'_>, text: &str, id: &str, off: Option<&str>, primary: bool, tip: &str| {
            let hit = if primary { g.primary_action_off(text, id, off) } else { g.action_off(text, id, off) };
            if off.is_none() {
                g.ui().set_item_tooltip(tip);
            }
            hit
        };
        // Open then Convert, always: only the emphasis follows the map.
        open = put(g, "Open", "imports-open", open_off, primary_open, "Open this map from the tag store");
        run = put(g, &convert, "imports-convert-map", off.as_deref(), !primary_open, tip);
        if row.state == "failed" && source.is_some() {
            show = g.ghost("Show source", "imports-show-source");
            g.ui().set_item_tooltip("Show the source file in the Finder");
        }
        if !evolved {
            log = g.ghost("Open log", "imports-log");
            g.ui().set_item_tooltip("Read this map\u{2019}s section of the last conversion log");
        }
    });
    if let Some(a) = action.as_ref().filter(|_| !evolved) {
        controls::note(ui, &a.explain, Some(theme::FAINT));
    }
    theme::section_gap(ui);
    if open {
        app.imports.note = app.imports_open(game, &row.stem).err();
    }
    if run {
        app.imports.note = if evolved { start_evolved(app, &row.stem, dialogs) } else { match &source { Some(s) => app.imports_convert(game, Some(&s.id), None, force).err(), None => app.imports_convert(game, None, Some(&row.stem), force).err() } };
    }
    if show
        && let Some(path) = source.as_ref().and_then(|s| s.id.split_once(':').map(|(_, p)| p.to_owned()))
    {
        app.reveal_path(&path);
    }
    if log {
        app.show_import_log(game);
    }
    detail_body(ui, app, row, source.as_ref());
}

/// "disc", "folder" or "source": what a source is called in a command.
fn source_noun(s: &SourceRow) -> &'static str {
    let label = s.kind.label().to_lowercase();
    if label.contains("disc") {
        "disc"
    } else if label.contains("folder") {
        "folder"
    } else {
        "source"
    }
}

/// Whether the map can be used, in a sentence, and its tone.
fn verdict(row: &MapRow, active: bool) -> (String, [f32; 4]) {
    let missing = row.errors.len() + row.refused;
    match row.state {
        "failed" => ("Won\u{2019}t open: the conversion failed.".to_owned(), theme::ERROR),
        "converting" if active => ("Converting now.".to_owned(), theme::ACCENT),
        "converting" => ("In the running conversion. It opens when the run ends.".to_owned(), theme::DIM),
        "not_converted" => ("Not converted yet. Convert it to open this map.".to_owned(), theme::DIM),
        "stale" => ("Opens from an older conversion. Update to match the current converter.".to_owned(), theme::WARN),
        _ if missing > 0 => (format!("Opens, but {} could not be converted, so parts may be missing or broken.", crate::app::frame::plural(missing, "tag", "tags")), theme::WARN),
        _ if !row.losses.is_empty() => (format!("Ready to open. {} look different from the original.", crate::app::frame::plural(row.losses.len(), "thing", "things")), theme::OK),
        _ => ("Ready to open. Nothing is missing.".to_owned(), theme::OK),
    }
}

/// The map's picture (its loading screen when the game's files give one,
/// else the game's poster), its name large, its code, group and source,
/// and its verdict.
fn header(ui: &Ui, app: &mut App, game: Game, row: &MapRow, source: Option<&SourceRow>, preview: Option<&mut Preview<'_, '_>>) {
    let room = ui.content_region_avail()[0];
    let with_picture = room >= 460.0;
    let ph = (PREVIEW_W * 9.0 / 16.0).round();
    let [x, y] = ui.cursor_screen_pos();
    let text_x = if with_picture { x + PREVIEW_W + 16.0 } else { x };
    if with_picture {
        ui.dummy([PREVIEW_W, ph]);
        let (a, b) = (ui.item_rect_min(), ui.item_rect_max());
        let path = row.source.as_deref().and_then(|id| id.split_once(':')).map(|(_, p)| p.to_owned());
        let picture = path.as_deref().and_then(|p| app.level_picture(std::path::Path::new(p), &row.stem).cloned());
        let drawn = match (picture, preview) {
            (Some(pic), Some(preview)) => preview.pictures.picture(preview.gpu, &format!("imports-map-{}-{}", game.dir(), row.stem), &pic).map(|texture| {
                let (uv0, uv1) = theme::welcome::cover([pic.width, pic.height], [PREVIEW_W, ph]);
                ui.get_window_draw_list().add_image(texture, a, b, uv0, uv1, theme::IMAGE);
            }),
            _ => None,
        };
        if drawn.is_none() {
            let mode = match row.group {
                Group::Campaign => level_sources::Mode::Campaign,
                Group::Multiplayer => level_sources::Mode::Multiplayer,
                Group::Other => level_sources::Mode::Shared,
            };
            theme::welcome::poster(ui, &theme::paint(), a, b, theme::welcome::poster_of(game.dir(), mode), "", 6.0);
        }
        theme::paint().add_rect(a, b, theme::RULE).rounding(6.0).build();
        ui.set_cursor_screen_pos([text_x, y]);
    }
    let right = ui.content_region_avail()[0].max(60.0);
    {
        let _title = theme::push_title_at(ui, 22.0);
        let shown = controls::fit_text(ui, &row.title, right);
        controls::readout(ui, &shown, Some(theme::TEXT));
    }
    ui.set_cursor_screen_pos([text_x, ui.cursor_screen_pos()[1]]);
    let from = source.map(|s| s.kind.label().to_owned()).or_else(|| row.from.map(|f| f.replace('_', " "))).unwrap_or_else(|| "no source found".to_owned());
    let verb = if row.from.is_some() { "converted from" } else { "from" };
    let sub = format!("{} \u{b7} {} \u{b7} {verb} {from}", row.stem, row.group.label());
    let shown = controls::fit_text(ui, &sub, right);
    controls::readout(ui, &shown, Some(theme::FAINT));
    ui.set_cursor_screen_pos([text_x, ui.cursor_screen_pos()[1] + 4.0]);
    let (text, tone) = verdict(row, app.imports.running_map.as_deref() == Some(row.stem.as_str()));
    {
        let _wrap = ui.push_text_wrap_pos(0.0);
        let _c = ui.push_style_color(StyleColor::Text, tone);
        ui.text_wrapped(&text);
    }
    let foot = ui.cursor_screen_pos()[1];
    let bottom = if with_picture { foot.max(y + ph) } else { foot };
    ui.set_cursor_screen_pos([x, bottom]);
    ui.dummy([1.0, 6.0]);
}

/// Select the source for this map and ask for definitions only on first use.
fn start_evolved_content(app: &mut App, dialogs: bool) -> Option<String> {
    let container = app.campaign_evolved_content_source().or_else(|| {
        dialogs.then(|| rfd::FileDialog::new().set_title("Choose shared pakchunk0-Windows.utoc")
            .add_filter("IoStore container", &["utoc"]).pick_file()).flatten()
    })?;
    let definitions = app.campaign_evolved_definitions().or_else(|| {
        dialogs.then(|| rfd::FileDialog::new().set_title("Choose schema JSON folder (haloce_evolved)").pick_folder()).flatten()
    })?;
    app.campaign_evolved_content_start(&container.to_string_lossy(), None, Some(&definitions.to_string_lossy())).err()
}

fn start_evolved(app: &mut App, stem: &str, dialogs: bool) -> Option<String> {
    let pick = |title: &str| dialogs.then(|| rfd::FileDialog::new().set_title(title));
    let container = app
        .campaign_evolved_import_source(stem)
        .or_else(|| pick("Choose the Campaign Evolved container")?.add_filter("IoStore container", &["utoc"]).pick_file())?;
    let path = container.to_string_lossy();
    match app.campaign_evolved_import_start(&path, stem, None, None) {
        Ok(_) => None,
        Err(e) if e == "definitions folder is not set" || e.starts_with("definitions folder does not exist:") || e.starts_with("invalid tag definitions:") => {
            let definitions = pick("Choose schema JSON folder (haloce_evolved)")?.pick_folder()?;
            app.campaign_evolved_import_start(&path, stem, None, Some(&definitions.to_string_lossy())).err()
        }
        Err(e) => Some(e),
    }
}

/// The picked map under its commands: the import log when it is open, else
/// the failure in plain words, the source it came from and its gaps, split
/// into what is missing and what looks different.
fn detail_body(ui: &Ui, app: &mut App, row: &MapRow, source: Option<&SourceRow>) {
    let game = current_game(app);
    if is_evolved(game) {
        drawer::section(ui, "Import destination", None);
        ui.text_wrapped(app.data_root().join("tags/campaign-evolved/levels/e10.toml").display().to_string());
        if let Some(source) = app.campaign_evolved_import_source(&row.stem) {
            ui.text_wrapped(format!("Source \u{b7} {}", source.display()));
        }
        ui.text_wrapped("E10 imports as an untextured grey box from collision geometry. Objects use Halo 1 counterparts and named stand-ins. Campaign scripting, authored lighting and Unreal visuals are not converted.");
        ui.text_wrapped("The imported level currently stalls during game startup. Import makes it available for inspection in Studio.");
    }
    if let Some(log) = &app.imports.log
        && log.game == game
        && log.map == app.imports.picked
    {
        drawer::section(ui, &format!("Import log \u{b7} {}", log.map.as_deref().unwrap_or(game.dir())), Some(log.lines.len()));
        let mut back = false;
        let mut refresh = false;
        let mut reveal = None;
        controls::action_group(ui, |actions| {
            back = actions.ghost("Back to gaps", "imports-log-back");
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
    let _ = source;
    if row.state == "failed" {
        let (what, fix) = failure_words(row);
        states::failed(ui, &what, fix);
    }
    if row.gaps() == 0 {
        return;
    }
    gaps(ui, row);
}

/// What went wrong with a failed map, in a sentence, and what to do.
fn failure_words(row: &MapRow) -> (String, &'static str) {
    let Some(first) = row.errors.first() else {
        return ("Its tags depend on a tag that failed to convert.".to_owned(), "Fix the failed tag, then convert again.");
    };
    let lower = first.to_lowercase();
    if lower.contains("no bsp") {
        ("The source holds no level geometry (BSP) for this map.".to_owned(), "Check the source file is the complete map, then convert again.")
    } else if lower.contains("disc lacks") || lower.contains("not found") {
        ("The source does not hold this map.".to_owned(), "Use the full disc image or map folder, then convert again.")
    } else {
        let (kind, rest) = first.split_once(' ').unwrap_or(("", first));
        let leaf = rest.split(':').next().unwrap_or(rest).rsplit(['\\', '/']).next().unwrap_or(rest);
        (format!("The converter could not write the {} {leaf}.", kind_name(kind).to_lowercase()), "Open the log for the reason, fix or replace the source, then convert again.")
    }
}

/// A gaps heading: its name in the severity's tone, its count and, next to
/// them, what it means.
fn gap_heading(ui: &Ui, title: &str, count: usize, why: &str, tone: [f32; 4]) {
    let h = theme::row_h();
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(1.0);
    let _tight = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([theme::space().item_spacing[0], 0.0]));
    ui.dummy([w, h]);
    let dl = theme::paint();
    let ty = y + ((h - ui.text_line_height()) * 0.5).round();
    let mut at = x;
    {
        let _medium = theme::push_medium(ui);
        let shown = controls::fit_text(ui, title, (w * 0.6).max(40.0));
        dl.add_text([at, ty], tone, &shown);
        at += ui.calc_text_size(&shown)[0] + 8.0;
    }
    let n = thousands(count);
    dl.add_text([at, ty], theme::FAINT, &n);
    at += ui.calc_text_size(&n)[0] + 12.0;
    let shown = controls::fit_text(ui, why, (x + w - at).max(0.0));
    if !shown.is_empty() {
        dl.add_text([at, ty], theme::DIM, &shown);
    }
}

/// The gaps grouped by tag kind and split by what they mean: the tags the
/// conversion could not write (**Won't load** on a failed map, else
/// **Missing**), open, then what it dropped or changed on purpose (**Looks
/// different**), folded. A failed map keeps its raw lines under **Technical
/// details**.
fn gaps(ui: &Ui, row: &MapRow) {
    if row.refused > 0 {
        theme::section_gap(ui);
        controls::note(ui, &format!("{} skipped: they need a tag that failed to convert.", thousands(row.refused)), Some(theme::WARN));
    }
    let failed = row.state == "failed";
    let groups = row.gap_groups();
    for (severity, heading, why, colour) in [
        (
            "error",
            if failed { "Won\u{2019}t load" } else { "Missing" },
            if failed { "Tags the conversion could not write" } else { "Tags not converted: parts of the map may be missing or broken" },
            theme::ERROR,
        ),
        ("left_out", "Looks different", "Dropped or changed on purpose; the map still plays", theme::DIM),
    ] {
        let of: Vec<_> = groups.iter().filter(|g| g.severity == severity).collect();
        if of.is_empty() {
            continue;
        }
        let total: usize = of.iter().map(|g| g.items.len()).sum();
        theme::section_gap(ui);
        gap_heading(ui, heading, total, why, if severity == "error" { theme::ERROR } else { theme::DIM });
        let raw = failed && severity == "error";
        if raw && !theme::fold(ui, format!("Technical details##imports-raw-{}", row.stem), false) {
            continue;
        }
        for g in of {
            let label = format!("{}##gap-{}-{}-{}", kind_name(&g.kind), row.stem, severity, g.kind);
            if theme::fold_count(ui, &label, g.items.len(), severity == "error" && !raw) {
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

    fn source(install: &'static str, maps: usize, converted: usize) -> SourceRow {
        SourceRow { id: "halo1xbox:/d".to_owned(), kind: cmd_import::Kind::Halo1Xbox, install, state: "converted", maps, converted }
    }

    #[test]
    fn one_installer_state_decides_the_convert_button_its_force_and_its_words() {
        let up = source_action(&source("installed", 14, 14));
        assert!(up.force && up.label.contains("again (14 maps)") && up.explain.contains("all 14 maps"));
        let old = source_action(&source("stale", 14, 12));
        assert!(!old.force && old.label.starts_with("Update") && old.explain.contains("out of date"));
        let fresh = source_action(&source("new", 14, 0));
        assert!(!fresh.force && fresh.label.contains("(14 maps)"));
        let lost = source_action(&source("probe_failed", 14, 10));
        assert!(!lost.force && lost.label == "Retry" && !lost.label.contains("left") && !lost.explain.contains("(4"), "{}", lost.label);
        let part = source_action(&source("new", 14, 10));
        assert!(!part.force && part.label.contains("(4 maps left)"), "{}", part.label);
    }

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
        assert_eq!(map_status(&row).0, "Failed \u{b7} 1 error \u{b7} 2 skipped");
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

    /// The whole page at a wide and a narrow window: the maps in the list
    /// column on rows of their own, and the picked map's commands beside
    /// the list, never over it.
    #[test]
    fn the_page_lists_maps_on_the_left_and_the_picked_map_beside_them() {
        use crate::play::testing::Temp;
        use crate::probe;
        use crate::ui::frame::{Rect, pinned};
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let temp = Temp::new("imports-page");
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
        for width in [1400.0, 600.0] {
            let ui = ctx.frame();
            probe::begin();
            let r = Rect { pos: [0.0, 40.0], size: [width, 2100.0] };
            pinned(ui.window("Imports###page-body-imports"), r, WindowFlags::empty()).build(|| draw(ui, &mut app, None, false));
            let all = probe::items();
            let items: Vec<_> = all.iter().filter(|item| item.label.contains("##imp-")).collect();
            // Ten campaign maps, twenty multiplayer maps, three headers. Other starts folded.
            assert_eq!(items.len(), 33, "{items:?}");
            for pair in items.windows(2) {
                assert!(pair[0].rect[3] <= pair[1].rect[1], "overlap at {width}: {pair:?}");
            }
            let column = list_width(width - 2.0 * theme::space().window_padding[0]);
            let rows: Vec<_> = items.iter().filter(|item| item.label.contains("###imp-")).collect();
            let right = rows.iter().map(|item| item.rect[2]).fold(0.0, f32::max);
            for item in &rows {
                let [left, _, end, _] = item.rect;
                assert!(left >= 0.0 && end <= column + 2.0 * theme::space().window_padding[0], "{item:?} past the list column {column}");
                assert!(end - left > 0.7 * column, "{item:?}");
            }
            let open = all.iter().find(|item| item.label.contains("imports-open")).expect("the picked map's Open");
            assert!(open.rect[0] > right, "Open {open:?} sits beside the list, right of {right}");
            assert!(all.iter().any(|item| item.label.contains("imports-overview")), "the overview row");
            let _ = ctx.render_legacy();
        }
    }


    #[test]
    fn a_failure_reads_as_a_sentence_and_the_verdict_answers_can_i_use_it() {
        let mut row = map("040_voi", "failed");
        row.errors.push("scnr halo3\\levels\\040_voi: the map has no BSP".into());
        let (what, fix) = failure_words(&row);
        assert!(what.contains("no level geometry") && fix.contains("convert again"), "{what} {fix}");
        assert!(verdict(&row, false).0.starts_with("Won"));
        row.state = "converted";
        assert!(verdict(&row, false).0.starts_with("Opens, but 1 tag could not"));
        assert!(verdict(&map("b30", "converted"), false).0.starts_with("Ready to open"));
        assert!(verdict(&map("b40", "not_converted"), false).0.starts_with("Not converted yet"));
    }

    #[test]
    fn problems_sort_worst_first_and_a_waiting_map_is_not_one() {
        let mut failed = map("a", "failed");
        failed.errors.push("bitm x: y".into());
        let mut errors = map("b", "converted");
        errors.errors.push("bitm x: y".into());
        let mut skipped = map("c", "converted");
        skipped.refused = 1;
        let stale = map("d", "stale");
        let order: Vec<_> = [&stale, &skipped, &errors, &failed].iter().map(|r| trouble(r)).collect();
        assert_eq!(order, [Some(3), Some(2), Some(1), Some(0)]);
        assert_eq!(trouble(&map("e", "not_converted")), Some(4));
        assert_eq!(trouble(&map("f", "converting")), None);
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
