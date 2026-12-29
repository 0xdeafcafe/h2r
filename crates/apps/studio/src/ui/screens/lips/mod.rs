//! A line and the mouth that says it (docs/apps/studio/lips.md): the face of
//! who says it ([`picture`], [`portrait`]) over the words, the shapes and the
//! curve ([`tracks`]), the level's lines at the left ([`lines`]), and what is
//! at the playhead and the whole line at the right ([`side`]).
//!
//! What it shows and does is the app's (`app::lips`), which `lips.view` and
//! `lips.do` work on too.

pub(in crate::ui::screens) mod lines;
pub(in crate::ui::screens) mod picture;
mod portrait;
mod side;
mod tracks;

use std::rc::Rc;
use std::sync::Arc;

use dear_imgui_rs::{Key, MouseButton, StyleVar, Ui};
use sound_edit::words;

use super::model::free;
use super::model::parts::short;
use super::tag;
use crate::app::audition::SoundRead;
use crate::app::lips::{self, Act, Front as Line, HZ, Showing};
use crate::app::lipsync_face::{Actor, ActorSource};
use crate::app::shell::Page;
use crate::app::shortcuts::Command;
use crate::app::tag_doc::TagEntry;
use crate::app::{Action, App, Doc, frame};
use crate::ui::interact;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::{bar, feedback, tabs};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

pub(in crate::ui) use portrait::Portrait;

const LINES: &str = "lines";
const TIMELINE: &str = "timeline";
const PROPERTIES: &str = "properties";

const SPEAKER_W: f32 = 112.0;
const SEEN_W: f32 = 68.0;
const SHOW_W: f32 = 68.0;

/// The sides of a line's sound: what they are called, and the lens of each.
pub(in crate::ui) const SIDES: [(&str, &str); 3] = [
    ("Wave", "The sound itself: its takes, how loud they are, and new lines. 1"),
    ("Lips", "The words and the mouth that says them. 2"),
    ("My face", "Your own lips on the line, from a camera or a video. 3"),
];
pub(in crate::ui) const LENSES: [&str; 3] = ["primary", "mouth", "face"];
/// How many of them are here: the browser reads no camera.
const HERE: usize = if cfg!(feature = "native") { 3 } else { 2 };

/// Do `act` to the line. What came of it is in the status bar.
fn act(app: &mut App, act: &Act) {
    let _said = app.lips_act(act);
}

/// Draw the mouth of sound `id`'s line from a file that is asked for.
#[cfg(feature = "native")]
fn from_file(app: &mut App, _: map::TagId) {
    let dialog = crate::ui::file_dialog::FileDialog::new().set_title("Draw the mouth from a sound").add_filter("Sound", &["wav", "flac"]);
    if let Some(file) = dialog.pick_file() {
        act(app, &Act::FromSound { file: Some(file), line: None });
    }
}

/// The page's picker hands it over later.
#[cfg(not(feature = "native"))]
fn from_file(app: &mut App, id: map::TagId) {
    app.pick_level_sound(id, crate::app::level_sound::SoundFor::Mouth);
}

/// Why something did nothing, until another does something.
fn tell(app: &mut App, done: Result<(), String>) {
    if let Err(why) = done {
        app.lips.said = Some(Err(why));
    }
}

fn toggle(app: &mut App) {
    if app.lips_playing() {
        app.lips_stop(true);
    } else {
        let played = app.lips_play();
        tell(app, played);
    }
}

/// Put the playhead at `at` seconds.
fn go(app: &mut App, s: &Showing, at: f32) {
    app.lips_head(at, s.length);
}

/// Start or end the part that repeats at the playhead.
fn repeat(app: &mut App, s: &Showing, end: usize) {
    let bench = &mut app.lips;
    let mut range = bench.range.unwrap_or([0.0, s.length]);
    range[end] = bench.head.clamp(0.0, s.length);
    bench.range = part(range, s.length);
}

/// `range` as the part that repeats, unless it is nothing or all of it.
fn part([from, to]: [f32; 2], length: f32) -> Option<[f32; 2]> {
    let all = from <= 0.0 && to >= length;
    (to - from >= 1.0 / HZ && !all).then_some([from, to])
}

/// The key before the playhead, or the one after.
fn beside(s: &Showing, at: f32, after: bool) -> Option<usize> {
    let now = lips::tick_at(at);
    let mut ticks = s.keys.iter().map(|k| k.tick);
    if after { ticks.find(|t| *t > now) } else { ticks.rev().find(|t| *t < now) }
}

/// The word and the piece of it that are said at the playhead, or that are
/// picked.
fn said_here(app: &App, s: &Showing) -> Option<(usize, usize)> {
    if let (Some(word), Some(piece)) = (app.lips.word, app.lips.piece) {
        return s.sheet.words.get(word)?.pieces.get(piece).map(|_| (word, piece));
    }
    let tick = f64::from(app.lips.head * HZ);
    let word = app.lips.word.or_else(|| words::at(&s.sheet.words, tick))?;
    let piece = s.sheet.words.get(word)?.pieces.iter().position(|p| p.from <= tick && tick < p.to)?;
    Some((word, piece))
}

fn undo(app: &mut App, s: &Showing) {
    app.dispatch(Action::UndoDoc(Doc::Tag(s.id)));
}

/// Whether the keyboard is the Lips screen's: it is in front, and none of
/// the panes beside it with keys of their own has the focus.
pub(in crate::ui) fn has_keys(app: &App) -> bool {
    use interact::Panel;
    app.lips_in_front() && !matches!(interact::focused(), Some(Panel::Outliner | Panel::TagData | Panel::Library))
}

/// Whether 2 goes to the Lips from the wave of the sound in front: that tab
/// is shown, and none of the panes beside it has the focus.
pub(in crate::ui) fn wave_has_keys(app: &App) -> bool {
    use interact::Panel;
    !matches!(app.front_page(), Page::Link(_) | Page::Scripts | Page::Cinematics | Page::Sky)
        && !matches!(interact::focused(), Some(Panel::Outliner | Panel::TagData | Panel::Library))
}

/// Pick whose face says the line on the portrait toolbar.
pub(in crate::ui::screens) fn speaker(cx: &mut Cx<'_, '_>) {
    let app = &mut *cx.app;
    let actors = app.lips_actors();
    // A character is a body with orders: the body has the face.
    let bodies: Vec<&Actor> = actors.iter().filter(|a| a.character.is_none()).collect();
    let now = app.lips_speaker();
    let own = matches!(now, Some((_, ActorSource::Chosen)));
    let mut names = vec!["The one the sound names".to_owned()];
    names.extend(bodies.iter().map(|a| {
        let twice = bodies.iter().filter(|b| short(&b.name) == short(&a.name)).count() > 1;
        if twice { a.name.clone() } else { short(&a.name).to_owned() }
    }));
    let at = now.and_then(|(tag, _)| bodies.iter().position(|a| a.tag == tag));
    let shown = at.map_or("Nobody known", |n| &names[n + 1]);
    let does = match now {
        None => "Whose face says the line. The sound does not name one",
        Some((_, ActorSource::Chosen)) => "The speaker chosen for this preview",
        Some(_) => "Whose face says the line, as the sound names it",
    };
    let none = bodies.is_empty().then_some("Nobody in this level has a face");
    let words: Vec<&str> = names.iter().map(String::as_str).collect();
    let on = at.filter(|_| own).map_or(0, |n| n + 1);
    bar::word(cx.ui, "Speaker");
    let field = Combo::new("lips-speaker", Tip::new("Speaker", does), shown, SPEAKER_W).bar().icon(Icon::Players);
    let Some(n) = field.off(none).choose(cx.ui, &words, on) else { return };
    let who = n.checked_sub(1).and_then(|n| bodies.get(n)).map(|a| a.name.clone());
    act(app, &Act::Speaker { who });
}

/// What there is to show of the sound in front.
enum Front {
    /// The map shown has no such sound.
    Missing,
    Reading { map: String },
    Unread(String),
    /// The game moves no mouth to it, and why.
    Silent(String),
    Here(Arc<Showing>),
}

/// The part of the screen that has the keyboard.
#[derive(Clone, Copy, PartialEq, Eq)]
enum At {
    Picture,
    /// The kit's timeline answers its own.
    Tracks,
    /// The inspector's sliders own Home and End while focused.
    Properties,
    Beside,
}

#[derive(Default)]
pub(in crate::ui) struct Lips {
    front: Option<(usize, Rc<Front>)>,
    tag: Option<TagEntry>,
    beside: tag::side::Panes,
    lines: lines::Lines,
    tracks: tracks::Tracks,
    side: side::Side,
}

fn pressed(ui: &Ui, key: Key) -> bool {
    ui.is_key_pressed_with_repeat(key, false)
}

impl Lips {
    /// What is in front, asked once a frame before any part draws.
    fn ready(&mut self, cx: &mut Cx<'_, '_>) -> Rc<Front> {
        let at = cx.ui.frame_count();
        if let Some((frame, front)) = &self.front
            && *frame == at
        {
            return front.clone();
        }
        let front = Rc::new(self.look(cx));
        self.front = Some((at, front.clone()));
        front
    }

    fn look(&mut self, cx: &mut Cx<'_, '_>) -> Front {
        self.tag = tag::entry(cx.app).cloned();
        let Some(entry) = self.tag.clone() else { return Front::Missing };
        self.beside.sync(cx, &entry);
        let app = &mut *cx.app;
        // The picked lines go to their sounds one a frame.
        if app.lips_match_step() {
            crate::perf::keep_drawing("mouths matched");
        }
        // A worker reads it: nothing here waits for a map.
        match app.lips_read(entry.id) {
            SoundRead::Reading { map, .. } => return Front::Reading { map },
            SoundRead::Failed(e) => return Front::Unread(crate::plain::shown(&e.to_string()).into_owned()),
            SoundRead::Ready { .. } => {}
        }
        app.lips_follow(entry.id);
        app.lips_tick();
        if !cx.ui.is_mouse_down(MouseButton::Left) && !cx.ui.is_any_item_active() {
            app.lips.let_go();
        }
        match app.lips_front() {
            Line::Here(s) => Front::Here(s),
            Line::Silent(why) => Front::Silent(crate::plain::shown(&why).into_owned()),
            Line::Unread(why) => Front::Unread(crate::plain::shown(&why).into_owned()),
        }
    }

    /// The page's keys (`app::shortcuts`, "Lips"), in the part that has the
    /// keyboard.
    fn keys(&mut self, cx: &mut Cx<'_, '_>, s: Option<&Showing>, at: At) {
        let ui = cx.ui;
        let io = ui.io();
        if !cx.focused || !free(ui) || ui.is_any_item_active() || io.key_alt() || io.key_super() || io.key_ctrl() || io.key_shift() {
            return;
        }
        let app = &mut *cx.app;
        if pressed(ui, Key::Key1) {
            tag::show(app, "primary");
            return;
        }
        if HERE > 2 && pressed(ui, Key::Key3) {
            tag::show(app, LENSES[2]);
            return;
        }
        let Some(s) = s else { return };
        for (key, after) in [(Key::J, false), (Key::L, true)] {
            if ui.is_key_pressed(key)
                && let Some(tick) = beside(s, app.lips.head, after)
            {
                go(app, s, lips::secs(tick as f64));
            }
        }
        // With a track picked the timeline answers K itself.
        if pressed(ui, Key::K) && (at != At::Tracks || !self.tracks.answers_k()) {
            if at == At::Tracks {
                self.tracks.key_at_head(app, s);
            } else {
                act(app, &Act::Open { at: None, open: s.open(app.lips.head) });
            }
        }
        if at == At::Tracks {
            return;
        }
        if pressed(ui, Key::Space) {
            toggle(app);
        }
        if at != At::Properties || !ui.is_any_item_focused() {
            if pressed(ui, Key::Home) {
                go(app, s, 0.0);
            }
            if pressed(ui, Key::End) {
                go(app, s, s.length);
            }
        }
        for (key, by) in [(Key::Comma, -1.0), (Key::Period, 1.0)] {
            if ui.is_key_pressed(key) {
                go(app, s, ((app.lips.head * HZ).round() + by).max(0.0) / HZ);
            }
        }
        for (key, end) in [(Key::I, 0), (Key::O, 1)] {
            if pressed(ui, key) {
                repeat(app, s, end);
            }
        }
        if pressed(ui, Key::F) {
            app.lips.view = Default::default();
        }
        if pressed(ui, Key::Delete) || pressed(ui, Key::Backspace) {
            tracks::delete(app);
        }
        if pressed(ui, Key::Escape) {
            let_go(app);
        }
    }

    fn line_tools(&mut self, cx: &mut Cx<'_, '_>, s: &Showing) {
        let ui = cx.ui;
        let off = s.why.as_deref();
        let app = &mut *cx.app;
        let unheard = off.or(s.wave.as_ref().err().map(String::as_str));
        if Button::new("lips-from-sound", "From the sound", "Opens the mouth as far as the line is loud")
            .item_label("##lips-from-sound").icon(Icon::Wave).beside_field().off(unheard).show(ui)
        {
            act(app, &Act::FromSound { file: None, line: None });
        }
        bar::next(ui);
        let tip = Tip::new("Or from", "Draws the mouth from another sound: one that will take the line's place");
        Combo::from_label("##lips-or-from", tip, "", size::TOOL).bar().off(off).list(ui, || {
            let said = lines::said(app, &s.path);
            let none = said.err();
            if MenuRow::new("lips-from-line", "The new line").does("The newest take a voice said for this sound").icon(Icon::Mic).off(none).show(ui) {
                act(app, &Act::FromSound { file: None, line: said.ok() });
            }
            let none = (!cx.studio.dialogs).then_some("There is no file dialog here: lips.do's from_sound takes a file");
            if MenuRow::new("lips-from-file", "A file\u{2026}").does("A WAV or a FLAC file").icon(Icon::FolderOpen).off(none).show(ui) {
                from_file(app, s.id);
            }
        });
        bar::next(ui);
        let none = off.or(s.sheet.text.trim().is_empty().then_some("Write what is said under The words first"));
        if Button::new("lips-from-words", "From the words", "Fits the words to the sound, and gives the mouth the shape each part of them needs")
            .item_label("##lips-from-words").icon(Icon::Text).beside_field().off(none).show(ui)
        {
            act(app, &Act::FromWords {});
        }
        bar::next(ui);
        let none = (!app.doc_can(Doc::Tag(s.id)).0).then_some("Nothing has been changed");
        if Tool::new("lips-undo", Icon::Undo, "Undo", "Takes back the last change to this sound").key(Bound::Shell(Command::Undo)).off(none).show(ui) {
            undo(app, s);
        }
    }

    fn angle(&self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let app = &mut *cx.app;
        let on = picture::SEEN.iter().position(|(_, yaw)| (app.lips.view.yaw, app.lips.view.pitch) == (*yaw, 0.0));
        let tip = Tip::new("Seen from", "The face's angle. Drag the picture to turn it");
        let names = picture::SEEN.map(|v| v.0);
        bar::word(ui, "Seen from");
        let field = Combo::new("lips-seen", tip, on.map_or("Turned", |n| names[n]), SEEN_W).bar();
        if let Some(n) = field.choose(ui, &names, on.unwrap_or(names.len())) {
            app.lips.view.yaw = picture::SEEN[n].1;
            app.lips.view.pitch = 0.0;
        }
    }

    fn view_tools(&mut self, cx: &mut Cx<'_, '_>, s: &Showing) {
        let ui = cx.ui;
        let app = &mut *cx.app;
        let tip = Tip::new("Show", "What stands over the face");
        Combo::new("lips-show", tip, "Show", SHOW_W).bar().list(ui, || {
            let bench = &mut app.lips;
            for (id, words, does, on) in [
                ("lips-show-words", "The words", "The sentence under the face, the word that is said in gold", &mut bench.words_shown),
                ("lips-show-said", "How open it is", "The time, the shape and how far open the mouth is, in the corner", &mut bench.said_shown),
            ] {
                if MenuRow::new(id, words).does(does).check(*on).show(ui) {
                    *on = !*on;
                }
            }
            menu::rule(ui);
            if MenuRow::new("lips-show-front", "From the front").does("Looks at the whole face again").key(Bound::Panel("Show all of it")).show(ui) {
                bench.view = Default::default();
            }
        });
        bar::gap(ui);
        if Tool::new("lips-light", Icon::Light, "Light", "The game's light on the face, or its plain colours").switch(app.lit()).show(ui) {
            cx.actions.push(app.other_light());
        }
        bar::next(ui);
        if let Some(link) = tag::front(cx.app).map(|(link, _)| link.clone()) {
            tag::bar::whole(cx, &link, Some(s.id));
        }
    }

    /// What a drag does with what is picked.
    fn hint(app: &App, s: &Showing) -> String {
        if let Some(why) = &s.why {
            return why.clone();
        }
        if !app.lips.keys.is_empty() {
            return "Drag a key: up opens the mouth. Delete takes it away.".to_owned();
        }
        if !app.lips.face_keys.is_empty() {
            return "Drag a key to another time. Double-click to go to it. Delete takes it away.".to_owned();
        }
        if app.lips.piece.is_some() {
            return "Click a shape for another. Drag its edge to make it longer.".to_owned();
        }
        let none = s.sheet.by == lips::By::Missing;
        if s.sheet.words.is_empty() {
            let first = if none { "The line has no mouth yet. " } else { "" };
            return format!("{first}Write what is said under The words, or draw the mouth From the sound.");
        }
        if none {
            return "The line has no mouth yet. From the words gives it one, and so does From the sound.".to_owned();
        }
        if s.sheet.by != lips::By::Words {
            return "From the words gives the mouth the shapes the words need.".to_owned();
        }
        "Drag a word to where it is said. Its shapes go with it.".to_owned()
    }
}

/// Let go of what is picked: the keys, the shape, the word, then the lines.
fn let_go(app: &mut App) {
    let bench = &mut app.lips;
    if !bench.keys.is_empty() || !bench.face_keys.is_empty() {
        bench.keys.clear();
        bench.face_keys.clear();
    } else if bench.piece.take().is_none() && bench.word.take().is_none() {
        bench.picked.clear();
    }
}

/// The switch between the sides of a sound. Which other one was asked for.
pub(in crate::ui) fn switch(ui: &Ui, on: usize) -> Option<usize> {
    tabs::switch(ui, "sound-side", &SIDES[..HERE], on).filter(|n| *n != on)
}

impl Screen for Lips {
    fn id(&self) -> &'static str {
        "lips"
    }

    fn shows(&self, app: &App, _page: Page) -> bool {
        app.lips_in_front()
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let Some(entry) = tag::entry(app) else { return Vec::new() };
        let mut panes = vec![
            Pane::new(LINES, "Lines", Icon::Mic, Place::Left).size(size::LEFT.0),
            Pane::new(TIMELINE, "Timeline", Icon::Clock, Place::Foot).size(tracks::HIGH),
        ];
        if !app.frame.aside_folded {
            panes.push(Pane::new(PROPERTIES, "Properties", Icon::Settings, Place::Right).size(size::RIGHT.0));
            panes.extend(tag::side::panes(entry.group, false));
        }
        panes
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some(LINES),
            Place::Right => Some(PROPERTIES),
            Place::Foot => Some(TIMELINE),
            _ => None,
        }
    }

    fn note(&self, _app: &App, id: &str) -> Option<String> {
        self.beside.note(id)
    }

    fn pane_title(&self, app: &App, id: &str) -> Option<String> {
        let (_, front) = self.front.as_ref()?;
        if id == PROPERTIES && let Front::Here(shown) = front.as_ref()
            && tag::entry(app).is_some_and(|entry| entry.id == shown.id)
        {
            return Some(format!("Mouth, at {:.2} s", app.lips.head));
        }
        None
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        let front = self.ready(cx);
        let own = [LINES, TIMELINE, PROPERTIES].contains(&id);
        if !own {
            if let Some(entry) = self.tag.clone() {
                self.beside.draw(id, cx, &entry);
            }
            return;
        }
        let _tight = cx.ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        let s = if let Front::Here(s) = front.as_ref() { Some(&**s) } else { None };
        let at = match id {
            TIMELINE => At::Tracks,
            PROPERTIES => At::Properties,
            _ => At::Beside,
        };
        self.keys(cx, s, at);
        match (id, s) {
            (LINES, _) => self.lines.draw(cx, self.tag.as_ref().map(|t| t.id), s),
            (TIMELINE, Some(s)) => self.tracks.draw(cx, s),
            (PROPERTIES, Some(s)) => self.side.draw(cx, s),
            (_, None) => {
                let (icon, words) = match front.as_ref() {
                    Front::Reading { .. } => (Icon::Clock, "Reading the line"),
                    Front::Silent(why) | Front::Unread(why) => (Icon::Warning, why.as_str()),
                    _ => (Icon::Mouth, "This level has no such line"),
                };
                let title = if id == TIMELINE { "No speech tracks yet" } else { "No mouth to edit" };
                feedback::empty(cx.ui, "lips-waiting", icon, title, words, None, cx.room);
            }
            _ => {}
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let front = self.ready(cx);
        let ui = cx.ui;
        let shown = if let Front::Here(s) = front.as_ref() { Some(s) } else { None };
        let right = match shown {
            Some(_) => SHOW_W + bar::gap_width() + 2.0 * size::TOOL + bar::next_width(),
            None => size::TOOL,
        };
        bar::tools(ui, "lips-more", cx.room[0], right, |end, _| match (end, shown) {
            (bar::End::Left, _) => {
                if let Some(to) = switch(ui, 1) {
                    tag::show(cx.app, LENSES[to]);
                }
                if let Some(s) = shown {
                    bar::gap(ui);
                    speaker(cx);
                    bar::gap(ui);
                    self.line_tools(cx, s);
                    bar::gap(ui);
                    self.angle(cx);
                }
            }
            (bar::End::Right, Some(s)) => self.view_tools(cx, s),
            (bar::End::Right, None) => {
                if let Some((link, id)) = tag::front(cx.app).map(|(link, _)| (link.clone(), self.tag.as_ref().map(|t| t.id))) {
                    tag::bar::whole(cx, &link, id);
                }
            }
        });
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        interact::panel(cx.ui, interact::Panel::Page);
        let front = self.ready(cx);
        let s = if let Front::Here(s) = front.as_ref() { Some(&**s) } else { None };
        self.keys(cx, s, At::Picture);
        let (ui, room) = (cx.ui, cx.room);
        match front.as_ref() {
            Front::Missing => tag::missing(cx),
            Front::Reading { map } => {
                feedback::empty(ui, "lips-reading", Icon::Clock, "Reading the sound", &format!("From {map}"), None, room);
            }
            Front::Unread(why) => {
                let again = Some(("Try again", "Reads the sound once more"));
                if feedback::empty(ui, "lips-unread", Icon::Warning, "The sound could not be read", why, again, room)
                    && let Some(tag) = &self.tag
                {
                    cx.app.sound_read_again(tag.id);
                }
            }
            Front::Silent(why) => {
                let act = Some(("Show its wave", "Goes to the sound itself", Bound::Panel("The sound itself")));
                if feedback::empty_keyed(ui, "lips-silent", Icon::Mouth, "Nothing opens a mouth for this sound", why, act, room) {
                    tag::show(cx.app, "primary");
                }
            }
            Front::Here(s) => picture::draw(cx, s),
        }
    }

    fn status(&self, app: &App) -> Status {
        let Some(Front::Here(s)) = self.front.as_ref().map(|(_, front)| front.as_ref()) else { return Status::default() };
        let mut cells = Vec::new();
        let words = format!("{:.2} of {:.2} s", app.lips.head, s.length);
        cells.push(Cell { id: "lips-time", words, does: "Where the playhead is. Press to go to the start", acts: true });
        let missed = s.sheet.words.iter().filter(|w| !w.heard).count();
        if missed > 0 {
            let words = format!("{} not heard", frame::plural(missed, "word", "words"));
            cells.push(Cell { id: "lips-missed", words, does: "Goes to the first word that nothing in the sound was found for", acts: true });
        }
        cells.extend(tag::cells(app, s.id));
        let hint = match &app.lips.said {
            Some(Ok(words) | Err(words)) => words.clone(),
            None => Self::hint(app, s),
        };
        Status { hint, cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "lips-time" => {
                crate::ui::kit::touch::acted("to_the_start");
                cx.app.lips.head = 0.0;
            }
            "lips-missed" => {
                if let Some((_, front)) = &self.front
                    && let Front::Here(s) = front.as_ref()
                    && let Some(n) = s.sheet.words.iter().position(|w| !w.heard)
                {
                    tracks::pick_word(cx.app, s, n);
                    cx.show_pane(TIMELINE);
                }
            }
            "live" => tag::show(cx.app, "live"),
            "problems" => cx.app.frame.drawer = Some(frame::Drawer::Problems),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
