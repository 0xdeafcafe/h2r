//! Ground and Paint on the invented map (docs/apps/studio/ground.md, "In the
//! editor"): the sheet, its file and its Undo. What each operation does to
//! the ground is `ground_edit`'s own tests.

use super::*;
use crate::app::Action;
use crate::app::shell_tests::{Temp, level_app};
use crate::app::world_tool::WorldTool;

const NONE: Held = Held { other: false, smooth: false, take: false };

/// The invented map with level ground, two blocks by two, from -32 to 32.
fn on_ground(t: &Temp) -> App {
    let mut app = level_app(&t.0);
    app.desk_mut().terrain_lay(Recipe { at: [-1, -1], blocks: [2, 2], z: 1.0, steps: Vec::new(), pools: Vec::new() }).unwrap();
    opened(&mut app);
    app
}

fn opened(app: &mut App) {
    for _ in 0..200 {
        app.desk_mut().terrain_tick();
        if app.terrain.opening().is_none() {
            return;
        }
    }
    panic!("it is still opening");
}

fn hill(app: &mut App, by: f32) {
    let stroke = Stroke::new(Brush::Raise { by }, vec![[0.0, 0.0]], 6.0);
    app.desk_mut().terrain_do("Raise", vec![Op::Stroke(stroke)]).unwrap();
}

fn height(app: &App, at: [f32; 2]) -> f32 {
    app.terrain.sheet().unwrap().ground().at_place(at).unwrap().z
}

fn drag(app: &mut App, path: &[Vec3], held: Held) {
    app.desk_mut().terrain_down(path[0], held);
    for at in &path[1..] {
        app.desk_mut().terrain_drag(*at);
    }
    app.desk_mut().terrain_up();
}

fn steps(app: &App) -> Vec<String> {
    app.terrain.sheet().unwrap().recipe().steps.iter().map(|s| s.name.clone()).collect()
}

#[test]
fn a_recipe_reads_back_as_it_was_written_a_step_to_a_line() {
    let lock = Step::new("Lock", vec![Op::Lock { area: Area::Circle { at: [1.0, 2.0], radius: 3.0 }, on: true }]);
    let recipe = Recipe { at: [-2, 1], blocks: [3, 1], z: 0.5, steps: vec![lock, Step::new("Water", vec![Op::Water { level: None }])], pools: Vec::new() };
    let text = recipe.text().unwrap();
    assert_eq!(text.lines().count(), 4, "{text}");
    assert_eq!(Recipe::parse(&text).unwrap(), recipe);
    let bare = Recipe { steps: Vec::new(), ..recipe };
    assert_eq!(Recipe::parse(&bare.text().unwrap()).unwrap(), bare);
}

#[test]
fn a_sheet_lies_under_all_of_a_level_and_has_no_more_blocks_than_the_game() {
    let r = Recipe::under([-10.0, 0.0, -3.0], [40.0, 32.0, 9.0]);
    assert_eq!((r.at, r.blocks, r.z), ([-1, 0], [3, 1], -3.0));
    assert_eq!(Recipe::under([0.0; 3], [0.0; 3]).blocks, [1, 1], "a level with no size has one block");
    let huge = Recipe::under([-2000.0, 0.0, 0.0], [2000.0, 10.0, 0.0]);
    assert_eq!(huge.blocks, [16, 1]);
    assert_eq!(huge.at[0], -8, "the middle is kept");
}

#[test]
fn a_level_without_a_sheet_says_its_ground_is_structure() {
    let t = Temp::new("terrain-none");
    let mut app = level_app(&t.0);
    app.take_world_tool(WorldTool::Ground).unwrap();
    assert_eq!(app.terrain.holding, Holding::Shape);
    let why = app.desk_mut().terrain_ready().unwrap_err();
    assert!(why.ends_with("has no ground sheet: its ground is structure"), "{why}");
    // Paint has something to do there all the same.
    app.take_world_tool(WorldTool::Paint).unwrap();
    assert!(app.paints_things());
    assert!(!app.place_tools.scatter.armed, "nothing is picked for the brush yet");
    app.take_world_tool(WorldTool::Select).unwrap();
    assert!(!app.place_tools.scatter.armed);
    assert_eq!(app.terrain.holding, Holding::Nothing);
}

#[test]
fn a_stroke_is_one_step_of_undo_and_of_the_file() {
    let t = Temp::new("terrain-stroke");
    let mut app = on_ground(&t);
    app.take_world_tool(WorldTool::Ground).unwrap();
    app.terrain.outbox.clear();
    drag(&mut app, &[[5.0, 5.0, 1.0], [8.0, 5.0, 1.0], [11.0, 5.0, 1.0]], NONE);
    let high = height(&app, [8.0, 5.0]);
    assert!(high > 2.0, "{high}");
    assert_eq!(height(&app, [-20.0, -20.0]), 1.0);
    assert_eq!(steps(&app), ["Raise"]);
    assert!(app.terrain.outbox.contains(&[1, 1]) && !app.terrain.outbox.contains(&[0, 0]), "only what changed is sent");
    let (top, by) = app.terrain.hill().expect("its arrow");
    assert_eq!((top[0], top[1]), (11.0, 5.0));
    assert!(by > 0.0);

    app.dispatch(Action::Undo);
    assert_eq!((height(&app, [8.0, 5.0]), steps(&app).len()), (1.0, 0));
    app.dispatch(Action::Redo);
    assert_eq!(height(&app, [8.0, 5.0]), high);

    // The file gives the same ground again, to the bit.
    let was = app.terrain.sheet().unwrap().ground().patch([1, 1]);
    *app.terrain = TerrainTool::default();
    opened(&mut app);
    assert_eq!(app.terrain.sheet().unwrap().ground().patch([1, 1]), was);
    assert_eq!(steps(&app), ["Raise"]);
}

#[test]
fn flatten_takes_a_slope_and_its_arrow_makes_it_steeper() {
    let t = Temp::new("terrain-angle");
    let mut app = on_ground(&t);
    app.take_world_tool(WorldTool::Ground).unwrap();
    app.terrain.tool = ShapeTool::Flatten;
    app.terrain.shape = Bristles { size: 6.0, strength: 1.0, ..app.terrain.shape };
    (app.terrain.ways.angle, app.terrain.ways.way) = (20.0, 90.0);
    drag(&mut app, &[[0.0, 0.0, 1.0]], NONE);
    let up = 20.0_f32.to_radians().tan();
    let near = |a: f32, b: f32| assert!((a - b).abs() < 0.02, "{a} is not {b}");
    near(height(&app, [0.0, 0.0]), 1.0);
    near(height(&app, [0.0, 2.0]), 1.0 + 2.0 * up);
    near(height(&app, [0.0, -2.0]), 1.0 - 2.0 * up);

    let grips = app.terrain.grips();
    assert_eq!(grips.iter().map(|g| g.which.id()).collect::<Vec<_>>(), ["turn", "height"]);
    let at = grips[1].at;
    app.desk_mut().terrain_adjust(grips::Which::Up, [at[0], at[1], at[2] + 6.0 * (1.0 - up)]).unwrap();
    near(height(&app, [0.0, 2.0]), 3.0);
    assert_eq!(steps(&app), ["Flatten"], "still the one step");

    // Option takes the slope that is there, for the next place.
    app.terrain.ways.level = None;
    drag(&mut app, &[[0.0, 1.0, 2.0]], Held { take: true, ..NONE });
    near(app.terrain.ways.level.unwrap(), 2.0);
    assert!((app.terrain.ways.angle - 45.0).abs() < 1.0 && (app.terrain.ways.way - 90.0).abs() < 1.0, "{:?}", app.terrain.ways);
    assert_eq!(steps(&app).len(), 1);
}

#[test]
fn water_rises_under_a_drag_and_is_one_step_with_a_beach() {
    let t = Temp::new("terrain-water");
    let mut app = level_app(&t.0);
    let bare = Recipe { at: [-1, -1], blocks: [2, 2], z: 1.0, steps: Vec::new(), pools: Vec::new() };
    app.desk_mut().terrain_lay(bare.dressed(Look::FIRST).unwrap()).unwrap();
    opened(&mut app);
    hill(&mut app, -6.0);
    app.take_world_tool(WorldTool::Ground).unwrap();
    app.terrain.tool = ShapeTool::Water;
    let level = |app: &App| app.terrain.sheet().unwrap().ground().water();
    let was = app.terrain.sheet().unwrap().ground().clone();
    let bottom = height(&app, [0.0, 0.0]);
    app.desk_mut().terrain_down([0.0, 0.0, bottom], NONE);
    assert_eq!(app.terrain.upright(), Some([0.0, 0.0, bottom]), "the drag is up and down");
    app.desk_mut().terrain_drag([0.0, 0.0, bottom + 2.0]);
    let first = level(&app).unwrap();
    assert!((first - bottom - 2.0).abs() < 0.03, "{first}");
    app.desk_mut().terrain_drag([0.0, 0.0, bottom + 4.0]);
    app.desk_mut().terrain_up();
    assert_eq!(steps(&app).iter().filter(|s| *s == "Water").count(), 1);
    let ground = app.terrain.sheet().unwrap().ground();
    let sand = ground.block_ids().filter(|&b| ground.patch(b) != was.patch(b)).count();
    assert!(sand > 0, "its shore is painted");

    // Its arrow, and a press in the water, go on from where it stands.
    let stood = level(&app).unwrap();
    app.desk_mut().terrain_adjust(grips::Which::Up, [0.0, 0.0, stood + 0.5]).unwrap();
    assert!((level(&app).unwrap() - stood - 0.5).abs() < 0.03);
    drag(&mut app, &[[0.0, 0.0, bottom], [0.0, 0.0, bottom - 1.0]], NONE);
    assert!((level(&app).unwrap() - stood + 0.5).abs() < 0.06, "{:?}", level(&app));
    drag(&mut app, &[[0.0, 0.0, bottom]], Held { other: true, ..NONE });
    assert_eq!(level(&app), None);
    app.dispatch(Action::Undo);
    assert!(level(&app).is_some());
}

#[test]
fn a_map_made_here_keeps_its_ground_where_a_build_reads_it() {
    let t = Temp::new("terrain-home");
    let mut app = level_app(&t.0);
    app.opened_package = Some("yard".into());
    app.desk_mut().terrain_lay(Recipe { at: [-1, -1], blocks: [2, 2], z: 1.0, steps: Vec::new(), pools: Vec::new() }).unwrap();
    opened(&mut app);
    hill(&mut app, 3.0);
    let folder = content::store::maps_dir(&app.data_root()).join("yard").join("sources").join("yard");
    let built = starter_map::ground::read(&folder).unwrap().expect("the build finds it");
    assert_eq!(&built, app.terrain.sheet().unwrap().recipe());
    // The level as the disc has it is another level, with no ground here.
    app.opened_package = None;
    app.desk_mut().terrain_tick();
    assert!(app.terrain.sheet().is_none() && app.terrain.opening().is_none());
}

#[test]
fn undo_stops_where_the_level_was_made() {
    let t = Temp::new("terrain-made");
    let mut app = level_app(&t.0);
    let raise = |x: f32| vec![Op::Stroke(Stroke::new(Brush::Raise { by: 2.0 }, vec![[x, 0.0]], 6.0))];
    let new = Recipe { at: [-1, -1], blocks: [2, 2], z: 1.0, steps: vec![Step::new("Ground", raise(0.0)), Step::new("Look", raise(8.0))], pools: Vec::new() };
    let new = new.as_made();
    let text = new.text().unwrap();
    assert_eq!(text.matches("\"made\":true").count(), 2, "{text}");
    assert_eq!(Recipe::parse(&text).unwrap(), new);

    app.desk_mut().terrain_lay(new).unwrap();
    opened(&mut app);
    let was = height(&app, [0.0, 0.0]);
    assert!(was > 1.0);
    // Undo is the ground's while its tool is in hand.
    app.take_world_tool(WorldTool::Ground).unwrap();
    app.dispatch(Action::Undo);
    assert_eq!((height(&app, [0.0, 0.0]), steps(&app).len()), (was, 2), "nobody did anything yet");
    hill(&mut app, 3.0);
    let recipe = app.terrain.sheet().unwrap().recipe().clone();
    assert_eq!(recipe.steps.iter().map(|s| s.made).collect::<Vec<_>>(), [true, true, false]);

    // Opened again, what a person did is still theirs to undo, and a build of
    // the map from its own ground leaves it so.
    app.desk_mut().terrain_lay(recipe.as_made()).unwrap();
    opened(&mut app);
    for _ in 0..3 {
        app.dispatch(Action::Undo);
    }
    assert_eq!((height(&app, [0.0, 0.0]), steps(&app)), (was, vec!["Ground".to_owned(), "Look".to_owned()]));
    app.dispatch(Action::Redo);
    assert_eq!(steps(&app).len(), 3);
}

#[test]
fn control_digs_and_shift_smooths() {
    let t = Temp::new("terrain-held");
    let mut app = on_ground(&t);
    app.take_world_tool(WorldTool::Ground).unwrap();
    drag(&mut app, &[[5.0, 5.0, 1.0]], Held { other: true, ..NONE });
    assert!(height(&app, [5.0, 5.0]) < 1.0);
    drag(&mut app, &[[5.0, 5.0, 1.0]], Held { smooth: true, ..NONE });
    assert_eq!(steps(&app), ["Dig", "Smooth"]);
}

#[test]
fn escape_gives_up_the_stroke_and_then_the_tool() {
    let t = Temp::new("terrain-escape");
    let mut app = on_ground(&t);
    app.take_world_tool(WorldTool::Ground).unwrap();
    app.desk_mut().terrain_down([5.0, 5.0, 1.0], NONE);
    assert!(height(&app, [5.0, 5.0]) > 1.0);
    app.step_out();
    assert_eq!((height(&app, [5.0, 5.0]), steps(&app).len()), (1.0, 0));
    assert_eq!(app.world_tool(), WorldTool::Ground);
    app.step_out();
    assert_eq!(app.world_tool(), WorldTool::Select);
}

#[test]
fn the_arrow_draws_the_last_hill_again_and_stays_one_step() {
    let t = Temp::new("terrain-lift");
    let mut app = on_ground(&t);
    app.take_world_tool(WorldTool::Ground).unwrap();
    drag(&mut app, &[[5.0, 5.0, 1.0]], NONE);
    let (top, by) = app.terrain.hill().unwrap();
    app.desk_mut().terrain_lift(top[2] + 1.0);
    app.desk_mut().terrain_drag([5.0, 5.0, top[2] + 3.0]);
    app.desk_mut().terrain_up();
    let (higher, now) = app.terrain.hill().unwrap();
    assert!((now - by - 2.0).abs() < 1e-4, "{by} and then {now}");
    assert!((higher[2] - top[2] - 2.0).abs() < 0.01);
    assert_eq!(steps(&app).len(), 1);
    // Given up halfway, the hill is as it was.
    app.desk_mut().terrain_lift(higher[2]);
    app.desk_mut().terrain_drag([5.0, 5.0, higher[2] - 1.0]);
    assert!(app.desk_mut().terrain_drop());
    assert_eq!((height(&app, [5.0, 5.0]), steps(&app).len()), (higher[2], 1));
}

#[test]
fn a_trench_has_a_level_floor_and_its_arrow_makes_it_deeper() {
    let t = Temp::new("terrain-trench");
    let mut app = on_ground(&t);
    app.take_world_tool(WorldTool::Ground).unwrap();
    let mound = Stroke::new(Brush::Raise { by: 2.0 }, vec![[10.0, 0.0]], 4.0);
    app.desk_mut().terrain_do("Mound", vec![Op::Stroke(mound)]).unwrap();
    app.terrain.tool = ShapeTool::CutOut;
    app.terrain.shape.size = 2.0;
    drag(&mut app, &[[0.0, 0.0, 1.0], [10.0, 0.0, 3.0]], NONE);
    assert_eq!((height(&app, [0.0, 0.0]), height(&app, [10.0, 1.0])), (-2.0, -2.0), "3 under where it began");
    assert_eq!(height(&app, [0.0, 2.5]), 1.0, "past its wall");
    let (at, by) = app.terrain.hill().unwrap();
    assert_eq!((at[2], by), (-2.0, -3.0));
    app.desk_mut().terrain_lift(-2.0);
    app.desk_mut().terrain_drag([10.0, 0.0, -3.0]);
    app.desk_mut().terrain_up();
    assert_eq!((height(&app, [0.0, 0.0]), steps(&app)), (-3.0, vec!["Mound".to_owned(), "Cut out".to_owned()]));
}

#[test]
fn a_hole_is_opened_and_closed_by_a_pointer_that_is_over_it() {
    let t = Temp::new("terrain-hole");
    let mut app = on_ground(&t);
    app.take_world_tool(WorldTool::Ground).unwrap();
    app.terrain.tool = ShapeTool::Hole;
    app.terrain.shape.size = 3.0;
    drag(&mut app, &[[0.0, 0.0, 1.0], [6.0, 0.0, 1.0]], NONE);
    let open = |app: &App| app.terrain.sheet().unwrap().ground().at_place([3.0, 0.0]).is_none();
    assert!(open(&app));
    assert_eq!(steps(&app), ["Hole"]);

    let down = Ray { origin: [3.0, 0.0, 9.0], dir: [0.0, 0.0, -1.0] };
    app.terrain.tool = ShapeTool::Raise;
    assert_eq!(app.terrain.hit(&down), None, "there is no ground to raise");
    app.terrain.tool = ShapeTool::Hole;
    let at = app.terrain.hit(&down).unwrap();
    assert_eq!(at, [3.0, 0.0, 1.0]);
    app.terrain.shape.size = 8.0;
    drag(&mut app, &[at], Held { other: true, ..NONE });
    assert!(!open(&app));
    assert_eq!(height(&app, [3.0, 0.0]), 1.0);
    assert_eq!(steps(&app), ["Hole", "Close a hole"]);
}

#[test]
fn a_cliff_is_on_the_left_on_both_halves() {
    let t = Temp::new("terrain-cliff");
    let mut app = on_ground(&t);
    app.take_world_tool(WorldTool::Ground).unwrap();
    app.terrain.tool = ShapeTool::Cliff;
    (app.terrain.shape.size, app.terrain.ways.ragged) = (8.0, 0.0);
    app.terrain.ways.halves = Halves::EastWest;
    // North along x 10: its left is towards the middle.
    drag(&mut app, &[[10.0, -10.0, 1.0], [10.0, 10.0, 1.0]], NONE);
    for x in [8.0, -8.0] {
        assert!(height(&app, [x, 0.0]) > 4.5, "{x}: {}", height(&app, [x, 0.0]));
    }
    assert_eq!((height(&app, [12.0, 0.0]), height(&app, [-12.0, 0.0])), (1.0, 1.0));
    assert_eq!(steps(&app), ["Cliff"]);
}

#[test]
fn a_ramp_follows_the_pointer_and_is_laid_when_it_lets_go() {
    let t = Temp::new("terrain-ramp");
    let mut app = on_ground(&t);
    app.take_world_tool(WorldTool::Ground).unwrap();
    app.terrain.tool = ShapeTool::Ramp;
    app.terrain.shape.size = 4.0;
    app.desk_mut().terrain_down([-10.0, 0.0, 1.0], NONE);
    app.desk_mut().terrain_drag([0.0, 10.0, 1.0]);
    app.desk_mut().terrain_drag([10.0, 0.0, 5.0]);
    assert!(matches!(app.terrain.trial(), Some(Op::Ramp(_))));
    assert_eq!(height(&app, [0.0, 10.0]), 1.0, "where it was dragged through is as it was");
    app.desk_mut().terrain_up();
    let half = height(&app, [0.0, 0.0]);
    assert!((half - 3.0).abs() < 0.1, "{half}");
    assert_eq!(steps(&app), ["Ramp"]);
}

#[test]
fn a_handle_changes_the_step_it_is_on_and_escape_puts_it_back() {
    let t = Temp::new("terrain-grips");
    let mut app = on_ground(&t);
    app.take_world_tool(WorldTool::Ground).unwrap();
    app.terrain.tool = ShapeTool::PullUp;
    app.terrain.shape.size = 4.0;
    assert!(app.terrain.grips().is_empty(), "nothing was pulled yet");
    drag(&mut app, &[[0.0, 0.0, 1.0], [0.0, 0.0, 3.0]], NONE);
    assert_eq!(app.terrain.grips().iter().map(|g| g.which).collect::<Vec<_>>(), [Which::Place, Which::Up]);
    // Its height, then its place: one step, and the ground it left is as it was.
    app.desk_mut().terrain_grip(Which::Up, [0.0, 0.0, 3.0]);
    assert!(app.terrain.upright().is_some());
    app.desk_mut().terrain_drag([0.0, 0.0, 4.5]);
    app.desk_mut().terrain_up();
    assert!((height(&app, [0.0, 0.0]) - 4.5).abs() < 0.01);
    app.desk_mut().terrain_grip(Which::Place, [0.0, 0.0, 4.5]);
    assert_eq!((app.terrain.upright(), app.terrain.level()), (None, Some(4.5)));
    app.desk_mut().terrain_drag([12.0, 8.0, 4.5]);
    app.desk_mut().terrain_up();
    assert_eq!(height(&app, [0.0, 0.0]), 1.0);
    assert!((height(&app, [12.0, 8.0]) - 4.5).abs() < 0.01);
    assert_eq!(steps(&app), ["Pull up"]);
    app.desk_mut().terrain_grip(Which::Place, [12.0, 8.0, 4.5]);
    app.desk_mut().terrain_drag([-12.0, 8.0, 4.5]);
    app.step_out();
    assert_eq!((height(&app, [-12.0, 8.0]), steps(&app).len()), (1.0, 1));
    assert!((height(&app, [12.0, 8.0]) - 4.5).abs() < 0.01);
    app.dispatch(Action::Undo);
    assert_eq!((height(&app, [12.0, 8.0]), steps(&app).len()), (1.0, 0));
    app.dispatch(Action::Redo);
    app.terrain.tool = ShapeTool::Ramp;
    assert!(app.terrain.grips().is_empty(), "another tool has the pointer");
}

#[test]
fn a_copy_lands_turned_over_on_the_other_half() {
    let t = Temp::new("terrain-copy");
    let mut app = on_ground(&t);
    // A hill with one side to it: what stands east of the picked middle.
    let mound = Stroke::new(Brush::Raise { by: 3.0 }, vec![[-18.0, -20.0]], 2.0);
    app.desk_mut().terrain_do("Mound", vec![Op::Stroke(mound)]).unwrap();
    app.take_world_tool(WorldTool::Ground).unwrap();
    app.terrain.tool = ShapeTool::Copy;
    (app.terrain.shape.size, app.terrain.shape.soft) = (5.0, 0.0);
    app.terrain.ways.halves = Halves::EastWest;
    app.desk_mut().terrain_down([-20.0, -20.0, 1.0], NONE);
    assert_eq!(app.terrain.source, Some([-20.0, -20.0]));
    drag(&mut app, &[[-10.0, 10.0, 1.0], [-12.0, 10.0, 1.0]], NONE);
    assert_eq!((height(&app, [-10.0, 10.0]), height(&app, [10.0, 10.0])), (4.0, 4.0));
    assert_eq!((height(&app, [-14.0, 10.0]), height(&app, [14.0, 10.0])), (1.0, 1.0));
    app.terrain.ways.flip = true;
    drag(&mut app, &[[-12.0, -8.0, 1.0], [-12.0, -6.0, 1.0]], NONE);
    assert_eq!((height(&app, [-14.0, -6.0]), height(&app, [14.0, -6.0])), (4.0, 4.0));
    assert_eq!(steps(&app), ["Mound", "Copy", "Copy"]);
}

#[test]
fn both_halves_change_in_one_step() {
    let t = Temp::new("terrain-halves");
    let mut app = on_ground(&t);
    app.take_world_tool(WorldTool::Ground).unwrap();
    app.terrain.ways.halves = Halves::HalfTurn;
    drag(&mut app, &[[10.0, 6.0, 1.0]], NONE);
    assert_eq!(height(&app, [10.0, 6.0]), height(&app, [-10.0, -6.0]));
    assert!(height(&app, [-10.0, -6.0]) > 1.0);
    assert_eq!(steps(&app).len(), 1);
    app.dispatch(Action::Undo);
    assert_eq!(height(&app, [-10.0, -6.0]), 1.0);
}

#[test]
fn weather_runs_a_step_a_frame_and_stops_where_it_is() {
    let t = Temp::new("terrain-weather");
    let mut app = on_ground(&t);
    hill(&mut app, 8.0);
    app.desk_mut().terrain_wear().unwrap();
    app.desk_mut().terrain_tick();
    app.desk_mut().terrain_tick();
    let (_, done, of) = app.terrain.running().expect("it runs");
    assert!(done >= 1 && done < of, "{done} of {of}");
    assert!(app.desk_mut().terrain_ready().unwrap_err().contains("stop it first"));
    app.take_world_tool(WorldTool::Ground).unwrap();
    app.step_out();
    assert!(app.terrain.running().is_none());
    assert_eq!(steps(&app), ["Raise", "Wear it down"]);
    let was = app.terrain.sheet().unwrap().ground().patch([1, 1]);
    *app.terrain = TerrainTool::default();
    opened(&mut app);
    assert_eq!(app.terrain.sheet().unwrap().ground().patch([1, 1]), was, "the file has the part that was done");
}

#[test]
fn weather_goes_on_as_long_as_it_is_told_and_can_be_put_back() {
    let t = Temp::new("terrain-cancel");
    let mut app = on_ground(&t);
    hill(&mut app, 8.0);
    let was = app.terrain.sheet().unwrap().ground().clone();
    app.terrain.ways.long = 7.0;
    app.desk_mut().terrain_wear().unwrap();
    assert_eq!(app.terrain.running(), Some(("Wear it down", 0, 7)));
    app.desk_mut().terrain_tick();
    app.desk_mut().terrain_tick();
    assert_ne!(app.terrain.sheet().unwrap().ground(), &was, "it shows as it goes");
    assert!(app.desk_mut().terrain_cancel());
    assert_eq!(app.terrain.sheet().unwrap().ground(), &was);
    assert_eq!(steps(&app), ["Raise"], "it is no step");
    assert!(!app.desk_mut().terrain_cancel() && app.terrain.running().is_none());
}

fn run_out(app: &mut App) {
    for _ in 0..500 {
        if app.terrain.running().is_none() {
            return;
        }
        app.desk_mut().terrain_tick();
    }
    panic!("it is still running");
}

#[test]
fn new_land_stays_under_the_brush_and_there_again_is_another_one() {
    let t = Temp::new("terrain-land");
    let mut app = on_ground(&t);
    hill(&mut app, 2.0);
    app.take_world_tool(WorldTool::Ground).unwrap();
    app.terrain.tool = ShapeTool::Land;
    app.terrain.shape = Bristles { size: 12.0, soft: 0.5, ..app.terrain.shape };
    let ground = |app: &App| app.terrain.sheet().unwrap().ground().clone();
    let before = ground(&app);
    let press = |app: &mut App, at: [f32; 2]| {
        app.desk_mut().terrain_down([at[0], at[1], 1.0], NONE);
        app.desk_mut().terrain_up();
        run_out(app);
    };
    press(&mut app, [10.0, 10.0]);
    let first = ground(&app);
    assert_ne!(first, before);
    assert_eq!((height(&app, [-20.0, -20.0]), height(&app, [10.0, 23.0])), (1.0, 1.0), "nothing past the brush");
    press(&mut app, [11.0, 9.0]);
    let second = ground(&app);
    assert_ne!(second, first);
    assert_eq!((steps(&app), app.terrain.ways.seed), (vec!["Raise".to_owned(), "New land".to_owned()], 2));
    app.dispatch(Action::Undo);
    assert_eq!(ground(&app), before, "however many were tried");
    app.dispatch(Action::Redo);

    // Another one can be given up, and the last is back.
    app.desk_mut().terrain_again().unwrap();
    app.desk_mut().terrain_tick();
    assert!(app.desk_mut().terrain_cancel());
    assert_eq!((ground(&app), steps(&app).len()), (second, 2));
}

#[test]
fn another_one_changes_the_bumps_and_not_the_step() {
    let t = Temp::new("terrain-again");
    let mut app = on_ground(&t);
    assert!(app.desk_mut().terrain_again().is_err() && !app.terrain.seeded());
    app.take_world_tool(WorldTool::Ground).unwrap();
    app.terrain.tool = ShapeTool::Roughen;
    drag(&mut app, &[[0.0, 0.0, 1.0], [6.0, 0.0, 1.0]], NONE);
    assert!(app.terrain.seeded());
    let was = app.terrain.sheet().unwrap().ground().clone();
    app.desk_mut().terrain_again().unwrap();
    assert_ne!(app.terrain.sheet().unwrap().ground(), &was);
    assert_eq!(steps(&app), ["Roughen"]);
    hill(&mut app, 2.0);
    assert!(app.desk_mut().terrain_again().unwrap_err().starts_with("Raise is not made from a seed"));
    assert_eq!(steps(&app).len(), 2);
}

#[test]
fn new_land_wears_its_own_country_until_a_look_was_chosen() {
    let t = Temp::new("terrain-country");
    let mut app = level_app(&t.0);
    let bare = Recipe { at: [-1, -1], blocks: [2, 2], z: 1.0, steps: Vec::new(), pools: Vec::new() };
    app.desk_mut().terrain_lay(bare.dressed(Look::FIRST).unwrap()).unwrap();
    opened(&mut app);
    let bottom = |app: &App| app.coat().unwrap().materials[0].name.clone();
    let renew = |app: &mut App, style: Style| {
        app.terrain.ways.style = style;
        app.desk_mut().terrain_renew().unwrap();
        app.desk_mut().terrain_tick();
        assert!(app.desk_mut().terrain_stop());
    };
    renew(&mut app, Style::SnowRidges);
    assert_eq!((bottom(&app).as_str(), steps(&app)), ("ground/sentinel_snow", vec!["Look".to_owned(), "New ground".to_owned()]));
    app.coat_look(Look::Sand).unwrap();
    renew(&mut app, Style::SnowRidges);
    assert_eq!(bottom(&app), "ground/zanzibar_sand", "it was chosen");
}

#[test]
fn paint_lays_the_picked_layer_and_option_picks_the_one_under_the_pointer() {
    use ground_edit::{Paint, Repaint};
    let t = Temp::new("terrain-paint");
    let mut app = on_ground(&t);
    let layers = Repaint { paint: Paint::new(["starter/grass", "starter/dirt"]), swap: Vec::new() };
    app.desk_mut().terrain_do("Layers", vec![Op::Paint(layers)]).unwrap();
    app.take_world_tool(WorldTool::Paint).unwrap();
    assert!(!app.paints_things(), "a level with ground is painted on its layers");
    assert_eq!(app.terrain.holding, Holding::Coat);
    app.terrain.layer = 1;
    app.terrain.flow.strength = 1.0;
    drag(&mut app, &[[5.0, 5.0, 1.0]], NONE);
    let share = |app: &mut App, at: Vec3| {
        app.terrain.cursor = Some(at);
        app.terrain.look_under();
        app.terrain.under().unwrap().paint
    };
    assert_eq!(share(&mut app, [5.0, 5.0, 1.0]), [0.0, 1.0, 0.0, 0.0]);
    app.desk_mut().terrain_down([-20.0, -20.0, 1.0], Held { take: true, ..NONE });
    assert_eq!(app.terrain.layer, 0, "the layer that lies there");
    drag(&mut app, &[[5.0, 5.0, 1.0]], Held { other: true, ..NONE });
    assert_eq!(share(&mut app, [5.0, 5.0, 1.0]), [1.0, 0.0, 0.0, 0.0]);
    assert_eq!(steps(&app), ["Layers", "Paint", "Take paint off"]);
}

#[test]
fn blend_and_stamp_are_a_step_each_and_the_stamp_is_told_where_to_copy_from() {
    use ground_edit::{Paint, Repaint};
    let t = Temp::new("terrain-stamp");
    let mut app = on_ground(&t);
    let layers = Repaint { paint: Paint::new(["starter/grass", "starter/dirt"]), swap: Vec::new() };
    app.desk_mut().terrain_do("Layers", vec![Op::Paint(layers)]).unwrap();
    app.take_world_tool(WorldTool::Paint).unwrap();
    app.terrain.layer = 1;
    (app.terrain.flow.size, app.terrain.flow.strength, app.terrain.flow.soft) = (3.0, 1.0, 0.0);
    drag(&mut app, &[[5.0, 5.0, 1.0]], NONE);
    let dirt = |app: &App, at: [f32; 2]| {
        let ground = app.terrain.sheet().unwrap().ground();
        ground.weights(((at[0] + 32.0) * 2.0) as usize, ((at[1] + 32.0) * 2.0) as usize)[1]
    };
    app.terrain.coat = CoatTool::Stamp;
    drag(&mut app, &[[5.0, 5.0, 1.0]], NONE);
    assert_eq!((app.terrain.stamp_from, steps(&app).len()), (Some([5.0, 5.0]), 2), "the first press only picks the place");
    drag(&mut app, &[[-15.0, -15.0, 1.0]], NONE);
    assert_eq!((dirt(&app, [-15.0, -15.0]), dirt(&app, [-15.0, -9.0])), (255, 0));
    drag(&mut app, &[[20.0, 20.0, 1.0]], Held { other: true, ..NONE });
    assert_eq!((app.terrain.stamp_from, steps(&app).len()), (Some([20.0, 20.0]), 3), "Ctrl picks another");
    app.terrain.coat = CoatTool::Blend;
    drag(&mut app, &[[-12.0, -15.0, 1.0]], NONE);
    assert!((1..255).contains(&dirt(&app, [-12.0, -15.0])), "the edge is run together");
    assert_eq!(steps(&app), ["Layers", "Paint", "Stamp paint", "Blend paint"]);
    app.dispatch(Action::Undo);
    app.dispatch(Action::Undo);
    assert_eq!(dirt(&app, [-15.0, -15.0]), 0);
}

#[test]
fn the_pointers_ray_meets_the_ground_it_shows() {
    let t = Temp::new("terrain-ray");
    let mut app = on_ground(&t);
    hill(&mut app, 6.0);
    let hit = |origin: Vec3, dir: Vec3| app.terrain.hit(&Ray { origin, dir });
    let top = hit([0.0, 0.0, 50.0], [0.0, 0.0, -1.0]).unwrap();
    assert!((top[2] - 7.0).abs() < 0.05, "{top:?}");
    // From the side, at half its height, the hill is in the way.
    let met = hit([-30.0, 0.0, 4.0], [1.0, 0.0, 0.0]).unwrap();
    assert!(met[0] > -6.0 && met[0] < 0.0 && (met[2] - 4.0).abs() < 0.1, "{met:?}");
    assert!(hit([0.0, 0.0, 50.0], [0.0, 0.0, 1.0]).is_none());
}

#[test]
fn a_file_that_does_not_read_is_said_and_never_written_over() {
    let t = Temp::new("terrain-broken");
    let mut app = on_ground(&t);
    let (package, map) = app.terrain.key.clone().unwrap();
    let file = app.data_root().join("packages").join(&package).join("sources").join(&map).join("terrain.json");
    std::fs::write(&file, "{ not ground").unwrap();
    *app.terrain = TerrainTool::default();
    app.desk_mut().terrain_tick();
    assert!(app.terrain.problem().is_some_and(|why| why.contains("does not read")), "{:?}", app.terrain.problem());
    assert!(app.desk_mut().terrain_do("Water", vec![Op::Water { level: Some(1.0) }]).is_err());
    let first = app.desk_mut().terrain_first();
    assert!(app.desk_mut().terrain_lay(first).is_err(), "a new sheet does not write over it either");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ not ground");
}

/// Every unit of the way from `a` to `b`, on ground at 1.
fn way(a: [f32; 2], b: [f32; 2]) -> Vec<Vec3> {
    let n = (a[0] - b[0]).hypot(a[1] - b[1]).round().max(1.0) as usize;
    let at = |k: usize| [0, 1].map(|i| a[i] + (b[i] - a[i]) * k as f32 / n as f32);
    (0..=n).map(at).map(|[x, y]| [x, y, 1.0]).collect()
}

fn caves(app: &App) -> Vec<Cave> {
    app.terrain.caves().iter().map(|c| c.cave.clone()).collect()
}

fn with_cave_in_hand(t: &Temp) -> App {
    let mut app = on_ground(t);
    app.take_world_tool(WorldTool::Ground).unwrap();
    app.terrain.tool = ShapeTool::Cave;
    app
}

#[test]
fn a_drag_digs_a_cave_in_one_step_and_control_takes_a_stretch_away() {
    let t = Temp::new("terrain-cave");
    let mut app = with_cave_in_hand(&t);
    let path = way([0.0, -20.0], [0.0, 12.0]);
    app.desk_mut().terrain_down(path[0], NONE);
    for at in &path[1..4] {
        app.desk_mut().terrain_drag(*at);
    }
    let (words, why) = app.terrain.cave_says().unwrap();
    assert!(why && words.contains("further in"), "{words}");
    assert!(caves(&app).is_empty() && app.terrain.dragging());
    for at in &path[4..] {
        app.desk_mut().terrain_drag(*at);
    }
    assert!(app.terrain.cave_says().is_some_and(|(words, why)| !why && words.starts_with("3.0 wide, 2.0 high")));
    app.desk_mut().terrain_up();
    assert_eq!((steps(&app), caves(&app).len()), (vec!["Cave".to_owned()], 1));
    let ground = |app: &App| app.terrain.sheet().unwrap().ground().clone();
    assert!(ground(&app).at_place([0.0, -18.0]).is_none(), "its opening");
    assert_eq!(height(&app, [0.0, 8.0]), 1.0, "the ground over it");
    app.dispatch(Action::Undo);
    assert!(caves(&app).is_empty() && ground(&app).at_place([0.0, -18.0]).is_some());
    app.dispatch(Action::Redo);

    // The chamber goes, and the way to it stays.
    let whole = app.terrain.caves()[0].clone();
    drag(&mut app, &way([0.0, 7.0], [0.0, 16.0]), Held { other: true, ..NONE });
    assert_eq!(steps(&app), ["Cave", "Fill in a cave"]);
    let left = app.terrain.caves()[0].clone();
    assert!(left.cave.room == 0.0 && super::caves::length(&left) < super::caves::length(&whole) - 6.0);
    app.dispatch(Action::Undo);
    assert_eq!(caves(&app), [whole.cave.clone()]);
    drag(&mut app, &way([0.0, -21.0], [0.0, 16.0]), Held { other: true, ..NONE });
    assert!(caves(&app).is_empty() && ground(&app).at_place([0.0, -18.0]).is_some());
    app.terrain_let_go().unwrap();
    assert!(app.terrain.cave_says().is_none(), "another tool has the pointer");
}

#[test]
fn going_back_along_a_cave_shortens_it_and_escape_leaves_none() {
    let t = Temp::new("terrain-cave-back");
    let mut app = with_cave_in_hand(&t);
    app.terrain.ways.cave.end = super::caves::End::Wall;
    let path = way([0.0, -20.0], [0.0, 20.0]);
    app.desk_mut().terrain_down(path[0], NONE);
    for at in &path[1..] {
        app.desk_mut().terrain_drag(*at);
    }
    let far = caves(&app)[0].path.last().unwrap()[1];
    app.desk_mut().terrain_drag([0.0, 0.0, 1.0]);
    let back = caves(&app)[0].path.last().unwrap()[1];
    assert_eq!((far, back), (20.0, 0.0));
    assert!(app.desk_mut().terrain_drop());
    assert!(caves(&app).is_empty() && steps(&app).is_empty());
}

#[test]
fn a_caves_handles_change_it_and_an_older_ones_are_a_step_of_their_own() {
    let t = Temp::new("terrain-cave-handles");
    let mut app = with_cave_in_hand(&t);
    drag(&mut app, &way([-12.0, -20.0], [-12.0, 8.0]), NONE);
    let at = |app: &App, which: Which| app.terrain.grips().into_iter().find(|g| g.which == which).unwrap().at;
    let wall = at(&app, Which::Wide);
    app.desk_mut().terrain_adjust(Which::Wide, [wall[0] + 0.5, wall[1], wall[2]]).unwrap();
    assert_eq!((caves(&app)[0].width, steps(&app).len()), (4.0, 1), "the same step");
    let end = at(&app, Which::End);
    let widened = caves(&app);
    let why = app.desk_mut().terrain_adjust(Which::End, [end[0] + 2.0, end[1], end[2]]).unwrap_err();
    assert!(why.contains("bends too tightly"), "{why}");
    assert_eq!((caves(&app), steps(&app).len()), (widened, 1));
    app.desk_mut().terrain_adjust(Which::End, [end[0], end[1] + 2.0, end[2]]).unwrap();
    let [x, y, _] = *caves(&app)[0].path.last().unwrap();
    assert_eq!(([x, y], steps(&app).len()), ([-12.0, 10.0], 1));

    drag(&mut app, &way([16.0, -20.0], [16.0, 8.0]), NONE);
    assert_eq!(app.terrain.cave().unwrap().id, "cave-2");
    // A press on the first takes that, and its handle is another step.
    drag(&mut app, &[[-12.0, -18.0, 1.0]], NONE);
    assert_eq!((app.terrain.cave().unwrap().id.as_str(), steps(&app).len()), ("cave-1", 2));
    let mouth = at(&app, Which::Up);
    app.desk_mut().terrain_adjust(Which::Up, [mouth[0], mouth[1], mouth[2] + 0.5]).unwrap();
    let high = |app: &App| caves(app).iter().find(|c| c.id == "cave-1").unwrap().height;
    assert_eq!((high(&app), steps(&app).len()), (2.5, 3));
    app.dispatch(Action::Undo);
    assert_eq!((high(&app), steps(&app).len()), (2.0, 2));

    // Taken and given up, all is as it was.
    let was = caves(&app);
    let deep = at(&app, Which::Deep);
    app.desk_mut().terrain_grip(Which::Deep, deep);
    app.desk_mut().terrain_drag([deep[0], deep[1], deep[2] - 1.0]);
    assert_ne!(caves(&app), was);
    assert!(app.desk_mut().terrain_drop());
    assert_eq!((caves(&app).len(), steps(&app).len()), (2, 2));
    assert!(was.iter().all(|c| caves(&app).contains(c)));
}

#[test]
fn a_cave_on_both_halves_is_one_step() {
    let t = Temp::new("terrain-cave-halves");
    let mut app = with_cave_in_hand(&t);
    app.terrain.ways.halves = Halves::EastWest;
    drag(&mut app, &way([14.0, -20.0], [14.0, 8.0]), NONE);
    let dug = caves(&app);
    assert_eq!(dug.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["cave-1", "cave-1-b"]);
    assert!(dug[0].path.iter().zip(&dug[1].path).all(|(a, b)| a[0] == -b[0] && a[1..] == b[1..]));
    assert_eq!(steps(&app).len(), 1);
    drag(&mut app, &way([14.0, -21.0], [14.0, 13.0]), Held { other: true, ..NONE });
    assert!(caves(&app).is_empty(), "both are filled in");
    // Along the middle the two would be in one place.
    drag(&mut app, &way([0.0, -20.0], [0.0, 8.0]), NONE);
    assert!(caves(&app).is_empty() && steps(&app).len() == 2);
}

/// The sheet's south-west cell, and its blocks east and north.
fn size(app: &App) -> ([i32; 2], [usize; 2]) {
    let ground = app.terrain.sheet().unwrap().ground();
    (ground.at(), ground.blocks())
}

fn with_edge_in_hand(t: &Temp) -> App {
    let mut app = on_ground(t);
    app.take_world_tool(WorldTool::Ground).unwrap();
    app.terrain.tool = ShapeTool::Edge;
    app
}

#[test]
fn a_side_dragged_out_is_one_step_and_nothing_changes_before_it_lets_go() {
    let t = Temp::new("terrain-edge");
    let mut app = with_edge_in_hand(&t);
    hill(&mut app, 4.0);
    app.terrain.cursor = Some([31.0, 0.0, 1.0]);
    assert_eq!(app.terrain.edge_says(), Some(("The east side. 2 by 2 blocks, 64 by 64 units".to_owned(), false)));
    let was = app.terrain.sheet().unwrap().ground().clone();
    app.terrain.outbox.clear();
    app.desk_mut().terrain_down([31.0, 0.0, 1.0], NONE);
    assert_eq!(app.terrain.level(), Some(1.0), "the pointer goes on past the ground");
    app.desk_mut().terrain_drag([65.0, 3.0, 1.0]);
    assert_eq!(app.terrain.edge_says(), Some(("3 by 2 blocks, 96 by 64 units".to_owned(), false)));
    assert!(app.terrain.sheet().unwrap().ground() == &was && app.terrain.outbox.is_empty());
    app.desk_mut().terrain_up();
    assert_eq!((size(&app), steps(&app)), (([-1, -1], [3, 2]), vec!["Raise".to_owned(), "Larger ground".to_owned()]));
    assert_eq!(app.terrain.outbox.len(), 6, "every block is sent again, for each has another number");
    assert_eq!((height(&app, [0.0, 0.0]), height(&app, [60.0, 0.0])), (5.0, 1.0));
    let larger = app.terrain.sheet().unwrap().ground().clone();
    *app.terrain = TerrainTool::default();
    opened(&mut app);
    assert_eq!(app.terrain.sheet().unwrap().ground(), &larger, "the file has it");

    app.desk_mut().terrain_hold(Holding::Shape).unwrap();
    app.terrain.tool = ShapeTool::Edge;
    app.desk_mut().terrain_down([31.0, 0.0, 1.0], NONE);
    app.desk_mut().terrain_drag([200.0, 0.0, 1.0]);
    assert!(app.desk_mut().terrain_drop());
    assert_eq!((size(&app), steps(&app).len()), (([-1, -1], [3, 2]), 2), "Escape leaves it");
    // A press with no drag is no step.
    drag(&mut app, &[[31.0, 0.0, 1.0], [33.0, 0.0, 1.0]], NONE);
    assert_eq!(steps(&app).len(), 2);
}

#[test]
fn undo_gives_back_the_ground_a_smaller_sheet_cut_off() {
    let t = Temp::new("terrain-edge-in");
    let mut app = with_cave_in_hand(&t);
    drag(&mut app, &way([14.0, -20.0], [14.0, 8.0]), NONE);
    app.terrain.tool = ShapeTool::Edge;
    let was = app.terrain.sheet().unwrap().ground().clone();
    app.desk_mut().terrain_down([31.0, 0.0, 1.0], NONE);
    app.desk_mut().terrain_drag([-10.0, 0.0, 1.0]);
    let (words, warns) = app.terrain.edge_says().unwrap();
    assert!(warns && words.starts_with("1 by 2 blocks, 32 by 64 units. Takes away 2 blocks of ground and Cave 1"), "{words}");
    app.desk_mut().terrain_up();
    assert_eq!((size(&app), caves(&app).len()), (([-1, -1], [1, 2]), 0));
    assert_eq!(steps(&app), ["Cave", "Smaller ground"]);
    app.dispatch(Action::Undo);
    assert_eq!(app.terrain.sheet().unwrap().ground(), &was);
    app.dispatch(Action::Redo);
    assert_eq!(size(&app), ([-1, -1], [1, 2]));
}

#[test]
fn both_sides_move_where_the_halves_are_mirrored() {
    let t = Temp::new("terrain-edge-halves");
    let mut app = with_edge_in_hand(&t);
    app.terrain.ways.halves = Halves::EastWest;
    drag(&mut app, &[[31.0, 0.0, 1.0], [64.0, 0.0, 1.0]], NONE);
    assert_eq!((size(&app), app.terrain.middle()), (([-2, -1], [4, 2]), [0.0, 0.0]));
    assert_eq!(steps(&app).len(), 1);
}

#[test]
fn hills_go_on_past_the_edge_a_step_a_frame() {
    let t = Temp::new("terrain-edge-hills");
    let mut app = with_edge_in_hand(&t);
    app.desk_mut().terrain_renew().unwrap();
    run_out(&mut app);
    let was = app.terrain.sheet().unwrap().ground().clone();
    let east = [[31.0, 0.0, 1.0], [64.0, 0.0, 1.0]];
    drag(&mut app, &east, NONE);
    assert_eq!(app.terrain.running().map(|r| r.0), Some("Larger ground"));
    app.desk_mut().terrain_tick();
    assert!(app.desk_mut().terrain_cancel());
    assert_eq!((app.terrain.sheet().unwrap().ground(), steps(&app).len()), (&was, 1), "put back, it is as it was");

    drag(&mut app, &east, NONE);
    run_out(&mut app);
    assert_eq!((size(&app), steps(&app).len()), (([-1, -1], [3, 2]), 2));
    let larger = app.terrain.sheet().unwrap().ground().clone();
    assert!([[-20.0, 4.0], [0.0, 0.0], [30.0, -9.0]].iter().all(|at| larger.at_place(*at) == was.at_place(*at)));
    let far: Vec<f32> = (0..30).map(|k| height(&app, [62.0, k as f32 * 2.0 - 30.0])).collect();
    assert!(far.iter().any(|z| (z - far[0]).abs() > 0.2), "it is no plain: {far:?}");
    // The land past the edge has another one, and it is one step still.
    app.desk_mut().terrain_again().unwrap();
    assert_eq!(steps(&app).len(), 2);
    assert_ne!(app.terrain.sheet().unwrap().ground(), &larger);
    app.dispatch(Action::Undo);
    assert_eq!(app.terrain.sheet().unwrap().ground(), &was);
}

#[test]
fn the_file_has_the_water_where_it_is_on_the_new_sheet() {
    let t = Temp::new("terrain-edge-pools");
    let mut app = with_edge_in_hand(&t);
    app.desk_mut().terrain_pools(vec![[128 + 3, 4, 700]]).unwrap();
    drag(&mut app, &[[-31.0, 0.0, 1.0], [-64.0, 0.0, 1.0]], NONE);
    let pools = |app: &App| app.terrain.sheet().unwrap().recipe().pools.clone();
    assert_eq!((size(&app), pools(&app)), (([-2, -1], [3, 2]), vec![[192 + 64 + 3, 4, 700]]));
    let ground = app.terrain.sheet().unwrap().ground().clone();
    *app.terrain = TerrainTool::default();
    opened(&mut app);
    assert_eq!((app.terrain.sheet().unwrap().ground(), pools(&app)), (&ground, vec![[192 + 64 + 3, 4, 700]]));
    let bare = Recipe { at: [0, 0], blocks: [2, 1], z: 0.0, steps: Vec::new(), pools: vec![[5, 2, 100]] };
    app.terrain.lay_for_test(bare);
    assert_eq!(app.terrain.sheet().unwrap().ground().stands(), [[5, 2, 100]], "with no steps too");
}

#[test]
fn a_ray_past_the_sheet_meets_it_only_for_edge() {
    let t = Temp::new("terrain-edge-ray");
    let mut app = with_edge_in_hand(&t);
    let down = Ray { origin: [70.0, 5.0, 50.0], dir: [0.0, 0.0, -1.0] };
    assert_eq!(app.terrain.hit(&down), Some([70.0, 5.0, 1.0]));
    app.terrain.tool = ShapeTool::Raise;
    assert_eq!(app.terrain.hit(&down), None);
}
