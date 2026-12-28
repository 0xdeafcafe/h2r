//! What a press of Play does, and the game types a round is of.

/// A way to play the level that is open. The desktop's are the same, with the
/// bots' watch and Forge, which a page lacks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    /// In the level, where the camera is.
    #[default]
    Walk,
    /// A game of the type that is picked, from a spawn; a mission from its
    /// start.
    Round,
    /// The level runs with nobody in it, seen from Studio's camera.
    Free,
}

impl Way {
    pub const ALL: [Self; 3] = [Self::Walk, Self::Round, Self::Free];

    pub fn id(self) -> &'static str {
        match self {
            Self::Walk => "walk",
            Self::Round => "round",
            Self::Free => "free",
        }
    }

    pub fn words(self, mission: bool) -> &'static str {
        match self {
            Self::Walk => "Walk here",
            Self::Round if mission => "Play the mission",
            Self::Round => "Play a round",
            Self::Free => "Run the level",
        }
    }

    pub fn does(self, mission: bool) -> &'static str {
        match self {
            Self::Walk => "Puts you in the level where the camera is",
            Self::Round if mission => "Starts the mission from its beginning",
            Self::Round => "Starts a round of the game type beside it",
            Self::Free if mission => "The level runs with nobody in it, from the free camera. A script that waits for a player goes on waiting",
            Self::Free => "Things fall, doors move and scripts run with nobody in the level, and you keep the free camera",
        }
    }

    /// It is played as a game type, which has a box beside Play.
    pub fn takes_type(self, mission: bool) -> bool {
        !mission && self == Self::Round
    }
}

/// The original's game types, in its own order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GameType {
    #[default]
    Slayer,
    Oddball,
    Juggernaut,
    King,
    Ctf,
    Assault,
    Territories,
}

impl GameType {
    pub const ALL: [Self; 7] =
        [Self::Slayer, Self::Oddball, Self::Juggernaut, Self::King, Self::Ctf, Self::Assault, Self::Territories];

    /// The name the game parses (`sim_bench::config::GameType::parse`).
    pub fn name(self) -> &'static str {
        match self {
            Self::Slayer => "slayer",
            Self::Oddball => "oddball",
            Self::Juggernaut => "juggernaut",
            Self::King => "king",
            Self::Ctf => "ctf",
            Self::Assault => "assault",
            Self::Territories => "territories",
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Self::Slayer => "Slayer",
            Self::Oddball => "Oddball",
            Self::Juggernaut => "Juggernaut",
            Self::King => "King of the Hill",
            Self::Ctf => "Capture the Flag",
            Self::Assault => "Assault",
            Self::Territories => "Territories",
        }
    }
}
