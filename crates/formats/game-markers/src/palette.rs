//! Marker colours: a team's, or a kind's own.

/// How a kind is coloured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tint {
    /// The placement's team colour; the neutral colour without a team.
    Team,
    /// The team colour when the placement has a team, else this one.
    TeamOr([f32; 3]),
    /// Always this colour.
    Fixed([f32; 3]),
}

/// The colours a drawer gives the markers. The game fills `teams` with
/// the loaded map's own team colours; a tool with no map draws the
/// stand-ins of [`Palette::default`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// Teams 0 to 7: red, blue, yellow, green, purple, orange, brown,
    /// pink.
    pub teams: [[f32; 3]; 8],
    pub neutral: [f32; 3],
}

pub use crate::look::{
    BSP_SWITCH, COVER, DROP, EQUIPMENT, KILL, NEUTRAL, RECEIVER, SENDER, SIEGE, SOFT, TEAMS,
    TRIGGER, VEHICLE, WEAPON,
};

impl Default for Palette {
    fn default() -> Self {
        Self {
            teams: TEAMS,
            neutral: NEUTRAL,
        }
    }
}

impl Palette {
    /// The colour of a marker tinted `tint` for `team`. A team past 7 is
    /// no team.
    pub fn colour(&self, tint: Tint, team: Option<u8>) -> [f32; 3] {
        let team = team.and_then(|t| self.teams.get(usize::from(t)).copied());
        match tint {
            Tint::Team => team.unwrap_or(self.neutral),
            Tint::TeamOr(own) => team.unwrap_or(own),
            Tint::Fixed(own) => own,
        }
    }
}
