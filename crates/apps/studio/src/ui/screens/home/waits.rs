//! What needs an answer, each with the one thing to do about it, what is
//! under way, and what is new.

use std::collections::BTreeMap;

use super::disc::Disc;
use super::parts::{BORDER, GAP, LINE};
use crate::api::checks::Severity;
use crate::app::activity::Task;
use crate::app::content_sources::source_id;
use crate::app::draft_journal::Recovered;
use crate::app::frame::{Drawer, plural};
use crate::app::home_attention::Repair;
use crate::app::patch_store::package_label;
use crate::app::review::State;
use crate::app::tags_side::{now, opened_ago, opened_on};
use crate::app::{Action, App};
use crate::theme;
use crate::ui::file_dialog::NO_WINDOW;
use crate::ui::guide::{self, NEWS, Seen};
use crate::ui::kit::button::{Button, Tone, open_web};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Column, Dock, Edge, Len, Pad};
use crate::ui::kit::start::{self, Answer, INSET, Running, RunningHit, Want};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{label, text, touch};
use crate::ui::kit::{feedback, words};
use crate::ui::screens::games;
use crate::ui::shell::Cx;
use crate::update::Restart;

/// How many findings are listed on their own, and how many rows before the
/// rest is asked for.
const FINDINGS: usize = 3;
const ROWS: usize = 5;

/// What is worth knowing before there is a disc.
const FACTS: [&str; 3] = ["Your disc stays on this computer.", "Nothing you change goes into it. Your work is in packages, which you can share.", "You need no account."];

/// How bad it is: the worst are listed first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Weight {
    Wrong,
    /// Something cannot be played or opened until it is done.
    Stops,
    Rest,
}

/// What an answer does.
enum Do {
    /// There is no disc: pick one.
    Disc,
    /// The session a safe start put aside: opened again, or dropped.
    Before,
    /// Text a run that did not end left: put back, or thrown away. `None`
    /// is all of it.
    Text(Option<usize>),
    Findings,
    Repair(Repair),
    /// A job that failed, and the last line it said.
    Job(u64, u64),
    /// Ask for the disc, to read its tags.
    Tags,
    Convert,
    Review,
    Restart(Restart),
}

struct Row {
    id: String,
    weight: Weight,
    icon: Icon,
    words: String,
    note: String,
    /// Why it matters, in a sentence.
    why: &'static str,
    act: (&'static str, String),
    other: Option<(&'static str, &'static str)>,
    off: Option<&'static str>,
    does: Do,
}

impl Row {
    fn new(id: impl Into<String>, weight: Weight, icon: Icon, words: impl Into<String>, act: (&'static str, impl Into<String>), does: Do) -> Self {
        Self { id: id.into(), weight, icon, words: words.into(), note: String::new(), why: "", act: (act.0, act.1.into()), other: None, off: None, does }
    }

    /// One line for the problem and one for the place. Keep the complete
    /// wording in the tooltip even for a long list of editions.
    fn show(&self, ui: &dear_imgui_rs::Ui, width: f32) -> Option<Answer> {
        let act = Button::new(&self.id, self.act.0, &self.act.1).tone(Tone::Link);
        let taken = if self.other.is_none() { act.natural(ui) + space::WORD } else { 0.0 };
        let room = Area::here(ui, [width, LINE]).pad(Pad {
            left: INSET + size::ICON + space::WORD,
            right: INSET + taken,
            ..Pad::default()
        }).width();
        let fit = |s: &str| words::fit(ui, s.lines().next().unwrap_or_default(), room);
        let words = fit(&self.words);
        let note = fit(&self.note);
        let why = if words != self.words || note != self.note {
            format!("{}\n{}\n{}", self.words, self.note, self.why)
        } else {
            self.why.to_owned()
        };
        Want {
            id: &self.id, icon: self.icon, words: &words, note: &note, why: &why,
            act: (self.act.0, &self.act.1), other: self.other, off: self.off,
        }.show(ui, width)
    }

    fn note(mut self, note: impl Into<String>) -> Self {
        self.note = note.into();
        self
    }

    fn why(mut self, why: &'static str) -> Self {
        self.why = why;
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
    /// There is no disc, and never was one.
    first: bool,
}

impl Waits {
    /// `asks` is the page asking for the disc: nothing beside it does too,
    /// but for a first run, which has nothing else to do.
    pub(super) fn read(app: &mut App, dialogs: bool, asks: bool, first: bool) -> Self {
        let mut rows = Vec::new();
        // The disc page says itself how far the reading is.
        let running = if asks { app.activity().into_iter().filter(|t| t.key != "disc").collect() } else { app.activity() };
        if first && app.workspace.extraction().is_none() {
            let act = ("Choose", "Picks a disc image or a map file");
            rows.push(
                Row::new("home-disc", Weight::Stops, Icon::Disc, "Your disc", act, Do::Disc)
                    .note("Nothing can be opened without it")
                    .why("The levels, the models and the sounds are read from it")
                    .off((!dialogs).then_some(NO_WINDOW)),
            );
        }
        if let Some(at) = app.before_safe_start() {
            let act = ("Reopen", "Puts what was open back, to carry on with");
            rows.push(
                Row::new("get-started-before-safe", Weight::Rest, Icon::Clock, "What was open before Start safe", act, Do::Before)
                    .note(opened_on(now(), at))
                    .why("It was put aside, and nothing of it is lost")
                    .other("Forget", "Drops it. No file is changed"),
            );
        }
        texts(app, &mut rows);
        findings(app, &mut rows);
        jobs(app, &mut rows);
        repairs(app, dialogs, &mut rows);
        if app.no_tag_library() && !asks {
            let act = ("Set up", "Asks for the disc and reads its tags, once");
            rows.push(
                Row::new("home-tags-setup", Weight::Stops, Icon::Label, "The tags are not read yet", act, Do::Tags)
                    .note("Reading them lists every level's tags")
                    .why("The Library and the search have nothing of the game until they are"),
            );
        }
        convert(app, &mut rows);
        let review = app.reviews.count(State::Pending);
        if review > 0 {
            let act = ("Review", "Opens History on what waits for you");
            rows.push(
                Row::new("start-review", Weight::Rest, Icon::Show, format!("{} to look over", plural(review, "thing", "things")), act, Do::Review)
                    .note("From the agent")
                    .why("They wait for your yes or no before they are used"),
            );
        }
        restarts(app, &mut rows);
        rows.sort_by_key(|r| r.weight);
        Self { rows, running, first }
    }

    /// The column. `all` is every row of the first section.
    pub(super) fn draw(self, cx: &mut Cx<'_, '_>, column: &mut Column<'_>, disc: &mut Disc, all: &mut bool) {
        let ui = cx.ui;
        let Self { rows, running, first } = self;
        if !rows.is_empty() {
            let count = if first && rows.len() == 1 { String::new() } else { rows.len().to_string() };
            column.put(|w| start::section_note(ui, "Needs you", &count, w));
            let shown = if *all { rows.len() } else { rows.len().min(ROWS) };
            let mut hit = None;
            for (n, r) in rows.iter().take(shown).enumerate() {
                if let Some(answer) = column.put(|w| r.show(ui, w)) {
                    hit = Some((n, answer));
                }
            }
            if rows.len() > ROWS {
                let words = if *all { "Fewer".to_owned() } else { format!("{} more", rows.len() - shown) };
                let does = if *all { "Shows only the first of them" } else { "Shows all that needs you" };
                *all ^= more(cx, column, "home-needs-more", &words, does);
            }
            if let Some((n, answer)) = hit
                && let Some(row) = rows.into_iter().nth(n)
            {
                run(cx, disc, row.does, answer);
            }
        }
        if !running.is_empty() {
            column.put(|w| start::section_note(ui, "Running now", &running.len().to_string(), w));
            for task in &running {
                let stops = task.cancel;
                let id = if task.key == "open" { "home-opening".to_owned() } else { format!("home-task-{}", task.key) };
                let part = Running { id: &id, words: &task.name, step: &task.step, amount: &task.amount.text(), done: task.amount.share(), stops };
                match running_row(ui, column, &part) {
                    Some(RunningHit::Show) => cx.app.show_work(task),
                    Some(RunningHit::Stop) => cx.app.cancel_work(task),
                    None => {}
                }
            }
        }
        if first {
            good_to_know(ui, column, &FACTS);
        }
        news(cx, column, first);
    }
}

/// A single status line has six points clear above its progress bar.
fn running_row(ui: &dear_imgui_rs::Ui, column: &mut Column<'_>, part: &Running<'_>) -> Option<RunningHit> {
    if part.stops.is_some() || !part.step.is_empty() {
        return column.put(|w| part.show(ui, w));
    }
    let status = space::EDGE + LINE + space::ICON + GAP;
    column.band(status + space::ICON + space::EDGE, |area| {
        let mut row = Dock::new(ui, area);
        let hit = row.top(status, |area| running_status(ui, area, part)).unwrap_or(false);
        let bar = row.cut(Edge::Top, Len::Is(space::ICON)).pad(Pad::sides(INSET, 0.0));
        let (min, max) = bar.corners();
        feedback::progress_at(ui, min, max, part.done, t::ACCENT);
        hit.then_some(RunningHit::Show)
    }).flatten()
}

fn running_status(ui: &dear_imgui_rs::Ui, area: Area, part: &Running<'_>) -> bool {
    let tip = Tip::new(part.words, "Opens Output at what it has said").note(part.amount);
    let on = touch(ui, &label(part.words, part.id), area.size(), &tip);
    let mut row = Dock::new(ui, area.pad(Pad { top: space::EDGE, ..Pad::sides(INSET, 0.0) }));
    let line = row.cut(Edge::Top, Len::Is(LINE));
    let mut line = Dock::new(ui, line);
    line.gap(space::WORD);
    let amount = line.cut(Edge::Right, Len::Is(ui.calc_text_size(part.amount)[0].ceil()));
    let words = line.rest();

    let dl = theme::paint();
    let ink = on.ease(t::TEXT, t::LINK, t::ACCENT_PRESS);
    let ([x, y], _) = words.corners();
    text(ui, &dl, x, y, words.height(), words.width(), ink, part.words);
    let ([x, y], _) = amount.corners();
    text(ui, &dl, x, y, amount.height(), amount.width(), t::DIM, part.amount);
    on.ring(ui, &dl, false);
    on.clicked
}

fn more(cx: &Cx<'_, '_>, column: &mut Column<'_>, id: &str, words: &str, does: &str) -> bool {
    let ui = cx.ui;
    column.inset(Pad::sides(INSET, space::ICON), |inner| {
        inner.put(|_| Button::new(id, words, does).tone(Tone::Link).show(ui))
    })
}

/// The things worth knowing before there is a disc.
fn good_to_know(ui: &dear_imgui_rs::Ui, column: &mut Column<'_>, facts: &[&str]) {
    column.put(|w| start::section_note(ui, "Good to know", "", w));
    column.inset(Pad { top: space::EDGE, ..Pad::sides(INSET, 0.0) }, |inner| {
        for fact in facts {
            for line in words::wrap_lines(ui, fact, inner.width()) {
                inner.band(LINE, |area| {
                    let ([x, y], _) = area.corners();
                    text(ui, &theme::paint(), x, y, LINE, area.width(), t::LABEL, &line);
                });
            }
            inner.space(space::WORD);
        }
    });
}

/// What this version has that the last had not.
fn news(cx: &mut Cx<'_, '_>, column: &mut Column<'_>, first: bool) {
    let ui = cx.ui;
    let every = Button::new("home-news-all", "All of it", "Opens every change made to ick, in your browser");
    if column.put(|w| start::section_link(ui, "What's new", &every, w)) {
        open_web(ui, guide::CHANGES);
    }
    let count = NEWS.len().min(if first { 4 } else { 5 });
    for new in &NEWS[..count] {
        let id = format!("home-news-{}", new.id);
        let act = match new.at {
            Seen::Shown(_) => ("Show me", "Opens it here"),
            Seen::Read(_) => ("Read", "Opens its page of the guide"),
        };
        let hit = column.put(|w| start::news(ui, &id, new.name, new.about, act, false, w));
        column.space(BORDER);
        if hit {
            cx.app.see_news(new.id);
            match new.at {
                Seen::Shown(id) => cx.studio.run_command(ui, cx.app, id, cx.actions),
                Seen::Read(page) => guide::show(cx.app, page),
            }
        }
    }
}

/// Text a run that did not end left unsaved.
fn texts(app: &App, rows: &mut Vec<Row>) {
    const WHY: &str = "ick stopped before you saved it, and kept what was typed";
    let left = &app.string_drafts.recovered;
    if left.len() > 1 {
        let act = ("Put all back", "Makes each of them unsaved text again");
        let words = format!("{} were not saved", plural(left.len(), "string", "strings"));
        rows.push(Row::new("get-started-recover-all", Weight::Rest, Icon::Text, words, act, Do::Text(None)).why(WHY).other("Discard all", "Throws them all away"));
    }
    for (n, text) in left.iter().enumerate() {
        rows.push(
            Row::new(
                format!("get-started-recover-{n}"),
                Weight::Rest,
                Icon::Text,
                format!("\u{201c}{}\u{201d} was not saved", short(&text.text)),
                ("Put back", format!("Makes it unsaved text again, in {}", whose(text))),
                Do::Text(Some(n)),
            )
            .note(format!("{}, {}, {}", text.key.id, text.key.map, opened_ago(now(), text.at)))
            .why(WHY)
            .other("Discard", "Throws the text away"),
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
    const WHY: &str = "The checks found it, and it will show in the game";
    let wrong: Vec<_> = app.problems.rows.iter().filter(|p| p.severity == Severity::Error && p.source != "package").collect();
    for (n, p) in wrong.iter().take(FINDINGS).enumerate() {
        let act = ("Show", "Opens the Problems pane, with everything that is wrong");
        rows.push(Row::new(format!("start-finding-{n}"), Weight::Wrong, Level::Error.icon(), p.message.clone(), act, Do::Findings).note(p.target.clone()).why(WHY));
    }
    if wrong.len() > FINDINGS {
        let more = format!("{} more wrong", plural(wrong.len() - FINDINGS, "thing", "things"));
        rows.push(Row::new("start-findings", Weight::Wrong, Level::Error.icon(), more, ("Show", "Opens the Problems pane"), Do::Findings).why(WHY));
    }
}

/// Work that ended before it was done, until it is started again.
fn jobs(app: &App, rows: &mut Vec<Row>) {
    for job in app.jobs.failed() {
        let act = ("Try again", "Starts it again, with what it was given");
        rows.push(
            Row::new(format!("home-job-{}", job.id), Weight::Wrong, Level::Error.icon(), format!("{} stopped", job.label), act, Do::Job(job.id, job.seq))
                .note(job.reason)
                .why("Shows what it said last, in Output"),
        );
    }
}

fn repairs(app: &mut App, dialogs: bool, rows: &mut Vec<Row>) {
    let installing = app.content_progress().is_some();
    for (n, row) in app.home_attention().into_iter().enumerate() {
        let off = match &row.action {
            Repair::ChooseFolder if !dialogs => Some(NO_WINDOW),
            Repair::Retry(_) | Repair::Update(_) if installing => Some("Wait for the one that is running"),
            _ => None,
        };
        let (weight, icon) = if row.action.is_stale() { (Weight::Stops, Icon::Refresh) } else { (Weight::Wrong, Level::Error.icon()) };
        let (does, why) = match &row.action {
            Repair::Imports { .. } => ("Opens Games on that level", "A part of the level is not as the game had it"),
            Repair::Retry(_) => ("Converts it again", "Its levels do not open until it is converted"),
            Repair::Recheck(_) => ("Looks at it again", "Its levels do not open until it reads"),
            Repair::Update(_) => ("Converts what changed since", "This version of ick converts it better. Its levels still open"),
            Repair::ChooseFolder => ("Picks the folder your discs or maps are in", "ick looks there for the games you have"),
            Repair::Package(_) => ("Opens the package at what is wrong", "The package does not play as it should until it is put right"),
            Repair::Script(_) => ("Opens the script at the line", "The game type does not start until it is put right"),
        };
        let (note, words) = row.message.split_once(": ").unwrap_or(("", &row.message));
        let words = words.chars().next().map_or_else(String::new, |c| format!("{}{}", c.to_uppercase(), &words[c.len_utf8()..]));
        rows.push(Row::new(format!("home-attention-{n}"), weight, icon, words, (row.action.label(), does), Do::Repair(row.action)).note(note).why(why).off(off));
    }
}

/// Games found in the disc folder that are not converted.
fn convert(app: &App, rows: &mut Vec<Row>) {
    let (total, names) = games_to_import(app.conversion_sources().map(|source| source.kind));
    if total == 0 {
        return;
    }
    let words = format!("{} can be brought in", plural(total, "game", "games"));
    let act = ("Show", "Opens Games on them");
    rows.push(
        Row::new("home-conversions", Weight::Rest, Icon::Disc, words, act, Do::Convert).note(names).why("Their levels open and play once they are converted"),
    );
}

fn games_to_import(kinds: impl IntoIterator<Item = cmd_import::Kind>) -> (usize, String) {
    use cmd_import::Kind::*;

    let mut names = BTreeMap::new();
    let mut total = 0;
    for kind in kinds {
        let name = match kind {
            Halo1Xbox => "Halo for Xbox",
            Halo1Pc => "Halo for Windows",
            Halo1Ce => "Halo Custom Edition",
            Halo2Xbox => "Halo 2 for Xbox",
            MapPack => "Halo 2 Map Pack",
            Halo2XboxDlc => "Halo 2 DLC",
            Halo2Vista => "Halo 2 for Windows",
            Halo3Xbox => "Halo 3 for Xbox 360",
            Halo3XboxDlc => "Halo 3 DLC",
        };
        *names.entry(name).or_insert(0) += 1;
        total += 1;
    }
    let names = names
        .into_iter()
        .map(|(name, copies)| if copies == 1 { name.to_owned() } else { format!("{name} ({copies} copies)") })
        .collect::<Vec<_>>()
        .join(", ");
    (total, names)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cmd_import::Kind::{Halo1Ce, Halo1Pc, Halo2Xbox, MapPack};

    #[test]
    fn games_to_import_use_plain_edition_names_and_count_copies() {
        let (total, names) = games_to_import([Halo1Ce, Halo1Pc, Halo1Ce, Halo2Xbox, MapPack]);
        assert_eq!(total, 5);
        assert_eq!(names, "Halo 2 Map Pack, Halo 2 for Xbox, Halo Custom Edition (2 copies), Halo for Windows");
    }
}

fn restarts(app: &App, rows: &mut Vec<Row>) {
    for item in app.update.bar_items() {
        let (id, words, act, why) = match item.kind {
            Restart::Studio if app.update.studio_ready() => ("start-update", "A new ick is ready", "Restart", "It starts when you say, and opens what is open now"),
            Restart::Studio => ("start-update", "A setting waits for a restart", "Restart", "It is used from the next start on"),
            Restart::Game => ("start-update-game", "The game was built again since it started", "Restart it", "The one that runs is still the old one"),
        };
        rows.push(Row::new(id, Weight::Rest, Level::Info.icon(), words, (act, item.tip), Do::Restart(item.kind)).note("Restarts when you say").why(why));
    }
}

/// A press on the words goes to where it is put right. Where that is the
/// answer itself, it is the answer.
fn run(cx: &mut Cx<'_, '_>, disc: &mut Disc, does: Do, answer: Answer) {
    let go = answer == Answer::Go;
    let act = answer != Answer::Other;
    let done = match does {
        Do::Disc => {
            disc.choose(cx, false, true);
            Ok(())
        }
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
        Do::Job(id, seq) if go => {
            cx.app.jobs.reveal = Some((id, seq));
            cx.app.frame.drawer = Some(Drawer::Jobs);
            Ok(())
        }
        Do::Job(id, _) => cx.app.job_again(id).map(drop),
        Do::Repair(Repair::ChooseFolder) => {
            games::choose_folder(cx.app);
            Ok(())
        }
        Do::Repair(Repair::Retry(id) | Repair::Update(id)) if go => {
            Repair::Recheck(id).run(cx.app);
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
            let first = cx.app.conversion_sources().next().map(source_id);
            if let Some(first) = first {
                cx.app.games_show(&first);
            }
            Ok(())
        }
        Do::Review => {
            cx.app.open_review_history();
            cx.app.past.page.filter.review = Some(State::Pending);
            Ok(())
        }
        // Nothing starts over from a press on its words.
        Do::Restart(Restart::Studio) if go => {
            cx.studio.run_command(cx.ui, cx.app, "about", cx.actions);
            Ok(())
        }
        Do::Restart(Restart::Game) if go => {
            cx.show_pane("jobs");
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
