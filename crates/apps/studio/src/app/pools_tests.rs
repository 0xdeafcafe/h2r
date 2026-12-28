//! The Water tool on the invented map with ground of its own
//! (docs/apps/studio/water-and-sky.md, "The Water tool").

use ground_edit::Op as GroundOp;
use ground_edit::brush::{Brush, Stroke};

use timeline::host_clock::Instant;

use super::*;
use crate::app::Action;
use crate::app::environment::level_docs;
use crate::app::shell_tests::{Temp, level_app};
use crate::app::terrain::sheet::{Recipe, Step};

/// Level ground at 1, from -32 to 32 each way, with the Water tool in hand.
fn app(t: &Temp) -> App {
    app_on(t, Vec::new())
}

/// The same with ground whose file has `steps`.
fn app_on(t: &Temp, steps: Vec<Step>) -> App {
    let mut app = level_app(&t.0);
    app.desk_mut().terrain_lay(Recipe { at: [-1, -1], blocks: [2, 2], z: 1.0, steps, pools: Vec::new() }).unwrap();
    for _ in 0..200 {
        app.desk_mut().terrain_tick();
        if app.terrain.opening().is_none() {
            app.desk_mut().water_set_tool(true).unwrap();
            return app;
        }
    }
    panic!("it is still opening");
}

fn hollow(app: &mut App) {
    let stroke = Stroke::new(Brush::Raise { by: -2.0 }, vec![[0.0, 0.0]], 6.0);
    app.desk_mut().terrain_do("Dig", vec![GroundOp::Stroke(stroke)]).unwrap();
}

fn bodies(app: &App) -> Vec<Body> {
    app.level_water().map_or_else(Vec::new, |w| w.bodies.clone())
}

fn above(at: [f32; 2]) -> Ray {
    Ray { origin: [at[0], at[1], 40.0], dir: [0.0, 0.0, -1.0] }
}

#[test]
fn one_drag_on_level_ground_is_water_one_can_see() {
    let t = Temp::new("pools-sheet");
    let mut app = app(&t);
    let shape = sheet([-4.0, -2.0, 1.0], [4.0, 6.0, 1.0]).expect("it is large enough");
    let id = app.pool_new(shape).unwrap();
    let laid = app.level_water_laid().unwrap();
    let sheet = laid.pools.get(&id).unwrap();
    assert_eq!(sheet.z, Some(1.0 + LIFT));
    assert!(sheet.notes.is_empty() && sheet.extent(&laid.ground).area > 40.0, "it is wet all over, not a sheet on the ground");
    assert_eq!(app.pool().map(|b| b.id.as_str()), Some("water-1"), "it is picked");
    app.dispatch(Action::Undo);
    assert!(bodies(&app).is_empty() && app.pool().is_none());
    assert_eq!(sheet_of([0.0; 3], [0.1, 9.0, 0.0]), None, "too thin to be meant");
}

fn sheet_of(from: Vec3, to: Vec3) -> Option<Shape> {
    sheet(from, to)
}

#[test]
fn water_fills_a_hollow_to_its_brim_and_a_press_on_it_picks_it() {
    let t = Temp::new("pools-fill");
    let mut app = app(&t);
    hollow(&mut app);
    let id = app.pool_fill([0.0, 0.0, -1.0]).unwrap();
    let Shape::Lake { z, .. } = bodies(&app)[0].shape else { panic!("it fills the ground") };
    assert!((z - 1.0).abs() < 0.05, "up to the ground round it: {z}");
    app.pool_pick(None);
    let ground = app.terrain.on_ground([0.0, 0.0]);
    assert_eq!(app.pool_at(&above([0.0, 0.0]), ground), Some(id));
    let dry = app.terrain.on_ground([20.0, 0.0]);
    assert_eq!(app.pool_at(&above([20.0, 0.0]), dry), None);
    let hill = Some([0.0, 0.0, 9.0]);
    assert_eq!(app.pool_at(&above([0.0, 0.0]), hill), None, "it is behind what is over it");
}

/// Frames until the water is drawn and the ground has its shores.
fn settle(app: &mut App) {
    let later = Instant::now() + std::time::Duration::from_secs(5);
    for _ in 0..4_000 {
        level_docs::tick(app, later);
        if !app.pairing.environment.own.drawing() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the water was never drawn");
}

#[test]
fn a_lake_paints_its_own_beach_and_takes_it_along() {
    let t = Temp::new("pools-shore");
    let look = Recipe { at: [-1, -1], blocks: [2, 2], z: 1.0, steps: Vec::new(), pools: Vec::new() };
    let look = look.dressed(ground_edit::Look::FIRST).unwrap();
    let mut app = app_on(&t, look.steps);
    hollow(&mut app);
    settle(&mut app);
    let ground = |app: &App| app.terrain.sheet().unwrap().ground().clone();
    let changed = |a: &ground_edit::Ground, b: &ground_edit::Ground| a.block_ids().filter(|&id| a.patch(id) != b.patch(id)).count();
    let dry = ground(&app);
    app.pool_fill([0.0, 0.0, -1.0]).unwrap();
    settle(&mut app);
    let wet = ground(&app);
    assert!(changed(&dry, &wet) > 0, "there is a beach round it");
    assert!(!app.terrain.sheet().unwrap().recipe().pools.is_empty(), "and the file has where, for the build");
    app.dispatch(Action::Undo);
    settle(&mut app);
    assert_eq!(changed(&dry, &ground(&app)), 0, "it goes with the lake, which is the one step");
    app.dispatch(Action::Redo);
    settle(&mut app);
    assert_eq!(changed(&wet, &ground(&app)), 0);
}

#[test]
fn a_stream_takes_its_points_and_its_bed_is_the_ground_s_step() {
    let t = Temp::new("pools-stream");
    let mut app = app(&t);
    app.water.pools.stream = vec![[-20.0, 0.0, 1.0], [-20.0, 0.0, 1.0], [0.0, 4.0, 1.0], [20.0, 0.0, 1.0]];
    let id = app.pool_run().unwrap().expect("it is laid");
    assert!(matches!(&bodies(&app)[0].shape, Shape::River { path, .. } if path.len() == 3), "a place pressed twice is one bend");
    let before = app.terrain.on_ground([0.0, 4.0]).unwrap()[2];
    app.pool_dig().unwrap();
    assert!(app.terrain.on_ground([0.0, 4.0]).unwrap()[2] < before);
    app.dispatch(Action::Undo);
    assert_eq!(app.terrain.on_ground([0.0, 4.0]).unwrap()[2], before, "Undo is the bed's first");
    assert_eq!(app.pool().map(|b| b.id.clone()), Some(id), "and the stream stays");
    app.water.pools.stream = vec![[0.0; 3]];
    assert_eq!(app.pool_run(), Ok(None), "one point is no stream");
}

/// The level's bodies, the rectangles and the ground's own water: one of each
/// document the tool changes.
fn waters(app: &App) -> (usize, usize, Option<f32>) {
    (bodies(app).len(), app.water.doc().surfaces.len(), app.terrain.sheet().unwrap().ground().water())
}

fn lay_body(app: &mut App) {
    app.pool_new(sheet([-4.0, -2.0, 1.0], [4.0, 6.0, 1.0]).unwrap()).unwrap();
}

fn lay_rectangle(app: &mut App) {
    app.desk_mut().water_add(None, [0.0, 0.0, 4.0, 2.0], 1.5, None, None).unwrap();
}

const BODY: &str = "Change the level's water";
const RECTANGLE: &str = "Add water-1";
const GROUND: &str = "Water";

#[test]
fn undo_with_the_water_tool_takes_the_three_documents_in_the_order_they_were_changed() {
    let t = Temp::new("pools-order");
    let mut app = app(&t);
    let mut was = vec![waters(&app)];
    lay_body(&mut app);
    was.push(waters(&app));
    app.pool_set_level(Some(0.5)).unwrap();
    was.push(waters(&app));
    lay_rectangle(&mut app);
    was.push(waters(&app));
    lay_body(&mut app);
    was.push(waters(&app));
    assert_eq!(was, [(0, 0, None), (1, 0, None), (1, 0, Some(0.5)), (1, 1, Some(0.5)), (2, 1, Some(0.5))]);

    assert_eq!(app.edit_steps(true, 9), [BODY, RECTANGLE, GROUND, BODY]);
    for at in [3, 2, 1, 0] {
        app.dispatch(Action::Undo);
        assert_eq!(waters(&app), was[at], "undone to {at}");
    }
    assert!(!app.can_undo());
    assert_eq!(app.edit_steps(false, 9), [BODY, GROUND, RECTANGLE, BODY]);
    for at in [1, 2, 3, 4] {
        app.dispatch(Action::Redo);
        assert_eq!(waters(&app), was[at], "done again to {at}");
    }
    assert!(!app.can_redo());
}

#[test]
fn a_change_of_one_of_the_three_drops_what_was_undone_of_all() {
    use scenario_edit::{BlockKind, Command, Value};
    let t = Temp::new("pools-dropped");
    let mut app = app(&t);
    lay_body(&mut app);
    app.session.apply(Command::set(BlockKind::NetgameFlags, 0, "position", Value::Vec3([9.0, 3.0, 3.0]))).unwrap();
    lay_rectangle(&mut app);
    app.pool_set_level(Some(0.5)).unwrap();
    for _ in 0..3 {
        app.dispatch(Action::Undo);
    }
    let first = waters(&app);
    assert_eq!((first, app.edit_steps(false, 9).len()), ((1, 0, None), 3), "the rectangle, the ground and what was moved");

    // Each new change is of another document than the one undone last.
    let changes: [(fn(&mut App), &str); 4] = [
        (lay_body, BODY),
        (|app| app.pool_set_level(Some(0.25)).unwrap(), GROUND),
        (lay_rectangle, RECTANGLE),
        (lay_body, BODY),
    ];
    for (change, name) in changes {
        change(&mut app);
        assert!(!app.can_redo(), "{name}: what was undone is gone");
        app.dispatch(Action::Undo);
        assert_eq!(waters(&app), first);
        assert_eq!(app.edit_steps(false, 9), [name], "and stays gone once the new change is undone");
    }
}

#[test]
fn the_steps_the_ground_s_file_has_are_before_all_that_are_made() {
    let t = Temp::new("pools-file");
    let level = |level: f32| Step::new(GROUND, vec![GroundOp::Water { level: Some(level) }]);
    let mut app = app_on(&t, vec![level(0.25), level(0.5)]);
    lay_body(&mut app);
    let was = [(0, 0, None), (0, 0, Some(0.25)), (0, 0, Some(0.5)), (1, 0, Some(0.5))];
    assert_eq!(waters(&app), was[3]);
    for at in [2, 1, 0] {
        app.dispatch(Action::Undo);
        assert_eq!(waters(&app), was[at], "undone to {at}");
    }
    assert_eq!(app.edit_steps(false, 9), [GROUND, GROUND, BODY]);
    for at in [1, 2, 3] {
        app.dispatch(Action::Redo);
        assert_eq!(waters(&app), was[at], "done again to {at}");
    }
}

#[test]
fn a_name_keeps_its_place_in_the_list_and_no_two_are_the_same() {
    let t = Temp::new("pools-name");
    let mut app = app(&t);
    for x in [0.0, 10.0] {
        app.pool_new(sheet([x, 0.0, 1.0], [x + 4.0, 4.0, 1.0]).unwrap()).unwrap();
    }
    app.pool_pick(Some("water-1".into()));
    app.pool_rename("The old Harbour ").unwrap();
    assert_eq!(bodies(&app).iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), ["the-old-harbour", "water-2"]);
    assert_eq!((words("the-old-harbour").as_str(), app.pool().is_some()), ("The old harbour", true));
    assert!(app.pool_rename("Water 2").unwrap_err().contains("Water 2"));
    assert!(app.pool_rename("!").is_err());
    app.dispatch(Action::Undo);
    assert_eq!(bodies(&app)[0].id, "water-1", "one step");
}

#[test]
fn a_rectangle_keeps_the_corner_across_and_its_turn() {
    let shape = Shape::Rectangle { at: [2.0, 1.0], size: [4.0, 2.0], turn: 30.0, z: 1.0 };
    let kept = corners(&shape)[0];
    let to = [9.0, 8.0];
    let next = with_corner(&shape, 2, to);
    let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4;
    assert!(near(corners(&next)[0], kept) && near(corners(&next)[2], to));
    assert!(matches!(next, Shape::Rectangle { turn, .. } if turn == 30.0));
    let Shape::Rectangle { size, .. } = with_corner(&shape, 2, [-50.0, -50.0]) else { panic!() };
    assert_eq!(size, [LEAST; 2], "it does not turn inside out");
    assert_eq!(middle(&Shape::Rectangle { at: [2.0, 1.0], size: [4.0, 2.0], turn: 0.0, z: 0.0 }), [2.0, 1.0]);
}

#[test]
fn a_corner_more_is_an_outline_and_the_last_three_stay() {
    let shape = Shape::Rectangle { at: [0.0; 2], size: [2.0; 2], turn: 0.0, z: 3.0 };
    let more = with_more(&shape, 3, [-2.0, 0.0]);
    assert_eq!(corners(&more).len(), 5);
    assert_eq!((corners(&more)[4], more.z()), ([-2.0, 0.0], Some(3.0)));
    let four = without(&more, 0).unwrap();
    let three = without(&four, 0).unwrap();
    assert_eq!(without(&three, 0), None);
    let path = |n: usize| (0..n).map(|k| Bend { at: [k as f32, 0.0], width: 3.0 }).collect();
    let stream = Shape::River { path: path(2), deep: 0.4, speed: 1.0 };
    assert_eq!(without(&stream, 0), None);
    assert!(matches!(with_more(&stream, 0, [0.5, 1.0]), Shape::River { path, .. } if path[1] == Bend { at: [0.5, 1.0], width: 3.0 }));
}

#[test]
fn a_mirror_copies_the_picked_water_and_the_eyedropper_gives_it_another_s_look() {
    let t = Temp::new("pools-mirror");
    let mut app = app(&t);
    assert!(app.pool_mirror([0.0; 2], [0.0, 4.0]).unwrap_err().contains("Pick the water"));
    let id = app.pool_new(Shape::Rectangle { at: [-3.0, 1.0], size: [4.0, 2.0], turn: 30.0, z: 1.5 }).unwrap();
    let flows = Body { flow: [1.0, 0.5], look: "sea".into(), ..app.pool().unwrap().clone() };
    app.pool_put(flows.clone()).unwrap();
    assert!(app.pool_mirror([0.0; 2], [0.0, 0.01]).is_err(), "a press is no line");

    app.pool_way(Way::Mirror).unwrap();
    assert_eq!(app.pool().map(|b| b.id.clone()), Some(id.clone()), "it is still the picked one");
    let copy = app.pool_mirror([1.0, 0.0], [1.0, 4.0]).unwrap();
    let made = app.pool().cloned().unwrap();
    assert_eq!((made.id.as_str(), made.look.as_str(), made.shape.z()), (copy.as_str(), "sea", Some(1.5)));
    let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3;
    assert!(near(made.flow, [-1.0, 0.5]), "it flows as the mirror shows: {:?}", made.flow);
    for p in corners(&flows.shape) {
        let over = [2.0 - p[0], p[1]];
        assert!(corners(&made.shape).into_iter().any(|q| near(q, over)), "no corner at {over:?}");
    }

    let plain = Body { look: "shallows".into(), ..made.clone() };
    app.pool_put(plain).unwrap();
    app.pool_way(Way::Look).unwrap();
    app.pool_take_look(&id).unwrap();
    assert_eq!(app.pool().map(|b| b.look.as_str()), Some("sea"));
    app.dispatch(Action::Undo);
    assert_eq!(app.pool().map(|b| b.look.as_str()), Some("shallows"), "one step");
    app.pool_pick(None);
    app.pool_take_look(&id).unwrap();
    assert_eq!(app.water.pools.next_look(), "sea", "with none picked it is for the next");
    app.pool_way(Way::Sheet).unwrap();
    assert_eq!(app.water.pools.next_look(), "sea");
}

#[test]
fn a_mirror_turns_every_kind_of_water() {
    let (a, b) = ([0.0, 0.0], [3.0, 3.0]);
    let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4;
    let lake = mirrored(&Shape::Lake { at: [4.0, 1.0], z: 2.0 }, a, b).unwrap();
    assert!(near(corners(&lake)[0], [1.0, 4.0]) && lake.z() == Some(2.0));
    let points = vec![[1.0, 0.0], [4.0, 0.0], [4.0, 2.0]];
    let outline = corners(&mirrored(&Shape::Outline { points, z: 0.0 }, a, b).unwrap());
    assert!(near(outline[0], [2.0, 4.0]) && near(outline[2], [0.0, 1.0]), "it goes round the way it did: {outline:?}");
    let path = vec![Bend { at: [5.0, 0.0], width: 2.0 }, Bend { at: [5.0, 3.0], width: 1.0 }];
    let stream = corners(&mirrored(&Shape::River { path, deep: 0.4, speed: 1.0 }, a, b).unwrap());
    assert!(near(stream[0], [0.0, 5.0]) && near(stream[1], [3.0, 5.0]), "its source is still first: {stream:?}");
}
