//! Where the user was: what to carry on with, large, then everything that
//! was open before it, the newest first (`app::work`).

use std::path::Path;

use dear_imgui_rs::{Key, MouseButton, Ui};

use super::levels::{Level, Levels};
use super::page::every_level;
use super::parts::{self, BORDER, GAP, LINE, Pen};
use crate::app::frame::{self, LibraryScope};
use crate::app::level_catalog::{ContentSummary, StartState};
use crate::app::patch_store::package_label;
use crate::app::restore::ContinuePlan;
use crate::app::shell::LinkPage;
use crate::app::shortcuts::Command;
use crate::app::tags_side::{now, opened_on};
use crate::app::work::{Item, Kind};
use crate::app::{Action, App};
use crate::theme;
use crate::ui::interact;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::card::{Shot, Shown};
use crate::ui::kit::feedback::{self, Level as How};
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::start::{self, INSET};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{Touch, end_at, fill, label, mid, text, touch};
use crate::ui::kit::words;
use crate::ui::kit::{field, keys, tabs};
use crate::ui::shell::Cx;
use crate::ui::tags::class;

const ROUND: f32 = INSET;
/// How many changes the lead says, and how many rows show before the rest
/// is asked for.
const SAID: usize = 3;
const ROWS: usize = 7;
/// A level to start with, and how many.
const SHOT: f32 = size::FORM_INLINE_MIN + INSET;
const SHOTS: usize = 3;
/// The search, and the least it is.
const FIND: [f32; 2] = [9.0 * size::ROW, size::FORM_LABEL_MIN];

const SHOWS: [(&str, &str); 4] = [
    ("All", "Everything you had open"),
    ("Levels", "The levels, with their scripts and cinematics"),
    ("Tags", "The tags: models, sounds, pictures and the rest"),
    ("Packages", "Your packages, and what you made in them"),
];

/// The keys of the first rows, by their labels in the table.
const FIRST: [(&str, Key); 5] = [
    ("Open the first of the list", Key::Key1),
    ("Open the second", Key::Key2),
    ("Open the third", Key::Key3),
    ("Open the fourth", Key::Key4),
    ("Open the fifth", Key::Key5),
];

fn shown_by(show: usize, kind: Kind) -> bool {
    match show {
        1 => kind.of_level(),
        2 => kind == Kind::Tag,
        3 => !kind.of_level() && !matches!(kind, Kind::Tag | Kind::Film | Kind::Screenshot),
        _ => true,
    }
}

/// Whether `find` is in what the row of `item` says. `level` is what its
/// level is called; the level's file finds it too.
fn found_by(find: &str, item: &Item, level: &str) -> bool {
    let words = format!("{} {} {} {level} {}", item.title, item.words(), item.map, item.package).to_lowercase();
    find.to_lowercase().split_whitespace().all(|w| words.contains(w))
}

fn icon_of(item: &Item) -> Icon {
    match item.kind {
        Kind::Level => Icon::Level,
        Kind::Scripts => Icon::Script,
        Kind::Cinematics | Kind::Film => Icon::Film,
        Kind::Sky => Icon::Sky,
        Kind::Tag => item.group_code().map_or(Icon::Label, class::icon),
        Kind::Package | Kind::Thing => Icon::Package,
        Kind::GameType => Icon::Rules,
        Kind::Hud | Kind::Menu => Icon::Headset,
        Kind::Playlists => Icon::Playlist,
        Kind::Voice => Icon::Mic,
        Kind::Variant => Icon::Crate,
        Kind::Screenshot => Icon::Picture,
    }
}

/// The icon of a line about a change.
fn fact_icon(words: &str) -> Icon {
    let words = words.to_lowercase();
    let says = |all: &[&str]| all.iter().any(|w| words.contains(w));
    match () {
        () if says(&["fog", "mist"]) => Icon::Fog,
        () if says(&["sun", "moon", "sky", "cloud"]) => Icon::Sky,
        () if says(&["light"]) => Icon::Light,
        () if says(&["water"]) => Icon::Water,
        () if says(&["colour", "paint"]) => Icon::Paint,
        () if says(&["picture", "bitmap", "texture"]) => Icon::Picture,
        () if says(&["sound"]) => Icon::Sound,
        () => Icon::Label,
    }
}

/// When, as a row has room for it: "25 min ago", "Yesterday".
fn when(at: u64) -> String {
    if at == 0 {
        return String::new();
    }
    opened_on(now(), at).replace(" minutes ago", " min ago").replace(" minute ago", " min ago")
}

/// When, inside a sentence: "20 minutes ago", "yesterday", "on Monday".
fn spoken(when: &str) -> String {
    match when {
        "Just now" | "Yesterday" => when.to_lowercase(),
        ago if ago.ends_with(" ago") => ago.to_owned(),
        day => format!("on {day}"),
    }
}

/// What it is, and where in it the user was.
fn about(item: &Item, level: Option<&Level>) -> String {
    let mut out = String::new();
    match (item.kind, level) {
        (Kind::Level, _) if !item.package.is_empty() && !package_label(&item.package).eq_ignore_ascii_case(&item.title) => {
            out = format!("{}. ", package_label(&item.package));
        }
        (Kind::Level, Some(level)) if !level.title.eq_ignore_ascii_case(&item.title) => out = format!("{}. ", level.title),
        (Kind::Level, _) => {}
        (Kind::Tag, _) if !item.map.is_empty() => out = format!("{} on {}. ", item.words(), level.map_or(&item.map, |l| &l.title)),
        _ => out = format!("{}. ", item.words()),
    }
    if item.at == 0 {
        return if item.near.is_empty() { format!("{out}You had it open.") } else { format!("{out}You were at {}.", item.near) };
    }
    let when = spoken(&opened_on(now(), item.at));
    if item.near.is_empty() { format!("{out}You had it open {when}.") } else { format!("{out}You were at {}, {when}.", item.near) }
}

/// What a row says was done to it.
fn said(app: &mut App, item: &Item) -> String {
    // What of these changed is not written in a package's journal.
    if matches!(item.kind, Kind::Film | Kind::Screenshot | Kind::Playlists | Kind::Variant) {
        return String::new();
    }
    let said = app.work_said(item);
    if said.is_empty() {
        return if item.unsaved { "Not saved yet" } else { "No changes recorded" }.to_owned();
    }
    said.iter().take(2).map(String::as_str).collect::<Vec<_>>().join(". ")
}

fn of_map(item: &Item, map: Option<&str>) -> bool {
    map.is_some_and(|map| item.map.eq_ignore_ascii_case(map.strip_suffix(".map").unwrap_or(map)))
}

/// What a button of the lead does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    /// Open the session held.
    Carry,
    /// Back to what is open.
    Back,
    /// Open the newest of the list where it was left.
    Open,
    /// The level on its own.
    Alone,
    /// The usual layout, with the session put aside.
    Safe,
    /// Drop the session held.
    Leave,
    /// Ask where the disc is.
    Find,
    /// Pick a package to open.
    Package,
}

struct Press {
    act: Act,
    id: &'static str,
    words: &'static str,
    does: String,
}

fn press(act: Act, id: &'static str, words: &'static str, does: impl Into<String>) -> Press {
    Press { act, id, words, does: does.into() }
}

fn alone() -> Press {
    press(Act::Alone, "start-alone", "Only the level", "Opens the level without what else was open with it")
}

/// What to carry on with.
struct Lead {
    title: String,
    item: Option<Item>,
    level: Option<Level>,
    icon: Icon,
    about: String,
    said: Vec<String>,
    /// What went wrong, or will not come back.
    warn: Vec<String>,
    /// The first is what a press on the picture does.
    acts: Vec<Press>,
    /// What opens with it.
    along: String,
}

/// Why the session held is not simply carried on with, and what to do.
struct Trouble {
    icon: Icon,
    words: String,
    about: String,
    warn: Vec<String>,
    acts: Vec<Press>,
}

/// What was asked of one of the list.
enum Asked {
    Open(String),
    Forget(String),
    Changes(String),
    Reveal(String),
}

#[derive(Default)]
pub(super) struct Was {
    /// Which of [`SHOWS`].
    show: usize,
    find: String,
    /// The one picked, by its [`Item::id`].
    picked: Option<String>,
    /// Bring the picked row into view.
    reveal: bool,
    /// Every row, not the first few.
    all: bool,
    /// Why the last Carry on was refused, until the next one.
    refused: Option<String>,
    /// The first press of the lead, for Return with nothing picked.
    first: Option<Act>,
}

pub(super) enum Activity {
    Empty,
    Recent,
    FindDisc,
}

impl Was {
    /// What is shown above Getting started.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, pen: &mut Pen, read: &Levels, free: bool) -> Activity {
        let list = cx.app.work_list();
        let plan = cx.app.continue_check();
        if list.is_empty() && plan.is_none() && !open_now(cx.app) {
            return Activity::Empty;
        }
        self.head(cx.ui, pen, !list.is_empty());
        let mut act = None;
        let narrowed = self.show != 0 || !self.find.trim().is_empty();
        let trouble = plan.as_ref().and_then(|plan| self.trouble(cx.app, read, plan));
        let mut lead = None;
        let mut over = None;
        let mut asked = None;
        if let Some(trouble) = &trouble {
            act = draw_trouble(cx.ui, pen, trouble);
        } else {
            let usual = match &plan {
                Some(plan) => self.held(cx.app, read, plan, &list),
                None => self.newest(cx.app, read, &list),
            };
            if !narrowed {
                over = usual.item.as_ref().map(Item::id);
            }
            // The one picked is told about in the place of the usual one.
            let picked = list.iter().find(|i| Some(i.id()) == self.picked && Some(i.id()) != over);
            lead = match picked {
                Some(item) => Some(self.one(cx.app, read, item, false)),
                None => (!narrowed).then_some(usual),
            };
        }
        if let Some(lead) = &lead {
            (act, asked) = draw_lead(cx, pen, lead, read);
        }
        self.first = trouble.as_ref().map(|t| t.acts[0].act).or_else(|| lead.as_ref().map(|l| l.acts[0].act));

        let finds = |item: &Item| found_by(&self.find, item, &cx.app.name_of_map(&item.map));
        let shown: Vec<&Item> = list.iter().filter(|i| Some(i.id()) != over && shown_by(self.show, i.kind) && finds(i)).collect();
        if free {
            asked = self.keys(cx.ui, &shown, &mut act).or(asked);
        }
        if shown.is_empty() && narrowed {
            self.nothing(cx, pen);
        }
        asked = self.rows(cx, pen, read, &shown).or(asked);
        if let Some(asked) = asked {
            self.answer(cx, asked, &shown);
        }
        if act.is_some_and(|act| self.run(cx, act, lead.as_ref(), read, plan.as_ref())) {
            Activity::FindDisc
        } else {
            Activity::Recent
        }
    }

    fn head(&mut self, ui: &Ui, pen: &mut Pen, list: bool) {
        const TITLE: &str = "Where you were";
        if !list {
            pen.put(ui, |w| start::section_note(ui, TITLE, "", w));
            return;
        }
        let switch = tabs::switch_width(ui, &SHOWS);
        let gap = 2.0 * space::WORD;
        let room = pen.w - start::title_width(ui, TITLE) - switch - 3.0 * INSET - gap;
        let find = room.clamp(FIND[1], FIND[0]);
        pen.put(ui, |w| {
            start::section(ui, TITLE, w, [switch + gap + find, size::TOOL], || {
                let [x, y] = ui.cursor_screen_pos();
                if let Some(n) = tabs::switch(ui, "home-show", &SHOWS, self.show) {
                    (self.show, self.picked, self.all) = (n, None, false);
                }
                ui.set_cursor_screen_pos([x + switch + gap, y]);
                let tip =
                    Tip::new("Search what you opened", "Lists only those with these words in their name, their level or their package").key(Bound::Shell(Command::Find));
                interact::find_here(ui, interact::Panel::Page);
                if field::search(ui, "home-find", tip, "Search what you opened", &mut self.find, find) {
                    self.picked = None;
                }
            });
        });
    }

    /// Up and down go through the rows, and the keys for the one picked.
    fn keys(&mut self, ui: &Ui, shown: &[&Item], act: &mut Option<Act>) -> Option<Asked> {
        let once = |key| ui.is_key_pressed_with_repeat(key, false);
        for (n, (_, key)) in FIRST.iter().enumerate() {
            if once(*key) {
                return shown.get(n).map(|i| Asked::Open(i.id()));
            }
        }
        // What has the ring has the rest of the keys.
        if keys::steering() {
            return None;
        }
        let rows = if self.all { shown.len() } else { shown.len().min(ROWS) };
        let at = shown.iter().take(rows).position(|i| Some(i.id()) == self.picked);
        let to = crate::ui::interact::list_step(ui, at, rows, ROWS)
            .or_else(|| keys::jump(ui, shown.iter().take(rows).map(|item| item.title.as_str()), at));
        if let Some(n) = to {
            (self.picked, self.reveal) = (Some(shown[n].id()), true);
            return None;
        }
        let picked = at.map(|n| shown[n].id());
        if once(Key::Enter) || once(Key::KeypadEnter) {
            if picked.is_none() {
                *act = act.or(self.first);
            }
            return picked.map(Asked::Open);
        }
        if once(Key::Escape) {
            self.picked = None;
        }
        if once(Key::Delete) || once(Key::Backspace) {
            return picked.map(Asked::Forget);
        }
        None
    }

    fn rows(&mut self, cx: &mut Cx<'_, '_>, pen: &mut Pen, read: &Levels, shown: &[&Item]) -> Option<Asked> {
        let ui = cx.ui;
        let rows = if self.all { shown.len() } else { shown.len().min(ROWS) };
        let mut asked = None;
        for (n, item) in shown.iter().take(rows).enumerate() {
            let id = item.id();
            let row = format!("home-was-{id}");
            let done = said(cx.app, item);
            let note = note(cx.app, item, read, &done);
            let key = FIRST.get(n).map_or(Bound::Own("Return"), |(label, _)| Bound::Panel(label));
            let package = if item.kind == Kind::Package {
                ""
            } else if !item.package.is_empty() {
                package_label(&item.package)
            } else if item.entry.is_empty() {
                read.named(&item.map).map_or("", |l| l.open.identity().0.label())
            } else {
                ""
            };
            let picked = self.picked.as_ref() == Some(&id);
            let picture = picture(cx, item, read);
            let was = start::Was {
                id: &row,
                tip: Tip::new(&item.title, "A double press opens it where you left it").note(&note).key(key).picture(picture.map(|p| p.0)),
                picture,
                icon: icon_of(item),
                kind: &item.words(),
                unsaved: item.unsaved,
                said: &done,
                package,
                when: &when(item.at),
                selected: picked,
                focused: cx.focused,
            };
            let (seen, on) = pen.put(ui, |w| (ui.is_rect_visible([w, RECENT]), recent(ui, &was, w)));
            if picked && std::mem::take(&mut self.reveal) && !seen {
                ui.set_scroll_here_y(0.5);
            }
            if on.focused {
                self.picked = Some(id.clone());
            } else if on.clicked {
                // A press on the one that is picked lets it go.
                self.picked = (!picked).then(|| id.clone());
            }
            if (on.hovered && ui.is_mouse_double_clicked(MouseButton::Left)) || on.key(ui, Key::Enter) {
                asked = Some(Asked::Open(id.clone()));
            }
            if on.key(ui, Key::Delete) || on.key(ui, Key::Backspace) {
                asked = Some(Asked::Forget(id));
            }
            asked = offers(cx, &row, &on, item, read).or(asked);
        }
        if shown.len() > rows || (self.all && shown.len() > ROWS) {
            let words = if self.all { "Fewer".to_owned() } else { format!("{} more", shown.len() - rows) };
            let mut link = pen.inside(INSET);
            link.y = mid(pen.y, start::SECTION, size::BUTTON);
            let does = if self.all { "Lists only the newest" } else { "Lists everything you had open" };
            if link.put(ui, |_| Button::new("home-more", &words, does).tone(Tone::Link).show(ui)) {
                self.all = !self.all;
            }
            pen.gap(start::SECTION);
            pen.put(ui, |w| start::rule(ui, w));
        }
        asked
    }

    /// The list has nothing of what was asked for.
    fn nothing(&mut self, cx: &mut Cx<'_, '_>, pen: &mut Pen) {
        const TALL: f32 = 10.0 * size::ROW;
        let ui = cx.ui;
        let foot = pen.y + TALL;
        let find = self.find.trim();
        let hit = if find.is_empty() {
            let words = format!("You had no {} open yet", SHOWS[self.show].0.to_lowercase());
            pen.put(ui, |w| feedback::empty(ui, "home-none", Icon::Clock, &words, "", Some(("Show everything", "Lists all you had open")), [w, TALL]))
        } else {
            let words = format!("Nothing you opened is called \u{201c}{find}\u{201d}");
            let act = ("Search every level and tag", "Goes to anything by its name", Bound::Shell(Command::CommandBar));
            pen.put(ui, |w| feedback::empty_keyed(ui, "home-none", Icon::Search, &words, "", Some(act), [w, TALL]))
        };
        pen.y = foot;
        if hit && find.is_empty() {
            self.show = 0;
        } else if hit {
            cx.studio.run_command(ui, cx.app, "command-bar", cx.actions);
        }
    }

    fn answer(&mut self, cx: &mut Cx<'_, '_>, asked: Asked, shown: &[&Item]) {
        match asked {
            Asked::Open(id) => cx.actions.push(Action::OpenWork { id, landed: false }),
            Asked::Forget(id) => {
                // The next one is picked, to take more off with one key.
                let at = shown.iter().position(|i| i.id() == id);
                let next = at.and_then(|n| shown.get(n + 1).or_else(|| shown.get(n.checked_sub(1)?)));
                self.picked = next.map(|i| i.id());
                if let Err(why) = cx.app.work_forget(&id) {
                    cx.app.error(why);
                }
            }
            Asked::Changes(package) => {
                if let Err(why) = cx.app.open_page(&format!("package:{package}")) {
                    cx.app.error(why);
                }
            }
            Asked::Reveal(path) => cx.actions.push(Action::RevealPath(path)),
        }
    }

    /// Whether the page is to ask where the disc is.
    fn run(&mut self, cx: &mut Cx<'_, '_>, act: Act, lead: Option<&Lead>, read: &Levels, plan: Option<&ContinuePlan>) -> bool {
        let ui = cx.ui;
        match act {
            Act::Carry => match cx.app.continue_session() {
                Ok(done) => {
                    self.refused = None;
                    if done.repository {
                        cx.app.show_library(Some(LibraryScope::Everything));
                    } else if done.opens() {
                        cx.app.leave_home();
                    }
                }
                Err(why) => self.refused = Some(why),
            },
            Act::Back => cx.app.leave_home(),
            Act::Open => {
                if let Some(item) = lead.and_then(|l| l.item.as_ref()) {
                    cx.actions.push(Action::OpenWork { id: item.id(), landed: false });
                }
            }
            Act::Alone => {
                let map = plan.and_then(|p| p.level.clone());
                let level = lead.and_then(|l| l.level.clone()).or_else(|| read.named(&map?).cloned());
                if let Some(level) = level {
                    level.go(cx);
                }
            }
            Act::Safe => cx.app.keep_safe_start(),
            Act::Leave => {
                cx.app.forget_held_session();
                self.refused = None;
            }
            Act::Find => return true,
            Act::Package => cx.studio.run_command(ui, cx.app, "open-package", cx.actions),
        }
        false
    }

    /// The session held, when it cannot simply be carried on with.
    fn trouble(&self, app: &App, read: &Levels, plan: &ContinuePlan) -> Option<Trouble> {
        let mut warn: Vec<String> = app.continue_failed().map(str::to_owned).or_else(|| self.refused.clone()).into_iter().collect();
        let leave = || press(Act::Leave, "get-started-forget", "Leave it", "Drops the last session. No file is changed");
        if let Some(gone) = plan.source.as_deref().filter(|s| !s.exists()) {
            let name = file_name(gone);
            let was = gone.parent().and_then(Path::file_name).map(|d| format!("It was in {}. ", d.to_string_lossy())).unwrap_or_default();
            return Some(Trouble {
                icon: How::Warning.icon(),
                words: format!("{name} is not where it was"),
                about: format!("{was}Your work is safe: it is in your packages, not on the disc."),
                warn,
                acts: vec![
                    press(Act::Find, "start-find", "Find it\u{2026}", "Asks where the disc is now"),
                    press(Act::Package, "home-trouble-package", "Open a package", "Your packages open without the disc"),
                    leave(),
                ],
            });
        }
        if !plan.ok() {
            let mut acts = vec![leave()];
            if plan.level.as_deref().is_some_and(|m| read.named(m).is_some()) {
                acts.insert(0, alone());
            }
            warn.splice(0..0, plan.blockers.iter().cloned());
            let about = "Your work is safe: it is in your packages.".to_owned();
            return Some(Trouble { icon: How::Warning.icon(), words: "What you had open cannot be opened again".to_owned(), about, warn, acts });
        }
        if !plan.interrupted {
            return None;
        }
        let more = along(app, plan).len();
        let name = held_name(app, plan);
        let open = if more == 0 { format!("{name} was open.") } else { format!("{name} and {more} more were open.") };
        warn.extend(plan.left_out.iter().map(|part| format!("Not opened: {part}")));
        Some(Trouble {
            icon: How::Warning.icon(),
            words: format!("{} stopped before you closed it", crate::brand::PRODUCT),
            about: format!("{open} Nothing you changed is lost."),
            warn,
            acts: vec![
                press(Act::Carry, "get-started-continue", "Carry on", format!("Opens what was open. {}", plan.check_line().1)),
                press(Act::Safe, "workspace-safe-start", "Start safe", "Starts with the usual layout and nothing open. What was open stays, under Needs you"),
                leave(),
            ],
        })
    }

    /// The session held, which checks out.
    fn held(&self, app: &mut App, read: &Levels, plan: &ContinuePlan, list: &[Item]) -> Lead {
        let level = plan.level.as_deref().and_then(|m| read.named(m)).cloned();
        let item = list.iter().find(|i| match &plan.package {
            Some(key) => i.kind == Kind::Level && i.entry == *key,
            None => i.kind == Kind::Level && i.entry.is_empty() && of_map(i, plan.level.as_deref()),
        });
        let mut acts = vec![press(Act::Carry, "get-started-continue", "Carry on", format!("Opens what you had open. {}", plan.check_line().1))];
        acts.extend(level.is_some().then(alone));
        let mut warn: Vec<String> = app.continue_failed().map(str::to_owned).or_else(|| self.refused.clone()).into_iter().collect();
        warn.extend(plan.left_out.iter().map(|part| format!("Not opened: {part}")));
        let names = along(app, plan);
        const NAMED: usize = 3;
        let mut along = names[..names.len().min(NAMED)].join(", ");
        if names.len() > NAMED {
            along.push_str(&format!(" and {} more", names.len() - NAMED));
        }
        Lead {
            title: item.map_or_else(|| held_name(app, plan), |i| i.title.clone()),
            about: item.map_or_else(|| format!("{}.", plan.line().replace(" \u{b7} ", ", ")), |i| about(i, level.as_ref())),
            said: item.map(|i| said_of(app, i)).unwrap_or_default(),
            icon: item.map_or(Icon::Level, icon_of),
            item: item.cloned(),
            level,
            warn,
            acts,
            along,
        }
    }

    /// What is open now, or was last, with no session of it held.
    fn newest(&self, app: &mut App, read: &Levels, list: &[Item]) -> Lead {
        let map = app.loaded_map().or_else(|| app.loaded_halo1()).map(str::to_owned);
        let open = open_now(app);
        // A tag opened alongside a level still belongs in the list below it.
        let item = if open {
            map.as_deref().map_or_else(|| list.first(), |map| list.iter().find(|i| i.kind == Kind::Level && of_map(i, Some(map))))
        } else {
            list.iter().find(|i| i.kind == Kind::Level).or_else(|| list.first())
        };
        let back = || press(Act::Back, "workspace-resume", "Carry on", "Goes back to what is open");
        let Some(item) = item else {
            let level = map.as_deref().and_then(|m| read.named(m)).cloned();
            let mut acts = vec![back()];
            acts.extend(level.is_some().then(alone));
            return Lead {
                title: map.map_or_else(|| "What you have open".to_owned(), |map| app.name_of_map(&map)),
                item: None,
                level,
                icon: if open && app.loaded_map().is_some() { Icon::Level } else { Icon::Open },
                about: "Open now, as you left it.".to_owned(),
                said: Vec::new(),
                warn: Vec::new(),
                acts,
                along: String::new(),
            };
        };
        let mut lead = self.one(app, read, item, true);
        if open {
            lead.acts[0] = back();
        }
        lead
    }

    /// One of the list, to open where it was left. `newest` is the last
    /// one there was.
    fn one(&self, app: &mut App, read: &Levels, item: &Item, newest: bool) -> Lead {
        let level = (!item.map.is_empty()).then(|| read.named(&item.map)).flatten().cloned();
        let mut acts = vec![press(Act::Open, "get-started-pick-up", if newest { "Carry on" } else { "Open it" }, "Opens it where you left it")];
        acts.extend((item.entry.is_empty() && level.is_some()).then(alone));
        Lead {
            title: item.title.clone(),
            about: about(item, level.as_ref()),
            said: said_of(app, item),
            icon: icon_of(item),
            item: Some(item.clone()),
            level,
            warn: Vec::new(),
            acts,
            along: String::new(),
        }
    }
}

/// Whether there is something open behind the page.
fn open_now(app: &App) -> bool {
    app.front_doc().is_some() || app.loaded_map().is_some()
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

fn said_of(app: &mut App, item: &Item) -> Vec<String> {
    app.work_said(item).iter().take(SAID).cloned().collect()
}

/// What the session held is called: its level by the level's name.
fn held_name(app: &App, plan: &ContinuePlan) -> String {
    match (&plan.package, &plan.level) {
        (None, Some(level)) => app.name_of_map(level),
        _ => plan.title(),
    }
}

/// What the session held had open besides its level or its package.
fn along(app: &App, plan: &ContinuePlan) -> Vec<String> {
    let title = plan.title();
    let mut names: Vec<String> = Vec::new();
    for (_, address, _) in app.held_links() {
        let name = frame::short_name(&address);
        if LinkPage::of(&address).is_none() && name != title && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// Its tooltip's last lines: where it is, what was done and where that is
/// kept.
fn note(app: &App, item: &Item, read: &Levels, done: &str) -> String {
    let mut lines = vec![item.words()];
    match item.kind {
        Kind::Tag => lines.push(item.key.trim_start_matches("tag:").to_owned()),
        _ => lines.extend(file(app, item, read)),
    }
    if !item.map.is_empty() {
        lines.push(if item.kind == Kind::Level { format!("Map file: {}", item.map) } else { format!("On {}", read.named(&item.map).map_or(&item.map, |l| &l.title)) });
    }
    if !done.is_empty() {
        lines.push(done.to_owned());
    }
    if !item.package.is_empty() && item.kind != Kind::Package {
        lines.push(format!("In {}", package_label(&item.package)));
    }
    if item.unsaved && done != "Not saved yet" {
        lines.push("Not saved yet".to_owned());
    }
    lines.join("\n")
}

/// The file it is in, where the system can show one.
fn file(app: &App, item: &Item, read: &Levels) -> Option<String> {
    if item.map.is_empty() || !item.entry.is_empty() {
        return None;
    }
    Some(read.named(&item.map)?.file(app)?.display().to_string())
}

/// The picture of its level, or a package's own.
fn picture(cx: &mut Cx<'_, '_>, item: &Item, read: &Levels) -> Option<Shown> {
    match item.kind {
        kind if kind.of_level() && item.entry.is_empty() => read.named(&item.map)?.shown(cx),
        Kind::Package | Kind::Level => {
            let id = if item.kind == Kind::Package { item.key.strip_prefix("package:")? } else { item.entry.as_str() };
            let pic = cx.app.package_picture(id)?.clone();
            let texture = cx.studio.map_list.picture(cx.gpu, &format!("home-package-{id}"), &pic)?;
            Some((texture, [pic.width, pic.height]))
        }
        _ => None,
    }
}

/// Recent work uses the two-line Home grid. The time stays at the end
/// when a narrow pane loses the change and then the place.
const RECENT: f32 = 2.0 * size::ROW;
const THUMB: [f32; 2] = [2.0 * size::TOOL, start::SECTION];
const PLACE: f32 = 13.0 * space::WORD;
const WHEN: f32 = 11.0 * space::WORD;

#[derive(Debug)]
struct Columns {
    name: (f32, f32),
    change: (f32, f32),
    place: (f32, f32),
    when: (f32, f32),
}

fn columns(width: f32) -> Columns {
    let name = INSET + THUMB[0] + INSET;
    let end = width - INSET;
    let time = (end - WHEN).max(name + size::FORM_LABEL_MIN + INSET).min(end);
    let when = (time, end - time);
    let place = if width >= size::FORM_W { (time - INSET - PLACE, PLACE) } else { (time, 0.0) };
    let room = (place.0 - INSET - name).max(0.0);
    if room < 2.0 * size::LEVEL_CARD + INSET {
        return Columns { name: (name, room), change: (place.0, 0.0), place, when };
    }
    let share = ((room - INSET) * 1.05 / (1.05 + 1.9)).round();
    Columns { name: (name, share), change: (name + share + INSET, room - share - INSET), place, when }
}

fn recent(ui: &Ui, row: &start::Was<'_>, width: f32) -> Touch {
    let detail = format!("{}\n{}", row.tip.note, row.when);
    let on = touch(ui, &label(row.tip.name, row.id), [width, RECENT], &row.tip.note(&detail));
    let selected = row.selected && row.focused;
    interact::copy_cursor_row(ui, &[row.tip.name, row.kind, row.said, row.package, row.when], Some(selected));
    let dl = theme::paint();
    let lit = selected || on.held;
    let face = if lit { t::SELECTED } else if row.selected { t::SELECTED_IDLE } else { on.ease(t::DOCUMENT, t::ROW_LIT, t::SELECTED) };
    fill(&dl, on.min, on.max, face);
    let [ink, label_ink, dim] = if lit { [t::ON_SELECTED, t::ON_SELECTED, t::ON_SELECTED_NOTE] } else { [t::TEXT, t::LABEL, t::DIM] };
    let [x, y] = on.min;
    if !lit {
        fill(&dl, [x, on.max[1] - BORDER], on.max, t::ROW_LINE);
    }
    parts::preview(ui, [x + INSET, mid(y, RECENT, THUMB[1])], THUMB, row.picture, row.icon);
    let c = columns(width);
    let star = if row.unsaved { "*" } else { "" };
    let top = mid(y, RECENT, LINE + size::CHECK);
    text(ui, &dl, x + c.name.0, top, LINE, c.name.1, ink, &format!("{}{star}", row.tip.name));
    {
        let _small = words::push_caption(ui);
        text(ui, &dl, x + c.name.0, top + LINE, size::CHECK, c.name.1, dim, row.kind);
    }
    text(ui, &dl, x + c.change.0, y, RECENT, c.change.1, label_ink, row.said);
    text(ui, &dl, x + c.place.0, y, RECENT, c.place.1, dim, row.package);
    let w = ui.calc_text_size(row.when)[0].min(c.when.1);
    text(ui, &dl, x + c.when.0 + c.when.1 - w, y, RECENT, w, dim, row.when);
    on.ring(ui, &dl, lit);
    on
}

/// The right-click menu of one of the list, just drawn.
fn offers(cx: &mut Cx<'_, '_>, id: &str, on: &Touch, item: &Item, read: &Levels) -> Option<Asked> {
    let ui = cx.ui;
    let _menu = menu::context(ui, id, on)?;
    let mut asked = None;
    if MenuRow::new("home-menu-open", "Open").does("Opens it where you left it").icon(Icon::Open).key(Bound::Own("Return")).show(ui) {
        asked = Some(Asked::Open(item.id()));
    }
    let package = if item.kind == Kind::Package { item.key.strip_prefix("package:").unwrap_or_default() } else { &item.package };
    let off = package.is_empty().then_some("No package has changes to it");
    if MenuRow::new("home-menu-changes", "Show changes").does("Opens the package that holds what you changed").icon(Icon::Package).off(off).show(ui) {
        asked = Some(Asked::Changes(package.to_owned()));
    }
    let file = file(cx.app, item, read);
    let words = host_shell::words::show_in_manager();
    let off = file.is_none().then_some("It is not a file of its own");
    if MenuRow::new("home-menu-files", words).does("Shows the disc or the folder it is in").icon(Icon::Folder).off(off).show(ui)
        && let Some(file) = file
    {
        asked = Some(Asked::Reveal(file));
    }
    if MenuRow::new("home-menu-forget", "Take off this list").does("Its files stay as they are").icon(Icon::Remove).key(Bound::Panel("Take it off the list")).show(ui) {
        asked = Some(Asked::Forget(item.id()));
    }
    asked
}

fn draw_trouble(ui: &Ui, pen: &mut Pen, trouble: &Trouble) -> Option<Act> {
    let mut inner = Pen { y: pen.y + ROUND, ..pen.inside(ROUND) };
    inner.put(ui, |w| start::outcome(ui, trouble.icon, &trouble.words, &trouble.about, w));
    for line in &trouble.warn {
        inner.gap(space::ICON);
        inner.tell(ui, t::WARN, line);
    }
    inner.gap(ROUND);
    let hit = acts(ui, &mut inner, &trouble.acts);
    pen.y = inner.y + ROUND;
    pen.put(ui, |w| start::rule(ui, w));
    hit
}

/// The buttons, the first of them the usual one.
fn acts(ui: &Ui, pen: &mut Pen, all: &[Press]) -> Option<Act> {
    let buttons: Vec<Button<'_>> = all
        .iter()
        .enumerate()
        .map(|(n, a)| {
            let button = Button::new(a.id, a.words, &a.does);
            if n == 0 { button.tone(Tone::Primary).key(Bound::Own("Return")) } else { button }
        })
        .collect();
    pen.button_row(ui, &buttons, false).map(|n| all[n].act)
}

/// Its words beside its picture, or under it where there is no room.
fn draw_lead(cx: &mut Cx<'_, '_>, pen: &mut Pen, lead: &Lead, read: &Levels) -> (Option<Act>, Option<Asked>) {
    let ui = cx.ui;
    let picture = match &lead.item {
        Some(item) => picture(cx, item, read),
        None => lead.level.as_ref().and_then(|l| l.shown(cx)),
    };
    let does = lead.acts[0].does.clone();
    let shot = Shot { id: "start-lead", tip: Tip::new(&lead.title, &does).key(Bound::Own("Return")), note: "", picture, icon: lead.icon, off: None };
    let star = if lead.item.as_ref().is_some_and(|i| i.unsaved) { "*" } else { "" };
    let (on, mut words) = parts::lead(ui, pen, &shot, &format!("{}{star}", lead.title), &lead.about);
    let mut hit = on.clicked.then_some(lead.acts[0].act);
    let asked = lead.item.as_ref().and_then(|item| offers(cx, "start-lead", &on, item, read));
    words.gap(space::WORD);
    for line in &lead.said {
        words.gap(GAP);
        let side = size::ICON - GAP;
        icon::draw_at(ui, fact_icon(line), [words.x, mid(words.y, size::ROW, side)], side, 1.0);
        let left = side + space::WORD;
        text(ui, &theme::paint(), words.x + left, words.y, size::ROW, words.w - left, t::TEXT, line);
        words.gap(size::ROW);
    }
    for line in &lead.warn {
        words.tell(ui, t::WARN, line);
        words.gap(space::ICON);
    }
    words.gap(GAP);
    words.y = words.y.max(on.max[1] - size::BUTTON);
    let row = words;
    hit = acts(ui, &mut words, &lead.acts).or(hit);
    if !lead.along.is_empty() {
        let along = format!("Opens with it: {}", lead.along);
        let taken: f32 = lead.acts.iter().map(|a| Button::new(a.id, a.words, "").natural(ui) + space::WORD).sum();
        if taken + ui.calc_text_size(&along)[0] <= row.w {
            let mut beside = Pen { x: row.x + taken, y: mid(row.y, size::BUTTON, ui.text_line_height()), w: row.w - taken };
            beside.tell(ui, t::DIM, &along);
        } else {
            words.gap(space::WORD);
            words.tell(ui, t::DIM, &along);
        }
    }
    parts::finish_lead(ui, pen, on.max[1].max(words.y));
    (hit, asked)
}

/// Nothing was open yet: a few levels to begin with.
pub(super) fn start_with(cx: &mut Cx<'_, '_>, pen: &mut Pen, read: &Levels, found: &ContentSummary) {
    let ui = cx.ui;
    let every = Button::new("get-started-more-levels", "Every level", "Every level of your discs and folders, and your packages");
    if pen.put(ui, |w| start::section_link(ui, "Where you were", &every, w)) {
        every_level(cx.app);
    }
    let mut inner = Pen { y: pen.y + ROUND, ..pen.inside(ROUND) };
    let first = read.first();
    if first.is_empty() {
        let words = match found.state() {
            StartState::Looking => "Looking in the disc folder\u{2026}".to_owned(),
            StartState::Installing => found.installing.as_ref().map(|(_, line)| format!("Being brought in: {line}")).unwrap_or_default(),
            _ => return,
        };
        inner.tell(ui, t::DIM, &words);
        pen.y = inner.y + ROUND;
        pen.put(ui, |w| start::rule(ui, w));
        return;
    }
    {
        let _bold = words::push_bold(ui);
        text(ui, &theme::paint(), inner.x, inner.y, LINE, inner.w, t::TEXT, "Start with one of these");
    }
    inner.gap(LINE + space::WORD);
    let fit = (((inner.w + space::WORD) / (SHOT + space::WORD)) as usize).clamp(1, SHOTS);
    let width = SHOT.min(inner.w);
    let height = (width * 9.0 / 16.0).round();
    let mut open = None;
    for (n, level) in first.iter().take(fit).enumerate() {
        let picture = level.shown(cx);
        let id = format!("get-started-recent-{}", level.id);
        let file = format!("Map file: {}", level.open.identity().1);
        let shot = Shot { id: &id, tip: Tip::new(&level.title, "Opens the level").note(&file), note: "", picture, icon: Icon::Level, off: None };
        let mut at = Pen { x: inner.x + n as f32 * (width + space::WORD), y: inner.y, w: width };
        if at.put(ui, |w| parts::shot(ui, &shot, [w, height], true)).clicked {
            open = Some(*level);
        }
    }
    end_at(ui, [inner.x, inner.y]);
    pen.y = inner.y + height + space::ICON + LINE + ROUND + BORDER;
    pen.put(ui, |w| start::rule(ui, w));
    if let Some(level) = open {
        level.go(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recent_columns_share_the_middle_after_the_fixed_widths() {
        let c = columns(886.0);
        assert_eq!(THUMB, [48.0, 28.0]);
        assert_eq!(c.name, (72.0, 204.0));
        assert_eq!(c.change, (288.0, 370.0));
        assert_eq!(c.place, (670.0, 104.0));
        assert_eq!(c.when, (786.0, 88.0));
        let narrow = columns(400.0);
        assert_eq!((narrow.change.1, narrow.place.1), (0.0, 0.0));
        assert_eq!(narrow.when, (300.0, 88.0));
    }

    #[test]
    fn the_switch_and_the_search_say_what_is_listed() {
        let tag = Item { title: "warthog.vehicle".into(), kind: Kind::Tag, group: "vehi".into(), map: "beavercreek".into(), ..Item::default() };
        let level = Item { title: "beavercreek".into(), kind: Kind::Level, map: "beavercreek".into(), package: "Snow".into(), ..Item::default() };
        assert!(shown_by(0, Kind::Film) && !(1..4).any(|n| shown_by(n, Kind::Film)));
        for kind in [Kind::Level, Kind::Tag, Kind::Package, Kind::GameType, Kind::Hud] {
            assert_eq!((1..4).filter(|n| shown_by(*n, kind)).count(), 1, "{kind:?}");
        }
        let name = "Beaver Creek";
        assert!(found_by("BEAVER", &tag, name) && found_by("beaver", &level, name), "a tag is found by its level");
        assert!(found_by("creek", &tag, name) && found_by("beavercreek", &tag, name), "by its name and by its file");
        assert!(found_by("snow beaver", &level, name) && !found_by("snow", &tag, name));
        assert!(found_by("", &tag, name));
    }

    #[test]
    fn it_says_when_in_a_row_and_in_a_sentence() {
        assert_eq!(when(now() - 25 * 60), "25 min ago");
        assert_eq!(when(now() - 60), "1 min ago");
        assert_eq!(
            ["Just now", "Yesterday", "20 minutes ago", "Monday", "12 December"].map(spoken),
            ["just now", "yesterday", "20 minutes ago", "on Monday", "on 12 December"]
        );
    }

    #[test]
    fn it_says_where_somebody_was_only_when_that_is_known() {
        let at = now() - 20 * 60;
        let mut item = Item { title: "beavercreek".into(), kind: Kind::Level, map: "beavercreek".into(), near: "the red base".into(), at, ..Item::default() };
        assert_eq!(about(&item, None), "You were at the red base, 20 minutes ago.");
        item.near.clear();
        assert_eq!(about(&item, None), "You had it open 20 minutes ago.");
        item.package = "Moonlit creek".into();
        assert_eq!(about(&item, None), "Moonlit creek. You had it open 20 minutes ago.");
        item.package.clear();
        item.at = 0;
        assert_eq!(when(item.at), "");
        assert_eq!(about(&item, None), "You had it open.");
        item.at = at;
        item.kind = Kind::Tag;
        item.group = "vehi".into();
        assert!(about(&item, None).ends_with(" on beavercreek. You had it open 20 minutes ago."), "{}", about(&item, None));
    }
}
