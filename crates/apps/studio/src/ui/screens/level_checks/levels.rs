use dear_imgui_rs::{Key, TableColumnWidth, Ui};
use play_check::{ChangeStatus, CheckResult, Game, Group, Kind, LevelReport, Status, tally};

use crate::app::play_check::{Entry, Spec, View};
use crate::ui::kit::{bar, field, feedback, icon::Icon, report, row, tabs, words};
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::shell::Cx;
use crate::App;

use super::{Ask, LevelChecks, first_fault, game_name};

fn show_button(id: &str) -> Button<'_> {
    Button::new(id, "Show me", "Shows the saved checks for this level")
}

const DIFFICULTIES: [(&str, &str, &str); 4] = [
    ("Easy", "easy", "Runs the selected campaign levels on Easy"),
    ("Normal", "normal", "Runs the selected campaign levels on Normal"),
    ("Heroic", "heroic", "Runs the selected campaign levels on Heroic"),
    ("Legendary", "legendary", "Runs the selected campaign levels on Legendary"),
];
const MULTIPLAYER: [&str; 6] = ["Opens", "Spawns", "Walking", "Weapons", "Vehicles", "Game types"];
const CAMPAIGN: [&str; 5] = ["Starts", "Encounters", "Doors", "Saves", "To the end"];
/// What the last column is called, the longest that its room shows whole.
const WRONG: [&str; 2] = ["What is wrong, and what changed", "What is wrong"];
const MP_GROUPS: [Group; 6] = [Group::Opens, Group::Spawns, Group::Walk, Group::Weapons, Group::Vehicles, Group::Matches];
pub(super) const CAMPAIGN_CHECKS: [&str; 5] = [
    "campaign.control", "campaign.encounters", "campaign.script_devices", "campaign.checkpoint", "campaign.end",
];

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    All,
    Failed,
    Changed,
}

struct Row<'a> {
    entry: &'a Entry,
    result: Option<&'a LevelReport>,
    verdict: Status,
    checking: bool,
}

impl Row<'_> {
    fn changed(&self) -> bool { self.result.is_some_and(|result| !result.changes.is_empty()) }
    fn failed(&self) -> bool { self.result.and_then(first_fault).is_some() }
    fn detail(&self) -> Option<Ask> {
        let result = self.result?;
        let view = if self.entry.level.kind == Some(Kind::Campaign) { View::Campaign } else { View::Fault };
        Some(Ask::Show(view, result.level.game, Some(result.level.name.clone()), None))
    }
}

/// How many of `all` levels can be played, of those that were checked.
fn heading(kind: Kind, passed: usize, assessed: usize, all: usize) -> String {
    let levels = crate::app::frame::plural(all, "level", "levels");
    match (kind, all) {
        // None of them failed either: nobody has looked.
        _ if assessed == 0 => levels,
        (Kind::Campaign, _) => format!("{passed} of {levels} can be played to the end"),
        (Kind::Multiplayer, 1) => format!("{passed} of {levels} is playable"),
        (Kind::Multiplayer, _) => format!("{passed} of {levels} are playable"),
    }
}

impl LevelChecks {
    pub(super) fn levels(&mut self, cx: &mut Cx<'_, '_>, nav: Area, body: Area) -> Option<Ask> {
        let ui = cx.ui;
        let mut game = cx.app.play_check.page.game.unwrap_or(Game::Halo1);
        let mut kind = cx.app.play_check.page.kind.unwrap_or(Kind::Multiplayer);
        let mut ask = None;
        let scope = side(ui, cx.app, nav, game, kind);
        if let Some((new_game, Some(new_kind))) = scope {
            if (game, kind) != (new_game, new_kind) {
                self.picked.clear();
                self.filter = Filter::All;
                self.search.clear();
            }
            game = new_game;
            kind = new_kind;
            cx.app.play_check.page.game = Some(game);
            cx.app.play_check.page.kind = Some(kind);
        } else if let Some((game, None)) = scope {
            return Some(Ask::Show(View::Physics, game, None, None));
        }

        let app = &*cx.app;
        let view = &app.play_check;
        let active = view.report().filter(|_| view.running() && !view.starting());
        let rows: Vec<_> = view.entries().iter().filter(|r| r.level.game == game && r.level.kind == Some(kind))
            .map(|entry| Row {
                entry,
                result: view.last_for(entry),
                verdict: playable(view.last_for(entry)),
                checking: active.and_then(|r| r.current_level.as_ref()).is_some_and(|level| level.load_name == entry.level.load_name),
            }).collect();

        let mut dock = Dock::new(ui, body);
        let head = dock.cut(Edge::Top, Len::Is(report::HEAD));
        let tools = dock.cut(Edge::Top, Len::Is(report::FILTER));
        let foot = dock.cut(Edge::Bottom, Len::Is(size::STATUS));
        let list = dock.rest();

        let passed = rows.iter().filter(|r| r.verdict == Status::Passed && !r.checking).count();
        let assessed = rows.iter().filter(|r| r.verdict != Status::NotRun && !r.checking).count();
        let mut mended = 0;
        let mut broke = 0;
        for change in rows.iter().filter_map(|row| row.result).flat_map(|result| &result.changes) {
            match change.status {
                ChangeStatus::NewlyBroken => broke += 1,
                ChangeStatus::NewlyMended => mended += 1,
            }
        }
        let title = heading(kind, passed, assessed, rows.len());
        let details = if rows.is_empty() {
            "No installed levels in this group".to_owned()
        } else if assessed == 0 {
            "Not checked yet".to_owned()
        } else {
            format!("{mended} mended and {broke} broke since last time")
        };
        let progress = if view.stopping() {
            "Stopping the play check…".into()
        } else if let Some(run) = active {
            let finished = run.levels.len().saturating_sub(usize::from(run.current_level.is_some()));
            run.current_level.as_ref().map_or_else(
                || format!("{finished} of {}", run.total_levels),
                |level| format!("Checking {} · {finished} of {}", app.play_check_level_title(level), run.total_levels),
            )
        } else {
            "Starting the play check…".into()
        };
        let ratio = active.and_then(|run| (run.total_levels > 0).then(|| {
            run.levels.len().saturating_sub(usize::from(run.current_level.is_some())) as f32 / run.total_levels as f32
        }));

        let button = if view.running() {
            Button::new("checks-stop", "Stop", "Stops the run and keeps the reports it has written")
                .icon(Icon::Stop).off(view.stopping().then_some("The play check is stopping"))
        } else {
            Button::new("checks-run-all", "Run all", "Checks every installed level in this group")
                .tone(Tone::Primary).off(app.play_check_run_off().or(no_installed(&rows)))
        };
        let latest = view.report().filter(|run| run.levels.iter().any(|row| row.level.game == game && row.level.kind == Some(kind)));
        let finished = latest.and_then(|run| run.finished_at_ms);
        let checked = finished.map(checked_at);
        let elapsed = latest.and_then(|run| run.elapsed_ms).map(run_time).unwrap_or_default();
        let aside = if view.running() {
            Some(report::Aside::Progress { note: &progress, done: ratio })
        } else {
            checked.as_deref().map(|when| report::Aside::Checked { when, took: &elapsed })
        };
        if report::heading(ui, head, feedback::Level::Info, &title, &details, &[button], aside).is_some() {
            ask = Some(if view.running() { Ask::Stop } else { run(&rows, |_| true) });
        }

        let failed = rows.iter().filter(|r| r.verdict == Status::Failed).count();
        let changed = rows.iter().filter(|r| r.changed()).count();
        let selected = rows.iter().filter(|r| self.picked.contains(&r.entry.level.load_name) && can_run(r)).count();
        let failed_button = Button::new("checks-run-failed", "Run what failed", "Runs installed levels with a saved failure")
            .icon(Icon::Repeat).off(app.play_check_run_off().or((!rows.iter().any(|r| r.failed() && can_run(r)))
                .then_some("There are no installed levels with a saved failure")));
        let selected_button = Button::new("checks-run-selected", "Run selected", "Runs the selected installed levels")
            .off(app.play_check_run_off());
        let tools_right = failed_button.natural(ui)
            + if selected > 0 { bar::NEXT + selected_button.natural(ui) } else { 0.0 };
        tools.pad(Pad::sides(space::EDGE, 0.0)).draw(ui, |area| {
            bar::pane_bar(ui, "checks-other-tools", area.width(), tools_right, |end, _| match end {
                bar::End::Left => {
                    let names = [format!("All {}", rows.len()), format!("Not playable {failed}"), format!("Changed {changed}")];
                    let tabs = [
                        (names[0].as_str(), "Shows all levels"),
                        (names[1].as_str(), "Shows levels with a failed playability check"),
                        (names[2].as_str(), "Shows levels that mended or broke since the last run"),
                    ];
                    bar::said(ui, "Show");
                    bar::next(ui);
                    if let Some(n) = tabs::switch(ui, "checks-filter", &tabs, self.filter as usize) {
                        self.filter = [Filter::All, Filter::Failed, Filter::Changed][n];
                    }
                    bar::gap(ui);
                    if kind == Kind::Campaign {
                        bar::said(ui, "Played as");
                        bar::next(ui);
                        let modes = DIFFICULTIES.map(|(name, _, tip)| (name, tip));
                        if let Some(mode) = tabs::switch(ui, "checks-difficulty", &modes, self.difficulty.unwrap_or(1)) {
                            self.difficulty = Some(mode);
                        }
                    } else {
                            field::search(ui, "checks-search", Tip::new("Search levels", "Finds a level by name or file stem"),
                            "Search levels", &mut self.search, report::SEARCH);
                    }
                }
                bar::End::Right => {
                    if failed_button.show(ui) {
                        ask = Some(run(&rows, |r| r.failed()));
                    }
                    if selected > 0 {
                        bar::next(ui);
                        if selected_button.show(ui) {
                            ask = Some(run(&rows, |r| self.picked.contains(&r.entry.level.load_name)));
                        }
                    }
                }
            });
        });

        let query = self.search.trim().to_lowercase();
        let filter = self.filter;
        let visible = rows.iter().filter(|r| {
            let shown = match filter {
                Filter::All => true,
                Filter::Failed => r.verdict == Status::Failed,
                Filter::Changed => r.changed(),
            };
            shown && (query.is_empty() || r.entry.title.to_lowercase().contains(&query) || r.entry.level.name.contains(&query))
        });
        let shape = if kind == Kind::Campaign { &report::TALL } else { &report::SHORT };
        list.draw(ui, |area| {
            let mut rows = visible.peekable();
            if rows.peek().is_none() {
                let (title, why) = if view.entries().is_empty() {
                    ("No levels available", "Open a Halo 2 disc or import levels in Games.")
                } else {
                    ("No levels to show", "Choose another game, group or search.")
                };
                feedback::empty(ui, "checks-no-levels", Icon::Level, title, why, None, area.size());
                return;
            }
            let columns = if kind == Kind::Campaign { CAMPAIGN.as_slice() } else { MULTIPLAYER.as_slice() };
            // A level that is picked has its two buttons in the last column.
            let style = ui.clone_style();
            let last = (show_button("checks-show").natural(ui) + space::ICON + size::TOOL).max(ui.calc_text_size(WRONG[1])[0].ceil());
            // What the last column has left, with `checks` columns of marks.
            let left = |shape: &report::Ledger, checks: usize| {
                let pads = 2.0 * style.cell_padding()[0] * (checks + 4) as f32;
                area.width() - shape.fixed(checks) - pads - style.scrollbar_size()
            };
            let fitted = shape.narrowed(last - left(shape, columns.len()), columns.len());
            // The marks go where they leave the last column no room: its words
            // say what failed, and the saved checks show the rest.
            let columns: &[&str] = if left(&fitted, columns.len()) < last { &[] } else { columns };
            let shape = &if columns.is_empty() { shape.narrowed(last - left(shape, 0), 0) } else { fitted };
            let room = left(shape, columns.len()).floor().max(1.0);
            let Some(table) = row::Table::data(ui, "##check-level-rows", columns.len() + 4, area.size()) else { return };
            let fixed = |w| Some(TableColumnWidth::Fixed(w));
            table.column("##Picture", fixed(shape.picture_col));
            table.column("Level", fixed(shape.title_col));
            table.column("Playable", fixed(shape.status_col));
            for name in columns {
                table.column(*name, fixed(shape.check_col));
            }
            table.column(row::Table::heading_for(ui, room, &WRONG), Some(TableColumnWidth::Stretch(1.0)));
            table.freeze_head();
            table.head(&[]);

            let mut source = "";
            for row in rows {
                if kind == Kind::Multiplayer && source != row.entry.source {
                    source = row.entry.source;
                    table.row(report::GROUP);
                    table.across(1, area.corners().1[0] - style.scrollbar_size(), report::GROUP, source);
                }
                if let Some(press) = self.level_row(ui, app, cx.gpu, &table, (shape, room, columns.len()), row, kind) {
                    ask = Some(press);
                }
            }
        });

        let fault_count: usize = rows.iter().filter_map(|r| r.result).map(|r| {
            r.checks.iter().filter(|c| c.status == Status::Failed).count()
        }).sum();
        let note = view.error().or_else(|| view.catalogue_error()).unwrap_or(if kind == Kind::Campaign {
            "Return shows how far the level got, on its map."
        } else {
            "The faint marks are from the last run. Return shows what failed, on the level."
        });
        foot.paint(t::WINDOW).pad(Pad::sides(space::EDGE, 0.0)).draw(ui, |area| {
            let mut bar = Dock::new(ui, area);
            let counts = format!("{assessed} checked     {}", faults(fault_count));
            let right = bar.cut(Edge::Right, Len::Is(ui.calc_text_size(&counts)[0]));
            report::line(ui, bar.rest(), t::LABEL, note);
            report::line(ui, right, t::LABEL, &counts);
        });
        if let Some(Ask::Run(spec)) = &mut ask {
            if kind == Kind::Campaign {
                spec.difficulty = Some(DIFFICULTIES[self.difficulty.unwrap_or(1)].1.into());
            }
        }
        ask
    }

    /// One level. `room` is how wide its last column is: what is wrong goes on
    /// to more lines in it, and the row grows with them. `checks` is how many
    /// columns of marks there are, all of them or none.
    #[allow(clippy::too_many_arguments)]
    fn level_row(
        &mut self, ui: &Ui, app: &App, gpu: &mut crate::viewport::Gpu<'_>,
        table: &row::Table<'_>, (shape, room, checks): (&report::Ledger, f32, usize), row: &Row<'_>, kind: Kind,
    ) -> Option<Ask> {
        let key = &row.entry.level.load_name;
        let title = &row.entry.title;
        let id = format!("###checks-level-{key}");
        let mut open = None;
        let picked = self.picked.contains(key);
        let note = summary(row.result);
        let buttons = show_button("checks-show").natural(ui) + 2.0 * space::ICON + size::TOOL;
        // The buttons of a picked row stand under words they leave no room for.
        let beside = !picked || ui.calc_text_size(&note)[0] + buttons <= room;
        let words_w = if picked && beside { room - buttons } else { room };
        let words_h = report::lines_height(ui, &note, words_w);
        let need = if beside { words_h } else { words_h + space::ICON + size::button() };
        let pad = 2.0 * ui.clone_style().cell_padding()[1];
        let tall = shape.row.max(need + pad);
        table.row(tall);
        table.cell(0);
        let height = (tall - pad).max(1.0);
        let photo = Area::here(ui, [shape.picture_col - space::EDGE, height])
            .stick(Stick::Left, shape.thumbnail);
        let tip = Tip::new(title, "Selects this level. Shift-click or Shift-Space adds it to the selection. Return shows the saved checks");
        let click = table.pick(&id, &tip, picked, height);
        let shown = ui.is_item_visible();
        if click {
            if ui.io().key_shift() {
                if !self.picked.remove(key) { self.picked.insert(key.clone()); }
            } else {
                self.picked.clear();
                self.picked.insert(key.clone());
                if ui.is_key_pressed(Key::Enter) {
                    open = row.detail();
                }
            }
        }
        if shown {
            let picture = self.picture(app, gpu, row.entry);
            report::image(ui, photo, picture, Icon::Level);
        }

        table.cell(1);
        centre(ui, height, t::TEXT, title);
        table.cell(2);
        let (tone, verdict) = match (row.checking, row.verdict) {
            (true, _) => (t::LINK, "Checking"),
            (_, Status::Passed) => (t::OK, "Yes"),
            (_, Status::Failed) => (t::ERROR, "Not yet"),
            _ => (t::DIM, "Not checked"),
        };
        centre(ui, height, tone, verdict);
        match kind {
            _ if checks == 0 => {}
            Kind::Multiplayer => MP_GROUPS.into_iter().enumerate().for_each(|(n, group)| {
                table.cell(n + 3);
                let checks = checks_in(row.result, group);
                mark(ui, height, checks, row.checking);
            }),
            Kind::Campaign => CAMPAIGN_CHECKS.into_iter().enumerate().for_each(|(n, id)| {
                table.cell(n + 3);
                let mut checks = check_named(row.result, id).peekable();
                if id == "campaign.end" && let Some(check) = checks.peek()
                    && let Some((reached, total)) = check.numbers.get("triggers_reached").zip(check.numbers.get("triggers"))
                {
                    let colour = if row.checking { t::DIM } else { campaign_ink(check.status) };
                    centre(ui, height, colour, &format!("{reached:.0}/{total:.0}"));
                } else {
                    mark(ui, height, checks, row.checking);
                }
            }),
        }

        table.cell(checks + 3);
        if self.picked.contains(key) {
            let open_id = format!("checks-show-{key}");
            let run_id = format!("checks-run-{key}");
            let show = show_button(&open_id).off(row.result.is_none().then_some("This level has no saved checks"));
            let run_one = Tool::new(&run_id, Icon::Repeat, "Run this again", "Checks this level")
                .off(app.play_check_run_off().or((!can_run(row)).then_some("The level's source is unavailable")));
            let cell = Area::here(ui, [ui.content_region_avail()[0], height]);
            let mut whole = Dock::new(ui, cell);
            if !beside {
                let words = whole.cut(Edge::Top, Len::Is(words_h));
                report::lines(ui, Area::new(words.corners().0, [words_w, words_h]), t::LABEL, &note);
            }
            let mut line = Dock::new(ui, whole.rest());
            line.gap(space::ICON);
            line.cut(Edge::Right, Len::Is(size::TOOL))
                .stick(Stick::Centre, [size::TOOL; 2]).draw(ui, |_| {
                    if run_one.show(ui) { open = Some(run(std::slice::from_ref(row), |_| true)); }
                });
            line.cut(Edge::Right, Len::Is(show.natural(ui)))
                .stick(Stick::Centre, [show.natural(ui), size::button()]).draw(ui, |_| {
                    if show.show(ui) { open = row.detail(); }
                });
            if beside {
                report::line(ui, line.rest(), t::LABEL, &note);
            }
        } else {
            report::lines(ui, Area::here(ui, [words_w, height]), t::LABEL, &note);
        }
        open
    }
}

/// How many faults, in words.
pub(super) fn faults(n: usize) -> String {
    if n == 1 { "1 fault".to_owned() } else { format!("{n} faults") }
}

fn centre(ui: &Ui, height: f32, ink: [f32; 4], text: &str) {
    let area = Area::here(ui, [ui.content_region_avail()[0], height]);
    report::line(ui, area, ink, text);
}

fn side(ui: &Ui, app: &App, nav: Area, game: Game, kind: Kind) -> Option<(Game, Option<Kind>)> {
    let mut dock = Dock::new(ui, nav);
    dock.top(report::GROUP, |_| row::group_height(ui, "Level checks", report::GROUP));
    let mut next = None;
    dock.rest().scroll(ui, "##check-games", |column| {
        for source in Game::ALL {
            column.put(|_| row::group_height(ui, game_name(source), report::BAR));
            for (name, id, group, icon) in [
                ("Multiplayer", "multiplayer", Kind::Multiplayer, Icon::Players),
                ("Campaign", "campaign", Kind::Campaign, Icon::Film),
            ] {
                let mut all = 0;
                let mut passed = 0;
                for entry in app.play_check.entries().iter().filter(|entry| entry.level.game == source && entry.level.kind == Some(group)) {
                    all += 1;
                    passed += usize::from(playable(app.play_check.last_for(entry)) == Status::Passed);
                }
                let count = format!("{passed} of {all}");
                let id = format!("checks-{}-{id}", source.name());
                let selected = (game, kind) == (source, group);
                column.put(|_| {
                    let ratio = (all != 0).then(|| passed as f32 / all as f32);
                    if report::group_pick(ui, &id, name, icon, &count, ratio.or(Some(0.0)), selected) {
                        next = Some((source, Some(group)));
                    }
                });
            }
            if source == Game::Halo1 {
                column.put(|_| {
                    let row = row::Row::new("checks-physics", "Physics").list().icon(Icon::Measure)
                        .does("Compares measurements from Halo 1 physics with the other movement choices").show(ui);
                    if row.clicked || row.opened {
                        next = Some((source, None));
                    }
                });
            }
        }
        column.inset(Pad::all(space::EDGE), |col| col.put(|_| words::note(ui, if kind == Kind::Campaign {
            "A level is playable when it can be played from its start to its end."
        } else {
            "A level is playable when it opens, everybody can spawn and walk, and nothing stops a match."
        }, None)));
    });
    next
}

fn no_installed(rows: &[Row<'_>]) -> Option<&'static str> {
    (!rows.iter().any(can_run)).then_some("There are no installed levels in this group")
}

fn can_run(row: &Row<'_>) -> bool {
    row.entry.installed
}

fn run(rows: &[Row<'_>], choose: impl Fn(&Row<'_>) -> bool) -> Ask {
    let levels: Vec<_> = rows.iter().filter(|r| can_run(r) && choose(r))
        .map(|r| r.entry.level.load_name.clone()).collect();
    debug_assert!(!levels.is_empty());
    Ask::Run(Spec { levels, ..Spec::default() })
}

fn summary(report: Option<&LevelReport>) -> String {
    let Some(report) = report else { return String::new() };
    let failed = first_fault(report);
    let change = report.changes.iter().find(|c| c.status == ChangeStatus::NewlyBroken)
        .or_else(|| report.changes.first());
    if let Some(change) = change {
        let word = if change.status == ChangeStatus::NewlyBroken { "Broke" } else { "Mended" };
        let evidence = report.checks.iter().find(|check| check.id == change.id)
            .map_or_else(|| change.id.splitn(3, '.').last().unwrap_or(&change.id).replace('_', " "), |check| check.message.clone());
        return format!("{word}    {evidence}");
    }
    failed.map_or_else(String::new, |c| {
        let word = if c.previous == Some(Status::Failed) { "Still" } else { "Fault" };
        format!("{word}    {}", c.message)
    })
}

fn mark<'a>(ui: &Ui, height: f32, checks: impl Iterator<Item = &'a CheckResult>, old: bool) {
    let (passed, failed, unmeasured) = tally(checks);
    let now = |ink| if old { t::DIM } else { ink };
    let area = Area::here(ui, [ui.content_region_avail()[0], height]);
    if failed != 0 {
        report::dot(ui, area, now(t::ERROR), &failed.to_string());
    } else if passed != 0 && unmeasured == 0 {
        report::dot(ui, area, now(t::OK), "");
    } else {
        report::line(ui, area, t::DIM, "–");
    }
}

fn campaign_ink(status: Status) -> [f32; 4] {
    match status {
        Status::Passed => t::OK,
        Status::Failed => t::ERROR,
        Status::NotRun => t::DIM,
    }
}

pub(super) fn checks_in(result: Option<&LevelReport>, group: Group) -> impl Iterator<Item = &CheckResult> {
    result.into_iter().flat_map(|r| &r.checks).filter(move |r| r.group == group)
}

pub(super) fn check_named<'a>(result: Option<&'a LevelReport>, id: &'a str) -> impl Iterator<Item = &'a CheckResult> {
    result.into_iter().flat_map(|r| &r.checks).filter(move |r| r.id == id)
}

fn playable(result: Option<&LevelReport>) -> Status {
    result.map_or(Status::NotRun, LevelReport::playable)
}

fn checked_at(ms: u64) -> String {
    use crate::app::dates;
    let (_, _, _, hour, minute) = dates::local_time(ms);
    let date = dates::day_heading(ms, dates::now() * 1_000);
    format!("Checked {} at {hour:02}:{minute:02}", date.to_lowercase())
}

fn run_time(ms: u64) -> String {
    let seconds = ms / 1_000;
    if seconds >= 3_600 {
        format!("Took {} h {} min", seconds / 3_600, (seconds / 60) % 60)
    } else if seconds >= 60 {
        format!("Took {} min {} s", seconds / 60, seconds % 60)
    } else {
        format!("Took {seconds} s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_heading_counts_in_words_that_fit_one_level_and_many() {
        assert_eq!(heading(Kind::Multiplayer, 0, 1, 1), "0 of 1 level is playable");
        assert_eq!(heading(Kind::Multiplayer, 1, 2, 20), "1 of 20 levels are playable");
        assert_eq!(heading(Kind::Campaign, 1, 1, 1), "1 of 1 level can be played to the end");
        assert_eq!(heading(Kind::Multiplayer, 0, 0, 1), "1 level", "not checked is not unplayable");
        assert_eq!(heading(Kind::Campaign, 0, 0, 10), "10 levels");
    }
}
