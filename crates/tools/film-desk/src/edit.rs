//! Each thing a press can do to a film, and the command it is.

use serde::{Deserialize, Serialize};
use short_film::{
    Action, ActionKind, Animation, Arrival, AudioCue, AudioSource, Backdrop, Camera, CameraMove, Colour, Command, Fade, Face, Film, Focus, Hand, Id, Light, Line, Look, MouthKeys,
    Person, Place, Prop, Recording, Shake, Shot, ShotCamera, ShotChanges, Span, Suggestion, Target, Title, Vec3,
};

use crate::acting::{pace, spoken_for, stands, stretched, walk_seconds};
use crate::lanes::{Lane, clear, lay};
use crate::words::{seconds_to_say, shot_words, spread};
use crate::{CATCH, Desk, LEAST, LONGEST, shots};

/// How long the picture takes to come from black, or to go to it.
const FADE: f64 = 0.6;
/// A hand holding a camera as the pages' whole 100% has it.
const SHAKE: Shake = Shake { shift: 0.03, turn: 0.02, rate: 1.2, seed: 1 };
const TALLEST: f64 = 0.7;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Thing {
    Person,
    Prop,
    Light,
    Shot,
    Line,
    Sound,
    Music,
    Title,
}

/// Someone who can be in a film, as the disc has them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cast {
    pub name: String,
    pub model: String,
    pub map: Option<String>,
    pub variant: Option<String>,
    /// From the floor to the eyes, in world units.
    pub head_height: f64,
    pub idle: Option<Animation>,
    pub walk: Option<Animation>,
    pub dance: Option<Animation>,
}

/// The body and the look somebody has, also when the look is in the name of
/// the body as [`written`](crate::who::written).
fn who(model: &str, variant: Option<&String>) -> (String, Option<String>) {
    let (model, look) = crate::who::read(model);
    (model.to_owned(), variant.cloned().or_else(|| look.map(str::to_owned)))
}

impl Cast {
    pub fn person(&self, id: Id, place: Place) -> Person {
        let (model, variant) = who(&self.model, self.variant.as_ref());
        Person {
            id,
            name: self.name.clone(),
            model,
            map: self.map.clone(),
            variant,
            place,
            head_height: if self.head_height > 0.0 { self.head_height } else { TALLEST },
            idle: self.idle.clone(),
            walk: self.walk.clone(),
            dance: self.dance.clone(),
            nods: true,
            blinks: true,
            actions: Vec::new(),
        }
    }
}

/// How the film starts or ends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    #[default]
    Nothing,
    Black,
}

/// A change to a film. `do` is its name in a call. Times are seconds from
/// the start, places are world units, angles degrees.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    Name { name: String },
    Length { seconds: f64 },
    Backdrop { backdrop: Backdrop },
    Look { look: Look },
    BlackBars { on: bool },
    Subtitles { on: bool },
    CutsOnWords { on: bool },
    Starts { with: Edge },
    Ends { with: Edge },

    AddPerson { who: Cast, at: Option<Vec3> },
    AddProp { name: String, model: String, map: Option<String>, variant: Option<String>, at: Option<Vec3> },
    AddLight {},
    Rename { id: Id, name: String },
    Remove { id: Id },
    /// Where a person, a prop or a light stands from the start of the film.
    Put { id: Id, at: Vec3, facing: Option<f64> },
    Size { id: Id, scale: f64 },
    Light { id: Id, colour: Option<Colour>, strength: Option<f64>, reach: Option<f64> },

    Play { person: Id, animation: Animation, from: f64, to: f64 },
    /// Walk to a mark, from a time on.
    Walk { person: Id, to: Vec3, from: f64 },
    /// What they look at over a time: none is straight on.
    LooksAt { person: Id, target: Option<Target>, from: f64, to: f64 },
    HandOn { person: Id, hand: Hand, target: Option<Target>, from: f64, to: f64 },
    Hug { person: Id, other: Id, from: f64, to: f64 },
    Face { person: Id, face: Face, from: f64, to: f64 },
    /// Move or trim the bar of what a person does, by its place in the list.
    Action { person: Id, n: usize, from: f64, to: f64 },
    RemoveAction { person: Id, n: usize },
    Nods { person: Id, on: bool },
    Blinks { person: Id, on: bool },

    AddShot { kind: Suggestion, at: f64 },
    /// A shot from where a camera is now.
    ShootFrom { camera: Camera, at: f64 },
    /// Move a shot between two others.
    MoveShot { id: Id, from: f64 },
    /// Move the cut that ends a shot. The last one's is the film's end.
    ShotEnds { id: Id, at: f64 },
    /// Cut the shot in two.
    CutHere { at: f64 },
    CutForMe {},
    Shot { id: Id, set: ShotSet },
    /// The camera of a shot, moved by hand.
    Aim { id: Id, camera: Camera },

    AddLine { person: Id, at: f64 },
    Line { id: Id, set: LineSet },
    LineSpan { id: Id, from: f64, to: f64 },
    /// A line of the game, said by the person.
    LineSound { id: Id, source: AudioSource, seconds: f64, text: Option<String> },
    /// Say it with a take that was made.
    Take { id: Id, take: Id },
    RemoveTake { id: Id, take: Id },

    AddSound { source: AudioSource, at: f64, seconds: f64 },
    AddMusic { source: AudioSource, seconds: f64 },
    /// Move or trim a sound or music. `trims` starts it later in the sound,
    /// not only later in the film.
    Sound { id: Id, from: f64, to: f64, trims: bool },
    Loudness { id: Id, gain: f32 },

    AddTitle { text: String, at: f64 },
    Title { id: Id, text: Option<String>, from: Option<f64>, to: Option<f64> },
    /// Several of these as one step.
    All { edits: Vec<Edit> },

    /// Give a line a take: what was recorded or said by a taught voice. It
    /// holds sound, so it is never a call's.
    #[serde(skip)]
    AddTake { id: Id, recording: Recording, mouth: Option<MouthKeys>, words: Option<Vec<short_film::Word>> },
}

/// What a shot can be set to. What is left out stays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ShotSet {
    pub shows: Option<Id>,
    /// Degrees from the bottom of the picture to its top.
    pub lens: Option<f64>,
    /// 0 to 1.
    pub handheld: Option<f64>,
    /// Degrees.
    pub tilt: Option<f64>,
    pub moves: Option<CameraMove>,
    pub sharp_on: Option<Id>,
    /// 0 to 1.
    pub blur: Option<f64>,
    pub follows_talker: Option<bool>,
    /// Comes in through black, and not straight.
    pub through_black: Option<bool>,
}

/// What a line can be set to. What is left out stays.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LineSet {
    pub text: Option<String>,
    pub feel: Option<String>,
    pub gain: Option<f32>,
    pub subtitle: Option<bool>,
    pub lips: Option<bool>,
}

type Done = Result<(Command, Option<Id>), String>;

impl Edit {
    /// The names a call knows.
    pub const NAMES: [&'static str; 48] = [
        "name", "length", "backdrop", "look", "black_bars", "subtitles", "cuts_on_words", "starts", "ends", "add_person", "add_prop", "add_light", "rename", "remove", "put", "size", "light", "play", "walk",
        "looks_at", "hand_on", "hug", "face", "action", "remove_action", "nods", "blinks", "add_shot", "shoot_from", "move_shot", "shot_ends", "cut_here", "cut_for_me", "shot", "aim", "add_line", "line",
        "line_span", "line_sound", "take", "remove_take", "add_sound", "add_music", "sound", "loudness", "add_title", "title", "all",
    ];

    /// What Undo calls it.
    pub fn name(&self) -> String {
        match self {
            Self::Name { .. } => "Name the film",
            Self::Length { .. } => "Change the length",
            Self::Backdrop { .. } => "Change where it is",
            Self::Look { .. } => "Light it another way",
            Self::BlackBars { .. } => "Black bars",
            Self::Subtitles { .. } => "Subtitles",
            Self::CutsOnWords { .. } => "Cuts land on a word",
            Self::Starts { .. } => "How it starts",
            Self::Ends { .. } => "How it ends",
            Self::AddPerson { who, .. } => return format!("Add {}", who.name),
            Self::AddProp { name, .. } => return format!("Add {name}"),
            Self::AddLight {} => "Add a light",
            Self::Rename { .. } => "Rename",
            Self::Remove { .. } => "Remove",
            Self::Put { .. } => "Move",
            Self::Size { .. } => "Change the size",
            Self::Light { .. } => "Change a light",
            Self::Play { .. } => "Play an animation",
            Self::Walk { .. } => "Walk to a mark",
            Self::LooksAt { .. } => "Look at",
            Self::HandOn { .. } => "Hand on",
            Self::Hug { .. } => "Hug",
            Self::Face { .. } => "Change the face",
            Self::Action { .. } => "Move what he does",
            Self::RemoveAction { .. } => "Remove what he does",
            Self::Nods { .. } => "Nod while talking",
            Self::Blinks { .. } => "Blink",
            Self::AddShot { .. } | Self::ShootFrom { .. } => "Add a shot",
            Self::MoveShot { .. } => "Move a shot",
            Self::ShotEnds { .. } => "Move a cut",
            Self::CutHere { .. } => "Cut here",
            Self::CutForMe {} => "Cut it for me",
            Self::Shot { .. } => "Change a shot",
            Self::Aim { .. } => "Move the camera",
            Self::AddLine { .. } => "Add a line",
            Self::Line { .. } => "Change a line",
            Self::LineSpan { .. } => "Move a line",
            Self::LineSound { .. } => "Say it from the game",
            Self::Take { .. } => "Pick a take",
            Self::RemoveTake { .. } => "Remove a take",
            Self::AddSound { .. } => "Add a sound",
            Self::AddMusic { .. } => "Add music",
            Self::Sound { .. } => "Move a sound",
            Self::Loudness { .. } => "Loudness",
            Self::AddTitle { .. } => "Add a title",
            Self::Title { .. } => "Change a title",
            Self::All { edits } => return edits.first().map_or(String::new(), Self::name),
            Self::AddTake { .. } => "Add a take",
        }
        .to_owned()
    }

    /// Edits of one drag have one key: what is changed, and of which thing.
    pub(crate) fn key(&self) -> String {
        let id = match self {
            Self::Put { id, .. }
            | Self::Size { id, .. }
            | Self::Light { id, .. }
            | Self::MoveShot { id, .. }
            | Self::ShotEnds { id, .. }
            | Self::Shot { id, .. }
            | Self::Aim { id, .. }
            | Self::Line { id, .. }
            | Self::LineSpan { id, .. }
            | Self::Sound { id, .. }
            | Self::Loudness { id, .. }
            | Self::Title { id, .. }
            | Self::Rename { id, .. } => *id,
            Self::Action { person, n, .. } => return format!("{} {person} {n}", self.name()),
            _ => 0,
        };
        format!("{} {id}", self.name())
    }
}

fn person(film: &Film, id: Id) -> Result<Person, String> {
    film.people.iter().find(|p| p.id == id).cloned().ok_or_else(|| "That person is not in the film".to_owned())
}

fn line(film: &Film, id: Id) -> Result<Line, String> {
    film.lines.iter().find(|l| l.id == id).cloned().ok_or_else(|| "That line is not in the film".to_owned())
}

fn shot(film: &Film, id: Id) -> Result<Shot, String> {
    film.shots.iter().find(|s| s.id == id).cloned().ok_or_else(|| "That shot is not in the film".to_owned())
}

/// `from` to `to` inside the film, and never shorter than [`LEAST`].
fn within(film: &Film, from: f64, to: f64) -> Result<Span, String> {
    if !from.is_finite() || !to.is_finite() {
        return Err("A time is a number of seconds".to_owned());
    }
    let range = film.range;
    let from = from.clamp(range.from, (range.to - LEAST).max(range.from));
    Ok(Span { from, to: to.clamp(from + LEAST, range.to.max(from + LEAST)) })
}

/// Somewhere free on the floor: they stand in a row, side by side.
fn free(film: &Film) -> Vec3 {
    let taken = film.people.iter().map(|p| p.place.position).chain(film.props.iter().map(|p| p.place.position)).collect::<Vec<_>>();
    let clear = |at: &Vec3| taken.iter().all(|t| (t[0] - at[0]).hypot(t[1] - at[1]) > 0.35);
    let mut spots = (0..64).map(|n| {
        let out = f64::from((n + 1) / 2) * 0.4;
        [0.0, if n % 2 == 0 { out } else { -out }, 0.0]
    });
    spots.find(clear).unwrap_or([0.4, 0.0, 0.0])
}

/// A cut that catches on a word when cuts do.
fn caught(film: &Film, at: f64) -> f64 {
    if film.cuts_on_words { short_film::snap_to_word(film, at, CATCH).unwrap_or(at) } else { at }
}

/// A shot at `at`: in place of the one that starts there, or cut into the
/// one that is on.
fn shot_at(film: &Film, at: f64, name: String, camera: ShotCamera) -> Done {
    let range = film.range;
    let at = caught(film, at.clamp(range.from, (range.to - LEAST).max(range.from)));
    let here = film.shots.iter().find(|s| (s.at - at).abs() < LEAST);
    let id = here.map_or_else(|| film.next_id(), |s| s.id);
    let shot = Shot { id, name, at: here.map_or(at, |s| s.at), camera, comes_in: here.map_or(Arrival::Cut, |s| s.comes_in) };
    Ok((Command::PutShot(shot), Some(id)))
}

fn edge_fade(film: &Film, start: bool) -> Option<&Fade> {
    let range = film.range;
    film.fades.iter().find(|f| if start { f.from > f.to && (f.span.from - range.from).abs() < 1e-3 } else { f.to > f.from && (f.span.to - range.to).abs() < 1e-3 })
}

fn edge(film: &Film, start: bool, with: Edge) -> Done {
    let now = edge_fade(film, start);
    let range = film.range;
    let long = FADE.min((range.to - range.from) / 2.0);
    Ok((
        match (with, now) {
            (Edge::Nothing, Some(fade)) => Command::Remove(fade.id),
            (Edge::Black, None) => {
                let (span, from, to) =
                    if start { (Span { from: range.from, to: range.from + long }, 1.0, 0.0) } else { (Span { from: range.to - long, to: range.to }, 0.0, 1.0) };
                Command::PutFade(Fade { id: film.next_id(), span, colour: [0.0; 3], from, to })
            }
            _ => Command::Batch(Vec::new()),
        },
        None,
    ))
}

/// `film` `seconds` long: what is at its end stays at its end.
fn length(film: &Film, seconds: f64) -> Result<Command, String> {
    if !(1.0..=LONGEST).contains(&seconds) {
        return Err(format!("A film is between 1 and {LONGEST:.0} seconds long"));
    }
    let was = film.range.to;
    let to = film.range.from + seconds;
    let mut all = vec![Command::Range(Span { from: film.range.from, to })];
    if let Some(fade) = edge_fade(film, false) {
        let long = (fade.span.to - fade.span.from).min(seconds / 2.0);
        all.push(Command::PutFade(Fade { span: Span { from: to - long, to }, ..fade.clone() }));
    }
    for music in film.music.iter().filter(|m| (m.span.to - was).abs() < 1e-3 && m.span.from < to - LEAST) {
        all.push(Command::PutMusic(AudioCue { span: Span { from: music.span.from, to }, ..music.clone() }));
    }
    Ok(Command::Batch(all))
}

/// Turn the lines' faces with them when a line moves.
fn faces_follow(film: &Film, line: &Line, to: Span) -> Option<Command> {
    let mut person = person(film, line.person).ok()?;
    let mut moved = false;
    for action in &mut person.actions {
        if matches!(action.what, ActionKind::Face { .. }) && action.span == line.span {
            (action.span, moved) = (to, true);
        }
    }
    moved.then_some(Command::PutPerson(person))
}

fn put_line(film: &Film, was: &Line, next: Line) -> Done {
    let id = next.id;
    let faces = if was.span == next.span { None } else { faces_follow(film, was, next.span) };
    Ok((Command::Batch(faces.into_iter().chain([Command::PutLine(next)]).collect()), Some(id)))
}

fn spoken(film: &Film, id: Id, seconds: f64, text: &str, change: impl FnOnce(&mut Line)) -> Done {
    let was = line(film, id)?;
    let mut next = was.clone();
    let seconds = seconds.max(LEAST);
    next.span.to = next.span.from + seconds;
    next.text = text.to_owned();
    next.words = spread(text, seconds);
    next.mouth = None;
    change(&mut next);
    put_line(film, &was, next)
}

/// Do `what` to a person, and have his walks reach their marks.
fn acts(film: &Film, id: Id, what: impl FnOnce(&mut Person) -> Result<(), String>) -> Done {
    let mut person = person(film, id)?;
    what(&mut person)?;
    pace(&mut person);
    Ok((Command::PutPerson(person), Some(id)))
}

fn target_ok(film: &Film, own: Id, target: &Target) -> Result<(), String> {
    match target {
        Target::Person { id, .. } if *id == own => Err("Pick somebody else: that is himself".to_owned()),
        Target::Person { id, .. } => person(film, *id).map(|_| ()),
        Target::Prop { id, .. } if !film.props.iter().any(|p| p.id == *id) => Err("That prop is not in the film".to_owned()),
        _ => Ok(()),
    }
}

/// What `set` makes of a shot. One that is framed for a person stays so, in
/// every shape of the video.
fn set_shot(film: &Film, id: Id, set: &ShotSet) -> Result<Shot, String> {
    let mut shot = shot(film, id)?;
    let now = short_film::evaluate(film, shot.at, short_film::Shape::Wide.size()).camera;
    let shake = |amount: f64, was: Option<Shake>| {
        let own = was.unwrap_or(Shake { seed: id as u32, ..SHAKE });
        let amount = amount.clamp(0.0, 1.0);
        (amount > 0.0).then_some(Shake { shift: SHAKE.shift * amount, turn: SHAKE.turn * amount, ..own })
    };
    let focus = |was: Option<Focus>| {
        if set.sharp_on.is_none() && set.blur.is_none() && set.follows_talker.is_none() {
            return was;
        }
        let own = was.or(now.focus).unwrap_or(Focus { distance: 2.0, blur: 0.0, on: None, follows_talker: false });
        let follows_talker = set.follows_talker.unwrap_or(if set.sharp_on.is_some() { false } else { own.follows_talker });
        Some(Focus { on: set.sharp_on.or(own.on), blur: set.blur.unwrap_or(own.blur).clamp(0.0, 1.0), follows_talker, ..own })
    };
    if let Some(black) = set.through_black {
        shot.comes_in = if black { Arrival::ThroughBlack { seconds: 0.4 } } else { Arrival::Cut };
    }
    match &mut shot.camera {
        ShotCamera::Suggested { kind, subject, other, changes } => {
            if let Some(shows) = set.shows {
                person(film, shows)?;
                if *other == Some(shows) {
                    *other = *subject;
                }
                *subject = Some(shows);
                shot.name = shot_words(*kind, film, *other);
            }
            changes.fov = set.lens.or(changes.fov);
            changes.roll = set.tilt.map(f64::to_radians).or(changes.roll);
            changes.moves = set.moves.or(changes.moves);
            changes.focus = focus(changes.focus);
            if let Some(amount) = set.handheld {
                changes.shake = shake(amount, changes.shake).or(Some(Shake { shift: 0.0, turn: 0.0, ..SHAKE }));
            }
        }
        ShotCamera::Manual { camera, push } => {
            if let Some(shows) = set.shows {
                let who = person(film, shows)?;
                let mut to = stands(&who, shot.at);
                to[2] += who.head_height;
                camera.target = to;
            }
            camera.fov = set.lens.unwrap_or(camera.fov);
            camera.roll = set.tilt.map_or(camera.roll, f64::to_radians);
            camera.focus = focus(camera.focus);
            if let Some(amount) = set.handheld {
                camera.shake = shake(amount, camera.shake);
            }
            if let Some(moves) = set.moves {
                let by = match moves {
                    CameraMove::Still => 0.0,
                    CameraMove::Closer => 0.3,
                    CameraMove::Away => -0.3,
                };
                let long = shots::laid(film).iter().find(|s| s.id == id).map_or(1.0, shots::Laid::seconds).max(LEAST);
                let position = std::array::from_fn(|n| camera.position[n] + (camera.target[n] - camera.position[n]) * by);
                *push = (by != 0.0).then_some(short_film::Push { position, target: camera.target, seconds: long });
            }
        }
    }
    Ok(shot)
}

/// The command `edit` is, and what is picked after it.
#[allow(clippy::too_many_lines)]
pub(crate) fn command(desk: &Desk, edit: &Edit) -> Done {
    let film = desk.film();
    let new = film.next_id();
    Ok(match edit {
        Edit::Name { name } => (Command::Name(name.trim().to_owned()), None),
        Edit::Length { seconds } => (length(film, *seconds)?, None),
        Edit::Backdrop { backdrop } => (Command::Backdrop(backdrop.clone()), None),
        Edit::Look { look } => (Command::SetLook(*look), None),
        Edit::BlackBars { on } => (Command::BlackBars(*on), None),
        Edit::Subtitles { on } => (Command::Subtitles(*on), None),
        Edit::CutsOnWords { on } => (Command::CutsOnWords(*on), None),
        Edit::Starts { with } => return edge(film, true, *with),
        Edit::Ends { with } => return edge(film, false, *with),

        Edit::AddPerson { who, at } => (Command::PutPerson(who.person(new, Place { position: at.unwrap_or_else(|| free(film)), facing: 0.0 })), Some(new)),
        Edit::AddProp { name, model, map, variant, at } => {
            let place = Place { position: at.unwrap_or_else(|| free(film)), facing: 0.0 };
            let (model, variant) = who(model, variant.as_ref());
            (Command::PutProp(Prop { id: new, name: name.clone(), model, map: map.clone(), variant, place, scale: 1.0 }), Some(new))
        }
        Edit::AddLight {} => {
            let name = format!("Light {}", film.lights.len() + 1);
            (Command::PutLight(Light { id: new, name, position: [1.5, 0.0, 1.5], colour: [1.0; 3], strength: 0.6, reach: 6.0 }), Some(new))
        }
        Edit::Rename { id, name } => {
            let name = name.trim().to_owned();
            if name.is_empty() {
                return Err("Give it a name".to_owned());
            }
            let put = film.people.iter().find(|t| t.id == *id).map(|t| Command::PutPerson(Person { name: name.clone(), ..t.clone() }));
            let put = put.or_else(|| film.props.iter().find(|t| t.id == *id).map(|t| Command::PutProp(Prop { name: name.clone(), ..t.clone() })));
            let put = put.or_else(|| film.lights.iter().find(|t| t.id == *id).map(|t| Command::PutLight(Light { name: name.clone(), ..t.clone() })));
            let put = put.or_else(|| film.shots.iter().find(|t| t.id == *id).map(|t| Command::PutShot(Shot { name: name.clone(), ..t.clone() })));
            (put.ok_or("Only a person, a prop, a light or a shot has a name")?, Some(*id))
        }
        Edit::Remove { id } => match desk.thing(*id) {
            None => return Err("Pick something to remove first".to_owned()),
            // What was recorded for a line goes with it.
            Some(Thing::Line) => {
                let takes = line(film, *id)?.takes.into_iter().filter(|t| film.recordings.iter().any(|r| r.id == *t));
                (Command::Batch(std::iter::once(*id).chain(takes).map(Command::Remove).collect()), None)
            }
            Some(Thing::Shot) if film.shots.len() == 1 => return Err("A film has one shot at least".to_owned()),
            Some(Thing::Shot) => {
                // The first one's time goes to the one after it.
                let first = shots::laid(film)[0].clone();
                let next = shots::laid(film).get(1).map(|s| s.id);
                let mut all = vec![Command::Remove(*id)];
                if first.id == *id
                    && let Some(next) = next
                {
                    all.push(Command::PutShot(Shot { at: first.from, ..shot(film, next)? }));
                }
                (Command::Batch(all), None)
            }
            Some(_) => (Command::Remove(*id), None),
        },
        Edit::Put { id, at, facing } => {
            let facing = facing.map(f64::to_radians);
            if film.people.iter().any(|p| p.id == *id) {
                return acts(film, *id, |p| {
                    p.place = Place { position: *at, facing: facing.unwrap_or(p.place.facing) };
                    Ok(())
                });
            }
            if let Some(prop) = film.props.iter().find(|p| p.id == *id) {
                let place = Place { position: *at, facing: facing.unwrap_or(prop.place.facing) };
                return Ok((Command::PutProp(Prop { place, ..prop.clone() }), Some(*id)));
            }
            let light = film.lights.iter().find(|l| l.id == *id).ok_or("Pick a person, a prop or a light to move")?;
            (Command::PutLight(Light { position: *at, ..light.clone() }), Some(*id))
        }
        Edit::Size { id, scale } => {
            let prop = film.props.iter().find(|p| p.id == *id).ok_or("Only a prop has a size of its own")?;
            (Command::PutProp(Prop { scale: *scale, ..prop.clone() }), Some(*id))
        }
        Edit::Light { id, colour, strength, reach } => {
            let light = film.lights.iter().find(|l| l.id == *id).ok_or("That light is not in the film")?;
            let light = Light { colour: colour.unwrap_or(light.colour), strength: strength.unwrap_or(light.strength), reach: reach.unwrap_or(light.reach), ..light.clone() };
            (Command::PutLight(light), None)
        }

        Edit::Play { person, animation, from, to } => {
            let span = within(film, *from, *to)?;
            let what = ActionKind::Play { animation: animation.clone(), speed: 1.0 };
            return acts(film, *person, |p| {
                lay(&mut p.actions, Action { span, what });
                Ok(())
            });
        }
        Edit::Walk { person: id, to, from } => {
            let who = person(film, *id)?;
            let from = from.clamp(film.range.from, film.range.to - crate::ARRIVE);
            // A mark that is set again at the same time is the same walk.
            let mut rest = who.clone();
            rest.actions.retain(|a| !(matches!(a.what, ActionKind::Walk { .. }) && (a.span.from - from).abs() < 1e-6));
            let long = walk_seconds(stands(&rest, from), *to);
            let span = within(film, from, from + long)?;
            return acts(film, *id, |p| {
                p.actions = rest.actions;
                lay(&mut p.actions, Action { span, what: ActionKind::Walk { mark: *to, speed: crate::WALK } });
                Ok(())
            });
        }
        Edit::LooksAt { person, target, from, to } => {
            let span = within(film, *from, *to)?;
            if let Some(target) = target {
                target_ok(film, *person, target)?;
            }
            return acts(film, *person, |p| {
                clear(&mut p.actions, Lane::Head, span);
                if let Some(target) = target.clone() {
                    lay(&mut p.actions, Action { span, what: ActionKind::Look { target } });
                }
                Ok(())
            });
        }
        Edit::HandOn { person, hand, target, from, to } => {
            let span = within(film, *from, *to)?;
            if let Some(target) = target {
                target_ok(film, *person, target)?;
            }
            let lane = if *hand == Hand::Left { Lane::LeftHand } else { Lane::RightHand };
            return acts(film, *person, |p| {
                clear(&mut p.actions, lane, span);
                if let Some(target) = target.clone() {
                    lay(&mut p.actions, Action { span, what: ActionKind::Reach { hand: *hand, target } });
                }
                Ok(())
            });
        }
        Edit::Hug { person, other, from, to } => {
            let span = within(film, *from, *to)?;
            target_ok(film, *person, &Target::Person { id: *other, offset: [0.0; 3] })?;
            return acts(film, *person, |p| {
                lay(&mut p.actions, Action { span, what: ActionKind::Hug { person: *other } });
                Ok(())
            });
        }
        Edit::Face { person, face, from, to } => {
            let span = within(film, *from, *to)?;
            return acts(film, *person, |p| {
                lay(&mut p.actions, Action { span, what: ActionKind::Face { face: *face } });
                Ok(())
            })
            .map(|(command, _)| (command, None));
        }
        Edit::Action { person, n, from, to } => {
            let span = within(film, *from, *to)?;
            return acts(film, *person, |p| {
                if *n >= p.actions.len() {
                    return Err("He does nothing there any more".to_owned());
                }
                let mut action = p.actions.remove(*n);
                action.span = span;
                lay(&mut p.actions, action);
                Ok(())
            });
        }
        Edit::RemoveAction { person, n } => {
            return acts(film, *person, |p| {
                if *n >= p.actions.len() {
                    return Err("He does nothing there any more".to_owned());
                }
                p.actions.remove(*n);
                Ok(())
            });
        }
        Edit::Nods { person, on } => return acts(film, *person, |p| Ok(p.nods = *on)).map(|(c, _)| (c, None)),
        Edit::Blinks { person, on } => return acts(film, *person, |p| Ok(p.blinks = *on)).map(|(c, _)| (c, None)),

        Edit::AddShot { kind, at } => {
            let shot = short_film::suggested_shots(film, *at).into_iter().find(|s| matches!(&s.camera, ShotCamera::Suggested { kind: k, .. } if k == kind));
            let shot = shot.ok_or("Put somebody in the film first: a shot needs someone to show")?;
            let other = if let ShotCamera::Suggested { other, .. } = &shot.camera { *other } else { None };
            return shot_at(film, *at, shot_words(*kind, film, other), shot.camera);
        }
        Edit::ShootFrom { camera, at } => return shot_at(film, *at, "By hand".to_owned(), ShotCamera::Manual { camera: *camera, push: None }),
        Edit::MoveShot { id, from } => (Command::ReplaceShots(shots::moved(film, *id, *from)?), Some(*id)),
        Edit::ShotEnds { id, at } => {
            let (cut, [least, most]) = shots::end_of(film, *id)?;
            let command = match cut {
                None => length(film, at.max(least) - film.range.from)?,
                Some(next) => {
                    let at = at.clamp(least, most);
                    let snapped = caught(film, at);
                    let at = if (least..=most).contains(&snapped) { snapped } else { at };
                    Command::PutShot(Shot { at, ..shot(film, next)? })
                }
            };
            (command, Some(*id))
        }
        Edit::CutHere { at } => {
            let at = caught(film, *at);
            let now = shots::at(film, at).ok_or("There is no shot to cut there")?;
            if (now.at - at).abs() < LEAST || film.range.to - at < LEAST {
                return Err("There is a cut there already".to_owned());
            }
            (Command::PutShot(Shot { id: new, at, comes_in: Arrival::Cut, ..now.clone() }), Some(new))
        }
        Edit::CutForMe {} => (Command::CutForMe, None),
        Edit::Shot { id, set } => (Command::PutShot(set_shot(film, *id, set)?), Some(*id)),
        Edit::Aim { id, camera } => {
            let shot = shot(film, *id)?;
            (Command::PutShot(Shot { camera: ShotCamera::Manual { camera: *camera, push: None }, ..shot }), Some(*id))
        }

        Edit::AddLine { person: id, at } => {
            person(film, *id)?;
            let long = seconds_to_say("");
            let from = spoken_for(film, *at, long);
            if from + long > film.range.to + 1e-6 {
                return Err("Nobody is quiet for long enough after the playhead. Make the film longer, or move a line".to_owned());
            }
            let line = Line {
                id: new,
                person: *id,
                span: within(film, from, from + long)?,
                text: String::new(),
                words: Vec::new(),
                mouth: None,
                audio: None,
                takes: Vec::new(),
                subtitle: true,
                lips: true,
                feel: String::new(),
                gain: 1.0,
            };
            (Command::PutLine(line), Some(new))
        }
        Edit::Line { id, set } => {
            let was = line(film, *id)?;
            let mut next = was.clone();
            if let Some(text) = &set.text
                && *text != was.text
            {
                // A sound that is there keeps the time it takes.
                let long = if was.audio.is_some() { was.span.to - was.span.from } else { seconds_to_say(text) };
                next.span.to = next.span.from + long;
                next.words = spread(text, long);
                next.text.clone_from(text);
            }
            next.feel = set.feel.clone().unwrap_or(next.feel);
            next.gain = set.gain.unwrap_or(next.gain);
            next.subtitle = set.subtitle.unwrap_or(next.subtitle);
            next.lips = set.lips.unwrap_or(next.lips);
            return put_line(film, &was, next);
        }
        Edit::LineSpan { id, from, to } => {
            let was = line(film, *id)?;
            let long = was.span.to - was.span.from;
            // What was said takes as long as it takes: it moves, and its
            // ends do not.
            let span = if was.audio.is_some() {
                let from = from.clamp(film.range.from, (film.range.to - LEAST).max(film.range.from));
                Span { from, to: from + long }
            } else {
                within(film, *from, *to)?
            };
            return put_line(film, &was, stretched(&was, span));
        }
        Edit::LineSound { id, source, seconds, text } => {
            let text = match text {
                Some(text) => text.clone(),
                None => line(film, *id)?.text,
            };
            return spoken(film, *id, *seconds, &text, |l| l.audio = Some(source.clone()));
        }
        Edit::Take { id, take } => {
            let recording = film.recordings.iter().find(|r| r.id == *take).ok_or("That take is not in the film")?;
            let text = line(film, *id)?.text;
            return spoken(film, *id, seconds_of(recording), &text, |l| l.audio = Some(AudioSource::Recording { id: *take }));
        }
        Edit::RemoveTake { id, take } => {
            let mut line = line(film, *id)?;
            line.takes.retain(|t| t != take);
            if line.audio == Some(AudioSource::Recording { id: *take }) {
                line.audio = line.takes.last().map(|id| AudioSource::Recording { id: *id });
            }
            (Command::Batch(vec![Command::PutLine(line), Command::Remove(*take)]), Some(*id))
        }
        Edit::AddTake { id, recording, mouth, words } => {
            let recording = Recording { id: new, ..recording.clone() };
            let text = line(film, *id)?.text;
            let (command, picks) = spoken(film, *id, seconds_of(&recording), &text, |l| {
                l.takes.push(new);
                l.audio = Some(AudioSource::Recording { id: new });
                l.mouth.clone_from(mouth);
                if let Some(words) = words {
                    l.words.clone_from(words);
                }
            })?;
            (Command::Batch(vec![Command::PutRecording(recording), command]), picks)
        }

        Edit::AddSound { source, at, seconds } => {
            let from = at.clamp(film.range.from, (film.range.to - LEAST).max(film.range.from));
            let cue = AudioCue { id: new, source: source.clone(), span: Span { from, to: from + seconds.max(LEAST) }, offset: 0.0, gain: 1.0, looped: false };
            (Command::PutSound(cue), Some(new))
        }
        Edit::AddMusic { source, seconds } => {
            let long = film.range.to - film.range.from;
            let cue = AudioCue { id: new, source: source.clone(), span: film.range, offset: 0.0, gain: 0.6, looped: *seconds < long };
            (Command::PutMusic(cue), Some(new))
        }
        Edit::Sound { id, from, to, trims } => {
            let music = film.music.iter().any(|m| m.id == *id);
            let cue = film.sounds.iter().chain(&film.music).find(|c| c.id == *id).ok_or("That sound is not in the film")?;
            if !from.is_finite() || !to.is_finite() {
                return Err("A time is a number of seconds".to_owned());
            }
            let from = from.max(film.range.from);
            let offset = if *trims { (cue.offset + from - cue.span.from).max(0.0) } else { cue.offset };
            let cue = AudioCue { span: Span { from, to: to.max(from + LEAST) }, offset, ..cue.clone() };
            (if music { Command::PutMusic(cue) } else { Command::PutSound(cue) }, Some(*id))
        }
        Edit::Loudness { id, gain } => {
            if let Some(line) = film.lines.iter().find(|l| l.id == *id) {
                return Ok((Command::PutLine(Line { gain: *gain, ..line.clone() }), None));
            }
            if let Some(cue) = film.music.iter().find(|c| c.id == *id) {
                return Ok((Command::PutMusic(AudioCue { gain: *gain, ..cue.clone() }), None));
            }
            let cue = film.sounds.iter().find(|c| c.id == *id).ok_or("Only a line, a sound or music has a loudness")?;
            (Command::PutSound(AudioCue { gain: *gain, ..cue.clone() }), None)
        }

        Edit::AddTitle { text, at } => (Command::PutTitle(Title { id: new, text: text.clone(), span: within(film, *at, at + 2.0)? }), Some(new)),
        Edit::Title { id, text, from, to } => {
            let title = film.titles.iter().find(|t| t.id == *id).ok_or("That title is not in the film")?;
            let span = within(film, from.unwrap_or(title.span.from), to.unwrap_or(title.span.to))?;
            (Command::PutTitle(Title { text: text.clone().unwrap_or_else(|| title.text.clone()), span, ..title.clone() }), Some(*id))
        }
        Edit::All { edits } => {
            // Each is worked out on what the one before it left.
            let mut then = desk.clone();
            let (mut all, mut picks) = (Vec::new(), None);
            for edit in edits {
                let (command, picked) = command(&then, edit)?;
                all.push(command);
                then.edit(edit, None)?;
                picks = picked.or(picks);
            }
            (Command::Batch(all), picks)
        }
    })
}

fn seconds_of(recording: &Recording) -> f64 {
    let frames = recording.samples.len() / usize::from(recording.channels.max(1));
    frames as f64 / f64::from(recording.sample_rate.max(1))
}

/// How `film` starts and ends.
pub fn edges(film: &Film) -> [Edge; 2] {
    [true, false].map(|start| if edge_fade(film, start).is_some() { Edge::Black } else { Edge::Nothing })
}

/// How much `shake` is of the most the pages have, 0 to 1.
pub fn handheld(shake: Option<Shake>) -> f64 {
    shake.map_or(0.0, |s| (s.shift / SHAKE.shift).clamp(0.0, 1.0))
}

/// The changes a suggested shot has, none for one that is moved by hand.
pub fn changes(shot: &Shot) -> Option<&ShotChanges> {
    if let ShotCamera::Suggested { changes, .. } = &shot.camera { Some(changes) } else { None }
}
