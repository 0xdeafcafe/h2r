//! Water, Sky and Light: the tools of what is round the things of a level.

use super::hand::Hand;
use super::parts;
use crate::app::App;
use crate::app::level_tab::LevelTab;
use crate::app::world_tool::WorldTool;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tokens::size;
use crate::ui::shell::{Cx, Pane, Place, Status};

/// One of the panel's lists of controls, in a pane.
pub(super) fn body(cx: &mut Cx<'_, '_>, tab: LevelTab) {
    let (ui, room) = (cx.ui, cx.room);
    parts::old(ui, &format!("##old-{}", tab.id()), room, || cx.studio.level_tool_body(ui, cx.app, cx.gpu, tab, cx.actions));
}

pub(super) struct Water;

impl Hand for Water {
    fn tool(&self) -> WorldTool {
        WorldTool::Water
    }

    fn icon(&self) -> Icon {
        Icon::Water
    }

    fn name(&self) -> &'static str {
        "Water"
    }

    fn does(&self) -> &'static str {
        "Draws a sheet of water, and shapes what is there"
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        parts::snap(cx);
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        let id = app.water.selected.as_deref()?;
        let sheet = app.water.shown().into_iter().find(|s| s.id == id)?;
        let [w, d] = [(sheet.rect[2] - sheet.rect[0]).abs(), (sheet.rect[3] - sheet.rect[1]).abs()];
        Some((sheet.id, format!("{w:.1} \u{d7} {d:.1} units, {:.2} high", sheet.height)))
    }

    fn status(&self, _app: &App) -> Status {
        let hint = "Drag on the ground for a new sheet. Drag a corner to shape it, the arrow for its height.";
        Status { hint: hint.to_owned(), cells: Vec::new() }
    }
}

pub(super) struct Sky;

impl Hand for Sky {
    fn tool(&self) -> WorldTool {
        WorldTool::Sky
    }

    fn icon(&self) -> Icon {
        Icon::Sky
    }

    fn name(&self) -> &'static str {
        "Sky"
    }

    fn does(&self) -> &'static str {
        "Sets the time of day, the sky, the clouds and the air"
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new("sky", "Sky and air", Icon::Sky, Place::Right).size(size::RIGHT.0)]
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        body(cx, LevelTab::Environment);
    }

    fn status(&self, _app: &App) -> Status {
        Status { hint: "Drag the sun along its path to change the hour.".to_owned(), cells: Vec::new() }
    }
}

pub(super) struct Light;

impl Hand for Light {
    fn tool(&self) -> WorldTool {
        WorldTool::Light
    }

    fn icon(&self) -> Icon {
        Icon::Light
    }

    fn name(&self) -> &'static str {
        "Light"
    }

    fn does(&self) -> &'static str {
        "Picks the level's lights and changes how they shine"
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        parts::snap(cx);
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new("light", "Light", Icon::Light, Place::Right).size(size::RIGHT.0)]
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        body(cx, LevelTab::Lighting);
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        parts::selected(app)
    }

    fn status(&self, _app: &App) -> Status {
        Status { hint: "Click a light in the picture, or pick one in the list.".to_owned(), cells: Vec::new() }
    }
}

/// The panel's list a tool stands for, which the overlays of the picture
/// still ask for (`App::level_tab`).
pub(super) fn tab_of(tool: WorldTool) -> LevelTab {
    match tool {
        WorldTool::Sky => LevelTab::Environment,
        WorldTool::Light => LevelTab::Lighting,
        WorldTool::Squad => LevelTab::Encounters,
        WorldTool::Geometry => LevelTab::Geometry,
        _ => LevelTab::Outliner,
    }
}
