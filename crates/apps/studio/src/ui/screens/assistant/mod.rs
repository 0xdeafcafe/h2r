//! The assistant's pane (docs/apps/studio/assistant.md, "The panel"): the
//! conversations of what is open, the one that is read, and the box that is
//! typed in. It stands beside every page while it is out. What is said and
//! who answers is `crate::assistant`'s; this only shows it and hands on what
//! the owner does.
//!
//! ```text
//!   tools      Conversations   New   the name      Connections   Settings
//!   said.rs    what was said and done, asks.rs the questions, held.rs why
//!              an answer did not come
//!   first.rs   the same place before anything is said
//!   say.rs     what waits, the labels, the box, Send or Stop
//! ```

mod asks;
mod connect;
mod first;
mod held;
mod said;
mod say;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use crate::app::map_pack::Picture;
use crate::app::panes::ASSISTANT;
use crate::app::shell::Page;
use crate::app::shortcuts::Command as K;
use crate::app::{App, dates};
use crate::assistant::conversation::{About, Conversation};
use crate::assistant::list::{self, Found, Sign};
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::card::Shown;
use crate::ui::kit::field::{self, TextField};
use crate::ui::kit::rename::Draft;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Edge, Len, Pad};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row;
use crate::ui::kit::talk::states::{Chat, Mark};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::{feedback, talk};
use crate::ui::shell::{Cx, Pane, Place, SharedPane};
use crate::ui::Studio;
use crate::viewport::Gpu;

/// What the button that lists Guilty Spark's conversations does.
const HIS: &str = "What he was asked, and what he answered";
/// The head over the conversations of a level.
const GROUP: f32 = 20.0;
const LARGE: &str = "Picture###assistant-large";

/// The pictures of the conversation shown, read off the window's thread.
#[derive(Default)]
struct Pictures(HashMap<PathBuf, Read>);

enum Read {
    Coming(Receiver<Option<Arc<Picture>>>),
    /// None is one that does not read.
    Here(Option<Arc<Picture>>),
}

/// Their names on the GPU begin with this.
const ON_GPU: &str = "assistant/";

fn read(path: &Path) -> Option<Arc<Picture>> {
    let bytes = std::fs::read(path).ok()?;
    let picture = image::load_from_memory(&bytes).ok()?.into_rgba8();
    let (width, height) = picture.dimensions();
    Some(Arc::new(Picture { width, height, rgba: picture.into_raw() }))
}

impl Pictures {
    /// The picture at `path` on the GPU, once it is there.
    fn on(&mut self, studio: &mut Studio, gpu: &mut Gpu<'_>, path: &Path) -> Option<Shown> {
        let read = self.0.entry(path.to_owned()).or_insert_with(|| {
            let (tx, rx) = std::sync::mpsc::channel();
            let from = path.to_owned();
            let reads = std::thread::Builder::new().name("assistant-picture".into()).spawn(move || {
                let _ = tx.send(read(&from));
                crate::api::server::wake();
            });
            if reads.is_ok() { Read::Coming(rx) } else { Read::Here(None) }
        });
        if let Read::Coming(rx) = read {
            match rx.try_recv() {
                Ok(picture) => *read = Read::Here(picture),
                Err(TryRecvError::Disconnected) => *read = Read::Here(None),
                Err(TryRecvError::Empty) => {}
            }
        }
        let Read::Here(Some(picture)) = read else { return None };
        let id = studio.map_list.picture(gpu, &format!("{ON_GPU}{}", path.display()), picture)?;
        Some((id, [picture.width, picture.height]))
    }

    /// Whether it was looked for and does not read.
    fn lost(&self, path: &Path) -> bool {
        matches!(self.0.get(path), Some(Read::Here(None)))
    }

    fn clear(&mut self, studio: &mut Studio, gpu: &mut Gpu<'_>) {
        if !self.0.is_empty() {
            self.0.clear();
            studio.map_list.forget(gpu, ON_GPU);
        }
    }
}

#[derive(Default)]
pub(super) struct Assistant {
    /// The conversation that was read last, which the list keeps marked.
    here: Option<String>,
    finds: Finds,
    /// The conversation whose name is being typed.
    renames: Option<Draft<String>>,
    said: said::Said,
    say: say::Foot,
    first: first::First,
    asks: asks::Asks,
    connect: connect::Connect,
    /// The uses of tools that are folded open, by their ids.
    open: HashSet<String>,
    pictures: Pictures,
    /// The picture shown large.
    large: Option<PathBuf>,
    /// Why the last thing asked for did not happen.
    wrong: String,
}

/// What of a conversation's map, or its tag, tells it from the others.
fn of(app: &App, c: &Conversation) -> String {
    let About { package, map, tag } = &c.about;
    let tag = tag.as_deref().map(|t| t.rsplit(['\\', ':']).next().unwrap_or(t).to_owned());
    tag.or_else(|| map.as_deref().map(|m| app.name_of_map(m))).or_else(|| package.as_deref().map(|p| app.package_name(p))).unwrap_or_default()
}

impl SharedPane for Assistant {
    fn pane(&self) -> Pane {
        Pane::new(ASSISTANT, "Assistant", Icon::Chat, Place::Right).size_when_front(size::ASSISTANT_PANE).key(Bound::Shell(K::Row(ASSISTANT)))
    }

    fn beside(&self, app: &App, _: Page) -> bool {
        app.frame.assistant.out
    }

    fn note(&self, app: &App) -> Option<String> {
        if app.assistant.wants_owner() {
            Some("has something for you".to_owned())
        } else {
            app.assistant.shown.as_deref().is_some_and(|id| app.assistant.working(id)).then(|| "working".to_owned())
        }
    }

    fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        cx.app.assistant_follow();
        cx.app.frame.assistant.keys = cx.focused;
        if std::mem::take(&mut cx.app.frame.assistant.front) {
            self.say.take();
        }
        self.open.extend(std::mem::take(&mut cx.app.assistant.opens));
        let shown = cx.app.assistant.shown.clone().filter(|id| cx.app.assistant.get(id).is_some());
        let ui = cx.ui;
        let pane = Area::here(ui, cx.room);
        let mut dock = Dock::new(ui, pane);
        dock.top(size::PANE_TOOLS, |bar| self.tools(cx, shown.as_deref(), bar.width()));
        if cx.app.assistant.connect {
            return self.connect.draw(cx, dock.rest());
        }
        self.connect.left();
        let room = dock.rest();
        let mut dock = Dock::new(ui, room);
        if shown.is_some() {
            self.here.clone_from(&shown);
        }
        // There is nothing to type for before somebody can answer.
        let foot = (!self.nobody(cx, shown.as_deref())).then(|| {
            let height = self.say.height(cx, room).min(room.height() * 0.7);
            dock.cut(Edge::Bottom, Len::Is(height))
        });
        dock.fill(|room| match shown.as_deref() {
            Some(id) => self.conversation(cx, id, room),
            None => self.list(cx, room),
        });
        if let Some(foot) = foot {
            self.foot(cx, shown.as_deref(), foot, pane);
        }
        self.enlarged(cx);
    }
}

impl Assistant {
    fn tools(&mut self, cx: &mut Cx<'_, '_>, shown: Option<&str>, width: f32) {
        let ui = cx.ui;
        let name = match shown.and_then(|id| cx.app.assistant.get(id)) {
            _ if cx.app.assistant.connect => "Connections".to_owned(),
            Some(c) => c.name(),
            None => "Conversations".to_owned(),
        };
        let right = 2.0 * size::TOOL;
        bar::pane_bar(ui, "assistant-more-tools", width, right, |end, room| match end {
            End::Left => {
                let back = cx.app.assistant.connect || shown.is_some();
                let does = "Lists the conversations about what is open";
                if Tool::new("assistant-list", Icon::List, "Conversations", does).on(!back).show(ui) {
                    cx.app.assistant.connect = false;
                    cx.app.assistant.shown = None;
                }
                bar::next(ui);
                if Tool::new("assistant-new", Icon::New, "New conversation", "Begins one about what is open").show(ui) {
                    cx.app.assistant.connect = false;
                    cx.app.assistant_new();
                    self.say.take();
                }
                bar::gap(ui);
                let _bold = crate::ui::kit::words::push_bold(ui);
                let columns = [Len::Is(size::TOOL), Len::Is(size::TOOL), Len::Is(bar::strip_rule_width()), Len::REST];
                let title = layout::solve(&columns, room, 0.0).last().map_or(0.0, |(_, width)| *width);
                let words = crate::ui::kit::words::fit(ui, &name, title);
                bar::centred(ui, ui.text_line_height(), || crate::ui::kit::words::body(ui, &words));
            }
            End::Right => {
                let does = "Choose how Claude, Codex or Ollama connects";
                if Tool::new("assistant-connect", Icon::Link, "Connections", does).on(cx.app.assistant.connect).show(ui) {
                    cx.app.assistant.connect ^= true;
                }
                bar::next(ui);
                if Tool::new("assistant-settings", Icon::Settings, "Settings", "Open Settings to change permissions, skills and tools").show(ui)
                    && cx.app.open_page("settings").is_err()
                {
                    self.wrong = "Settings could not open".to_owned();
                }
            }
        });
    }

    /// The conversations, those of what is open first.
    fn list(&mut self, cx: &mut Cx<'_, '_>, room: Area) {
        let ui = cx.ui;
        let now = cx.app.assistant_about();
        let mine: HashSet<String> = cx.app.assistant.about(&now).0.iter().map(|c| c.id.clone()).collect();
        let his = cx.app.assistant.list.iter().filter(|c| c.spark && !c.said_nothing()).count();
        let shows = cx.app.spark.choices().chats;
        self.finds.look(cx.app);
        let rows = listed(cx.app, &mine, &self.finds);
        if rows.is_empty() && !self.finds.on() {
            return match cx.app.assistant.loading() {
                true => _ = feedback::empty(ui, "assistant-none", Icon::Chat, "Reading the conversations", "", None, room.size()),
                false => self.nothing_yet(cx, None, room),
            };
        }
        let about = [now.package.as_deref().map(|p| cx.app.package_name(p)), now.map.as_deref().map(|m| cx.app.name_of_map(m))];
        let about = about.into_iter().flatten().next();
        let mut dock = Dock::new(ui, room);
        dock.top(size::SEARCH + 2.0 * space::EDGE, |bar| {
            bar.pad(Pad::all(space::EDGE)).draw(ui, |field| {
                let tip = Tip::new("Find", "Shows the conversations whose name has these words, or in which they were said");
                field::search(ui, "assistant-find", tip, "Find in what was said", &mut self.finds.what, field.width());
            });
        });
        dock.fill(|room| room.scroll(ui, "##assistant-list", |column| {
            let mut group = None;
            for one in &rows {
                if group.replace(one.mine) != Some(one.mine) {
                    if !one.mine && rows[0].mine {
                        column.space(space::EDGE);
                    }
                    let words = if one.mine { about.as_deref().unwrap_or("With nothing open") } else { "Other levels" };
                    column.put(|_| row::group_height(ui, words, GROUP));
                }
                column.put(|width| self.listed(cx, one, width));
            }
            if rows.is_empty() {
                column.inset(Pad::sides(space::EDGE, 0.0), |none| {
                    none.put(|width| talk::says(ui, "None of the conversations has these words", t::DIM, width));
                });
            }
            if his > 0 {
                let words = if shows { "Hide Guilty Spark's chats".to_owned() } else { format!("Show Guilty Spark's chats, {his}") };
                column.inset(Pad { top: space::EDGE, ..Pad::sides(space::EDGE, 0.0) }, |tail| {
                    tail.put(|_| {
                        if Button::new("assistant-spark", &words, HIS).tone(Tone::Link).show(ui) {
                            self.list_his(cx.app, !shows);
                        }
                    });
                });
            }
        }));
    }

    /// Whether Guilty Spark's conversations are listed.
    fn list_his(&mut self, app: &mut App, on: bool) {
        self.wrong = app.spark.choose(|c| c.chats = on).err().map(|why| format!("The setting was not kept: {why}")).unwrap_or_default();
    }

    fn listed(&mut self, cx: &mut Cx<'_, '_>, one: &Listed, width: f32) {
        let ui = cx.ui;
        let Listed { id, name, line, note, mark, .. } = one;
        if let Some(draft) = self.renames.as_mut().filter(|draft| &draft.of == id) {
            let tip = Tip::new("Name", "What the conversation is called in the list. Return keeps it");
            let above = ((size::TWO_LINE_ROW - size::field()) * 0.5).floor();
            let renamed = layout::column_wide(ui, width, |column| {
                column.inset(Pad { left: space::EDGE, top: above, right: space::EDGE, bottom: above }, |field| field.put(|width| {
                    let field = TextField::new("assistant-name", tip, "Name", width);
                    draft.show_checked(ui, field, |name| cx.app.assistant_rename(id, name)).is_some()
                }))
            });
            if renamed {
                self.renames = None;
                self.wrong.clear();
            }
            return;
        }
        let key = format!("assistant-c-{id}");
        let more = format!("assistant-more-{id}");
        let here = self.here.as_ref() == Some(id);
        let hit = Chat { id: &key, more: &more, mark: *mark, name, line, note, here }.show(ui, width);
        let asked = hit.more || hit.at.asks_menu(ui);
        if let Some(_menu) = menu::context_at(ui, &more, hit.at.rect(), asked) {
            if MenuRow::new("assistant-rename", "Rename").key(Bound::Own("F2")).does("Gives it another name in the list").show(ui) {
                self.renames = Some(Draft::new(id.clone(), name));
            }
            if MenuRow::new("assistant-delete", "Delete").does("Takes it off this computer. What it changed stays").icon(Icon::Delete).danger().show(ui) {
                self.wrong = cx.app.assistant_forget(id).err().unwrap_or_default();
            }
        }
        if crate::ui::kit::rename::requested(ui, &hit.at) {
            self.renames = Some(Draft::new(id.clone(), name));
        } else if hit.at.clicked {
            cx.app.assistant_show(id);
            self.say.take();
        }
    }

    fn enlarged(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(path) = self.large.clone() else { return };
        let shown = self.pictures.on(cx.studio, cx.gpu, &path);
        let lost = self.pictures.lost(&path);
        let mut want = true;
        crate::ui::kit::dialog::Dialog::new(LARGE).preview().show(ui, &mut want, |d| {
            d.body(|| {
                let room = [d.width(), d.preview_height()];
                match shown {
                    Some(shown) => talk::large(ui, shown, room),
                    None if lost => feedback::message(ui, feedback::Level::Warning, "The picture is not there any more", room[0]),
                    None => { Area::here(ui, room).draw(ui, |_| {}); }
                }
            });
            d.dismiss()
        });
        if !want {
            self.large = None;
        }
    }
}

/// What the list is searched for, and what that found. What was said is read
/// again only once there is something new in it.
#[derive(Default)]
struct Finds {
    what: String,
    /// What was found, for which words, when so much had been said.
    of: (String, u64),
    found: HashMap<String, Found>,
}

impl Finds {
    fn on(&self) -> bool {
        !self.what.trim().is_empty()
    }

    fn look(&mut self, app: &App) {
        if !self.on() {
            self.found.clear();
            self.of = Default::default();
            return;
        }
        let said = app.assistant.list.iter().map(|c| c.entries.len() as u64 + c.used).fold(0, u64::wrapping_add);
        if self.of.0 == self.what && self.of.1 == said {
            return;
        }
        self.of = (self.what.clone(), said);
        self.found = app.assistant.list.iter().filter_map(|c| Some((c.id.clone(), list::finds(c, self.what.trim())?))).collect();
    }

    /// The line to show of conversation `c`: what it stands at, or where the
    /// words were said. None when they were not.
    fn line(&self, app: &App, c: &Conversation) -> Option<String> {
        let stands = || list::line(c, app.assistant.talk(&c.id));
        if !self.on() {
            return Some(stands());
        }
        match self.found.get(&c.id)? {
            Found::Name => Some(stands()),
            Found::Line(line) => Some(line.clone()),
        }
    }
}

/// A conversation as the list has it.
struct Listed {
    id: String,
    name: String,
    /// It is about what is open.
    mine: bool,
    mark: Mark,
    /// What it waits for or did last.
    line: String,
    /// What it is about, and when it was last used.
    note: String,
}

/// Whether the list has nothing in it.
fn none_listed(app: &App) -> bool {
    let his = app.spark.choices().chats;
    !app.assistant.list.iter().any(|c| !c.said_nothing() && (his || !c.spark))
}

/// Those something was said in and `finds` has: first the ones about what is
/// open, which are `mine`, and of each the last used first. Guilty Spark's are
/// left out until they are asked for.
fn listed(app: &App, mine: &HashSet<String>, finds: &Finds) -> Vec<Listed> {
    let now = dates::now();
    let his = app.spark.choices().chats;
    let mut all: Vec<&Conversation> = app.assistant.list.iter().filter(|c| !c.said_nothing() && (his || !c.spark)).collect();
    all.sort_by_key(|c| (!mine.contains(&c.id), std::cmp::Reverse(c.used)));
    let one = |c: &Conversation| {
        let mine = mine.contains(&c.id);
        // The head over them says the level already.
        let about = if mine && c.about.tag.is_none() { String::new() } else { of(app, c) };
        let note = [about, dates::ago(now, c.used)].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(", ");
        let mark = match list::sign(app.assistant.talk(&c.id)) {
            Sign::Wants => Mark::Dot(t::GOLD),
            Sign::News => Mark::Dot(t::LINK),
            Sign::Working => Mark::Ring,
            Sign::Quiet => Mark::None,
        };
        Some(Listed { id: c.id.clone(), name: c.name(), mine, mark, line: finds.line(app, c)?, note })
    };
    all.into_iter().filter_map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::conversation::Entry;
    use crate::assistant::wire::Message;

    fn chat(id: &str, said: &str, map: Option<&str>, used: u64) -> Conversation {
        let mut c = Conversation { id: id.into(), title: format!("The {id}"), used, ..Conversation::default() };
        c.about.map = map.map(str::to_owned);
        c.entries.push(Entry::You { message: Message::text(said), turn: None });
        c.entries.push(Entry::Said { id: "s".into(), text: format!("Done with {id}.") });
        c
    }

    #[test]
    fn the_list_has_this_level_first_and_a_search_leaves_what_has_the_words() {
        let mut app = App::new();
        for c in [chat("sea", "Light the wall", Some("zanzibar"), 30), chat("base", "Add rocks", None, 20), chat("sky", "A red evening", None, 25)] {
            app.assistant.show_tour_conversation(c, None);
        }
        let mine: HashSet<String> = ["base", "sky"].map(str::to_owned).into();
        let mut finds = Finds::default();
        finds.look(&app);
        let ids = |finds: &Finds| listed(&app, &mine, finds).into_iter().map(|l| (l.id, l.mine)).collect::<Vec<_>>();
        assert_eq!(ids(&finds), [("sky".into(), true), ("base".into(), true), ("sea".to_owned(), false)]);
        finds.what = "rocks".into();
        finds.look(&app);
        assert_eq!(ids(&finds), [("base".to_owned(), true)]);
        assert_eq!(listed(&app, &mine, &finds)[0].line, "Add rocks", "it shows where they were said");
        finds.what = "nowhere".into();
        finds.look(&app);
        assert!(ids(&finds).is_empty() && finds.on());
        finds.what.clear();
        finds.look(&app);
        assert_eq!(ids(&finds).len(), 3);
    }
}
