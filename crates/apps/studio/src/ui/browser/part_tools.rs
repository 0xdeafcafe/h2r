//! The tools of one part of a level opened by itself, by the names of the
//! native build's (`ui/level_assets.rs`): the level's other parts, then the
//! part's own (`ui/modeling.rs`).

use dear_imgui_rs::Ui;
use geometry_edit::Target;

use super::{Studio, areas, modeling};
use crate::app::{Action, App};
use crate::theme;
use crate::viewport::Gpu;

/// How much of the pane the cells of the other parts have, and between which
/// heights.
const CELLS: (f32, f32, f32) = (0.22, 90.0, 150.0);

impl Studio {
    pub(in crate::ui) fn part_tools(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, part: Target, actions: &mut Vec<Action>) {
        let (share, least, most) = CELLS;
        let height = (ui.content_region_avail()[1] * share).clamp(least, most);
        crate::ui::kit::pane::window::fixed(ui, "level-bsp-areas", [0.0, height], || areas::picker(ui, app, "level-dock", actions));
        let name = app.area_chip(part);
        crate::ui::kit::words::group_header(ui, &name);
        modeling::edit_body(ui, app, &mut self.modeling, part, gpu, &mut self.map_list, actions);
    }
}
