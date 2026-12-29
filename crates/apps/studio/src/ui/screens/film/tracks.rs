//! What is over time at the foot: the shots, what everybody does and says,
//! the sounds and the music, with the buttons that play the film.

use std::collections::BTreeMap;

use dear_imgui_rs::Ui;
use film_desk::{Desk, Edit, Lane, Part, Thing, doing_words, lane_of, laid};
use short_film::{ActionKind, Film, Id, Person};

use super::picture::{self, Pictures};
use super::{Goes, Shared, act, edit, secs};
use crate::app::App;
use crate::app::film::sounds::Heard;
use crate::app::film::{Act, SPEEDS};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::card::Shown;
use crate::ui::kit::drag::{Cargo, Carried};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::timeline::{Clip, Clock, Hit, Item, Span, Timeline, Track, Wave, ink};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size};
use crate::ui::shell::Cx;

const FRAME: f32 = 1.0 / 60.0;
const SPEED_W: f32 = 68.0;
const SHOT_H: f32 = 74.0;
const SHOT_PX: [u32; 2] = [220, 124];
const MENU: &str = "##film-bar-menu";

/// What a bar or a track is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum What {
    Shots,
    /// Somebody, whose tracks are under this one.
    Person(Id),
    /// What somebody does with one part of him.
    Doing(Id, Lane),
    Says(Id),
    Sounds,
    Music,
    Titles,
    /// A bar: a shot, a line, a sound or the like.
    Bar(Id),
    /// The nth thing somebody does.
    Action(Id, usize),
    /// A word of a line. It is only looked at.
    Word(Id, usize),
}

/// The timeline's own numbers for what is on it. One keeps its number while
/// the film is open, so a drag stays on the bar it began on.
#[derive(Default)]
struct Numbers {
    of: BTreeMap<What, u32>,
    what: Vec<What>,
}

impl Numbers {
    fn of(&mut self, what: What) -> u32 {
        *self.of.entry(what).or_insert_with(|| {
            self.what.push(what);
            self.what.len() as u32
        })
    }

    fn what(&self, number: u32) -> Option<What> {
        self.what.get((number as usize).checked_sub(1)?).copied()
    }
}

/// A track before it borrows its words.
struct Lines {
    what: What,
    depth: u8,
    icon: Icon,
    name: String,
    does: &'static str,
    note: String,
    folds: Option<bool>,
    high: f32,
    bars: Vec<Bar>,
}

struct Bar {
    what: What,
    from: f64,
    to: f64,
    name: String,
    note: String,
    does: &'static str,
    colour: [f32; 4],
    moves: bool,
    trims: [bool; 2],
    picture: Option<Shown>,
    /// The times its sound is over, and how loud it is over them.
    wave: Option<([f64; 2], Vec<[f32; 2]>)>,
    faint: bool,
}

impl Bar {
    fn new(what: What, span: short_film::Span, name: String, colour: [f32; 4], does: &'static str) -> Self {
        Self { what, from: span.from, to: span.to, name, note: String::new(), does, colour, moves: true, trims: [true; 2], picture: None, wave: None, faint: false }
    }
}

/// A sound that starts at `from`, as a bar draws it.
fn loud(heard: &Heard, from: f64) -> ([f64; 2], Vec<[f32; 2]>) {
    ([from, from + heard.seconds()], heard.wave.iter().map(|v| [-v, *v]).collect())
}

pub(super) struct Tracks {
    span: Span,
    numbers: Numbers,
    /// The film these numbers are of.
    of: Option<String>,
    shut: std::collections::BTreeSet<Id>,
    picked: Option<Id>,
    /// What the menu that is open is of, and the time it was asked at.
    menu: (Option<What>, f64),
}

impl Default for Tracks {
    fn default() -> Self {
        Self { span: Span::editor_ruler(size::LEFT.0), numbers: Numbers::default(), of: None, shut: Default::default(), picked: None, menu: (None, 0.0) }
    }
}

const LANES: [(Lane, &str, Icon, &str); 5] = [
    (Lane::Body, "Does", Icon::Play, "What he does with his whole body. Between two he stands as he does"),
    (Lane::Head, "Looks at", Icon::Target, "Who or what he looks at. Between two he looks straight on"),
    (Lane::LeftHand, "Left hand", Icon::Move, "What he has his left hand on"),
    (Lane::RightHand, "Right hand", Icon::Move, "What he has his right hand on"),
    (Lane::Face, "Face", Icon::Mouth, "The face he makes"),
];

/// What `person` does with `lane`, as bars.
fn doing(film: &Film, person: &Person, lane: Lane) -> Vec<Bar> {
    let own = person.actions.iter().enumerate().filter(|(_, a)| lane_of(&a.what) == lane);
    own.map(|(n, a)| {
        let colour = if matches!(a.what, ActionKind::Play { .. } | ActionKind::Walk { .. } | ActionKind::Hug { .. }) { ink::PERSON } else { ink::EVENT };
        Bar::new(What::Action(person.id, n), a.span, doing_words(&a.what, film), colour, "Drag it to when he does it, and an end to how long")
    })
    .collect()
}

/// Each change that comes of moving or trimming bars, from the film as it is.
fn moved(film: &Film, what: What, from: f64, to: Option<f64>) -> Option<Edit> {
    match what {
        What::Action(person, n) => {
            let span = film.people.iter().find(|p| p.id == person)?.actions.get(n)?.span;
            Some(Edit::Action { person, n, from, to: to.unwrap_or(from + span.duration()) })
        }
        What::Bar(id) => {
            if film.shots.iter().any(|s| s.id == id) {
                return Some(Edit::MoveShot { id, from });
            }
            if let Some(line) = film.lines.iter().find(|l| l.id == id) {
                return Some(Edit::LineSpan { id, from, to: to.unwrap_or(from + line.span.duration()) });
            }
            if let Some(title) = film.titles.iter().find(|t| t.id == id) {
                return Some(Edit::Title { id, text: None, from: Some(from), to: Some(to.unwrap_or(from + title.span.duration())) });
            }
            let cue = film.sounds.iter().chain(&film.music).find(|c| c.id == id)?;
            Some(Edit::Sound { id, from, to: to.unwrap_or(from + cue.span.duration()), trims: to.is_some() })
        }
        _ => None,
    }
}

/// A shot's start is the end of the one before it: that is the cut between
/// them. The first starts with the film.
fn shot_trimmed(film: &Film, id: Id, from: f64, to: f64) -> Option<Edit> {
    let shots = laid(film);
    let n = shots.iter().position(|s| s.id == id)?;
    if (shots[n].to - to).abs() > 1e-4 {
        return Some(Edit::ShotEnds { id, at: to });
    }
    Some(Edit::ShotEnds { id: shots[n.checked_sub(1)?].id, at: from })
}

impl Tracks {
    pub(super) fn show(&mut self, cx: &mut Cx<'_, '_>, shared: &mut Shared, pictures: &mut Pictures) {
        let ui = cx.ui;
        if self.of != cx.app.film.file {
            *self = Self { of: cx.app.film.file.clone(), ..Self::default() };
        }
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        pane.top(size::TOOLBAR, |head| {
            bar::ground(ui, head.width(), head.height());
            bar::tools(ui, "film-timeline-more", head.width(), size::TOOL, |end, _| match end {
                bar::End::Left => self.left(ui, cx.app),
                bar::End::Right => {
                    if Tool::new("film-fit", Icon::Fit, "Show all of it", "Puts the whole film in sight").show(ui) {
                        crate::ui::kit::touch::acted("fit");
                        self.span.fit();
                    }
                }
            });
        });
        let lines = self.lines(cx, shared, pictures);
        let Some(desk) = &cx.app.film.desk else { return };
        let (start, length, snap, loops) = (desk.film().range.from, desk.length() as f32, desk.snap, desk.looping);
        if !self.span.scrubbing() {
            self.span.head = (desk.head - start) as f32;
        }
        // What is picked elsewhere is picked here too.
        if self.picked != desk.picked() {
            self.picked = desk.picked();
            let on = desk.picked().map(|id| match desk.thing(id) {
                Some(Thing::Person) => Item::Track(self.numbers.of(What::Person(id))),
                _ => Item::Clip(self.numbers.of(What::Bar(id))),
            });
            self.span.picked = on.into_iter().collect();
        }
        let tracks: Vec<Track<'_>> = lines.iter().map(|line| self.track(line, start)).collect();
        let takes = |carried: &Carried| match &carried.what {
            Cargo::Entry { of, .. } if of == super::lists::SOUNDS_OF => Some(Ok(format!("Let go to put {} here", carried.name))),
            _ => None,
        };
        let timeline = Timeline {
            id: "film",
            length: length.max(FRAME),
            clock: Clock::Seconds,
            step: FRAME,
            tracks: &tracks,
            marks: &[],
            range: loops.then_some([0.0, length]),
            snap,
            takes: Some(&takes),
            off: None,
        };
        let hits = pane.fill(|area| timeline.show(ui, area.size(), &mut self.span)).unwrap_or_default();
        for hit in hits {
            self.hit(ui, cx, shared, start, hit);
        }
        if let Some(_menu) = menu::popup(ui, MENU) {
            self.rows(ui, cx.app);
        }
    }

    fn left(&mut self, ui: &Ui, app: &mut App) {
        let Some(desk) = &app.film.desk else { return };
        let (part, playing, looping, snap, speed, head) = (desk.part, desk.playing, desk.looping, desk.snap, desk.speed, desk.head);
        let (on_words, person) = (desk.film().cuts_on_words, desk.talker(head).or(desk.person()).map(|p| p.id));
        if Tool::new("film-to-start", Icon::ToStart, "To the start", "Puts the playhead on the first frame").key(Bound::Panel("To the start of the film")).show(ui) {
            crate::ui::kit::touch::acted("to_the_start");
            act(app, &Act::Go { at: 0.0 });
        }
        bar::next(ui);
        let (icon, name) = if playing { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
        if Tool::new("film-play", icon, name, "Plays the film with its sound").key(Bound::Panel("Play the film, or stop")).show(ui) {
            act(app, &Act::Play { on: None });
        }
        bar::next(ui);
        if Tool::new("film-to-end", Icon::ToEnd, "To the end", "Puts the playhead on the last frame").key(Bound::Panel("To the end of the film")).show(ui) {
            act(app, &Act::Go { at: f64::MAX });
        }
        bar::next(ui);
        if Tool::new("film-repeat", Icon::Repeat, "Go round", "Starts again at the end").switch(looping).show(ui) {
            act(app, &Act::Loop { on: !looping });
        }
        bar::gap(ui);
        bar::word(ui, "Speed");
        let words = SPEEDS.map(|s| format!("{s}\u{d7}"));
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let on = SPEEDS.iter().position(|s| *s == speed).unwrap_or(SPEEDS.len());
        let tip = Tip::new("Speed", "How fast it plays here. The video keeps its own speed");
        if let Some(n) = Combo::new("film-speed", tip, &format!("{speed}\u{d7}"), SPEED_W).bar().choose(ui, &words, on) {
            act(app, &Act::Speed { speed: SPEEDS[n] });
        }
        bar::gap(ui);
        if Tool::new("film-snap", Icon::Snap, "Snap", "What is dragged catches on the ends of the others and on the playhead").switch(snap).show(ui) {
            act(app, &Act::Snap { on: !snap });
        }
        bar::next(ui);
        if Tool::new("film-split", Icon::Slice, "Cut here", "Cuts the shot in two at the playhead").show(ui) {
            edit(app, &Edit::CutHere { at: head }, None);
        }
        match part {
            Part::Talk => {
                bar::gap(ui);
                let off = person.is_none().then_some("Put somebody in the film first, on Stage");
                if Button::new("film-line-here", "Add a line", "Something for whoever is picked to say, at the playhead").icon(Icon::Chat).beside_field().off(off).show(ui)
                    && let Some(person) = person
                {
                    edit(app, &Edit::AddLine { person, at: head }, None);
                }
                bar::next(ui);
                if Button::new("film-title-here", "Add a title", "Words over the picture, at the playhead").icon(Icon::Text).beside_field().show(ui) {
                    edit(app, &Edit::AddTitle { text: "Title".to_owned(), at: head }, None);
                }
            }
            Part::Cameras => {
                bar::gap(ui);
                if Tool::new("film-on-words", Icon::Knife, "Cuts land on a word", "A cut that is dragged catches on where a word starts or ends").switch(on_words).show(ui) {
                    edit(app, &Edit::CutsOnWords { on: !on_words }, None);
                }
            }
            Part::Stage | Part::Video => {}
        }
    }

    /// Every track of the film, top to bottom.
    fn lines(&mut self, cx: &mut Cx<'_, '_>, shared: &Shared, pictures: &mut Pictures) -> Vec<Lines> {
        let Some(desk) = &cx.app.film.desk else { return Vec::new() };
        let film = desk.film().clone();
        let part = desk.part;
        let who = desk.person().map(|p| p.id);
        let track = |what, icon, name: String, does| Lines { what, depth: 0, icon, name, does, note: String::new(), folds: None, high: 0.0, bars: Vec::new() };
        let mut out = Vec::new();

        let mut shots = track(What::Shots, Icon::Camera, "Shots".to_owned(), "What the video shows, one shot after another. Drag one to move it, its edge to make it longer");
        let tall = part == Part::Cameras;
        if tall {
            (shots.high, shots.note) = (SHOT_H, "drag to reorder".to_owned());
        }
        for shot in laid(&film) {
            let span = short_film::Span { from: shot.from, to: shot.to };
            let mut bar = Bar::new(What::Bar(shot.id), span, shot.name.clone(), ink::PICTURE, "Drag it to move it between the others, and an edge to make it longer");
            bar.note = secs(shot.seconds());
            if tall {
                let own = film.shots.iter().find(|s| s.id == shot.id);
                let middle = (shot.from + shot.to) / 2.0;
                let of = picture::of((format!("{own:?}{:?}{:?}{:?}{:?}", film.people, film.props, film.lights, film.backdrop), middle.to_bits()));
                bar.picture = pictures.small(cx.gpu, &format!("shot/{}", shot.id), of, &film, middle, SHOT_PX);
            }
            shots.bars.push(bar);
        }
        out.push(shots);

        for person in &film.people {
            let open = !self.shut.contains(&person.id);
            let mut own = track(What::Person(person.id), Icon::Players, person.name.clone(), "What he does and says. A double click on what he says adds a line");
            own.folds = Some(open);
            own.bars = Vec::new();
            out.push(own);
            if !open {
                continue;
            }
            let mut says = track(What::Says(person.id), Icon::Chat, "Says".to_owned(), "What he says. Where there is nothing, a double click adds a line");
            says.depth = 1;
            let spoken: Vec<_> = film.lines.iter().filter(|l| l.person == person.id).collect();
            for line in &spoken {
                let name = if line.text.trim().is_empty() { "No words yet".to_owned() } else { line.text.clone() };
                let mut bar = Bar::new(What::Bar(line.id), line.span, name, ink::SOUND, "Drag it to when he says it");
                bar.wave = line.audio.as_ref().and_then(|a| cx.app.film_heard_of(a)).and_then(Result::ok).map(|h| loud(&h, line.span.from));
                says.bars.push(bar);
            }
            out.push(says);
            if part == Part::Talk && who == Some(person.id) && !shared.no_mouth {
                let mut words = track(What::Doing(person.id, Lane::Face), Icon::Text, "Words".to_owned(), "When each word is said. The lips follow them, and a cut catches on them");
                (words.depth, words.note, words.what) = (2, "fitted".to_owned(), What::Word(person.id, usize::MAX));
                for line in &spoken {
                    words.bars.extend(line.words.iter().enumerate().map(|(n, w)| {
                        let span = short_film::Span { from: line.span.from + w.span.from, to: line.span.from + w.span.to };
                        let mut bar = Bar::new(What::Word(line.id, n), span, w.text.clone(), ink::TITLE, "The word that is said here");
                        (bar.moves, bar.trims, bar.faint) = (false, [false; 2], !line.lips);
                        bar
                    }));
                }
                out.push(words);
            }
            for (lane, name, icon, does) in LANES {
                let bars = doing(&film, person, lane);
                if bars.is_empty() && lane != Lane::Body {
                    continue;
                }
                let mut line = track(What::Doing(person.id, lane), icon, name.to_owned(), does);
                (line.depth, line.bars) = (1, bars);
                out.push(line);
            }
        }

        let cues = |cx: &mut Cx<'_, '_>, all: &[short_film::AudioCue]| -> Vec<Bar> {
            all.iter()
                .map(|cue| {
                    let name = cx.app.film_named(cue.id).unwrap_or_default();
                    let mut bar = Bar::new(What::Bar(cue.id), cue.span, name, ink::SOUND, "Drag it to when it is heard, and an end to cut it");
                    // The picture of a sound that goes round is only true for
                    // once through.
                    bar.wave = if cue.looped { None } else { cx.app.film_heard_of(&cue.source).and_then(Result::ok).map(|h| loud(&h, cue.span.from - cue.offset)) };
                    bar
                })
                .collect()
        };
        let mut sounds = track(What::Sounds, Icon::Sound, "Sounds".to_owned(), "Drag a sound here from Sounds");
        sounds.bars = cues(cx, &film.sounds);
        let mut music = track(What::Music, Icon::Playlist, "Music".to_owned(), "Under the whole film. Drag music here from Sounds");
        music.bars = cues(cx, &film.music);
        if !music.bars.is_empty() && !film.lines.is_empty() {
            music.note = "quieter under talk".to_owned();
        }
        out.extend([sounds, music]);
        if !film.titles.is_empty() {
            let mut titles = track(What::Titles, Icon::Text, "Titles".to_owned(), "Words over the picture");
            titles.bars = film.titles.iter().map(|t| Bar::new(What::Bar(t.id), t.span, t.text.clone(), ink::TITLE, "Drag it to when it shows")).collect();
            out.push(titles);
        }
        out
    }

    fn track<'a>(&mut self, line: &'a Lines, start: f64) -> Track<'a> {
        let clips = line
            .bars
            .iter()
            .map(|bar| Clip {
                id: self.numbers.of(bar.what),
                from: (bar.from - start) as f32,
                to: (bar.to - start) as f32,
                name: &bar.name,
                note: &bar.note,
                does: bar.does,
                colour: bar.colour,
                moves: bar.moves,
                trims: bar.trims,
                picture: bar.picture,
                wave: bar.wave.as_ref().map(|(over, columns)| Wave { over: over.map(|at| (at - start) as f32), columns, picture: None }),
                faint: bar.faint,
                ..Clip::default()
            })
            .collect();
        Track { id: self.numbers.of(line.what), depth: line.depth, icon: Some(line.icon), name: &line.name, does: line.does, note: &line.note, folds: line.folds, high: line.high, clips, ..Track::default() }
    }

    fn hit(&mut self, ui: &Ui, cx: &mut Cx<'_, '_>, shared: &mut Shared, start: f64, hit: Hit) {
        let app = &mut *cx.app;
        let Some(film) = app.film.desk.as_ref().map(Desk::film) else { return };
        let time = |at: f32| f64::from(at) + start;
        match hit {
            Hit::Head { at, .. } => act(app, &Act::Go { at: f64::from(at) }),
            Hit::Picked => self.pick(app),
            Hit::Moved { clips, .. } => {
                let mut edits: Vec<Edit> = clips.iter().filter_map(|(id, from)| moved(film, self.numbers.what(*id)?, time(*from), None)).collect();
                match edits.len() {
                    0 => {}
                    1 => shared.drags(app, &edits.remove(0)),
                    _ => shared.drags(app, &Edit::All { edits }),
                }
            }
            Hit::Trimmed { clip, from, to, .. } => {
                let (from, to) = (time(from), time(to));
                let change = match self.numbers.what(clip) {
                    Some(What::Bar(id)) if film.shots.iter().any(|s| s.id == id) => shot_trimmed(film, id, from, to),
                    Some(what) => moved(film, what, from, Some(to)),
                    None => None,
                };
                if let Some(change) = change {
                    shared.drags(app, &change);
                }
            }
            Hit::Folded(track) => {
                if let Some(What::Person(id)) = self.numbers.what(track)
                    && !self.shut.remove(&id)
                {
                    self.shut.insert(id);
                }
            }
            Hit::AddKey { track, at, .. } => {
                if let Some(What::Says(person)) = self.numbers.what(track) {
                    edit(app, &Edit::AddLine { person, at: time(at) }, None);
                }
            }
            Hit::Menu { on, at, anchor } => {
                let what = match on {
                    Some(Item::Clip(id) | Item::Track(id)) => self.numbers.what(id),
                    _ => None,
                };
                self.menu = (what, time(at));
                menu::open_at(ui, MENU, anchor);
            }
            Hit::Play => act(app, &Act::Play { on: None }),
            Hit::Delete => self.remove(app),
            Hit::Dropped { what: Carried { what: Cargo::Entry { key, .. }, .. }, track, at } => {
                let music = track.and_then(|t| self.numbers.what(t)) == Some(What::Music);
                shared.sound(app, super::lists::game(key), if music { Goes::Music } else { Goes::Sound(time(at)) });
            }
            _ => {}
        }
    }

    /// What is picked here is what the panes are about.
    fn pick(&mut self, app: &mut App) {
        let what = self.span.picked.iter().next().and_then(|item| match item {
            Item::Clip(id) | Item::Track(id) => self.numbers.what(*id),
            Item::Key(_) => None,
        });
        let id = match what {
            Some(What::Person(id) | What::Says(id) | What::Doing(id, _) | What::Action(id, _) | What::Bar(id)) => Some(id),
            // A word is of its line; its track is of who says it.
            Some(What::Word(id, _)) => Some(id),
            _ => None,
        };
        // Bars of several things stay picked here whatever the panes show.
        self.picked = id;
        act(app, &Act::Pick { id });
    }

    /// Take every bar that is picked out, as one step.
    fn remove(&mut self, app: &mut App) {
        let mut edits: Vec<Edit> = Vec::new();
        let mut actions: Vec<(Id, usize)> = Vec::new();
        for item in &self.span.picked {
            let (Item::Clip(id) | Item::Track(id)) = item else { continue };
            match self.numbers.what(*id) {
                Some(What::Bar(id) | What::Person(id)) => edits.push(Edit::Remove { id }),
                Some(What::Action(person, n)) => actions.push((person, n)),
                _ => {}
            }
        }
        // The last first, so the places of the others stay as they are.
        actions.sort_unstable_by(|a, b| b.cmp(a));
        edits.extend(actions.into_iter().map(|(person, n)| Edit::RemoveAction { person, n }));
        match edits.len() {
            0 => app.film.said = Some(Err("Pick a bar first".to_owned())),
            1 => edit(app, &edits.remove(0), None),
            _ => edit(app, &Edit::All { edits }, None),
        }
        self.span.picked.clear();
    }

    fn rows(&mut self, ui: &Ui, app: &mut App) {
        let (what, at) = self.menu;
        let person = match what {
            Some(What::Person(id) | What::Says(id) | What::Doing(id, _) | What::Action(id, _)) => Some(id),
            _ => app.film.desk.as_ref().and_then(|d| d.person()).map(|p| p.id),
        };
        let off = person.is_none().then_some("Put somebody in the film first");
        if MenuRow::new("film-menu-line", "Add a line here").icon(Icon::Chat).does("Something for him to say, from here on").off(off).show(ui)
            && let Some(person) = person
        {
            edit(app, &Edit::AddLine { person, at }, None);
        }
        if MenuRow::new("film-menu-title", "Add a title here").icon(Icon::Text).does("Words over the picture, from here on").show(ui) {
            edit(app, &Edit::AddTitle { text: "Title".to_owned(), at }, None);
        }
        if MenuRow::new("film-menu-cut", "Cut the shot here").icon(Icon::Slice).does("Makes two shots of it").show(ui) {
            edit(app, &Edit::CutHere { at }, None);
        }
        menu::rule(ui);
        let off = (!matches!(what, Some(What::Bar(_) | What::Action(..)))).then_some("Open this menu on a bar to take it out");
        if MenuRow::new("film-menu-remove", "Take it out").icon(Icon::Delete).key(Bound::Panel("Take what is picked out of the film")).does("Undo brings it back").off(off).show(ui) {
            match what {
                Some(What::Bar(id)) => edit(app, &Edit::Remove { id }, None),
                Some(What::Action(person, n)) => edit(app, &Edit::RemoveAction { person, n }, None),
                _ => {}
            }
        }
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use short_film::{Backdrop, Starter};

    fn film() -> Film {
        let mut two = [crate::app::film::tests::person(), crate::app::film::tests::person()];
        two[1].name = "Grunt".to_owned();
        short_film::starting_film(Starter::TwoPeopleTalking, "soda", 10.0, Backdrop::NeonGrid, two.to_vec()).unwrap()
    }

    #[test]
    fn a_bar_keeps_its_number() {
        let mut numbers = Numbers::default();
        let first = numbers.of(What::Bar(7));
        assert_ne!(first, numbers.of(What::Action(7, 0)));
        assert_eq!((numbers.of(What::Bar(7)), numbers.what(first)), (first, Some(What::Bar(7))));
        assert_eq!(numbers.what(0), None);
    }

    #[test]
    fn a_shots_start_is_the_end_of_the_one_before() {
        let mut desk = Desk::new(film());
        desk.edit(&Edit::CutHere { at: 4.0 }, None).ok();
        let shots = laid(desk.film());
        let [.., before, last] = shots.as_slice() else { panic!("two shots at least: {shots:?}") };
        assert_eq!(shot_trimmed(desk.film(), last.id, last.from + 0.5, last.to), Some(Edit::ShotEnds { id: before.id, at: last.from + 0.5 }));
        assert_eq!(shot_trimmed(desk.film(), before.id, before.from, before.to - 0.5), Some(Edit::ShotEnds { id: before.id, at: before.to - 0.5 }));
        assert_eq!(shot_trimmed(desk.film(), shots[0].id, 1.0, shots[0].to), None, "the first starts with the film");
    }

    #[test]
    fn a_line_that_is_moved_stays_as_long() {
        let film = film();
        let line = film.lines.first().expect("each has a line");
        let Some(Edit::LineSpan { from, to, .. }) = moved(&film, What::Bar(line.id), 1.5, None) else { panic!("a line moves") };
        assert!((from, to - from - line.span.duration()) == (1.5, 0.0) || (to - from - line.span.duration()).abs() < 1e-9);
        assert_eq!(moved(&film, What::Word(line.id, 0), 1.0, None), None, "a word is only looked at");
    }
}
