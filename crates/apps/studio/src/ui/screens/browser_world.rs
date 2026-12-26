//! The level in the browser: its picture, the viewport over it and the
//! tools the viewport has there (docs/apps/studio-web/viewport-desk.md,
//! "The shell"). It stands in for the World screen
//! (docs/apps/studio/design/world.md) until that one names nothing the
//! browser lacks, and goes when it does.

use crate::app::shell::Page;
use crate::app::shortcuts::Command;
use crate::app::world_tool::WorldTool;
use crate::app::{Action, App};
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Bound;
use crate::ui::shell::{Bars, Cell, Cx, Screen, Status};
use crate::viewport::action::queued;
use crate::viewport::{GizmoOp, World};

#[derive(Default)]
pub(super) struct BrowserWorld {
    /// What the armed tool waits for.
    hint: Option<String>,
    /// The tool the viewport was last given.
    given: WorldTool,
    /// What the picture lacks, for the status bar.
    gaps: usize,
}

impl Screen for BrowserWorld {
    fn id(&self) -> &'static str {
        "world"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::World
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: true }
    }

    fn strip(&mut self, cx: &mut Cx<'_, '_>) {
        for (tool, icon, name, does) in [
            (WorldTool::Select, Icon::Select, "Select", "Click a placement or a volume to select it"),
            (WorldTool::Move, Icon::Move, "Move", "Drag an arrow to move the selection along it"),
            (WorldTool::Rotate, Icon::Rotate, "Rotate", "Drag a ring to turn the selection"),
            (WorldTool::Scale, Icon::Scale, "Scale", "Drag a square to size the selection"),
            (WorldTool::Volume, Icon::Volume, "Volume", "Drag on the level to draw a trigger volume"),
        ] {
            if tool == WorldTool::Volume {
                bar::strip_gap(cx.ui);
            }
            let key = Bound::Shell(Command::Take(tool));
            if Tool::new(tool.id(), icon, name, does).key(key).on(cx.app.world_tool() == tool).show(cx.ui)
                && let Err(why) = cx.app.take_world_tool(tool)
            {
                cx.app.info(why);
            }
        }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let session = &cx.app.session;
        let (undo, redo, picked) = (session.can_undo(), session.can_redo(), session.selected().is_some());
        let none = (!picked).then_some("Nothing is selected");
        for (tool, action) in [
            (Tool::new("undo", Icon::Undo, "Undo", "Takes back the last change to the level").off((!undo).then_some("Nothing to undo")), Action::Undo),
            (Tool::new("redo", Icon::Redo, "Redo", "Makes the change again").off((!redo).then_some("Nothing to redo")), Action::Redo),
            (Tool::new("go-to", Icon::Search, "Go to it", "Brings the camera to the selection").off(none), Action::FocusSelected),
            (Tool::new("duplicate", Icon::Duplicate, "Duplicate", "Copies the selection in place").off(none), Action::Duplicate),
            (Tool::new("delete", Icon::Delete, "Delete", "Takes the selection out of the level").off(none), Action::Delete),
        ] {
            if tool.show(cx.ui) {
                cx.actions.push(action);
            }
            bar::next(cx.ui);
        }
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let camera = *cx.app.session.camera();
        let scale = ui.io().display_framebuffer_scale();
        let size = [cx.room[0] * scale[0], cx.room[1] * scale[1]].map(|v| v.max(1.0) as u32);
        let level = cx.app.level;
        let Some(picture) = cx.studio.picture.draw(cx.gpu, &cx.app.desk(), level, &camera, size) else {
            feedback::empty(ui, "no-picture", Icon::Warning, "The level could not be drawn", "The browser would not make its picture", None, cx.room);
            return;
        };
        ui.image(picture, cx.room);
        self.give_tool(cx);
        let world = World::of_item(ui, camera);
        let mut asked = Vec::new();
        cx.studio.viewport.draw(ui, cx.app, cx.gpu, &world, &mut asked);
        cx.actions.extend(queued(asked));
        // A volume was drawn, or put down with Escape: its tool is done.
        if self.given == WorldTool::Volume && !cx.studio.viewport.drawing_volume {
            let _ = cx.app.take_world_tool(WorldTool::Select);
        }
        self.hint = cx.studio.viewport.tool_hint();
        self.gaps = cx.studio.picture.gaps.len();
    }

    fn status(&self, app: &App) -> Status {
        let hint = self.hint.clone().or_else(|| app.said().map(str::to_owned));
        let picked = app.session.selection().len();
        let mut cells = vec![Cell {
            id: "picked",
            words: format!("{picked} selected"),
            does: "How many placements are selected",
            acts: false,
        }];
        if self.gaps > 0 {
            cells.push(Cell { id: "gaps", words: format!("{} not drawn", self.gaps), does: "Parts of the level its picture lacks", acts: false });
        }
        if app.session.is_dirty() {
            cells.push(Cell { id: "kept", words: "Not saved".into(), does: "A change to the level stays in this page: the saved copy has the tags' changes only", acts: false });
        }
        Status { hint: hint.unwrap_or_else(|| "Click picks. Hold the right button to look, and W A S D to fly".into()), cells }
    }
}

impl BrowserWorld {
    /// The viewport works with the tool in hand.
    fn give_tool(&mut self, cx: &mut Cx<'_, '_>) {
        let tool = cx.app.world_tool();
        if std::mem::replace(&mut self.given, tool) == tool {
            return;
        }
        let view = &mut cx.studio.viewport;
        view.disarm();
        match tool {
            WorldTool::Move => view.op = GizmoOp::Translate,
            WorldTool::Rotate => view.op = GizmoOp::Rotate,
            WorldTool::Scale => view.op = GizmoOp::Scale,
            WorldTool::Volume => view.arm_volume(),
            _ => {}
        }
    }
}
