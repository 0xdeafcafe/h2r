//! Short films (docs/apps/studio/short-film.md): New short film, and the four
//! parts of one that is open. The stage in the middle is [`stage`], what is
//! over time [`tracks`], the lists at the left [`lists`], and each part's own
//! panes [`acting`], [`talk`], [`cameras`] and [`video`].
//!
//! What they show and do is the app's (`app::film`), which `film.state` and
//! `film.do` work on too.

mod acting;
mod cameras;
mod lists;
mod picture;
mod stage;
mod start;
mod talk;
mod tracks;
mod video;

use std::collections::BTreeMap;

use dear_imgui_rs::{Key, MouseButton, StyleVar, Ui};
use film_desk::{Edit, Part, See};
use short_film::{AudioSource, Backdrop, Hand, Id};

use super::model::free;
use super::parts::Held;
use crate::app::App;
use crate::app::film::Act;
use crate::app::shell::Page;
use crate::app::shortcuts::Context;
use crate::ui::interact;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::kit::{bar, form, tabs};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};
use crate::viewport::Gpu;

const IN_FILM: &str = "film-in";
const PROPS: &str = "film-props";
const PEOPLE: &str = "film-people";
const DOES: &str = "film-does";
const SOUNDS: &str = "film-sounds";
const SAYS: &str = "film-says";
const SHOTS: &str = "film-shots";
const SHOT: &str = "film-shot";
const VIDEOS: &str = "film-videos";
const MAKE: &str = "film-make";
const TIMELINE: &str = "film-timeline";

const TIMELINE_H: f32 = 220.0;
/// With the words, the lips and the looks of a line under it.
const TALK_H: f32 = 294.0;
/// With pictures in the shots.
const CAMERAS_H: f32 = 272.0;

const STAGE_SEES: (&str, &str) = ("The stage", "Everything from where you stand, with the lights and the marks");
const SHOT_SEES: (&str, &str) = ("The shot", "What the camera sees now, as the video has it");
const BOTH_SEES: (&str, &str) = ("Both", "The stage and the shot side by side");
const FACE_SEES: (&str, &str) = ("His face", "Close to whoever is picked, to see his mouth");

/// Do `act`. What came of it is in the status bar.
fn act(app: &mut App, act: &Act) {
    let _said = app.film_act(act);
}

/// Change the film. Why it did nothing is in the status bar.
fn edit(app: &mut App, change: &Edit, run: Option<u64>) {
    let _said = app.film_edit(change, run);
}

/// The seconds a page shows: `4.2 s`.
fn secs(at: f64) -> String {
    format!("{at:.1} s")
}

/// The number of the drag or the typing under way: its edits are one step.
#[derive(Default)]
struct Hold(Option<u64>);

impl Hold {
    fn run(&mut self, app: &mut App) -> Option<u64> {
        Some(*self.0.get_or_insert_with(|| app.film.next_run()))
    }

    fn settle(&mut self, ui: &Ui) {
        if !ui.is_mouse_down(MouseButton::Left) && !ui.is_any_item_active() {
            self.0 = None;
        }
    }
}

/// What a press or a drag on the stage does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Move,
    Rotate,
    /// The next press on the floor is where this person walks to.
    Walk(Id),
    /// The next press is where this person's hand goes.
    Reach(Id, Hand),
}

/// Where a sound goes as soon as it is read, and so how long it is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Goes {
    /// At this time.
    Sound(f64),
    Music,
    /// It is what this line says.
    Line(Id),
}

/// What the parts of the page share.
#[derive(Default)]
struct Shared {
    hold: Hold,
    typed: Held,
    /// The bands a press opened or folded.
    open: BTreeMap<&'static str, bool>,
    mode: Mode,
    coming: Vec<(AudioSource, Goes)>,
    /// The level the film, or the new one, is to stand in once it is read.
    level: Option<String>,
    /// What is searched for in the animations of whoever is picked.
    find: String,
    caret: bool,
    /// The words and the lips of who is picked are left out of the timeline.
    no_mouth: bool,
}

impl Shared {
    fn band(&mut self, ui: &Ui, id: &'static str, words: &str, note: &str) -> bool {
        let open = self.open.entry(id).or_insert(true);
        form::band(ui, id, words, note, open);
        *open
    }

    /// A change that goes on while the button is held or a field is typed in.
    fn drags(&mut self, app: &mut App, change: &Edit) {
        let run = self.hold.run(app);
        edit(app, change, run);
    }

    fn sound(&mut self, app: &mut App, source: AudioSource, goes: Goes) {
        self.coming.push((source, goes));
        self.comes(app);
    }

    /// Put in what is read by now.
    fn comes(&mut self, app: &mut App) {
        for (source, goes) in std::mem::take(&mut self.coming) {
            let heard = match app.film_heard_of(&source) {
                None => {
                    crate::perf::keep_drawing("a film's sound");
                    self.coming.push((source, goes));
                    continue;
                }
                Some(Err(why)) => {
                    app.film.said = Some(Err(why));
                    continue;
                }
                Some(Ok(heard)) => heard,
            };
            let seconds = heard.seconds();
            let change = match goes {
                Goes::Sound(at) => Edit::AddSound { source, at, seconds },
                Goes::Music => Edit::AddMusic { source, seconds },
                Goes::Line(id) => Edit::LineSound { id, source, seconds, text: None },
            };
            edit(app, &change, None);
        }
    }
}

/// Once a frame, whatever page is in front: the video goes on behind it.
pub(in crate::ui) fn tick(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>) {
    if app.film.gpu.is_none() {
        app.film.gpu = gpu.ctx.cloned();
    }
    app.film_tick(f64::from(ui.io().delta_time()));
}

/// Whose keys the window's are, when they are this page's.
pub(in crate::ui) fn keys(app: &App) -> Option<Context> {
    use interact::Panel;
    if !app.film_in_front() || matches!(interact::focused(), Some(Panel::Outliner | Panel::TagData | Panel::Library)) {
        return None;
    }
    let cameras = app.film.desk.as_ref().is_some_and(|d| d.part == Part::Cameras);
    Some(if cameras { Context::ShortFilmCameras } else { Context::ShortFilm })
}

fn part(app: &App) -> Option<Part> {
    app.film.desk.as_ref().map(|d| d.part)
}

/// What a backdrop is called.
fn backdrop_words(backdrop: &Backdrop) -> String {
    match backdrop {
        Backdrop::NeonGrid => "Neon grid".to_owned(),
        Backdrop::PlainStage { .. } => "Plain stage".to_owned(),
        Backdrop::Level { level, .. } => level.clone(),
    }
}

/// A plain stage is this grey until somebody picks another.
const PLAIN: Backdrop = Backdrop::PlainStage { colour: [0.36, 0.38, 0.42] };

#[derive(Default)]
pub(in crate::ui) struct ShortFilm {
    frame: Option<usize>,
    shared: Shared,
    pictures: picture::Pictures,
    start: start::Start,
    stage: stage::Stage,
    tracks: tracks::Tracks,
    lists: lists::Lists,
    talk: talk::Talk,
}

impl ShortFilm {
    /// Asked by each part, and done by the first in a frame.
    fn ready(&mut self, cx: &mut Cx<'_, '_>) {
        let now = cx.ui.frame_count();
        if self.frame == Some(now) {
            return;
        }
        self.frame = Some(now);
        self.pictures.begin(cx.ui, cx.app, cx.gpu);
        self.shared.hold.settle(cx.ui);
        self.shared.comes(cx.app);
        self.level_comes(cx);
        if cx.app.film.desk.is_none() {
            self.shared.mode = Mode::Move;
        }
    }

    /// The level that was picked is read: the film stands in it.
    fn level_comes(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(level) = self.shared.level.clone() else { return };
        crate::perf::keep_drawing("a film's level");
        let Some(found) = self.pictures.opening(cx.gpu, cx.app, &level) else { return };
        self.shared.level = None;
        let app = &mut *cx.app;
        let backdrop = match found {
            Ok(backdrop) => backdrop,
            Err(why) => {
                app.film.said = Some(Err(why));
                return;
            }
        };
        if app.film.desk.is_some() {
            edit(app, &Edit::Backdrop { backdrop }, None);
        } else {
            act(app, &Act::Draft { name: None, seconds: None, backdrop: Some(backdrop), who: None, what: None });
        }
    }

    /// The page's keys (`app::shortcuts`, "Short film"), in the part that has
    /// the keyboard. The timeline answers those of time itself.
    fn keys(&mut self, cx: &mut Cx<'_, '_>, timeline: bool) {
        let ui = cx.ui;
        let io = ui.io();
        if !cx.focused || !free(ui) || ui.is_any_item_active() || io.key_alt() || io.key_super() || io.key_ctrl() || io.key_shift() {
            return;
        }
        let pressed = |key| ui.is_key_pressed_with_repeat(key, false);
        const DIGITS: [Key; 8] = [Key::Key1, Key::Key2, Key::Key3, Key::Key4, Key::Key5, Key::Key6, Key::Key7, Key::Key8];
        let digit = DIGITS.iter().position(|key| pressed(*key));
        if pressed(Key::Escape) {
            self.escape(cx.app);
        }
        let Some(part) = part(cx.app) else {
            if let Some(what) = digit.and_then(|n| start::WHAT.get(n)) {
                act(cx.app, &Act::Draft { name: None, seconds: None, backdrop: None, who: None, what: Some(what.0) });
            }
            if !ui.is_any_item_focused() && (pressed(Key::Enter) || pressed(Key::KeypadEnter)) {
                act(cx.app, &Act::Start {});
            }
            return;
        };
        match (part, digit) {
            (Part::Stage, Some(n)) => self.does(cx, n),
            (Part::Cameras, Some(n)) => {
                let at = cx.app.film.desk.as_ref().map_or(0.0, |d| d.head);
                edit(cx.app, &Edit::AddShot { kind: cameras::KINDS[n].0, at }, None);
            }
            _ => {}
        }
        if timeline || part == Part::Video {
            return;
        }
        if pressed(Key::Space) {
            act(cx.app, &Act::Play { on: None });
        }
        if ui.is_any_item_focused() {
            return;
        }
        if pressed(Key::Home) {
            act(cx.app, &Act::Go { at: 0.0 });
        }
        if pressed(Key::End) {
            act(cx.app, &Act::Go { at: f64::MAX });
        }
        if pressed(Key::Delete) || pressed(Key::Backspace) {
            remove_picked(cx.app);
        }
    }

    fn escape(&mut self, app: &mut App) {
        if app.film.recorder.is_some() {
            act(app, &Act::StopRecord {});
        } else if matches!(self.shared.mode, Mode::Walk(_) | Mode::Reach(..)) {
            self.shared.mode = Mode::Move;
        } else if app.film.videos.running() {
            act(app, &Act::StopRender {});
        }
    }

    /// One of the four ways to say what somebody does.
    fn does(&mut self, cx: &mut Cx<'_, '_>, n: usize) {
        let Some(person) = cx.app.film.desk.as_ref().and_then(|d| d.person()).map(|p| p.id) else { return };
        match n {
            0 => acting::act_it_out(cx.app),
            1 => {
                self.shared.open.insert(acting::ANIMATIONS, true);
                cx.show_pane(DOES);
            }
            2 => cx.app.film.said = Some(Err(acting::NO_POSE.to_owned())),
            3 => self.shared.mode = Mode::Walk(person),
            _ => {}
        }
    }

    /// What can be done over the document, in the part that is in front.
    fn left(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(on) = part(cx.app) else { return };
        let n = Part::ALL.iter().position(|p| *p == on).unwrap_or(0);
        if let Some(n) = tabs::switch(ui, "film-part", &Part::ALL.map(Part::words), n).filter(|to| *to != n) {
            act(cx.app, &Act::Part { part: Part::ALL[n] });
        }
        bar::gap(ui);
        match on {
            Part::Stage => {
                self.backdrop(cx);
                bar::gap(ui);
                self.stage.tools(ui, &mut self.shared);
            }
            Part::Talk => talk::tools(ui, &mut self.stage, &mut self.shared),
            Part::Cameras => self.stage.camera_tools(ui),
            Part::Video => {}
        }
    }

    fn backdrop(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(now) = cx.app.film.desk.as_ref().map(|d| d.film().backdrop.clone()) else { return };
        bar::word(ui, "Where");
        let levels = cx.app.film_found().levels.clone();
        let shown = self.shared.level.as_ref().map_or_else(|| backdrop_words(&now), |level| format!("Reading {level}"));
        let all: Vec<&str> = ["Neon grid", "Plain stage"].into_iter().chain(levels.iter().map(String::as_str)).collect();
        let on = all.iter().position(|w| *w == shown).unwrap_or(all.len());
        let tip = Tip::new("Where", "What is round them: a grid, a plain stage or a level of your disc");
        match Combo::new("film-where", tip, &shown, size::LEFT.0 / 2.0).icon(Icon::Grid).bar().choose(ui, &all, on) {
            Some(0) => edit(cx.app, &Edit::Backdrop { backdrop: Backdrop::NeonGrid }, None),
            Some(1) => edit(cx.app, &Edit::Backdrop { backdrop: PLAIN }, None),
            Some(n) => self.shared.level = Some(all[n].to_owned()),
            None => {}
        }
    }
}

/// Take what is picked out of the film.
fn remove_picked(app: &mut App) {
    match app.film.desk.as_ref().and_then(|d| d.picked()) {
        Some(id) => edit(app, &Edit::Remove { id }, None),
        None => app.film.said = Some(Err("Pick something first".to_owned())),
    }
}

/// What can be seen in the middle, for this part.
fn sees(part: Part) -> [((&'static str, &'static str), See); 3] {
    let last = if part == Part::Talk { (FACE_SEES, See::Face) } else { (BOTH_SEES, See::Both) };
    [(STAGE_SEES, See::Stage), (SHOT_SEES, See::Shot), last]
}

impl Screen for ShortFilm {
    fn id(&self) -> &'static str {
        "short-film"
    }

    fn shows(&self, app: &App, _page: Page) -> bool {
        app.film_in_front()
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let film = Pane::new(IN_FILM, "In the film", Icon::List, Place::Left).size(size::LEFT.0);
        let timeline = |high| Pane::new(TIMELINE, "Timeline", Icon::Film, Place::Foot).size(high);
        match part(app) {
            None => Vec::new(),
            Some(Part::Stage) => vec![
                film,
                Pane::new(PROPS, "Props", Icon::Crate, Place::Left).size(size::LEFT.0),
                Pane::new(PEOPLE, "People", Icon::Players, Place::Left).size(size::LEFT.0),
                Pane::new(DOES, "Properties", Icon::Players, Place::Right).size(size::RIGHT.0),
                timeline(TIMELINE_H),
            ],
            Some(Part::Talk) => vec![
                Pane::new(SOUNDS, "Sounds", Icon::Sound, Place::Left).size(size::LEFT.0),
                film,
                Pane::new(SAYS, "Properties", Icon::Chat, Place::Right).size(size::RIGHT.0),
                timeline(TALK_H),
            ],
            Some(Part::Cameras) => vec![
                Pane::new(SHOTS, "Shots", Icon::Camera, Place::Left).size(size::LEFT.0),
                film,
                Pane::new(SHOT, "Properties", Icon::Camera, Place::Right).size(size::RIGHT.0),
                timeline(CAMERAS_H),
            ],
            Some(Part::Video) => vec![
                Pane::new(VIDEOS, "Videos", Icon::Film, Place::Left).size(size::LEFT.0),
                film,
                Pane::new(MAKE, "Make the video", Icon::Film, Place::Right).size(size::RIGHT.0),
            ],
        }
    }

    /// Each part's panes keep their own sizes.
    fn kept_as(&self, app: &App) -> &'static str {
        match part(app) {
            None | Some(Part::Stage) => "short-film",
            Some(Part::Talk) => "short-film-talk",
            Some(Part::Cameras) => "short-film-cameras",
            Some(Part::Video) => "short-film-video",
        }
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        let count = match id {
            PROPS => app.film.found.props.len(),
            PEOPLE => app.film.found.people.len(),
            VIDEOS => app.film.videos.finished().len(),
            _ => 0,
        };
        (count > 0).then(|| count.to_string())
    }

    fn pane_title(&self, app: &App, id: &str) -> Option<String> {
        let desk = app.film.desk.as_ref()?;
        match id {
            DOES => desk.picked().and_then(|id| app.film_named(id)),
            SAYS => desk.line().and_then(|line| app.film_named(line.person)).map(|name| format!("{name} says")),
            SHOT => desk.shot().map(|shot| shot.name.clone()),
            _ => None,
        }
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        self.ready(cx);
        self.keys(cx, id == TIMELINE);
        let _tight = cx.ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        match id {
            IN_FILM => self.lists.film(cx),
            PROPS => self.lists.props(cx),
            PEOPLE => self.lists.people(cx),
            SOUNDS => self.lists.sounds(cx, &mut self.shared),
            DOES => acting::pane(cx, &mut self.shared, &mut self.pictures),
            SAYS => self.talk.pane(cx, &mut self.shared, &mut self.pictures),
            SHOTS => cameras::shots(cx, &mut self.shared, &mut self.pictures),
            SHOT => cameras::shot(cx, &mut self.shared),
            VIDEOS => video::list(cx, &mut self.pictures),
            MAKE => video::make(cx, &mut self.shared),
            TIMELINE => self.tracks.show(cx, &mut self.shared, &mut self.pictures),
            _ => {}
        }
    }

    fn bars(&self, app: &App) -> Bars {
        Bars { tools: app.film.desk.is_some(), strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        self.ready(cx);
        let ui = cx.ui;
        let Some((on, see)) = cx.app.film.desk.as_ref().map(|d| (d.part, d.see)) else { return };
        let sees = sees(on);
        let words = sees.map(|(words, _)| words);
        let right = if on == Part::Video { 0.0 } else { ui.calc_text_size("See")[0].ceil() + bar::next_width() + tabs::switch_width(ui, &words) };
        bar::tools(ui, "film-more", cx.room[0], right, |end, _| match end {
            bar::End::Left => self.left(cx),
            bar::End::Right if on != Part::Video => {
                bar::word(ui, "See");
                bar::next(ui);
                let n = sees.iter().position(|(_, s)| *s == see).unwrap_or(0);
                if let Some(to) = tabs::switch(ui, "film-see", &words, n).filter(|to| *to != n) {
                    act(cx.app, &Act::See { see: sees[to].1 });
                }
            }
            bar::End::Right => {}
        });
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        interact::panel(cx.ui, interact::Panel::Page);
        self.ready(cx);
        self.keys(cx, false);
        match part(cx.app) {
            None => self.start.show(cx, &mut self.shared, &mut self.pictures),
            Some(Part::Video) => video::centre(cx, &mut self.pictures),
            Some(_) => self.stage.show(cx, &mut self.shared, &mut self.pictures),
        }
    }

    fn status(&self, app: &App) -> Status {
        let mut cells = Vec::new();
        let mut cell = |id, words: String, does, acts| cells.push(Cell { id, words, does, acts });
        if let Some(level) = &app.film.found.reading {
            cell("film-reading", format!("Reading {level}"), "Who and what is on the disc is found level by level", false);
        }
        if let Some(desk) = &app.film.desk {
            let film = desk.film();
            match desk.part {
                Part::Stage => cell("film-counts", format!("{} shots, {} lines", film.shots.len(), film.lines.len()), "What the film has", false),
                Part::Talk | Part::Cameras => {
                    let at = desk.head - film.range.from;
                    cell("film-time", format!("{at:.1} of {}", secs(desk.length())), "Where the playhead is. Press to go to the start", true);
                }
                Part::Video => {}
            }
            let (words, does) = match desk.part {
                Part::Video => ("Nothing is sent", "The video is drawn and written on this Mac"),
                _ => ("Everything stays on this Mac", "Nothing of a film is sent anywhere"),
            };
            cell("film-private", words.to_owned(), does, false);
        }
        let hint = match &app.film.said {
            Some(Ok(words) | Err(words)) => words.clone(),
            None => self.hint(app),
        };
        Status { hint, cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == "film-time" {
            act(cx.app, &Act::Go { at: 0.0 });
        }
    }
}

impl ShortFilm {
    /// What to do now.
    fn hint(&self, app: &App) -> String {
        let Some(desk) = &app.film.desk else {
            return "Return starts it. The picture shows what you picked, moving.".to_owned();
        };
        let name = |id| app.film_named(id).unwrap_or_else(|| "he".to_owned());
        match self.shared.mode {
            Mode::Walk(id) => return format!("Click the floor where {} walks to. Esc leaves it.", name(id)),
            Mode::Reach(id, _) => return format!("Click what {} puts a hand on. Esc leaves it.", name(id)),
            _ => {}
        }
        if !self.shared.coming.is_empty() {
            return "Reading the sound. It goes in as soon as it is read.".to_owned();
        }
        match desk.part {
            Part::Stage => match desk.person() {
                Some(person) => format!("Drag a prop onto the floor. 1 to 4 say what {} does.", person.name),
                None => "Drag somebody from People onto the floor.".to_owned(),
            },
            Part::Talk => "Type what he says, or record it. Drag a sound onto the timeline.".to_owned(),
            Part::Cameras => "1 to 8 add a shot here. Drag a picture to move it, or its edge to make it longer.".to_owned(),
            Part::Video => video::hint(app),
        }
    }
}
