//! Place, Path and Volume: the tools that put a thing where the picture is
//! pressed.

use scenario_edit::BlockKind;

use super::hand::Hand;
use super::parts;
use crate::app::App;
use crate::app::shortcuts::Command;
use crate::app::world_tool::{self, WorldTool};
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::size;
use crate::ui::shell::{Cx, Pane, Place as Side, Status};
use crate::viewport::tools::PLACEABLE;

/// Place: the piece in hand goes down at each press.
#[derive(Default)]
pub(super) struct Place {
    /// The piece the picture was armed with.
    armed: Option<String>,
}

/// What a piece (`WorldState::piece`) is called.
pub(super) fn piece_words(piece: &str) -> String {
    if let Some(kind) = world_tool::piece_block(piece) {
        return PLACEABLE.iter().find(|(k, _)| *k == kind).map_or(scenario_edit::layout::block(kind).label, |(_, words)| words).to_owned();
    }
    let path = piece.rsplit(':').next().unwrap_or(piece);
    crate::app::tag_api::path_leaf(path).unwrap_or(path).to_owned()
}

/// The kinds a new entry can be made of with nothing picked from the
/// Library, as a menu's rows. The one pressed.
pub(super) fn kinds(cx: &mut Cx<'_, '_>) -> Option<BlockKind> {
    let ui = cx.ui;
    let on = cx.app.world.piece.as_deref().and_then(world_tool::piece_block);
    let mut picked = None;
    for (kind, words) in PLACEABLE {
        let id = format!("piece-{}", kind.name());
        let off = cx.app.session.add_refusal(kind);
        if MenuRow::new(&id, words).does("Each press puts a new one down").radio(on == Some(kind)).off(off).show(ui) {
            picked = Some(kind);
        }
    }
    picked
}

impl Hand for Place {
    fn tool(&self) -> WorldTool {
        WorldTool::Place
    }

    fn icon(&self) -> Icon {
        Icon::Crate
    }

    fn name(&self) -> &'static str {
        "Place"
    }

    fn does(&self) -> &'static str {
        "Puts the piece you picked in the Library where you click"
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        parts::snap(cx);
        bar::gap(ui);
        let options = &mut cx.app.tool_options;
        let does = "Rests each new thing on the ground under it";
        if Tool::new("place-drop", Icon::Drop, "Rest on the ground", does).switch(options.gravity).show(ui) {
            options.gravity = !options.gravity;
        }
        bar::next(ui);
        let does = "Tips each new thing to lie flat on a slope";
        if Tool::new("place-lean", Icon::Ramp, "Lean with the slope", does).switch(options.snap_normal).show(ui) {
            options.snap_normal = !options.snap_normal;
        }
        bar::next(ui);
        let does = "Turns each new thing a different way";
        if Tool::new("place-turn", Icon::Refresh, "Turn each one", does).switch(options.random[0]).show(ui) {
            options.random[0] = !options.random[0];
        }
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        let piece = app.world.piece.as_deref()?;
        let what = piece.strip_prefix("tag:").map_or("New entry", |_| "Piece in hand");
        Some((piece_words(piece), what.to_owned()))
    }

    fn status(&self, app: &App) -> Status {
        let hint = match app.world.piece.as_deref() {
            Some(piece) => format!("Click to place {}. Esc puts the tool away.", piece_words(piece)),
            None => "Pick a piece in the Library, or hold the tool for a new entry. Then click in the picture.".to_owned(),
        };
        Status { hint, cells: Vec::new() }
    }

    fn has_others(&self) -> bool {
        true
    }

    fn others(&mut self, cx: &mut Cx<'_, '_>) {
        menu::group(cx.ui, "A new entry");
        if let Some(kind) = kinds(cx) {
            cx.app.world.piece = Some(world_tool::block_piece(kind));
        }
    }

    fn taken(&mut self, cx: &mut Cx<'_, '_>) {
        // What a menu armed by hand (a copy of one thing) goes down first.
        self.armed = if cx.studio.viewport.tool_armed() { cx.app.world.piece.clone() } else { None };
    }

    fn put_away(&mut self, cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.disarm();
        self.armed = None;
    }

    fn frame(&mut self, cx: &mut Cx<'_, '_>) {
        let view = &mut cx.studio.viewport;
        if view.modal.is_some() || (view.tool_armed() && self.armed == cx.app.world.piece) {
            return;
        }
        self.armed.clone_from(&cx.app.world.piece);
        match self.armed.as_deref() {
            Some(piece) => match world_tool::piece_block(piece) {
                Some(kind) => view.arm_place(kind, None),
                None => view.arm_tag(piece.to_owned()),
            },
            None => view.disarm(),
        }
    }
}

/// Path: things laid out along a line drawn on the ground.
pub(super) struct Path;

impl Hand for Path {
    fn tool(&self) -> WorldTool {
        WorldTool::Path
    }

    fn icon(&self) -> Icon {
        Icon::Path
    }

    fn name(&self) -> &'static str {
        "Path"
    }

    fn does(&self) -> &'static str {
        "Lays things out along a line you draw on the ground"
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        parts::snap(cx);
        bar::gap(ui);
        let mut asked = Ok(());
        if Tool::new("path-new", Icon::Add, "New path", "Leaves this path as it is, and the next press starts another").show(ui) {
            asked = cx.app.desk_mut().path_select(None);
        }
        bar::next(ui);
        let closed = cx.app.path_tool.doc.recipe.closed;
        if Tool::new("path-closed", Icon::Loop, "Closed loop", "Joins the last point to the first").switch(closed).show(ui) {
            cx.app.path_tool.set_closed(!closed);
            cx.app.desk_mut().path_settle();
        }
        bar::next(ui);
        let off = cx.app.path_tool.point.is_none().then_some("Pick a point of the path first");
        if Tool::new("path-delete", Icon::Delete, "Delete the point", "Takes the picked point out of the path").key(Bound::Shell(Command::Delete)).off(off).show(ui) {
            asked = asked.and(cx.app.path_tool.remove_point());
            cx.app.desk_mut().path_settle();
        }
        if let Err(why) = asked {
            cx.app.info(why);
        }
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new("path", "Path", Icon::Path, Side::Right).size(size::RIGHT.0)]
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        parts::old(ui, "##old-path", room, || crate::ui::path_tool::body(ui, cx.app));
    }

    fn status(&self, app: &App) -> Status {
        Status { hint: crate::viewport::path_tool::hint(&app.desk()), cells: Vec::new() }
    }
}

/// Volume: a box in the level that scripts and rules read.
pub(super) struct Volume;

impl Hand for Volume {
    fn tool(&self) -> WorldTool {
        WorldTool::Volume
    }

    fn icon(&self) -> Icon {
        Icon::Volume
    }

    fn name(&self) -> &'static str {
        "Volume"
    }

    fn does(&self) -> &'static str {
        "Draws a box that knows when something is inside it"
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        parts::snap(cx);
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        app.session.selected_volume().and_then(|_| parts::selected(app))
    }

    fn status(&self, _app: &App) -> Status {
        Status { hint: "Drag on the ground to draw a box. Esc puts the tool away.".to_owned(), cells: Vec::new() }
    }

    fn put_away(&mut self, cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.disarm();
    }

    fn frame(&mut self, cx: &mut Cx<'_, '_>) {
        let view = &mut cx.studio.viewport;
        if view.modal.is_none() && !view.tool_armed() {
            view.arm_volume();
        }
    }
}
