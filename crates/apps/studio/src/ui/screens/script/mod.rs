//! A level's scripts (docs/apps/studio/design/scripts.md): the list of its
//! scripts and globals at the left, the text of the one picked, typed in
//! where it stands, what it refers to and the game's functions at the
//! right, and what is wrong with it, the running game's answers and the
//! level's recordings along the foot.

#[cfg(feature = "native")]
mod ask;
mod builtins;
mod calls;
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
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Pad};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const OPEN_IN: &str = "##script-open-in-list";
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
    out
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

#[derive(Default)]
pub(super) struct Scripts {
    list: list::List,
    text: text::Text,
    about: side::About,
    calls: calls::Calls,
    running: running::Running,
    builtins: builtins::Builtins,
    game: foot::Game,
    recordings: recordings::Recordings,
    #[cfg(feature = "native")]
    ask: ask::Ask,
    new: new::New,
    history: History,
    /// The definition the history, the question and the problems are of.
    of: Option<DraftKey>,
    wrong: Vec<Wrong>,
    /// The last compile whose answer was shown.
    told: u64,
}

impl Scripts {
    /// Brings the texts up to the level's, and the rest up to the
    /// definition picked. One that is picked has a text to type in; one
    /// with no changes is kept only while it is shown.
    fn keep(&mut self, app: &App, l: &Loaded) {
        let on = app.scripts.selected.and_then(|i| l.entry(i));
        let key = on.map(|e| DraftKey::of(&l.map, e));
        if self.of.as_ref().map(|k| &k.map) != key.as_ref().map(|k| &k.map) {
            self.history.clear();
        }
        self.history.note(on.map(|e| e.source.item));
        if self.of != key {
            self.list.follow = on.map(|e| e.source.item);
            self.of.clone_from(&key);
            self.wrong.clear();
            #[cfg(feature = "native")]
            self.ask.clear();
        }
        let mut drafts = app.scripts.drafts.borrow_mut();
        drafts.retain(|k, d| k.map != l.map || d.changed() || Some(k) == key.as_ref());
        for (key, d) in drafts.iter_mut().filter(|(k, _)| k.map == l.map) {
            let Some(e) = l.entries.iter().find(|e| DraftKey::of(&l.map, e) == *key) else { continue };
            let saved = app.script_draft_saved(d);
            if saved || e.source.source != d.base {
                d.follow(&e.source.source, saved);
            }
        }
        if let (Some(e), Some(key)) = (on, key) {
            let d = drafts.entry(key).or_insert_with(|| Draft::new(&e.source.source));
            if let Some((_, line)) = self.list.line.take_if(|(item, _)| *item == e.source.item) {
                d.caret.at = nav::offset(&d.text, line as u32 + 1, 1);
                d.caret.reveal = true;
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

    /// The commands of the bar's left end.
    fn verbs(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let any = has_any(cx.app);
        let unread = any.is_err().then_some("The level's scripts could not be read");
        if Tool::new("script-new", Icon::Add, "Add script", "Starts a script, or a value scripts share").off(unread).show(ui) {
            self.new.open();
        }
        bar::gap(ui);
        let changed = shown(cx.app, |_, _, d| d.changed());
        let none = changed.is_none().then_some("Pick a script first");
        let back = self.history.last();
        if Tool::new("script-back", Icon::Back, "Back", "Shows the one before this").off(back.is_none().then_some("This is the first one")).show(ui)
            && let Some(item) = self.history.back()
        {
            cx.actions.push(Action::Script(ScriptAction::Select(item)));
        }
        bar::gap(ui);
        let check = Tool::new("script-check", Icon::Done, "Check", "Asks the compiler what is wrong with it, and what saving it would take");
        if check.key(Bound::Own("Cmd+Return")).off(none).show(ui) {
            send(cx.app, cx.actions, Send::Check);
        }
        bar::next(ui);
        let same = none.or((changed == Some(false)).then_some("It is as the level has it"));
        if Tool::new("script-revert", Icon::Undo, "Revert", "Lets its changes go and puts the level's text back").off(same).show(ui) {
            shown(cx.app, |_, e, d| d.take_map(&e.source.source));
        }
        bar::gap(ui);
        let pressed = Tool::new("script-insert", Icon::Insert, "Insert", "Finds a function, a script or a name and puts it in at the cursor").more().off(none).show(ui);
        self.text.insert(ui, cx.app, pressed);
        bar::next(ui);
        let ask = Tool::new("script-ai", Icon::Chat, "Ask AI", "Asks the assistant to change it, on your own Claude or Codex account").more();
        #[cfg(feature = "native")]
        {
            let pressed = ask.off(none).show(ui);
            self.ask.show(ui, cx.app, cx.actions, pressed);
        }
        #[cfg(not(feature = "native"))]
        ask.off(Some(NO_ASSISTANT)).show(ui);
        bar::gap(ui);
        if Tool::new("script-open-in", Icon::Open, "Open in", OPENS_IN).more().off(unread).show(ui) {
            menu::open_below(ui, OPEN_IN, false);
        }
        if let Some(_list) = menu::popup(ui, OPEN_IN) {
            #[cfg(feature = "native")]
            for (id, words, program) in EDITORS {
                if MenuRow::new(id, words).does("Opens them at the script shown").show(ui) {
                    cx.actions.push(Action::Script(ScriptAction::OpenInEditor(Some(program))));
                }
            }
            #[cfg(not(feature = "native"))]
            for (id, words, does, act) in BY_FILE {
                if MenuRow::new(id, words).does(does).show(ui) {
                    cx.actions.push(Action::Script(act));
                }
            }
        }
        bar::next(ui);
        let off = cx.app.can_apply_script_to_test().err();
        let off = if cfg!(feature = "native") { none.or(off) } else { off };
        let pressed = Tool::new("script-test", Icon::Play, "Put in test", "Saves it to the level and loads the level again in the running test").off(off).show(ui);
        #[cfg(feature = "native")]
        if pressed {
            send(cx.app, cx.actions, Send::Test);
        }
        #[cfg(not(feature = "native"))]
        let _ = pressed;
    }
}

fn save(off: Option<&str>) -> Button<'_> {
    Button::new("script-save", "Compile into level", SAVES)
        .tone(Tone::Primary)
        .beside_field()
        .off(off)
}

impl Screen for Scripts {
    fn id(&self) -> &'static str {
        "scripts"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Scripts
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        cx.app.sync_scripts();
        if self.nothing(cx) {
            return;
        }
        let (ui, room, fonts) = (cx.ui, cx.room, cx.studio.fonts());
        interact::panel(ui, interact::Panel::Scripts);
        interact::offer_keys(ui, crate::app::shortcuts::Context::LevelScripts, |_, run| matches!(run, crate::app::shortcuts::Run::Panel));
        if let Ok(l) = cx.app.scripts_loaded() {
            self.keep(cx.app, l);
        }
        let app = &*cx.app;
        let said = shown(app, |l, e, d| {
            let mut dock = Dock::new(ui, Area::here(ui, room));
            if d.conflict {
                dock.top(size::PANE_TOOLS, |area| text::conflict_band(ui, area, e, d));
            }
            dock.fill(|area| self.text.draw(ui, app, &fonts, (l, e), d, area.height())).unwrap_or_default()
        });
        let Some(said) = said else {
            feedback::empty(ui, "scripts-unpicked", Icon::Script, "No script is shown", "Pick one in the list", None, room);
            return;
        };
        self.wrong = said.wrong;
        if said.check {
            send(app, cx.actions, Send::Check);
        }
        if let (Some(to), Some(item)) = (said.goes, app.scripts.selected) {
            cx.actions.push(Action::Script(match to {
                Goes::Link(link) => ScriptAction::Follow { item, link },
                Goes::Item(item) => ScriptAction::Select(item),
            }));
        }
        // The answer to a check, or why a save failed, comes to the front.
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
            all.push(Pane::new("running", "In the game", Icon::Play, Place::Right));
            all.push(Pane::new("about", "Properties", Icon::Info, Place::Right));
        }
        if any.is_ok() {
            all.push(Pane::new("builtins", "Functions", Icon::Reference, Place::Right));
        }
        if any == Ok(true) {
            all.push(Pane::new("calls", "Calls", Icon::Link, Place::Foot).size(size::SCREEN_STRIP[1]));
            all.push(Pane::new("problems", "Problems", Icon::Warning, Place::Foot));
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
            Place::Right => Some("running"),
            Place::Foot => Some("calls"),
            _ => None,
        }
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        let some = |n: usize| (n > 0).then(|| n.to_string());
        match id {
            "scripts" => some(unsaved(app)).map(|n| format!("{n} to save")),
            "problems" => some(self.wrong.len()),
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
            "running" => self.running.draw(cx),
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
        let wide = save(None).natural(ui) + space::ICON;
        bar::ends(ui, cx.room[0], wide, |end| match end {
            bar::End::Left => self.verbs(cx),
            bar::End::Right => {
                let off = match shown(cx.app, |_, _, d| d.changed()) {
                    None => Some("Pick a script first"),
                    Some(false) => Some("It is as the level has it"),
                    Some(true) => None,
                };
                if bar::centred(ui, size::FIELD, || save(off).show(ui)) {
                    send(cx.app, cx.actions, Send::Save);
                }
            }
        });
        self.new.show(cx);
    }

    fn status(&self, app: &App) -> Status {
        let Ok(l) = app.scripts_loaded() else { return Status::default() };
        let mut cells = Vec::new();
        let hint = shown(app, |_, _, d| {
            let at = rules_edit::position_at(&d.text, d.caret.at);
            cells.push(Cell { id: "at", words: format!("Ln {}, Col {}", at.line + 1, at.character + 1), does: "Where the cursor is", acts: false });
            let words = match self.wrong.len() {
                0 => "No problems".to_owned(),
                1 => "1 problem".to_owned(),
                n => format!("{n} problems"),
            };
            cells.push(Cell { id: "problems", words, does: "Shows what is wrong with it", acts: true });
            let (words, does) = if d.changed() {
                ("Not in the level yet", "Save to the level compiles it in")
            } else {
                ("As the level has it", "Read out of the level: comments, layout and the source's file name are not in it")
            };
            cells.push(Cell { id: "draft", words: words.to_owned(), does, acts: false });
        })
        .and_then(|()| self.text.signature.clone())
        .unwrap_or_default();
        cells.push(Cell {
            id: "free",
            words: format!("{} nodes free", l.free_nodes()),
            does: "The room left for scripts. A script takes a node for each name and value in it",
            acts: false,
        });
        Status { hint, cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == "problems" {
            cx.show_pane("problems");
        }
    }
}

#[cfg(test)]
mod tests;
