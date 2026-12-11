//! Which section of the Environment tool is shown (docs/apps/studio/light-lens.md,
//! "Sections"): the window keeps the tab (`ui::light`), and this is what the
//! app and `env.tab` ask of it. Content > Sky asks for Sky.
use super::App;

/// The sections' ids, in the strip's order (`ui::light::Tab::id`).
pub const IDS: [&str; 8] = ["sun", "sky", "clouds", "world", "fog", "bounce", "bake", "more"];

/// The asked and the shown section.
#[derive(Debug)]
pub struct EnvTab {
    /// A section asked for, taken by the tool at its next frame.
    pub want: Option<&'static str>,
    /// The section the tool shows (written by the tool each frame).
    pub now: &'static str,
}

impl Default for EnvTab {
    fn default() -> Self {
        Self { want: None, now: IDS[0] }
    }
}

/// The id `text` names (an id or its label, case aside).
pub fn parse(text: &str) -> Option<&'static str> {
    IDS.into_iter().find(|id| id.eq_ignore_ascii_case(text.trim()))
}

impl App {
    /// Asks the Environment tool to show section `id`.
    pub fn env_tab_show(&mut self, id: &str) -> Result<&'static str, String> {
        let tab = parse(id).ok_or_else(|| format!("tab: one of {}, not {id:?}", IDS.join(", ")))?;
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
}
