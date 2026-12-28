//! Tracks of clips on one timeline.
//!
//! Track times are whole ticks, 30 a second, from the sequence's start. A
//! clip shows a stretch of its content, whose own time is
//! `from + (tick - at) * speed` in ticks. Keys are in content time, so
//! moving, trimming, splitting or slowing a clip never touches a key.

use std::collections::BTreeMap;

use key_curves::mouth::{MouthKeys, Shape};
use key_curves::{Ease, Keyed, Value};
use path_array::ControlPoint;
use serde::{Deserialize, Serialize};

use crate::doc::Key;

/// Ticks in a second.
pub const RATE: u32 = 30;
/// The name of the sequence the cinematic plays.
pub const MAIN: &str = "main";

pub type Vec3 = [f64; 3];

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

fn is_one(v: &f64) -> bool {
    *v == 1.0
}

fn one() -> f64 {
    1.0
}

/// Everything on the timeline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Timeline {
    /// Who is in it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cast: Vec<Actor>,
    pub main: Sequence,
    /// Sequences a clip can hold, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sequences: BTreeMap<String, Sequence>,
    /// The next id a track, clip, mark or group gets.
    pub(crate) next_id: u64,
}

/// Somebody, or something, that acts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Actor {
    pub name: String,
    /// The object of the scenario that plays the part.
    pub object: String,
    /// The tag (`bipd:objects\characters\...`) the build places in the scenario as
    /// `object`. Without one, the scenario has that object already.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// Where it is until a move takes it somewhere.
    pub position: Vec3,
    /// Which way it faces there, radians.
    #[serde(default, skip_serializing_if = "is_default")]
    pub yaw: f64,
}

impl Actor {
    /// The group and the path of its tag.
    pub fn tag_parts(&self) -> Option<(&str, &str)> {
        self.tag.as_deref()?.split_once(':')
    }
}

/// Tracks that play together.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sequence {
    /// How long it is, ticks. Without it, up to the end of the last clip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<u32>,
    /// The top one first. Of two cameras, the upper one shows.
    #[serde(default)]
    pub tracks: Vec<Track>,
    /// In the order they start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<Mark>,
    /// The part play goes round and an export takes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<Range>,
}

/// From `from` up to `to`, ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Range {
    pub from: u32,
    pub to: u32,
}

/// A marker (`from == to`) or a label over a range.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mark {
    pub id: u64,
    pub from: u32,
    pub to: u32,
    pub text: String,
}

/// What a track holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Other tracks, folded together. An actor's tracks sit in one.
    Folder,
    Camera,
    /// An actor's body animation.
    Body,
    /// Where an actor goes.
    Move,
    /// An actor's mouth and expression.
    Face,
    /// What an actor holds.
    Weapon,
    /// Spoken lines, with their subtitles.
    Dialogue,
    /// Music and sound.
    Sound,
    Light,
    Effect,
    Title,
    /// The screen faded to a colour.
    Fade,
    TimeOfDay,
    /// Script calls.
    Event,
    /// Other sequences.
    Sequence,
}

impl Kind {
    pub const ALL: [Kind; 15] = [
        Kind::Folder,
        Kind::Camera,
        Kind::Body,
        Kind::Move,
        Kind::Face,
        Kind::Weapon,
        Kind::Dialogue,
        Kind::Sound,
        Kind::Light,
        Kind::Effect,
        Kind::Title,
        Kind::Fade,
        Kind::TimeOfDay,
        Kind::Event,
        Kind::Sequence,
    ];

    /// The name a track list shows.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Folder => "Folder",
            Kind::Camera => "Camera",
            Kind::Body => "Body",
            Kind::Move => "Movement",
            Kind::Face => "Face",
            Kind::Weapon => "Weapon",
            Kind::Dialogue => "Dialogue",
            Kind::Sound => "Sound",
            Kind::Light => "Lights",
            Kind::Effect => "Effects",
            Kind::Title => "Titles",
            Kind::Fade => "Fade",
            Kind::TimeOfDay => "Time of day",
            Kind::Event => "Script",
            Kind::Sequence => "Sequences",
        }
    }

    /// Whether its clips belong to an actor.
    pub fn acts(self) -> bool {
        matches!(self, Kind::Body | Kind::Move | Kind::Face | Kind::Weapon)
    }

    /// Whether what a clip left behind stays after it: the camera and an
    /// actor stand where they got to, and the sun stays up.
    pub fn stays(self) -> bool {
        matches!(self, Kind::Camera | Kind::Move | Kind::TimeOfDay)
    }

    /// Whether its clips fade in, and out. A camera's fade in is its move
    /// from the shot before.
    pub fn fades(self) -> (bool, bool) {
        match self {
            Kind::Camera => (true, false),
            Kind::Body
            | Kind::Face
            | Kind::Dialogue
            | Kind::Sound
            | Kind::Light
            | Kind::Effect
            | Kind::Title
            | Kind::Fade => (true, true),
            _ => (false, false),
        }
    }
}

/// A row of the timeline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub id: u64,
    pub name: String,
    pub kind: Kind,
    /// The folder it is in, which comes before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<u64>,
    /// Whose it is, from the cast. A track without one asks its folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub mute: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub solo: bool,
    /// No edit changes it or moves its clips.
    #[serde(default, skip_serializing_if = "is_default")]
    pub lock: bool,
    /// In the order they start. Where two overlap, a later one is over an
    /// earlier one for the camera, and both play for the rest.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<Clip>,
}

/// How a clip comes in or goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fade {
    pub ticks: u32,
    #[serde(default, skip_serializing_if = "is_default")]
    pub ease: Ease,
}

/// Something on a track for a while.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    pub id: u64,
    pub name: String,
    /// The tick it starts at.
    pub at: u32,
    /// How many ticks it is on the track.
    pub len: u32,
    /// The content time it starts at, ticks.
    #[serde(default, skip_serializing_if = "is_default")]
    pub from: f64,
    /// Content ticks a track tick: 0.5 is half speed.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub speed: f64,
    #[serde(default, skip_serializing_if = "is_default")]
    pub fade_in: Fade,
    #[serde(default, skip_serializing_if = "is_default")]
    pub fade_out: Fade,
    #[serde(default, skip_serializing_if = "is_default")]
    pub mute: bool,
    /// Clips with the same number move together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<u64>,
    pub what: What,
    /// The takes that aren't used ([`Clip::choose_take`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub takes: Vec<Take>,
}

/// Another go at the same clip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Take {
    pub name: String,
    #[serde(default, skip_serializing_if = "is_default")]
    pub from: f64,
    pub what: What,
}

/// A clip's content.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum What {
    Camera(Camera),
    Body(Body),
    Move(Move),
    Face(Face),
    Weapon(Weapon),
    Dialogue(Line),
    Sound(Sound),
    Light(Light),
    Effect(Effect),
    Title(TitleCard),
    Fade(Colour),
    TimeOfDay(TimeOfDay),
    Event(Event),
    Sequence(Nested),
}

/// A shot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Camera {
    pub stand: Stand,
    /// What it looks at. Without it, it looks the way its stand turns it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<Look>,
    /// Added to its roll, radians.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roll: Option<Keyed<f64>>,
    /// The field of view across, degrees. Without it, the game's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fov: Option<Keyed<f64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<Focus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shake: Option<Shake>,
}

impl Camera {
    /// A shot from `stand`, with everything else as the game has it.
    pub fn new(stand: Stand) -> Self {
        Self {
            stand,
            look: None,
            roll: None,
            fov: None,
            focus: None,
            shake: None,
        }
    }
}

/// Where a camera is, and which way that turns it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum Stand {
    /// On a camera point of the document.
    Point { point: String },
    /// Where its keys put it. `turn` is yaw, pitch and roll, radians.
    Keys {
        position: Keyed<Vec3>,
        turn: Keyed<Vec3>,
    },
    /// Along a path, looking ahead.
    Path(Travel),
    /// The same way off from somebody, wherever they go. `offset` is from
    /// where they stand, along the world's axes. `turn` is yaw, pitch and
    /// roll, radians.
    With {
        actor: String,
        offset: Vec3,
        turn: Vec3,
    },
    /// As it was recorded, a key a tick, in the flag's frame when `anchor`
    /// names one. `source` is where it came from.
    Recorded {
        source: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        anchor: Option<String>,
        keys: Vec<Key>,
    },
}

/// What a camera looks at.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "at", rename_all = "snake_case")]
pub enum Look {
    /// Somebody, `lift` above where they stand, wherever they go.
    Actor {
        actor: String,
        lift: f64,
    },
    Flag {
        flag: String,
    },
    Place {
        position: Keyed<Vec3>,
    },
}

/// A path, and how far along it to be at each time. The two are separate:
/// the path's shape doesn't change its speed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Travel {
    /// Two or more, with handles measured from each.
    pub path: Vec<ControlPoint>,
    /// Part of the path's length, 0 at its start and 1 at its end.
    pub along: Keyed<f64>,
}

/// What is sharp.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Focus {
    /// How far off, world units.
    pub distance: Keyed<f64>,
    /// How soft the rest is, 0 to 1.
    pub blur: Keyed<f64>,
}

/// A camera that isn't still.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shake {
    /// How far it moves, world units.
    pub shift: Keyed<f64>,
    /// How far it turns, radians.
    pub turn: Keyed<f64>,
    /// How many times a second it changes direction, about.
    pub rate: f64,
    /// Another number shakes another way.
    #[serde(default, skip_serializing_if = "is_default")]
    pub seed: u32,
}

/// An object of the level that an animation is played in the frame of:
/// whoever plays it is where it was made to be, seen from there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anchor {
    /// Its name in the scenario.
    pub object: String,
    /// Where the level has it.
    pub position: Vec3,
    /// Which way it faces there, radians.
    #[serde(default, skip_serializing_if = "is_default")]
    pub yaw: f64,
}

/// What a body does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum Body {
    /// An animation of a graph (a `jmad` tag).
    Animation {
        graph: String,
        animation: String,
        #[serde(default, skip_serializing_if = "is_default")]
        looped: bool,
        /// The object it is played in the frame of, as the game's own
        /// cutscenes have it. Without one, where the actor stands.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        anchor: Option<Anchor>,
    },
    /// A recording of the map: somebody's walk, aim and trigger.
    Recording { recording: String },
}

/// Where an actor goes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Move {
    pub travel: Travel,
    /// Which way it faces, radians. Without it, where it is going.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yaw: Option<Keyed<f64>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Face {
    /// How much of each shape the mouth makes. Without it, the line's own
    /// lip sync.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mouth: Option<MouthKeys>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expression: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Weapon {
    /// The `weap` tag. Without it, the hands are empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weapon: Option<String>,
}

/// A line somebody says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    /// The `snd!` tag.
    pub sound: String,
    /// Who says it. Without one, nobody that can be seen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    /// What the screen says while it lasts.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub subtitle: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sound {
    pub source: SoundSource,
    #[serde(default = "level", skip_serializing_if = "is_level")]
    pub volume_db: Keyed<f64>,
}

impl Sound {
    /// At its own volume.
    pub fn new(source: SoundSource) -> Self {
        Self {
            source,
            volume_db: level(),
        }
    }
}

fn level() -> Keyed<f64> {
    Keyed::Fixed(0.0)
}

fn is_level(v: &Keyed<f64>) -> bool {
    *v == level()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "of", rename_all = "snake_case")]
pub enum SoundSource {
    /// A sound project of the package, `<mix>.mix.yaml` (`sound-edit`). The
    /// build makes a sound of it ([`Mixed`](crate::doc::Mixed)).
    Mix { mix: String },
    /// A `snd!` tag, or a `lsnd` one that is `looped`: it plays until the
    /// clip ends.
    Tag {
        sound: String,
        #[serde(default, skip_serializing_if = "is_default")]
        looped: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Light {
    pub spot: Spot,
    /// Red, green and blue, 0 to 1.
    pub colour: Keyed<Vec3>,
    pub brightness: Keyed<f64>,
    /// How far it reaches, world units.
    pub reach: Keyed<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Effect {
    /// The `effe` tag.
    pub effect: String,
    pub spot: Spot,
}

/// Where something is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum Spot {
    /// `turn` is yaw, pitch and roll, radians.
    Place {
        position: Keyed<Vec3>,
        turn: Keyed<Vec3>,
    },
    Flag {
        flag: String,
    },
    /// On an actor, at a marker of its model.
    Actor {
        actor: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        marker: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TitleCard {
    /// The cutscene title's name in the map.
    pub title: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Colour {
    /// Red, green and blue, 0 to 1.
    pub colour: Vec3,
    /// How much of the picture it covers, 0 to 1.
    #[serde(default = "covered", skip_serializing_if = "is_covered")]
    pub amount: Keyed<f64>,
}

fn covered() -> Keyed<f64> {
    Keyed::Fixed(1.0)
}

fn is_covered(v: &Keyed<f64>) -> bool {
    *v == covered()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimeOfDay {
    /// Hours, 0 to 24. Past midnight keeps counting.
    pub hour: Keyed<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    /// The call, as a script has it: `(print hello)`. It runs once, at the
    /// clip's start.
    pub call: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Nested {
    pub sequence: String,
}

/// A keyed value of a clip, for a curve editor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Prop<'a> {
    Number(&'a Keyed<f64>),
    /// A place, a turn or a colour.
    Three(&'a Keyed<Vec3>),
}

#[derive(Debug, PartialEq)]
pub enum PropMut<'a> {
    Number(&'a mut Keyed<f64>),
    Three(&'a mut Keyed<Vec3>),
}

impl Prop<'_> {
    /// The times it has keys at, content ticks.
    pub fn times(&self) -> Vec<f64> {
        fn of<V: Value>(v: &Keyed<V>) -> Vec<f64> {
            v.curve()
                .map(|c| c.keys().iter().map(|k| k.at).collect())
                .unwrap_or_default()
        }
        match self {
            Prop::Number(v) => of(v),
            Prop::Three(v) => of(v),
        }
    }

    /// Whether every value it is given is finite. One with keys always is:
    /// a curve checks its own.
    pub(crate) fn is_finite(&self) -> bool {
        match self {
            Prop::Number(v) => v.at(0.0).is_finite(),
            Prop::Three(v) => Value::is_finite(&v.at(0.0)),
        }
    }
}

/// The name of the weight of a shape a Face clip's mouth makes, among
/// [`What::props`].
pub fn mouth_prop(shape: Shape) -> &'static str {
    match shape {
        Shape::Closed => "mouth_closed",
        Shape::Open => "mouth_open",
        Shape::Round => "mouth_round",
        Shape::Teeth => "mouth_teeth",
        Shape::Wide => "mouth_wide",
    }
}

/// Writes one body for [`What::props`] and [`What::props_mut`], which
/// differ only in how they borrow.
macro_rules! props {
    ($self:expr, $prop:ident, $($as:tt)+) => {{
        let mut all: Vec<(&'static str, $prop<'_>)> = Vec::new();
        match $self {
            What::Camera(c) => {
                match $($as)+ c.stand {
                    Stand::Keys { position, turn } => {
                        all.push(("position", $prop::Three(position)));
                        all.push(("turn", $prop::Three(turn)));
                    }
                    Stand::Path(t) => all.push(("along", $prop::Number($($as)+ t.along))),
                    Stand::Point { .. } | Stand::With { .. } | Stand::Recorded { .. } => {}
                }
                if let Some(Look::Place { position }) = $($as)+ c.look {
                    all.push(("look_at", $prop::Three(position)));
                }
                if let Some(roll) = $($as)+ c.roll {
                    all.push(("roll", $prop::Number(roll)));
                }
                if let Some(fov) = $($as)+ c.fov {
                    all.push(("fov", $prop::Number(fov)));
                }
                if let Some(focus) = $($as)+ c.focus {
                    all.push(("focus_distance", $prop::Number($($as)+ focus.distance)));
                    all.push(("focus_blur", $prop::Number($($as)+ focus.blur)));
                }
                if let Some(shake) = $($as)+ c.shake {
                    all.push(("shake_shift", $prop::Number($($as)+ shake.shift)));
                    all.push(("shake_turn", $prop::Number($($as)+ shake.turn)));
                }
            }
            What::Move(m) => {
                all.push(("along", $prop::Number($($as)+ m.travel.along)));
                if let Some(yaw) = $($as)+ m.yaw {
                    all.push(("yaw", $prop::Number(yaw)));
                }
            }
            What::Face(f) => {
                if let Some(mouth) = $($as)+ f.mouth {
                    for (shape, weight) in mouth {
                        all.push((mouth_prop(*shape), $prop::Number(weight)));
                    }
                }
            }
            What::Sound(s) => all.push(("volume_db", $prop::Number($($as)+ s.volume_db))),
            What::Light(l) => {
                if let Spot::Place { position, turn } = $($as)+ l.spot {
                    all.push(("position", $prop::Three(position)));
                    all.push(("turn", $prop::Three(turn)));
                }
                all.push(("colour", $prop::Three($($as)+ l.colour)));
                all.push(("brightness", $prop::Number($($as)+ l.brightness)));
                all.push(("reach", $prop::Number($($as)+ l.reach)));
            }
            What::Effect(e) => {
                if let Spot::Place { position, turn } = $($as)+ e.spot {
                    all.push(("position", $prop::Three(position)));
                    all.push(("turn", $prop::Three(turn)));
                }
            }
            What::Fade(f) => all.push(("amount", $prop::Number($($as)+ f.amount))),
            What::TimeOfDay(t) => all.push(("hour", $prop::Number($($as)+ t.hour))),
            What::Body(_)
            | What::Weapon(_)
            | What::Dialogue(_)
            | What::Title(_)
            | What::Event(_)
            | What::Sequence(_) => {}
        }
        all
    }};
}

impl What {
    /// The kind of track it goes on.
    pub fn kind(&self) -> Kind {
        match self {
            What::Camera(_) => Kind::Camera,
            What::Body(_) => Kind::Body,
            What::Move(_) => Kind::Move,
            What::Face(_) => Kind::Face,
            What::Weapon(_) => Kind::Weapon,
            What::Dialogue(_) => Kind::Dialogue,
            What::Sound(_) => Kind::Sound,
            What::Light(_) => Kind::Light,
            What::Effect(_) => Kind::Effect,
            What::Title(_) => Kind::Title,
            What::Fade(_) => Kind::Fade,
            What::TimeOfDay(_) => Kind::TimeOfDay,
            What::Event(_) => Kind::Event,
            What::Sequence(_) => Kind::Sequence,
        }
    }

    /// Its keyed values by name, for lanes and a curve editor.
    pub fn props(&self) -> Vec<(&'static str, Prop<'_>)> {
        props!(self, Prop, &)
    }

    /// As [`What::props`], to change.
    pub fn props_mut(&mut self) -> Vec<(&'static str, PropMut<'_>)> {
        props!(self, PropMut, &mut)
    }

    /// The path it follows.
    pub fn path(&self) -> Option<&[ControlPoint]> {
        match self {
            What::Camera(Camera {
                stand: Stand::Path(t),
                ..
            }) => Some(&t.path),
            What::Move(m) => Some(&m.travel.path),
            _ => None,
        }
    }
}

impl Clip {
    /// The tick after its last.
    pub fn end(&self) -> u32 {
        self.at.saturating_add(self.len)
    }

    /// The content time at a track time.
    pub fn content(&self, t: f64) -> f64 {
        self.from + (t - f64::from(self.at)) * self.speed
    }

    /// The track time that shows a content time.
    pub fn track_time(&self, content: f64) -> f64 {
        f64::from(self.at) + (content - self.from) / self.speed
    }

    /// Uses take `i` of [`Clip::takes`], which the one in use swaps with.
    pub fn choose_take(&mut self, i: usize) -> Result<(), String> {
        let name = &self.name;
        let take = self
            .takes
            .get_mut(i)
            .ok_or_else(|| format!("clip {name:?} has no take {i}"))?;
        std::mem::swap(&mut self.name, &mut take.name);
        std::mem::swap(&mut self.from, &mut take.from);
        std::mem::swap(&mut self.what, &mut take.what);
        Ok(())
    }

    /// Puts a new take in use, and keeps the one that was.
    pub fn add_take(&mut self, name: &str, what: What) {
        self.takes.push(Take {
            name: std::mem::replace(&mut self.name, name.to_owned()),
            from: std::mem::take(&mut self.from),
            what: std::mem::replace(&mut self.what, what),
        });
    }
}

impl Sequence {
    /// How long it is.
    pub fn ticks(&self) -> u32 {
        self.length.unwrap_or_else(|| self.content_end())
    }

    /// Where its last clip ends.
    pub fn content_end(&self) -> u32 {
        self.tracks
            .iter()
            .flat_map(|t| &t.clips)
            .map(Clip::end)
            .max()
            .unwrap_or(0)
    }

    pub fn track(&self, id: u64) -> Result<&Track, String> {
        self.tracks
            .iter()
            .find(|t| t.id == id)
            .ok_or_else(|| format!("no track {id}"))
    }

    pub fn track_mut(&mut self, id: u64) -> Result<&mut Track, String> {
        self.tracks
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or_else(|| format!("no track {id}"))
    }

    pub fn clip(&self, id: u64) -> Result<&Clip, String> {
        self.tracks
            .iter()
            .flat_map(|t| &t.clips)
            .find(|c| c.id == id)
            .ok_or_else(|| format!("no clip {id}"))
    }

    /// The track a clip is on.
    pub fn track_of(&self, clip: u64) -> Result<&Track, String> {
        self.tracks
            .iter()
            .find(|t| t.clips.iter().any(|c| c.id == clip))
            .ok_or_else(|| format!("no clip {clip}"))
    }

    /// A track and the folders it is in, itself first.
    pub fn line(&self, id: u64) -> impl Iterator<Item = &Track> {
        let mut next = Some(id);
        std::iter::from_fn(move || {
            let track = self.tracks.iter().find(|t| Some(t.id) == next)?;
            next = track.within;
            Some(track)
        })
        // A file can put a folder inside itself, which `check` refuses.
        .take(self.tracks.len())
    }

    /// Whose track it is: its own actor, or its folder's.
    pub fn actor_of(&self, id: u64) -> Option<&str> {
        self.line(id).find_map(|t| t.actor.as_deref())
    }

    /// Whether an edit may change a track: it and its folders are unlocked.
    pub fn is_locked(&self, id: u64) -> bool {
        self.line(id).any(|t| t.lock)
    }

    /// Whether a track plays. A muted folder mutes what is in it. While
    /// something is soloed, only soloed tracks and those in soloed folders
    /// play.
    pub fn plays(&self, id: u64) -> bool {
        let soloed = self.tracks.iter().any(|t| t.solo);
        !self.line(id).any(|t| t.mute) && (!soloed || self.line(id).any(|t| t.solo))
    }
}

impl Default for Timeline {
    fn default() -> Self {
        Self::new()
    }
}

impl Timeline {
    pub fn new() -> Self {
        Self {
            cast: Vec::new(),
            main: Sequence::default(),
            sequences: BTreeMap::new(),
            next_id: 1,
        }
    }

    /// A number no track, clip, mark or group has.
    pub fn new_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// A sequence by name, the main one as [`MAIN`].
    pub fn sequence(&self, name: &str) -> Result<&Sequence, String> {
        if name == MAIN {
            return Ok(&self.main);
        }
        self.sequences
            .get(name)
            .ok_or_else(|| format!("no sequence {name:?}"))
    }

    pub fn sequence_mut(&mut self, name: &str) -> Result<&mut Sequence, String> {
        if name == MAIN {
            return Ok(&mut self.main);
        }
        self.sequences
            .get_mut(name)
            .ok_or_else(|| format!("no sequence {name:?}"))
    }

    /// Every sequence with its name, the main one first.
    pub fn all_sequences(&self) -> impl Iterator<Item = (&str, &Sequence)> {
        std::iter::once((MAIN, &self.main))
            .chain(self.sequences.iter().map(|(name, s)| (name.as_str(), s)))
    }

    pub fn actor(&self, name: &str) -> Option<&Actor> {
        self.cast.iter().find(|a| a.name == name)
    }
}

impl Track {
    /// An empty track.
    pub fn new(id: u64, name: &str, kind: Kind) -> Self {
        Self {
            id,
            name: name.to_owned(),
            kind,
            within: None,
            actor: None,
            mute: false,
            solo: false,
            lock: false,
            clips: Vec::new(),
        }
    }
}

impl Clip {
    /// A clip at its own speed, from the start of its content.
    pub fn new(id: u64, name: &str, at: u32, len: u32, what: What) -> Self {
        Self {
            id,
            name: name.to_owned(),
            at,
            len,
            from: 0.0,
            speed: 1.0,
            fade_in: Fade::default(),
            fade_out: Fade::default(),
            mute: false,
            group: None,
            what,
            takes: Vec::new(),
        }
    }
}
