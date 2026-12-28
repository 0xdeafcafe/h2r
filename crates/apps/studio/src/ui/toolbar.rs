//! Compact controls for the docked picture, and the old shortcut IDs that
//! lead to the World tools.

use dear_imgui_rs::Ui;

use crate::app::panes::Place;
use crate::app::shortcuts::{self, Command};
use crate::app::world_tool::WorldTool;
use crate::app::{Action, App};
use crate::theme::icon;
use crate::ui::kit::bar;
use crate::ui::kit::button::{self, Tool};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::rich::{self, MenuItem, MenuRow};
use crate::ui::kit::popup_anchor;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::size;
use crate::ui::screens::world;
use crate::viewport::{GizmoOp, ViewportView};

/// Requests the picture and the World panes consume on their next frame.
#[derive(Default)]
pub(super) struct Asked {
    pub find: bool,
    pub bsps: bool,
}

/// The native viewport still handles the precision menu at the pointer
/// until its caller can open it beside the World controls.
pub(super) enum Keyed {
    Done,
    List,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Route {
    Take(WorldTool),
    Forge,
    Blockout,
    Brush,
    Cut,
    Plan,
    Axes,
    Drop,
    Precision,
    Delete,
    Duplicate,
    Show,
    Camera,
    BuildGround,
    Inspect,
    Find,
    Bsps,
    MapText,
    NewTag,
}

use Route::*;
use WorldTool::{Geometry, Move, Path, Rotate, Scale, Select, Volume};

impl Route {
    fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            "objects" => Take(Select),
            "geometry" => Take(Geometry),
            "move" => Take(Move),
            "rotate" => Take(Rotate),
            "scale" => Take(Scale),
            "place" => Take(WorldTool::Place),
            "volume" => Take(Volume),
            "path" => Take(Path),
            "forge" => Forge,
            "blockout" => Blockout,
            "brush" => Brush,
            "cut" => Cut,
            "plan" => Plan,
            "axes" => Axes,
            "drop" => Drop,
            "snap" | "options" => Precision,
            "delete" => Delete,
            "duplicate" => Duplicate,
            "view" => Show,
            "camera" => Camera,
            "ground" => BuildGround,
            "inspect" => Inspect,
            "bsps" => Bsps,
            "map-text" => MapText,
            "new-tag" => NewTag,
            _ => return None,
        })
    }

    fn key(self) -> Command {
        Command::Tool(match self {
            Take(Select) => "objects",
            Take(WorldTool::Place) => "place",
            Take(tool @ (Geometry | Path | Volume)) => tool.id(),
            Take(tool) => return Command::Take(tool),
            Forge => "forge",
            Blockout => "blockout",
            Brush => "brush",
            Cut => "cut",
            Plan => "plan",
            Axes => return Command::LocalAxes,
            Drop => return Command::SnapToGround,
            Precision => "options",
            Delete => return Command::Delete,
            Duplicate => return Command::Duplicate,
            Show => "view",
            Camera => "camera",
            BuildGround => "ground",
            Inspect => "inspect",
            Find => return Command::Find,
            Bsps => "bsps",
            MapText => "map-text",
            NewTag => "new-tag",
        })
    }

    fn off(self, app: &App) -> Option<String> {
        use crate::app::forge_mode as fm;
        let why = match self {
            Take(Scale) if app.forge_mode_on() => Some("A map variant has no scale"),
            Drop | Delete | Duplicate if app.forge_mode_on() => Some(fm::USE_PANEL),
            Blockout | Brush | Cut | Plan if app.forge_mode_on() => Some(fm::NO_BLOCKOUT),
            BuildGround if app.forge_mode_on() => Some(fm::AI),
            Brush | Cut | Plan if !app.blockout.on => Some("Turn Block-out on first"),
            Drop if app.session.selection().is_empty() && app.desk().encounter_selected().is_none() => {
                Some("Select a placement or encounter first")
            }
            Delete if app.session.selection().is_empty() && app.session.selected_volume().is_none()
                && app.session.selected_stood().is_none() => Some("Select something first"),
            Duplicate if app.session.selection().is_empty() && app.session.selected_stood().is_none() => {
                Some("Select a placement first")
            }
            Bsps if app.bsp_groups().is_empty() => Some("This level has no BSPs to pick"),
            _ => None,
        };
        why.map(str::to_owned).or_else(|| match self {
            Take(Volume) if app.world_tool() != Volume => app.world_tool_off(Volume).or_else(|| {
                app.session.volume_add_refusal(scenario_edit::volumes::VolumeKind::Trigger)
            }),
            Take(tool) => app.world_tool_off(tool),
            _ => None,
        })
    }

    fn run(self, app: &mut App, view: &mut ViewportView, actions: &mut Vec<Action>, asked: &mut Asked) -> Keyed {
        if let Some(why) = self.off(app) {
            app.info(why);
            return Keyed::Done;
        }
        match self {
            Take(tool) => take(app, view, tool),
            Forge => {
                if let Err(why) = app.forge_mode_set(!app.forge_mode_on()) {
                    app.error(why);
                }
            }
            Blockout => {
                app.blockout_toggle(!app.blockout.on);
            }
            Brush => brush(app),
            Cut => app.blockout.new_cut = !app.blockout.new_cut,
            Plan => {
                let kind = if app.plan.tool.kind.is_some() { None } else { Some(plan_gen::Section::Regions) };
                app.plan_tool(kind);
            }
            Axes => view.local = !view.local,
            Drop => actions.push(super::snap_to_ground_action(app)),
            Precision => return Keyed::List,
            Delete => actions.push(Action::Delete),
            Duplicate => actions.push(Action::Duplicate),
            Show => request_view(app, world::request_show),
            Camera => request_view(app, world::request_camera),
            BuildGround => actions.push(Action::BuildGround),
            Inspect => take(app, view, if app.pairing.inspect.on { Select } else { WorldTool::Inspect }),
            Find => asked.find = true,
            Bsps => asked.bsps = true,
            MapText if app.session.is_open() && app.loaded_halo1().is_none() => view.arm_map_text(app),
            NewTag if app.loaded_halo1().is_none() => {
                if let Some(map) = crate::app::places::here_map(app) {
                    super::new_tag::open(app, crate::app::assets::NewTagScope::Map(map));
                }
            }
            MapText | NewTag => {}
        }
        Keyed::Done
    }
}

fn take(app: &mut App, view: &mut ViewportView, requested: WorldTool) {
    let before = app.world_tool();
    let tool = if before == requested && matches!(requested, Path | Volume) { Select } else { requested };
    if let Err(why) = app.take_world_tool(tool) {
        return app.info(why);
    }
    app.keep_world_tool();
    if tool == WorldTool::Place {
        // Shift+P also brings Pieces back if Place was already in hand.
        app.world.pieces_asked = true;
        if !world::shows(app) && let Err(why) = app.open_world() {
            app.info(why);
        }
    }
    // A docked picture can receive input without running the World's hand
    // callbacks that normally set its handles or arm a volume.
    if !world::shows(app) && tool != before {
        view.disarm();
        match tool {
            Select | Move => view.op = GizmoOp::Translate,
            Rotate => view.op = GizmoOp::Rotate,
            Scale => view.op = GizmoOp::Scale,
            Volume => view.arm_volume(),
            _ => {}
        }
    }
}

fn request_view(app: &mut App, request: fn(&mut App)) {
    if !world::shows(app) && app.session.is_open() && app.loaded_halo1().is_none()
        && let Err(why) = app.open_world()
    {
        return app.info(why);
    }
    request(app);
}

fn brush(app: &mut App) {
    if let Err(why) = app.open_world() {
        return app.info(why);
    }
    let layout = app.frame.panes.edit("world");
    layout.show("blockout", layout.place("blockout", Place::Right));
}

/// Entry point for the scene's shortcut table.
pub(super) fn keyed(app: &mut App, viewport: &mut ViewportView, actions: &mut Vec<Action>, asked: &mut Asked, id: &str) -> Keyed {
    Route::from_id(id).map_or(Keyed::Done, |route| route.run(app, viewport, actions, asked))
}

/// Entry point for the viewport menu already opened by the caller.
pub(super) fn keyed_body(ui: &Ui, app: &mut App, viewport: &mut ViewportView, _actions: &mut Vec<Action>, id: &str) {
    if Route::from_id(id) == Some(Precision) {
        super::tool_options::controls(ui, app, viewport);
    }
}

const HANDS: &[Route] = &[
    Take(Select), Take(Move), Take(Rotate), Take(Scale), Take(WorldTool::Place),
    Take(Geometry), Take(Path), Take(Volume),
];

const GROUPS: &[(&str, &[Route])] = &[
    ("Tools", HANDS),
    ("Arrange", &[Axes, Drop, Duplicate, Delete]),
    ("Block-out and Forge", &[Blockout, Brush, Cut, Plan, Forge]),
    ("Picture", &[Camera, Show, Inspect, BuildGround]),
];

fn quick_hand(app: &App) -> Route {
    match app.world_tool() {
        tool @ (Move | Rotate | Scale | WorldTool::Place | Geometry | Path | Volume) => Take(tool),
        _ => Take(Select),
    }
}

/// The controls that fit beside More, in priority order. Place is the
/// first optional control after the tool in hand.
const QUICK: usize = 5;

fn quick_count(room: f32, pitch: f32, more_width: f32) -> usize {
    (((room - more_width) / pitch).floor().max(0.0) as usize).min(QUICK)
}

/// Leave enough room for Find and BSPs when they fit with the controls.
pub(super) fn picker_budget(ui: &Ui, room: f32) -> Option<f32> {
    let spacing = ui.clone_style().item_spacing()[0];
    let needed = button::button_width(ui, "Find placements…")
        + rich::menu_width(ui, "BSPs")
        + rich::menu_width(ui, "More") - spacing
        + QUICK as f32 * (size::TOOL + spacing);
    (room >= needed).then(|| (room - needed + ui.calc_text_size("BSPs")[0]).min(160.0))
}

pub(super) fn draw(
    ui: &Ui,
    app: &mut App,
    viewport: &mut ViewportView,
    actions: &mut Vec<Action>,
    hint: &mut Option<String>,
    right: f32,
    narrow: bool,
) -> Asked {
    let spacing = ui.clone_style().item_spacing()[0];
    let more = rich::menu_width(ui, "More") - spacing;
    let room = right - ui.cursor_screen_pos()[0];
    let count = quick_count(room, size::TOOL + spacing, more);
    let hand = quick_hand(app);
    let other = if hand == Take(WorldTool::Place) { Take(Select) } else { Take(WorldTool::Place) };
    let quick = [hand, other, Camera, Show, Precision];
    let mut asked = Asked::default();

    bar::action_group_spaced(ui, spacing, |row| {
        for &route in &quick[..count] {
            row.item(size::TOOL, |ui| {
                if route == Precision {
                    if super::tool_options::button(ui, app, viewport) {
                        *hint = Some("Change nudge steps, snap and ground settings".to_owned());
                    }
                } else if quick_button(ui, app, hint, route) {
                    route.run(app, viewport, actions, &mut asked);
                }
            });
        }
        row.item(more, |ui| {
            let mut show = false;
            let menu = rich::drop_menu(ui, "More", "toolbar-more", "Tools for the level and its picture", Bound::None, || {
                show = !quick[..count].contains(&Show) && show_drag(ui);
                false
            });
            if show {
                Show.run(app, viewport, actions, &mut asked);
            }
            let Some(_more) = menu else { return };
            let rows = more_rows(app, viewport, narrow, &quick[..count]);
            if let Some(route) = rich::rich_rows(ui, &rows, false)
                && matches!(route.run(app, viewport, actions, &mut asked), Keyed::List)
            {
                popup_anchor::open_popup_below(ui, "##more-options");
            }
            let _style = popup_anchor::style(ui);
            if let Some(_options) = popup_anchor::begin_popup_below(ui, "##more-options") {
                super::tool_options::controls(ui, app, viewport);
            }
        });
    });
    asked
}

fn quick_button(ui: &Ui, app: &App, hint: &mut Option<String>, route: Route) -> bool {
    let (id, icon, name, does) = match route {
        Take(Select) => ("#area-objects", Icon::Select, "Select", "Pick placements in the level"),
        Take(Move) => ("#toolbar-transform-0", Icon::Move, "Move", "Drag the selection along an axis"),
        Take(Rotate) => ("#toolbar-transform-1", Icon::Rotate, "Rotate", "Turn the selection about an axis"),
        Take(Scale) => ("#toolbar-transform-2", Icon::Scale, "Scale", "Change the size of the selection"),
        Take(WorldTool::Place) => ("#viewport-place", Icon::Crate, "Place", "Open the World pieces and placement controls"),
        Take(Geometry) => ("#area-geometry", Icon::Mesh, "Geometry", "Edit the geometry of the level"),
        Take(Path) => ("#path-tool", Icon::Path, "Path", "Repeat pieces along a curve"),
        Take(Volume) => ("Draw trigger volume", Icon::Volume, "Trigger volume", "Drag on the level to draw a trigger box"),
        Camera => ("#Camera mode", Icon::Camera, "Camera", "Open Perspective for framing, fly speed and lens"),
        Show => ("#viewport-show", Icon::Show, "Show", "Open the World controls for layers and markers"),
        _ => return false,
    };
    let off = route.off(app);
    let tool = Tool::new(id, icon, name, does)
        .key(Bound::Shell(route.key()))
        .on(route == Take(app.world_tool()))
        .off(off.as_deref());
    let clicked = tool.show(ui);
    if ui.is_item_hovered() {
        *hint = Some(does.to_owned());
    }
    clicked || (route == Show && show_drag(ui))
}

fn show_drag(ui: &Ui) -> bool {
    crate::ui::interact::dragging_over(ui, |payload| {
        matches!(payload, crate::app::interact::Payload::Placements(_))
    })
}

fn more_rows(app: &App, view: &ViewportView, narrow: bool, quick: &[Route]) -> Vec<MenuRow<Route>> {
    let mut rows = Vec::new();
    if narrow && (app.session.is_open() || app.loaded_halo1().is_some()) {
        rows.push(more_row(app, view, Find));
        if !app.bsp_groups().is_empty() {
            rows.push(more_row(app, view, Bsps));
        }
    }
    if app.loaded_halo1().is_none() {
        if app.session.is_open() {
            rows.push(more_row(app, view, MapText));
        }
        if crate::app::places::here_map(app).is_some() {
            rows.push(more_row(app, view, NewTag));
        }
    }
    for &(title, routes) in GROUPS {
        rows.push(MenuRow::group(title));
        rows.extend(routes.iter().copied().filter(|route| !quick.contains(route)).map(|route| more_row(app, view, route)));
    }
    if !quick.contains(&Precision) {
        rows.push(MenuRow::Rule);
        rows.push(more_row(app, view, Precision));
    }
    rows
}

fn more_row(app: &App, view: &ViewportView, route: Route) -> MenuRow<Route> {
    let item = |id, glyph, name, does| MenuItem::new(route, id, glyph, name, does);
    let row = match route {
        Take(Select) => item("more-objects", icon::POINTER, "Select", "Pick placements in the level"),
        Take(Move) => item("more-move", icon::MOVE, "Move", "Drag the selection along an axis"),
        Take(Rotate) => item("more-rotate", icon::ROTATE, "Rotate", "Turn the selection about an axis"),
        Take(Scale) => item("more-scale", icon::MAXIMIZE, "Scale", "Change the size of the selection"),
        Take(WorldTool::Place) => item("more-place", icon::PLUS, "Place", "Open the World pieces and placement controls"),
        Take(Geometry) => item("more-geometry", icon::BOX, "Geometry", "Edit the geometry of the level"),
        Take(Path) => item("more-path", icon::BOXES, "Path", "Repeat pieces along a curve"),
        Take(Volume) => item("more-volume", icon::BOX, "Trigger volume", "Drag on the level to draw a trigger box"),
        Take(_) => unreachable!("only the tools listed in HANDS have overflow rows"),
        Axes => item("more-axes", icon::BOX, "Local axes", "The handles follow the selected thing").switch(view.local),
        Drop => item("more-ground-snap", icon::MOUNTAIN, "Drop to the ground", "Put the selection on the surface below it"),
        Precision => item("more-options", icon::SLIDERS, "Tool options", "Change nudge steps, snap and ground settings").submenu(),
        Delete => item("more-delete", icon::TRASH, "Delete", "Remove the selection"),
        Duplicate => item("more-duplicate", icon::COPY, "Duplicate", "Copy the selection in place"),
        Blockout => item("more-blockout", icon::PENCIL_RULER, "Block-out", "Lay brushes on a grid").switch(app.blockout.on),
        Brush => item("more-brush", icon::BOX, "Brush shape", "Open the Block-out pane for the next brush"),
        Cut => item("more-cut", icon::DIFF, "Cut brush", "Make new brushes cut holes").switch(app.blockout.new_cut),
        Plan => item("more-plan", icon::MAP_PLUS, "Plan", "Draw regions, paths and points").switch(app.plan.tool.kind.is_some()),
        Forge => item("more-forge", icon::PENCIL_RULER, "Forge", "Edit the level as a map variant").switch(app.forge_mode_on()),
        Camera => item("more-camera", icon::FOCUS, "Camera", "Open Perspective for framing, fly speed and lens"),
        Show => item("more-view", icon::EYE, "Show", "Open the World controls for layers and markers"),
        Inspect => item("more-inspect", icon::EYE, "Inspect", "Pick what is under the pointer").switch(app.pairing.inspect.on),
        BuildGround => item("more-ground", icon::FLAG, "Build AI ground", "Bake where the AI can walk"),
        Find => item("more-find", icon::SEARCH, "Find placements…", "Search placements by name or type"),
        Bsps => item("more-bsps", icon::MAP, "BSPs…", "Switch BSP or pick an area of geometry"),
        MapText => item("add-map-text", icon::SCROLL, "Add map text…", "Click the level to pin a note there"),
        NewTag => item("new-map-tag", icon::PLUS, "New scenario tag…", "Make a tag that lives in this scenario"),
    };
    let row = if let Take(tool) = route { row.current(app.world_tool() == tool) } else { row };
    row.shortcut(shortcuts::text(route.key())).off(route.off(app)).row()
}

/// What each placeable block is, for the viewport Add menu.
pub(super) fn place_explain(kind: scenario_edit::BlockKind) -> &'static str {
    use scenario_edit::BlockKind::*;
    match kind {
        StartingLocations => "Where players appear; set its team after",
        NetgameFlags => "A game type's spot: flag, hill, base or ball",
        NetgameEquipment => "A weapon or item that respawns on a timer",
        Weapons => "A weapon lying in the level from the start",
        Equipment => "A grenade, powerup or other pickup",
        Vehicles => "A vehicle from the level's palette",
        Scenery => "Rocks, trees and props that stay put",
        Machines => "Doors, lifts and other moving devices",
        Crates => "Props that can be knocked around",
        Creatures => "Animals and other living things no squad leads",
        _ => "An entry of this block",
    }
}

/// Whether Studio's own game is playing a round.
pub(crate) fn in_play(app: &App) -> bool {
    !app.pairing.held
        && app.pairing.link.as_deref().and_then(|l| l.own.as_ref()).is_some_and(|own| own.running)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::testing::Temp;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};
    use dear_imgui_rs::Key;

    #[test]
    fn all_scene_tool_shortcuts_have_a_route() {
        for row in shortcuts::TABLE {
            if let shortcuts::Run::Shell(Command::Tool(id)) = row.run {
                assert!(Route::from_id(id).is_some(), "{id} has no route");
                assert!(!shortcuts::flies(row.chord), "{id} would fire while flying");
            }
        }
        assert_eq!(quick_count(59.0, 26.0, 60.0), 0);
        assert_eq!(quick_count(85.0, 26.0, 60.0), 0);
        assert_eq!(quick_count(86.0, 26.0, 60.0), 1);
        assert_eq!(quick_count(500.0, 26.0, 60.0), QUICK);
    }

    fn world(test: impl FnOnce(&mut Headless, &mut App)) {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let data = Temp::new("world-shortcuts");
        let mut app = App::new();
        app.set_data_root(data.0.join("data"));
        app.dispatch(Action::OpenSource(data.map("example")));
        app.dispatch(Action::Select(None));
        let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
        for _ in 0..4 {
            h.frame(&mut app, 1.0 / 60.0).unwrap();
        }
        h.step(&mut app, &Step::Move("win:screen-world".into())).unwrap();
        test(&mut h, &mut app);
    }

    fn shortcut(h: &mut Headless, app: &mut App, modifier: Key, key: Key) {
        h.hold(modifier, true);
        h.step(app, &Step::Key(key, 1)).unwrap();
        h.hold(modifier, false);
        for _ in 0..3 {
            h.frame(app, 1.0 / 60.0).unwrap();
        }
    }

    #[test]
    fn shift_p_takes_place_and_opens_the_pieces_pane() {
        world(|h, app| {
            shortcut(h, app, Key::ModShift, Key::P);
            assert_eq!(app.world_tool(), WorldTool::Place);
            assert!(h.scene.find("pane-world-library>##library-pieces-find").is_ok());
        });
    }

    #[test]
    fn option_c_opens_world_perspective() {
        world(|h, app| {
            shortcut(h, app, Key::ModAlt, Key::C);
            assert!(h.scene.find("###menu-view-all").is_ok());
            assert_eq!(app.world_tool(), Select);
        });
    }

    #[test]
    fn option_v_opens_show_and_its_names_control_changes_the_layers() {
        world(|h, app| {
            let before = app.layers.all_labels;
            shortcut(h, app, Key::ModAlt, Key::V);
            assert!(h.scene.find("###menu-show-names").is_ok());
            h.step(app, &Step::Click("###menu-show-names".into(), Button::Left)).unwrap();
            assert_ne!(app.layers.all_labels, before);
        });
    }
}
