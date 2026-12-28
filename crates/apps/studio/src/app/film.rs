//! Short films (docs/apps/studio/short-film.md): the film that is open, the
//! three things picked for a new one, what there is to put in it, its sounds
//! and its videos. What a press does to the film itself is a
//! [`film_desk::Edit`]; the rest is an [`Act`]. The pages and `film.*` both
//! come through [`App::film_act`] and [`App::film_edit`].
//!
//! In a browser the page is the same. What differs is where a film reads the
//! disc ([`scene`]), how its video is written (`film_render`) and that no voice
//! runs there ([`voice`]).

pub(crate) mod files;
pub mod found;
pub(crate) mod record;
#[cfg(feature = "native")]
pub(crate) mod scene;
#[cfg(not(feature = "native"))]
#[path = "film/scene_page.rs"]
pub(crate) mod scene;
pub(crate) mod sounds;
#[cfg(all(test, feature = "native"))]
pub(crate) mod tests;
pub(crate) mod video;
#[cfg(not(feature = "native"))]
mod video_page;
#[cfg(feature = "native")]
pub(crate) mod voice;
#[cfg(not(feature = "native"))]
#[path = "film/voice_page.rs"]
pub(crate) mod voice;

use film_desk::{Desk, Edit, Part, See, Thing};
use serde::{Deserialize, Serialize};
use short_film::{Backdrop, Camera, Film, Id, Person, Starter};

use super::App;
use super::shell::LinkPage;
pub use video::Make;

/// How fast it can play.
pub const SPEEDS: [f64; 5] = [0.1, 0.25, 0.5, 1.0, 2.0];
/// How long a new film can be, in seconds.
pub const LENGTHS: [f64; 2] = [1.0, 600.0];
/// Where the stage is looked at from until it is moved.
const FROM: Camera = Camera { position: [0.4, -2.6, 1.0], target: [0.0, 0.0, 0.4], roll: 0.0, fov: 38.0, focus: None, shake: None };

/// The names an [`Act`] has in a call. Any other `do` is an [`Edit`]'s.
pub const ACTS: [&str; 24] = [
    "open", "new", "draft", "start", "save", "part", "see", "go", "play", "loop", "speed", "snap", "pick", "listen", "quiet", "record", "stop_record", "say", "voice", "make", "render", "stop_render", "play_video",
    "show_video",
];

/// Something to do on the pages that is not a change to the film.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Act {
    /// A film that is kept, by its name.
    Open { name: String },
    /// Back to New short film.
    New {},
    /// Change what a new film starts from. What is left out stays.
    Draft { name: Option<String>, seconds: Option<f64>, backdrop: Option<Backdrop>, who: Option<Vec<String>>, what: Option<Starter> },
    /// Make the film that was picked.
    Start {},
    Save {},
    Part { part: Part },
    See { see: See },
    Go { at: f64 },
    /// Play, or stop: the other of the two when `on` is left out.
    Play { on: Option<bool> },
    Loop { on: bool },
    Speed { speed: f64 },
    Snap { on: bool },
    Pick { id: Option<Id> },
    /// Hear a sound of the game alone, by its path.
    Listen { sound: String },
    /// Hear nothing any more.
    Quiet {},
    /// Record a line. Only a press in the window starts it.
    Record { line: Id },
    StopRecord {},
    /// Say a line that is typed, with a voice that was taught here.
    Say { line: Id },
    /// The voice a person's typed lines have.
    Voice { person: Id, voice: String },
    /// How the video is made. What is left out stays.
    Make { set: video::MakeSet },
    Render {},
    StopRender {},
    /// Open a finished video, by its place in the list.
    PlayVideo { n: usize },
    ShowVideo { n: usize },
}

/// The three things picked for a new film.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Draft {
    pub name: String,
    pub seconds: f64,
    pub backdrop: Backdrop,
    /// Who is in it, in the order they stand, each as `film_desk::who`
    /// writes him: `bipd:path`, or `bipd:path#variant`.
    pub who: Vec<String>,
    pub what: Starter,
    /// Somebody chose who is in it.
    #[serde(skip)]
    pub chosen: bool,
}

impl Default for Draft {
    fn default() -> Self {
        Self { name: String::new(), seconds: 10.0, backdrop: Backdrop::NeonGrid, who: Vec::new(), what: Starter::TwoPeopleTalking, chosen: false }
    }
}

#[derive(Default)]
pub struct Bench {
    /// The film that is open. None shows New short film.
    pub desk: Option<Desk>,
    /// The name of its file.
    pub file: Option<String>,
    pub draft: Draft,
    /// The film the picks make, or why they make none, and what it is of.
    preview: Option<(Draft, usize, Result<Film, String>)>,
    pub said: Option<Result<String, String>>,
    pub found: found::Found,
    pub(crate) sounds: sounds::Sounds,
    pub(crate) recorder: Option<record::Recorder>,
    pub(crate) saying: Option<voice::Saying>,
    /// The voice picked for somebody's typed lines, by who he is
    /// (`film_desk::who`): Johnson's is not every marine's.
    pub(crate) voices: std::collections::BTreeMap<String, String>,
    pub make: Make,
    pub(crate) videos: video::Videos,
    /// Where the stage is looked at from.
    camera: Option<Camera>,
    /// The device the pictures and the video are drawn with. None without a
    /// window's.
    pub(crate) gpu: Option<gfx::GfxContext>,
    /// The open level, as a film that stands in it is drawn.
    #[cfg(not(feature = "native"))]
    pub(crate) level: scene::Level,
    run: u64,
    /// Goes up with every change to the film.
    pub(crate) rev: u64,
    /// The sound of the film is out from this time on.
    heard_from: Option<f64>,
}

impl Bench {
    /// The number for the edits of the next drag or word typed.
    pub fn next_run(&mut self) -> u64 {
        self.run += 1;
        self.run
    }

    pub fn camera(&self) -> Camera {
        self.camera.unwrap_or(FROM)
    }

    pub fn look_from(&mut self, camera: Camera) {
        self.camera = Some(camera);
    }

    /// The film is not in its file as it is.
    pub fn unsaved(&self) -> bool {
        self.desk.as_ref().is_some_and(|d| self.file.is_none() || d.dirty())
    }

    /// What the tab says.
    pub fn title(&self) -> String {
        match &self.desk {
            None => "New short film".to_owned(),
            Some(desk) => format!("{}.film", desk.film().name),
        }
    }

    /// What Undo and Redo have to take.
    pub(crate) fn can(&self) -> (bool, bool) {
        (self.steps(true).next().is_some(), self.steps(false).next().is_some())
    }

    pub(crate) fn steps(&self, undo: bool) -> impl Iterator<Item = &str> {
        self.desk.iter().flat_map(move |desk| desk.steps(undo))
    }

    fn open(&mut self) -> Result<&mut Desk, String> {
        self.desk.as_mut().ok_or_else(|| "Start a short film, or open one, first".to_owned())
    }
}

impl App {
    /// The page as it is, in front.
    pub(crate) fn film_show(&mut self) {
        if !self.film_in_front() {
            self.open_link_page(LinkPage::ShortFilm);
        }
    }

    /// The page to start a film on. One that is not saved stays in front.
    pub(crate) fn film_new(&mut self) {
        let _said = self.film_act(&Act::New {});
        self.film_show();
    }

    /// Do `act`. What came of it is in the status bar too.
    pub fn film_act(&mut self, act: &Act) -> Result<String, String> {
        let done = self.film_does(act);
        match &done {
            Ok(words) if words.is_empty() => self.film.said = None,
            said => self.film.said = Some(said.clone()),
        }
        done
    }

    /// Change the film, as one step of Undo. Edits of one `run` are a drag.
    pub fn film_edit(&mut self, edit: &Edit, run: Option<u64>) -> Result<String, String> {
        let done = self.film.open().and_then(|desk| desk.edit(edit, run));
        if done.is_ok() {
            self.film.rev += 1;
        }
        // The step is in Undo's list. Only why it did nothing is news.
        self.film.said = done.clone().err().map(Err);
        done
    }

    pub(crate) fn film_history(&mut self, undo: bool) {
        let bench = &mut self.film;
        let Some(desk) = &mut bench.desk else { return };
        let Some(name) = (if undo { desk.undo() } else { desk.redo() }) else { return };
        bench.rev += 1;
        bench.said = Some(Ok(format!("{}: {name}", if undo { "Undid" } else { "Redid" })));
    }

    fn film_does(&mut self, act: &Act) -> Result<String, String> {
        match act {
            Act::Open { name } => return self.film_open(name),
            Act::New {} => {
                self.film_put_away()?;
                self.film.draft = Draft::default();
            }
            Act::Draft { name, seconds, backdrop, who, what } => return self.film_draft(name.as_ref(), *seconds, backdrop.as_ref(), who.as_ref(), *what),
            Act::Start {} => return self.film_start(),
            Act::Save {} => return self.film_save(),
            Act::Part { part } => {
                let desk = self.film.open()?;
                desk.part = *part;
                // The page of cameras is about the picture they make.
                if *part == Part::Cameras && desk.see == See::Stage {
                    desk.see = See::Shot;
                }
                if desk.see == See::Face && *part != Part::Talk {
                    desk.see = See::Shot;
                }
            }
            Act::See { see } => {
                let desk = self.film.open()?;
                if *see == See::Face && desk.person().is_none() {
                    return Err("Nobody is in the film yet".to_owned());
                }
                desk.see = *see;
            }
            Act::Go { at } => {
                if !at.is_finite() {
                    return Err("A time is a number of seconds".to_owned());
                }
                self.film.open()?.go(*at);
                self.film_heard();
            }
            Act::Play { on } => {
                let desk = self.film.open()?;
                if on.is_none_or(|on| on != desk.playing) {
                    desk.toggle();
                }
                self.film_heard();
            }
            Act::Loop { on } => self.film.open()?.looping = *on,
            Act::Speed { speed } => {
                if !(0.05..=4.0).contains(speed) {
                    return Err("It plays at 0.05 to 4 times its speed".to_owned());
                }
                self.film.open()?.speed = *speed;
                self.film_heard();
            }
            Act::Snap { on } => self.film.open()?.snap = *on,
            Act::Pick { id } => self.film.open()?.pick(*id)?,
            Act::Listen { sound } => return self.film_listen(sound),
            Act::Quiet {} => drop(self.sound_stop()),
            Act::Record { .. } => return Err("Only a person turns the microphone on: press Record it on the Talk page".to_owned()),
            Act::StopRecord {} => return self.film_stop_record(),
            Act::Say { line } => return self.film_say(*line),
            Act::Voice { person, voice } => {
                if let Some(why) = self.film_voice_off(voice) {
                    return Err(why);
                }
                let film = self.film.open()?.film();
                let who = film.people.iter().find(|p| p.id == *person).map(film_desk::who::of).ok_or("That person is not in the film")?;
                self.film.voices.insert(who, voice.clone());
            }
            Act::Make { set } => self.film.make = self.film.make.with(set)?,
            Act::Render {} => return self.film_render(),
            Act::StopRender {} => return self.film.videos.stop(),
            Act::PlayVideo { n } => return self.film_video_play(*n),
            Act::ShowVideo { n } => return self.film_video_show(*n),
        }
        Ok(String::new())
    }

    /// Close the film that is open, when nothing of it would be lost.
    fn film_put_away(&mut self) -> Result<(), String> {
        if self.film.unsaved() {
            return Err(format!("Save {} first: it has changes that are not in its file", self.film.title()));
        }
        self.sound_stop();
        self.film.recorder = None;
        self.film_stop_saying();
        (self.film.desk, self.film.file, self.film.camera, self.film.heard_from) = (None, None, None, None);
        Ok(())
    }

    fn film_draft(&mut self, name: Option<&String>, seconds: Option<f64>, backdrop: Option<&Backdrop>, who: Option<&Vec<String>>, what: Option<Starter>) -> Result<String, String> {
        if let Some(seconds) = seconds
            && !(LENGTHS[0]..=LENGTHS[1]).contains(&seconds)
        {
            return Err(format!("A film is {} to {} seconds long", LENGTHS[0], LENGTHS[1]));
        }
        if let Some(who) = who {
            let found = self.film_found();
            if let Some(gone) = who.iter().find(|who| found.person(who).is_none()) {
                return Err(if found.reading() { format!("{gone} is not in the levels read so far") } else { format!("{} {gone}", found::NOT_IN) });
            }
        }
        let draft = &mut self.film.draft;
        if let Some(name) = name {
            draft.name.clone_from(name);
        }
        if let Some(backdrop) = backdrop {
            draft.backdrop = backdrop.clone();
        }
        if let Some(who) = who {
            (draft.who, draft.chosen) = (who.clone(), true);
        }
        draft.seconds = seconds.unwrap_or(draft.seconds);
        draft.what = what.unwrap_or(draft.what);
        Ok(String::new())
    }

    /// Two people to begin with, as soon as the levels read have them. When
    /// somebody stands in for one of them the status bar says so.
    fn film_first_two(&mut self) {
        if self.film.draft.chosen {
            return;
        }
        let (picks, stands_in) = self.film_found().first_two();
        if self.film.draft.who == picks {
            return;
        }
        self.film.draft.who = picks;
        if let Some(said) = stands_in {
            self.film.said = Some(Ok(said));
        }
    }

    /// The film the picks make, or why they make none.
    pub(crate) fn film_preview(&mut self) -> Result<&Film, String> {
        self.film_first_two();
        // Another level read may have the usual look of somebody picked.
        let known = self.film_found().read[0];
        let draft = &self.film.draft;
        if self.film.preview.as_ref().is_none_or(|(of, levels, _)| of != draft || *levels != known) {
            let made = self.film_of(draft);
            self.film.preview = Some((self.film.draft.clone(), known, made));
        }
        let (_, _, made) = self.film.preview.as_ref().expect("made above");
        made.as_ref().map_err(Clone::clone)
    }

    fn film_of(&self, draft: &Draft) -> Result<Film, String> {
        let found = &self.film.found;
        let cast: Vec<Person> = draft.who.iter().filter_map(|who| found.person(who)).map(|b| b.cast().person(0, short_film::Place::default())).collect();
        // Whoever is missing may be in a level still to be read.
        if found.reading() && !draft.chosen && cast.len() < 2 && draft.what != Starter::Nothing {
            return Err("Reading who is on the disc".to_owned());
        }
        if cast.is_empty() && draft.what != Starter::Nothing {
            return Err("Pick someone to be in it".to_owned());
        }
        let name = if draft.name.trim().is_empty() { "film" } else { draft.name.trim() };
        short_film::starting_film(draft.what, name, draft.seconds, draft.backdrop.clone(), cast)
    }

    fn film_start(&mut self) -> Result<String, String> {
        let name = files::name_of(&self.film.draft.name)?;
        self.film_put_away()?;
        if self.film_names().iter().any(|n| n.eq_ignore_ascii_case(&name)) {
            return Err(format!("There is a film called {name} already. Give this one another name, or open that one"));
        }
        let film = self.film_preview()?.clone();
        self.film.desk = Some(Desk::new(film));
        self.film.rev += 1;
        self.film_save()?;
        self.film.draft = Draft::default();
        Ok(format!("{name} is started"))
    }

    /// Whether a new film can be started, or why not.
    pub(crate) fn film_start_off(&mut self) -> Option<String> {
        files::name_of(&self.film.draft.name).err().or_else(|| self.film_preview().err())
    }

    /// Once a frame, whatever page is in front.
    pub(crate) fn film_tick(&mut self, seconds: f64) {
        self.film.sounds.take();
        self.film_records();
        self.film_says();
        self.film_videos_tick();
        let front = self.film_in_front();
        let Some(desk) = &mut self.film.desk else { return };
        if !desk.playing {
            return;
        }
        if !front {
            desk.playing = false;
            self.film_heard();
            return;
        }
        crate::perf::keep_drawing("short film");
        let was = desk.head;
        desk.tick(seconds);
        let (round, stopped) = (desk.head < was, !desk.playing);
        if round || stopped {
            self.film_heard();
        }
    }

    /// The person, the prop or the like called `id`, in words.
    pub(crate) fn film_named(&self, id: Id) -> Option<String> {
        let desk = self.film.desk.as_ref()?;
        let film = desk.film();
        Some(match desk.thing(id)? {
            Thing::Person => film.people.iter().find(|t| t.id == id)?.name.clone(),
            Thing::Prop => film.props.iter().find(|t| t.id == id)?.name.clone(),
            Thing::Light => film.lights.iter().find(|t| t.id == id)?.name.clone(),
            Thing::Shot => film.shots.iter().find(|t| t.id == id)?.name.clone(),
            Thing::Line => film.lines.iter().find(|t| t.id == id)?.text.clone(),
            Thing::Title => film.titles.iter().find(|t| t.id == id)?.text.clone(),
            Thing::Sound | Thing::Music => {
                let cue = film.sounds.iter().chain(&film.music).find(|t| t.id == id)?;
                sounds::source_words(film, &cue.source)
            }
        })
    }
}
