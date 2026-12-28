//! Place, Path and Volume: the tools that put a thing where the picture is
//! pressed.

use map::TagId;
use scenario_edit::BlockKind;

use super::hand::Hand;
#[cfg(feature = "native")]
use super::lay::Lay;
use super::parts;
use super::path;
use crate::app::App;
#[cfg(feature = "native")]
use crate::app::piece_models::{HELD, Model};
use crate::app::shortcuts::Command;
use crate::app::world_tool::{self, WorldTool};
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::drag;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
#[cfg(feature = "native")]
use crate::ui::kit::tabs;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::scroll;
use crate::ui::shell::{Cx, Pane, Place as Side, Status};
#[cfg(feature = "native")]
use crate::viewport::ghost::{Next, Stand, Way as Comes};
use crate::viewport::tools::PLACEABLE;

const PANE: &str = "place";
/// The most kinds of thing from other maps shown at once: a model is held
/// for each, and some for what is in hand.
#[cfg(feature = "native")]
const BROUGHT: usize = HELD - 8;

/// Place: the piece in hand goes down at each press, or all over an area.
#[derive(Default)]
pub(super) struct Place {
    /// The piece the picture was armed with.
    armed: Option<String>,
    #[cfg(feature = "native")]
    lay: Lay,
}

/// How the piece in hand goes down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Way {
    /// One at each press.
    One,
    /// Along a line drawn on the ground: the Path tool's.
    Along,
    /// Many over an area.
    Scatter,
}

#[cfg(feature = "native")]
const WAYS: [Way; 3] = [Way::One, Way::Along, Way::Scatter];
#[cfg(feature = "native")]
const WAY_IDS: [&str; 3] = ["place-one", "place-along", "place-scatter"];
#[cfg(feature = "native")]
const WAY_WORDS: [(&str, &str); 3] = [
    ("One", "Places a single piece at a time"),
    ("Along a path", "Repeats a piece along a line"),
    ("Scatter", "Spreads pieces across an area"),
];

#[cfg(feature = "native")]
fn way(app: &App) -> Way {
    if app.place_scatters() { Way::Scatter } else { Way::One }
}

/// The ways, one of them on: Place and Path are one tool to whoever places.
#[cfg(feature = "native")]
fn ways(cx: &mut Cx<'_, '_>, now: Way) {
    let ui = cx.ui;
    let at = WAYS.iter().position(|&way| way == now).unwrap_or_default();
    let along = cx.app.place_along_off().filter(|_| now != Way::Along);
    let picked = if let Some(why) = along.as_deref() {
        tabs::segmented_all(ui, &WAY_WORDS.map(|(words, _)| words), &WAY_WORDS.map(|(_, tip)| tip),
            &[None, Some(why), None], "place-mode", at)
    } else {
        tabs::named(ui, "place-mode", &WAY_IDS, &WAY_WORDS, at)
    };
    let picked = picked.filter(|&n| n != at).map(|n| WAYS[n]);
    let asked = match picked {
        Some(Way::Along) => cx.app.place_along(),
        Some(way) => cx.app.take_world_tool(WorldTool::Place).map(|()| cx.app.place_scatter(way == Way::Scatter)),
        None => Ok(()),
    };
    if let Err(why) = asked {
        cx.app.info(why);
    }
}

/// The model of piece `id`, once it is read.
#[cfg(feature = "native")]
pub(super) fn model(cx: &mut Cx<'_, '_>, id: &str) -> Option<std::sync::Arc<scenario_edit::native_view::preview::Piece>> {
    match cx.app.piece_model(id) {
        Model::Ready(piece) => Some(piece),
        Model::Reading => {
            crate::perf::keep_drawing("piece model");
            None
        }
        Model::None(_) => None,
    }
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
        #[cfg(feature = "native")]
        {
            let now = way(cx.app);
            ways(cx, now);
            bar::gap(ui);
        }
        #[cfg(feature = "native")]
        let ground = if cx.app.place_scatters() { &mut cx.app.place_tools.scatter.spec.ground } else { &mut cx.app.tool_options.gravity };
        // The browser puts one down at a press.
        #[cfg(not(feature = "native"))]
        let ground = &mut cx.app.tool_options.gravity;
        let does = "Rests each new thing on the ground under it";
        if Tool::new("place-drop", Icon::Drop, "Rest on the ground", does).switch(*ground).show(ui) {
            *ground = !*ground;
        }
    }

    #[cfg(feature = "native")]
    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new(PANE, "Place", Icon::Crate, Side::Right).size(size::RIGHT.0)]
    }

    #[cfg(feature = "native")]
    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        let (ui, room, way) = (cx.ui, cx.room, way(cx.app));
        scroll(ui, "##place-pane", room, || self.lay.draw(cx, way));
    }

    #[cfg(not(feature = "native"))]
    fn facts(&self, app: &App) -> Option<(String, String)> {
        let piece = app.world.piece.as_deref()?;
        let what = piece.strip_prefix("tag:").map_or("New entry", |_| "Piece in hand");
        Some((piece_words(piece), what.to_owned()))
    }

    fn status(&self, app: &App) -> Status {
        #[cfg(feature = "native")]
        let hint = if app.place_scatters() {
            if app.place_tools.scatter.region.is_some() {
                "Drag again to change the scatter area."
            } else {
                match app.place_tools.scatter.kind {
                    crate::app::place_tools::AreaKind::Volume => "Choose a trigger volume and press Use.",
                    crate::app::place_tools::AreaKind::Flag => "Choose a flag and press Use.",
                    _ => "Drag on the ground to draw a scatter area.",
                }
            }
        } else if app.world.piece.is_some() {
            "Click to place one. Esc puts the tool away."
        } else {
            "Hold Place for a new level entry."
        };
        #[cfg(not(feature = "native"))]
        let hint = if app.world.piece.is_some() {
            "Click to place one. Esc puts the tool away."
        } else {
            "Drag a tag from the Library or hold Place for a new level entry."
        };
        Status { hint: hint.to_owned(), cells: Vec::new() }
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
        #[cfg(feature = "native")]
        cx.app.place_scatter(false);
        self.armed = None;
    }

    fn frame(&mut self, cx: &mut Cx<'_, '_>) {
        #[cfg(feature = "native")]
        self.ghosts(cx);
        let view = &mut cx.studio.viewport;
        #[cfg(feature = "native")]
        if cx.app.place_scatters() {
            // One a menu armed goes down first.
            if view.tool_armed() && self.armed.is_none() {
                cx.app.place_scatter(false);
                self.armed.clone_from(&cx.app.world.piece);
            } else {
                view.disarm();
                self.armed = None;
            }
            return;
        }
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

/// What the picture shows whatever the tool: the things placed from other
/// maps, whose models the game does not have, and the piece `carried` over it.
#[cfg(feature = "native")]
pub(super) fn coming(cx: &mut Cx<'_, '_>, carried: Option<String>) {
    let ghost = &mut cx.studio.viewport.tools.ghost;
    ghost.next = None;
    ghost.standing.clear();
    let mut brought: Vec<(TagId, Vec<Stand>)> = Vec::new();
    if cx.app.places_brought() {
        let app = &*cx.app;
        for m in app.session.markers().iter().filter(|m| app.layers.placement(m.block)) {
            let Some(tag) = m.object.filter(|tag| app.brought_piece(*tag).is_some()) else { continue };
            let stand = Stand { at: m.position, axes: m.axes, scale: m.scale };
            match brought.iter_mut().find(|(of, _)| *of == tag) {
                Some((_, stands)) => stands.push(stand),
                None => brought.push((tag, vec![stand])),
            }
        }
    }
    for (tag, stands) in brought.into_iter().take(BROUGHT) {
        if let Some(id) = cx.app.brought_piece(tag)
            && let Some(piece) = model(cx, &id)
        {
            cx.studio.viewport.tools.ghost.standing.push((piece, stands));
        }
    }
    if let Some(id) = carried {
        let piece = model(cx, &id);
        cx.studio.viewport.tools.ghost.next = Some(Next { way: Comes::Drop, piece });
    }
}

#[cfg(feature = "native")]
impl Place {
    /// What the picture shows before it is there: the one the next press
    /// puts down, or every one of a scatter.
    fn ghosts(&self, cx: &mut Cx<'_, '_>) {
        let Some(id) = cx.app.world.piece.clone().filter(|_| !drag::carrying()) else { return };
        let piece = if world_tool::piece_block(&id).is_none() { model(cx, &id) } else { None };
        if !cx.app.place_scatters() {
            cx.studio.viewport.tools.ghost.next = Some(Next { way: Comes::Press, piece });
            return;
        }
        let scales = cx.app.piece_scales();
        let (Some(piece), Some(made)) = (piece, cx.app.place_points()) else { return };
        let stands = made.points.iter().map(|p| Stand::turned(p.at, p.ypr, if scales { p.scale } else { 1.0 })).collect();
        cx.studio.viewport.tools.ghost.standing.push((piece, stands));
    }
}

/// Path: things laid out along a line drawn on the ground.
#[derive(Default)]
pub(super) struct Path {
    pane: path::Pane,
}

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
        #[cfg(feature = "native")]
        {
            ways(cx, Way::Along);
            bar::gap(ui);
        }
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
        vec![Pane::new(path::ID, "Path", Icon::Path, Side::Right).size(size::RIGHT.0)]
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        self.pane.draw(cx);
    }

    fn frame(&mut self, cx: &mut Cx<'_, '_>) {
        cx.app.read_path_preview_models();
    }

    fn status(&self, app: &App) -> Status {
        let mut hint = crate::viewport::path_tool::hint(&app.desk());
        if hint.is_empty() {
            hint = "The path is being laid out".to_owned();
        }
        Status { hint: hint.trim_end_matches('.').to_owned() + ".", cells: Vec::new() }
    }
}

#[cfg(all(test, feature = "native"))]
mod place_tests {
    use super::*;
    use crate::app::shell_tests::{Temp, level_app};
    use crate::headless::ONE_CONTEXT;
    use crate::script::{Button, Step};
    use crate::ui::screens::world::tests::window;

    #[test]
    fn place_mode_segments_switch_between_one_and_scatter() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let temp = Temp::new("place-mode-segments");
        let mut app = level_app(&temp.0);
        let mut h = window(&mut app, WorldTool::Place);
        assert!(h.scene.find("tools-world>Along a path###place-along").is_ok());
        assert!(h.scene.find("pane-world-place>###place-none").is_ok());

        h.step(&mut app, &Step::Click("tools-world>Scatter###place-scatter".to_owned(), Button::Left)).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert!(app.place_scatters());
        assert!(!h.studio.viewport.tool_armed());
        assert!(h.scene.find("pane-world-place>###place-scatters").is_ok());

        h.step(&mut app, &Step::Click("tools-world>One###place-one".to_owned(), Button::Left)).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert!(!app.place_scatters());
        assert!(h.scene.find("pane-world-place>###place-lay").is_err());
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
        Status { hint: "Drag on the ground to draw a box. Choose Faces to resize it.".to_owned(), cells: Vec::new() }
    }

    fn put_away(&mut self, cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.volume_faces = false;
        cx.studio.viewport.volume_isolate = false;
        cx.studio.viewport.disarm();
    }

    fn frame(&mut self, cx: &mut Cx<'_, '_>) {
        let view = &mut cx.studio.viewport;
        if let Some((world, index, face)) = cx.app.world.picked_face.take()
            && world == cx.app.session.world_rev() && cx.app.session.selected_volume() == Some(index)
        {
            view.disarm();
            view.volume_faces = true;
            view.volume_face = face;
        }
        if view.volume_faces && cx.app.session.selected_volume().is_some() {
            return;
        }
        if view.modal.is_none() && !view.tool_armed() {
            view.arm_volume();
        }
    }
}
