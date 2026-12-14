//! What the Content and Engine menus' rows do that no [`Action`] of its own
//! does: the Games home, the tag views, the Imports and lightmaps dialogs,
//! the game type editors and the Engine's views of the running game. The bar
//! pushes [`Action::Row`] for a click and `shell.menu` runs the same
//! action, so a row means one thing for the window and for an agent
//! (docs/apps/studio/frame.md, "Content menu").

use serde_json::Value;

use super::frame;
use crate::app::{Action, App, Doc};

/// A menu row run by [`run`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    /// Content > Scenarios: the picker of scenarios (the window's popup).
    Maps,
    /// Content > Games: Home.
    Games,
    /// Content > All: every tag of every kind, with no filter.
    All,
    /// Content > Tag repo: the tags of every map.
    Tags,
    /// Content > Scenario tags: the open scenario's tags.
    MapTags,
    /// Content > Lightmaps: the Lightmaps window (`ui::lightmaps_window`).
    Lightmaps,
    /// Content > Imports: the Imports dialog.
    Imports,
    /// Content > Playlists.
    Playlists,
    /// Content > Game types: the .rules script editor.
    RulesScript,
    /// Engine > Session, Rendering and Objects: views of the running game.
    EngineSession,
    EngineRendering,
    EngineObjects,
    /// Engine > Playtests and Simulations.
    EngineSimulations,
    EnginePhysics,
    MapReview,
    /// Engine > Patches.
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

/// Leaves Home, the repository and the open link, which would otherwise
/// stay in front of a game type editor.
fn leave(app: &mut App) {
    app.frame.home = false;
    app.frame.repository = false;
    app.frame.chain.restore(None);
}

/// Runs `row` as the bar's menu does.
pub(crate) fn run(app: &mut App, row: Row) {
    use crate::app::graph::Address;
    if let Some(why) = row.needs_scenario().filter(|_| !app.session.is_open()) {
        app.error(why);
        return;
    }
    let game = |rest: &str| Address::Other { kind: "game".into(), rest: rest.into() };
    match row {
        Row::Maps => {
            // The window opens its picker on its next frame.
            let _ = app.dialog_set("scenarios", true, &Value::Null, true);
        }
        Row::Games => {
            app.frame.home = true;
            app.frame.devices = false;
        }
        Row::All => {
            frame::show_repository(app);
            app.frame.tags_show_all = true;
        }
        Row::Tags => frame::show_repository(app),
        Row::MapTags => frame::show_map_tags(app, false),
        Row::Lightmaps => app.lightmaps_view.open = true,
        Row::Imports => app.imports_show(true, None),
        Row::Playlists => {
            leave(app);
            app.dispatch(Action::SetTool(crate::app::ToolKind::Playlists));
        }
        Row::RulesScript => {
            // The script's tab is registered before the editor opens a
            // starter or a file.
            if !app.rules.opened {
                app.rules.opened = true;
                app.sync_tool_tabs(false);
            }
            leave(app);
            app.dispatch(Action::OpenDoc(Doc::Rules));
        }
        Row::EngineSession => frame::hop_lens(app, game("session"), "primary"),
        Row::EngineRendering => frame::hop_lens(app, game("session"), "passes"),
        Row::EngineObjects => frame::hop_lens(app, game("session"), "live"),
        Row::EnginePhysics | Row::MapReview | Row::EngineSimulations => {
            app.choose_level_tab(crate::app::level_tab::LevelTab::Playtest);
            app.physics_lab.open = matches!(row, Row::EnginePhysics);
            app.map_review.open = matches!(row, Row::MapReview);
            if app.map_review.open && !app.map_review.running()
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
