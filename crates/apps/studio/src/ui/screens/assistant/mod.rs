//! The assistant's pane (docs/apps/studio/assistant.md, "The panel"): the
//! conversations of what is open, the one that is read, and the box that is
//! typed in. It stands beside every page while it is out. What is said and
//! who answers is `crate::assistant`'s; this only shows it and hands on what
//! the owner does.
//!
//! ```text
//!   tools      Conversations   the name      New   Connections
//!   said.rs    what was said and done, asks.rs the questions
//!   say.rs     what waits, the labels, the box, Send or Stop
//! ```

mod asks;
mod connect;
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
use crate::ui::controls;
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::card::Shown;
use crate::ui::kit::field::TextField;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{self, Row};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::kit::{feedback, talk};
use crate::ui::shell::{Cx, Pane, Place, SharedPane};
use crate::ui::Studio;
use crate::viewport::Gpu;

/// How wide it starts.
const WIDE: f32 = 360.0;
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
                #[cfg(any(unix, windows))]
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
    /// Every conversation is listed, not only those of what is open.
    all: bool,
    /// The conversation whose name is being typed.
    renames: Option<(String, String)>,
    said: said::Said,
    say: say::Foot,
    asks: asks::Asks,
    connect: connect::Connect,
    /// The uses of tools that are folded open, by their ids.
    open: HashSet<String>,
    pictures: Pictures,
    /// The picture shown large.
    large: Option<PathBuf>,
    /// Why the last thing asked for did not happen.
    wrong: String,
    working: Option<&'static str>,
}

/// What of a conversation's map, or its tag, tells it from the others.
fn of(app: &App, c: &Conversation) -> String {
    let About { package, map, tag } = &c.about;
    let tag = tag.as_deref().map(|t| t.rsplit(['\\', ':']).next().unwrap_or(t).to_owned());
    tag.or_else(|| map.as_deref().map(|m| app.name_of_map(m))).or_else(|| package.as_deref().map(|p| app.package_name(p))).unwrap_or_default()
}

impl SharedPane for Assistant {
    fn pane(&self) -> Pane {
        Pane::new(ASSISTANT, "Assistant", Icon::Chat, Place::Right).size(WIDE).key(Bound::Shell(K::Row(ASSISTANT)))
    }

    fn beside(&self, app: &App, _: Page) -> bool {
        app.frame.assistant.out
    }

    fn note(&self, app: &App) -> Option<String> {
        app.assistant.wants_owner().then(|| "has something for you".to_owned()).or_else(|| self.working.map(str::to_owned))
    }

    fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        cx.app.assistant_follow();
        cx.app.frame.assistant.keys = cx.focused;
        if std::mem::take(&mut cx.app.frame.assistant.front) {
            self.say.take();
        }
        let shown = cx.app.assistant.shown.clone().filter(|id| cx.app.assistant.get(id).is_some());
        self.working = shown.as_deref().is_some_and(|id| cx.app.assistant.working(id)).then_some("working");
        let [x, y] = cx.ui.cursor_screen_pos();
        self.tools(cx, shown.as_deref());
        let [w, h] = [cx.room[0], (cx.room[1] - size::PANE_TOOLS).max(1.0)];
        if cx.app.assistant.connect {
            return self.connect.draw(cx, [w, h]);
        }
        self.connect.left();
        let foot = self.say.height(cx, w).min(h * 0.7);
        let room = [w, (h - foot).max(1.0)];
        match shown.as_deref() {
            Some(id) => self.conversation(cx, id, room),
            None => self.list(cx, room),
        }
        end_at(cx.ui, [x, y + size::PANE_TOOLS + room[1]]);
        self.foot(cx, shown.as_deref(), w);
        self.enlarged(cx);
    }
}

impl Assistant {
    fn tools(&mut self, cx: &mut Cx<'_, '_>, shown: Option<&str>) {
        let ui = cx.ui;
        let name = match shown.and_then(|id| cx.app.assistant.get(id)) {
            _ if cx.app.assistant.connect => "Connections".to_owned(),
            Some(c) => c.name(),
            None => "Conversations".to_owned(),
        };
        let right = 2.0 * size::TOOL + bar::NEXT + space::ICON;
        let room = (cx.room[0] - right - size::TOOL - 4.0 * space::ICON).max(1.0);
        let words = crate::theme::fit(ui, &name, room);
        bar::pane_tools(ui, cx.room[0], right, |end| match end {
            End::Left => {
                let back = cx.app.assistant.connect || shown.is_some();
                let does = "Lists the conversations about what is open";
                if Tool::new("assistant-list", if back { Icon::Back } else { Icon::List }, "Conversations", does).on(!back).show(ui) {
                    cx.app.assistant.connect = false;
                    cx.app.assistant.shown = None;
                }
                bar::next(ui);
                bar::said(ui, &words);
            }
            End::Right => {
                if Tool::new("assistant-new", Icon::New, "New conversation", "Begins one about what is open").show(ui) {
                    cx.app.assistant.connect = false;
                    cx.app.assistant_new();
                    self.say.take();
                }
                bar::next(ui);
                let does = "Who answers: your own Claude or Codex, signed in or with a key";
                if Tool::new("assistant-connect", Icon::Link, "Connections", does).on(cx.app.assistant.connect).show(ui) {
                    cx.app.assistant.connect ^= true;
                }
            }
        });
    }

    /// The conversations, those of what is open first.
    fn list(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2]) {
        let ui = cx.ui;
        let now = cx.app.assistant_about();
        let mine: HashSet<String> = cx.app.assistant.about(&now).0.iter().map(|c| c.id.clone()).collect();
        let (mut rows, others): (Vec<_>, Vec<_>) = listed(cx.app).into_iter().partition(|c| mine.contains(&c.id));
        let (own, more) = (rows.len(), others.len());
        if self.all || own == 0 {
            rows.extend(others);
        }
        if rows.is_empty() {
            let (words, hint) = match cx.app.assistant.loading() {
                true => ("Reading the conversations", ""),
                false => ("Ask about what is open, or say what to change", "It works on the open draft, and you can undo it"),
            };
            feedback::empty(ui, "assistant-none", Icon::Chat, words, hint, None, room);
            return;
        }
        let about = [now.package.as_deref().map(|p| cx.app.package_name(p)), now.map.as_deref().map(|m| cx.app.name_of_map(m))];
        let about = about.into_iter().flatten().next();
        scroll(ui, "##assistant-list", room, || {
            let mut group = None;
            for one in &rows {
                let its = mine.contains(&one.id);
                if group.replace(its) != Some(its) {
                    row::group(ui, if its { about.as_deref().unwrap_or("With nothing open") } else { "Others" });
                }
                self.listed(cx, one);
            }
            if more > 0 && own > 0 {
                let words = if self.all { "Fewer".to_owned() } else { format!("All, {more} more") };
                let [x, y] = ui.cursor_screen_pos();
                ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
                if Button::new("assistant-all", &words, "Lists the conversations about other maps and packages too").tone(Tone::Link).show(ui) {
                    self.all ^= true;
                }
            }
        });
    }

    fn listed(&mut self, cx: &mut Cx<'_, '_>, one: &Listed) {
        let ui = cx.ui;
        let Listed { id, name, note } = one;
        if let Some((_, typed)) = self.renames.as_mut().filter(|(of, _)| of == id) {
            let [x, y] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([x + space::EDGE, y]);
            let first = !ui.is_any_item_active();
            if first {
                ui.set_keyboard_focus_here();
            }
            let tip = Tip::new("Name", "What the conversation is called in the list. Return keeps it");
            TextField::new("assistant-name", tip, "Name", ui.content_region_avail()[0] - 2.0 * space::EDGE).show(ui, typed);
            if ui.is_item_deactivated() {
                let (id, typed) = (id.to_owned(), typed.clone());
                self.renames = None;
                if !ui.is_key_pressed(dear_imgui_rs::Key::Escape) {
                    self.wrong = cx.app.assistant_rename(&id, &typed).err().unwrap_or_default();
                }
            }
            return;
        }
        let key = format!("assistant-c-{id}");
        let working = cx.app.assistant.working(id);
        let news = cx.app.assistant.talk(id).is_some_and(|t| t.news || !t.asks.is_empty());
        let note = match (news, working) {
            (true, _) => "New",
            (_, true) => "Working",
            _ => note.as_str(),
        };
        let hit = Row::new(&key, name).list().icon(Icon::Chat).note(note).name_first().changed(news).does("Opens it, to read and go on with").show(ui);
        let more = format!("assistant-more-{id}");
        if let Some(_menu) = menu::context(ui, &more, &hit.at) {
            if MenuRow::new("assistant-rename", "Rename").does("Gives it another name in the list").show(ui) {
                self.renames = Some((id.clone(), name.clone()));
            }
            if MenuRow::new("assistant-delete", "Delete").does("Takes it off this computer. What it changed stays").icon(Icon::Delete).danger().show(ui) {
                self.wrong = cx.app.assistant_forget(id).err().unwrap_or_default();
            }
        }
        if hit.rename {
            self.renames = Some((id.clone(), name.clone()));
        } else if hit.clicked {
            cx.app.assistant_show(id);
            self.say.take();
        }
    }

    fn enlarged(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(path) = self.large.clone() else { return };
        let shown = self.pictures.on(cx.studio, cx.gpu, &path);
        let lost = self.pictures.lost(&path);
        let [w, h] = ui.main_viewport().work_size();
        let most = [(w * 0.9).max(180.0), (h * 0.9).max(180.0)];
        let mut want = true;
        controls::dialog(ui, LARGE, &mut want, [320.0, 200.0], most, || {
            let room = [ui.content_region_avail()[0], (most[1] - 80.0).max(1.0)];
            match shown {
                Some(shown) => talk::large(ui, shown, [(shown.1[0] as f32).min(most[0] - 40.0), room[1]]),
                None if lost => feedback::message(ui, feedback::Level::Warning, "The picture is not there any more", room[0]),
                None => ui.dummy([320.0, 200.0]),
            }
            false
        });
        if !want {
            self.large = None;
        }
    }
}

/// A conversation as the list has it.
struct Listed {
    id: String,
    name: String,
    /// What it is about, and when it was last used.
    note: String,
}

/// Those something was said in, the last used first.
fn listed(app: &App) -> Vec<Listed> {
    let now = dates::now();
    let mut all: Vec<&Conversation> = app.assistant.list.iter().filter(|c| !c.said_nothing()).collect();
    all.sort_by_key(|c| std::cmp::Reverse(c.used));
    let note = |c: &Conversation| [of(app, c), dates::ago(now, c.used)].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(", ");
    all.into_iter().map(|c| Listed { id: c.id.clone(), name: c.name(), note: note(c) }).collect()
}
