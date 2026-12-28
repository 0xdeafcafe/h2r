use crate::*;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Frame {
    pub backdrop: Backdrop,
    pub time: f64,
    pub people: Vec<Acting>,
    pub props: Vec<Prop>,
    pub lights: Vec<Light>,
    pub ambient: Colour,
    pub shot: Option<Id>,
    /// Position, target and roll already include the sampled shake.
    pub camera: Camera,
    /// Active lines and their words, including lines with subtitles off.
    pub speech: Vec<Speech>,
    pub subtitle: Option<Subtitle>,
    pub titles: Vec<Title>,
    pub black_bars: bool,
    pub fades: Vec<FadeLayer>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Acting {
    pub id: Id,
    pub model: String,
    pub map: Option<String>,
    pub variant: Option<String>,
    pub place: Place,
    pub animation: Option<Animation>,
    pub animation_time: f64,
    pub hands: Vec<HandTarget>,
    pub look: Option<Vec3>,
    pub face: Face,
    pub mouth: Amounts,
    pub nod: f64,
    pub blink: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct HandTarget {
    pub hand: Hand,
    pub position: Vec3,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Subtitle {
    pub line: Id,
    pub person: Id,
    pub text: String,
    pub word: Option<usize>,
    pub words: Vec<Word>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Speech {
    pub line: Id,
    pub person: Id,
    /// Index into the line's words.
    pub word: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct FadeLayer {
    pub colour: Colour,
    pub opacity: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Starter {
    TwoPeopleTalking,
    SomeoneWalksIn,
    ADance,
    Nothing,
}

/// Mixer input in seconds from the export's first frame.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SoundPlan {
    pub duration: f64,
    pub cues: Vec<SoundEvent>,
    pub duck: Vec<Duck>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Bus {
    Dialogue,
    Sound,
    Music,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SoundEvent {
    pub id: Id,
    pub bus: Bus,
    pub source: AudioSource,
    pub span: Span,
    pub offset: f64,
    pub gain: f32,
    pub looped: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Duck {
    pub span: Span,
    pub gain: f32,
    pub attack: f64,
    pub release: f64,
}

impl Shape {
    pub const fn size(self) -> [u32; 2] {
        match self {
            Self::Wide => [1920, 1080],
            Self::Square => [1080, 1080],
            Self::Tall => [1080, 1920],
        }
    }
}
