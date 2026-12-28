//! What a map says of one tag it can place, as the caller read it.

use serde::{Deserialize, Serialize};

/// What a thing is, from its tag's group.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Scenery,
    Crate,
    Machine,
    Control,
    Vehicle,
    Weapon,
    /// Ammunition, grenades and power-ups.
    Equipment,
    Creature,
    /// A sound with a place and no model.
    Sound,
    /// A set of small meshes painted over the ground.
    Decorator,
    /// A picture laid on a surface.
    Decal,
    /// An object in a level's own geometry. No tag places it.
    Geometry,
}

impl Kind {
    /// The kind of a tag group's four letters. `None` for a group that is
    /// not placed by hand. A living character (`bipd`) is one: it comes from
    /// a squad.
    pub fn of_group(group: &str) -> Option<Kind> {
        Some(match group {
            "scen" => Kind::Scenery,
            "bloc" => Kind::Crate,
            "mach" => Kind::Machine,
            "ctrl" => Kind::Control,
            "vehi" => Kind::Vehicle,
            "weap" => Kind::Weapon,
            "eqip" => Kind::Equipment,
            "crea" => Kind::Creature,
            "ssce" => Kind::Sound,
            "DECR" => Kind::Decorator,
            "deca" => Kind::Decal,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Scenery => "scenery",
            Kind::Crate => "crate",
            Kind::Machine => "machine",
            Kind::Control => "control",
            Kind::Vehicle => "vehicle",
            Kind::Weapon => "weapon",
            Kind::Equipment => "equipment",
            Kind::Creature => "creature",
            Kind::Sound => "sound",
            Kind::Decorator => "decorator",
            Kind::Decal => "decal",
            Kind::Geometry => "level geometry",
        }
    }
}

/// The side a creature is on, from its own tag.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Team {
    Flood,
    Sentinel,
    /// Any other, or none.
    Other,
}

/// Whether and how a thing moves once it is placed.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Moves {
    Still,
    /// It has an animation and stays where it is.
    Animated,
    /// A door, a lift or a wheel: it runs by itself or from a switch.
    Works,
    /// It has a body, and a push or a blast moves it.
    Pushed,
    Driven,
    Alive,
}

impl Moves {
    pub fn name(self) -> &'static str {
        match self {
            Moves::Still => "still",
            Moves::Animated => "animated",
            Moves::Works => "works",
            Moves::Pushed => "can be pushed",
            Moves::Driven => "driven",
            Moves::Alive => "alive",
        }
    }
}

/// A tag another tag names, which has to come with it into a new map.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Need {
    pub group: String,
    pub path: String,
}

/// One tag of one map.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Evidence {
    pub kind: Kind,
    /// The tag's group, four letters.
    pub group: String,
    pub path: String,
    pub map: String,
    /// The shaders its render model draws with, or a decorator set's, by tag
    /// path, each once. A decal's bitmap.
    pub materials: Vec<String>,
    /// Whether it has a render model.
    pub model: bool,
    /// The tag's own bounding radius, world units. Often a round number
    /// someone typed.
    pub radius: f32,
    /// The render model's extents, world units.
    pub extents: Option<[f32; 3]>,
    pub collision: bool,
    pub physics: bool,
    pub animation: bool,
    /// Scenery whose tag says it is simulated.
    pub simulated: bool,
    /// The groups of what is attached to it: `ligh`, `lens`, `effe`, `lsnd`.
    pub attachments: Vec<String>,
    pub team: Option<Team>,
    /// The objects its model's variants carry, by path: a hull's turrets.
    pub carries: Vec<String>,
    /// What its tag, model and attachments name.
    pub needs: Vec<Need>,
}

impl Evidence {
    /// A tag with nothing known of it but its name.
    pub fn new(kind: Kind, group: &str, path: &str, map: &str) -> Evidence {
        Evidence {
            kind,
            group: group.to_string(),
            path: path.to_string(),
            map: map.to_string(),
            materials: Vec::new(),
            model: false,
            radius: 0.0,
            extents: None,
            collision: false,
            physics: false,
            animation: false,
            simulated: false,
            attachments: Vec::new(),
            team: None,
            carries: Vec::new(),
            needs: Vec::new(),
        }
    }

    pub fn moves(&self) -> Moves {
        match self.kind {
            Kind::Vehicle => Moves::Driven,
            Kind::Creature => Moves::Alive,
            Kind::Weapon | Kind::Equipment => Moves::Pushed,
            Kind::Machine => Moves::Works,
            Kind::Crate if self.physics => Moves::Pushed,
            Kind::Scenery if self.physics && self.simulated => Moves::Pushed,
            Kind::Scenery | Kind::Crate | Kind::Control if self.animation => Moves::Animated,
            _ => Moves::Still,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_living_character_is_not_placed_by_hand() {
        assert_eq!(Kind::of_group("bipd"), None);
        assert_eq!(Kind::of_group("DECR"), Some(Kind::Decorator));
    }

    #[test]
    fn scenery_moves_only_when_its_tag_says_it_is_simulated() {
        let mut e = Evidence::new(Kind::Scenery, "scen", r"base\post", "one");
        assert_eq!(e.moves(), Moves::Still);
        e.physics = true;
        assert_eq!(e.moves(), Moves::Still);
        e.simulated = true;
        assert_eq!(e.moves(), Moves::Pushed);

        let mut e = Evidence::new(Kind::Crate, "bloc", r"base\box", "one");
        e.animation = true;
        assert_eq!(e.moves(), Moves::Animated);
        e.physics = true;
        assert_eq!(e.moves(), Moves::Pushed);
    }
}
