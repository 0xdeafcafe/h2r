//! The things of a level that come along with a structure: its doors,
//! lifts, teleporters, scenery, lights and decals
//! (docs/apps/studio/structure-pack.md, "What comes along").
//!
//! Never what a game is played with: where players start, flags, weapons
//! and vehicles are the map maker's to place. Only a whole level
//! brings them, and a map leaves them out until it is asked for them
//! ([`crate::Placed::played`]).

use std::collections::BTreeSet;

use building_kit::Material;
use mesh_edit::math::Vec3;
use serde::{Deserialize, Serialize};

use crate::level::{Level, points};
use crate::matter::{Matter, Words, matter};
use crate::near::Near;
use crate::recipe::Recipe;
use crate::take::{Taken, Volumes};

/// How far past the volume a thing may stand: a door is in the middle of
/// the doorway a side runs along.
const PAST: f32 = 0.25;
/// A thing further from the structure than this is not on it.
const ON_IT: f32 = 3.0;
/// A decal further from a face than this is on something else.
const DECAL: f32 = 0.15;

/// The field that says which group turns a device on, and which moves it.
pub const GROUPS: [&str; 2] = ["power group", "position group"];
/// The field two ends of a teleporter share.
pub const CHANNEL: &str = "identifier";
/// What kind of netgame flag a teleporter's end is.
pub const FLAG_TYPE: &str = "type";
/// Its way in, and its way out.
pub const TELEPORTER: [i64; 2] = [7, 8];

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThingKind {
    Scenery,
    /// A door, a lift or anything else that moves.
    Machine,
    /// A switch.
    Control,
    Crate,
    Sound,
    Light,
    Decal,
    /// One end of one.
    Teleporter,
    /// Where a player starts.
    Start,
    /// A flag, or another place a game is played at.
    Flag,
    Vehicle,
    Weapon,
    /// Grenades and the like.
    Equipment,
    /// What a multiplayer game puts there for players to pick up.
    Pickup,
}

impl ThingKind {
    pub fn name(self) -> &'static str {
        match self {
            ThingKind::Scenery => "scenery",
            ThingKind::Machine => "door or lift",
            ThingKind::Control => "switch",
            ThingKind::Crate => "crate",
            ThingKind::Sound => "sound",
            ThingKind::Light => "light",
            ThingKind::Decal => "decal",
            ThingKind::Teleporter => "teleporter",
            ThingKind::Start => "player start",
            ThingKind::Flag => "flag or game place",
            ThingKind::Vehicle => "vehicle",
            ThingKind::Weapon => "weapon",
            ThingKind::Equipment => "equipment",
            ThingKind::Pickup => "pickup",
        }
    }

    /// Whether a game is played with it.
    pub fn is_played(self) -> bool {
        matches!(
            self,
            ThingKind::Start
                | ThingKind::Flag
                | ThingKind::Vehicle
                | ThingKind::Weapon
                | ThingKind::Equipment
                | ThingKind::Pickup
        )
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Whole(i64),
    Real(f32),
    /// A place in the level, or in the structure once it is packed.
    Place(Vec3),
}

/// Something placed in a level.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Thing {
    pub kind: ThingKind,
    /// Its row in its own list of the level's scenario.
    pub index: u32,
    /// The tag it places, by path. A teleporter's end has none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tag: String,
    pub at: Vec3,
    /// Yaw, pitch and roll, in radians.
    pub turn: Vec3,
    pub scale: f32,
    /// What else its row says, by the scenario editor's names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<(String, Field)>,
}

impl Thing {
    pub fn whole(&self, field: &str) -> Option<i64> {
        self.fields.iter().find_map(|(name, value)| match value {
            Field::Whole(n) if name == field => Some(*n),
            _ => None,
        })
    }

    /// The device groups it is in.
    fn groups(&self) -> impl Iterator<Item = i64> + '_ {
        let device = matches!(self.kind, ThingKind::Machine | ThingKind::Control);
        let groups = GROUPS.into_iter().filter(move |_| device);
        groups.filter_map(|g| self.whole(g)).filter(|g| *g >= 0)
    }
}

/// What comes along with a structure, as places in [`Level::things`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Along {
    pub things: Vec<u32>,
    /// Trees, bushes and rocks inside the volume, left with the ground.
    pub nature: Vec<u32>,
    /// Ends of teleporters whose other end is somewhere else.
    pub one_ended: Vec<u32>,
    /// Doors, lifts and switches that work with one that is left behind.
    pub parted: Vec<u32>,
}

impl Along {
    /// How many of each kind come along, by kind.
    pub fn counts(&self, level: &Level) -> Vec<(ThingKind, usize)> {
        let mut out: Vec<(ThingKind, usize)> = Vec::new();
        for i in &self.things {
            let kind = level.things[*i as usize].kind;
            match out.iter_mut().find(|(k, _)| *k == kind) {
                Some((_, n)) => *n += 1,
                None => out.push((kind, 1)),
            }
        }
        out.sort_unstable();
        out
    }
}

/// Whether a thing put down in a level is a rock or a plant.
fn is_nature(thing: &Thing, words: &Words) -> bool {
    matches!(thing.kind, ThingKind::Scenery | ThingKind::Crate) && {
        let is = matter(&Material::new(&thing.tag, false), words);
        matches!(is, Matter::Ground | Matter::Plant)
    }
}

/// The things of `level` that belong to a structure taken out of it.
pub fn along(level: &Level, recipe: &Recipe, taken: &Taken, words: &Words) -> Along {
    let mut out = Along::default();
    if level.things.is_empty() {
        return out;
    }
    if recipe.is_whole() {
        out.things = all_there(level, recipe);
        if !recipe.keep_ground {
            out.things.retain(|i| !is_nature(&level.things[*i as usize], words));
        }
    } else {
        on_it(level, recipe, taken, words, &mut out);
    }

    let coming: BTreeSet<u32> = out.things.iter().copied().collect();
    let others = level.things.iter().enumerate();
    let groups_left: BTreeSet<i64> = others
        .filter(|(i, _)| !coming.contains(&(*i as u32)))
        .flat_map(|(_, t)| t.groups())
        .collect();
    let end = |t: &Thing| {
        let kind = (t.kind == ThingKind::Teleporter).then(|| t.whole(FLAG_TYPE));
        Some((kind.flatten()?, t.whole(CHANNEL)?))
    };
    let ends: BTreeSet<(i64, i64)> = out
        .things
        .iter()
        .filter_map(|i| end(&level.things[*i as usize]))
        .collect();
    let [from, to] = TELEPORTER;
    for i in &out.things {
        let thing = &level.things[*i as usize];
        if thing.groups().any(|g| groups_left.contains(&g)) {
            out.parted.push(*i);
        }
        if let Some((kind, channel)) = end(thing) {
            let other = if kind == from { to } else { from };
            if !ends.contains(&(other, channel)) {
                out.one_ended.push(*i);
            }
        }
    }
    out
}

/// The things in a level.
fn all_there(level: &Level, recipe: &Recipe) -> Vec<u32> {
    let leave = Volumes::new(level, &recipe.leave.volumes, true);
    let things = level.things.iter().enumerate();
    things
        .map(|(i, t)| (i as u32, t))
        .filter(|(i, _)| !level.elsewhere.contains(i))
        .filter(|(_, t)| !leave.nearly_hold(level, t.at, 0.0))
        .map(|(i, _)| i)
        .collect()
}

/// The things on a structure, and the nature that stays with the ground.
fn on_it(level: &Level, recipe: &Recipe, taken: &Taken, words: &Words, out: &mut Along) {
    let cut = Volumes::new(level, &recipe.cut, false);
    let leave = Volumes::new(level, &recipe.leave.volumes, true);
    let faces = Near::new(ON_IT, taken.faces.iter().map(|f| points(&f.face)));
    for (i, thing) in level.things.iter().enumerate() {
        if thing.kind.is_played() {
            continue;
        }
        if !cut.nearly_hold(level, thing.at, PAST) || leave.nearly_hold(level, thing.at, 0.0) {
            continue;
        }
        let near = match thing.kind {
            ThingKind::Decal => DECAL,
            _ => ON_IT,
        };
        if !faces.to(thing.at).is_some_and(|far| far <= near) {
            continue;
        }
        if is_nature(thing, words) && !recipe.keep_ground {
            out.nature.push(i as u32);
        } else {
            out.things.push(i as u32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{STONE, Sketch, recipe};
    use crate::recipe::Volume;
    use crate::take::take;

    fn thing(kind: ThingKind, tag: &str, at: Vec3) -> Thing {
        Thing {
            kind,
            index: 0,
            tag: tag.into(),
            at,
            turn: [0.0; 3],
            scale: 1.0,
            fields: Vec::new(),
        }
    }

    fn with(mut thing: Thing, fields: &[(&str, i64)]) -> Thing {
        let field = |(name, n): &(&str, i64)| (name.to_string(), Field::Whole(*n));
        thing.fields = fields.iter().map(field).collect();
        thing
    }

    /// What comes along with a box eight wide, six deep and four high.
    fn coming(things: Vec<Thing>) -> (Level, Along) {
        let mut s = Sketch::new();
        s.cuboid([0.0; 3], [8.0, 6.0, 4.0], STONE);
        let mut level = s.level();
        level.things = things;
        let recipe = recipe(vec![Volume::Prism {
            prism: vec![[0.0, 0.0], [8.0, 0.0], [8.0, 6.0], [0.0, 6.0]],
            from: 0.0,
            to: 9.0,
        }]);
        let words = Words::default();
        let taken = take(&level, &recipe, &words);
        let along = along(&level, &recipe, &taken, &words);
        (level, along)
    }

    #[test]
    fn what_is_on_a_structure_comes_along() {
        use ThingKind::*;
        let (level, along) = coming(vec![
            thing(Machine, "door", [8.1, 3.0, 0.0]),
            thing(Machine, "door", [9.0, 3.0, 0.0]),
            thing(Light, "lamp", [4.0, 3.0, 5.0]),
            thing(Light, "lamp", [4.0, 3.0, 8.0]),
            thing(Decal, "sign", [4.0, 0.0, 2.0]),
            thing(Decal, "sign", [4.0, 0.5, 2.0]),
            thing(
                Scenery,
                r"scenarios\objects\nature\trees\oak",
                [2.0, 2.0, 4.0],
            ),
            thing(Scenery, r"scenarios\objects\solo\antenna", [2.0, 2.0, 4.0]),
        ]);
        assert_eq!(along.things, [0, 2, 4, 7]);
        assert_eq!(along.nature, [6]);
        assert_eq!(
            along.counts(&level),
            [(Scenery, 1), (Machine, 1), (Light, 1), (Decal, 1)]
        );
        assert!(along.one_ended.is_empty() && along.parted.is_empty());
    }

    #[test]
    fn a_pair_that_is_parted_is_listed() {
        use ThingKind::*;
        let end = |kind: i64, channel: i64, x: f32| {
            let fields = [(FLAG_TYPE, kind), (CHANNEL, channel)];
            with(thing(Teleporter, "", [x, 1.0, 4.0]), &fields)
        };
        let device = |kind, group: i64, x: f32| {
            with(thing(kind, "it", [x, 1.0, 4.0]), &[(GROUPS[1], group)])
        };
        let (_, along) = coming(vec![
            end(7, 1, 1.0),
            end(8, 1, 7.0),
            end(7, 2, 2.0),
            end(8, 2, 40.0),
            device(Machine, 5, 3.0),
            device(Control, 5, 30.0),
            device(Machine, 6, 3.0),
            device(Control, 6, 4.0),
            device(Machine, -1, 5.0),
        ]);
        assert_eq!(along.things, [0, 1, 2, 4, 6, 7, 8]);
        assert_eq!(along.one_ended, [2]);
        assert_eq!(along.parted, [4]);
    }
}
