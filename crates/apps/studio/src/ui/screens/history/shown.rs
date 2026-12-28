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
use crate::ui::kit::layout::{self, Area, Dock, Len, Pad, Stick};
use crate::ui::kit::rename;
use crate::ui::kit::things::Banner;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{across, text};
use crate::ui::kit::when::{Tick, WHEN, When};
use crate::ui::shell::Cx;

const CARD: f32 = size::SCREEN_THUMB[1];
/// The most edits a mark of the strip grows with.
const MOST: usize = 12;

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
    /// The entry fills what the timeline leaves.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        let timeline = dock.cut(layout::Edge::Bottom, Len::Is(WHEN + 2.0 * space::icon()));
        dock.fill(|area| {
            if let Some((entry, detail)) = cx.app.past.front().map(|(e, d)| (e.clone(), d.cloned().unwrap_or_default())) {
                self.entry(cx, &entry, &detail, area);
            }
        });
        timeline.draw(ui, |area| self.when(cx, area));
    }

    fn entry(&mut self, cx: &mut Cx<'_, '_>, entry: &Entry, detail: &Arc<Detail>, area: Area) {
        let ui = cx.ui;
        let thing = cx.app.past.page.thing.min(detail.things.len().saturating_sub(1));
        self.front.turn(&entry.key, thing);
        if cx.app.past.renames.take_if(|key| *key == entry.key).is_some() {
            self.front.rename(entry);
        }
        area.scroll(ui, "##history-entry", |column| {
            column.inset(Pad::all(space::edge()), |head| head.put(|width| self.head(cx, entry, width)));
            #[cfg(feature = "native")]
            if !cx.app.past.page.choosing && cx.app.past.page.then.is_none()
                && let Some(id) = entry.key.strip_prefix("review:").and_then(|s| s.parse().ok())
                && let Some(item) = cx.app.reviews.get(id).cloned()
            {
                use crate::app::review::Kind;
                let compares = matches!(item.kind, Kind::Image | Kind::ChangeSet) && !detail.things.is_empty();
                let mut details = cx.app.past.page.review_details.unwrap_or(item.kind != Kind::ChangeSet);
                if compares {
                    column.inset(Pad::sides(space::edge(), 0.0), |head| head.put(|_| {
                        let words = if details { "Before and after" } else { "Review details" };
                        if Button::new("history-review-detail", words, "Switches between the comparison and the full proposal").show(ui) {
                            details = !details;
                            cx.app.past.page.review_details = Some(details);
                        }
                    }));
                }
                if details || !compares {
                    column.put(|_| {
                        Area::here(ui, ui.content_region_avail()).pad(Pad::all(space::edge())).draw(ui, |area| {
                            crate::ui::review::draw(cx, &mut self.review, &item, area.size(), item.kind != Kind::ChangeSet);
                        });
                    });
                    return;
                }
            }
            column.inset(Pad::sides(space::edge(), 0.0), |head| head.put(|width| self.above(cx, entry, detail, width)));
            column.put(|_| {
                let area = Area::here(ui, ui.content_region_avail());
                let then = cx.app.past.page.then.is_some();
                if cx.app.past.page.choosing && !detail.clashes.is_empty() {
                    let inset = area.pad(Pad::sides(space::edge(), 0.0));
                    inset.draw(ui, |area| self.settle(cx, entry, detail, area));
                } else if detail.things.is_empty() || entry.is_point() && !then {
                    let inset = area.pad(Pad::sides(space::edge(), 0.0));
                    inset.draw(ui, |area| self.empty(cx, entry, then, area.size()));
                } else {
                    self.body(cx, entry, detail, thing, area);
                }
            });
        });
    }

    fn empty(&mut self, cx: &mut Cx<'_, '_>, entry: &Entry, then: bool, room: [f32; 2]) {
        let ui = cx.ui;
        if cx.app.past_waits(&entry.key) {
            feedback::quiet(ui, "What it changed is being read", room);
        } else if then {
            feedback::empty(ui, "history-same", Icon::Clock, "It is as it was then", "Nothing that is kept changed after this", None, room);
        } else if entry.is_point() {
            let hint = "Everything can go back to how it was here. What came after stays in the list";
            let act = Some(("Go back to here", "Makes everything as it was then, as a new entry"));
            if feedback::empty(ui, "history-at-point", Icon::Flag, "A save point", hint, act, room) {
                self.asks.push(Ask::BringBack { key: entry.key.clone(), thing: None });
            }
        } else {
            let act = opens(entry).then_some(("Open it", "Brings it to the front, where it is edited"));
            if feedback::empty(ui, "history-nothing", icon(entry.kind), "There is nothing of it to compare here", "Its own page shows it whole", act, room) {
                self.asks.push(Ask::Open(entry.key.clone()));
            }
        }
    }

    fn head(&mut self, cx: &mut Cx<'_, '_>, entry: &Entry, width: f32) {
        let ui = cx.ui;
        let looking = cx.app.past.page.then.is_some() || cx.app.past.page.choosing;
        let verbs = if looking { Vec::new() } else { verbs(entry) };
        let buttons: Vec<_> = verbs.iter().map(|verb| [verb.control().natural(ui), size::dialog_button_height()]).collect();
        let actions = buttons.iter().map(|size| size[0]).sum::<f32>() + space::word() * buttons.len().saturating_sub(1) as f32;
        let summary = under(entry, cx.app.past.now_ms());
        let height = size::field() + size::BODY_LINE;
        if !buttons.is_empty() && width >= actions + size::LIST_SIDE_MIN + space::edge() {
            layout::across(ui, [width, height], &[Len::REST, Len::Is(actions)], space::edge(), |n, cell| {
                if n == 0 {
                    self.heading(ui, entry, &summary, cell.width());
                } else {
                    cell.stick(Stick::Left, [cell.width(), size::dialog_button_height()]).draw(ui, |cell| {
                        self.verbs(ui, &verbs, &buttons, cell.width());
                    });
                }
            });
        } else {
            layout::column_wide(ui, width, |column| {
                column.gap(space::icon());
                column.put(|width| self.heading(ui, entry, &summary, width));
                if !buttons.is_empty() {
                    column.put(|width| self.verbs(ui, &verbs, &buttons, width));
                }
            });
        }
    }

    fn heading(&mut self, ui: &Ui, entry: &Entry, summary: &str, width: f32) {
        layout::column_wide(ui, width, |column| {
            column.band(size::field(), |area| self.title(ui, entry, area));
            column.band(size::BODY_LINE, |area| {
                let (at, _) = area.corners();
                text(ui, &theme::paint(), at[0], at[1], area.height(), area.width(), t::DIM, summary);
            });
        });
    }

    fn verbs(&mut self, ui: &Ui, verbs: &[Verb], buttons: &[[f32; 2]], width: f32) {
        layout::flow(ui, width, [space::word(), space::icon()], buttons, |n, area| {
            if verbs[n].control().width(area.width()).show(ui) {
                self.asks.push(verbs[n].ask.clone());
            }
        });
    }

    fn title(&mut self, ui: &Ui, entry: &Entry, area: Area) {
        if let Some((words, focus)) = &mut self.front.renaming {
            let taking_focus = std::mem::take(focus);
            if taking_focus {
                ui.set_keyboard_focus_here();
            }
            let tip = Tip::new("What was done", "Return or leaving the field keeps the title. Escape restores it. A blank title uses the original").key(Bound::Focused("Return"));
            TextField::new("history-words", tip, &entry.words, area.width().min(size::FORM_W)).select_all().show(ui, words);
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
        let mine = can_rename(entry);
        let width = {
            let _title = crate::ui::kit::words::push_title(ui);
            ui.calc_text_size(&entry.words)[0].ceil()
        };
        let cells = [Len::Is(width.min((area.width() - size::field() - space::icon()).max(0.0))), Len::Is(size::field())];
        let cells = if mine { &cells[..] } else { &[Len::REST] };
        layout::across(ui, area.size(), cells, space::icon(), |n, cell| {
            if n == 0 {
                let _title = crate::ui::kit::words::push_title(ui);
                let (at, _) = cell.corners();
                text(ui, &theme::paint(), at[0], at[1], cell.height(), cell.width(), t::TEXT, &entry.words);
            } else {
                let rename = Tool::new("history-rename", Icon::Label, "Rename", "Gives this entry other words. What it did stays the same");
                if rename.side(size::field()).key(Bound::Panel(RENAME_KEY)).show(ui) {
                    self.front.rename(entry);
                }
            }
        });
    }

    /// What is true of the whole of it: that the past is looked at, or what
    /// an assistant was asked for.
    fn above(&mut self, cx: &mut Cx<'_, '_>, entry: &Entry, detail: &Arc<Detail>, wide: f32) {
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
        }
    }

    /// What an assistant was asked for, and what to change of what it made.
    fn told(&mut self, cx: &mut Cx<'_, '_>, entry: &Entry, detail: &Arc<Detail>, width: f32) {
        let ui = cx.ui;
        let note = if detail.asked.trim().is_empty() {
            entry.about.clone()
        } else {
            format!("You asked “{}”", detail.asked)
        };
        layout::column_wide(ui, width, |column| {
            column.gap(space::icon());
            if !note.is_empty() {
                let line = note.split_whitespace().collect::<Vec<_>>().join(" ");
                column.band(size::row(), |area| {
                    layout::across(ui, area.size(), &[Len::Is(size::ICON), Len::REST], space::word(), |n, cell| {
                        if n == 0 {
                            let (at, _) = cell.stick(Stick::Centre, [size::ICON; 2]).corners();
                            icons::draw(ui, Icon::Chat, at);
                        } else {
                            let short = crate::ui::kit::words::fit(ui, &line, cell.width());
                            crate::ui::kit::words::readout(ui, &short, Some(t::LABEL));
                            crate::ui::kit::tips::last(ui, &Tip::new("Request", &note));
                        }
                    });
                });
            }
            column.put(|width| {
                let send = Button::new("history-send", "Send", "Asks for it again, changed as you say").beside_field();
                let off = self.front.say.trim().is_empty().then_some("Say what to change first");
                let tip = Tip::new("What to change", "It makes this again as you say. You still keep or discard it").key(Bound::Focused("Return"));
                let mut ask = false;
                layout::across(ui, [width, size::field()], &[Len::REST, Len::Is(send.natural(ui))], space::word(), |n, cell| {
                    if n == 0 {
                        TextField::new("history-say", tip, "Say what to change", cell.width()).show(ui, &mut self.front.say);
                        ask |= returned(ui) && off.is_none();
                    } else {
                        ask |= send.width(cell.width()).off(off).show(ui);
                    }
                });
                if ask {
                    let words = std::mem::take(&mut self.front.say).trim().to_owned();
                    self.asks.push(Ask::Say { key: entry.key.clone(), words });
                }
            });
        });
    }

    /// The things, the one shown and its values.
    fn body(&mut self, cx: &mut Cx<'_, '_>, entry: &Entry, detail: &Arc<Detail>, on: usize, area: Area) {
        let ui = cx.ui;
        let Some(thing) = detail.things.get(on) else { return };
        let mut dock = Dock::new(ui, area);
        if detail.things.len() > 1 {
            dock.gap(space::edge());
            let cards = Self::things_height(detail.things.len(), area.width());
            if area.height() > PICTURE + cards + size::DIALOG_BUTTON[0] {
                dock.top(cards, |area| self.things(cx, entry, detail, on, area));
            } else {
                dock.top(size::field(), |area| {
                    let names: Vec<_> = detail.things.iter().map(|thing| thing.name.as_str()).collect();
                    let tip = Tip::new("What changed", "Pick a thing to see it before and after");
                    if let Some(picked) = Combo::new("history-thing", tip, &thing.name, area.width().min(size::DIALOG_PREVIEW)).choose(ui, &names, on) {
                        cx.app.past.page.thing = picked;
                    }
                });
            }
            dock.gap(0.0);
        }
        dock.top(size::toolbar(), |area| self.ways(cx, entry, thing, on, area.width()));
        let sides = if cx.app.past.page.then.is_some() { ["Then", "Now"] } else { ["Before", "After"] };
        if !has_picture(thing) {
            dock.fill(|area| self.values(ui, entry, thing, on, area.size(), sides));
            return;
        }
        let remaining = dock.rest();
        let values = self.front.seen.history_values_height(thing, remaining.width(), remaining.height());
        let mut dock = Dock::new(ui, remaining);
        let values = dock.cut(layout::Edge::Bottom, Len::Is(values));
        dock.fill(|area| {
            if thing.sides == Sides::None {
                feedback::empty(ui, "history-drawing", icon(thing.kind), "Drawing it before and after…", "The first one takes longest", None, area.size());
            } else {
                self.compare(cx, thing, on, area.size());
            }
        });
        values.draw(ui, |area| self.values(ui, entry, thing, on, area.size(), sides));
    }

    /// The values of the thing shown. One that is pressed goes back.
    fn values(&mut self, ui: &Ui, entry: &Entry, thing: &Thing, on: usize, room: [f32; 2], sides: [&str; 2]) {
        let back = self.front.seen.history_values(ui, thing, room, sides);
        self.asks.extend(back.map(|value| Ask::UndoValue { key: entry.key.clone(), thing: on, value }));
    }

    fn things_height(count: usize, width: f32) -> f32 {
        let long = (CARD + space::edge()) * count as f32 - space::edge();
        Shot::pick_height(CARD) + if long > width { theme::SCROLLBAR_W } else { 0.0 }
    }

    /// A card for each thing that changed, in one scrolling strip.
    fn things(&mut self, cx: &mut Cx<'_, '_>, entry: &Entry, detail: &Arc<Detail>, on: usize, area: Area) {
        let ui = cx.ui;
        let cells = vec![Len::Is(CARD); detail.things.len()];
        let width = (CARD + space::edge()) * cells.len() as f32 - space::edge();
        across(ui, "history-things", area.size(), || {
            layout::across(ui, [width, Shot::pick_height(CARD)], &cells, space::edge(), |n, cell| {
                let thing = &detail.things[n];
                let id = format!("history-thing-{n}");
                let art = match &thing.sides {
                    Sides::Pictures { before, after, .. } => after.as_ref().or(before.as_ref()),
                    _ => thing.face.as_ref(),
                };
                let picture = art.and_then(|art| upload(&mut self.pictures, cx.gpu, &format!("{}/{n}/card", entry.key), art));
                let tip = Tip::new(&thing.name, "Shows it before and after");
                let shot = Shot { id: &id, tip, note: &thing.note, picture, icon: icon(thing.kind), off: None };
                let tag = if thing.left_out { "Left out" } else { "" };
                if shot.pick(ui, cell.width(), n == on, tag).clicked {
                    cx.app.past.page.thing = n;
                }
            });
        });
    }

    /// How the two are looked at, over them.
    fn ways(&mut self, cx: &mut Cx<'_, '_>, entry: &Entry, thing: &Thing, on: usize, wide: f32) {
        let ui = cx.ui;
        let page = &mut cx.app.past.page;
        let waits = entry.stands == Stands::Waiting;
        let then = page.then.is_some();
        let one = (then || waits).then_some(if then { "Bring back only this" } else { "Keep this one" });
        let subject = matches!(thing.sides, Sides::Pictures { .. } | Sides::Text(_)) && one.is_none() && wide > size::FORM_W;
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
                layout::across(ui, [right, size::TOOL], &[Len::Is(size::ICON), Len::REST], space::icon(), |n, cell| {
                    if n == 0 {
                        let (at, _) = cell.stick(Stick::Centre, [size::ICON; 2]).corners();
                        icons::draw(ui, icon(thing.kind), at);
                    } else {
                        let name = crate::ui::kit::words::fit_middle(ui, &thing.name, cell.width());
                        bar::said(ui, &name);
                        crate::ui::kit::tips::last(ui, &Tip::new(&thing.name, "The subject of this comparison"));
                    }
                });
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
    }

    fn compare(&mut self, cx: &mut Cx<'_, '_>, thing: &Thing, on: usize, room: [f32; 2]) {
        let page = &cx.app.past.page;
        let sides = if page.then.is_some() { ["Then", "Now"] } else { ["Before", "After"] };
        let key = format!("{}/{on}", page.picked.as_deref().unwrap_or_default());
        let names = Names { sides, missing: MISSING };
        let play = self.front.seen.compare(cx, &mut self.pictures, &key, thing, names, room);
        self.asks.extend(play.map(Ask::Play));
    }

    /// The timeline and the actions beside it.
    fn when(&mut self, cx: &mut Cx<'_, '_>, area: Area) {
        let ui = cx.ui;
        let point = Button::new("history-point", "Save point…", "Saves everything and gives this moment a name to go back to")
            .icon(Icon::Flag).key(Bound::Panel(POINT_KEY));
        let off = cx.app.past.trying().map(|_| "You are trying something already");
        let aside = Button::new("history-try", "Try something", "Saves everything and marks this moment. You keep what follows, or drop it all at once")
            .icon(Icon::Duplicate).off(off);
        let actions = point.natural(ui).max(aside.natural(ui));
        area.paint(t::PANE);
        bar::bottom_border(area.corners().0, area.width());
        area.pad(Pad::sides(space::edge(), space::icon())).draw(ui, |area| {
            let parts = [Len::Part { share: 0.5, least: 0.0, most: actions }, Len::REST];
            layout::across(ui, area.size(), &parts, space::edge(), |n, cell| {
                if n == 0 {
                    let high = 2.0 * size::button() + space::icon();
                    cell.stick(Stick::Left, [cell.width(), high]).draw(ui, |cell| {
                        layout::column_wide(ui, cell.width(), |column| {
                            column.gap(space::icon());
                            column.put(|width| {
                                if point.width(width).show(ui) {
                                    self.asks.push(Ask::Point(String::new()));
                                }
                            });
                            column.put(|width| {
                                if aside.width(width).show(ui) {
                                    self.asks.push(Ask::Try);
                                }
                            });
                        });
                    });
                } else {
                    self.timeline(cx, cell.width());
                }
            });
        });
    }

    fn timeline(&mut self, cx: &mut Cx<'_, '_>, width: f32) {
        let ui = cx.ui;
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
            Tick { much: entry.edits.min(MOST) as f32 / MOST as f32, day, point: entry.is_point() }
        };
        let said = |n: usize| {
            let entry = &entries[self.line[n]];
            [entry.words.clone(), format!("{}, {}", entry.who_words(), date_line(entry.at))]
        };
        let count = self.line.len();
        let at = place(&page.then).unwrap_or(count);
        let strip = When { id: "history-when", count, tick: &tick, always: &self.always, at, picked: place(&page.picked), said: &said };
        if let Some(to) = strip.show(ui, width) {
            self.asks.push(Ask::Look(self.line.get(to).map(|n| entries[*n].key.clone())));
        }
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
