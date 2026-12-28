//! What a press on the short film pages does to a film
//! (docs/tools/film-desk/film-desk.md). A press, a key and an agent's call
//! are each an [`Edit`]; [`Desk::edit`] turns it into one step of the film's
//! own history (`short_film::History`), or says in plain words why not. It
//! knows nothing of the window, the disc or files.

mod acting;
mod edit;
pub mod fly;
mod lanes;
pub mod moment;
mod shots;
#[cfg(test)]
mod tests;
pub mod who;
mod words;

use serde::{Deserialize, Serialize};
use short_film::{Film, History, Id, Line, Person, Shot};

pub use acting::{ARRIVE, WALK, spoken_for, stands};
pub use edit::{Cast, Edge, Edit, LineSet, ShotSet, Thing, changes, edges, handheld};
pub use lanes::{Lane, lane_of};
pub use shots::{Laid, laid};
pub use words::{doing_words, seconds_to_say, shot_words, spread};

/// The shortest shot, line or sound, in seconds.
pub const LEAST: f64 = 0.1;
/// How near a word a cut has to be to catch on it, in seconds.
pub const CATCH: f64 = 0.25;
/// The longest film, in seconds.
pub const LONGEST: f64 = 600.0;

/// The four parts of the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    #[default]
    Stage,
    Talk,
    Cameras,
    Video,
}

impl Part {
    pub const ALL: [Self; 4] = [Self::Stage, Self::Talk, Self::Cameras, Self::Video];

    /// Its name, and what it is for.
    pub const fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Stage => ("Stage", "Who is in it, where they stand and what they do"),
            Self::Talk => ("Talk", "What they say, their faces, the sounds and the music"),
            Self::Cameras => ("Cameras", "What the picture shows, one shot after another"),
            Self::Video => ("Make the video", "The film as an MP4 file"),
        }
    }
}

/// What the picture is taken from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum See {
    #[default]
    Stage,
    Shot,
    Both,
    Face,
}

/// A film that is open, and where the person is in it.
#[derive(Clone, Debug)]
pub struct Desk {
    history: History,
    saved: Film,
    /// The drag that the last step is of, and its name.
    drag: Option<(u64, String)>,
    /// The names of the steps that can be taken back, and of those that can
    /// be done again.
    steps: [Vec<String>; 2],
    pub part: Part,
    pub see: See,
    /// Seconds.
    pub head: f64,
    pub playing: bool,
    pub looping: bool,
    pub speed: f64,
    pub snap: bool,
    picked: Option<Id>,
}

impl Desk {
    pub fn new(film: Film) -> Self {
        let head = film.range.from;
        let picked = film.people.first().map(|p| p.id);
        Self {
            history: History::new(film.clone()),
            saved: film,
            drag: None,
            steps: Default::default(),
            part: Part::Stage,
            see: See::Stage,
            head,
            playing: false,
            looping: true,
            speed: 1.0,
            snap: true,
            picked,
        }
    }

    pub fn film(&self) -> &Film {
        self.history.film()
    }

    /// Seconds from its first picture to its last.
    pub fn length(&self) -> f64 {
        let range = self.film().range;
        range.to - range.from
    }

    pub fn dirty(&self) -> bool {
        *self.film() != self.saved
    }

    /// It is in its file as it is now.
    pub fn is_saved(&mut self) {
        self.saved = self.film().clone();
    }

    /// Do `edit` as one step. Edits of one `run` with one name are a drag:
    /// each takes the place of the one before it, so they carry where a
    /// thing is and not how far it went.
    pub fn edit(&mut self, edit: &Edit, run: Option<u64>) -> Result<String, String> {
        let name = edit.name();
        let key = run.map(|run| (run, edit.key()));
        let again = key.is_some() && key == self.drag;
        if again {
            self.history.undo();
            self.steps[0].pop();
        }
        let before = self.film().clone();
        let done = edit::command(self, edit).and_then(|(command, picks)| self.history.apply(&name, command).map(|()| picks));
        match done {
            Ok(picks) => {
                // A step that changes nothing is none, and the next edit of its
                // drag has none to take the place of.
                let changed = *self.film() != before;
                self.drag = key.filter(|_| changed);
                if changed {
                    self.steps[0].push(name.clone());
                    self.steps[1].clear();
                }
                if let Some(id) = picks {
                    self.picked = Some(id);
                }
                self.settle();
                Ok(name)
            }
            Err(why) => {
                if again {
                    self.history.redo();
                    self.steps[0].push(name);
                }
                Err(why)
            }
        }
    }

    /// Take the last step back. Answers what it was.
    pub fn undo(&mut self) -> Option<String> {
        self.drag = None;
        let was = self.history.undo().map(str::to_owned);
        self.stepped(0);
        self.settle();
        was
    }

    pub fn redo(&mut self) -> Option<String> {
        self.drag = None;
        let was = self.history.redo().map(str::to_owned);
        self.stepped(1);
        self.settle();
        was
    }

    fn stepped(&mut self, from: usize) {
        if let Some(name) = self.steps[from].pop() {
            self.steps[1 - from].push(name);
        }
    }

    /// The steps Undo takes back, or those Redo does again, the next first.
    pub fn steps(&self, undo: bool) -> impl Iterator<Item = &str> {
        self.steps[usize::from(!undo)].iter().rev().map(String::as_str)
    }

    /// Nothing is picked that is not there, and the playhead is in the film.
    fn settle(&mut self) {
        if self.picked.is_some_and(|id| self.thing(id).is_none()) {
            self.picked = None;
        }
        self.go(self.head);
    }

    pub fn go(&mut self, at: f64) {
        let range = self.film().range;
        self.head = at.clamp(range.from, range.to.max(range.from));
    }

    /// Play, or stop. At the end it starts again.
    pub fn toggle(&mut self) {
        self.playing = !self.playing;
        if self.playing && self.head >= self.film().range.to - 1e-3 {
            self.head = self.film().range.from;
        }
    }

    /// `seconds` went by.
    pub fn tick(&mut self, seconds: f64) {
        if !self.playing {
            return;
        }
        let range = self.film().range;
        let next = self.head + seconds * self.speed;
        if next < range.to {
            self.head = next;
        } else if self.looping && range.to > range.from {
            self.head = range.from + (next - range.from) % (range.to - range.from);
        } else {
            (self.head, self.playing) = (range.to, false);
        }
    }

    pub fn picked(&self) -> Option<Id> {
        self.picked
    }

    pub fn pick(&mut self, id: Option<Id>) -> Result<(), String> {
        if let Some(id) = id
            && self.thing(id).is_none()
        {
            return Err(format!("There is no {id} in the film"));
        }
        self.picked = id;
        Ok(())
    }

    /// What has the number `id`.
    pub fn thing(&self, id: Id) -> Option<Thing> {
        let film = self.film();
        let is = |yes: bool, thing| yes.then_some(thing);
        is(film.people.iter().any(|t| t.id == id), Thing::Person)
            .or_else(|| is(film.props.iter().any(|t| t.id == id), Thing::Prop))
            .or_else(|| is(film.lights.iter().any(|t| t.id == id), Thing::Light))
            .or_else(|| is(film.shots.iter().any(|t| t.id == id), Thing::Shot))
            .or_else(|| is(film.lines.iter().any(|t| t.id == id), Thing::Line))
            .or_else(|| is(film.sounds.iter().any(|t| t.id == id), Thing::Sound))
            .or_else(|| is(film.music.iter().any(|t| t.id == id), Thing::Music))
            .or_else(|| is(film.titles.iter().any(|t| t.id == id), Thing::Title))
    }

    /// The person the side pane is of: the one picked, the one whose line is
    /// picked, or the first.
    pub fn person(&self) -> Option<&Person> {
        let film = self.film();
        let whose = self.picked.map(|id| film.lines.iter().find(|l| l.id == id).map_or(id, |l| l.person));
        whose.and_then(|id| film.people.iter().find(|p| p.id == id)).or(film.people.first())
    }

    /// The line the side pane is of: the one picked, the one under the
    /// playhead of the person picked, or his first.
    pub fn line(&self) -> Option<&Line> {
        let film = self.film();
        if let Some(line) = film.lines.iter().find(|l| Some(l.id) == self.picked) {
            return Some(line);
        }
        let person = self.person()?.id;
        let his = || film.lines.iter().filter(move |l| l.person == person);
        his().find(|l| l.span.from <= self.head && self.head < l.span.to).or_else(|| his().next())
    }

    /// The shot the side pane is of: the one picked, or the one the playhead
    /// is in.
    pub fn shot(&self) -> Option<&Shot> {
        let film = self.film();
        film.shots.iter().find(|s| Some(s.id) == self.picked).or_else(|| shots::at(film, self.head))
    }

    /// The person who talks at `at`.
    pub fn talker(&self, at: f64) -> Option<&Person> {
        let film = self.film();
        let line = film.lines.iter().find(|l| l.span.from <= at && at < l.span.to)?;
        film.people.iter().find(|p| p.id == line.person)
    }
}
