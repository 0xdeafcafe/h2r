//! What the bar's and menus' rows do that no [`Action`] of its own does:
//! the Games page, the tag views, the lightmaps section, the game type
//! editors and the engine's tests of the open level. The pages (Tag
//! library, Imports, the Inspect pages) are [`Action::OpenPage`]. The bar
//! pushes [`Action::Row`] for a click and `shell.menu` runs the same
//! action, so a row means one thing for the window and for an agent
//! (docs/apps/studio/frame.md, "Menus").

use serde_json::Value;

use super::frame;
use crate::app::{Action, App};

/// A menu row run by [`run`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    /// Level > Scenarios: the picker of scenarios (the window's popup).
    Maps,
    /// File > Sources > Games: the Games page.
    Games,
    /// The command pane's Clear tag filters: every tag of every kind, with no filter.
    All,
    /// Scenario tags: the open scenario's tags.
    MapTags,
    /// Level > Lightmaps: the World's Light tool on its Bake section.
    Lightmaps,
    /// The .rules script editor: the `rules` page ([`App::open_page`]).
    RulesScript,
    /// The Superbounce view of Bots and training.
    EngineSimulations,
    /// Game > Physics: the World's physics pane.
    EnginePhysics,
    MapReview,
    /// Game > Pending edits.
    EnginePatches,
}

impl Row {
    /// The reason this row has nothing to do while no scenario is open.
    pub fn needs_scenario(self) -> Option<&'static str> {
        match self {
            Self::MapTags => Some("Open a scenario first: it lists that scenario's tags"),
            Self::EnginePhysics | Self::MapReview | Self::EngineSimulations | Self::EnginePatches => Some("Open a scenario first: it is tested in one"),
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
        Row::Lightmaps => app.dispatch(Action::OpenLightmaps),
        Row::RulesScript => app.dispatch(Action::OpenPage("rules".into())),
        Row::EnginePhysics => {
            // The tab it has now: the tool in hand stays.
            let tab = app.level_tab().unwrap_or_default();
            app.choose_level_tab(tab);
            app.physics_lab.open = true;
        }
        Row::EngineSimulations => {
            app.training.view = crate::app::training::View::Superbounce;
            app.dispatch(Action::OpenPage("training".into()));
        }
        Row::MapReview => {
            app.choose_level_tab(crate::app::level_tab::LevelTab::Playtest);
            app.map_review.open = true;
            if !app.map_review.running()
                && (app.review_stale() || app.map_review.report.is_none())
                && let Err(why) = app.review_map()
            {
                app.error(why);
            }
        }
        Row::EnginePatches => {
            app.pairing.open_pending = true;
            super::open_panel(app, "patches");
        }
    }
}
