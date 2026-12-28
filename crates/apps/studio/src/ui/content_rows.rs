//! What the bar's and menus' rows do that no [`Action`] of its own does:
//! the Games page, the tag views and the running game's tools. The pages (Tag
//! library, Games, the Inspect pages) are [`Action::OpenPage`]. The bar
//! pushes [`Action::Row`] for a click and `shell.menu` runs the same
//! action, so a row means one thing for the window and for an agent
//! (docs/apps/studio/frame.md, "Menus").

use serde_json::Value;

use super::frame;
use crate::app::level_tab::LevelTab;
use crate::app::panes::Place;
use crate::app::{Action, App};

/// Read-only counterparts of level commands. A second press brings the
/// pane back even when the user has since closed it or moved it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reference {
    Geometry,
    Characters,
    CameraTracks,
}

impl Reference {
    pub(crate) fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Geometry => ("Geometry", "Browse the areas of this Halo 1 level"),
            Self::Characters => ("Characters", "Browse the characters on this Halo 1 level"),
            Self::CameraTracks => ("Camera tracks", "Browse this Halo 1 level's camera tracks"),
        }
    }

    fn show(self, app: &mut App) {
        let (pane, tab) = match self {
            Self::Geometry => ("geometry", LevelTab::Geometry),
            Self::Characters => ("characters", LevelTab::Encounters),
            Self::CameraTracks => ("camera-tracks", LevelTab::Cinematics),
        };
        if app.loaded_halo1().is_some() && app.choose_level_tab(tab) {
            let layout = app.frame.panes.edit("world");
            layout.show(pane, layout.place(pane, Place::Right));
        }
    }
}

/// A menu row run by [`run`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    /// File > Open > Open a level.
    Maps,
    /// File > Sources > Games: the Games page.
    Games,
    /// The command pane's Clear tag filters: every tag of every kind, with no filter.
    All,
    /// Scenario tags: the open scenario's tags.
    MapTags,
    /// Level > Geometry, Characters or Camera tracks on a Halo 1 reference.
    Reference(Reference),
    /// Game > Physics: the World's physics pane.
    EnginePhysics,
    /// Game > Pending edits.
    EnginePatches,
}

impl Row {
    /// The reason this row has nothing to do while no scenario is open.
    pub fn needs_scenario(self) -> Option<&'static str> {
        match self {
            Self::MapTags => Some("Open a scenario first: it lists that scenario's tags"),
            Self::EnginePhysics | Self::EnginePatches => Some("Open a scenario first: it is tested in one"),
            _ => None,
        }
    }
}

/// Runs `row` as the bar's menu does.
pub(crate) fn run(app: &mut App, row: Row) {
    if let Some(why) = row.needs_scenario().filter(|_| !app.session.is_open()) {
        app.error(why);
        return;
    }
    match row {
        Row::Maps => {
            // The window opens its picker on its next frame.
            let _ = app.dialog_set("scenarios", true, &Value::Null, true);
        }
        // The Games tab (`LinkPage::Games`), opened as any page is.
        Row::Games => app.dispatch(Action::OpenPage("games".into())),
        Row::All => {
            frame::show_repository(app);
            app.frame.tags_show_all = true;
        }
        Row::MapTags => frame::show_map_tags(app),
        Row::Reference(view) => view.show(app),
        Row::EnginePhysics => {
            // The tab it has now: the tool in hand stays.
            let tab = app.level_tab().unwrap_or_default();
            app.choose_level_tab(tab);
            app.physics_lab.open = true;
        }
        Row::EnginePatches => {
            app.pairing.open_pending = true;
            super::open_panel(app, "patches");
        }
    }
}
