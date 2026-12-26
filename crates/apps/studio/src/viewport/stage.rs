//! What each build answers for the viewport its own way
//! (docs/apps/studio-web/viewport-desk.md, "Shape"): `App` over the files
//! and the running game, the browser's shell over what the page has.

use assets::ResourceFiles;
use scenario_edit::MapSource;

use crate::app::tag_browse::AnyMap;

/// The maps of the open source.
pub(crate) trait MapFiles {
    /// The map the tags on show are of.
    fn shown_name(&self) -> Option<&str>;
    fn open_shown(&self) -> Result<AnyMap, String>;
    /// The bitmaps' and models' bytes of the map on show, with the shared
    /// maps'.
    fn shown_raw(&self) -> Result<ResourceFiles, String>;
    /// The map named `name`, ignoring case, under the name the source has.
    fn map(&self, name: &str) -> Option<(String, MapSource)>;
}
