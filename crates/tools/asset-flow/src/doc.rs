//! The document of one asset.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::Error;
use crate::marks::Physics;

/// What this version writes.
pub const FORMAT: u32 = 1;
/// World units in a metre.
pub const UNITS_PER_METRE: f32 = 1.0 / 3.048;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Vehicle,
    Weapon,
    Skybox,
}

/// What it began as.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Start {
    #[default]
    Scratch,
    /// One in the game, by its address (`vehi:objects\vehicles\warthog\warthog`).
    From(String),
}

/// How a step was made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    #[default]
    None,
    Import,
    Build,
    Ai,
}

/// Everything about one new vehicle, weapon or skybox.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Asset {
    pub format: u32,
    pub name: String,
    pub kind: Kind,
    #[serde(default)]
    pub start: Start,
    #[serde(default)]
    pub concept: Concept,
    #[serde(default)]
    pub model: Model,
    /// Each material of the model by name.
    #[serde(default)]
    pub materials: BTreeMap<String, Material>,
    #[serde(default)]
    pub physics: Physics,
    #[serde(default)]
    pub damage: Damage,
    #[serde(default)]
    pub effects: Vec<Attach>,
    #[serde(default)]
    pub sounds: Vec<Attach>,
    /// What the game's own things lend until this has its own: a slot
    /// (`seat_animations`, `engine_sound`, `tyre_dust`) and the address of
    /// the thing in the game that lends it.
    #[serde(default)]
    pub borrowed: BTreeMap<String, String>,
}

/// The picture everything after it is made from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Concept {
    #[serde(default)]
    pub way: Way,
    /// What the person asked for, in their words.
    #[serde(default)]
    pub words: String,
    /// Pictures it goes by: files in the package, or tags whose picture is
    /// rendered when it is asked for.
    #[serde(default)]
    pub like: Vec<String>,
    #[serde(default)]
    pub tries: Vec<Try>,
    /// The try that was picked, by its place in `tries`.
    #[serde(default)]
    pub picked: Option<usize>,
    /// The same thing from each side, at one scale.
    #[serde(default)]
    pub sheet: Option<Sheet>,
    /// How long the real thing is, nose to tail, in world units.
    #[serde(default)]
    pub length: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Try {
    pub picture: String,
    /// What was asked for, when it differs from the concept's words now.
    #[serde(default)]
    pub words: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum View {
    /// Its left side, nose to the left.
    Left,
    Front,
    /// From above, nose to the left.
    Top,
    Back,
}

impl View {
    pub const ALL: [View; 4] = [View::Left, View::Front, View::Top, View::Back];
}

/// One picture with the four views, and where each is in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sheet {
    pub picture: String,
    /// `[x, y, width, height]` in pixels, tight round what is drawn.
    pub views: BTreeMap<View, [u32; 4]>,
    /// World units a pixel, one number for every view.
    pub scale: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Model {
    #[serde(default)]
    pub way: Way,
    /// The `.glb` in the package.
    #[serde(default)]
    pub file: Option<String>,
    /// The recipe it was built from (`mesh-recipe`), when it has one: AI
    /// writes and mends the recipe, and the mesh is made from it here.
    #[serde(default)]
    pub recipe: Option<String>,
    #[serde(default)]
    pub parts: Vec<Part>,
    /// Another mesh it bumps by; made from the model when none.
    #[serde(default)]
    pub bumps: Option<String>,
}

/// A part that is its own node in the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub name: String,
    pub role: Role,
    /// What it turns about, in the model's space.
    #[serde(default)]
    pub pivot: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Body,
    Wheel,
    /// Turns left and right on the body, and carries what is on it.
    TurretYaw,
    /// Tips up and down on its turret.
    TurretPitch,
    Door,
    /// Moves with the body and can break off.
    Panel,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    #[default]
    Paint,
    BareMetal,
    Rubber,
    Cloth,
    Glass,
    /// Lights up by itself.
    Glow,
    /// The shine of a Covenant shell, which shifts colour with the angle.
    Shell,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Material {
    #[serde(default)]
    pub way: Way,
    #[serde(default)]
    pub look: Look,
    /// Files in the package.
    #[serde(default)]
    pub colour: Option<String>,
    #[serde(default)]
    pub bumps: Option<String>,
    #[serde(default)]
    pub shine: Option<String>,
    /// A shader in the game it uses as it is, instead.
    #[serde(default)]
    pub shader: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hurt {
    Minor,
    Medium,
    Major,
    Destroyed,
}

impl Hurt {
    pub const ALL: [Hurt; 4] = [Hurt::Minor, Hurt::Medium, Hurt::Major, Hurt::Destroyed];

    /// How much of its health is left when it begins.
    pub fn begins(self) -> f32 {
        match self {
            Hurt::Minor => 0.75,
            Hurt::Medium => 0.5,
            Hurt::Major => 0.25,
            Hurt::Destroyed => 0.0,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Damage {
    #[serde(default)]
    pub way: Way,
    /// Its health; the one it started from has the game's when none.
    #[serde(default)]
    pub health: Option<f32>,
    /// The mesh it shows in each state, a `.glb` in the package.
    #[serde(default)]
    pub shown: BTreeMap<Hurt, String>,
    /// The parts that come off when a state begins.
    #[serde(default)]
    pub loses: BTreeMap<Hurt, BTreeSet<String>>,
}

/// An effect or a sound, and what sets it off.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Attach {
    /// `engine_idle`, `engine_drive`, `skid`, `horn`, `hit`, `explode`,
    /// `exhaust`, `dust`, `headlamps`, or a word of the person's own.
    pub when: String,
    #[serde(default)]
    pub way: Way,
    /// The mark or part it is at; the middle of the thing when none.
    #[serde(default)]
    pub at: Option<String>,
    /// A file in the package, or the address of a tag in the game.
    pub what: String,
}

/// Whether `name` can name a tag, a bone and a file.
pub fn is_name(name: &str) -> bool {
    (1..=31).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

impl Asset {
    pub fn new(name: &str, kind: Kind, start: Start) -> Result<Self, Error> {
        if !is_name(name) {
            return Err(Error::Name(name.to_owned()));
        }
        Ok(Self {
            format: FORMAT,
            name: name.to_owned(),
            kind,
            start,
            concept: Concept::default(),
            model: Model::default(),
            materials: BTreeMap::new(),
            physics: Physics::default(),
            damage: Damage::default(),
            effects: Vec::new(),
            sounds: Vec::new(),
            borrowed: BTreeMap::new(),
        })
    }

    /// Where its files are in the package.
    pub fn folder(&self) -> String {
        format!("assets/{}", self.name)
    }

    /// The document's own file.
    pub fn file(&self) -> String {
        format!("{}/asset.yaml", self.folder())
    }

    /// The files of the package its tags are built from, each once. The
    /// concept's pictures are not among them: nothing in the game is made
    /// from those.
    pub fn inputs(&self) -> Vec<String> {
        let model = [&self.model.file, &self.model.recipe, &self.model.bumps];
        let materials = self.materials.values().flat_map(|m| [&m.colour, &m.bumps, &m.shine]);
        // A tag of the game has its class before a colon; a file has none.
        let attached = self.effects.iter().chain(&self.sounds).map(|a| &a.what).filter(|what| !what.contains(':'));
        let all = model.into_iter().chain(materials).flatten().chain(self.damage.shown.values()).chain(attached);
        all.cloned().collect::<BTreeSet<_>>().into_iter().collect()
    }

    /// The tag path everything it becomes is under.
    pub fn tag_path(&self) -> String {
        let folder = match self.kind {
            Kind::Vehicle => r"objects\vehicles",
            Kind::Weapon => r"objects\weapons",
            Kind::Skybox => "skies",
        };
        format!(r"{folder}\{0}\{0}", self.name)
    }

    pub fn part(&self, name: &str) -> Option<&Part> {
        self.model.parts.iter().find(|p| p.name == name)
    }

    /// The picture that was picked.
    pub fn picture(&self) -> Option<&Try> {
        self.concept.tries.get(self.concept.picked?)
    }

    /// Whether the document holds together. What is only unfinished is said
    /// by [`crate::steps`], and never refused.
    pub fn check(&self) -> Result<(), Error> {
        if self.format > FORMAT {
            return Err(Error::Newer(self.format));
        }
        if !is_name(&self.name) {
            return Err(Error::Name(self.name.clone()));
        }
        let mut seen = BTreeSet::new();
        for part in &self.model.parts {
            if !is_name(&part.name) {
                return Err(Error::Name(part.name.clone()));
            }
            if !seen.insert(&part.name) {
                return Err(Error::Part(part.name.clone()));
            }
            if part.pivot.iter().any(|v| !v.is_finite()) {
                return Err(Error::Number(format!("{}'s pivot", part.name)));
            }
        }
        if self.concept.length.is_some_and(|l| !(l.is_finite() && l > 0.0)) {
            return Err(Error::Number("the length".into()));
        }
        self.physics.check()
    }
}
