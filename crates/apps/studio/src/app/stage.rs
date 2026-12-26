//! The [`App`] as the viewport's stage
//! (docs/apps/studio-web/viewport-desk.md, "Calls each build answers itself").

use scenario_edit::MapSource;

use super::App;
use super::tag_browse::AnyMap;
use crate::viewport::stage::MapFiles;

impl MapFiles for App {
    fn shown_name(&self) -> Option<&str> {
        self.shown_map_name()
    }

    fn open_shown(&self) -> Result<AnyMap, String> {
        self.open_shown_map()
    }

    fn shown_raw(&self) -> Result<assets::ResourceFiles, String> {
        self.shown_raw_files()
    }

    fn map(&self, name: &str) -> Option<(String, MapSource)> {
        let source = self.source()?;
        let name = source.map_names().into_iter().find(|n| n.eq_ignore_ascii_case(name))?;
        let (path, region) = source.location(&name).ok()?;
        Some((name, MapSource::region(path, region)))
    }
}
