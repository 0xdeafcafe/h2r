use scenario_edit::fixture;
use scenario_edit::geometry::Tri;

use super::super::Action;
use super::super::level_file::tests::Temp;
use super::*;
use crate::play::engine::Lighting;

/// A pit 2 deep whose sides rise 1 over the level ground round it.
fn height(x: f32, y: f32) -> f32 {
    match x.hypot(y) {
        r if r < 8.0 => (r / 8.0).powi(2) * 3.0 - 2.0,
        r => (1.0 - (r - 8.0) / 6.0).max(0.0),
    }
}

/// Gives the open level the pit for its ground, and the lighting that draws
/// mist in one place.
pub(crate) fn pit(app: &mut App) {
    let at = |x: i32, y: i32| [x as f32, y as f32, height(x as f32, y as f32)];
    let cells = (-40..40).flat_map(|x| (-40..40).map(move |y| (x, y)));
    let tris = cells.flat_map(|(x, y)| {
        let [a, b, c, d] = [at(x, y), at(x + 1, y), at(x + 1, y + 1), at(x, y + 1)];
        [[a, b, c], [a, c, d]].map(|p| Tri { p, n: [0.0, 0.0, 1.0] })
    });
    let tris = tris.collect();
    app.session.set_world_for_tests(tris);
    app.pairing.engine.lighting = Some(Lighting::Dynamic);
}

fn open(name: &str) -> (Temp, App) {
    let t = Temp::with(name, &fixture::fixture_with_spare(*b"DECR"));
    let mut app = t.open();
    pit(&mut app);
    app.take_world_tool(WorldTool::Fog).unwrap();
    (t, app)
}

fn square(at: [f32; 2], size: f32) -> Shape {
    Shape::Rectangle { at, size: [size; 2], turn: 0.0 }
}

fn heights(app: &App) -> [f32; 2] {
    app.placed_mist().expect("one is picked").heights(12.0)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.05
}

fn names(app: &App) -> Vec<&str> {
    app.placed_mists().iter().map(|p| p.id.as_str()).collect()
}

fn undo(app: &mut App) {
    app.dispatch(Action::Undo);
}

#[test]
fn a_box_lies_from_the_lowest_ground_in_it_and_looks_as_the_levels_mist() {
    let (_t, mut app) = open("mist-box");
    app.set_level_mist(Some(LevelMist { colour: [0.2, 0.4, 0.1].into(), sight: 5.0.into(), ..app.usual_mist() })).unwrap();
    let id = app.mist_new(square([0.0; 2], 4.0), 0.0).unwrap();
    assert_eq!((id.as_str(), app.placed_mists().len()), ("mist-1", 1));
    let [low, high] = heights(&app);
    assert!(near(low, -2.0) && near(high, -1.0), "{low} to {high}");
    let place = app.placed_mist().unwrap();
    assert_eq!((place.colour.at(12.0), place.sight.at(12.0)), ([0.2, 0.4, 0.1], 5.0));
    assert_eq!(app.mist_new(square([20.0, 0.0], 4.0), 0.0).unwrap(), "mist-2");
    assert!(near(heights(&app)[0], 0.0), "the ground out there is level");
    undo(&mut app);
    assert_eq!(names(&app), ["mist-1"]);
    undo(&mut app);
    assert!(app.placed_mists().is_empty() && app.level_mist().is_some());
}

#[test]
fn a_drag_is_one_step_and_is_made_from_what_was_taken() {
    let (_t, mut app) = open("mist-drag");
    app.mist_new(square([0.0; 2], 4.0), 0.0).unwrap();
    let was = app.placed_mist().cloned().unwrap();
    let hold = Hold { grip: Grip::Corner(2), pixel: [0.0; 2], moved: true, was: Some(Box::new(was.clone())) };
    Mists::hold(&mut app, Some(hold));
    for to in [3.0, 4.0, 5.0] {
        app.put(was.reshaped(was.shape.with_corner(2, [to; 2], false)));
    }
    Mists::hold(&mut app, None);
    assert_eq!(app.placed_mist().unwrap().shape, Shape::Rectangle { at: [1.5; 2], size: [7.0; 2], turn: 0.0 });
    undo(&mut app);
    assert_eq!(app.placed_mist(), Some(&was), "the drag was one step");
}

#[test]
fn a_hollow_is_filled_to_its_brim_and_a_hilltop_is_not() {
    let (_t, mut app) = open("mist-hollow");
    app.mist_fill([0.5, 0.5, -2.0]).unwrap();
    let place = app.placed_mist().unwrap();
    assert!(matches!(place.shape, Shape::Painted { .. }) && place.brushed.is_some());
    let [low, high] = heights(&app);
    assert!((-2.1..-1.7).contains(&low) && (0.6..1.1).contains(&high), "{low} to {high}");
    assert_eq!(app.mist_fill([25.0, 0.0, 0.0]), Err(NO_HOLLOW.into()));
    assert_eq!(app.placed_mists().len(), 1);
}

#[test]
fn a_stroke_is_mist_on_the_ground_and_one_step() {
    let (_t, mut app) = open("mist-brush");
    assert_eq!(app.mist_dab(&[[0.0; 2]], 2.0, 0.0, true), Err(NO_MIST.into()));
    let grip = Grip::Paint { dabs: Vec::new(), z: 0.0, thin: false };
    Mists::hold(&mut app, Some(Hold { grip, pixel: [0.0; 2], moved: false, was: None }));
    let stroke: Vec<[f32; 2]> = (0..24).map(|n| [n as f32 * 0.5, 0.0]).collect();
    for n in [1, 8, 24] {
        app.dab(&stroke[..n], -2.0, false);
    }
    Mists::hold(&mut app, None);
    assert_eq!(names(&app), ["mist-1"], "each frame makes the same one again");
    let place = app.placed_mist().cloned().unwrap();
    let frame = place.shape.frame();
    let at = |p: [f32; 2]| place.brushed.as_ref().unwrap().at(frame.share(p));
    assert!(at([5.0, 0.0]) > 0.4 && at([5.0, 1.4]) < 0.2, "{} and {}", at([5.0, 0.0]), at([5.0, 1.4]));
    let under = place.ground.as_ref().expect("it is on the ground");
    assert!(near(under.at(frame.share([2.0, 0.0])), height(2.0, 0.0)));
    app.mist_dab(&[[5.0, 0.0]; 5], 1.0, 0.0, true).unwrap();
    app.fog_let_go();
    let thin = app.placed_mist().unwrap();
    assert!(thin.brushed.as_ref().unwrap().at(thin.shape.frame().share([5.0, 0.0])) < 0.2, "thinned");
    undo(&mut app);
    assert_eq!(app.placed_mist(), Some(&place));
    undo(&mut app);
    assert!(app.placed_mists().is_empty(), "the stroke was one step");
}

#[test]
fn thinning_with_none_picked_paints_where_there_is_to_be_none() {
    let (_t, mut app) = open("mist-out");
    app.set_level_mist(Some(app.usual_mist())).unwrap();
    app.mist_dab(&[[0.0; 2], [1.0, 0.0]], 2.0, 0.0, true).unwrap();
    app.fog_let_go();
    let place = app.placed_mist().cloned().unwrap();
    assert!(place.keeps_out && place.ground.is_some());
    let most = |app: &App| app.placed_mist().unwrap().brushed.as_ref().unwrap().bytes().iter().copied().max();
    let was = most(&app);
    app.mist_dab(&[[0.0; 2]], 2.0, 0.0, true).unwrap();
    assert!(most(&app) > was, "more of it is less mist");
    assert!(app.mist_over_all().is_err());
}

#[test]
fn an_outline_closes_and_loses_its_corners() {
    let (_t, mut app) = open("mist-outline");
    for (x, y) in [(0.0, 0.0), (4.0, 0.0), (4.0, 0.0)] {
        app.fog.placing.outline.push([x, y, 0.0]);
    }
    assert!(app.mist_close_outline().is_err(), "two places are no shape");
    app.fog.placing.outline = [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]].map(|[x, y]| [x, y, 0.0]).to_vec();
    app.mist_close_outline().unwrap();
    assert!(app.fog.placing.outline.is_empty());
    app.fog.placing.corner = Some(1);
    app.mist_remove().unwrap();
    assert_eq!(app.placed_mist().unwrap().shape.corners().len(), 3);
    app.fog.placing.corner = Some(1);
    app.mist_remove().unwrap();
    assert!(app.placed_mists().is_empty(), "with fewer it would be no shape");
    app.fog.placing.outline.push([1.0; 3]);
    assert_eq!(app.fog_key(Command::Delete, || None), Some(FogAction::Remove));
    app.mist_remove().unwrap();
    assert!(app.fog.placing.outline.is_empty());
}

#[test]
fn mist_is_copied_pasted_and_named_apart() {
    let (_t, mut app) = open("mist-copy");
    app.mist_new(square([0.0; 2], 4.0), 0.0).unwrap();
    app.mist_rename("Over the pit").unwrap();
    app.fog_act(&FogAction::Copy).unwrap();
    let text = app.interact.take_outgoing().expect("the clipboard's text");
    assert_eq!(app.fog_key(Command::Paste, || Some("a word".into())), None, "it is the level's to paste");
    let paste = app.fog_key(Command::Paste, || Some(text)).expect("it is mist");
    app.fog.placing.cursor = Some([20.0, 10.0, 0.0]);
    app.fog_act(&paste).unwrap();
    assert_eq!(names(&app), ["Over the pit", "Over the pit 2"]);
    let pasted = app.placed_mist().unwrap();
    assert_eq!(pasted.shape.middle(), [20.0, 10.0]);
    assert!(near(heights(&app)[0], 0.0) && near(heights(&app)[1], 1.0), "it is on the ground there");
    app.fog_act(&FogAction::Duplicate).unwrap();
    assert_eq!((names(&app).len(), app.fog.placing.picked.as_deref()), (3, Some("Over the pit 3")));
    app.fog_act(&FogAction::Cut).unwrap();
    assert_eq!((names(&app).len(), app.placed_mist()), (2, None));
    undo(&mut app);
    assert_eq!(names(&app).len(), 3);
    assert_eq!(app.fog_key(Command::Copy, || None), None, "none is picked");
    app.fog.placing.pick(Some("Over the pit 2".into()));
    assert!(app.mist_rename("Over the pit").is_err() && app.mist_rename("no/such").is_err());
}

#[test]
fn the_list_has_the_order_it_is_given() {
    let (_t, mut app) = open("mist-order");
    for x in [0.0, 8.0, 16.0] {
        app.mist_new(square([x, 0.0], 4.0), 0.0).unwrap();
    }
    app.mist_to("mist-1", 3).unwrap();
    assert_eq!(names(&app), ["mist-2", "mist-3", "mist-1"]);
    app.mist_to("mist-1", 1).unwrap();
    assert_eq!(names(&app), ["mist-2", "mist-1", "mist-3"]);
    app.mist_to("mist-1", 1).unwrap();
    app.mist_to("mist-1", 2).unwrap();
    assert_eq!(names(&app), ["mist-2", "mist-1", "mist-3"], "either side of itself is where it is");
    undo(&mut app);
    assert_eq!(names(&app), ["mist-2", "mist-3", "mist-1"]);
    assert!(app.mist_to("mist-9", 0).is_err());
}

#[test]
fn one_is_shown_alone_and_all_are_again() {
    let (_t, mut app) = open("mist-only");
    app.set_level_mist(Some(app.usual_mist())).unwrap();
    for x in [0.0, 10.0] {
        app.mist_new(square([x, 0.0], 4.0), 0.0).unwrap();
    }
    let hidden = |app: &App| (app.level_mist().unwrap().hidden, app.placed_mists().iter().map(|p| p.hidden).collect::<Vec<_>>());
    app.only();
    assert_eq!(hidden(&app), (true, vec![true, false]), "the picked one shows");
    app.only();
    assert_eq!(hidden(&app), (false, vec![false, false]));
    app.mist_only(None).unwrap();
    assert_eq!(hidden(&app), (false, vec![true, true]));
    undo(&mut app);
    app.mist_hide(Some("mist-1"), true).unwrap();
    assert_eq!(hidden(&app), (false, vec![true, false]));
}

#[test]
fn its_ends_move_and_take_keys() {
    let (_t, mut app) = open("mist-ends");
    app.mist_new(square([20.0, 0.0], 4.0), 0.0).unwrap();
    app.lift(0.5);
    app.lift(0.25);
    assert!(near(heights(&app)[1], 1.75));
    app.mist_set_end(true, 9.0).unwrap();
    let [low, high] = heights(&app);
    assert!(low < high && near(high, 1.75), "the floor stops under the ceiling: {low} to {high}");
    app.fog_let_go();
    app.mist_key_here().unwrap();
    let place = app.placed_mist().unwrap();
    assert!(place.ceiling.is_keyed() && place.floor.is_keyed(), "what was changed has a key");
    assert!(!place.colour.is_keyed() && !place.amount.is_keyed() && !place.sight.is_keyed(), "and nothing else");
    assert!(app.mist_key_here().unwrap_err().contains("Nothing"), "nothing was changed since");
    assert!(app.placed_mist().unwrap().ceiling.is_keyed(), "the same key again takes none away");
    app.dispatch(crate::app::Action::Undo);
    assert!(!app.placed_mist().unwrap().ceiling.is_keyed(), "one step");
    app.mist_key_all().unwrap();
    let place = app.placed_mist().unwrap();
    assert!(place.ceiling.is_keyed() && place.colour.is_keyed() && place.amount.is_keyed());
    app.lift(1.0);
    let hour = app.mist_hour();
    assert!(near(app.placed_mist().unwrap().heights(hour)[1], 2.75));
}

#[test]
fn a_key_on_the_whole_level_s_mist_is_for_what_changed() {
    let (_t, mut app) = open("mist-key-all-over");
    app.set_level_mist(Some(app.usual_mist())).unwrap();
    app.fog_let_go();
    assert!(app.mist_key_here().is_err(), "it is as it was laid");
    let sight = LevelMist { sight: 7.0.into(), ..app.level_mist().unwrap().clone() };
    app.set_level_mist(Some(sight)).unwrap();
    app.mist_key_here().unwrap();
    let mist = app.level_mist().unwrap();
    assert!(mist.sight.is_keyed() && !mist.height.is_keyed() && !mist.colour.is_keyed());
}

#[test]
fn on_the_ground_and_level_again_it_is_as_high() {
    let (_t, mut app) = open("mist-ground");
    app.mist_new(square([0.0; 2], 4.0), 0.0).unwrap();
    let was = heights(&app);
    app.mist_on_ground(true).unwrap();
    let over = heights(&app);
    assert!(near(over[0], 0.0) && near(over[1], 1.0) && app.placed_mist().unwrap().ground.is_some(), "{over:?}");
    let moved = app.placed_mist().unwrap().moved([20.0, 0.0]);
    app.mist_put(moved).unwrap();
    assert!(near(app.placed_mist().unwrap().ground.as_ref().unwrap().at([0.5; 2]), 0.0), "it is on the ground there");
    undo(&mut app);
    app.mist_on_ground(false).unwrap();
    let now = heights(&app);
    assert!((now[0] - was[0]).abs() < 0.1 && app.placed_mist().unwrap().ground.is_none(), "{now:?}, was {was:?}");
}

#[test]
fn the_same_mist_lies_over_all_of_the_level() {
    let (_t, mut app) = open("mist-all");
    app.mist_new(square([20.0, 0.0], 4.0), 0.0).unwrap();
    app.mist_over_all().unwrap();
    assert!(app.placed_mists().is_empty() && near(app.level_mist().unwrap().height.at(12.0), 1.0));
    app.mist_new(square([20.0, 0.0], 4.0), 0.0).unwrap();
    assert_eq!(app.mist_over_all(), Err(HAS_ONE.into()));
}

#[test]
fn escape_lets_go_of_one_thing_at_a_time_and_then_of_the_tool() {
    let (_t, mut app) = open("mist-escape");
    app.mist_new(square([0.0; 2], 4.0), 0.0).unwrap();
    app.fog.placing.way = Way::Draw;
    app.fog.placing.outline.push([0.0; 3]);
    app.fog.placing.brush = Some(Brush::Thin);
    let grip = Grip::Move { from: [0.0; 3] };
    Mists::hold(&mut app, Some(Hold { grip, pixel: [0.0; 2], moved: false, was: None }));
    app.dispatch(Action::StepOut);
    assert!(app.fog.placing.hold.is_none() && !app.fog.placing.outline.is_empty());
    app.dispatch(Action::StepOut);
    assert!(app.fog.placing.outline.is_empty() && app.fog.placing.brush.is_some());
    app.dispatch(Action::StepOut);
    assert!(app.fog.placing.brush.is_none() && app.placed_mist().is_some());
    app.dispatch(Action::StepOut);
    assert!(app.placed_mist().is_none() && app.fog.placing.way == Way::Draw);
    app.dispatch(Action::StepOut);
    assert_eq!((app.fog.placing.way, app.world_tool()), (Way::Air, WorldTool::Fog));
    app.dispatch(Action::StepOut);
    assert_eq!(app.world_tool(), WorldTool::Select);
    assert_eq!(app.placed_mists().len(), 1, "the mist stays");
}

#[test]
fn where_none_is_drawn_none_can_be_put() {
    use crate::viewport::stage::Stage;
    let (_t, mut app) = open("mist-none");
    assert!(Stage::mists(&mut app).is_some());
    app.mist_new(square([0.0; 2], 4.0), 0.0).unwrap();
    app.pairing.engine.lighting = Some(Lighting::Retail);
    assert!(app.mist_off().is_some() && Stage::mists(&mut app).is_none());
    assert_eq!(app.fog_key(Command::Delete, || None), None);
    assert_eq!(app.placed_mists().len(), 1, "what is there is kept");
}
