//! Structures moved by hand, over the invented level and a tower no disc has.
use scenario_edit::{BlockKind, Command, Value};
use starter_map::placed::{HandFace, Plane, Share, Wear, load_waiting};
use structure_pack::joining::Surface;

use super::super::Action;
use super::super::shell_tests::{Temp, level_app};
use super::edges::Joining;
use super::*;

const PLACED: &str = "format = 1\n\n[[placed]]\nid = 1\nkey = \"tower\"\nat = [10.0, 2.0, 0.5]\nturn = 90.0\n\n\
    [[structure]]\nkey = \"tower\"\nname = \"Tower\"\nlevel = \"invented\"\nstyle = \"human\"\nkind = \"tower\"\n\
    ground = 0.0\ncut = [{ rooms = [3] }]\n";

fn tower() -> Shape {
    let [a, b, c, d] = [[1.0, -1.0, 0.0], [1.0, 1.0, 0.0], [1.0, 1.0, 3.0], [1.0, -1.0, 3.0]];
    let faces = vec![[a, b, c], [a, c, d]];
    let bounds = Bounds { min: [-1.0, -1.0, 0.0], max: [1.0, 1.0, 3.0] };
    Shape { bounds, faces: Arc::new(faces.clone()), large: faces, edges: vec![[a, b]], ..Sketch::new(Vec::new()).into() }
}

/// What a frame does but the build, which comes by the clock.
fn look(app: &mut App) {
    app.follow_structures();
    app.read_shapes();
    app.show_structures();
}

/// The map `yard`, which New map made, open with a tower in it.
fn yard(name: &str) -> (Temp, App) {
    let t = Temp::new(name);
    let mut app = level_app(&t.0);
    app.set_data_root(t.0.join("data"));
    let dir = app.structure_package_dir("yard").unwrap();
    let sources = dir.join("sources/yard");
    std::fs::create_dir_all(&sources).unwrap();
    std::fs::write(dir.join("report.json"), r#"{"kind":"multiplayer"}"#).unwrap();
    std::fs::write(sources.join("placed.toml"), PLACED).unwrap();
    app.open_package_for_test("yard");
    app.standing.shapes.insert("tower".into(), Reading::There(Some(Arc::new(tower()))));
    look(&mut app);
    (t, app)
}

fn at(app: &App, id: u32) -> Option<Vec3> {
    app.session.stood().iter().find(|s| s.id == id).map(|s| s.position)
}

fn waiting(app: &App) -> Option<Placements> {
    load_waiting(&app.structure_package_dir("yard").unwrap(), "yard").unwrap()
}

/// Drags the selected one with the gizmo, in two steps.
fn drag(app: &mut App, to: Vec3, yaw: f32) {
    app.session.gesture_set([1.0, 1.0, 1.0], [yaw, 0.0, 0.0]).unwrap();
    app.session.gesture_set(to, [yaw, 0.0, 0.0]).unwrap();
    app.dispatch(Action::EndGesture);
}

fn flag(x: f32) -> Command {
    Command::set(BlockKind::NetgameFlags, 0, "position", Value::Vec3([x, 3.0, 3.0]))
}

fn flag_x(app: &App) -> f32 {
    let scenario = app.session.scenario().unwrap();
    scenario.get(BlockKind::NetgameFlags, 0, "position").unwrap().as_vec3().unwrap()[0]
}

#[test]
fn a_map_opens_with_its_structures_where_it_was_built_with_them() {
    let (_t, mut app) = yard("standing-open");
    let s = app.session.stood()[0].clone();
    assert_eq!((s.id, s.name.as_str(), s.position), (1, "Tower", [10.0, 2.0, 0.5]));
    assert!((s.yaw - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    assert!(app.standing.is_built(&s) && app.standing.left(app.session.stood()).is_empty());
    assert_eq!(app.stage(), Stage::Built);
    assert!(!app.structures_ask() && waiting(&app).is_none());

    app.open_package_for_test("someone-elses");
    look(&mut app);
    assert!(app.session.stood().is_empty(), "New map did not make that one");
    assert_eq!(app.stage(), Stage::Built);
    app.run_stand(StandAction::Remove(1));
    assert!(waiting(&app).is_none(), "nor is anything written");
}

#[test]
fn a_drag_of_the_gizmo_is_one_step_and_waits_in_the_maps_own_folder() {
    let (_t, mut app) = yard("standing-drag");
    app.dispatch(Action::SelectStructure(Some(1)));
    assert_eq!(app.session.selected_stood().map(|s| s.id), Some(1));
    let yaw = app.session.stood()[0].yaw;
    app.dispatch(Action::EndGesture);
    assert_eq!(app.structures_newest(), None, "a press that moves nothing is no step");

    drag(&mut app, [4.0, 5.0, 0.5], yaw);
    assert_eq!(at(&app, 1), Some([4.0, 5.0, 0.5]));
    assert_eq!(app.standing.steps.len(), 1);
    assert!(app.standing.steps[0].label.starts_with("move Tower"));
    assert_eq!(waiting(&app).unwrap().placed[0].at, [4.0, 5.0, 0.5]);
    assert_ne!(app.stage(), Stage::Built);
    assert!(!app.standing.is_built(&app.session.stood()[0]));
    let left = app.standing.left(app.session.stood());
    assert_eq!(left.iter().map(|s| s.position).collect::<Vec<_>>(), [[10.0, 2.0, 0.5]], "the map still has it there");

    app.dispatch(Action::Undo);
    assert_eq!(at(&app, 1), Some([10.0, 2.0, 0.5]));
    assert_eq!(app.stage(), Stage::Built, "back where it was built, there is nothing to do");
    assert!(waiting(&app).is_none(), "nor to keep");
    app.dispatch(Action::Redo);
    assert_eq!(at(&app, 1), Some([4.0, 5.0, 0.5]));
    assert_eq!(app.session.selected_stood().map(|s| s.id), Some(1), "it stays selected");
}

#[test]
fn a_turn_is_kept_in_degrees_once_round() {
    let (_t, mut app) = yard("standing-turn");
    app.dispatch(Action::SelectStructure(Some(1)));
    drag(&mut app, [10.0, 2.0, 0.5], -std::f32::consts::FRAC_PI_2);
    assert_eq!(app.standing.now.placed[0].turn, 270.0);
    assert!(app.standing.steps[0].label.starts_with("turn"));
    assert_eq!([whole_turn(360.0), whole_turn(-0.0001), whole_turn(450.0)], [0.0, 0.0, 90.0]);
}

#[test]
fn a_number_held_in_the_pane_is_one_step_until_it_is_let_go() {
    let (_t, mut app) = yard("standing-pane");
    for x in [11.0, 12.0, 13.0] {
        app.dispatch(Action::Stand(StandAction::Drag { id: 1, at: [x, 2.0, 0.5], turn: 90.0 }));
        assert_eq!(at(&app, 1), Some([x, 2.0, 0.5]), "the picture follows");
    }
    assert!(app.structure_dragged() && app.standing.steps.len() == 1);
    app.dispatch(Action::Stand(StandAction::Release));
    assert!(!app.structure_dragged());
    assert_eq!(waiting(&app).unwrap().placed[0].at[0], 13.0);
    app.dispatch(Action::Stand(StandAction::Drag { id: 1, at: [14.0, 2.0, 0.5], turn: 90.0 }));
    app.dispatch(Action::Stand(StandAction::Release));
    app.dispatch(Action::Undo);
    assert_eq!(at(&app, 1), Some([13.0, 2.0, 0.5]));
    app.dispatch(Action::Undo);
    assert_eq!(at(&app, 1), Some([10.0, 2.0, 0.5]));
    app.dispatch(Action::Stand(StandAction::Drag { id: 1, at: [f32::NAN, 0.0, 0.0], turn: 0.0 }));
    assert_eq!(at(&app, 1), Some([10.0, 2.0, 0.5]), "no place at all");
}

#[test]
fn it_is_undone_in_the_order_the_map_was_changed_in() {
    let (_t, mut app) = yard("standing-order");
    let was = flag_x(&app);
    app.session.apply(flag(10.0)).unwrap();
    app.run_stand(StandAction::Remove(1));
    app.session.apply(flag(20.0)).unwrap();
    let now = |app: &App| (flag_x(app), app.session.stood().len());
    assert_eq!(now(&app), (20.0, 0));
    for want in [(10.0, 0), (10.0, 1), (was, 1)] {
        app.dispatch(Action::Undo);
        assert_eq!(now(&app), want);
    }
    for want in [(10.0, 1), (10.0, 0), (20.0, 0)] {
        app.dispatch(Action::Redo);
        assert_eq!(now(&app), want);
    }
}

#[test]
fn delete_and_duplicate_are_the_keys_of_every_other_thing() {
    let (_t, mut app) = yard("standing-keys");
    app.dispatch(Action::SelectStructure(Some(1)));
    app.dispatch(Action::Duplicate);
    assert_eq!(app.session.selected_stood().map(|s| s.id), Some(2), "the other one is selected");
    let [x, y, z] = at(&app, 2).unwrap();
    // Its width to the side of its front, which faces +y.
    assert!((x - 8.0).abs() < 1e-3 && (y - 2.0).abs() < 1e-3 && z == 0.5, "{:?}", [x, y, z]);
    app.dispatch(Action::Delete);
    assert_eq!(app.session.stood().iter().map(|s| s.id).collect::<Vec<_>>(), [1]);
    assert!(app.session.selected_stood().is_none());
    assert_eq!(app.standing.steps.len(), 2);
    app.dispatch(Action::SelectStructure(Some(1)));
    app.dispatch(Action::Delete);
    assert!(waiting(&app).unwrap().placed.is_empty(), "a map can wait for none");
}

#[test]
fn a_map_with_edits_asks_to_be_saved_and_is_built_no_sooner() {
    let (_t, mut app) = yard("standing-ask");
    app.session.apply(flag(10.0)).unwrap();
    assert!(!app.structures_ask(), "no structure waits");
    app.run_stand(StandAction::Drag { id: 1, at: [0.0; 3], turn: 0.0 });
    assert!(!app.structures_ask(), "not while it is dragged");
    app.run_stand(StandAction::Release);
    assert_eq!(app.stage(), Stage::Unsaved);
    assert!(app.structures_ask());
    app.standing.changed = None;
    app.build_structures();
    assert!(app.new_map_running().is_none() && app.standing.failed.is_none());
    app.structures_put_away();
    assert!(!app.structures_ask() && app.stage() == Stage::Unsaved);
    app.run_stand(StandAction::Duplicate(1));
    assert!(app.structures_ask(), "it asks again for the next one");
}

#[test]
fn a_build_is_written_only_while_the_map_is_as_it_was_asked_for() {
    let (_t, mut app) = yard("standing-wanted");
    app.run_stand(StandAction::Remove(1));
    let asked = app.standing.now.clone();
    assert_eq!(app.structures_wanted("yard", &asked, true), Some(true));
    assert_eq!(app.structures_wanted("elsewhere", &asked, true), Some(true), "a map that is not open loses nothing");
    app.session.apply(flag(10.0)).unwrap();
    assert_eq!(app.structures_wanted("yard", &asked, true), Some(false), "opening it would lose the edit");
    app.dispatch(Action::Undo);
    app.dispatch(Action::Undo);
    assert_eq!(app.structures_wanted("yard", &asked, true), Some(false), "it stands there again");
    app.run_stand(StandAction::Drag { id: 1, at: [0.0; 3], turn: 0.0 });
    assert_eq!(app.structures_wanted("yard", &asked, false), None, "that is known once it is let go");
}

#[test]
fn what_is_built_waits_no_longer_and_the_map_is_seen_from_where_it_was() {
    let (_t, mut app) = yard("standing-built");
    app.dispatch(Action::SelectStructure(Some(1)));
    let yaw = app.session.stood()[0].yaw;
    drag(&mut app, [4.0, 5.0, 0.5], yaw);
    let asked = app.standing.now.clone();
    let mut camera = *app.session.camera();
    camera.target = [3.0, 4.0, 5.0];
    *app.session.camera_mut() = camera;
    assert!(app.structures_built("yard", &asked, 21.0));
    assert_eq!(app.structures_took(), Some(21.0));
    assert!(waiting(&app).is_none());
    // The map opens anew.
    let dir = app.structure_package_dir("yard").unwrap();
    std::fs::write(dir.join("sources/yard/placed.toml"), asked.to_toml()).unwrap();
    app.dispatch(Action::Select(None));
    *app.session.camera_mut() = Camera { target: [0.0; 3], ..camera };
    app.standing.seen = None;
    look(&mut app);
    assert_eq!(app.stage(), Stage::Built);
    assert_eq!(app.session.camera().target, [3.0, 4.0, 5.0]);
    assert_eq!(app.session.selected_stood().map(|s| s.id), Some(1));
    app.dispatch(Action::Undo);
    assert_eq!(at(&app, 1), Some([10.0, 2.0, 0.5]), "the step before it can still be undone");
}

/// A call can put the camera somewhere before the first frame of the map that
/// was built.
#[test]
fn a_camera_put_in_the_map_that_was_built_is_not_taken_back() {
    let (_t, mut app) = yard("standing-looked");
    app.dispatch(Action::SelectStructure(Some(1)));
    let asked = app.standing.now.clone();
    assert!(app.structures_built("yard", &asked, 21.0));
    app.dispatch(Action::Select(None));
    app.session.camera_mut().target = [6.0, 7.0, 8.0];
    app.keep_level_camera();
    app.standing.seen = None;
    look(&mut app);
    assert_eq!(app.session.camera().target, [6.0, 7.0, 8.0]);
    assert_eq!(app.session.selected_stood().map(|s| s.id), Some(1), "it is still picked");
}

#[test]
fn what_waits_is_there_when_the_map_is_opened_again() {
    let (_t, mut app) = yard("standing-again");
    app.run_stand(StandAction::Drag { id: 1, at: [1.0, 2.0, 3.0], turn: 15.0 });
    app.run_stand(StandAction::Release);
    app.open_package_for_test("someone-elses");
    look(&mut app);
    app.open_package_for_test("yard");
    look(&mut app);
    assert_eq!(at(&app, 1), Some([1.0, 2.0, 3.0]));
    assert_ne!(app.stage(), Stage::Built);
    assert_eq!(app.structures_newest(), None, "the steps were of the map that was closed");
}

#[test]
fn what_another_tool_built_in_stays_in_every_step() {
    let (_t, mut app) = yard("standing-rocks");
    app.run_stand(StandAction::Drag { id: 1, at: [1.0, 2.0, 3.0], turn: 15.0 });
    app.run_stand(StandAction::Release);
    let mut built = app.standing.built.clone();
    let rock = built.add_as(&built.clone(), 1, Stand { at: [30.0, 0.0, 0.0], turn: 0.0 }).unwrap();
    app.standing.take_in(&built);
    assert_eq!(app.standing.now.placed.len(), 2);
    app.standing.built = built;
    app.dispatch(Action::Undo);
    assert_eq!(app.standing.get(1).unwrap().at, [10.0, 2.0, 0.5]);
    assert_eq!(app.standing.get(rock).unwrap().at, [30.0, 0.0, 0.0]);
    assert_eq!(app.stage(), Stage::Built);
}

#[test]
fn a_building_of_the_players_own_stands_beside_the_packs() {
    let (_t, mut app) = yard("standing-building");
    let temple = Building { key: "temple-1".into(), name: "Temple".into(), file: "temple.building.yaml".into() };
    let mut with = app.standing.now.clone();
    let id = with.add_building(&temple, Stand { at: [0.0; 3], turn: 0.0 }, None).unwrap();
    app.set_structures(with.clone()).unwrap();
    let s = app.session.stood().iter().find(|s| s.id == id).unwrap();
    assert_eq!((s.name.as_str(), s.bounds.is_empty()), ("Temple", true), "its shape is not on this machine");
    assert_eq!(app.standing.building(id).map(|b| b.file.as_str()), Some("temple.building.yaml"));
    app.run_stand(StandAction::Duplicate(id));
    assert_eq!(app.standing.now.placed.len(), 3);
    app.dispatch(Action::Undo);
    app.standing.built = with;
    app.structures_changed();
    assert_eq!(app.stage(), Stage::Built, "a map built with it is not built for it again");
}

/// The ground under a map of the player's own building, which has a floor of
/// its own four units square.
fn on_ground(app: &mut App) -> (Placements, u32) {
    use structure_pack::{Packed, pack};
    let recipe = serde_json::json!({
        "key": "temple-1", "name": "Temple", "level": "invented", "style": "human", "kind": "tower",
        "ground": 0.0, "cut": [{"rooms": [3]}],
    });
    let summary = pack::Summary {
        recipe: serde_json::from_value(recipe).unwrap(),
        from: "Invented".into(),
        size: [4.0, 4.0, 3.0],
        triangles: 0,
        objects: 0,
        holes_closed: 0,
        holes_left: 0,
        joints: 0,
        rims: 1,
        solid_faces: 0,
        ladders: 0,
        open: 0.0,
        open_objects: 0,
        things: Vec::new(),
        parted: 0,
        missing: Vec::new(),
    };
    let temple = Packed {
        summary,
        materials: Vec::new(),
        faces: Vec::new(),
        openings: Vec::new(),
        collision: Default::default(),
        things: Vec::new(),
        rims: vec![vec![[-2.0, -2.0, 0.0], [2.0, -2.0, 0.0], [2.0, 2.0, 0.0], [-2.0, 2.0, 0.0]]],
        joints: Vec::new(),
    };
    starter_map::placed::keep_building(&app.data_root(), &temple).unwrap();
    let ground = ground_edit::Recipe { at: [-1, -1], blocks: [2, 2], z: 0.0, steps: Vec::new(), pools: Vec::new() };
    app.desk_mut().terrain_lay(ground).unwrap();
    while app.terrain.opening().is_some() {
        app.desk_mut().terrain_tick();
    }
    let was = app.standing.now.clone();
    let mut with = was.clone();
    let building = Building { key: "temple-1".into(), name: "Temple".into(), file: "temple.building.yaml".into() };
    let id = with.add_building(&building, Stand { at: [-10.0, -10.0, 0.0], turn: 0.0 }, None).unwrap();
    assert!(app.buildings_moved(&was, &with), "it is met where it is put back");
    app.standing.built = with.clone();
    app.set_structures(with.clone()).unwrap();
    (with, id)
}

/// Where the middle of each join of the ground is.
fn joins(app: &App) -> Vec<[f32; 2]> {
    let middle = |j: &ground_edit::Join| [0, 1].map(|k| (j.outline.iter().map(|p| p[k]).sum::<f32>() / j.outline.len() as f32).round());
    app.terrain.sheet().unwrap().ground().joins().iter().map(middle).collect()
}

#[test]
fn the_ground_goes_with_a_building_and_comes_back_when_the_build_does_not_start() {
    let (_t, mut app) = yard("standing-ground");
    let (with, id) = on_ground(&mut app);
    assert_eq!(joins(&app), [[-10.0, -10.0]]);
    app.run_stand(StandAction::Drag { id, at: [12.0, 8.0, 0.0], turn: 0.0 });
    app.run_stand(StandAction::Release);
    assert_eq!(joins(&app), [[-10.0, -10.0]], "not before the build");

    app.source = None;
    let to = app.standing.now.clone();
    assert!(app.build_standing("yard", Kind::Multiplayer, to.clone()).is_err());
    assert_eq!(joins(&app), [[-10.0, -10.0]]);
    assert!(app.standing.ground.is_none());

    // A build that ran and was not written.
    assert!(app.buildings_moved(&with, &to));
    assert_eq!(joins(&app), [[12.0, 8.0]]);
    let rev = app.terrain.sheet().map(|s| s.rev());
    app.standing.ground = Some(Ground { from: with.clone(), to: to.clone(), rev });
    app.ground_put_back();
    assert_eq!(joins(&app), [[-10.0, -10.0]]);
    // And one during which the ground was worked on as well.
    assert!(app.buildings_moved(&with, &to));
    app.standing.ground = Some(Ground { from: with, to, rev });
    app.ground_put_back();
    assert_eq!(joins(&app), [[-10.0, -10.0]]);
}

#[test]
fn the_ground_lets_go_of_a_building_that_is_deleted_and_meets_it_again() {
    let (_t, mut app) = yard("standing-ground-undo");
    let (with, id) = on_ground(&mut app);
    app.run_stand(StandAction::Remove(id));
    let without = app.standing.now.clone();
    assert!(app.buildings_moved(&with, &without));
    assert!(joins(&app).is_empty());
    app.dispatch(Action::Undo);
    let again = app.standing.now.clone();
    assert!(app.buildings_moved(&without, &again));
    assert_eq!(joins(&app), [[-10.0, -10.0]]);
    assert!(!app.buildings_moved(&again, &again));
}

#[test]
fn a_build_waits_while_the_ground_opens() {
    let (_t, mut app) = yard("standing-ground-opens");
    let (_, id) = on_ground(&mut app);
    *app.terrain = Default::default();
    app.run_stand(StandAction::Drag { id, at: [12.0, 8.0, 0.0], turn: 0.0 });
    app.run_stand(StandAction::Release);
    let (from, to) = (app.standing.built.clone(), app.standing.now.clone());
    assert!(app.buildings_wait(&from, &to).is_some());
    assert!(app.buildings_wait(&from, &from).is_none(), "only for a building that moves");
    app.open_ground_for(&to);
    assert!(app.buildings_wait(&from, &to).is_none());
    assert_eq!(joins(&app), [[-10.0, -10.0]]);
}

#[test]
fn what_the_building_tool_changed_is_not_brought_back() {
    let (_t, mut app) = yard("standing-tool");
    let temple = |key: &str| Building { key: key.into(), name: "Temple".into(), file: "temple.building.yaml".into() };
    let at = |x: f32| Stand { at: [x, 0.0, 0.0], turn: 0.0 };
    // A copy that is not built yet has the number the tool gives its own.
    app.run_stand(StandAction::Duplicate(1));
    let mut built = app.standing.built.clone();
    let id = built.add_building(&temple("temple-1"), at(30.0), None).unwrap();
    assert_eq!(id, 2);
    assert!(app.standing.take_in(&built));
    assert_eq!(app.standing.now.placed.len(), 3);
    assert_eq!(app.standing.get(2).unwrap().key, "temple-1");
    assert_eq!(app.standing.get(3).unwrap().key, "tower");
    app.standing.built = built.clone();

    // Another takes its place, then Undo in the tool takes it away.
    let before = built.clone();
    built.add_building(&temple("temple-2"), at(40.0), Some(id)).unwrap();
    assert!(app.standing.take_in(&built));
    app.standing.built = built;
    assert_eq!((app.standing.get(2).unwrap().key.as_str(), app.standing.now.placed.len()), ("temple-2", 3));
    let mut none = before;
    none.remove(id).unwrap();
    assert!(app.standing.take_in(&none));
    app.standing.built = none.clone();
    assert!(app.standing.get(2).is_none() && app.standing.get(3).is_some());
    app.dispatch(Action::Undo);
    assert!(app.standing.now.stands_as(&none), "nor does Undo of the copy bring it back");
    assert!(!app.standing.take_in(&none));
}

#[test]
fn a_build_that_failed_says_why_and_waits_for_a_change_or_the_button() {
    let (_t, mut app) = yard("standing-failed");
    app.run_stand(StandAction::Remove(1));
    app.structures_failed("yard", "the disc is gone".into());
    assert_eq!(app.stage().words(), "The map was not built: the disc is gone");
    app.standing.changed = None;
    app.build_structures();
    assert!(app.new_map_running().is_none());
    app.run_stand(StandAction::Retry);
    assert!(!matches!(app.stage(), Stage::Failed(_)));
    app.structures_failed("yard", "the disc is gone".into());
    app.dispatch(Action::Undo);
    assert_eq!(app.stage(), Stage::Built);
}

const ACROSS: Plane = Plane { at: [10.0, 0.0, 0.0], normal: [1.0, 0.0, 0.0] };

/// The least and the most x, y and z of what is shown of number `id`, in the
/// map.
fn reach(app: &App, id: u32) -> [Vec3; 2] {
    let s = app.session.stood().iter().find(|s| s.id == id).unwrap();
    let points: Vec<Vec3> = s.faces.iter().flatten().map(|p| s.point(*p)).collect();
    [f32::min, f32::max].map(|most| std::array::from_fn(|k| points.iter().map(|p| p[k]).reduce(most).unwrap()))
}

fn close(a: Vec3, b: Vec3) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)
}

#[test]
fn a_slice_makes_two_things_that_stand_where_the_one_stood_in_one_step() {
    let (_t, mut app) = yard("standing-slice");
    let [low, high] = reach(&app, 1);
    let sliced = app.slice_structures(&[1], &ACROSS, true).unwrap();
    assert_eq!((sliced.parts.as_slice(), sliced.missed.as_slice()), ([[1, 2]].as_slice(), [].as_slice()));
    assert_eq!(app.standing.steps.len(), 1);
    let ([front, _], [_, back]) = (reach(&app, 1), reach(&app, 2));
    assert!((front[0] - 10.0).abs() < 1e-3 && (back[0] - 10.0).abs() < 1e-3, "both end at the plane");
    assert!(close(reach(&app, 1)[1], high) && close(reach(&app, 2)[0], low), "and nothing moved");
    assert_eq!(app.session.selected_stood().map(|s| s.id), Some(1));
    let kept = waiting(&app).unwrap();
    assert_eq!(kept.placed.iter().map(|p| p.cuts.len()).collect::<Vec<_>>(), [1, 1], "the map keeps the cuts");
    assert_ne!(app.stage(), Stage::Built);

    app.dispatch(Action::Undo);
    assert_eq!(app.session.stood().len(), 1);
    assert_eq!(reach(&app, 1), [low, high]);
    assert_eq!(app.stage(), Stage::Built, "the map has it whole");
    app.dispatch(Action::Redo);
    assert_eq!(app.session.stood().len(), 2);
}

#[test]
fn a_part_is_moved_sliced_again_and_deleted_like_any_other_thing() {
    let (_t, mut app) = yard("standing-part");
    app.slice_structures(&[1], &ACROSS, true).unwrap();
    let was = reach(&app, 1);
    let [x, y, z] = at(&app, 2).unwrap();
    app.run_stand(StandAction::Drag { id: 2, at: [x - 20.0, y, z], turn: 90.0 });
    app.run_stand(StandAction::Release);
    let moved = reach(&app, 2);
    assert!((moved[1][0] + 10.0).abs() < 1e-3, "{moved:?}");
    assert_eq!(reach(&app, 1), was, "the other part stays");

    let level = Plane { at: [0.0, 0.0, 2.0], normal: [0.0, 0.0, 1.0] };
    let sliced = app.slice_structures(&[1, 2], &level, true).unwrap();
    assert_eq!(sliced.parts, [[1, 3], [2, 4]]);
    assert_eq!(app.standing.steps.len(), 3, "both in one step");
    for (id, low, high) in [(1, 2.0, 3.5), (2, 2.0, 3.5), (3, 0.5, 2.0), (4, 0.5, 2.0)] {
        let [from, to] = reach(&app, id);
        assert!((from[2] - low).abs() < 1e-3 && (to[2] - high).abs() < 1e-3, "{id}: {from:?} {to:?}");
    }
    app.run_stand(StandAction::Remove(3));
    assert_eq!(app.session.stood().iter().map(|s| s.id).collect::<Vec<_>>(), [1, 2, 4], "nothing else goes with it");
}

#[test]
fn a_plane_that_meets_nothing_is_no_step() {
    let (_t, mut app) = yard("standing-miss");
    let beside = Plane { at: [50.0, 0.0, 0.0], ..ACROSS };
    assert!(app.slice_structures(&[1], &beside, true).unwrap_err().contains("does not go through"));
    let none = Plane { normal: [0.0; 3], ..ACROSS };
    assert!(app.slice_structures(&[1], &none, true).is_err());
    assert!(app.slice_structures(&[], &ACROSS, true).unwrap_err().contains("Select"));
    assert!(app.slice_structures(&[9], &ACROSS, true).unwrap_err().contains("no structure 9"));
    assert!(app.standing.steps.is_empty() && app.stage() == Stage::Built);

    app.run_stand(StandAction::Drag { id: 1, at: [50.0, 0.0, 0.5], turn: 90.0 });
    app.run_stand(StandAction::Release);
    app.run_stand(StandAction::Duplicate(1));
    let sliced = app.slice_structures(&[1, 2], &beside, true).unwrap();
    assert_eq!((sliced.parts, sliced.missed), (vec![[1, 3]], vec![2]), "one it does not meet stays as it is");
}

/// The tower is two triangles, and an upright cut through its middle crosses
/// both.
#[test]
fn a_face_the_cut_crosses_is_counted_on_both_sides() {
    let (_t, app) = yard("standing-sides");
    assert_eq!(app.slice_sides(1, &ACROSS), Some([2, 2]));
    let beside = Plane { at: [50.0, 0.0, 0.0], ..ACROSS };
    assert_eq!(app.slice_sides(1, &beside), Some([0, 2]));
    assert_eq!(app.slice_sides(9, &ACROSS), None);
}

#[test]
fn what_is_more_than_a_map_can_hold_stops_the_build_and_nothing_else() {
    use starter_map::takes::{Limit, Takes};
    let (_t, mut app) = yard("standing-over");
    app.slice_structures(&[1], &ACROSS, true).unwrap();
    let faces = Limit { key: "solid_faces", what: "Solid faces", value: 40_000, max: 32_767 };
    let takes = Takes { triangles: 90_000, limits: vec![faces] };
    app.standing.count = Some(count::Count::known(app.standing.now.clone(), app.session.world_rev(), takes));
    let Stage::TooMuch(over) = app.stage() else { panic!("{:?}", app.stage()) };
    assert!(over.contains("40,000") && over.contains("7,233") && over.contains("32,767"), "{over}");
    assert!(app.stage().words().starts_with("It is not built until it fits"));
    app.standing.changed = None;
    app.build_structures();
    assert!(app.new_map_running().is_none() && app.standing.failed.is_none());

    let level = Plane { at: [0.0, 0.0, 2.0], normal: [0.0, 0.0, 1.0] };
    app.slice_structures(&[1], &level, true).unwrap();
    app.run_stand(StandAction::Drag { id: 2, at: [0.0; 3], turn: 0.0 });
    app.run_stand(StandAction::Release);
    assert_eq!(at(&app, 2), Some([0.0; 3]));
    assert!(!matches!(app.stage(), Stage::TooMuch(_)), "what stands there now is counted anew");
}

#[test]
fn the_words_of_a_build_say_how_long_it_has_run() {
    let once = Stage::Building { secs: 12.4, again: false };
    assert_eq!(once.words(), "Building the map again, 12 s");
    assert!(Stage::Building { secs: 1.0, again: true }.words().contains("once more"));
}

#[test]
fn another_map_of_the_name_has_none_of_the_structures() {
    let (_t, mut app) = yard("standing-replaced");
    let placed = app.structure_package_dir("yard").unwrap().join("sources/yard/placed.toml");
    std::fs::remove_file(placed).unwrap();
    app.standing.forget("someone-elses");
    look(&mut app);
    assert_eq!(app.session.stood().len(), 1, "that is another's");
    app.standing.forget("yard");
    look(&mut app);
    assert!(app.session.stood().is_empty());
    assert_eq!(app.stage(), Stage::Built, "nothing waits to be built");
}

#[test]
fn a_mirror_of_the_ground_stands_the_tower_on_the_other_half_and_leaves_its_things_to_it() {
    use crate::app::terrain::{Along, Count};
    let (_t, mut app) = yard("standing-mirror");
    app.dispatch(Action::SetAllowGrowth(true));
    let ground = ground_edit::Recipe { at: [-1, -1], blocks: [2, 2], z: 0.0, steps: Vec::new(), pools: Vec::new() };
    app.desk_mut().terrain_lay(ground).unwrap();
    while app.terrain.opening().is_some() {
        app.desk_mut().terrain_tick();
    }
    // The weapon at 10 is one the tower brought.
    let at = [10.0, 5.0, 0.05];
    app.session.apply(Command::set(BlockKind::Weapons, 1, "position", Value::Vec3(at))).unwrap();
    let brought = structure_pack::placed::Brought { kind: structure_pack::ThingKind::Crate, index: 0, at };
    app.standing.built.placed[0].things.push(brought);
    app.terrain_along();

    let line = ground_edit::Mirror { line: [[0.0, 20.0], [0.0, -20.0]], symmetry: ground_edit::Symmetry::Mirror, seam: 0.0 };
    let along = Along { swap: true, volumes: false, squads: false };
    app.desk_mut().terrain_do_halves("Mirror", vec![ground_edit::Op::Mirror(line)], along).unwrap();
    let went = app.terrain_along();
    assert_eq!((went.buildings, went.stays), (Count { copied: 1, taken: 0 }, Vec::<String>::new()));
    let two = app.session.stood().iter().map(|s| (s.position, s.yaw.to_degrees().round())).collect::<Vec<_>>();
    assert_eq!(two, [([10.0, 2.0, 0.5], 90.0), ([-10.0, 2.0, 0.5], 90.0)]);
    let scenario = app.session.scenario().unwrap();
    let weapons = scenario.block(BlockKind::Weapons);
    let there = (0..weapons.len()).filter(|i| scenario.get(BlockKind::Weapons, *i, "position").unwrap().as_vec3().unwrap()[0] < -5.0);
    assert_eq!(there.count(), 0, "the other tower brings its own");

    app.desk_mut().terrain_undo_redo(true);
    app.terrain_along();
    assert_eq!(app.session.stood().len(), 1);
    app.desk_mut().terrain_undo_redo(false);
    app.terrain_along();
    assert_eq!(app.session.stood().len(), 2);
}

/// All six sides of a hall 10 by 4 and 4 high, on the ground at `x`, 20.
pub(crate) fn hall(x: f32) -> Vec<HandFace> {
    let wear = Wear { shader: r"shaders\human\stone_wall".into(), kind: building_kit::MaterialKind::Metal, picture: None, cut_out: false, own: false };
    let corner = |n: usize| [x + if n & 1 == 0 { -5.0 } else { 5.0 }, 20.0 + if n & 2 == 0 { -2.0 } else { 2.0 }, if n & 4 == 0 { 0.0 } else { 4.0 }];
    let sides = [[0, 4, 6, 2], [1, 3, 7, 5], [0, 1, 5, 4], [2, 6, 7, 3], [0, 2, 3, 1], [4, 5, 7, 6]];
    let face = |[a, b, c]: [usize; 3]| HandFace { wear: wear.clone(), corners: [a, b, c].map(|n| { let [x, y, z] = corner(n); [x, y, z, x, y] }) };
    sides.iter().flat_map(|[a, b, c, d]| [face([*a, *b, *c]), face([*a, *c, *d])]).collect()
}

/// Lets what stands there be read, and shows it.
fn read(app: &mut App) {
    let ids: Vec<u32> = app.standing.now.placed.iter().map(|p| p.id).collect();
    app.shapes_are_read(&ids).unwrap();
    app.show_structures();
}

#[test]
fn what_is_made_by_hand_stands_like_any_other_thing_in_one_step() {
    let (_t, mut app) = yard("standing-hand");
    let id = app.stand_handmade("Hall", &hall(0.0)).unwrap();
    read(&mut app);
    assert_eq!((id, app.standing.steps.len()), (2, 1));
    assert_eq!(app.session.selected_stood().map(|s| (s.id, s.name.clone())), Some((2, "Hall".to_owned())));
    let [low, high] = reach(&app, 2);
    assert!(close(low, [-5.0, 18.0, 0.0]) && close(high, [5.0, 22.0, 4.0]), "it stands where it was made: {low:?} {high:?}");
    let about = app.standing.about(2).unwrap();
    assert_eq!((about.solids > 0, about.triangles, about.level), (true, 12, false));
    app.run_stand(StandAction::Duplicate(2));
    assert_eq!(app.structure_name(3).as_deref(), Ok("Hall 2"));
    app.dispatch(Action::Undo);
    app.dispatch(Action::Undo);
    assert_eq!(app.session.stood().len(), 1);
    assert!(app.stand_handmade("Nothing", &[]).is_err());
}

/// The hall cut across its middle, with the part behind 3.4 away.
fn parted(app: &mut App) {
    app.stand_handmade("Hall", &hall(0.0)).unwrap();
    read(app);
    let across = Plane { at: [0.0; 3], normal: [1.0, 0.0, 0.0] };
    assert_eq!(app.slice_structures(&[2], &across, true).unwrap().parts, [[2, 3]]);
    let [x, y, z] = at(app, 3).unwrap();
    app.run_stand(StandAction::Drag { id: 3, at: [x - 3.4, y, z], turn: 0.0 });
    app.run_stand(StandAction::Release);
    read(app);
    app.pick_structure(Some(2));
    app.follow_openings(2);
}

#[test]
fn an_open_edge_is_bridged_to_the_nearest_part_and_shut_by_it() {
    let (_t, mut app) = yard("standing-bridge");
    parted(&mut app);
    let [one] = app.standing.openings(2).unwrap() else { panic!("{:?}", app.standing.openings(2)) };
    let near = one.near.unwrap();
    assert!((one.size[0] - 4.0).abs() < 0.01 && (one.size[1] - 4.0).abs() < 0.01, "{one:?}");
    assert!(near.id == 3 && (near.apart - 3.4).abs() < 0.01 && near.up.abs() < 0.01, "{near:?}");
    let (line, steps) = (one.line, app.standing.steps.len());

    app.try_join(2, line, false).unwrap();
    let joining = app.standing.joining().unwrap();
    assert_eq!((joining.name(), joining.of.as_str(), joining.faces.len()), ("Bridge", "Hall 2 and Hall", 8));
    assert_eq!((app.session.stood().len(), app.standing.steps.len()), (3, steps), "nothing stands there until it is kept");
    app.dress_join(Surface { size: 2.0, ..Surface::default() }).unwrap();
    app.drop_join();
    assert!(app.standing.joining().is_none() && app.keep_join().is_err());

    app.try_join(2, line, false).unwrap();
    assert_eq!(app.keep_join(), Ok(4));
    read(&mut app);
    assert_eq!(app.standing.steps.len(), steps + 1);
    assert_eq!(app.session.selected_stood().map(|s| s.id), Some(2), "its next edge is asked for");
    app.follow_openings(2);
    assert_eq!(app.standing.openings(2).map(<[_]>::len), Some(0));
    assert!(app.next_join().is_err());
    app.dispatch(Action::Undo);
    app.follow_openings(2);
    assert_eq!(app.standing.openings(2).map(<[_]>::len), Some(1), "one step takes it away");
}

#[test]
fn an_open_edge_with_nothing_near_is_filled() {
    let (_t, mut app) = yard("standing-fill");
    parted(&mut app);
    app.run_stand(StandAction::Remove(3));
    app.pick_structure(Some(2));
    app.follow_openings(2);
    let [one] = app.standing.openings(2).unwrap() else { panic!("{:?}", app.standing.openings(2)) };
    assert_eq!(one.near, None);
    let line = one.line;
    assert!(app.try_join(2, line, false).unwrap_err().contains("fill it"));
    app.next_join().unwrap();
    assert_eq!(app.standing.joining().map(Joining::name), Some("Fill"));
    app.pick_structure(Some(1));
    app.follow_join();
    assert!(app.standing.joining().is_none(), "it is of what is selected");
}

#[test]
fn several_things_are_deleted_and_copied_in_one_step() {
    let (_t, mut app) = yard("standing-several");
    app.run_stand(StandAction::Duplicate(1));
    app.pick_structures(&[1, 2]);
    let ids = |app: &App| app.session.stood().iter().map(|s| s.id).collect::<Vec<_>>();
    app.run_stand(StandAction::DuplicatePicked);
    assert_eq!((ids(&app), app.standing.steps.len()), (vec![1, 2, 3, 4], 2));
    assert_eq!(app.picked_structures().len(), 2, "the new ones are selected");
    app.run_stand(StandAction::RemovePicked);
    assert_eq!((ids(&app), app.standing.steps.len()), (vec![1, 2], 3));
}

#[test]
fn what_comes_along_is_chosen_one_kind_at_a_time() {
    let (_t, mut app) = yard("standing-played");
    app.run_stand(StandAction::Played { id: 1, share: Share::Starts, on: true });
    let has = |app: &App| Share::ALL.map(|share| app.standing.get(1).unwrap().played.has(share));
    assert_eq!(has(&app), [false, true, false]);
    app.dispatch(Action::Undo);
    assert_eq!(has(&app), [false; 3]);
}
