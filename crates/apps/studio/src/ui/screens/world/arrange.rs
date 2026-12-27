//! Select, Move, Rotate and Size: the tools that arrange what is there.
//! They differ in the handles the picture draws and in what the next press
//! would do. G, R and S, and the pie's Move, Rotate and Scale, begin the run
//! itself ([`start`]).

use dear_imgui_rs::Ui;

use super::hand::Hand;
use super::parts;
use crate::app::App;
use crate::app::world_tool::WorldTool;
use crate::ui::kit::bar;
use crate::ui::kit::icon::Icon;
use crate::ui::shell::{Cx, Status};
use crate::viewport::modal::Kind;
use crate::viewport::{GizmoOp, ViewportView};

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
        Arrange { tool: WorldTool::Move, icon: Icon::Move, name: "Move", does: "Moves what is selected along an arrow. The key starts it at the pointer" },
        Arrange { tool: WorldTool::Rotate, icon: Icon::Rotate, name: "Rotate", does: "Turns what is selected round a ring. The key starts it at the pointer" },
        Arrange { tool: WorldTool::Scale, icon: Icon::Scale, name: "Size", does: "Makes what is selected larger or smaller. The key starts it at the pointer" },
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

/// The run a tool makes with the pointer (`viewport::modal`).
pub(in crate::ui) fn run_of(tool: WorldTool) -> Option<Kind> {
    match tool {
        WorldTool::Move => Some(Kind::Grab),
        WorldTool::Rotate => Some(Kind::Rotate),
        WorldTool::Scale => Some(Kind::Scale),
        _ => None,
    }
}

/// Take Move, Rotate or Scale and begin its run on what is selected, as in
/// Blender: the pointer moves it with no button held.
pub(in crate::ui) fn start(ui: &Ui, app: &mut App, view: &mut ViewportView, tool: WorldTool) {
    if let Err(why) = app.take_world_tool(tool) {
        return app.info(why);
    }
    // The run outlives the key: letting go of it changes no tool.
    app.keep_world_tool();
    if let Some(kind) = run_of(tool) {
        view.begin_modal(ui, app, kind, None);
    }
}

/// A run went over to another by its key: the tool in hand is that one too.
pub(in crate::ui) fn follow(app: &mut App, view: &ViewportView) {
    let runs = all().map(|a| a.tool).into_iter().find(|t| run_of(*t).is_some_and(|kind| view.modal_kind() == Some(kind)));
    if let Some(tool) = runs.filter(|_| run_of(app.world_tool()).is_some()) {
        let _ = app.take_world_tool(tool);
    }
}

/// `tool`'s key went down at `now`. With the pointer over the picture and
/// something selected, G, R and S begin their run ([`start`]). Else the key
/// takes the tool alone.
pub(in crate::ui) fn key(ui: &Ui, app: &mut App, view: &mut ViewportView, tool: WorldTool, now: f64) {
    app.press_world_tool(tool, now);
    let free = view.hovered() && !view.tools.under_way() && app.desk().whole_trying().is_none();
    if free && app.world_tool() == tool && run_of(tool).is_some() && app.session.selected_transform().is_some() {
        start(ui, app, view, tool);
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
            (WorldTool::Move, 1..) => "Drag an arrow to move it, or press G and point. X, Y or Z keeps to one axis, and a number is exact.".to_owned(),
            (WorldTool::Rotate, 1..) => "Drag a ring to turn it, or press R and point. X, Y or Z keeps to one axis, and a number is exact.".to_owned(),
            (WorldTool::Scale, 1..) => "Drag a handle to size it, or press S and point. A number is how many times larger.".to_owned(),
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
