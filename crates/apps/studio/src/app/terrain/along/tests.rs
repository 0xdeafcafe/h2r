//! A mirror of the ground with water and a block-out in the level, on the
//! invented map.

use water_edit::doc::Op as WaterOp;
use water_edit::{Body, Shape};

use super::super::halves::tests::{hill, mirror, near, on_ground, weapons, yard};
use super::super::{Holding, Which};
use super::*;
use crate::app::Action;
use crate::app::shell_tests::{Temp, level_app};

fn pond(app: &mut App) {
    let shape = Shape::Rectangle { at: [12.0, -8.0], size: [4.0, 3.0], turn: 0.0, z: 0.3 };
    let body = Body { id: "pond".into(), look: "sea".into(), of: Default::default(), shape, floats: true, flow: [0.0; 2], deep: 4.0, under: Default::default() };
    app.level_water_edit(&WaterOp::Put { body, at: None }).unwrap();
}

/// The name of each pond and the x of its middle.
fn ponds(app: &App) -> Vec<(String, f32)> {
    let x = |b: &Body| if let Shape::Rectangle { at, .. } = b.shape { at[0] } else { f32::NAN };
    app.level_water().map_or_else(Vec::new, |w| w.bodies.iter().map(|b| (b.id.clone(), x(b))).collect())
}

fn one() -> Vec<(String, f32)> {
    vec![("pond".into(), 12.0)]
}

fn both(x: f32) -> Vec<(String, f32)> {
    vec![("pond".into(), 12.0), ("pond-b".into(), x)]
}

fn step(app: &mut App, undo: bool) {
    app.desk_mut().terrain_undo_redo(undo);
    app.terrain_along();
}

#[test]
fn water_goes_along_with_the_ground_and_comes_back_with_it() {
    let t = Temp::new("along-water");
    let mut app = yard(&t);
    pond(&mut app);
    hill(&mut app, [10.0, 5.0]);
    mirror(&mut app);
    assert_eq!(ponds(&app), one(), "a frame later");
    let went = app.terrain_along();
    assert_eq!((went.waters, went.stays.len()), (Count { copied: 1, taken: 0 }, 0));
    assert_eq!(ponds(&app), both(-8.0));
    step(&mut app, true);
    assert_eq!(ponds(&app), one());
    step(&mut app, false);
    assert_eq!(ponds(&app), both(-8.0));

    // A handle takes it to where the line then is.
    for which in ["start", "end"] {
        let which = Which::from_id(which).unwrap();
        let grip = app.terrain.grips().into_iter().find(|g| g.which == which).unwrap();
        app.desk_mut().terrain_adjust(which, [0.0, grip.at[1], grip.at[2]]).unwrap();
        app.terrain_along();
    }
    assert_eq!(ponds(&app), both(-12.0));
    step(&mut app, true);
    assert_eq!(ponds(&app), one());
}

#[test]
fn a_mirror_taken_back_before_the_next_frame_takes_no_water_along() {
    let t = Temp::new("along-quick");
    let mut app = yard(&t);
    pond(&mut app);
    hill(&mut app, [10.0, 5.0]);
    mirror(&mut app);
    step(&mut app, true);
    assert_eq!(ponds(&app), one());
}

#[test]
fn water_changed_since_stays_at_undo_and_that_is_said() {
    let t = Temp::new("along-changed");
    let mut app = yard(&t);
    pond(&mut app);
    hill(&mut app, [10.0, 5.0]);
    mirror(&mut app);
    app.terrain_along();
    app.level_water_edit(&WaterOp::Remove { id: "pond".into() }).unwrap();
    step(&mut app, true);
    assert_eq!(ponds(&app), [("pond-b".to_owned(), -8.0)]);
    let said = app.log().last().unwrap().status.text().to_owned();
    assert!(said.contains("the water changed since"), "{said}");
}

#[test]
fn the_maps_undo_takes_ground_things_and_water_as_one() {
    let t = Temp::new("along-together");
    let mut app = yard(&t);
    pond(&mut app);
    hill(&mut app, [10.0, 5.0]);
    let was = weapons(&app);
    mirror(&mut app);
    app.terrain_along();
    let then = weapons(&app);
    let same = |a: &[[f32; 3]], b: &[[f32; 3]]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| near(*a, *b));
    app.terrain.holding = Holding::Nothing;
    app.desk_mut().water_set_tool(true).unwrap();
    for _ in 0..2 {
        app.dispatch(Action::Undo);
        app.terrain_along();
        assert_eq!((app.terrain.sheet().unwrap().recipe().steps.len(), ponds(&app)), (1, one()));
        assert!(same(&weapons(&app), &was), "{:?}", weapons(&app));
        app.dispatch(Action::Redo);
        app.terrain_along();
        assert_eq!((app.terrain.sheet().unwrap().recipe().steps.len(), ponds(&app)), (2, both(-8.0)));
        assert!(same(&weapons(&app), &then), "{:?}", weapons(&app));
    }
}

#[test]
fn the_block_out_goes_along_and_comes_back_while_it_is_as_it_was_left() {
    let t = Temp::new("along-brushes");
    let mut app = level_app(&t.0);
    app.opened_package = Some("yard".into());
    let at = content::store::maps_dir(&app.data_root()).join("yard").join("sources").join("yard");
    std::fs::create_dir_all(&at).unwrap();
    let text = "\ngrid: 16\nbrushes:\n  - { id: house, shape: block, size: [400, 200, 300], at: [6, 3, 0] }\n";
    std::fs::write(at.join(starter_map::BLOCKOUT_FILE), text).unwrap();
    let mut app = on_ground(app);
    let ids = |app: &App| app.blockout.doc().map_or_else(Vec::new, |d| d.brushes.iter().map(|b| b.id.clone()).collect::<Vec<_>>());
    mirror(&mut app);
    let went = app.terrain_along();
    assert_eq!((went.brushes, ids(&app)), (Count { copied: 1, taken: 0 }, vec!["house".to_owned(), "house-b".to_owned()]));
    step(&mut app, true);
    assert_eq!(ids(&app), ["house"]);
    step(&mut app, false);
    assert_eq!(ids(&app), ["house", "house-b"]);
    // Once more makes no step, so its Undo takes nothing back.
    mirror(&mut app);
    app.terrain_along();
    step(&mut app, true);
    assert_eq!(ids(&app), ["house", "house-b"]);
}

#[test]
fn what_went_along_is_said_in_one_line() {
    let done = Halved { copied: 3, taken: 1, left_out: 2, ..Halved::default() };
    let went = Went { waters: Count { copied: 1, taken: 0 }, stays: vec!["Gate stays".into()], ..Went::default() };
    let said = "on the other half there are 3 things in place of 1, 1 piece of water in place of 0; 2 hill markers are left out, for the game counts 8 hills; Gate stays";
    assert_eq!(words(&done, &went).as_deref(), Some(said));
    assert_eq!(words(&Halved::default(), &Went::default()), None);
}

#[test]
fn a_copy_has_its_partners_name_and_another_when_that_is_taken() {
    assert_eq!(free_id("pond", 64, |_| false), "pond-b");
    assert_eq!(free_id("pond-b", 64, |_| false), "pond");
    assert_eq!(free_id("pond", 64, |id| ["pond-b", "pond-2"].contains(&id)), "pond-3");
    let long = "a".repeat(31);
    assert_eq!(free_id(&long, 31, |_| false), format!("{}-2", "a".repeat(26)));
}
