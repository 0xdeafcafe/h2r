//! The levels: the one to carry on with, large, and those before it.

use std::path::PathBuf;
use std::sync::Arc;

use cmd_import::Game;
use level_sources::Mode;

use super::{Pen, Start, every_level};
use crate::app::frame::{self, LibraryScope};
use crate::app::level_catalog::{ContentSummary, Entry, OpenWith, StartState, What};
use crate::app::map_pack::Picture;
use crate::app::restore::ContinuePlan;
use crate::app::tags_side as recents;
use crate::app::{Action, App};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::card::{Shot, Shown};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::Touch;
use crate::ui::kit::words::Words;
use crate::ui::shell::Cx;

/// The picture of the level to carry on with, a level's before it, and
/// what is between two of them.
const LEAD: [f32; 2] = [356.0, 200.0];
pub(super) const SHOT: f32 = 172.0;
const APART: f32 = 16.0;
const ROWS: usize = 2;
/// Between a line of the lead and the next.
const LINE: f32 = 5.0;
/// The least the lead's words have beside its picture.
const WORDS: f32 = 220.0;
/// What there is to start with when nothing was open before: these first,
/// then any other.
const FIRST: [&str; 6] = ["coagulation", "lockout", "ascension", "zanzibar", "midship", "headlong"];

/// A level a source holds, as the page shows it.
#[derive(Clone)]
pub(super) struct Level {
    pub id: String,
    pub title: String,
    pub open: OpenWith,
    mode: Mode,
    /// Where else it is, what is wrong with it.
    tip: String,
    picture: Option<Arc<Picture>>,
}

impl Level {
    fn of(e: &Entry<'_>, open: &OpenWith) -> Self {
        Self {
            id: e.id.clone(),
            title: e.title.clone(),
            open: open.clone(),
            mode: e.mode,
            tip: e.tooltip().unwrap_or_default(),
            picture: e.picture.cloned(),
        }
    }

    /// Its game and what it is for: "Multiplayer", "Halo 1, campaign".
    fn kind(&self) -> String {
        let mode = match self.mode {
            Mode::Campaign => "Campaign",
            Mode::Multiplayer => "Multiplayer",
            Mode::Shared => "Shared",
        };
        match self.open.identity().0 {
            Game::Halo2 => mode.to_owned(),
            other => format!("{}, {}", other.label(), mode.to_lowercase()),
        }
    }

    /// The file or folder it is read from.
    fn file(&self, app: &App) -> Option<PathBuf> {
        match &self.open {
            OpenWith::Content { path, .. } | OpenWith::Evolved { path, .. } => Some(path.clone()),
            OpenWith::Select(_) => app.source().map(|s| s.path().to_owned()),
            OpenWith::SelectHalo1(_) => app.halo1_source().map(|s| s.path().to_owned()),
        }
    }

    pub(super) fn shown(&self, cx: &mut Cx<'_, '_>) -> Option<Shown> {
        let pic = self.picture.as_ref()?;
        let texture = cx.studio.map_list.picture(cx.gpu, &format!("get-started-{}", self.id), pic)?;
        Some((texture, [pic.width, pic.height]))
    }

    pub(super) fn go(&self, cx: &mut Cx<'_, '_>) {
        cx.app.leave_home();
        cx.app.frame.chain.restore(None);
        cx.actions.push(self.open.clone().action());
    }
}

/// The levels there are, read once a frame.
pub(super) struct Levels {
    /// How many Halo 2 levels can be opened.
    pub halo2: usize,
    /// The level of the session held.
    held: Option<Level>,
    /// The level that is open.
    current: Option<Level>,
    /// Those opened before, the newest first, and when.
    recent: Vec<(Level, u64)>,
    /// Those to start with.
    first: Vec<Level>,
}

impl Levels {
    pub(super) fn read(app: &mut App) -> Self {
        let recent = app.recent_levels();
        let plan = app.continue_check();
        let catalog = app.level_catalog("");
        let all: Vec<(&Entry<'_>, &OpenWith)> = catalog
            .tabs
            .iter()
            .flat_map(|t| &t.groups)
            .flat_map(|g| &g.entries)
            .filter_map(|e| if let What::Open(with) = &e.what { Some((e, with)) } else { None })
            .collect();
        let level = |(e, with): &(&Entry<'_>, &OpenWith)| Level::of(e, with);

        // The held level: from its own source first, then one with a picture.
        let held = plan.as_ref().and_then(|plan| {
            let map = plan.level.as_deref()?;
            let stem = map.strip_suffix(".map").unwrap_or(map).to_ascii_lowercase();
            let here = |with: &OpenWith| matches!(with, OpenWith::Content { path, .. } if Some(path) == plan.source.as_ref());
            all.iter().filter(|(_, with)| with.identity().1 == stem).min_by_key(|(e, with)| (!here(with), e.picture.is_none())).map(level)
        });
        let mut first: Vec<_> = all.iter().filter(|(e, _)| e.mode != Mode::Shared && !e.current).collect();
        first.sort_by_key(|(e, with)| {
            let (game, stem) = with.identity();
            let named = FIRST.iter().position(|f| *f == stem).filter(|_| game == Game::Halo2);
            (named.unwrap_or(FIRST.len()), game != Game::Halo2, e.mode != Mode::Multiplayer)
        });
        Self {
            halo2: all.iter().filter(|(e, with)| e.mode != Mode::Shared && with.identity().0 == Game::Halo2).count(),
            held,
            current: all.iter().filter(|(e, _)| e.current).min_by_key(|(e, _)| e.picture.is_none()).map(level),
            recent: recents::resolve(&recent, &catalog)
                .into_iter()
                .filter(|s| !s.entry.current)
                .map(|s| (Level::of(s.entry, &s.with), s.recent.at))
                .collect(),
            first: first.into_iter().take(FIRST.len()).map(level).collect(),
        }
    }

    /// Coagulation, which a new disc opens on, or the first there is.
    pub(super) fn to_begin(&self) -> Option<&Level> {
        self.first.first()
    }

    fn when(&self, level: &Level) -> Option<u64> {
        let id = level.open.identity();
        self.recent.iter().find(|(l, _)| l.open.identity() == id).map(|(_, at)| *at)
    }
}

/// What the page leads with.
struct Lead<'a> {
    level: Option<&'a Level>,
    title: String,
    /// Under the title, each with its own colour.
    lines: Vec<(Words, String)>,
    /// What is opened with it.
    along: Vec<String>,
    /// The button: its id, its words, what it does and why it is off.
    act: (&'static str, &'static str, String, Option<&'static str>),
    /// Those beside it.
    others: Vec<(Other, &'static str, &'static str, &'static str)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Other {
    /// The level the held session had, on its own.
    Alone,
    /// The usual layout, with the session put aside.
    Safe,
    /// Ask where the disc is.
    Find,
    /// Drop the session held.
    Forget,
    /// Back to what is open.
    Back,
}

impl Start {
    /// The level to carry on with, and those before it.
    pub(super) fn lead(&mut self, cx: &mut Cx<'_, '_>, pen: &mut Pen, read: &Levels, found: &ContentSummary) {
        let plan = cx.app.continue_check();
        let back = cx.app.front_doc().is_some() || cx.app.loaded_map().is_some();
        let lead = match &plan {
            Some(plan) => Some(self.held(cx.app, read, plan, back)),
            None if back => Some(open_now(cx.app, read)),
            None => read.recent.first().map(|(level, at)| before(level, *at)),
        };
        let mut shown = Vec::new();
        if let Some(lead) = &lead {
            shown.extend(lead.level.map(|l| l.open.identity()));
            match draw(cx, pen, lead) {
                Some(None) if plan.is_some() => self.carry_on(cx),
                Some(None) if back => cx.app.leave_home(),
                Some(None) => {
                    if let Some(level) = lead.level {
                        level.go(cx);
                    }
                }
                Some(Some(Other::Alone)) => {
                    if let Some(level) = lead.level {
                        level.go(cx);
                    }
                }
                Some(Some(Other::Safe)) => cx.app.keep_safe_start(),
                Some(Some(Other::Find)) => self.disc.ask(),
                Some(Some(Other::Forget)) => {
                    cx.app.forget_held_session();
                    self.refused = None;
                }
                Some(Some(Other::Back)) => cx.app.leave_home(),
                None => {}
            }
            pen.gap(BETWEEN_PARTS);
        }
        let earlier: Vec<(&Level, String)> = read
            .recent
            .iter()
            .filter(|(l, _)| !shown.contains(&l.open.identity()))
            .map(|(l, at)| (l, dated(l, *at)))
            .collect();
        if !earlier.is_empty() {
            grid(cx, pen, "Before that", &earlier, true);
        } else {
            let first: Vec<(&Level, String)> = read.first.iter().filter(|l| !shown.contains(&l.open.identity())).map(|l| (l, l.kind())).collect();
            if !first.is_empty() {
                grid(cx, pen, "Levels to start with", &first, false);
            } else if lead.is_none() {
                nothing(cx, pen, found);
            }
        }
    }

    /// The session held, as [`Self::carry_on`] opens it.
    fn held<'a>(&self, app: &App, read: &'a Levels, plan: &ContinuePlan, back: bool) -> Lead<'a> {
        let level = read.held.as_ref();
        let mut lines = Vec::new();
        if plan.interrupted {
            lines.push((Words::Body, "ick closed by accident. Your changes are here.".to_owned()));
        }
        lines.push((Words::Dim, plan.line()));
        if let Some(at) = level.and_then(|l| read.when(l)) {
            lines.push((Words::Dim, last_opened(at)));
        }
        let (_, checked) = plan.check_line();
        lines.extend(plan.blockers.iter().map(|why| (Words::Bad, why.clone())));
        lines.extend(plan.left_out.iter().map(|part| (Words::Dim, format!("Not opened: {part}"))));
        lines.extend(app.continue_failed().map(str::to_owned).or_else(|| self.refused.clone()).map(|why| (Words::Warn, why)));

        let mut others = Vec::new();
        if plan.source.as_ref().is_some_and(|s| !s.exists()) {
            others.push((Other::Find, "start-find", "Find it\u{2026}", "Asks where the disc is now"));
        } else if plan.interrupted {
            others.push((Other::Safe, "workspace-safe-start", "Start safe", "Starts with the usual layout and nothing open. The last session stays, under Needs you"));
        } else if level.is_some() {
            others.push((Other::Alone, "start-alone", "Only the level", "Opens the level without the documents and the layout it had"));
        }
        if !plan.interrupted {
            others.push((Other::Forget, "get-started-forget", "Forget", "Drops the last session. No file is changed"));
        }
        if back {
            others.push((Other::Back, "workspace-resume", "Go back", "Goes back to what is open"));
        }
        let along: Vec<String> = app
            .held_links()
            .iter()
            .filter(|(_, a, _)| crate::app::shell::LinkPage::of(a).is_none())
            .map(|(_, a, _)| frame::short_name(a))
            .collect();
        Lead {
            level,
            title: level.map_or_else(|| plan.title(), |l| l.title.clone()),
            lines,
            along,
            act: ("get-started-continue", "Carry on", checked, (!plan.ok()).then_some("Its source, its level or its package is gone")),
            others,
        }
    }

    fn carry_on(&mut self, cx: &mut Cx<'_, '_>) {
        match cx.app.continue_session() {
            Ok(done) => {
                self.refused = None;
                if done.repository {
                    cx.app.show_library(Some(LibraryScope::Everything));
                } else if done.opens() {
                    cx.app.leave_home();
                }
            }
            Err(why) => self.refused = Some(why),
        }
    }
}

/// Between the lead and what is under it.
const BETWEEN_PARTS: f32 = 32.0;

/// Back on the page with something open.
fn open_now<'a>(app: &App, read: &'a Levels) -> Lead<'a> {
    let level = read.current.as_ref();
    let title = level.map(|l| l.title.clone()).or_else(|| app.loaded_map().map(str::to_owned));
    let lines = level.map(|l| (Words::Dim, l.kind())).into_iter();
    Lead {
        level,
        title: title.unwrap_or_else(|| "What you have open".to_owned()),
        lines: lines.chain([(Words::Dim, "Open now, with its tabs and changes as you left them.".to_owned())]).collect(),
        along: Vec::new(),
        act: ("workspace-resume", "Carry on", "Goes back to what is open".to_owned(), None),
        others: Vec::new(),
    }
}

/// The level opened last, with no session of it held.
fn before(level: &Level, at: u64) -> Lead<'_> {
    Lead {
        level: Some(level),
        title: level.title.clone(),
        lines: vec![(Words::Dim, level.kind()), (Words::Dim, last_opened(at))],
        along: Vec::new(),
        act: ("get-started-pick-up", "Open", format!("Opens {}", level.title), None),
        others: Vec::new(),
    }
}

fn last_opened(at: u64) -> String {
    let when = recents::opened_on(recents::now(), at);
    let when = if when.starts_with("Just") || when.starts_with("Yes") { when.to_lowercase() } else { when };
    format!("Last opened {when}.")
}

/// When a level was opened, and which game it is when it is not Halo 2.
fn dated(level: &Level, at: u64) -> String {
    let when = recents::opened_on(recents::now(), at);
    match level.open.identity().0 {
        Game::Halo2 => when,
        game => format!("{}, {}", game.label(), if when.starts_with(['J', 'Y']) { when.to_lowercase() } else { when }),
    }
}

/// The lead, its words beside its picture, or under it where there is no
/// room. `Some(None)` is its own button.
fn draw(cx: &mut Cx<'_, '_>, pen: &mut Pen, lead: &Lead<'_>) -> Option<Option<Other>> {
    let ui = cx.ui;
    let fonts = cx.studio.fonts;
    let beside = pen.w >= LEAD[0] + APART + WORDS;
    let size = [LEAD[0].min(pen.w), (LEAD[1] * LEAD[0].min(pen.w) / LEAD[0]).round()];
    let mut pressed = None;
    let (id, act, does, off) = &lead.act;

    let picture = lead.level.and_then(|l| l.shown(cx));
    let shot = Shot { id: "start-lead", tip: Tip::new(&lead.title, does).key(Bound::Own("Return")), note: "", picture, icon: Icon::Level, selected: false, off: *off };
    let mut under = *pen;
    let on = under.put(ui, |_| shot.alone(ui, size));
    if on.clicked {
        pressed = Some(None);
    }
    if let Some(level) = lead.level {
        rows(cx, "start-lead", &on, level, false);
    }

    let mut words = if beside { Pen { x: pen.x + size[0] + APART, y: pen.y, w: pen.w - size[0] - APART } } else { Pen { y: under.y + APART, ..*pen } };
    words.say(ui, &fonts, Words::Title, &lead.title);
    words.gap(LINE);
    for (style, line) in &lead.lines {
        words.tell(ui, *style, line);
        words.gap(LINE);
    }
    words.gap(space::EDGE);
    let mut buttons = vec![Button::new(id, act, does).tone(Tone::Primary).off(*off)];
    buttons.extend(lead.others.iter().map(|(_, id, words, does)| Button::new(id, words, does)));
    if let Some(n) = words.buttons(ui, &buttons) {
        pressed = Some(n.checked_sub(1).map(|n| lead.others[n].0));
    }
    if !lead.along.is_empty() {
        const NAMED: usize = 3;
        let mut along = lead.along[..lead.along.len().min(NAMED)].join(", ");
        if lead.along.len() > NAMED {
            along.push_str(&format!(" and {} more", lead.along.len() - NAMED));
        }
        words.gap(APART);
        words.tell(ui, Words::Dim, &format!("Opens with it: {along}"));
    }
    pen.y = under.y.max(words.y);
    pressed
}

/// Levels by their pictures, in whole rows of as many as fit.
fn grid(cx: &mut Cx<'_, '_>, pen: &mut Pen, title: &str, levels: &[(&Level, String)], listed: bool) {
    let ui = cx.ui;
    let fonts = cx.studio.fonts;
    let every = Button::new("get-started-more-levels", "Every level", "Every level of your discs and folders, and your packages").tone(Tone::Link);
    let fit = (((pen.w + APART) / (SHOT + APART)) as usize).max(1);
    // The link ends with the last picture of a full row.
    let end = pen.x + (fit as f32 * (SHOT + APART) - APART).min(pen.w);
    let mut link = Pen { x: end - every.natural(ui), ..*pen };
    pen.say(ui, &fonts, Words::Strong, title);
    pen.gap(space::WORD);
    let mut open = None;
    let row = Shot::height(SHOT) + APART;
    for (n, (level, note)) in levels.iter().take(fit * ROWS).enumerate() {
        let picture = level.shown(cx);
        let id = format!("get-started-recent-{}", level.id);
        let shot = Shot { id: &id, tip: Tip::new(&level.title, "Opens the level").note(&level.tip).key(Bound::Own("Return")), note, picture, icon: Icon::Level, selected: false, off: None };
        let mut at = Pen { x: pen.x + (n % fit) as f32 * (SHOT + APART), y: pen.y + (n / fit) as f32 * row, w: SHOT };
        let on = at.put(ui, |w| shot.show(ui, w));
        if on.clicked {
            open = Some(*level);
        }
        rows(cx, &id, &on, level, listed);
    }
    pen.gap(levels.len().min(fit * ROWS).div_ceil(fit) as f32 * row - APART);
    if link.put(ui, |_| every.show(ui)) {
        every_level(cx.app);
    }
    if let Some(level) = open {
        level.go(cx);
    }
}

/// The right-click menu of a level's picture, just drawn. `listed` is one
/// that can be taken off the levels last opened.
fn rows(cx: &mut Cx<'_, '_>, id: &str, on: &Touch, level: &Level, listed: bool) {
    let ui = cx.ui;
    let Some(_menu) = menu::context(ui, id, on) else { return };
    if MenuRow::new("start-menu-open", "Open").does("Opens the level").icon(Icon::Open).show(ui) {
        level.go(cx);
    }
    let file = level.file(cx.app);
    let off = file.is_none().then_some("Its disc is not open");
    if MenuRow::new("start-menu-files", "Show its files").does("Shows the disc or the folder it is in").icon(Icon::Folder).off(off).show(ui)
        && let Some(file) = &file
    {
        cx.actions.push(Action::RevealPath(file.display().to_string()));
    }
    let off = (!listed).then_some("It is not one of the levels before");
    if MenuRow::new("start-menu-forget", "Take it off this list").does("Its files stay as they are").icon(Icon::Remove).off(off).show(ui) {
        cx.app.forget_level(&level.open);
    }
}

/// No level to show at all.
fn nothing(cx: &mut Cx<'_, '_>, pen: &mut Pen, found: &ContentSummary) {
    let ui = cx.ui;
    let words = match found.state() {
        StartState::Looking => "Looking in the disc folder\u{2026}".to_owned(),
        StartState::Installing => found.installing.as_ref().map(|(_, line)| format!("Installing: {line}")).unwrap_or_default(),
        _ => "The levels you open show here.".to_owned(),
    };
    pen.tell(ui, Words::Dim, &words);
    pen.gap(space::WORD);
    if pen.put(ui, |_| Button::new("get-started-more-levels", "Every level", "Every level of your discs and folders, and your packages").tone(Tone::Link).show(ui)) {
        every_level(cx.app);
    }
}
