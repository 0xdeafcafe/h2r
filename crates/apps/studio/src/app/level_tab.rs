//! The Map home's tools, one row beside the level viewport
//! (docs/apps/studio/studio-redesign.md, "Two homes"): the scenario's
//! placements, the tags the map holds, its environment, its structure's
//! geometry, and the run tools. The session remembers one choice per level.
//! A tag's editor is not among them: a tag opens in the one editor,
//! whichever home it was found in.
use super::{Action, App, Doc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LevelTab {
    /// The scenario's placements by kind, and the selection's Properties.
    #[default]
    Outliner,
    /// The tags this map holds, the scenario's among them.
    Tags,
    /// Time of day, sky, clouds, atmosphere, lights and bake.
    Environment,
    /// The structure's areas and the mesh tools.
    Geometry,
    /// A campaign level's squads, spawns, zones and orders.
    Encounters,
    /// Firefight's drops, defend points, crates and wave table
    /// (docs/apps/studio/game-setup.md, "Firefight").
    Firefight,
    /// Siege's phases, sites, spawns and gates (docs/apps/studio/game-setup.md, "Siege").
    Siege,
    Playtest,
    Scripts,
    Cinematics,
}

impl LevelTab {
    pub const ALL: [Self; 10] = [
        Self::Outliner,
        Self::Tags,
        Self::Environment,
        Self::Geometry,
        Self::Encounters,
        Self::Firefight,
        Self::Siege,
        Self::Playtest,
        Self::Scripts,
        Self::Cinematics,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Outliner => "Outliner",
            Self::Tags => "Scenario tags",
            Self::Environment => "Environment",
            Self::Geometry => "Geometry",
            Self::Encounters => "Encounters",
            Self::Firefight => "Firefight",
            Self::Siege => "Siege",
            Self::Playtest => "Playtests and Simulations",
            Self::Scripts => "Scripts",
            Self::Cinematics => "Cinematics",
        }
    }

    /// The label the tab row draws.
    pub fn short_label(self) -> &'static str {
        self.label()
    }

    /// The id `chain.layout {level_tab}` takes and answers.
    pub fn id(self) -> &'static str {
        match self {
            Self::Outliner => "outliner",
            Self::Tags => "tags",
            Self::Environment => "environment",
            Self::Geometry => "geometry",
            Self::Encounters => "encounters",
            Self::Firefight => "firefight",
            Self::Siege => "siege",
            Self::Playtest => "playtest",
            Self::Scripts => "scripts",
            Self::Cinematics => "cinematics",
        }
    }

    /// The tool a scenario lens names (`chain.open {lens}`): the level's
    /// tools are tabs of the Map home, not lenses of the scenario tag.
    pub fn of_lens(lens: &str) -> Option<Self> {
        Some(match lens {
            "light" | "environment" => Self::Environment,
            "playtest" => Self::Playtest,
            "scripts" => Self::Scripts,
            "cinematics" => Self::Cinematics,
            _ => return None,
        })
    }

    /// A tab by its id or its label, case aside.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|tab| tab.id().eq_ignore_ascii_case(text) || tab.label().eq_ignore_ascii_case(text))
    }
}

impl App {
    fn level_tab_key(&self) -> Option<String> {
        if let Some(map) = self.loaded_halo1() {
            return Some(format!("h1/{map}"));
        }
        let map = self.loaded_map().or_else(|| self.session.map_name())?;
        Some(match &self.opened_package {
            Some(package) => format!("package/{package}/{map}"),
            None => format!("h2/{map}"),
        })
    }

    pub fn level_tab(&self) -> Option<LevelTab> {
        let key = self.level_tab_key()?;
        Some(self.frame.level_tabs.get(&key).copied().unwrap_or_default())
    }

    pub fn choose_level_tab(&mut self, tab: LevelTab) -> bool {
        let Some(key) = self.level_tab_key() else {
            return false;
        };
        if self.front_doc() != Some(Doc::Map) && self.tabs().iter().any(|t| t.doc == Doc::Map) {
            self.dispatch(Action::FocusDoc(Doc::Map));
        }
        self.frame.home = false;
        self.frame.repository = false;
        let placement = self.frame.chain.current().is_some_and(|link|
            matches!(&link.address, super::graph::Address::Other { kind, .. } if kind == "place"));
        if !placement {
            self.frame.chain.restore(self.scenario_link());
        }
        if let Some(i) = self.frame.chain.cursor {
            self.frame.chain.links[i].lens = "primary".into();
        }
        self.frame.level_tabs.insert(key, tab);
        true
    }
}
