//! The entry picked, over the document: its words and what can be done with
//! it, the things it changed, the one shown before and after, that one's
//! values, and the strip of time along the foot.

use std::collections::BTreeSet;
use std::sync::Arc;

use dear_imgui_rs::Ui;

use super::{History, KEEP_KEY, LOOK_KEY, OPEN_KEY, POINT_KEY, RENAME_KEY, UNDO_KEY, hour, icon, keep, opens, undo, upload};
use crate::app::dates::{date_line, day_heading};
use crate::app::frame::plural;
use crate::app::past::{Art, Ask, Detail, Drawing, Entry, Kind, Sides, Stands, Thing, Wave, Way, Who};
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::button::{self, Button, Tone, Tool};
use crate::ui::kit::card::Shot;
use crate::ui::kit::compare::text::{Pair, lines};
use crate::ui::kit::compare::waves::{Lane, WaveHit, waves};
use crate::ui::kit::compare::{self, Compare, Ghost, Sight};
use crate::ui::kit::delta::{DELTA, Delta};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{TextField, returned};
use crate::ui::kit::icon::{self as icons, Icon};
use crate::ui::kit::tabs;
use crate::ui::kit::things::Banner;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{across, end_at, mid, scroll, text};
use crate::ui::kit::when::{Tick, WHEN, When};
use crate::ui::shell::Cx;

/// Round everything but the strip of time.
const PAD: f32 = 12.0;
const TITLE: f32 = 24.0;
const UNDER: f32 = 18.0;
/// A card of the things changed.
const CARD: f32 = 128.0;
/// The least the picture is given, and the most its values are.
const PICTURE: f32 = 180.0;
const VALUES: usize = 4;
/// From this width on values stand in two columns.
const TWO: f32 = 860.0;
/// How far a key moves the line, as a share of the picture.
const NUDGE: f32 = 0.02;
/// The room at the left of the strip of time, for what names a moment.
const MOMENTS: f32 = 132.0;
/// The most edits a mark of the strip grows with.
const MOST: f32 = 12.0;

const WAYS: [(&str, &str); 3] = [
    ("Line", "One over the other, with a line to drag"),
    ("Side by side", "Both at once"),
    ("Blink", "One after the other, so that what moved stands out"),
];
/// What stands in the place of a side that is not there.
const MISSING: [&str; 2] = ["It was not there", "It is gone"];
const COLUMNS: [(&str, &str); 2] = [("Side by side", "Both at once"), ("In one", "What went over what came")];

/// What the document keeps between frames.
#[derive(Default)]
pub(super) struct Front {
    /// The entry and the thing the rest is of.
    of: Option<(String, usize)>,
    sight: Sight,
    /// The folds of a text that were opened.
    open: BTreeSet<usize>,
    /// The words being typed for the entry, and whether to take the keyboard.
    renaming: Option<(String, bool)>,
    /// Every value is listed.
    all: bool,
    /// What an assistant is told to change.
    say: String,
}

impl Front {
    /// The line between before and after, moved by a key.
    pub(super) fn nudge(&mut self, by: f32) {
        self.sight.line = (self.sight.line + by * NUDGE).clamp(0.0, 1.0);
    }

    pub(super) fn rename(&mut self, entry: &Entry) {
        self.renaming = Some((entry.words.clone(), true));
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
        self.sight = Sight::default();
        self.open.clear();
        self.all = false;
    }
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
    fn button(&self) -> Button<'_> {
        Button::new(self.id, self.words, self.does).icon(self.icon).tone(self.tone).key(self.key)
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
    if let Some(ask) = undo(entry) {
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
        out.push_str(&format!(", {} edits", entry.edits));
    }
    if !entry.package.is_empty() {
        out.push_str(&format!(". In {}", entry.package));
    }
    if !entry.about.is_empty() {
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
        self.above(cx, entry, detail, left, wide);
        let top = ui.cursor_screen_pos()[1];
        let room = [wide, (foot - PAD - top).max(1.0)];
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
            self.body(cx, entry, detail, thing, room);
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
        let [_, tall] = size::DIALOG_BUTTON;
        let widths: Vec<f32> = verbs.iter().map(|v| v.button().dialog(ui).natural(ui).max(size::DIALOG_BUTTON[0])).collect();
        let all: f32 = widths.iter().sum::<f32>() + space::WORD * widths.len().saturating_sub(1) as f32;
        let mut at = x + wide - all;
        for (verb, w) in verbs.iter().zip(&widths) {
            ui.set_cursor_screen_pos([at, y]);
            if verb.button().dialog(ui).show(ui) {
                self.asks.push(verb.ask.clone());
            }
            at += w + space::WORD;
        }
        let room = (wide - all - PAD).max(80.0);
        self.title(ui, entry, [x, mid(y, tall, TITLE)], room);
        let words = under(entry, cx.app.past.now_ms());
        text(ui, &theme::paint(), x, y + tall + 2.0, UNDER, wide, t::LABEL, &words);
        end_at(ui, [x, y + tall + 2.0 + UNDER + space::EDGE]);
    }

    fn title(&mut self, ui: &Ui, entry: &Entry, [x, y]: [f32; 2], room: f32) {
        let mine = matches!(entry.stands, Stands::Kept | Stands::Undone | Stands::Point { .. }) && entry.who != Who::Commit && !entry.key.starts_with("review:");
        if let Some((words, focus)) = &mut self.front.renaming {
            ui.set_cursor_screen_pos([x, mid(y, TITLE, size::FIELD)]);
            if std::mem::take(focus) {
                ui.set_keyboard_focus_here();
            }
            let tip = Tip::new("What was done", "Return keeps the words. Empty, the entry gets its own back").key(Bound::Focused("Return"));
            TextField::new("history-words", tip, &entry.words, room.min(520.0)).show(ui, words);
            if returned(ui) {
                self.asks.push(Ask::Rename { key: entry.key.clone(), words: words.trim().to_owned() });
                self.front.renaming = None;
            } else if ui.is_item_deactivated() {
                self.front.renaming = None;
            }
            return;
        }
        let pen = if mine { size::TOOL + space::ICON } else { 0.0 };
        let used = {
            let _title = theme::push_title(ui);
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
        } else if let Some(at) = cx.app.past.trying().map(|point| point.at) {
            let words = format!("You are trying something, since {}", date_line(at));
            let acts = [
                Button::new("history-tried-keep", "Keep it", "Leaves everything as it is by now").tone(Tone::Primary),
                Button::new("history-tried-drop", "Drop it", "Makes everything as it was when you began, as a new entry. What is not saved goes back by Undo, and Redo has it"),
            ];
            let about = "Save and play as always. Drop it, and everything goes back at once. The list keeps what you tried.";
            let banner = Banner { level: Level::Info, words: &words, amount: "", bar: None, about, note: "", acts: &acts };
            self.asks.extend(banner.show(ui, wide).map(|n| Ask::Tried { keep: n == 0 }));
        } else if entry.stands == Stands::Waiting {
            self.told(cx, entry, detail, wide);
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
        if !detail.asked.is_empty() {
            icons::draw(ui, Icon::Chat, [x, at + 2.0]);
            let words = format!("You asked: \u{201c}{}\u{201d}", detail.asked);
            text(ui, &theme::paint(), x + size::ICON + space::WORD, at, size::ROW, wide - size::ICON - space::WORD, t::LABEL, &words);
            at += size::ROW + space::ICON;
        }
        let send = Button::new("history-send", "Send", "Asks for it again, changed as you say").beside_field();
        let send_w = send.natural(ui);
        let off = self.front.say.trim().is_empty().then_some("Say what to change first");
        ui.set_cursor_screen_pos([x, at]);
        let tip = Tip::new("What to change", "It makes this again as you say. You still keep or discard it").key(Bound::Focused("Return"));
        TextField::new("history-say", tip, "Say what to change", (wide - send_w - space::WORD).min(560.0)).show(ui, &mut self.front.say);
        let enter = returned(ui) && off.is_none();
        ui.same_line_with_spacing(0.0, space::WORD);
        if send.off(off).show(ui) || enter {
            let words = std::mem::take(&mut self.front.say).trim().to_owned();
            self.asks.push(Ask::Say { key: entry.key.clone(), words });
        }
        end_at(ui, [x, at + size::FIELD]);
    }

    /// The things, the one that is shown, and its values.
    fn body(&mut self, cx: &mut Cx<'_, '_>, entry: &Entry, detail: &Arc<Detail>, on: usize, room: [f32; 2]) {
        let ui = cx.ui;
        let [x, mut y] = ui.cursor_screen_pos();
        let foot = y + room[1];
        // Where there is little room the cards go before the picture does.
        if detail.things.len() > 1 && room[1] > PICTURE + Shot::pick_height(CARD) + 80.0 {
            y += self.things(cx, entry, detail, on, room[0]) + space::EDGE;
        }
        let Some(thing) = detail.things.get(on) else { return };
        let values = self.values_height(thing, room[0], foot - y);
        ui.set_cursor_screen_pos([x, y]);
        self.ways(cx, entry, thing, on, room[0]);
        y += size::TOOLBAR;
        ui.set_cursor_screen_pos([x, y]);
        let picture = [room[0], (foot - y - values).max(60.0)];
        if !has_picture(thing) {
            // Its values are all there is to see.
            self.values(cx, entry, thing, on, [room[0], foot - y]);
            return;
        }
        if thing.sides == Sides::None {
            feedback::empty(ui, "history-drawing", icon(thing.kind), "Drawing it before and after\u{2026}", "The first one takes longest", None, picture);
        } else {
            self.compare(cx, thing, on, picture);
        }
        if values > 0.0 {
            ui.set_cursor_screen_pos([x, y + picture[1]]);
            self.values(cx, entry, thing, on, [room[0], values]);
        }
    }

    /// A card for each thing it changed. How tall they are.
    fn things(&mut self, cx: &mut Cx<'_, '_>, entry: &Entry, detail: &Arc<Detail>, on: usize, wide: f32) -> f32 {
        let ui = cx.ui;
        let long = detail.things.len() as f32 * (CARD + space::EDGE) - space::EDGE;
        let tall = Shot::pick_height(CARD) + if long > wide { theme::SCROLLBAR_W } else { 0.0 };
        across(ui, "history-things", [wide, tall], || {
            for (n, thing) in detail.things.iter().enumerate() {
                if n > 0 {
                    ui.same_line_with_spacing(0.0, space::EDGE);
                }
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
        let right = one.map_or(0.0, |w| ui.calc_text_size(w)[0].ceil() + size::ICON + 3.0 * space::WORD);
        let asks = &mut self.asks;
        let front = &mut self.front;
        bar::tools(ui, "history-ways", wide, right, |end, _| match end {
            bar::End::Left => match &thing.sides {
                Sides::Pictures { moved, .. } => {
                    let way = Way::ALL.iter().position(|w| *w == page.way).unwrap_or(0);
                    if let Some(n) = tabs::switch(ui, "history-way", &WAYS, way) {
                        page.way = Way::ALL[n];
                    }
                    bar::gap(ui);
                    let near = front.sight.is_near();
                    if Tool::new("history-nearer", Icon::Add, "Nearer", "Shows less of it, larger").key(Bound::Focused("+")).show(ui) {
                        front.sight.step(true);
                    }
                    bar::next(ui);
                    let far = (!near).then_some("All of it is in sight");
                    if Tool::new("history-farther", Icon::Remove, "Farther", "Shows more of it, smaller").key(Bound::Focused("-")).off(far).show(ui) {
                        front.sight.step(false);
                    }
                    bar::next(ui);
                    if Tool::new("history-fit", Icon::Fit, "All of it", "Fits it into its room").key(Bound::Focused("0")).off(far).show(ui) {
                        front.sight.fit();
                    }
                    if !moved.is_empty() {
                        bar::gap(ui);
                        let shown = !page.no_ghosts;
                        if Tool::new("history-ghosts", Icon::Move, "What moved", "Shows where moved things stood and stand").switch(shown).show(ui) {
                            page.no_ghosts = shown;
                        }
                        bar::next(ui);
                        bar::said(ui, &format!("{} moved", plural(moved.len(), "thing", "things")));
                    }
                }
                Sides::Text(_) => {
                    let way = usize::from(page.way != Way::Beside && page.way != Way::Line);
                    if let Some(n) = tabs::switch(ui, "history-columns", &COLUMNS, way) {
                        page.way = [Way::Beside, Way::Blink][n];
                    }
                }
                Sides::None => bar::said(ui, &match &thing.drawing {
                    Drawing::Same => format!("{} looks the same before and after", thing.name),
                    Drawing::Failed(why) => format!("{} has no picture. {why}", thing.name),
                    Drawing::No | Drawing::Coming | Drawing::Done => thing.name.clone(),
                }),
                Sides::Waves { .. } => bar::said(ui, &thing.name),
            },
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
        let ui = cx.ui;
        let page = &cx.app.past.page;
        let names = if page.then.is_some() { ["Then", "Now"] } else { ["Before", "After"] };
        let key = page.picked.clone().unwrap_or_default();
        match &thing.sides {
            Sides::Pictures { before, after, pixels, moved } => {
                let way = match page.way {
                    Way::Line => compare::Way::Line,
                    Way::Beside => compare::Way::Beside,
                    Way::Blink => compare::Way::Blink,
                };
                let ghosts: Vec<Ghost<'_>> =
                    if page.no_ghosts { Vec::new() } else { moved.iter().map(|m| Ghost { name: &m.name, was: m.was, is: m.is }).collect() };
                let mut up = |side: &str, art: &Option<Art>| art.as_ref().and_then(|art| upload(&mut self.pictures, cx.gpu, &format!("{key}/{on}/{side}"), art));
                let pictures = [up("before", before), up("after", after)];
                Compare {
                    id: "history-compare",
                    tip: Tip::new(&thing.name, "Drag to see more of one. The wheel goes nearer"),
                    names,
                    pictures,
                    missing: MISSING,
                    pixels: *pixels,
                    ghosts: &ghosts,
                    way,
                }
                .show(ui, room, &mut self.front.sight);
            }
            Sides::Waves { before, after } => {
                let lanes = [lane(before.as_ref(), names[0], MISSING[0]), lane(after.as_ref(), names[1], MISSING[1])];
                let hit = waves(ui, "history-waves", &lanes, cx.app.past.playing, room);
                self.asks.extend(hit.map(|hit| match hit {
                    WaveHit::Play(n, along) => Ask::Play(Some((n, along))),
                    WaveHit::Stop => Ask::Play(None),
                }));
            }
            Sides::Text(rows) => {
                let pairs: Vec<Pair<'_>> = rows.iter().map(|r| Pair { was: side(&r.was), is: side(&r.is) }).collect();
                lines(ui, "history-text", names, &pairs, page.way != Way::Blink, &mut self.front.open, room);
            }
            Sides::None => {}
        }
    }

    /// The room the values under the picture take.
    fn values_height(&self, thing: &Thing, wide: f32, room: f32) -> f32 {
        if thing.values.is_empty() || !has_picture(thing) {
            return 0.0;
        }
        let rows = thing.values.len().div_ceil(if wide >= TWO { 2 } else { 1 });
        let rows = if self.front.all { rows } else { rows.min(VALUES) };
        let want = space::EDGE + size::TOOLBAR + rows as f32 * DELTA;
        want.min((room - size::TOOLBAR - PICTURE).max(0.0))
    }

    /// What changed of the thing shown, each value with its own way back.
    fn values(&mut self, cx: &mut Cx<'_, '_>, entry: &Entry, thing: &Thing, on: usize, room: [f32; 2]) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let top = y + space::EDGE;
        let columns = if room[0] >= TWO { 2 } else { 1 };
        let shown = if self.front.all { thing.values.len() } else { thing.values.len().min(VALUES * columns) };
        let head = if thing.values.is_empty() { "Nothing else is known about it".to_owned() } else { plural(thing.values.len(), "value changed", "values changed") };
        let used = {
            let _bold = theme::push_bold(ui);
            text(ui, &theme::paint(), x, top, size::TOOLBAR, room[0], t::TEXT, &head)
        };
        if shown < thing.values.len() || self.front.all {
            let words = if self.front.all { "Show fewer" } else { "Show all" };
            ui.set_cursor_screen_pos([x + used + space::EDGE, mid(top, size::TOOLBAR, size::BUTTON)]);
            if Button::new("history-values-all", words, "Lists every value, or the first few").tone(Tone::Link).show(ui) {
                self.front.all ^= true;
            }
        }
        let from = top + size::TOOLBAR;
        ui.set_cursor_screen_pos([x, from]);
        scroll(ui, "history-values", [room[0], (y + room[1] - from).max(1.0)], || {
            let [x, y] = ui.cursor_screen_pos();
            let gap = 2.0 * PAD;
            let each = ((ui.content_region_avail()[0] - gap * (columns - 1) as f32) / columns as f32).floor();
            let down = shown.div_ceil(columns);
            for (n, value) in thing.values.iter().take(shown).enumerate() {
                // Down the first column, then the next.
                let (column, row) = (n / down.max(1), n % down.max(1));
                ui.set_cursor_screen_pos([x + column as f32 * (each + gap), y + row as f32 * DELTA]);
                let delta = Delta {
                    id: &format!("history-value-{n}"),
                    name: &value.name,
                    was: &value.was,
                    is: &value.is,
                    share: value.share,
                    undone: value.undone,
                    off: value.off.as_deref(),
                };
                if delta.show(ui, each) {
                    self.asks.push(Ask::UndoValue { key: entry.key.clone(), thing: on, value: n });
                }
            }
            end_at(ui, [x, y + down as f32 * DELTA]);
        });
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

/// Whether `thing` is seen, or will be.
fn has_picture(thing: &Thing) -> bool {
    thing.sides != Sides::None || thing.drawing == Drawing::Coming
}

fn lane<'a>(wave: Option<&'a Wave>, name: &'a str, missing: &'a str) -> Lane<'a> {
    Lane { name, peaks: wave.map_or(&[][..], |w| &w.peaks[..]), seconds: wave.map_or(0.0, |w| w.seconds), missing }
}

fn side(line: &Option<(usize, String)>) -> Option<(usize, &str)> {
    line.as_ref().map(|(n, words)| (*n, words.as_str()))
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
