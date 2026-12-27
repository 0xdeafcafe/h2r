//! What a piece is for, from its measurements
//! (docs/tools/building-kit/building-pieces.md, "Roles").

use serde::{Deserialize, Serialize};

use crate::geom::Vec3;

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Wall,
    /// A wall with a doorway through it.
    Doorway,
    Floor,
    /// A flight of steps, or a ramp.
    Stairs,
    Buttress,
    /// Closes a room from above.
    Roof,
    /// A long narrow floor seen from below too.
    Bridge,
    /// Its edges are broken, not cut.
    Broken,
    /// Long and thin: covers a joint.
    Trim,
    /// Rock or ground that meets stonework.
    GroundJoin,
    /// Gives light. Only a module is one.
    Lamp,
}

impl Role {
    pub const ALL: [Role; 11] = [
        Role::Wall,
        Role::Doorway,
        Role::Floor,
        Role::Stairs,
        Role::Buttress,
        Role::Roof,
        Role::Bridge,
        Role::Broken,
        Role::Trim,
        Role::GroundJoin,
        Role::Lamp,
    ];

    /// What the window and the report call it.
    pub fn name(self) -> &'static str {
        match self {
            Role::Wall => "Wall",
            Role::Doorway => "Doorway",
            Role::Floor => "Floor",
            Role::Stairs => "Stairs",
            Role::Buttress => "Buttress",
            Role::Roof => "Roof",
            Role::Bridge => "Bridge",
            Role::Broken => "Broken",
            Role::Trim => "Trim",
            Role::GroundJoin => "Ground join",
            Role::Lamp => "Lamp",
        }
    }
}

/// What the role is decided from. Areas are shares of the piece's own.
#[derive(Copy, Clone, Debug, Default)]
pub(crate) struct Measure {
    pub size: Vec3,
    /// Facing up, facing down, and upright.
    pub up: f32,
    pub down: f32,
    pub side: f32,
    /// Facing up at 15 to 45 degrees.
    pub slope: f32,
    pub natural: f32,
    /// In a flight of steps.
    pub steps: f32,
    /// How many of the four sides show at least a tenth of the upright
    /// faces.
    pub sides: usize,
    pub door: bool,
    /// Share of the measured edges' length on edges that zigzag.
    pub broken: f32,
    /// The material says it is broken.
    pub rubble: bool,
}

impl Measure {
    /// The first that holds.
    pub fn role(&self) -> Role {
        let [w, d, h] = self.size;
        let (long, narrow) = (w.max(d), w.min(d));
        let mut sizes = self.size;
        sizes.sort_by(f32::total_cmp);
        if self.natural > 0.5 {
            Role::GroundJoin
        } else if self.steps > 0.5 || (self.slope > 0.5 && h >= 0.5) {
            Role::Stairs
        } else if self.door && self.side > 0.4 {
            Role::Doorway
        } else if self.rubble || self.broken >= 0.25 {
            Role::Broken
        } else if sizes[1] <= 0.75 {
            Role::Trim
        } else if self.up >= 0.25 && self.down >= 0.25 && long >= 4.0 && long >= 3.0 * narrow {
            Role::Bridge
        } else if self.down >= 0.5 {
            Role::Roof
        } else if self.up >= 0.5 {
            Role::Floor
        } else if self.sides >= 3 && h >= 2.0 && h >= 1.5 * long {
            Role::Buttress
        } else {
            Role::Wall
        }
    }
}

/// Words in a material's name that mean broken stone.
pub(crate) fn is_rubble(material: &str) -> bool {
    let name = material.to_ascii_lowercase();
    ["broken", "rubble", "debris", "ruin"]
        .iter()
        .any(|w| name.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_come_from_measurements() {
        let wall = Measure {
            size: [8.0, 0.0, 3.0],
            side: 1.0,
            sides: 1,
            ..Measure::default()
        };
        assert_eq!(wall.role(), Role::Wall);
        assert_eq!(Measure { door: true, ..wall }.role(), Role::Doorway);
        assert_eq!(
            Measure {
                broken: 0.4,
                ..wall
            }
            .role(),
            Role::Broken
        );
        assert_eq!(
            Measure {
                rubble: true,
                ..wall
            }
            .role(),
            Role::Broken
        );
        assert_eq!(
            Measure {
                natural: 0.8,
                ..wall
            }
            .role(),
            Role::GroundJoin
        );
        assert_eq!(
            Measure {
                size: [8.0, 0.2, 0.3],
                ..wall
            }
            .role(),
            Role::Trim
        );
        assert_eq!(
            Measure {
                size: [1.5, 1.0, 5.0],
                sides: 3,
                ..wall
            }
            .role(),
            Role::Buttress
        );
        let floor = Measure {
            size: [8.0, 6.0, 0.0],
            up: 1.0,
            ..Measure::default()
        };
        assert_eq!(floor.role(), Role::Floor);
        assert_eq!(
            Measure {
                up: 0.0,
                down: 1.0,
                ..floor
            }
            .role(),
            Role::Roof
        );
        assert_eq!(
            Measure {
                size: [8.0, 2.0, 0.5],
                up: 0.45,
                down: 0.45,
                ..floor
            }
            .role(),
            Role::Bridge
        );
        assert_eq!(
            Measure {
                size: [2.0, 4.0, 1.0],
                slope: 1.0,
                ..floor
            }
            .role(),
            Role::Stairs
        );
        assert_eq!(
            Measure {
                size: [2.0, 4.0, 1.0],
                steps: 1.0,
                ..floor
            }
            .role(),
            Role::Stairs
        );
    }

    #[test]
    fn every_role_has_its_own_name() {
        let names: std::collections::BTreeSet<_> = Role::ALL.iter().map(|r| r.name()).collect();
        assert_eq!(names.len(), Role::ALL.len());
    }
}
