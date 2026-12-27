//! What needs an answer, each with the one thing to do about it, and what
//! is under way.

use super::{EDGE, Pen};
use crate::api::checks::Severity;
use crate::app::activity::Task;
use crate::app::content_sources::source_id;
use crate::app::draft_journal::Recovered;
use crate::app::frame::plural;
use crate::app::home_attention::Repair;
use crate::app::patch_store::package_label;
use crate::app::review::State;
use crate::app::tags_side as recents;
use crate::app::{Action, App};
use crate::ui::games_page;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::start::{self, Answer, Want};
use crate::ui::kit::tokens::space;
use crate::ui::kit::words::Words;
use crate::ui::shell::Cx;
use crate::update::Restart;

/// How many findings are listed on their own.
const FINDINGS: usize = 3;

/// What an answer does.
enum Do {
    /// The session a safe start put aside: opened again, or dropped.
    Before,
    /// Text a run that did not end left: put back, or thrown away. `None`
    /// is all of it.
    Text(Option<usize>),
    Findings,
    Repair(Repair),
    /// Ask for the disc, to read its tags.
    Tags,
    Convert,
    Review,
    Restart(Restart),
}

struct Row {
    id: String,
    icon: Icon,
    words: String,
    note: String,
    act: (&'static str, String),
    other: Option<(&'static str, &'static str)>,
    off: Option<&'static str>,
    does: Do,
}

impl Row {
    fn new(id: impl Into<String>, icon: Icon, words: impl Into<String>, act: (&'static str, impl Into<String>), does: Do) -> Self {
        Self { id: id.into(), icon, words: words.into(), note: String::new(), act: (act.0, act.1.into()), other: None, off: None, does }
    }

    fn note(mut self, note: impl Into<String>) -> Self {
        self.note = note.into();
        self
    }

    fn other(mut self, words: &'static str, does: &'static str) -> Self {
        self.other = Some((words, does));
        self
    }

    fn off(mut self, why: Option<&'static str>) -> Self {
        self.off = why;
        self
    }
}

/// The column, read once a frame.
pub(super) struct Waits {
    rows: Vec<Row>,
    running: Vec<Task>,
}

impl Waits {
    /// `asks` is the page asking for the disc: nothing beside it does too.
    pub(super) fn read(app: &mut App, dialogs: bool, asks: bool) -> Self {
        let mut rows = Vec::new();
        if let Some(at) = app.before_safe_start() {
            let act = ("Reopen", "Puts the last session back, to carry on with");
            rows.push(
                Row::new("get-started-before-safe", Icon::Clock, "The session before Start safe", act, Do::Before)
                    .note(recents::opened_on(recents::now(), at))
                    .other("Forget", "Drops it. No file is changed"),
            );
        }
        texts(app, &mut rows);
        findings(app, &mut rows);
        repairs(app, dialogs, &mut rows);
        if app.no_tag_library() && !asks {
            let act = ("Set up", "Asks for the disc and reads its tags, once");
            rows.push(Row::new("home-tags-setup", Icon::Label, "The tags are not read yet", act, Do::Tags).note("Reading them lists every level's tags"));
        }
        convert(app, &mut rows);
        let review = app.reviews.count(State::Pending);
        if review > 0 {
            let act = ("Review", "Opens the Review pane");
            rows.push(Row::new("start-review", Icon::Show, format!("{} to review", plural(review, "thing", "things")), act, Do::Review));
        }
        restarts(app, &mut rows);
        // The disc page says itself how far the reading is.
        Self { rows, running: if asks { Vec::new() } else { app.activity() } }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.running.is_empty()
    }

    pub(super) fn draw(self, cx: &mut Cx<'_, '_>, pen: &mut Pen) {
        let ui = cx.ui;
        let fonts = cx.studio.fonts;
        if !self.rows.is_empty() {
            pen.say(ui, &fonts, Words::Strong, "Needs you");
            pen.gap(space::WORD);
            let wants: Vec<Want<'_>> = self
                .rows
                .iter()
                .map(|r| Want { id: &r.id, icon: r.icon, words: &r.words, note: &r.note, act: (r.act.0, &r.act.1), other: r.other, off: r.off })
                .collect();
            let hit = pen.put(ui, |w| start::wants(ui, &wants, w));
            pen.gap(EDGE);
            if let Some((n, answer)) = hit
                && let Some(row) = self.rows.into_iter().nth(n)
            {
                run(cx, row.does, answer);
            }
        }
        if self.running.is_empty() {
            return;
        }
        pen.say(ui, &fonts, Words::Strong, "Running now");
        pen.gap(space::ICON);
        for task in &self.running {
            // Only a level on its way can be stopped from here.
            let stops = (task.key == "open").then_some("Stops opening it. What is open stays");
            let id = if stops.is_some() { "get-started-cancel-open" } else { task.key.as_str() };
            if pen.put(ui, |w| start::work(ui, id, &task.name, &task.amount.text(), task.amount.share(), stops, w)) {
                cx.app.cancel_load();
            }
            if !task.step.is_empty() {
                pen.tell(ui, Words::Dim, &task.step);
                pen.gap(space::WORD);
            }
        }
        let output = Button::new("start-output", "Show the output", "Opens the Output pane, with what each has said").tone(Tone::Link);
        if pen.put(ui, |_| output.show(ui)) {
            cx.show_pane("jobs");
        }
    }
}

/// Text a run that did not end left unsaved.
fn texts(app: &App, rows: &mut Vec<Row>) {
    let left = &app.string_drafts.recovered;
    let now = recents::now();
    for (n, text) in left.iter().enumerate() {
        rows.push(
            Row::new(
                format!("get-started-recover-{n}"),
                Icon::Text,
                format!("\u{201c}{}\u{201d} was not saved", short(&text.text)),
                ("Put back", format!("Makes it unsaved text again, in {}", whose(text))),
                Do::Text(Some(n)),
            )
            .note(format!("{}, {}, {}", text.key.id, text.key.map, recents::opened_ago(now, text.at)))
            .other("Discard", "Throws the text away"),
        );
    }
    if left.len() > 1 {
        let act = ("Put all back", "Makes each of them unsaved text again");
        rows.push(
            Row::new("get-started-recover-all", Icon::Text, format!("{} were not saved", plural(left.len(), "string", "strings")), act, Do::Text(None))
                .other("Discard all", "Throws them all away"),
        );
    }
}

fn whose(text: &Recovered) -> String {
    format!("{}, {}", package_label(&text.key.package), text.key.language)
}

/// The start of a text, on one line.
fn short(text: &str) -> String {
    const MOST: usize = 48;
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= MOST { line } else { format!("{}\u{2026}", line.chars().take(MOST - 1).collect::<String>()) }
}

/// What the last checks found wrong. A package's are among the
/// [`repairs`].
fn findings(app: &App, rows: &mut Vec<Row>) {
    let wrong: Vec<_> = app.problems.rows.iter().filter(|p| p.severity == Severity::Error && p.source != "package").collect();
    for (n, p) in wrong.iter().take(FINDINGS).enumerate() {
        let act = ("Show", "Opens the Problems pane, with everything that is wrong");
        rows.push(Row::new(format!("start-finding-{n}"), Level::Error.icon(), short(&p.message), act, Do::Findings).note(p.target.clone()));
    }
    if wrong.len() > FINDINGS {
        let more = format!("{} more wrong", plural(wrong.len() - FINDINGS, "thing", "things"));
        rows.push(Row::new("start-findings", Level::Error.icon(), more, ("Show", "Opens the Problems pane"), Do::Findings));
    }
}

fn repairs(app: &mut App, dialogs: bool, rows: &mut Vec<Row>) {
    let installing = app.content_progress().is_some();
    for (n, row) in app.home_attention().into_iter().enumerate() {
        let off = match &row.action {
            Repair::ChooseFolder if !dialogs => Some(games_page::NO_WINDOW),
            Repair::Retry(_) | Repair::Update(_) if installing => Some("Wait for the installation that is running"),
            _ => None,
        };
        let icon = if row.action.is_stale() { Level::Warning.icon() } else { Level::Error.icon() };
        let does = match &row.action {
            Repair::Imports { .. } => "Opens Imports on that level",
            Repair::Retry(_) => "Converts it again",
            Repair::Recheck(_) => "Looks at it again",
            Repair::Update(_) => "Converts what changed since",
            Repair::ChooseFolder => "Picks the folder your discs or maps are in",
            Repair::Package(_) => "Opens the package at what is wrong",
            Repair::Script(_) => "Opens the script at the line",
        };
        rows.push(Row::new(format!("home-attention-{n}"), icon, row.message, (row.action.label(), does), Do::Repair(row.action)).off(off));
    }
}

/// Games found in the disc folder that are not converted.
fn convert(app: &App, rows: &mut Vec<Row>) {
    let names: Vec<String> = app.conversion_sources().map(|s| app.source_display_name(s)).collect();
    if names.is_empty() {
        return;
    }
    let words = format!("{} can be brought in", plural(names.len(), "game", "games"));
    let act = ("Show", "Opens Games on them");
    rows.push(Row::new("home-conversions", Icon::Disc, words, act, Do::Convert).note(names.join(", ")));
}

fn restarts(app: &App, rows: &mut Vec<Row>) {
    for item in app.update.bar_items() {
        let (id, words, act) = match item.kind {
            Restart::Studio if app.update.studio_ready() => ("start-update", "A new ick is ready", "Restart"),
            Restart::Studio => ("start-update", "A setting waits for a restart", "Restart"),
            Restart::Game => ("start-update-game", "The game was built again since it started", "Restart it"),
        };
        rows.push(Row::new(id, Icon::Refresh, words, (act, item.tip), Do::Restart(item.kind)));
    }
}

fn run(cx: &mut Cx<'_, '_>, does: Do, answer: Answer) {
    let act = answer == Answer::Act;
    let done = match does {
        Do::Before if act => cx.app.reopen_before_safe_start(),
        Do::Before => {
            cx.app.forget_before_safe_start();
            Ok(())
        }
        Do::Text(Some(n)) => cx.app.settle_recovered(n, act),
        Do::Text(None) => cx.app.settle_all_recovered(act),
        Do::Findings => {
            cx.show_pane("problems");
            Ok(())
        }
        Do::Repair(Repair::ChooseFolder) => {
            games_page::choose_folder(cx.app);
            Ok(())
        }
        Do::Repair(repair) => {
            repair.run(cx.app);
            Ok(())
        }
        Do::Tags => {
            cx.app.frame.home_extract = true;
            Ok(())
        }
        Do::Convert => {
            let sources = cx.app.conversion_sources().map(source_id).collect();
            cx.studio.workspace.games.show_conversions(sources);
            cx.app.dispatch(Action::OpenPage("games".into()));
            Ok(())
        }
        Do::Review => {
            cx.show_pane("review");
            Ok(())
        }
        Do::Restart(Restart::Studio) => {
            cx.actions.push(Action::RestartStudio);
            Ok(())
        }
        Do::Restart(Restart::Game) => {
            cx.studio.restart_game();
            Ok(())
        }
    };
    if let Err(why) = done {
        cx.app.error(why);
    }
}
