//! Route viewport commands to the World tools and the precision menu.

use dear_imgui_rs::Ui;

use crate::app::panes::Place;
#[cfg(test)]
use crate::app::shortcuts::{self, Command};
use crate::app::world_tool::WorldTool;
use crate::app::{Action, App};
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

    fn off(self, app: &mut App) -> Option<String> {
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
            Bsps if app.scenario_bsps().len() <= 1 => Some("This level has no BSPs to pick"),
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
            // Level > Forge opens it; the key puts it away again as well.
            Forge => actions.push(if app.forge_mode_on() { Action::LeaveForge } else { Action::OpenForge }),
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
            Inspect => {
                let tool = if app.pairing.inspect.on { Select } else { WorldTool::Inspect };
                take(app, view, tool);
            }
            Find => asked.find = true,
            Bsps => app.areas.rendered.open_menu = Some(true),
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
