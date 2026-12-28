//! What a map's water is: the document, and the edits that change it.
//!
//! The height of the map's water level is the ground's own
//! ([`ground_edit::Op::Water`]), for paint and the shore go by it. How that
//! water looks and moves is here, and so is all other water.

use serde::{Deserialize, Serialize};

use crate::halo::Halo;
use crate::look::Look;
use crate::{Result, bad, within};

/// The most bodies of water a map has beside its level.
pub const MAX_BODIES: usize = 64;
/// The most looks of its own a map has.
pub const MAX_LOOKS: usize = 32;
/// The most bends a river has.
pub const MAX_BENDS: usize = 256;
/// How far from the origin water may be, in world units, any way.
pub const LIMIT: f32 = 100_000.0;
/// The highest and lowest it may stand.
pub const MAX_Z: f32 = 4_096.0;

/// A map's water.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Waters {
    pub level: Level,
    /// Later ones win nothing: where two overlap, the higher water shows.
    pub bodies: Vec<Body>,
    /// The map's own looks. One with a preset's name takes its place.
    pub looks: Vec<Look>,
}

/// What it is like under water.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Under {
    /// How far one sees, in world units.
    pub fog: f32,
    /// The colour it fades to, in linear light, 0 to 1.
    pub colour: [f32; 3],
    /// A sound of the game's, by name, for as long as the eye is under.
    pub sound: Option<String>,
    /// Whether a player who stays under drowns.
    pub drown: bool,
}

impl Default for Under {
    fn default() -> Under {
        Under { fog: 6.0, colour: [0.01, 0.03, 0.045], sound: None, drown: false }
    }
}

/// The water everything below the ground's water level is under.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Level {
    pub look: String,
    /// Which Halo's water it is drawn as.
    #[serde(skip_serializing_if = "Halo::is_usual")]
    pub of: Halo,
    /// Whether things float on it.
    pub floats: bool,
    /// The way it drifts, in world units a second.
    pub flow: [f32; 2],
    /// How far it goes on past the ground, in world units, so a sea has a
    /// horizon.
    pub past: f32,
    /// How deep it is out there.
    pub deep: f32,
    pub under: Under,
}

impl Default for Level {
    fn default() -> Level {
        Level { look: "sea".into(), of: Halo::default(), floats: true, flow: [0.0; 2], past: 0.0, deep: 8.0, under: Under::default() }
    }
}

fn floats() -> bool {
    true
}

fn deep() -> f32 {
    4.0
}

/// Water in one place.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Body {
    /// Names it: letters, digits, `-` and `_`.
    pub id: String,
    pub look: String,
    /// Which Halo's water it is drawn as.
    #[serde(default, skip_serializing_if = "Halo::is_usual")]
    pub of: Halo,
    pub shape: Shape,
    /// Whether things float on it.
    #[serde(default = "floats")]
    pub floats: bool,
    /// The way it drifts, in world units a second. A river goes by its own
    /// speed instead.
    #[serde(default)]
    pub flow: [f32; 2],
    /// How deep a rectangle or an outline is where there is no ground under
    /// it, as in a building.
    #[serde(default = "deep")]
    pub deep: f32,
    #[serde(default)]
    pub under: Under,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// A flat rectangle, dragged out.
    Rectangle {
        /// Its middle.
        at: [f32; 2],
        size: [f32; 2],
        /// Degrees, counter-clockwise seen from above.
        #[serde(default)]
        turn: f32,
        z: f32,
    },
    /// A flat shape, corner by corner, either way round.
    Outline { points: Vec<[f32; 2]>, z: f32 },
    /// All the ground below `z` that water at `at` runs to. Its shore follows
    /// the ground.
    Lake { at: [f32; 2], z: f32 },
    /// Water down a path, from its source to its mouth. It never runs uphill:
    /// it stands behind a hump until it is over it.
    River {
        path: Vec<Bend>,
        /// How deep it is where nothing holds it up, in world units.
        deep: f32,
        /// How fast it is at its source, in world units a second. Where it is
        /// narrow or shallow it is faster.
        speed: f32,
    },
}

/// A place a river passes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bend {
    pub at: [f32; 2],
    pub width: f32,
}

/// Everything that changes a map's water.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    Level {
        level: Level,
    },
    /// Adds a body, or puts it in the place of the one with its id.
    Put {
        body: Body,
        /// Where a new one goes in the list; last when not given.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<usize>,
    },
    Remove {
        id: String,
    },
    /// Adds a look, or puts it in the place of the one with its name.
    PutLook {
        look: Look,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<usize>,
    },
    /// Refused when it is a look of the map's own that water still has, and
    /// no preset has that name.
    RemoveLook {
        name: String,
    },
}

fn find<T>(what: &str, name: &str, all: &[T], of: impl Fn(&T) -> &str) -> Result<usize> {
    all.iter().position(|x| of(x) == name).ok_or_else(|| bad(what, format!("there is none called {name:?}")))
}

/// Puts `new` in the place of the one that is `same`, or in the list. Gives
/// what it took the place of and where.
fn put<T>(all: &mut Vec<T>, new: T, at: Option<usize>, same: impl Fn(&T) -> bool) -> (usize, Option<T>) {
    match all.iter().position(same) {
        Some(i) => (i, Some(std::mem::replace(&mut all[i], new))),
        None => {
            let i = at.unwrap_or(all.len()).min(all.len());
            all.insert(i, new);
            (i, None)
        }
    }
}

impl Waters {
    pub fn body(&self, id: &str) -> Option<&Body> {
        self.bodies.iter().find(|b| b.id == id)
    }

    /// A look by name: the map's own, or a preset.
    pub fn look(&self, name: &str) -> Option<Look> {
        self.looks
            .iter()
            .find(|l| l.name == name)
            .cloned()
            .or_else(|| Look::presets().into_iter().find(|l| l.name == name))
    }

    /// `kind-1`, `kind-2` and so on: the first no body has.
    pub fn new_id(&self, kind: &str) -> String {
        (1..).map(|k| format!("{kind}-{k}")).find(|id| self.body(id).is_none()).unwrap_or_default()
    }

    /// Does `op` and gives the op that undoes it.
    pub fn apply(&mut self, op: &Op) -> Result<Op> {
        let mut next = self.clone();
        let undo = match op.clone() {
            Op::Level { level } => Op::Level { level: std::mem::replace(&mut next.level, level) },
            Op::Put { body, at } => {
                let id = body.id.clone();
                match put(&mut next.bodies, body, at, |b| b.id == id) {
                    (i, Some(was)) => Op::Put { body: was, at: Some(i) },
                    (_, None) => Op::Remove { id },
                }
            }
            Op::Remove { id } => {
                let i = find("water", &id, &next.bodies, |b| &b.id)?;
                Op::Put { body: next.bodies.remove(i), at: Some(i) }
            }
            Op::PutLook { look, at } => {
                let name = look.name.clone();
                match put(&mut next.looks, look, at, |l| l.name == name) {
                    (i, Some(was)) => Op::PutLook { look: was, at: Some(i) },
                    (_, None) => Op::RemoveLook { name },
                }
            }
            Op::RemoveLook { name } => {
                let i = find("look", &name, &next.looks, |l| &l.name)?;
                Op::PutLook { look: next.looks.remove(i), at: Some(i) }
            }
        };
        next.check()?;
        *self = next;
        Ok(undo)
    }

    /// Refuses a document no op could have made: for one read from a file.
    pub fn check(&self) -> Result<()> {
        if self.bodies.len() > MAX_BODIES {
            return Err(bad("water", format!("{} bodies; a map holds {MAX_BODIES}", self.bodies.len())));
        }
        if self.looks.len() > MAX_LOOKS {
            return Err(bad("look", format!("{} looks; a map holds {MAX_LOOKS}", self.looks.len())));
        }
        for (i, look) in self.looks.iter().enumerate() {
            look.check()?;
            if self.looks[..i].iter().any(|l| l.name == look.name) {
                return Err(bad("look", format!("two are called {:?}", look.name)));
            }
        }
        let known = |who: &str, look: &str| match self.look(look) {
            Some(_) => Ok(()),
            None => Err(bad(who, format!("there is no look called {look:?}"))),
        };
        known("water level", &self.level.look)?;
        flows("water level", self.level.flow)?;
        within("water level's reach past the map", self.level.past, 0.0, 65_536.0)?;
        within("water level's depth past the map", self.level.deep, 0.0, MAX_Z)?;
        self.level.under.check("water level")?;
        for (i, body) in self.bodies.iter().enumerate() {
            let id = &body.id;
            let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
            if id.is_empty() || id.len() > 64 || !id.chars().all(plain) || id == crate::LEVEL {
                return Err(bad(
                    "water",
                    format!(
                        "{id:?} cannot name a body: 1 to 64 letters, digits, '-' and '_', and not {:?}",
                        crate::LEVEL
                    ),
                ));
            }
            if self.bodies[..i].iter().any(|b| b.id == *id) {
                return Err(bad("water", format!("two bodies are called {id:?}")));
            }
            known(id, &body.look)?;
            flows(id, body.flow)?;
            within(&format!("{id}'s depth"), body.deep, 0.0, MAX_Z)?;
            body.under.check(id)?;
            body.shape.check(id)?;
        }
        Ok(())
    }
}

fn flows(who: &str, flow: [f32; 2]) -> Result<()> {
    flow.into_iter().try_for_each(|v| within(&format!("{who}'s flow"), v, -100.0, 100.0).map(drop))
}

impl Under {
    fn check(&self, who: &str) -> Result<()> {
        within(&format!("{who}'s fog under water"), self.fog, 0.01, 1_000.0)?;
        for v in self.colour {
            within(&format!("{who}'s colour under water"), v, 0.0, 1.0)?;
        }
        Ok(())
    }
}

impl Shape {
    /// The height it stands at; a river has none of its own.
    pub fn z(&self) -> Option<f32> {
        match *self {
            Shape::Rectangle { z, .. } | Shape::Outline { z, .. } | Shape::Lake { z, .. } => Some(z),
            Shape::River { .. } => None,
        }
    }

    pub(crate) fn check(&self, id: &str) -> Result<()> {
        let place =
            |p: [f32; 2]| p.into_iter().try_for_each(|v| within(&format!("{id}'s place"), v, -LIMIT, LIMIT).map(drop));
        if let Some(z) = self.z() {
            within(&format!("{id}'s height"), z, -MAX_Z, MAX_Z)?;
        }
        match self {
            Shape::Rectangle { at, size, turn, .. } => {
                place(*at)?;
                size.iter().try_for_each(|&v| within(&format!("{id}'s size"), v, 0.05, LIMIT).map(drop))?;
                within(&format!("{id}'s turn"), *turn, -360.0, 360.0).map(drop)
            }
            Shape::Outline { points, .. } => outline(points).map(drop),
            Shape::Lake { at, .. } => place(*at),
            Shape::River { path, deep, speed } => {
                if !(2..=MAX_BENDS).contains(&path.len()) {
                    return Err(bad(id, format!("a river of {} bends; it takes 2 to {MAX_BENDS}", path.len())));
                }
                for bend in path {
                    place(bend.at)?;
                    within(&format!("{id}'s width"), bend.width, 0.25, 256.0)?;
                }
                if let Some(i) = path.windows(2).position(|w| w[0].at == w[1].at) {
                    return Err(bad(id, format!("bends {i} and {} are in one place", i + 1)));
                }
                within(&format!("{id}'s depth"), *deep, 0.01, 64.0)?;
                within(&format!("{id}'s speed"), *speed, 0.0, 100.0).map(drop)
            }
        }
    }
}

pub(crate) fn outline(points: &[[f32; 2]]) -> Result<ground_edit::outline::Outline> {
    let points = points.iter().map(|p| p.map(f64::from)).collect();
    Ok(ground_edit::outline::Outline::new("water", points)?)
}
