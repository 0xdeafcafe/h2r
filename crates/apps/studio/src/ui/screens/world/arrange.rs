//! Select, Move, Rotate and Size: the tools that arrange what is there.
//! They differ in the handles the picture draws and in what the next press
//! would do.

use super::hand::Hand;
use super::parts;
use crate::app::App;
use crate::app::world_tool::WorldTool;
use crate::ui::kit::bar;
use crate::ui::kit::icon::Icon;
use crate::ui::shell::{Cx, Status};
use crate::viewport::GizmoOp;

pub(super) struct Arrange {
    tool: WorldTool,
    icon: Icon,
    name: &'static str,
    does: &'static str,
}

/// The four, in the strip's order.
pub(super) fn all() -> [Arrange; 4] {
    [
        Arrange { tool: WorldTool::Select, icon: Icon::Select, name: "Select", does: "Picks things in the picture: click one, or hold Cmd to add to it" },
        Arrange { tool: WorldTool::Move, icon: Icon::Move, name: "Move", does: "Moves what is selected along an arrow" },
        Arrange { tool: WorldTool::Rotate, icon: Icon::Rotate, name: "Rotate", does: "Turns what is selected round a ring" },
        Arrange { tool: WorldTool::Scale, icon: Icon::Scale, name: "Size", does: "Makes what is selected larger or smaller" },
    ]
}

/// The handles a tool shows on what is selected.
pub(super) fn handles(tool: WorldTool) -> Option<GizmoOp> {
    match tool {
        WorldTool::Select | WorldTool::Move => Some(GizmoOp::Translate),
        WorldTool::Rotate => Some(GizmoOp::Rotate),
        WorldTool::Scale => Some(GizmoOp::Scale),
        _ => None,
    }
}

/// The tool that shows the handles `op`.
pub(super) fn tool_of(op: GizmoOp) -> WorldTool {
    match op {
        GizmoOp::Translate => WorldTool::Move,
        GizmoOp::Rotate => WorldTool::Rotate,
        GizmoOp::Scale => WorldTool::Scale,
    }
}

impl Hand for Arrange {
    fn tool(&self) -> WorldTool {
        self.tool
    }

    fn icon(&self) -> Icon {
        self.icon
    }

    fn name(&self) -> &'static str {
        self.name
    }

    fn does(&self) -> &'static str {
        self.does
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        parts::snap(cx);
        bar::gap(cx.ui);
        parts::axes(cx);
        bar::gap(cx.ui);
        parts::drop_and_copy(cx);
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        parts::selected(app)
    }

    fn status(&self, app: &App) -> Status {
        let hint = match (self.tool, parts::count(app)) {
            (WorldTool::Move, 1..) => "Drag an arrow to move it. X, Y or Z keeps to one axis, then type how far.".to_owned(),
            (WorldTool::Rotate, 1..) => "Drag a ring to turn it. X, Y or Z keeps to one axis, then type the degrees.".to_owned(),
            (WorldTool::Scale, 1..) => "Drag a handle to size it, or type how many times larger.".to_owned(),
            (_, 0) => "Click a thing to select it. Drag with the right button to look round.".to_owned(),
            (_, n) => format!("{n} selected. G moves, R turns, S sizes."),
        };
        Status { hint, cells: Vec::new() }
    }

    fn taken(&mut self, cx: &mut Cx<'_, '_>) {
        if let Some(op) = handles(self.tool) {
            cx.studio.viewport.op = op;
        }
    }
}
