//! What was said and done, from the first message down
//! (docs/apps/studio/assistant.md, "The panel").
//!
//! It is drawn part by part (`crate::assistant::steps`): what somebody said,
//! a change, or all the steps between two answers as one line. A part outside
//! the scroll view keeps its measured height. While the end is in view it
//! stays there as more comes. A turn of the wheel leaves it and a text that
//! comes in lumps is shown at an even speed.
//!
//! It begins at the top of the pane and grows down, like a page.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::path::PathBuf;

use dear_imgui_rs::{Key, MouseButton, Ui};
use serde_json::Value;

use crate::app::{App, dates};
use crate::assistant::conversation::{Changed, Conversation, Entry, Went, Yours};
use crate::assistant::says;
use crate::assistant::steps::{self, Part};
use crate::assistant::wire::clip;
use crate::ui::interact;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Column, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::motion::{self, Swap, Ways};
use crate::ui::kit::popup_anchor::Rect;
use crate::ui::kit::talk::states::{self, Act, Live};
use crate::ui::kit::talk::{self, Gist, Wipe, Work};
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::kit::markdown;
use crate::ui::shell::Cx;

use super::{Assistant, Pictures};

/// Rows of a change that show before the rest is asked for.
const ROWS: usize = 6;
/// The longest a tool's own words are when they are folded open.
const SHOWN: usize = 6000;
/// How many characters a second a text comes in at the least, and what part
/// of those that wait.
const SPEED: (f32, f32) = (300.0, 6.0);
/// How an answer is set: the size of its letters, and a line.
const ANSWER: [f32; 2] = [12.5, 19.0];
/// Round all that was said.
pub(super) const ROUND: Pad = Pad { left: 15.0, top: 14.0, right: 15.0, bottom: 12.0 };
/// The room between two parts, and over what can be done with an answer.
const OVER: f32 = 12.0;
const OVER_ACTS: f32 = 6.0;
/// The button that goes to the end is this far over the foot.
const NEWEST_UNDER: f32 = 8.0;
/// How many of the last steps show while it works.
const LIVE: usize = 3;
/// How long a message, and a card, takes to rise into place, in seconds.
const MESSAGE_RISES: f32 = 0.35;
const CARD_RISES: f32 = 0.45;
/// How long a card says that it is kept before it is one line.
const KEPT_FOR: f32 = 2.0;
/// How long a step is over before it is not what goes on any more, in
/// milliseconds, and how long an answer stands still before more is awaited,
/// in seconds.
const STEP_LINGERS: u64 = 1000;
const ANSWER_LINGERS: f32 = 1.0;

#[derive(Default)]
pub(super) struct Said {
    /// The conversation these are of.
    of: String,
    /// Each part's look, in short, and how tall it was drawn so.
    tall: Vec<(u64, f32)>,
    /// How tall all of it was.
    content: f32,
    follow: bool,
    /// How many answers there were when the end was last in view.
    seen: usize,
    /// How far down it was at the last frame.
    was: f32,
    /// Frames in which a part that was just opened does not move the page.
    hold: u8,
    /// The text that is coming, how many of its characters show, and for how
    /// long all of them have.
    coming: Option<(String, f32, f32)>,
    moves: Moves,
}

/// What of a conversation is on its way.
#[derive(Default)]
struct Moves {
    ways: Ways,
    /// The line of what works now.
    line: Swap,
    /// Where the line between before and after stands on each card.
    wipes: HashMap<String, Wipe>,
    /// It was thinking in the last frame: a first step takes that line over.
    thinks: bool,
    /// Something of the part drawn now has not arrived.
    under_way: bool,
}

impl Moves {
    fn arrive(&mut self, ui: &Ui, name: &str, secs: f32) -> f32 {
        let at = self.ways.arrive(ui, name, secs);
        self.under_way |= at < 1.0;
        at
    }

    fn turn(&mut self, ui: &Ui, name: &str, on: bool) -> f32 {
        let at = self.ways.turn(ui, name, on, motion::RISE);
        self.under_way |= at != f32::from(u8::from(on));
        at
    }
}

/// What the owner did in it, done once it is drawn.
pub(super) enum Do {
    Edit(usize),
    /// Ask message `.0` again, and take back what its answer changed.
    Again(usize),
    Back(usize),
    Copy(String),
    Fold(String),
    Large(PathBuf),
    Keep(String),
    Undo(String),
    Yours(String),
    Review(u64),
}

/// How many characters show after `dt` seconds more, of `all`.
fn shows(now: f32, all: f32, dt: f32) -> f32 {
    let left = (all - now).max(0.0);
    (now + (left * SPEED.1).max(SPEED.0) * dt).min(all)
}

/// What a part's height hangs on.
fn look(entries: &[Entry], part: &Part, width: f32, open: &HashSet<String>, going: bool) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (width.to_bits(), going, part.first(), part.last(), matches!(part, Part::Steps(_))).hash(&mut h);
    for e in &entries[part.first()..=part.last()] {
        std::mem::discriminant(e).hash(&mut h);
        match e {
            Entry::You { message, .. } => (message.text.len(), message.pictures.len(), message.files.len()).hash(&mut h),
            Entry::Said { text, .. } => text.len().hash(&mut h),
            Entry::Used { id, went, text, pictures, changed, yours, .. } => {
                (*went as u8, text.len(), pictures.len()).hash(&mut h);
                [id.clone(), card(id), rows(id), asked(id), steps::fold(id)].map(|key| open.contains(&key)).hash(&mut h);
                changed.as_ref().map(|c| (c.rows.len(), c.kept, c.undone, c.review, c.comparison.is_some(), c.refused.is_some())).hash(&mut h);
                yours.as_ref().map(|y| y.done).hash(&mut h);
            }
            Entry::Note { text, .. } => text.len().hash(&mut h),
        }
    }
    h.finish()
}

/// What [`Assistant::open`] calls a change's card, all of its rows and the
/// request of a step that is the owner's. The steps that begin with
/// `id` are `steps::fold`.
fn card(id: &str) -> String {
    format!("{id}/card")
}

fn rows(id: &str) -> String {
    format!("{id}/rows")
}

fn asked(id: &str) -> String {
    format!("{id}/asked")
}

/// What a part is called for as long as the conversation is shown.
fn name(entries: &[Entry], part: &Part) -> String {
    let n = part.first();
    match (&entries[n], part) {
        (Entry::Used { id, .. }, Part::Steps(_)) => steps::fold(id),
        (Entry::Used { id, .. } | Entry::Said { id, .. }, _) => id.clone(),
        (Entry::You { message, .. }, _) => format!("you-{n}-{}", message.text.len()),
        (Entry::Note { .. }, _) => format!("note-{n}"),
    }
}

/// How many of the messages have an answer that is there, or coming.
fn answers(entries: &[Entry]) -> usize {
    entries
        .split(|e| matches!(e, Entry::You { .. }))
        .skip(1)
        .filter(|turn| turn.iter().any(|e| matches!(e, Entry::Said { .. })))
        .count()
}

/// The button that goes to the end, with what came since it was in view.
fn newest(came: usize) -> String {
    match came {
        0 => "Newest".to_owned(),
        1 => "1 new answer".to_owned(),
        n => format!("{n} new answers"),
    }
}

/// Where a conversation `content` tall stands in a pane `height` tall while its
/// end is followed: at the top until it is taller, and then by its foot.
fn follows(content: f32, height: f32) -> f32 {
    (content - height).max(0.0)
}

/// What the line says while nothing is known to go on: its program starts, it
/// has said nothing of this message yet, or it thinks between two things.
fn waits_for(entries: &[Entry], who: &str, starting: bool, stopping: bool) -> String {
    if stopping {
        "Stopping".to_owned()
    } else if starting {
        format!("Starting {who}")
    } else if matches!(entries.iter().rfind(|e| !matches!(e, Entry::Note { .. })), Some(Entry::You { .. })) {
        format!("Waiting for {who}")
    } else {
        "Thinking".to_owned()
    }
}

/// The step that goes on now, if one does, and the last ones before it.
fn live(each: &[steps::Step], over: bool) -> (Option<&steps::Step>, &[steps::Step]) {
    let (now, before) = match each.split_last() {
        Some((last, before)) if !over => (Some(last), before),
        _ => (None, each),
    };
    (now, &before[before.len().saturating_sub(LIVE)..])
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

/// "1 step", "4 steps".
fn count(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

/// Whether nothing is known to go on at the end of `entries`: the answer is
/// being thought of. `lingers` says that a text there has stood still.
fn thinks(entries: &[Entry], parts: &[Part], lingers: bool) -> bool {
    match (parts.last(), entries.last()) {
        (Some(Part::Steps(_)), _) => false,
        (_, Some(Entry::Said { .. })) => lingers,
        _ => true,
    }
}

impl Said {
    /// To the end, where it stays as more comes.
    pub(super) fn to_end(&mut self) {
        (self.follow, self.hold) = (true, 0);
    }

    /// Begins with conversation `c`, all of whose words show at once and none
    /// of which arrives. False when it is the one already here.
    fn begin(&mut self, c: &Conversation, going: bool) -> bool {
        if self.of == c.id {
            return false;
        }
        *self = Self { of: c.id.clone(), follow: true, ..Self::default() };
        self.coming = last_said(c).map(|(id, text)| (id.to_owned(), text.chars().count() as f32 + markdown::TAIL, 0.0));
        for part in steps::parts(&c.entries, going) {
            self.moves.ways.here(&name(&c.entries, &part));
        }
        for e in &c.entries {
            if let Entry::Used { id, changed: Some(changed), .. } = e {
                self.moves.wipes.insert(id.clone(), Wipe::default());
                if changed.kept {
                    self.moves.ways.here(&kept(id));
                }
            }
        }
        true
    }

    /// Lets more of the text that is coming show, and says how much of it.
    fn come(&mut self, ui: &Ui, c: &Conversation) -> Option<(String, f32)> {
        let (id, text) = last_said(c)?;
        let all = text.chars().count() as f32 + markdown::TAIL;
        let (now, stood) = match &self.coming {
            Some((of, now, stood)) if of == id => (*now, *stood),
            _ => (0.0, 0.0),
        };
        let dt = ui.io().delta_time().min(0.1);
        let now = if crate::theme::motion::reduced() { all } else { shows(now, all, dt) };
        let stood = if now < all { 0.0 } else { stood + dt };
        if now < all {
            crate::perf::keep_drawing("assistant");
        }
        self.coming = Some((id.to_owned(), now, stood));
        Some((id.to_owned(), now))
    }

    fn lingers(&self) -> bool {
        self.coming.as_ref().is_none_or(|(_, _, stood)| *stood >= ANSWER_LINGERS)
    }
}

/// What says that the card of `id` was seen to be kept.
fn kept(id: &str) -> String {
    format!("{id}/kept")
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
    moves: &'a mut Moves,
    todo: Vec<Do>,
}

impl Assistant {
    /// Conversation `id` in `room`, with what it asks at its end.
    pub(super) fn conversation(&mut self, cx: &mut Cx<'_, '_>, id: &str, room: Area) {
        let ui = cx.ui;
        let reads_up = cx.app.assistant.reads_up.take();
        let Some(c) = cx.app.assistant.get(id) else { return };
        let asked = self.asks.any(cx.app, id);
        // While something waits for the owner nothing goes on.
        let going = cx.app.assistant.working(id) && !asked;
        if self.said.begin(c, going) {
            self.pictures.clear(cx.studio, cx.gpu);
        }
        if c.entries.is_empty() && !asked {
            return self.nothing_yet(cx, Some(id), room);
        }
        if let Some(seen) = reads_up {
            // Until it is known how tall all of it is, its top is its end too.
            (self.said.follow, self.said.seen, self.said.hold) = (false, seen, 4);
        }
        let shows = self.said.come(ui, c);
        let there = answers(&c.entries);
        let following = self.said.follow;
        let [across, height] = room.size();
        let mut todo = Vec::new();
        let mut asks = Ok(());
        room.scroll(ui, "##assistant-said", |column| {
            let at = ui.scroll_y();
            let end = at >= ui.scroll_max_y() - 1.0;
            self.said.hold = self.said.hold.saturating_sub(1);
            if at < self.said.was - 1.0 && !end {
                self.said.follow = false;
            } else if end && self.said.hold == 0 {
                self.said.follow = true;
            }
            self.said.was = at;
            // As wide with a scrollbar as without: it stands in the room at
            // the right. Were the parts narrower beside it, a picture would be
            // less tall too, all of it could fit again, the bar would go, and
            // the panel would change between the two at every frame.
            column.put(|_| {
                ui.group(|| {
                    layout::column_wide(ui, across, |transcript| {
                        transcript.inset(ROUND, |body| {
                            todo = self.entries(cx, id, going, shows.as_ref(), body);
                            if asked {
                                body.space(OVER);
                                asks = body.put(|width| self.asks.draw(cx, id, width));
                            }
                        });
                    });
                });
            });
            self.said.content = ui.item_rect_size()[1];
            if self.said.follow {
                ui.set_scroll_y(follows(self.said.content, height));
            }
        });
        if self.said.follow {
            self.said.seen = there;
        } else {
            let words = newest(there.saturating_sub(self.said.seen));
            let size = states::newest_size(ui, &words);
            let mut to_end = false;
            room.inset(Stick::Bottom, size, Pad { bottom: NEWEST_UNDER, ..Pad::default() })
                .overlay_controls(ui, "##assistant-to-end", |_| to_end = states::newest(ui, "assistant-newest", &words));
            if to_end {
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

    fn entries(&mut self, cx: &mut Cx<'_, '_>, id: &str, going: bool, shows: Option<&(String, f32)>, body: &mut Column<'_>) -> Vec<Do> {
        let ui = cx.ui;
        let lingers = self.said.lingers();
        let Said { tall, moves, hold, .. } = &mut self.said;
        let mut page = Page { ui, app: &*cx.app, studio: &mut *cx.studio, gpu: &mut *cx.gpu,
            pictures: &mut self.pictures, open: &self.open, moves, todo: Vec::new() };
        let entries = cx.app.assistant.get(id).map(|c| c.entries.as_slice()).unwrap_or_default();
        let who = cx.app.assistant.get(id).map_or("", |c| c.choice.label());
        let talk_is = cx.app.assistant.talk(id);
        let (stopping, starting) = talk_is.map_or((false, false), |t| (t.stopping, t.starting));
        let secs = talk_is.and_then(|t| t.since).map(|since| steps::span(since.elapsed().as_millis() as u64)).unwrap_or_default();
        // It is over only once nothing holds it up.
        let working = cx.app.assistant.working(id);
        let ended = !working && !self.asks.any(cx.app, id);
        let stopped = !working && cx.app.assistant.get(id).is_some_and(Conversation::stopped);
        let parts = steps::parts(entries, going);
        tall.resize(parts.len(), (0, 0.0));
        let asked_last = parts.iter().rposition(|p| matches!(entries[p.first()], Entry::You { .. })).unwrap_or(0);
        for (n, part) in parts.iter().enumerate() {
            let last = part.last();
            let at_end = n + 1 == parts.len();
            // The card under it says that it was stopped, and what stands.
            if at_end && stopped {
                break;
            }
            // It has the way back too: what stands is not said twice.
            if stopped && n > asked_last && matches!(&entries[part.first()], Entry::Used { changed: Some(c), .. } if !c.kept && !c.undone && c.reason().is_none()) {
                continue;
            }
            let turn_ends = matches!(entries.get(last + 1), Some(Entry::You { .. })) || (at_end && !going);
            let done = matches!(entries.get(last + 1), Some(Entry::You { .. })) || (at_end && ended);
            let name = name(entries, part);
            // The first step goes on in the line that was thinking.
            if matches!(part, Part::Steps(_)) && at_end && page.moves.thinks && !page.moves.ways.knows(&name) {
                page.moves.ways.here(&name);
            }
            page.moves.under_way = false;
            let takes = match &entries[part.first()] {
                Entry::You { .. } => MESSAGE_RISES,
                Entry::Used { changed: Some(_), .. } => CARD_RISES,
                // The words of an answer come by themselves.
                Entry::Said { .. } => 0.0,
                _ => motion::RISE,
            };
            let at = page.moves.arrive(ui, &name, takes);
            if n > 0 {
                body.space(OVER * motion::ease(at));
            }
            let come = match (shows, &entries[part.first()]) {
                (Some((of, come)), Entry::Said { id, .. }) if of == id => *come,
                _ => f32::INFINITY,
            };
            body.put(|width| {
                let look = look(entries, part, width, page.open, going && at_end);
                let (was, tall_was) = tall[n];
                let cached = Area::here(ui, [width, tall_was]);
                let (min, max) = cached.corners();
                if was == look && at >= 1.0 && !ui.is_rect_visible_min_max(min, max) {
                    cached.draw(ui, |_| {});
                    return;
                }
                let known = page.moves.ways.tall(&name);
                let whole = motion::rise(ui, at, known, width, t::PANE, || match part {
                    Part::One(n) => page.entry(*n, &entries[*n], come, width),
                    Part::Steps(of) => page.steps(entries, of.clone(), (going && at_end).then_some(secs.as_str()), stopping, width),
                });
                page.moves.ways.keep_tall(&name, whole);
                let mut max = max;
                max[1] = Area::here(ui, [width, 0.0]).corners().0[1];
                // One that is on its way is measured again wherever it is.
                tall[n] = if page.moves.under_way { (0, max[1] - min[1]) } else { (look, max[1] - min[1]) };
                if page.moves.under_way {
                    *hold = (*hold).max(2);
                }
                if turn_ends && matches!(entries[last], Entry::Said { .. }) && matches!(part, Part::One(_)) {
                    page.copy(last, entries, Rect { min, max });
                }
            });
            if done && let Some(asked) = entries[..=last].iter().rposition(|e| matches!(e, Entry::You { .. }))
                && entries[asked..=last].iter().any(|e| matches!(e, Entry::Said { .. }))
            {
                body.space(OVER_ACTS);
                body.put(|width| page.acts(id, asked, last, entries, working, width));
            }
        }
        page.moves.thinks = going && thinks(entries, &parts, lingers);
        if page.moves.thinks {
            let asked = entries.iter().filter(|e| matches!(e, Entry::You { .. })).count();
            let at = page.moves.arrive(ui, &format!("thinks-{asked}"), motion::RISE);
            body.space(OVER * motion::ease(at));
            body.put(|width| {
                let words = waits_for(entries, who, starting, stopping);
                let work = Work { id: "assistant-thinks", words: &words, note: &secs };
                motion::rise(ui, at, talk::WORK, width, t::PANE, || _ = work.show(ui, &mut page.moves.line, width));
            });
        } else if !going {
            page.moves.line.clear();
        }
        page.todo
    }

    fn act(&mut self, cx: &mut Cx<'_, '_>, id: &str, what: Do) {
        let went = match what {
            Do::Edit(at) => cx.app.assistant_edit(id, at).map(|()| self.say.take()),
            Do::Again(at) => {
                self.said.to_end();
                cx.app.assistant_ask_again(id, at)
            }
            Do::Back(at) => cx.app.assistant_take_back(id, at),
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
    /// Entry `n`, of which `come` characters show, at the cursor. The cursor
    /// is left under it.
    fn entry(&mut self, n: usize, e: &Entry, come: f32, width: f32) {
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
                    let on = entry.put(|width| talk::yours(ui, &key, if said.is_empty() { "A picture" } else { &said }, width));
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
                let [size, line] = ANSWER;
                let look = markdown::Look { size: Some(size), line, come };
                if let Some(code) = markdown::show_as(ui, look, &format!("assistant-said-{n}"), &read(text), width) {
                    self.todo.push(Do::Copy(code));
                }
            }
            Entry::Used { id, tool, with, went, text, pictures, changed, yours, .. } => {
                layout::column_wide(ui, width, |entry| {
                    if let Some(changed) = changed {
                        entry.put(|width| self.changed(id, changed, tool, with, *went, text, width));
                    } else if !yours.as_ref().is_some_and(Yours::needs_make) {
                        entry.put(|width| self.alone(id, tool, with, *went, text, width));
                    }
                    if !pictures.is_empty() {
                        entry.put(|width| self.pictures(id, pictures, width));
                    }
                    if let Some(yours) = yours {
                        entry.space(space::WORD);
                        entry.put(|width| self.yours(id, yours, width));
                    }
                });
            }
            Entry::Note { text, bad } => {
                feedback::explain(ui, if *bad { Level::Error } else { Level::Info }, text, width);
            }
        }
    }

    /// What can be done with the answer to message `asked`, which ends at
    /// entry `last`.
    fn acts(&mut self, id: &str, asked: usize, last: usize, entries: &[Entry], working: bool, width: f32) {
        const TALL: f32 = 22.0;
        let ui = self.ui;
        let (min, max) = Area::here(ui, [width, TALL]).corners();
        if !ui.is_rect_visible_min_max(min, max) {
            Area::here(ui, [width, TALL]).draw(ui, |_| {});
            return;
        }
        let keys = ["copies", "asks-again", "takes-back"].map(|k| format!("assistant-{k}-{asked}"));
        let keeps = self.app.assistant_keeps(id, asked);
        let busy = working.then_some("It is still working: stop it first");
        let all = [
            Act { id: &keys[0], icon: Icon::Copy, words: "Copy", does: "Puts the answer on the clipboard", off: None },
            Act { id: &keys[1], icon: Icon::Refresh, words: "Ask again", does: "Sends the same message once more, at the end. This answer stays", off: busy },
            Act { id: &keys[2], icon: Icon::Undo, words: "Take back", does: "Puts back all that this answer changed", off: keeps.or(busy) },
        ];
        match states::acts(ui, &all, width) {
            Some(0) => self.todo.push(Do::Copy(answer(entries, last))),
            Some(1) => self.todo.push(Do::Again(asked)),
            Some(_) => self.todo.push(Do::Back(asked)),
            None => {}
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

    /// What was done between two answers. While it goes on, which `secs` says
    /// for how long: what it does now, and under it the last steps before
    /// that. After that one line, and folded open, each step.
    fn steps(&mut self, entries: &[Entry], of: Range<usize>, secs: Option<&str>, stopping: bool, width: f32) {
        let ui = self.ui;
        let going = secs.is_some();
        let Entry::Used { id, .. } = &entries[of.start] else { return };
        let key = steps::fold(id);
        let open = self.open.contains(&key);
        let each = steps::steps(entries, of.clone());
        let fold = format!("{id}/live");
        let row = self.moves.turn(ui, &fold, going && !open);
        let line = format!("assistant-steps-{id}");
        let hit = if going || row > 0.0 && !open {
            // Once a step is over for a while it is not what goes on.
            let over = each.last().is_some_and(|s| s.went != Went::Working && ended(&entries[s.at]).is_none_or(|at| dates::now_ms().saturating_sub(at) > STEP_LINGERS));
            let (now, before) = live(&each, over && going);
            let words = match now {
                _ if stopping => "Stopping",
                Some(step) => step.now.as_str(),
                None => "Thinking",
            };
            let hit = Work { id: &line, words, note: secs.unwrap_or_default() }.show(ui, &mut self.moves.line, width);
            let before: Vec<Live<'_>> = before.iter().map(|s| Live { words: &s.done, came: &s.came, bad: s.bad() }).collect();
            if row > 0.0 {
                motion::rise(ui, row, states::live_height(before.len()), width, t::PANE, || states::live(ui, &before, width));
            }
            hit
        } else {
            let time = steps::lasted(entries, of.clone()).map(steps::span).unwrap_or_default();
            Gist { id: &line, mark: Icon::Tick, of: None, words: &steps::sentence(entries, of.clone()), note: &time, open, does: "Shows each step" }
                .show(ui, width)
        };
        if hit.clicked || hit.key(ui, if open { Key::LeftArrow } else { Key::RightArrow }) {
            self.todo.push(Do::Fold(key.clone()));
        }
        self.unfold(&key, open, width, t::PANE, |page| page.each(entries, of, &each, width));
    }

    /// What is under a line that folds open, on its way in or out, on `ground`.
    fn unfold(&mut self, key: &str, open: bool, width: f32, ground: [f32; 4], body: impl FnOnce(&mut Self)) {
        let ui = self.ui;
        let name = format!("{key}/fold");
        let at = self.moves.turn(ui, &name, open);
        if at <= 0.0 {
            return;
        }
        let known = self.moves.ways.tall(&name);
        let tall = motion::rise(ui, at, known, width, ground, || body(self));
        self.moves.ways.keep_tall(&name, tall);
    }

    /// Each step of a group, with what it said in passing.
    fn each(&mut self, entries: &[Entry], of: Range<usize>, each: &[steps::Step], width: f32) {
        let ui = self.ui;
        talk::steps(ui, || layout::column_wide(ui, width, |column| {
            for at in of {
                match &entries[at] {
                    Entry::Said { text, .. } => column.inset(Pad { left: talk::AFTER_MARK, top: 2.0, right: 0.0, bottom: 6.0 }, |body| {
                        body.put(|width| talk::says(ui, text.trim(), t::DIM, width));
                    }),
                    Entry::Used { id, tool, with, text, pictures, .. } => {
                        let Some(step) = each.iter().find(|s| s.at == at) else { continue };
                        let key = format!("assistant-used-{id}");
                        let hit = column.put(|width| talk::step(ui, &key, &step.done, &step.came, step.bad(), width));
                        let open = self.open.contains(id);
                        if hit.clicked || hit.key(ui, if open { Key::LeftArrow } else { Key::RightArrow }) {
                            self.todo.push(Do::Fold(id.clone()));
                        }
                        column.put(|width| self.unfold(id, open, width, t::PANE, |page| {
                            page.details(&key, tool, with, if step.whole { "" } else { text }, talk::AFTER_MARK, width);
                            if !pictures.is_empty() {
                                layout::column_wide(page.ui, width, |under| under.inset(Pad { left: talk::AFTER_MARK, top: 0.0, right: 0.0, bottom: 6.0 }, |body| {
                                    body.put(|width| page.pictures(id, pictures, width));
                                }));
                            }
                        }));
                    }
                    _ => {}
                }
            }
        }));
    }

    /// One use of a tool that stands by itself: a question that is over, or
    /// a file that was changed.
    fn alone(&mut self, id: &str, tool: &str, with: &Value, went: Went, text: &str, width: f32) {
        let ui = self.ui;
        let told = says::told(tool, with);
        let (came, whole) = says::came(went, text);
        let key = format!("assistant-used-{id}");
        let open = self.open.contains(id);
        let (mark, words) = match went {
            Went::Working => (Icon::Clock, &told.now),
            Went::Well => (Icon::Tick, &told.done),
            Went::Badly => (Icon::Warning, &told.done),
            Went::Refused => (Icon::Lock, &told.done),
        };
        let hit = Gist { id: &key, mark, of: None, words, note: &came, open, does: "Shows what was asked, and what came back" }.show(ui, width);
        if hit.clicked || hit.key(ui, if open { Key::LeftArrow } else { Key::RightArrow }) {
            self.todo.push(Do::Fold(id.to_owned()));
        }
        self.unfold(id, open, width, t::PANE, |page| page.details(&key, tool, with, if whole { "" } else { text }, talk::AFTER_MARK, width));
    }

    /// The request as it was sent and the answer as it came, to be copied,
    /// `left` in from the side.
    fn details(&mut self, key: &str, tool: &str, with: &Value, text: &str, left: f32, width: f32) {
        let ui = self.ui;
        layout::column_wide(ui, width, |column| column.inset(Pad { left, ..Pad::default() }, |details| {
            for (n, (head, said)) in [("The request", says::asked(tool, with)), ("What came back", text.to_owned())].into_iter().enumerate() {
                if said.trim().is_empty() {
                    continue;
                }
                if details.put(|width| talk::raw(ui, &format!("{key}-{n}"), head, &clip(&said, SHOWN), width)) {
                    self.todo.push(Do::Copy(said));
                }
            }
        }));
    }

    /// One edit batch has one verdict. A failed trial must never offer
    /// Keep for the rows that happened to pass it.
    fn changed(&mut self, id: &str, c: &Changed, tool: &str, with: &Value, went: Went, text: &str, width: f32) {
        let ui = self.ui;
        let over = c.kept || c.undone;
        let changes = count(c.rows.len(), "change");
        let label = with["label"].as_str().filter(|l| !l.trim().is_empty());
        let subject = if let Some(level) = c.subject.strip_prefix("map:") {
            self.app.name_of_map(level)
        } else if c.subject.is_empty() {
            label.unwrap_or(if c.review.is_some() { "Waiting for review" } else { "Draft edit" }).to_owned()
        } else {
            c.subject.rsplit([':', '\\', '/']).next().unwrap_or_default().replace('_', " ")
        };
        let note = match label {
            Some(label) if label != subject => label,
            _ if c.rows.is_empty() => "",
            _ => changes.as_str(),
        };
        let key = format!("assistant-used-{id}");
        let details = self.open.contains(id);
        if let Some(reason) = c.reason() {
            let why = if reason.contains(['\\', '{']) || reason.contains("field \"") {
                "A value does not fit the draft. Nothing was changed.".into()
            } else {
                crate::plain::said(reason)
            };
            talk::change_card(ui, width, t::GOLD, || layout::column_wide(ui, width, |card| {
                let hit = card.put(|width| talk::head(ui, &key, Icon::Warning, &format!("{subject} refused"), "", width));
                self.folds(&hit, id, details);
                card.inset(BODY, |body| {
                    body.put(|width| self.unfold(id, details, width, t::TALK_CARD, |page| page.details(&key, tool, with, text, 0.0, width)));
                    body.put(|width| talk::says(ui, &why, t::DIM, width));
                });
            }));
            return;
        }
        // A card that was just kept says so for a while, then it is one line.
        let says_kept = c.kept && self.moves.arrive(ui, &kept(id), KEPT_FOR) < 1.0;
        let whole = !over || says_kept || self.open.contains(&card(id));
        let fold = format!("{id}/line");
        let at = self.moves.turn(ui, &fold, whole);
        let known = self.moves.ways.tall(&fold);
        // On its way it is never less than the line it folds to.
        if at <= 0.0 || at < 1.0 && known > 0.0 && motion::ease(at) * known < talk::FOLDED {
            let (mark, note_after) = match (c.undone, went) {
                (true, Went::Refused) => (Icon::Undo, "Refused"),
                (true, _) => (Icon::Undo, "Taken back"),
                _ => (Icon::Tick, "Kept"),
            };
            let line = Gist { id: &format!("assistant-card-{id}"), mark, of: Some((icon_of(c), &subject)), words: note, note: note_after, open: false, does: "Shows what changed" };
            let hit = line.show(ui, width);
            if hit.clicked || hit.key(ui, Key::RightArrow) {
                self.todo.push(Do::Fold(card(id)));
            }
            return;
        }
        let tall = motion::rise(ui, at, known, width, t::PANE, || {
            let edge = if c.undone { t::LINE } else if c.kept { t::OK } else { t::ACCENT };
            talk::change_card(ui, width, edge, || layout::column_wide(ui, width, |card| {
                let all = self.open.contains(&rows(id));
                // A picture says what was changed. Its name and its request are
                // there with the values.
                if all || !self.pictured(c) {
                    let hit = card.put(|width| talk::head(ui, &key, icon_of(c), &subject, note, width));
                    self.folds(&hit, id, details);
                    card.inset(Pad { bottom: 0.0, ..BODY }, |body| {
                        body.put(|width| self.unfold(id, details, width, t::TALK_CARD, |page| page.details(&key, tool, with, text, 0.0, width)));
                    });
                }
                let pair = card.put(|width| self.pair(id, c, width));
                let limit = if all { usize::MAX } else if pair { 0 } else { ROWS };
                if limit > 0 && !c.rows.is_empty() {
                    card.inset(Pad { bottom: 0.0, ..BODY }, |body| {
                        for row in c.rows.iter().take(limit) {
                            let name = row.path.rsplit(['\\', '/']).next().unwrap_or_default().replace('_', " ");
                            body.put(|width| talk::change(ui, &name, &row.was, &row.now, None, width));
                        }
                    });
                }
                let label = if all { "Show less" } else if pair && !note.is_empty() { note } else { changes.as_str() };
                let values = ((pair || c.rows.len() > ROWS) && !c.rows.is_empty()).then_some(label);
                card.put(|width| talk::foot(ui, width, |foot| self.change_actions(id, c, values, foot)));
            }));
        });
        self.moves.ways.keep_tall(&fold, tall);
    }

    /// The head of a card was pressed: its request folds open or shut.
    fn folds(&mut self, head: &crate::ui::kit::touch::Touch, id: &str, open: bool) {
        if head.clicked || head.key(self.ui, if open { Key::LeftArrow } else { Key::RightArrow }) {
            self.todo.push(Do::Fold(id.to_owned()));
        }
    }

    /// Whether a change has pictures of before and after.
    fn pictured(&self, c: &Changed) -> bool {
        c.comparison.as_ref().is_some_and(|both| !both.paths.iter().any(|path| self.pictures.lost(path)))
    }

    /// The change before and after, where it has pictures of both.
    fn pair(&mut self, id: &str, c: &Changed, width: f32) -> bool {
        let Some(comparison) = c.comparison.as_ref().filter(|_| self.pictured(c)) else { return false };
        let [before, after] = &comparison.paths;
        let read = [before, after].map(|path| self.pictures.on(self.studio, self.gpu, path));
        let [Some(a), Some(b)] = read else {
            // Its room is kept while they are read.
            talk::pair_room(self.ui, width);
            return true;
        };
        let wipe = self.moves.wipes.entry(id.to_owned()).or_insert_with(Wipe::comes);
        if let Some(n) = talk::pair(self.ui, &format!("assistant-pair-{id}"), [a, b], wipe, width) {
            self.todo.push(Do::Large(comparison.paths[n].clone()));
        }
        true
    }

    /// What may still be done with a change, in the foot of its card.
    fn change_actions(&mut self, id: &str, change: &Changed, values: Option<&str>, foot: Area) {
        let ui = self.ui;
        let keys = ["keep", "undo", "rows", "fold", "review"].map(|action| format!("assistant-{action}-{id}"));
        let (mut left, mut right) = (Vec::new(), Vec::new());
        if let Some(words) = values {
            right.push((Button::new(&keys[2], words, "Show or hide the individual values").tone(Tone::Link), Do::Fold(rows(id))));
        }
        const TAKEN: &str = "Undo took it back already. Redo brings it again";
        let over = change.kept || change.undone;
        let taken = change.step.filter(|step| !over && self.app.undo_took(*step)).map(|_| TAKEN);
        let off = match change.step {
            None => Some("Use Undo on the page where the change was made"),
            Some(_) if taken.is_some() => taken,
            Some(step) if !self.app.can_take_back(step) => Some("Undo the newer changes first"),
            Some(_) => None,
        };
        let mut said = None;
        if let Some(item) = change.review {
            left.push((Button::new(&keys[4], "Pick in Review", "Open Review to choose which changes to take").tone(Tone::Primary), Do::Review(item)));
        } else if !over {
            left.push((Button::new(&keys[0], "Keep", "Keep this change in the draft and fold its card").tone(Tone::Primary).off(taken), Do::Keep(id.to_owned())));
            left.push((Button::new(&keys[1], "Take back", "Put every value back as it was").off(off), Do::Undo(id.to_owned())));
        } else {
            said = Some(if change.kept { (Icon::Tick, "Kept in the draft") } else { (Icon::Undo, "Taken back") });
            if self.open.contains(&card(id)) {
                right.push((Button::new(&keys[3], "Fold", "Make the card one line again").tone(Tone::Link), Do::Fold(card(id))));
            }
            if change.kept {
                right.push((Button::new(&keys[1], "Undo", "Put every value back as it was").tone(Tone::Link).off(off), Do::Undo(id.to_owned())));
            }
        }
        let (left, mut what): (Vec<_>, Vec<_>) = left.into_iter().unzip();
        let (right, more): (Vec<_>, Vec<_>) = right.into_iter().unzip();
        what.extend(more);
        if let Some(n) = talk::actions(ui, foot.width(), said, &left, &right) {
            self.todo.push(what.swap_remove(n));
        }
    }

    /// A step only the owner takes, with all that it would be run with
    /// behind a press.
    fn yours(&mut self, id: &str, y: &Yours, width: f32) {
        let ui = self.ui;
        talk::card(ui, width, if y.done { t::OK } else { t::GOLD }, |w| {
            if y.needs_make() && !y.done {
                return talk::says(ui, "Open the picture, pick your references and press Make.", t::TEXT, w);
            }
            talk::asks(ui, &y.why, w);
            let with = says::asked(&y.method, &y.params);
            let shows = asked(id);
            let open = self.open.contains(&shows);
            layout::column_wide(ui, w, |card| {
                card.space(TITLE_UNDER);
                card.put(|width| self.unfold(&shows, open, width, t::TALK_CARD, |page| {
                    if talk::raw(page.ui, &format!("assistant-yours-with-{id}"), "The request", &clip(&with, SHOWN), width) {
                        page.todo.push(Do::Copy(with.clone()));
                    }
                }));
                let off = y.done.then_some("You did this");
                let keys = ["yours", "yours-shows"].map(|k| format!("assistant-{k}-{id}"));
                let does = Button::new(&keys[0], &y.words, "Does it as you").tone(Tone::Primary).off(off);
                let link = Button::new(&keys[1], if open { "Hide the request" } else { "The request" }, "Shows exactly what it would do").tone(Tone::Link);
                match card.put(|width| talk::actions(ui, width, None, &[does], &[link])) {
                    Some(0) => self.todo.push(Do::Yours(id.to_owned())),
                    Some(_) => self.todo.push(Do::Fold(shows.clone())),
                    None => {}
                }
            });
        });
    }
}

/// The room in a change's card below its head.
const BODY: Pad = Pad { left: 10.0, top: 0.0, right: 10.0, bottom: 12.0 };
/// Between the words of a question and its buttons.
pub(super) const TITLE_UNDER: f32 = 8.0;

/// When a step was over, in milliseconds.
fn ended(e: &Entry) -> Option<u64> {
    match e {
        Entry::Used { ended, .. } if *ended > 0 => Some(*ended),
        _ => None,
    }
}

/// The picture beside the name of what was changed.
fn icon_of(c: &Changed) -> Icon {
    if !c.rows.is_empty() && c.rows.iter().all(|r| r.path.to_lowercase().contains("rock")) {
        Icon::Rock
    } else if c.subject.contains('\\') {
        Icon::Label
    } else {
        Icon::Level
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::wire::Message;

    fn said(id: &str, text: &str) -> Entry {
        Entry::Said { id: id.to_owned(), text: text.to_owned() }
    }

    fn you(text: &str) -> Entry {
        Entry::You { message: Message::text(text), turn: None }
    }

    fn used(id: &str, went: Went, text: &str) -> Entry {
        Entry::Used {
            id: id.into(),
            tool: "Read".into(),
            with: Value::Null,
            went,
            text: text.into(),
            pictures: Vec::new(),
            changed: None,
            yours: None,
            began: 0,
            ended: 0,
        }
    }

    #[test]
    fn a_text_in_lumps_comes_evenly_and_never_stands_still() {
        let mut now = 0.0;
        for _ in 0..12 {
            let next = shows(now, 600.0, 1.0 / 60.0);
            assert!(next > now && next - now < 70.0, "{now} to {next}");
            now = next;
        }
        assert_eq!(shows(599.5, 600.0, 1.0 / 60.0), 600.0);
        assert_eq!(shows(600.0, 600.0, 1.0), 600.0);
    }

    /// It is not held back for its looks: two lines are there in half a second.
    #[test]
    fn an_answer_of_two_lines_is_there_in_half_a_second() {
        let all = "Three rocks break up the sightline from the ridge. There\u{2019}s still room for a Warthog between them and the base.".chars().count() as f32 + markdown::TAIL;
        let (mut now, mut frames) = (0.0, 0);
        while now < all {
            now = shows(now, all, 1.0 / 60.0);
            frames += 1;
        }
        let secs = frames as f32 / 60.0;
        assert!((0.2..0.6).contains(&secs), "{secs}");
    }

    #[test]
    fn copy_takes_the_one_answer() {
        let entries = [said("1", "Before."), you("and?"), said("2", "One."), Entry::Note { text: "x".into(), bad: false }, said("3", "Two.\n")];
        assert_eq!(answer(&entries, 4), "One.\n\nTwo.");
        assert_eq!(answer(&entries, 0), "Before.");
    }

    #[test]
    fn it_thinks_where_nothing_else_goes_on() {
        let of = |entries: &[Entry], lingers| thinks(entries, &steps::parts(entries, true), lingers);
        assert!(of(&[you("go")], false));
        assert!(!of(&[you("go"), used("a", Went::Working, "")], true));
        assert!(!of(&[you("go"), said("1", "It is done.")], false), "the answer still comes");
        assert!(of(&[you("go"), said("1", "It is done.")], true));
    }

    #[test]
    fn it_stands_at_the_top_until_it_is_taller_than_the_pane() {
        assert_eq!(follows(120.0, 386.0), 0.0);
        assert_eq!(follows(386.0, 386.0), 0.0);
        assert_eq!(follows(500.0, 386.0), 114.0);
    }

    #[test]
    fn what_came_while_it_was_read_further_up_is_counted() {
        let mut entries = vec![you("a"), said("1", "One."), you("b"), used("s", Went::Well, "")];
        let seen = answers(&entries);
        assert_eq!(seen, 1, "steps are no answer");
        entries.extend([said("2", "Two."), said("3", "And."), you("c"), said("4", "Three.")]);
        assert_eq!(answers(&entries) - seen, 2, "an answer in two texts is one");
        assert_eq!([0, 1, 2].map(newest), ["Newest", "1 new answer", "2 new answers"]);
    }

    #[test]
    fn it_says_what_it_waits_for() {
        let asked = [said("0", "Before."), you("go"), Entry::Note { text: "Claude is busy".into(), bad: false }];
        assert_eq!(waits_for(&asked, "Claude", true, false), "Starting Claude");
        assert_eq!(waits_for(&asked, "Claude", false, false), "Waiting for Claude");
        assert_eq!(waits_for(&[you("go"), said("1", "It is.")], "Claude", false, false), "Thinking");
        assert_eq!(waits_for(&asked, "Claude", true, true), "Stopping");
    }

    #[test]
    fn the_last_three_steps_before_the_present_one_show() {
        let entries: Vec<Entry> = ["a", "b", "c", "d", "e"].map(|id| used(id, Went::Well, "")).into();
        let each = steps::steps(&entries, 0..5);
        let at = |of: &[steps::Step]| of.iter().map(|s| s.at).collect::<Vec<_>>();
        let (now, before) = live(&each, false);
        assert_eq!((now.map(|s| s.at), at(before)), (Some(4), vec![1, 2, 3]));
        let (now, before) = live(&each, true);
        assert_eq!((now.map(|s| s.at), at(before)), (None, vec![2, 3, 4]), "between two steps it thinks");
        let (now, before) = live(&each[..1], false);
        assert!(now.is_some() && before.is_empty());
        assert!(live(&[], false).0.is_none());
    }

    /// A part out of sight keeps its height only while it would be drawn the
    /// same.
    #[test]
    fn what_changes_a_part_measures_it_again() {
        let none = HashSet::new();
        let of = |e: Entry, w: f32, open: &HashSet<String>| look(&[e], &Part::Steps(0..1), w, open, false);
        let base = of(used("u", Went::Working, ""), 300.0, &none);
        assert_eq!(base, of(used("u", Went::Working, ""), 300.0, &none));
        assert_ne!(base, of(used("u", Went::Well, ""), 300.0, &none));
        assert_ne!(base, of(used("u", Went::Working, "a"), 300.0, &none));
        assert_ne!(base, of(used("u", Went::Working, ""), 310.0, &none));
        for key in ["u".to_owned(), rows("u"), steps::fold("u")] {
            assert_ne!(base, of(used("u", Went::Working, ""), 300.0, &HashSet::from([key])));
        }
        // One step more in the group is another look.
        let two = [used("u", Went::Working, ""), used("v", Went::Working, "")];
        assert_ne!(base, look(&two, &Part::Steps(0..2), 300.0, &none, false));
    }
}
