//! What the viewport's drawing reads (docs/apps/studio-web/viewport-desk.md,
//! "Shape"): shared borrows of the level, the layers and what the open tab
//! shows, under the names `App`'s fields have. A file that takes a [`Desk`]
//! names no `App`, so any holder of these pieces can draw with it.
use scenario_edit::Session;
use scenario_edit::layers::Layers;

use crate::app::level_tab::LevelTab;
use crate::app::map_text::MapText;
use crate::app::playtest_shown::Shown;
use crate::app::playtest_static::Readiness;
use crate::app::tag_doc::TagDoc;
use crate::app::textures::Textures;
use crate::app::{NavHistory, NavLocation};

/// Shared borrows, so a copy costs nothing and any function that holds the
/// pieces only to read can make one.
#[derive(Clone, Copy)]
pub(crate) struct Desk<'a> {
    pub(crate) session: &'a Session,
    pub(crate) layers: &'a Layers,
    /// The outliner's filter.
    pub(crate) filter: &'a str,
    /// The playtest result on show.
    pub(crate) playtest: &'a Shown,
    /// The level check.
    pub(crate) readiness: &'a Readiness,
    pub(crate) tags: &'a TagDoc,
    pub(crate) map_text: &'a MapText,
    /// The bitmaps open in the Textures tool.
    pub(crate) textures: &'a Textures,
    pub(crate) nav: &'a NavHistory,
    /// The map the Tags tool browses, when it is not the open one.
    pub(crate) browsing: Option<&'a str>,
    /// The open level's tab, with a level open.
    pub(crate) level_tab: Option<LevelTab>,
}

impl<'a> Desk<'a> {
    /// Where the inspector is, if that is still a place in the level as it
    /// stands. With none it shows the selected placements, and no tag.
    pub(crate) fn location(&self) -> Option<&'a NavLocation> {
        self.nav.at(self.session)
    }
}
