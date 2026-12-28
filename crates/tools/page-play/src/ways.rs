//! What a press of Play does, and the game types a round is of.

/// A way to play the level that is open. The desktop's are the same, with the
/// watch over bots, which a page lacks.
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

    /// [`Self::words`] with a Forge map open.
    pub fn forge_words(self) -> &'static str {
        if self == Self::Walk { "Play in Forge" } else { self.words(false) }
    }

    /// [`Self::does`] with a Forge map open.
    pub fn forge_does(self) -> &'static str {
        if self == Self::Walk {
            "Opens this map in the game's own Forge, where the camera is. What you save there comes back here"
        } else {
            self.does(false)
        }
    }

    /// It is played as a game type, which has a box beside Play.
    pub fn takes_type(self, mission: bool) -> bool {
        !mission && self == Self::Round
    }
}

/// Where a round or a mission starts you.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Spawn {
    /// Where the level puts you.
    #[default]
    Level,
    Camera,
    /// At the thing that is picked in the level.
    Selection,
}

impl Spawn {
    pub const ALL: [Self; 3] = [Self::Level, Self::Camera, Self::Selection];

    pub fn id(self) -> &'static str {
        match self {
            Self::Level => "level",
            Self::Camera => "camera",
            Self::Selection => "selection",
        }
    }

    /// As the desktop's Play settings name it.
    pub fn words(self) -> &'static str {
        match self {
            Self::Level => "Level's spawn",
            Self::Camera => "Editor camera",
            Self::Selection => "Selected placement",
        }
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

/// How well the bots play, as the game's Clankers page has it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Skill {
    Easy,
    #[default]
    Normal,
    Heroic,
    Legendary,
    /// Normal, Heroic and Easy in turn.
    Mixed,
}

impl Skill {
    pub const ALL: [Self; 5] = [Self::Easy, Self::Normal, Self::Heroic, Self::Legendary, Self::Mixed];

    /// The name the game parses (`game::editor_bots::Difficulty::parse`).
    pub fn name(self) -> &'static str {
        match self {
            Self::Easy => "easy",
            Self::Normal => "normal",
            Self::Heroic => "heroic",
            Self::Legendary => "legendary",
            Self::Mixed => "mixed",
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Self::Easy => "Easy",
            Self::Normal => "Normal",
            Self::Heroic => "Heroic",
            Self::Legendary => "Legendary",
            Self::Mixed => "Mixed",
        }
    }
}

/// The bots of a round.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bots {
    pub count: u8,
    pub skill: Skill,
}

impl Bots {
    /// Sixteen machines in a game, and the person has one.
    pub const MOST: u8 = 15;
}
