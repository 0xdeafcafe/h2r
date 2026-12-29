//! The Map home's tools, one row beside the level viewport
//! (docs/apps/studio/studio-redesign.md, "Two homes"): the scenario's
//! placements, its environment, its structure's
//! geometry, and the run tools. The session remembers one choice per level.
//! A tag's editor is not among them: a tag opens in the one editor,
//! whichever home it was found in.
use super::world_tool::WorldTool;
use super::App;
#[cfg(feature = "native")]
use super::{Action, Doc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LevelTab {
    /// The scenario's placements by kind, and the selection's Properties.
    #[default]
    Outliner,
    /// Time of day, sky, clouds, atmosphere, lights and bake.
    Environment,
    /// Every light of the level: the list, the selected light and its
    /// placements (docs/apps/studio/lighting-editor.md).
    Lighting,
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
    /// What is in the sky, a page of its own.
    Sky,
}

impl LevelTab {
    pub const ALL: [Self; 11] = [
        Self::Outliner,
        Self::Environment,
        Self::Lighting,
        Self::Geometry,
        Self::Encounters,
        Self::Firefight,
        Self::Siege,
        Self::Playtest,
        Self::Scripts,
        Self::Cinematics,
        Self::Sky,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Outliner => "Outliner",
            Self::Environment => "Environment",
            Self::Lighting => "Lighting",
            Self::Geometry => "Geometry",
            Self::Encounters => "Encounters",
            Self::Firefight => "Firefight",
            Self::Siege => "Siege",
            Self::Playtest => "Playtest",
            Self::Scripts => "Scripts",
            Self::Cinematics => "Cinematics",
            Self::Sky => "Sky",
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
            Self::Environment => "environment",
            Self::Lighting => "lighting",
            Self::Geometry => "geometry",
            Self::Encounters => "encounters",
            Self::Firefight => "firefight",
            Self::Siege => "siege",
            Self::Playtest => "playtest",
            Self::Scripts => "scripts",
            Self::Cinematics => "cinematics",
            Self::Sky => "sky",
        }
    }

    /// The tool a scenario lens names (`chain.open {lens}`): the level's
    /// tools are tabs of the Map home, not lenses of the scenario tag.
    pub fn of_lens(lens: &str) -> Option<Self> {
        Some(match lens {
            "light" | "environment" => Self::Environment,
            "lighting" => Self::Lighting,
            "playtest" => Self::Playtest,
            "scripts" => Self::Scripts,
            "cinematics" => Self::Cinematics,
            "skybox" => Self::Sky,
            _ => return None,
        })
    }

    /// The tab a World tool stands for, which the picture's overlays still
    /// ask for.
    pub fn of_tool(tool: WorldTool) -> Self {
        match tool {
            WorldTool::Sky => Self::Environment,
            WorldTool::Light => Self::Lighting,
            WorldTool::Squad => Self::Encounters,
            WorldTool::Geometry => Self::Geometry,
            _ => Self::Outliner,
        }
    }

    /// It is the tab of one of the World's tools, which comes with it.
    pub fn is_of_a_tool(self) -> bool {
        matches!(self, Self::Geometry | Self::Environment | Self::Lighting | Self::Encounters)
    }

    /// A tab by its id or its label, case aside.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|tab| tab.id().eq_ignore_ascii_case(text) || tab.label().eq_ignore_ascii_case(text))
    }
}

/// The browser's level has no tabs: which it would be goes by the page in
/// front, a mode's places that are shown, and the tool.
#[cfg(not(feature = "native"))]
impl App {
    pub fn level_tab(&self) -> Option<LevelTab> {
        if !self.session.is_open() {
            return None;
        }
        if self.front_page() == super::shell::Page::Sky {
            return Some(LevelTab::Sky);
        }
        Some(self.game_setup.shown.map_or_else(|| LevelTab::of_tool(self.world_tool()), |mode| mode.tab()))
    }
}

#[cfg(feature = "native")]
#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(super) fn level_tab_key(&self) -> Option<String> {
        if let Some(map) = self.loaded_halo1() {
            return Some(format!("h1/{map}"));
        }
        let map = self.loaded_map().or_else(|| self.session.map_name())?;
        Some(match &self.opened_package {
            Some(package) => format!("package/{package}/{map}"),
            None => format!("h2/{map}"),
        })
    }

    /// Brings the World (the paired game's picture, in the Map home) in
    /// front of a tag editor, Home or the repository.
    pub fn bring_world_forward(&mut self) {
        if self.front_doc() != Some(Doc::Map) && self.tabs().iter().any(|t| t.doc == Doc::Map) {
            self.dispatch(Action::FocusDoc(Doc::Map));
        }
        self.leave_home();
    }

    pub fn level_tab(&self) -> Option<LevelTab> {
        let key = self.level_tab_key()?;
        Some(self.frame.level_tabs.get(&key).copied().unwrap_or_default())
    }

    pub fn choose_level_tab(&mut self, tab: LevelTab) -> bool {
        let Some(key) = self.level_tab_key() else {
            return false;
        };
        self.bring_world_forward();
        let placement = self.frame.chain.current().is_some_and(|link|
            matches!(&link.address, super::graph::Address::Other { kind, .. } if kind == "place"));
        if !placement {
            self.frame.chain.restore(self.scenario_link());
        }
        if let Some(i) = self.frame.chain.cursor {
            self.frame.chain.links[i].lens = "primary".into();
        }
        let before = self.frame.level_tabs.get(&key).copied().unwrap_or_default();
        if tab == LevelTab::Geometry && before != LevelTab::Geometry {
            self.frame.level_tab_before = Some(before);
        }
        self.frame.level_tabs.insert(key, tab);
        true
    }

    /// `tool` was taken after `was`. The Sky's, the Light's, the Squad's and the
    /// Geometry tool's tabs come and go with them, so nothing that reads the
    /// tab later takes the tool before it again. A tab of the old panel's
    /// (Playtest, Siege) stays in front.
    pub(super) fn tab_with_tool(&mut self, was: WorldTool, tool: WorldTool) {
        let (Some(key), Some(now)) = (self.level_tab_key(), self.level_tab()) else {
            return;
        };
        let tab = LevelTab::of_tool(tool);
        if tab == now || (tab == LevelTab::Outliner && now != LevelTab::of_tool(was)) {
            return;
        }
        if tab == LevelTab::Geometry {
            self.frame.level_tab_before = Some(now);
        }
        self.frame.level_tabs.insert(key, tab);
    }

    /// Done and Esc in the BSP editor (the Geometry tool): back to the tool
    /// that was in front before it, else the Outliner. The camera, the
    /// open areas and their edits stay as they are.
    pub fn leave_geometry(&mut self) {
        // Whatever tool was in hand, the area edit ends with the mode: the
        // pointer goes back to Select (objects).
        if self.areas.mode == super::bsp_areas::AreaMode::Geometry {
            self.dispatch(Action::Area(super::bsp_areas::AreaAction::Mode(super::bsp_areas::AreaMode::Objects)));
        }
        if self.level_tab() != Some(LevelTab::Geometry) {
            return;
        }
        let back = leave_target(self.frame.level_tab_before.take());
        self.choose_level_tab(back);
    }
}

/// The tool Done and Esc return to from Geometry: the one before it, else
/// the Outliner.
#[cfg(feature = "native")]
pub(crate) fn leave_target(before: Option<LevelTab>) -> LevelTab {
    // The rest go with a tool of the World's, which would come into the
    // hand again in place of the one that was asked for.
    before.filter(|t| !t.is_of_a_tool()).unwrap_or(LevelTab::Outliner)
}

#[cfg(test)]
mod exit_tests {
    use super::*;
    use crate::app::bsp_areas::AreaMode;

    /// Done and Esc go back to the tool before Geometry, else the Outliner.
    #[test]
    fn leaving_geometry_returns_to_the_tool_before_it() {
        assert_eq!(leave_target(Some(LevelTab::Firefight)), LevelTab::Firefight);
        for own in [LevelTab::Geometry, LevelTab::Environment, LevelTab::Lighting, LevelTab::Encounters] {
            assert_eq!(leave_target(Some(own)), LevelTab::Outliner, "{own:?} is a tool's own");
        }
        assert_eq!(leave_target(None), LevelTab::Outliner);
    }

    /// Esc (the step out) with nothing picked leaves the geometry edit and
    /// puts the pointer back to Select, whatever tool was in hand; Done
    /// (`Action::LeaveGeometry`) does the same.
    #[test]
    fn esc_and_done_leave_the_geometry_edit_to_select() {
        for by_done in [false, true] {
            let mut app = App::new();
            app.dispatch(Action::Area(crate::app::bsp_areas::AreaAction::Mode(AreaMode::Geometry)));
            assert_eq!(app.areas.mode, AreaMode::Geometry);
            if by_done {
                app.dispatch(Action::LeaveGeometry);
            } else {
                app.dispatch(Action::StepOut);
            }
            assert_eq!(app.areas.mode, AreaMode::Objects, "by_done={by_done}");
        }
    }
}
