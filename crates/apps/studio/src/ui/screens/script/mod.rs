//! A level's scripts (docs/apps/studio/design/scripts.md): the list of its
//! scripts and globals at the left, the text of the one picked, typed in
//! where it stands, what it refers to and the game's functions at the
//! right, and what is wrong with it, the running game's answers and the
//! level's recordings along the foot.

#[cfg(feature = "native")]
mod ask;
mod builtins;
mod calls;
#[cfg(feature = "native")]
mod live;
mod running;
mod foot;
mod list;
mod new;
mod recordings;
mod side;
mod text;

use crate::app::art_reads::is_reading;
use crate::app::script_edit::{Outcome, Refusal};
use crate::app::scripts::nav::code::Analysis;
use crate::app::scripts::nav::{self, Asked, Draft, Goes, History, Key as DraftKey};
use crate::app::scripts::{Entry, Loaded};
use crate::app::shell::Page;
use crate::app::{Action, App, ScriptAction, rules_edit};
use crate::ui::interact;
use crate::ui::kit::{bar, form};
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Pad};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const SCRIPT_MENU: &str = "##script-commands";
/// The editors Open in names: its row, what it says, and the program.
#[cfg(feature = "native")]
const EDITORS: [(&str, &str, &str); 2] = [("script-in-code", "VS Code", "code"), ("script-in-zed", "Zed", "zed")];
/// What the browser has for an editor on the computer: a file each way.
#[cfg(not(feature = "native"))]
const BY_FILE: [(&str, &str, &str, ScriptAction); 2] = [
    ("script-download", "Download them", "Every script and global as one file, for an editor of your own", ScriptAction::Download),
    ("script-bring", "Bring a file back", "Compiles what the file changes, or adds, into the level as one step to undo", ScriptAction::BringBack),
];
const OPENS_IN: &str = if cfg!(feature = "native") {
    "Writes every script to a file and opens it in an outside editor. What is saved there comes back here"
} else {
    "Every script as a file for an editor of your own, and back"
};
#[cfg(not(feature = "native"))]
const NO_ASSISTANT: &str = "Not in the browser: the assistant is a program on the computer";
const SAVES: &str = if cfg!(feature = "native") {
    "Compiles it into the level as one step to undo. Saving the level writes it to its file"
} else {
    "Compiles it into the level as one step to undo. File > Save into the package keeps the level with it"
};

/// Something wrong with the text shown.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Wrong {
    /// `error`, `warning`.
    severity: &'static str,
    words: String,
    /// Its line, the first being 0.
    line: usize,
    column: usize,
    /// Its bytes in the text.
    from: usize,
    to: usize,
}

impl Wrong {
    fn level(&self) -> Level {
        match self.severity {
            "error" => Level::Error,
            "warning" => Level::Warning,
            _ => Level::Info,
        }
    }

    /// `12:5`.
    fn place(&self) -> String {
        format!("{}:{}", self.line + 1, self.column + 1)
    }
}

/// What is wrong with `d`: what the compiler said of the text as it is,
/// else the language as it is typed, with the names in the level's own
/// text that go nowhere.
fn found(app: &App, l: &Loaded, e: &Entry, d: &Draft, read: &Analysis) -> Vec<Wrong> {
    if let Some(Outcome::Failed(Refusal::Problems(messages))) = said_of(app, d) {
        return messages
            .iter()
            .map(|m| {
                let from = nav::offset(&d.text, m.line, m.column);
                let to = from + m.end.saturating_sub(m.start);
                let (line, column) = (m.line.saturating_sub(1) as usize, m.column.saturating_sub(1) as usize);
                Wrong { severity: "error", words: m.text.clone(), line, column, from, to }
            })
            .collect();
    }
    let mut out: Vec<Wrong> = read
        .problems
        .iter()
        .map(|p| Wrong {
            severity: p.severity,
            words: p.message.clone(),
            line: p.line.saturating_sub(1) as usize,
            column: p.column.saturating_sub(1) as usize,
            from: p.start,
            to: p.end,
        })
        .collect();
    if !d.changed() {
        let nowhere = e.links.iter().filter_map(|k| Some((k, l.resolve(k, app.session.scenario()).err()?)));
        out.extend(nowhere.map(|(k, why)| {
            let at = rules_edit::position_at(&d.text, k.start);
            let (line, column) = (at.line as usize, at.character as usize);
            Wrong { severity: "warning", words: format!("It goes nowhere: {why}"), line, column, from: k.start, to: k.end }
        }));
        out.sort_by_key(|w| w.from);
    }
    #[cfg(feature = "native")]
    out.extend(stopped(app, l, e, d));
    out
}

/// Where the running game stopped this script, in the text as it is typed.
/// A line that was typed over since has none: the game has the old one.
#[cfg(feature = "native")]
fn stopped(app: &App, l: &Loaded, e: &Entry, d: &Draft) -> Vec<Wrong> {
    let key = DraftKey::of(&l.map, e);
    if key.global {
        return Vec::new();
    }
    let runs = app.scripts.swap.text_of(&key).unwrap_or(&e.source.source);
    app.game_stops_in(&e.source.name).into_iter().filter_map(|(at, why)| {
        let (range, _) = script_steps::token_place(runs, at.token)?;
        let from = script_steps::moved(runs, &d.text, range.start)?;
        let to = from + range.len();
        (d.text.get(from..to)? == &runs[range]).then(|| {
            let at = rules_edit::position_at(&d.text, from);
            let (line, column) = (at.line as usize, at.character as usize);
            Wrong { severity: "error", words: format!("The game stopped here: {why}"), line, column, from, to }
        })
    }).collect()
}

/// What the last compile did, when it was asked of `d` as it is now.
fn said_of<'a>(app: &'a App, d: &Draft) -> Option<&'a Outcome> {
    d.asked.filter(|a| a.revision == d.revision && a.compile == app.scripts.compiles)?;
    app.scripts.compile.as_ref()
}

/// The definition shown and its text, for `f`.
fn shown<R>(app: &App, f: impl FnOnce(&Loaded, &Entry, &mut Draft) -> R) -> Option<R> {
    let l = app.scripts_loaded().ok()?;
    let e = l.entry(app.scripts.selected?)?;
    let mut drafts = app.scripts.drafts.borrow_mut();
    let d = drafts.get_mut(&DraftKey::of(&l.map, e))?;
    Some(f(l, e, d))
}

/// What the text shown is sent to do.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Send {
    Check,
    Save,
    #[cfg(feature = "native")]
    Test,
}

fn send(app: &App, actions: &mut Vec<Action>, what: Send) {
    shown(app, |_, _, d| {
        let source = d.text.clone();
        d.asked = Some(Asked { compile: app.scripts.compiles + 1, revision: d.revision, apply: what != Send::Check });
        actions.push(Action::Script(match what {
            #[cfg(feature = "native")]
            Send::Test => ScriptAction::ApplyToTest { source },
            _ => ScriptAction::Compile { source, apply: what == Send::Save },
        }));
    });
}

/// How many definitions of the level have changes that are not in it.
fn unsaved(app: &App) -> usize {
    let Ok(l) = app.scripts_loaded() else { return 0 };
    app.scripts.drafts.borrow().iter().filter(|(k, d)| k.map == l.map && d.changed()).count()
}

/// Whether the level's scripts read, and if it has any.
fn has_any(app: &App) -> Result<bool, String> {
    app.scripts_loaded().map(|l| !l.entries.is_empty())
}

/// The definition `item` and its text, for `f`.
fn of_item<R>(app: &App, item: Item, f: impl FnOnce(&Loaded, &Entry, &mut Draft) -> R) -> Option<R> {
    let l = app.scripts_loaded().ok()?;
    let e = l.entry(item)?;
    let mut drafts = app.scripts.drafts.borrow_mut();
    let d = drafts.get_mut(&DraftKey::of(&l.map, e))?;
    Some(f(l, e, d))
}

#[derive(Default)]
pub(super) struct Scripts {
    list: list::List,
    /// The text at the left, and the one at the right while the page is
    /// split.
    texts: [text::Text; 2],
    /// The script picked is in the right half.
    right: bool,
    /// What the other half shows while the page is split.
    other: Option<Item>,
    /// The script as steps rather than text.
    steps: bool,
    events: events::Events,
    finder: find::Finder,
    uses: find::Uses,
    rename: rename::Rename,
    /// The insert list was asked for in the menu.
    insert: bool,
    /// Where to go in a definition once it is in front.
    land: Option<(Item, Range<usize>)>,
    marks: marks::Marks,
    help: help::Help,
    things: level::Things,
    about: side::About,
    calls: calls::Calls,
    running: running::Running,
    builtins: builtins::Builtins,
    game: foot::Game,
    recordings: recordings::Recordings,
    #[cfg(feature = "native")]
    ask: ask::Ask,
    /// The stop last gone to.
    #[cfg(feature = "native")]
    held: Option<crate::app::script_live::At>,
    new: new::New,
    history: History,
    /// The definition the history, the question and the problems are of.
    of: Option<DraftKey>,
    wrong: Vec<Wrong>,
    /// The last compile whose answer was shown.
    told: u64,
}

impl Scripts {
    fn text(&self) -> &text::Text {
        &self.texts[usize::from(self.right)]
    }

    /// Shows `item` with `range` of its text selected.
    fn go(&mut self, app: &App, actions: &mut Vec<Action>, item: Item, range: Range<usize>) {
        self.land = Some((item, range));
        if app.scripts.selected != Some(item) {
            actions.push(Action::Script(ScriptAction::Select(item)));
        }
    }

    /// Brings the texts up to the level's, and the rest up to the
    /// definition picked. Keep the text of the picked definition and any
    /// drafts with edits or source undo history.
    fn keep(&mut self, app: &App, l: &Loaded) {
        let on = app.scripts.selected.and_then(|i| l.entry(i));
        let key = on.map(|e| DraftKey::of(&l.map, e));
        if self.of.as_ref().map(|k| &k.map) != key.as_ref().map(|k| &k.map) {
            self.history.clear();
            self.other = None;
        }
        self.history.note(on.map(|e| e.source.item));
        if self.of != key {
            if self.other.is_some() && self.other == on.map(|e| e.source.item) {
                // The other half shows it: that one is worked in, and what
                // was in front stays beside it.
                let was = self.of.as_ref().and_then(|k| l.entries.iter().find(|e| DraftKey::of(&l.map, e) == *k));
                self.other = was.map(|e| e.source.item);
                self.right = !self.right;
            }
            self.list.follow = on.map(|e| e.source.item);
            self.of.clone_from(&key);
            self.wrong.clear();
            #[cfg(feature = "native")]
            self.ask.clear();
        }
        let beside = self.other.and_then(|i| l.entry(i));
        if beside.is_none() {
            (self.other, self.right) = (None, false);
        }
        let other = beside.map(|e| DraftKey::of(&l.map, e));
        let mut drafts = app.scripts.drafts.borrow_mut();
        drafts.retain(|k, d| k.map != l.map || d.changed() || Some(k) == key.as_ref() || Some(k) == other.as_ref()
            || d.code_editor.buffer.can_undo() || d.code_editor.buffer.can_redo());
        for (key, d) in drafts.iter_mut().filter(|(k, _)| k.map == l.map) {
            let Some(e) = l.entries.iter().find(|e| DraftKey::of(&l.map, e) == *key) else { continue };
            let saved = app.script_draft_saved(d);
            if saved || e.source.source != d.base {
                d.follow(&e.source.source, saved);
            }
        }
        if let (Some(e), Some(key)) = (beside, other) {
            drafts.entry(key).or_insert_with(|| Draft::new(&e.source.source));
        }
        if let (Some(e), Some(key)) = (on, key) {
            let d = drafts.entry(key).or_insert_with(|| Draft::new(&e.source.source));
            if let Some((_, line)) = self.list.line.take_if(|(item, _)| *item == e.source.item) {
                d.caret.at = nav::offset(&d.text, line as u32 + 1, 1);
                d.caret.reveal = true;
            }
            if let Some((_, range)) = self.land.take_if(|(item, _)| *item == e.source.item) {
                d.select(range.start, range.end);
            }
        }
    }

    /// The page with no text to show. Whether it has none.
    fn nothing(&mut self, cx: &mut Cx<'_, '_>) -> bool {
        let (ui, room) = (cx.ui, cx.room);
        match has_any(cx.app) {
            Err(why) if is_reading(&why) => {
                feedback::empty(ui, "scripts-reading", Icon::Script, "Reading the level's scripts", "", None, room);
                true
            }
            Err(why) => {
                let hint = why.split_inclusive(". ").next().unwrap_or(&why).trim_end();
                let mut dock = Dock::new(ui, Area::here(ui, room));
                let details = (hint.len() < why.trim_end().len()).then(|| {
                    use crate::ui::kit::layout::{Edge, Len};
                    dock.cut(Edge::Bottom, Len::Is(3.0 * size::BAND))
                });
                let act = ("Look again", "Reads the level's scripts again");
                if dock.fill(|area| feedback::empty(ui, "scripts-unread", Icon::Warning, "The level's scripts could not be read", hint, Some(act), area.size())).unwrap_or(false) {
                    cx.actions.push(Action::Script(ScriptAction::Reread));
                }
                if let Some(details) = details {
                    details.pad(Pad::sides(space::EDGE, 0.0)).scroll(ui, "##script-read-detail", |col| {
                        col.put(|w| feedback::explain(ui, Level::Info, why[hint.len()..].trim_start(), w));
                    });
                }
                true
            }
            Ok(false) => {
                let hint = "Its game type and what is placed in it are all that runs";
                let act = ("New script", "Starts a script, or a value scripts share");
                if feedback::empty(ui, "scripts-none", Icon::Script, "This level has no scripts", hint, Some(act), room) {
                    self.new.open();
                }
                true
            }
            Ok(true) => false,
        }

    }

    /// Goes to the line a script is newly held on.
    #[cfg(feature = "native")]
    fn follow_stop(&mut self, cx: &mut Cx<'_, '_>) {
        let at = cx.app.scripts.live.threads.iter().find(|t| t.held).and_then(|t| t.at.clone());
        if self.held == at {
            return;
        }
        self.held.clone_from(&at);
        let Some(at) = at else { return };
        cx.show_pane("running");
        if let Some((item, byte)) = marks::place(cx.app, &at).and_then(|at| Some((at.item, at.byte?))) {
            self.go(cx.app, cx.actions, item, byte..byte);
        }
    }

    /// The name over a half of the split page, and what closes it.
    fn half_head(&mut self, cx: &mut Cx<'_, '_>, side: usize, item: Item, width: f32) {
        let ui = cx.ui;
        let Some((name, changed)) = of_item(cx.app, item, |_, e, d| (e.source.name.clone(), d.changed())) else { return };
        let id = format!("script-half-{side}");
        bar::pane_bar(ui, &format!("{id}-bar"), width, size::TOOL, |end, _| match end {
            bar::End::Left => {
                bar::word(ui, &name);
                if changed {
                    bar::next(ui);
                    bar::said(ui, "Edited");
                }
            }
            bar::End::Right => {
                if Tool::new(&format!("{id}-close"), Icon::Close, "Close this half", "Shows the other one alone").show(ui) {
                    let front = side == usize::from(self.right);
                    if let Some(other) = self.other.take().filter(|_| front) {
                        cx.actions.push(Action::Script(ScriptAction::Select(other)));
                    }
                    if side == 0 {
                        self.texts.swap(0, 1);
                    }
                    self.right = false;
                }
            }
        });
    }

    /// One text of the page, or its steps over it.
    fn half(&mut self, cx: &mut Cx<'_, '_>, area: Area, side: usize, item: Item, lines: &[LineMark]) -> Option<text::Said> {
        let (ui, fonts, focused) = (cx.ui, cx.studio.fonts(), cx.focused);
        let front = side == usize::from(self.right);
        let split = self.other.is_some();
        area.draw(ui, |area| {
            let _id = (side == 1).then(|| ui.push_id("script-right"));
            let mut dock = Dock::new(ui, area);
            if split {
                dock.top(size::PANE_TOOLS, |area| self.half_head(cx, side, item, area.width()));
            }
            let app = &*cx.app;
            let Self { texts, events, finder, steps, .. } = self;
            of_item(app, item, |l, e, d| {
                let key = DraftKey::of(&l.map, e);
                if d.conflict {
                    dock.top(size::PANE_TOOLS, |area| text::conflict_band(ui, area, e, d));
                }
                if *steps && front && !key.global {
                    let above = dock.cut(Edge::Top, Len::Part { share: 0.64, least: size::SCREEN_STRIP[0], most: f32::MAX });
                    let said = above.draw(ui, |area| events.draw(ui, app, (l, e), d, focused, area)).unwrap_or_default();
                    if let Some(range) = said.show {
                        d.look(range.start);
                    }
                    dock.top(size::PANE_TOOLS, |area| bar::pane_header(ui, area.width(), || bar::word(ui, "The same step as text")));
                }
                let extra = text::Extra { lines: if front { lines } else { &[] }, finds: finder.ranges(&key) };
                dock.fill(|area| texts[side].draw(ui, app, &fonts, (l, e), d, extra, area.height())).unwrap_or_default()
            })
        })
        .flatten()
    }

    /// What was asked in the text in front.
    fn answer(&mut self, cx: &mut Cx<'_, '_>, item: Item, said: text::Said) {
        self.wrong = said.wrong;
        if said.check {
            send(cx.app, cx.actions, Send::Check);
        }
        if let Some(target) = said.target {
            cx.actions.push(Action::Script(ScriptAction::OpenName(target)));
        }
        if let Some(to) = said.goes {
            cx.actions.push(Action::Script(match to {
                Goes::Link(link) => ScriptAction::Follow { item, link },
                Goes::Item(item) => ScriptAction::Select(item),
            }));
        }
        if said.find.is_some() {
            let words = of_item(cx.app, item, |_, _, d| d.text.get(d.code_editor.buffer.primary().range()).map(str::to_owned)).flatten();
            self.finder.begin(&words.unwrap_or_default());
        }
        if let Some(at) = said.rename {
            let under = self.text().under().cloned().unwrap_or_default();
            match self.rename.begin(cx.app, &under, at) {
                Ok(()) => {}
                Err(rename::Not::Replaced(name)) => {
                    cx.app.info(format!("A script or global takes its new name with Replace all: {name} is in the finder"));
                    self.finder.whole(&name);
                }
                Err(rename::Not::Never(why)) => cx.app.info(why.to_owned()),
            }
        }
        #[cfg(feature = "native")]
        if let Some(Err(why)) = said.stop.map(|line| cx.app.script_stop(line)) {
            cx.app.info(why.to_owned());
        }
        if let Some(words) = said.notice {
            cx.app.info(words);
        }
    }

    /// How the text stands with the level and the running game, and what
    /// takes it there.
    fn strip(&mut self, cx: &mut Cx<'_, '_>, width: f32) {
        let ui = cx.ui;
        let changed = shown(cx.app, |_, _, d| d.changed()) == Some(true);
        #[cfg(feature = "native")]
        let (plays, line) = (run::plays(cx.app), run::line(cx.app));
        #[cfg(not(feature = "native"))]
        let (plays, line) = (false, None);
        let (level, words) = line.unwrap_or_else(|| {
            let words = if changed { "Edited. It is not in the level until you compile it" } else { "As the level has it" };
            (Level::Info, words.to_owned())
        });
        let save = changed.then(|| Button::new("script-save", "Compile into level", SAVES).tone(Tone::Primary).beside_field());
        let mut wide = save.map_or(0.0, |b| b.natural(ui));
        #[cfg(feature = "native")]
        if plays {
            wide += run::updates_width(ui) + if save.is_some() { bar::gap_width() } else { 0.0 };
        }
        bar::pane_bar(ui, "script-strip", width, wide, |end, _| match end {
            bar::End::Left => feedback::state(ui, "script-state", Some(level), &Tip::new(&words, "How the script stands with the level and the running game")),
            bar::End::Right => {
                #[cfg(feature = "native")]
                if plays {
                    run::updates(ui, cx.app, cx.actions);
                    if save.is_some() {
                        bar::gap(ui);
                    }
                }
                if let Some(save) = save
                    && bar::centred(ui, size::FIELD, || save.show(ui))
                {
                    send(cx.app, cx.actions, Send::Save);
                }
            }
        });
        let _ = plays;
    }

    /// `1 mistake`, `Checked`, `1 gap to fill`: the words and how bad it is.
    fn verdict(&self, app: &App) -> (String, Level) {
        let of = |n: usize, one: &str, more: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {more}") };
        let gaps = if self.steps { shown(app, |_, _, d| script_steps::gaps(&d.text).len()).unwrap_or(0) } else { 0 };
        let mistakes = self.wrong.iter().filter(|w| w.severity == "error").count();
        if gaps > 0 {
            return (of(gaps, "gap to fill", "gaps to fill"), Level::Warning);
        }
        match (mistakes, self.wrong.len()) {
            (0, 0) => match shown(app, |_, _, d| said_of(app, d)).flatten() {
                Some(Outcome::Done(_)) => ("Checked".to_owned(), Level::Done),
                Some(Outcome::Failed(_)) => ("Check failed".to_owned(), Level::Error),
                None => ("No mistakes".to_owned(), Level::Info),
            },
            (0, n) => (of(n, "warning", "warnings"), Level::Warning),
            (n, _) => (of(n, "mistake", "mistakes"), Level::Error),
        }
    }

    /// The commands that are not needed all the time.
    fn commands(&mut self, cx: &mut Cx<'_, '_>, changed: Option<bool>) {
        let ui = cx.ui;
        let unread = has_any(cx.app).is_err().then_some("The level's scripts could not be read");
        let none = changed.is_none().then_some("Pick a script first");
        if Tool::new("script-actions", Icon::More, "Script commands", "Check, revert, insert, add a script and the rest").show(ui) {
            menu::open_below(ui, SCRIPT_MENU, false);
        }
        self.texts[usize::from(self.right)].insert(ui, cx.app, std::mem::take(&mut self.insert));
        let mut ask = false;
        if let Some(_menu) = menu::popup(ui, SCRIPT_MENU) {
            if MenuRow::from_label("Check##script-check").icon(Icon::Done).key(Bound::Own("Cmd+Return"))
                .does("Asks the compiler what is wrong with it, and what saving it would take").off(none).show(ui)
            {
                send(cx.app, cx.actions, Send::Check);
            }
            let same = none.or((changed == Some(false)).then_some("It is as the level has it"));
            if MenuRow::from_label("Revert##script-revert").icon(Icon::Undo)
                .does("Lets its changes go and puts the level's text back").off(same).show(ui)
            {
                shown(cx.app, |_, e, d| d.take_map(&e.source.source));
            }
            if MenuRow::from_label("Insert…##script-insert").icon(Icon::Insert)
                .does("Finds a function, a script or a name and puts it in at the cursor").off(none).show(ui)
            {
                self.insert = true;
            }
            #[cfg(feature = "native")]
            {
                let off = none.or(cx.app.can_apply_script_to_test().err());
                if MenuRow::from_label("Put in test##script-test").icon(Icon::Play)
                    .does("Saves it to the level and loads the level again in the running test").off(off).show(ui)
                {
                    send(cx.app, cx.actions, Send::Test);
                }
                run::threads_row(ui, cx);
            }
            if MenuRow::from_label("Add script…##script-new").icon(Icon::Add)
                .does("Starts a script, or a value scripts share").off(unread).show(ui)
            {
                self.new.open();
            }
            if MenuRow::from_label("Back##script-back").icon(Icon::Back).does("Shows the one before this")
                .off(self.history.last().is_none().then_some("This is the first one")).show(ui)
                && let Some(item) = self.history.back()
            {
                cx.actions.push(Action::Script(ScriptAction::Select(item)));
            }
            #[cfg(feature = "native")]
            for (id, words, program) in EDITORS {
                if MenuRow::new(id, words).icon(Icon::Open).does(OPENS_IN).off(unread).show(ui) {
                    cx.actions.push(Action::Script(ScriptAction::OpenInEditor(Some(program))));
                }
            }
            #[cfg(not(feature = "native"))]
            for (id, words, does, act) in BY_FILE {
                if MenuRow::new(id, words).icon(Icon::Open).does(does).off(unread).show(ui) {
                    cx.actions.push(Action::Script(act));
                }
            }
            let assistant = MenuRow::from_label("Ask AI…##script-ai").icon(Icon::Chat)
                .does("Asks the assistant to change it, on your own Claude or Codex account");
            #[cfg(not(feature = "native"))]
            let none = none.or(Some(NO_ASSISTANT));
            ask = assistant.off(none).show(ui);
        }
        #[cfg(feature = "native")]
        self.ask.show(ui, cx.app, cx.actions, ask);
        #[cfg(not(feature = "native"))]
        let _ = ask;
    }

    /// The left of the bar: how the script is shown, which it is, and the
    /// steps of a running game.
    fn views(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let named = shown(cx.app, |_, e, d| (e.source.item, e.source.name.clone(), d.changed()));
        let off = match &named {
            Some((Item::Script(_), ..)) => None,
            Some(_) => Some("A global has no steps"),
            None => Some("Pick a script first"),
        };
        let on = usize::from(self.steps && off.is_none());
        if let Some(n) = tabs::segmented_all(ui, &["Text", "Events"], &VIEWS_DO, &[None, off], "script-view", on) {
            self.steps = n == 1;
        }
        if let Some((item, name, changed)) = named {
            bar::gap(ui);
            if Button::new("script-name", &name, "Finds another script in the list").icon(list::icon(item)).show(ui) {
                self.list.reveal(item);
                self.list.search();
                cx.show_pane("scripts");
            }
            if changed {
                bar::next(ui);
                bar::said(ui, "Edited");
            }
        }
        #[cfg(feature = "native")]
        if run::plays(cx.app) {
            bar::gap(ui);
            run::steps(ui, cx.app);
        }
    }
}

const VIEWS_DO: [&str; 2] = [
    "The script as it is written",
    "When it starts, what it waits for and what it does, to change without writing",
];

impl Screen for Scripts {
    fn id(&self) -> &'static str {
        "scripts"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Scripts
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        cx.app.sync_scripts();
        let mut live = std::mem::take(&mut cx.app.scripts.live);
        live.update(cx.app);
        cx.app.scripts.live = live;
        if self.nothing(cx) {
            return;
        }
        let (ui, room) = (cx.ui, cx.room);
        interact::panel(ui, interact::Panel::Scripts);
        interact::offer_keys(ui, crate::app::shortcuts::Context::LevelScripts, |_, run| matches!(run, crate::app::shortcuts::Run::Panel));
        #[cfg(feature = "native")]
        {
            run::keys(ui, cx.app);
            self.follow_stop(cx);
        }
        if let Ok(l) = cx.app.scripts_loaded() {
            self.keep(cx.app, l);
        }
        let Some((item, key)) = shown(cx.app, |l, e, _| (e.source.item, DraftKey::of(&l.map, e))) else {
            feedback::empty(ui, "scripts-unpicked", Icon::Script, "No script is shown", "Pick one in the list", None, room);
            return;
        };
        let lines = self.marks.of(cx.app);
        let mut dock = Dock::new(ui, Area::here(ui, room));
        if self.finder.open {
            let ask = dock.top(size::PANE_TOOLS, |area| self.finder.draw(ui, cx.app, Some(&key), area.width())).flatten();
            match ask {
                Some(find::Ask::Go(place)) => self.go(cx.app, cx.actions, place.item, place.at.range),
                Some(find::Ask::Replace(edits)) => find::put(cx.app, edits),
                None => {}
            }
        }
        dock.bottom(size::PANE_TOOLS, |area| self.strip(cx, area.width()));
        let rest = dock.rest();
        let front = usize::from(self.right);
        let halves = match self.other {
            None => vec![(rest, item)],
            Some(other) => {
                let half = Len::Rest { weight: 1.0, least: 0.0 };
                let items = if self.right { [other, item] } else { [item, other] };
                rest.columns(&[half, half], space::ICON).into_iter().zip(items).collect()
            }
        };
        let mut said = None;
        for (side, (area, item)) in halves.into_iter().enumerate() {
            let here = self.half(cx, area, side, item, &lines);
            if side == front {
                said = here;
            } else if here.is_some_and(|said| said.focused) {
                // The keyboard went to the other half: it is worked in.
                cx.actions.push(Action::Script(ScriptAction::Select(item)));
            }
        }
        if let Some(said) = said {
            self.answer(cx, item, said);
        }
        self.rename.draw(cx);
        let Self { uses, texts, right, .. } = self;
        uses.follow(cx.app, texts[usize::from(*right)].under());
        // The answer to a check, or why a save failed, comes to the front.
        let app = &*cx.app;
        let answer = shown(app, |_, _, d| said_of(app, d)).flatten();
        if let Some(answer) = answer.filter(|_| self.told != app.scripts.compiles) {
            self.told = app.scripts.compiles;
            if !matches!(answer, Outcome::Done(r) if r.applied) {
                cx.show_pane("problems");
            }
        }
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let any = has_any(app);
        let mut all = Vec::new();
        if any == Ok(true) {
            all.push(Pane::new("scripts", "Scripts", Icon::Script, Place::Left));
            all.push(Pane::new("help", "Help", Icon::Help, Place::Right));
            all.push(Pane::new("running", "Running", Icon::Play, Place::Right));
            all.push(Pane::new("level", "Level", Icon::Level, Place::Right));
            all.push(Pane::new("about", "Properties", Icon::Info, Place::Right));
        }
        if any.is_ok() {
            all.push(Pane::new("builtins", "Functions", Icon::List, Place::Right));
        }
        if any == Ok(true) {
            all.push(Pane::new("problems", "Problems", Icon::Warning, Place::Foot).size(size::SCREEN_STRIP[1]));
            all.push(Pane::new("uses", "Uses", Icon::Search, Place::Foot));
            all.push(Pane::new("calls", "Calls", Icon::Link, Place::Foot));
        }
        if any.is_ok() {
            all.push(Pane::new("game", "Expression", Icon::Console, Place::Foot));
        }
        if app.recordings_loaded().is_ok_and(|rows| !rows.is_empty()) {
            all.push(Pane::new("recordings", "Recordings", Icon::Record, Place::Foot));
        }
        #[cfg(feature = "native")]
        if foot::copy(app).is_some() {
            all.push(Pane::new("copy", "Working copy", Icon::Open, Place::Foot));
        }
        all
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some("scripts"),
            Place::Right => Some("help"),
            Place::Foot => Some("problems"),
            _ => None,
        }
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        let some = |n: usize| (n > 0).then(|| n.to_string());
        match id {
            "scripts" => some(unsaved(app)).map(|n| format!("{n} to save")),
            "problems" => some(self.wrong.len()),
            "uses" => some(self.uses.count()),
            "recordings" => app.recordings_loaded().ok().and_then(|rows| some(rows.len())),
            #[cfg(feature = "native")]
            "copy" => foot::copy(app).and_then(|w| some(w.changes.count())),
            _ => None,
        }
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        cx.app.sync_scripts();
        match id {
            "scripts" => self.list.draw(cx),
            "help" => {
                let Self { help, texts, right, uses, .. } = self;
                match help.draw(cx, texts[usize::from(*right)].under(), uses) {
                    Some(help::Ask::Go(item, range)) => self.go(cx.app, cx.actions, item, range),
                    Some(help::Ask::Uses) => cx.show_pane("uses"),
                    None => {}
                }
            }
            "uses" => {
                if let Some(place) = self.uses.draw(cx, &self.finder, thing::picture) {
                    self.go(cx.app, cx.actions, place.item, place.at.range);
                }
            }
            "running" => {
                if let Some((item, range)) = self.running.draw(cx) {
                    self.go(cx.app, cx.actions, item, range);
                }
            }
            "level" => {
                if let Some(name) = self.things.draw(cx) {
                    let steps = self.steps;
                    shown(cx.app, |_, _, d| {
                        if !(steps && self.events.take(d, level::slot_of(&name.kind), &name.name)) {
                            d.apply(crate::app::scripts::nav::code::insert(&d.text, d.caret.at, &name.name));
                        }
                    });
                }
            }
            "calls" => self.calls.draw(cx),
            "about" => self.about.draw(cx),
            "builtins" => self.builtins.draw(cx),
            "problems" => foot::problems(cx, &self.wrong),
            "game" => self.game.draw(cx),
            "recordings" => self.recordings.draw(cx),
            #[cfg(feature = "native")]
            "copy" => foot::working(cx),
            _ => {}
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let changed = shown(cx.app, |_, _, d| d.changed());
        let (words, level) = self.verdict(cx.app);
        let state = Button::new("script-problems", &words, "Shows what is wrong with it").icon(level.icon());
        #[cfg(feature = "native")]
        let run = run::run_button().off(run::run_off(cx.app));
        #[cfg(not(feature = "native"))]
        let run = Button::new("script-run", "Run this script", "Starts the script in the running level").icon(Icon::Play).off(Some("Not in the browser: a page can't reach a running game"));
        let wide = state.natural(ui) + run.natural(ui) + 2.0 * bar::gap_width() + 3.0 * size::TOOL + 2.0 * bar::next_width();
        bar::tools(ui, "script-more", cx.room[0], wide, |end, _| match end {
            bar::End::Left => self.views(cx),
            bar::End::Right => {
                if state.show(ui) {
                    cx.show_pane("problems");
                }
                bar::gap(ui);
                let go = run.show(ui);
                #[cfg(feature = "native")]
                if go {
                    run::run(cx.app);
                    cx.show_pane("running");
                }
                #[cfg(not(feature = "native"))]
                let _ = go;
                bar::gap(ui);
                let find = Tool::new("script-find-open", Icon::Search, "Find", "Looks through the script, or every script of the level, and replaces");
                if find.key(Bound::Own("Cmd+F")).switch(self.finder.open).show(ui) {
                    if self.finder.open { self.finder.open = false } else { self.finder.begin("") }
                }
                bar::next(ui);
                let beside = self.beside(cx.app);
                let off = beside.is_none().then_some("The level has no other script to show");
                if Tool::new("script-split", Icon::Split, "Split", "Shows another script beside this one").switch(self.other.is_some()).off(off).show(ui) {
                    if self.other.is_some() {
                        if self.right {
                            self.texts.swap(0, 1);
                        }
                        (self.other, self.right) = (None, false);
                    } else {
                        self.other = beside;
                    }
                }
                bar::next(ui);
                self.commands(cx, changed);
            }
        });
        self.new.show(cx);
    }

    fn status(&self, app: &App) -> Status {
        let mut cells = Vec::new();
        let hint = shown(app, |_, _, d| {
            let at = rules_edit::position_at(&d.text, d.caret.at);
            cells.push(Cell { id: "at", words: format!("Ln {}, Col {}", at.line + 1, at.character + 1), does: "Where the cursor is", acts: false });
            d.changed()
        })
        .map(|changed| {
            if let Some(words) = self.events.status().filter(|_| self.steps) {
                cells.push(Cell { id: "step", words, does: "The step in hand", acts: false });
            }
            cells.push(Cell { id: "problems", words: self.verdict(app).0, does: "Shows what is wrong with it", acts: true });
            if changed {
                cells.push(Cell { id: "draft", words: "Not in the level yet".to_owned(), does: "Compile into level puts it in", acts: false });
            }
            let live = &app.scripts.live;
            let words = match live.tick.filter(|_| !live.stale) {
                Some(_) if live.threads.iter().any(|t| t.held) => "Game held".to_owned(),
                Some(tick) => format!("Tick {}", crate::ui::kit::words::thousands(tick as usize)),
                None => "Game not running".to_owned(),
            };
            cells.push(Cell { id: "game", words, does: "The running level, which its scripts are read from", acts: true });
            self.text().signature.clone().unwrap_or_else(|| {
                let key = if host_shell::words::apple_keys() { "Command" } else { "Control" };
                format!("Select a call to follow it. Hold {key} and click a volume to see it in the level.")
            })
        })
        .unwrap_or_default();
        Status { hint, cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "problems" => cx.show_pane("problems"),
            "game" => cx.show_pane("running"),
            _ => {}
        }
    }
}

impl Scripts {
    /// What the other half shows when the page is split: the one shown
    /// before this, or the next in the level.
    fn beside(&self, app: &App) -> Option<Item> {
        let l = app.scripts_loaded().ok()?;
        let on = app.scripts.selected?;
        let before = self.history.last().filter(|i| *i != on && l.entry(*i).is_some());
        before.or_else(|| {
            let at = l.entries.iter().position(|e| e.source.item == on)?;
            l.entries.iter().cycle().skip(at + 1).take(l.entries.len() - 1).map(|e| e.source.item).next()
        })
    }
}

#[cfg(test)]
mod tests;
