//! What the stage holds at one moment. It is all names and numbers: nothing
//! of the disc is in it.

use serde::{Deserialize, Serialize};

/// A thing's number in its film. People, props and lights count together, so
/// a number is one thing.
pub type Id = u64;

/// The scene at one moment. Its picture is the same at every size; only its
/// shape shows more or less at the sides (`lens::View`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Moment {
    pub people: Vec<Person>,
    pub props: Vec<Prop>,
    pub lights: Vec<Light>,
    pub ambient: Ambient,
    pub backdrop: Backdrop,
    pub camera: Camera,
    pub focus: Option<Focus>,
    /// Black bars that leave a picture this many times as wide as it is
    /// high: 2.35 for cinema. A picture that is wider already has none.
    pub bars: Option<f32>,
    pub fade: Option<Fade>,
    /// The film's own time in seconds, for what moves by itself: the shake of
    /// the camera, and materials that move.
    pub seconds: f64,
}

/// Someone, or some creature.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Person {
    pub id: Id,
    /// The level whose file has them, by its name: `03a_oldmombasa`.
    pub map: String,
    /// What they are, by group and path: `bipd:objects/characters/marine/marine`.
    pub object: String,
    /// One of the model's variants by its name, else its own first.
    pub variant: Option<String>,
    /// Where they stand: the floor between their feet.
    pub at: [f32; 3],
    pub facing: f32,
    /// What they do, the later over the earlier. None at all is standing at
    /// rest.
    pub doing: Vec<Layer>,
    /// Bones turned by hand, over what they do.
    pub turns: Vec<BoneTurn>,
    pub reach: Vec<Reach>,
    pub look: Option<Look>,
    pub mouth: Mouth,
    pub expression: Option<(Expression, f32)>,
    /// How far the eyes are shut, 0 to 1.
    pub blink: f32,
    /// How far the head is down in a nod, 0 to 1.
    pub nod: f32,
}

impl Default for Person {
    fn default() -> Self {
        Self {
            id: 0,
            map: String::new(),
            object: String::new(),
            variant: None,
            at: [0.0; 3],
            facing: 0.0,
            doing: Vec::new(),
            turns: Vec::new(),
            reach: Vec::new(),
            look: None,
            mouth: Mouth::default(),
            expression: None,
            blink: 0.0,
            nod: 0.0,
        }
    }
}

/// One thing they do, laid over the ones before it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub doing: Doing,
    /// How much of it shows, 0 to 1: a change from one animation to the next
    /// is a layer whose weight grows.
    pub weight: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Doing {
    /// An animation of the game by its name in the model's graph, as the
    /// Animate page lists it: `combat:rifle:idle`.
    Animation {
        name: String,
        /// How far into it.
        seconds: f64,
        /// Starts again at its end, else it holds its last frame.
        round: bool,
        /// Whether it carries the body away from where it stands. A film
        /// says where people are, so this is for a fall or a step.
        moves: bool,
    },
    /// Every bone it names as it is, against its parent: a take acted out, or
    /// a whole pose made by hand.
    Bones(Vec<BonePose>),
}

/// A bone against its parent. What is none stays as the model has it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BonePose {
    pub bone: String,
    /// `[x, y, z, w]`.
    pub rotation: Option<[f32; 4]>,
    pub translation: Option<[f32; 3]>,
    pub scale: Option<f32>,
}

/// A bone turned from where the animation has it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoneTurn {
    pub bone: String,
    /// `[x, y, z, w]`, in the bone's parent.
    pub turn: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hand {
    Left,
    Right,
}

/// A hand on something. The elbow keeps to the side the animation has it on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reach {
    pub hand: Hand,
    pub to: Target,
    /// 0 leaves the hand where the animation has it, 1 puts it there.
    pub weight: f32,
}

/// Where the head and the eyes turn. Both stop where a neck would.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub at: Target,
    pub head: f32,
    pub eyes: f32,
}

/// A place that may move with a thing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    At([f32; 3]),
    /// So far before the camera, whatever is there. For a focus alone.
    Ahead(f32),
    Person { id: Id, part: Part },
    /// A place on a prop, along its own front, left and up from its foot.
    /// None is its middle.
    Prop { id: Id, at: Option<[f32; 3]> },
    Camera,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    #[default]
    Head,
    Chest,
    LeftHand,
    RightHand,
    Feet,
}

/// How much of each shape a mouth makes, 0 to 1. Someone whose
/// model has neither shapes nor a jaw keeps it shut: the Grunt nods
/// ([`Person::nod`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mouth {
    pub closed: f32,
    pub open: f32,
    pub round: f32,
    pub teeth: f32,
    pub wide: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Expression {
    Calm,
    Cross,
    Shocked,
    Smug,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prop {
    pub id: Id,
    pub map: String,
    /// `mach:objects/...`, `scen:...`, `weap:...`, or a `mode:` alone.
    pub object: String,
    pub variant: Option<String>,
    /// Where its foot stands.
    pub at: [f32; 3],
    pub facing: f32,
    /// Tipped forward, and over to its left.
    pub tip: [f32; 2],
    pub scale: f32,
    /// In someone's hand: `at`, `facing` and `tip` are then from the hand.
    pub held: Option<(Id, Hand)>,
}

impl Default for Prop {
    fn default() -> Self {
        Self {
            id: 0,
            map: String::new(),
            object: String::new(),
            variant: None,
            at: [0.0; 3],
            facing: 0.0,
            tip: [0.0; 2],
            scale: 1.0,
            held: None,
        }
    }
}

/// A light that can be moved. There may be any number; the eight strongest
/// draw, and the four strongest of those cast shadows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Light {
    pub id: Id,
    pub at: [f32; 3],
    pub kind: LightKind,
    /// Red, green and blue as a colour picker has them, 0 to 1.
    pub colour: [f32; 3],
    /// 1 is a full light, 0 none, at any distance inside its reach.
    pub strength: f32,
    /// How wide its shadows' edges are: the size of the lamp, world units.
    pub soft: f32,
}

impl Default for Light {
    fn default() -> Self {
        Self { id: 0, at: [2.0, -2.0, 3.0], kind: LightKind::default(), colour: [1.0; 3], strength: 1.0, soft: 0.15 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LightKind {
    /// Shines at a place, `wide` degrees across.
    Spot { toward: [f32; 3], wide: f32 },
    /// Every way, whole at half its reach and none past it.
    Round { reach: f32 },
}

impl Default for LightKind {
    fn default() -> Self {
        Self::Spot { toward: [0.0, 0.0, 0.5], wide: 70.0 }
    }
}

/// Light from all round.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ambient {
    pub colour: [f32; 3],
    pub strength: f32,
}

impl Default for Ambient {
    fn default() -> Self {
        Self { colour: [0.80, 0.88, 1.0], strength: 0.25 }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backdrop {
    /// The blue lines on black.
    #[default]
    Grid,
    /// A floor that curves up into a wall, all one colour.
    Plain { colour: [f32; 3] },
    /// A level. The middle of the stage stands `at` in it, and the stage's
    /// front is turned to `facing`.
    Level { map: String, at: [f32; 3], facing: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Camera {
    pub at: [f32; 3],
    pub toward: [f32; 3],
    /// How much the lens sees across the picture's shorter side, degrees.
    pub lens: f32,
    /// Leans the picture to the right.
    pub tilt: f32,
    pub shake: Shake,
}

impl Default for Camera {
    fn default() -> Self {
        Self { at: [2.6, -1.6, 0.8], toward: [0.0, 0.0, 0.45], lens: 40.0, tilt: 0.0, shake: Shake::default() }
    }
}

/// A camera in someone's hands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shake {
    /// 0 is on a stand, 1 is running.
    pub amount: f32,
    /// Two shots with other numbers shake another way.
    pub seed: u32,
}

/// What is sharp, and how soft the rest is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Focus {
    pub on: Target,
    /// 0 is sharp all over, 1 the softest.
    pub blur: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fade {
    pub colour: [f32; 3],
    /// 0 none, 1 the colour alone.
    pub amount: f32,
}

impl Moment {
    pub fn person(&self, id: Id) -> Option<&Person> {
        self.people.iter().find(|p| p.id == id)
    }

    pub fn prop(&self, id: Id) -> Option<&Prop> {
        self.props.iter().find(|p| p.id == id)
    }
}
