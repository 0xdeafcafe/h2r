//! Editors docked beside the level viewport. The session remembers one choice per level.
//! Game types are not among them: a game type works on any map, so its
//! editors are a workspace of their own (the bar's **Game types** menu).
use super::{Action, App, Doc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LevelTab {
    #[default]
    Scenario,
    Encounters,
    Cinematics,
    Animations,
    Hud,
    Bitmaps,
    Models,
    Bsp,
}

impl LevelTab {
    pub const ALL: [Self; 8] = [
        Self::Scenario,
        Self::Encounters,
        Self::Cinematics,
        Self::Animations,
        Self::Hud,
        Self::Bitmaps,
        Self::Models,
        Self::Bsp,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Scenario => "Scenario",
            Self::Encounters => "Encounters",
            Self::Cinematics => "Cinematics",
            Self::Animations => "Animations",
            Self::Hud => "HUD",
            Self::Bitmaps => "Bitmaps",
            Self::Models => "Models",
            Self::Bsp => "BSP",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Encounters => "AI",
            Self::Cinematics => "Cine",
            Self::Animations => "Anim",
            _ => self.label(),
        }
    }

    pub fn parse(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|tab| tab.label() == label)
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
        self.frame.level_lens = 0;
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
