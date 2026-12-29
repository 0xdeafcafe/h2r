//! The status bar (docs/apps/studio/activity.md): what the pointer would do
//! at the left; at the right the work under way, an error nobody has seen,
//! the screen's own cells, the game, and last Guilty Spark's place.

use dear_imgui_rs::Ui;

use super::row;
use crate::app::{Action, App};
use crate::update::Restart;
use crate::app::activity::{ON_DEVICE, PACKAGE_BUILD, Task};
use crate::app::frame::Drawer;
use crate::plain;
use crate::play::LinkTone;
use crate::ui::kit::bar::{self, Mode, Status};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Len, Pad};
use crate::ui::kit::lines;
use crate::ui::kit::tokens::{size, space};
use crate::ui::Studio;

/// The widest the words of the work and of the devices are drawn.
const WORDS_MAX: f32 = size::LIST_SIDE_MIN * 2.0;

/// What pressing a cell does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    /// Shows the work.
    Work,
    Cancel,
    /// Shows the error in the Console.
    Error,
    Dismiss,
    /// The screen's cell `n`.
    Screen(usize),
    /// It says there is no document, and is not pressed.
    Nothing,
    Game,
    Profiler,
    RecoverDraft,
    RestartGame,
    /// The Devices page, at the device this names.
    Device,
}

/// One cell, before it borrows for the kit.
struct Cell {
    does: Does,
    id: &'static str,
    words: String,
    tip: String,
    icon: Option<Icon>,
    work: Option<Option<f32>>,
    acts: bool,
}

impl Cell {
    fn new(does: Does, id: &'static str, words: impl Into<String>, tip: impl Into<String>) -> Self {
        Self { does, id, words: words.into(), tip: tip.into(), icon: None, work: None, acts: true }
    }
}

/// The cells of the work under way: its bar, its name, how much is done
/// and how many more run, with **Cancel** when the first can stop.
fn work_cells(tasks: &[Task]) -> Vec<Cell> {
    let Some(lead) = tasks.first() else { return Vec::new() };
    let mut words = lead.name.clone();
    let amount = lead.amount.text();
    if !amount.is_empty() {
        words = format!("{words}, {amount}");
    }
    if tasks.len() > 1 {
        words = format!("{words} and {} more", tasks.len() - 1);
    }
    let tip: Vec<String> = tasks
        .iter()
        .map(|t| match (t.line(), t.amount.text()) {
            (line, amount) if amount.is_empty() => line,
            (line, amount) => format!("{line}: {amount}"),
        })
        .collect();
    let mut cells = vec![Cell { work: Some(lead.amount.share()), ..Cell::new(Does::Work, "status-work", words, tip.join("\n")) }];
    if let Some(tip) = lead.cancel {
        let id = if lead.key == "open" { "world-load-cancel" } else { "status-work-cancel" };
        cells.push(Cell { icon: Some(Icon::Close), ..Cell::new(Does::Cancel, id, "Cancel", tip) });
    }
    cells
}

/// The device whose game shows what is changed here, by its id and its name:
/// where Play goes, else the first there is.
fn edited_device(app: &App) -> Option<(String, String)> {
    let hub = &app.devices;
    let live = hub.target_live().into_iter().chain(&hub.board.live).find(|l| l.edits)?;
    hub.board.device(&live.device).map(|d| (d.id.clone(), d.name.clone()))
}

fn error_cells(error: Option<&str>) -> Vec<Cell> {
    let Some(error) = error.filter(|e| !e.is_empty()) else { return Vec::new() };
    // The Console has the raw text, on its own line.
    let error = plain::said(error);
    let short = one_line(&error);
    vec![
        Cell { icon: Some(Icon::Error), ..Cell::new(Does::Error, "status-error", short, format!("{error}\nShows it in the Console")) },
        Cell { icon: Some(Icon::Close), ..Cell::new(Does::Dismiss, "status-dismiss", "Dismiss", "Puts the error away. The Console keeps it") },
    ]
}

fn one_line(text: &str) -> String {
    lines::short_paths(text).replace(['\n', '\r', '\t'], " ")
}

impl Studio {
    /// Draw the status bar over `r`.
    pub(super) fn status_row(&mut self, ui: &Ui, app: &mut App, r: Area) {
        row(ui, "##status-row", r, || self.status_bar(ui, app, r));
    }

    fn status_bar(&mut self, ui: &Ui, app: &mut App, area: Area) {
        for raw in plain::taken() {
            app.log_only(raw);
        }
        // What Play waits for has the whole line, and its box beside Play.
        let coming = app.play_bar().coming;
        let mut tasks = app.activity();
        if coming.is_some() {
            let goes = app.devices.goes().device.as_deref();
            tasks.retain(|task| task.key != PACKAGE_BUILD && (goes.is_none() || task.key.strip_prefix(ON_DEVICE) != goes));
        }
        let mut cells = work_cells(&tasks);
        cells.extend(error_cells(app.footer_error()));
        for cell in &mut cells {
            let room = if cell.does == Does::Error { bar::error_room(area.width()) } else { WORDS_MAX };
            cell.words = crate::ui::kit::words::fit(ui, &cell.words, room);
        }
        let said = std::mem::take(&mut self.chrome.said);
        cells.extend(said.cells.iter().enumerate().map(|(n, c)| Cell { acts: c.acts, ..Cell::new(Does::Screen(n), c.id, plain::shown(&c.words).into_owned(), c.does) }));
        let edited = edited_device(app);
        if let Some((_, name)) = &edited {
            let words = format!("Editing the game on {name}");
            cells.push(Cell { icon: Some(Icon::Device), ..Cell::new(Does::Device, "status-device", crate::ui::kit::words::fit(ui, &words, WORDS_MAX), "What you change shows in the game that runs there. A press opens the Devices page") });
        }
        let no_disc = said.cells.iter().any(|cell| cell.id == "home-no-disc");
        let nothing = app.front_tab_name().is_none() && !said.cells.iter().any(|cell| cell.id == "home-source");
        if nothing && !no_disc {
            cells.push(Cell { acts: false, ..Cell::new(Does::Nothing, "status-nothing", "Nothing open", "Open a level, a tag or a package") });
        }
        // The kit fits cells from the right, so a restart stays beside the game
        // even when document facts have to give way. ick's own is in the title
        // row.
        let compact = area.width() < size::DIALOG_WIDTH * 2.0;
        for item in app.update.bar_items().into_iter().filter(|item| item.kind == Restart::Game) {
            let (words, tip) = if compact { ("Restart game", format!("{}\n{}", item.label, item.tip)) } else { (item.label, item.tip) };
            cells.push(Cell { icon: Some(Icon::Repeat), ..Cell::new(Does::RestartGame, "update-Game", words, tip) });
        }
        if app.recovered_draft().is_some() && app.browsing().is_none() {
            cells.push(Cell {
                icon: Some(Icon::Warning),
                ..Cell::new(Does::RecoverDraft, "tag-recovery", "Recovered draft", "Restore or discard unsaved tag edits for this level")
            });
        }
        let playing = app.pairing.input.captured();
        if playing {
            let player = agent_proto::PadParams::default().player + 1;
            cells.push(Cell { acts: false, ..Cell::new(Does::Nothing, "status-controller", format!("Controller {player}"), "The game's controller port for Studio's captured input") });
            if let Some(fps) = app.picture_fps().filter(|fps| fps.is_finite()) {
                if !said.cells.iter().any(|cell| cell.id == "world-fps") {
                    cells.push(Cell::new(Does::Profiler, "world-fps", format!("{fps:.0} fps"), "The rate the game picture arrives at. Opens the Profiler"));
                }
                cells.push(Cell { acts: false, ..Cell::new(Does::Nothing, "status-picture-interval", format!("{:.1} ms", 1000.0 / fps), "The average time between pictures at the displayed rate") });
            }
        }
        let view = self.play.play.displayed_link(app);
        let rest = self.play.play.rest(app);
        let paused = view.paired && view.session_paused(rest);
        let mut state = view.in_short(rest, |map| app.name_of_map(map));
        if paused {
            use crate::play::LinkState;
            let tick = match &view.state {
                LinkState::Viewing { tick, .. } => *tick,
                LinkState::Editing { tick, .. } => Some(*tick),
                _ => None,
            };
            if let Some(tick) = tick {
                let words = format!("Tick {}", crate::ui::kit::words::thousands(tick as usize));
                cells.push(Cell { acts: false, ..Cell::new(Does::Nothing, "status-tick", words, "The tick the game is paused on") });
                state = "Paused".into();
            }
        }
        let link_width = if compact { size::FACT_LABEL[1] + space::WORD } else { WORDS_MAX };
        let does = "The running game: pause it, step it, follow its aim, send it your edits";
        let mut tip = view.why.as_deref().map_or_else(|| does.to_owned(), |why| plain::shown(why).into_owned());
        if let Some(summary) = view.issue_summary() {
            tip.push('\n');
            tip.push_str(&summary);
        }
        cells.push(Cell {
            icon: match view.tone {
                LinkTone::Warn => Some(Icon::Warning),
                LinkTone::Error => Some(Icon::Error),
                _ => None,
            },
            ..Cell::new(Does::Game, "link-pill", crate::ui::kit::words::fit(ui, &one_line(&state), link_width), tip)
        });
        // Every information line is already in the log. Connection details
        // belong there, with the short connection state in the game cell.
        let hint = if let Some(step) = self.held_step() {
            crate::ui::states::loading(ui, &crate::app::panel_state::Loading::step(step).quiet());
            one_line(&plain::said(step))
        } else if let Some(title) = app.restart_opening() {
            let opening = format!("Opening {}", one_line(&plain::said(title)));
            crate::ui::states::loading(ui, &crate::app::panel_state::Loading::step(&opening).quiet());
            opening
        } else if let Some(row) = crate::ui::kit::tips::row_said(ui) {
            row
        } else if let Some(coming) = coming {
            coming.line
        } else if let Some(hint) = self.hint.as_deref().filter(|s| !s.is_empty()) {
            host_shell::words::say(hint).into_owned()
        } else if let Some(map) = app.session.map_name().filter(|_| playing) {
            format!("Playing {}. {}.", app.name_of_map(map), self.played_as(app))
        } else if !said.hint.is_empty() {
            host_shell::words::say(&said.hint).into_owned()
        } else {
            match app.status_bar() {
                Some(editor_core::Status::Info(words)) if !words.is_empty() && !words.starts_with("pairing with the game at ") => one_line(&plain::said(words)),
                _ => "Ready".to_owned(),
            }
        };
        // Orange for as long as the round goes on, whoever has the keys.
        let round = playing || paused || app.pairing.play_state == crate::play::warm::PlayState::Playing;
        let mode = match (round, nothing || no_disc) {
            (true, _) => Mode::Playing,
            (_, true) => Mode::Nothing,
            _ => Mode::Ready,
        };
        let shown: Vec<Status<'_>> = cells
            .iter()
            .map(|c| Status { id: c.id, words: &c.words, does: &c.tip, acts: c.acts, icon: c.icon, work: c.work })
            .collect();
        let does = area
            .draw(ui, |area| bar::status_with_seat(ui, mode, area.width(), &hint, &shown))
            .flatten()
            .map(|n| cells[n].does);
        match does {
            Some(Does::Work) => {
                if let Some(lead) = tasks.first() {
                    app.show_work(lead);
                }
            }
            Some(Does::Cancel) => {
                if let Some(lead) = tasks.first() {
                    app.cancel_work(lead);
                }
            }
            Some(Does::Error) => {
                self.console.open_log();
                self.show_drawer = Some(Drawer::Console);
                app.error_seen();
            }
            Some(Does::Dismiss) => app.error_seen(),
            Some(Does::Profiler) => app.open_tool_page(crate::app::shell::LinkPage::Profiler),
            Some(Does::Screen(n)) => self.chrome.pressed = Some(said.cells[n].id),
            Some(Does::Device) => {
                app.devices.picked = edited.map(|(id, _)| id);
                crate::ui::screens::devices::open(app);
            }
            Some(Does::RestartGame) => self.restart_game(),
            Some(Does::Game | Does::Nothing | Does::RecoverDraft) | None => {}
        }
        let ([_, top], [right, _]) = area.pad(Pad { right: space::ICON, ..Pad::default() }).corners();
        let corner = [right, top - bar::NEXT];
        crate::ui::tags::receipt::recovered(ui, app, &mut self.tags.bands, does == Some(Does::RecoverDraft), corner);
        self.play.session_menu(ui, app, &view, does == Some(Does::Game), corner);
        // Always there, on every page and however narrow the window is.
        if let [_, seat] = area.columns(&[Len::REST, Len::Is(bar::SEAT)], 0.0)[..] {
            seat.draw(ui, |_| self.spark_cell(ui, app, mode));
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::activity::Amount;
    use crate::headless::{Headless, ONE_CONTEXT};

    fn task(key: &str, name: &str, amount: Amount) -> Task {
        Task { key: key.into(), name: name.into(), step: String::new(), amount, job: None, cancel: (key == "open").then_some("Stops opening it") }
    }

    #[test]
    fn the_first_task_leads_and_the_rest_are_counted() {
        let tasks = [
            task("open", "Opening Guardian", Amount::Steps { done: 1, of: 9 }),
            task("index", "Building the tag library", Amount::Count { done: 3, of: 41, unit: "maps read" }),
            task("job:4", "Bake lightmaps", Amount::Share(0.5)),
        ];
        let cells = work_cells(&tasks);
        assert!(cells[0].words.starts_with("Opening Guardian") && cells[0].words.ends_with("and 2 more"), "{}", cells[0].words);
        assert_eq!(cells[0].tip.lines().count(), 3, "the tooltip lists every one");
        assert_eq!(cells[1].does, Does::Cancel, "a level opening can be stopped");
        let one = work_cells(&[task("disc", "Reading the disc", Amount::Unknown)]);
        assert_eq!(one.len(), 1);
        assert_eq!((one[0].words.as_str(), one[0].work), ("Reading the disc", Some(None)), "no amount sweeps");
        assert!(work_cells(&[]).is_empty());
    }

    /// An error stays through later lines and the Game view, until the
    /// Console's Log shows it.
    #[test]
    fn an_error_stays_until_it_is_seen() {
        use crate::script::{Button, Step};
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1400.0, 700.0], 1.0) else { return };
        let mut app = App::new();
        app.error("package did not open");
        app.info("Map Pack opened");
        for _ in 0..2 {
            h.frame(&mut app, 1.0 / 60.0).unwrap();
        }
        assert!(h.scene.find("##status-row>###status-error").is_ok());
        assert_eq!(app.unseen_error(), Some("package did not open"), "drawing it is not seeing it");
        app.frame.drawer = Some(Drawer::Console);
        h.frame(&mut app, 1.0 / 60.0).unwrap();
        assert_eq!(app.unseen_error(), Some("package did not open"), "the Game view leaves the error unread");
        h.step(&mut app, &Step::Click("###console-view-2".into(), Button::Left)).unwrap();
        assert_eq!(app.unseen_error(), None);
        h.frame(&mut app, 1.0 / 60.0).unwrap();
        assert!(h.scene.find("##status-row>###status-error").is_err());
    }

    /// What is wrong with the level is not said on Home or in Settings, and
    /// nothing of it is lost.
    #[test]
    fn a_level_s_error_is_left_out_of_a_page_without_the_level() {
        let mut app = App::new();
        app.level_notice("9 netgame flags are left out of every game");
        assert!(app.unseen_error().is_some() && app.footer_error().is_none(), "Home is in front");
        app.error("package did not open");
        assert_eq!(app.footer_error(), Some("package did not open"));
    }

    #[test]
    fn a_new_ick_waits_in_the_title_row_at_both_widths() {
        use crate::script::{Button, Step};
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        for width in [640.0, 1440.0] {
            let Ok(mut h) = Headless::new([width, 640.0], 1.0) else { return };
            let mut app = App::new();
            app.update.require_restart("the redraw mode");
            h.frames(&mut app, 4).unwrap();
            let restart = "##title-row>###title-update";
            let (update, _) = h.scene.find(restart).unwrap();
            let (find, _) = h.scene.find("##title-row>###bar-studio").unwrap();
            assert!(update[2] <= find[0], "it runs into the search box");
            assert!(h.scene.find("##status-row>###update-Studio").is_err());
            h.step(&mut app, &Step::Click(restart.into(), Button::Left)).unwrap();
            assert!(app.update.relaunch_requested());
        }
    }

    /// An error of a sentence is read whole in a window of the usual width.
    #[test]
    fn a_sentence_of_an_error_is_not_cut() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1440.0, 700.0], 1.0) else { return };
        let mut app = App::new();
        let error = "This volume already leads on from that part of the level";
        app.error(error);
        h.frames(&mut app, 2).unwrap();
        let shown = h.scene.items.iter().find(|i| i.window == "##status-row" && i.label.contains("###status-error"));
        assert!(shown.is_some_and(|i| i.label.starts_with(error)), "{:?}", shown.map(|i| &i.label));
    }

    /// The game's cell and the words of the panes put away stay in the
    /// window however narrow it is, and never overlap one another.
    #[test]
    fn the_foot_stays_in_the_window() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        for width in [640.0, 940.0, 1840.0] {
            let Ok(mut h) = Headless::new([width, 700.0], 1.0) else { return };
            let mut app = App::new();
            app.error("package did not open because its manifest names a map that is not here");
            for _ in 0..2 {
                h.frame(&mut app, 1.0 / 60.0).unwrap();
            }
            assert!(h.scene.find("##status-row>###link-pill").is_ok(), "at {width}");
            // Guilty Spark's place is the last cell, against the edge.
            let (seat, _) = h.scene.find("##status-row>###status-spark").unwrap();
            assert_eq!([seat[0], seat[2], seat[3] - seat[1]], [width - bar::SEAT, width, size::STATUS], "at {width}");
            for name in ["##edge-row", "##status-row"] {
                // Dear ImGui names the window itself as an item of it.
                let parts = h.scene.items.iter().filter(|i| i.window == name && i.label != name && i.rect[2] > i.rect[0]);
                let mut rects: Vec<[f32; 4]> = parts.map(|i| i.rect).collect();
                rects.sort_by(|a, b| a[0].total_cmp(&b[0]));
                assert!(rects.iter().all(|r| r[0] >= 0.0 && r[2] <= width), "{name} at {width}: {rects:?}");
                assert!(rects.windows(2).all(|p| p[0][2] <= p[1][0] + 0.5), "{name} at {width}: {rects:?}");
            }
        }
    }
}
