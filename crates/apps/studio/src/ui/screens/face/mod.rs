//! Your own lips on a character (docs/apps/studio/face-page.md): the camera
//! and whose face it goes on, the recording, what each stretch of a take
//! comes from and what the line is given. The two pictures are in
//! [`pictures`], the lists at the left in [`lists`], what is seen and set at
//! the right in [`side`], and what is over time in [`tracks`].
//!
//! What it shows and does is the app's (`app::faces`), which `face.view` and
//! `face.do` work on too.

mod lists;
mod pictures;
mod side;
mod tracks;
#[cfg(test)]
mod tests;

use std::rc::Rc;
use std::sync::Arc;

use dear_imgui_rs::{Key, MouseButton, StyleVar, Ui};
use face_desk::{Guess, HZ};
use map::TagId;
use mocap::face::{SourceTrack, Stretch};

use super::model::free;
use super::{lips, tag};
use crate::app::audition::SoundRead;
use crate::app::faces::{Act, Step, Taken};
use crate::app::lips::{Front as Line, Showing};
use crate::app::shell::Page;
use crate::app::tag_doc::TagEntry;
use crate::app::{App, frame};
use crate::ui::interact;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::size;
use crate::ui::kit::two_up::Names;
use crate::ui::kit::{bar, feedback, tabs};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const CAMERA: &str = "camera";
const TAKES: &str = "takes";
const LINES: &str = "lines";
const YOU: &str = "you";
const RECORDING: &str = "recording";
const TIMELINE: &str = "timeline";
const PROPERTIES: &str = "properties";
const PUT: &str = "put";

/// How tall the panes at the foot start.
const RECORDING_H: f32 = 146.0;
const TIMELINE_H: f32 = 366.0;

const VIEWS: Names<'static> = Names([
    ("Side by side", "You and the character next to each other. Drag the line between them"),
    ("Overlaid", "The character's face over yours, as large as yours. The slider goes from you to the character"),
    ("You big", "You over the page, the character small in a corner. Click the small one to swap them"),
    ("Character big", "The character over the page, you small in a corner. Click the small one to swap them"),
]);

/// What a part of the mouth can come from, for a whole take and a stretch.
const FROM: [(&str, &str); 4] = [
    ("My face", "Your lips, as the camera saw them"),
    ("Words", "The shapes the words need, where they are said"),
    ("Sound", "How loud the voice is"),
    ("Blend", "Some of each"),
];
const SOURCES: [SourceTrack; 4] = [SourceTrack::Face, SourceTrack::Words, SourceTrack::Sound, SourceTrack::Blend];

const OUT: &str = "Stop the recording first";
const NO_TAKE: &str = "Record a take first";

/// Do `act`. What came of it is in the status bar.
fn act(app: &mut App, act: &Act) {
    let _said = app.faces_act(act);
}

/// Why an edit did nothing.
fn told<T>(app: &mut App, done: Result<T, String>) {
    if let Err(why) = done {
        app.faces.said = Some(Err(why));
    }
}

/// Seconds at the start of `tick`.
fn secs(tick: usize) -> f32 {
    (tick as f64 / HZ) as f32
}

/// The tick nearest `at` seconds.
fn tick(at: f32) -> usize {
    (f64::from(at.max(0.0)) * HZ).round() as usize
}

/// The tick the playhead is in.
fn here(app: &App) -> usize {
    crate::app::lips::tick_at(app.faces.head())
}

/// Put the playhead at `at` seconds of the take in front.
fn go(app: &mut App, at: f32) {
    let long = app.faces.taken().map_or(0.0, Taken::length);
    app.faces_go(at.clamp(0.0, long));
}

/// Start the camera on a take, or keep the one that runs.
fn record_or_stop(app: &mut App) {
    let what = if app.faces.busy() { Act::Stop {} } else { Act::Record {} };
    act(app, &what);
}

/// What is worked on: the part that is marked, or else the stretch the
/// playhead is in.
fn chosen(app: &App) -> Option<Stretch> {
    let (taken, settings) = (app.faces.taken()?, app.faces.settings()?);
    let ticks = taken.ticks();
    let Some([from, to]) = app.faces.range() else {
        return face_desk::stretch_at(settings, ticks, here(app).min(ticks.saturating_sub(1)));
    };
    let from = tick(from).min(ticks.saturating_sub(1));
    let to = tick(to).clamp(from + 1, ticks.max(from + 1));
    let over = face_desk::stretch_at(settings, ticks, from)?;
    Some(Stretch { from, to, ..over })
}

/// The guesses of the take in front that nobody has said are right.
fn guesses(app: &App) -> Vec<Guess> {
    let right = app.faces.settings().map(|s| s.right.as_slice()).unwrap_or_default();
    app.faces.taken().map_or_else(Vec::new, |t| t.guesses.iter().filter(|g| !right.contains(&g.from)).copied().collect())
}

/// The guess the playhead is in.
fn guess_here(app: &App) -> Option<Guess> {
    let now = here(app);
    guesses(app).into_iter().find(|g| (g.from..g.to).contains(&now))
}

/// Mark `guess` and put the playhead on it.
fn show_guess(app: &mut App, guess: Guess) {
    go(app, secs(guess.from));
    app.faces.set_range(Some([secs(guess.from), secs(guess.to)]));
}

/// The next guess, from the start again after the last.
fn next_guess(app: &mut App) {
    let left = guesses(app);
    match face_desk::next_guess(&left, here(app)).copied() {
        Some(guess) => show_guess(app, guess),
        None if app.faces.taken().is_some_and(|t| !t.guesses.is_empty()) => app.faces.said = Some(Ok("You looked at every guess of this take".to_owned())),
        None => app.faces.said = Some(Ok("The camera guessed nothing in this take".to_owned())),
    }
}

/// The guess the playhead is in is right as it is.
fn looks_right(app: &mut App) {
    match guess_here(app) {
        Some(guess) => {
            act(app, &Act::Right { at: guess.from });
            if !guesses(app).is_empty() {
                next_guess(app);
            }
        }
        None => app.faces.said = Some(Err("Go to a guess first: G does".to_owned())),
    }
}

/// Cut the stretch the playhead is in.
fn slice(app: &mut App) {
    let at = here(app);
    act(app, &Act::Slice { at });
}

/// Whose face it goes on, and what they are called.
fn speaker(app: &mut App) -> Option<(TagId, String)> {
    let (tag, _) = app.lips_speaker()?;
    let name = app.lips_actors().iter().find(|a| a.tag == tag).map_or_else(|| "The character".to_owned(), |a| a.label());
    Some((tag, name))
}

/// Whether the keyboard is the page's: it is in front, and none of the panes
/// beside it with keys of their own has the focus.
pub(in crate::ui) fn has_keys(app: &App) -> bool {
    use interact::Panel;
    app.faces_in_front() && !matches!(interact::focused(), Some(Panel::Outliner | Panel::TagData | Panel::Library))
}

fn pressed(ui: &Ui, key: Key) -> bool {
    ui.is_key_pressed_with_repeat(key, false)
}

/// What there is to show of the sound in front.
enum Front {
    /// The map shown has no such sound.
    Missing,
    Reading(String),
    Unread(String),
    /// Nothing opens a mouth for it, or its takes did not read, and why.
    Not(String),
    Here(Arc<Showing>),
}

/// The part of the screen that has the keyboard.
#[derive(Clone, Copy, PartialEq, Eq)]
enum At {
    /// The kit's timeline answers those of time itself.
    Tracks,
    Rest,
}

#[derive(Default)]
pub(in crate::ui) struct Face {
    front: Option<(usize, Rc<Front>)>,
    tag: Option<TagEntry>,
    beside: tag::side::Panes,
    lines: lips::lines::Lines,
    pictures: pictures::Pictures,
    lists: lists::Lists,
    side: side::Side,
    tracks: tracks::Tracks,
}

impl Face {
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
        let plain = |why: &str| crate::plain::shown(why).into_owned();
        // A worker reads it: nothing here waits for a map.
        match app.lips_read(entry.id) {
            SoundRead::Reading { map, .. } => return Front::Reading(map),
            SoundRead::Failed(why) => return Front::Unread(plain(&why.to_string())),
            SoundRead::Ready { .. } => {}
        }
        app.lips_follow(entry.id);
        app.lips_tick();
        match app.lips_front() {
            Line::Silent(why) => return Front::Not(plain(&why)),
            Line::Unread(why) => return Front::Unread(plain(&why)),
            Line::Here(_) => {}
        }
        app.faces_ready();
        let line = match app.faces_line() {
            Ok(line) => line,
            Err(why) => return Front::Not(plain(&why)),
        };
        // A drag that is let go of is one step, and is written once.
        let ui = cx.ui;
        if !ui.is_mouse_down(MouseButton::Left) && !ui.is_any_item_active() && (self.side.let_go() | self.tracks.let_go()) {
            app.faces_settled();
        }
        Front::Here(line)
    }

    /// The page's keys (`app::shortcuts`, "My face"), in the part that has
    /// the keyboard.
    fn keys(&mut self, cx: &mut Cx<'_, '_>, at: At) {
        let ui = cx.ui;
        let io = ui.io();
        if !cx.focused || !free(ui) || ui.is_any_item_active() || io.key_alt() || io.key_super() || io.key_ctrl() || io.key_shift() {
            return;
        }
        let app = &mut *cx.app;
        let step = app.faces.step;
        if step != Step::PutIn {
            app.faces.two.keys(ui);
            let bench = &mut app.faces;
            bench.points ^= pressed(ui, Key::P);
            if step != Step::CleanUp {
                bench.mirror ^= pressed(ui, Key::M);
                bench.text ^= pressed(ui, Key::T);
            }
        }
        if matches!(step, Step::SetUp | Step::Record) {
            if pressed(ui, Key::Space) {
                record_or_stop(app);
            } else if pressed(ui, Key::Escape) && app.faces.busy() {
                act(app, &Act::Discard {});
            }
            return;
        }
        if step == Step::CleanUp {
            if pressed(ui, Key::G) {
                next_guess(app);
            }
            if pressed(ui, Key::K) {
                slice(app);
            }
            if pressed(ui, Key::Enter) && !ui.is_any_item_focused() {
                looks_right(app);
            }
        }
        if at == At::Tracks {
            return;
        }
        if pressed(ui, Key::Space) {
            act(app, &Act::Play {});
        }
        if !ui.is_any_item_focused() {
            if pressed(ui, Key::Home) {
                go(app, 0.0);
            }
            if pressed(ui, Key::End) {
                go(app, f32::MAX);
            }
        }
        for (key, by) in [(Key::Comma, -1.0), (Key::Period, 1.0)] {
            if ui.is_key_pressed(key) {
                let at = ((f64::from(app.faces.head()) * HZ).round() + by) / HZ;
                go(app, at as f32);
            }
        }
    }

    /// The four parts, how the pictures stand and what is drawn over them.
    fn left(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let app = &mut *cx.app;
        let step = app.faces.step;
        let on = Step::ALL.iter().position(|s| *s == step).unwrap_or(0);
        if let Some(n) = tabs::switch(ui, "face-step", &Step::ALL.map(Step::words), on).filter(|n| *n != on) {
            act(app, &Act::Step { step: Step::ALL[n] });
        }
        if step == Step::PutIn {
            return;
        }
        bar::gap(ui);
        app.faces.two.buttons(ui, "face-view", VIEWS);
        bar::gap(ui);
        let bench = &mut app.faces;
        let points = "Shows what the camera reads of your face, joined up. A gold one is a guess";
        let mirror = "Shows both as in a mirror: your left is at the left. The line keeps left and right as they are";
        let text = "Shows what you say at the top, the word that is said in gold";
        for (n, (id, icon, name, does, key, on)) in [
            ("face-points", Icon::Point, "Points", points, "Show the points of your face", &mut bench.points),
            ("face-mirror", Icon::Mirror, "Mirror", mirror, "Left is right, as in a mirror", &mut bench.mirror),
            ("face-text", Icon::Text, "Text", text, "Show the line over the picture", &mut bench.text),
        ]
        .into_iter()
        .take(if step == Step::CleanUp { 1 } else { 3 })
        .enumerate()
        {
            if n > 0 {
                bar::next(ui);
            }
            if Tool::new(id, icon, name, does).switch(*on).key(Bound::Panel(key)).show(ui) {
                *on = !*on;
            }
        }
        bar::gap(ui);
        match step {
            Step::SetUp => lips::speaker(cx),
            Step::CleanUp => all_from(ui, cx.app),
            Step::Record | Step::PutIn => {}
        }
    }
}

/// "All of it from": the whole take from one thing.
fn all_from(ui: &Ui, app: &mut App) {
    let Some((ticks, on)) = app.faces.taken().map(Taken::ticks).zip(app.faces.settings()).map(|(ticks, settings)| {
        let all = face_desk::sources(settings, ticks);
        let one = all.first().map(|s| s.source).filter(|one| all.iter().all(|s| s.source == *one));
        (ticks, one.and_then(|one| SOURCES[..3].iter().position(|s| *s == one)))
    }) else {
        return;
    };
    bar::word(ui, "All of it from");
    if let Some(n) = tabs::switch(ui, "face-all-from", &FROM[..3], on.unwrap_or(FROM.len())).filter(|n| Some(*n) != on) {
        act(app, &Act::From { from: 0, to: ticks, source: SOURCES[n], weights: None });
    }
}

impl Screen for Face {
    fn id(&self) -> &'static str {
        "face"
    }

    fn shows(&self, app: &App, _page: Page) -> bool {
        app.faces_in_front()
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let Some(entry) = tag::entry(app) else { return Vec::new() };
        let left = |id, name, icon| Pane::new(id, name, icon, Place::Left).size(size::LEFT.0);
        let [takes, camera, lines] = [left(TAKES, "Takes", Icon::Film), left(CAMERA, "Camera", Icon::Camera), left(LINES, "Lines", Icon::Mic)];
        let right = |id, name, icon| Pane::new(id, name, icon, Place::Right).size(size::RIGHT.0);
        let foot = |id, name, icon, high| Pane::new(id, name, icon, Place::Foot).size(high);
        let mut panes = match app.faces.step {
            Step::SetUp => vec![camera, takes, lines],
            _ => vec![takes, camera, lines],
        };
        match app.faces.step {
            Step::SetUp => panes.push(right(YOU, "You", Icon::Face)),
            Step::Record => panes.push(foot(RECORDING, "Recording", Icon::Record, RECORDING_H)),
            Step::CleanUp => {
                panes.push(foot(TIMELINE, "Timeline", Icon::Clock, TIMELINE_H));
                if !app.frame.aside_folded {
                    panes.push(right(PROPERTIES, "Properties", Icon::Settings));
                    panes.extend(tag::side::panes(entry.group, false));
                }
            }
            Step::PutIn => {
                panes.push(right(PUT, "Put it in the game", Icon::Package));
                panes.extend(tag::side::panes(entry.group, false));
            }
        }
        panes
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        if id == TAKES {
            let count = app.faces.takes().count();
            return (count > 0).then(|| count.to_string());
        }
        self.beside.note(id)
    }

    fn pane_title(&self, app: &App, id: &str) -> Option<String> {
        if id != PROPERTIES {
            return None;
        }
        let here = chosen(app)?;
        let word = self.tracks.word_in(here.from, here.to);
        let (from, to) = (secs(here.from), secs(here.to));
        Some(match word {
            Some(word) => format!("{word}, {from:.2} to {to:.2} s"),
            None => format!("{from:.2} to {to:.2} s"),
        })
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        let front = self.ready(cx);
        if ![CAMERA, TAKES, LINES, YOU, RECORDING, TIMELINE, PROPERTIES, PUT].contains(&id) {
            if let Some(entry) = self.tag.clone() {
                self.beside.draw(id, cx, &entry);
            }
            return;
        }
        let _tight = cx.ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        let line = if let Front::Here(line) = front.as_ref() { Some(&**line) } else { None };
        if line.is_some() {
            self.keys(cx, if id == TIMELINE { At::Tracks } else { At::Rest });
        }
        if id == LINES {
            self.lines.draw(cx, self.tag.as_ref().map(|t| t.id), line);
            // A press there opens a line on its Lips: here it stays My face.
            if cx.app.lips_in_front() {
                tag::show(cx.app, "face");
            }
            return;
        }
        let Some(line) = line else {
            feedback::empty(cx.ui, &format!("face-waits-{id}"), Icon::Mouth, "No line to act", "What the page says is why", None, cx.room);
            return;
        };
        match id {
            CAMERA => self.lists.cameras(cx),
            TAKES => self.lists.takes(cx, line),
            YOU => self.side.you(cx, line),
            RECORDING => self.tracks.recording(cx, line),
            TIMELINE => self.tracks.timeline(cx),
            PROPERTIES => self.side.properties(cx),
            PUT => self.side.put(cx, line),
            _ => {}
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let front = self.ready(cx);
        let ui = cx.ui;
        let line = if let Front::Here(line) = front.as_ref() { Some(line) } else { None };
        let (words, does) = Step::PutIn.words();
        let none = cx.app.faces.taken().is_none().then_some(NO_TAKE);
        let next = Button::new("face-next", words, does).tone(Tone::Primary).beside_field().off(none);
        let step = cx.app.faces.step;
        let take = line.map(|l| match cx.app.faces.taken().filter(|_| !cx.app.faces.busy()) {
            Some(taken) => format!("Take {} of {}", taken.id, l.name()),
            None => format!("Take {} of {}", cx.app.faces.next_take(), l.name()),
        });
        let right = match (step, &take) {
            (Step::CleanUp, Some(_)) => next.natural(ui),
            (Step::Record, Some(take)) => ui.calc_text_size(take)[0].ceil(),
            _ => tabs::switch_width(ui, &lips::SIDES),
        };
        bar::tools(ui, "face-more", cx.room[0], right, |end, _| match (end, step, &take) {
            (bar::End::Left, _, Some(_)) => self.left(cx),
            (bar::End::Left, _, None) => {}
            (bar::End::Right, Step::CleanUp, Some(_)) => {
                if next.show(ui) {
                    act(cx.app, &Act::Step { step: Step::PutIn });
                }
            }
            (bar::End::Right, Step::Record, Some(take)) => bar::word(ui, take),
            // The way back to the sound itself.
            (bar::End::Right, ..) => {
                if let Some(to) = lips::switch(ui, 2) {
                    tag::show(cx.app, lips::LENSES[to]);
                }
            }
        });
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        interact::panel(cx.ui, interact::Panel::Page);
        let front = self.ready(cx);
        let (ui, room) = (cx.ui, cx.room);
        match front.as_ref() {
            Front::Missing => tag::missing(cx),
            Front::Reading(map) => {
                feedback::empty(ui, "face-reading", Icon::Clock, "Reading the sound", &format!("From {map}"), None, room);
            }
            Front::Unread(why) => {
                let again = Some(("Try again", "Reads the sound once more"));
                if feedback::empty(ui, "face-unread", Icon::Warning, "The sound could not be read", why, again, room)
                    && let Some(tag) = &self.tag
                {
                    cx.app.sound_read_again(tag.id);
                }
            }
            Front::Not(why) => {
                let wave = Some(("Show its wave", "Goes to the sound itself"));
                if feedback::empty(ui, "face-silent", Icon::Mouth, "Your lips cannot go on this sound", why, wave, room) {
                    tag::show(cx.app, "primary");
                }
            }
            Front::Here(line) => {
                self.keys(cx, At::Rest);
                self.pictures.draw(cx, line);
            }
        }
    }

    fn status(&self, app: &App) -> Status {
        let bench = &app.faces;
        let mut cells = Vec::new();
        let mut cell = |id, words: String, does, acts| cells.push(Cell { id, words, does, acts });
        if matches!(bench.step, Step::SetUp | Step::Record) {
            cell("face-private", "Pictures and voice stay on this Mac".to_owned(), "Pictures are never written to a file. Your voice and where your lips were are kept with the package, and nothing is sent anywhere", false);
            if bench.busy() {
                cell("face-now", format!("Recording take {}", bench.next_take()), "What it is called when it is kept", false);
            }
        } else if let Some(taken) = bench.taken() {
            cell("face-time", format!("{:.2} of {:.2} s", bench.head(), taken.length()), "Where the playhead is. Press to go to the start", true);
            cell("face-take", format!("Take {}", taken.id), "The take in front", false);
        }
        if let Some(tag) = self.tag.as_ref().filter(|_| !bench.busy()) {
            cells.extend(tag::cells(app, tag.id));
        }
        let hint = match &bench.said {
            Some(Ok(words) | Err(words)) => words.clone(),
            None => hint(app).to_owned(),
        };
        Status { hint, cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "face-time" => go(cx.app, 0.0),
            "live" => tag::show(cx.app, "live"),
            "problems" => cx.app.frame.drawer = Some(frame::Drawer::Problems),
            _ => {}
        }
    }
}

/// What to do now.
fn hint(app: &App) -> &'static str {
    let bench = &app.faces;
    match bench.step {
        Step::SetUp => "Choose the camera and whose face it goes on, then press Space.",
        Step::Record if bench.busy() => "Say the line and act it. Space stops, Esc throws this take away.",
        Step::Record => "Space counts to three and records: rest your lips, open wide, then say the line.",
        Step::CleanUp => "Click a stretch and choose what it comes from. G goes to the next guess.",
        Step::PutIn => "The line gets your take. Undo takes it back, and Save writes it to your package.",
    }
}
