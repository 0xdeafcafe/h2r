//! What is done with a tag that is tried in the running game.

/// What is done with the tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Drive,
    Fire,
    Damage,
}

impl Kind {
    pub const ALL: [Self; 3] = [Self::Drive, Self::Fire, Self::Damage];

    pub fn id(self) -> &'static str {
        match self {
            Self::Drive => "drive",
            Self::Fire => "fire",
            Self::Damage => "damage",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }

    /// What can be done with a tag of `group`, the likeliest first.
    pub fn of(group: map::FourCC) -> &'static [Self] {
        match &group.0 {
            b"vehi" => &[Self::Drive, Self::Damage],
            b"weap" | b"proj" | b"effe" => &[Self::Fire],
            b"hlmt" | b"bipd" | b"bloc" => &[Self::Damage],
            _ => &[],
        }
    }
}
