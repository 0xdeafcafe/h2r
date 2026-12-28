//! Measure (docs/apps/studio/design/world.md, "Measure"): how far it is
//! between two places of the level. What it draws and what a press does is
//! `viewport::measure_tool`'s; this is what is said of it round the picture.

use super::hand::Hand;
use super::metres::METRES;
use crate::app::App;
use crate::app::world_tool::WorldTool;
use crate::ui::kit::button::Tool;
use crate::ui::kit::icon::Icon;
use crate::ui::shell::{Cell, Cx, Status};
use crate::viewport::measure_tool::{DOORWAY, Length, Line, jump_height};

/// What the picture had in the last frame, for the lines round it.
#[derive(Default)]
pub(super) struct Measure {
    count: usize,
    begun: bool,
    newest: Option<Line>,
}

/// How high a player of the open level jumps.
fn jump(app: &App) -> Option<f32> {
    let velocity = app.blockout.gauges.as_ref()?.jump_velocity;
    (velocity > 0.0).then(|| jump_height(velocity))
}

impl Hand for Measure {
    fn tool(&self) -> WorldTool {
        WorldTool::Measure
    }

    fn icon(&self) -> Icon {
        Icon::Measure
    }

    fn name(&self) -> &'static str {
        "Measure"
    }

    fn does(&self) -> &'static str {
        "Click two places to see how far apart they are, and whether a player can jump it"
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        let measure = &mut cx.studio.viewport.tools.measure;
        let off = measure.is_empty().then_some("Nothing is measured yet");
        if Tool::new("measure-clear", Icon::Delete, "Clear", "Takes every measured line off the picture").off(off).show(cx.ui) {
            measure.clear();
        }
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        let of = Length::of(self.newest?);
        let door = format!("a doorway is {DOORWAY:.2} wide and high");
        let beside = jump(app).map_or_else(|| door.clone(), |jump| format!("a jump gets {jump:.2} up, {door}"));
        Some((format!("{:.2} units", of.long), format!("{:.1} m, {:.2} across, {}; {beside}", of.long * METRES, of.across, of.height())))
    }

    fn status(&self, app: &App) -> Status {
        let hint = match (self.begun, self.count) {
            (true, _) => "Click the place to measure to. Esc starts again.",
            (false, 0) => "Click a place on the level, then another, to measure between them. Esc puts the tool away.",
            (false, _) => "Click two more places to measure again. Esc clears the lines.",
        };
        let mut cells = Vec::new();
        if app.session.is_open() && jump(app).is_none() {
            let does = "How high a player jumps is read from the player on your disc, which could not be read";
            cells.push(Cell { id: "measure-jump", words: "Jump not known".to_owned(), does, acts: false });
        }
        if self.count > 0 {
            cells.push(Cell { id: "measure-count", words: format!("{} measured", self.count), does: "How many lines are on the picture", acts: false });
        }
        Status { hint: hint.to_owned(), cells }
    }

    fn taken(&mut self, cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.disarm();
        cx.app.blockout_read_gauges();
    }

    fn put_away(&mut self, cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.tools.measure.put_away();
    }

    fn frame(&mut self, cx: &mut Cx<'_, '_>) {
        let measure = &mut cx.studio.viewport.tools.measure;
        measure.on = true;
        measure.jump = jump(cx.app);
        *self = Self { count: measure.lines().len(), begun: measure.begun(), newest: measure.newest() };
    }
}
