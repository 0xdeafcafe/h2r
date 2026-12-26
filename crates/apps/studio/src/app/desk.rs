//! [`App::desk`]: the pieces of the `App` the viewport's drawing reads
//! (docs/apps/studio-web/viewport-desk.md).
use super::App;
use crate::viewport::desk::Desk;

impl App {
    pub(crate) fn desk(&self) -> Desk<'_> {
        Desk {
            session: &self.session,
            layers: &self.layers,
            filter: &self.filter,
            playtest: &self.playtest,
            readiness: &self.readiness,
            tags: &self.tags,
            map_text: &self.map_text,
            textures: &self.textures,
            nav: &self.nav,
            browsing: self.browsing(),
            level_tab: self.level_tab(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::NavLocation;
    use crate::app::level_tab::LevelTab;

    #[test]
    fn a_desk_answers_as_the_app_does() {
        let mut app = App::new();
        assert!(app.desk().level_tab.is_none(), "no level is open");
        app.set_loaded_map("desk");
        app.filter = "flag".into();
        assert!(app.choose_level_tab(LevelTab::Playtest));
        let desk = app.desk();
        assert_eq!(desk.level_tab, Some(LevelTab::Playtest));
        assert_eq!(desk.filter, "flag");
        assert_eq!(desk.browsing, app.browsing());
        // No tag is shown, by either.
        assert_eq!(desk.location().and_then(NavLocation::tag), app.nav_location().tag());
    }
}
