//! What was said and done, from the first message down
//! (docs/apps/studio/assistant.md, "The panel").
//!
//! Only what is in view, and a pane's height around it, is laid out: the rest
//! keeps the height it had. While the end is in view it stays there as more
//! comes; a turn of the wheel leaves it. A text that comes in lumps is shown
//! at an even speed.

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
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::popup_anchor::Rect;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::kit::{markdown, talk, words};
use crate::ui::shell::Cx;

use super::{Assistant, Pictures};

/// The bar at the right of what scrolls.
const BAR: f32 = 10.0;
const TRANSCRIPT_INSET: f32 = space::EDGE + space::GROUP;
const MESSAGE_INSET: f32 = 24.0;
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

/// The words of the answer that ends at entry `n`.
fn answer(entries: &[Entry], n: usize) -> String {
    let from = entries[..=n].iter().rposition(|e| matches!(e, Entry::You { .. })).map_or(0, |at| at + 1);
    let said = entries[from..=n].iter().filter_map(|e| match e {
        Entry::Said { text, .. } => Some(text.trim()),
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
    /// Where every part begins.
    left: f32,
    todo: Vec<Do>,
}

impl Assistant {
    /// Conversation `id` in `room`, with what it asks at its end.
    pub(super) fn conversation(&mut self, cx: &mut Cx<'_, '_>, id: &str, room: [f32; 2]) {
        let ui = cx.ui;
        let Some(c) = cx.app.assistant.get(id) else { return };
        if self.said.begin(c) {
            self.pictures.clear(cx.studio, cx.gpu);
        }
        let working = cx.app.assistant.working(id);
        let [x, y] = ui.cursor_screen_pos();
        let width = (room[0] - 2.0 * TRANSCRIPT_INSET - BAR).max(1.0);
        let asked = self.asks.any(cx.app, id);
        if c.entries.is_empty() && !asked {
            return self.nothing_yet(cx, id, room);
        }
        let shows = self.said.come(ui, c);
        let following = self.said.follow;
        // Give Newest a row outside the scroll child so it can receive clicks.
        let height = if following {
            room[1]
        } else {
            (room[1] - size::BUTTON - 2.0 * space::WORD).max(1.0)
        };
        let mut todo = Vec::new();
        let mut asks = Ok(());
        scroll(ui, "##assistant-said", [room[0], height], || {
            let at = ui.scroll_y();
            let end = at >= ui.scroll_max_y() - 1.0;
            self.said.hold = self.said.hold.saturating_sub(1);
            if at < self.said.was - 1.0 && !end {
                self.said.follow = false;
            } else if end && self.said.hold == 0 {
                self.said.follow = true;
            }
            self.said.was = at;
            let mut page = Page { ui, app: &*cx.app, studio: &mut *cx.studio, gpu: &mut *cx.gpu, pictures: &mut self.pictures, open: &self.open, left: 0.0, todo: Vec::new() };
            let entries = page.app.assistant.get(id).map(|c| c.entries.as_slice()).unwrap_or_default();
            self.said.tall.resize(entries.len(), (0, 0.0));
            let [left, top] = ui.cursor_screen_pos();
            let left = left + TRANSCRIPT_INSET;
            page.left = left;
            // Pad above short conversations only. Re-measure without that
            // padding, so extra space never becomes part of the scroll range.
            let pad = if self.said.content > 0.0 { (height - self.said.content).max(0.0) } else { 0.0 };
            let mut down = top + pad + TRANSCRIPT_INSET;
            for (n, e) in entries.iter().enumerate() {
                let turn_ends = matches!(entries.get(n + 1), Some(Entry::You { .. })) || (n + 1 == entries.len() && !working);
                let part = match (&shows, e) {
                    (Some((of, n)), Entry::Said { id, .. }) if of == id => *n,
                    _ => usize::MAX,
                };
                let look = look(e, width, page.open, part, turn_ends);
                let (was, tall) = self.said.tall[n];
                let seen = down + tall > y - height && down < y + 2.0 * height;
                if was == look && !seen {
                    down += tall;
                    continue;
                }
                ui.set_cursor_screen_pos([left, down]);
                page.entry(n, e, part, width);
                if turn_ends && matches!(e, Entry::Said { .. }) {
                    page.copy(n, entries, [left, down], width);
                }
                let foot = ui.cursor_screen_pos()[1] + TRANSCRIPT_INSET;
                self.said.tall[n] = (look, foot - down);
                down = foot;
            }
            todo = page.todo;
            ui.set_cursor_screen_pos([left, down]);
            asks = self.asks.draw(cx, id, width);
            let foot = ui.cursor_screen_pos()[1] + space::WORD;
            self.said.content = foot - top - pad;
            if (pad - (height - self.said.content).max(0.0)).abs() > 0.5 {
                crate::perf::keep_drawing("assistant");
            }
            end_at(ui, [left, foot]);
            if self.said.follow {
                ui.set_scroll_y((self.said.content - height).max(0.0));
            }
        });
        if !following && !self.said.follow {
            let button = Button::new("assistant-newest", "Newest", "Goes to the end, and stays there as more comes").icon(Icon::ToEnd);
            let w = button.natural(ui);
            ui.set_cursor_screen_pos([x + ((room[0] - w) * 0.5).round(), y + room[1] - size::BUTTON - space::WORD]);
            if button.show(ui) {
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

    /// A conversation nothing was said in.
    fn nothing_yet(&mut self, cx: &mut Cx<'_, '_>, id: &str, room: [f32; 2]) {
        let choice = cx.app.assistant.get(id).map(|c| c.choice).unwrap_or_default();
        let standing = cx.app.assistant_standing(choice);
        use crate::assistant::connect::Standing;
        let (words, act) = match standing {
            Standing::Ready(_) | Standing::Looking => ("Ask about what is open, or say what to change".to_owned(), None),
            Standing::Missing => (format!("{} is not on this computer", choice.label()), Some(("Connections\u{2026}", "Shows who can answer here, and how to get them"))),
            Standing::SignedOut => (format!("{} is not signed in", choice.label()), Some(("Connections\u{2026}", "Shows who can answer here, and how to sign in"))),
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
                let inset = MESSAGE_INSET.min((width - 1.0).max(0.0));
                ui.set_cursor_screen_pos([self.left + inset, ui.cursor_screen_pos()[1]]);
                let on = talk::yours(ui, &key, if said.is_empty() { "A picture" } else { &said }, width - inset);
                self.pictures(&key, &message.pictures, width);
                let after = ui.cursor_screen_pos();
                let anchor = crate::ui::kit::popup_anchor::Rect { min: on.min, max: on.max };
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
                ui.set_cursor_screen_pos(after);
            }
            Entry::Said { text, .. } => {
                if let Some(code) = markdown::show(ui, &format!("assistant-said-{n}"), first(text, part), width) {
                    self.todo.push(Do::Copy(code));
                }
            }
            Entry::Used { id, tool, with, went, text, pictures, changed, yours } => {
                if let Some(changed) = changed {
                    self.changed(id, changed, with, text, width);
                } else if !yours.as_ref().is_some_and(Yours::needs_make) {
                    self.used(id, tool, with, *went, text, width);
                }
                self.pictures(id, pictures, width);
                if let Some(yours) = yours {
                    self.apart();
                    self.yours(id, yours, width);
                }
            }
            Entry::Note { text, bad } => {
                feedback::explain(ui, if *bad { Level::Error } else { Level::Info }, text, width);
                let [x, _] = ui.item_rect_min();
                end_at(ui, [x - size::ICON - space::ICON, ui.item_rect_max()[1]]);
            }
        }
    }

    /// A little room under the part before.
    fn apart(&self) {
        let y = self.ui.cursor_screen_pos()[1];
        self.ui.set_cursor_screen_pos([self.left, y + space::ICON]);
    }

    /// Copies the whole answer that ends at entry `n`.
    fn copy(&mut self, n: usize, entries: &[Entry], min: [f32; 2], width: f32) {
        let ui = self.ui;
        let max = [min[0] + width, ui.cursor_screen_pos()[1]];
        let ask = ui.is_window_hovered() && ui.is_mouse_hovering_rect(min, max) && ui.is_mouse_clicked(MouseButton::Right)
            || ui.is_item_focused() && (ui.is_key_pressed(Key::Menu) || ui.io().key_shift() && ui.is_key_pressed(Key::F10));
        let id = format!("assistant-copy-{n}");
        if let Some(_menu) = menu::context_at(ui, &id, Rect { min, max }, ask)
            && MenuRow::new(&id, "Copy the answer").does("Puts its words on the clipboard").icon(Icon::Copy).show(ui)
        {
            self.todo.push(Do::Copy(answer(entries, n)));
        }
    }

    fn pictures(&mut self, key: &str, all: &[PathBuf], width: f32) {
        for (n, path) in all.iter().enumerate() {
            self.apart();
            let shown = self.pictures.on(self.studio, self.gpu, path);
            if talk::picture(self.ui, &format!("{key}-picture-{n}"), shown, width) {
                self.todo.push(Do::Large(path.clone()));
            }
            end_at(self.ui, [self.left, self.ui.item_rect_max()[1]]);
        }
    }

    /// One use of a tool: a line, and under it, folded open, what it was
    /// given and what it said.
    fn used(&mut self, id: &str, tool: &str, with: &Value, went: Went, text: &str, width: f32) {
        let ui = self.ui;
        let [x, y] = ui.cursor_screen_pos();
        let open = self.open.contains(id);
        let line = says::line(tool, with);
        let (icon, note) = match went {
            Went::Working => (Icon::Clock, "Working"),
            Went::Well => (Icon::Done, ""),
            Went::Badly => (Icon::Warning, "Did not work"),
            Went::Refused => (Icon::Lock, "Not done"),
        };
        let key = format!("assistant-used-{id}");
        let mut hit = false;
        ui.group(|| {
            let row = Row::new(&key, &line).tree(0, Some(open)).icon(icon).note(note).dim(went == Went::Well).does("Folds open: what it was given, and what came back").show(ui);
            hit = row.clicked || row.fold.is_some();
        });
        if hit {
            self.todo.push(Do::Fold(id.to_owned()));
        }
        end_at(ui, [x, y + size::ROW]);
        if !open {
            return;
        }
        Self::details(ui, &key, tool, with, text, width, &mut self.todo);
    }

    fn details(ui: &Ui, key: &str, tool: &str, with: &Value, text: &str, width: f32, todo: &mut Vec<Do>) {
        let left = ui.cursor_screen_pos()[0];
        for (n, (head, said)) in [(tool, pretty(with)), ("What came back", text.to_owned())].into_iter().enumerate() {
            if said.trim().is_empty() {
                continue;
            }
            ui.set_cursor_screen_pos([left, ui.cursor_screen_pos()[1] + space::ICON]);
            if markdown::code(ui, &format!("{key}-{n}"), head, &clip(&said, SHOWN), width) {
                todo.push(Do::Copy(said));
            }
        }
    }

    /// One edit batch has one verdict. A failed trial must never offer
    /// Accept for the rows that happened to pass it.
    fn changed(&mut self, id: &str, c: &Changed, with: &Value, text: &str, width: f32) {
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
            let [x, y] = ui.cursor_screen_pos();
            let note = if c.undone { "Taken back" } else if c.rows.is_empty() { "" } else { &count };
            let row = Row::new(&key, title).tree(0, Some(open)).icon(Icon::Level).note(note)
                .does("Show the request and its result").show_width(ui, w);
            if row.clicked || row.fold.is_some() {
                todo.push(Do::Fold(id.to_owned()));
            }
            end_at(ui, [x, y + size::ROW]);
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
            let [x, y] = ui.cursor_screen_pos();
            let (icon, note) = if c.undone { (Icon::Undo, "Taken back") } else { (Icon::Done, "Accepted") };
            let key = format!("assistant-card-{id}");
            let hit = Row::new(&key, &subject).tree(0, Some(false)).icon(icon).of(&count).note(note)
                .does("Show what changed").show_width(ui, width);
            if hit.clicked || hit.fold.is_some() {
                self.todo.push(Do::Fold(card(id)));
            }
            return end_at(ui, [x, y + size::ROW]);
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
            bar::action_group_spaced(ui, space::icon(), |row| {
                if let Some(item) = c.review {
                    let does = "Open Review to choose which changes to take";
                    if row.show(Button::new(&format!("assistant-review-{id}"), "Pick in Review", does).tone(Tone::Primary)) {
                        todo.push(Do::Review(item));
                    }
                    return;
                }
                if !over && row.show(Button::new(&format!("assistant-keep-{id}"), "Accept", "Keep this change in the draft and fold its card").tone(Tone::Primary)) {
                    todo.push(Do::Keep(id.to_owned()));
                }
                if !c.undone {
                    let off = match c.step {
                        None => Some("Use Undo on the page where the change was made"),
                        Some(step) if !self.app.can_take_back(step) => Some("Undo the newer changes first"),
                        Some(_) => None,
                    };
                    if row.show(Button::new(&format!("assistant-undo-{id}"), "Take back", "Put every value back as it was").off(off)) {
                        todo.push(Do::Undo(id.to_owned()));
                    }
                }
                if pair.is_some() || c.rows.len() > ROWS {
                    let label = if all { "Show less".into() } else { format!("Show {count}") };
                    if row.show(Button::new(&format!("assistant-rows-{id}"), &label, "Show or hide the individual values").tone(Tone::Link)) {
                        todo.push(Do::Fold(rows(id)));
                    }
                }
                if over && row.show(Button::new(&format!("assistant-fold-{id}"), "Fold", "Make the card one line again").tone(Tone::Link)) {
                    todo.push(Do::Fold(card(id)));
                }
            });
        });
        self.todo.extend(todo);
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
