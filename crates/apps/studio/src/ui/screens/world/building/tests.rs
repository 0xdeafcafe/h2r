//! The Building tool in the World, with invented halls for a disc's.
use std::time::Duration;

use dear_imgui_rs::Key;

use super::*;
use crate::app::building::rooms::{Picked, tests::with_a_room};
use crate::app::building::tests::{front, with_doors, with_halls, with_one};
use crate::app::shell_tests::{Temp, level_app};
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};
use crate::ui::screens::world::tests::window;

fn click(h: &mut Headless, app: &mut App, target: &str) {
    h.step(app, &Step::Click(target.into(), Button::Left)).unwrap_or_else(|e| panic!("{target}: {e}"));
    h.step(app, &Step::Wait(3)).unwrap();
}

/// The job that runs ends, and the window shows what came of it.
fn done(h: &mut Headless, app: &mut App) {
    assert!(app.wait_building(Duration::from_secs(120)));
    assert_eq!(app.building.problem(), None);
    h.step(app, &Step::Wait(3)).unwrap();
}

fn long(app: &App) -> f32 {
    app.building.hand().unwrap().held.judged.size[0]
}

#[test]
fn buildings_are_made_under_the_picture_and_one_pressed_is_in_hand() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("building-hand-offer");
    let mut app = level_app(&t.0);
    with_halls(&mut app);
    let mut h = window(&mut app, WorldTool::Building);
    assert!(h.scene.find("pane-world-building>###building-none").is_ok());
    click(&mut h, &mut app, "pane-world-buildings>###building-make");
    assert!(app.building.progress().is_some() || !app.building.offer().cards.is_empty());
    done(&mut h, &mut app);
    click(&mut h, &mut app, "pane-world-buildings>###building-card-0");
    done(&mut h, &mut app);
    assert!(app.building.hand().is_some() && app.building.is_carried());
    assert!(h.scene.find("pane-world-buildings>###building-card-0").is_err(), "the offer gives the World its space back");
    let root = "pane-world-building-outline>###building-outline-root";
    let floors = "pane-world-building-outline>###building-outline-floors";
    let root_top = h.scene.find(root).unwrap().0[1];
    assert_eq!(h.scene.find(floors).unwrap().0[1] - root_top, crate::ui::kit::tokens::size::TREE_ROW);
    click(&mut h, &mut app, root);
    assert!(h.scene.find(floors).is_err());
    click(&mut h, &mut app, root);
    assert!(h.scene.find(floors).is_ok());
    assert!(h.scene.find("pane-world-building>###building-look").is_err(), "the World is the default preview");
    let row = |id| h.scene.find(&format!("pane-world-building>###{id}")).unwrap().0[1];
    assert!(row("building-shape") < row("building-place"));
    assert!(row("building-place") < row("building-checks"));
    assert_eq!(row("building-more"), row("building-shape"));
    assert_eq!(row("building-like"), row("building-place"));
    click(&mut h, &mut app, "pane-world-building>###building-more");
    for part in ["building-like", "building-save", "building-show-offer"] {
        assert!(h.scene.find(&format!("pane-world-building>###{part}")).is_ok(), "{part}");
    }
    click(&mut h, &mut app, "pane-world-building>###building-show-offer");
    assert!(h.scene.find("pane-world-buildings>###building-card-0").is_ok());
}

#[test]
fn a_handle_is_pulled_from_its_row_and_undo_takes_it_back() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("building-hand-pull");
    let mut app = level_app(&t.0);
    with_one(&mut app);
    let mut h = window(&mut app, WorldTool::Building);
    let was = long(&app);
    click(&mut h, &mut app, "pane-world-building>###building-more");
    click(&mut h, &mut app, "pane-world-building>##building-x-high-more");
    done(&mut h, &mut app);
    assert!(long(&app) > was + 1.0);
    app.building_undo_redo(true).unwrap();
    assert_eq!(long(&app), was);
    h.step(&mut app, &Step::Wait(2)).unwrap();
    click(&mut h, &mut app, "pane-world-building>###building-x-high-fits");
    done(&mut h, &mut app);
    let first = "pane-world-building-fits>###building-fit-0";
    let [x, y, right, bottom] = h.scene.find(first).unwrap().0;
    assert_eq!([right - x, bottom - y], crate::ui::kit::card::BUILDING);
    click(&mut h, &mut app, "pane-world-building-fits>##building-fits-find");
    h.step(&mut app, &Step::Type("zzzz-no-such-piece".into())).unwrap();
    h.step(&mut app, &Step::Wait(2)).unwrap();
    assert!(h.scene.find(first).is_err());
    assert!(app.building.fitting().is_some());
    assert_eq!(long(&app), was);
    click(&mut h, &mut app, "pane-world-building-fits>###building-fit-empty");
    assert!(h.scene.find(first).is_ok(), "clearing search returns the original matches");
    assert!(h.scene.find("pane-world-buildings>###building-make").is_err());
}

#[test]
fn an_opening_is_added_with_a_press_and_taken_away_from_its_row() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("building-hand-opening");
    let mut app = level_app(&t.0);
    with_doors(&mut app);
    app.building.set_ghost(Some(structure_pack::Stand { at: [0.0; 3], turn: 0.0 }));
    app.building.carry(false);
    let mut h = window(&mut app, WorldTool::Building);
    click(&mut h, &mut app, "pane-world-building>###building-more");
    click(&mut h, &mut app, "pane-world-building>###building-parts");
    click(&mut h, &mut app, "pane-world-building>###building-openings");
    click(&mut h, &mut app, "pane-world-building>###building-add-opening");
    assert_eq!(app.building.adding(), Some(Puts::Opening));
    assert!(hint(&app).starts_with("Press on the wall where the opening goes"));
    // Pressed again it is not.
    click(&mut h, &mut app, "pane-world-building>###building-add-opening");
    assert_eq!(app.building.adding(), None);

    h.studio.viewport.tools.building.asked = Some(Asked::Adds(Puts::Opening, front(&app)));
    h.step(&mut app, &Step::Wait(2)).unwrap();
    done(&mut h, &mut app);
    click(&mut h, &mut app, "pane-world-building-fits>###building-fit-0");
    done(&mut h, &mut app);
    assert_eq!(app.building.hand().unwrap().held.judged.openings, 1);
    assert!(app.building.fitting().is_none());
    assert!(h.scene.find("pane-world-building-fits>###building-fit-0").is_err());
    click(&mut h, &mut app, "pane-world-building>##building-opening-1-close");
    done(&mut h, &mut app);
    assert_eq!(app.building.hand().unwrap().held.judged.openings, 0);
}

#[test]
fn the_status_says_what_a_press_does() {
    let t = Temp::new("building-hand-status");
    let mut app = level_app(&t.0);
    assert!(hint(&app).is_empty(), "the offer is the way into the tool");
    with_one(&mut app);
    assert!(hint(&app).starts_with("Press on the ground"));
    app.building.set_ghost(Some(structure_pack::Stand { at: [0.0; 3], turn: 0.0 }));
    app.building.carry(false);
    assert!(hint(&app).starts_with("Drag the building to move it"));
    let hand = Building::default();
    let (name, words) = hand.facts(&app).unwrap();
    assert_eq!(name, "hall");
    assert_eq!(words, size(app.building.hand().unwrap().held.judged.size));
}

#[test]
fn the_view_switch_shows_a_floor_plan_only_on_request() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("building-floor-view");
    let mut app = level_app(&t.0);
    with_one(&mut app);
    let mut h = window(&mut app, WorldTool::Building);
    let section = "pane-world-building>##building-section";
    assert!(h.scene.find(section).is_err());
    click(&mut h, &mut app, "tools-world>###building-view-1");
    assert_eq!(app.world.building_view, crate::app::world_tool::BuildingView::Inside);
    assert!(h.scene.find(section).is_ok());
    click(&mut h, &mut app, "tools-world>###building-view-0");
    assert_eq!(app.world.building_view, crate::app::world_tool::BuildingView::Outside);
    assert!(h.scene.find(section).is_err());
}

#[test]
fn single_pieces_are_kept_picked_and_taken_out_by_the_page_and_the_keys() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("building-rooms-page");
    let mut app = level_app(&t.0);
    with_a_room(&mut app);
    app.building.set_ghost(Some(structure_pack::Stand { at: [0.0; 3], turn: 0.0 }));
    app.building.carry(false);
    let mut h = window(&mut app, WorldTool::Building);
    let count = |app: &App| app.building.rooms().unwrap().building.pieces.len();
    let key = |h: &mut Headless, app: &mut App, key| {
        h.step(app, &Step::Key(key, 1)).unwrap();
        h.step(app, &Step::Wait(3)).unwrap();
    };
    h.step(&mut app, &Step::Wait(3)).unwrap();

    // The card in hand, pressed, is kept. So is what Return keeps.
    let first = app.building.rooms.piece().unwrap().kind;
    click(&mut h, &mut app, &format!("pane-world-building-fits>###building-piece-{first}"));
    assert_eq!(count(&app), 1);
    assert!(app.wait_rooms(Duration::from_secs(30)));
    h.step(&mut app, &Step::Wait(3)).unwrap();
    key(&mut h, &mut app, Key::Enter);
    assert_eq!(count(&app), 2);

    // The tree lists the open edges, and picks one.
    let edge = app.building.rooms().unwrap().open.last().unwrap().key;
    click(&mut h, &mut app, &format!("pane-world-building-outline>###building-open-{edge}"));
    assert_eq!(app.building.rooms.picked(), Some(Picked::Edge(edge)));

    // Delete is the picked piece's, whatever is selected in the level.
    let piece = app.building.rooms().unwrap().building.pieces[1].id;
    app.rooms_pick(Some(Picked::Piece(piece))).unwrap();
    assert!(app.rooms_have_delete());
    key(&mut h, &mut app, Key::Delete);
    assert_eq!(count(&app), 1);
    assert!(!app.rooms_have_delete());
}
