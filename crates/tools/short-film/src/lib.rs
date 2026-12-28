//! A short film in seconds, playable anywhere Studio runs.

pub use cine_edit::key_curves::mouth::{Amounts, MouthKeys};
pub use mocap;
use serde::{Deserialize, Serialize};

pub const VERSION: u32 = 1;
pub type Id = u64;
pub type Vec3 = [f64; 3];
pub type Colour = [f64; 3];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Film {
    pub name: String,
    pub backdrop: Backdrop,
    pub people: Vec<Person>,
    pub props: Vec<Prop>,
    pub lights: Vec<Light>,
    pub look: Option<Look>,
    pub shots: Vec<Shot>,
    pub lines: Vec<Line>,
    pub sounds: Vec<AudioCue>,
    pub music: Vec<AudioCue>,
    pub recordings: Vec<Recording>,
    pub titles: Vec<Title>,
    pub black_bars: bool,
    pub subtitles: bool,
    pub cuts_on_words: bool,
    /// The export window, in seconds on the timeline.
    pub range: Span,
    pub fades: Vec<Fade>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub from: f64,
    pub to: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub position: Vec3,
    /// Radians, positive from +X towards +Y; +Z is up.
    pub facing: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Backdrop {
    #[default]
    NeonGrid,
    PlainStage {
        colour: Colour,
    },
    Level {
        level: String,
        place: Place,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub id: Id,
    pub name: String,
    pub model: String,
    pub map: Option<String>,
    pub variant: Option<String>,
    pub place: Place,
    pub head_height: f64,
    pub idle: Option<Animation>,
    pub walk: Option<Animation>,
    pub dance: Option<Animation>,
    pub nods: bool,
    pub blinks: bool,
    pub actions: Vec<Action>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Animation {
    Clip {
        graph: String,
        name: String,
        looped: bool,
    },
    Mocap {
        take: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Action {
    pub span: Span,
    pub what: ActionKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ActionKind {
    Play {
        animation: Animation,
        speed: f64,
    },
    /// Walk from the current mark. After reaching the new mark, stay there.
    Walk {
        mark: Vec3,
        speed: f64,
    },
    Look {
        target: Target,
    },
    Reach {
        hand: Hand,
        target: Target,
    },
    Hug {
        person: Id,
    },
    Face {
        face: Face,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hand {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Face {
    #[default]
    Neutral,
    Happy,
    Angry,
    Surprised,
}

/// Offsets for people and props are in the target's local axes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Target {
    Point { position: Vec3 },
    Person { id: Id, offset: Vec3 },
    Prop { id: Id, offset: Vec3 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Prop {
    pub id: Id,
    pub name: String,
    pub model: String,
    pub map: Option<String>,
    pub variant: Option<String>,
    pub place: Place,
    pub scale: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Light {
    pub id: Id,
    pub name: String,
    pub position: Vec3,
    pub colour: Colour,
    pub strength: f64,
    pub reach: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    #[default]
    Studio,
    Spooky,
    Sunset,
    Disco,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    #[default]
    Wide,
    Square,
    Tall,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Suggestion {
    Wide,
    Both,
    OverShoulder,
    ReverseShoulder,
    CloseUp,
    PushIn,
    FromBelow,
    Follow,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shot {
    pub id: Id,
    pub name: String,
    pub at: f64,
    pub camera: ShotCamera,
    pub comes_in: Arrival,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum ShotCamera {
    Manual {
        camera: Camera,
        push: Option<Push>,
    },
    /// Evaluated for the actual picture dimensions, including later crops.
    Suggested {
        kind: Suggestion,
        subject: Option<Id>,
        other: Option<Id>,
        changes: ShotChanges,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Arrival {
    #[default]
    Cut,
    ThroughBlack {
        seconds: f64,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ShotChanges {
    pub fov: Option<f64>,
    pub roll: Option<f64>,
    pub focus: Option<Focus>,
    pub shake: Option<Shake>,
    pub moves: Option<CameraMove>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraMove {
    Still,
    Closer,
    Away,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Camera {
    pub position: Vec3,
    pub target: Vec3,
    pub roll: f64,
    /// Vertical field of view, in degrees.
    pub fov: f64,
    pub focus: Option<Focus>,
    pub shake: Option<Shake>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Push {
    pub position: Vec3,
    pub target: Vec3,
    pub seconds: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Focus {
    pub distance: f64,
    pub blur: f64,
    pub on: Option<Id>,
    pub follows_talker: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shake {
    pub shift: f64,
    pub turn: f64,
    pub rate: f64,
    pub seed: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub id: Id,
    pub person: Id,
    pub span: Span,
    pub text: String,
    /// Relative to the start of the line, in seconds.
    pub words: Vec<Word>,
    /// Optional authored or sound-derived curves, in line-relative seconds.
    pub mouth: Option<MouthKeys>,
    pub audio: Option<AudioSource>,
    pub takes: Vec<Id>,
    pub subtitle: bool,
    pub lips: bool,
    pub feel: String,
    pub gain: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub text: String,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AudioSource {
    /// A named asset resolved by Studio from its local content.
    Game {
        sound: String,
        range: usize,
        permutation: usize,
    },
    /// A recording in this document, also used for a rendered taught voice.
    Recording { id: Id },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recording {
    pub id: Id,
    pub name: String,
    pub sample_rate: u32,
    pub channels: u16,
    /// Interleaved signed 16-bit PCM.
    pub samples: std::sync::Arc<[i16]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioCue {
    pub id: Id,
    pub source: AudioSource,
    pub span: Span,
    /// Seconds into the source at the start of the cue.
    pub offset: f64,
    /// Linear volume multiplier.
    pub gain: f32,
    pub looped: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Title {
    pub id: Id,
    pub text: String,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fade {
    pub id: Id,
    pub span: Span,
    pub colour: Colour,
    pub from: f64,
    pub to: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command", content = "value", rename_all = "snake_case")]
pub enum Command {
    Batch(Vec<Command>),
    Name(String),
    Backdrop(Backdrop),
    Range(Span),
    BlackBars(bool),
    Subtitles(bool),
    CutsOnWords(bool),
    SetLook(Look),
    PutPerson(Person),
    PutProp(Prop),
    PutLight(Light),
    PutShot(Shot),
    PutLine(Line),
    PutSound(AudioCue),
    PutMusic(AudioCue),
    PutRecording(Recording),
    PutTitle(Title),
    PutFade(Fade),
    Remove(Id),
    ReplaceShots(Vec<Shot>),
    CutForMe,
    MoveCut { shot: Id, to: f64, tolerance: f64 },
    SnapCut { shot: Id, near: f64, tolerance: f64 },
}

#[derive(Clone, Debug)]
pub struct History {
    film: Film,
    past: Vec<(String, Film)>,
    future: Vec<(String, Film)>,
}

pub use api::*;
mod api;
mod audio;
mod camera;
mod document;
mod edits;
mod evaluation;
mod math;
mod presets;

pub use audio::sound_plan;
pub use camera::{cut_for_me, snap_to_word, suggested_shots};
pub use evaluation::evaluate;
pub use presets::{dance_to_music, lights_for, starting_film};

#[cfg(test)]
mod tests;
