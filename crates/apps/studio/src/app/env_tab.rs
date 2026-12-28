//! Which part of a level's light, sky and air is asked for
//! (docs/apps/studio/light-lens.md, "Sections"): each is a band of the Sky
//! tool's pane or of the Light tool's, which opens it and brings it into view
//! (`ui::screens::world`). `env.tab`, Content > Sky and Level > Lightmaps ask
//! here.
use super::App;
use super::level_tab::LevelTab;
#[cfg(not(feature = "native"))]
use super::world_tool::WorldTool;

/// The sections' ids: the Sky tool's, then the Light tool's.
pub const IDS: [&str; 10] = ["sun", "sky", "clouds", "fog", "world", "weather", "air", "bounce", "bake", "more"];

/// The asked and the shown section.
#[derive(Debug)]
pub struct EnvTab {
    /// A section asked for, taken by the pane that has it at its next frame.
    pub want: Option<&'static str>,
    /// The section asked for last.
    pub now: &'static str,
}

impl Default for EnvTab {
    fn default() -> Self {
        Self { want: None, now: IDS[0] }
    }
}

impl EnvTab {
    /// The section asked for, once, if `tab`'s tool has it.
    pub fn take(&mut self, tab: LevelTab) -> Option<&'static str> {
        self.want.take_if(|id| tab_of(id) == tab)
    }
}

/// The id `text` names (an id or its label, case aside).
pub fn parse(text: &str) -> Option<&'static str> {
    IDS.into_iter().find(|id| id.eq_ignore_ascii_case(text.trim()))
}

/// The tab of the tool that has section `id`: the light that is baked and
/// how it is drawn are Light's, the rest Sky's.
pub fn tab_of(id: &str) -> LevelTab {
    match id {
        "bounce" | "bake" | "more" => LevelTab::Lighting,
        _ => LevelTab::Environment,
    }
}

#[cfg(feature = "native")]
#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Asks for section `id`: the tool that has it is taken when a level is
    /// open, and shows it.
    pub fn env_tab_show(&mut self, id: &str) -> Result<&'static str, String> {
        let tab = parse(id).ok_or_else(|| format!("tab: one of {}, not {id:?}", IDS.join(", ")))?;
        self.env_tab.want = Some(tab);
        self.env_tab.now = tab;
        self.choose_level_tab(tab_of(tab));
        Ok(tab)
    }
}

#[cfg(not(feature = "native"))]
#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Asks for section `id`: the World comes in front with the tool that has
    /// it, and shows it.
    pub fn env_tab_show(&mut self, id: &str) -> Result<&'static str, String> {
        let tab = parse(id).ok_or_else(|| format!("tab: one of {}, not {id:?}", IDS.join(", ")))?;
        self.open_world()?;
        let tool = if tab_of(tab) == LevelTab::Lighting { WorldTool::Light } else { WorldTool::Sky };
        self.take_world_tool(tool)?;
        self.env_tab.want = Some(tab);
        self.env_tab.now = tab;
        Ok(tab)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_section_is_asked_by_its_id_in_any_case() {
        let mut app = App::new();
        assert_eq!(app.env_tab.now, "sun");
        assert_eq!(app.env_tab_show("Sky"), Ok("sky"));
        assert_eq!(app.env_tab.want, Some("sky"));
        assert!(app.env_tab_show("nope").unwrap_err().contains("sun, sky"));
    }

    #[test]
    fn the_tool_that_has_a_section_takes_it_once() {
        let mut tab = EnvTab { want: Some("bake"), ..EnvTab::default() };
        assert_eq!(tab.take(LevelTab::Environment), None, "it is not the Sky's");
        assert_eq!(tab.take(LevelTab::Lighting), Some("bake"));
        assert_eq!(tab.take(LevelTab::Lighting), None);
        assert_eq!(IDS.map(tab_of).iter().filter(|t| **t == LevelTab::Lighting).count(), 3);
    }
}
