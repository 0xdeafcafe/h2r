//! Place, Path and Volume: the tools that put a thing where the picture is
//! pressed.

pub(super) mod preview;

use map::TagId;
use scenario_edit::BlockKind;
use scenario_edit::volumes::{Holder, VolumeKind};

use super::hand::Hand;
#[cfg(feature = "native")]
use super::lay::Lay;
use super::parts;
use super::path;
use crate::app::{Action, App};
#[cfg(feature = "native")]
use crate::app::piece_models::{HELD, Model};
use crate::app::shortcuts::Command;
use crate::app::world_tool::{self, WorldTool};
use crate::ui::kit::{bar, button, feedback};
use crate::ui::kit::button::{Tool, ToolHit};
use crate::ui::kit::field::Combo;
use crate::ui::kit::drag;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::layout::Area;
use crate::ui::shell::{Cell, Cx, Pane, Place as Side, Status};
#[cfg(feature = "native")]
use crate::viewport::ghost::{Next, Stand, Way as Comes};
use crate::viewport::{GizmoOp, tools::PLACEABLE};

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
    let picked = if now == Way::Along {
        if Tool::new("path-ways", Icon::List, "Placement", "Choose how to put pieces down").show(ui) {
            menu::open_below(ui, "##path-placement", false);
        }
        let mut pick = None;
        if let Some(_menu) = menu::popup(ui, "##path-placement") {
            for (i, (name, does)) in WAY_WORDS.iter().enumerate() {
                let label = format!("{name}###{}", WAY_IDS[i]);
                if MenuRow::from_label(&label).does(does).radio(i == at).show(ui) {
                    pick = Some(i);
                }
            }
        }
        pick
    } else {
        bar::centred(ui, size::field(), || {
            tabs::named_choices(ui, "place-mode", &WAY_IDS, &WAY_WORDS, &[None, along.as_deref(), None], at, None)
        })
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
        let off = cx.app.session.add_refusal(kind).or_else(|| cx.app.blank_refusal(kind));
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
        #[cfg(feature = "native")]
        {
            if super::structures::inspecting(cx) || cx.app.world.browse_structures {
                let now = way(cx.app);
                ways(cx, now);
                bar::gap(ui);
                parts::snapping(cx, false);
                bar::gap(ui);
                super::structures::show_joins(cx);
                return;
            }
        }
        parts::snap(cx);
        bar::gap(ui);
        #[cfg(feature = "native")]
        let ground = {
            let now = way(cx.app);
            ways(cx, now);
            bar::gap(ui);
            if cx.app.place_scatters() { &mut cx.app.place_tools.scatter.spec.ground } else { &mut cx.app.tool_options.gravity }
        };
        // The browser puts one down at a press.
        #[cfg(not(feature = "native"))]
        let ground = &mut cx.app.tool_options.gravity;
        let does = "Rests each new thing on the ground under it";
        if Tool::new("place-drop", Icon::Drop, "Rest on the ground", does).switch(*ground).show(ui) {
            *ground = !*ground;
        }
        #[cfg(feature = "native")]
        {
            bar::next(ui);
            let on = super::lay::turns(cx);
            let tip = "Turns each new one a different way. Right-click for more placement options";
            match Tool::new("place-random", Icon::Refresh, "Any way round", tip).switch(on).behind().answer(ui) {
                Some(ToolHit::Run) => super::lay::set_turns(cx, !on),
                Some(ToolHit::More) => menu::open_below(ui, "##place-more", ui.is_mouse_down(dear_imgui_rs::MouseButton::Left)),
                None => {}
            }
            if let Some(_menu) = menu::popup(ui, "##place-more") {
                self.others(cx);
            }
        }
    }

    #[cfg(feature = "native")]
    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new(PANE, "Place", Icon::Crate, Side::Right).size(size::RIGHT.0)]
    }

    #[cfg(feature = "native")]
    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        let (ui, room, way) = (cx.ui, cx.room, way(cx.app));
        Area::here(ui, room).scroll(ui, "##place-pane", |col| col.put(|_| self.lay.draw(cx, way)));
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        super::World::placement_facts(app)
    }

    fn status(&self, app: &App) -> Status {
        #[cfg(feature = "native")]
        let hint = if let Some(status) = super::structures::status(app) {
            return status;
        } else if app.place_scatters() {
            if app.place_tools.scatter.region.is_some() {
                "Drag again to change the scatter area."
            } else {
                match app.place_tools.scatter.kind {
                    crate::app::place_tools::AreaKind::Volume => "Choose a trigger volume and press Use.",
                    crate::app::place_tools::AreaKind::Flag => "Choose a flag and press Use.",
                    _ => "Drag on the ground to draw a scatter area.",
                }
            }
        } else if app.world.piece.as_deref().is_some_and(|id| world_tool::piece_block(id).is_none()) {
            "Click places one. Drag turns it. Shift click keeps its height. Esc puts the tool away."
        } else if app.world.piece.is_some() {
            "Click places one. Esc puts the tool away."
        } else {
            "Hold Place for a new level entry."
        };
        #[cfg(not(feature = "native"))]
        let hint = if app.world.piece.is_some() {
            "Click places one. Esc puts the tool away."
        } else {
            "Drag a tag from the Library or hold Place for a new level entry."
        };
        Status { hint: hint.to_owned(), cells: Vec::new() }
    }

    fn has_others(&self) -> bool {
        true
    }

    fn others(&mut self, cx: &mut Cx<'_, '_>) {
        #[cfg(feature = "native")]
        {
            if super::structures::inspecting(cx) || cx.app.world.browse_structures {
                let ui = cx.ui;
                menu::group(ui, "Grid");
                parts::grid_step(cx);
                let ground = if cx.app.place_scatters() { &mut cx.app.place_tools.scatter.spec.ground } else { &mut cx.app.tool_options.gravity };
                if MenuRow::from_label("Rest on the ground###place-drop").check(*ground).does("Rests each new thing on the ground under it").show(ui) {
                    *ground = !*ground;
                }
                let turns = super::lay::turns(cx);
                if MenuRow::from_label("Any way round###place-random").check(turns).does("Turns each new one a different way").show(ui) {
                    super::lay::set_turns(cx, !turns);
                }
            }
            if !cx.app.place_scatters() {
                let ui = cx.ui;
                let options = &mut cx.app.tool_options;
                menu::group(ui, "How it lands");
                let does = "One put down near another thing's marker goes onto it, as a weapon onto a rack";
                if MenuRow::from_label("Join the marker near it###place-onto-on").check(options.snap_markers).does(does).show(ui) {
                    options.snap_markers = !options.snap_markers;
                }
                for (n, id, name, does) in [
                    (1, "place-tilted-on", "Random tilt", "Tips each new one forward or back"),
                    (2, "place-rolled-on", "Random roll", "Tips each new one to a side"),
                ] {
                    if MenuRow::from_label(&format!("{name}###{id}")).check(options.random[n]).does(does).show(ui) {
                        options.random[n] = !options.random[n];
                    }
                }
            }
        }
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
        cx.studio.viewport.tools.ghost.next = Some(Next { way: Comes::Drop, piece, card: None });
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
            let entry = cx.app.palettes.held().and_then(|c| c.get(&id).cloned());
            let card = drag::Carried {
                name: entry.as_ref().map_or_else(|| piece_words(&id), |e| e.name.clone()),
                icon: entry.as_ref().map_or(Icon::Crate, super::pieces::icon_of),
                picture: super::pieces::picture(cx, &id),
                what: drag::Cargo::Entry { of: "place".into(), key: id },
                count: 1,
            };
            cx.studio.viewport.tools.ghost.next = Some(Next { way: Comes::Press, piece, card: Some(card) });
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
        let mut asked = Ok(());
        let new = button::Button::new("path-new", "New path", "Leaves this path as it is, and the next press starts another").icon(Icon::Add);
        if bar::centred(ui, size::button(), || new.show(ui)) {
            asked = cx.app.desk_mut().path_select(None);
        }
        bar::gap(ui);
        let mut closed = cx.app.path_tool.doc.recipe.closed;
        let tip = Tip::new("Closed loop", "Joins the last point to the first");
        if bar::centred(ui, size::button(), || button::check(ui, "path-closed", &tip, &mut closed, false, None)) {
            cx.app.path_tool.set_closed(closed);
            cx.app.desk_mut().path_settle();
        }
        bar::gap(ui);
        #[cfg(feature = "native")]
        {
            ways(cx, Way::Along);
            bar::next(ui);
        }
        let off = cx.app.path_tool.point.is_none().then_some("Pick a point of the path first");
        if Tool::new("path-delete", Icon::Delete, "Delete the point", "Takes the picked point out of the path").key(Bound::Shell(Command::Delete)).off(off).show(ui) {
            asked = asked.and(cx.app.path_tool.remove_point());
            cx.app.desk_mut().path_settle();
        }
        bar::gap(ui);
        parts::snap(cx);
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

    fn facts(&self, app: &App) -> Option<(String, String)> {
        let made = app.path_tool.preview_made()?;
        let layout = made.layout.as_ref().ok()?;
        let mut detail = format!("{} over {:.1} units", path::pieces_of(layout.placements.len()), layout.length);
        if app.path_tool.id.is_none() && made.off().is_none() {
            detail.push_str("   Return to place");
        }
        Some((app.path_tool.id.clone().unwrap_or_else(|| "Preview".into()), detail))
    }

    fn status(&self, app: &App) -> Status {
        let path = &app.path_tool;
        let points = path.doc.recipe.points.len();
        let mut hint = crate::viewport::path_tool::hint(&app.desk());
        if path.id.is_none() && path.drag.is_none() && points >= 2
            && let Some(made) = path.preview_made().filter(|p| p.off().is_none())
            && let Ok(layout) = &made.layout
        {
            let count = path::pieces_of(layout.placements.len());
            hint = format!("Drag a round handle to bend the path. Shift drag lifts a point. Return places {count}");
        } else if hint.is_empty() {
            hint = "The path is being laid out".to_owned();
        }
        let count = Cell {
            id: "path-points",
            words: if points == 1 { "1 point".into() } else { format!("{points} points") },
            does: "Control points along the path",
            acts: false,
        };
        Status { hint: hint.trim_end_matches('.').to_owned() + ".", cells: vec![count] }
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
        let (along, _) = h.scene.find("tools-world>Along a path###place-along").unwrap();
        assert_eq!(along[3] - along[1], size::field());
        assert!(h.scene.find("pane-world-place>###place-none").is_ok());
        let random = app.tool_options.random[0];
        h.step(&mut app, &Step::Click("tools-world>##place-random".to_owned(), Button::Left)).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert_eq!(app.tool_options.random[0], !random);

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

const VOLUME_EMPTY: &str = "volume-empty";
const VOLUME_MODES: [(&str, &str); 2] = [
    ("Box", "Show the handles of the whole box"),
    ("Faces", "Show a handle on each side"),
];

/// Volume: a box in the level that scripts and rules read.
#[derive(Default)]
pub(super) struct Volume {
    face: Option<usize>,
    event: Option<(usize, String)>,
    /// One is picked: the first pick puts the others out of the picture.
    picked: bool,
}

impl Volume {
    fn new_volume(cx: &mut Cx<'_, '_>, why: Option<&str>) {
        let ui = cx.ui;
        let unavailable = cx.app.session.volume_add_refusal(VolumeKind::Kill);
        let kill_off = why.or(unavailable.as_deref());
        if MenuRow::new("volume-new-trigger", "New trigger volume").icon(Icon::Volume)
            .does("Puts one where the camera looks").off(why).show(ui)
        {
            cx.actions.push(Action::AddVolume { frame: None, kill: false });
        }
        if MenuRow::new("volume-new-kill", "New kill volume").icon(Icon::Volume)
            .does("Puts one where the camera looks. What goes in dies").off(kill_off).show(ui)
        {
            cx.actions.push(Action::AddVolume { frame: None, kill: true });
        }
    }

    fn add(cx: &mut Cx<'_, '_>, selected: Option<usize>) {
        let ui = cx.ui;
        let why = cx.app.session.volume_add_refusal(VolumeKind::Trigger);
        let draw = Tool::new("volume-draw", Icon::Add, "Draw trigger", "Start a new trigger volume").more().off(why.as_deref());
        match draw.answer(ui) {
            Some(ToolHit::Run) => {
                cx.studio.viewport.volume_faces = false;
                cx.studio.viewport.arm_volume();
            }
            Some(ToolHit::More) => menu::open_below(ui, "##volume-add", ui.is_mouse_down(dear_imgui_rs::MouseButton::Left)),
            None => {}
        }
        if let Some(_menu) = menu::popup(ui, "##volume-add") {
            Self::new_volume(cx, why.as_deref());
        }
        bar::next(ui);
        let killing = !cx.studio.viewport.drawing_volume && selected.zip(cx.app.session.volumes()).is_some_and(|(index, volumes)| {
            volumes.holders(index).iter().any(|holder| matches!(holder, Holder::Kill(_)))
        });
        let kind = if killing { "Kill" } else { "Trigger" };
        let tip = Tip::new("Volume kind", "The current box. Choose a new volume to add it where the camera looks");
        Combo::new("volume-add-kind", tip, kind, size::LABEL_W + space::ICON).icon(Icon::Volume).bar().list(ui, || {
            Self::new_volume(cx, why.as_deref());
        });
    }
}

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
        let ui = cx.ui;
        let selected = cx.app.session.selected_volume();
        Self::add(cx, selected);
        let face_off = if selected.is_none() {
            Some("Select a trigger volume first".to_owned())
        } else {
            cx.app.session.scenario().and_then(|s| s.volume_refusal(VolumeKind::Trigger)).or_else(|| {
                cx.app.session.selected_volume_frame().filter(|frame| frame.axes().is_some()).is_none()
                    .then(|| "This volume has no usable box in the level".to_owned())
            })
        };
        let view = &mut cx.studio.viewport;
        bar::gap(ui);
        let mode = usize::from(view.volume_faces);
        let mode = bar::centred(ui, size::field(), || {
            tabs::named_choices(ui, "volume-mode", &["volume-box", "volume-faces"], &VOLUME_MODES,
                &[None, face_off.as_deref()], mode, None)
        });
        if let Some(mode) = mode {
            view.volume_faces = mode == 1;
            if selected.is_some() {
                view.disarm();
            }
        }
        let box_off = face_off.as_deref().or(view.volume_faces.then_some("Choose Box to move or turn it"));
        for (id, icon, name, does, op) in [
            ("volume-move", Icon::Move, "Move", "Moves the whole box", GizmoOp::Translate),
            ("volume-turn", Icon::Rotate, "Turn", "Turns the whole box", GizmoOp::Rotate),
        ] {
            bar::next(ui);
            if Tool::new(id, icon, name, does).switch(view.op == op && box_off.is_none()).off(box_off).show(ui) {
                view.op = op;
                view.disarm();
            }
        }
        bar::gap(ui);
        parts::snap(cx);
        bar::gap(ui);
        let tip = Tip::new("Isolate", "Hide outlines of other trigger volumes");
        let off = selected.is_none().then_some("Select a trigger volume first");
        button::check(ui, "volume-isolate", &tip, &mut cx.studio.viewport.volume_isolate, false, off);
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        if app.session.is_open() && app.session.selected_volume().is_none() {
            vec![Pane::new(VOLUME_EMPTY, "Volume", Icon::Volume, Side::Right).size(size::RIGHT.0)]
        } else {
            Vec::new()
        }
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        let app = &cx.app;
        let count = app.session.volumes().map_or(0, |v| v.triggers.len());
        let off = app.session.volume_add_refusal(VolumeKind::Trigger);
        let words = if count == 0 { "No trigger volumes" } else { "No volume selected" };
        let hint = if count > 0 { "Choose a trigger in Level." } else { "" };
        let (id, hint, act, action) = match off.as_deref() {
            None => ("volume-empty", hint, Some(("Add trigger", "Put a trigger box where the camera looks")), Some(Action::AddVolume { frame: None, kill: false })),
            Some(scenario_edit::GROWTH_OFF) => ("volume-allow-growth", "The level needs room for a trigger.",
                Some(("Allow growth", "Let the level's full lists grow")), Some(Action::SetAllowGrowth(true))),
            Some(why) => ("volume-empty", why, None, None),
        };
        if feedback::empty(cx.ui, id, Icon::Volume, words, hint, act, cx.room)
            && let Some(action) = action
        {
            cx.actions.push(action);
        }
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        let index = app.session.selected_volume()?;
        let volumes = app.session.volumes()?;
        let [x, y, z] = app.session.selected_volume_frame()?.size;
        let kill = volumes.holders(index).iter().any(|holder| matches!(holder, Holder::Kill(_)));
        let kind = if kill { "Kill" } else { "Trigger" };
        let mut detail = format!("{x:.2} × {y:.2} × {z:.2} units");
        if let Some((_, name)) = self.event.as_ref().filter(|(i, _)| *i == index) {
            detail.push_str(" · ");
            detail.push_str(name);
        }
        Some((kind.to_owned(), detail))
    }

    fn status(&self, app: &App) -> Status {
        if app.session.selected_volume().is_some()
            && let Some(face) = self.face.and_then(|i| crate::viewport::FACE_NAMES.get(i))
        {
            return Status {
                hint: "Drag a square to move one face. Type a distance, Return keeps it, Esc puts it back.".to_owned(),
                cells: vec![Cell {
                    id: "volume-face-name", words: (*face).to_owned(), does: "Tab chooses the next face", acts: false,
                }],
            };
        }
        let hint = if app.session.selected_volume().is_some() {
            "Drag a handle to edit the box.".to_owned()
        } else {
            app.session.volume_add_refusal(VolumeKind::Trigger).unwrap_or_else(|| "Drag on the ground to draw a box.".to_owned())
        };
        Status { hint, cells: Vec::new() }
    }

    fn put_away(&mut self, cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.volume_faces = false;
        cx.studio.viewport.volume_isolate = false;
        self.face = None;
        self.event = None;
        self.picked = false;
        cx.studio.viewport.disarm();
    }

    fn frame(&mut self, cx: &mut Cx<'_, '_>) {
        let view = &mut cx.studio.viewport;
        let selected = cx.app.session.selected_volume();
        if let Some((world, index, face)) = cx.app.world.picked_face.take()
            && world == cx.app.session.world_rev() && selected == Some(index)
        {
            view.disarm();
            view.volume_faces = true;
            view.volume_face = face;
        }
        if selected.is_none() {
            view.volume_faces = false;
            view.volume_isolate = false;
            if view.modal.is_none() && !view.tool_armed() && cx.app.session.volume_add_refusal(VolumeKind::Trigger).is_none() {
                view.arm_volume();
            }
        }
        if !std::mem::replace(&mut self.picked, selected.is_some()) && selected.is_some() {
            view.volume_isolate = true;
        }
        self.face = view.volume_faces.then_some(view.volume_face);
        self.event = selected.and_then(|i| super::properties::volume_event_name(cx.app, i).map(|name| (i, name)));
    }
}

#[cfg(all(test, feature = "native"))]
mod volume_tests {
    use super::*;
    use crate::app::{shell_tests::Temp, tag_tests};
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};
    use crate::ui::screens::world::tests::{press_tool, type_in, window};

    fn press(h: &mut Headless, app: &mut App, part: &str) {
        h.step(app, &Step::Click(part.to_owned(), Button::Left)).unwrap();
        h.frames(app, 3).unwrap();
    }

    #[test]
    fn volume_empty_action_adds_a_trigger_and_toolbar_modes_keep_it_selected() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let temp = Temp::new("world-volume-modes");
        let (mut app, ..) = tag_tests::opened_with_registry(&temp.0, tag_tests::map_at_end(), tag_tests::registry());
        app.dispatch(Action::SelectVolume(None));
        let mut h = window(&mut app, WorldTool::Volume);
        h.studio.shell.reveal(&mut app, VOLUME_EMPTY);
        h.frames(&mut app, 2).unwrap();
        let before = app.session.volumes().unwrap().triggers.len();
        assert!(h.scene.find("tools-world>Trigger###volume-add-kind").is_ok());
        assert!(h.scene.find("tools-world>###volume-faces").is_ok(), "the disabled segment keeps its ID");

        let empty = "pane-world-volume-empty>Add trigger###volume-empty";
        assert_eq!(app.session.volume_add_refusal(VolumeKind::Trigger).as_deref(), Some(scenario_edit::GROWTH_OFF));
        press(&mut h, &mut app, "pane-world-volume-empty>Allow growth###volume-allow-growth");
        assert!(app.session.allow_growth());
        assert_eq!(app.session.volumes().unwrap().triggers.len(), before, "allowing growth adds nothing");
        assert_eq!(app.session.volume_add_refusal(VolumeKind::Trigger), None);
        press(&mut h, &mut app, empty);
        assert_eq!(app.session.volumes().unwrap().triggers.len(), before + 1);
        let selected = app.session.selected_volume();
        assert!(selected.is_some());

        press_tool(&mut h, &mut app, "###volume-faces");
        assert!(h.studio.viewport.volume_faces);
        assert!(!h.studio.viewport.drawing_volume);
        // By its whole label: `###volume-face` alone is also found in the
        // turn's row, `Faces###volume-faces`.
        let face = "pane-world-properties>Face###volume-face";
        assert!(h.scene.find(face).is_ok());
        assert!(h.scene.find("pane-world-properties>###volume-move-face").is_ok());
        assert!(h.scene.find("pane-world-properties>###volume-edit-faces").is_err());

        let frame = app.session.selected_volume_frame().unwrap();
        let axis = h.studio.viewport.volume_face / 2;
        type_in(&mut h, &mut app, "##volume-distance", "0.5");
        let enlarged = app.session.selected_volume_frame().unwrap();
        assert!((enlarged.size[axis] - frame.size[axis] - 0.5).abs() < 1e-3);
        app.dispatch(Action::Undo);
        h.frames(&mut app, 3).unwrap();
        assert_eq!(app.session.selected_volume_frame(), Some(frame));

        // The first pick left it alone in the picture.
        assert!(h.studio.viewport.volume_isolate);
        press_tool(&mut h, &mut app, "###volume-isolate");
        assert!(!h.studio.viewport.volume_isolate);
        press_tool(&mut h, &mut app, "###volume-box");
        assert!(!h.studio.viewport.volume_faces);
        assert_eq!(app.session.selected_volume(), selected);
        assert!(!h.studio.viewport.drawing_volume);
        assert!(h.scene.find(face).is_err());
        assert!(h.scene.find("pane-world-properties>###volume-move-face").is_err());
    }
}
