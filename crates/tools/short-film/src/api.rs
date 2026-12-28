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

impl Film {
    pub fn new(name: impl Into<String>) -> Self {
        let _ = name;
        todo!()
    }
    pub fn open(text: &str) -> Result<Self, String> {
        let _ = text;
        todo!()
    }
    pub fn save(&self) -> Result<String, String> {
        todo!()
    }
    pub fn check(&self) -> Result<(), String> {
        todo!()
    }
    pub fn next_id(&self) -> Id {
        todo!()
    }
}

impl History {
    pub fn new(film: Film) -> Self {
        Self {
            film,
            past: Vec::new(),
            future: Vec::new(),
        }
    }
    pub fn film(&self) -> &Film {
        &self.film
    }
    pub fn apply(&mut self, label: &str, command: Command) -> Result<(), String> {
        let _ = (label, command);
        todo!()
    }
    pub fn undo(&mut self) -> Option<&str> {
        let _ = &self.past;
        todo!()
    }
    pub fn redo(&mut self) -> Option<&str> {
        let _ = &self.future;
        todo!()
    }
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

impl SoundPlan {
    /// Linear gain for an event at this export-relative time, with ducking.
    pub fn gain_at(&self, event: &SoundEvent, time: f64) -> f32 {
        let _ = (event, time);
        todo!()
    }
}

/// time is in timeline seconds, and size is the framebuffer in pixels.
pub fn evaluate(film: &Film, time: f64, size: [u32; 2]) -> Frame {
    let _ = (film, time, size);
    todo!()
}
pub fn starting_film(
    kind: Starter,
    name: &str,
    seconds: f64,
    backdrop: Backdrop,
    people: Vec<Person>,
) -> Result<Film, String> {
    let _ = (kind, name, seconds, backdrop, people);
    todo!()
}
pub fn suggested_shots(film: &Film, at: f64) -> Vec<Shot> {
    let _ = (film, at);
    todo!()
}
pub fn cut_for_me(film: &Film) -> Result<Vec<Shot>, String> {
    let _ = film;
    todo!()
}
pub fn snap_to_word(film: &Film, near: f64, tolerance: f64) -> Option<f64> {
    let _ = (film, near, tolerance);
    todo!()
}
pub fn lights_for(look: Look, place: Place) -> Vec<Light> {
    let _ = (look, place);
    todo!()
}
pub fn sound_plan(film: &Film) -> SoundPlan {
    let _ = film;
    todo!()
}
