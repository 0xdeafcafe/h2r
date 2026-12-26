//! The foot of the window: the panes put away along its edge, one word
//! each, and the status bar (docs/apps/studio/activity.md): what the
//! pointer would do at the left; at the right the work under way, an error
//! nobody has seen, the screen's own cells and the game.

use dear_imgui_rs::Ui;

use super::chrome::row;
use crate::app::App;
use crate::app::activity::Task;
use crate::app::frame::Drawer;
use crate::play::LinkTone;
use crate::theme;
use crate::ui::controls::drawer;
use crate::ui::frame::Rect;
use crate::ui::kit::bar::{self, Mode, Status};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::{tabs, touch};
use crate::ui::{Studio, console};

/// The row of the panes put away: their words over their bars.
const EDGE_TABS: f32 = 24.0;
/// How tall the foot is.
pub(in crate::ui) const HEIGHT: f32 = EDGE_TABS + size::STATUS;
/// The widest the work's words and an error's are drawn.
const WORDS_MAX: f32 = 320.0;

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
/// and how many more run; and **Cancel** while a level opens.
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
    if lead.key == "open" {
        cells.push(Cell { icon: Some(Icon::Close), ..Cell::new(Does::Cancel, "world-load-cancel", "Cancel", format!("Stops {}", lead.line())) });
    }
    cells
}

fn error_cells(error: Option<&str>) -> Vec<Cell> {
    let Some(error) = error.filter(|e| !e.is_empty()) else { return Vec::new() };
    let short = one_line(error);
    vec![
        Cell { icon: Some(Icon::Error), ..Cell::new(Does::Error, "status-error", short, format!("{error}\nShows it in the Console")) },
        Cell { icon: Some(Icon::Close), ..Cell::new(Does::Dismiss, "status-dismiss", "Dismiss", "Puts the error away. The Console keeps it") },
    ]
}

fn one_line(text: &str) -> String {
    console::short_paths(text).replace(['\n', '\r', '\t'], " ")
}

impl Studio {
    /// Draw the foot over `r`, [`HEIGHT`] tall.
    pub(in crate::ui) fn foot(&mut self, ui: &Ui, app: &mut App, r: Rect) {
        let (edge, status) = r.cut_top(r.size[1] - size::STATUS);
        row(ui, "##drawer-row", edge, || self.edge_tabs(ui, app, edge));
        row(ui, "##status-row", status, || self.status_bar(ui, app, status));
    }

    fn edge_tabs(&mut self, ui: &Ui, app: &mut App, r: Rect) {
        let ([x, y], [w, h]) = (r.pos, r.size);
        touch::fill(&theme::paint(), r.pos, [x + w, y + h], t::WINDOW);
        ui.set_cursor_screen_pos([x + space::EDGE, y]);
        let mut words: Vec<(&str, String)> = Drawer::ALL
            .into_iter()
            .map(|d| {
                let count = drawer::mark(app, d).count;
                (d.id(), if count.is_empty() { d.label().to_owned() } else { format!("{} {count}", d.label()) })
            })
            .collect();
        words.push(("chat", "Chat".to_owned()));
        let shown: Vec<(&str, &str)> = words.iter().map(|(id, words)| (*id, words.as_str())).collect();
        let chat = app.frame.drawer == Some(Drawer::Console) && self.console.chat_open();
        let on = if chat { Some(Drawer::ALL.len()) } else { app.frame.drawer.and_then(|d| Drawer::ALL.iter().position(|a| *a == d)) };
        let Some(n) = tabs::edge_tabs(ui, "drawer", &shown, on) else { return };
        // The Chat is a view of the Console's pane: leaving it for the
        // Console, or putting it away, closes that view.
        match Drawer::ALL.get(n) {
            _ if on == Some(n) => {
                if chat {
                    self.console.close_chat();
                }
                app.frame.drawer = None;
            }
            Some(d) => {
                if chat {
                    self.console.close_chat();
                }
                app.frame.drawer = Some(*d);
            }
            None => {
                self.console.open_chat();
                app.frame.drawer = Some(Drawer::Console);
            }
        }
    }

    fn status_bar(&mut self, ui: &Ui, app: &mut App, r: Rect) {
        // The Console in front shows the newest error: it is seen.
        if app.frame.drawer == Some(Drawer::Console) {
            app.error_seen();
        }
        let tasks = app.activity();
        let mut cells = work_cells(&tasks);
        cells.extend(error_cells(app.unseen_error()));
        for cell in &mut cells {
            cell.words = theme::fit(ui, &cell.words, WORDS_MAX);
        }
        let said = std::mem::take(&mut self.chrome.said);
        cells.extend(said.cells.iter().enumerate().map(|(n, c)| Cell { acts: c.acts, ..Cell::new(Does::Screen(n), c.id, c.words.clone(), c.does) }));
        let nothing = app.front_tab_name().is_none();
        if nothing {
            cells.push(Cell { acts: false, ..Cell::new(Does::Nothing, "status-nothing", "Nothing open", "Open a level, a tag or a package") });
        }
        let view = self.play.play.displayed_link(app);
        cells.push(Cell {
            icon: match view.tone {
                LinkTone::Warn => Some(Icon::Warning),
                LinkTone::Error => Some(Icon::Error),
                _ => None,
            },
            ..Cell::new(Does::Game, "link-pill", theme::fit(ui, &one_line(&view.text), WORDS_MAX), view.why.clone().unwrap_or_else(|| "The running game: pause it, step it, follow its aim, send it your edits".to_owned()))
        });
        let info = match app.status_bar() {
            Some(editor_core::Status::Info(words)) if !words.is_empty() => Some(one_line(words)),
            _ => None,
        };
        let playing = app.pairing.input.captured();
        let stated = self.hint.clone();
        let ready = || match app.session.map_name() {
            Some(map) if playing => format!("Playing {map}. {}", self.played_as(app)),
            _ if said.hint.is_empty() => "Ready".to_owned(),
            _ => said.hint.clone(),
        };
        let hint = info.or(stated).unwrap_or_else(ready);
        let mode = match (playing, nothing) {
            (true, _) => Mode::Playing,
            (_, true) => Mode::Nothing,
            _ => Mode::Ready,
        };
        let shown: Vec<Status<'_>> = cells
            .iter()
            .map(|c| Status { id: c.id, words: &c.words, does: &c.tip, acts: c.acts, icon: c.icon, work: c.work })
            .collect();
        let does = bar::status(ui, mode, r.size[0], &hint, &shown).map(|n| cells[n].does);
        match does {
            Some(Does::Work) => {
                if let Some(lead) = tasks.first() {
                    show_work(app, lead);
                }
            }
            Some(Does::Cancel) => app.cancel_load(),
            Some(Does::Error) => {
                app.frame.drawer = Some(Drawer::Console);
                app.error_seen();
            }
            Some(Does::Dismiss) => app.error_seen(),
            Some(Does::Screen(n)) => self.chrome.pressed = Some(said.cells[n].id),
            Some(Does::Game | Does::Nothing) | None => {}
        }
        let corner = [r.pos[0] + r.size[0] - space::ICON, r.pos[1] - 2.0];
        self.play.session_menu(ui, app, &view, does == Some(Does::Game), corner);
    }
}

/// Go to where the work `lead` shows itself.
fn show_work(app: &mut App, lead: &Task) {
    if app.imports_task(lead) {
        app.imports_show(true, None);
    } else if lead.key == "extract" {
        app.extract_show();
    } else {
        app.frame.drawer = Some(Drawer::Jobs);
        app.jobs.focus = Some(lead.key.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::activity::Amount;
    use crate::headless::{Headless, ONE_CONTEXT};

    fn task(key: &str, name: &str, amount: Amount) -> Task {
        Task { key: key.into(), name: name.into(), step: String::new(), amount, job: None }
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

    /// An error stays through later lines until it is seen or put away, and
    /// the Console in front is seeing it.
    #[test]
    fn an_error_stays_until_it_is_seen() {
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
        assert_eq!(app.unseen_error(), None);
        h.frame(&mut app, 1.0 / 60.0).unwrap();
        assert!(h.scene.find("##status-row>###status-error").is_err());
    }

    /// The game's cell and the edge tabs stay in the window however narrow
    /// it is, and never overlap one another.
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
            for name in ["##drawer-row", "##status-row"] {
                let mut rects: Vec<[f32; 4]> = h.scene.items.iter().filter(|i| i.window == name && i.rect[2] > i.rect[0]).map(|i| i.rect).collect();
                rects.sort_by(|a, b| a[0].total_cmp(&b[0]));
                assert!(rects.iter().all(|r| r[0] >= 0.0 && r[2] <= width), "{name} at {width}: {rects:?}");
                assert!(rects.windows(2).all(|p| p[0][2] <= p[1][0] + 0.5), "{name} at {width}: {rects:?}");
            }
        }
    }
}
