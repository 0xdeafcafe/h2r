//! What was said and done, from the first message down
//! (docs/apps/studio/assistant.md, "The panel").
//!
//! An entry outside the scroll view keeps its measured height. While the end
//! is in view it stays there as more comes. A turn of the wheel leaves it and
//! a text that comes in lumps is shown at an even speed.

use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

use dear_imgui_rs::{Key, MouseButton, Ui};
use serde_json::Value;

use crate::app::App;
use crate::assistant::conversation::{Changed, Conversation, Entry, Went, Yours};
use crate::assistant::wire::clip;
use crate::assistant::says;
use crate::ui::interact;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Column, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::popup_anchor::Rect;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::{markdown, talk, words};
use crate::ui::shell::Cx;

use super::{Assistant, Pictures};

/// Rows of a change that show before the rest is asked for.
const ROWS: usize = 6;
/// The longest a tool's own words are when they are folded open.
const SHOWN: usize = 6000;
/// How many characters a second a text comes in at the least, and what part
/// of those that wait.
const SPEED: (f32, f32) = (60.0, 6.0);

#[derive(Default)]
pub(super) struct Said {
    /// The conversation these are of.
    of: String,
    /// Each entry's look, in short, and how tall it was drawn so.
    tall: Vec<(u64, f32)>,
    /// Height without the space above a short conversation.
    content: f32,
    follow: bool,
    /// How far down it was at the last frame.
    was: f32,
    /// Frames in which a part that was just opened does not move the page.
    hold: u8,
    /// The text that is coming, and how many of its characters show.
    coming: Option<(String, f32)>,
}

/// What the owner did in it, done once it is drawn.
pub(super) enum Do {
    Edit(usize),
    Copy(String),
    Fold(String),
    Large(PathBuf),
    Keep(String),
    Undo(String),
    Yours(String),
    Review(u64),
}

/// How many characters show after `dt` seconds more, of `all`.
fn shows(now: f32, all: usize, dt: f32) -> f32 {
    let left = (all as f32 - now).max(0.0);
    (now + (left * SPEED.1).max(SPEED.0) * dt).min(all as f32)
}

/// The first `n` characters of `text`.
fn first(text: &str, n: usize) -> &str {
    text.char_indices().nth(n).map_or(text, |(at, _)| &text[..at])
}

/// `with` as it is read, and nothing for nothing.
fn pretty(with: &Value) -> String {
    match with {
        Value::Null => String::new(),
        Value::Object(o) if o.is_empty() => String::new(),
        Value::String(s) => s.clone(),
        other => serde_json::to_string_pretty(other).unwrap_or_default(),
    }
}

/// What an entry's height hangs on.
fn look(e: &Entry, width: f32, open: &HashSet<String>, shows: usize, foot: bool) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (width.to_bits(), foot, std::mem::discriminant(e)).hash(&mut h);
    match e {
        Entry::You { message, .. } => (message.text.len(), message.pictures.len(), message.files.len()).hash(&mut h),
        Entry::Said { text, .. } => (text.len(), shows).hash(&mut h),
        Entry::Used { id, went, text, pictures, changed, yours, .. } => {
            (*went as u8, text.len(), pictures.len()).hash(&mut h);
            [id.clone(), card(id), rows(id)].map(|key| open.contains(&key)).hash(&mut h);
            changed.as_ref().map(|c| (c.rows.len(), c.kept, c.undone, c.review, c.comparison.is_some(), c.refused.is_some())).hash(&mut h);
            yours.as_ref().map(|y| y.done).hash(&mut h);
        }
        Entry::Note { text, .. } => text.len().hash(&mut h),
    }
    h.finish()
}

/// What [`Assistant::open`] calls a change's card, and all of its rows.
fn card(id: &str) -> String {
    format!("{id}/card")
}

fn rows(id: &str) -> String {
    format!("{id}/rows")
}

/// `text` as it is read: the steps Guilty Spark follows are a plain list.
fn read(text: &str) -> std::borrow::Cow<'_, str> {
    spark_guide::steps::shown(text, |block| serde_json::from_str(block))
}

/// The words of the answer that ends at entry `n`.
fn answer(entries: &[Entry], n: usize) -> String {
    let from = entries[..=n].iter().rposition(|e| matches!(e, Entry::You { .. })).map_or(0, |at| at + 1);
    let said = entries[from..=n].iter().filter_map(|e| match e {
        Entry::Said { text, .. } => Some(read(text.trim())),
        _ => None,
    });
    said.collect::<Vec<_>>().join("\n\n")
}

impl Said {
    /// To the end, where it stays as more comes.
    pub(super) fn to_end(&mut self) {
        (self.follow, self.hold) = (true, 0);
    }

    /// Begins with conversation `c`, all of whose words show at once. False
    /// when it is the one already here.
    fn begin(&mut self, c: &Conversation) -> bool {
        if self.of == c.id {
            return false;
        }
        *self = Self { of: c.id.clone(), follow: true, ..Self::default() };
        self.coming = last_said(c).map(|(id, text)| (id.to_owned(), text.chars().count() as f32));
        true
    }

    /// Lets more of the text that is coming show, and says how much of it.
    fn come(&mut self, ui: &Ui, c: &Conversation) -> Option<(String, usize)> {
        let (id, text) = last_said(c)?;
        let all = text.chars().count();
        let now = match &self.coming {
            Some((of, now)) if of == id => *now,
            _ => 0.0,
        };
        let now = shows(now, all, ui.io().delta_time().min(0.1));
        if now < all as f32 {
            crate::perf::keep_drawing("assistant");
        }
        self.coming = Some((id.to_owned(), now));
        Some((id.to_owned(), now as usize))
    }
}

fn last_said(c: &Conversation) -> Option<(&str, &str)> {
    c.entries.iter().rev().find_map(|e| match e {
        Entry::Said { id, text } => Some((id.as_str(), text.as_str())),
        _ => None,
    })
}

/// What the entries are drawn with.
struct Page<'a, 'g> {
    ui: &'a Ui,
    app: &'a App,
    studio: &'a mut crate::ui::Studio,
    gpu: &'a mut crate::viewport::Gpu<'g>,
    pictures: &'a mut Pictures,
    open: &'a HashSet<String>,
    todo: Vec<Do>,
}

impl Assistant {
    /// Conversation `id` in `room`, with what it asks at its end.
    pub(super) fn conversation(&mut self, cx: &mut Cx<'_, '_>, id: &str, room: Area) {
        let ui = cx.ui;
        let Some(c) = cx.app.assistant.get(id) else { return };
        if self.said.begin(c) {
            self.pictures.clear(cx.studio, cx.gpu);
        }
        let working = cx.app.assistant.working(id);
        let asked = self.asks.any(cx.app, id);
        if c.entries.is_empty() && !asked {
            return self.nothing_yet(cx, id, room.size());
        }
        let shows = self.said.come(ui, c);
        let following = self.said.follow;
        let mut dock = Dock::new(ui, room);
        let newest = (!following).then(|| dock.cut(Edge::Bottom, Len::Is(size::button() + 2.0 * space::WORD)));
        let transcript = dock.rest();
        let height = transcript.height();
        let mut todo = Vec::new();
        let mut asks = Ok(());
        transcript.scroll(ui, "##assistant-said", |column| {
            let at = ui.scroll_y();
            let end = at >= ui.scroll_max_y() - 1.0;
            self.said.hold = self.said.hold.saturating_sub(1);
            if at < self.said.was - 1.0 && !end {
                self.said.follow = false;
            } else if end && self.said.hold == 0 {
                self.said.follow = true;
            }
            self.said.was = at;
            // Pad above short conversations only. Re-measure without that
            // padding, so extra space never becomes part of the scroll range.
            let pad = if self.said.content > 0.0 { (height - self.said.content).max(0.0) } else { 0.0 };
            column.put(|width| {
                ui.group(|| {
                    layout::column_wide(ui, width, |transcript| {
                        transcript.space(pad);
                        transcript.inset(Pad::all(space::LEVEL_CARD_INSET), |body| {
                            body.gap(space::LEVEL_CARD_GAP);
                            todo = self.entries(cx, id, working, shows.as_ref(), body);
                            if asked {
                                asks = body.put(|width| self.asks.draw(cx, id, width));
                            }
                        });
                    });
                });
            });
            self.said.content = (ui.item_rect_size()[1] - pad).max(0.0);
            if (pad - (height - self.said.content).max(0.0)).abs() > 0.5 {
                crate::perf::keep_drawing("assistant");
            }
            if self.said.follow {
                ui.set_scroll_y((self.said.content - height).max(0.0));
            }
        });
        if let Some(newest) = newest.filter(|_| !self.said.follow) {
            let button = Button::new("assistant-newest", "Newest", "Goes to the end, and stays there as more comes").icon(Icon::ToEnd);
            let size = [button.natural(ui), size::button()];
            if newest.stick(Stick::Centre, size).draw(ui, |area| button.width(area.width()).show(ui)).unwrap_or_default() {
                self.said.to_end();
            }
        }
        if following != self.said.follow {
            crate::perf::keep_drawing("assistant");
        }
        if let Err(why) = asks {
            self.wrong = why;
        }
        for one in todo {
            self.act(cx, id, one);
        }
    }

    fn entries(&mut self, cx: &mut Cx<'_, '_>, id: &str, working: bool, shows: Option<&(String, usize)>, body: &mut Column<'_>) -> Vec<Do> {
        let ui = cx.ui;
        let mut page = Page { ui, app: &*cx.app, studio: &mut *cx.studio, gpu: &mut *cx.gpu,
            pictures: &mut self.pictures, open: &self.open, todo: Vec::new() };
        let entries = cx.app.assistant.get(id).map(|c| c.entries.as_slice()).unwrap_or_default();
        self.said.tall.resize(entries.len(), (0, 0.0));
        for (n, e) in entries.iter().enumerate() {
            let turn_ends = matches!(entries.get(n + 1), Some(Entry::You { .. })) || (n + 1 == entries.len() && !working);
            let part = match (shows, e) {
                (Some((of, n)), Entry::Said { id, .. }) if of == id => *n,
                _ => usize::MAX,
            };
            body.put(|width| {
                let look = look(e, width, page.open, part, turn_ends);
                let (was, tall) = self.said.tall[n];
                let cached = Area::here(ui, [width, tall]);
                let (min, max) = cached.corners();
                if was == look && !ui.is_rect_visible_min_max(min, max) {
                    cached.draw(ui, |_| {});
                    return;
                }
                page.entry(n, e, part, width);
                let mut max = max;
                max[1] = ui.item_rect_max()[1];
                self.said.tall[n] = (look, (max[1] - min[1]).max(0.0));
                if turn_ends && matches!(e, Entry::Said { .. }) {
                    page.copy(n, entries, Rect { min, max });
                }
            });
        }
        page.todo
    }

    /// A conversation nothing was said in.
    fn nothing_yet(&mut self, cx: &mut Cx<'_, '_>, id: &str, room: [f32; 2]) {
        let choice = cx.app.assistant.get(id).map(|c| c.choice).unwrap_or_default();
        let standing = cx.app.assistant_standing(choice);
        use crate::assistant::connect::Standing;
        let (words, act) = match standing {
            Standing::Ready(_) | Standing::Looking => ("Ask about what is open, or say what to change".to_owned(), None),
            Standing::Missing => (format!("{} is not on this computer", choice.label()), Some(("Connections\u{2026}", "Shows who can answer here, and how to get them"))),
            Standing::SignedOut => (format!("{} is not signed in", choice.label()), Some(("Connections\u{2026}", "Shows who can answer here, and how to sign in"))),
            Standing::Asleep => (format!("{} is not running. Open it, and it can answer", choice.label()), Some(("Connections\u{2026}", "Shows how each of them stands"))),
            Standing::NoModel => (format!("{} has no model that can answer", choice.label()), Some(("Connections\u{2026}", "Shows the model it can download"))),
        };
        if feedback::empty(cx.ui, "assistant-first", Icon::Chat, &words, "", act, room) {
            cx.app.assistant.connect = true;
        }
    }

    fn act(&mut self, cx: &mut Cx<'_, '_>, id: &str, what: Do) {
        let went = match what {
            Do::Edit(at) => cx.app.assistant_edit(id, at).map(|()| self.say.take()),
            Do::Copy(words) => {
                interact::set_system_text(cx.ui, &words);
                Ok(())
            }
            Do::Fold(key) => {
                if !self.open.remove(&key) {
                    self.open.insert(key);
                }
                if self.said.content > cx.room[1] {
                    (self.said.follow, self.said.hold) = (false, 3);
                }
                Ok(())
            }
            Do::Large(path) => {
                self.large = Some(path);
                Ok(())
            }
            Do::Keep(used) => cx.app.assistant_keep(id, &used),
            Do::Undo(used) => cx.app.assistant_undo(id, &used),
            Do::Yours(used) => {
                cx.app.assistant_do_yours(id, &used);
                Ok(())
            }
            Do::Review(item) => cx.app.review_open(item),
        };
        self.wrong = went.err().unwrap_or_default();
    }
}

impl Page<'_, '_> {
    /// Entry `n`, of which `part` characters show, at the cursor. The cursor
    /// is left under it.
    fn entry(&mut self, n: usize, e: &Entry, part: usize, width: f32) {
        let ui = self.ui;
        match e {
            Entry::You { message, .. } => {
                let key = format!("assistant-you-{n}");
                let files: Vec<String> = message.files.iter().map(|f| f.file_name().unwrap_or_default().to_string_lossy().into_owned()).collect();
                let mut said = message.text.trim().to_owned();
                if !files.is_empty() {
                    said.push_str(&format!("\n{}", files.join(", ")));
                }
                layout::column_wide(ui, width, |entry| {
                    let on = entry.inset(Pad { left: size::CHIP, ..Pad::default() }, |body| {
                        body.put(|width| talk::yours(ui, &key, if said.is_empty() { "A picture" } else { &said }, width))
                    });
                    if !message.pictures.is_empty() {
                        entry.put(|width| self.pictures(&key, &message.pictures, width));
                    }
                    let anchor = Rect { min: on.min, max: on.max };
                    if let Some(_menu) = menu::context_at(ui, &key, anchor, on.clicked || on.asks_menu(ui)) {
                        let off = self.app.assistant.working(self.app.assistant.shown.as_deref().unwrap_or_default()).then_some("It is still working: stop it first");
                        let does = "Goes back to before this message, to change it and send it again. What was changed since stays";
                        if MenuRow::new("assistant-edit", "Edit and send again").does(does).off(off).show(ui) {
                            self.todo.push(Do::Edit(n));
                        }
                        if MenuRow::new("assistant-copy", "Copy").does("Puts its words on the clipboard").icon(Icon::Copy).show(ui) {
                            self.todo.push(Do::Copy(message.text.clone()));
                        }
                    }
                });
            }
            Entry::Said { text, .. } => {
                if let Some(code) = markdown::show(ui, &format!("assistant-said-{n}"), first(&read(text), part), width) {
                    self.todo.push(Do::Copy(code));
                }
            }
            Entry::Used { id, tool, with, went, text, pictures, changed, yours, .. } => {
                layout::column_wide(ui, width, |entry| {
                    if let Some(changed) = changed {
                        entry.put(|width| self.changed(id, changed, with, *went, text, width));
                    } else if !yours.as_ref().is_some_and(Yours::needs_make) {
                        entry.put(|width| self.used(id, tool, with, *went, text, width));
                    }
                    if !pictures.is_empty() {
                        entry.put(|width| self.pictures(id, pictures, width));
                    }
                    if let Some(yours) = yours {
                        entry.space(space::ICON);
                        entry.put(|width| self.yours(id, yours, width));
                    }
                });
            }
            Entry::Note { text, bad } => {
                feedback::explain(ui, if *bad { Level::Error } else { Level::Info }, text, width);
            }
        }
    }

    /// Copies the whole answer that ends at entry `n`.
    fn copy(&mut self, n: usize, entries: &[Entry], bounds: Rect) {
        let ui = self.ui;
        let ask = ui.is_window_hovered() && ui.is_mouse_hovering_rect(bounds.min, bounds.max) && ui.is_mouse_clicked(MouseButton::Right)
            || ui.is_item_focused() && (ui.is_key_pressed(Key::Menu) || ui.io().key_shift() && ui.is_key_pressed(Key::F10));
        let id = format!("assistant-copy-{n}");
        if let Some(_menu) = menu::context_at(ui, &id, bounds, ask)
            && MenuRow::new(&id, "Copy the answer").does("Puts its words on the clipboard").icon(Icon::Copy).show(ui)
        {
            self.todo.push(Do::Copy(answer(entries, n)));
        }
    }

    fn pictures(&mut self, key: &str, all: &[PathBuf], width: f32) {
        layout::column_wide(self.ui, width, |pictures| {
            pictures.space(space::ICON);
            pictures.gap(space::ICON);
            for (n, path) in all.iter().enumerate() {
                let shown = self.pictures.on(self.studio, self.gpu, path);
                let hit = pictures.put(|width| talk::picture(self.ui, &format!("{key}-picture-{n}"), shown, width));
                if hit {
                    self.todo.push(Do::Large(path.clone()));
                }
            }
        });
    }

    /// One use of a tool: a line, and under it, folded open, what it was
    /// given and what it said.
    fn used(&mut self, id: &str, tool: &str, with: &Value, went: Went, text: &str, width: f32) {
        let ui = self.ui;
        let open = self.open.contains(id);
        let line = says::line(tool, with);
        let key = format!("assistant-used-{id}");
        let row = Row::new(&key, &line).tree(0, Some(open));
        let row = match went {
            Went::Working => row.icon(Icon::Clock).note("Working"),
            Went::Well => row.dim(true).pitch(size::ICON),
            Went::Badly => row.icon(Icon::Warning).note("Did not work"),
            Went::Refused => row.icon(Icon::Lock).note("Not done"),
        };
        let hit = row.does("Folds open: what it was given, and what came back").show_width(ui, width);
        if hit.clicked || hit.fold.is_some() {
            self.todo.push(Do::Fold(id.to_owned()));
        }
        if !open {
            return;
        }
        Self::details(ui, &key, tool, with, text, width, &mut self.todo);
    }

    fn details(ui: &Ui, key: &str, tool: &str, with: &Value, text: &str, width: f32, todo: &mut Vec<Do>) {
        layout::column_wide(ui, width, |details| {
            details.space(space::ICON);
            details.gap(space::ICON);
            for (n, (head, said)) in [(tool, pretty(with)), ("What came back", text.to_owned())].into_iter().enumerate() {
                if said.trim().is_empty() {
                    continue;
                }
                if details.put(|width| markdown::code(ui, &format!("{key}-{n}"), head, &clip(&said, SHOWN), width)) {
                    todo.push(Do::Copy(said));
                }
            }
        });
    }

    /// One edit batch has one verdict. A failed trial must never offer
    /// Accept for the rows that happened to pass it.
    fn changed(&mut self, id: &str, c: &Changed, with: &Value, went: Went, text: &str, width: f32) {
        let ui = self.ui;
        let over = c.kept || c.undone;
        let count = match c.rows.len() {
            1 => "1 change".to_owned(),
            n => format!("{n} changes"),
        };
        let subject = if let Some(level) = c.subject.strip_prefix("map:") {
            self.app.name_of_map(level)
        } else if c.subject.is_empty() {
            with["label"].as_str().unwrap_or(if c.review.is_some() { "Waiting for review" } else { "Draft edit" }).to_owned()
        } else {
            c.subject.rsplit([':', '\\', '/']).next().unwrap_or_default().replace('_', " ")
        };
        let open = self.open.contains(id);
        let header = |title: &str, w: f32, todo: &mut Vec<Do>| {
            let key = format!("assistant-used-{id}");
            let note = if c.undone { "Taken back" } else if c.rows.is_empty() { "" } else { &count };
            let icon = if c.undone { Icon::Undo } else { Icon::Level };
            let row = {
                let _bold = words::push_bold(ui);
                Row::new(&key, title).pitch(size::ICON).icon(icon).note(note).does("Show the request and its result").show_width(ui, w)
            };
            if row.clicked || row.at.key(ui, if open { Key::LeftArrow } else { Key::RightArrow }) {
                todo.push(Do::Fold(id.to_owned()));
            }
            if open {
                Self::details(ui, &key, "Request", with, text, w, todo);
            }
        };
        let mut todo = Vec::new();
        if let Some(reason) = c.reason() {
            talk::card(ui, width, t::WARN, |w| {
                header(&format!("{subject} refused"), w, &mut todo);
                let why = if reason.contains(['\\', '{']) || reason.contains("field \"") {
                    "A value does not fit the draft. Nothing was changed.".into()
                } else {
                    crate::plain::said(reason)
                };
                words::paragraph(ui, &why, t::DIM, w);
                tips::last(ui, &Tip::new("Nothing changed", reason));
            });
            self.todo.extend(todo);
            return;
        }
        if over && !self.open.contains(&card(id)) {
            let key = format!("assistant-card-{id}");
            let title = if went == Went::Refused { format!("{subject} refused") } else { subject };
            let of = if c.rows.is_empty() { "" } else { &count };
            let row = Row::new(&key, &title).of(of).does("Show what changed");
            let expand = if c.undone {
                let mut expand = false;
                talk::card(ui, width, t::LINE, |w| {
                    let _bold = words::push_bold(ui);
                    let hit = row.pitch(size::ICON).icon(Icon::Undo).note("Taken back").show_width(ui, w);
                    expand = hit.clicked || hit.at.key(ui, Key::RightArrow);
                });
                expand
            } else {
                let hit = row.tree(0, Some(false)).icon(Icon::Done).note("Accepted").show_width(ui, width);
                hit.clicked || hit.fold.is_some()
            };
            if expand {
                self.todo.push(Do::Fold(card(id)));
            }
            return;
        }
        let pair = c.comparison.as_ref().and_then(|pair| {
            let [before, after] = &pair.paths;
            let a = self.pictures.on(self.studio, self.gpu, before);
            let b = self.pictures.on(self.studio, self.gpu, after);
            Some((&pair.paths, [a?, b?]))
        });
        let edge = if c.undone { t::LINE } else if c.kept { t::OK } else { t::ACCENT };
        let all = self.open.contains(&rows(id));
        talk::card(ui, width, edge, |w| {
            header(&subject, w, &mut todo);
            if let Some((paths, images)) = pair
                && let Some(n) = talk::comparison(ui, id, images, w)
            {
                todo.push(Do::Large(paths[n].clone()));
            }
            let limit = if all { usize::MAX } else if pair.is_some() { 0 } else { ROWS };
            for row in c.rows.iter().take(limit) {
                let name = row.path.rsplit(['\\', '/']).next().unwrap_or_default().replace('_', " ");
                talk::change(ui, &name, &row.was, &row.now, None, w);
            }
            let label = if all { "Show less".into() } else { format!("Show {count}") };
            let values = (pair.is_some() || c.rows.len() > ROWS).then_some(label.as_str());
            self.change_actions(id, c, values, w, &mut todo);
        });
        self.todo.extend(todo);
    }

    fn change_actions(&self, id: &str, change: &Changed, values: Option<&str>, width: f32, todo: &mut Vec<Do>) {
        let ui = self.ui;
        if let Some(item) = change.review {
            let key = format!("assistant-review-{id}");
            let button = Button::new(&key, "Pick in Review", "Open Review to choose which changes to take").tone(Tone::Primary);
            if button.width(button.natural(ui).min(width)).show(ui) {
                todo.push(Do::Review(item));
            }
            return;
        }
        let over = change.kept || change.undone;
        let keys = ["keep", "undo", "rows", "fold"].map(|action| format!("assistant-{action}-{id}"));
        const TAKEN: &str = "Undo took it back already. Redo brings it again";
        let taken = change.step.filter(|step| !over && self.app.undo_took(*step)).map(|_| TAKEN);
        let mut actions = Vec::new();
        if !over {
            let button = Button::new(&keys[0], "Accept", "Keep this change in the draft and fold its card").tone(Tone::Primary).off(taken);
            actions.push((button, Some(Do::Keep(id.to_owned()))));
        }
        if !change.undone {
            let off = match change.step {
                None => Some("Use Undo on the page where the change was made"),
                Some(_) if taken.is_some() => taken,
                Some(step) if !self.app.can_take_back(step) => Some("Undo the newer changes first"),
                Some(_) => None,
            };
            let button = Button::new(&keys[1], "Take back", "Put every value back as it was").off(off);
            actions.push((button, Some(Do::Undo(id.to_owned()))));
        }
        if let Some(words) = values {
            let button = Button::new(&keys[2], words, "Show or hide the individual values").tone(Tone::Link);
            actions.push((button, Some(Do::Fold(rows(id)))));
        }
        if over {
            let button = Button::new(&keys[3], "Fold", "Make the card one line again").tone(Tone::Link);
            actions.push((button, Some(Do::Fold(card(id)))));
        }
        let sizes: Vec<_> = actions.iter().map(|(button, _)| [button.natural(ui), size::button()]).collect();
        let gap = space::EDGE;
        let mut draw = |n: usize, area: Area| {
            let (button, action) = &mut actions[n];
            if button.width(area.width()).show(ui) && let Some(action) = action.take() {
                todo.push(action);
            }
        };
        let need = sizes.iter().map(|s| s[0]).sum::<f32>() + gap * sizes.len() as f32;
        if !over && values.is_some() && width >= need {
            let spare = sizes.len() - 1;
            let mut cells: Vec<_> = sizes.iter().map(|s| Len::Is(s[0])).collect();
            cells.insert(spare, Len::REST);
            layout::across(ui, [width, size::button()], &cells, gap, |n, cell| {
                if n != spare {
                    draw(n - usize::from(n > spare), cell);
                }
            });
        } else {
            layout::flow(ui, width, [gap, space::ICON], &sizes, draw);
        }
    }

    /// A step only the owner takes, with all that it would be run with.
    fn yours(&mut self, id: &str, y: &Yours, width: f32) {
        let ui = self.ui;
        let mut todo = Vec::new();
        talk::card(ui, width, if y.done { t::OK } else { t::WARN }, |w| {
            if y.needs_make() && !y.done {
                words::paragraph(ui, "Open the picture, pick your references and press Make.", t::TEXT, w);
                return;
            }
            words::paragraph(ui, &y.why, t::TEXT, w);
            let with = pretty(&y.params);
            if !with.is_empty() && markdown::code(ui, &format!("assistant-yours-with-{id}"), &y.method, &with, w) {
                todo.push(Do::Copy(with));
            }
            let off = y.done.then_some("You did this");
            let key = format!("assistant-yours-{id}");
            let does = format!("Does it as you: {}", y.method);
            let button = Button::new(&key, &y.words, &does).tone(Tone::Primary).off(off);
            if button.show(ui) {
                todo.push(Do::Yours(id.to_owned()));
            }
        });
        self.todo.extend(todo);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::wire::Message;

    fn said(id: &str, text: &str) -> Entry {
        Entry::Said { id: id.to_owned(), text: text.to_owned() }
    }

    #[test]
    fn a_text_in_lumps_comes_evenly_and_never_stands_still() {
        let mut now = 0.0;
        for _ in 0..12 {
            let next = shows(now, 600, 1.0 / 60.0);
            assert!(next > now && next - now < 70.0, "{now} to {next}");
            now = next;
        }
        assert_eq!(shows(599.5, 600, 1.0 / 60.0), 600.0);
        assert_eq!(shows(600.0, 600, 1.0), 600.0);
    }

    #[test]
    fn a_text_is_cut_between_characters() {
        assert_eq!(first("\u{e9}t\u{e9}", 2), "\u{e9}t");
        assert_eq!(first("two", 9), "two");
    }

    #[test]
    fn copy_takes_the_one_answer() {
        let you = Entry::You { message: Message::text("and?"), turn: None };
        let entries = [said("1", "Before."), you, said("2", "One."), Entry::Note { text: "x".into(), bad: false }, said("3", "Two.\n")];
        assert_eq!(answer(&entries, 4), "One.\n\nTwo.");
        assert_eq!(answer(&entries, 0), "Before.");
    }

    /// An entry out of sight keeps its height only while it would be drawn
    /// the same.
    #[test]
    fn what_changes_an_entry_measures_it_again() {
        let none = HashSet::new();
        let used = |went, text: &str| Entry::Used {
            id: "u".into(),
            tool: "Read".into(),
            with: Value::Null,
            went,
            text: text.into(),
            pictures: Vec::new(),
            changed: None,
            yours: None,
            began: 0,
            ended: 0,
        };
        let of = |e: &Entry, w: f32, open: &HashSet<String>| look(e, w, open, usize::MAX, false);
        let base = of(&used(Went::Working, ""), 300.0, &none);
        assert_eq!(base, of(&used(Went::Working, ""), 300.0, &none));
        assert_ne!(base, of(&used(Went::Well, ""), 300.0, &none));
        assert_ne!(base, of(&used(Went::Working, "a"), 300.0, &none));
        assert_ne!(base, of(&used(Went::Working, ""), 310.0, &none));
        assert_ne!(base, of(&used(Went::Working, ""), 300.0, &HashSet::from(["u".to_owned()])));
        assert_ne!(base, of(&used(Went::Working, ""), 300.0, &HashSet::from([rows("u")])));
    }
}
