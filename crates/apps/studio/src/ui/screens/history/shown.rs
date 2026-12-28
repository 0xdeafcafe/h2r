//! The entry picked, over the document: its words and what can be done with
//! it, the things it changed, the one shown before and after, that one's
//! values, and the strip of time along the foot.

use std::sync::Arc;

use dear_imgui_rs::Ui;

use super::seen::{Names, PICTURE, Seen, has_picture};
use super::{History, KEEP_KEY, LOOK_KEY, OPEN_KEY, POINT_KEY, RENAME_KEY, UNDO_KEY, hour, icon, keep, opens, undo, upload};
use crate::app::dates::{date_line, day_heading};
use crate::app::past::{Ask, Detail, Entry, Kind, Sides, Stands, Thing, Who};
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::button::{self, Button, Tone, Tool};
use crate::ui::kit::card::Shot;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Combo, TextField, returned};
use crate::ui::kit::icon::{self as icons, Icon};
use crate::ui::kit::rename;
use crate::ui::kit::things::Banner;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{across, end_at, mid, text};
use crate::ui::kit::when::{Tick, WHEN, When};
use crate::ui::shell::Cx;

/// Round everything but the strip of time.
const PAD: f32 = space::EDGE;
const TITLE: f32 = 20.0;
const UNDER: f32 = 16.0;
/// A card of the things changed.
const CARD: f32 = 128.0;
/// The room at the left of the strip of time, for what names a moment.
const MOMENTS: f32 = 132.0;
/// The most edits a mark of the strip grows with.
const MOST: f32 = 12.0;

/// What stands in the place of a side that is not there.
const MISSING: [&str; 2] = ["It was not there", "It is gone"];

/// What the document keeps between frames.
#[derive(Default)]
pub(super) struct Front {
    /// The entry and the thing the rest is of.
    of: Option<(String, usize)>,
    /// How that is looked at.
    seen: Seen,
    /// The words being typed for the entry, and whether to take the keyboard.
    renaming: Option<(String, bool)>,
    /// What an assistant is told to change.
    say: String,
}

impl Front {
    /// The line between before and after, moved by a key.
    pub(super) fn nudge(&mut self, by: f32) {
        self.seen.nudge(by);
    }

    pub(super) fn rename(&mut self, entry: &Entry) {
        if can_rename(entry) {
            self.renaming = Some((entry.words.clone(), true));
        }
    }

    fn turn(&mut self, key: &str, thing: usize) {
        let same_entry = self.of.as_ref().is_some_and(|(k, _)| k == key);
        if same_entry && self.of.as_ref().is_some_and(|(_, n)| *n == thing) {
            return;
        }
        if !same_entry {
            self.renaming = None;
            self.say.clear();
        }
        self.of = Some((key.to_owned(), thing));
        self.seen = Seen::default();
    }
}

fn can_rename(entry: &Entry) -> bool {
    matches!(entry.stands, Stands::Kept | Stands::Undone | Stands::Point { .. })
        && entry.who != Who::Commit && !entry.key.starts_with("review:")
}

/// One of the things at the top: what it says, does, and asks for.
struct Verb {
    id: &'static str,
    words: &'static str,
    does: &'static str,
    icon: Icon,
    tone: Tone,
    key: Bound,
    ask: Ask,
}

impl Verb {
    fn control(&self) -> Button<'_> {
        Button::new(self.id, self.words, self.does).icon(self.icon).tone(self.tone).big().key(self.key)
    }
}

/// What [`undo`] is called for an entry, and what it does.
pub(super) fn taken_back(entry: &Entry) -> (&'static str, &'static str, Icon) {
    match entry.stands {
        Stands::Waiting => ("Discard", "Drops what was made. It stays in the list of its day, to put back", Icon::Close),
        Stands::Point { .. } => ("Forget it", "Takes this save point off the list. Nothing else changes, and it can be put back until ick closes", Icon::Close),
        _ if entry.key.starts_with("map:") => ("Undo it", "Puts the whole level back as it was before this. How it is now is kept, and can come back", Icon::Undo),
        _ => ("Undo it", "Takes this back and keeps what came after it", Icon::Undo),
    }
}

/// What [`keep`] is called for an entry, and what it does.
pub(super) fn taken_in(entry: &Entry) -> (&'static str, &'static str, Icon) {
    match entry.stands {
        Stands::Waiting => ("Keep", "Takes it in beside your own work", Icon::Done),
        Stands::Unsaved => ("Save", "Saves it to its package", Icon::Save),
        _ if entry.key.starts_with("review:") => ("Put it back", "It waits for you again, as it was", Icon::Undo),
        _ if entry.key.starts_with("point:") => ("Put it back", "Puts this save point back on the list", Icon::Undo),
        _ => ("Do it again", "Puts back what was undone, as a new entry", Icon::Redo),
    }
}

/// What can be done with an entry as it stands.
fn verbs(entry: &Entry) -> Vec<Verb> {
    let mut out = Vec::new();
    if let Some(ask) = keep(entry) {
        let (words, does, icon) = taken_in(entry);
        let tone = if entry.stands == Stands::Undone { Tone::Plain } else { Tone::Primary };
        out.push(Verb { id: "history-keep", words, does, icon, tone, key: Bound::Panel(KEEP_KEY), ask });
    }
    #[cfg(feature = "native")]
    let discard_in_detail = entry.review.is_some_and(|(kind, _)| kind != crate::app::review::Kind::ChangeSet);
    #[cfg(not(feature = "native"))]
    let discard_in_detail = false;
    if !discard_in_detail && let Some(ask) = undo(entry) {
        let (words, does, icon) = taken_back(entry);
        out.push(Verb { id: "history-undo", words, does, icon, tone: Tone::Plain, key: Bound::Panel(UNDO_KEY), ask });
    }
    if entry.looks_back() {
        let ask = Ask::Look(Some(entry.key.clone()));
        let does = "Shows the level and everything else as it was after this";
        out.push(Verb { id: "history-look", words: "Look at it then", does, icon: Icon::Clock, tone: Tone::Plain, key: Bound::Panel(LOOK_KEY), ask });
    } else if opens(entry) {
        let ask = Ask::Open(entry.key.clone());
        let does = "Brings it to the front, where it is edited";
        out.push(Verb { id: "history-open", words: "Open it", does, icon: Icon::FolderOpen, tone: Tone::Plain, key: Bound::Panel(OPEN_KEY), ask });
    }
    out
}

/// What is said under the words: who, when, where.
fn under(entry: &Entry, now: u64) -> String {
    let mut out = match entry.stands {
        Stands::Waiting => format!("{} made this, {}", entry.who_words(), date_line(entry.at)),
        Stands::Unsaved => "Not saved".to_owned(),
        Stands::Point { by_itself: true } => format!("Made by itself, {}", date_line(entry.at)),
        Stands::Point { by_itself: false } => format!("{} made this save point, {}", entry.who_words(), date_line(entry.at)),
        Stands::Kept | Stands::Undone => format!("{}, {} at {}", entry.who_words(), day_heading(entry.at, now).to_lowercase(), hour(entry.at)),
    };
    if entry.edits > 1 {
        out.push_str(&format!(" · {} edits", entry.edits));
    }
    if !entry.package.is_empty() {
        out.push_str(if entry.edits > 1 { " in " } else { " · In " });
        out.push_str(&entry.package);
    }
    if entry.stands != Stands::Waiting && !entry.about.is_empty() {
        out.push_str(&format!(". {}", entry.about));
    }
    out
}

impl History {
    /// The document, over the whole of its room.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let [w, h] = cx.room;
        let foot = y + h - WHEN;
        if let Some((entry, detail)) = cx.app.past.front().map(|(e, d)| (e.clone(), d.cloned().unwrap_or_default())) {
            self.entry(cx, &entry, &detail, [x, y], [w, foot - y]);
        }
        ui.set_cursor_screen_pos([x, foot]);
        self.when(cx, w);
    }

    /// The entry picked, over `room` from `at`.
    fn entry(&mut self, cx: &mut Cx<'_, '_>, entry: &Entry, detail: &Arc<Detail>, [x, y]: [f32; 2], [w, h]: [f32; 2]) {
        let ui = cx.ui;
        let foot = y + h;
        let thing = cx.app.past.page.thing.min(detail.things.len().saturating_sub(1));
        self.front.turn(&entry.key, thing);
        if cx.app.past.renames.take_if(|key| *key == entry.key).is_some() {
            self.front.rename(entry);
        }

        let left = x + PAD;
        let wide = (w - 2.0 * PAD).max(1.0);
        ui.set_cursor_screen_pos([left, y + PAD]);
        self.head(cx, entry, wide);
        #[cfg(feature = "native")]
        if !cx.app.past.page.choosing && cx.app.past.page.then.is_none()
            && let Some(id) = entry.key.strip_prefix("review:").and_then(|s| s.parse().ok())
            && let Some(item) = cx.app.reviews.get(id).cloned()
        {
            use crate::app::review::Kind;
            let compares = matches!(item.kind, Kind::Image | Kind::ChangeSet) && !detail.things.is_empty();
            let mut details = cx.app.past.page.review_details.unwrap_or(item.kind != Kind::ChangeSet);
            if compares {
                let words = if details { "Before and after" } else { "Review details" };
                if Button::new("history-review-detail", words, "Switches between the comparison and the full proposal").show(ui) {
                    details = !details;
                    cx.app.past.page.review_details = Some(details);
                }
            }
            if details || !compares {
                let top = ui.cursor_screen_pos()[1];
                let room = [wide, (foot - PAD - top).max(1.0)];
                crate::ui::review::draw(cx, &mut self.review, &item, room, item.kind != Kind::ChangeSet);
                return;
            }
        }
        self.above(cx, entry, detail, left, wide);
        let top = ui.cursor_screen_pos()[1];
        let room = [wide, (foot - top).max(1.0)];
        let then = cx.app.past.page.then.is_some();
        ui.set_cursor_screen_pos([left, top]);
        if cx.app.past.page.choosing && !detail.clashes.is_empty() {
            self.settle(cx, entry, detail, room);
        } else if then && detail.things.is_empty() {
            feedback::empty(ui, "history-same", Icon::Clock, "It is as it was then", "Nothing that is kept changed after this", None, room);
        } else if entry.is_point() && !then {
            let hint = "Everything can go back to how it was here. What came after stays in the list";
            let act = Some(("Go back to here", "Makes everything as it was then, as a new entry"));
            if feedback::empty(ui, "history-at-point", Icon::Flag, "A save point", hint, act, room) {
                self.asks.push(Ask::BringBack { key: entry.key.clone(), thing: None });
            }
        } else if detail.things.is_empty() {
            let act = opens(entry).then_some(("Open it", "Brings it to the front, where it is edited"));
            if feedback::empty(ui, "history-nothing", icon(entry.kind), "There is nothing of it to compare here", "Its own page shows it whole", act, room) {
                self.asks.push(Ask::Open(entry.key.clone()));
            }
        } else {
            ui.set_cursor_screen_pos([x, top]);
            self.body(cx, entry, detail, thing, [w, room[1]]);
        }
    }

    /// The entry's words, or the field for others, with its verbs at the
    /// right.
    fn head(&mut self, cx: &mut Cx<'_, '_>, entry: &Entry, wide: f32) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let looking = cx.app.past.page.then.is_some();
        // While the past is looked at the banner has what can be done.
        let verbs = if looking || cx.app.past.page.choosing { Vec::new() } else { verbs(entry) };
        let all = verbs.iter().map(|v| v.control().natural(ui)).sum::<f32>()
            + space::WORD * verbs.len().saturating_sub(1) as f32;
        let below = all + 180.0 > wide;
        let room = if below || verbs.is_empty() { wide } else { wide - all - PAD };
        self.title(ui, entry, [x, y], room.max(1.0));
        let words = under(entry, cx.app.past.now_ms());
        text(ui, &theme::paint(), x, y + TITLE, UNDER, room.max(1.0), t::LABEL, &words);
        let h = TITLE + UNDER;
        let top = if below { y + h + space::ICON } else { mid(y, h, size::dialog_button_height()) };
        let left = if below { x } else { x + wide - all };
        ui.set_cursor_screen_pos([left, top]);
        bar::action_group_spaced(ui, space::WORD, |row| {
            for verb in &verbs {
                if row.show(verb.control()) {
                    self.asks.push(verb.ask.clone());
                }
            }
        });
        let bottom = if below && !verbs.is_empty() { ui.item_rect_max()[1] } else { y + h };
        end_at(ui, [x, bottom + PAD]);
    }

    fn title(&mut self, ui: &Ui, entry: &Entry, [x, y]: [f32; 2], room: f32) {
        let mine = can_rename(entry);
        if let Some((words, focus)) = &mut self.front.renaming {
            ui.set_cursor_screen_pos([x, mid(y, TITLE, size::FIELD)]);
            let taking_focus = std::mem::take(focus);
            if taking_focus {
                ui.set_keyboard_focus_here();
            }
            let tip = Tip::new("What was done", "Return or leaving the field keeps the title. Escape restores it. A blank title uses the original").key(Bound::Focused("Return"));
            TextField::new("history-words", tip, &entry.words, room.min(520.0)).select_all().show(ui, words);
            if ui.is_item_deactivated() {
                if !crate::ui::interact::cancelled_edit(ui) && words.trim() != entry.words.trim() {
                    self.asks.push(Ask::Rename { key: entry.key.clone(), words: words.trim().to_owned() });
                }
                self.front.renaming = None;
            } else if !taking_focus && !rename::reselect(ui) && rename::focused(ui) {
                *focus = true;
            }
            return;
        }
        let pen = if mine { size::TOOL + space::ICON } else { 0.0 };
        let used = {
            let _title = crate::ui::kit::words::push_title(ui);
            text(ui, &theme::paint(), x, y, TITLE, room - pen, t::TEXT, &entry.words)
        };
        if !mine {
            return;
        }
        ui.set_cursor_screen_pos([x + used + space::ICON, mid(y, TITLE, size::TOOL)]);
        let rename = Tool::new("history-rename", Icon::Label, "Rename", "Gives this entry other words. What it did stays the same");
        if rename.key(Bound::Panel(RENAME_KEY)).show(ui) {
            self.front.rename(entry);
        }
    }

    /// What is true of the whole of it: that the past is looked at, or what
    /// an assistant was asked for.
    fn above(&mut self, cx: &mut Cx<'_, '_>, entry: &Entry, detail: &Arc<Detail>, x: f32, wide: f32) {
        let ui = cx.ui;
        if let Some(then) = cx.app.past.page.then.clone() {
            let when = self.book.entry(&then).map_or(0, |e| e.at);
            let words = format!("This is how everything was, {}", date_line(when));
            let acts = [
                Button::new("history-now", "Back to now", "Shows everything as it is").tone(Tone::Primary).key(Bound::Own("Esc")),
                Button::new("history-bring", "Bring this back\u{2026}", "Makes everything as it was then. It is a new entry, so nothing is lost"),
            ];
            let about = "Below is what changed after it, then and now. What came later stays in the list.";
            let banner = Banner { level: Level::Info, words: &words, amount: "", bar: None, about, note: "", acts: &acts };
            match banner.show(ui, wide) {
                Some(0) => self.asks.push(Ask::Look(None)),
                Some(_) => self.asks.push(Ask::BringBack { key: then, thing: None }),
                None => {}
            }
        } else if entry.stands == Stands::Waiting {
            self.told(cx, entry, detail, wide);
        } else if let Some(at) = cx.app.past.trying().map(|point| point.at) {
            let words = format!("You are trying something, since {}", date_line(at));
            let acts = [
                Button::new("history-tried-keep", "Keep it", "Leaves everything as it is by now").tone(Tone::Primary),
                Button::new("history-tried-drop", "Drop it", "Makes everything as it was when you began, as a new entry. What is not saved goes back by Undo, and Redo has it"),
            ];
            let about = "Save and play as always. Drop it, and everything goes back at once. The list keeps what you tried.";
            let banner = Banner { level: Level::Info, words: &words, amount: "", bar: None, about, note: "", acts: &acts };
            self.asks.extend(banner.show(ui, wide).map(|n| Ask::Tried { keep: n == 0 }));
        } else {
            return;
        }
        let y = ui.cursor_screen_pos()[1];
        end_at(ui, [x, y + space::EDGE]);
    }

    /// What an assistant was asked for, and what to change of what it made.
    fn told(&mut self, cx: &mut Cx<'_, '_>, entry: &Entry, detail: &Arc<Detail>, wide: f32) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let mut at = y;
        let note = if detail.asked.trim().is_empty() {
            entry.about.clone()
        } else {
            format!("You asked “{}”", detail.asked)
        };
        if !note.is_empty() {
            icons::draw(ui, Icon::Chat, [x, at + 2.0]);
            let left = size::ICON + space::WORD;
            ui.set_cursor_screen_pos([x + left, at]);
            let line = note.split_whitespace().collect::<Vec<_>>().join(" ");
            let short = crate::ui::kit::words::fit(ui, &line, (wide - left).max(1.0));
            crate::ui::kit::words::readout(ui, &short, Some(t::LABEL));
            crate::ui::kit::tips::last(ui, &Tip::new("Request", &note));
            at += size::ROW + space::ICON;
        }
        let send = Button::new("history-send", "Send", "Asks for it again, changed as you say").beside_field();
        let send_w = send.natural(ui);
        let off = self.front.say.trim().is_empty().then_some("Say what to change first");
        ui.set_cursor_screen_pos([x, at]);
        let tip = Tip::new("What to change", "It makes this again as you say. You still keep or discard it").key(Bound::Focused("Return"));
        let field_width = (wide - send_w - space::word()).max(1.0);
        let ask = bar::action_group_spaced(ui, space::word(), |row| {
            let enter = row.item(field_width, |ui| {
                TextField::new("history-say", tip, "Say what to change", field_width).show(ui, &mut self.front.say);
                returned(ui) && off.is_none()
            });
            row.show(send.off(off)) || enter
        });
        if ask {
            let words = std::mem::take(&mut self.front.say).trim().to_owned();
            self.asks.push(Ask::Say { key: entry.key.clone(), words });
        }
        end_at(ui, [x, ui.item_rect_max()[1]]);
    }

    /// The things, the one that is shown, and its values.
    fn body(&mut self, cx: &mut Cx<'_, '_>, entry: &Entry, detail: &Arc<Detail>, on: usize, room: [f32; 2]) {
        let ui = cx.ui;
        let [x, mut y] = ui.cursor_screen_pos();
        let foot = y + room[1];
        let Some(thing) = detail.things.get(on) else { return };
        if detail.things.len() > 1 {
            let tall = if room[1] > PICTURE + Shot::pick_height(CARD) + 80.0 {
                self.things(cx, entry, detail, on, room[0])
            } else {
                let names: Vec<_> = detail.things.iter().map(|thing| thing.name.as_str()).collect();
                let tip = Tip::new("What changed", "Pick a thing to see it before and after");
                if let Some(picked) = Combo::new("history-thing", tip, &thing.name, room[0].min(280.0)).choose(ui, &names, on) {
                    cx.app.past.page.thing = picked;
                }
                size::FIELD
            };
            y += tall + space::EDGE;
        }
        let available = (foot - y - size::TOOLBAR).max(1.0);
        let values = self.front.seen.history_values_height(thing, room[0], available);
        ui.set_cursor_screen_pos([x, y]);
        self.ways(cx, entry, thing, on, room[0]);
        y += size::TOOLBAR;
        ui.set_cursor_screen_pos([x, y]);
        let picture = [room[0], (available - values).max(1.0)];
        let sides = if cx.app.past.page.then.is_some() { ["Then", "Now"] } else { ["Before", "After"] };
        if !has_picture(thing) {
            // Its values are all there is to see.
            self.values(ui, entry, thing, on, [room[0], available], sides);
            return;
        }
        if thing.sides == Sides::None {
            feedback::empty(ui, "history-drawing", icon(thing.kind), "Drawing it before and after\u{2026}", "The first one takes longest", None, picture);
        } else {
            self.compare(cx, thing, on, picture);
        }
        if values > 0.0 {
            ui.set_cursor_screen_pos([x, y + picture[1]]);
            self.values(ui, entry, thing, on, [room[0], values], sides);
        }
    }

    /// The values of the thing shown. One that is pressed goes back.
    fn values(&mut self, ui: &Ui, entry: &Entry, thing: &Thing, on: usize, room: [f32; 2], sides: [&str; 2]) {
        let back = self.front.seen.history_values(ui, thing, room, sides);
        self.asks.extend(back.map(|value| Ask::UndoValue { key: entry.key.clone(), thing: on, value }));
    }

    /// A card for each thing it changed. How tall they are.
    fn things(&mut self, cx: &mut Cx<'_, '_>, entry: &Entry, detail: &Arc<Detail>, on: usize, wide: f32) -> f32 {
        let ui = cx.ui;
        let long = detail.things.len() as f32 * (CARD + space::EDGE) - space::EDGE;
        let tall = Shot::pick_height(CARD) + if long > wide { theme::SCROLLBAR_W } else { 0.0 };
        across(ui, "history-things", [wide, tall], || {
            let [x, y] = ui.cursor_screen_pos();
            for (n, thing) in detail.things.iter().enumerate() {
                ui.set_cursor_screen_pos([x + n as f32 * (CARD + space::EDGE), y]);
                let id = format!("history-thing-{n}");
                let art = match &thing.sides {
                    Sides::Pictures { before, after, .. } => after.as_ref().or(before.as_ref()),
                    _ => thing.face.as_ref(),
                };
                let picture = art.and_then(|art| upload(&mut self.pictures, cx.gpu, &format!("{}/{n}/card", entry.key), art));
                let tip = Tip::new(&thing.name, "Shows it before and after");
                let shot = Shot { id: &id, tip, note: &thing.note, picture, icon: icon(thing.kind), off: None };
                let tag = if thing.left_out { "Left out" } else { "" };
                if shot.pick(ui, CARD, n == on, tag).clicked {
                    cx.app.past.page.thing = n;
                }
            }
        });
        tall
    }

    /// How the two are looked at, over them.
    fn ways(&mut self, cx: &mut Cx<'_, '_>, entry: &Entry, thing: &Thing, on: usize, wide: f32) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let page = &mut cx.app.past.page;
        let waits = entry.stands == Stands::Waiting;
        let then = page.then.is_some();
        let one = (then || waits).then_some(if then { "Bring back only this" } else { "Keep this one" });
        let subject = matches!(thing.sides, Sides::Pictures { .. } | Sides::Text(_)) && one.is_none() && wide > 440.0;
        let right = if subject {
            (ui.calc_text_size(&thing.name)[0] + size::ICON + 2.0 * space::WORD).min(wide * 0.35)
        } else {
            one.map_or(0.0, |w| ui.calc_text_size(w)[0].ceil() + size::ICON + 3.0 * space::WORD)
        };
        bar::ground(ui, wide, size::TOOLBAR);
        let asks = &mut self.asks;
        let front = &mut self.front;
        bar::tools(ui, "history-ways", wide, right, |end, _| match end {
            bar::End::Left => front.seen.ways(ui, page, thing),
            bar::End::Right if subject => {
                let [x, y] = ui.cursor_screen_pos();
                icons::draw(ui, icon(thing.kind), [x, mid(y, size::TOOL, size::ICON)]);
                ui.set_cursor_screen_pos([x + size::ICON + space::ICON, y]);
                let name = crate::ui::kit::words::fit_middle(ui, &thing.name, right - size::ICON - space::WORD);
                bar::said(ui, &name);
                crate::ui::kit::tips::last(ui, &Tip::new(&thing.name, "The subject of this comparison"));
            }
            bar::End::Right => {
                let Some(words) = one else { return };
                if then {
                    let back = Button::new("history-only", words, "Makes this one as it was then, and leaves the rest").icon(Icon::Back);
                    if back.show(ui) {
                        asks.push(Ask::BringBack { key: entry.key.clone(), thing: Some(on) });
                    }
                } else {
                    let mut kept = !thing.left_out;
                    if button::check(ui, "history-part", &Tip::new(words, "Off, Keep leaves this one out"), &mut kept, false, None) {
                        asks.push(Ask::LeaveOut { key: entry.key.clone(), thing: on, out: !kept });
                    }
                }
            }
        });
        end_at(ui, [x, y + size::TOOLBAR]);
    }

    fn compare(&mut self, cx: &mut Cx<'_, '_>, thing: &Thing, on: usize, room: [f32; 2]) {
        let page = &cx.app.past.page;
        let sides = if page.then.is_some() { ["Then", "Now"] } else { ["Before", "After"] };
        let key = format!("{}/{on}", page.picked.as_deref().unwrap_or_default());
        let names = Names { sides, missing: MISSING };
        let play = self.front.seen.compare(cx, &mut self.pictures, &key, thing, names, room);
        self.asks.extend(play.map(Ask::Play));
    }

    /// The strip of time, and what names a moment on it.
    fn when(&mut self, cx: &mut Cx<'_, '_>, wide: f32) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let point = Button::new("history-point", "Save point\u{2026}", "Saves everything and gives this moment a name to go back to");
        ui.set_cursor_screen_pos([x + PAD, y + space::ICON]);
        if point.icon(Icon::Flag).width(MOMENTS - PAD).key(Bound::Panel(POINT_KEY)).show(ui) {
            self.asks.push(Ask::Point(String::new()));
        }
        ui.set_cursor_screen_pos([x + PAD, y + space::ICON + size::BUTTON + space::ICON]);
        let aside = Button::new("history-try", "Try something", "Saves everything and marks this moment. You keep what follows, or drop it all at once");
        let off = cx.app.past.trying().map(|_| "You are trying something already");
        if aside.icon(Icon::Duplicate).width(MOMENTS - PAD).off(off).show(ui) {
            self.asks.push(Ask::Try);
        }

        let page = &cx.app.past.page;
        let entries = self.book.entries();
        // The line has the book's places from the last to the first.
        let place = |key: &Option<String>| {
            let place = self.book.place(key.as_deref()?)?;
            self.line.binary_search_by(|n| place.cmp(n)).ok()
        };
        let tick = |n: usize| {
            let entry = &entries[self.line[n]];
            let day = self.days.binary_search_by_key(&n, |(at, _)| *at).map_or("", |at| self.days[at].1.as_str());
            Tick { much: (entry.edits as f32).min(MOST) / MOST, day, point: entry.is_point() }
        };
        let said = |n: usize| {
            let entry = &entries[self.line[n]];
            [entry.words.clone(), format!("{}, {}", entry.who_words(), date_line(entry.at))]
        };
        let count = self.line.len();
        let at = place(&page.then).unwrap_or(count);
        let strip = When { id: "history-when", count, tick: &tick, always: &self.always, at, picked: place(&page.picked), said: &said };
        ui.set_cursor_screen_pos([x + MOMENTS + PAD, y]);
        if let Some(to) = strip.show(ui, (wide - MOMENTS - PAD).max(1.0)) {
            self.asks.push(Ask::Look(self.line.get(to).map(|n| entries[*n].key.clone())));
        }
        end_at(ui, [x, y + WHEN]);
    }
}

/// What a kind is called alone, for the head of a clash.
pub(super) fn about(kind: Kind) -> &'static str {
    match kind {
        Kind::Values => "A value",
        Kind::Level => "The level",
        Kind::Object => "An object",
        Kind::Model => "A model",
        Kind::Texture => "A texture",
        Kind::Sound => "A sound",
        Kind::Script => "A script",
        Kind::Menu => "A menu",
        Kind::Sky => "The sky",
        Kind::Words => "Words",
        Kind::Package => "The package",
    }
}
