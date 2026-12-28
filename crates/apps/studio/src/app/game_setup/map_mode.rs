//! The game modes a map is authored for, which level takes one, and what a
//! mode's editor waits on.

use crate::app::level_tab::LevelTab;

/// A game mode authored on one map, in an editor of its own in the Map
/// home: its marks, its schedule and its playtest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapMode {
    Firefight,
    Siege,
}

impl MapMode {
    pub const ALL: [Self; 2] = [Self::Firefight, Self::Siege];

    pub fn label(self) -> &'static str {
        match self {
            Self::Firefight => "Firefight",
            Self::Siege => "Siege",
        }
    }

    /// The mode's word (`shell.menu` ids, `game_setup.open`).
    pub fn word(self) -> &'static str {
        match self {
            Self::Firefight => "firefight",
            Self::Siege => "siege",
        }
    }

    pub fn of(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.word() == word)
    }

    /// The Map home tool that edits it.
    pub fn tab(self) -> LevelTab {
        match self {
            Self::Firefight => LevelTab::Firefight,
            Self::Siege => LevelTab::Siege,
        }
    }

    /// What it plays like, one line.
    pub fn pitch(self) -> &'static str {
        match self {
            Self::Firefight => "Co-op survival: waves of AI arrive by Phantom, pod or on foot",
            Self::Siege => "Attackers take sites phase by phase, then storm the final stand",
        }
    }

    /// What its editor sets, one line.
    pub fn authors(self) -> &'static str {
        match self {
            Self::Firefight => "Drops, defend points, crates, rounds, waves and squads",
            Self::Siege => "Phases, sites, attack and defend spawns, gates and the goal",
        }
    }

    /// The editor's test button.
    pub fn playtest_label(self) -> &'static str {
        match self {
            Self::Firefight => "Test my waves",
            Self::Siege => "Walk phases",
        }
    }

    /// What the test runs, truthfully: what it takes from the editor and
    /// what it does not check.
    pub fn playtest_note(self) -> &'static str {
        match self {
            Self::Firefight => {
                "Boots this map in a Forge session holding the editor's marks, crates, AI ground recipe and \
                 waves as they are now, unsaved edits included. Start them with Test waves in Forge's Waves \
                 screen: the test runs at Normal with no skulls and does not spend lives"
            }
            Self::Siege => {
                "Runs the siege script on the fake game over the layout as it is now, unsaved edits included: \
                 one attacker stands on each phase's first site, then on the goal. It checks the phase order, \
                 spawns, gates and the win; not the map's geometry, reach or balance"
            }
        }
    }
}

/// One line of an editor's readiness list: what it is, whether it is
/// done, what to do or what was found, and whether Save waits on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub label: &'static str,
    pub done: bool,
    pub note: String,
    pub blocks: bool,
}

impl Check {
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({"label": self.label, "done": self.done, "note": self.note, "blocks": self.blocks})
    }
}

/// The kind of level open, as far as the map modes care.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenLevel {
    None,
    Multiplayer,
    Campaign,
    Halo1,
    /// A main menu or shared map.
    Other,
}

/// Where a level is opened from.
#[cfg(feature = "native")]
macro_rules! levels {
    () => {
        "File > Open > Open a level"
    };
}
#[cfg(not(feature = "native"))]
macro_rules! levels {
    () => {
        "Home"
    };
}

/// Why no map mode can be authored on `level`, and how to get one that
/// can; `None` when it can.
pub fn mode_blocker(level: OpenLevel) -> Option<&'static str> {
    match level {
        OpenLevel::Multiplayer => None,
        OpenLevel::None => Some(concat!("Needs a Halo 2 multiplayer map. Open one from ", levels!(), " (Lockout, Coagulation, any custom map)")),
        OpenLevel::Campaign => Some(concat!("This is a campaign mission. Open a Halo 2 multiplayer map from ", levels!())),
        OpenLevel::Halo1 => Some(concat!("Halo 1 maps are not supported yet. Open a Halo 2 multiplayer map from ", levels!())),
        OpenLevel::Other => Some(concat!("This level is not a multiplayer map. Open one from ", levels!())),
    }
}
